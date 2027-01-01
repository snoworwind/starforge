//! The panel and the physical flight display share the same attitude and
//! marker vectors. Coordinates here are in the ship frame, nose = -Z.
use super::*;
use bevy::math::DVec3;

#[derive(Default, Clone, Copy, PartialEq)]
pub(in crate::voyage) enum Reference {
    #[default]
    Orbit,
    Surface,
    Target,
}

impl Reference {
    pub(in crate::voyage) fn label(self) -> &'static str {
        match self {
            Self::Surface => "SURFACE",
            Self::Orbit => "ORBIT",
            Self::Target => "TARGET",
        }
    }
}

#[derive(Clone, Default, PartialEq)]
pub(in crate::voyage) struct Ball {
    pub up: Vec3,
    pub north: Vec3,
    pub directions: [Vec3; 9],
    pub speed: f64,
}

pub(in crate::voyage) fn destination(log: &Journal, f: &Flight) -> usize {
    use dynamics::Stage::*;
    if matches!(log.sim.stage, Transfer | Brake | Approach | Descent)
        || (log.sim.stage == Launch && log.sim.target != log.sim.state.body)
    {
        log.sim.target
    } else {
        f.target
    }
}

pub(in crate::voyage) fn vectors(log: &Journal, f: &Flight) -> Ball {
    let sim = &log.sim;
    let s = sim.state;
    let inv = sim.vehicle.attitude.inverse();
    let axis = |v: DVec3| (inv * v.normalize_or_zero()).as_vec3();
    let id = destination(log, f);
    let (target, relative) = if let Some(dock) = sim
        .dock
        .filter(|d| nav::system(d.body) == nav::system(s.body))
        && matches!(
            sim.stage,
            dynamics::Stage::Rendezvous | dynamics::Stage::Docked
        ) {
        let d = dock.relative(s.body, log.utc);
        (d.r - s.r, s.v - d.v)
    } else if id == s.body {
        let mut site = sites::orbit(id, if id == f.target { f.site() } else { 0 });
        if let Some(up) = sim.site {
            site.up = up;
            site.east = nav::east(up);
            site.altitude = terrain::height(id, up);
        }
        let point = orbital::surface(site, log.utc);
        (point.r - s.r, s.v - point.v)
    } else {
        let (r, v) = orbital::center(s.body, log.utc);
        let (dest, vel) = orbital::center(id, log.utc);
        let vector = if nav::system(id) == nav::system(s.body) {
            dest - r
        } else {
            jump::separation(s.body, id, log.utc)
        };
        (vector - s.r, s.v + v - vel)
    };
    let vel = match f.afcs_ui.reference {
        Reference::Orbit => s.v,
        Reference::Surface => s.surface_velocity(log.utc),
        Reference::Target => relative,
    };
    let up = axis(s.r);
    let pole = nav::body_to_inertial(s.body, log.utc) * DVec3::Y;
    let north = axis(s.r.cross(pole.cross(s.r)));
    let p = axis(vel);
    let n = axis(s.r.cross(s.v));
    let t = axis(target);
    let burn = sim
        .nodes
        .first()
        .map_or(Vec3::ZERO, |node| axis(node.inertial(s)));
    Ball {
        up,
        north,
        directions: [p, -p, n, -n, up, -up, t, -t, burn],
        speed: vel.length(),
    }
}

fn tint(y: f32, z: f32) -> Ink {
    let (r, g, b) = if y > 0. {
        (31., 105., 154.)
    } else {
        (124., 69., 41.)
    };
    let v = 0.42 + 0.54 * (-z) + 0.15 * y.abs();
    Ink::from_rgb((r * v) as u8, (g * v) as u8, (b * v) as u8)
}

pub(super) fn draw(d: &Deck, x: f32, y: f32, size: f32, b: &Ball) {
    let c = d.pos(x, y);
    let r = size * d.s;
    let p = &d.p;
    p.circle_filled(c, r + 4. * d.s, DARK);
    let project = |v: Vec3| c + vec2(v.x, -v.y) * r;
    // Round latitude bands with a sharp equator on the visible hemisphere.
    let mut mesh = egui::Mesh::default();
    for ring in 0..=16 {
        let (rho, z) = (ring as f32 * TAU / 64.).sin_cos();
        for i in 0..64 {
            let xy = egui::Vec2::angled(i as f32 * TAU / 64.) * rho;
            let v = Vec3::new(xy.x, xy.y, -z);
            mesh.colored_vertex(project(v), tint(v.dot(b.up), -z));
            if ring > 0 {
                let a = (ring - 1) * 64 + i;
                let next = (ring - 1) * 64 + (i + 1) % 64;
                mesh.add_triangle(a, next, a + 64);
                mesh.add_triangle(a + 64, next, next + 64);
            }
        }
    }
    p.add(mesh);
    let east = b.north.cross(b.up).normalize_or_zero();
    let line = |a: Vec3, q: Vec3, ink: Ink, width: f32| {
        if a.z <= 0. && q.z <= 0. {
            p.line_segment([project(a), project(q)], Stroke::new(width * d.s, ink));
        }
    };
    for i in 0..96 {
        let at = |k: i32| {
            let (s, t) = (k as f32 * TAU / 96.).sin_cos();
            b.north * t + east * s
        };
        for k in -2..=2 {
            let (s, t) = (k as f32 * TAU / 12.).sin_cos();
            line(
                at(i) * t + b.up * s,
                at(i + 1) * t + b.up * s,
                if k == 0 {
                    TEXT
                } else {
                    Ink::from_white_alpha(64)
                },
                if k == 0 { 1.8 } else { 0.7 },
            );
        }
        if i % 12 == 0 {
            for j in -16..16 {
                let at_lat = |l: i32| {
                    let (s, t) = (l as f32 * TAU / 64.).sin_cos();
                    at(i) * t + b.up * s
                };
                line(at_lat(j), at_lat(j + 1), Ink::from_white_alpha(53), 1.);
            }
        }
    }
    for (q, name) in [(b.north, "N"), (east, "E"), (-b.north, "S"), (-east, "W")] {
        if q.z < -0.2 {
            p.text(
                project(q + b.up * 0.12),
                CENTER,
                name,
                FontId::monospace(12. * d.s),
                TEXT,
            );
        }
    }
    p.circle_stroke(c, r, Stroke::new(1.7 * d.s, SOFT));
    for (i, v) in b.directions.iter().enumerate() {
        if v.z > 0. || v.length_squared() < 0.5 {
            continue;
        }
        let ink = [
            Ink::from_rgb(157, 255, 128),
            Ink::from_rgb(233, 159, 255),
            SKY,
            AMBER,
            TEXT,
        ][i / 2];
        let at = project(*v);
        let a = 6. * d.s;
        p.circle_filled(at, a, pane(203));
        let stroke = Stroke::new(1.7 * d.s, ink);
        match i / 2 {
            0 => {
                p.circle_stroke(at, a, stroke);
            }
            k => {
                let n = if k == 1 {
                    3
                } else if k == 4 {
                    6
                } else {
                    4
                };
                let offset = if k == 2 { 0.125 } else { 0. };
                p.add(egui::Shape::closed_line(
                    (0..n)
                        .map(|j| {
                            at + egui::Vec2::angled(TAU * (offset + j as f32 / n as f32 - 0.25)) * a
                        })
                        .collect(),
                    stroke,
                ));
            }
        }
        if i % 2 == 0 {
            p.circle_filled(at, 1.7 * d.s, ink);
        } else {
            for k in [-1., 1.] {
                let v = vec2(1., k) * a * 0.55;
                p.line_segment([at - v, at + v], stroke);
            }
        }
    }
    for k in [-1., 1.] {
        p.add(egui::Shape::line(
            vec![
                c + vec2(k * 20., 0.) * d.s,
                c + vec2(k * 8., 0.) * d.s,
                c + vec2(k * 5., 4.) * d.s,
            ],
            Stroke::new(2.5 * d.s, AMBER),
        ));
    }
    p.circle_stroke(c, 3. * d.s, Stroke::new(1.8 * d.s, AMBER));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speed_references_preserve_the_horizon_and_opposing_markers() {
        let mut p = Passport::preview("earth", false);
        let mut f = Flight {
            target: 3,
            ..default()
        };
        dynamics::initialize(&mut p.log, &mut f);
        let log = &mut p.log;
        log.sim.nodes.push(orbital::Node {
            time: log.utc + 30.,
            dv: DVec3::new(100., -4., 8.),
        });
        let orbit = vectors(log, &f);
        assert!((orbit.speed - log.sim.state.v.length()).abs() < 1e-6);
        for pair in orbit.directions[..8].as_chunks::<2>().0 {
            assert!(pair[0].is_normalized());
            assert_eq!(pair[0], -pair[1]);
        }
        assert!(orbit.directions[8].is_normalized());
        f.afcs_ui.reference = Reference::Surface;
        let surface = vectors(log, &f);
        assert!(surface.speed < 1e-6);
        f.afcs_ui.reference = Reference::Target;
        let target = vectors(log, &f);
        let expected = log.sim.state.relative(3, log.utc).v.length();
        assert!((target.speed - expected).abs() < 1e-6);
        assert_eq!(surface.up, target.up);
        assert_eq!(orbit.north, target.north);
        assert!(orbit.up.dot(orbit.north).abs() < 1e-5);
    }
}
