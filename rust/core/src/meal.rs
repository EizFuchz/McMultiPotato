//! What bone meal does: it lets plants grow, and moss, grass and other things spread.

use crate::{
    blocks::{
        Block, Blocks, Direction, FALSE, Pos, Property, TRUE, column, flags, is_source, without,
    },
    edits::{Failed, Flash},
    game::Game,
    generated::ids::{block::*, item},
    growing::{aged, ripe_age},
    inventory::Stack,
    mining::Random,
    trees::is_sapling,
    world::Grid,
};

/// What can grow on some ground, and how often each of these plants does.
type Mix = [(u16, u8)];

static ON_MOSS: [(u16, u8); 5] = [
    (FLOWERING_AZALEA, 4),
    (AZALEA, 7),
    (MOSS_CARPET, 25),
    (SHORT_GRASS, 50),
    (TALL_GRASS, 10),
];
static ON_PALE_MOSS: [(u16, u8); 3] = [(PALE_MOSS_CARPET, 25), (SHORT_GRASS, 25), (TALL_GRASS, 10)];
static ON_CRIMSON_NYLIUM: [(u16, u8); 3] = [
    (CRIMSON_ROOTS, 87),
    (CRIMSON_FUNGUS, 11),
    (WARPED_FUNGUS, 1),
];
static ON_WARPED_NYLIUM: [(u16, u8); 4] = [
    (WARPED_ROOTS, 85),
    (CRIMSON_ROOTS, 1),
    (WARPED_FUNGUS, 13),
    (CRIMSON_FUNGUS, 1),
];

fn pick(mix: &Mix, random: &mut Random) -> u16 {
    let all = mix.iter().map(|&(_, share)| u32::from(share)).sum();
    let mut luck = random.below(all);
    for &(plant, share) in mix {
        match luck.checked_sub(share.into()) {
            Some(rest) => luck = rest,
            None => return plant,
        }
    }
    mix[0].0
}

/// New plants in the columns around a place, up to one in each.
struct Bed {
    plants: [u16; (Self::WIDE * Self::WIDE) as usize],
    /// Where there is something new: [`GROUND`](Self::GROUND), [`PLANT`](Self::PLANT) or
    /// [`TOP`](Self::TOP).
    plan: Grid,
}

impl Bed {
    /// How far it reaches to the sides, and how far up and down.
    const REACH: i32 = 3;
    const HIGH: i32 = 6;
    const WIDE: i32 = 2 * Self::REACH + 1;
    const SIZE: [i32; 3] = [Self::WIDE, 2 * Self::HIGH + 1, Self::WIDE];

    /// What is below the plants.
    const GROUND: u8 = 1;
    const PLANT: u8 = 2;
    /// The upper half of a plant.
    const TOP: u8 = 3;

    fn corner(middle: Pos) -> Pos {
        Pos {
            x: middle.x - Self::REACH,
            y: middle.y - Self::HIGH,
            z: middle.z - Self::REACH,
        }
    }

    fn around(middle: Pos) -> Self {
        Self {
            plants: [AIR; _],
            plan: Grid::new(Self::corner(middle), Self::SIZE),
        }
    }

    fn index(&self, at: Pos) -> usize {
        let corner = self.plan.corner;
        ((at.z - corner.z) * Self::WIDE + at.x - corner.x) as usize
    }

    fn is_used(&self, at: Pos) -> bool {
        self.plants[self.index(at)] != AIR
    }

    fn put(&mut self, at: Pos, plant: u16) {
        self.plants[self.index(at)] = plant;
        self.plan.set(at, Self::PLANT);
        if Block::of(plant).knows(Property::Tall) {
            self.plan.set(at.next(Direction::Up), Self::TOP);
        }
    }

    fn state(&self, at: Pos, part: u8, ground: u16) -> u16 {
        let plant = self.plants[self.index(at)];
        let half = |half| Block::of(plant).with(plant, Property::Tall, half);
        match part {
            Self::GROUND => ground,
            Self::PLANT => half(1),
            _ => half(0),
        }
    }
}

impl<F: Flash> Game<'_, F> {
    /// Uses bone meal on a block. Returns whether that does anything.
    pub(crate) fn fertilise(&mut self, at: Pos) -> Result<bool, Failed> {
        let has_grown = self.fatten(at)?;
        if has_grown {
            self.sparkle(at);
        }
        Ok(has_grown)
    }

    /// Lets everyone see that bone meal was used.
    fn sparkle(&mut self, at: Pos) {
        const FERTILISED: i32 = 1505;
        const PARTICLES: i32 = 15;
        self.event(None, FERTILISED, at, PARTICLES);
    }

    #[inline(never)]
    fn fatten(&mut self, at: Pos) -> Result<bool, Failed> {
        use Direction::{Down, Up};
        let state = self.world.block(at);
        let block = Block::of(state);
        let age = block.get(state, Property::Age).unwrap_or(0);
        let above = at.next(Up);
        let is_free = above.is_in_world() && self.world.block(above) == AIR;
        let below = at.next(Down);
        match block.default {
            PITCHER_CROP => {
                let is_upper = block.get(state, Property::Tall) == Some(0);
                let at = if is_upper { below } else { at };
                let state = self.world.block(at);
                return match Block::of(state).is(block) {
                    true => self.grow_pitcher(at, state),
                    false => Ok(false),
                };
            }
            MANGROVE_PROPAGULE => {
                const RIPE: u8 = 4;
                if block.get(state, Property::Hanging) != Some(TRUE) || age >= RIPE {
                    return Ok(false);
                }
                self.change(at, aged(state, age + 1))?;
            }
            SHELF_MUSHROOM if age == 0 => self.change(at, aged(state, 1))?,
            _ if is_sapling(block) => {
                if self.random.below(100) < 45 {
                    self.advance_tree(at, state)?;
                }
            }
            AZALEA | FLOWERING_AZALEA => {
                if self.random.below(100) < 45 {
                    self.plant(at, block.default)?;
                }
            }
            RED_MUSHROOM | BROWN_MUSHROOM => {
                if self.random.below(100) < 40 {
                    self.plant(at, block.default)?;
                }
            }
            CRIMSON_FUNGUS | WARPED_FUNGUS => {
                let ground = match block.default {
                    CRIMSON_FUNGUS => CRIMSON_NYLIUM,
                    _ => WARPED_NYLIUM,
                };
                if self.world.block(below) != ground {
                    return Ok(false);
                }
                if self.random.below(100) < 40 {
                    self.plant(at, block.default)?;
                }
            }
            CAVE_VINES | CAVE_VINES_PLANT => {
                if block.get(state, Property::Berries) != Some(FALSE) {
                    return Ok(false);
                }
                self.change(at, block.with(state, Property::Berries, TRUE))?;
            }
            SMALL_DRIPLEAF => self.unfold(at, state)?,
            GRASS_BLOCK if is_free => self.spread_plants(above)?,
            MOSS_BLOCK if is_free => self.spread_moss(above, MOSS_BLOCK, &ON_MOSS)?,
            PALE_MOSS_BLOCK if is_free => {
                self.spread_moss(above, PALE_MOSS_BLOCK, &ON_PALE_MOSS)?;
            }
            CRIMSON_NYLIUM | WARPED_NYLIUM if is_free => {
                self.cover_nylium(above, block.default == WARPED_NYLIUM)?;
            }
            NETHERRACK => return self.cover_netherrack(at),
            SHORT_GRASS | FERN if is_free => {
                let tall = match block.default {
                    FERN => LARGE_FERN,
                    _ => TALL_GRASS,
                };
                self.change_both(at, tall)?;
            }
            SEAGRASS if Block::of(self.world.block(above)).default == WATER => {
                self.change_both(at, TALL_SEAGRASS)?;
            }
            SHORT_DRY_GRASS => self.change(at, TALL_DRY_GRASS)?,
            TALL_DRY_GRASS => return self.spread_beside(at, SHORT_DRY_GRASS),
            BUSH | FIREFLY_BUSH => return self.spread_beside(at, block.default),
            SUNFLOWER => self.drop_from(at, Stack::one(item::SUNFLOWER)),
            LILAC => self.drop_from(at, Stack::one(item::LILAC)),
            ROSE_BUSH => self.drop_from(at, Stack::one(item::ROSE_BUSH)),
            PEONY => self.drop_from(at, Stack::one(item::PEONY)),
            PINK_PETALS | WILDFLOWERS => {
                const MOST: u8 = 3;
                match block.get(state, Property::Amount) {
                    Some(amount @ ..MOST) => {
                        self.change(at, block.with(state, Property::Amount, amount + 1))?;
                    }
                    _ if block.default == WILDFLOWERS => {
                        self.drop_from(at, Stack::one(item::WILDFLOWERS));
                    }
                    _ => self.drop_from(at, Stack::one(item::PINK_PETALS)),
                }
            }
            ROOTED_DIRT => return self.hang_below(at, HANGING_ROOTS),
            MANGROVE_LEAVES => {
                let young = Block::of(MANGROVE_PROPAGULE);
                let young = young.with(young.default, Property::Hanging, TRUE);
                return self.hang_below(at, young);
            }
            PALE_HANGING_MOSS => {
                let end = self.end_of(at, PALE_HANGING_MOSS, Down);
                return self.hang_below(end, PALE_HANGING_MOSS);
            }
            BAMBOO_SAPLING => return self.sprout_bamboo(at),
            BAMBOO => return self.feed_bamboo(at),
            SEA_PICKLE => return self.spread_pickles(at, state),
            default => {
                if let Some((head, body, way)) = column(default) {
                    let end = self.end_of(at, body, way);
                    let end = if self.world.block(end) == state && default == head {
                        end
                    } else {
                        end.next(way)
                    };
                    return self.feed_column(end, head);
                }
                return self.feed_crop(at, state, age);
            }
        }
        Ok(true)
    }

    /// The last block of a row of the same ones.
    fn end_of(&mut self, at: Pos, kind: u16, way: Direction) -> Pos {
        let mut end = at;
        while Block::of(self.world.block(end.next(way))).default == kind {
            end = end.next(way);
        }
        end
    }

    /// Lets a crop get a few stages riper. Returns whether it is one.
    fn feed_crop(&mut self, at: Pos, state: u16, age: u8) -> Result<bool, Failed> {
        let block = Block::of(state);
        let last = ripe_age(block).or(match block.default {
            SWEET_BERRY_BUSH => Some(3),
            COCOA => Some(2),
            _ => None,
        });
        let Some(last) = last.filter(|&last| age < last) else {
            return Ok(false);
        };
        let much = 2 + self.random.below(4) as u8;
        let more = match block.default {
            BEETROOTS => much / 3,
            COCOA | SWEET_BERRY_BUSH | TORCHFLOWER_CROP => 1,
            _ => much,
        };
        let new = aged(state, (age + more).min(last));
        if more > 0 {
            self.change(at, new)?;
        }
        if age + more >= last && matches!(block.default, MELON_STEM | PUMPKIN_STEM) {
            self.ripen(at, new, true)?;
        }
        Ok(true)
    }

    /// Lets kelp, vines or a dripleaf get longer at their end.
    #[inline(never)]
    fn feed_column(&mut self, end: Pos, head: u16) -> Result<bool, Failed> {
        let state = self.world.block(end);
        let block = Block::of(state);
        if block.default != head {
            return Ok(false);
        }
        if head == BIG_DRIPLEAF {
            let facing = block.get(state, Property::Facing).unwrap_or(0);
            return self.add_leaf(end.next(Direction::Up), facing);
        }
        if !self.lengthen(end, state)? {
            return Ok(false);
        }
        if matches!(head, TWISTING_VINES | WEEPING_VINES) {
            // Each further part is less likely than the one before.
            let way = if head == TWISTING_VINES {
                Direction::Up
            } else {
                Direction::Down
            };
            let (mut end, mut chance) = (end.next(way), 0.826);
            while self.random.up_to(1.0) < chance {
                let state = self.world.block(end);
                if !self.lengthen(end, state)? {
                    break;
                }
                end = end.next(way);
                chance *= 0.826;
            }
        }
        Ok(true)
    }

    /// Lets something grow at the lower side of a block, if there is space.
    fn hang_below(&mut self, at: Pos, state: u16) -> Result<bool, Failed> {
        let below = at.next(Direction::Down);
        if !below.is_in_world() || self.world.block(below) != AIR {
            return Ok(false);
        }
        self.change(below, state)?;
        Ok(true)
    }

    /// Turns a plant into one that is two blocks high.
    fn change_both(&mut self, at: Pos, tall: u16) -> Result<(), Failed> {
        let block = Block::of(tall);
        self.change(at, block.with(tall, Property::Tall, 1))?;
        let upper = block.with(tall, Property::Tall, 0);
        self.change(at.next(Direction::Up), upper)
    }

    /// Lets a plant grow on one of the four sides of another one.
    fn spread_beside(&mut self, at: Pos, plant: u16) -> Result<bool, Failed> {
        use Direction::*;
        let (mut place, mut count) = (None, 0);
        for side in [North, East, South, West] {
            let beside = at.next(side);
            if self.world.block(beside) == AIR && self.fits(beside, plant) {
                count += 1;
                if self.random.below(count) == 0 {
                    place = Some(beside);
                }
            }
        }
        let Some(place) = place else {
            return Ok(false);
        };
        self.change(place, plant)?;
        Ok(true)
    }

    /// Puts a big dripleaf somewhere, if there is space. What was one below becomes its stem.
    fn add_leaf(&mut self, at: Pos, facing: u8) -> Result<bool, Failed> {
        let old = self.world.block(at);
        let is_free = matches!(Block::of(old).default, AIR | WATER | SMALL_DRIPLEAF);
        if !at.is_in_world() || !is_free {
            return Ok(false);
        }
        let block = Block::of(BIG_DRIPLEAF);
        let state = block.with(block.default, Property::Facing, facing);
        let water = if is_source(old) { TRUE } else { FALSE };
        self.change(at, block.with(state, Property::Waterlogged, water))?;
        Ok(true)
    }

    /// Turns a small dripleaf into a big one.
    fn unfold(&mut self, at: Pos, state: u16) -> Result<(), Failed> {
        let block = Block::of(state);
        let is_upper = block.get(state, Property::Tall) == Some(0);
        let mut at = if is_upper {
            at.next(Direction::Down)
        } else {
            at
        };
        let above = at.next(Direction::Up);
        let rest = without(self.world.block(above));
        let facing = block.get(state, Property::Facing).unwrap_or(0);
        // The upper half has no roots of its own, so it must not fall down with something in it.
        self.add_leaf(at, facing)?;
        self.change(above, rest)?;
        for _ in 0..1 + self.random.below(4) {
            at = at.next(Direction::Up);
            if !self.add_leaf(at, facing)? {
                break;
            }
        }
        Ok(())
    }

    /// Lets the highest part of bamboo grow by one or two.
    fn feed_bamboo(&mut self, at: Pos) -> Result<bool, Failed> {
        let mut top = self.end_of(at, BAMBOO, Direction::Up);
        let mut has_grown = false;
        for _ in 0..1 + self.random.below(2) {
            if !self.raise_bamboo(top)? {
                break;
            }
            top = top.next(Direction::Up);
            has_grown = true;
        }
        Ok(has_grown)
    }

    /// Lets sea pickles spread on the living corals around them.
    #[inline(never)]
    fn spread_pickles(&mut self, at: Pos, state: u16) -> Result<bool, Failed> {
        const REACH: i32 = 2;
        const MOST: u8 = 3;
        let is_coral = |state| {
            matches!(
                state,
                TUBE_CORAL_BLOCK
                    | BRAIN_CORAL_BLOCK
                    | BUBBLE_CORAL_BLOCK
                    | FIRE_CORAL_BLOCK
                    | HORN_CORAL_BLOCK
            )
        };
        let block = Block::of(state);
        let is_alive = block.get(state, Property::Waterlogged) == Some(TRUE);
        if !is_alive || !is_coral(self.world.block(at.next(Direction::Down))) {
            return Ok(false);
        }
        for x in -REACH..=REACH {
            let wide = REACH - x.abs();
            for z in -wide..=wide {
                for y in -1..=0 {
                    let place = Pos {
                        x: at.x + x,
                        y: at.y + y,
                        z: at.z + z,
                    };
                    if place != at
                        && self.random.below(6) == 0
                        && Block::of(self.world.block(place)).default == WATER
                        && is_coral(self.world.block(place.next(Direction::Down)))
                    {
                        let amount = self.random.below(4) as u8;
                        let new = block.with(SEA_PICKLE, Property::Amount, amount);
                        self.change(place, new)?;
                    }
                }
            }
        }
        self.change(at, block.with(state, Property::Amount, MOST))?;
        Ok(true)
    }

    /// Lets grass and flowers grow on the grass around a place.
    #[inline(never)]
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
        let around = self.world.survey(corner, [2 * REACH + 1; 3], &|state| {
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
            let on_grass = (0..i / 16).all(|_| {
                self.stray(&mut at);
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

    /// Goes one step to somewhere beside a place, at random.
    fn stray(&mut self, at: &mut Pos) {
        let mut step = || self.random.below(3) as i32 - 1;
        at.x += step();
        at.y += step() * (step() + 1) / 2;
        at.z += step();
    }

    /// Lets seagrass grow on the ground below water. Returns whether there is water at all.
    #[inline(never)]
    pub(crate) fn sow_seagrass(&mut self, middle: Pos) -> Result<bool, Failed> {
        const REACH: i32 = 4;
        const TRIES: u32 = 128;
        const FREE: u8 = 1;
        const SOIL: u8 = 2;
        const SEA: u8 = 3;
        if self.world.block(middle) != WATER {
            return Ok(false);
        }
        let corner = Pos {
            x: middle.x - REACH,
            y: middle.y - REACH,
            z: middle.z - REACH,
        };
        let around = self.world.survey(corner, [2 * REACH + 1; 3], &|state| {
            let block = Block::of(state);
            match block.default {
                _ if state == WATER => SEA,
                MAGMA_BLOCK => 0,
                _ if block.has(flags::FULL) => SOIL,
                _ => FREE,
            }
        })?;
        let mut plan = Grid::new(corner, [2 * REACH + 1; 3]);
        for i in 0..TRIES {
            let mut at = middle;
            let is_open = (0..i / 16).all(|_| {
                self.stray(&mut at);
                matches!(around.get(at), FREE | SEA)
            });
            let above = at.next(Direction::Up);
            if !is_open || around.get(at) != SEA || around.get(at.next(Direction::Down)) != SOIL {
                continue;
            }
            match plan.get(at) {
                0 => plan.set(at, 1),
                1 if around.get(above) == SEA && self.random.below(10) == 0 => {
                    plan.set(at, 2);
                    plan.set(above, 3);
                }
                _ => {}
            }
        }
        let tall = |half| Block::of(TALL_SEAGRASS).with(TALL_SEAGRASS, Property::Tall, half);
        let states = [SEAGRASS, tall(1), tall(0)];
        self.world.fill(&plan, &states)?;
        self.show_all(&plan, &states);
        self.sparkle(middle);
        Ok(true)
    }

    /// Turns the ground around a place into moss, where plants grow at once.
    #[inline(never)]
    fn spread_moss(&mut self, middle: Pos, moss: u16, mix: &Mix) -> Result<(), Failed> {
        const EMPTY: u8 = 1;
        const SOIL: u8 = 2;
        const MOSS: u8 = 3;
        /// How much higher or lower the ground can be.
        const STEPS: i32 = Bed::HIGH - 1;
        let around = (self.world).survey(Bed::corner(middle), Bed::SIZE, &|state| match state {
            AIR => EMPTY,
            _ if state == moss => MOSS,
            _ if becomes_moss(state) => SOIL,
            _ => 0,
        })?;
        let mut bed = Bed::around(middle);
        let [wide, long] = [(); 2].map(|()| 2 + self.random.below(2) as i32);
        for x in -wide..=wide {
            for z in -long..=long {
                let edges = u8::from(x.abs() == wide) + u8::from(z.abs() == long);
                if edges == 2 || edges == 1 && self.random.below(4) == 0 {
                    continue;
                }
                let mut at = Pos {
                    x: middle.x + x,
                    z: middle.z + z,
                    ..middle
                };
                let lowest = at.y - STEPS;
                while around.get(at) == EMPTY && at.y > lowest {
                    at.y -= 1;
                }
                let highest = at.y + STEPS;
                while around.get(at) != EMPTY && at.y < highest {
                    at.y += 1;
                }
                let below = at.next(Direction::Down);
                let ground = around.get(below);
                if around.get(at) != EMPTY || !matches!(ground, SOIL | MOSS) {
                    continue;
                }
                if ground == SOIL {
                    bed.plan.set(below, Bed::GROUND);
                }
                if self.random.below(10) < 6 {
                    let plant = pick(mix, &mut self.random);
                    let is_tall = Block::of(plant).knows(Property::Tall);
                    if !is_tall || around.get(at.next(Direction::Up)) == EMPTY {
                        bed.put(at, plant);
                    }
                }
            }
        }
        self.sow(&bed, moss)
    }

    /// Puts new plants and the ground below them where they belong.
    fn sow(&mut self, bed: &Bed, ground: u16) -> Result<(), Failed> {
        let state = |at, part| bed.state(at, part, ground);
        self.world.fill_with(&bed.plan, &state)?;
        self.show_with(&bed.plan, &state);
        Ok(())
    }

    /// Lets roots and fungi grow on nylium.
    #[inline(never)]
    fn cover_nylium(&mut self, middle: Pos, is_warped: bool) -> Result<(), Failed> {
        const EMPTY: u8 = 1;
        /// It holds roots and fungi.
        const SOIL: u8 = 2;
        /// It holds twisting vines and maybe also the others.
        const ROCK: u8 = 3;
        const TRIES: u32 = 9;
        let around = self
            .world
            .survey(Bed::corner(middle), Bed::SIZE, &|state| {
                let block = Block::of(state);
                match state {
                    AIR => EMPTY,
                    NETHERRACK | WARPED_NYLIUM | WARPED_WART_BLOCK => ROCK,
                    _ => SOIL * u8::from(block.holds(Block::of(WARPED_ROOTS))),
                }
            })?;
        let mut bed = Bed::around(middle);
        let mixes: [&Mix; 2] = match is_warped {
            true => [&ON_WARPED_NYLIUM, &[(NETHER_SPROUTS, 1)]],
            false => [&ON_CRIMSON_NYLIUM, &[]],
        };
        for mix in mixes.into_iter().filter(|mix| !mix.is_empty()) {
            for _ in 0..TRIES {
                // The sum of two numbers is more often near the middle.
                let [x, z] =
                    [(); 2].map(|()| self.random.below(3) as i32 + self.random.below(3) as i32 - 2);
                let at = Pos {
                    x: middle.x + x,
                    z: middle.z + z,
                    ..middle
                };
                let plant = pick(mix, &mut self.random);
                let below = at.next(Direction::Down);
                let is_held = match around.get(below) {
                    SOIL => true,
                    ROCK => self.world.block(below) == WARPED_NYLIUM,
                    _ => false,
                };
                if around.get(at) == EMPTY && is_held && !bed.is_used(at) {
                    bed.put(at, plant);
                }
            }
        }
        if is_warped && self.random.below(8) == 0 && !bed.is_used(middle) {
            for _ in 0..TRIES {
                let mut offset =
                    |reach: i32| self.random.below(2 * reach as u32 + 1) as i32 - reach;
                let mut at = Pos {
                    x: middle.x + offset(3),
                    y: middle.y + offset(1) - 1,
                    z: middle.z + offset(3),
                };
                while around.get(at) == EMPTY {
                    at.y -= 1;
                }
                let ground = around.get(at);
                at.y += 1;
                if ground != ROCK || around.get(at) != EMPTY || bed.is_used(at) {
                    continue;
                }
                let height = match self.random.below(15) {
                    0..10 => self.random.below(2),
                    10..12 => 1 + self.random.below(3),
                    _ => 0,
                };
                for _ in 0..height {
                    if around.get(at.next(Direction::Up)) != EMPTY {
                        break;
                    }
                    bed.plan.set(at, Bed::GROUND);
                    at.y += 1;
                }
                let age = 17 + self.random.below(9) as u8;
                bed.put(at, aged(TWISTING_VINES, age));
            }
        }
        self.sow(&bed, TWISTING_VINES_PLANT)
    }

    /// Lets nylium spread to netherrack beside it.
    #[inline(never)]
    fn cover_netherrack(&mut self, at: Pos) -> Result<bool, Failed> {
        if Block::of(self.world.block(at.next(Direction::Up))).has(flags::FULL) {
            return Ok(false);
        }
        let (mut is_crimson, mut is_warped) = (false, false);
        for i in 0..27 {
            let state = self.world.block(Pos {
                x: at.x + i % 3 - 1,
                y: at.y + i / 9 - 1,
                z: at.z + i / 3 % 3 - 1,
            });
            is_crimson |= state == CRIMSON_NYLIUM;
            is_warped |= state == WARPED_NYLIUM;
        }
        let new = match (is_crimson, is_warped) {
            (false, false) => return Ok(false),
            (true, true) if self.random.below(2) == 0 => WARPED_NYLIUM,
            (true, _) => CRIMSON_NYLIUM,
            _ => WARPED_NYLIUM,
        };
        self.change(at, new)?;
        Ok(true)
    }
}

/// Whether moss spreads to a block.
fn becomes_moss(state: u16) -> bool {
    matches!(
        Block::of(state).default,
        STONE
            | GRANITE
            | DIORITE
            | ANDESITE
            | TUFF
            | DEEPSLATE
            | DIRT
            | COARSE_DIRT
            | ROOTED_DIRT
            | MUD
            | MUDDY_MANGROVE_ROOTS
            | MOSS_BLOCK
            | PALE_MOSS_BLOCK
            | GRASS_BLOCK
            | PODZOL
            | MYCELIUM
    )
}
