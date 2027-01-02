//! The land as it is before anyone builds on it, and how chunks of it get to clients.
//!
//! This is its own crate because of the ESP32: here, the compiler makes the code fast, and in all
//! of the rest it makes it small. See the profiles in `firmware/Cargo.toml`.

#![no_std]
#![forbid(unsafe_code)]

#[cfg(test)]
extern crate std;

pub mod bytes;
pub mod chunk;
pub mod deflate;
pub mod ids;
mod noise;
mod ores;
pub mod terrain;
pub mod varint;
