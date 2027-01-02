//! Commands that take players somewhere.

mod common;

use common::{
    client::{SharedGame, TestClient},
    site::{Site, above, find},
};
use mc_core::generated::ids::packet::play::clientbound;

fn place(game: &SharedGame, slot: usize) -> [f64; 3] {
    game.borrow().players[slot].as_ref().unwrap().at
}

/// The words that clients can complete. They refuse to join if something is wrong with these.
#[test]
fn clients_can_complete_commands() {
    let mut client = TestClient::new();
    let (_, first) = client.join();
    let mut p = find(&first, clientbound::COMMANDS).unwrap();
    let count = p.varint().unwrap() as usize;
    let nodes: Vec<(Vec<usize>, String)> = (0..count)
        .map(|i| {
            let kind = p.u8().unwrap();
            assert_eq!(kind & !0b111, 0);
            let next = (0..p.varint().unwrap()).map(|_| p.varint().unwrap() as usize);
            let next: Vec<usize> = next.collect();
            assert!(next.iter().all(|&n| 0 < n && n < count));
            if i == 0 {
                assert_eq!(kind, 0);
                return (next, String::new());
            }
            let word = p.string().unwrap().to_owned();
            if kind & 0b11 == 2 {
                match p.varint().unwrap() {
                    5 => assert!(p.varint().unwrap() < 3), // text
                    6 => assert!(p.u8().unwrap() < 4),     // players
                    10 => {}                               // a place
                    46 => assert_eq!(p.string(), Some("minecraft:enchantment")),
                    other => panic!("unknown kind of argument: {other}"),
                }
            }
            (next, word)
        })
        .collect();
    assert_eq!((p.varint(), p.0.len()), (Some(0), 0));

    let after = |words: &[&str]| -> Vec<&str> {
        let mut at = 0;
        for word in words {
            at = *nodes[at].0.iter().find(|&&n| nodes[n].1 == *word).unwrap();
        }
        nodes[at].0.iter().map(|&n| nodes[n].1.as_str()).collect()
    };
    let rules = [
        "keep_inventory",
        "locator_bar",
        "mob_griefing",
        "creeper_confetti",
    ];
    assert_eq!(after(&["gamerule"]), rules);
    for rule in rules {
        assert_eq!(after(&["gamerule", rule]), ["true", "false"]);
    }
    assert_eq!(
        after(&["difficulty"]),
        ["peaceful", "easy", "normal", "hard"]
    );
    assert!(after(&[]).contains(&"seed"));
    assert_eq!(
        after(&["whitelist"]),
        ["on", "off", "list", "add", "remove"]
    );
    assert_eq!(after(&["whitelist", "add"]), ["name"]);
    assert!(after(&["time"]) == ["set", "add"] && after(&["time", "add"]) == ["time"]);
    assert_eq!(after(&["tp"]), ["destination", "location"]);
    assert!(after(&["effect", "give", "@s"]).contains(&"speed"));
}

#[test]
fn players_can_ask_for_the_seed() {
    let mut site = Site::new();
    site.client.read();
    site.client.command("seed");
    let told = site.client.read();
    let chat = find(&told, clientbound::SYSTEM_CHAT).unwrap().0;
    let seed = site.game.borrow().world.terrain.seed();
    let text = format!("The seed of this world is {seed}");
    let has = |part: &[u8]| chat.windows(part.len()).any(|bytes| bytes == part);
    assert!(has(text.as_bytes()));
}

#[test]
fn players_go_to_each_other() {
    let mut site = Site::new();
    let mut other = TestClient::enter(&site.game, "Tester_2");
    let there = [500.25, 90.0, -300.75];
    other.stand(there, 77.0, -12.0);
    other.read();
    site.client.command("tp tester_2");
    let packets = site.client.wait(1);
    assert_eq!(place(&site.game, 0), there);
    let moved = packets
        .iter()
        .filter(|p| p.0 == clientbound::PLAYER_POSITION);
    assert_eq!(moved.count(), 1);
    {
        let game = site.game.borrow();
        let player = game.players[0].as_ref().unwrap();
        assert_eq!((player.yaw, player.pitch), (77.0, -12.0));
    }
    site.client.command("tp Nobody");
    site.client.command("tp");
    site.client.wait(1);
    assert_eq!(place(&site.game, 0), there);
}

#[test]
fn players_go_to_places() {
    let mut site = Site::new();
    let [x, y, z] = above(site.floor);
    let cases = [
        ("tp 10 70 -20", [10.5, 70.0, -19.5]),
        ("tp 10.0 70.5 -20.25", [10.0, 70.5, -20.25]),
        ("teleport @s ~ ~5 ~-2.5", [x, y + 5.0, z - 2.5]),
        ("tp ~1 64 ~", [x + 1.0, 64.0, z]),
        ("tp .5 -.5 0.", [0.5, -0.5, 0.0]),
        ("tp 99999999999 1 1", [29_999_984.0, 1.0, 1.5]),
    ];
    for (command, expected) in cases {
        site.client.command(&format!("tp {x:.2} {y:.2} {z:.2}"));
        site.client.command(command);
        assert_eq!(place(&site.game, 0), expected, "{command}");
    }
    let last = place(&site.game, 0);
    for wrong in [
        "tp 1 2",
        "tp a b c",
        "tp 1 2 -",
        "tp 1e3 1 1",
        "tp ~~ 1 1",
        "tp . 1 1",
        "tp NaN 1 1",
    ] {
        site.client.command(wrong);
        assert_eq!(place(&site.game, 0), last, "{wrong}");
    }
}
