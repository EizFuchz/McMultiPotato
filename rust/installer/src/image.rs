//! Reads a firmware file: everything that belongs into the flash chip, made by
//! `espflash save-image --merge`.

use wifi_bench::Result;

pub const BOOTLOADER: usize = 0x1000;
pub const TABLE: usize = 0x8000;
pub const TABLE_BYTES: usize = 0xC00;
/// Tells the bootloader which program to start.
pub const SELECTION: usize = 0xD000;
pub const SELECTION_BYTES: usize = 0x2000;
pub const PROGRAM: usize = 0x1_0000;
/// Where the world is stored, see `storage.rs` in the firmware.
pub const WORLD: usize = 0x29_0000;
pub const FLASH_BYTES: usize = 0x40_0000;

const PROGRAM_START: u8 = 0xE9;
const TABLE_START: [u8; 2] = [0xAA, 0x50];
const DESCRIPTION: usize = PROGRAM + 32;
const DESCRIPTION_START: [u8; 4] = 0xABCD_5432u32.to_le_bytes();

#[derive(Debug)]
pub struct Image {
    bytes: Vec<u8>,
}

impl Image {
    pub fn new(bytes: Vec<u8>) -> Result<Self> {
        let starts_with = |at: usize, start: &[u8]| {
            bytes
                .get(at..)
                .is_some_and(|bytes| bytes.starts_with(start))
        };
        let is_complete = starts_with(BOOTLOADER, &[PROGRAM_START])
            && starts_with(TABLE, &TABLE_START)
            && starts_with(PROGRAM, &[PROGRAM_START])
            && starts_with(DESCRIPTION, &DESCRIPTION_START);
        if !is_complete {
            return Err("this is not a complete McMultiPotato firmware file".into());
        }
        let image = Self { bytes };
        if image.program().len() > image.slot_bytes()? {
            return Err("the program in this file is too large for the board".into());
        }
        Ok(image)
    }

    /// Whether the program can read the settings that the installer writes.
    pub fn supports_settings(&self) -> bool {
        // The firmware looks for this text, so it contains it.
        let text = b"multipotato-settings";
        self.program().windows(text.len()).any(|part| part == text)
    }

    pub fn bootloader(&self) -> &[u8] {
        &self.bytes[BOOTLOADER..TABLE]
    }

    pub fn table(&self) -> &[u8] {
        &self.bytes[TABLE..TABLE + TABLE_BYTES]
    }

    pub fn program(&self) -> &[u8] {
        &self.bytes[PROGRAM..]
    }

    /// The version that the program was built as.
    pub fn version(&self) -> &str {
        let text = &self.bytes[DESCRIPTION + 16..][..32];
        let len = text.iter().position(|&byte| byte == 0).unwrap_or(32);
        str::from_utf8(&text[..len]).unwrap_or("unknown")
    }

    /// The size of the partition that the program goes into.
    fn slot_bytes(&self) -> Result<usize> {
        let number = |entry: &[u8], at: usize| {
            u32::from_le_bytes(entry[at..at + 4].try_into().unwrap()) as usize
        };
        self.table()
            .as_chunks::<32>()
            .0
            .iter()
            .take_while(|entry| entry.starts_with(&TABLE_START))
            .find(|entry| number(&entry[..], 4) == PROGRAM)
            .map(|entry| number(&entry[..], 8))
            .ok_or_else(|| "the file has no partition for the program".into())
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A file with an empty program of `len` bytes.
    pub fn file(len: usize) -> Vec<u8> {
        let mut bytes = vec![0xFF; PROGRAM + len];
        bytes[BOOTLOADER] = PROGRAM_START;
        bytes[TABLE..][..2].copy_from_slice(&TABLE_START);
        bytes[TABLE + 4..][..4].copy_from_slice(&(PROGRAM as u32).to_le_bytes());
        bytes[TABLE + 8..][..4].copy_from_slice(&0x14_0000u32.to_le_bytes());
        bytes[PROGRAM] = PROGRAM_START;
        bytes[DESCRIPTION..][..4].copy_from_slice(&DESCRIPTION_START);
        bytes[DESCRIPTION + 16..][..6].copy_from_slice(b"0.7.0\0");
        bytes
    }

    #[test]
    fn a_complete_file_is_accepted() {
        let image = Image::new(file(0x1000)).unwrap();
        assert_eq!(image.version(), "0.7.0");
        assert_eq!(image.program().len(), 0x1000);
        assert_eq!(image.bootloader().len(), 0x7000);
        assert!(!image.supports_settings());
    }

    #[test]
    fn other_files_are_refused() {
        assert!(Image::new(Vec::new()).is_err());
        assert!(Image::new(file(0x1000)[PROGRAM..].to_vec()).is_err());
        assert!(Image::new(file(0x14_0004)).is_err());
        assert!(Image::new(b"<!DOCTYPE html>".repeat(10_000)).is_err());
    }
}
