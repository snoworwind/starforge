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

    // The suggested second station is 36 m outboard. At C intersect
    // two circles instead of directing the walker to an arbitrary bearing.
    pub fn target(self, ship: Position, reverse: bool) -> Option<Position> {
        let mut a = self.points[0]?;
        if self.count() == 3 {
            return None;
        }
        let side = if reverse { -1. } else { 1. };
        let delta = if let Some(b) = self.points[1] {
            let ab = a.offset(b.world()).with_y(0.).normalize();
            let half = distance(a, b) * 0.5;
            ab * half + DVec3::Y.cross(ab) * side * (36. * 36. - half * half).sqrt()
        } else {
            -a.offset(ship.world())
                .with_y(0.)
                .try_normalize()
                .unwrap_or(DVec3::X)
                * 36.
                * side
        };
        a.advance(delta * (1. + a.altitude / a.radius()));
        Some(a)
    }
}

// Relative to the walker's actual heading, not to magnetic north.
pub(super) fn compass(p: Position, q: Position) -> (Vec2, f64) {
    let delta = Quat::from_rotation_y(-p.yaw) * p.offset(q.world()).as_vec3();
    (delta.xz().normalize_or_zero(), distance(p, q))
}
