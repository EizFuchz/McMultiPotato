//! Endermen: when they get angry, how they get around, and what they do with blocks.

mod common;

use common::{
    client::{Packet, Ram, TestClient},
    site::{At, Site, above, find, look, put},
};
use mc_core::{
    bytes::{Put, Reader},
    game::Player,
    generated::ids::{
        block,
        item::*,
        packet::play::{clientbound, serverbound as sb},
        registry::*,
    },
    inventory::HELMET,
    mobs::Mob,
    monsters::{MAX_MONSTERS, mood},
    shots::{Kind, Shot},
    walking::{Motion, Spot},
};

const SOUTH: f32 = 0.0;

struct Night {
    site: Site,
    id: u16,
}

impl Night {
    /// A large platform at night with an enderman in the south, which a player doesn't look at.
    fn new(away: i32) -> Self {
        let mut site = Site::on(&Ram::new());
        for dx in -24..=24 {
            for dz in -24..=24 {
                put(&site.game, site.beside(dx, 0, dz), block::STONE);
            }
        }
        site.client.command("time set midnight");
        // Otherwise, it carries the platform away.
        site.client.command("gamerule mob_griefing false");
        site.game.borrow_mut().mobs.monster_limit = MAX_MONSTERS;
        site.client.command("gamemode creative");
        let at = site.beside(0, 0, away);
        site.client.stand(above((at.0, at.1, at.2 + 2)), SOUTH, 0.0);
        site.client.hold(ENDERMAN_SPAWN_EGG.into());
        site.client.click(at, 1, [0.5, 1.0, 0.5]);
        site.client.hold(0);
        let floor = site.floor;
        site.client.stand(above(floor), SOUTH, 90.0);
        site.client.command("gamemode survival");
        site.game.borrow_mut().mobs.monster_limit = 0;
        let id = {
            let game = site.game.borrow();
            game.mobs.monsters().next().unwrap().id
        };
        Self { site, id }
    }

    fn mob(&self) -> Option<Mob> {
        self.site.game.borrow().mobs.get(self.id).copied()
    }

    fn with<T>(&self, act: impl FnOnce(&mut Mob) -> T) -> T {
        let mut game = self.site.game.borrow_mut();
        act(game.mobs.all_mut().find(|mob| mob.id == self.id).unwrap())
    }

    /// Puts it back to where it was.
    fn place(&self, at: At) {
        self.with(|mob| {
            mob.motion = Motion::new(Spot::new(above(at)));
            mob.health = 40.0;
        });
    }

    fn player<T>(&self, act: impl FnOnce(&mut Player) -> T) -> T {
        act(self.site.game.borrow_mut().players[0].as_mut().unwrap())
    }

    /// Looks into its eyes for a tick.
    fn stare(&mut self) -> Vec<Packet> {
        let Some(mob) = self.mob() else {
            return Vec::new();
        };
        let own = self.player(|player| player.eyes());
        let [x, y, z] = mob.motion.spot.exact();
        let (x, y, z) = (x - own[0], y + 2.55 - own[1], z - own[2]);
        let yaw = (-x).atan2(z).to_degrees() as f32;
        let pitch = -y.atan2(x.hypot(z)).to_degrees() as f32;
        self.turn(yaw, pitch);
        self.site.client.wait(1)
    }

    fn turn(&mut self, yaw: f32, pitch: f32) {
        self.site.client.write(sb::MOVE_PLAYER_ROT, |p| {
            p.f32(yaw);
            p.f32(pitch);
            p.u8(1);
        });
    }

    fn away(&self) -> f64 {
        let at = self.player(|player| player.at);
        let mob = self.mob().unwrap().motion.spot.exact();
        (0..3).map(|i| (mob[i] - at[i]).powi(2)).sum::<f64>().sqrt()
    }
}

/// Sounds of a kind.
fn count(packets: &[Packet], sound: i32) -> usize {
    let sounds = packets.iter().filter(|p| p.0 == clientbound::SOUND);
    sounds
        .filter(|(_, contents)| Reader(contents).varint() == Some(sound + 1))
        .count()
}

#[test]
fn nobody_should_look_into_their_eyes() {
    let mut night = Night::new(10);
    assert_eq!(night.mob().unwrap().health, 40.0);
    night.site.client.wait(200);
    assert_eq!(night.site.health().0, 20.0);
    assert!(!night.mob().unwrap().is_in(mood::ATTACKS | mood::STARED));

    night.place(night.site.beside(0, 0, 10));
    for tick in 1..=4 {
        night.stare();
        let mob = night.mob().unwrap();
        assert!(
            mob.is_in(mood::STARED) && !mob.is_in(mood::ATTACKS),
            "{tick}"
        );
    }
    // Looking away in time helps.
    night.turn(180.0, 0.0);
    night.site.client.wait(2);
    assert!(!night.mob().unwrap().is_in(mood::STARED));
    (0..7).for_each(|_| _ = night.stare());
    assert!(night.mob().unwrap().is_in(mood::ATTACKS));

    // It stands still for as long as someone looks at it, ...
    let before = night.away();
    (0..60).for_each(|_| _ = night.stare());
    assert!((night.away() - before).abs() < 1.0, "{}", night.away());
    assert_eq!(night.site.health().0, 20.0);
    // ... and comes as soon as they don't.
    night.turn(180.0, 0.0);
    let mut ticks = 0;
    while night.site.health().0 == 20.0 && ticks < 200 {
        night.site.client.wait(1);
        ticks += 1;
    }
    assert!((20..120).contains(&ticks), "{ticks}");
    assert_eq!(night.site.health().0, 13.0);
}

#[test]
fn a_pumpkin_helps() {
    let mut night = Night::new(10);
    night.site.give(HELMET, CARVED_PUMPKIN, 1);
    (0..20).for_each(|_| _ = night.stare());
    assert!(!night.mob().unwrap().is_in(mood::STARED));
    night.site.give(HELMET, LEATHER_HELMET, 1);
    (0..20).for_each(|_| _ = night.stare());
    assert!(night.mob().unwrap().is_in(mood::ATTACKS));
}

#[test]
fn walls_are_in_the_way() {
    let mut night = Night::new(6);
    for (dx, up) in (-3..=3).flat_map(|dx| (1..=5).map(move |up| (dx, up))) {
        put(&night.site.game, night.site.beside(dx, up, 3), block::STONE);
    }
    night.place(night.site.beside(0, 0, 6));
    (0..20).for_each(|_| _ = night.stare());
    assert!(!night.mob().unwrap().is_in(mood::STARED));
}

#[test]
fn nothing_hits_them_from_afar() {
    let mut night = Night::new(8);
    let mut packets = Vec::new();
    for _ in 0..10 {
        let at = night.site.beside(0, 0, 8);
        night.place(at);
        let [x, y, z] = above(at);
        let spot = Spot::new([x, y + 1.5, z - 1.0]);
        let own = night.player(|player| player.id as u16);
        let arrow = Shot::new(Kind::Arrow, own, spot, [0.0, 0.0, 2.0]);
        night.site.game.borrow_mut().shoot(arrow);
        packets.extend(night.site.client.wait(2));
        let mob = night.mob().unwrap();
        assert_eq!(mob.health, 40.0);
        assert!(!mob.is_in(mood::ATTACKS));
        let now = mob.motion.spot.exact();
        assert!((now[0] - x).abs() + (now[2] - z).abs() > 0.5, "{now:?}");
    }
    // Everyone hears that, here and there, and sees in which direction it went.
    assert_eq!(count(&packets, SOUND_ENDERMAN_TELEPORT), 20);
    const EFFECT: i32 = 2018;
    let mut p = find(&packets, clientbound::LEVEL_EVENT).unwrap();
    assert_eq!(p.i32(), Some(EFFECT));
    p.i64().unwrap();
    let way = p.i32().unwrap();
    let part = |shift: u32| (way >> shift & 0xFF) - 127;
    assert!(part(16).abs() <= 32 && part(8) == 0 && part(0).abs() <= 32);
}

#[test]
fn water_hurts_them() {
    let mut night = Night::new(8);
    let mut left = 0;
    for _ in 0..10 {
        let at = night.site.beside(0, 1, 8);
        put(&night.site.game, at, block::WATER);
        night.place((at.0, at.1 - 1, at.2));
        // Only a third of the places that it picks are on the platform.
        night.site.client.wait(9);
        let mob = night.mob().unwrap();
        assert_eq!(mob.health, 39.0);
        left += i32::from(mob.motion.depth == 0.0);
        put(&night.site.game, at, block::AIR);
        night.site.client.wait(20);
    }
    assert!(left >= 8, "{left}");

    // So does rain.
    night.site.client.command("weather rain");
    night.site.client.wait(100);
    let mut packets = Vec::new();
    for _ in 0..10 {
        night.place(night.site.beside(0, 0, 8));
        packets.extend(night.site.client.wait(11));
    }
    assert!(count(&packets, SOUND_ENDERMAN_TELEPORT) > 10);
    assert!(night.mob().unwrap().health < 40.0);
}

#[test]
fn they_carry_blocks_around() {
    let mut night = Night::new(8);
    let at = night.site.beside(0, 0, 8);
    // A wall of sand, and some stone that they don't take.
    let sand = |site: &Site| -> usize {
        let sides = (-3..=3).flat_map(|dx| (1..=3).map(move |up| (dx, up)));
        let places = sides.map(|(dx, up)| site.beside(dx, up, 9));
        places
            .filter(|&at| look(&site.game, at) == block::SAND)
            .count()
    };
    for dx in -3..=3 {
        for up in 1..=3 {
            put(&night.site.game, night.site.beside(dx, up, 9), block::SAND);
        }
    }
    assert_eq!(sand(&night.site), 21);
    for _ in 0..200 {
        night.place(at);
        night.site.client.wait(1);
    }
    assert_eq!((sand(&night.site), night.mob().unwrap().carries), (21, 0));
    night.site.client.command("gamerule mob_griefing true");
    let mut told = Vec::new();
    for _ in 0..200 {
        night.place(at);
        told.extend(night.site.client.wait(1));
    }
    assert_eq!(night.mob().unwrap().carries, block::SAND);
    // Everyone sees what it holds.
    const CARRIES: [u8; 2] = [16, 15];
    let sees = told.iter().any(|(id, contents)| {
        let holds = contents
            .windows(3)
            .any(|w| w == [CARRIES[0], CARRIES[1], block::SAND as u8]);
        *id == clientbound::SET_ENTITY_DATA && holds
    });
    assert!(sees);

    // It puts it down after a while, on average after 100 seconds.
    let mut ticks = 0;
    while night.mob().unwrap().carries != 0 && ticks < 20_000 {
        night.site.client.skip(20);
        ticks += 20;
    }
    assert!((20..20_000).contains(&ticks), "{ticks}");

    // Whoever kills it gets the block.
    night.site.client.command("gamerule mob_griefing false");
    night.with(|mob| (mob.carries, mob.health) = (block::MELON, 1.0));
    let own = above((at.0, at.1, at.2 - 2));
    night.place(at);
    night.with(|mob| mob.health = 1.0);
    night.site.client.stand(own, 180.0, 0.0);
    let id = night.id;
    night.site.client.write(sb::ATTACK, |p| p.varint(id.into()));
    night.site.client.wait(1);
    let game = night.site.game.borrow();
    assert!(game.mobs.get(id).is_some_and(|mob| mob.dying > 0));
    let items = game
        .pile
        .items()
        .iter()
        .flatten()
        .map(|item| item.stack.item);
    assert_eq!(items.filter(|&item| item == MELON).count(), 1);
}

#[test]
fn they_calm_down_by_day() {
    let mut night = Night::new(10);
    (0..7).for_each(|_| _ = night.stare());
    assert!(night.mob().unwrap().is_in(mood::ATTACKS));
    night.site.client.command("time set day");
    // The player is out of reach, and nobody forgets so fast.
    let mut ticks = 0;
    while night.mob().is_some_and(|mob| mob.is_in(mood::ATTACKS)) && ticks < 2_000 {
        night
            .site
            .client
            .command("effect give @s instant_health 1 5");
        night.turn(180.0, 0.0);
        night.site.client.wait(10);
        ticks += 10;
    }
    assert!((600..1_000).contains(&ticks), "{ticks}");
}

#[test]
fn they_come_closer_in_an_instant() {
    let mut night = Night::new(20);
    (0..7).for_each(|_| _ = night.stare());
    night.turn(180.0, 0.0);
    let mut packets = Vec::new();
    for _ in 0..40 {
        night.place(night.site.beside(0, 0, 20));
        packets.extend(night.site.client.wait(1));
        if night.away() < 15.0 {
            break;
        }
    }
    assert!(night.away() < 15.0, "{}", night.away());
    assert!(count(&packets, SOUND_ENDERMAN_TELEPORT) >= 2);
}

#[test]
fn they_need_space() {
    // Nobody appears in a room that is two blocks high.
    let mut night = Night::new(3);
    let _: &mut TestClient = &mut night.site.client;
    for dx in -24..=24 {
        for dz in -24..=24 {
            if (dx, dz) != (0, 3) {
                put(&night.site.game, night.site.beside(dx, 3, dz), block::STONE);
            }
        }
    }
    for _ in 0..20 {
        night.place(night.site.beside(0, 0, 3));
        let mob = night.mob().unwrap();
        let [x, y, z] = mob.motion.spot.exact();
        let own = night.player(|player| player.id as u16);
        let arrow = Shot::new(
            Kind::Arrow,
            own,
            Spot::new([x, y + 1.5, z - 1.0]),
            [0.0, 0.0, 2.0],
        );
        night.site.game.borrow_mut().shoot(arrow);
        night.site.client.wait(2);
        let [_, now, _] = night.mob().unwrap().motion.spot.exact();
        assert!(
            now > y + 2.0 || night.mob().unwrap().motion.spot.cell == Spot::new([x, y, z]).cell,
            "{now}"
        );
        assert_eq!(night.mob().unwrap().health, 40.0);
    }
}
