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
    let (palette, color) = match key {
        "water" | "ice" | "glass" => (0, Color::srgb(0.28, 0.78, 1.0)),
        "leaves" | "fern" | "sodium_plant" | "oxygen_plant" => (1, Color::srgb(0.35, 0.9, 0.42)),
        "crystal" | "amber" | "glow_shroom" => (2, Color::srgb(0.55, 0.92, 1.0)),
        "metal" | "iron_ore" | "titanium_ore" | "rust" => (3, Color::srgb(0.65, 0.72, 0.78)),
        "sand" | "snow" | "salt" => (4, Color::srgb(0.9, 0.82, 0.58)),
        _ => (5, Color::srgb(0.64, 0.55, 0.43)),
    };
    if cache.shard_mesh.is_none() {
        cache.shard_mesh = Some(meshes.add(Cuboid::new(0.12, 0.12, 0.12)));
    }
    if cache.shard_materials.len() < 6 {
        cache.shard_materials.resize_with(6, || None);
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
    for _ in 0..10 {
        let velocity = Vec3::new(
            (rng.next() - 0.5) * 4.8,
            1.4 + rng.next() * 4.2,
            (rng.next() - 0.5) * 4.8,
        );
        commands.spawn((
            Mesh3d(shard_mesh.clone()),
            MeshMaterial3d(shard_material.clone()),
            Transform::from_translation(pos).with_rotation(Quat::from_euler(
                EulerRot::XYZ,
                rng.next() * std::f32::consts::PI,
                rng.next() * std::f32::consts::PI,
                rng.next() * std::f32::consts::PI,
            )),
            BreakShard {
                velocity,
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
) {
    const MAX_BREAK_SHARDS: usize = 120;
    let dt = time.delta_secs();
    let mut alive: Vec<(Entity, f32)> = Vec::new();
    for (entity, mut shard, mut transform) in &mut shards {
        shard.life -= dt;
        if shard.life <= 0.0 {
            commands.entity(entity).despawn();
            continue;
        }
        shard.velocity.y -= 12.0 * dt;
        transform.translation += shard.velocity * dt;
        transform.rotate_x(shard.spin.x * dt);
        transform.rotate_y(shard.spin.y * dt);
        transform.rotate_z(shard.spin.z * dt);
        alive.push((entity, shard.life));
    }
    if alive.len() > MAX_BREAK_SHARDS {
        alive.sort_by(|a, b| a.1.total_cmp(&b.1));
        for (entity, _) in alive.into_iter().take(alive.len() - MAX_BREAK_SHARDS) {
            commands.entity(entity).despawn();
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
