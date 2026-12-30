//! Answers each connection on port 5002 with one line of `key=value` pairs.

use core::{fmt::Write, sync::atomic::Ordering::Relaxed};

use embassy_net::{
    Stack,
    tcp::{Error, TcpSocket},
};
use embassy_time::{Duration, Instant};

use crate::wifi;

const PORT: u16 = 5002;

pub async fn serve(stack: Stack<'static>) -> ! {
    let mut rx = [0; 64];
    let mut tx = [0; 256];
    loop {
        let mut socket = TcpSocket::new(stack, &mut rx, &mut tx);
        socket.set_timeout(Some(Duration::from_secs(5)));
        if socket.accept(PORT).await.is_ok() {
            let heap = esp_alloc::HEAP.stats();
            let mut line = heapless::String::<200>::new();
            let _ = writeln!(
                line,
                "uptime_s={} heap_size={} heap_used={} heap_peak={} wifi_failures={} rssi={} power={}",
                Instant::now().as_secs(),
                heap.size,
                heap.current_usage,
                heap.max_usage,
                wifi::FAILURES.load(Relaxed),
                wifi::RSSI.load(Relaxed),
                wifi::POWER.load(Relaxed),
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
