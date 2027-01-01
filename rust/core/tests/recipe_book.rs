//! The recipe book: what clients learn, and clicks on recipes.

mod common;

use common::{
    client::{Packet, TestClient},
    site::{At, Site, find, put, updates},
};
use mc_core::{
    book::Recipe,
    bytes::{Put, Reader},
    crafting::items_of,
    generated::ids::{
        block, item,
        packet::play::{clientbound, serverbound},
        registry::*,
    },
};

/// Reads which items fit: a name, or a list.
fn read_items(p: &mut Reader) -> Option<()> {
    match p.varint()? {
        0 => assert!(!p.string()?.contains([':', '#'])),
        items => {
            for _ in 1..items {
                assert!(p.varint()? > 0);
            }
        }
    }
    Some(())
}

/// Reads an ingredient or a result.
fn read_display(p: &mut Reader) -> Option<()> {
    match p.varint()? {
        SHOWS_EMPTY | SHOWS_ANY_FUEL => {}
        SHOWS_ITEM => {
            p.varint()?;
        }
        SHOWS_STACK => {
            p.varint()?;
            assert!(p.varint()? > 0);
            assert_eq!(p.take(2)?, [0, 0]);
        }
        SHOWS_ITEMS => read_items(p)?,
        other => panic!("{other}"),
    }
    Some(())
}

/// Reads what a recipe looks like.
fn read_recipe(p: &mut Reader) -> Option<()> {
    let kind = p.varint()?;
    let ingredients = match kind {
        RECIPE_SHAPED => {
            let size = p.varint()? * p.varint()?;
            assert_eq!(p.varint()?, size);
            size
        }
        RECIPE_SHAPELESS => p.varint()?,
        RECIPE_FURNACE => 2, // with the fuel
        other => panic!("{other}"),
    };
    for _ in 0..ingredients + 2 {
        read_display(p)?;
    }
    if kind == RECIPE_FURNACE {
        assert_eq!(p.varint()?, 200);
        assert!(p.f32()? <= 2.0);
    }
    Some(())
}

#[test]
fn clients_learn_all_recipes() {
    let mut client = TestClient::new();
    let (_, first) = client.join();
    let mut p = find(&first, clientbound::RECIPE_BOOK_ADD).unwrap();
    let count = p.varint().unwrap();
    assert_eq!(count as usize, (0..).map_while(Recipe::get).count());
    let mut groups = 0;
    for number in 0..count {
        assert_eq!(p.varint(), Some(number));
        read_recipe(&mut p).unwrap();
        groups = groups.max(p.varint().unwrap());
        assert!((0..13).contains(&p.varint().unwrap()), "the category");
        assert_eq!(p.u8(), Some(1));
        let ingredients = p.varint().unwrap();
        assert!((1..10).contains(&ingredients));
        for _ in 0..ingredients {
            read_items(&mut p).unwrap();
        }
        assert_eq!(p.u8(), Some(0));
    }
    assert!(groups > 100);
    assert_eq!(p.0, [1]);
}

/// The number of the recipe that makes this out of that, among other things.
fn recipe(result: u16, ingredient: u16, in_furnace: bool) -> i32 {
    let mut all = (0..).map_while(Recipe::get);
    let found = all.find(|recipe| {
        let mut ingredients = recipe.ingredients.iter();
        recipe.result[0] == result
            && recipe.oven.map(|oven| oven.0) == in_furnace.then_some(1)
            && ingredients.any(|other| items_of(other).contains(&ingredient))
    });
    found.unwrap().number as i32
}

/// Clicks on a recipe, perhaps with the shift key held.
fn choose(client: &mut TestClient, window: i32, recipe: i32, all: bool) -> Vec<Packet> {
    client.write(serverbound::PLACE_RECIPE, |p| {
        p.varint(window);
        p.varint(recipe);
        p.bool(all);
    });
    client.read()
}

/// What a window shows in its first places.
fn shown(packets: &[Packet], window: i32, places: i16) -> Vec<(i16, u16, i32)> {
    let updates = updates(packets).into_iter();
    let first = updates.filter(|u| u.0 == window && u.2 < places);
    let mut first: Vec<_> = first.map(|u| (u.2, u.3, u.4)).collect();
    first.sort();
    first
}

fn open(site: &mut Site, state: u16) -> (i32, At) {
    let at = site.beside(1, 1, 1);
    put(&site.game, at, state);
    site.client.click(at, 1, [0.5, 1.0, 0.5]);
    let packets = site.client.read();
    let mut screen = find(&packets, clientbound::OPEN_SCREEN).unwrap();
    (screen.varint().unwrap(), at)
}

fn is_missing(packets: &[Packet], window: i32) -> bool {
    find(packets, clientbound::PLACE_GHOST_RECIPE).is_some_and(|mut p| {
        assert_eq!(p.varint(), Some(window));
        read_recipe(&mut p).unwrap();
        assert_eq!(p.0, []);
        true
    })
}

#[test]
fn a_click_fills_the_small_grid() {
    use item::{BIRCH_PLANKS, CRAFTING_TABLE, IRON_INGOT, IRON_PICKAXE, OAK_PLANKS, STICK};
    let mut site = Site::new();
    let sticks = recipe(STICK, OAK_PLANKS, false);
    let table = recipe(CRAFTING_TABLE, OAK_PLANKS, false);
    let packets = choose(&mut site.client, 0, sticks, false);
    assert!(is_missing(&packets, 0) && updates(&packets).is_empty());

    site.give(36, OAK_PLANKS, 5);
    site.give(20, BIRCH_PLANKS, 3);
    site.client.read();
    let packets = choose(&mut site.client, 0, sticks, false);
    assert!(!is_missing(&packets, 0));
    let expected = [(0, STICK, 4), (1, OAK_PLANKS, 1), (3, OAK_PLANKS, 1)];
    assert_eq!(shown(&packets, 0, 5), expected);
    // Each further click adds one more, as long as there are enough of the same kind.
    let packets = choose(&mut site.client, 0, sticks, false);
    assert_eq!(
        shown(&packets, 0, 5),
        [(1, OAK_PLANKS, 2), (3, OAK_PLANKS, 2)]
    );
    assert_eq!(site.slot(36).count, 1);
    // Another recipe takes its place, and nothing is lost.
    let packets = choose(&mut site.client, 0, table, false);
    let of_oak = |place| (place, OAK_PLANKS, 1);
    let found = shown(&packets, 0, 5);
    assert_eq!(found[0], (0, CRAFTING_TABLE, 1));
    assert!([1, 2, 3, 4].iter().all(|&i| found.contains(&of_oak(i))));
    assert_eq!((site.count(OAK_PLANKS), site.count(BIRCH_PLANKS)), (1, 3));
    // It doesn't fit into this grid.
    site.give(37, IRON_INGOT, 3);
    site.give(38, STICK, 2);
    site.client.read();
    let pickaxe = recipe(IRON_PICKAXE, IRON_INGOT, false);
    assert_eq!(choose(&mut site.client, 0, pickaxe, false), []);
    // Not the window that is open, and no recipe.
    assert_eq!(choose(&mut site.client, 1, sticks, false), []);
    assert_eq!(choose(&mut site.client, 0, 100_000, false), []);
    assert_eq!(choose(&mut site.client, 0, -1, false), []);
}

#[test]
fn a_click_fills_a_crafting_table() {
    use item::*;
    let mut site = Site::new();
    let (window, _) = open(&mut site, block::CRAFTING_TABLE);
    site.give(36, OAK_PLANKS, 64);
    site.give(37, IRON_INGOT, 7);
    site.give(38, STICK, 64);
    site.client.read();
    // What is narrow goes to the middle, and the places that matter stay empty.
    let pickaxe = recipe(IRON_PICKAXE, IRON_INGOT, false);
    let packets = choose(&mut site.client, window, pickaxe, true);
    let metal = |place| (place, IRON_INGOT, 2);
    let stick = |place| (place, STICK, 2);
    let expected = [
        (0, IRON_PICKAXE, 1),
        metal(1),
        metal(2),
        metal(3),
        stick(5),
        stick(8),
    ];
    assert_eq!(shown(&packets, window, 10), expected);
    let sword = recipe(IRON_SWORD, IRON_INGOT, false);
    let packets = choose(&mut site.client, window, sword, false);
    let found = shown(&packets, window, 10);
    assert!(found.contains(&(0, IRON_SWORD, 1)) && found.contains(&(2, IRON_INGOT, 1)));
    assert!(found.contains(&(5, IRON_INGOT, 1)) && found.contains(&(8, STICK, 1)));
    assert!(found.contains(&(1, 0, 0)) && found.contains(&(3, 0, 0)));
    assert_eq!((site.count(IRON_INGOT), site.count(STICK)), (5, 63));

    // As many as fit, and as there are for all places.
    let chest = recipe(CHEST, OAK_PLANKS, false);
    let packets = choose(&mut site.client, window, chest, true);
    let found = shown(&packets, window, 10);
    assert!((1..10).all(|i| i == 5 || found.contains(&(i, OAK_PLANKS, 8))));
    assert_eq!(site.count(OAK_PLANKS), 0);
    // Nothing more fits.
    assert_eq!(choose(&mut site.client, window, chest, true), []);
    assert_eq!(choose(&mut site.client, window, chest, false), []);
    // Something is missing, so the grid becomes empty and only shows what it should be.
    let packets = choose(&mut site.client, window, recipe(CAKE, WHEAT, false), false);
    assert!(is_missing(&packets, window));
    assert_eq!(site.count(OAK_PLANKS), 64);

    // Any order, with one place for each, and the most that the smallest stack allows.
    site.give(39, WHEAT, 64);
    site.give(40, EGG, 16);
    site.give(41, SUGAR, 64);
    site.give(42, PUMPKIN, 64);
    site.client.read();
    let pie = recipe(PUMPKIN_PIE, PUMPKIN, false);
    let packets = choose(&mut site.client, window, pie, true);
    let found = shown(&packets, window, 10);
    assert_eq!(found[0], (0, PUMPKIN_PIE, 1));
    assert_eq!(
        found.iter().map(|slot| slot.0).collect::<Vec<_>>(),
        [0, 1, 2, 3]
    );
    assert!(found[1..].iter().all(|slot| slot.2 == 16), "{found:?}");
    assert_eq!((site.count(EGG), site.count(SUGAR)), (0, 48));
}

#[test]
fn a_full_inventory_keeps_the_grid() {
    use item::{OAK_PLANKS, STICK, STONE};
    let mut site = Site::new();
    let sticks = recipe(STICK, OAK_PLANKS, false);
    site.give(36, OAK_PLANKS, 2);
    choose(&mut site.client, 0, sticks, false);
    for slot in 9..45 {
        site.give(slot, STONE, 64);
    }
    site.client.read();
    let table = recipe(item::CRAFTING_TABLE, OAK_PLANKS, false);
    assert_eq!(choose(&mut site.client, 0, table, false), []);
    site.give(9, 0, 0);
    site.client.read();
    assert!(is_missing(&choose(&mut site.client, 0, table, false), 0));
    assert_eq!(site.count(OAK_PLANKS), 2);
}

#[test]
fn a_click_fills_a_furnace() {
    use item::{GOLD_INGOT, IRON_INGOT, RAW_GOLD, RAW_IRON};
    let mut site = Site::new();
    let (window, _) = open(&mut site, block::FURNACE);
    site.give(36, RAW_IRON, 10);
    site.client.read();
    let iron = recipe(IRON_INGOT, RAW_IRON, true);
    let packets = choose(&mut site.client, window, iron, false);
    assert_eq!(shown(&packets, window, 3), [(0, RAW_IRON, 1)]);
    let packets = choose(&mut site.client, window, iron, true);
    assert_eq!(shown(&packets, window, 3), [(0, RAW_IRON, 10)]);
    let gold = recipe(GOLD_INGOT, RAW_GOLD, true);
    let packets = choose(&mut site.client, window, gold, true);
    assert!(is_missing(&packets, window));
    assert_eq!(site.count(RAW_IRON), 10);
    // Crafting needs a grid.
    let nuggets = recipe(item::IRON_NUGGET, IRON_INGOT, false);
    site.give(37, IRON_INGOT, 1);
    site.client.read();
    assert_eq!(choose(&mut site.client, window, nuggets, false), []);
}

#[test]
fn clicks_never_make_or_lose_items() {
    use mc_core::{containers::Kind, inventory::*, mining::Random};
    let random = &mut Random::new(5);
    let recipes: Vec<_> = (0..).map_while(Recipe::get).collect();
    let (mut filled, mut missing) = (0, 0);
    for round in 0..3000 {
        let mut inventory = Inventory::default();
        inventory.window = match round % 4 {
            0 => Window::Own,
            1 => Window::Furnace(Kind::Furnace),
            _ => Window::CraftingTable,
        };
        // Mostly what one of these recipes needs, in any amounts.
        let some: [usize; 3] = std::array::from_fn(|_| random.below(recipes.len() as u32) as usize);
        for place in 9..46 {
            let recipe = &recipes[some[random.below(3) as usize]];
            let needs = recipe.ingredients;
            let items = items_of(&needs[random.below(needs.len() as u32) as usize]);
            let item = items[random.below(items.len() as u32) as usize];
            if item != 0 && random.below(8) > 0 {
                let most = Stack::one(item).most();
                inventory.put(
                    place,
                    Stack::new(item.into(), 1 + random.below(most.into()) as i32),
                );
            }
        }
        let mut lost = Vec::new();
        let count = |inventory: &Inventory, lost: &[Stack]| {
            let mut counts = std::collections::BTreeMap::new();
            let places = (9..CURSOR + 4).map(|place| inventory.get(place));
            for stack in places
                .chain(lost.iter().copied())
                .filter(|stack| !stack.is_empty())
            {
                *counts.entry(stack.item).or_insert(0) += i32::from(stack.count);
            }
            counts
        };
        let before = count(&inventory, &[]);
        for _ in 0..12 {
            let recipe = &recipes[some[random.below(3) as usize]];
            let (all, creative) = (random.below(3) == 0, random.below(4) == 0);
            let has_all = inventory.lay_out(recipe, all, creative, &mut |stack| lost.push(stack));
            assert_eq!(count(&inventory, &lost), before, "{recipe:?}");
            let stacks = (9..CURSOR + 4).map(|place| inventory.get(place));
            assert!(
                stacks
                    .into_iter()
                    .all(|stack| stack.count <= stack.most().max(1))
            );
            filled += i32::from(!inventory.get(0).is_empty());
            missing += i32::from(!has_all);
        }
    }
    assert!(filled > 5000 && missing > 500, "{filled} {missing}");
}
