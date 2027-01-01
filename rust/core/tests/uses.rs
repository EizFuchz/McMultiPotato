//! What a click does to blocks that are not doors or chests.

mod common;

use common::{
    client::{Packet, Ram, SharedGame, TestClient, start},
    site::{At, FINISH, Site, above, find, look, put},
};
use mc_core::{
    blocks::{Block, Direction, Property},
    bytes::{Put, Reader},
    generated::feats::{HUSBANDRY_MAKE_A_SIGN_GLOW, HUSBANDRY_WAX_OFF, HUSBANDRY_WAX_ON},
    generated::ids::{
        block, item,
        packet::play::{clientbound, serverbound},
        registry::*,
    },
};

const DOWN: i32 = 0;
const UP: i32 = 1;
const NORTH: i32 = 2;
const WEST: i32 = 4;
const HAND: usize = 36;
const MIDDLE: [f32; 3] = [0.5; 3];

fn value(state: u16, property: Property) -> u8 {
    Block::of(state).get(state, property).unwrap()
}

fn is_lit(state: u16) -> bool {
    value(state, Property::Lit) == 0
}

/// How many of an item lie around.
fn lying(game: &SharedGame, item: u16) -> u32 {
    let game = game.borrow();
    let stacks = game.pile.items().iter().flatten().map(|loose| loose.stack);
    let stacks = stacks.filter(|stack| stack.item == item);
    stacks.map(|stack| u32::from(stack.count)).sum()
}

/// The sounds in these packets, with volume and pitch.
fn sounds(packets: &[Packet]) -> Vec<(i32, f32, f32)> {
    let sounds = packets.iter().filter(|p| p.0 == clientbound::SOUND);
    let read = |(_, contents): &Packet| {
        let mut p = Reader(contents);
        let sound = p.varint().unwrap() - 1;
        p.varint().unwrap();
        p.take(12).unwrap();
        (sound, p.f32().unwrap(), p.f32().unwrap())
    };
    sounds.map(read).collect()
}

/// The events in these packets that clients know by a number.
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

fn set_food(site: &Site, food: u8) {
    site.game.borrow_mut().players[0]
        .as_mut()
        .unwrap()
        .body
        .food = food;
}

/// A second player next to the first one, who hears what they do.
fn listener(site: &Site) -> TestClient {
    let mut other = TestClient::enter(&site.game, "Tester_2");
    other.stand(above(site.beside(0, 0, 3)), 180.0, 0.0);
    other.read();
    other
}

#[test]
fn cakes_are_shared() {
    let mut site = Site::new();
    let at = site.beside(1, 1, 0);
    put(&site.game, at, block::CAKE);
    site.client.click(at, UP, MIDDLE);
    assert_eq!(look(&site.game, at), block::CAKE, "not hungry");
    set_food(&site, 4);
    for bites in 1..7 {
        site.client.click(at, UP, MIDDLE);
        assert_eq!(value(look(&site.game, at), Property::Bites), bites);
        assert_eq!(site.health().1, 4 + 2 * bites);
    }
    site.client.click(at, UP, MIDDLE);
    assert_eq!(look(&site.game, at), block::AIR);

    // A cake with a bite has no space for a candle.
    put(&site.game, at, block::CAKE + 1);
    site.give(HAND, item::RED_CANDLE, 2);
    set_food(&site, 20);
    site.client.click(at, NORTH, MIDDLE);
    assert_eq!(look(&site.game, at), block::CAKE + 1);
    put(&site.game, at, block::CAKE);
    site.client.click(at, NORTH, MIDDLE);
    let cake = look(&site.game, at);
    assert_eq!(cake, block::RED_CANDLE_CAKE);
    let heard = sounds(&site.client.read());
    assert!(heard.contains(&(SOUND_CAKE_ADD_CANDLE, 1.0, 1.0)));

    site.give(HAND, item::FLINT_AND_STEEL, 1);
    site.client.click(at, NORTH, MIDDLE);
    assert!(is_lit(look(&site.game, at)));
    assert_eq!(site.slot(HAND).damage, 1);
    site.give(HAND, 0, 0);
    site.client.click(at, NORTH, [0.5, 0.2, 0.0]);
    assert!(is_lit(look(&site.game, at)), "that was the cake");
    site.client.click(at, NORTH, [0.5, 0.7, 0.4]);
    assert_eq!(look(&site.game, at), cake);
    set_food(&site, 10);
    site.client.click(at, NORTH, [0.5, 0.2, 0.0]);
    assert_eq!(look(&site.game, at), block::CAKE + 1);
    assert_eq!(lying(&site.game, item::RED_CANDLE), 1);
}

#[test]
fn candles_burn_until_someone_puts_them_out() {
    let mut site = Site::new();
    let at = site.beside(1, 1, 0);
    site.give(HAND, item::CANDLE, 2);
    site.client.click(site.beside(1, 0, 0), UP, [0.5, 1.0, 0.5]);
    site.client.click(at, UP, MIDDLE);
    let candles = look(&site.game, at);
    assert_eq!(value(candles, Property::Amount), 1, "two of them");
    site.give(HAND, item::FIRE_CHARGE, 2);
    site.client.click(at, UP, MIDDLE);
    site.client.click(at, UP, MIDDLE);
    assert!(is_lit(look(&site.game, at)));
    assert_eq!(site.count(item::FIRE_CHARGE), 1, "they burn already");
    site.give(HAND, 0, 0);
    site.client.click(at, UP, MIDDLE);
    assert_eq!(look(&site.game, at), candles);

    // Water puts them out too, and then they can't burn.
    site.give(HAND, item::FLINT_AND_STEEL, 1);
    site.client.click(at, UP, MIDDLE);
    site.give(HAND, item::WATER_BUCKET, 1);
    site.client.click(at, UP, MIDDLE);
    let wet = Block::of(candles).with(candles, Property::Waterlogged, 0);
    assert_eq!(look(&site.game, at), wet);
    assert_eq!(site.slot(HAND).item, item::BUCKET);
    site.give(HAND, item::FLINT_AND_STEEL, 1);
    site.client.click(at, UP, MIDDLE);
    assert_eq!(look(&site.game, at), wet);
}

#[test]
fn pots_hold_a_plant() {
    let mut site = Site::new();
    let at = site.beside(1, 1, 0);
    put(&site.game, at, block::FLOWER_POT);
    site.give(HAND, item::STONE, 1);
    site.client.click(at, UP, MIDDLE);
    assert_eq!(look(&site.game, site.beside(1, 2, 0)), block::AIR);
    site.give(HAND, item::CACTUS, 2);
    for _ in 0..2 {
        site.client.click(at, UP, MIDDLE);
        assert_eq!(look(&site.game, at), block::POTTED_CACTUS);
        assert_eq!(site.count(item::CACTUS), 1);
    }
    site.give(HAND, item::STONE, 1);
    site.client.click(at, UP, MIDDLE);
    assert_eq!(look(&site.game, at), block::FLOWER_POT);
    assert_eq!(site.count(item::CACTUS), 1, "it is in the inventory");
}

#[test]
fn shears_carve_pumpkins() {
    let mut site = Site::new();
    let at = site.beside(1, 1, 0);
    for (face, facing) in [(WEST, Direction::West), (UP, Direction::North)] {
        put(&site.game, at, block::PUMPKIN);
        site.give(HAND, item::SHEARS, 1);
        site.client.click(at, face, MIDDLE);
        let state = look(&site.game, at);
        assert_eq!(Block::of(state).default, block::CARVED_PUMPKIN);
        assert_eq!(Block::of(state).facing(state), Some(facing));
        assert_eq!(site.slot(HAND).damage, 1);
    }
    assert_eq!(lying(&site.game, item::PUMPKIN_SEEDS), 8);
}

#[test]
fn bells_ring_when_they_are_hit() {
    let mut site = Site::new();
    let mut other = listener(&site);
    let at = site.beside(1, 1, 0);
    let bell = Block::of(block::BELL);
    let standing = bell.with_facing(bell.with(block::BELL, Property::Bell, 0), Direction::North);
    put(&site.game, at, standing);
    let mut rings = |state, face, height| {
        put(&site.game, at, state);
        site.client.click(at, face, [0.5, height, 0.5]);
        let packets = other.read();
        let event = find(&packets, clientbound::BLOCK_EVENT).map(|mut p| {
            p.i64().unwrap();
            assert_eq!((p.u8(), p.u8()), (Some(1), Some(face as u8)));
            assert_eq!(p.varint(), Some(Block::index(block::BELL) as i32));
        });
        let heard = sounds(&packets).contains(&(SOUND_BELL_USE, 2.0, 1.0));
        assert_eq!(event.is_some(), heard);
        heard
    };
    assert!(rings(standing, NORTH, 0.5));
    assert!(!rings(standing, NORTH, 0.9), "too high");
    assert!(!rings(standing, WEST, 0.5), "that is the frame");
    assert!(!rings(standing, UP, 0.5));
    let hanging = bell.with(standing, Property::Bell, 1);
    assert!(rings(hanging, NORTH, 0.5) && rings(hanging, WEST, 0.5));
    let at_wall = bell.with(standing, Property::Bell, 2);
    assert!(rings(at_wall, WEST, 0.5) && !rings(at_wall, NORTH, 0.5));
}

#[test]
fn note_blocks_play() {
    let mut site = Site::new();
    let at = site.beside(1, 1, 0);
    site.give(HAND, item::NOTE_BLOCK, 1);
    site.client.click(site.beside(1, 0, 0), UP, [0.5, 1.0, 0.5]);
    let note = |site: &Site| value(look(&site.game, at), Property::Note);
    site.client.read();
    site.client.click(at, UP, MIDDLE);
    assert_eq!(note(&site), 1);
    let heard = sounds(&site.client.read());
    let &[(sound, volume, pitch)] = &heard[..] else {
        panic!("{heard:?}");
    };
    assert_eq!(
        (sound, volume),
        (SOUND_NOTE_BLOCK_BASEDRUM, 3.0),
        "on stone"
    );
    assert!((pitch - 0.5 * 2f32.powf(1.0 / 12.0)).abs() < 1e-4);

    // Hitting it plays the same note again.
    site.client.dig(at);
    assert_eq!(sounds(&site.client.read()), heard);
    assert_eq!(note(&site), 1);
    for _ in 0..24 {
        site.client.click(at, UP, MIDDLE);
    }
    assert_eq!(note(&site), 0, "after 25 notes it starts again");
    let last = sounds(&site.client.read());
    assert!(
        (last[22].2 - 2.0).abs() < 1e-3,
        "the highest one is two octaves higher"
    );

    // Something on top silences it, except for a head.
    put(&site.game, site.beside(1, 2, 0), block::STONE);
    site.client.click(at, NORTH, MIDDLE);
    assert_eq!(sounds(&site.client.read()), []);
    assert_eq!(note(&site), 1);
    put(&site.game, site.beside(1, 2, 0), block::AIR);
    site.give(HAND, item::ZOMBIE_HEAD, 1);
    site.client.click(at, UP, [0.5, 1.0, 0.5]);
    assert_eq!(
        Block::of(look(&site.game, site.beside(1, 2, 0))).default,
        block::ZOMBIE_HEAD
    );
    site.give(HAND, 0, 0);
    site.client.read();
    site.client.click(at, NORTH, MIDDLE);
    let heard = sounds(&site.client.read());
    assert_eq!(heard, [(SOUND_NOTE_BLOCK_IMITATE_ZOMBIE, 3.0, 1.0)]);
}

#[test]
fn composters_make_bone_meal() {
    let flash = Ram::new();
    let mut site = Site::on(&flash);
    let at = site.beside(1, 1, 0);
    let level = |site: &Site| value(look(&site.game, at), Property::Level);
    put(&site.game, at, block::COMPOSTER);
    site.give(HAND, item::STONE, 1);
    site.client.click(at, NORTH, MIDDLE);
    assert_eq!(look(&site.game, site.beside(1, 1, -1)), block::STONE);
    site.give(HAND, item::WHEAT_SEEDS, 64);
    site.client.click(at, UP, MIDDLE);
    assert_eq!(level(&site), 1, "the first one always counts");
    let mut used = 1;
    while level(&site) < 7 {
        site.client.read();
        let old = level(&site);
        site.client.click(at, UP, MIDDLE);
        used += 1;
        let rises = i32::from(level(&site) - old);
        assert_eq!(events(&site.client.read()), [(1500, rises)]);
    }
    assert!((7..60).contains(&used), "{used} seeds");
    assert_eq!(site.count(item::WHEAT_SEEDS), 64 - used);
    site.client.click(at, UP, MIDDLE);
    assert_eq!(site.count(item::WHEAT_SEEDS), 64 - used, "it is full");
    site.client.wait(18);
    assert_eq!(level(&site), 7);
    let packets = site.client.wait(4);
    assert_eq!(level(&site), 8);
    assert!(sounds(&packets).contains(&(SOUND_COMPOSTER_READY, 1.0, 1.0)));
    site.client.click(at, UP, MIDDLE);
    assert_eq!(level(&site), 0);
    assert_eq!(lying(&site.game, item::BONE_MEAL), 1);
    site.client.click(at, UP, MIDDLE);
    assert_eq!(level(&site), 1);

    // After a restart, a click lets a full one go on.
    put(&site.game, at, block::COMPOSTER + 7);
    let mut site = Site::on(&flash);
    site.client.wait(30);
    assert_eq!(level(&site), 7);
    site.give(HAND, item::WHEAT_SEEDS, 1);
    site.client.click(at, UP, MIDDLE);
    site.client.wait(22);
    assert_eq!((level(&site), site.count(item::WHEAT_SEEDS)), (8, 1));
}

#[test]
fn cauldrons_hold_a_bucket() {
    let mut site = Site::new();
    let at = site.beside(1, 1, 0);
    put(&site.game, at, block::CAULDRON);
    let water = block::WATER_CAULDRON + 2;
    let snow = block::POWDER_SNOW_CAULDRON + 2;
    for (bucket, full) in [
        (item::WATER_BUCKET, water),
        (item::LAVA_BUCKET, block::LAVA_CAULDRON),
        (item::POWDER_SNOW_BUCKET, snow),
    ] {
        site.give(HAND, bucket, 1);
        site.client.click(at, UP, MIDDLE);
        assert_eq!(
            (look(&site.game, at), site.slot(HAND).item),
            (full, item::BUCKET)
        );
        site.client.click(at, UP, MIDDLE);
        assert_eq!(
            (look(&site.game, at), site.slot(HAND).item),
            (block::CAULDRON, bucket)
        );
    }
    put(&site.game, at, water - 1);
    site.give(HAND, item::BUCKET, 1);
    site.client.click(at, UP, MIDDLE);
    assert_eq!(look(&site.game, at), water - 1, "not enough for a bucket");

    // In creative mode, the bucket stays as it is, and the other one comes on top.
    site.client.command("gamemode creative");
    put(&site.game, at, water);
    for _ in 0..2 {
        site.client.click(at, UP, MIDDLE);
        site.client.click(at, UP, MIDDLE);
        put(&site.game, at, water);
    }
    assert_eq!(site.slot(HAND).item, item::BUCKET);
    assert_eq!(site.count(item::WATER_BUCKET), 1);
}

#[test]
fn water_goes_into_blocks() {
    let mut site = Site::new();
    let (at, north) = (site.beside(1, 1, 0), site.beside(1, 1, -1));
    let slab = Block::of(block::OAK_SLAB).with(block::OAK_SLAB, Property::Slab, 1);
    let wet = Block::of(slab).with(slab, Property::Waterlogged, 0);
    put(&site.game, at, slab);
    site.give(HAND, item::WATER_BUCKET, 1);
    site.client.click(at, NORTH, MIDDLE);
    assert_eq!(
        (look(&site.game, at), look(&site.game, north)),
        (wet, block::AIR)
    );
    assert_eq!(site.slot(HAND).item, item::BUCKET);

    // The client reports the click again, as if there was no block. After that, the bucket gets the
    // water out.
    let [x, y, z] = above(site.floor);
    let pitch = 45.0;
    site.client.stand([x, y, z], -90.0, pitch);
    site.client.use_item(-90.0, pitch);
    assert_eq!(look(&site.game, at), wet, "that belonged to the click");
    site.client.use_item(-90.0, pitch);
    assert_eq!(
        (look(&site.game, at), site.slot(HAND).item),
        (slab, item::WATER_BUCKET)
    );

    // Sneaking players put it beside the block.
    site.client.write(serverbound::PLAYER_INPUT, |p| p.u8(0x20));
    put(&site.game, north, block::TORCH);
    site.client.click(at, NORTH, MIDDLE);
    assert_eq!(
        (look(&site.game, at), look(&site.game, north)),
        (slab, block::WATER)
    );
    assert_eq!(
        lying(&site.game, item::TORCH),
        1,
        "the water took its place"
    );
    site.client.write(serverbound::PLAYER_INPUT, |p| p.u8(0));

    // Lava never goes into blocks.
    put(&site.game, north, block::AIR);
    site.give(HAND, item::LAVA_BUCKET, 1);
    site.client.click(at, NORTH, MIDDLE);
    assert_eq!(
        (look(&site.game, at), look(&site.game, north)),
        (slab, block::LAVA)
    );
}

#[test]
fn honeycomb_and_axes_change_copper() {
    let mut site = Site::new();
    let mut other = listener(&site);
    let at = site.beside(1, 1, 0);
    put(&site.game, at, block::WEATHERED_COPPER);
    site.give(HAND, item::HONEYCOMB, 2);
    site.client.click(at, UP, MIDDLE);
    site.client.click(at, UP, MIDDLE);
    assert_eq!(look(&site.game, at), block::WAXED_WEATHERED_COPPER);
    assert_eq!(site.count(item::HONEYCOMB), 1);
    assert!(site.has_done(HUSBANDRY_WAX_ON) && !site.has_done(HUSBANDRY_WAX_OFF));
    assert_eq!(events(&other.read()), [(3003, 0)]);
    assert_eq!(events(&site.client.read()), [], "that client knows");
    site.give(HAND, item::IRON_AXE, 1);
    for (left, sound, event) in [
        (block::WEATHERED_COPPER, SOUND_AXE_WAX_OFF, 3004),
        (block::EXPOSED_COPPER, SOUND_AXE_SCRAPE, 3005),
        (block::COPPER_BLOCK, SOUND_AXE_SCRAPE, 3005),
    ] {
        site.client.click(at, UP, MIDDLE);
        assert_eq!(look(&site.game, at), left);
        let packets = other.read();
        assert_eq!(events(&packets), [(event, 0)]);
        assert_eq!(sounds(&packets), [(sound, 1.0, 1.0)]);
    }
    assert_eq!(site.slot(HAND).damage, 3);
    assert!(site.has_done(HUSBANDRY_WAX_OFF));
}

#[test]
fn buttons_come_out_again() {
    let mut site = Site::new();
    let mut other = listener(&site);
    let at = site.beside(1, 1, 0);
    let buttons = [
        (block::STONE_BUTTON, SOUND_STONE_BUTTON_CLICK_ON, 20),
        (block::OAK_BUTTON, SOUND_WOODEN_BUTTON_CLICK_ON, 30),
    ];
    for (button, sound, ticks) in buttons {
        put(&site.game, at, button);
        let shown = |client: &TestClient| client.changes.get(&at).copied();
        for _ in 0..2 {
            site.client.click(at, UP, MIDDLE);
        }
        site.client.read();
        assert_eq!(sounds(&other.read()), [(sound, 1.0, 1.0)], "only once");
        let pressed = shown(&other).unwrap();
        assert_eq!(value(pressed, Property::Powered), 0);
        site.client.wait(ticks - 2);
        other.read();
        assert_eq!(shown(&other), Some(pressed));
        site.client.wait(3);
        let heard = sounds(&other.read());
        assert_eq!((shown(&other), heard.len()), (Some(button), 1));
        assert_eq!(look(&site.game, at), button);
    }
}

#[test]
fn berries_can_be_picked() {
    let mut site = Site::new();
    let at = site.beside(1, 1, 0);
    put(&site.game, site.beside(1, 2, 0), block::STONE);
    let bare = block::CAVE_VINES;
    let full = Block::of(bare).with(bare, Property::Berries, 0);
    put(&site.game, at, full);
    site.give(HAND, item::BONE_MEAL, 5);
    site.client.click(at, NORTH, MIDDLE);
    assert_eq!(
        (look(&site.game, at), site.count(item::BONE_MEAL)),
        (bare, 5)
    );
    assert_eq!(lying(&site.game, item::GLOW_BERRIES), 1);
    site.client.click(at, NORTH, MIDDLE);
    assert_eq!(
        (look(&site.game, at), site.count(item::BONE_MEAL)),
        (full, 4)
    );

    put(&site.game, site.beside(1, 0, 0), block::GRASS_BLOCK);
    put(&site.game, at, block::SWEET_BERRY_BUSH + 2);
    site.client.click(at, NORTH, MIDDLE);
    assert_eq!(
        look(&site.game, at),
        block::SWEET_BERRY_BUSH + 3,
        "it grows first"
    );
    site.client.click(at, NORTH, MIDDLE);
    assert_eq!(look(&site.game, at), block::SWEET_BERRY_BUSH + 1);
    assert!(lying(&site.game, item::SWEET_BERRIES) >= 2);
}

#[test]
fn water_lilies_lie_on_water() {
    let mut site = Site::new();
    let water = site.beside(0, 0, 2);
    put(&site.game, water, block::WATER);
    let on_top = site.beside(0, 1, 2);
    site.give(HAND, item::LILY_PAD, 2);
    site.client.click(site.beside(0, 0, 1), UP, [0.5, 1.0, 0.5]);
    assert_eq!(look(&site.game, site.beside(0, 1, 1)), block::AIR);
    let pitch = 40.0;
    site.client.stand(above(site.floor), 0.0, pitch);
    for _ in 0..2 {
        site.client.use_item(0.0, pitch);
        assert_eq!(look(&site.game, on_top), block::LILY_PAD);
        assert_eq!(site.count(item::LILY_PAD), 1);
    }
}

/// The items that a client shows on campfires, as they are in the packet.
fn meals(packets: &[Packet]) -> Vec<usize> {
    let data = packets
        .iter()
        .filter(|p| p.0 == clientbound::BLOCK_ENTITY_DATA);
    let count = |(_, contents): &Packet| {
        let id = b"minecraft:beef";
        contents.windows(id.len()).filter(|part| part == id).count()
    };
    data.map(count).collect()
}

#[test]
fn campfires_cook() {
    let flash = Ram::new();
    let mut site = Site::on(&flash);
    let at = site.beside(1, 1, 0);
    put(&site.game, at, block::CAMPFIRE);
    assert!(is_lit(block::CAMPFIRE));
    site.give(HAND, item::BEEF, 6);
    for _ in 0..5 {
        site.client.click(at, UP, MIDDLE);
    }
    assert_eq!(site.count(item::BEEF), 2, "there is space for four");
    assert_eq!(meals(&site.client.read()), [1, 2, 3, 4]);
    site.client.skip(590);
    assert_eq!(lying(&site.game, item::COOKED_BEEF), 0);

    // It has to start again after a restart, but nothing is lost.
    let mut site = Site::on(&flash);
    let mut other = TestClient::on(&site.game, "Tester_2");
    let (_, first) = other.join();
    let mut packets = first;
    let mut found = Vec::new();
    while !packets.is_empty() {
        found.extend(meals(&packets));
        for _ in packets
            .iter()
            .filter(|p| p.0 == clientbound::CHUNK_BATCH_FINISHED)
        {
            other.write(serverbound::CHUNK_BATCH_RECEIVED, |p| p.f32(5.0));
        }
        packets = other.read();
    }
    assert_eq!(
        found,
        [4],
        "the client learns about it along with the chunk"
    );
    site.client.skip(620);
    let taken = site.count(item::COOKED_BEEF);
    assert_eq!(lying(&site.game, item::COOKED_BEEF) + taken, 4);

    // A shovel puts it out. Then the food only waits, and falls down when the campfire breaks.
    site.give(HAND, item::BEEF, 1);
    site.client.click(at, UP, MIDDLE);
    site.give(HAND, item::STONE_SHOVEL, 1);
    site.client.read();
    site.client.click(at, UP, MIDDLE);
    assert!(!is_lit(look(&site.game, at)));
    assert_eq!(events(&site.client.read()), [(1009, 0)]);
    assert_eq!(site.slot(HAND).damage, 1);
    site.client.skip(700);
    assert_eq!(lying(&site.game, item::BEEF), 0);
    site.client.command("gamemode creative");
    site.client.dig(at);
    assert_eq!(
        (look(&site.game, at), lying(&site.game, item::BEEF)),
        (block::AIR, 1)
    );
    put(&site.game, at, block::CAMPFIRE);
    let site = Site::on(&flash);
    assert!(
        site.game
            .borrow()
            .campfires
            .show(mc_core::blocks::Pos {
                x: at.0,
                y: at.1,
                z: at.2
            })
            .is_none()
    );
}

#[test]
fn food_on_a_campfire_does_not_change_the_time() {
    for is_food_last in [true, false] {
        let flash = Ram::new();
        let mut site = Site::on(&flash);
        let at = site.beside(1, 1, 0);
        put(&site.game, at, block::CAMPFIRE);
        site.give(HAND, item::BEEF, 4);
        if !is_food_last {
            site.client.click(at, UP, MIDDLE);
        }
        site.client.command("weather thunder 2d");
        // Until it rains as much as it can.
        site.client.skip(100);
        site.client.command("time set noon");
        if is_food_last {
            site.client.click(at, UP, MIDDLE);
        }
        site.client.read();
        let clock = site.game.borrow().clock;

        let game = start(&flash);
        assert_eq!(game.borrow().clock, clock);
        let mut site = Site::on(&flash);
        site.client.skip(620);
        let cooked = lying(&site.game, item::COOKED_BEEF) + site.count(item::COOKED_BEEF);
        assert_eq!(cooked, 1, "it goes on after a restart");
    }
}

const FRONT: i32 = 1;
const BACK: i32 = 0;

fn write_on(client: &mut TestClient, (x, y, z): At, lines: [&str; 4], side: i32) {
    let position = mc_core::game::unpack;
    let packed = (i64::from(x) & 0x3FF_FFFF) << 38
        | (i64::from(z) & 0x3FF_FFFF) << 12
        | i64::from(y) & 0xFFF;
    assert_eq!(position(packed), mc_core::blocks::Pos { x, y, z });
    client.write(serverbound::SIGN_UPDATE, |p| {
        p.i64(packed);
        lines.iter().for_each(|line| p.string(line));
        p.varint(side);
    });
}

/// What clients are told about signs, in a readable form. `[front, back]`, each with the text, the
/// colour and whether it glows. Then whether there is wax on it.
type Shown = ([(String, String, bool); 2], bool);

fn signs(packets: &[Packet]) -> Vec<Shown> {
    let data = packets
        .iter()
        .filter(|p| p.0 == clientbound::BLOCK_ENTITY_DATA);
    let text = |p: &mut Reader| {
        let len = p.u16().unwrap();
        String::from_utf8(p.take(len.into()).unwrap().to_vec()).unwrap()
    };
    let read = |(_, contents): &Packet| {
        let mut p = Reader(contents);
        p.i64().unwrap();
        assert!([DATA_SIGN, DATA_HANGING_SIGN].contains(&p.varint().unwrap()));
        assert_eq!(p.u8(), Some(10));
        let sides = ["front_text", "back_text"].map(|name| {
            assert_eq!((p.u8(), text(&mut p).as_str()), (Some(10), name));
            assert_eq!((p.u8(), text(&mut p).as_str()), (Some(9), "messages"));
            assert_eq!((p.u8(), p.i32()), (Some(8), Some(4)));
            let lines = [(); 4].map(|()| text(&mut p)).join("|");
            assert_eq!((p.u8(), text(&mut p).as_str()), (Some(8), "color"));
            let colour = text(&mut p);
            assert_eq!(
                (p.u8(), text(&mut p).as_str()),
                (Some(1), "has_glowing_text")
            );
            let glows = p.u8() == Some(1);
            assert_eq!(p.u8(), Some(0));
            (lines, colour, glows)
        });
        assert_eq!((p.u8(), text(&mut p).as_str()), (Some(1), "is_waxed"));
        let waxed = p.u8() == Some(1);
        assert_eq!((p.u8(), p.0.len()), (Some(0), 0));
        (sides, waxed)
    };
    data.map(read).collect()
}

fn editors(packets: &[Packet]) -> Vec<i32> {
    let opened = packets
        .iter()
        .filter(|p| p.0 == clientbound::OPEN_SIGN_EDITOR);
    let side = |(_, contents): &Packet| {
        let mut p = Reader(contents);
        p.i64().unwrap();
        p.varint().unwrap()
    };
    opened.map(side).collect()
}

#[test]
fn signs_can_be_written_on() {
    let flash = Ram::new();
    let mut site = Site::on(&flash);
    let mut other = listener(&site);
    let at = site.beside(0, 1, 2);
    site.give(HAND, item::OAK_SIGN, 1);
    site.client.click(site.beside(0, 0, 2), UP, [0.5, 1.0, 0.5]);
    let packets = site.client.read();
    assert_eq!(editors(&packets), [FRONT]);
    let ids: Vec<i32> = packets.iter().map(|p| p.0).collect();
    let place = |id| ids.iter().position(|&other| other == id).unwrap();
    assert!(place(clientbound::BLOCK_UPDATE) < place(clientbound::OPEN_SIGN_EDITOR));
    assert!(place(clientbound::BLOCK_CHANGED_ACK) < place(clientbound::OPEN_SIGN_EDITOR));
    assert_eq!(editors(&other.read()), []);

    // Only the player who placed it can write now, and only once.
    write_on(&mut other, at, ["No", "", "", ""], FRONT);
    write_on(&mut site.client, at, ["Hello", "", "§cWörld", "4"], FRONT);
    write_on(&mut site.client, at, ["Again", "", "", ""], FRONT);
    let plain = |text: &str| (text.to_owned(), "black".to_owned(), false);
    let front = "Hello||Wörld|4";
    let expected = ([plain(front), plain("|||")], false);
    assert_eq!(signs(&other.read()), [expected]);

    // The other one stands behind it. While one writes, the others can't.
    site.client.read();
    site.client.click(at, NORTH, MIDDLE);
    assert_eq!(editors(&site.client.read()), [FRONT]);
    other.click(at, NORTH, MIDDLE);
    assert_eq!(editors(&other.read()), []);
    write_on(&mut site.client, at, ["Hello", "", "Wörld", "4"], FRONT);
    other.read();
    other.stand(above(site.beside(0, 0, 4)), 180.0, 0.0);
    other.click(at, NORTH, MIDDLE);
    assert_eq!(editors(&other.read()), [BACK]);
    write_on(&mut other, at, ["Back", "", "", ""], BACK);

    // Dye and ink only work on a side with text.
    site.client.read();
    site.give(HAND, item::RED_DYE, 2);
    site.client.click(at, NORTH, MIDDLE);
    let red = |glows| (front.to_owned(), "red".to_owned(), glows);
    let back = plain("Back|||");
    assert_eq!(
        signs(&site.client.read()),
        [([red(false), back.clone()], false)]
    );
    site.client.click(at, NORTH, MIDDLE);
    assert_eq!(site.count(item::RED_DYE), 1, "it is red already");
    write_on(&mut site.client, at, ["Hello", "", "Wörld", "4"], FRONT);
    site.give(HAND, item::GLOW_INK_SAC, 1);
    site.client.read();
    site.client.click(at, NORTH, MIDDLE);
    let packets = site.client.read();
    assert_eq!(signs(&packets), [([red(true), back.clone()], false)]);
    assert_eq!(sounds(&packets), [(SOUND_GLOW_INK_SAC_USE, 1.0, 1.0)]);
    assert!(site.has_done(HUSBANDRY_MAKE_A_SIGN_GLOW));
    site.give(HAND, item::HONEYCOMB, 1);
    site.client.click(at, NORTH, MIDDLE);
    let packets = site.client.read();
    let last = ([red(true), back], true);
    assert_eq!(
        (signs(&packets), events(&packets)),
        (vec![last.clone()], vec![(3003, 0)])
    );
    assert_eq!(site.slot(HAND).count, 0);
    site.client.click(at, NORTH, MIDDLE);
    let packets = site.client.read();
    assert_eq!(editors(&packets), []);
    assert_eq!(
        sounds(&packets),
        [(SOUND_SIGN_WAXED_INTERACT_FAIL, 1.0, 1.0)]
    );

    // New clients get it with the chunk, and once more when they work out the light again.
    let game = start(&flash);
    let mut client = TestClient::on(&game, "Tester_3");
    let (_, first) = client.join();
    let mut packets = first;
    let mut found = Vec::new();
    for _ in 0..100 {
        for _ in packets
            .iter()
            .filter(|p| p.0 == clientbound::CHUNK_BATCH_FINISHED)
        {
            client.write(serverbound::CHUNK_BATCH_RECEIVED, |p| p.f32(5.0));
        }
        found.extend(signs(&packets));
        client.now += 200;
        client.write(serverbound::KEEP_ALIVE, |p| p.i64(0));
        packets = client.read();
    }
    assert_eq!(found, [last.clone(), last]);

    // A new sign in the same place is empty.
    client.stand(above(site.floor), 0.0, 0.0);
    client.dig(at);
    assert_eq!(look(&game, at), block::AIR);
    client.hold(item::OAK_SIGN.into());
    client.click(site.beside(0, 0, 2), UP, [0.5, 1.0, 0.5]);
    write_on(&mut client, at, [""; 4], FRONT);
    let packets = client.read();
    assert_eq!(signs(&packets), [([plain("|||"), plain("|||")], false)]);
}

#[test]
fn hanging_signs_continue_downwards() {
    let mut site = Site::new();
    let (ceiling, first, second) = (
        site.beside(1, 4, 0),
        site.beside(1, 3, 0),
        site.beside(1, 2, 0),
    );
    put(&site.game, ceiling, block::STONE);
    site.give(HAND, item::OAK_HANGING_SIGN, 3);
    site.client.click(ceiling, DOWN, [0.5, 0.0, 0.5]);
    assert_eq!(
        Block::of(look(&site.game, first)).default,
        block::OAK_HANGING_SIGN
    );
    assert_eq!(editors(&site.client.read()), [FRONT]);
    write_on(&mut site.client, first, ["One", "", "", ""], FRONT);
    let shown = signs(&site.client.read());
    assert_eq!(shown[0].0[0].0, "One|||");
    site.client.click(first, DOWN, [0.5, 0.0, 0.5]);
    assert_eq!(
        Block::of(look(&site.game, second)).default,
        block::OAK_HANGING_SIGN
    );
    assert_eq!(site.count(item::OAK_HANGING_SIGN), 1);
    site.client.act(FINISH, first);
}

/// Long stacks don't fit into one round of changes.
#[test]
fn tall_plants_fall_completely() {
    let mut site = Site::new();
    let bottom = site.beside(1, 1, 0);
    put(&site.game, site.beside(1, 0, 0), block::SAND);
    for dy in 1..100 {
        put(&site.game, site.beside(1, dy, 0), block::CACTUS);
    }
    site.client.command("gamemode creative");
    site.client.dig(bottom);
    site.client.wait(20);
    let left = (1..100).filter(|&dy| look(&site.game, site.beside(1, dy, 0)) != block::AIR);
    assert_eq!(left.count(), 0);
}

#[test]
fn mushrooms_need_shade() {
    let mut site = Site::new();
    let at = site.beside(1, 1, 0);
    let ground = site.beside(1, 0, 0);
    let mut place = |below, roof| {
        put(&site.game, ground, below);
        put(&site.game, at, block::AIR);
        put(&site.game, site.beside(1, 5, 0), roof);
        site.give(HAND, item::RED_MUSHROOM, 1);
        site.client.click(ground, UP, [0.5, 1.0, 0.5]);
        look(&site.game, at) == block::RED_MUSHROOM
    };
    assert!(!place(block::STONE, block::AIR));
    assert!(place(block::STONE, block::STONE));
    assert!(place(block::MYCELIUM, block::AIR));
}
