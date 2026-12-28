use super::*;
use Action::*;

const EARTH: usize = 2;
const MOON: usize = 3;
const JUPITER: usize = 5;

fn world(members: Id) -> World {
    let mut w = World::default();
    for id in 1..=members {
        w.pilots.insert(id, Pilot::new(format!("船员{id}")));
    }
    w
}

fn station(id: Id, b: usize) -> Live {
    let mut live = Live::default();
    live.online.insert(
        id,
        Report {
            body: b,
            port: true,
            flight: true,
            ..default()
        },
    );
    live
}

// Only the acting pilot is in Live. A seller, co-owner or builder may
// already have left the room when a second captain completes the work.
fn dispatch(w: &mut World, id: Id, b: usize, action: Action) -> Result<String, String> {
    let mut next = w.clone();
    let bytes = serde_json::to_vec(&action).unwrap();
    assert!(bytes.len() < 100);
    let note = apply(
        &mut next,
        id,
        &station(id, b),
        serde_json::from_slice(&bytes).unwrap(),
    )?;
    assert!(valid(&next));
    next.economy = serde_json::from_slice(&serde_json::to_vec(&next.economy).unwrap()).unwrap();
    assert!(valid(&next));
    *w = next;
    Ok(note)
}

fn trade(w: &mut World, id: Id, b: usize, item: usize, n: u8) -> u32 {
    let total = w.economy.ports[b]
        .quote(b, item, n, w.economy.legs)
        .unwrap();
    dispatch(
        w,
        id,
        b,
        Trade {
            body: b,
            item,
            n,
            total,
        },
    )
    .unwrap();
    total
}

#[test]
fn one_ship_can_finance_and_commission_every_module_from_the_starting_balance() {
    let mut w = world(1);
    for _ in 0..10 {
        for (from, to) in [(EARTH, MOON), (MOON, JUPITER), (JUPITER, EARTH)] {
            let good = EXPORT[from];
            let outlay = trade(&mut w, 1, from, good, 3);
            crossing(&mut w, 1, from, to);
            let income = trade(&mut w, 1, to, good, 3);
            assert!(income > outlay);
        }
    }
    for stage in 0..3 {
        trade(&mut w, 1, EARTH, 0, 2);
        if stage == 0 {
            crossing(&mut w, 1, EARTH, MOON);
        } else {
            crossing(&mut w, 1, EARTH, JUPITER);
            trade(&mut w, 1, JUPITER, 2, 2);
            crossing(&mut w, 1, JUPITER, MOON);
            for _ in 0..2 {
                dispatch(&mut w, 1, MOON, Refine(3)).unwrap();
            }
            if stage == 2 {
                trade(&mut w, 1, MOON, 1, 2);
                for _ in 0..2 {
                    dispatch(&mut w, 1, MOON, Refine(4)).unwrap();
                }
            }
        }
        for slot in [stage * 2, stage * 2 + 1] {
            dispatch(&mut w, 1, MOON, Invest(slot)).unwrap();
            assert!(dispatch(&mut w, 1, MOON, Invest(slot)).is_err());
        }
        assert!(!loaded(&w, 1));
        crossing(&mut w, 1, MOON, EARTH);
    }
    let p = &w.economy.ports[MOON];
    assert_eq!(p.level(), 3);
    assert_eq!(p.service, SERVICE);
    assert_eq!(p.recipe(4), Some(([3, 1], 10)));
    assert_eq!(p.free(MOON, 1), 8); // Spent two alloy crates, one restocked already.
    crossing(&mut w, 1, EARTH, MOON);
    assert_eq!(w.economy.ports[MOON].free(MOON, 1), 9);
    crossing(&mut w, 1, MOON, EARTH);
    dispatch(&mut w, 1, EARTH, Expand).unwrap();
    assert_eq!(w.economy.holds[&1].capacity(), 9);
}

#[test]
fn two_investors_collect_only_on_imports_even_if_service_ends_mid_lot() {
    let mut w = world(3);
    for id in 1..=2 {
        trade(&mut w, id, EARTH, 0, 1);
        crossing(&mut w, id, EARTH, MOON);
        dispatch(&mut w, id, MOON, Invest((id - 1) as u8)).unwrap();
        assert_eq!(w.economy.ports[MOON].level(), id as usize / 2);
    }
    let mut full = w.clone();
    full.pilots.get_mut(&1).unwrap().credits = MAX_CREDITS;
    trade(&mut full, 3, EARTH, 0, 1);
    crossing(&mut full, 3, EARTH, MOON);
    let before = full.pilots[&3].credits;
    let amount = trade(&mut full, 3, MOON, 0, 1);
    assert_eq!(full.pilots[&3].credits, before + amount);
    assert_eq!(full.economy.ports[MOON].service, SERVICE - 1);
    assert_eq!(full.economy.holds[&1].pending, 2);
    debit(&mut full, 1, 3).unwrap();
    collect(&mut full, 1);
    collect(&mut full, 1);
    assert_eq!(full.pilots[&1].credits, MAX_CREDITS - 1);
    let initial = [w.pilots[&1].credits, w.pilots[&2].credits];
    assert!(dispatch(&mut w, 1, MOON, Maintain).is_err());
    for _ in 1..SERVICE {
        trade(&mut w, 3, EARTH, 0, 1);
        crossing(&mut w, 3, EARTH, MOON);
        trade(&mut w, 3, MOON, 0, 1);
        crossing(&mut w, 3, MOON, EARTH);
    }
    trade(&mut w, 3, EARTH, 0, 2);
    crossing(&mut w, 3, EARTH, MOON);
    assert_eq!(w.economy.ports[MOON].service, 1);
    let mut split = w.clone();
    let batch = trade(&mut w, 3, MOON, 0, 2);
    assert_eq!(
        batch,
        trade(&mut split, 3, MOON, 0, 1) + trade(&mut split, 3, MOON, 0, 1)
    );
    for id in 1..=2 {
        assert_eq!(w.economy.holds[&id].dividends, 2 * u64::from(SERVICE));
        assert_eq!(
            w.pilots[&id].credits,
            initial[id as usize - 1] + 2 * u32::from(SERVICE)
        );
        assert_eq!(w.pilots[&id].credits, split.pilots[&id].credits);
    }
    assert_eq!(w.economy.ports[MOON].service, 0);
    assert!(dispatch(&mut w, 3, MOON, Maintain).is_err());
    trade(&mut w, 3, MOON, 1, 1);
    dispatch(&mut w, 3, MOON, Maintain).unwrap();
    assert!(!loaded(&w, 3));
    assert_eq!(w.economy.ports[MOON].service, SERVICE);
    assert_eq!(w.economy.ports[MOON].owners, vec![1, 2]);
}

#[test]
fn exchange_escrows_physical_stock_and_settles_one_buyer_only() {
    let mut w = world(3);
    let cost = trade(&mut w, 1, EARTH, 0, 3);
    let deck = cards(&w, 1, &station(1, EARTH));
    let (_, _, post) = deck[1].input.as_ref().unwrap();
    for input in ["", "0 0", "1 2 3", "2 1000", "6 3", "x 5"] {
        let Order::Economy(a) = post(input.to_string()) else {
            panic!()
        };
        assert!(dispatch(&mut w, 1, EARTH, a).is_err());
    }
    let Order::Economy(a) = post("3 25".into()) else {
        panic!()
    };
    dispatch(&mut w, 1, EARTH, a).unwrap();
    assert!(!loaded(&w, 1));
    assert_eq!(w.economy.offers[0].basis, cost);
    assert!(dispatch(&mut w, 1, EARTH, Take(1)).is_err());
    assert!(dispatch(&mut w, 2, EARTH, Recall(1)).is_err());
    assert!(dispatch(&mut w, 2, MOON, Take(1)).is_err());
    assert!(dispatch(&mut w, 1, MOON, Recall(1)).is_err());
    dispatch(&mut w, 1, EARTH, Recall(1)).unwrap();
    assert_eq!(w.economy.holds[&1].basis[0], cost);
    dispatch(&mut w, 1, EARTH, a).unwrap();
    assert!(dispatch(&mut w, 2, EARTH, Take(1)).is_err());
    crossing(&mut w, 1, EARTH, MOON);
    dispatch(&mut w, 2, EARTH, Take(2)).unwrap();
    assert!(dispatch(&mut w, 3, EARTH, Take(2)).is_err());
    assert!(dispatch(&mut w, 1, EARTH, Recall(2)).is_err());
    assert_eq!(w.pilots[&1].credits, 200 - cost + 75);
    assert_eq!(w.pilots[&2].credits, 125);
    assert_eq!(w.economy.holds[&2].cargo, [3, 0, 0, 0, 0]);
    assert_eq!(w.economy.holds[&2].basis[0], 75);
    assert_eq!(w.economy.holds[&2].body, EARTH);
    assert!(w.economy.offers.is_empty());
}

#[test]
fn invalid_settlement_and_full_holds_do_not_release_escrow() {
    let mut w = world(3);
    trade(&mut w, 1, EARTH, 0, 1);
    trade(&mut w, 2, MOON, 1, 6);
    crossing(&mut w, 2, MOON, EARTH);
    dispatch(
        &mut w,
        1,
        EARTH,
        Post {
            item: 0,
            n: 1,
            unit: 50,
        },
    )
    .unwrap();
    assert!(dispatch(&mut w, 2, EARTH, Take(1)).is_err());
    w.pilots.get_mut(&3).unwrap().credits = 40;
    assert!(dispatch(&mut w, 3, EARTH, Take(1)).is_err());
    w.pilots.get_mut(&3).unwrap().credits = 50;
    w.pilots.get_mut(&1).unwrap().credits = MAX_CREDITS;
    assert!(dispatch(&mut w, 3, EARTH, Take(1)).is_err());
    for port in [MOON, EARTH] {
        let list = cards(&w, 3, &station(3, port));
        let lot = list.iter().find(|c| c.title.starts_with("挂牌 ")).unwrap();
        assert!(
            lot.controls.is_empty()
                && lot.destinations.is_empty()
                && lot.text.contains("卖家账户余量")
        );
    }
    assert!(
        cards(&w, 1, &station(1, EARTH))
            .iter()
            .any(|c| c.controls.iter().any(|(label, _, _)| label == "撤回挂牌"))
    );
    assert_eq!(w.pilots[&3].credits, 50);
    assert_eq!(w.economy.offers.len(), 1);
}

#[test]
fn pressure_is_shared_but_an_unverified_change_of_body_never_moves_freight() {
    let mut w = world(2);
    let stale = Trade {
        body: EARTH,
        item: 0,
        n: 1,
        total: 15,
    };
    dispatch(&mut w, 1, EARTH, stale).unwrap();
    assert!(dispatch(&mut w, 2, EARTH, stale).is_err());
    assert_eq!(trade(&mut w, 2, EARTH, 0, 5), 19 + 23 + 27 + 31 + 35);
    assert_eq!(w.economy.ports[EARTH].free(EARTH, 0), 0);
    crossing(&mut w, 1, EARTH, EARTH);
    crossing(&mut w, 1, JUPITER, MOON);
    crossing(&mut w, 3, EARTH, MOON);
    assert_eq!(w.economy.legs, 0);
    assert!(dispatch(&mut w, 1, MOON, Invest(0)).is_err());
    assert!(supply(&mut w, 1, MOON).is_err());
    assert!(loaded(&w, 1));
    crossing(&mut w, 1, EARTH, MOON);
    assert_eq!(w.economy.ports[EARTH].free(EARTH, 0), 1);
    assert_eq!(supply(&mut w, 1, MOON).unwrap(), GOODS[0]);
    assert!(supply(&mut w, 1, MOON).is_err());
    assert!(!loaded(&w, 1));
    assert_eq!(w.economy.holds[&1].basis[0], 0);
}

#[test]
fn relief_cannot_be_repeated_at_one_port_or_used_as_a_remote_warehouse() {
    let mut w = world(1);
    w.pilots.get_mut(&1).unwrap().credits = 0;
    dispatch(&mut w, 1, EARTH, Relief).unwrap();
    supply(&mut w, 1, EARTH).unwrap();
    assert!(dispatch(&mut w, 1, EARTH, Relief).is_err());
    crossing(&mut w, 1, EARTH, JUPITER);
    dispatch(&mut w, 1, JUPITER, Relief).unwrap();
    dispatch(
        &mut w,
        1,
        JUPITER,
        Post {
            item: 2,
            n: 1,
            unit: 1,
        },
    )
    .unwrap();
    crossing(&mut w, 1, JUPITER, MOON);
    assert!(dispatch(&mut w, 1, MOON, Relief).is_err());
    crossing(&mut w, 1, MOON, JUPITER);
    dispatch(&mut w, 1, JUPITER, Recall(1)).unwrap();
    crossing(&mut w, 1, JUPITER, MOON);
    assert!(trade(&mut w, 1, MOON, 2, 1) > 0);
}

#[test]
fn damaged_save_bad_quote_and_non_port_report_are_rejected() {
    let mut w = world(1);
    for a in [
        Trade {
            body: MOON,
            item: 0,
            n: 1,
            total: 15,
        },
        Trade {
            body: EARTH,
            item: usize::MAX,
            n: 1,
            total: 0,
        },
        Trade {
            body: EARTH,
            item: 0,
            n: u8::MAX,
            total: 0,
        },
        Post {
            item: usize::MAX,
            n: 1,
            unit: 1,
        },
        Refine(usize::MAX),
        Invest(255),
        Take(0),
    ] {
        assert!(dispatch(&mut w, 1, EARTH, a).is_err());
    }
    let mut live = station(1, EARTH);
    live.online.get_mut(&1).unwrap().port = false;
    assert!(apply(&mut w, 1, &live, Expand).is_err());
    trade(&mut w, 1, EARTH, 0, 2);
    dispatch(
        &mut w,
        1,
        EARTH,
        Post {
            item: 0,
            n: 1,
            unit: 20,
        },
    )
    .unwrap();
    for bad in [
        |s: &mut State| s.holds.get_mut(&1).unwrap().cargo = [255; ITEMS],
        |s: &mut State| s.holds.get_mut(&1).unwrap().basis[0] = u32::MAX,
        |s: &mut State| s.ports[0].owners.push(2),
        |s: &mut State| s.ports[EARTH].used[0] = 7,
        |s: &mut State| s.offers.push(s.offers[0]),
        |s: &mut State| s.offers[0].seller = 2,
        |s: &mut State| s.offers[0].item = usize::MAX,
        |s: &mut State| s.offers[0].unit = 0,
    ] {
        let mut damaged = w.clone();
        bad(&mut damaged.economy);
        assert!(!valid(&damaged));
    }
}

#[test]
fn a_full_roster_and_every_listing_fit_the_replication_budget() {
    let mut w = world(32);
    let s = &mut w.economy;
    s.serial = u64::MAX - 64;
    for id in 1..=32 {
        s.holds.insert(
            id,
            Hold {
                body: 8,
                tier: 3,
                dividends: u64::MAX,
                pending: 0,
                cargo: [3; 5],
                basis: [2997, 2997, 2997, 6024, 9069],
                relief: false,
            },
        );
        for _ in 0..LISTINGS {
            s.serial += 1;
            s.offers.push(Offer {
                serial: s.serial,
                seller: id,
                body: 8,
                item: 4,
                n: 15,
                unit: 999,
                basis: 45345,
            });
        }
    }
    for p in &mut s.ports {
        p.owners = vec![32; 6];
        p.service = SERVICE;
        p.used = [6; 5];
    }
    assert!(valid(&w));
    let bytes = serde_json::to_vec(&w.economy).unwrap();
    assert!(bytes.len() <= 16 * 1024, "{} bytes", bytes.len());
}

#[test]
fn handbook_loop_and_two_ship_construction_balance_to_the_credit() {
    let mut w = world(1);
    for (from, to, cost, income) in [
        (EARTH, MOON, 57, 108),
        (MOON, JUPITER, 54, 108),
        (JUPITER, EARTH, 63, 126),
    ] {
        assert_eq!(trade(&mut w, 1, from, EXPORT[from], 3), cost);
        crossing(&mut w, 1, from, to);
        assert_eq!(trade(&mut w, 1, to, EXPORT[from], 3), income);
    }
    assert_eq!(w.pilots[&1].credits, 368);

    let mut w = world(2);
    assert_eq!(trade(&mut w, 1, EARTH, 0, 2), 34);
    assert_eq!(trade(&mut w, 2, EARTH, 0, 2), 50);
    for id in 1..=2 {
        crossing(&mut w, id, EARTH, MOON);
        dispatch(&mut w, id, MOON, Invest((id - 1) as u8)).unwrap();
    }
    assert_eq!(trade(&mut w, 1, MOON, 0, 1), 44);
    assert_eq!(trade(&mut w, 2, MOON, 0, 1), 40);
    assert_eq!(w.pilots[&1].credits, 179);
    assert_eq!(w.pilots[&2].credits, 159);
}
