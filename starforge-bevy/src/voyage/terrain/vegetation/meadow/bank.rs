//! Riparian and backshore communities on the same interpolated soil
//! ramp used by the ground material. No extra elevation survey.
use super::*;

#[derive(Clone, Copy, Debug)]
pub(super) struct Bank {
    // Fraction of the site that can hold roots, excluding mobile sand,
    // the newly exposed bar, and salt-sprayed ground near the tide line.
    pub(super) roots: f32,
    // Potential recruitment of semi-aquatic grasses, before shade.
    water: f32,
}

impl Bank {
    pub(super) fn at(y: f32, soil: f32, dry: f32) -> Self {
        // Preserve inland probability and cost where no coastal or
        // fluvial signal reaches this triangle. A low elevation alone
        // cannot distinguish a wet hollow from exposed littoral rock.
        if y >= 12. && (0.0..=1.0).contains(&soil) {
            return Self {
                roots: 1.,
                water: 0.,
            };
        }
        let wash = smooth((-soil - 0.47) / 0.23);
        let drift = smooth((soil - 1.) / 0.42);
        let roots = (1. - wash) * (1. - drift) * smooth((y - 2.4) / 3.2);
        let inland = smooth((-soil - 0.025) / 0.37);
        let coastal = 0.79 * smooth((12. - y) / 5.5) * smooth((y - 2.6) / 2.4);
        let humidity = (1. - smooth((dry - 0.41) / 0.31)) * (1. - drift);
        let frost = 1. - smooth((y - 1280.) / 810.);
        Self {
            roots,
            water: inland.max(coastal) * humidity * frost,
        }
    }

    pub(super) fn drain(self, grade2: f32, local: f32) -> Self {
        if self.water == 0. {
            return self;
        }
        // At fixed altitude, prefer low-gradient pockets. The patch
        // signal is shared with flowers, but broad colonies contain
        // intermittent dry windows rather than a single contour line.
        let pool = 1. - smooth((grade2 - 0.0064) / 0.078);
        let hollow = 0.30 + 0.70 * smooth((local + 0.56) / 0.98);
        Self {
            water: self.water * pool * hollow,
            ..self
        }
    }

    pub(super) fn moisture(self, local: f32) -> f32 {
        local.lerp(0.84 + 0.16 * local, self.water)
    }

    pub(super) fn floor(self, y: f32) -> f32 {
        // Exposed stones already have their own population on the bar.
        self.roots * smooth((y - 5.8) / 4.4) * (1. - 0.87 * self.water)
    }

    pub(super) fn herb(self, shade: f32, seed: u32, upland: Herb) -> Herb {
        if self.water == 0. {
            return upland;
        }
        // A separate draw preserves each plant's genes and LOD as the
        // ground morphs. Reeds close ranks in open wet sites, with
        // sedges persisting under the fringe of a gallery forest.
        let roll = fate(seed ^ 0xd540_3b1a)();
        let light = 1. - smooth((shade - 0.19) / 0.47);
        let wet = self.water * (0.68 + 0.32 * light);
        if roll < wet * (0.39 + 0.48 * self.water) * light {
            Herb::Reed
        } else if roll < wet {
            Herb::Sedge
        } else {
            upland
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn count(bank: Bank, shade: f32) -> [usize; 3] {
        let mut n = [0; 3];
        for seed in 0..4096 {
            let id = match bank.herb(shade, seed, Herb::Oat) {
                Herb::Reed => 0,
                Herb::Sedge => 1,
                Herb::Oat => 2,
                _ => unreachable!(),
            };
            n[id] += 1;
        }
        n
    }

    #[test]
    fn rushes_mix_with_sedges_on_floodplains_above_sea_level() {
        let at = |deposit| Bank::at(34., deposit, 0.18).drain(0.002, 0.35);
        let [reed, sedge, meadow] = count(at(-0.29), 0.);
        assert!(reed > 1550 && sedge > 660 && meadow > 470);
        let [reed, sedge, meadow] = count(at(-0.29), 0.85);
        assert!(reed == 0 && sedge > 1700 && meadow > 1170);
        assert_eq!(count(at(0.), 0.), [0, 0, 4096]);
        assert_eq!(at(-0.70).roots, 0.);
        assert!(at(-0.6).roots < at(-0.49).roots);
        assert!(at(-0.35).floor(34.) < at(0.).floor(34.));
    }

    #[test]
    fn exposed_rock_and_dry_or_frozen_banks_do_not_grow_reeds() {
        for (y, soil, dry, grade) in [
            (6., 0.3, 0.3, 0.34_f32),
            (7., 0.88, 0.88, 0.01),
            (12., -0.48, 0.82, 0.05),
            (2390., -0.39, 0.13, 0.03),
        ] {
            let bank = Bank::at(y, soil, dry).drain(grade * grade, 0.64);
            assert_eq!(count(bank, 0.), [0, 0, 4096]);
            assert_eq!(bank.moisture(0.64), 0.64);
        }
        assert_eq!(Bank::at(2.4, 0., 0.1).roots, 0.);
        assert!(Bank::at(6., 1.42, 0.28).roots < 1e-5);
    }

    #[test]
    fn rising_coast_has_no_eight_metre_contour_switch() {
        let at = |y| Bank::at(y, 0.37, 0.37).drain(0.003, 0.43);
        let n = count(at(8.), 0.);
        assert!(n.iter().all(|&v| v > 420), "{n:?}");
        for edge in [6.5, 8., 12.] {
            let low = count(at(edge - 0.01), 0.);
            let high = count(at(edge + 0.01), 0.);
            assert!(low[0].abs_diff(high[0]) < 50);
        }
        assert_eq!(count(at(13.), 0.), [0, 0, 4096]);
    }
}
