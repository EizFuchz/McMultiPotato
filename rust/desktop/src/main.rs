//! Runs the server on a PC, for testing with a real client.
//!
//! Usage: `desktop [address] [seed]`. By default only programs on this PC can connect.
//! What players build is kept in `world-<seed>.dat` in the current folder.

mod storage;

use std::{
    env,
    io::{self, ErrorKind, Read, Write},
    net::{TcpListener, TcpStream},
    sync::{Mutex, MutexGuard, PoisonError},
    thread,
    time::{Duration, Instant},
};

use mc_core::{
    bytes::Writer,
    chunk::{self, Scratch},
    edits::{Edits, Index},
    game::{Game, Parts},
    session::{Host, Output, SEND_BUFFER, Session},
};
use storage::FileFlash;

struct Server {
    game: Mutex<Game<'static, FileFlash>>,
    begin: Instant,
}

impl Server {
    /// If one connection crashed, the others can go on.
    fn game(&self) -> MutexGuard<'_, Game<'static, FileFlash>> {
        self.game.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn main() -> io::Result<()> {
    let address = env::args().nth(1).unwrap_or("127.0.0.1:25565".into());
    let seed = env::args()
        .nth(2)
        .map_or(1, |s| s.parse().expect("the seed must be a number"));
    let file = format!("world-{seed}.dat");
    let flash = FileFlash::open(&file)?;
    let index = Box::leak(Box::new(Index::new()));
    let edits = Edits::open(flash, storage::SECTORS, seed, index)
        .map_err(|_| io::Error::other(format!("cannot use {file}")))?;
    let (used, size) = edits.usage();
    println!("World {seed} is in {file}, {used} of {size} pages used");

    let parts = Box::leak(Box::new(Parts::new()));
    let server: &Server = Box::leak(Box::new(Server {
        game: Mutex::new(Game::new(seed, edits, parts)),
        begin: Instant::now(),
    }));
    thread::spawn(|| {
        loop {
            for _ in 0..5 {
                thread::sleep(Duration::from_millis(100));
                let _ = server.game().make_space();
            }
            if server.game().tidy_up().is_err() {
                println!("The world storage failed");
            }
        }
    });
    let listener = TcpListener::bind(&address)?;
    println!("Listening on {address}");
    for stream in listener.incoming() {
        let stream = stream?;
        thread::spawn(move || {
            let Ok(address) = stream.local_addr() else {
                return; // the client is gone already
            };
            let mut session = Session::new(Host::Pc(address.ip()));
            let begin = Instant::now();
            let mut sent = 0;
            let result = serve(stream, &mut session, server, &mut sent);
            if session.is_playing() {
                println!(
                    "{} left after {:.0} s and {sent} bytes: {}",
                    session.name(),
                    begin.elapsed().as_secs_f32(),
                    result.map_or_else(|e| e.to_string(), |()| "closed by the server".into()),
                );
            }
            session.leave(&mut server.game());
        });
    }
    Ok(())
}

/// Whether reading only failed because nothing has come yet.
fn is_nothing(error: &io::Error) -> bool {
    /// Windows sometimes says that it isn't done yet instead of that the time is over.
    const PENDING: i32 = 997;
    matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut)
        || cfg!(windows) && error.raw_os_error() == Some(PENDING)
}

fn serve(
    mut stream: TcpStream,
    session: &mut Session,
    server: &Server,
    sent: &mut usize,
) -> io::Result<()> {
    stream.set_nodelay(true)?;
    stream.set_read_timeout(Some(Duration::from_millis(50)))?;
    stream.set_write_timeout(Some(Duration::from_secs(10)))?;
    let mut buffer = [0; SEND_BUFFER];
    let mut scratch = Scratch::new();
    let terrain = server.game().world.terrain;
    let mut received = [0; 1024];
    // Whether there is nothing left to send. What the player does comes first, and does not wait
    // for chunks.
    let mut idle = false;
    loop {
        stream.set_nonblocking(!idle)?;
        let read = stream.read(&mut received);
        stream.set_nonblocking(false)?;
        match read {
            Ok(0) => return Err(ErrorKind::UnexpectedEof.into()),
            Ok(n) => session
                .receive(&received[..n], &mut server.game())
                .map_err(|_| io::Error::from(ErrorKind::InvalidData))?,
            Err(e) if is_nothing(&e) => {}
            Err(e) => return Err(e),
        }
        let now = server.begin.elapsed().as_millis() as u64;
        let was_playing = session.is_playing();
        let output = session.send(now, &mut server.game(), &mut buffer);
        if session.is_playing() && !was_playing {
            println!("{} joined", session.name());
        }
        idle = false;
        let bytes = match output {
            Output::Buffer(n) => &buffer[..n],
            Output::Chunk(x, z) => {
                let mut out = Writer::new(&mut buffer);
                chunk::write(&mut out, &mut scratch, &terrain, x, z);
                let len = out.len();
                &buffer[..len]
            }
            Output::Static(bytes) => bytes,
            Output::Close => return Ok(()),
            Output::Idle => {
                idle = true;
                continue;
            }
        };
        stream.write_all(bytes)?;
        *sent += bytes.len();
    }
}
