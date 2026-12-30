//! Where players look.

use crate::blocks::{Blocks, Pos};
use crate::body::pos;

/// The sine of an angle in degrees, to about three digits. There is no exact one without `std`.
fn sin(degrees: f32) -> f32 {
    let turns = degrees.clamp(-1e6, 1e6) / 360.0;
    let part = turns - turns as i32 as f32; // -1 to 1
    let x = match part {
        0.5.. => part - 1.0,
        ..-0.5 => part + 1.0,
        _ => part,
    } * 360.0;
    let arch = x.abs() * (180.0 - x.abs());
    (4.0 * arch / (40_500.0 - arch)).copysign(x)
}

fn cos(degrees: f32) -> f32 {
    sin(degrees + 90.0)
}

/// The direction of a look, with length 1.
pub fn direction(yaw: f32, pitch: f32) -> [f32; 3] {
    [-sin(yaw) * cos(pitch), -sin(pitch), cos(yaw) * cos(pitch)]
}

/// The first block for which `stop` is true, up to the distance that players reach.
pub fn look_for(
    world: &mut impl Blocks,
    eyes: [f64; 3],
    direction: [f32; 3],
    stop: impl Fn(u16) -> bool,
) -> Option<Pos> {
    const STEP: f32 = 0.05;
    let mut last = None;
    (0..100).find_map(|i| {
        let way = direction.map(|d| f64::from(d * STEP * i as f32));
        let at = pos([eyes[0] + way[0], eyes[1] + way[1], eyes[2] + way[2]]);
        if last.replace(at) == Some(at) || !stop(world.block(at)) {
            return None;
        }
        Some(at)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn directions_are_nearly_exact() {
        extern crate std;
        for degrees in -800..800 {
            let exact = std::primitive::f64::to_radians(degrees.into()).sin();
            assert!((f64::from(sin(degrees as f32)) - exact).abs() < 0.0017);
        }
        let near = |a: [f32; 3], b: [f32; 3]| (0..3).all(|i| (a[i] - b[i]).abs() < 0.01);
        assert!(near(direction(0.0, 0.0), [0.0, 0.0, 1.0]), "south");
        assert!(near(direction(90.0, 0.0), [-1.0, 0.0, 0.0]), "west");
        assert!(near(direction(-90.0, 0.0), [1.0, 0.0, 0.0]), "east");
        assert!(near(direction(33.0, 90.0), [0.0, -1.0, 0.0]), "down");
    }
}
