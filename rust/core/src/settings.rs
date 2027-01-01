//! The board's own settings: the Wi-Fi details, the key for updates over Wi-Fi, and the world's seed.
//!
//! They have their own place in the flash chip, so that the firmware contains no secrets and
//! updates don't change them. The installer writes them as a short text, the firmware reads it.

use core::fmt::{self, Write};

/// Where the settings are in the flash chip: at the start of `nvs` in `partitions.csv`.
pub const OFFSET: u32 = 0x9000;
/// Longer settings are not read.
pub const MAX_BYTES: usize = 512;
pub const KEY_BYTES: usize = 32;

/// The seed of worlds from before there was a choice.
pub const FIRST_SEED: u32 = 1;

const FIRST_LINE: &str = "multipotato-settings 1";
/// Without this line, the text is not complete.
const LAST_LINE: &str = "end";

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Settings<'a> {
    /// The network's name.
    pub ssid: &'a str,
    /// Empty for a network without one.
    pub password: &'a str,
    /// Without a key, the board takes no updates over Wi-Fi.
    pub key: Option<&'a [u8; KEY_BYTES]>,
    /// Decides what the world looks like. With another one, everything that was built is lost.
    pub seed: u32,
}

impl<'a> Settings<'a> {
    /// Reads settings from the flash chip's content. `None` if there are none, or no valid ones.
    /// Lines with unknown names are for later versions.
    pub fn parse(bytes: &'a [u8]) -> Option<Self> {
        let mut lines = bytes.split(|&byte| byte == b'\n');
        if lines.next()? != FIRST_LINE.as_bytes() {
            return None;
        }
        let (mut ssid, mut password, mut key, mut seed) = (None, "", None, FIRST_SEED);
        loop {
            let line = str::from_utf8(lines.next()?).ok()?;
            if line == LAST_LINE {
                break;
            }
            match line.split_once('=')? {
                ("ssid", value) => ssid = Some(value),
                ("password", value) => password = value,
                ("key", value) => key = Some(value.as_bytes().try_into().ok()?),
                ("seed", value) => seed = value.parse().ok()?,
                _ => {}
            }
        }
        let settings = Self {
            ssid: ssid?,
            password,
            key,
            seed,
        };
        settings.problem().is_none().then_some(settings)
    }

    /// Writes the text that [`Self::parse`] reads.
    pub fn write(&self, out: &mut impl Write) -> fmt::Result {
        writeln!(out, "{FIRST_LINE}")?;
        writeln!(out, "ssid={}", self.ssid)?;
        writeln!(out, "password={}", self.password)?;
        if let Some(key) = self.key {
            writeln!(out, "key={}", str::from_utf8(key).map_err(|_| fmt::Error)?)?;
        }
        writeln!(out, "seed={}", self.seed)?;
        writeln!(out, "{LAST_LINE}")
    }

    /// What is wrong with the settings, if anything is.
    pub fn problem(&self) -> Option<&'static str> {
        ssid_problem(self.ssid)
            .or_else(|| password_problem(self.password))
            .or_else(|| self.key.and_then(|key| key_problem(key)))
    }
}

/// Turns what someone enters as a seed into a number. Like in the original, it can be any text.
pub fn seed_of(text: &str) -> u32 {
    let text = text.trim();
    if let Ok(number) = text.parse() {
        return number;
    }
    let add = |sum: u32, unit| sum.wrapping_mul(31).wrapping_add(u32::from(unit));
    text.encode_utf16().fold(0, add)
}

pub fn ssid_problem(ssid: &str) -> Option<&'static str> {
    match ssid.len() {
        0 => Some("the Wi-Fi name is empty"),
        1..=32 if !ssid.contains(char::is_control) => None,
        1..=32 => Some("the Wi-Fi name contains characters that can't be used"),
        _ => Some("the Wi-Fi name is longer than 32 bytes"),
    }
}

pub fn password_problem(password: &str) -> Option<&'static str> {
    let is_plain = password.bytes().all(|byte| matches!(byte, b' '..=b'~'));
    match password.len() {
        0 => None,
        8..=63 if is_plain => None,
        8..=63 => Some("the Wi-Fi password contains characters that can't be used"),
        _ => Some("a Wi-Fi password has 8 to 63 characters"),
    }
}

pub fn key_problem(key: &[u8]) -> Option<&'static str> {
    let is_valid = key.len() == KEY_BYTES && key.iter().all(u8::is_ascii_alphanumeric);
    (!is_valid).then_some("an update key has exactly 32 letters and digits")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{string::String, vec::Vec};

    const KEY: &[u8; KEY_BYTES] = b"0123456789abcdefghijABCDEFGHIJ42";

    /// What the flash chip holds after writing the settings: the rest of the sector is blank.
    fn stored(settings: &Settings) -> Vec<u8> {
        let mut text = String::new();
        settings.write(&mut text).unwrap();
        let mut bytes = text.into_bytes();
        assert!(bytes.len() <= MAX_BYTES);
        bytes.resize(MAX_BYTES, 0xFF);
        bytes
    }

    #[test]
    fn settings_come_back_as_written() {
        for (ssid, password, key, seed) in [
            (
                "Potato",
                "correct horse=battery \\\"",
                Some(KEY),
                FIRST_SEED,
            ),
            ("Käse = Wi-Fi 🥔", "", None, 0),
            (&"n".repeat(32), &"p".repeat(63), Some(KEY), u32::MAX),
        ] {
            let settings = Settings {
                ssid,
                password,
                key,
                seed,
            };
            assert!(Settings::parse(&stored(&settings)) == Some(settings));
        }
    }

    #[test]
    fn blank_and_damaged_settings_are_refused() {
        assert!(Settings::parse(&[]).is_none());
        assert!(Settings::parse(&[0xFF; MAX_BYTES]).is_none());
        assert!(Settings::parse(&[0; MAX_BYTES]).is_none());
        let settings = Settings {
            ssid: "Potato",
            password: "12345678",
            key: Some(KEY),
            seed: 5,
        };
        let bytes = stored(&settings);
        let end = bytes.iter().position(|&byte| byte == 0xFF).unwrap();
        for len in 0..end - 1 {
            assert!(Settings::parse(&bytes[..len]).is_none(), "{len} bytes");
        }
    }

    #[test]
    fn unknown_lines_are_for_later_versions() {
        let text = b"multipotato-settings 1\nssid=a\ncolour=5\nend\n";
        let settings = Settings::parse(text).unwrap();
        assert_eq!((settings.ssid, settings.seed), ("a", FIRST_SEED));
    }

    #[test]
    fn seeds_can_be_any_text() {
        for (text, seed) in [
            ("5", 5),
            (" 4294967295 ", u32::MAX),
            ("", 0),
            ("a", 97),
            ("Potato", 0x8ED6_1847),
        ] {
            assert_eq!(seed_of(text), seed, "{text}");
        }
        assert_ne!(seed_of("-5"), seed_of("5"));
    }

    #[test]
    fn mistakes_are_explained() {
        assert!(ssid_problem("").is_some());
        assert!(ssid_problem("a\nb").is_some());
        assert!(ssid_problem(&"ä".repeat(17)).is_some());
        assert!(password_problem("1234567").is_some());
        assert!(password_problem("pässword").is_some());
        assert!(password_problem(&"p".repeat(64)).is_some());
        assert!(key_problem(b"short").is_some());
        assert!(key_problem(&[b'-'; KEY_BYTES]).is_some());
    }

    #[test]
    fn the_offset_matches_the_partition_table() {
        let table = include_str!("../../firmware/partitions.csv");
        let line = table.lines().find(|line| line.starts_with("nvs,")).unwrap();
        let offset = line.split(',').nth(3).unwrap().trim();
        let offset = u32::from_str_radix(offset.strip_prefix("0x").unwrap(), 16);
        assert_eq!(offset.unwrap(), OFFSET);
    }
}
