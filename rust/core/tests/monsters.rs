//! Monsters: when they come and go, and how each kind attacks.

mod common;

use std::collections::BTreeSet;

use common::{
    client::{Packet, Ram, SharedGame, TestClient, start_with_animals},
    site::{At, Site, above, click, find, look, put},
};
use mc_core::{
    blocks::{Block, Blocks, Pos, Property, flags},
    bytes::{Put, Reader},
    effects::{Effect, Effects},
    game::Player,
    gear::{Gear, Tool},
    generated::feats::STORY_DEFLECT_ARROW,
    generated::ids::{
        block, effect,
        item::*,
        packet::play::{clientbound, serverbound},
        registry::*,
    },
    herds::Species,
    loose::Pile,
    mobs::Mob,
    monsters::{MAX_MONSTERS, mood},
    terrain::{Kind, Terrain},
};

const UP: i32 = 1;

/// A platform at night, where nothing comes by itself.
fn night() -> Site {
    let mut site = Site::new();
    site.client.command("time set midnight");
    site
}

/// Lets a monster come out of a spawn egg on some block.
fn summon(site: &mut Site, species: Species, at: At) -> Mob {
    let limit = |limit| site.game.borrow_mut().mobs.monster_limit = limit;
    limit(MAX_MONSTERS);
    let before: Vec<u16> = monsters(&site.game).iter().map(|mob| mob.id).collect();
    let own = with(site, |p| p.at);
    site.client.command("gamemode creative");
    site.client.stand(above((at.0, at.1, at.2 + 2)), 0.0, 0.0);
    site.client.hold(species.egg().into());
    site.client.click(at, UP, [0.5, 1.0, 0.5]);
    site.client.hold(0);
    site.client.stand(own, 0.0, 0.0);
    site.client.command("gamemode survival");
    site.game.borrow_mut().mobs.monster_limit = 0;
    let now = monsters(&site.game);
    let new: Vec<_> = now.iter().filter(|m| !before.contains(&m.id)).collect();
    assert_eq!(new.len(), 1, "{species:?}");
    assert_eq!(new[0].species, species);
    // Some have armour or a weapon, which only disturbs here too.
    let bare = Gear {
        tool: if species.is_archer() {
            Tool::Bow
        } else {
            Tool::Nothing
        },
        ..Gear::default()
    };
    let mut mob = dress(site, new[0], bare);
    if mob.is_young() {
        // They are faster, which only disturbs here.
        kill(site, &mob);
        mob = summon(site, species, at);
    }
    mob
}

/// Gives a monster other things.
fn dress(site: &Site, mob: &Mob, gear: Gear) -> Mob {
    let mut game = site.game.borrow_mut();
    let mob = game.mobs.monsters_mut().find(|m| m.id == mob.id).unwrap();
    mob.gear = gear;
    *mob
}

/// The things that clients were told to show on someone, as places and items.
fn shown(packets: &[Packet], id: u16) -> Vec<(u8, u16)> {
    let mut all = Vec::new();
    for (_, contents) in packets.iter().filter(|p| p.0 == clientbound::SET_EQUIPMENT) {
        let mut p = Reader(contents);
        if p.varint() != Some(id.into()) {
            continue;
        }
        while let Some(place) = p.u8() {
            let count = p.varint().unwrap();
            let item = if count > 0 { p.varint().unwrap() } else { 0 };
            if count > 0 {
                assert_eq!((p.varint(), p.varint()), (Some(0), Some(0)));
            }
            all.push((place & 0x7F, item as u16));
            assert_eq!(place & 0x80 == 0, p.0.is_empty());
        }
    }
    all
}

fn kill(site: &mut Site, mob: &Mob) {
    let before = site.game.borrow().clock.difficulty.name();
    site.client.command("difficulty peaceful");
    site.client.wait(11);
    site.client.command(&format!("difficulty {before}"));
    assert!(now(&site.game, mob).is_none());
}

fn monsters(game: &SharedGame) -> Vec<Mob> {
    game.borrow().mobs.monsters().copied().collect()
}

fn now(game: &SharedGame, mob: &Mob) -> Option<Mob> {
    monsters(game).into_iter().find(|other| other.id == mob.id)
}

fn with<T>(site: &Site, act: impl FnOnce(&mut Player) -> T) -> T {
    act(site.game.borrow_mut().players[0].as_mut().unwrap())
}

fn count(packets: &[Packet], id: i32) -> usize {
    packets.iter().filter(|packet| packet.0 == id).count()
}

/// The kinds of damage that someone suffered.
fn harm(packets: &[Packet], id: i32) -> Vec<i32> {
    let events = packets.iter().filter(|p| p.0 == clientbound::DAMAGE_EVENT);
    let events = events.map(|(_, contents)| {
        let mut p = Reader(contents);
        (p.varint().unwrap(), p.varint().unwrap())
    });
    events.filter(|e| e.0 == id).map(|e| e.1).collect()
}

fn sounds(packets: &[Packet]) -> BTreeSet<i32> {
    let sounds = packets.iter().filter(|p| p.0 == clientbound::SOUND);
    sounds
        .map(|(_, contents)| Reader(contents).varint().unwrap() - 1)
        .collect()
}

/// How far a monster is from the player.
fn away(site: &Site, mob: &Mob) -> f64 {
    let at = with(site, |p| p.at);
    let mob = now(&site.game, mob).unwrap().motion.spot.exact();
    let square = |i: usize| (mob[i] - at[i]).powi(2);
    (square(0) + square(1) + square(2)).sqrt()
}

/// Makes the platform longer to one side.
fn runway(site: &Site, long: i32) {
    for dx in -4..=long {
        for dz in -4..=4 {
            put(&site.game, site.beside(dx, 0, dz), block::STONE);
        }
    }
}

#[test]
fn time_passes_and_is_remembered() {
    let flash = Ram::new();
    let mut site = Site::on(&flash);
    let time = |packets: &[Packet]| {
        let mut p = find(packets, clientbound::SET_TIME)?;
        let head = (p.i64(), p.varint(), p.varint());
        let (_, Some(1), Some(CLOCK_OVERWORLD)) = head else {
            panic!("{head:?}")
        };
        let time = p.varint();
        assert_eq!((p.f32(), p.f32(), p.0.len()), (Some(0.0), Some(1.0), 0));
        time
    };
    let first = time(&site.client.wait(200)).unwrap();
    assert!((1100..1300).contains(&first), "{first}");
    for (word, expected) in [("night", 13_000), ("18000", 18_000), ("day", 25_000)] {
        site.client.command(&format!("time set {word}"));
        let told = time(&site.client.read());
        assert_eq!(told, Some(expected), "it never goes back");
    }
    site.client.command("time add 2d");
    assert_eq!(time(&site.client.read()), Some(73_000));
    site.client.command("time add");
    site.client.command("time add long");
    assert!(time(&site.client.read()).is_none());
    site.client.command("time set never");
    let hint = site.client.read();
    assert!(time(&hint).is_none() && count(&hint, clientbound::SYSTEM_CHAT) == 1);
    site.client.command("time set night");
    site.client.command("difficulty peaceful");
    drop(site);

    let site = Site::on(&flash);
    let clock = site.game.borrow().clock;
    assert!((13_000..13_500).contains(&clock.of_day()) && clock.difficulty.is_peaceful());
}

#[test]
fn zombies_hunt_players() {
    let mut site = night();
    runway(&site, 14);
    let at = site.beside(13, 0, 0);
    let zombie = summon(&mut site, Species::Zombie, at);
    let own = with(&site, |p| p.id);
    let mut packets = site.client.wait(30);
    let far = away(&site, &zombie);
    assert!(far < 13.0, "it comes closer: {far}");
    packets.extend(site.client.wait(120));
    assert!(away(&site, &zombie) < 2.0);
    let blows = harm(&packets, own);
    assert!((1..=8).contains(&blows.len()), "{blows:?}");
    assert!(blows.iter().all(|&kind| kind == DAMAGE_MOB_ATTACK));
    let swings = packets.iter().filter(|(id, contents)| {
        let own = Reader(contents).varint() == Some(zombie.id.into());
        *id == clientbound::SWING_ANIMATION && own
    });
    assert!(swings.count() >= blows.len());

    // Each blow takes one and a half hearts, and there is one second between them.
    with(&site, |p| (p.body.health, p.body.food) = (20.0, 17));
    let packets = site.client.wait(100);
    let blows = harm(&packets, own).len();
    assert!((3..=5).contains(&blows), "{blows}");
    assert_eq!(site.health().0, 20.0 - 3.0 * blows as f32);

    // It can kill, and everyone reads who it was.
    with(&site, |p| p.body.health = 1.0);
    let packets = site.client.wait(30);
    let story = find(&packets, clientbound::PLAYER_COMBAT_KILL).unwrap().0;
    let story = String::from_utf8_lossy(story).into_owned();
    assert!(story.contains("death.attack.mob\t"), "{story:?}");
    assert!(story.contains("translate\0\u{17}entity.minecraft.zombie\0"));

    // Nobody hunts the dead.
    site.client.wait(20);
    let packets = site.client.wait(100);
    assert!(harm(&packets, own).is_empty());
    let zombie = now(&site.game, &zombie).expect("it stays");
    assert!(!zombie.is_in(mood::ATTACKS));
}

#[test]
fn walls_and_the_creative_mode_protect_players() {
    let mut site = night();
    runway(&site, 10);
    // It can't see through a wall across the whole platform.
    for dz in -4..=4 {
        for dy in 1..=3 {
            put(&site.game, site.beside(5, dy, dz), block::STONE);
        }
    }
    let at = site.beside(9, 0, 0);
    let zombie = summon(&mut site, Species::Zombie, at);
    let own = with(&site, |p| p.id);
    assert!(harm(&site.client.wait(200), own).is_empty());
    assert!(away(&site, &zombie) > 4.0);
    // Without the wall, it comes. In creative mode it loses interest again.
    for dz in -4..=4 {
        for dy in 1..=3 {
            put(&site.game, site.beside(5, dy, dz), block::AIR);
        }
    }
    assert!(!harm(&site.client.wait(200), own).is_empty());
    site.client.command("gamemode creative");
    assert!(harm(&site.client.wait(100), own).is_empty());
}

#[test]
fn players_get_something_for_killing_monsters() {
    let mut site = night();
    let mut found = BTreeSet::new();
    let species = [
        Species::Zombie,
        Species::Spider,
        Species::Skeleton,
        Species::Creeper,
    ];
    for round in 0..12 {
        let at = site.beside(2, 0, 0);
        let mob = summon(&mut site, species[round % 4], at);
        site.give(36, NETHERITE_SWORD, 1);
        for _ in 0..10 {
            site.client.wait(13);
            with(&site, |p| p.body.health = 20.0);
            if now(&site.game, &mob).is_none_or(|mob| mob.dying > 0) {
                break;
            }
            let place = now(&site.game, &mob).unwrap().motion.spot.exact();
            site.client
                .stand([place[0] - 1.5, 201.0, place[2]], -90.0, 0.0);
            site.client
                .write(serverbound::ATTACK, |p| p.varint(mob.id.into()));
            site.client.write(serverbound::PUNCH, |_| {});
        }
        site.client.wait(22);
        assert!(now(&site.game, &mob).is_none(), "{:?}", mob.species);
        let game = site.game.borrow();
        let items = game.pile.items().iter().flatten().map(|i| i.stack.item);
        found.extend(items.filter(|&item| item != 0));
    }
    let known = [
        ROTTEN_FLESH,
        BONE,
        ARROW,
        STRING,
        SPIDER_EYE,
        GUNPOWDER,
        BOW,
        IRON_INGOT,
        CARROT,
        POTATO,
        COBBLESTONE,
    ];
    let inventory: Vec<u16> = (9..45).map(|slot| site.slot(slot).item).collect();
    found.extend(inventory.into_iter().filter(|&i| i != 0));
    found.remove(&NETHERITE_SWORD);
    assert!(found.iter().all(|item| known.contains(item)), "{found:?}");
    assert!(found.len() >= 3, "{found:?}");
}

#[test]
fn skeletons_shoot() {
    let mut site = night();
    runway(&site, 12);
    let at = site.beside(9, 0, 0);
    let skeleton = summon(&mut site, Species::Skeleton, at);
    let own = with(&site, |p| p.id);
    let packets = site.client.wait(25);
    let gear = find(&packets, clientbound::SET_EQUIPMENT).unwrap().0;
    let mut gear = Reader(gear);
    assert_eq!(gear.varint(), Some(skeleton.id.into()));
    assert_eq!(
        [gear.varint(), gear.varint(), gear.varint()],
        [Some(0), Some(1), Some(BOW.into())]
    );
    let packets = site.client.wait(300);
    let new: Vec<_> = packets
        .iter()
        .filter(|p| p.0 == clientbound::ADD_ENTITY)
        .filter_map(|(_, contents)| {
            let mut p = Reader(contents);
            let id = p.varint()?;
            p.uuid()?;
            (p.varint()? == ENTITY_ARROW).then_some((id, p))
        })
        .collect();
    assert!((3..=6).contains(&new.len()), "{} arrows", new.len());
    assert!(sounds(&packets).contains(&SOUND_SKELETON_SHOOT));
    let hits = harm(&packets, own);
    assert!(
        hits.len() >= 2 && hits.iter().all(|&h| h == DAMAGE_ARROW),
        "{hits:?}"
    );
    let distance = away(&site, &skeleton);
    assert!((3.0..16.0).contains(&distance), "{distance}");

    // One that misses gets stuck in the wall, and falls when the block is gone.
    let wall = || (-4..=4).flat_map(|dz| (1..=5).map(move |dy| (dy, dz)));
    for (dy, dz) in wall() {
        put(&site.game, site.beside(-4, dy, dz), block::STONE);
    }
    let limit = (0..40).find(|_| {
        site.client.stand(above(site.beside(-3, 0, 3)), 0.0, 0.0);
        site.client.wait(10);
        site.client.stand(above(site.beside(-3, 0, -3)), 0.0, 0.0);
        with(&site, |p| p.body.health = 20.0);
        site.client.wait(10);
        let game = site.game.borrow();
        let mut arrows = game.shots.list().iter().flatten();
        arrows.any(|arrow| {
            let Pos { x, y, .. } = arrow.spot.cell;
            arrow.stuck && x == site.floor.0 - 3 && y > site.floor.1 + 1
        })
    });
    assert!(limit.is_some(), "every arrow hits");
    kill(&mut site, &skeleton);
    let in_wall = |site: &Site| -> Vec<_> {
        let game = site.game.borrow();
        let arrows = game.shots.list().iter().flatten();
        let stuck = arrows.filter(|a| a.stuck && a.spot.cell.x == site.floor.0 - 3);
        stuck.map(|arrow| (arrow.id, arrow.spot.cell.y)).collect()
    };
    let before = in_wall(&site);
    assert!(before.iter().any(|(_, y)| *y > site.floor.1 + 1));
    for (dy, dz) in wall() {
        put(&site.game, site.beside(-4, dy, dz), block::AIR);
    }
    let packets = site.client.wait(30);
    let after = in_wall(&site);
    assert!(
        after.iter().all(|(_, y)| *y == site.floor.1 + 1),
        "{after:?}"
    );
    assert!(find(&packets, clientbound::ENTITY_POSITION_SYNC).is_some());
}

#[test]
fn husks_make_hungry() {
    let mut site = night();
    let at = site.beside(3, 0, 0);
    let husk = summon(&mut site, Species::Husk, at);
    let own = with(&site, |p| p.id);
    let packets = site.client.wait(60);
    assert_eq!(kinds(&harm(&packets, own)), [DAMAGE_MOB_ATTACK]);
    let left = with(&site, |p| {
        (p.effects.level(effect::HUNGER), p.effects.0[0].left)
    });
    assert!(left.0 == 1 && (100..=140).contains(&left.1), "{left:?}");

    // A shield keeps that away too.
    site.give(36, SHIELD, 1);
    with(&site, |p| p.effects = Effects::default());
    let place = now(&site.game, &husk).unwrap().motion.spot.exact();
    let own_place = with(&site, |p| p.at);
    let to = [place[0] - own_place[0], place[2] - own_place[2]];
    let yaw = (-to[0]).atan2(to[1]).to_degrees() as f32;
    site.client.stand(own_place, yaw, 0.0);
    site.client.use_item(yaw, 0.0);
    site.client.wait(6);
    with(&site, |p| p.effects = Effects::default());
    let packets = site.client.wait(60);
    assert!(harm(&packets, own).is_empty());
    assert!(!with(&site, |p| p.effects.has(effect::HUNGER)));
}

#[test]
fn arrows_can_have_effects() {
    let archers = [
        (Species::Stray, effect::SLOWNESS, 0xFF8B_AFE0_u32),
        (Species::Parched, effect::WEAKNESS, 0xFF48_4D48),
    ];
    for (species, gets, colour) in archers {
        let mut site = night();
        runway(&site, 12);
        let at = site.beside(9, 0, 0);
        let archer = summon(&mut site, species, at);
        assert_eq!(archer.health, species.traits().health);
        let own = with(&site, |p| p.id);
        let mut packets = Vec::new();
        let hit = (0..60).any(|_| {
            packets.extend(site.client.wait(10));
            !harm(&packets, own).is_empty()
        });
        assert!(hit, "{species:?}");
        let (level, left) = with(&site, |p| (p.effects.level(gets), p.effects.0[0].left));
        assert!(level == 1 && (580..=600).contains(&left), "{level} {left}");
        // Its stars have the colour of the effect.
        let stars = packets.iter().filter_map(|(id, contents)| {
            let mut p = Reader(contents);
            let is_data = *id == clientbound::SET_ENTITY_DATA && p.varint().is_some();
            (is_data && p.take(5) == Some(&[0, 0, 0, 11, 1])).then(|| p.varint())?
        });
        let stars: Vec<_> = stars.collect();
        assert!(!stars.is_empty() && stars.iter().all(|&c| c as u32 == colour));

        with(&site, |p| p.body.health = 1.0);
        let death = (0..60).find_map(|_| {
            let packets = site.client.wait(10);
            let story = find(&packets, clientbound::PLAYER_COMBAT_KILL)?.0;
            Some(String::from_utf8_lossy(story).into_owned())
        });
        let name = format!("entity.minecraft.{}", species.name());
        let death = death.unwrap();
        assert!(death.contains("death.attack.arrow") && death.contains(&name));
    }
}

#[test]
fn shields_stop_arrows() {
    const OTHER_HAND: usize = 45;
    const EAST: f32 = -90.0;
    let mut site = night();
    runway(&site, 12);
    let at = site.beside(9, 0, 0);
    summon(&mut site, Species::Skeleton, at);
    let own = with(&site, |p| p.id);
    site.give(OTHER_HAND, SHIELD, 1);
    site.client.stand(above(site.floor), EAST, 0.0);
    site.client.write(serverbound::USE_ITEM, |p| {
        p.varint(1);
        p.varint(100);
        p.f32(EAST);
        p.f32(0.0);
    });
    let mut blocked = 0;
    let mut before = Vec::new();
    for _ in 0..250 {
        let flying: Vec<_> = {
            let game = site.game.borrow();
            let arrows = game.shots.list().iter().flatten();
            let flying = arrows.filter(|arrow| !arrow.stuck);
            flying.map(|arrow| arrow.spot.exact()).collect()
        };
        let hangs = flying.iter().any(|at| before.contains(at));
        assert!(!hangs, "they fall down after they bounce off");
        let packets = site.client.wait(1);
        blocked += usize::from(sounds(&packets).contains(&SOUND_SHIELD_BLOCK));
        // One that flies close over the head can still fall down on it from behind.
        let is_behind = flying.iter().any(|at| at[0] < above(site.floor)[0]);
        assert!(harm(&packets, own).is_empty() || is_behind);
        before = flying;
    }
    assert!(blocked >= 2, "{blocked} arrows");
    assert!(site.has_done(STORY_DEFLECT_ARROW));
    assert!(site.slot(OTHER_HAND).damage > 0);
    // It doesn't help from behind.
    site.client.stand(above(site.floor), -EAST, 0.0);
    let packets = site.client.wait(400);
    assert!(harm(&packets, own).contains(&DAMAGE_ARROW));
}

#[test]
fn creepers_explode() {
    let mut site = night();
    runway(&site, 10);
    for dx in -4..=10 {
        for dz in -4..=4 {
            put(&site.game, site.beside(dx, 0, dz), block::DIRT);
            put(&site.game, site.beside(dx, -1, dz), block::OBSIDIAN);
        }
    }
    let at = site.beside(7, 0, 0);
    let creeper = summon(&mut site, Species::Creeper, at);
    let own = with(&site, |p| p.id);
    let mut packets = Vec::new();
    for _ in 0..300 {
        packets.extend(site.client.wait(1));
        if now(&site.game, &creeper).is_none() {
            break;
        }
    }
    assert!(now(&site.game, &creeper).is_none());
    assert!(sounds(&packets).contains(&SOUND_CREEPER_PRIMED));
    let mut blast = find(&packets, clientbound::EXPLODE).unwrap();
    let middle = [(); 3].map(|()| blast.f64().unwrap());
    assert_eq!(middle[1], 201.0);
    assert_eq!(blast.f32(), Some(3.0));
    assert_eq!(harm(&packets, own), [DAMAGE_PLAYER_EXPLOSION]);
    let health = site.health().0;
    assert!((0.0..10.0).contains(&health), "that hurts: {health}");
    assert!(find(&packets, clientbound::SET_ENTITY_MOTION).is_some());

    // The hole appears within the next ticks, but obsidian holds.
    let holes = |site: &Site, dy| {
        let all = (-4..=10).flat_map(|dx| (-4..=4).map(move |dz| (dx, dz)));
        all.filter(|&(dx, dz)| look(&site.game, site.beside(dx, dy, dz)) == block::AIR)
            .count()
    };
    site.client.wait(20);
    let hole = holes(&site, 0);
    assert!((8..40).contains(&hole), "{hole}");
    assert_eq!(holes(&site, -1), 0);
    let known = &site.client.changes;
    let shown = known
        .iter()
        .filter(|&(at, &state)| at.1 == 200 && state == block::AIR);
    assert_eq!(shown.count(), hole, "clients know about it");
    let dirt = {
        let game = site.game.borrow();
        let items = game.pile.items().iter().flatten();
        let dirt = items.filter(|i| i.stack.item == DIRT);
        dirt.map(|i| u32::from(i.stack.count)).sum::<u32>() + site.count(DIRT)
    };
    assert!(dirt > 0 && dirt < hole as u32, "most of it is lost: {dirt}");
}

#[test]
fn creepers_can_burst_into_confetti() {
    for (rule, explodes) in [("creeper_confetti true", 0), ("mob_griefing false", 1)] {
        let mut site = night();
        site.client.command(&format!("gamerule {rule}"));
        let at = site.beside(1, 0, 0);
        let creeper = summon(&mut site, Species::Creeper, at);
        let own = with(&site, |p| p.id);
        let blocks = |site: &Site| {
            let all = (-4..=4).flat_map(|dx| (-4..=4).map(move |dz| (dx, dz)));
            let all = all.map(|(dx, dz)| look(&site.game, site.beside(dx, 0, dz)));
            all.collect::<Vec<_>>()
        };
        let before = blocks(&site);
        let mut packets = Vec::new();
        for _ in 0..300 {
            packets.extend(site.client.wait(1));
            if now(&site.game, &creeper).is_none() {
                break;
            }
        }
        packets.extend(site.client.wait(20));
        assert!(now(&site.game, &creeper).is_none());
        assert!(sounds(&packets).contains(&SOUND_CREEPER_PRIMED));
        let count = |packet| packets.iter().filter(|p| p.0 == packet).count();
        assert_eq!(count(clientbound::EXPLODE), explodes, "{rule}");
        assert_eq!(harm(&packets, own).len(), explodes, "{rule}");
        assert_eq!(blocks(&site), before, "{rule}");
        assert_eq!(count(clientbound::BLOCK_UPDATE), 0, "{rule}");

        // A firework rocket appears, goes off, and is gone.
        let place = |packet, entity: &dyn Fn(&mut Reader) -> bool| {
            let is_it = |p: &(i32, Vec<u8>)| p.0 == packet && entity(&mut Reader(&p.1));
            packets.iter().position(is_it)
        };
        let id = packets.iter().find_map(|(packet, contents)| {
            let mut p = Reader(contents);
            let id = (*packet == clientbound::ADD_ENTITY).then(|| p.varint())??;
            p.take(16)?;
            (p.varint()? == ENTITY_FIREWORK_ROCKET).then_some(id)
        });
        assert_eq!(id.is_some(), explodes == 0);
        let Some(id) = id else {
            continue;
        };
        let order = [
            place(clientbound::ADD_ENTITY, &|p| p.varint() == Some(id)),
            place(clientbound::SET_ENTITY_DATA, &|p| {
                let is_it = p.varint() == Some(id) && p.take(2) == Some(&[8, 7]);
                let is_rocket = (p.varint(), p.varint()) == (Some(1), Some(FIREWORK_ROCKET.into()));
                is_it && is_rocket && p.take(2) == Some(&[1, 0]) && {
                    assert_eq!(p.varint(), Some(COMPONENT_FIREWORKS));
                    assert_eq!((p.varint(), p.varint()), (Some(1), Some(2)));
                    for shape in [1, 4] {
                        assert_eq!(p.varint(), Some(shape));
                        for _ in 0..2 {
                            assert_eq!(p.varint(), Some(4));
                            p.take(4 * 4).unwrap();
                        }
                        assert_eq!(p.take(2), Some(&[0, 1][..]));
                    }
                    p.0 == [0xFF]
                }
            }),
            place(clientbound::ENTITY_EVENT, &|p| {
                (p.i32(), p.u8()) == (Some(id), Some(17))
            }),
            place(clientbound::REMOVE_ENTITIES, &|p| {
                (p.varint(), p.varint()) == (Some(1), Some(id))
            }),
        ];
        assert!(order.is_sorted() && order[0].is_some(), "{order:?}");
    }
}

#[test]
fn creepers_calm_down_when_the_player_leaves() {
    let mut site = night();
    runway(&site, 12);
    let at = site.beside(2, 0, 0);
    let creeper = summon(&mut site, Species::Creeper, at);
    let packets = site.client.wait(20);
    assert!(sounds(&packets).contains(&SOUND_CREEPER_PRIMED));
    site.client.stand(above(site.beside(11, 0, 4)), 0.0, 0.0);
    site.client.wait(12);
    assert!(now(&site.game, &creeper).is_some());
    site.client.command("gamemode creative");
    let packets = site.client.wait(100);
    assert!(find(&packets, clientbound::EXPLODE).is_none());
    assert!(now(&site.game, &creeper).is_some());
}

#[test]
fn explosions_empty_chests_and_break_what_hangs_on_them() {
    let mut site = night();
    let chest = site.beside(3, 1, 0);
    put(&site.game, chest, block::CHEST);
    site.client.click(chest, UP, [0.5, 1.0, 0.5]);
    site.client.wait(1);
    site.give(36, DIAMOND, 8);
    site.client.wait(1);
    const HOTBAR: i16 = 54;
    click(&mut site.client, [1, 0], (HOTBAR, 0, 1), &[], (0, 0));
    site.client
        .write(serverbound::CONTAINER_CLOSE, |p| p.varint(1));
    site.client.wait(1);
    assert_eq!(site.count(DIAMOND), 0);
    for dz in [-2, 2] {
        put(&site.game, site.beside(4, 0, dz), block::DIRT);
        put(&site.game, site.beside(4, 1, dz), block::TORCH);
    }
    let at = site.beside(4, 0, 0);
    summon(&mut site, Species::Creeper, at);
    let packets = site.client.wait(120);
    assert!(find(&packets, clientbound::EXPLODE).is_some());
    site.client.wait(20);
    assert_eq!(look(&site.game, chest), block::AIR);
    let game = site.game.borrow();
    let items = game.pile.items().iter().flatten();
    let diamonds = items.filter(|i| i.stack.item == DIAMOND);
    let lying: u32 = diamonds.map(|i| u32::from(i.stack.count)).sum();
    drop(game);
    assert_eq!(lying + site.count(DIAMOND), 8);
}

#[test]
fn spiders_climb_and_are_peaceful_in_the_sun() {
    let mut site = night();
    runway(&site, 10);
    // The player stands on a pillar.
    for dy in 1..=4 {
        put(&site.game, site.beside(0, dy, 0), block::STONE);
    }
    let top = site.beside(0, 4, 0);
    site.client.stand(above(top), 0.0, 0.0);
    let at = site.beside(8, 0, 0);
    let spider = summon(&mut site, Species::Spider, at);
    let own = with(&site, |p| p.id);
    let packets = site.client.wait(200);
    assert!(!harm(&packets, own).is_empty(), "it climbs up");
    assert_eq!(kinds(&harm(&packets, own)), [DAMAGE_MOB_ATTACK]);

    site.client.command("time set noon");
    with(&site, |p| p.body.health = 20.0);
    site.client.wait(400); // it takes a while to calm down
    with(&site, |p| p.body.health = 20.0);
    assert!(harm(&site.client.wait(200), own).is_empty());
    // Until someone hurts it.
    let place = now(&site.game, &spider).unwrap().motion.spot.exact();
    site.client.stand(place, 0.0, 0.0);
    site.client
        .write(serverbound::ATTACK, |p| p.varint(spider.id.into()));
    assert!(!harm(&site.client.wait(60), own).is_empty());
}

fn kinds(all: &[i32]) -> Vec<i32> {
    BTreeSet::from_iter(all.iter().copied())
        .into_iter()
        .collect()
}

#[test]
fn the_sun_burns_some_monsters() {
    let mut site = night();
    let places = [(-3, -3), (3, -3), (3, 3), (0, -3), (0, 3), (3, 0)];
    site.client.command("gamemode creative");
    let mobs = [
        Species::Zombie,
        Species::Skeleton,
        Species::Creeper,
        Species::Stray,
        Species::Husk,
        Species::Parched,
    ];
    let mut all = Vec::new();
    for (species, (dx, dz)) in mobs.into_iter().zip(places) {
        // Walls keep them where they are.
        for (x, z) in [(dx + 1, dz), (dx - 1, dz), (dx, dz + 1), (dx, dz - 1)] {
            for dy in 1..=2 {
                put(&site.game, site.beside(x, dy, z), block::GLASS);
            }
        }
        let at = site.beside(dx, 0, dz);
        all.push(summon(&mut site, species, at));
        site.client.command("gamemode creative");
    }
    // One of them has a roof.
    let at = site.beside(-3, 0, 3);
    let safe = summon(&mut site, Species::Zombie, at);
    site.client.command("gamemode creative");
    for (x, z) in [(-2, 3), (-4, 3), (-3, 4), (-3, 2)] {
        for dy in 1..=2 {
            put(&site.game, site.beside(x, dy, z), block::GLASS);
        }
    }
    put(&site.game, site.beside(-3, 4, 3), block::STONE);
    site.client.wait(100);
    let health = |mob: &Mob| now(&site.game, mob).map(|mob| mob.health);
    assert!(all.iter().all(|mob| health(mob) == Some(mob.health)));
    site.client.command("time set day");
    let packets = site.client.wait(700);
    let left = all
        .iter()
        .map(|mob| now(&site.game, mob).is_some())
        .collect::<Vec<_>>();
    assert_eq!(left, [false, false, true, false, true, true]);
    assert_eq!(kinds(&harm(&packets, all[0].id.into())), [DAMAGE_ON_FIRE]);
    let safe = now(&site.game, &safe).unwrap();
    assert_eq!(safe.health, 20.0);
}

/// Lets a player stand somewhere in the generated world for a while, and calls `check` for every
/// monster that appears.
fn observe(game: &SharedGame, client: &mut TestClient, ticks: u32, mut check: impl FnMut(&Mob)) {
    let mut known = BTreeSet::new();
    for _ in 0..ticks {
        client.wait(1);
        for mob in monsters(game) {
            if known.insert(mob.id) {
                check(&mob);
            }
        }
    }
}

#[test]
fn monsters_come_at_night() {
    let game = start_with_animals(&Ram::new());
    game.borrow_mut().mobs.limit = 0;
    let mut client = TestClient::enter(&game, "Tester_1");
    let (x, y, z) = game.borrow().spawn;
    let at = [f64::from(x) + 0.5, y.into(), f64::from(z) + 0.5];
    client.stand(at, 0.0, 0.0);
    observe(&game, &mut client, 400, |mob| panic!("{mob:?}"));

    client.command("time set night");
    let mut found = [0; Species::MONSTERS.len()];
    observe(&game, &mut client, 1200, |mob| {
        found[mob.species as usize - Species::Zombie as usize] += 1;
        let Pos { x, y, z } = mob.motion.spot.cell;
        let far = (f64::from(x) - at[0]).hypot(f64::from(z) - at[2]);
        assert!((23.0..90.0).contains(&far), "{far}");
        let below = game.borrow_mut().world.block(Pos { x, y: y - 1, z });
        assert!(Block::of(below).has(flags::FULL));
    });
    println!("{found:?}");
    let count = monsters(&game).len();
    // Up to 12, and the last ones bring up to three others.
    assert!((8..=15).contains(&count), "{count}");
    assert!(found.iter().filter(|&&n| n > 0).count() >= 3);

    // They stay where the player is, and leave with the night's end or the wish for peace.
    client.stand([at[0] + 500.0, at[1], at[2]], 0.0, 0.0);
    client.wait(11);
    let near = |mob: &Mob| f64::from(mob.motion.spot.cell.x) > at[0] + 400.0;
    assert!(monsters(&game).iter().all(near));
    client.wait(400);
    assert!(monsters(&game).len() > 4);
    client.command("difficulty peaceful");
    client.wait(11);
    observe(&game, &mut client, 200, |mob| panic!("{mob:?}"));
}

#[test]
fn storms_bring_monsters_at_day() {
    let game = start_with_animals(&Ram::new());
    game.borrow_mut().mobs.limit = 0;
    let mut client = TestClient::enter(&game, "Tester_1");
    let (x, y, z) = game.borrow().spawn;
    let at = [f64::from(x) + 0.5, y.into(), f64::from(z) + 0.5];
    client.stand(at, 0.0, 0.0);
    client.command("time set day");
    client.command("weather rain 1d");
    observe(&game, &mut client, 1000, |mob| panic!("{mob:?}"));
    client.command("weather thunder 1d");
    let mut found = 0;
    observe(&game, &mut client, 1500, |_| found += 1);
    assert!(found >= 6, "{found}");
}

/// Finds a place far inside of some landscape.
fn middle_of(terrain: &Terrain, land: Kind) -> Option<(i32, i32)> {
    let far = (-40..40).flat_map(|x| (-40..40).map(move |z| (x * 48, z * 48)));
    let is_inside = |&(x, z): &(i32, i32)| {
        let around = [
            (0, 0),
            (60, 0),
            (-60, 0),
            (0, 60),
            (0, -60),
            (40, 40),
            (-40, -40),
        ];
        around
            .iter()
            .all(|(dx, dz)| terrain.column(x + dx, z + dz).kind == land)
    };
    far.into_iter().find(is_inside)
}

#[test]
fn deserts_and_snow_have_their_own_monsters() {
    let game = start_with_animals(&Ram::new());
    game.borrow_mut().mobs.limit = 0;
    let mut client = TestClient::enter(&game, "Tester_1");
    client.command("gamemode creative");
    let lands = [
        (Kind::Desert, vec![Species::Husk, Species::Parched]),
        (Kind::SnowyPlains, vec![Species::Stray]),
        (Kind::Plains, vec![]),
    ];
    for (land, expected) in lands {
        let place = middle_of(&game.borrow().world.terrain, land);
        let (x, z) = place.unwrap_or_else(|| panic!("no {land:?}"));
        let y = game.borrow().world.terrain.column(x, z).ground + 1;
        client.command("time set day");
        client.command("difficulty peaceful");
        client.stand([x.into(), y.into(), z.into()], 0.0, 0.0);
        client.wait(20);
        client.command("difficulty normal");
        client.command("time set night");
        let mut found = Vec::new();
        for _ in 0..4 {
            observe(&game, &mut client, 600, |mob| found.push(mob.species));
            client.command("difficulty peaceful");
            client.wait(11);
            client.command("difficulty normal");
        }
        println!("{land:?}: {found:?}");
        let special = [Species::Husk, Species::Stray, Species::Parched];
        for species in special {
            let is_here = found.contains(&species);
            assert_eq!(is_here, expected.contains(&species), "{land:?} {species:?}");
        }
        assert!(found.contains(&Species::Spider) || found.contains(&Species::Creeper));
    }
}

#[test]
fn caves_are_dark_at_day() {
    let game = start_with_animals(&Ram::new());
    game.borrow_mut().mobs.limit = 0;
    let mut client = TestClient::enter(&game, "Tester_1");
    let (x, y, z) = game.borrow().spawn;
    let at = [f64::from(x) + 0.5, y.into(), f64::from(z) + 0.5];
    client.stand(at, 0.0, 0.0);
    // A tunnel deep below, 30 blocks away.
    let deep = y - 30;
    let dig = |lights: bool| {
        for dx in 30..46 {
            for dz in 0..4 {
                for dy in 0..3 {
                    let is_light = lights && dy == 2 && dx % 5 == 0 && dz == 1;
                    let state = if is_light {
                        block::GLOWSTONE
                    } else {
                        block::AIR
                    };
                    put(&game, (x + dx, deep + dy, z + dz), state);
                }
            }
        }
    };
    dig(true);
    observe(&game, &mut client, 1500, |mob| panic!("{mob:?}"));
    dig(false);
    let mut found = 0;
    observe(&game, &mut client, 1500, |mob| {
        found += 1;
        assert!((deep..deep + 3).contains(&mob.motion.spot.cell.y));
    });
    println!("{found} in the tunnel");
    assert!(found > 0);
}

#[test]
fn a_peaceful_world_heals() {
    let mut site = Site::new();
    site.client.command("difficulty peaceful");
    let told = site.client.read();
    let mut difficulty = find(&told, clientbound::CHANGE_DIFFICULTY).unwrap();
    assert_eq!((difficulty.varint(), difficulty.0), (Some(0), &[1][..]));
    with(&site, |p| (p.body.health, p.body.food) = (5.0, 5));
    site.client.wait(100);
    let (health, food) = site.health();
    assert!(
        (9.0..12.0).contains(&health) && food >= 14,
        "{health} {food}"
    );
    // Nothing comes out of the eggs of monsters.
    site.game.borrow_mut().mobs.monster_limit = MAX_MONSTERS;
    site.give(36, ZOMBIE_SPAWN_EGG, 1);
    site.client.click(site.beside(2, 0, 0), UP, [0.5, 1.0, 0.5]);
    assert!(monsters(&site.game).is_empty());
    assert_eq!(site.slot(36).count, 1);
}

/// Everything that hurts the player while some ticks pass: the kind and how much.
fn wounds(site: &mut Site, ticks: u32) -> Vec<(i32, f32)> {
    let own = with(site, |p| p.id);
    let mut all = Vec::new();
    for _ in 0..ticks {
        with(site, |p| (p.body.health, p.body.food) = (20.0, 17));
        let packets = site.client.wait(1);
        let lost = 20.0 - with(site, |p| p.body.health);
        all.extend(harm(&packets, own).first().map(|&kind| (kind, lost)));
    }
    all
}

#[test]
fn monsters_hurt_more_when_it_is_hard() {
    let mut site = night();
    for (difficulty, number, expected) in [("easy", 1, 2.5), ("normal", 2, 3.0), ("hard", 3, 4.5)] {
        site.client.command(&format!("difficulty {difficulty}"));
        let told = site.client.read();
        let mut told = find(&told, clientbound::CHANGE_DIFFICULTY).unwrap();
        assert_eq!((told.varint(), told.0), (Some(number), &[1][..]));
        let at = site.beside(2, 0, 0);
        let zombie = summon(&mut site, Species::Zombie, at);
        let blows = wounds(&mut site, 60);
        assert!(!blows.is_empty());
        let fits = |&(kind, lost): &(i32, f32)| kind == DAMAGE_MOB_ATTACK && lost == expected;
        assert!(blows.iter().all(fits), "{difficulty}: {blows:?}");
        kill(&mut site, &zombie);
        // Nothing else cares about it.
        let cactus = site.beside(0, 1, 0);
        put(&site.game, cactus, block::CACTUS);
        let pricks = wounds(&mut site, 30);
        assert!(!pricks.is_empty());
        let fits = |&(kind, lost): &(i32, f32)| kind == DAMAGE_CACTUS && lost == 1.0;
        assert!(pricks.iter().all(fits), "{difficulty}: {pricks:?}");
        put(&site.game, cactus, block::AIR);
        site.client.wait(20);
    }
}

#[test]
fn weapons_hurt_more() {
    let mut site = night();
    site.client.command("difficulty hard");
    for (tool, species, expected) in [
        (Tool::Sword, Species::Husk, 12.0),
        (Tool::Shovel, Species::Zombie, 9.75),
    ] {
        let at = site.beside(2, 0, 0);
        let mob = summon(&mut site, species, at);
        let gear = Gear {
            tool,
            ..Gear::default()
        };
        dress(&site, &mob, gear);
        let blows = wounds(&mut site, 60);
        assert!(!blows.is_empty());
        assert!(blows.iter().all(|blow| blow.1 == expected), "{blows:?}");
        let is_hungry = with(&site, |p| p.effects.has(effect::HUNGER));
        assert!(!is_hungry, "only bare hands do that");
        kill(&mut site, &mob);
    }
}

#[test]
fn zombies_charge_with_spears() {
    let mut site = night();
    for dx in -12..=12 {
        for dz in -12..=12 {
            put(&site.game, site.beside(dx, 0, dz), block::STONE);
        }
    }
    let at = site.beside(6, 0, 0);
    let mob = summon(&mut site, Species::Zombie, at);
    let gear = Gear {
        tool: Tool::Spear,
        ..Gear::default()
    };
    dress(&site, &mob, gear);
    let (mut blows, mut times) = (Vec::new(), Vec::new());
    let (mut used, mut nearest, mut turned) = (0, 9.0f64, 0);
    let (mut is_close, mut raised) = (false, None);
    for tick in 0..600 {
        let new = wounds(&mut site, 1);
        if !new.is_empty() {
            times.push(tick);
        }
        blows.extend(new);
        let mob = now(&site.game, &mob).unwrap();
        let (own, other) = (with(&site, |p| p.at), mob.motion.spot.exact());
        let away = (own[0] - other[0]).hypot(own[2] - other[2]);
        nearest = nearest.min(away);
        let holds = mob.is_in(mc_core::monsters::mood::DRAWS);
        if holds {
            used += 1;
            raised = raised.or(Some(tick));
        }
        if away < 2.0 {
            is_close = true;
        } else if is_close && away > 4.5 {
            (is_close, turned) = (false, turned + 1);
        }
    }
    // It walks at 2.3 blocks per second: 3 + 2 points, or a bit more on the way to the player.
    assert!(!blows.is_empty());
    let fits = |&(kind, lost): &(i32, f32)| kind == DAMAGE_SPEAR && (4.0..=6.0).contains(&lost);
    assert!(blows.iter().all(fits), "{blows:?}");
    assert!(times[0] >= raised.unwrap() + 12, "{times:?}");
    assert!(times.windows(2).all(|t| t[1] - t[0] >= 10), "{times:?}");
    assert!(
        turned >= 2,
        "it goes back after each attack: {turned}, {nearest}"
    );
    assert!((230..590).contains(&used), "and rests sometimes: {used}");
    kill(&mut site, &mob);
}

#[test]
fn armour_protects_monsters() {
    let mut site = night();
    for (species, kind, worn, expected) in [
        // An iron sword hurts by 6. Zombies always have 2 points of armour.
        (Species::Zombie, 0, 0, 6.0 * (1.0 - 0.4 / 25.0)),
        (Species::Zombie, 4, 15, 6.0 * (1.0 - 14.0 / 25.0)),
        (Species::Skeleton, 0, 0, 6.0),
        (Species::Skeleton, 0, 1, 6.0 * (1.0 - 0.2 / 25.0)),
        (Species::Skeleton, 5, 15, 6.0 * (1.0 - 18.5 / 25.0)),
    ] {
        let at = site.beside(2, 0, 0);
        let mob = summon(&mut site, species, at);
        let gear = Gear {
            tool: mob.gear.tool,
            kind,
            worn,
            breaks_doors: false,
            has_shell: false,
        };
        dress(&site, &mob, gear);
        site.give(36, IRON_SWORD, 1);
        site.client.wait(20);
        site.client
            .write(serverbound::ATTACK, |p| p.varint(mob.id.into()));
        let lost = 20.0 - now(&site.game, &mob).unwrap().health;
        assert!(
            (lost - expected).abs() < 0.01,
            "{species:?} {gear:?}: {lost}"
        );
        kill(&mut site, &mob);
    }
}

#[test]
fn monsters_drop_what_they_wear() {
    let mut site = night();
    let gear = Gear {
        tool: Tool::Sword,
        kind: 5,
        worn: 15,
        breaks_doors: false,
        has_shell: false,
    };
    let mut dropped = Vec::new();
    for _ in 0..40 {
        let at = site.beside(2, 0, 0);
        let mob = summon(&mut site, Species::Zombie, at);
        dress(&site, &mob, gear);
        for mob in site.game.borrow_mut().mobs.monsters_mut() {
            mob.health = 0.1;
        }
        with(&site, |p| p.body.health = 20.0);
        site.client.wait(12);
        site.client
            .write(serverbound::ATTACK, |p| p.varint(mob.id.into()));
        assert!(now(&site.game, &mob).unwrap().dying > 0);
        let mut game = site.game.borrow_mut();
        let things = game.pile.items().iter().flatten().map(|i| i.stack);
        dropped.extend(things.filter(|s| gear.items().contains(&s.item)));
        *game.pile = Pile::default();
        drop(game);
        site.client.wait(40);
    }
    println!("{dropped:?}");
    assert!(
        (6..=30).contains(&dropped.len()),
        "8.5% of 200 things: {}",
        dropped.len()
    );
    assert!(
        dropped
            .iter()
            .all(|stack| stack.count == 1 && stack.damage > 0)
    );
}

#[test]
fn helmets_keep_the_sun_away_for_a_while() {
    let mut site = night();
    let at = site.beside(3, 0, 0);
    let zombie = summon(&mut site, Species::Zombie, at);
    site.client.command("gamemode creative");
    let gear = Gear {
        tool: Tool::Shovel,
        kind: 0,
        worn: 3,
        breaks_doors: false,
        has_shell: false,
    };
    dress(&site, &zombie, gear);
    let mut other = TestClient::on(&site.game, "Tester_2");
    let mut packets = other.join().1;
    packets.extend(other.wait(10));
    let seen = shown(&packets, zombie.id);
    let expected = [
        (0, IRON_SHOVEL),
        (4, LEATHER_CHESTPLATE),
        (5, LEATHER_HELMET),
    ];
    assert_eq!(seen, expected);
    drop(other);

    site.client.command("time set day");
    let mut ticks = 0;
    let packets = loop {
        let packets = site.client.wait(10);
        ticks += 10;
        let zombie = now(&site.game, &zombie).unwrap();
        if zombie.gear.worn != gear.worn {
            break packets;
        }
        assert!(!zombie.burns() && ticks < 8000);
        if ticks % 6000 == 0 {
            site.client.command("time set day");
        }
    };
    // It loses 1 of 55 every 50 ticks or so.
    println!("{ticks} ticks");
    assert!((1000..6000).contains(&ticks), "{ticks}");
    assert_eq!(shown(&packets, zombie.id), [(5, 0)]);
    let breaks = packets.iter().filter(|(id, contents)| {
        let mut p = Reader(contents);
        *id == clientbound::ENTITY_EVENT && (p.i32(), p.u8()) == (Some(zombie.id.into()), Some(49))
    });
    assert_eq!(breaks.count(), 1);
    site.client.wait(200);
    assert!(now(&site.game, &zombie).is_none_or(|mob| mob.burns() || mob.dying > 0));
}

#[test]
fn some_zombies_break_doors() {
    let mut help = Vec::new();
    for (difficulty, breaks_doors) in [("hard", true), ("hard", false), ("normal", true)] {
        let mut site = night();
        site.client.command(&format!("difficulty {difficulty}"));
        // The player waits in a small house, and looks out above the walls.
        for (dx, dz) in (-1..=1).flat_map(|dx| (-1..=1).map(move |dz| (dx, dz))) {
            for dy in 1..=3 {
                let is_wall = (dx, dz) != (0, 0) && dy == 1 || dy == 3;
                let state = if is_wall { block::GLASS } else { block::AIR };
                put(&site.game, site.beside(dx, dy, dz), state);
            }
        }
        let door = Block::of(block::OAK_DOOR);
        let half = |tall| {
            let east = door.with(block::OAK_DOOR, Property::Facing, 3);
            door.with(east, Property::Tall, tall)
        };
        let [lower, upper] = [site.beside(1, 1, 0), site.beside(1, 2, 0)];
        put(&site.game, lower, half(1));
        put(&site.game, upper, half(0));
        let at = site.beside(3, 0, 4); // it sees the player beside the door
        let zombie = summon(&mut site, Species::Zombie, at);
        let gear = Gear {
            breaks_doors,
            ..Gear::default()
        };
        dress(&site, &zombie, gear);
        let mut stages = Vec::new();
        let mut ticks = 0;
        while ticks < 1500 && look(&site.game, upper) != block::AIR {
            with(&site, |p| p.body.health = 20.0);
            let packets = site.client.wait(1);
            ticks += 1;
            for (_, contents) in packets
                .iter()
                .filter(|p| p.0 == clientbound::BLOCK_DESTRUCTION)
            {
                let mut p = Reader(contents);
                assert_eq!(p.varint(), Some(zombie.id.into()));
                stages.push((p.i64(), p.u8()).1.unwrap());
            }
        }
        let is_gone = look(&site.game, lower) == block::AIR;
        assert_eq!(is_gone, difficulty == "hard" && breaks_doors, "{ticks}");
        if !is_gone {
            assert!(stages.is_empty() && look(&site.game, lower) == half(1));
            continue;
        }
        // It may lose interest in between, and begin again.
        assert!(ticks > 240, "{ticks}");
        assert_eq!(
            stages[stages.len() - 11..],
            [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 255]
        );
        let game = site.game.borrow();
        help.extend(game.pile.items().iter().flatten().map(|i| i.stack.item));
        drop(game);
        let blows = wounds(&mut site, 100);
        assert!(!blows.is_empty(), "it comes in");
    }
    assert_eq!(help, [OAK_DOOR], "the door is left");
}

#[test]
fn spiders_can_have_effects() {
    let mut site = night();
    site.client.command("difficulty hard");
    site.client.command("time add 64d");
    let mut kinds = BTreeSet::new();
    for _ in 0..200 {
        let at = site.beside(3, 0, 0);
        let spider = summon(&mut site, Species::Spider, at);
        let effects = spider.effects.0.iter().filter(|effect| effect.left > 0);
        kinds.extend(effects.map(|effect| effect.kind));
        kill(&mut site, &spider);
    }
    println!("{kinds:?}");
    let known = [
        effect::SPEED,
        effect::STRENGTH,
        effect::REGENERATION,
        effect::INVISIBILITY,
    ];
    assert!(kinds.len() >= 2 && kinds.iter().all(|kind| known.contains(kind)));

    site.client.command("difficulty normal");
    let at = site.beside(2, 0, 0);
    let spider = summon(&mut site, Species::Spider, at);
    let forever = Effect {
        kind: effect::STRENGTH,
        level: 1,
        left: u16::MAX,
    };
    for mob in site.game.borrow_mut().mobs.monsters_mut() {
        mob.effects.0[0] = forever;
    }
    let blows = wounds(&mut site, 200);
    assert!(
        !blows.is_empty() && blows.iter().all(|blow| blow.1 == 5.0),
        "{blows:?}"
    );
    assert_eq!(now(&site.game, &spider).unwrap().effects.0[0], forever);
}

#[test]
fn husks_are_more_dangerous_when_the_world_is_old() {
    // At first 0.75, 1.5 and 2.25, and after 64 days with a full moon 1.125, 2.5 and 3.75.
    for (difficulty, days, expected) in [
        ("easy", 0, None),
        ("easy", 64, Some(140)),
        ("normal", 0, Some(140)),
        ("normal", 64, Some(280)),
        ("hard", 0, Some(280)),
        ("hard", 64, Some(420)),
    ] {
        let mut site = night();
        site.client.command(&format!("time add {days}d"));
        site.client.command(&format!("difficulty {difficulty}"));
        let at = site.beside(2, 0, 0);
        summon(&mut site, Species::Husk, at);
        let is_hit = (0..60).any(|_| !wounds(&mut site, 1).is_empty());
        assert!(is_hit);
        let effect = with(&site, |p| p.effects.0[0]);
        let left = with(&site, |p| p.effects.has(effect::HUNGER)).then_some(effect.left);
        let near = |left: u32, all: u32| (all - 2..=all).contains(&left);
        let fits = match (left, expected) {
            (Some(left), Some(all)) => near(u32::from(left), all),
            (left, all) => left.is_none() && all.is_none(),
        };
        assert!(fits, "{difficulty}, {days} days: {left:?}");
    }
}

#[test]
fn skeletons_shoot_more_often_when_it_is_hard() {
    let mut shots = [0; 3];
    for (difficulty, count) in ["easy", "normal", "hard"].into_iter().zip(&mut shots) {
        let mut site = night();
        runway(&site, 12);
        site.client.command(&format!("difficulty {difficulty}"));
        let at = site.beside(9, 0, 0);
        summon(&mut site, Species::Skeleton, at);
        for _ in 0..600 {
            with(&site, |p| p.body.health = 20.0);
            let packets = site.client.wait(1);
            *count += usize::from(sounds(&packets).contains(&SOUND_SKELETON_SHOOT));
        }
    }
    // It draws the bow for 20 ticks, and waits for 40, or 20 on hard.
    let [easy, normal, hard] = shots;
    println!("{shots:?}");
    assert!(
        easy.abs_diff(normal) <= 1 && (8..=10).contains(&normal),
        "{shots:?}"
    );
    assert!((12..=15).contains(&hard), "{shots:?}");
}

#[test]
fn zombies_get_help_when_it_is_hard() {
    let calls = |difficulty: &str| {
        let mut site = night();
        for dx in -4..=42 {
            for dz in -24..=24 {
                put(&site.game, site.beside(dx, 0, dz), block::STONE);
            }
        }
        let mut help = 0;
        site.client.command(&format!("difficulty {difficulty}"));
        for _ in 0..4 {
            let at = site.beside(2, 0, 0);
            let zombie = summon(&mut site, Species::Zombie, at);
            let mut all = vec![zombie.id];
            for _ in 0..6 {
                with(&site, |p| p.body.health = 20.0);
                let Some(hurt) = now(&site.game, &zombie) else {
                    break;
                };
                for mob in site.game.borrow_mut().mobs.monsters_mut() {
                    mob.friends = 200;
                }
                // No others come by themselves in between.
                site.game.borrow_mut().mobs.monster_limit = MAX_MONSTERS;
                site.client
                    .write(serverbound::ATTACK, |p| p.varint(hurt.id.into()));
                site.client.write(serverbound::PUNCH, |_| {});
                site.client.read();
                site.game.borrow_mut().mobs.monster_limit = 0;
                let caller = now(&site.game, &zombie).unwrap();
                let came = monsters(&site.game).len() > all.len();
                assert_eq!(caller.friends, if came { 190 } else { 200 });
                for mob in monsters(&site.game) {
                    if !all.contains(&mob.id) {
                        all.push(mob.id);
                        help += 1;
                        assert_eq!(mob.species, Species::Zombie);
                        let far = away(&site, &mob);
                        assert!((7.0..57.0).contains(&far), "{far}");
                        assert!(!(10..100).contains(&mob.friends), "it gets less help");
                    }
                }
                site.client.wait(12);
            }
            kill(&mut site, &zombie);
        }
        help
    };
    assert_eq!(calls("normal"), 0);
    let help = calls("hard");
    println!("{help} came");
    assert!(help >= 4, "{help}");
}

#[test]
fn the_difficulty_is_remembered() {
    for difficulty in ["easy", "hard", "normal", "peaceful"] {
        let flash = Ram::new();
        let mut site = Site::on(&flash);
        site.client.command("gamerule keep_inventory true");
        site.client.command(&format!("difficulty {difficulty}"));
        drop(site);
        let mut site = Site::on(&flash);
        let clock = site.game.borrow().clock;
        assert_eq!(clock.difficulty.name(), difficulty);
        assert!(clock.keep_inventory && clock.locator_bar);
        site.client.read();
        site.client.command("difficulty");
        let told = site.client.read();
        let chat = find(&told, clientbound::SYSTEM_CHAT).unwrap().0;
        let text = String::from_utf8_lossy(chat);
        assert!(text.contains(difficulty), "{text}");
        assert!(find(&told, clientbound::CHANGE_DIFFICULTY).is_none());
        site.client.command("difficulty deadly");
        let told = site.client.read();
        assert_eq!(count(&told, clientbound::SYSTEM_CHAT), 1);
        assert_eq!(site.game.borrow().clock.difficulty.name(), difficulty);
    }
}

fn interact(client: &mut TestClient, mob: &Mob) {
    client.write(serverbound::INTERACT, |p| {
        p.varint(mob.id.into());
        p.varint(0); // main hand
        p.u8(0); // the middle
        p.bool(false);
    });
}

#[test]
fn a_lit_creeper_explodes_anyway() {
    for (lighter, is_worn) in [(FLINT_AND_STEEL, true), (FIRE_CHARGE, false)] {
        let mut site = night();
        runway(&site, 12);
        let at = site.beside(2, 0, 0);
        site.client.command("gamemode creative");
        let creeper = summon(&mut site, Species::Creeper, at);
        site.give(36, lighter, 1);
        interact(&mut site.client, &creeper);
        let packets = site.client.wait(2);
        assert!(sounds(&packets).contains(&SOUND_CREEPER_PRIMED));
        match is_worn {
            true => assert_eq!(site.slot(36).damage, 1),
            false => assert!(site.slot(36).is_empty()),
        }
        // Nobody is near any more, which calms down the others.
        site.client.stand(above(site.beside(11, 0, 4)), 0.0, 0.0);
        let packets = site.client.wait(26);
        assert!(now(&site.game, &creeper).is_some(), "it takes 1.5 seconds");
        assert!(find(&packets, clientbound::EXPLODE).is_none());
        let packets = site.client.wait(6);
        assert!(now(&site.game, &creeper).is_none());
        assert!(find(&packets, clientbound::EXPLODE).is_some());
    }
}

#[test]
fn strays_and_parched_drop_their_arrows() {
    let of = [
        (Species::Skeleton, None),
        (Species::Stray, Some(effect::SLOWNESS)),
        (Species::Parched, Some(effect::WEAKNESS)),
    ];
    for (species, expected) in of {
        let mut site = night();
        let mut found = 0;
        for _ in 0..30 {
            let at = site.beside(2, 0, 0);
            let mob = summon(&mut site, species, at);
            site.client.command("gamemode creative");
            site.give(36, NETHERITE_SWORD, 1);
            for _ in 0..8 {
                let id = mob.id.into();
                site.client.write(serverbound::ATTACK, |p| p.varint(id));
                site.client.write(serverbound::PUNCH, |_| {});
                site.client.wait(12);
            }
            site.client.wait(20);
            assert!(now(&site.game, &mob).is_none());
            let mut game = site.game.borrow_mut();
            let items: Vec<_> = game
                .pile
                .items()
                .iter()
                .flatten()
                .map(|i| i.stack)
                .collect();
            for stack in items.iter().filter(|stack| stack.item == TIPPED_ARROW) {
                let given = stack.potion().unwrap().effects;
                assert_eq!(given.len(), 1);
                assert_eq!((Some(given[0].kind), stack.count), (expected, 1));
                found += 1;
            }
            *game.pile = Pile::default();
        }
        match expected {
            None => assert_eq!(found, 0),
            Some(_) => assert!((8..=22).contains(&found), "about half: {found}"),
        }
    }
}

#[test]
fn monsters_hardly_notice_invisible_players() {
    const HELMET: usize = 5;
    const DISTANCE: i32 = 10;
    // Husks see as far as 35 blocks: 2.45 for someone invisible, and 6.1 for each piece of armour.
    let armour = [IRON_HELMET, IRON_CHESTPLATE, IRON_LEGGINGS, IRON_BOOTS];
    for (is_invisible, pieces, notices) in [
        (false, 0, true),
        (true, 0, false),
        (true, 1, false),
        (true, 2, true),
        (true, 4, true),
    ] {
        let mut site = Site::new();
        runway(&site, DISTANCE + 3);
        for (slot, item) in (HELMET..).zip(armour).take(pieces) {
            site.give(slot, item, 1);
        }
        if is_invisible {
            site.client.command("effect give @s invisibility 1000");
        }
        let at = site.beside(DISTANCE, 0, 0);
        let husk = summon(&mut site, Species::Husk, at);
        site.client.wait(15);
        let hunts = now(&site.game, &husk).unwrap().is_in(mood::ATTACKS);
        assert_eq!(hunts, notices, "{is_invisible} {pieces}");
    }
}

#[test]
fn heads_of_monsters_are_a_disguise() {
    const HELMET: usize = 5;
    // Skeletons see 16 blocks far, but only 8 if someone looks like one of them.
    for (head, notices) in [(0, true), (ZOMBIE_HEAD, true), (SKELETON_SKULL, false)] {
        let mut site = night();
        runway(&site, 14);
        if head != 0 {
            site.give(HELMET, head, 1);
        }
        let at = site.beside(11, 0, 0);
        let skeleton = summon(&mut site, Species::Skeleton, at);
        site.client.wait(15);
        let hunts = now(&site.game, &skeleton).unwrap().is_in(mood::ATTACKS);
        assert_eq!(hunts, notices, "{head}");
    }
}
