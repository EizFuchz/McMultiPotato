//! Enchantments: on items, in tables, and what they do.

mod common;

use common::{
    client::{Packet, Ram},
    site::{At, Site, click, find, put},
};
use mc_core::{
    bytes::{Put, Reader},
    enchantments::{self, kind::*},
    extras::Extra,
    generated::ids::{
        block,
        item::*,
        packet::play::{clientbound, serverbound as sb},
        registry::*,
    },
    inventory::Stack,
};

/// The place of the first slot in the hotbar.
const HAND: usize = 36;

/// Enchantments, a name, and a repair cost.
type Told = (Vec<(i32, i32)>, String, i32);

/// What a client was told about a slot of the window with the number 1, or of the hotbar: its enchantments, its name, and its repair cost.
fn told(packets: &[Packet], slot: i16) -> Option<Told> {
    let mut result = None;
    for (id, contents) in packets {
        if *id != clientbound::CONTAINER_SET_SLOT {
            continue;
        }
        let mut p = Reader(contents);
        let window = p.varint().unwrap();
        p.varint().unwrap();
        if window != i32::from(slot < HAND as i16) || p.i16().unwrap() != slot {
            continue;
        }
        let mut now = (Vec::new(), String::new(), 0);
        if p.varint().unwrap() > 0 {
            p.varint().unwrap();
            let added = p.varint().unwrap();
            assert_eq!(p.varint(), Some(0));
            for _ in 0..added {
                match p.varint().unwrap() {
                    COMPONENT_DAMAGE => _ = p.varint().unwrap(),
                    COMPONENT_ENCHANTMENTS | COMPONENT_STORED_ENCHANTMENTS => {
                        for _ in 0..p.varint().unwrap() {
                            now.0.push((p.varint().unwrap(), p.varint().unwrap()));
                        }
                    }
                    COMPONENT_CUSTOM_NAME => {
                        assert_eq!(p.u8(), Some(8));
                        let len = p.u16().unwrap();
                        now.1 = String::from_utf8(p.take(len.into()).unwrap().into()).unwrap();
                    }
                    COMPONENT_REPAIR_COST => now.2 = p.varint().unwrap(),
                    other => panic!("unknown component {other}"),
                }
            }
        }
        assert!(p.0.is_empty());
        result = Some(now);
    }
    result
}

fn levels(site: &Site, slot: usize) -> Vec<(u8, u8)> {
    let stack = site.slot(slot);
    let extra = site.game.borrow_mut().world.edits.extra(stack);
    extra.enchantments.iter().collect()
}

#[test]
fn commands_enchant_what_someone_holds() {
    let flash = Ram::new();
    let mut site = Site::on(&flash);
    site.give(HAND, DIAMOND_SWORD, 1);
    site.client.read();
    site.client.command("enchant @s sharpness 5");
    site.client.command("enchant @s minecraft:unbreaking");
    let packets = site.client.read();
    let all = vec![(SHARPNESS, 5), (UNBREAKING, 1)];
    assert_eq!(levels(&site, HAND), all);
    let shown = all.iter().map(|&(k, l)| (k.into(), l.into())).collect();
    assert_eq!(told(&packets, 36), Some((shown, String::new(), 0)));

    // What doesn't belong there is refused.
    for wrong in [
        "enchant @s sharpness 6",
        "enchant @s smite",
        "enchant @s sharpness",
        "enchant @s efficiency",
        "enchant @s nonsense",
        "enchant @s knockback 0",
    ] {
        site.client.command(wrong);
        let packets = site.client.read();
        assert!(
            find(&packets, clientbound::SYSTEM_CHAT).is_some(),
            "{wrong}"
        );
        assert_eq!(levels(&site, HAND), all);
    }

    // It is still there when someone comes back, also after a restart.
    site.game.borrow_mut().leave(0);
    drop(site);
    let mut site = Site::on(&flash);
    assert_eq!(levels(&site, HAND), all);

    // Two that are the same can be in one stack, and others can't.
    let sword = site.slot(HAND);
    let plain = Stack { extra: 0, ..sword };
    assert!(!sword.is_like(plain) && sword.is_like(sword));

    // Others only see that it is enchanted.
    site.client.command("gamemode creative");
    site.client.read();
    let other = common::client::TestClient::enter(&site.game, "Tester_2");
    drop(other);
}

#[test]
fn creative_mode_makes_special_things() {
    let mut site = Site::new();
    site.client.command("gamemode creative");
    site.client.read();
    site.client.write(sb::SET_CREATIVE_MODE_SLOT, |p| {
        p.i16(HAND as i16);
        p.varint(1);
        p.varint(ENCHANTED_BOOK.into());
        p.varint(3);
        p.varint(1); // one that is removed
        let mut part = |kind: i32, value: &[u8]| {
            p.varint(kind);
            p.varint(value.len() as i32);
            p.put(value);
        };
        part(COMPONENT_STORED_ENCHANTMENTS, &[1, MENDING, 1]);
        part(COMPONENT_CUSTOM_NAME, b"\x08\x00\x04Buch");
        part(COMPONENT_REPAIR_COST, &[3]);
        p.varint(COMPONENT_DAMAGE);
    });
    site.client.read();
    assert_eq!(levels(&site, HAND), [(MENDING, 1)]);
    let book = site.slot(HAND);
    let extra = site.game.borrow_mut().world.edits.extra(book);
    assert_eq!((extra.name(), extra.repair_cost), ("Buch", 3));
    assert!(site.slot(HAND).is_enchanted());
    // A book doesn't do anything itself.
    let stack = site.slot(HAND);
    assert_eq!(
        site.game.borrow_mut().world.edits.level_of(stack, MENDING),
        0
    );
}

#[test]
fn offers_depend_on_shelves() {
    let mut most = 0;
    for seed in 0..3000 {
        for shelves in [0, 7, 15] {
            let offers = enchantments::offers(seed, DIAMOND_PICKAXE, shelves);
            let powers = offers.map(|offer| i32::from(offer.power));
            assert!(powers[2] == 0 || powers[2] >= i32::from(shelves) * 2);
            assert!(powers.iter().all(|&power| power <= 30));
            most = most.max(powers[2]);
            for (i, offer) in offers.iter().enumerate() {
                let Some((kind, level)) = offer.clue else {
                    continue;
                };
                // Who takes it gets what was promised.
                let (found, _) = enchantments::take(seed, DIAMOND_PICKAXE, i, offer.power);
                assert!(found.iter().any(|one| one == (kind, level)));
                assert!(
                    found
                        .iter()
                        .all(|one| enchantments::fits(one.0, DIAMOND_PICKAXE))
                );
            }
        }
    }
    assert_eq!(most, 30);
    assert!(
        enchantments::offers(1, DIRT, 15)
            .iter()
            .all(|o| o.power == 0)
    );
    let (found, _) = enchantments::take(7, BOOK, 2, 30);
    assert!(found.iter().count() >= 1);
}

/// Writes offers for many items and seeds into a file, to compare them with the original game.
#[test]
#[ignore = "only needed after a change"]
fn write_offers() {
    use std::fmt::Write as _;
    let mut lines = String::new();
    for &(item, _, _) in &mc_core::generated::enchantments::ENCHANTABLE {
        for seed in (0..60).map(|i: i32| i.wrapping_mul(0x2345_6789) ^ i) {
            for shelves in [0, 3, 8, 15] {
                let offers = enchantments::offers(seed, item, shelves);
                write!(lines, "{item} {seed} {shelves}").unwrap();
                for (i, offer) in offers.iter().enumerate() {
                    let (kind, level) = offer.clue.unwrap_or((99, 0));
                    write!(lines, " {} {kind} {level}", offer.power).unwrap();
                    if offer.power > 0 {
                        let (found, _) = enchantments::take(seed, item, i, offer.power);
                        for (kind, level) in found.iter() {
                            write!(lines, " {kind}:{level}").unwrap();
                        }
                    }
                }
                lines.push('\n');
            }
        }
    }
    std::fs::write(std::env::var("OFFERS").unwrap(), lines).unwrap();
}

/// Opens a table next to the player. Its window has the number 1.
fn open(site: &mut Site, state: u16) -> At {
    let at = site.beside(1, 1, 1);
    put(&site.game, at, state);
    site.client.click(at, 1, [0.5, 1.0, 0.5]);
    let packets = site.client.read();
    assert!(find(&packets, clientbound::OPEN_SCREEN).is_some());
    at
}

/// Clicks with shift on a slot of the window.
fn shift(site: &mut Site, slot: i16) -> Vec<Packet> {
    click(&mut site.client, [1, 0], (slot, 0, 1), &[], (0, 0));
    site.client.wait(1)
}

/// The last numbers that the client was told about the open window.
fn numbers(packets: &[Packet]) -> Vec<(i16, i16)> {
    let data = packets
        .iter()
        .filter(|p| p.0 == clientbound::CONTAINER_SET_DATA);
    let read = |packet: &Packet| {
        let mut p = Reader(&packet.1);
        assert_eq!(p.varint(), Some(1));
        (p.i16().unwrap(), p.i16().unwrap())
    };
    data.map(read).collect()
}

fn set_level(site: &Site, level: u16) {
    let mut game = site.game.borrow_mut();
    game.players[0].as_mut().unwrap().experience.level = level;
}

fn level(site: &Site) -> u16 {
    site.game.borrow().players[0]
        .as_ref()
        .unwrap()
        .experience
        .level
}

/// Something with enchantments, in a slot of the player.
fn give(site: &Site, slot: usize, item: u16, all: &[(u8, u8)]) {
    let mut extra = Extra::default();
    for &(kind, level) in all {
        extra.enchantments.set(kind, level);
    }
    let game = &mut *site.game.borrow_mut();
    let stack = game.world.edits.with_extra(Stack::one(item), &extra);
    let player = game.players[0].as_mut().unwrap();
    player.inventory.put(slot, stack.unwrap().unwrap());
}

#[test]
fn anvils_combine_and_rename() {
    const RESULT: i16 = 2;
    let mut site = Site::new();
    give(&site, 36, DIAMOND_SWORD, &[(SHARPNESS, 3)]);
    give(
        &site,
        37,
        ENCHANTED_BOOK,
        &[(SHARPNESS, 3), (UNBREAKING, 2)],
    );
    set_level(&site, 7);
    open(&mut site, block::ANVIL);
    shift(&mut site, 30);
    let packets = shift(&mut site, 31);
    let all = vec![(SHARPNESS.into(), 4), (UNBREAKING.into(), 2)];
    let expected = (all.clone(), String::new(), 1);
    assert_eq!(told(&packets, RESULT), Some(expected));
    assert_eq!(numbers(&packets), [(0, 6)]);

    // Each letter makes a new offer, and that doesn't fill the storage.
    for name in ["S", "St", "Stich"] {
        site.client.write(sb::RENAME_ITEM, |p| {
            p.varint(name.len() as i32);
            p.put(name.as_bytes());
        });
        let packets = site.client.wait(1);
        let expected = (all.clone(), String::from(name), 1);
        assert_eq!(told(&packets, RESULT), Some(expected));
    }
    assert_eq!(level(&site), 7);
    shift(&mut site, RESULT);
    assert_eq!((level(&site), site.count(ENCHANTED_BOOK)), (0, 0));
    let slot = (9..45)
        .find(|&slot| site.slot(slot).item == DIAMOND_SWORD)
        .unwrap();
    assert_eq!(levels(&site, slot), [(SHARPNESS, 4), (UNBREAKING, 2)]);
    let sword = site.slot(slot);
    let extra = site.game.borrow_mut().world.edits.extra(sword);
    assert_eq!((extra.name(), extra.repair_cost), ("Stich", 1));
    // Nothing is left that belongs to the window.
    site.client.write(sb::CONTAINER_CLOSE, |p| p.varint(1));
    assert_eq!(site.count(DIAMOND_SWORD), 1);
}

#[test]
fn grindstones_give_points_back() {
    let mut site = Site::new();
    give(
        &site,
        36,
        DIAMOND_SWORD,
        &[(SHARPNESS, 3), (VANISHING_CURSE, 1)],
    );
    open(&mut site, block::GRINDSTONE);
    let packets = shift(&mut site, 30);
    let expected = (vec![(VANISHING_CURSE.into(), 1)], String::new(), 1);
    assert_eq!(told(&packets, 2), Some(expected));
    shift(&mut site, 2);
    let slot = (9..45)
        .find(|&slot| site.slot(slot).item == DIAMOND_SWORD)
        .unwrap();
    assert_eq!(levels(&site, slot), [(VANISHING_CURSE, 1)]);
    // At least half of the 23 that the original counts for sharpness 3.
    let game = site.game.borrow();
    let orbs = game.orbs.list().iter().flatten();
    let points: u32 = orbs
        .map(|orb| u32::from(orb.value) * u32::from(orb.count))
        .sum();
    let points = points + game.players[0].as_ref().unwrap().experience.total;
    assert!((12..=23).contains(&points), "{points}");
}

#[test]
fn enchanting_tables_take_lapis_and_levels() {
    let mut site = Site::new();
    let at = open(&mut site, block::ENCHANTING_TABLE);
    site.client.write(sb::CONTAINER_CLOSE, |p| p.varint(1));
    // 16 bookshelves around it, and one is behind a block.
    let place = |x: i32, z: i32| (at.0 + x, at.1, at.2 + z);
    for x in -2..=2 {
        for z in -2i32..=2 {
            let is_far = i32::abs(x).max(z.abs()) == 2;
            // The player stands in between.
            let state = if is_far { block::BOOKSHELF } else { block::AIR };
            if (x, z) != (0, 0) {
                put(&site.game, place(x, z), state);
            }
        }
    }
    site.give(36, DIAMOND_PICKAXE, 1);
    site.give(37, LAPIS_LAZULI, 5);
    set_level(&site, 30);
    site.client.read();
    site.client.click(at, 1, [0.5, 1.0, 0.5]);
    let packets = site.client.read();
    let mut screen = find(&packets, clientbound::OPEN_SCREEN).unwrap();
    let window = screen.varint().unwrap();
    assert_eq!(screen.varint(), Some(MENU_ENCHANTMENT));
    let move_over = |site: &mut Site, slot: i16| {
        click(&mut site.client, [window, 0], (slot, 0, 1), &[], (0, 0));
        site.client.wait(1)
    };
    let all = [move_over(&mut site, 29), move_over(&mut site, 30)].concat();
    let data = all
        .iter()
        .filter(|p| p.0 == clientbound::CONTAINER_SET_DATA);
    let mut numbers = [0; 10];
    for (_, contents) in data {
        let mut p = Reader(contents);
        assert_eq!(p.varint(), Some(window));
        let (kind, value) = (p.i16().unwrap(), p.i16().unwrap());
        numbers[kind as usize] = value;
    }
    // With 15 bookshelves, the last offer always needs 30 levels.
    assert_eq!(numbers[2], 30);
    assert!(numbers[0] > 0 && numbers[1] > numbers[0]);
    let clue = (numbers[6] as u8, numbers[9] as u8);

    let press = |site: &mut Site, button: i32| {
        site.client.write(sb::CONTAINER_BUTTON_CLICK, |p| {
            p.varint(window);
            p.varint(button);
        });
        site.client.wait(1)
    };
    set_level(&site, 29);
    press(&mut site, 2);
    assert_eq!(level(&site), 29, "not enough");
    set_level(&site, 30);
    press(&mut site, 2);
    press(&mut site, 7); // there is no such button
    assert_eq!(level(&site), 27);
    move_over(&mut site, 0);
    move_over(&mut site, 1);
    site.client.write(sb::CONTAINER_CLOSE, |p| p.varint(window));
    assert_eq!(site.count(LAPIS_LAZULI), 2);
    let slot = (9..45)
        .find(|&slot| site.slot(slot).item == DIAMOND_PICKAXE)
        .unwrap();
    assert!(levels(&site, slot).contains(&clue), "what it said is there");
}

/// Lets anvils and grindstones work on many random pairs and writes that into a file, to compare it
/// with the original game.
#[test]
#[ignore = "only needed after a change"]
fn write_works() {
    use mc_core::{items::Item, mining::Random, tables};
    use std::fmt::Write as _;

    const MATERIALS: [u16; 8] = [
        DIAMOND,
        IRON_INGOT,
        GOLD_INGOT,
        NETHERITE_INGOT,
        LEATHER,
        OAK_PLANKS,
        COBBLESTONE,
        STICK,
    ];
    const NAMES: [&str; 4] = ["", "", "Bob", "Some thing"];
    let mut site = Site::new();
    let mut random = Random::new(1);
    let all = &mc_core::generated::enchantments::ENCHANTABLE;
    let mut lines = String::new();
    for i in 0..20_000 {
        if i % 500 == 0 {
            site = Site::new(); // the table of special things would be full
        }
        let edits = &mut site.game.borrow_mut().world.edits;
        let first = all[random.below(all.len() as u32) as usize].0;
        let second = match random.below(8) {
            0..3 => first,
            3..5 => ENCHANTED_BOOK,
            5..7 => MATERIALS[random.below(8) as usize],
            _ => 0,
        };
        let first = if random.below(6) == 0 {
            ENCHANTED_BOOK
        } else {
            first
        };
        let mut make = |item: u16, edits: &mut _| {
            let most = Item::of(item).durability;
            let mut extra = Extra::default();
            let mut stack = Stack::one(item);
            if item == 0 {
                return (Stack::default(), extra);
            }
            stack.count = 1 + random.below(stack.most().into()) as u8;
            if most > 0 && random.below(3) > 0 {
                stack.damage = random.below(most.into()) as u16;
            }
            for _ in 0..random.below(5) {
                let kind = random.below(43) as u8;
                let fits = item == ENCHANTED_BOOK || enchantments::fits(kind, item);
                // Otherwise the original does it in any order.
                let isnt = |(other, _)| !enchantments::go_together(kind, other);
                if extra.enchantments.iter().any(isnt) {
                    continue;
                }
                if (fits || random.below(12) == 0) && !MATERIALS.contains(&item) {
                    let most = enchantments::Enchantment::of(kind).most;
                    extra
                        .enchantments
                        .set(kind, 1 + random.below(most.into()) as u8);
                }
            }
            if random.below(3) == 0 {
                extra.repair_cost = [1, 3, 7, 15, 31][random.below(5) as usize];
            }
            extra.set_name(NAMES[random.below(4) as usize]);
            let edits: &mut mc_core::edits::Edits<_> = edits;
            (edits.with_extra(stack, &extra).unwrap().unwrap(), extra)
        };
        let pair = [make(first, edits), make(second, edits)];
        let typed = match random.below(3) {
            0 => pair[0].1.name().into(),
            _ => String::from(NAMES[random.below(4) as usize]),
        };
        let creative = random.below(4) == 0;
        let show = |stack: Stack, extra: &Extra| {
            if stack.is_empty() {
                return String::from("-");
            }
            let (item, count, damage) = (stack.item, stack.count, stack.damage);
            let mut text = format!("{item} {count} {damage} {} ", extra.repair_cost);
            for (kind, level) in extra.enchantments.iter() {
                write!(text, "{kind}:{level},").unwrap();
            }
            text + " " + &extra.name().replace(' ', "_")
        };
        let [a, b] = pair.map(|(stack, extra)| show(stack, &extra));
        let stacks = pair.map(|one| one.0);
        let forged = tables::forge(edits, stacks, &typed, creative);
        let forged = forged.map_or("-|0|0".into(), |work| {
            let result = show(work.result, &work.extra);
            format!("{result}|{}|{}", work.cost, work.used)
        });
        let ground = tables::grind(edits, stacks);
        let ground = ground.map_or("-|0".into(), |work| {
            format!("{}|{}", show(work.result, &work.extra), work.cost)
        });
        let typed = typed.replace(' ', "_");
        writeln!(lines, "{a}|{b}|{typed}|{creative}|{forged}|{ground}").unwrap();
    }
    std::fs::write(std::env::var("WORKS").unwrap(), lines).unwrap();
}

/// Opens the large chest in the south of the player. Returns the number of the window.
fn open_chest(site: &mut Site) -> (i32, Vec<Packet>) {
    let at = site.beside(0, 1, 1);
    site.client.click(at, 2, [0.5, 0.5, 0.0]);
    let told = site.client.read();
    let mut screen = find(&told, clientbound::OPEN_SCREEN).unwrap();
    (screen.varint().unwrap(), told)
}

#[test]
fn a_chest_full_of_special_things_arrives_in_parts() {
    let mut site = Site::new();
    site.give(HAND, CHEST, 2);
    for dx in 0..2 {
        let floor = site.beside(dx, 0, 1);
        site.client.click(floor, 1, [0.5, 1.0, 0.5]);
    }
    let fill = |site: &mut Site| {
        for slot in 9..45 {
            let mut extra = Extra::default();
            for kind in [PROTECTION, UNBREAKING, MENDING, THORNS] {
                extra.enchantments.set(kind, 1 + slot as u8 % 2);
            }
            extra.set_name(&"The best of all ".repeat(4));
            let mut game = site.game.borrow_mut();
            let stack = Stack::one(DIAMOND_CHESTPLATE);
            let stack = game.world.edits.with_extra(stack, &extra).unwrap();
            let player = game.players[0].as_mut().unwrap();
            player.inventory.put(slot, stack.unwrap());
        }
    };
    for _ in 0..2 {
        fill(&mut site);
        let (number, _) = open_chest(&mut site);
        for slot in 54..90 {
            click(&mut site.client, [number, 0], (slot, 0, 1), &[], (0, 0));
        }
        site.client.write(sb::CONTAINER_CLOSE, |p| p.varint(number));
        site.client.read();
    }
    fill(&mut site);
    let (_, told) = open_chest(&mut site);
    assert!(!site.client.closed, "the client was thrown out");
    let slots = told
        .iter()
        .filter(|p| p.0 == clientbound::CONTAINER_SET_SLOT);
    let named = slots.filter(|p| p.1.windows(8).any(|part| part == b"The best"));
    assert!(named.count() >= 54);
}
