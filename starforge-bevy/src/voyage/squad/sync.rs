//! One bounded, personalized image in flight per connection. The guest echoes
//! its received pages in ordinary position frames. Those frames already have
//! a sequence number, so a delayed receipt cannot undo a retransmit request.
use super::*;
use xxhash_rust::xxh3::xxh3_64_with_seed;

pub(super) const PREFIX: &[u8; 4] = b"SOL2";
const HEADER: usize = 4 + 8 + 8 + 8 + 4 + 1; // prefix, key, revision, digest, size, page
const PAGE: usize = MAX_PACKET - HEADER;
const MAX_WORLD: usize = 96 * 1024;
const MAX_PACKED: usize = 4 + lz4_flex::block::get_maximum_output_size(MAX_WORLD);
const BURST: usize = 8;
const RESEND: Duration = Duration::from_millis(260);
const _: () = assert!(MAX_PACKED.div_ceil(PAGE) < u128::BITS as usize);

#[derive(Clone, Copy, Serialize, Deserialize)]
pub(super) struct Receipt {
    revision: u64,
    pages: u128,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Header {
    revision: u64,
    digest: u64,
    size: usize,
}

impl Header {
    fn all(self) -> u128 {
        (1 << self.size.div_ceil(PAGE)) - 1
    }

    // Binary framing keeps arbitrary compressed bytes out of the JSON packet.
    fn read(bytes: &[u8], key: u64) -> Option<(Self, usize)> {
        if !(HEADER + 1..=MAX_PACKET).contains(&bytes.len())
            || !bytes.starts_with(PREFIX)
            || bytes[4..12] != key.to_le_bytes()
        {
            return None;
        }
        let header = Self {
            revision: u64::from_le_bytes(bytes[12..20].try_into().ok()?),
            digest: u64::from_le_bytes(bytes[20..28].try_into().ok()?),
            size: u32::from_le_bytes(bytes[28..32].try_into().ok()?) as usize,
        };
        let page = bytes[32] as usize;
        let remaining = header.size.checked_sub(page * PAGE)?;
        ((5..=MAX_PACKED).contains(&header.size) && bytes.len() == HEADER + remaining.min(PAGE))
            .then_some((header, page))
    }
}

struct Image {
    header: Header,
    packed: Vec<u8>,
    sent: u128,
    retry: Instant,
    started: Instant,
}

impl Image {
    fn new(revision: u64, world: &[u8], now: Instant) -> Option<Self> {
        if world.is_empty() || world.len() > MAX_WORLD {
            return None;
        }
        let packed = lz4_flex::compress_prepend_size(world);
        Some(Self {
            header: Header {
                revision,
                digest: xxh3_64_with_seed(&packed, revision),
                size: packed.len(),
            },
            packed,
            sent: 0,
            retry: now,
            started: now,
        })
    }

    fn burst(&mut self, confirmed: u128, now: Instant, key: u64, mut emit: impl FnMut(&[u8])) {
        if now < self.retry {
            return;
        }
        let mut missing = self.header.all() & !(confirmed | self.sent);
        let mut bytes = [0; MAX_PACKET];
        bytes[..4].copy_from_slice(PREFIX);
        bytes[4..12].copy_from_slice(&key.to_le_bytes());
        bytes[12..20].copy_from_slice(&self.header.revision.to_le_bytes());
        bytes[20..28].copy_from_slice(&self.header.digest.to_le_bytes());
        bytes[28..32].copy_from_slice(&(self.header.size as u32).to_le_bytes());
        for _ in 0..BURST {
            if missing == 0 {
                break;
            }
            let page = missing.trailing_zeros() as usize;
            let start = page * PAGE;
            let end = (start + PAGE).min(self.header.size);
            bytes[32] = page as u8;
            bytes[HEADER..HEADER + end - start].copy_from_slice(&self.packed[start..end]);
            emit(&bytes[..HEADER + end - start]);
            self.sent |= 1 << page;
            missing &= missing - 1;
        }
        if missing == 0 {
            self.sent = 0;
            self.retry = now + RESEND;
        }
    }
}

#[derive(Default)]
pub(super) struct Sender {
    image: Option<Image>,
    pub receipt: Option<Receipt>,
}

impl Sender {
    pub fn publish(
        &mut self,
        office: &coop::Office,
        id: u32,
        key: u64,
        now: Instant,
        emit: impl FnMut(&[u8]),
    ) {
        let Some(latest) = office.revision(id) else {
            return;
        };
        let confirmed = |h: Header| {
            self.receipt
                .filter(|r| r.revision == h.revision)
                .map_or(0, |r| r.pages & h.all())
        };
        // Finish an image despite concurrent edits. Give up on a stalled
        // revision so a subsequent valid image can always repair the client.
        if self.image.as_ref().is_none_or(|i| {
            latest > i.header.revision
                && (confirmed(i.header) == i.header.all()
                    || now.duration_since(i.started) >= Duration::from_secs(2))
        }) && let Some((revision, bytes)) = office.snapshot(id)
            && revision == latest
        {
            self.image = Image::new(revision, &bytes, now);
        }
        if let Some(image) = &mut self.image {
            let got = confirmed(image.header);
            if got != image.header.all() {
                image.burst(got, now, key, emit);
            }
        }
    }
}

struct Assembly {
    header: Header,
    packed: Vec<u8>,
    pages: u128,
    seen: Instant,
}

impl Assembly {
    fn unpack(&self) -> Option<Vec<u8>> {
        if xxh3_64_with_seed(&self.packed, self.header.revision) != self.header.digest {
            return None;
        }
        let size = u32::from_le_bytes(self.packed[..4].try_into().ok()?) as usize;
        if !(1..=MAX_WORLD).contains(&size) {
            return None;
        }
        let mut raw = vec![0; size];
        let len = lz4_flex::block::decompress_into(&self.packed[4..], &mut raw).ok()?;
        (len == size).then_some(raw)
    }
}

#[derive(Default)]
pub(super) struct Receiver {
    assembly: Option<Assembly>,
    installed: Option<Receipt>,
    pub next_request: Option<Instant>,
}

impl Receiver {
    pub fn receipt(&self) -> Option<Receipt> {
        self.assembly.as_ref().map_or(self.installed, |a| {
            Some(Receipt {
                revision: a.header.revision,
                pages: a.pages,
            })
        })
    }

    pub fn receive(
        &mut self,
        bytes: &[u8],
        key: u64,
        now: Instant,
        install: impl FnOnce(&[u8]) -> bool,
    ) {
        let Some((h, page)) = Header::read(bytes, key) else {
            return;
        };
        if self.installed.is_some_and(|r| r.revision >= h.revision) {
            return;
        }
        if let Some(a) = &self.assembly
            && a.header != h
        {
            if a.header.revision >= h.revision && now.duration_since(a.seen) < TIMEOUT {
                return;
            }
            self.assembly = None;
        }
        let a = self.assembly.get_or_insert_with(|| Assembly {
            header: h,
            packed: vec![0; h.size],
            pages: 0,
            seen: now,
        });
        if a.pages & (1 << page) != 0 {
            return;
        }
        let start = page * PAGE;
        a.packed[start..start + bytes.len() - HEADER].copy_from_slice(&bytes[HEADER..]);
        a.pages |= 1 << page;
        a.seen = now;
        if a.pages == h.all() {
            // Advertise full delivery only after validation and installation.
            // On failure the previous receipt requests a fresh complete image.
            if let Some(raw) = a.unpack()
                && install(&raw)
            {
                self.installed = self.receipt();
            }
            self.assembly = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_world_over_udp_recovers_only_missing_pages_and_commits_atomically() {
        // Incompressible data crosses the 64-page boundary of the receipt.
        let raw: Vec<_> = (0..MAX_WORLD / 8)
            .flat_map(|i| xxh3_64_with_seed(&i.to_le_bytes(), 0).to_le_bytes())
            .collect();
        let mut now = Instant::now();
        let key = u64::MAX;
        let mut image = Image::new(9, &raw, now).unwrap();
        let mut receiver = Receiver::default();
        assert!(image.header.all() > u64::MAX.into());
        let tx = open(0).unwrap();
        let rx = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        rx.set_read_timeout(Some(Duration::from_secs(1))).unwrap();
        let mut pages = vec![];
        while pages.len() < image.header.size.div_ceil(PAGE) {
            let mut count = 0;
            image.burst(0, now, key, |bytes| {
                assert!(bytes.len() <= MAX_PACKET);
                tx.send_to(bytes, rx.local_addr().unwrap()).unwrap();
                let mut buf = [0; MAX_PACKET + 1];
                let n = rx.recv(&mut buf).unwrap();
                pages.push(buf[..n].to_vec());
                count += 1;
            });
            assert!((1..=BURST).contains(&count));
            now += STEP;
        }
        let dropped = pages.remove(3);
        for bytes in pages.iter().rev() {
            for _ in 0..2 {
                receiver.receive(bytes, key, now, |_| panic!("incomplete world"));
            }
        }
        let encoded = serde_json::to_vec(&receiver.receipt().unwrap()).unwrap();
        let receipt = serde_json::from_slice::<Receipt>(&encoded).unwrap();
        assert_eq!(receipt.pages, image.header.all() ^ (1 << 3));
        assert!(receiver.installed.is_none());
        let mut retries = vec![];
        image.burst(receipt.pages, now + RESEND, key, |p| {
            retries.push(p.to_vec())
        });
        assert_eq!(retries, [dropped]);
        let mut installs = 0;
        for bytes in retries.iter().chain(&pages) {
            receiver.receive(bytes, key, now, |world| {
                assert_eq!(world, raw);
                installs += 1;
                true
            });
        }
        assert_eq!(installs, 1);
        assert_eq!(receiver.receipt().unwrap().pages, image.header.all());
        assert!(receiver.assembly.is_none());
    }

    #[test]
    fn hostile_sizes_wrong_connection_stale_and_invalid_data_never_advance_receipt() {
        let now = Instant::now();
        let page = |rev| {
            let mut bytes = vec![];
            Image::new(rev, b"world", now)
                .unwrap()
                .burst(0, now, 17, |p| bytes.extend(p));
            bytes
        };
        let mut r = Receiver::default();
        let frame = page(7);
        r.receive(&frame, 19, now, |_| panic!("wrong key"));
        for n in 0..frame.len() {
            r.receive(&frame[..n], 17, now, |_| panic!("truncated"));
        }
        let mut bad = frame.clone();
        bad[28..32].copy_from_slice(&u32::MAX.to_le_bytes());
        r.receive(&bad, 17, now, |_| panic!("oversized wire"));
        bad = frame.clone();
        bad[32] = u8::MAX;
        r.receive(&bad, 17, now, |_| panic!("bogus page"));
        bad = frame.clone();
        bad[HEADER] ^= 1;
        r.receive(&bad, 17, now, |_| panic!("bad digest"));
        bad[HEADER..HEADER + 4].copy_from_slice(&u32::MAX.to_le_bytes());
        let digest = xxh3_64_with_seed(&bad[HEADER..], 7);
        bad[20..28].copy_from_slice(&digest.to_le_bytes());
        r.receive(&bad, 17, now, |_| panic!("oversized output"));
        assert!(r.receipt().is_none());
        r.receive(&page(6), 17, now, |_| true);
        r.receive(&frame, 17, now, |_| false);
        assert_eq!(r.receipt().unwrap().revision, 6);
        r.receive(&frame, 17, now, |_| true);
        r.receive(&page(6), 17, now, |_| panic!("rollback"));
        assert_eq!(r.receipt().unwrap().revision, 7);
    }
}
