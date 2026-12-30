//! Answers each connection on port 5002 with one line of `key=value` pairs.

use core::{
    fmt::Write,
    sync::atomic::{AtomicU32, Ordering::Relaxed},
};

use embassy_net::{
    Stack,
    tcp::{Error, TcpSocket},
};
use embassy_time::{Duration, Instant};

use crate::wifi;

const PORT: u16 = 5002;

static CHUNKS: AtomicU32 = AtomicU32::new(0);
static CHUNK_BYTES: AtomicU32 = AtomicU32::new(0);
static CHUNK_MICROS: AtomicU32 = AtomicU32::new(0);
static SLOWEST_CHUNK: AtomicU32 = AtomicU32::new(0);
static SLOWEST_ACTION: AtomicU32 = AtomicU32::new(0);
/// How many pages of the world storage are in use.
pub static WORLD_PAGES: AtomicU32 = AtomicU32::new(0);

/// Adds a chunk to the statistics. Interruptions by Wi-Fi count towards its time.
pub fn count_chunk(time: Duration, bytes: usize) {
    let micros = time.as_micros() as u32;
    CHUNKS.fetch_add(1, Relaxed);
    CHUNK_BYTES.fetch_add(bytes as u32, Relaxed);
    CHUNK_MICROS.fetch_add(micros, Relaxed);
    SLOWEST_CHUNK.fetch_max(micros, Relaxed);
}

/// Notes how long it took to handle received data, including storing changes.
pub fn count_action(time: Duration) {
    SLOWEST_ACTION.fetch_max(time.as_micros() as u32, Relaxed);
}

pub async fn serve(stack: Stack<'static>) -> ! {
    let mut rx = [0; 64];
    let mut tx = [0; 300];
    loop {
        let mut socket = TcpSocket::new(stack, &mut rx, &mut tx);
        socket.set_timeout(Some(Duration::from_secs(5)));
        if socket.accept(PORT).await.is_ok() {
            let heap = esp_alloc::HEAP.stats();
            let mut line = heapless::String::<360>::new();
            let _ = writeln!(
                line,
                "uptime_s={} heap_size={} heap_used={} heap_peak={} wifi_failures={} rssi={} power={} chunks={} chunk_bytes={} chunk_us={} chunk_us_max={} action_us_max={} world_pages={}",
                Instant::now().as_secs(),
                heap.size,
                heap.current_usage,
                heap.max_usage,
                wifi::FAILURES.load(Relaxed),
                wifi::RSSI.load(Relaxed),
                wifi::POWER.load(Relaxed),
                CHUNKS.load(Relaxed),
                CHUNK_BYTES.load(Relaxed) / CHUNKS.load(Relaxed).max(1),
                CHUNK_MICROS.load(Relaxed) / CHUNKS.load(Relaxed).max(1),
                SLOWEST_CHUNK.load(Relaxed),
                SLOWEST_ACTION.load(Relaxed),
                WORLD_PAGES.load(Relaxed),
            );
            if write_all(&mut socket, line.as_bytes()).await.is_ok() {
                socket.close();
                let _ = socket.flush().await;
            }
        }
        socket.abort();
        let _ = socket.flush().await;
    }
}

pub async fn write_all(socket: &mut TcpSocket<'_>, mut data: &[u8]) -> Result<(), Error> {
    while !data.is_empty() {
        let n = socket.write(data).await?;
        data = &data[n..];
    }
    Ok(())
}
