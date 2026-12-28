//! Simulated, already motion-reduced station archives. DE440s positions
//! are frozen at the plate epoch. Positive lag means later than station A.
//! The two directions on a three-station plate lie on the same annulus:
//! no amount of precision on A–B alone can identify the right one.
use super::Case;
use crate::voyage::solar_position;
use bevy::math::DVec3;
const C: f64 = 299_792_458.;
const EPOCH: f64 = 3_818_491_200.; // 2091-01-01 12:00 UTC
pub(super) struct Plate {
    pub day: u32,
    pub answer: u8,
    pub baseline: [f64; 3],
    pub stamp: [i64; 3],
    pub offset: [i64; 3],
    pub predicted: [[i64; 3]; 2],
    pub directions: [(f64, f64); 2],
}
impl Plate {
    pub fn corrected(&self, i: usize) -> i64 {
        self.stamp[i] - self.offset[i]
    }
    pub fn new(round: u32, case: &Case) -> Self {
        // Re-examinations draw on a bounded catalogue of historical events.
        let k = u64::from(round);
        let day = ((k * 43 + k / 7) % 1095) as u32;
        let t = EPOCH + f64::from(day) * 86400.;
        let origin = solar_position(case.stations[0].body(), t);
        let mut base = [DVec3::ZERO; 3];
        for (i, task) in case.stations.iter().enumerate().skip(1) {
            base[i] = (solar_position(task.body(), t) - origin) / C;
        }
        let u = base[1].normalize();
        // The second projected axis is in the plane of the observed
        // triangle. A two-station plate uses an arbitrary perpendicular.
        let v = (base[2] - u * u.dot(base[2]))
            .try_normalize()
            .unwrap_or_else(|| u.any_orthonormal_vector());
        let theta = (35. + ((k * 47) % 29) as f64).to_radians();
        let (sn, co) = theta.sin_cos();
        let dirs = if case.stations.len() == 3 {
            [u * co + v * sn, u * co - v * sn]
        } else {
            [u * co + v * sn, -u * co + v * sn]
        };
        let directions = dirs.map(|n| {
            (
                (-n.z).atan2(n.x).to_degrees().rem_euclid(360.),
                n.y.asin().to_degrees(),
            )
        });
        let predicted = dirs.map(|n| base.map(|b| (-1000. * b.dot(n)).round() as i64));
        let answer = ((k * 29 + k / 3 + day as u64 / 13 + 1) % 2) as u8;
        let mut offset = [0; 3];
        let mut stamp = [0; 3];
        let origin_ms = ((k * 1279 + 17236) % 60000) as i64;
        for i in 0..case.stations.len() {
            offset[i] = ((k * 389 + 1919 * i as u64 + 319) % 2701) as i64 - 1350;
            stamp[i] = origin_ms + predicted[usize::from(answer)][i] + offset[i];
        }
        Self {
            day,
            answer,
            baseline: base.map(|b| b.length()),
            stamp,
            offset,
            predicted,
            directions,
        }
    }
}
pub(super) fn seconds(ms: i64) -> String {
    format!("{:+.3} s", ms as f64 / 1000.)
}
