use super::*;
use Action::*;

fn crew() -> (World, Live) {
    let mut w = World::default();
    let mut live = Live::default();
    for id in 1..=3 {
        w.pilots.insert(id, Pilot::new(format!("值班 {id}")));
        live.online.insert(id, Report::default());
    }
    (w, live)
}

fn measured(task: Task, scans: u32) -> Report {
    let body = task.body();
    let site = task.site();
    let bit = 1 << body;
    let flag = site.map_or(0, |i| sites::flag(body, i));
    Report {
        body,
        site,
        scans,
        flight: site.is_none(),
        landed: site.is_some(),
        eva: site.is_some(),
        port: site.is_none(),
        scan_body: Some(body),
        scan_site: site,
        orbital: bit,
        pulse: bit,
        spectrum: bit,
        samples: if site.is_some() { bit } else { 0 },
        sites: flag,
        arrays: flag,
        ..default()
    }
}

fn ok(w: &mut World, live: &Live, id: Id, action: Action) {
    apply(w, id, live, action).unwrap();
    assert!(valid(w));
}

fn file(w: &mut World, live: &mut Live, id: Id, i: u8) {
    ok(w, live, id, Claim(i));
    let scans = live.online[&id].scans;
    let task = w.science.case().stations[usize::from(i)];
    live.online.insert(id, measured(task, scans + 1));
    ok(w, live, id, File(i));
}

#[test]
fn first_packet_requires_current_local_measurement() {
    let (mut w, mut live) = crew();
    let a = Task::Orbit(2);
    live.online.insert(1, measured(a, 4));
    ok(&mut w, &live, 1, Claim(0));
    for action in [
        Claim(0),
        Claim(2),
        File(0),
        File(255),
        Release(2),
        Locate(1),
        Vote(1),
        Seal,
    ] {
        assert!(apply(&mut w, 1, &live, action).is_err());
    }
    assert!(apply(&mut w, 2, &live, File(0)).is_err());
    let fresh = measured(a, 5);
    for r in [
        Report {
            scan_body: Some(3),
            ..fresh
        },
        Report {
            scan_site: Some(0),
            ..fresh
        },
        Report {
            flight: false,
            ..fresh
        },
        Report {
            port: false,
            ..fresh
        },
        Report {
            orbital: 0,
            ..fresh
        },
    ] {
        live.online.insert(1, r);
        assert!(apply(&mut w, 1, &live, File(0)).is_err());
    }
    let note = w.science.case().letters[0];
    assert!(cards(&w, 1, &live)[1].text.contains(note));
    assert!(!cards(&w, 2, &live)[1].text.contains(note));
    live.online.insert(1, fresh);
    ok(&mut w, &live, 1, File(0));
    assert!(cards(&w, 2, &live)[1].text.contains(note));
    assert!(apply(&mut w, 1, &live, File(0)).is_err());
    assert!(apply(&mut w, 1, &live, Release(0)).is_err());
}

#[test]
fn landing_and_instrument_records_are_not_interchangeable() {
    let t = Task::Array(3, 1);
    let r = measured(t, 5);
    assert!(t.check(&r, 4).is_ok());
    for q in [
        Report { eva: false, ..r },
        Report {
            scan_site: Some(0),
            ..r
        },
        Report { site: Some(2), ..r },
        Report {
            arrays: sites::flag(3, 0),
            ..r
        },
        Report { samples: 0, ..r },
        Report { sites: 0, ..r },
    ] {
        assert!(t.check(&q, 4).is_err());
    }
    let r = measured(Task::Orbit(5), 5);
    assert!(Task::Pulse(5).check(&Report { pulse: 0, ..r }, 4).is_err());
    assert!(
        Task::Hydrogen(5)
            .check(&Report { spectrum: 0, ..r }, 4)
            .is_err()
    );
}

#[test]
fn transfer_offline_assignment_and_credit_offline_authors_exactly_once() {
    let (mut w, mut live) = crew();
    ok(&mut w, &live, 3, Claim(1));
    assert!(apply(&mut w, 2, &live, Claim(1)).is_err());
    assert!(apply(&mut w, 2, &live, Release(1)).is_err());
    live.online.remove(&3);
    file(&mut w, &mut live, 2, 1);
    live.online.remove(&2);
    file(&mut w, &mut live, 1, 0);
    let answer = Plate::new(0, &w.science.case()).answer;
    assert!(apply(&mut w, 1, &live, Locate(answer)).is_err());
    assert!(apply(&mut w, 1, &live, Align(-1081)).is_err());
    ok(&mut w, &live, 1, Align(1081));
    assert!(apply(&mut w, 1, &live, Locate(1 - answer)).is_err());
    assert!(apply(&mut w, 1, &live, Locate(255)).is_err());
    ok(&mut w, &live, 1, Locate(answer));
    assert!(apply(&mut w, 1, &live, Locate(answer)).is_err());
    assert!(apply(&mut w, 1, &live, Vote(2)).is_err());
    ok(&mut w, &live, 1, Vote(0));
    assert_eq!(w.pilots[&1].credits, 200);
    ok(&mut w, &live, 1, Seal);
    assert!(apply(&mut w, 1, &live, Seal).is_err());
    assert_eq!(w.pilots[&1].credits, 310);
    assert_eq!(w.pilots[&2].credits, 265);
    assert_eq!(w.pilots[&3].credits, 200);
}

#[test]
fn ballot_uses_plurality_then_analyst_then_lowest_voting_id() {
    let (mut w, mut live) = crew();
    file(&mut w, &mut live, 1, 0);
    file(&mut w, &mut live, 2, 1);
    let answer = Plate::new(0, &w.science.case()).answer;
    ok(&mut w, &live, 1, Align(1081));
    ok(&mut w, &live, 3, Locate(answer));
    ok(&mut w, &live, 1, Vote(0));
    ok(&mut w, &live, 2, Vote(1));
    assert_eq!(w.science.outcome(), Some(0));
    assert!(apply(&mut w, 3, &live, Seal).is_err());
    ok(&mut w, &live, 3, Vote(1));
    assert_eq!(w.science.outcome(), Some(1));
    ok(&mut w, &live, 2, Vote(0));
    assert_eq!(w.science.outcome(), Some(0));
    w.science.votes.remove(&2);
    assert_eq!(w.science.outcome(), Some(1));
    live.online.remove(&3);
    live.now = 59;
    assert!(apply(&mut w, 1, &live, Seal).is_err());
    live.now = 60;
    ok(&mut w, &live, 1, Seal);
    assert_eq!(w.science.route(), 1);
    assert_eq!(w.science.case().stations[0], Task::Orbit(0));
    assert_eq!(w.pilots[&3].credits, 245);
}

#[test]
fn two_stations_share_projection_on_every_triple_plate() {
    for k in (0..160).chain([u32::MAX]) {
        for route in 0..=1 {
            let case = dossier(k, route);
            let p = Plate::new(k, &case);
            let n = case.stations.len();
            assert_eq!(case.letters.len(), n);
            if n == 3 {
                assert_eq!(p.predicted[0][1], p.predicted[1][1]);
            }
            assert_ne!(p.predicted[0][n - 1], p.predicted[1][n - 1]);
            for i in 0..n {
                let delay = p.corrected(i) - p.corrected(0);
                assert_eq!(delay, p.predicted[usize::from(p.answer)][i]);
                assert!((delay.abs() as f64) <= 1000. * p.baseline[i] + 0.5);
                assert!(
                    p.directions
                        .iter()
                        .all(|&(a, b)| a.is_finite() && b.is_finite())
                );
            }
        }
    }
}

#[test]
fn all_routes_are_soloable_and_archive_is_bounded_across_reloads() {
    for route in 0..=1 {
        let (mut w, mut live) = crew();
        w.pilots.retain(|&id, _| id == 1);
        live.online.retain(|&id, _| id == 1);
        let mut earned = 200;
        for round in 0..32 {
            let case = w.science.case();
            for (i, t) in case.stations.iter().enumerate().rev() {
                file(&mut w, &mut live, 1, i as u8);
                earned += t.pay();
            }
            let p = Plate::new(round, &case);
            ok(
                &mut w,
                &live,
                1,
                Align(p.corrected(case.stations.len() - 1) - p.corrected(0)),
            );
            ok(&mut w, &live, 1, Locate(p.answer));
            ok(&mut w, &live, 1, Vote(route));
            ok(&mut w, &live, 1, Seal);
            earned += ANALYSIS;
            assert_eq!(w.pilots[&1].credits, earned);
            let bytes = serde_json::to_vec(&w.science).unwrap();
            assert!(bytes.len() < 4096);
            w.science = serde_json::from_slice(&bytes).unwrap();
            assert!(valid(&w));
            let pages = cards(&w, 1, &live);
            assert!(
                pages
                    .iter()
                    .any(|c| c.text.contains(case.options[usize::from(route)].reply))
            );
            assert!(
                pages
                    .iter()
                    .all(|c| c.title.chars().count() <= 13 && c.tag.chars().count() <= 16)
            );
        }
        assert_eq!(w.science.book.len(), 16);
        assert_eq!(w.science.book[7].round, 7);
        assert_eq!(w.science.book[8].round, 24);
        let mut bad = w.clone();
        bad.science.book[2].observers[0] = 99;
        assert!(!valid(&bad));
        let mut bad = w.clone();
        bad.science.book[6].route ^= 1;
        assert!(!valid(&bad));
        let mut bad = w.clone();
        bad.science.votes.insert(1, 1);
        assert!(!valid(&bad));
        w.science.book[15].choice = 255;
        assert!(!valid(&w));
    }
}

#[test]
fn optional_clock_work_is_signed_and_paid_from_one_fixed_pool() {
    let (mut w, mut live) = crew();
    let p = Plate::new(0, &w.science.case());
    assert!(apply(&mut w, 3, &live, Correct(0, p.corrected(0))).is_err());
    file(&mut w, &mut live, 1, 0);
    for input in ["", "NaN", "-inf", "0.0011", "?", "0", "17.237"] {
        let Order::Science(a) = panel::correction::<0>(input.to_string()) else {
            unreachable!()
        };
        assert!(apply(&mut w, 3, &live, a).is_err());
    }
    let Order::Science(a) = panel::correction::<0>("17.236".into()) else {
        unreachable!()
    };
    ok(&mut w, &live, 3, a);
    assert!(apply(&mut w, 1, &live, Correct(0, p.corrected(0))).is_err());
    live.online.remove(&3);
    file(&mut w, &mut live, 2, 1);
    ok(&mut w, &live, 2, Correct(1, p.corrected(1)));
    assert!(w.science.aligned(2));
    ok(&mut w, &live, 2, Locate(p.answer));
    assert!(apply(&mut w, 1, &live, Correct(1, p.corrected(1))).is_err());
    ok(&mut w, &live, 1, Vote(0));
    assert!(apply(&mut w, 1, &live, Seal).is_err());
    ok(&mut w, &live, 2, Vote(0));
    ok(&mut w, &live, 1, Seal);
    assert_eq!(w.pilots[&1].credits, 265);
    assert_eq!(w.pilots[&2].credits, 300);
    assert_eq!(w.pilots[&3].credits, 210);
    assert_eq!(w.science.book[0].clocks, [3, 2, 0]);
    w.science.book[0].clocks[2] = 1;
    assert!(!valid(&w));
}

#[test]
fn the_final_letter_remembers_every_signature() {
    let letters = (0u16..256)
        .map(|m| darkroom::letter(std::array::from_fn(|i| ((m >> i) & 1) as u8)))
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(letters.len(), 256);
}
