//! Shared audiovisual feedback: block-break shards and lightweight impact cues.
//! Keeping these effects separate from world mutation makes them safe to spawn from
//! mining, combat and creature systems without coupling gameplay state to rendering.
//!
//! Block breaks intentionally avoid any full-screen or camera-filling flash:
//! close-range mining must stay comfortable, so only physical shards are used.

use bevy::prelude::*;

#[derive(Resource, Default)]
pub struct FeedbackAssets {
    pub shard_mesh: Option<Handle<Mesh>>,
    pub shard_materials: Vec<Option<Handle<StandardMaterial>>>,
}

#[derive(Component)]
pub struct BreakShard {
    pub velocity: Vec3,
    pub life: f32,
    pub spin: Vec3,
    scale: Vec3,
    bounce: f32,
}

pub(crate) fn block_palette(key: &str) -> (usize, Color) {
    match key {
        "water" | "ice" | "glass" => (0, Color::srgb(0.28, 0.78, 1.0)),
        "leaves" | "fern" | "sodium_plant" | "oxygen_plant" => (1, Color::srgb(0.35, 0.9, 0.42)),
        "crystal" | "amber" | "glow_shroom" => (2, Color::srgb(0.55, 0.92, 1.0)),
        "metal" | "iron_ore" | "titanium_ore" | "rust" => (3, Color::srgb(0.65, 0.72, 0.78)),
        "sand" | "salt" => (4, Color::srgb(0.9, 0.82, 0.58)),
        "stone" | "gravel" | "concrete" => (6, Color::srgb(0.54, 0.56, 0.60)),
        "snow" => (7, Color::srgb(0.90, 0.95, 1.0)),
        "copper_ore" => (8, Color::srgb(0.85, 0.55, 0.35)),
        "gold_ore" => (9, Color::srgb(0.92, 0.74, 0.34)),
        "uranium_ore" => (10, Color::srgb(0.5, 0.95, 0.5)),
        "grass" | "meadow" | "prairie" => (11, Color::srgb(0.48, 0.67, 0.32)),
        _ => (5, Color::srgb(0.64, 0.55, 0.43)),
    }
}

/// Spawn a compact burst whose palette follows the broken block family.
pub fn spawn_block_burst(
    commands: &mut Commands,
    cache: &mut FeedbackAssets,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    pos: Vec3,
    block_id: u8,
    seed: u32,
) {
    let key = crate::data::block_by_id(block_id).key;
    let (palette, color) = block_palette(key);
    if cache.shard_mesh.is_none() {
        cache.shard_mesh = Some(meshes.add(Cuboid::new(0.12, 0.12, 0.12)));
    }
    if cache.shard_materials.len() <= palette {
        cache.shard_materials.resize_with(palette + 1, || None);
    }
    if cache.shard_materials[palette].is_none() {
        cache.shard_materials[palette] = Some(materials.add(StandardMaterial {
            base_color: color,
            emissive: color.to_linear() * 0.12,
            ..default()
        }));
    }
    let Some(shard_mesh) = cache.shard_mesh.clone() else {
        return;
    };
    let Some(shard_material) = cache.shard_materials.get(palette).and_then(Clone::clone) else {
        return;
    };
    let mut rng = crate::rng::Rng::new(seed ^ (block_id as u32).wrapping_mul(0x9E37_79B9));
    // A leaf flakes away, glass cleaves into slivers, ore breaks into
    // blunt chips. All three reuse the same unit mesh and material cache.
    let (shape, bounce) = match palette {
        0 | 2 => (Vec3::new(0.46, 1.36, 0.6), 0.25),
        1 => (Vec3::new(1.15, 0.16, 0.72), 0.0),
        3 | 8..=10 => (Vec3::new(1.10, 0.55, 0.78), 0.42),
        4 | 7 => (Vec3::splat(0.62), 0.05),
        _ => (Vec3::new(1.0, 0.75, 0.85), 0.28),
    };
    for _ in 0..10 {
        let scale = shape * (0.46 + rng.next() * 0.82);
        let velocity = Vec3::new(
            (rng.next() - 0.5) * 4.8,
            1.4 + rng.next() * 4.2,
            (rng.next() - 0.5) * 4.8,
        );
        commands.spawn((
            Mesh3d(shard_mesh.clone()),
            MeshMaterial3d(shard_material.clone()),
            Transform::from_translation(pos)
                .with_scale(scale)
                .with_rotation(Quat::from_euler(
                    EulerRot::XYZ,
                    rng.next() * std::f32::consts::PI,
                    rng.next() * std::f32::consts::PI,
                    rng.next() * std::f32::consts::PI,
                )),
            BreakShard {
                velocity,
                scale,
                bounce,
                life: 0.42 + rng.next() * 0.28,
                spin: Vec3::splat(3.0 + rng.next() * 6.0),
            },
            crate::InGame,
        ));
    }
}

pub fn particle_system(
    time: Res<Time>,
    mut commands: Commands,
    mut shards: Query<(Entity, &mut BreakShard, &mut Transform)>,
    world: Res<crate::world::World>,
    mut alive: Local<Vec<(Entity, f32)>>,
) {
    const MAX_BREAK_SHARDS: usize = 120;
    let dt = time.delta_secs();
    alive.clear();
    for (entity, mut shard, mut transform) in &mut shards {
        shard.life -= dt;
        if shard.life <= 0.0 {
            commands.entity(entity).try_despawn();
            continue;
        }
        // Exact constant-acceleration integration. At most 120 short
        // downward probes, only while a fragment is descending.
        let prev = transform.translation;
        transform.translation += shard.velocity * dt - Vec3::Y * (6.0 * dt * dt);
        shard.velocity.y -= 12.0 * dt;
        let cell = (transform.translation - Vec3::Y * 0.04).floor().as_ivec3();
        if shard.velocity.y < 0.0 {
            let block = crate::data::block_by_id(world.get(cell.x, cell.y, cell.z));
            let surface = cell.y as f32 + block.lowbox.unwrap_or(1.0) + 0.04;
            if block.solid && prev.y >= surface && transform.translation.y < surface {
                transform.translation.y = surface;
                shard.velocity.y *= -shard.bounce;
                shard.velocity.x *= 0.64;
                shard.velocity.z *= 0.64;
                shard.spin *= 0.45;
            }
        }
        let t = (shard.life / 0.16).min(1.0);
        transform.scale = shard.scale * (t * t * (3.0 - 2.0 * t));
        transform.rotate_x(shard.spin.x * dt);
        transform.rotate_y(shard.spin.y * dt);
        transform.rotate_z(shard.spin.z * dt);
        alive.push((entity, shard.life));
    }
    if alive.len() > MAX_BREAK_SHARDS {
        let excess = alive.len() - MAX_BREAK_SHARDS;
        let (expired, _, _) = alive.select_nth_unstable_by(excess, |a, b| a.1.total_cmp(&b.1));
        for &(entity, _) in expired.iter() {
            commands.entity(entity).try_despawn();
        }
    }
}

/// Effects plugin: cached burst assets + shard lifetime step.
pub struct FeedbackPlugin;

impl Plugin for FeedbackPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<FeedbackAssets>().add_systems(
            Update,
            particle_system.run_if(in_state(crate::schedule::GameState::Playing)),
        );
    }
}
