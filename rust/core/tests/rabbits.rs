//! Rabbits: how they hop, whom they run away from, and what they eat.

mod common;

use common::{
    client::{Packet, Ram, SharedGame, start_with_animals},
    site::{At, Site, above, look, put},
};
use mc_core::{
    bytes::{Put, Reader},
    generated::ids::{
        block,
        item::*,
        packet::play::{clientbound, serverbound},
        registry::*,
    },
    herds::Species,
    mobs::{MAX_ANIMALS, Mob},
    monsters::MAX_MONSTERS,
    walking::Spot,
};

const UP: i32 = 1;
const HOPS: u8 = 1;
const SALT: u8 = 5;

/// A big platform where nothing comes by itself.
fn yard() -> Site {
    let site = Site::new();
    for dx in -28..=28 {
        for dz in -28..=28 {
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

fn adjust(site: &Site, mob: &Mob, act: impl FnOnce(&mut Mob)) {
    let mut game = site.game.borrow_mut();
    let mob = game.mobs.all_mut().find(|m| m.id == mob.id).unwrap();
    act(mob);
}

/// Lets something grown up come out of a spawn egg on a block. The player stays in creative mode.
fn hatch(site: &mut Site, species: Species, at: At) -> Mob {
    let limit = |site: &Site, animals, monsters| {
        let mut game = site.game.borrow_mut();
        (game.mobs.limit, game.mobs.monster_limit) = (animals, monsters);
    };
    limit(site, MAX_ANIMALS, MAX_MONSTERS);
    let before: Vec<u16> = all(&site.game).iter().map(|mob| mob.id).collect();
    let own = site.game.borrow().players[0].as_ref().unwrap().at;
    site.client.command("gamemode creative");
    site.client.stand(above((at.0, at.1, at.2 + 2)), 0.0, 0.0);
    site.client.hold(species.egg().into());
    site.client.click(at, UP, [0.5, 1.0, 0.5]);
    site.client.hold(0);
    site.client.stand(own, 0.0, 0.0);
    limit(site, 0, 0);
    let now = all(&site.game);
    let new = now.iter().find(|m| !before.contains(&m.id)).unwrap();
    assert_eq!(new.species, species);
    adjust(site, new, |mob| mob.age = 0);
    *new
}

fn events(packets: &[Packet], mob: &Mob, event: u8) -> usize {
    let events = packets.iter().filter(|p| p.0 == clientbound::ENTITY_EVENT);
    let own = events.filter(|(_, contents)| {
        let mut p = Reader(contents);
        (p.i32(), p.u8()) == (Some(mob.id.into()), Some(event))
    });
    own.count()
}

fn sounds(packets: &[Packet], sound: i32) -> usize {
    let sounds = packets.iter().filter(|p| p.0 == clientbound::SOUND);
    let sounds = sounds.filter(|p| Reader(&p.1).varint() == Some(sound + 1));
    sounds.count()
}

/// How far something is from a place.
fn away(site: &Site, mob: &Mob, from: At) -> f32 {
    let mob = now(site, mob).unwrap();
    mob.motion.spot.square_to(&Spot::new(above(from))).sqrt()
}

/// What an animal does in each tick: how high it is above the ground, and how far it has come.
fn watch(site: &mut Site, mob: &Mob, ticks: usize) -> (Vec<(f32, f32)>, Vec<Packet>) {
    let mut packets = Vec::new();
    let start = now(site, mob).unwrap().motion.spot;
    let floor = site.floor.1 as f32 + 1.0;
    let path = (0..ticks).map(|_| {
        packets.extend(site.client.wait(1));
        let spot = now(site, mob).unwrap().motion.spot;
        let [x, _, z] = start.to(&spot);
        let height = spot.cell.y as f32 + spot.part[1] - floor;
        (height, (x * x + z * z).sqrt())
    });
    (path.collect(), packets)
}

/// The highest point of each hop, and how many ticks there are from one to the next.
fn hops(path: &[(f32, f32)]) -> (Vec<f32>, Vec<usize>) {
    let heights: Vec<f32> = path.iter().map(|at| at.0).collect();
    let starts: Vec<usize> = (1..heights.len())
        .filter(|&i| heights[i - 1] < 0.01 && heights[i] > 0.01)
        .collect();
    let tops = starts.windows(2).map(|hop| {
        let all = heights[hop[0]..hop[1]].iter();
        all.copied().fold(0.0, f32::max)
    });
    let times = starts.windows(2).map(|hop| hop[1] - hop[0]);
    (tops.collect(), times.collect())
}

#[test]
fn rabbits_hop() {
    let mut site = yard();
    let at = site.beside(-20, 0, 0);
    let rabbit = hatch(&mut site, Species::Rabbit, at);
    let size = rabbit.size();
    assert_eq!((size.half, size.height, rabbit.health), (0.245, 0.6, 3.0));

    // It comes for a carrot.
    site.client.stand(above(site.beside(-11, 0, 0)), 0.0, 0.0);
    site.client.hold(CARROT.into());
    let (path, packets) = watch(&mut site, &rabbit, 200);
    let (tops, times) = hops(&path);
    println!("for a carrot: {tops:?} {times:?} {:?}", path.last());
    assert!(tops.len() >= 5);
    // 0.3 blocks per tick upwards, and what it gets by pushing itself off.
    assert!(tops.iter().all(|top| (top - 1.072).abs() < 0.01));
    // About ten ticks in the air and ten on the ground.
    assert!(times.iter().all(|time| (19..=24).contains(time)));
    let end = path.last().unwrap().1;
    assert!((6.0..9.0).contains(&end), "{end}");
    let (told, heard) = (
        events(&packets, &rabbit, HOPS),
        sounds(&packets, SOUND_RABBIT_JUMP),
    );
    assert!(told > tops.len() && told <= tops.len() + 2 && heard == told);

    // It runs away from someone without one.
    site.client.hold(0);
    site.client.command("gamemode survival");
    let (path, _) = watch(&mut site, &rabbit, 60);
    let (tops, times) = hops(&path);
    println!("away: {tops:?} {times:?} {:?}", path.last());
    assert!(times.iter().all(|time| (12..=16).contains(time)));
    assert!(path.last().unwrap().1 > 4.0);
}

#[test]
fn rabbits_are_shy() {
    let mut site = yard();
    let at = site.beside(0, 0, 4);
    let feet = site.floor;
    let near = |site: &mut Site, rabbit: &Mob, from: At, ticks| {
        let mut nearest = f32::MAX;
        for _ in 0..ticks {
            site.client.wait(1);
            nearest = nearest.min(away(site, rabbit, from));
        }
        (nearest, away(site, rabbit, from))
    };
    // Players in creative mode don't frighten it.
    let rabbit = hatch(&mut site, Species::Rabbit, at);
    let (_, far) = near(&mut site, &rabbit, feet, 100);
    assert!(far < 9.0, "{far}");
    for (held, flees) in [(0, true), (DANDELION, false)] {
        adjust(&site, &rabbit, |mob| {
            mob.motion.spot = Spot::new(above(at));
            mob.give_up();
        });
        site.client.hold(held.into());
        site.client.command("gamemode survival");
        let (_, far) = near(&mut site, &rabbit, feet, 100);
        assert_eq!(far >= 7.0, flees, "{held}: {far}");
        site.client.command("gamemode creative");
    }
    site.client.hold(0);

    // Neither do sheep, but wolves and monsters do.
    for (species, flees) in [
        (Species::Sheep, false),
        (Species::Wolf, true),
        (Species::Husk, true),
    ] {
        let mut farthest: f32 = 0.0;
        adjust(&site, &rabbit, |mob| {
            mob.motion.spot = Spot::new(above(at));
            mob.health = 3.0;
            mob.give_up();
        });
        let other = hatch(&mut site, species, (at.0 + 2, at.1, at.2));
        for _ in 0..30 {
            site.client.wait(1);
            farthest = farthest.max(away(&site, &rabbit, at));
        }
        println!("{species:?}: {farthest}");
        assert_eq!(farthest > 3.0, flees, "{species:?}: {farthest}");
        adjust(&site, &other, |mob| mob.dying = 1);
        site.client.wait(25);
    }
}

#[test]
fn rabbits_nibble_at_ripe_carrots() {
    let mut site = yard();
    let ripe = block::CARROTS + 7;
    let field = [(8, 8), (8, 9)];
    for (dx, dz) in field.into_iter().chain([(2, 2)]) {
        put(&site.game, site.beside(dx, 0, dz), block::FARMLAND + 7);
        put(&site.game, site.beside(dx, 1, dz), ripe);
    }
    // These were picked and grow again.
    put(&site.game, site.beside(2, 1, 2), block::CARROTS);
    let at = site.beside(0, 0, 0);
    let rabbit = hatch(&mut site, Species::Rabbit, at);
    site.client.stand(above(site.beside(4, 0, 4)), 0.0, 0.0);
    let states = |site: &Site| field.map(|(dx, dz)| look(&site.game, site.beside(dx, 1, dz)));
    site.client.command("gamerule mob_griefing false");
    site.client.wait(4000);
    assert_eq!(states(&site), [ripe; 2]);

    site.client.command("gamerule mob_griefing true");
    let (mut bites, mut before) = (Vec::new(), states(&site));
    for tick in 0..8000 {
        let packets = site.client.wait(1);
        let after = states(&site);
        for (i, (dx, dz)) in field.into_iter().enumerate() {
            if after[i] < before[i] {
                assert_eq!((before[i], after[i]), (ripe, ripe - 1));
                let away = away(&site, &rabbit, site.beside(dx, 0, dz));
                assert!(away < 1.0, "{away}");
                let events = packets.iter().filter(|p| p.0 == clientbound::LEVEL_EVENT);
                assert_eq!(events.count(), 1);
                bites.push(tick);
            }
        }
        before = after;
    }
    println!("bites after {bites:?} ticks");
    assert!(bites.len() >= 2);
}

#[test]
fn rabbits_look_like_their_parents() {
    let mut looks = [0; 6];
    for _ in 0..4 {
        let mut site = yard();
        let places = [site.beside(2, 0, 0), site.beside(3, 0, 0)];
        let parents = places.map(|at| hatch(&mut site, Species::Rabbit, at));
        for parent in &parents {
            adjust(&site, parent, |mob| mob.coat.colour = SALT);
        }
        site.client.stand(above(site.beside(2, 0, 2)), 0.0, 0.0);
        let mut game = site.game.borrow_mut();
        game.mobs.limit = MAX_ANIMALS;
        game.shuffle(looks.iter().sum());
        drop(game);
        for _ in 0..25 {
            site.client.hold(CARROT.into());
            for (parent, at) in parents.iter().zip(places) {
                adjust(&site, parent, |mob| {
                    mob.age = 0;
                    mob.motion.spot = Spot::new(above(at));
                    mob.give_up();
                });
                site.client.write(serverbound::INTERACT, |p| {
                    p.varint(parent.id.into());
                    p.varint(0); // main hand
                    p.u8(0); // the middle
                    p.bool(false);
                });
            }
            site.client.hold(0);
            site.client.wait(100);
            let young = all(&site.game).into_iter().find(Mob::is_young);
            let young = young.expect("a young one");
            let size = young.size();
            assert_eq!((size.half, size.height, young.health), (0.12, 0.4, 3.0));
            looks[usize::from(young.coat.colour)] += 1;
            adjust(&site, &young, |mob| mob.dying = 1);
            site.client.wait(25);
        }
    }
    println!("{looks:?}");
    // One in twenty looks as if it came from somewhere else, and may still have the same colour.
    assert!((88..100).contains(&looks[usize::from(SALT)]));
}

#[test]
fn rabbits_leave_meat_hides_and_sometimes_a_foot() {
    let mut site = yard();
    site.game.borrow_mut().clock.keep_inventory = true;
    const ALL: u32 = 100;
    let mut found = [0u32; 3];
    for _ in 0..ALL {
        let at = site.beside(1, 0, 1);
        let rabbit = hatch(&mut site, Species::Rabbit, at);
        site.client.hold(NETHERITE_SWORD.into());
        site.client.wait(15);
        site.client
            .write(serverbound::ATTACK, |p| p.varint(rabbit.id.into()));
        site.client.write(serverbound::PUNCH, |_| {});
        site.client.wait(25);
        assert!(now(&site, &rabbit).is_none());
        let game = &mut *site.game.borrow_mut();
        for loose in game.pile.items().iter().flatten() {
            for (count, item) in found.iter_mut().zip([RABBIT, RABBIT_HIDE, RABBIT_FOOT]) {
                *count += u32::from(loose.stack.count) * u32::from(loose.stack.item == item);
            }
        }
        *game.pile = Default::default();
    }
    // The player has picked up the rest.
    for (count, item) in found.iter_mut().zip([RABBIT, RABBIT_HIDE, RABBIT_FOOT]) {
        *count += site.count(item);
    }
    println!("{found:?}");
    let [meat, hides, feet] = found;
    assert_eq!(meat, ALL);
    assert!((35..=65).contains(&hides) && (2..=22).contains(&feet));
}

#[test]
fn rabbits_match_their_land() {
    use mc_core::{herds, terrain::Kind};
    let game = start_with_animals(&Ram::new());
    let game = game.borrow();
    let mut seen = [[0; 6]; 3];
    for x in -100..100 {
        for z in -100..100 {
            let herd = herds::herd(&game.world.terrain, (x, z));
            let rabbits: Vec<_> = herd.into_iter().flatten().collect();
            let Some(first) = rabbits.first() else {
                continue;
            };
            if first.species != Species::Rabbit {
                continue;
            }
            assert!(rabbits.len() <= 3);
            let at = first.spot.cell;
            let land = match game.world.terrain.column(at.x, at.z).kind {
                Kind::Desert => 0,
                Kind::SnowyPlains => 1,
                Kind::Taiga => 2,
                _ => continue, // next to one of these
            };
            seen[land][usize::from(first.coat.colour)] += 1;
        }
    }
    println!("{seen:?}");
    let [desert, snow, taiga] = seen;
    assert!(desert[4] > 20 && desert[4] == desert.iter().sum::<i32>());
    for cold in [snow, taiga] {
        assert!(cold[1] > 2 * cold[3] && cold[3] > 0);
        assert_eq!(cold[1] + cold[3], cold.iter().sum::<i32>());
    }
}
