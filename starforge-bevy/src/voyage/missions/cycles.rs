//! Independent commissions. The archive and the live terminal use the same
//! page generator, including the terms in effect when a decision was made.
use super::*;

mod almanac;
mod hydrogen;
mod racks;
mod stations;

pub(super) const TITLES: [&str; 4] = ["物候簿", "长昼台址", "银纬以南", "返空舱"];
pub(super) const LEN: usize = 8;

pub(super) fn episode(line: usize, step: usize, choices: u16) -> Chapter {
    let earlier = choices & ((1 << step) - 1);
    match line {
        0 => almanac::page(step, earlier),
        1 => stations::page(step, earlier),
        2 => hydrogen::page(step, earlier),
        3 => racks::page(step, earlier),
        _ => unreachable!("unknown commission"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_reader_preserves_every_page_including_the_original_offer() {
        for line in 0..TITLES.len() {
            for bits in 0..1u16 << LEN {
                for i in 0..LEN {
                    let c = episode(line, i, bits);
                    let old = episode(line, i, bits & ((1 << i) - 1));
                    assert_eq!(
                        (c.title, c.sender, c.brief),
                        (old.title, old.sender, old.brief)
                    );
                    assert_eq!((c.pay, c.result, c.goals), (old.pay, old.result, old.goals));
                    assert_eq!(c.options.len(), old.options.len());
                    assert!((1..=2).contains(&c.options.len()));
                    assert!((1..=3).contains(&c.goals.len()));
                    assert!((55..=165).contains(&c.pay));
                    assert!(c.title.chars().count() <= 9);
                    assert!(c.brief.chars().count() <= 100, "{}", c.title);
                    assert!(c.result.chars().count() <= 75, "{}", c.title);
                    for (d, e) in c.options.iter().zip(old.options) {
                        assert_eq!(
                            (d.guild, d.label, d.effect, d.reply),
                            (e.guild, e.label, e.effect, e.reply)
                        );
                        assert!(d.guild < GUILDS.len());
                        assert!(d.label.chars().count() <= 10 && d.effect.chars().count() <= 20);
                        assert!(d.reply.chars().count() <= 75, "{}", c.title);
                    }
                }
            }
        }
    }

    #[test]
    fn each_route_has_distinct_work_and_an_ending_and_funds_its_own_equipment() {
        for line in 0..TITLES.len() {
            let mut endings = Vec::new();
            for bits in 0..1u16 << LEN {
                if (0..LEN)
                    .any(|i| bits & (1 << i) != 0 && episode(line, i, bits).options.len() == 1)
                {
                    continue;
                }
                let mut credits = 0;
                let mut evidence = Vec::new();
                for i in 0..LEN {
                    let c = episode(line, i, bits);
                    if c.options.len() == 2 {
                        assert_ne!(c.options[0].guild, c.options[1].guild);
                        let other = bits ^ (1 << i);
                        assert_ne!(
                            episode(line, i + 1, bits).goals,
                            episode(line, i + 1, other).goals
                        );
                    }
                    for &g in c.goals {
                        match g {
                            Build(j) => {
                                assert!(j < PROJECTS.len() && credits >= COST[0]);
                                credits -= COST[0];
                            }
                            Site(b, s) | Transect(b, s) | Array(b, s) => {
                                assert!(s < sites::count(b))
                            }
                            Filed(b) => assert!(evidence.contains(&Orbit(b))),
                            Sealed(b) => assert!(
                                evidence
                                    .iter()
                                    .any(|&g| matches!(g, Site(x, _) | Transect(x, _) if x == b))
                            ),
                            Orbit(b) | Signal(b) | Spectrum(b) | Supply(b) => {
                                assert!(b < crate::voyage::PORT_COUNT)
                            }
                            _ => panic!("unsupported goal {g:?}"),
                        }
                        evidence.push(g);
                    }
                    credits += c.pay;
                }
                assert!(
                    evidence
                        .iter()
                        .any(|g| matches!(g, Signal(_) | Spectrum(_) | Array(..)))
                );
                let reply = episode(line, LEN - 1, bits).options[0].reply;
                assert!(!endings.contains(&reply));
                endings.push(reply);
            }
            assert!(endings.len() >= 4);
        }
    }
}
