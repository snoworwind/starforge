//! The external fairlead has a sealed mechanical payout indicator. The
//! reserve itself lives inside the hull; its storage radius is unrelated
//! to the small guide at the pressure door.
use super::*;
use crate::voyage::boarding::TETHER_LENGTH;

const FACE: Vec3 = Vec3::new(-0.150, 0., 0.);
const IVORY: [f32; 4] = [0.86, 0.83, 0.68, 1.];
const LIMIT: [f32; 4] = [0.76, 0.022, 0.009, 1.];
const BRASS: [f32; 4] = [0.41, 0.245, 0.092, 1.];

fn angle(paid: f32) -> Quat {
    // Read from +X. The first and last marks straddle the service latch
    // so a near-empty line is distinguishable from a full reserve.
    let fraction = (paid / TETHER_LENGTH).clamp(0., 1.);
    Quat::from_rotation_x((0.5 - fraction) * std::f32::consts::PI * 1.5)
}

fn block(kit: &mut Fittings, anchor: Vec3, frame: Quat, offset: Vec3, size: Vec3, dye: [f32; 4]) {
    let tf = Transform::from_translation(anchor + frame * offset).with_rotation(frame);
    kit.merge(Mesh::from(Cuboid::from_size(size)).transformed_by(tf), dye);
}

pub(super) fn dial(kit: &mut Fittings) {
    let zero = GUIDE + FACE;
    // The fixed marks stay in the existing airlock batch.
    kit.shaft(zero - Vec3::X * 0.002, zero + Vec3::X * 0.002, 0.207, SEAL);
    for n in 0..=60 {
        let paid = TETHER_LENGTH * (n as f32 / 60.);
        let major = n % 5 == 0;
        let long = n % 15 == 0;
        let size = if long {
            0.021
        } else if major {
            0.014
        } else {
            0.006
        };
        let dye = match n {
            56.. => LIMIT,
            50..=55 => SAFETY,
            _ if major => IVORY,
            _ => ALLOY,
        };
        block(
            kit,
            zero,
            angle(paid),
            Vec3::new(0.0024, 0.199 - size * 0.5, 0.),
            Vec3::new(0.001, size, if major { 0.005 } else { 0.003 }),
            dye,
        );
    }
    // Recessed inspection hatch and captive fasteners between the stops.
    block(
        kit,
        zero,
        Quat::IDENTITY,
        Vec3::new(0.003, -0.183, 0.),
        Vec3::new(0.004, 0.024, 0.091),
        ALLOY,
    );
    for sign in [-1., 1.] {
        let point = zero + Vec3::new(0.005, -0.183, sign * 0.037);
        kit.shaft(
            point - Vec3::X * 0.001,
            point + Vec3::X * 0.001,
            0.004,
            BRASS,
        );
        block(
            kit,
            point,
            Quat::IDENTITY,
            Vec3::X * 0.001,
            Vec3::new(0.0003, 0.001, 0.005),
            SEAL,
        );
    }
    for n in -2..=2 {
        block(
            kit,
            zero,
            Quat::IDENTITY,
            Vec3::new(0.005, -0.183, 0.009 * n as f32),
            Vec3::new(0.001, 0.014, 0.004),
            SEAL,
        );
    }
    // Two split retaining straps around each pressure-door handgrip.
    for part in lock_fittings()
        .iter()
        .filter(|p| !p.reel && p.radius == 0.028)
    {
        for side in [-1., 1.] {
            let end = if side > 0. { part.b } else { part.a };
            for (n, dye) in [SEAL, IVORY, SEAL].into_iter().enumerate() {
                let point = end - Vec3::Y * (side * (0.062 + n as f32 * 0.011));
                kit.shaft(
                    point - Vec3::Y * 0.004,
                    point + Vec3::Y * 0.004,
                    0.0284,
                    dye,
                );
            }
        }
    }
}

pub(super) struct Indicator {
    entity: Entity,
    paid: f32,
}

impl Indicator {
    pub(super) fn install(
        commands: &mut Commands,
        parent: Entity,
        meshes: &mut Assets<Mesh>,
        materials: &mut Assets<StandardMaterial>,
    ) -> Self {
        let mut needle = Fittings::default();
        for (x, y, w, length, dye) in [
            (0.004, 0.169, 0.017, 0.020, BRASS),
            (0.005, 0.182, 0.007, 0.022, SAFETY),
            (0.005, 0.196, 0.003, 0.007, IVORY),
        ] {
            block(
                &mut needle,
                Vec3::ZERO,
                Quat::IDENTITY,
                Vec3::new(x, y, 0.),
                Vec3::new(0.002, length, w),
                dye,
            );
        }
        let entity = needle.install(commands, parent, meshes, materials);
        commands.entity(entity).insert(Self::pose(0.));
        Self { entity, paid: 0. }
    }

    fn pose(paid: f32) -> Transform {
        Transform::from_translation(GUIDE + FACE).with_rotation(angle(paid))
    }

    pub(super) fn update(&mut self, commands: &mut Commands, paid: f32) {
        if self.paid != paid {
            commands.entity(self.entity).insert(Self::pose(paid));
            self.paid = paid;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn payout_indicator_counts_actual_metres_and_stays_clear_of_the_throat() {
        let mut total = 0.;
        let mut prior = angle(0.) * Vec3::Y;
        for n in 1..=1200 {
            let paid = n as f32 * 0.1;
            let pose = Indicator::pose(paid);
            let reading = pose.rotation * Vec3::Y;
            let arc = prior.cross(reading).x.atan2(prior.dot(reading));
            assert!(arc < 0.);
            total += arc;
            let tip = pose.transform_point(Vec3::Y * 0.199) - GUIDE;
            assert!((0.157..0.207).contains(&tip.yz().length()));
            assert!(tip.x < -0.14);
            prior = reading;
        }
        assert!((total + 1.5 * std::f32::consts::PI).abs() < 0.0002);
        assert_eq!(angle(-1.), angle(0.));
        assert_eq!(angle(TETHER_LENGTH + 1.), angle(TETHER_LENGTH));
    }
}
