//! Short material-specific contact layers for the synthesized boot and tool cues.

use bevy::prelude::*;
use rodio::buffer::SamplesBuffer;

use super::{Sfx, unit_gain};
use crate::data::{self, ids};
use crate::music::dsp::{Biquad, NoiseRng};
use crate::particles::FootSurface;
use crate::player::{BreakQueue, Player};
use crate::world::World as VoxelWorld;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Contact {
    Rock,
    Metal,
    Glass,
    Wood,
    Sand,
    Snow,
    Leaf,
    Water,
}

const MATERIALS: [Contact; 8] = [
    Contact::Rock,
    Contact::Metal,
    Contact::Glass,
    Contact::Wood,
    Contact::Sand,
    Contact::Snow,
    Contact::Leaf,
    Contact::Water,
];

#[derive(Clone, Copy, PartialEq)]
enum Gesture {
    Boot,
    Tool,
    Fracture,
}

const GESTURES: [Gesture; 3] = [Gesture::Boot, Gesture::Tool, Gesture::Fracture];
const TAKES: usize = 4;

impl Contact {
    fn from_surface(surface: FootSurface) -> Self {
        match surface {
            FootSurface::Stone => Self::Rock,
            FootSurface::Metal => Self::Metal,
            FootSurface::Alien => Self::Glass,
            FootSurface::Wood => Self::Wood,
            FootSurface::Sand => Self::Sand,
            FootSurface::Snow => Self::Snow,
            FootSurface::Grass => Self::Leaf,
            FootSurface::Water | FootSurface::Lava => Self::Water,
        }
    }

    fn from_id(id: u8) -> Self {
        let block = data::block_by_id(id);
        match id {
            ids::GLASS
            | ids::CRYSTAL
            | ids::AMBER_GLASS
            | ids::REINFORCED_GLASS
            | ids::ICE
            | ids::ICE_PANEL
            | ids::CRYSTAL_LAMP => Self::Glass,
            ids::DIRT | ids::ASH | ids::SALT_BLOCK => Self::Sand,
            _ if block.fancy => Self::Leaf,
            ids::REDMOSS | ids::REDMOSS_BLOCK => Self::Leaf,
            ids::COAL_ORE => Self::Rock,
            ids::METAL
            | ids::GRATING
            | ids::GOLD_BLOCK
            | ids::COPPER_BLOCK
            | ids::TITANIUM_BLOCK
            | ids::RUST
            | ids::RUST_PLATE
            | ids::HABITAT_FLOOR => Self::Metal,
            _ if block.machine.is_some() || block.ore => Self::Metal,
            _ if block.cross => Self::Leaf,
            _ if block.liquid => Self::Water,
            _ => Self::from_surface(FootSurface::from_block_key(block.key)),
        }
    }

    fn tool_pitch(self) -> f32 {
        match self {
            Self::Rock => 0.92,
            Self::Metal => 0.79,
            Self::Glass => 1.25,
            Self::Wood => 1.05,
            Self::Sand | Self::Leaf => 1.13,
            Self::Snow | Self::Water => 0.86,
        }
    }

    /// A filtered scrape plus two inharmonic resonances. The quieter second
    /// burst is the sole releasing, or a few grains falling after impact.
    fn render(self, gesture: Gesture, take: usize) -> SamplesBuffer {
        const RATE: u32 = 32_000;
        let (tone, ring, grit, decay) = match self {
            Self::Rock => (360.0, 0.40, 1_650.0, 0.022),
            Self::Metal => (730.0, 0.72, 3_100.0, 0.050),
            Self::Glass => (1_480.0, 0.68, 4_200.0, 0.056),
            Self::Wood => (196.0, 0.62, 870.0, 0.028),
            Self::Sand => (128.0, 0.08, 2_900.0, 0.041),
            Self::Snow => (165.0, 0.14, 710.0, 0.050),
            Self::Leaf => (280.0, 0.09, 4_100.0, 0.034),
            Self::Water => (440.0, 0.25, 1_150.0, 0.055),
        };
        // One seed per material, gesture and take. Render off the playback
        // path so overlapping contacts only need a shared buffer handle.
        let seed = ((self as u32 * 3 + gesture as u32) * TAKES as u32 + take as u32 + 1)
            .wrapping_mul(0x9E37_79B9);
        let mut rng = NoiseRng::new(seed);
        let (length, pitch, sustain, release_time, scatter) = match gesture {
            Gesture::Boot => (0.19, 0.83, 0.78, 0.075, 0.105),
            Gesture::Tool => (0.21, 1.26, 1.04, 0.029, 0.075),
            Gesture::Fracture => (0.39, 0.95, 1.48, 0.048, 0.29),
        };
        let release_time = release_time + 0.011 * rng.next_bipolar();
        let tone = tone * pitch * (1.0 + 0.055 * rng.next_bipolar());
        let decay = decay * sustain;
        let mut filter = Biquad::band_pass(RATE as f32, grit * pitch, 0.75);
        let frames = (RATE as f32 * length) as usize;
        let mut samples: Vec<f32> = (0..frames)
            .map(|i| {
                let t = i as f32 / RATE as f32;
                let attack = (t * 900.0).min(1.0);
                let env = (-t / decay).exp();
                let scuff = (-(t - release_time).abs() * 75.0).exp();
                let phase = std::f32::consts::TAU * t * tone;
                let resonance =
                    phase.sin() * 0.58 + (phase * 2.71).sin() * 0.27 + (phase * 1.49).sin() * 0.15;
                let release = match gesture {
                    Gesture::Boot => 0.6 * scuff,
                    Gesture::Tool => 0.33 * scuff * (phase * 1.73).sin(),
                    Gesture::Fracture => 0.48 * scuff + 0.28 * (-(t - 0.096).abs() * 62.0).exp(),
                };
                let noise = filter.process(rng.next_bipolar());
                let value = resonance * ring * env
                    + noise * (1.0 - ring) * (env + release)
                    + resonance * ring * release;
                value * attack
            })
            .collect();
        // A handful of independent micro-impacts per sole. Tiny pitch ramps
        // give water a bubble sound and snow a short compressed squeak.
        let (count, hz, bend, duration, gain) = match self {
            Self::Rock => (8, 1_150.0, 0.0, 0.009, 0.14),
            Self::Metal => (2, 2_300.0, 0.0, 0.039, 0.14),
            Self::Glass => (4, 3_700.0, 0.0, 0.025, 0.11),
            Self::Wood => (3, 540.0, -0.12, 0.018, 0.17),
            Self::Sand => (46, 2_400.0, -0.17, 0.005, 0.09),
            Self::Snow => (23, 1_200.0, 0.24, 0.011, 0.1),
            Self::Leaf => (19, 3_100.0, -0.14, 0.008, 0.11),
            Self::Water => (11, 760.0, 0.78, 0.028, 0.14),
        };
        let count = if gesture == Gesture::Fracture {
            count * 3
        } else {
            count
        };
        for _ in 0..count {
            let offset = 0.006 + rng.next01().powi(2) * scatter;
            let start = (offset * RATE as f32) as usize;
            let len = (duration * RATE as f32) as usize;
            let cycles = hz * duration * (1.0 + 0.41 * rng.next_bipolar());
            let level = gain * (1.0 - 0.8 * offset / scatter);
            for (i, sample) in samples[start..start + len].iter_mut().enumerate() {
                let u = i as f32 / len as f32;
                let phase = std::f32::consts::TAU * cycles * u * (1.0 + 0.5 * bend * u);
                let envelope = (u * 12.0).min(1.0) * (1.0 - u).powi(2);
                *sample += phase.sin() * envelope * level;
            }
        }
        for (i, sample) in samples.iter_mut().rev().enumerate() {
            *sample = (*sample * (i as f32 / 180.0).min(1.0)).clamp(-0.94, 0.94);
        }
        SamplesBuffer::new(
            std::num::NonZero::new(1).unwrap(),
            std::num::NonZero::new(RATE).unwrap(),
            samples,
        )
    }
}

#[derive(Asset, TypePath)]
pub(super) struct ContactSound(SamplesBuffer);

impl Decodable for ContactSound {
    type Decoder = SamplesBuffer;

    fn decoder(&self) -> Self::Decoder {
        // SamplesBuffer shares its sample memory via Arc.
        self.0.clone()
    }
}

#[derive(Resource)]
pub struct Contacts([[[Handle<ContactSound>; TAKES]; GESTURES.len()]; MATERIALS.len()]);

pub(super) fn build_contacts(mut commands: Commands, mut assets: ResMut<Assets<ContactSound>>) {
    commands.insert_resource(Contacts::build(&mut assets));
}

#[derive(Default, Resource)]
pub struct BrokenSurface(Option<Contact>);

/// A break changes the voxel to AIR before the playback pass. Snapshot just
/// the first contact (the mixer coalesces simultaneous local break sounds).
pub(super) fn capture_break(
    queue: Option<Res<BreakQueue>>,
    world: Option<Res<VoxelWorld>>,
    mut broken: ResMut<BrokenSurface>,
) {
    broken.0 = queue
        .as_deref()
        .and_then(|q| q.0.first())
        .and_then(|(_, cell, _, _)| {
            world
                .as_deref()
                .map(|w| Contact::from_id(w.get(cell[0], cell[1], cell[2])))
        });
}

pub(super) struct Accent {
    pub clip: Handle<ContactSound>,
    pub speed: f32,
    pub level: f32,
    pub base_pitch: f32,
}

impl Contacts {
    fn build(assets: &mut Assets<ContactSound>) -> Self {
        Self(MATERIALS.map(|m| {
            GESTURES.map(|gesture| {
                std::array::from_fn(|take| assets.add(ContactSound(m.render(gesture, take))))
            })
        }))
    }

    pub(super) fn accent(
        &self,
        sfx: &Sfx,
        clip: &Handle<AudioSource>,
        player: &Player,
        world: Option<&VoxelWorld>,
        broken: &BrokenSurface,
        placed: Option<u8>,
        variation: f32,
    ) -> Option<Accent> {
        let surface = Contact::from_surface(player.surface);
        let (material, speed, level, pitch) = if clip == &sfx.step {
            (surface, 1.0, 0.48, 1.0)
        } else if clip == &sfx.land {
            (surface, 0.73, 0.40, 1.0)
        } else if clip == &sfx.jump {
            (surface, 1.19, 0.22, 1.0)
        } else if clip == &sfx.pulse && player.in_liquid {
            (Contact::Water, 0.82, 0.58, 1.0)
        } else if clip == &sfx.dig {
            let (material, progress) = if let Some(mining) = &player.mining {
                let [x, y, z] = mining.target;
                (
                    Contact::from_id(world?.get(x, y, z)),
                    unit_gain(mining.prog),
                )
            } else {
                (broken.0?, 1.0)
            };
            let rise = 0.94 + 0.19 * progress;
            (material, 1.08 * rise, 0.45, material.tool_pitch() * rise)
        } else if clip == &sfx.break_block {
            // The breaking tool already has a material-specific pitch.
            (broken.0?, 0.87, 0.48, 1.0)
        } else if clip == &sfx.place {
            let material = Contact::from_id(placed?);
            (material, 0.92, 0.38, material.tool_pitch())
        } else {
            return None;
        };
        let gesture = if clip == &sfx.break_block {
            Gesture::Fracture
        } else if clip == &sfx.dig || clip == &sfx.place {
            Gesture::Tool
        } else {
            Gesture::Boot
        };
        let take = usize::from(variation < 0.0) + 2 * usize::from(variation.abs() > 0.65);
        Some(Accent {
            clip: self.0[material as usize][gesture as usize][take].clone(),
            speed: speed * (1.0 + variation * 0.064),
            level,
            base_pitch: pitch * (1.0 + variation * 0.026),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn material_families_and_tool_pitch_are_distinct() {
        assert_eq!(Contact::from_id(ids::FURNACE), Contact::Metal);
        assert_eq!(Contact::from_id(ids::COPPER_ORE), Contact::Metal);
        assert_eq!(Contact::from_id(ids::COAL_ORE), Contact::Rock);
        assert_eq!(Contact::from_id(ids::ICE), Contact::Glass);
        assert_eq!(Contact::from_id(ids::LEAVES), Contact::Leaf);
        assert_eq!(Contact::from_id(ids::WATER), Contact::Water);
        assert!(Contact::Metal.tool_pitch() < Contact::Rock.tool_pitch());
        assert!(Contact::Rock.tool_pitch() < Contact::Glass.tool_pitch());
    }

    #[test]
    fn final_mining_tick_keeps_the_contact_after_the_target_is_cleared() {
        let sfx = Sfx::build(&mut Assets::default(), 1.0);
        let mut assets = Assets::default();
        let contacts = Contacts::build(&mut assets);
        let player = Player::new(data::Difficulty::Normal);
        let broken = BrokenSurface(Some(Contact::Glass));
        let hit = contacts
            .accent(&sfx, &sfx.dig, &player, None, &broken, None, 0.0)
            .unwrap();
        assert_eq!(
            hit.clip,
            contacts.0[Contact::Glass as usize][Gesture::Tool as usize][0]
        );
        assert!(hit.base_pitch > Contact::Glass.tool_pitch());
        let placed = contacts
            .accent(
                &sfx,
                &sfx.place,
                &player,
                None,
                &broken,
                Some(ids::METAL),
                0.0,
            )
            .unwrap();
        assert_eq!(
            placed.clip,
            contacts.0[Contact::Metal as usize][Gesture::Tool as usize][0]
        );
        assert!(
            contacts
                .accent(&sfx, &sfx.click, &player, None, &broken, None, 0.0)
                .is_none()
        );
    }

    #[test]
    fn contact_buffers_are_bounded_deterministic_and_fade_out() {
        for (index, material) in MATERIALS.into_iter().enumerate() {
            assert_eq!(material as usize, index);
            let mut previous = Vec::new();
            for gesture in GESTURES {
                for take in 0..TAKES {
                    let samples = material.render(gesture, take).collect::<Vec<_>>();
                    assert_ne!(samples, previous);
                    assert_eq!(samples, material.render(gesture, take).collect::<Vec<_>>());
                    assert_eq!(samples[0], 0.0);
                    assert_eq!(*samples.last().unwrap(), 0.0);
                    assert!(samples.iter().all(|x| x.is_finite() && x.abs() <= 0.94));
                    assert!(samples.iter().any(|x| x.abs() > 0.05));
                    previous = samples;
                }
            }
        }
    }
}
