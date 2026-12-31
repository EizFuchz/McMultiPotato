//! ESP32 support code shared by the firmware programs.

#![no_std]

extern crate alloc;

pub mod chunks;
pub mod flash_speed;
pub mod names;
pub mod restart;
pub mod settings;
pub mod status;
pub mod storage;
pub mod update;
pub mod wifi;
