//! Drowned: how they move in the water, whom they attack, and where they come from.

mod common;

use common::{
    client::{Packet, Ram, TestClient, start},
    site::{At, Site, above, put},
};
use mc_core::{
    bytes::{Put, Reader},
    game::Player,
    gear::{Gear, Tool},
    generated::ids::{
        block,
        item::*,
        packet::play::{clientbound, serverbound},
        registry::*,
    },
    herds::Species,
    mobs::Mob,
    monsters::{MAX_MONSTERS, mood},
    shots::{Kind, Shot},
    terrain::{self, WATER_Y},
    walking::{Motion, Spot},
};

const UP: i32 = 1;
const POOL: i32 = 9;
const DEEP: i32 = 8;

/// A platform with a large pool in the south, 8 blocks deep.
fn pool() -> Site {
    let mut site = Site::new();
    for dx in -POOL - 1..=POOL + 1 {
        for dz in 3..=5 + 2 * POOL {
            let is_edge = dx.abs() > POOL || dz == 3 || dz == 5 + 2 * POOL;
            for dy in -DEEP..=0 {
                let is_water = !is_edge && dy > -DEEP;
                let state = if is_water { block::WATER } else { block::STONE };
                put(&site.game, site.beside(dx, dy, dz), state);
            }
        }
    }
    site.client.command("time set noon");
    site
}

fn monsters(site: &Site) -> Vec<Mob> {
    site.game.borrow().mobs.monsters().copied().collect()
}

/// Lets a grown monster without any things come out of an egg. It stands on a block, which is given
/// from the middle of the platform.
fn summon(site: &mut Site, species: Species, [dx, dy, dz]: [i32; 3]) -> u16 {
    let on: At = site.beside(dx, dy, dz);
    let own = with(site, |p| p.at);
    let limit = |limit| site.game.borrow_mut().mobs.monster_limit = limit;
    limit(MAX_MONSTERS);
    let known: Vec<u16> = monsters(site).iter().map(|mob| mob.id).collect();
    site.client.command("gamemode creative");
    site.client.stand(above((on.0, on.1, on.2 + 1)), 0.0, 0.0);
    site.client.hold(species.egg().into());
    site.client.click(on, UP, [0.5, 1.0, 0.5]);
    site.client.hold(0);
    site.client.stand(own, 0.0, 0.0);
    site.client.command("gamemode survival");
    site.game.borrow_mut().mobs.monster_limit = 0;
    let new = monsters(site).into_iter().find(|m| !known.contains(&m.id));
    let new = new.expect("something comes out of it");
    assert_eq!(new.species, species);
    change(site, new.id, |mob| {
        (mob.age, mob.gear) = (0, Gear::default());
    });
    new.id
}

fn now(site: &Site, id: u16) -> Mob {
    *site.game.borrow().mobs.get(id).expect("it is still there")
}

fn change(site: &Site, id: u16, act: impl FnOnce(&mut Mob)) {
    let mut game = site.game.borrow_mut();
    act(game.mobs.monsters_mut().find(|mob| mob.id == id).unwrap());
}

fn with<T>(site: &Site, act: impl FnOnce(&mut Player) -> T) -> T {
    act(site.game.borrow_mut().players[0].as_mut().unwrap())
}

/// Above the platform, in blocks.
fn height(site: &Site, id: u16) -> f64 {
    now(site, id).motion.spot.exact()[1] - f64::from(site.floor.1)
}

fn shots(site: &Site) -> Vec<Shot> {
    let game = site.game.borrow();
    game.shots.list().iter().flatten().copied().collect()
}

/// Keeps the player alive for some ticks, and returns how much hurt them each time.
fn endure(site: &mut Site, ticks: u32) -> Vec<f32> {
    let mut all = Vec::new();
    for _ in 0..ticks {
        with(site, |p| (p.body.health, p.body.food) = (20.0, 17));
        site.client.wait(1);
        let lost = 20.0 - with(site, |p| p.body.health);
        if lost > 0.0 {
            all.push(lost);
        }
    }
    all
}

#[test]
fn by_day_only_swimmers_are_attacked() {
    let mut site = pool();
    let drowned = summon(&mut site, Species::Drowned, [0, -DEEP, 12]);
    // It walks around on the ground.
    for _ in 0..40 {
        assert!(endure(&mut site, 20).is_empty());
        assert!(height(&site, drowned) < f64::from(4 - DEEP));
    }
    let mob = now(&site, drowned);
    assert!(!mob.is_in(mood::SWIMS) && mob.health == 20.0);

    // Someone jumps into the water.
    site.client.stand(above(site.beside(0, -3, 12)), 0.0, 0.0);
    let wounds = endure(&mut site, 200);
    let mob = now(&site, drowned);
    assert!(mob.is_in(mood::SWIMS), "{mob:?}");
    assert!(height(&site, drowned) > -4.0, "{}", height(&site, drowned));
    assert!(wounds.len() >= 4, "{wounds:?}");
    assert!(wounds.iter().all(|&lost| lost == 3.0), "{wounds:?}");

    // And gets out again.
    site.client.stand(above(site.floor), 0.0, 0.0);
    endure(&mut site, 5);
    assert!(endure(&mut site, 200).is_empty());
    assert!(!now(&site, drowned).is_in(mood::SWIMS));
    assert!(height(&site, drowned) < f64::from(4 - DEEP), "it sinks");
}

#[test]
fn nobody_in_a_boat_is_attacked_by_day() {
    let mut site = pool();
    let drowned = summon(&mut site, Species::Drowned, [0, -DEEP, 12]);
    site.client.command("gamemode creative");
    site.give(36, OAK_BOAT, 1);
    site.client.stand(above(site.beside(0, 0, 2)), 0.0, 60.0);
    site.client.use_item(0.0, 60.0);
    site.client.wait(5);
    let boat = site.game.borrow().boats.list()[0].unwrap();
    site.client.write(serverbound::INTERACT, |p| {
        p.varint(boat.id.into());
        p.varint(0);
        p.u8(0);
        p.bool(false);
    });
    site.client.command("gamemode survival");
    site.client.wait(1);
    assert!(with(&site, |p| p.seat.is_some()));
    assert!(endure(&mut site, 200).is_empty());
    assert!(!now(&site, drowned).is_in(mood::SWIMS));
}

#[test]
fn at_night_they_come_on_land() {
    let mut site = pool();
    // A slope, as on a beach. They can't get out everywhere.
    for dx in -POOL..=POOL {
        for down in 1..DEEP {
            for dy in -DEEP..=-down {
                put(&site.game, site.beside(dx, dy, 3 + down), block::STONE);
            }
        }
    }
    site.client.stand(above(site.beside(0, 0, 3)), 0.0, 0.0);
    let drowned = summon(&mut site, Species::Drowned, [0, -DEEP, 14]);
    site.client.command("time set midnight");
    let wounds = endure(&mut site, 1200);
    assert!(!wounds.is_empty(), "{:?}", now(&site, drowned).motion);
    assert!(height(&site, drowned) >= 1.0);
}

#[test]
fn by_day_they_go_to_the_water() {
    let mut site = pool();
    let drowned = summon(&mut site, Species::Drowned, [0, 0, 1]);
    let mut wounds = Vec::new();
    for _ in 0..400 {
        wounds.extend(endure(&mut site, 1));
        if now(&site, drowned).motion.depth > 0.0 {
            break;
        }
    }
    endure(&mut site, 200);
    assert!(wounds.is_empty(), "nobody in the daylight is hunted");
    let mob = now(&site, drowned);
    assert!(mob.motion.depth > 1.0, "{:?}", mob.motion);
    assert!(!mob.burns());
}

#[test]
fn some_throw_tridents() {
    let mut site = pool();
    site.client.command("time set midnight");
    site.client.command("difficulty hard");
    let drowned = summon(&mut site, Species::Drowned, [0, 0, -2]);
    site.client.stand(above(site.beside(0, 0, 2)), 0.0, 0.0);
    let armed = Gear {
        tool: Tool::Trident,
        has_shell: true,
        ..Gear::default()
    };
    change(&site, drowned, |mob| mob.gear = armed);
    let mut harm = Vec::new();
    let (mut times, mut last) = (Vec::new(), 0);
    let mut heard = 0;
    for tick in 0..400 {
        with(&site, |p| (p.body.health, p.body.food) = (20.0, 17));
        let packets = site.client.wait(1);
        heard += sounds(&packets, SOUND_DROWNED_SHOOT);
        let lost = 20.0 - with(&site, |p| p.body.health);
        if lost > 0.0 {
            harm.push(lost);
        }
        for shot in shots(&site) {
            assert!(matches!(shot.kind, Kind::Trident { .. }));
            if shot.id > last {
                last = shot.id;
                times.push(tick);
                let speed = shot.speed.iter().map(|c| c * c).sum::<f32>().sqrt();
                assert!((1.4..1.7).contains(&speed), "{speed}");
            }
        }
        // The player stays there.
        with(&site, |p| p.stance.impact = None);
    }
    assert!((8..=10).contains(&times.len()), "{times:?}");
    assert!(times.windows(2).all(|pair| pair[1] - pair[0] == 40));
    assert_eq!(heard, times.len());
    let mob = now(&site, drowned);
    assert!(mob.is_in(mood::ATTACKS) && mob.is_in(mood::DRAWS));
    // 8 points, and half more when the world is hard.
    assert!(harm.len() >= 6, "{harm:?}");
    assert!(harm.iter().all(|&lost| lost == 12.0), "{harm:?}");
    // Nobody can take them.
    for shot in shots(&site).iter().filter(|shot| shot.stuck) {
        site.client.stand(shot.spot.exact(), 0.0, 0.0);
        site.client.wait(10);
    }
    assert_eq!(site.count(TRIDENT), 0);
}

fn sounds(packets: &[Packet], sound: i32) -> usize {
    let sounds = packets.iter().filter(|p| p.0 == clientbound::SOUND);
    let sounds = sounds.filter(|p| Reader(&p.1).varint() == Some(sound + 1));
    sounds.count()
}

/// A hole with two blocks of water and a stone on top, and something in it.
fn trap(site: &mut Site, species: Species) -> u16 {
    let id = summon(site, species, [3, 0, -3]);
    let at = |dy| site.beside(3, dy, -3);
    for [dx, dz] in [[1, 0], [-1, 0], [0, 1], [0, -1]] {
        for dy in 1..=3 {
            put(&site.game, site.beside(3 + dx, dy, -3 + dz), block::STONE);
        }
    }
    put(&site.game, at(1), block::WATER);
    put(&site.game, at(2), block::WATER);
    put(&site.game, at(3), block::STONE);
    let spot = Spot::new(above(at(0)));
    change(site, id, |mob| mob.motion = Motion::new(spot));
    id
}

/// What clients know about an entity: the numbers of some details and their contents.
fn shakes(packets: &[Packet], id: u16) -> Vec<bool> {
    const SHAKES: [u8; 2] = [18, 8];
    let data = packets
        .iter()
        .filter(|p| p.0 == clientbound::SET_ENTITY_DATA);
    let data = data.filter(|p| Reader(&p.1).varint() == Some(id.into()));
    // It comes last.
    let ends = data.map(|p| &p.1[p.1.len() - 4..]);
    ends.filter(|end| end[..2] == SHAKES)
        .map(|end| end[2] != 0)
        .collect()
}

#[test]
fn zombies_under_water_turn_into_drowned() {
    let mut site = pool();
    let husk = trap(&mut site, Species::Husk);
    let gear = Gear {
        tool: Tool::Sword,
        kind: 4,
        worn: 3,
        breaks_doors: true,
        has_shell: false,
    };
    change(&site, husk, |mob| (mob.gear, mob.health) = (gear, 5.0));
    site.client.wait(590);
    assert!(now(&site, husk).soaked < 60);
    let packets = site.client.wait(20);
    assert_eq!(shakes(&packets, husk).last(), Some(&true));
    let packets = site.client.wait(300);
    assert!(events(&packets).contains(&1041));
    let all = monsters(&site);
    assert_eq!(all.len(), 1);
    let zombie = all[0];
    assert_eq!((zombie.species, zombie.health), (Species::Zombie, 20.0));
    assert!(zombie.id != husk && zombie.gear == gear);

    site.client.wait(620);
    // It goes on without water.
    for dy in 1..=2 {
        put(&site.game, site.beside(3, dy, -3), block::AIR);
    }
    let packets = site.client.wait(310);
    assert!(events(&packets).contains(&1040));
    let drowned = monsters(&site)[0];
    assert_eq!(drowned.species, Species::Drowned);
    let kept = Gear {
        breaks_doors: false,
        ..gear
    };
    assert_eq!(drowned.gear, kept);
    // That was all.
    site.client.wait(100);
    assert_eq!(monsters(&site)[0].id, drowned.id);
}

fn events(packets: &[Packet]) -> Vec<i32> {
    let events = packets.iter().filter(|p| p.0 == clientbound::LEVEL_EVENT);
    events.map(|p| Reader(&p.1).i32().unwrap()).collect()
}

#[test]
fn a_zombie_that_can_breathe_stays_one() {
    let mut site = pool();
    let zombie = trap(&mut site, Species::Zombie);
    site.client.wait(500);
    assert!(now(&site, zombie).soaked > 40);
    let upper = site.beside(3, 2, -3);
    put(&site.game, upper, block::AIR);
    site.client.wait(20);
    assert_eq!(now(&site, zombie).soaked, 0, "it starts again");
}

#[test]
fn shells_are_always_dropped() {
    let mut site = pool();
    site.client.stand(above(site.beside(-4, 0, 2)), 0.0, 0.0);
    for _ in 0..3 {
        let drowned = summon(&mut site, Species::Drowned, [3, 0, -3]);
        change(&site, drowned, |mob| {
            mob.gear.has_shell = true;
            mob.gear.tool = Tool::Trident;
            mob.health = 1.0;
            mob.motion.spot.rise(8.0);
            mob.motion.on_ground = false;
        });
        site.client.wait(60);
    }
    let game = site.game.borrow();
    let items = game.pile.items().iter().flatten().map(|l| l.stack.item);
    let items: Vec<u16> = items.collect();
    let count = |item| items.iter().filter(|&&other| other == item).count();
    assert_eq!(count(NAUTILUS_SHELL), 3, "{items:?}");
    assert_eq!(count(TRIDENT), 0, "only for players");
}

/// The middle of a deep part of the sea.
fn sea(game: &common::client::SharedGame) -> (i32, i32) {
    let game = game.borrow();
    let terrain = &game.world.terrain;
    let is_deep = |x: i32, z: i32| {
        let column = terrain.column(x, z);
        let is_sea = matches!(column.kind, terrain::Kind::Ocean | terrain::Kind::DeepOcean);
        is_sea && i32::from(column.ground) < WATER_Y - 10
    };
    let mut places = (0..40_000).map(|i| (i % 200 * 16 - 1600, i / 200 * 16 - 1600));
    let all = |&(x, z): &(i32, i32)| {
        (-3..=3).all(|dx| (-3..=3).all(|dz| is_deep(x + 16 * dx, z + 16 * dz)))
    };
    places.find(all).expect("there is some sea")
}

#[test]
fn they_come_out_of_the_deep_sea() {
    let game = start(&Ram::new());
    let (x, z) = sea(&game);
    let mut client = TestClient::enter(&game, "Tester_1");
    client.command("gamemode creative");
    client.command("time set midnight");
    game.borrow_mut().mobs.monster_limit = MAX_MONSTERS;
    client.stand([f64::from(x), 100.0, f64::from(z)], 0.0, 0.0);
    client.wait(600);
    let all: Vec<Mob> = game.borrow().mobs.monsters().copied().collect();
    assert!(all.len() >= 3, "{}", all.len());
    for mob in &all {
        assert_eq!(mob.species, Species::Drowned);
        let at = mob.motion.spot.cell;
        assert!(at.y <= WATER_Y && game.borrow_mut().world.footing(at).height() == 0);
    }
    // At night, they want to get out.
    client.wait(2400);
    let game = game.borrow();
    let high = game.mobs.monsters();
    let high = high.filter(|mob| mob.motion.spot.cell.y >= WATER_Y - 4);
    assert!(high.count() * 2 > game.mobs.monsters().count());
}
