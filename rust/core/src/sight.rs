//! Straight lines through the world: what someone sees, and what an arrow hits.

use crate::{
    blocks::Pos,
    edits::Flash,
    walking::{Footing, Size, Spot},
    world::World,
};

/// Finds the first block that is in the way of a straight line. Returns how much of the way is
/// free before it, from 0 to 1.
///
/// Fences and walls don't count, because there is a lot of space beside them.
pub fn first_block<F: Flash>(
    world: &mut World<F>,
    from: &Spot,
    way: [f32; 3],
) -> Option<(f32, Pos)> {
    const MOST: usize = 160;
    let mut cell = from.cell;
    // For each axis: how much of the way it takes to the next block, and through a whole one.
    let mut next = [f32::MAX; 3];
    let mut whole = [f32::MAX; 3];
    for i in 0..3 {
        if way[i] != 0.0 {
            let part = from.part[i];
            let ahead = if way[i] > 0.0 { 1.0 - part } else { part };
            whole[i] = 1.0 / way[i].abs();
            next[i] = ahead * whole[i];
        }
    }
    let mut done = 0.0;
    for _ in 0..MOST {
        let axis = (0..3).fold(0, |a, b| if next[b] < next[a] { b } else { a });
        let end = next[axis].min(1.0);
        let height = world.footing(cell).height();
        if (1..=Footing::FULL).contains(&height) {
            let top = f32::from(height) / 16.0;
            let start = (from.cell.y - cell.y) as f32 + from.part[1];
            if start + way[1] * done < top {
                return Some((done, cell));
            }
            if start + way[1] * end < top {
                return Some(((start - top) / -way[1], cell));
            }
        }
        if end >= 1.0 {
            return None;
        }
        done = end;
        let step = if way[axis] > 0.0 { 1 } else { -1 };
        *[&mut cell.x, &mut cell.y, &mut cell.z][axis] += step;
        next[axis] += whole[axis];
    }
    None
}

/// Where a straight line enters the space that someone takes, as a part of the way. `base` is the
/// way from the start of the line to the middle of their feet, and `margin` makes them larger.
pub fn enters(way: [f32; 3], base: [f32; 3], size: Size, margin: f32) -> Option<f32> {
    let wide = size.half + margin;
    let low = [base[0] - wide, base[1] - margin, base[2] - wide];
    let high = [
        base[0] + wide,
        base[1] + size.height + margin,
        base[2] + wide,
    ];
    let (mut first, mut last) = (0.0f32, 1.0f32);
    for i in 0..3 {
        if way[i].abs() < 1e-6 {
            if low[i] > 0.0 || high[i] < 0.0 {
                return None;
            }
            continue;
        }
        let (a, b) = (low[i] / way[i], high[i] / way[i]);
        first = first.max(a.min(b));
        last = last.min(a.max(b));
    }
    (first <= last).then_some(first)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_enter_boxes() {
        let size = Size {
            half: 0.3,
            height: 1.8,
        };
        let along_x = [10.0, 0.0, 0.0];
        let near = |a: Option<f32>, b: f32| a.is_some_and(|a| (a - b).abs() < 1e-5);
        assert!(near(enters(along_x, [5.0, -1.0, 0.0], size, 0.0), 0.47));
        assert!(near(enters(along_x, [5.0, -1.0, 0.4], size, 0.3), 0.44));
        assert!(near(enters(along_x, [0.0, -1.0, 0.0], size, 0.0), 0.0));
        assert_eq!(enters(along_x, [5.0, 0.1, 0.0], size, 0.0), None, "over it");
        assert_eq!(enters(along_x, [5.0, -1.0, 0.4], size, 0.0), None, "beside");
        assert_eq!(enters(along_x, [11.0, -1.0, 0.0], size, 0.0), None, "after");
        assert_eq!(
            enters(along_x, [-1.0, -1.0, 0.0], size, 0.0),
            None,
            "before"
        );
    }
}
