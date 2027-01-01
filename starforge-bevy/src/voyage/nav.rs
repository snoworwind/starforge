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

// Tabulated mean radii below are in km, gravity in m/s² and sidereal
// rotation in signed Earth days. Source and model limits in nav/SOURCES.md.
macro_rules! body {
    ($name:literal, $code:literal, $km:literal, $gravity:literal, $day:expr,
     $site:literal, $lat:expr, $lon:expr, $note:literal) => {
        Body {
            name: $name,
            code: $code,
            radius: $km * 1000.,
            gravity: $gravity,
            day: $day,
            site: $site,
            lat: $lat,
            lon: $lon,
            note: $note,
        }
    };
}

// Indices are stored in saves and on the wire. Append new entries only.
#[rustfmt::skip]
pub(super) const BODIES: [Body; 42] = [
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
    body!("谷神星", "CERES", 469.7, 0.284, 0.37809, "奥卡托陨石坑", 19.82, -120.68,
          "坑底的明亮盐斑可能来自地下卤水，水分逸散后留下碳酸盐。"),
    body!("冥王星", "PLUTO", 1188.3, 0.617, 6.387223, "斯普特尼克平原", 24., 176.,
          "汤博区西侧的氮冰缓慢对流，巨大的多边形冰胞与水冰山地相接。"),
    body!("冥卫一", "CHARON", 606., 0.289, 6.387223, "宁静峡谷", 13., 18.,
          "裂谷带横贯冥卫一。冥王星与这颗卫星彼此潮汐锁定。"),
    body!("火卫一", "PHOBOS", 11.08, 0.00577, 0.318910104, "斯蒂克尼坑", 1., -49.,
          "撞击坑直径接近星体短轴的一半。火卫一公转一周只需约七个半小时。"),
    body!("火卫二", "DEIMOS", 6.2, 0.00250, 1.26244079, "伏尔泰坑", 22., -4.,
          "松散的表土覆盖着古老撞击坑的边缘。重力极弱，起飞时请小心控制推力。"),
    body!("木卫一", "IO", 1821.49, 1.796, 1.7691378, "佩莱火山", -18.7, 104.7,
          "潮汐形变持续为火山供热，喷流在熔岩湖周边留下含硫沉积物。"),
    body!("木卫二", "EUROPA", 1560.8, 1.315, 3.55118108, "科纳马拉混沌区", 9.7, 86.1,
          "破碎的冰壳块体发生位移与旋转。冰面下可能存在全球性的咸水海洋。"),
    body!("木卫三", "GANYMEDE", 2631.2, 1.428, 7.15455312, "乌鲁克沟槽", 0., -160.,
          "明亮的沟槽带穿过古老暗区。木卫三拥有自身的内禀磁场。"),
    body!("木卫四", "CALLISTO", 2410.3, 1.236, 16.689018, "瓦尔哈拉盆地", 15., -56.,
          "古老的多环撞击构造。围绕亮色核心的弧形断层绵延上千公里。"),
    body!("土卫一", "MIMAS", 198.2, 0.0637, 0.94242181, "赫歇尔坑", -1.4, -111.8,
          "巨大的撞击盆地内耸立着中央峰，陡峭坑壁切入水冰外壳。"),
    body!("土卫二", "ENCELADUS", 252.1, 0.1135, 1.37021808, "南极虎纹", -85., -45.,
          "平行的裂隙向太空喷射水汽与冰粒，为土星的 E 环补充物质。"),
    body!("土卫三", "TETHYS", 531.1, 0.146, 1.88780256, "奥德修斯坑", 32.8, -128.9,
          "冰壳的缓慢松弛使这座巨大的撞击盆地逐渐变浅。"),
    body!("土卫四", "DIONE", 561.4, 0.232, 2.73691555, "冰崖断裂带", -15., 100.,
          "背向公转方向的半球布满丝状亮纹，断裂处露出明亮冰崖。"),
    body!("土卫五", "RHEA", 763.5, 0.264, 4.51750262, "提拉瓦盆地", 34.2, -151.7,
          "古老盆地上叠加着众多小撞击坑，表面主要由水冰构成。"),
    body!("土卫六", "TITAN", 2574.76, 1.354, 15.94544758, "丽姬亚海岸", 78., -112.,
          "浓厚的富氮大气笼罩北极湖区。极低的温度使甲烷和乙烷能以液态存在。"),
    body!("土卫八", "IAPETUS", 734.3, 0.224, 79.33085, "赤道山脊", 0., -20.,
          "狭长的山脊沿赤道延伸。前导半球上的深色物质与亮冰形成强烈反差。"),
    body!("天卫五", "MIRANDA", 235.8, 0.0773, -1.41347923, "维罗纳断崖", -18.3, -12.,
          "断层陡崖与破碎冰原相接，复杂的构造带记录了过去的地质活动。"),
    body!("天卫一", "ARIEL", 578.9, 0.249, -2.52037887, "卡奇纳峡谷群", -33., -20.,
          "长条峡谷切入冰面，平坦谷底可能记录了冰壳内部物质的回填。"),
    body!("天卫二", "UMBRIEL", 584.7, 0.249, -4.14417625, "温达坑", -7.9, 86.4,
          "暗色冰原中，一圈明亮物质勾勒出撞击坑的轮廓。"),
    body!("天卫三", "TITANIA", 788.9, 0.365, -8.70586546, "墨西拿峡谷", -33., -33.,
          "冰壳扩张留下长达上千公里的断裂带，穿过布满撞击坑的高地。"),
    body!("天卫四", "OBERON", 761.4, 0.354, -13.463232, "哈姆雷特坑", -46., -44.,
          "射纹环绕撞击坑，坑底可见暗色沉积。"),
    body!("海卫一", "TRITON", 1352.6, 0.781, -5.87685408, "南极霜原", -50., 30.,
          "逆行的海卫一拥有极稀薄的氮气大气。暗色喷流在明亮冰面上留下长痕。"),
    body!("海卫二", "NEREID", 170., 0.071, 0.483, "模拟撞击盆地", 12., 63.,
          "轨道极为狭长。表面缺少近距离测绘，撞击地貌和重力为估算。"),
    body!("比邻星 b", "PROXIMA-B", 6498., 9.95, 11.18465, "晨昏岩原", 9., 80.,
          "径向速度测量给出了质量下限。假设岩质、同步自转，晨昏带地貌为推演。"),
    body!("TRAPPIST-1 b", "TRAPPIST-1B", 7110., 10.82, 1.510826, "炽热熔岩原", 0., 12.,
          "推演地貌。最内侧行星辐照强烈，热辐射观测不支持厚重大气。"),
    body!("TRAPPIST-1 c", "TRAPPIST-1C", 6989., 10.66, 2.421937, "玄武岩台地", -12., 29.,
          "推演地貌。日面高温，假设火山活动塑造了暗色岩原。"),
    body!("TRAPPIST-1 d", "TRAPPIST-1D", 5020., 6.13, 4.049219, "赭色盆地", 17., 42.,
          "推演地貌。密度较低的岩质行星，假设含铁岩层构成了盆地。"),
    body!("TRAPPIST-1 e", "TRAPPIST-1E", 5861., 8.02, 6.101013, "温带高地", 7., 34.,
          "推演地貌。辐照强度允许探讨温和气候，尚未证实存在地表液态水。"),
    body!("TRAPPIST-1 f", "TRAPPIST-1F", 6658., 9.33, 9.20754, "大陆冰川", -18., 10.,
          "推演地貌。假设低温使水冰沿山谷向下流动。"),
    body!("TRAPPIST-1 g", "TRAPPIST-1G", 7193., 10.17, 12.352446, "碎冰山脊", 30., -30.,
          "推演地貌。假设外壳冻结，冰脊沿构造裂隙展开。"),
    body!("TRAPPIST-1 h", "TRAPPIST-1H", 4810., 5.61, 18.772866, "晨昏霜地", -22., 86.,
          "推演地貌。假设稀薄大气在背光面形成氮霜，尚无直接测绘资料。"),
    body!("土卫七", "HYPERION", 135., 0.0203, 13., "蜂窝状坑群", -30., -11.,
          "低密度冰体布满深坑，坑底积聚暗色物质。混沌翻滚用变轴旋转近似。"),
    body!("海卫八", "PROTEUS", 208., 0.0597, 1.12231548, "法罗斯坑", -44., 46.,
          "深色的海卫八靠近海王星运行，巨大的法罗斯坑直径超过两百公里。"),
];

pub(super) const fn landable(body: usize) -> bool {
    body < BODIES.len() && !matches!(body, 5..=8)
}

pub(super) const fn system(body: usize) -> usize {
    match body {
        32 => 1,
        33..=39 => 2,
        _ => 0,
    }
}

pub(super) fn system_name(body: usize) -> &'static str {
    ["太阳系", "比邻星系", "TRAPPIST-1"][system(body)]
}

pub(super) const fn parent(body: usize) -> Option<usize> {
    Some(match body {
        3 => 2,
        11 => 10,
        12 | 13 => 4,
        14..=17 => 5,
        18..=24 | 40 => 6,
        25..=29 => 7,
        30 | 31 | 41 => 8,
        _ => return None,
    })
}

/// Sidereal period about the immediate parent, in Earth days.
pub(super) fn period_days(body: usize) -> f64 {
    match body {
        0 => 87.969,
        1 => 224.701,
        2 => 365.256,
        3 => 27.32166,
        4 => 686.98,
        5 => 4332.59,
        6 => 10759.22,
        7 => 30688.5,
        8 => 60182.,
        9 => 1679.85312,
        10 => 90560.,
        31 => 360.133039,
        40 => 21.276658,
        // Tidal lock (assumed for the exoplanets).
        _ => BODIES[body].day.abs(),
    }
}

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
            && self.altitude > -self.radius()
            && self.up.is_normalized()
            && self.east.is_normalized()
            && self.up.dot(self.east).abs() < 1e-8
            && (-15000.0..=1.0e20).contains(&self.altitude)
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
pub(super) use ephemeris::{
    AU, body_to_inertial, eclipse, irradiance, solar_position, star_radius, stellar_origin, sun,
};

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn catalogue_anchors_and_landing_rules_are_valid_even_for_tiny_moons() {
        for (id, body) in BODIES.iter().enumerate() {
            let anchor = Position::anchor(id);
            assert!(anchor.valid());
            assert!(anchor.altitude > 1000.);
            assert!(body.radius > 0. && body.gravity > 0.);
            assert!(!BODIES[..id].iter().any(|b| b.code == body.code));
            assert_eq!(landable(id), !matches!(id, 5..=8));
            if let Some(primary) = parent(id) {
                assert!(primary < id);
                assert_eq!(system(primary), system(id));
            }
        }
        let mut tiny = Position::anchor(13);
        tiny.altitude = -tiny.radius();
        assert!(!tiny.valid());
        tiny.body = usize::MAX;
        assert!(!tiny.valid() && !landable(tiny.body));
    }

    #[test]
    fn meridians_and_poles_are_continuous() {
        for body in 0..BODIES.len() {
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
