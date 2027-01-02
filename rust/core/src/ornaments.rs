//! Item frames, paintings and armour stands.
//!
//! People hang up a lot of them, so memory only holds where the ones near players are and what they
//! look like. What is in a frame or on a stand stays in the storage until a client has to know it.

use core::array;

use crate::{
    blocks::{
        Block, Blocks as _, Click, Direction, Pos,
        flags::{REPLACEABLE, SOLID},
        is_fence,
    },
    bytes::{Put, Writer},
    edits::{Chunk, Edits, Failed, Flash, MAX_NUMBERS, kept},
    game::{Game, MAX_PLAYERS, Mode, pack, unpack},
    generated::{
        ids::{
            block,
            item::{ARMOR_STAND, GLOW_ITEM_FRAME, ITEM_FRAME, LEAD, PAINTING},
            packet::play::clientbound::{ENTITY_POSITION_SYNC, SET_ENTITY_DATA, SET_EQUIPMENT},
            registry::*,
        },
        paintings::PAINTINGS,
    },
    herds::{Near, region_of},
    inventory::{HELMET, Stack},
    items::Item,
    leads::End,
    math::{Turn, floor, root},
    mobs::{Mob, NEUTRAL},
    others::{describe_entity, disappear},
    shots::{Kind as ShotKind, Shot},
    sight,
    terrain::MIN_Y,
    walking::{Footing, Size, Spot},
};

/// How many there can be around all players together. A bigger board can have more.
pub const MAX_ORNAMENTS: usize = 64;
/// No other entity gets a higher number than this. Those above belong to the places in the list.
pub(crate) const LAST_ID: i32 = u16::MAX as i32 - MAX_ORNAMENTS as i32;
/// Armour stands are this large.
const STAND: Size = Size {
    half: 0.25,
    height: 1.975,
};
/// How high knots are on their fence.
pub(crate) const KNOT_HEIGHT: f32 = 0.375;
/// How many things a stand can wear.
const WORN: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Frame,
    GlowFrame,
    Painting,
    Stand,
    /// Where leads are tied to a fence. Players don't put these up directly.
    Knot,
}

impl Kind {
    const ALL: [Self; 5] = [
        Self::Frame,
        Self::GlowFrame,
        Self::Painting,
        Self::Stand,
        Self::Knot,
    ];

    fn of(item: u16) -> Option<Self> {
        let mut kinds = Self::ALL.into_iter();
        kinds.find(|kind| kind.item() == item && *kind != Self::Knot)
    }

    pub fn item(self) -> u16 {
        match self {
            Self::Frame => ITEM_FRAME,
            Self::GlowFrame => GLOW_ITEM_FRAME,
            Self::Painting => PAINTING,
            Self::Stand => ARMOR_STAND,
            Self::Knot => LEAD,
        }
    }

    fn entity(self) -> i32 {
        match self {
            Self::Frame => ENTITY_ITEM_FRAME,
            Self::GlowFrame => ENTITY_GLOW_ITEM_FRAME,
            Self::Painting => ENTITY_PAINTING,
            Self::Stand => ENTITY_ARMOR_STAND,
            Self::Knot => ENTITY_LEASH_KNOT,
        }
    }

    fn is_frame(self) -> bool {
        matches!(self, Self::Frame | Self::GlowFrame)
    }

    /// The sounds when it is put up, when it breaks, when something is put in, taken out, and
    /// turned.
    fn sounds(self) -> [i32; 5] {
        match self {
            Self::Frame => [
                SOUND_ITEM_FRAME_PLACE,
                SOUND_ITEM_FRAME_BREAK,
                SOUND_ITEM_FRAME_ADD_ITEM,
                SOUND_ITEM_FRAME_REMOVE_ITEM,
                SOUND_ITEM_FRAME_ROTATE_ITEM,
            ],
            Self::GlowFrame => [
                SOUND_GLOW_ITEM_FRAME_PLACE,
                SOUND_GLOW_ITEM_FRAME_BREAK,
                SOUND_GLOW_ITEM_FRAME_ADD_ITEM,
                SOUND_GLOW_ITEM_FRAME_REMOVE_ITEM,
                SOUND_GLOW_ITEM_FRAME_ROTATE_ITEM,
            ],
            Self::Painting => [SOUND_PAINTING_PLACE, SOUND_PAINTING_BREAK, 0, 0, 0],
            Self::Stand => [SOUND_ARMOR_STAND_PLACE, SOUND_ARMOR_STAND_BREAK, 0, 0, 0],
            Self::Knot => [SOUND_LEAD_TIED, SOUND_LEAD_UNTIED, 0, 0, 0],
        }
    }
}

/// The places in [`Kind::sounds`].
const PLACED: usize = 0;
const BROKEN: usize = 1;
const FILLED: usize = 2;
const EMPTIED: usize = 3;
const TURNED: usize = 4;

/// What [`Ornament::look`] means, which depends on the kind. For paintings, it is the number of the
/// picture.
mod look {
    /// How far the item in a frame is turned, or a stand, in eighths.
    pub const TURN: u8 = 7;
    /// Whether there is something in a frame.
    pub const FULL: u8 = 8;
    /// How high a stand is above the bottom of its block, in sixteenths.
    pub const HEIGHT_SHIFT: u32 = 3;
    pub const HEIGHT: u8 = 15 << HEIGHT_SHIFT;
    /// Whether a stand wears something.
    pub const DRESSED: u8 = 128;
}

/// One of them. All zeros mean that there is none.
#[derive(Clone, Copy, Debug)]
pub struct Ornament {
    /// The block it is in, as in packets. For paintings, it is the one that the player clicked at.
    at: [u32; 2],
    /// One more than the kind, and above these 3 bits the direction it looks to.
    what: u8,
    /// See [`look`].
    look: u8,
    /// The upper half counts what was in this place of the list, and the lower half the changes of
    /// this one. It is never 0 if there is something.
    stamp: u8,
    /// Where it is stored in its region.
    place: u8,
}

const WHAT_BITS: u32 = 3;
const STAMP_BITS: u32 = 4;

impl Ornament {
    const NONE: Self = Self {
        at: [0; 2],
        what: 0,
        look: 0,
        stamp: 0,
        place: 0,
    };

    fn new(kind: Kind, side: Direction, cell: Pos, look: u8) -> Self {
        let mut new = Self {
            what: (kind as u8 + 1) | (side as u8) << WHAT_BITS,
            look,
            ..Self::NONE
        };
        new.move_to(cell);
        new
    }

    fn move_to(&mut self, cell: Pos) {
        let packed = pack(cell) as u64;
        self.at = [(packed >> 32) as u32, packed as u32];
    }

    pub fn cell(&self) -> Pos {
        unpack((u64::from(self.at[0]) << 32 | u64::from(self.at[1])) as i64)
    }

    /// `None` if there is nothing.
    pub fn kind(&self) -> Option<Kind> {
        let number = self.what & ((1 << WHAT_BITS) - 1);
        Kind::ALL.get(usize::from(number).wrapping_sub(1)).copied()
    }

    /// The direction it looks to. Stands always say [`Direction::Up`].
    pub fn side(&self) -> Direction {
        Direction::new((self.what >> WHAT_BITS).into()).unwrap_or(Direction::South)
    }

    /// How far the item in a frame is turned, or a stand, in eighths.
    pub fn turn(&self) -> u8 {
        self.look & look::TURN
    }

    /// The number of a picture.
    pub fn picture(&self) -> u8 {
        self.look
    }

    fn region(&self) -> Chunk {
        region_of(self.cell())
    }

    fn has_changed(&mut self) {
        const MASK: u8 = (1 << STAMP_BITS) - 1;
        self.stamp = self.stamp & !MASK | self.stamp.wrapping_add(1) & MASK;
    }

    /// How many blocks it covers to the side and up.
    fn size(&self) -> (i32, i32) {
        match self.kind() {
            Some(Kind::Painting) => size_of(self.look),
            _ => (1, 1),
        }
    }

    /// All blocks in which a part of it hangs.
    fn cells(&self) -> impl Iterator<Item = Pos> + use<> {
        cells(self.cell(), self.side(), self.size())
    }

    /// The middle of it, or of its feet.
    fn spot(&self) -> Spot {
        let mut spot = Spot::on(self.cell());
        if self.kind() == Some(Kind::Stand) {
            let height = (self.look & look::HEIGHT) >> look::HEIGHT_SHIFT;
            spot.rise(f32::from(height) / 16.0);
            return spot;
        }
        if self.kind() == Some(Kind::Knot) {
            spot.rise(KNOT_HEIGHT);
            return spot;
        }
        const BACK: f32 = 0.46875;
        let (wide, high) = self.size();
        let aside = |size: i32| if size % 2 == 0 { 0.5 } else { 0.0 };
        let (x, y, z) = self.side().step();
        let (right_x, _, right_z) = right_of(self.side()).step();
        spot.rise(0.5 + aside(high) - y as f32 * BACK);
        spot.shift([
            right_x as f32 * aside(wide) - x as f32 * BACK,
            right_z as f32 * aside(wide) - z as f32 * BACK,
        ]);
        spot
    }

    /// Whether two of them can't hang there at the same time.
    fn is_in_the_way_of(&self, other: &Self) -> bool {
        let (kind, side) = (self.kind(), self.side());
        let hangs = |kind| !matches!(kind, Some(Kind::Stand | Kind::Knot));
        if !hangs(kind) || !hangs(other.kind()) {
            return false;
        }
        let are_paintings = kind == Some(Kind::Painting) && kind == other.kind();
        let meets_in_corner = are_paintings && side.axis() != other.side().axis();
        (side == other.side() || meets_in_corner)
            && self
                .cells()
                .any(|at| other.cells().any(|there| at == there))
    }

    fn numbers(&self) -> [u16; 3] {
        let Pos { x, y, z } = self.cell();
        [
            u16::from(self.what) | u16::from(self.look) << LOOK_SHIFT,
            (x & 31) as u16 | ((z & 31) as u16) << 5,
            (y - MIN_Y) as u16,
        ]
    }

    /// The one that some stored numbers stand for.
    fn from_numbers(region: Chunk, place: usize, numbers: &[u16; PARTS]) -> Option<Self> {
        let &[what, flat, high, ..] = numbers;
        let cell = Pos {
            x: region.0 << 5 | i32::from(flat & 31),
            y: i32::from(high) + MIN_Y,
            z: region.1 << 5 | i32::from(flat >> 5 & 31),
        };
        let mut found = Self {
            what: (what & ((1 << LOOK_SHIFT) - 1)) as u8,
            look: (what >> LOOK_SHIFT) as u8,
            place: place as u8,
            ..Self::NONE
        };
        found.move_to(cell);
        let is_known = match found.kind()? {
            Kind::Painting => usize::from(found.look) < PAINTINGS.len(),
            _ => true,
        };
        (is_known && cell.is_in_world()).then_some(found)
    }
}

fn size_of(picture: u8) -> (i32, i32) {
    let size = PAINTINGS[usize::from(picture)];
    ((size & 7).into(), (size >> 3 & 7).into())
}

/// The direction to the right for whoever looks at something that hangs on this side of a block.
fn right_of(side: Direction) -> Direction {
    side.clockwise().opposite()
}

fn cells(at: Pos, side: Direction, (wide, high): (i32, i32)) -> impl Iterator<Item = Pos> + use<> {
    let (x, _, z) = right_of(side).step();
    let (left, down) = ((wide - 1) / 2, (high - 1) / 2);
    (0..wide * high).map(move |i| {
        let (aside, up) = (i % wide - left, i / wide - down);
        Pos {
            x: at.x + x * aside,
            y: at.y + up,
            z: at.z + z * aside,
        }
    })
}

/// Numbers that are stored about each one: what it is, where in its region, and the item in it: its
/// kind, its damage, and what is special about it. What a stand wears follows the same pattern, but
/// tells the place of the stand instead of where it is.
const PARTS: usize = 6;
const LOOK_SHIFT: u32 = 6;
/// What the first number says for something that a stand wears. Above it is the place on the stand.
const WORN_MARK: u16 = Kind::ALL.len() as u16 + 1;
const PER_BANK: usize = MAX_NUMBERS / PARTS;
/// Each region has several chunks of numbers. 128 places are enough for all things in it.
const BANKS: usize = 4;
type Bank = [u16; MAX_NUMBERS];

fn key(region: Chunk, bank: usize) -> Chunk {
    /// Regions have coordinates below half of this.
    const APART: i32 = 1 << 21;
    (kept::ORNAMENTS_X + bank as i32 * APART + region.0, region.1)
}

fn stack_from(numbers: &[u16]) -> Stack {
    let &[item, damage, extra] = numbers else {
        return Stack::default();
    };
    Stack {
        damage,
        extra,
        ..Stack::one(item)
    }
}

impl<F: Flash> Edits<'_, F> {
    /// The item in a frame.
    fn framed(&mut self, frame: &Ornament) -> Result<Stack, Failed> {
        let place = usize::from(frame.place);
        let mut bank: Bank = [0; _];
        self.load_numbers(key(frame.region(), place / PER_BANK), &mut bank)?;
        let first = place % PER_BANK * PARTS;
        Ok(stack_from(&bank[first + 3..first + PARTS]))
    }

    /// What a stand wears, and a free place in the same region.
    fn worn(&mut self, stand: &Ornament) -> Result<(Outfit, Option<u8>), Failed> {
        let mut worn = [(Stack::default(), 0); WORN];
        let mut free = None;
        let mut bank: Bank = [0; _];
        for number in 0..BANKS {
            self.load_numbers(key(stand.region(), number), &mut bank)?;
            for (i, entry) in bank.as_chunks::<PARTS>().0.iter().enumerate() {
                let place = (number * PER_BANK + i) as u8;
                if entry[0] == 0 {
                    free = free.or(Some(place));
                } else if entry[0] & 7 == WORN_MARK && entry[1] == stand.place.into() {
                    let part = usize::from(entry[0] >> 3) % WORN;
                    worn[part] = (stack_from(&entry[3..]), place);
                }
            }
        }
        Ok((worn, free))
    }

    fn store_entry(&mut self, region: Chunk, place: u8, numbers: &[u16]) -> Result<(), Failed> {
        let place = usize::from(place);
        self.store_numbers(
            key(region, place / PER_BANK),
            place % PER_BANK * PARTS,
            numbers,
        )
    }

    fn clear_entry(&mut self, region: Chunk, place: u8) -> Result<(), Failed> {
        let place = usize::from(place);
        self.clear_number(key(region, place / PER_BANK), place % PER_BANK * PARTS)
    }
}

/// What a stand wears: helmet, chestplate, leggings and boots, and where each of it is stored.
type Outfit = [(Stack, u8); WORN];

/// How something gets hit.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Whack {
    Hand {
        is_creative: bool,
    },
    Shot,
    Blast,
    /// Nothing holds it any more.
    Loose,
}

/// All of them around the players.
pub struct Ornaments {
    list: [Ornament; MAX_ORNAMENTS],
    near: Near,
    /// For how many ticks it doesn't look for more of them.
    pause: u8,
    /// The place of the stand that was hit last, and the tick.
    struck: (u8, u32),
}

impl Default for Ornaments {
    fn default() -> Self {
        Self::new()
    }
}

impl Ornaments {
    pub const fn new() -> Self {
        Self {
            list: [Ornament::NONE; _],
            near: Near::new(),
            pause: 0,
            struck: (0, 0),
        }
    }

    pub fn list(&self) -> impl Iterator<Item = &Ornament> {
        self.list.iter().filter(|one| one.kind().is_some())
    }

    /// The one in a place of the list. Its entity has the number 65535 minus that place.
    pub fn get(&self, place: usize) -> Option<&Ornament> {
        self.list.get(place).filter(|one| one.kind().is_some())
    }

    /// The number of the knot on a fence.
    pub(crate) fn knot_at(&self, at: Pos) -> Option<i32> {
        self.place_of_knot(at).map(|place| id_of(place).into())
    }

    fn place_of_knot(&self, at: Pos) -> Option<usize> {
        let is_it = |one: &Ornament| one.kind() == Some(Kind::Knot) && one.cell() == at;
        self.list.iter().position(is_it)
    }

    fn free(&self) -> Option<usize> {
        self.list.iter().position(|one| one.kind().is_none())
    }

    fn put(&mut self, place: usize, new: Ornament) {
        let count = (self.list[place].stamp >> STAMP_BITS) % ((1 << (8 - STAMP_BITS)) - 1) + 1;
        let stamp = count << STAMP_BITS;
        self.list[place] = Ornament { stamp, ..new };
    }

    /// Takes one off the list. The stamp stays, so that clients notice when something else comes.
    fn vacate(&mut self, place: usize) {
        let stamp = self.list[place].stamp;
        self.list[place] = Ornament {
            stamp,
            ..Ornament::NONE
        };
    }

    /// Whether a stand is where a block would be.
    pub(crate) fn fills(&self, at: Pos) -> bool {
        let mut stands = self
            .list
            .iter()
            .filter(|one| one.kind() == Some(Kind::Stand));
        stands.any(|stand| {
            let cell = stand.cell();
            (cell.x, cell.z) == (at.x, at.z) && (cell.y..cell.y + 2).contains(&at.y)
        })
    }

    /// Makes space for those of a region that is nearer to the players than another one. Returns
    /// whether there is some now.
    fn make_room(&mut self, wanted: Chunk) -> bool {
        let away = |region: Chunk| self.near.away(region);
        let regions = self.list().map(Ornament::region);
        let Some(farthest) = regions.max_by_key(|&region| away(region)) else {
            return true;
        };
        if away(farthest) <= away(wanted) {
            return false;
        }
        for place in 0..MAX_ORNAMENTS {
            if self.list[place].kind().is_some() && self.list[place].region() == farthest {
                self.vacate(place);
            }
        }
        self.near.set(farthest, false);
        true
    }
}

fn id_of(place: usize) -> u16 {
    u16::MAX - place as u16
}

impl<F: Flash> Game<'_, F> {
    /// Finds one by the number of the entity, if a player is close enough.
    pub(crate) fn ornament_within_reach(&self, slot: usize, id: i32) -> Option<usize> {
        let place = usize::from(u16::MAX - u16::try_from(id).ok()?);
        let one = self.ornaments.list.get(place)?;
        let mut spot = one.spot();
        if one.kind()? == Kind::Stand {
            return self.is_within_reach(slot, spot, STAND).then_some(place);
        }
        const FLAT: Size = Size {
            half: 0.5,
            height: 0.0,
        };
        spot.settle();
        self.is_within_reach(slot, spot, FLAT).then_some(place)
    }

    /// What a player gets who wants to have the same in their hand.
    pub(crate) fn copy_of_ornament(&mut self, id: i32) -> Option<u16> {
        let place = usize::from(u16::MAX - u16::try_from(id).ok()?);
        let one = *self.ornaments.list.get(place)?;
        let kind = one.kind()?;
        if kind.is_frame() && one.look & look::FULL != 0 {
            return Some(self.world.edits.framed(&one).ok()?.item);
        }
        Some(kind.item())
    }

    /// Whether the block behind something can hold it.
    fn holds(&mut self, at: Pos, side: Direction) -> bool {
        /// Carpets and the like are too thin.
        const THIN: u8 = 3;
        let state = self.world.block(at);
        let known = Block::of(state);
        let is_flat = matches!(known.default, block::REPEATER | block::COMPARATOR);
        if is_flat {
            return !matches!(side, Direction::Up | Direction::Down);
        }
        known.has(SOLID) && (known.height == 0 || known.height >= THIN)
    }

    /// Whether something has enough space and is held, not counting others of its kind.
    fn has_wall(&mut self, at: Pos, side: Direction, size: (i32, i32), least: u8) -> bool {
        cells(at, side, size).all(|cell| {
            cell.is_in_world()
                && self.world.footing(cell).height() <= least
                && self.holds(cell.next(side.opposite()), side)
        })
    }

    /// Whether it can stay where it hangs. `own` is its place in the list, if it has one.
    pub fn can_hang(&mut self, one: &Ornament, own: Option<usize>) -> bool {
        if one.kind() == Some(Kind::Knot) {
            return is_fence(self.world.block(one.cell()));
        }
        /// The edge of a frame that is free, in sixteenths.
        const EDGE: u8 = 2;
        let least = match one.kind() {
            Some(Kind::Painting) => 0,
            _ => EDGE,
        };
        let others = self.ornaments.list.iter().enumerate();
        let mut others =
            others.filter(|(place, other)| other.kind().is_some() && Some(*place) != own);
        !others.any(|(_, other)| one.is_in_the_way_of(other))
            && self.has_wall(one.cell(), one.side(), one.size(), least)
    }

    /// Chooses a picture that fits: one of the largest.
    fn picture_for(&mut self, at: Pos, side: Direction) -> Option<u8> {
        const BY_CHANCE: u8 = 1 << 6;
        const MOST: u8 = 4;
        let fits_size = |size: u8| move |&(_, picture): &(usize, &u8)| *picture == size | BY_CHANCE;
        let pictures = || PAINTINGS.iter().enumerate();
        let (mut largest, mut count, mut chosen) = (0, 0, None);
        for (high, wide) in (1..=MOST).flat_map(|high| (1..=MOST).map(move |wide| (high, wide))) {
            let size = wide | high << 3;
            let area = wide * high;
            let Some((first, _)) = pictures().find(fits_size(size)) else {
                continue;
            };
            let one = Ornament::new(Kind::Painting, side, at, first as u8);
            if area < largest || !self.can_hang(&one, None) {
                continue;
            }
            if area > largest {
                (largest, count) = (area, 0);
            }
            for (number, _) in pictures().filter(fits_size(size)) {
                // Each of them has the same chance in the end.
                count += 1;
                if self.random.below(count) == 0 {
                    chosen = Some(number as u8);
                }
            }
        }
        chosen
    }

    /// Where something comes to rest that falls from a place: the block, and how high in it.
    fn resting_place(&mut self, at: Pos) -> Option<(Pos, u8)> {
        let mut cell = at;
        while cell.is_in_world() {
            match self.world.footing(cell).height() {
                0 => cell = cell.next(Direction::Down),
                height if height < Footing::FULL => return Some((cell, height)),
                height => return Some((cell.next(Direction::Up), height - Footing::FULL)),
            }
        }
        None
    }

    /// Hangs or puts up what a player holds. Returns whether it is something like that.
    #[inline(never)]
    pub(crate) fn hang_up(
        &mut self,
        slot: usize,
        hand: usize,
        item: u16,
        click: &Click,
    ) -> Result<bool, Failed> {
        let Some(kind) = Kind::of(item) else {
            return Ok(false);
        };
        let Some(player) = &self.players[slot] else {
            return Ok(true);
        };
        let (side, yaw) = (click.face, player.yaw);
        let picture = player.inventory.get(hand).damage;
        let at = click.at.next(side);
        let new = match kind {
            Kind::Stand => {
                let Some(new) = self.stand_for(click, yaw) else {
                    return Ok(true);
                };
                new
            }
            Kind::Painting => {
                if matches!(side, Direction::Up | Direction::Down) {
                    return Ok(true);
                }
                // One of its own choice, or the one that the item is about.
                let picture = match picture {
                    0 => self.picture_for(at, side),
                    number => u8::try_from(number - 1).ok(),
                };
                let Some(picture) = picture else {
                    return Ok(true);
                };
                Ornament::new(kind, side, at, picture)
            }
            _ => Ornament::new(kind, side, at, 0),
        };
        if kind != Kind::Stand && !self.can_hang(&new, None) {
            return Ok(true);
        }
        if !self.keep_ornament(new)? {
            if let Some(player) = &mut self.players[slot] {
                player.hint = Some("There is no space for more of these here");
            }
            return Ok(true);
        }
        let (volume, pitch) = match kind {
            Kind::Stand => (0.75, 0.8),
            _ => (1.0, 1.0),
        };
        let at = new.spot().exact();
        self.play(kind.sounds()[PLACED], NEUTRAL, at, volume, pitch);
        self.consume(slot, hand, 0);
        Ok(true)
    }

    /// An armour stand that looks at a player, where they clicked.
    fn stand_for(&mut self, click: &Click, yaw: f32) -> Option<Ornament> {
        if click.face == Direction::Down {
            return None;
        }
        let is_free = Block::of(self.world.block(click.at)).has(REPLACEABLE);
        let at = if is_free {
            click.at
        } else {
            click.at.next(click.face)
        };
        let above = at.next(Direction::Up);
        let has_space = [at, above].iter().all(|&cell| {
            let is_taken = self.ornaments.fills(cell) || self.boats.fills(cell);
            !is_taken && self.world.footing(cell).height() == 0
        });
        let mut players = self.players.iter().flatten();
        if !at.is_in_world() || !has_space || players.any(|player| player.is_in(at)) {
            return None;
        }
        let (cell, height) = self.resting_place(at)?;
        let turn = floor((yaw - 180.0 + 22.5) / 45.0).rem_euclid(8) as u8;
        let look = turn | height << look::HEIGHT_SHIFT;
        Some(Ornament::new(Kind::Stand, Direction::Up, cell, look))
    }

    /// Stores a new one. Returns whether there was space for it.
    fn keep_ornament(&mut self, mut new: Ornament) -> Result<bool, Failed> {
        let region = new.region();
        if self.ornaments.free().is_none() {
            self.ornaments.make_room(region);
        }
        let Some(place) = self.ornaments.free() else {
            return Ok(false);
        };
        let (_, free) = self.world.edits.worn(&new)?;
        let Some(free) = free else {
            return Ok(false);
        };
        new.place = free;
        let [what, flat, high] = new.numbers();
        let numbers = [what, flat, high, 0, 0, 0];
        self.world.edits.store_entry(region, free, &numbers)?;
        self.add_ornament(place, new);
        Ok(true)
    }

    fn add_ornament(&mut self, place: usize, new: Ornament) {
        self.ornaments.put(place, new);
        if new.kind() == Some(Kind::Knot) {
            // Clients get to know now what these animals are tied to.
            let end = Some(End::Knot(new.cell()));
            let tied = self.mobs.all_mut().filter(|mob| mob.held_by() == end);
            tied.for_each(Mob::change_looks);
        }
    }

    /// Ties a knot to a fence if there is none. Returns whether there is one now, or will be as soon
    /// as it is loaded.
    pub(crate) fn make_knot(&mut self, at: Pos) -> Result<bool, Failed> {
        if self.ornaments.place_of_knot(at).is_some() || !self.ornaments.near.has(region_of(at)) {
            return Ok(true);
        }
        self.keep_ornament(Ornament::new(Kind::Knot, Direction::Up, at, 0))
    }

    /// Takes away the knot on a fence.
    pub(crate) fn undo_knot(&mut self, at: Pos) -> Result<(), Failed> {
        let Some(place) = self.ornaments.place_of_knot(at) else {
            return Ok(());
        };
        let one = self.ornaments.list[place];
        self.ornaments.vacate(place);
        self.world.edits.clear_entry(one.region(), one.place)
    }

    /// Stores how one looks now, and lets the clients know.
    fn update(&mut self, place: usize, new: Ornament) -> Result<(), Failed> {
        let numbers = new.numbers();
        self.world
            .edits
            .store_entry(new.region(), new.place, &numbers)?;
        self.ornaments.list[place] = new;
        self.ornaments.list[place].has_changed();
        Ok(())
    }

    /// Lets a player use what is in their hand on one. `height` is how far above its feet they
    /// touch a stand.
    #[inline(never)]
    pub(crate) fn touch(
        &mut self,
        slot: usize,
        other_hand: bool,
        place: usize,
        height: f32,
    ) -> Result<(), Failed> {
        let mut one = self.ornaments.list[place];
        let (Some(kind), Some(player)) = (one.kind(), &self.players[slot]) else {
            return Ok(());
        };
        let hand = player.inventory.hand(other_hand);
        let held = player.inventory.get(hand);
        if kind == Kind::Stand {
            return self.dress(slot, hand, place, height);
        }
        if kind == Kind::Knot {
            return self.use_knot(slot, hand, one.cell());
        }
        if !kind.is_frame() {
            return Ok(());
        }
        let sound = if one.look & look::FULL != 0 {
            one.look = one.look & !look::TURN | (one.turn() + 1) & look::TURN;
            TURNED
        } else if held.is_empty() {
            return Ok(());
        } else {
            let [what, flat, high] = one.numbers();
            let numbers = [what, flat, high, held.item, held.damage, held.extra];
            (self.world.edits).store_entry(one.region(), one.place, &numbers)?;
            one.look |= look::FULL;
            FILLED
        };
        self.update(place, one)?;
        if sound == FILLED {
            self.consume(slot, hand, 0);
        }
        let at = one.spot().exact();
        self.play(kind.sounds()[sound], NEUTRAL, at, 1.0, 1.0);
        Ok(())
    }

    /// Puts armour on a stand, or takes it off.
    fn dress(&mut self, slot: usize, hand: usize, place: usize, height: f32) -> Result<(), Failed> {
        let mut stand = self.ornaments.list[place];
        let (worn, free) = self.world.edits.worn(&stand)?;
        let Some(player) = &self.players[slot] else {
            return Ok(());
        };
        let held = player.inventory.get(hand);
        let survival = player.mode == Mode::Survival;
        let part = if held.is_empty() {
            clicked_part(height, |part| !worn[part].0.is_empty())
        } else {
            let wearable = usize::from(Item::of(held.item).slot);
            (HELMET..HELMET + WORN)
                .contains(&wearable)
                .then(|| wearable - HELMET)
        };
        let Some(part) = part else {
            return Ok(());
        };
        let (old, old_place) = worn[part];
        if held.count > 1 && !old.is_empty() {
            return Ok(());
        }
        let region = stand.region();
        if held.is_empty() {
            self.world.edits.clear_entry(region, old_place)?;
        } else {
            let target = if old.is_empty() {
                free
            } else {
                Some(old_place)
            };
            let Some(target) = target else {
                return Ok(()); // there are too many things in this region
            };
            let numbers = [
                WORN_MARK | (part as u16) << 3,
                stand.place.into(),
                0,
                held.item,
                held.damage,
                held.extra,
            ];
            self.world.edits.store_entry(region, target, &numbers)?;
        }
        let others = (worn.iter().enumerate()).any(|(i, (it, _))| i != part && !it.is_empty());
        stand.look &= !look::DRESSED;
        if others || !held.is_empty() {
            stand.look |= look::DRESSED;
        }
        self.update(place, stand)?;
        if let Some(player) = &mut self.players[slot] {
            let copies = !survival && old.is_empty() && !held.is_empty();
            if !copies {
                let left = match held.count {
                    0 | 1 => old,
                    count => held.of(count - 1),
                };
                player.inventory.put(hand, left);
            }
        }
        // Nothing is heard when it is taken off.
        let sound = Item::of(held.item).sound;
        if sound != 0 {
            let at = stand.spot().exact();
            self.play(sound.into(), NEUTRAL, at, 1.0, 1.0);
        }
        Ok(())
    }

    /// Lets something hit one.
    #[inline(never)]
    pub(crate) fn whack(&mut self, place: usize, blow: Whack) -> Result<(), Failed> {
        /// A stand only breaks if the second blow comes within this many ticks.
        const TWICE: u32 = 5;
        const SHAKES: u8 = 32;
        let mut one = self.ornaments.list[place];
        let Some(kind) = one.kind() else {
            return Ok(());
        };
        let is_creative = blow == Whack::Hand { is_creative: true };
        let (spot, region) = (one.spot(), one.region());
        if kind == Kind::Stand {
            let (last, when) = self.ornaments.struck;
            let is_second =
                usize::from(last) == place && self.ticks.wrapping_sub(when) <= TWICE && when != 0;
            if blow == (Whack::Hand { is_creative: false }) && !is_second {
                self.ornaments.struck = (place as u8, self.ticks);
                self.tell(id_of(place), SHAKES);
                return Ok(());
            }
            let (worn, _) = self.world.edits.worn(&one)?;
            for (stack, its_place) in worn {
                if !stack.is_empty() {
                    self.world.edits.clear_entry(region, its_place)?;
                    if !is_creative {
                        self.toss(&spot, stack);
                    }
                }
            }
        } else if one.look & look::FULL != 0 && kind.is_frame() {
            let stack = self.world.edits.framed(&one)?;
            if !is_creative {
                self.toss(&spot, stack);
            }
            if matches!(blow, Whack::Hand { .. } | Whack::Shot) {
                one.look &= !look::FULL;
                self.update(place, one)?;
                self.play(kind.sounds()[EMPTIED], NEUTRAL, spot.exact(), 1.0, 1.0);
                return Ok(());
            }
        }
        self.world.edits.clear_entry(region, one.place)?;
        self.ornaments.vacate(place);
        self.play(kind.sounds()[BROKEN], NEUTRAL, spot.exact(), 1.0, 1.0);
        if kind == Kind::Knot {
            return self.untie_all(End::Knot(one.cell()));
        }
        // Explosions leave nothing of stands.
        if !is_creative && !(kind == Kind::Stand && blow == Whack::Blast) {
            self.toss(&spot, Stack::one(kind.item()));
        }
        Ok(())
    }

    /// Lets an explosion break all of them that are close.
    pub(crate) fn blow_down(&mut self, middle: &Spot, strength: f32) -> Result<(), Failed> {
        let reach = 2.0 * strength;
        for place in 0..MAX_ORNAMENTS {
            let one = &self.ornaments.list[place];
            if one.kind().is_some() && root(middle.square_to(&one.spot())) <= reach {
                self.whack(place, Whack::Blast)?;
            }
        }
        Ok(())
    }

    /// Lets a shot hit a stand on its way, or what hangs at the block that stops it. Returns whether
    /// it hit something. `block` is that block and the part of the way until there.
    pub(crate) fn shoot_down(
        &mut self,
        shot: &Shot,
        block: Option<(f32, Pos)>,
    ) -> Result<bool, Failed> {
        let is_sharp = matches!(shot.kind, ShotKind::Arrow | ShotKind::Trident { .. });
        if !self.may_break(shot) || self.ornaments.list().next().is_none() {
            return Ok(false);
        }
        let free = block.map_or(1.0, |(free, _)| free);
        let way = shot.speed.map(|speed| speed * free);
        let hit = self.ornaments.list.iter().position(|one| match one.kind() {
            Some(Kind::Stand) => {
                is_sharp && sight::enters(way, shot.spot.to(&one.spot()), STAND, 0.0).is_some()
            }
            Some(Kind::Knot) => false,
            Some(_) => block.is_some_and(|(_, at)| {
                let back = one.side().opposite();
                let mut end = shot.spot;
                for (part, way) in end.part.iter_mut().zip(way) {
                    *part += way;
                }
                end.settle();
                // Exactly at the edge, it can count as inside of the block.
                let cell = at.next(one.side());
                let (x, y, z) = one.side().step();
                let moves_in = way[0] * x as f32 + way[1] * y as f32 + way[2] * z as f32 <= 0.0;
                let is_there = end.cell == cell || end.cell == at;
                is_there && moves_in && one.cells().any(|own| own == cell && own.next(back) == at)
            }),
            None => false,
        });
        let Some(place) = hit else {
            return Ok(false);
        };
        self.whack(place, Whack::Shot).map(|()| true)
    }

    /// Lets one tick pass: brings those that players come close to, forgets others, and looks after
    /// one of them.
    #[inline(never)]
    pub(crate) fn look_after_ornaments(&mut self) -> Result<(), Failed> {
        for slot in 0..MAX_PLAYERS {
            let player = self.players[slot].as_ref();
            let region = player.map(|player| region_of(Spot::new(player.at).cell));
            self.ornaments.near.follow(slot, region);
        }
        let turn = self.ticks as usize % MAX_ORNAMENTS;
        let one = self.ornaments.list[turn];
        match one.kind() {
            None => {}
            Some(_) if !self.ornaments.near.covers(one.region()) => self.ornaments.vacate(turn),
            Some(Kind::Stand) => self.let_stand(turn, one)?,
            Some(_) => {
                if !self.can_hang(&one, Some(turn)) {
                    self.whack(turn, Whack::Loose)?;
                }
            }
        }
        self.ornaments.pause = self.ornaments.pause.saturating_sub(1);
        if self.ornaments.pause > 0 {
            return Ok(());
        }
        match self.ornaments.near.missing() {
            Some(region) => self.bring_ornaments(region),
            None => Ok(()),
        }
    }

    /// Lets a stand fall if the ground below it is gone.
    fn let_stand(&mut self, place: usize, mut stand: Ornament) -> Result<(), Failed> {
        let cell = stand.cell();
        let Some((ground, height)) = self.resting_place(cell) else {
            return self.whack(place, Whack::Blast); // it is gone
        };
        let look = stand.look & !look::HEIGHT | height << look::HEIGHT_SHIFT;
        if (ground, look) == (cell, stand.look) || ground.y > cell.y {
            return Ok(());
        }
        stand.move_to(ground);
        stand.look = look;
        self.update(place, stand)?;
        self.play(
            SOUND_ARMOR_STAND_FALL,
            NEUTRAL,
            stand.spot().exact(),
            1.0,
            1.0,
        );
        Ok(())
    }

    /// Reads all of them in a region, as far as there is space.
    #[inline(never)]
    fn bring_ornaments(&mut self, region: Chunk) -> Result<(), Failed> {
        const PAUSE: u8 = 20;
        let mut bank: Bank = [0; _];
        for number in 0..BANKS {
            self.world
                .edits
                .load_numbers(key(region, number), &mut bank)?;
            for (i, numbers) in bank.as_chunks::<PARTS>().0.iter().enumerate() {
                let place = number * PER_BANK + i;
                let Some(one) = Ornament::from_numbers(region, place, numbers) else {
                    continue;
                };
                let is_it = |other: &Ornament| {
                    usize::from(other.place) == place && other.region() == region
                };
                if self.ornaments.list().any(is_it) {
                    continue;
                }
                if self.ornaments.free().is_none() {
                    self.ornaments.make_room(region);
                }
                let Some(free) = self.ornaments.free() else {
                    self.ornaments.pause = PAUSE;
                    return Ok(());
                };
                self.add_ornament(free, one);
            }
        }
        self.ornaments.near.set(region, true);
        Ok(())
    }
}

/// Which part of a stand a player touches with an empty hand, if it wears something there.
fn clicked_part(height: f32, has: impl Fn(usize) -> bool) -> Option<usize> {
    const PARTS: [(usize, f32, f32); WORN] =
        [(3, 0.1, 0.55), (1, 0.9, 1.6), (2, 0.4, 1.2), (0, 1.6, 9.0)];
    let mut parts = PARTS.iter();
    let found = parts.find(|&&(part, from, to)| (from..to).contains(&height) && has(part));
    found.map(|&(part, ..)| part)
}

/// Which of them a client knows, by their stamps.
pub struct KnownOrnaments([u8; MAX_ORNAMENTS]);

impl Default for KnownOrnaments {
    fn default() -> Self {
        Self::new()
    }
}

impl KnownOrnaments {
    pub const fn new() -> Self {
        Self([0; _])
    }

    /// Tells the client what changed since the last time, as far as there is space.
    #[inline(never)]
    pub(crate) fn send<F: Flash>(
        &mut self,
        ornaments: &Ornaments,
        edits: &mut Edits<'_, F>,
        is_visible: impl Fn(Pos) -> bool,
        out: &mut Writer,
    ) -> Result<(), Failed> {
        /// A stand can wear four things with long names.
        const SPACE: usize = 900;
        for (place, known) in self.0.iter_mut().enumerate() {
            let one = &ornaments.list[place];
            let kind = one.kind().filter(|_| is_visible(one.cell()));
            let stamp = kind.map_or(0, |_| one.stamp);
            if *known == stamp {
                continue;
            }
            if out.space() < SPACE {
                return Ok(());
            }
            let is_same = *known >> STAMP_BITS == stamp >> STAMP_BITS;
            let is_new = *known == 0 || !is_same;
            if *known != 0 && !is_same {
                disappear(id_of(place), out);
            }
            *known = stamp;
            if let Some(kind) = kind {
                show(one, id_of(place).into(), kind, is_new, edits, out)?;
            }
        }
        Ok(())
    }
}

/// Describes one to a client.
fn show<F: Flash>(
    one: &Ornament,
    id: i32,
    kind: Kind,
    is_new: bool,
    edits: &mut Edits<'_, F>,
    out: &mut Writer,
) -> Result<(), Failed> {
    const SIDE: [u8; 2] = [8, 12];
    const ITEM: [u8; 2] = [9, 7];
    const TURN: [u8; 2] = [10, 1];
    const PICTURE: [u8; 2] = [9, 34];
    let (side, turn) = (one.side() as i32, one.turn());
    let turn_of_stand = Turn(u16::from(turn) << 13);
    if is_new {
        let Pos { x, y, z } = one.cell();
        let (at, yaw, details) = match kind {
            Kind::Stand => (one.spot().exact(), turn_of_stand.byte(), 0),
            _ => ([x, y, z].map(f64::from), 0, side),
        };
        out.packet(true, |p| {
            describe_entity(id, kind.entity(), &at, [0.0; 3], [0, yaw, yaw], details, p);
        });
    }
    match kind {
        Kind::Stand => {
            if !is_new {
                out.packet(true, |p| {
                    p.varint(ENTITY_POSITION_SYNC);
                    p.varint(id);
                    p.varint(0); // directly
                    one.spot().exact().iter().for_each(|&c| p.f64(c));
                    p.f32(turn_of_stand.in_degrees());
                    p.f32(0.0);
                    p.bool(true); // on the ground
                });
            }
            if is_new && one.look & look::DRESSED == 0 {
                return Ok(());
            }
            let (worn, _) = edits.worn(one)?;
            let extras: [_; WORN] = array::from_fn(|part| edits.extra(worn[part].0));
            out.packet(true, |p| {
                const HEAD: u8 = 5;
                const MORE: u8 = 0x80;
                p.varint(SET_EQUIPMENT);
                p.varint(id);
                for (part, extra) in extras.iter().enumerate() {
                    let more = if part + 1 < WORN { MORE } else { 0 };
                    p.u8((HEAD - part as u8) | more);
                    worn[part].0.write_with(extra, p);
                }
            });
        }
        Kind::Knot => {}
        Kind::Painting => out.packet(true, |p| {
            p.varint(SET_ENTITY_DATA);
            p.varint(id);
            p.put(&SIDE);
            p.varint(side);
            p.put(&PICTURE);
            p.varint(i32::from(one.picture()) + 1);
            p.u8(0xFF); // the end
        }),
        Kind::Frame | Kind::GlowFrame => {
            let stack = match one.look & look::FULL {
                0 => Stack::default(),
                _ => edits.framed(one)?,
            };
            let extra = edits.extra(stack);
            out.packet(true, |p| {
                p.varint(SET_ENTITY_DATA);
                p.varint(id);
                p.put(&SIDE);
                p.varint(side);
                p.put(&ITEM);
                stack.write_with(&extra, p);
                p.put(&TURN);
                p.varint(turn.into());
                p.u8(0xFF); // the end
            });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::vec::Vec;

    #[test]
    fn numbers_keep_everything() {
        let cell = Pos {
            x: -1_234_567,
            y: -60,
            z: 7_654_321,
        };
        for kind in Kind::ALL {
            for side in Direction::ALL {
                let mut one = Ornament::new(kind, side, cell, 46);
                one.place = 127;
                assert_eq!(
                    (one.cell(), one.kind(), one.side()),
                    (cell, Some(kind), side)
                );
                let [a, b, c] = one.numbers();
                assert!(a < 1 << 15);
                let again = Ornament::from_numbers(one.region(), 127, &[a, b, c, 1, 2, 3]);
                let again = again.unwrap();
                assert_eq!(
                    (again.at, again.what, again.look),
                    (one.at, one.what, one.look)
                );
            }
        }
        let worn = [WORN_MARK | 3 << 3, 127, 0, 5, 6, 7];
        assert!(Ornament::from_numbers((0, 0), 0, &worn).is_none());
    }

    #[test]
    fn paintings_cover_their_blocks() {
        let at = Pos { x: 0, y: 64, z: 0 };
        // Right and up, if it can't be in the middle.
        let all: Vec<_> = cells(at, Direction::South, (2, 2)).collect();
        assert_eq!(right_of(Direction::South), Direction::East);
        let want = [(0, 64), (1, 64), (0, 65), (1, 65)];
        assert_eq!(all, want.map(|(x, y)| Pos { x, y, z: 0 }));
        let all: Vec<_> = cells(at, Direction::South, (4, 3)).collect();
        assert_eq!((all[0].x, all[0].y), (-1, 63));
        assert_eq!((all[11].x, all[11].y), (2, 65));
    }

    #[test]
    fn hands_find_what_a_stand_wears() {
        let all = |height| clicked_part(height, |_| true);
        assert_eq!(all(0.2), Some(3));
        assert_eq!(all(0.7), Some(2));
        assert_eq!(all(1.0), Some(1));
        assert_eq!(all(1.7), Some(0));
        assert_eq!(clicked_part(1.0, |part| part == 2), Some(2));
        assert_eq!(clicked_part(1.0, |part| part == 0), None);
    }
}
