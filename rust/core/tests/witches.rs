//! Witches: what they throw, when they drink, and what they leave.

mod common;

use std::collections::BTreeMap;

use common::{
    client::{Packet, Ram},
    site::{Site, above, put},
};
use mc_core::{
    bytes::{Put, Reader},
    effects::Effects,
    generated::ids::{
        block, effect,
        item::*,
        packet::play::{clientbound, serverbound as sb},
    },
    mobs::Mob,
    monsters::MAX_MONSTERS,
    shots::{Kind, Shot},
    walking::{Motion, Spot},
};

const HEALTH: f32 = 26.0;
/// The numbers of the potions, plus one.
const SLOWNESS: u8 = 17;
const HEALING: u16 = 25;
const HARMING: u8 = 27;
const POISON: u8 = 29;
const WEAKNESS: u8 = 38;

struct Hut {
    site: Site,
    id: u16,
    away: i32,
}

impl Hut {
    /// A platform with a player in survival mode, and a witch in the south.
    fn new(away: i32) -> Self {
        let mut site = Site::on(&Ram::new());
        for dx in -4..=4 {
            for dz in -4..=20 {
                put(&site.game, site.beside(dx, 0, dz), block::STONE);
            }
        }
        site.client.command("time set midnight");
        site.game.borrow_mut().mobs.monster_limit = MAX_MONSTERS;
        site.client.command("gamemode creative");
        let at = site.beside(0, 0, away);
        site.client.stand(above((at.0, at.1, at.2 + 2)), 0.0, 0.0);
        site.client.hold(WITCH_SPAWN_EGG.into());
        site.client.click(at, 1, [0.5, 1.0, 0.5]);
        site.client.hold(0);
        let floor = site.floor;
        site.client.stand(above(floor), 0.0, 0.0);
        site.client.command("gamemode survival");
        site.game.borrow_mut().mobs.monster_limit = 0;
        let id = site.game.borrow().mobs.monsters().next().unwrap().id;
        Self { site, id, away }
    }

    fn mob(&self) -> Mob {
        *self.site.game.borrow().mobs.get(self.id).unwrap()
    }

    fn with<T>(&self, act: impl FnOnce(&mut Mob) -> T) -> T {
        let mut game = self.site.game.borrow_mut();
        act(game.mobs.all_mut().find(|mob| mob.id == self.id).unwrap())
    }

    /// Lets a tick pass, in which the witch stays where it is.
    fn wait(&mut self) -> Vec<Packet> {
        let at = self.site.beside(0, 0, self.away);
        self.with(|mob| mob.motion = Motion::new(Spot::new(above(at))));
        self.site.client.wait(1)
    }

    /// The numbers of the next potions that the witch throws, and the ticks in between.
    fn potions(&mut self, count: usize, mut each: impl FnMut(&mut Self)) -> Vec<(u8, u32)> {
        let (mut all, mut last, mut ticks) = (Vec::new(), 0, 0);
        while all.len() < count {
            self.wait();
            each(self);
            ticks += 1;
            assert!(ticks < 1_000);
            let game = self.site.game.borrow();
            for shot in game.shots.list().iter().flatten() {
                if let (Kind::Potion(number), true) = (shot.kind, shot.id != last) {
                    last = shot.id;
                    assert_eq!(shot.by, self.id);
                    all.push((number, ticks));
                    ticks = 0;
                }
            }
        }
        all
    }

    fn feels(&self, kind: u8) -> bool {
        let game = self.site.game.borrow();
        game.players[0].as_ref().unwrap().effects.has(kind)
    }

    /// Lets the player be as healthy as at first.
    fn heal(&self, health: f32) {
        let mut game = self.site.game.borrow_mut();
        let player = game.players[0].as_mut().unwrap();
        player.body.health = health;
        player.effects = Effects::default();
    }
}

#[test]
fn they_throw_what_hurts_most() {
    // From afar, the first one makes slow, so that nobody gets away.
    let mut hut = Hut::new(9);
    let first = hut.potions(1, |_| {})[0];
    assert_eq!(first.0, SLOWNESS);
    assert!((50..90).contains(&first.1), "{first:?}");
    let mut ticks = 0;
    while !hut.feels(effect::SLOWNESS) && ticks < 400 {
        hut.wait();
        ticks += 1;
    }
    assert!(ticks < 400);
    // Then, they poison, and if that works already, they hurt.
    let mut hut = Hut::new(6);
    let thrown = hut.potions(1, |_| {});
    assert_eq!(thrown[0].0, POISON);
    for _ in 0..40 {
        hut.wait();
    }
    assert!(hut.feels(effect::POISON));
    let healthy = |hut: &mut Hut| {
        let mut game = hut.site.game.borrow_mut();
        game.players[0].as_mut().unwrap().body.health = 20.0;
    };
    let thrown = hut.potions(3, healthy);
    assert!(
        thrown.iter().all(|thrown| thrown.0 == HARMING),
        "{thrown:?}"
    );
    // Nobody is poisoned who has little health left.
    let mut hut = Hut::new(6);
    let thrown = hut.potions(3, |hut| hut.heal(7.5));
    assert!(
        thrown.iter().all(|thrown| thrown.0 == HARMING),
        "{thrown:?}"
    );
    // From close by, they sometimes make weak instead.
    let mut hut = Hut::new(2);
    let thrown = hut.potions(40, |hut| hut.heal(7.5));
    let weak = thrown.iter().filter(|thrown| thrown.0 == WEAKNESS).count();
    assert!((4..18).contains(&weak), "{weak}");
    assert!(
        thrown
            .iter()
            .all(|thrown| thrown.0 == WEAKNESS || thrown.0 == HARMING)
    );
}

#[test]
fn everyone_reads_who_it_was() {
    let mut hut = Hut::new(4);
    hut.heal(1.0);
    let mut told = Vec::new();
    for _ in 0..400 {
        told.extend(hut.wait());
        if hut.site.health().0 <= 0.0 {
            break;
        }
    }
    told.extend(hut.wait());
    let story = told.iter().any(|(id, contents)| {
        let has = |text: &[u8]| contents.windows(text.len()).any(|part| part == text);
        *id == clientbound::SYSTEM_CHAT
            && has(b"death.attack.indirectMagic")
            && !has(b"indirectMagic.player")
            && has(b"entity.minecraft.witch")
    });
    assert!(story);
}

#[test]
fn they_drink_what_helps() {
    let mut hut = Hut::new(6);
    hut.site.client.command("gamemode creative");
    let id = hut.id;
    let hand = |packets: &[Packet]| {
        let mut own = packets.iter().filter_map(|(kind, contents)| {
            let mut p = Reader(contents);
            let is_own = *kind == clientbound::SET_EQUIPMENT && p.varint() == Some(id.into());
            is_own.then(|| {
                assert_eq!(p.u8(), Some(0)); // the hand
                let count = p.varint().unwrap();
                if count == 0 { 0 } else { p.varint().unwrap() }
            })
        });
        own.next()
    };
    hut.with(|mob| mob.health = 10.0);
    let mut waited = 0;
    while hut.mob().carries == 0 {
        assert_eq!(hand(&hut.wait()).is_some(), hut.mob().carries != 0);
        waited += 1;
        assert!(waited < 400);
    }
    assert_eq!(hut.mob().carries, HEALING);
    assert_eq!(hut.mob().health, 10.0);
    // It takes 1.6 seconds, in which it stands still.
    let before = hut.mob().motion.spot.exact();
    let mut told = Vec::new();
    for _ in 0..31 {
        told.extend(hut.site.client.wait(1));
    }
    assert_eq!((hut.mob().health, hand(&told)), (10.0, None));
    assert_eq!(hut.mob().motion.spot.exact(), before);
    assert_eq!(hand(&hut.wait()), Some(0));
    assert_eq!(hut.mob().health, 14.0);

    // Against fire, they know something too.
    let at = hut.site.beside(0, 1, 6);
    for _ in 0..200 {
        put(&hut.site.game, at, block::FIRE);
        // It only feels what is new around it when it moves.
        hut.with(|mob| (mob.health, mob.motion.speed[0]) = (HEALTH, 0.01));
        hut.site.client.wait(1);
    }
    assert!(hut.mob().effects.has(effect::FIRE_RESISTANCE));
}

#[test]
fn potions_hardly_hurt_them() {
    for by_itself in [false, true] {
        let mut hut = Hut::new(3);
        hut.site.client.command("gamemode creative");
        let player = hut.site.game.borrow().players[0].as_ref().unwrap().id as u16;
        let mut spot = hut.mob().motion.spot;
        spot.rise(2.5);
        let by = if by_itself { hut.id } else { player };
        let potion = Shot::new(Kind::Potion(HARMING), by, spot, [0.0, -0.5, 0.0]);
        hut.site.game.borrow_mut().shoot(potion);
        for _ in 0..4 {
            hut.wait();
        }
        // Others lose up to 6.
        let lost = HEALTH - hut.mob().health;
        assert_eq!(lost > 0.0, !by_itself);
        assert!(lost < 0.95, "{lost}");
    }
}

#[test]
fn they_leave_what_potions_are_made_of() {
    let mut left = BTreeMap::new();
    for i in 0..30 {
        let mut hut = Hut::new(2);
        // Each time, chance decides something else.
        hut.site.client.wait(i);
        hut.with(|mob| mob.health = 0.1);
        let id = hut.id;
        hut.wait();
        hut.site.client.write(sb::ATTACK, |p| p.varint(id.into()));
        hut.site.client.wait(1);
        assert!(hut.mob().dying > 0);
        let game = hut.site.game.borrow();
        for item in game.pile.items().iter().flatten() {
            *left.entry(item.stack.item).or_insert(0) += i32::from(item.stack.count);
        }
    }
    let redstone = left.remove(&REDSTONE).unwrap();
    assert!((30 * 5..30 * 7).contains(&redstone), "{redstone}");
    let usual = [
        GLOWSTONE_DUST,
        SUGAR,
        SPIDER_EYE,
        GLASS_BOTTLE,
        GUNPOWDER,
        STICK,
    ];
    assert!(left.keys().all(|item| usual.contains(item)));
    // Two rolls each on average, and one item each.
    assert!((35..85).contains(&left.values().sum::<i32>()), "{left:?}");
}
