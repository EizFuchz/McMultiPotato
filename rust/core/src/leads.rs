//! Name tags and leads.
//!
//! A lead ties an animal to a player or to a knot on a fence. The knots are among the
//! [`ornaments`](crate::ornaments), and animals remember where theirs is.

use crate::{
    blocks::{Blocks as _, Pos, is_fence},
    edits::{Failed, Flash},
    extras::Extra,
    game::{Game, MAX_PLAYERS, Mode, Player},
    generated::ids::{item::*, registry::*},
    herds::{self, Species},
    inventory::Stack,
    math::root,
    mobs::{MAX_ANIMALS, Mob, NEUTRAL, Task},
    monsters::mood,
    ornaments::{KNOT_HEIGHT, Ornaments},
    terrain::MIN_Y,
    walking::Spot,
};

/// Leads that are longer than this break, and nobody can tie an animal to something further away.
const LONGEST: f32 = 12.0;
/// From here on, they pull.
const TIGHT: f32 = 6.0;

/// What players give to an animal: a name and a lead.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tag {
    /// The number of what is special about the name tag that was used, or 0. See
    /// [`extras`](crate::extras).
    pub name: u16,
    pub lead: Lead,
}

impl Tag {
    pub(crate) const PARTS: usize = 3;

    pub(crate) fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// A name tag with the same name.
    pub(crate) fn label(&self) -> Stack {
        Stack {
            extra: self.name,
            ..Stack::one(NAME_TAG)
        }
    }

    /// What is stored about it. Leads that players hold fall down when the animal comes back,
    /// because the player may be gone.
    pub(crate) fn numbers(&self) -> [u16; Self::PARTS] {
        let lead = match self.lead {
            Lead([held, 0]) if held != 0 && held & Lead::KNOT == 0 => Lead::LOST,
            lead => lead,
        };
        [self.name, lead.0[0], lead.0[1]]
    }

    pub(crate) fn from_numbers([name, low, high]: [u16; Self::PARTS]) -> Self {
        Self {
            name,
            lead: Lead([low, high]),
        }
    }
}

/// What an animal is tied to. All zeros mean nothing.
///
/// The numbers only have 15 bits, because bigger ones can't be stored. They hold one more than the
/// number of a player, or [`Self::KNOT`], the lowest bits of where the knot is, and its height.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Lead([u16; 2]);

/// The other end of a lead.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    /// The player in this place. There may be nobody.
    Player(usize),
    /// A knot on this fence.
    Knot(Pos),
}

impl Lead {
    const KNOT: u16 = 1 << 14;
    /// No player has this number.
    const LOST: Self = Self([31, 0]);
    /// How many bits of each coordinate it knows. The rest is that of the animal, which is near.
    const BITS: u32 = 7;
    const MASK: i32 = (1 << Self::BITS) - 1;

    pub(crate) fn to_player(slot: usize) -> Self {
        Self([slot as u16 + 1, 0])
    }

    pub(crate) fn to_knot(at: Pos) -> Self {
        let low = (at.x & Self::MASK) | (at.z & Self::MASK) << Self::BITS;
        Self([low as u16 | Self::KNOT, (at.y - MIN_Y) as u16])
    }

    pub fn is_tied(self) -> bool {
        self != Self::default()
    }

    /// Where the other end is, for an animal at this place.
    pub fn end(self, from: Pos) -> Option<End> {
        let Self([low, height]) = self;
        if low & Self::KNOT == 0 {
            return Some(End::Player(usize::from(low).checked_sub(1)?));
        }
        let low = i32::from(low);
        // The nearest place with these bits.
        let near = |bits: i32, from: i32| {
            let half = 1 << (Self::BITS - 1);
            from + ((bits - from + half) & Self::MASK) - half
        };
        Some(End::Knot(Pos {
            x: near(low & Self::MASK, from.x),
            y: i32::from(height) + MIN_Y,
            z: near(low >> Self::BITS & Self::MASK, from.z),
        }))
    }
}

impl Mob {
    pub(crate) fn is_tied(&self) -> bool {
        self.tag.lead.is_tied()
    }

    /// The other end of its lead.
    pub fn held_by(&self) -> Option<End> {
        self.tag.lead.end(self.motion.spot.cell)
    }

    /// Whether players can put it on a lead. That doesn't include anything that is never stored.
    fn can_be_led(&self) -> bool {
        Species::ANIMALS.contains(&self.species)
            && !(self.species == Species::Wolf && self.is_in(mood::ATTACKS))
    }

    /// The middle of its body, where leads are tied to.
    fn middle(&self) -> Spot {
        let mut middle = self.motion.spot;
        middle.rise(self.size().height / 2.0);
        middle
    }
}

/// The number of the entity that holds the lead of an animal, or 0.
pub(crate) fn holder_of(
    mob: &Mob,
    players: &[Option<Player>; MAX_PLAYERS],
    ornaments: &Ornaments,
) -> i32 {
    match mob.held_by() {
        Some(End::Player(slot)) => {
            let player = players.get(slot).and_then(Option::as_ref);
            player.map_or(0, |player| player.id)
        }
        Some(End::Knot(at)) => ornaments.knot_at(at).unwrap_or(0),
        None => 0,
    }
}

impl<F: Flash> Game<'_, F> {
    /// Where the other end of a lead is, if it is still there.
    fn far_end(&self, end: End) -> Option<Spot> {
        const MIDDLE_OF_KNOT: f32 = KNOT_HEIGHT + 0.25;
        const MIDDLE_OF_PLAYER: f32 = 0.9;
        let (mut spot, height) = match end {
            End::Player(slot) => {
                let player = self.players.get(slot)?.as_ref();
                let player = player.filter(|player| player.death.is_none())?;
                (Spot::new(player.at), MIDDLE_OF_PLAYER)
            }
            End::Knot(at) => (Spot::on(at), MIDDLE_OF_KNOT),
        };
        spot.rise(height);
        Some(spot)
    }

    /// Whether a lead can reach from an animal to something.
    fn lead_reaches(&self, mob: &Mob, end: End) -> bool {
        self.far_end(end)
            .is_some_and(|end| mob.middle().square_to(&end) <= LONGEST * LONGEST)
    }

    /// What players can do with every animal: give it a name, put it on a lead, and take that off.
    /// Returns whether that was all.
    #[inline(never)]
    pub(crate) fn name_or_tie(
        &mut self,
        slot: usize,
        other_hand: bool,
        mob: &mut Mob,
    ) -> Result<bool, Failed> {
        let Some(player) = &self.players[slot] else {
            return Ok(true);
        };
        let hand = player.inventory.hand(other_hand);
        let held = player.inventory.get(hand);
        let survival = player.mode == Mode::Survival;
        let holder = mob.held_by();
        let at = mob.motion.spot.exact();
        if held.item == NAME_TAG && self.has_name(held) {
            mob.tag.name = held.extra;
            self.consume(slot, hand, 0);
        } else if held.item == SHEARS && mob.is_tied() {
            self.untie(mob, true)?;
            self.play(SOUND_SHEARS_SNIP, NEUTRAL, at, 1.0, 1.0);
            if survival {
                self.wear(slot, hand, 1);
            }
        } else if holder == Some(End::Player(slot)) {
            self.untie(mob, survival)?;
            self.play(SOUND_LEAD_UNTIED, NEUTRAL, at, 1.0, 1.0);
        } else if held.item == LEAD
            && !matches!(holder, Some(End::Player(_)))
            && mob.can_be_led()
            && self.lead_reaches(mob, End::Player(slot))
        {
            if mob.is_tied() {
                self.untie(mob, true)?;
            }
            mob.tag.lead = Lead::to_player(slot);
            self.play(SOUND_LEAD_TIED, NEUTRAL, at, 1.0, 1.0);
            self.consume(slot, hand, 0);
        } else {
            return Ok(false);
        }
        mob.change_looks();
        self.adopt(mob)?;
        self.remember(mob)?;
        Ok(true)
    }

    #[inline(never)]
    fn has_name(&mut self, held: Stack) -> bool {
        let extra: Extra = self.world.edits.extra(held);
        !extra.name().is_empty()
    }

    /// Takes the lead off an animal. It may lie on the ground afterwards. A knot that holds nothing
    /// any more disappears.
    pub(crate) fn untie(&mut self, mob: &mut Mob, leaves_lead: bool) -> Result<(), Failed> {
        let holder = mob.held_by();
        mob.tag.lead = Lead::default();
        mob.change_looks();
        if leaves_lead {
            self.toss(&mob.motion.spot, Stack::one(LEAD));
        }
        herds::store_tag(&mut self.world.edits, mob.home(), &mob.tag)?;
        let holds = |other: &Mob| other.held_by() == holder;
        match holder {
            Some(End::Knot(at)) if !self.mobs.animals().any(holds) => self.undo_knot(at),
            _ => Ok(()),
        }
    }

    /// Unties everything from a knot or a player.
    #[inline(never)]
    pub(crate) fn untie_all(&mut self, end: End) -> Result<(), Failed> {
        for i in 0..MAX_ANIMALS {
            let is_there = |mob: &Mob| mob.held_by() == Some(end);
            if self.mobs.list()[i].as_ref().is_some_and(is_there) {
                self.with_mob(i, |game, mob| game.untie(mob, true))
                    .unwrap_or(Ok(()))?;
            }
        }
        Ok(())
    }

    /// Gives all leads from one end that are long enough another one. Returns whether there were
    /// any.
    fn hand_over(&mut self, from: End, to: End) -> Result<bool, Failed> {
        let mut did = false;
        for i in 0..MAX_ANIMALS {
            let Some(mob) = &self.mobs.list()[i] else {
                continue;
            };
            if mob.held_by() != Some(from) || !self.lead_reaches(mob, to) {
                continue;
            }
            if let End::Knot(at) = to
                && !self.make_knot(at)?
            {
                return Ok(false);
            }
            did = true;
            let hand_over = |game: &mut Self, mob: &mut Mob| {
                mob.tag.lead = match to {
                    End::Player(slot) => Lead::to_player(slot),
                    End::Knot(at) => Lead::to_knot(at),
                };
                mob.change_looks();
                game.remember(mob)
            };
            self.with_mob(i, hand_over).unwrap_or(Ok(()))?;
        }
        if let End::Knot(at) = from
            && did
            && !self
                .mobs
                .animals()
                .any(|mob| mob.held_by() == Some(End::Knot(at)))
        {
            self.undo_knot(at)?;
        }
        Ok(did)
    }

    /// Ties all animals that a player leads to a fence. Returns whether there were any.
    #[inline(never)]
    pub(crate) fn tie_to_fence(&mut self, slot: usize, at: Pos) -> Result<bool, Failed> {
        if !is_fence(self.world.block(at)) {
            return Ok(false);
        }
        let did = self.hand_over(End::Player(slot), End::Knot(at))?;
        if did {
            self.hear_knot(at);
        }
        Ok(did)
    }

    /// Lets a player click at a knot: ties more animals to it, or takes all of them from there.
    pub(crate) fn use_knot(&mut self, slot: usize, hand: usize, at: Pos) -> Result<(), Failed> {
        let Some(player) = &self.players[slot] else {
            return Ok(());
        };
        let (sneaks, survival) = (player.sneaking, player.mode == Mode::Survival);
        if player.inventory.get(hand).item == SHEARS {
            self.untie_all(End::Knot(at))?;
            self.undo_knot(at)?;
            let middle = Spot::on(at).exact();
            self.play(SOUND_SHEARS_SNIP, NEUTRAL, middle, 1.0, 1.0);
            if survival {
                self.wear(slot, hand, 1);
            }
            return Ok(());
        }
        let (own, knot) = (End::Player(slot), End::Knot(at));
        if self.hand_over(own, knot)? || !sneaks && self.hand_over(knot, own)? {
            self.hear_knot(at);
        }
        Ok(())
    }

    fn hear_knot(&mut self, at: Pos) {
        self.play(SOUND_LEAD_TIED, NEUTRAL, Spot::on(at).exact(), 1.0, 1.0);
    }

    /// Lets one tick pass for an animal on a lead. It is pulled when it is far away, and the lead
    /// breaks if that doesn't help.
    #[inline(never)]
    pub(crate) fn strain(&mut self, mob: &mut Mob, ticks: u32) -> Result<(), Failed> {
        const CHECKED: u32 = 10;
        /// How strong it pulls in each direction. It is weaker if the animal comes already.
        const STRENGTH: [f32; 3] = [0.8, 0.2, 0.8];
        const EASED: f32 = 0.3;
        const DAMPING: f32 = 0.11;
        let Some(holder) = mob.held_by() else {
            return Ok(());
        };
        if let End::Knot(at) = holder
            && ticks.is_multiple_of(CHECKED)
        {
            if !is_fence(self.world.block(at)) {
                return self.untie(mob, true);
            }
            self.make_knot(at)?;
        }
        let Some(end) = self.far_end(holder) else {
            return self.untie(mob, true);
        };
        let way = mob.middle().to(&end);
        let away = root(way.iter().map(|c| c * c).sum());
        if away > LONGEST {
            self.play(SOUND_LEAD_BREAK, NEUTRAL, end.exact(), 1.0, 1.0);
            return self.untie(mob, true);
        }
        if away > TIGHT {
            let speed = mob.motion.speed;
            let force = way.map(|c| c * (away - TIGHT) / away);
            let comes = force.iter().zip(speed).map(|(a, b)| a * b).sum::<f32>() >= 0.0;
            let ease = if comes { EASED } else { 1.0 };
            mob.motion
                .pull([0, 1, 2].map(|i| force[i] * STRENGTH[i] * ease - speed[i] * DAMPING));
        }
        Ok(())
    }

    /// Lets an animal on a lead walk to whoever holds it. Returns whether it has to.
    pub(crate) fn comes_along(&mut self, mob: &mut Mob) -> bool {
        const CLOSE: f32 = 2.0;
        /// It doesn't start before it is this far away, so that it doesn't walk all the time.
        const FAR: f32 = 2.5;
        let Some(holder) = mob.held_by().filter(|_| mob.fright == 0) else {
            return false;
        };
        let Some(end) = self.far_end(holder) else {
            return false;
        };
        let way = mob.middle().to(&end);
        let away = root(way.iter().map(|c| c * c).sum());
        let is_coming = mob.task == Task::Nothing && mob.is_going();
        if away < if is_coming { CLOSE } else { FAR } {
            if is_coming {
                mob.stop();
            }
            return false;
        }
        if mob.task != Task::Nothing {
            mob.stop();
            mob.task = Task::Nothing;
        }
        // As far as it has to go.
        let [x, y, z] = way.map(|c| c * (away - CLOSE) / away);
        let mut goal = mob.motion.spot;
        goal.shift([x, z]);
        goal.rise(y);
        self.approach(mob, &goal);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leads_know_where_their_knot_is() {
        let from = Pos {
            x: -1_234_567,
            y: 70,
            z: 126,
        };
        for (dx, y, dz) in [(0, -64, 0), (12, 319, 12), (-12, 64, -12), (5, 0, -11)] {
            let at = Pos {
                x: from.x + dx,
                y,
                z: from.z + dz,
            };
            let lead = Lead::to_knot(at);
            assert!(lead.is_tied() && lead.0.iter().all(|number| *number < 1 << 15));
            assert_eq!(lead.end(from), Some(End::Knot(at)));
            let tag = Tag { name: 4095, lead };
            assert_eq!(Tag::from_numbers(tag.numbers()), tag);
        }
        assert_eq!(Lead::default().end(from), None);
        for slot in 0..MAX_PLAYERS {
            let lead = Lead::to_player(slot);
            assert_eq!(lead.end(from), Some(End::Player(slot)));
            // Nobody holds it after a restart.
            let again = Tag::from_numbers(Tag { name: 0, lead }.numbers());
            assert_eq!(again.lead.end(from), Some(End::Player(30)));
        }
    }
}
