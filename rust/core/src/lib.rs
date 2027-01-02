//! Platform-independent Minecraft server logic.
//!
//! Runs on both the ESP32 and a PC. No heap use: every buffer has a fixed size.
//!
//! [`session::Session`] is the entry point: one per connection, fed with received bytes, and asked
//! for bytes to send.

#![no_std]
#![forbid(unsafe_code)]

#[cfg(test)]
extern crate std;

pub use mc_land::{bytes, chunk, deflate, terrain, varint};

mod bears;
pub mod beds;
pub mod blasts;
pub mod blocks;
pub mod boats;
pub mod body;
pub mod book;
pub mod bows;
pub mod cache;
pub mod campfires;
pub mod charms;
pub mod checksum;
pub mod clock;
pub mod clouds;
pub mod commands;
pub mod confetti;
pub mod containers;
pub mod copper;
pub mod crafting;
mod crossbows;
pub mod difficulty;
mod drowned;
pub mod edits;
pub mod effects;
pub mod enchantments;
mod endermen;
pub mod experience;
pub mod extras;
pub mod falling;
pub mod feats;
pub mod fighting;
pub mod fire;
pub mod fishing;
pub mod flowing;
pub mod foxes;
pub mod game;
pub mod gear;
pub mod goats;
pub mod golems;
pub mod growing;
pub mod herds;
mod holders;
pub mod hoppers;
pub mod horses;
pub mod inventory;
pub mod items;
pub mod later;
pub mod leads;
pub mod leaves;
mod locator;
pub mod loose;
mod maces;
pub mod mark;
mod math;
mod meal;
pub mod mining;
pub mod mobs;
pub mod monsters;
pub mod names;
pub mod ornaments;
mod others;
pub mod pets;
pub mod places;
pub mod potions;
mod rabbits;
mod scaffolds;
pub mod session;
pub mod settings;
pub mod shots;
mod sight;
mod signals;
pub mod signs;
pub mod spears;
pub mod swimming;
pub mod tables;
pub mod tnt;
mod trees;
mod tridents;
mod uses;
mod view;
pub mod walking;
pub mod weather;
pub mod whitelist;
mod witches;
pub mod world;

/// Numbers from the official server's data reports. See the `codegen` crate.
pub mod generated {
    pub use mc_land::ids;

    pub mod blocks;
    pub mod clicks;
    pub mod discs;
    pub mod enchantments;
    pub mod feats;
    pub mod items;
    pub mod paintings;
    pub mod potions;
    pub mod recipes;

    /// Every packet of the configuration phase, ready to send.
    pub static CONFIGURATION: &[u8] = include_bytes!("generated/configuration.bin");

    /// The packet with what clients have to know about recipes, ready to send.
    pub static RECIPES: &[u8] = include_bytes!("generated/recipes.bin");
}
