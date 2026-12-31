//! Scaffolding that gains or loses its support.
//!
//! Every piece knows how many steps to the side its support is away, and breaks at 7. In the
//! original game, the pieces around a change count up one after the other until that is right again.
//! This would look up the same blocks many times, which takes far too long here. But a change never
//! matters more than 6 steps to the side, so this looks up a box around it at once, and works out
//! the distances from below to above.

use crate::{
    blasts::CELLS,
    blocks::{Block, Blocks, Direction, Need, Pos, Property, flags, is_firm, is_wet},
    edits::{Chunk, Failed, Flash},
    falling::is_loose,
    game::{Game, show},
    generated::ids::{
        block::{AIR, CAVE_AIR, SCAFFOLDING, VOID_AIR, WATER},
        item,
    },
    inventory::Stack,
    terrain::MIN_Y,
    world::{PILLAR, World, chunks, pos_of},
};

/// The distance at which scaffolding breaks.
const FAR: u8 = 7;
/// One block more on each side than a change can reach. What is there stays as it is.
const SIDE: usize = 2 * FAR as usize + 1;
const LAYER: usize = SIDE * SIDE;
/// The lowest one only holds the others, and the highest one has to wait for the next box.
const LAYERS: usize = 9;
const SIZE: [i32; 3] = [SIDE as i32, LAYERS as i32, SIDE as i32];
const _: () = assert!(LAYERS * LAYER <= CELLS);
/// The last layer that a box gets right.
const LAST: usize = LAYERS - 2;

/// Boxes that cover a chunk together, four next to each other.
pub(crate) const BOXES: u32 = 4 * (384u32).div_ceil(LAST as u32);

/// The number of the box for a position in a chunk, from below to above.
pub(crate) fn box_of(position: u32) -> u32 {
    let (y, z, x) = (position >> 8, position >> 4 & 15, position & 15);
    y / LAST as u32 * 4 + z / 8 * 2 + x / 8
}

/// The change that has to be noted to get such a box.
pub(crate) fn middle_of(chunk: Chunk, number: u32) -> Pos {
    let middle = |side: u32| 4 + 8 * side as i32;
    Pos {
        x: chunk.0 * 16 + middle(number & 1),
        y: MIN_Y + (number / 4) as i32 * LAST as i32,
        z: chunk.1 * 16 + middle(number >> 1 & 1),
    }
}

/// What is in a place. Scaffolding has the number of its state, starting from 0.
mod cell {
    pub const STATES: u8 = 32;
    pub const NOTHING: u8 = 32;
    /// It holds scaffolding, and doesn't care about its neighbours.
    pub const FIRM: u8 = 33;
    /// It holds scaffolding, but may have to react when that is gone.
    pub const FIRM_BUT_REACTS: u8 = 34;
    pub const OTHER: u8 = 35;
    pub const BROKEN: u8 = 36;
    /// Broken, with water in it.
    pub const SOAKED: u8 = 37;
    /// As it was generated.
    pub const NATURAL: u8 = 63;
    /// This bit means that the change has to be stored.
    pub const CHANGED: u8 = 64;
}

type Cells = [u8; CELLS];

fn piece(cell: u8) -> Option<u16> {
    let number = cell & !cell::CHANGED;
    (number < cell::STATES).then(|| Block::of(SCAFFOLDING).first + u16::from(number))
}

pub(crate) fn is_scaffolding(state: u16) -> bool {
    let first = Block::of(SCAFFOLDING).first;
    (first..first + u16::from(cell::STATES)).contains(&state)
}

fn distance_of(state: u16) -> u8 {
    let distance = Block::of(SCAFFOLDING).get(state, Property::Distance);
    distance.unwrap_or(FAR)
}

fn look(state: u16) -> u8 {
    if is_scaffolding(state) {
        return (state - Block::of(SCAFFOLDING).first) as u8;
    }
    let block = Block::of(state);
    let is_calm = block.has(flags::FULL) && block.need == Need::Nothing && !is_loose(state);
    match is_firm(state, Direction::Up) {
        _ if matches!(state, AIR | CAVE_AIR | VOID_AIR) => cell::NOTHING,
        true if is_calm => cell::FIRM,
        true => cell::FIRM_BUT_REACTS,
        false => cell::OTHER,
    }
}

fn at(corner: Pos, i: usize) -> Pos {
    Pos {
        x: corner.x + (i % SIDE) as i32,
        y: corner.y + (i / LAYER) as i32,
        z: corner.z + (i / SIDE % SIDE) as i32,
    }
}

/// The place beside, which must be in the box.
fn beside(i: usize, side: Direction) -> usize {
    match side {
        Direction::Down => i - LAYER,
        Direction::Up => i + LAYER,
        Direction::North => i - SIDE,
        Direction::South => i + SIDE,
        Direction::West => i - 1,
        Direction::East => i + 1,
    }
}

/// Whether a place in a layer is as far to the side as the box goes.
fn is_outside(i: usize) -> bool {
    let is_end = |c: usize| c == 0 || c == SIDE - 1;
    is_end(i % SIDE) || is_end(i / SIDE % SIDE)
}

fn load<F: Flash>(cells: &mut Cells, corner: Pos, world: &mut World<F>) -> Result<(), Failed> {
    *cells = [cell::NATURAL; _];
    let heights = corner.y..=corner.y + SIZE[1] - 1;
    for chunk in chunks(corner, SIZE) {
        world
            .edits
            .for_each_at(chunk, heights.clone(), |position, state| {
                let at = pos_of(chunk, position);
                let offset = [at.x - corner.x, at.y - corner.y, at.z - corner.z];
                if (0..3).all(|i| (0..SIZE[i]).contains(&offset[i])) {
                    let [x, y, z] = offset.map(|c| c as usize);
                    let cell = &mut cells[y * LAYER + z * SIDE + x];
                    if *cell == cell::NATURAL {
                        *cell = look(state);
                    }
                }
            })?;
    }
    Ok(())
}

/// Works out the distances in one layer, when those below are right. Calls `note` with the places
/// outside that may depend on something else that has changed as well.
fn settle<F: Flash>(
    cells: &mut Cells,
    corner: Pos,
    layer: usize,
    world: &mut World<F>,
    mut note: impl FnMut(Pos),
) {
    let block = Block::of(SCAFFOLDING);
    let first = layer * LAYER;
    let mut distances = [FAR; LAYER];
    for i in 0..LAYER {
        let Some(state) = piece(cells[first + i]) else {
            continue;
        };
        let old = distance_of(state);
        let below = first + i - LAYER;
        distances[i] = match cells[below] & !cell::CHANGED {
            _ if is_outside(i) => old,
            cell::FIRM | cell::FIRM_BUT_REACTS => 0,
            // It is still the same, so this is known. Only old worlds have pieces that never asked.
            cell::NATURAL if old == 0 => 0,
            cell::NATURAL if old == FAR => {
                world.columns = world.columns.wrapping_add(PILLAR);
                let Pos { x, y, z } = at(corner, below);
                let is_firm = y >= MIN_Y && is_firm(world.terrain.block(x, y, z), Direction::Up);
                if is_firm { 0 } else { FAR }
            }
            other => piece(other).map_or(FAR, distance_of),
        };
    }
    for distance in 0..FAR - 1 {
        for i in 0..LAYER {
            if distances[i] != distance {
                continue;
            }
            for side in [i.wrapping_sub(SIDE), i + SIDE, i.wrapping_sub(1), i + 1] {
                let is_piece = side < LAYER && piece(cells[first + side]).is_some();
                if is_piece && !is_outside(side) {
                    distances[side] = distances[side].min(distance + 1);
                }
            }
        }
    }
    for (i, distance) in distances.into_iter().enumerate() {
        let below = cells[first + i - LAYER];
        let cell = &mut cells[first + i];
        let Some(state) = piece(*cell).filter(|_| !is_outside(i)) else {
            continue;
        };
        let old = distance_of(state);
        *cell = match distance {
            FAR if is_wet(state) => cell::SOAKED | cell::CHANGED,
            FAR => cell::BROKEN | cell::CHANGED,
            _ => {
                let is_bottom = distance > 0 && piece(below).is_none();
                let new = block.with(state, Property::Distance, distance);
                let new = block.with(new, Property::Bottom, u8::from(!is_bottom));
                match new == state {
                    true => *cell,
                    false => (new - block.first) as u8 | cell::CHANGED,
                }
            }
        };
        if distance == old {
            continue;
        }
        for side in [i - SIDE, i + SIDE, i - 1, i + 1] {
            let place = first + side;
            let depends = piece(cells[place]).is_some_and(|other| distance_of(other) > old);
            if is_outside(side) && depends {
                note(at(corner, place));
            }
        }
    }
}

impl<F: Flash> Game<'_, F> {
    /// Lets the scaffolding around the next change that is noted adapt to it.
    #[inline(never)]
    pub(crate) fn settle_scaffolding(&mut self) -> Result<(), Failed> {
        /// How many items lie in one place. Too many places would push each other out.
        const TOGETHER: i32 = 32;
        if self.later.scaffolding.is_empty() {
            return Ok(());
        }
        let Some(cells) = self.blast.spare_cells() else {
            return Ok(()); // an explosion needs the space
        };
        let Some(changed) = self.later.scaffolding.next() else {
            return Ok(());
        };
        let corner = Pos {
            x: changed.x - i32::from(FAR),
            y: changed.y - 1,
            z: changed.z - i32::from(FAR),
        };
        load(cells, corner, &mut self.world)?;
        for layer in 1..=LAST {
            let note = |at| self.later.note_scaffolding(at);
            settle(cells, corner, layer, &mut self.world, note);
        }
        let cells = &*cells;
        let has_changed = |i: &usize| cells[*i] & cell::CHANGED != 0;
        let changes = || {
            let changes = (0..LAYERS * LAYER).filter(has_changed);
            changes.map(|i| {
                let gone = match cells[i] & !cell::CHANGED {
                    cell::SOAKED => WATER,
                    _ => AIR,
                };
                (at(corner, i), piece(cells[i]).unwrap_or(gone))
            })
        };
        if changes().next().is_none() {
            return Ok(());
        }
        self.world.store(chunks(corner, SIZE), changes)?;
        show(self.news, chunks(corner, SIZE), changes);
        // It can go on above.
        let mut top = (LAST * LAYER..LAYERS * LAYER - LAYER).filter(has_changed);
        if top.any(|i| piece(cells[i + LAYER]).is_some()) {
            self.later.note_scaffolding(Pos {
                y: corner.y + LAYERS as i32 - 1,
                ..changed
            });
        }

        const NOT_KNOWN: i32 = i32::MAX;
        let mut tops = [NOT_KNOWN; LAYER];
        let mut items = (changed, 0);
        for i in 0..LAYERS * LAYER {
            let Some(cells) = self.blast.spare_cells() else {
                break;
            };
            let is_soaked = cells[i] == cell::SOAKED | cell::CHANGED;
            if !is_soaked && cells[i] != cell::BROKEN | cell::CHANGED {
                continue;
            }
            let mut reacts = |side: Direction| {
                let i = beside(i, side);
                match cells[i] & !cell::CHANGED {
                    cell::NATURAL => {
                        let Pos { x, y, z } = at(corner, i);
                        let top = &mut tops[i % LAYER];
                        if *top == NOT_KNOWN {
                            self.world.columns = self.world.columns.wrapping_add(PILLAR);
                            *top = self.world.terrain.pillar(x, z).top();
                        }
                        y <= *top
                    }
                    other => matches!(other, cell::FIRM_BUT_REACTS | cell::OTHER | cell::SOAKED),
                }
            };
            let at = at(corner, i);
            if is_soaked || Direction::ALL.into_iter().any(&mut reacts) {
                self.later.look_at(at);
            }
            self.pile.wake(at);
            self.orbs.wake_around(at, [1; 3]);
            self.boats.wake_around(at, [1; 3]);
            self.mobs.wake(at);
            if items.1 == 0 {
                items.0 = at;
            }
            items.1 += 1;
            if items.1 == TOGETHER {
                self.drop_from(items.0, Stack::new(item::SCAFFOLDING.into(), items.1));
                items.1 = 0;
            }
        }
        self.drop_from(items.0, Stack::new(item::SCAFFOLDING.into(), items.1));
        Ok(())
    }

    /// Whether a piece of scaffolding doesn't fit to its neighbours.
    #[inline(never)] // saves stack where this is called
    pub(crate) fn is_loose_scaffolding(&mut self, at: Pos) -> bool {
        let state = self.world.block(at);
        is_scaffolding(state) && {
            let mut draft = crate::blocks::Draft::new(&mut self.world);
            draft.scaffolding(at, state) != state
        }
    }
}
