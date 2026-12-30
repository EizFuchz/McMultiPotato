//! Functions of numbers with a fractional part. There are none without `std`, and these are exact
//! enough for a game.

/// The sine of an angle in degrees, to about three digits.
pub fn sin(degrees: f32) -> f32 {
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

pub fn cos(degrees: f32) -> f32 {
    sin(degrees + 90.0)
}

/// Rounds down, also below zero.
pub fn floor(c: f32) -> i32 {
    let cut = c as i32;
    cut - i32::from(cut as f32 > c)
}

/// The square root.
pub fn root(square: f32) -> f32 {
    if square <= 0.0 {
        return 0.0;
    }
    // Half the exponent is a good start for Newton's method, which works without divisions for the
    // inverse.
    let mut inverse = f32::from_bits(0x5F37_59DF - (square.to_bits() >> 1));
    for _ in 0..3 {
        inverse *= 1.5 - 0.5 * square * inverse * inverse;
    }
    square * inverse
}

/// A direction in 1/65536 of a full turn, so that it wraps around on its own. 0 is south, and a
/// quarter of a turn is west.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Turn(pub u16);

impl Turn {
    const DEGREE: f32 = 65536.0 / 360.0;

    pub fn degrees(degrees: f32) -> Self {
        Self((degrees * Self::DEGREE) as i32 as u16)
    }

    pub fn in_degrees(self) -> f32 {
        f32::from(self.0) / Self::DEGREE
    }

    /// Where a way along X and Z goes to, to about a third of a degree.
    pub fn along(x: f32, z: f32) -> Self {
        let (long, short) = (x.abs().max(z.abs()), x.abs().min(z.abs()));
        if long <= 0.0 {
            return Self(0);
        }
        let share = short / long;
        // From 0 to 45 degrees, away from the axis that the way is closer to.
        let angle = share * (45.0 + 15.64 * (1.0 - share));
        let from_z = if x.abs() > z.abs() {
            90.0 - angle
        } else {
            angle
        };
        let from_south = if z < 0.0 { 180.0 - from_z } else { from_z };
        Self::degrees(if x > 0.0 { -from_south } else { from_south })
    }

    /// The way along X and Z with length 1.
    pub fn way(self) -> [f32; 2] {
        let degrees = self.in_degrees();
        [-sin(degrees), cos(degrees)]
    }

    /// The shortest way to another direction, in degrees.
    pub fn to(self, other: Self) -> f32 {
        f32::from(other.0.wrapping_sub(self.0) as i16) / Self::DEGREE
    }

    /// Turns to another direction, but no more than this.
    pub fn turn_to(&mut self, other: Self, most: f32) {
        let turn = self.to(other);
        *self = if turn.abs() <= most {
            other
        } else {
            Self(self.0.wrapping_add(Self::degrees(most.copysign(turn)).0))
        };
    }

    /// In the steps of the protocol.
    pub fn byte(self) -> u8 {
        (self.0 >> 8) as u8
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;

    #[test]
    fn sines_are_nearly_exact() {
        for degrees in -800..800 {
            let exact = f64::from(degrees).to_radians().sin();
            assert!((f64::from(sin(degrees as f32)) - exact).abs() < 0.0017);
        }
    }

    #[test]
    fn roots_are_nearly_exact() {
        for i in 1..2000 {
            let square = i as f32 * i as f32 / 997.0;
            let exact = f64::from(square).sqrt();
            assert!((f64::from(root(square)) / exact - 1.0).abs() < 1e-5);
        }
        assert_eq!(root(0.0), 0.0);
    }

    #[test]
    fn directions_are_nearly_exact() {
        for degrees in -720..720 {
            let radians = f64::from(degrees).to_radians();
            let (x, z) = (-radians.sin() as f32 * 3.0, radians.cos() as f32 * 3.0);
            let off = Turn::along(x, z).to(Turn::degrees(degrees as f32));
            assert!(off.abs() < 0.35, "{degrees}: {off}");
        }
        assert_eq!(Turn::along(-1.0, 0.0).in_degrees(), 90.0, "west");
        let mut turn = Turn::degrees(350.0);
        turn.turn_to(Turn::degrees(30.0), 15.0);
        assert!((turn.in_degrees() - 5.0).abs() < 0.1);
        turn.turn_to(Turn::degrees(-10.0), 90.0);
        assert!((turn.in_degrees() - 350.0).abs() < 0.1);
    }
}
