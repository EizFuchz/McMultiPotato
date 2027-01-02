//! How blocks are placed, broken and used.
//!
//! The generated table in [`crate::generated::blocks`] has the facts about every block. The rules
//! here follow the original game where that matters for building, without redstone.

use crate::{
    falling::hardened,
    generated::{
        blocks::{BLOCKS, BURNING, HOLDS, ITEMS, LIGHTS, SCHEMAS, SIDE_KINDS, SIDES as SIDE_LISTS},
        ids::block::*,
    },
    items::{Change, Way},
    mining::{Drops, Random},
    terrain::MIN_Y,
    view,
};

/// Stands for "no block" in the generated tables.
pub const NONE: u16 = u16::MAX;

pub mod flags {
    /// Another block can take its place without breaking it first.
    pub const REPLACEABLE: u32 = 1;
    /// Players can't walk through it.
    pub const SOLID: u32 = 2;
    /// It always needs a block above it.
    pub const HANGING: u32 = 4;
    /// Fences connect to all of its sides.
    pub const FULL: u32 = 8;
    /// A click opens or closes it, or flips it.
    pub const SWITCH: u32 = 16;
    /// A click opens a window in the original game.
    pub const MENU: u32 = 32;
    /// It only drops something for the right tool.
    pub const NEEDS_TOOL: u32 = 64;
    /// It is lower than a whole block. Nothing that falls on it can stay there.
    pub const LOW: u32 = 128;
    /// It is whole and lets nothing through. A chest below it stays closed.
    pub const OPAQUE: u32 = 256;
    /// A growing tree takes its place.
    pub const GIVES_WAY: u32 = 512;
    pub const LOG: u32 = 1024;
    /// No light from above gets through. See [`gives_shade`](super::gives_shade).
    pub const SHADE: u32 = 2048;
    /// Water and lava wash it away.
    pub const WASHED: u32 = 4096;
    /// Water doesn't get out through any side when it is waterlogged. See
    /// [`open_sides`](super::open_sides).
    pub const SEALED: u32 = 8192;
    pub const SEALED_BELOW: u32 = 16384;
    pub const SEALED_BACK: u32 = 32768;
    /// Redstone dust connects to it.
    pub const SIGNAL: u32 = 65536;
    /// Water or lava.
    pub const LIQUID: u32 = 262144;
    /// Fences and walls don't connect to it, although it is firm.
    pub const APART: u32 = 131072;
    /// Players can write on it.
    pub const SIGN: u32 = 524288;
    /// Rain doesn't get through. See [`stops_rain`](super::stops_rain).
    pub const ROOF: u32 = 1048576;
    /// Lava can light it. That is not the same as what [`burning`](super::burning) tells.
    pub const CATCHES: u32 = 2097152;
    /// Endermen take it.
    pub const CARRIED: u32 = 4194304;
    /// It can give signals to others. See [`signals`](crate::signals).
    pub const SENDS: u32 = 8388608;
    /// Signals change something about it.
    pub const HEARS: u32 = 16777216;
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
    /// It connects to others like itself, and has rules of its own about what holds it.
    Chorus,
    Fence,
    /// It covers what burns beside it, if there is nothing below.
    Fire,
    Gate,
    HangingSign,
    Hopper,
    /// Its sides look different where there is no other one.
    Mushroom,
    Pane,
    Scaffolding,
    Sign,
    Stairs,
    Trapdoor,
    Tripwire,
    Vine,
    Wall,
    Wire,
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
    /// Something at the height of its bottom.
    Top,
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
    Attached,
    Axis,
    Bell,
    Berries,
    Bites,
    Bottom,
    Chest,
    Distance,
    Down,
    East,
    /// Whether a hopper moves things.
    Enabled,
    Face,
    Facing,
    Half,
    Hanging,
    Hinge,
    InWall,
    Instrument,
    /// Those of bamboo.
    Leaves,
    Level,
    Lit,
    Moisture,
    North,
    Note,
    Open,
    Orientation,
    Part,
    Persistent,
    Pointing,
    /// The strength of a signal.
    Power,
    Powered,
    Rails,
    Rotation,
    Signal,
    Slab,
    Snowy,
    South,
    Stage,
    Stairs,
    /// How far away a log is that holds these leaves. 0 stands for one step.
    Steps,
    Tall,
    /// Whether it is the lowest part of hanging moss.
    Tip,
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
    pub flags: u32,
    /// What a note block sounds like on top of it, or below it if it is a head.
    pub instrument: u8,
    /// How high the things are that stand on it, in 1/16 of a block. 0 if they fall through it.
    pub height: u8,
    /// The kind of its sides, or where the list for its states is. See `sides_of`.
    pub sides: u16,
    /// The group of plants that it is in, as far as what they stand on. 0 for none.
    pub soil: u8,
    /// Which groups of plants it holds, as an index of [`HOLDS`].
    pub holds: u8,
    /// How well it burns, as an index of [`BURNING`].
    pub burning: u8,
    /// Which properties it has, as an index of [`SCHEMAS`].
    pub schema: u8,
    /// In hundredths. [`NONE`] means that players can't break it.
    pub hardness: u16,
    /// How much of an explosion it holds, in tenths. That is also the most that fits here.
    pub resistance: u8,
    /// The groups it is in that tools differ on, one bit each.
    pub groups: u16,
    pub drops: Drops,
}

/// How many states share an entry in [`STARTS`].
const GROUP: usize = 16;

/// The number of the block that every 16th state belongs to. From there it is not far to the right
/// one, and this is needed all the time.
static STARTS: [u16; (crate::generated::ids::BLOCK_STATES as usize).div_ceil(GROUP)] = {
    let mut starts = [0; _];
    let (mut group, mut index) = (0, 0);
    while group < starts.len() {
        while index + 1 < BLOCKS.len() && BLOCKS[index + 1].first as usize <= group * GROUP {
            index += 1;
        }
        starts[group] = index as u16;
        group += 1;
    }
    starts
};

impl Block {
    /// The number of the block itself.
    pub fn index(state: u16) -> usize {
        let mut index = usize::from(STARTS[usize::from(state) / GROUP]);
        while BLOCKS
            .get(index + 1)
            .is_some_and(|next| next.first <= state)
        {
            index += 1;
        }
        index
    }

    pub fn of(state: u16) -> &'static Self {
        &BLOCKS[Self::index(state)]
    }

    /// The block that an item places.
    pub fn for_item(item: u16) -> Option<&'static Self> {
        let index = *ITEMS.get(usize::from(item))?;
        BLOCKS.get(usize::from(index))
    }

    pub fn has(&self, flag: u32) -> bool {
        self.flags & flag != 0
    }

    pub fn properties(&self) -> &'static [PropertyInfo] {
        SCHEMAS[usize::from(self.schema)]
    }

    fn info(&self, property: Property) -> Option<&PropertyInfo> {
        self.properties().iter().find(|info| info.0 == property)
    }

    pub fn knows(&self, property: Property) -> bool {
        self.info(property).is_some()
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

    pub fn facing(&self, state: u16) -> Option<Direction> {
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
pub const TRUE: u8 = 0;
pub const FALSE: u8 = 1;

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
    pub(crate) fn clockwise(self) -> Self {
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
    pub fn axis(self) -> u8 {
        match self {
            West | East => 0,
            Down | Up => 1,
            North | South => 2,
        }
    }

    pub fn is_horizontal(self) -> bool {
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
    pub sneaking: bool,
}

impl Click {
    pub fn player(&self) -> Direction {
        Direction::from_yaw(self.yaw)
    }

    /// All directions, beginning with the one that is nearest to where the player looks.
    fn looks(&self) -> [Direction; 6] {
        // The horizontal ones still differ for players who look straight up or down.
        let [x, _, z] = view::direction(self.yaw, 0.0);
        let level = view::direction(0.0, self.pitch)[2];
        let upright = if self.pitch < 0.0 { Up } else { Down };
        let mut beside = [
            (x.abs(), if x > 0.0 { East } else { West }),
            (z.abs(), if z > 0.0 { South } else { North }),
        ];
        if beside[0].0 <= beside[1].0 {
            beside.swap(0, 1);
        }
        let height = view::direction(0.0, self.pitch)[1].abs();
        let [first, second] = beside.map(|(length, side)| (length * level, side));
        let [a, b, c] = if height > first.0 {
            [upright, first.1, second.1]
        } else if height >= second.0 {
            [first.1, upright, second.1]
        } else {
            [first.1, second.1, upright]
        };
        [a, b, c, c.opposite(), b.opposite(), a.opposite()]
    }

    fn look(&self) -> Direction {
        self.looks()[0]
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

/// Most blocks that change at once. The rest of a taller stack of plants follows later.
const MAX_CHANGES: usize = 32;
const _: () = assert!(MAX_CHANGES <= u32::BITS as usize);

/// Blocks that change together.
pub struct Changes {
    changes: [(Pos, u16); MAX_CHANGES],
    len: usize,
    /// Those whose neighbours have to wait, one bit for each.
    open: u32,
}

impl Changes {
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn iter(&self) -> impl Iterator<Item = (Pos, u16)> {
        self.changes[..self.len].iter().copied()
    }

    /// Gives new ends of kelp and vines a random age, which decides how long they can get.
    pub fn vary_ages(&mut self, random: &mut Random) {
        for (_, state) in &mut self.changes[..self.len] {
            if matches!(*state, KELP | TWISTING_VINES | WEEPING_VINES) {
                *state += random.below(25) as u16;
            }
        }
    }

    /// Whether [`Draft::look_again`] has to be called for the place of the change with a number.
    pub fn is_unsettled(&self, number: usize) -> bool {
        self.open >> number & 1 != 0
    }
}

/// Changes that belong together, on top of a world that stays as it is.
pub struct Draft<'a, W> {
    world: &'a mut W,
    changes: [(Pos, u16); MAX_CHANGES],
    len: usize,
    /// Those whose neighbours don't know about them yet, one bit for each.
    open: u32,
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
            open: 0,
        }
    }

    fn changes(&self) -> &[(Pos, u16)] {
        &self.changes[..self.len]
    }

    pub fn finish(self) -> Changes {
        Changes {
            changes: self.changes,
            len: self.len,
            open: self.open,
        }
    }

    /// Returns whether there was space for the change.
    fn set(&mut self, at: Pos, state: u16) -> bool {
        let known = self.changes().iter().position(|change| change.0 == at);
        if !at.is_in_world() {
            return true;
        }
        if known.is_none() && self.len == MAX_CHANGES {
            return false;
        }
        let number = known.unwrap_or(self.len);
        self.changes[number] = (at, state);
        self.open |= 1 << number;
        self.len += usize::from(known.is_none());
        true
    }

    /// Goes on with changes that did not fit into the last draft.
    pub fn look_again(&mut self, at: Pos) {
        let state = self.block(at);
        self.set(at, state);
        self.settle();
    }

    /// If a block is still there although what held it is gone, returns the place for
    /// [`Draft::look_again`].
    pub fn unsettled(&mut self, at: Pos) -> Option<Pos> {
        let state = self.block(at);
        let side = support(state);
        let is_unsettled = self.adapted(at, state, side) != state;
        is_unsettled.then(|| side.map_or(at, |side| at.next(side)))
    }

    /// Breaks a block, and everything that can't stay without it.
    pub fn remove(&mut self, at: Pos) {
        let state = self.block(at);
        self.clear(at);
        let below = at.next(Down);
        let young = Block::of(state).default;
        if matches!(young, SUGAR_CANE | CACTUS) && self.block(below) == young {
            // Only what is stored can grow. Wild plants are not, until something about them changes.
            self.set(below, Block::of(young).with(young, Property::Age, 1));
        }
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
        match way {
            Way::Alike => return self.turn_into(at, &Change(from, to, way)),
            Way::Open if click.face == Down || self.block(at.next(Up)) != AIR => return,
            Way::Open | Way::Roots => {
                self.set(at, to);
            }
        }
        self.settle();
    }

    /// Turns a block into one with the same properties, together with the other half of a door or
    /// chest.
    pub fn turn_into(&mut self, at: Pos, &Change(from, to, _): &Change) {
        let state = self.block(at);
        let chest = self.other_half_of_chest(at, state).map(|half| half.0);
        let other = self.partner(at, state).or(chest);
        for at in [Some(at), other].into_iter().flatten() {
            let state = self.block(at);
            self.set(at, state - from + to);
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
        if block.rule == Rule::Wire && (is_cross(state) || is_dot(state)) {
            let new = self.wire(click.at, state, is_cross(state));
            if new != state {
                self.set(click.at, new);
                self.settle();
            }
            return new != state;
        }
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
        self.swing(click.at, state); // and what hangs on a trapdoor, for example
        true
    }

    /// Changes a block together with the other half of a door.
    pub fn swing(&mut self, at: Pos, state: u16) {
        self.set(at, state);
        let block = Block::of(state);
        if let Some(way) = other_half(block, state)
            && Block::of(self.block(at.next(way))).is(block)
        {
            let half = u8::from(way == Down); // 0 is the upper one
            self.set(at.next(way), block.with(state, Property::Tall, half));
        }
        self.settle();
    }

    /// Places the block that belongs to an item. Leaves no changes if that is not possible.
    pub fn place(&mut self, item: i32, click: &Click) {
        let Some(block) = u16::try_from(item).ok().and_then(Block::for_item) else {
            return;
        };
        let target = self.block(click.at);
        if let Some(more) = add_to(block, target, Some(click)) {
            self.put(click.at, more);
            return;
        }
        // The same block again only covers other sides, or goes beside the old one.
        let gives_way = |old: u16| {
            let is_same = block.is(Block::of(old)) && block.rule != Rule::Vine;
            is_replaceable(old)
                && !(is_same && block.has(flags::REPLACEABLE) && !block.has(flags::LIQUID))
        };
        let at = if gives_way(target) {
            click.at
        } else if block.rule == Rule::Scaffolding && block.is(Block::of(target)) {
            self.end_of_scaffolding(click)
        } else {
            click.at.next(click.face)
        };
        let old = self.block(at);
        if let Some(more) = add_to(block, old, None) {
            self.put(at, more);
            return;
        }
        if !at.is_in_world() || !gives_way(old) {
            return;
        }
        let state = match sides(block, click, at) {
            Some(sides) => sides.into_iter().flatten().find_map(|side| {
                let state = self.oriented(block, click, side.opposite(), at)?;
                self.is_held(at, state).then_some(state)
            }),
            None => self.oriented(block, click, click.face, at),
        };
        let Some(state) = state else {
            return;
        };
        let block = Block::of(state); // a sign or torch at a wall is a different block
        let water = if is_source(old) { TRUE } else { FALSE };
        let mut state = block.with(state, Property::Waterlogged, water);
        if block.get(state, Property::Waterlogged) == Some(TRUE) {
            state = block.with(state, Property::Lit, FALSE);
        }
        let fits = match block.default {
            KELP | SEAGRASS => is_source(old),
            BAMBOO | BAMBOO_SAPLING | SPORE_BLOSSOM => !is_wet(old),
            // A click on the front of a ladder doesn't put another one behind it.
            LADDER if at != click.at && block.is(Block::of(target)) => {
                block.facing(target) != Some(click.face)
            }
            _ => true,
        };
        if !fits {
            return;
        }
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
            let water = if is_source(old) { TRUE } else { FALSE };
            self.set(other, block.with(other_state, Property::Waterlogged, water));
        }
        let state = self.joined_to_chest(at, state, click);
        self.set(at, state);
        self.settle();
    }

    /// The first place without scaffolding, in the direction in which a click continues it.
    fn end_of_scaffolding(&mut self, click: &Click) -> Pos {
        const FAR: i32 = 7;
        let direction = match click.face {
            face if click.sneaking => face,
            Up => click.player(),
            _ => Up,
        };
        let mut at = click.at;
        let mut steps = 0;
        while steps < FAR && at.is_in_world() && Block::of(self.block(at)).rule == Rule::Scaffolding
        {
            at = at.next(direction);
            steps += i32::from(direction != Up && direction != Down);
        }
        at
    }

    /// How far scaffolding in a place is from its support. It breaks if that is 7.
    pub(crate) fn scaffolding(&mut self, at: Pos, state: u16) -> u16 {
        let block = Block::of(state);
        let mut distance_of = |at: Pos| {
            let state = self.block(at);
            let distance = Block::of(state).get(state, Property::Distance);
            let distance = distance.filter(|_| Block::of(state).is(block));
            (distance, is_firm(state, Up))
        };
        let (below, is_firm) = distance_of(at.next(Down));
        let mut distance = below.unwrap_or(if is_firm { 0 } else { 7 });
        for side in SIDES {
            if let (Some(other), _) = distance_of(at.next(side)) {
                distance = distance.min(other + 1);
            }
        }
        let is_bottom = distance > 0 && below.is_none();
        let state = block.with(state, Property::Distance, distance);
        block.with(state, Property::Bottom, u8::from(!is_bottom))
    }

    /// The state of a new block, as far as it depends on the click. `face` is the side of the
    /// block that it is attached to.
    fn oriented(
        &mut self,
        block: &'static Block,
        click: &Click,
        face: Direction,
        at: Pos,
    ) -> Option<u16> {
        use Property::{
            Attached, Axis, Bell, Face, Half, Hanging, Hinge, Orientation, Persistent, Pointing,
            Rails, Rotation, Slab,
        };
        let player = click.player();
        let new = block;
        let mut block = block;
        if block.wall != NONE {
            match face {
                Down if block.rule != Rule::HangingSign => return None,
                Up if block.rule == Rule::HangingSign => return None,
                Down | Up => {}
                _ => block = &BLOCKS[usize::from(block.wall)],
            }
        }
        let is_at_wall = !block.is(new);
        let behind = self.block(at.next(face.opposite()));
        if block.default == BAMBOO {
            return self.bamboo(at);
        }
        let is_replaced = at == click.at;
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
            Rule::Side => {
                let (behind, front) = (Block::of(behind), Block::of(behind).facing(behind));
                let flips = block.default == END_ROD && behind.is(block) && front == Some(face);
                // Heads don't fall, but they need a block when they are placed.
                if is_at_wall && block.need == Need::Nothing && behind.has(flags::REPLACEABLE) {
                    return None;
                }
                let front = if flips { face.opposite() } else { face };
                state = block.with_facing(state, front);
            }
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
                let front = if face.is_horizontal() && !is_replaced {
                    face
                } else {
                    player.opposite()
                };
                state = block.with_facing(state, front);
            }
            Rule::HangingSign if face.is_horizontal() => {
                let mut fronts = click.looks().into_iter().map(Direction::opposite);
                state = fronts.find_map(|front| {
                    let across = front.is_horizontal() && front.axis() != click.face.axis();
                    let state = block.with_facing(state, front);
                    (across && self.holds_sign(at, front)).then_some(state)
                })?;
            }
            Rule::HangingSign => {
                let is_attached = click.sneaking || !self.hangs_straight(at, player.axis());
                let rotation = match is_attached {
                    true => turn(click.yaw + 180.0),
                    false => 4 * segment(click.yaw + 180.0, 4) as u8,
                };
                state = block.with(state, Attached, u8::from(!is_attached));
                state = block.with(state, Rotation, rotation);
            }
            Rule::Sign => state = block.with(state, Rotation, turn(click.yaw + 180.0)),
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
            Rule::Scaffolding => state = self.scaffolding(at, state),
            Rule::Fire => state = self.fire(at, state),
            Rule::Wire => state = self.wire(at, state, false),
            Rule::Chorus | Rule::Fence | Rule::Mushroom | Rule::Pane => {}
            Rule::Tripwire | Rule::Wall | Rule::WoodenFence => {}
        }
        let upper = match block.rule {
            Rule::Trapdoor if is_replaced => face != Up,
            _ => click.is_in_upper_half(),
        };
        let hangs = face == Down && block.default != MANGROVE_PROPAGULE;
        for &PropertyInfo(property, ..) in block.properties() {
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
                    let side = if click.face.is_horizontal() {
                        click.face.opposite()
                    } else {
                        player
                    };
                    state = block.with_facing(state, side);
                    [1, 0, 2, 2, 2, 2][face as usize]
                }
                Orientation => {
                    let front = click.look().opposite();
                    let top = match front {
                        Down => player.opposite(),
                        Up => player,
                        _ => Up,
                    };
                    orientation(front, top)
                }
                Hanging => u8::from(!hangs),
                Property::Age if block.default == MANGROVE_PROPAGULE => 4,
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

    /// Bamboo begins as a sapling.
    fn bamboo(&mut self, at: Pos) -> Option<u16> {
        let is_bamboo = |state| Block::of(state).is(Block::of(BAMBOO));
        let age = |state| Block::of(state).get(state, Property::Age);
        let with_age = |age| Block::of(BAMBOO).with(BAMBOO, Property::Age, age);
        let (below, above) = (self.block(at.next(Down)), self.block(at.next(Up)));
        Some(match below {
            BAMBOO_SAPLING => with_age(0),
            _ if is_bamboo(below) => with_age(age(below)?.min(1)),
            _ if is_bamboo(above) => with_age(age(above)?),
            _ => BAMBOO_SAPLING,
        })
    }

    /// Whether a wall holds a hanging sign on one of its sides.
    fn holds_sign(&mut self, at: Pos, front: Direction) -> bool {
        [front.clockwise(), front.clockwise().opposite()]
            .into_iter()
            .any(|side| {
                let other = self.block(at.next(side));
                let block = Block::of(other);
                match (block.rule, block.facing(other)) {
                    (Rule::HangingSign, Some(facing)) => facing.axis() == front.axis(),
                    _ => is_firm(other, side.opposite()),
                }
            })
    }

    /// Whether the chains of a hanging sign go straight up.
    fn hangs_straight(&mut self, at: Pos, axis: u8) -> bool {
        let above = self.block(at.next(Up));
        let block = Block::of(above);
        if block.rule != Rule::HangingSign {
            return is_firm(above, Down);
        }
        let quarters = [South, West, North, East];
        let facing = match block.get(above, Property::Rotation) {
            Some(rotation) if rotation % 4 == 0 => Some(quarters[usize::from(rotation / 4)]),
            _ => block.facing(above),
        };
        facing.is_some_and(|facing| facing.axis() == axis)
    }

    /// The state of redstone dust after looking at its neighbours.
    fn wire(&mut self, at: Pos, state: u16, was_dot: bool) -> u16 {
        const NOTHING: u8 = 2;
        const SIDE: u8 = 1;
        const UPWARDS: u8 = 0;
        let block = Block::of(state);
        let is_wire = |state| block.is(Block::of(state));
        let is_open = !Block::of(self.block(at.next(Up))).has(flags::OPAQUE);
        let ways = SIDES.map(|side| {
            let beside = at.next(side);
            let other = self.block(beside);
            let other_block = Block::of(other);
            let climbs = is_open
                && (other_block.rule == Rule::Trapdoor || carries_wire(other))
                && is_wire(self.block(beside.next(Up)));
            let facing = other_block.facing(other);
            let connects = match other_block.default {
                REPEATER => facing.is_some_and(|facing| facing.axis() == side.axis()),
                OBSERVER => facing == Some(side),
                _ => is_wire(other) || other_block.has(flags::SIGNAL),
            };
            if climbs {
                return if is_firm(other, side.opposite()) {
                    UPWARDS
                } else {
                    SIDE
                };
            }
            let goes_down =
                !other_block.has(flags::OPAQUE) && is_wire(self.block(beside.next(Down)));
            if connects || goes_down { SIDE } else { NOTHING }
        });
        let is_free = ways.map(|way| way == NOTHING);
        let mut state = state;
        for (i, side) in SIDES.into_iter().enumerate() {
            // Without anything beside it, it goes on straight.
            let across = is_free[(i + 1) % 4] && is_free[(i + 3) % 4];
            let is_dot = was_dot && is_free == [true; 4];
            let way = match ways[i] {
                NOTHING if across && !is_dot => SIDE,
                way => way,
            };
            state = block.with(state, side.property(), way);
        }
        state
    }

    /// Whether chorus plants and their flowers can stay in a place.
    fn chorus_stays(&mut self, at: Pos, state: u16) -> bool {
        let is_plant = |state| Block::of(state).rule == Rule::Chorus;
        let is_flower = !is_plant(state);
        let below = self.block(at.next(Down));
        if is_plant(below) || below == END_STONE {
            return true;
        }
        let is_free = below == AIR || !is_flower && self.block(at.next(Up)) == AIR;
        let mut plants = 0;
        for side in SIDES {
            let beside = at.next(side);
            let other = self.block(beside);
            if !is_plant(other) {
                if is_flower && other != AIR {
                    return false;
                }
                continue;
            }
            if !is_free {
                return false;
            }
            let ground = self.block(beside.next(Down));
            if !is_flower && (is_plant(ground) || ground == END_STONE) {
                return true;
            }
            plants += 1;
        }
        is_flower && is_free && plants == 1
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

    /// Joins a new chest with a single one beside it. Sneaking players join it with the one that
    /// they clicked, or with none.
    fn joined_to_chest(&mut self, at: Pos, state: u16, click: &Click) -> u16 {
        let block = Block::of(state);
        let (Some(0), Some(facing)) = (block.get(state, Property::Chest), block.facing(state))
        else {
            return state;
        };
        let (mut state, mut facing) = (state, facing);
        let behind = click.face.opposite();
        if click.sneaking {
            let clicked = self.block(at.next(behind));
            if !behind.is_horizontal() || !block.is(Block::of(clicked)) {
                return state;
            }
            let front = block.facing(clicked).unwrap_or(facing);
            if front.axis() == behind.axis() {
                return state;
            }
            (state, facing) = (block.with_facing(state, front), front);
        }
        for (side, own, others) in [
            (facing.clockwise(), 1, 2),
            (facing.clockwise().opposite(), 2, 1),
        ] {
            let other = at.next(side);
            let found = self.block(other);
            if click.sneaking && side != behind {
                continue;
            }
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

    /// The state of a block after something changed. If that was on the side where it holds on, it
    /// may have to break.
    fn adapted(&mut self, at: Pos, state: u16, changed: Option<Direction>) -> u16 {
        // In the original game, candles stay where they are.
        let is_candle = Block::of(state).need == Need::Middle
            && Block::of(state).info(Property::Amount).is_some();
        let is_lost = changed.is_some()
            && support(state) == changed
            && !is_candle
            && !self.is_held(at, state);
        match is_lost {
            true => without(state),
            false => self.connected(at, state),
        }
    }

    /// Adapts blocks to their neighbours, in and around the changed places.
    fn settle(&mut self) {
        /// Some blocks change several times. The rest has to wait.
        const MAX_STEPS: usize = 2 * MAX_CHANGES;
        let first = self.len;
        for _ in 0..MAX_STEPS {
            let number = self.open.trailing_zeros() as usize;
            if number >= self.len {
                return;
            }
            let (at, state) = self.changes[number];
            // Of what changes here, only what is gone matters for others, and what loses some of
            // its sides.
            let block = Block::of(state);
            let matters =
                matches!(block.rule, Rule::Chorus | Rule::Vine) || block.default == BAMBOO;
            if number >= first && !matters && !matches!(state, AIR | WATER) {
                self.open &= !(1 << number);
                continue;
            }
            let was = if at.is_in_world() {
                self.world.block(at)
            } else {
                AIR
            };
            let around = [North, East, South, West, Down, Up].map(Some);
            for side in [None].into_iter().chain(around) {
                let at = side.map_or(at, |side| at.next(side));
                let old = self.block(at);
                let new = self.adapted(at, old, side.map(Direction::opposite));
                if new != old && !self.set(at, new) {
                    self.open |= 1 << number;
                    return; // the rest has to wait
                }
                if side.is_none() {
                    self.open &= !(1 << number);
                }
            }
            // Redstone dust also connects to dust that is one block higher or lower.
            let is_wire = |state| Block::of(state).rule == Rule::Wire;
            let mut diagonal = SIDES
                .into_iter()
                .flat_map(|side| [(side, Up), (side, Down)]);
            let dust_changed = is_wire(was) || is_wire(state);
            while let Some((side, up)) = diagonal.next().filter(|_| dust_changed) {
                let at = at.next(side).next(up);
                let old = self.block(at);
                if is_wire(old) {
                    let new = self.wire(at, old, is_dot(old));
                    if new != old && !self.set(at, new) {
                        self.open |= 1 << number;
                        return;
                    }
                }
            }
        }
    }

    /// Whether a block that isn't a plant has something to hold on to.
    pub(crate) fn is_held(&mut self, at: Pos, state: u16) -> bool {
        let block = Block::of(state);
        match block.rule {
            Rule::Vine => return self.held_vines(at, state) == state,
            Rule::Fire => return self.fire(at, state) != AIR,
            Rule::Scaffolding => {
                let state = self.scaffolding(at, state);
                return block.get(state, Property::Distance) != Some(7);
            }
            _ if is_chorus(block) => return self.chorus_stays(at, state),
            _ => {}
        }
        let Some(side) = support(state) else {
            return true;
        };
        let other = self.block(at.next(side));
        let other_block = Block::of(other);
        if block.get(state, Property::Tall) == Some(0) {
            return other_block.is(block) && other_block.get(other, Property::Tall) == Some(1);
        }
        let offers = sides_of(other);
        let is_whole = is_firm(other, side.opposite());
        let middle = if side == Up {
            sides::BELOW
        } else {
            sides::MIDDLE
        };
        match block.need {
            Need::Nothing => true,
            Need::Anything => other != AIR,
            Need::Solid => offers & sides::SOLID != 0,
            Need::Top => is_whole || offers & sides::TOP != 0,
            Need::Middle => {
                // Hanging signs can hang below each other.
                let is_sign = block.rule == Rule::HangingSign && other_block.rule == block.rule;
                let is_plant = block.default == CACTUS_FLOWER
                    && (other_block.default == CACTUS || other_block.knows(Property::Moisture));
                offers & middle != 0 || is_sign || is_plant
            }
            Need::Rim if block.rule == Rule::Wire => carries_wire(other),
            Need::Rim => offers & sides::RIM != 0,
            Need::RimOrMiddle => offers & (sides::RIM | middle) != 0,
            Need::Whole => {
                let is_leaves = other_block.knows(Property::Persistent);
                let is_ceiling = side == Up && block.is(Block::of(BELL));
                is_whole || is_leaves && block.default == SNOW || is_ceiling && offers & middle != 0
            }
            Need::Kin => {
                let is_same = match column(block.default) {
                    Some((head, body, _)) => [head, body].contains(&other_block.default),
                    None => other_block.is(block),
                };
                let points = |state| Block::of(state).get(state, Property::Pointing);
                is_whole || is_same && points(other) == points(state)
            }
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
                is_ice || is_source(other)
            }
        }
    }

    /// How fire looks beside its neighbours, or air if none of them keeps it.
    fn fire(&mut self, at: Pos, mut state: u16) -> u16 {
        let block = Block::of(state);
        let below = self.block(at.next(Down));
        let stands = is_firm(below, Up) || burning(below).0 > 0;
        let mut is_kept = stands;
        for side in [North, East, South, West, Up] {
            let covers = !stands && burning(self.block(at.next(side))).0 > 0;
            state = block.with(state, side.property(), u8::from(!covers));
            is_kept |= covers;
        }
        if is_kept { state } else { AIR }
    }

    /// Lights a fire. Leaves no changes if nothing keeps it there.
    pub fn light(&mut self, at: Pos) {
        let state = match self.block(at.next(Down)) {
            SOUL_SAND | SOUL_SOIL => SOUL_FIRE,
            _ => self.fire(at, FIRE),
        };
        if state != AIR {
            self.put(at, state);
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
            let other = self.block(at.next(side));
            let other_block = Block::of(other);
            let is_soft =
                other_block.knows(Property::Persistent) || other_block.default == CHORUS_FLOWER;
            // In the original game, vines below a block depend on the top of that block.
            let face = match side {
                Up if block.default == VINE => Up,
                _ => side.opposite(),
            };
            if hangs && side != Up || is_soft || is_firm(other, face) {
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
        if block.get(plant, Property::Hanging) == Some(TRUE) {
            return Block::of(self.block(at.next(Up))).default == MANGROVE_LEAVES;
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
        if is_chorus(block) && !self.chorus_stays(at, state) {
            return AIR;
        }
        if let Some((head, body, way)) = column(block.default) {
            // Only the end of it can grow.
            let next = Block::of(self.block(at.next(way)));
            let goes_on = next.default == head || next.default == body;
            let new = Block::of(if goes_on { body } else { head });
            let kept = [Property::Berries, Property::Facing, Property::Waterlogged];
            let values = kept.map(|kept| (kept, block.get(state, kept).unwrap_or(u8::MAX)));
            return match new.is(block) {
                true => state,
                false => (values.into_iter()).fold(new.default, |state, (kept, value)| {
                    new.with(state, kept, value)
                }),
            };
        }
        if block.default == BAMBOO_SAPLING {
            let above = Block::of(self.block(at.next(Up)));
            return if above.is(Block::of(BAMBOO)) {
                BAMBOO
            } else {
                state
            };
        }
        if block.default == BAMBOO {
            // It gets thicker from above.
            let above = self.block(at.next(Up));
            let is_thick = Block::of(above).is(block) && block.get(above, Property::Age) == Some(1);
            return if is_thick {
                block.with(state, Property::Age, 1)
            } else {
                state
            };
        }
        if block.knows(Property::Tip) {
            let goes_on = Block::of(self.block(at.next(Down))).is(block);
            return block.with(state, Property::Tip, if goes_on { FALSE } else { TRUE });
        }
        if block.knows(Property::Instrument) {
            let instrument = |state| Block::of(state).instrument;
            let (above, below) = (self.block(at.next(Up)), self.block(at.next(Down)));
            let sound = match (instrument(above), instrument(below)) {
                (head @ FIRST_HEAD.., _) => head,
                (_, FIRST_HEAD..) => 0,
                (_, below) => below,
            };
            return block.with(state, Property::Instrument, sound);
        }
        if block.knows(Property::Signal) {
            let is_hay = Block::of(self.block(at.next(Down))).is(Block::of(HAY_BLOCK));
            return block.with(state, Property::Signal, u8::from(!is_hay));
        }
        if let (Some(2..), Some(facing)) = (block.get(state, Property::Bell), block.facing(state)) {
            let [near, far] = [facing, facing.opposite()]
                .map(|side| is_firm(self.block(at.next(side)), side.opposite()));
            let turned = block.with_facing(state, facing.opposite());
            return match (near, far) {
                (true, true) => block.with(state, Property::Bell, 3),
                (true, false) => block.with(state, Property::Bell, 2),
                (false, true) => block.with(turned, Property::Bell, 2),
                (false, false) => without(state),
            };
        }
        if let Some(stem) = stem_without_fruit(block.default) {
            let fruit = block.facing(state).map(|side| self.block(at.next(side)));
            return if fruit == Some(stem.0) { state } else { stem.1 };
        }
        match block.rule {
            Rule::Vine => self.held_vines(at, state),
            Rule::Fire => self.fire(at, state),
            Rule::Stairs => {
                let shape = self.stairs_shape(at, state, block);
                block.with(state, Property::Stairs, shape)
            }
            Rule::Wire => self.wire(at, state, is_dot(state)),
            Rule::Gate => {
                let Some(facing) = block.facing(state) else {
                    return state;
                };
                let beside = [facing.clockwise(), facing.clockwise().opposite()];
                let mut is_wall = |side| Block::of(self.block(at.next(side))).rule == Rule::Wall;
                let is_in_wall = is_wall(beside[0]) || is_wall(beside[1]);
                block.with(state, Property::InWall, u8::from(!is_in_wall))
            }
            Rule::Mushroom | Rule::Chorus => {
                for side in Direction::ALL {
                    let other = self.block(at.next(side));
                    let is_same = Block::of(other).is(block);
                    let is_connected = match block.rule {
                        Rule::Mushroom if is_same => false,
                        Rule::Mushroom => continue, // it never gets a side back
                        _ => {
                            is_same
                                || is_chorus(Block::of(other))
                                || side == Down && other == END_STONE
                        }
                    };
                    state = block.with(state, side.property(), u8::from(!is_connected));
                }
                state
            }
            Rule::Fence | Rule::WoodenFence | Rule::Pane | Rule::Tripwire => {
                for side in SIDES {
                    let other = self.block(at.next(side));
                    let connected = connects(block.rule, other, side);
                    state = block.with(state, side.property(), u8::from(!connected));
                }
                state
            }
            Rule::Wall => {
                const HIGH: u8 = 2;
                let above = self.block(at.next(Up));
                let above_block = Block::of(above);
                let offers = sides_of(above);
                let mut heights = [0; 4];
                for (i, side) in SIDES.into_iter().enumerate() {
                    if connects(block.rule, self.block(at.next(side)), side) {
                        let is_covered = offers & sides::COVERS << i != 0;
                        heights[i] = 1 + u8::from(is_covered);
                    }
                    state = block.with(state, side.property(), heights[i]);
                }
                let [north, east, south, west] = heights;
                let goes_on = |a: u8, b: u8| (a > 0) == (b > 0);
                let is_end = heights == [0; 4] || !goes_on(north, south) || !goes_on(east, west);
                let is_high = [north, south] == [HIGH; 2] || [east, west] == [HIGH; 2];
                let has_post = above_block.rule == Rule::Wall
                    && above_block.get(above, Property::Up) == Some(TRUE)
                    || is_end
                    || !is_high && offers & sides::COVERS_POST != 0;
                block.with(state, Property::Up, u8::from(!has_post))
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

/// The first instrument of those that belong to heads.
pub const FIRST_HEAD: u8 = 20;

/// For blocks that look for something to hold on to by themselves: the sides that they try, in the
/// order of the original game.
fn sides(block: &Block, click: &Click, at: Pos) -> Option<[Option<Direction>; 7]> {
    let behind = click.face.opposite();
    if block.knows(Property::Bell) {
        let others = [Down, Up].map(|side| behind.is_horizontal().then_some(side));
        let [floor, ceiling] = others;
        return Some([Some(behind), floor, ceiling, None, None, None, None]);
    }
    // The clicked block comes first, and then all directions by how near they are to the look.
    let mut sides = [None; 7];
    sides[0] = (at != click.at).then_some(behind);
    for (side, look) in sides[1..].iter_mut().zip(click.looks()) {
        *side = Some(look);
    }
    let is_plant = matches!(block.default, LADDER | TRIPWIRE_HOOK | COCOA);
    let hangs = block.knows(Property::Hanging) && block.need == Need::Middle;
    if block.wall != NONE {
        // Either all walls come first, or the only other side.
        let other = if block.rule == Rule::HangingSign {
            Up
        } else {
            Down
        };
        let mut known = sides.into_iter().flatten();
        let is_first = known.find(|&side| side != other.opposite()) == Some(other);
        let place = if is_first { 0 } else { 6 };
        let mut walls = sides.into_iter().flatten().filter(|s| s.is_horizontal());
        let new = core::array::from_fn(|i| {
            if i == place {
                Some(other)
            } else {
                walls.next()
            }
        });
        return Some(new);
    }
    if block.knows(Property::Pointing) {
        sides[0] = None; // only the look matters
        sides = sides.map(|side| side.filter(|side| !side.is_horizontal()));
    } else if is_plant || hangs {
        sides = sides.map(|side| side.filter(|side| side.is_horizontal() != hangs));
    } else if !block.knows(Property::Face) && block.rule != Rule::Vine {
        return None;
    }
    Some(sides)
}

/// The end of a plant that grows like a chain, the rest of it, and where it grows.
pub(crate) fn column(state: u16) -> Option<(u16, u16, Direction)> {
    Some(match state {
        BIG_DRIPLEAF | BIG_DRIPLEAF_STEM => (BIG_DRIPLEAF, BIG_DRIPLEAF_STEM, Up),
        KELP | KELP_PLANT => (KELP, KELP_PLANT, Up),
        TWISTING_VINES | TWISTING_VINES_PLANT => (TWISTING_VINES, TWISTING_VINES_PLANT, Up),
        WEEPING_VINES | WEEPING_VINES_PLANT => (WEEPING_VINES, WEEPING_VINES_PLANT, Down),
        CAVE_VINES | CAVE_VINES_PLANT => (CAVE_VINES, CAVE_VINES_PLANT, Down),
        _ => return None,
    })
}

/// The number of the value of [`Property::Orientation`] with these sides in front and on top.
fn orientation(front: Direction, top: Direction) -> u8 {
    let order = |side| [East, North, South, West].iter().position(|&s| s == side);
    let turned = order(top).unwrap_or(0) as u8;
    match front {
        Down => turned,
        Up => 4 + turned,
        West => 8,
        East => 9,
        North => 10,
        South => 11,
    }
}

fn is_chorus(block: &Block) -> bool {
    block.rule == Rule::Chorus || block.default == CHORUS_FLOWER
}

/// Whether redstone dust can lie on a block.
fn carries_wire(state: u16) -> bool {
    is_firm(state, Up) || Block::of(state).rule == Rule::Hopper
}

/// Redstone dust without connections to its sides.
fn without_sides(wire: u16) -> u16 {
    let block = Block::of(wire);
    let part = |wire, side: Direction| block.with(wire, side.property(), 2);
    SIDES.into_iter().fold(wire, part)
}

/// Whether redstone dust has no connections, and looks like a dot.
fn is_dot(wire: u16) -> bool {
    Block::of(wire).rule == Rule::Wire && without_sides(wire) == wire
}

/// Whether redstone dust goes to all sides.
fn is_cross(wire: u16) -> bool {
    let block = Block::of(wire);
    let goes = |side: &Direction| block.get(wire, side.property()).is_some_and(|way| way < 2);
    SIDES.iter().all(goes)
}

/// What is left in the place of a block that breaks: air, or the water that it stood in.
pub(crate) fn without(state: u16) -> u16 {
    let is_water = Block::of(state).is(Block::of(WATER));
    if is_wet(state) && !is_water {
        WATER
    } else {
        AIR
    }
}

/// The side at which a block holds on to another one, if it has to.
pub(crate) fn support(state: u16) -> Option<Direction> {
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
        (_, Some(3..), _) => None, // two walls hold it
        (_, Some(2), _) => block.facing(state),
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

/// Whether rain falls onto a block, and not through it.
pub fn stops_rain(state: u16) -> bool {
    Block::of(state).has(flags::ROOF) || is_wet(state)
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

/// What a block offers to those around it, one bit each. The first six say which sides are firm
/// everywhere, in the order of [`Direction`].
mod sides {
    /// The middle of its bottom is firm.
    pub const BELOW: u16 = 1 << 6;
    /// The middle of its top is firm.
    pub const MIDDLE: u16 = 1 << 7;
    /// Its top is firm around the middle.
    pub const RIM: u16 = 1 << 8;
    /// Something is at the height of its top.
    pub const TOP: u16 = 1 << 9;
    /// Signs can hold on to it.
    pub const SOLID: u16 = 1 << 10;
    /// Walls below it are high in the north. The next ones are for east, south and west.
    pub const COVERS: u16 = 1 << 11;
    /// Walls below it have a post.
    pub const COVERS_POST: u16 = 1 << 15;
}

fn sides_of(state: u16) -> u16 {
    /// From here on, the states of a block have different sides.
    const LISTS: u16 = 256;
    let block = Block::of(state);
    let kind = match block.sides.checked_sub(LISTS) {
        Some(list) => SIDE_LISTS[usize::from(list + state - block.first)].into(),
        None => block.sides,
    };
    SIDE_KINDS[usize::from(kind)]
}

/// Whether a side of a block is firm everywhere, so that anything can be attached to it.
pub(crate) fn is_firm(state: u16, side: Direction) -> bool {
    sides_of(state) >> side as u8 & 1 != 0
}

/// How easily fire spreads to a block, and how fast it burns down. Both are 0 if it doesn't burn.
pub fn burning(state: u16) -> (u8, u8) {
    let block = Block::of(state);
    match block.burning {
        0 => (0, 0),
        _ if block.get(state, Property::Waterlogged) == Some(TRUE) => (0, 0),
        kind => BURNING[usize::from(kind)],
    }
}

pub(crate) fn is_fence(state: u16) -> bool {
    matches!(Block::of(state).rule, Rule::Fence | Rule::WoodenFence)
}

pub(crate) fn is_fire(state: u16) -> bool {
    matches!(Block::of(state).default, FIRE | SOUL_FIRE)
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
        (Rule::Tripwire, _) => {
            let is_hook = block.default == TRIPWIRE_HOOK;
            block.rule == rule || is_hook && block.facing(other) == Some(side.opposite())
        }
        (_, Rule::Gate) => block
            .facing(other)
            .is_some_and(|facing| facing.axis() != side.axis()),
        (_, Rule::Stairs) => block.facing(other) == Some(side.opposite()),
        _ => !block.has(flags::APART) && is_firm(other, side.opposite()),
    }
}

/// Where the other half of a door or a tall plant is.
pub(crate) fn other_half(block: &Block, state: u16) -> Option<Direction> {
    (block.get(state, Property::Tall)).map(|half| if half == 0 { Down } else { Up })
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

pub fn is_sign(state: u16) -> bool {
    Block::of(state).has(flags::SIGN)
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
        let whole = block.with(state, Property::Slab, 2);
        let whole = block.with(whole, Property::Waterlogged, FALSE);
        return (slab < 2 && open).then_some(whole);
    }
    let is_snow = block.default == SNOW;
    let adds = |click: &Click| match is_snow {
        true => click.face == Up,
        false => !click.sneaking,
    };
    if !click.is_none_or(adds) {
        return None;
    }
    let &PropertyInfo(_, count, _) = block.info(Property::Amount)?;
    let amount = block.get(state, Property::Amount)?;
    (amount + 1 < count).then(|| block.with(state, Property::Amount, amount + 1))
}

/// Whether there is water without a current in the place of a block.
pub fn is_source(state: u16) -> bool {
    is_wet(state) && (state == WATER || !Block::of(state).is(Block::of(WATER)))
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
