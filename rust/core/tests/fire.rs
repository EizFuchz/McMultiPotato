//! How fire is lit, spreads, burns things down and goes out.

mod common;

use common::{
    client::{Packet, Ram, TestClient, start},
    site::{At, Site, above, look, put},
};
use mc_core::{
    blocks::{Block, FALSE, Pos, Property, TRUE, burning},
    bytes::Reader,
    fire::MAX_FIRES,
    game::Game,
    generated::ids::{block::*, item, packet::play::clientbound, registry::SOUND_TNT_PRIMED},
};

const HAND: usize = 36;
const DOWN: i32 = 0;
const UP: i32 = 1;
const MIDDLE: [f32; 3] = [0.5; 3];
/// The longest time between two turns of a fire.
const TURN: u32 = 41;

fn game<T>(site: &Site, act: impl FnOnce(&mut Game<Ram>) -> T) -> T {
    act(&mut site.game.borrow_mut())
}

fn is_fire(site: &Site, at: At) -> bool {
    matches!(Block::of(look(&site.game, at)).default, FIRE | SOUL_FIRE)
}

/// Places a block and tells its neighbours.
fn change(site: &Site, (x, y, z): At, state: u16) {
    game(site, |game| {
        game.world.set(Pos { x, y, z }, state).unwrap();
    });
}

/// A player in the air, far enough from anything that burns, with a lighter.
fn site() -> Site {
    let mut site = Site::new();
    site.give(HAND, item::FLINT_AND_STEEL, 1);
    site.client.command("weather clear 100d");
    site
}

fn count(site: &Site, around: At, far: i32, is_wanted: impl Fn(u16) -> bool) -> usize {
    let mut count = 0;
    for x in -far..=far {
        for y in -far..=far {
            for z in -far..=far {
                let at = (around.0 + x, around.1 + y, around.2 + z);
                count += usize::from(is_wanted(look(&site.game, at)));
            }
        }
    }
    count
}

/// Which sounds or other events these packets have.
fn events(packets: &[Packet]) -> Vec<i32> {
    let events = packets.iter().filter(|p| p.0 == clientbound::LEVEL_EVENT);
    events.map(|p| Reader(&p.1).i32().unwrap()).collect()
}

#[test]
fn a_lighter_lights_fires() {
    let mut site = site();
    let floor = site.beside(2, 0, 2);
    let at = site.beside(2, 1, 2);
    site.client.click(floor, DOWN, MIDDLE);
    assert!(
        !is_fire(&site, site.beside(2, -1, 2)),
        "nothing burns there"
    );
    assert_eq!(site.slot(HAND).damage, 0);
    site.client.click(floor, UP, MIDDLE);
    assert_eq!(look(&site.game, at), FIRE);
    assert_eq!(site.slot(HAND).damage, 1);
    site.client.read();

    // Whoever hits it puts it out, and everyone hears that.
    site.client.dig(at);
    assert_eq!(look(&site.game, at), AIR);
    const EXTINGUISHED: i32 = 1009;
    assert_eq!(events(&site.client.read()), [EXTINGUISHED]);

    // A fire charge does the same, and is gone.
    site.give(HAND, item::FIRE_CHARGE, 2);
    site.client.click(floor, UP, MIDDLE);
    assert_eq!(look(&site.game, at), FIRE);
    assert_eq!(site.slot(HAND).count, 1);

    // Soul sand has a fire of its own.
    let sand = site.beside(2, 0, -2);
    put(&site.game, sand, SOUL_SAND);
    site.client.click(sand, UP, MIDDLE);
    let blue = site.beside(2, 1, -2);
    assert_eq!(look(&site.game, blue), SOUL_FIRE);
    site.client.wait(2000);
    assert_eq!(look(&site.game, blue), SOUL_FIRE);
    assert_eq!(look(&site.game, at), AIR, "nothing to burn");
}

#[test]
fn fire_covers_what_it_burns() {
    let mut site = site();
    let (x, y, z) = site.beside(2, 5, 2);
    put(&site.game, (x, y, z), OAK_PLANKS);
    const NORTH: i32 = 2;
    site.client.click((x, y, z), NORTH, MIDDLE);
    let fire = look(&site.game, (x, y, z - 1));
    let block = Block::of(fire);
    assert_eq!(block.default, FIRE);
    assert_eq!(block.get(fire, Property::South), Some(TRUE));
    for side in [
        Property::North,
        Property::East,
        Property::West,
        Property::Up,
    ] {
        assert_eq!(block.get(fire, side), Some(FALSE), "{side:?}");
    }
    // Without the planks, it is gone at once.
    site.client.dig((x, y, z));
    site.client.wait(80);
    site.client.act(3, (x, y, z));
    assert_eq!(look(&site.game, (x, y, z)), AIR);
    assert_eq!(look(&site.game, (x, y, z - 1)), AIR);
}

#[test]
fn netherrack_burns_for_ever() {
    let mut site = site();
    let (rack, stone) = (site.beside(3, 0, 3), site.beside(-3, 0, -3));
    put(&site.game, rack, NETHERRACK);
    site.client.click(rack, UP, MIDDLE);
    site.client.click(stone, UP, MIDDLE);
    assert!(is_fire(&site, site.beside(-3, 1, -3)));
    // The other one is too old after 4 to 40 turns or so.
    site.client.skip(6000);
    assert!(is_fire(&site, site.beside(3, 1, 3)));
    assert!(!is_fire(&site, site.beside(-3, 1, -3)));
}

#[test]
fn planks_burn_as_fast_as_in_the_original() {
    let mut site = site();
    let rack = site.beside(3, 0, 3);
    put(&site.game, rack, NETHERRACK);
    site.client.click(rack, UP, MIDDLE);
    let (x, y, z) = site.beside(3, 1, 3);
    let sides = [(x + 1, y, z), (x - 1, y, z), (x, y, z + 1), (x, y, z - 1)];
    let mut burnt = 0;
    const ROUNDS: usize = 3000;
    for _ in 0..ROUNDS {
        for at in sides {
            burnt += usize::from(look(&site.game, at) != OAK_PLANKS);
            change(&site, at, OAK_PLANKS);
        }
        // Other fires would have turns as well, so there is no space for them beside the planks.
        for (dx, dz) in [(1, 1), (1, -1), (-1, 1), (-1, -1)] {
            change(&site, (x + dx, y, z + dz), STONE);
        }
        for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1), (0, 0)] {
            change(&site, (x + dx, y + 1, z + dz), STONE);
        }
        site.client.wait(35);
        assert!(is_fire(&site, (x, y, z)));
    }
    // One turn takes 35 ticks on average with those that wait for it, and each side burns down
    // with a chance of 20 in 300.
    let turns = ROUNDS as f64 * 35.0 / 34.5;
    let expected = turns * 4.0 * 20.0 / 300.0;
    let share = burnt as f64 / expected;
    assert!((0.9..1.1).contains(&share), "{burnt} instead of {expected}");
}

#[test]
fn a_house_burns_down() {
    let mut site = site();
    let middle = site.beside(20, 0, 0);
    for x in 0..5 {
        for y in 0..5 {
            for z in 0..5 {
                let is_wall = [x, z].iter().any(|c| [0, 4].contains(c)) || [0, 4].contains(&y);
                if is_wall {
                    let at = (middle.0 + x - 2, middle.1 + y, middle.2 + z - 2);
                    put(&site.game, at, OAK_PLANKS);
                }
            }
        }
    }
    let planks = |site: &Site| count(site, middle, 8, |state| state == OAK_PLANKS);
    let fires = |site: &Site| count(site, middle, 9, |s| Block::of(s).default == FIRE);
    let before = planks(&site);
    site.client.stand(above(middle), 0.0, 0.0);
    site.client.click(middle, UP, MIDDLE);
    site.client.stand(above(site.floor), 0.0, 0.0);
    assert_eq!(fires(&site), 1);
    let mut most = 0;
    for _ in 0..200 {
        site.client.wait(50);
        most = most.max(fires(&site));
    }
    assert!((4..=MAX_FIRES).contains(&most), "{most} fires");
    let left = planks(&site);
    assert!(left < before / 2, "{left} of {before} are left");
    site.client.skip(20_000);
    assert_eq!(fires(&site), 0, "everything has an end");
}

#[test]
fn rain_puts_fires_out() {
    let mut site = Site::new();
    site.client.command("weather rain 100d");
    site.client.wait(101);
    site.give(HAND, item::FLINT_AND_STEEL, 1);
    let (open, dry) = (site.beside(3, 0, 3), site.beside(-3, 0, -3));
    for at in [open, dry] {
        put(&site.game, at, OAK_LOG);
        put(&site.game, (at.0, at.1 - 1, at.2), HAY_BLOCK);
    }
    for x in -2..=2 {
        for z in -2..=2 {
            put(&site.game, (dry.0 + x, dry.1 + 4, dry.2 + z), GLASS);
        }
    }
    let mut ages = [0, 0];
    for (i, at) in [open, dry].into_iter().enumerate() {
        for _ in 0..20 {
            put(&site.game, at, OAK_LOG);
            put(&site.game, (at.0, at.1 + 1, at.2), AIR);
            site.client.click(at, UP, MIDDLE);
            assert!(is_fire(&site, (at.0, at.1 + 1, at.2)));
            while ages[i] < 40_000 && is_fire(&site, (at.0, at.1 + 1, at.2)) {
                site.client.wait(TURN);
                ages[i] += TURN;
            }
        }
    }
    let [wet, dry] = ages.map(|age| age / 20);
    assert!((60..250).contains(&wet), "{wet} ticks in the rain");
    assert!(dry > 4 * wet, "{dry} ticks below a roof, {wet} in the rain");
}

#[test]
fn fire_lights_tnt() {
    let mut site = site();
    let rack = site.beside(3, 0, 3);
    put(&site.game, rack, NETHERRACK);
    put(&site.game, site.beside(4, 1, 3), TNT);
    site.client.click(rack, UP, MIDDLE);
    let heard = (0..200).any(|_| {
        let packets = site.client.wait(10);
        let sounds = packets.iter().filter(|p| p.0 == clientbound::SOUND);
        let mut sounds = sounds.map(|p| Reader(&p.1).varint());
        sounds.any(|sound| sound == Some(SOUND_TNT_PRIMED + 1))
    });
    assert!(heard, "it takes about 3 turns");
    assert_ne!(look(&site.game, site.beside(4, 1, 3)), TNT);
}

#[test]
fn lava_lights_wood() {
    let mut site = site();
    let lava = site.beside(20, 0, 0);
    let at = |x, y, z| (lava.0 + x, lava.1 + y, lava.2 + z);
    for x in -2..=2 {
        for z in -2..=2 {
            put(&site.game, at(x, -1, z), STONE);
            put(&site.game, at(x, 0, z), STONE);
            put(&site.game, at(x, 3, z), OAK_PLANKS);
        }
    }
    put(&site.game, lava, LAVA);
    let is_burning = |state| Block::of(state).default == FIRE;
    let lit = (0..400).any(|_| {
        site.client.skip(100);
        count(&site, lava, 5, is_burning) > 0
    });
    assert!(lit, "nothing happened");
}

#[test]
fn lightning_lights_fires() {
    let mut site = Site::new();
    site.client.command("weather thunder 100d");
    site.client.wait(101);
    let (x, _, z) = site.floor;
    let mut fires = 0;
    let is_burning = |state| Block::of(state).default == FIRE;
    for _ in 0..20 {
        game(&site, |game| game.strike_near([x, z]).unwrap());
        fires += count(&site, site.floor, 3, is_burning);
        site.client.wait(1000);
        assert_eq!(count(&site, site.floor, 3, is_burning), 0, "it rains");
    }
    // One where it strikes, and others where they hit the ground: 1 in 3 of the four tries.
    assert!((30..60).contains(&fires), "{fires} from 20 bolts");

    for difficulty in ["peaceful", "easy"] {
        site.client.command(&format!("difficulty {difficulty}"));
        for _ in 0..5 {
            game(&site, |game| game.strike_near([x, z]).unwrap());
            assert_eq!(count(&site, site.floor, 3, is_burning), 0);
        }
    }
}

#[test]
fn fires_go_on_after_a_restart() {
    let flash = Ram::new();
    let site = Site::on(&flash);
    let at = site.beside(2, 1, 2);
    put(&site.game, at, FIRE);
    put(&site.game, site.beside(2, 1, 3), OAK_LOG);
    let floor = site.floor;
    drop(site);

    let game = start(&flash);
    let mut client = TestClient::enter(&game, "Tester_1");
    client.stand(above(floor), 0.0, 0.0);
    client.command("weather clear 100d");
    assert_eq!(look(&game, at), FIRE);
    let is_out = (0..100).any(|_| {
        client.skip(1000);
        look(&game, at) != FIRE
    });
    assert!(is_out, "it has turns again");
}

#[test]
fn what_burns_is_known() {
    let expected = [
        (OAK_PLANKS, (5, 20)),
        (CRIMSON_PLANKS, (0, 0)),
        (OAK_LOG, (5, 5)),
        (BIRCH_LEAVES, (30, 60)),
        (WHITE_WOOL, (30, 60)),
        (SHORT_GRASS, (60, 100)),
        (BOOKSHELF, (30, 20)),
        (OAK_DOOR, (0, 0)),
        (STONE, (0, 0)),
        (AIR, (0, 0)),
    ];
    for (state, odds) in expected {
        assert_eq!(burning(state), odds, "{state}");
    }
    let wet = Block::of(OAK_SLAB).with(OAK_SLAB, Property::Waterlogged, TRUE);
    assert_eq!(burning(OAK_SLAB), (5, 20));
    assert_eq!(burning(wet), (0, 0));
}
