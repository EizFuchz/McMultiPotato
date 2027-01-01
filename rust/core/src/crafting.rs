//! What comes out of the crafting grid.

use crate::{
    generated::{
        ids::item::{
            ARROW, LINGERING_POTION, NETHERITE_INGOT, NETHERITE_UPGRADE_SMITHING_TEMPLATE,
            TIPPED_ARROW,
        },
        recipes::{CUTS, REPAIRS, SETS, SETS_FROM, SHAPED, SHAPELESS, UPGRADES},
    },
    inventory::Stack,
    items::Item,
};

/// The items in the grid, from left to right and from top to bottom.
pub type Grid = [Stack; 9];

/// What a grid makes, or nothing.
pub fn craft(grid: &Grid) -> Stack {
    let filled = |x: usize, y: usize| grid[y * 3 + x].count > 0;
    let column = |&x: &usize| (0..3).any(|y| filled(x, y));
    let row = |&y: &usize| (0..3).any(|x| filled(x, y));
    let (Some(left), Some(right)) = ((0..3).find(column), (0..3).rfind(column)) else {
        return Stack::default();
    };
    let (Some(top), Some(bottom)) = ((0..3).find(row), (0..3).rfind(row)) else {
        return Stack::default();
    };
    let (width, height) = (right - left + 1, bottom - top + 1);
    if let Some(arrows) = soak(grid) {
        return arrows;
    }

    let item = |x: usize, y: usize| grid[(top + y) * 3 + left + x].item;
    let places = || (0..height).flat_map(|y| (0..width).map(move |x| (x, y)));
    for recipe in SHAPED[width - 1][height - 1].chunks_exact(2 + width * height) {
        let fits = |mirrored: bool| {
            places().zip(&recipe[2..]).all(|((x, y), &ingredient)| {
                let x = if mirrored { width - 1 - x } else { x };
                matches(ingredient, item(x, y))
            })
        };
        if fits(false) || fits(true) {
            return result(recipe);
        }
    }

    let mut items = [0; 9];
    let mut count = 0;
    for stack in grid.iter().filter(|stack| stack.count > 0) {
        items[count] = stack.item;
        count += 1;
    }
    let mut recipes = SHAPELESS[count].chunks_exact(2 + count);
    // Dyeing something in the colour it has already is not possible.
    let is_new = |recipe: &&[u16]| grid.iter().all(|stack| stack.item != recipe[0]);
    let fits = |recipe: &&[u16]| is_made_of(&recipe[2..], &mut items[..count]);
    match recipes.by_ref().filter(is_new).find(fits) {
        Some(recipe) => result(recipe),
        None => repair(grid),
    }
}

/// Arrows around a lingering potion take it up.
fn soak(grid: &Grid) -> Option<Stack> {
    const MIDDLE: usize = 4;
    let potion = grid[MIDDLE];
    let mut others = grid.iter().enumerate().filter(|&(i, _)| i != MIDDLE);
    let fits = potion.item == LINGERING_POTION && others.all(|(_, stack)| stack.item == ARROW);
    fits.then_some(Stack {
        item: TIPPED_ARROW,
        count: 8,
        ..potion
    })
}

/// What a stonecutter can make out of an item: the result, and how many.
pub fn cuts(item: u16) -> &'static [(u16, u16, u8)] {
    let start = CUTS.partition_point(|cut| cut.0 < item);
    let end = CUTS.partition_point(|cut| cut.0 <= item);
    &CUTS[start..end]
}

/// Whether something fits into one of the three places of a smithing table.
pub fn fits_smithing(place: usize, item: u16) -> bool {
    match place {
        0 => item == NETHERITE_UPGRADE_SMITHING_TEMPLATE,
        1 => UPGRADES.iter().any(|upgrade| upgrade.0 == item),
        _ => item == NETHERITE_INGOT,
    }
}

/// What a smithing table makes, or nothing. It is worn out as much as what it was before.
pub fn upgrade(grid: &Grid) -> Stack {
    let is_filled = |&place: &usize| grid[place].count > 0;
    let better = UPGRADES.iter().find(|upgrade| upgrade.0 == grid[1].item);
    match better {
        Some(&(_, item)) if (0..3).all(|i| is_filled(&i) && fits_smithing(i, grid[i].item)) => {
            Stack {
                item,
                count: 1,
                ..grid[1]
            }
        }
        _ => Stack::default(),
    }
}

/// What an anvil offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mended {
    pub result: Stack,
    /// What it costs.
    pub levels: u16,
    /// How many of the second item it takes.
    pub used: u8,
}

/// Repairs the first item with what it is made of, or with another one of its kind.
pub fn mend(grid: &Grid) -> Option<Mended> {
    let (tool, other) = (grid[0], grid[1]);
    let most = Item::of(tool.item).durability;
    if tool.is_empty() || other.is_empty() || most == 0 {
        return None;
    }
    let (mut damage, mut used) = (tool.damage, 0);
    let is_material = |row: &&(&[u16], &[u16])| row.0.contains(&tool.item);
    let row = REPAIRS.iter().find(is_material);
    let levels = if row.is_some_and(|row| row.1.contains(&other.item)) {
        while damage > 0 && used < other.count {
            damage -= damage.min(most / 4);
            used += 1;
        }
        used.into()
    } else if other.item == tool.item {
        const LEVELS: u16 = 2;
        let left = |stack: Stack| u32::from(most.saturating_sub(stack.damage));
        let sum = left(tool) + left(other) + u32::from(most) * 12 / 100;
        damage = u32::from(most).saturating_sub(sum) as u16;
        used = 1;
        LEVELS
    } else {
        return None;
    };
    (damage < tool.damage).then_some(Mended {
        result: Stack { damage, ..tool },
        levels,
        used,
    })
}

fn result(recipe: &[u16]) -> Stack {
    Stack::new(recipe[0].into(), recipe[1].into())
}

/// Everything that fits for an ingredient, in ascending order.
pub fn items_of(ingredient: &u16) -> &[u16] {
    match ingredient.checked_sub(SETS_FROM) {
        Some(set) => SETS[usize::from(set)],
        None => core::slice::from_ref(ingredient),
    }
}

pub fn matches(ingredient: u16, item: u16) -> bool {
    items_of(&ingredient).binary_search(&item).is_ok()
}

/// Whether these ingredients can be these items in any order.
fn is_made_of(ingredients: &[u16], items: &mut [u16]) -> bool {
    let Some((&first, others)) = ingredients.split_first() else {
        return true;
    };
    for i in 0..items.len() {
        // The same item would lead to the same result.
        if !matches(first, items[i]) || items[..i].contains(&items[i]) {
            continue;
        }
        items.swap(0, i);
        if is_made_of(others, &mut items[1..]) {
            return true;
        }
        items.swap(0, i);
        if first < SETS_FROM {
            return false; // any other item would be the same one
        }
    }
    false
}

/// Two used tools of the same kind make one that is as good as both together, and a bit more.
pub fn repair(grid: &Grid) -> Stack {
    let mut tools = grid.iter().filter(|stack| stack.count > 0);
    let (Some(a), Some(b), None) = (tools.next(), tools.next(), tools.next()) else {
        return Stack::default();
    };
    let durability = Item::of(a.item).durability;
    if a.item != b.item || durability == 0 || (a.count, b.count) != (1, 1) {
        return Stack::default();
    }
    let left = |stack: &Stack| u32::from(durability.saturating_sub(stack.damage));
    let sum = left(a) + left(b) + u32::from(durability) / 20;
    Stack {
        damage: u32::from(durability).saturating_sub(sum) as u16,
        ..*a
    }
}
