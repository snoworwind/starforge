//! Framed chunk codec adapted from `horizon-chunk-codec/src/lib.rs`, paired with
//! `horizon-chunk-store::sector::SectorStore` for crash-safe region persistence.
//!
//! Wire format per record stored in `SectorStore`:
//! `[magic: 4 bytes "SFCH"][version: u8 = 1][codec: u8 (0=Raw, 1=Lz4)][payload...][xxh3_64: 8 bytes LE]`

use std::collections::HashMap;
use std::fmt;
use std::io;
use std::path::Path;
use std::sync::Arc;

use horizon_chunk_store::sector::{SectorOptions, SectorStore};
use horizon_chunk_store::vfs::{RealVfs, SyncMode};
use horizon_chunk_store::{KIND_CHUNK, Key, RecordStore};
use xxhash_rust::xxh3::xxh3_64;

pub const RECORD_MAGIC: [u8; 4] = *b"SFCH";
pub const RECORD_VERSION: u8 = 1;
pub const HEADER_LEN: usize = 6;
pub const TRAILER_LEN: usize = 8;

/// Compression algorithm tag (mirrors `horizon-chunk-codec::Codec`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Codec {
    None = 0,
    Lz4 = 1,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CodecError {
    Truncated,
    BadMagic,
    UnsupportedVersion(u8),
    UnknownCodec(u8),
    ChecksumMismatch { expected: u64, actual: u64 },
    DecompressFailed(String),
}

impl fmt::Display for CodecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Truncated => write!(f, "chunk record truncated"),
            Self::BadMagic => write!(f, "chunk record bad magic"),
            Self::UnsupportedVersion(v) => write!(f, "unsupported chunk record version {v}"),
            Self::UnknownCodec(c) => write!(f, "unknown chunk codec tag {c}"),
            Self::ChecksumMismatch { expected, actual } => {
                write!(
                    f,
                    "chunk xxh3 mismatch: expected {expected:#x}, got {actual:#x}"
                )
            }
            Self::DecompressFailed(e) => write!(f, "chunk decompression failed: {e}"),
        }
    }
}

impl std::error::Error for CodecError {}

/// Frame raw chunk bytes with header, optional LZ4 compression, and trailing XXH3-64 checksum.
pub fn encode_frame(raw: &[u8], codec: Codec) -> Vec<u8> {
    let (actual_codec, body): (Codec, Vec<u8>) = match codec {
        Codec::None => (Codec::None, raw.to_vec()),
        Codec::Lz4 => {
            let compressed = lz4_flex::compress_prepend_size(raw);
            if compressed.len() < raw.len() {
                (Codec::Lz4, compressed)
            } else {
                (Codec::None, raw.to_vec())
            }
        }
    };
    let mut out = Vec::with_capacity(HEADER_LEN + body.len() + TRAILER_LEN);
    out.extend_from_slice(&RECORD_MAGIC);
    out.push(RECORD_VERSION);
    out.push(actual_codec as u8);
    out.extend_from_slice(&body);
    let hash = xxh3_64(&out);
    out.extend_from_slice(&hash.to_le_bytes());
    out
}

/// Verify XXH3-64 checksum and decode a framed chunk record.
pub fn decode_frame(framed: &[u8]) -> Result<Vec<u8>, CodecError> {
    if framed.len() < HEADER_LEN + TRAILER_LEN {
        return Err(CodecError::Truncated);
    }
    let body_end = framed.len() - TRAILER_LEN;
    let payload_with_header = &framed[..body_end];
    let expected = u64::from_le_bytes(framed[body_end..].try_into().unwrap());
    let actual = xxh3_64(payload_with_header);
    if expected != actual {
        return Err(CodecError::ChecksumMismatch { expected, actual });
    }
    if payload_with_header[0..4] != RECORD_MAGIC {
        return Err(CodecError::BadMagic);
    }
    let ver = payload_with_header[4];
    if ver != RECORD_VERSION {
        return Err(CodecError::UnsupportedVersion(ver));
    }
    let body = &payload_with_header[HEADER_LEN..];
    match payload_with_header[5] {
        0 => Ok(body.to_vec()),
        1 => lz4_flex::decompress_size_prepended(body)
            .map_err(|e| CodecError::DecompressFailed(e.to_string())),
        other => Err(CodecError::UnknownCodec(other)),
    }
}

/// Check if a raw record buffer begins with the Starforge chunk frame magic.
#[inline]
pub fn is_chunk_record(bytes: &[u8]) -> bool {
    bytes.len() >= HEADER_LEN + TRAILER_LEN && bytes[0..4] == RECORD_MAGIC
}

/// Encode RLE `[run, id]` u16 pairs into a framed LZ4+XXH3 byte record.
pub fn encode_rle_u16(pairs: &[u16]) -> Vec<u8> {
    let mut raw = Vec::with_capacity(pairs.len() * 2);
    for &v in pairs {
        raw.extend_from_slice(&v.to_le_bytes());
    }
    encode_frame(&raw, Codec::Lz4)
}

/// Decode a framed byte record back into RLE `[run, id]` u16 pairs.
pub fn decode_rle_u16(framed: &[u8]) -> Result<Vec<u16>, CodecError> {
    let raw = decode_frame(framed)?;
    let (words, extra) = raw.as_chunks::<2>();
    if !extra.is_empty() {
        return Err(CodecError::Truncated);
    }
    Ok(words.iter().copied().map(u16::from_le_bytes).collect())
}

/// Ergonomic wrapper around `horizon-chunk-store::sector::SectorStore` for Starforge worlds.
pub struct ChunkSectorDb {
    store: SectorStore,
}

impl ChunkSectorDb {
    pub fn open(dir: &Path) -> io::Result<Self> {
        std::fs::create_dir_all(dir)?;
        let vfs = Arc::new(RealVfs::new(SyncMode::Full));
        let opts = SectorOptions {
            commit_each_flush: true,
            recover_whole_regions: true,
            ..Default::default()
        };
        let store = SectorStore::open(vfs, dir, opts)?;
        Ok(Self { store })
    }

    pub fn save_mods_batch(&self, mods: &HashMap<String, Vec<u16>>) -> io::Result<usize> {
        let mut encoded: Vec<(Key, Vec<u8>)> = Vec::with_capacity(mods.len());
        let mut live_keys = std::collections::HashSet::with_capacity(mods.len());
        for (k, pairs) in mods {
            let Some((cx_s, cz_s)) = k.split_once(',') else {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("invalid chunk mod key: {k}"),
                ));
            };
            let (Ok(cx), Ok(cz)) = (cx_s.parse::<i32>(), cz_s.parse::<i32>()) else {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("invalid chunk coordinates in key: {k}"),
                ));
            };
            let key = Key::chunk(cx, cz);
            live_keys.insert(key);
            encoded.push((key, encode_rle_u16(pairs)));
        }
        let stale_keys: Vec<Key> = self
            .store
            .keys(KIND_CHUNK)?
            .into_iter()
            .filter(|k| !live_keys.contains(k))
            .collect();
        let mut batch: Vec<(Key, Option<&[u8]>)> =
            Vec::with_capacity(encoded.len() + stale_keys.len());
        for (k, v) in &encoded {
            batch.push((*k, Some(v.as_slice())));
        }
        for k in stale_keys {
            batch.push((k, None));
        }
        if !batch.is_empty() {
            self.store.write(&batch)?;
            self.store.sync()?;
        }
        Ok(encoded.len())
    }

    pub fn load_all_mods(&self) -> io::Result<HashMap<String, Vec<u16>>> {
        let mut out = HashMap::new();
        for key in self.store.keys(KIND_CHUNK)? {
            if let Some(bytes) = self.store.read(key)?
                && let Ok(pairs) = decode_rle_u16(&bytes)
            {
                out.insert(format!("{},{}", key.x, key.z), pairs);
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_lz4_and_corruption_detection() {
        let mut voxels = vec![0u8; 24_576];
        for i in 0..8192 {
            voxels[i] = (i % 7) as u8;
        }
        let mut framed = encode_frame(&voxels, Codec::Lz4);
        assert!(is_chunk_record(&framed));
        assert!(framed.len() < voxels.len());
        let decoded = decode_frame(&framed).unwrap();
        assert_eq!(decoded, voxels);

        // Flip a bit and confirm XXH3 catches corruption.
        framed[10] ^= 0x01;
        assert!(matches!(
            decode_frame(&framed),
            Err(CodecError::ChecksumMismatch { .. })
        ));
    }

    #[test]
    fn roundtrip_rle_with_sector_store() {
        let tmp = std::env::temp_dir().join(format!("sf_chunk_codec_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let db = ChunkSectorDb::open(&tmp).unwrap();
        let mut mods = HashMap::new();
        mods.insert("3,-5".to_string(), vec![4096u16, 1, 2048, 2, 18432, 0]);
        mods.insert("-12,7".to_string(), vec![24576u16, 3]);
        assert_eq!(db.save_mods_batch(&mods).unwrap(), 2);
        let loaded = db.load_all_mods().unwrap();
        assert_eq!(loaded, mods);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn save_mods_batch_purges_removed_chunks() {
        let tmp = std::env::temp_dir().join(format!("sf_chunk_purge_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let db = ChunkSectorDb::open(&tmp).unwrap();
        let mut mods = HashMap::new();
        mods.insert("1,2".to_string(), vec![10u16, 1]);
        mods.insert("3,4".to_string(), vec![20u16, 2]);
        assert_eq!(db.save_mods_batch(&mods).unwrap(), 2);

        // Removing a chunk must delete it from SectorStore instead of resurrecting on load.
        mods.remove("1,2");
        assert_eq!(db.save_mods_batch(&mods).unwrap(), 1);
        let loaded = db.load_all_mods().unwrap();
        assert_eq!(loaded, mods);

        // Clearing all chunks must empty SectorStore completely.
        mods.clear();
        assert_eq!(db.save_mods_batch(&mods).unwrap(), 0);
        assert!(db.load_all_mods().unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn save_mods_batch_rejects_malformed_key() {
        let tmp = std::env::temp_dir().join(format!("sf_chunk_badkey_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let db = ChunkSectorDb::open(&tmp).unwrap();
        let mut mods = HashMap::new();
        mods.insert("not_a_chunk_key".to_string(), vec![10u16, 1]);
        assert!(db.save_mods_batch(&mods).is_err());
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
