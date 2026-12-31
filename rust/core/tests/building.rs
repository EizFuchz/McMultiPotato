//! Several clients build, chat and see each other on one server.

mod common;

use std::collections::HashMap;

use common::client::{Packet, Ram, SharedGame, TestClient, start};
use mc_core::{
    blocks::{Block, Blocks, FIRST_HEAD, Pos, Property, item_for},
    bytes::{Put, Reader},
    generated::{
        blocks::{BLOCKS, ITEMS},
        ids::{block, item, packet::play},
    },
    inventory::Stack,
    mining::Random,
    world::Grid,
};

const NORTH: i32 = 2;
const SOUTH: i32 = 3;
const WEST: i32 = 4;
const EAST: i32 = 5;
const UP: i32 = 1;
const DOWN: i32 = 0;

type At = (i32, i32, i32);

fn look(game: &SharedGame, (x, y, z): At) -> u16 {
    game.borrow_mut().world.block(Pos { x, y, z })
}

fn put(game: &SharedGame, (x, y, z): At, state: u16) {
    let world = &mut game.borrow_mut().world;
    world.set(Pos { x, y, z }, state).unwrap();
}

fn value(state: u16, property: Property) -> u8 {
    Block::of(state).get(state, property).unwrap()
}

fn ids(packets: &[Packet]) -> Vec<i32> {
    packets.iter().map(|p| p.0).collect()
}

/// A player high up in the air, next to a single stone block.
struct Site {
    game: SharedGame,
    client: TestClient,
    stone: At,
}

impl Site {
    fn new() -> Self {
        let game = start(&Ram::new());
        let mut client = TestClient::enter(&game, "Tester_1");
        let (x, _, z) = game.borrow().spawn;
        let stone = (x, 200, z);
        game.borrow_mut()
            .world
            .set(Pos { x, y: 200, z }, block::STONE)
            .unwrap();
        client.stand([f64::from(x) + 0.5, 202.0, f64::from(z) + 3.5], 180.0, 0.0);
        client.read();
        Self {
            game,
            client,
            stone,
        }
    }

    /// Places a block and returns the state it got, or `None` if nothing changed.
    fn place(&mut self, block: u16, at: At, face: i32, height: f32) -> Option<u16> {
        self.client.hold(item_for(block).unwrap());
        self.client.changes.clear();
        let action = self.client.click(at, face, [0.5, height, 0.5]);
        let mut packets = self.client.read();
        packets.retain(|packet| packet.0 != play::clientbound::OPEN_SIGN_EDITOR);
        let (last, contents) = packets.last().unwrap();
        assert_eq!(*last, play::clientbound::BLOCK_CHANGED_ACK);
        assert_eq!(Reader(contents).varint(), Some(action));
        let state = |at| self.client.changes.get(&at).copied();
        state(step(at, face)).or(state(at))
    }

    fn sneak(&mut self, on: bool) {
        const SNEAKS: u8 = 0x20;
        let keys = if on { SNEAKS } else { 0 };
        self.client
            .write(play::serverbound::PLAYER_INPUT, |p| p.u8(keys));
    }

    fn turn(&mut self, yaw: f32) {
        let (x, y, z) = self.stone;
        let at = [f64::from(x) + 0.5, f64::from(y) + 2.0, f64::from(z) + 3.5];
        self.client.stand(at, yaw, 0.0);
    }
}

fn step((x, y, z): At, face: i32) -> At {
    match face {
        DOWN => (x, y - 1, z),
        UP => (x, y + 1, z),
        NORTH => (x, y, z - 1),
        SOUTH => (x, y, z + 1),
        WEST => (x - 1, y, z),
        _ => (x + 1, y, z),
    }
}

#[test]
fn the_tables_make_sense() {
    assert!(BLOCKS.is_sorted_by_key(|b| b.first));
    for block in &BLOCKS {
        assert_eq!(Block::of(block.default).first, block.first);
        for info in block.properties {
            for value in 0..info.1 {
                let state = block.with(block.default, info.0, value);
                assert_eq!(Block::of(state).first, block.first);
                assert_eq!(block.get(state, info.0), Some(value));
            }
        }
    }
    let placed = ITEMS.iter().filter(|&&i| i != u16::MAX).count();
    println!("{placed} of {} items place a block", ITEMS.len());
    assert_eq!(ITEMS[0], u16::MAX, "the empty hand");
}

#[test]
fn blocks_face_the_right_way() {
    use Property::*;
    let mut site = Site::new();
    let stone = site.stone;
    let mut place = |block, face, height, yaw| {
        site.turn(yaw);
        let state = site.place(block, stone, face, height);
        let at = step(stone, face);
        site.game
            .borrow_mut()
            .world
            .set(
                Pos {
                    x: at.0,
                    y: at.1,
                    z: at.2,
                },
                block::AIR,
            )
            .unwrap();
        state.unwrap_or_else(|| panic!("block {block} was not placed"))
    };
    // The order of the values: north, south, west, east.
    let stairs = place(block::OAK_STAIRS, UP, 1.0, 180.0);
    assert_eq!((value(stairs, Facing), value(stairs, Half)), (0, 1));
    let stairs = place(block::OAK_STAIRS, EAST, 0.8, 90.0);
    assert_eq!((value(stairs, Facing), value(stairs, Half)), (2, 0));
    assert_eq!(value(place(block::FURNACE, UP, 1.0, 180.0), Facing), 1);
    assert_eq!(value(place(block::OAK_LOG, EAST, 0.5, 0.0), Axis), 0);
    assert_eq!(value(place(block::OAK_LOG, UP, 1.0, 0.0), Axis), 1);
    assert_eq!(value(place(block::OAK_SLAB, UP, 1.0, 0.0), Slab), 1);
    assert_eq!(value(place(block::OAK_SLAB, NORTH, 0.9, 0.0), Slab), 0);
    assert_eq!(value(place(block::LANTERN, DOWN, 0.0, 0.0), Hanging), 0);
    assert_eq!(value(place(block::OAK_SIGN, UP, 1.0, 0.0), Rotation), 8);
    assert_eq!(place(block::TORCH, UP, 1.0, 0.0), block::TORCH);
    let torch = place(block::TORCH, WEST, 0.5, 0.0);
    assert_eq!(Block::of(torch).first, Block::of(block::WALL_TORCH).first);
    assert_eq!(value(torch, Facing), 2);
    let button = place(block::STONE_BUTTON, SOUTH, 0.5, 0.0);
    assert_eq!((value(button, Face), value(button, Facing)), (1, 1));
    let ladder = place(block::LADDER, NORTH, 0.5, 0.0);
    assert_eq!(value(ladder, Facing), 0);
    assert_eq!(value(place(block::OAK_LEAVES, UP, 1.0, 0.0), Persistent), 0);
}

#[test]
fn slabs_and_candles_add_up() {
    let mut site = Site::new();
    let above = step(site.stone, UP);
    site.place(block::OAK_SLAB, site.stone, UP, 1.0).unwrap();
    let double = site.place(block::OAK_SLAB, above, UP, 0.5).unwrap();
    assert_eq!(value(double, Property::Slab), 2);
    assert_eq!(look(&site.game, above), double);
    // The next one goes on top.
    site.place(block::OAK_SLAB, above, UP, 1.0).unwrap();
    assert_eq!(value(look(&site.game, step(above, UP)), Property::Slab), 1);

    let beside = step(site.stone, EAST);
    site.game
        .borrow_mut()
        .world
        .set(
            Pos {
                x: beside.0,
                y: beside.1,
                z: beside.2,
            },
            block::STONE,
        )
        .unwrap();
    let candles = step(beside, UP);
    site.place(block::CANDLE, beside, UP, 1.0).unwrap();
    for amount in 1..4 {
        site.place(block::CANDLE, candles, UP, 0.5).unwrap();
        assert_eq!(value(look(&site.game, candles), Property::Amount), amount);
    }
}

#[test]
fn doors_and_beds_have_two_parts() {
    let mut site = Site::new();
    let lower = step(site.stone, UP);
    let upper = step(lower, UP);
    let door = site.place(block::OAK_DOOR, site.stone, UP, 1.0).unwrap();
    assert_eq!(value(door, Property::Tall), 1);
    assert_eq!(value(look(&site.game, upper), Property::Tall), 0);

    // A click opens both halves, with any item in the hand.
    site.place(block::STONE, upper, SOUTH, 0.5);
    for half in [lower, upper] {
        assert_eq!(value(look(&site.game, half), Property::Open), 0);
    }
    // Without the block below, the door breaks.
    site.client.dig(site.stone);
    site.client.read();
    for at in [site.stone, lower, upper] {
        assert_eq!(look(&site.game, at), block::AIR);
        assert_eq!(site.client.changes[&at], block::AIR);
    }

    let floor = site.stone;
    site.game
        .borrow_mut()
        .world
        .set(
            Pos {
                x: floor.0,
                y: floor.1,
                z: floor.2,
            },
            block::STONE,
        )
        .unwrap();
    site.turn(180.0);
    site.place(block::WHITE_BED, floor, UP, 1.0).unwrap();
    let (foot, head) = (lower, step(lower, NORTH));
    assert_eq!(value(look(&site.game, foot), Property::Part), 1);
    assert_eq!(value(look(&site.game, head), Property::Part), 0);
    site.client.dig(head);
    assert_eq!(look(&site.game, foot), block::AIR);
}

#[test]
fn neighbours_connect() {
    let mut site = Site::new();
    let first = step(site.stone, UP);
    let second = step(first, EAST);
    site.place(block::OAK_FENCE, site.stone, UP, 1.0).unwrap();
    site.place(block::OAK_FENCE, first, EAST, 0.5).unwrap();
    assert_eq!(value(look(&site.game, first), Property::East), 0);
    assert_eq!(value(look(&site.game, second), Property::West), 0);
    assert_eq!(value(look(&site.game, second), Property::East), 1);
    site.client.dig(second);
    assert_eq!(value(look(&site.game, first), Property::East), 1);
    site.client.dig(first);

    // Stairs form a corner.
    site.turn(180.0); // north
    site.place(block::OAK_STAIRS, site.stone, UP, 1.0).unwrap();
    site.turn(270.0); // east
    let behind = step(first, NORTH);
    let stone = step(site.stone, NORTH);
    site.game
        .borrow_mut()
        .world
        .set(
            Pos {
                x: stone.0,
                y: stone.1,
                z: stone.2,
            },
            block::STONE,
        )
        .unwrap();
    site.place(block::OAK_STAIRS, stone, UP, 1.0).unwrap();
    let outer_right = 4;
    assert_eq!(
        value(look(&site.game, first), Property::Stairs),
        outer_right
    );
    assert_eq!(value(look(&site.game, behind), Property::Stairs), 0);
}

#[test]
fn things_need_something_firm_to_hold_on_to() {
    let mut site = Site::new();
    let stone = site.stone;
    let above = step(stone, UP);
    let beside = step(stone, SOUTH);
    // What is on top of what, and whether that is possible.
    let slab = Block::of(block::OAK_SLAB);
    let upper_slab = slab.with(block::OAK_SLAB, Property::Slab, 0);
    for (lower, upper, fits) in [
        (
            block::STONE_PRESSURE_PLATE,
            block::STONE_PRESSURE_PLATE,
            false,
        ),
        (
            block::STONE_PRESSURE_PLATE,
            block::OAK_PRESSURE_PLATE,
            false,
        ),
        (block::OAK_FENCE, block::OAK_PRESSURE_PLATE, true),
        (block::HOPPER, block::OAK_PRESSURE_PLATE, true),
        (block::HOPPER, block::RAIL, true),
        (block::OAK_FENCE, block::RAIL, false),
        (block::OAK_SLAB, block::OAK_PRESSURE_PLATE, false),
        (upper_slab, block::OAK_PRESSURE_PLATE, true),
        (block::WHITE_CARPET, block::WHITE_CARPET, true),
        (block::WHITE_CARPET, block::RED_CARPET, true),
        (block::STONE_PRESSURE_PLATE, block::RED_CARPET, true),
        (block::TORCH, block::TORCH, false),
        (block::OAK_LEAVES, block::TORCH, false),
        (block::OAK_LEAVES, block::SNOW, true),
        (block::GLASS, block::TORCH, true),
        (block::OAK_WALL_SIGN, block::OAK_SIGN, true),
        (block::RAIL, block::OAK_DOOR, false),
        (block::STONE, block::OAK_DOOR, true),
    ] {
        put(&site.game, above, lower);
        site.sneak(true);
        let placed = site.place(upper, above, UP, 0.9);
        assert_eq!(placed.is_some(), fits, "{upper} on {lower}");
        for up in 1..3 {
            let (x, y, z) = above;
            put(&site.game, (x, y + up, z), block::AIR);
        }
    }
    // The same at a side, and below.
    for (block, support, face, fits) in [
        (block::STONE_BUTTON, block::STONE, SOUTH, true),
        (block::STONE_BUTTON, block::OAK_LEAVES, SOUTH, false),
        (block::STONE_BUTTON, block::OAK_FENCE, SOUTH, false),
        (block::LEVER, block::OAK_SLAB, DOWN, true),
        (block::LEVER, block::OAK_SLAB, UP, false),
        (block::TORCH, block::PUMPKIN, SOUTH, true),
        (block::TORCH, block::CHEST, SOUTH, false),
        (block::LADDER, block::GLASS, SOUTH, true),
        (block::LADDER, block::LADDER, NORTH, false),
        (block::OAK_SIGN, block::OAK_FENCE, SOUTH, true),
        (block::LANTERN, block::IRON_CHAIN, DOWN, true),
        (block::LANTERN, block::OAK_LEAVES, DOWN, false),
        (block::FLOWER_POT, block::OAK_LEAVES, SOUTH, true),
    ] {
        put(&site.game, stone, support);
        let placed = site.place(block, stone, face, 0.4);
        assert_eq!(placed.is_some(), fits, "{block} at {support}");
        put(&site.game, step(stone, face), block::AIR);
    }

    // A click on a button presses it, and places nothing.
    put(&site.game, stone, block::STONE);
    site.sneak(false);
    let button = site.place(block::STONE_BUTTON, stone, SOUTH, 0.5).unwrap();
    let pressed = Block::of(button).with(button, Property::Powered, 0);
    for (item, shown) in [(block::STONE_BUTTON, Some(pressed)), (block::STONE, None)] {
        assert_eq!(site.place(item, beside, SOUTH, 0.5), shown);
    }
    site.sneak(true);
    assert_eq!(site.place(block::STONE_BUTTON, beside, SOUTH, 0.5), None);
    assert!(site.place(block::STONE, beside, SOUTH, 0.5).is_some());
}

#[test]
fn scaffolding_reaches_six_blocks_far() {
    let mut site = Site::new();
    let stone = site.stone;
    let bottom = step(stone, UP);
    let get = |site: &Site, at| {
        let state = look(&site.game, at);
        (Block::of(state).default == block::SCAFFOLDING).then_some(state)
    };
    site.place(block::SCAFFOLDING, stone, UP, 1.0).unwrap();
    for _ in 0..2 {
        site.client.click(bottom, SOUTH, [0.5; 3]);
    }
    let top = step(step(bottom, UP), UP);
    assert_eq!(value(get(&site, top).unwrap(), Property::Distance), 0);

    // A click on the top continues it away from the player, who looks north here.
    let mut end = top;
    for distance in 1..=6 {
        site.client.click(top, UP, [0.5, 1.0, 0.5]);
        end = step(end, NORTH);
        let state = get(&site, end).unwrap();
        assert_eq!(value(state, Property::Distance), distance);
        assert_eq!(value(state, Property::Bottom), 0, "nothing below");
    }
    site.client.click(top, UP, [0.5, 1.0, 0.5]);
    assert_eq!(get(&site, step(end, NORTH)), None);

    // Without its support, all of it breaks.
    site.client.dig(bottom);
    site.client.wait(40);
    assert_eq!((get(&site, top), get(&site, end)), (None, None));
}

#[test]
fn sneaking_keeps_chests_apart() {
    let mut site = Site::new();
    let stone = site.stone;
    let (x, y, z) = stone;
    for x in x - 3..=x + 3 {
        put(&site.game, (x, y, z), block::STONE);
    }
    let kind = |site: &Site, x| value(look(&site.game, (x, y + 1, z)), Property::Chest);
    let put_chest = |site: &mut Site, x, sneaks| {
        site.sneak(sneaks);
        site.place(block::CHEST, (x, y, z), UP, 1.0).unwrap();
    };
    put_chest(&mut site, x, true);
    put_chest(&mut site, x + 1, true);
    assert_eq!((kind(&site, x), kind(&site, x + 1)), (0, 0));
    put_chest(&mut site, x - 1, false);
    assert_ne!((kind(&site, x - 1), kind(&site, x)), (0, 0));
    assert_eq!(kind(&site, x + 1), 0);
    // A click on the side of a single chest joins it, even while sneaking.
    site.sneak(true);
    site.place(block::CHEST, (x + 1, y + 1, z), EAST, 0.5);
    assert_ne!((kind(&site, x + 1), kind(&site, x + 2)), (0, 0));
}

#[test]
fn dust_is_a_cross_or_a_dot() {
    const NONE: u8 = 2;
    let mut site = Site::new();
    let stone = site.stone;
    let dust = step(stone, UP);
    let sides = |site: &Site| {
        let state = look(&site.game, dust);
        [
            Property::North,
            Property::South,
            Property::West,
            Property::East,
        ]
        .map(|side| value(state, side) != NONE)
    };
    site.place(block::REDSTONE_WIRE, stone, UP, 1.0).unwrap();
    assert_eq!(sides(&site), [true; 4]);
    site.client.click(dust, UP, [0.5, 0.1, 0.5]);
    assert_eq!(sides(&site), [false; 4]);
    site.client.click(dust, UP, [0.5, 0.1, 0.5]);
    assert_eq!(sides(&site), [true; 4]);
    put(&site.game, step(stone, EAST), block::STONE);
    site.place(block::REDSTONE_WIRE, step(stone, EAST), UP, 1.0)
        .unwrap();
    assert_eq!(sides(&site), [false, false, true, true], "a line");
}

#[test]
fn note_blocks_know_their_neighbours() {
    const HARP: u8 = 0;
    const DRUM: u8 = 1;
    const BASS: u8 = 4;
    let mut site = Site::new();
    let stone = site.stone;
    let at = step(stone, UP);
    let sound = |site: &Site| value(look(&site.game, at), Property::Instrument);
    site.place(block::NOTE_BLOCK, stone, UP, 1.0).unwrap();
    assert_eq!(sound(&site), DRUM);
    site.client.dig(stone);
    assert_eq!(sound(&site), HARP);
    site.sneak(true);
    site.place(block::OAK_PLANKS, at, DOWN, 0.0).unwrap();
    assert_eq!(sound(&site), BASS);
    site.place(block::ZOMBIE_HEAD, at, UP, 1.0).unwrap();
    assert!(sound(&site) >= FIRST_HEAD);
}

#[test]
fn double_slabs_join_fences() {
    let mut site = Site::new();
    let stone = site.stone;
    let fence = step(stone, WEST);
    put(&site.game, stone, block::AIR);
    put(&site.game, fence, block::OAK_FENCE);
    let slab = Block::of(block::STONE_SLAB).with(block::STONE_SLAB, Property::Slab, 1);
    put(&site.game, stone, slab);
    let is_joined = |site: &Site| value(look(&site.game, fence), Property::East) == 0;
    assert!(!is_joined(&site));
    site.place(block::STONE_SLAB, stone, UP, 0.5).unwrap();
    assert!(is_joined(&site));
}

#[test]
fn things_fall_off_when_their_support_is_gone() {
    let mut site = Site::new();
    let stone = site.stone;
    for (thing, support, side) in [
        (block::TORCH, block::STONE, UP),
        (block::TORCH, block::STONE, SOUTH),
        (block::LADDER, block::STONE, WEST),
        (block::STONE_BUTTON, block::STONE, DOWN),
        (block::STONE_BUTTON, block::STONE, EAST),
        (block::LEVER, block::STONE, UP),
        (block::OAK_SIGN, block::STONE, NORTH),
        (block::OAK_HANGING_SIGN, block::STONE, DOWN),
        (block::WHITE_BANNER, block::STONE, SOUTH),
        (block::LANTERN, block::IRON_CHAIN, DOWN),
        (block::BELL, block::STONE, EAST),
        (block::BELL, block::STONE, DOWN),
        (block::CAKE, block::STONE, UP),
        (block::COCOA, block::JUNGLE_LOG, SOUTH),
        (block::DEAD_FIRE_CORAL_FAN, block::STONE, SOUTH),
        (block::VINE, block::STONE, SOUTH),
        (block::POINTED_DRIPSTONE, block::STONE, DOWN),
        (block::OAK_DOOR, block::STONE, UP),
    ] {
        let at = step(stone, side);
        put(&site.game, stone, support);
        put(&site.game, at, block::AIR);
        let placed = site.place(thing, stone, side, 0.4);
        assert!(placed.is_some(), "{thing} at {side}");
        // Other neighbours don't matter.
        for other in (0..6).filter(|&other| other != side ^ 1) {
            let beside = step(at, other);
            if look(&site.game, beside) == block::AIR {
                put(&site.game, beside, block::STONE);
                site.client.dig(beside);
            }
        }
        assert_eq!(Some(look(&site.game, at)), placed, "{thing} at {side}");
        site.client.dig(stone);
        assert_eq!(look(&site.game, at), block::AIR, "{thing} at {side}");
    }
    // The upper half of a door goes with the lower one.
    assert_eq!(look(&site.game, step(step(stone, UP), UP)), block::AIR);

    // Candles only need support when they are placed, and flower pots never do.
    for thing in [block::CANDLE, block::FLOWER_POT] {
        put(&site.game, stone, block::STONE);
        let placed = site.place(thing, stone, UP, 1.0);
        site.client.dig(stone);
        assert_eq!(Some(look(&site.game, step(stone, UP))), placed);
        put(&site.game, step(stone, UP), block::AIR);
    }

    // A trapdoor that opens is not firm any more.
    let trapdoor = Block::of(block::OAK_TRAPDOOR);
    let upper = trapdoor.with(trapdoor.default, Property::Half, 0);
    put(&site.game, stone, upper);
    site.sneak(true);
    assert!(site.place(block::TORCH, stone, UP, 1.0).is_some());
    site.sneak(false);
    site.client.click(stone, SOUTH, [0.5; 3]);
    assert_ne!(look(&site.game, stone), upper);
    assert_eq!(look(&site.game, step(stone, UP)), block::AIR);
}

#[test]
fn vines_cover_several_sides() {
    let mut site = Site::new();
    let (x, y, z) = site.stone;
    let (corner, east) = ((x, y, z + 1), (x + 1, y, z + 1));
    put(&site.game, east, block::STONE);
    let first = site.place(block::VINE, site.stone, SOUTH, 0.5).unwrap();
    assert_eq!(value(first, Property::North), 0);
    let both = site.place(block::VINE, east, WEST, 0.5).unwrap();
    assert_eq!(
        (value(both, Property::North), value(both, Property::East)),
        (0, 0)
    );
    assert_eq!(
        site.place(block::VINE, east, WEST, 0.5),
        None,
        "it is there already"
    );
    // One below hangs on the one above.
    let below = (corner.0, corner.1 - 1, corner.2);
    put(&site.game, below, both);
    site.client.dig(east);
    assert_eq!(look(&site.game, corner), first);
    assert_eq!(look(&site.game, below), first);
    site.client.dig(site.stone);
    assert_eq!(look(&site.game, corner), block::AIR);
    assert_eq!(look(&site.game, below), block::AIR);
}

#[test]
fn refuses_what_is_not_possible() {
    let mut site = Site::new();
    let stone = site.stone;
    let far = (stone.0 + 20, stone.1, stone.2);
    site.client.dig(far);
    site.client.dig((stone.0, 5000, stone.2));
    assert_eq!(site.place(block::STONE, far, UP, 1.0), None);
    assert_eq!(site.place(block::TORCH, stone, DOWN, 0.0), None);
    // Not into the player.
    let feet = [
        f64::from(stone.0) + 0.5,
        f64::from(stone.1) + 1.0,
        f64::from(stone.2) + 0.5,
    ];
    site.client.stand(feet, 0.0, 90.0);
    assert_eq!(site.place(block::STONE, stone, UP, 1.0), None);
    assert!(site.place(block::TORCH, stone, UP, 1.0).is_some());
    // The top and the bottom of the world.
    let top = (stone.0, 319, stone.2);
    site.client.stand([feet[0], 320.0, feet[2]], 0.0, 90.0);
    site.game
        .borrow_mut()
        .world
        .set(
            Pos {
                x: top.0,
                y: 319,
                z: top.2,
            },
            block::STONE,
        )
        .unwrap();
    assert_eq!(site.place(block::STONE, top, UP, 1.0), None);
}

#[test]
fn digging_under_water_and_plants() {
    let game = start(&Ram::new());
    let mut client = TestClient::enter(&game, "Tester_1");
    let find = |wanted: u16, depth: i32| {
        let terrain = game.borrow().world.terrain;
        let near = (0..200i32).flat_map(|x| (0..200i32).map(move |z| (x * 8, z * 8)));
        let mut columns = near.map(|(x, z)| (x, i32::from(terrain.column(x, z).ground), z));
        columns.find(|&(x, y, z)| (1..=depth).all(|i| terrain.block(x, y + i, z) == wanted))
    };
    let mut dig = |(x, y, z): At, ticks| {
        client.stand(
            [f64::from(x) + 0.5, f64::from(y) + 1.0, f64::from(z) + 0.5],
            0.0,
            90.0,
        );
        client.dig((x, y, z));
        client.wait(ticks);
        look(&game, (x, y, z))
    };
    let sea = find(block::WATER, 5).unwrap();
    assert_eq!(dig(sea, 1), block::AIR);
    // It takes a moment until the water flows in.
    assert_eq!(dig(sea, 5), block::WATER + 8);
    let meadow = find(block::SHORT_GRASS, 1).unwrap();
    assert_eq!(dig(meadow, 1), block::AIR);
    assert_eq!(look(&game, step(meadow, UP)), block::AIR);
}

#[test]
fn players_see_each_other() {
    use play::clientbound::*;
    let game = start(&Ram::new());
    let mut first = TestClient::enter(&game, "Tester_1");
    let mut second = TestClient::on(&game, "Tester_2");
    let (_, packets) = second.join();
    let count = |packets: &[Packet], id| packets.iter().filter(|p| p.0 == id).count();
    assert_eq!(
        count(&packets, PLAYER_INFO_UPDATE),
        2,
        "both are in the list"
    );
    assert_eq!(count(&packets, ADD_ENTITY), 1);
    second.collect_chunks(packets);

    let tick = |first: &mut TestClient| {
        first.now += 50;
        first.read()
    };
    let packets = tick(&mut first);
    let list = [SYSTEM_CHAT, PLAYER_INFO_UPDATE, ADD_ENTITY, SET_ENTITY_DATA];
    assert_eq!(ids(&packets), list);
    let mut entity = Reader(&packets[2].1);
    let id = entity.varint();
    assert_eq!(entity.uuid(), Some([b'2'; 16]));
    let (x, y, z) = game.borrow().spawn;
    entity.varint();
    assert_eq!(entity.f64(), Some(f64::from(x) + 0.5));

    // Small and large moves, and none.
    let at = [f64::from(x) + 1.5, f64::from(y), f64::from(z) + 0.5];
    second.stand(at, 90.0, 0.0);
    let packets = tick(&mut first);
    assert_eq!(ids(&packets), [MOVE_ENTITY_POS_ROT, ROTATE_HEAD]);
    let mut moved = Reader(&packets[0].1);
    assert_eq!((moved.varint(), moved.varint()), (id, Some(1)));
    assert_eq!(
        (moved.i16(), moved.i16(), moved.i16()),
        (Some(4096), Some(0), Some(0))
    );
    assert_eq!((moved.u8(), moved.u8()), (Some(64), Some(0)));
    assert_eq!(tick(&mut first), []);
    second.stand([at[0] + 20.0, at[1], at[2]], 90.0, 0.0);
    assert_eq!(ids(&tick(&mut first)), [ENTITY_POSITION_SYNC]);

    // The item in the hand, sneaking and waving.
    second.hold(5);
    second.write(play::serverbound::PLAYER_INPUT, |p| p.u8(0x20));
    second.write(play::serverbound::PUNCH, |_| {});
    let packets = tick(&mut first);
    assert_eq!(
        ids(&packets),
        [SWING_ANIMATION, SET_ENTITY_DATA, SET_EQUIPMENT]
    );
    let own = ids(&second.read());
    assert!(!own.contains(&SWING_ANIMATION), "not to the player itself");

    // Out of sight and back.
    second.stand([at[0] + 500.0, at[1], at[2]], 0.0, 0.0);
    assert_eq!(ids(&tick(&mut first)), [REMOVE_ENTITIES]);
    second.stand(at, 0.0, 0.0);
    assert_eq!(
        ids(&tick(&mut first)),
        [ADD_ENTITY, SET_ENTITY_DATA, SET_EQUIPMENT]
    );

    second.session.leave(&mut game.borrow_mut());
    let packets = tick(&mut first);
    assert_eq!(
        ids(&packets),
        [SYSTEM_CHAT, REMOVE_ENTITIES, PLAYER_INFO_REMOVE]
    );
    assert_eq!(game.borrow().online(), 1);
}

#[test]
fn chat_reaches_everyone() {
    let game = start(&Ram::new());
    let mut clients = [1, 2].map(|i| TestClient::enter(&game, &format!("Tester_{i}")));
    clients.iter_mut().for_each(|c| drop(c.read()));
    let long = "ü".repeat(256);
    for text in ["hello", &long] {
        clients[0].write(play::serverbound::CHAT, |p| {
            p.string(text);
            p.repeat(&[0], 16 + 1 + 1 + 3 + 1);
        });
        for client in &mut clients {
            let packets = client.read();
            assert_eq!(packets.len(), 1);
            let expected = format!("<Tester_1> {text}");
            let contents = &packets[0].1;
            assert_eq!(contents[1..3], (expected.len() as u16).to_be_bytes());
            assert_eq!(&contents[3..contents.len() - 1], expected.as_bytes());
        }
    }
    // The light shows "hello" and a space, without the name. There is no code for the rest.
    let game = &mut *game.borrow_mut();
    let letters = std::iter::from_fn(|| game.morse.next_letter());
    assert_eq!(letters.count(), "hello ".len());
}

#[test]
fn a_name_is_only_used_once_and_places_are_limited() {
    let game = start(&Ram::new());
    let mut old = TestClient::enter(&game, "Tester_1");
    let mut others = [1, 2, 3, 4].map(|i| TestClient::enter(&game, &format!("Tester_{i}")));
    old.read();
    assert!(old.closed);
    old.session.leave(&mut game.borrow_mut());
    assert_eq!(game.borrow().online(), 4);
    let mut fifth = TestClient::on(&game, "Tester_5");
    let (_, packets) = fifth.join_unchecked();
    assert_eq!(ids(&packets), [play::clientbound::DISCONNECT]);
    assert!(fifth.closed);
    others.iter_mut().for_each(|c| drop(c.read()));
    assert!(others.iter().all(|c| !c.closed));
}

#[test]
fn middle_click_picks_the_block() {
    use play::clientbound::*;
    let mut site = Site::new();
    let (x, y, z) = site.stone;
    let packed = i64::from(x) << 38 | i64::from(z) << 12 | i64::from(y);
    site.client
        .write(play::serverbound::PICK_ITEM_FROM_BLOCK, |p| {
            p.i64(packed);
            p.u8(0);
        });
    let packets = site.client.read();
    assert_eq!(ids(&packets), [SET_HELD_SLOT, CONTAINER_SET_SLOT]);
    let stone = item_for(block::STONE).unwrap();
    assert_eq!(items_in(&packets), (vec![(36, stone, 1)], Some(0)));
}

/// Many random clicks by two players must look the same to everyone, also after a restart.
#[test]
fn everyone_sees_the_same_world() {
    let mut seed = 5u32;
    let mut random = move |below: i32| {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        (seed >> 1) as i32 % below
    };
    let flash = Ram::new();
    let game = start(&flash);
    let mut clients = [1, 2].map(|i| TestClient::enter(&game, &format!("Tester_{i}")));
    let (x, y, z) = game.borrow().spawn;
    let mut built = 0;
    for round in 0..30_000 {
        // The second client is often slow, and misses news.
        let who = random(2) as usize;
        let (dx, dy, dz) = (random(12) - 6, random(8) - 4, random(12) - 6);
        let at = (x + dx, y + dy, z + dz);
        let client = &mut clients[who];
        if random(50) == 0 {
            let place = [dx, dy, dz].map(f64::from);
            let place = [
                f64::from(x) + place[0],
                f64::from(y) + place[1],
                f64::from(z) + place[2],
            ];
            client.stand(place, random(720) as f32 - 360.0, random(180) as f32 - 90.0);
        }
        if random(3) == 0 {
            client.dig(at);
        } else {
            client.hold(random(ITEMS.len() as i32 + 5));
            let cursor = [0; 3].map(|_| random(100) as f32 / 100.0);
            client.click(at, random(6), cursor);
            built += 1;
        }
        clients[0].read();
        if round % 500 == 0 {
            clients[1].now += 50;
            let packets = clients[1].read();
            clients[1].collect_chunks(packets);
        }
    }
    const BUTTONS_ARE_OUT: u32 = 35;
    let news = clients[1].wait(BUTTONS_ARE_OUT);
    clients[1].collect_chunks(news);
    let news = clients[0].read();
    clients[0].collect_chunks(news);
    let third = TestClient::enter(&game, "Tester_3");
    let changed = third.changes.len();
    println!("{built} clicks left {changed} changed blocks");
    assert!(changed > 500);
    for (&at, &state) in &third.changes {
        assert_eq!(look(&game, at), state, "{at:?}");
    }
    let terrain = game.borrow().world.terrain;
    for client in &clients {
        for (&(x, y, z), &state) in &client.changes {
            let expected = third.changes.get(&(x, y, z)).copied();
            assert_eq!(state, expected.unwrap_or_else(|| terrain.block(x, y, z)));
        }
        assert!(
            third
                .changes
                .keys()
                .all(|at| client.changes.contains_key(at))
        );
    }
    let again = start(&flash);
    let after_restart = TestClient::enter(&again, "Tester_1");
    assert_eq!(after_restart.changes.len(), changed);
    assert!(
        after_restart.changes == third.changes,
        "the restart lost changes"
    );
}

/// More changes in one section than fit into one packet.
#[test]
fn large_buildings_arrive_completely() {
    let game = start(&Ram::new());
    {
        let mut game = game.borrow_mut();
        for i in 0..9000 {
            let (x, y, z) = (i % 16, 100 + i / 256, i / 16 % 16);
            game.world.set(Pos { x, y, z }, block::OAK_PLANKS).unwrap();
            game.world
                .set(Pos { x, y, z }, block::STONE + (i % 7) as u16)
                .unwrap();
        }
    }
    let client = TestClient::enter(&game, "Tester_1");
    assert_eq!(client.changes.len(), 9000);
    for (&(x, y, z), &state) in &client.changes {
        let i = (y - 100) * 256 + z * 16 + x;
        assert_eq!(state, block::STONE + (i % 7) as u16);
    }
    println!("{} bytes for the join", client.bytes);
}

#[test]
fn ores_appear_next_to_dug_blocks() {
    let game = start(&Ram::new());
    let terrain = game.borrow().world.terrain;
    let mut client = TestClient::enter(&game, "Tester_1");
    let (x, y, z) = game.borrow().spawn;
    // A block that a player placed must stay what it is, even where an ore could be.
    let near = (0..10_000).map(|i| (x + i % 10, y - 6 - i / 100, z + i / 10 % 10));
    let mut near = near.filter(|&(x, y, z)| terrain.ore(x, y, z).is_some());
    let own = near.next().unwrap();
    game.borrow_mut()
        .world
        .set(
            Pos {
                x: own.0,
                y: own.1,
                z: own.2,
            },
            block::STONE,
        )
        .unwrap();

    for depth in 1..=(y - 1 + 64) {
        let at = [
            f64::from(x) + 0.5,
            f64::from(y - depth) + 1.0,
            f64::from(z) + 0.5,
        ];
        client.stand(at, 0.0, 90.0);
        client.dig((x, y - depth, z));
        client.read();
    }
    // The bottom of the shaft is bedrock, which is not protected in creative mode.
    assert_eq!(look(&game, (x, -63, z)), block::AIR);
    let mut ores = 0;
    for (&at, &state) in &client.changes {
        if at.0 == x && at.2 == z {
            assert_eq!(state, block::AIR);
        } else {
            assert_eq!(Some(state), terrain.ore(at.0, at.1, at.2));
            ores += 1;
        }
    }
    assert!(ores > 2, "{ores}");
    for face in [NORTH, SOUTH, WEST, EAST] {
        for y in -63..y - 5 {
            let at = step((x, y, z), face);
            assert_eq!(
                client.changes.get(&at).copied(),
                terrain.ore(at.0, at.1, at.2)
            );
        }
    }
    client.stand(
        [f64::from(own.0), f64::from(own.1) + 1.0, f64::from(own.2)],
        0.0,
        0.0,
    );
    client.dig(step(own, UP));
    client.read();
    assert_eq!(look(&game, own), block::STONE);
}

#[test]
fn ores_are_as_common_as_they_should_be() {
    let terrain = mc_core::terrain::Terrain::new(1);
    let mut counts = std::collections::BTreeMap::new();
    for y in -64..176 {
        for (x, z) in (0..256 * 256).map(|i| (i % 256 - 100, i / 256 - 100)) {
            if let Some(ore) = terrain.ore(x, y, z) {
                *counts.entry((y >> 4, ore)).or_insert(0) += 1;
            }
        }
    }
    for level in -4..11 {
        let mut line = format!("{:4}:", level * 16);
        for (&(_, ore), &count) in counts.range((level, 0)..(level + 1, 0)) {
            let share = f64::from(count) / f64::from(256 * 256 * 16) * 100.0;
            line += &format!(" {ore} {share:.2}%");
            assert!(share < 2.0);
        }
        println!("{line}");
    }
    let diamonds = |level| counts.get(&(level, block::DEEPSLATE_DIAMOND_ORE));
    assert!(diamonds(-4) > diamonds(-2));
    assert_eq!(counts.get(&(2, block::DIAMOND_ORE)), None);
}

#[test]
fn players_appear_on_top_of_a_built_over_spawn_point() {
    let game = start(&Ram::new());
    let (x, y, z) = game.borrow().spawn;
    for height in [0, 1, 3, 4, 5] {
        let mut game = game.borrow_mut();
        game.world
            .set(
                Pos {
                    x,
                    y: y + height,
                    z,
                },
                block::STONE,
            )
            .unwrap();
    }
    let _client = TestClient::enter(&game, "Tester_1");
    let at = game.borrow().players[0].as_ref().unwrap().at;
    assert_eq!(at[1], f64::from(y + 6));
}

/// All the blocks in packets with several changes, in the order of the packets.
fn changes_in(packets: &[Packet]) -> Vec<(At, u16)> {
    let mut changes = Vec::new();
    for (_, contents) in packets
        .iter()
        .filter(|p| p.0 == play::clientbound::SECTION_BLOCKS_UPDATE)
    {
        let mut p = Reader(contents);
        let section = p.i64().unwrap();
        let (x, z) = ((section >> 42) as i32, (section << 22 >> 42) as i32);
        let y = (section << 44 >> 44) as i32;
        for _ in 0..p.varint().unwrap() {
            let block = p.varint().unwrap() as u32;
            let part = |shift: u32| (block >> shift & 15) as i32;
            let at = (x * 16 + part(8), y * 16 + part(0), z * 16 + part(4));
            changes.push((at, (block >> 12) as u16));
        }
    }
    changes
}

/// Changes that come right after their chunk don't affect the light yet.
#[test]
fn changes_come_again_for_the_light() {
    const PLENTY: u64 = 4_000;
    let game = start(&Ram::new());
    let set = |(x, y, z), state| game.borrow_mut().world.set(Pos { x, y, z }, state).unwrap();
    set((3, 100, 3), block::GLOWSTONE);
    set((4, 100, 3), block::STONE);
    let far = (-9 * 16, 100, 3);
    set(far, block::TORCH);

    let mut client = TestClient::on(&game, "Tester_1");
    let (_, first) = client.join();
    client.collect_chunks(first);
    client.now += 1_000;
    assert_eq!(changes_in(&client.read()), [], "too early");
    client.now += 1_000;
    // Every block turns into two others first, and ends as what it is.
    let detour = |at, state| [block::GLOWSTONE, block::STONE, state].map(|state| (at, state));
    let mut found = changes_in(&client.read());
    found.sort_by_key(|&(at, _)| at);
    let mut expected = detour((3, 100, 3), block::GLOWSTONE).to_vec();
    expected.extend(detour((4, 100, 3), block::STONE));
    assert_eq!(found, expected);
    client.now += PLENTY;
    assert_eq!(changes_in(&client.read()), [], "once is enough");

    // A chunk at the edge has to wait until its neighbours are there.
    client.move_to(-8.0, 8.0);
    let packets = client.read();
    assert_eq!(changes_in(&packets), [(far, block::TORCH)]);
    client.collect_chunks(packets);
    for _ in 0..3 {
        client.now += PLENTY;
        assert!(!changes_in(&client.read()).iter().any(|c| c.0 == far));
    }
    client.move_to(-24.0, 8.0);
    let packets = client.read();
    client.collect_chunks(packets);
    let mut found = Vec::new();
    for _ in 0..3 {
        client.now += PLENTY;
        found.extend(changes_in(&client.read()));
    }
    found.retain(|c| c.0 == far);
    assert_eq!(found, detour(far, block::TORCH));
}

/// Joins, and returns where the server puts the player: coordinates, direction, and flying.
fn join_place(game: &SharedGame, name: &str) -> (TestClient, [f64; 3], [f32; 2], bool) {
    use play::clientbound::{PLAYER_ABILITIES, PLAYER_POSITION, SET_CHUNK_CACHE_CENTER};
    let mut client = TestClient::on(game, name);
    let (_, packets) = client.join();
    let find = |id| packets.iter().find(|p| p.0 == id).map(|p| Reader(&p.1));
    let mut p = find(PLAYER_POSITION).unwrap();
    p.varint().unwrap();
    let mut coordinates = || [(); 3].map(|()| p.f64().unwrap());
    let (at, _speed) = (coordinates(), coordinates());
    let look = [p.f32().unwrap(), p.f32().unwrap()];
    let flying = find(PLAYER_ABILITIES).map(|mut p| p.u8().unwrap());
    assert!(matches!(flying, None | Some(15)));
    let mut center = find(SET_CHUNK_CACHE_CENTER).unwrap();
    let chunk = |c: f64| Some(c.div_euclid(16.0) as i32);
    assert_eq!(
        [center.varint(), center.varint()],
        [chunk(at[0]), chunk(at[2])]
    );
    client.collect_chunks(packets);
    (client, at, look, flying.is_some())
}

#[test]
fn players_continue_where_they_were() {
    const FLY: i32 = play::serverbound::PLAYER_ABILITIES;
    let flash = Ram::new();
    let game = start(&flash);
    let (mut client, spawn, look, flying) = join_place(&game, "Tester_1");
    assert_eq!((look, flying), ([0.0; 2], false));
    // Exactly at a wall, far away. The direction is only roughly the same.
    let place = [-123_456.300_000_011_92, 71.9375, 0.1 + 0.2];
    client.stand(place, -765.0, 30.0);
    client.write(FLY, |p| p.u8(2));
    client.session.leave(&mut game.borrow_mut());

    let check = |game, expected, expected_flying| {
        let (client, at, [yaw, pitch], flying) = join_place(game, "Tester_1");
        assert_eq!((at, flying), (expected, expected_flying));
        assert!((yaw - 315.0).abs() < 1.5 && (pitch - 30.0).abs() < 1.5);
        client
    };
    let mut client = check(&game, place, true);
    assert_eq!(join_place(&game, "Tester_2").1, spawn, "someone else");

    // An old connection is still there when the same person comes back.
    let next = [f64::from(1 << 24) + 0.7, 319.0, -1.0e-9];
    client.stand(next, -765.0, 30.0);
    client.write(FLY, |p| p.u8(0));
    let mut client = check(&game, next, false);

    // The power goes out, so nobody leaves. The place from a moment ago is still known.
    let last = [0.5, 100.0, 0.5];
    client.stand(last, -765.0, 30.0);
    (0..64).for_each(|_| game.borrow_mut().tidy_up().unwrap());
    let game = start(&flash);
    let mut client = check(&game, last, false);

    client.stand([0.5, -90.0, 0.5], 0.0, 0.0);
    client.session.leave(&mut game.borrow_mut());
    assert_eq!(
        join_place(&game, "Tester_1").1,
        spawn,
        "fell out of the world"
    );
}

/// What a client has in its slots and hand after these packets, as far as they say.
fn items_in(packets: &[Packet]) -> (Vec<(i32, i32, i32)>, Option<i32>) {
    use play::clientbound::{CONTAINER_SET_SLOT, SET_HELD_SLOT};
    let slots = packets.iter().filter(|p| p.0 == CONTAINER_SET_SLOT);
    let slots = slots.map(|(_, contents)| {
        let mut p = Reader(contents);
        assert_eq!(p.varint(), Some(0), "the inventory");
        p.varint().unwrap(); // the number of the update
        let (slot, count) = (p.i16().unwrap().into(), p.varint().unwrap());
        let item = if count > 0 { p.varint().unwrap() } else { 0 };
        assert_eq!(p.0, if count > 0 { &[0, 0][..] } else { &[] });
        (slot, item, count)
    });
    let selected = packets.iter().rfind(|p| p.0 == SET_HELD_SLOT);
    let selected = selected.map(|p| Reader(&p.1).varint().unwrap());
    (slots.collect(), selected)
}

#[test]
fn players_keep_their_items() {
    use play::serverbound::*;
    const TORCH: i32 = 395;
    const SWAP_HANDS: i32 = 7;
    const DROP_ALL: i32 = 4;
    const DROP_ONE: i32 = 5;
    let flash = Ram::new();
    let game = start(&flash);
    let (mut client, _, _, _) = join_place(&game, "Tester_1");
    let put = |client: &mut TestClient, slot, item, count| {
        client.write(SET_CREATIVE_MODE_SLOT, |p| {
            p.i16(slot);
            p.varint(count);
            if count > 0 {
                p.varint(item);
                p.put(&[0, 0]);
            }
        });
    };
    let act = |client: &mut TestClient, action| {
        client.write(PLAYER_ACTION, |p| {
            p.varint(action);
            p.i64(0);
            p.u8(0);
            p.varint(0);
        });
    };
    put(&mut client, 36, 1, 64);
    put(&mut client, 38, TORCH, 64);
    put(&mut client, 44, 5, 3);
    put(&mut client, 45, 7, 1);
    put(&mut client, 9, 8, 200); // more than possible
    put(&mut client, 35, 9, 2);
    put(&mut client, 5, 10, 1); // the head
    put(&mut client, 8, 11, 1); // the feet
    // None of these exist.
    for (slot, item) in [(0, 1), (4, 1), (46, 1)] {
        put(&mut client, slot, item, 1);
    }
    for (slot, item) in [(37, 1658), (39, -1), (40, i32::MAX), (41, 65_537)] {
        put(&mut client, slot, item, 1);
    }
    client.write(SET_CARRIED_ITEM, |p| p.i16(2));
    assert_eq!(
        items_in(&client.read()),
        (vec![], None),
        "it knows all that"
    );
    client.session.leave(&mut game.borrow_mut());

    let everything = |torches, other| {
        let mut slots = vec![(5, 10, 1), (8, 11, 1), (9, 8, 64), (35, 9, 2), (36, 1, 64)];
        slots.push((38, TORCH, torches));
        slots.extend([(44, 5, 3), other]);
        (slots, Some(2))
    };
    let rejoin = |game: &SharedGame| {
        let mut client = TestClient::on(game, "Tester_1");
        let (_, packets) = client.join();
        let found = items_in(&packets);
        client.collect_chunks(packets);
        (client, found)
    };
    let game = start(&flash);
    let (mut client, found) = rejoin(&game);
    assert_eq!(found, everything(64, (45, 7, 1)));

    // The server knows what is in the hands, without hearing about it again.
    let (x, y, z) = game.borrow().spawn;
    let floor = (x + 2, y + 5, z);
    let set = |state| {
        game.borrow_mut().world.set(
            Pos {
                x: floor.0,
                y: floor.1,
                z: floor.2,
            },
            state,
        )
    };
    set(block::STONE).unwrap();
    client.click(floor, UP, [0.5, 1.0, 0.5]);
    client.read();
    assert_eq!(look(&game, step(floor, UP)), block::TORCH);

    // Swapping hands is up to the server, and dropping something to the client.
    act(&mut client, SWAP_HANDS);
    let (slots, _) = items_in(&client.read());
    assert_eq!(slots, [(38, 7, 1), (45, TORCH, 64)]);
    act(&mut client, SWAP_HANDS);
    client.read();
    act(&mut client, DROP_ONE);
    assert_eq!(items_in(&client.read()), (vec![], None));
    // The power goes out.
    (0..64).for_each(|_| game.borrow_mut().tidy_up().unwrap());
    let game = start(&flash);
    let (mut client, found) = rejoin(&game);
    assert_eq!(found, everything(63, (45, 7, 1)));

    act(&mut client, DROP_ALL);
    act(&mut client, DROP_ONE); // nothing left
    put(&mut client, 45, 0, 0);
    client.write(SET_CARRIED_ITEM, |p| p.i16(0));
    client.session.leave(&mut game.borrow_mut());
    let (slots, selected) = rejoin(&game).1;
    assert_eq!(slots.len(), 6);
    assert!(!slots.iter().any(|s| s.0 == 38 || s.0 == 45));
    assert_eq!(selected, None, "the first place is the usual one");
}

/// Scaffolding in a box above a stone floor, and what the original's rules make of it.
struct Scaffold {
    corner: At,
    size: At,
}

impl Scaffold {
    fn places(&self) -> impl Iterator<Item = At> + use<> {
        let ((x, y, z), (sx, sy, sz)) = (self.corner, self.size);
        let across = move |y| (0..sx).flat_map(move |i| (0..sz).map(move |j| (x + i, y, z + j)));
        (0..sy).flat_map(move |i| across(y + i))
    }

    /// The distance of every piece from its support, starting from nothing. 7 is too far.
    fn distances(&self, game: &SharedGame) -> HashMap<At, u8> {
        let is_piece = |at| Block::of(look(game, at)).default == block::SCAFFOLDING;
        let pieces: Vec<At> = self.places().filter(|&at| is_piece(at)).collect();
        let mut distances: HashMap<At, u8> = pieces.iter().map(|&at| (at, 7)).collect();
        // From below to above, and in each layer at most six steps to the side.
        for layer in pieces.chunk_by(|a, b| a.1 == b.1) {
            for &at in layer {
                let below = step(at, DOWN);
                let stands = look(game, below) == block::STONE;
                let below = distances.get(&below).copied();
                distances.insert(at, below.unwrap_or(if stands { 0 } else { 7 }));
            }
            for _ in 0..6 {
                for &at in layer {
                    let beside = [NORTH, EAST, SOUTH, WEST].map(|side| step(at, side));
                    let beside = beside.iter().filter_map(|at| distances.get(at));
                    let nearest = beside.min().map_or(7, |distance| distance + 1);
                    let distance = distances.get_mut(&at).unwrap();
                    *distance = nearest.min(*distance);
                }
            }
        }
        distances
    }

    /// Puts it up from what is wanted, without the pieces that would break.
    fn build(&self, game: &SharedGame, wanted: impl Fn(At) -> bool) {
        let (x, y, z) = self.corner;
        let block = Block::of(block::SCAFFOLDING);
        for at in self.places() {
            if at.1 == y {
                put(game, (at.0, y - 1, at.2), block::STONE);
            }
            if wanted((at.0 - x, at.1 - y, at.2 - z)) {
                put(game, at, block.default);
            }
        }
        let distances = self.distances(game);
        for (&at, &distance) in &distances {
            let is_bottom = distance > 0 && !distances.contains_key(&step(at, DOWN));
            let state = block.with(block.default, Property::Distance, distance);
            let state = block.with(state, Property::Bottom, u8::from(!is_bottom));
            put(game, at, if distance < 7 { state } else { block::AIR });
        }
    }

    /// How many pieces there are, how many of them should have broken, and how many have a wrong
    /// distance.
    fn check(&self, game: &SharedGame) -> (usize, usize, usize) {
        let distances = self.distances(game);
        let is_wrong = |at| value(look(game, at), Property::Distance) != distances[&at];
        let floating = distances
            .values()
            .filter(|&&distance| distance == 7)
            .count();
        let wrong = distances.keys().filter(|&&at| is_wrong(at)).count();
        (distances.len(), floating, wrong)
    }
}

/// Digs a piece of scaffolding from next to it.
fn dig_piece(site: &mut Site, at: At) {
    let [x, y, z] = [at.0, at.1, at.2].map(f64::from);
    site.client.stand([x + 0.5, y, z + 2.5], 180.0, 0.0);
    site.client.dig(at);
    site.client.read();
}

#[test]
fn big_scaffolding_breaks_completely() {
    let diamond = |x: i32, z: i32| (x - 6).abs() + (z - 6).abs() <= 6;
    let is_middle = |x: i32, z: i32| (x, z) == (6, 6);
    let are_beside = |x: i32, z: i32| (4..8).contains(&x) && (4..8).contains(&z);
    type Shape<'a> = (&'a str, usize, &'a dyn Fn(At) -> bool);
    let shapes: [Shape; 4] = [
        ("a tower", 12, &|(x, _, z)| is_middle(x, z)),
        ("a platform", 96, &|(x, y, z)| {
            is_middle(x, z) || y == 5 && diamond(x, z)
        }),
        ("many platforms", 852, &|(x, y, z)| {
            is_middle(x, z) || y > 1 && diamond(x, z)
        }),
        ("towers side by side", 144, &|(x, y, z)| {
            are_beside(x, z) && y < 9
        }),
    ];
    for (name, size, shape) in shapes {
        let mut site = Site::new();
        let (x, y, z) = site.stone;
        let scaffold = Scaffold {
            corner: (x - 6, y + 1, z - 12),
            size: (13, 12, 13),
        };
        scaffold.build(&site.game, shape);
        assert_eq!(scaffold.check(&site.game), (size, 0, 0), "{name}");
        let bottom = scaffold.places().take(13 * 13);
        for at in bottom {
            if look(&site.game, at) != block::AIR {
                dig_piece(&mut site, at);
            }
        }
        site.client.wait(100);
        assert_eq!(scaffold.check(&site.game), (0, 0, 0), "{name}");
    }
}

#[test]
fn only_scaffolding_with_support_stays() {
    let mut random = Random::new(7);
    let mut broken = 0;
    for round in 0..40 {
        let mut site = Site::new();
        let (x, y, z) = site.stone;
        let scaffold = Scaffold {
            corner: (x - 10, y + 1, z - 10),
            size: (20, 6, 20),
        };
        let columns: Vec<u32> = (0..400).map(|_| random.below(100)).collect();
        let layers: Vec<u32> = (0..6).map(|_| random.below(100)).collect();
        let holes: Vec<u32> = (0..2400).map(|_| random.below(100)).collect();
        scaffold.build(&site.game, |(x, y, z)| {
            let is_column = columns[(20 * x + z) as usize] < 4;
            let hole = holes[(400 * y + 20 * x + z) as usize];
            is_column || hole < layers[y as usize]
        });
        // Most pieces that stand on the ground, and some others.
        for (i, at) in scaffold.places().enumerate() {
            let chance = if i < 400 { 90 } else { 2 };
            let is_piece = Block::of(look(&site.game, at)).default == block::SCAFFOLDING;
            if is_piece && random.below(100) < chance {
                dig_piece(&mut site, at);
            }
        }
        let before = scaffold.check(&site.game);
        site.client.wait(200);
        let (left, floating, wrong) = scaffold.check(&site.game);
        assert_eq!((floating, wrong), (0, 0), "round {round}, {left} left");
        broken += before.0 - left;
    }
    println!("{broken} pieces broke after the last one was dug away");
    assert!(broken > 1000);
}

#[test]
fn everything_on_scaffolding_comes_down_with_it() {
    let mut site = Site::new();
    let (x, y, z) = site.stone;
    let scaffold = Scaffold {
        corner: (x - 6, y + 1, z - 12),
        size: (13, 7, 13),
    };
    let is_in_reach = |x: i32, z: i32| (x - 6).abs() + (z - 6).abs() <= 6;
    scaffold.build(&site.game, |(x, y, z)| {
        (x, z) == (6, 6) && y < 5 || y == 4 && is_in_reach(x, z)
    });
    let (cx, cy, cz) = scaffold.corner;
    let platform = (0..13).flat_map(|i| (0..13).map(move |j| (i, j)));
    let platform: Vec<At> = platform
        .filter(|&(i, j)| is_in_reach(i, j))
        .map(|(i, j)| (cx + i, cy + 4, cz + j))
        .collect();
    let lantern = Block::of(block::LANTERN);
    let lantern = lantern.with(lantern.default, Property::Hanging, 0);
    for (i, &at) in platform.iter().enumerate() {
        match i % 8 {
            0 => put(&site.game, step(at, UP), block::TORCH),
            _ => put(&site.game, step(at, UP), block::SAND),
        }
        if i % 8 == 4 && at.0 != cx + 6 {
            put(&site.game, step(at, DOWN), lantern);
        }
    }
    let pieces = scaffold.check(&site.game).0;
    site.client.command("gamemode survival");
    dig_piece(&mut site, scaffold.places().nth(6 * 13 + 6).unwrap());
    site.client.wait(1);
    let digs = site.client.wait(200);
    assert!(!digs.is_empty());
    assert_eq!(scaffold.check(&site.game), (0, 0, 0));
    let mut sand = 0;
    for (i, &at) in platform.iter().enumerate() {
        assert_eq!(look(&site.game, step(at, DOWN)), block::AIR, "a lantern");
        assert_eq!(look(&site.game, step(at, UP)), block::AIR);
        let ground = look(&site.game, (at.0, cy, at.2));
        assert!(ground == block::SAND || i % 8 == 0 && ground == block::AIR);
        sand += usize::from(ground == block::SAND);
    }
    assert_eq!(sand, platform.len() - platform.len().div_ceil(8));
    // The player may have picked up some of it.
    let game = site.game.borrow();
    let count = |stack: Stack| match stack.item == item::SCAFFOLDING {
        true => usize::from(stack.count),
        false => 0,
    };
    let lying = game.pile.items().iter().flatten();
    let lying: usize = lying.map(|loose| count(loose.stack)).sum();
    let player = game.players[0].as_ref().unwrap();
    let carried: usize = (0..46).map(|i| count(player.inventory.get(i))).sum();
    assert_eq!(lying + carried, pieces);
}

#[test]
fn the_world_remembers_the_right_blocks() {
    let game = start(&Ram::new());
    let world = &mut game.borrow_mut().world;
    let (x, y, z) = world.terrain.spawn();
    let mut random = Random::new(3);
    let mut changed = HashMap::new();
    let mut corner = [x, y, z];
    for round in 0..60_000 {
        if round % 500 == 0 {
            // Near the ground, and at the borders of chunks.
            corner = [x, y, z].map(|c| c + random.below(40) as i32 - 20);
        }
        let mut near = |c: i32| c + random.below(11) as i32;
        let at = Pos {
            x: near(corner[0]),
            y: near(corner[1]),
            z: near(corner[2]),
        };
        match random.below(40) {
            0..4 => {
                let state = [block::AIR, block::STONE, block::SAND][random.below(3) as usize];
                world.set(at, state).unwrap();
                changed.insert((at.x, at.y, at.z), state);
            }
            4 => {
                let mut grid = Grid::new(at, [5, 3, 4]);
                for i in 0..random.below(20) as i32 {
                    let at = Pos {
                        x: at.x + i % 5,
                        y: at.y + i % 3,
                        z: at.z + i % 4,
                    };
                    grid.set(at, 1);
                    changed.insert((at.x, at.y, at.z), block::DIRT);
                }
                world.fill(&grid, &[block::DIRT]).unwrap();
            }
            _ => {
                let generated = world.terrain.block(at.x, at.y, at.z);
                let expected = changed.get(&(at.x, at.y, at.z)).unwrap_or(&generated);
                assert_eq!(world.block(at), *expected, "{at:?} in round {round}");
            }
        }
    }
    let top = Pos { x, y: 319, z };
    assert_eq!(world.block(top), block::AIR);
    assert_eq!(world.block(Pos { y: -64, ..top }), block::BEDROCK);
    assert_eq!(world.block(Pos { y: 320, ..top }), block::AIR);
    assert_eq!(world.block(Pos { y: -65, ..top }), block::AIR);
}
