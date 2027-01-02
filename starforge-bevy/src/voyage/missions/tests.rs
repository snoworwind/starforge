use super::Command::*;
use super::*;

fn reload(log: &mut Journal) {
    assert!(log.valid(), "rejected before save: {log:?}");
    *log = serde_json::from_slice(&serde_json::to_vec(log).unwrap()).unwrap();
    assert!(log.valid(), "rejected after save: {log:?}");
}

fn orbit(log: &mut Journal, b: usize, i: usize) {
    log.mode = Mode::Flight;
    log.walker = None;
    log.ship = sites::orbit(b, i);
    log.visits |= 1 << b;
}

fn field(log: &mut Journal, b: usize, i: usize) {
    orbit(log, b, i);
    land(log);
    assert!(disembark(log));
    scan(log);
}

// Feed stable positions through the same recorder and VAULT used in flight.
// The end-to-end input test exercises the actual steps to reach the Moon.
fn perform(pass: &mut Passport, f: &mut Flight, goal: Goal) {
    let log = &mut pass.log;
    match goal {
        Signal(_) | Spectrum(_) | Array(..) => instruments::testify(log, goal),
        Supply(b) => market::testify(log, b),
        Port(b) => orbit(log, b, 0),
        Orbit(b) | Repeat(b) => {
            orbit(log, b, 0);
            scan(log);
        }
        Site(b, i) | Revisit(b, i) => field(log, b, i),
        Transect(b, i) => {
            field(log, b, i);
            reload(log);
            let mut p = log.walker.unwrap();
            p.advance(DVec3::X * 65.);
            p.altitude = terrain::local_height(b, p.up, Some(terrain::Landing::at(log.ship)));
            log.walker = Some(p);
            scan(log);
        }
        SealSites(..) | SealProfile(..) | FileRepeat(_) => {
            rooms::activate(pass, f, rooms::Station::Archive, None);
        }
        Filed(b) | Sealed(b) => {
            if goal.waypoint(log).is_some() {
                if goal == Filed(b) {
                    orbit(log, b, 0);
                    scan(log);
                } else {
                    field(log, b, 0);
                }
            }
            rooms::activate(pass, f, rooms::Station::Archive, None);
        }
        Build(g) => {
            assert!(execute(pass, f, Invest(g, 0)));
        }
    }
    reload(&mut pass.log);
}

#[test]
fn every_route_survives_reloads_failed_diagnosis_and_single_settlement() {
    for branch in 0..8 {
        let mut p = Passport::preview("earth", false);
        let mut f = Flight::default();
        for i in 0..COUNT {
            assert_eq!(p.log.ops.step, i);
            let c = p.log.ops.chapter();
            let pick = match i {
                2 => branch & 1,
                5 => (branch >> 1) & 1,
                11 => branch >> 2,
                _ => 0,
            };
            let choose = Decide(i, pick);
            let mut count = 0;
            while let Some(goal) = current(&p.log, Focus::Story) {
                assert!(count < 3, "unreachable {goal:?}");
                assert!(!execute(&mut p, &mut f, choose));
                let ui = sheet(&p.log, &f, Page::Story, 0).unwrap();
                assert!(ui.hint.is_some() && ui.result.is_empty());
                if i == 0 {
                    assert_eq!(ui.actions[0].command, Return(Focus::Story));
                }
                if let Build(g) = goal {
                    assert!(rows(&p.log, Page::Projects)[g].tracked);
                }
                if i == 4 {
                    assert_eq!(goal, Transect(4, if branch & 1 == 0 { 2 } else { 0 }));
                }
                if i == 6 {
                    assert_eq!(
                        goal.target().unwrap().0,
                        if branch & 2 == 0 { 5 } else { 7 }
                    );
                }
                perform(&mut p, &mut f, goal);
                count += 1;
            }
            let before = p.log.ops.credits;
            if i == DIAGNOSIS {
                assert!(sheet(&p.log, &f, Page::Story, 0).unwrap().timing);
                assert!(execute(&mut p, &mut f, Decide(i, 1)));
                reload(&mut p.log);
                assert!(
                    sheet(&p.log, &f, Page::Story, 0)
                        .unwrap()
                        .result
                        .contains("重新核算")
                );
                assert_eq!((p.log.ops.step, p.log.ops.credits), (i, before));
            }
            assert!(execute(&mut p, &mut f, choose));
            reload(&mut p.log);
            assert!(!execute(&mut p, &mut f, choose));
            assert_eq!(p.log.ops.credits, before + c.pay);
            let receipt = sheet(&p.log, &f, Page::Story, 0).unwrap();
            assert!(receipt.result.contains(c.options[pick].reply));
            assert!(p.log.ops.receipt && execute(&mut p, &mut f, Continue(i + 1)));
            assert!(!execute(&mut p, &mut f, Continue(i + 1)));
            reload(&mut p.log);
        }
        assert_eq!(
            p.log.ops.policy(),
            Some(if branch & 4 == 0 { 2 } else { 1 })
        );
        assert_eq!(rows(&p.log, Page::Archive).len(), COUNT);
        assert_eq!(p.log.ops.credits, 1150); // 1,320 less 200, plus the 30 CR co-sample
        for i in 0..COUNT {
            let old = sheet(&p.log, &f, Page::Archive, i).unwrap();
            let c = chapter(COUNT - i - 1, p.log.ops.choices);
            assert_eq!(old.title, c.title);
            assert!(old.result.contains(c.result) && old.actions.is_empty());
        }
        assert!(tracker(&p.log, &f).is_none());

        // Starting with just the inquiry budget, both policies can fund
        // any depot layout. Each manifest and signed receipt must survive.
        for allocation in 0u8..8 {
            let mut freight = Passport::preview("earth", false);
            freight.log = p.log.clone();
            assert_eq!(rows(&freight.log, Page::Projects).len(), 4);
            for n in 0..3 {
                let plan = if allocation & (1 << n) == 0 {
                    Plan::Bulk
                } else {
                    Plan::Reserve
                };
                assert!(execute(&mut freight, &mut f, Compare(n, plan)));
                let mut count = 0;
                while let Some(goal) = current(&freight.log, Focus::Freight) {
                    assert!(count < 2);
                    assert!(!execute(&mut freight, &mut f, Ship(n, plan)));
                    perform(&mut freight, &mut f, goal);
                    count += 1;
                }
                let price = plan.price(&freight.log.ops);
                let funds = freight.log.ops.credits;
                let cmd = Ship(n, plan);
                let s = sheet(&freight.log, &f, Page::Projects, 3).unwrap();
                assert!(
                    s.actions
                        .iter()
                        .any(|b| b.confirm && b.enabled && b.command == cmd)
                );
                assert!(execute(&mut freight, &mut f, cmd));
                reload(&mut freight.log);
                assert!(!execute(&mut freight, &mut f, cmd));
                assert_eq!(freight.log.ops.credits, funds - price);
                assert!(execute(&mut freight, &mut f, Read(n + 1)));
                reload(&mut freight.log);
            }
            let expected = 3 * 15 + allocation.count_ones() * 30;
            let demand = [Repeat(3), Repeat(4), Repeat(2)];
            assert_eq!(freight.log.ops.freight.premium(&demand), expected);
            let network = sheet(&freight.log, &f, Page::Projects, 3).unwrap();
            assert_eq!(network.goals.len(), 3);
            assert!(
                network
                    .actions
                    .iter()
                    .any(|a| a.command == Open(Page::Contracts))
            );
            assert!(tracker(&freight.log, &f).is_none());
            assert_eq!(rows(&freight.log, Page::Archive).len(), COUNT + 3);
            assert_eq!(
                sheet(&freight.log, &f, Page::Story, 0).unwrap().title,
                "自由开拓"
            );
        }
    }
}

#[test]
fn three_parallel_books_cover_every_site_then_require_fresh_measurements() {
    let mut p = Passport::preview("earth", false);
    let mut f = Flight::default();
    for n in 0..contracts::BOOK + sites::TOTAL as u32 {
        for g in 0..3 {
            assert!(execute(&mut p, &mut f, Sign(g, n)));
            assert!(!execute(&mut p, &mut f, Sign(g, n)));
            if n >= contracts::BOOK {
                assert!(!execute(&mut p, &mut f, Deliver(g, n)));
            }
        }
        for g in 0..3 {
            let mut count = 0;
            while let Some(goal) = current(&p.log, Focus::Contract(g)) {
                assert!(count < 3, "unreachable {g}/{n}: {goal:?}");
                assert!(
                    sheet(&p.log, &f, Page::Contracts, g)
                        .unwrap()
                        .hint
                        .is_some()
                );
                perform(&mut p, &mut f, goal);
                count += 1;
            }
            let before = p.log.ops.credits;
            let pay = p.log.ops.orders[g].quote.unwrap();
            assert!(execute(&mut p, &mut f, Deliver(g, n)));
            reload(&mut p.log);
            assert!(!execute(&mut p, &mut f, Deliver(g, n)));
            assert_eq!(p.log.ops.credits, before + pay);
        }
    }
    assert_eq!(p.log.sites, (1u32 << sites::TOTAL) - 1);
    assert_eq!(p.log.orbital, 511);
    assert_eq!(rows(&p.log, Page::Archive).len(), 15 + 9 + sites::TOTAL + 9);
    assert_eq!(p.log.ops.rep, [contracts::BOOK + sites::TOTAL as u32; 3]);
}

#[test]
fn locked_quote_repeats_cancellation_and_project_power_have_real_effects() {
    let mut p = Passport::preview("earth", false);
    let mut f = Flight::default();
    scan(&mut p.log);
    assert!(execute(&mut p, &mut f, Sign(2, 0)));
    assert!(!execute(&mut p, &mut f, Deliver(2, 0)));
    scan(&mut p.log);
    assert!(execute(&mut p, &mut f, Cancel(2, 0)));
    assert!(execute(&mut p, &mut f, Sign(2, 0)));
    assert!(!execute(&mut p, &mut f, Deliver(2, 0)));
    scan(&mut p.log);
    assert!(execute(&mut p, &mut f, Deliver(2, 0)));
    assert_eq!(p.log.ops.credits, 65);
    assert!(!execute(&mut p, &mut f, Invest(0, 0)));
    assert!(execute(&mut p, &mut f, Sign(0, 0)));
    assert!(execute(&mut p, &mut f, Decide(0, 0)));
    assert!(execute(&mut p, &mut f, Invest(0, 0)));
    assert!(!execute(&mut p, &mut f, Invest(0, 0)));
    assert_eq!(p.log.ops.orders[0].quote, Some(90));
    assert!(p.log.ops.quote(0) > 90);
    assert!((p.log.ops.scan_time() - 1.4).abs() < 1e-5);
    perform(&mut p, &mut f, Orbit(3));
    assert!(execute(&mut p, &mut f, Deliver(0, 0)));
    assert_eq!(p.log.ops.credits, 125);
    assert!(execute(&mut p, &mut f, Invest(1, 0)));
    assert_eq!(p.log.ops.scan_time(), 1.6);
    perform(&mut p, &mut f, Transect(2, 1));
    assert_eq!(p.log.ops.credits, 55);
    scan(&mut p.log);
    assert_eq!(p.log.ops.credits, 55);
    assert!(execute(&mut p, &mut f, Connect(0)));
    assert_eq!(p.log.ops.power(1), 0);
}

#[test]
fn legacy_records_have_no_invented_baseline_and_invalid_operations_are_rejected() {
    let mut log = Journal::new(2);
    log.record();
    log.sites = sites::flag(2, 3);
    log.samples = 1 << 2;
    let mut json = serde_json::to_value(&log).unwrap();
    json.as_object_mut().unwrap().remove("ops");
    json.as_object_mut().unwrap().remove("plotted");
    let mut old: Journal = serde_json::from_value(json).unwrap();
    assert!(old.valid() && current(&old, Focus::Story).is_none());
    assert!(Site(2, 3).met(&old, default()));
    assert!(!Transect(2, 3).met(&old, default()));
    old.ops.step = usize::MAX;
    assert!(!old.valid());
    old.ops = default();
    old.ops.profiles = 1 << 15;
    assert!(!old.valid());
    old.ops = default();
    old.ops.focus = Focus::Contract(usize::MAX);
    assert!(!old.valid());
    old.ops = default();
    old.ops.level[1] = 4;
    assert!(!old.valid());
    old.ops = default();
    old.ops.orders[1].quote = Some(1_000_000);
    assert!(!old.valid());
}

#[test]
fn a_course_or_a_stale_click_cannot_commit_or_hijack_navigation() {
    let mut p = Passport::preview("earth", false);
    let mut f = Flight::default();
    f.set_course(Course::Descent { from: p.log.ship });
    assert!(!execute(&mut p, &mut f, Sign(0, 0)));
    f.course = None;
    assert!(!execute(&mut p, &mut f, Mark(Focus::Contract(3))));
    assert!(!execute(&mut p, &mut f, Mark(Focus::Contract(0))));
    assert!(!execute(&mut p, &mut f, Sign(0, 1)));
    assert!(!f.guidance && p.log.ops.orders[0].quote.is_none());
}

#[test]
fn plot_the_orbital_pass_over_the_next_field_site() {
    let mut pass = Passport::preview("earth", false);
    let mut f = Flight::default();
    for (guild, n, b, i) in [(0, 1, 0, 1), (0, 2, 1, 2), (1, 3, 4, 1)] {
        pass.log.ops.orders[guild] = Order {
            delivered: n,
            ..default()
        };
        assert!(execute(&mut pass, &mut f, Sign(guild, n)));
        let cmd = Mark(Focus::Contract(guild));
        f.target = b;
        f.guidance = true;
        f.waypoint[b] = (i + 1) % sites::count(b);
        let card = sheet(&pass.log, &f, Page::Contracts, guild).unwrap();
        let hint = card.hint.as_ref().unwrap();
        assert!(hint.detail.contains("Tab") && hint.detail.contains(sites::get(b, i).label));
        assert!(
            tracker(&pass.log, &f)
                .unwrap()
                .1
                .contains(sites::get(b, i).label)
        );
        let preview = card.actions.iter().find(|a| a.command == cmd).unwrap();
        assert!(preview.effect.contains(sites::get(b, i).label));
        assert!(execute(&mut pass, &mut f, cmd));
        assert_eq!((f.target, f.site()), (b, i));
        assert!(f.course.is_none());
    }
}

#[test]
fn sealed_evidence_belongs_to_the_measured_site_and_profile() {
    let mut p = Passport::preview("earth", false);
    let mut f = Flight::default();
    field(&mut p.log, 3, 1);
    rooms::activate(&mut p, &mut f, rooms::Station::Archive, None);
    p.log.ops.orders[1].delivered = 2;
    assert!(execute(&mut p, &mut f, Sign(1, 2)));
    field(&mut p.log, 3, 0);
    assert_eq!(chart_sample(&p.log, 3, 0), "样本待封");
    assert_eq!(chart_sample(&p.log, 3, 1), "已归档");
    assert_eq!(pending_files(&p.log), 1);
    rooms::activate(&mut p, &mut f, rooms::Station::Archive, Some(1));
    assert_eq!(pending_files(&p.log), 0);
    perform(&mut p, &mut f, Transect(3, 0));
    assert_eq!(chart_sample(&p.log, 3, 0), "剖面待封");
    assert_eq!(rooms::readings(&p.log, &f)[2].detail, "1 PENDING");
    assert!(Sealed(3).met(&p.log, default()));
    assert!(SealSites(3, &[0, 1]).met(&p.log, default()));
    assert_eq!(current(&p.log, Focus::Contract(1)), Some(SealProfile(3, 0)));
    assert_eq!(deck_pin(&p.log), Some(rooms::Station::Archive.face().0));
    rooms::activate(&mut p, &mut f, rooms::Station::Archive, Some(0));
    reload(&mut p.log);
    assert!(!execute(&mut p, &mut f, Deliver(1, 2)));
    rooms::activate(&mut p, &mut f, rooms::Station::Archive, Some(1));
    reload(&mut p.log);
    assert_eq!(chart_sample(&p.log, 3, 0), "已归档");
    assert_eq!(rooms::readings(&p.log, &f)[2].detail, "0 PENDING");
    assert!(execute(&mut p, &mut f, Deliver(1, 2)));
}

#[test]
fn filing_a_repeat_requires_a_vault_visit_after_the_signed_measurement() {
    let mut p = Passport::preview("earth", false);
    let mut f = Flight::default();
    field(&mut p.log, 2, 0);
    perform(&mut p, &mut f, Filed(8));
    p.log.ops.orders[2].delivered = 4;
    for cancel in [true, false] {
        assert!(execute(&mut p, &mut f, Sign(2, 4)));
        perform(&mut p, &mut f, Repeat(8));
        rooms::activate(&mut p, &mut f, rooms::Station::Archive, Some(1));
        assert_eq!(current(&p.log, Focus::Contract(2)), Some(FileRepeat(8)));
        assert_eq!(chart_observation(&p.log, 8), "复测待封");
        assert_eq!(pending_files(&p.log), 1);
        assert!(!execute(&mut p, &mut f, Deliver(2, 4)));
        rooms::activate(&mut p, &mut f, rooms::Station::Archive, Some(0));
        reload(&mut p.log);
        assert!(execute(
            &mut p,
            &mut f,
            if cancel { Cancel(2, 4) } else { Deliver(2, 4) }
        ));
    }
}

#[test]
fn relay_fees_require_the_first_signed_reading_and_actual_delivery() {
    let mut p = Passport::preview("earth", false);
    let mut f = Flight::default();
    p.log.ops.level[2] = 2;
    p.log.ops.online = Some(2);
    for cancel in [true, false] {
        assert!(execute(&mut p, &mut f, Sign(2, 0)));
        perform(&mut p, &mut f, Repeat(0));
        assert_eq!(p.log.ops.orders[2].relay, 0);
        perform(&mut p, &mut f, Repeat(2));
        perform(&mut p, &mut f, Repeat(2));
        assert_eq!(p.log.ops.orders[2].relay, 10);
        assert_eq!(p.log.ops.credits, 0);
        // 65 plus 20% facility markup plus 10 for powered forwarding.
        assert!(
            sheet(&p.log, &f, Page::Contracts, 2)
                .unwrap()
                .result
                .contains("88 CR")
        );
        assert!(execute(
            &mut p,
            &mut f,
            if cancel { Cancel(2, 0) } else { Deliver(2, 0) }
        ));
        reload(&mut p.log);
    }
    assert_eq!(p.log.ops.credits, 88);
}

#[test]
fn each_cold_chain_rotation_requires_a_new_surface_sample_at_the_correct_site() {
    let mut seen = 0u32;
    let mut p = Passport::preview("earth", false);
    let mut f = Flight::default();
    p.log.ops.orders[1].delivered = contracts::BOOK;
    for n in contracts::BOOK..contracts::BOOK + sites::TOTAL as u32 {
        let goal = p.log.ops.order(1).goals[1];
        let Revisit(b, i) = goal else {
            panic!("missing field check")
        };
        seen |= sites::flag(b, i);
        field(&mut p.log, b, i);
        assert!(execute(&mut p, &mut f, Sign(1, n)));
        perform(&mut p, &mut f, Repeat(b));
        field(&mut p.log, b, (i + 1) % sites::count(b));
        assert_eq!(current(&p.log, Focus::Contract(1)), Some(goal));
        assert!(!execute(&mut p, &mut f, Deliver(1, n)));
        perform(&mut p, &mut f, goal);
        assert!(execute(&mut p, &mut f, Deliver(1, n)));
    }
    assert_eq!(seen, (1u32 << sites::TOTAL) - 1);
}

#[test]
fn beacon_survey_does_not_reveal_order_before_the_calculation() {
    for choices in [0, 1 << 5] {
        for step in 0..=DIAGNOSIS {
            let c = chapter(step, choices);
            assert!(!c.result.contains("08:06:00"));
            if step < DIAGNOSIS {
                assert!(c.options.iter().all(|d| !d.reply.contains("红脉冲先发")));
            }
        }
        let c = chapter(DIAGNOSIS, choices);
        for number in ["12:35:28", "11 848", "480", "4 200", "12:08:31", "14 551"] {
            assert!(c.result.contains(number));
        }
        assert!(c.options[1].reply.contains("队列日志"));
        assert!(!c.options[1].reply.contains("08:00"));
        assert!(c.options[0].reply.contains("26 分 57 秒"));
    }
}

#[test]
fn the_next_stop_prefers_local_work_without_invalidating_other_orders() {
    let mut p = Passport::preview("moon", false);
    let mut f = Flight::default();
    let survey = Focus::Contract(0);
    assert!(execute(&mut p, &mut f, Sign(0, 0)));
    assert_eq!(current(&p.log, survey), Some(Orbit(3)));
    assert_eq!(
        sheet(&p.log, &f, Page::Contracts, 0).unwrap().actions[0].command,
        Return(survey)
    );
    scan(&mut p.log);
    assert_eq!(current(&p.log, survey), Some(Orbit(2)));
    assert!(execute(&mut p, &mut f, Cancel(0, 0)));
    p.log.ops.orders[0].delivered = 3;
    orbit(&mut p.log, 1, 1);
    land(&mut p.log);
    assert!(disembark(&mut p.log));
    assert!(execute(&mut p, &mut f, Sign(0, 3)));
    reload(&mut p.log);
    assert_eq!(current(&p.log, survey), Some(Site(1, 1)));
    assert!(tracker(&p.log, &f).unwrap().1.contains("按住 R"));
    scan(&mut p.log);
    assert_eq!(current(&p.log, survey), Some(Site(1, 0)));
    assert!(execute(&mut p, &mut f, Mark(survey)));
    assert_eq!((f.target, f.site()), (1, 0));
    assert!(!execute(&mut p, &mut f, Deliver(0, 3)));
    assert_eq!(
        next_stop(&p.log, &[Repeat(1), Revisit(1, 1)], default()),
        Some(Revisit(1, 1))
    );
}

#[test]
fn sample_receipt_distinguishes_a_paid_revisit_from_an_optional_profile() {
    let mut p = Passport::preview("earth", false);
    let mut f = Flight::default();
    let n = contracts::BOOK;
    p.log.ops.orders[1].delivered = n;
    // Old logs have the coastal sample but no coordinates.
    orbit(&mut p.log, 2, 3);
    land(&mut p.log);
    assert!(disembark(&mut p.log));
    p.log.record();
    for stage in 0..4 {
        assert!(execute(&mut p, &mut f, Sign(1, n)));
        if stage == 2 {
            let mut q = p.log.walker.unwrap();
            q.advance(DVec3::X * 65.);
            q.altitude = terrain::local_height(2, q.up, Some(terrain::Landing::at(p.log.ship)));
            p.log.walker = Some(q);
        }
        let note = scan(&mut p.log);
        assert!(note.contains("科西嘉西岸本期复采已登记"), "{stage} {note}");
        assert_eq!(current(&p.log, Focus::Contract(1)), Some(Repeat(2)));
        assert!(execute(&mut p, &mut f, Cancel(1, n)));
        reload(&mut p.log);
    }
}

#[test]
fn optional_originals_are_not_spoilers_or_a_reason_to_revisit_a_branch() {
    for i in 0..COUNT {
        for bits in [0, 4, 32, 36, u16::MAX] {
            let a = original(i, bits).unwrap();
            let b = original(i, bits & ((1 << (i + 1)) - 1)).unwrap();
            assert_eq!(a.lines, b.lines);
            assert!(a.lines.iter().all(|line| line.chars().count() <= 90));
        }
    }
}

#[test]
fn independent_books_can_be_interleaved_and_every_branch_is_replayable() {
    fn walk(p: &mut Passport, f: &mut Flight, line: usize, leaves: &mut usize) {
        let b = &p.log.ops.books[line];
        let i = b.step;
        if i == cycles::LEN {
            *leaves += 1;
            return;
        }
        let c = b.page(line, i);
        let mut seen = 0;
        while let Some(g) = current(&p.log, Focus::Book(line)) {
            let s = sheet(&p.log, f, Page::Books, line).unwrap();
            assert!(s.hint.is_some() && s.original.is_none());
            assert!(!execute(p, f, Bind(line, i, 0)));
            if let Build(_) = g {
                p.log.ops.credits += 100;
            }
            perform(p, f, g);
            seen += 1;
            assert!(seen <= c.goals.len(), "stuck on {line} / {i}");
        }
        let checkpoint = p.log.clone();
        let s = sheet(&p.log, f, Page::Books, line).unwrap();
        for (pick, d) in c.options.iter().enumerate() {
            p.log = checkpoint.clone();
            let cmd = Bind(line, i, pick);
            assert!(
                s.actions
                    .iter()
                    .any(|a| a.command == cmd && a.confirm == (c.options.len() > 1))
            );
            assert!(execute(p, f, cmd));
            reload(&mut p.log);
            assert!(!execute(p, f, cmd));
            assert_eq!(p.log.ops.credits, checkpoint.ops.credits + c.pay);
            assert_eq!(p.log.ops.step, 0);
            let old = sheet(&p.log, f, Page::Archive, 0).unwrap();
            assert!(old.result.contains(d.reply));
            let live = sheet(&p.log, f, Page::Books, line).unwrap();
            let first = live.original.unwrap();
            assert_eq!(old.original, Some(first));
            assert!(
                first
                    .lines
                    .iter()
                    .all(|text| !text.is_empty() && text.chars().count() <= 65)
            );
            assert_eq!(
                leaves::supplement(line, i, p.log.ops.books[line].choices | (!0 << (i + 1))),
                Some(first)
            );
            assert!(execute(p, f, Next(line, i + 1)));
            assert!(!execute(p, f, Next(line, i + 1)));
            walk(p, f, line, leaves);
        }
    }
    for i in 0..cycles::TITLES.len() {
        let mut p = Passport::preview("earth", false);
        let mut f = Flight::default();
        let mut leaves = 0;
        walk(&mut p, &mut f, i, &mut leaves);
        assert!(leaves >= 4);
    }
    let mut p = Passport::preview("earth", false);
    let mut f = Flight::default();
    for i in 0..4 {
        while let Some(goal) = current(&p.log, Focus::Book(i)) {
            perform(&mut p, &mut f, goal);
        }
        assert!(execute(&mut p, &mut f, Bind(i, 0, 0)));
        reload(&mut p.log);
    }
    for i in [3, 1, 0, 2] {
        assert!(p.log.ops.books[i].receipt);
        assert!(execute(&mut p, &mut f, Next(i, 1)));
    }
    assert_eq!(rows(&p.log, Page::Archive).len(), 4);
}

#[test]
fn old_saves_keep_their_books_and_the_new_ledger_starts_empty() {
    let mut p = Passport::preview("earth", false);
    let mut f = Flight::default();
    scan(&mut p.log);
    assert!(execute(&mut p, &mut f, Decide(0, 0)));
    let mut json = serde_json::to_value(&p.log).unwrap();
    for k in ["market", "books", "instruments"] {
        json["ops"].as_object_mut().unwrap().remove(k);
    }
    let mut log: Journal = serde_json::from_value(json).unwrap();
    reload(&mut log);
    assert_eq!(log.ops.credits, 70);
    assert!(log.ops.receipt && log.ops.books.iter().all(|b| b.step == 0));
    for invalid in [
        Focus::Book(4),
        Focus::Port(9),
        Focus::Field(expeditions::SLOTS),
    ] {
        log.ops.focus = invalid;
        assert!(!log.valid());
    }
    log.ops.focus = Focus::Off;
    log.ops.books[3].step = usize::MAX;
    assert!(!log.valid());
}

#[test]
fn every_survey_entry_can_be_pinned_and_reviewed() {
    let mut p = Passport::preview("earth", false);
    let mut f = Flight::default();
    let rows = rows(&p.log, Page::Field);
    assert_eq!(rows.len(), expeditions::SLOTS);
    for n in 0..rows.len() {
        let focus = Focus::Field(n);
        assert!(execute(&mut p, &mut f, Track(focus)));
        let s = sheet(&p.log, &f, Page::Field, n).unwrap();
        assert!(s.hint.is_some());
        let g = current(&p.log, focus).unwrap();
        perform(&mut p, &mut f, g);
        assert_eq!(current(&p.log, focus), None);
        let s = sheet(&p.log, &f, Page::Field, n).unwrap();
        assert!(!s.result.is_empty());
        assert!(s.actions.iter().any(|a| a.command == Track(Focus::Off)));
    }
}

#[test]
fn a_side_story_can_plot_the_final_landmark_and_keep_its_place_while_trading() {
    let mut p = Passport::preview("earth", false);
    let mut f = Flight::default();
    p.log.ops.books[1].step = 5;
    assert_eq!(Orbit(3).route_goal(&p.log, Focus::Book(1)), Site(3, 2));
    p.log.ops.books[1].step = 0;
    perform(&mut p, &mut f, Signal(2));
    assert!(execute(&mut p, &mut f, Bind(3, 0, 0)));
    assert!(execute(&mut p, &mut f, Next(3, 1)));
    let source = sheet(&p.log, &f, Page::Books, 3).unwrap();
    assert_eq!(source.actions[0].command, View(Page::Market, 0));
    let water = sheet(&p.log, &f, Page::Market, 0).unwrap();
    assert!(execute(&mut p, &mut f, water.actions[0].command));
    assert!(execute(&mut p, &mut f, Mark(Focus::Port(4))));
    assert_eq!(p.log.ops.focus, Focus::Book(3));
    assert_eq!(f.target, 4);
    assert!(execute(&mut p, &mut f, Mark(Focus::Book(3))));
    assert_eq!(f.target, 3);
    orbit(&mut p.log, 3, 0);
    arrive(&mut p.log);
    let dest = sheet(&p.log, &f, Page::Books, 3).unwrap();
    assert_eq!(dest.actions[0].command, View(Page::Market, 1));
    let sell = sheet(&p.log, &f, Page::Market, 1).unwrap();
    assert!(execute(&mut p, &mut f, sell.actions[0].command));
    assert_eq!(current(&p.log, Focus::Book(3)), None);
    assert!(execute(&mut p, &mut f, Bind(3, 1, 0)));
    reload(&mut p.log);
}

#[test]
fn failed_field_checkpoints_survive_menu_clicks_and_can_be_retried_mid_course() {
    let dir = std::env::temp_dir().join(format!("starforge-safety-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let file = dir.join("sol.json");
    let backup = file.with_extension("bak");
    let mut pass = Passport::preview("earth", false);
    pass.test_path = Some(file.clone());
    let mut f = Flight::default();
    assert!(f.save(&mut pass, false));
    std::fs::create_dir(&backup).unwrap();
    instruments::testify(&mut pass.log, Signal(2));
    pass.log.ops.credits = 15;
    f.plot((3, 2));
    assert!(!f.save(&mut pass, false));
    assert!(f.pending_checkpoint.is_some());
    // An unsuccessful signed transaction must never leak into the retry.
    assert!(!execute(&mut pass, &mut f, Bind(3, 0, 0)));
    assert_eq!(pass.log.ops.books[3].step, 0);
    f.set_course(Course::Passage {
        from: pass.log.ship,
        to: Position::anchor(3),
        km: 1.,
    });
    trajectory(f.course.unwrap(), &mut pass.log, 0.8);
    assert!(!f.before_exit(&mut pass));
    assert_eq!(journal::read(&file).unwrap().unwrap().ops.credits, 0);
    std::fs::remove_dir(&backup).unwrap();
    assert!(f.before_exit(&mut pass));
    let saved = journal::read(&file).unwrap().unwrap();
    assert_eq!(saved.ship.body, 2);
    assert_eq!(saved.plotted, Some((3, 2)));
    assert_eq!(saved.ops.credits, 15);
    assert!(saved.ops.instruments.signal(2));
    assert_eq!(saved.ops.books[3].step, 0);
    assert!(f.pending_checkpoint.is_none());
    assert_eq!(journal::read(&backup).unwrap().unwrap().ops.credits, 0);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn local_notebook_is_accessible_without_changing_the_story_pin() {
    let mut p = Passport::preview("earth", false);
    let f = Flight::default();
    for b in 0..5 {
        for i in 0..sites::count(b) {
            orbit(&mut p.log, b, i);
            let n = local_observation(&p.log);
            let before = sheet(&p.log, &f, Page::Field, n).unwrap();
            assert!(before.original.is_none() && before.brief.contains("手记"));
            instruments::testify(&mut p.log, Array(b, i));
            reload(&mut p.log);
            let after = sheet(&p.log, &f, Page::Field, n).unwrap();
            assert_eq!(after.original, notebooks::note(b, i));
            assert_eq!(p.log.ops.focus, Focus::Story);
        }
    }
}

#[test]
fn captains_can_schedule_every_shift_in_reverse_and_keep_all_the_mail() {
    let mut p = Passport::preview("earth", false);
    let mut f = Flight::default();
    for order in &mut p.log.ops.orders {
        order.delivered = contracts::BOOK;
    }
    let mut seen = std::collections::BTreeSet::new();
    let mut titles = std::collections::BTreeSet::new();
    for g in 0..3 {
        for k in (0..shifts::size(g) as u8).rev() {
            let n = p.log.ops.orders[g].delivered;
            let s = Shift(g, n, k);
            let available = rows(&p.log, Page::Contracts);
            let mut commands = (0..available.len())
                .map(|i| sheet(&p.log, &f, Page::Contracts, i).unwrap().actions[0].command);
            assert!(commands.any(|a| a == s || (k == 0 && a == Sign(g, n))));
            assert!(execute(&mut p, &mut f, s));
            assert!(execute(&mut p, &mut f, Cancel(g, n)));
            assert!(execute(&mut p, &mut f, s));
            reload(&mut p.log);
            let j = p.log.ops.order(g);
            assert_eq!(j.title, job(g, contracts::BOOK + u32::from(k)).title);
            assert!(titles.insert(j.title) && seen.insert(j.result));
            for _ in 0..3 {
                if let Some(goal) = current(&p.log, Focus::Contract(g)) {
                    perform(&mut p, &mut f, goal);
                }
            }
            assert!(execute(&mut p, &mut f, Deliver(g, n)));
            if k > 0 {
                assert!(!execute(&mut p, &mut f, Shift(g, n + 1, k)));
            }
            reload(&mut p.log);
        }
        assert_eq!(p.log.ops.orders[g].laps(g), 1);
        assert_eq!(p.log.ops.orders[g].stamps(g), 0);
    }
    assert_eq!(rows(&p.log, Page::Archive).len(), 15 + 18 + sites::TOTAL);
    for i in 0..15 + 18 + sites::TOTAL {
        let s = sheet(&p.log, &f, Page::Archive, i).unwrap();
        seen.remove(s.result.as_str());
    }
    assert!(seen.is_empty());
    assert!(!execute(&mut p, &mut f, Shift(0, contracts::BOOK + 9, 255)));
}
#[test]
fn old_rotation_and_invalid_manifest_bits() {
    let mut p = Passport::preview("earth", false);
    let old: Order = serde_json::from_str(
        r#"{"delivered":17,"quote":null,"relay":0,"fresh":{"measured":0,"filed":0,"sites":0}}"#,
    )
    .unwrap();
    assert_eq!(old.stamps(0), 7);
    assert_eq!(old.assignment(0), 8);
    assert_eq!(old.read(0), 511);
    p.log.ops.orders[0] = old;
    assert!(p.log.valid());
    p.log.ops.orders[0].round = Some(0x8003);
    assert!(!p.log.valid());
    p.log.ops.orders[0].round = None;
    p.log.ops.orders[0].chosen = Some(17);
    assert!(!p.log.valid());
}

#[test]
fn combine_lunar_orders_before_scanning_and_preview_the_water_run() {
    let mut p = Passport::preview("earth", false);
    let mut f = Flight::default();
    for o in &mut p.log.ops.orders {
        o.delivered = contracts::BOOK;
    }
    let n = contracts::BOOK;
    p.log.ops.credits = 150;
    assert!(execute(&mut p, &mut f, Shift(0, n, 3)));
    assert!(execute(&mut p, &mut f, Shift(2, n, 2)));
    let index = 3; // first alternative after the three permanent client rows
    let s = sheet(&p.log, &f, Page::Contracts, index).unwrap();
    assert!(
        rows(&p.log, Page::Contracts)[index]
            .tag
            .contains("同测 3 单")
    );
    assert!(s.actions[0].effect.contains("月球可同测 3 单"));
    assert_eq!(s.actions[1].command, View(Page::Market, 13));
    assert!(
        s.actions[1].effect.contains("净水 4 箱，毛利 +52 CR"),
        "{}",
        s.actions[1].effect
    );
    assert!(execute(&mut p, &mut f, s.actions[0].command));
    orbit(&mut p.log, 3, 0);
    scan(&mut p.log);
    for o in p.log.ops.orders {
        assert_ne!(o.fresh.measured & (1 << 3), 0);
    }
    assert_eq!(shifts::common(&p.log.ops, 1, 3), 0);
    assert!(matches!(
        current(&p.log, Focus::Contract(1)),
        Some(Revisit(3, _))
    ));
    assert_eq!(p.log.ops.credits, 150);
}
