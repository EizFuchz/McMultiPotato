//! Encodes chunks of the generated world for the client.
//!
//! Each section is worked out once and compressed right away, so the whole chunk never exists in
//! memory. The compressor is told where repetitions are: a row of blocks is often the same as its
//! neighbour, and nearly always the same as the row below.

use crate::{
    bytes::{Put, Writer},
    deflate::Deflate,
    generated::ids::{block, packet::play::clientbound},
    terrain::{Column, DEEPSLATE_Y, FILLER, Kind, MIN_Y, TREE_RADIUS, Terrain, Tree, WATER_Y},
};

/// Height of the world in sections of 16 blocks, as the overworld dimension type defines it.
pub const SECTIONS: i32 = 24;

/// More trees than this in and around a chunk are left out. The terrain never comes close.
const MAX_TREES: usize = 36;
/// Different blocks in a section, including air. The rest is left out.
const MAX_PALETTE: usize = 16;
/// Different biomes in a chunk. The rest is shown as the first one.
const MAX_BIOMES: usize = 4;

/// Bytes of one layer of blocks at 4 bits each.
const LAYER_BYTES: usize = 128;
/// Where rows of blocks repeat: within a row, one row back, and one layer back.
const DISTANCES: [usize; 3] = [1, 8, LAYER_BYTES];
/// Bytes of light in a section, and that number as a VarInt.
const LIGHT_BYTES: usize = 2048;
const LIGHT_BYTES_PREFIX: [u8; 2] = [0x80, 0x10];

/// Bytes before the sections: packet ID, coordinates, no height maps, and the sections' size.
const HEAD_BYTES: usize = 1 + 4 + 4 + 1 + 3;

/// Working memory for one chunk at a time.
pub struct Scratch {
    columns: [Column; 256],
    trees: [Option<Tree>; MAX_TREES],
    /// 16 values of 4 bits per row, in two halves. The lowest bits belong to the lowest X.
    rows: [[u32; 2]; 256],
    /// The previous layer and the current one, as sent.
    window: [u8; 2 * LAYER_BYTES],
}

impl Scratch {
    pub const fn new() -> Self {
        const EMPTY: Column = Column {
            ground: 0,
            kind: Kind::Plains,
            plant: block::AIR,
        };
        Self {
            columns: [EMPTY; 256],
            trees: [None; MAX_TREES],
            rows: [[0; 2]; 256],
            window: [0; 2 * LAYER_BYTES],
        }
    }

    /// Fills layers `from..=to` of a column with `value`. Layers outside the section are ignored.
    fn fill(&mut self, column: usize, from: i32, to: i32, value: u32) -> u32 {
        let (from, to) = (from.max(0), to.min(15));
        if from > to {
            return 0;
        }
        let (x, z) = (column % 16, column / 16);
        let value = value << (x % 8 * 4);
        for row in self.rows[z..]
            .iter_mut()
            .step_by(16)
            .take(to as usize + 1)
            .skip(from as usize)
        {
            row[x / 8] |= value;
        }
        (to - from + 1) as u32
    }

    /// Compresses the rows, with `bytes` turning each one into the bytes to send.
    fn put_rows<const N: usize>(
        &mut self,
        out: &mut Deflate<N>,
        bytes: impl Fn([u32; 2]) -> [u8; 8],
    ) {
        for (y, layer) in self.rows.as_chunks::<16>().0.iter().enumerate() {
            self.window.copy_within(LAYER_BYTES.., 0);
            let current = self.window[LAYER_BYTES..].as_chunks_mut::<8>().0;
            for (bytes_out, &row) in current.iter_mut().zip(layer) {
                *bytes_out = bytes(row);
            }
            // What came before the first layer is something else.
            let from = if y == 0 { LAYER_BYTES } else { 0 };
            out.put_rows(&self.window[from..], LAYER_BYTES - from, &DISTANCES);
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
    /// The number of `state`, or that of air if there is no space left.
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
    let mut deflate = Deflate::<HEAD_BYTES>::new(out);

    let world = Extent::load(scratch, terrain, x, z);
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
        // Sections of only one block come in groups.
        let deep = base > MIN_Y && base + 15 < world.lowest_ground - FILLER;
        let (count, (bytes, len)) = if base > world.top {
            (SECTIONS - section, uniform(block::AIR, 0))
        } else if deep && base < DEEPSLATE_Y {
            (1, uniform(block::DEEPSLATE, 4096))
        } else if deep {
            (1, uniform(block::STONE, 4096))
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

    let mut head = [0; HEAD_BYTES];
    let mut head_out = Writer::new(&mut head);
    head_out.varint(clientbound::LEVEL_CHUNK_WITH_LIGHT);
    head_out.i32(x);
    head_out.i32(z);
    head_out.varint(0); // height maps are optional
    head_out.put(&long_varint(sections_len));
    let plain_len = HEAD_BYTES + deflate.len();
    deflate.finish(&head);

    let len = out.len() - start - 3;
    if let Some(space) = out.written().get_mut(start..start + 6) {
        space[..3].copy_from_slice(&long_varint(len));
        space[3..].copy_from_slice(&long_varint(plain_len));
    }
}

/// A VarInt that always takes 3 bytes, so that it can be filled in later.
fn long_varint(value: usize) -> [u8; 3] {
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
        let (mut lowest, mut highest) = (i32::MAX, i32::MIN);
        for (i, column) in scratch.columns.iter_mut().enumerate() {
            let i = i as i32;
            *column = terrain.column(x.wrapping_add(i % 16), z.wrapping_add(i / 16));
            lowest = lowest.min(column.ground.into());
            highest = highest.max(column.ground.into());
        }
        let surface = highest.max(WATER_Y);
        let mut top = surface + 1; // plants
        scratch.trees = [None; MAX_TREES];
        for (slot, tree) in scratch.trees.iter_mut().zip(terrain.trees(x, z, 16)) {
            top = top.max(tree.top());
            *slot = Some(tree);
        }
        Self {
            x,
            z,
            lowest_ground: lowest,
            surface,
            top,
        }
    }
}

/// Writes a section with different blocks, except for its biomes.
fn mixed_section<const N: usize>(
    out: &mut Deflate<N>,
    scratch: &mut Scratch,
    world: &Extent,
    base: i32,
) {
    let mut palette = Palette {
        states: [block::AIR; MAX_PALETTE],
        len: 1,
    };
    let (mut blocks, mut fluids) = (0, 0);
    scratch.rows.fill([0; 2]);

    let stone = palette.index(if base < DEEPSLATE_Y {
        block::DEEPSLATE
    } else {
        block::STONE
    });
    // Layers that are stone everywhere don't need to go through the columns.
    let solid = (world.lowest_ground - FILLER - base).clamp(0, 16);
    scratch.rows[..solid as usize * 16].fill([stone * 0x1111_1111; 2]);
    blocks += solid as u32 * 256;
    if base == MIN_Y {
        let bedrock = palette.index(block::BEDROCK);
        scratch.rows[..16].fill([bedrock * 0x1111_1111; 2]);
    }

    for i in 0..256 {
        let column = scratch.columns[i];
        let look = column.kind.look();
        let ground = i32::from(column.ground) - base;
        blocks += scratch.fill(i, solid, ground - FILLER - 1, stone);
        if (0..16 + FILLER).contains(&ground) {
            let filler = palette.index(look.filler);
            blocks += scratch.fill(i, ground - FILLER, ground - 1, filler);
            let top = palette.index(look.top);
            blocks += scratch.fill(i, ground, ground, top);
        }
        if ground < WATER_Y - base && base <= WATER_Y {
            let water = palette.index(block::WATER);
            let count = scratch.fill(i, ground + 1, WATER_Y - base, water);
            blocks += count;
            fluids += count;
        } else if column.plant != block::AIR && (-1..15).contains(&ground) {
            let plant = palette.index(column.plant);
            blocks += scratch.fill(i, ground + 1, ground + 1, plant);
        }
    }

    for i in 0..MAX_TREES {
        let Some(tree) = scratch.trees[i] else { break };
        blocks += put_tree(scratch, &mut palette, &tree, world, base);
    }

    out.u16(blocks as u16);
    out.u16(fluids as u16);
    out.u8(4); // bits per block
    out.varint(palette.len as i32);
    for &state in &palette.states[..palette.len] {
        out.varint(state.into());
    }
    scratch.put_rows(out, |[low, high]| {
        (u64::from(high) << 32 | u64::from(low)).to_be_bytes()
    });
}

/// Adds the part of a tree that is in this section, and returns how many blocks that was.
///
/// Trees replace plants, but nothing else, not even another tree.
fn put_tree(
    scratch: &mut Scratch,
    palette: &mut Palette,
    tree: &Tree,
    world: &Extent,
    base: i32,
) -> u32 {
    let mut blocks = 0;
    let (tree_x, tree_z) = (tree.x - world.x, tree.z - world.z);
    let square = |center: i32| {
        let from = (center - TREE_RADIUS).max(0);
        from..=(center + TREE_RADIUS).min(15)
    };
    for y in (tree.ground + 1).max(base)..=tree.top().min(base + 15) {
        for z in square(tree_z) {
            for x in square(tree_x) {
                let Some(state) = tree.block(x - tree_x, y, z - tree_z) else {
                    continue;
                };
                let column = scratch.columns[(z * 16 + x) as usize];
                let ground = i32::from(column.ground);
                let row = &mut scratch.rows[((y - base) * 16 + z) as usize][x as usize / 8];
                let shift = x % 8 * 4;
                let old = *row >> shift & 0xF;
                let is_plant = y == ground + 1 && column.plant != block::AIR;
                if old == 0 {
                    blocks += 1;
                } else if !is_plant || palette.states[old as usize] != column.plant {
                    continue;
                }
                *row = *row & !(0xF << shift) | palette.index(state) << shift;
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
            continue;
        }
        let bright = (world.surface + 1 - base).clamp(0, 16);
        scratch.rows[..bright as usize * 16].fill([0; 2]);
        scratch.rows[bright as usize * 16..].fill([!0; 2]);
        for i in 0..256 {
            let ground = i32::from(scratch.columns[i].ground);
            for y in (ground + 1).max(base)..=WATER_Y.min(base + 15) {
                let light = (14 - (WATER_Y - y)).max(0) as u32;
                scratch.fill(i, y - base, y - base, light);
            }
            scratch.fill(i, ground.max(WATER_Y) + 1 - base, bright - 1, 15);
        }
        scratch.put_rows(out, |[low, high]| {
            (u64::from(high) << 32 | u64::from(low)).to_le_bytes()
        });
    }

    out.varint(0); // no light from blocks
}
