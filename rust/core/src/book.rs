//! The recipe book: clients learn all recipes, and a click on one brings its ingredients to where
//! they belong.
//!
//! In the original game, players learn recipes when they find something that is needed for them. Here
//! they know everything from the beginning, because nobody remembers what each of them has found.

use crate::{
    bytes::{Put, Writer},
    containers::Kind,
    crafting::items_of,
    generated::{
        ids::{
            item::{BLAST_FURNACE, CRAFTING_TABLE, FURNACE, SMOKER},
            packet::play::clientbound::RECIPE_BOOK_ADD,
            registry::*,
        },
        recipes::{BOOK, COOKED, COOKING, GROUPED, GROUPS, SETS_FROM, SHAPED, SHAPELESS, TAGS},
    },
};

/// How many recipes there are.
const COUNT: usize = BOOK.len() + COOKING.len();
/// How long the packet about them is. A test counts.
const LENGTH: i32 = 73_191;
/// No recipe needs more bytes than this.
const LARGEST: usize = 500;

/// Something in the recipe book.
#[derive(Clone, Copy, Debug)]
pub struct Recipe {
    /// What clients call it.
    pub number: usize,
    /// How wide and high it is, if the places matter.
    pub size: Option<[usize; 2]>,
    /// As in [`SHAPED`].
    pub ingredients: &'static [u16],
    pub result: [u16; 2],
    /// Where it is cooked, as in [`COOKED`], and how many hundredths of a point that is worth.
    pub oven: Option<(u8, u8)>,
    /// The place in [`GROUPS`].
    group: u8,
}

impl Recipe {
    /// The recipe with a number: first those with a shape, then the others for crafting, and then
    /// those for furnaces.
    pub fn get(number: usize) -> Option<Self> {
        let with_shape = (0..9).map(|i| (SHAPED[i / 3][i % 3], Some([i / 3 + 1, i % 3 + 1])));
        let without = SHAPELESS.iter().map(|table| (*table, None));
        let counts = (0..9).map(|i| (i / 3 + 1) * (i % 3 + 1)).chain(0..10);
        let mut left = number;
        for ((table, size), count) in with_shape.chain(without).zip(counts) {
            let recipes = table.len() / (2 + count);
            if left < recipes {
                let row = &table[left * (2 + count)..][..2 + count];
                return Some(Self {
                    number,
                    size,
                    ingredients: &row[2..],
                    result: [row[0], row[1]],
                    oven: None,
                    group: BOOK[number],
                });
            }
            left -= recipes;
        }
        let (ingredient, way, group) = COOKING.get(left)?;
        let first = items_of(ingredient)[0];
        let cooked = COOKED.binary_search_by_key(&first, |row| row.0).ok()?;
        let (_, result, _, points) = COOKED[cooked];
        Some(Self {
            number,
            size: None,
            ingredients: core::slice::from_ref(ingredient),
            result: [result, 1],
            oven: Some((*way, points)),
            group: *group,
        })
    }

    /// Whether it is for this kind of furnace.
    pub fn is_for(&self, kind: Kind) -> bool {
        self.oven.is_some_and(|(way, _)| way == kind.way())
    }

    /// Describes what it looks like.
    pub fn show(&self, p: &mut Writer) {
        match (self.oven, self.size) {
            (Some(_), _) => p.varint(RECIPE_FURNACE),
            (_, Some(size)) => {
                p.varint(RECIPE_SHAPED);
                size.iter().for_each(|&size| p.varint(size as i32));
                p.varint(self.ingredients.len() as i32);
            }
            _ => {
                p.varint(RECIPE_SHAPELESS);
                p.varint(self.ingredients.len() as i32);
            }
        }
        for ingredient in self.ingredients {
            if *ingredient == 0 {
                p.varint(SHOWS_EMPTY);
                continue;
            }
            p.varint(SHOWS_ITEMS);
            write_items(ingredient, p);
        }
        if self.oven.is_some() {
            p.varint(SHOWS_ANY_FUEL);
        }
        let [item, count] = self.result;
        show_stack(item, count, p);
        p.varint(SHOWS_ITEM);
        let station = match self.oven {
            Some((1, _)) => FURNACE,
            Some((2, _)) => BLAST_FURNACE,
            Some(_) => SMOKER,
            None => CRAFTING_TABLE,
        };
        p.varint(station.into());
        if let Some((_, points)) = self.oven {
            const TICKS: i32 = 200;
            p.varint(TICKS);
            p.f32(f32::from(points) / 100.0);
        }
    }

    fn write(&self, p: &mut Writer) {
        p.varint(self.number as i32);
        self.show(p);
        let group = usize::from(self.group);
        p.varint(if group < GROUPED { group as i32 + 1 } else { 0 });
        p.varint(GROUPS[group].into());
        // What clients count to find out whether the player has enough.
        let needs = self
            .ingredients
            .iter()
            .filter(|&&ingredient| ingredient != 0);
        p.bool(true);
        p.varint(needs.clone().count() as i32);
        for ingredient in needs {
            write_items(ingredient, p);
        }
        p.u8(0); // neither new nor something to look at
    }
}

/// Writes all items that fit. Clients know the names of some sets.
fn write_items(ingredient: &u16, p: &mut Writer) {
    let set = ingredient.checked_sub(SETS_FROM);
    if let Some(tag) = set.and_then(|set| TAGS.get(usize::from(set))) {
        p.varint(0); // instead of how many items there are
        p.string(tag);
        return;
    }
    let items = items_of(ingredient);
    p.varint(items.len() as i32 + 1);
    items.iter().for_each(|&item| p.varint(item.into()));
}

fn show_stack(item: u16, count: u16, p: &mut Writer) {
    p.varint(SHOWS_STACK);
    p.varint(item.into());
    p.varint(count.into());
    p.put(&[0, 0]); // nothing special about it
}

/// Writes the next part of the packet with all recipes, starting with the one with this number.
/// Returns where the next part starts.
#[inline(never)]
pub(crate) fn send(mut number: usize, out: &mut Writer) -> Option<usize> {
    if number == 0 {
        // It is never in memory as a whole, and clients don't mind that it isn't compressed.
        out.varint(LENGTH);
        out.u8(0);
        out.varint(RECIPE_BOOK_ADD);
        out.varint(COUNT as i32);
    }
    while out.space() > LARGEST {
        let Some(recipe) = Recipe::get(number) else {
            out.bool(true); // instead of everything from before
            return None;
        };
        recipe.write(out);
        number += 1;
    }
    Some(number)
}

#[cfg(test)]
mod tests {
    use std::{vec, vec::Vec};

    use super::*;
    use crate::{
        bytes::Reader,
        generated::ids::item::{IRON_INGOT, IRON_PICKAXE, OAK_PLANKS, RAW_IRON, STICK},
    };

    #[test]
    fn the_packet_is_as_long_as_it_says() {
        let mut all = Vec::new();
        let mut next = Some(0);
        while let Some(number) = next {
            let mut buffer = vec![0; 4096];
            let mut out = Writer::new(&mut buffer);
            next = send(number, &mut out);
            assert!(!out.overflowed());
            all.extend_from_slice(out.written());
        }
        let mut p = Reader(&all);
        let length = p.varint().unwrap();
        assert_eq!(p.0.len() as i32, length, "`LENGTH` has to be the first one");
    }

    #[test]
    fn no_recipe_is_too_large() {
        let size = |recipe: Recipe| {
            let mut buffer = vec![0; 4096];
            let mut out = Writer::new(&mut buffer);
            recipe.write(&mut out);
            out.len()
        };
        let all = (0..).map_while(Recipe::get);
        let sizes: Vec<_> = all.map(size).collect();
        assert_eq!(sizes.len(), COUNT);
        let largest = *sizes.iter().max().unwrap();
        assert!(largest < LARGEST, "{largest}");
        assert!(largest > LARGEST / 2, "{largest}");
    }

    #[test]
    fn numbers_lead_to_recipes() {
        let find = |result: u16, oven: Option<u8>, ingredient: u16| {
            let mut all = (0..).map_while(Recipe::get);
            all.find(|recipe| {
                let way = recipe.oven.map(|(way, _)| way);
                recipe.result[0] == result
                    && way == oven
                    && items_of(&recipe.ingredients[0]).contains(&ingredient)
            })
        };
        let pickaxe = find(IRON_PICKAXE, None, IRON_INGOT).unwrap();
        assert_eq!(pickaxe.size, Some([3, 3]));
        let [metal, stick] = [IRON_INGOT, STICK];
        let expected = [metal, metal, metal, 0, stick, 0, 0, stick, 0];
        assert_eq!(pickaxe.ingredients, expected);
        let stick = find(STICK, None, OAK_PLANKS).unwrap();
        assert_eq!((stick.size, stick.result), (Some([1, 2]), [STICK, 4]));
        let set = usize::from(stick.ingredients[0] - SETS_FROM);
        assert_eq!(TAGS[set], "planks");
        for way in [1, 2] {
            let iron = find(IRON_INGOT, Some(way), RAW_IRON).unwrap();
            assert_eq!(iron.oven, Some((way, 70)));
        }
        assert!(find(IRON_INGOT, Some(4), RAW_IRON).is_none());
    }
}
