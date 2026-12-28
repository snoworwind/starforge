use super::Action::{Build, Buy, Expand, Process, Relief, Sell};
use super::*;

fn cross(log: &mut Journal, destination: usize) {
    assert_ne!(log.ship.body, destination);
    log.ship = Position::anchor(destination);
    log.visits |= 1 << destination;
    arrive(log);
}

fn trade(log: &mut Journal, action: Action) -> u32 {
    let preview = fill(log, action).unwrap();
    let cmd = preview.trade;
    assert_eq!(apply(log, cmd), Some(preview.note));
    assert_eq!(log.ops.market, preview.next);
    assert_eq!(log.ops.credits, preview.balance);
    assert!(apply(log, cmd).is_none());
    assert!(log.valid());
    *log = serde_json::from_slice(&serde_json::to_vec(log).unwrap()).unwrap();
    assert!(log.valid());
    cmd.amount
}

#[test]
fn no_credit_route_uses_the_advertised_price_and_no_remote_delivery() {
    let mut log = Journal::new(2);
    let free = fill(&log, Relief).unwrap().trade;
    let mut other = Journal::new(3);
    assert!(apply(&mut other, free).is_none());
    log.ship.altitude = terrain::height(2, log.ship.up) + 999.;
    assert!(apply(&mut log, free).is_none());
    log.ship = Position::anchor(2);
    log.mode = Mode::Landed;
    assert!(apply(&mut log, free).is_none());
    log.mode = Mode::Flight;
    assert_eq!(trade(&mut log, Relief), 0);
    assert!(fill(&log, Relief).is_err());
    assert!(fill(&log, Sell(0, 1)).is_err());
    let mut forecast = log.ops.market.clone();
    forecast.cross();
    let quote = unit(&log.ops, &forecast, 3, 0, 0);
    cross(&mut log, 3);
    assert_eq!(trade(&mut log, Sell(0, 1)), quote);
    assert!(log.ops.market.delivered(3));
    for b in [5, 2] {
        let i = EXPORT[log.ship.body];
        let paid = trade(&mut log, Buy(1));
        cross(&mut log, b);
        assert!(trade(&mut log, Sell(i, 1)) > paid);
    }
    assert_eq!(log.ops.credits, 95); // Three direct legs in docs/voyage/market.md.
    assert_eq!(log.ops.market.used(), 0);
    assert_eq!(
        u64::from(log.ops.credits),
        log.ops.market.turnover - log.ops.market.outlay
    );
}

#[test]
fn bulk_transactions_include_every_price_step_and_only_crossings_restore_stock() {
    let mut log = Journal::new(2);
    log.ops.credits = 500;
    let mut single = log.clone();
    let cost = trade(&mut log, Buy(6));
    let split: u32 = (0..6).map(|_| trade(&mut single, Buy(1))).sum();
    assert_eq!(cost, split);
    assert!(fill(&log, Buy(1)).is_err());
    log.elapsed += 99_999.;
    for _ in 0..5 {
        sheet(&log, &Flight::default(), 0).unwrap();
    }
    assert_eq!(log.ops.market.available(2, 0), 0);
    cross(&mut log, 3);
    assert_eq!(log.ops.market.available(2, 0), 1);
    assert!(fill(&log, Buy(1)).is_err());
    let proceeds = trade(&mut log, Sell(0, 6));
    assert_eq!(log.ops.market.available(3, 0), 0);
    assert_eq!(log.ops.market.basis[0], 0);
    cross(&mut single, 3);
    assert_eq!(
        proceeds,
        (0..6).map(|_| trade(&mut single, Sell(0, 1))).sum::<u32>()
    );
    assert_eq!(single.ops.credits, log.ops.credits);
}

#[test]
fn production_fills_the_hold_then_investment_consumes_real_cargo() {
    let mut log = Journal::new(2);
    log.ops.credits = 5000;
    trade(&mut log, Expand);
    trade(&mut log, Buy(5));
    cross(&mut log, 1);
    trade(&mut log, Buy(4));
    assert!(fill(&log, Process(3)).is_err());
    log.ops.level[1] = 2;
    let stale = fill(&log, Process(3)).unwrap().trade;
    log.ops.online = Some(1);
    assert!(apply(&mut log, stale).is_none());
    for _ in 0..4 {
        assert_eq!(trade(&mut log, Process(3)), 4);
    }
    assert_eq!(log.ops.market.cargo, [1, 0, 0, 4, 0]);
    assert!(fill(&log, Process(4)).is_err());
    cross(&mut log, 3);
    trade(&mut log, Buy(2));
    for _ in 0..2 {
        assert_eq!(trade(&mut log, Process(4)), 10);
    }
    cross(&mut log, 2);
    trade(&mut log, Buy(2));
    cross(&mut log, 0);
    assert!(fill(&log, Build).is_err());
    trade(&mut log, Sell(0, 1));
    let before = unit(&log.ops, &log.ops.market, 0, 0, 0);
    for cost in PORT_COST {
        assert_eq!(trade(&mut log, Build), cost);
    }
    assert_eq!(log.ops.market.used(), 0);
    assert_eq!(log.ops.market.available(0, 1), 9);
    assert_eq!(unit(&log.ops, &log.ops.market, 0, 0, 0), before + 6);
    assert!(fill(&log, Build).is_err());
}

#[test]
fn reachable_offers_for_nine_ports_and_all_terminal_rows() {
    let f = Flight::default();
    for b in 0..PORTS {
        let log = Journal::new(b);
        let before = log.ops.market.clone();
        assert_eq!(rows(&log).len(), 20);
        for i in 0..20 {
            let s = sheet(&log, &f, i).unwrap();
            assert!(s.goals.len() <= 3 && s.actions.len() <= 3);
            assert!(s.brief.chars().count() <= 95, "{}", s.brief);
            assert!(s.result.chars().count() <= 75, "{}", s.result);
        }
        assert!(sheet(&log, &f, 20).is_none());
        assert_eq!(before, log.ops.market);
        assert_ne!(NEED[b], EXPORT[b]);
        let initial = sheet(&log, &f, 0).unwrap();
        let free = &initial.actions[0];
        assert!(free.enabled && free.confirm && free.label == "免费装箱");
    }
}

#[test]
fn transit_and_bad_or_unaffordable_orders_never_mutate_the_log() {
    let mut pass = Passport::preview("earth", false);
    let mut f = Flight::default();
    let cmd = Command::Trade(fill(&pass.log, Relief).unwrap().trade);
    f.set_course(Course::Descent {
        from: pass.log.ship,
    });
    assert!(!execute(&mut pass, &mut f, cmd));
    for action in [
        Buy(0),
        Buy(255),
        Sell(usize::MAX, 1),
        Process(usize::MAX),
        Expand,
        Build,
    ] {
        assert!(fill(&pass.log, action).is_err());
    }
    assert_eq!(pass.log.ops.market, Market::default());
    f.course = None;
    assert!(execute(&mut pass, &mut f, cmd));
    assert!(!execute(&mut pass, &mut f, cmd));
    cross(&mut pass.log, 3);
    pass.log.ops.credits = u32::MAX;
    assert!(fill(&pass.log, Sell(0, 1)).is_err());
    assert_eq!(pass.log.ops.market.cargo[0], 1);
}

#[test]
fn malformed_and_legacy_books() {
    let mut log = Journal::new(2);
    let mut legacy = serde_json::to_value(&log).unwrap();
    legacy["ops"].as_object_mut().unwrap().remove("market");
    let old: Journal = serde_json::from_value(legacy).unwrap();
    assert!(old.valid());
    for bad in [
        Market {
            hold: 255,
            ..default()
        },
        Market {
            stages: [4; PORTS],
            ..default()
        },
        Market {
            cargo: [255; ITEMS],
            ..default()
        },
        Market {
            basis: [1; ITEMS],
            ..default()
        },
        Market {
            pressure: [[7; ITEMS]; PORTS],
            ..default()
        },
        Market {
            supplied: [1; PORTS],
            ..default()
        },
    ] {
        log.ops.market = bad;
        assert!(!log.valid());
    }
}

#[test]
fn seed_bank_terms_and_full_depots_are_accounted_for_before_a_crossing() {
    for (slot, b) in [3, 4, 2].into_iter().enumerate() {
        let mut o = Operations::default();
        let i = EXPORT[b];
        let buy = unit(&o, &o.market, b, i, 0);
        let sell = unit(&o, &o.market, b, 3, 0);
        o.freight.records[slot] = Some(Plan::Bulk);
        assert_eq!(unit(&o, &o.market, b, i, 0), buy - 2);
        assert_eq!(unit(&o, &o.market, b, 3, 0), sell);
        o.freight.records[slot] = Some(Plan::Reserve);
        assert_eq!(unit(&o, &o.market, b, i, 0), buy);
        assert_eq!(unit(&o, &o.market, b, 3, 0), sell + 6);
    }
    let mut log = Journal::new(4);
    log.visits |= 1;
    log.ops.market.pressure[0][0] = 6;
    log.ops.market.supplied[0] = 6;
    log.ops.market.turnover = 150;
    log.ops.market.revision = 2;
    assert!(log.valid());
    let direct = sheet(&log, &Flight::default(), 10).unwrap();
    cross(&mut log, 0);
    let docked = sheet(&log, &Flight::default(), 10).unwrap();
    assert_eq!(direct.goals, docked.goals);
    assert_eq!(log.ops.market.available(0, 0), 1);
}

#[test]
fn preview_keeps_the_same_quote_through_a_change_of_reference_frame() {
    let mut log = Journal::new(2);
    let mut f = Flight::default();
    trade(&mut log, Relief);
    let from = log.ship;
    let to = Position::anchor(3);
    let leg = Course::Passage { from, to, km: 1. };
    f.set_course(leg);
    for t in [0.1, 0.6, 0.99] {
        trajectory(leg, &mut log, t);
        let view = projected(&log, &f, Page::Market).unwrap();
        assert_eq!(view.ship.body, 3);
        assert_eq!(view.ops.market.legs, 1);
        assert_eq!(log.ops.market.legs, 0);
        assert_eq!(unit(&view.ops, &view.ops.market, 3, 0, 0), 40);
    }
    trajectory(leg, &mut log, 1.);
    assert_eq!(log.ops.market.legs, 1);
    assert_eq!(trade(&mut log, Sell(0, 1)), 40);
}

#[test]
fn empty_products_link_to_recipe_and_unavailable_stock_cannot_be_promised() {
    let mut log = Journal::new(2);
    let f = Flight::default();
    for i in 3..=4 {
        let s = sheet(&log, &f, i).unwrap();
        assert_eq!(s.actions[0].command, Command::View(Page::Market, i + 3));
        assert!(!s.result.contains("可售"));
    }
    log.ops.credits = 1000;
    trade(&mut log, Buy(6));
    cross(&mut log, 3);
    let s = sheet(&log, &f, 0).unwrap();
    assert!(s.target.is_none() && !s.result.contains("可售"));
}

#[test]
fn every_empty_or_incompatible_hold_has_a_finite_route_to_each_consignee() {
    use routing::Stop;
    for b in 0..PORTS {
        for dest in 0..PORTS {
            for held in [0, 1, 6] {
                let mut log = Journal::new(b);
                log.ops.market.cargo[EXPORT[dest]] = held;
                for _ in 0..10 {
                    let stop = stop(&log, dest);
                    if stop.port() != log.ship.body {
                        cross(&mut log, stop.port());
                        continue;
                    }
                    match stop {
                        Stop::Load(_, i) => {
                            assert_ne!(i, EXPORT[dest]);
                            trade(&mut log, if held == 0 { Relief } else { Buy(1) });
                        }
                        Stop::Deliver(p, i) | Stop::Unload(p, i) => {
                            assert_eq!(panel::order(p)[stop.row()], i);
                            trade(&mut log, Sell(i, 1));
                        }
                    }
                    if log.ops.market.delivered(dest) {
                        break;
                    }
                }
                assert!(log.ops.market.delivered(dest), "{b} to {dest} with {held}");
            }
        }
    }
}

#[test]
fn trade_records_need_a_real_transaction_visit_and_production_line() {
    let mut log = Journal::new(2);
    log.ops.market.supplied[3] = 1;
    log.ops.market.turnover = 25;
    assert!(!log.valid());
    log.ops.market.revision = 1;
    assert!(!log.valid());
    log.visits |= 1 << 3;
    assert!(log.valid());
    log.ops.market.cargo[4] = 6;
    assert!(!log.valid());
    log.ops.level[1] = 2;
    assert!(!log.valid());
    log.ops.market.outlay = 180;
    log.ops.market.basis[4] = 180;
    assert!(log.valid());
}

#[test]
fn a_partial_lot_can_beat_a_full_hold_and_reprice_on_every_step() {
    for (n, spend, gain) in [(4, 84, 52), (6, 150, 30)] {
        let mut log = Journal::new(2);
        log.ops.credits = 150;
        let mut f = Flight::default();
        f.desk.lot = Some(n);
        let s = sheet(&log, &f, 0).unwrap();
        assert_eq!(s.lot_limit, 6);
        assert_eq!(s.target, Some(3));
        assert_eq!(
            s.actions[0].command,
            Command::Trade(fill(&log, Buy(n)).unwrap().trade)
        );
        assert!(
            s.result.contains(&format!("毛利 +{gain} CR")),
            "{}",
            s.result
        );
        assert_eq!(trade(&mut log, Buy(n)), spend);
        cross(&mut log, 3);
        assert_eq!(trade(&mut log, Sell(0, n)), spend + gain);
    }
}
#[test]
fn a_tied_opening_bid_does_not_send_a_full_hold_to_a_half_full_port() {
    let mut log = Journal::new(1);
    log.ops.credits = 500;
    for p in [2, 3, 1] {
        cross(&mut log, p);
    }
    trade(&mut log, Buy(4));
    cross(&mut log, 8);
    trade(&mut log, Sell(2, 4));
    cross(&mut log, 5);
    let sheet = sheet(&log, &Flight::default(), 0).unwrap();
    assert_eq!(sheet.target, Some(2));
    assert!(sheet.result.contains("168 CR"), "{}", sheet.result);
}

#[test]
fn along_route_quotes_match_actual_cash_and_never_offer_the_destinations_export() {
    let mut log = Journal::new(2);
    assert!(along(&log, 3).contains("免费领净水 1 箱，毛利 +40 CR"));
    assert!(!along(&log, 4).contains("毛利"));
    trade(&mut log, Relief);
    assert!(along(&log, 3).contains("1 箱，回款 40 CR"));
    assert!(along(&log, 4).contains("0 箱，回款 0 CR"));
    cross(&mut log, 3);
    assert_eq!(trade(&mut log, Sell(0, 1)), 40);
}

#[test]
fn a_mixed_hold_can_favour_a_different_buyer_than_the_displayed_item() {
    let mut log = Journal::new(2);
    log.ops.credits = 500;
    cross(&mut log, 3);
    trade(&mut log, Buy(5));
    cross(&mut log, 2);
    let s = sheet(&log, &Flight::default(), 0).unwrap();
    assert_eq!(s.target, Some(1));
    assert!(s.goals[1].1.contains("224 CR"), "{:?}", s.goals);
    assert!(s.goals[2].1.contains("44 CR"));
    for (i, b) in [(1, 1), (2, 3)] {
        assert_eq!(s.actions[i].command, Command::Mark(Focus::Port(b)));
    }
    trade(&mut log, Buy(1));
    assert!(along(&log, 3).contains("1 箱，回款 44 CR"));
    assert!(along(&log, 1).contains("6 箱，回款 224 CR"));
    cross(&mut log, 1);
    assert_eq!(
        trade(&mut log, Sell(0, 1)) + trade(&mut log, Sell(1, 5)),
        224
    );
}
