//! Works out chunks on the second core, so that they don't hold up anything else.

use core::mem::MaybeUninit;

use embassy_executor::Spawner;
use embassy_net::tcp::{Error, TcpSocket};
use embassy_sync::{
    blocking_mutex::raw::CriticalSectionRawMutex, channel::Channel, signal::Signal,
};
use embassy_time::Instant;
use esp_hal::{peripherals::CPU_CTRL, system::Stack};
use esp_rtos::embassy::Executor;
use mc_core::{
    bytes::Writer,
    chunk::{self, Scratch},
    game::MAX_PLAYERS,
    session::SEND_BUFFER,
    terrain::Terrain,
};
use static_cell::{ConstStaticCell, StaticCell};

use crate::status::{self, write_all};

/// While one chunk is being sent, the next one can already be worked out for someone else.
const BUFFERS: usize = 2;
const STACK_BYTES: usize = 6 * 1024 + 512;

type Buffer = [u8; SEND_BUFFER];

/// How much this takes of the memory that belonged to the bootloader. The heap gets the rest.
pub const RECLAIMED_BYTES: usize = size_of::<[Buffer; BUFFERS]>();

/// A chunk that a player waits for.
struct Job {
    player: usize,
    chunk: (i32, i32),
    buffer: &'static mut Buffer,
    /// How much of the buffer is in use, once it is done.
    len: usize,
}

static FREE: Channel<CriticalSectionRawMutex, &'static mut Buffer, BUFFERS> = Channel::new();
static JOBS: Channel<CriticalSectionRawMutex, Job, BUFFERS> = Channel::new();
static DONE: [Signal<CriticalSectionRawMutex, Job>; MAX_PLAYERS] =
    [const { Signal::new() }; MAX_PLAYERS];

/// Starts the second core. Needs a running `esp_rtos` scheduler.
pub fn start(cpu_control: CPU_CTRL<'static>, terrain: Terrain) {
    #[esp_hal::ram(reclaimed)]
    static mut MEMORY: MaybeUninit<[Buffer; BUFFERS]> = MaybeUninit::uninit();
    // SAFETY: There is only one `CPU_CTRL`, so this runs once, and nothing else uses the memory.
    // Any bytes are fine in there, but they have to be written once.
    let memory = unsafe {
        let memory = &raw mut MEMORY;
        memory.write_bytes(0, 1);
        (*memory).assume_init_mut()
    };
    for buffer in memory {
        let _ = FREE.try_send(buffer); // has space for all of them
    }

    static STACK: ConstStaticCell<Stack<STACK_BYTES>> = ConstStaticCell::new(Stack::new());
    esp_rtos::start_second_core(cpu_control, STACK.take(), move || {
        static EXECUTOR: StaticCell<Executor> = StaticCell::new();
        let executor = EXECUTOR.init(Executor::new());
        executor.run(|spawner: Spawner| spawner.spawn(work(terrain).unwrap()));
    });
}

#[embassy_executor::task]
async fn work(terrain: Terrain) {
    #[unsafe(link_section = ".bss.scratch")]
    static SCRATCH: ConstStaticCell<Scratch> = ConstStaticCell::new(Scratch::new());
    let scratch = SCRATCH.take();
    loop {
        let mut job = JOBS.receive().await;
        let begin = Instant::now();
        let mut out = Writer::new(job.buffer);
        chunk::write(&mut out, scratch, &terrain, job.chunk.0, job.chunk.1);
        job.len = out.len();
        status::count_chunk(begin.elapsed(), job.len);
        DONE[job.player].signal(job);
    }
}

/// Sends a chunk to a player, who must not be waiting for another one already.
pub async fn send(
    player: usize,
    chunk: (i32, i32),
    socket: &mut TcpSocket<'_>,
) -> Result<(), Error> {
    let buffer = FREE.receive().await;
    let job = Job {
        player,
        chunk,
        buffer,
        len: 0,
    };
    JOBS.send(job).await;
    let job = DONE[player].wait().await;
    let result = write_all(socket, &job.buffer[..job.len]).await;
    FREE.send(job.buffer).await;
    result
}
