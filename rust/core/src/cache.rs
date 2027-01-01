//! Keeps the flash pages that were read last in RAM.
//!
//! Checking one action of a player looks at several blocks, mostly in the same chunk, and each time
//! all the chunk's pages are read.

use crate::edits::{Failed, Flash, PAGE_BYTES, PAGE_WORDS, SECTOR_BYTES};

const PLACES: usize = 32;
const NONE: u32 = u32::MAX;

/// Separate so that it can be placed in static memory.
pub struct Memory {
    pages: [[u32; PAGE_WORDS]; PLACES],
    /// Where in flash the pages are from.
    offsets: [u32; PLACES],
    /// When they were used last. The one that has not been used for longest makes room for a new
    /// one.
    used: [u32; PLACES],
    /// Counts how often a page was used.
    now: u32,
}

impl Memory {
    /// Only zeros, so that firmware doesn't have to contain it. [`Cached::new`] does the rest.
    pub const fn new() -> Self {
        Self {
            pages: [[0; _]; _],
            offsets: [0; _],
            used: [0; _],
            now: 0,
        }
    }

    // These are plain loops, because the compiler turns iterators into slow function calls here.
    fn find(&self, offset: u32) -> Option<usize> {
        let mut place = 0;
        while place < PLACES {
            if self.offsets[place] == offset {
                return Some(place);
            }
            place += 1;
        }
        None
    }

    /// The place that is free, or that has not been used for longest.
    fn oldest(&self) -> usize {
        let (mut oldest, mut most) = (0, 0);
        let mut place = 0;
        while place < PLACES {
            if self.offsets[place] == NONE {
                return place;
            }
            let age = self.now.wrapping_sub(self.used[place]);
            if age > most {
                (oldest, most) = (place, age);
            }
            place += 1;
        }
        oldest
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
        let place = match self.memory.find(offset) {
            Some(place) => place,
            None => {
                let place = self.memory.oldest();
                self.memory.offsets[place] = NONE; // in case this fails halfway
                self.flash.read(offset, &mut self.memory.pages[place])?;
                self.memory.offsets[place] = offset;
                place
            }
        };
        self.memory.now = self.memory.now.wrapping_add(1);
        self.memory.used[place] = self.memory.now;
        words.copy_from_slice(&self.memory.pages[place]);
        Ok(())
    }

    fn write(&mut self, offset: u32, words: &[u32]) -> Result<(), Failed> {
        let start = offset / PAGE_BYTES * PAGE_BYTES;
        let place = self.memory.find(start);
        let result = self.flash.write(offset, words);
        if let Some(place) = place {
            // The page is likely to be needed again soon, so it changes here in the same way.
            let page = &mut self.memory.pages[place];
            let changed = page.iter_mut().skip((offset - start) as usize / 4);
            changed.zip(words).for_each(|(old, new)| *old &= new);
            if result.is_err() {
                self.memory.offsets[place] = NONE; // nobody knows what was written
            }
        }
        result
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
