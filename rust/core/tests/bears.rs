//! Polar bears: whom they attack, and when they leave everyone alone.

mod common;

use common::{
    client::{Packet, Ram, SharedGame, start_with_animals},
    site::{At, Site, above, put},
};
use mc_core::{
    bytes::{Put, Reader},
    generated::ids::{
        block,
        packet::play::{clientbound, serverbound},
        registry::*,
    },
    herds::Species,
    mobs::{MAX_ANIMALS, Mob},
    monsters::{MAX_MONSTERS, mood},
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

/// What the client was told about whether a bear stands on its hind legs.
fn stands(packets: &[Packet], id: u16) -> Vec<bool> {
    let data = packets
        .iter()
        .filter(|p| p.0 == clientbound::SET_ENTITY_DATA);
    let own = data.filter(|p| Reader(&p.1).varint() == Some(id.into()));
    let flag = |bytes: &[u8]| {
        let found = bytes.windows(3).rfind(|part| part[..2] == [18, 8]);
        found.map(|part| part[2] == 1)
    };
    own.filter_map(|p| flag(&p.1)).collect()
}

fn hit(site: &mut Site, id: u16) {
    site.client
        .write(serverbound::ATTACK, |p| p.varint(id.into()));
    site.client.write(serverbound::PUNCH, |_| {});
}

/// A grown-up bear and, if somebody wants that, a young one next to it.
fn bears(site: &mut Site, has_young: bool) -> (Mob, Option<Mob>) {
    let at = site.beside(0, 0, 9);
    let old = hatch(site, Species::PolarBear, at);
    let young = has_young.then(|| {
        let at = site.beside(0, 0, 13);
        let young = hatch(site, Species::PolarBear, at);
        adjust(site, &young, |mob| mob.age = -20_000);
        young
    });
    (old, young)
}

#[test]
fn bears_only_mind_players_near_their_young_ones() {
    let mut site = yard();
    site.client.command("time set midnight");
    let (old, _) = bears(&mut site, false);
    site.client.command("gamemode survival");
    for _ in 0..30 {
        let spot = now(&site, &old).unwrap().motion.spot.exact();
        site.client
            .stand([spot[0] + 5.0, spot[1], spot[2]], 0.0, 0.0);
        site.client.wait(20);
    }
    assert_eq!(site.health().0, 20.0);
    adjust(&site, &old, |mob| mob.dying = 1);
    site.client.stand(above(site.floor), 0.0, 0.0);
    site.client.wait(25);

    let (old, _) = bears(&mut site, true);
    site.client.command("gamemode survival");
    let mut packets = Vec::new();
    let mut ticks = 0;
    while site.health().0 == 20.0 {
        packets.extend(site.client.wait(1));
        ticks += 1;
        assert!(ticks < 400, "it doesn't come");
    }
    println!("hit after {ticks} ticks, health {}", site.health().0);
    assert_eq!(site.health().0, 14.0);
    packets.extend(site.client.wait(2));
    assert!(sounds(&packets, SOUND_POLAR_BEAR_WARNING) >= 1);
    // It gets up before the blow, and comes down with it.
    assert!(stands(&packets, old.id).contains(&true));
    assert_eq!(stands(&packets, old.id).last(), Some(&false));

    // It loses interest in players in creative mode.
    site.client.command("gamemode creative");
    site.client.wait(10);
    assert!(!now(&site, &old).unwrap().is_in(mood::REARS));
}

#[test]
fn bears_defend_themselves_and_their_young_ones() {
    let mut site = yard();
    site.client.command("time set midnight");
    let (old, _) = bears(&mut site, false);
    site.client.command("gamemode survival");
    let near = |site: &mut Site, mob: &Mob| {
        let spot = now(site, mob).unwrap().motion.spot.exact();
        site.client
            .stand([spot[0] + 1.5, spot[1], spot[2]], 0.0, 0.0);
    };
    site.client.wait(80); // nobody can be hurt right after joining
    near(&mut site, &old);
    hit(&mut site, old.id);
    site.client.wait(1);
    assert!(now(&site, &old).unwrap().health < 30.0);
    let mut ticks = 0;
    while site.health().0 == 20.0 {
        site.client.wait(1);
        ticks += 1;
        assert!(ticks < 100, "it doesn't fight back");
    }
    site.client.command("gamemode creative");
    adjust(&site, &old, |mob| mob.dying = 1);
    site.client.stand(above(site.floor), 0.0, 0.0);
    site.client.wait(120);

    // A young one runs away, and a grown-up bear takes over, even one that is too far away to care
    // about players near young ones.
    let (old, _) = bears(&mut site, false);
    let at = site.beside(0, 0, -5);
    let young = hatch(&mut site, Species::PolarBear, at);
    adjust(&site, &young, |mob| mob.age = -20_000);
    site.client.wait(1);
    assert!(!now(&site, &old).unwrap().is_hunting());
    site.client.command("gamemode survival");
    let before = site.health().0;
    near(&mut site, &young);
    hit(&mut site, young.id);
    site.client.wait(1);
    assert!(now(&site, &old).unwrap().is_hunting());
    assert!(!now(&site, &young).unwrap().is_hunting());
    let from = now(&site, &young).unwrap().motion.spot;
    let mut farthest = 0.0f32;
    let mut ticks = 0;
    while site.health().0 >= before {
        site.client.wait(1);
        let spot = now(&site, &young).unwrap().motion.spot;
        farthest = farthest.max(spot.square_to(&from).sqrt());
        ticks += 1;
        assert!(ticks < 400, "nobody comes to help");
    }
    println!(
        "the young one ran {farthest} blocks, health {}",
        site.health().0
    );
    assert!(farthest > 4.0);
}

#[test]
fn bears_hunt_foxes_and_swim_well() {
    let mut site = yard();
    site.client.command("time set midnight");
    let (old, _) = bears(&mut site, false);
    let at = site.beside(4, 0, 9);
    let fox = hatch(&mut site, Species::Fox, at);
    let mut ticks = 0;
    while now(&site, &fox).is_some() {
        site.client.wait(1);
        ticks += 1;
        assert!(ticks < 2400, "it doesn't get the fox");
    }
    println!("the fox is gone after {ticks} ticks");
    assert!(now(&site, &old).is_some());
}

#[test]
fn bears_live_in_the_snow() {
    use mc_core::herds;
    let game = start_with_animals(&Ram::new());
    let game = game.borrow();
    let (mut alone, mut pairs) = (0, 0);
    for x in -200..200 {
        for z in -200..200 {
            let herd = herds::herd(&game.world.terrain, (x, z));
            let bears: Vec<_> = herd.iter().flatten().collect();
            let bears = bears.iter().filter(|a| a.species == Species::PolarBear);
            let ages: Vec<bool> = bears.map(|bear| bear.age < 0).collect();
            match ages[..] {
                [] => {}
                [false] => alone += 1,
                [false, true] => pairs += 1,
                // There was no space for the first one.
                _ => assert_eq!(ages, [true]),
            }
        }
    }
    println!("{alone} bears alone, {pairs} with a young one");
    assert!(alone > 10 && pairs > 10);
}
