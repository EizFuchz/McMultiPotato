//! The generated world with everything that was built in it.

use core::ops::RangeInclusive;

use crate::{
    blocks::{Blocks, Pos, gives_shade, light, stops_rain},
    edits::{Chunk, Edits, Failed, Flash, place, position},
    flowing::Area,
    generated::ids::block::AIR,
    terrain::{MIN_Y, Terrain},
    walking::Ground,
};

/// A column with its trees takes this many times as long as one without.
pub(crate) const PILLAR: u32 = 3;

pub struct World<'a, F> {
    pub terrain: Terrain,
    /// Only [`World::set`] and [`World::fill`] may change blocks here.
    pub edits: Edits<'a, F>,
    pub(crate) recent: Recent,
    /// Where water and lava flow at the moment.
    pub(crate) area: &'a mut Area,
    /// The ground around creatures.
    pub(crate) ground: &'a mut Ground,
    /// Counts the columns of the generated world that were worked out.
    pub columns: u32,
}

impl<'a, F: Flash> World<'a, F> {
    pub fn new(
        terrain: Terrain,
        edits: Edits<'a, F>,
        area: &'a mut Area,
        ground: &'a mut Ground,
    ) -> Self {
        Self {
            terrain,
            edits,
            recent: Recent::new(),
            area,
            ground,
            columns: 0,
        }
    }

    /// Goes up with the work that was done here, for work that has to stop after some. The unit is
    /// about 11 µs on the ESP32, the time for one column of the generated world.
    pub fn effort(&self) -> u32 {
        const READ: u32 = 8;
        (self.edits.reads.wrapping_mul(READ)).wrapping_add(self.columns)
    }

    pub fn set(&mut self, at: Pos, state: u16) -> Result<(), Failed> {
        self.edits.set(at.x, at.y, at.z, state)?;
        self.recent.put(at, state);
        self.area.note(at, state);
        self.ground.note(at, state);
        Ok(())
    }

    /// Stores many blocks at once. Those with the number `n` in the box get the state `n - 1`.
    pub fn fill(&mut self, grid: &Grid, states: &[u16]) -> Result<(), Failed> {
        self.fill_with(grid, &|_, number| states[usize::from(number) - 1])
    }

    /// The same with a state for each block that also depends on its place.
    #[inline(never)]
    pub(crate) fn fill_with(
        &mut self,
        grid: &Grid,
        state: &dyn Fn(Pos, u8) -> u16,
    ) -> Result<(), Failed> {
        let changes = || (grid.iter()).map(|(at, number)| (at, state(at, number)));
        self.store(grid.chunks(), changes)
    }

    /// Stores many blocks at once, which must all be in these chunks.
    pub(crate) fn store<I: Iterator<Item = (Pos, u16)>>(
        &mut self,
        chunks: impl Iterator<Item = Chunk>,
        changes: impl Fn() -> I,
    ) -> Result<(), Failed> {
        store(&mut self.edits, &mut self.recent, chunks, &changes)?;
        changes().for_each(|(at, state)| {
            self.area.note(at, state);
            self.ground.note(at, state);
        });
        Ok(())
    }

    /// Looks up a whole box of blocks, and gives each a number from 0 to 3. This is much faster
    /// than one after the other.
    #[inline(never)]
    pub fn survey(
        &mut self,
        corner: Pos,
        size: [i32; 3],
        number: &dyn Fn(u16) -> u8,
    ) -> Result<Grid, Failed> {
        let mut grid = Grid::new(corner, size);
        let mut known = [0u32; Grid::WORDS];
        for chunk in grid.chunks() {
            self.edits
                .for_each_at(chunk, grid.heights(), |position, state| {
                    if let Some(i) = grid.index(pos_of(chunk, position))
                        && known[i / 32] >> (i % 32) & 1 == 0
                    {
                        known[i / 32] |= 1 << (i % 32);
                        grid.put(i, number(state));
                    }
                })?;
        }
        self.columns = (self.columns).wrapping_add(PILLAR * size[0] as u32 * size[2] as u32);
        for x in corner.x..corner.x + size[0] {
            for z in corner.z..corner.z + size[2] {
                let mut pillar = None;
                for y in corner.y..corner.y + size[1] {
                    let at = Pos { x, y, z };
                    let Some(i) = grid.index(at) else { continue };
                    if known[i / 32] >> (i % 32) & 1 == 0 {
                        let state = match at.is_in_world() {
                            true => {
                                (pillar.get_or_insert_with(|| self.terrain.pillar(x, z))).block(y)
                            }
                            false => AIR,
                        };
                        grid.put(i, number(state));
                    }
                }
            }
        }
        Ok(grid)
    }

    /// Whether a place is at least this bright in daylight. That also counts at night, because
    /// plants only care about how much of the sky they see.
    ///
    /// Light from the sky only falls straight down here, and light from blocks also goes through
    /// walls.
    #[inline(never)]
    pub fn is_lit(&mut self, at: Pos, needed: u8) -> Result<bool, Failed> {
        Ok(self.sees_sky(at)? || self.is_near_light(at, needed)?)
    }

    /// Whether there is nothing above a place that gives shade.
    pub(crate) fn sees_sky(&mut self, at: Pos) -> Result<bool, Failed> {
        Ok(self.above(at, true, gives_shade)?.is_none())
    }

    /// Whether there is something above a place that rain doesn't get through.
    pub(crate) fn is_below_roof(&mut self, at: Pos) -> Result<bool, Failed> {
        Ok(self.above(at, true, stops_rain)?.is_some())
    }

    /// Y coordinate of the block that rain falls on.
    pub(crate) fn roof(&mut self, x: i32, z: i32) -> Result<i32, Failed> {
        let y = MIN_Y - 1;
        let highest = self.above(Pos { x, y, z }, false, stops_rain)?;
        Ok(highest.unwrap_or(y))
    }

    /// Y coordinate of the highest block above a place that `stops` something, if there is one. If
    /// `any` of them will do, it may be another one.
    fn above(&mut self, at: Pos, any: bool, stops: fn(u16) -> bool) -> Result<Option<i32>, Failed> {
        self.columns = self.columns.wrapping_add(PILLAR);
        let mut known = [0u32; 384 / 32];
        let mut highest = None;
        let higher = at.y.saturating_add(1)..=i32::MAX;
        self.edits
            .for_each_at((at.x >> 4, at.z >> 4), higher, |position, state| {
                let i = (position >> 8) as usize;
                let above = position & 0xFF == ((at.z & 15) << 4 | at.x & 15) as u32;
                if above && known[i / 32] >> (i % 32) & 1 == 0 {
                    known[i / 32] |= 1 << (i % 32);
                    if stops(state) {
                        highest = highest.max(Some(MIN_Y + i as i32));
                    }
                }
            })?;
        if any && highest.is_some() {
            return Ok(highest);
        }
        let pillar = self.terrain.pillar(at.x, at.z);
        let mut above = highest.unwrap_or(at.y).max(MIN_Y - 1) + 1..=pillar.top();
        let highest_own = above.rfind(|&y| {
            let i = (y - MIN_Y) as usize;
            known[i / 32] >> (i % 32) & 1 == 0 && stops(pillar.block(y))
        });
        Ok(highest_own.or(highest))
    }

    /// Whether lights nearby make a place at least this bright.
    pub(crate) fn is_near_light(&mut self, at: Pos, needed: u8) -> Result<bool, Failed> {
        let reach = i32::from(15u8.saturating_sub(needed));
        let mut lights = [None; 8];
        let mut count = 0;
        let size = [2 * reach + 1, 1, 2 * reach + 1];
        let corner = Pos {
            x: at.x - reach,
            y: at.y,
            z: at.z - reach,
        };
        let heights = at.y - reach..=at.y + reach;
        for chunk in chunks(corner, size) {
            self.edits
                .for_each_at(chunk, heights.clone(), |position, state| {
                    let found = pos_of(chunk, position);
                    let away =
                        (found.x - at.x).abs() + (found.y - at.y).abs() + (found.z - at.z).abs();
                    if away <= reach
                        && i32::from(light(state)) >= i32::from(needed) + away
                        && count < lights.len()
                    {
                        lights[count] = Some((found, state));
                        count += 1;
                    }
                })?;
        }
        // Some may have been removed since then.
        let mut lights = lights.into_iter().flatten();
        Ok(lights.any(|(at, state)| self.block(at) == state))
    }
}

/// Stores many blocks at once, which must all be in these chunks.
pub(crate) fn store<F: Flash, I: Iterator<Item = (Pos, u16)>>(
    edits: &mut Edits<'_, F>,
    recent: &mut Recent,
    chunks: impl Iterator<Item = Chunk>,
    changes: impl Fn() -> I,
) -> Result<(), Failed> {
    for chunk in chunks {
        let inside = changes().filter(|(at, _)| (at.x >> 4, at.z >> 4) == chunk);
        let stored = inside.map(|(at, state)| (position(at.x, at.y, at.z), state));
        if let Err(error) = edits.set_all(chunk, stored) {
            *recent = Recent::new(); // some of it may be stored
            return Err(error);
        }
    }
    changes().for_each(|(at, state)| recent.put(at, state));
    Ok(())
}

pub(crate) fn pos_of(chunk: Chunk, position: u32) -> Pos {
    let (x, y, z) = place(chunk, position);
    Pos { x, y, z }
}

/// All chunks that a box reaches into.
pub(crate) fn chunks(corner: Pos, size: [i32; 3]) -> impl Iterator<Item = Chunk> {
    let x = corner.x >> 4..=(corner.x + size[0] - 1) >> 4;
    let z = corner.z >> 4..=(corner.z + size[2] - 1) >> 4;
    x.flat_map(move |x| z.clone().map(move |z| (x, z)))
}

impl<F: Flash> Blocks for World<'_, F> {
    #[inline(never)] // saves stack where this is called
    fn block(&mut self, at: Pos) -> u16 {
        if !at.is_in_world() {
            return AIR;
        }
        let wanted = position(at.x, at.y, at.z);
        let place = place_in_cube(wanted);
        let states = self.recent.cube(at);
        if states[place] == UNKNOWN {
            let heights = at.y & !3..=at.y | 3;
            let found = self
                .edits
                .search((at.x >> 4, at.z >> 4), heights, |position, state| {
                    let other = &mut states[place_in_cube(position)];
                    if position & CUBE == wanted & CUBE && *other == UNKNOWN {
                        *other = state;
                    }
                    position == wanted
                });
            match found {
                Ok(true) => {}
                Ok(false) => {
                    let unknown = states.iter_mut().filter(|state| **state == UNKNOWN);
                    unknown.for_each(|state| *state = GENERATED);
                }
                Err(_) => return self.terrain.block(at.x, at.y, at.z),
            }
        }
        if states[place] == GENERATED {
            self.columns = self.columns.wrapping_add(PILLAR);
            let pillar = self.terrain.pillar(at.x, at.z);
            for y in at.y & !3..=at.y | 3 {
                let state = &mut states[place_in_cube(position(at.x, y, at.z))];
                if *state == GENERATED {
                    *state = pillar.block(y);
                }
            }
        }
        states[place]
    }
}

/// A box of blocks with a number from 0 to 3 for each.
pub struct Grid {
    pub corner: Pos,
    pub size: [i32; 3],
    planes: [[u32; Self::WORDS]; 2],
}

impl Grid {
    /// The most blocks it can have.
    const MOST: i32 = 1024;
    const WORDS: usize = Self::MOST as usize / 32;

    pub fn new(corner: Pos, size: [i32; 3]) -> Self {
        debug_assert!(size.iter().product::<i32>() <= Self::MOST);
        Self {
            corner,
            size,
            planes: [[0; _]; _],
        }
    }

    fn index(&self, at: Pos) -> Option<usize> {
        let offsets = [
            at.x - self.corner.x,
            at.y - self.corner.y,
            at.z - self.corner.z,
        ];
        let inside = offsets
            .iter()
            .zip(&self.size)
            .all(|(o, size)| (0..*size).contains(o));
        let [x, y, z] = offsets;
        let i = (y * self.size[2] + z) * self.size[0] + x;
        (inside && i < Self::MOST).then_some(i as usize)
    }

    fn put(&mut self, i: usize, number: u8) {
        for (bit, plane) in self.planes.iter_mut().enumerate() {
            let word = &mut plane[i / 32];
            *word = *word & !(1 << (i % 32)) | u32::from(number >> bit & 1) << (i % 32);
        }
    }

    /// Does nothing outside of the box.
    pub fn set(&mut self, at: Pos, number: u8) {
        if let Some(i) = self.index(at) {
            self.put(i, number);
        }
    }

    /// 0 outside of the box.
    pub fn get(&self, at: Pos) -> u8 {
        let bit = |i: usize, plane: usize| (self.planes[plane][i / 32] >> (i % 32) & 1) as u8;
        (self.index(at)).map_or(0, |i| bit(i, 0) | bit(i, 1) << 1)
    }

    pub(crate) fn has(&self, at: Pos) -> bool {
        self.index(at).is_some()
    }

    /// Makes 0 of all numbers but 1.
    pub(crate) fn keep_first(&mut self) {
        let [low, high] = &mut self.planes;
        for (low, high) in low.iter_mut().zip(high) {
            *low &= !*high;
            *high = 0;
        }
    }

    /// Every block with another number than 0.
    pub fn iter(&self) -> impl Iterator<Item = (Pos, u8)> {
        let ([sx, _, sz], corner) = (self.size, self.corner);
        let [low, high] = &self.planes;
        let words = (0..).zip(low.iter().zip(high));
        // Most words are 0, and working out a place takes time.
        words.flat_map(move |(word, (&low, &high))| {
            let mut left = low | high;
            core::iter::from_fn(move || {
                let bit = (left > 0).then(|| left.trailing_zeros())?;
                left &= left - 1;
                let i = word * 32 + bit as i32;
                let at = Pos {
                    x: corner.x + i % sx,
                    y: corner.y + i / sx / sz,
                    z: corner.z + i / sx % sz,
                };
                Some((at, (low >> bit & 1 | (high >> bit & 1) << 1) as u8))
            })
        })
    }

    pub(crate) fn heights(&self) -> RangeInclusive<i32> {
        self.corner.y..=self.corner.y + self.size[1] - 1
    }

    pub fn chunks(&self) -> impl Iterator<Item = Chunk> + use<> {
        chunks(self.corner, self.size)
    }
}

/// The blocks that were looked at last, and what is known about those around, in cubes of 4 by 4
/// by 4.
///
/// Looking up a block means searching the changes in its chunk, the newest first. On the way, there
/// are often some of its neighbours, which are needed next.
pub(crate) struct Recent {
    corners: [Pos; CUBES],
    states: [[u16; 64]; CUBES],
}

/// Two in each direction, so that neighbours don't get in each other's way.
const CUBES: usize = 8;
/// These bits of a position in a chunk tell in which cube it is.
const CUBE: u32 = !0x333;
/// Stands for a block that has to be looked up.
const UNKNOWN: u16 = u16::MAX;
/// Stands for a block that nobody has changed, and that has not been worked out yet.
const GENERATED: u16 = u16::MAX - 1;
const _: () = assert!(crate::generated::ids::BLOCK_STATES <= GENERATED as u32);

fn place_in_cube(position: u32) -> usize {
    (position & 3 | position >> 2 & 0xC | position >> 4 & 0x30) as usize
}

impl Recent {
    const fn new() -> Self {
        const NOWHERE: Pos = Pos {
            x: 0,
            y: i32::MIN,
            z: 0,
        };
        Self {
            corners: [NOWHERE; _],
            states: [[UNKNOWN; _]; _],
        }
    }

    /// Where the cube around a block belongs, and its corner.
    fn index(at: Pos) -> (usize, Pos) {
        let [x, y, z] = [at.x, at.y, at.z].map(|c| c & !3);
        let index = (x >> 2 & 1) | (y >> 1 & 2) | (z & 4);
        (index as usize, Pos { x, y, z })
    }

    /// What is known about the cube around a block. This may forget another one.
    fn cube(&mut self, at: Pos) -> &mut [u16; 64] {
        let (index, corner) = Self::index(at);
        if self.corners[index] != corner {
            self.corners[index] = corner;
            self.states[index] = [UNKNOWN; _];
        }
        &mut self.states[index]
    }

    fn put(&mut self, at: Pos, state: u16) {
        self.cube(at)[place_in_cube(position(at.x, at.y, at.z))] = state;
    }
}
