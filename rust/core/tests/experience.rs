//! Experience: where it comes from, how orbs find players, and what is left after dying.

mod common;

use common::{
    client::{Packet, Ram, TestClient},
    site::{FINISH, Site, above, click, find, look, put},
};
use mc_core::{
    blocks::Direction,
    bytes::{Put, Reader},
    difficulty::Difficulty,
    experience::{Experience, MAX_ORBS, Orb},
    generated::ids::{
        block, item,
        packet::play::{clientbound, serverbound},
        registry::*,
    },
    herds::Species,
    inventory::Stack,
    loose::{Loose, Pile},
    mobs::Mob,
    walking::Spot,
};

const HAND: usize = 36;
const UP: i32 = Direction::Up as i32;

fn orbs(site: &Site) -> Vec<Orb> {
    let game = site.game.borrow();
    game.orbs.list().iter().flatten().copied().collect()
}

/// All the points that lie around.
fn lying(site: &Site) -> u32 {
    let points = |orb: &Orb| u32::from(orb.value) * u32::from(orb.count);
    orbs(site).iter().map(points).sum()
}

/// Lets a single orb pop out of something.
fn orb(site: &Site, at: [f64; 3], value: u16) {
    let mut game = site.game.borrow_mut();
    game.add_orb(Spot::new(at), [0.0; 3], value);
}

fn own(site: &Site) -> Experience {
    site.game.borrow().players[0].as_ref().unwrap().experience
}

/// The last thing that a client heard about its experience.
fn heard(packets: &[Packet]) -> Option<Experience> {
    let last = packets.iter().rfind(|p| p.0 == clientbound::SET_EXPERIENCE);
    last.map(|(_, contents)| {
        let mut p = Reader(contents);
        let heard = Experience {
            progress: p.f32().unwrap(),
            level: p.varint().unwrap() as u16,
            total: p.varint().unwrap() as u32,
        };
        assert!(p.0.is_empty());
        heard
    })
}

fn sounds(packets: &[Packet]) -> Vec<i32> {
    let sounds = packets.iter().filter(|p| p.0 == clientbound::SOUND);
    let number = |(_, contents): &Packet| Reader(contents).varint().unwrap() - 1;
    sounds.map(number).collect()
}

fn count(packets: &[Packet], id: i32) -> usize {
    packets.iter().filter(|packet| packet.0 == id).count()
}

/// Takes the player so far away that no orb follows, but not out of sight.
fn go_away(site: &mut Site) {
    let away = site.beside(0, 0, 20);
    put(&site.game, away, block::STONE);
    site.client.stand(above(away), 0.0, 0.0);
    site.client.read();
}

fn summon(site: &mut Site, species: Species) -> Mob {
    let limit = |site: &Site, limit| {
        let mobs = &mut site.game.borrow_mut().mobs;
        (mobs.limit, mobs.monster_limit) = (limit, limit);
    };
    limit(site, 8);
    site.give(HAND, species.egg(), 1);
    let at = site.beside(0, 0, 2);
    site.client.click(at, UP, [0.5, 1.0, 0.5]);
    limit(site, 0);
    let game = site.game.borrow();
    let mobs = game.mobs.list().iter().flatten();
    let mut new = mobs.filter(|mob| mob.motion.spot.cell.y > 150);
    *new.next().unwrap()
}

#[test]
fn ores_have_experience_for_the_right_tool() {
    let mut site = Site::new();
    let ore = site.beside(0, 1, 2);
    let mut dig = |tool: u16, state: u16| {
        go_away(&mut site);
        put(&site.game, ore, state);
        site.client.stand(above(site.beside(0, 0, 0)), 0.0, 0.0);
        site.give(HAND, tool, 1);
        site.client.wait(1);
        site.client.dig(ore);
        let mut packets = Vec::new();
        for _ in 0..200 {
            site.client.act(FINISH, ore);
            packets = site.client.wait(1);
            if look(&site.game, ore) == block::AIR {
                break;
            }
        }
        assert_eq!(look(&site.game, ore), block::AIR);
        let lying = lying(&site);
        packets.extend(site.client.wait(60));
        (lying, packets)
    };
    let mut before = 0;
    for _ in 0..10 {
        let (points, packets) = dig(item::NETHERITE_PICKAXE, block::DIAMOND_ORE);
        assert!((3..=7).contains(&points), "{points}");
        // The client knows the orb and its value, and that it is gone.
        let mut orb = packets.iter().filter_map(|(id, contents)| {
            let mut p = Reader(contents);
            let id = (*id == clientbound::ADD_ENTITY).then(|| p.varint().unwrap())?;
            p.uuid().unwrap();
            (p.varint() == Some(ENTITY_EXPERIENCE_ORB)).then_some(id)
        });
        let id = orb.next().unwrap();
        let data = packets.iter().find_map(|(kind, contents)| {
            let mut p = Reader(contents);
            let is_it = *kind == clientbound::SET_ENTITY_DATA && p.varint() == Some(id);
            is_it.then(|| p.0.to_vec())
        });
        let data = data.unwrap();
        assert_eq!(data[..2], [8, 1]);
        assert!(
            [1, 3, 7].contains(&data[2]) && data[3..] == [0xFF],
            "{data:?}"
        );
        let taken = heard(&packets).unwrap();
        assert_eq!(taken.total, before + points);
        before = taken.total;
        assert!(count(&packets, clientbound::REMOVE_ENTITIES) >= 1);
    }
    assert_eq!(dig(item::WOODEN_PICKAXE, block::DIAMOND_ORE).0, 0);
    assert_eq!(dig(item::NETHERITE_PICKAXE, block::STONE).0, 0);
    assert_eq!(dig(item::NETHERITE_PICKAXE, block::IRON_ORE).0, 0);
    let coal: Vec<_> = (0..20)
        .map(|_| dig(item::WOODEN_PICKAXE, block::COAL_ORE).0)
        .collect();
    assert!(coal.iter().all(|points| *points <= 2) && coal.contains(&0) && coal.contains(&2));
    site.client.command("gamemode creative");
    put(&site.game, ore, block::DIAMOND_ORE);
    site.client.dig(ore);
    assert_eq!((look(&site.game, ore), lying(&site)), (block::AIR, 0));
}

#[test]
fn orbs_follow_the_nearest_player() {
    let mut site = Site::new();
    let mut other = TestClient::enter(&site.game, "Tester_2");
    // Too far away for both.
    other.stand(above(site.beside(-20, 0, 0)), 0.0, 0.0);
    site.client.stand(above(site.beside(4, 0, 0)), 0.0, 0.0);
    let corner = above(site.beside(-4, 0, -2));
    orb(&site, corner, 7);
    site.client.wait(60);
    let start = orbs(&site)[0];
    assert!(
        (start.spot.exact()[1] - 201.0).abs() < 0.01,
        "on the ground"
    );
    assert!((start.spot.exact()[0] - corner[0]).abs() < 1.0);
    let packets = site.client.wait(100);
    assert_eq!(count(&packets, clientbound::ENTITY_POSITION_SYNC), 0);

    // It comes when someone is close enough, slowly at first.
    site.client.stand(above(site.beside(2, 0, 0)), 0.0, 0.0);
    site.client.wait(60);
    let moved = orbs(&site)[0].spot.exact()[0] - start.spot.exact()[0];
    assert!((0.1..2.0).contains(&moved), "{moved}");
    let mut packets = Vec::new();
    (0..300).for_each(|_| packets.extend(site.client.wait(1)));
    assert!(orbs(&site).is_empty());
    assert_eq!(count(&packets, clientbound::TAKE_ITEM_ENTITY), 1);
    let known = heard(&packets).unwrap();
    assert_eq!((known.level, known.progress, known.total), (1, 0.0, 7));
    assert_eq!(known, own(&site));

    // The dead don't attract anything.
    site.client.command("kill");
    site.client.wait(2);
    let before = lying(&site);
    site.client.wait(100);
    assert_eq!(lying(&site), before);
    assert_eq!(before, 7);
}

#[test]
fn everyone_gets_one_orb_at_a_time() {
    let mut site = Site::new();
    let near = above(site.beside(0, 0, 1));
    for _ in 0..12 {
        orb(&site, near, 3);
    }
    let mut before = own(&site).total;
    let mut ticks = 0;
    while !orbs(&site).is_empty() {
        site.client.wait(1);
        let now = own(&site).total;
        assert!(now - before <= 3);
        before = now;
        ticks += 1;
    }
    assert!((22..40).contains(&ticks), "{ticks}");
    assert_eq!(before, 36);
}

#[test]
fn nothing_gets_lost_when_there_are_many_orbs() {
    let mut site = Site::new();
    go_away(&mut site);
    let floor = above(site.beside(0, 0, 0));
    let mut all = 0;
    for i in 0..300u32 {
        if i % 2 == 0 {
            let value = [1, 3, 7, 17, 37][i as usize % 5];
            orb(&site, floor, value);
            all += u32::from(value);
        } else {
            site.game.borrow_mut().award(floor, i);
            all += i;
        }
        if i.is_multiple_of(7) {
            site.client.wait(1);
        }
        assert_eq!(lying(&site), all);
    }
    assert_eq!(orbs(&site).len(), MAX_ORBS);
    site.client.wait(100);
    assert_eq!(lying(&site), all, "after joining");
    let before = own(&site).total;
    site.client.stand(floor, 0.0, 0.0);
    let packets = site.client.wait(400);
    assert!(orbs(&site).is_empty(), "{:?}", orbs(&site));
    assert_eq!(own(&site).total - before, all);
    assert_eq!(heard(&packets), Some(own(&site)));
}

#[test]
fn levels_are_kept_and_celebrated() {
    let flash = Ram::new();
    let mut site = Site::on(&flash);
    site.client.wait(101);
    let teach = |site: &Site, points| site.game.borrow_mut().teach(0, points);
    teach(&site, 54);
    let packets = site.client.wait(1);
    assert!(!sounds(&packets).contains(&SOUND_PLAYER_LEVELUP));
    assert_eq!(heard(&packets).unwrap().level, 4);
    teach(&site, 1);
    let packets = site.client.wait(1);
    assert!(sounds(&packets).contains(&SOUND_PLAYER_LEVELUP));
    assert_eq!(heard(&packets).unwrap().level, 5);
    // Not twice in five seconds.
    teach(&site, 200);
    let packets = site.client.wait(1);
    assert!(own(&site).level > 10 && !sounds(&packets).contains(&SOUND_PLAYER_LEVELUP));

    teach(&site, 100_000);
    let before = own(&site);
    site.game.borrow_mut().leave(0);
    drop(site);
    let site = Site::on(&flash);
    let now = own(&site);
    assert_eq!((now.level, now.total), (before.level, before.total));
    assert!((now.progress - before.progress).abs() < 0.0001);
}

#[test]
fn the_dead_leave_some_experience_behind() {
    let mut site = Site::new();
    site.game.borrow_mut().teach(0, 200);
    let level = own(&site).level;
    assert_eq!(level, 11);
    site.client.read();
    site.client.command("kill");
    let packets = site.client.wait(1);
    // The score comes before the screen that shows it.
    let score = packets.iter().position(|(id, contents)| {
        *id == clientbound::SET_ENTITY_DATA && contents[1..] == [18, 1, 0xC8, 1, 0xFF]
    });
    let killed = packets
        .iter()
        .position(|p| p.0 == clientbound::PLAYER_COMBAT_KILL);
    assert!(score.unwrap() < killed.unwrap());
    assert_eq!(own(&site), Experience::default());
    assert_eq!(lying(&site), 77);
    assert_eq!(heard(&packets), Some(Experience::default()));
    site.client
        .write(serverbound::CLIENT_COMMAND, |p| p.varint(0));
    site.client.wait(2);
    site.client
        .write(serverbound::ACCEPT_TELEPORTATION, |p| p.varint(2));
    let place = orbs(&site)[0].spot.exact();
    site.client.stand(place, 0.0, 0.0);
    site.client.wait(100);
    assert_eq!(own(&site).total, 77);
}

#[test]
fn the_dead_keep_everything_if_the_world_says_so() {
    let flash = Ram::new();
    let mut site = Site::on(&flash);
    site.client.command("gamerule keep_inventory true");
    site.game.borrow_mut().teach(0, 200);
    let learned = own(&site);
    let things = [
        (5, item::IRON_HELMET, 1),
        (36, item::DIRT, 64),
        (45, item::SHIELD, 1),
    ];
    for (slot, item, count) in things {
        site.give(slot, item, count);
    }
    site.give(46, item::STICK, 3); // in the crafting grid
    let has_all = |site: &Site| {
        let is_there = |&(slot, item, count): &(usize, u16, i32)| {
            site.slot(slot) == Stack::new(item.into(), count)
        };
        things.iter().all(is_there) && site.count(item::STICK) == 3
    };
    let on_the_ground = |site: &Site| site.game.borrow().pile.items().iter().flatten().count();
    site.client.command("kill");
    site.client.wait(1);
    assert!(has_all(&site) && own(&site) == learned);
    assert_eq!((on_the_ground(&site), lying(&site)), (0, 0));

    // The client forgets everything when it comes back, so it has to hear it again.
    site.client
        .write(serverbound::CLIENT_COMMAND, |p| p.varint(0));
    let packets = site.client.wait(2);
    assert_eq!(heard(&packets), Some(learned));
    let told = packets.iter().filter_map(|(id, contents)| {
        let mut p = Reader(contents);
        (*id == clientbound::CONTAINER_SET_SLOT).then(|| (p.varint(), p.varint(), p.i16()).2)
    });
    let told: Vec<i16> = told.flatten().collect();
    assert!(things.iter().all(|thing| told.contains(&(thing.0 as i16))));
    assert_eq!(told.len(), things.len() + 1);
    assert!(has_all(&site));

    // The rule outlasts a restart, and the time and difficulty stay what they were.
    let before = site.game.borrow().clock;
    site.game.borrow_mut().leave(0);
    drop(site);
    let mut site = Site::on(&flash);
    let clock = site.game.borrow().clock;
    assert!(clock.keep_inventory && clock.difficulty == Difficulty::Normal);
    assert!(clock.of_day().abs_diff(before.of_day()) < 200);
    assert!(has_all(&site));

    // Its old name works as well.
    site.client.command("gamerule keepInventory false");
    site.client.command("kill");
    site.client.wait(1);
    assert_eq!(own(&site), Experience::default());
    assert_eq!((on_the_ground(&site), lying(&site)), (4, 77));
}

#[test]
fn smelting_is_worth_something() {
    let mut site = Site::new();
    let furnace = site.beside(1, 1, 0);
    let smelt = |site: &mut Site| {
        put(&site.game, furnace, block::AIR);
        put(&site.game, furnace, block::BLAST_FURNACE);
        site.client.click(furnace, UP, [0.5, 1.0, 0.5]);
        let packets = site.client.read();
        let mut screen = find(&packets, clientbound::OPEN_SCREEN).unwrap();
        let number = screen.varint().unwrap();
        for (slot, item, count) in [(0, item::RAW_GOLD, 7), (1, item::COAL, 1)] {
            site.give(HAND, item, count);
            click(&mut site.client, [number, 0], (30, 0, 0), &[], (0, 0));
            click(&mut site.client, [number, 0], (slot, 0, 0), &[], (0, 0));
        }
        site.client.wait(720);
        assert_eq!(lying(site), 0);
        number
    };
    // 1 point for each piece of gold, for whoever takes the first of them.
    let number = smelt(&mut site);
    let before = own(&site).total;
    click(&mut site.client, [number, 0], (2, 1, 0), &[], (0, 0));
    assert_eq!(lying(&site), 7);
    click(&mut site.client, [number, 0], (2, 1, 0), &[], (0, 0));
    assert_eq!(lying(&site), 7);
    site.client.wait(60);
    assert_eq!(own(&site).total, before + 7);
    site.client
        .write(serverbound::CONTAINER_CLOSE, |p| p.varint(number));
    site.client.wait(2);
    site.client.command("gamemode creative");
    site.client.dig(furnace);
    assert_eq!(lying(&site), 0, "nothing is left in it");

    site.client.command("gamemode survival");
    let number = smelt(&mut site);
    site.client
        .write(serverbound::CONTAINER_CLOSE, |p| p.varint(number));
    site.client.wait(2);
    site.client.command("gamemode creative");
    site.client.dig(furnace);
    assert_eq!(lying(&site), 7);
}

#[test]
fn bottles_are_full_of_experience() {
    let mut site = Site::new();
    for dx in -4..=4 {
        for dy in 1..=4 {
            put(&site.game, site.beside(dx, dy, 4), block::STONE);
        }
    }
    let mut seen = Vec::new();
    for round in 0..20 {
        site.give(HAND, item::EXPERIENCE_BOTTLE, 2);
        site.client.read();
        let before = own(&site).total + lying(&site);
        // At the ground, and at the wall.
        site.client
            .use_item(0.0, if round % 2 == 0 { 60.0 } else { 10.0 });
        let packets = site.client.wait(1);
        assert_eq!(site.count(item::EXPERIENCE_BOTTLE), 1);
        assert!(sounds(&packets).contains(&SOUND_EXPERIENCE_BOTTLE_THROW));
        let mut packets = Vec::new();
        for _ in 0..40 {
            packets.extend(site.client.wait(1));
        }
        assert_eq!(count(&packets, clientbound::LEVEL_EVENT), 2);
        seen.push(own(&site).total + lying(&site) - before);
        site.client.wait(40);
    }
    assert!(
        seen.iter().all(|points| (3..=11).contains(points)),
        "{seen:?}"
    );
    assert!(seen.iter().max() > seen.iter().min());
}

#[test]
fn only_players_get_something_for_the_dead() {
    let mut site = Site::new();
    site.client.command("time set midnight");
    // Then the monsters don't fight back.
    site.client.command("gamemode creative");
    let mut kill = |species, by_hand: bool| {
        let before = own(&site).total;
        let mob = summon(&mut site, species);
        site.client.wait(1);
        site.give(HAND, item::NETHERITE_SWORD, 1);
        site.client.wait(20);
        let dead = |site: &Site| {
            let game = site.game.borrow();
            let mut mobs = game.mobs.list().iter().flatten();
            mobs.find(|other| other.id == mob.id)
                .is_none_or(|mob| mob.dying > 0)
        };
        if by_hand {
            for _ in 0..12 {
                let body = |site: &Site| {
                    let game = &mut site.game.borrow_mut();
                    let place = game.mobs.list().iter().flatten();
                    let place = place.filter(|other| other.id == mob.id);
                    let at = place.map(|mob| mob.motion.spot.exact()).next();
                    game.players[0].as_mut().unwrap().body.health = 20.0;
                    at
                };
                let Some(at) = body(&site) else { break };
                site.client.stand([at[0], at[1], at[2] - 1.5], 0.0, 0.0);
                site.client
                    .write(serverbound::ATTACK, |p| p.varint(mob.id.into()));
                site.client.write(serverbound::PUNCH, |_| {});
                if dead(&site) {
                    break;
                }
                site.client.wait(13);
            }
            assert!(dead(&site));
        } else {
            let (x, y, z) = site.beside(0, 2, 2);
            for dy in 0..8 {
                put(&site.game, (x, y + dy, z), block::AIR);
            }
            for _ in 0..40 {
                if dead(&site) {
                    break;
                }
                let game = site.game.borrow();
                let now = game.mobs.list().iter().flatten();
                let mut now = now.filter(|m| m.id == mob.id).map(|m| m.motion.spot.cell);
                let Some(now) = now.next() else { break };
                drop(game);
                put(&site.game, (now.x, now.y, now.z), block::LAVA);
                site.game.borrow_mut().mobs.wake(now);
                site.client.wait(10);
                put(&site.game, (now.x, now.y, now.z), block::AIR);
            }
            assert!(dead(&site));
        }
        let at = orbs(&site).first().map(|orb| orb.spot.exact());
        site.client
            .stand(at.unwrap_or(above(site.beside(0, 0, 0))), 0.0, 0.0);
        site.client.wait(60);
        let points = own(&site).total - before;
        site.client.stand(above(site.beside(0, 0, 0)), 0.0, 0.0);
        site.client.wait(40);
        points
    };
    assert_eq!(kill(Species::Spider, true), 5);
    assert_eq!(kill(Species::Creeper, true), 5);
    let zombie = kill(Species::Zombie, true);
    assert!([5, 12].contains(&zombie), "{zombie}");
    assert!((6..=8).contains(&kill(Species::Skeleton, true)));
    assert!((1..=3).contains(&kill(Species::Pig, true)));
    assert_eq!(kill(Species::Pig, false), 0);
}

#[test]
fn lava_fire_and_cactuses_destroy_things() {
    let mut site = Site::new();
    go_away(&mut site);
    let at = site.beside(0, 1, 0);
    for dy in 1..5 {
        for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            let wall = if dy == 1 { block::AIR } else { block::GLASS };
            put(&site.game, site.beside(dx, dy, dz), wall);
        }
    }
    let above_it = above(site.beside(0, 1, 0));
    for (state, burns) in [
        (block::LAVA, true),
        (block::FIRE, true),
        (block::CACTUS, false),
    ] {
        put(&site.game, at, state);
        if state == block::CACTUS {
            put(&site.game, site.beside(0, 0, 0), block::SAND);
        }
        orb(&site, above_it, 3);
        for item in [item::DIAMOND, item::NETHERITE_INGOT] {
            let mut game = site.game.borrow_mut();
            let stack = Stack::new(item.into(), 1);
            let id = 9000 + i32::from(item);
            game.pile.add(Loose::new(id, stack, above_it, [0.0; 3], 0));
        }
        let packets = site.client.wait(60);
        assert!(orbs(&site).is_empty(), "{state}");
        let left: Vec<u16> = {
            let mut game = site.game.borrow_mut();
            let left = game.pile.items().iter().flatten().map(|i| i.stack.item);
            let left = left.collect();
            *game.pile = Pile::new();
            left
        };
        let fireproof = [item::NETHERITE_INGOT];
        assert_eq!(left, if burns { &fireproof[..] } else { &[] }, "{state}");
        let is_heard = sounds(&packets).contains(&SOUND_GENERIC_BURN);
        assert_eq!(is_heard, state == block::LAVA);
        put(&site.game, at, block::AIR);
    }
}

#[test]
fn tnt_gets_experience_out_of_ores_for_whoever_lit_it() {
    for by_player in [true, false] {
        let mut site = Site::new();
        let tnt = site.beside(3, 1, 3);
        for (dx, dz) in [(2, 3), (4, 3), (3, 4)] {
            put(&site.game, site.beside(dx, 1, dz), block::DIAMOND_ORE);
        }
        put(&site.game, tnt, block::TNT);
        if by_player {
            site.give(HAND, item::FLINT_AND_STEEL, 1);
            site.client.click(tnt, UP, [0.5, 1.0, 0.5]);
        } else {
            // A signal lights it as well.
            site.give(HAND, item::REDSTONE_BLOCK, 1);
            site.client.click(site.beside(3, 0, 2), UP, [0.5, 1.0, 0.5]);
        }
        site.client.wait(2);
        assert_eq!(look(&site.game, tnt), block::AIR, "{by_player}");
        site.client.stand(above(site.beside(-20, 0, 0)), 0.0, 0.0);
        let mut most = 0;
        for _ in 0..120 {
            site.client.wait(1);
            most = most.max(lying(&site));
        }
        assert_eq!(look(&site.game, site.beside(3, 1, 4)), block::AIR);
        let expected = if by_player { 9..=21 } else { 0..=0 };
        assert!(expected.contains(&most), "{by_player}: {most}");
    }
}
