//! What all players share: the world, who is there, and the news everyone gets.

use crate::{
    beds::{self, Home, Sleep, Sleepers},
    blasts::Blast,
    blocks::{
        self, Block, Blocks, Changes, Click, Direction, Draft, Pos, Property, flags, is_climbable,
        is_replaceable, is_sign, is_wet,
    },
    boats::{self, Boats, Seat},
    body::{Body, CHECK, Cause, MAX_AIR, Posture, pos},
    book::Recipe,
    bows::next_arrow,
    bytes::{Put, Writer},
    campfires::Campfires,
    charms::Charms,
    clock::{Clock, Rule},
    containers::{Containers, Kind, MAX_FURNACES, Opened, contents, ender_chest},
    difficulty::Difficulty,
    edits::{Chunk, Edits, Failed, Flash},
    effects::Effects,
    experience::{Experience, Orbs},
    falling::{self, Falling, FallingBlocks, MAX_FALLING, Step},
    feats::Done,
    fighting::{Death, LONGEST_LOADING, Stance},
    fire::{EXTINGUISHED, Fires},
    fishing::Line,
    flowing::{Area, Flow},
    generated::feats::HUSBANDRY_ROOT,
    generated::ids::{
        block::{AIR, DEEPSLATE, HAY_BLOCK, HONEY_BLOCK, ICE, SLIME_BLOCK, STONE, WATER},
        effect::{JUMP_BOOST, LEVITATION, SLOW_FALLING},
        item::{
            BOW, BUCKET, CROSSBOW, FISHING_ROD, FROGSPAWN, GLASS_BOTTLE, GOAT_HORN, LEAD, LILY_PAD,
            TRIDENT,
        },
        packet::play::clientbound,
        registry::{SOUND_GENERIC_BURN, SOUND_STONECUTTER_TAKE_RESULT},
    },
    goats::TOOTS,
    growing::{Growth, is_near},
    holders::{Songs, when_broken},
    hoppers::{Hoppers, is_hopper},
    inventory::{self, ARMOUR, Inventory, OTHER_HAND, RESULT, Stack, Thrown, Window},
    items::{Item, special::BLOCKS},
    later::{Later, Places},
    leads::End,
    leaves::holds_leaves,
    loose::{BATCHES, Loose, Pile},
    mark::WideMark,
    mining::{self, Breaker, Random},
    mobs::{MAX_ANIMALS, Mobs},
    ornaments::{LAST_ID, Ornaments},
    places::{self, Condition, Place},
    shots::Shots,
    spears::{Recent, Spear},
    terrain::Terrain,
    view,
    walking::{Ground, Spot},
    weather::Bolt,
    world::World,
};

pub const MAX_PLAYERS: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Survival,
    Creative,
}

impl Mode {
    pub fn number(self) -> i32 {
        self as i32
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Survival => "survival",
            Self::Creative => "creative",
        }
    }
}

/// A block that a player is breaking.
struct Digging {
    at: Pos,
    state: u16,
    /// From 0 to 1.
    progress: f32,
    /// How far the others see that it is broken.
    stage: u8,
    /// The client is done already, and waits.
    finished: bool,
}

/// An item that a player uses for a while, such as food, a shield or a spear.
pub(crate) struct Using {
    pub hand: usize,
    pub item: u16,
    /// The tick in which it began.
    pub since: u32,
    /// Whom it has touched, if it is a spear.
    pub recent: Recent,
}

pub struct Player {
    _mark: WideMark,
    /// The number of the player's entity.
    pub id: i32,
    pub uuid: [u8; 16],
    pub name: Name,
    /// The middle of the player's feet.
    pub at: [f64; 3],
    /// In degrees.
    pub yaw: f32,
    pub pitch: f32,
    pub sneaking: bool,
    pub sprinting: bool,
    pub flying: bool,
    pub mode: Mode,
    pub body: Body,
    pub inventory: Inventory,
    pub experience: Experience,
    pub effects: Effects,
    pub charms: Charms,
    /// Ticks until the player can take the next orb.
    pub(crate) orb_pause: u8,
    /// The tick in which the last sound was played for reaching a level.
    pub(crate) fanfare: u32,
    pub death: Option<Death>,
    /// Something to say to this player only.
    pub hint: Option<&'static str>,
    /// Why the player can't sleep now, if they don't know yet: the end of the name of a text that
    /// the client has.
    pub notice: Option<&'static str>,
    /// The player's bed, if they are in it.
    pub sleeping: Option<Sleep>,
    pub home: Option<Home>,
    /// Whether the player has to be told that this is their home now, or that it is gone.
    pub has_new_home: bool,
    pub has_lost_home: bool,
    /// The player's seat, if they are in a boat or on a horse.
    pub seat: Option<Seat>,
    /// Whether the client doesn't know yet that the server has moved its player.
    pub has_moved: bool,
    /// Whether the player also looks to another side now.
    pub has_turned: bool,
    /// Whether the client has to be told that it finished eating.
    pub has_eaten: bool,
    /// Whether the player died a moment ago, so that others don't see them any more.
    pub gone: bool,
    /// Counts up when the player comes back.
    pub life: u8,
    /// The block that is open, and whether the client doesn't know that yet.
    pub opened: Option<Opened>,
    /// The horse whose saddle and armour the player sees in a window.
    pub grooms: Option<u16>,
    /// What the player had open, until it is stored.
    closed: Option<Opened>,
    /// The anvil that the player has just worn out.
    dents: Option<Pos>,
    pub has_new_window: bool,
    /// The sign that the player may write on, and whether it is about its front.
    pub(crate) writing: Option<(Pos, bool)>,
    /// Whether the client has to be told to open the sign.
    pub has_new_sign: bool,
    /// Whether the player has just emptied a bucket into the world.
    pub has_poured: bool,
    digging: Option<Digging>,
    pub(crate) using: Option<Using>,
    /// For how many more ticks the player spins with a trident.
    pub(crate) spin: u8,
    /// What the player has thrown into the water to catch fish, or just somewhere.
    pub line: Option<Line>,
    /// The item in the main hand, and the tick since when it can be used for a blow.
    weapon: (u16, u32),
    pub stance: Stance,
    /// Since when the client has been loading the world, if it isn't done.
    pub loading: Option<u32>,
    /// Until when nothing can hurt the player, if they have just joined.
    pub safe_until: Option<u32>,
    /// Decides what enchanting tables offer, or 0 if nothing does yet.
    pub(crate) seed: i32,
    /// The advancements that the player has made.
    pub feats: Done,
    /// Those that the others know of.
    pub(crate) praised: Done,
}

impl Player {
    /// Stores what the player should find again after coming back.
    fn save<F: Flash>(&self, edits: &mut Edits<F>) -> Result<(), Failed> {
        let is_in_boat = self.seat.is_some();
        let place = Place {
            at: if is_in_boat {
                boats::above_seat(self.at)
            } else {
                self.at
            },
            yaw: self.yaw,
            pitch: self.pitch,
            flying: self.flying,
        };
        let condition = Condition {
            mode: self.mode,
            health: self.body.health,
            food: self.body.food,
            saturation: self.body.saturation,
            home: self.home,
            experience: self.experience,
            effects: self.effects,
            gold: self.body.gold,
            feats: self.feats,
            seed: self.seed,
        };
        places::save(edits, &self.name, &place, &self.inventory, &condition)
    }

    /// Puts the player somewhere, without a fall. They don't sit on anything any more.
    pub(crate) fn put_at(&mut self, at: [f64; 3]) {
        self.at = at;
        self.seat = None;
        self.body.peak = at[1];
        self.has_moved = true;
    }

    pub fn look(&mut self, yaw: f32, pitch: f32) {
        if yaw.is_finite() && pitch.is_finite() {
            (self.yaw, self.pitch) = (yaw, pitch);
        }
    }

    /// What clients want to know about each entity, one bit each.
    pub fn flags(&self) -> u8 {
        let burns = self.body.fire > 0;
        u8::from(burns)
            | u8::from(self.sneaking) << 1
            | u8::from(self.sprinting) << 3
            | self.effects.flags()
    }

    /// Whether the player uses an item for a while, and with which hand, one bit each.
    pub fn use_flags(&self) -> u8 {
        let hand = self.using.as_ref().map(|using| using.hand);
        let uses = hand.map_or(0, |hand| 1 | u8::from(hand == OTHER_HAND) << 1);
        uses | u8::from(self.spins()) << 2
    }

    /// How hard the player can hit at the moment, from 0 to 1. It takes a while after each blow.
    pub(crate) fn strength(&self, ticks: u32) -> f32 {
        let item = Item::of(self.inventory.held().item);
        let ticks = ticks.wrapping_sub(self.weapon.1).min(1000) as f32;
        ((ticks + 0.5) * f32::from(item.pace) * self.haste() / 200.0).min(1.0)
    }

    /// Notes that the player has hit something, or just the air.
    pub(crate) fn has_swung(&mut self, ticks: u32) {
        self.weapon.1 = ticks;
    }

    pub(crate) fn is_falling(&self) -> bool {
        !self.body.on_ground && !self.flying && self.body.peak > self.at[1]
    }

    /// Whether the player bends down.
    pub(crate) fn crouches(&self) -> bool {
        self.sneaking && !self.flying && self.sleeping.is_none()
    }

    fn posture(&self) -> Posture {
        Posture {
            sneaking: self.sneaking,
            sprinting: self.sprinting && self.sleeping.is_none(),
            sleeping: self.sleeping.is_some(),
        }
    }

    pub fn eyes(&self) -> [f64; 3] {
        let height = if self.crouches() { 1.27 } else { 1.62 };
        [self.at[0], self.at[1] + height, self.at[2]]
    }

    /// Where items start that the player throws, and how fast they are.
    fn throw(&self) -> ([f64; 3], [f32; 3]) {
        const SPEED: f32 = 0.3;
        let [x, y, z] = view::direction(self.yaw, self.pitch).map(|c| c * SPEED);
        let [eyes_x, eyes_y, eyes_z] = self.eyes();
        ([eyes_x, eyes_y - 0.3, eyes_z], [x, y + 0.1, z])
    }

    /// How much of a block the player breaks in one tick.
    fn dig(&self, state: u16) -> f32 {
        let under_water = self.body.under_water && self.charms.aqua_affinity == 0;
        let item = self.inventory.held().item;
        let efficiency = self.charms.efficiency;
        let on_ground = self.body.on_ground;
        mining::progress(state, item, efficiency, under_water, on_ground) * self.dig_speed()
    }

    /// Whether the player is close enough to a block to change it.
    pub(crate) fn reaches(&self, at: Pos) -> bool {
        let eyes = self.eyes();
        let middle = [at.x, at.y, at.z].map(|c| f64::from(c) + 0.5);
        let distance = |i: usize| (eyes[i] - middle[i]) * (eyes[i] - middle[i]);
        distance(0) + distance(1) + distance(2) < 8.0 * 8.0
    }

    /// Whether a solid block at this place would touch the player.
    pub(crate) fn is_in(&self, at: Pos) -> bool {
        const HALF_WIDTH: f64 = 0.3;
        let height = if self.sleeping.is_some() { 0.2 } else { 1.8 };
        /// The last known position lags behind when someone jumps to put a block below.
        const JUMP: f64 = 0.3;
        let beside = |player: f64, block: i32| {
            let block = f64::from(block);
            player + HALF_WIDTH <= block || player - HALF_WIDTH >= block + 1.0
        };
        let (feet, bottom) = (self.at[1], f64::from(at.y));
        let clear = feet + JUMP >= bottom + 1.0 || feet + height <= bottom;
        !(beside(self.at[0], at.x) || beside(self.at[2], at.z) || clear)
    }
}

/// The largest parts of a game. They need a place of their own from the beginning, because the stack
/// of a small board has no space for them, not even for a moment.
pub struct Parts {
    players: [Option<Player>; MAX_PLAYERS],
    news: News,
    pile: Pile,
    orbs: Orbs,
    containers: Containers,
    flow: Flow,
    area: Area,
    ground: Ground,
    mobs: Mobs,
    shots: Shots,
    boats: Boats,
    ornaments: Ornaments,
    blast: Blast,
    campfires: Campfires,
    hoppers: Hoppers,
    fires: Fires,
    later: Later,
    songs: Songs,
}

impl Parts {
    pub const fn new() -> Self {
        Self {
            players: [const { None }; _],
            news: News::new(),
            pile: Pile::new(),
            orbs: Orbs::new(),
            containers: Containers::new(),
            flow: Flow::new(),
            area: Area::new(),
            ground: Ground::new(),
            mobs: Mobs::new(),
            shots: Shots::new(),
            boats: Boats::new(),
            ornaments: Ornaments::new(),
            blast: Blast::new(),
            campfires: Campfires::new(),
            hoppers: Hoppers::new(),
            fires: Fires::new(),
            later: Later::new(),
            songs: Songs::new(),
        }
    }
}

impl Default for Parts {
    fn default() -> Self {
        Self::new()
    }
}

pub struct Game<'a, F> {
    pub world: World<'a, F>,
    /// Where players appear: the block at their feet.
    pub spawn: (i32, i32, i32),
    pub players: &'a mut [Option<Player>; MAX_PLAYERS],
    pub news: &'a mut News,
    pub pile: &'a mut Pile,
    pub orbs: &'a mut Orbs,
    pub falling: FallingBlocks,
    pub mobs: &'a mut Mobs,
    pub shots: &'a mut Shots,
    pub boats: &'a mut Boats,
    pub ornaments: &'a mut Ornaments,
    pub(crate) blast: &'a mut Blast,
    pub clock: Clock,
    pub containers: &'a mut Containers,
    /// Counts steps of 50 ms.
    pub ticks: u32,
    /// When the next one is due.
    next_tick: Option<u64>,
    pub(crate) random: Random,
    pub(crate) growth: Growth,
    pub flow: &'a mut Flow,
    pub campfires: &'a mut Campfires,
    pub hoppers: &'a mut Hoppers,
    pub(crate) fires: &'a mut Fires,
    pub(crate) later: &'a mut Later,
    pub(crate) songs: &'a mut Songs,
    pub(crate) sleepers: Sleepers,
    pub(crate) bolt: Option<Bolt>,
    last_id: i32,
    /// How often [`Game::tidy_up`] was called.
    rounds: usize,
}

/// Rounds of tidying up until the place of the next player is stored.
const ROUNDS: usize = 16;

impl<'a, F: Flash> Game<'a, F> {
    /// The `parts` must be new.
    pub fn new(seed: u32, edits: Edits<'a, F>, parts: &'a mut Parts) -> Self {
        let Parts {
            players,
            news,
            pile,
            orbs,
            containers,
            flow,
            area,
            ground,
            mobs,
            shots,
            boats,
            ornaments,
            blast,
            campfires,
            hoppers,
            fires,
            later,
            songs,
        } = parts;
        // They are empty memory until now.
        area.forget();
        mobs.begin();
        let terrain = Terrain::new(seed);
        let mut world = World::new(terrain, edits, area, ground);
        let clock = Clock::load(&mut world.edits);
        // If that fails, the furnaces go on once someone opens them.
        let _ = containers.restore(&mut world);
        let _ = campfires.restore(&mut world);
        let _ = hoppers.restore(&mut world);
        let _ = boats.restore(&mut world.edits);
        let _ = pile.restore(&mut world.edits);
        Self {
            spawn: world.terrain.spawn(),
            world,
            players,
            news,
            pile,
            orbs,
            falling: FallingBlocks::new(),
            mobs,
            shots,
            boats,
            ornaments,
            blast,
            clock,
            containers,
            ticks: 0,
            next_tick: None,
            random: Random::new(seed),
            growth: Growth::new(),
            flow,
            campfires,
            hoppers,
            fires,
            later,
            songs,
            sleepers: Sleepers::default(),
            bolt: None,
            last_id: 0,
            rounds: 0,
        }
    }

    /// Lets chance take another way from now on. Tests need that to see more than one.
    pub fn shuffle(&mut self, seed: u32) {
        self.random = Random::new(seed.wrapping_mul(0x9E37_79B9));
    }

    pub fn online(&self) -> usize {
        self.players.iter().flatten().count()
    }

    /// Adds a player, and returns their place in `players`. `None` if the server is full.
    ///
    /// Someone with the same name loses their place, because that is most likely an old connection
    /// of the same person.
    pub fn join(&mut self, name: &Name, uuid: [u8; 16]) -> Option<usize> {
        let same = |p: &Option<Player>| p.as_ref().is_some_and(|p| p.name == *name);
        let slot = match self.players.iter().position(same) {
            Some(slot) => {
                self.leave(slot);
                slot
            }
            None => self.players.iter().position(Option::is_none)?,
        };
        let (place, inventory, condition) = places::load(&mut self.world.edits, name);
        let place = place.unwrap_or_else(|| {
            let (x, y, z) = self.free_spawn();
            Place {
                at: [f64::from(x) + 0.5, y.into(), f64::from(z) + 0.5],
                yaw: 0.0,
                pitch: 0.0,
                flying: false,
            }
        });
        let mut body = Body::new(place.at[1]);
        let mut mode = Mode::Creative;
        let mut home = None;
        let mut experience = Experience::default();
        let mut effects = Effects::default();
        let mut feats = 0;
        let mut seed = 0;
        if let Some(condition) = condition {
            mode = condition.mode;
            body.health = condition.health;
            body.food = condition.food;
            body.saturation = condition.saturation;
            body.gold = condition.gold;
            home = condition.home;
            experience = condition.experience;
            effects = condition.effects;
            feats = condition.feats;
            seed = condition.seed;
        }
        self.players[slot] = Some(Player {
            _mark: WideMark::Used,
            id: self.new_id(),
            uuid,
            name: *name,
            at: place.at,
            yaw: place.yaw,
            pitch: place.pitch,
            sneaking: false,
            sprinting: false,
            flying: place.flying && mode == Mode::Creative,
            mode,
            body,
            inventory,
            experience,
            effects,
            charms: Charms::default(),
            orb_pause: 0,
            line: None,
            fanfare: self.ticks,
            death: None,
            hint: None,
            notice: None,
            sleeping: None,
            home,
            has_new_home: false,
            has_lost_home: false,
            seat: None,
            has_moved: false,
            has_turned: false,
            has_eaten: false,
            gone: false,
            life: 0,
            opened: None,
            grooms: None,
            closed: None,
            dents: None,
            has_new_window: false,
            writing: None,
            has_new_sign: false,
            has_poured: false,
            digging: None,
            using: None,
            spin: 0,
            weapon: (0, 0),
            stance: Stance::default(),
            loading: Some(self.ticks),
            feats,
            praised: feats,
            seed,
            safe_until: Some(self.ticks.wrapping_add(LONGEST_LOADING)),
        });
        self.say(&[name.as_str(), " joined the game"]);
        Some(slot)
    }

    /// A number for a new entity that no other one has.
    pub(crate) fn new_id(&mut self) -> i32 {
        loop {
            self.last_id = self.last_id % LAST_ID + 1;
            let id = self.last_id;
            let players = self.players.iter().flatten().map(|player| player.id);
            let items = self.pile.items().iter().flatten().map(|item| item.id);
            let orbs = self.orbs.list().iter().flatten().map(|orb| orb.id.into());
            let blocks = self.falling.get().iter().flatten().map(|b| b.id.into());
            let mobs = self.mobs.list().iter().flatten().map(|mob| mob.id.into());
            let shots = self.shots.list().iter().flatten().map(|a| a.id.into());
            let boats = self.boats.list().iter().flatten().map(|b| b.id.into());
            let things = items.chain(orbs).chain(blocks).chain(boats);
            let mut used = players.chain(things).chain(mobs).chain(shots);
            if !used.any(|used| used == id) {
                return id;
            }
        }
    }

    /// The spawn point, or the first place above it that has not been built over.
    pub(crate) fn free_spawn(&mut self) -> (i32, i32, i32) {
        let (x, mut y, z) = self.spawn;
        let mut blocked = |y| Block::of(self.world.block(Pos { x, y, z })).has(flags::SOLID);
        while blocked(y) || blocked(y + 1) {
            y += 1;
        }
        (x, y, z)
    }

    /// Makes space for changes if there is hardly any. Call this every 100 ms.
    pub fn make_space(&mut self) -> Result<(), Failed> {
        match self.world.edits.is_short() {
            true => self.world.edits.tidy_up(),
            false => Ok(()),
        }
    }

    /// Does small tasks that can wait. Call this every 500 ms.
    pub fn tidy_up(&mut self) -> Result<(), Failed> {
        // That takes long, and so do explosions and water that flows. Explosions are over soon, but
        // water can flow for a long time.
        let explodes = !self.blast.is_over() || self.shots.has_tnt();
        if !explodes && (self.flow.is_idle() || self.rounds.is_multiple_of(4)) {
            self.world.edits.tidy_up()?;
        }
        // Players leave without a word when the power goes out, so they are stored now and then.
        self.rounds += 1;
        if self.rounds.is_multiple_of(ROUNDS) {
            return self.save(self.rounds / ROUNDS % MAX_PLAYERS);
        }
        const MINUTE: usize = 120;
        if self.rounds % MINUTE == 1 {
            self.clock.store(&mut self.world.edits)?;
        }
        const ALL_BOATS: usize = 64;
        let all = self.rounds % ALL_BOATS == 2;
        self.boats.store(&mut self.world.edits, all)?;
        const EVERY: usize = 4;
        let furnace = self.rounds / EVERY % MAX_FURNACES;
        if self.rounds % EVERY == 1 && !self.is_furnace_open(furnace) {
            self.containers
                .save_furnace(&mut self.world.edits, furnace)?;
        }
        if self.rounds % EVERY == 2 {
            let batch = self.rounds / EVERY % BATCHES;
            self.pile.store(&mut self.world.edits, batch)?;
        }
        if self.rounds % EVERY == 3 {
            self.store_next_mob()?;
        }
        Ok(())
    }

    /// Stores how a player is doing, and what they have open. Both at the same time, because items
    /// may have moved from one to the other.
    #[inline(never)]
    /// Stores everything right before a restart. All players leave.
    pub fn store_all(&mut self) {
        for slot in 0..MAX_PLAYERS {
            self.leave(slot);
        }
        // If something fails, the rest is still worth trying.
        let _ = self.clock.store(&mut self.world.edits);
        let _ = self.boats.store(&mut self.world.edits, true);
        self.pile.settle();
        for batch in 0..BATCHES {
            let _ = self.pile.store(&mut self.world.edits, batch);
        }
        for furnace in 0..MAX_FURNACES {
            let _ = (self.containers).save_furnace(&mut self.world.edits, furnace);
        }
        for _ in 0..MAX_ANIMALS {
            let _ = self.store_next_mob();
        }
    }

    pub(crate) fn save(&mut self, slot: usize) -> Result<(), Failed> {
        self.store_closed(slot)?;
        let Some(player) = &self.players[slot] else {
            return Ok(());
        };
        if let Some(opened) = &player.opened {
            self.containers.save(&mut self.world.edits, opened)?;
        }
        player.save(&mut self.world.edits)
    }

    pub fn leave(&mut self, slot: usize) {
        self.respawn(slot); // only if the player is dead
        self.stop_digging(slot);
        self.get_off(slot);
        // The next one who opens it reports it if something can't be stored.
        let _ = self.get_up(slot).and(self.close(slot));
        let _ = self.untie_all(End::Player(slot));
        if let Some(player) = &self.players[slot] {
            let name = player.name;
            // If that fails, the player starts at the spawn point again.
            let _ = player.save(&mut self.world.edits);
            self.players[slot] = None;
            self.say(&[name.as_str(), " left the game"]);
        }
    }

    /// Shows a message in everyone's chat.
    pub fn say(&mut self, parts: &[&str]) {
        self.news.publish(None, |p| chat_message(p, parts));
    }

    /// Does something with a player's inventory that may throw items on the ground.
    pub fn with_inventory(&mut self, slot: usize, act: impl FnOnce(&mut Inventory, Thrown)) {
        const DELAY: u8 = 40;
        let id = self.new_id();
        let Some(player) = &mut self.players[slot] else {
            return;
        };
        let (at, speed) = player.throw();
        let mut stacks = [Stack::default(); 10]; // the crafting grid and the mouse
        let mut count = 0;
        act(&mut player.inventory, &mut |stack| {
            if count < stacks.len() {
                stacks[count] = stack;
                count += 1;
            }
        });
        let mut id = Some(id);
        for &stack in &stacks[..count] {
            let id = id.take().unwrap_or_else(|| self.new_id());
            self.pile.add(Loose::new(id, stack, at, speed, DELAY));
        }
    }

    /// Lets time pass. All connections call this, and it does each step of 50 ms once.
    #[inline(never)]
    pub fn advance(&mut self, now: u64) -> Result<(), Failed> {
        const TICK_MS: u64 = 50;
        /// After a longer pause, the time in between is skipped.
        const MOST_MS: u64 = 500;
        /// If there is more to catch up with, everything else gets a turn in between.
        const AT_ONCE: usize = 2;
        let mut next = self
            .next_tick
            .unwrap_or(now)
            .max(now.saturating_sub(MOST_MS));
        let mut result = Ok(());
        for _ in 0..AT_ONCE {
            if next <= now {
                next += TICK_MS;
                result = result.and(self.tick());
            }
        }
        self.next_tick = Some(next);
        result
    }

    fn tick(&mut self) -> Result<(), Failed> {
        self.ticks = self.ticks.wrapping_add(1);
        self.clock.tick();
        const EVERY: u32 = 200;
        if self.ticks.is_multiple_of(EVERY) {
            self.tell_time();
        }
        let mut landed = Places::new();
        if let Some(at) = self.pile.tick(&mut self.world, &mut landed) {
            self.sizzle(&at);
        }
        while let Some(at) = landed.next() {
            self.load_plate(at, false);
        }
        self.move_orbs();
        self.move_boats();
        let mut result = self.go_on_raining();
        result = result.and(self.look_after_ornaments());
        for slot in 0..MAX_PLAYERS {
            result = result.and(self.store_closed(slot)).and(self.dent(slot));
        }
        result = result.and(self.sleep());
        result = result.and(self.let_fall()).and(self.burn());
        result = result.and(self.move_items());
        self.go_on_playing();
        result = result.and(self.cook()).and(self.go_on());
        result = result.and(self.go_on_burning());
        result = result.and(self.flow());
        if self.blast.is_over() {
            let settled = self.settle_leaves();
            result = result.and(settled).and(self.grow()); // plants make up for it later
        }
        // First the explosion that is going on. The next one hurts everyone in the same tick, and
        // only looks at the blocks in the one after that, because both take long.
        result = result.and(self.go_on_exploding());
        result = result.and(self.live_on()).and(self.ride());
        result = result.and(self.fly_shots());
        for slot in 0..MAX_PLAYERS {
            let Some(player) = &mut self.players[slot] else {
                continue;
            };
            if let Some(death) = &player.death {
                const VISIBLE: u32 = 20;
                player.gone = self.ticks.wrapping_sub(death.since) >= VISIBLE;
                continue;
            }
            if player.opened.is_some() {
                result = result.and(self.look_into(slot));
            }
            self.look_at_tack(slot);
            self.refresh_charms(slot);
            self.walk_on_souls(slot);
            self.walk_on_plates(slot);
            result = result.and(self.sting(slot)).and(self.whirl(slot));
            let Some(player) = &mut self.players[slot] else {
                continue;
            };
            let held = player.inventory.held().item;
            if player.weapon.0 != held {
                player.weapon = (held, self.ticks);
            }
            let news = &mut self.news;
            let Player { inventory, id, .. } = player;
            self.pile.collect(&Spot::new(player.at), |item| {
                let mut left = item.stack;
                inventory.add(&mut left);
                let taken = item.stack.count - left.count;
                if taken > 0 {
                    news.publish(None, |p| {
                        p.varint(clientbound::TAKE_ITEM_ENTITY);
                        p.varint(item.id);
                        p.varint(*id);
                        p.varint(taken.into());
                    });
                }
                left
            });
            let survival = player.mode == Mode::Survival;
            self.collect_arrows(slot);
            self.learn(slot);
            self.hear_armour(slot);
            self.go_on_using(slot);
            self.praise(slot);
            if let Some(using) = self.players[slot].as_ref().and_then(|p| p.using.as_ref())
                && let Some(spear) = Spear::of(using.item)
            {
                result = result.and(self.charge(slot, spear));
            }
            if survival {
                result = result.and(self.dig_on(slot));
                self.live(slot);
            }
        }
        result
    }

    fn tell_time(&mut self) {
        let clock = self.clock;
        self.news.publish(None, |p| clock.tell(p));
    }

    /// Moves on to a time of the day, in ticks since sunrise.
    pub fn set_time(&mut self, of_day: u32) -> Result<(), Failed> {
        self.clock.set(of_day);
        self.skip_time(0)
    }

    /// Lets this many ticks of the day pass at once.
    pub fn skip_time(&mut self, ticks: u32) -> Result<(), Failed> {
        self.clock.skip(ticks);
        self.tell_time();
        self.clock.store(&mut self.world.edits)
    }

    /// Decides how dangerous the world is.
    pub fn set_difficulty(&mut self, difficulty: Difficulty) -> Result<(), Failed> {
        self.clock.difficulty = difficulty;
        let clock = self.clock;
        self.news.publish(None, |p| clock.tell_difficulty(p));
        self.say(&[difficulty.meaning(), " now"]);
        self.clock.store(&mut self.world.edits)
    }

    /// Changes one of the world's rules.
    pub fn set_rule(&mut self, rule: Rule, is_on: bool) -> Result<(), Failed> {
        *self.clock.rule(rule) = is_on;
        self.say(&[rule.meaning(is_on)]);
        self.clock.store(&mut self.world.edits)
    }

    /// Opens a block that has a window.
    fn open(&mut self, slot: usize, at: Pos, kind: Kind) -> Result<(), Failed> {
        self.close(slot)?;
        let state = self.world.block(at);
        if kind == Kind::Hopper
            && !self.note_hopper(at)?
            && let Some(player) = &mut self.players[slot]
        {
            player.hint = Some("Too many hoppers are working already");
        }
        let halves = self.halves(at, state, kind);
        let is_covered = [Some(halves.0), halves.1].into_iter().flatten().any(|at| {
            let above = self.world.block(at.next(Direction::Up));
            kind.has_lid() && Block::of(above).has(flags::OPAQUE)
        });
        if is_covered {
            return Ok(());
        }
        let Some(player) = &mut self.players[slot] else {
            return Ok(());
        };
        let own = ender_chest(places::hash(&player.name));
        let edits = &mut self.world.edits;
        let Some(opened) = self.containers.open(edits, kind, halves, own)? else {
            player.hint = Some("Too many furnaces are burning already");
            return Ok(());
        };
        player.opened = Some(opened);
        player.has_new_window = true;
        player.inventory.window = opened.window();
        let inventory = &mut player.inventory;
        (self.containers).show(&opened, |slot, stack| inventory.set_shelf(slot, stack));
        self.move_lid(&opened, true);
        Ok(())
    }

    /// The block, or the two halves of a double chest. The right one holds the upper rows.
    #[inline(never)]
    pub(crate) fn halves(&mut self, at: Pos, state: u16, kind: Kind) -> (Pos, Option<Pos>) {
        let other = blocks::direction_of_other_half(state).map(|side| at.next(side));
        let other = other.filter(|&other| {
            let same = Block::of(state).is(Block::of(self.world.block(other)));
            kind == Kind::Chest && same
        });
        let is_right = Block::of(state).get(state, Property::Chest) == Some(2);
        match other {
            Some(other) if !is_right => (other, Some(at)),
            other => (at, other),
        }
    }

    /// Closes a player's window, and stores what was in it.
    pub fn close(&mut self, slot: usize) -> Result<(), Failed> {
        self.shut(slot);
        self.store_closed(slot)
    }

    /// Closes a player's window. What was in it is stored in the next tick, because that needs a
    /// lot of the stack, and this can happen deep inside of other work.
    pub(crate) fn shut(&mut self, slot: usize) {
        self.with_inventory(slot, |inventory, thrown| inventory.close(thrown));
        let Some(player) = &mut self.players[slot] else {
            return;
        };
        player.grooms = None;
        let Some(opened) = player.opened.take() else {
            return;
        };
        if opened.kind.is_table() {
            return;
        }
        self.move_lid(&opened, false);
        if let Some(player) = &mut self.players[slot] {
            player.closed = Some(opened);
        }
    }

    /// Stores what a player had open, and the player as well, because items may have moved from one
    /// to the other.
    #[inline(never)]
    fn store_closed(&mut self, slot: usize) -> Result<(), Failed> {
        let player = self.players[slot].as_mut();
        let Some(opened) = player.and_then(|player| player.closed.take()) else {
            return Ok(());
        };
        let edits = &mut self.world.edits;
        let others = self.players.iter().flatten();
        let others = others.flat_map(|player| player.opened.iter().chain(&player.closed));
        let result = self.containers.close(edits, &opened, others);
        match &self.players[slot] {
            Some(player) => result.and(player.save(edits)),
            None => result,
        }
    }

    fn is_furnace_open(&self, place: usize) -> bool {
        let mut opened = self.players.iter().flatten().filter_map(|p| p.opened);
        opened.any(|opened| opened.furnace() == Some(place))
    }

    /// Tells everyone that a chest was opened or closed by one more player.
    fn move_lid(&mut self, opened: &Opened, opens: bool) {
        for at in opened.blocks() {
            let state = self.world.block(at);
            let Some(sounds) = opened.kind.sounds(state) else {
                return;
            };
            let players = self.players.iter().flatten();
            let viewers = players
                .filter_map(|player| player.opened.as_ref())
                .filter(|other| other.kind == opened.kind && other.blocks().any(|b| b == at))
                .count();
            let is_first_or_last = viewers == usize::from(opens);
            let block = Block::of(state);
            if opened.kind.has_lid() {
                const VIEWERS: u8 = 1;
                self.block_event(at, state, [VIEWERS, viewers as u8]);
            } else if is_first_or_last {
                // Nobody has to remember this, so it is not stored.
                self.show(at, block.with(state, Property::Open, u8::from(!opens)));
            }
            // Only one half of a double chest makes a sound, but it comes from the middle.
            let is_left = block.get(state, Property::Chest) == Some(1);
            if !is_first_or_last || is_left {
                continue;
            }
            let half = blocks::direction_of_other_half(state).map_or((0, 0, 0), Direction::step);
            let sound = sounds[usize::from(!opens)];
            let pitch = 0.9 + self.random.up_to(0.1);
            let middle = [(at.x, half.0), (at.y, half.1), (at.z, half.2)]
                .map(|(c, half)| f64::from(c) + 0.5 + f64::from(half) * 0.5);
            self.news.publish(None, |p| {
                const VOLUME: f32 = 0.5;
                write_sound(p, sound, FROM_BLOCKS, middle, VOLUME, pitch);
            });
        }
    }

    /// Shows a player what others changed in the block that is open. Closes the window if the block
    /// is gone or too far away.
    #[inline(never)]
    fn look_into(&mut self, slot: usize) -> Result<(), Failed> {
        let Some(player) = &mut self.players[slot] else {
            return Ok(());
        };
        let Some(opened) = player.opened else {
            return Ok(());
        };
        let is_there = |at| Kind::of(self.world.block(at)) == Some(opened.kind);
        if !player.reaches(opened.at) || !opened.blocks().all(is_there) {
            return self.close(slot);
        }
        let inventory = &mut player.inventory;
        (self.containers).show(&opened, |slot, stack| inventory.set_shelf(slot, stack));
        Ok(())
    }

    /// Handles a click in the inventory or the window that is open.
    pub fn click_slot(
        &mut self,
        slot: usize,
        target: Option<usize>,
        click: inventory::Click,
    ) -> Result<(), Failed> {
        let grooms = |game: &Self| game.players[slot].as_ref().and_then(|p| p.grooms);
        let horse = grooms(self);
        self.look_at_tack(slot);
        if grooms(self) != horse {
            return Ok(()); // the window has closed
        }
        if let (Some(target), Some(player)) = (target, &self.players[slot])
            && player.inventory.window.place(target) == Some(RESULT)
        {
            self.settle_result(slot)?;
        }
        self.rearrange(slot, &mut |inventory, creative, thrown| {
            inventory.click(target, click, creative, thrown);
        });
        self.change_tack(slot)
    }

    /// Brings the ingredients of a recipe to where they belong, and as many as possible with `all`.
    /// Returns whether the player has them.
    pub fn lay_out(&mut self, slot: usize, recipe: &Recipe, all: bool) -> bool {
        let mut has_all = true;
        self.rearrange(slot, &mut |inventory, creative, thrown| {
            has_all = inventory.lay_out(recipe, all, creative, thrown);
        });
        has_all
    }

    /// Changes something in the window that is open, which others may see as well.
    fn rearrange(&mut self, slot: usize, act: &mut dyn FnMut(&mut Inventory, bool, Thrown)) {
        let Some(player) = &mut self.players[slot] else {
            return;
        };
        let (opened, creative) = (player.opened, player.mode == Mode::Creative);
        if let Some(opened) = &opened {
            let inventory = &mut player.inventory;
            (self.containers).show(opened, |slot, stack| inventory.set_shelf(slot, stack));
        }
        let level = player.experience.level;
        player.inventory.levels = if creative { u16::MAX } else { level };
        self.with_inventory(slot, |inventory, thrown| {
            act(inventory, creative, thrown);
        });
        self.update_table(slot);
        self.hear_work(slot);
        if let (Some(opened), Some(player)) = (&opened, &self.players[slot]) {
            let earned = (self.containers).update(opened, |slot| player.inventory.shelf(slot));
            if earned > 0 {
                self.award_part(player.at, earned);
            }
        }
    }

    /// Lets everyone hear it when a player took something out of a table. An anvil also wants its
    /// levels, and wears out.
    fn hear_work(&mut self, slot: usize) {
        const SMITHING_TABLE_USED: i32 = 1044;
        const GRINDSTONE_USED: i32 = 1042;
        const WEARS: u32 = 12; // percent
        let Some(player) = &mut self.players[slot] else {
            return;
        };
        let has_made = core::mem::take(&mut player.inventory.has_made);
        let Some(opened) = player.opened.filter(|_| has_made) else {
            return;
        };
        match opened.kind {
            Kind::Stonecutter => {
                self.sound(None, SOUND_STONECUTTER_TAKE_RESULT, opened.at, 1.0, 1.0);
            }
            Kind::SmithingTable => self.event(None, SMITHING_TABLE_USED, opened.at, 0),
            Kind::Grindstone => {
                let points = u32::from(core::mem::take(&mut player.inventory.paid)).div_ceil(2);
                if points > 0 {
                    let more = self.random.below(points);
                    let Pos { x, y, z } = opened.at;
                    let middle = [x, y, z].map(|c| f64::from(c) + 0.5);
                    self.award(middle, points + more);
                }
                self.event(None, GRINDSTONE_USED, opened.at, 0);
            }
            Kind::Anvil => {
                let paid = core::mem::take(&mut player.inventory.paid);
                let creative = player.mode == Mode::Creative;
                if !creative {
                    let level = &mut player.experience.level;
                    *level = level.saturating_sub(paid);
                }
                if !creative && self.random.below(100) < WEARS {
                    player.dents = Some(opened.at);
                } else {
                    self.event(None, ANVIL_USED, opened.at, 0);
                }
            }
            _ => {}
        }
    }

    /// Wears out an anvil that a player has just used.
    #[inline(never)]
    fn dent(&mut self, slot: usize) -> Result<(), Failed> {
        const ANVIL_BREAKS: i32 = 1029;
        let player = self.players[slot].as_mut();
        let Some(at) = player.and_then(|player| player.dents.take()) else {
            return Ok(());
        };
        let state = self.world.block(at);
        if !falling::is_anvil(state) {
            return Ok(());
        }
        let worn = falling::worn(state);
        let event = worn.map_or(ANVIL_BREAKS, |_| ANVIL_USED);
        self.event(None, event, at, 0);
        self.change(at, worn.unwrap_or(AIR))
    }

    /// Chooses what the open stonecutter makes, or what an enchanting table does.
    pub fn choose(&mut self, slot: usize, choice: usize) -> Result<(), Failed> {
        let Some(player) = &mut self.players[slot] else {
            return Ok(());
        };
        if player.inventory.window == Window::Enchanting {
            return self.enchant(slot, choice);
        }
        player.inventory.choose(choice);
        Ok(())
    }

    /// The chunks that players are in.
    pub(crate) fn chunks_of_players(&self) -> [Option<(i32, i32)>; MAX_PLAYERS] {
        let mut chunks = [None; MAX_PLAYERS];
        for (chunk, player) in chunks.iter_mut().zip(self.players.iter().flatten()) {
            let at = pos(player.at);
            *chunk = Some((at.x >> 4, at.z >> 4));
        }
        chunks
    }

    /// Lets one tick pass for all furnaces that are near enough to a player.
    #[inline(never)]
    fn burn(&mut self) -> Result<(), Failed> {
        let chunks = self.chunks_of_players();
        let is_near = |at: Pos| is_near(&chunks, (at.x >> 4, at.z >> 4));
        let mut result = Ok(());
        for place in 0..MAX_FURNACES {
            let Some(ticked) = self.containers.tick(place, is_near) else {
                continue;
            };
            if !ticked.left.is_empty() {
                self.drop_from(ticked.at, ticked.left);
            }
            let mut state = self.world.block(ticked.at);
            let before = state;
            if let Some(is_lit) = ticked.changed {
                state = Block::of(state).with(state, Property::Lit, u8::from(!is_lit));
                result = result.and((self.containers).note_fire(&mut self.world.edits, place));
            }
            if let Some(bottles) = ticked.bottles {
                state = Block::of(state).first + 7 - bottles;
            }
            if state != before {
                result = result.and(self.set(ticked.at, state));
            }
            if ticked.has_brewed {
                const BREWED: i32 = 1035;
                self.event(None, BREWED, ticked.at, 0);
            }
            if ticked.is_idle && !self.is_furnace_open(place) {
                let edits = &mut self.world.edits;
                result = result.and(self.containers.save_furnace(edits, place));
                self.containers.drop_furnace(place);
            }
        }
        result
    }

    /// Lets the contents of a block fall out that was removed.
    fn spill(&mut self, at: Pos, kind: Kind) -> Result<(), Failed> {
        for slot in 0..MAX_PLAYERS {
            let opened = self.players[slot].as_ref().and_then(|p| p.opened);
            if opened.is_some_and(|opened| opened.blocks().any(|block| block == at)) {
                self.shut(slot);
            }
        }
        let (stacks, earned) = (self.containers).clear(&mut self.world.edits, at, kind)?;
        if kind == Kind::Jukebox && !stacks[0].is_empty() {
            self.stop_song(at);
        }
        for stack in stacks {
            if !stack.is_empty() {
                self.drop_from(at, stack);
            }
        }
        if earned > 0 {
            let middle = [at.x, at.y, at.z].map(|c| f64::from(c) + 0.5);
            self.award_part(middle, earned);
        }
        Ok(())
    }

    /// Lets one tick pass for sand and the like.
    #[inline(never)]
    fn let_fall(&mut self) -> Result<(), Failed> {
        let mut result = Ok(());
        for place in 0..MAX_FALLING {
            let Some(mut block) = self.falling.get()[place] else {
                continue;
            };
            if block.id == 0 {
                let starts = block.is_due();
                self.falling.put(place, Some(block));
                if starts {
                    result = result.and(self.start_falling(place, block));
                }
                continue;
            }
            let step = block.fall(&mut self.world);
            let falls = matches!(step, Step::Falls);
            self.falling.put(place, falls.then_some(block));
            if matches!(step, Step::Lands | Step::Breaks) && falling::is_anvil(block.state) {
                match self.strike(&mut block) {
                    Ok(true) => {}
                    Ok(false) => continue,
                    Err(failed) => result = Err(failed),
                }
            }
            match step {
                Step::Lands => result = result.and(self.land(&block)),
                Step::Breaks => {
                    let item = blocks::item_for(block.state).unwrap_or(0);
                    self.drop_from(block.at, Stack::new(item, 1));
                }
                Step::Falls | Step::Gone => {}
            }
        }
        result
    }

    /// Finds out what changes. The draft needs a lot of the stack, so it is gone before the changes
    /// are made.
    #[inline(never)]
    pub(crate) fn plan(&mut self, act: impl FnOnce(&mut Draft<World<F>>)) -> Changes {
        let mut draft = Draft::new(&mut self.world);
        act(&mut draft);
        let mut changes = draft.finish();
        changes.vary_ages(&mut self.random);
        changes
    }

    /// Turns a block into an entity, if there is still nothing below it.
    #[inline(never)]
    fn start_falling(&mut self, place: usize, mut block: Falling) -> Result<(), Failed> {
        let at = block.at;
        let state = self.world.block(at);
        self.falling.put(place, None);
        if !falling::is_loose(state) || !self.has_nothing_below(at) {
            return Ok(());
        }
        block.start(self.new_id() as u16, state);
        self.falling.put(place, Some(block));
        let changes = self.plan(|draft| draft.remove(at));
        self.drop_all(&changes, Some(at), Breaker::NOBODY);
        self.apply(&changes)
    }

    #[inline(never)]
    fn land(&mut self, block: &Falling) -> Result<(), Failed> {
        let at = block.at;
        let changes = self.plan(|draft| draft.land(at, block.state));
        self.apply(&changes)?;
        let state = self.world.block(at);
        // The client shows this until it has drawn the changed part of the world.
        self.news.publish(None, |p| {
            p.varint(clientbound::ADD_TRANSIENT_BLOCK);
            p.i64(pack(at));
            p.varint(state.into());
        });
        Ok(())
    }

    /// Lets an anvil hit the ground and whoever is there. Returns whether something is left of it.
    fn strike(&mut self, anvil: &mut Falling) -> Result<bool, Failed> {
        const LANDS: i32 = 1031;
        const BREAKS: i32 = 1029;
        let at = anvil.at;
        let height = (anvil.from - at.y - 1).max(0); // the first block does no harm
        let mut event = LANDS;
        if height > 0 {
            let harm = (2 * height).min(40) as f32;
            for slot in 0..MAX_PLAYERS {
                if self.players[slot].as_ref().is_some_and(|p| p.is_in(at)) {
                    self.hurt(slot, Cause::Anvil, harm, None);
                }
            }
            self.hurt_mobs_in(at, harm, Cause::Anvil)?;
            let percent = 5 + 5 * height as u32;
            if self.random.below(100) < percent {
                match falling::worn(anvil.state) {
                    Some(state) => anvil.state = state,
                    None => event = BREAKS,
                }
            }
        }
        self.event(None, event, at, 0);
        Ok(event != BREAKS)
    }

    fn has_nothing_below(&mut self, at: Pos) -> bool {
        let below = at.next(Direction::Down);
        below.is_in_world() && is_replaceable(self.world.block(below))
    }

    /// Lets blocks around a change fall if they have nothing below them now.
    fn loosen(&mut self, changed: Pos) {
        self.listen(changed.next(Direction::Down));
        let mut has_scaffolding = false;
        let sides = Direction::ALL.into_iter().skip(1); // all but the one below
        for at in [changed]
            .into_iter()
            .chain(sides.map(|side| changed.next(side)))
        {
            self.listen(at);
            if self.has_to_fall(at) && !self.falling.add(at) {
                self.later.look_through((at.x >> 4, at.z >> 4));
            }
            has_scaffolding = has_scaffolding || self.is_loose_scaffolding(at);
        }
        if has_scaffolding {
            self.later.note_scaffolding(changed);
        }
    }

    pub(crate) fn has_to_fall(&mut self, at: Pos) -> bool {
        falling::is_loose(self.world.block(at)) && self.has_nothing_below(at)
    }

    /// Hunger, and everything around the player that hurts.
    #[inline(never)]
    fn live(&mut self, slot: usize) {
        let Some(player) = &mut self.players[slot] else {
            return;
        };
        player.body.guard = player.body.guard.saturating_sub(1);
        let effects = Self::feel_effects(player);
        let hunger = player.body.digest(self.clock.difficulty);
        if self.clock.difficulty.is_peaceful() {
            player.body.recover(self.ticks);
        }
        // Not everyone at the same time.
        let ticks = self.ticks.wrapping_add(3 * slot as u32);
        let posture = player.posture();
        if player.body.fire > 0 && ticks.is_multiple_of(CHECK) {
            const HEAD: f64 = 1.8;
            let [x, y, z] = player.at;
            let head = Spot::new([x, y + HEAD, z]).cell;
            // If that fails, the next one who changes something there reports it.
            let goes_out = self.rains_on(head).unwrap_or(false);
            if let Some(player) = &mut self.players[slot]
                && goes_out
            {
                player.body.fire = 0;
            }
        }
        let Some(player) = &mut self.players[slot] else {
            return;
        };
        let around = (player.body).check(ticks, &player.at, posture, &mut self.world);
        for (cause, amount) in [effects, hunger, around].into_iter().flatten() {
            self.hurt(slot, cause, amount, None);
        }
    }

    pub fn set_mode(&mut self, slot: usize, mode: Mode) {
        self.stop_digging(slot);
        let Some(player) = &mut self.players[slot] else {
            return;
        };
        if player.mode == mode || player.death.is_some() {
            return;
        }
        player.mode = mode;
        player.flying = false;
        player.using = None;
        player.body.peak = player.at[1];
        player.body.fire = 0;
        player.body.air = MAX_AIR;
        let (name, uuid) = (player.name, player.uuid);
        self.news.publish(None, |p| {
            const GAME_MODE: u8 = 0x04;
            p.varint(clientbound::PLAYER_INFO_UPDATE);
            p.u8(GAME_MODE);
            p.varint(1);
            p.put(&uuid);
            p.varint(mode.number());
        });
        self.say(&[name.as_str(), " is now in ", mode.name(), " mode"]);
    }

    /// Notes where a player is now, and whether they stand on something.
    pub fn move_to(
        &mut self,
        slot: usize,
        at: Option<[f64; 3]>,
        on_ground: bool,
    ) -> Result<(), Failed> {
        /// Players can fall this far without getting hurt.
        const SAFE: f64 = 3.0;
        let Some(player) = &mut self.players[slot] else {
            return Ok(());
        };
        if player.death.is_some() {
            return Ok(());
        }
        let from = player.at;
        player.at = at.unwrap_or(from);
        let way = [0, 1, 2].map(|i| (player.at[i] - from[i]) as f32);
        player.stance.moved = Some((way, self.ticks));
        let body = &mut player.body;
        let y = player.at[1];
        let safe = SAFE + f64::from(player.effects.level(JUMP_BOOST));
        let hovers = [SLOW_FALLING, LEVITATION].map(|kind| player.effects.has(kind));
        if hovers.contains(&true) {
            body.peak = y;
        }
        if player.flying {
            body.peak = y;
            body.on_ground = on_ground;
            return Ok(());
        }
        let survival = player.mode == Mode::Survival;
        if on_ground {
            player.stance.jumped = None;
        } else if body.on_ground && y > from[1] {
            player.stance.jumped = Some(self.ticks);
            if survival {
                body.exhaust(if player.sprinting { 0.2 } else { 0.05 });
            }
        }
        if survival && player.sprinting && on_ground {
            let way = [0, 2].map(|i| ((player.at[i] - from[i]) * 1000.0) as i32);
            let square = way
                .map(|c| c.unsigned_abs().min(30_000).pow(2))
                .iter()
                .sum::<u32>();
            body.exhaust(square.isqrt() as f32 / 1000.0 * 0.1);
        }
        let mut ended = None;
        if body.peak - y > SAFE {
            let feet = self.world.block(pos(player.at));
            if is_wet(feet) || is_climbable(feet) {
                ended = Some(core::mem::replace(&mut body.peak, y));
            }
        }
        let height = body.move_to(y, on_ground);
        if let Some(from) = ended {
            player.has_fallen(from, y);
        }
        let below = pos([player.at[0], y - 0.2, player.at[2]]);
        if height > safe {
            let state = self.world.block(below);
            let (height, softness) = match state {
                SLIME_BLOCK => (height, 0.0),
                HAY_BLOCK | HONEY_BLOCK => (height, 0.2),
                _ if beds::is_springy(state) => (height * 0.5, 1.0),
                _ => (height, 1.0),
            };
            let damage = ((height - safe + 1e-6) * softness) as i32;
            if damage > 0 {
                self.hurt(slot, Cause::Fall, damage as f32, None);
            }
            if let Some(player) = &mut self.players[slot] {
                player.has_fallen(y + height, y);
            }
        }
        match height > 0.5 {
            true => self.trample(below, height),
            false => Ok(()),
        }
    }

    /// Starts to break a block, if the player reaches it.
    pub fn dig(&mut self, slot: usize, at: Pos) -> Result<(), Failed> {
        self.stop_digging(slot);
        self.refresh_charms(slot); // the item in the hand can be a new one
        let state = self.world.block(at);
        let Some(player) = self.players[slot].as_mut().filter(|p| p.reaches(at)) else {
            return Ok(());
        };
        if state == AIR || player.death.is_some() {
            return Ok(());
        }
        if player.mode == Mode::Creative {
            return self.remove(slot, at, false);
        }
        let posture = player.posture();
        (player.body).look_around(&player.at, posture, &mut self.world);
        let progress = player.dig(state);
        if progress >= 1.0 {
            return self.remove(slot, at, true);
        }
        player.digging = Some(Digging {
            at,
            state,
            progress,
            stage: 0,
            finished: false,
        });
        self.play_note(at);
        Ok(())
    }

    /// Breaks the block that the client says is broken now.
    pub fn finish_digging(&mut self, slot: usize, at: Pos) -> Result<(), Failed> {
        /// Packets don't arrive evenly, so some time can be missing.
        const ENOUGH: f32 = 0.7;
        let player = self.players[slot].as_mut();
        let digging = player.and_then(|player| player.digging.as_mut());
        let Some(digging) = digging.filter(|digging| digging.at == at) else {
            return Ok(());
        };
        if digging.progress < ENOUGH {
            digging.finished = true;
            return Ok(());
        }
        self.stop_digging(slot);
        self.remove(slot, at, true)
    }

    pub fn stop_digging(&mut self, slot: usize) {
        let Some(player) = &mut self.players[slot] else {
            return;
        };
        let id = player.id;
        if let Some(digging) = player.digging.take()
            && digging.stage > 0
        {
            self.show_cracks(Some(slot), id, digging.at, u8::MAX);
        }
    }

    /// Shows everyone but `except` how far someone is with breaking a block.
    pub(crate) fn show_cracks(&mut self, except: Option<usize>, id: i32, at: Pos, stage: u8) {
        self.news.publish(except, |p| {
            p.varint(clientbound::BLOCK_DESTRUCTION);
            p.varint(id);
            p.i64(pack(at));
            p.u8(stage);
        });
    }

    /// Continues to break a block for one tick.
    #[inline(never)]
    fn dig_on(&mut self, slot: usize) -> Result<(), Failed> {
        let Some(player) = &mut self.players[slot] else {
            return Ok(());
        };
        let Some(digging) = &player.digging else {
            return Ok(());
        };
        if self.world.block(digging.at) != digging.state {
            self.stop_digging(slot); // someone else was faster
            return Ok(());
        }
        let more = player.dig(digging.state);
        let id = player.id;
        let Some(digging) = &mut player.digging else {
            return Ok(());
        };
        digging.progress += more;
        let at = digging.at;
        if digging.progress >= 1.0 && digging.finished {
            self.stop_digging(slot);
            return self.remove(slot, at, true);
        }
        let stage = (digging.progress * 10.0).min(9.0) as u8;
        if core::mem::replace(&mut digging.stage, stage) != stage {
            self.show_cracks(Some(slot), id, at, stage);
        }
        Ok(())
    }

    /// Breaks a block. In survival mode, it takes effort and leaves something behind.
    fn remove(&mut self, slot: usize, at: Pos, survival: bool) -> Result<(), Failed> {
        let state = self.world.block(at);
        if state == AIR {
            return Ok(());
        }
        let (whole, by) = (state, self.breaker(slot));
        let state = when_broken(whole, by);
        if state != whole {
            self.set(at, state)?;
        }
        let changes = self.plan(|draft| draft.remove(at));
        const BLOCK_BREAKS: i32 = 2001;
        match blocks::is_fire(state) {
            true => self.event(None, EXTINGUISHED, at, 0),
            false => self.event(Some(slot), BLOCK_BREAKS, at, state.into()),
        }
        if !survival {
            return self.apply(&changes);
        }
        let Some(player) = &mut self.players[slot] else {
            return Ok(());
        };
        let hand = player.inventory.hand(false);
        player.body.exhaust(0.005);
        if Block::of(state).hardness > 0 {
            self.wear(slot, hand, Item::of(by.item).tool().wear);
        }
        self.drop_all(&changes, None, by);
        if mining::is_right(state, by.item) && !by.silk_touch {
            self.award_block(at, state);
        }
        self.apply(&changes)?;
        match state == ICE && !by.silk_touch {
            true => self.melt(at),
            false => Ok(()),
        }
    }

    /// Wears out an item in a player's hand, or a piece of armour.
    pub(crate) fn wear(&mut self, slot: usize, place: usize, amount: u8) {
        let amount = self.spared(slot, place, amount);
        let Some(player) = &mut self.players[slot] else {
            return;
        };
        let id = player.id;
        if amount > 0 && player.inventory.wear(place, amount) {
            self.news.publish(None, |p| {
                const MAIN_HAND_BREAKS: u8 = 47;
                const OTHER_HAND_BREAKS: u8 = 48;
                const HELMET_BREAKS: u8 = 49;
                p.varint(clientbound::ENTITY_EVENT);
                p.i32(id);
                p.u8(match place {
                    OTHER_HAND => OTHER_HAND_BREAKS,
                    _ if ARMOUR.contains(&place) => HELMET_BREAKS + (place - ARMOUR.start) as u8,
                    _ => MAIN_HAND_BREAKS,
                });
            });
        }
    }

    /// Lets everything drop that is about to be broken by changes, except for one block. Only the
    /// kind of the first block feels the enchantments, because the others just lose their hold.
    pub(crate) fn drop_all(&mut self, changes: &Changes, except: Option<Pos>, by: Breaker) {
        let mut kind = None;
        for (at, new) in changes.iter() {
            let old = self.world.block(at);
            let first = Block::of(old).first;
            let by = match *kind.get_or_insert(first) == first {
                true => by,
                false => Breaker::plain(by.item),
            };
            let breaks = matches!(new, AIR | WATER) && !matches!(old, AIR | WATER);
            if !breaks || except == Some(at) {
                continue;
            }
            self.drop_block(at, old, by);
        }
    }

    /// Lets the items that a block consists of pop out of a place.
    pub(crate) fn drop_block(&mut self, at: Pos, state: u16, by: Breaker) {
        let mut stacks = [Stack::default(); 8];
        let mut count = 0;
        mining::drops(state, by, &mut self.random, |stack| {
            if count < stacks.len() {
                stacks[count] = stack;
                count += 1;
            }
        });
        for &stack in &stacks[..count] {
            self.drop_from(at, stack);
        }
    }

    /// The sound of something that burns in lava.
    pub(crate) fn sizzle(&mut self, at: &Spot) {
        const AROUND: i32 = 8;
        let pitch = 2.0 + self.random.up_to(0.4);
        self.play(SOUND_GENERIC_BURN, AROUND, at.exact(), 0.4, pitch);
    }

    /// Lets an item pop out of a place.
    pub(crate) fn drop_from(&mut self, at: Pos, stack: Stack) {
        const DELAY: u8 = 10;
        let mut part = |least: f64| least + f64::from(self.random.below(500)) / 1000.0;
        let place = [
            f64::from(at.x) + part(0.25),
            f64::from(at.y) + 0.25,
            f64::from(at.z) + part(0.25),
        ];
        let id = self.new_id();
        let item = Loose::new(id, stack, place, [0.0, 0.2, 0.0], DELAY);
        self.pile.add(item);
    }

    /// Uses the item in a hand on a block: opens a door, or places a block.
    pub fn click(
        &mut self,
        slot: usize,
        other_hand: bool,
        at: Pos,
        face: Direction,
        cursor: [f32; 3],
    ) -> Result<(), Failed> {
        let player = self.players[slot].as_mut();
        let Some(player) = player.filter(|p| p.reaches(at) && p.death.is_none()) else {
            return Ok(());
        };
        let hand = player.inventory.hand(other_hand);
        let item = player.inventory.get(hand).item;
        let survival = player.mode == Mode::Survival;
        if survival && item != 0 {
            player.inventory.news |= 1 << hand; // the client may expect something else
        }
        // Sneaking players can place blocks against a door or chest.
        let hands = [player.inventory.hand(false), OTHER_HAND];
        let has_nothing = hands.map(|hand| player.inventory.get(hand).is_empty()) == [true; 2];
        let interacts = !player.sneaking || has_nothing;
        let click = Click {
            at,
            face,
            cursor,
            yaw: player.yaw,
            pitch: player.pitch,
            sneaking: player.sneaking,
        };
        if (interacts || item == LEAD) && !other_hand && self.tie_to_fence(slot, at)? {
            return Ok(());
        }
        if interacts {
            let was_useful = match Kind::of(self.world.block(at)) {
                Some(kind) if kind.has_window() => return self.open(slot, at, kind),
                Some(kind) => self.use_holder(slot, hand, kind, &click)?,
                None => self.use_block(slot, hand, item, &click)? || self.flip(slot, &click)?,
            };
            if was_useful {
                return Ok(());
            }
        }
        self.use_on(slot, hand, item, &click)
    }

    /// Uses the item in a hand without a block: eats it, puts it on, holds it up, or fills a bucket.
    pub fn use_item(&mut self, slot: usize, other_hand: bool) -> Result<(), Failed> {
        let Some(player) = self.players[slot].as_mut().filter(|p| p.death.is_none()) else {
            return Ok(());
        };
        let hand = player.inventory.hand(other_hand);
        let stack = player.inventory.get(hand);
        let item = stack.item;
        let survival = player.mode == Mode::Survival;
        match item {
            CROSSBOW if stack.is_loaded() => return self.shoot_crossbow(slot, hand),
            BUCKET => return self.fill_bucket(slot, hand),
            GLASS_BOTTLE => return self.fill_bottle(slot, hand),
            LILY_PAD | FROGSPAWN => return self.put_on_water(slot, hand),
            FISHING_ROD => {
                self.fish(slot, hand);
                return Ok(());
            }
            _ if self.throw(slot, hand, item) => return Ok(()),
            _ => {}
        }
        if let Some(kind) = boats::kind_of(item) {
            self.launch(slot, hand, kind);
            return Ok(());
        }
        let since = self.ticks;
        let using = Using {
            hand,
            item,
            since,
            recent: Recent::default(),
        };
        let Some(player) = &mut self.players[slot] else {
            return Ok(());
        };
        if let Some(food) = &Item::of(item).food {
            if !survival || player.body.wants(food) {
                player.using = Some(using);
            }
        } else if Item::of(item).has(BLOCKS) {
            if player.can_block(since) {
                player.using = Some(using);
            }
        } else if let Some(spear) = Spear::of(item) {
            player.using = Some(using);
            self.hold_out(slot, spear);
        } else if item == TRIDENT {
            if self.can_raise(slot, hand)
                && let Some(player) = &mut self.players[slot]
            {
                player.using = Some(using);
            }
        } else if item == GOAT_HORN {
            if self.toot(slot, stack)
                && let Some(player) = &mut self.players[slot]
            {
                player.using = Some(using);
            }
        } else if matches!(item, BOW | CROSSBOW) {
            if !survival || next_arrow(&player.inventory).is_some() {
                player.using = Some(using);
            }
        } else if hand != OTHER_HAND {
            player.inventory.wear_from(hand, !survival);
        }
        Ok(())
    }

    /// The player let go of the item, or stopped eating before it was done.
    pub fn stop_using(&mut self, slot: usize) {
        self.go_on_using(slot); // the player may hold something else by now
        let player = self.players[slot].as_mut();
        let Some(using) = player.and_then(|player| player.using.take()) else {
            return;
        };
        match using.item {
            BOW => self.release(slot, using.hand, using.since),
            TRIDENT => self.let_fly(slot, using.hand, using.since),
            _ => {}
        }
    }

    /// Checks that the item in use is still there, and finishes eating if it is time.
    #[inline(never)]
    fn go_on_using(&mut self, slot: usize) {
        let Some(player) = &mut self.players[slot] else {
            return;
        };
        let Some(&Using {
            hand, item, since, ..
        }) = player.using.as_ref()
        else {
            return;
        };
        let still_there = player.inventory.get(hand).item == item
            && (hand == OTHER_HAND || hand == player.inventory.hand(false));
        if !still_there {
            player.using = None;
        } else if item == GOAT_HORN {
            if self.ticks.wrapping_sub(since) >= TOOTS.into() {
                player.using = None;
            }
        } else if item == CROSSBOW {
            self.load_crossbow(slot, hand, since);
        } else if let Some(food) = &Item::of(item).food
            && self.ticks.wrapping_sub(since) >= food.ticks.into()
        {
            player.using = None;
            player.body.eat(food);
            player.has_eaten = true;
            player.achieve(HUSBANDRY_ROOT);
            let potion = player.inventory.get(hand).potion();
            if player.mode == Mode::Survival {
                let leftover = Stack::one(food.leftover);
                self.with_inventory(slot, |i, thrown| i.use_up(hand, leftover, thrown));
            }
            self.feel_food(slot, food);
            if let Some(potion) = potion {
                self.feel_potion(slot, potion, 1.0, None);
            }
        }
    }

    /// Stores changes and tells everyone.
    pub(crate) fn apply(&mut self, changes: &Changes) -> Result<(), Failed> {
        for (number, (at, state)) in changes.iter().enumerate() {
            let old = self.world.block(at);
            if old == state {
                continue;
            }
            self.set(at, state)?;
            if changes.is_unsettled(number) {
                self.later.look_at(at);
            }
            if self.campfires.note(at, state) {
                self.clear_campfire(at)?;
            }
            if is_hopper(state) && !is_hopper(old) {
                self.note_hopper(at)?;
            }
            if is_sign(old) && !Block::of(old).is(Block::of(state)) {
                self.world.edits.forget(contents(at))?;
            }
            let kind = Kind::of(old).filter(|kind| kind.spills());
            if let Some(kind) = kind
                && Kind::of(state) != Some(kind)
            {
                self.spill(at, kind)?;
            }
            if holds_leaves(old) && !holds_leaves(state) {
                self.miss_hold(at);
            }
            let (before, after) = (Block::of(old), Block::of(state));
            if before.has(flags::FULL) && !after.has(flags::FULL) {
                self.reveal_ores(at)?;
            }
            if before.has(flags::SENDS) || after.has(flags::SENDS) {
                self.later.signals.add(at);
            }
        }
        changes.iter().for_each(|(at, _)| self.loosen(at));
        changes.iter().for_each(|(at, _)| self.wake(at));
        Ok(())
    }

    /// Shows the ores next to a block that was removed.
    pub(crate) fn reveal_ores(&mut self, removed: Pos) -> Result<(), Failed> {
        for at in Direction::ALL.map(|direction| removed.next(direction)) {
            let Some(ore) = self.world.terrain.ore(at.x, at.y, at.z) else {
                continue;
            };
            let untouched = self.world.edits.get(at.x, at.y, at.z)?.is_none();
            if untouched && matches!(self.world.block(at), STONE | DEEPSLATE) {
                self.set(at, ore)?;
            }
        }
        Ok(())
    }

    fn set(&mut self, at: Pos, state: u16) -> Result<(), Failed> {
        self.world.set(at, state)?;
        self.pile.wake(at);
        self.orbs.wake_around(at, [1; 3]);
        self.boats.wake_around(at, [1; 3]);
        self.mobs.wake(at);
        self.show(at, state);
        Ok(())
    }

    /// Plays a sound in the middle of a block. The player it comes `from` hears it anyway.
    pub(crate) fn sound(
        &mut self,
        from: Option<usize>,
        sound: i32,
        at: Pos,
        volume: f32,
        pitch: f32,
    ) {
        let middle = [at.x, at.y, at.z].map(|c| f64::from(c) + 0.5);
        (self.news).publish(from, |p| {
            write_sound(p, sound, FROM_BLOCKS, middle, volume, pitch);
        });
    }

    /// Lets clients see and hear one of the things that they know by a number.
    pub(crate) fn event(&mut self, from: Option<usize>, event: i32, at: Pos, data: i32) {
        (self.news).publish(from, |p| write_event(p, event, at, data));
    }

    /// The same for those who are close enough to hear it, like in the original game. That matters
    /// for music, because clients also tell which song plays.
    pub(crate) fn event_near(&mut self, event: i32, at: Pos, data: i32) {
        const NEAR: f64 = 64.0;
        let corner = [at.x, at.y, at.z].map(f64::from);
        let mut deaf = 0;
        for (slot, player) in self.players.iter().enumerate() {
            let is_near = player.as_ref().is_some_and(|player| {
                let ways = player.at.iter().zip(corner).map(|(a, b)| (a - b) * (a - b));
                ways.sum::<f64>() < NEAR * NEAR
            });
            deaf |= u8::from(!is_near) << slot;
        }
        self.news
            .publish_except(deaf, |p| write_event(p, event, at, data));
    }

    /// Shows everyone a block, without changing it in the world.
    pub(crate) fn show(&mut self, at: Pos, state: u16) {
        self.news.publish(None, |p| {
            p.varint(clientbound::BLOCK_UPDATE);
            p.i64(pack(at));
            p.varint(state.into());
        });
    }
}

/// The group of sounds that blocks make. Players can choose how loud each group is.
const FROM_BLOCKS: i32 = 4;
const ANVIL_USED: i32 = 1030;

/// Writes the packet about something that clients show and play on their own.
fn write_event(p: &mut Writer, event: i32, at: Pos, data: i32) {
    p.varint(clientbound::LEVEL_EVENT);
    p.i32(event);
    p.i64(pack(at));
    p.i32(data);
    p.bool(false); // only for those who are near
}

/// Writes the packet that plays a sound.
pub(crate) fn write_sound(
    p: &mut Writer,
    sound: i32,
    group: i32,
    at: [f64; 3],
    volume: f32,
    pitch: f32,
) {
    p.varint(clientbound::SOUND);
    p.varint(sound + 1);
    p.varint(group);
    at.iter().for_each(|&c| p.i32((c * 8.0) as i32));
    p.f32(volume);
    p.f32(pitch);
    p.i64(0); // picks one of several variants
}

/// Shows everyone many blocks at once, which must all be in these chunks.
pub(crate) fn show<I: Iterator<Item = (Pos, u16)>>(
    news: &mut News,
    chunks: impl Iterator<Item = Chunk>,
    blocks: impl Fn() -> I,
) {
    /// As many as fit into one packet, with 4 bytes for each.
    const MOST: usize = (LONGEST_NEWS - 24) / 4;
    let height = |at: Pos| at.y >> 4;
    for chunk in chunks {
        let inside = || blocks().filter(|(at, _)| (at.x >> 4, at.z >> 4) == chunk);
        let (from, to) = inside().fold((i32::MAX, i32::MIN), |(from, to), (at, _)| {
            (from.min(height(at)), to.max(height(at)))
        });
        for y in from..=to {
            let blocks = || inside().filter(|&(at, _)| height(at) == y);
            let count = blocks().count();
            for first in (0..count).step_by(MOST) {
                news.publish(None, |p| {
                    let bits = |value: i32, bits: u32| i64::from(value) & ((1 << bits) - 1);
                    p.varint(clientbound::SECTION_BLOCKS_UPDATE);
                    p.i64(bits(chunk.0, 22) << 42 | bits(chunk.1, 22) << 20 | bits(y, 20));
                    p.varint((count - first).min(MOST) as i32);
                    for (at, state) in blocks().skip(first).take(MOST) {
                        let place = (at.x & 15) << 8 | (at.z & 15) << 4 | at.y & 15;
                        p.varint(i32::from(state) << 12 | place);
                    }
                });
            }
        }
    }
}

/// The protocol's format for the position of a block.
pub(crate) fn pack(at: Pos) -> i64 {
    let bits = |value: i32, count: u32| i64::from(value) & ((1 << count) - 1);
    bits(at.x, 26) << 38 | bits(at.z, 26) << 12 | bits(at.y, 12)
}

pub fn unpack(position: i64) -> Pos {
    Pos {
        x: (position >> 38) as i32,
        y: (position << 52 >> 52) as i32,
        z: (position << 26 >> 38) as i32,
    }
}

/// The contents of a packet that shows a message in the chat.
pub fn chat_message(p: &mut Writer, parts: &[&str]) {
    p.varint(clientbound::SYSTEM_CHAT);
    p.text(parts);
    p.bool(false); // not above the hotbar
}

/// Packets for everyone, ready to send.
///
/// Every connection reads them at its own pace. The oldest are overwritten when space runs out.
pub struct News {
    bytes: [u8; NEWS_BYTES],
    /// The number of bytes ever written.
    end: u32,
}

const NEWS_BYTES: usize = 2048;
/// Before each packet: who it is from, and its length.
const NEWS_HEAD: usize = 3;
/// Enough for a chat message of 256 characters.
pub(crate) const LONGEST_NEWS: usize = 860;
/// Stands for a packet that nobody is excluded from.
const _: () = assert!(MAX_PLAYERS <= u8::BITS as usize, "one bit for each");

/// Some news were overwritten before they were read.
#[derive(Debug, PartialEq, Eq)]
pub struct Missed;

impl News {
    const fn new() -> Self {
        Self {
            bytes: [0; NEWS_BYTES],
            end: 0,
        }
    }

    /// Where someone starts who only wants to know what happens from now on.
    pub fn now(&self) -> u32 {
        self.end
    }

    /// Adds a packet for everyone, except for the player it is `from`.
    pub fn publish(&mut self, from: Option<usize>, contents: impl FnOnce(&mut Writer)) {
        self.publish_except(from.map_or(0, |slot| 1 << slot), contents);
    }

    /// Adds a packet for everyone who doesn't have a bit in `deaf`.
    pub(crate) fn publish_except(&mut self, deaf: u8, contents: impl FnOnce(&mut Writer)) {
        let mut bytes = [0; LONGEST_NEWS];
        let mut out = Writer::new(&mut bytes);
        out.u8(deaf);
        out.u16(0);
        out.packet(true, contents);
        if out.overflowed() {
            debug_assert!(false, "too long");
            return;
        }
        let len = out.len();
        let packet_len = (len - NEWS_HEAD) as u16;
        bytes[1..NEWS_HEAD].copy_from_slice(&packet_len.to_be_bytes());
        for &byte in &bytes[..len] {
            self.bytes[self.end as usize % NEWS_BYTES] = byte;
            self.end = self.end.wrapping_add(1);
        }
    }

    /// Copies the packets from `position` on, as far as they fit, and moves `position` along.
    pub fn read(&self, position: &mut u32, slot: usize, out: &mut Writer) -> Result<(), Missed> {
        if self.end.wrapping_sub(*position) as usize > NEWS_BYTES {
            return Err(Missed);
        }
        while *position != self.end {
            let byte = |i: usize| self.bytes[(*position as usize).wrapping_add(i) % NEWS_BYTES];
            let len = usize::from(u16::from_be_bytes([byte(1), byte(2)]));
            if byte(0) >> slot & 1 == 0 {
                if len > out.space() {
                    break;
                }
                (0..len).for_each(|i| out.u8(byte(NEWS_HEAD + i)));
            }
            *position = position.wrapping_add((NEWS_HEAD + len) as u32);
        }
        Ok(())
    }
}

const _: () = assert!(NEWS_BYTES.is_power_of_two(), "the position wraps around");

/// A player name: 1 to 16 letters, digits and underscores.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Name {
    bytes: [u8; 16],
    len: usize,
}

impl Name {
    pub fn new(text: &str) -> Option<Self> {
        let valid = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
        if text.is_empty() || text.len() > 16 || !text.bytes().all(valid) {
            return None;
        }
        let mut name = Self::default();
        name.bytes[..text.len()].copy_from_slice(text.as_bytes());
        name.len = text.len();
        Some(name)
    }

    pub fn as_str(&self) -> &str {
        str::from_utf8(&self.bytes[..self.len]).unwrap_or_default()
    }
}
