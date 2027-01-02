//! What enchantments do.

mod common;

use std::collections::BTreeMap;

use common::{
    client::{Packet, TestClient},
    duel::{Duel, HAND, NORTH, SOUTH},
    site::{At, FINISH, Site, above, find, look, put},
};
use mc_core::{
    bytes::{Put, Reader},
    enchantments::kind::*,
    game::Player,
    generated::ids::{
        block,
        effect::SLOWNESS,
        item::*,
        packet::play::{clientbound, serverbound},
        registry::*,
    },
    herds::Species,
    inventory::{OTHER_HAND, Stack},
    mobs::Mob,
    monsters::MAX_MONSTERS,
    shots::Shot,
};

const UP: i32 = 1;
const ARMOUR: [u16; 4] = [
    DIAMOND_HELMET,
    DIAMOND_CHESTPLATE,
    DIAMOND_LEGGINGS,
    DIAMOND_BOOTS,
];

fn with<T>(site: &Site, act: impl FnOnce(&mut Player) -> T) -> T {
    act(site.game.borrow_mut().players[0].as_mut().unwrap())
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.01
}

fn monsters(site: &Site) -> Vec<Mob> {
    site.game.borrow().mobs.monsters().copied().collect()
}

fn now(site: &Site, mob: &Mob) -> Option<Mob> {
    (monsters(site).into_iter()).find(|other| other.id == mob.id)
}

/// A grown monster with nothing in its hands, which can't see the player.
fn summon(site: &mut Site, species: Species, at: At) -> Mob {
    loop {
        let before: Vec<u16> = monsters(site).iter().map(|mob| mob.id).collect();
        site.game.borrow_mut().mobs.monster_limit = MAX_MONSTERS;
        site.client.command("gamemode creative");
        let held = site.slot(HAND);
        site.give(HAND, species.egg(), 1);
        site.client.click(at, UP, [0.5, 1.0, 0.5]);
        with(site, |p| p.inventory.put(HAND, held));
        let mut game = site.game.borrow_mut();
        game.mobs.monster_limit = 0;
        let mut new = game.mobs.monsters_mut().filter(|m| !before.contains(&m.id));
        let mob = new.next().unwrap();
        mob.gear = Default::default();
        if !mob.is_young() {
            return *mob;
        }
        mob.health = 0.0;
        let id = mob.id;
        drop(new);
        drop(game);
        site.client.command("difficulty peaceful");
        site.client.wait(11);
        site.client.command("difficulty normal");
        assert!(monsters(site).iter().all(|mob| mob.id != id));
    }
}

/// Hits a monster at full strength. Returns how much that hurts.
fn strike(site: &mut Site, mob: &Mob) -> (f32, Vec<Packet>) {
    let player = site.beside(0, 0, 0);
    let place = above(site.beside(0, 0, 2));
    let hold = |site: &Site| {
        let mut game = site.game.borrow_mut();
        let mob = game.mobs.monsters_mut().find(|m| m.id == mob.id).unwrap();
        mob.health = 20.0;
        mob.motion.spot = mc_core::walking::Spot::new(place);
        mob.motion.speed = [0.0; 3];
    };
    hold(site);
    site.client.stand(above(player), SOUTH, 0.0);
    site.client.wait(30);
    hold(site);
    site.client.read();
    (site.client).write(serverbound::ATTACK, |p| p.varint(mob.id.into()));
    site.client.write(serverbound::PUNCH, |_| {});
    let packets = site.client.read();
    (20.0 - now(site, mob).unwrap().health, packets)
}

fn animations(packets: &[Packet], kind: u8) -> usize {
    let all = packets.iter().filter(|p| p.0 == clientbound::ANIMATE);
    all.filter(|p| p.1.last() == Some(&kind)).count()
}

#[test]
fn armour_protects_from_more() {
    let mut duel = Duel::new();
    duel.give(0, HAND, DIAMOND_SWORD);
    duel.wait(1);
    assert_eq!(duel.strong_hit().0, 7.0);
    duel.wear(1, ARMOUR);
    duel.wait(1);
    let plain = duel.strong_hit().0;
    for (i, item) in ARMOUR.into_iter().enumerate() {
        duel.site.charm(1, 5 + i, item, &[(PROTECTION, 4)]);
    }
    duel.wait(1);
    let less = duel.strong_hit().0;
    assert!(close(less, plain * 0.36), "{less} instead of {plain}");

    // What is only for something else doesn't help.
    duel.wear(1, ARMOUR);
    duel.site
        .charm(1, 8, DIAMOND_BOOTS, &[(FIRE_PROTECTION, 4)]);
    duel.wait(1);
    assert!(close(duel.strong_hit().0, plain));
    duel.site.charm(0, HAND, DIAMOND_SWORD, &[(FIRE_ASPECT, 2)]);
    duel.wait(1);
    duel.strong_hit();
    let burns = duel.with(1, |p| p.body.fire);
    assert!((62..=64).contains(&burns), "60 % less than 160: {burns}");

    duel.wear(1, [0; 4]);
    duel.wait(70);
    assert_eq!(duel.with(1, |p| p.body.fire), 0);
    duel.strong_hit();
    let burns = duel.with(1, |p| p.body.fire);
    assert!((158..=160).contains(&burns), "{burns}");
}

#[test]
fn swords_do_more() {
    let mut duel = Duel::new();
    let mut third = TestClient::enter(&duel.site.game, "Tester_3");
    third.command("gamemode survival");
    third.stand(above(duel.site.beside(1, 0, 2)), NORTH, 0.0);
    let all = [(SHARPNESS, 5), (SWEEPING_EDGE, 3), (KNOCKBACK, 2)];
    duel.site.charm(0, HAND, DIAMOND_SWORD, &all);
    duel.wait(1);
    let (hurt, [own, other]) = duel.strong_hit();
    assert_eq!(hurt, 7.0 + 3.0);
    let hurt = 20.0 - duel.with(2, |p| p.body.health);
    assert_eq!(hurt, 1.0 + 0.75 * 7.0 + 3.0);
    assert_eq!(animations(&own, 2), 1, "only for the target");
    let mut motion = find(&other, clientbound::SET_ENTITY_MOTION).unwrap();
    motion.varint();
    // 0.2 from any blow, and then half of that and 1 more.
    assert_eq!(motion.0[0] & 3, 2, "between one and two blocks per tick");

    // A blow that is too weak does nothing of that, except for a little more harm.
    duel.with(1, |p| p.body.health = 20.0);
    duel.wait(12);
    duel.hit();
    duel.wait(11);
    duel.with(1, |p| p.body.health = 20.0);
    duel.hit();
    let hurt = 20.0 - duel.with(1, |p| p.body.health);
    assert!(hurt > 0.0 && hurt < 10.0, "{hurt}");
}

#[test]
fn some_weapons_are_best_against_some_monsters() {
    let mut site = Site::new();
    site.client.command("time set midnight");
    let at = site.beside(0, 0, 2);
    let zombie = summon(&mut site, Species::Zombie, at);
    site.give(HAND, IRON_AXE, 1);
    let plain = strike(&mut site, &zombie).0;
    site.charm(0, HAND, IRON_AXE, &[(SMITE, 4)]);
    let (hurt, packets) = strike(&mut site, &zombie);
    assert!(hurt > plain + 9.0, "{plain} {hurt}");
    assert_eq!(animations(&packets, 2), 1);
    site.charm(0, HAND, IRON_AXE, &[(BANE_OF_ARTHROPODS, 4)]);
    let (hurt, packets) = strike(&mut site, &zombie);
    assert!(close(hurt, plain), "{plain} {hurt}");
    assert_eq!(animations(&packets, 2), 0);
    assert!(!now(&site, &zombie).unwrap().effects.has(SLOWNESS));
    site.charm(0, HAND, IRON_AXE, &[(FIRE_ASPECT, 1)]);
    strike(&mut site, &zombie);
    assert!(now(&site, &zombie).unwrap().burns());

    let mut site = Site::new();
    let spider = summon(&mut site, Species::Spider, at);
    site.charm(0, HAND, WOODEN_SWORD, &[(BANE_OF_ARTHROPODS, 2)]);
    let (hurt, _) = strike(&mut site, &spider);
    assert!(close(hurt, 4.0 + 5.0), "{hurt}");
    assert_eq!(now(&site, &spider).unwrap().effects.level(SLOWNESS), 4);
}

/// Kills this many monsters, and counts how many of an item they leave.
fn harvest(species: Species, sword: &[(u8, u8)], rounds: u32, item: u16) -> u32 {
    let mut site = Site::new();
    for _ in 0..rounds {
        let at = site.beside(0, 0, 2);
        let mob = summon(&mut site, species, at);
        site.charm(0, HAND, NETHERITE_SWORD, sword);
        let ready = |site: &Site| {
            let mut game = site.game.borrow_mut();
            let mob = game.mobs.monsters_mut().find(|m| m.id == mob.id).unwrap();
            mob.health = 1.0;
        };
        site.client.wait(20);
        ready(&site);
        let [x, y, z] = now(&site, &mob).unwrap().motion.spot.exact();
        site.client.stand([x, y, z - 1.5], 0.0, 0.0);
        (site.client).write(serverbound::ATTACK, |p| p.varint(mob.id.into()));
        site.client.write(serverbound::PUNCH, |_| {});
        site.client.wait(1);
        let [x, y, z] = now(&site, &mob).unwrap().motion.spot.exact();
        assert!(now(&site, &mob).unwrap().dying > 0);
        site.client.stand([x, y, z], 0.0, 0.0);
        site.client.wait(40);
        site.client.stand(above(site.floor), 0.0, 0.0);
    }
    site.count(item)
}

#[test]
fn looting_leaves_more() {
    let all = [(LOOTING, 3)];
    let most = [
        (Species::Zombie, ROTTEN_FLESH),
        (Species::Creeper, GUNPOWDER),
    ];
    for (species, item) in most {
        let plain = harvest(species, &[(UNBREAKING, 1)], 40, item);
        let more = harvest(species, &all, 40, item);
        // 1 and 2.5 on average.
        assert!((25..=55).contains(&plain), "{plain}");
        assert!((80..=120).contains(&more), "{more}");
    }
}

#[test]
fn tools_dig_faster_and_keep_blocks_whole() {
    let mut site = Site::new();
    let at = site.beside(1, 1, 1);
    let place = |site: &Site, state| put(&site.game, at, state);
    place(&site, block::STONE);
    site.give(HAND, IRON_PICKAXE, 1);
    site.dig(at, 0.4); // 7.5 ticks
    place(&site, block::OBSIDIAN);
    site.charm(0, HAND, DIAMOND_PICKAXE, &[(EFFICIENCY, 5)]);
    site.client.wait(1);
    site.dig(at, 2.2); // instead of 9.4 seconds
    assert_eq!(site.count(OBSIDIAN), 0);
    site.client.wait(20);

    // Stone breaks at once, and as what it was.
    let all = [(EFFICIENCY, 5), (SILK_TOUCH, 1)];
    for (state, item) in [
        (block::STONE, STONE),
        (block::COAL_ORE, COAL_ORE),
        (block::GLASS, GLASS),
        (block::ICE, ICE),
        (block::GRASS_BLOCK, GRASS_BLOCK),
    ] {
        site.charm(0, HAND, DIAMOND_PICKAXE, &all);
        place(&site, state);
        site.client.dig(at);
        site.client.wait(20);
        site.client.act(FINISH, at);
        site.client.wait(20);
        assert_eq!(look(&site.game, at), block::AIR, "{state}");
        assert_eq!(site.count(item), 1, "{state}");
    }
    let has_orbs = |site: &Site| site.game.borrow().orbs.list().iter().flatten().count() > 0;
    assert!(!has_orbs(&site));

    // What stands on it just falls.
    site.charm(0, HAND, DIAMOND_SHOVEL, &all);
    place(&site, block::GRASS_BLOCK);
    put(&site.game, site.beside(1, 2, 1), block::SHORT_GRASS);
    site.client.dig(at);
    site.client.wait(20);
    site.client.act(FINISH, at);
    site.client.wait(20);
    assert_eq!(look(&site.game, site.beside(1, 2, 1)), block::AIR);
    assert_eq!((site.count(GRASS_BLOCK), site.count(SHORT_GRASS)), (2, 0));

    // Without it, ice leaves water, and ore experience.
    place(&site, block::ICE);
    site.give(HAND, DIAMOND_PICKAXE, 1);
    site.client.dig(at);
    site.client.wait(10);
    site.client.act(FINISH, at);
    site.client.wait(1);
    assert_eq!(look(&site.game, at), block::WATER);
    assert_eq!(site.count(ICE), 1);
}

#[test]
fn fortune_finds_more() {
    let mut site = Site::new();
    let at = site.beside(1, 1, 1);
    for (fortune, expected) in [(0, 60..=60), (3, 105..=160)] {
        site.give(20, 0, 0);
        for _ in 0..60 {
            match fortune {
                0 => site.give(HAND, DIAMOND_PICKAXE, 1),
                level => site.charm(0, HAND, DIAMOND_PICKAXE, &[(FORTUNE, level)]),
            }
            put(&site.game, at, block::COAL_ORE);
            site.client.dig(at);
            site.client.wait(12);
            site.client.act(FINISH, at);
            site.client.wait(1);
            assert_eq!(look(&site.game, at), block::AIR);
        }
        site.client.wait(20);
        let count = site.count(COAL);
        assert!(expected.contains(&count), "{fortune}: {count}");
        with(&site, |p| {
            for slot in 5..46 {
                p.inventory.put(slot, Stack::default());
            }
        });
    }
}

#[test]
fn unbreaking_things_last_longer() {
    let mut site = Site::new();
    let at = site.beside(1, 0, 1);
    site.charm(0, HAND, WOODEN_SHOVEL, &[(UNBREAKING, 3)]);
    for _ in 0..120 {
        put(&site.game, at, block::SNOW_BLOCK);
        site.client.dig(at);
        site.client.wait(10);
        site.client.act(FINISH, at);
        site.client.read();
        assert_eq!(look(&site.game, at), block::AIR);
    }
    let damage = site.slot(HAND).damage;
    assert!((15..=45).contains(&damage), "a quarter of 120: {damage}");
}

#[test]
fn thorns_hurt_whoever_hits() {
    let mut duel = Duel::new();
    for (i, item) in ARMOUR.into_iter().enumerate() {
        duel.site.charm(1, 5 + i, item, &[(THORNS, 3)]);
    }
    duel.wait(1);
    let (mut hurt, mut worn) = (0, 0);
    for _ in 0..12 {
        duel.with(0, |p| p.body.health = 20.0);
        let (_, [own, _]) = duel.strong_hit();
        let harm = 20.0 - duel.with(0, |p| p.body.health);
        if harm > 0.0 {
            hurt += 1;
            assert!((1.0..5.0).contains(&harm), "{harm}");
            let events = own.iter().filter(|p| p.0 == clientbound::DAMAGE_EVENT);
            let kinds = events.map(|(_, contents)| {
                let mut p = Reader(contents);
                p.varint();
                p.varint().unwrap()
            });
            assert!(kinds.into_iter().any(|kind| kind == DAMAGE_THORNS));
        }
        worn = (5..9).map(|slot| duel.damage_of(1, slot)).sum();
    }
    // 1 - 0.55⁴ = 91 % of all blows.
    assert!((8..=12).contains(&hurt), "{hurt}");
    assert!(worn >= 2 * hurt, "{worn}");
}

#[test]
fn experience_mends() {
    let mut site = Site::new();
    site.charm(0, HAND, IRON_PICKAXE, &[(MENDING, 1)]);
    site.charm(0, OTHER_HAND, IRON_SWORD, &[(UNBREAKING, 1)]);
    let used = |site: &Site, slot, damage| {
        with(site, |p| {
            let stack = p.inventory.get(slot);
            p.inventory.put(slot, Stack { damage, ..stack });
        });
    };
    used(&site, HAND, 21);
    used(&site, OTHER_HAND, 50);
    let learn = |site: &mut Site, points| {
        let at = above(site.floor);
        site.game.borrow_mut().award(at, points);
        site.client.wait(60);
        with(site, |p| (p.experience.level, p.experience.total))
    };
    let before = with(&site, |p| (p.experience.level, p.experience.total));
    assert_eq!(learn(&mut site, 7), before);
    assert_eq!(site.slot(HAND).damage, 7);
    assert_eq!(learn(&mut site, 7).1, before.1 + 4);
    assert_eq!(site.slot(HAND).damage, 0);
    assert_eq!(site.slot(OTHER_HAND).damage, 50);
}

#[test]
fn cursed_things_stay_or_vanish() {
    let mut site = Site::new();
    site.charm(0, 5, DIAMOND_HELMET, &[(BINDING_CURSE, 1)]);
    site.charm(0, HAND, IRON_SWORD, &[(VANISHING_CURSE, 1)]);
    site.give(HAND + 1, GOLDEN_HELMET, 1);
    site.give(HAND + 2, IRON_SHOVEL, 1);
    site.client.wait(1);
    let press = |site: &mut Site, slot: i16, button: u8, kind: i32| {
        let click = (slot, button, kind);
        common::site::click(&mut site.client, [0, 0], click, &[], (0, 0));
        site.client.read();
    };
    press(&mut site, 5, 0, 0);
    press(&mut site, 5, 0, 1);
    press(&mut site, 5, 1, 2); // swaps it with the other helmet
    press(&mut site, 5, 0, 4);
    assert_eq!(site.slot(5).item, DIAMOND_HELMET);
    assert_eq!(site.slot(HAND + 1).item, GOLDEN_HELMET);
    (site.client).write(serverbound::SET_CARRIED_ITEM, |p| p.i16(1));
    site.client.use_item(0.0, 0.0);
    site.client.wait(1);
    assert_eq!(site.slot(5).item, DIAMOND_HELMET);

    site.client.command("kill");
    site.client.wait(1);
    let game = site.game.borrow();
    let left = game.pile.items().iter().flatten().map(|i| i.stack.item);
    let mut left: Vec<u16> = left.collect();
    left.sort_unstable();
    let mut expected = [DIAMOND_HELMET, GOLDEN_HELMET, IRON_SHOVEL];
    expected.sort_unstable();
    assert_eq!(left, expected);
    drop(game);

    // In creative mode, everything can be taken off.
    let mut site = Site::new();
    site.charm(0, 5, DIAMOND_HELMET, &[(BINDING_CURSE, 1)]);
    site.client.command("gamemode creative");
    site.client.wait(1);
    press(&mut site, 5, 0, 1);
    assert!(site.slot(5).is_empty());
}

#[test]
fn air_lasts_longer() {
    let mut site = Site::new();
    for dy in 1..=3 {
        for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            put(&site.game, site.beside(dx, dy, dz), block::GLASS);
        }
        put(&site.game, site.beside(0, dy, 0), block::WATER);
    }
    let used = |site: &mut Site| {
        site.client.wait(5);
        let air = |site: &Site| with(site, |p| p.body.air);
        let before = air(site);
        site.client.wait(120);
        before - air(site)
    };
    assert_eq!(used(&mut site), 120);
    site.charm(0, 5, DIAMOND_HELMET, &[(RESPIRATION, 3)]);
    let less = used(&mut site);
    assert!((28..=32).contains(&less), "{less}");
}

fn shots(site: &Site) -> Vec<Shot> {
    let game = site.game.borrow();
    game.shots.list().iter().flatten().copied().collect()
}

#[test]
fn bows_do_more() {
    const RELEASE: i32 = 6;
    let mut duel = Duel::new();
    duel.other
        .stand(above(duel.site.beside(0, 0, 4)), NORTH, 0.0);
    let shoot = |duel: &mut Duel| {
        duel.with(1, |p| (p.body.health, p.body.food) = (20.0, 17));
        duel.wait(12);
        duel.site.client.use_item(SOUTH, 0.0);
        duel.wait(5);
        duel.site.client.act(RELEASE, (0, 0, 0));
        duel.site.client.read();
        let shot = shots(&duel.site).into_iter().find(|shot| !shot.stuck);
        let [_, told] = duel.wait(8);
        let hurt = 20.0 - duel.with(1, |p| p.body.health);
        (shot.unwrap(), hurt, told)
    };
    let up = |told: &[Packet]| find(told, clientbound::SET_ENTITY_MOTION).is_some();
    duel.give(0, HAND, BOW);
    duel.give(0, 20, ARROW);
    let (shot, plain, told) = shoot(&mut duel);
    assert!(plain > 0.0 && up(&told) && shot.fire == 0);
    assert_eq!(duel.site.count(ARROW), 0);

    duel.give(0, 20, ARROW);
    duel.site
        .charm(0, HAND, BOW, &[(POWER, 5), (INFINITY, 1), (FLAME, 1)]);
    let (shot, more, _) = shoot(&mut duel);
    assert!(more >= plain + 1.0, "{plain} {more}");
    assert!(shot.fire > 0);
    let burns = duel.with(1, |p| p.body.fire);
    assert!((90..=100).contains(&burns), "{burns}");
    assert_eq!(duel.site.count(ARROW), 1);

    duel.site.charm(0, HAND, BOW, &[(PUNCH, 2)]);
    duel.wait(100);
    let (_, hurt, told) = shoot(&mut duel);
    let mut motion = find(&told, clientbound::SET_ENTITY_MOTION).unwrap();
    motion.varint();
    assert_eq!(motion.0[0] & 3, 2, "between one and two blocks per tick");
    assert!(close(hurt, plain), "{plain} {hurt}");
    assert_eq!(duel.site.count(ARROW), 0);
}

#[test]
fn spears_take_players_along() {
    const STAB: i32 = 8;
    let mut duel = Duel::new();
    let all = [(LUNGE, 3), (SHARPNESS, 1)];
    duel.site.charm(0, HAND, DIAMOND_SPEAR, &all);
    duel.other
        .stand(above(duel.site.beside(0, 0, 3)), NORTH, 0.0);
    duel.wait(60);
    duel.with(0, |p| (p.body.food, p.body.saturation) = (20, 0.0));
    duel.site.client.act(STAB, (0, 0, 0));
    let [own, _] = duel.wait(1);
    let hurt = 20.0 - duel.with(1, |p| p.body.health);
    assert!(close(hurt, 1.0 + 3.0 + 1.0), "{hurt}");
    assert!(find(&own, clientbound::SET_ENTITY_MOTION).is_some());
    duel.wait(20);
    assert_eq!(duel.with(0, |p| p.body.food), 17, "that is hard work");
    assert_eq!(duel.damage_of(0, HAND), 2);

    // Whoever is hungry can't.
    duel.with(0, |p| p.body.food = 6);
    duel.wait(60);
    duel.site.client.act(STAB, (0, 0, 0));
    let [own, _] = duel.wait(1);
    assert!(find(&own, clientbound::SET_ENTITY_MOTION).is_none());
}

/// The attributes that a client was told last.
fn attributes(packets: &[Packet]) -> BTreeMap<i32, f64> {
    let mut all = BTreeMap::new();
    for (_, contents) in (packets.iter()).filter(|p| p.0 == clientbound::UPDATE_ATTRIBUTES) {
        let mut p = Reader(contents);
        p.varint();
        for _ in 0..p.varint().unwrap() {
            all.insert(p.varint().unwrap(), p.f64().unwrap());
            for _ in 0..p.varint().unwrap() {
                let len = p.varint().unwrap();
                p.take(len as usize).unwrap();
                p.f64();
                p.varint();
            }
        }
        assert!(p.0.is_empty());
    }
    all
}

#[test]
fn clients_know_what_their_players_can_do() {
    let mut site = Site::new();
    site.client.wait(1);
    site.charm(0, HAND, IRON_PICKAXE, &[(EFFICIENCY, 3)]);
    site.charm(0, 5, IRON_HELMET, &[(AQUA_AFFINITY, 1)]);
    site.charm(0, 7, IRON_LEGGINGS, &[(SWIFT_SNEAK, 2)]);
    site.charm(0, 8, IRON_BOOTS, &[(DEPTH_STRIDER, 3), (SOUL_SPEED, 2)]);
    let all = attributes(&site.client.wait(1));
    let close = |kind, value: f64| {
        let told = all.get(&kind).copied().unwrap();
        assert!((told - value).abs() < 1e-6, "{kind}: {told}");
    };
    close(ATTRIBUTE_MINING_EFFICIENCY, 10.0);
    close(ATTRIBUTE_SUBMERGED_MINING_SPEED, 1.0);
    close(ATTRIBUTE_SNEAKING_SPEED, 0.6);
    close(ATTRIBUTE_WATER_MOVEMENT_EFFICIENCY, 1.0);
    close(ATTRIBUTE_MOVEMENT_EFFICIENCY, 0.0);
    assert!(attributes(&site.client.wait(5)).is_empty());

    // On soul sand, the boots make the player faster.
    for dz in -4..=4 {
        put(&site.game, site.beside(0, 0, dz), block::SOUL_SOIL);
    }
    let all = attributes(&site.client.wait(1));
    let pace = all[&ATTRIBUTE_MOVEMENT_SPEED];
    assert!((pace - 0.151).abs() < 1e-6, "{pace}");
    assert_eq!(all[&ATTRIBUTE_MOVEMENT_EFFICIENCY], 1.0);
    let mut souls = 0;
    for i in 0..40 {
        let way = f64::from(i % 20 - 10) * 0.2;
        let [x, y, z] = above(site.floor);
        site.client.stand([x, y, z + way], 0.0, 0.0);
        let told = site.client.wait(1);
        souls += told
            .iter()
            .filter(|p| p.0 == clientbound::LEVEL_PARTICLES)
            .count();
    }
    assert!((4..=10).contains(&souls), "{souls}");
    site.give(8, IRON_BOOTS, 1);
    let all = attributes(&site.client.wait(1));
    assert!((all[&ATTRIBUTE_MOVEMENT_SPEED] - 0.1).abs() < 1e-6);
    assert_eq!(all[&ATTRIBUTE_MOVEMENT_EFFICIENCY], 0.0);
}
