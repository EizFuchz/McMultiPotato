//! A file that behaves like the ESP32's flash memory.

use std::{
    fs::{File, OpenOptions},
    io::{self, Read, Seek, SeekFrom, Write},
};

use mc_core::edits::{Failed, Flash, SECTOR_BYTES};

/// The same space as on the ESP32.
pub const SECTORS: u16 = 368;
const BYTES: usize = SECTORS as usize * SECTOR_BYTES as usize;

pub struct FileFlash {
    file: File,
    /// The contents of the file.
    bytes: Vec<u8>,
}

impl FileFlash {
    /// Creates the file if there is none.
    pub fn open(path: &str) -> io::Result<Self> {
        let mut options = OpenOptions::new();
        let mut file = options
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)?;
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;
        if bytes.is_empty() {
            bytes = vec![0xFF; BYTES];
            file.write_all(&bytes)?;
        } else if bytes.len() != BYTES {
            return Err(io::Error::other(format!("{path} is not a world")));
        }
        Ok(Self { file, bytes })
    }

    fn store(&mut self, start: usize, len: usize) -> Result<(), Failed> {
        self.file
            .seek(SeekFrom::Start(start as u64))
            .and_then(|_| self.file.write_all(&self.bytes[start..start + len]))
            .map_err(|_| Failed::Broken)
    }
}

impl Flash for FileFlash {
    fn read(&mut self, offset: u32, words: &mut [u32]) -> Result<(), Failed> {
        let (stored, _) = self.bytes[offset as usize..].as_chunks();
        for (word, bytes) in words.iter_mut().zip(stored) {
            *word = u32::from_le_bytes(*bytes);
        }
        Ok(())
    }

    fn write(&mut self, offset: u32, words: &[u32]) -> Result<(), Failed> {
        let start = offset as usize;
        let bytes = words.iter().flat_map(|word| word.to_le_bytes());
        for (stored, byte) in self.bytes[start..].iter_mut().zip(bytes) {
            *stored &= byte; // writing can only clear bits
        }
        self.store(start, words.len() * 4)
    }

    fn erase_sector(&mut self, offset: u32) -> Result<(), Failed> {
        let (start, len) = (offset as usize, SECTOR_BYTES as usize);
        self.bytes[start..start + len].fill(0xFF);
        self.store(start, len)
    }
}
