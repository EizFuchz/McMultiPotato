//! Checks encoded chunks block by block against the terrain.

mod common;

use std::thread;

use common::{decode_chunk, unpack};
use mc_core::{
    blocks::stops_rain,
    bytes::{Reader, Writer},
    chunk::{self, Scratch},
    generated::ids::{COMPRESSION_THRESHOLD, block, packet::play::clientbound},
    session::SEND_BUFFER,
    terrain::{MIN_Y, Terrain, WATER_Y},
};

/// Encodes a chunk and returns it decoded, with its compressed size.
fn encode(terrain: &Terrain, x: i32, z: i32) -> (common::Chunk, usize) {
    let mut buffer = [0; SEND_BUFFER];
    let mut out = Writer::new(&mut buffer);
    chunk::write(&mut out, &mut Scratch::new(), terrain, x, z);
    assert!(!out.overflowed(), "chunk {x} {z} is too large");
    let size = out.len();
    let mut frame = Reader(out.written());
    assert_eq!(frame.varint(), Some(size as i32 - 3));
    let contents = unpack(frame.0, COMPRESSION_THRESHOLD);
    let mut packet = Reader(&contents);
    assert_eq!(packet.varint(), Some(clientbound::LEVEL_CHUNK_WITH_LIGHT));
    (decode_chunk(packet.0, block::AIR), size)
}

#[test]
fn blocks_light_and_biomes_match_the_terrain() {
    thread::scope(|scope| {
        for seed in 0..12 {
            scope.spawn(move || {
                let terrain = Terrain::new(seed);
                for i in 0..12 {
                    // neighbours and places far apart, on both sides of zero
                    let (x, z) = (i * i * 7 - 60, 40 - i * 13);
                    check(&terrain, x, z);
                }
            });
        }
    });
}

fn check(terrain: &Terrain, chunk_x: i32, chunk_z: i32) {
    let (chunk, _) = encode(terrain, chunk_x, chunk_z);
    assert_eq!(chunk.position, (chunk_x, chunk_z));
    for (i, &state) in chunk.blocks.iter().enumerate() {
        let y = MIN_Y + (i / 256) as i32;
        let (x, z) = (
            chunk_x * 16 + (i % 16) as i32,
            chunk_z * 16 + (i / 16 % 16) as i32,
        );
        let expected = terrain.block(x, y, z);
        assert_eq!(state, expected, "block at {x} {y} {z}");
    }
    for z in 0..16 {
        for x in 0..16 {
            let column = terrain.column(chunk_x * 16 + x, chunk_z * 16 + z);
            for y in MIN_Y - 16..336 {
                let expected = match y {
                    _ if y <= column.ground.into() => 0,
                    ..=WATER_Y => (14 - (WATER_Y - y)).max(0),
                    _ => 15,
                };
                let layer = (y - MIN_Y + 16) as usize;
                let light = chunk.sky_light[layer / 16].as_ref();
                let light = light.map_or(0, |l| l[layer % 16 * 256 + (z * 16 + x) as usize]);
                assert_eq!(i32::from(light), expected, "light at {x} {y} {z}");
            }
        }
    }
    for (i, &height) in chunk.heights.iter().enumerate() {
        let mut column = chunk.blocks.iter().skip(i).step_by(256);
        let highest = column.rposition(|&state| stops_rain(state)).unwrap();
        assert_eq!(height, MIN_Y + highest as i32 + 1, "height of column {i}");
    }
    let column = terrain.column(chunk_x * 16 + 6, chunk_z * 16 + 10);
    for layer in chunk.biomes.chunks(16) {
        assert_eq!(layer[2 * 4 + 1], i32::from(column.kind.look().biome));
    }
}

/// What is left out of a section would be there for the server, but not for its clients.
#[test]
fn all_blocks_fit_into_the_chunks() {
    let most: Vec<usize> = thread::scope(|scope| {
        let workers: Vec<_> = (0..16)
            .map(|seed| {
                scope.spawn(move || {
                    let terrain = Terrain::new(seed);
                    let places = (0..1600).map(|i| (i % 40 * 5 - 99, i / 40 * 5 - 99));
                    let different = places.map(|(x, z)| {
                        let (chunk, _) = encode(&terrain, x, z);
                        let sections = chunk.blocks.chunks(4096).map(|section| {
                            let mut states = section.to_vec();
                            states.sort_unstable();
                            states.dedup();
                            states.len()
                        });
                        let most = sections.max().unwrap();
                        if most > 16 {
                            check(&terrain, x, z); // these are encoded in another way
                        }
                        most
                    });
                    different.collect::<Vec<_>>()
                })
            })
            .collect();
        let results = workers.into_iter().map(|w| w.join().unwrap());
        results.flatten().collect()
    });
    let count = |different: usize| most.iter().filter(|&&most| most == different).count();
    println!("{:?}", (1..=32).map(count).collect::<Vec<_>>());
    let more = (17..25).map(count).sum::<usize>();
    assert!(more > 0 && (25..=32).map(count).sum::<usize>() == 0);
}

#[test]
fn chunks_are_small() {
    let sizes: Vec<usize> = thread::scope(|scope| {
        let workers: Vec<_> = (0..16)
            .map(|seed| {
                scope.spawn(move || {
                    let terrain = Terrain::new(seed);
                    let places = (0..900).map(|i| (i % 30 * 3 - 45, i / 30 * 3 - 45));
                    places
                        .map(|(x, z)| encode(&terrain, x, z).1)
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        let results = workers.into_iter().map(|w| w.join().unwrap());
        results.flatten().collect()
    });
    let mut sorted = sizes.clone();
    sorted.sort();
    let at = |percent: usize| sorted[(sorted.len() - 1) * percent / 100];
    let average = sizes.iter().sum::<usize>() / sizes.len();
    println!(
        "{} chunks: {average} bytes on average, median {}, 99 % up to {}, largest {}",
        sizes.len(),
        at(50),
        at(99),
        at(100)
    );
    assert!(average < 3000 && at(100) < SEND_BUFFER * 3 / 4);
}

#[test]
fn the_same_seed_always_gives_the_same_world() {
    // Other numbers here mean that existing worlds change.
    let terrain = Terrain::new(1);
    let mut sum = 0u32;
    for i in -500..500 {
        let column = terrain.column(i * 37, i * -53);
        sum = sum.rotate_left(5) ^ column.ground as u32 ^ (column.kind as u32) << 8;
    }
    assert_eq!((sum, terrain.spawn()), (229152319, (8, 67, 8)));
}

#[test]
fn every_seed_has_a_dry_start() {
    let mut kinds = [0; 32];
    for seed in (0..400).chain((1..100).map(|i| u32::MAX / i)) {
        let terrain = Terrain::new(seed);
        let (x, y, z) = terrain.spawn();
        let column = terrain.column(x, z);
        let ground = i32::from(column.ground);
        assert!(ground > WATER_Y && y == ground + 1, "seed {seed}");
        assert!(x.abs() < 2000 && z.abs() < 2000, "seed {seed}: {x} {z}");
        assert_eq!(terrain.block(x, y + 1, z), block::AIR, "seed {seed}");
        kinds[column.kind as usize] += 1;
    }
    let several = kinds.iter().filter(|&&count| count > 0).count();
    println!("{kinds:?}");
    assert!(several > 7, "{kinds:?}");
}
