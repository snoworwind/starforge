//! Two geophones and a contact source. Accept either side of a baseline.
//! Use horizontal chords for layout and slant ranges for travel times.
use super::*;

#[derive(Debug, Default, Clone, Copy, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Field {
    pub points: [Option<Position>; 3],
    pub arrivals: [u32; 2],
}

fn distance(a: Position, b: Position) -> f64 {
    a.up.distance(b.up) * a.radius()
}

impl Field {
    pub fn count(self) -> usize {
        self.points.iter().flatten().count()
    }

    pub fn valid(self, b: usize, i: usize) -> bool {
        let mut prev = Field::default();
        for (n, p) in self.points.into_iter().enumerate() {
            if let Some(p) = p {
                if n != prev.count()
                    || !p.valid()
                    || p.body != b
                    || sites::near(p) != Some(i)
                    || !prev.ready(p)
                {
                    return false;
                }
                prev.place(p, i);
            }
        }
        prev.arrivals == self.arrivals
    }

    pub fn ready(self, p: Position) -> bool {
        self.count() < 3
            && self
                .points
                .iter()
                .flatten()
                .all(|&q| (28.0..=44.0).contains(&distance(q, p)))
    }

    pub fn spans(self, p: Position) -> String {
        let Some(a) = self.points[0] else {
            return "任选首点 A".into();
        };
        let mut span = format!("A {:.1} m", distance(a, p));
        if let Some(b) = self.points[1] {
            span.push_str(&format!("   B {:.1} m", distance(b, p)));
        }
        span
    }

    pub fn place(&mut self, p: Position, i: usize) {
        let n = self.count();
        self.points[n] = Some(p);
        if n == 2 {
            // Synthetic shallow P-wave speed in m/s, not a geologic claim.
            // Uniform near-surface half-space for each site, sampled at 10 kHz.
            let speed = [1800., 2400., 1500., 680., 1050.][p.body] + 110. * i as f64;
            self.arrivals = [0, 1].map(|j| {
                (10_000. * p.world().distance(self.points[j].unwrap().world()) / speed).round()
                    as u32
            });
        }
    }

    /// The shorter source-receiver path limits timing resolution on this
    /// uniformly sampled, constant-velocity synthetic half-space.
    pub fn aperture(self) -> f64 {
        let [Some(a), Some(b), Some(c)] = self.points else {
            return 0.;
        };
        distance(a, c).min(distance(b, c))
    }

    pub fn result(self) -> String {
        let [a, b] = self.arrivals;
        let c = self.points[2].unwrap().world();
        let range = |n: usize| c.distance(self.points[n].unwrap().world());
        let speed = 10_000. * (range(0) + range(1)) / (f64::from(a) + f64::from(b));
        format!(
            "首波 {:.1} / {:.1} ms   ·   {:.0} m/s",
            a as f64 / 10.,
            b as f64 / 10.,
            speed
        )
    }

    // Prefer a 36 m baseline, but check that a player following the
    // compass can walk there. The result is only a suggestion. Journal
    // validation and the accepted interval remain independent of it.
    pub fn target(self, ship: Position, reverse: bool) -> Option<Position> {
        let a = self.points[0]?;
        if self.count() == 3 {
            return None;
        }
        // The dial calls this every frame. Only a change of station,
        // reference ship or selected side requires another terrain survey.
        type Key = (usize, DVec3, DVec3, f32, DVec3, DVec3, Option<DVec3>, bool);
        thread_local! {
            static LAST: std::cell::Cell<Option<(Key, Option<Position>)>> = const { std::cell::Cell::new(None) };
        }
        let key = (
            a.body,
            ship.world(),
            ship.east,
            ship.yaw,
            a.world(),
            a.east,
            self.points[1].map(|b| b.world()),
            reverse,
        );
        if let Some((old, p)) = LAST.get()
            && key == old
        {
            return p;
        }
        let side = if reverse { -1. } else { 1. };
        let paths = terrain::Footpath::stations(self.points[1].unwrap_or(a));
        let site = sites::near(a);
        let mut best = None;
        let mut accept = |delta: DVec3| {
            let mut target = a;
            target.advance(delta * (1. + a.altitude / a.radius()));

            if self.ready(target) && sites::near(target) == site && paths.clear_leg(ship, target) {
                best = Some(target);
                true
            } else {
                false
            }
        };
        if let Some(b) = self.points[1] {
            let ab = a.offset(b.world()).with_y(0.).normalize();
            let d = distance(a, b);
            // Intersect unequal circles as well, keeping at least 2 m
            // inside both limits so a runner can stop short of the mark.
            'search: for r in [36., 33., 39., 31., 41., 30., 42., 35., 37.] {
                for s in [36., 33., 39., 31., 41., 30., 42., 35., 37.] {
                    let along = (d * d + r * r - s * s) / (2. * d);
                    let offset = (r * r - along * along).max(0.).sqrt();
                    if accept(ab * along + DVec3::Y.cross(ab) * side * offset) {
                        break 'search;
                    }
                }
            }
        } else {
            let out = -a
                .offset(ship.world())
                .with_y(0.)
                .try_normalize()
                .unwrap_or(DVec3::X)
                * side;
            for degrees in [
                0_f64, 6., -6., 12., -12., 18., -18., 24., -24., 30., -30., 36., -36., 48., -48.,
                60., -60., 72., -72.,
            ] {
                let (sin, cos) = degrees.to_radians().sin_cos();
                if accept((out * cos + DVec3::Y.cross(out) * sin) * 36.) {
                    break;
                }
            }
        }
        LAST.set(Some((key, best)));
        best
    }
}

// Relative to the walker's actual heading, not to magnetic north.
pub(super) fn compass(p: Position, q: Position) -> (Vec2, f64) {
    let delta = Quat::from_rotation_y(-p.yaw) * p.offset(q.world()).as_vec3();
    (delta.xz().normalize_or_zero(), distance(p, q))
}
