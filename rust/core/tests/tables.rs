//! Stonecutters, smithing tables, anvils and grindstones.

mod common;

use std::collections::BTreeMap;

use common::{
    client::{Packet, Ram, TestClient, start},
    site::{Site, click, find, look, put, updates},
};
use mc_core::{
    bytes::{Put, Reader},
    crafting::{Mended, cuts, mend, repair},
    generated::ids::{
        block,
        item::{self, *},
        packet::play::{clientbound, serverbound},
        registry::*,
    },
    inventory::Stack,
};

const UP: i32 = 1;

/// Opens one of these next to the player and returns the kind of the window.
fn open(site: &mut Site, state: u16) -> i32 {
    let at = site.beside(1, 1, 1);
    put(&site.game, at, state);
    site.client.click(at, UP, [0.5, 1.0, 0.5]);
    let packets = site.client.read();
    let mut screen = find(&packets, clientbound::OPEN_SCREEN).unwrap();
    assert_eq!(screen.varint(), Some(1));
    screen.varint().unwrap()
}

fn choose(site: &mut Site, window: i32, number: i32) -> Vec<Packet> {
    site.client.write(serverbound::CONTAINER_BUTTON_CLICK, |p| {
        p.varint(window);
        p.varint(number);
    });
    site.client.read()
}

/// What the client hears about one slot of the window.
fn told(packets: &[Packet], slot: i16) -> Option<(u16, i32)> {
    let updates = updates(packets);
    let mut updates = updates.iter().rev();
    let update = updates.find(|u| (u.0, u.2) == (1, slot))?;
    Some((update.3, update.4))
}

#[test]
fn stonecutters_cut() {
    const INPUT: i16 = 0;
    const RESULT: i16 = 1;
    let mut site = Site::new();
    site.give(36, STONE, 10);
    assert_eq!(open(&mut site, block::STONECUTTER), MENU_STONECUTTER);
    // With the shift key held, it goes where it can be cut. This window has 2 + 36 slots.
    click(&mut site.client, [1, 0], (2 + 27, 0, 1), &[], (0, 0));
    assert_eq!(told(&site.client.read(), INPUT), Some((STONE, 10)));
    let ways = cuts(STONE);
    let slab = ways.iter().position(|way| way.1 == STONE_SLAB).unwrap();
    let packets = choose(&mut site, 1, slab as i32);
    assert_eq!(told(&packets, RESULT), Some((STONE_SLAB, 2)));
    let bricks = ways.iter().position(|way| way.1 == STONE_BRICKS).unwrap();
    let packets = choose(&mut site, 1, bricks as i32);
    assert_eq!(told(&packets, RESULT), Some((STONE_BRICKS, 1)));
    // There is no such result, or no such window.
    assert_eq!(updates(&choose(&mut site, 1, ways.len() as i32)), []);
    assert_eq!(updates(&choose(&mut site, 1, -1)), []);
    assert_eq!(updates(&choose(&mut site, 2, slab as i32)), []);

    // One at a time, and then all of them.
    click(&mut site.client, [1, 0], (RESULT, 0, 0), &[], (0, 0));
    let packets = site.client.read();
    assert_eq!(told(&packets, INPUT), Some((STONE, 9)));
    let is_heard = |(id, contents): &Packet| {
        let sound = Reader(contents).varint().map(|sound| sound - 1);
        *id == clientbound::SOUND && sound == Some(SOUND_STONECUTTER_TAKE_RESULT)
    };
    assert!(packets.iter().any(is_heard));
    click(&mut site.client, [1, 0], (RESULT, 0, 1), &[], (0, 0));
    let packets = site.client.read();
    assert_eq!(told(&packets, INPUT), Some((0, 0)));
    assert_eq!(told(&packets, RESULT), Some((0, 0)));
    site.client
        .write(serverbound::CONTAINER_CLOSE, |p| p.varint(1));
    assert_eq!((site.count(STONE_BRICKS), site.count(STONE)), (10, 0));
}

#[test]
fn stonecutters_forget_the_choice() {
    let mut site = Site::new();
    site.give(36, STONE, 4);
    site.give(37, DIRT, 5);
    site.give(38, COBBLESTONE, 6);
    open(&mut site, block::STONECUTTER);
    // Nothing can be made of dirt, so it only moves to the other part of the inventory.
    click(&mut site.client, [1, 0], (2 + 28, 0, 1), &[], (0, 0));
    assert_eq!((site.slot(37).count, site.slot(9).item), (0, DIRT));
    click(&mut site.client, [1, 0], (2 + 27, 0, 1), &[], (0, 0));
    choose(&mut site, 1, 0);
    // Another item needs another choice.
    click(&mut site.client, [1, 0], (0, 2, 2), &[], (0, 0));
    let packets = site.client.read();
    assert_eq!(told(&packets, 0), Some((COBBLESTONE, 6)));
    assert_eq!(told(&packets, 1), Some((0, 0)));
    // What is inside comes back when the player walks away, and nothing of the result.
    choose(&mut site, 1, 0);
    let far = site.beside(30, 0, 0);
    site.client
        .stand([far.0.into(), 201.0, far.2.into()], 0.0, 0.0);
    let packets = site.client.wait(2);
    assert!(find(&packets, clientbound::CONTAINER_CLOSE).is_some());
    let all: Vec<_> = (9..45).map(|slot| site.slot(slot)).collect();
    let all = all.iter().filter(|stack| !stack.is_empty());
    let all: BTreeMap<_, _> = all.map(|stack| (stack.item, stack.count)).collect();
    assert_eq!(all, [(STONE, 4), (DIRT, 5), (COBBLESTONE, 6)].into());
}

#[test]
fn smithing_tables_make_netherite() {
    const RESULT: i16 = 3;
    let mut site = Site::new();
    site.give(36, NETHERITE_UPGRADE_SMITHING_TEMPLATE, 2);
    let worn = Stack {
        damage: 300,
        ..Stack::new(DIAMOND_PICKAXE.into(), 1)
    };
    site.game.borrow_mut().players[0]
        .as_mut()
        .unwrap()
        .inventory
        .put(37, worn);
    site.give(38, NETHERITE_INGOT, 3);
    site.give(39, IRON_PICKAXE, 1);
    assert_eq!(open(&mut site, block::SMITHING_TABLE), MENU_SMITHING);
    // Iron doesn't belong there, whichever way it comes.
    click(&mut site.client, [1, 0], (4 + 30, 0, 1), &[], (0, 0));
    assert_eq!((site.slot(39).count, site.slot(9).item), (0, IRON_PICKAXE));
    click(&mut site.client, [1, 0], (4, 0, 0), &[], (0, 0));
    for slot in 0..=RESULT {
        click(&mut site.client, [1, 0], (slot, 0, 0), &[], (0, 0));
        assert!(site.slot(50).is_empty(), "nothing in the grid");
    }
    click(&mut site.client, [1, 0], (4, 0, 0), &[], (0, 0));
    assert_eq!(site.slot(9).item, IRON_PICKAXE);

    // The others find their places.
    for slot in [27, 28, 29] {
        click(&mut site.client, [1, 0], (4 + slot, 0, 1), &[], (0, 0));
    }
    let packets = site.client.read();
    assert_eq!(told(&packets, RESULT), Some((NETHERITE_PICKAXE, 1)));
    click(&mut site.client, [1, 0], (RESULT, 0, 1), &[], (0, 0));
    let packets = site.client.read();
    let mut event = find(&packets, clientbound::LEVEL_EVENT).unwrap();
    assert_eq!(event.i32(), Some(1044));
    let slot = (9..45).find(|&slot| site.slot(slot).item == NETHERITE_PICKAXE);
    assert_eq!(
        site.slot(slot.unwrap()).damage,
        300,
        "as worn out as before"
    );
    // One of each is used up, and the rest comes back when the window closes.
    assert_eq!(told(&packets, 0).unwrap().1, 1);
    site.client
        .write(serverbound::CONTAINER_CLOSE, |p| p.varint(1));
    let left = [NETHERITE_UPGRADE_SMITHING_TEMPLATE, NETHERITE_INGOT];
    assert_eq!(left.map(|item| site.count(item)), [1, 2]);
    assert_eq!(site.count(DIAMOND_PICKAXE), 0);
}

fn used(item: u16, damage: u16) -> Stack {
    let one = Stack::one(item);
    Stack { damage, ..one }
}

fn grid(first: Stack, second: Stack) -> [Stack; 9] {
    let mut grid = [Stack::default(); 9];
    (grid[0], grid[1]) = (first, second);
    grid
}

fn events(packets: &[Packet]) -> Vec<i32> {
    let events = packets.iter().filter(|p| p.0 == clientbound::LEVEL_EVENT);
    events.map(|p| Reader(&p.1).i32().unwrap()).collect()
}

/// An iron pickaxe breaks after 250 uses.
#[test]
fn anvils_know_what_mends() {
    let ingots = |count| Stack::new(IRON_INGOT.into(), count);
    let worn = |damage| used(IRON_PICKAXE, damage);
    let mended = |damage, levels, used| {
        Some(Mended {
            result: worn(damage),
            levels,
            used,
        })
    };
    let cases = [
        // Each ingot is good for a quarter.
        (worn(200), ingots(1), mended(138, 1, 1)),
        (worn(200), ingots(2), mended(76, 2, 2)),
        (worn(200), ingots(64), mended(0, 4, 4)),
        (worn(10), ingots(64), mended(0, 1, 1)),
        (worn(0), ingots(64), None),
        (ingots(1), worn(200), None),
        // Two together, and 12% more.
        (worn(200), worn(100), mended(20, 2, 1)),
        (worn(100), worn(200), mended(20, 2, 1)),
        (worn(100), worn(0), mended(0, 2, 1)),
        (worn(0), worn(100), None),
        (worn(100), used(IRON_AXE, 100), None),
        (worn(100), Stack::one(DIAMOND), None),
        (worn(100), Stack::default(), None),
        (Stack::default(), ingots(1), None),
        (Stack::one(STICK), Stack::one(STICK), None),
    ];
    for (first, second, expected) in cases {
        assert_eq!(mend(&grid(first, second)), expected, "{first:?} {second:?}");
    }
    let shield = mend(&grid(used(SHIELD, 300), Stack::one(BIRCH_PLANKS)));
    assert_eq!(shield.unwrap().result.damage, 300 - 84);
    // A grindstone only adds 5%.
    assert_eq!(repair(&grid(worn(200), worn(100))), worn(38));
}

#[test]
fn anvils_cost_levels() {
    const RESULT: i16 = 2;
    let mut site = Site::new();
    let level = |site: &Site| {
        site.game.borrow().players[0]
            .as_ref()
            .unwrap()
            .experience
            .level
    };
    let set = |site: &Site, slot: usize, stack: Stack, level: u16| {
        let mut game = site.game.borrow_mut();
        let player = game.players[0].as_mut().unwrap();
        player.inventory.put(slot, stack);
        player.experience.level = level;
    };
    set(&site, 36, used(IRON_PICKAXE, 200), 3);
    site.give(37, IRON_INGOT, 6);
    assert_eq!(open(&mut site, block::ANVIL), MENU_ANVIL);
    for slot in [27, 28] {
        click(&mut site.client, [1, 0], (3 + slot, 0, 1), &[], (0, 0));
    }
    let packets = site.client.wait(1);
    assert_eq!(told(&packets, RESULT), Some((IRON_PICKAXE, 1)));
    let data = packets
        .iter()
        .filter(|p| p.0 == clientbound::CONTAINER_SET_DATA);
    let data: Vec<_> = data.map(|p| p.1.clone()).collect();
    assert_eq!(data, [[1, 0, 0, 0, 4]], "four levels");
    // Three levels are not enough, whichever way someone tries.
    for (button, mode) in [(0, 0), (0, 1), (3, 2), (0, 4)] {
        click(
            &mut site.client,
            [1, 0],
            (RESULT, button, mode),
            &[],
            (0, 0),
        );
    }
    site.client.read();
    assert_eq!((level(&site), site.count(IRON_PICKAXE)), (3, 0));
    site.game.borrow_mut().players[0]
        .as_mut()
        .unwrap()
        .experience
        .level = 10;
    click(&mut site.client, [1, 0], (RESULT, 0, 1), &[], (0, 0));
    let packets = site.client.wait(1);
    assert_eq!(level(&site), 6);
    assert_eq!(told(&packets, 0), Some((0, 0)));
    assert_eq!(told(&packets, 1), Some((IRON_INGOT, 2)));
    assert!(events(&packets).contains(&1030));
    let slot = (9..45).find(|&slot| site.slot(slot).item == IRON_PICKAXE);
    assert_eq!(site.slot(slot.unwrap()).damage, 0);
    site.client
        .write(serverbound::CONTAINER_CLOSE, |p| p.varint(1));
    assert_eq!(site.count(IRON_INGOT), 2);

    // It wears out after about 25 times.
    const ANVILS: u32 = 12;
    let anvil = site.beside(1, 1, 1);
    let mut times = 0;
    for _ in 0..ANVILS {
        put(&site.game, anvil, block::ANVIL);
        let mut seen = vec![block::ANVIL];
        while *seen.last().unwrap() != block::AIR {
            times += 1;
            assert!(times < 1000);
            set(&site, 36, used(IRON_PICKAXE, 200), 10);
            set(&site, 37, Stack::one(IRON_INGOT), 10);
            site.client.click(anvil, UP, [0.5, 1.0, 0.5]);
            let packets = site.client.read();
            let mut screen = find(&packets, clientbound::OPEN_SCREEN).unwrap();
            let window = screen.varint().unwrap();
            for slot in [3 + 27, 3 + 28, RESULT] {
                click(&mut site.client, [window, 0], (slot, 0, 1), &[], (0, 0));
            }
            let packets = site.client.wait(2);
            let state = look(&site.game, anvil);
            let expected = if state == block::AIR { 1029 } else { 1030 };
            assert!(events(&packets).contains(&expected));
            if seen.last() != Some(&state) {
                seen.push(state);
            }
            site.client
                .write(serverbound::CONTAINER_CLOSE, |p| p.varint(window));
            for slot in 9..45 {
                site.give(slot, 0, 0);
            }
        }
        let expected = [
            block::ANVIL,
            block::CHIPPED_ANVIL,
            block::DAMAGED_ANVIL,
            block::AIR,
        ];
        assert_eq!(seen, expected);
    }
    // By chance, it can be about 4 more or less.
    assert!((13..37).contains(&(times / ANVILS)), "{times}");
}

#[test]
fn grindstones_put_two_together() {
    const RESULT: i16 = 2;
    let mut site = Site::new();
    for (slot, damage) in [(36, 200), (37, 100)] {
        let mut game = site.game.borrow_mut();
        let player = game.players[0].as_mut().unwrap();
        player.inventory.put(slot, used(IRON_PICKAXE, damage));
    }
    site.give(38, STICK, 5);
    assert_eq!(open(&mut site, block::GRINDSTONE), MENU_GRINDSTONE);
    for slot in [29, 27, 28] {
        click(&mut site.client, [1, 0], (3 + slot, 0, 1), &[], (0, 0));
    }
    let packets = site.client.read();
    assert_eq!(site.count(STICK), 5, "sticks don't fit");
    assert_eq!(told(&packets, RESULT), Some((IRON_PICKAXE, 1)));
    click(&mut site.client, [1, 0], (RESULT, 0, 1), &[], (0, 0));
    let packets = site.client.read();
    assert!(events(&packets).contains(&1042));
    assert_eq!(site.count(IRON_PICKAXE), 1);
    let slot = (9..45).find(|&slot| site.slot(slot).item == IRON_PICKAXE);
    assert_eq!(site.slot(slot.unwrap()).damage, 38);
    assert_eq!(told(&packets, 0), Some((0, 0)));
}

/// Clients need a list of the recipes, and the server has to understand the same numbers.
#[test]
fn clients_know_the_same_recipes() {
    let game = start(&Ram::new());
    let mut client = TestClient::on(&game, "Tester_1");
    let (_, packets) = client.join();
    let mut p = find(&packets, clientbound::UPDATE_RECIPES).unwrap();
    let mut accepted = BTreeMap::new();
    for _ in 0..p.varint().unwrap() {
        let place = p.string().unwrap().to_owned();
        let count = p.varint().unwrap();
        let items: Vec<_> = (0..count).map(|_| p.varint().unwrap() as u16).collect();
        accepted.insert(place, items);
    }
    assert_eq!(accepted.len(), 9);
    let bottles = &accepted["minecraft:brewing_input"];
    assert!(bottles.contains(&SPLASH_POTION) && !bottles.contains(&TIPPED_ARROW));
    let added = &accepted["minecraft:brewing_reagent"];
    assert!(added.contains(&NETHER_WART) && !added.contains(&BLAZE_ROD));
    let bases = &accepted["minecraft:smithing_base"];
    assert!(bases.contains(&DIAMOND_HELMET) && !bases.contains(&IRON_HELMET));
    let cooks = |place: &str, item: u16| accepted[&format!("minecraft:{place}")].contains(&item);
    assert!(cooks("furnace_input", BEEF) && cooks("smoker_input", BEEF));
    assert!(!cooks("blast_furnace_input", BEEF) && cooks("blast_furnace_input", RAW_IRON));

    let mut known = BTreeMap::<u16, Vec<(u16, u16, u8)>>::new();
    for _ in 0..p.varint().unwrap() {
        assert_eq!(p.varint(), Some(2), "one item");
        let from = p.varint().unwrap() as u16;
        let _way = p.varint();
        let to = (p.varint().unwrap() as u16, p.varint().unwrap() as u8);
        assert_eq!(p.take(2), Some(&[0, 0][..]));
        known.entry(from).or_default().push((from, to.0, to.1));
    }
    assert!(p.0.is_empty());
    assert_eq!(known.values().map(Vec::len).sum::<usize>(), 351);
    assert!(known.iter().all(|(item, ways)| cuts(*item) == ways));
    assert!(cuts(item::DIRT).is_empty());
}
