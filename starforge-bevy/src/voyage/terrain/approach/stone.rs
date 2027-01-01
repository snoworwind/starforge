//! Replay anchored rock strata beneath the swept hull. A tile maximum
//! rejects empty air. Near contact retain actual cap and side triangles,
//! including a narrow spur entirely between lattice posts.
use super::*;

#[derive(Default)]
pub(super) struct Stones {
    highest: f32,
    faces: Vec<Face>,
    cells: Vec<Cell>,
    half: i32,
    rows: usize,
}

struct Face {
    tri: [Vec3; 3],
    low: Vec2,
    high: Vec3,
}

#[derive(Clone)]
struct Cell {
    highest: f32,
    indices: Vec<u32>,
}

impl Default for Cell {
    fn default() -> Self {
        Self {
            highest: f32::NEG_INFINITY,
            indices: Vec::new(),
        }
    }
}

impl Stones {
    fn cell(&self, x: f32, z: f32) -> (usize, usize) {
        let index =
            |q: f32, n: i32| ((q / SPACING).floor() as i32 + self.half).clamp(0, n - 1) as usize;
        (index(x, self.half * 2), index(z, self.rows as i32))
    }
    fn insert(&mut self, tri: [Vec3; 3]) {
        let [a, b, c] = tri;
        let low = a.min(b).min(c);
        let high = a.max(b).max(c);
        let side = self.half as usize * 2;
        let width = self.half as f32 * SPACING;
        if high.x < -width
            || high.z < -width
            || low.x > width
            || low.z > self.rows as f32 * SPACING - width
        {
            return;
        }
        self.highest = self.highest.max(high.y);
        let (x0, z0) = self.cell(low.x, low.z);
        let (x1, z1) = self.cell(high.x, high.z);
        for z in z0..=z1 {
            for x in x0..=x1 {
                let cell = &mut self.cells[z * side + x];
                cell.highest = cell.highest.max(high.y);
                cell.indices.push(self.faces.len() as u32);
            }
        }
        self.faces.push(Face {
            tri,
            low: low.xz(),
            high,
        });
    }

    pub(super) fn crosses(
        &self,
        col: Column,
        attitude: Quat,
        origin: Vec3,
        delta: Vec3,
        pad: f32,
    ) -> bool {
        if self.faces.is_empty() {
            return false;
        }
        let start = origin + attitude * col.center;
        let end = start + delta;
        // Avoid losing a grazing rim when the forward and inverse transforms
        // round to opposite sides of a bin boundary on a long approach.
        let pad = pad + 0.00005;
        let extent = col.half + Vec3::splat(pad);
        let span = col.span(attitude, pad);
        let low = start.min(end) - span;
        if low.y > self.highest {
            return false;
        }
        let high = start.max(end) + span;
        let (x0, z0) = self.cell(low.x, low.z);
        let (x1, z1) = self.cell(high.x, high.z);
        let inv = attitude.inverse();
        let up = Some(inv * Vec3::Y);
        let travel = inv * delta;
        // The diagonal of a fast low pass can cover many empty corners.
        // A separator across the track rejects these before the 3-D cast.
        let across = delta.xz().perp();
        let width = across.abs().dot(span.xz() + Vec2::splat(0.0001));
        let diagonal = delta.x.abs().min(delta.z.abs()) > 0.5;
        let side = self.half as usize * 2;
        for z in z0..=z1 {
            let row = (z as i32 - self.half) as f32 * SPACING;
            for x in x0..=x1 {
                let cell = &self.cells[z * side + x];
                if cell.highest < low.y {
                    continue;
                }
                let column = (x as i32 - self.half) as f32 * SPACING;
                for &i in &cell.indices {
                    let face = &self.faces[i as usize];
                    // Only the first cell shared by the two footprints owns
                    // the exact cast. A shelf can span dozens of cells.
                    if face.high.y < low.y
                        || face.high.x < low.x
                        || face.high.z < low.z
                        || face.low.x > high.x
                        || face.low.y > high.z
                        || (x > x0 && face.low.x < column)
                        || (z > z0 && face.low.y < row)
                    {
                        continue;
                    }
                    if diagonal {
                        let left = face.low - start.xz();
                        let right = face.high.xz() - start.xz();
                        let offset = across.dot(left + right).abs();
                        if offset > 2. * width + across.abs().dot(right - left) {
                            continue;
                        }
                    }
                    if sweep(face.tri.map(|p| inv * (p - start)), extent, travel, up).is_some() {
                        return true;
                    }
                }
            }
        }
        false
    }
}

impl Patch {
    pub(super) fn stones(mut self, p: Position, level: f64, yaw: f32, roam: f32) -> Self {
        if !crate::voyage::nav::landable(p.body) {
            return self;
        }
        let mut stones = Stones {
            highest: f32::NEG_INFINITY,
            half: self.half,
            rows: self.rows,
            cells: vec![Cell::default(); self.half as usize * 2 * self.rows],
            faces: Vec::new(),
        };
        let mesh = if self.rows > self.half as usize * 2 {
            let route = Vec2::new(yaw.sin(), yaw.cos()) * roam;
            rocks::corridor(p, 52. + roam, route)
        } else {
            rocks::obstacles(p, 52. + roam)
        };
        let rotation = Quat::from_rotation_y(-yaw);
        let convert = |i: u32| {
            let q = Vec3::from_array(mesh.positions[i as usize]);
            rotation * q.with_y((q.y as f64 - level) as f32)
        };
        for tri in mesh.idx.as_chunks::<3>().0 {
            stones.insert(tri.map(convert));
        }
        self.stones = stones;
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> Stones {
        let mut stones = Stones {
            half: HALF,
            rows: 2 * HALF as usize,
            cells: vec![Cell::default(); 4 * (HALF * HALF) as usize],
            ..default()
        };
        // Small enough to fit entirely within a one-metre cell.
        stones.insert([
            Vec3::new(3.27, 2.9, 4.31),
            Vec3::new(3.33, 3.1, 4.76),
            Vec3::new(3.75, 3., 4.39),
        ]);
        stones
    }

    #[test]
    fn subcell_spur_blocks_travel_and_grounded_interiors() {
        let stones = fixture();
        let col = Column {
            center: Vec3::ZERO,
            half: Vec3::splat(0.1),
        };
        let cast = |at, motion| stones.crosses(col, Quat::IDENTITY, at, motion, 0.);
        let a = Vec3::new(-11., 2.8, 4.5);
        let b = Vec3::new(22., 2.8, 4.5);
        assert!(!cast(a, Vec3::ZERO) && !cast(b, Vec3::ZERO));
        assert!(cast(a, b - a) && cast(b, a - b));
        assert!(cast(Vec3::new(3.41, 0., 4.41), Vec3::ZERO));
        assert!(!cast(a + Vec3::Y, b - a));
    }

    #[test]
    fn tiny_rock_under_one_tread_blocks_the_final_settling_stroke() {
        let mut patch = Patch::build(|_, _| 0.);
        let mut stones = fixture();
        let foot = FEET[0];
        let at = Vec3::new(foot.x, 0.16, foot.y);
        stones.insert([at, at + Vec3::X * 0.21, at + Vec3::Z * 0.11]);
        patch.stones = stones;
        let mut p = Position::anchor(3);
        p.pitch = 0.;
        p.altitude = SETTLE as f64;
        let path = Approach {
            origin: p,
            level: 0.,
            tilt: Quat::IDENTITY,
            patch,
            forest: default(),
            lift: 0.,
            jacks: FEET.map(|at| jacks::Jack::build(at, 0.)),
            variant: 0,
        };
        let a = path.pose(0.);
        let b = path.pose(1.);
        assert!(!path.patch.crosses(
            path.jacks[0].shoe,
            Quat::IDENTITY,
            SETTLE + 1.,
            SETTLE,
            0.035
        ));
        assert!(path.intersects(0., 1., a, b, 0));
        let impact = path.collision(Phase::Down).unwrap();
        assert_eq!(impact.part, Part::Leg(0));
        assert_eq!(impact.obstacle, Obstacle::Rock);
        assert!(impact.warning().contains("左前"));
    }

    #[test]
    fn spatial_bins_preserve_exact_sweeps_under_roll_pitch_and_bank() {
        let mut stones = fixture();
        for i in 0..128 {
            let k = i as f32;
            let a = Vec3::new(15. * (k * 1.81).cos(), 3. + k.cos(), 26. * (k * 0.71).sin());
            stones.insert([a, a + Vec3::new(3., -1., 1.), a + Vec3::new(-1., 0.7, 2.)]);
        }
        let mut hits = 0;
        for i in 0..256 {
            let t = i as f32;
            let origin = Vec3::new(21. * t.cos(), 4. + t.sin(), 30. * (0.37 * t).sin());
            let rot = Quat::from_euler(EulerRot::YXZ, t, 0.34 * t.sin(), 0.23 * t.cos());
            let delta = Vec3::new(17. * (t * 0.4).sin(), -0.3, 5.);
            let col = Column {
                center: Vec3::new(1., 0., 3.),
                half: Vec3::new(1., 2., 1.),
            };
            let inv = rot.inverse();
            let start = origin + rot * col.center;
            let expected = stones.faces.iter().any(|face| {
                sweep(
                    face.tri.map(|q| inv * (q - start)),
                    col.half + Vec3::splat(MARGIN),
                    inv * delta,
                    Some(inv * Vec3::Y),
                )
                .is_some()
            });
            assert_eq!(
                expected,
                stones.crosses(col, rot, origin, delta, MARGIN),
                "{i}"
            );
            hits += usize::from(expected);
        }
        assert!((1..256).contains(&hits));
    }

    #[test]
    fn cross_cell_rims_and_solid_interiors_match_independent_prisms() {
        let mut stones = Stones {
            half: HALF,
            rows: 2 * HALF as usize,
            cells: vec![Cell::default(); 4 * (HALF * HALF) as usize],
            ..default()
        };
        for i in 0..48 {
            let t = i as f32;
            let at = Vec3::new(
                31. * (t * 1.88).sin(),
                (t * 0.94).cos() * 2.,
                26. * (t * 2.03).sin(),
            );
            stones.insert([at, at + Vec3::new(5., -1., 1.), at + Vec3::new(1., 1., 6.)]);
        }
        stones.insert([
            Vec3::new(-48., 3., -32.),
            Vec3::new(44., 2., 16.),
            Vec3::new(44., 2.1, 16.02),
        ]);
        let mut hits = 0;
        for i in 0..1024 {
            let t = i as f32;
            let origin = Vec3::new(
                30. * (t * 1.21).cos(),
                2. * (t * 0.91).cos(),
                30. * (t * 1.77).sin(),
            );
            let rot = Quat::from_euler(EulerRot::YXZ, t, 0.31 * t.sin(), 0.29 * t.cos());
            let col = Column {
                center: Vec3::ZERO,
                half: Vec3::new(0.16, 0.33, 0.43),
            };
            let d = match i % 3 {
                0 => Vec3::ZERO,
                1 => Vec3::NEG_Y * 6.,
                _ => Vec3::new(19. * (t * 1.72).cos(), -1., 22. * t.sin()),
            };
            let exact = |pad| {
                stones.faces.iter().any(|f| {
                    canopy::oracle::overlap(
                        f.tri,
                        origin,
                        rot,
                        col.half + Vec3::splat(pad),
                        d,
                        true,
                    )
                })
            };
            let reference = exact(0.);
            let forward = stones.crosses(col, rot, origin, d, 0.);
            let back = stones.crosses(col, rot, origin + d, -d, 0.);
            if forward != reference || back != reference {
                assert!(
                    !reference && exact(0.0002),
                    "rock {i} expected={reference} forward={forward} back={back}"
                );
            }
            hits += usize::from(reference);
        }
        eprintln!("rock prisms 1024 casts: {hits} contacts");
        assert!((1..1024).contains(&hits));
    }

    #[test]
    fn moving_tilted_corners_keep_exact_rock_rim_witnesses() {
        let mut stones = Stones {
            half: HALF,
            rows: 2 * HALF as usize,
            cells: vec![Cell::default(); 4 * (HALF * HALF) as usize],
            ..default()
        };
        let witness = Vec3::new(-8., 3., 4.);
        stones.insert([
            witness,
            witness + Vec3::new(0.38, -0.8, 0.31),
            witness + Vec3::new(1., -0.24, 0.04),
        ]);
        let col = Column {
            center: Vec3::ZERO,
            half: Vec3::new(0.28, 0.55, 0.83),
        };
        for i in 0..4096 {
            let t = i as f32;
            let rot = Quat::from_euler(EulerRot::YXZ, t, 0.38 * (t * 1.21).cos(), 0.3 * t.sin());
            let travel = Vec3::new(54. * t.cos(), -33., 64. * t.sin());
            let at = witness - rot * col.half - travel * (t * 0.78).sin().abs();
            assert!(stones.crosses(col, rot, at, travel, 0.), "forward {i}");
            assert!(
                stones.crosses(col, rot, at + travel, -travel, 0.),
                "reverse {i}"
            );
        }
    }
}
