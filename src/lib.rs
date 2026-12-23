//! Grave Engine: a small 2D material-simulation engine.
//!
//! Everything (materials, scenes) is plain text, so people and AI agents can
//! both read and write it.

pub mod backdrop;
pub mod animation;
pub mod camera;
pub mod edit;
pub mod headless;
pub mod import;
pub mod input;
pub mod light;
pub mod look;
pub mod notes;
pub mod physics;
pub mod sim;
pub mod sound;
pub mod template;
pub mod rules;
pub mod game;
pub mod game_ui;
pub mod trigger;
pub mod weather;
pub mod material;
pub mod render;
pub mod scene;
pub mod levelgen;
pub mod endless;
pub mod world;

pub use material::{MatId, Material, Materials, State};
pub use sim::Sim;
pub use world::World;

pub mod asset;
pub mod assemblies;
pub mod building;
pub mod test_bay;
pub mod layers;

pub mod profile;
pub mod overhead;

pub mod pump;

pub mod mission;

/// Surface drilling, material resistance and persistent fracture marks.
pub mod mining;

/// Mined-cell inventory, workshops and material tools.
pub mod supplies;

/// Territorial material creatures and their shared native art.
pub mod creatures;

/// Shared hand attachments and cave presentation.
pub mod tool_pose;
pub mod cave_ui;

/// Backups and all-or-nothing writes for the owner's files.
pub mod safe_save;

/// Helper threads shared by everything that splits work between cores.
pub mod workers;
