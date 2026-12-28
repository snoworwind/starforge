//! Keep the parked ship supported when the walker moves the fine grid away.
//! Refine just the triangles near its feet, preserving the contact table and
//! shared indices. The existing regular rings still cover the entire patch.
use super::*;
use std::collections::HashMap;

struct Pad<'a> {
    ground: &'a mut Batch,
    levels: &'a mut Vec<f64>,
    grain: &'a mut Vec<Vec2>,
    centre: Vec3,
    up: Vec3,
    level: f64,
    midpoints: HashMap<[u32; 2], u32>,
}

impl Pad<'_> {
    fn pin(&mut self, i: usize, weight: f32) {
        let p = Vec3::from_array(self.ground.positions[i]);
        let d = (p - self.centre).xz().length_squared();
        if d < 84. * 84. {
            // Avoid reshaping the surrounding slopes. Keep the support
            // plane itself exact and taper inserted vertices into the
            // parent triangle just outside the original apron.
            let t = ((d.sqrt() - 43.) / 41.).clamp(0., 1.);
            let strength = if t == 0. {
                1.
            } else {
                weight * (1. - t * t * (3. - 2. * t))
            };
            self.ground.positions[i][1] += strength * (self.centre - p).dot(self.up) / self.up.y;
            self.levels[i] = self.levels[i].lerp(self.level, f64::from(strength));
        }
    }

    fn midpoint(&mut self, a: u32, b: u32) -> u32 {
        let key = [a.min(b), a.max(b)];
        if let Some(&id) = self.midpoints.get(&key) {
            return id;
        }
        let (a, b) = (a as usize, b as usize);
        let g = &mut self.ground;
        let index = g.positions.len();
        let position = |i| Vec3::from_array(g.positions[i]);
        let color = |i| Vec4::from_array(g.colors[i]);
        let uv = |i| Vec2::from_array(g.uv[i]);
        g.vertex(
            (position(a) + position(b)) * 0.5,
            ((color(a) + color(b)) * 0.5).to_array(),
            (uv(a) + uv(b)) * 0.5,
        );
        self.levels.push((self.levels[a] + self.levels[b]) * 0.5);
        if !self.grain.is_empty() {
            self.grain.push((self.grain[a] + self.grain[b]) * 0.5);
        }
        self.pin(index, 1.);
        self.midpoints.insert(key, index as u32);
        index as u32
    }

    fn split(&mut self, tri: [u32; 3]) {
        let q =
            tri.map(|i| (Vec3::from_array(self.ground.positions[i as usize]) - self.centre).xz());
        let mut edge = None;
        let mut longest = 10.;
        for i in 0..3 {
            let a = q[i];
            let b = q[(i + 1) % 3];
            let len = a.distance(b);
            // Each shared edge makes the same decision from either side.
            // Test its bounding disc against a 31 m circle around the gear.
            if len > longest && (a + b).length_squared() < (62. + len).powi(2) {
                longest = len;
                edge = Some(i);
            }
        }
        if let Some(i) = edge {
            let [a, b, c] = std::array::from_fn(|j| tri[(i + j) % 3]);
            let m = self.midpoint(a, b);
            self.split([a, m, c]);
            self.split([m, b, c]);
        } else {
            self.ground.idx.extend(tri);
        }
    }
}

pub(in crate::voyage::terrain) fn support(
    ground: &mut Batch,
    levels: &mut Vec<f64>,
    grain: &mut Vec<Vec2>,
    p: Position,
    site: Landing,
) {
    let distance = site.distance(p.up);
    if !(96.0..=6000.).contains(&distance) {
        return;
    }
    let frame = p.frame().transpose();
    let centre = (frame * (site.center * (p.radius() + site.level) - p.up * p.radius())).as_vec3();
    let mut layers = std::mem::take(&mut ground.layers);
    let original = std::mem::take(&mut ground.idx);
    ground.idx = Vec::with_capacity(original.len() + 2400);
    let mut pad = Pad {
        ground,
        levels,
        grain,
        centre,
        up: (frame * site.center).as_vec3(),
        level: site.level,
        midpoints: HashMap::new(),
    };
    for i in 0..pad.levels.len() {
        pad.pin(i, 0.);
    }
    for layer in &mut layers {
        let q = (centre.xz() - layer.origin) / layer.pitch;
        let cells = 3. + 31. / layer.pitch;
        let mut start = layer.indices[0] as usize;
        layer.indices[0] = pad.ground.idx.len() as u32;
        for (cell, limit) in layer.indices[1..].iter_mut().enumerate() {
            let end = *limit as usize;
            if end > start {
                let at = Vec2::new((cell % SIDE as usize) as f32, (cell / SIDE as usize) as f32);
                if layer.pitch >= 4. && (at - q).abs().max_element() < cells {
                    for &tri in original[start..end].as_chunks::<3>().0 {
                        pad.split(tri);
                    }
                } else {
                    pad.ground.idx.extend_from_slice(&original[start..end]);
                }
            }
            *limit = pad.ground.idx.len() as u32;
            start = end;
        }
    }
    ground.layers = layers;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_distant_apron_keeps_a_closed_mesh_under_every_landing_foot() {
        let mut ship = Position::anchor(4);
        ship.up = nav::normal(19.13, -33.22);
        ship.east = nav::east(ship.up);
        let site = Landing::at(ship);
        ship.altitude = site.level;
        for delta in [DVec3::X * 780., DVec3::new(-840., 0., 1400.)] {
            let mut eye = ship;
            eye.advance(delta);
            let chart = Chart::at(eye, None);
            let mut ground = Batch::default();
            let mut levels = Vec::new();
            let frame = eye.frame().transpose();
            let origin = eye.up * eye.radius();
            let blends = build_step(&mut ground, chart, eye.radius(), 0.5, |g, n, q, _| {
                let h = site.adjust(n, height(4, n));
                levels.push(h);
                g.vertex(
                    (frame * (n * (eye.radius() + h) - origin)).as_vec3(),
                    [1.; 4],
                    q,
                );
            });
            blend_edges(&mut ground, &mut levels, eye.radius(), &blends);
            let before = ground.positions.len();
            let mut grain = vec![Vec2::ZERO; before];
            support(&mut ground, &mut levels, &mut grain, eye, site);
            assert_eq!(ground.positions.len(), levels.len());
            assert_eq!(ground.positions.len(), grain.len());
            assert!(ground.positions.len() < before + 600);
            for side in [-1., 1.] {
                for (x, z) in [(4.849, -21.975), (7.138, -2.388), (10.842, 20.988)] {
                    let foot = ship.world() + ship.frame() * DVec3::new(x * side, 0., z);
                    let q = (frame * (foot - origin)).as_vec3();
                    assert!((contact(&ground, q.xz()).unwrap() - q.y).abs() < 0.005);
                }
            }
            // A new internal boundary would leave unmatched half-edges.
            let mut edges = HashMap::new();
            for &[a, b, c] in ground.idx.as_chunks::<3>().0 {
                for (x, y) in [(a, b), (b, c), (c, a)] {
                    assert_ne!(x, y);
                    *edges.entry([x.min(y), x.max(y)]).or_insert(0u8) += 1;
                }
            }
            assert!(edges.values().all(|&n| n <= 2));
            assert_eq!(
                edges.values().filter(|&&n| n == 1).count(),
                4 * SIDE as usize
            );
        }
    }
}
