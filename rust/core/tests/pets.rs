//! Wolves and cats: how they are tamed, what they do for their owners, and whom they hunt.

mod common;

use common::{
    client::{Packet, Ram, SharedGame, TestClient, start_with_animals},
    site::{At, Site, above, put},
};
use mc_core::{
    bytes::{Put, Reader},
    game::Player,
    gear::Gear,
    generated::feats::{ADVENTURE_KILL_A_MOB, ADVENTURE_ROOT, HUSBANDRY_TAME_AN_ANIMAL},
    generated::ids::{
        block,
        item::*,
        packet::play::{clientbound, serverbound},
        registry::*,
    },
    herds::{Species, colour},
    mobs::{MAX_ANIMALS, Mob},
    monsters::{MAX_MONSTERS, mood},
    pets::mark,
    walking::{Motion, Spot},
};

const UP: i32 = 1;
const HEARTS: u8 = 7;
const SMOKE: u8 = 6;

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

/// Lets something come out of a spawn egg on a block.
fn hatch(site: &mut Site, species: Species, at: At) -> Mob {
    let limits = |site: &Site, animals, monsters| {
        let mut game = site.game.borrow_mut();
        (game.mobs.limit, game.mobs.monster_limit) = (animals, monsters);
    };
    limits(site, MAX_ANIMALS, MAX_MONSTERS);
    let before: Vec<u16> = all(&site.game).iter().map(|mob| mob.id).collect();
    let own = with(site, |p| p.at);
    site.client.command("gamemode creative");
    site.client.stand(above((at.0, at.1, at.2 + 2)), 0.0, 0.0);
    site.client.hold(species.egg().into());
    site.client.click(at, UP, [0.5, 1.0, 0.5]);
    site.client.hold(0);
    site.client.stand(own, 0.0, 0.0);
    site.client.command("gamemode survival");
    limits(site, 0, 0);
    let now = all(&site.game);
    let new: Vec<_> = now.iter().filter(|m| !before.contains(&m.id)).collect();
    assert_eq!(new.len(), 1, "{species:?}");
    assert_eq!(new[0].species, species);
    adjust(site, new[0], |mob| {
        // Young zombies and armour would only disturb.
        mob.age = 0;
        if species == Species::Zombie {
            mob.gear = Gear::default();
        }
    })
}

/// A wolf or cat that belongs to the first player, and stands.
fn pet(site: &mut Site, species: Species, at: At) -> Mob {
    let pet = hatch(site, species, at);
    let owner = with(site, |p| mark(&p.name));
    adjust(site, &pet, |pet| {
        pet.bond.owner = owner;
        if species == Species::Wolf {
            pet.health = 40.0;
        }
    })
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

/// How far something is from the first player.
fn away(site: &Site, mob: &Mob) -> f32 {
    let at = Spot::new(with(site, |p| p.at));
    let mob = now(site, mob).unwrap();
    mob.motion.spot.square_to(&at).sqrt()
}

fn hunts(site: &Site, mob: &Mob) -> bool {
    now(site, mob).unwrap().is_in(mood::ATTACKS)
}

#[test]
fn bones_tame_wolves() {
    let mut site = yard();
    let at = site.beside(1, 0, 1);
    let wolf = hatch(&mut site, Species::Wolf, at);
    assert_eq!((wolf.bond.owner, wolf.health), (0, 8.0));
    assert_eq!(i32::from(wolf.bond.variant), WOLF_WOODS);
    site.give(36, BEEF, 1);
    interact(&mut site.client, &wolf);
    assert_eq!(now(&site, &wolf).unwrap().bond.owner, 0, "no beef");

    site.give(36, BONE, 64);
    let mut refused = 0;
    let tame = loop {
        interact(&mut site.client, &wolf);
        let told = events(&site.client.wait(1), &wolf);
        let mob = now(&site, &wolf).unwrap();
        match mob.bond.owner {
            0 => assert!(told.contains(&SMOKE), "{told:?}"),
            _ => assert!(told.contains(&HEARTS), "{told:?}"),
        }
        if mob.bond.owner != 0 {
            break mob;
        }
        refused += 1;
    };
    assert!(refused < 30, "one in three");
    assert_eq!(u32::from(site.slot(36).count), 63 - refused);
    assert_eq!((tame.health, tame.coat.colour), (40.0, colour::RED));
    assert!(tame.bond.waits && site.has_done(HUSBANDRY_TAME_AN_ANIMAL));
    site.client.wait(5);
    assert!(now(&site, &wolf).unwrap().bond.sits);

    // Bones are of no more use, but a click lets it get up again.
    interact(&mut site.client, &wolf);
    site.client.wait(3);
    let mob = now(&site, &wolf).unwrap();
    assert!(!mob.bond.waits && !mob.bond.sits);
    assert_eq!(u32::from(site.slot(36).count), 63 - refused);
}

#[test]
fn fish_tames_cats() {
    let mut site = yard();
    let at = site.beside(1, 0, 1);
    let mut kinds = std::collections::BTreeSet::new();
    for _ in 0..30 {
        let cat = hatch(&mut site, Species::Cat, at);
        assert!((CAT_BLACK..=CAT_WHITE).contains(&cat.bond.variant.into()));
        kinds.insert(cat.bond.variant);
        adjust(&site, &cat, |cat| cat.dying = 1);
        site.client.wait(25);
    }
    assert!(kinds.len() > 5, "{kinds:?}");
    let cat = hatch(&mut site, Species::Cat, at);
    site.give(36, BONE, 1);
    interact(&mut site.client, &cat);
    assert_eq!(site.slot(36).count, 1);
    site.give(36, COD, 64);
    for _ in 0..40 {
        interact(&mut site.client, &cat);
        site.client.wait(1);
        if now(&site, &cat).unwrap().bond.owner != 0 {
            break;
        }
    }
    let tame = now(&site, &cat).unwrap();
    assert_ne!(tame.bond.owner, 0);
    assert!(tame.bond.waits);
    assert_eq!(tame.health, 10.0);
}

#[test]
fn only_owners_command_pets() {
    let mut site = yard();
    let at = site.beside(1, 0, 1);
    let wolf = pet(&mut site, Species::Wolf, at);
    let mut other = TestClient::enter(&site.game, "Tester_2");
    other.command("gamemode survival");
    other.stand(above(site.beside(2, 0, 2)), 0.0, 0.0);
    let give = |slot: usize, item: u16| {
        let mut game = site.game.borrow_mut();
        let inventory = &mut game.players[slot].as_mut().unwrap().inventory;
        inventory.put(36, mc_core::inventory::Stack::new(item.into(), 2));
    };
    let left = |slot: usize| {
        let game = site.game.borrow();
        game.players[slot].as_ref().unwrap().inventory.get(36).count
    };
    let blue = (BLUE_DYE - WHITE_DYE) as u8;
    give(1, BLUE_DYE);
    interact(&mut other, &wolf);
    let mob = now(&site, &wolf).unwrap();
    assert!(!mob.bond.waits && mob.coat.colour == colour::RED && left(1) == 2);
    give(0, BLUE_DYE);
    interact(&mut site.client, &wolf);
    interact(&mut site.client, &wolf);
    let mob = now(&site, &wolf).unwrap();
    assert!(!mob.bond.waits && mob.coat.colour == blue && left(0) == 1);

    // Everybody can feed a wolf that was hurt. Beef gives 3, and wolves get twice as much.
    adjust(&site, &wolf, |wolf| wolf.health = 20.0);
    give(1, BEEF);
    interact(&mut other, &wolf);
    assert_eq!((now(&site, &wolf).unwrap().health, left(1)), (26.0, 1));
    adjust(&site, &wolf, |wolf| wolf.health = 39.0);
    interact(&mut other, &wolf);
    assert_eq!((now(&site, &wolf).unwrap().health, left(1)), (40.0, 0));

    // Stew leaves the bowl.
    adjust(&site, &wolf, |wolf| wolf.health = 20.0);
    let mut game = site.game.borrow_mut();
    let inventory = &mut game.players[1].as_mut().unwrap().inventory;
    inventory.put(36, mc_core::inventory::Stack::one(RABBIT_STEW));
    drop(game);
    interact(&mut other, &wolf);
    let game = site.game.borrow();
    let item = game.players[1].as_ref().unwrap().inventory.get(36).item;
    assert_eq!(item, BOWL);
}

#[test]
fn pets_follow_their_owners() {
    for species in [Species::Wolf, Species::Cat] {
        let mut site = yard();
        let at = site.beside(1, 0, 1);
        let animal = pet(&mut site, species, at);
        site.client.stand(above(site.beside(11, 0, 1)), 0.0, 0.0);
        site.client.wait(120);
        assert!(away(&site, &animal) < 10.0, "it comes");
        // Further away it just appears.
        site.client.stand(above(site.beside(-20, 0, -20)), 0.0, 0.0);
        site.client.wait(40);
        let far = away(&site, &animal);
        assert!((1.0..6.0).contains(&far), "{far}");

        // One that sits stays where it is.
        interact(&mut site.client, &animal);
        site.client.wait(10);
        let before = now(&site, &animal).unwrap();
        assert!(before.bond.sits);
        site.client.stand(above(site.beside(20, 0, 20)), 0.0, 0.0);
        site.client.wait(100);
        let after = now(&site, &animal).unwrap();
        assert_eq!(after.motion.spot, before.motion.spot);
        // It looks around now and then.
        assert!(after.bond.sits);
    }
}

#[test]
fn pets_sit_while_nobody_is_there() {
    let mut site = yard();
    let at = site.beside(1, 0, 1);
    let wolf = pet(&mut site, Species::Wolf, at);
    adjust(&site, &wolf, |wolf| wolf.bond.owner ^= 1);
    site.client.wait(10);
    let mob = now(&site, &wolf).unwrap();
    assert!(mob.bond.sits && !mob.bond.waits);
    adjust(&site, &wolf, |wolf| wolf.bond.owner ^= 1);
    site.client.wait(4);
    assert!(!now(&site, &wolf).unwrap().bond.sits);
}

#[test]
fn young_pets_have_both_colours() {
    let mut site = yard();
    let places = [site.beside(1, 0, 1), site.beside(2, 0, 1)];
    let parents = places.map(|at| pet(&mut site, Species::Wolf, at));
    let [red, yellow] = [RED_DYE, YELLOW_DYE].map(|dye| (dye - WHITE_DYE) as u8);
    for (parent, colour) in parents.iter().zip([red, yellow]) {
        adjust(&site, parent, |mob| mob.coat.colour = colour);
    }
    site.game.borrow_mut().mobs.limit = MAX_ANIMALS;
    site.give(36, COOKED_BEEF, 2);
    for parent in &parents {
        interact(&mut site.client, parent);
    }
    assert_eq!(site.slot(36).count, 0);
    site.client.wait(160);
    let wolves = all(&site.game);
    assert_eq!(wolves.len(), 3);
    let child = wolves.iter().find(|wolf| wolf.is_young()).unwrap();
    assert_eq!(child.coat.colour, (ORANGE_DYE - WHITE_DYE) as u8);
    assert_eq!(child.bond.owner, with(&site, |p| mark(&p.name)));
    assert!(!child.bond.waits && child.health == 40.0);

    // Wild ones don't even look at each other.
    let wild = places.map(|at| hatch(&mut site, Species::Wolf, at));
    site.game.borrow_mut().mobs.limit = MAX_ANIMALS;
    site.give(36, COOKED_BEEF, 2);
    for wolf in &wild {
        interact(&mut site.client, wolf);
    }
    site.client.wait(160);
    assert_eq!(all(&site.game).len(), 5);
}

#[test]
fn wolves_hunt_sheep_and_skeletons() {
    for (prey, is_tame, expected) in [
        (Species::Sheep, false, true),
        (Species::Sheep, true, false),
        (Species::Cow, false, false),
        (Species::Skeleton, true, true),
        (Species::Zombie, true, false),
    ] {
        let mut site = yard();
        site.client.command("gamemode creative");
        site.client.command("time set midnight");
        let (at, other) = (site.beside(1, 0, 1), site.beside(7, 0, 1));
        let wolf = match is_tame {
            true => pet(&mut site, Species::Wolf, at),
            false => hatch(&mut site, Species::Wolf, at),
        };
        let prey = hatch(&mut site, prey, other);
        site.client.command("gamemode creative");
        let mut has_hunted = false;
        for _ in 0..300 {
            site.client.wait(1);
            has_hunted |= now(&site, &wolf).is_some_and(|wolf| wolf.is_in(mood::ATTACKS));
        }
        assert_eq!(has_hunted, expected, "{:?}", prey.species);
        let hurt = now(&site, &prey).is_none_or(|now| now.health < prey.health);
        assert_eq!(hurt, expected, "{:?}", prey.species);
        if prey.species == Species::Sheep && expected {
            assert!(now(&site, &prey).is_none(), "8 health, and 4 per bite");
            assert!(!hunts(&site, &wolf), "calm again");
        }
    }
}

#[test]
fn wolves_bite_back() {
    let mut site = yard();
    let places = [site.beside(1, 0, 1), site.beside(5, 0, 5)];
    let [wolf, friend] = places.map(|at| hatch(&mut site, Species::Wolf, at));
    attack(&mut site.client, &wolf);
    site.client.wait(4);
    assert!(hunts(&site, &wolf) && hunts(&site, &friend));
    site.client.wait(60);
    assert!(site.health().0 < 20.0);

    // The own one doesn't mind.
    let mut site = yard();
    let at = site.beside(1, 0, 1);
    let tame = pet(&mut site, Species::Wolf, at);
    interact(&mut site.client, &tame);
    site.client.wait(4);
    assert!(now(&site, &tame).unwrap().bond.sits);
    attack(&mut site.client, &tame);
    site.client.wait(40);
    let mob = now(&site, &tame).unwrap();
    assert!(!mob.is_in(mood::ATTACKS) && mob.health < 40.0);
    assert!(!mob.bond.sits && site.health().0 == 20.0);
}

#[test]
fn wolves_help_their_owners() {
    // With what the owner attacks, ...
    let mut site = yard();
    let (at, other) = (site.beside(-3, 0, 1), site.beside(2, 0, 0));
    let wolf = pet(&mut site, Species::Wolf, at);
    let cow = hatch(&mut site, Species::Cow, other);
    attack(&mut site.client, &cow);
    site.client.wait(3);
    assert!(hunts(&site, &wolf));
    site.client.wait(160);
    assert!(now(&site, &cow).is_none());
    let things = site.game.borrow();
    assert!(site.has_done(ADVENTURE_ROOT) && !site.has_done(ADVENTURE_KILL_A_MOB));
    let orbs = things.orbs.list().iter().flatten().count();
    assert!(orbs > 0, "as if the owner had done it");
    drop(things);

    // ... and against what attacks the owner.
    let mut site = yard();
    site.client.command("time set midnight");
    let (at, other) = (site.beside(-3, 0, 1), site.beside(2, 0, 0));
    let wolf = pet(&mut site, Species::Wolf, at);
    let zombie = hatch(&mut site, Species::Zombie, other);
    site.client.wait(60);
    assert!(site.health().0 < 20.0);
    assert!(hunts(&site, &wolf));
    site.client.wait(300);
    assert!(now(&site, &zombie).is_none());
    assert!(site.has_done(ADVENTURE_KILL_A_MOB));
    assert!(now(&site, &wolf).is_some());

    // But they know better than to bite creepers.
    let mut site = yard();
    let (at, other) = (site.beside(-3, 0, 1), site.beside(2, 0, 0));
    let wolf = pet(&mut site, Species::Wolf, at);
    let creeper = hatch(&mut site, Species::Creeper, other);
    attack(&mut site.client, &creeper);
    site.client.wait(3);
    assert!(!hunts(&site, &wolf));
}

#[test]
fn wolves_fight_for_their_owners_against_others() {
    let mut site = yard();
    let mut other = TestClient::enter(&site.game, "Tester_2");
    other.command("gamemode survival");
    other.stand(above(site.beside(0, 0, 2)), 180.0, 0.0);
    let at = site.beside(-3, 0, 1);
    let wolf = pet(&mut site, Species::Wolf, at);
    let (own, id) = {
        let game = site.game.borrow();
        let id = |i: usize| game.players[i].as_ref().unwrap().id;
        (id(0), id(1))
    };
    let health = |i: usize| {
        let game = site.game.borrow();
        game.players[i].as_ref().unwrap().body.health
    };
    other.now = site.client.now;
    other.write(serverbound::ATTACK, |p| p.varint(own));
    other.write(serverbound::PUNCH, |_| {});
    assert!(health(0) < 20.0);
    for _ in 0..60 {
        site.client.wait(1);
        other.now = site.client.now;
        other.read();
        other.write(serverbound::KEEP_ALIVE, |p| p.i64(0));
    }
    assert!(id != own && health(1) < 20.0, "{}", health(1));
    assert!(now(&site, &wolf).is_some());
}

#[test]
fn creepers_fear_cats() {
    let mut site = yard();
    site.client.command("time set midnight");
    let at = site.beside(1, 0, 1);
    let cat = pet(&mut site, Species::Cat, at);
    interact(&mut site.client, &cat);
    let at = site.beside(4, 0, 1);
    let creeper = hatch(&mut site, Species::Creeper, at);
    for _ in 0..200 {
        site.client.wait(1);
        assert!(!now(&site, &creeper).unwrap().is_in(mood::SWELLS));
    }
    let (cat, creeper) = (now(&site, &cat).unwrap(), now(&site, &creeper).unwrap());
    let far = cat.motion.spot.square_to(&creeper.motion.spot).sqrt();
    assert!(far > 4.0, "{far}");
    assert_eq!(site.health().0, 20.0);
}

#[test]
fn stray_cats_are_shy() {
    let mut site = yard();
    let at = site.beside(3, 0, 1);
    let cat = hatch(&mut site, Species::Cat, at);
    site.client.wait(100);
    let far = away(&site, &cat);
    assert!(far > 7.0, "{far}");
    // Fish changes that, if it is close enough to smell it.
    site.give(36, COD, 1);
    let place = above(site.beside(7, 0, 1));
    adjust(&site, &cat, |mob| {
        mob.motion.spot = Spot::new(place);
        mob.give_up();
    });
    let mut nearest = far;
    for _ in 0..600 {
        site.client.wait(1);
        nearest = nearest.min(away(&site, &cat));
    }
    assert!(nearest < 3.5, "{nearest}");
}

#[test]
fn cats_land_on_their_feet() {
    let mut site = yard();
    let places = [site.beside(1, 0, 1), site.beside(3, 0, 1)];
    let kinds = [Species::Cat, Species::Wolf];
    let mut left = kinds.into_iter().zip(places).map(|(species, at)| {
        let mob = pet(&mut site, species, at);
        adjust(&site, &mob, |mob| {
            let (x, y, z) = at;
            mob.motion = Motion::new(Spot::new(above((x, y + 8, z))));
        });
        let most = mob.health;
        site.client.wait(60);
        most - now(&site, &mob).unwrap().health
    });
    assert_eq!(left.next(), Some(0.0));
    assert_eq!(left.next(), Some(5.0), "8 blocks, and 3 are free");
}

#[test]
fn pets_are_remembered() {
    let flash = Ram::new();
    let mut site = yard_on(&flash);
    let wolf_at = site.beside(1, 0, 1);
    let cat_at = site.beside(-1, 0, 1);
    let wolf = pet(&mut site, Species::Wolf, wolf_at);
    let cat = pet(&mut site, Species::Cat, cat_at);
    site.give(36, LIME_DYE, 2);
    for animal in [&wolf, &cat] {
        interact(&mut site.client, animal);
    }
    adjust(&site, &wolf, |wolf| wolf.health = 31.5);
    site.give(36, 0, 0);
    for animal in [&wolf, &cat] {
        interact(&mut site.client, animal);
    }
    site.client.wait(5);
    let before = [&wolf, &cat].map(|mob| now(&site, mob).unwrap());
    drop(site);

    let game = start_with_animals(&flash);
    let mut client = TestClient::enter(&game, "Tester_1");
    client.wait(80);
    for old in before {
        assert!(old.bond.waits && old.bond.owner != 0);
        let all = all(&game);
        let new = all.iter().find(|mob| mob.species == old.species).unwrap();
        assert_eq!(new.coat.colour, (LIME_DYE - WHITE_DYE) as u8);
        assert_eq!((new.bond, new.health), (old.bond, old.health));
        assert_eq!(new.motion.spot.cell, old.motion.spot.cell);
    }
}

/// What clients are told about an animal.
fn looks(packets: &[Packet], mob: &Mob) -> Vec<u8> {
    let data = packets
        .iter()
        .filter(|p| p.0 == clientbound::SET_ENTITY_DATA);
    let mut own = data.filter_map(|(_, contents)| {
        let mut p = Reader(contents);
        (p.varint() == Some(mob.id.into())).then(|| p.0.to_vec())
    });
    own.next_back().expect("something about it")
}

#[test]
fn only_owners_see_that_it_is_theirs() {
    let mut site = yard();
    let mut other = TestClient::enter(&site.game, "Tester_2");
    other.stand(above(site.beside(0, 0, 2)), 180.0, 0.0);
    let at = site.beside(1, 0, 1);
    let wolf = pet(&mut site, Species::Wolf, at);
    site.client.read();
    interact(&mut site.client, &wolf);
    let own = looks(&site.client.wait(6), &wolf);
    other.now = site.client.now;
    let others = looks(&other.read(), &wolf);
    let contains = |data: &[u8], part: &[u8]| data.windows(part.len()).any(|w| w == part);
    const SITS_AND_TAME: u8 = 5;
    let uuid = with(&site, |p| p.uuid);
    for data in [&own, &others] {
        assert!(contains(data, &[18, 0, SITS_AND_TAME]), "{data:?}");
        assert!(contains(data, &[21, 1, colour::RED]), "{data:?}");
    }
    assert!(contains(&own, &[&[19, 13, 1], &uuid[..]].concat()));
    assert!(contains(&others, &[19, 13, 0]));
    assert!(!contains(&others, &uuid));
}

#[test]
fn wild_cats_hunt_rabbits() {
    for (prey, is_tame, expected) in [
        (Species::Rabbit, false, true),
        (Species::Rabbit, true, false),
        (Species::Chicken, false, false),
    ] {
        let mut site = yard();
        site.client.command("gamemode creative");
        let (at, other) = (site.beside(1, 0, 1), site.beside(9, 0, 1));
        let cat = match is_tame {
            true => pet(&mut site, Species::Cat, at),
            false => hatch(&mut site, Species::Cat, at),
        };
        let prey = hatch(&mut site, prey, other);
        site.client.command("gamemode creative");
        site.client.stand(above(site.beside(0, 0, 20)), 0.0, 0.0);
        let (mut lowest, mut leaps) = (prey.health, 0);
        for _ in 0..1500 {
            site.client.wait(1);
            lowest = now(&site, &prey).map_or(0.0, |prey| prey.health.min(lowest));
            leaps += usize::from(now(&site, &cat).is_some_and(|cat| !cat.motion.on_ground));
        }
        println!(
            "{:?}: {lowest} left, {leaps} ticks in the air",
            prey.species
        );
        assert_eq!(lowest < prey.health, expected, "{:?}", prey.species);
    }
}
