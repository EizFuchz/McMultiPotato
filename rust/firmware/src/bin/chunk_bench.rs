//! Measures how long the ESP32 takes to work out and compress chunks.
//!
//! The log shows the results every few seconds. The checksum tells whether a change to the code
//! also changed the chunks. Updates over Wi-Fi work as usual.

#![no_std]
#![no_main]

use embassy_executor::Spawner;
use embassy_net::StackResources;
use embassy_time::Timer;
use esp_backtrace as _;
use esp_hal::{
    clock::CpuClock,
    time::{Duration, Instant},
    timer::timg::TimerGroup,
};
use firmware::{settings, update, wifi};
use log::info;
use mc_core::{
    bytes::Writer,
    checksum::crc32,
    chunk::{self, Scratch},
    session::SEND_BUFFER,
    terrain::Terrain,
};
use static_cell::{ConstStaticCell, StaticCell};

esp_bootloader_esp_idf::esp_app_desc!();

const CHUNKS: i32 = 200;

#[derive(Default)]
struct Times {
    total: Duration,
    longest: Duration,
}

impl Times {
    fn measure<T>(&mut self, work: impl FnOnce() -> T) -> T {
        let begin = Instant::now();
        let result = work();
        let time = begin.elapsed();
        self.total += time;
        self.longest = self.longest.max(time);
        result
    }

    fn average(&self) -> u64 {
        self.total.as_micros() / CHUNKS as u64
    }
}

#[esp_rtos::main]
async fn main(spawner: Spawner) -> ! {
    let peripherals = esp_hal::init(esp_hal::Config::default().with_cpu_clock(CpuClock::max()));
    esp_log::init_uart!(peripherals);
    esp_alloc::heap_allocator!(#[esp_hal::ram(reclaimed)] size: esp_bootloader_esp_idf::RECLAIMED_MEMORY_SIZE);
    esp_alloc::heap_allocator!(size: 18 * 1024);
    esp_rtos::start(TimerGroup::new(peripherals.TIMG0).timer0);

    // SAFETY: Nothing else uses the flash chip before this is done.
    let settings = settings::load(unsafe { peripherals.FLASH.clone_unchecked() });
    static RESOURCES: StaticCell<StackResources<4>> = StaticCell::new();
    let stack = wifi::start(
        spawner,
        peripherals.WIFI,
        &settings,
        RESOURCES.init(StackResources::new()),
    );
    spawner.spawn(update::serve(stack, peripherals.FLASH, settings.key).unwrap());
    spawner.spawn(status(stack).unwrap());
    stack.wait_config_up().await;

    static SCRATCH: ConstStaticCell<Scratch> = ConstStaticCell::new(Scratch::new());
    static OUT: ConstStaticCell<[u8; SEND_BUFFER]> = ConstStaticCell::new([0; SEND_BUFFER]);
    let (scratch, buffer) = (SCRATCH.take(), OUT.take());
    let terrain = Terrain::new(1);
    loop {
        let (mut whole, mut columns, mut trees) =
            (Times::default(), Times::default(), Times::default());
        let mut checksum = 0;
        let mut bytes = 0;
        for i in 0..CHUNKS {
            // Spread over all kinds of landscape.
            let (x, z) = (i * 37 % 211 - 100, i * 101 % 199 - 100);
            let mut out = Writer::new(buffer);
            whole.measure(|| chunk::write(&mut out, scratch, &terrain, x, z));
            let len = out.len();
            bytes += len;
            checksum = crc32(checksum, &buffer[..len]);

            columns.measure(|| {
                for i in 0..256 {
                    core::hint::black_box(terrain.column(x * 16 + i % 16, z * 16 + i / 16));
                }
            });
            trees.measure(|| core::hint::black_box(terrain.trees(x * 16, z * 16, 16).count()));
            Timer::after_micros(100).await; // lets the network run
        }
        info!(
            "CHUNKS {} us each, {} at most; single columns {} us, trees {} us; {} bytes, checksum {:08x}",
            whole.average(),
            whole.longest.as_micros(),
            columns.average(),
            trees.average(),
            bytes / CHUNKS as usize,
            checksum,
        );
        Timer::after_secs(1).await;
    }
}

#[embassy_executor::task]
async fn status(stack: embassy_net::Stack<'static>) {
    firmware::status::serve(stack).await
}
