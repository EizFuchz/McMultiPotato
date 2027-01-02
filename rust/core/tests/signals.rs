//! Signals: levers, buttons, pressure plates and targets, and what they do to others.

mod common;

use common::{
    client::{Packet, TestClient},
    site::{At, Site, above, look, put},
};
use mc_core::{
    blocks::{Block, Direction, Property, TRUE},
    bytes::Reader,
    containers::Kind,
    generated::ids::{block::*, item, packet::play::clientbound, registry::*},
    inventory::Stack,
    loose::Loose,
    shots::{self, Shot},
    walking::Spot,
};

const UP: i32 = 1;
const MIDDLE: [f32; 3] = [0.5; 3];
const HAND: usize = 36;
/// How long it takes until everything has noticed a change.
const NOTICED: u32 = 2;

fn listener(site: &Site) -> TestClient {
    let mut other = TestClient::enter(&site.game, "Tester_2");
    other.stand(above(site.beside(-3, 0, 3)), 180.0, 0.0);
    other.read();
    other
}

fn sounds(packets: &[Packet]) -> Vec<i32> {
    let sounds = packets.iter().filter(|p| p.0 == clientbound::SOUND);
    sounds
        .map(|(_, contents)| Reader(contents).varint().unwrap() - 1)
        .collect()
}

fn is(site: &Site, at: At, property: Property) -> bool {
    let state = look(&site.game, at);
    Block::of(state).get(state, property).unwrap() == TRUE
}

/// Puts a closed door somewhere.
fn hang(site: &Site, at: At, door: u16) {
    let block = Block::of(door);
    put(&site.game, at, block.with(door, Property::Tall, 1));
    let upper = (at.0, at.1 + 1, at.2);
    put(&site.game, upper, block.with(door, Property::Tall, 0));
}

fn both_open(site: &Site, at: At) -> [bool; 2] {
    [at, (at.0, at.1 + 1, at.2)].map(|at| is(site, at, Property::Open))
}

/// Lets a fast arrow fly east to a block. Nobody has shot it.
fn shoot_at(site: &Site, (x, y, z): At) {
    let from = [f64::from(x) - 2.0, f64::from(y) + 0.4, f64::from(z) + 0.5];
    let shot = Shot::new(shots::Kind::Arrow, 0, Spot::new(from), [1.5, 0.0, 0.0]);
    site.game.borrow_mut().shoot(shot);
}

#[test]
fn levers_open_what_has_no_handle() {
    let mut site = Site::new();
    let mut other = listener(&site);
    let lever = site.beside(1, 1, 0);
    let flat = Block::of(LEVER).with(LEVER, Property::Face, 0);
    put(&site.game, lever, flat);
    let (door, hatch) = (site.beside(2, 1, 0), site.beside(1, 1, 1));
    hang(&site, door, IRON_DOOR);
    put(&site.game, hatch, IRON_TRAPDOOR);
    let gate = site.beside(1, 1, -1);
    put(&site.game, gate, OAK_FENCE_GATE);

    site.client.click(door, UP, MIDDLE);
    site.client.wait(NOTICED);
    assert_eq!(both_open(&site, door), [false; 2], "not by hand");
    other.read();

    for is_on in [true, false, true] {
        site.client.click(lever, UP, MIDDLE);
        let own = site.client.wait(NOTICED);
        assert_eq!(is(&site, lever, Property::Powered), is_on);
        assert_eq!(both_open(&site, door), [is_on; 2]);
        assert_eq!(is(&site, hatch, Property::Open), is_on);
        assert_eq!(is(&site, gate, Property::Open), is_on);
        let heard = sounds(&other.read());
        let sound = [SOUND_IRON_DOOR_CLOSE, SOUND_IRON_DOOR_OPEN][usize::from(is_on)];
        for heard in [&heard, &sounds(&own)] {
            assert_eq!(heard.iter().filter(|&&s| s == sound).count(), 1, "once");
            assert!(heard.contains(&SOUND_LEVER_CLICK));
            assert_eq!(heard.len(), 4);
        }
        for at in [door, (door.0, door.1 + 1, door.2), hatch, gate] {
            assert_eq!(other.changes.get(&at), Some(&look(&site.game, at)));
        }
    }

    // It closes when the lever is gone.
    site.dig(lever, 0.75);
    site.client.wait(NOTICED);
    assert_eq!(both_open(&site, door), [false; 2]);
    assert!(!is(&site, gate, Property::Open));
}

#[test]
fn signals_go_through_one_block() {
    let mut site = Site::new();
    let wall = site.beside(2, 1, 0);
    put(&site.game, wall, STONE);
    // The lever hangs on the west side of the wall.
    let lever = site.beside(1, 1, 0);
    let west = Block::of(LEVER).with_facing(LEVER, Direction::West);
    put(&site.game, lever, west);
    let lamps = [(3, 1, 0), (2, 2, 0), (2, 1, 1)].map(|(x, y, z)| site.beside(x, y, z));
    let far = site.beside(4, 1, 0);
    for lamp in lamps.into_iter().chain([far]) {
        put(&site.game, lamp, REDSTONE_LAMP);
    }
    site.client.click(lever, UP, MIDDLE);
    site.client.wait(NOTICED);
    assert!(lamps.iter().all(|&at| is(&site, at, Property::Lit)));
    assert!(!is(&site, far, Property::Lit));

    // Glass doesn't let it through.
    site.client.click(lever, UP, MIDDLE);
    site.client.wait(10);
    put(&site.game, wall, GLASS);
    site.client.click(lever, UP, MIDDLE);
    site.client.wait(10);
    assert!(lamps.iter().all(|&at| !is(&site, at, Property::Lit)));
}

#[test]
fn lamps_go_out_later() {
    let mut site = Site::new();
    let (lever, lamp, bulb) = (
        site.beside(1, 1, 0),
        site.beside(2, 1, 0),
        site.beside(1, 1, 1),
    );
    put(
        &site.game,
        lever,
        Block::of(LEVER).with(LEVER, Property::Face, 0),
    );
    put(&site.game, lamp, REDSTONE_LAMP);
    put(&site.game, bulb, COPPER_BULB);
    site.client.read();
    for (is_on, is_lit) in [(true, true), (false, true), (true, false), (false, false)] {
        site.client.click(lever, UP, MIDDLE);
        let heard = sounds(&site.client.wait(NOTICED));
        assert!(is(&site, lamp, Property::Lit), "at once, or still");
        site.client.wait(5);
        assert_eq!(is(&site, lamp, Property::Lit), is_on);
        assert_eq!(is(&site, bulb, Property::Powered), is_on);
        assert_eq!(
            is(&site, bulb, Property::Lit),
            is_lit,
            "only every other time"
        );
        let sound = match is_lit {
            true => SOUND_COPPER_BULB_TURN_ON,
            false => SOUND_COPPER_BULB_TURN_OFF,
        };
        assert_eq!(heard.contains(&sound), is_on);
    }
}

#[test]
fn buttons_open_doors_for_a_moment() {
    let mut site = Site::new();
    let (button, door) = (site.beside(1, 1, 0), site.beside(2, 1, 0));
    let flat = |button| Block::of(button).with(button, Property::Face, 0);
    hang(&site, door, IRON_DOOR);
    for (kind, ticks) in [(STONE_BUTTON, 20), (OAK_BUTTON, 30)] {
        put(&site.game, button, flat(kind));
        site.client.click(button, UP, MIDDLE);
        site.client.wait(ticks - 1);
        assert_eq!(both_open(&site, door), [true; 2]);
        site.client.wait(1 + NOTICED);
        assert_eq!(both_open(&site, door), [false; 2]);
    }

    // Nobody can shut a door for good that a signal opens again.
    site.client.click(button, UP, MIDDLE);
    site.client.wait(3);
    put(&site.game, button, AIR);
    site.client.wait(40);
    let lit = site.beside(3, 1, 0);
    put(&site.game, lit, STONE);
    site.give(HAND, item::REDSTONE_BLOCK, 1);
    site.client.click(lit, UP, MIDDLE);
    site.client.wait(NOTICED);
    assert_eq!(look(&site.game, (lit.0, lit.1 + 1, lit.2)), REDSTONE_BLOCK);
    assert_eq!(both_open(&site, door), [true; 2], "beside the upper half");
}

#[test]
fn pressure_plates_feel_who_stands_on_them() {
    let mut site = Site::new();
    let mut other = listener(&site);
    let (plate, door) = (site.beside(2, 1, 0), site.beside(3, 1, 0));
    hang(&site, door, OAK_DOOR);
    for (kind, stays) in [
        (OAK_PRESSURE_PLATE, 20),
        (STONE_PRESSURE_PLATE, 20),
        (LIGHT_WEIGHTED_PRESSURE_PLATE, 10),
    ] {
        put(&site.game, plate, kind);
        site.client.stand(above(site.beside(0, 0, 0)), 0.0, 0.0);
        site.client.wait(30);
        other.read();
        assert_eq!(both_open(&site, door), [false; 2]);

        site.client.stand(above(site.beside(2, 0, 0)), 0.0, 0.0);
        site.client.wait(NOTICED);
        assert_eq!(both_open(&site, door), [true; 2], "{kind}");
        let heard = sounds(&other.read());
        assert!(heard.contains(&SOUND_WOODEN_DOOR_OPEN));
        let clicks = heard.contains(&SOUND_WOODEN_PRESSURE_PLATE_CLICK_ON);
        assert_eq!(clicks, kind == OAK_PRESSURE_PLATE);
        assert_ne!(other.changes[&plate], kind, "it looks pressed");
        assert_eq!(look(&site.game, plate), kind, "but that is not stored");

        // As long as someone is there.
        let quiet = sounds(&site.client.wait(50));
        assert!(!quiet.contains(&SOUND_WOODEN_PRESSURE_PLATE_CLICK_OFF));
        assert_eq!(both_open(&site, door), [true; 2]);
        site.client.stand(above(site.beside(0, 0, 0)), 0.0, 0.0);
        site.client.wait(stays + NOTICED);
        assert_eq!(both_open(&site, door), [false; 2]);
        other.read();
        assert_eq!(other.changes[&plate], kind);
    }
}

#[test]
fn only_soft_plates_feel_items() {
    let mut site = Site::new();
    let (plate, lamp) = (site.beside(2, 1, 0), site.beside(3, 1, 0));
    put(&site.game, lamp, REDSTONE_LAMP);
    for (kind, feels) in [(STONE_PRESSURE_PLATE, false), (BIRCH_PRESSURE_PLATE, true)] {
        put(&site.game, plate, kind);
        let (x, y, z) = plate;
        let at = [f64::from(x) + 0.5, f64::from(y) + 1.5, f64::from(z) + 0.5];
        let mut game = site.game.borrow_mut();
        let stack = Stack::new(item::APPLE.into(), 1);
        game.pile.add(Loose::new(9999, stack, at, [0.0; 3], 0));
        drop(game);
        site.client.wait(30);
        assert_eq!(is(&site, lamp, Property::Lit), feels);
        site.client.wait(60);
        assert_eq!(is(&site, lamp, Property::Lit), feels);
        site.client.stand(above(site.beside(2, 0, 0)), 0.0, 0.0);
        site.client.wait(5);
        assert!(is(&site, lamp, Property::Lit));
        assert!(site.count(item::APPLE) > 0);
        site.client.stand(above(site.floor), 0.0, 0.0);
        site.client.wait(50);
        assert!(!is(&site, lamp, Property::Lit));
    }
}

#[test]
fn bells_and_notes_sound_once_for_each_signal() {
    let mut site = Site::new();
    let (lever, bell, note) = (
        site.beside(1, 1, 0),
        site.beside(2, 1, 0),
        site.beside(1, 1, 1),
    );
    put(
        &site.game,
        lever,
        Block::of(LEVER).with(LEVER, Property::Face, 0),
    );
    put(&site.game, bell, BELL);
    put(&site.game, note, NOTE_BLOCK);
    let events = |packets: &[Packet]| {
        let events = packets.iter().filter(|p| p.0 == clientbound::BLOCK_EVENT);
        events.count()
    };
    for is_on in [true, false, true] {
        site.client.click(lever, UP, MIDDLE);
        let packets = site.client.wait(10);
        let rings = sounds(&packets).contains(&SOUND_BELL_USE);
        assert_eq!((rings, events(&packets)), (is_on, 2 * usize::from(is_on)));
        // Something else that happens beside them is not a new signal.
        site.give(HAND, item::STONE, 1);
        site.client.click(site.beside(2, 0, 1), UP, MIDDLE);
        let packets = site.client.wait(10);
        assert_eq!(events(&packets), 0);
        put(&site.game, site.beside(2, 1, 1), AIR);
    }
}

#[test]
fn hoppers_stop_while_they_have_a_signal() {
    let mut site = Site::new();
    let (lever, hopper) = (site.beside(1, 1, 0), site.beside(2, 1, 0));
    put(
        &site.game,
        lever,
        Block::of(LEVER).with(LEVER, Property::Face, 0),
    );
    site.client.click(lever, UP, MIDDLE);
    site.give(HAND, item::HOPPER, 1);
    site.client.click(site.beside(2, 0, 0), UP, MIDDLE);
    site.client.wait(NOTICED);
    assert_eq!(Kind::of(look(&site.game, hopper)), Some(Kind::Hopper));
    assert!(!is(&site, hopper, Property::Enabled));
    let (x, y, z) = hopper;
    let at = [f64::from(x) + 0.5, f64::from(y) + 1.0, f64::from(z) + 0.5];
    let stack = Stack::new(item::APPLE.into(), 1);
    let item = Loose::new(9999, stack, at, [0.0; 3], 200);
    site.game.borrow_mut().pile.add(item);
    let lies = |site: &Site| site.game.borrow().pile.items().iter().flatten().count();
    site.client.wait(40);
    assert_eq!(lies(&site), 1);
    site.client.click(lever, UP, MIDDLE);
    site.client.wait(20);
    assert!(is(&site, hopper, Property::Enabled));
    assert_eq!(lies(&site), 0, "it goes on");
}

#[test]
fn arrows_press_wooden_buttons() {
    let mut site = Site::new();
    for dy in 1..4 {
        put(&site.game, site.beside(4, dy, 0), STONE);
    }
    let (button, lamp) = (site.beside(3, 2, 0), site.beside(5, 2, 0));
    put(&site.game, lamp, REDSTONE_LAMP);
    for (kind, feels) in [(STONE_BUTTON, false), (OAK_BUTTON, true)] {
        let west = Block::of(kind).with_facing(kind, Direction::West);
        put(&site.game, button, west);
        shoot_at(&site, button);
        site.client.wait(10);
        assert_eq!(is(&site, lamp, Property::Lit), feels);
        // It stays in as long as the arrow is there.
        site.client.wait(100);
        assert_eq!(is(&site, lamp, Property::Lit), feels);
    }
}

#[test]
fn arrows_hit_targets_and_bells() {
    let mut site = Site::new();
    let (target, lamp, bell) = (
        site.beside(3, 2, 0),
        site.beside(3, 3, 0),
        site.beside(3, 2, 2),
    );
    put(&site.game, target, TARGET);
    put(&site.game, lamp, REDSTONE_LAMP);
    // It stands on the ground and looks to the east.
    let east = Block::of(BELL).with_facing(BELL, Direction::East);
    put(&site.game, bell, east);
    put(&site.game, site.beside(3, 1, 2), STONE);
    shoot_at(&site, target);
    site.client.wait(5);
    assert!(is(&site, lamp, Property::Lit));
    site.client.wait(25);
    assert!(!is(&site, lamp, Property::Lit), "only for a second");

    site.client.read();
    shoot_at(&site, bell);
    let heard = sounds(&site.client.wait(5));
    assert!(heard.contains(&SOUND_BELL_USE));
}

#[test]
fn others_hear_doors() {
    let mut site = Site::new();
    let mut other = listener(&site);
    let door = site.beside(2, 1, 0);
    hang(&site, door, OAK_DOOR);
    site.client.read();
    site.client.click(door, UP, MIDDLE);
    assert_eq!(both_open(&site, door), [true; 2]);
    assert_eq!(sounds(&other.read()), [SOUND_WOODEN_DOOR_OPEN]);
    assert!(sounds(&site.client.read()).is_empty(), "the client knows");
}

#[test]
fn a_new_door_notices_its_signal() {
    let mut site = Site::new();
    let torch = site.beside(1, 1, 0);
    put(&site.game, torch, REDSTONE_TORCH);
    site.give(HAND, item::OAK_DOOR, 1);
    site.client.click(site.beside(2, 0, 0), UP, MIDDLE);
    site.client.wait(NOTICED);
    let door = site.beside(2, 1, 0);
    assert_eq!(both_open(&site, door), [true; 2]);
    site.client.dig(torch); // it breaks at once
    site.client.wait(NOTICED);
    assert_eq!(both_open(&site, door), [false; 2]);
}

#[test]
fn plates_light_tnt() {
    let mut site = Site::new();
    let plate = site.beside(2, 1, 0);
    put(&site.game, plate, OAK_PRESSURE_PLATE);
    let tnt = site.beside(3, 1, 0);
    put(&site.game, tnt, TNT);
    site.client.wait(10);
    assert_eq!(look(&site.game, tnt), TNT);
    site.client.stand(above(site.beside(2, 0, 0)), 0.0, 0.0);
    site.client.wait(4);
    assert_eq!(look(&site.game, tnt), AIR);
}
