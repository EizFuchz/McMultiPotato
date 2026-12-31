//! Chests, furnaces and other blocks that open a window.
//!
//! What they hold is stored along with the changes to the world. Each one gets a chunk of its own
//! far outside the world, like the players. Only those that someone has open are in RAM, and
//! furnaces that burn.

use crate::{
    blocks::{Block, Blocks, Pos, Property},
    edits::{Chunk, Edits, Failed, Flash},
    game::MAX_PLAYERS,
    generated::{
        ids::{block, item, registry::*},
        recipes::COOKED,
    },
    inventory::{Stack, Window},
    items::Item,
    terrain::MIN_Y,
    world::World,
};

pub const CHEST_SLOTS: usize = 27;
/// The slots of a furnace.
pub const INPUT: usize = 0;
pub const FUEL: usize = 1;
pub const OUTPUT: usize = 2;
const FURNACE_SLOTS: usize = 3;

/// Each player can have both halves of a double chest open.
const MAX_CHESTS: usize = 2 * MAX_PLAYERS;
/// Furnaces that burn or are open.
pub const MAX_FURNACES: usize = 24;

/// The X coordinates of the chunks for the contents. The furthest one in the world is about 1.9
/// million, and players use the largest number.
const CONTENTS_X: i32 = 0x4000_0000;
const ENDER_CHESTS_X: i32 = i32::MAX - 1;
/// This one chunk remembers which furnaces burn.
const BURNING: Chunk = (i32::MAX - 2, 0);

/// Numbers for each slot: the item, how many, and how much they have been used.
const PARTS: usize = 3;
/// How a furnace is doing, after the numbers for its slots.
const PROGRESS: usize = FURNACE_SLOTS * PARTS;
const FURNACE_NUMBERS: usize = PROGRESS + 4;
/// The most hundredths of a point that a furnace remembers.
const MOST_EARNED: u16 = 40_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    CraftingTable,
    Stonecutter,
    SmithingTable,
    Chest,
    EnderChest,
    Barrel,
    Furnace,
    BlastFurnace,
    Smoker,
}

impl Kind {
    pub fn of(state: u16) -> Option<Self> {
        let block = Block::of(state);
        Some(match block.default {
            block::CRAFTING_TABLE => Self::CraftingTable,
            block::STONECUTTER => Self::Stonecutter,
            block::SMITHING_TABLE => Self::SmithingTable,
            block::ENDER_CHEST => Self::EnderChest,
            block::BARREL => Self::Barrel,
            block::FURNACE => Self::Furnace,
            block::BLAST_FURNACE => Self::BlastFurnace,
            block::SMOKER => Self::Smoker,
            _ if block.get(state, Property::Chest).is_some() => Self::Chest,
            _ => return None,
        })
    }

    pub fn is_furnace(self) -> bool {
        matches!(self, Self::Furnace | Self::BlastFurnace | Self::Smoker)
    }

    /// Whether nothing stays in it when it is closed.
    pub fn is_table(self) -> bool {
        matches!(
            self,
            Self::CraftingTable | Self::Stonecutter | Self::SmithingTable
        )
    }

    /// Whether the block has a lid that needs space above.
    pub fn has_lid(self) -> bool {
        matches!(self, Self::Chest | Self::EnderChest)
    }

    /// Whether the contents fall out when the block breaks.
    pub fn spills(self) -> bool {
        !self.is_table() && self != Self::EnderChest
    }

    /// What comes out of this furnace for an item, and how many hundredths of a point that is worth.
    pub fn result(self, item: u16) -> Option<(Stack, u8)> {
        let way = match self {
            Self::Furnace => 1,
            Self::BlastFurnace => 2,
            Self::Smoker => 4,
            _ => 0,
        };
        let index = COOKED.binary_search_by_key(&item, |row| row.0).ok()?;
        let (_, result, ways, points) = COOKED[index];
        (ways & way != 0).then(|| (Stack::new(result.into(), 1), points))
    }

    /// How much faster than a furnace it burns fuel and cooks.
    fn speed(self) -> u16 {
        match self {
            Self::BlastFurnace | Self::Smoker => 2,
            _ => 1,
        }
    }

    /// The sounds of opening and closing it, if there are any.
    pub fn sounds(self, state: u16) -> Option<[i32; 2]> {
        use block::*;
        Some(match (self, Block::of(state).default) {
            (Self::Barrel, _) => [SOUND_BARREL_OPEN, SOUND_BARREL_CLOSE],
            (Self::EnderChest, _) => [SOUND_ENDER_CHEST_OPEN, SOUND_ENDER_CHEST_CLOSE],
            (_, CHEST | TRAPPED_CHEST) => [SOUND_CHEST_OPEN, SOUND_CHEST_CLOSE],
            (_, WEATHERED_COPPER_CHEST | WAXED_WEATHERED_COPPER_CHEST) => [
                SOUND_COPPER_CHEST_WEATHERED_OPEN,
                SOUND_COPPER_CHEST_WEATHERED_CLOSE,
            ],
            (_, OXIDIZED_COPPER_CHEST | WAXED_OXIDIZED_COPPER_CHEST) => [
                SOUND_COPPER_CHEST_OXIDIZED_OPEN,
                SOUND_COPPER_CHEST_OXIDIZED_CLOSE,
            ],
            (Self::Chest, _) => [SOUND_COPPER_CHEST_OPEN, SOUND_COPPER_CHEST_CLOSE],
            _ => return None,
        })
    }
}

/// What a player has open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Opened {
    pub kind: Kind,
    /// The block, or the two halves of a double chest. The first one shows the upper rows.
    pub at: Pos,
    pub other: Option<Pos>,
    /// Where the contents are in [`Containers`].
    places: [u8; 2],
}

impl Opened {
    pub fn blocks(&self) -> impl Iterator<Item = Pos> {
        [Some(self.at), self.other].into_iter().flatten()
    }

    /// How the player sees it.
    pub fn window(&self) -> Window {
        match self.kind {
            Kind::CraftingTable => Window::CraftingTable,
            Kind::Stonecutter => Window::Stonecutter,
            Kind::SmithingTable => Window::Smithing,
            Kind::Chest | Kind::EnderChest | Kind::Barrel => Window::Chest {
                rows: if self.other.is_some() { 6 } else { 3 },
            },
            kind => Window::Furnace(kind),
        }
    }

    /// The kind of window in the protocol, and its title as the client's translations know it.
    pub fn screen(&self) -> (i32, &'static str) {
        match self.kind {
            Kind::CraftingTable => (MENU_CRAFTING, "container.crafting"),
            Kind::Stonecutter => (MENU_STONECUTTER, "container.stonecutter"),
            Kind::SmithingTable => (MENU_SMITHING, "container.upgrade"),
            Kind::Chest if self.other.is_some() => (MENU_DOUBLE_CHEST, "container.chestDouble"),
            Kind::Chest => (MENU_CHEST, "container.chest"),
            Kind::EnderChest => (MENU_CHEST, "container.enderchest"),
            Kind::Barrel => (MENU_CHEST, "container.barrel"),
            Kind::Furnace => (MENU_FURNACE, "container.furnace"),
            Kind::BlastFurnace => (MENU_BLAST_FURNACE, "container.blast_furnace"),
            Kind::Smoker => (MENU_SMOKER, "container.smoker"),
        }
    }

    /// Where the furnace is in [`Containers`], if it is one.
    pub fn furnace(&self) -> Option<usize> {
        let place = usize::from(self.places[0]);
        self.kind.is_furnace().then_some(place)
    }

    /// Whether it includes what another one has at a place in [`Containers`].
    fn includes(&self, other: &Self, place: u8) -> bool {
        let is_furnace = self.kind.is_furnace();
        let mut places = self.blocks().zip(self.places);
        !self.kind.is_table()
            && is_furnace == other.kind.is_furnace()
            && places.any(|(_, own)| own == place)
    }

    fn slots(&self) -> usize {
        match self.window() {
            Window::Chest { rows } => 9 * usize::from(rows),
            Window::Furnace(_) => FURNACE_SLOTS,
            _ => 0,
        }
    }
}

struct Chest {
    key: Chunk,
    stacks: [Stack; CHEST_SLOTS],
    /// Whether it has to be stored.
    is_new: bool,
}

pub struct Furnace {
    pub at: Pos,
    kind: Kind,
    stacks: [Stack; FURNACE_SLOTS],
    /// How long the fire still burns, and how long it did at the start.
    burning: u16,
    burn_time: u16,
    /// How far the item is.
    cooking: u16,
    /// What the player gets who takes out the next result, in hundredths of a point.
    earned: u16,
    is_new: bool,
}

impl Furnace {
    pub fn is_lit(&self) -> bool {
        self.burning > 0
    }

    fn is_busy(&self) -> bool {
        self.is_lit() || self.cooking > 0
    }

    /// The numbers clients show: the fire and the arrow, each with the time for all of it.
    fn progress(&self) -> [u16; 4] {
        [self.burning, self.burn_time, self.cooking, self.cook_time()]
    }

    fn cook_time(&self) -> u16 {
        200 / self.kind.speed()
    }

    /// Lets one tick pass. Returns what does not fit into it any more.
    fn tick(&mut self) -> Stack {
        let mut left = Stack::default();
        self.is_new |= self.is_busy();
        self.burning = self.burning.saturating_sub(1);
        let [input, fuel, output] = self.stacks;
        if !self.is_lit() && (fuel.is_empty() || input.is_empty()) {
            self.cooking = self.cooking.saturating_sub(2);
            return left;
        }
        let result = self.kind.result(input.item);
        let fits = |result: &Stack| {
            let space = result.most().saturating_sub(output.count);
            output.is_empty() || output.is_like(*result) && result.count <= space
        };
        let result = result.filter(|(result, _)| !input.is_empty() && fits(result));
        let Some((result, points)) = result else {
            self.cooking = 0;
            return left;
        };
        if !self.is_lit() {
            self.burning = Item::of(fuel.item).fuel / self.kind.speed();
            self.burn_time = self.burning;
            // The original game rounds up here, and for some numbers that adds a tick.
            let all = f32::from(self.cook_time());
            let rounded = f32::from(self.cooking) / all * all;
            self.cooking += u16::from(rounded > f32::from(self.cooking));
            if self.is_lit() {
                let leftover = Stack::new(Item::of(fuel.item).leftover.into(), 1);
                self.stacks[FUEL] = fuel.of(fuel.count - 1);
                if self.stacks[FUEL].is_empty() {
                    self.stacks[FUEL] = leftover;
                } else {
                    left = leftover;
                }
            }
        }
        if !self.is_lit() {
            self.cooking = 0;
            return left;
        }
        self.is_new = true;
        self.cooking += 1;
        if self.cooking >= self.cook_time() {
            self.cooking = 0;
            self.stacks[OUTPUT] = result.of(output.count + 1);
            self.earned = (self.earned + u16::from(points)).min(MOST_EARNED);
            if input.item == item::WET_SPONGE && self.stacks[FUEL].item == item::BUCKET {
                self.stacks[FUEL] = Stack::new(item::WATER_BUCKET.into(), 1);
            }
            self.stacks[INPUT] = input.of(input.count - 1);
        }
        left
    }

    fn numbers(&self) -> [u16; FURNACE_NUMBERS] {
        let mut numbers = [0; FURNACE_NUMBERS];
        write_stacks(&self.stacks, &mut numbers);
        let progress = [self.burning, self.burn_time, self.cooking, self.earned];
        numbers[PROGRESS..].copy_from_slice(&progress);
        numbers
    }
}

/// What a furnace did in a tick.
pub struct Ticked {
    pub at: Pos,
    /// Whether it burns, if that has changed.
    pub changed: Option<bool>,
    /// Whether nothing happens in it any more.
    pub is_idle: bool,
    /// What does not fit into it any more.
    pub left: Stack,
}

/// The contents of everything that is open or burns.
pub struct Containers {
    chests: [Option<Chest>; MAX_CHESTS],
    furnaces: [Option<Furnace>; MAX_FURNACES],
}

impl Default for Containers {
    fn default() -> Self {
        Self::new()
    }
}

impl Containers {
    pub const fn new() -> Self {
        Self {
            chests: [const { None }; _],
            furnaces: [const { None }; _],
        }
    }

    /// Finds the furnaces again that were burning when the power went out.
    pub fn restore<F: Flash>(&mut self, world: &mut World<F>) -> Result<(), Failed> {
        let mut entries = [0; MAX_FURNACES * ENTRY];
        world.edits.load_numbers(BURNING, &mut entries)?;
        let entries = entries.as_chunks::<ENTRY>().0;
        for (furnace, entry) in self.furnaces.iter_mut().zip(entries) {
            let Some(at) = position(entry) else {
                continue;
            };
            let kind = Kind::of(world.block(at)).filter(|kind| kind.is_furnace());
            if let Some(kind) = kind {
                *furnace = Some(load_furnace(&mut world.edits, at, kind)?);
            }
        }
        Ok(())
    }

    /// Gets the contents of a block. `None` if there is no space for more furnaces.
    pub fn open<F: Flash>(
        &mut self,
        edits: &mut Edits<F>,
        kind: Kind,
        (at, other): (Pos, Option<Pos>),
        player: Chunk,
    ) -> Result<Option<Opened>, Failed> {
        let mut opened = Opened {
            kind,
            at,
            other,
            places: [0; 2],
        };
        if kind.is_table() {
            return Ok(Some(opened));
        }
        for (half, at) in [Some(at), other].into_iter().flatten().enumerate() {
            let place = match kind {
                Kind::EnderChest => self.open_chest(edits, player)?,
                kind if kind.is_furnace() => self.open_furnace(edits, at, kind)?,
                _ => self.open_chest(edits, contents(at))?,
            };
            let Some(place) = place else {
                return Ok(None);
            };
            opened.places[half] = place as u8;
        }
        Ok(Some(opened))
    }

    fn open_chest<F: Flash>(
        &mut self,
        edits: &mut Edits<F>,
        key: Chunk,
    ) -> Result<Option<usize>, Failed> {
        let is_it = |chest: &Option<Chest>| chest.as_ref().is_some_and(|c| c.key == key);
        if let Some(place) = self.chests.iter().position(is_it) {
            return Ok(Some(place));
        }
        let Some(place) = self.chests.iter().position(Option::is_none) else {
            return Ok(None);
        };
        self.chests[place] = Some(Chest {
            key,
            stacks: load_stacks(edits, key)?,
            is_new: false,
        });
        Ok(Some(place))
    }

    fn open_furnace<F: Flash>(
        &mut self,
        edits: &mut Edits<F>,
        at: Pos,
        kind: Kind,
    ) -> Result<Option<usize>, Failed> {
        if let Some(place) = self.furnace_at(at) {
            return Ok(Some(place));
        }
        let Some(place) = self.furnaces.iter().position(Option::is_none) else {
            return Ok(None);
        };
        self.furnaces[place] = Some(load_furnace(edits, at, kind)?);
        Ok(Some(place))
    }

    fn furnace_at(&self, at: Pos) -> Option<usize> {
        let is_it = |furnace: &Option<Furnace>| furnace.as_ref().is_some_and(|f| f.at == at);
        self.furnaces.iter().position(is_it)
    }

    fn stacks(&mut self, opened: &Opened, half: usize) -> (&mut [Stack], &mut bool) {
        let place = usize::from(opened.places[half]);
        if opened.kind.is_furnace() {
            if let Some(furnace) = &mut self.furnaces[place] {
                return (&mut furnace.stacks, &mut furnace.is_new);
            }
        } else if let Some(chest) = &mut self.chests[place] {
            return (&mut chest.stacks, &mut chest.is_new);
        }
        unreachable!("the place is taken for as long as it is open")
    }

    /// Calls `show` with the contents of every slot.
    pub fn show(&mut self, opened: &Opened, mut show: impl FnMut(usize, Stack)) {
        for slot in 0..opened.slots() {
            let (stacks, _) = self.stacks(opened, slot / CHEST_SLOTS);
            show(slot, stacks[slot % CHEST_SLOTS]);
        }
    }

    /// Takes over what a player changed. Returns how many hundredths of a point they get for what
    /// they took out of a furnace.
    pub fn update(&mut self, opened: &Opened, shown: impl Fn(usize) -> Stack) -> u16 {
        let mut earned = 0;
        for slot in 0..opened.slots() {
            let new = shown(slot);
            let (stacks, is_new) = self.stacks(opened, slot / CHEST_SLOTS);
            let old = core::mem::replace(&mut stacks[slot % CHEST_SLOTS], new);
            if old == new {
                continue;
            }
            *is_new = true;
            let place = opened.furnace();
            let Some(furnace) = place.and_then(|place| self.furnaces[place].as_mut()) else {
                continue;
            };
            if slot == INPUT && !new.is_empty() && !(old.is_like(new) && !old.is_empty()) {
                furnace.cooking = 0;
            }
            if slot == OUTPUT {
                earned = core::mem::take(&mut furnace.earned);
            }
        }
        earned
    }

    /// The numbers that the window of a furnace shows.
    pub fn progress(&self, opened: &Opened) -> Option<[u16; 4]> {
        self.furnaces[opened.furnace()?]
            .as_ref()
            .map(Furnace::progress)
    }

    /// Stores what is open.
    pub fn save<F: Flash>(&mut self, edits: &mut Edits<F>, opened: &Opened) -> Result<(), Failed> {
        let mut result = Ok(());
        for (_, place) in opened.blocks().zip(opened.places) {
            result = result.and(match opened.kind {
                kind if kind.is_table() => Ok(()),
                kind if kind.is_furnace() => self.save_furnace(edits, place.into()),
                _ => self.save_chest(edits, place.into()),
            });
        }
        result
    }

    /// Stores what was open. Forgets it if none of the `others` have it open, unless it burns.
    pub fn close<'o, F: Flash>(
        &mut self,
        edits: &mut Edits<F>,
        opened: &Opened,
        others: impl Iterator<Item = &'o Opened> + Clone,
    ) -> Result<(), Failed> {
        let result = self.save(edits, opened);
        for (_, place) in opened.blocks().zip(opened.places) {
            if opened.kind.is_table() || others.clone().any(|other| other.includes(opened, place)) {
                continue;
            }
            let place = usize::from(place);
            if opened.kind.is_furnace() {
                self.furnaces[place].take_if(|furnace| !furnace.is_busy());
            } else {
                self.chests[place] = None;
            }
        }
        result
    }

    fn save_chest<F: Flash>(&mut self, edits: &mut Edits<F>, place: usize) -> Result<(), Failed> {
        if let Some(chest) = &mut self.chests[place]
            && chest.is_new
        {
            let mut numbers = [0; CHEST_SLOTS * PARTS];
            write_stacks(&chest.stacks, &mut numbers);
            edits.store_numbers(chest.key, 0, &numbers)?;
            chest.is_new = false;
        }
        Ok(())
    }

    pub fn save_furnace<F: Flash>(
        &mut self,
        edits: &mut Edits<F>,
        place: usize,
    ) -> Result<(), Failed> {
        if let Some(furnace) = &mut self.furnaces[place]
            && furnace.is_new
        {
            edits.store_numbers(contents(furnace.at), 0, &furnace.numbers())?;
            furnace.is_new = false;
        }
        Ok(())
    }

    /// Lets a tick pass for the furnace at one of the places, if it is near enough to a player.
    pub fn tick(&mut self, place: usize, is_near: impl Fn(Pos) -> bool) -> Option<Ticked> {
        let furnace = self.furnaces[place].as_mut().filter(|f| is_near(f.at))?;
        let was_lit = furnace.is_lit();
        let left = furnace.tick();
        let is_lit = furnace.is_lit();
        Some(Ticked {
            at: furnace.at,
            changed: (was_lit != is_lit).then_some(is_lit),
            is_idle: !furnace.is_busy(),
            left,
        })
    }

    /// Remembers whether the furnace at one of the places burns, so that it goes on after a power
    /// cut.
    pub fn note_fire<F: Flash>(
        &mut self,
        edits: &mut Edits<F>,
        place: usize,
    ) -> Result<(), Failed> {
        let mut entry = [0; ENTRY];
        if let Some(furnace) = &self.furnaces[place]
            && furnace.is_lit()
        {
            entry = entry_for(furnace.at);
        }
        let result = self.save_furnace(edits, place);
        let changed = if entry[0] == 0 { 1 } else { ENTRY };
        let entry = &entry[..changed];
        result.and(edits.store_numbers(BURNING, place * ENTRY, entry))
    }

    /// Forgets a furnace that nobody uses.
    pub fn drop_furnace(&mut self, place: usize) {
        self.furnaces[place] = None;
    }

    /// Empties a block that was removed. Nobody may have it open any more, but what was in it does
    /// not have to be stored yet. Also returns how many hundredths of a point are left in a furnace.
    pub fn clear<F: Flash>(
        &mut self,
        edits: &mut Edits<F>,
        at: Pos,
        kind: Kind,
    ) -> Result<([Stack; CHEST_SLOTS], u16), Failed> {
        let key = contents(at);
        if kind.is_furnace() {
            let furnace = match self.furnace_at(at) {
                Some(place) => {
                    edits.store_numbers(BURNING, place * ENTRY, &[0])?;
                    self.furnaces[place].take()
                }
                None => Some(load_furnace(edits, at, kind)?),
            };
            let mut stacks = [Stack::default(); CHEST_SLOTS];
            let mut earned = 0;
            if let Some(furnace) = furnace {
                stacks[..FURNACE_SLOTS].copy_from_slice(&furnace.stacks);
                earned = furnace.earned;
            }
            edits.forget(key)?;
            return Ok((stacks, earned));
        }
        let mut stacks = load_stacks(edits, key)?;
        let mut chests = self.chests.iter_mut().flatten();
        if let Some(chest) = chests.find(|chest| chest.key == key) {
            stacks = core::mem::replace(&mut chest.stacks, [Stack::default(); _]);
            chest.is_new = false;
        }
        edits.forget(key)?;
        Ok((stacks, 0))
    }
}

/// The chunk that stores the contents of a block. Each position in the world has its own.
pub(crate) fn contents(at: Pos) -> Chunk {
    let y = at.y - MIN_Y;
    (
        CONTENTS_X | (at.x & 0x3FF_FFFF) << 3 | y >> 6,
        (at.z & 0x3FF_FFFF) << 6 | y & 63,
    )
}

/// The chunk that stores what a player has in ender chests.
pub fn ender_chest(player: u32) -> Chunk {
    (ENDER_CHESTS_X, player as i32)
}

/// How many numbers remember a burning furnace, or a campfire with food: whether there is one, and
/// its position.
pub(crate) const ENTRY: usize = 1 + 5;

pub(crate) fn entry_for(at: Pos) -> [u16; ENTRY] {
    let y = (at.y - MIN_Y) as u16;
    let halves = |c: i32| [c as u32 & 0x1FFF, c as u32 >> 13 & 0x1FFF].map(|half| half as u16);
    let ([x, x_high], [z, z_high]) = (halves(at.x), halves(at.z));
    [1, x, x_high, z, z_high, y]
}

pub(crate) fn position(&[is_there, x, x_high, z, z_high, y]: &[u16; ENTRY]) -> Option<Pos> {
    let join = |low: u16, high: u16| (i32::from(high) << 13 | i32::from(low)) << 6 >> 6;
    (is_there != 0).then(|| Pos {
        x: join(x, x_high),
        y: i32::from(y) + MIN_Y,
        z: join(z, z_high),
    })
}

fn write_stacks(stacks: &[Stack], numbers: &mut [u16]) {
    for (stack, numbers) in stacks.iter().zip(numbers.as_chunks_mut::<PARTS>().0) {
        *numbers = [stack.item, stack.count.into(), stack.damage];
    }
}

fn read_stack(&[item, count, damage]: &[u16; PARTS]) -> Stack {
    let mut stack = Stack::new(item.into(), count.into());
    stack.damage = damage.min(Item::of(stack.item).durability.saturating_sub(1));
    stack
}

fn load_stacks<F: Flash>(edits: &mut Edits<F>, key: Chunk) -> Result<[Stack; CHEST_SLOTS], Failed> {
    let mut numbers = [0; CHEST_SLOTS * PARTS];
    edits.load_numbers(key, &mut numbers)?;
    let mut stacks = [Stack::default(); CHEST_SLOTS];
    for (stack, numbers) in stacks.iter_mut().zip(numbers.as_chunks().0) {
        *stack = read_stack(numbers);
    }
    Ok(stacks)
}

fn load_furnace<F: Flash>(edits: &mut Edits<F>, at: Pos, kind: Kind) -> Result<Furnace, Failed> {
    let mut numbers = [0; FURNACE_NUMBERS];
    edits.load_numbers(contents(at), &mut numbers)?;
    let mut furnace = Furnace {
        at,
        kind,
        stacks: [Stack::default(); _],
        burning: numbers[PROGRESS],
        burn_time: numbers[PROGRESS + 1],
        cooking: numbers[PROGRESS + 2],
        earned: numbers[PROGRESS + 3].min(MOST_EARNED),
        is_new: false,
    };
    for (stack, numbers) in furnace.stacks.iter_mut().zip(numbers.as_chunks().0) {
        *stack = read_stack(numbers);
    }
    Ok(furnace)
}
