//! Water and lava that flow.

mod common;

use common::{
    client::{Ram, SharedGame, TestClient, start},
    site::{At, Site, above, find, look, put},
};
use mc_core::{
    blocks::{Block, Pos, Property},
    bytes::Reader,
    generated::ids::{block::*, item, packet::play::clientbound},
    inventory::Stack,
    loose::Loose,
};

const FALLING: u16 = 8;
const UP: i32 = 1;

/// Puts a block somewhere like a player does, so that what flows notices it.
fn change(game: &SharedGame, at: At, state: u16) {
    put(game, at, state);
    let (x, y, z) = at;
    game.borrow_mut().wake(Pos { x, y, z });
}

/// A larger platform than usual.
fn lake(radius: i32) -> Site {
    let site = Site::new();
    for x in -radius..=radius {
        for z in -radius..=radius {
            put(&site.game, site.beside(x, 0, z), STONE);
        }
    }
    site
}

impl Site {
    fn change(&mut self, x: i32, y: i32, z: i32, state: u16) {
        let at = self.beside(x, y, z);
        self.client.read();
        self.client.changes.insert(at, state);
        change(&self.game, at, state);
    }

    fn look(&self, x: i32, y: i32, z: i32) -> u16 {
        look(&self.game, self.beside(x, y, z))
    }

    /// The blocks in a row that begins one above the middle of the platform.
    fn row(&self, count: i32) -> Vec<u16> {
        (0..count).map(|x| self.look(x, 1, 0)).collect()
    }

    /// Lets everything flow until nothing changes any more, and checks that the client knows
    /// exactly what is there.
    fn settle(&mut self) {
        let mut ticks = 0;
        while !self.game.borrow().flow.is_idle() {
            self.client.wait(1);
            ticks += 1;
            assert!(ticks < 2000, "it never stops");
        }
        // It may have missed something, and gets all chunks again then.
        let is_known = |site: &Site| {
            let changes = &site.client.changes;
            (changes.iter()).all(|(&at, &state)| look(&site.game, at) == state)
        };
        for _ in 0..200 {
            if is_known(self) {
                break;
            }
            let packets = self.client.wait(1);
            self.client.collect_chunks(packets);
        }
        for (&at, &state) in &self.client.changes {
            assert_eq!(look(&self.game, at), state, "at {at:?}");
        }
    }
}

#[test]
fn water_spreads_and_dries_up() {
    let mut site = lake(9);
    let source = site.beside(0, 0, 0);
    site.give(36, item::WATER_BUCKET, 1);
    let over = site.beside(0, 1, 0);
    site.client.click(source, UP, [0.5, 1.0, 0.5]);
    site.client.use_item(0.0, 90.0); // the client always asks for this as well
    assert_eq!(look(&site.game, over), WATER);

    // One block further every 5 ticks.
    let mut ticks = 0;
    for distance in 1..8 {
        while site.look(distance, 1, 0) == AIR {
            site.client.wait(1);
            ticks += 1;
        }
        assert!((5 * distance..=5 * distance + 1).contains(&ticks));
        assert_eq!(
            site.row(distance + 1).last(),
            Some(&(WATER + distance as u16))
        );
        assert_eq!(site.look(distance + 1, 1, 0), AIR);
    }
    site.settle();
    for x in -9..=9i32 {
        for z in -9..=9i32 {
            let expected = match x.abs() + z.abs() {
                distance @ 0..8 => WATER + distance as u16,
                _ => AIR,
            };
            assert_eq!(site.look(x, 1, z), expected, "at {x} {z}");
        }
    }

    site.client.use_item(0.0, 90.0);
    assert_eq!(site.count(item::WATER_BUCKET), 1);
    site.settle();
    assert!((-9..=9).all(|x| (-9..=9).all(|z| site.look(x, 1, z) == AIR)));
}

#[test]
fn lava_is_slower_and_gets_less_far() {
    let mut site = lake(6);
    site.change(0, 1, 0, LAVA);
    site.client.wait(29);
    assert_eq!(site.row(2), [LAVA, AIR]);
    site.client.wait(2);
    assert_eq!(site.row(3), [LAVA, LAVA + 2, AIR]);
    site.settle();
    assert_eq!(site.row(5), [LAVA, LAVA + 2, LAVA + 4, LAVA + 6, AIR]);
    site.change(0, 1, 0, AIR);
    site.settle();
    assert_eq!(site.row(5), [AIR; 5]);
}

#[test]
fn water_takes_the_shortest_way_down() {
    let mut site = lake(9);
    site.change(3, 0, 0, AIR);
    site.change(0, 1, 0, WATER);
    site.settle();
    assert_eq!(site.row(5), [WATER, WATER + 1, WATER + 2, WATER + 3, AIR]);
    assert_eq!(site.look(3, 0, 0), WATER + FALLING);
    assert_eq!(site.look(3, -20, 0), WATER + FALLING);
    for (x, z) in [(-1, 0), (0, 1), (0, -1), (1, 1), (2, -1)] {
        assert_eq!(site.look(x, 1, z), AIR);
    }
}

#[test]
fn water_forms_new_sources() {
    let mut site = lake(9);
    for (liquid, middle) in [(WATER, WATER), (LAVA, LAVA + 2)] {
        // A channel with walls, and a source at each end.
        for x in -2..=2 {
            site.change(x, 1, 1, STONE);
            site.change(x, 1, -1, STONE);
        }
        site.change(-2, 1, 0, STONE);
        site.change(2, 1, 0, STONE);
        site.change(-1, 1, 0, liquid);
        site.change(1, 1, 0, liquid);
        site.settle();
        assert_eq!(site.look(0, 1, 0), middle);
        // With only one of them, nothing comes back.
        site.change(-1, 1, 0, AIR);
        site.change(0, 1, 0, AIR);
        site.settle();
        assert_ne!(site.look(0, 1, 0), liquid);
        for x in -1..=1 {
            site.change(x, 1, 0, AIR);
        }
        site.settle();
    }
}

#[test]
fn lava_and_water_make_stone() {
    let mut site = lake(14);
    // Water reaches a source of lava.
    site.change(2, 1, 0, LAVA);
    site.change(0, 1, 0, WATER);
    let packets = site.client.wait(20);
    assert_eq!(site.look(2, 1, 0), OBSIDIAN);
    let mut event = find(&packets, clientbound::LEVEL_EVENT).expect("it hisses");
    assert_eq!(event.i32(), Some(1501));
    site.change(2, 1, 0, AIR);
    site.change(0, 1, 0, AIR);
    site.settle();

    // Lava flows until it is beside water.
    site.change(-3, 1, 0, WATER);
    site.settle();
    site.change(8, 1, 0, LAVA);
    site.settle();
    assert!((-9..=9).any(|x| (-9..=9).any(|z| site.look(x, 1, z) == COBBLESTONE)));
    assert_eq!(site.look(8, 1, 0), LAVA);
    site.change(-3, 1, 0, AIR);
    site.change(8, 1, 0, AIR);
    site.settle();

    // Lava falls into water.
    let mut site = lake(9);
    for (x, z) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
        site.change(x, 1, z, STONE);
    }
    site.change(0, 1, 0, WATER);
    site.change(0, 3, 0, LAVA);
    site.settle();
    assert_eq!(site.look(0, 1, 0), STONE);
}

#[test]
fn a_bucket_of_lava_beside_water() {
    let mut site = lake(3);
    site.change(0, 1, 0, WATER);
    site.client.wait(1);
    site.change(1, 1, 0, LAVA);
    site.client.wait(1);
    assert_eq!(site.look(1, 1, 0), OBSIDIAN);
    site.settle();
}

#[test]
fn plants_and_torches_are_washed_away() {
    let mut site = lake(9);
    let ripe = Block::of(WHEAT).with(WHEAT, Property::Age, 7);
    put(&site.game, site.beside(1, 0, 0), FARMLAND + 7);
    put(&site.game, site.beside(1, 1, 0), ripe);
    put(&site.game, site.beside(0, 1, 2), TORCH);
    put(&site.game, site.beside(0, 1, -2), OAK_FENCE);
    site.change(0, 1, 0, WATER);
    site.settle();
    assert_eq!(site.look(1, 1, 0), WATER + 1);
    assert_eq!(site.look(0, 1, 2), WATER + 2);
    assert_eq!(site.look(0, 1, -2), OAK_FENCE);
    let lie = |item: u16| {
        let game = site.game.borrow();
        let mut items = game.pile.items().iter().flatten();
        items.any(|lying| lying.stack.item == item)
    };
    for item in [item::WHEAT, item::TORCH] {
        assert!(lie(item) || site.count(item) > 0);
    }
}

#[test]
fn both_halves_of_a_tall_plant_go() {
    let mut site = lake(9);
    let tall = Block::of(SUNFLOWER);
    let halves = [0, 1].map(|half| tall.with(SUNFLOWER, Property::Tall, half));
    let is_lower = |state: &u16| tall.get(*state, Property::Tall) == Some(1);
    let lower = *halves.iter().find(|state| is_lower(state)).unwrap();
    let upper = *halves.iter().find(|state| !is_lower(state)).unwrap();
    put(&site.game, site.beside(1, 0, 0), GRASS_BLOCK);
    put(&site.game, site.beside(1, 1, 0), lower);
    put(&site.game, site.beside(1, 2, 0), upper);
    site.change(0, 1, 0, WATER);
    site.settle();
    assert_eq!(site.look(1, 1, 0), WATER + 1);
    assert_eq!(site.look(1, 2, 0), AIR);
}

#[test]
fn water_gets_into_fences_and_out_of_them() {
    let mut site = lake(9);
    let wet = Block::of(OAK_FENCE).with(OAK_FENCE, Property::Waterlogged, 0);
    // Between two sources there is a third one, also in a fence.
    put(&site.game, site.beside(0, 1, 0), OAK_FENCE);
    put(&site.game, site.beside(-1, 1, 0), WATER);
    site.change(1, 1, 0, WATER);
    site.settle();
    assert_eq!(site.look(0, 1, 0), wet);
    site.change(-1, 1, 0, AIR);
    site.change(1, 1, 0, AIR);
    site.settle();
    assert_eq!(site.row(4), [wet, WATER + 1, WATER + 2, WATER + 3]);
    // The water stays when the fence goes.
    let fence = site.beside(0, 1, 0);
    site.client.command("gamemode creative");
    site.client.dig(fence);
    site.settle();
    assert_eq!(site.row(2), [WATER, WATER + 1]);
}

#[test]
fn slabs_let_water_out_above() {
    let mut site = lake(9);
    let slab = Block::of(STONE_SLAB);
    let lower = slab.with(
        slab.with(STONE_SLAB, Property::Slab, 1),
        Property::Waterlogged,
        0,
    );
    site.change(0, 1, 0, lower);
    site.settle();
    assert_eq!(site.row(3), [lower, WATER + 1, WATER + 2]);
    let both = slab.with(STONE_SLAB, Property::Slab, 2);
    site.change(0, 1, 0, both);
    site.settle();
    assert_eq!(site.row(3), [both, AIR, AIR]);
}

#[test]
fn concrete_powder_hardens() {
    let mut site = lake(9);
    put(&site.game, site.beside(3, 1, 0), RED_CONCRETE_POWDER);
    site.change(0, 1, 0, WATER);
    site.settle();
    assert_eq!(site.look(3, 1, 0), RED_CONCRETE);
}

#[test]
fn it_flows_on_after_a_restart() {
    let flash = Ram::new();
    let site = Site::on(&flash);
    let places: Vec<At> = (0..5).map(|x| site.beside(x, 1, 0)).collect();
    let floor = site.floor;
    drop(site);
    let mut game = start(&flash);
    for x in -9..=9 {
        for z in -9..=9 {
            put(&game, (floor.0 + x, floor.1, floor.2 + z), STONE);
        }
    }
    change(&game, places[0], WATER);
    let wait = |game: &SharedGame, ticks: u32| {
        let mut client = TestClient::enter(game, "Tester_1");
        client.stand([f64::from(floor.0), 201.0, f64::from(floor.2)], 0.0, 0.0);
        client.skip(ticks);
    };
    wait(&game, 10);
    assert_eq!(look(&game, places[3]), AIR, "too early to tell");
    drop(game);
    game = start(&flash);
    assert_ne!(look(&game, places[1]), AIR);
    wait(&game, 100);
    for (distance, &at) in places.iter().enumerate() {
        assert_eq!(look(&game, at), WATER + distance as u16);
    }
}

#[test]
fn many_sources_at_once() {
    // More than can wait. What was forgotten has its turn later.
    let mut site = lake(16);
    for x in -8..=8 {
        for z in -8..=8 {
            if (x + z) % 2 == 0 {
                site.change(x, 6, z, WATER);
            }
        }
    }
    for _ in 0..200 {
        let packets = site.client.skip(10);
        site.client.collect_chunks(packets);
    }
    assert!(site.game.borrow().flow.is_idle());
    // Nothing moves any more when everything has another look.
    let water: Vec<(i32, i32, i32)> = (-16..=16)
        .flat_map(|x| (1..=6).flat_map(move |y| (-16..=16).map(move |z| (x, y, z))))
        .collect();
    let before: Vec<u16> = (water.iter())
        .map(|&(x, y, z)| site.look(x, y, z))
        .collect();
    assert!(before.iter().filter(|&&state| state != AIR).count() > 400);
    for &(x, y, z) in &water {
        site.change(x, y, z, site.look(x, y, z));
        if x % 2 == 0 && z == 0 {
            site.settle();
        }
    }
    site.settle();
    let after: Vec<u16> = (water.iter())
        .map(|&(x, y, z)| site.look(x, y, z))
        .collect();
    assert_eq!(before, after);
}

#[test]
fn changes_come_together() {
    let mut site = lake(9);
    site.client.wait(200); // until it knows the platform
    site.change(0, 1, 0, WATER);
    let packets = site.client.wait(60);
    let sections = packets.iter();
    let sections = sections.filter(|p| p.0 == clientbound::SECTION_BLOCKS_UPDATE);
    let sizes = sections.map(|(_, contents)| {
        let mut p = Reader(contents);
        p.i64().unwrap();
        p.varint().unwrap()
    });
    let sizes: Vec<i32> = sizes.collect();
    assert!(sizes.iter().sum::<i32>() >= 112);
    assert!(sizes.len() <= 7 * 4, "{sizes:?}");
    let single = packets.iter().filter(|p| p.0 == clientbound::BLOCK_UPDATE);
    assert_eq!(single.count(), 0);
}

#[test]
fn items_drift_with_the_current() {
    let mut site = lake(9);
    for x in -1..=9 {
        site.change(x, 1, 1, STONE);
        site.change(x, 1, -1, STONE);
    }
    site.change(-1, 1, 0, STONE);
    let place = |site: &Site| {
        let game = site.game.borrow();
        let item = game.pile.items().iter().flatten().next();
        item.expect("it is still there").spot.exact()
    };
    let floor = f64::from(site.floor.1) + 1.0;
    let begin = above(site.beside(1, 0, 0));
    let stack = Stack::new(item::STICK.into(), 1);
    let stick = Loose::new(5000, stack, begin, [0.0; 3], 255);
    site.game.borrow_mut().pile.add(stick);
    site.client.stand([begin[0], 230.0, begin[2]], 0.0, 0.0);
    site.client.command("gamemode creative");
    site.client.skip(20);
    assert_eq!(place(&site), begin, "nothing moves it yet");

    site.change(0, 1, 0, WATER);
    site.client.skip(20);
    let at = place(&site);
    assert!(at[0] > begin[0] + 1.5 && at[1] > floor, "{at:?}");
    assert_eq!(at[2], begin[2]);
    // Beyond the end of the water it lies on the ground.
    site.client.skip(300);
    let at = place(&site);
    assert!((6.4..9.0).contains(&(at[0] - begin[0])), "{at:?}");
    assert_eq!(at[1], floor);
    let last = at;
    site.client.skip(100);
    assert_eq!(place(&site), last);
}

#[test]
fn items_float_in_still_water() {
    let mut site = lake(3);
    for x in -1..=1 {
        for z in -1..=1 {
            for y in 1..=2 {
                let state = if (x, z) == (0, 0) { WATER } else { STONE };
                put(&site.game, site.beside(x, y, z), state);
            }
        }
    }
    let bottom = above(site.beside(0, 0, 0));
    let stack = Stack::new(item::STICK.into(), 1);
    let stick = Loose::new(5000, stack, bottom, [0.0; 3], 255);
    site.game.borrow_mut().pile.add(stick);
    site.client.command("gamemode creative");
    site.client.skip(200);
    let game = site.game.borrow();
    let item = game.pile.items().iter().flatten().next().unwrap();
    let at = item.spot.exact();
    let height = at[1] - bottom[1];
    assert!((1.65..1.9).contains(&height), "{height}");
    assert_eq!((at[0], at[2]), (bottom[0], bottom[2]));
}
