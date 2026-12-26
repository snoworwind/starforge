//! STARFORGE 星穹熔炉 — Bevy 移植版 (plugin assembly).
//!
//! 部分数据字段和辅助入口按移植规格完整保留，尚不一定被当前运行路径读取。
#![allow(dead_code)]
// Bevy systems naturally expose their resources and queries as function parameters.
#![allow(clippy::too_many_arguments, clippy::type_complexity)]

mod achievements;
mod app;
mod art;
mod audio;
mod blueprint;
mod camera_fx;
mod char;
mod codex;
mod creatures;
mod cube;
mod data;
mod daynight;
mod ecs_audit;
mod factory;
mod feedback;
mod flow;
mod frontier;
mod frontier_ui;
mod horizon_bridge;
mod horizon_gameplay;
mod horizon_hud;
mod horizon_ops;
mod horizon_rpg;
mod horizon_security;
mod inventory;
mod lod;
mod machine_fx;
mod materials;
mod menu;
mod mesh_shader;
mod minimap;
mod music;
mod network;
mod particles;
mod photo;
mod planet_scale;
mod player;
mod playtest;
mod quests;
mod rendering;
mod rng;
mod save;
mod schedule;
mod screen_fx;
mod space;
mod station;
mod storms;
mod structures;
mod suit;
mod terrain;
mod textures;
mod tutorial;
mod tween;
mod ui;
mod visual;
mod visual_qa;
mod voyage;
mod weather;
mod wildlife;
mod world;

pub use schedule::{
    GameSet, GameState, InGame, creature_mode, ground_mode, ground_scene_mode, in_planet_mode,
    walk_look_mode,
};

fn main() {
    app::run();
}
