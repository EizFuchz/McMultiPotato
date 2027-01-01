//! Finds the Wi-Fi details and the update key. See [`mc_core::settings`] for how they are stored.
//!
//! Firmware built on a computer with an `sdkconfig` contains them. It uses its own, and stores them
//! so that a published version, which has none, can take over with an update.

use alloc::{boxed::Box, string::String};

use esp_hal::{
    delay::Delay,
    flash::{self, Flash},
    peripherals::FLASH,
};
use log::{error, info, warn};
pub use mc_core::settings::Settings;
use mc_core::settings::{MAX_BYTES, OFFSET};

include!(concat!(env!("OUT_DIR"), "/built_in.rs"));

const SECTOR: u32 = 4096;

/// Returns the settings. Without any, the board can only wait for the installer, so it says so and
/// restarts. If that happens after an update, the bootloader goes back to the version before.
///
/// Needs a heap. Nothing else may use the flash chip yet.
pub fn load(flash: FLASH<'static>) -> Settings<'static> {
    let stored = read(flash);
    // The installer looks for these lines.
    let settings = match (BUILT_IN, stored) {
        (Some(settings), stored) => {
            info!("Settings: built in");
            // The world belongs to the board.
            let seed = stored.map_or(settings.seed, |stored| stored.seed);
            Settings { seed, ..settings }
        }
        (None, Some(settings)) => {
            info!("Settings: stored");
            settings
        }
        (None, None) => {
            error!("Settings: none. Set up the board with multipotato-setup");
            Delay::new().delay_millis(5000);
            esp_hal::system::software_reset()
        }
    };
    if stored != Some(settings) {
        // SAFETY: `read` is done with the flash chip.
        match store(unsafe { FLASH::steal() }, &settings) {
            Ok(()) => info!("The settings were stored"),
            Err(e) => warn!("The settings were not stored: {e}"),
        }
    }
    settings
}

fn read(flash: FLASH<'static>) -> Option<Settings<'static>> {
    let mut flash = Flash::new(flash, flash::Config::default()).ok()?;
    let mut words = Box::new([0u32; MAX_BYTES / 4]);
    flash.read(OFFSET, &mut *words).ok()?;
    let mut bytes = Box::new([0; MAX_BYTES]);
    for (bytes, word) in bytes.as_chunks_mut().0.iter_mut().zip(words.iter()) {
        *bytes = word.to_le_bytes();
    }
    // Kept as long as the board runs, but only if there are any.
    Settings::parse(&*bytes)?;
    Settings::parse(Box::leak(bytes))
}

fn store(flash: FLASH<'static>, settings: &Settings) -> Result<(), &'static str> {
    let mut text = String::new();
    settings.write(&mut text).map_err(|_| "invalid key")?;
    if text.len() > MAX_BYTES {
        return Err("too long");
    }
    let mut words = Box::new([u32::MAX; MAX_BYTES / 4]);
    for (word, bytes) in words.iter_mut().zip(text.as_bytes().chunks(4)) {
        let mut padded = [0xFF; 4];
        padded[..bytes.len()].copy_from_slice(bytes);
        *word = u32::from_le_bytes(padded);
    }
    let mut flash =
        Flash::new(flash, flash::Config::default()).map_err(|_| "unknown flash chip")?;
    // SAFETY: This sector only holds the settings, see `partitions.csv`.
    unsafe {
        flash
            .erase(OFFSET, OFFSET + SECTOR)
            .and_then(|()| flash.write(OFFSET, &*words))
    }
    .map_err(|_| "the flash chip reported an error")
}
