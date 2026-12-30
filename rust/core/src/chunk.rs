//! Encodes chunks for the client.

use crate::{
    bytes::{Counter, Put, Writer},
    deflate::Deflate,
    generated::ids::{block, packet::play::clientbound, registry},
};

/// Height of the world in sections of 16 blocks, as the overworld dimension type defines it.
const SECTIONS: usize = 24;
/// Y coordinate of the lowest block.
const MIN_Y: i32 = -64;

/// The flat world's layers from the bottom up. Everything above is air.
const LAYERS: [u16; 4] = [block::BEDROCK, block::DIRT, block::DIRT, block::GRASS_BLOCK];
/// Y coordinate of a player standing on the ground.
pub const FLOOR_Y: i32 = MIN_Y + LAYERS.len() as i32;

/// Bytes of one layer of light values, or of block numbers at 4 bits each.
const LAYER_BYTES: usize = 128;
const LIGHT_BYTES: usize = 2048;

/// Writes a complete, compressed chunk packet of the flat world.
pub fn write(out: &mut Writer, x: i32, z: i32) {
    let mut size = Counter::default();
    contents(&mut size, x, z);

    let start = out.len();
    out.varint(size.0 as i32);
    let mut deflate = Deflate::new(out);
    contents(&mut deflate, x, z);
    deflate.finish();
    let mut len = [0; crate::varint::MAX_LEN];
    let n = crate::varint::write((out.len() - start) as i32, &mut len);
    out.insert(start, &len[..n]);
}

fn contents(out: &mut impl Put, x: i32, z: i32) {
    out.varint(clientbound::LEVEL_CHUNK_WITH_LIGHT);
    out.i32(x);
    out.i32(z);
    out.varint(0); // height maps are optional

    let mut size = Counter::default();
    sections(&mut size);
    out.varint(size.0 as i32);
    sections(out);

    out.varint(0); // no block entities
    light(out);
}

fn sections(out: &mut impl Put) {
    const PALETTE: [u16; 4] = [block::AIR, block::BEDROCK, block::DIRT, block::GRASS_BLOCK];
    out.u16(LAYERS.len() as u16 * 256); // blocks other than air
    out.u16(0); // fluids
    out.u8(4); // bits per block
    out.varint(PALETTE.len() as i32);
    for state in PALETTE {
        out.varint(state.into());
    }
    for layer in LAYERS {
        let index = PALETTE.iter().position(|&state| state == layer).unwrap() as u8;
        out.repeat(&[index << 4 | index], LAYER_BYTES);
    }
    out.repeat(&[0], (16 - LAYERS.len()) * LAYER_BYTES);
    biome(out);

    for _ in 1..SECTIONS {
        out.u16(0);
        out.u16(0);
        out.u8(0); // the whole section is one block
        out.varint(block::AIR.into());
        biome(out);
    }
}

/// The biomes of one section: plains everywhere.
fn biome(out: &mut impl Put) {
    out.u8(0);
    out.varint(registry::BIOME_PLAINS);
}

/// Daylight above the ground and no light from blocks.
///
/// Light also covers one section below the world and one above it.
fn light(out: &mut impl Put) {
    const ALL: u32 = (1 << (SECTIONS + 2)) - 1;
    const BELOW_WORLD: u32 = 1;
    let sky_light = ALL & !BELOW_WORLD;
    for mask in [sky_light, 0, BELOW_WORLD, ALL] {
        out.bit_set(mask);
    }

    out.varint(sky_light.count_ones() as i32);
    let dark = LAYERS.len() * LAYER_BYTES;
    out.varint(LIGHT_BYTES as i32);
    out.repeat(&[0], dark);
    out.repeat(&[0xFF], LIGHT_BYTES - dark);
    for _ in 1..sky_light.count_ones() {
        out.varint(LIGHT_BYTES as i32);
        out.repeat(&[0xFF], LIGHT_BYTES);
    }

    out.varint(0);
}
