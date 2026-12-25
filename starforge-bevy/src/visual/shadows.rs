//! Keep the directional shadow grid stable as the sun moves and the lens changes.
use crate::daynight::Sun;
use bevy::{
    light::{
        CascadeShadowConfig, Cascades, DirectionalLightShadowMap, SimulationLightSystems,
        cascade::Cascade,
    },
    prelude::*,
};

pub(super) fn install(app: &mut App) {
    app.add_systems(
        PostUpdate,
        stabilize
            .after(SimulationLightSystems::UpdateDirectionalLightCascades)
            .before(SimulationLightSystems::UpdateLightFrusta),
    );
}

// The engine snaps to the world origin. Rotating that grid around (0,0,0)
// sweeps many texels per frame on distant cube faces. Carry just the fractional
// texel under the eye, advancing it by real camera translation in light space.
// This leaves the grid stationary when walking under a stationary light.
#[derive(Default)]
struct Grid {
    last_eye: Option<Vec3>,
    phase: Vec2,
}

impl Grid {
    fn align(&mut self, c: &mut Cascade, eye: Vec3, resolution: f32, min_width: f32) {
        let width = (c.texel_size * resolution).max(min_width);
        // Leave room for the half-texel snap on both edges.
        let texel = width / (resolution - 2.);
        let axes = Mat3::from_mat4(c.world_from_cascade);
        let to_light = axes.transpose();
        if let Some(last) = self.last_eye {
            let step = (to_light * (eye - last)).truncate() / texel;
            self.phase = (self.phase + step).fract();
        }
        self.last_eye = Some(eye);
        let offset = (to_light * (eye - c.world_from_cascade.w_axis.truncate())).truncate() / texel;
        let pixels = (offset - self.phase).round() + self.phase;
        let shift = (offset - pixels) * texel;
        c.world_from_cascade.w_axis += (axes * shift.extend(0.)).extend(0.);
        c.texel_size = texel;
        let scale = 2. / (resolution * texel);
        c.clip_from_cascade.x_axis.x = scale;
        c.clip_from_cascade.y_axis.y = scale;
        // Form the two rows directly so sampling and depth rendering use the
        // same matrix. Keep Bevy's reverse-Z fit and near plane intact.
        let x = axes.x_axis * scale;
        let y = axes.y_axis * scale;
        c.clip_from_world.x_axis.x = x.x;
        c.clip_from_world.y_axis.x = x.y;
        c.clip_from_world.z_axis.x = x.z;
        c.clip_from_world.x_axis.y = y.x;
        c.clip_from_world.y_axis.y = y.y;
        c.clip_from_world.z_axis.y = y.z;
        c.clip_from_world.w_axis.x = pixels.x * 2. / resolution - x.dot(eye);
        c.clip_from_world.w_axis.y = pixels.y * 2. / resolution - y.dot(eye);
    }
}

fn stabilize(
    map: Res<DirectionalLightShadowMap>,
    views: Query<(&GlobalTransform, &Projection), With<Camera3d>>,
    mut suns: Query<(&CascadeShadowConfig, &mut Cascades, &DirectionalLight), With<Sun>>,
    mut history: Local<bevy::ecs::entity::EntityHashMap<Vec<Grid>>>,
) {
    history.retain(|id, _| views.contains(*id));
    for (config, mut cascades, light) in &mut suns {
        if !light.shadow_maps_enabled || map.size <= 2 {
            continue;
        }
        for (&id, layers) in &mut cascades.cascades {
            let Ok((tf, Projection::Perspective(lens))) = views.get(id) else {
                continue;
            };
            if !(lens.aspect_ratio > 0. && lens.aspect_ratio.is_finite()) {
                continue;
            }
            let grids = history.entry(id).or_default();
            grids.resize_with(layers.len(), Grid::default);
            // Fit one stable far-plane diagonal for walking, swimming and
            // sprinting. Wider projections retain their full frustum.
            let diagonal = 2. * 40_f32.to_radians().tan() * lens.aspect_ratio.hypot(1.);
            for ((c, g), far) in layers.iter_mut().zip(grids).zip(&config.bounds) {
                g.align(
                    c,
                    tf.translation(),
                    map.size as f32,
                    (diagonal * far).ceil(),
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn moving_sun_and_sprint_keep_local_shadow_phase() {
        let mut grid = Grid::default();
        let focus = Vec3::new(65536., 64., -65536.);
        for i in 0..120 {
            let eye = focus + Vec3::X * (i as f32 * 0.125);
            let angle = i as f32 * 0.00021;
            let mut c = Cascade {
                world_from_cascade: Mat4::from_rotation_translation(
                    Quat::from_rotation_y(angle),
                    eye + Vec3::new(4.65, 8.2, 0.),
                ),
                clip_from_cascade: Mat4::IDENTITY,
                clip_from_world: Mat4::IDENTITY,
                texel_size: (120. + (i % 12) as f32) / 4096.,
            };
            grid.align(&mut c, eye, 4096., 140.);
            let pixel = (c.clip_from_world * focus.extend(1.)).truncate().truncate() * 2048.;
            assert!((pixel - pixel.round()).abs().max_element() <= 0.25);
            assert_eq!(c.texel_size, 140. / 4094.);
            let center = c.clip_from_world * c.world_from_cascade.w_axis;
            assert!(center.truncate().truncate().length() < 0.0005);
        }
    }
}
