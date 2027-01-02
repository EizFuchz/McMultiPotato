//! Advancements: what clients learn about them, and some that no other test is about.

mod common;

use common::{
    client::{Packet, Ram, TestClient},
    site::{At, Site, above, put},
};
use mc_core::{
    bytes::{Put, Reader, Writer},
    feats::Frame,
    generated::{
        feats::*,
        ids::{
            block,
            item::*,
            packet::play::{clientbound, serverbound},
        },
    },
    herds::Species,
    mobs::MAX_ANIMALS,
    walking::{Motion, Spot},
};

const HAND: usize = 36;
const SOUTH: f32 = 0.0;
const UP: i32 = 1;

/// What one packet says: whether it forgets everything, which advancement is new, which one has
/// changed and whether it is done, and whether the client shows that.
#[derive(Debug, PartialEq)]
struct Update {
    resets: bool,
    added: Option<String>,
    changed: Option<(String, bool)>,
    shows: bool,
}

/// Skips a text of the form `{"translate": ...}`, and returns what is translated.
fn translated(p: &mut Reader) -> String {
    let mut head = Vec::new();
    let mut out = [0; 32];
    let mut writer = Writer::new(&mut out);
    writer.put(&[10, 8]);
    writer.nbt_string(&["translate"]);
    let len = writer.len();
    head.extend_from_slice(&out[..len]);
    assert_eq!(p.take(len).unwrap(), head);
    let len = p.u16().unwrap();
    let text = String::from_utf8(p.take(len.into()).unwrap().to_vec()).unwrap();
    assert_eq!(p.u8(), Some(0));
    text
}

fn yes(p: &mut Reader) -> bool {
    let value = p.u8().unwrap();
    assert!(value < 2);
    value == 1
}

fn name(p: &mut Reader) -> String {
    let name = p.string().unwrap();
    name.strip_prefix("minecraft:").unwrap().to_owned()
}

/// Reads everything about advancements, just like clients do.
fn updates(packets: &[Packet]) -> Vec<Update> {
    let all = packets.iter();
    let all = all.filter(|p| p.0 == clientbound::UPDATE_ADVANCEMENTS);
    let read = |(_, contents): &Packet| {
        let p = &mut Reader(contents);
        let resets = yes(p);
        let added = (p.varint().unwrap() == 1).then(|| {
            let own = name(p);
            let feat = FEATS.iter().find(|feat| feat.name == own).unwrap();
            let parent = yes(p).then(|| name(p));
            assert_eq!(parent.as_deref(), feat.parent.map(|i| FEATS[i].name));
            assert!(yes(p));
            for part in ["title", "description"] {
                let text = format!("advancements.{}.{part}", feat.key);
                assert_eq!(translated(p), text);
            }
            assert_eq!(p.varint(), Some(feat.icon.into()));
            assert_eq!(p.varint(), Some(1));
            assert_eq!((p.u8(), p.u8()), (Some(0), Some(0)));
            assert_eq!(p.varint(), Some(feat.frame as i32));
            let flags = p.i32().unwrap();
            assert_eq!(flags, if feat.parent.is_none() { 1 } else { 2 });
            if flags & 1 != 0 {
                assert!(p.string().unwrap().contains("/backgrounds/"));
            }
            assert_eq!(
                (p.varint(), p.varint(), p.string()),
                (Some(1), Some(1), Some("x"))
            );
            assert!(!yes(p));
            assert_eq!([p.f32().unwrap(), p.f32().unwrap()], feat.at);
            own
        });
        assert_eq!(p.varint(), Some(0), "nothing vanishes");
        let changed = (p.varint().unwrap() == 1).then(|| {
            let own = name(p);
            assert_eq!((p.varint(), p.string()), (Some(1), Some("x")));
            let is_done = yes(p);
            if is_done {
                p.take(8).unwrap();
            }
            (own, is_done)
        });
        let shows = yes(p);
        assert!(p.0.is_empty());
        Update {
            resets,
            added,
            changed,
            shows,
        }
    };
    all.map(read).collect()
}

fn told(packets: &[Packet]) -> Vec<String> {
    let chat = packets.iter().filter(|p| p.0 == clientbound::SYSTEM_CHAT);
    chat.map(|p| String::from_utf8_lossy(&p.1).into_owned())
        .collect()
}

fn new(name: &str, is_done: bool, shows: bool) -> Update {
    Update {
        resets: false,
        added: Some(name.to_owned()),
        changed: Some((name.to_owned(), is_done)),
        shows,
    }
}

#[test]
fn clients_learn_what_players_have_done() {
    let flash = Ram::new();
    let mut site = Site::on(&flash);
    let first = updates(&site.client.wait(60));
    let empty = Update {
        resets: true,
        added: None,
        changed: None,
        shows: false,
    };
    assert!(first.is_empty() || first == [empty], "{first:?}");
    assert_eq!(updates(&site.client.wait(20)), []);

    site.give(HAND, CRAFTING_TABLE, 1);
    let packets = site.client.wait(15);
    let expected = [
        new("story/root", true, true),
        new("story/mine_stone", false, true),
        new("story/upgrade_tools", false, true),
    ];
    assert_eq!(updates(&packets), expected);
    assert!(
        told(&packets).is_empty(),
        "the first one is nothing special"
    );

    site.give(HAND, COBBLESTONE, 1);
    let packets = site.client.wait(15);
    let done = Update {
        resets: false,
        added: None,
        changed: Some(("story/mine_stone".to_owned(), true)),
        shows: true,
    };
    assert_eq!(
        updates(&packets),
        [done, new("story/smelt_iron", false, true)]
    );
    let chat = told(&packets);
    assert_eq!(chat.len(), 1);
    for part in [
        "chat.type.advancement.task",
        "Tester_1",
        "chat.square_brackets",
        "advancements.story.mine_stone.title",
        "advancements.story.mine_stone.description",
        "green",
    ] {
        assert!(chat[0].contains(part), "{part}");
    }
    // Only once.
    site.give(HAND, 0, 0);
    site.client.wait(15);
    site.give(HAND, COBBLESTONE, 1);
    let packets = site.client.wait(15);
    assert!(updates(&packets).is_empty() && told(&packets).is_empty());

    // Something that is further on shows everything before it.
    site.give(HAND, NETHERITE_HOE, 1);
    let packets = site.client.wait(15);
    let expected = [
        new("husbandry/root", false, true),
        new("husbandry/plant_seed", false, true),
        new("husbandry/obtain_netherite_hoe", true, true),
    ];
    assert_eq!(updates(&packets), expected);
    assert!(told(&packets)[0].contains("chat.type.advancement.challenge"));
    let points = site.game.borrow().players[0]
        .as_ref()
        .unwrap()
        .experience
        .total;
    assert_eq!(points, 100);
    let feats = site.game.borrow().players[0].as_ref().unwrap().feats;
    site.game.borrow_mut().leave(0);
    drop(site);

    // It is remembered, and the client doesn't make a fuss about it.
    let mut site = Site::on(&flash);
    let mut client = TestClient::on(&site.game, "Tester_2");
    let now = site.game.borrow().players[0].as_ref().unwrap().feats;
    assert_eq!(now, feats);
    let packets = [client.join().1, site.client.wait(5)].concat();
    assert!(
        told(&packets)
            .iter()
            .all(|text| !text.contains("advancement"))
    );
}

#[test]
fn returning_players_get_everything_at_once() {
    let mut site = Site::new();
    for slot in 9..45 {
        site.give(slot, DIRT, 64);
    }
    site.game.borrow_mut().players[0].as_mut().unwrap().feats = (1 << FEATS.len()) - 1;
    site.game.borrow_mut().leave(0);
    let mut client = TestClient::on(&site.game, "Tester_1");
    let (_, first) = client.join();
    let mut all = updates(&first);
    for _ in 0..200 {
        all.extend(updates(&client.wait(1)));
        client.write(serverbound::CHUNK_BATCH_RECEIVED, |p| p.f32(20.0));
    }
    assert!(all[0].resets && all[0].added.is_none());
    let names: Vec<_> = all[1..].iter().map(|u| u.added.clone().unwrap()).collect();
    let expected: Vec<_> = FEATS.iter().map(|feat| feat.name).collect();
    assert_eq!(names, expected);
    assert!(
        all[1..]
            .iter()
            .all(|update| !update.shows && !update.resets)
    );
}

#[test]
fn everything_fits() {
    // Each tab begins with its first one, and nothing is in the same place.
    for (i, feat) in FEATS.iter().enumerate() {
        let tab = |feat: &mc_core::feats::Feat| feat.name.split('/').next().unwrap().to_owned();
        if let Some(parent) = feat.parent {
            assert!(parent < i && tab(&FEATS[parent]) == tab(feat));
            assert_eq!(FEATS[parent].at[0] + 1.0, feat.at[0]);
        }
        let others = FEATS[..i].iter().filter(|other| tab(other) == tab(feat));
        for other in others {
            let [x, y] = [0, 1].map(|c| (other.at[c] - feat.at[c]).abs());
            assert!(x >= 1.0 || y >= 1.0, "{} and {}", other.name, feat.name);
        }
        assert_eq!(feat.points > 0, feat.frame == Frame::Challenge);
    }
}

#[test]
fn seeds_count_but_carrots_do_not() {
    let mut site = Site::new();
    let field = site.beside(1, 0, 0);
    put(&site.game, field, block::FARMLAND);
    site.give(HAND, CARROT, 1);
    site.client.click(field, UP, [0.5, 1.0, 0.5]);
    assert_eq!(site.slot(HAND).count, 0);
    assert!(!site.has_done(HUSBANDRY_PLANT_SEED));
    let field = site.beside(2, 0, 0);
    put(&site.game, field, block::FARMLAND);
    site.give(HAND, WHEAT_SEEDS, 1);
    site.client.click(field, UP, [0.5, 1.0, 0.5]);
    assert!(site.has_done(HUSBANDRY_PLANT_SEED));
}

/// Falls from one height to another, where there is some block.
fn fall(from: f64, to: i32, ground: u16) -> bool {
    let mut site = Site::new();
    let (x, _, z) = site.beside(20, 0, 0);
    for y in to - 1..to + 3 {
        let state = if y == to - 1 { ground } else { block::AIR };
        put(&site.game, (x, y, z), state);
    }
    let [cx, _, cz] = above((x, 0, z));
    let steps = |site: &mut Site, y: f64, ground: u8| {
        site.client.write(serverbound::MOVE_PLAYER_POS, |p| {
            [cx, y, cz].iter().for_each(|&c| p.f64(c));
            p.u8(ground);
        });
    };
    steps(&mut site, from, 0);
    steps(&mut site, f64::from(to) + 1.5, 0);
    steps(&mut site, f64::from(to), 1);
    site.has_done(ADVENTURE_FALL_FROM_WORLD_HEIGHT)
}

#[test]
fn only_survivors_have_fallen_through_the_world() {
    assert!(fall(320.0, -59, block::SLIME_BLOCK));
    assert!(!fall(320.0, -59, block::STONE), "dead");
    assert!(!fall(310.0, -59, block::SLIME_BLOCK), "not from the top");
    assert!(!fall(320.0, -40, block::SLIME_BLOCK), "not to the bottom");
}

/// Adds an animal without a spawn egg.
fn hatch(site: &mut Site, at: At) {
    site.game.borrow_mut().mobs.limit = MAX_ANIMALS;
    site.client.command("gamemode creative");
    site.client.hold(Species::Pig.egg().into());
    site.client.click(at, UP, [0.5, 1.0, 0.5]);
    site.client.command("gamemode survival");
    site.game.borrow_mut().mobs.limit = 0;
}

#[test]
fn five_at_once_with_a_spear() {
    for (number, expected) in [(4, false), (5, true)] {
        let mut site = Site::new();
        for i in 0..number {
            let at = site.beside(i % 3 - 1, 0, 2 + i / 3);
            hatch(&mut site, at);
        }
        let [x, y, z] = above(site.floor);
        // All of them stand in a row, where the spear goes along, and stay there.
        let arrange = |site: &Site| {
            let mut game = site.game.borrow_mut();
            for (i, mob) in game.mobs.all_mut().enumerate() {
                mob.motion = Motion::new(Spot::new([x, y, z + 0.6 * i as f64]));
            }
        };
        (site.game.borrow_mut().mobs.all_mut()).for_each(|mob| mob.health = 100.0);
        site.client.stand([x, y, z - 4.0], SOUTH, 20.0);
        site.give(HAND, IRON_SPEAR, 1);
        site.client.wait(25);
        site.client.use_item(SOUTH, 20.0);
        site.client.wait(13);
        for step in 1..=20 {
            arrange(&site);
            let at = [x, y, z - 4.0 + 0.3 * f64::from(step)];
            site.client.write(serverbound::MOVE_PLAYER_POS, |p| {
                at.iter().for_each(|&c| p.f64(c));
                p.u8(1);
            });
            site.client.wait(1);
        }
        // Some of them run away so fast that it only pushes them, which counts as well.
        assert_eq!(site.has_done(ADVENTURE_SPEAR_MANY_MOBS), expected);
    }
}

#[test]
fn the_middle_of_a_target() {
    let throws = |far: f64, aside: f64| {
        let mut site = Site::new();
        put(&site.game, site.beside(0, 2, 1), block::TARGET);
        let [x, y, z] = above(site.floor);
        site.client.stand([x + aside, y, z], SOUTH, 0.0);
        site.give(HAND, SNOWBALL, 1);
        site.client.use_item(SOUTH, 0.0);
        // It counts where the player is when it hits.
        site.game.borrow_mut().players[0].as_mut().unwrap().at[2] = z - far;
        site.client.now += 150;
        site.game.borrow_mut().advance(site.client.now).unwrap();
        site.has_done(ADVENTURE_BULLSEYE)
    };
    assert!(throws(31.0, 0.0));
    assert!(!throws(31.0, 0.1), "not the middle");
    assert!(!throws(29.0, 0.0), "too close");
}
