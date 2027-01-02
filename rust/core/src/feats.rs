//! Advancements: what players have done for the first time, and how clients learn about it.
//!
//! Only those are there that are possible on this server. One bit for each of them is stored with
//! the player. The rules are those of the original game.

use crate::{
    blocks::Block,
    bytes::{Put, Writer, nbt},
    edits::Flash,
    fighting::Who,
    game::{Game, Player},
    generated::{
        feats::*,
        ids::{
            block::{
                BEETROOTS, MELON_STEM, NETHER_WART, PITCHER_CROP, PUMPKIN_STEM, TARGET,
                TORCHFLOWER_CROP, WHEAT,
            },
            item::{self, *},
            packet::play::clientbound::{SYSTEM_CHAT, UPDATE_ADVANCEMENTS},
        },
    },
    herds::Species,
    mobs::Mob,
    pets::mark,
    shots::Shot,
    terrain::MIN_Y,
};

/// How clients show an advancement, with the original's numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Frame {
    Task = 0,
    Challenge = 1,
    Goal = 2,
}

pub struct Feat {
    /// The tab, and the name there.
    pub name: &'static str,
    /// The same as a part of the names of its texts.
    pub key: &'static str,
    /// The one before it, or `None` for the first one of a tab.
    pub parent: Option<usize>,
    pub icon: u16,
    pub frame: Frame,
    /// Where it is in its tab.
    pub at: [f32; 2],
    /// The experience that it gives.
    pub points: u32,
}

/// One bit for each of them, as many as are stored with a player.
pub const BITS: usize = 45;
/// What someone has done, one bit for each of them.
pub type Done = u64;
const _: () = assert!(FEATS.len() <= BITS);

impl Feat {
    #[inline(never)]
    fn write_name(&self, p: &mut Writer) {
        const SPACE: &str = "minecraft:";
        p.varint((SPACE.len() + self.name.len()) as i32);
        p.put(SPACE.as_bytes());
        p.put(self.name.as_bytes());
    }

    /// Writes everything that clients know about it.
    fn write(&self, p: &mut Writer) {
        const HAS_BACKGROUND: i32 = 1;
        const SHOWS_TOAST: i32 = 2;
        self.write_name(p);
        p.bool(self.parent.is_some());
        if let Some(parent) = self.parent {
            FEATS[parent].write_name(p);
        }
        p.bool(true);
        for part in [".title", ".description"] {
            p.translated(&["advancements.", self.key, part], &[]);
        }
        p.varint(self.icon.into());
        p.varint(1);
        p.put(&[0, 0]); // nothing special about the item
        p.varint(self.frame as i32);
        match self.parent {
            Some(_) => p.i32(SHOWS_TOAST),
            None => {
                let (tab, _) = self.name.split_once('/').unwrap_or_default();
                let name = if tab == "story" { "stone" } else { tab };
                p.i32(HAS_BACKGROUND);
                let parts = ["minecraft:gui/advancements/backgrounds/", name];
                p.varint(parts.iter().map(|part| part.len() as i32).sum());
                parts.iter().for_each(|part| p.put(part.as_bytes()));
            }
        }
        // It needs one thing. Nobody sees its name.
        p.put(&[1, 1]);
        p.string(THING);
        p.bool(false);
        self.at.iter().for_each(|&c| p.f32(c));
    }

    /// Writes what everyone reads in the chat when a player has done it.
    #[inline(never)]
    fn announce(&self, name: &str, p: &mut Writer) {
        let (kind, colour) = match self.frame {
            Frame::Task => ("task", "green"),
            Frame::Challenge => ("challenge", "dark_purple"),
            Frame::Goal => ("goal", "green"),
        };
        let list = |p: &mut Writer, len: i32| {
            begin(p, nbt::LIST, "with");
            p.u8(nbt::COMPOUND);
            p.i32(len);
        };
        let title = ["advancements.", self.key, ".title"];
        p.varint(SYSTEM_CHAT);
        p.u8(nbt::COMPOUND);
        entry(p, "translate", &["chat.type.advancement.", kind]);
        list(p, 2);
        entry(p, "text", &[name]);
        p.u8(nbt::END);
        entry(p, "translate", &["chat.square_brackets"]);
        entry(p, "color", &[colour]);
        list(p, 1);
        entry(p, "translate", &title);
        // What it is about, when the mouse points at it.
        begin(p, nbt::COMPOUND, "hover_event");
        entry(p, "action", &["show_text"]);
        begin(p, nbt::COMPOUND, "value");
        entry(p, "translate", &title);
        entry(p, "color", &[colour]);
        begin(p, nbt::LIST, "extra");
        p.u8(nbt::COMPOUND);
        p.i32(2);
        entry(p, "text", &["\n"]);
        p.u8(nbt::END);
        entry(p, "translate", &["advancements.", self.key, ".description"]);
        // The description, the texts, what the mouse shows, the title, the brackets, and all.
        p.put(&[nbt::END; 6]);
        p.bool(false); // in the chat
    }
}

/// Begins a named value of a text.
#[inline(never)]
fn begin(p: &mut Writer, kind: u8, key: &str) {
    p.u8(kind);
    p.nbt_string(&[key]);
}

/// Writes a named string of a text, which consists of these parts.
#[inline(never)]
fn entry(p: &mut Writer, key: &str, parts: &[&str]) {
    begin(p, nbt::STRING, key);
    p.nbt_string(parts);
}

/// The name of the one thing that each of them needs.
const THING: &str = "x";

/// Which ones a player can see: those they have done, all before these, and the next two after.
fn visible(done: Done) -> Done {
    let mut seen = done;
    for (number, feat) in FEATS.iter().enumerate().rev() {
        if seen >> number & 1 != 0
            && let Some(parent) = feat.parent
        {
            seen |= 1 << parent;
        }
    }
    for (number, feat) in FEATS.iter().enumerate() {
        let before = feat.parent.map_or(0, |parent| {
            1 << parent | FEATS[parent].parent.map_or(0, |next| 1 << next)
        });
        if before & done != 0 {
            seen |= 1 << number;
        }
    }
    seen
}

/// What a client knows about the advancements of its player.
#[derive(Default)]
pub struct Notebook {
    /// What the player had done when they joined. The client doesn't make a fuss about these.
    old: Done,
    shown: Done,
    /// Those that the client knows to be done.
    done: Done,
    is_open: bool,
}

impl Notebook {
    /// Tells a client what is new, as far as there is space.
    #[inline(never)]
    pub fn send(&mut self, done: Done, out: &mut Writer) {
        const SPACE: usize = 640;
        if self.is_open && self.done == done {
            return;
        }
        if !self.is_open {
            if out.space() < SPACE {
                return;
            }
            (self.is_open, self.old) = (true, done);
            out.packet(true, |p| {
                p.varint(UPDATE_ADVANCEMENTS);
                p.bool(true); // forgets everything before
                p.put(&[0, 0, 0]);
                p.bool(false);
            });
        }
        let seen = visible(done);
        for (number, feat) in FEATS.iter().enumerate() {
            let bit = 1 << number;
            let is_known = self.shown & bit != 0;
            let is_done = done & bit != 0;
            if seen & bit == 0 || is_known && self.done & bit == done & bit {
                continue;
            }
            if out.space() < SPACE {
                return;
            }
            out.packet(true, |p| {
                p.varint(UPDATE_ADVANCEMENTS);
                p.bool(false);
                p.varint((!is_known).into());
                if !is_known {
                    feat.write(p);
                }
                p.varint(0); // none of them vanish
                p.varint(1);
                feat.write_name(p);
                p.varint(1);
                p.string(THING);
                p.bool(is_done);
                if is_done {
                    p.i64(0); // clients don't show when
                }
                p.bool(self.old & bit == 0);
            });
            self.shown |= bit;
            self.done |= done & bit;
        }
        self.done = done;
    }
}

/// What a player has done by having an item.
fn found(item: u16) -> Option<usize> {
    Some(match item {
        CRAFTING_TABLE => STORY_ROOT,
        COBBLESTONE | BLACKSTONE | COBBLED_DEEPSLATE => STORY_MINE_STONE,
        STONE_PICKAXE => STORY_UPGRADE_TOOLS,
        IRON_INGOT => STORY_SMELT_IRON,
        IRON_HELMET | IRON_CHESTPLATE | IRON_LEGGINGS | IRON_BOOTS => STORY_OBTAIN_ARMOR,
        LAVA_BUCKET => STORY_LAVA_BUCKET,
        IRON_PICKAXE => STORY_IRON_TOOLS,
        item::OBSIDIAN => STORY_FORM_OBSIDIAN,
        DIAMOND => STORY_MINE_DIAMOND,
        DIAMOND_HELMET | DIAMOND_CHESTPLATE | DIAMOND_LEGGINGS | DIAMOND_BOOTS => STORY_SHINY_GEAR,
        NETHERITE_HOE => HUSBANDRY_OBTAIN_NETHERITE_HOE,
        _ => return None,
    })
}

impl Player {
    /// Notes that the player has done something. See [`FEATS`].
    pub(crate) fn achieve(&mut self, feat: usize) {
        self.feats |= 1 << feat;
    }

    /// Notes what has just been placed.
    pub(crate) fn has_placed(&mut self, state: u16) {
        let is_plant = matches!(
            Block::of(state).default,
            BEETROOTS
                | MELON_STEM
                | NETHER_WART
                | PITCHER_CROP
                | PUMPKIN_STEM
                | TORCHFLOWER_CROP
                | WHEAT
        );
        if is_plant {
            self.achieve(HUSBANDRY_PLANT_SEED);
        }
    }

    /// Notes a fall through the whole world that the player has survived.
    pub(crate) fn has_fallen(&mut self, from: f64, to: f64) {
        const TOP: f64 = 319.0;
        const FAR: f64 = 379.0;
        const BOTTOM: f64 = MIN_Y as f64 + 5.0;
        if from >= TOP && from - to >= FAR && to <= BOTTOM && !self.body.is_dead() {
            self.achieve(ADVENTURE_FALL_FROM_WORLD_HEIGHT);
        }
    }
}

impl<F: Flash> Game<'_, F> {
    pub(crate) fn achieve(&mut self, slot: usize, feat: usize) {
        if let Some(player) = &mut self.players[slot] {
            player.achieve(feat);
        }
    }

    /// The player with this [`mark`], if they are here.
    fn marked(&mut self, number: u16) -> Option<&mut Player> {
        let mut players = self.players.iter_mut().flatten();
        players.find(|player| mark(&player.name) == number)
    }

    /// Looks for new things that a player has, and lets everyone know what they have done.
    #[inline(never)]
    pub(crate) fn praise(&mut self, slot: usize) {
        const CHECKED: u32 = 10;
        const CARRIED: core::ops::Range<usize> = 5..46;
        let turn = self.ticks.wrapping_add(slot as u32);
        let Some(player) = &mut self.players[slot] else {
            return;
        };
        if turn.is_multiple_of(CHECKED) {
            for place in CARRIED {
                if let Some(feat) = found(player.inventory.get(place).item) {
                    player.achieve(feat);
                }
            }
        }
        let new = player.feats & !player.praised;
        if new == 0 {
            return;
        }
        player.praised = player.feats;
        let name = player.name;
        for (number, feat) in FEATS.iter().enumerate() {
            if new >> number & 1 == 0 || feat.parent.is_none() {
                continue;
            }
            self.news.publish(None, |p| feat.announce(name.as_str(), p));
            if feat.points > 0 {
                self.teach(slot, feat.points);
            }
        }
    }

    /// Notes who has killed an animal or a monster.
    pub(crate) fn note_kill(&mut self, mob: &Mob, is_shot: bool) {
        const FAR: f32 = 50.0;
        let Some(player) = self.marked(mob.fan) else {
            return;
        };
        player.achieve(ADVENTURE_ROOT);
        if mob.species.is_monster() {
            player.achieve(ADVENTURE_KILL_A_MOB);
        }
        let [x, _, z] = (mob.motion.spot).to(&crate::walking::Spot::new(player.at));
        if mob.species == Species::Skeleton && is_shot && x * x + z * z >= FAR * FAR {
            player.achieve(ADVENTURE_SNIPER_DUEL);
        }
    }

    /// Notes that a player was killed.
    pub(crate) fn note_death(&mut self, slot: usize, by: Option<Who>) {
        if let Some(Who::Player(name)) = by
            && let Some(player) = self.marked(mark(&name))
        {
            player.achieve(ADVENTURE_ROOT);
        }
        if matches!(by, Some(Who::Player(_) | Who::Monster(..))) {
            self.achieve(slot, ADVENTURE_ROOT);
        }
    }

    /// Notes that an animal has a young one because of a player.
    pub(crate) fn note_birth(&mut self, mob: &Mob) {
        if let Some(player) = self.marked(mob.fan) {
            player.achieve(HUSBANDRY_BREED_AN_ANIMAL);
        }
    }

    /// Notes that something has hit a block, which counts if it is the middle of a target.
    pub(crate) fn note_hit(&mut self, shot: &Shot, way: [f32; 3], state: u16) {
        const FAR: f32 = 30.0;
        /// So far from the middle, a target gives its strongest signal.
        const MIDDLE: f32 = 0.5 / 15.0;
        if Block::of(state).default != TARGET {
            return;
        }
        let mut hit = shot.spot;
        for (part, way) in hit.part.iter_mut().zip(way) {
            *part += way;
        }
        hit.settle();
        let is_middle = |c: &&f32| (**c - 0.5).abs() < MIDDLE;
        let is_good = hit.part.iter().filter(is_middle).count() >= 2;
        let mut players = self.players.iter_mut().flatten();
        if let Some(player) = players.find(|player| player.id == i32::from(shot.by)) {
            let [x, _, z] = hit.to(&crate::walking::Spot::new(player.at));
            if is_good && x * x + z * z >= FAR * FAR {
                player.achieve(ADVENTURE_BULLSEYE);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn players_see_what_comes_next() {
        let bits = |feats: &[usize]| feats.iter().fold(0, |bits, feat| bits | 1 << feat);
        assert_eq!(visible(0), 0);
        let first = [STORY_ROOT, STORY_MINE_STONE, STORY_UPGRADE_TOOLS];
        assert_eq!(visible(bits(&[STORY_ROOT])), bits(&first));
        // Everything before it too, even if it was skipped.
        let all = [
            STORY_ROOT,
            STORY_MINE_STONE,
            STORY_UPGRADE_TOOLS,
            STORY_SMELT_IRON,
            STORY_IRON_TOOLS,
            STORY_MINE_DIAMOND,
            STORY_SHINY_GEAR,
            STORY_ENCHANT_ITEM,
        ];
        assert_eq!(visible(bits(&[STORY_MINE_DIAMOND])), bits(&all));
        assert_eq!(visible((1 << FEATS.len()) - 1), (1 << FEATS.len()) - 1);
    }
}
