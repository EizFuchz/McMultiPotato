//! Smooth random numbers for the terrain (Perlin noise), in 32-bit fixed-point arithmetic.

use crate::terrain::{Salt, Terrain};

/// 1.0 in the fixed-point numbers used here.
pub(crate) const ONE: i32 = 1 << FRACTION_BITS;
const FRACTION_BITS: u32 = 12;

/// Eight directions of length 1.
const GRADIENTS: [(i32, i32); 8] = [
    (4096, 0),
    (2896, 2896),
    (0, 4096),
    (-2896, 2896),
    (-4096, 0),
    (-2896, -2896),
    (0, -4096),
    (2896, -2896),
];

/// Moves from 0 to [`ONE`] with a soft start and end.
fn smooth(t: i32) -> i32 {
    (((t * t) >> FRACTION_BITS) * (3 * ONE - 2 * t)) >> FRACTION_BITS
}

fn mix(a: i32, b: i32, t: i32) -> i32 {
    a + (((b - a) * t) >> FRACTION_BITS)
}

/// Noise of one size. The terrain adds up several of them.
pub(crate) struct Octave {
    pub salt: Salt,
    /// Hills and valleys are about `2^shift` blocks wide, at least 8.
    pub shift: u32,
    /// The noise goes from about -0.7 to 0.7, is divided by `2^halvings`, and then multiplied.
    pub halvings: u32,
    pub times: i32,
}

impl Octave {
    /// The noise at one position.
    #[inline(never)]
    pub fn at(&self, terrain: &Terrain, x: i32, z: i32) -> i32 {
        let (mask, step) = ((1 << self.shift) - 1, ONE >> self.shift);
        let (fx, fz) = ((x & mask) * step, (z & mask) * step);
        let corner = |cx: i32, cz: i32| {
            let (gx, gz) = self.gradient(terrain, x, z, cx, cz);
            (gx * (fx - cx * ONE) + gz * (fz - cz * ONE)) >> FRACTION_BITS
        };
        let sx = smooth(fx);
        let near = mix(corner(0, 0), corner(1, 0), sx);
        let far = mix(corner(0, 1), corner(1, 1), sx);
        self.scale(mix(near, far, smooth(fz)))
    }

    /// The direction at a corner of the cell that contains `x` and `z`, or of a later cell.
    #[inline(always)]
    fn gradient(&self, terrain: &Terrain, x: i32, z: i32, cx: i32, cz: i32) -> (i32, i32) {
        let corner_x = (x >> self.shift).wrapping_add(cx);
        let corner_z = (z >> self.shift).wrapping_add(cz);
        let hash = terrain.random(self.salt, corner_x, corner_z);
        GRADIENTS[((hash ^ self.shift) & 7) as usize]
    }

    #[inline(always)]
    fn scale(&self, noise: i32) -> i32 {
        // Makes the division round towards zero.
        let rounding = noise >> 31 & ((1 << self.halvings) - 1);
        ((noise + rounding) >> self.halvings) * self.times
    }

    /// Adds the noise of all columns of a chunk to `sums`. The chunk starts at `x` and `z`.
    ///
    /// The slow part belongs to the corners of the noise's cells, and a chunk only touches a few
    /// of them. Going from one column to the next then takes little work.
    #[inline(never)]
    pub fn add(&self, terrain: &Terrain, x: i32, z: i32, sums: &mut [i32; 256]) {
        let shift = self.shift;
        debug_assert!(shift >= 3 && x % 16 == 0 && z % 16 == 0);
        // The part of a cell's side that is in the chunk, and how many cells there are.
        let side = 16.min(1 << shift);
        let cells = 16 / side;

        // How far the first column is into its cell. For small cells, that is always 0.
        let (first_x, first_z) = (x & ((1 << shift) - 1), z & ((1 << shift) - 1));
        let step = ONE >> shift;
        let mut curve = [0; 16];
        let curve = &mut curve[..side];
        for (value, x) in curve.iter_mut().zip(first_x..) {
            *value = smooth(x * step);
        }

        let (mut near, mut far) = ([0; 16], [0; 16]);
        let rows = sums.as_chunks_mut::<16>().0;
        for (cell_z, rows) in rows.chunks_exact_mut(side).enumerate() {
            for cell_x in 0..cells {
                let corners = [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(cx, cz)| {
                    let (cell_x, cell_z) = (cell_x as i32 + cx, cell_z as i32 + cz);
                    let (gx, gz) = self.gradient(terrain, x, z, cell_x, cell_z);
                    // How far the first column is in the direction of the gradient.
                    let (dx, dz) = (first_x * step - cx * ONE, first_z * step - cz * ONE);
                    (gx * dx + gz * dz, gx * step, gz * step)
                });
                for (row, dz) in rows.iter_mut().zip(0..) {
                    let [a, b, c, d] = corners.map(|(distance, step_x, step_z)| Slope {
                        value: distance + dz * step_z,
                        step: step_x,
                    });
                    mix_slopes(&mut near, a, b, curve);
                    mix_slopes(&mut far, c, d, curve);
                    let sz = smooth((first_z + dz) * step);
                    let edges = near.iter().zip(&far).take(side);
                    let sums = row[cell_x * side..].iter_mut().zip(edges);
                    if self.halvings == 0 {
                        // The same as below, but with half the work.
                        for (sum, (&near, &far)) in sums {
                            *sum += mix(near, far, sz) * self.times;
                        }
                    } else {
                        for (sum, (&near, &far)) in sums {
                            *sum += self.scale(mix(near, far, sz));
                        }
                    }
                }
            }
        }
    }
}

/// A value that changes by the same amount from each column to the next.
struct Slope {
    value: i32,
    step: i32,
}

/// Goes from one slope over to another one, along a curve from 0 to [`ONE`].
///
/// This is a loop of its own because it needs nearly all of the ESP32's registers.
fn mix_slopes(results: &mut [i32; 16], mut a: Slope, mut b: Slope, curve: &[i32]) {
    for (result, &t) in results.iter_mut().zip(curve) {
        *result = mix(a.value >> FRACTION_BITS, b.value >> FRACTION_BITS, t);
        a.value += a.step;
        b.value += b.step;
    }
}
