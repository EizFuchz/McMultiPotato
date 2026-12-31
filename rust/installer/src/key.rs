//! The update key. Whoever has it can replace a board's firmware over Wi-Fi.
//!
//! This computer makes one for itself and uses it for all boards, unless one is imported.

use std::{
    env, fs,
    io::Write,
    path::{Path, PathBuf},
};

use mc_core::settings::{KEY_BYTES, key_problem};
use wifi_bench::Result;

pub type Key = [u8; KEY_BYTES];

/// Where the key is kept.
pub fn path() -> Result<PathBuf> {
    let folder = if cfg!(windows) {
        env::var_os("APPDATA").map(PathBuf::from)
    } else {
        env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .or_else(|| Some(PathBuf::from(env::var_os("HOME")?).join(".config")))
    };
    let folder = folder.ok_or("this computer has no folder for settings")?;
    Ok(folder.join("McMultiPotato").join("update-key.txt"))
}

/// This computer's key, if it has one.
pub fn load() -> Result<Option<Key>> {
    let path = path()?;
    if !path.exists() {
        return Ok(None);
    }
    read(&path).map(Some)
}

/// This computer's key. Makes one if there is none.
pub fn load_or_make() -> Result<Key> {
    if let Some(key) = load()? {
        return Ok(key);
    }
    let key = make()?;
    save(&key)?;
    println!("Made an update key for your boards: {}", path()?.display());
    Ok(key)
}

fn make() -> Result<Key> {
    const CHARACTERS: &[u8; 62] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
    let mut key = [0; KEY_BYTES];
    for character in &mut key {
        // Numbers from 248 would make some characters more likely.
        let number = loop {
            let mut random = [0];
            getrandom::fill(&mut random).map_err(|e| format!("no random numbers: {e}"))?;
            if random[0] < 248 {
                break random[0];
            }
        };
        *character = CHARACTERS[usize::from(number % 62)];
    }
    Ok(key)
}

/// Accepts a key, or the path of a file with one.
pub fn import(text: &str) -> Result<Key> {
    let text = text.trim().trim_matches('"');
    parse(text.as_bytes()).or_else(|_| read(Path::new(text)))
}

fn read(path: &Path) -> Result<Key> {
    let bytes =
        fs::read(path).map_err(|e| format!("cannot read a key from {}: {e}", path.display()))?;
    parse(bytes.trim_ascii())
}

fn parse(bytes: &[u8]) -> Result<Key> {
    match key_problem(bytes) {
        None => Ok(bytes.try_into()?),
        Some(problem) => Err(problem.into()),
    }
}

/// Makes `key` this computer's key. An earlier one is kept in another file.
pub fn save(key: &Key) -> Result<()> {
    let path = path()?;
    fs::create_dir_all(path.parent().ok_or("invalid path")?)?;
    if path.exists() {
        let old = (1..)
            .map(|i| path.with_file_name(format!("update-key-old-{i}.txt")))
            .find(|path| !path.exists());
        fs::rename(&path, old.ok_or("too many old keys")?)?;
    }
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(&path)?.write_all(key)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_keys_are_valid_and_differ() {
        let (a, b) = (make().unwrap(), make().unwrap());
        assert!(key_problem(&a).is_none());
        assert!(a != b);
    }

    #[test]
    fn keys_are_imported_as_text_or_file() {
        let key = make().unwrap();
        let text = str::from_utf8(&key).unwrap();
        assert!(import(&format!(" {text}\r\n")).unwrap() == key);
        let file = tempfile::NamedTempFile::new().unwrap();
        fs::write(file.path(), format!("{text}\n")).unwrap();
        assert!(import(&format!("\"{}\"", file.path().display())).unwrap() == key);
        assert!(import("no such file").is_err());
    }
}
