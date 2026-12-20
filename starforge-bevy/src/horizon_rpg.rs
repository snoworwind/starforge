//! Wave 5 Track 1: Exosuit Attribute Modifiers, Timed Status Effects & OptiFine Visual Pack.
//!
//! Powered by:
//! - `horizon_world::attributes::{Definition, Instance, Modifier, Observer, Operation}` (`Send + Sync`)
//! - `horizon_world::status_effect::Details` (duration ticks, amplifier, icon/visibility metadata)
//! - `horizon_optifine::color::ColorProperties` (pure-CPU resource-pack tint overrides)

use std::collections::BTreeMap;
use std::path::Path;

use bevy::prelude::*;
use horizon_optifine::color::ColorProperties;
use horizon_world::attributes::{Definition, Instance, Modifier, Observer, Operation};
use horizon_world::status_effect::Details as EffectDetails;

struct NoopObserver;
impl Observer for NoopObserver {
    type Error = std::convert::Infallible;
    fn dirty(&mut self, _attribute: &mut Instance) -> Result<(), Self::Error> {
        Ok(())
    }
}

/// Active timed exosuit status effect backed by `horizon_world::status_effect::Details`.
#[derive(Clone, Debug)]
pub struct ActiveExosuitEffect {
    pub id: String,
    pub label: &'static str,
    pub details: EffectDetails,
    pub color_rgb: u32,
}

/// Send+Sync Bevy resource wrapping Horizon's `attributes::Instance` engine for the player's exosuit.
#[derive(Resource)]
pub struct ExosuitAttributes {
    pub max_hp: Instance,
    pub max_shield: Instance,
    pub max_o2: Instance,
    pub laser_efficiency: Instance,
    pub move_speed: Instance,
    pub resist_heat: Instance,
    pub resist_cold: Instance,
    pub resist_toxic: Instance,
    pub resist_rad: Instance,
    pub resist_storm: Instance,
    pub effects: BTreeMap<String, ActiveExosuitEffect>,
    tick_acc: f32,
    last_equip_hash: u64,
}

impl Default for ExosuitAttributes {
    fn default() -> Self {
        let ranged = |def: f64, lo: f64, hi: f64| {
            Instance::new(
                Definition::ranged(def, lo, hi).unwrap_or_else(|_| Definition::basic(def)),
            )
        };
        Self {
            max_hp: ranged(8.0, 1.0, 1024.0),
            max_shield: ranged(6.0, 0.0, 1024.0),
            max_o2: ranged(100.0, 10.0, 1000.0),
            laser_efficiency: ranged(0.0, 0.0, 0.8),
            move_speed: ranged(1.0, 0.25, 3.0),
            resist_heat: ranged(0.0, 0.0, 0.9),
            resist_cold: ranged(0.0, 0.0, 0.9),
            resist_toxic: ranged(0.0, 0.0, 0.9),
            resist_rad: ranged(0.0, 0.0, 0.9),
            resist_storm: ranged(0.0, 0.0, 0.9),
            effects: BTreeMap::new(),
            tick_acc: 0.0,
            last_equip_hash: 0,
        }
    }
}

impl ExosuitAttributes {
    /// Apply or refresh a timed status effect (duration in 20 Hz ticks, e.g. 60 = 3s).
    pub fn apply_effect(
        &mut self,
        id: &str,
        label: &'static str,
        duration_ticks: i32,
        amplifier: i32,
        color_rgb: u32,
    ) {
        let entry = ActiveExosuitEffect {
            id: id.to_string(),
            label,
            details: EffectDetails {
                duration: duration_ticks,
                amplifier: amplifier.clamp(0, 255),
                ambient: false,
                visible: true,
                show_icon: true,
            },
            color_rgb,
        };
        self.effects.insert(id.to_string(), entry);
        self.apply_effect_modifiers(id, amplifier);
    }

    fn apply_effect_modifiers(&mut self, id: &str, amplifier: i32) {
        let mut obs = NoopObserver;
        let amp = f64::from(amplifier + 1);
        match id {
            "starforge:dash_boost" => {
                if let Ok(m) = Modifier::new(
                    "starforge:effect/dash_boost",
                    0.35 * amp,
                    Operation::AddMultipliedBase,
                ) {
                    let _ = self.move_speed.add_or_update_transient(m, &mut obs);
                }
            }
            "starforge:medkit_regen" => {
                // Healing rate scales by amplifier + 1 inside exosuit_attributes_tick_system
                // without transiently mutating max_hp (prevents HP cap snapback on expiry).
            }
            "starforge:overcharge" => {
                if let Ok(m) = Modifier::new(
                    "starforge:effect/overcharge",
                    0.20 * amp,
                    Operation::AddValue,
                ) {
                    let _ = self.laser_efficiency.add_or_update_transient(m, &mut obs);
                }
            }
            "starforge:hazard_exposure" => {
                if let Ok(m) = Modifier::new(
                    "starforge:effect/hazard_exposure",
                    -0.12 * amp,
                    Operation::AddMultipliedTotal,
                ) {
                    let _ = self.move_speed.add_or_update_transient(m, &mut obs);
                }
            }
            _ => {}
        }
    }

    /// Clear all active timed status effects and their attribute modifiers (on respawn or world exit).
    pub fn clear_effects(&mut self) {
        let ids: Vec<String> = self.effects.keys().cloned().collect();
        self.effects.clear();
        for id in ids {
            self.remove_effect_modifiers(&id);
        }
        self.tick_acc = 0.0;
    }

    fn remove_effect_modifiers(&mut self, id: &str) {
        let mut obs = NoopObserver;
        match id {
            "starforge:dash_boost" => {
                let _ = self
                    .move_speed
                    .remove("starforge:effect/dash_boost", &mut obs);
            }
            "starforge:medkit_regen" => {}
            "starforge:overcharge" => {
                let _ = self
                    .laser_efficiency
                    .remove("starforge:effect/overcharge", &mut obs);
            }
            "starforge:hazard_exposure" => {
                let _ = self
                    .move_speed
                    .remove("starforge:effect/hazard_exposure", &mut obs);
            }
            _ => {}
        }
    }

    /// Sync Starforge equipment slot bonuses into Horizon `Instance` transient modifiers.
    pub fn sync_equipment(&mut self, equip: &crate::player::Equipment) {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        equip.suit.hash(&mut h);
        equip.life_support.hash(&mut h);
        equip.tool.hash(&mut h);
        equip.defense.hash(&mut h);
        let sig = h.finish();
        if sig == self.last_equip_hash {
            return;
        }
        self.last_equip_hash = sig;
        let mut obs = NoopObserver;
        let sync_add = |inst: &mut Instance, mod_id: &str, val: f32, obs: &mut NoopObserver| {
            if val.abs() > 1e-5 {
                if let Ok(m) = Modifier::new(mod_id, f64::from(val), Operation::AddValue) {
                    let _ = inst.add_or_update_transient(m, obs);
                }
            } else {
                let _ = inst.remove(mod_id, obs);
            }
        };
        sync_add(
            &mut self.max_shield,
            "starforge:equip/shield_capacity",
            equip.bonus("shield_capacity"),
            &mut obs,
        );
        sync_add(
            &mut self.max_o2,
            "starforge:equip/o2_capacity",
            equip.bonus("o2_capacity"),
            &mut obs,
        );
        sync_add(
            &mut self.laser_efficiency,
            "starforge:equip/laser_efficiency",
            equip.bonus("laser_efficiency"),
            &mut obs,
        );
        sync_add(
            &mut self.resist_heat,
            "starforge:equip/heat_resist",
            equip.bonus("heat_resist"),
            &mut obs,
        );
        sync_add(
            &mut self.resist_cold,
            "starforge:equip/cold_resist",
            equip.bonus("cold_resist"),
            &mut obs,
        );
        sync_add(
            &mut self.resist_toxic,
            "starforge:equip/toxic_resist",
            equip.bonus("toxic_resist"),
            &mut obs,
        );
        sync_add(
            &mut self.resist_rad,
            "starforge:equip/rad_resist",
            equip.bonus("rad_resist"),
            &mut obs,
        );
        sync_add(
            &mut self.resist_storm,
            "starforge:equip/storm_resist",
            equip.bonus("storm_resist"),
            &mut obs,
        );
    }

    pub fn summary_line(&self) -> String {
        let effs: Vec<String> = self
            .effects
            .values()
            .map(|e| {
                format!(
                    "{}({:.1}s)",
                    e.label,
                    e.details.duration.max(0) as f32 / 20.0
                )
            })
            .collect();
        format!(
            "hp_max={:.1} shield_max={:.1} o2_max={:.0} speed={:.2}x laser=+{:.0}% effects=[{}]",
            self.max_hp.value(),
            self.max_shield.value(),
            self.max_o2.value(),
            self.move_speed.value(),
            self.laser_efficiency.value() * 100.0,
            if effs.is_empty() {
                "none".to_string()
            } else {
                effs.join(", ")
            }
        )
    }
}

/// Optional pure-CPU OptiFine resource-pack color overrides (`horizon_optifine::color::ColorProperties`).
#[derive(Resource)]
pub struct OptifineVisualPack {
    pub colors: ColorProperties,
    pub loaded_overrides: usize,
}

impl Default for OptifineVisualPack {
    fn default() -> Self {
        let colors = ColorProperties::load(Path::new("assets"));
        let loaded_overrides = colors.potions.len()
            + usize::from(colors.fog_nether.is_some())
            + usize::from(colors.fog_end.is_some())
            + usize::from(colors.sky_end.is_some());
        Self {
            colors,
            loaded_overrides,
        }
    }
}

/// Fixed-rate (20 Hz) tick system synchronizing `Player.equipment` and expiring timed status effects.
pub fn exosuit_attributes_tick_system(
    time: Res<Time>,
    mut attrs: ResMut<ExosuitAttributes>,
    mut players: Query<&mut crate::player::Player>,
    rules: Option<Res<crate::horizon_gameplay::StarforgeGameRules>>,
    ui: Option<Res<crate::ui::UiState>>,
    mut expired: Local<Vec<String>>,
) {
    if let Ok(p) = players.single() {
        attrs.sync_equipment(&p.equipment);
    }
    if ui.as_deref().is_some_and(|u| u.locked()) {
        return;
    }
    let dt = time.delta_secs().min(0.25);

    attrs.tick_acc = (attrs.tick_acc + dt).min(0.25);
    let natural_regen = rules
        .as_deref()
        .map(|r| r.bool_rule("natural_health_regeneration"))
        .unwrap_or(true);
    while attrs.tick_acc >= 0.05 {
        attrs.tick_acc -= 0.05;
        expired.clear();
        let mut regen_amp: Option<i32> = None;
        for (id, eff) in &mut attrs.effects {
            if id == "starforge:medkit_regen" {
                regen_amp = Some(eff.details.amplifier);
            }
            if eff.details.duration > 0 {
                eff.details.duration -= 1;
                if eff.details.duration == 0 {
                    expired.push(id.clone());
                }
            }
        }
        for id in expired.drain(..) {
            attrs.effects.remove(&id);
            attrs.remove_effect_modifiers(&id);
        }
        if let Ok(mut p) = players.single_mut()
            && !p.dead
        {
            let cap = attrs.max_hp.value() as f32;
            if let Some(amp) = regen_amp {
                let rate = 0.025 * (amp.max(0) + 1) as f32;
                p.stats.hp = (p.stats.hp + rate).min(cap);
            } else if natural_regen && p.stats.o2 > 50.0 && p.stats.haz > 50.0 && p.stats.hp < cap {
                p.stats.hp = (p.stats.hp + 0.005).min(cap);
            }
        }
    }
}
