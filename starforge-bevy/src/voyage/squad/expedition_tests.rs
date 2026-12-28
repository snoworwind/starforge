//! Drive both desks over loopback, including the return trip of each receipt.
use super::tests::{client, host, pose, ticks};
use super::*;
use serde_json::{Value, json};

fn sync_world(h: &mut Squad, g: &mut Squad, now: &mut Instant) -> Value {
    let p = pose();
    ticks(h, std::slice::from_mut(g), p, p, now);
    assert!(g.connected() && !g.office.waiting() && !g.office.pending());
    let world = h.office.state();
    assert_eq!(g.office.state(), world);
    world
}

fn earth_room(scans: u32) -> (Squad, Squad, Instant) {
    let mut h = host();
    let mut g = client(&h);
    g.join();
    h.office.readout(2, 0, false);
    g.office.readout(2, scans, true);
    let mut now = Instant::now();
    sync_world(&mut h, &mut g, &mut now);
    assert_eq!(g.office.me(), 2);
    (h, g, now)
}

fn guest_order(h: &mut Squad, g: &mut Squad, now: &mut Instant, order: Value) -> Value {
    g.office.issue(order);
    assert!(g.office.pending());
    sync_world(h, g, now)
}

#[test]
fn escrow_sale_beats_a_recall_in_transit_and_settles_once_over_udp() {
    let (mut h, mut g, mut now) = earth_room(0);
    // Earth's first two water crates cost 15 and 19 CR.
    let buy = json!({"Economy": {"Trade": {"body": 2, "item": 0, "n": 2, "total": 34}}});
    let bought = guest_order(&mut h, &mut g, &mut now, buy);
    assert_eq!(bought["pilots"]["2"]["credits"], 166);
    assert_eq!(bought["economy"]["holds"]["2"]["cargo"][0], 2);

    let post = json!({"Economy": {"Post": {"item": 0, "n": 2, "unit": 30}}});
    let listed = guest_order(&mut h, &mut g, &mut now, post);
    assert!(!g.office.loaded());
    let offers = &listed["economy"]["offers"];
    assert_eq!(offers.as_array().unwrap().len(), 1);
    assert_eq!(offers[0]["seller"], 2);
    assert_eq!(offers[0]["basis"], 34);
    let serial = offers[0]["serial"].as_u64().unwrap();

    // Both saw the same quote. Send the recall, then buy before the host
    // polls its socket, so the incoming request carries the old revision.
    let recall = json!({"Economy": {"Recall": serial}});
    g.office.issue(recall.clone());
    assert!(g.office.pending());
    now += REPORT;
    g.poll(pose(), now);
    h.office.issue(json!({"Economy": {"Take": serial}}));
    let sold = sync_world(&mut h, &mut g, &mut now);
    assert_eq!(sold["economy"]["offers"], json!([]));
    assert_eq!(sold["economy"]["holds"]["1"]["cargo"][0], 2);
    assert_eq!(sold["economy"]["holds"]["1"]["basis"][0], 60);
    assert_eq!(sold["pilots"]["1"]["credits"], 140);
    assert_eq!(sold["pilots"]["2"]["credits"], 226);
    assert!(h.office.loaded() && !g.office.loaded());

    // Even a new request at the latest revision can't reclaim the sold lot.
    assert_eq!(guest_order(&mut h, &mut g, &mut now, recall), sold);
}

#[test]
fn timeout_reopens_only_unfiled_science_stations_over_udp() {
    let (mut h, mut g, mut now) = earth_room(1);
    let earth = json!({"Science": {"Claim": 0}});
    let moon = json!({"Science": {"Claim": 1}});
    let file = json!({"Science": {"File": 0}});
    let claimed = guest_order(&mut h, &mut g, &mut now, earth.clone());
    assert_eq!(claimed["science"]["slots"][0]["pilot"], 2);
    // The old Earth scan predates the assignment. A fresh one can travel
    // with the submission in the same report.
    assert_eq!(guest_order(&mut h, &mut g, &mut now, file.clone()), claimed);
    g.office.readout(2, 2, true);
    let filed = guest_order(&mut h, &mut g, &mut now, file);
    assert_eq!(filed["science"]["slots"][0]["filed"], true);

    let assigned = guest_order(&mut h, &mut g, &mut now, moon.clone());
    assert_eq!(assigned["science"]["slots"][1]["pilot"], 2);
    h.office.issue(moon.clone());
    assert_eq!(h.office.state(), assigned);

    // Lose the socket without a Leave packet. The ledger must retain the
    // first observer's signature while allowing a new observer at the Moon.
    g.link = None;
    now += TIMEOUT + STEP;
    h.poll(pose(), now);
    assert!(h.peers.is_empty());
    h.office.issue(earth);
    assert_eq!(h.office.state(), assigned);
    h.office.issue(moon);
    g.join();
    // join() uses the wall clock. Start its timeout on the advanced clock.
    let Role::Joining { since, .. } = &mut g.link.as_mut().unwrap().role else {
        unreachable!()
    };
    *since = now;
    g.office.readout(2, 2, true);
    let resumed = sync_world(&mut h, &mut g, &mut now);
    assert_eq!(g.office.me(), 2);
    assert_eq!(resumed["science"]["slots"][0], filed["science"]["slots"][0]);
    assert_eq!(resumed["science"]["slots"][1]["pilot"], 1);
}

fn sync_crew(h: &mut Squad, guests: &mut [Squad], now: &mut Instant) -> Value {
    let p = pose();
    ticks(h, guests, p, p, now);
    let world = h.office.state();
    assert_eq!(h.peers.len(), guests.len());
    for g in guests.iter() {
        assert!(g.connected() && !g.office.waiting() && !g.office.pending());
        assert_eq!(g.peers.len(), guests.len());
        assert_eq!(g.office.state(), world);
    }
    world
}

#[test]
fn eight_pilots_share_a_guest_bridge_and_keep_flying_after_one_leaves_over_udp() {
    let mut h = host();
    h.office.readout(2, 1, false);
    let mut guests: Vec<_> = (2..=8)
        .map(|scans| {
            let mut g = client(&h);
            g.join();
            g.office.readout(2, scans, true);
            g
        })
        .collect();
    let mut now = Instant::now();
    let initial = sync_crew(&mut h, &mut guests, &mut now);
    assert_eq!(initial["pilots"].as_object().unwrap().len(), 8);

    // Distinct counters expose swapped reports even with identical poses.
    let (_, bytes) = h.office.snapshot(1).unwrap();
    let image: Value = serde_json::from_slice(&bytes).unwrap();
    let reports = &image["live"]["online"];
    assert_eq!(reports.as_object().unwrap().len(), 8);
    assert_eq!(reports["1"]["n"], 1);
    let roles = [3, 2, 1, 3, 1, 2, 3];
    for (i, g) in guests.iter_mut().enumerate() {
        let id = g.office.me();
        assert_eq!(image["peers"][g.peer_id().unwrap().to_string()], id);
        assert_eq!(reports[id.to_string()]["n"], i + 2);
        g.office.set_role(roles[i]);
        assert!(g.office.pending());
    }
    let assigned = sync_crew(&mut h, &mut guests, &mut now);
    assert_eq!(assigned["rev"], initial["rev"].as_u64().unwrap() + 7);
    for (g, role) in guests.iter().zip(roles) {
        assert_eq!(g.office.my_role(), Some(role));
    }

    let captain = guests[0].office.me();
    guests[0].office.issue(json!({"Bridge": {"Open": true}}));
    sync_crew(&mut h, &mut guests, &mut now);
    // Both saw the same revision. Only one boarding request can commit
    // against it. The other can retry after receiving the newer ledger.
    let board = json!({"Bridge": {"Board": captain}});
    for g in &mut guests[1..=2] {
        g.office.issue(board.clone());
        assert!(g.office.pending());
    }
    let first = sync_crew(&mut h, &mut guests, &mut now);
    let seats = first["fleet"]["berths"].as_object().unwrap();
    assert_eq!(seats.len(), 1);
    for g in &mut guests[1..=2] {
        if !seats.contains_key(&g.office.me().to_string()) {
            g.office.issue(board.clone());
        }
    }
    let boarded = sync_crew(&mut h, &mut guests, &mut now);
    let engineer = guests[1].office.me().to_string();
    let scientist = guests[2].office.me().to_string();
    assert_eq!(boarded["fleet"]["berths"][&engineer], captain);
    assert_eq!(boarded["fleet"]["berths"][&scientist], captain);

    let power = json!({"Bridge": {"Power": [captain,1]}});
    guests[2].office.issue(power.clone());
    assert_eq!(sync_crew(&mut h, &mut guests, &mut now), boarded);
    guests[1].office.issue(power);
    let powered = sync_crew(&mut h, &mut guests, &mut now);
    assert_eq!(powered["fleet"]["power"][captain.to_string()], 1);

    let mut departing = guests.remove(2);
    let conn = departing.peer_id().unwrap();
    departing.leave();
    let remaining = sync_crew(&mut h, &mut guests, &mut now);
    assert!(!h.peers.contains_key(&conn));
    assert!(guests.iter().all(|g| !g.peers.contains_key(&conn)));
    assert!(remaining["fleet"]["berths"][&scientist].is_null());
    assert_eq!(remaining["fleet"]["berths"][&engineer], captain);
    assert_eq!(remaining["fleet"]["power"], powered["fleet"]["power"]);
    assert_eq!(remaining["pilots"], powered["pilots"]);
    guests[1]
        .office
        .issue(json!({"Bridge": {"Power": [captain,2]}}));
    let cooled = sync_crew(&mut h, &mut guests, &mut now);
    assert_eq!(cooled["fleet"]["power"][captain.to_string()], 2);
}

#[test]
fn reordered_request_waits_for_its_own_pose_without_rewinding_the_relay_over_udp() {
    let (mut h, mut g, mut now) = earth_room(0);
    g.office
        .issue(json!({"Economy": {"Trade": {"body": 2, "item": 0, "n": 2, "total": 34}}}));
    let body = String::from_utf8(g.office.request().unwrap()).unwrap();
    let link = g.link.as_mut().unwrap();
    let Role::Guest {
        addr,
        key,
        id,
        ref world,
        ..
    } = link.role
    else {
        unreachable!()
    };
    let seq = link.seq + 1;
    link.seq += 2;
    let state = |seq, pose| Message::State {
        seq,
        pose,
        receipt: world.receipt(),
    };
    let earth = pose();
    let moon = Pose::local(&Passport::preview("moon", false), &Flight::default());
    let initial = h.office.state();
    now += REPORT;
    send(&link.socket, addr, key, Message::Request { seq, body });
    h.poll(earth, now);
    assert_eq!(h.office.state(), initial);
    send(&link.socket, addr, key, state(seq + 1, moon));
    h.poll(earth, now);
    assert_eq!(h.office.state(), initial);
    assert_eq!(h.peers[&id].seq, seq + 1);

    // The original Earth pose arrives behind the Moon pose. Check the
    // charge before the guest has a chance to retry the order.
    now += STEP;
    send(&link.socket, addr, key, state(seq, earth));
    h.poll(earth, now);
    let bought = h.office.state();
    assert_eq!(bought["pilots"]["2"]["credits"], 166);
    assert_eq!(h.peers[&id].pose.ship.body, moon.ship.body);
    assert_eq!(h.peers[&id].seq, seq + 1);
    assert_eq!(sync_world(&mut h, &mut g, &mut now), bought);
}

#[test]
fn earth_and_moon_complete_an_entire_chapter_with_a_split_vote_over_udp() {
    let mut h = host();
    let mut g = client(&h);
    g.join();
    let mut t = Instant::now();
    let mut earth = Passport::preview("earth", false);
    let mut moon = Passport::preview("moon", false);
    let mut helm = Flight::default();
    let mut wing = Flight::default();
    let p = Pose::local(&earth, &helm);
    let q = Pose::local(&moon, &wing);
    coop::update(&mut h, &mut earth, &mut helm);
    // First handshake. Only after Welcome is the player a guest.
    ticks(&mut h, std::slice::from_mut(&mut g), p, q, &mut t);
    coop::update(&mut g, &mut moon, &mut wing);
    let mut flush = |h: &mut Squad, g: &mut Squad| {
        ticks(h, std::slice::from_mut(g), p, q, &mut t);
        assert!(!g.office.pending() && !g.office.waiting());
        assert_eq!(h.office.state(), g.office.state());
    };
    flush(&mut h, &mut g);
    h.office.issue(json!({"Science":{"Claim":0}}));
    flush(&mut h, &mut g);
    g.office.issue(json!({"Science":{"Claim":1}}));
    flush(&mut h, &mut g);
    let _ = missions::scan(&mut earth.log);
    let _ = missions::scan(&mut moon.log);
    coop::update(&mut h, &mut earth, &mut helm);
    coop::update(&mut g, &mut moon, &mut wing);
    h.office.issue(json!({"Science":{"File":0}}));
    flush(&mut h, &mut g);
    g.office.issue(json!({"Science":{"File":1}}));
    flush(&mut h, &mut g);
    assert_eq!(g.office.state()["science"]["slots"][1]["filed"], true);
    let personal = serde_json::to_vec(&moon.log).unwrap();
    g.office.issue(json!({"Science":{"Align":1081}}));
    flush(&mut h, &mut g);
    g.office.issue(json!({"Science":{"Locate":1}}));
    flush(&mut h, &mut g);
    h.office.issue(json!({"Science":{"Vote":0}}));
    h.office.issue(json!({"Science":"Seal"}));
    assert_eq!(h.office.state()["science"]["round"], 0);
    flush(&mut h, &mut g);
    g.office.issue(json!({"Science":{"Vote":1}}));
    flush(&mut h, &mut g);
    h.office.issue(json!({"Science":"Seal"}));
    flush(&mut h, &mut g);
    let result = h.office.state();
    assert_eq!(result["science"]["round"], 1);
    assert_eq!(result["science"]["book"][0]["choice"], 1);
    assert_eq!(result["pilots"]["1"]["credits"], 265);
    assert_eq!(result["pilots"]["2"]["credits"], 310);
    assert_eq!(personal, serde_json::to_vec(&moon.log).unwrap());
}

#[test]
fn a_missing_receipt_times_out_despite_live_pilots_and_does_not_charge_again() {
    let (mut h, mut g, mut t) = earth_room(0);
    g.office
        .issue(json!({"Economy":{"Trade":{"body":2,"item":0,"n":2,"total":34}}}));
    let p = pose();
    t += REPORT;
    g.poll(p, t);
    h.poll(p, t);
    assert_eq!(h.office.state()["pilots"]["2"]["credits"], 166);
    for i in 1..=17 {
        // Drop the whole burst on this connection and relay just the pilot heartbeat.
        let mut bytes = [0; MAX_PACKET + 1];
        let l = g.link.as_ref().unwrap();
        while l.socket.recv_from(&mut bytes).is_ok() {}
        let l = h.link.as_ref().unwrap();
        let Role::Host { members, .. } = &l.role else {
            unreachable!()
        };
        let m = members.values().next().unwrap();
        send(
            &l.socket,
            m.addr,
            m.key,
            Message::Pilot {
                id: 1,
                name: "晴空".into(),
                seq: 1000 + i,
                pose: p,
            },
        );
        t += Duration::from_secs(1);
        g.poll(p, t);
        h.poll(p, t);
        if !g.online() {
            break;
        }
        assert!(g.office.pending());
    }
    assert!(!g.online() && !g.office.pending() && g.status.contains("回执超时"));
    g.join();
    let Role::Joining { since, .. } = &mut g.link.as_mut().unwrap().role else {
        unreachable!()
    };
    *since = t;
    g.office.readout(2, 0, true);
    let w = sync_world(&mut h, &mut g, &mut t);
    assert_eq!(g.office.me(), 2);
    assert_eq!(w["pilots"]["2"]["credits"], 166);
    assert_eq!(w["economy"]["holds"]["2"]["cargo"][0], 2);
}
