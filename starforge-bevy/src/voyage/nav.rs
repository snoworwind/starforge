//! Body-fixed spherical geodesy. All distances are metres until the final
//! camera-relative conversion. The tangent frame is transported, never snapped
//! to a new longitude at the geographic poles.
use bevy::math::{DMat3, DQuat, DVec3};
use serde::{Deserialize, Serialize};

pub(super) struct Body {
    pub name: &'static str,
    pub code: &'static str,
    pub radius: f64,
    pub gravity: f64,
    pub day: f64,
    pub site: &'static str,
    pub lat: f64,
    pub lon: f64,
    pub note: &'static str,
}

pub(super) const BODIES: [Body; 9] = [
    Body {
        name: "水星",
        code: "MERCURY",
        radius: 2_439_700.,
        gravity: 3.70,
        day: 58.646,
        site: "卡洛里盆地",
        lat: 30.5,
        lon: 162.7,
        note: "撞击形成的巨型盆地。低角度日光下，盆缘的阴影跨越熔岩平原。",
    },
    Body {
        name: "金星",
        code: "VENUS",
        radius: 6_051_800.,
        gravity: 8.87,
        day: -243.025,
        site: "麦克斯韦山脉",
        lat: 65.2,
        // 2.2 m west of the old fix, clear of the outboard jack boulder.
        lon: 3.19995,
        note: "硫酸云遮住了岩石表面。雷达测高揭示了伊什塔尔高地的褶皱山带。",
    },
    Body {
        name: "地球",
        code: "EARTH",
        radius: 6_371_000.,
        gravity: 9.81,
        day: 0.99727,
        site: "喜马拉雅山脉",
        lat: 28.02,
        lon: 86.93,
        note: "印度板块向欧亚板块俯冲。高原向南骤降，积雪与河谷沿弧形山脊展开。",
    },
    Body {
        name: "月球",
        code: "LUNA",
        radius: 1_737_400.,
        gravity: 1.62,
        day: 27.322,
        site: "哥白尼环形山",
        lat: 9.62,
        lon: -20.08,
        note: "明亮的溅射物从中央峰向外辐射。陨石坑内壁在撞击后塌落成梯田状。",
    },
    Body {
        name: "火星",
        code: "MARS",
        radius: 3_389_500.,
        gravity: 3.71,
        day: 1.02596,
        site: "奥林帕斯山",
        lat: 18.65,
        lon: -133.8,
        note: "绵延数百公里的盾状火山。顶端相互重叠的破火山口记录了多次岩浆房坍塌。",
    },
    Body {
        name: "木星",
        code: "JUPITER",
        radius: 69_911_000.,
        gravity: 24.79,
        day: 0.41354,
        site: "南赤道带",
        lat: -22.,
        lon: -50.,
        note: "逆向喷流将云层切分为明暗条带。南半球的大红斑是一场持续数百年的反气旋。",
    },
    Body {
        name: "土星",
        code: "SATURN",
        radius: 58_232_000.,
        gravity: 10.44,
        day: 0.444,
        site: "卡西尼环缝",
        lat: 27.,
        lon: -22.,
        note: "水冰颗粒组成的环带之间存在低密度间隙。土卫一的轨道共振塑造了环缝内缘。",
    },
    Body {
        name: "天王星",
        code: "URANUS",
        radius: 25_362_000.,
        gravity: 8.69,
        day: -0.718,
        site: "极区雾霭",
        lat: 47.,
        lon: 15.,
        note: "自转轴近乎躺在公转平面上。一极迎接长达约二十一年的夏季。",
    },
    Body {
        name: "海王星",
        code: "NEPTUNE",
        radius: 24_622_000.,
        gravity: 11.15,
        day: 0.671,
        site: "南纬风暴带",
        lat: -26.,
        lon: 61.,
        note: "甲烷吸收了部分红光。遥远的冰巨星上，极强的高空风驱动白色卷云。",
    },
];

pub(super) fn normal(lat: f64, lon: f64) -> DVec3 {
    let (s, c) = lat.to_radians().sin_cos();
    let (w, v) = lon.to_radians().sin_cos();
    DVec3::new(c * v, s, -c * w)
}
pub(super) fn lat_lon(n: DVec3) -> (f64, f64) {
    (
        n.y.atan2(n.x.hypot(n.z)).to_degrees(),
        (-n.z).atan2(n.x).to_degrees(),
    )
}
pub(super) fn east(n: DVec3) -> DVec3 {
    DVec3::Y.cross(n).try_normalize().unwrap_or(DVec3::NEG_Z)
}
pub(super) fn basis(up: DVec3, right: DVec3) -> DMat3 {
    DMat3::from_cols(right, up, right.cross(up))
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub(super) enum Mode {
    Flight,
    Landed,
    Walk,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Position {
    pub body: usize,
    pub up: DVec3,
    pub east: DVec3,
    pub altitude: f64,
    pub yaw: f32,
    pub pitch: f32,
}
impl Position {
    pub fn anchor(body: usize) -> Self {
        let b = &BODIES[body];
        let up = normal(b.lat, b.lon);
        Self {
            body,
            up,
            east: east(up),
            altitude: b.radius * if body == 6 { 1.88 } else { 0.72 },
            yaw: 0.,
            pitch: if body == 6 { -1.28 } else { -0.96 },
        }
    }
    pub fn valid(self) -> bool {
        self.body < BODIES.len()
            && self.up.is_normalized()
            && self.east.is_normalized()
            && self.up.dot(self.east).abs() < 1e-8
            && (-15000.0..=1.0e10).contains(&self.altitude)
            && self.yaw.is_finite()
            && self.pitch.abs() <= 1.571
    }
    pub fn radius(self) -> f64 {
        BODIES[self.body].radius
    }
    pub fn frame(self) -> DMat3 {
        basis(self.up, self.east)
    }
    pub fn world(self) -> DVec3 {
        self.up * (self.radius() + self.altitude)
    }
    pub fn offset(self, other: DVec3) -> DVec3 {
        self.frame().transpose() * (other - self.world())
    }
    pub fn advance(&mut self, delta: DVec3) {
        let displacement = self.frame() * DVec3::new(delta.x, 0., delta.z);
        let angle = displacement.length() / (self.radius() + self.altitude);
        if angle > 1e-14 {
            let rot = DQuat::from_axis_angle(self.up.cross(displacement).normalize(), angle);
            self.up = (rot * self.up).normalize();
            let transported = rot * self.east;
            self.east = (transported - self.up * self.up.dot(transported)).normalize();
        }
        self.altitude += delta.y;
    }
    pub fn heading(self) -> f64 {
        let direction =
            self.frame() * DVec3::new(-(self.yaw as f64).sin(), 0., -(self.yaw as f64).cos());
        let e = east(self.up);
        direction
            .dot(e)
            .atan2(direction.dot(self.up.cross(e)))
            .to_degrees()
            .rem_euclid(360.)
    }
}

mod ephemeris;
pub(super) use ephemeris::{AU, body_to_inertial, eclipse, solar_position, sun};

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn meridians_and_poles_are_continuous() {
        for body in 0..5 {
            let mut p = Position::anchor(body);
            p.up = DVec3::X;
            p.east = DVec3::NEG_Z;
            let step = std::f64::consts::TAU * p.world().length() / 400.;
            for _ in 0..400 {
                p.advance(DVec3::NEG_Z * step);
                assert!(p.valid());
                assert!(p.east.distance(DVec3::NEG_Z) < 1e-9);
            }
            assert!(p.up.distance(DVec3::X) < 1e-10);
            p.advance(DVec3::X * step * 201.);
            assert!((lat_lon(p.up).1 + 179.1).abs() < 1e-7);
        }
    }
}
