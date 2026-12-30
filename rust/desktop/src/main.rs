//! Runs the server on a PC, for testing with a real client.
//!
//! Usage: `desktop [address] [seed]`. By default only programs on this PC can connect.

use std::{
    env,
    io::{self, ErrorKind, Read, Write},
    net::{TcpListener, TcpStream},
    sync::atomic::{AtomicI32, AtomicUsize, Ordering::Relaxed},
    thread,
    time::{Duration, Instant},
};

use mc_core::session::{Output, ServerInfo, Session, Workspace, World};

/// As many as the ESP32 has buffers for.
const MAX_PLAYERS: usize = 4;

static ONLINE: AtomicUsize = AtomicUsize::new(0);
static NEXT_ID: AtomicI32 = AtomicI32::new(1);

fn main() -> io::Result<()> {
    let address = env::args().nth(1).unwrap_or("127.0.0.1:25565".into());
    let seed = env::args()
        .nth(2)
        .map_or(1, |s| s.parse().expect("the seed must be a number"));
    let world: &World = Box::leak(Box::new(World::new(seed)));
    let listener = TcpListener::bind(&address)?;
    println!("Listening on {address}, world {seed}");
    for stream in listener.incoming() {
        let stream = stream?;
        thread::spawn(move || {
            let mut session = Session::new(NEXT_ID.fetch_add(1, Relaxed));
            let begin = Instant::now();
            let mut sent = 0;
            let result = serve(stream, &mut session, world, begin, &mut sent);
            if session.is_playing() {
                ONLINE.fetch_sub(1, Relaxed);
                println!(
                    "{} left after {:.0} s and {sent} bytes: {}",
                    session.name(),
                    begin.elapsed().as_secs_f32(),
                    result.map_or_else(|e| e.to_string(), |()| "closed by the server".into()),
                );
            }
        });
    }
    Ok(())
}

fn serve(
    mut stream: TcpStream,
    session: &mut Session,
    world: &World,
    begin: Instant,
    sent: &mut usize,
) -> io::Result<()> {
    stream.set_nodelay(true)?;
    stream.set_read_timeout(Some(Duration::from_millis(500)))?;
    stream.set_write_timeout(Some(Duration::from_secs(10)))?;
    let mut work = Box::new(Workspace::new());
    let mut received = [0; 1024];
    loop {
        let info = ServerInfo {
            online: ONLINE.load(Relaxed),
            max_players: MAX_PLAYERS,
        };
        let now = begin.elapsed().as_millis() as u64;
        let bytes = match session.send(now, info, world, &mut work) {
            Output::Buffer(n) => &work.out[..n],
            Output::Static(bytes) => bytes,
            Output::Close => return Ok(()),
            Output::Idle => {
                let n = match stream.read(&mut received) {
                    Ok(0) => return Err(ErrorKind::UnexpectedEof.into()),
                    Ok(n) => n,
                    Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => 0,
                    Err(e) => return Err(e),
                };
                let was_playing = session.is_playing();
                let result = if n > 0 {
                    session.receive(&received[..n])
                } else {
                    Ok(())
                };
                if session.is_playing() && !was_playing {
                    ONLINE.fetch_add(1, Relaxed);
                    println!("{} joined", session.name());
                }
                result.map_err(|_| io::Error::from(ErrorKind::InvalidData))?;
                continue;
            }
        };
        stream.write_all(bytes)?;
        *sent += bytes.len();
    }
}
