//! Blocks that hold things without a window: jukeboxes, chiseled bookshelves and decorated pots.
//!
//! What is in them is stored like the contents of a chest, and hoppers can use them. Only the songs
//! that play right now are in RAM.

use crate::{
    blocks::{Block, Blocks as _, Click, Direction, Pos},
    containers::Kind,
    edits::{Failed, Flash},
    game::Game,
    generated::{
        discs::DISCS,
        ids::{
            block::{CHISELED_BOOKSHELF, DECORATED_POT, JUKEBOX},
            item::*,
            registry::*,
        },
    },
    inventory::Stack,
    items::Item,
    mark::Mark,
    mining::Breaker,
    shots::Shot,
    walking::Spot,
};

/// How many books fit into a chiseled bookshelf: two rows of three.
pub(crate) const BOOKS: usize = 6;
const COLUMNS: usize = 3;
/// Songs that the server knows the end of. More can play, but without notes above the jukebox.
const MAX_SONGS: usize = 8;

#[derive(Clone, Copy)]
struct Song {
    _mark: Mark,
    at: Pos,
    /// The tick in which it is over.
    end: u32,
}

/// The jukeboxes that play something.
pub struct Songs([Option<Song>; MAX_SONGS]);

impl Default for Songs {
    fn default() -> Self {
        Self::new()
    }
}

impl Songs {
    pub const fn new() -> Self {
        Self([None; _])
    }

    fn forget(&mut self, at: Pos) {
        for song in &mut self.0 {
            song.take_if(|song| song.at == at);
        }
    }
}

/// The number of the song on a music disc.
fn song_on(item: u16) -> Option<usize> {
    DISCS.iter().position(|disc| disc.0 == item)
}

fn is_book(item: u16) -> bool {
    matches!(
        item,
        BOOK | ENCHANTED_BOOK | KNOWLEDGE_BOOK | WRITABLE_BOOK | WRITTEN_BOOK
    )
}

impl Kind {
    /// Whether one more of something fits into a place of such a block. Other containers have rules
    /// of their own.
    pub(crate) fn takes(self, one: Stack, old: Stack) -> bool {
        match self {
            Self::Jukebox => old.is_empty() && song_on(one.item).is_some(),
            Self::Bookshelf => old.is_empty() && is_book(one.item),
            _ => old.is_empty() || old.is_like(one) && old.count < old.most(),
        }
    }
}

/// The place for a book that a player clicks at.
fn clicked_place(state: u16, click: &Click) -> Option<usize> {
    if Block::of(state).facing(state) != Some(click.face) {
        return None;
    }
    let [x, y, z] = click.cursor;
    let aside = match click.face {
        Direction::North => 1.0 - x,
        Direction::South => x,
        Direction::West => z,
        _ => 1.0 - z,
    };
    let part = |c: f32, count: usize| ((c * count as f32) as usize).min(count - 1);
    Some(part(aside, COLUMNS) + part(1.0 - y, BOOKS / COLUMNS) * COLUMNS)
}

/// A bookshelf where there is a book in one of the places now, or none.
fn with_book(state: u16, place: usize, has_book: bool) -> u16 {
    // The states count the places from the last one on, and the first value of each means yes.
    let bit = 1 << (BOOKS - 1 - place);
    let number = state - Block::of(CHISELED_BOOKSHELF).first;
    Block::of(CHISELED_BOOKSHELF).first
        + if has_book {
            number & !bit
        } else {
            number | bit
        }
}

/// The pieces that a decorated pot turns into when something hard hits it.
fn cracked(state: u16) -> u16 {
    /// The states with cracks come first.
    const CRACKED: u16 = 8;
    let first = Block::of(DECORATED_POT).first;
    first + (state - first) % CRACKED
}

fn is_pot(state: u16) -> bool {
    Block::of(state).default == DECORATED_POT
}

/// How the block looks that someone breaks with an item.
pub(crate) fn when_broken(state: u16, by: Breaker) -> u16 {
    let is_tool = !Item::of(by.item).tool().rules.is_empty() && by.item != SHEARS;
    let is_hard = is_tool || matches!(by.item, MACE | TRIDENT);
    match is_pot(state) && is_hard && !by.silk_touch {
        true => cracked(state),
        false => state,
    }
}

impl<F: Flash> Game<'_, F> {
    /// Lets a player put something into such a block, or take it out. Returns whether the click had
    /// a purpose.
    #[inline(never)]
    pub(crate) fn use_holder(
        &mut self,
        slot: usize,
        hand: usize,
        kind: Kind,
        click: &Click,
    ) -> Result<bool, Failed> {
        let at = click.at;
        let state = self.world.block(at);
        let place = match kind {
            Kind::Bookshelf => clicked_place(state, click),
            _ => Some(0),
        };
        let (Some(place), Some(player)) = (place, &self.players[slot]) else {
            return Ok(false);
        };
        let held = player.inventory.get(hand);
        let mut stacks = [Stack::default(); BOOKS];
        (self.containers).peek(&mut self.world.edits, at, kind, &mut stacks)?;
        let old = stacks[place];
        if !held.is_empty() && kind.takes(held, old) {
            let count = if old.is_empty() { 0 } else { old.count };
            self.fill_holder(at, kind, place, held.of(count + 1))?;
            match kind {
                Kind::Bookshelf => self.sound_of_book(at, held, true),
                Kind::Pot => {
                    let fullness = f32::from(count + 1) / f32::from(held.most());
                    let pitch = 0.7 + 0.5 * fullness;
                    self.sound(None, SOUND_DECORATED_POT_INSERT, at, 1.0, pitch);
                    self.wobble(at, state, true);
                }
                _ => {}
            }
            self.consume(slot, hand, 0);
            return Ok(true);
        }
        if kind == Kind::Pot {
            self.sound(None, SOUND_DECORATED_POT_INSERT_FAIL, at, 1.0, 1.0);
            self.wobble(at, state, false);
            return Ok(true);
        }
        if old.is_empty() {
            return Ok(kind == Kind::Bookshelf);
        }
        self.fill_holder(at, kind, place, Stack::default())?;
        if kind == Kind::Jukebox {
            self.drop_from(at.next(Direction::Up), old);
            return Ok(true);
        }
        self.sound_of_book(at, old, false);
        self.with_inventory(slot, |inventory, thrown| {
            let mut book = old;
            if !inventory.add(&mut book) {
                thrown(book);
            }
        });
        Ok(true)
    }

    /// Changes what is in a place of such a block, and lets everyone see and hear it.
    pub(crate) fn fill_holder(
        &mut self,
        at: Pos,
        kind: Kind,
        place: usize,
        new: Stack,
    ) -> Result<(), Failed> {
        (self.containers).poke(&mut self.world.edits, at, kind, place, new)?;
        let state = self.world.block(at);
        match kind {
            Kind::Bookshelf => self.change(at, with_book(state, place, !new.is_empty())),
            Kind::Jukebox => {
                let song = song_on(new.item);
                // The first of its two states is the one with a disc.
                self.change(at, JUKEBOX - u16::from(song.is_some()))?;
                match song {
                    Some(song) => self.play_song(at, song),
                    None => self.stop_song(at),
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }

    fn sound_of_book(&mut self, at: Pos, book: Stack, goes_in: bool) {
        let sound = match (book.item == ENCHANTED_BOOK, goes_in) {
            (false, true) => SOUND_CHISELED_BOOKSHELF_INSERT,
            (true, true) => SOUND_CHISELED_BOOKSHELF_INSERT_ENCHANTED,
            (false, false) => SOUND_CHISELED_BOOKSHELF_PICKUP,
            (true, false) => SOUND_CHISELED_BOOKSHELF_PICKUP_ENCHANTED,
        };
        self.sound(None, sound, at, 1.0, 1.0);
    }

    fn wobble(&mut self, at: Pos, state: u16, is_glad: bool) {
        const WOBBLES: u8 = 1;
        self.block_event(at, state, [WOBBLES, u8::from(!is_glad)]);
    }

    fn play_song(&mut self, at: Pos, song: usize) {
        /// How much longer than the song the original game waits, in ticks.
        const REST: u32 = 20;
        const STARTS: i32 = 1010;
        self.event_near(STARTS, at, song as i32);
        self.songs.forget(at);
        let new = Song {
            _mark: Mark::Used,
            at,
            end: self.ticks.wrapping_add(u32::from(DISCS[song].1) + REST),
        };
        if let Some(free) = self.songs.0.iter_mut().find(|song| song.is_none()) {
            *free = Some(new);
        }
    }

    /// Lets a jukebox go silent.
    pub(crate) fn stop_song(&mut self, at: Pos) {
        const STOPS: i32 = 1011;
        self.songs.forget(at);
        self.event_near(STOPS, at, 0);
    }

    /// Lets one tick pass for all songs: each of them shows a note every second.
    pub(crate) fn go_on_playing(&mut self) {
        const SECOND: u32 = 20;
        for place in 0..MAX_SONGS {
            let Some(song) = self.songs.0[place] else {
                continue;
            };
            let left = song.end.wrapping_sub(self.ticks);
            if left == 0 || left > i32::MAX as u32 {
                self.stop_song(song.at);
            } else if left.is_multiple_of(SECOND) {
                let mut above = Spot::on(song.at);
                above.rise(1.2);
                let colour = self.random.below(4) as f32 / 24.0;
                self.show_particles(PARTICLE_NOTE, &above, [colour, 0.0, 0.0], 1.0, 0);
            }
        }
    }

    /// Breaks a decorated pot that was hit by something that flies.
    pub(crate) fn shatter(&mut self, shot: &Shot, at: Pos) -> Result<(), Failed> {
        const BLOCK_BREAKS: i32 = 2001;
        let state = self.world.block(at);
        if !is_pot(state) || !self.may_break(shot) {
            return Ok(());
        }
        let pieces = cracked(state);
        self.event(None, BLOCK_BREAKS, at, pieces.into());
        self.drop_block(at, pieces, Breaker::NOBODY);
        let changes = self.plan(|draft| draft.remove(at));
        self.apply(&changes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn states_say_where_books_are() {
        let empty = CHISELED_BOOKSHELF;
        assert_eq!(with_book(empty, 5, true), empty - 1);
        assert_eq!(with_book(empty, 0, true), empty - 32);
        let full = (0..BOOKS).fold(empty, |state, place| with_book(state, place, true));
        assert_eq!(full, Block::of(empty).first);
        assert_eq!(with_book(full, 3, false), full + 4);
        assert_eq!(with_book(full, 3, true), full);
    }

    #[test]
    fn pots_crack() {
        assert_eq!(cracked(DECORATED_POT), DECORATED_POT - 8);
        assert_eq!(cracked(DECORATED_POT - 8), DECORATED_POT - 8);
        let broken = |item| when_broken(DECORATED_POT, Breaker::plain(item));
        assert_eq!(broken(0), DECORATED_POT);
        assert_eq!(broken(SHEARS), DECORATED_POT);
        assert_eq!(broken(WOODEN_HOE), DECORATED_POT - 8);
        assert_eq!(broken(MACE), DECORATED_POT - 8);
    }

    #[test]
    fn every_disc_has_a_song() {
        for (number, (disc, ticks)) in DISCS.into_iter().enumerate() {
            assert_eq!(song_on(disc), Some(number));
            assert!((60 * 20..6 * 60 * 20).contains(&ticks));
        }
        assert_eq!(song_on(0), None);
    }
}
