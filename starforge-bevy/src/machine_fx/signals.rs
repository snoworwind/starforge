//! Work, capacity and warning lights share a single interpretation of the
//! simulation. Idle progress is not evidence of power or combustion.

use super::{
    Kit, MACHINE_LIGHT_POOL, Machine, MachineFx, MachineKind, MachineLight, MachineState, facing,
    origin,
};
use crate::factory::{BATTERY_CAPACITY, BotPhase, TICK};
use crate::particles::{EmitOptions, ParticleStyle, ParticleSystem};
use bevy::prelude::*;

const PUFFS_PER_SAMPLE: usize = 3;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash, Default)]
pub(super) enum Signal {
    #[default]
    Off,
    Hot,
    Ready,
    Flow,
    Hold,
    Alert,
}

impl Signal {
    pub(super) const ALL: [Self; 6] = [
        Self::Off,
        Self::Hot,
        Self::Ready,
        Self::Flow,
        Self::Hold,
        Self::Alert,
    ];

    pub(super) fn tint(self) -> Color {
        match self {
            Self::Off => Color::srgb_u8(41, 56, 65),
            Self::Hot => Color::srgb_u8(255, 125, 43),
            Self::Ready => Color::srgb_u8(99, 246, 157),
            Self::Flow => Color::srgb_u8(62, 207, 255),
            Self::Hold => Color::srgb_u8(250, 185, 62),
            Self::Alert => Color::srgb_u8(255, 70, 53),
        }
    }
}

#[derive(Default)]
pub(super) struct Status {
    pub signal: Signal,
    pub working: bool,
    pub level: f32,
    pub recoil: f32,
}

pub(super) fn activity(m: &Machine, state: &MachineState) -> Status {
    use MachineState::*;
    use Signal::*;
    let mut level = 0.;
    let mut recoil = 0.;
    let working = match state {
        Furnace(f) => f.on, // furnace_tick intentionally leaves m.active false
        Burner(b) => b.burn > 0.,
        Reactor(r) => r.fuel > 0.,
        Battery(b) => {
            level = (b.charge / BATTERY_CAPACITY).clamp(0., 1.);
            level > 0.
        }
        Tank(t) => {
            let fill: f32 = t
                .slots
                .iter()
                .flatten()
                .map(|s| {
                    let capacity = crate::data::item_by_key(&s.item)
                        .map_or(250, |v| v.stack)
                        .max(1);
                    (s.n as f32 / capacity as f32).clamp(0., 1.)
                })
                .sum();
            level = fill / t.slots.len().max(1) as f32;
            level > 0.
        }
        Chest(c) => c.slots.iter().any(Option::is_some),
        Collector(c) => c.slots.iter().any(Option::is_some),
        Lumberbot(b) => matches!(b.phase, BotPhase::Move | BotPhase::Chop | BotPhase::Deliver),
        Beacon(_) => true,
        Turret(t) => {
            if m.active {
                recoil = ((t.cooldown - 0.43) / 0.22).clamp(0., 1.);
            }
            m.active
        }
        Belt(b) => !b.items.is_empty() && (m.kind != MachineKind::Pump || m.active),
        Router(r) => !r.items.is_empty(),
        _ => m.active,
    };
    let signal = match state {
        Turret(t) if working && t.engaged => Alert,
        Crafter(c) if !working && c.prog > 0. => Hold,
        Miner(s) if !working && s.output.is_some() => Hold,
        Colony(c) if !working && c.residents > 0 => Hold,
        Belt(b) if !working && !b.items.is_empty() => Hold,
        _ if !working => Off,
        Furnace(_) | Burner(_) => Hot,
        Plain if m.kind == MachineKind::Geothermal => Hot,
        Battery(_) if level < 0.2 => Hold,
        Reactor(_) | Battery(_) | Medbay(_) | Turret(_) => Ready,
        _ => Flow,
    };
    Status {
        working,
        signal,
        level,
        recoil,
    }
}

fn light_strength(kind: MachineKind, status: &Status) -> f32 {
    if !status.working {
        return 0.;
    }
    match kind {
        MachineKind::Furnace | MachineKind::Burner => 0.68,
        MachineKind::Reactor => 0.96,
        MachineKind::ColonyCore => 0.62,
        MachineKind::Battery => 0.1 + 0.31 * status.level,
        MachineKind::Medbay => 0.38,
        MachineKind::Beacon => 0.31,
        MachineKind::Geothermal => 0.43,
        _ => 0.,
    }
}

/// Exhaust locations are model local; rotate them just like the output face.
fn vent(kind: MachineKind, daylight: f32) -> Option<(Vec3, ParticleStyle, f32)> {
    use MachineKind::*;
    use ParticleStyle::*;
    Some(match kind {
        Furnace => (Vec3::new(-0.207, 1.016, 0.), Smoke, 1.15),
        Burner => (Vec3::new(-0.207, 1.016, 0.202), Ember, 0.79),
        Refinery | Geothermal => (Vec3::new(-0.134, 1.012, 0.221), Steam, 1.42),
        Reactor => (Vec3::Y * 1.018, Steam, 2.65),
        Miner => (Vec3::new(0.163, 0.216, 0.), Spark, 0.56),
        Assembler => (Vec3::new(0.196, 0.244, 0.), Spark, 0.97),
        Solar if daylight > 0.45 => (Vec3::new(0.203, 1.04, -0.263), Glow, 4.2),
        Medbay => (Vec3::Y * 1.015, Heal, 0.79),
        Pump => (Vec3::new(0.12, 1.026, 0.), Bubble, 1.06),
        ColonyCore => (Vec3::Y * 1.023, Shield, 2.97),
        _ => return None,
    })
}

fn crossed(now: f32, phase: f32, period: f32) -> bool {
    ((now - TICK + phase) / period).floor() < ((now + phase) / period).floor()
}

pub(super) fn effects(
    time: Res<Time>,
    day: Option<Res<crate::daynight::DayTime>>,
    fx: Res<MachineFx>,
    kit: Res<Kit>,
    machines: Query<&Machine>,
    mut particles: ParticleSystem,
    mut lights: Query<(&MachineLight, &mut Transform, &mut PointLight)>,
) {
    if !fx.visible || fx.near.is_empty() {
        for (_, _, mut light) in &mut lights {
            if light.intensity != 0. {
                light.intensity = 0.;
            }
        }
        return;
    }
    if !fx.sample {
        return;
    }
    let daylight = day
        .as_deref()
        .map_or(1., |d| crate::daynight::day_factor(d.0));
    let mut assigned = [None; MACHINE_LIGHT_POOL];
    let mut slot = 0;
    let mut left = PUFFS_PER_SAMPLE;
    let now = time.elapsed_secs();
    for (rank, &owner) in fx.near.iter().enumerate() {
        if slot == MACHINE_LIGHT_POOL && left == 0 {
            break;
        }
        let Ok(m) = machines.get(owner) else {
            continue;
        };
        let Some(parts) = fx.rigs.get(&owner).and_then(|rig| rig.parts.as_ref()) else {
            continue;
        };
        let status = &parts.status;
        if !status.working {
            continue;
        }
        let rotation = facing(m.dir);
        let strength = light_strength(m.kind, status);
        if strength > 0. && slot < MACHINE_LIGHT_POOL {
            let offset = if matches!(
                m.kind,
                MachineKind::Furnace | MachineKind::Burner | MachineKind::Battery
            ) {
                Vec3::new(0.57, 0.51, 0.)
            } else {
                Vec3::Y * 1.035
            };
            assigned[slot] = Some((
                origin(m) + rotation * offset,
                status.signal.tint(),
                strength,
            ));
            slot += 1;
        }
        if left == 0 {
            continue;
        }
        let Some((mut offset, style, interval)) = vent(m.kind, daylight) else {
            continue;
        };
        let phase = (owner.index().index() % 97) as f32 * 0.137;
        let period = if rank >= 24 { interval * 2.8 } else { interval };
        if !crossed(now, phase, period) {
            continue;
        }
        offset.y *= kit.models[&m.kind].height;
        particles.emit(
            style,
            origin(m) + rotation * offset,
            EmitOptions::default()
                .count(1)
                .speed(0.23, 0.68)
                .spread(1.)
                .size_scale(0.52)
                .life_scale(0.68),
        );
        left -= 1;
    }
    for (MachineLight(index), mut transform, mut point) in &mut lights {
        if let Some((position, tint, strength)) = assigned[*index] {
            if transform.translation != position {
                transform.translation = position;
            }
            point.color = tint;
            point.intensity = 1_300. * strength * (1. - daylight * 0.57);
        } else if point.intensity != 0. {
            point.intensity = 0.;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn battery_brightness_and_gauge_follow_bounded_charge() {
        let m = Machine {
            kind: MachineKind::Battery,
            pos: [0; 3],
            dir: 0,
            active: false,
        };
        let status = |charge| {
            activity(
                &m,
                &MachineState::Battery(crate::factory::BatteryState { charge }),
            )
        };
        let (empty, low, high) = (status(0.), status(50.), status(2. * BATTERY_CAPACITY));
        assert_eq!(light_strength(m.kind, &empty), 0.);
        assert!(light_strength(m.kind, &high) > light_strength(m.kind, &low));
        assert_eq!(low.signal, Signal::Hold);
        assert_eq!(high.level, 1.);
    }

    #[test]
    fn solar_glints_need_daylight_and_puffs_are_staggered() {
        assert!(vent(MachineKind::Solar, 0.).is_none());
        assert!(vent(MachineKind::Solar, 1.).is_some());
        assert!(crossed(1.05, 0., 1.));
        assert!(!crossed(1.05, 0.2, 1.));
    }
}
