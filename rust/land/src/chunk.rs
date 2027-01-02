//! Encodes chunks of the generated world for the client.
//!
//! Each section is worked out once and compressed right away, so the whole chunk never exists in
//! memory. The compressor is told where repetitions are: a row of blocks is often the same as its
//! neighbour, and nearly always the same as the row below.

use crate::{
    bytes::{Put, Writer},
    deflate::Deflate,
    ids::{block, packet::play::clientbound},
    terrain::{
        Column, DEEPSLATE_Y, FILLER, HIGHEST_CANE, Kind, MIN_Y, Pillar, Terrain, Tree, WATER_Y,
    },
};

/// Height of the world in sections of 16 blocks, as the overworld dimension type defines it.
pub const SECTIONS: i32 = 24;

/// More trees than this in and around a chunk are left out. The terrain never comes close.
const MAX_TREES: usize = 36;
/// Different blocks in a section, including air. The rest is left out. The terrain never comes
/// close.
const MAX_PALETTE: usize = 32;
/// As many of them can be told apart with 4 bits.
const FEW: usize = 16;
/// Different biomes in a chunk. The rest is shown as the first one.
const MAX_BIOMES: usize = 4;

/// Bytes of light in a section, and that number as a VarInt.
const LIGHT_BYTES: usize = 2048;
const LIGHT_BYTES_PREFIX: [u8; 2] = [0x80, 0x10];

/// 16 by 16 values of 4 bits, as words of which the lowest byte is sent first. Each row along X
/// takes two of them.
type Layer = [u32; 32];

/// Turns layers that contain only the differences to the layer below into complete ones.
fn add_up(layers: &mut [Layer; 16]) {
    let mut rest = &mut layers[..];
    while let [below, above @ ..] = rest {
        if let Some(layer) = above.first_mut() {
            for (word, below) in layer.iter_mut().zip(below) {
                *word ^= *below;
            }
        }
        rest = above;
    }
}

/// Bytes of the sections' size, which is only known at the end.
const SIZE_BYTES: usize = 3;

/// Working memory for one chunk at a time.
pub struct Scratch {
    columns: [Column; 256],
    trees: [Option<Tree>; MAX_TREES],
    layers: [Layer; 16],
}

impl Scratch {
    pub const fn new() -> Self {
        Self {
            columns: [Column::EMPTY; 256],
            trees: [None; MAX_TREES],
            layers: [[0; 32]; 16],
        }
    }
}

impl Default for Scratch {
    fn default() -> Self {
        Self::new()
    }
}

/// The blocks that occur in a section. Their position is the number used in its rows.
struct Palette {
    states: [u16; MAX_PALETTE],
    len: usize,
}

impl Palette {
    /// Air is always the first one.
    const fn new() -> Self {
        Self {
            states: [block::AIR; MAX_PALETTE],
            len: 1,
        }
    }

    /// The number of `state`, or that of air if there is no space left.
    #[inline(never)]
    fn index(&mut self, state: u16) -> u32 {
        if let Some(i) = self.states[..self.len].iter().position(|&s| s == state) {
            return i as u32;
        }
        if self.len == MAX_PALETTE {
            return 0;
        }
        self.states[self.len] = state;
        self.len += 1;
        self.len as u32 - 1
    }
}

/// The biomes of a chunk, as every one of its sections sends them.
struct Biomes {
    bytes: [u8; 24],
    len: usize,
}

impl Biomes {
    /// One biome per 4 by 4 columns, the same at every height.
    fn new(columns: &[Column; 256]) -> Self {
        let mut states = [0; MAX_BIOMES];
        let mut count = 0;
        let mut indexes = [0; 16];
        for (i, index) in indexes.iter_mut().enumerate() {
            let column = &columns[i / 4 * 64 + 32 + i % 4 * 4 + 2];
            let biome = column.kind.look().biome;
            *index = match states[..count].iter().position(|&b| b == biome) {
                Some(known) => known,
                None if count < MAX_BIOMES => {
                    states[count] = biome;
                    count += 1;
                    count - 1
                }
                None => 0,
            };
        }
        let mut biomes = Self {
            bytes: [0; 24],
            len: 0,
        };
        let mut out = Writer::new(&mut biomes.bytes);
        let bits = usize::BITS - (count - 1).leading_zeros();
        out.u8(bits as u8);
        if bits > 0 {
            out.varint(count as i32);
        }
        for state in &states[..count] {
            out.varint((*state).into());
        }
        // 64 biomes, of which every 16 are the same
        let layer = (0..16).fold(0, |bits_so_far, i| {
            bits_so_far | (indexes[i] as u64) << (i as u32 * bits)
        });
        match bits {
            0 => {}
            1 => out.i64((layer * 0x0001_0001_0001_0001) as i64),
            _ => (0..2).for_each(|_| out.i64((layer * 0x1_0000_0001) as i64)),
        }
        biomes.len = out.len();
        biomes
    }
}

/// Writes a complete, compressed chunk packet of the generated world.
pub fn write(out: &mut Writer, scratch: &mut Scratch, terrain: &Terrain, x: i32, z: i32) {
    let start = out.len();
    // The packet's length and its length before compression, both filled in at the end.
    out.put(&[0; 6]);
    let mut deflate = Deflate::<SIZE_BYTES>::new(out);
    deflate.varint(clientbound::LEVEL_CHUNK_WITH_LIGHT);
    deflate.i32(x);
    deflate.i32(z);
    let world = Extent::load(scratch, terrain, x, z);
    heights(&mut deflate, scratch, &world);
    deflate.leave_gap();

    let biomes = Biomes::new(&scratch.columns);
    let mut section = 0;
    while section < SECTIONS {
        let base = MIN_Y + section * 16;
        let uniform = |state: u16, count: u16| {
            let mut bytes = [0; 40];
            let mut out = Writer::new(&mut bytes);
            out.u16(count);
            out.u16(0); // fluids
            out.u8(0); // the whole section is one block
            out.varint(state.into());
            out.put(&biomes.bytes[..biomes.len]);
            let len = out.len();
            (bytes, len)
        };
        // Sections of only one block come in groups. These are the ones below a Y coordinate.
        let until = |y: i32| (y - MIN_Y) / 16 - section;
        let solid = world.lowest_ground - FILLER;
        let deep = base > MIN_Y && base + 15 < solid;
        let (count, (bytes, len)) = if base > world.top {
            (SECTIONS - section, uniform(block::AIR, 0))
        } else if deep && base < DEEPSLATE_Y {
            let count = until(solid.min(DEEPSLATE_Y));
            (count, uniform(block::DEEPSLATE, 4096))
        } else if deep {
            (until(solid), uniform(block::STONE, 4096))
        } else {
            mixed_section(&mut deflate, scratch, &world, base);
            deflate.put(&biomes.bytes[..biomes.len]);
            section += 1;
            continue;
        };
        deflate.repeat(&bytes[..len], count as usize);
        section += count;
    }
    let sections_len = deflate.len();
    deflate.varint(0); // no block entities
    light(&mut deflate, scratch, &world);

    let plain_len = deflate.finish(&long_varint(sections_len));
    let len = out.len() - start - 3;
    if let Some(space) = out.written().get_mut(start..start + 6) {
        space[..3].copy_from_slice(&long_varint(len));
        space[3..].copy_from_slice(&long_varint(plain_len));
    }
}

/// A VarInt that always takes 3 bytes, so that it can be filled in later.
fn long_varint(value: usize) -> [u8; SIZE_BYTES] {
    debug_assert!(value < 1 << 21);
    [
        value as u8 | 0x80,
        (value >> 7) as u8 | 0x80,
        (value >> 14) as u8,
    ]
}

/// The heights that decide which sections are all the same.
struct Extent {
    x: i32,
    z: i32,
    lowest_ground: i32,
    /// The highest solid or water block.
    surface: i32,
    /// The highest block of any kind.
    top: i32,
}

impl Extent {
    /// Works out the columns and trees of a chunk.
    fn load(scratch: &mut Scratch, terrain: &Terrain, chunk_x: i32, chunk_z: i32) -> Self {
        let (x, z) = (chunk_x.wrapping_mul(16), chunk_z.wrapping_mul(16));
        terrain.chunk(x, z, &mut scratch.columns);
        let (mut lowest, mut highest, mut top) = (i32::MAX, WATER_Y, WATER_Y);
        for column in &scratch.columns {
            let ground = column.ground.into();
            lowest = lowest.min(ground);
            highest = highest.max(ground);
            top = top.max(ground + column.plant_height());
        }
        scratch.trees = [None; MAX_TREES];
        let trees = terrain.chunk_trees(x, z, &scratch.columns);
        for (slot, tree) in scratch.trees.iter_mut().zip(trees) {
            top = top.max(tree.top());
            *slot = Some(tree);
        }
        Self {
            x,
            z,
            lowest_ground: lowest,
            surface: highest,
            top,
        }
    }
}

/// Writes how high the world is in each column, not counting what rain falls through. The client lets rain fall down
/// to there.
#[inline(never)]
fn heights<const N: usize>(out: &mut Deflate<N>, scratch: &mut Scratch, world: &Extent) {
    const MOTION_BLOCKING: i32 = 4;
    const BITS: u32 = 9;
    const IN_LONG: usize = 7;
    const LONGS: usize = 256_usize.div_ceil(IN_LONG);
    let space = scratch.layers.as_flattened_mut();
    let (heights, longs) = space.split_at_mut(256);
    let above = |y: i32| (y + 1 - MIN_Y) as u32;
    for (height, column) in heights.iter_mut().zip(&scratch.columns) {
        let pumpkin = i32::from(column.plant == block::PUMPKIN); // the only high one
        *height = above(i32::from(column.ground).max(WATER_Y) + pumpkin);
    }
    for tree in scratch.trees.iter().flatten() {
        const REACH: i32 = 2;
        // How high it is at each distance from the trunk.
        let mut highest = [[0; REACH as usize + 1]; REACH as usize + 1];
        for y in tree.ground + 1..=tree.top() {
            let (radius, both) = tree.leaves(y).unwrap_or((0, 0));
            for z in 0..=radius {
                for x in 0..=radius.min(both - z) {
                    highest[z as usize][x as usize] = above(y);
                }
            }
        }
        let (tree_x, tree_z) = (tree.x - world.x, tree.z - world.z);
        let inside = |center: i32| (center - REACH).max(0)..=(center + REACH).min(15);
        for z in inside(tree_z) {
            for x in inside(tree_x) {
                let highest = highest[z.abs_diff(tree_z) as usize][x.abs_diff(tree_x) as usize];
                let i = (z * 16 + x) as usize;
                let column = &scratch.columns[i];
                let plant = above(i32::from(column.ground) + column.plant_height());
                if column.gives_way() || highest > plant {
                    heights[i] = highest.max(heights[i]);
                }
            }
        }
    }

    let longs = &mut longs[..LONGS * 2];
    for (long, heights) in longs
        .as_chunks_mut()
        .0
        .iter_mut()
        .zip(heights.chunks(IN_LONG))
    {
        let bits = heights.iter().rev();
        let bits = bits.fold(0, |bits: u64, &height| bits << BITS | u64::from(height));
        let bits = bits.swap_bytes(); // the highest one comes first
        *long = [bits as u32, (bits >> 32) as u32];
    }
    out.varint(1);
    out.varint(MOTION_BLOCKING);
    out.varint(LONGS as i32);
    out.put_longs(longs);
}

/// Where a block's number belongs in a [`Layer`]: the word, and how far it is shifted. Rows are
/// sent backwards.
fn block_place(x: usize, z: usize) -> (usize, usize) {
    (z * 2 + ((x / 8) ^ 1), (x % 8 * 4) ^ 24)
}

/// Writes a section with different blocks, except for its biomes.
fn mixed_section<const N: usize>(
    out: &mut Deflate<N>,
    scratch: &mut Scratch,
    world: &Extent,
    base: i32,
) {
    let mut palette = Palette::new();
    let (mut blocks, fluids) = fill_section(scratch, &mut palette, world, base);
    let halves = [base, base + 8];
    let is_wide = palette.len > FEW;
    if is_wide {
        palette = Palette::new();
        blocks = (halves
            .iter()
            .map(|&y| fill_wide(scratch, &mut palette, world, y)))
        .sum();
    }

    out.u16(blocks as u16);
    out.u16(fluids as u16);
    out.u8(if is_wide { 8 } else { 4 }); // bits per block
    out.varint(palette.len as i32);
    for &state in &palette.states[..palette.len] {
        out.varint(state.into());
    }
    if !is_wide {
        return out.put_layers(&scratch.layers);
    }
    for y in halves {
        fill_wide(scratch, &mut palette, world, y);
        out.put_layers(scratch.layers.as_flattened().as_chunks::<64>().0);
    }
}

/// Works out half of a section with 8 bits for each block, and returns how many there are. This
/// takes longer than [`fill_section`], but hardly any section has that many different ones.
#[inline(never)]
fn fill_wide(scratch: &mut Scratch, palette: &mut Palette, world: &Extent, base: i32) -> i32 {
    let mut blocks = 0;
    let (layers, _) = scratch.layers.as_flattened_mut().as_chunks_mut::<64>();
    layers.fill([0; 64]);
    for (i, &column) in scratch.columns.iter().enumerate() {
        let (x, z) = (i % 16, i / 16);
        // Rows are sent backwards, half of them at a time.
        let (word, shift) = (z * 4 + ((x / 4) ^ 1), ((x % 4) ^ 3) * 8);
        let trees = scratch.trees.iter().flatten().copied();
        let pillar = Pillar::new(world.x + x as i32, world.z + z as i32, column, trees);
        for (y, layer) in (base..).zip(&mut *layers) {
            let state = pillar.block(y);
            blocks += i32::from(state != block::AIR);
            layer[word] |= palette.index(state) << shift;
        }
    }
    blocks
}

/// Works out the blocks of a section, and returns how many there are and how many of them are
/// fluids. Only the numbers of the first [`FEW`] different blocks are right.
#[inline(never)]
fn fill_section(
    scratch: &mut Scratch,
    palette: &mut Palette,
    world: &Extent,
    base: i32,
) -> (i32, i32) {
    let (mut blocks, mut fluids) = (0, 0);
    let stone = palette.index(if base < DEEPSLATE_Y {
        block::DEEPSLATE
    } else {
        block::STONE
    });

    let layers = &mut scratch.layers;
    *layers = [[0; 32]; 16];
    // Everything starts as stone, or as air if the ground is lower.
    let stones = stone * 0x1111_1111;
    layers[0].fill(stones);
    if base == MIN_Y {
        let bedrock = palette.index(block::BEDROCK) * 0x1111_1111;
        layers[1].fill(stones ^ bedrock);
        layers[0].fill(bedrock);
    }
    let words = layers.as_flattened_mut();
    let water_top = WATER_Y - base;
    // The numbers for the filler and top block of the last kind of landscape.
    let mut known: Option<(Kind, u32, u32)> = None;
    for (i, column) in scratch.columns.iter().enumerate() {
        let ground = i32::from(column.ground) - base;
        if ground >= 16 + FILLER {
            blocks += 16;
            continue;
        }
        let (word, shift) = block_place(i % 16, i / 16);
        // Changes from one block to another at a layer, or at the lowest one if it is further down.
        let mut change = |layer: i32, from: u32, to: u32| {
            if let Some(word) = words.get_mut(layer.max(0) as usize * 32 + word) {
                *word ^= (from ^ to) << shift;
            }
        };
        if ground >= 0 {
            let (_, filler, top) = match known {
                Some(numbers) if numbers.0 == column.kind => numbers,
                _ => {
                    let look = column.kind.look();
                    let filler = palette.index(look.filler);
                    *known.insert((column.kind, filler, palette.index(look.top)))
                }
            };
            let top = match column.has_own_top() {
                true => palette.index(column.top()),
                false => top,
            };
            change(ground - FILLER, stone, filler);
            change(ground, filler, top);
            change(ground + 1, top, 0);
            blocks += (ground + 1).min(16);
        } else {
            change(0, stone, 0);
        }
        let mut around = 0;
        if ground < water_top && water_top >= 0 {
            let water = palette.index(block::WATER);
            change(ground + 1, 0, water);
            change(water_top + 1, water, 0);
            let count = (water_top + 1).min(16) - (ground + 1).clamp(0, 16);
            blocks += count;
            fluids += count;
            // What grows there is full of water.
            around = water;
        } else if ground < -HIGHEST_CANE {
            continue;
        }
        if column.plant == block::AIR || ground >= 15 {
            continue;
        }
        let (stalk, end) = column.stalk();
        let high = ground + column.plant_height();
        for (state, from, to) in [(stalk, ground + 1, high), (end, high, high + 1)] {
            if from < to && from < 16 && to > 0 {
                let plant = palette.index(state);
                change(from, around, plant);
                change(to, plant, around);
                if around == 0 {
                    blocks += to.min(16) - from.max(0);
                }
            }
        }
    }
    add_up(layers);

    for i in 0..MAX_TREES {
        let Some(tree) = scratch.trees[i] else { break };
        blocks += put_tree(scratch, palette, &tree, world, base);
    }
    (blocks, fluids)
}

/// Adds the part of a tree that is in this section, and returns how many blocks that was.
///
/// Trees replace plants, but nothing else, not even another tree.
#[inline(never)]
fn put_tree(
    scratch: &mut Scratch,
    palette: &mut Palette,
    tree: &Tree,
    world: &Extent,
    base: i32,
) -> i32 {
    let mut blocks = 0;
    let (tree_x, tree_z) = (tree.x - world.x, tree.z - world.z);
    let (log, leaves) = tree.blocks();
    for y in (tree.ground + 1).max(base)..=tree.top().min(base + 15) {
        let (radius, both) = tree.leaves(y).unwrap_or((0, 0));
        let inside = |center: i32| (center - radius).max(0)..=(center + radius).min(15);
        for z in inside(tree_z) {
            for x in inside(tree_x) {
                let from_trunk = (x - tree_x).abs() + (z - tree_z).abs();
                if from_trunk > both {
                    continue;
                }
                let trunk = from_trunk == 0 && tree.has_trunk(y);
                let state = if trunk { log } else { leaves };
                let (word, shift) = block_place(x as usize, z as usize);
                let word = &mut scratch.layers[(y - base) as usize][word];
                let old = *word >> shift & 0xF;
                if old == 0 {
                    blocks += 1;
                } else {
                    let column = scratch.columns[(z * 16 + x) as usize];
                    let is_above = y > i32::from(column.ground);
                    let part = column.part(y).filter(|_| is_above);
                    let can_replace = trunk || column.gives_way();
                    if !can_replace || part != Some(palette.states[old as usize]) {
                        continue;
                    }
                }
                *word = *word & !(0xF << shift) | palette.index(state) << shift;
            }
        }
    }
    blocks
}

/// Writes daylight. Nothing in the generated world gives off light.
///
/// Light also covers one section below the world and one above it. Trees cast no shadow, but water
/// gets darker with depth.
fn light<const N: usize>(out: &mut Deflate<N>, scratch: &mut Scratch, world: &Extent) {
    const ALL: u32 = (1 << (SECTIONS + 2)) - 1;
    // Sections entirely within the ground are dark.
    let dark = (world.lowest_ground + 1 - MIN_Y) / 16 + 1;
    let lit = ALL & (ALL << dark);
    for mask in [lit, 0, ALL & !lit, ALL] {
        out.bit_set(mask);
    }

    out.varint(lit.count_ones() as i32);
    for section in dark..SECTIONS + 2 {
        let base = MIN_Y + (section - 1) * 16;
        out.put(&LIGHT_BYTES_PREFIX);
        if base > world.surface {
            out.repeat(&[0xFF], LIGHT_BYTES);
        } else {
            fill_light(scratch, base);
            out.put_layers(&scratch.layers);
        }
    }

    out.varint(0); // no light from blocks
}

/// Works out the light of a section, which only depends on the height above the ground.
#[inline(never)]
fn fill_light(scratch: &mut Scratch, base: i32) {
    let layers = &mut scratch.layers;
    *layers = [[0; 32]; 16];
    for (i, column) in scratch.columns.iter().enumerate() {
        let lowest = i32::from(column.ground) + 1 - base;
        if let Some(layer) = layers.get_mut(lowest.max(0) as usize) {
            layer[i / 8] |= 0xF << (i % 8 * 4);
        }
    }
    add_up(layers);
    for (y, layer) in (base..).zip(layers) {
        let light = match WATER_Y - y {
            ..0 => 15,
            depth => (14 - depth).max(0),
        };
        for word in layer {
            *word &= light as u32 * 0x1111_1111;
        }
    }
}
