//! Who can join.

mod common;

use common::{
    client::{Ram, TestClient, start},
    site::find,
};
use mc_core::{
    bytes::{Put, Reader},
    generated::ids::packet,
    whitelist::MOST,
};
use packet::{login, play::clientbound::SYSTEM_CHAT};

/// Tries to join. Returns why that is not possible, if it isn't.
fn refusal(game: &common::client::SharedGame, name: &str) -> Option<String> {
    let mut client = TestClient::on(game, name);
    client.handshake(mc_core::generated::ids::PROTOCOL, 2);
    client.write(login::serverbound::HELLO, |p| {
        p.string(name);
        p.put(&[name.len() as u8; 16]);
    });
    let packets = client.read();
    let reason = find(&packets, login::clientbound::LOGIN_DISCONNECT)?;
    assert!(client.closed && packets.len() == 1);
    Some(Reader(reason.0).string().unwrap().to_owned())
}

/// What the chat says after a command.
fn chat(client: &mut TestClient, command: &str) -> Vec<String> {
    client.read();
    client.command(command);
    let packets = client.read();
    let chat = packets.iter().filter(|p| p.0 == SYSTEM_CHAT);
    chat.map(|(_, contents)| String::from_utf8_lossy(contents).into_owned())
        .collect()
}

#[test]
fn only_players_on_the_list_can_join() {
    const REFUSED: &str = r#"{"translate":"multiplayer.disconnect.not_whitelisted"}"#;
    let flash = Ram::new();
    let game = start(&flash);
    let mut client = TestClient::enter(&game, "Tester_1");
    assert_eq!(refusal(&game, "Stranger"), None);
    chat(&mut client, "whitelist add Friend_With_16_L");
    assert_eq!(refusal(&game, "Stranger"), None, "it is not in use yet");

    // Whoever turns it on is on the list.
    let told = chat(&mut client, "whitelist on").concat();
    assert!(told.contains("Friend_With_16_L") && told.contains("Tester_1"));
    assert_eq!(refusal(&game, "Stranger").as_deref(), Some(REFUSED));
    assert_eq!(refusal(&game, "tester_1"), None);

    // It outlasts a restart.
    drop((client, game));
    let game = start(&flash);
    assert_eq!(refusal(&game, "Stranger").as_deref(), Some(REFUSED));
    assert_eq!(refusal(&game, "Friend_With_16_L"), None);
    assert_eq!(
        refusal(&game, "Friend_With_16").as_deref(),
        Some(REFUSED),
        "only the whole name"
    );
    let mut client = TestClient::enter(&game, "Tester_1");

    let told = chat(&mut client, "whitelist remove friend_with_16_l").concat();
    assert!(told.contains("Removed"));
    assert_eq!(refusal(&game, "Friend_With_16_L").as_deref(), Some(REFUSED));
    chat(&mut client, "whitelist off");
    assert_eq!(refusal(&game, "Stranger"), None);

    // An empty list would lock everyone out.
    chat(&mut client, "whitelist on");
    let told = chat(&mut client, "whitelist remove Tester_1").concat();
    assert!(told.contains("everyone can join"), "{told}");
    assert_eq!(refusal(&game, "Stranger"), None);
}

#[test]
fn the_list_has_an_end() {
    let game = start(&Ram::new());
    let mut client = TestClient::enter(&game, "Tester_1");
    for i in 0..MOST {
        let told = chat(
            &mut client,
            &format!("whitelist add A_long_name_{:04}", i % MOST),
        );
        assert!(told.concat().contains("Added"));
    }
    let told = chat(&mut client, "whitelist add One_more").concat();
    assert!(told.contains("No space for One_more"));
    let told = chat(&mut client, "whitelist add a_LONG_name_0003").concat();
    assert!(told.contains("Added"), "it is there already");
    let told = chat(&mut client, "whitelist list");
    assert_eq!(told.len(), 1);
    assert_eq!(told[0].matches("_name_").count(), MOST);
    // Commands that make no sense change nothing.
    for wrong in [
        "whitelist",
        "whitelist add",
        "whitelist add a-b",
        "whitelist on x",
    ] {
        assert!(
            chat(&mut client, wrong).concat().contains("/whitelist on"),
            "{wrong}"
        );
    }
}
