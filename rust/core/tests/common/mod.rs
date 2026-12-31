//! Decodes what the server sends, following the protocol documentation.

#![allow(dead_code, reason = "each test program uses a different part")]

pub mod client;
pub mod site;

use mc_core::bytes::Reader;

pub struct Chunk {
    pub position: (i32, i32),
    /// Y coordinates below which nothing gets wet in the rain, for all 256 columns.
    pub heights: Vec<i32>,
    /// Block states from the bottom up, 256 per layer.
    pub blocks: Vec<u16>,
    /// 16 biomes per layer of 4 blocks.
    pub biomes: Vec<i32>,
    /// Sky light with one extra section below and above. `None` where a section is dark.
    pub sky_light: Vec<Option<Vec<u8>>>,
}

/// Decodes a chunk packet's contents and checks everything that can be checked without the world.
pub fn decode_chunk(contents: &[u8], is_air: u16, is_water: u16) -> Chunk {
    let int = |r: &mut Reader| i32::from_be_bytes(r.take(4).unwrap().try_into().unwrap());
    let mut chunk = Reader(contents);
    let position = (int(&mut chunk), int(&mut chunk));
    const MOTION_BLOCKING: i32 = 4;
    let head = [(); 3].map(|()| chunk.varint().unwrap());
    assert_eq!(head, [1, MOTION_BLOCKING, 37], "height maps");
    let longs = chunk.take(37 * 8).unwrap().as_chunks().0.iter();
    let heights = longs.flat_map(|&long| {
        let long = u64::from_be_bytes(long);
        (0..7).map(move |i| (long >> (9 * i) & 0x1FF) as i32 - 64)
    });
    let heights = heights.take(256).collect();
    let size = chunk.varint().unwrap() as usize;
    let mut sections = Reader(chunk.take(size).unwrap());
    let (mut blocks, mut biomes) = (Vec::new(), Vec::new());
    while !sections.0.is_empty() {
        let count = usize::from(sections.u16().unwrap());
        let fluids = usize::from(sections.u16().unwrap());
        let states = container(&mut sections, 4096, 4..=8);
        assert_eq!(
            count,
            states.iter().filter(|&&s| s != is_air.into()).count()
        );
        assert_eq!(
            fluids,
            states.iter().filter(|&&s| s == is_water.into()).count()
        );
        blocks.extend(states.iter().map(|&s| s as u16));
        biomes.extend(container(&mut sections, 64, 1..=3));
    }
    assert_eq!(blocks.len(), 384 * 256);
    assert_eq!(chunk.varint(), Some(0), "block entities");

    let mut mask = || {
        let len = chunk.varint().unwrap() as usize;
        let bytes = chunk.take(len).unwrap().iter().rev();
        bytes.fold(0u64, |mask, &byte| mask << 8 | u64::from(byte))
    };
    let (sky, block_light, no_sky, no_block_light) = (mask(), mask(), mask(), mask());
    assert_eq!((sky | no_sky, sky & no_sky), ((1 << 26) - 1, 0));
    assert_eq!((block_light, no_block_light), (0, (1 << 26) - 1));
    assert_eq!(chunk.varint(), Some(sky.count_ones() as i32));
    let sky_light = (0..26)
        .map(|section| {
            (sky >> section & 1 == 1).then(|| {
                assert_eq!(chunk.varint(), Some(2048));
                let bytes = chunk.take(2048).unwrap();
                bytes.iter().flat_map(|b| [b & 0xF, b >> 4]).collect()
            })
        })
        .collect();
    assert_eq!(chunk.varint(), Some(0));
    assert!(chunk.0.is_empty());
    Chunk {
        position,
        heights,
        blocks,
        biomes,
        sky_light,
    }
}

/// Decodes a paletted container.
fn container(
    data: &mut Reader,
    entries: usize,
    allowed: std::ops::RangeInclusive<usize>,
) -> Vec<i32> {
    let bits = data.u8().unwrap() as usize;
    if bits == 0 {
        return vec![data.varint().unwrap(); entries];
    }
    assert!(allowed.contains(&bits), "{bits} bits");
    let palette: Vec<i32> = (0..data.varint().unwrap())
        .map(|_| data.varint().unwrap())
        .collect();
    let per_long = 64 / bits;
    let longs: Vec<u64> = (0..entries.div_ceil(per_long))
        .map(|_| data.i64().unwrap() as u64)
        .collect();
    (0..entries)
        .map(|i| {
            let index = longs[i / per_long] >> (i % per_long * bits);
            palette[index as usize & ((1 << bits) - 1)]
        })
        .collect()
}

/// Unpacks one packet in the format used after compression has been turned on.
pub fn unpack(frame: &[u8], threshold: usize) -> Vec<u8> {
    let mut reader = Reader(frame);
    let size = reader.varint().unwrap() as usize;
    if size == 0 {
        return reader.0.to_vec();
    }
    assert!(size >= threshold, "clients may refuse this");
    let contents = miniz_oxide::inflate::decompress_to_vec_zlib(reader.0).unwrap();
    assert_eq!(contents.len(), size);
    contents
}
