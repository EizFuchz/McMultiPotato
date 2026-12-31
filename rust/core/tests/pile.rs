//! Items on the ground survive a restart.

mod common;

use common::{
    client::Ram,
    site::{At, Site, above, put},
};
use mc_core::{
    blocks::Pos,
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
