//! Herds, how animals walk, and what players do with them.

mod common;

use common::{
    client::{Packet, Ram, SharedGame, TestClient, start_with_animals},
    site::{At, Site, above, find, look, put},
};
use mc_core::{
    blocks::{Blocks, Pos},
    bytes::{Put, Reader},
    generated::feats::HUSBANDRY_BREED_AN_ANIMAL,
    generated::ids::{
        block,
        item::*,
        packet::play::{clientbound, serverbound},
        registry::*,
    },
    herds::{self, Species, colour},
    mining::Random,
    mobs::{MAX_ANIMALS, Mob},
    walking::{Footing, Motion, Progress, Route, Search, Size, Spot, floor},
};

const COW: Size = Size {
    half: 0.45,
    height: 1.4,
};
const UP: i32 = 1;

fn pos((x, y, z): At) -> Pos {
    Pos { x, y, z }
}

/// A site where animals can live.
fn meadow() -> Site {
    let site = Site::new();
    for dx in -4..=4 {
        for dz in -4..=4 {
            put(&site.game, site.beside(dx, 0, dz), block::GRASS_BLOCK);
        }
    }
    site.game.borrow_mut().mobs.limit = MAX_ANIMALS;
    site
}

/// The animals on the platform. Others may live on the ground below.
fn animals(game: &SharedGame) -> Vec<Mob> {
    let game = game.borrow();
    let all = game.mobs.list().iter().flatten();
    all.filter(|mob| mob.motion.spot.cell.y > 150)
        .copied()
        .collect()
}

/// How many of an item lie on the platform.
fn lying(site: &Site, item: u16) -> u32 {
    let game = site.game.borrow();
    let items = game.pile.items().iter().flatten();
    let own = items.filter(|i| i.stack.item == item && i.spot.cell.y > 150);
    own.map(|i| u32::from(i.stack.count)).sum()
}

/// Lets an animal come out of a spawn egg beside the player.
fn hatch(site: &mut Site, egg: u16, dx: i32, dz: i32) -> Mob {
    let before: Vec<u16> = animals(&site.game).iter().map(|mob| mob.id).collect();
    site.give(36, egg, 1);
    site.client
        .click(site.beside(dx, 0, dz), UP, [0.5, 1.0, 0.5]);
    assert_eq!(site.slot(36).count, 0, "the egg is used up");
    let now = animals(&site.game);
    let new: Vec<_> = now.iter().filter(|m| !before.contains(&m.id)).collect();
    assert_eq!(new.len(), 1);
    *new[0]
}

fn attack(client: &mut TestClient, mob: &Mob) {
    client.write(serverbound::ATTACK, |p| p.varint(mob.id.into()));
    client.write(serverbound::PUNCH, |_| {});
}

fn interact(client: &mut TestClient, mob: &Mob) {
    client.write(serverbound::INTERACT, |p| {
        p.varint(mob.id.into());
        p.varint(0); // main hand
        p.u8(0); // the middle
        p.bool(false);
    });
}

fn now(site: &Site, mob: &Mob) -> Option<Mob> {
    let all = animals(&site.game);
    all.into_iter().find(|other| other.id == mob.id)
}

fn count(packets: &[Packet], id: i32) -> usize {
    packets.iter().filter(|packet| packet.0 == id).count()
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

#[test]
fn herds_live_where_they_like_it() {
    let game = start_with_animals(&Ram::new());
    let mut game = game.borrow_mut();
    let (mut herds, mut kinds) = (0, [0; Species::ANIMALS.len()]);
    const CHUNKS: i32 = 60;
    for x in -CHUNKS..CHUNKS {
        for z in -CHUNKS..CHUNKS {
            let herd = herds::herd(&game.world.terrain, (x, z));
            assert_eq!(herd, herds::herd(&game.world.terrain, (x, z)));
            let members: Vec<_> = herd.into_iter().flatten().collect();
            herds += usize::from(!members.is_empty());
            let looks = |animal: &herds::Record| (animal.species, animal.coat.colour);
            let has_same_looks =
                |a: &&herds::Record| matches!(a.species, Species::Horse | Species::Rabbit);
            if let Some(first) = members.first().filter(has_same_looks) {
                assert!(members.iter().all(|other| looks(other) == looks(first)));
                assert_eq!(first.bond.owner, 0);
            }
            for animal in members {
                kinds[animal.species as usize] += 1;
                let Pos { x: ax, y, z: az } = animal.spot.cell;
                assert_eq!((ax >> 4, az >> 4), (x, z));
                let below = game.world.block(Pos {
                    x: ax,
                    y: y - 1,
                    z: az,
                });
                let is_home = match animal.species {
                    Species::Rabbit => matches!(
                        below,
                        block::SAND | block::GRASS_BLOCK | block::SNOWY_GRASS_BLOCK
                    ),
                    _ => matches!(below, block::GRASS_BLOCK | block::SNOWY_GRASS_BLOCK),
                };
                let is_on_mountain = below == block::SNOW_BLOCK
                    && matches!(animal.species, Species::Goat | Species::Rabbit);
                let is_home = is_home || is_on_mountain;
                assert!(is_home, "{:?} on {below}", animal.species);
            }
        }
    }
    let chunks = (4 * CHUNKS * CHUNKS) as usize;
    println!("{herds} herds in {chunks} chunks, {kinds:?}");
    assert!(herds > chunks / 50 && herds < chunks / 10);
    for species in Species::ANIMALS {
        use Species::*;
        let count = kinds[species as usize];
        match species {
            Cat | IronGolem | SnowGolem => assert_eq!(count, 0, "nobody finds {species:?}"),
            // There are few taigas, mountains and snowy plains here.
            Fox | Goat | PolarBear => assert!(count > 0),
            _ => assert!(count > 100, "{species:?}: {count}"),
        }
    }
}

/// Follows a way and returns where it ends.
fn end(start: Pos, mut route: Route) -> Pos {
    let mut at = start;
    while let Some(next) = route.next(at) {
        at = next;
    }
    at
}

fn search(site: &Site, start: Pos, goal: Pos) -> (Route, u32) {
    let mut search = Box::new(Search::new());
    search.begin(start, goal, COW, false);
    let mut game = site.game.borrow_mut();
    for turn in 1.. {
        if let Progress::Found(route) = search.go_on(&mut game.world, 50) {
            return (route, turn);
        }
    }
    unreachable!()
}

#[test]
fn ways_lead_around_walls_and_over_steps() {
    let site = meadow();
    let (start, goal) = (site.beside(-3, 1, 0), site.beside(3, 1, 0));
    let (route, _) = search(&site, pos(start), pos(goal));
    let beside = pos(site.beside(2, 1, 0));
    assert_eq!(end(pos(start), route), beside);
    assert_eq!(route.len(), 5, "straight on");

    // A wall with a gap at one end.
    for dz in -4..=3 {
        put(&site.game, site.beside(0, 1, dz), block::OAK_FENCE);
    }
    let (route, _) = search(&site, pos(start), pos(goal));
    assert!(end(pos(start), route).x > start.0 + 3);
    assert!(route.len() >= 8);

    // A step up is fine, but only with space above.
    put(&site.game, site.beside(0, 1, 0), block::STONE);
    let (route, _) = search(&site, pos(start), pos(goal));
    assert_eq!(route.len(), 5, "over the stone");
    put(&site.game, site.beside(0, 3, 0), block::STONE);
    let (route, _) = search(&site, pos(start), pos(goal));
    assert!(route.len() >= 8, "around it again");

    // Nothing leads out of here, so it goes as close as possible.
    put(&site.game, site.beside(0, 1, 4), block::LAVA);
    let (route, turns) = search(&site, pos(start), pos(goal));
    assert_eq!(end(pos(start), route).x, start.0 + 2);
    assert!(turns > 1);
}

#[test]
fn things_fall_and_slide_like_in_the_original() {
    let site = meadow();
    let mut game = site.game.borrow_mut();
    let world = &mut game.world;
    let drive = Default::default();
    let mut motion = Motion::new(Spot::new(above(site.beside(0, 9, 0))));
    let mut heights = Vec::new();
    let fallen = loop {
        let fallen = motion.go(world, COW, &drive);
        heights.push(motion.spot.exact()[1] - f64::from(site.floor.1));
        if let Some(fallen) = fallen {
            break fallen;
        }
    };
    // Gravity 0.08 and drag 0.98 give 0, 0.0784, 0.1552, 0.2305, ...
    let expected = [10.0, 9.9216, 9.7664, 9.5359];
    for (height, expected) in heights.iter().zip(expected) {
        assert!((height - expected).abs() < 0.001, "{heights:?}");
    }
    assert!((fallen - 9.0).abs() < 0.001);
    assert_eq!(heights.last(), Some(&1.0));

    // A push slides 1 / (1 - 0.546) times as far.
    let from = motion.spot.exact();
    motion.speed[0] = 0.2;
    while !motion.rests() {
        motion.go(world, COW, &drive);
    }
    let slid = motion.spot.exact()[0] - from[0];
    assert!((slid - 0.2 / 0.454).abs() < 0.01, "{slid}");

    // It climbs a slab, but is stopped by a fence.
    let (x, y, z) = site.floor;
    world.set(pos((x + 2, y + 1, z)), block::OAK_SLAB).unwrap();
    world.set(pos((x + 3, y + 1, z)), block::OAK_FENCE).unwrap();
    assert_eq!(floor(world, pos((x + 2, y + 1, z))), 0.5);
    for _ in 0..40 {
        motion.speed[0] = 0.2;
        motion.go(world, COW, &drive);
    }
    let [end, height, _] = motion.spot.exact();
    assert!((end - (f64::from(x) + 3.0 - 0.45)).abs() < 0.01, "{end}");
    assert_eq!(height, f64::from(y) + 1.5);
}

#[test]
fn fences_keep_animals_in() {
    let mut site = meadow();
    for d in -2..=2 {
        for at in [(d, -2), (d, 2), (-2, d), (2, d)] {
            put(&site.game, site.beside(at.0, 1, at.1), block::OAK_FENCE);
        }
    }
    site.client.stand(above(site.beside(4, 0, 4)), 0.0, 0.0);
    let eggs = [
        COW_SPAWN_EGG,
        PIG_SPAWN_EGG,
        SHEEP_SPAWN_EGG,
        CHICKEN_SPAWN_EGG,
    ];
    for (i, egg) in (0..).zip(eggs) {
        hatch(&mut site, egg, i % 2, i / 2);
    }
    let mut far: f32 = 0.0;
    let start: Vec<_> = animals(&site.game).iter().map(|m| m.motion.spot).collect();
    for _ in 0..60 {
        site.client.skip(200);
        let animals = animals(&site.game);
        assert_eq!(animals.len(), 4);
        for (mob, start) in animals.iter().zip(&start) {
            let [x, y, z] = mob.motion.spot.exact();
            let (dx, dz) = (
                x - f64::from(site.floor.0) - 0.5,
                z - f64::from(site.floor.2) - 0.5,
            );
            assert!(dx.abs() < 1.7 && dz.abs() < 1.7, "{mob:?}");
            assert_eq!(y, f64::from(site.floor.1) + 1.0);
            far = far.max(mob.motion.spot.square_to(start));
        }
    }
    assert!(far > 0.5, "they stood still");
}

#[test]
fn animals_wander_as_fast_as_they_should() {
    let mut site = meadow();
    for dx in -20..=20 {
        for dz in -20..=20 {
            put(&site.game, site.beside(dx, 0, dz), block::GRASS_BLOCK);
        }
    }
    let cow = hatch(&mut site, COW_SPAWN_EGG, 2, 0);
    let (mut last, mut fastest, mut away) = (cow.motion.spot, 0f32, 0f32);
    for _ in 0..3000 {
        site.client.wait(1);
        let mob = now(&site, &cow).unwrap();
        fastest = fastest.max(last.square_to(&mob.motion.spot).sqrt());
        away = away.max(mob.motion.spot.square_to(&cow.motion.spot).sqrt());
        last = mob.motion.spot;
    }
    // Its speed squared, times 0.98, over what the ground takes away.
    let expected = 0.2 * 0.2 * 0.98 / 0.454;
    println!("{fastest} instead of {expected}, {away} blocks away");
    assert!((fastest - expected).abs() < 0.002);
    assert!(away > 4.0);
}

/// Follows what a client is told about animals, and compares it with where they are.
#[test]
fn clients_see_animals_where_they_are() {
    let mut site = meadow();
    let mut seen = std::collections::BTreeMap::<i32, [f64; 3]>::new();
    let eggs = [
        COW_SPAWN_EGG,
        PIG_SPAWN_EGG,
        SHEEP_SPAWN_EGG,
        CHICKEN_SPAWN_EGG,
    ];
    let mut moves = 0;
    let mut follow = |packets: &[Packet]| {
        for (id, contents) in packets {
            let mut p = Reader(contents);
            match *id {
                clientbound::ADD_ENTITY => {
                    let entity = p.varint().unwrap();
                    p.take(16).unwrap();
                    let kind = p.varint().unwrap();
                    if [ENTITY_COW, ENTITY_PIG, ENTITY_SHEEP, ENTITY_CHICKEN].contains(&kind) {
                        seen.insert(entity, [0; 3].map(|_| p.f64().unwrap()));
                    }
                }
                clientbound::MOVE_ENTITY_POS_ROT => {
                    let entity = p.varint().unwrap();
                    p.varint().unwrap();
                    let at = seen.get_mut(&entity).expect("an unknown animal");
                    at.iter_mut()
                        .for_each(|c| *c += f64::from(p.i16().unwrap()) / 4096.0);
                    moves += 1;
                }
                clientbound::ENTITY_POSITION_SYNC => {
                    let entity = p.varint().unwrap();
                    p.varint().unwrap();
                    seen.insert(entity, [0; 3].map(|_| p.f64().unwrap()));
                }
                clientbound::REMOVE_ENTITIES => {
                    p.varint().unwrap();
                    seen.remove(&p.varint().unwrap());
                }
                _ => {}
            }
        }
        seen.clone()
    };
    for (i, egg) in (0..).zip(eggs) {
        let cow = hatch(&mut site, egg, i - 2, 3);
        follow(&site.client.wait(1));
        attack(&mut site.client, &cow);
    }
    for _ in 0..60 {
        let seen = follow(&site.client.wait(20));
        let game = site.game.borrow();
        let all: Vec<_> = game.mobs.list().iter().flatten().collect();
        assert_eq!(seen.len(), all.len());
        for mob in all {
            let (shown, seen) = (mob.shown_at(), seen[&mob.id.into()]);
            let real = mob.motion.spot.exact();
            for i in 0..3 {
                assert!((shown[i] - seen[i]).abs() < 1e-6, "{shown:?} {seen:?}");
                assert!((real[i] - seen[i]).abs() < 2.0, "{real:?} {seen:?}");
            }
        }
    }
    assert!(moves > 100);
}

#[test]
fn the_known_ground_is_always_right() {
    let game = start_with_animals(&Ram::new());
    let world = &mut game.borrow_mut().world;
    let mut random = Random::new(1);
    let states = [block::AIR, block::STONE, block::WATER, block::OAK_FENCE];
    let mut solid = 0;
    // Around the corner of four chunks, also below 0, and at places that share the memory.
    for round in 0..30_000 {
        let mut any = |from: i32, count: u32| from + random.below(count) as i32;
        let at = Pos {
            x: any(-6, 12) + 16 * any(0, 2),
            y: any(-68, 8) + 64 * any(0, 6),
            z: any(-6, 12) - 16 * any(0, 2),
        };
        let state = states[any(0, 4) as usize];
        if round % 5 == 0 && at.is_in_world() {
            world.set(at, state).unwrap();
        }
        let block = if at.is_in_world() {
            world.block(at)
        } else {
            block::AIR
        };
        assert_eq!(world.footing(at), Footing::of(block), "{at:?}");
        solid += u32::from(world.footing(at).height() > 0);
    }
    assert!(solid > 5_000);
}

#[test]
fn a_cow_dies_after_some_hits() {
    let mut site = meadow();
    let cow = hatch(&mut site, COW_SPAWN_EGG, 2, 0);
    site.client.wait(20);
    attack(&mut site.client, &cow);
    let hurt = now(&site, &cow).unwrap();
    assert_eq!(hurt.health, 9.0);
    assert!(hurt.motion.speed[0] > 0.3 && hurt.motion.speed[1] > 0.3);
    // It is protected for a moment, and the next blow is weak.
    attack(&mut site.client, &cow);
    assert_eq!(now(&site, &cow).unwrap().health, 9.0);
    let packets = site.client.wait(1);
    let mut damage = find(&packets, clientbound::DAMAGE_EVENT).unwrap();
    let own = site.game.borrow().players[0].as_ref().unwrap().id;
    assert_eq!(damage.varint(), Some(cow.id.into()));
    assert_eq!(damage.varint(), Some(DAMAGE_PLAYER_ATTACK));
    assert_eq!(damage.varint(), Some(own + 1));
    assert_eq!(count(&packets, clientbound::DAMAGE_EVENT), 1);

    // It runs away. A diamond sword needs two more hits.
    let mut way = 0.0;
    let mut last = now(&site, &cow).unwrap().motion.spot;
    for _ in 0..20 {
        site.client.wait(1);
        let spot = now(&site, &cow).unwrap().motion.spot;
        way += spot.square_to(&last).sqrt();
        last = spot;
    }
    assert!(way > 2.0, "{way}");
    site.give(36, DIAMOND_SWORD, 1);
    let mut packets = Vec::new();
    for _ in 0..2 {
        site.client.wait(13);
        let mob = now(&site, &cow).unwrap();
        let [x, y, z] = mob.motion.spot.exact();
        site.client.stand([x, y, z + 1.5], 180.0, 0.0);
        attack(&mut site.client, &cow);
        packets = site.client.wait(1);
    }
    assert_eq!(events(&packets, &cow), [3]);
    let packets = site.client.wait(25);
    assert_eq!(events(&packets, &cow), [60]);
    assert!(now(&site, &cow).is_none());
    // The player may have some of it already.
    let beef = site.count(BEEF) + lying(&site, BEEF);
    let leather = site.count(LEATHER) + lying(&site, LEATHER);
    assert!((1..=3).contains(&beef) && leather <= 2);
}

#[test]
fn wheat_brings_cows_together() {
    let mut site = meadow();
    let cows = [(-3, 0), (3, 0)].map(|(dx, dz)| hatch(&mut site, COW_SPAWN_EGG, dx, dz));
    site.give(36, WHEAT, 5);
    site.client.wait(80);
    for cow in &cows {
        let away = now(&site, cow).unwrap().motion.spot;
        let player = Spot::new(above(site.floor));
        assert!(away.square_to(&player) < 9.0, "it comes for the wheat");
        interact(&mut site.client, cow);
        interact(&mut site.client, cow); // it is not hungry any more
    }
    assert_eq!(site.slot(36).count, 3);
    let packets = site.client.wait(1);
    assert_eq!(events(&packets, &cows[0]), [18]);
    let packets = site.client.wait(100);
    assert_eq!(animals(&site.game).len(), 3);
    // The young one, and some experience, unless the player takes that at once.
    assert!((1..=2).contains(&count(&packets, clientbound::ADD_ENTITY)));
    let game = site.game.borrow();
    let orbs = game.orbs.list().iter().flatten();
    let lying: u16 = orbs.map(|orb| orb.value * orb.count).sum();
    let own = game.players[0].as_ref().unwrap().experience.total;
    assert!((1..=7).contains(&(u32::from(lying) + own)));
    drop(game);
    let baby = *animals(&site.game).iter().find(|m| m.is_young()).unwrap();
    assert!(baby.age < -23_800);
    assert!(site.has_done(HUSBANDRY_BREED_AN_ANIMAL));
    assert!(now(&site, &cows[0]).unwrap().age > 5800);

    // Each time it eats, a tenth of its childhood is over.
    interact(&mut site.client, &baby);
    let age = now(&site, &baby).unwrap().age;
    assert!((-21_700..-21_400).contains(&age), "{age}");
    interact(&mut site.client, &cows[0]);
    assert_eq!(site.slot(36).count, 2, "not again so soon");

    site.game.borrow_mut().players[0].as_mut().unwrap().at[1] += 2.0;
    site.client.skip((-i32::from(age) + 100) as u32);
    let grown = now(&site, &baby).unwrap();
    assert!(!grown.is_young());
}

#[test]
fn sheep_can_be_shorn_and_coloured() {
    let mut site = meadow();
    let sheep = hatch(&mut site, SHEEP_SPAWN_EGG, 1, 0);
    site.client.wait(5);
    site.give(36, RED_DYE, 2);
    interact(&mut site.client, &sheep);
    interact(&mut site.client, &sheep);
    assert_eq!(site.slot(36).count, 1);
    const RED: u8 = 14;
    assert_eq!(now(&site, &sheep).unwrap().coat.colour, RED);

    site.give(36, SHEARS, 1);
    interact(&mut site.client, &sheep);
    interact(&mut site.client, &sheep);
    assert_eq!(site.slot(36).damage, 1, "only the first time");
    assert!(now(&site, &sheep).unwrap().coat.sheared);
    let packets = site.client.wait(1);
    let looks = packets
        .iter()
        .filter(|p| p.0 == clientbound::SET_ENTITY_DATA);
    let mut looks = looks.filter(|p| Reader(&p.1).varint() == Some(sheep.id.into()));
    assert!(
        looks
            .next()
            .unwrap()
            .1
            .ends_with(&[18, 0, RED | 0x10, 0xFF])
    );
    site.client.wait(40);
    let wool = lying(&site, RED_WOOL) + site.count(RED_WOOL);
    assert!((1..=3).contains(&wool));

    // It grows back when the sheep eats, which leaves dirt.
    let grass = |site: &Site| {
        let count = |dx, dz| look(&site.game, site.beside(dx, 0, dz)) == block::GRASS_BLOCK;
        (-4..=4)
            .flat_map(|dx| (-4..=4).map(move |dz| (dx, dz)))
            .filter(|&(dx, dz)| count(dx, dz))
            .count()
    };
    let mut ticks = 0;
    while now(&site, &sheep).unwrap().coat.sheared {
        site.client.skip(20);
        ticks += 20;
        assert!(ticks < 20_000);
    }
    assert!(grass(&site) < 81 || ticks > 2000);
}

#[test]
fn cows_give_milk() {
    let mut site = meadow();
    let cow = hatch(&mut site, COW_SPAWN_EGG, 1, 0);
    site.client.wait(2);
    site.give(36, BUCKET, 1);
    interact(&mut site.client, &cow);
    assert_eq!(site.slot(36).item, MILK_BUCKET);

    // An egg for the same species is a young one.
    site.give(36, COW_SPAWN_EGG, 1);
    interact(&mut site.client, &cow);
    let young: Vec<_> = animals(&site.game)
        .into_iter()
        .filter(Mob::is_young)
        .collect();
    assert_eq!(young.len(), 1);
    site.give(36, BUCKET, 1);
    interact(&mut site.client, &young[0]);
    assert_eq!(site.slot(36).item, BUCKET);
}

#[test]
fn heavy_animals_trample_fields() {
    let mut site = meadow();
    for dx in -4..=4 {
        for dz in -4..=4 {
            // Wet, because dry fields turn into dirt on their own.
            put(&site.game, site.beside(dx, 0, dz), block::FARMLAND + 7);
        }
    }
    let fields = |site: &Site| {
        let all = (-4..=4).flat_map(|dx| (-4..=4).map(move |dz| (dx, dz)));
        all.filter(|&(dx, dz)| {
            let state = look(&site.game, site.beside(dx, 0, dz));
            (block::FARMLAND..block::FARMLAND + 8).contains(&state)
        })
        .count()
    };
    // Something to fall down from, next to the player.
    put(&site.game, site.beside(2, 4, 0), block::STONE);
    let mut drop = |egg| {
        site.give(36, egg, 1);
        site.client.click(site.beside(2, 4, 0), 0, [0.5, 0.0, 0.5]);
        site.client.wait(30);
        fields(&site)
    };
    assert_eq!(drop(CHICKEN_SPAWN_EGG), 81);
    assert_eq!(drop(SHEEP_SPAWN_EGG), 80);
}

#[test]
fn a_blow_while_falling_is_harder() {
    let mut site = meadow();
    let pig = hatch(&mut site, PIG_SPAWN_EGG, 1, 0);
    site.client.wait(20);
    let [x, y, z] = above(site.floor);
    let mut jump = |heights: [f64; 2]| {
        for height in heights {
            site.client.write(serverbound::MOVE_PLAYER_POS, |p| {
                [x, y + height, z].iter().for_each(|&c| p.f64(c));
                p.u8(0); // in the air
            });
        }
        attack(&mut site.client, &pig);
        site.client.stand([x, y, z], 0.0, 0.0);
        let packets = site.client.wait(40);
        let left = now(&site, &pig).unwrap().health;
        (left, count(&packets, clientbound::ANIMATE))
    };
    assert_eq!(jump([0.4, 0.8]), (9.0, 0), "on the way up");
    assert_eq!(jump([1.2, 0.9]), (7.5, 1), "on the way down");
}

#[test]
fn chickens_lay_eggs_and_glide() {
    let mut site = meadow();
    let chicken = hatch(&mut site, CHICKEN_SPAWN_EGG, 1, 0);
    let mut eggs = 0;
    site.client.stand(above(site.beside(-4, 0, -4)), 0.0, 0.0);
    for _ in 0..61 {
        site.client.skip(200);
        eggs = eggs.max(lying(&site, EGG));
    }
    assert!((1..=2).contains(&eggs), "{eggs}");
    // Without the ground below, it lands somewhere down there, and lives.
    for dx in -4..=4 {
        for dz in -4..=4 {
            if (dx, dz) != (-4, -4) {
                site.game
                    .borrow_mut()
                    .world
                    .set(pos(site.beside(dx, 0, dz)), block::AIR)
                    .unwrap();
            }
        }
    }
    site.game.borrow_mut().mobs.wake(chicken.motion.spot.cell);
    let _ = site.client.wait(600);
    let game = site.game.borrow();
    let mut all = game.mobs.list().iter().flatten();
    let chicken = all.find(|mob| mob.id == chicken.id).unwrap();
    assert_eq!(chicken.health, 4.0);
}

#[test]
fn everything_players_do_is_remembered() {
    let flash = Ram::new();
    let mut site = Site::on(&flash);
    site.game.borrow_mut().mobs.limit = MAX_ANIMALS;
    let sheep = hatch(&mut site, SHEEP_SPAWN_EGG, 1, 0);
    let pig = hatch(&mut site, PIG_SPAWN_EGG, -1, 0);
    hatch(&mut site, COW_SPAWN_EGG, 0, 2);
    site.client.wait(5);
    site.give(36, BLUE_DYE, 1);
    interact(&mut site.client, &sheep);
    site.give(36, NETHERITE_SWORD, 1);
    for _ in 0..2 {
        site.client.wait(20);
        let at = now(&site, &pig).unwrap().motion.spot.exact();
        site.client.stand(at, 0.0, 0.0);
        attack(&mut site.client, &pig);
    }
    site.client.wait(30);
    assert!(now(&site, &pig).is_none());
    let before = animals(&site.game);
    assert_eq!(before.len(), 2);
    drop(site);

    let game = start_with_animals(&flash);
    let mut client = TestClient::enter(&game, "Tester_1");
    client.wait(80);
    let after = animals(&game);
    assert_eq!(after.len(), 2);
    let sheep = after.iter().find(|m| m.species == Species::Sheep).unwrap();
    const BLUE: u8 = 11;
    assert_eq!(sheep.coat.colour, BLUE);
    assert!(after.iter().any(|m| m.species == Species::Cow));
}

/// Finds a place in the world where a herd lives.
fn find_herd(game: &SharedGame) -> [f64; 3] {
    let game = game.borrow();
    let chunks = (0..).flat_map(|r| (-r..=r).map(move |z| (r, z)));
    let mut herds = chunks.filter_map(|chunk| herds::herd(&game.world.terrain, chunk)[0]);
    herds.next().unwrap().spot.exact()
}

#[test]
fn killed_animals_stay_away_and_others_come_back() {
    let flash = Ram::new();
    let game = start_with_animals(&flash);
    let mut client = TestClient::enter(&game, "Tester_1");
    let home = find_herd(&game);
    let ids = |game: &SharedGame| -> Vec<_> {
        let game = game.borrow();
        let all = game.mobs.list().iter().flatten();
        let near = |mob: &&Mob| mob.motion.spot.square_to(&Spot::new(home)) < 32.0 * 32.0;
        all.filter(near).map(|mob| (mob.id, mob.species)).collect()
    };
    client.stand(home, 0.0, 0.0);
    client.wait(60);
    let first = ids(&game);
    assert!(!first.is_empty());
    let used = game.borrow().world.edits.usage();

    // Nothing is stored about animals that nobody has touched.
    let away = [home[0] + 1000.0, home[1], home[2]];
    client.stand(away, 0.0, 0.0);
    client.wait(80);
    assert!(ids(&game).is_empty());
    client.stand(home, 0.0, 0.0);
    client.wait(60);
    assert_eq!(ids(&game).len(), first.len());
    assert_eq!(game.borrow().world.edits.usage(), used);

    // One of them dies.
    let victim = *(game.borrow().mobs.list().iter().flatten())
        .find(|mob| mob.id == ids(&game)[0].0)
        .unwrap();
    for _ in 0..12 {
        let mob = (game.borrow().mobs.list().iter().flatten())
            .find(|mob| mob.id == victim.id)
            .copied();
        let Some(mob) = mob else { break };
        client.stand(mob.motion.spot.exact(), 0.0, 0.0);
        attack(&mut client, &mob);
        client.wait(20);
    }
    assert_eq!(ids(&game).len(), first.len() - 1);
    client.stand(away, 0.0, 0.0);
    client.wait(80);
    drop(client);
    let game = start_with_animals(&flash);
    let mut client = TestClient::enter(&game, "Tester_1");
    client.stand(home, 0.0, 0.0);
    client.wait(60);
    assert_eq!(ids(&game).len(), first.len() - 1);
}

#[test]
fn players_share_the_animals() {
    let game = start_with_animals(&Ram::new());
    let home = find_herd(&game);
    let mut first = TestClient::enter(&game, "Tester_1");
    let mut eggs = 0;
    for i in 0..64 {
        first.hold(PIG_SPAWN_EGG.into());
        let at = (home[0] as i32 + i, 240, home[2] as i32);
        put(&game, at, block::STONE);
        first.stand(above(at), 0.0, 0.0);
        first.click(at, UP, [0.5, 1.0, 0.5]);
        eggs += 1;
    }
    first.wait(5);
    let all = |game: &SharedGame| game.borrow().mobs.list().iter().flatten().count();
    assert_eq!((eggs, all(&game)), (64, MAX_ANIMALS));

    // Someone who joins far away gets some too.
    let mut second = TestClient::enter(&game, "Tester_2");
    second.now = first.now;
    let mut other = [home[0] + 2000.0, home[1], home[2]];
    let near = |at: &[f64; 3], r: f32| {
        let game = game.borrow();
        let all = game.mobs.list().iter().flatten();
        all.filter(|mob| mob.motion.spot.square_to(&Spot::new(*at)) < r * r)
            .count()
    };
    for _ in 0..40 {
        second.stand(other, 0.0, 0.0);
        for _ in 0..100 {
            first.wait(1);
            second.wait(1);
        }
        if near(&other, 100.0) > 0 {
            break;
        }
        other[0] += 100.0;
    }
    assert!(near(&other, 100.0) > 0);
    assert!(all(&game) <= MAX_ANIMALS);
}

#[test]
fn colours_are_like_those_of_dyes() {
    assert_eq!(u16::from(colour::BLACK), BLACK_DYE - WHITE_DYE);
    assert_eq!(u16::from(colour::BROWN), BROWN_WOOL - WHITE_WOOL);
}

#[test]
fn too_many_in_one_place_hurt_each_other() {
    for creepers in [4, 10] {
        let mut site = meadow();
        site.client.command("gamemode creative");
        // A pit of one block between higher walls.
        for (dx, dz) in (1..=3).flat_map(|dx| (-1..=1).map(move |dz| (dx, dz))) {
            for dy in 1..=3 {
                if (dx, dz) != (2, 0) {
                    put(&site.game, site.beside(dx, dy, dz), block::GLASS);
                }
            }
        }
        let pit = site.beside(2, 0, 0);
        site.game.borrow_mut().mobs.monster_limit = creepers;
        let mut packets = Vec::new();
        for (egg, count) in [(COW_SPAWN_EGG, 20), (CREEPER_SPAWN_EGG, creepers)] {
            site.give(36, egg, 64);
            for _ in 0..count {
                site.client.click(pit, UP, [0.5, 1.0, 0.5]);
                packets.extend(site.client.wait(1));
            }
        }
        packets.extend(site.client.wait(400));
        assert_eq!(animals(&site.game).len(), 24, "{creepers}");
        let squeezed = |packets: &[Packet], is_it: &dyn Fn(i32) -> bool| {
            let all = packets.iter().filter(|p| p.0 == clientbound::DAMAGE_EVENT);
            let all = all.filter(|(_, contents)| {
                let mut p = Reader(contents);
                let (who, kind) = (p.varint().unwrap(), p.varint().unwrap());
                is_it(who) && kind == DAMAGE_CRAMMING
            });
            all.count()
        };
        assert_eq!(squeezed(&packets, &|_| true) > 0, creepers > 4);

        if creepers > 4 {
            continue; // the others are too weak to stay for long
        }
        // Whoever joins them is hurt too.
        let own = site.game.borrow().players[0].as_ref().unwrap().id;
        site.client.command("gamemode survival");
        site.client.stand(above(pit), 0.0, 0.0);
        let packets = site.client.wait(30);
        assert!(squeezed(&packets, &|id| id == own) > 0);
        assert!(site.health().0 < 20.0);
    }
}
