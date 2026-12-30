//! Measures the ESP32's Wi-Fi. The board must be running the `wifi_bench` firmware.
//!
//! Usage: `wifi-bench <board address> <command>`
//!
//! - `speed`: a short speed test.
//! - `soak <minutes>`: keeps four streams busy, one of them towards the board, and fails if
//!   anything disconnects.
//! - `power`: compares transmit power limits.
//! - `update <image>`: replaces the firmware with one made by `espflash save-image`.
//!
//! Protocol: on port 5001 the first byte picks a test: `D` the board sends a repeating pattern,
//! `W` it loses Wi-Fi on purpose,
//! `U` it receives, `E` it echoes, `P` it tries the transmit power in the next byte, `R` it restarts. Port 5002
//! answers each connection with one line of status. Port 5003 takes updates.

use std::{
    env, fs,
    io::{self, Read, Write},
    net::{SocketAddr, TcpStream, ToSocketAddrs},
    process::ExitCode,
    sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
    thread,
    time::{Duration, Instant},
};

const STREAM_PORT: u16 = 5001;
const STATUS_PORT: u16 = 5002;
const UPDATE_PORT: u16 = 5003;
const UPDATE_KEY: &str = include_str!("../../update-key.txt");
const PLAYERS: usize = 4;
const PATTERN_LEN: usize = 251;
const TIMEOUT: Duration = Duration::from_secs(10);
const TEST_TIME: Duration = Duration::from_secs(10);
const USAGE: &str =
    "usage: wifi-bench <board address> speed | soak <minutes> | power | update <image>";
const REQUIRED_KBPS: f64 = 500.0;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let passed = match args[..] {
        [host, "speed"] => speed_test(host),
        [host, "soak", minutes] => match minutes.parse() {
            Ok(minutes) => soak(host, minutes),
            Err(_) => Err("minutes must be a whole number".into()),
        },
        [host, "power"] => compare_power(host),
        [host, "update", image] => update(host, image),
        _ => Err(USAGE.into()),
    };
    match passed {
        Ok(true) => println!("PASS"),
        Ok(false) => println!("FAIL"),
        Err(ref e) => eprintln!("error: {e}"),
    }
    match passed {
        Ok(true) => ExitCode::SUCCESS,
        _ => ExitCode::FAILURE,
    }
}

fn speed_test(host: &str) -> Result<bool> {
    println!("before: {}", status(host)?);
    let mut latencies = echo(host)?;
    latencies.sort();
    let at = |percent: usize| latencies[(latencies.len() - 1) * percent / 100].as_secs_f64() * 1e3;
    println!(
        "latency, idle:      {:.1} ms median, {:.1} ms p99",
        at(50),
        at(99)
    );

    let one = receive(host, 1, TEST_TIME)?;
    println!("board sends, 1 stream:  {one:.0} kB/s");
    let four = receive(host, PLAYERS, TEST_TIME)?;
    println!("board sends, {PLAYERS} streams: {four:.0} kB/s in total");
    println!("board receives:         {:.0} kB/s", send(host, TEST_TIME)?);
    println!("after:  {}", status(host)?);
    Ok(one >= REQUIRED_KBPS && four >= REQUIRED_KBPS)
}

/// Opens a connection to the stream port and starts test `command`.
fn start(host: &str, command: u8) -> Result<TcpStream> {
    let mut stream = connect(host, STREAM_PORT)?;
    stream.write_all(&[command])?;
    Ok(stream)
}

fn connect(host: &str, port: u16) -> Result<TcpStream> {
    let address: SocketAddr = (host, port)
        .to_socket_addrs()?
        .next()
        .ok_or("the address was not found")?;
    let stream = TcpStream::connect_timeout(&address, TIMEOUT)?;
    stream.set_read_timeout(Some(TIMEOUT))?;
    stream.set_write_timeout(Some(TIMEOUT))?;
    stream.set_nodelay(true)?;
    Ok(stream)
}

fn status(host: &str) -> Result<String> {
    let mut line = String::new();
    connect(host, STATUS_PORT)?.read_to_string(&mut line)?;
    Ok(line.trim().to_owned())
}

fn status_value(status: &str, key: &str) -> Option<i64> {
    status.split_whitespace().find_map(|pair| {
        let (name, value) = pair.split_once('=')?;
        if name == key {
            value.parse().ok()
        } else {
            None
        }
    })
}

/// Round-trip times of small messages.
fn echo(host: &str) -> Result<Vec<Duration>> {
    let mut stream = start(host, b'E')?;
    let mut times = Vec::new();
    for i in 0..300u32 {
        let message = [i as u8; 32];
        let mut reply = [0; 32];
        let begin = Instant::now();
        stream.write_all(&message)?;
        stream.read_exact(&mut reply)?;
        times.push(begin.elapsed());
        if reply != message {
            return Err("the echoed data was damaged".into());
        }
    }
    Ok(times)
}

/// Speed in kB/s at which the board sends, added up over `streams` connections.
fn receive(host: &str, streams: usize, time: Duration) -> Result<f64> {
    let connections = (0..streams)
        .map(|_| start(host, b'D'))
        .collect::<Result<Vec<_>>>()?;
    let total = AtomicU64::new(0);
    let stop = AtomicBool::new(false);
    let begin = Instant::now();
    thread::scope(|scope| {
        let readers: Vec<_> = connections
            .into_iter()
            .map(|stream| scope.spawn(|| read_pattern(stream, &total, &stop)))
            .collect();
        thread::sleep(time);
        let speed = total.load(Relaxed) as f64 / 1e3 / begin.elapsed().as_secs_f64();
        stop.store(true, Relaxed);
        for reader in readers {
            reader.join().expect("a reader panicked")?;
        }
        Ok(speed)
    })
}

/// Reads and checks the board's pattern until `stop`, adding the bytes to `total`.
fn read_pattern(mut stream: TcpStream, total: &AtomicU64, stop: &AtomicBool) -> Result<()> {
    let mut buffer = vec![0; 64 * 1024];
    let mut position = 0;
    while !stop.load(Relaxed) {
        let n = stream.read(&mut buffer)?;
        if n == 0 {
            return Err(io::Error::from(io::ErrorKind::UnexpectedEof).into());
        }
        position = check_pattern(&buffer[..n], position)?;
        total.fetch_add(n as u64, Relaxed);
    }
    Ok(())
}

/// Checks `data` against the pattern from `position`, and returns the next position.
fn check_pattern(data: &[u8], position: usize) -> Result<usize> {
    for (i, &byte) in data.iter().enumerate() {
        if usize::from(byte) != (position + i) % PATTERN_LEN {
            return Err("received data was damaged".into());
        }
    }
    Ok((position + data.len()) % PATTERN_LEN)
}

/// Speed in kB/s at which the board receives.
fn send(host: &str, time: Duration) -> Result<f64> {
    let mut stream = start(host, b'U')?;
    let data = [0; 4096];
    let begin = Instant::now();
    let mut sent = 0;
    while begin.elapsed() < time {
        stream.write_all(&data)?;
        sent += data.len();
    }
    Ok(sent as f64 / 1e3 / begin.elapsed().as_secs_f64())
}

/// Sends data to the board until `stop`, adding the bytes to `total`.
fn send_until(mut stream: TcpStream, total: &AtomicU64, stop: &AtomicBool) -> Result<()> {
    let data = [0; 4096];
    while !stop.load(Relaxed) {
        stream.write_all(&data)?;
        total.fetch_add(data.len() as u64, Relaxed);
    }
    Ok(())
}

/// Measures speed at several transmit power limits. Too much power can ruin the connection until
/// the next restart, so each level gets its own.
fn compare_power(host: &str) -> Result<bool> {
    for power in [20u8, 28, 40, 56, 80] {
        start(host, b'R')?;
        thread::sleep(Duration::from_secs(1));
        wait_for_board(host)?;
        let mut stream = start(host, b'P')?;
        stream.write_all(&[power])?;
        stream.read_exact(&mut [0])?;

        // The collapse takes a few seconds, so the later readings matter most.
        let speeds: Vec<String> = (0..4)
            .map(|_| match receive(host, 1, Duration::from_secs(3)) {
                Ok(speed) => format!("{speed:.0}"),
                Err(_) => "failed".to_owned(),
            })
            .collect();
        println!(
            "{:>4.1} dBm: {} kB/s",
            f32::from(power) / 4.0,
            speeds.join(", ")
        );
    }
    start(host, b'R')?;
    thread::sleep(Duration::from_secs(1));
    println!("{}", wait_for_board(host)?);
    Ok(true)
}

/// Waits until a restarted board answers, and returns its status.
fn wait_for_board(host: &str) -> Result<String> {
    for _ in 0..30 {
        if let Ok(status) = status(host)
            && status_value(&status, "uptime_s").is_some_and(|uptime| uptime < 40)
        {
            return Ok(status);
        }
        thread::sleep(Duration::from_secs(1));
    }
    Err("the board did not come back after the restart".into())
}

/// Sends a new firmware image and waits until the board runs it.
fn update(host: &str, image: &str) -> Result<bool> {
    let image = fs::read(image)?;
    let mut stream = connect(host, UPDATE_PORT)?;
    stream.write_all(UPDATE_KEY.as_bytes())?;
    stream.write_all(&u32::try_from(image.len())?.to_le_bytes())?;
    stream.write_all(&crc32fast::hash(&image).to_le_bytes())?;
    let begin = Instant::now();
    // In small pieces, because the timeout applies to each write.
    // The board may refuse the image early, so its answer matters more than a write error.
    let sent = image
        .chunks(4096)
        .try_for_each(|part| stream.write_all(part));
    let mut answer = String::new();
    let answered = stream.read_to_string(&mut answer);
    if answer != "ok" {
        sent?;
        answered?;
        return Err(format!("the board refused the update: {answer}").into());
    }
    println!(
        "{} kB stored in {:.1} s",
        image.len() / 1000,
        begin.elapsed().as_secs_f32()
    );
    thread::sleep(Duration::from_secs(1));
    println!("running: {}", wait_for_board(host)?);
    Ok(true)
}

/// Keeps four streams busy and reports every minute. Any interruption is a failure.
fn soak(host: &str, minutes: u64) -> Result<bool> {
    let first = status(host)?;
    println!("start: {first}");
    let (received, sent) = (&AtomicU64::new(0), &AtomicU64::new(0));
    let (stop, errors) = (&AtomicBool::new(false), &AtomicU64::new(0));
    let begin = Instant::now();
    thread::scope(|scope| {
        for player in 0..PLAYERS {
            scope.spawn(move || {
                while !stop.load(Relaxed) {
                    let result = if player == 0 {
                        start(host, b'U').and_then(|s| send_until(s, sent, stop))
                    } else {
                        start(host, b'D').and_then(|s| read_pattern(s, received, stop))
                    };
                    if let Err(e) = result {
                        errors.fetch_add(1, Relaxed);
                        println!("[{:>5} s] stream failed: {e}", begin.elapsed().as_secs());
                        thread::sleep(Duration::from_secs(1));
                    }
                }
            });
        }
        let mut before = (0, 0);
        for minute in 1..=minutes {
            let next = begin + Duration::from_secs(60 * minute);
            thread::sleep(next.saturating_duration_since(Instant::now()));
            let now = (received.load(Relaxed), sent.load(Relaxed));
            let state = status(host).unwrap_or_else(|e| {
                errors.fetch_add(1, Relaxed);
                format!("no status: {e}")
            });
            println!(
                "[{minute:>3} min] {:.0} kB/s received, {:.0} sent, {state}",
                (now.0 - before.0) as f64 / 6e4,
                (now.1 - before.1) as f64 / 6e4,
            );
            before = now;
        }
        stop.store(true, Relaxed);
    });

    let last = status(host)?;
    let value = |status, key| status_value(status, key).ok_or(format!("no {key} in the status"));
    let wifi_failures = value(&last, "wifi_failures")? - value(&first, "wifi_failures")?;
    // The board's clock may run slightly slower than the PC's.
    let expected = value(&first, "uptime_s")? + minutes as i64 * 60 - 5;
    let restarted = value(&last, "uptime_s")? < expected;
    let errors = errors.load(Relaxed);
    println!("end: {last}");
    println!(
        "{:.1} MB received, {:.1} MB sent, {errors} stream errors, {wifi_failures} Wi-Fi failures, board restarted: {restarted}",
        received.load(Relaxed) as f64 / 1e6,
        sent.load(Relaxed) as f64 / 1e6,
    );
    Ok(errors == 0 && wifi_failures == 0 && !restarted)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pattern_continues_across_reads() {
        let data: Vec<u8> = (0..1000).map(|i| (i % PATTERN_LEN) as u8).collect();
        let position = check_pattern(&data[..300], 0).unwrap();
        assert_eq!(position, 49);
        assert!(check_pattern(&data[300..], position).is_ok());
        assert!(check_pattern(&data[301..], position).is_err());
    }

    #[test]
    fn reads_status_values() {
        let status = "uptime_s=12 rssi=-59";
        assert_eq!(status_value(status, "rssi"), Some(-59));
        assert_eq!(status_value(status, "uptime"), None);
    }
}
