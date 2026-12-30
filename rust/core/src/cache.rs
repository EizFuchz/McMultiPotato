//! Keeps the flash pages that were read last in RAM.
//!
//! Checking one action of a player looks at several blocks, mostly in the same chunk, and each time
//! all the chunk's pages are read.

use crate::edits::{Failed, Flash, PAGE_BYTES, PAGE_WORDS, SECTOR_BYTES};

/// Every page can only be in one place, so a chunk with more pages than this still benefits.
const PLACES: usize = 32;
const NONE: u32 = u32::MAX;

/// Separate so that it can be placed in static memory.
pub struct Memory {
    pages: [[u32; PAGE_WORDS]; PLACES],
    /// Where in flash the pages are from.
    offsets: [u32; PLACES],
}

impl Memory {
    pub const fn new() -> Self {
        Self {
            pages: [[0; _]; _],
            offsets: [NONE; _],
        }
    }
}

impl Default for Memory {
    fn default() -> Self {
        Self::new()
    }
}

/// Flash memory that is faster when the same pages are read again. All changes have to go through
/// it.
pub struct Cached<'a, F> {
    flash: F,
    memory: &'a mut Memory,
}

fn place(offset: u32) -> usize {
    (offset / PAGE_BYTES) as usize % PLACES
}

impl<'a, F: Flash> Cached<'a, F> {
    pub fn new(flash: F, memory: &'a mut Memory) -> Self {
        memory.offsets = [NONE; _];
        Self { flash, memory }
    }
}

impl<F: Flash> Flash for Cached<'_, F> {
    fn read(&mut self, offset: u32, words: &mut [u32]) -> Result<(), Failed> {
        if words.len() != PAGE_WORDS || !offset.is_multiple_of(PAGE_BYTES) {
            return self.flash.read(offset, words);
        }
        let place = place(offset);
        let page = &mut self.memory.pages[place];
        if self.memory.offsets[place] != offset {
            self.memory.offsets[place] = NONE; // in case this fails halfway
            self.flash.read(offset, page)?;
            self.memory.offsets[place] = offset;
        }
        words.copy_from_slice(page);
        Ok(())
    }

    fn write(&mut self, offset: u32, words: &[u32]) -> Result<(), Failed> {
        let page = offset / PAGE_BYTES * PAGE_BYTES;
        if self.memory.offsets[place(page)] == page {
            self.memory.offsets[place(page)] = NONE;
        }
        self.flash.write(offset, words)
    }

    fn erase_sector(&mut self, offset: u32) -> Result<(), Failed> {
        for page in &mut self.memory.offsets {
            if *page / SECTOR_BYTES == offset / SECTOR_BYTES {
                *page = NONE;
            }
        }
        self.flash.erase_sector(offset)
    }
}
