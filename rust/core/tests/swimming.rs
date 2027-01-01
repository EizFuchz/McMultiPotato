//! Fish and squid, and what players do with them.

mod common;

use common::{
    client::{Packet, TestClient},
    site::{Site, above, put},
};
use mc_core::{
    blocks::{Blocks, is_wet},
    bytes::{Put, Reader},
    generated::feats::HUSBANDRY_TACTICAL_FISHING,
    generated::ids::{
        block,
        item::*,
        packet::play::{clientbound, serverbound},
        registry::PARTICLE_SQUID_INK,
    },
    herds::Species,
    mobs::Mob,
    terrain::{Kind, WATER_Y},
};

const HAND: usize = 36;
const UP: i32 = 1;
const MIDDLE: [f32; 3] = [0.5, 1.0, 0.5];
const POOL: i32 = 9;

/// A platform with a large pool in the south, 6 blocks deep.
fn pool() -> Site {
    let mut site = Site::new();
    for dx in -POOL - 1..=POOL + 1 {
        for dz in 5..=7 + 2 * POOL {
            let is_edge = dx.abs() > POOL || dz == 5 || dz == 7 + 2 * POOL;
            for dy in -6..=0 {
                let is_water = !is_edge && dy > -6;
                let state = if is_water { block::WATER } else { block::STONE };
                put(&site.game, site.beside(dx, dy, dz), state);
            }
        }
    }
    site.client.command("gamemode creative");
    site.game.borrow_mut().mobs.limit = 32;
    site
}

fn swimmers(site: &Site) -> Vec<Mob> {
    let game = site.game.borrow();
    let animals = game.mobs.animals();
    animals
        .filter(|m| m.species.is_swimmer())
        .copied()
        .collect()
}

/// Puts a creature into the middle of the pool with an egg, and lets the player go away.
fn release(site: &mut Site, item: u16) -> Mob {
    let known: Vec<_> = swimmers(site).iter().map(|mob| mob.id).collect();
    let bottom = site.beside(0, -6, 6 + POOL);
    site.client
        .stand(above(site.beside(0, -6, 5 + POOL)), 0.0, 0.0);
    site.give(HAND, item, 1);
    site.client.click(bottom, UP, MIDDLE);
    let new = swimmers(site)
        .into_iter()
        .find(|mob| !known.contains(&mob.id));
    new.expect("something comes out of it")
}

fn go_away(site: &mut Site) {
    site.client.stand(above(site.beside(0, 0, -4)), 0.0, 0.0);
}

fn now(site: &Site, mob: &Mob) -> Option<Mob> {
    swimmers(site).into_iter().find(|other| other.id == mob.id)
}

fn is_in_water(site: &Site, mob: &Mob) -> bool {
    is_wet(site.game.borrow_mut().world.block(mob.motion.spot.cell))
}

fn write(client: &mut TestClient, kind: i32, mob: &Mob) {
    client.write(kind, |p| {
        p.varint(mob.id.into());
        if kind == serverbound::INTERACT {
            p.varint(0); // main hand
            p.u8(0); // the middle
            p.bool(false);
        }
    });
}

fn shows(packets: &[Packet], kind: i32) -> usize {
    let particles = packets
        .iter()
        .filter(|p| p.0 == clientbound::LEVEL_PARTICLES);
    let kinds = particles.map(|p| Reader(&p.1).varint());
    kinds.filter(|&found| found == Some(kind)).count()
}

#[test]
fn fish_swim_around() {
    let mut site = pool();
    let cod = release(&mut site, COD_SPAWN_EGG);
    let salmon = release(&mut site, SALMON_SPAWN_EGG);
    assert_eq!(
        (cod.species, salmon.species),
        (Species::Cod, Species::Salmon)
    );
    go_away(&mut site);
    for fish in [cod, salmon] {
        let (mut way, mut fastest) = (0.0, 0.0f32);
        let mut last = now(&site, &fish).unwrap().motion.spot;
        let (mut lowest, mut highest) = (0, -10);
        for _ in 0..4000 {
            site.client.wait(1);
            let fish = now(&site, &fish).expect("it is fine");
            assert!(is_in_water(&site, &fish), "{:?}", fish.motion);
            let spot = fish.motion.spot;
            let step = last.square_to(&spot).sqrt();
            let height = spot.cell.y - site.floor.1;
            (lowest, highest) = (lowest.min(height), highest.max(height));
            (way, fastest) = (way + step, fastest.max(step));
            last = spot;
        }
        assert!((60.0..300.0).contains(&way), "{way} blocks in 200 s");
        assert!((0.05..0.5).contains(&fastest), "{fastest} per tick");
        assert!(lowest <= -4 && highest >= -1, "{lowest} to {highest}");
    }
}

#[test]
fn fish_keep_away_from_players() {
    let mut site = pool();
    let cod = release(&mut site, COD_SPAWN_EGG);
    go_away(&mut site);
    site.client.wait(400);
    let mut away = 0.0;
    const TIMES: usize = 20;
    for _ in 0..TIMES {
        let fish = now(&site, &cod).unwrap().motion.spot;
        let [x, y, z] = fish.exact();
        site.client.stand([x, y, z], 0.0, 0.0);
        site.client.wait(60);
        let fish = now(&site, &cod).unwrap().motion.spot.exact();
        away += ((fish[0] - x).powi(2) + (fish[2] - z).powi(2)).sqrt();
        go_away(&mut site);
        site.client.wait(100);
    }
    let away = away / TIMES as f64;
    assert!(away > 3.0, "{away} blocks after 3 s");
}

#[test]
fn fish_need_water() {
    let mut site = Site::new();
    site.game.borrow_mut().mobs.limit = 32;
    site.client.command("gamemode creative");
    site.give(HAND, COD_SPAWN_EGG, 1);
    let floor = site.beside(3, 0, 0);
    site.client.click(floor, UP, MIDDLE);
    let cod = swimmers(&site)[0];
    go_away(&mut site);
    let mut highest = 0.0f32;
    let mut ticks = 0;
    while now(&site, &cod).is_some_and(|cod| cod.dying == 0) {
        site.client.wait(1);
        ticks += 1;
        if let Some(cod) = now(&site, &cod) {
            let y = (cod.motion.spot.cell.y - floor.1 - 1) as f32 + cod.motion.spot.part[1];
            highest = highest.max(y);
        }
    }
    assert!((0.5..1.5).contains(&highest), "it jumps {highest} high");
    // 16 seconds until it hurts, and then once in a second, 2 of 3 points each time.
    assert!((335..350).contains(&ticks), "{ticks} ticks");
}

#[test]
fn fish_fit_into_buckets() {
    let mut site = pool();
    site.client.command("gamemode survival");
    let cod = release(&mut site, COD_SPAWN_EGG);
    site.client.wait(5);
    site.give(HAND, WATER_BUCKET, 1);
    write(&mut site.client, serverbound::INTERACT, &cod);
    assert_eq!(site.slot(HAND).item, COD_BUCKET);
    assert!(site.has_done(HUSBANDRY_TACTICAL_FISHING));
    let packets = site.client.wait(3);
    assert!(now(&site, &cod).is_none());
    let gone = packets.iter().any(|p| p.0 == clientbound::REMOVE_ENTITIES);
    assert!(gone);

    let edge = site.beside(0, 0, 5);
    site.client.stand(above(site.beside(0, 0, 3)), 0.0, 0.0);
    site.client.click(edge, UP, MIDDLE);
    assert_eq!(site.slot(HAND).item, BUCKET);
    let fish = swimmers(&site);
    assert_eq!(fish.len(), 1);
    assert_eq!(fish[0].species, Species::Cod);
    assert!(is_in_water(&site, &fish[0]), "there is water with it");

    // Squid don't fit.
    let squid = release(&mut site, SQUID_SPAWN_EGG);
    site.give(HAND, WATER_BUCKET, 1);
    write(&mut site.client, serverbound::INTERACT, &squid);
    assert_eq!(site.slot(HAND).item, WATER_BUCKET);
}

#[test]
fn squid_glide_and_squirt() {
    let mut site = pool();
    let squid = release(&mut site, SQUID_SPAWN_EGG);
    go_away(&mut site);
    let (mut way, mut motions) = (0.0, 0);
    let mut last = now(&site, &squid).unwrap().motion.spot;
    for _ in 0..4000 {
        let packets = site.client.wait(1);
        let moved = packets
            .iter()
            .filter(|p| p.0 == clientbound::SET_ENTITY_MOTION);
        motions += moved.count();
        let spot = now(&site, &squid).expect("it is fine").motion.spot;
        way += last.square_to(&spot).sqrt();
        last = spot;
    }
    assert!((100.0..700.0).contains(&way), "{way} blocks in 200 s");
    assert!((60..=96).contains(&motions), "{motions} strokes");

    let [x, y, z] = last.exact();
    site.client.stand([x, y, z], 0.0, 0.0);
    site.client.command("gamemode survival");
    site.client.wait(20);
    write(&mut site.client, serverbound::ATTACK, &squid);
    let packets = site.client.read();
    assert_eq!(shows(&packets, PARTICLE_SQUID_INK), 1);
    let mut blows = 1;
    while now(&site, &squid).is_some_and(|squid| squid.dying == 0) {
        if let Some(squid) = now(&site, &squid) {
            let [x, y, z] = squid.motion.spot.exact();
            site.client.stand([x, y, z], 0.0, 0.0);
        }
        write(&mut site.client, serverbound::ATTACK, &squid);
        site.client.wait(20);
        blows += 1;
        assert!(blows < 30);
    }
    site.client.wait(100);
    let game = site.game.borrow();
    let player = game.players[0].as_ref().unwrap();
    let lies = game.pile.items().iter().flatten();
    let lies = lies.filter(|item| item.stack.item == INK_SAC).count();
    let mut slots = 9..45;
    let has = slots.any(|slot| player.inventory.get(slot).item == INK_SAC);
    assert!(lies > 0 || has);
}

/// The nearest place in the open sea.
fn sea(site: &Site) -> (i32, i32) {
    let game = site.game.borrow();
    let mut places = (0..2000).flat_map(|i| [(i * 16, 0), (0, i * 16), (-i * 16, 0), (0, -i * 16)]);
    let is_deep = |x: i32, z: i32| game.world.terrain.column(x, z).kind == Kind::DeepOcean;
    let is_open = |&(x, z): &(i32, i32)| {
        let around = [(0, 0), (48, 0), (-48, 0), (0, 48), (0, -48)];
        around.iter().all(|(dx, dz)| is_deep(x + dx, z + dz))
    };
    places.find(is_open).unwrap()
}

#[test]
fn life_in_the_sea_comes_and_goes() {
    let mut site = Site::new();
    site.game.borrow_mut().mobs.limit = 32;
    site.client.command("gamemode creative");
    let (x, z) = sea(&site);
    let raft = (x, WATER_Y + 1, z);
    put(&site.game, raft, block::STONE);
    site.client.stand(above(raft), 0.0, 0.0);
    let (mut cods, mut squid) = (0, 0);
    for _ in 0..30 {
        site.client.wait(1200);
        let all = swimmers(&site);
        assert!(all.len() <= 8, "{}", all.len());
        for mob in &all {
            assert!(is_in_water(&site, mob), "{:?}", mob.motion);
            match mob.species {
                Species::Cod => cods += 1,
                Species::Squid => squid += 1,
                other => panic!("{other:?}"),
            }
        }
        // They vanish when nobody is near, and nothing about them is stored.
        site.client.stand(above(site.floor), 0.0, 0.0);
        site.client.wait(20);
        assert!(swimmers(&site).is_empty());
        site.client.stand(above(raft), 0.0, 0.0);
    }
    assert!(cods + squid >= 6 * 30, "{cods} cods, {squid} squid");
    assert!(cods > 2 * squid && squid > 0, "{cods} cods, {squid} squid");
}
