//! How creatures walk, fall and swim, and how they find their way.
//!
//! The steps are those of the original game. All distances are 32-bit numbers relative to a block,
//! because the ESP32 has to work out longer ones in software.

use crate::{
    blocks::{Block, Pos, Property, Rule, flags},
    edits::{Failed, Flash, position},
    flowing::{Current, current},
    generated::ids::block::*,
    math::floor as whole,
    signals::is_plate,
    world::{PILLAR, World},
};

/// A position in the world, in two parts that are exact enough everywhere.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    pub cell: Pos,
    /// Where in the block it is, from 0 to just below 1.
    pub part: [f32; 3],
}

impl Spot {
    pub fn new(at: [f64; 3]) -> Self {
        let cell = crate::body::pos(at);
        let part = |c: f64, cell: i32| (c - f64::from(cell)) as f32;
        let mut spot = Self {
            cell,
            part: [
                part(at[0], cell.x),
                part(at[1], cell.y),
                part(at[2], cell.z),
            ],
        };
        spot.settle();
        spot
    }

    /// The middle of a block's lower side.
    pub const fn on(cell: Pos) -> Self {
        Self {
            cell,
            part: [0.5, 0.0, 0.5],
        }
    }

    pub fn exact(&self) -> [f64; 3] {
        let Pos { x, y, z } = self.cell;
        let whole = |c: i32, i: usize| f64::from(c) + f64::from(self.part[i]);
        [whole(x, 0), whole(y, 1), whole(z, 2)]
    }

    /// The way from here to another position.
    pub fn to(&self, other: &Self) -> [f32; 3] {
        let way = |to: i32, from: i32, i: usize| {
            to.wrapping_sub(from) as f32 + (other.part[i] - self.part[i])
        };
        [
            way(other.cell.x, self.cell.x, 0),
            way(other.cell.y, self.cell.y, 1),
            way(other.cell.z, self.cell.z, 2),
        ]
    }

    /// The square of the distance to another position.
    pub fn square_to(&self, other: &Self) -> f32 {
        self.to(other).iter().map(|c| c * c).sum()
    }

    /// Moves it up.
    pub fn rise(&mut self, by: f32) {
        self.part[1] += by;
        self.settle();
    }

    /// Moves it to a side.
    pub fn shift(&mut self, way: [f32; 2]) {
        self.part[0] += way[0];
        self.part[2] += way[1];
        self.settle();
    }

    /// Moves the whole part of the position into the block's coordinates.
    pub(crate) fn settle(&mut self) {
        for (part, cell) in
            (self.part.iter_mut()).zip([&mut self.cell.x, &mut self.cell.y, &mut self.cell.z])
        {
            let blocks = whole(*part);
            *cell += blocks;
            *part -= blocks as f32;
            if *part >= 1.0 {
                *part = 0.0; // it was so close to it that there is no number in between
                *cell += 1;
            }
        }
    }
}

/// What matters about a block for everyone who walks: how high one stands on it, and what it does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Footing(u8);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Matter {
    Plain,
    Water,
    Lava,
    /// It hurts everyone who touches it.
    Harmful,
    /// Animals like to stand on it.
    Grass,
    /// Sheep eat it.
    Tuft,
    /// A closed door that opens by hand. Some zombies can break it.
    Door,
    /// A pressure plate.
    Plate,
}

impl Footing {
    /// The height of a whole block. The unit is 1/16 of that.
    pub const FULL: u8 = 16;
    /// Nobody can jump onto this.
    const FENCE: u8 = 24;
    const HEIGHT_BITS: u32 = 5;

    const fn new(height: u8, matter: Matter) -> Self {
        Self(height | (matter as u8) << Self::HEIGHT_BITS)
    }

    pub fn of(state: u16) -> Self {
        use Matter::*;
        // Most of what is around animals. The table of all blocks is slow to read.
        match state {
            AIR => return Self::new(0, Plain),
            GRASS_BLOCK | SNOWY_GRASS_BLOCK => return Self::new(Self::FULL, Grass),
            STONE | DIRT | SAND | DEEPSLATE => return Self::new(Self::FULL, Plain),
            SHORT_GRASS => return Self::new(0, Tuft),
            _ => {}
        }
        let block = Block::of(state);
        let mut height = block.height;
        const OPEN: u8 = 0;
        if let Some(slab) = block.get(state, Property::Slab) {
            const LOWER: u8 = 1;
            height = if slab == LOWER { 8 } else { Self::FULL };
        } else if block.default == SNOW {
            height = 2 * block.get(state, Property::Amount).unwrap_or(0);
        } else if block.default != BARREL && block.get(state, Property::Open) == Some(OPEN) {
            height = 0;
        } else if block.rule == Rule::Trapdoor && block.get(state, Property::Half) == Some(0) {
            height = Self::FULL;
        }
        let matter = match block.default {
            WATER | BUBBLE_COLUMN | KELP | KELP_PLANT | SEAGRASS | TALL_SEAGRASS => Water,
            LAVA => Lava,
            FIRE | SOUL_FIRE | CACTUS | CAMPFIRE | SOUL_CAMPFIRE | MAGMA_BLOCK
            | SWEET_BERRY_BUSH | WITHER_ROSE => Harmful,
            FERN | SHORT_DRY_GRASS | TALL_DRY_GRASS => Tuft,
            _ if height > 0 && block.knows(Property::Hinge) && block.has(flags::SWITCH) => Door,
            _ if is_plate(block) => Plate,
            _ => Plain,
        };
        Self::new(height.min(Self::FENCE), matter)
    }

    /// In 1/16 of a block. 0 if there is nothing in the way.
    pub fn height(self) -> u8 {
        self.0 & ((1 << Self::HEIGHT_BITS) - 1)
    }

    pub fn matter(self) -> Matter {
        match self.0 >> Self::HEIGHT_BITS {
            1 => Matter::Water,
            2 => Matter::Lava,
            3 => Matter::Harmful,
            4 => Matter::Grass,
            5 => Matter::Tuft,
            6 => Matter::Door,
            7 => Matter::Plate,
            _ => Matter::Plain,
        }
    }

    pub(crate) fn is_wet(self) -> bool {
        self.matter() == Matter::Water
    }

    fn is_empty(self) -> bool {
        self.height() == 0
    }

    fn hurts(self) -> bool {
        matches!(self.matter(), Matter::Lava | Matter::Harmful)
    }
}

/// A cube of 4 by 4 by 4 blocks.
#[derive(Clone, Copy)]
struct Cube {
    /// Which one it is.
    tag: u32,
    /// The blocks that are known, one bit each.
    known: [u32; 2],
    blocks: [Footing; 64],
}

impl Cube {
    const fn new(tag: u32) -> Self {
        Self {
            tag,
            known: [0; _],
            blocks: [Footing(0); _],
        }
    }

    fn get(&self, block: usize) -> Option<Footing> {
        let is_known = self.known[block / 32] >> (block % 32) & 1 != 0;
        is_known.then(|| self.blocks[block])
    }

    fn put(&mut self, block: usize, footing: Footing) {
        self.known[block / 32] |= 1 << (block % 32);
        self.blocks[block] = footing;
    }
}

/// The ground around creatures.
///
/// They look at the same few blocks all the time, which would take far too long without this.
pub struct Ground {
    cubes: [Cube; CUBES],
}

/// Those in 16 by 16 by 16 blocks don't get in each other's way.
const CUBES: usize = 4 * 4 * 4;
/// Stands for no cube, and a bit that all others have.
const NOWHERE: u32 = 0;
const USED: u32 = 1 << 31;

impl Ground {
    pub const fn new() -> Self {
        Self {
            cubes: [Cube::new(NOWHERE); _],
        }
    }

    /// The place for a cube, its tag, and the number of a block in it. Only those that are more than
    /// 60,000 blocks away from each other have the same ones.
    fn place(at: Pos) -> (usize, u32, usize) {
        let index = |shift: u32| {
            let part = |c: i32| c >> shift & 3;
            part(at.y) << 4 | part(at.z) << 2 | part(at.x)
        };
        let tag = (at.y >> 4 & 0x7F) << 24 | (at.z >> 4 & 0xFFF) << 12 | at.x >> 4 & 0xFFF;
        (index(2) as usize, USED | tag as u32, index(0) as usize)
    }

    /// Notes that a block has changed.
    pub fn note(&mut self, at: Pos, state: u16) {
        let (cube, tag, block) = Self::place(at);
        let cube = &mut self.cubes[cube];
        if cube.tag == tag {
            cube.put(block, Footing::of(state));
        }
    }
}

impl Default for Ground {
    fn default() -> Self {
        Self::new()
    }
}

impl<F: Flash> World<'_, F> {
    pub fn footing(&mut self, at: Pos) -> Footing {
        let (cube, tag, block) = Ground::place(at);
        if self.ground.cubes[cube].tag != tag {
            // If the storage can't be read, it looks like the generated world.
            let _ = self.load_cube(at);
        }
        let known = self.ground.cubes[cube].get(block);
        known.unwrap_or_else(|| self.look_down(at))
    }

    /// Finds everything that was changed in a cube. Where a lot has been built, reading the changes
    /// takes longer than anything else, and nearly as long for a single block.
    #[inline(never)]
    fn load_cube(&mut self, at: Pos) -> Result<(), Failed> {
        /// All but the lowest bits of the coordinates.
        const CUBE: u32 = !(3 << 8 | 3 << 4 | 3);
        let (cube, tag, _) = Ground::place(at);
        let cube = &mut self.ground.cubes[cube];
        *cube = Cube::new(tag);
        if !at.is_in_world() {
            return Ok(());
        }
        let wanted = position(at.x, at.y, at.z) & CUBE;
        let heights = at.y & !3..=at.y | 3;
        self.edits
            .for_each_at((at.x >> 4, at.z >> 4), heights, |position, state| {
                if position & CUBE == wanted {
                    let block = (position >> 8 & 3) << 4 | (position >> 4 & 3) << 2 | position & 3;
                    if cube.get(block as usize).is_none() {
                        cube.put(block as usize, Footing::of(state));
                    }
                }
            })
    }

    /// Adds the generated blocks of a column to a cube. Returns the one that is wanted.
    #[inline(never)]
    fn look_down(&mut self, at: Pos) -> Footing {
        let is_in_world = at.is_in_world();
        let (cube, _, wanted) = Ground::place(at);
        let cube = &mut self.ground.cubes[cube];
        let pillar = is_in_world.then(|| {
            self.columns = self.columns.wrapping_add(PILLAR);
            self.terrain.pillar(at.x, at.z)
        });
        for dy in 0..4 {
            let block = (dy as usize) << 4 | wanted & 15;
            if cube.get(block).is_none() {
                let state = pillar.as_ref().map_or(AIR, |p| p.block((at.y & !3) + dy));
                cube.put(block, Footing::of(state));
            }
        }
        cube.get(wanted).unwrap_or(Footing(0))
    }
}

// The cubes begin where the world does.
const _: () = assert!(crate::terrain::MIN_Y % 4 == 0);

/// How much space a creature takes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Size {
    /// From the middle to each side.
    pub half: f32,
    pub height: f32,
}

/// How a blow changes the speed of whoever it hits.
pub fn knock(speed: &mut [f32; 3], on_ground: bool, strength: f32, away: [f32; 2]) {
    if strength <= 0.0 {
        return;
    }
    speed[0] = speed[0] / 2.0 + away[0] * strength;
    speed[2] = speed[2] / 2.0 + away[1] * strength;
    if on_ground {
        speed[1] = (speed[1] / 2.0 + strength).min(0.4);
    }
}

/// What a creature does with its legs or wings.
#[derive(Clone, Copy, Debug, Default)]
pub struct Drive {
    /// How fast it wants to go, and in which direction: a way with length 1.
    pub speed: f32,
    pub way: [f32; 2],
    pub jumps: bool,
    /// How far and how high, for creatures that jump in their own way.
    pub leap: Option<(f32, f32)>,
    /// It moves its legs in the water so that it stays at the surface.
    pub swims: bool,
    /// It falls slowly.
    pub flutters: bool,
    /// It goes up walls that are in its way.
    pub climbs: bool,
    /// The air doesn't slow it down.
    pub glides: bool,
    /// The water hardly slows it down.
    pub is_sleek: bool,
}

/// Where a creature is and how it moves.
#[derive(Clone, Copy, Debug)]
pub struct Motion {
    pub spot: Spot,
    /// Blocks per tick.
    pub speed: [f32; 3],
    pub on_ground: bool,
    /// How deep it is in the water.
    pub depth: f32,
    pub in_lava: bool,
    /// Whether a wall was in its way in the last tick.
    blocked: bool,
    /// How far it has fallen.
    fallen: f32,
}

/// A creature that is stopped by a wall stays this far away from it.
const GAP: f32 = 0.001;
/// How much of its speed something keeps in each tick, in the air and on the ground.
const AIR_DRAG: f32 = 0.91;
const GROUND_DRAG: f32 = 0.6 * AIR_DRAG;
/// It may reach this far into one, because positions are rounded when they are stored.
const SLACK: f32 = 0.005;
/// What is lower than this is climbed without a jump.
const STEP: f32 = 0.6;

impl Motion {
    pub fn new(spot: Spot) -> Self {
        Self {
            spot,
            speed: [0.0; 3],
            on_ground: false,
            depth: 0.0,
            in_lava: false,
            blocked: false,
            fallen: 0.0,
        }
    }

    /// Changes its speed, because something holds it. So it doesn't fall far.
    pub(crate) fn pull(&mut self, by: [f32; 3]) {
        for (speed, by) in self.speed.iter_mut().zip(by) {
            *speed += by;
        }
        self.fallen = self.fallen.min(1.0);
    }

    /// Whether nothing happens as long as nobody does anything.
    pub fn rests(&self) -> bool {
        self.on_ground && self.depth <= 0.0 && self.speed[0] == 0.0 && self.speed[2] == 0.0
    }

    /// Moves a creature for one tick. Returns how far it fell, if it has landed now.
    pub fn go<F: Flash>(&mut self, world: &mut World<F>, size: Size, drive: &Drive) -> Option<f32> {
        const GRAVITY: f32 = 0.08;
        const DRAG: f32 = 0.98;
        const JUMP: f32 = 0.42;
        /// Something this slow stands still.
        const STILL: f32 = 0.003;
        for speed in &mut self.speed {
            if speed.abs() < STILL {
                *speed = 0.0;
            }
        }
        let fluid = self.fluid(world);
        let push = drive.speed * DRAG;
        if let Some(fluid) = &fluid {
            const PADDLE: f32 = 0.04;
            const PULL: f32 = 0.014;
            const LAVA_PULL: f32 = 0.007 / 3.0;
            const FORCE: f32 = 0.02;
            let (pull, drag) = match fluid.is_lava {
                true => (LAVA_PULL, 0.5),
                false => (PULL, 0.8),
            };
            for (speed, way) in self.speed.iter_mut().zip(fluid.pull) {
                *speed += way * pull;
            }
            if drive.swims || drive.jumps {
                self.speed[1] += PADDLE;
            }
            self.push(FORCE * push, drive.way);
            let blocked = self.travel(world, size, true);
            const SLEEK: f32 = 0.98;
            let along = if drive.is_sleek && !fluid.is_lava {
                SLEEK
            } else {
                drag
            };
            self.speed = [
                self.speed[0] * along,
                self.speed[1] * drag,
                self.speed[2] * along,
            ];
            self.speed[1] -= if fluid.is_lava {
                GRAVITY / 4.0
            } else {
                GRAVITY / 16.0
            };
            if blocked && self.can_get_out(world, size) {
                self.speed[1] = 0.3;
            }
            self.fallen = 0.0;
            return None;
        }
        if drive.jumps && self.on_ground {
            let (ahead, up) = drive.leap.unwrap_or((0.0, JUMP));
            self.speed[1] = up;
            self.push(ahead, drive.way);
        }
        const AIR_FORCE: f32 = 0.02;
        let force = if self.on_ground {
            drive.speed
        } else {
            AIR_FORCE
        };
        let drag = if self.on_ground {
            GROUND_DRAG
        } else {
            AIR_DRAG
        };
        self.push(force * push, drive.way);
        let is_climbing = drive.climbs && self.blocked;
        if is_climbing {
            const SLOW: f32 = 0.15;
            for axis in [0, 2] {
                self.speed[axis] = self.speed[axis].clamp(-SLOW, SLOW);
            }
            self.speed[1] = self.speed[1].max(-SLOW);
            self.fallen = 0.0;
        }
        let height = self.height();
        self.blocked = self.travel(world, size, true);
        if is_climbing && self.blocked {
            const UP: f32 = 0.2;
            self.speed[1] = UP;
        }
        let sank = height - self.height();
        if drive.glides {
            self.speed[1] -= GRAVITY;
        } else {
            self.speed[0] *= drag;
            self.speed[2] *= drag;
            self.speed[1] = (self.speed[1] - GRAVITY) * DRAG;
        }
        if drive.flutters && !self.on_ground && self.speed[1] < 0.0 {
            self.speed[1] *= 0.6;
        }
        if self.on_ground {
            let fallen = core::mem::take(&mut self.fallen) + sank.max(0.0);
            return (fallen > 0.0).then_some(fallen);
        }
        if sank > 0.0 {
            self.fallen += sank;
        } else {
            self.fallen = 0.0;
        }
        None
    }

    /// Notes where a creature is that a client moves. Returns how far it fell, if it has landed now.
    pub(crate) fn follow<F: Flash>(
        &mut self,
        world: &mut World<F>,
        spot: Spot,
        on_ground: bool,
    ) -> Option<f32> {
        let sank = self.spot.to(&spot)[1];
        (self.spot, self.speed, self.on_ground) = (spot, [0.0; 3], on_ground);
        if self.fluid(world).is_some() || sank > 0.0 {
            self.fallen = 0.0;
        } else {
            self.fallen -= sank;
        }
        let fallen = self.fallen;
        if on_ground {
            self.fallen = 0.0;
        }
        (on_ground && fallen > 0.0).then_some(fallen)
    }

    /// How far it has moved in the last tick.
    pub(crate) fn pace(&self) -> [f32; 3] {
        let [x, y, z] = self.speed;
        match self.on_ground {
            true => [x / GROUND_DRAG, 0.0, z / GROUND_DRAG],
            false => [x / AIR_DRAG, y, z / AIR_DRAG],
        }
    }

    fn height(&self) -> f32 {
        self.spot.cell.y as f32 + self.spot.part[1]
    }

    fn push(&mut self, force: f32, way: [f32; 2]) {
        self.speed[0] += way[0] * force;
        self.speed[2] += way[1] * force;
    }

    /// Throws a creature back that was hit from a direction.
    pub fn knock(&mut self, strength: f32, away: [f32; 2]) {
        knock(&mut self.speed, self.on_ground, strength, away);
    }

    /// The water or lava that it is in.
    pub(crate) fn fluid<F: Flash>(&mut self, world: &mut World<F>) -> Option<Current> {
        (self.depth, self.in_lava) = (0.0, false);
        let matter = world.footing(self.spot.cell).matter();
        if !matches!(matter, Matter::Water | Matter::Lava) {
            return None;
        }
        let fluid = current(world, self.spot.cell)?;
        let depth = fluid.height - self.spot.part[1];
        if depth <= 0.0 {
            return None;
        }
        self.in_lava = fluid.is_lava;
        self.depth = depth;
        Some(fluid)
    }

    /// Something that hurts everyone who touches it, if there is anything around a creature.
    pub fn harmful_near<F: Flash>(&self, world: &mut World<F>, size: Size) -> Option<Pos> {
        const TOUCH: f32 = 0.02;
        let part = self.spot.part;
        let wide = Size {
            half: size.half + SLACK + TOUCH,
            ..size
        };
        let heights = (whole(part[1] - TOUCH), whole(part[1] + size.height));
        let mut found = None;
        self.all_in(world, Self::columns(part, wide), heights, |at, footing| {
            if footing.matter() == Matter::Harmful {
                found = Some(at);
            }
            found.is_none()
        });
        found
    }

    /// Whether there is space a bit above the edge that stops it.
    fn can_get_out<F: Flash>(&self, world: &mut World<F>, size: Size) -> bool {
        let [x, y, z] = self.spot.part;
        let [dx, dy, dz] = self.speed;
        let ahead = |c: f32, speed: f32| c + speed + (GAP * 2.0).copysign(speed);
        self.is_free(world, size, [ahead(x, dx), y + dy + STEP, ahead(z, dz)])
    }

    /// Moves something for one tick that has no legs, such as TNT.
    pub(crate) fn tumble<F: Flash>(&mut self, world: &mut World<F>, size: Size) {
        const GRAVITY: f32 = 0.04;
        const DRAG: f32 = 0.98;
        const FRICTION: f32 = 0.7;
        const PULL: f32 = 0.014;
        const LAVA_PULL: f32 = 0.007 / 3.0;
        self.speed[1] -= GRAVITY;
        self.travel(world, size, false);
        let slower = if self.on_ground {
            FRICTION * DRAG
        } else {
            DRAG
        };
        self.speed = [
            self.speed[0] * slower,
            self.speed[1] * DRAG,
            self.speed[2] * slower,
        ];
        if let Some(fluid) = self.fluid(world) {
            let pull = if fluid.is_lava { LAVA_PULL } else { PULL };
            for (speed, way) in self.speed.iter_mut().zip(fluid.pull) {
                *speed += way * pull;
            }
        }
    }

    /// Moves by the current speed, as far as nothing is in the way. Returns whether a wall was.
    pub(crate) fn travel<F: Flash>(
        &mut self,
        world: &mut World<F>,
        size: Size,
        has_legs: bool,
    ) -> bool {
        let was_on_ground = self.on_ground;
        self.rise_or_fall(world, size);
        let steps = has_legs && (was_on_ground || self.on_ground);
        // The faster direction comes last.
        let axes = match self.speed[0].abs() < self.speed[2].abs() {
            true => [0, 2],
            false => [2, 0],
        };
        let mut blocked = false;
        for axis in axes {
            blocked |= self.speed[axis] != 0.0 && !self.slide(world, size, axis, steps);
        }
        self.spot.settle();
        blocked
    }

    /// The columns of blocks that a creature is in, relative to its own: from and to, along X and Z.
    fn columns(part: [f32; 3], size: Size) -> [(i32, i32); 2] {
        let half = size.half - SLACK;
        [0, 2].map(|i| (whole(part[i] - half), whole(part[i] + half)))
    }

    /// Calls `check` with every block in some columns and heights, until it returns false.
    fn all_in<F: Flash>(
        &self,
        world: &mut World<F>,
        [x, z]: [(i32, i32); 2],
        y: (i32, i32),
        mut check: impl FnMut(Pos, Footing) -> bool,
    ) -> bool {
        let cell = self.spot.cell;
        (x.0..=x.1).all(|dx| {
            (z.0..=z.1).all(|dz| {
                // From the feet, because the ground there is looked up together with what is above.
                (y.0..=y.1).all(|dy| {
                    let at = Pos {
                        x: cell.x + dx,
                        y: cell.y + dy,
                        z: cell.z + dz,
                    };
                    check(at, world.footing(at))
                })
            })
        })
    }

    /// Whether there is enough space for a creature where it is.
    pub fn has_space<F: Flash>(&self, world: &mut World<F>, size: Size) -> bool {
        self.is_free(world, size, self.spot.part)
    }

    /// Whether a creature has enough space somewhere.
    fn is_free<F: Flash>(&self, world: &mut World<F>, size: Size, part: [f32; 3]) -> bool {
        let (feet, head) = (part[1] + GAP, part[1] + size.height - GAP);
        let heights = (whole(feet) - 1, whole(head));
        self.all_in(world, Self::columns(part, size), heights, |at, footing| {
            footing.is_empty() || self.top(at, footing) <= feet
        })
    }

    /// The upper side of a block, relative to the creature's own.
    fn top(&self, at: Pos, footing: Footing) -> f32 {
        (at.y - self.spot.cell.y) as f32 + f32::from(footing.height()) / 16.0
    }

    fn rise_or_fall<F: Flash>(&mut self, world: &mut World<F>, size: Size) {
        let y = self.spot.part[1];
        let columns = Self::columns(self.spot.part, size);
        let mut next = y + self.speed[1];
        let mut stopped = false;
        if self.speed[1] <= 0.0 {
            // Fences reach into the block above.
            let heights = (whole(next) - 1, whole(y + GAP));
            self.all_in(world, columns, heights, |at, footing| {
                let top = self.top(at, footing);
                if !footing.is_empty() && top <= y + GAP && top >= next {
                    next = top;
                    stopped = true;
                }
                true
            });
            self.on_ground = stopped;
        } else {
            let heights = (whole(y + size.height - GAP) + 1, whole(next + size.height));
            self.all_in(world, columns, heights, |at, footing| {
                if !footing.is_empty() {
                    let below = (at.y - self.spot.cell.y) as f32;
                    next = next.min(below - size.height - GAP);
                    stopped = true;
                }
                true
            });
            next = next.max(y);
            self.on_ground = false;
        }
        if stopped {
            self.speed[1] = 0.0;
        }
        self.spot.part[1] = next;
    }

    /// Moves along X or Z. Returns false if something was in the way that is too high to climb.
    fn slide<F: Flash>(
        &mut self,
        world: &mut World<F>,
        size: Size,
        axis: usize,
        climbs: bool,
    ) -> bool {
        let speed = self.speed[axis];
        let edge = self.spot.part[axis] + size.half.copysign(speed);
        let mut next = self.spot.part;
        next[axis] += speed;
        let ahead = whole(edge + speed);
        if ahead == whole(edge - SLACK.copysign(speed)) {
            self.spot.part = next;
            return true;
        }
        let feet = next[1] + GAP;
        let head = next[1] + size.height - GAP;
        let mut columns = Self::columns(self.spot.part, size);
        columns[axis / 2] = (ahead, ahead);
        let mut top: f32 = f32::MIN;
        self.all_in(
            world,
            columns,
            (whole(feet) - 1, whole(head)),
            |at, footing| {
                let height = self.top(at, footing);
                if !footing.is_empty() && height > feet {
                    top = top.max(height);
                }
                true
            },
        );
        if top == f32::MIN {
            self.spot.part = next;
            return true;
        }
        let y = core::mem::replace(&mut next[1], top);
        if climbs && top - y <= STEP + GAP && self.is_free(world, size, next) {
            self.spot.part = next;
            self.on_ground = true;
            return true;
        }
        let border = if speed > 0.0 { ahead } else { ahead + 1 } as f32;
        let stop = border - (size.half + GAP).copysign(speed);
        let own = self.spot.part[axis];
        self.spot.part[axis] = if speed > 0.0 {
            stop.max(own)
        } else {
            stop.min(own)
        };
        self.speed[axis] = 0.0;
        false
    }
}

/// A way that was found, as steps from block to block.
#[derive(Clone, Copy, Debug)]
pub struct Route {
    /// How far each step goes along X and Z, and how far up.
    steps: [u8; Self::MOST],
    len: u8,
    done: u8,
}

impl Route {
    /// Longer ways are cut off. Then the creature has to look again when it gets there.
    const MOST: usize = 24;
    /// The deepest step down.
    const DOWN: i32 = 4;

    pub const fn none() -> Self {
        Self {
            steps: [0; _],
            len: 0,
            done: 0,
        }
    }

    pub fn len(&self) -> usize {
        usize::from(self.len)
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    fn push(&mut self, [dx, dy, dz]: [i32; 3]) {
        if let Some(step) = self.steps.get_mut(usize::from(self.len)) {
            *step = ((dx + 1) | (dz + 1) << 2 | (dy + Self::DOWN) << 4) as u8;
            self.len += 1;
        }
    }

    /// Takes the next step off the way, and applies it to a position.
    pub fn next(&mut self, at: Pos) -> Option<Pos> {
        let done = usize::from(self.done);
        let step = i32::from(*self.steps[..self.len()].get(done)?);
        self.done += 1;
        Some(Pos {
            x: at.x + (step & 3) - 1,
            y: at.y + (step >> 4) - Self::DOWN,
            z: at.z + (step >> 2 & 3) - 1,
        })
    }
}

/// A place that a search has come to.
#[derive(Clone, Copy)]
struct Node {
    /// Relative to the start.
    at: [i8; 3],
    /// The one before it on the shortest way.
    from: u8,
    /// How long the way is to here, in 1/16 of a block.
    cost: u16,
    /// How long it is from here at the least.
    rest: u16,
}

/// More are not looked at. That is as many as in the original game for most creatures.
const NODES: usize = 255;
const NONE: u8 = u8::MAX;
const TABLE: usize = 512;

/// A search for the shortest way, which is spread over several ticks.
pub struct Search {
    start: Pos,
    goal: Pos,
    /// How many blocks high the creature is.
    tall: i32,
    /// Whether closed doors are no obstacle for it.
    breaks_doors: bool,
    count: u8,
    /// The one that is nearest to the goal.
    best: u8,
    nodes: [Node; NODES],
    /// Those that were not looked at yet, as a heap with the most promising one at the front.
    open: [u8; NODES],
    waiting: u8,
    /// Finds nodes by their place.
    table: [u8; TABLE],
}

/// How far a search went.
pub enum Progress {
    /// It needs more time.
    Goes,
    /// The best way that there is. It may end before the goal.
    Found(Route),
}

impl Search {
    /// A search never goes further away than this from the start.
    const REACH: i32 = 24;
    /// Every place that is looked at takes about this long, in units of [`World::effort`].
    const LOOK: u32 = 4;

    pub const fn new() -> Self {
        const START: Pos = Pos { x: 0, y: 0, z: 0 };
        const NODE: Node = Node {
            at: [0; 3],
            from: 0,
            cost: 0,
            rest: 0,
        };
        Self {
            start: START,
            goal: START,
            tall: 0,
            breaks_doors: false,
            count: 0,
            best: 0,
            nodes: [NODE; _],
            open: [0; _],
            waiting: 0,
            table: [0; _],
        }
    }

    /// Has to come first. Until then, everything is 0.
    pub fn begin(&mut self, start: Pos, goal: Pos, size: Size, breaks_doors: bool) {
        (self.start, self.goal) = (start, goal);
        self.breaks_doors = breaks_doors;
        self.tall = whole(size.height) + 1;
        (self.count, self.best, self.waiting) = (0, 0, 0);
        self.table = [NONE; _];
        self.add([0; 3], NONE, 0);
    }

    /// Continues for as long as `effort` allows.
    pub fn go_on<F: Flash>(&mut self, world: &mut World<F>, effort: u32) -> Progress {
        let begin = world.effort();
        while let Some(node) = self.take() {
            const NEAR: u16 = 24; // the block beside it
            if self.nodes[usize::from(node)].rest <= NEAR || usize::from(self.count) == NODES {
                break;
            }
            self.look_around(world, node);
            world.columns = world.columns.wrapping_add(Self::LOOK);
            if world.effort().wrapping_sub(begin) >= effort && self.waiting > 0 {
                return Progress::Goes;
            }
        }
        Progress::Found(self.route())
    }

    fn route(&self) -> Route {
        // Counts the steps first, because the way is only known from the end to the start.
        let back = |node: u8| Some(self.nodes[usize::from(node)].from).filter(|&n| n != NONE);
        let len = core::iter::successors(Some(self.best), |&n| back(n)).count() - 1;
        let mut route = Route::none();
        for step in 1..=len.min(Route::MOST) {
            let mut on_way = core::iter::successors(Some(self.best), |&n| back(n));
            let to = on_way.nth(len - step).unwrap_or(self.best);
            let to = &self.nodes[usize::from(to)];
            let from = &self.nodes[usize::from(to.from)];
            let way = |i: usize| i32::from(to.at[i]) - i32::from(from.at[i]);
            route.push([way(0), way(1), way(2)]);
        }
        route
    }

    fn pos(&self, at: [i8; 3]) -> Pos {
        Pos {
            x: self.start.x + i32::from(at[0]),
            y: self.start.y + i32::from(at[1]),
            z: self.start.z + i32::from(at[2]),
        }
    }

    /// The least it takes to get from a place to the goal. A bit too much makes the search faster,
    /// like in the original.
    fn rest(&self, at: [i8; 3]) -> u16 {
        let at = self.pos(at);
        let [x, y, z] = [at.x - self.goal.x, at.y - self.goal.y, at.z - self.goal.z];
        let (x, z) = (x.unsigned_abs().min(1000), z.unsigned_abs().min(1000));
        let straight = 16 * x.max(z) + 7 * x.min(z) + 16 * y.unsigned_abs().min(400);
        (straight * 3 / 2) as u16
    }

    /// Where in the table a place is, or belongs.
    fn slot(&self, at: [i8; 3]) -> usize {
        let [x, y, z] = at.map(|c| c as u32);
        let mut slot = (x.wrapping_mul(7) ^ z.wrapping_mul(31 * 7) ^ y.wrapping_mul(97)) as usize;
        loop {
            slot %= TABLE;
            let node = self.table[slot];
            if node == NONE || self.nodes[usize::from(node)].at == at {
                return slot;
            }
            slot += 1;
        }
    }

    /// Notes a way to a place, if it is the shortest one so far.
    fn add(&mut self, at: [i8; 3], from: u8, cost: u16) {
        let slot = self.slot(at);
        let known = self.table[slot];
        if known != NONE {
            let node = &mut self.nodes[usize::from(known)];
            if node.cost <= cost {
                return;
            }
            (node.cost, node.from) = (cost, from);
            let waiting = &self.open[..usize::from(self.waiting)];
            if let Some(place) = waiting.iter().position(|&n| n == known) {
                self.rise(place);
                return;
            }
        } else {
            if usize::from(self.count) == NODES {
                return;
            }
            let rest = self.rest(at);
            let node = &mut self.nodes[usize::from(self.count)];
            *node = Node {
                at,
                from,
                cost,
                rest,
            };
            self.table[slot] = self.count;
            if rest < self.nodes[usize::from(self.best)].rest {
                self.best = self.count;
            }
            self.count += 1;
        }
        let node = self.table[slot];
        self.open[usize::from(self.waiting)] = node;
        self.waiting += 1;
        self.rise(usize::from(self.waiting) - 1);
    }

    fn promise(&self, place: usize) -> u32 {
        let node = &self.nodes[usize::from(self.open[place])];
        u32::from(node.cost) + u32::from(node.rest)
    }

    fn rise(&mut self, mut place: usize) {
        while place > 0 && self.promise(place) < self.promise((place - 1) / 2) {
            self.open.swap(place, (place - 1) / 2);
            place = (place - 1) / 2;
        }
    }

    /// Takes the most promising place out of the heap.
    fn take(&mut self) -> Option<u8> {
        self.waiting = self.waiting.checked_sub(1)?;
        let len = usize::from(self.waiting);
        self.open.swap(0, len);
        let mut place = 0;
        loop {
            let children = [2 * place + 1, 2 * place + 2].into_iter();
            let best = children
                .filter(|&child| child < len)
                .min_by_key(|&child| self.promise(child));
            match best {
                Some(child) if self.promise(child) < self.promise(place) => {
                    self.open.swap(place, child);
                    place = child;
                }
                _ => return Some(self.open[len]),
            }
        }
    }

    /// Looks where one can go from a place.
    fn look_around<F: Flash>(&mut self, world: &mut World<F>, from: u8) {
        const STRAIGHT: u16 = 16;
        const DIAGONAL: u16 = 23;
        const UP_OR_DOWN: u16 = 7;
        const SIDES: [[i32; 2]; 4] = [[1, 0], [0, 1], [-1, 0], [0, -1]];
        let node = self.nodes[usize::from(from)];
        let at = self.pos(node.at);
        let mut sides = [None; 4];
        for (found, side) in sides.iter_mut().zip(SIDES) {
            *found = match self.breaks_doors && is_door(world, at, side) {
                true => Some((0, DOOR)),
                false => enter(world, at, side, self.tall),
            };
        }
        // Corners can't be cut.
        let is_flat =
            |side: Option<(i32, u16)>| side.is_some_and(|(dy, danger)| dy <= 0 && danger != DOOR);
        for i in 0..8 {
            let (way, found, length) = if i < 4 {
                (SIDES[i], sides[i], STRAIGHT)
            } else {
                let (a, b) = (i - 4, (i - 3) % 4);
                if !is_flat(sides[a]) || !is_flat(sides[b]) {
                    continue;
                }
                let way = [SIDES[a][0] + SIDES[b][0], SIDES[a][1] + SIDES[b][1]];
                (way, enter(world, at, way, self.tall), DIAGONAL)
            };
            let Some((dy, danger)) = found else { continue };
            let to = |c: i8, by: i32| {
                let to = i32::from(c) + by;
                (to.abs() <= Self::REACH).then_some(to as i8)
            };
            let (Some(x), Some(y), Some(z)) = (
                to(node.at[0], way[0]),
                to(node.at[1], dy),
                to(node.at[2], way[1]),
            ) else {
                continue;
            };
            let length = length + UP_OR_DOWN * dy.unsigned_abs() as u16 + danger;
            self.add([x, y, z], from, node.cost.saturating_add(length));
        }
    }
}

impl Default for Search {
    fn default() -> Self {
        Self::new()
    }
}

/// Marks the way through a door. It is as good as any other.
const DOOR: u16 = 1;

/// Whether there is a closed door beside a block that someone could break.
fn is_door<F: Flash>(world: &mut World<F>, from: Pos, [dx, dz]: [i32; 2]) -> bool {
    [0, 1].into_iter().all(|up| {
        let at = Pos {
            x: from.x + dx,
            y: from.y + up,
            z: from.z + dz,
        };
        world.footing(at).matter() == Matter::Door
    })
}

/// Whether a creature can go from one block to one beside it. Returns how far up or down that is,
/// and how much it dislikes the place.
fn enter<F: Flash>(
    world: &mut World<F>,
    from: Pos,
    [dx, dz]: [i32; 2],
    tall: i32,
) -> Option<(i32, u16)> {
    /// Creatures avoid water, but go through it if the way around it is much longer.
    const WATER: u16 = 8 * 16;
    const DEEPEST: i32 = 3;
    let at = |dy: i32| Pos {
        x: from.x + dx,
        y: from.y + dy,
        z: from.z + dz,
    };
    let above = |at: Pos, up: i32| Pos { y: at.y + up, ..at };
    let has_space = |world: &mut World<F>, feet: Pos, mut up: core::ops::Range<i32>| {
        up.all(|up| {
            let footing = world.footing(above(feet, up));
            footing.is_empty() && !footing.hurts()
        })
    };
    // The feet come first, because the ground there is looked up together with what is above.
    let here = world.footing(at(0));
    if !has_space(world, at(0), 1..tall) {
        return None;
    }
    if here.hurts() {
        return None;
    }
    if here.height() >= Footing::FULL {
        // It has to jump, which needs space above both blocks.
        let fits = here.height() == Footing::FULL
            && has_space(world, at(1), 0..tall)
            && has_space(world, from, tall..tall + 1);
        return fits.then_some((1, 0));
    }
    if here.matter() == Matter::Water {
        return Some((0, WATER));
    }
    if !here.is_empty() {
        return Some((0, 0));
    }
    for down in 1..=DEEPEST + 1 {
        let below = world.footing(at(-down));
        if below.hurts() {
            return None;
        }
        if below.matter() == Matter::Water {
            return Some((-down, WATER));
        }
        match below.height() {
            0 => {}
            1..Footing::FULL => return Some((-down, 0)),
            Footing::FULL => return Some((1 - down, 0)),
            _ => return None,
        }
    }
    None
}

/// The height of the ground in a block that someone stands in.
pub fn floor<F: Flash>(world: &mut World<F>, at: Pos) -> f32 {
    let footing = world.footing(at);
    match footing.matter() {
        Matter::Door => 0.0, // nobody stands on top of it
        _ => f32::from(footing.height()) / 16.0,
    }
}
