//! Support code for the boards, shared by the firmware programs.

#![no_std]

extern crate alloc;

pub mod chunks;
#[cfg(feature = "esp32")]
pub mod flash_speed;
#[cfg(feature = "esp32")]
pub mod light;
pub mod names;
pub mod restart;
pub mod settings;
pub mod status;
pub mod storage;
pub mod update;
pub mod wifi;
