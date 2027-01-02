//! Remembers the blocks players changed, directly in flash.
//!
//! The flash is divided into pages of 256 bytes, and each page belongs to one chunk. A change is
//! stored by writing 4 bytes to the next free place in its chunk's newest page, which needs no
//! erasing. RAM only holds lists of which pages belong together, and roughly which heights each of
//! them is about.
//!
//! The pages of a chunk are numbered, and a change in a higher page beats one in a lower page.
//! Copies made to regain space keep to that order, so it does no harm if a power cut leaves both the
//! copy and the original. A change counts once a separate bit has been cleared, which flash does
//! completely or not at all.

use core::ops::{Range, RangeInclusive};

use crate::terrain::MIN_Y;

pub const SECTOR_BYTES: u32 = 4096;
pub(crate) const PAGE_BYTES: u32 = 256;
pub(crate) const PAGE_WORDS: usize = 64;
const PAGES_PER_SECTOR: u16 = 16;
/// The most pages the index has space for: 1.4 MB.
pub const MAX_PAGES: usize = 368 * 16;

/// Words before the changes: X, Z, number, checksum, and two with a bit for each used place.
const HEADER_WORDS: usize = 6;
const USED: usize = 4;
/// Changes per page.
pub const PLACES: usize = PAGE_WORDS - HEADER_WORDS;
const _: () = assert!(PLACES < 64);

const BLANK: u32 = u32::MAX;

/// Positions in a chunk, and the space for block states that this leaves in 32 bits.
const POSITIONS: u32 = 24 * 4096;
const STATES: u32 = u32::MAX / POSITIONS;
/// What a change can be.
const ANY: Range<u32> = 0..POSITIONS * STATES;
const _: () = assert!(crate::generated::ids::BLOCK_STATES <= STATES);

/// The most numbers that [`Edits::store_numbers`] can keep in one chunk.
pub const MAX_NUMBERS: usize = 192;

/// Free pages needed to move what is still in use out of a sector.
const MOVES: u32 = PAGES_PER_SECTOR as u32;
/// Pages of a chunk that are packed into fewer ones at a time.
const BATCH: usize = 16;
/// Pages kept free for that work.
const RESERVE: u32 = MOVES + BATCH as u32;
/// Below this, there should be some work to make space often, so that no change has to wait for it.
const FEW: u32 = 2 * RESERVE;

/// The coordinates of a chunk.
pub type Chunk = (i32, i32);

/// Chunks that store something else than blocks: numbers. They are all listed here, so that no two
/// things ever use the same one. The furthest chunk in the world is about 1.9 million.
pub mod kept {
    use super::Chunk;

    /// The animals of a region, at its coordinates.
    pub const HERDS_X: i32 = 0x2000_0000;
    /// The names and leads of these animals.
    pub const TAGS_X: i32 = 0x3000_0000;
    /// What is in a chest or furnace, by its position.
    pub const CONTENTS_X: i32 = 0x4000_0000;
    /// What hangs on walls or stands around in a region. It has several of these chunks.
    pub const ORNAMENTS_X: i32 = 0x6800_0000;
    /// Players, by their names.
    pub const PLAYERS_X: i32 = i32::MAX;
    /// Ender chests, by the names of the players.
    pub const ENDER_CHESTS_X: i32 = i32::MAX - 1;
    /// Which furnaces burn.
    pub const FURNACES: Chunk = (i32::MAX - 2, 0);
    pub const CLOCK: Chunk = (i32::MAX - 3, 0);
    /// Which campfires have food on them.
    pub const CAMPFIRES: Chunk = (i32::MAX - 4, 0);
    pub const WEATHER: Chunk = (i32::MAX - 5, 0);
    pub const BOATS: Chunk = (i32::MAX - 6, 0);
    /// Items on the ground, some at each number.
    pub const PILE_X: i32 = i32::MAX - 7;
    /// Who can join.
    pub const WHITELIST: Chunk = (i32::MAX - 8, 0);
    /// Where hoppers are.
    pub const HOPPERS: Chunk = (i32::MAX - 9, 0);
    /// What is special about items, some at each number.
    pub const EXTRAS_X: i32 = i32::MAX - 10;
}
type Page = [u32; PAGE_WORDS];

/// Flash memory. Offsets are in bytes, and always multiples of 4.
pub trait Flash {
    fn read(&mut self, offset: u32, words: &mut [u32]) -> Result<(), Failed>;
    /// Can only clear bits. Never crosses a multiple of 256 bytes.
    fn write(&mut self, offset: u32, words: &[u32]) -> Result<(), Failed>;
    /// Sets all bits of a sector.
    fn erase_sector(&mut self, offset: u32) -> Result<(), Failed>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failed {
    /// There is no space left for more changes.
    Full,
    /// The flash chip reported an error.
    Broken,
}

/// What has to be in RAM. It is separate so that it can be placed in static memory.
pub struct Index {
    /// Linked lists of pages. The first [`LISTS`] links start the lists, and the rest continue
    /// after each page. All pages of a chunk are in the same list, the newest first.
    links: [u16; LISTS + MAX_PAGES],
    free: Pages,
    /// Pages in the lists. What is neither free nor live is waste.
    live: Pages,
    /// At which heights a page has changes. Without this, looking up one block would mean reading
    /// all pages of its chunk, and there are dozens where a lot was built.
    bands: [Bands; MAX_PAGES],
}

const LISTS: usize = 1024;
/// A link holds a page number in its lowest bits, and above it 3 bits of the chunk's hash, which
/// save most of the needless comparisons.
const PAGE_BITS: u32 = 13;
const END: u16 = u16::MAX;
const _: () = assert!(MAX_PAGES < (1 << PAGE_BITS) - 1);

impl Index {
    /// Only zeros, so that firmware doesn't have to contain it. [`Edits::open`] does the rest.
    pub const fn new() -> Self {
        Self {
            links: [0; _],
            free: Pages::new(),
            live: Pages::new(),
            bands: [Bands(0); _],
        }
    }
}

impl Default for Index {
    fn default() -> Self {
        Self::new()
    }
}

/// A set of pages.
struct Pages {
    bits: [u32; MAX_PAGES.div_ceil(32)],
    count: u32,
}

impl Pages {
    const fn new() -> Self {
        Self {
            bits: [0; _],
            count: 0,
        }
    }
    fn contains(&self, page: u16) -> bool {
        self.bits[usize::from(page / 32)] >> (page % 32) & 1 != 0
    }
    fn insert(&mut self, page: u16) {
        self.count += u32::from(!self.contains(page));
        self.bits[usize::from(page / 32)] |= 1 << (page % 32);
    }
    fn remove(&mut self, page: u16) {
        self.count -= u32::from(self.contains(page));
        self.bits[usize::from(page / 32)] &= !(1 << (page % 32));
    }
    /// How many pages of a sector are in the set.
    fn in_sector(&self, sector: u16) -> u32 {
        let bits = self.bits[usize::from(sector / 2)] >> (sector % 2 * 16);
        (bits & 0xFFFF).count_ones()
    }
}

/// Heights in a chunk, one bit for each 4 layers. Those that are 32 layers apart share one.
#[derive(Clone, Copy)]
struct Bands(u8);

impl Bands {
    const ALL: Self = Self(u8::MAX);
    /// Turns the number of a position into that of its 4 layers.
    const SHIFT: u32 = 10;

    /// Those of a range of positions, which must not be empty.
    fn of(positions: &Range<u32>) -> Self {
        let first = positions.start >> Self::SHIFT;
        let last = (positions.end - 1) >> Self::SHIFT;
        match last - first {
            more @ 0..7 => Self((((2u32 << more) - 1) as u8).rotate_left(first % 8)),
            _ => Self::ALL,
        }
    }

    /// Those of some changes.
    fn of_changes(words: &[u32]) -> Self {
        Self(words.iter().fold(0, |bands, word| {
            bands | 1 << ((word / STATES) >> Self::SHIFT & 7)
        }))
    }

    /// Adds what is right above and below.
    fn and_beside(self) -> Self {
        Self(self.0 | self.0.rotate_left(1) | self.0.rotate_right(1))
    }

    /// Whether a page with changes at some heights matters for whoever looks for these.
    fn want(self, page: Self) -> bool {
        self.0 & page.0 != 0 || self.0 == u8::MAX // even if it is empty
    }
}

/// Goes through the pages of one chunk, from the newest to the oldest.
struct Walk {
    chunk: Chunk,
    /// Pages without changes at these heights are left out.
    bands: Bands,
    /// The link to follow next.
    next: usize,
    /// The page that was found last.
    words: Page,
}

impl Walk {
    fn new(chunk: Chunk) -> Self {
        Self::at(chunk, Bands::ALL)
    }

    fn at(chunk: Chunk, bands: Bands) -> Self {
        Self {
            chunk,
            bands,
            next: hash(chunk) as usize % LISTS,
            words: [0; _],
        }
    }

    /// The number in the header of the page that was found last.
    fn number(&self) -> u32 {
        self.words[2]
    }
}

/// A page of a chunk.
struct Found {
    page: u16,
    /// The link that leads to it.
    link: usize,
}

/// The changes of several pages, without outdated ones, sorted by position.
struct Batch<const SIZE: usize> {
    words: [u32; SIZE],
    len: usize,
}

impl<const SIZE: usize> Batch<SIZE> {
    const fn new() -> Self {
        Self {
            words: [BLANK; _],
            len: 0,
        }
    }
    fn find(&self, word: u32) -> Result<usize, usize> {
        self.words[..self.len].binary_search_by_key(&(word / STATES), |w| w / STATES)
    }
    /// Adds a change, unless there is a newer one at the same position. The newest come first.
    fn add(&mut self, word: u32) {
        if let Err(i) = self.find(word) {
            self.len += 1;
            // Not with `copy_within`, because the ESP32 moves single bytes for that, which took
            // most of the time.
            let mut next = word;
            for place in &mut self.words[i..self.len] {
                next = core::mem::replace(place, next);
            }
        }
    }
    fn remove(&mut self, word: u32) {
        if let Ok(i) = self.find(word) {
            self.words.copy_within(i + 1..self.len, i);
            self.len -= 1;
        }
    }
    fn pages(&self) -> usize {
        self.len.div_ceil(PLACES)
    }
}

/// The number of a block's position in its chunk, section by section and layer by layer.
pub fn position(x: i32, y: i32, z: i32) -> u32 {
    debug_assert!((MIN_Y..MIN_Y + 384).contains(&y));
    ((y - MIN_Y) as u32) << 8 | (z as u32 & 15) << 4 | x as u32 & 15
}

/// The coordinates that belong to such a number.
pub fn place(chunk: Chunk, position: u32) -> (i32, i32, i32) {
    let [x, z] = [position & 15, position >> 4 & 15].map(|c| c as i32);
    (
        chunk.0 << 4 | x,
        (position >> 8) as i32 + MIN_Y,
        chunk.1 << 4 | z,
    )
}

/// A change as it is stored.
fn change(position: u32, state: u16) -> u32 {
    debug_assert!(position < POSITIONS && u32::from(state) < STATES);
    position * STATES + u32::from(state)
}

fn hash(chunk: Chunk) -> u32 {
    let h = (chunk.0 as u32).wrapping_mul(0x9E37_79B1) ^ (chunk.1 as u32).wrapping_mul(0x85EB_CA77);
    let h = (h ^ h >> 15).wrapping_mul(0xC2B2_AE3D);
    h ^ h >> 16
}

/// What came of an attempt to pack pages.
#[derive(PartialEq, Eq)]
enum Tidied {
    Packed,
    /// It would not save enough.
    NoGain,
    /// Neither these nor older pages would save enough.
    NoGainToTheEnd,
}

/// A link to a page of a chunk with this hash.
fn link_to(page: u16, hash: u32) -> u16 {
    page | (hash >> (32 - (16 - PAGE_BITS)) << PAGE_BITS) as u16
}

fn page_of(link: u16) -> u16 {
    link & ((1 << PAGE_BITS) - 1)
}

/// The link that continues after a page.
fn link_after(page: u16) -> usize {
    LISTS + usize::from(page)
}

fn offset(page: u16) -> u32 {
    u32::from(page) * PAGE_BYTES
}

/// The start of a page: which chunk it belongs to, its number, and a checksum.
///
/// The checksum includes the seed, because changes only make sense in the same world.
fn header(chunk: Chunk, number: u32, seed: u32) -> [u32; 4] {
    let words = [chunk.0 as u32, chunk.1 as u32, number];
    let mut hash = seed ^ 0x9E37_79B9;
    for word in words {
        hash = (hash ^ word).wrapping_mul(0x85EB_CA77);
        hash ^= hash >> 15;
    }
    hash = hash.wrapping_mul(0xC2B2_AE3D);
    [words[0], words[1], number, (hash ^ hash >> 16) | 1] // never all zeros
}

/// The chunk of a page. `None` if it is blank, damaged, or belongs to another world.
fn chunk_of(words: &[u32], seed: u32) -> Option<Chunk> {
    let chunk = (words[0] as i32, words[1] as i32);
    (header(chunk, words[2], seed) == words[..4]).then_some(chunk)
}

/// Calls `act` with the changes on a page as they are stored, the newest first.
fn each_change(page: &Page, mut act: impl FnMut(u32)) {
    find_change(page, &ANY, |word| {
        act(word);
        false
    });
}

/// Goes through those changes on a page that are in a range, the newest first, until `is_it`
/// returns true. Returns whether it did.
///
/// This runs for thousands of changes in some ticks, so it is as plain as possible: comparing is
/// much faster than taking a change apart, and iterators become slow function calls because the
/// compiler is told to save space.
#[inline(always)]
fn find_change(page: &Page, range: &Range<u32>, mut is_it: impl FnMut(u32) -> bool) -> bool {
    let (start, count) = (range.start, range.end - range.start);
    let mut place = PLACES;
    while place > 0 {
        place -= 1;
        let word = page[HEADER_WORDS + place];
        if word.wrapping_sub(start) < count
            && page[USED + place / 32] >> (place % 32) & 1 == 0
            && is_it(word)
        {
            return true;
        }
    }
    false
}

/// The numbers of all positions at some heights.
fn positions(heights: RangeInclusive<i32>) -> Range<u32> {
    let layer = |y: i32| (y.saturating_sub(MIN_Y)).clamp(0, 384) as u32;
    layer(*heights.start()) << 8..layer(heights.end().saturating_add(1)) << 8
}

/// The first place on a page that can take a change.
fn blank_place(page: &Page) -> Option<usize> {
    let used = |i: usize| page[USED + i / 32] >> (i % 32) & 1 == 0;
    // A place that is neither used nor blank was interrupted by a power cut.
    (0..PLACES).find(|&i| !used(i) && page[HEADER_WORDS + i] == BLANK)
}

/// A page with changes.
pub struct Stored(Page);

impl Stored {
    /// The position and the state that are stored in a place, if there is anything.
    pub fn change(&self, place: usize) -> Option<(u32, u16)> {
        let word = self.0[HEADER_WORDS + place];
        let is_used = self.0[USED + place / 32] >> (place % 32) & 1 == 0;
        (is_used && word < POSITIONS * STATES).then_some((word / STATES, (word % STATES) as u16))
    }
}

/// What else is known about the changes on a page.
pub struct Review {
    /// Those that are not outdated, one bit for each.
    pub newest: u64,
    /// What is stored one block higher.
    pub above: [Option<u16>; PLACES],
    pub below: [Option<u16>; PLACES],
}

pub struct Edits<'a, F> {
    flash: F,
    index: &'a mut Index,
    pages: u16,
    seed: u32,
    /// Where to look for the next free page. Going round in circles spreads the wear.
    cursor: u16,
    /// Where to look for the next chunk with outdated changes.
    tidy_cursor: u16,
    /// Steps that [`Edits::tidy_up`] may still do. New pages add some, so it stops when idle.
    steps: u16,
    /// The last chunk that got a new page, and how many of its pages were looked at since then.
    grown: Option<(Chunk, usize)>,
    /// The page and the place of the last change that was stored.
    pub last: (u16, usize),
    /// Counts the pages that were read, for work that has to stop after some.
    pub reads: u32,
}

impl<'a, F: Flash> Edits<'a, F> {
    /// Finds everything that is stored. `index` must be new, and `sectors` at least 4.
    pub fn open(flash: F, sectors: u16, seed: u32, index: &'a mut Index) -> Result<Self, Failed> {
        index.links.fill(END);
        let mut edits = Self {
            flash,
            index,
            pages: (sectors * PAGES_PER_SECTOR).min(MAX_PAGES as u16),
            seed,
            cursor: 0,
            tidy_cursor: 0,
            steps: 0,
            grown: None,
            last: (0, 0),
            reads: 0,
        };
        for page in 0..edits.pages {
            let mut words = [0; HEADER_WORDS];
            edits.flash.read(offset(page), &mut words)?;
            if words == [BLANK; HEADER_WORDS] {
                edits.index.free.insert(page);
            } else if let Some(chunk) = chunk_of(&words, seed) {
                let mut walk = Walk::new(chunk);
                let mut link = walk.next;
                while let Some(other) = edits.next(&mut walk)? {
                    link = other.link;
                    if walk.number() <= words[2] {
                        break;
                    }
                    link = link_after(other.page);
                }
                let mut bands = 0;
                each_change(&edits.read(page)?, |word| {
                    bands |= Bands::of_changes(&[word]).0
                });
                edits.index.bands[usize::from(page)] = Bands(bands);
                edits.insert(page, link, chunk);
                edits.cursor = page;
            }
        }
        Ok(edits)
    }

    /// How many pages are in use, and how many there are.
    pub fn usage(&self) -> (u32, u32) {
        (self.index.live.count, self.pages.into())
    }

    /// The state of a block, if it was changed.
    pub fn get(&mut self, x: i32, y: i32, z: i32) -> Result<Option<u16>, Failed> {
        let wanted = position(x, y, z);
        let mut walk = Walk::at((x >> 4, z >> 4), Bands::of(&(wanted..wanted + 1)));
        let range = wanted * STATES..(wanted + 1) * STATES;
        let mut state = None;
        while self.next(&mut walk)?.is_some() {
            let found = find_change(&walk.words, &range, |word| {
                state = Some((word - range.start) as u16);
                true
            });
            if found {
                break;
            }
        }
        Ok(state)
    }

    /// The chunk that a page belongs to, if it is in use.
    pub fn owner(&mut self, page: u16) -> Result<Option<Chunk>, Failed> {
        if !self.index.live.contains(page) {
            return Ok(None);
        }
        self.reads = self.reads.wrapping_add(1);
        let mut words = [0; HEADER_WORDS];
        self.flash.read(offset(page), &mut words)?;
        Ok(Some((words[0] as i32, words[1] as i32)))
    }

    /// Everything that is stored on a page.
    pub fn page(&mut self, page: u16) -> Result<Stored, Failed> {
        self.read(page).map(Stored)
    }

    /// Looks up everything about the changes on a page at once, which takes far less time than one
    /// after the other.
    pub fn review(&mut self, chunk: Chunk, page: u16, stored: &Stored) -> Result<Review, Failed> {
        const LAYER: u32 = 256 * STATES;
        const NONE: usize = 0xFF;
        let hash = |position: u32| ((position ^ position >> 8) & 0xFF) as usize;
        // The places with the same hash, as lists that start in `first`.
        let mut first = [NONE as u8; 256];
        let mut next = [NONE as u8; PLACES];
        let (mut lowest, mut highest) = (u32::MAX, 0);
        for (place, next) in next.iter_mut().enumerate() {
            if let Some((position, _)) = stored.change(place) {
                *next = core::mem::replace(&mut first[hash(position)], place as u8);
                (lowest, highest) = (lowest.min(position), highest.max(position));
            }
        }
        // Calls `found` with all places that have the position of a change.
        let places = |word: u32, found: &mut dyn FnMut(usize)| {
            let position = word / STATES;
            let mut place = usize::from(first[hash(position)]);
            while place != NONE {
                if stored.0[HEADER_WORDS + place].wrapping_sub(position * STATES) < STATES {
                    found(place);
                }
                place = next[place].into();
            }
        };

        let mut review = Review {
            newest: 0,
            above: [None; _],
            below: [None; _],
        };
        let mut found = 0u64;
        let own = self.index.bands[usize::from(page)];
        let mut walk = Walk::at(chunk, own.and_beside());
        // Everything that is not right above, below or at one of the changes.
        let near = lowest.saturating_mul(STATES).saturating_sub(LAYER)
            ..((highest + 1) * STATES + LAYER).min(ANY.end);
        while let Some(other) = self.next(&mut walk)? {
            find_change(&walk.words, &near, |word| {
                let state = Some((word % STATES) as u16);
                // If the page has several at the same position, the newest comes first.
                let mut is_first = other.page == page;
                places(word, &mut |i| {
                    let is_new = found >> i & 1 == 0;
                    if is_first && is_new && stored.0[HEADER_WORDS + i] == word {
                        review.newest |= 1 << i;
                    }
                    is_first = false;
                    found |= 1 << i;
                });
                places(word.wrapping_sub(LAYER), &mut |i| {
                    review.above[i] = review.above[i].or(state);
                });
                places(word + LAYER, &mut |i| {
                    review.below[i] = review.below[i].or(state);
                });
                false
            });
        }
        Ok(review)
    }

    /// Goes through the changes in a chunk like [`Edits::for_each_at`], but stops after the page
    /// with a change for which `is_wanted` returns true. Returns whether there was one.
    pub fn search(
        &mut self,
        chunk: Chunk,
        heights: RangeInclusive<i32>,
        mut is_wanted: impl FnMut(u32, u16) -> bool,
    ) -> Result<bool, Failed> {
        self.look_through(chunk, positions(heights), &mut is_wanted)
    }

    /// Goes through the changes in a range of positions, up to the end of the page with the first
    /// one for which `is_wanted` returns true. This exists only once, because the compiler would
    /// make a copy for each caller otherwise.
    #[inline(never)]
    fn look_through(
        &mut self,
        chunk: Chunk,
        positions: Range<u32>,
        is_wanted: &mut dyn FnMut(u32, u16) -> bool,
    ) -> Result<bool, Failed> {
        if positions.is_empty() {
            return Ok(false);
        }
        let mut walk = Walk::at(chunk, Bands::of(&positions));
        let range = positions.start * STATES..positions.end * STATES;
        while self.next(&mut walk)?.is_some() {
            let mut found = false;
            find_change(&walk.words, &range, |word| {
                found |= is_wanted(word / STATES, (word % STATES) as u16);
                false
            });
            if found {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Calls `found` with the position and state of every change in a chunk, the newest first.
    /// Only the first one for each position counts.
    pub fn for_each(&mut self, chunk: Chunk, found: impl FnMut(u32, u16)) -> Result<(), Failed> {
        self.for_each_at(chunk, MIN_Y..=MIN_Y + 383, found)
    }

    /// The same for the changes at some heights. That takes far less time than all of them.
    pub fn for_each_at(
        &mut self,
        chunk: Chunk,
        heights: RangeInclusive<i32>,
        mut found: impl FnMut(u32, u16),
    ) -> Result<(), Failed> {
        let mut found = |position, state| {
            found(position, state);
            false
        };
        self.look_through(chunk, positions(heights), &mut found)?;
        Ok(())
    }

    /// Stores a change. It survives a power cut from the moment this returns.
    pub fn set(&mut self, x: i32, y: i32, z: i32, state: u16) -> Result<(), Failed> {
        self.set_at((x >> 4, z >> 4), position(x, y, z), state)
    }

    /// The same for the number of a position in a chunk, see [`position`].
    pub fn set_at(&mut self, chunk: Chunk, position: u32, state: u16) -> Result<(), Failed> {
        self.put(chunk, &[change(position, state)])
    }

    /// Stores several changes, in one go as far as they fit on the same page.
    fn put(&mut self, chunk: Chunk, mut words: &[u32]) -> Result<(), Failed> {
        while !words.is_empty() {
            let mut walk = Walk::new(chunk);
            let space = self.next(&mut walk)?.and_then(|newest| {
                let place = blank_place(&walk.words)?;
                let blank = |word: &&u32| **word == BLANK;
                let places = walk.words[HEADER_WORDS + place..].iter();
                Some((newest.page, place, places.take_while(blank).count()))
            });
            let (page, place, space) = match space {
                Some(space) => space,
                None => (self.add_page(chunk)?, 0, PLACES),
            };
            let (now, later) = words.split_at(words.len().min(space));
            let at = |word: usize| offset(page) + word as u32 * 4;
            self.index.bands[usize::from(page)].0 |= Bands::of_changes(now).0;
            self.flash.write(at(HEADER_WORDS + place), now)?;
            // Only now do the changes count.
            let used = !(((1u64 << now.len()) - 1) << place);
            let used = [used as u32, (used >> 32) as u32];
            match place / 32 == (place + now.len() - 1) / 32 {
                true => {
                    let half = place / 32;
                    self.flash.write(at(USED + half), &used[half..=half])?;
                }
                false => self.flash.write(at(USED), &used)?,
            }
            self.last = (page, place + now.len() - 1);
            words = later;
        }
        Ok(())
    }

    /// Starts a new page for a chunk.
    fn add_page(&mut self, chunk: Chunk) -> Result<u16, Failed> {
        let page = self.allocate()?;
        self.steps = (self.steps + 32).min(1024);
        // Making space can move the chunk's pages, so look at them only now.
        let mut walk = Walk::new(chunk);
        let newest = self.next(&mut walk)?;
        let number = newest.map_or(0, |_| walk.number() + 1);
        self.index.free.remove(page);
        let header = header(chunk, number, self.seed);
        self.flash.write(offset(page), &header)?;
        self.index.bands[usize::from(page)] = Bands(0);
        self.insert(page, Walk::new(chunk).next, chunk);
        self.grown.get_or_insert((chunk, 0));
        Ok(page)
    }

    /// Stores the states of many positions in a chunk, with as few steps as possible.
    pub fn set_all(
        &mut self,
        chunk: Chunk,
        states: impl Iterator<Item = (u32, u16)>,
    ) -> Result<(), Failed> {
        let mut words = [0; 32];
        let mut count = 0;
        for (position, state) in states {
            words[count] = change(position, state);
            count += 1;
            if count == words.len() {
                self.put(chunk, &words)?;
                count = 0;
            }
        }
        self.put(chunk, &words[..count])
    }

    /// Reads the numbers at the start of a chunk that is far outside the world and stores something
    /// else than blocks. What was never stored is 0.
    pub fn load_numbers(&mut self, chunk: Chunk, numbers: &mut [u16]) -> Result<(), Failed> {
        let mut known = [0u32; MAX_NUMBERS / 32];
        numbers.fill(0);
        // The newest come first.
        self.for_each(chunk, |i, number| {
            let i = i as usize;
            if let (Some(slot), Some(known)) = (numbers.get_mut(i), known.get_mut(i / 32))
                && *known >> (i % 32) & 1 == 0
            {
                *known |= 1 << (i % 32);
                *slot = number;
            }
        })
    }

    /// Stores numbers in such a chunk, from the one at `first` on. Costs nothing for those that are
    /// known already.
    pub fn store_numbers(
        &mut self,
        chunk: Chunk,
        first: usize,
        numbers: &[u16],
    ) -> Result<(), Failed> {
        let mut old = [0; MAX_NUMBERS];
        self.load_numbers(chunk, &mut old)?;
        let all = (first..).zip(numbers.iter().zip(&old[first..]));
        let new = all.filter(|(_, (number, old))| number != old);
        self.set_all(chunk, new.map(|(i, (&number, _))| (i as u32, number)))
    }

    /// Stores 0 as one of these numbers. Needs less of the stack than anything else that changes them.
    pub fn clear_number(&mut self, chunk: Chunk, i: usize) -> Result<(), Failed> {
        self.put(chunk, &[change(i as u32, 0)])
    }

    /// Forgets everything about such a chunk.
    pub fn forget(&mut self, chunk: Chunk) -> Result<(), Failed> {
        loop {
            // The oldest first, so that nothing outdated comes back if the power goes out.
            let mut walk = Walk::new(chunk);
            let mut oldest = None;
            while let Some(found) = self.next(&mut walk)? {
                oldest = Some((found.page, found.link));
            }
            match oldest {
                Some((page, link)) => self.discard(page, link)?,
                None => return Ok(()),
            }
        }
    }

    /// Makes some space for later changes if there is little left, and otherwise packs chunks that
    /// change a lot. Call this now and then while nothing else is going on. It can take as long as
    /// erasing a sector.
    pub fn tidy_up(&mut self) -> Result<(), Failed> {
        if self.steps > 0 && (self.index.free.count <= 2 * FEW || self.has_little_waste()) {
            self.steps -= 1;
            self.make_space()?;
        } else if let Some((chunk, start)) = self.grown {
            // Every lookup reads all pages of a chunk, so they should not be full of outdated
            // changes. Only saving half of them is worth the wear.
            self.grown = match self.tidy(chunk, |i, _| i == start, 2)? {
                Tidied::Packed => Some((chunk, start)),
                Tidied::NoGain => Some((chunk, start + BATCH)),
                Tidied::NoGainToTheEnd => None,
            };
        }
        Ok(())
    }

    /// Erasing works best with a lot of waste, because then less has to be moved.
    fn has_little_waste(&self) -> bool {
        let unused = u32::from(self.pages) - self.index.live.count;
        unused < u32::from(self.pages) / 12
    }

    fn read(&mut self, page: u16) -> Result<Page, Failed> {
        self.reads = self.reads.wrapping_add(1);
        let mut words = [0; PAGE_WORDS];
        self.flash.read(offset(page), &mut words)?;
        Ok(words)
    }

    /// Reads the next page into the walk itself, because copying it takes a while.
    fn next(&mut self, walk: &mut Walk) -> Result<Option<Found>, Failed> {
        let hash = hash(walk.chunk);
        loop {
            let link = walk.next;
            let target = self.index.links[link];
            if target == END {
                return Ok(None);
            }
            let page = page_of(target);
            walk.next = link_after(page);
            if target == link_to(page, hash) && walk.bands.want(self.index.bands[usize::from(page)])
            {
                self.reads = self.reads.wrapping_add(1);
                self.flash.read(offset(page), &mut walk.words)?;
                if chunk_of(&walk.words, self.seed) == Some(walk.chunk) {
                    return Ok(Some(Found { page, link }));
                }
            }
        }
    }

    /// Adds a page to a list, between `link` and what it leads to.
    fn insert(&mut self, page: u16, link: usize, chunk: Chunk) {
        self.index.links[link_after(page)] = self.index.links[link];
        self.index.links[link] = link_to(page, hash(chunk));
        self.index.live.insert(page);
    }

    /// Takes the page that `link` leads to out of its list, and marks it as waste.
    fn discard(&mut self, page: u16, link: usize) -> Result<(), Failed> {
        debug_assert_eq!(page_of(self.index.links[link]), page);
        self.index.links[link] = self.index.links[link_after(page)];
        self.index.live.remove(page);
        // Without its header, the page can't come back damaged from an interrupted erase.
        self.flash.write(offset(page), &[0; HEADER_WORDS])
    }

    /// Finds a blank page.
    ///
    /// This happens deep inside of other work, where not much memory is left on the stack. So if
    /// [`Self::tidy_up`] has not kept enough pages free, it only does what needs little of it.
    fn allocate(&mut self) -> Result<u16, Failed> {
        while self.index.free.count <= RESERVE {
            if !self.reclaim()? {
                self.steps = self.steps.max(PAGES_PER_SECTOR);
                return Err(Failed::Full);
            }
        }
        self.next_free()
    }

    /// Whether there is so little space that [`Self::tidy_up`] should be called more often.
    pub fn is_short(&self) -> bool {
        self.steps > 0 && self.index.free.count <= FEW
    }

    /// Does one step to get more free pages. Returns whether there was anything to do.
    fn make_space(&mut self) -> Result<bool, Failed> {
        // Tidying uses up to a batch of free pages before it pays off.
        let enough = self.index.free.count > RESERVE + BATCH as u32;
        if enough && self.has_little_waste() && self.tidy_some(2)? {
            return Ok(true);
        }
        Ok(self.reclaim()? || self.tidy_some(16)?)
    }

    fn next_free(&mut self) -> Result<u16, Failed> {
        for _ in 0..self.pages {
            self.cursor = (self.cursor + 1) % self.pages;
            let page = self.cursor;
            if !self.index.free.contains(page) {
                continue;
            }
            if self.read(page)? == [BLANK; PAGE_WORDS] {
                return Ok(page);
            }
            self.index.free.remove(page); // damaged by a power cut
        }
        Err(Failed::Full)
    }

    /// Erases the sector with the most waste, after moving its live pages elsewhere.
    ///
    /// Returns whether that made space.
    fn reclaim(&mut self) -> Result<bool, Failed> {
        let sectors = self.pages / PAGES_PER_SECTOR;
        let waste = |index: &Index, sector| {
            16 - index.free.in_sector(sector) - index.live.in_sector(sector)
        };
        // Preferring sectors behind the cursor spreads the wear.
        let start = self.cursor / PAGES_PER_SECTOR;
        let best = (0..sectors)
            .map(|i| (start + sectors - i) % sectors)
            .max_by_key(|&sector| waste(self.index, sector));
        let sector = match best {
            Some(sector) if waste(self.index, sector) > 0 => sector,
            _ => return Ok(false),
        };
        let pages = sector * PAGES_PER_SECTOR..(sector + 1) * PAGES_PER_SECTOR;
        for page in pages.clone() {
            self.index.free.remove(page); // so that nothing is moved into this sector
        }
        for page in pages.clone() {
            if self.index.live.contains(page) {
                self.relocate(page)?;
            }
        }
        self.flash.erase_sector(offset(pages.start))?;
        pages.for_each(|page| self.index.free.insert(page));
        Ok(true)
    }

    /// Copies a page to a new place, without outdated changes.
    fn relocate(&mut self, page: u16) -> Result<(), Failed> {
        let words = self.read(page)?;
        let Some(chunk) = chunk_of(&words, self.seed) else {
            return Err(Failed::Broken); // it was fine before
        };
        let mut batch = Batch::<PLACES>::new();
        each_change(&words, |word| batch.add(word));
        let mut walk = Walk::new(chunk);
        let mut is_newest = true;
        while let Some(found) = self.next(&mut walk)? {
            if found.page != page {
                each_change(&walk.words, |word| batch.remove(word));
                is_newest = false;
                continue;
            }
            let mut link = found.link;
            if batch.len > 0 {
                // The newest page may get more changes, so its copy has to beat the original.
                let number = walk.number() + u32::from(is_newest);
                link =
                    link_after(self.write_page(chunk, number, &batch.words[..batch.len], link)?);
            }
            return self.discard(page, link);
        }
        Err(Failed::Broken)
    }

    /// Writes changes to a new page, and adds it to a list at `link`. Returns the page.
    fn write_page(
        &mut self,
        chunk: Chunk,
        number: u32,
        changes: &[u32],
        link: usize,
    ) -> Result<u16, Failed> {
        let page = self.next_free()?;
        self.index.free.remove(page);
        let mut words = [BLANK; PAGE_WORDS];
        words[..4].copy_from_slice(&header(chunk, number, self.seed));
        words[HEADER_WORDS..][..changes.len()].copy_from_slice(changes);
        self.flash.write(offset(page), &words)?;
        // Only now do the changes count.
        let used = !((1u64 << changes.len()) - 1);
        let used = [used as u32, (used >> 32) as u32];
        self.flash.write(offset(page) + USED as u32 * 4, &used)?;
        self.index.bands[usize::from(page)] = Bands::of_changes(changes);
        self.insert(page, link, chunk);
        Ok(page)
    }

    /// Looks for a chunk that needs fewer pages without its outdated changes.
    ///
    /// Only looks at a few, because this takes long. The next call goes on from there.
    fn tidy_some(&mut self, mut tries: usize) -> Result<bool, Failed> {
        for _ in 0..self.pages {
            self.tidy_cursor = (self.tidy_cursor + 1) % self.pages;
            let page = self.tidy_cursor;
            if !self.index.live.contains(page) {
                continue;
            }
            let words = self.read(page)?;
            if words[2] == 0 {
                continue; // the first page, so there may not be another
            }
            if let Some(chunk) = chunk_of(&words, self.seed) {
                if self.tidy(chunk, |_, first| first == page, 1)? == Tidied::Packed {
                    return Ok(true);
                }
                tries -= 1;
                if tries == 0 {
                    break;
                }
            }
        }
        Ok(false)
    }

    /// Packs neighbouring pages of a chunk into fewer ones, but never the newest page.
    ///
    /// If there are too many, `starts_at` chooses the first one by its place in the list or its
    /// number, and older ones follow. Does nothing unless there are `factor` times fewer afterwards.
    #[inline(never)]
    fn tidy(
        &mut self,
        chunk: Chunk,
        starts_at: impl Fn(usize, u16) -> bool,
        factor: usize,
    ) -> Result<Tidied, Failed> {
        let mut pages = [END; BATCH]; // the oldest comes last
        let (mut start, mut count) = (0, 0);
        let mut no_gain = Tidied::NoGainToTheEnd;
        let mut walk = Walk::new(chunk);
        self.next(&mut walk)?;
        while let Some(found) = self.next(&mut walk)? {
            if count == BATCH {
                if starts_at(start, pages[0]) {
                    no_gain = Tidied::NoGain;
                    break;
                }
                pages.rotate_left(1);
                start += 1;
                count -= 1;
            }
            pages[count] = found.page;
            count += 1;
        }
        let pages = &pages[..count];

        let mut batch = Batch::<{ BATCH * PLACES }>::new();
        for &page in pages {
            each_change(&self.read(page)?, |word| batch.add(word));
        }
        // What newer pages have replaced is outdated too.
        let mut walk = Walk::new(chunk);
        let first = loop {
            match self.next(&mut walk)? {
                Some(found) if pages.first() == Some(&found.page) => break found,
                Some(_) => each_change(&walk.words, |word| batch.remove(word)),
                None => return Ok(no_gain),
            }
        };
        let needed = batch.pages();
        let gains = needed < count && needed * factor <= count;
        if !gains || self.index.free.count < needed as u32 + MOVES {
            return Ok(no_gain);
        }

        // The copies are all at different positions, so one number is enough. It beats all the
        // originals except for the first, which has nothing that contradicts the copies.
        for part in batch.words[..batch.len].chunks(PLACES) {
            self.write_page(chunk, walk.number(), part, first.link)?;
        }
        let mut link = first.link;
        while self.index.links[link] != END {
            let page = page_of(self.index.links[link]);
            if pages.contains(&page) {
                self.discard(page, link)?;
            } else {
                link = link_after(page);
            }
        }
        Ok(Tidied::Packed)
    }
}
