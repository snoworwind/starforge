//! Ephemeral ship-local movement and controls. Only State/Pilot refresh the
//! connection. Neither a cabin nor its sequence number enters the ledger.
use super::*;
use crew::{DENIED, INPUT};

const FRESH: Duration = Duration::from_millis(1500);

#[derive(Clone, Copy, Default, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::voyage) struct Cabin {
    pub enabled: bool,
    // Connection numbers, not the permanent expedition accounts. Zero
    // denotes the pilot's own ship.
    pub aboard: u32,
    pub local: Option<[f32; 4]>,
    pub park: Option<Position>,
    pub seated: bool,
    pub rest: Option<boarding::Place>,
    // Visual progress only. An old v3 sample with no transition still
    // carries its settled seat in rest.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub motion: Option<(boarding::Place, u8)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ride: Option<(boarding::LiftRide, u8)>,
    pub outside: bool,
    pub seal: u32,
    #[serde(rename = "h")]
    pub permit: u64,
    #[serde(rename = "e")]
    pub epoch: u64,
    /// 0 manual, 1 transfer, 2 descent, 3 ascent.
    #[serde(rename = "j")]
    pub transit: u8,
    #[serde(rename = "t")]
    pub destination: Option<usize>,
    pub busy: bool,
    pub controls: [i8; 5],
    pub brake: bool,
    pub landing: bool,
    pub lift: bool,
    pub boost: bool,
    pub station: Option<(u32, u8, u8)>,
    pub systems: rooms::Snapshot,
    pub ack: [(u32, u32); LIMIT - 1],
}

impl Cabin {
    pub(in crate::voyage) fn valid(&self) -> bool {
        self.transit <= 3
            && self.destination.is_none_or(|b| b < BODIES.len())
            && self.local.is_none_or(|[x, y, z, yaw]| {
                [x, y, z].iter().all(|v| v.abs() <= 36.) && yaw.abs() <= 4. * std::f32::consts::PI
            })
            && self.ride.is_none_or(|(ride, phase)| {
                !self.seated
                    && self.motion.is_none()
                    && self.rest.is_none()
                    && self.station.is_none()
                    && self.local.is_some_and(|p| ride.valid(phase, p))
            })
            && (self.motion.is_none() || self.rest.is_none())
            && self
                .rest
                .or(self.motion.map(|(place, _)| place))
                .is_none_or(|place| {
                    !self.seated
                        && !self.outside
                        && self.local.is_some_and(|local @ [x, y, z, _]| {
                            boarding::pressurized(local) && place.approach(Vec3::new(x, y, z))
                        })
                })
            && self.park.is_none_or(Position::valid)
            && self.controls.iter().all(|v| (-100..=100).contains(v))
            && self.station.is_none_or(|(serial, device, key)| {
                // Only a reply can set the high (denied) bit.
                (1..DENIED).contains(&serial)
                    && (device as usize) < rooms::STATIONS.len()
                    && (key < 5 || key == 255)
            })
            && self.ack.iter().enumerate().all(|(i, &(id, serial))| {
                (id, serial) == (0, 0)
                    || (id > 0
                        && serial & !DENIED != 0
                        && !self.ack[..i].iter().any(|&(prev, _)| prev == id))
            })
            && self.systems.valid()
    }
}

#[derive(Default)]
pub(super) struct Channel {
    announced: bool,
    previous_drain: Option<Instant>,
    backlog: bool,
    // Retain the last sequence until departure, even after a withdrawal or
    // timeout. A duplicate must never revive an old control input.
    sources: BTreeMap<u32, Stamp>,
}

struct Stamp {
    seq: u64,
    pending: bool,
}

impl Channel {
    // recv_from supplies no timestamp for time spent in the socket queue.
    // If the renderer stalled, wait for a complete drain and a new datagram
    // before using any of these samples for flight or forwarding them.
    pub(super) fn begin_drain(&mut self, now: Instant) {
        self.backlog |= self
            .previous_drain
            .replace(now)
            .is_some_and(|t| now.saturating_duration_since(t) >= INPUT);
    }
    pub(super) fn drained(&mut self) {
        self.backlog = false;
    }

    pub(super) fn receive(&mut self, s: &mut Squad, id: u32, seq: u64, state: Cabin, now: Instant) {
        // The corresponding pose may be one datagram behind. Do not let
        // cabin traffic invent a pilot, wind back, or advance the pose clock.
        let Some(peer) = s.peers.get(&id) else { return };
        if seq == 0
            || seq < peer.seq
            || seq > peer.seq.saturating_add(1)
            || now.duration_since(peer.received) >= FRESH
            || self.sources.get(&id).is_some_and(|last| seq <= last.seq)
            || state.aboard == id
            || !state.valid()
        {
            return;
        }
        self.sources.insert(id, Stamp { seq, pending: true });
        if state.enabled {
            let received = if self.backlog {
                now.checked_sub(INPUT + Duration::from_millis(1))
                    .unwrap_or(now)
            } else {
                now
            };
            s.cabins.insert(id, (state, received));
        } else {
            s.cabins.remove(&id);
        }
    }

    pub(super) fn expire(&mut self, s: &mut Squad, role: &Role, now: Instant) {
        let me = match role {
            Role::Guest { id, .. } => *id,
            _ => 1,
        };
        self.sources.retain(|id, _| s.peers.contains_key(id));
        s.cabins.retain(|id, (state, received)| {
            let Some(stamp) = self.sources.get_mut(id) else {
                return false;
            };
            // After a long render stall, a queued sample may still be useful
            // to draw the crew but must not arrive as a fresh helm input.
            let age = now.duration_since(*received);
            stamp.pending &= age < INPUT;
            age < FRESH
                && (state.aboard == 0 || state.aboard == me || s.peers.contains_key(&state.aboard))
        });
    }

    pub(super) fn publish(&mut self, s: &Squad, socket: &UdpSocket, role: &Role, seq: u64) {
        let local = if s.cabin.enabled && s.cabin.valid() {
            s.cabin
        } else {
            Cabin::default()
        };
        // Send one withdrawal on exit. Loss is covered by the same short
        // expiry as a stalled connection. Solo pilots send no cabin traffic.
        let announce = |addr, key, id| {
            if local.enabled || self.announced {
                send(
                    socket,
                    addr,
                    key,
                    Message::Cabin {
                        id,
                        seq,
                        state: local,
                    },
                );
            }
        };
        match role {
            Role::Joining { .. } => return,
            Role::Guest { addr, key, id, .. } => announce(*addr, *key, *id),
            Role::Host { members, .. } => {
                for (&to, member) in members {
                    announce(member.addr, member.key, 1);
                    // Coalesce bursts to one sample per source per step.
                    // Keep its sequence, never retime an old guest input.
                    for (&id, stamp) in &self.sources {
                        if stamp.pending && id != to {
                            let state = s.cabins.get(&id).map(|&(c, _)| c).unwrap_or_default();
                            send(
                                socket,
                                member.addr,
                                member.key,
                                Message::Cabin {
                                    id,
                                    seq: stamp.seq,
                                    state,
                                },
                            );
                        }
                    }
                }
            }
        }
        self.announced = local.enabled;
        for stamp in self.sources.values_mut() {
            stamp.pending = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{client, host, pose, ticks};
    use super::*;

    fn visitor(captain: u32) -> Cabin {
        Cabin {
            enabled: true,
            aboard: captain,
            local: Some([-2., ships::UPPER_DECK, -16., 0.5]),
            rest: Some(boarding::Place::Port),
            park: Some(Position::anchor(2)),
            controls: [-100, 40, 0, 12, 100],
            station: Some((7, 5, 255)),
            ..default()
        }
    }

    #[test]
    fn bounded_cabin_frame_and_field_validation() {
        let mut c = visitor(u32::MAX - 1);
        c.ack = std::array::from_fn(|i| (u32::MAX - i as u32, u32::MAX));
        c.station = Some((DENIED - 1, 5, 255));
        c.permit = u64::MAX;
        c.epoch = u64::MAX;
        c.seal = u32::MAX;
        c.destination = Some(8);
        c.transit = 1;
        assert!(c.valid());
        let bytes = serde_json::to_vec(&Packet {
            tag: u64::MAX,
            msg: Message::Cabin {
                id: u32::MAX,
                seq: u64::MAX,
                state: c,
            },
        })
        .unwrap();
        assert!(bytes.len() <= MAX_PACKET, "{} bytes", bytes.len());
        let packet: Packet = serde_json::from_slice(&bytes).unwrap();
        assert!(
            matches!(packet.msg, Message::Cabin {state, ..} if state.valid() && state.ack == c.ack)
        );
        assert!(!Cabin { seated: true, ..c }.valid());
        assert!(!Cabin { local: None, ..c }.valid());
        for station in [(0, 0, 0), (1, 6, 0), (1, 3, 5), (DENIED | 1, 1, 2)] {
            assert!(
                !Cabin {
                    station: Some(station),
                    ..c
                }
                .valid()
            );
        }
        assert!(
            !Cabin {
                controls: [i8::MIN; 5],
                ..c
            }
            .valid()
        );
        for value in [f32::NAN, f32::INFINITY, -36.1] {
            assert!(
                !Cabin {
                    local: Some([value, 1., 1., 0.]),
                    rest: None,
                    ..c
                }
                .valid()
            );
        }
        let mut park = c.park.unwrap();
        park.body = usize::MAX;
        assert!(
            !Cabin {
                park: Some(park),
                ..c
            }
            .valid()
        );
        c.ack[2] = c.ack[0];
        assert!(!c.valid());
        c.ack[2] = (1, DENIED);
        assert!(!c.valid());
    }

    #[test]
    fn lift_progress_requires_a_matching_pad_and_height_and_no_other_action() {
        let mut c = visitor(1);
        c.station = None;
        c.local = Some([0., ships::UPPER_DECK, -12., 0.]);
        c.ride = Some((boarding::LiftRide::InnerDown, 0));
        assert!(!c.valid());
        c.rest = None;
        assert!(c.valid());
        assert!(
            !Cabin {
                station: Some((1, 1, 1)),
                ..c
            }
            .valid()
        );
        assert!(!Cabin { local: None, ..c }.valid());
        assert!(
            !Cabin {
                local: Some([2., ships::UPPER_DECK, -12., 0.]),
                ..c
            }
            .valid()
        );
        c.ride = Some((boarding::LiftRide::InnerDown, 255));
        assert!(!c.valid());
        c.local = Some([0., ships::LOWER_DECK, -12., 0.]);
        assert!(c.valid());
        c.ride = Some((boarding::LiftRide::OuterDown, 0));
        assert!(!c.valid());
        c.local = Some([10.9, ships::LOWER_DECK, -12., 0.]);
        assert!(c.valid());
    }

    #[test]
    fn transition_requires_a_clear_aisle_and_cannot_claim_a_seat() {
        use boarding::Place::*;
        let old = serde_json::to_value(visitor(1)).unwrap();
        assert!(old.get("motion").is_none());
        let mut c: Cabin = serde_json::from_value(old).unwrap();
        assert!(c.valid() && c.motion.is_none());
        c.motion = Some((Port, 255));
        assert!(!c.valid());
        c.rest = None;
        assert!(c.valid());
        for bad in [
            Cabin { outside: true, ..c },
            Cabin { seated: true, ..c },
            Cabin { local: None, ..c },
            Cabin {
                motion: Some((Lower, 0)),
                ..c
            },
            Cabin {
                local: Some([-2., 30., -16., 0.]),
                ..c
            },
            Cabin {
                local: Some([-2.418, ships::UPPER_DECK, -17.84, 0.]),
                ..c
            },
        ] {
            assert!(!bad.valid());
        }
    }

    #[test]
    fn guest_captain_receives_crew_and_relays_acknowledgments_over_udp() {
        let mut h = host();
        let mut crew: Vec<_> = (1..LIMIT)
            .map(|_| {
                let mut g = client(&h);
                g.join();
                g.office.readout(2, 0, true);
                g
            })
            .collect();
        h.office.readout(2, 0, false);
        let p = pose();
        let mut t = Instant::now();
        ticks(&mut h, &mut crew, p, p, &mut t);
        let ledger = h.office.state();
        let captain = crew[0].peer_id().unwrap();
        let mut ack = [(1, 7); LIMIT - 1];
        h.cabin = visitor(captain);
        for (i, g) in crew.iter_mut().enumerate().skip(1) {
            let id = g.peer_id().unwrap();
            g.cabin = visitor(captain);
            g.cabin.station = Some((id, 2, 3));
            ack[i] = (id, id);
        }
        crew[0].cabin = Cabin {
            enabled: true,
            seated: true,
            ack,
            ..default()
        };
        ticks(&mut h, &mut crew, p, p, &mut t);
        for s in crew.iter().chain([&h]) {
            assert_eq!(s.cabins.len(), LIMIT - 1);
            assert!(!s.cabins.contains_key(&s.peer_id().unwrap()));
            assert_eq!(s.office.state(), ledger);
            for (&id, (state, _)) in &s.cabins {
                if id == captain {
                    assert!(state.seated && state.ack == ack);
                } else {
                    assert_eq!(state.aboard, captain);
                    assert_eq!(state.rest, Some(boarding::Place::Port));
                    assert_eq!(
                        state.station,
                        if id == 1 {
                            Some((7, 5, 255))
                        } else {
                            Some((id, 2, 3))
                        }
                    );
                }
            }
        }

        // Withdrawal and departure must work before the expiry timer.
        let visitor = crew[1].peer_id().unwrap();
        crew[1].cabin = default();
        ticks(&mut h, &mut crew, p, p, &mut t);
        assert!(!h.cabins.contains_key(&visitor));
        assert!(!crew[2].cabins.contains_key(&visitor));
        crew[0].leave();
        assert!(!crew[0].cabin.enabled && crew[0].cabins.is_empty());
        ticks(&mut h, &mut crew, p, p, &mut t);
        assert!(h.cabins.is_empty() && crew.iter().all(|g| g.cabins.is_empty()));
        h.leave();
        assert!(!h.cabin.enabled && h.cabins.is_empty());
    }

    #[test]
    fn a_stalled_receiver_requires_a_fresh_packet_before_actuation() {
        let mut h = host();
        let mut g = client(&h);
        g.join();
        let mut t = Instant::now();
        let p = pose();
        ticks(&mut h, std::slice::from_mut(&mut g), p, p, &mut t);
        let id = g.peer_id().unwrap();
        g.cabin = Cabin {
            landing: true,
            seal: 42,
            ..visitor(1)
        };
        g.poll(p, t + STEP);
        t += INPUT + STEP;
        h.poll(p, t);
        let (stale, stamp) = h.cabins[&id];
        assert!(stale.landing && t.duration_since(stamp) > INPUT);
        t += STEP;
        g.poll(p, t);
        h.poll(p, t);
        assert_eq!(h.cabins[&id].1, t);
    }
    #[test]
    fn spoofed_stale_and_lost_cabin_datagrams_do_not_keep_inputs_alive() {
        let mut h = host();
        let mut guests = [client(&h), client(&h)];
        for g in &mut guests {
            g.join();
        }
        let mut t = Instant::now();
        let p = pose();
        ticks(&mut h, &mut guests, p, p, &mut t);
        let [pilot, observer] = &mut guests;
        let link = pilot.link.as_ref().unwrap();
        let Role::Guest { addr, key, id, .. } = link.role else {
            unreachable!()
        };
        let seq = link.seq + 1;
        let frame = |id, seq, state| Message::Cabin { id, seq, state };
        let post = |msg| send(&link.socket, addr, key, msg);
        let c = Cabin {
            motion: Some((boarding::Place::Port, 127)),
            rest: None,
            ..visitor(1)
        };
        post(frame(observer.peer_id().unwrap(), seq, c));
        send(&link.socket, addr, key ^ 1, frame(id, seq, c));
        post(frame(id, u64::MAX, c));
        post(frame(
            id,
            seq,
            Cabin {
                controls: [101; 5],
                ..c
            },
        ));
        h.poll(p, t);
        assert!(h.cabins.is_empty());

        // A cabin can beat its own State to the host. Neither frame extends
        // the freshness of the other, even when the host has more ticks.
        post(frame(id, seq, c));
        t += STEP;
        h.poll(p, t);
        observer.poll(p, t);
        let received = t;
        assert_eq!(h.cabins[&id].1, received);
        assert_eq!(observer.cabins[&id].0.controls, c.controls);
        assert_eq!(observer.cabins[&id].0.motion, c.motion);
        assert_eq!(observer.cabins[&id].0.rest, None);
        assert_eq!(h.peers[&id].seq, seq - 1);

        post(frame(id, seq - 1, default()));
        post(frame(id, seq, default()));
        post(Message::State {
            seq,
            pose: p,
            receipt: None,
        });
        t += REPORT;
        h.poll(p, t);
        observer.poll(p, t);
        assert_eq!(h.cabins[&id].1, received);
        assert_eq!(observer.cabins[&id].1, received);

        t = received + FRESH;
        h.poll(p, t);
        observer.poll(p, t);
        assert!(!h.cabins.contains_key(&id) && !observer.cabins.contains_key(&id));
        assert!(h.peers.contains_key(&id) && observer.peers.contains_key(&id));
        post(frame(id, seq, c));
        h.poll(p, t);
        assert!(h.cabins.is_empty());

        // Receive between host send ticks, then miss several ticks. The
        // observer should see the pilot but never act on the queued input.
        post(Message::State {
            seq: seq + 1,
            pose: p,
            receipt: None,
        });
        post(frame(id, seq + 1, c));
        h.poll(p, t);
        t += INPUT + STEP;
        h.poll(p, t);
        observer.poll(p, t);
        assert!(h.cabins.contains_key(&id));
        assert_eq!(observer.peers[&id].seq, seq + 1);
        assert!(!observer.cabins.contains_key(&id));
    }
}
