//! Rain, thunderstorms, and what they do.

mod common;

use common::{
    client::{Packet, Ram, TestClient},
    site::{At, Site, above, find, look, put},
};
use mc_core::{
    blocks::{Block, Property},
    bytes::Reader,
    game::{Game, Player},
    generated::ids::{
        block::*,
        packet::play::clientbound::{
            self, ADD_ENTITY, DAMAGE_EVENT, EXPLODE, GAME_EVENT, REMOVE_ENTITIES,
        },
        registry::{DAMAGE_LIGHTNING_BOLT, ENTITY_LIGHTNING_BOLT},
    },
    herds::Species,
    monsters::MAX_MONSTERS,
};

const UP: i32 = 1;
const RAIN: u8 = 7;
const THUNDER: u8 = 8;

/// The levels of rain or thunder in these packets.
fn levels(packets: &[Packet], kind: u8) -> Vec<f32> {
    let events = packets.iter().filter(|p| p.0 == GAME_EVENT);
    let events = events.map(|(_, contents)| {
        let mut p = Reader(contents);
        (p.u8().unwrap(), p.f32().unwrap())
    });
    events.filter(|e| e.0 == kind).map(|e| e.1).collect()
}

/// A platform where it has been raining for a while.
fn rainy(command: &str) -> Site {
    let mut site = Site::new();
    site.client.command(command);
    site.client.wait(101);
    site
}

fn with<T>(site: &Site, act: impl FnOnce(&mut Player) -> T) -> T {
    act(site.game.borrow_mut().players[0].as_mut().unwrap())
}

fn game<T>(site: &Site, act: impl FnOnce(&mut Game<Ram>) -> T) -> T {
    act(&mut site.game.borrow_mut())
}

#[test]
fn clients_know_how_hard_it_rains() {
    let flash = Ram::new();
    let mut site = Site::on(&flash);
    assert!(levels(&site.client.wait(300), RAIN).is_empty());
    site.client.command("weather rain");
    let packets = site.client.wait(300);
    let rising: Vec<f32> = (1..=100).map(|level| level as f32 / 100.0).collect();
    assert_eq!(levels(&packets, RAIN), rising);
    assert!(levels(&packets, THUNDER).is_empty());

    // Whoever comes later hears of it as well.
    let mut other = TestClient::on(&site.game, "Tester_2");
    let (_, packets) = other.join();
    assert_eq!(levels(&packets, RAIN), [1.0]);
    assert!(levels(&packets, THUNDER).is_empty());
    drop(other);

    site.client.command("weather thunder 60s");
    let packets = site.client.wait(1000);
    assert!(levels(&packets, RAIN).is_empty());
    assert_eq!(levels(&packets, THUNDER), rising);
    site.client.command("weather thunder never");
    let hint = site.client.read();
    assert!(find(&hint, clientbound::SYSTEM_CHAT).is_some());
    drop(site);

    // It goes on after a restart. The time since it was stored last doesn't count.
    let mut site = Site::on(&flash);
    let weather = game(&site, |game| game.clock.weather);
    assert!(weather.is_thundering());
    let packets = site.client.wait(1400);
    let falling: Vec<f32> = (0..100).rev().map(|level| level as f32 / 100.0).collect();
    assert_eq!(levels(&packets, RAIN), falling);
    assert_eq!(levels(&packets, THUNDER), falling);

    site.client.command("weather rain");
    site.client.wait(200);
    site.client.command("weather clear");
    assert_eq!(levels(&site.client.wait(200), RAIN), falling);
}

#[test]
fn clouds_make_it_darker() {
    let mut site = Site::new();
    let sky = |site: &Site| game(site, |game| (game.clock.sky(), game.clock.is_sunny()));
    site.client.command("time set noon");
    assert_eq!(sky(&site), (15, true));
    site.client.command("weather rain");
    site.client.wait(101);
    assert_eq!(sky(&site), (12, true));
    assert!(!game(&site, |game| game.clock.is_dark()));
    site.client.command("weather thunder");
    site.client.wait(101);
    assert_eq!(sky(&site), (10, false));
    site.client.command("time set midnight");
    assert_eq!(sky(&site), (4, false));
}

#[test]
fn rain_puts_out_fires() {
    let mut site = rainy("weather rain");
    let burn = |site: &Site| with(site, |player| player.body.fire = 160);
    let burns = |site: &Site| with(site, |player| player.body.fire > 0);
    burn(&site);
    site.client.wait(11);
    assert!(!burns(&site));
    // Glass lets light through, but no rain. Carpets are the opposite of a good roof.
    for (roof, is_dry) in [(GLASS, true), (WHITE_CARPET, false), (OAK_LEAVES, true)] {
        put(&site.game, site.beside(0, 5, 0), roof);
        burn(&site);
        site.client.wait(11);
        assert_eq!(burns(&site), is_dry, "{roof}");
    }
    put(&site.game, site.beside(0, 5, 0), AIR);
    site.client.command("weather clear");
    site.client.wait(101);
    burn(&site);
    site.client.wait(11);
    assert!(burns(&site));
}

#[test]
fn the_sun_burns_nobody_in_the_rain() {
    let mut site = rainy("weather rain");
    site.client.command("time set noon");
    let zombie = summon(&mut site, Species::Zombie, (0, 3));
    let burns = |site: &Site| {
        let game = site.game.borrow();
        let zombie = game.mobs.monsters().find(|mob| mob.id == zombie);
        zombie.expect("it stays alive").burns()
    };
    for _ in 0..100 {
        site.client.wait(4);
        assert!(!burns(&site));
    }
    site.client.command("weather clear");
    site.client.wait(200);
    assert!(burns(&site));
    site.client.command("weather rain");
    site.client.wait(60);
    assert!(!burns(&site));
}

/// Puts a monster on the platform, with glass around it.
fn summon(site: &mut Site, species: Species, (dx, dz): (i32, i32)) -> u16 {
    for (x, z) in [(dx + 1, dz), (dx - 1, dz), (dx, dz + 1), (dx, dz - 1)] {
        for dy in 1..=2 {
            put(&site.game, site.beside(x, dy, z), GLASS);
        }
    }
    site.client.command("gamemode creative");
    game(site, |game| game.mobs.monster_limit = MAX_MONSTERS);
    site.client.hold(species.egg().into());
    let at = site.beside(dx, 0, dz);
    site.client.click(at, UP, [0.5, 1.0, 0.5]);
    site.client.hold(0);
    game(site, |game| {
        game.mobs.monster_limit = 0;
        game.mobs.monsters().last().expect("a monster").id
    })
}

#[test]
fn rain_waters_fields_and_fills_cauldrons() {
    const TURN: u32 = 1370;
    let mut site = rainy("weather rain 100d");
    let field = |i: i32| site.beside(i, 0, 2);
    let (wet, dry) = (field(0), field(2));
    let pots = [(-3, CAULDRON), (-2, WATER_CAULDRON), (-1, LAVA_CAULDRON)];
    let covered = site.beside(3, 1, 3);
    for at in [wet, dry] {
        put(&site.game, at, FARMLAND);
        put(&site.game, (at.0, at.1 + 1, at.2), WHEAT);
    }
    put(&site.game, (dry.0, dry.1 + 3, dry.2), GLASS);
    for (dx, state) in pots {
        put(&site.game, site.beside(dx, 1, 0), state);
    }
    put(&site.game, covered, CAULDRON);
    put(&site.game, (covered.0, covered.1 + 2, covered.2), GLASS);
    site.client.skip(TURN * 4);
    let moisture = |state: u16| Block::of(state).get(state, Property::Moisture);
    assert_eq!(moisture(look(&site.game, wet)), Some(7));
    assert_eq!(moisture(look(&site.game, dry)), Some(0));

    site.client.skip(TURN * 600);
    let water = |state: u16| {
        let block = Block::of(state);
        block
            .is(Block::of(WATER_CAULDRON))
            .then(|| block.get(state, Property::Level).unwrap() + 1)
    };
    let found = pots.map(|(dx, _)| water(look(&site.game, site.beside(dx, 1, 0))));
    assert_eq!(found, [Some(3), Some(3), None]);
    assert_eq!(look(&site.game, covered), CAULDRON);
}

/// The kinds of damage that someone suffered.
fn harm(packets: &[Packet], id: i32) -> Vec<i32> {
    let events = packets.iter().filter(|p| p.0 == DAMAGE_EVENT);
    let events = events.map(|(_, contents)| {
        let mut p = Reader(contents);
        (p.varint().unwrap(), p.varint().unwrap())
    });
    events.filter(|e| e.0 == id).map(|e| e.1).collect()
}

/// The numbers of lightning bolts that appeared.
fn bolts(packets: &[Packet]) -> Vec<(i32, [f64; 3])> {
    let new = packets.iter().filter(|p| p.0 == ADD_ENTITY);
    let new = new.filter_map(|(_, contents)| {
        let mut p = Reader(contents);
        let id = p.varint().unwrap();
        p.take(16).unwrap();
        let kind = p.varint().unwrap();
        let at = [(); 3].map(|()| p.f64().unwrap());
        (kind == ENTITY_LIGHTNING_BOLT).then_some((id, at))
    });
    new.collect()
}

fn strike(site: &mut Site, (x, _, z): At) -> Vec<Packet> {
    game(site, |game| game.strike_near([x, z]).unwrap());
    site.client.read()
}

#[test]
fn lightning_strikes_whoever_is_outside() {
    let mut site = rainy("weather thunder");
    let own = with(&site, |player| player.id);
    let beside = site.beside(2, 0, 1);
    let packets = strike(&mut site, beside);
    // It goes for the player instead of the place beside them.
    let [(bolt, at)] = bolts(&packets)[..] else {
        panic!("one bolt")
    };
    assert_eq!(at, above(site.floor));
    assert_eq!(harm(&packets, own), [DAMAGE_LIGHTNING_BOLT]);
    assert_eq!(site.health().0, 15.0);
    let packets = site.client.wait(61);
    let mut gone = find(&packets, REMOVE_ENTITIES).expect("clients forget it");
    assert_eq!((gone.varint(), gone.varint()), (Some(1), Some(bolt)));

    // Whoever has a roof is safe, except right beside the place where it strikes.
    for dx in -4..=4 {
        for dz in -4..=4 {
            put(&site.game, site.beside(dx, 15, dz), GLASS);
        }
    }
    with(&site, |player| player.body.health = 20.0);
    let packets = strike(&mut site, beside);
    let [(_, at)] = bolts(&packets)[..] else {
        panic!("one bolt")
    };
    let roof = site.beside(2, 15, 1);
    assert_eq!(at, above(roof));
    assert_eq!(site.health().0, 20.0);
}

#[test]
fn storms_have_lightning() {
    let mut site = Site::new();
    let mut count = |command: &str| {
        site.client.command(command);
        site.client.wait(101);
        (0..100)
            .map(|_| bolts(&site.client.wait(200)).len())
            .sum::<usize>()
    };
    assert_eq!(count("weather clear 5d"), 0);
    assert_eq!(count("weather rain 5d"), 0);
    let bolts = count("weather thunder 20000");
    // 289 chunks, with a chance of one in 100,000 each. Some of it is above a desert or snow.
    assert!((25..90).contains(&bolts), "{bolts} in 20,000 ticks");
}

#[test]
fn lightning_charges_creepers() {
    let mut site = rainy("weather thunder");
    let creeper = summon(&mut site, Species::Creeper, (0, 3));
    let at = site.beside(0, 0, 3);
    let packets = strike(&mut site, at);
    assert_eq!(harm(&packets, creeper.into()), [DAMAGE_LIGHTNING_BOLT]);
    let is_charged = |site: &Site| {
        let game = site.game.borrow();
        let creeper = game.mobs.monsters().find(|mob| mob.id == creeper);
        creeper.map(|creeper| creeper.is_charged)
    };
    assert_eq!(is_charged(&site), Some(true));
    for (dx, dz) in [(1, 3), (-1, 3), (0, 4), (0, 2)] {
        for dy in 1..=2 {
            put(&site.game, site.beside(dx, dy, dz), AIR);
        }
    }
    let floor = (-4..=4).flat_map(|dx| (-4..=4).map(move |dz| (dx, dz)));
    for (dx, dz) in floor.clone() {
        put(&site.game, site.beside(dx, 0, dz), DIRT);
    }
    site.client.command("gamemode survival");
    let packets = site.client.wait(100);
    let mut blast = find(&packets, EXPLODE).expect("it explodes");
    blast.take(24).unwrap();
    assert_eq!(blast.f32(), Some(6.0));
    site.client.wait(40);
    let lost = floor.filter(|&(dx, dz)| look(&site.game, site.beside(dx, 0, dz)) == AIR);
    let lost = lost.count();
    assert!(lost > 40, "only {lost} blocks"); // ordinary ones break about 20
}

#[test]
fn lightning_cleans_copper() {
    let mut site = rainy("weather thunder");
    let roof: Vec<At> = (-4..=4)
        .flat_map(|dx| (-4..=4).map(move |dz| (dx, dz)))
        .map(|(dx, dz)| site.beside(dx, 15, dz))
        .collect();
    roof.iter()
        .for_each(|&at| put(&site.game, at, OXIDIZED_COPPER));
    let struck = site.beside(2, 15, 1);
    let packets = strike(&mut site, struck);
    assert_eq!(bolts(&packets).len(), 1);
    assert_eq!(look(&site.game, struck), COPPER_BLOCK, "all at once");
    let sparks = packets.iter().filter(|p| p.0 == clientbound::LEVEL_EVENT);
    let sparks = sparks.filter(|(_, contents)| Reader(contents).i32() == Some(3002));
    assert!(
        (3..=40).contains(&sparks.count()),
        "3 to 5 ways with up to 8 steps"
    );
    let cleaner = roof
        .iter()
        .filter(|&&at| look(&site.game, at) != OXIDIZED_COPPER);
    assert!((2..=40).contains(&cleaner.count()));
}
