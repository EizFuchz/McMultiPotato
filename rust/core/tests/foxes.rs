//! Foxes: how they sleep, hunt and carry things, and whom they trust.

mod common;

use common::{
    client::{Packet, Ram, SharedGame, TestClient, start_with_animals},
    site::{At, Site, above, look, put},
};
use mc_core::{
    bytes::{Put, Reader},
    foxes::pose,
    generated::ids::{
        block,
        item::*,
        packet::play::{clientbound, serverbound},
        registry::*,
    },
    herds::Species,
    inventory::Stack,
    loose::Loose,
    mobs::{MAX_ANIMALS, Mob},
    monsters::MAX_MONSTERS,
    walking::Spot,
};

const UP: i32 = 1;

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

/// A fox with nothing in its mouth.
fn fox(site: &mut Site, at: At) -> Mob {
    let fox = hatch(site, Species::Fox, at);
    adjust(site, &fox, |fox| fox.coat.colour = 0);
    now(site, &fox).unwrap()
}

/// A roof of glass or stone, three blocks above the ground.
fn roof(site: &Site, (dx, dz): (i32, i32), far: i32, state: u16) {
    for x in dx - far..=dx + far {
        for z in dz - far..=dz + far {
            put(&site.game, site.beside(x, 4, z), state);
        }
    }
}

/// Puts something on the ground.
fn drop(site: &Site, at: At, item: u16) {
    let mut game = site.game.borrow_mut();
    let id = 1_000_000 + i32::from(item);
    let stack = Stack::new(item.into(), 2);
    (game.pile).add(Loose::new(id, stack, above(at), [0.0; 3], 0));
}

fn lying(site: &Site, item: u16) -> u32 {
    let game = site.game.borrow();
    let items = game.pile.items().iter().flatten();
    let own = items.filter(|loose| loose.stack.item == item);
    own.map(|loose| u32::from(loose.stack.count)).sum()
}

fn sneak(client: &mut TestClient, does: bool) {
    const SNEAKS: u8 = 0x20;
    client.write(serverbound::PLAYER_INPUT, |p| {
        p.u8(if does { SNEAKS } else { 0 })
    });
}

#[test]
fn foxes_sleep_under_something_during_the_day() {
    let mut site = yard();
    site.client.command("time set noon");
    roof(&site, (0, 0), 20, block::STONE);
    let at = site.beside(2, 0, 2);
    let fox = fox(&mut site, at);
    site.client.stand(above(site.beside(-8, 0, -8)), 0.0, 0.0);
    let sleeps = |site: &mut Site, ticks: u32| {
        let asleep = (0..ticks).filter(|_| {
            site.client.wait(1);
            now(site, &fox).unwrap().poses(pose::SLEEPS)
        });
        asleep.count()
    };
    assert!(sleeps(&mut site, 1200) > 800);
    let before = now(&site, &fox).unwrap();
    assert!(before.poses(pose::SLEEPS));
    let packets = site.client.wait(600);
    assert_eq!(now(&site, &fox).unwrap().motion.spot, before.motion.spot);
    assert!(sounds(&packets, SOUND_FOX_SLEEP) > 0);

    // Someone who sneaks doesn't wake it up, but others do.
    let spot = before.motion.spot.exact();
    site.client
        .stand([spot[0] + 20.0, spot[1], spot[2]], 0.0, 0.0);
    site.client.command("gamemode survival");
    sneak(&mut site.client, true);
    site.client
        .stand([spot[0] + 10.0, spot[1], spot[2]], 0.0, 0.0);
    site.client.wait(40);
    assert!(now(&site, &fox).unwrap().poses(pose::SLEEPS));
    sneak(&mut site.client, false);
    site.client.wait(60);
    let after = now(&site, &fox).unwrap();
    assert!(!after.poses(pose::SLEEPS));
    let [x, _, z] = before.motion.spot.to(&after.motion.spot);
    assert!((x * x + z * z).sqrt() > 1.0, "it runs away");

    // At night and under the sky, it stays awake.
    site.client.command("gamemode creative");
    site.client.command("time set midnight");
    site.client.wait(20);
    assert_eq!(sleeps(&mut site, 800), 0);
    site.client.command("time set noon");
    roof(&site, (0, 0), 20, block::AIR);
    site.game.borrow_mut().mobs.wake(after.motion.spot.cell);
    site.client.wait(80);
    assert_eq!(sleeps(&mut site, 800), 0);
}

#[test]
fn foxes_pounce_on_chickens() {
    let mut site = yard();
    site.client.command("time set midnight");
    let (mut pounces, mut highest, mut crouched) = (0, 0.0f32, 0);
    for round in 0..6 {
        let at = site.beside(-10, 0, 0);
        let fox = fox(&mut site, at);
        let at = site.beside(4, 0, round - 3);
        let chicken = hatch(&mut site, Species::Chicken, at);
        site.client.stand(above(site.beside(0, 0, 20)), 0.0, 0.0);
        let mut was = false;
        let mut ticks = 0;
        while now(&site, &chicken).is_some() {
            site.client.wait(1);
            let mob = now(&site, &fox).unwrap();
            let is = mob.poses(pose::POUNCES);
            crouched += u32::from(mob.poses(pose::CROUCHES));
            pounces += u32::from(is && !was);
            was = is;
            let height = mob.motion.spot.cell.y as f32 + mob.motion.spot.part[1];
            highest = highest.max(height - site.floor.1 as f32 - 1.0);
            ticks += 1;
            assert!(ticks < 1200, "it never gets it");
        }
        // It takes the meat or a feather, and eats the meat.
        site.client.wait(60);
        let mob = now(&site, &fox).unwrap();
        println!("after {ticks} ticks, {} in its mouth", mob.mouthful());
        assert!([CHICKEN, FEATHER].contains(&mob.mouthful()));
        if mob.mouthful() == CHICKEN {
            let packets = site.client.wait(620);
            assert_ne!(now(&site, &fox).unwrap().mouthful(), CHICKEN);
            assert!(sounds(&packets, SOUND_FOX_EAT) > 0);
        }
        adjust(&site, &fox, |mob| mob.dying = 1);
        site.client.wait(25);
        *site.game.borrow_mut().pile = Default::default();
    }
    println!("{pounces} pounces, up to {highest}, {crouched} ticks crouching");
    assert!(pounces >= 4 && crouched >= 14 * pounces);
    // 0.9 blocks per tick upwards.
    assert!((4.0..4.9).contains(&highest));
}

#[test]
fn foxes_carry_things() {
    let mut site = yard();
    site.client.command("time set midnight");
    let at = site.beside(0, 0, 0);
    let fox = fox(&mut site, at);
    site.client.stand(above(site.beside(0, 0, 14)), 0.0, 0.0);
    let holds = |site: &Site| now(site, &fox).unwrap().mouthful();
    for item in [DIAMOND, WHEAT] {
        drop(&site, site.beside(4, 0, 0), item);
    }
    let packets = site.client.wait(300);
    assert_eq!((holds(&site), lying(&site, WHEAT)), (WHEAT, 1));
    assert_eq!(lying(&site, DIAMOND), 2);
    let taken = packets
        .iter()
        .filter(|p| p.0 == clientbound::TAKE_ITEM_ENTITY);
    assert_eq!(taken.count(), 1);
    let mut shown = packets.iter().filter(|p| p.0 == clientbound::SET_EQUIPMENT);
    assert!(
        shown
            .next_back()
            .is_some_and(|p| p.1.contains(&(WHEAT as u8 & 0x7F | 0x80)))
    );

    // Food is better. It lets the wheat fall for that.
    let spot = now(&site, &fox).unwrap().motion.spot.cell;
    drop(&site, (spot.x, spot.y - 1, spot.z), SWEET_BERRIES);
    site.client.wait(8);
    assert_eq!((holds(&site), lying(&site, WHEAT)), (SWEET_BERRIES, 2));
    adjust(&site, &fox, |mob| {
        mob.health = 1.0;
        mob.motion.speed[1] = 1.9;
        mob.motion.on_ground = false;
    });
    site.client.wait(120);
    assert!(now(&site, &fox).is_none(), "it fell too far");
    assert_eq!(lying(&site, SWEET_BERRIES), 2);
}

#[test]
fn foxes_trust_who_bred_them() {
    let mut site = yard();
    site.client.command("time set midnight");
    let places = [site.beside(1, 0, 0), site.beside(2, 0, 0)];
    let parents = places.map(|at| fox(&mut site, at));
    site.client.stand(above(site.beside(1, 0, 2)), 0.0, 0.0);
    site.game.borrow_mut().mobs.limit = MAX_ANIMALS;
    site.client.hold(SWEET_BERRIES.into());
    for parent in &parents {
        site.client.write(serverbound::INTERACT, |p| {
            p.varint(parent.id.into());
            p.varint(0); // main hand
            p.u8(0); // the middle
            p.bool(false);
        });
    }
    site.client.hold(0);
    site.client.wait(120);
    let young = all(&site.game).into_iter().find(Mob::is_young).unwrap();
    assert_eq!((young.size().half, young.mouthful()), (0.18, 0));
    assert_eq!(young.bond.variant, parents[0].bond.variant);
    for parent in &parents {
        adjust(&site, parent, |mob| mob.dying = 1);
    }
    site.client.wait(25);

    // It stays with its friend, but not with anyone else.
    let mut other = TestClient::enter(&site.game, "Tester_2");
    other.stand(above(site.beside(-20, 0, -20)), 0.0, 0.0);
    let mut flees = |site: &mut Site, who: usize| {
        adjust(site, &young, |mob| {
            mob.motion.spot = Spot::new(above((site.floor.0, site.floor.1, site.floor.2)));
            mob.give_up();
        });
        let near = above(site.beside(4, 0, 0));
        let far = above(site.beside(-24, 0, 24));
        site.client.command("gamemode creative");
        other.command("gamemode creative");
        let [a, b] = if who == 0 { [near, far] } else { [far, near] };
        site.client.stand(a, 0.0, 0.0);
        other.stand(b, 0.0, 0.0);
        site.client.command("gamemode survival");
        other.command("gamemode survival");
        let mut farthest = 0.0f32;
        for _ in 0..40 {
            site.client.wait(1);
            farthest = farthest.max(away(site, &young, site.beside(4, 0, 0)));
        }
        farthest > 7.0
    };
    assert!(!flees(&mut site, 0));
    assert!(flees(&mut site, 1));
}

#[test]
fn foxes_get_stuck_in_the_snow() {
    let mut site = yard();
    site.client.command("time set midnight");
    for dx in -14..=14 {
        for dz in -14..=14 {
            put(&site.game, site.beside(dx, 1, dz), block::SNOW);
        }
    }
    let mut stuck = 0;
    for _ in 0..4 {
        let at = site.beside(-9, 0, 0);
        let fox = fox(&mut site, at);
        let at = site.beside(3, 0, 0);
        let rabbit = hatch(&mut site, Species::Rabbit, at);
        site.client.stand(above(site.beside(0, 0, 20)), 0.0, 0.0);
        let mut times = 0;
        for _ in 0..400 {
            site.client.wait(1);
            times += u32::from(now(&site, &fox).unwrap().poses(pose::STUCK));
        }
        stuck += u32::from(times > 0);
        assert!(times <= 120, "{times}");
        for mob in [fox, rabbit] {
            if now(&site, &mob).is_some() {
                adjust(&site, &mob, |mob| mob.dying = 1);
            }
        }
        site.client.wait(25);
    }
    assert!(stuck >= 3, "{stuck}");
}

#[test]
fn foxes_live_in_taigas() {
    use mc_core::herds;
    let game = start_with_animals(&Ram::new());
    let game = game.borrow();
    let (mut groups, mut young, mut full, mut white, mut all) = (0, 0, 0, 0, 0);
    for x in -200..200 {
        for z in -200..200 {
            let herd = herds::herd(&game.world.terrain, (x, z));
            let foxes = herd.iter().enumerate();
            let foxes = foxes.filter_map(|(i, fox)| Some((i, fox.as_ref()?)));
            let foxes: Vec<_> = foxes.filter(|(_, a)| a.species == Species::Fox).collect();
            groups += usize::from(!foxes.is_empty());
            let first = foxes.first().map_or(0, |(_, fox)| fox.bond.variant);
            for (i, fox) in foxes {
                assert_eq!(fox.age < 0, i >= 2);
                white += usize::from(fox.bond.variant == 1);
                all += 1;
                assert_eq!(fox.bond.variant, first);
                young += usize::from(i >= 2);
                full += usize::from(fox.coat.colour > 0);
            }
        }
    }
    println!("{groups} groups, {young} of {all} are young, {white} white, {full} carry something");
    // Only those right next to a taiga are red.
    assert!(white > all * 8 / 10);
    assert!(groups > 20 && young > groups / 2 && full > groups / 4);
}

#[test]
fn foxes_pick_berries() {
    use mc_core::blocks::{Block, Property};
    let mut site = yard();
    site.client.command("time set midnight");
    let fox = {
        let at = site.beside(0, 0, 0);
        fox(&mut site, at)
    };
    site.client.stand(above(site.beside(0, 0, 14)), 0.0, 0.0);
    let bush = site.beside(7, 1, 2);
    put(&site.game, (bush.0, bush.1 - 1, bush.2), block::GRASS_BLOCK);
    let age = |site: &Site| look(&site.game, bush) - block::SWEET_BERRY_BUSH;

    // Not if monsters and animals must not change anything, and not before they are ripe.
    for (rule, ripe) in [("false", 3), ("true", 1)] {
        site.client
            .command(&format!("gamerule mob_griefing {rule}"));
        put(&site.game, bush, block::SWEET_BERRY_BUSH + ripe);
        site.client.wait(1500);
        assert_eq!(age(&site), ripe);
    }

    for ripe in [3, 2] {
        adjust(&site, &fox, |mob| mob.coat.colour = 0);
        put(&site.game, bush, block::SWEET_BERRY_BUSH + ripe);
        let before = lying(&site, SWEET_BERRIES);
        let mut packets = Vec::new();
        let mut ticks = 0;
        while age(&site) == ripe {
            packets.extend(site.client.wait(1));
            ticks += 1;
            assert!(ticks < 6000);
        }
        let mob = now(&site, &fox).unwrap();
        assert_eq!((age(&site), mob.mouthful()), (1, SWEET_BERRIES));
        assert!(away(&site, &fox, bush) < 2.0);
        // One is in the mouth.
        let new = lying(&site, SWEET_BERRIES) - before;
        let least = u32::from(ripe) - 2;
        assert!((least..=least + 1).contains(&new), "{new}");
        assert_eq!(sounds(&packets, SOUND_SWEET_BERRY_BUSH_PICK_BERRIES), 1);
        println!(
            "{ticks} ticks, {} sniffs",
            sounds(&packets, SOUND_FOX_SNIFF)
        );
    }

    // Glow berries all fall down.
    let roof = site.beside(-5, 3, 2);
    put(&site.game, roof, block::STONE);
    let vine = (roof.0, roof.1 - 1, roof.2);
    let vines = Block::of(block::CAVE_VINES);
    let ripe = vines.with(block::CAVE_VINES, Property::Berries, 0);
    put(&site.game, vine, ripe);
    let mut ticks = 0;
    while look(&site.game, vine) == ripe {
        site.client.wait(1);
        ticks += 1;
        assert!(ticks < 6000);
    }
    assert_eq!(look(&site.game, vine), block::CAVE_VINES);
    assert_eq!(lying(&site, GLOW_BERRIES), 1);
}
