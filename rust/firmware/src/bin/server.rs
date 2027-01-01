//! The Minecraft server.

#![no_std]
#![no_main]

use core::sync::atomic::Ordering::Relaxed;

use embassy_executor::Spawner;
use embassy_futures::{join::join, yield_now};
use embassy_net::{Stack, StackResources, tcp::TcpSocket};
use embassy_sync::{blocking_mutex::raw::NoopRawMutex, mutex::Mutex};
use embassy_time::{Duration, Instant, Timer, with_timeout};
use esp_backtrace as _;
use esp_hal::{clock::CpuClock, rtc_cntl::Rwdt, system::software_reset, timer::timg::TimerGroup};
#[cfg(feature = "esp32")]
use firmware::light::{self, Light};
use firmware::{
    chunks, names, restart, settings,
    status::{self, write_all},
    storage::{self, WorldFlash},
    update, wifi,
};
use log::info;
use mc_core::{
    cache::{Cached, Memory},
    edits::{Edits, Index},
    game::{Game, MAX_PLAYERS, Parts},
    session::{Host, Output, SEND_BUFFER, Session},
    terrain::Terrain,
};
use static_cell::{ConstStaticCell, StaticCell};

esp_bootloader_esp_idf::esp_app_desc!();

const PORT: u16 = 25565;
/// Decides what the world looks like. Changing it also removes everything that was built.
const SEED: u32 = 1;
/// How often to look for news while a client sends nothing.
const TICK: Duration = Duration::from_millis(50);

struct Buffers {
    rx: [u8; 2 * 1024],
    tx: [u8; 8 * 1024],
}

/// What all players share. It is only locked while nothing has to be waited for, so a slow client
/// never holds up the others.
struct Shared {
    game: Game<'static, Cached<'static, WorldFlash>>,
    buffer: &'static mut [u8; SEND_BUFFER],
}

type SharedMutex = Mutex<NoopRawMutex, Shared>;

impl Buffers {
    const fn new() -> Self {
        Self {
            rx: [0; _],
            tx: [0; _],
        }
    }
}

#[esp_rtos::main]
async fn main(spawner: Spawner) {
    let peripherals = esp_hal::init(esp_hal::Config::default().with_cpu_clock(CpuClock::max()));
    // SAFETY: Interrupts and the second core are only used further below.
    #[cfg(feature = "esp32")]
    let is_fast = unsafe { firmware::flash_speed::double() };
    #[cfg(feature = "esp32")]
    let light = Light::new(peripherals.LEDC, peripherals.GPIO2);
    let watchdog = restart::if_it_hangs(peripherals.RTC_TIMER);
    esp_log::init_uart!(peripherals);
    #[cfg(feature = "esp32")]
    if !is_fast {
        log::warn!("The flash chip stays at 40 MHz");
    }
    const HEAP_BYTES: usize =
        esp_bootloader_esp_idf::RECLAIMED_MEMORY_SIZE - chunks::RECLAIMED_BYTES;
    esp_alloc::heap_allocator!(#[esp_hal::ram(reclaimed)] size: HEAP_BYTES);
    esp_rtos::start(TimerGroup::new(peripherals.TIMG0).timer0);

    // SAFETY: Nothing else uses the flash chip before this is done.
    let settings = settings::load(unsafe { peripherals.FLASH.clone_unchecked() });
    static RESOURCES: StaticCell<StackResources<{ MAX_PLAYERS + 4 }>> = StaticCell::new();
    let stack = wifi::start(
        spawner,
        peripherals.WIFI,
        &settings,
        RESOURCES.init(StackResources::new()),
    );

    // SAFETY: The updater also uses the flash chip, but a different part of it. Neither can
    // interrupt the other, because both run in this executor and never wait during an operation.
    let flash = unsafe { peripherals.FLASH.clone_unchecked() };
    static INDEX: ConstStaticCell<Index> = ConstStaticCell::new(Index::new());
    let begin = Instant::now();
    let flash = WorldFlash::new(flash).expect("unknown flash chip");
    static CACHE: ConstStaticCell<Memory> = ConstStaticCell::new(Memory::new());
    let flash = Cached::new(flash, CACHE.take());
    let edits = Edits::open(flash, storage::SECTORS, SEED, INDEX.take()).expect("broken storage");
    let (used, size) = edits.usage();
    status::WORLD_PAGES.store(used, Relaxed);
    let time = begin.elapsed().as_millis();
    info!("World opened in {time} ms, {used} of {size} pages used");

    // These are large, so they must not be on the stack even for a moment.
    static PARTS: ConstStaticCell<Parts> = ConstStaticCell::new(Parts::new());
    static BUFFER: ConstStaticCell<[u8; SEND_BUFFER]> = ConstStaticCell::new([0; _]);
    static SHARED: StaticCell<SharedMutex> = StaticCell::new();
    let shared = SHARED.init(Mutex::new(Shared {
        game: Game::new(SEED, edits, PARTS.take()),
        buffer: BUFFER.take(),
    }));
    chunks::start(peripherals.CPU_CTRL, Terrain::new(SEED));

    static BUFFERS: ConstStaticCell<[Buffers; MAX_PLAYERS]> =
        ConstStaticCell::new([const { Buffers::new() }; MAX_PLAYERS]);
    for (player, buffers) in BUFFERS.take().iter_mut().enumerate() {
        spawner.spawn(serve_player(stack, player, buffers, shared).unwrap());
    }

    spawner.spawn(tidy_up(shared).unwrap());
    #[cfg(feature = "esp32")]
    spawner.spawn(light_up(stack, shared, light).unwrap());
    spawner.spawn(measure_delays(shared, watchdog).unwrap());

    spawner.spawn(update::serve(stack, peripherals.FLASH, settings.key).unwrap());
    spawner.spawn(answer_questions(stack).unwrap());
    // Everything above needs a lot of the stack, which is free for the others from now on.
}

/// Tells others in the network about the board.
#[embassy_executor::task]
async fn answer_questions(stack: Stack<'static>) {
    stack.wait_config_up().await;
    if let Some(config) = stack.config_v4() {
        info!("Ready: {}", config.address.address());
    }
    join(status::serve(stack), names::serve(stack)).await;
}

/// Keeps space free in the world storage, in small steps.
#[embassy_executor::task]
async fn tidy_up(shared: &'static SharedMutex) {
    loop {
        // Errors are in the log already, and the next change reports them to the player.
        for _ in 0..5 {
            Timer::after_millis(100).await;
            let _ = shared.lock().await.game.make_space();
            if restart::is_due() {
                shared.lock().await.game.store_all();
                software_reset();
            }
        }
        let _ = shared.lock().await.game.tidy_up();
    }
}

/// Shows how the server is doing: quick blinking until it is on the network, slow blinking while it
/// has lost Wi-Fi, and otherwise what the game says. Messages from players come as Morse code.
#[cfg(feature = "esp32")]
#[embassy_executor::task]
async fn light_up(stack: Stack<'static>, shared: &'static SharedMutex, mut light: Light) {
    /// The length of a short sign: slow enough to read along.
    const SHORT: Duration = Duration::from_millis(150);
    /// Dark before a message, as long as between two words.
    const PAUSE: Duration = Duration::from_millis(7 * 150);
    /// The most that the brightness changes at once.
    const STEP: u8 = 4;
    stack.wait_config_up().await;
    let mut brightness = 0u8;
    let mut due = Instant::now();
    loop {
        if !stack.is_link_up() {
            light.blink_slowly();
            stack.wait_link_up().await;
            stack.wait_config_up().await;
            brightness = 0;
            due = Instant::now(); // or a message would be rushed to catch up
        }
        let (letter, glow) = {
            let game = &mut shared.lock().await.game;
            (game.morse.next_letter(), game.glow())
        };
        let Some(letter) = letter else {
            brightness = glow.clamp(
                brightness.saturating_sub(STEP),
                brightness.saturating_add(STEP),
            );
            light.shine(brightness);
            Timer::after(TICK).await;
            due = Instant::now();
            continue;
        };
        if brightness > 0 {
            brightness = 0;
            light.shine(0);
            due += PAUSE;
            Timer::at(due).await;
        }
        for (is_on, length) in letter.steps() {
            light.shine(if is_on { light::FULL } else { 0 });
            due += SHORT * length;
            Timer::at(due).await;
        }
    }
}

/// Measures how late things happen that are due in every tick, for the statistics. As long as that
/// works, nothing hangs.
#[embassy_executor::task]
async fn measure_delays(shared: &'static SharedMutex, mut watchdog: Rwdt) {
    Timer::after_secs(3).await; // Wi-Fi blocks everything while it starts
    let mut due = Instant::now();
    loop {
        due = (due + TICK).max(Instant::now());
        Timer::at(due).await;
        drop(shared.lock().await);
        status::count_tick(due.elapsed());
        watchdog.feed();
    }
}

/// Serves one connection at a time.
#[embassy_executor::task(pool_size = MAX_PLAYERS)]
async fn serve_player(
    stack: Stack<'static>,
    player: usize,
    buffers: &'static mut Buffers,
    shared: &'static SharedMutex,
) {
    loop {
        let mut socket = TcpSocket::new(stack, &mut buffers.rx, &mut buffers.tx);
        socket.set_timeout(Some(Duration::from_secs(30)));
        socket.set_nagle_enabled(false);
        if socket.accept(PORT).await.is_ok()
            && let Some(local) = socket.local_endpoint()
        {
            let mut session = Session::new(Host::Esp32(local.addr.into()));
            let reason = run(&mut socket, player, &mut session, shared).await;
            if session.is_playing() {
                info!("{} left: {reason}", session.name());
            }
            session.leave(&mut shared.lock().await.game);
            // Lets the client read the last packet before the connection ends.
            socket.close();
            let _ = with_timeout(Duration::from_secs(2), socket.flush()).await;
        }
        socket.abort();
        let _ = socket.flush().await;
    }
}

/// Handles what the client has sent. Returns why the session ends, if it does.
async fn receive(
    socket: &mut TcpSocket<'_>,
    session: &mut Session,
    shared: &'static SharedMutex,
) -> Result<(), &'static str> {
    // Small, because nothing else happens while the actions in it are handled: about 2 ms for each.
    let mut received = [0; 64];
    let n = match socket.read(&mut received).await {
        Ok(0) => return Err("disconnected"),
        Ok(n) => n,
        Err(_) => return Err("connection lost"),
    };
    let game = &mut shared.lock().await.game;
    let begin = Instant::now();
    if session.receive(&received[..n], game).is_err() {
        return Err("sent invalid data");
    }
    status::count_action(begin.elapsed());
    status::WORLD_PAGES.store(game.world.edits.usage().0, Relaxed);
    Ok(())
}

/// Runs a session until it ends, and returns why it did.
async fn run(
    socket: &mut TcpSocket<'_>,
    player: usize,
    session: &mut Session,
    shared: &'static SharedMutex,
) -> &'static str {
    loop {
        // What the player does comes first, and does not wait for chunks. This ends, because
        // nothing new arrives in the meantime.
        while socket.can_recv() {
            if let Err(reason) = receive(socket, session, shared).await {
                return reason;
            }
            // The driver can only hold a few packets. What it has to drop comes again after 0.3
            // seconds, so let the network stack take them out in between.
            yield_now().await;
        }
        // With enough space for the largest result, writing it below never has to wait.
        if socket.may_send() && socket.send_capacity() - socket.send_queue() < SEND_BUFFER {
            Timer::after_millis(2).await;
            continue;
        }
        let mut guard = shared.lock().await;
        let Shared { game, buffer } = &mut *guard;
        let was_playing = session.is_playing();
        let output = session.send(Instant::now().as_millis(), game, buffer);
        if session.is_playing() && !was_playing {
            info!("{} joined", session.name());
        }
        let written = match output {
            Output::Buffer(n) => write_all(socket, &buffer[..n]).await,
            Output::Chunk(x, z) => {
                drop(guard);
                chunks::send(player, (x, z), socket).await
            }
            Output::Static(bytes) => {
                drop(guard);
                write_all(socket, bytes).await
            }
            Output::Close => return "closed by the server",
            Output::Idle => {
                drop(guard);
                if !socket.may_recv() {
                    return "disconnected";
                }
                let _ = with_timeout(TICK, socket.wait_read_ready()).await;
                continue;
            }
        };
        if written.is_err() {
            return "connection lost";
        }
    }
}
