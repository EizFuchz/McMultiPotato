//! Draws the world from above, to judge the terrain by eye.
//!
//! `cargo run --example map -- <seed> <blocks per pixel> <centre x> <centre z> > map.ppm`

use std::io::Write;

use mc_core::{
    generated::ids::block,
    terrain::{Kind, Terrain, WATER_Y},
};

const SIZE: i32 = 640;

fn main() {
    let args: Vec<i32> = std::env::args()
        .skip(1)
        .map(|a| a.parse().unwrap())
        .collect();
    let [seed, scale, center_x, center_z] = args[..] else {
        panic!("usage: map <seed> <blocks per pixel> <centre x> <centre z>");
    };
    let terrain = Terrain::new(seed as u32);
    let mut image = format!("P6 {SIZE} {SIZE} 255\n").into_bytes();
    let mut kinds = [0; 11];
    let mut heights = [0; 256];
    for pz in 0..SIZE {
        for px in 0..SIZE {
            let x = center_x + (px - SIZE / 2) * scale;
            let z = center_z + (pz - SIZE / 2) * scale;
            let column = terrain.column(x, z);
            let ground = i32::from(column.ground);
            kinds[column.kind as usize] += 1;
            heights[ground as usize] += 1;
            let mut color = match column.kind {
                Kind::DeepOcean | Kind::Ocean => [40, 80, 200],
                Kind::Beach => [225, 215, 160],
                Kind::Plains => [125, 180, 75],
                Kind::Forest => [70, 140, 50],
                Kind::BirchForest => [100, 155, 80],
                Kind::Desert => [235, 215, 140],
                Kind::SnowyPlains => [235, 240, 245],
                Kind::Taiga => [150, 180, 170],
                Kind::Hills => [130, 130, 130],
                Kind::Peaks => [250, 250, 255],
            };
            if scale == 1 {
                let tree = terrain
                    .trees(x, z, 1)
                    .filter_map(|t| {
                        (ground + 1..=t.top())
                            .rev()
                            .find_map(|y| t.block(x - t.x, y, z - t.z))
                    })
                    .next();
                if let Some(state) = tree {
                    color = if state == block::CACTUS {
                        [20, 110, 30]
                    } else {
                        [30, 90, 25]
                    };
                }
            }
            // light from the north-west, and darker water where it is deep
            let slope = ground - i32::from(terrain.column(x - scale, z - scale).ground);
            let shade = if ground <= WATER_Y {
                (ground - WATER_Y) * 3
            } else {
                slope * 14 / scale.min(6)
            };
            image.extend(color.map(|c| (c + shade).clamp(0, 255) as u8));
        }
    }
    std::io::stdout().write_all(&image).unwrap();
    let total = SIZE * SIZE;
    let percent = kinds.map(|n| (n * 100 / total) as u8);
    let mut sum = 0;
    let quantiles: Vec<i32> = [1, 10, 50, 90, 99]
        .iter()
        .map(|q| {
            sum = 0;
            (0..256)
                .find(|&h| {
                    sum += heights[h as usize];
                    sum * 100 >= q * total
                })
                .unwrap()
        })
        .collect();
    eprintln!(
        "seed {seed}, spawn {:?}, heights at 1/10/50/90/99 %: {quantiles:?}",
        terrain.spawn()
    );
    eprintln!(
        "percent of deep ocean, ocean, beach, plains, forest, birch, desert, snow, taiga, hills, peaks: {percent:?}"
    );
}
