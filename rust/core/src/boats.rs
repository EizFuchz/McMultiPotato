//! Boats and rafts.
//!
//! As in the original game, the client of whoever steers moves a boat, and the server only passes on
//! where it is. Boats without anyone in them float, fall and drift here.

use crate::{
    blocks::{Direction, Pos, is_wet},
    containers::{entry_for, position},
    edits::{Edits, Failed, Flash, kept},
    flowing::current,
    game::{Game, MAX_PLAYERS, Mode, Player},
    generated::ids::{
        item::{
            ACACIA_BOAT, BAMBOO_RAFT, BIRCH_BOAT, CHERRY_BOAT, DARK_OAK_BOAT, JUNGLE_BOAT,
            MANGROVE_BOAT, OAK_BOAT, PALE_OAK_BOAT, POPLAR_BOAT, SPRUCE_BOAT,
        },
        registry::*,
    },
    growing::is_near,
    inventory::Stack,
    mark::Mark,
    math::Turn,
    mobs::NEUTRAL,
    terrain::MIN_Y,
    view,
    walking::{Footing, Motion, Size, Spot},
    world::World,
};

/// Boats in the world. A bigger board can have more.
pub const MAX_BOATS: usize = 8;
pub(crate) const SEATS: usize = 2;
pub(crate) const SIZE: Size = Size {
    half: 0.6875,
    height: 0.5625,
};

/// The entities, in the order of the items.
const KINDS: [i32; 11] = [
    ENTITY_OAK_BOAT,
    ENTITY_SPRUCE_BOAT,
    ENTITY_BIRCH_BOAT,
    ENTITY_JUNGLE_BOAT,
    ENTITY_ACACIA_BOAT,
    ENTITY_CHERRY_BOAT,
    ENTITY_DARK_OAK_BOAT,
    ENTITY_PALE_OAK_BOAT,
    ENTITY_MANGROVE_BOAT,
    ENTITY_POPLAR_BOAT,
    ENTITY_BAMBOO_RAFT,
];
const RAFT: u8 = 10;

/// The items have a boat with a chest between any two of them.
const _: () = {
    let items = [
        OAK_BOAT,
        SPRUCE_BOAT,
        BIRCH_BOAT,
        JUNGLE_BOAT,
        ACACIA_BOAT,
        CHERRY_BOAT,
        DARK_OAK_BOAT,
        PALE_OAK_BOAT,
        MANGROVE_BOAT,
        POPLAR_BOAT,
        BAMBOO_RAFT,
    ];
    let mut kind = 0;
    while kind < KINDS.len() {
        assert!(items[kind] == item_of(kind as u8));
        kind += 1;
    }
};

const fn item_of(kind: u8) -> u16 {
    OAK_BOAT + 2 * kind as u16
}

/// The kind of boat that an item is.
pub(crate) fn kind_of(item: u16) -> Option<u8> {
    (0..KINDS.len() as u8).find(|&kind| item_of(kind) == item)
}

/// Where a player sits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seat {
    /// The number of the boat or the horse.
    pub id: u16,
    /// Whether someone was there before, who steers.
    is_second: bool,
}

impl Seat {
    /// A seat where nobody has been before.
    pub(crate) fn on(id: u16) -> Self {
        Self {
            id,
            is_second: false,
        }
    }
}

/// The places of the players in a boat or on a horse. The first one steers.
pub(crate) fn crew(players: &[Option<Player>; MAX_PLAYERS], id: u16) -> [Option<usize>; SEATS] {
    let mut crew = [None; SEATS];
    let mut count = 0;
    for is_second in [false, true] {
        let seat = Some(Seat { id, is_second });
        for (slot, player) in players.iter().enumerate() {
            let player = player.as_ref().filter(|player| player.death.is_none());
            if player.is_some_and(|player| player.seat == seat) && count < SEATS {
                crew[count] = Some(slot);
                count += 1;
            }
        }
    }
    crew
}

#[derive(Clone, Copy, Debug)]
pub struct Boat {
    _mark: Mark,
    /// The number of the entity.
    pub id: u16,
    kind: u8,
    /// Counts up when the clients have to know where it is now.
    pub revision: u8,
    /// Counts the blows.
    blows: u8,
    /// How much it was hit lately. It breaks if that is too much.
    pub(crate) damage: u8,
    paddles: [bool; 2],
    pub spot: Spot,
    /// Blocks per tick, if nobody steers.
    speed: [f32; 3],
    pub yaw: Turn,
    on_ground: bool,
    in_water: bool,
    /// For how many ticks it has been under water with someone in it.
    sunk: u8,
    /// For how many ticks it has not moved on its own.
    still: u8,
    /// Whether it has moved since the clients were told.
    has_moved: bool,
    is_stored: bool,
}

/// Numbers that are stored about each one.
const PARTS: usize = 8;
/// A boat rests after not moving for this long, until something around it changes.
const STILL: u8 = 20;
/// Players have to leave a boat that has been under water for this long.
const SUNK: u8 = 60;

impl Boat {
    fn new(id: u16, kind: u8, spot: Spot, yaw: Turn) -> Self {
        Self {
            _mark: Mark::Used,
            id,
            kind,
            revision: 0,
            blows: 0,
            damage: 0,
            paddles: [false; 2],
            spot,
            speed: [0.0; 3],
            yaw,
            on_ground: false,
            in_water: false,
            sunk: 0,
            still: 0,
            has_moved: false,
            is_stored: false,
        }
    }

    pub(crate) fn entity(&self) -> i32 {
        KINDS[usize::from(self.kind)]
    }

    pub fn item(&self) -> u16 {
        item_of(self.kind)
    }

    /// Everything that can be seen of it, except for the place: the paddles in the lowest two bits,
    /// and above them the number of blows.
    pub(crate) fn looks(&self) -> u8 {
        self.blows << 2 | u8::from(self.paddles[1]) << 1 | u8::from(self.paddles[0])
    }

    /// Where someone's feet are who sits in it.
    fn seat(&self, number: usize, is_alone: bool) -> [f64; 3] {
        /// How far the feet of a player are below the seat.
        const FEET: f32 = 0.6;
        let ahead = match (is_alone, number) {
            (true, _) => 0.0,
            (_, 0) => 0.2,
            _ => -0.6,
        };
        let height = if self.kind == RAFT { 0.5 } else { 0.1875 };
        let mut spot = self.spot;
        spot.rise(height - FEET);
        spot.shift(self.yaw.way().map(|way| way * ahead));
        spot.exact()
    }

    fn rests(&self) -> bool {
        self.still >= STILL
    }

    /// Moves a boat without anyone in it for one tick. Returns false if lava destroys it.
    fn go<F: Flash>(&mut self, world: &mut World<F>) -> bool {
        const GRAVITY: f32 = 0.04;
        const PULL: f32 = 0.014;
        const FASTEST: f32 = 3.0;
        /// The part of it that is under water when it floats.
        const DRAUGHT: f32 = 0.65;
        let mut motion = Motion::new(self.spot);
        (motion.speed, motion.on_ground) = (self.speed, self.on_ground);
        let fluid = motion.fluid(world);
        if motion.in_lava {
            return false;
        }
        let was_in_air = !self.on_ground && !self.in_water;
        self.in_water = fluid.is_some();
        let speed = &mut motion.speed;
        let slower = match &fluid {
            Some(fluid) => {
                if was_in_air {
                    // It doesn't dive, no matter how fast it falls.
                    const DEPTH: f32 = 0.4615;
                    motion.spot.rise(depth_of(world, &motion.spot) - DEPTH);
                    (motion.depth, speed[1]) = (DEPTH, GRAVITY);
                }
                let is_under = motion.depth > SIZE.height;
                let lift = if is_under {
                    0.01
                } else {
                    motion.depth / SIZE.height
                };
                speed[1] = (speed[1] - GRAVITY + lift * GRAVITY / DRAUGHT) * 0.75;
                for axis in [0, 2] {
                    speed[axis] += fluid.pull[axis] * PULL;
                }
                if is_under { 0.45 } else { 0.9 }
            }
            None => {
                speed[1] = (speed[1] - GRAVITY).max(-FASTEST);
                if self.on_ground { 0.6 } else { 0.9 }
            }
        };
        speed[0] *= slower;
        speed[2] *= slower;
        motion.travel(world, SIZE, false);
        const LEAST: f32 = 0.0005;
        let is_still = (self.spot.to(&motion.spot).iter()).all(|way| way.abs() < LEAST);
        (self.speed, self.on_ground) = (motion.speed, motion.on_ground);
        self.still = if is_still { self.still + 1 } else { 0 };
        if !is_still {
            self.spot = motion.spot;
            self.has_moved = true;
            self.is_stored = false;
        }
        true
    }

    /// Whether the water stands higher than the boat.
    fn is_under_water<F: Flash>(&self, world: &mut World<F>) -> bool {
        let mut top = self.spot;
        top.rise(SIZE.height);
        world.footing(top.cell).is_wet()
            && current(world, top.cell).is_some_and(|water| water.height > top.part[1])
    }

    fn numbers(&self) -> [u16; PARTS] {
        let [_, x, x_high, z, z_high, y] = entry_for(self.spot.cell);
        let part = |i: usize| (self.spot.part[i] * 32.0) as u16 & 31;
        [
            u16::from(self.kind) + 1,
            x,
            x_high,
            z,
            z_high,
            y,
            part(1) << 10 | part(2) << 5 | part(0),
            self.yaw.byte().into(),
        ]
    }

    /// The boat that some stored numbers stand for.
    fn from_numbers(id: u16, numbers: &[u16; PARTS]) -> Option<Self> {
        let &[kind, x, x_high, z, z_high, y, parts, yaw] = numbers;
        let cell = position(&[kind, x, x_high, z, z_high, y])?;
        let kind = u8::try_from(kind - 1).ok()?;
        if usize::from(kind) >= KINDS.len() {
            return None;
        }
        let part = |shift: u32| f32::from(parts >> shift & 31) / 32.0;
        let part = [part(0), part(10), part(5)];
        let yaw = Turn(yaw << 8);
        Some(Self {
            _mark: Mark::Used,
            still: STILL,
            is_stored: true,
            ..Self::new(id, kind, Spot { cell, part }, yaw)
        })
    }
}

/// How far a place in the water is below the surface.
fn depth_of<F: Flash>(world: &mut World<F>, spot: &Spot) -> f32 {
    const MOST: i32 = 8;
    let mut top = spot.cell;
    while top.y < spot.cell.y + MOST && world.footing(top.next(Direction::Up)).is_wet() {
        top = top.next(Direction::Up);
    }
    let height = current(world, top).map_or(0.0, |water| water.height);
    (top.y - spot.cell.y) as f32 + height - spot.part[1]
}

/// All the boats in the world.
pub struct Boats {
    list: [Option<Boat>; MAX_BOATS],
    /// Whether one is new or gone, which has to be stored soon.
    is_new: bool,
}

impl Default for Boats {
    fn default() -> Self {
        Self::new()
    }
}

impl Boats {
    pub const fn new() -> Self {
        Self {
            list: [None; _],
            is_new: false,
        }
    }

    pub fn list(&self) -> &[Option<Boat>; MAX_BOATS] {
        &self.list
    }

    pub(crate) fn restore<F: Flash>(&mut self, edits: &mut Edits<F>) -> Result<(), Failed> {
        let mut numbers = [0; MAX_BOATS * PARTS];
        edits.load_numbers(kept::BOATS, &mut numbers)?;
        let entries = numbers.as_chunks::<PARTS>().0;
        for (i, (place, numbers)) in self.list.iter_mut().zip(entries).enumerate() {
            *place = Boat::from_numbers(i as u16 + 1, numbers);
        }
        Ok(())
    }

    /// Stores boats that are new or gone, or have come to rest somewhere else. Boats that still
    /// move only count if `all` is true, because that would be too many changes.
    #[inline(never)]
    pub(crate) fn store<F: Flash>(
        &mut self,
        edits: &mut Edits<F>,
        all: bool,
    ) -> Result<(), Failed> {
        let mut boats = self.list.iter().flatten();
        if !self.is_new && !boats.any(|boat| !boat.is_stored && (all || boat.rests())) {
            return Ok(());
        }
        let mut numbers = [0; MAX_BOATS * PARTS];
        for (boat, numbers) in self.list.iter().zip(numbers.as_chunks_mut::<PARTS>().0) {
            if let Some(boat) = boat {
                *numbers = boat.numbers();
            }
        }
        edits.store_numbers(kept::BOATS, 0, &numbers)?;
        self.is_new = false;
        for boat in self.list.iter_mut().flatten() {
            boat.is_stored = true;
        }
        Ok(())
    }

    pub(crate) fn place_of(&self, id: u16) -> Option<usize> {
        let is_it = |boat: &Option<Boat>| boat.as_ref().is_some_and(|boat| boat.id == id);
        self.list.iter().position(is_it)
    }

    /// Lets boats move again next to a box in which blocks have changed.
    pub(crate) fn wake_around(&mut self, corner: Pos, size: [i32; 3]) {
        let is_near = |c: i32, first: i32, size: i32| (first - 2..first + size + 2).contains(&c);
        for boat in self.list.iter_mut().flatten() {
            let cell = boat.spot.cell;
            if is_near(cell.x, corner.x, size[0])
                && is_near(cell.y, corner.y, size[1])
                && is_near(cell.z, corner.z, size[2])
            {
                boat.still = 0;
            }
        }
    }

    /// Whether something of a size would be in the way of a boat.
    fn is_in_the_way(&self, spot: &Spot, size: Size) -> bool {
        self.list.iter().flatten().any(|boat| {
            let [x, y, z] = spot.to(&boat.spot);
            x.abs().max(z.abs()) < SIZE.half + size.half && y < size.height && -y < SIZE.height
        })
    }

    /// Whether there is a boat where a block would be.
    pub(crate) fn fills(&self, at: Pos) -> bool {
        const BLOCK: Size = Size {
            half: 0.5,
            height: 1.0,
        };
        self.is_in_the_way(&Spot::on(at), BLOCK)
    }
}

impl<F: Flash> Game<'_, F> {
    /// Puts a boat where a player looks.
    #[inline(never)]
    pub(crate) fn launch(&mut self, slot: usize, hand: usize, kind: u8) {
        let stops = |state| is_wet(state) || Footing::of(state).height() > 0;
        let (Some(cell), Some(player)) = (self.look_for(slot, stops), &self.players[slot]) else {
            return;
        };
        let (from, yaw) = (Spot::new(player.eyes()), Turn::degrees(player.yaw));
        let way = view::direction(player.yaw, player.pitch);
        let survival = player.mode == Mode::Survival;
        let top = match current(&mut self.world, cell) {
            Some(water) => water.height.min(1.0),
            None => f32::from(self.world.footing(cell).height()) / 16.0,
        };
        // It only stands on something, but not beside or below it.
        let height = (cell.y - from.cell.y) as f32 + top - from.part[1];
        if height >= 0.0 || way[1] >= 0.0 {
            return;
        }
        let long = height / way[1];
        let mut spot = from;
        spot.shift([way[0] * long, way[2] * long]);
        if (spot.cell.x, spot.cell.z) != (cell.x, cell.z) {
            return;
        }
        (spot.cell.y, spot.part[1]) = (cell.y, 0.0);
        spot.rise(top);
        let has_space = Motion::new(spot).has_space(&mut self.world, SIZE);
        if !has_space || self.boats.is_in_the_way(&spot, SIZE) {
            return;
        }
        let Some(place) = self.boats.list.iter().position(Option::is_none) else {
            if let Some(player) = &mut self.players[slot] {
                player.hint = Some("There are too many boats already");
            }
            return;
        };
        let id = self.new_id() as u16;
        self.boats.list[place] = Some(Boat::new(id, kind, spot, yaw));
        self.boats.is_new = true;
        if survival {
            self.with_inventory(slot, |i, thrown| i.use_up(hand, Stack::default(), thrown));
        }
    }

    /// Finds a boat by the number of the entity, if a player is close enough.
    pub(crate) fn boat_within_reach(&self, slot: usize, id: i32) -> Option<usize> {
        let place = self.boats.place_of(u16::try_from(id).ok()?)?;
        let spot = self.boats.list[place]?.spot;
        self.is_within_reach(slot, spot, SIZE).then_some(place)
    }

    /// Lets a player get into a boat.
    pub(crate) fn board(&mut self, slot: usize, place: usize) {
        let Some(boat) = &self.boats.list[place] else {
            return;
        };
        let (id, crew) = (boat.id, crew(self.players, boat.id));
        let is_free = crew.contains(&None) && !crew.contains(&Some(slot)) && boat.sunk < SUNK;
        let Some(player) = &mut self.players[slot] else {
            return;
        };
        if player.sneaking || !is_free {
            return;
        }
        player.seat = Some(Seat {
            id,
            is_second: crew[0].is_some(),
        });
        if let Some(player) = crew[0].and_then(|first| self.players[first].as_mut()) {
            player.seat = Some(Seat::on(id));
        }
        self.sit(place);
    }

    /// Moves everyone in a boat to their seats.
    fn sit(&mut self, place: usize) {
        let Some(boat) = &self.boats.list[place] else {
            return;
        };
        let crew = crew(self.players, boat.id);
        let is_alone = crew.contains(&None);
        for (number, slot) in crew.into_iter().enumerate() {
            if let Some(player) = slot.and_then(|slot| self.players[slot].as_mut()) {
                let from = core::mem::replace(&mut player.at, boat.seat(number, is_alone));
                let way = [0, 1, 2].map(|i| (player.at[i] - from[i]) as f32);
                player.stance.moved = Some((way, self.ticks));
                player.body.peak = player.at[1];
            }
        }
    }

    /// The place of the boat that a player steers.
    fn steered_by(&self, slot: usize) -> Option<usize> {
        let boat = self.players[slot].as_ref()?.seat?.id;
        let is_first = crew(self.players, boat)[0] == Some(slot);
        self.boats.place_of(boat).filter(|_| is_first)
    }

    /// Notes where a player steers their boat.
    pub(crate) fn steer(&mut self, slot: usize, at: [f64; 3], yaw: f32) {
        let Some(place) = self.steered_by(slot) else {
            return;
        };
        let Some(boat) = &mut self.boats.list[place] else {
            return;
        };
        let (spot, yaw) = (Spot::new(at), Turn::degrees(yaw));
        if (spot, yaw) != (boat.spot, boat.yaw) {
            (boat.spot, boat.yaw) = (spot, yaw);
            (boat.has_moved, boat.is_stored) = (true, false);
            self.sit(place);
        }
    }

    /// Notes which paddles a player moves.
    pub(crate) fn paddle(&mut self, slot: usize, paddles: [bool; 2]) {
        let place = self.steered_by(slot);
        if let Some(boat) = place.and_then(|place| self.boats.list[place].as_mut()) {
            boat.paddles = paddles;
        }
    }

    /// Lets a player get out of a boat or off a horse, if they are on one.
    #[inline(never)]
    pub(crate) fn get_off(&mut self, slot: usize) {
        let Some(player) = &mut self.players[slot] else {
            return;
        };
        let Some(seat) = player.seat.take() else {
            return;
        };
        let (mut at, yaw) = (player.at, player.yaw);
        if let Some(beside) = self.beside_horse(seat.id) {
            at = beside;
        } else if let Some(place) = self.boats.place_of(seat.id)
            && let Some(boat) = &mut self.boats.list[place]
        {
            boat.still = 0;
            let spot = boat.spot;
            at = self.beside_boat(&spot, yaw);
            self.sit(place);
        }
        if let Some(player) = &mut self.players[slot] {
            player.put_at(at);
            // They have to press the key again for that.
            player.sneaking = false;
        }
    }

    /// Where someone stands who gets out of a boat: in the direction in which they look if there is
    /// ground, or else on top of it.
    fn beside_boat(&mut self, boat: &Spot, yaw: f32) -> [f64; 3] {
        const AWAY: f32 = 1.2723;
        let mut top = *boat;
        top.rise(SIZE.height);
        let mut beside = top;
        let way = Turn::degrees(yaw).way();
        let longer = way[0].abs().max(way[1].abs());
        beside.shift(way.map(|way| way / longer * AWAY));
        let below = beside.cell.next(Direction::Down);
        if !self.world.footing(below).is_wet() {
            let [x, _, z] = beside.exact();
            for at in [beside.cell, below] {
                if let Some(at) = self.stand_at(at, [x, z], false) {
                    return at;
                }
            }
        }
        top.exact()
    }

    /// Lets something hit a boat, which breaks it after a while.
    pub(crate) fn hit_boat(&mut self, place: usize, amount: f32, is_creative: bool) {
        const STRENGTH: u8 = 40;
        let Some(boat) = &mut self.boats.list[place] else {
            return;
        };
        boat.damage = boat.damage.saturating_add((amount * 10.0) as u8);
        boat.blows = boat.blows.wrapping_add(1);
        if is_creative || boat.damage > STRENGTH {
            self.remove_boat(place, !is_creative);
        }
    }

    fn remove_boat(&mut self, place: usize, drops: bool) {
        let Some(boat) = self.boats.list[place] else {
            return;
        };
        let bottom = boat.spot.exact()[1];
        for slot in crew(self.players, boat.id).into_iter().flatten() {
            if let Some(player) = &mut self.players[slot] {
                let [x, y, z] = player.at;
                player.seat = None;
                player.put_at([x, y.max(bottom), z]);
            }
        }
        self.boats.list[place] = None;
        self.boats.is_new = true;
        if drops {
            self.toss(&boat.spot, Stack::new(boat.item().into(), 1));
        }
    }

    /// Lets one tick pass for all boats.
    #[inline(never)]
    pub(crate) fn move_boats(&mut self) {
        /// Clients move them smoothly in between.
        const SHOWN: u32 = 3;
        const STROKE: u32 = 16;
        for place in 0..MAX_BOATS {
            let Some(boat) = &mut self.boats.list[place] else {
                continue;
            };
            boat.damage = boat.damage.saturating_sub(1);
            if boat.has_moved && self.ticks.is_multiple_of(SHOWN) {
                boat.has_moved = false;
                boat.revision = boat.revision.wrapping_add(1);
            }
            let crew = crew(self.players, boat.id);
            if crew[0].is_none() {
                (boat.paddles, boat.sunk) = ([false; 2], 0);
                if !boat.rests() {
                    self.let_float(place);
                }
                continue;
            }
            let is_under = boat.is_under_water(&mut self.world);
            boat.sunk = if is_under { boat.sunk + 1 } else { 0 };
            if boat.sunk >= SUNK {
                for slot in crew.into_iter().flatten() {
                    self.get_off(slot);
                }
            } else if boat.paddles != [false; 2] && self.ticks.is_multiple_of(STROKE) {
                let sound = match self.world.footing(boat.spot.cell).is_wet() {
                    true => SOUND_BOAT_PADDLE_WATER,
                    false => SOUND_BOAT_PADDLE_LAND,
                };
                let at = boat.spot.exact();
                let pitch = 0.8 + self.random.up_to(0.4);
                self.play(sound, NEUTRAL, at, 1.0, pitch);
            }
        }
    }

    /// Moves a boat without anyone in it, if someone is near enough to see it.
    fn let_float(&mut self, place: usize) {
        const DEPTHS: i32 = 64;
        let chunks = self.chunks_of_players();
        let Some(boat) = &mut self.boats.list[place] else {
            return;
        };
        let cell = boat.spot.cell;
        if !is_near(&chunks, (cell.x >> 4, cell.z >> 4)) {
            return;
        }
        if cell.y < MIN_Y - DEPTHS || !boat.go(&mut self.world) {
            self.remove_boat(place, false);
        }
    }
}

/// Where a player is stored who sits in a boat, so that they are not in the ground afterwards.
pub(crate) fn above_seat([x, y, z]: [f64; 3]) -> [f64; 3] {
    const DEPTH: f64 = 0.4125;
    [x, y + DEPTH, z]
}
