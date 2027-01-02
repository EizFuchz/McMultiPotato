//! What players can type instead of a chat message.
//!
//! These are a few of the original's commands, with the same words. They always change the player who
//! types them.

use crate::{
    bytes::{Put, Writer},
    clock::{self, Rule},
    difficulty::Difficulty,
    edits::{Failed, Flash},
    enchantments::{self, Enchantment},
    game::{Game, Mode, Player},
    generated::ids::{
        effect::{self, *},
        packet,
    },
    items::ALL_EFFECTS,
    session::WORLD_LIMIT,
    weather::Wish,
};

const HELP: &str = "There is only /gamemode survival or creative, /tp to a player or place, /kill, \
                    /time set day, noon, night or midnight, /time add 1d, /weather clear, rain or thunder, \
                    /difficulty peaceful, easy, normal or hard, /effect give @s or clear, \
                    /xp add @s, /enchant @s, /seed, /whitelist on, off, list, add or \
                    remove, and /gamerule keep_inventory, locator_bar, mob_griefing or creeper_confetti \
                    true or false";

/// The effects that make a difference here.
const EFFECTS: [u8; 27] = [
    ABSORPTION,
    BLINDNESS,
    DARKNESS,
    DOLPHINS_GRACE,
    FIRE_RESISTANCE,
    GLOWING,
    HASTE,
    HUNGER,
    INSTANT_DAMAGE,
    INSTANT_HEALTH,
    INVISIBILITY,
    JUMP_BOOST,
    LEVITATION,
    MINING_FATIGUE,
    NAUSEA,
    NIGHT_VISION,
    POISON,
    REGENERATION,
    RESISTANCE,
    SATURATION,
    SLOW_FALLING,
    SLOWNESS,
    SPEED,
    STRENGTH,
    WATER_BREATHING,
    WEAKNESS,
    WITHER,
];

/// Tells the client which commands there are, so that it can complete them.
pub(crate) fn write_commands(out: &mut Writer) {
    const WORD: u8 = 1;
    /// Any text up to the end.
    const REST: u8 = 2;
    const COMPLETE: u8 = 4;
    /// The place of the first name of an effect in the list.
    const NAMES: usize = 53;
    const PLAYER: &str = "destination";
    const PLACE: &str = "location";
    const ENCHANTMENT: &str = "enchantment";
    /// Each with the numbers of the words that can follow.
    const WORDS: [(u8, &[u8], &str); NAMES - 1] = [
        (WORD, &[2, 3], "gamemode"),
        (WORD | COMPLETE, &[], "survival"),
        (WORD | COMPLETE, &[], "creative"),
        (WORD | COMPLETE, &[], "kill"),
        (WORD, &[6, 37], "time"),
        (WORD, &[7, 8, 9, 10], "set"),
        (WORD | COMPLETE, &[], "day"),
        (WORD | COMPLETE, &[], "noon"),
        (WORD | COMPLETE, &[], "night"),
        (WORD | COMPLETE, &[], "midnight"),
        (WORD | COMPLETE, &[12, 35, 13, 36], "difficulty"),
        (WORD | COMPLETE, &[], "peaceful"),
        (WORD | COMPLETE, &[], "normal"),
        (WORD, &[15, 16], "effect"),
        (WORD, &[17], "give"),
        (WORD | COMPLETE, &[], "clear"),
        (WORD, &[], "@s"), // the names of effects follow
        (WORD, &[19], "xp"),
        (WORD, &[20], "add"),
        (WORD, &[21], "@s"),
        (REST | COMPLETE, &[], "amount"),
        (WORD, &[23, 24, 25], "weather"),
        (WORD | COMPLETE, &[26], "clear"),
        (WORD | COMPLETE, &[26], "rain"),
        (WORD | COMPLETE, &[26], "thunder"),
        (REST | COMPLETE, &[], "duration"),
        (WORD, &[28, 29], "tp"),
        (REST | COMPLETE, &[], PLAYER),
        (REST | COMPLETE, &[], PLACE),
        (WORD, &[31, 34, 39, 40], "gamerule"),
        (WORD | COMPLETE, &[32, 33], "keep_inventory"),
        (WORD | COMPLETE, &[], "true"),
        (WORD | COMPLETE, &[], "false"),
        (WORD | COMPLETE, &[32, 33], "locator_bar"),
        (WORD | COMPLETE, &[], "easy"),
        (WORD | COMPLETE, &[], "hard"),
        (WORD, &[38], "add"),
        (REST | COMPLETE, &[], "time"),
        (WORD | COMPLETE, &[32, 33], "mob_griefing"),
        (WORD | COMPLETE, &[32, 33], "creeper_confetti"),
        (WORD | COMPLETE, &[], "seed"),
        (WORD, &[43, 44, 45, 46, 47], "whitelist"),
        (WORD | COMPLETE, &[], "on"),
        (WORD | COMPLETE, &[], "off"),
        (WORD | COMPLETE, &[], "list"),
        (WORD, &[48], "add"),
        (WORD, &[48], "remove"),
        (REST | COMPLETE, &[], "name"),
        (WORD, &[50], "enchant"),
        (WORD, &[51], "@s"),
        (REST | COMPLETE, &[52], ENCHANTMENT),
        (REST | COMPLETE, &[], "level"),
    ];
    const BEFORE_NAMES: usize = 16;
    const LAST: u8 = (NAMES + EFFECTS.len()) as u8;
    const { assert!(LAST < 128, "larger numbers need more than one byte") };
    let write = |p: &mut Writer, kind: u8, next: &[u8], word: &str| {
        p.u8(kind);
        p.varint(next.len() as i32);
        p.put(next);
        p.string(word);
        if kind & REST != 0 {
            const STRING: u8 = 5;
            const GREEDY: u8 = 2;
            const ENTITY: u8 = 6;
            const ONE_PLAYER: u8 = 3;
            const THREE_NUMBERS: u8 = 10;
            /// One of a registry, and the length of its name.
            const FROM_LIST: &[u8] = b"\x2E\x15minecraft:enchantment";
            // The client completes names of players, places and enchantments on its own.
            p.put(match word {
                PLAYER => &[ENTITY, ONE_PLAYER],
                PLACE => &[THREE_NUMBERS],
                ENCHANTMENT => FROM_LIST,
                _ => &[STRING, GREEDY],
            });
        }
    };
    out.packet(true, |p| {
        p.varint(packet::play::clientbound::COMMANDS);
        p.varint(i32::from(LAST) + 1);
        p.put(&[0, 12, 1, 4, 5, 11, 14, 18, 22, 27, 30, 41, 42, 49]); // the start, and what can follow
        for (i, (kind, next, word)) in WORDS.into_iter().enumerate() {
            let names = core::array::from_fn::<u8, { EFFECTS.len() }, _>(|i| (NAMES + i) as u8);
            write(p, kind, if i == BEFORE_NAMES { &names } else { next }, word);
        }
        for kind in EFFECTS {
            write(
                p,
                WORD | COMPLETE,
                &[LAST],
                effect::NAMES[usize::from(kind)],
            );
        }
        write(p, REST | COMPLETE, &[], "seconds and level");
        p.varint(0); // number of the start
    });
}

/// Does what a player typed after the `/`.
#[inline(never)]
pub(crate) fn run<F: Flash>(game: &mut Game<F>, slot: usize, text: &str) -> Result<(), Failed> {
    let mut words = text.split_ascii_whitespace();
    let mut next = || words.next().unwrap_or("");
    let is_done = match (next(), next()) {
        ("gamemode", "survival") => {
            game.set_mode(slot, Mode::Survival);
            true
        }
        ("gamemode", "creative") => {
            game.set_mode(slot, Mode::Creative);
            true
        }
        ("kill", _) => {
            game.give_up(slot);
            true
        }
        ("time", "set") => match clock::time_of(next()) {
            Some(time) => {
                game.set_time(time)?;
                true
            }
            None => false,
        },
        ("time", "add") => match ticks_of(next()) {
            Some(ticks) => {
                game.skip_time(ticks)?;
                true
            }
            None => false,
        },
        ("weather", wish @ ("clear" | "rain" | "thunder")) => {
            let wish = match wish {
                "clear" => Wish::Clear,
                "rain" => Wish::Rain,
                _ => Wish::Thunder,
            };
            let duration = next();
            let ticks = ticks_of(duration);
            let makes_sense = duration.is_empty() || ticks.is_some();
            if makes_sense {
                game.set_weather(wish, ticks)?;
            }
            makes_sense
        }
        ("tp" | "teleport", first) => {
            let words = match (first, next()) {
                (who, first) if is_self(who) => [first, next(), next()],
                (first, second) => [first, second, next()],
            };
            travel(game, slot, words)?
        }
        ("seed", "") => {
            let mut digits = [0; 10];
            let seed = decimal(game.world.terrain.seed(), &mut digits);
            game.say(&["The seed of this world is ", seed]);
            true
        }
        ("whitelist", action) => game.change_whitelist(action, next())?,
        ("difficulty", "") => {
            let difficulty = game.clock.difficulty;
            if let Some(player) = &mut game.players[slot] {
                player.hint = Some(difficulty.meaning());
            }
            true
        }
        ("difficulty", name) => match Difficulty::of(name) {
            Some(difficulty) => {
                game.set_difficulty(difficulty)?;
                true
            }
            None => false,
        },
        ("gamerule", name) => match (Rule::of(name), next()) {
            (Some(rule), "") => {
                let is_on = *game.clock.rule(rule);
                if let Some(player) = &mut game.players[slot] {
                    player.hint = Some(rule.meaning(is_on));
                }
                true
            }
            (Some(rule), value @ ("true" | "false")) => {
                game.set_rule(rule, value == "true")?;
                true
            }
            _ => false,
        },
        ("effect", "clear") => {
            game.end_effect(slot, ALL_EFFECTS);
            true
        }
        ("effect", "give") => give(game, slot, [next(), next(), next(), next()]),
        ("enchant", who) if is_self(who) => {
            let (kind, level) = (enchantments::by_name(next()), next());
            let level = if level.is_empty() {
                Some(1)
            } else {
                level.parse().ok()
            };
            match (kind, level) {
                (Some(kind), Some(level)) => enchant(game, slot, kind, level)?,
                _ => false,
            }
        }
        ("xp" | "experience", "add") => {
            let (who, amount, unit) = (next(), next().parse::<u16>(), next());
            match (is_self(who), amount) {
                (true, Ok(amount)) => {
                    game.grant(slot, amount, unit == "levels");
                    true
                }
                _ => false,
            }
        }
        _ => false,
    };
    if !is_done && let Some(player) = &mut game.players[slot] {
        player.hint = Some(HELP);
    }
    Ok(())
}

/// Adds an enchantment to what a player holds. Returns whether that makes sense.
#[inline(never)]
fn enchant<F: Flash>(game: &mut Game<F>, slot: usize, kind: u8, level: u8) -> Result<bool, Failed> {
    let held = game.players[slot]
        .as_ref()
        .map(|player| player.inventory.held());
    let held = held.unwrap_or_default();
    let mut extra = game.world.edits.extra(held);
    let goes = |(other, _): (u8, u8)| enchantments::go_together(kind, other);
    let most = Enchantment::of(kind).most;
    if !enchantments::fits(kind, held.item)
        || !(1..=most).contains(&level)
        || !extra.enchantments.iter().all(goes)
    {
        return Ok(false);
    }
    extra.enchantments.set(kind, level);
    let Some(new) = game.world.edits.with_extra(held, &extra)? else {
        return Ok(false);
    };
    if let Some(player) = &mut game.players[slot] {
        let hand = player.inventory.hand(false);
        player.inventory.put(hand, new);
    }
    Ok(true)
}

/// Writes a number as text.
fn decimal(mut number: u32, digits: &mut [u8; 10]) -> &str {
    let mut start = digits.len();
    loop {
        start -= 1;
        digits[start] = b'0' + (number % 10) as u8;
        number /= 10;
        if number == 0 {
            return str::from_utf8(&digits[start..]).unwrap_or_default();
        }
    }
}

/// The number of ticks that something like `90s` stands for.
fn ticks_of(duration: &str) -> Option<u32> {
    const MOST: u32 = 1 << 28;
    let number = duration.trim_end_matches(|c: char| c.is_ascii_alphabetic());
    let unit = match &duration[number.len()..] {
        "" | "t" => 1,
        "s" => 20,
        "d" => clock::DAY,
        _ => return None,
    };
    let ticks = number.parse::<u32>().ok()?.saturating_mul(unit);
    Some(ticks.min(MOST))
}

/// Takes a player to another one, or to a place. Returns whether there is such a player or place.
#[inline(never)]
fn travel<F: Flash>(game: &mut Game<F>, slot: usize, words: [&str; 3]) -> Result<bool, Failed> {
    let target = match words {
        [name, "", ""] => {
            let is_it = |player: &&Player| player.name.as_str().eq_ignore_ascii_case(name);
            let player = game.players.iter().flatten().find(is_it);
            player.map(|player| (player.at, Some((player.yaw, player.pitch))))
        }
        _ => {
            let from = game.players[slot].as_ref().map(|player| player.at);
            from.and_then(|from| Some((place_of(words, from)?, None)))
        }
    };
    let Some((at, look)) = target else {
        return Ok(false);
    };
    let result = game.get_up(slot);
    if let Some(player) = &mut game.players[slot] {
        if let Some((yaw, pitch)) = look {
            player.look(yaw, pitch);
            player.has_turned = true;
        }
        player.put_at(at);
    }
    result.map(|_| true)
}

/// Reads a number such as `-12.5`. The one in `core` needs large tables.
fn number(text: &str) -> Option<f64> {
    let (sign, digits) = match text.strip_prefix('-') {
        Some(digits) => (-1.0, digits),
        None => (1.0, text),
    };
    let (whole, part) = digits.split_once('.').unwrap_or((digits, ""));
    let is_number = |text: &str| text.bytes().all(|b| b.is_ascii_digit());
    if !is_number(whole) || !is_number(part) || whole.len() + part.len() == 0 {
        return None;
    }
    let value = |b: u8| f64::from(b - b'0');
    let whole = whole.bytes().fold(0.0, |sum, b| sum * 10.0 + value(b));
    let part = part.bytes().rfold(0.0, |sum, b| (sum + value(b)) / 10.0);
    Some(sign * (whole + part))
}

/// The place that three numbers stand for. After a `~`, they count from another place.
fn place_of(words: [&str; 3], from: [f64; 3]) -> Option<[f64; 3]> {
    let mut at = from;
    for (i, (c, word)) in at.iter_mut().zip(words).enumerate() {
        let to = match word.strip_prefix('~') {
            Some("") => *c,
            Some(more) => *c + number(more)?,
            // The middle of a block.
            None if i != 1 && !word.contains('.') => number(word)? + 0.5,
            None => number(word)?,
        };
        *c = to.clamp(-WORLD_LIMIT, WORLD_LIMIT);
    }
    Some(at)
}

fn is_self(who: &str) -> bool {
    matches!(who, "@s" | "@p")
}

/// Gives a player an effect. Returns whether the words made sense.
fn give<F: Flash>(
    game: &mut Game<F>,
    slot: usize,
    [who, name, seconds, stronger]: [&str; 4],
) -> bool {
    const USUAL: u16 = 30;
    let name = name.strip_prefix("minecraft:").unwrap_or(name);
    let kind = effect::NAMES.iter().position(|known| *known == name);
    let seconds = match seconds {
        "" => Some(USUAL),
        "infinite" => Some(u16::MAX), // as long as possible
        number => number.parse().ok(),
    };
    let stronger = match stronger {
        "" => Some(0),
        number => number.parse::<u8>().ok(),
    };
    let (Some(kind), Some(seconds), Some(stronger)) = (kind, seconds, stronger) else {
        return false;
    };
    let ticks = seconds.saturating_mul(20);
    if is_self(who) && ticks > 0 {
        game.give_effect(slot, kind as u8, stronger.saturating_add(1), ticks);
        return true;
    }
    false
}
