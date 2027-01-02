//! Golems: how players build them, whom they fight, and what is good or bad for them.

mod common;

use common::{
    client::{Packet, Ram, SharedGame, TestClient, start_with_animals},
    site::{At, Site, above, look, put},
};
use mc_core::{
    blocks::Block,
    bytes::{Put, Reader},
    game::Player,
    gear::Gear,
    generated::feats::ADVENTURE_SUMMON_IRON_GOLEM,
    generated::ids::{
        block,
        item::*,
        packet::play::{clientbound, serverbound},
        registry::*,
    },
    herds::Species,
    mobs::{MAX_ANIMALS, Mob},
    monsters::{MAX_MONSTERS, mood},
    walking::{Motion, Spot},
};

const UP: i32 = 1;
const ATTACKS: u8 = 4;

/// A big platform where nothing comes by itself.
fn yard() -> Site {
    yard_on(&Ram::new())
}

fn yard_on(flash: &Ram) -> Site {
    let site = Site::on(flash);
    for dx in -24..=24 {
        for dz in -24..=24 {
            put(&site.game, site.beside(dx, 0, dz), block::STONE);
        }
    }
    site
}

fn all(game: &SharedGame) -> Vec<Mob> {
    let game = game.borrow();
    let all = game.mobs.list().iter().flatten();
    all.filter(|mob| mob.motion.spot.cell.y > 150)
        .copied()
        .collect()
}

fn now(site: &Site, mob: &Mob) -> Option<Mob> {
    let all = all(&site.game);
    all.into_iter().find(|other| other.id == mob.id)
}

fn with<T>(site: &Site, act: impl FnOnce(&mut Player) -> T) -> T {
    act(site.game.borrow_mut().players[0].as_mut().unwrap())
}

/// Changes an animal or a monster.
fn adjust(site: &Site, mob: &Mob, act: impl FnOnce(&mut Mob)) -> Mob {
    let mut game = site.game.borrow_mut();
    let mob = game.mobs.all_mut().find(|m| m.id == mob.id).unwrap();
    act(mob);
    *mob
}

fn allow(site: &Site, animals: usize, monsters: usize) {
    let mut game = site.game.borrow_mut();
    (game.mobs.limit, game.mobs.monster_limit) = (animals, monsters);
}

/// Lets something come out of a spawn egg on a block.
fn hatch(site: &mut Site, species: Species, at: At) -> Mob {
    allow(site, MAX_ANIMALS, MAX_MONSTERS);
    let before: Vec<u16> = all(&site.game).iter().map(|mob| mob.id).collect();
    let own = with(site, |p| p.at);
    site.client.command("gamemode creative");
    site.client.stand(above((at.0, at.1, at.2 + 2)), 0.0, 0.0);
    site.client.hold(species.egg().into());
    site.client.click(at, UP, [0.5, 1.0, 0.5]);
    site.client.hold(0);
    site.client.stand(own, 0.0, 0.0);
    site.client.command("gamemode survival");
    allow(site, 0, 0);
    let now = all(&site.game);
    let new: Vec<_> = now.iter().filter(|m| !before.contains(&m.id)).collect();
    assert_eq!(new.len(), 1, "{species:?}");
    assert_eq!(new[0].species, species);
    adjust(site, new[0], |mob| {
        mob.age = 0;
        mob.gear = Gear::default();
    })
}

/// Adds a head to what is there, on top of a block.
fn crown(site: &mut Site, on: At) -> Option<Mob> {
    crown_side(site, on, UP)
}

fn crown_side(site: &mut Site, on: At, face: i32) -> Option<Mob> {
    allow(site, MAX_ANIMALS, MAX_MONSTERS);
    site.give(36, CARVED_PUMPKIN, 1);
    site.client.click(on, face, [0.5; 3]);
    allow(site, 0, 0);
    all(&site.game)
        .into_iter()
        .find(|mob| mob.species.is_golem() && mob.dying == 0)
}

/// An iron golem that the first player has built at some place.
fn iron_golem(site: &mut Site, dx: i32, dz: i32) -> Mob {
    for (x, y) in [(0, 1), (0, 2), (-1, 2), (1, 2)] {
        put(&site.game, site.beside(dx + x, y, dz), block::IRON_BLOCK);
    }
    let body = site.beside(dx, 2, dz);
    crown(site, body).unwrap()
}

fn snow_golem(site: &mut Site, dx: i32, dz: i32) -> Mob {
    for y in [1, 2] {
        put(&site.game, site.beside(dx, y, dz), block::SNOW_BLOCK);
    }
    let body = site.beside(dx, 2, dz);
    crown(site, body).unwrap()
}

fn interact(client: &mut TestClient, mob: &Mob) {
    client.write(serverbound::INTERACT, |p| {
        p.varint(mob.id.into());
        p.varint(0); // main hand
        p.u8(0); // the middle
        p.bool(false);
    });
}

fn attack(client: &mut TestClient, mob: &Mob) {
    client.write(serverbound::ATTACK, |p| p.varint(mob.id.into()));
    client.write(serverbound::PUNCH, |_| {});
}

/// The numbers of the events that came for an animal.
fn events(packets: &[Packet], mob: &Mob) -> Vec<u8> {
    let events = packets.iter().filter(|p| p.0 == clientbound::ENTITY_EVENT);
    let events = events.map(|(_, contents)| {
        let mut p = Reader(contents);
        (p.i32().unwrap(), p.u8().unwrap())
    });
    let own = events.filter(|(id, _)| *id == i32::from(mob.id));
    own.map(|(_, event)| event).collect()
}

/// Sounds of a kind.
fn count(packets: &[Packet], sound: i32) -> usize {
    let sounds = packets.iter().filter(|p| p.0 == clientbound::SOUND);
    sounds
        .filter(|(_, contents)| Reader(contents).varint() == Some(sound + 1))
        .count()
}

/// What clients were told last about the looks of something.
fn looks(packets: &[Packet], mob: &Mob) -> Vec<u8> {
    let all = packets
        .iter()
        .filter(|p| p.0 == clientbound::SET_ENTITY_DATA);
    let mut own = all.filter_map(|(_, contents)| {
        let mut p = Reader(contents);
        (p.varint()? == i32::from(mob.id)).then(|| p.0.to_vec())
    });
    own.next_back().unwrap()
}

fn contains(data: &[u8], part: &[u8]) -> bool {
    data.windows(part.len()).any(|w| w == part)
}

fn is_snowy(site: &Site, at: At) -> bool {
    Block::of(look(&site.game, at)).default == block::SNOW
}

/// How much snow lies on the platform.
fn snow(site: &Site) -> usize {
    let all = (-24..=24).flat_map(|x| (-24..=24).map(move |z| (x, z)));
    all.filter(|&(x, z)| is_snowy(site, site.beside(x, 1, z)))
        .count()
}

#[test]
fn iron_and_a_pumpkin_become_a_golem() {
    let mut site = yard();
    let golem = iron_golem(&mut site, 0, 3);
    assert_eq!(
        (golem.species, golem.health, golem.age),
        (Species::IronGolem, 100.0, 0)
    );
    let feet = site.beside(0, 1, 3);
    let cell = golem.motion.spot.cell;
    assert_eq!((cell.x, cell.y, cell.z), feet);
    assert!(golem.is_built() && site.has_done(ADVENTURE_SUMMON_IRON_GOLEM));
    for (x, y) in [(0, 1), (0, 2), (-1, 2), (1, 2), (0, 3)] {
        assert_eq!(look(&site.game, site.beside(x, y, 3)), block::AIR);
    }
    assert_eq!(site.slot(36).count, 0);
    assert_eq!(
        site.game.borrow().pile.items().iter().flatten().count(),
        0,
        "nothing drops"
    );
    let packets = site.client.wait(3);
    let data = looks(&packets, &golem);
    assert!(contains(&data, &[16, 0, 1]), "{data:?}");
    let health = [&[9, 3][..], &100.0f32.to_be_bytes()].concat();
    assert!(contains(&data, &health), "{data:?}");
}

#[test]
fn golems_can_be_built_in_every_direction() {
    type Step = (i32, i32, i32);
    // The side of the body that the head comes to, and where that is.
    let sides: [(i32, Step); 6] = [
        (0, (0, -1, 0)),
        (1, (0, 1, 0)),
        (2, (0, 0, -1)),
        (3, (0, 0, 1)),
        (4, (-1, 0, 0)),
        (5, (1, 0, 0)),
    ];
    let arms: [Step; 3] = [(1, 0, 0), (0, 1, 0), (0, 0, 1)];
    for (face, up) in sides {
        for arm in arms {
            if (arm.0 * up.0, arm.1 * up.1, arm.2 * up.2) != (0, 0, 0) {
                continue;
            }
            for species in [Species::IronGolem, Species::SnowGolem] {
                let mut site = yard();
                let at = |site: &Site, way: Step, n: i32| {
                    site.beside(way.0 * n, 4 + way.1 * n, 3 + way.2 * n)
                };
                let (body, feet) = (at(&site, up, 0), at(&site, up, -1));
                let (material, arms) = match species {
                    Species::IronGolem => (block::IRON_BLOCK, &[1, -1][..]),
                    _ => (block::SNOW_BLOCK, &[][..]),
                };
                for place in [body, feet] {
                    put(&site.game, place, material);
                }
                for &n in arms {
                    put(&site.game, at(&site, arm, n), material);
                }
                let golem = crown_side(&mut site, body, face);
                let golem = golem.unwrap_or_else(|| panic!("{species:?} {up:?} {arm:?}"));
                assert_eq!(golem.species, species, "{up:?} {arm:?}");
                let cell = golem.motion.spot.cell;
                assert_eq!((cell.x, cell.y, cell.z), feet);
                assert_eq!(look(&site.game, body), block::AIR);
            }
        }
    }
}

#[test]
fn something_wrong_is_just_blocks() {
    let iron = [(0, 1), (0, 2), (-1, 2), (1, 2)];
    // Everywhere beside the head and the feet has to be air.
    for (x, y) in [(-1, 1), (1, 1), (-1, 3), (1, 3)] {
        let mut site = yard();
        for (x, y) in iron {
            put(&site.game, site.beside(x, y, 3), block::IRON_BLOCK);
        }
        put(&site.game, site.beside(x, y, 3), block::GLASS);
        let body = site.beside(0, 2, 3);
        assert!(crown(&mut site, body).is_none(), "{x} {y}");
        assert_eq!(look(&site.game, body), block::IRON_BLOCK);
    }
    // One block that is missing, or of something else.
    for (x, y) in iron {
        let mut site = yard();
        for (x, y) in iron {
            put(&site.game, site.beside(x, y, 3), block::IRON_BLOCK);
        }
        let wrong = if (x, y) == (0, 2) {
            block::SNOW_BLOCK
        } else {
            block::AIR
        };
        put(&site.game, site.beside(x, y, 3), wrong);
        let body = site.beside(0, 2, 3);
        assert!(crown(&mut site, body).is_none());
    }
    // The head has to come last.
    let mut site = yard();
    put(&site.game, site.beside(0, 1, 3), block::SNOW_BLOCK);
    put(&site.game, site.beside(0, 3, 3), block::CARVED_PUMPKIN);
    allow(&site, MAX_ANIMALS, 0);
    site.give(36, SNOW_BLOCK, 1);
    let feet = site.beside(0, 1, 3);
    site.client.click(feet, UP, [0.5, 1.0, 0.5]);
    assert_eq!(look(&site.game, site.beside(0, 2, 3)), block::SNOW_BLOCK);
    assert!(all(&site.game).is_empty());
}

#[test]
fn a_pumpkin_can_be_carved_in_place() {
    let mut site = yard();
    for (y, state) in [
        (1, block::SNOW_BLOCK),
        (2, block::SNOW_BLOCK),
        (3, block::PUMPKIN),
    ] {
        put(&site.game, site.beside(0, y, 2), state);
    }
    allow(&site, MAX_ANIMALS, 0);
    site.give(36, SHEARS, 1);
    let head = site.beside(0, 3, 2);
    site.client.click(head, 2, [0.5, 0.5, 0.0]);
    let golems = all(&site.game);
    assert_eq!(golems.len(), 1);
    assert_eq!(golems[0].species, Species::SnowGolem);

    let mut site = yard();
    for y in [1, 2] {
        put(&site.game, site.beside(0, y, 3), block::SNOW_BLOCK);
    }
    allow(&site, MAX_ANIMALS, 0);
    site.give(36, JACK_O_LANTERN, 1);
    let body = site.beside(0, 2, 3);
    site.client.click(body, UP, [0.5, 1.0, 0.5]);
    assert_eq!(all(&site.game).len(), 1);
}

#[test]
fn iron_golems_throw_monsters_up() {
    let mut site = yard();
    site.client.command("gamemode creative");
    let golem = iron_golem(&mut site, 0, 4);
    let at = site.beside(0, 0, 10);
    let husk = hatch(&mut site, Species::Husk, at);
    site.client.command("gamemode creative");
    adjust(&site, &husk, |husk| husk.health = 100.0);
    site.client.read();
    let (mut packets, mut before, mut highest) = (Vec::new(), 100.0, 0.0f64);
    let mut blows = Vec::new();
    for _ in 0..400 {
        packets.extend(site.client.wait(1));
        let Some(zombie) = now(&site, &husk).filter(|husk| husk.dying == 0) else {
            break;
        };
        if zombie.health < before {
            blows.push(before - zombie.health);
            before = zombie.health;
        }
        highest = highest.max(zombie.motion.spot.exact()[1] - f64::from(site.floor.1));
    }
    // A zombie has two points of armour, which are worth less against strong blows.
    assert!(blows.len() >= 4, "{blows:?}");
    assert!(
        blows.iter().all(|blow| (6.9..=21.5).contains(blow)),
        "{blows:?}"
    );
    assert!(blows.iter().any(|blow| *blow > 10.0), "{blows:?}");
    assert!(highest > 2.5, "{highest}");
    let told = events(&packets, &golem);
    let swings = told.iter().filter(|event| **event == ATTACKS).count();
    assert!(swings >= blows.len());
    assert_eq!(count(&packets, SOUND_IRON_GOLEM_ATTACK), swings);
    // The zombie has fought back.
    let golem = now(&site, &golem).unwrap();
    assert!(golem.health < 100.0);
    assert!(golem.health > 70.0, "{}", golem.health);
}

#[test]
fn iron_golems_leave_creepers_alone() {
    let mut site = yard();
    let golem = iron_golem(&mut site, 0, 4);
    let at = site.beside(0, 0, 9);
    let creeper = hatch(&mut site, Species::Creeper, at);
    site.client.command("gamemode creative");
    let mut moved = 0.0f32;
    for _ in 0..200 {
        site.client.wait(1);
        let speed = now(&site, &golem).unwrap().motion.speed;
        moved = moved.max(speed[0].hypot(speed[2]));
    }
    assert_eq!(now(&site, &creeper).unwrap().health, 20.0);
    // It only walks around slowly.
    assert!(moved < 0.1, "{moved}");
}

#[test]
fn iron_repairs_them() {
    let mut site = yard();
    let golem = iron_golem(&mut site, 0, 2);
    site.give(36, IRON_INGOT, 4);
    interact(&mut site.client, &golem);
    assert_eq!(site.slot(36).count, 4, "nothing to repair");
    adjust(&site, &golem, |golem| golem.health = 60.0);
    site.client.read();
    interact(&mut site.client, &golem);
    assert_eq!(now(&site, &golem).unwrap().health, 85.0);
    assert_eq!(site.slot(36).count, 3);
    let packets = site.client.wait(2);
    assert_eq!(count(&packets, SOUND_IRON_GOLEM_REPAIR), 1);
    let health = [&[9, 3][..], &85.0f32.to_be_bytes()].concat();
    assert!(contains(&looks(&packets, &golem), &health));
    interact(&mut site.client, &golem);
    assert_eq!(now(&site, &golem).unwrap().health, 100.0);
}

#[test]
fn only_strangers_hit_back() {
    for is_built in [true, false] {
        let mut site = yard();
        let golem = match is_built {
            true => iron_golem(&mut site, 0, 3),
            false => {
                let at = site.beside(0, 0, 3);
                hatch(&mut site, Species::IronGolem, at)
            }
        };
        assert_eq!(golem.is_built(), is_built);
        with(&site, |p| p.body.food = 17);
        site.give(36, IRON_SWORD, 1);
        site.client.wait(20);
        let (mut packets, mut blows) = (Vec::new(), 0);
        let spot = now(&site, &golem).unwrap().motion.spot;
        for _ in 0..6 {
            let at = now(&site, &golem).unwrap().motion.spot.exact();
            let floor = f64::from(site.floor.1) + 1.0;
            if site.health().0 == 20.0 {
                site.client.stand([at[0], floor, at[2] - 2.0], 0.0, 0.0);
                attack(&mut site.client, &golem);
                blows += 1;
            }
            packets.extend(site.client.wait(15));
        }
        let hurt = now(&site, &golem).unwrap();
        assert!(hurt.health < 100.0);
        // Nothing moves them, but they make a noise when they get cracks.
        if is_built {
            assert_eq!(site.health().0, 20.0);
            assert_eq!((hurt.health, blows), (64.0, 6));
            assert_eq!(count(&packets, SOUND_IRON_GOLEM_DAMAGE), 1);
            assert!(hurt.motion.spot.square_to(&spot) < 9.0);
        } else {
            assert!(site.health().0 < 14.0, "{}", site.health().0);
        }
    }
}

#[test]
fn monsters_fight_iron_golems_until_a_player_comes() {
    let mut site = yard();
    site.client.command("gamemode creative");
    let at = site.beside(0, 0, 10);
    let husk = hatch(&mut site, Species::Husk, at);
    site.client.command("gamemode creative");
    let golem = iron_golem(&mut site, 0, 3);
    // This one can't come closer by itself.
    let hold = |site: &Site| {
        let home = site.beside(0, 1, 3);
        adjust(site, &golem, |golem| {
            golem.health = 100.0;
            let at = mc_core::blocks::Pos {
                x: home.0,
                y: home.1,
                z: home.2,
            };
            golem.motion = Motion::new(Spot::on(at));
        });
    };
    for _ in 0..40 {
        site.client.wait(1);
        hold(&site);
    }
    let near = now(&site, &husk).unwrap();
    assert!(near.is_in(mood::ATTACKS) || near.motion.spot.part[2] != 0.5);
    let start = site.beside(0, 1, 10);
    assert!(near.motion.spot.cell.z < start.2, "{near:?}");

    // Now there is a player on the other side.
    site.client.stand(above(site.beside(0, 0, 20)), 0.0, 0.0);
    site.client.command("gamemode survival");
    let before = now(&site, &husk).unwrap().motion.spot.cell.z;
    for _ in 0..60 {
        site.client.wait(1);
        hold(&site);
        adjust(&site, &husk, |husk| husk.health = 20.0);
    }
    let after = now(&site, &husk).unwrap().motion.spot.cell.z;
    assert!(after > before + 2, "{before} {after}");
}

#[test]
fn snow_golems_throw_snowballs() {
    let mut site = yard();
    let golem = snow_golem(&mut site, 0, 3);
    assert_eq!((golem.species, golem.health), (Species::SnowGolem, 4.0));
    assert!(!site.has_done(ADVENTURE_SUMMON_IRON_GOLEM));
    let data = looks(&site.client.wait(3), &golem);
    assert!(contains(&data, &[16, 0, 16]), "{data:?}");

    let at = site.beside(0, 0, 7);
    let husk = hatch(&mut site, Species::Husk, at);
    site.client.command("gamemode creative");
    site.client.read();
    let (mut packets, mut hits, mut is_angry) = (Vec::new(), 0, false);
    let mut before = now(&site, &husk).unwrap().motion.speed;
    for _ in 0..200 {
        packets.extend(site.client.wait(1));
        let husk = now(&site, &husk).unwrap();
        is_angry |= husk.is_in(mood::ATTACKS);
        let speed = husk.motion.speed;
        hits += usize::from(speed[2] - before[2] > 0.1);
        before = speed;
        adjust(&site, &golem, |golem| golem.health = 4.0);
    }
    let husk = now(&site, &husk).unwrap();
    assert_eq!(husk.health, 20.0, "snow doesn't hurt");
    let thrown = count(&packets, SOUND_SNOW_GOLEM_SHOOT);
    assert!((5..=10).contains(&thrown), "{thrown}");
    assert!(hits >= 2, "{hits}");
    // But nobody likes it.
    assert!(is_angry);
}

#[test]
fn snow_golems_leave_snow_behind() {
    let mut site = yard();
    let golem = snow_golem(&mut site, 0, 3);
    site.client.wait(5);
    assert!(is_snowy(&site, site.beside(0, 1, 3)));
    site.client.wait(600);
    let trail = snow(&site);
    assert!(trail > 10, "{trail}");
    site.client.command("gamerule mob_griefing false");
    for x in -24..=24 {
        for z in -24..=24 {
            put(&site.game, site.beside(x, 1, z), block::AIR);
        }
    }
    site.client.wait(300);
    assert_eq!(snow(&site), 0);

    // Water is bad for them, and so is rain.
    assert_eq!(now(&site, &golem).unwrap().health, 4.0);
    site.client.command("weather rain");
    site.client.wait(30);
    let wet = now(&site, &golem).unwrap();
    assert!(wet.health < 4.0);
    site.client.wait(40);
    let gone = now(&site, &golem);
    assert!(gone.is_none_or(|golem| golem.dying > 0));
}

#[test]
fn deserts_are_too_hot_for_snow() {
    let mut site = yard();
    let golem = snow_golem(&mut site, 0, 3);
    let sand = {
        let game = site.game.borrow();
        let terrain = &game.world.terrain;
        let spots = (-60..60).flat_map(|x| (-60..60).map(move |z| (x * 16, z * 16)));
        let mut spots =
            spots.filter(|&(x, z)| terrain.column(x, z).kind == mc_core::terrain::Kind::Desert);
        spots.next().expect("a desert")
    };
    let hot = mc_core::blocks::Pos {
        x: sand.0,
        y: 210,
        z: sand.1,
    };
    adjust(&site, &golem, |golem| {
        golem.motion = Motion::new(Spot::on(hot))
    });
    for _ in 0..11 {
        let Some(golem) = now(&site, &golem) else {
            return; // it was so far away that it is stored again
        };
        if golem.health < 4.0 {
            return;
        }
        site.client.wait(1);
    }
    panic!("it doesn't melt");
}

#[test]
fn shears_take_the_head_off() {
    let mut site = yard();
    let golem = snow_golem(&mut site, 0, 2);
    site.give(36, SHEARS, 1);
    site.client.read();
    interact(&mut site.client, &golem);
    assert_eq!(site.slot(36).damage, 1);
    let packets = site.client.wait(2);
    assert_eq!(count(&packets, SOUND_SNOW_GOLEM_SHEAR), 1);
    assert!(contains(&looks(&packets, &golem), &[16, 0, 0]));
    let drops: Vec<_> = site
        .game
        .borrow()
        .pile
        .items()
        .iter()
        .flatten()
        .map(|d| d.stack)
        .collect();
    assert_eq!(drops.len(), 1);
    assert_eq!((drops[0].item, drops[0].count), (CARVED_PUMPKIN, 1));
    interact(&mut site.client, &golem);
    assert_eq!(site.slot(36).damage, 1, "only once");
}

#[test]
fn golems_dont_mind_falls_and_leave_iron() {
    let mut site = yard();
    let golem = iron_golem(&mut site, 0, 4);
    adjust(&site, &golem, |golem| golem.motion.spot.rise(20.0));
    adjust(&site, &golem, |golem| golem.motion.on_ground = false);
    site.client.wait(80);
    let landed = now(&site, &golem).unwrap();
    assert!(landed.motion.on_ground);
    assert_eq!(landed.health, 100.0);

    adjust(&site, &golem, |golem| golem.health = 1.0);
    let at = now(&site, &golem).unwrap().motion.spot.exact();
    let floor = f64::from(site.floor.1) + 1.0;
    site.client.stand([at[0], floor, at[2] - 3.5], 0.0, 0.0);
    attack(&mut site.client, &golem);
    let game = site.game.borrow();
    let drops: Vec<_> = game
        .pile
        .items()
        .iter()
        .flatten()
        .map(|drop| drop.stack)
        .collect();
    let iron = drops.iter().filter(|stack| stack.item == IRON_INGOT);
    let iron: u32 = iron.map(|stack| u32::from(stack.count)).sum();
    assert!((3..=5).contains(&iron), "{drops:?}");
    assert!(drops.iter().all(|s| matches!(s.item, IRON_INGOT | POPPY)));
    assert_eq!(
        game.orbs.list().iter().flatten().count(),
        0,
        "no experience"
    );
}

#[test]
fn golems_are_remembered() {
    let flash = Ram::new();
    let (iron, snow);
    {
        let mut site = yard_on(&flash);
        iron = iron_golem(&mut site, 0, 4);
        adjust(&site, &iron, |golem| golem.health = 71.0);
        for y in [1, 2] {
            put(&site.game, site.beside(2, y, 0), block::SNOW_BLOCK);
        }
        allow(&site, MAX_ANIMALS, 0);
        site.give(36, CARVED_PUMPKIN, 1);
        let body = site.beside(2, 2, 0);
        site.client.click(body, UP, [0.5, 1.0, 0.5]);
        allow(&site, 0, 0);
        let all = all(&site.game);
        snow = *all
            .iter()
            .find(|m| m.species == Species::SnowGolem)
            .unwrap();
        site.give(36, SHEARS, 1);
        interact(&mut site.client, &snow);
        site.game.borrow_mut().store_all();
    }
    let game = start_with_animals(&flash);
    let mut client = TestClient::enter(&game, "Tester_1");
    client.wait(200);
    let all = all(&game);
    let find = |species| *all.iter().find(|mob| mob.species == species).unwrap();
    let again = find(Species::IronGolem);
    assert_eq!((again.health, again.is_built()), (71.0, true));
    let again = find(Species::SnowGolem);
    assert_eq!((again.health, again.coat.sheared), (4.0, true));
}

#[test]
fn there_is_always_space_for_a_golem() {
    let mut site = yard();
    site.client.command("gamemode creative");
    // As many cows as there can be, most of them far away.
    allow(&site, MAX_ANIMALS, 0);
    site.client.hold(COW_SPAWN_EGG.into());
    // No more than 31 fit into the memory of a region.
    for i in 0..MAX_ANIMALS as i32 {
        let side = if i % 2 == 0 { -20 } else { 20 };
        site.client
            .stand(above(site.beside(side, 0, -22)), 0.0, 0.0);
        let at = site.beside(side, 0, -20);
        site.client.click(at, UP, [0.5, 1.0, 0.5]);
    }
    assert_eq!(site.game.borrow().mobs.animals().count(), MAX_ANIMALS);
    // Close to the player, nobody vanishes.
    site.client.stand(above(site.beside(0, 0, 0)), 0.0, 0.0);
    for (x, y) in [(0, 1), (0, 2), (-1, 2), (1, 2)] {
        put(&site.game, site.beside(x, y, 3), block::IRON_BLOCK);
    }
    let body = site.beside(0, 2, 3);
    allow(&site, MAX_ANIMALS, 0);
    site.client.hold(CARVED_PUMPKIN.into());
    site.client.click(body, UP, [0.5, 1.0, 0.5]);
    assert_eq!(look(&site.game, body), block::IRON_BLOCK);
    // But further away, nobody notices.
    put(&site.game, site.beside(0, 3, 3), block::AIR);
    site.client.stand(above(site.beside(0, 0, 22)), 0.0, 0.0);
    for (x, y) in [(0, 1), (0, 2), (-1, 2), (1, 2)] {
        put(&site.game, site.beside(x, y, 20), block::IRON_BLOCK);
    }
    let body = site.beside(0, 2, 20);
    site.client.click(body, UP, [0.5, 1.0, 0.5]);
    assert_eq!(look(&site.game, body), block::AIR);
    let game = site.game.borrow();
    let golems = game.mobs.animals().filter(|mob| mob.species.is_golem());
    assert_eq!(golems.count(), 1);
}
