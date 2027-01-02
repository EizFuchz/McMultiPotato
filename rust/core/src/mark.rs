//! Makes sure that empty places are nothing but zeros in memory.

/// A field of everything that has places in [`Parts`](crate::game::Parts).
///
/// The firmware has to contain all memory that doesn't start with zeros. The compiler notes that a
/// place is empty with a value that one of the fields can't have. It takes the field with the most
/// such values, and that is this one, and 0 if the field can't have that. Otherwise it would often
/// be the 2 of a `bool`, and a single one is enough for 45 KB more.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Mark {
    Used = 1,
}

/// The same for what has an `Option` of 64-bit numbers in it, which has even more such values.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u64)]
pub enum WideMark {
    Used = 1,
}
