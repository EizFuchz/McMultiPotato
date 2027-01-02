//! Anvils, grindstones and enchanting tables: everything that changes what is special about items.
//!
//! What an anvil or a grindstone offers is worked out again whenever it is needed. It only gets its
//! entry in the table of [`crate::extras`] when someone takes it, because there is a new offer with
//! each letter of a name.

use crate::{
    blocks::{Block, Blocks, Pos, flags},
    containers::Kind,
    crafting::{Grid, fits_repair},
    edits::{Edits, Failed, Flash},
    enchantments::{self, Enchantment, MOST_SHELVES, Offer},
    extras::Extra,
    game::{Game, Mode},
    generated::feats::STORY_ENCHANT_ITEM,
    generated::ids::{
        block::BOOKSHELF,
        item::{BOOK, ENCHANTED_BOOK},
        registry::SOUND_ENCHANTMENT_TABLE_USE,
    },
    inventory::{Inventory, Stack, Window},
    items::Item,
    mining::Random,
};

/// Anvils want fewer levels than this, or don't do it. Only names can cost more, and then it is one
/// less.
const TOO_MUCH: u32 = 40;
/// The most that [`Extra::repair_cost`] can be.
const MOST_COST: u32 = (1 << 15) - 1;

/// What an anvil or a grindstone makes out of what is in it.
pub struct Work {
    /// Nothing if it is too expensive.
    pub result: Stack,
    pub extra: Extra,
    /// How many levels an anvil wants, or how many points are in what a grindstone takes away.
    pub cost: u16,
    /// How many of the second item it takes.
    pub used: u8,
}

/// Repairs, combines and renames something like an anvil.
#[inline(never)]
pub fn forge<F: Flash>(
    edits: &mut Edits<F>,
    [tool, other]: [Stack; 2],
    name: &str,
    creative: bool,
) -> Option<Work> {
    if tool.is_empty() {
        return None;
    }
    let (mut result, mut extra) = (tool, edits.extra(tool));
    let more = edits.extra(other);
    let most = Item::of(tool.item).durability;
    // The work so far, the work on the name, and how many of the other one are needed for it.
    let (mut price, mut naming, mut used) = (0, 0, 0);
    if !other.is_empty() {
        let is_book = other.item == ENCHANTED_BOOK;
        if most > 0 && fits_repair(tool.item, other.item) {
            if result.damage == 0 {
                return None;
            }
            while result.damage > 0 && used < other.count {
                result.damage -= result.damage.min(most / 4);
                price += 1;
                used += 1;
            }
        } else {
            if !is_book && (other.item != tool.item || most == 0) {
                return None;
            }
            if !is_book {
                const LEVELS: u32 = 2;
                let left = |stack: Stack| u32::from(most.saturating_sub(stack.damage));
                let sum = left(tool) + left(other) + u32::from(most) * 12 / 100;
                let damage = u32::from(most).saturating_sub(sum) as u16;
                if damage < result.damage {
                    result.damage = damage;
                    price += LEVELS;
                }
            }
            let fees = combine(&mut extra, &more, tool, is_book, creative)?;
            price += fees;
            used = other.count;
        }
    }
    let name = if name.trim().is_empty() { "" } else { name };
    if name != extra.name() {
        extra.set_name(name);
        naming = 1;
        price += naming;
    }
    if price == 0 {
        return None;
    }
    let mut cost = price + u32::from(extra.repair_cost) + u32::from(more.repair_cost);
    if naming == price {
        cost = cost.min(TOO_MUCH - 1);
        used = 0;
    }
    extra.repair_cost = extra.repair_cost.max(more.repair_cost);
    if naming != price {
        let next = 2 * u32::from(extra.repair_cost) + 1;
        extra.repair_cost = next.min(MOST_COST) as u16;
    }
    if cost >= TOO_MUCH && !creative {
        result = Stack::default();
    }
    Some(Work {
        result,
        extra,
        cost: cost.min(u16::MAX.into()) as u16,
        used,
    })
}

/// Adds the enchantments of another item. Returns what that costs, or nothing if none of them fits.
fn combine(
    extra: &mut Extra,
    more: &Extra,
    tool: Stack,
    is_book: bool,
    creative: bool,
) -> Option<u32> {
    let mut price = 0;
    let (mut has_any, mut has_wrong) = (false, false);
    for (kind, level) in more.enchantments.iter() {
        let old = extra.enchantments.level(kind);
        let level = if old == level {
            level.saturating_add(1)
        } else {
            level.max(old)
        };
        let mut fits =
            creative || tool.item == ENCHANTED_BOOK || enchantments::fits(kind, tool.item);
        for (other, _) in extra.enchantments.iter() {
            if other != kind && !enchantments::go_together(other, kind) {
                fits = false;
                price += 1;
            }
        }
        if !fits {
            has_wrong = true;
            continue;
        }
        has_any = true;
        let enchantment = Enchantment::of(kind);
        let level = level.min(enchantment.most);
        extra.enchantments.set(kind, level);
        let fee = match is_book {
            true => (enchantment.anvil / 2).max(1),
            false => enchantment.anvil,
        };
        price += u32::from(fee) * u32::from(level);
        if tool.count > 1 {
            price = TOO_MUCH;
        }
    }
    (has_any || !has_wrong).then_some(price)
}

/// Takes the enchantments away, and repairs something with another one of its kind.
#[inline(never)]
pub fn grind<F: Flash>(edits: &mut Edits<F>, [a, b]: [Stack; 2]) -> Option<Work> {
    if a.count > 1 || b.count > 1 {
        return None;
    }
    let (first, second) = if a.is_empty() { (b, a) } else { (a, b) };
    let (mut result, mut extra) = (first, edits.extra(first));
    let more = edits.extra(second);
    let points = |extra: &Extra| -> u16 {
        let kinds = extra
            .enchantments
            .iter()
            .filter(|one| !enchantments::is_curse(one.0));
        let power = |(kind, level)| Enchantment::of(kind).least_power(level);
        kinds.map(power).sum()
    };
    let cost = points(&extra).saturating_add(points(&more));
    if second.is_empty() {
        if first.is_empty() || extra.enchantments.is_empty() {
            return None;
        }
    } else {
        let most = Item::of(first.item).durability;
        if first.item != second.item {
            return None;
        }
        if most == 0 {
            if first.most() < 2 || !first.is_like(second) {
                return None;
            }
            result.count = 2;
        } else {
            let left = |stack: Stack| u32::from(most.saturating_sub(stack.damage));
            let sum = left(first) + left(second) + u32::from(most) * 5 / 100;
            result.damage = u32::from(most).saturating_sub(sum) as u16;
        }
        for (kind, level) in more.enchantments.iter() {
            let old = extra.enchantments.level(kind);
            if !enchantments::is_curse(kind) || old == 0 {
                extra.enchantments.set(kind, level.max(old));
            }
        }
    }
    extra.enchantments.retain(enchantments::is_curse);
    if result.item == ENCHANTED_BOOK && extra.enchantments.is_empty() {
        result.item = BOOK;
    }
    // As much as if each curse that stays had been added on its own.
    let add = |cost: u16, _| 2 * cost + 1;
    extra.repair_cost = extra.enchantments.iter().fold(0, add);
    Some(Work {
        result,
        extra,
        cost,
        used: second.count.max(u8::from(a.is_empty())),
    })
}

/// What the table that is open makes at the moment.
pub fn work<F: Flash>(inventory: &Inventory, edits: &mut Edits<F>) -> Option<Work> {
    let grid: &Grid = inventory.grid();
    let pair = [grid[0], grid[1]];
    match inventory.window {
        Window::Anvil => {
            let creative = inventory.levels == u16::MAX;
            forge(edits, pair, inventory.typed.name(), creative)
        }
        Window::Grindstone => grind(edits, pair),
        _ => None,
    }
}

impl<F: Flash> Game<'_, F> {
    /// Works out what the table that a player has open offers, if something in it has changed.
    #[inline(never)]
    pub(crate) fn update_table(&mut self, slot: usize) {
        let Some(player) = &mut self.players[slot] else {
            return;
        };
        let inventory = &mut player.inventory;
        if !core::mem::take(&mut inventory.is_stale) {
            return;
        }
        if inventory.window == Window::Enchanting {
            if player.seed == 0 {
                player.seed = seed(&mut self.random);
            }
            let (item, seed) = (inventory.grid()[0], player.seed);
            let at = player.opened.map(|opened| opened.at);
            let is_plain = !item.is_empty() && !item.is_enchanted();
            let shelves = at.filter(|_| is_plain).map(|at| self.shelves_around(at));
            let offers = shelves.map(|count| enchantments::offers(seed, item.item, count));
            if let Some(player) = &mut self.players[slot] {
                player.inventory.offers = offers.unwrap_or_default();
            }
            return;
        }
        let work = work(inventory, &mut self.world.edits);
        inventory.offer(work.as_ref());
    }

    /// Gives what a table makes a place in the storage, because someone wants to take it.
    #[inline(never)]
    pub(crate) fn settle_result(&mut self, slot: usize) -> Result<(), Failed> {
        let Some(player) = &mut self.players[slot] else {
            return Ok(());
        };
        let inventory = &mut player.inventory;
        if !inventory.is_preview() {
            return Ok(());
        }
        let Some(work) = work(inventory, &mut self.world.edits) else {
            return Ok(());
        };
        let result = self.world.edits.with_extra(work.result, &work.extra)?;
        if result.is_none() {
            player.hint = Some("There are too many different enchanted things in this world");
        }
        inventory.settle(result.unwrap_or_default());
        Ok(())
    }

    /// How many bookshelves make an enchanting table stronger.
    fn shelves_around(&mut self, at: Pos) -> u8 {
        let mut count = 0;
        for i in 0..5 * 5 * 2 {
            let (x, z, y) = (i % 5 - 2, i / 5 % 5 - 2, i / 25);
            if i32::abs(x).max(i32::abs(z)) < 2 {
                continue;
            }
            let place = |x: i32, z: i32| Pos {
                x: at.x + x,
                y: at.y + y,
                z: at.z + z,
            };
            if self.world.block(place(x, z)) == BOOKSHELF {
                // Nothing may be in between.
                let between = self.world.block(place(x / 2, z / 2));
                count += u8::from(Block::of(between).has(flags::REPLACEABLE));
            }
        }
        count.min(MOST_SHELVES)
    }

    /// Takes one of the three offers of an enchanting table.
    #[inline(never)]
    pub(crate) fn enchant(&mut self, slot: usize, number: usize) -> Result<(), Failed> {
        let Some(player) = &mut self.players[slot] else {
            return Ok(());
        };
        let creative = player.mode == Mode::Creative;
        let (level, price) = (player.experience.level, number as u8 + 1);
        let grid = player.inventory.grid();
        let (item, lapis) = (grid[0], grid[1]);
        let Some(&Offer { power, .. }) = player.inventory.offers.get(number) else {
            return Ok(());
        };
        let can_pay = lapis.count >= price && level >= u16::from(price.max(power));
        if power == 0 || item.is_empty() || !(creative || can_pay) {
            return Ok(());
        }
        let (found, _) = enchantments::take(player.seed, item.item, number, power);
        let mut extra = self.world.edits.extra(item);
        for (kind, level) in found.iter() {
            extra.enchantments.set(kind, level);
        }
        if extra.enchantments.is_empty() {
            return Ok(());
        }
        let result = Stack {
            item: enchantments::enchanted(item.item),
            ..item
        };
        let Some(result) = self.world.edits.with_extra(result, &extra)? else {
            player.hint = Some("There are too many different enchanted things in this world");
            return Ok(());
        };
        player.experience.level = level.saturating_sub(price.into());
        player.achieve(STORY_ENCHANT_ITEM);
        player.seed = seed(&mut self.random);
        let lapis = if creative {
            lapis
        } else {
            lapis.of(lapis.count - price)
        };
        player.inventory.set_pair(result, lapis);
        let at = player.opened.map(|opened| opened.at);
        self.update_table(slot);
        if let Some(at) = at {
            let pitch = 0.9 + self.random.up_to(0.1);
            self.sound(None, SOUND_ENCHANTMENT_TABLE_USE, at, 1.0, pitch);
        }
        Ok(())
    }

    /// Takes a name that a player has typed at an anvil.
    pub(crate) fn rename(&mut self, slot: usize, name: &str) {
        const LONGEST: usize = 50;
        let Some(player) = &mut self.players[slot] else {
            return;
        };
        let is_open = player
            .opened
            .is_some_and(|opened| opened.kind == Kind::Anvil);
        if is_open && name.chars().count() <= LONGEST {
            player.inventory.typed.set_name(name);
            player.inventory.is_stale = true;
            self.update_table(slot);
        }
    }
}

/// Decides what enchanting tables offer a player. It fits into what the storage has space for.
pub(crate) fn seed(random: &mut Random) -> i32 {
    random.below(1 << 30) as i32
}
