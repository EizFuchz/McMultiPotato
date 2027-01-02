//! Signals: what gives them, and what they do.
//!
//! There are no redstone circuits yet. But levers, buttons, pressure plates, targets, redstone
//! torches and blocks of redstone reach what is next to them, also through a whole block.

use crate::{
    blocks::{Block, Blocks, Direction, FALSE, Pos, Property, TRUE, flags, other_half, support},
    edits::{Failed, Flash},
    fighting::Target,
    game::Game,
    generated::{
        clicks::CLICKS,
        ids::{
            block::*,
            registry::{SOUND_COPPER_BULB_TURN_OFF, SOUND_COPPER_BULB_TURN_ON, SOUND_LEVER_CLICK},
        },
    },
    loose::Loose,
    math::floor,
    mining::Breaker,
    mobs::PLAYER,
    shots::{Shot, side_hit},
    tnt::is_tnt,
    walking::{Matter, Size, Spot},
};

/// Two opposite corners of something in a block.
type Corners = [[f32; 3]; 2];

/// How high pressure plates feel someone.
const PLATE_HEIGHT: f32 = 0.25;
const ARROW: Size = Size {
    half: 0.25,
    height: 0.5,
};

pub(crate) fn is_plate(block: &Block) -> bool {
    block.has(flags::SENDS)
        && (block.knows(Property::Powered) || block.knows(Property::Power))
        && !block.knows(Property::Face)
        && block.default != TARGET
}

pub(crate) fn is_button(block: &Block) -> bool {
    block.has(flags::SENDS) && block.knows(Property::Face) && !block.has(flags::SWITCH)
}

/// Whether only the living press it, and no items or arrows.
fn is_hard(block: &Block) -> bool {
    matches!(
        block.default,
        STONE_BUTTON
            | POLISHED_BLACKSTONE_BUTTON
            | STONE_PRESSURE_PLATE
            | POLISHED_BLACKSTONE_PRESSURE_PLATE
    )
}

/// How many ticks it stays in when nobody presses it any more.
fn stays_in(block: &Block) -> u32 {
    match block.default {
        LIGHT_WEIGHTED_PRESSURE_PLATE | HEAVY_WEIGHTED_PRESSURE_PLATE => 10,
        _ if is_button(block) && !is_hard(block) => 30,
        _ => 20,
    }
}

/// The part of a button or a pressure plate that feels something.
fn corners(block: &Block, state: u16) -> Corners {
    const LOW: f32 = 1.0 / 16.0;
    const DEPTH: f32 = 2.0 / 16.0;
    let Some(behind) = support(state).filter(|_| is_button(block)) else {
        let high = 1.0 - LOW;
        return [[LOW, 0.0, LOW], [high, PLATE_HEIGHT, high]];
    };
    let (x, y, z) = behind.step();
    let [mut from, mut to] = [[5.0 / 16.0; 3], [11.0 / 16.0; 3]];
    for (i, way) in [x, y, z].into_iter().enumerate() {
        match way {
            1 => (from[i], to[i]) = (1.0 - DEPTH, 1.0),
            -1 => (from[i], to[i]) = (0.0, DEPTH),
            _ => {}
        }
    }
    [from, to]
}

impl<F: Flash> Game<'_, F> {
    /// Whether the block at some place gives a signal to the one on its other side. The strong
    /// ones go through that block.
    fn signals(&mut self, from: Pos, to: Direction, is_strong: bool) -> bool {
        let state = self.world.block(from);
        let block = Block::of(state);
        if !block.has(flags::SENDS) {
            return false;
        }
        match block.default {
            REDSTONE_BLOCK => !is_strong,
            TARGET => !is_strong && self.later.is_waiting(from),
            REDSTONE_TORCH | REDSTONE_WALL_TORCH => {
                let reaches = match is_strong {
                    true => to == Direction::Up,
                    false => support(state) != Some(to),
                };
                reaches && block.get(state, Property::Lit) == Some(TRUE)
            }
            LEVER => {
                let is_on = block.get(state, Property::Powered) == Some(TRUE);
                is_on && (!is_strong || support(state) == Some(to))
            }
            // What is pressed is not stored, but waits for its end.
            _ => {
                let below = match is_plate(block) {
                    true => Some(Direction::Down),
                    false => support(state),
                };
                self.later.is_waiting(from) && (!is_strong || below == Some(to))
            }
        }
    }

    pub(crate) fn has_signal(&mut self, at: Pos) -> bool {
        Direction::ALL.into_iter().any(|side| {
            let beside = at.next(side);
            let back = side.opposite();
            if self.signals(beside, back, false) {
                return true;
            }
            let others = Direction::ALL.into_iter().filter(|&other| other != back);
            let mut others = others.map(|other| (beside.next(other), other.opposite()));
            Block::of(self.world.block(beside)).has(flags::OPAQUE)
                && others.any(|(from, to)| self.signals(from, to, true))
        })
    }

    /// Lets a block look soon whether it gets a signal, if that matters to it.
    pub(crate) fn listen(&mut self, at: Pos) {
        let state = self.world.block(at);
        if is_tnt(state) {
            self.check_signal(at);
        } else if Block::of(state).has(flags::HEARS) {
            self.later.signals.add(at);
        }
    }

    /// Lets everything around a lever and the like adapt to what it does now. That is also for
    /// places where something like that is gone.
    #[inline(never)]
    pub(crate) fn spread_signal(&mut self, from: Pos) -> Result<(), Failed> {
        let mut result = self.adapt(from);
        if Block::of(self.world.block(from)).has(flags::HEARS) {
            return result; // that is all it was about
        }
        for side in Direction::ALL {
            let beside = from.next(side);
            result = result.and(self.adapt(beside));
            if Block::of(self.world.block(beside)).has(flags::OPAQUE) {
                for other in Direction::ALL {
                    if other != side.opposite() {
                        result = result.and(self.adapt(beside.next(other)));
                    }
                }
            }
        }
        result
    }

    /// Lets a block do what its signal wants, if it doesn't yet.
    fn adapt(&mut self, at: Pos) -> Result<(), Failed> {
        /// A lamp is still lit for so many ticks.
        const GLOWS: u32 = 4;
        let state = self.world.block(at);
        let block = Block::of(state);
        if !block.has(flags::HEARS) {
            return Ok(());
        }
        if is_tnt(state) {
            self.check_signal(at);
            return Ok(());
        }
        let other = other_half(block, state).map(|way| at.next(way));
        let is_on = self.has_signal(at) || other.is_some_and(|other| self.has_signal(other));
        let property = match block.default {
            REDSTONE_LAMP => Property::Lit,
            HOPPER => Property::Enabled,
            _ => Property::Powered,
        };
        let is_set = is_on != (property == Property::Enabled);
        let new = if is_set { TRUE } else { FALSE };
        if block.get(state, property) == Some(new) {
            return Ok(());
        }
        let mut next = block.with(state, property, new);
        match block.default {
            REDSTONE_LAMP if !is_on => {
                if !self.later.is_waiting(at) {
                    self.later.wait(at, self.ticks.wrapping_add(GLOWS));
                }
                return Ok(());
            }
            BELL if is_on => {
                let side = block.facing(state).unwrap_or(Direction::North);
                self.swing_bell(at, state, side);
            }
            NOTE_BLOCK if is_on => self.play_note(at),
            _ if block.knows(Property::Open) => {
                next = block.with(next, Property::Open, new);
                if block.get(state, Property::Open) != Some(new) {
                    self.hear(at, state, is_on, None);
                }
            }
            _ if block.knows(Property::Lit) && property == Property::Powered && is_on => {
                let is_lit = block.get(state, Property::Lit) == Some(TRUE);
                let lit = if is_lit { FALSE } else { TRUE };
                next = block.with(next, Property::Lit, lit);
                let sound = match is_lit {
                    true => SOUND_COPPER_BULB_TURN_OFF,
                    false => SOUND_COPPER_BULB_TURN_ON,
                };
                self.sound(None, sound, at, 1.0, 1.0);
            }
            _ => {}
        }
        let changes = self.plan(|draft| draft.swing(at, next));
        self.drop_all(&changes, None, Breaker::NOBODY); // what hangs on a trapdoor, for example
        self.apply(&changes)
    }

    /// Turns off a lamp that had no signal for a moment.
    pub(crate) fn dim(&mut self, at: Pos, state: u16) -> Result<(), Failed> {
        match self.has_signal(at) {
            true => Ok(()),
            false => self.change(at, Block::of(state).with(state, Property::Lit, FALSE)),
        }
    }

    /// Lets everyone hear that something opens, closes, or goes in or out. The player who does it
    /// hears most of it without the server.
    pub(crate) fn hear(&mut self, at: Pos, state: u16, is_on: bool, by: Option<usize>) {
        const LEVER_VOLUME: f32 = 0.3;
        let block = Block::of(state);
        if block.default == LEVER {
            let pitch = if is_on { 0.6 } else { 0.5 };
            return self.sound(None, SOUND_LEVER_CLICK, at, LEVER_VOLUME, pitch);
        }
        let Ok(row) = CLICKS.binary_search_by_key(&block.default, |row| row.0) else {
            return;
        };
        let (_, on, off) = CLICKS[row];
        let sound = if is_on { on } else { off };
        let pitch = match block.knows(Property::Open) {
            true => 0.9 + self.random.up_to(0.1),
            false => 1.0,
        };
        self.sound(by, sound.into(), at, 1.0, pitch);
    }

    /// Presses a button, a pressure plate or a target. Returns whether nobody did that already.
    pub(crate) fn press(&mut self, at: Pos, ticks: u32, by: Option<usize>) -> bool {
        let until = self.ticks.wrapping_add(ticks);
        if self.later.is_waiting(at) || !self.later.wait(at, until) {
            return false;
        }
        let state = self.world.block(at);
        let block = Block::of(state);
        if block.default != TARGET {
            // Nobody has to remember this, so it is not stored.
            let pressed = block.with(state, Property::Powered, TRUE);
            self.show(at, block.with(pressed, Property::Power, 1));
            self.hear(at, state, true, by);
        }
        self.later.signals.add(at);
        true
    }

    /// Presses a button for as long as that takes.
    pub(crate) fn press_button(&mut self, at: Pos, slot: usize) {
        let block = Block::of(self.world.block(at));
        self.press(at, stays_in(block), Some(slot));
    }

    /// Lets something that was pressed come out again, unless someone still presses it.
    pub(crate) fn come_out(&mut self, at: Pos, state: u16) {
        let block = Block::of(state);
        if block.default != TARGET {
            if self.is_held_down(at, state) {
                let until = self.ticks.wrapping_add(stays_in(block));
                self.later.wait(at, until);
                return;
            }
            self.show(at, state);
            self.hear(at, state, false, None);
        }
        self.later.signals.add(at);
    }

    /// Whether something presses a button or a pressure plate right now.
    fn is_held_down(&self, at: Pos, state: u16) -> bool {
        let block = Block::of(state);
        let [from, to] = corners(block, state);
        let corner = Spot {
            cell: at,
            part: [0.0; 3],
        };
        let touches = |spot: &Spot, size: Size| {
            let Size { half, height } = size;
            let way = corner.to(spot);
            let (low, high) = ([-half, 0.0, -half], [half, height, half]);
            (0..3).all(|i| way[i] + low[i] < to[i] && way[i] + high[i] > from[i])
        };
        let is_plate = is_plate(block);
        let mut everyone = Target::all().filter_map(|target| self.place_of(target));
        if is_plate && everyone.any(|(spot, size)| touches(&spot, size)) {
            return true;
        }
        let mut items = self.pile.items().iter().flatten();
        let mut shots = self.shots.list().iter().flatten();
        !is_hard(block)
            && (is_plate && items.any(|item| touches(&item.spot, Loose::SIZE))
                || shots.any(|shot| shot.is_arrow() && touches(&shot.spot, ARROW)))
    }

    /// Lets a player press the pressure plates below.
    pub(crate) fn walk_on_plates(&mut self, slot: usize) {
        let player = self.players[slot].as_ref();
        if let Some(player) = player.filter(|player| player.seat.is_none()) {
            let spot = Spot::new(player.at);
            self.step_on(&spot, PLAYER.half);
        }
    }

    /// Lets someone press the pressure plates below.
    #[inline(never)]
    pub(crate) fn step_on(&mut self, spot: &Spot, half: f32) {
        const EDGE: f32 = 1.0 / 16.0;
        if spot.part[1] >= PLATE_HEIGHT {
            return;
        }
        let reach = half - EDGE;
        let range = |c: f32| floor(c - reach)..=floor(c + reach);
        for x in range(spot.part[0]) {
            for z in range(spot.part[2]) {
                self.load_plate(
                    Pos {
                        x: spot.cell.x + x,
                        y: spot.cell.y,
                        z: spot.cell.z + z,
                    },
                    true,
                );
            }
        }
    }

    /// Presses a pressure plate, if there is one that feels this.
    pub(crate) fn load_plate(&mut self, at: Pos, is_alive: bool) {
        if self.world.footing(at).matter() != Matter::Plate {
            return;
        }
        let block = Block::of(self.world.block(at));
        if is_alive || !is_hard(block) {
            self.press(at, stays_in(block), None);
        }
    }

    /// Lets a target or a bell notice what has hit it on some part of its way.
    #[inline(never)]
    pub(crate) fn set_off(&mut self, shot: &Shot, at: Pos, way: [f32; 3]) {
        const BY_ARROW: u32 = 20;
        const BY_OTHERS: u32 = 8;
        let state = self.world.block(at);
        match Block::of(state).default {
            TARGET => {
                let ticks = if shot.is_arrow() { BY_ARROW } else { BY_OTHERS };
                self.press(at, ticks, None);
            }
            BELL => {
                let mut end = shot.spot;
                (end.part.iter_mut().zip(way)).for_each(|(part, way)| *part += way);
                end.settle();
                let height = f32::from(self.world.footing(at).height()) / 16.0;
                let [x, y, z] = side_hit(&end, shot.speed, at, height).map(|c| c as i32);
                let inside = Spot::on(at).to(&end)[1];
                let mut sides = Direction::ALL.into_iter();
                if let Some(side) = sides.find(|side| side.step() == (x, y, z)) {
                    self.ring(at, side, inside);
                }
            }
            _ => {}
        }
    }

    /// Lets an arrow that is stuck press the wooden button or the pressure plate around it.
    #[inline(never)]
    pub(crate) fn press_with(&mut self, arrow: &Shot) {
        let at = arrow.spot.cell;
        let state = self.world.block(at);
        let block = Block::of(state);
        let feels = (is_button(block) || is_plate(block)) && !is_hard(block);
        if feels && self.is_held_down(at, state) {
            self.press(at, stays_in(block), None);
        }
    }
}
