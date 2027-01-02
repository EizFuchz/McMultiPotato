//! What grows and withers: crops, saplings, farmland and grass.
//!
//! The original game picks three random blocks in each cube of 16 blocks in every tick. That is far
//! too much work here. But only blocks that somebody changed can grow, because nothing else is
//! stored. So the server goes through everything that is stored near the players instead, in the
//! time that the original game needs on average to pick a block once.

use crate::{
    blocks::{
        Block, Blocks, Direction, Draft, FALSE, Pos, Property, Rule, TRUE, flags, gives_shade,
        is_wet,
    },
    copper::weathered,
    edits::{Failed, Flash, PLACES, place},
    game::{Game, show},
    generated::ids::{block::*, item},
    inventory::Stack,
    leaves::{held, is_loose_leaf},
    mining::{Breaker, Random},
    terrain::FILLER,
    weather::is_cauldron,
    world::{Grid, World},
};

/// How often a block has its turn, in ticks.
const TURN: u32 = 4096 / 3;
/// How much [`effort`](World::effort) there may be per tick. When there is more to do, everything
/// takes longer.
const EFFORT: u32 = 256;
/// How much of it is needed for every stored change, without looking up the ground.
const CHANGE: u32 = 1;
/// Plants need this much light to grow.
const LIGHT: u8 = 9;
/// At this age, kelp and vines only get longer with bone meal.
const OLDEST: u8 = 25;

/// How far the way through the storage has come.
pub struct Growth {
    page: u16,
    place: usize,
    /// Parts of pages that should have had their turn by now, in 1/[`TURN`].
    owed: u32,
    /// Where water was found near farmland. Fields need the same water again and again.
    water: [Option<Pos>; 4],
    /// Where the next one is noted.
    oldest: usize,
    /// Pages that got changes from here since the storage was started from the beginning, and the
    /// first of these changes. They must not have another turn right away.
    fresh: [Option<(u16, usize)>; 32],
}

impl Growth {
    pub const fn new() -> Self {
        Self {
            page: 0,
            place: 0,
            owed: 0,
            water: [None; _],
            oldest: 0,
            fresh: [None; _],
        }
    }
}

impl Growth {
    /// Notes where something was stored. When there are too many places, a few blocks have
    /// their turn twice.
    fn note(&mut self, (page, place): (u16, usize)) {
        let fits = |entry: &&mut Option<(u16, usize)>| entry.is_none_or(|(known, _)| known == page);
        if let Some(entry @ None) = self.fresh.iter_mut().find(fits) {
            *entry = Some((page, place));
        }
    }
}

impl Default for Growth {
    fn default() -> Self {
        Self::new()
    }
}

/// What becomes of the ground of the generated world.
enum Ground {
    /// Grass turns into dirt.
    Smothered,
    /// Dirt gets covered with grass, if there is some around.
    Bare,
}

/// Whether anything can happen to a block just because time passes.
fn has_turns(state: u16) -> bool {
    let block = Block::of(state);
    let changes = [
        NETHER_WART,
        COCOA,
        SWEET_BERRY_BUSH,
        SUGAR_CANE,
        CACTUS,
        FARMLAND,
        GRASS_BLOCK,
        MYCELIUM,
        DIRT,
        FIRE,
        LAVA,
        KELP,
        TWISTING_VINES,
        WEEPING_VINES,
        CAVE_VINES,
    ];
    ripe_age(block).is_some()
        || is_loose_leaf(state)
        || is_cauldron(block)
        || block.get(state, Property::Stage).is_some()
        || changes.contains(&block.default)
        || weathered(state).is_some()
}

/// The highest age of a crop that needs farmland, if it is one.
fn ripe_age(crop: &Block) -> Option<u8> {
    match crop.default {
        WHEAT | CARROTS | POTATOES | MELON_STEM | PUMPKIN_STEM => Some(7),
        BEETROOTS => Some(3),
        _ => None,
    }
}

/// How fast a crop grows in a place. More farmland around it is better, and wet farmland much
/// better, but not the same crop on all sides.
pub fn growth_speed(world: &mut impl Blocks, crop: &Block, at: Pos) -> f32 {
    let mut speed = 1.0;
    for x in -1..=1 {
        for z in -1..=1 {
            let ground = world.block(Pos {
                x: at.x + x,
                y: at.y - 1,
                z: at.z + z,
            });
            let share = match Block::of(ground).get(ground, Property::Moisture) {
                None => 0.0,
                Some(0) => 1.0,
                Some(_) => 3.0,
            };
            speed += if (x, z) == (0, 0) { share } else { share / 4.0 };
        }
    }
    use Direction::*;
    let mut same = |at: Pos| Block::of(world.block(at)).is(crop);
    let beside = same(at.next(West)) || same(at.next(East));
    let before = same(at.next(North)) || same(at.next(South));
    let mut at_corner = || {
        let corners = [(North, West), (North, East), (South, West), (South, East)];
        corners.iter().any(|&(a, b)| same(at.next(a).next(b)))
    };
    if beside && before || at_corner() {
        speed /= 2.0;
    }
    speed
}

/// Whether grass below this block turns into dirt.
pub fn smothers(above: u16) -> bool {
    let block = Block::of(above);
    match block.default {
        SNOW => block.get(above, Property::Amount) != Some(0),
        // Only still or falling water and lava fill the whole block.
        fluid @ (WATER | LAVA) => !(1..8).contains(&(above - fluid)),
        _ => gives_shade(above) || is_wet(above),
    }
}

/// How the leaves of a tree are arranged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shape {
    /// Four round layers around the top.
    Round,
    /// Layers that get wider further down.
    Cone,
}

/// A kind of tree that saplings grow into.
struct TreeKind {
    sapling: u16,
    log: u16,
    leaves: u16,
    /// The lowest trunk, and how much can come on top, twice.
    height: [u32; 3],
    shape: Shape,
}

const fn tree(sapling: u16, log: u16, leaves: u16, height: [u32; 3], shape: Shape) -> TreeKind {
    TreeKind {
        sapling,
        log,
        leaves,
        height,
        shape,
    }
}

const TREES: [TreeKind; 4] = [
    tree(OAK_SAPLING, OAK_LOG, OAK_LEAVES, [4, 2, 0], Shape::Round),
    tree(
        BIRCH_SAPLING,
        BIRCH_LOG,
        BIRCH_LEAVES,
        [5, 2, 0],
        Shape::Round,
    ),
    tree(
        JUNGLE_SAPLING,
        JUNGLE_LOG,
        JUNGLE_LEAVES,
        [4, 8, 0],
        Shape::Round,
    ),
    tree(
        SPRUCE_SAPLING,
        SPRUCE_LOG,
        SPRUCE_LEAVES,
        [5, 2, 1],
        Shape::Cone,
    ),
];

/// What a box of blocks says about space for a tree.
const FREE: u8 = 1;
const LOGS: u8 = 2;
/// What a new tree consists of.
const LEAF: u8 = 1;
const TRUNK: u8 = 2;
const SOIL: u8 = 3;

/// Plans a tree that grows from a sapling, as a box to [`fill`](World::fill) and the states for it.
/// `None` if there is not enough space, or if no tree grows from that.
pub fn plan_tree<F: Flash>(
    sapling: u16,
    at: Pos,
    world: &mut World<F>,
    random: &mut Random,
) -> Result<Option<(Grid, [u16; 3])>, Failed> {
    let Some(kind) = TREES.iter().find(|kind| kind.sapling == sapling) else {
        return Ok(None);
    };
    let up_to = |random: &mut Random, most: u32| random.below(most + 1) as i32;
    let [least, more, even_more] = kind.height;
    let height = least as i32 + up_to(random, more) + up_to(random, even_more);
    let cone = kind.shape == Shape::Cone;
    // How far the leaves reach from the trunk, how far up from its end, and how far down.
    let (radius, above, below) = match cone {
        false => (2, 0, 3),
        true => {
            let below = (height - 1 - up_to(random, 1)).max(4);
            (2 + up_to(random, 1), up_to(random, 2), below)
        }
    };

    let corner = Pos {
        x: at.x - radius,
        y: at.y - 1,
        z: at.z - radius,
    };
    let size = [2 * radius + 1, height + above.max(1) + 2, 2 * radius + 1];
    let space = world.survey(corner, size, |state| {
        let block = Block::of(state);
        match (block.has(flags::GIVES_WAY), block.has(flags::LOG)) {
            (true, _) => FREE,
            (_, true) => LOGS,
            _ => 0,
        }
    })?;
    let move_by = |x, y, z| Pos {
        x: at.x + x,
        y: at.y + y,
        z: at.z + z,
    };
    if !move_by(0, height + 1, 0).is_in_world() {
        return Ok(None);
    }
    let (bare, wide) = if cone { (2, 2) } else { (1, 1) };
    for y in 0..=height + 1 {
        let reach = if y < bare { 0 } else { wide };
        for x in -reach..=reach {
            for z in -reach..=reach {
                let place = move_by(x, y, z);
                if place != at && space.get(place) == 0 {
                    return Ok(None);
                }
            }
        }
    }

    let mut plan = Grid::new(corner, size);
    let ground = world.block(at.next(Direction::Down));
    if matches!(Block::of(ground).default, GRASS_BLOCK | FARMLAND | MYCELIUM) {
        plan.set(at.next(Direction::Down), SOIL);
    }
    for y in 0..height {
        let place = move_by(0, y, 0);
        if place == at || space.get(place) == FREE {
            plan.set(place, TRUNK);
        }
    }
    // For cones: the radius now, the largest one so far, and the one to start again from.
    let (mut now, mut most, mut start) = (random.below(2) as i32, 1, 0);
    for y in (-below..=above).rev() {
        let reach = if cone { now } else { 1 - y / 2 };
        for x in -reach..=reach {
            for z in -reach..=reach {
                let is_corner = x.abs() == reach && z.abs() == reach;
                let is_bare = match kind.shape {
                    Shape::Cone => reach > 0,
                    Shape::Round => random.below(2) == 0 || y == 0,
                };
                let place = move_by(x, height + y, z);
                if !(is_corner && is_bare) && space.get(place) == FREE && plan.get(place) == 0 {
                    plan.set(place, LEAF);
                }
            }
        }
        if now >= most {
            (now, start, most) = (start, 1, (most + 1).min(radius));
        } else {
            now += 1;
        }
    }
    Ok(Some((plan, [held(kind.leaves), kind.log, DIRT])))
}

impl<F: Flash> Game<'_, F> {
    /// Lets some of the blocks near players have their turn. Call this in every tick.
    #[inline(never)]
    pub(crate) fn grow(&mut self) -> Result<(), Failed> {
        let chunks = self.chunks_of_players();
        if chunks.iter().all(Option::is_none) {
            return Ok(());
        }
        let (_, pages) = self.world.edits.usage();
        // Many pages in a row may need more time than others. Empty ones make up for that later.
        self.growth.owed = (self.growth.owed + pages).min(pages / 4 * TURN);
        // What is stored one after the other is often the same. These are a state, whether it has
        // turns and whether it smothers grass.
        let mut last_kind = (AIR, has_turns(AIR), smothers(AIR));
        let mut is_first = true;
        let mut end = self.world.effort().wrapping_add(EFFORT);
        let mut result = Ok(());
        while self.growth.owed >= TURN && end.wrapping_sub(self.world.effort()) as i32 > 0 {
            let page = self.growth.page;
            let owner = self.world.edits.owner(page)?;
            if let Some(chunk) = owner.filter(|&chunk| is_near(&chunks, chunk)) {
                let stored = self.world.edits.page(page)?;
                let fresh = self.growth.fresh.iter().flatten();
                let mut fresh = fresh.filter(|(fresh, _)| *fresh == page);
                let end_of_page = fresh.next().map_or(PLACES, |&(_, first)| first);
                let mut known = None;
                while self.growth.place < end_of_page {
                    let i = self.growth.place;
                    self.growth.place += 1;
                    let Some((position, state)) = stored.change(i) else {
                        continue;
                    };
                    let (x, y, z) = place(chunk, position);
                    let at = Pos { x, y, z };
                    let last = self.world.edits.last;
                    self.world.columns = self.world.columns.wrapping_add(CHANGE);
                    if state != last_kind.0 {
                        last_kind = (state, has_turns(state), smothers(state));
                    }
                    let (_, has_turns, smothers) = last_kind;
                    let ground = self.ground_below(at, smothers);
                    if has_turns || ground.is_some() {
                        let known = match &mut known {
                            Some(known) => known,
                            None => {
                                let review = self.world.edits.review(chunk, page, &stored)?;
                                // However long the first one took, something has to get done.
                                let least = self.world.effort().wrapping_add(EFFORT / 2);
                                if is_first && least.wrapping_sub(end) as i32 > 0 {
                                    end = least;
                                }
                                is_first = false;
                                known.insert(review)
                            }
                        };
                        if known.newest >> i & 1 == 1 {
                            // If the ground was changed as well, it has a turn of its own.
                            let ground = ground.filter(|_| known.below[i].is_none());
                            let above = known.above[i];
                            if let Some(ground) = ground {
                                result = result.and(self.affect_ground(at, state, ground));
                            }
                            if self.world.edits.last == last {
                                result = result.and(self.take_turn(at, state, above));
                            }
                        }
                    }
                    if self.world.edits.last != last {
                        self.growth.note(self.world.edits.last);
                        known = None;
                    }
                    let is_late = end.wrapping_sub(self.world.effort()) as i32 <= 0;
                    if is_late || self.later.withering.is_some() {
                        return result; // goes on in the next tick
                    }
                }
            }
            self.growth.owed -= TURN;
            self.growth.place = 0;
            self.growth.page += 1;
            if u32::from(self.growth.page) >= pages {
                self.growth.page = 0;
                self.growth.fresh = [None; _];
            }
        }
        result
    }

    /// Lets a stored block grow, wither or spread, or none of that. `above` is what is stored one
    /// block higher.
    #[inline(never)]
    fn take_turn(&mut self, at: Pos, state: u16, above: Option<u16>) -> Result<(), Failed> {
        let block = Block::of(state);
        let age = block.get(state, Property::Age).unwrap_or(0);
        let older = |by| block.with(state, Property::Age, age + by);
        // First whether anything happens at all, because looking around takes longer.
        match block.default {
            WHEAT | CARROTS | POTATOES | BEETROOTS | MELON_STEM | PUMPKIN_STEM => {
                if block.default == BEETROOTS && self.random.below(3) == 0 {
                    return Ok(());
                }
                self.ripen(at, state, false)
            }
            NETHER_WART if age < 3 && self.random.below(10) == 0 => self.change(at, older(1)),
            COCOA if age < 2 && self.random.below(5) == 0 => self.change(at, older(1)),
            SWEET_BERRY_BUSH if age < 3 && self.random.below(5) == 0 => {
                let above = at.next(Direction::Up);
                if self.world.is_lit(above, LIGHT)? {
                    self.change(at, older(1))?;
                }
                Ok(())
            }
            SUGAR_CANE | CACTUS if self.random.below(8) == 0 => self.grow_up(at, state),
            KELP if age < OLDEST && self.random.below(100) < 14 => {
                self.lengthen(at, state).map(|_| ())
            }
            TWISTING_VINES | WEEPING_VINES | CAVE_VINES
                if age < OLDEST && self.random.below(10) == 0 =>
            {
                self.lengthen(at, state).map(|_| ())
            }
            FARMLAND => self.water_or_dry(at, state),
            FIRE => {
                self.fires.find(at, &mut self.random);
                Ok(())
            }
            LAVA => self.light_beside_lava(at),
            GRASS_BLOCK | MYCELIUM => match smothers(self.above(at, above)) {
                true => self.change(at, DIRT),
                false => Ok(()),
            },
            DIRT => {
                let above = self.above(at, above);
                self.overgrow(at, above)
            }
            _ if is_loose_leaf(state) => {
                self.loosen_leaf(at);
                Ok(())
            }
            _ if is_cauldron(block) => self.fill_cauldron(at, state),
            _ if weathered(state).is_some() => self.weather_copper(at, state),
            _ if block.get(state, Property::Stage).is_some() => {
                let is_time = self.random.below(7) == 0;
                if is_time && self.world.is_lit(at.next(Direction::Up), LIGHT)? {
                    self.advance_tree(at, state)?;
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }

    fn above(&mut self, at: Pos, stored: Option<u16>) -> u16 {
        stored.unwrap_or_else(|| self.world.block(at.next(Direction::Up)))
    }

    /// Lets a crop or stem get riper if it is lucky, or a ripe stem grow a fruit. With
    /// `is_certain`, it needs no luck.
    #[inline(never)]
    fn ripen(&mut self, at: Pos, state: u16, is_certain: bool) -> Result<(), Failed> {
        const ALL: u32 = 1 << 16;
        let block = Block::of(state);
        let (Some(age), Some(ripe)) = (block.get(state, Property::Age), ripe_age(block)) else {
            return Ok(());
        };
        let is_stem = matches!(block.default, MELON_STEM | PUMPKIN_STEM);
        if age >= ripe && !is_stem {
            return Ok(());
        }
        if !is_certain {
            // Even in the best place, the chance is only one in three.
            let luck = self.random.below(ALL);
            if luck * 3 >= ALL {
                return Ok(());
            }
            let speed = growth_speed(&mut self.world, block, at);
            if luck * ((25.0 / speed) as u32 + 1) >= ALL || !self.world.is_lit(at, LIGHT)? {
                return Ok(());
            }
        }
        if age < ripe {
            return self.change(at, block.with(state, Property::Age, age + 1));
        }

        let sides = [North, East, South, West];
        let side = sides[self.random.below(4) as usize];
        let (fruit, attached) = match block.default {
            MELON_STEM => (MELON, ATTACHED_MELON_STEM),
            _ => (PUMPKIN, ATTACHED_PUMPKIN_STEM),
        };
        use Direction::*;
        let beside = at.next(side);
        let ground = self.world.block(beside.next(Down));
        if self.world.block(beside) != AIR || !Block::of(ground).holds(Block::of(OAK_SAPLING)) {
            return Ok(());
        }
        self.change(beside, fruit)?;
        let stem = Block::of(attached).with_facing(attached, side);
        self.change(at, stem)
    }

    /// Lets the end of kelp or vines grow by one block. Returns whether there was space for that.
    #[inline(never)]
    fn lengthen(&mut self, at: Pos, state: u16) -> Result<bool, Failed> {
        let block = Block::of(state);
        let (way, space) = match block.default {
            KELP => (Direction::Up, WATER),
            TWISTING_VINES => (Direction::Up, AIR),
            _ => (Direction::Down, AIR),
        };
        let next = at.next(way);
        let age = block.get(state, Property::Age).unwrap_or(0);
        if !next.is_in_world() || Block::of(self.world.block(next)).default != space {
            return Ok(false);
        }
        let berries = self.random.below(100) < 11;
        let new = block.with(state, Property::Age, (age + 1).min(OLDEST));
        let new = block.with(new, Property::Berries, if berries { TRUE } else { FALSE });
        self.change(next, new)?;
        Ok(true)
    }

    /// Lets sugar cane and cactuses grow, up to three blocks high.
    ///
    /// In the original game they count to 16 for that. Here it is only from 0 to 8 to the next
    /// block, with a chance of one in eight each, which needs fewer changes to be stored.
    #[inline(never)]
    fn grow_up(&mut self, at: Pos, state: u16) -> Result<(), Failed> {
        const HALF: u8 = 8;
        const HIGHEST: i32 = 3;
        let above = at.next(Direction::Up);
        let block = Block::of(state);
        if self.world.block(above) != AIR || !above.is_in_world() {
            return Ok(());
        }
        let mut below = |y: i32| Block::of(self.world.block(Pos { y: at.y - y, ..at })).is(block);
        let height = if !below(1) {
            1
        } else if !below(2) {
            2
        } else {
            HIGHEST
        };
        let is_cactus = block.default == CACTUS;
        let age = block.get(state, Property::Age).unwrap_or(0);
        if age < HALF {
            if height < HIGHEST || is_cactus {
                self.change(at, block.with(state, Property::Age, HALF))?;
            }
            let chance = if height < HIGHEST { 10 } else { 4 };
            if is_cactus && self.random.below(chance) == 0 && self.fits(above, CACTUS) {
                return self.change(above, CACTUS_FLOWER);
            }
        } else if height < HIGHEST {
            self.change(at, block.default)?;
            if self.fits(above, block.default) {
                return self.change(above, block.default);
            }
            self.drop_from(above, Stack::new(item::CACTUS.into(), 1)); // it breaks at once
        }
        Ok(())
    }

    fn fits(&mut self, at: Pos, plant: u16) -> bool {
        Draft::new(&mut self.world).can_grow(at, plant)
    }

    #[inline(never)]
    fn water_or_dry(&mut self, at: Pos, state: u16) -> Result<(), Failed> {
        const WET: u8 = 7;
        let block = Block::of(state);
        let moisture = block.get(state, Property::Moisture).unwrap_or(0);
        let above = at.next(Direction::Up);
        let new = if self.is_near_water(at)? || self.rains_on(above)? {
            WET
        } else {
            moisture.saturating_sub(1)
        };
        if new != moisture {
            self.change(at, block.with(state, Property::Moisture, new))?;
        } else if moisture == 0 {
            let above = Block::of(self.world.block(above));
            let keeps = [WHEAT, TORCHFLOWER_CROP, TORCHFLOWER, PITCHER_CROP];
            let is_used = above.soil == Block::of(WHEAT).soil
                || above.rule == Rule::Gate
                || keeps.contains(&above.default);
            if !is_used {
                self.change(at, DIRT)?;
            }
        }
        Ok(())
    }

    /// Whether there is water within 4 blocks of farmland, on the same level or one higher.
    #[inline(never)]
    fn is_near_water(&mut self, at: Pos) -> Result<bool, Failed> {
        const REACH: i32 = 4;
        for water in self.growth.water.into_iter().flatten() {
            let near = (water.x - at.x).abs().max((water.z - at.z).abs()) <= REACH
                && (0..=1).contains(&(water.y - at.y));
            if near && is_wet(self.world.block(water)) {
                return Ok(true);
            }
        }
        let corner = Pos {
            x: at.x - REACH,
            y: at.y,
            z: at.z - REACH,
        };
        let size = [2 * REACH + 1, 2, 2 * REACH + 1];
        let around = (self.world).survey(corner, size, |state| u8::from(is_wet(state)))?;
        let Some((water, _)) = around.iter().next() else {
            return Ok(false);
        };
        let Growth {
            water: known,
            oldest,
            ..
        } = &mut self.growth;
        known[*oldest] = Some(water);
        *oldest = (*oldest + 1) % known.len();
        Ok(true)
    }

    /// Lets grass spread to a block of dirt, if there is some around.
    fn overgrow(&mut self, at: Pos, above: u16) -> Result<(), Failed> {
        match self.grass_for(at, above)? {
            Some(grass) => self.change(at, grass),
            None => Ok(()),
        }
    }

    /// What grows over a block of dirt. On its own, because changing a block after this needs a lot
    /// of the stack as well.
    #[inline(never)]
    fn grass_for(&mut self, at: Pos, above: u16) -> Result<Option<u16>, Failed> {
        const KINDS: [u16; 2] = [GRASS_BLOCK, MYCELIUM];
        const AROUND: [i32; 3] = [3, 5, 3];
        if smothers(above) || is_wet(above) {
            return Ok(None);
        }
        let corner = Pos {
            x: at.x - 1,
            y: at.y - 1,
            z: at.z - 1,
        };
        let grass = self.world.survey(corner, AROUND, |state| {
            let kind = KINDS.iter().position(|&k| Block::of(state).default == k);
            kind.map_or(0, |kind| kind as u8 + 1)
        })?;
        // In the original game, each block of grass tries this many random places around it. That
        // is the same as if the dirt asks around.
        for _ in 0..4 {
            let [x, y, z] = AROUND.map(|size| self.random.below(size as u32) as i32);
            let from = Pos {
                x: corner.x + x,
                y: corner.y + y,
                z: corner.z + z,
            };
            let kind = usize::from(grass.get(from));
            if kind > 0 && self.world.is_lit(from.next(Direction::Up), LIGHT)? {
                let grass = KINDS[kind - 1];
                let is_snowy = matches!(Block::of(above).default, SNOW | SNOW_BLOCK | POWDER_SNOW);
                let snowy = u8::from(!is_snowy);
                return Ok(Some(Block::of(grass).with(grass, Property::Snowy, snowy)));
            }
        }
        Ok(None)
    }

    /// What a changed block does to the ground of the generated world below it, if anything.
    fn ground_below(&mut self, at: Pos, smothers: bool) -> Option<Ground> {
        let below = at.y - 1;
        let column = self.world.terrain.column(at.x, at.z);
        self.world.columns = self.world.columns.wrapping_add(1);
        let ground = i32::from(column.ground);
        let look = column.kind.look();
        let is_grass = below == ground && Block::of(look.top).default == GRASS_BLOCK;
        let is_dirt = (ground - FILLER..ground).contains(&below) && look.filler == DIRT;
        match smothers {
            true => is_grass.then_some(Ground::Smothered),
            false => is_dirt.then_some(Ground::Bare),
        }
    }

    #[inline(never)]
    fn affect_ground(&mut self, at: Pos, state: u16, ground: Ground) -> Result<(), Failed> {
        let below = at.next(Direction::Down);
        match ground {
            Ground::Smothered => self.change(below, DIRT),
            Ground::Bare => self.overgrow(below, state),
        }
    }

    /// Lets a sapling grow, in two steps.
    fn advance_tree(&mut self, at: Pos, sapling: u16) -> Result<(), Failed> {
        let block = Block::of(sapling);
        if block.get(sapling, Property::Stage) == Some(0) {
            return self.change(at, block.with(sapling, Property::Stage, 1));
        }
        self.plant_tree(at, block)
    }

    /// On its own, because it needs a lot of the stack.
    #[inline(never)]
    fn plant_tree(&mut self, at: Pos, sapling: &Block) -> Result<(), Failed> {
        let plan = plan_tree(sapling.default, at, &mut self.world, &mut self.random)?;
        if let Some((plan, states)) = plan {
            self.world.fill(&plan, &states)?;
            self.show_all(&plan, &states);
        }
        Ok(())
    }

    /// Lets a plant grow with bone meal. Returns whether that is possible.
    pub(crate) fn fertilise(&mut self, at: Pos) -> Result<bool, Failed> {
        let state = self.world.block(at);
        let block = Block::of(state);
        let age = block.get(state, Property::Age).unwrap_or(0);
        let above = at.next(Direction::Up);
        let is_free = above.is_in_world() && self.world.block(above) == AIR;
        let last = ripe_age(block).or(match block.default {
            SWEET_BERRY_BUSH => Some(3),
            COCOA => Some(2),
            _ => None,
        });
        if let Some(last) = last {
            if age >= last {
                return Ok(false);
            }
            let much = 2 + self.random.below(4) as u8;
            let more = match block.default {
                BEETROOTS => much / 3,
                COCOA | SWEET_BERRY_BUSH => 1,
                _ => much,
            };
            let new = block.with(state, Property::Age, (age + more).min(last));
            if more > 0 {
                self.change(at, new)?;
            }
            if age + more >= last && matches!(block.default, MELON_STEM | PUMPKIN_STEM) {
                self.ripen(at, new, true)?;
            }
        } else if TREES.iter().any(|kind| kind.sapling == block.default) {
            if self.random.below(100) < 45 {
                self.advance_tree(at, state)?;
            }
        } else if block.get(state, Property::Berries) == Some(FALSE) {
            self.change(at, block.with(state, Property::Berries, TRUE))?;
        } else if matches!(block.default, KELP | KELP_PLANT) {
            let mut end = at;
            while self.world.block(end) == KELP_PLANT {
                end = end.next(Direction::Up);
            }
            let state = self.world.block(end);
            if Block::of(state).default != KELP || !self.lengthen(end, state)? {
                return Ok(false);
            }
        } else if block.default == GRASS_BLOCK && is_free {
            self.spread_plants(above)?;
        } else if let (SHORT_GRASS | FERN, true) = (block.default, is_free) {
            let tall = if state == FERN {
                LARGE_FERN
            } else {
                TALL_GRASS
            };
            let block = Block::of(tall);
            self.change(at, block.with(tall, Property::Tall, 1))?;
            self.change(above, block.with(tall, Property::Tall, 0))?;
        } else {
            return Ok(false);
        }
        const FERTILISED: i32 = 1505;
        const PARTICLES: i32 = 15;
        self.event(None, FERTILISED, at, PARTICLES);
        Ok(true)
    }

    /// Lets grass and flowers grow on the grass around a place.
    fn spread_plants(&mut self, middle: Pos) -> Result<(), Failed> {
        const REACH: i32 = 4;
        const TRIES: u32 = 128;
        const EMPTY: u8 = 1;
        const GRASS: u8 = 2;
        const WALL: u8 = 3;
        let corner = Pos {
            x: middle.x - REACH,
            y: middle.y - REACH,
            z: middle.z - REACH,
        };
        let around = self.world.survey(corner, [2 * REACH + 1; 3], |state| {
            let block = Block::of(state);
            match block.default {
                AIR => EMPTY,
                GRASS_BLOCK => GRASS,
                _ if block.has(flags::FULL) => WALL,
                _ => 0,
            }
        })?;
        let mut plan = Grid::new(corner, [2 * REACH + 1; 3]);
        for i in 0..TRIES {
            let mut at = middle;
            let mut step = || self.random.below(3) as i32 - 1;
            let on_grass = (0..i / 16).all(|_| {
                at.x += step();
                at.y += step() * (step() + 1) / 2;
                at.z += step();
                let ground = around.get(at.next(Direction::Down));
                ground == GRASS && !matches!(around.get(at), GRASS | WALL)
            });
            if on_grass && around.get(at) == EMPTY && plan.get(at) == 0 {
                let flower = 2 + self.random.below(2) as u8;
                let is_flower = self.random.below(8) == 0;
                plan.set(at, if is_flower { flower } else { 1 });
            }
        }
        let states = [SHORT_GRASS, DANDELION, POPPY];
        self.world.fill(&plan, &states)?;
        self.show_all(&plan, &states);
        Ok(())
    }

    /// Shows everyone many blocks that were stored with [`World::fill`].
    pub(crate) fn show_all(&mut self, grid: &Grid, states: &[u16]) {
        let blocks = || (grid.iter()).map(|(at, number)| (at, states[usize::from(number) - 1]));
        show(self.news, grid.chunks(), blocks);
    }

    /// Lets the fall of a player or a large animal end on farmland, which may turn it into dirt.
    pub(crate) fn trample(&mut self, at: Pos, height: f64) -> Result<(), Failed> {
        if Block::of(self.world.block(at)).default != FARMLAND {
            return Ok(());
        }
        let luck = f64::from(self.random.below(1000)) / 1000.0;
        match luck < height - 0.5 {
            true => self.change(at, DIRT),
            false => Ok(()),
        }
    }

    /// Replaces a block. What can't stay after that drops.
    pub(crate) fn change(&mut self, at: Pos, state: u16) -> Result<(), Failed> {
        let changes = self.plan(|draft| draft.put(at, state));
        self.drop_all(&changes, Some(at), Breaker::NOBODY);
        self.apply(&changes)
    }
}

/// Whether a chunk is near enough to one of these for things to happen there.
pub(crate) fn is_near(players: &[Option<(i32, i32)>], chunk: (i32, i32)) -> bool {
    /// In chunks, like in the original game.
    const NEAR: u32 = 10;
    players.iter().flatten().any(|player| {
        let (x, z) = (chunk.0.abs_diff(player.0), chunk.1.abs_diff(player.1));
        x.max(z) <= NEAR
    })
}
