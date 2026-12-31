//! Talks to the board over Wi-Fi: asks for its status and replaces its firmware.

use std::{
    io::{ErrorKind, Read, Write},
    net::{SocketAddr, TcpStream, ToSocketAddrs},
    thread,
    time::{Duration, Instant},
};

const STATUS_PORT: u16 = 5002;
const UPDATE_PORT: u16 = 5003;
const TIMEOUT: Duration = Duration::from_secs(10);
/// The board serves one connection at a time on most ports, and refuses others until it is done
/// with the one before. That only takes a moment.
const BUSY: Duration = Duration::from_secs(2);
/// A new version gets 2 minutes to connect before the board goes back to the one before.
const UPDATE_PATIENCE: Duration = Duration::from_secs(150);

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

/// How an update ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Updated,
    /// The new version crashed or could not connect, so the bootloader started the one before.
    WentBack,
    /// Neither version tells which program slot it runs from.
    Unclear,
}

pub fn connect(host: &str, port: u16) -> Result<TcpStream> {
    let address: SocketAddr = (host, port)
        .to_socket_addrs()?
        .next()
        .ok_or("the address was not found")?;
    let begin = Instant::now();
    let stream = loop {
        match TcpStream::connect_timeout(&address, TIMEOUT) {
            Err(e) if e.kind() == ErrorKind::ConnectionRefused && begin.elapsed() < BUSY => {
                thread::sleep(Duration::from_millis(50));
            }
            result => break result?,
        }
    };
    stream.set_read_timeout(Some(TIMEOUT))?;
    stream.set_write_timeout(Some(TIMEOUT))?;
    stream.set_nodelay(true)?;
    Ok(stream)
}

/// The board's line of `key=value` pairs.
pub fn status(host: &str) -> Result<String> {
    let mut line = String::new();
    connect(host, STATUS_PORT)?.read_to_string(&mut line)?;
    Ok(line.trim().to_owned())
}

pub fn status_value(status: &str, key: &str) -> Option<i64> {
    status.split_whitespace().find_map(|pair| {
        let (name, value) = pair.split_once('=')?;
        if name == key {
            value.parse().ok()
        } else {
            None
        }
    })
}

/// Waits until a restarted board answers, and returns its status.
pub fn wait_for_board(host: &str, patience: Duration) -> Result<String> {
    let begin = Instant::now();
    while begin.elapsed() < patience {
        if let Ok(status) = status(host)
            && status_value(&status, "uptime_s").is_some_and(|uptime| uptime < 40)
        {
            return Ok(status);
        }
        thread::sleep(Duration::from_secs(1));
    }
    Err("the board did not come back after the restart".into())
}

/// Sends a new firmware image, waits for the restart, and finds out whether the board kept it.
/// `progress` gets the number of bytes sent so far.
pub fn update(
    host: &str,
    image: &[u8],
    key: &[u8; 32],
    mut progress: impl FnMut(usize),
) -> Result<Outcome> {
    let before = slot(&status(host)?);
    let mut stream = connect(host, UPDATE_PORT)?;
    stream.write_all(key)?;
    stream.write_all(&u32::try_from(image.len())?.to_le_bytes())?;
    stream.write_all(&crc32fast::hash(image).to_le_bytes())?;
    // In small pieces, because the timeout applies to each write.
    // The board may refuse the image early, so its answer matters more than a write error.
    let mut sent = 0;
    let result = image.chunks(4096).try_for_each(|part| {
        stream.write_all(part)?;
        sent += part.len();
        progress(sent);
        Ok::<_, std::io::Error>(())
    });
    let mut answer = String::new();
    let answered = stream.read_to_string(&mut answer);
    if answer != "ok" {
        if !answer.is_empty() {
            return Err(format!("the board refused the update: {answer}").into());
        }
        result?;
        answered?;
        return Err("the board did not confirm the update".into());
    }
    thread::sleep(Duration::from_secs(1));
    let after = slot(&wait_for_board(host, UPDATE_PATIENCE)?);
    Ok(outcome(before, after))
}

/// The program slot that is running, if the board tells it.
fn slot(status: &str) -> Option<i64> {
    status_value(status, "slot").filter(|&slot| slot >= 0)
}

/// An update always goes into the slot that isn't running, so the slot changes if it worked. A
/// version that doesn't tell its slot can't be the same as one that does.
fn outcome(before: Option<i64>, after: Option<i64>) -> Outcome {
    match (before, after) {
        (None, None) => Outcome::Unclear,
        _ if before == after => Outcome::WentBack,
        _ => Outcome::Updated,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn a_busy_port_is_tried_again() {
        let find_port =
            || -> std::io::Result<SocketAddr> { TcpListener::bind(("127.0.0.1", 0))?.local_addr() };
        let port = find_port().unwrap().port();
        thread::scope(|scope| {
            scope.spawn(move || {
                thread::sleep(Duration::from_millis(300));
                let listener = TcpListener::bind(("127.0.0.1", port)).unwrap();
                listener.accept().unwrap();
            });
            connect("127.0.0.1", port).unwrap();
        });
    }

    #[test]
    fn the_slot_tells_how_an_update_ended() {
        assert_eq!(outcome(Some(0), Some(1)), Outcome::Updated);
        assert_eq!(outcome(Some(1), Some(0)), Outcome::Updated);
        assert_eq!(outcome(Some(1), Some(1)), Outcome::WentBack);
        assert_eq!(outcome(None, Some(1)), Outcome::Updated);
        assert_eq!(outcome(Some(0), None), Outcome::Updated);
        assert_eq!(outcome(None, None), Outcome::Unclear);
        assert_eq!(slot("uptime_s=2 slot=1"), Some(1));
        assert_eq!(slot("uptime_s=2 slot=-1"), None);
        assert_eq!(slot("uptime_s=2"), None);
    }
}
