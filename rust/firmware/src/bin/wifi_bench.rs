//! Milestone 1: measures Wi-Fi with only the RAM the finished server can spare.
//!
//! The `wifi-bench` program in `../bench` connects to it. See that crate for the protocol.

#![no_std]
#![no_main]

use core::hint::black_box;

use embassy_executor::Spawner;
use embassy_net::{
    Stack, StackResources,
    tcp::{Error, TcpSocket},
};
use embassy_time::Duration;
use esp_backtrace as _;
use esp_hal::{clock::CpuClock, timer::timg::TimerGroup};
use firmware::{
    status::{self, write_all},
    update, wifi,
};
use log::info;
use static_cell::{ConstStaticCell, StaticCell};

esp_bootloader_esp_idf::esp_app_desc!();

const STREAM_PORT: u16 = 5001;

const PLAYERS: usize = 4;
const RX_BYTES: usize = 2 * 1024;
const TX_BYTES: usize = 8 * 1024;

/// RAM the finished server needs besides Wi-Fi and TCP: world edits (32 KB), chunk encoder (12),
/// players (4), a stack for the second core (16), and 20 KB that must stay spare.
const RESERVED_BYTES: usize = (32 + 12 + 4 + 16 + 20) * 1024;
/// Heap for the Wi-Fi driver, on top of what the bootloader leaves behind.
const EXTRA_HEAP_BYTES: usize = 18 * 1024;

/// The stream repeats these bytes, so the PC can detect lost or damaged data.
const PATTERN_LEN: usize = 251;
static PATTERN: [u8; PATTERN_LEN * 6] = {
    let mut bytes = [0; PATTERN_LEN * 6];
    let mut i = 0;
    while i < bytes.len() {
        bytes[i] = (i % PATTERN_LEN) as u8;
        i += 1;
    }
    bytes
};

struct Buffers {
    rx: [u8; RX_BYTES],
    tx: [u8; TX_BYTES],
}

#[esp_rtos::main]
async fn main(spawner: Spawner) -> ! {
    let peripherals = esp_hal::init(esp_hal::Config::default().with_cpu_clock(CpuClock::max()));
    esp_log::init_uart!(peripherals);
    esp_alloc::heap_allocator!(#[esp_hal::ram(reclaimed)] size: esp_bootloader_esp_idf::RECLAIMED_MEMORY_SIZE);
    esp_alloc::heap_allocator!(size: EXTRA_HEAP_BYTES);
    esp_rtos::start(TimerGroup::new(peripherals.TIMG0).timer0);

    // An update borrows part of the reserved RAM, because no game runs during one.
    static UPDATE: ConstStaticCell<update::Buffers> = ConstStaticCell::new(update::Buffers::new());
    const REST_BYTES: usize = RESERVED_BYTES - size_of::<update::Buffers>();
    static RESERVED: ConstStaticCell<[u8; REST_BYTES]> = ConstStaticCell::new([0; REST_BYTES]);
    black_box(RESERVED.take()).fill(0xA5);

    static RESOURCES: StaticCell<StackResources<{ PLAYERS + 3 }>> = StaticCell::new();
    let stack = wifi::start(
        spawner,
        peripherals.WIFI,
        RESOURCES.init(StackResources::new()),
    );

    static BUFFERS: ConstStaticCell<[Buffers; PLAYERS]> = ConstStaticCell::new(
        [const {
            Buffers {
                rx: [0; RX_BYTES],
                tx: [0; TX_BYTES],
            }
        }; PLAYERS],
    );
    for buffers in BUFFERS.take() {
        spawner.spawn(serve_streams(stack, buffers).unwrap());
    }

    spawner.spawn(update::serve(stack, peripherals.FLASH, UPDATE.take()).unwrap());

    stack.wait_config_up().await;
    if let Some(config) = stack.config_v4() {
        info!("Ready: {}", config.address.address());
    }
    status::serve(stack).await
}

/// Serves one connection at a time. The client's first byte picks the test.
#[embassy_executor::task(pool_size = PLAYERS)]
async fn serve_streams(stack: Stack<'static>, buffers: &'static mut Buffers) {
    loop {
        let mut socket = TcpSocket::new(stack, &mut buffers.rx, &mut buffers.tx);
        socket.set_timeout(Some(Duration::from_secs(10)));
        socket.set_nagle_enabled(false);
        if socket.accept(STREAM_PORT).await.is_ok() {
            // Ends when the client disconnects, so an error here is normal.
            let _ = run_test(&mut socket).await;
        }
        socket.abort();
        let _ = socket.flush().await;
    }
}

async fn run_test(socket: &mut TcpSocket<'_>) -> Result<(), Error> {
    let mut data = [0; 512];
    let mut command = [0];
    if socket.read(&mut command).await? == 0 {
        return Ok(());
    }
    match command[0] {
        b'D' => loop {
            write_all(socket, &PATTERN).await?;
        },
        b'U' => while socket.read(&mut data).await? != 0 {},
        b'E' => loop {
            let n = socket.read(&mut data).await?;
            if n == 0 {
                break;
            }
            write_all(socket, &data[..n]).await?;
        },
        b'P' => {
            if socket.read(&mut command).await? == 0 {
                return Ok(());
            }
            wifi::TRY_POWER.signal(command[0] as i8);
            write_all(socket, b"k").await?;
            socket.close();
            socket.flush().await?;
        }
        b'R' => esp_hal::system::software_reset(),
        b'W' => wifi::DROP_CONNECTION.signal(()),
        _ => {}
    }
    Ok(())
}
