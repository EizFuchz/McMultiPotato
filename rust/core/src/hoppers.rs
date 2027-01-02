//! Hoppers: they collect items, and move them from one container to the next.
//!
//! The rules and numbers are those of the original game, except that a hopper which has nothing to
//! do looks for something only every 8 ticks. What is in a hopper is stored like the contents of a
//! chest. Only the places of hoppers are in RAM, and a list of them is stored too.

use crate::{
    blocks::{Block, Blocks, Direction, FALSE, Pos, Property, flags},
    containers::{CHEST_SLOTS, ENTRY, FUEL, INPUT, Kind, OUTPUT, POWDER, entry_for, position},
    edits::{Failed, Flash, MAX_NUMBERS, kept},
    game::Game,
    generated::ids::{
        block::{COMPOSTER, HOPPER},
        item::{BONE_MEAL, BUCKET, GLASS_BOTTLE, WATER_BUCKET},
    },
    growing::is_near,
    holders::BOOKS,
    inventory::Stack,
    items::Item,
    mark::Mark,
    potions::fits_stand,
    walking::Spot,
    world::World,
};

/// Hoppers that work. More would also need another way to store their list.
pub const MAX_HOPPERS: usize = 32;
/// The slots of a hopper.
pub const SLOTS: usize = 5;
/// How long a hopper waits after it has moved something, in ticks.
const PAUSE: u8 = 8;

const _: () = assert!(MAX_HOPPERS * ENTRY <= MAX_NUMBERS);

#[derive(Clone, Copy)]
struct Hopper {
    _mark: Mark,
    at: Pos,
    /// For how many more ticks it waits.
    pause: u8,
    /// Whether it has just done something, so that there may be more to do.
    is_busy: bool,
}

pub struct Hoppers([Option<Hopper>; MAX_HOPPERS]);

pub(crate) fn is_hopper(state: u16) -> bool {
    Block::of(state).is(Block::of(HOPPER))
}

impl Default for Hoppers {
    fn default() -> Self {
        Self::new()
    }
}

impl Hoppers {
    pub const fn new() -> Self {
        Self([None; _])
    }

    /// Finds all hoppers again after a restart.
    pub fn restore<F: Flash>(&mut self, world: &mut World<F>) -> Result<(), Failed> {
        let mut entries = [0; MAX_HOPPERS * ENTRY];
        world.edits.load_numbers(kept::HOPPERS, &mut entries)?;
        for (place, entry) in self.0.iter_mut().zip(entries.as_chunks::<ENTRY>().0) {
            *place = position(entry).map(Hopper::new);
        }
        Ok(())
    }

    fn place_of(&self, at: Pos) -> Option<usize> {
        let is_it = |hopper: &Option<Hopper>| hopper.as_ref().is_some_and(|h| h.at == at);
        self.0.iter().position(is_it)
    }

    pub fn count(&self) -> usize {
        self.0.iter().flatten().count()
    }
}

impl Hopper {
    fn new(at: Pos) -> Self {
        Self {
            _mark: Mark::Used,
            at,
            pause: 0,
            is_busy: false,
        }
    }
}

/// A container next to a hopper.
struct Vessel {
    kind: Kind,
    /// The block, or the two halves of a double chest in the order of their slots.
    halves: (Pos, Option<Pos>),
    stacks: [Stack; 2 * CHEST_SLOTS],
}

/// The slots of a block.
fn slots_of(kind: Kind) -> usize {
    match kind {
        Kind::Hopper => SLOTS,
        Kind::Jukebox | Kind::Pot => 1,
        Kind::Bookshelf => BOOKS,
        kind if kind.works() => kind.slots(),
        _ => CHEST_SLOTS,
    }
}

impl Vessel {
    fn slots(&self) -> usize {
        let halves = 1 + usize::from(self.halves.1.is_some());
        halves * slots_of(self.kind)
    }

    fn get(&self, slot: usize) -> Stack {
        self.stacks[slot]
    }

    /// Where an item goes that comes from above, or from the side.
    fn place_for(&self, one: Stack, from_above: bool) -> Option<usize> {
        let accepts = |slot: usize, old: Stack| match self.kind {
            Kind::BrewingStand => {
                let is_reached = if from_above {
                    slot == crate::containers::ADDED
                } else {
                    slot != crate::containers::ADDED
                };
                let has_space = slot >= crate::containers::BOTTLES || old.is_empty();
                is_reached && has_space && fits_stand(slot, one.item)
            }
            kind if kind.works() => match from_above {
                true => slot == INPUT,
                false => {
                    let burns = Item::of(one.item).fuel > 0;
                    slot == FUEL && (burns || one.item == BUCKET && old.item != BUCKET)
                }
            },
            kind => kind.has_window() || kind.takes(one, old),
        };
        (0..self.slots()).find(|&slot| {
            let old = self.get(slot);
            accepts(slot, old) && fits(old, one)
        })
    }

    /// The slots that a hopper below empties, in this order.
    fn given(&self) -> impl Iterator<Item = usize> {
        let is_furnace = self.kind.works() && self.kind != Kind::BrewingStand;
        let order = move |i| if is_furnace { OUTPUT - i } else { i };
        let count = match is_furnace {
            true => OUTPUT - FUEL + 1,
            // Not the powder.
            false if self.kind == Kind::BrewingStand => POWDER,
            false => self.slots(),
        };
        (0..count).map(order)
    }

    /// Whether a hopper below can take what is in a slot.
    fn gives(&self, slot: usize) -> bool {
        let item = self.get(slot).item;
        match self.kind {
            Kind::BrewingStand => slot != crate::containers::ADDED || item == GLASS_BOTTLE,
            kind if kind.works() => slot != FUEL || matches!(item, BUCKET | WATER_BUCKET),
            _ => true,
        }
    }
}

fn fits(old: Stack, one: Stack) -> bool {
    old.is_empty() || old.is_like(one) && old.count < old.most()
}

/// A stack with one more of the same.
fn with_one(old: Stack, one: Stack) -> Stack {
    one.of(old.count + 1)
}

/// What is in a hopper, and what has changed there.
struct Own {
    stacks: [Stack; SLOTS],
    old: [Stack; SLOTS],
}

impl Own {
    fn is_full(&self) -> bool {
        let mut stacks = self.stacks.iter();
        stacks.all(|stack| !stack.is_empty() && stack.count >= stack.most())
    }

    fn is_empty(&self) -> bool {
        self.stacks.iter().all(|stack| stack.is_empty())
    }

    /// Adds as much of a stack as there is space for. Returns what is left.
    fn add(&mut self, mut stack: Stack) -> Stack {
        for own in &mut self.stacks {
            let free = match own.is_empty() {
                true => stack.most(),
                false if own.is_like(stack) => own.most().saturating_sub(own.count),
                false => 0,
            };
            let count = free.min(stack.count);
            if count > 0 {
                *own = stack.of(if own.is_empty() { 0 } else { own.count } + count);
                stack = stack.of(stack.count - count);
            }
            if stack.is_empty() {
                break;
            }
        }
        stack
    }

    /// Adds one of something. Returns whether there was space for it.
    fn add_one(&mut self, one: Stack) -> bool {
        self.add(one.of(1)).is_empty()
    }
}

impl<F: Flash> Game<'_, F> {
    /// Notes that there is a hopper now. Returns whether it works, because only some can.
    pub(crate) fn note_hopper(&mut self, at: Pos) -> Result<bool, Failed> {
        if self.hoppers.place_of(at).is_some() {
            return Ok(true);
        }
        let Some(place) = self.hoppers.0.iter().position(Option::is_none) else {
            return Ok(false);
        };
        self.hoppers.0[place] = Some(Hopper::new(at));
        let entry = entry_for(at);
        (self.world.edits).store_numbers(kept::HOPPERS, place * ENTRY, &entry)?;
        Ok(true)
    }

    /// Lets all hoppers that are near enough to a player move something.
    #[inline(never)]
    pub(crate) fn move_items(&mut self) -> Result<(), Failed> {
        if self.hoppers.0.iter().all(Option::is_none) {
            return Ok(());
        }
        let chunks = self.chunks_of_players();
        let mut result = Ok(());
        for place in 0..MAX_HOPPERS {
            let Some(hopper) = &mut self.hoppers.0[place] else {
                continue;
            };
            hopper.pause = hopper.pause.saturating_sub(1);
            let Hopper {
                at, pause, is_busy, ..
            } = *hopper;
            if pause > 0 || !is_near(&chunks, (at.x >> 4, at.z >> 4)) {
                continue;
            }
            let ticks = self.ticks.wrapping_add(place as u32);
            let is_due = is_busy || ticks.is_multiple_of(PAUSE.into());
            if !is_due && !self.has_items_above(at) {
                continue;
            }
            let moved = self.move_one(place, at);
            if let Some(hopper) = &mut self.hoppers.0[place] {
                hopper.is_busy = moved == Ok(true);
                if hopper.is_busy {
                    hopper.pause = PAUSE;
                }
            }
            result = result.and(moved.map(|_| ()));
        }
        result
    }

    /// Lets one hopper give something away and take something. Returns whether it did.
    #[inline(never)]
    fn move_one(&mut self, place: usize, at: Pos) -> Result<bool, Failed> {
        let state = self.world.block(at);
        if !is_hopper(state) {
            self.hoppers.0[place] = None;
            (self.world.edits).clear_number(kept::HOPPERS, place * ENTRY)?;
            return Ok(false);
        }
        if Block::of(state).get(state, Property::Enabled) == Some(FALSE) {
            return Ok(false); // it has a signal
        }
        let mut stacks = [Stack::default(); SLOTS];
        let edits = &mut self.world.edits;
        (self.containers).peek(edits, at, Kind::Hopper, &mut stacks)?;
        let mut own = Own {
            stacks,
            old: stacks,
        };
        let facing = Block::of(state).facing(state).unwrap_or(Direction::Down);
        let mut moved = !own.is_empty() && self.give(place, at, facing, &mut own)?;
        if !own.is_full() {
            moved |= self.take(at, &mut own)?;
        }
        for slot in 0..SLOTS {
            if own.stacks[slot] != own.old[slot] {
                let edits = &mut self.world.edits;
                (self.containers).poke(edits, at, Kind::Hopper, slot, own.stacks[slot])?;
            }
        }
        Ok(moved)
    }

    /// The container at a place, if it is one that hoppers can use.
    #[inline(never)]
    fn vessel(&mut self, at: Pos) -> Result<Option<Vessel>, Failed> {
        let state = self.world.block(at);
        let Some(kind) = Kind::of(state).filter(|kind| kind.spills()) else {
            return Ok(None);
        };
        let mut vessel = Vessel {
            kind,
            halves: self.halves(at, state, kind),
            stacks: [Stack::default(); _],
        };
        let halves = [Some(vessel.halves.0), vessel.halves.1];
        let places = vessel.stacks.chunks_mut(CHEST_SLOTS);
        for (at, stacks) in halves.into_iter().flatten().zip(places) {
            let (edits, slots) = (&mut self.world.edits, slots_of(kind));
            (self.containers).peek(edits, at, kind, &mut stacks[..slots])?;
        }
        Ok(Some(vessel))
    }

    /// Changes a slot of a container. Returns whether that was possible.
    fn put_into(&mut self, vessel: &Vessel, slot: usize, stack: Stack) -> Result<bool, Failed> {
        let at = match vessel.halves {
            (_, Some(other)) if slot >= CHEST_SLOTS => other,
            (at, _) => at,
        };
        if !vessel.kind.has_window() {
            return self
                .fill_holder(at, vessel.kind, slot, stack)
                .map(|()| true);
        }
        let edits = &mut self.world.edits;
        (self.containers).poke(edits, at, vessel.kind, slot % CHEST_SLOTS, stack)
    }

    /// Lets a hopper put one item into what it points at.
    #[inline(never)]
    fn give(
        &mut self,
        place: usize,
        at: Pos,
        facing: Direction,
        own: &mut Own,
    ) -> Result<bool, Failed> {
        let from_above = facing == Direction::Down;
        let target = at.next(facing);
        let Some(vessel) = self.vessel(target)? else {
            let state = self.world.block(target);
            if !from_above || !Block::of(state).is(Block::of(COMPOSTER)) {
                return Ok(false);
            }
            for stack in &mut own.stacks {
                if !stack.is_empty() && self.fill_composter(target, stack.item)? {
                    *stack = stack.of(stack.count - 1);
                    return Ok(true);
                }
            }
            return Ok(false);
        };
        let was_empty = || (0..SLOTS).all(|slot| vessel.get(slot).is_empty());
        for stack in &mut own.stacks {
            let one = *stack;
            let Some(slot) = vessel
                .place_for(one, from_above)
                .filter(|_| !one.is_empty())
            else {
                continue;
            };
            let new = with_one(vessel.get(slot), one);
            if !self.put_into(&vessel, slot, new)? {
                continue;
            }
            *stack = one.of(one.count - 1);
            if vessel.kind == Kind::Hopper
                && was_empty()
                && let Some(next) = self.hoppers.place_of(target)
                && let Some(hopper) = &mut self.hoppers.0[next]
            {
                // All of them wait for equally long, no matter in which order they get their turn.
                hopper.pause = PAUSE - u8::from(next < place);
                hopper.is_busy = true;
            }
            return Ok(true);
        }
        Ok(false)
    }

    /// Lets a hopper take one item out of the container above it, or whole stacks that lie there.
    #[inline(never)]
    fn take(&mut self, at: Pos, own: &mut Own) -> Result<bool, Failed> {
        let above = at.next(Direction::Up);
        if let Some(vessel) = self.vessel(above)? {
            for slot in vessel.given() {
                let stack = vessel.get(slot);
                if stack.is_empty() || !vessel.gives(slot) {
                    continue;
                }
                let before = own.stacks;
                if own.add_one(stack) {
                    if self.put_into(&vessel, slot, stack.of(stack.count - 1))? {
                        return Ok(true);
                    }
                    own.stacks = before;
                }
            }
            return Ok(false);
        }
        let state = self.world.block(above);
        if Block::of(state).is(Block::of(COMPOSTER)) {
            let meal = Stack::one(BONE_MEAL);
            let before = own.stacks;
            if !own.add_one(meal) {
                return Ok(false);
            }
            if !self.empty_composter(above)? {
                own.stacks = before;
                return Ok(false);
            }
            return Ok(true);
        }
        if Block::of(state).has(flags::FULL) {
            return Ok(false);
        }
        let mut moved = false;
        self.pile.sift(
            |spot| is_above(at, spot),
            |stack| {
                if moved {
                    return stack;
                }
                let left = own.add(stack);
                moved = left.is_empty();
                left
            },
        );
        Ok(moved)
    }

    fn has_items_above(&self, at: Pos) -> bool {
        let mut items = self.pile.items().iter().flatten();
        items.any(|item| is_above(at, &item.spot))
    }
}

/// Whether an item is where a hopper can reach it: in its bowl or in the block above.
fn is_above(hopper: Pos, item: &Spot) -> bool {
    /// Half of its width, and its height.
    const HALF: f32 = 0.125;
    const BOWL: f32 = 11.0 / 16.0;
    // Most are further away, and whole numbers are faster.
    if hopper.x.abs_diff(item.cell.x) > 1 || hopper.z.abs_diff(item.cell.z) > 1 {
        return false;
    }
    let [x, y, z] = Spot::on(hopper).to(item);
    x.abs().max(z.abs()) < 0.5 + HALF && y > BOWL - 2.0 * HALF && y < 2.0
}
