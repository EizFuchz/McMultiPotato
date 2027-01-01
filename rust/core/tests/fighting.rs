//! Blows between players, armour, and shields.

mod common;

use common::{
    client::{Packet, TestClient},
    site::{At, Site, above, find, put},
};
use mc_core::{
    bytes::{Put, Reader},
    game::Player,
    generated::feats::ADVENTURE_ROOT,
    generated::ids::{
        block,
        item::*,
        packet::play::{clientbound, serverbound},
        registry::*,
    },
    inventory::{OTHER_HAND, Stack},
    items::Item,
    spears::Spear,
};

/// The first player looks to the south, at the other one.
const SOUTH: f32 = 0.0;
const NORTH: f32 = 180.0;
const HAND: usize = 36;

/// Two players in survival mode, who stand two blocks apart.
struct Duel {
    site: Site,
    other: TestClient,
}

impl Duel {
    fn new() -> Self {
        let mut site = Site::new();
        let mut other = TestClient::enter(&site.game, "Tester_2");
        other.command("gamemode survival");
        other.stand(above(site.beside(0, 0, 2)), NORTH, 0.0);
        site.client.stand(above(site.floor), SOUTH, 0.0);
        let mut duel = Self { site, other };
        duel.wait(20);
        duel
    }

    /// Lets time pass, and returns what both clients were told.
    fn wait(&mut self, ticks: u32) -> [Vec<Packet>; 2] {
        let own = self.site.client.wait(ticks);
        self.other.now = self.site.client.now;
        let other = self.other.read();
        let alive = |p: &mut mc_core::bytes::Writer| p.i64(0);
        self.other.write(serverbound::KEEP_ALIVE, alive);
        [own, other]
    }

    fn give(&mut self, player: usize, slot: usize, item: u16) {
        let count = i32::from(item != 0);
        self.with(player, |p| {
            p.inventory.put(slot, Stack::new(item.into(), count));
        });
    }

    fn with<T>(&self, player: usize, act: impl FnOnce(&mut Player) -> T) -> T {
        act(self.site.game.borrow_mut().players[player]
            .as_mut()
            .unwrap())
    }

    /// The first player hits the other one.
    fn hit(&mut self) {
        let id = self.with(1, |other| other.id);
        self.site
            .client
            .write(serverbound::ATTACK, |p| p.varint(id));
        self.site.client.write(serverbound::PUNCH, |_| {});
    }

    /// Hits at full strength, and returns how much that hurts and what the clients were told.
    fn strong_hit(&mut self) -> (f32, [Vec<Packet>; 2]) {
        self.with(1, |other| {
            (other.body.health, other.body.food) = (20.0, 17);
        });
        self.wait(40);
        self.hit();
        let left = self.with(1, |other| other.body.health);
        (20.0 - left, self.wait(1))
    }

    fn damage_of(&self, player: usize, slot: usize) -> u16 {
        self.with(player, |p| p.inventory.get(slot).damage)
    }

    fn wear(&mut self, player: usize, armour: [u16; 4]) {
        for (i, item) in armour.into_iter().enumerate() {
            self.give(player, 5 + i, item);
        }
    }

    /// The other player holds up what is in the left hand.
    fn raise_shield(&mut self) {
        self.other.write(serverbound::USE_ITEM, |p| {
            p.varint(1);
            p.varint(100);
            p.f32(NORTH);
            p.f32(0.0);
        });
    }
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.01
}

fn count(packets: &[Packet], id: i32) -> usize {
    packets.iter().filter(|packet| packet.0 == id).count()
}

fn sounds(packets: &[Packet]) -> Vec<i32> {
    let sounds = packets.iter().filter(|p| p.0 == clientbound::SOUND);
    sounds
        .map(|(_, contents)| Reader(contents).varint().unwrap() - 1)
        .collect()
}

/// A speed as the client understands it.
fn speed(p: &mut Reader) -> [f64; 3] {
    let low = p.u8().unwrap();
    if low == 0 {
        return [0.0; 3];
    }
    let middle = p.u8().unwrap();
    let high = p.i32().unwrap() as u32;
    let bits = u64::from(high) << 16 | u64::from(middle) << 8 | u64::from(low);
    assert_eq!(low & 7, 1, "less than one block per tick");
    [3, 18, 33].map(|shift| (bits >> shift & 0x7FFF) as f64 / 32766.0 * 2.0 - 1.0)
}

#[test]
fn players_can_hurt_each_other() {
    let mut duel = Duel::new();
    let ids = [0, 1].map(|slot| duel.with(slot, |p| p.id));
    let (hurt, [own, other]) = duel.strong_hit();
    assert_eq!(hurt, 1.0, "with the bare hand");
    for packets in [&own, &other] {
        let mut damage = find(packets, clientbound::DAMAGE_EVENT).unwrap();
        let head = [(); 4].map(|()| damage.varint().unwrap());
        assert_eq!(head, [ids[1], DAMAGE_PLAYER_ATTACK, ids[0] + 1, ids[0] + 1]);
    }
    // It throws the other one away to the south, and only that client moves its player.
    let mut motion = find(&other, clientbound::SET_ENTITY_MOTION).unwrap();
    assert_eq!(motion.varint(), Some(ids[1]));
    let [x, y, z] = speed(&mut motion);
    assert!(x.abs() < 0.01 && (y - 0.4).abs() < 0.01 && (z - 0.4).abs() < 0.01);
    assert_eq!(count(&own, clientbound::SET_ENTITY_MOTION), 0);
    let mut tilt = find(&other, clientbound::HURT_ANIMATION).unwrap();
    assert_eq!(tilt.varint(), Some(ids[1]));
    let tilt = tilt.f32().unwrap().rem_euclid(360.0);
    assert!((tilt - 90.0).abs() < 0.5, "from the front: {tilt}");

    // A second blow right after the first one is weak, and does nothing.
    let health = |duel: &Duel| duel.with(1, |p| p.body.health);
    let before = health(&duel);
    duel.hit();
    assert_eq!(health(&duel), before);
    let [own, _] = duel.wait(1);
    assert_eq!(sounds(&own), [SOUND_PLAYER_ATTACK_NODAMAGE]);

    // Weapons do more, and wear out. Axes are slow.
    for (weapon, expected, wear) in [
        (IRON_SWORD, 6.0, 1),
        (IRON_AXE, 9.0, 2),
        (NETHERITE_SWORD, 8.0, 1),
        (IRON_PICKAXE, 4.0, 2),
        (DIRT, 1.0, 0),
    ] {
        duel.give(0, HAND, weapon);
        duel.wait(1);
        assert_eq!(duel.strong_hit().0, expected);
        assert_eq!(duel.damage_of(0, HAND), wear);
    }
    duel.give(0, HAND, IRON_AXE);
    duel.wait(30);
    let health_before = health(&duel);
    duel.hit();
    duel.wait(11);
    duel.hit(); // after half the time the axe needs, when the other can be hurt again
    let second = health_before - 9.0 - health(&duel);
    assert!((2.5..4.5).contains(&second), "{second}");

    // Nobody can hurt players in creative mode, nor those who are far away.
    duel.give(0, HAND, IRON_SWORD);
    duel.other.command("gamemode creative");
    assert_eq!(duel.strong_hit().0, 0.0);
    duel.other.command("gamemode survival");
    duel.other
        .stand(above(duel.site.beside(0, 0, 7)), NORTH, 0.0);
    assert_eq!(duel.strong_hit().0, 0.0);
}

#[test]
fn running_and_jumping_change_how_far_a_blow_throws() {
    let mut duel = Duel::new();
    let thrown = |packets: &[Packet]| {
        let mut motion = find(packets, clientbound::SET_ENTITY_MOTION).unwrap();
        motion.varint();
        speed(&mut motion)
    };
    let own = duel.with(0, |p| p.id);
    duel.site.client.write(serverbound::PLAYER_COMMAND, |p| {
        p.varint(own);
        p.varint(1); // starts running
        p.varint(0);
    });
    let (hurt, [own, other]) = duel.strong_hit();
    assert_eq!(hurt, 1.0);
    let [_, y, z] = thrown(&other);
    assert!(
        (y - 0.4).abs() < 0.01 && (z - 0.7).abs() < 0.01,
        "0.4 / 2 + 0.5"
    );
    let expected = [SOUND_PLAYER_ATTACK_KNOCKBACK, SOUND_PLAYER_ATTACK_STRONG];
    assert_eq!(sounds(&own), expected);
    assert!(!duel.with(0, |p| p.sprinting), "that stops the player");
    assert!(find(&own, clientbound::SET_ENTITY_DATA).is_some());

    // In the air there is no push upwards, except for what is left of a jump.
    let [x, y, z] = above(duel.site.beside(0, 0, 2));
    let fly = |duel: &mut Duel, heights: [f64; 2]| {
        duel.with(1, |p| (p.body.health, p.body.food) = (20.0, 17));
        duel.wait(40);
        for height in heights {
            duel.other.write(serverbound::MOVE_PLAYER_POS, |p| {
                [x, y + height, z].iter().for_each(|&c| p.f64(c));
                p.u8(0);
            });
        }
        duel.hit();
        let [_, other] = duel.wait(1);
        duel.other.stand([x, y, z], NORTH, 0.0);
        thrown(&other)[1]
    };
    let up = fly(&mut duel, [0.4, 0.8]);
    assert!((0.39..0.421).contains(&up), "{up}");
    let down = fly(&mut duel, [0.0, -0.2]);
    assert!(down.abs() < 0.01, "{down}");
}

#[test]
fn armour_protects_and_wears_out() {
    let mut duel = Duel::new();
    let iron = [IRON_HELMET, IRON_CHESTPLATE, IRON_LEGGINGS, IRON_BOOTS];
    duel.wear(1, iron);
    let [own, other] = duel.wait(3);
    let puts_on = Item::of(IRON_BOOTS).sound.into();
    assert_eq!(sounds(&own), [puts_on; 4]);
    // The client itself learns how full the bar is, and the others see the armour.
    let mut attributes = find(&other, clientbound::UPDATE_ATTRIBUTES).unwrap();
    let id = duel.with(1, |p| p.id);
    assert_eq!(
        [attributes.varint(), attributes.varint()],
        [Some(id), Some(2)]
    );
    assert_eq!(attributes.varint(), Some(ATTRIBUTE_ARMOR));
    assert_eq!(
        (attributes.f64(), attributes.varint()),
        (Some(15.0), Some(0))
    );
    assert_eq!(attributes.varint(), Some(ATTRIBUTE_ATTACK_SPEED));
    assert_eq!(
        (attributes.f64(), attributes.varint()),
        (Some(4.0), Some(1))
    );
    assert_eq!(attributes.string(), Some("minecraft:base_attack_speed"));
    assert_eq!((attributes.f64(), attributes.0), (Some(0.0), &[0][..]));
    let mut looks = find(&own, clientbound::SET_EQUIPMENT).unwrap();
    assert_eq!(looks.varint(), Some(id));
    for (place, item) in [(2, IRON_BOOTS), (3, IRON_LEGGINGS), (4, IRON_CHESTPLATE)] {
        assert_eq!(looks.u8(), Some(0x80 | place), "and more");
        let stack = [(); 4].map(|()| looks.varint().unwrap());
        assert_eq!(stack, [1, item.into(), 0, 0]);
    }
    assert_eq!(looks.u8(), Some(5));

    duel.give(0, HAND, DIAMOND_SWORD);
    let (hurt, _) = duel.strong_hit();
    assert!(close(hurt, 7.0 * (1.0 - (15.0 - 3.5) / 25.0)), "{hurt}");
    let wear = |duel: &Duel| [5, 6, 7, 8].map(|slot| duel.damage_of(1, slot));
    assert_eq!(wear(&duel), [1; 4], "a quarter of the blow");
    duel.give(0, HAND, DIAMOND_AXE);
    duel.wait(1);
    let (hurt, _) = duel.strong_hit();
    assert!(close(hurt, 9.0 * (1.0 - (15.0 - 4.5) / 25.0)), "{hurt}");
    assert_eq!(wear(&duel), [3; 4]);

    // Old armour breaks, but still softens the last blow.
    let mut old = Stack::new(IRON_BOOTS.into(), 1);
    old.damage = Item::of(IRON_BOOTS).durability - 1;
    duel.with(1, |p| p.inventory.put(8, old));
    let (hurt, [own, _]) = duel.strong_hit();
    assert!(close(hurt, 9.0 * (1.0 - (15.0 - 4.5) / 25.0)), "{hurt}");
    assert!(duel.with(1, |p| p.inventory.get(8).is_empty()));
    let events = own.iter().filter(|p| p.0 == clientbound::ENTITY_EVENT);
    let breaks = |(_, contents): &Packet| contents[..] == [&id.to_be_bytes()[..], &[52]].concat();
    assert_eq!(events.filter(|p| breaks(p)).count(), 1);

    // Netherite holds more, and makes players harder to move.
    let netherite = [
        NETHERITE_HELMET,
        NETHERITE_CHESTPLATE,
        NETHERITE_LEGGINGS,
        NETHERITE_BOOTS,
    ];
    duel.wear(1, netherite);
    let (hurt, [_, other]) = duel.strong_hit();
    assert!(close(hurt, 9.0 * (1.0 - (20.0 - 1.8) / 25.0)), "{hurt}");
    let mut motion = find(&other, clientbound::SET_ENTITY_MOTION).unwrap();
    motion.varint();
    let [_, y, z] = speed(&mut motion);
    assert!((y - 0.24).abs() < 0.01 && (z - 0.24).abs() < 0.01);

    // It doesn't suffer from fire. Falling and drowning ignore armour.
    duel.wait(20);
    duel.wear(1, netherite);
    duel.with(1, |p| (p.body.health, p.body.food) = (20.0, 17));
    let feet: At = duel.site.beside(0, 1, 2);
    put(&duel.site.game, feet, block::LAVA);
    duel.wait(10);
    put(&duel.site.game, feet, block::WATER);
    duel.wait(10);
    put(&duel.site.game, feet, block::AIR);
    let hurt = 20.0 - duel.with(1, |p| p.body.health);
    let once = 4.0 * (1.0 - (20.0 - 0.8) / 25.0);
    assert!(close(hurt, once), "{hurt}");
    assert_eq!(wear(&duel), [0; 4]);
    duel.wait(20);
    duel.with(1, |p| p.body.health = 20.0);
    let [x, y, z] = above(duel.site.beside(0, 0, 2));
    for (y, on_ground) in [(y + 0.4, 0), (y + 7.5, 0), (y, 1)] {
        duel.other.write(serverbound::MOVE_PLAYER_POS, |p| {
            [x, y, z].iter().for_each(|&c| p.f64(c));
            p.u8(on_ground);
        });
    }
    assert_eq!(duel.with(1, |p| p.body.health), 16.0);
    assert_eq!(wear(&duel), [0; 4]);
}

#[test]
fn shields_block_what_comes_from_the_front() {
    let mut duel = Duel::new();
    duel.give(0, HAND, IRON_SWORD);
    duel.give(1, OTHER_HAND, SHIELD);
    duel.wait(40);

    // It takes a moment to raise it.
    duel.raise_shield();
    duel.wait(2);
    duel.hit();
    assert_eq!(duel.with(1, |p| p.body.health), 14.0);
    let [own, other] = duel.wait(3);
    let uses = |packets: &[Packet]| {
        let data = packets
            .iter()
            .filter(|p| p.0 == clientbound::SET_ENTITY_DATA);
        data.filter(|(_, d)| d.windows(3).any(|d| d == [8, 0, 3]))
            .count()
    };
    assert_eq!((uses(&own), uses(&other)), (0, 0), "both know already");
    let (hurt, [own, other]) = duel.strong_hit();
    assert_eq!(hurt, 0.0);
    assert_eq!(duel.damage_of(1, OTHER_HAND), 7, "one more than the blow");
    assert_eq!(duel.damage_of(0, HAND), 1, "only from the first blow");
    let expected = [SOUND_SHIELD_BLOCK, SOUND_PLAYER_ATTACK_NODAMAGE];
    assert_eq!(sounds(&own), expected);
    assert_eq!(count(&other, clientbound::DAMAGE_EVENT), 0);
    assert_eq!(count(&other, clientbound::SET_ENTITY_MOTION), 0);

    // From behind, it doesn't help.
    let back = duel.site.beside(0, 0, 2);
    duel.other.stand(above(back), SOUTH, 0.0);
    assert_eq!(duel.strong_hit().0, 6.0);
    duel.other.stand(above(back), NORTH, 0.0);
    assert_eq!(duel.strong_hit().0, 0.0);

    // An axe knocks it down for five seconds.
    duel.give(0, HAND, IRON_AXE);
    duel.wait(1);
    let (hurt, [own, other]) = duel.strong_hit();
    assert_eq!(hurt, 0.0, "it still holds that blow");
    assert!(sounds(&own).contains(&SOUND_SHIELD_BREAK));
    let mut cooldown = find(&other, clientbound::COOLDOWN).unwrap();
    assert_eq!(cooldown.string(), Some("minecraft:shield"));
    assert_eq!(cooldown.varint(), Some(100));
    let data = other.iter().filter(|p| p.0 == clientbound::SET_ENTITY_DATA);
    let lowers = |(_, d): &Packet| d[d.len() - 4..] == [8, 0, 0, 0xFF];
    assert!(data.clone().any(lowers), "the client lowers it too");
    duel.raise_shield();
    duel.wait(10);
    assert_eq!(duel.strong_hit().0, 9.0);
    duel.wait(60);
    duel.raise_shield();
    duel.wait(10);
    assert_eq!(duel.strong_hit().0, 0.0);

    // Whoever lowers it is not protected any more.
    duel.wait(100);
    duel.raise_shield();
    duel.wait(10);
    duel.other.act(6, (0, 0, 0)); // lets go
    assert_eq!(duel.strong_hit().0, 9.0);
}

#[test]
fn swords_hit_those_beside_the_target() {
    let mut duel = Duel::new();
    let mut third = TestClient::enter(&duel.site.game, "Tester_3");
    third.command("gamemode survival");
    third.stand(above(duel.site.beside(1, 0, 2)), NORTH, 0.0);
    let hurt = |duel: &Duel| 20.0 - duel.with(2, |p| p.body.health);
    duel.give(0, HAND, IRON_AXE);
    duel.wait(1);
    assert_eq!(duel.strong_hit().0, 9.0);
    assert_eq!(hurt(&duel), 0.0);
    duel.give(0, HAND, IRON_SWORD);
    duel.wait(1);
    let (main, [own, _]) = duel.strong_hit();
    assert_eq!((main, hurt(&duel)), (6.0, 1.0));
    assert_eq!(sounds(&own), [SOUND_PLAYER_ATTACK_SWEEP]);
    let kinds = own.iter().filter(|p| p.0 == clientbound::LEVEL_PARTICLES);
    let kinds: Vec<_> = kinds.map(|p| Reader(&p.1).varint().unwrap()).collect();
    assert_eq!(kinds, [PARTICLE_SWEEP, PARTICLE_DAMAGE]);

    // Further away than three blocks, they are safe.
    third.now = duel.site.client.now;
    third.read();
    duel.other
        .stand(above(duel.site.beside(0, 0, 3)), NORTH, 0.0);
    third.stand(above(duel.site.beside(1, 0, 3)), NORTH, 0.0);
    duel.with(2, |p| p.body.health = 20.0);
    assert_eq!(duel.strong_hit().0, 6.0);
    assert_eq!(hurt(&duel), 0.0);
}

#[test]
fn everyone_reads_who_won() {
    let mut duel = Duel::new();
    duel.give(0, HAND, DIAMOND_SWORD);
    let story = |packets: &[Packet], id: i32| -> String {
        let text = find(packets, id).unwrap().0;
        String::from_utf8_lossy(text).into_owned()
    };
    let name = |name| format!("\u{8}\0\u{4}text\0\u{8}{name}\0");
    let names = ["Tester_2", "Tester_1"].map(name).concat();
    let names = format!("with\n\0\0\0\u{2}{names}\0");
    duel.strong_hit();
    duel.with(1, |p| p.body.health = 5.0);
    duel.wait(20);
    duel.hit();
    let [own, other] = duel.wait(1);
    let chat = story(&own, clientbound::SYSTEM_CHAT);
    assert!(chat.contains("death.attack.player\t\0\u{4}with"));
    assert!(chat.contains(&names), "{chat:?}");
    let screen = story(&other, clientbound::PLAYER_COMBAT_KILL);
    assert!(screen.contains(&names));
    for player in 0..2 {
        let feats = duel.with(player, |p| p.feats);
        assert_eq!(feats, 1 << ADVENTURE_ROOT, "to kill and to be killed");
    }

    // Just after coming back, nobody can hurt the player.
    duel.other
        .write(serverbound::CLIENT_COMMAND, |p| p.varint(0));
    duel.other.read();
    let numbers = |p: &mut mc_core::bytes::Writer| p.varint(2);
    duel.other.write(serverbound::ACCEPT_TELEPORTATION, numbers);
    let place = above(duel.site.beside(0, 0, 2));
    duel.other.stand(place, NORTH, 0.0);
    duel.wait(20);
    duel.hit();
    assert_eq!(duel.with(1, |p| p.body.health), 20.0);
    duel.other.write(serverbound::PLAYER_LOADED, |_| {});
    assert_eq!(duel.strong_hit().0, 7.0);

    // Whoever dies of something else on the run from someone reads that too.
    duel.other.command("kill");
    let [own, _] = duel.wait(1);
    let chat = story(&own, clientbound::SYSTEM_CHAT);
    assert!(chat.contains("death.attack.genericKill.player"), "{chat:?}");
    assert!(chat.contains(&names));
}

/// Presses the left mouse button with a spear in the hand.
fn stab(duel: &mut Duel) -> [Vec<Packet>; 2] {
    duel.with(1, |p| (p.body.health, p.body.food) = (20.0, 17));
    duel.site.client.write(serverbound::PLAYER_ACTION, |p| {
        const STAB: i32 = 8;
        p.varint(STAB);
        p.i64(0);
        p.u8(0);
        p.varint(0);
    });
    duel.wait(1)
}

fn kinds_of_harm(packets: &[Packet]) -> Vec<i32> {
    let all = packets.iter().filter(|p| p.0 == clientbound::DAMAGE_EVENT);
    let kind = |(_, contents): &Packet| {
        let mut p = Reader(contents);
        p.varint();
        p.varint().unwrap()
    };
    all.map(kind).collect()
}

#[test]
fn spears_stab_from_further_away() {
    let mut duel = Duel::new();
    let [own_id, id] = [0, 1].map(|slot| duel.with(slot, |p| p.id));
    let [attack, hit, _] = Spear::of(IRON_SPEAR).unwrap().sounds.map(i32::from);
    duel.give(0, HAND, IRON_SPEAR);
    duel.wait(40);
    let [own, other] = stab(&mut duel);
    assert_eq!(duel.with(1, |p| p.body.health), 17.0);
    assert_eq!(kinds_of_harm(&other), [DAMAGE_SPEAR]);
    assert_eq!(duel.damage_of(0, HAND), 1);
    let mut motion = find(&other, clientbound::SET_ENTITY_MOTION).unwrap();
    assert_eq!(motion.varint(), Some(id));
    let [x, y, z] = speed(&mut motion);
    assert!(x.abs() < 0.01 && (y - 0.4).abs() < 0.01 && (z - 0.4).abs() < 0.01);
    // The client of the one who stabs has already shown and played that.
    assert_eq!(sounds(&own), [hit]);
    assert_eq!(sounds(&other), [attack, hit]);
    assert!(find(&own, clientbound::SWING_ANIMATION).is_none());
    let mut swing = find(&other, clientbound::SWING_ANIMATION).unwrap();
    assert_eq!(
        [(); 4].map(|()| swing.varint().unwrap()),
        [own_id, 0, 2, 19]
    );

    // It needs all of its strength, and doesn't hit in the usual way.
    duel.wait(4);
    assert!(
        stab(&mut duel)
            .concat()
            .iter()
            .all(|p| p.0 != clientbound::SOUND)
    );
    duel.wait(40);
    duel.hit();
    let all = duel.wait(1).concat();
    assert!(kinds_of_harm(&all).is_empty());

    // Too close, and as far as it reaches.
    let mut reaches = |away: f64, mode: &str| {
        let [x, y, z] = above(duel.site.floor);
        duel.site.client.command(&format!("gamemode {mode}"));
        duel.other.stand([x, y, z + away], NORTH, 0.0);
        duel.wait(40);
        let [_, other] = stab(&mut duel);
        !kinds_of_harm(&other).is_empty()
    };
    assert!(!reaches(1.5, "survival"));
    assert!(reaches(4.7, "survival"));
    assert!(!reaches(5.1, "survival"));
    assert!(reaches(6.7, "creative"));
    // Not through a wall.
    let wall = duel.site.beside(0, 2, 2);
    put(&duel.site.game, wall, block::STONE);
    let mut reaches = |away: f64| {
        let [x, y, z] = above(duel.site.floor);
        duel.other.stand([x, y, z + away], NORTH, 0.0);
        duel.wait(40);
        let [_, other] = stab(&mut duel);
        !kinds_of_harm(&other).is_empty()
    };
    assert!(!reaches(4.0));
}

#[test]
fn running_with_a_spear_hurts_more() {
    let mut duel = Duel::new();
    duel.give(0, HAND, IRON_SPEAR);
    let own_id = duel.with(0, |p| p.id);
    let holds_out = Spear::of(IRON_SPEAR).unwrap().sounds[2].into();
    let mut runs = |pace: f64, hand: bool| {
        let [x, y, z] = above(duel.site.floor);
        duel.site.client.stand([x, y, z - 4.0], SOUTH, 0.0);
        duel.with(1, |p| (p.body.health, p.body.food) = (20.0, 17));
        duel.wait(40);
        if hand {
            duel.site.client.write(serverbound::USE_ITEM, |p| {
                p.varint(0);
                p.varint(100);
                p.f32(SOUTH);
                p.f32(0.0);
            });
        }
        let mut told = duel.wait(13);
        for step in 1..=12 {
            let at = [x, y, z - 4.0 + pace * f64::from(step)];
            duel.site.client.write(serverbound::MOVE_PLAYER_POS, |p| {
                at.iter().for_each(|&c| p.f64(c));
                p.u8(1);
            });
            for (told, new) in told.iter_mut().zip(duel.wait(1)) {
                told.extend(new);
            }
        }
        duel.site.client.write(serverbound::PLAYER_ACTION, |p| {
            const STOP_USING: i32 = 6;
            p.varint(STOP_USING);
            p.i64(0);
            p.u8(0);
            p.varint(0);
        });
        (20.0 - duel.with(1, |p| p.body.health), told)
    };
    // 5.6 blocks per second, and 1 from the hand itself.
    let (hurt, [own, other]) = runs(0.28, true);
    assert_eq!(hurt, 6.0);
    assert_eq!(kinds_of_harm(&other), [DAMAGE_SPEAR]);
    assert_eq!(sounds(&other)[0], holds_out);
    assert!(!sounds(&own).contains(&holds_out));
    let events = |packets: &[Packet]| {
        let all = packets.iter().filter(|p| p.0 == clientbound::ENTITY_EVENT);
        let hits = all.map(|(_, contents)| {
            let mut p = Reader(contents);
            (p.i32().unwrap(), p.u8().unwrap())
        });
        hits.filter(|event| *event == (own_id, 2)).count()
    };
    assert_eq!((events(&own), events(&other)), (1, 1));
    // Speed is everything.
    assert_eq!(runs(0.5, true).0, 10.0);
    assert_eq!(runs(0.21, true).0, 0.0, "walking");
    assert_eq!(runs(0.28, false).0, 0.0, "without using it");
    // A shield from the front helps.
    duel.give(1, OTHER_HAND, SHIELD);
    duel.raise_shield();
    duel.wait(6);
    let [x, y, z] = above(duel.site.floor);
    assert!(duel.with(1, |p| p.use_flags() != 0) && x + y + z != 0.0);
}
