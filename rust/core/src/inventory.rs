//! What a player carries, and what clicks in the inventory do with it.
//!
//! The client does the same with every click and shows the result right away. That is why the rules
//! here follow the original game exactly, including the odd ones.

use crate::{
    book::Recipe,
    containers::{ADDED, BOTTLES, FUEL, INPUT, Kind, OUTPUT, POWDER},
    crafting::{Grid, craft, cuts, fits_smithing, items_of, matches, upgrade},
    enchantments::Offer,
    extras::Extra,
    generated::{
        blocks::ITEMS,
        ids::item::{BLAZE_POWDER, BUCKET, LAPIS_LAZULI},
    },
    horses,
    items::Item,
    potions::{fits_stand, is_added, is_bottle, most_damage},
    tables::Work,
};

/// Slots as the inventory window numbers them. The first ones are for crafting.
pub const SLOTS: usize = 46;
pub const RESULT: usize = 0;
/// The slots for a helmet, a chestplate, leggings, and boots.
pub const ARMOUR: core::ops::Range<usize> = HELMET..MAIN;
pub const HELMET: usize = 5;
const MAIN: usize = 9;
const HOTBAR: usize = 36;
pub const OTHER_HAND: usize = 45;
/// The crafting grid with its nine places, whichever window it is in.
const GRID: usize = SLOTS;
/// What the mouse holds.
pub const CURSOR: usize = GRID + 9;
/// What is in the chest or furnace that is open, as far as the client knows.
const SHELF: usize = CURSOR + 1;
/// Enough for a double chest.
pub const SHELF_SLOTS: usize = 54;
const PLACES: usize = SHELF + SHELF_SLOTS;
/// Stands for what is special about a result that nobody has taken yet.
const PREVIEW: u16 = u16::MAX;

/// What an item and a count need when they are stored.
const ITEM_BITS: u32 = 11;
const COUNT_BITS: u32 = 7;
const _: () = assert!(ITEMS.len() <= 1 << ITEM_BITS);

/// Some items of one kind.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stack {
    /// The kind, or 0 for none.
    pub item: u16,
    pub count: u8,
    /// How much it has been used already. For bottles, what is in them: see [`crate::potions`].
    pub damage: u16,
    /// What else is special about it: see [`crate::extras`]. 0 for nothing.
    pub extra: u16,
}

impl Stack {
    /// Nothing if there is no such item. Other clients would not survive hearing about it.
    pub fn new(item: i32, count: i32) -> Self {
        match u16::try_from(item) {
            Ok(item) if item != 0 && usize::from(item) < ITEMS.len() && count > 0 => Self {
                item,
                count: count.min(Item::of(item).most.into()) as u8,
                damage: 0,
                extra: 0,
            },
            _ => Self::default(),
        }
    }

    /// A single item, or nothing for 0.
    pub fn one(item: u16) -> Self {
        Self::new(item.into(), 1)
    }

    pub fn is_empty(self) -> bool {
        self.count == 0
    }

    /// The same with another count.
    pub fn of(self, count: u8) -> Self {
        match count {
            0 => Self::default(),
            count => Self { count, ..self },
        }
    }

    /// Whether both are the same kind, used equally, and equally special.
    pub fn is_like(self, other: Self) -> bool {
        (self.item, self.damage, self.extra) == (other.item, other.damage, other.extra)
    }

    /// The numbers that store it. What is special takes the bits that the others never need.
    pub(crate) fn numbers(self) -> [u16; 3] {
        let (high, low) = (self.extra >> 8, self.extra & 0xFF);
        [
            high << ITEM_BITS | self.item,
            low << COUNT_BITS | u16::from(self.count),
            self.damage,
        ]
    }

    pub(crate) fn from_numbers([item, count, damage]: [u16; 3]) -> Self {
        let (high, low) = (item >> ITEM_BITS, count >> COUNT_BITS);
        let item = item & ((1 << ITEM_BITS) - 1);
        let count = count & ((1 << COUNT_BITS) - 1);
        let mut stack = Self::new(item.into(), count.into());
        if !stack.is_empty() {
            stack.damage = damage.min(most_damage(stack.item));
            stack.extra = high << 8 | low;
        }
        stack
    }

    pub fn most(self) -> u8 {
        Item::of(self.item).most
    }
}

/// A window that shows the player's own slots, and more.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Window {
    /// The inventory with a small crafting grid.
    #[default]
    Own,
    CraftingTable,
    /// Chests, barrels and hoppers.
    Chest {
        slots: u8,
    },
    Furnace(Kind),
    /// One place for a block, and the result.
    Stonecutter,
    /// Places for a template, a tool or a piece of armour, and netherite.
    Smithing,
    /// Places for something used, and for what repairs it. The result costs levels.
    Anvil,
    /// Places for two used things of the same kind.
    Grindstone,
    /// Places for an item and for lapis lazuli. There is no result, because the item changes.
    Enchanting,
    /// Places for the saddle and the armour of a horse.
    Horse,
}

impl Window {
    /// The slots of the block that is open, or of the grid with its result.
    fn own_slots(self) -> usize {
        match self {
            Self::Own => 5,
            Self::CraftingTable => 10,
            Self::Chest { slots } => slots.into(),
            Self::Furnace(kind) => kind.slots(),
            Self::Stonecutter | Self::Enchanting => 2,
            Self::Smithing => 4,
            Self::Anvil | Self::Grindstone => 3,
            Self::Horse => horses::TACK,
        }
    }

    /// The slot for the result, if there is one.
    fn result(self) -> Option<usize> {
        match self {
            Self::Own | Self::CraftingTable => Some(0),
            Self::Stonecutter => Some(1),
            Self::Smithing => Some(3),
            Self::Anvil | Self::Grindstone => Some(2),
            Self::Chest { .. } | Self::Furnace(_) | Self::Enchanting | Self::Horse => None,
        }
    }

    pub fn slots(self) -> usize {
        match self {
            Self::Own => SLOTS,
            _ => self.own_slots() + OTHER_HAND - MAIN,
        }
    }

    /// The place that belongs to one of the window's slots.
    pub fn place(self, slot: usize) -> Option<usize> {
        let own = self.own_slots();
        if slot >= self.slots() {
            return None;
        }
        Some(match self {
            Self::Chest { .. } | Self::Furnace(_) | Self::Horse if slot < own => SHELF + slot,
            _ if self.result() == Some(slot) => RESULT,
            Self::Own if slot <= 2 => GRID + slot - 1,
            Self::Own if slot < own => GRID + slot,
            Self::Own => slot,
            Self::CraftingTable if slot < own => GRID + slot - 1,
            _ if slot < own => GRID + slot,
            _ => slot - own + MAIN,
        })
    }

    /// The window's slot that shows a place.
    pub fn slot(self, place: usize) -> Option<usize> {
        let own = self.own_slots();
        let is_shelf = matches!(self, Self::Chest { .. } | Self::Furnace(_) | Self::Horse);
        match place {
            RESULT => self.result(),
            1..SLOTS if self == Self::Own => Some(place),
            MAIN..OTHER_HAND => Some(place - MAIN + own),
            1..SLOTS => None,
            SHELF.. => (is_shelf && place - SHELF < own).then_some(place - SHELF),
            _ => (0..own).find(|&slot| self.place(slot) == Some(place)),
        }
    }

    fn grid(self) -> core::ops::Range<usize> {
        match self {
            Self::Own | Self::CraftingTable => 1..self.own_slots(),
            Self::Chest { .. } | Self::Furnace(_) | Self::Horse => 0..0,
            Self::Enchanting => 0..2,
            _ => 0..self.own_slots() - 1,
        }
    }

    /// The slots of the main part and the hotbar, and where the hotbar begins.
    fn storage(self) -> (core::ops::Range<usize>, usize) {
        let start = match self {
            Self::Own => MAIN,
            _ => self.own_slots(),
        };
        let hotbar = start + HOTBAR - MAIN;
        (start..hotbar + 9, hotbar)
    }
}

const STAND: Window = Window::Furnace(Kind::BrewingStand);

/// The kinds of clicks, with the button or key that was used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Click {
    /// Takes something up, or puts it down.
    Take {
        all: bool,
    },
    /// With the shift key: moves it to the other part of the window.
    Move,
    /// A number key, or the one for the other hand: swaps with that place.
    Swap {
        place: usize,
    },
    /// The middle button in creative mode.
    Copy,
    Throw {
        all: bool,
    },
    /// Starts dragging, adds a slot, or ends it.
    Drag {
        step: i32,
        kind: i32,
    },
    /// A double click: collects everything of the same kind.
    Collect {
        backwards: bool,
    },
}

impl Click {
    /// From the numbers in the packet. `None` if they make no sense.
    pub fn new(mode: i32, button: i32) -> Option<Self> {
        Some(match (mode, button) {
            (0, 0 | 1) => Self::Take { all: button == 0 },
            (1, 0 | 1) => Self::Move,
            (2, 0..=8) => Self::Swap {
                place: HOTBAR + button as usize,
            },
            (2, 40) => Self::Swap { place: OTHER_HAND },
            (3, _) => Self::Copy,
            (4, _) => Self::Throw { all: button == 1 },
            (5, 0..=10) => Self::Drag {
                step: button & 3,
                kind: button >> 2,
            },
            (6, _) => Self::Collect {
                backwards: button != 0,
            },
            _ => return None,
        })
    }
}

/// Spreads what the mouse holds over several slots.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Drag {
    /// Whether it has started.
    active: bool,
    /// 0 for equal parts, 1 for one in each slot, and 2 for full stacks in creative mode.
    kind: i32,
    /// The slots of the window, one bit each.
    slots: Places,
}

/// A set of places, one bit each.
pub type Places = u128;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Inventory {
    stacks: [Stack; PLACES],
    /// The place in the hotbar.
    selected: u8,
    pub window: Window,
    drag: Drag,
    /// What the open stonecutter makes: the item it was chosen for, and its number.
    choice: Option<(u16, u8)>,
    /// Whether something was made since the game has looked.
    pub has_made: bool,
    /// How many levels the player has, and what the open anvil wants for its work.
    pub levels: u16,
    pub cost: u16,
    /// The levels that something has cost since the game has looked.
    pub paid: u16,
    /// How many of the second item an anvil or a grindstone needs.
    used: u8,
    /// Whether something in the open table has changed, and the game has to work out what it offers.
    pub(crate) is_stale: bool,
    /// What the open enchanting table offers.
    pub offers: [Offer; 3],
    /// The name that was typed at the open anvil.
    pub(crate) typed: Extra,
    /// The pieces of armour that the player can't take off, one bit for each.
    pub(crate) bound: u8,
    /// Places the client has to be told about.
    pub news: Places,
}

impl Default for Inventory {
    fn default() -> Self {
        Self {
            stacks: [Stack::default(); _],
            selected: 0,
            window: Window::Own,
            drag: Drag::default(),
            choice: None,
            has_made: false,
            levels: 0,
            cost: 0,
            paid: 0,
            used: 0,
            is_stale: false,
            offers: [Offer::default(); _],
            typed: Extra::default(),
            bound: 0,
            news: 0,
        }
    }
}

/// Receives what players throw away.
pub type Thrown<'a> = &'a mut dyn FnMut(Stack);

/// What all pieces of armour are worth together.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Armour {
    pub points: u8,
    pub toughness: u8,
    /// How much less far a hit throws whoever wears it, in tenths.
    pub steadiness: u8,
}

impl Armour {
    pub(crate) fn of(items: impl IntoIterator<Item = u16>) -> Self {
        let mut all = Self::default();
        for item in items.into_iter().map(Item::of) {
            all.points += item.armour;
            all.toughness += item.toughness;
            all.steadiness += item.steadiness;
        }
        all
    }
}

impl Inventory {
    pub fn selected(&self) -> u8 {
        self.selected
    }

    pub fn select(&mut self, place: i32) {
        self.selected = place.clamp(0, 8) as u8;
    }

    /// The place of the main hand, or the other one.
    pub fn hand(&self, other: bool) -> usize {
        match other {
            true => OTHER_HAND,
            false => HOTBAR + usize::from(self.selected),
        }
    }

    /// What is in the main hand.
    /// How well what the player wears protects them.
    pub fn armour(&self) -> Armour {
        Armour::of(ARMOUR.map(|place| self.stacks[place].item))
    }

    pub fn held(&self) -> Stack {
        self.stacks[self.hand(false)]
    }

    pub fn get(&self, place: usize) -> Stack {
        self.stacks[place]
    }

    /// Changes a place and remembers to tell the client.
    pub fn put(&mut self, place: usize, stack: Stack) {
        let stack = stack.of(stack.count); // nothing always looks the same
        if self.stacks[place] != stack {
            self.stacks[place] = stack;
            self.news |= 1 << place;
        }
    }

    /// What is in a slot of the open chest or furnace.
    pub fn shelf(&self, slot: usize) -> Stack {
        self.stacks[SHELF + slot]
    }

    /// Notes what is in a slot of the open chest or furnace now.
    pub fn set_shelf(&mut self, slot: usize, stack: Stack) {
        self.put(SHELF + slot, stack);
    }

    /// Puts something into a slot, if it is one that players can use. For changes that the client
    /// knows about already.
    pub fn set(&mut self, slot: i32, stack: Stack) {
        if let Ok(slot @ HELMET..SLOTS) = usize::try_from(slot) {
            self.stacks[slot] = stack;
        }
    }

    /// Remembers to tell the client everything.
    pub fn tell_all(&mut self) {
        self.news = (1 << PLACES) - 1;
    }

    /// The same for a client that starts with nothing.
    pub fn tell_new(&mut self) {
        let places = self.stacks.iter().enumerate();
        self.news = places
            .filter(|(_, stack)| !stack.is_empty())
            .fold(0, |news, (place, _)| news | 1 << place);
    }

    /// Takes this many away from a place.
    fn take(&mut self, place: usize, count: u8) -> Stack {
        let stack = self.stacks[place];
        let count = count.min(stack.count);
        self.put(place, stack.of(stack.count - count));
        stack.of(count)
    }

    /// Uses up one of the items in a hand, and leaves something else there.
    pub fn use_up(&mut self, hand: usize, mut leftover: Stack, thrown: Thrown) {
        self.take(hand, 1);
        if self.stacks[hand].is_empty() {
            self.put(hand, leftover);
        } else if !self.add(&mut leftover) {
            thrown(leftover);
        }
    }

    /// Wears out the item in a hand. Returns whether it broke.
    pub fn wear(&mut self, hand: usize, amount: u8) -> bool {
        let mut stack = self.stacks[hand];
        let durability = Item::of(stack.item).durability;
        if stack.is_empty() || durability == 0 {
            return false;
        }
        stack.damage += u16::from(amount);
        let broken = stack.damage >= durability;
        self.put(hand, if broken { Stack::default() } else { stack });
        broken
    }

    /// Swaps what is in the two hands.
    pub fn swap_hands(&mut self) {
        let (main, other) = (self.hand(false), OTHER_HAND);
        let stack = self.stacks[main];
        self.put(main, self.stacks[other]);
        self.put(other, stack);
        self.news |= 1 << main | 1 << other; // the client waits for both
    }

    /// Puts something that can be worn on, and takes off what was there. Returns whether that is
    /// possible.
    pub fn wear_from(&mut self, hand: usize, creative: bool) -> bool {
        let stack = self.stacks[hand];
        let slot = usize::from(Item::of(stack.item).slot);
        if stack.count != 1 || !ARMOUR.contains(&slot) || !creative && self.is_bound(slot) {
            return false;
        }
        self.put(hand, self.stacks[slot]);
        self.put(slot, stack);
        true
    }

    /// Whether a curse keeps something where it is.
    fn is_bound(&self, place: usize) -> bool {
        ARMOUR.contains(&place) && self.bound >> (place - ARMOUR.start) & 1 != 0
    }

    /// Removes one of the held items, or all of them. The client has done the same already.
    pub fn drop_held(&mut self, all: bool) -> Stack {
        let (hand, news) = (self.hand(false), self.news);
        let stack = self.take(hand, if all { u8::MAX } else { 1 });
        self.news = news;
        stack
    }

    /// Selects an item in the hotbar, after putting it there if necessary.
    ///
    /// Outside of creative mode, only what the player has can be selected.
    pub fn pick(&mut self, item: i32, creative: bool) {
        let stack = Stack::new(item, 1);
        let same = |place: &usize| self.stacks[*place].item == stack.item;
        if let Some(place) = (HOTBAR..OTHER_HAND).find(same) {
            self.selected = (place - HOTBAR) as u8;
        } else if let Some(place) = (MAIN..HOTBAR).find(same) {
            let (hand, held) = (self.hand(false), self.held());
            self.put(hand, self.stacks[place]);
            self.put(place, held);
        } else if creative {
            self.put(self.hand(false), stack);
        }
    }

    /// Adds as much of a stack as possible, and leaves the rest. Returns whether all of it fit.
    pub fn add(&mut self, stack: &mut Stack) -> bool {
        while !stack.is_empty() {
            let has_space = |place: &usize| {
                let there = self.stacks[*place];
                !there.is_empty() && there.is_like(*stack) && there.count < there.most()
            };
            let hands = [self.hand(false), OTHER_HAND];
            let storage = || (HOTBAR..OTHER_HAND).chain(MAIN..HOTBAR);
            let free = |place: &usize| self.stacks[*place].is_empty();
            let joined = hands.into_iter().chain(storage()).find(has_space);
            let Some(place) = joined.or_else(|| storage().find(free)) else {
                return false;
            };
            let there = self.stacks[place].count;
            let moved = stack.count.min(stack.most() - there);
            self.put(place, stack.of(there + moved));
            *stack = stack.of(stack.count - moved);
        }
        true
    }

    /// Closes the window, and puts back what would be lost with it.
    pub fn close(&mut self, thrown: Thrown) {
        for place in GRID..=CURSOR {
            let mut stack = self.take(place, u8::MAX);
            if !self.add(&mut stack) {
                thrown(stack);
            }
        }
        self.put(RESULT, Stack::default());
        self.stacks[SHELF..].fill(Stack::default()); // the block keeps that
        self.drag = Drag::default();
        self.choice = None;
        self.cost = 0;
        self.is_stale = false;
        self.offers = [Offer::default(); _];
        self.typed = Extra::default();
        if self.window != Window::Own {
            // The client has forgotten these places along with the window.
            self.news &= !(1 << RESULT) & ((1 << GRID) - 1);
            self.window = Window::Own;
        }
    }

    /// Puts the ingredients of a recipe into the grid or furnace that is open, like a click in the
    /// recipe book does: once more than before, or as often as possible with `all`. Returns whether
    /// the player has everything.
    #[inline(never)]
    pub fn lay_out(&mut self, recipe: &Recipe, all: bool, creative: bool, thrown: Thrown) -> bool {
        const MOST: u8 = 64;
        let (wide, grid) = match self.window {
            Window::Own => (2, GRID..CURSOR),
            Window::CraftingTable => (3, GRID..CURSOR),
            Window::Furnace(kind) if recipe.is_for(kind) => (1, SHELF + INPUT..SHELF + INPUT + 1),
            _ => return true,
        };
        if recipe.oven.is_some() != (wide == 1) {
            return true;
        }
        // Where everything belongs.
        let count = recipe.ingredients.len();
        let [width, height] = recipe.size.unwrap_or([wide, count.div_ceil(wide)]);
        if width > wide || height > wide {
            return true;
        }
        let middle = |size: usize| usize::from(wide == 3 && size == 1 && recipe.size.is_some());
        let (left, top) = (middle(width), middle(height));
        let mut wanted = [(0, &0); 9];
        for (i, ingredient) in recipe.ingredients.iter().enumerate() {
            let (x, y) = (left + i % width, top + i / width);
            wanted[i] = (grid.start + 3 * y + x, ingredient);
        }
        let wanted = &wanted[..count];

        // The grid has to be emptied first.
        let filled = (grid.clone()).filter(|&place| !self.stacks[place].is_empty());
        let needed = |place: usize| {
            let stack = self.stacks[place];
            let is_like = |other: &&Stack| other.is_like(stack) && !other.is_empty();
            let has_space = |other: &Stack| other.count < other.most();
            let mut stored = self.stacks[MAIN..OTHER_HAND].iter().filter(is_like);
            let is_first = !self.stacks[grid.start..place].iter().any(|o| is_like(&o));
            if !is_first || stored.any(has_space) {
                return 0;
            }
            let same = self.stacks[grid.clone()].iter().filter(is_like);
            let count: usize = same.map(|stack| usize::from(stack.count)).sum();
            count.div_ceil(stack.most().into())
        };
        let stored = self.stacks[MAIN..OTHER_HAND].iter();
        let free = stored.filter(|stack| stack.is_empty()).count();
        if !creative && filled.clone().map(needed).sum::<usize>() > free {
            return true;
        }

        let fits = |place: usize| {
            let wish = wanted.iter().find(|(wanted, _)| *wanted == place);
            let ingredient = wish.map_or(&0, |wish| wish.1);
            matches(*ingredient, self.stacks[place].item)
        };
        let is_there = grid.clone().all(fits);
        let (mut times, mut too_many) = (0, MOST + 1);
        while too_many - times > 1 {
            let middle = (times + too_many) / 2;
            match self.pick_items(wanted, grid.clone(), middle) {
                Some(_) => times = middle,
                None => too_many = middle,
            }
        }
        let has_all = times > 0;
        if has_all {
            let counts = filled.map(|place| self.stacks[place]);
            if is_there {
                // Nothing more fits, or is there.
                if counts
                    .clone()
                    .any(|stack| times.min(stack.most()) <= stack.count)
                {
                    return true;
                }
            }
            let least = counts.map(|stack| stack.count).min().unwrap_or(0);
            if !all {
                times = if is_there { least + 1 } else { 1 };
            }
        }
        let items = self.pick_items(wanted, grid.clone(), times);
        for place in grid.clone() {
            let mut stack = self.take(place, u8::MAX);
            if !self.add(&mut stack) {
                thrown(stack);
            }
        }
        if has_all && let Some(items) = items {
            let chosen = items[..count].iter().filter(|&&item| item != 0);
            let times = chosen.fold(times, |times, &item| times.min(Item::of(item).most));
            for (&(place, _), &item) in wanted.iter().zip(&items) {
                let mut left = if item == 0 { 0 } else { times };
                for from in (HOTBAR..OTHER_HAND).chain(MAIN..HOTBAR) {
                    if left > 0 && self.stacks[from].is_like(Stack::one(item)) {
                        let taken = self.take(from, left);
                        left -= taken.count;
                        self.put(place, taken.of(taken.count + self.stacks[place].count));
                    }
                }
            }
        }
        if wide > 1 {
            self.update_result();
        }
        has_all
    }

    /// Chooses an item for each ingredient, so that there is enough to make something this often.
    fn pick_items(
        &self,
        wanted: &[(usize, &u16)],
        grid: core::ops::Range<usize>,
        times: u8,
    ) -> Option<[u16; 9]> {
        let mut chosen = [0; 9];
        // What only one item fits for comes first.
        for is_special in [true, false] {
            for (i, (_, ingredient)) in wanted.iter().enumerate() {
                let items = items_of(ingredient);
                if **ingredient == 0 || (items.len() == 1) != is_special {
                    continue;
                }
                let left = |item: u16| {
                    let places = (MAIN..OTHER_HAND).chain(grid.clone());
                    let like = Stack::one(item);
                    let stacks = places.map(|place| self.stacks[place]);
                    let all = stacks.filter(|stack| stack.is_like(like));
                    let all: u16 = all.map(|stack| u16::from(stack.count)).sum();
                    let used = chosen.iter().filter(|&&other| other == item).count();
                    all.checked_sub(used as u16 * u16::from(times))
                };
                // Rather more of the same than a mixture.
                let enough = items
                    .iter()
                    .filter(|&&item| left(item) >= Some(times.into()));
                chosen[i] = *enough.max_by_key(|&&item| (chosen.contains(&item), left(item)))?;
            }
        }
        Some(chosen)
    }

    /// Takes everything away.
    pub fn empty(&mut self, thrown: Thrown) {
        self.close(thrown);
        for place in HELMET..SLOTS {
            let stack = self.take(place, u8::MAX);
            if !stack.is_empty() {
                thrown(stack);
            }
        }
    }

    /// Does what a click on a slot of the window does. `None` is a click beside it.
    pub fn click(&mut self, slot: Option<usize>, click: Click, creative: bool, thrown: Thrown) {
        if let Click::Drag { step, kind } = click {
            return self.drag(slot, step, kind, creative);
        }
        if self.drag.active {
            self.drag = Drag::default();
            return;
        }
        let Some(place) = slot.map(|slot| self.window.place(slot)) else {
            if let Click::Take { all } = click {
                let stack = self.take(CURSOR, if all { u8::MAX } else { 1 });
                if !stack.is_empty() {
                    thrown(stack);
                }
            }
            return;
        };
        let (Some(slot), Some(place)) = (slot, place) else {
            return;
        };
        let is_sold = !matches!(click, Click::Copy | Click::Collect { .. });
        if is_sold && place == RESULT && self.window == Window::Anvil && self.cost > self.levels {
            return;
        }
        if is_sold && !creative && self.is_bound(place) {
            return;
        }
        let cursor = self.stacks[CURSOR];
        match click {
            Click::Take { all } => self.take_or_put(place, all, thrown),
            Click::Move => {
                let first = self.stacks[place].item;
                while self.move_over(slot, thrown) && self.stacks[place].item == first {}
            }
            Click::Swap { place: other } => self.swap(place, other, thrown),
            Click::Copy if creative && cursor.is_empty() => {
                let stack = self.stacks[place];
                self.put(
                    CURSOR,
                    stack.of(stack.most().min(stack.count.saturating_mul(u8::MAX))),
                );
            }
            Click::Throw { all } if cursor.is_empty() => {
                let first = self.stacks[place];
                loop {
                    let count = if all { first.count } else { 1 };
                    let stack = self.take_out(place, count, u8::MAX, thrown);
                    if stack.is_empty() {
                        break;
                    }
                    thrown(stack);
                    if !all || self.stacks[place].item != first.item {
                        break;
                    }
                }
            }
            Click::Collect { backwards } => self.collect(place, backwards, thrown),
            _ => {}
        }
    }

    /// The slot of the open furnace that a place stands for.
    fn furnace_slot(&self, place: usize) -> Option<usize> {
        match self.window {
            Window::Furnace(_) => place.checked_sub(SHELF),
            _ => None,
        }
    }

    /// Whether something may be put into a place.
    fn accepts(&self, place: usize, stack: Stack) -> bool {
        match place {
            RESULT => false,
            HELMET..MAIN => usize::from(Item::of(stack.item).slot) == place,
            GRID..CURSOR if self.window == Window::Smithing => {
                fits_smithing(place - GRID, stack.item)
            }
            GRID..CURSOR if self.window == Window::Grindstone => {
                Item::of(stack.item).durability > 0 || stack.is_enchanted()
            }
            place if self.window == Window::Enchanting && place == GRID + 1 => {
                stack.item == LAPIS_LAZULI
            }
            _ if self.window == Window::Horse && place >= SHELF => {
                horses::fits(place - SHELF, stack)
            }
            _ => match self.furnace_slot(place) {
                Some(slot) if self.window == STAND => fits_stand(slot, stack.item),
                Some(OUTPUT) => false,
                Some(FUEL) => Item::of(stack.item).fuel > 0 || stack.item == BUCKET,
                _ => true,
            },
        }
    }

    /// The most of these items that fit into a place.
    fn limit(&self, place: usize, stack: Stack) -> u8 {
        match place {
            HELMET..MAIN => 1,
            GRID if self.window == Window::Enchanting => 1,
            _ if self.window == Window::Horse && place >= SHELF => 1,
            _ => match self.furnace_slot(place) {
                Some(..BOTTLES) if self.window == STAND => 1,
                Some(FUEL) if stack.item == BUCKET => 1,
                _ => stack.most(),
            },
        }
    }

    /// Changes a place, and the result if it belongs to the grid.
    fn change(&mut self, place: usize, stack: Stack) {
        self.put(place, stack);
        if (GRID..CURSOR).contains(&place) {
            self.update_result();
        }
    }

    fn update_result(&mut self) {
        let grid = self.grid();
        let result = match self.window {
            Window::Stonecutter => {
                let input = grid[0].item;
                self.choice = self.choice.filter(|(item, _)| *item == input);
                let number = self.choice.map(|(_, number)| usize::from(number));
                let cut = number.and_then(|number| cuts(input).get(number));
                cut.map_or(Stack::default(), |cut| {
                    Stack::new(cut.1.into(), cut.2.into())
                })
            }
            Window::Smithing => upgrade(grid),
            // The game does this right after each click, because it needs the storage.
            Window::Grindstone | Window::Anvil | Window::Enchanting => {
                self.cost = 0;
                self.is_stale = true;
                Stack::default()
            }
            _ => craft(grid),
        };
        self.put(RESULT, result);
    }

    /// What is in the open table.
    pub(crate) fn grid(&self) -> &Grid {
        self.stacks[GRID..].first_chunk().expect("it is there")
    }

    /// Shows what an anvil or a grindstone makes. Until someone takes it, what is special about it
    /// is not stored.
    pub(crate) fn offer(&mut self, work: Option<&Work>) {
        let result = work.map_or(Stack::default(), |work| {
            let is_special = work.extra != Extra::default() && !work.result.is_empty();
            let extra = if is_special { PREVIEW } else { 0 };
            Stack {
                extra,
                ..work.result
            }
        });
        self.cost = work.map_or(0, |work| work.cost);
        self.used = work.map_or(0, |work| work.used);
        self.put(RESULT, result);
        self.news |= 1 << RESULT; // previews all look the same here
    }

    pub(crate) fn is_preview(&self) -> bool {
        self.stacks[RESULT].extra == PREVIEW
    }

    /// Replaces a preview with the real thing.
    pub(crate) fn settle(&mut self, result: Stack) {
        self.put(RESULT, result);
    }

    /// Changes what is in the open enchanting table.
    pub(crate) fn set_pair(&mut self, item: Stack, lapis: Stack) {
        self.change(GRID, item);
        self.change(GRID + 1, lapis);
    }

    /// Chooses what the stonecutter makes, by its number in the list for the item.
    pub fn choose(&mut self, number: usize) {
        let item = self.stacks[GRID].item;
        if self.window == Window::Stonecutter && number < cuts(item).len() {
            self.choice = Some((item, number as u8));
            self.update_result();
        }
    }

    /// Puts as much of a stack into a place as fits, but not more than `count`.
    fn insert(&mut self, place: usize, stack: &mut Stack, count: u8) {
        let there = self.stacks[place];
        if stack.is_empty() || !self.accepts(place, *stack) {
            return;
        }
        if !there.is_empty() && !there.is_like(*stack) {
            return;
        }
        let space = self.limit(place, *stack).saturating_sub(there.count);
        let moved = count.min(stack.count).min(space);
        self.change(place, stack.of(there.count + moved));
        *stack = stack.of(stack.count - moved);
    }

    /// Takes something out of a slot. The result of crafting only comes as a whole. Everything else
    /// that can't be put back at least has to fit into `most` as a whole.
    fn take_out(&mut self, place: usize, count: u8, most: u8, thrown: Thrown) -> Stack {
        let there = self.stacks[place];
        if place != RESULT {
            if !self.accepts(place, there) && most < there.count {
                return Stack::default();
            }
            let count = count.min(most).min(there.count);
            self.change(place, there.of(there.count - count));
            return there.of(count);
        }
        if there.is_empty() || most < there.count {
            return Stack::default();
        }
        self.put(RESULT, Stack::default());
        self.use_ingredients(thrown);
        there
    }

    /// Removes what one round of crafting needs.
    fn use_ingredients(&mut self, thrown: Thrown) {
        self.has_made = true;
        if matches!(self.window, Window::Anvil | Window::Grindstone) {
            self.paid = self.cost;
            self.put(GRID, Stack::default());
            self.take(GRID + 1, self.used);
            return self.update_result();
        }
        for place in GRID..CURSOR {
            let used = self.take(place, 1);
            let mut leftover = Stack::new(Item::of(used.item).leftover.into(), 1);
            if leftover.is_empty() {
                continue;
            }
            let there = self.stacks[place];
            if there.is_empty() {
                self.put(place, leftover);
            } else if there.is_like(leftover) {
                self.put(place, there.of(there.count + 1));
            } else if !self.add(&mut leftover) {
                thrown(leftover);
            }
        }
        self.update_result();
    }

    fn take_or_put(&mut self, place: usize, all: bool, thrown: Thrown) {
        let (there, mut cursor) = (self.stacks[place], self.stacks[CURSOR]);
        let count = if all { cursor.count } else { 1 };
        if there.is_empty() {
            self.insert(place, &mut cursor, count);
        } else if cursor.is_empty() {
            let half = there.count.div_ceil(2);
            let count = if all { there.count } else { half };
            cursor = self.take_out(place, count, u8::MAX, thrown);
        } else if self.accepts(place, cursor) {
            if there.is_like(cursor) {
                self.insert(place, &mut cursor, count);
            } else if cursor.count <= self.limit(place, cursor) {
                self.change(place, cursor);
                cursor = there;
            }
        } else if there.is_like(cursor) {
            let space = cursor.most() - cursor.count;
            let taken = self.take_out(place, there.count, space, thrown);
            cursor.count += taken.count;
        }
        self.put(CURSOR, cursor);
    }

    fn swap(&mut self, place: usize, other: usize, thrown: Thrown) {
        let (there, mut new) = (self.stacks[place], self.stacks[other]);
        if there.is_empty() && new.is_empty() {
            return;
        }
        if new.is_empty() {
            self.put(other, there);
            if place == RESULT {
                self.put(RESULT, Stack::default());
                self.use_ingredients(thrown);
            } else if place != other {
                self.change(place, Stack::default());
            }
            return;
        }
        if !self.accepts(place, new) {
            return;
        }
        let limit = self.limit(place, new);
        if new.count > limit {
            let part = new.of(limit);
            new = new.of(new.count - limit);
            self.put(other, new);
            self.change(place, part);
            let mut there = there;
            if !self.add(&mut there) {
                thrown(there);
            }
        } else {
            self.put(other, there);
            self.change(place, new);
        }
    }

    /// Moves a stack to another part of the window. Returns whether something was moved, and there
    /// may be more.
    fn move_over(&mut self, slot: usize, thrown: Thrown) -> bool {
        let Some(place) = self.window.place(slot) else {
            return false;
        };
        let first = self.stacks[place];
        if first.is_empty() {
            return false;
        }
        let mut stack = first;
        let (storage, hotbar) = self.window.storage();
        let grid = self.window.grid();
        let other_part = if slot < hotbar {
            hotbar..storage.end
        } else {
            storage.start..hotbar
        };
        let own = 0..self.window.own_slots();
        if let Window::Chest { .. } = self.window {
            let is_inside = own.contains(&slot);
            self.spread(&mut stack, if is_inside { storage } else { own }, is_inside);
        } else if let Window::Furnace(kind) = self.window {
            if own.contains(&slot) {
                self.spread(&mut stack, storage, slot == OUTPUT || self.window == STAND);
            } else if self.window == STAND {
                let slots = match stack.item {
                    BLAZE_POWDER if self.has_space(SHELF + POWDER, stack) => POWDER..POWDER + 1,
                    item if is_added(item) => ADDED..ADDED + 1,
                    item if is_bottle(item) => 0..BOTTLES,
                    BLAZE_POWDER => 0..0,
                    _ => other_part,
                };
                self.spread(&mut stack, slots, false);
            } else if kind.result(stack.item).is_some() {
                self.spread(&mut stack, INPUT..INPUT + 1, false);
            } else if Item::of(stack.item).fuel > 0 {
                self.spread(&mut stack, FUEL..FUEL + 1, false);
            } else {
                self.spread(&mut stack, other_part, false);
            }
        } else if self.window == Window::Horse {
            if own.contains(&slot) {
                self.spread(&mut stack, storage, true);
            } else {
                self.spread(&mut stack, own, false);
                if stack == first {
                    self.spread(&mut stack, other_part, false);
                }
            }
        } else if place == RESULT {
            self.spread(&mut stack, storage, true);
        } else if grid.contains(&slot) {
            self.spread(&mut stack, storage, self.window == Window::Enchanting);
        } else if self.window == Window::Enchanting {
            let own = usize::from(stack.item == LAPIS_LAZULI);
            self.spread(&mut stack, own..own + 1, false);
        } else if !matches!(self.window, Window::Own | Window::CraftingTable) {
            let fits = match self.window {
                Window::Stonecutter => !cuts(stack.item).is_empty(),
                Window::Smithing => self.can_smith(stack),
                Window::Grindstone => (GRID..GRID + 2).any(|i| self.stacks[i].is_empty()),
                _ => true,
            };
            self.spread(&mut stack, if fits { grid } else { other_part }, false);
        } else if self.window == Window::CraftingTable {
            self.spread(&mut stack, grid, false);
            if stack == first {
                self.spread(&mut stack, other_part, false);
            }
        } else {
            let worn = usize::from(Item::of(stack.item).slot);
            if ARMOUR.contains(&slot) {
                self.spread(&mut stack, storage, false);
            } else if worn != 0 && self.stacks[worn].is_empty() {
                self.spread(&mut stack, worn..worn + 1, false);
            } else if slot == OTHER_HAND {
                self.spread(&mut stack, storage, false);
            } else {
                self.spread(&mut stack, other_part, false);
            }
        }
        if stack.count == first.count {
            return false;
        }
        if place == RESULT {
            self.put(RESULT, Stack::default());
            self.use_ingredients(thrown);
            if !stack.is_empty() {
                thrown(stack);
            }
        } else {
            self.change(place, stack);
        }
        true
    }

    fn has_space(&self, place: usize, stack: Stack) -> bool {
        let there = self.stacks[place];
        there.is_empty() || there.is_like(stack) && there.count < self.limit(place, stack)
    }

    /// Whether there is a free place for something in the smithing table.
    fn can_smith(&self, stack: Stack) -> bool {
        (0..3).any(|i| self.stacks[GRID + i].is_empty() && fits_smithing(i, stack.item))
    }

    /// Puts a stack into a range of slots: first to others of the same kind, then into a free one.
    fn spread(&mut self, stack: &mut Stack, slots: core::ops::Range<usize>, backwards: bool) {
        let (start, count) = (slots.start, slots.len());
        let nth = |i: usize| start + if backwards { count - 1 - i } else { i };
        if stack.most() > 1 {
            for i in 0..count {
                let Some(place) = self.window.place(nth(i)) else {
                    continue;
                };
                let there = self.stacks[place];
                if !there.is_empty() && there.is_like(*stack) {
                    let space = self.limit(place, there).saturating_sub(there.count);
                    let moved = stack.count.min(space);
                    self.change(place, there.of(there.count + moved));
                    *stack = stack.of(stack.count - moved);
                }
                if stack.is_empty() {
                    return;
                }
            }
        }
        for i in 0..count {
            let Some(place) = self.window.place(nth(i)) else {
                continue;
            };
            if self.stacks[place].is_empty() && self.accepts(place, *stack) {
                let moved = stack.count.min(self.limit(place, *stack));
                self.change(place, stack.of(moved));
                *stack = stack.of(stack.count - moved);
                return;
            }
        }
    }

    fn collect(&mut self, place: usize, backwards: bool, thrown: Thrown) {
        let mut cursor = self.stacks[CURSOR];
        if cursor.is_empty() || !self.stacks[place].is_empty() {
            return;
        }
        let count = self.window.slots();
        for full_ones in [false, true] {
            for i in 0..count {
                let slot = if backwards { count - 1 - i } else { i };
                let Some(place) = self.window.place(slot) else {
                    continue;
                };
                let there = self.stacks[place];
                let is_full = there.count == there.most();
                if cursor.count >= cursor.most()
                    || there.is_empty()
                    || !there.is_like(cursor)
                    || place == RESULT
                    || is_full && !full_ones
                {
                    continue;
                }
                let space = cursor.most() - cursor.count;
                cursor.count += self.take_out(place, there.count, space, thrown).count;
            }
        }
        self.put(CURSOR, cursor);
    }

    fn drag(&mut self, slot: Option<usize>, step: i32, kind: i32, creative: bool) {
        const START: i32 = 0;
        const ADD: i32 = 1;
        const END: i32 = 2;
        const COPIES: i32 = 2;
        let cursor = self.stacks[CURSOR];
        let is_in_order = self.drag.active == (step != START);
        if !is_in_order || cursor.is_empty() {
            self.drag = Drag::default();
            return;
        }
        match step {
            START if kind < COPIES || creative && kind == COPIES => {
                self.drag = Drag {
                    active: true,
                    kind,
                    slots: 0,
                };
            }
            ADD => {
                let place = slot.and_then(|slot| self.window.place(slot).zip(Some(slot)));
                let Some((place, slot)) = place else {
                    return;
                };
                let count = self.drag.slots.count_ones();
                let has_enough = self.drag.kind == COPIES || u32::from(cursor.count) > count;
                if has_enough && self.can_drag_to(place, cursor) {
                    self.drag.slots |= 1 << slot;
                }
            }
            END => {
                let drag = core::mem::take(&mut self.drag);
                let count = drag.slots.count_ones();
                if count == 1 {
                    // The same as a click there.
                    let place = self.window.place(drag.slots.trailing_zeros() as usize);
                    if let (Some(place), 0 | 1) = (place, drag.kind) {
                        self.take_or_put(place, drag.kind == 0, &mut |_| {});
                    }
                    return;
                }
                let has_enough = drag.kind == COPIES || u32::from(cursor.count) >= count;
                if count == 0 || !has_enough {
                    return;
                }
                let share = match drag.kind {
                    0 => cursor.count / count as u8,
                    1 => 1,
                    _ => cursor.most(),
                };
                let mut left = i32::from(cursor.count);
                for slot in (0..self.window.slots()).filter(|slot| drag.slots >> slot & 1 != 0) {
                    let Some(place) = self.window.place(slot) else {
                        continue;
                    };
                    if !self.can_drag_to(place, cursor) {
                        continue;
                    }
                    let there = self.stacks[place].count;
                    let new = (there + share).min(self.limit(place, cursor));
                    left -= i32::from(new) - i32::from(there);
                    self.change(place, cursor.of(new));
                }
                self.put(CURSOR, cursor.of(left.max(0) as u8));
            }
            _ => self.drag = Drag::default(),
        }
    }

    fn can_drag_to(&self, place: usize, cursor: Stack) -> bool {
        let there = self.stacks[place];
        let fits = there.is_empty() || there.is_like(cursor) && there.count <= there.most();
        fits && self.accepts(place, cursor)
    }
}
