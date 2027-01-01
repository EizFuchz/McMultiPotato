//! Potions, and the brewing stands that make them.

mod common;

use common::{
    client::{Packet, Ram, TestClient},
    site::{At, Site, above, click, find, look, put},
};
use mc_core::{
    blocks::{Block, Property},
    bytes::{Put, Reader},
    generated::{
        ids::{
            block, effect,
            item::*,
            packet::play::{clientbound, serverbound},
            registry::*,
        },
        potions::POTIONS,
    },
    herds::Species,
    inventory::Stack,
    potions::brew,
};

const UP: i32 = 1;
const HAND: usize = 36;
const TOP: [f32; 3] = [0.5, 1.0, 0.5];

// Numbers of potions, as clients know them.
const WATER: u16 = 0;
const AWKWARD: u16 = 3;
const LEAPING: u16 = 8;
const SWIFTNESS: u16 = 13;
const LONG_SWIFTNESS: u16 = 14;
const SLOWNESS: u16 = 16;
const HEALING: u16 = 24;
const STRONG_HARMING: u16 = 27;
const LUCK: u16 = 39;

fn bottle(item: u16, potion: u16) -> Stack {
    let damage = potion + 1;
    Stack {
        damage,
        ..Stack::one(item)
    }
}

fn hold(site: &Site, slot: usize, stack: Stack) {
    let mut game = site.game.borrow_mut();
    let player = game.players[0].as_mut().unwrap();
    player.inventory.put(slot, stack);
}

fn open(site: &mut Site, at: At) -> i32 {
    site.client.click(at, UP, TOP);
    let packets = site.client.read();
    let mut screen = find(&packets, clientbound::OPEN_SCREEN).unwrap();
    let number = screen.varint().unwrap();
    assert_eq!(screen.varint(), Some(MENU_BREWING_STAND));
    number
}

fn shelf(site: &Site, slot: usize) -> Stack {
    let game = site.game.borrow();
    game.players[0].as_ref().unwrap().inventory.shelf(slot)
}

/// Moves something into the open brewing stand with the shift key held.
fn add(site: &mut Site, window: i32, stack: Stack) {
    hold(site, HAND, stack);
    let hotbar = 5 + 27;
    click(&mut site.client, [window, 0], (hotbar, 0, 1), &[], (0, 0));
    site.client.read();
}

fn level(site: &Site, kind: u8) -> (u8, u16) {
    let game = site.game.borrow();
    let effects = &game.players[0].as_ref().unwrap().effects;
    let found = effects.0.iter().find(|e| e.left > 0 && e.kind == kind);
    found.map_or((0, 0), |effect| (effect.level, effect.left))
}

fn events(packets: &[Packet]) -> Vec<(i32, i32)> {
    let events = packets.iter().filter(|p| p.0 == clientbound::LEVEL_EVENT);
    let read = |(_, contents): &Packet| {
        let mut p = Reader(contents);
        let event = p.i32().unwrap();
        p.i64().unwrap();
        (event, p.i32().unwrap())
    };
    events.map(read).collect()
}

#[test]
fn recipes_lead_to_every_potion() {
    let water = Stack::water_bottle();
    let awkward = brew(water, NETHER_WART).unwrap();
    assert_eq!(awkward, bottle(POTION, AWKWARD));
    let swift = brew(awkward, SUGAR).unwrap();
    assert_eq!(swift, bottle(POTION, SWIFTNESS));
    assert_eq!(brew(swift, REDSTONE), Some(bottle(POTION, LONG_SWIFTNESS)));
    let slow = brew(swift, FERMENTED_SPIDER_EYE).unwrap();
    assert_eq!(slow, bottle(POTION, SLOWNESS));
    let splash = brew(slow, GUNPOWDER).unwrap();
    assert_eq!(splash, bottle(SPLASH_POTION, SLOWNESS));
    let lingering = brew(splash, DRAGON_BREATH).unwrap();
    assert_eq!(lingering, bottle(LINGERING_POTION, SLOWNESS));
    assert_eq!(brew(lingering, GUNPOWDER), None);
    for (bottle, added) in [
        (water, SUGAR_CANE),
        (awkward, NETHER_WART),
        (Stack::one(POTION), NETHER_WART),
        (Stack::one(GLASS_BOTTLE), NETHER_WART),
        (self::bottle(TIPPED_ARROW, WATER), NETHER_WART),
        (self::bottle(POTION, LUCK), GUNPOWDER),
        (Stack::default(), NETHER_WART),
    ] {
        assert_eq!(brew(bottle, added), None, "{bottle:?} {added}");
    }

    // Everything but luck can be made out of water.
    let mut found = vec![water];
    let mut next = 0;
    while let Some(&from) = found.get(next) {
        for added in 1..2000 {
            if let Some(new) = brew(from, added)
                && !found.contains(&new)
            {
                found.push(new);
            }
        }
        next += 1;
    }
    assert_eq!(found.len(), 3 * (POTIONS.len() - 1));
}

#[test]
fn brewing_stands_brew() {
    let flash = Ram::new();
    let mut site = Site::on(&flash);
    let stand = site.beside(1, 1, 0);
    put(&site.game, stand, block::BREWING_STAND);
    let window = open(&mut site, stand);
    for _ in 0..3 {
        add(&mut site, window, Stack::water_bottle());
    }
    add(&mut site, window, Stack::water_bottle());
    assert_eq!(site.slot(HAND), Stack::water_bottle(), "it is full");
    add(&mut site, window, Stack::new(NETHER_WART.into(), 2));
    site.client.wait(5);
    let bottles = |site: &Site| {
        let state = look(&site.game, stand);
        block::BREWING_STAND - state
    };
    assert_eq!(bottles(&site), 0b111, "everyone sees the bottles");
    assert_eq!(shelf(&site, 3), Stack::new(NETHER_WART.into(), 2));
    // It only starts with blaze powder.
    add(&mut site, window, Stack::new(BLAZE_POWDER.into(), 2));
    assert_eq!(shelf(&site, 4), Stack::new(BLAZE_POWDER.into(), 2));
    let packets = site.client.wait(1);
    let mut told = [0; 4];
    for (_, contents) in packets
        .iter()
        .filter(|p| p.0 == clientbound::CONTAINER_SET_DATA)
    {
        let mut p = Reader(contents);
        assert_eq!(p.varint(), Some(window));
        let i = p.i16().unwrap() as usize;
        told[i] = p.i16().unwrap();
    }
    assert_eq!(told, [400, 19, 0, 0], "the other two are known already");
    assert_eq!(shelf(&site, 4).count, 1);

    // It goes on after closing it, and after a power cut.
    site.client.wait(150);
    site.client
        .write(serverbound::CONTAINER_CLOSE, |p| p.varint(window));
    site.client.wait(100);
    (0..200).for_each(|_| site.game.borrow_mut().tidy_up().unwrap());
    let mut site = Site::on(&flash);
    assert_eq!(bottles(&site), 0b111);
    let packets = site.client.wait(145);
    assert!(!events(&packets).contains(&(1035, 0)));
    let packets = site.client.wait(10);
    assert!(events(&packets).contains(&(1035, 0)), "it can be heard");
    let window = open(&mut site, stand);
    let awkward = bottle(POTION, AWKWARD);
    assert_eq!([0, 1, 2].map(|slot| shelf(&site, slot)), [awkward; 3]);
    assert_eq!(shelf(&site, 3), Stack::one(NETHER_WART));

    // Without anything to do, nothing is used up.
    site.client.wait(500);
    assert_eq!(shelf(&site, 3), Stack::one(NETHER_WART));
    click(&mut site.client, [window, 0], (3, 0, 1), &[], (0, 0));
    assert_eq!(site.count(NETHER_WART), 1);
    // Taking out what was added stops it.
    add(&mut site, window, Stack::new(SUGAR.into(), 1));
    site.client.wait(200);
    click(&mut site.client, [window, 0], (3, 0, 1), &[], (0, 0));
    site.client.wait(5);
    add(&mut site, window, Stack::new(RABBIT_FOOT.into(), 1));
    site.client.wait(300);
    assert_eq!(shelf(&site, 0), awkward);
    // A bottle that is taken out meanwhile stays as it was.
    click(&mut site.client, [window, 0], (1, 0, 1), &[], (0, 0));
    site.client.wait(1);
    assert_eq!(bottles(&site), 0b101);
    site.client.wait(110);
    let leaping = bottle(POTION, LEAPING);
    let left = [0, 1, 2, 3].map(|slot| shelf(&site, slot));
    let nothing = Stack::default();
    assert_eq!(left, [leaping, nothing, leaping, nothing]);
    assert_eq!(site.count(POTION), 1);
    // Dragon breath leaves its bottle.
    for potion in [0, 2] {
        click(&mut site.client, [window, 0], (potion, 0, 1), &[], (0, 0));
    }
    add(&mut site, window, bottle(SPLASH_POTION, HEALING));
    add(&mut site, window, Stack::one(DRAGON_BREATH));
    site.client.wait(402);
    assert_eq!(shelf(&site, 0), bottle(LINGERING_POTION, HEALING));
    assert_eq!(shelf(&site, 3), Stack::one(GLASS_BOTTLE));

    // What is in it falls out with it.
    site.client.command("gamemode creative");
    site.client.dig(stand);
    let game = site.game.borrow();
    let mut lies: Vec<_> = game.pile.items().iter().flatten().collect();
    lies.sort_by_key(|item| item.stack.item);
    let lies: Vec<_> = lies.iter().map(|item| item.stack).collect();
    let expected = [
        Stack::one(BLAZE_POWDER),
        Stack::one(GLASS_BOTTLE),
        bottle(LINGERING_POTION, HEALING),
    ];
    assert_eq!(lies.len(), 3, "{lies:?}");
    assert!(expected.iter().all(|stack| lies.contains(stack)));
}

#[test]
fn only_what_fits_goes_into_a_stand() {
    let mut site = Site::new();
    let stand = site.beside(1, 1, 0);
    put(&site.game, stand, block::BREWING_STAND);
    let window = open(&mut site, stand);
    let take = |site: &mut Site, stack: Stack, slot: i16| {
        // Puts it into the slot with the mouse.
        hold(site, HAND, stack);
        click(&mut site.client, [window, 0], (32, 0, 0), &[], (0, 0));
        click(&mut site.client, [window, 0], (slot, 0, 0), &[], (0, 0));
        let there = shelf(site, slot as usize);
        for slot in [-999, slot, -999] {
            click(&mut site.client, [window, 0], (slot, 0, 0), &[], (0, 0));
        }
        site.client.read();
        there
    };
    let glass = Stack::new(GLASS_BOTTLE.into(), 5);
    let cases = [
        (glass, 0, 1),
        (Stack::water_bottle(), 1, 1),
        (bottle(SPLASH_POTION, HEALING), 2, 1),
        (bottle(TIPPED_ARROW, HEALING), 0, 0),
        (Stack::new(SUGAR.into(), 9), 0, 0),
        (Stack::new(SUGAR.into(), 9), 3, 9),
        (Stack::new(GUNPOWDER.into(), 9), 3, 9),
        (Stack::new(BLAZE_POWDER.into(), 9), 3, 9),
        (Stack::new(BONE.into(), 9), 3, 0),
        (Stack::new(SUGAR.into(), 9), 4, 0),
    ];
    for (stack, slot, count) in cases {
        let there = take(&mut site, stack, slot);
        assert_eq!(there.count, count, "{stack:?} in {slot}");
        assert!(there.is_empty() || there.is_like(stack));
    }
}

#[test]
fn drinking_has_effects() {
    let mut site = Site::new();
    for (number, potion) in POTIONS.iter().enumerate() {
        {
            let mut game = site.game.borrow_mut();
            let player = game.players[0].as_mut().unwrap();
            player.effects.end(mc_core::items::ALL_EFFECTS);
            player.body.health = 14.0;
            player.body.food = 10;
        }
        hold(&site, HAND, bottle(POTION, number as u16));
        site.client.use_item(0.0, 0.0);
        site.client.wait(31);
        assert_eq!(site.slot(HAND).item, POTION, "not yet");
        site.client.wait(2);
        assert_eq!(site.slot(HAND), Stack::one(GLASS_BOTTLE));
        for given in potion.effects {
            let (level, left) = level(&site, given.kind);
            match given.kind {
                effect::INSTANT_HEALTH => {
                    let healed = 14.0 + 4.0 * f32::from(given.level);
                    assert_eq!(site.health().0, healed.min(20.0));
                }
                effect::INSTANT_DAMAGE => {
                    assert_eq!(site.health().0, 14.0 - 6.0 * f32::from(given.level));
                }
                _ => {
                    assert_eq!(level, given.level);
                    let passed = given.ticks - left;
                    assert!(passed <= 2, "{passed}");
                }
            }
        }
    }
    // One without anything in it.
    hold(&site, HAND, Stack::one(POTION));
    site.client.use_item(0.0, 0.0);
    site.client.wait(33);
    assert_eq!(site.slot(HAND), Stack::one(GLASS_BOTTLE));
}

#[test]
fn bottles_take_water_and_give_it_back() {
    let mut site = Site::new();
    let pool = site.beside(0, 0, 2);
    put(&site.game, pool, block::WATER);
    put(&site.game, site.beside(0, -1, 2), block::STONE);
    site.give(HAND, GLASS_BOTTLE, 3);
    let down = 42.0;
    site.client.use_item(0.0, down);
    site.client.read();
    assert_eq!(site.slot(HAND).count, 2);
    assert!((5..46).any(|slot| site.slot(slot) == Stack::water_bottle()));
    assert_eq!(look(&site.game, pool), block::WATER, "there is enough");
    site.client.use_item(0.0, -90.0);
    site.client.read();
    assert_eq!(site.slot(HAND).count, 2, "there is none in the sky");

    // A cauldron holds three bottles.
    let cauldron = site.beside(1, 1, 0);
    put(&site.game, cauldron, block::CAULDRON);
    let water = |site: &Site| {
        let state = look(&site.game, cauldron);
        let block = Block::of(state);
        let level = block.get(state, Property::Level);
        level.map_or(0, |level| level + 1)
    };
    for level in 1..=3 {
        hold(&site, HAND, Stack::water_bottle());
        site.client.click(cauldron, UP, TOP);
        site.client.read();
        assert_eq!(water(&site), level);
        assert_eq!(site.slot(HAND), Stack::one(GLASS_BOTTLE));
    }
    for level in (0..3).rev() {
        site.client.click(cauldron, UP, TOP);
        site.client.read();
        assert_eq!(water(&site), level);
        assert_eq!(site.slot(HAND), Stack::water_bottle());
        hold(&site, HAND, Stack::one(GLASS_BOTTLE));
    }
    assert_eq!(look(&site.game, cauldron), block::CAULDRON);
    hold(&site, HAND, bottle(POTION, HEALING));
    site.client.click(cauldron, UP, TOP);
    assert_eq!(water(&site), 0, "only water");

    // Water turns dirt into mud.
    let dirt = site.beside(-1, 0, 0);
    put(&site.game, dirt, block::DIRT);
    hold(&site, HAND, bottle(POTION, HEALING));
    site.client.click(dirt, UP, TOP);
    assert_eq!(look(&site.game, dirt), block::DIRT);
    hold(&site, HAND, Stack::water_bottle());
    site.client.click(dirt, UP, TOP);
    site.client.read();
    assert_eq!(look(&site.game, dirt), block::MUD);
    assert_eq!(site.slot(HAND), Stack::one(GLASS_BOTTLE));
}

#[test]
fn potions_splash() {
    let mut site = Site::new();
    let mut other = TestClient::on(&site.game, "Tester_2");
    other.join();
    other.command("gamemode survival");
    let floor = site.floor;
    other.stand(above(site.beside(0, 0, 3)), 0.0, 0.0);
    other.read();
    let left = |site: &Site, slot: usize| {
        let game = site.game.borrow();
        let effects = &game.players[slot].as_ref().unwrap().effects;
        let mut found = effects.0.iter().filter(|e| e.kind == effect::SPEED);
        found.next().map_or(0, |effect| effect.left)
    };
    // Straight down, right beside whoever throws it.
    hold(&site, HAND, bottle(SPLASH_POTION, SWIFTNESS));
    site.client.use_item(0.0, 90.0);
    let mut packets = Vec::new();
    for _ in 0..20 {
        packets.extend(site.client.wait(1));
        if left(&site, 0) > 0 {
            break;
        }
    }
    assert!(site.slot(HAND).is_empty());
    let shown = packets.iter().any(|(id, contents)| {
        *id == clientbound::ADD_ENTITY && {
            let mut p = Reader(contents);
            p.varint();
            p.take(16);
            p.varint() == Some(ENTITY_SPLASH_POTION)
        }
    });
    assert!(shown);
    let data = find(&packets, clientbound::SET_ENTITY_DATA).unwrap();
    let mut data = data;
    data.varint();
    // Which bottle it is: an item with one special thing, the potion.
    assert_eq!(data.take(3), Some(&[8, 7, 1][..]));
    assert_eq!(data.varint(), Some(SPLASH_POTION.into()));
    assert_eq!(data.take(2), Some(&[1, 0][..]));
    assert_eq!(data.varint(), Some(COMPONENT_POTION_CONTENTS));
    assert_eq!(data.0, [1, SWIFTNESS as u8, 0, 0, 0, 0xFF]);
    let colour = POTIONS[usize::from(SWIFTNESS)].colour;
    assert!(events(&packets).contains(&(2002, colour)));
    let (near, far) = (left(&site, 0), left(&site, 1));
    assert!((3400..=3600).contains(&near), "{near}");
    // About 2.3 of 4 blocks away.
    assert!((1000..2000).contains(&far), "{far}");

    // Nothing reaches further than 4 blocks.
    other.stand(above((floor.0, floor.1, floor.2 + 30)), 0.0, 0.0);
    site.client.stand(above(site.beside(0, 0, -4)), 0.0, 0.0);
    site.client.wait(5); // or else the bottle flies as fast as that
    hold(&site, HAND, bottle(SPLASH_POTION, STRONG_HARMING));
    let health = |site: &Site, slot: usize| {
        let game = site.game.borrow();
        game.players[slot].as_ref().unwrap().body.health
    };
    other.command("gamemode creative");
    site.client.use_item(0.0, 90.0);
    let packets = site.client.wait(20);
    assert!(
        (1.0..14.0).contains(&health(&site, 0)),
        "{}",
        health(&site, 0)
    );
    assert_eq!(health(&site, 1), 20.0);
    let colour = POTIONS[usize::from(STRONG_HARMING)].colour;
    assert!(events(&packets).contains(&(2007, colour)), "at once");
}

#[test]
fn healing_hurts_the_undead() {
    for (egg, species, potion, change) in [
        (ZOMBIE_SPAWN_EGG, Species::Zombie, HEALING, -1.0),
        (ZOMBIE_SPAWN_EGG, Species::Zombie, STRONG_HARMING, 0.0),
        (COW_SPAWN_EGG, Species::Cow, STRONG_HARMING, -1.0),
        (COW_SPAWN_EGG, Species::Cow, HEALING, 0.0),
    ] {
        let mut site = Site::new();
        site.client.command("gamemode creative");
        site.client.command("time set midnight");
        site.game.borrow_mut().mobs.monster_limit = 8;
        site.game.borrow_mut().mobs.limit = 8;
        let place = site.beside(3, 0, 0);
        site.give(HAND, egg, 1);
        site.client.stand(above(site.floor), 0.0, 0.0);
        site.client.click(place, UP, TOP);
        site.client.read();
        let find = |site: &Site| {
            let game = site.game.borrow();
            let mut mobs = game.mobs.list().iter().flatten().copied();
            mobs.find(|mob| mob.species == species)
        };
        let mob = find(&site).unwrap();
        let before = mob.health;
        let [x, y, z] = mob.motion.spot.exact();
        site.client.stand([x - 1.0, y, z], -90.0, 60.0);
        site.client.wait(5);
        hold(&site, HAND, bottle(SPLASH_POTION, potion));
        site.client.use_item(-90.0, 60.0);
        site.client.wait(12);
        let after = find(&site).map_or(0.0, |mob| mob.health);
        assert_eq!(
            (after - before).signum() * f32::from(u8::from(after != before)),
            change,
            "{species:?} {potion}: {before} {after}"
        );
    }
}

#[test]
fn animals_and_monsters_feel_potions() {
    let number = |kind: u8| {
        let is_it =
            |potion: &mc_core::potions::Potion| potion.effects.iter().any(|e| e.kind == kind);
        POTIONS.iter().position(is_it).unwrap() as u16
    };
    for (egg, kind, is_felt) in [
        (COW_SPAWN_EGG, effect::SLOWNESS, true),
        (COW_SPAWN_EGG, effect::POISON, true),
        (ZOMBIE_SPAWN_EGG, effect::POISON, false),
        (SPIDER_SPAWN_EGG, effect::POISON, false),
        (SPIDER_SPAWN_EGG, effect::INVISIBILITY, true),
        (ZOMBIE_SPAWN_EGG, effect::REGENERATION, false),
    ] {
        let mut site = Site::new();
        site.client.command("gamemode creative");
        site.client.command("time set midnight");
        site.game.borrow_mut().mobs.monster_limit = 1;
        site.game.borrow_mut().mobs.limit = 1;
        let place = site.beside(3, 0, 0);
        site.give(HAND, egg, 1);
        site.client.click(place, UP, TOP);
        site.client.read();
        let egg_of = |mob: &&mc_core::mobs::Mob| mob.species.egg() == egg;
        let mob = |site: &Site| {
            let game = site.game.borrow();
            *game.mobs.list().iter().flatten().find(egg_of).unwrap()
        };
        let [x, y, z] = mob(&site).motion.spot.exact();
        site.client.stand([x - 1.0, y, z], -90.0, 60.0);
        site.client.wait(5);
        hold(&site, HAND, bottle(SPLASH_POTION, number(kind)));
        site.client.use_item(-90.0, 60.0);
        let packets = site.client.wait(12);
        let feels = mob(&site).effects.level(kind) > 0;
        assert_eq!(feels, is_felt, "{egg} {kind}");
        if !is_felt {
            continue;
        }
        // Clients see swirls of the right colour, or not much at all.
        let colour = POTIONS[usize::from(number(kind))].colour.to_be_bytes();
        let id = mob(&site).id.into();
        let shown = packets.iter().any(|(packet, contents)| {
            let mut p = Reader(contents);
            *packet == clientbound::SET_ENTITY_DATA
                && p.varint() == Some(id)
                && p.take(2) == Some(&[0, 0][..])
                && p.u8()
                    == Some(if kind == effect::INVISIBILITY {
                        1 << 5
                    } else {
                        0
                    })
                && p.take(3) == Some(&[10, 17, 1][..])
                && p.varint() == Some(PARTICLE_ENTITY_EFFECT)
                && p.take(4) == Some(&colour[..])
        });
        assert!(shown, "{kind}");
        let health = mob(&site).health;
        let ticks = mob(&site).effects.0.iter().map(|e| e.left).max().unwrap();
        site.client.skip(u32::from(ticks));
        let after = mob(&site);
        assert_eq!(after.effects, Default::default(), "it is over");
        match kind {
            effect::POISON => assert!((0.1..=1.0).contains(&after.health), "but it never kills"),
            _ => assert_eq!(after.health, health),
        }
    }
}

#[test]
fn water_puts_out_fires() {
    let mut site = Site::new();
    site.client.command("gamemode creative");
    let at = site.beside(0, 0, 3);
    put(&site.game, at, block::NETHERRACK);
    site.give(HAND, FLINT_AND_STEEL, 1);
    site.client.click(at, UP, TOP);
    let fire = site.beside(0, 1, 3);
    assert_eq!(Block::of(look(&site.game, fire)).default, block::FIRE);
    let campfire = site.beside(1, 1, 2);
    put(&site.game, campfire, block::CAMPFIRE);
    site.game.borrow_mut().players[0]
        .as_mut()
        .unwrap()
        .body
        .fire = 100;
    hold(&site, HAND, bottle(SPLASH_POTION, WATER));
    // At the block below the fire.
    site.client.use_item(0.0, 45.0);
    site.client.wait(20);
    assert_eq!(look(&site.game, fire), block::AIR);
    let state = look(&site.game, campfire);
    let lit = Block::of(state).get(state, Property::Lit);
    assert_eq!(lit, Some(1), "it is out");
}

#[test]
fn bottles_remember_what_is_in_them() {
    let flash = Ram::new();
    let mut site = Site::on(&flash);
    site.client.command("gamemode creative");
    // A client in creative mode takes one from its list.
    site.client.write(serverbound::SET_CREATIVE_MODE_SLOT, |p| {
        p.i16(HAND as i16);
        p.varint(1);
        p.varint(POTION.into());
        p.put(&[1, 0]);
        p.varint(COMPONENT_POTION_CONTENTS);
        p.varint(5); // bytes
        p.bool(true);
        p.varint(HEALING.into());
        p.put(&[0; 3]);
    });
    let healing = bottle(POTION, HEALING);
    assert_eq!(site.slot(HAND), healing);
    let arrows = Stack {
        count: 12,
        ..bottle(TIPPED_ARROW, SLOWNESS)
    };
    hold(&site, HAND + 1, arrows);
    let barrel = site.beside(1, 1, 0);
    put(&site.game, barrel, block::BARREL);
    site.client.click(barrel, UP, TOP);
    let packets = site.client.read();
    let mut screen = find(&packets, clientbound::OPEN_SCREEN).unwrap();
    let window = screen.varint().unwrap();
    for _ in 0..2 {
        hold(&site, HAND, healing);
        click(&mut site.client, [window, 0], (54, 0, 1), &[], (0, 0));
    }
    hold(&site, HAND, healing);
    site.client
        .write(serverbound::CONTAINER_CLOSE, |p| p.varint(window));
    site.client.wait(5);
    let game = &site.game;
    (0..200).for_each(|_| game.borrow_mut().tidy_up().unwrap());

    let mut site = Site::on(&flash);
    assert_eq!(site.slot(HAND), healing);
    assert_eq!(site.slot(HAND + 1), arrows);
    site.client.click(barrel, UP, TOP);
    site.client.read();
    assert_eq!([0, 1].map(|slot| shelf(&site, slot)), [healing; 2]);
}
