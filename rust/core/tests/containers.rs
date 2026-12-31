//! Chests, barrels and furnaces.

mod common;

use common::{
    client::{Packet, Ram, TestClient},
    site::{At, Site, above, click, find, look, put, updates},
};
use mc_core::{
    blocks::{Block, Property},
    bytes::Put,
    containers::Kind,
    generated::ids::{
        block, item,
        packet::play::{clientbound, serverbound},
        registry::*,
    },
    inventory::Stack,
};

const UP: i32 = 1;

fn stack(item: u16, count: i32) -> Stack {
    Stack::new(item.into(), count)
}

/// Clicks on a block and returns the number and kind of the window that opens, and its title.
fn open(client: &mut TestClient, at: At) -> Option<(i32, i32, String)> {
    client.click(at, UP, [0.5, 1.0, 0.5]);
    screen(&client.read())
}

fn screen(packets: &[Packet]) -> Option<(i32, i32, String)> {
    let mut screen = find(packets, clientbound::OPEN_SCREEN)?;
    let (number, menu) = (screen.varint()?, screen.varint()?);
    // A compound with the text `translate`.
    assert_eq!(screen.take(4), Some(&[10, 8, 0, 9][..]));
    assert_eq!(screen.take(9), Some(&b"translate"[..]));
    let len = screen.u16()?;
    let title = std::str::from_utf8(screen.take(len.into())?).unwrap();
    assert_eq!(screen.0, [0]);
    Some((number, menu, title.to_owned()))
}

fn close(client: &mut TestClient, number: i32) -> Vec<Packet> {
    client.write(serverbound::CONTAINER_CLOSE, |p| p.varint(number));
    client.read()
}

/// How many players have a chest open, and which sounds there are.
fn lids(packets: &[Packet]) -> (Vec<(i64, u8)>, Vec<i32>) {
    let event = |(id, contents): &Packet| {
        let mut p = mc_core::bytes::Reader(contents);
        (*id == clientbound::BLOCK_EVENT).then(|| {
            let at = p.i64().unwrap();
            assert_eq!(p.u8(), Some(1));
            (at, p.u8().unwrap())
        })
    };
    let sound = |(id, contents): &Packet| {
        let mut p = mc_core::bytes::Reader(contents);
        (*id == clientbound::SOUND).then(|| p.varint().unwrap() - 1)
    };
    let events = packets.iter().filter_map(event).collect();
    (events, packets.iter().filter_map(sound).collect())
}

impl Site {
    /// Something to open next to the player.
    fn place(&self, at: At, state: u16) -> At {
        let at = self.beside(at.0, at.1, at.2);
        put(&self.game, at, state);
        at
    }

    /// What lies on the ground.
    fn lying(&self) -> Vec<Stack> {
        let game = self.game.borrow();
        let items = game.pile.items().iter().flatten();
        items.map(|item| item.stack).collect()
    }

    fn shelf(&self, slot: usize) -> Stack {
        let game = self.game.borrow();
        game.players[0].as_ref().unwrap().inventory.shelf(slot)
    }

    /// Moves something into the open window with the shift key held.
    fn move_in(&mut self, window: i32, slot: i16, item: u16, count: i32) {
        self.give(36, item, count);
        self.client.read();
        click(&mut self.client, [window, 0], (slot, 0, 1), &[], (0, 0));
        self.client.read();
    }
}

#[test]
fn two_players_share_a_chest() {
    let mut site = Site::new();
    let mut other = TestClient::enter(&site.game, "Tester_2");
    let chest = site.place((1, 1, 1), block::CHEST);
    other.stand(above(site.beside(2, 0, 0)), 0.0, 0.0);
    other.read();
    site.client.read();

    let (number, menu, title) = open(&mut site.client, chest).unwrap();
    assert_eq!((number, menu, &*title), (1, MENU_CHEST, "container.chest"));
    let (events, sounds) = lids(&other.read());
    assert_eq!((events[0].1, sounds), (1, vec![SOUND_CHEST_OPEN]));
    assert_eq!(open(&mut other, chest).unwrap().1, MENU_CHEST);
    let (events, sounds) = lids(&site.client.read());
    assert_eq!((events[0].1, sounds), (2, vec![]));

    // What one puts in, the other one sees and can take out.
    site.move_in(number, 27 + 27, item::DIAMOND, 5);
    assert_eq!(site.count(item::DIAMOND), 0);
    other.now += 50;
    let packets = other.read();
    assert_eq!(updates(&packets), [(1, 1, 0, item::DIAMOND, 5)]);
    click(&mut other, [1, 1], (0, 1, 0), &[], (0, 0)); // half of them
    site.client.now = other.now + 50;
    let packets = site.client.read();
    let last = *updates(&packets).last().unwrap();
    assert_eq!((last.2, last.3, last.4), (0, item::DIAMOND, 2));
    assert_eq!(site.shelf(0), stack(item::DIAMOND, 2));

    // Both take the same thing at the same time. Only one gets it.
    click(&mut site.client, [number, 1], (0, 0, 1), &[], (0, 0));
    click(&mut other, [1, 1], (0, 0, 1), &[], (0, 0));
    assert_eq!(site.count(item::DIAMOND), 2);
    close(&mut other, 1);
    let of_other = |site: &Site| {
        let game = site.game.borrow();
        let inventory = &game.players[1].as_ref().unwrap().inventory;
        (5..46)
            .map(|slot| u32::from(inventory.get(slot).count))
            .sum::<u32>()
    };
    assert_eq!(of_other(&site), 3, "what the mouse held comes back");
    let (events, sounds) = lids(&site.client.read());
    assert_eq!((events[0].1, sounds), (1, vec![]));
    let (events, sounds) = lids(&close(&mut site.client, number));
    assert_eq!((events[0].1, sounds), (0, vec![SOUND_CHEST_CLOSE]));

    // Leaving closes the lid too.
    open(&mut other, chest).unwrap();
    site.client.read();
    other.session.leave(&mut site.game.borrow_mut());
    assert_eq!(lids(&site.client.read()).0[0].1, 0);
}

#[test]
fn halves_of_a_double_chest_belong_together() {
    let flash = Ram::new();
    let mut site = Site::on(&flash);
    let (left, right) = (site.beside(-1, 1, 1), site.beside(-2, 1, 1));
    site.give(36, item::CHEST, 2);
    // Looking south, the front points north, to the player.
    for at in [left, right] {
        let floor = (at.0, at.1 - 1, at.2);
        site.client.click(floor, UP, [0.5, 1.0, 0.5]);
    }
    let kind = |at| Block::of(look(&site.game, at)).get(look(&site.game, at), Property::Chest);
    let halves = (kind(left), kind(right));
    assert!(matches!(halves, (Some(1), Some(2)) | (Some(2), Some(1))));
    let (upper, lower) = if halves.0 == Some(2) {
        (left, right)
    } else {
        (right, left)
    };

    let (number, menu, title) = open(&mut site.client, lower).unwrap();
    assert_eq!(
        (menu, &*title),
        (MENU_DOUBLE_CHEST, "container.chestDouble")
    );
    site.move_in(number, 54 + 27, item::GOLD_INGOT, 7);
    assert_eq!(site.shelf(0), stack(item::GOLD_INGOT, 7));
    // Picks up the last ones and puts them into the lower half.
    site.give(36, item::EMERALD, 9);
    click(&mut site.client, [number, 0], (54 + 27, 0, 0), &[], (0, 0));
    click(&mut site.client, [number, 0], (53, 0, 0), &[], (0, 0));
    assert_eq!(site.shelf(53), stack(item::EMERALD, 9));
    close(&mut site.client, number);

    // It is the same from the other side, and after a restart.
    site.client.session.leave(&mut site.game.borrow_mut());
    let mut site = Site::on(&flash);
    open(&mut site.client, upper).unwrap();
    assert_eq!(site.shelf(0), stack(item::GOLD_INGOT, 7));
    assert_eq!(site.shelf(53), stack(item::EMERALD, 9));

    // Breaking one half closes the window. Only its own contents fall out.
    site.client.command("gamemode creative");
    site.client.dig(lower);
    let packets = site.client.wait(2);
    assert!(find(&packets, clientbound::CONTAINER_CLOSE).is_some());
    assert_eq!(site.lying(), [stack(item::EMERALD, 9)]);
    let (_, menu, _) = open(&mut site.client, upper).unwrap();
    assert_eq!(menu, MENU_CHEST);
    assert_eq!(site.shelf(0), stack(item::GOLD_INGOT, 7));
    assert_eq!(site.shelf(26), Stack::default());

    // A new one in the same place is empty.
    put(&site.game, lower, block::CHEST);
    open(&mut site.client, lower).unwrap();
    assert!((0..27).all(|slot| site.shelf(slot).is_empty()));
}

#[test]
fn contents_survive_a_power_cut() {
    let flash = Ram::new();
    let mut site = Site::on(&flash);
    let barrel = site.place((1, 1, 0), block::BARREL);
    let mut pickaxe = stack(item::DIAMOND_PICKAXE, 1);
    pickaxe.damage = 321;
    let (number, menu, title) = open(&mut site.client, barrel).unwrap();
    assert_eq!((menu, &*title), (MENU_CHEST, "container.barrel"));
    let inventory = |site: &Site, act: &dyn Fn(&mut mc_core::inventory::Inventory)| {
        act(&mut site.game.borrow_mut().players[0]
            .as_mut()
            .unwrap()
            .inventory);
    };
    inventory(&site, &|i| i.put(36, pickaxe));
    click(&mut site.client, [number, 0], (54, 0, 1), &[], (0, 0));
    for slot in 1..27 {
        inventory(&site, &|i| i.put(36, stack(item::COBBLESTONE, 64)));
        click(&mut site.client, [number, 0], (54, 0, 1), &[], (0, 0));
        assert_eq!(site.shelf(slot), stack(item::COBBLESTONE, 64));
    }
    // Full.
    inventory(&site, &|i| i.put(36, stack(item::DIRT, 64)));
    click(&mut site.client, [number, 0], (54, 0, 1), &[], (0, 0));
    assert_eq!(site.count(item::DIRT), 64);
    close(&mut site.client, number);
    // The barrel only looks open, which is not worth storing.
    assert_eq!(look(&site.game, barrel), block::BARREL);

    // Now the power goes out while someone moves things. The chest and the player are stored at
    // the same moment, so nothing is lost or doubled.
    let count = |site: &Site| {
        let shelf = (0..27).map(|slot| site.shelf(slot));
        let shelf = shelf.filter(|stack| stack.item == item::COBBLESTONE);
        shelf.map(|stack| u32::from(stack.count)).sum::<u32>() + site.count(item::COBBLESTONE)
    };
    let mut site = Site::on(&flash);
    let (number, ..) = open(&mut site.client, barrel).unwrap();
    assert_eq!(site.shelf(0), pickaxe);
    let all = count(&site);
    for slot in 1..15 {
        click(&mut site.client, [number, 0], (slot, 0, 1), &[], (0, 0));
        let mut game = site.game.borrow_mut();
        (0..5).for_each(|_| game.tidy_up().unwrap());
    }
    let mut site = Site::on(&flash);
    open(&mut site.client, barrel).unwrap();
    assert_eq!(count(&site), all);
    let left = (0..27).filter(|&slot| !site.shelf(slot).is_empty());
    assert!((13..27).contains(&left.count()), "some were stored");
}

#[test]
fn furnaces_smelt() {
    let flash = Ram::new();
    let mut site = Site::on(&flash);
    let furnace = site.place((1, 1, 0), block::FURNACE);
    let lit = |site: &Site| {
        let state = look(&site.game, furnace);
        Block::of(state).get(state, Property::Lit) == Some(0)
    };
    let (number, menu, title) = open(&mut site.client, furnace).unwrap();
    assert_eq!((menu, &*title), (MENU_FURNACE, "container.furnace"));
    site.move_in(number, 30, item::RAW_IRON, 10);
    assert_eq!(site.shelf(0), stack(item::RAW_IRON, 10));
    assert!(!lit(&site));
    site.move_in(number, 30, item::COAL, 2);
    let packets = site.client.wait(1);
    assert!(lit(&site) && site.client.changes[&furnace] == look(&site.game, furnace));
    assert_eq!(site.shelf(1), stack(item::COAL, 1));
    let progress = |packets: &[Packet]| {
        let mut numbers = [0; 4];
        for (id, contents) in packets {
            let mut p = mc_core::bytes::Reader(contents);
            if *id == clientbound::CONTAINER_SET_DATA {
                assert_eq!(p.varint(), Some(number));
                let i = p.i16().unwrap() as usize;
                numbers[i] = p.i16().unwrap();
            }
        }
        numbers
    };
    assert_eq!(progress(&packets), [1600, 1600, 1, 0], "what is new");
    let packets = site.client.wait(198);
    let [burning, _, cooking, _] = progress(&packets);
    assert!((1400..1406).contains(&burning) && (194..200).contains(&cooking));
    assert!(packets.len() < 250, "not in every tick");
    assert!(site.shelf(2).is_empty());
    site.client.wait(1);
    assert_eq!(site.shelf(2), stack(item::IRON_INGOT, 1));

    // It goes on after closing it and after a power cut, but only while someone is near.
    close(&mut site.client, number);
    site.client.wait(100);
    let game = &site.game;
    (0..200).for_each(|_| game.borrow_mut().tidy_up().unwrap());
    let mut site = Site::on(&flash);
    assert!(lit(&site));
    let (x, y, z) = furnace;
    site.client
        .stand([f64::from(x + 200), f64::from(y), f64::from(z)], 0.0, 0.0);
    site.client.wait(500);
    site.client.stand(above(site.floor), 0.0, 0.0);
    site.client.wait(90);
    let (number, ..) = open(&mut site.client, furnace).unwrap();
    assert_eq!(site.shelf(2).count, 1);
    site.client.wait(10);
    assert_eq!(site.shelf(2).count, 2);
    // Taking out the ore stops it, but not the fire.
    click(&mut site.client, [number, 0], (0, 0, 1), &[], (0, 0));
    site.client.wait(300);
    assert!(lit(&site) && site.shelf(2).count == 2);
    site.client.wait(1000);
    assert!(!lit(&site));
    assert_eq!(site.shelf(1), stack(item::COAL, 1), "not without ore");
    site.move_in(number, 30, item::RAW_IRON, 8);
    site.client.wait(1600);
    assert!(lit(&site), "one more tick");
    site.client.wait(1);
    assert!(!lit(&site));
    assert_eq!(site.shelf(2).count, 10);
    assert_eq!(site.count(item::RAW_IRON), 8);

    // Breaking it lets everything fall out.
    site.move_in(number, 30, item::RAW_IRON, 8);
    site.client.command("gamemode creative");
    site.client.dig(furnace);
    let mut lying = site.lying();
    lying.sort_by_key(|stack| stack.count);
    assert_eq!(
        lying,
        [stack(item::RAW_IRON, 8), stack(item::IRON_INGOT, 10)]
    );
}

#[test]
fn other_furnaces_are_faster_but_picky() {
    let mut site = Site::new();
    let cases = [
        (block::BLAST_FURNACE, item::RAW_GOLD, item::GOLD_INGOT, true),
        (block::BLAST_FURNACE, item::BEEF, item::COOKED_BEEF, false),
        (block::SMOKER, item::BEEF, item::COOKED_BEEF, true),
        (block::SMOKER, item::RAW_GOLD, item::GOLD_INGOT, false),
        (block::FURNACE, item::BEEF, item::COOKED_BEEF, true),
    ];
    for (i, (state, input, output, works)) in cases.into_iter().enumerate() {
        let furnace = site.place((1, 1, 0), block::AIR);
        put(&site.game, furnace, state);
        assert_eq!(
            Kind::of(state).unwrap().result(input),
            works.then(|| (
                stack(output, 1),
                if output == item::GOLD_INGOT { 100 } else { 35 }
            ))
        );
        site.client.read();
        let (number, ..) = open(&mut site.client, furnace).unwrap();
        // By hand, everything can be put there.
        for (slot, item) in [(0, input), (1, item::LAVA_BUCKET)] {
            site.give(36, item, 1);
            click(&mut site.client, [number, 0], (30, 0, 0), &[], (0, 0));
            click(&mut site.client, [number, 0], (slot, 0, 0), &[], (0, 0));
        }
        let ticks = if state == block::FURNACE { 200 } else { 100 };
        site.client.wait(ticks - 1);
        assert!(site.shelf(2).is_empty());
        site.client.wait(1);
        assert_eq!(site.shelf(2).item, if works { output } else { 0 }, "{i}");
        let bucket = if works {
            item::BUCKET
        } else {
            item::LAVA_BUCKET
        };
        assert_eq!(site.shelf(1), stack(bucket, 1));
        site.client.command("gamemode creative");
        site.client.dig(furnace);
        site.client.command("gamemode survival");
        site.client.wait(1);
    }
}

#[test]
fn windows_open_and_close_when_they_should() {
    let mut site = Site::new();
    let chest = site.place((1, 1, 1), block::CHEST);
    let (number, ..) = open(&mut site.client, chest).unwrap();
    site.move_in(number, 54, item::DIRT, 3);
    // Clicks in a window that was replaced do nothing.
    let barrel = site.place((2, 1, 1), block::BARREL);
    let (new_number, ..) = open(&mut site.client, barrel).unwrap();
    assert_ne!(number, new_number);
    click(&mut site.client, [number, 0], (0, 0, 1), &[], (0, 0));
    assert_eq!(site.count(item::DIRT), 0);
    // Walking away closes it, and so does losing the block.
    site.client.stand(above(site.beside(12, 0, 0)), 0.0, 0.0);
    let packets = site.client.wait(1);
    let mut closed = find(&packets, clientbound::CONTAINER_CLOSE).unwrap();
    assert_eq!(closed.varint(), Some(new_number));
    site.client.stand(above(site.floor), 0.0, 0.0);
    let table = site.place((-1, 1, 1), block::CRAFTING_TABLE);
    open(&mut site.client, table).unwrap();
    put(&site.game, table, block::AIR);
    let packets = site.client.wait(1);
    assert!(find(&packets, clientbound::CONTAINER_CLOSE).is_some());

    // A block above keeps it closed, unless light gets through.
    let above_chest = site.place((1, 2, 1), block::STONE);
    assert_eq!(open(&mut site.client, chest), None);
    put(&site.game, above_chest, block::GLASS);
    open(&mut site.client, chest).unwrap();
    assert_eq!(site.shelf(0), stack(item::DIRT, 3));
    put(&site.game, above_chest, block::AIR);

    // Sneaking players build against it.
    site.give(36, item::STONE, 5);
    let sneak = |client: &mut TestClient, on: bool| {
        client.write(serverbound::PLAYER_INPUT, |p| {
            p.u8(if on { 0x20 } else { 0 })
        });
    };
    sneak(&mut site.client, true);
    assert_eq!(open(&mut site.client, chest), None);
    assert_eq!(look(&site.game, above_chest), block::STONE);
    sneak(&mut site.client, false);
    put(&site.game, above_chest, block::AIR);

    // Dying closes it too.
    open(&mut site.client, chest).unwrap();
    site.client.command("kill");
    let packets = site.client.read();
    assert!(find(&packets, clientbound::CONTAINER_CLOSE).is_some());
}

#[test]
fn everyone_has_their_own_ender_chest() {
    let flash = Ram::new();
    let mut site = Site::on(&flash);
    let mut other = TestClient::enter(&site.game, "Tester_2");
    let chest = site.place((1, 1, 1), block::ENDER_CHEST);
    other.stand(above(site.beside(2, 0, 0)), 0.0, 0.0);
    let (number, _, title) = open(&mut site.client, chest).unwrap();
    assert_eq!(title, "container.enderchest");
    site.move_in(number, 54, item::DIAMOND, 1);
    other.now = site.client.now + 50;
    open(&mut other, chest).unwrap();
    assert_eq!(updates(&other.read()), []);
    close(&mut site.client, number);
    // It is the same in every ender chest, also when this one is gone.
    site.client.command("gamemode creative");
    site.client.dig(chest);
    assert!(site.lying().is_empty());
    site.client.session.leave(&mut site.game.borrow_mut());
    let mut site = Site::on(&flash);
    let another = site.place((-2, 1, 0), block::ENDER_CHEST);
    open(&mut site.client, another).unwrap();
    assert_eq!(site.shelf(0), stack(item::DIAMOND, 1));
}

#[test]
fn copper_chests_keep_their_contents() {
    let mut site = Site::new();
    let chest = site.place((1, 1, 1), block::WEATHERED_COPPER_CHEST);
    let (number, ..) = open(&mut site.client, chest).unwrap();
    site.move_in(number, 54, item::DIAMOND, 1);
    let sounds = lids(&close(&mut site.client, number)).1;
    assert_eq!(sounds, [SOUND_COPPER_CHEST_WEATHERED_CLOSE]);
    site.give(36, item::IRON_AXE, 1);
    site.client.write(serverbound::PLAYER_INPUT, |p| p.u8(0x20));
    site.client.click(chest, UP, [0.5, 1.0, 0.5]);
    site.client.write(serverbound::PLAYER_INPUT, |p| p.u8(0));
    assert_eq!(look(&site.game, chest), block::EXPOSED_COPPER_CHEST);
    open(&mut site.client, chest).unwrap();
    assert_eq!(site.shelf(0), stack(item::DIAMOND, 1));
}
