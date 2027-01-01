use super::*;
use bridge::Action::*;
fn crew() -> (World, Live) {
    let mut w = World::default();
    let mut l = Live::default();
    for id in 1..=2 {
        w.pilots.insert(id, Pilot::new(format!("接收台{id}")));
        l.online.insert(
            id,
            Report {
                body: 2,
                flight: true,
                port: true,
                ..default()
            },
        );
    }
    (w, l)
}
#[test]
fn engineering_needs_consent_and_is_reversible() {
    let (mut w, l) = crew();
    w.apply(2, &l, Order::Role(2)).unwrap();
    assert!(w.apply(2, &l, Order::Bridge(Board(1))).is_err());
    w.apply(1, &l, Order::Bridge(Open(true))).unwrap();
    w.apply(2, &l, Order::Bridge(Board(1))).unwrap();
    w.apply(2, &l, Order::Bridge(Power(1, 2))).unwrap();
    assert_eq!(bridge::wear(&w, 1), 6);
    assert!(w.apply(2, &l, Order::Bridge(Prepare(1, 2))).is_err());
    w.apply(2, &l, Order::Role(3)).unwrap();
    assert_eq!(bridge::wear(&w, 1), 6);
    w.apply(2, &l, Order::Bridge(Prepare(1, 2))).unwrap();
    assert_eq!(bridge::wear(&w, 1), 3);
    w.fleet.consume(1, 2);
    assert_eq!(bridge::wear(&w, 1), 6);
    w.apply(2, &l, Order::Bridge(Prepare(1, 2))).unwrap();
    assert_eq!(bridge::wear(&w, 1), 3);
    assert!(w.apply(2, &l, Order::Bridge(Power(1, 0))).is_err());
    w.apply(1, &l, Order::Bridge(Recall(2))).unwrap();
    w.apply(1, &l, Order::Bridge(Prepare(1, 2))).unwrap();
    assert_eq!(bridge::wear(&w, 1), 3);
    w.fleet.consume(1, 2);
    assert_eq!(bridge::wear(&w, 1), 6);
    assert!(w.valid());
}
#[test]
fn work_order_targets_the_confirmed_ship_even_on_disconnect() {
    let (mut w, l) = crew();
    for p in w.pilots.values_mut() {
        p.wear = 75;
    }
    w.apply(1, &l, Order::Bridge(Open(true))).unwrap();
    w.apply(2, &l, Order::Role(2)).unwrap();
    w.apply(2, &l, Order::Bridge(Board(1))).unwrap();
    let pending = Order::Bridge(Service(1));
    bridge::purge(&mut w, 1);
    assert!(w.apply(2, &l, pending).is_err());
    assert!(w.apply(2, &l, Order::Bridge(Power(1, 1))).is_err());
    assert_eq!((w.pilots[&2].credits, w.pilots[&2].wear), (200, 75));
}
#[test]
fn distress_has_bilateral_consent_distance_and_free_recovery() {
    let (mut w, mut l) = crew();
    w.apply(2, &l, Order::Bridge(Call(true))).unwrap();
    l.online.get_mut(&2).unwrap().xyz[0] = 5001;
    assert!(w.apply(1, &l, Order::Bridge(Offer(2))).is_err());
    l.online.get_mut(&2).unwrap().xyz[0] = 4000;
    w.apply(1, &l, Order::Bridge(Offer(2))).unwrap();
    assert!(w.apply(1, &l, Order::Bridge(Accept(2))).is_err());
    w.apply(2, &l, Order::Bridge(Accept(1))).unwrap();
    w.apply(1, &l, Order::Bridge(Release(2))).unwrap();
    let p = w.pilots.get_mut(&2).unwrap();
    p.credits = 0;
    p.wear = 100;
    w.apply(2, &l, Order::Bridge(Manual)).unwrap();
    assert_eq!(w.pilots[&2].wear, 48);
}
#[test]
fn navigation_suggestions_are_voluntary_and_ephemeral() {
    let (mut w, l) = crew();
    assert!(
        w.apply(2, &l, Order::Bridge(Share(BODIES.len(), 0)))
            .is_err()
    );
    w.apply(1, &l, Order::Bridge(Open(true))).unwrap();
    w.apply(2, &l, Order::Bridge(Board(1))).unwrap();
    assert!(w.fleet.parked(2));
    w.apply(2, &l, Order::Bridge(Share(3, 2))).unwrap();
    assert!(w.valid());
    assert_eq!(bridge::marks(&w, 1)[0].destinations, [(3, 2)]);
    assert!(bridge::marks(&w, 1)[0].controls.is_empty());
    bridge::purge(&mut w, 2);
    assert!(bridge::marks(&w, 1).is_empty());
}
#[test]
fn an_unsafe_cable_does_not_reconnect_on_approach() {
    let (mut w, mut l) = crew();
    for (id, a) in [(2, Call(true)), (1, Offer(2)), (2, Accept(1))] {
        w.apply(id, &l, Order::Bridge(a)).unwrap();
    }
    for distance in [6000, 100] {
        l.online.get_mut(&1).unwrap().xyz[0] = distance;
        w.fleet.safety(&l);
    }
    assert!(w.apply(1, &l, Order::Bridge(Release(2))).is_err());
    w.apply(2, &l, Order::Bridge(Call(true))).unwrap();
}
#[test]
fn a_station_can_be_verified_by_its_founder_or_a_second_explorer() {
    for check in [1, 2] {
        let (mut w, mut l) = crew();
        let bit = sites::flag(2, 3);
        let add = Order::Atlas(atlas::Action::Name("退潮线".into()));
        assert!(w.apply(1, &l, add.clone()).is_err());
        for p in l.online.values_mut() {
            p.flight = false;
            p.port = false;
            p.eva = true;
            p.site = Some(3);
            p.sites = bit;
            p.arrays = bit;
        }
        w.apply(1, &l, add.clone()).unwrap();
        assert!(w.apply(2, &l, add).is_err());
        w.apply(check, &l, Order::Atlas(atlas::Action::Verify))
            .unwrap();
        assert!(w.apply(1, &l, Order::Atlas(atlas::Action::Verify)).is_err());
        assert_eq!(w.pilots[&check].credits, 235);
        assert!(w.valid());
    }
}
#[test]
fn every_screen_renders_offline_and_in_a_two_member_room() {
    use bevy_egui::egui;
    let ctx = egui::Context::default();
    for width in [1280., 820.] {
        let frame = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, width * 0.6));
        let mut squad = Squad::default();
        let mut f = Flight::default();
        let mut pass = Passport::preview("earth", false);
        f.bridge.desk = true;
        update(&mut squad, &mut pass, &mut f);
        if width < 1000. {
            let mut other = Office::default();
            other.beacon(2);
            let pose = Pose {
                ship: pass.log.ship,
                walker: None,
                landed: false,
                variant: 0,
                paint: [0; 3],
                trim: [0; 3],
                bank: 0.,
                utc: 1_767_225_600.,
                velocity: bevy::math::DVec3::ZERO,
                capture_nav: None,
                clock: 0,
                thrust: 0.,
            };
            squad
                .office
                .ingest(2, 123, "友舰", &pose, &other.request().unwrap());
            assert_eq!(squad.office.crew_roles().len(), 2);
        }
        for tab in 0..6 {
            squad.office.desk.select(tab);
            for _ in 0..2 {
                let mut out = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(frame),
                        ..default()
                    },
                    |_| panel(&ctx, frame, &mut squad, &mut f),
                );
                out.textures_delta.clear();
            }
        }
    }
}
