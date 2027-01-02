//! Blows with a mace at the end of a fall, and totems that save a life.

mod common;

use common::{
    client::{Packet, TestClient},
    duel::{Duel, HAND, SOUTH},
    site::{Site, above, find},
};
use mc_core::{
    bytes::{Put, Reader},
    enchantments::kind::{BREACH, DENSITY, WIND_BURST},
    generated::feats::ADVENTURE_TOTEM_OF_UNDYING,
    generated::ids::{
        effect::{ABSORPTION, FIRE_RESISTANCE, POISON, REGENERATION},
        item::*,
        packet::play::{clientbound, serverbound},
        registry::*,
    },
    herds::Species,
    inventory::OTHER_HAND,
    mobs::MAX_ANIMALS,
    walking::{Motion, Spot},
};

fn hears(packets: &[Packet], sound: i32) -> bool {
    let mut sounds = packets.iter().filter(|p| p.0 == clientbound::SOUND);
    sounds.any(|p| Reader(&p.1).varint() == Some(sound + 1))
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
    assert!(low & 7 < 4, "less than 4 blocks per tick");
    let scale = f64::from(low & 3);
    [3, 18, 33].map(|shift| ((bits >> shift & 0x7FFF) as f64 / 32766.0 * 2.0 - 1.0) * scale)
}

/// Moves a player who is in the air.
fn hover(client: &mut TestClient, [x, y, z]: [f64; 3]) {
    client.write(serverbound::MOVE_PLAYER_POS, |p| {
        [x, y, z].iter().for_each(|&c| p.f64(c));
        p.u8(0);
    });
}

/// Lets the first player hit the other one after a fall. Returns how much that hurts and what the
/// first one hears.
fn smash(duel: &mut Duel, fall: f64) -> (f32, Vec<Packet>) {
    duel.with(1, |p| (p.body.health, p.body.food) = (20.0, 17));
    duel.with(0, |p| (p.body.health, p.body.food) = (20.0, 17));
    let [x, y, z] = above(duel.site.floor);
    duel.site.client.stand([x, y, z], SOUTH, 0.0);
    duel.wait(40);
    hover(&mut duel.site.client, [x, y + 1.0 + fall, z]);
    hover(&mut duel.site.client, [x, y + 1.0, z]);
    duel.site.client.read();
    duel.hit();
    let left = duel.with(1, |p| p.body.health);
    let told = duel.site.client.read();
    (20.0 - left, told)
}

#[test]
fn the_further_the_fall_the_harder_the_blow() {
    let mut duel = Duel::new();
    duel.give(0, HAND, MACE);
    // 6 usually, 4 more for each block. Every blow in the air counts half as much again.
    for (fall, harm) in [(0.0, 6.0), (1.4, 9.0), (1.6, 18.6)] {
        let (hurt, told) = smash(&mut duel, fall);
        assert!((hurt - harm).abs() < 0.01, "{fall} {hurt}");
        assert_eq!(hears(&told, SOUND_MACE_SMASH_GROUND), fall > 1.5);
    }
    assert_eq!(duel.damage_of(0, HAND), 3);
    // Netherite armour makes little of it.
    duel.wear(
        1,
        [
            NETHERITE_HELMET,
            NETHERITE_CHESTPLATE,
            NETHERITE_LEGGINGS,
            NETHERITE_BOOTS,
        ],
    );
    let (hurt, told) = smash(&mut duel, 6.0);
    assert!((8.0..20.0).contains(&hurt), "{hurt}");
    assert!(hears(&told, SOUND_MACE_SMASH_GROUND_HEAVY));
    let dust = told.iter().filter(|p| p.0 == clientbound::LEVEL_EVENT);
    let dust: Vec<_> = dust.map(|p| Reader(&p.1).i32()).collect();
    assert!(dust.contains(&Some(2013)));
    // Other things don't.
    duel.give(0, HAND, IRON_SWORD);
    duel.wear(1, [0; 4]);
    let (hurt, told) = smash(&mut duel, 6.0);
    assert!((hurt - 9.0).abs() < 0.01, "{hurt}");
    assert!(!hears(&told, SOUND_MACE_SMASH_GROUND_HEAVY));
}

#[test]
fn a_blow_ends_the_fall() {
    for hits in [false, true] {
        let mut duel = Duel::new();
        duel.give(0, HAND, MACE);
        duel.with(0, |p| p.body.food = 17);
        let [x, y, z] = above(duel.site.floor);
        hover(&mut duel.site.client, [x, y + 15.0, z]);
        hover(&mut duel.site.client, [x, y + 1.0, z]);
        if hits {
            duel.hit();
            let told = duel.site.client.read();
            // The client hears that the fall is over.
            let mut motion = find(&told, clientbound::SET_ENTITY_MOTION).unwrap();
            assert_eq!(motion.varint(), Some(duel.with(0, |p| p.id)));
        }
        duel.site.client.stand([x, y, z], SOUTH, 0.0);
        duel.wait(1);
        let health = duel.with(0, |p| p.body.health);
        assert_eq!(health, if hits { 20.0 } else { 8.0 });
    }
}

const DIAMONDS: [u16; 4] = [
    DIAMOND_HELMET,
    DIAMOND_CHESTPLATE,
    DIAMOND_LEGGINGS,
    DIAMOND_BOOTS,
];

#[test]
fn density_and_breach() {
    let mut duel = Duel::new();
    let mut blow = |fall: f64, magic: &[(u8, u8)]| {
        duel.wear(1, DIAMONDS); // new ones
        duel.site.charm(0, HAND, MACE, magic);
        smash(&mut duel, fall).0
    };
    // Half a heart more for each level and block.
    let (plain, dense) = (blow(1.6, &[]), blow(1.6, &[(DENSITY, 5)]));
    assert!(dense > plain + 1.0, "{plain} {dense}");
    // Each level lets 15 % more through, also without a fall.
    let (plain, strong) = (blow(0.0, &[]), blow(0.0, &[(BREACH, 4)]));
    assert!(
        (strong - plain - 0.6 * 6.0).abs() < 0.02,
        "{plain} {strong}"
    );
}

#[test]
fn everyone_around_is_thrown_back() {
    let mut duel = Duel::new();
    duel.give(0, HAND, MACE);
    duel.site.game.borrow_mut().mobs.limit = MAX_ANIMALS;
    let held = duel.site.slot(HAND);
    duel.site.give(HAND, Species::Cow.egg(), 1);
    let at = duel.site.beside(2, 0, 2);
    duel.site.client.click(at, 1, [0.5, 1.0, 0.5]);
    duel.site.client.read();
    duel.with(0, |p| p.inventory.put(HAND, held));
    let cow = |duel: &Duel| {
        let game = duel.site.game.borrow();
        let mut cows = game.mobs.animals();
        cows.find(|mob| mob.motion.spot.cell.y > 150)
            .unwrap()
            .motion
    };
    let stay = |duel: &Duel| {
        let mut game = duel.site.game.borrow_mut();
        let mut all = game.mobs.all_mut();
        let cow = all.find(|mob| mob.motion.spot.cell.y > 150).unwrap();
        cow.motion = Motion::new(Spot::new(above(at)));
    };
    let [x, y, z] = above(duel.site.floor);
    duel.wait(20);
    stay(&duel);
    hover(&mut duel.site.client, [x, y + 9.0, z]);
    hover(&mut duel.site.client, [x, y + 1.0, z]);
    duel.hit();
    let speed = cow(&duel).speed;
    // 1.5 blocks short of the reach, 0.7 for each, and twice as much after a long fall.
    assert!((speed[0] - 2.1).abs() < 0.3 && speed[1] > 0.6, "{speed:?}");
}

#[test]
fn wind_throws_the_player_up() {
    let mut duel = Duel::new();
    let mut up = Vec::new();
    for level in 1..=3 {
        duel.wear(1, DIAMONDS);
        duel.site.charm(0, HAND, MACE, &[(WIND_BURST, level)]);
        let (_, told) = smash(&mut duel, 2.0);
        assert!(hears(&told, SOUND_WIND_CHARGE_WIND_BURST));
        let mut motion = find(&told, clientbound::SET_ENTITY_MOTION).unwrap();
        motion.varint();
        up.push(speed(&mut motion)[1]);
        // Falling back down from there doesn't hurt, but only from there.
        let [x, y, z] = above(duel.site.floor);
        hover(&mut duel.site.client, [x, y + 12.0, z]);
        duel.site.client.stand([x, y, z], SOUTH, 0.0);
        duel.wait(1);
        assert_eq!(duel.with(0, |p| p.body.health), 20.0);
        hover(&mut duel.site.client, [x, y + 12.0, z]);
        duel.site.client.stand([x, y, z], SOUTH, 0.0);
        duel.wait(1);
        assert_eq!(duel.with(0, |p| p.body.health), 11.0);
    }
    // Blocks per tick.
    for (up, expected) in up.iter().zip([1.2, 1.75, 2.2]) {
        assert!((up - expected).abs() < 0.05, "{up} {expected}");
    }
}

fn effects(site: &Site) -> Vec<(u8, u8)> {
    let game = site.game.borrow();
    let player = game.players[0].as_ref().unwrap();
    let kinds = [REGENERATION, ABSORPTION, FIRE_RESISTANCE, POISON];
    let all = kinds.map(|kind| (kind, player.effects.level(kind)));
    all.into_iter().filter(|(_, level)| *level > 0).collect()
}

#[test]
fn a_totem_saves_a_life() {
    for hand in [HAND, OTHER_HAND] {
        let mut site = Site::new();
        site.give(hand, TOTEM_OF_UNDYING, 1);
        site.client.command("effect give @s poison 60 1");
        let [x, y, z] = above(site.floor);
        hover(&mut site.client, [x, y + 60.0, z]);
        site.client.stand([x, y, z], SOUTH, 0.0);
        let told = site.client.read();
        let (health, _) = site.health();
        assert_eq!(health, 1.0);
        let id = site.game.borrow().players[0].as_ref().unwrap().id;
        let events = told.iter().filter(|p| p.0 == clientbound::ENTITY_EVENT);
        let mut events = events.map(|p| (Reader(&p.1).i32(), p.1[4]));
        assert!(events.any(|event| event == (Some(id), 35)));
        assert_eq!(
            effects(&site),
            [(REGENERATION, 2), (ABSORPTION, 2), (FIRE_RESISTANCE, 1)]
        );
        assert_eq!(site.count(TOTEM_OF_UNDYING), 0);
        assert!(site.has_done(ADVENTURE_TOTEM_OF_UNDYING));
        assert!(find(&told, clientbound::PLAYER_COMBAT_KILL).is_none());
        // The next time, there is none left.
        site.client.wait(20);
        hover(&mut site.client, [x, y + 60.0, z]);
        site.client.stand([x, y, z], SOUTH, 0.0);
        assert!(find(&site.client.read(), clientbound::PLAYER_COMBAT_KILL).is_some());
    }
}

#[test]
fn a_totem_does_not_help_against_everything() {
    let mut site = Site::new();
    // Not if it is somewhere else,
    site.give(20, TOTEM_OF_UNDYING, 1);
    site.game.borrow_mut().players[0]
        .as_mut()
        .unwrap()
        .body
        .health = 1.0;
    let [x, y, z] = above(site.floor);
    hover(&mut site.client, [x, y + 20.0, z]);
    site.client.stand([x, y, z], SOUTH, 0.0);
    assert!(find(&site.client.read(), clientbound::PLAYER_COMBAT_KILL).is_some());
    // and not against the player's own wish.
    let mut site = Site::new();
    site.give(HAND, TOTEM_OF_UNDYING, 1);
    site.client.command("kill");
    assert!(find(&site.client.read(), clientbound::PLAYER_COMBAT_KILL).is_some());
}
