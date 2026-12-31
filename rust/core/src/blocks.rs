//! How blocks are placed, broken and used.
//!
//! The generated table in [`crate::generated::blocks`] has the facts about every block. The rules
//! here follow the original game where that matters for building, without redstone or flowing
//! water.

use crate::{
    falling::hardened,
    generated::{
        blocks::{BLOCKS, HOLDS, ITEMS, LIGHTS},
        ids::block::*,
    },
    items::{Change, Way},
    mining::Drops,
    terrain::MIN_Y,
};

/// Stands for "no block" in the generated tables.
pub const NONE: u16 = u16::MAX;

pub mod flags {
    /// Another block can take its place without breaking it first.
    pub const REPLACEABLE: u16 = 1;
    /// Players can't walk through it.
    pub const SOLID: u16 = 2;
    /// It always needs a block above it.
    pub const HANGING: u16 = 4;
    /// Fences connect to all of its sides.
    pub const FULL: u16 = 8;
    /// A click opens or closes it, or flips it.
    pub const SWITCH: u16 = 16;
    /// A click opens a window in the original game.
    pub const MENU: u16 = 32;
    /// It only drops something for the right tool.
    pub const NEEDS_TOOL: u16 = 64;
    /// It is lower than a whole block. Nothing that falls on it can stay there.
    pub const LOW: u16 = 128;
    /// It is whole and lets nothing through. A chest below it stays closed.
    pub const OPAQUE: u16 = 256;
    /// A growing tree takes its place.
    pub const GIVES_WAY: u16 = 512;
    pub const LOG: u16 = 1024;
    /// No light from above gets through. See [`gives_shade`](super::gives_shade).
    pub const SHADE: u16 = 2048;
    /// Water and lava wash it away.
    pub const WASHED: u16 = 4096;
    /// Water doesn't get out through any side when it is waterlogged. See
    /// [`open_sides`](super::open_sides).
    pub const SEALED: u16 = 8192;
    pub const SEALED_BELOW: u16 = 16384;
    pub const SEALED_BACK: u16 = 32768;
}

/// How the direction of a new block is found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rule {
    Plain,
    /// The front points to the player.
    Front,
    /// The front points away from the player.
    Away,
    /// It points away from the block that was clicked.
    Side,
    /// It points where the player looks.
    Look,
    Anvil,
    Fence,
    Gate,
    HangingSign,
    Hopper,
    Pane,
    Sign,
    Stairs,
    Trapdoor,
    Vine,
    Wall,
    WoodenFence,
}

/// What a block needs to hold on to, at the side that [`support`] tells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Need {
    /// It can float, or has rules of its own, like plants and vines.
    Nothing,
    /// Any block but air.
    Anything,
    Solid,
    /// A side that is firm in its middle, like the top of a fence.
    Middle,
    /// A side that is firm around its middle, like the top of a hopper.
    Rim,
    RimOrMiddle,
    /// A side that is firm everywhere.
    Whole,
    /// The same, or another part of a column like itself.
    Kin,
    /// The wood of jungle trees.
    Jungle,
    /// Water without a current, or ice.
    Water,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Property {
    Age,
    Amount,
    Axis,
    Bell,
    Chest,
    Down,
    East,
    Face,
    Facing,
    Half,
    Hanging,
    Hinge,
    Lit,
    Moisture,
    North,
    Open,
    Part,
    Persistent,
    Pointing,
    Powered,
    Rails,
    Rotation,
    Slab,
    Snowy,
    South,
    Stage,
    Stairs,
    Tall,
    Up,
    Waterlogged,
    West,
}

/// A property, how many values it has, and by how much the state's number grows with each one.
pub struct PropertyInfo(pub Property, pub u8, pub u16);

pub struct Block {
    /// The first of its states. They are numbered in a row.
    pub first: u16,
    pub default: u16,
    /// The block that takes its place at a wall, or [`NONE`].
    pub wall: u16,
    pub rule: Rule,
    pub need: Need,
    pub flags: u16,
    /// How high the things are that stand on it, in 1/16 of a block. 0 if they fall through it.
    pub height: u8,
    /// The group of plants that it is in, as far as what they stand on. 0 for none.
    pub soil: u8,
    /// Which groups of plants it holds, as an index of [`HOLDS`].
    pub holds: u8,
    pub properties: &'static [PropertyInfo],
    /// In hundredths. [`NONE`] means that players can't break it.
    pub hardness: u16,
    /// How much of an explosion it holds, in tenths. That is also the most that fits here.
    pub resistance: u8,
    /// The groups it is in that tools differ on, one bit each.
    pub groups: u32,
    pub drops: Drops,
}

impl Block {
    /// The number of the block itself.
    pub fn index(state: u16) -> usize {
        BLOCKS.partition_point(|block| block.first <= state) - 1
    }

    pub fn of(state: u16) -> &'static Self {
        &BLOCKS[Self::index(state)]
    }

    pub fn has(&self, flag: u16) -> bool {
        self.flags & flag != 0
    }

    fn info(&self, property: Property) -> Option<&PropertyInfo> {
        self.properties.iter().find(|info| info.0 == property)
    }

    /// The number of a property's value in one of the block's states.
    pub fn get(&self, state: u16, property: Property) -> Option<u8> {
        let &PropertyInfo(_, count, stride) = self.info(property)?;
        Some(((state - self.first) / stride % u16::from(count)) as u8)
    }

    /// The state with another value. Nothing changes if the block doesn't have the property.
    pub fn with(&self, state: u16, property: Property, value: u8) -> u16 {
        match (self.info(property), self.get(state, property)) {
            (Some(&PropertyInfo(_, count, stride)), Some(old)) if value < count => {
                state - u16::from(old) * stride + u16::from(value) * stride
            }
            _ => state,
        }
    }

    /// The values of `Facing`, which not all blocks have in the same order.
    fn directions(&self) -> &'static [Direction] {
        use Direction::*;
        match self.info(Property::Facing).map(|info| info.1) {
            Some(4) => &[North, South, West, East],
            Some(5) => &[Down, North, South, West, East],
            Some(6) => &[North, East, South, West, Up, Down],
            _ => &[],
        }
    }

    fn facing(&self, state: u16) -> Option<Direction> {
        let value = self.get(state, Property::Facing)?;
        self.directions().get(usize::from(value)).copied()
    }

    pub fn with_facing(&self, state: u16, direction: Direction) -> u16 {
        match self.directions().iter().position(|&d| d == direction) {
            Some(value) => self.with(state, Property::Facing, value as u8),
            None => state,
        }
    }

    /// Whether a plant can grow on this block.
    pub fn holds(&self, plant: &Self) -> bool {
        HOLDS[usize::from(self.holds)] >> plant.soil & 1 != 0
    }

    pub fn is(&self, other: &Self) -> bool {
        self.first == other.first
    }
}

/// Property values that are true or false list `true` first.
const TRUE: u8 = 0;
const FALSE: u8 = 1;

/// In the order the protocol uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Down,
    Up,
    North,
    South,
    West,
    East,
}

use Direction::*;

impl Direction {
    pub const ALL: [Self; 6] = [Down, Up, North, South, West, East];

    pub fn new(number: i32) -> Option<Self> {
        Self::ALL.get(usize::try_from(number).ok()?).copied()
    }

    /// The nearest horizontal direction.
    fn from_yaw(yaw: f32) -> Self {
        [South, West, North, East][segment(yaw, 4)]
    }

    pub fn opposite(self) -> Self {
        match self {
            Down => Up,
            Up => Down,
            North => South,
            South => North,
            West => East,
            East => West,
        }
    }

    /// The next horizontal direction to the right.
    fn clockwise(self) -> Self {
        match self {
            North => East,
            East => South,
            South => West,
            West => North,
            vertical => vertical,
        }
    }

    pub fn step(self) -> (i32, i32, i32) {
        match self {
            Down => (0, -1, 0),
            Up => (0, 1, 0),
            North => (0, 0, -1),
            South => (0, 0, 1),
            West => (-1, 0, 0),
            East => (1, 0, 0),
        }
    }

    /// Whether it lies along X, Y or Z.
    fn axis(self) -> u8 {
        match self {
            West | East => 0,
            Down | Up => 1,
            North | South => 2,
        }
    }

    fn is_horizontal(self) -> bool {
        self.axis() != 1
    }

    /// The property that says whether a block is connected in this direction.
    fn property(self) -> Property {
        match self {
            Down => Property::Down,
            Up => Property::Up,
            North => Property::North,
            South => Property::South,
            West => Property::West,
            East => Property::East,
        }
    }
}

const SIDES: [Direction; 4] = [North, East, South, West];

/// Which of `count` equal parts of a full turn is nearest to an angle in degrees.
fn segment(angle: f32, count: i32) -> usize {
    // Rounds down, also below zero.
    let scaled = angle.clamp(-1e6, 1e6) * count as f32 / 360.0 + 0.5;
    let whole = scaled as i32;
    let whole = whole - i32::from(whole as f32 > scaled);
    whole.rem_euclid(count) as usize
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pos {
    pub x: i32,
    pub y: i32,
    pub z: i32,
}

impl Pos {
    pub fn next(self, direction: Direction) -> Self {
        let (x, y, z) = direction.step();
        Self {
            x: self.x + x,
            y: self.y + y,
            z: self.z + z,
        }
    }

    pub fn is_in_world(self) -> bool {
        (MIN_Y..MIN_Y + 384).contains(&self.y)
    }
}

/// Anything that knows which block is where.
pub trait Blocks {
    fn block(&mut self, at: Pos) -> u16;
}

/// A click on a block.
#[derive(Clone, Copy, Debug)]
pub struct Click {
    pub at: Pos,
    /// The side that was clicked.
    pub face: Direction,
    /// Where on the block, from 0 to 1 in each direction.
    pub cursor: [f32; 3],
    /// Where the player looks, in degrees.
    pub yaw: f32,
    pub pitch: f32,
}

impl Click {
    fn player(&self) -> Direction {
        Direction::from_yaw(self.yaw)
    }

    fn look(&self) -> Direction {
        match self.pitch {
            45.0.. => Down,
            ..=-45.0 => Up,
            _ => self.player(),
        }
    }

    fn is_in_upper_half(&self) -> bool {
        match self.face {
            Up => false,
            Down => true,
            _ => self.cursor[1] > 0.5,
        }
    }
}

/// The last of its states.
const WET_FARMLAND: u16 = FARMLAND + 7;

/// Most blocks that change at once. Taller stacks of plants stay in the air.
const MAX_CHANGES: usize = 32;

/// Blocks that change together.
pub struct Changes {
    changes: [(Pos, u16); MAX_CHANGES],
    len: usize,
}

impl Changes {
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn iter(&self) -> impl Iterator<Item = (Pos, u16)> {
        self.changes[..self.len].iter().copied()
    }
}

/// Changes that belong together, on top of a world that stays as it is.
pub struct Draft<'a, W> {
    world: &'a mut W,
    changes: [(Pos, u16); MAX_CHANGES],
    len: usize,
}

impl<W: Blocks> Blocks for Draft<'_, W> {
    fn block(&mut self, at: Pos) -> u16 {
        match self.changes().iter().find(|change| change.0 == at) {
            Some(change) => change.1,
            None if at.is_in_world() => self.world.block(at),
            None => AIR,
        }
    }
}

impl<'a, W: Blocks> Draft<'a, W> {
    pub fn new(world: &'a mut W) -> Self {
        let nowhere = Pos { x: 0, y: 0, z: 0 };
        Self {
            world,
            changes: [(nowhere, AIR); MAX_CHANGES],
            len: 0,
        }
    }

    fn changes(&self) -> &[(Pos, u16)] {
        &self.changes[..self.len]
    }

    pub fn finish(self) -> Changes {
        Changes {
            changes: self.changes,
            len: self.len,
        }
    }

    fn set(&mut self, at: Pos, state: u16) {
        let known = self.changes().iter().position(|change| change.0 == at);
        if !at.is_in_world() || known.is_none() && self.len == MAX_CHANGES {
            return;
        }
        self.changes[known.unwrap_or(self.len)] = (at, state);
        self.len += usize::from(known.is_none());
    }

    /// Breaks a block, and everything that can't stay without it.
    pub fn remove(&mut self, at: Pos) {
        let state = self.block(at);
        self.clear(at);
        if let Some(partner) = self.partner(at, state) {
            self.clear(partner);
        }
        if let Some((other, single)) = self.other_half_of_chest(at, state) {
            self.set(other, single);
        }
        self.settle();
    }

    /// The other half of a door, bed or tall plant.
    fn partner(&mut self, at: Pos, state: u16) -> Option<Pos> {
        let block = Block::of(state);
        let partner = match (
            block.get(state, Property::Tall),
            block.get(state, Property::Part),
            block.facing(state),
        ) {
            (Some(0), ..) => at.next(Down),
            (Some(_), ..) => at.next(Up),
            (_, Some(0), Some(facing)) => at.next(facing.opposite()),
            (_, Some(_), Some(facing)) => at.next(facing),
            _ => return None,
        };
        Block::of(self.block(partner)).is(block).then_some(partner)
    }

    /// Puts a block somewhere without asking, and adapts what is around it.
    pub fn put(&mut self, at: Pos, state: u16) {
        self.set(at, state);
        self.settle();
    }

    /// Lets a block that has fallen take its place.
    pub fn land(&mut self, at: Pos, state: u16) {
        let is_wet = is_wet(self.block(at));
        self.set(at, hardened(state).filter(|_| is_wet).unwrap_or(state));
        self.settle();
    }

    /// Lets a tool turn a block into another one, if that works from this side.
    pub fn change(&mut self, click: &Click, &Change(from, to, way): &Change) {
        let at = click.at;
        let state = self.block(at);
        match way {
            Way::Alike => {
                let chest = self.other_half_of_chest(at, state).map(|half| half.0);
                let other = self.partner(at, state).or(chest);
                for at in [Some(at), other].into_iter().flatten() {
                    let state = self.block(at);
                    self.set(at, state - from + to);
                }
            }
            Way::Open if click.face == Down || self.block(at.next(Up)) != AIR => return,
            Way::Open | Way::Roots => self.set(at, to),
        }
        self.settle();
    }

    /// Leaves air, or the water that was in the block.
    fn clear(&mut self, at: Pos) {
        let state = self.block(at);
        self.set(at, without(state));
    }

    /// The other half of a double chest, and its state as a single one.
    fn other_half_of_chest(&mut self, at: Pos, state: u16) -> Option<(Pos, u16)> {
        let other = at.next(direction_of_other_half(state)?);
        let block = Block::of(state);
        let state = self.block(other);
        let same = Block::of(state).is(block);
        same.then(|| (other, block.with(state, Property::Chest, 0)))
    }

    /// Opens, closes or flips the clicked block. Returns whether the click had a purpose.
    pub fn interact(&mut self, click: &Click) -> bool {
        let state = self.block(click.at);
        let block = Block::of(state);
        if !block.has(flags::SWITCH) {
            return block.has(flags::MENU);
        }
        let property = match block.info(Property::Open) {
            Some(_) => Property::Open,
            None => Property::Powered,
        };
        let new = 1 - block.get(state, property).unwrap_or(FALSE);
        let mut state = block.with(state, property, new);
        if block.rule == Rule::Gate
            && new == TRUE
            && block.facing(state) == Some(click.player().opposite())
        {
            state = block.with_facing(state, click.player()); // gates open away from the player
        }
        self.set(click.at, state);
        if let Some(half) = block.get(state, Property::Tall) {
            let other = click.at.next(if half == 0 { Down } else { Up });
            let other_state = self.block(other);
            if Block::of(other_state).is(block) {
                self.set(other, block.with(other_state, property, new));
            }
        }
        self.settle(); // what hangs on a trapdoor, for example
        true
    }

    /// Places the block that belongs to an item. Leaves no changes if that is not possible.
    pub fn place(&mut self, item: i32, click: &Click) {
        let index = usize::try_from(item).ok().and_then(|i| ITEMS.get(i));
        let Some(block) = index.and_then(|&i| BLOCKS.get(usize::from(i))) else {
            return;
        };
        let target = self.block(click.at);
        if let Some(more) = add_to(block, target, Some(click)) {
            self.set(click.at, more);
            return;
        }
        let at = if is_replaceable(target) {
            click.at
        } else {
            click.at.next(click.face)
        };
        let old = self.block(at);
        if let Some(more) = add_to(block, old, None) {
            self.set(at, more);
            return;
        }
        if !at.is_in_world() || !is_replaceable(old) {
            return;
        }
        let Some(state) = self.oriented(block, click, at) else {
            return;
        };
        let block = Block::of(state); // a sign or torch at a wall is a different block
        let water = if old == WATER { TRUE } else { FALSE };
        let state = block.with(state, Property::Waterlogged, water);
        let state = hardened(state).filter(|_| is_wet(old)).unwrap_or(state);

        let fits = match block.soil {
            0 => self.is_held(at, state),
            _ => self.can_grow(at, state),
        };
        if !fits {
            return;
        }
        let (state, second) = if block.info(Property::Tall).is_some() {
            let upper = block.with(state, Property::Tall, 0);
            let lower = block.with(state, Property::Tall, 1);
            (lower, Some((at.next(Up), upper)))
        } else if block.info(Property::Part).is_some() {
            let head = block.with(state, Property::Part, 0);
            let foot = block.with(state, Property::Part, 1);
            (foot, Some((at.next(click.player()), head)))
        } else {
            (state, None)
        };
        if let Some((other, other_state)) = second {
            let old = self.block(other);
            if !other.is_in_world() || !is_replaceable(old) {
                return;
            }
            let water = if old == WATER { TRUE } else { FALSE };
            self.set(other, block.with(other_state, Property::Waterlogged, water));
        }
        let state = self.joined_to_chest(at, state);
        self.set(at, state);
        self.settle();
    }

    /// The state of a new block, as far as it depends on the click.
    fn oriented(&mut self, block: &'static Block, click: &Click, at: Pos) -> Option<u16> {
        use Property::{
            Axis, Bell, Face, Half, Hanging, Hinge, Persistent, Pointing, Rails, Rotation, Slab,
        };
        let (face, player) = (click.face, click.player());
        let mut block = block;
        if block.wall != NONE {
            match face {
                Down if block.rule != Rule::HangingSign => return None,
                Up if block.rule == Rule::HangingSign => return None,
                Down | Up => {}
                _ => block = &BLOCKS[usize::from(block.wall)],
            }
        }
        let mut state = block.default;
        let turn = |angle| segment(angle, 16) as u8;
        match block.rule {
            Rule::Front if block.directions().len() == 6 => {
                state = block.with_facing(state, click.look().opposite());
            }
            Rule::Front if block.need == Need::Jungle && face.is_horizontal() => {
                state = block.with_facing(state, face.opposite());
            }
            Rule::Front => state = block.with_facing(state, player.opposite()),
            Rule::Away | Rule::Gate | Rule::Stairs => state = block.with_facing(state, player),
            Rule::Side => state = block.with_facing(state, face),
            Rule::Look => state = block.with_facing(state, click.look()),
            Rule::Anvil => state = block.with_facing(state, player.clockwise()),
            Rule::Hopper => {
                let out = if face.is_horizontal() {
                    face.opposite()
                } else {
                    Down
                };
                state = block.with_facing(state, out);
            }
            Rule::Trapdoor => {
                let front = if face.is_horizontal() {
                    face
                } else {
                    player.opposite()
                };
                state = block.with_facing(state, front);
            }
            Rule::HangingSign if face.is_horizontal() => {
                state = block.with_facing(state, face.clockwise());
            }
            Rule::Sign | Rule::HangingSign => {
                state = block.with(state, Rotation, turn(click.yaw + 180.0));
            }
            Rule::Vine => {
                let property = face.opposite().property();
                block.info(property)?;
                let old = self.block(at);
                if block.is(Block::of(old)) {
                    state = old; // it can cover several sides
                }
                state = block.with(state, property, TRUE);
                if state == old {
                    return None;
                }
            }
            Rule::Plain => state = block.with(state, Rotation, turn(click.yaw)),
            Rule::Fence | Rule::WoodenFence | Rule::Pane | Rule::Wall => {}
        }
        let upper = click.is_in_upper_half();
        let hangs = face == Down;
        for &PropertyInfo(property, ..) in block.properties {
            let value = match property {
                Axis => face.axis(),
                Half | Slab => u8::from(!upper),
                Face => {
                    if face.is_horizontal() {
                        state = block.with_facing(state, face);
                    } else {
                        state = block.with_facing(state, player);
                    }
                    [2, 0, 1, 1, 1, 1][face as usize]
                }
                Bell => {
                    let side = if face.is_horizontal() {
                        face.opposite()
                    } else {
                        player
                    };
                    state = block.with_facing(state, side);
                    [1, 0, 2, 2, 2, 2][face as usize]
                }
                Hanging => u8::from(!hangs),
                Pointing => u8::from(hangs),
                Persistent => TRUE,
                Rails => u8::from(player.axis() == 0),
                Hinge => self.hinge(block, click, at),
                _ => continue,
            };
            state = block.with(state, property, value);
        }
        Some(state)
    }

    /// Doors next to each other open to different sides. Otherwise the click decides.
    fn hinge(&mut self, block: &Block, click: &Click, at: Pos) -> u8 {
        let right = click.player().clockwise();
        let mut is_door = |side| Block::of(self.block(at.next(side))).is(block);
        match (is_door(right.opposite()), is_door(right)) {
            (true, false) => return 1,
            (false, true) => return 0,
            _ => {}
        }
        let is_right = match click.player() {
            North => click.cursor[0] > 0.5,
            South => click.cursor[0] < 0.5,
            West => click.cursor[2] < 0.5,
            _ => click.cursor[2] > 0.5,
        };
        u8::from(is_right)
    }

    /// Joins a new chest with a single one beside it.
    fn joined_to_chest(&mut self, at: Pos, state: u16) -> u16 {
        let block = Block::of(state);
        let (Some(0), Some(facing)) = (block.get(state, Property::Chest), block.facing(state))
        else {
            return state;
        };
        for (side, own, others) in [
            (facing.clockwise(), 1, 2),
            (facing.clockwise().opposite(), 2, 1),
        ] {
            let other = at.next(side);
            let found = self.block(other);
            if Block::of(found).is(block)
                && block.facing(found) == Some(facing)
                && block.get(found, Property::Chest) == Some(0)
            {
                self.set(other, block.with(found, Property::Chest, others));
                return block.with(state, Property::Chest, own);
            }
        }
        state
    }

    /// Adapts blocks to their neighbours, in and around the changed places.
    fn settle(&mut self) {
        let first = self.len;
        let mut i = 0;
        while i < self.len {
            let (at, state) = self.changes[i];
            i += 1;
            // Of what changes here, only what is gone matters for others, and vines with fewer sides.
            let is_vine = Block::of(state).rule == Rule::Vine;
            if i > first && !is_vine && !matches!(state, AIR | WATER) {
                continue;
            }
            let around = [North, East, South, West, Down, Up].map(Some);
            for side in [None].into_iter().chain(around) {
                let at = side.map_or(at, |side| at.next(side));
                let old = self.block(at);
                // In the original game, candles stay where they are.
                let is_candle = Block::of(old).need == Need::Middle
                    && Block::of(old).info(Property::Amount).is_some();
                let lost = side.is_some_and(|side| support(old) == Some(side.opposite()))
                    && !is_candle
                    && !self.is_held(at, old);
                let new = match lost {
                    true => without(old),
                    false => self.connected(at, old),
                };
                if new != old {
                    self.set(at, new);
                }
            }
        }
    }

    /// Whether a block that isn't a plant has something to hold on to.
    fn is_held(&mut self, at: Pos, state: u16) -> bool {
        let block = Block::of(state);
        if block.rule == Rule::Vine {
            return self.held_vines(at, state) == state;
        }
        let Some(side) = support(state) else {
            return true;
        };
        let other = self.block(at.next(side));
        let other_block = Block::of(other);
        if block.get(state, Property::Tall) == Some(0) {
            return other_block.is(block) && other_block.get(other, Property::Tall) == Some(1);
        }
        let is_whole = || is_firm(other, side.opposite());
        let has_middle = || is_firm_in_the_middle(other, side.opposite());
        let has_rim = || {
            let is_pot = matches!(other_block.default, COMPOSTER | CAULDRON | WATER_CAULDRON);
            side == Down && (is_pot || other_block.rule == Rule::Hopper)
        };
        match block.need {
            Need::Nothing => true,
            Need::Anything => other != AIR,
            // Signs also stand on signs, and kelp on kelp, although one can go through them.
            Need::Solid => other_block.has(flags::SOLID) || other_block.need == Need::Solid,
            Need::Middle => is_whole() || has_middle(),
            Need::Rim => is_whole() || has_rim(),
            Need::RimOrMiddle => is_whole() || has_middle() || has_rim(),
            Need::Whole => {
                let is_leaves = other_block.info(Property::Persistent).is_some();
                let is_ceiling = side == Up && block.is(Block::of(BELL));
                is_whole() || is_leaves && block.default == SNOW || is_ceiling && has_middle()
            }
            Need::Kin => is_whole() || other_block.need == Need::Kin,
            Need::Jungle => {
                let wood = [
                    JUNGLE_LOG,
                    JUNGLE_WOOD,
                    STRIPPED_JUNGLE_LOG,
                    STRIPPED_JUNGLE_WOOD,
                ];
                wood.iter().any(|&log| other_block.is(Block::of(log)))
            }
            Need::Water => {
                let is_ice = matches!(other_block.default, ICE | PACKED_ICE | BLUE_ICE);
                is_ice || other == WATER || !other_block.is(Block::of(WATER)) && is_wet(other)
            }
        }
    }

    /// What is left of vines, or of something else that covers the sides of blocks.
    fn held_vines(&mut self, at: Pos, mut state: u16) -> u16 {
        let block = Block::of(state);
        let above = self.block(at.next(Up));
        let mut is_empty = true;
        for side in Direction::ALL {
            let property = side.property();
            if block.get(state, property) != Some(TRUE) {
                continue;
            }
            let hangs = block.default == VINE
                && block.is(Block::of(above))
                && block.get(above, property) == Some(TRUE);
            if hangs && side != Up || is_firm(self.block(at.next(side)), side.opposite()) {
                is_empty = false;
            } else {
                state = block.with(state, property, FALSE);
            }
        }
        if is_empty { without(state) } else { state }
    }

    /// Whether a plant can stay in a place.
    pub fn can_grow(&mut self, at: Pos, plant: u16) -> bool {
        let block = Block::of(plant);
        let below = at.next(Down);
        let ground = self.block(below);
        if block.get(plant, Property::Tall) == Some(0) {
            let lower = Block::of(ground).get(ground, Property::Tall) == Some(1);
            return lower && Block::of(ground).is(block);
        }
        let mut around =
            |at: Pos, is: fn(u16) -> bool| SIDES.iter().any(|&side| is(self.block(at.next(side))));
        let is_free = match block.default {
            CACTUS => {
                !around(at, |state| {
                    let block = Block::of(state);
                    block.has(flags::SOLID) || block.default == LAVA
                }) && Block::of(self.block(at.next(Up))).default != WATER
            }
            SUGAR_CANE if !Block::of(ground).is(block) => around(below, |state| {
                is_wet(state) || Block::of(state).default == FROSTED_ICE
            }),
            _ => true,
        };
        is_free && Block::of(ground).holds(block)
    }

    /// The state of a block after looking at its neighbours.
    fn connected(&mut self, at: Pos, mut state: u16) -> u16 {
        if let Some(concrete) = hardened(state) {
            let around = [Up, North, South, West, East];
            let is_wet = around.iter().any(|&side| is_wet(self.block(at.next(side))));
            return if is_wet { concrete } else { state };
        }
        if matches!(state, FARMLAND..=WET_FARMLAND | DIRT_PATH) {
            let above = Block::of(self.block(at.next(Up)));
            let is_covered = above.has(flags::SOLID) && above.rule != Rule::Gate;
            return if is_covered { DIRT } else { state };
        }
        let block = Block::of(state);
        if block.soil != 0 && !self.can_grow(at, state) {
            return without(state);
        }
        if let Some(stem) = stem_without_fruit(block.default) {
            let fruit = block.facing(state).map(|side| self.block(at.next(side)));
            return if fruit == Some(stem.0) { state } else { stem.1 };
        }
        match block.rule {
            Rule::Vine => self.held_vines(at, state),
            Rule::Stairs => {
                let shape = self.stairs_shape(at, state, block);
                block.with(state, Property::Stairs, shape)
            }
            Rule::Fence | Rule::WoodenFence | Rule::Pane => {
                for side in SIDES {
                    let other = self.block(at.next(side));
                    let connected = connects(block.rule, other, side);
                    state = block.with(state, side.property(), u8::from(!connected));
                }
                state
            }
            Rule::Wall => {
                let above = self.block(at.next(Up));
                let above_block = Block::of(above);
                let mut connected = [false; 4];
                for (side, connected) in SIDES.into_iter().zip(&mut connected) {
                    *connected = connects(block.rule, self.block(at.next(side)), side);
                    let covered = above_block.has(flags::FULL)
                        || above_block.rule == Rule::Wall
                            && above_block.get(above, side.property()) != Some(0);
                    let height = u8::from(*connected) + u8::from(*connected && covered);
                    state = block.with(state, side.property(), height);
                }
                let straight = matches!(
                    connected,
                    [true, false, true, false] | [false, true, false, true]
                );
                let post_above = match above_block.rule {
                    Rule::Wall => above_block.get(above, Property::Up) == Some(TRUE),
                    _ => above != AIR && !above_block.has(flags::FULL),
                };
                let post = !straight || post_above;
                block.with(state, Property::Up, u8::from(!post))
            }
            _ => state,
        }
    }

    /// Stairs that meet at a corner change their shape.
    fn stairs_shape(&mut self, at: Pos, state: u16, block: &Block) -> u8 {
        let Some(facing) = block.facing(state) else {
            return 0;
        };
        let half = block.get(state, Property::Half);
        // The direction of stairs in the same half.
        let mut direction = |side: Direction| {
            let other = self.block(at.next(side));
            let other_block = Block::of(other);
            let fits =
                other_block.rule == Rule::Stairs && other_block.get(other, Property::Half) == half;
            other_block.facing(other).filter(|_| fits)
        };
        let left = facing.clockwise().opposite();
        for (side, first_shape) in [(facing, 3), (facing.opposite(), 1)] {
            let Some(other) = direction(side) else {
                continue;
            };
            // No corner if the stairs just go on in the other direction.
            let beside = if first_shape == 3 {
                other.opposite()
            } else {
                other
            };
            if other.axis() != facing.axis() && direction(beside) != Some(facing) {
                return first_shape + u8::from(other != left);
            }
        }
        0
    }
}

/// What is left in the place of a block that breaks: air, or the water that it stood in.
fn without(state: u16) -> u16 {
    let is_water = Block::of(state).is(Block::of(WATER));
    if is_wet(state) && !is_water {
        WATER
    } else {
        AIR
    }
}

/// The side at which a block holds on to another one, if it has to.
fn support(state: u16) -> Option<Direction> {
    let block = Block::of(state);
    let get = |property| block.get(state, property);
    let behind = block.facing(state).map(Direction::opposite);
    if block.need == Need::Nothing {
        return None;
    }
    if let Some(face) = get(Property::Face) {
        return [Some(Down), behind, Some(Up)][usize::from(face)];
    }
    let hangs = block.has(flags::HANGING)
        || get(Property::Hanging) == Some(TRUE)
        || get(Property::Pointing) == Some(1);
    match (hangs, get(Property::Bell), block.rule) {
        (true, ..) | (_, Some(1), _) => Some(Up),
        (_, Some(2..), _) => block.facing(state),
        _ if block.need == Need::Jungle => block.facing(state),
        (_, _, Rule::Side) => behind,
        _ => Some(Down),
    }
}

/// The fruit that a stem holds, and the state of the stem without it.
fn stem_without_fruit(stem: u16) -> Option<(u16, u16)> {
    const RIPE: u16 = 7;
    match stem {
        ATTACHED_MELON_STEM => Some((MELON, MELON_STEM + RIPE)),
        ATTACHED_PUMPKIN_STEM => Some((PUMPKIN, PUMPKIN_STEM + RIPE)),
        _ => None,
    }
}

/// Whether no light from above gets through a block.
pub fn gives_shade(state: u16) -> bool {
    let block = Block::of(state);
    if let Some(slab) = block.get(state, Property::Slab) {
        return slab > 0; // the lower half is enough
    }
    match block.rule {
        Rule::Stairs => block.get(state, Property::Half) == Some(1),
        _ => block.has(flags::SHADE),
    }
}

/// The sides through which water can get into a block and out of it, one bit for each direction.
pub fn open_sides(state: u16) -> u8 {
    const ALL: u8 = 0b11_1111;
    let block = Block::of(state);
    let get = |property| block.get(state, property);
    let facing = block.facing(state);
    let is_upper = get(Property::Half) == Some(0);
    let end = if is_upper { Up } else { Down };
    let closed = match block.rule {
        _ if block.has(flags::SEALED) => return 0,
        Rule::Stairs => {
            let front = facing.unwrap_or(North);
            // Outer corners have no side that is closed.
            let (back, side) = match get(Property::Stairs) {
                Some(1) => (Some(front), Some(front.clockwise().opposite())),
                Some(2) => (Some(front), Some(front.clockwise())),
                Some(0) => (Some(front), None),
                _ => (None, None),
            };
            [Some(end), back, side]
        }
        Rule::Trapdoor if get(Property::Open) == Some(TRUE) => {
            [facing.map(Direction::opposite), None, None]
        }
        Rule::Trapdoor => [Some(end), None, None],
        _ => match get(Property::Slab) {
            Some(0) => [Some(Up), None, None],
            Some(1) => [Some(Down), None, None],
            Some(_) => return 0,
            None if block.has(flags::SEALED_BELOW) => [Some(Down), None, None],
            None if block.has(flags::SEALED_BACK) => [facing.map(Direction::opposite), None, None],
            None => [None; 3],
        },
    };
    let bits = closed.into_iter().flatten();
    bits.fold(ALL, |open, side| open & !(1 << side as u8))
}

/// Whether a side of a block is firm everywhere, so that anything can be attached to it.
fn is_firm(state: u16, side: Direction) -> bool {
    /// Snow that is as high as a block.
    const HIGH_SNOW: u16 = SNOW + 7;
    let block = Block::of(state);
    if block.get(state, Property::Hinge).is_some() {
        // Only the outside of a door.
        return block.get(state, Property::Open) == Some(FALSE)
            && block.facing(state) == Some(side.opposite());
    }
    let is_leaves = block.info(Property::Persistent).is_some();
    let is_whole = block.has(flags::FULL) || block.has(flags::OPAQUE) || state == HIGH_SNOW;
    !is_leaves && (is_whole || open_sides(state) >> side as u8 & 1 == 0)
}

/// Whether the middle of a side is firm, at the top or the bottom of a block that is not whole.
fn is_firm_in_the_middle(state: u16, side: Direction) -> bool {
    let block = Block::of(state);
    let is_leaves = block.info(Property::Persistent).is_some();
    let is_slab = block.info(Property::Slab).is_some();
    match block.rule {
        Rule::Gate => side == Up && block.get(state, Property::Open) == Some(FALSE),
        Rule::Stairs | Rule::Trapdoor | Rule::Away => false,
        _ if is_leaves || is_slab => false,
        _ => block.has(flags::SOLID) && block.height >= if side == Up { 16 } else { 1 },
    }
}

/// How bright a block is, from 0 to 15.
pub fn light(state: u16) -> u8 {
    let row = LIGHTS.partition_point(|&(_, last, _)| last < state);
    let row = LIGHTS.get(row).filter(|&&(first, ..)| first <= state);
    row.map_or(0, |&(.., light)| light)
}

/// Whether a fence, wall or pane connects to its neighbour `other` at `side`.
fn connects(rule: Rule, other: u16, side: Direction) -> bool {
    let block = Block::of(other);
    match (rule, block.rule) {
        (Rule::WoodenFence, Rule::WoodenFence) | (Rule::Fence, Rule::Fence) => true,
        (Rule::Pane | Rule::Wall, Rule::Pane | Rule::Wall) => true,
        (Rule::Pane, Rule::Gate) => false,
        (_, Rule::Gate) => block
            .facing(other)
            .is_some_and(|facing| facing.axis() != side.axis()),
        (_, Rule::Stairs) => block.facing(other) == Some(side.opposite()),
        _ => block.has(flags::FULL) || block.get(other, Property::Slab) == Some(2),
    }
}

/// Where the other half of a double chest is.
pub fn direction_of_other_half(chest: u16) -> Option<Direction> {
    let block = Block::of(chest);
    let right = block.facing(chest)?.clockwise();
    match block.get(chest, Property::Chest)? {
        1 => Some(right),
        2 => Some(right.opposite()),
        _ => None,
    }
}

/// Whether another block can take the place of this one.
pub fn is_replaceable(state: u16) -> bool {
    let block = Block::of(state);
    block.has(flags::REPLACEABLE) && block.get(state, Property::Amount).is_none_or(|n| n == 0)
}

/// Puts another slab, candle or layer into the place of the same block, if there is space.
///
/// `click` is set if that block itself was clicked, and not one beside it.
fn add_to(block: &Block, state: u16, click: Option<&Click>) -> Option<u16> {
    if !block.is(Block::of(state)) {
        return None;
    }
    if let Some(slab) = block.get(state, Property::Slab) {
        let open = click.is_none_or(|click| {
            let upper = click.cursor[1] > 0.5;
            match slab {
                0 => click.face == Down || click.face != Up && !upper,
                _ => click.face == Up || click.face != Down && upper,
            }
        });
        return (slab < 2 && open).then(|| block.with(state, Property::Slab, 2));
    }
    let &PropertyInfo(_, count, _) = block.info(Property::Amount)?;
    let amount = block.get(state, Property::Amount)?;
    (amount + 1 < count).then(|| block.with(state, Property::Amount, amount + 1))
}

/// Whether a block is water, or stands in water.
pub fn is_wet(state: u16) -> bool {
    use crate::generated::ids::block::*;
    let block = Block::of(state);
    let plants = [KELP, KELP_PLANT, SEAGRASS, TALL_SEAGRASS, BUBBLE_COLUMN];
    block.is(Block::of(WATER))
        || block.get(state, Property::Waterlogged) == Some(TRUE)
        || plants.iter().any(|&plant| block.is(Block::of(plant)))
}

/// Whether players can hold on to a block and don't fall.
pub fn is_climbable(state: u16) -> bool {
    use crate::generated::ids::block::*;
    let kinds = [
        LADDER,
        VINE,
        SCAFFOLDING,
        COBWEB,
        POWDER_SNOW,
        CAVE_VINES,
        CAVE_VINES_PLANT,
        TWISTING_VINES,
        TWISTING_VINES_PLANT,
        WEEPING_VINES,
        WEEPING_VINES_PLANT,
    ];
    let block = Block::of(state);
    kinds.iter().any(|&kind| block.is(Block::of(kind)))
}

/// The item that places a block, for picking it with the middle mouse button.
pub fn item_for(state: u16) -> Option<i32> {
    let index = Block::index(state) as u16;
    let find = |index: u16| ITEMS.iter().position(|&block| block == index);
    let at_wall = || {
        let standing = BLOCKS.iter().position(|block| block.wall == index)?;
        find(standing as u16)
    };
    Some(find(index).or_else(at_wall)? as i32)
}
