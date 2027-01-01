//! Installs McMultiPotato on an ESP32 and changes its settings, step by step.

mod board;
mod image;
mod key;
mod releases;
mod ui;

use std::{
    env, fs,
    io::{Read, Write},
    process::ExitCode,
    time::Duration,
};

use board::{Board, Start};
use image::Image;
use key::Key;
use mc_core::settings::{self, Settings};
use ui::{Progress, ask, ask_hidden, choose, confirm};
use wifi_bench::{Outcome, Result, connect, status, status_value};

const HELP: &str = "\
Installs McMultiPotato on an ESP32 and changes its settings.

Usage: multipotato-setup [--image <file>] [--port <name>]

  --image <file>   installs this firmware file instead of a published version
  --port <name>    uses this port, such as COM5 or /dev/ttyUSB0";
const GAME_PORT: u16 = 25565;

#[derive(Default)]
struct Options {
    image: Option<String>,
    port: Option<String>,
}

fn main() -> ExitCode {
    let mut options = Options::default();
    let mut args = env::args().skip(1);
    while let Some(arg) = args.next() {
        let target = match arg.as_str() {
            "--image" => &mut options.image,
            "--port" => &mut options.port,
            "--help" | "-h" => {
                println!("{HELP}");
                return ExitCode::SUCCESS;
            }
            _ => {
                eprintln!("{HELP}");
                return ExitCode::FAILURE;
            }
        };
        *target = args.next();
        if target.is_none() {
            eprintln!("{HELP}");
            return ExitCode::FAILURE;
        }
    }

    println!("McMultiPotato setup {}", env!("CARGO_PKG_VERSION"));
    let mut result = ExitCode::SUCCESS;
    // Stays open until the user is done, because the window closes with it on Windows.
    loop {
        let choice = choose(
            "What do you want to do?",
            &[
                "Set up a board, or install another version (USB)",
                "Change the Wi-Fi network (USB)",
                "Update a board over Wi-Fi",
                "Show or import the update key",
                "Erase the world (USB)",
                "Quit",
            ],
        );
        let done = match choice {
            Ok(0) => set_up(&options),
            Ok(1) => change_wifi(&options),
            Ok(2) => update(&options),
            Ok(3) => manage_key(),
            Ok(4) => erase_world(&options),
            _ => return result,
        };
        result = match done {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                println!("\nThat did not work: {e}.");
                ExitCode::FAILURE
            }
        };
    }
}

fn set_up(options: &Options) -> Result<()> {
    let image = pick_image(options)?;
    let board = Board::connect(options.port.as_deref())?;
    let is_set_up = board.is_set_up(&image);
    let old = board.settings();
    let erase = if is_set_up {
        !confirm(
            "This board already has McMultiPotato. Keep its world?",
            true,
        )?
    } else {
        println!("Everything that is on this board now will be replaced.");
        if !confirm("Continue?", true)? {
            return Ok(());
        }
        true
    };
    let seed = match &old {
        Some(old) if !erase => old.seed,
        None if !erase => settings::FIRST_SEED,
        _ => ask_seed(None)?,
    };
    let wifi = match &old {
        Some(old) if confirm(&format!("Keep the Wi-Fi network \"{}\"?", old.ssid), true)? => {
            (old.ssid.to_owned(), old.password.to_owned())
        }
        _ => ask_wifi()?,
    };
    let key = pick_key(old.and_then(|old| old.key))?;
    let settings = Settings {
        ssid: &wifi.0,
        password: &wifi.1,
        key: Some(&key),
        seed,
    };
    report(board.install(&image, &settings, erase)?)
}

fn change_wifi(options: &Options) -> Result<()> {
    let board = Board::connect(options.port.as_deref())?;
    let old = (board.settings())
        .ok_or("this board has no settings yet. Choose \"Set up a board\" instead")?;
    println!("The network is \"{}\" now.", old.ssid);
    let wifi = ask_wifi()?;
    let key = pick_key(old.key)?;
    let settings = Settings {
        ssid: &wifi.0,
        password: &wifi.1,
        key: Some(&key),
        seed: old.seed,
    };
    report(board.change_settings(&settings)?)
}

fn erase_world(options: &Options) -> Result<()> {
    let mut board = Board::connect(options.port.as_deref())?;
    println!("This deletes everything that was built on this board, and what players carry.");
    if ask("Type ERASE to continue:")?.trim() != "ERASE" {
        println!("Nothing was erased.");
        return Ok(());
    }
    let seed = match board.settings() {
        Some(old) => Some(ask_seed(Some(old.seed))?),
        None => None,
    };
    board.erase_world()?;
    report(match seed {
        Some(seed) => board.change_seed(seed)?,
        None => board.start()?,
    })
}

fn update(options: &Options) -> Result<()> {
    let key = key::load()?.ok_or(
        "this computer has no update key. Import the one that the board was set up with first",
    )?;
    let host = ask("Address of the board, such as 192.168.1.34 or multipotato-34.local:")?;
    let host = host.trim();
    let before = status(host).map_err(|e| format!("the board does not answer: {e}"))?;
    if status_value(&before, "slot").is_none() {
        return Err(
            "this board's version is too old to be updated by this program over Wi-Fi. \
                    Use USB once"
                .into(),
        );
    }
    let image = pick_image(options)?;
    let mut progress = Progress::new("Sending the program", image.program().len());
    println!("The board restarts after this, so everyone gets disconnected.");
    match wifi_bench::update(host, image.program(), &key, |sent| progress.show(sent))? {
        Outcome::Updated => {
            println!("The board runs the new version.");
            announce(host);
            Ok(())
        }
        Outcome::WentBack => {
            Err("the new version did not start, so the board went back to the one before".into())
        }
        Outcome::Unclear => Err("the board does not tell which version is running".into()),
    }
}

fn manage_key() -> Result<()> {
    println!(
        "Whoever has the update key can replace the firmware of your boards over Wi-Fi.\n\
         Keep it private, and keep a copy."
    );
    match key::load()? {
        Some(_) => println!("It is in {}", key::path()?.display()),
        None => println!("This computer has none yet. It gets one with the first board."),
    }
    let text = ask("To import another one, enter the key or its file (Enter = back):")?;
    if text.trim().is_empty() {
        return Ok(());
    }
    key::save(&key::import(&text)?)?;
    println!("Imported. Boards that were set up with another key keep that one.");
    Ok(())
}

/// The firmware to install: a file, or one of the published versions.
fn pick_image(options: &Options) -> Result<Image> {
    let image = if let Some(path) = &options.image {
        Image::new(fs::read(path).map_err(|e| format!("cannot read {path}: {e}"))?)?
    } else {
        let versions = releases::list()?;
        let minecraft = match releases::minecraft_versions(&versions)[..] {
            [] => return Err("no version for this installer has been published yet".into()),
            [only] => only,
            ref several => several[choose("Which Minecraft version do you play?", several)?],
        };
        let versions: Vec<_> = (versions.iter())
            .filter(|version| version.minecraft == minecraft)
            .collect();
        let names: Vec<_> = versions
            .iter()
            .map(|version| match version.is_development {
                true => format!("{} from {}, may have bugs", version.name, version.date),
                false => format!("{} from {}", version.name, version.date),
            })
            .collect();
        let question = format!("Which version for Minecraft {minecraft}?");
        let version = versions[choose(&question, &names)?];
        println!("Downloading {} ...", version.name);
        releases::download(version)?
    };
    if !image.supports_settings() {
        return Err("this version is too old for this installer".into());
    }
    println!("Version {}", image.version());
    Ok(image)
}

fn ask_wifi() -> Result<(String, String)> {
    let ssid = ask_valid(settings::ssid_problem, || {
        ask("Name of the Wi-Fi network (2.4 GHz):")
    })?;
    let password = ask_valid(settings::password_problem, || {
        ask_hidden("Password (stays invisible, Enter = none):")
    })?;
    Ok((ssid, password))
}

/// Asks for the number that decides what a new world looks like. `old` is that of the world before.
fn ask_seed(old: Option<u32>) -> Result<u32> {
    let otherwise = match old {
        Some(old) => format!("{old} as before"),
        None => "a random one".into(),
    };
    println!(
        "The same seed always makes the same landscape, but not the one of the original game."
    );
    let text = ask(&format!(
        "Seed of the new world, a number or any words (Enter = {otherwise}):"
    ))?;
    let seed = match (text.trim(), old) {
        ("", Some(old)) => old,
        ("", None) => {
            let mut random = [0; 4];
            getrandom::fill(&mut random).map_err(|e| format!("no random numbers: {e}"))?;
            u32::from_le_bytes(random)
        }
        (text, _) => settings::seed_of(text),
    };
    println!("The seed is {seed}.");
    Ok(seed)
}

/// Asks until there is no problem with the answer.
fn ask_valid(
    problem: impl Fn(&str) -> Option<&'static str>,
    ask: impl Fn() -> Result<String>,
) -> Result<String> {
    loop {
        let answer = ask()?;
        match problem(&answer) {
            None => return Ok(answer),
            Some(problem) => println!("Please try again: {problem}."),
        }
    }
}

/// The key for a board: this computer's, unless the board has another one that should stay.
fn pick_key(old: Option<&Key>) -> Result<Key> {
    let Some(old) = old else {
        return key::load_or_make();
    };
    let own = key::load()?;
    if own.as_ref() == Some(old) {
        return Ok(*old);
    }
    let Some(own) = own else {
        println!("This computer has no update key yet, so it takes over the one of this board.");
        key::save(old)?;
        return Ok(*old);
    };
    let choice = choose(
        "This board has another update key than this computer.",
        &[
            "Give the board this computer's key",
            "Keep the board's key. This computer can't update it over Wi-Fi then",
        ],
    )?;
    Ok(if choice == 0 { own } else { *old })
}

fn report(start: Start) -> Result<()> {
    match start {
        Start::Ready {
            address,
            has_own_settings,
        } => {
            println!("\nThe board is ready.");
            if has_own_settings {
                println!(
                    "Note: this version was built with its own Wi-Fi details and key, and uses \
                     those. Install a published version to change them here."
                );
            }
            announce(&address);
            Ok(())
        }
        Start::WrongPassword => Err("the network refuses the board. The Wi-Fi password is \
                                     probably wrong. Choose \"Change the Wi-Fi network\""
            .into()),
        Start::NoNetwork => Err(
            "the board can't find the network. Check its name, and that it \
                                 has 2.4 GHz. Then choose \"Change the Wi-Fi network\""
                .into(),
        ),
        Start::NoSettings => Err("the board can't read its settings".into()),
        Start::Crash => Err("the program crashed when it started".into()),
        Start::Unclear => {
            Err("the board did not get on the network in time. It keeps trying".into())
        }
    }
}

/// Tells how to join, and whether this computer can.
fn announce(host: &str) {
    match game_status(host) {
        Ok(version) => println!("Join {host} with Minecraft {version}."),
        Err(_) => println!(
            "Its address is {host}, but this computer can't reach it. Is it in the same network? \
             Guest networks often keep devices apart."
        ),
    }
}

/// Asks the board for its Minecraft version, like the game's server list does.
fn game_status(host: &str) -> Result<String> {
    let mut stream = connect(host, GAME_PORT)?;
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    let mut hello = vec![0, 0, host.len() as u8];
    hello.extend(host.as_bytes());
    hello.extend(GAME_PORT.to_be_bytes());
    hello.push(1);
    stream.write_all(&[hello.len() as u8])?;
    stream.write_all(&hello)?;
    stream.write_all(&[1, 0])?;
    // The length of the packet, its type, the length of the text, and the text.
    let (_, _) = (read_number(&mut stream)?, read_number(&mut stream)?);
    let len = read_number(&mut stream)?;
    let mut text = Vec::new();
    stream.take(len.into()).read_to_end(&mut text)?;
    let status: serde_json::Value = serde_json::from_slice(&text)?;
    let version = status["version"]["name"].as_str();
    Ok(version.ok_or("no version in the answer")?.to_owned())
}

/// A number in Minecraft's format, with 7 bits in each byte.
fn read_number(stream: &mut impl Read) -> Result<u32> {
    let mut number = 0;
    for shift in [0, 7, 14] {
        let mut byte = [0];
        stream.read_exact(&mut byte)?;
        number |= u32::from(byte[0] & 0x7F) << shift;
        if byte[0] & 0x80 == 0 {
            return Ok(number);
        }
    }
    Err("the answer is too long".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_have_7_bits_per_byte() {
        assert_eq!(read_number(&mut &[0x05][..]).unwrap(), 5);
        assert_eq!(read_number(&mut &[0x80, 0x01][..]).unwrap(), 128);
        assert!(read_number(&mut &[0x80][..]).is_err());
        assert!(read_number(&mut &[0xFF; 4][..]).is_err());
    }
}
