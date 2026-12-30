//! The part of the flash chip that keeps what players build.

use esp_hal::{
    Blocking,
    flash::{self, ConfigError},
    peripherals::FLASH,
};
use log::warn;
use mc_core::edits::{Failed, Flash, SECTOR_BYTES};

/// Must match the free space in `partitions.csv`.
const START: u32 = 0x29_0000;
const END: u32 = 0x40_0000;
pub const SECTORS: u16 = ((END - START) / SECTOR_BYTES) as u16;

const PAGE_WORDS: usize = 64;

pub struct WorldFlash(flash::Flash<'static, Blocking>);

impl WorldFlash {
    pub fn new(flash: FLASH<'static>) -> Result<Self, ConfigError> {
        flash::Flash::new(flash, flash::Config::default()).map(Self)
    }
}

fn report(error: flash::Error) -> Failed {
    warn!("The world storage failed: {error}");
    Failed::Broken
}

impl Flash for WorldFlash {
    fn read(&mut self, offset: u32, words: &mut [u32]) -> Result<(), Failed> {
        self.0.read(START + offset, words).map_err(report)
    }

    fn write(&mut self, offset: u32, words: &[u32]) -> Result<(), Failed> {
        // Constants are in flash, which cannot be read while it is written.
        let mut buffer = [0; PAGE_WORDS];
        let buffer = &mut buffer[..words.len()];
        buffer.copy_from_slice(words);
        // SAFETY: The programs are stored before `START`.
        unsafe { self.0.write(START + offset, buffer) }.map_err(report)
    }

    fn erase_sector(&mut self, offset: u32) -> Result<(), Failed> {
        let start = START + offset;
        // SAFETY: The programs are stored before `START`.
        unsafe { self.0.erase(start, start + SECTOR_BYTES) }.map_err(report)
    }
}
