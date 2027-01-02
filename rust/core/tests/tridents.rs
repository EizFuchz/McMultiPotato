//! Throwing tridents, what their enchantments do, and who gets them back.

mod common;

use common::{
    client::{Packet, TestClient},
    duel::{Duel, HAND},
    site::{Site, above, find, put},
};
use mc_core::{
    bytes::{Put, Reader},
    enchantments::kind::{CHANNELING, IMPALING, LOYALTY, RIPTIDE, UNBREAKING},
    generated::feats::{ADVENTURE_SHOOT_ARROW, ADVENTURE_THROW_TRIDENT},
    generated::ids::{
        block,
        item::*,
        packet::play::{clientbound, serverbound},
        registry::*,
    },
    herds::Species,
    mobs::{MAX_ANIMALS, Mob},
    shots::Shot,
};

const RELEASE: i32 = 6;
const SOUTH: f32 = 0.0;
const NORTH: f32 = 180.0;

fn shots(site: &Site) -> Vec<Shot> {
    let game = site.game.borrow();
    game.shots.list().iter().flatten().copied().collect()
}

/// Holds up the trident in the hand for some ticks, and lets go.
fn throw(client: &mut TestClient, yaw: f32, pitch: f32, ticks: u32) -> Vec<Packet> {
    client.use_item(yaw, pitch);
    client.wait(ticks);
    client.act(RELEASE, (0, 0, 0));
    client.read()
}

fn hears(packets: &[Packet], sound: i32) -> bool {
    let mut sounds = packets.iter().filter(|p| p.0 == clientbound::SOUND);
    sounds.any(|p| Reader(&p.1).varint() == Some(sound + 1))
}

/// What a client knows about a trident: whether it flies through walls, whether it is stuck, the
/// level of loyalty, and whether it shines.
fn details(packets: &[Packet], id: u16) -> Vec<[u8; 4]> {
    let data = packets
        .iter()
        .filter(|p| p.0 == clientbound::SET_ENTITY_DATA);
    let read = |p: &Packet| {
        let mut p = Reader(&p.1);
        (p.varint() == Some(id.into())).then_some(())?;
        let mut all = [0; 4];
        for (value, name) in all.iter_mut().zip([[8, 0], [10, 8], [11, 0], [12, 8]]) {
            assert_eq!([p.u8().unwrap(), p.u8().unwrap()], name);
            *value = p.u8().unwrap();
        }
        assert_eq!(p.0, &[0xFF][..]);
        Some(all)
    };
    data.filter_map(read).collect()
}

/// A wall in the south of the platform, 3 blocks behind the player.
fn wall(site: &Site) {
    for dx in -4..=4 {
        for dy in 1..=5 {
            put(&site.game, site.beside(dx, dy, 4), block::STONE);
        }
    }
}

#[test]
fn it_takes_half_a_second_to_throw() {
    let mut site = Site::new();
    wall(&site);
    site.give(HAND, TRIDENT, 1);
    throw(&mut site.client, SOUTH, 0.0, 9);
    assert!(shots(&site).is_empty(), "too short");
    assert_eq!(site.count(TRIDENT), 1);

    let told = throw(&mut site.client, SOUTH, 0.0, 10);
    assert!(hears(&told, SOUND_TRIDENT_THROW));
    assert_eq!(site.count(TRIDENT), 0);
    let shot = shots(&site)[0];
    let speed = shot.speed.iter().map(|c| c * c).sum::<f32>().sqrt();
    assert!((2.4..2.6).contains(&speed), "{speed}");
    assert_eq!(details(&told, shot.id).last(), Some(&[0, 0, 0, 0]));
    let mut new = find(&told, clientbound::ADD_ENTITY).unwrap();
    let kind = (new.varint(), new.uuid(), new.varint()).2;
    assert_eq!(kind, Some(ENTITY_TRIDENT));

    let told = site.client.wait(5);
    assert!(hears(&told, SOUND_TRIDENT_HIT_GROUND));
    assert_eq!(details(&told, shot.id).last(), Some(&[0, 1, 0, 0]));
    // It is as good as before, except for the throw.
    let at = shots(&site)[0].spot.exact();
    site.client
        .stand([at[0], at[1] - 1.0, at[2] - 0.5], SOUTH, 0.0);
    site.client.wait(10);
    assert!(shots(&site).is_empty());
    let back = (5..46).map(|slot| site.slot(slot));
    let back: Vec<_> = back.filter(|stack| stack.item == TRIDENT).collect();
    assert_eq!((back.len(), back[0].damage), (1, 1));
}

#[test]
fn in_creative_mode_it_stays_in_the_hand() {
    let mut site = Site::new();
    wall(&site);
    site.client.command("gamemode creative");
    site.give(HAND, TRIDENT, 1);
    throw(&mut site.client, SOUTH, 0.0, 10);
    assert_eq!((shots(&site).len(), site.slot(HAND).damage), (1, 0));
    assert_eq!(site.count(TRIDENT), 1);
}

#[test]
fn the_last_throw_would_break_it() {
    let mut site = Site::new();
    for (damage, flies) in [(248, 1), (249, 0)] {
        site.give(HAND, TRIDENT, 1);
        {
            let mut game = site.game.borrow_mut();
            let inventory = &mut game.players[0].as_mut().unwrap().inventory;
            let stack = inventory.get(HAND);
            inventory.put(HAND, mc_core::inventory::Stack { damage, ..stack });
        }
        let before = shots(&site).len();
        throw(&mut site.client, SOUTH, -60.0, 10);
        assert_eq!(shots(&site).len(), before + flies);
    }
}

#[test]
fn it_hits_once() {
    let mut duel = Duel::new();
    duel.give(0, HAND, TRIDENT);
    duel.with(1, |p| p.body.food = 17); // nothing heals them
    throw(&mut duel.site.client, SOUTH, 0.0, 10);
    let told = duel.site.client.wait(1);
    assert!(hears(&told, SOUND_TRIDENT_HIT));
    assert_eq!(duel.with(1, |p| p.body.health), 12.0);
    assert!(duel.site.has_done(ADVENTURE_THROW_TRIDENT));
    assert!(!duel.site.has_done(ADVENTURE_SHOOT_ARROW));
    // It falls down in front of them.
    duel.wait(40);
    assert_eq!(duel.with(1, |p| p.body.health), 12.0);
    let shot = shots(&duel.site)[0];
    assert!(shot.stuck);
    let at = shot.spot.exact();
    let [x, y, z] = above(duel.site.beside(0, 0, 1));
    assert!((at[0] - x).abs() < 1.0 && (at[2] - z).abs() < 1.5 && (at[1] - y).abs() < 0.2);

    // The other one can't take it.
    duel.other.stand([at[0], y, at[2]], NORTH, 0.0);
    duel.wait(10);
    assert_eq!(shots(&duel.site).len(), 1);
    duel.site.client.stand([at[0], y, at[2]], SOUTH, 0.0);
    duel.wait(10);
    assert!(shots(&duel.site).is_empty());
    assert_eq!(duel.site.count(TRIDENT), 1);
}

#[test]
fn whoever_dies_of_it_was_impaled() {
    let mut duel = Duel::new();
    duel.give(0, HAND, TRIDENT);
    duel.with(1, |p| p.body.health = 3.0);
    throw(&mut duel.site.client, SOUTH, 0.0, 10);
    duel.site.client.wait(1);
    let told = duel.other.read();
    let death = find(&told, clientbound::PLAYER_COMBAT_KILL).unwrap();
    let text = String::from_utf8_lossy(death.0);
    assert!(text.contains("death.attack.trident"), "{text}");
}

#[test]
fn loyal_ones_come_back() {
    for level in 1..=3 {
        let mut site = Site::new();
        wall(&site);
        let enchantments = [(LOYALTY, level), (UNBREAKING, 3)];
        site.charm(0, HAND, TRIDENT, &enchantments);
        let before = site.slot(HAND);
        let mut told = throw(&mut site.client, SOUTH, 0.0, 10);
        let id = shots(&site)[0].id;
        let mut ticks = 0;
        while !shots(&site).is_empty() {
            told.extend(site.client.wait(1));
            ticks += 1;
            assert!(ticks < 200, "{:?}", shots(&site));
        }
        assert!((10..120).contains(&ticks), "{ticks}");
        assert!(hears(&told, SOUND_TRIDENT_RETURN));
        let known = details(&told, id);
        assert_eq!(known[0], [0, 0, level, 1]);
        assert_eq!(known.last(), Some(&[2, 0, level, 1]), "through walls");
        let back = site.slot(HAND);
        assert_eq!((back.item, back.extra), (TRIDENT, before.extra));
    }
}

#[test]
fn loyal_ones_wait_for_a_free_hand() {
    let mut site = Site::new();
    wall(&site);
    site.charm(0, HAND, TRIDENT, &[(LOYALTY, 3)]);
    throw(&mut site.client, SOUTH, 0.0, 10);
    for slot in 9..46 {
        site.give(slot, DIRT, 64);
    }
    site.client.wait(1500);
    assert_eq!(shots(&site).len(), 1, "it flies around the player");
    site.give(HAND, 0, 0);
    site.client.wait(10);
    assert_eq!(site.slot(HAND).item, TRIDENT);

    // It doesn't come back to someone who is dead.
    throw(&mut site.client, SOUTH, 0.0, 10);
    site.client.command("kill");
    site.client.wait(20);
    assert!(shots(&site).is_empty());
    let game = site.game.borrow();
    let mut lies = game.pile.items().iter().flatten();
    assert!(lies.any(|item| item.stack.item == TRIDENT));
}

#[test]
fn water_does_not_slow_it_down() {
    let mut far = Vec::new();
    for water in [block::AIR, block::WATER] {
        let mut site = Site::new();
        for dz in 2..40 {
            for dx in -1..=1 {
                for dy in 1..=4 {
                    put(&site.game, site.beside(dx, dy, dz), water);
                }
            }
        }
        site.give(HAND, TRIDENT, 1);
        throw(&mut site.client, SOUTH, 0.0, 10);
        site.client.wait(10);
        far.push(shots(&site)[0].spot.exact()[2] - f64::from(site.floor.2));
    }
    assert!((far[0] - far[1]).abs() < 0.5 && far[1] > 20.0, "{far:?}");
}

/// A grown animal on the platform.
fn summon(site: &mut Site, species: Species, [dx, dy, dz]: [i32; 3]) -> Mob {
    site.game.borrow_mut().mobs.limit = MAX_ANIMALS;
    let held = site.slot(HAND);
    site.give(HAND, species.egg(), 1);
    let at = site.beside(dx, dy, dz);
    site.client.click(at, 1, [0.5, 1.0, 0.5]);
    let mut game = site.game.borrow_mut();
    game.players[0].as_mut().unwrap().inventory.put(HAND, held);
    let mob = game
        .mobs
        .animals()
        .find(|m| m.species == species && m.motion.spot.cell.y > 150);
    *mob.unwrap()
}

#[test]
fn impaling_hurts_fish() {
    // The blow, and a throw.
    for (species, health, hit, thrown) in [
        (Species::Squid, 60.0, 9.0 + 12.5, 8.0 + 12.5),
        (Species::Cow, 60.0, 9.0, 8.0),
    ] {
        for is_thrown in [false, true] {
            let mut site = Site::new();
            site.charm(0, HAND, TRIDENT, &[(IMPALING, 5)]);
            let mob = summon(&mut site, species, [0, 0, 2]);
            let change = |site: &Site, act: &dyn Fn(&mut Mob)| {
                let mut game = site.game.borrow_mut();
                act(game.mobs.all_mut().find(|m| m.id == mob.id).unwrap());
            };
            change(&site, &|mob| mob.health = health);
            site.client.wait(30);
            change(&site, &|mob| {
                mob.health = health;
                mob.motion = mc_core::walking::Motion::new(mc_core::walking::Spot::new(above((
                    site.floor.0,
                    site.floor.1,
                    site.floor.2 + 2,
                ))));
            });
            if is_thrown {
                throw(&mut site.client, SOUTH, 30.0, 10);
                site.client.wait(2);
            } else {
                let id = mob.id.into();
                site.client.write(serverbound::ATTACK, |p| p.varint(id));
            }
            let game = site.game.borrow();
            let lost = health - game.mobs.get(mob.id).unwrap().health;
            let expected = if is_thrown { thrown } else { hit };
            assert!((lost - expected).abs() < 0.01, "{species:?}: {lost}");
        }
    }
}

#[test]
fn lightning_follows_in_a_thunderstorm() {
    for (weather, strikes) in [("rain", false), ("thunder", true)] {
        let mut duel = Duel::new();
        duel.site.client.command(&format!("weather {weather}"));
        duel.wait(200);
        duel.site.charm(0, HAND, TRIDENT, &[(CHANNELING, 1)]);
        duel.with(1, |p| p.body.health = 20.0);
        let mut told = throw(&mut duel.site.client, SOUTH, 0.0, 10);
        told.extend(duel.site.client.wait(1));
        assert!(hears(&told, SOUND_TRIDENT_HIT));
        assert_eq!(hears(&told, SOUND_TRIDENT_THUNDER), strikes);
        let bolts = told.iter().filter(|p| p.0 == clientbound::ADD_ENTITY);
        let bolts = bolts.filter(|p| {
            let mut p = Reader(&p.1);
            (p.varint(), p.uuid(), p.varint()).2 == Some(ENTITY_LIGHTNING_BOLT)
        });
        assert_eq!(bolts.count(), usize::from(strikes));
    }
}

#[test]
fn players_spin_through_water() {
    let mut duel = Duel::new();
    duel.site.charm(0, HAND, TRIDENT, &[(RIPTIDE, 3)]);
    duel.with(1, |p| p.body.food = 17); // nothing heals them
    let flags = |duel: &Duel| duel.with(0, |p| p.use_flags());
    // Not where it is dry.
    throw(&mut duel.site.client, SOUTH, 0.0, 10);
    assert_eq!((flags(&duel), duel.damage_of(0, HAND)), (0, 0));
    assert!(shots(&duel.site).is_empty());

    let feet = duel.site.beside(0, 1, 0);
    put(&duel.site.game, feet, block::WATER);
    duel.site.client.use_item(SOUTH, 0.0);
    assert_eq!(flags(&duel), 1);
    duel.wait(10);
    duel.site.client.act(RELEASE, (0, 0, 0));
    let told = duel.other.read();
    assert!(hears(&told, SOUND_TRIDENT_RIPTIDE_3));
    assert_eq!((flags(&duel), duel.damage_of(0, HAND)), (4, 1));
    assert!(shots(&duel.site).is_empty() && duel.site.count(TRIDENT) == 1);
    assert_eq!(
        duel.with(1, |p| p.body.health),
        20.0,
        "they are not there yet"
    );

    let [x, y, z] = above(duel.site.beside(0, 0, 1));
    let near = [x, y, z + 0.5];
    duel.site.client.stand(near, SOUTH, 0.0);
    let [own, _] = duel.wait(1);
    assert_eq!(duel.with(1, |p| p.body.health), 12.0);
    assert_eq!((flags(&duel), duel.damage_of(0, HAND)), (0, 2));
    drop(own);
    duel.wait(20);
    assert_eq!(duel.with(1, |p| p.body.health), 12.0, "only once");
}

#[test]
fn spinning_ends_after_a_second() {
    let mut site = Site::new();
    site.charm(0, HAND, TRIDENT, &[(RIPTIDE, 1)]);
    site.client.command("weather rain");
    site.client.wait(300);
    let told = throw(&mut site.client, SOUTH, 0.0, 10);
    assert!(hears(&told, SOUND_TRIDENT_RIPTIDE_1));
    let flags = |site: &Site| site.game.borrow().players[0].as_ref().unwrap().use_flags();
    site.client.wait(19);
    assert_eq!(flags(&site), 4);
    site.client.wait(1);
    assert_eq!(flags(&site), 0);
}
