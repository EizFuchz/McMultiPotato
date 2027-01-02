//! What a click on a block does, apart from doors and windows.

use crate::{
    beds,
    blocks::{
        Block, Blocks, Changes, Click, Direction, FALSE, FIRST_HEAD, Need, Pos, Property, TRUE,
        flags, is_replaceable, is_sign, is_source, is_wet,
    },
    bytes::Put,
    campfires::{self, is_campfire},
    edits::{Failed, Flash},
    fire::EXTINGUISHED,
    game::{Game, Mode, pack, write_sound},
    generated::{
        blocks::COMBINED,
        feats::{HUSBANDRY_WAX_OFF, HUSBANDRY_WAX_ON},
        ids::{
            block::{self, *},
            item::{
                self, BONE_MEAL, BUCKET, FIRE_CHARGE, FLINT_AND_STEEL, FROGSPAWN, GLASS_BOTTLE,
                GLOW_BERRIES, HANGING_ROOTS, HONEYCOMB, LAVA_BUCKET, LILY_PAD, POTION,
                POWDER_SNOW_BUCKET, PUMPKIN_SEEDS, SHEARS, SWEET_BERRIES, WATER_BUCKET,
            },
            packet::play::clientbound,
            registry::*,
        },
        items::{COMPOST, WAX},
    },
    herds::Species,
    inventory::{SLOTS, Stack},
    items::{Change, Food, Item, Way},
    loose::Loose,
    mining::Breaker,
    swimming::holds_water,
    tnt::is_tnt,
    view,
};

/// The levels of a composter: with 7 it is done after a moment, and then it has 8.
const FULL_COMPOSTER: u8 = 7;
const READY_COMPOSTER: u8 = 8;
/// The highest level of water in a cauldron.
const FULL_CAULDRON: u8 = 2;

/// One bite of a cake.
const CAKE_BITE: Food = Food {
    nutrition: 2,
    saturation: 0.4,
    always: false,
    ticks: 0,
    leftover: 0,
    effects: &[],
};

/// What the instruments of note blocks sound like, beginning with the ones that play notes.
const INSTRUMENTS: [i32; 26] = [
    SOUND_NOTE_BLOCK_HARP,
    SOUND_NOTE_BLOCK_BASEDRUM,
    SOUND_NOTE_BLOCK_SNARE,
    SOUND_NOTE_BLOCK_HAT,
    SOUND_NOTE_BLOCK_BASS,
    SOUND_NOTE_BLOCK_FLUTE,
    SOUND_NOTE_BLOCK_BELL,
    SOUND_NOTE_BLOCK_GUITAR,
    SOUND_NOTE_BLOCK_CHIME,
    SOUND_NOTE_BLOCK_XYLOPHONE,
    SOUND_NOTE_BLOCK_IRON_XYLOPHONE,
    SOUND_NOTE_BLOCK_COW_BELL,
    SOUND_NOTE_BLOCK_DIDGERIDOO,
    SOUND_NOTE_BLOCK_BIT,
    SOUND_NOTE_BLOCK_BANJO,
    SOUND_NOTE_BLOCK_PLING,
    SOUND_NOTE_BLOCK_TRUMPET,
    SOUND_NOTE_BLOCK_TRUMPET_EXPOSED,
    SOUND_NOTE_BLOCK_TRUMPET_OXIDIZED,
    SOUND_NOTE_BLOCK_TRUMPET_WEATHERED,
    SOUND_NOTE_BLOCK_IMITATE_ZOMBIE,
    SOUND_NOTE_BLOCK_IMITATE_SKELETON,
    SOUND_NOTE_BLOCK_IMITATE_CREEPER,
    SOUND_NOTE_BLOCK_IMITATE_ENDER_DRAGON,
    SOUND_NOTE_BLOCK_IMITATE_WITHER_SKELETON,
    SOUND_NOTE_BLOCK_IMITATE_PIGLIN,
];

fn is_lit(state: u16) -> bool {
    Block::of(state).get(state, Property::Lit) == Some(TRUE)
}

fn is_candle(block: &Block) -> bool {
    block.knows(Property::Lit) && block.knows(Property::Amount)
}

fn is_candle_cake(block: &Block) -> bool {
    block.knows(Property::Lit) && block.need == Need::Solid
}

/// The sounds of a button when it goes in and out, and how many ticks that takes.
fn button(block: &Block) -> Option<([i32; 2], u32)> {
    let is_button =
        block.knows(Property::Face) && block.knows(Property::Powered) && !block.has(flags::SWITCH);
    let (sounds, ticks) = match block.default {
        STONE_BUTTON | POLISHED_BLACKSTONE_BUTTON => (
            [SOUND_STONE_BUTTON_CLICK_ON, SOUND_STONE_BUTTON_CLICK_OFF],
            20,
        ),
        CHERRY_BUTTON => (
            [
                SOUND_CHERRY_WOOD_BUTTON_CLICK_ON,
                SOUND_CHERRY_WOOD_BUTTON_CLICK_OFF,
            ],
            30,
        ),
        BAMBOO_BUTTON => (
            [
                SOUND_BAMBOO_WOOD_BUTTON_CLICK_ON,
                SOUND_BAMBOO_WOOD_BUTTON_CLICK_OFF,
            ],
            30,
        ),
        CRIMSON_BUTTON | WARPED_BUTTON => (
            [
                SOUND_NETHER_WOOD_BUTTON_CLICK_ON,
                SOUND_NETHER_WOOD_BUTTON_CLICK_OFF,
            ],
            30,
        ),
        _ => (
            [SOUND_WOODEN_BUTTON_CLICK_ON, SOUND_WOODEN_BUTTON_CLICK_OFF],
            30,
        ),
    };
    is_button.then_some((sounds, ticks))
}

/// What an item turns a block into when it goes into it: a flower pot, or a cake.
fn combined(item: u16, block: &Block) -> Option<u16> {
    let is_it = |row: &&(u16, u16, u16)| (row.0, row.1) == (item, block.first);
    let row = COMBINED.iter().find(is_it)?;
    Some(Block::of(row.2).default)
}

/// What is in a flower pot.
fn potted(state: u16) -> Option<u16> {
    let is_it = |row: &&(u16, u16, u16)| (row.1, row.2) == (FLOWER_POT, state);
    COMBINED.iter().find(is_it).map(|row| row.0)
}

/// Whether liquids from a bucket take the place of a block.
fn gives_way(state: u16) -> bool {
    is_replaceable(state)
        || Block::of(state).has(flags::WASHED)
        || Block::of(state).default == SUGAR_CANE
}

/// The block with water in it, if it can hold some.
fn waterlogged(state: u16) -> Option<u16> {
    const DOUBLE: u8 = 2;
    let block = Block::of(state);
    let holds = block.get(state, Property::Waterlogged) == Some(FALSE)
        && block.get(state, Property::Slab) != Some(DOUBLE);
    holds.then(|| {
        let state = block.with(state, Property::Waterlogged, TRUE);
        block.with(state, Property::Lit, FALSE)
    })
}

impl<F: Flash> Game<'_, F> {
    /// Uses a block, with or without an item. Returns whether the click had a purpose.
    #[inline(never)]
    pub(crate) fn use_block(
        &mut self,
        slot: usize,
        hand: usize,
        item: u16,
        click: &Click,
    ) -> Result<bool, Failed> {
        let at = click.at;
        let state = self.world.block(at);
        let block = Block::of(state);
        match block.default {
            CAKE => {
                let bites = block.get(state, Property::Bites).unwrap_or(0);
                if let (0, Some(new)) = (bites, combined(item, block)) {
                    self.change(at, new)?;
                    self.sound(None, SOUND_CAKE_ADD_CANDLE, at, 1.0, 1.0);
                    self.consume(slot, hand, 0);
                    return Ok(true);
                }
                let left = block.with(state, Property::Bites, bites + 1);
                let left = if left == state { AIR } else { left };
                return self.eat_cake(slot, at, left);
            }
            BELL => return Ok(self.ring(click, state)),
            NOTE_BLOCK => {
                const NOTES: u8 = 25;
                let is_head =
                    Block::for_item(item).is_some_and(|block| block.instrument >= FIRST_HEAD);
                if is_head && click.face == Direction::Up {
                    return Ok(false);
                }
                let note = block.get(state, Property::Note).unwrap_or(0);
                let new = block.with(state, Property::Note, (note + 1) % NOTES);
                self.change(at, new)?;
                self.play_note(at);
            }
            TNT if matches!(item, FLINT_AND_STEEL | FIRE_CHARGE) => {
                let by = self.players[slot].as_ref().map_or(0, |p| p.id as u16);
                if self.light_tnt(at, by)? {
                    self.use_lighter(slot, hand, item);
                }
            }
            PUMPKIN if item == SHEARS => self.carve(slot, hand, click)?,
            COMPOSTER => return self.use_composter(slot, hand, item, at),
            CAULDRON | WATER_CAULDRON | LAVA_CAULDRON | POWDER_SNOW_CAULDRON => {
                if matches!(item, GLASS_BOTTLE | POTION) {
                    return self.use_bottle(slot, hand, at);
                }
                return self.use_cauldron(slot, hand, item, at);
            }
            SWEET_BERRY_BUSH => {
                let age = block.get(state, Property::Age).unwrap_or(0);
                if age < 2 || age == 2 && item == BONE_MEAL {
                    return Ok(false);
                }
                let count = 1 + self.random.below(2) as i32 + i32::from(age == 3);
                let new = block.with(state, Property::Age, 1);
                let sound = SOUND_SWEET_BERRY_BUSH_PICK_BERRIES;
                self.pick(at, Stack::new(SWEET_BERRIES.into(), count), new, sound)?;
            }
            _ if block.get(state, Property::Berries) == Some(TRUE) => {
                let new = block.with(state, Property::Berries, FALSE);
                let sound = SOUND_CAVE_VINES_PICK_BERRIES;
                self.pick(at, Stack::new(GLOW_BERRIES.into(), 1), new, sound)?;
            }
            _ if is_campfire(state) => {
                if campfires::cooked(item).is_some() {
                    if self.put_on_campfire(at, item)? {
                        self.consume(slot, hand, 0);
                    }
                } else if is_shovel(item) && is_lit(state) {
                    self.change(at, block.with(state, Property::Lit, FALSE))?;
                    self.event(None, EXTINGUISHED, at, 0);
                    self.wear_held(slot, hand);
                } else {
                    return Ok(false);
                }
            }
            _ if beds::is_bed(state) => self.use_bed(slot, at)?,
            _ if is_sign(state) => {
                let hangs = |block: &Block| block.rule == crate::blocks::Rule::HangingSign;
                let continues = hangs(block)
                    && Block::for_item(item).is_some_and(hangs)
                    && match block.facing(state) {
                        Some(facing) => facing.axis() != click.face.axis(),
                        None => click.face == Direction::Down,
                    };
                return Ok(!continues && self.use_sign(slot, hand, item, at)?);
            }
            _ if is_candle(block) => {
                if item != 0 || !is_lit(state) {
                    return Ok(false);
                }
                self.put_out(at, state)?;
            }
            _ if is_candle_cake(block) => {
                if matches!(item, FLINT_AND_STEEL | FIRE_CHARGE) {
                    return Ok(false);
                }
                if item == 0 && is_lit(state) && click.cursor[1] > 0.5 {
                    self.put_out(at, state)?;
                    return Ok(true);
                }
                let left = Block::of(CAKE).with(CAKE, Property::Bites, 1);
                if !self.eat_cake(slot, at, left)? {
                    return Ok(false);
                }
                self.drop_block(at, state, Breaker::NOBODY);
            }
            _ if block.default == FLOWER_POT => {
                if let Some(new) = combined(item, block) {
                    self.change(at, new)?;
                    self.consume(slot, hand, 0);
                }
            }
            _ => {
                if let Some(plant) = potted(state) {
                    if combined(item, Block::of(FLOWER_POT)).is_none() {
                        self.change(at, FLOWER_POT)?;
                        self.with_inventory(slot, |inventory, thrown| {
                            let mut plant = Stack::new(plant.into(), 1);
                            if !inventory.add(&mut plant) {
                                thrown(plant);
                            }
                        });
                    }
                } else if let Some((sounds, ticks)) = button(block) {
                    if !self.later.is_waiting(at) && self.later.wait(at, self.ticks + ticks) {
                        // Nobody has to remember this, so it is not stored.
                        self.show(at, block.with(state, Property::Powered, TRUE));
                        self.sound(Some(slot), sounds[0], at, 1.0, 1.0);
                        self.send_signal(at);
                    }
                } else {
                    return Ok(false);
                }
            }
        }
        Ok(true)
    }

    /// Uses an item on a block that has no use of its own.
    #[inline(never)]
    pub(crate) fn use_on(
        &mut self,
        slot: usize,
        hand: usize,
        item: u16,
        click: &Click,
    ) -> Result<(), Failed> {
        let at = click.at;
        let state = self.world.block(at);
        match item {
            // Water lilies only care about the water that the player sees.
            0 | LILY_PAD | FROGSPAWN => return Ok(()),
            POTION => return self.soak(slot, hand, at, click.face),
            BONE_MEAL => {
                if self.fertilise(at)? {
                    self.consume(slot, hand, 0);
                }
                return Ok(());
            }
            FLINT_AND_STEEL | FIRE_CHARGE => return self.light(slot, hand, item, click),
            _ if item == LAVA_BUCKET || holds_water(item) => {
                return self.pour(slot, hand, item, click);
            }
            _ => {}
        }
        if self.hang_up(slot, hand, item, click)? {
            return Ok(());
        }
        if let Some(species) = Species::from_egg(item) {
            let is_free = !Block::of(state).has(flags::SOLID);
            let place = if is_free { at } else { at.next(click.face) };
            if self.hatch(slot, species, place)? {
                self.consume(slot, hand, 0);
            }
            return Ok(());
        }
        match Item::of(item).tool().change_of(Block::of(state)) {
            Some(change) => self.use_tool(slot, hand, item, click, change),
            None => self.place(slot, hand, item, click),
        }
    }

    /// Changes a block with a tool.
    #[inline(never)]
    fn use_tool(
        &mut self,
        slot: usize,
        hand: usize,
        item: u16,
        click: &Click,
        change: &Change,
    ) -> Result<(), Failed> {
        let changes = self.plan(|draft| draft.change(click, change));
        if self.carry_out(&changes)? {
            self.finish_change(slot, hand, item, click, change);
        }
        Ok(())
    }

    /// Places the block that belongs to an item.
    #[inline(never)]
    fn place(&mut self, slot: usize, hand: usize, item: u16, click: &Click) -> Result<(), Failed> {
        let changes = self.plan(|draft| draft.place(item.into(), click));
        if let (item::RED_MUSHROOM | item::BROWN_MUSHROOM, Some((at, _))) =
            (item, changes.iter().next())
        {
            const BRIGHT: u8 = 13;
            let ground = self.world.block(at.next(Direction::Down));
            let is_good = matches!(
                Block::of(ground).default,
                block::MYCELIUM | block::PODZOL | block::CRIMSON_NYLIUM | block::WARPED_NYLIUM
            );
            if !is_good && self.world.is_lit(at, BRIGHT)? {
                return Ok(());
            }
        }
        let mut is_new_sign =
            |&(at, state): &(Pos, u16)| is_sign(state) && !is_sign(self.world.block(at));
        let sign = changes.iter().find(|change| is_new_sign(change));
        if self.carry_out(&changes)? {
            if let Some((at, _)) = sign {
                self.write_on(slot, at, true);
            }
            if let (Some(player), Some((_, state))) =
                (&mut self.players[slot], changes.iter().next())
            {
                player.has_placed(state);
            }
            self.consume(slot, hand, Item::of(item).leftover);
            if let Some((at, _)) = changes.iter().next() {
                self.assemble(at)?;
            }
        }
        Ok(())
    }

    /// Opens, closes or flips the clicked block. Returns whether the click had a purpose.
    pub(crate) fn flip(&mut self, click: &Click) -> Result<bool, Failed> {
        let mut has_purpose = false;
        let changes = self.plan(|draft| has_purpose = draft.interact(click));
        self.carry_out(&changes)?;
        Ok(has_purpose)
    }

    /// Makes changes, if there are some and no player is in the way. Returns whether it did.
    fn carry_out(&mut self, changes: &Changes) -> Result<bool, Failed> {
        let in_the_way = changes.iter().any(|(at, state)| {
            Block::of(state).has(flags::SOLID)
                && !Block::of(self.world.block(at)).has(flags::SOLID)
                && (self.boats.fills(at)
                    || self.ornaments.fills(at)
                    || self.players.iter().flatten().any(|p| p.is_in(at)))
        });
        if changes.is_empty() || in_the_way {
            return Ok(false);
        }
        self.drop_all(changes, None, Breaker::NOBODY); // a plant beside it, for example
        self.apply(changes)?;
        Ok(true)
    }

    /// Wears out the tool that has changed a block, and lets the others hear it.
    fn finish_change(
        &mut self,
        slot: usize,
        hand: usize,
        item: u16,
        click: &Click,
        &Change(from, to, way): &Change,
    ) {
        const WAX_ON: i32 = 3003;
        const WAX_OFF: i32 = 3004;
        const SCRAPED: i32 = 3005;
        let at = click.at;
        if item == HONEYCOMB {
            self.event(Some(slot), WAX_ON, at, 0);
            self.consume(slot, hand, 0);
            self.achieve(slot, HUSBANDRY_WAX_ON);
            return;
        }
        let (sound, event) = match way {
            Way::Alike if WAX.iter().any(|wax| wax.1 == from) => (SOUND_AXE_WAX_OFF, Some(WAX_OFF)),
            Way::Alike if WAX.iter().any(|wax| wax.0 == from) => (SOUND_AXE_SCRAPE, Some(SCRAPED)),
            Way::Alike => (SOUND_AXE_STRIP, None),
            Way::Open | Way::Roots if to == DIRT_PATH => (SOUND_SHOVEL_FLATTEN, None),
            Way::Open | Way::Roots => (SOUND_HOE_TILL, None),
        };
        self.sound(Some(slot), sound, at, 1.0, 1.0);
        if let Some(event) = event {
            self.event(Some(slot), event, at, 0);
            if event == WAX_OFF {
                self.achieve(slot, HUSBANDRY_WAX_OFF);
            }
        }
        if way == Way::Roots {
            self.drop_from(at.next(click.face), Stack::new(HANGING_ROOTS.into(), 1));
        }
        self.wear_held(slot, hand);
    }

    fn is_creative(&self, slot: usize) -> bool {
        let player = self.players[slot].as_ref();
        player.is_some_and(|player| player.mode == Mode::Creative)
    }

    /// Uses up one of the items in a hand, unless the player is in creative mode. Leaves something
    /// else there, or nothing for 0.
    pub(crate) fn consume(&mut self, slot: usize, hand: usize, leftover: u16) {
        if !self.is_creative(slot) {
            let leftover = Stack::one(leftover);
            self.with_inventory(slot, |i, thrown| i.use_up(hand, leftover, thrown));
        }
    }

    /// Turns one of the items in a hand into another one. Players in creative mode keep it, and only
    /// get the other one if they have none yet.
    pub(crate) fn exchange(&mut self, slot: usize, hand: usize, new: u16) {
        self.swap_one(slot, hand, Stack::one(new));
    }

    /// The same for things that are special.
    pub(crate) fn swap_one(&mut self, slot: usize, hand: usize, mut new: Stack) {
        let is_creative = self.is_creative(slot);
        self.with_inventory(slot, |inventory, thrown| match is_creative {
            true => {
                if (0..SLOTS).all(|place| !inventory.get(place).is_like(new)) {
                    inventory.add(&mut new);
                }
            }
            false => inventory.use_up(hand, new, thrown),
        });
    }

    fn wear_held(&mut self, slot: usize, hand: usize) {
        if !self.is_creative(slot) {
            self.wear(slot, hand, 1);
        }
    }

    /// A random number from 0.8 to 1.2, as the pitch of a sound.
    pub(crate) fn any_pitch(&mut self) -> f32 {
        0.8 + self.random.up_to(0.4)
    }

    /// Takes the berries of a plant.
    fn pick(&mut self, at: Pos, berries: Stack, left: u16, sound: i32) -> Result<(), Failed> {
        self.drop_from(at, berries);
        let pitch = self.any_pitch();
        self.sound(None, sound, at, 1.0, pitch);
        self.change(at, left)
    }

    /// Lets a player take a bite of a cake. Returns whether they wanted one.
    fn eat_cake(&mut self, slot: usize, at: Pos, left: u16) -> Result<bool, Failed> {
        let Some(player) = &mut self.players[slot] else {
            return Ok(false);
        };
        if player.mode == Mode::Survival && !player.body.wants(&CAKE_BITE) {
            return Ok(false);
        }
        player.body.eat(&CAKE_BITE);
        self.change(at, left)?;
        Ok(true)
    }

    /// Puts out candles.
    pub(crate) fn put_out(&mut self, at: Pos, state: u16) -> Result<(), Failed> {
        self.sound(None, SOUND_CANDLE_EXTINGUISH, at, 1.0, 1.0);
        self.change(at, Block::of(state).with(state, Property::Lit, FALSE))
    }

    /// Lights candles or a campfire, or a fire beside anything else.
    #[inline(never)]
    fn light(&mut self, slot: usize, hand: usize, item: u16, click: &Click) -> Result<(), Failed> {
        let at = click.at;
        if !self.light_up(at)? {
            return self.light_fire(slot, hand, item, at.next(click.face));
        }
        self.hear_lighter(slot, item, at);
        self.use_lighter(slot, hand, item);
        Ok(())
    }

    /// Lights a candle or a campfire. Returns false if there is nothing like that.
    pub(crate) fn light_up(&mut self, at: Pos) -> Result<bool, Failed> {
        let state = self.world.block(at);
        let block = Block::of(state);
        let burns = is_candle(block) || is_candle_cake(block) || is_campfire(state);
        if !burns || is_lit(state) || block.get(state, Property::Waterlogged) == Some(TRUE) {
            return Ok(false);
        }
        self.change(at, block.with(state, Property::Lit, TRUE))?;
        Ok(true)
    }

    /// Wears out a lighter, or uses up a fire charge.
    pub(crate) fn use_lighter(&mut self, slot: usize, hand: usize, item: u16) {
        match item {
            FIRE_CHARGE => self.consume(slot, hand, 0),
            _ => self.wear_held(slot, hand),
        }
    }

    /// Cuts a face into a pumpkin.
    fn carve(&mut self, slot: usize, hand: usize, click: &Click) -> Result<(), Failed> {
        const SEEDS: i32 = 4;
        const DELAY: u8 = 10;
        let at = click.at;
        let side = match click.face {
            Direction::Up | Direction::Down => click.player().opposite(),
            side => side,
        };
        self.sound(None, SOUND_PUMPKIN_CARVE, at, 1.0, 1.0);
        self.change(
            at,
            Block::of(CARVED_PUMPKIN).with_facing(CARVED_PUMPKIN, side),
        )?;
        let (x, _, z) = side.step();
        let place = [
            f64::from(at.x) + 0.5 + f64::from(x) * 0.65,
            f64::from(at.y) + 0.1,
            f64::from(at.z) + 0.5 + f64::from(z) * 0.65,
        ];
        let speed = [x as f32 * 0.05, 0.05, z as f32 * 0.05];
        let seeds = Stack::new(PUMPKIN_SEEDS.into(), SEEDS);
        let id = self.new_id();
        self.pile.add(Loose::new(id, seeds, place, speed, DELAY));
        self.wear_held(slot, hand);
        self.assemble(at)
    }

    /// Rings a bell if the click hits it, and not what holds it.
    fn ring(&mut self, click: &Click, state: u16) -> bool {
        const FLOOR: u8 = 0;
        const CEILING: u8 = 1;
        const TOP: f32 = 0.8124;
        const RINGS: u8 = 1;
        let block = Block::of(state);
        let facing = block.facing(state).map(Direction::axis);
        let is_along = facing == Some(click.face.axis());
        let hits = click.face.is_horizontal()
            && click.cursor[1] <= TOP
            && match block.get(state, Property::Bell) {
                Some(FLOOR) => is_along,
                Some(CEILING) => true,
                _ => !is_along,
            };
        if hits {
            self.block_event(click.at, state, [RINGS, click.face as u8]);
            self.sound(None, SOUND_BELL_USE, click.at, 2.0, 1.0);
        }
        hits
    }

    /// Plays a note block, if there is one with space above.
    pub(crate) fn play_note(&mut self, at: Pos) {
        const RECORDS: i32 = 2;
        const VOLUME: f32 = 3.0;
        const SEMITONE: f32 = 1.059_463_1;
        let state = self.world.block(at);
        let block = Block::of(state);
        if block.default != NOTE_BLOCK {
            return;
        }
        let instrument = block.get(state, Property::Instrument).unwrap_or(0);
        let is_head = instrument >= FIRST_HEAD;
        let is_free = is_head || self.world.block(at.next(Direction::Up)) == AIR;
        // The heads of players don't say anything.
        let (Some(&sound), true) = (INSTRUMENTS.get(usize::from(instrument)), is_free) else {
            return;
        };
        let pitch = match block.get(state, Property::Note) {
            Some(note) if !is_head => (0..note).fold(0.5, |pitch, _| pitch * SEMITONE),
            _ => 1.0,
        };
        self.block_event(at, state, [0, 0]);
        let middle = [at.x, at.y, at.z].map(|c| f64::from(c) + 0.5);
        (self.news).publish(None, |p| {
            write_sound(p, sound, RECORDS, middle, VOLUME, pitch)
        });
    }

    /// Tells the clients about something that a block does, which they show on their own.
    pub(crate) fn block_event(&mut self, at: Pos, state: u16, what: [u8; 2]) {
        self.news.publish(None, |p| {
            p.varint(clientbound::BLOCK_EVENT);
            p.i64(pack(at));
            p.put(&what);
            p.varint(Block::index(state) as i32);
        });
    }

    fn use_composter(
        &mut self,
        slot: usize,
        hand: usize,
        item: u16,
        at: Pos,
    ) -> Result<bool, Failed> {
        if self.empty_composter(at)? {
            self.drop_from(at.next(Direction::Up), Stack::new(BONE_MEAL.into(), 1));
            return Ok(true);
        }
        if self.fill_composter(at, item)? {
            self.consume(slot, hand, 0);
            return Ok(true);
        }
        Ok(COMPOST.binary_search_by_key(&item, |row| row.0).is_ok())
    }

    /// Takes the bone meal out of a composter. Returns whether there was some.
    pub(crate) fn empty_composter(&mut self, at: Pos) -> Result<bool, Failed> {
        let state = self.world.block(at);
        let block = Block::of(state);
        if block.get(state, Property::Level) != Some(READY_COMPOSTER) {
            return Ok(false);
        }
        self.sound(None, SOUND_COMPOSTER_EMPTY, at, 1.0, 1.0);
        self.change(at, block.with(state, Property::Level, 0))?;
        Ok(true)
    }

    /// Puts something into a composter. Returns whether there was space for it, and it rots.
    pub(crate) fn fill_composter(&mut self, at: Pos, item: u16) -> Result<bool, Failed> {
        const FILLED: i32 = 1500;
        const TICKS: u32 = 20;
        let state = self.world.block(at);
        let block = Block::of(state);
        let level = block.get(state, Property::Level).unwrap_or(0);
        let Ok(row) = COMPOST.binary_search_by_key(&item, |row| row.0) else {
            return Ok(false);
        };
        let has_space = level < FULL_COMPOSTER;
        let mut new = level;
        if has_space {
            let chance = COMPOST[row].1;
            let rises = level == 0 || self.random.below(100) < chance.into();
            new += u8::from(rises);
            if rises {
                self.change(at, block.with(state, Property::Level, new))?;
            }
            self.event(None, FILLED, at, rises.into());
        }
        // It also has to go on after a restart.
        if new == FULL_COMPOSTER && !self.later.is_waiting(at) {
            self.later.wait(at, self.ticks + TICKS);
        }
        Ok(has_space)
    }

    fn use_cauldron(
        &mut self,
        slot: usize,
        hand: usize,
        item: u16,
        at: Pos,
    ) -> Result<bool, Failed> {
        let state = self.world.block(at);
        let block = Block::of(state);
        let is_covered = is_wet(self.world.block(at.next(Direction::Up)));
        let level = block.get(state, Property::Level);
        let is_full = level.is_none_or(|level| level == FULL_CAULDRON);
        let full = |cauldron| Block::of(cauldron).with(cauldron, Property::Level, FULL_CAULDRON);
        let (new, left, sound) = match (item, block.default) {
            (WATER_BUCKET, _) => (full(WATER_CAULDRON), BUCKET, SOUND_BUCKET_EMPTY),
            (LAVA_BUCKET | POWDER_SNOW_BUCKET, _) if is_covered => return Ok(true),
            (LAVA_BUCKET, _) => (LAVA_CAULDRON, BUCKET, SOUND_BUCKET_EMPTY_LAVA),
            (POWDER_SNOW_BUCKET, _) => {
                let sound = SOUND_BUCKET_EMPTY_POWDER_SNOW;
                (full(POWDER_SNOW_CAULDRON), BUCKET, sound)
            }
            (BUCKET, WATER_CAULDRON) if is_full => (CAULDRON, WATER_BUCKET, SOUND_BUCKET_FILL),
            (BUCKET, LAVA_CAULDRON) => (CAULDRON, LAVA_BUCKET, SOUND_BUCKET_FILL_LAVA),
            (BUCKET, POWDER_SNOW_CAULDRON) if is_full => {
                (CAULDRON, POWDER_SNOW_BUCKET, SOUND_BUCKET_FILL_POWDER_SNOW)
            }
            _ => return Ok(false),
        };
        self.change(at, new)?;
        self.sound(None, sound, at, 1.0, 1.0);
        self.exchange(slot, hand, left);
        Ok(true)
    }

    /// Empties a bucket into the clicked block, or beside it.
    #[inline(never)]
    fn pour(&mut self, slot: usize, hand: usize, item: u16, click: &Click) -> Result<(), Failed> {
        let is_water = holds_water(item);
        let fish = Species::from_bucket(item);
        let mut found = None;
        for at in [click.at, click.at.next(click.face)] {
            let state = self.world.block(at);
            let is_beside = at != click.at;
            let new = if is_water && Block::of(state).knows(Property::Waterlogged) {
                // More water in a block that has some already changes nothing.
                let new = waterlogged(state).or(is_source(state).then_some(state));
                new.filter(|_| is_beside || !click.sneaking)
            } else if is_water && is_beside && is_source(state) {
                Some(state)
            } else if is_beside && gives_way(state) && at.is_in_world() {
                Some(if is_water { WATER } else { LAVA })
            } else {
                None
            };
            found = found.or(new.map(|new| (at, state, new)));
        }
        let Some((at, old, new)) = found else {
            return Ok(());
        };
        if is_lit(old) && Block::of(old).is(Block::of(new)) {
            let sound = if is_campfire(old) {
                SOUND_GENERIC_EXTINGUISH_FIRE
            } else {
                SOUND_CANDLE_EXTINGUISH
            };
            self.sound(None, sound, at, 1.0, 1.0);
        }
        if new != old {
            let changes = self.plan(|draft| draft.put(at, new));
            self.drop_all(&changes, None, Breaker::NOBODY);
            self.apply(&changes)?;
        }
        let sound = match fish {
            Some(_) => SOUND_BUCKET_EMPTY_FISH,
            None if is_water => SOUND_BUCKET_EMPTY,
            None => SOUND_BUCKET_EMPTY_LAVA,
        };
        self.sound(Some(slot), sound, at, 1.0, 1.0);
        self.consume(slot, hand, BUCKET);
        if let Some(species) = fish {
            self.release_swimmer(slot, species, at);
        }
        if let Some(player) = &mut self.players[slot] {
            player.has_poured = true;
        }
        Ok(())
    }

    /// Fills an empty bucket with what the player looks at.
    pub(crate) fn fill_bucket(&mut self, slot: usize, hand: usize) -> Result<(), Failed> {
        let stops =
            |state| is_source(state) || Block::of(state).has(flags::SOLID) || state == POWDER_SNOW;
        let Some(at) = self.look_for(slot, |state| state == LAVA || stops(state)) else {
            return Ok(());
        };
        let state = self.world.block(at);
        let block = Block::of(state);
        let (left, full, sound) = match state {
            WATER => (AIR, WATER_BUCKET, SOUND_BUCKET_FILL),
            LAVA => (AIR, LAVA_BUCKET, SOUND_BUCKET_FILL_LAVA),
            POWDER_SNOW => (AIR, POWDER_SNOW_BUCKET, SOUND_BUCKET_FILL_POWDER_SNOW),
            _ if block.get(state, Property::Waterlogged) == Some(TRUE) => {
                let dry = block.with(state, Property::Waterlogged, FALSE);
                (dry, WATER_BUCKET, SOUND_BUCKET_FILL)
            }
            _ => return Ok(()),
        };
        if state == POWDER_SNOW {
            const BREAKS: i32 = 2001;
            self.event(Some(slot), BREAKS, at, state.into());
        }
        self.change(at, left)?;
        self.sound(Some(slot), sound, at, 1.0, 1.0);
        self.exchange(slot, hand, full);
        Ok(())
    }

    /// Places a plant on top of the water that a player looks at.
    pub(crate) fn put_on_water(&mut self, slot: usize, hand: usize) -> Result<(), Failed> {
        let item = self.item_in(slot, hand);
        let stops = |state| is_source(state) || Block::of(state).has(flags::SOLID);
        let (Some(at), Some(player)) = (self.look_for(slot, stops), &self.players[slot]) else {
            return Ok(());
        };
        let click = Click {
            at: at.next(Direction::Up),
            face: Direction::Up,
            cursor: [0.5; 3],
            yaw: player.yaw,
            pitch: player.pitch,
            sneaking: player.sneaking,
        };
        self.place(slot, hand, item, &click)
    }

    fn item_in(&self, slot: usize, hand: usize) -> u16 {
        let player = self.players[slot].as_ref();
        player.map_or(0, |player| player.inventory.get(hand).item)
    }

    /// The first block in front of a player for which `stop` is true.
    pub(crate) fn look_for(&mut self, slot: usize, stop: impl Fn(u16) -> bool) -> Option<Pos> {
        let player = self.players[slot].as_ref()?;
        let direction = view::direction(player.yaw, player.pitch);
        view::look_for(&mut self.world, player.eyes(), direction, stop)
    }

    /// Goes on with what was left for later.
    #[inline(never)]
    pub(crate) fn go_on(&mut self) -> Result<(), Failed> {
        /// About 5 ms on the ESP32.
        const EFFORT: u32 = 500;
        let begin = self.world.effort();
        let mut result = Ok(());
        while let Some(at) = self.later.due(self.ticks) {
            let state = self.world.block(at);
            let block = Block::of(state);
            let level = block.get(state, Property::Level);
            if let (COMPOSTER, Some(FULL_COMPOSTER)) = (block.default, level) {
                let ready = block.with(state, Property::Level, READY_COMPOSTER);
                result = result.and(self.change(at, ready));
                self.sound(None, SOUND_COMPOSTER_READY, at, 1.0, 1.0);
            } else if let Some((sounds, _)) = button(block) {
                self.show(at, state);
                self.sound(None, sounds[1], at, 1.0, 1.0);
            } else if is_tnt(state) {
                result = result.and(self.light_waiting(at));
            } else if block.default == LAVA {
                result = result.and(self.cool(at));
            }
        }
        result = result.and(self.settle_scaffolding());
        result = result.and(self.look_for_more(EFFORT));
        while self.world.effort().wrapping_sub(begin) < EFFORT {
            let Some(at) = self.later.unsettled.next() else {
                break;
            };
            let changes = self.plan(|draft| draft.look_again(at));
            self.drop_all(&changes, None, Breaker::NOBODY);
            result = result.and(self.apply(&changes));
        }
        result
    }
}

fn is_shovel(item: u16) -> bool {
    let mut changes = Item::of(item).tool().changes.iter();
    changes.any(|change| change.1 == DIRT_PATH)
}
