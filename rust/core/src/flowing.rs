//! Water and lava that flow.
//!
//! Every block of water that changes makes the ones around it look again a moment later, until
//! nothing changes any more. Looking up blocks one after the other is slow, and storing them too.
//! So the server works on one small area of the world at a time: it notes there what matters for
//! water and lava, lets everything flow that is due, and stores all changes at once.

use crate::{
    blocks::{Block, Blocks, Direction, Pos, Property, flags, is_wet, open_sides},
    bytes::Put,
    edits::{Chunk, Failed, Flash, PLACES},
    falling::hardened,
    game::{Game, show},
    generated::ids::{block::*, packet::play::clientbound},
    growing::is_near,
    mining::Breaker,
    terrain::MIN_Y,
    world::{World, store},
};
use Direction::*;

/// Blocks of water and lava that can wait at once, and the chunks they can be in.
const WAITING: usize = 384;
const CHUNKS: usize = 32;
/// How much [`effort`](World::effort) there may be per tick, about 15 ms on the ESP32.
const EFFORT: u32 = 1300;
/// How much of it is needed for one block, to look for the shortest way down, and to store and
/// show what has changed.
const BLOCK: u32 = 5;
const WAY: u32 = 20;
const STORE: u32 = 350;
/// The same for the search after forgotten ones.
const SEARCH: u32 = 128;

/// The water and lava that will be looked at soon.
pub struct Flow {
    /// The ones that came first are at the front.
    waiting: [Entry; WAITING],
    count: usize,
    /// The chunks they are in.
    chunks: [Chunk; CHUNKS],
    /// Whether none can have been forgotten. When there were too many or the server started again,
    /// it has to search for them.
    is_complete: bool,
    /// The page of the storage where the search goes on.
    searched: Option<u16>,
}

/// The place inside a chunk, in 17 bits, then what flows there and the number of the chunk. The
/// upper 8 bits are the tick when it is due.
#[derive(Clone, Copy)]
struct Entry(u32);

impl Entry {
    const PLACE_BITS: u32 = 24;
    /// Ticks are only noted modulo this.
    const TICKS: u32 = 1 << (32 - Self::PLACE_BITS);

    fn new(at: Pos, fluid: Fluid, chunk: usize) -> Self {
        let y = (at.y - MIN_Y) as u32;
        let place = (at.x & 15) as u32 | ((at.z & 15) as u32) << 4 | y << 8;
        Self(place | u32::from(fluid.number()) << 17 | (chunk as u32) << 19)
    }

    fn is_same_place(self, other: Self) -> bool {
        (self.0 ^ other.0) << (32 - Self::PLACE_BITS) == 0
    }

    fn chunk(self) -> usize {
        (self.0 >> 19) as usize % CHUNKS
    }

    fn number(self) -> u8 {
        (self.0 >> 17 & 3) as u8
    }

    fn due_at(self, tick: u32) -> Self {
        Self(self.0 | (tick % Self::TICKS) << Self::PLACE_BITS)
    }

    fn is_due(self, now: u32) -> bool {
        let ahead = (self.0 >> Self::PLACE_BITS).wrapping_sub(now) % Self::TICKS;
        ahead == 0 || ahead > Self::TICKS / 2
    }
}

impl Default for Flow {
    fn default() -> Self {
        Self::new()
    }
}

impl Flow {
    pub const fn new() -> Self {
        Self {
            waiting: [Entry(0); _],
            count: 0,
            chunks: [(0, 0); _],
            is_complete: false,
            searched: None,
        }
    }

    /// Whether nothing waits and nothing is forgotten.
    pub fn is_idle(&self) -> bool {
        self.count == 0 && self.is_complete && self.searched.is_none()
    }

    /// The number of a chunk. It gets one if it has none and there is one left.
    fn number_of(&mut self, chunk: Chunk) -> Option<usize> {
        let waiting = &self.waiting[..self.count];
        let used = (waiting.iter()).fold(0u32, |used, entry| used | 1 << entry.chunk());
        let is_used = |i: usize| used >> i & 1 == 1;
        let known = (0..CHUNKS).find(|&i| is_used(i) && self.chunks[i] == chunk);
        let number = known.or_else(|| (0..CHUNKS).find(|&i| !is_used(i)))?;
        self.chunks[number] = chunk;
        Some(number)
    }

    /// Lets a fluid go on after a while. If it waits already, that doesn't change.
    fn add(&mut self, at: Pos, fluid: Fluid, now: u32) {
        let number = self.number_of((at.x >> 4, at.z >> 4));
        let Some(number) = number.filter(|_| self.count < WAITING) else {
            self.is_complete = false;
            return;
        };
        let new = Entry::new(at, fluid, number);
        let mut waiting = self.waiting[..self.count].iter();
        if !waiting.any(|entry| entry.is_same_place(new)) {
            self.waiting[self.count] = new.due_at(now.wrapping_add(fluid.kind.delay()));
            self.count += 1;
        }
    }

    fn position(&self, entry: Entry) -> Pos {
        let (x, z) = self.chunks[entry.chunk()];
        let part = |from: u32, bits: u32| (entry.0 >> from & ((1 << bits) - 1)) as i32;
        Pos {
            x: x << 4 | part(0, 4),
            y: part(8, 9) + MIN_Y,
            z: z << 4 | part(4, 4),
        }
    }

    /// Takes out the first one that is due and that `fits`, and what flowed there.
    fn take(&mut self, now: u32, fits: impl Fn(Pos) -> bool) -> Option<(Pos, u8)> {
        let mut waiting = self.waiting[..self.count].iter();
        let fits = |entry: &Entry| entry.is_due(now) && fits(self.position(*entry));
        let found = waiting.position(fits)?;
        let entry = self.waiting[found];
        self.waiting.copy_within(found + 1..self.count, found);
        self.count -= 1;
        Some((self.position(entry), entry.number()))
    }
}

/// What a block means for water and lava, in one byte. The numbers up to 31 are the levels of
/// water and lava, as in their block states.
mod cell {
    /// The other levels of lava come after this one.
    pub const LAVA: u8 = 16;
    /// Only the generated world has something here, and nobody has looked yet.
    pub const UNKNOWN: u8 = 32;
    pub const OPEN: u8 = 33;
    /// Water and lava take its place.
    pub const WASHED: u8 = 34;
    /// The same, but it doesn't let anything through to the block below.
    pub const WASHED_CARPET: u8 = 35;
    /// Nothing gets in.
    pub const WALL: u8 = 36;
    /// The same, and water can become a new source on it.
    pub const SOLID: u8 = 37;
    /// Water turns it into concrete.
    pub const POWDER: u8 = 38;
    pub const STONE: u8 = 39;
    pub const COBBLESTONE: u8 = 40;
    pub const OBSIDIAN: u8 = 41;
    /// Blocks that can be full of water. The lower 6 bits are the sides that are open.
    pub const FLOODED: u8 = 64;
    pub const HOLLOW: u8 = 128;
    pub const SOLID_HOLLOW: u8 = 192;
}

const LAVA_END: u16 = LAVA + 16;

/// What a block means here.
pub(crate) fn is_fluid(state: u16) -> bool {
    Fluid::of(cell_of(state)).is_some()
}

fn cell_of(state: u16) -> u8 {
    // The most common ones come first, because the table of all blocks is in slow memory.
    match state {
        AIR => return cell::OPEN,
        WATER..LAVA => return (state - WATER) as u8,
        LAVA..LAVA_END => return cell::LAVA + (state - LAVA) as u8,
        _ => {}
    }
    let block = Block::of(state);
    let is_solid = block.has(flags::SOLID);
    match block.default {
        CAVE_AIR | VOID_AIR => cell::OPEN,
        SEAGRASS | TALL_SEAGRASS | KELP | KELP_PLANT | BUBBLE_COLUMN => 0,
        _ => match block.get(state, Property::Waterlogged) {
            Some(0) => cell::FLOODED | open_sides(state),
            Some(_) if is_solid => cell::SOLID_HOLLOW | open_sides(state),
            Some(_) => cell::HOLLOW | open_sides(state),
            None if block.has(flags::WASHED) && block.has(flags::SEALED_BELOW) => {
                cell::WASHED_CARPET
            }
            None if block.has(flags::WASHED) => cell::WASHED,
            None if hardened(state).is_some() => cell::POWDER,
            None if is_solid => cell::SOLID,
            None => cell::WALL,
        },
    }
}

/// The block that water and lava leave in a place.
fn state_of(cell: u8) -> Option<u16> {
    Some(match cell {
        0..cell::LAVA => WATER + u16::from(cell),
        cell::LAVA..cell::UNKNOWN => LAVA + u16::from(cell - cell::LAVA),
        cell::UNKNOWN => return None,
        cell::OPEN => AIR,
        cell::STONE => STONE,
        cell::COBBLESTONE => COBBLESTONE,
        cell::OBSIDIAN => OBSIDIAN,
        _ => return None,
    })
}

/// The part of the world where water and lava are flowing.
///
/// Every place has its fixed cell, which others share that are 32 blocks away. So when the area
/// moves, most of what is known stays.
pub struct Area {
    corner: Pos,
    /// The chunks whose stored changes were read, one bit for each.
    read: u16,
    cells: [u8; Self::CELLS],
    /// What has changed since it was stored the last time.
    changed: Marks,
    /// Those of them that weren't air, water or lava before.
    broken: Marks,
}

impl Area {
    const SIZE: [i32; 3] = [32, 4, 32];
    const CELLS: usize = 32 * 4 * 32;
    /// How far water looks around, to the sides, down and up.
    const REACH: [i32; 3] = [5, 2, 1];

    /// It still has to [`forget`](Self::forget) what the zeros mean.
    pub const fn new() -> Self {
        Self {
            corner: Pos { x: 0, y: 0, z: 0 },
            read: 0,
            cells: [0; _],
            changed: Marks::NONE,
            broken: Marks::NONE,
        }
    }

    #[inline]
    fn index(&self, at: Pos) -> Option<usize> {
        let from = self.corner;
        let inside = |i: usize, offset: i32| (0..Self::SIZE[i]).contains(&offset);
        (inside(0, at.x - from.x) && inside(1, at.y - from.y) && inside(2, at.z - from.z))
            .then_some(Self::cell_index(at))
    }

    /// Where a place is, if it is in the area.
    fn cell_index(at: Pos) -> usize {
        ((at.y & 3) << 10 | (at.z & 31) << 5 | at.x & 31) as usize
    }

    fn at(&self, index: usize) -> Pos {
        let i = index as i32;
        let from = self.corner;
        Pos {
            x: from.x + (((i & 31) - from.x) & 31),
            y: from.y + (((i >> 10) - from.y) & 3),
            z: from.z + (((i >> 5 & 31) - from.z) & 31),
        }
    }

    /// Whether everything is in there that water in this place can look at.
    fn covers(&self, at: Pos) -> bool {
        let [side, down, up] = Self::REACH;
        let is_inside = |x, y, z| {
            let (x, y, z) = (at.x + x, at.y + y, at.z + z);
            self.index(Pos { x, y, z }).is_some()
        };
        is_inside(-side, -down, -side) && is_inside(side, up, side)
    }

    /// Moves it so that this place is in the middle.
    fn move_to(&mut self, middle: Pos) {
        let corner = Pos {
            x: middle.x - Self::SIZE[0] / 2,
            y: middle.y - Self::REACH[1],
            z: middle.z - Self::SIZE[2] / 2,
        };
        let old = core::mem::replace(&mut self.corner, corner);
        self.read = 0;
        for i in 0..Self::CELLS {
            let at = self.at(i);
            let was_inside = (0..Self::SIZE[0]).contains(&(at.x - old.x))
                && (0..Self::SIZE[1]).contains(&(at.y - old.y))
                && (0..Self::SIZE[2]).contains(&(at.z - old.z));
            if !was_inside {
                self.cells[i] = cell::UNKNOWN;
            }
        }
    }

    /// The bit of the chunk that a place is in.
    fn bit(&self, at: Pos) -> u16 {
        let x = (at.x >> 4) - (self.corner.x >> 4);
        let z = (at.z >> 4) - (self.corner.z >> 4);
        1 << (x * 3 + z)
    }

    /// Notes that a block has changed.
    pub fn note(&mut self, at: Pos, state: u16) {
        if let Some(i) = self.index(at) {
            self.cells[i] = cell_of(state);
        }
    }

    /// Forgets everything that is known about the world.
    pub(crate) fn forget(&mut self) {
        self.cells.fill(cell::UNKNOWN);
        self.read = 0;
    }

    /// The new blocks in marked places, if they are water, lava or what became of them.
    fn blocks(&self, marks: &Marks) -> impl Iterator<Item = (Pos, u16)> {
        (marks.iter()).filter_map(|i| Some((self.at(i), state_of(self.cells[i])?)))
    }

    /// The chunks in which something has changed.
    fn chunks(&self) -> impl Iterator<Item = Chunk> + use<> {
        let places = self.changed.iter().map(|i| self.at(i));
        let bits = places.fold(0, |bits, at| bits | self.bit(at));
        let (x, z) = (self.corner.x >> 4, self.corner.z >> 4);
        let numbers = (0..9).filter(move |i| bits >> i & 1 == 1);
        numbers.map(move |i| (x + i / 3, z + i % 3))
    }
}

impl Default for Area {
    fn default() -> Self {
        Self::new()
    }
}

/// One bit for each place in the area.
#[derive(Clone)]
struct Marks([u32; Area::CELLS / 32]);

impl Marks {
    const NONE: Self = Self([0; _]);

    fn set(&mut self, i: usize) {
        self.0[i / 32] |= 1 << (i % 32);
    }

    fn iter(&self) -> impl Iterator<Item = usize> {
        let words = self.0.iter().enumerate().filter(|(_, bits)| **bits != 0);
        words.flat_map(|(i, &bits)| {
            (0..32)
                .filter(move |k| bits >> k & 1 == 1)
                .map(move |k| i * 32 + k)
        })
    }
}

/// Remembers what the last block meant, because the next one is often the same.
struct Last(u16, u8);

impl Last {
    const NONE: Self = Self(AIR, cell::OPEN);

    fn cell_of(&mut self, state: u16) -> u8 {
        if state != self.0 {
            *self = Self(state, cell_of(state));
        }
        self.1
    }
}

impl<F: Flash> World<'_, F> {
    #[inline]
    fn cell(&mut self, at: Pos) -> u8 {
        let Some(i) = self.area.index(at).filter(|_| at.is_in_world()) else {
            return cell::WALL;
        };
        match self.area.cells[i] {
            cell::UNKNOWN => {
                self.look_up(at);
                self.area.cells[i]
            }
            known => known,
        }
    }

    /// The same for a place that is known to be in the area and in the world.
    #[inline]
    fn cell_inside(&mut self, at: Pos) -> u8 {
        match self.area.cells[Area::cell_index(at)] {
            cell::UNKNOWN => self.cell(at),
            known => known,
        }
    }

    /// Finds out what is in a place of the area, and above and below it.
    #[inline(never)]
    fn look_up(&mut self, at: Pos) {
        let mut last = Last::NONE;
        let bit = self.area.bit(at);
        if self.area.read & bit == 0 {
            self.area.read |= bit;
            let chunk = (at.x >> 4, at.z >> 4);
            let area = &mut self.area;
            // The newest changes come first. If they can't be read, it looks as if there were none.
            let heights = area.corner.y..=area.corner.y + Area::SIZE[1] - 1;
            let _ = self.edits.for_each_at(chunk, heights, |position, state| {
                if let Some(i) = area.index(crate::world::pos_of(chunk, position))
                    && area.cells[i] == cell::UNKNOWN
                {
                    area.cells[i] = last.cell_of(state);
                }
            });
        }
        let place = |y| Pos { y, ..at };
        let from = self.area.corner.y;
        let mut pillar = None;
        for y in from..from + Area::SIZE[1] {
            if let Some(i) = self.area.index(place(y))
                && self.area.cells[i] == cell::UNKNOWN
            {
                let pillar = pillar.get_or_insert_with(|| {
                    self.columns = self.columns.wrapping_add(crate::world::PILLAR);
                    self.terrain.pillar(at.x, at.z)
                });
                self.area.cells[i] = last.cell_of(pillar.block(y));
            }
        }
    }

    /// Stores what has changed in the area.
    fn store_area(&mut self) -> Result<(), Failed> {
        self.columns = self.columns.wrapping_add(STORE);
        let area = &self.area;
        let stored = store(&mut self.edits, &mut self.recent, area.chunks(), || {
            area.blocks(&area.changed)
        });
        let blocks = area.blocks(&area.changed);
        blocks.for_each(|(at, state)| self.ground.note(at, state));
        if stored.is_err() {
            self.area.forget();
        }
        stored
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Water,
    Lava,
}

impl Kind {
    /// Ticks until it goes on.
    fn delay(self) -> u32 {
        match self {
            Self::Water => 5,
            Self::Lava => 30,
        }
    }

    /// How much less there is with every block.
    fn loss(self) -> u8 {
        match self {
            Self::Water => 1,
            Self::Lava => 2,
        }
    }

    /// How far it looks for a way down.
    fn sight(self) -> i32 {
        match self {
            Self::Water => 4,
            Self::Lava => 2,
        }
    }

    fn cell(self, level: u8) -> u8 {
        match self {
            Self::Water => level,
            Self::Lava => cell::LAVA + level,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Fluid {
    kind: Kind,
    /// 0 is a source, 1 to 7 get lower and lower, and from 8 on it falls.
    level: u8,
}

impl Fluid {
    const SOURCE: u8 = 0;
    const FALLING: u8 = 8;

    fn of(cell: u8) -> Option<Self> {
        let (kind, level) = match cell {
            0..cell::LAVA => (Kind::Water, cell),
            cell::LAVA..cell::UNKNOWN => (Kind::Lava, cell - cell::LAVA),
            cell::FLOODED..cell::HOLLOW => (Kind::Water, Self::SOURCE),
            _ => return None,
        };
        Some(Self { kind, level })
    }

    /// Sources and what comes out of them count as different things, which wait separately.
    fn number(self) -> u8 {
        self.kind as u8 * 2 + u8::from(self.is_source())
    }

    fn is_source(self) -> bool {
        self.level == Self::SOURCE
    }

    fn amount(self) -> u8 {
        match self.level {
            1..Self::FALLING => 8 - self.level,
            _ => 8,
        }
    }
}

fn is_source_of(cell: u8, kind: Kind) -> bool {
    Fluid::of(cell).is_some_and(|fluid| fluid.kind == kind && fluid.is_source())
}

fn is_open(cell: u8, side: Direction) -> bool {
    match cell {
        0..=cell::WASHED => true,
        cell::WASHED_CARPET => side != Down,
        cell::FLOODED.. => cell >> side as u8 & 1 == 1,
        _ => false,
    }
}

/// Whether anything gets from one block to the next one in this direction.
fn passes(from: u8, to: u8, direction: Direction) -> bool {
    is_open(from, direction) && is_open(to, direction.opposite())
}

/// Whether a fluid could flow on to the next block, apart from what that is.
fn may_pass(from: u8, to: u8, side: Direction, kind: Kind) -> bool {
    let holds = matches!(to, 0..=cell::WASHED_CARPET | cell::FLOODED..);
    holds && !is_source_of(to, kind) && passes(from, to, side)
}

/// Whether a fluid can fall down from one block into the one below.
fn is_hole(own: u8, below: u8, kind: Kind) -> bool {
    let is_same = Fluid::of(below).is_some_and(|fluid| fluid.kind == kind);
    passes(own, below, Down) && (is_same || takes(below, kind, None))
}

/// Whether a block can hold this. Only a source gets into slabs, fences and the like.
fn takes(cell: u8, kind: Kind, level: Option<u8>) -> bool {
    match cell {
        0..=cell::WASHED_CARPET => true,
        cell::HOLLOW.. => kind == Kind::Water && level == Some(Fluid::SOURCE),
        _ => false,
    }
}

/// Everything that flows in the area in one tick.
struct Wave<'w, 'a, F> {
    world: &'w mut World<'a, F>,
    flow: &'w mut Flow,
    now: u32,
    /// Where water and lava met.
    hisses: Option<Pos>,
}

// The order matters for the shape that is left when something flows away, so it is always the same
// as in the original game.
const SIDES: [Direction; 4] = [North, South, West, East];
const AROUND: [Direction; 6] = [West, East, Down, Up, North, South];

impl<F: Flash> Wave<'_, '_, F> {
    /// Lets water or lava go on.
    fn go_on(&mut self, (at, number): (Pos, u8)) {
        self.world.columns = self.world.columns.wrapping_add(BLOCK);
        let cell = self.world.cell(at);
        let Some(mut fluid) = Fluid::of(cell).filter(|fluid| fluid.number() == number) else {
            return;
        };
        if !fluid.is_source() {
            let Some(level) = self.level_at(at, fluid.kind) else {
                return self.put(at, cell::OPEN);
            };
            if level != fluid.level {
                fluid.level = level;
                self.put(at, fluid.kind.cell(level));
                if self.world.cell(at) != fluid.kind.cell(level) {
                    return; // it has turned into stone
                }
            }
        }
        self.spread(at, fluid);
    }

    /// The level that water or lava gets in a place from its neighbours.
    fn level_at(&mut self, at: Pos, kind: Kind) -> Option<u8> {
        let own = self.world.cell(at);
        let (mut most, mut sources) = (0, 0);
        for side in SIDES {
            let other = self.world.cell(at.next(side));
            if let Some(fluid) = Fluid::of(other)
                && fluid.kind == kind
                && passes(own, other, side)
            {
                sources += u32::from(fluid.is_source());
                most = most.max(fluid.amount());
            }
        }
        if sources >= 2 && kind == Kind::Water {
            let below = self.world.cell(at.next(Down));
            let is_solid = matches!(
                below,
                cell::SOLID..=cell::OBSIDIAN | cell::SOLID_HOLLOW..
            );
            if is_solid || is_source_of(below, kind) {
                return Some(Fluid::SOURCE);
            }
        }
        let above = self.world.cell(at.next(Up));
        if Fluid::of(above).is_some_and(|fluid| fluid.kind == kind) && passes(own, above, Up) {
            return Some(Fluid::FALLING);
        }
        let amount = most.saturating_sub(kind.loss());
        (amount > 0).then(|| 8 - amount)
    }

    fn spread(&mut self, at: Pos, fluid: Fluid) {
        let own = self.world.cell(at);
        let below = at.next(Down);
        let under = self.world.cell(below);
        if may_pass(own, under, Down, fluid.kind) {
            let level = self.level_at(below, fluid.kind);
            let gives_way = match Fluid::of(under) {
                None => true,
                Some(other) if other.kind == Kind::Water => fluid.kind != Kind::Water,
                Some(other) => is_high(other) && fluid.kind == Kind::Water,
            };
            if gives_way && takes(under, fluid.kind, level) {
                self.flow_to(below, Down, fluid.kind, level);
                let around = SIDES.map(|side| self.world.cell(at.next(side)));
                let is_full = |&&cell: &&u8| is_source_of(cell, fluid.kind);
                if around.iter().filter(is_full).count() >= 3 {
                    self.spread_to_sides(at, fluid);
                }
                return;
            }
        }
        if fluid.is_source() || !is_hole(own, under, fluid.kind) {
            self.spread_to_sides(at, fluid);
        }
    }

    fn spread_to_sides(&mut self, at: Pos, fluid: Fluid) {
        let is_falling = fluid.level >= Fluid::FALLING;
        if !is_falling && fluid.amount() <= fluid.kind.loss() {
            return;
        }
        let kind = fluid.kind;
        let own = self.world.cell(at);
        let mut ways: [Option<(Direction, Option<u8>)>; 4] = [None; 4];
        let mut sides = 0;
        for (i, side) in SIDES.into_iter().enumerate() {
            let next = at.next(side);
            let other = self.world.cell(next);
            if !may_pass(own, other, side, kind) {
                continue;
            }
            let level = self.level_at(next, kind);
            if !takes(other, kind, level) {
                continue;
            }
            sides |= 1 << i;
            let gives_way = match Fluid::of(other) {
                None => true,
                Some(other) => other.kind == Kind::Lava && is_high(other) && kind == Kind::Water,
            };
            if gives_way {
                ways[i] = Some((side, level));
            }
        }
        if ways.iter().all(Option::is_none) {
            return;
        }
        // Only the shortest ways down count.
        let shortest = self.shortest_ways(at, sides, kind);
        for (i, way) in ways.into_iter().enumerate() {
            if let Some((side, level)) = way
                && shortest >> i & 1 == 1
            {
                self.flow_to(at.next(side), side, kind, level);
            }
        }
    }

    /// Of some of the four [`SIDES`], one bit for each, those with the shortest way to a hole. All
    /// of them if there is none that is near enough.
    ///
    /// This looks at every place around only once, the nearest ones first, and notes from which
    /// sides it can be reached.
    fn shortest_ways(&mut self, from: Pos, sides: u8, kind: Kind) -> u8 {
        const REACH: i32 = Area::REACH[0];
        /// Longer than needed, because that makes it faster.
        const ROW: usize = 16;
        const ROWS: usize = 2 * REACH as usize + 1;
        const MIDDLE: usize = REACH as usize * (ROW + 1);
        /// The places that are up to 5 blocks away.
        const PLACES: usize = (2 * REACH * (REACH + 1)) as usize;
        /// The ways to the places beside one, in the order of `SIDES`.
        const STEPS: [isize; 4] = [-(ROW as isize), ROW as isize, -1, 1];
        /// The lower four bits are for the sides, and the upper ones for the distance.
        const DISTANCE: u8 = 1 << 4;

        if sides.count_ones() < 2 {
            return sides;
        }
        self.world.columns = self.world.columns.wrapping_add(WAY);
        let mut seen = [0u8; ROW * ROWS];
        let mut places = [0u8; PLACES];
        let (mut start, mut end) = (0, 0);
        seen[MIDDLE] = DISTANCE;
        for (i, step) in STEPS.into_iter().enumerate() {
            if sides >> i & 1 == 1 {
                let place = MIDDLE.wrapping_add_signed(step);
                seen[place] = DISTANCE | 1 << i;
                places[end] = place as u8;
                end += 1;
            }
        }
        let pos = |place: usize, y| Pos {
            x: from.x + (place % ROW) as i32 - REACH,
            y,
            z: from.z + (place / ROW) as i32 - REACH,
        };
        let below = from.y - 1;
        for distance in 1..=kind.sight() as u8 + 1 {
            // These are all at this distance, and all ways to them are known.
            let here = start..end;
            start = end;
            let mut found = 0;
            for i in here.clone() {
                let place = usize::from(places[i]);
                let own = self.world.cell_inside(pos(place, from.y));
                let under = match below < MIN_Y {
                    true => cell::WALL,
                    false => self.world.cell_inside(pos(place, below)),
                };
                if is_hole(own, under, kind) {
                    found |= seen[place] % DISTANCE;
                }
            }
            if found != 0 {
                return found;
            }
            if i32::from(distance) > kind.sight() {
                break;
            }
            for i in here {
                let place = usize::from(places[i]);
                let own = self.world.cell_inside(pos(place, from.y));
                for (side, step) in SIDES.into_iter().zip(STEPS) {
                    let next = place.wrapping_add_signed(step);
                    if seen[next] == 0 {
                        let other = self.world.cell_inside(pos(next, from.y));
                        if may_pass(own, other, side, kind) && takes(other, kind, None) {
                            seen[next] = (distance + 1) * DISTANCE;
                            places[end] = next as u8;
                            end += 1;
                        }
                    }
                    if seen[next] / DISTANCE == distance + 1 {
                        seen[next] |= seen[place] % DISTANCE;
                    }
                }
            }
        }
        sides
    }

    fn flow_to(&mut self, at: Pos, side: Direction, kind: Kind, level: Option<u8>) {
        let old = self.world.cell(at);
        let meets_water = Fluid::of(old).is_some_and(|fluid| fluid.kind == Kind::Water);
        if side == Down && kind == Kind::Lava && meets_water {
            self.hisses = Some(at);
            if old < cell::LAVA {
                self.put(at, cell::STONE);
            }
            return;
        }
        match level {
            _ if old >= cell::HOLLOW => self.put(at, cell::FLOODED | old & 0x3F),
            Some(level) => {
                if kind == Kind::Lava && !matches!(old, 0..=cell::OPEN) {
                    self.hisses = Some(at);
                }
                self.put(at, kind.cell(level));
            }
            None => self.put(at, cell::OPEN),
        }
    }

    /// Changes a block, and lets the water and lava around it look again.
    fn put(&mut self, at: Pos, cell: u8) {
        self.set(at, cell);
        self.react(at);
        for side in AROUND {
            let next = at.next(side);
            if side != Up {
                self.react(next);
            }
            if cell < cell::LAVA && side != Up && self.world.cell(next) == cell::POWDER {
                self.set(next, cell::SOLID);
            }
        }
        for next in [at].into_iter().chain(AROUND.map(|side| at.next(side))) {
            if let Some(fluid) = Fluid::of(self.world.cell(next)) {
                self.flow.add(next, fluid, self.now);
            }
        }
    }

    /// Turns lava into stone if there is water beside or above it.
    fn react(&mut self, at: Pos) {
        let cell = self.world.cell(at);
        if !(cell::LAVA..cell::UNKNOWN).contains(&cell) {
            return;
        }
        let mut around = [Up, North, South, West, East].map(|side| self.world.cell(at.next(side)));
        let is_water = |cell: &mut u8| Fluid::of(*cell).is_some_and(|f| f.kind == Kind::Water);
        if around.iter_mut().any(is_water) {
            let new = match cell {
                cell::LAVA => cell::OBSIDIAN,
                _ => cell::COBBLESTONE,
            };
            self.set(at, new);
            self.hisses = Some(at);
        }
    }

    fn set(&mut self, at: Pos, cell: u8) {
        let old = self.world.cell(at);
        let Some(i) = self.world.area.index(at).filter(|_| at.is_in_world()) else {
            return;
        };
        self.world.area.changed.set(i);
        if old > cell::OPEN {
            self.world.area.broken.set(i);
        }
        self.world.area.cells[i] = cell;
    }
}

/// Whether there is so much of it that water can take its place.
fn is_high(fluid: Fluid) -> bool {
    fluid.amount() >= 4
}

impl<F: Flash> Game<'_, F> {
    /// Lets everything flow that is due.
    #[inline(never)]
    pub fn flow(&mut self) -> Result<(), Failed> {
        self.search()?;
        let end = self.world.effort().wrapping_add(EFFORT);
        let has_time = |world: &World<F>| end.wrapping_sub(world.effort()) as i32 > STORE as i32;
        while has_time(&self.world) {
            let area = &self.world.area;
            let mut next = self.flow.take(self.ticks, |at| area.covers(at));
            if next.is_none() {
                next = self.flow.take(self.ticks, |_| true);
                match next {
                    Some((at, _)) => self.world.area.move_to(at),
                    None => break,
                }
            }
            let mut wave = Wave {
                world: &mut self.world,
                flow: self.flow,
                now: self.ticks,
                hisses: None,
            };
            while let Some(at) = next {
                wave.go_on(at);
                let area = &wave.world.area;
                next = if has_time(wave.world) {
                    wave.flow.take(wave.now, |at| area.covers(at))
                } else {
                    None
                };
            }
            let hisses = wave.hisses;
            self.keep()?;
            if let Some(at) = hisses {
                self.hiss(at);
            }
        }
        Ok(())
    }

    /// Stores what has changed in the area, and shows it to everyone.
    fn keep(&mut self) -> Result<(), Failed> {
        let broken = core::mem::replace(&mut self.world.area.broken, Marks::NONE);
        // Each part is on its own, because they all need a lot of the stack.
        let mut result = Ok(());
        if self.world.area.changed.iter().next().is_some() {
            result = (self.keep_broken(&broken))
                .and_then(|()| self.keep_changed())
                .and_then(|()| self.break_above(&broken));
        }
        self.world.area.changed = Marks::NONE;
        result
    }

    /// Stores what became of blocks that the water has washed away or soaked.
    #[inline(never)]
    fn keep_broken(&mut self, broken: &Marks) -> Result<(), Failed> {
        for i in broken.iter() {
            let (at, cell) = (self.world.area.at(i), self.world.area.cells[i]);
            let old = self.world.block(at);
            let block = Block::of(old);
            if cell < cell::LAVA && block.has(flags::WASHED) {
                self.drop_block(at, old, Breaker::NOBODY);
            }
            // Concrete, and blocks that are full of water now.
            let new = match state_of(cell) {
                Some(_) => continue,
                None => hardened(old).unwrap_or(block.with(old, Property::Waterlogged, 0)),
            };
            self.change(at, new)?;
        }
        Ok(())
    }

    #[inline(never)]
    fn keep_changed(&mut self) -> Result<(), Failed> {
        self.world.store_area()?;
        let area = &self.world.area;
        show(self.news, area.chunks(), || area.blocks(&area.changed));
        let changed = area.changed.iter().map(|i| area.at(i));
        changed.for_each(|at| {
            self.pile.wake(at);
            self.orbs.wake_around(at, [1; 3]);
            self.boats.wake_around(at, [1; 3]);
            self.mobs.wake(at);
        });
        Ok(())
    }

    /// Breaks what stood on something that was washed away.
    #[inline(never)]
    fn break_above(&mut self, broken: &Marks) -> Result<(), Failed> {
        for i in broken.iter() {
            let at = self.world.area.at(i);
            let state = self.world.block(at);
            let changes = self.plan(|draft| draft.put(at, state));
            self.drop_all(&changes, Some(at), Breaker::NOBODY);
            self.apply(&changes)?;
        }
        Ok(())
    }

    /// Lets the water and lava in and around a changed place look again.
    pub fn wake(&mut self, changed: Pos) {
        let around = AROUND.map(|side| changed.next(side));
        for at in [changed].into_iter().chain(around) {
            let state = self.world.block(at);
            let Some(fluid) = Fluid::of(cell_of(state)) else {
                continue;
            };
            // Lava becomes stone in the next tick. Right away, it would need a lot of the stack,
            // because this belongs to a change already.
            let cools = fluid.kind == Kind::Lava && self.touches_water(at);
            if !cools || !self.later.is_waiting(at) && !self.later.wait(at, self.ticks) {
                self.flow.add(at, fluid, self.ticks);
            }
        }
    }

    fn touches_water(&mut self, at: Pos) -> bool {
        let around = [Up, North, South, West, East].map(|side| at.next(side));
        around.iter().any(|&at| is_wet(self.world.block(at)))
    }

    /// Turns lava into stone that touches water.
    pub(crate) fn cool(&mut self, at: Pos) -> Result<(), Failed> {
        let fluid = Fluid::of(cell_of(self.world.block(at)));
        let Some(lava) = fluid.filter(|fluid| fluid.kind == Kind::Lava) else {
            return Ok(());
        };
        if !self.touches_water(at) {
            return Ok(());
        }
        self.hiss(at);
        let is_source = lava.is_source();
        self.change(at, if is_source { OBSIDIAN } else { COBBLESTONE })
    }

    fn hiss(&mut self, at: Pos) {
        self.news.publish(None, |p| {
            const LAVA_FIZZES: i32 = 1501;
            p.varint(clientbound::LEVEL_EVENT);
            p.i32(LAVA_FIZZES);
            p.i64(crate::game::pack(at));
            p.i32(0);
            p.bool(false); // only for those who are near
        });
    }

    /// Goes through everything that is stored near players if some water or lava may have been
    /// forgotten, and lets it flow on.
    fn search(&mut self) -> Result<(), Failed> {
        let chunks = self.chunks_of_players();
        if chunks.iter().all(Option::is_none) {
            return Ok(());
        }
        if self.flow.searched.is_none() && !self.flow.is_complete {
            self.flow.is_complete = true;
            self.flow.searched = Some(0);
        }
        let end = self.world.effort().wrapping_add(SEARCH);
        while let Some(page) = self.flow.searched
            && self.flow.count < WAITING / 2
            && end.wrapping_sub(self.world.effort()) as i32 > 0
        {
            let (_, pages) = self.world.edits.usage();
            let next = page + 1;
            self.flow.searched = Some(next).filter(|&next| u32::from(next) < pages);
            let owner = self.world.edits.owner(page)?;
            let Some(chunk) = owner.filter(|&chunk| is_near(&chunks, chunk)) else {
                continue;
            };
            let stored = self.world.edits.page(page)?;
            let flowing = |i: &usize| {
                stored
                    .change(*i)
                    .is_some_and(|(_, state)| is_flowing(state))
            };
            if !(0..PLACES).any(|i| flowing(&i)) {
                continue;
            }
            let newest = self.world.edits.review(chunk, page, &stored)?.newest;
            for i in (0..PLACES).filter(flowing).filter(|i| newest >> i & 1 == 1) {
                if let Some((position, state)) = stored.change(i)
                    && let Some(fluid) = Fluid::of(cell_of(state))
                {
                    let at = crate::world::pos_of(chunk, position);
                    self.flow.add(at, fluid, self.ticks);
                }
            }
        }
        Ok(())
    }
}

/// Water or lava around something that lies or stands in it.
pub struct Current {
    /// How high it stands above the bottom of the block. More than 1 if it goes on above that.
    pub height: f32,
    /// Where it pulls: a direction with length 1, or nothing.
    pub pull: [f32; 3],
    pub is_lava: bool,
}

/// The water or lava in a place, and where it flows.
pub fn current(world: &mut impl Blocks, at: Pos) -> Option<Current> {
    let mut get = |at: Pos| cell_of(world.block(at));
    let fluid = Fluid::of(get(at))?;
    let same = |cell: u8| Fluid::of(cell).filter(|other| other.kind == fluid.kind);
    let own = f32::from(fluid.amount()) / 9.0;
    let mut pull = [0.0; 3];
    let mut is_at_wall = false;
    for side in SIDES {
        let next = at.next(side);
        let cell = get(next);
        let is_wall = matches!(cell, cell::SOLID..=cell::OBSIDIAN | cell::SOLID_HOLLOW..);
        let down = match Fluid::of(cell) {
            Some(_) => same(cell).map_or(0.0, |other| own - f32::from(other.amount()) / 9.0),
            None if is_wall => 0.0,
            None => same(get(next.next(Down)))
                .map_or(0.0, |below| own - (f32::from(below.amount()) - 8.0) / 9.0),
        };
        let (x, _, z) = side.step();
        pull[0] += x as f32 * down;
        pull[2] += z as f32 * down;
        is_at_wall |= is_wall;
    }
    let mut pull = unit(pull);
    if fluid.level >= Fluid::FALLING && is_at_wall {
        pull[1] -= 6.0;
        pull = unit(pull);
    }
    let above = same(get(at.next(Up)));
    Some(Current {
        height: above.map_or(own, |above| 1.0 + f32::from(above.amount()) / 9.0),
        pull,
        is_lava: fluid.kind == Kind::Lava,
    })
}

/// The same direction with length 1, except for something very short.
fn unit(way: [f32; 3]) -> [f32; 3] {
    let square: f32 = way.iter().map(|part| part * part).sum();
    if square < 1e-9 {
        return [0.0; 3];
    }
    // Newton's method, because there is no square root without `std`.
    let root = (0..12).fold(square.max(1.0), |root, _| (root + square / root) / 2.0);
    way.map(|part| part / root)
}

/// Whether this is water or lava that has flown somewhere.
fn is_flowing(state: u16) -> bool {
    matches!(Block::of(state).default, WATER | LAVA) && !matches!(state, WATER | LAVA)
}
