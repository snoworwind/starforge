//! Parked airframe in the same local axes as ship_mesh (+Z aft). The player
//! controller queries this shape at every physics substep, including step-up.
use super::*;
#[derive(Clone, Copy)]
pub(crate) struct Hull {
    origin: DVec3,
    sin: f64,
    cos: f64,
    span: f64,
    sweep: f64,
    chord: f64,
    bow: f64,
    bay: ship_mesh::Bay,
}
impl Hull {
    pub(crate) fn new(reference: DVec3, ship: &ShipState, asset: &ShipAsset) -> Option<Self> {
        asset.entity?;
        let (origin, t) = crate::cube::relative(reference, ship.pos);
        if origin.xz().distance_squared(reference.xz()) > 16. * 16. {
            return None;
        }
        let (sin, cos) = f64::from(ship.yaw + crate::cube::yaw(t)).sin_cos();
        let (span, sweep, chord, bow) = ship_mesh::planform(&asset.data.model);
        Some(Self {
            origin,
            sin,
            cos,
            span: span.into(),
            sweep: sweep.into(),
            chord: chord.into(),
            bow: bow.into(),
            bay: ship_mesh::Bay::new(&asset.data),
        })
    }

    // Project the player's square footprint onto the ship's axes and the
    // ship rectangles onto world X/Z. A shared edge is a touch, not overlap.
    pub(crate) fn contact(&self, pos: DVec3, r: f64, h: f64) -> Option<(f64, f64)> {
        let d = pos - self.origin;
        if d.y >= 1.25 || d.y + h <= -1.25 || d.x.abs() > 6. || d.z.abs() > 6. {
            return None;
        }
        let (s, c) = (self.sin, self.cos);
        let (x, z) = (c * d.x - s * d.z, s * d.x + c * d.z);
        let (a, b) = (s.abs(), c.abs());
        let pad = r * (a + b);
        let mut low = f64::INFINITY;
        let mut high = f64::NEG_INFINITY;
        let mut check = |cx: f64, cz: f64, w: f64, l: f64, y0: f64, y1: f64| {
            if pos.y >= self.origin.y + y1 || pos.y + h <= self.origin.y + y0 {
                return;
            }
            let (u, v) = (x - cx, z - cz);
            if u.abs() < w + pad
                && v.abs() < l + pad
                && (c * u + s * v).abs() < r + b * w + a * l
                && (c * v - s * u).abs() < r + a * w + b * l
            {
                low = low.min(y0);
                high = high.max(y1);
            }
        };
        let half_width = f64::from(self.bay.scale.x) * 2.16;
        let front = f64::from(self.bay.point(Vec3::Z * -1.29).z);
        let back = f64::from(self.bay.sill().z);
        check(
            0.,
            (front + back) * 0.5,
            half_width,
            (back - front) * 0.5,
            -1.01,
            self.bay.roof().into(),
        );
        // Narrow prow, sloping visor and armoured shoulders.
        let lip = self.bow + 0.87;
        check(0., self.bow + 0.435, 0.60 * half_width, 0.435, -0.63, -0.21);
        for i in 0..3 {
            let t = (i as f64 + 0.5) / 3.;
            check(
                0.,
                lip + (front - lip) * t,
                (0.78 + 0.32 * t) * half_width,
                (front - lip) / 6.,
                -0.79,
                -0.28 + 1.12 * t,
            );
        }
        for side in [-1., 1.] {
            let engine = side * (half_width + 0.47);
            check(engine, back - 0.42, 0.59, 0.99, -0.66, 0.61);
            check(engine, -0.19, 0.45, 1.35, -0.43, 0.61);
            check(side * (half_width + 0.14), 0.12, 0.23, 1.89, -0.59, 0.76);
            if matches!(self.bay.frame, ship_mesh::Frame::Prospector) {
                check(side * (half_width + 0.39), -2.04, 0.31, 0.62, -0.38, 0.22);
            }
            for gear in [-1.12, 1.06] {
                check(side * 1.11, gear, 0.16, 0.46, -1.25, -0.42);
            }
            let (extension, length) = self.bay.chine();
            let length = f64::from(length);
            let extension = f64::from(extension);
            for i in 0..2 {
                let t = (i as f64 + 0.5) * 0.5;
                check(
                    side * (half_width + extension + (0.947 - extension) * t),
                    -length + (length - 1.26) * t,
                    0.21,
                    (length - 1.26) * 0.25,
                    -0.24,
                    0.25,
                );
            }
            // Follow the spar through the elbow, including forward swept wings.
            let root_z = f64::from(self.bay.wing_center());
            let root_x = half_width * 1.148;
            let half_chord = f64::from(self.bay.root_chord()) * 0.5;
            let step = (self.span - root_x) / 5.;
            for i in 0..5 {
                let t = (i as f64 + 0.5) / 5.;
                check(
                    side * (root_x + (self.span - root_x) * t),
                    root_z + (self.sweep - root_z) * t,
                    step * 0.5 + 0.045,
                    half_chord + (self.chord * 0.5 - half_chord) * t + 0.13,
                    -0.27,
                    0.22,
                );
            }
            check(
                side * self.span,
                self.sweep,
                0.19,
                self.chord * 0.5 + 0.14,
                -0.18,
                0.40,
            );
        }
        (low <= high).then_some((self.origin.y + low, self.origin.y + high))
    }
}

pub(super) fn clear_path(world: &VoxelWorld, eye: DVec3, center: DVec3) -> bool {
    let delta = (center + DVec3::Y * 0.72 - eye).as_vec3();
    world.raycast(eye, delta, delta.length()).is_none()
}

pub(super) fn exit_site(ship: &ShipState, asset: &ShipAsset, world: &VoxelWorld) -> Option<DVec3> {
    let hull = Hull::new(ship.pos, ship, asset)?;
    let q = Quat::from_rotation_y(ship.board_yaw);
    // Search along the rear extension. Test the actual body volume
    // on a loaded, non-liquid floor instead of teleporting onto a roof.
    let mut fallback = None;
    for r in [3.8, 4.1, 3.5, 4.45, 4.95] {
        for x in [0., 0.45, -0.45, 0.87, -0.87] {
            let p = ship.pos + (q * Vec3::new(x, 0., r)).as_dvec3();
            let (x, z) = (p.x.floor() as i32, p.z.floor() as i32);
            let (wx, wz, _) = crate::cube::cell(x, z);
            let Some(y) = world.creature_ground_at(wx, wz) else {
                continue;
            };
            let pos = DVec3::new(x as f64 + 0.5, y as f64 + 1., z as f64 + 0.5);
            let local = q.inverse() * (pos - ship.pos).as_vec3();
            if !cabin::ramp_reaches(local) || y + 2 >= data::WORLD_H {
                continue;
            }
            if (1..=2).all(|k| {
                let b = data::block_by_id(world.get(wx, y + k, wz));
                !b.solid && !b.liquid
            }) && hull
                .contact(pos, crate::player::W.into(), crate::player::H.into())
                .is_none()
            {
                if !clear_path(
                    world,
                    pos + DVec3::Y * f64::from(crate::player::EYE),
                    ship.pos,
                ) {
                    continue;
                }
                if pos.distance_squared(ship.pos) <= 20.25 {
                    return Some(pos);
                }
                fallback.get_or_insert(pos);
            }
        }
    }
    fallback
}

// Sweep in the spinning asteroid's local frame. Expand each semi-axis by
// the ship radius and resolve only the earliest hit, even during pulse travel.
pub(super) fn rock_hit(from: DVec3, to: DVec3, tf: &Transform) -> Option<DVec3> {
    let center = tf.translation.as_dvec3();
    let radii = (tf.scale.abs() * 0.95 + Vec3::splat(SHIP_R)).as_dvec3();
    let q = tf.rotation.as_dquat();
    sweep(from, to, center, q, radii)
}
pub(super) fn traffic_hit(from: DVec3, to: DVec3, center: DVec3) -> Option<DVec3> {
    sweep(
        from,
        to,
        center,
        bevy::math::DQuat::IDENTITY,
        DVec3::splat(2. * f64::from(SHIP_R)),
    )
}
fn sweep(
    from: DVec3,
    to: DVec3,
    center: DVec3,
    q: bevy::math::DQuat,
    radii: DVec3,
) -> Option<DVec3> {
    if (from - center)
        .abs()
        .cmpgt(radii.max_element() * DVec3::ONE + (to - from).abs())
        .any()
    {
        return None;
    }
    let local = |p| (q.inverse() * (p - center)) / radii;
    let (a, b) = (local(from), local(to));
    if a.length_squared() <= 1. && a.dot(b - a) >= 0. {
        return None;
    }
    let t = entry_fraction(a, b, DVec3::ZERO, 1.)?;
    Some(from.lerp(to, (t - 0.02 / from.distance(to).max(0.02)).max(0.)))
}

#[derive(bevy::ecs::system::SystemParam)]
pub(crate) struct ParkedShip<'w> {
    ship: Option<Res<'w, ShipState>>,
    asset: Option<Res<'w, ShipAsset>>,
    mode: Option<Res<'w, FlightMode>>,
    recall: Option<Res<'w, ShipRecall>>,
}
impl ParkedShip<'_> {
    pub(crate) fn near(&self, reference: DVec3) -> Option<Hull> {
        if self.mode.as_deref() != Some(&FlightMode::Planet)
            || self.recall.as_deref().is_some_and(|r| r.active)
        {
            return None;
        }
        Hull::new(reference, self.ship.as_deref()?, self.asset.as_deref()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> (ShipState, ShipAsset) {
        let ship = ShipState {
            pos: DVec3::new(96.5, 182.25, 96.5),
            ..default()
        };
        (
            ship,
            ShipAsset {
                entity: Some(Entity::PLACEHOLDER),
                data: default(),
            },
        )
    }

    #[test]
    fn bow_and_wingtips_rotate_without_blocking_empty_corners() {
        let (mut ship, asset) = fixture();
        let (span, sweep, _, _) = ship_mesh::planform(&asset.data.model);
        for yaw in [0., 1.05, std::f32::consts::FRAC_PI_2] {
            ship.yaw = yaw;
            let hull = Hull::new(ship.pos, &ship, &asset).unwrap();
            let hits = |x, z| {
                hull.contact(
                    ship.pos + (Quat::from_rotation_y(yaw) * Vec3::new(x, -1.25, z)).as_dvec3(),
                    0.3,
                    1.8,
                )
                .is_some()
            };
            assert!(hits(0., -2.65));
            assert!(hits(span, sweep) && hits(-span, sweep));
            assert!(!hits(3., -3.2));
        }
    }

    #[test]
    fn exit_requires_clear_dry_ground_outside_airframe() {
        let (ship, asset) = fixture();
        let mut world = VoxelWorld::new(11, "lush", 3);
        assert!(exit_site(&ship, &asset, &world).is_none());
        world.set(96, 180, 100, data::ids::STONE);
        let site = exit_site(&ship, &asset, &world).unwrap();
        assert_eq!(site, DVec3::new(96.5, 181., 100.5));
        assert!(
            Hull::new(site, &ship, &asset)
                .unwrap()
                .contact(site, 0.3, 1.8)
                .is_none()
        );
        world.set(96, 182, 98, data::ids::STONE);
        assert!(!clear_path(&world, site + DVec3::Y * 1.62, ship.pos));
        world.set(96, 182, 98, 0);
        world.set(96, 181, 100, data::ids::WATER);
        assert!(exit_site(&ship, &asset, &world).is_none());
    }

    #[test]
    fn pulse_cannot_tunnel_but_an_embedded_ship_can_escape() {
        let rock = Transform::from_scale(Vec3::new(5., 2., 1.));
        let far = DVec3::X * 1000.;
        let hit = rock_hit(-far, far, &rock).unwrap();
        assert!((-8.0..-7.7).contains(&hit.x));
        let above = DVec3::Y * 6.;
        assert!(rock_hit(-far + above, far + above, &rock).is_none());
        assert!(rock_hit(DVec3::X, far, &rock).is_none());
    }
}
