//! Items on the ground survive a restart.

mod common;

use common::{
    client::{Ram, TestClient, start},
    site::{At, Site, above, click, look, put},
};
use mc_core::{
    blocks::{Block, Pos, Property},
    generated::ids::{block, item::*},
    inventory::Stack,
    loose::{Loose, MAX_LOOSE},
};

/// Throws something straight down on a block near the player.
fn drop(site: &Site, at: At, stack: Stack) {
    let [x, y, z] = above(at);
    let mut game = site.game.borrow_mut();
    let id = 40_000 + game.pile.items().iter().flatten().count() as i32;
    let item = Loose::new(id, stack, [x, y + 0.5, z], [0.0; 3], 10);
    game.pile.add(item);
}

fn lies(site: &Site) -> Vec<(Stack, [f64; 3])> {
    let game = site.game.borrow();
    let items = game.pile.items().iter().flatten();
    let mut lies: Vec<_> = items.map(|i| (i.stack, i.spot.exact())).collect();
    lies.sort_by_key(|(stack, _)| (stack.item, stack.count));
    lies
}

/// Lets time pass as on the board: ten ticks, then the small tasks.
fn pass(site: &mut Site, seconds: u32) {
    for _ in 0..2 * seconds {
        site.client.wait(10);
        site.game.borrow_mut().tidy_up().unwrap();
    }
}

fn pages(site: &Site) -> u32 {
    site.game.borrow().world.edits.usage().0
}

#[test]
fn items_survive_a_restart() {
    let flash = Ram::new();
    let mut site = Site::on(&flash);
    let worn = Stack {
        damage: 77,
        ..Stack::one(IRON_PICKAXE)
    };
    drop(&site, site.beside(3, 0, 3), worn);
    drop(&site, site.beside(-3, 0, 3), Stack::new(DIRT.into(), 64));
    drop(&site, site.beside(-3, 0, -3), Stack::water_bottle());
    pass(&mut site, 20);
    let before = lies(&site);
    assert_eq!(before.len(), 3);

    let mut site = Site::on(&flash);
    let after = lies(&site);
    assert_eq!(after.len(), 3);
    for ((stack, from), (other, to)) in before.iter().zip(&after) {
        assert_eq!(stack, other);
        let is_near = |i: usize| (from[i] - to[i]).abs() < 0.04;
        assert!((0..3).all(is_near), "{from:?} {to:?}");
    }
    // They stay where they are, and can be picked up. Then they are gone for good.
    pass(&mut site, 5);
    let later = lies(&site);
    let floor = f64::from(site.floor.1 + 1);
    let is_there = |(_, at): &(Stack, [f64; 3])| (at[1] - floor).abs() < 0.001;
    assert!(later.len() == 3 && later.iter().all(is_there), "{later:?}");
    site.client.stand(above(site.beside(3, 0, 3)), 0.0, 0.0);
    site.client.wait(5);
    assert_eq!(site.count(IRON_PICKAXE), 1);
    let at = site.beside(-3, -1, 3);
    put(&site.game, site.beside(-3, 0, 3), block::AIR);
    put(&site.game, at, block::STONE);
    let (x, y, z) = site.beside(-3, 0, 3);
    site.game.borrow_mut().pile.wake(Pos { x, y, z });
    pass(&mut site, 20);
    let site = Site::on(&flash);
    let left: Vec<_> = lies(&site);
    assert_eq!(left.len(), 2);
    let fell = left.iter().find(|(stack, _)| stack.item == DIRT).unwrap();
    let fallen = fell.1[1] - f64::from(at.1 + 1);
    assert!((0.0..0.04).contains(&fallen), "one block lower: {fallen}");
}

#[test]
fn what_is_picked_up_soon_costs_nothing() {
    let flash = Ram::new();
    let mut site = Site::on(&flash);
    pass(&mut site, 60); // everything else is stored by now
    let before = pages(&site);
    for _ in 0..20 {
        drop(&site, site.floor, Stack::one(DIRT));
        pass(&mut site, 2);
    }
    assert_eq!(site.count(DIRT), 20);
    // Only the player is stored now and then.
    assert!(pages(&site) <= before + 3, "{before} {}", pages(&site));
}

#[test]
fn a_full_ground_is_stored() {
    let flash = Ram::new();
    let mut site = Site::on(&flash);
    for i in 0..MAX_LOOSE as i32 + 5 {
        let at = site.beside(i % 8 - 4, 0, i / 8 % 8 - 4);
        drop(&site, at, Stack::new(200 + i, 1 + i % 3));
    }
    site.client.stand([500.0, 200.0, 500.0], 0.0, 0.0);
    pass(&mut site, 20);
    let before = lies(&site);
    assert!(before.len() > MAX_LOOSE / 2, "{}", before.len());
    let site = Site::on(&flash);
    let stacks = |lies: Vec<(Stack, [f64; 3])>| lies.into_iter().map(|l| l.0).collect::<Vec<_>>();
    assert_eq!(stacks(before), stacks(lies(&site)));
}

#[test]
fn items_stay_on_top_of_low_blocks() {
    let flash = Ram::new();
    let mut site = Site::on(&flash);
    let blocks = [
        block::STONE_SLAB,
        block::WHITE_CARPET,
        block::DIRT_PATH,
        block::SOUL_SAND,
        block::CHEST,
        block::SNOW,
        block::STONECUTTER,
        block::CAMPFIRE,
    ];
    for (i, &state) in blocks.iter().enumerate() {
        let i = i as i32;
        let at = site.beside(i % 4 * 2 - 3, 1, i / 4 * 6 - 3);
        put(&site.game, at, state);
        for height in 0..3 {
            let (x, y, z) = at;
            let [x, y, z] = [x, y, z].map(f64::from);
            let from = [x + 0.5, y + 1.0 + f64::from(height) * 0.37, z + 0.5];
            let stack = Stack::one(200 + (i * 3 + height) as u16);
            let item = Loose::new(40_000 + i * 3 + height, stack, from, [0.0; 3], 10);
            site.game.borrow_mut().pile.add(item);
        }
    }
    pass(&mut site, 20);
    let before = lies(&site);
    assert_eq!(before.len(), 3 * blocks.len());
    let mut site = Site::on(&flash);
    pass(&mut site, 5);
    for ((stack, from), (other, to)) in before.iter().zip(lies(&site)) {
        assert_eq!(*stack, other);
        assert!((from[1] - to[1]).abs() < 0.001, "{stack:?} {from:?} {to:?}");
    }
}

/// Before an update, the board stores what just happened. Without that, it takes some seconds.
#[test]
fn a_planned_restart_loses_nothing() {
    const TAKE: (i16, u8, i32) = (36, 0, 0);
    const GRID: (i16, u8, i32) = (1, 0, 0);
    const TO_CHEST: (i16, u8, i32) = (54, 0, 1);
    const FROM_CHEST: (i16, u8, i32) = (0, 0, 1);
    let flash = Ram::new();
    let mut site = Site::on(&flash);
    let (chest, away) = (site.beside(2, 1, 0), site.beside(-4, 0, 4));
    put(&site.game, chest, block::CHEST);
    // Some wood lies in the crafting grid, some stone in an open chest, and dirt still falls.
    site.give(36, OAK_LOG, 9);
    click(&mut site.client, [0, 0], TAKE, &[], (0, 0));
    click(&mut site.client, [0, 0], GRID, &[], (0, 0));
    assert_eq!(site.count(OAK_LOG), 0);
    site.give(36, STONE, 12);
    site.client.stand(above(site.beside(1, 0, 1)), 90.0, 0.0);
    site.client.click(chest, 1, [0.5; 3]);
    site.client.read();
    click(&mut site.client, [1, 0], TO_CHEST, &[], (0, 0));
    assert_eq!(site.count(STONE), 0);
    drop(&site, away, Stack::new(DIRT.into(), 7));
    site.client.wait(1);
    site.game.borrow_mut().store_all();

    let game = start(&flash);
    let _client = TestClient::enter(&game, "Tester_1");
    let at = game.borrow().players[0].as_ref().unwrap().at;
    assert_eq!(at, above(site.beside(1, 0, 1)));

    let mut site = Site::on(&flash);
    assert_eq!(look(&site.game, chest), block::CHEST);
    site.client.click(chest, 1, [0.5; 3]);
    site.client.read();
    click(&mut site.client, [1, 0], FROM_CHEST, &[], (0, 0));
    assert_eq!(site.count(STONE), 12);
    let on_ground = |item: u16| {
        let lies = lies(&site);
        let same = lies.iter().filter(|(stack, _)| stack.item == item);
        same.map(|(stack, _)| u32::from(stack.count)).sum::<u32>()
    };
    assert_eq!(on_ground(DIRT), 7);
    assert_eq!(site.count(OAK_LOG) + on_ground(OAK_LOG), 9);
    pass(&mut site, 3);
    let fallen = lies(&site)
        .into_iter()
        .find(|(stack, _)| stack.item == DIRT);
    assert_eq!(fallen.unwrap().1[1], f64::from(away.1 + 1));
}

#[test]
fn items_lie_on_what_is_below() {
    let mut site = Site::new();
    let lower = Block::of(block::OAK_SLAB).with(block::OAK_SLAB, Property::Slab, 1);
    let kinds = [
        (block::OAK_PRESSURE_PLATE, 0.0),
        (lower, 0.5),
        (block::WHITE_CARPET, 1.0 / 16.0),
        (block::STONE, 1.0),
    ];
    for (i, (state, _)) in kinds.into_iter().enumerate() {
        let at = site.beside(-3 + 2 * i as i32, 1, 3);
        put(&site.game, at, state);
        drop(&site, at, Stack::new(APPLE.into(), 1 + i as i32));
    }
    site.client.wait(40);
    let ground = f64::from(site.floor.1 + 1);
    for ((stack, at), (state, height)) in lies(&site).into_iter().zip(kinds) {
        let on = at[1] - ground;
        assert!((on - height).abs() < 0.01, "{stack:?} on {state}: {on}");
    }
}
