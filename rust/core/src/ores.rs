//! Where ores are.
//!
//! Chunks are sent with plain stone, which keeps them small and also stops players from looking
//! through the ground. An ore only appears once a block next to it is removed.

use crate::{
    generated::ids::block::*,
    terrain::{DEEPSLATE_Y, Salt, Terrain},
};

/// Veins stay within cubes of this size.
const CELL_SHIFT: i32 = 3;
const VEINS_PER_CELL: i32 = 2;

struct Ore {
    in_stone: u16,
    in_deepslate: u16,
    /// Where it is most common, and how far up and down it can be found from there.
    middle: i32,
    range: i32,
    /// How many of 1,024 veins are of this kind where it is most common.
    share: i32,
    /// The square of the vein's radius.
    size: i32,
}

const fn ore(blocks: [u16; 2], middle: i32, range: i32, share: i32, size: i32) -> Ore {
    Ore {
        in_stone: blocks[0],
        in_deepslate: blocks[1],
        middle,
        range,
        share,
        size,
    }
}

/// The heights follow the original game.
static ORES: [Ore; 9] = [
    ore([COAL_ORE, DEEPSLATE_COAL_ORE], 96, 100, 300, 3),
    ore([COPPER_ORE, DEEPSLATE_COPPER_ORE], 48, 64, 250, 3),
    ore([IRON_ORE, DEEPSLATE_IRON_ORE], 16, 56, 300, 2),
    ore([IRON_ORE, DEEPSLATE_IRON_ORE], 200, 120, 200, 2),
    ore([REDSTONE_ORE, DEEPSLATE_REDSTONE_ORE], -64, 79, 250, 2),
    ore([GOLD_ORE, DEEPSLATE_GOLD_ORE], -16, 48, 100, 2),
    ore([LAPIS_ORE, DEEPSLATE_LAPIS_ORE], 0, 64, 60, 1),
    ore([DIAMOND_ORE, DEEPSLATE_DIAMOND_ORE], -64, 79, 110, 1),
    ore([EMERALD_ORE, DEEPSLATE_EMERALD_ORE], 232, 200, 60, 0),
];

impl Terrain {
    /// The ore at a position, if there is stone in the generated world.
    pub fn ore(&self, x: i32, y: i32, z: i32) -> Option<u16> {
        let column = self.random(Salt::Ores, x >> CELL_SHIFT, z >> CELL_SHIFT) as i32;
        (0..VEINS_PER_CELL).find_map(|vein| {
            let number = (y >> CELL_SHIFT) * VEINS_PER_CELL + vein;
            let random = self.random(Salt::Ores, column, number);
            let from_middle = |c: i32, shift: u32| {
                let distance = (c & 7) - (random >> shift & 7) as i32;
                distance * distance
            };
            let distance = from_middle(x, 10) + from_middle(y, 13) + from_middle(z, 16);
            let mut chosen = (random & 0x3FF) as i32;
            // The height of the cell decides, so that a vein has only one kind of ore.
            let height = (y >> CELL_SHIFT << CELL_SHIFT) + 4;
            let ore = ORES.iter().find(|ore| {
                let closeness = (ore.range - (height - ore.middle).abs()).max(0);
                chosen -= ore.share * closeness / ore.range;
                chosen < 0
            })?;
            // Gaps make the shape of the vein irregular.
            let gap = distance > 0 && self.random(Salt::Ores, x ^ y << 16, z) & 7 < 3;
            let block = if y < DEEPSLATE_Y {
                ore.in_deepslate
            } else {
                ore.in_stone
            };
            (distance <= ore.size && !gap).then_some(block)
        })
    }
}
