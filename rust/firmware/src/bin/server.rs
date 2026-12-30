//! The Minecraft server.

#![no_std]
#![no_main]

use core::sync::atomic::{AtomicI32, AtomicUsize, Ordering::Relaxed};

use embassy_executor::Spawner;
use embassy_net::{Stack, StackResources, tcp::TcpSocket};
use embassy_sync::{blocking_mutex::raw::NoopRawMutex, mutex::Mutex};
use embassy_time::{Duration, Instant, Timer, with_timeout};
use esp_backtrace as _;
use esp_hal::{clock::CpuClock, timer::timg::TimerGroup};
use firmware::{
    status::{self, write_all},
    update, wifi,
};
use log::info;
use mc_core::session::{Output, SEND_BUFFER, ServerInfo, Session, Workspace, World};
use static_cell::{ConstStaticCell, StaticCell};

esp_bootloader_esp_idf::esp_app_desc!();

const PORT: u16 = 25565;
const MAX_PLAYERS: usize = 4;
/// Decides what the world looks like.
const SEED: u32 = 1;
/// Heap for the Wi-Fi driver, on top of what the bootloader leaves behind.
const EXTRA_HEAP_BYTES: usize = 18 * 1024;

static ONLINE: AtomicUsize = AtomicUsize::new(0);
static NEXT_ID: AtomicI32 = AtomicI32::new(1);

struct Buffers {
    rx: [u8; 2 * 1024],
    tx: [u8; 8 * 1024],
}

/// What all players share.
struct Shared {
    world: World,
    /// Held only while nothing has to be waited for, so a slow client never holds up the others.
    work: Mutex<NoopRawMutex, &'static mut Workspace>,
}

impl Buffers {
    const fn new() -> Self {
        Self {
            rx: [0; _],
            tx: [0; _],
        }
    }
}

#[esp_rtos::main]
async fn main(spawner: Spawner) -> ! {
    let peripherals = esp_hal::init(esp_hal::Config::default().with_cpu_clock(CpuClock::max()));
    esp_log::init_uart!(peripherals);
    esp_alloc::heap_allocator!(#[esp_hal::ram(reclaimed)] size: esp_bootloader_esp_idf::RECLAIMED_MEMORY_SIZE);
    esp_alloc::heap_allocator!(size: EXTRA_HEAP_BYTES);
    esp_rtos::start(TimerGroup::new(peripherals.TIMG0).timer0);

    static RESOURCES: StaticCell<StackResources<{ MAX_PLAYERS + 3 }>> = StaticCell::new();
    let stack = wifi::start(
        spawner,
        peripherals.WIFI,
        RESOURCES.init(StackResources::new()),
    );

    static WORKSPACE: ConstStaticCell<Workspace> = ConstStaticCell::new(Workspace::new());
    static SHARED: StaticCell<Shared> = StaticCell::new();
    let shared = SHARED.init(Shared {
        world: World::new(SEED),
        work: Mutex::new(WORKSPACE.take()),
    });

    static BUFFERS: ConstStaticCell<[Buffers; MAX_PLAYERS]> =
        ConstStaticCell::new([const { Buffers::new() }; MAX_PLAYERS]);
    for buffers in BUFFERS.take() {
        spawner.spawn(serve_player(stack, buffers, shared).unwrap());
    }

    static UPDATE: ConstStaticCell<update::Buffers> = ConstStaticCell::new(update::Buffers::new());
    spawner.spawn(update::serve(stack, peripherals.FLASH, UPDATE.take()).unwrap());

    stack.wait_config_up().await;
    if let Some(config) = stack.config_v4() {
        info!("Ready: {}", config.address.address());
    }
    status::serve(stack).await
}

/// Serves one connection at a time.
#[embassy_executor::task(pool_size = MAX_PLAYERS)]
async fn serve_player(
    stack: Stack<'static>,
    buffers: &'static mut Buffers,
    shared: &'static Shared,
) {
    loop {
        let mut socket = TcpSocket::new(stack, &mut buffers.rx, &mut buffers.tx);
        socket.set_timeout(Some(Duration::from_secs(30)));
        socket.set_nagle_enabled(false);
        if socket.accept(PORT).await.is_ok() {
            let mut session = Session::new(NEXT_ID.fetch_add(1, Relaxed));
            let reason = run(&mut socket, &mut session, shared).await;
            if session.is_playing() {
                ONLINE.fetch_sub(1, Relaxed);
                info!("{} left: {reason}", session.name());
            }
            // Lets the client read the last packet before the connection ends.
            socket.close();
            let _ = with_timeout(Duration::from_secs(2), socket.flush()).await;
        }
        socket.abort();
        let _ = socket.flush().await;
    }
}

/// Runs a session until it ends, and returns why it did.
async fn run(
    socket: &mut TcpSocket<'_>,
    session: &mut Session,
    shared: &'static Shared,
) -> &'static str {
    let mut received = [0; 256];
    loop {
        let info = ServerInfo {
            online: ONLINE.load(Relaxed),
            max_players: MAX_PLAYERS,
        };
        // With enough space for the largest result, writing it below never has to wait.
        while socket.may_send() && socket.send_capacity() - socket.send_queue() < SEND_BUFFER {
            Timer::after_millis(2).await;
        }
        let mut work = shared.work.lock().await;
        let chunks = session.chunks_sent();
        let begin = Instant::now();
        let output = session.send(begin.as_millis(), info, &shared.world, &mut work);
        if let Output::Buffer(n) = output
            && session.chunks_sent() != chunks
        {
            status::count_chunk(begin.elapsed(), n);
        }
        let written = match output {
            Output::Buffer(n) => write_all(socket, &work.out[..n]).await,
            Output::Static(bytes) => {
                drop(work);
                write_all(socket, bytes).await
            }
            Output::Close => return "closed by the server",
            Output::Idle => {
                drop(work);
                let read = socket.read(&mut received);
                let n = match with_timeout(Duration::from_millis(500), read).await {
                    Ok(Ok(0)) => return "disconnected",
                    Ok(Ok(n)) => n,
                    Ok(Err(_)) => return "connection lost",
                    Err(_) => continue, // time to check for due packets
                };
                let was_playing = session.is_playing();
                let result = session.receive(&received[..n]);
                if session.is_playing() && !was_playing {
                    ONLINE.fetch_add(1, Relaxed);
                    info!("{} joined", session.name());
                }
                if result.is_err() {
                    return "sent invalid data";
                }
                continue;
            }
        };
        if written.is_err() {
            return "connection lost";
        }
    }
}
