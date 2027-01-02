//! Makes the table that says how each block is placed and behaves.

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write as _,
    path::Path,
};

use serde_json::Value;

use crate::{
    Registries, Result, VERSION, resolve_tag,
    survival::{DropLists, Survival},
};

/// The properties that `core` works with: its name there, the property, and all values in order.
const PROPERTIES: &[(&str, &str, &str)] = &[
    ("Age", "age", "0 1"),
    ("Age", "age", "0 1 2"),
    ("Age", "age", "0 1 2 3"),
    ("Age", "age", "0 1 2 3 4"),
    ("Age", "age", "0 1 2 3 4 5"),
    ("Age", "age", "0 1 2 3 4 5 6 7"),
    ("Age", "age", "0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15"),
    (
        "Age",
        "age",
        "0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25",
    ),
    ("Attached", "attached", "true false"),
    ("Axis", "axis", "x y z"),
    ("Berries", "berries", "true false"),
    ("Bites", "bites", "0 1 2 3 4 5 6"),
    ("Bottom", "bottom", "true false"),
    ("Distance", "distance", "0 1 2 3 4 5 6 7"),
    ("Enabled", "enabled", "true false"),
    ("Steps", "distance", "1 2 3 4 5 6 7"),
    ("Facing", "facing", "north south west east"),
    ("Facing", "facing", "down north south west east"),
    ("Facing", "facing", "north east south west up down"),
    ("Half", "half", "top bottom"),
    ("Tall", "half", "upper lower"),
    ("Tip", "tip", "true false"),
    ("Slab", "type", "top bottom double"),
    ("Chest", "type", "single left right"),
    ("Hinge", "hinge", "left right"),
    ("Instrument", "instrument", INSTRUMENTS),
    ("Leaves", "leaves", "none small large"),
    ("Level", "level", "0 1 2 3 4 5 6 7 8"),
    ("Level", "level", "1 2 3"),
    ("Lit", "lit", "true false"),
    (
        "Note",
        "note",
        "0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24",
    ),
    (
        "Orientation",
        "orientation",
        "down_east down_north down_south down_west up_east up_north up_south up_west west_up east_up north_up south_up",
    ),
    ("Open", "open", "true false"),
    ("Powered", "powered", "true false"),
    ("Power", "power", "0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15"),
    ("Part", "part", "head foot"),
    ("Face", "face", "floor wall ceiling"),
    (
        "Rotation",
        "rotation",
        "0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15",
    ),
    ("Waterlogged", "waterlogged", "true false"),
    ("North", "north", "true false"),
    ("South", "south", "true false"),
    ("West", "west", "true false"),
    ("East", "east", "true false"),
    ("Up", "up", "true false"),
    ("Down", "down", "true false"),
    ("North", "north", "none low tall"),
    ("South", "south", "none low tall"),
    ("West", "west", "none low tall"),
    ("East", "east", "none low tall"),
    ("North", "north", "up side none"),
    ("South", "south", "up side none"),
    ("West", "west", "up side none"),
    ("East", "east", "up side none"),
    (
        "Stairs",
        "shape",
        "straight inner_left inner_right outer_left outer_right",
    ),
    (
        "Rails",
        "shape",
        "north_south east_west ascending_east ascending_west ascending_north ascending_south",
    ),
    (
        "Rails",
        "shape",
        "north_south east_west ascending_east ascending_west ascending_north ascending_south south_east south_west north_west north_east",
    ),
    ("Hanging", "hanging", "true false"),
    ("InWall", "in_wall", "true false"),
    ("Moisture", "moisture", "0 1 2 3 4 5 6 7"),
    ("Persistent", "persistent", "true false"),
    ("Signal", "signal_fire", "true false"),
    ("Snowy", "snowy", "true false"),
    ("Stage", "stage", "0 1"),
    ("Amount", "candles", "1 2 3 4"),
    ("Amount", "pickles", "1 2 3 4"),
    ("Amount", "eggs", "1 2 3 4"),
    ("Amount", "flower_amount", "1 2 3 4"),
    ("Amount", "segment_amount", "1 2 3 4"),
    ("Amount", "layers", "1 2 3 4 5 6 7 8"),
    ("Pointing", "vertical_direction", "up down"),
    (
        "Bell",
        "attachment",
        "floor ceiling single_wall double_wall",
    ),
];

/// What note blocks can sound like.
const INSTRUMENTS: &str = "harp basedrum snare hat bass flute bell guitar chime xylophone \
    iron_xylophone cow_bell didgeridoo bit banjo pling trumpet trumpet_exposed trumpet_oxidized \
    trumpet_weathered zombie skeleton creeper dragon wither_skeleton piglin custom_head";

/// Items that place a block with another name.
const ITEMS: &[(&str, &str)] = &[
    ("redstone", "redstone_wire"),
    ("string", "tripwire"),
    ("wheat_seeds", "wheat"),
    ("beetroot_seeds", "beetroots"),
    ("cocoa_beans", "cocoa"),
    ("carrot", "carrots"),
    ("potato", "potatoes"),
    ("melon_seeds", "melon_stem"),
    ("pumpkin_seeds", "pumpkin_stem"),
    ("sweet_berries", "sweet_berry_bush"),
    ("glow_berries", "cave_vines"),
    ("torchflower_seeds", "torchflower_crop"),
    ("pitcher_pod", "pitcher_crop"),
    ("water_bucket", "water"),
    ("lava_bucket", "lava"),
    ("powder_snow_bucket", "powder_snow"),
];

/// Blocks that open a window or do something else, even if the server doesn't have it. A click on
/// them places nothing.
const MENUS: &str = "chest trapped_chest ender_chest barrel crafting_table furnace blast_furnace \
    smoker brewing_stand anvil chipped_anvil damaged_anvil enchanting_table grindstone \
    stonecutter loom cartography_table smithing_table hopper dispenser dropper beacon crafter \
    repeater comparator daylight_detector lectern dragon_egg decorated_pot chiseled_bookshelf \
    straw_bed";

/// Parts of names of blocks that water washes away, but that don't stand on the block below.
const NOT_STANDING: &[&str] = &[
    "wall",
    "button",
    "lever",
    "vine",
    "cocoa",
    "lichen",
    "resin_clump",
    "hanging",
    "spore_blossom",
    "air",
    "lava",
    "water",
    "end_rod",
    "heavy_core",
    "head",
    "skull",
    "cobweb",
    "powder_snow",
    "scaffolding",
    "statue",
    "chorus",
    "tripwire",
    "shelf_mushroom",
    "straw_bed",
];

/// Solid blocks without `waterlogged` that fences don't connect to.
const NOT_FULL: &str = "cake anvil chipped_anvil damaged_anvil hopper brewing_stand \
    enchanting_table daylight_detector lectern stonecutter grindstone bell cactus bamboo farmland \
    dirt_path honey_block composter cauldron water_cauldron lava_cauldron powder_snow_cauldron \
    end_portal_frame dragon_egg turtle_egg sniffer_egg barrier carved_pumpkin jack_o_lantern melon \
    pumpkin moving_piston piston_head";

static NO_SOIL: BTreeSet<String> = BTreeSet::new();

/// The source code of `blocks.rs`.
pub fn blocks(
    report: &Value,
    tags: &Path,
    built_in: &Registries,
    survival: &Survival,
) -> Result<String> {
    let names = &built_in["block"];
    let tag = |name: &str| -> Result<BTreeSet<&str>> {
        let mut entries = BTreeSet::new();
        resolve_tag(&tags.join("block"), name, names, &mut entries)?;
        Ok(entries.into_iter().map(|i| names[i].as_str()).collect())
    };
    let motion = tag("blocks_motion")?;
    let washed = tag("washed_away_by_fluids")?;
    let replaceable = tag("replaceable")?;
    let (stairs, doors, beds, gates) = (
        tag("stairs")?,
        tag("doors")?,
        tag("beds")?,
        tag("fence_gates")?,
    );
    let (trapdoors, walls, bars) = (tag("trapdoors")?, tag("walls")?, tag("bars")?);
    let (fences, wooden_fences) = (tag("fences")?, tag("wooden_fences")?);
    let (campfires, anvils) = (tag("campfires")?, tag("anvil")?);
    let (shulkers, rods) = (tag("shulker_boxes")?, tag("lightning_rods")?);
    let (signs, banners) = (tag("standing_signs")?, tag("banners")?);
    let (leaves, plates) = (tag("leaves")?, tag("pressure_plates")?);
    let hand_doors = tag("mob_interactable_doors")?;
    let (gives_way, logs) = (tag("replaceable_by_trees")?, tag("logs")?);
    let carried = tag("enderman_holdable")?;
    let menus: BTreeSet<&str> = MENUS.split_whitespace().collect();
    let not_full: BTreeSet<&str> = NOT_FULL.split_whitespace().collect();

    // Plants that need the same soil are in the same group. Group 0 is for all other blocks.
    let supports = survival.supports()?;
    let mut soils: Vec<&BTreeSet<String>> = vec![&NO_SOIL];
    let mut holds: Vec<u32> = vec![0];

    let mut schemas: BTreeMap<String, usize> = BTreeMap::new();
    let mut rows = String::new();
    let mut fronts = Vec::new();
    // Most blocks have the same sides in all states. The others refer to a list for their states,
    // which different kinds of stairs share, for example.
    let mut kinds: Vec<u16> = Vec::new();
    let mut lists: Vec<Vec<usize>> = Vec::new();
    const LISTS: usize = 256;
    let mut with_contents: Vec<(u64, u64)> = Vec::new();
    let mut burning = vec![(0, 0)];
    let mut drops = DropLists::default();
    for (number, name) in names.iter().enumerate() {
        let block = &report[format!("minecraft:{name}")];
        let states = block["states"].as_array().ok_or("a block has no states")?;
        let first = states[0]["id"].as_u64().ok_or("no ID")?;
        if name.ends_with("_sign") || name.ends_with("campfire") {
            let end = first + states.len() as u64;
            match with_contents.last_mut() {
                Some(last) if last.1 == first => last.1 = end,
                _ => with_contents.push((first, end)),
            }
        }
        let default = states.iter().find(|s| s["default"] == true);
        let default = default.and_then(|s| s["id"].as_u64()).ok_or("no default")?;
        let properties = properties(block, first).map_err(|e| format!("{name}: {e}"))?;
        let count = schemas.len();
        let schema = *schemas.entry(properties.clone()).or_insert(count);

        // `torch` becomes `wall_torch` at a wall, and `oak_sign` becomes `oak_wall_sign`.
        let mut wall = None;
        for (i, _) in name.match_indices('_').rev().chain([(usize::MAX, "")]) {
            let split = if i == usize::MAX { 0 } else { i + 1 };
            let candidate = format!("{}wall_{}", &name[..split], &name[split..]);
            if !name.contains("wall_") && names.contains(&candidate) {
                wall = Some(candidate);
                break;
            }
        }
        let wall = wall.and_then(|wall| names.iter().position(|n| *n == wall));

        let name = name.as_str();
        let part = |part: &str| name.contains(part);
        let has = |property: &str| properties.contains(property);
        let rule = if stairs.contains(name) {
            "Stairs"
        } else if trapdoors.contains(name) {
            "Trapdoor"
        } else if wooden_fences.contains(name) {
            "WoodenFence"
        } else if fences.contains(name) {
            "Fence"
        } else if walls.contains(name) {
            "Wall"
        } else if bars.contains(name) || part("glass_pane") {
            "Pane"
        } else if gates.contains(name) {
            "Gate"
        } else if doors.contains(name)
            || beds.contains(name)
            || campfires.contains(name)
            || ["straw_bed", "decorated_pot", "calibrated_sculk_sensor"].contains(&name)
        {
            "Away"
        } else if anvils.contains(name) {
            "Anvil"
        } else if ["vine", "glow_lichen", "resin_clump", "sculk_vein"].contains(&name) {
            "Vine"
        } else if part("hanging_sign") {
            "HangingSign"
        } else if part("wall_")
            || shulkers.contains(name)
            || rods.contains(name)
            || [
                "ladder",
                "tripwire_hook",
                "end_rod",
                "amethyst_cluster",
                "shelf_mushroom",
            ]
            .contains(&name)
            || part("amethyst_bud")
        {
            "Side"
        } else if name == "observer" {
            "Look"
        } else if part("mushroom_block") || name == "mushroom_stem" {
            "Mushroom"
        } else if name == "chorus_plant" {
            "Chorus"
        } else if name == "redstone_wire" {
            "Wire"
        } else if name == "tripwire" {
            "Tripwire"
        } else if name == "scaffolding" {
            "Scaffolding"
        } else if name == "fire" {
            "Fire"
        } else if name == "hopper" {
            "Hopper"
        } else if part("sign") || part("banner") {
            "Sign"
        } else if has("Facing") {
            fronts.push(name);
            "Front"
        } else {
            "Plain"
        };

        let mut flags = Vec::new();
        let mut flag = |name: &'static str, set: bool| {
            if set {
                flags.push(name);
            }
        };
        flag("REPLACEABLE", replaceable.contains(name));
        flag("SOLID", motion.contains(name));
        let stands = washed.contains(name)
            && !NOT_STANDING.iter().any(|p| part(p))
            && !["light", "lily_pad"].contains(&name)
            || doors.contains(name)
            || plates.contains(name)
            || signs.contains(name)
            || banners.contains(name) && !part("wall")
            || ["cactus", "sugar_cane", "bamboo"].contains(&name);
        let hangs = part("hanging_sign") && !part("wall")
            || part("weeping_vines")
            || part("cave_vines")
            || ["spore_blossom", "hanging_roots", "pale_hanging_moss"].contains(&name);
        flag("HANGING", hangs);
        let full = motion.contains(name)
            && !has("Waterlogged")
            && !has("Rotation")
            && !part("banner")
            && ![&beds, &doors, &gates, &shulkers, &leaves, &plates]
                .iter()
                .any(|t| t.contains(name))
            && !not_full.contains(name)
            && !part("candle_cake");
        flag("FULL", full);
        let opens = (has("Open") && name != "barrel" && !part("iron_"))
            && (!doors.contains(name) || hand_doors.contains(name));
        flag("SWITCH", opens || name == "lever");
        flag(
            "MENU",
            menus.contains(name)
                || shulkers.contains(name)
                || beds.contains(name)
                || part("copper_chest"),
        );
        let height = survival.height(name)?;
        flag(
            "LOW",
            height < 1.0 && (height > 0.0 || motion.contains(name)),
        );
        flag("OPAQUE", survival.is_opaque(name));
        flag("SHADE", survival.gives_shade(name));
        flag("ROOF", survival.is_listed("roofs", name));
        flag("CATCHES", survival.is_listed("catches", name));
        flag("SIGNAL", survival.is_listed("signals", name));
        flag("LIQUID", ["water", "lava"].contains(&name));
        flag("SIGN", name.ends_with("_sign"));
        // Fences and walls don't connect to these.
        const APART: &str = "barrier carved_pumpkin jack_o_lantern melon pumpkin";
        let is_apart = APART.split(' ').any(|n| n == name);
        flag(
            "APART",
            is_apart || leaves.contains(name) || shulkers.contains(name),
        );
        let is_air = ["air", "cave_air", "void_air"].contains(&name);
        flag("GIVES_WAY", gives_way.contains(name) || is_air);
        flag("LOG", logs.contains(name));
        flag("CARRIED", carried.contains(name));
        let presses = part("_button") || part("_pressure_plate");
        const SENDS: &str = "lever redstone_block redstone_torch redstone_wall_torch target";
        flag("SENDS", presses || SENDS.split(' ').any(|n| n == name));
        const HEARS: &str = "bell hopper note_block redstone_lamp tnt";
        let is_bulb = has("Lit") && has("Powered");
        flag(
            "HEARS",
            has("Open") && has("Powered") || is_bulb || HEARS.split(' ').any(|n| n == name),
        );
        const ALL_BUT_BELOW: u64 = 0b11_1110;
        const ALL_BUT_BACK: u64 = 0b11_0111;
        let (sides, holds, washed) = survival.fluids(name)?;
        flag("WASHED", washed && !is_air);
        flag("SEALED", holds && sides == 0);
        flag("SEALED_BELOW", (holds || washed) && sides == ALL_BUT_BELOW);
        flag("SEALED_BACK", holds && sides == ALL_BUT_BACK);
        let (breaking, needs_tool) = survival.block(number, block, &mut drops)?;
        if needs_tool {
            flags.push("NEEDS_TOOL");
        }
        let flags = if flags.is_empty() {
            "0".into()
        } else {
            flags.join(" | ")
        };
        let wall = wall.map_or("NONE".into(), |wall| wall.to_string());
        let height = (height * 16.0) as u8;
        let mut kinds_of_states = Vec::new();
        for sides in survival.sides(states)? {
            let known = kinds.iter().position(|&known| known == sides);
            kinds_of_states.push(known.unwrap_or(kinds.len()));
            if known.is_none() {
                kinds.push(sides);
            }
        }
        assert!(kinds.len() <= LISTS, "too many kinds of sides");
        let first_kind = kinds_of_states[0];
        let sides = if kinds_of_states.iter().all(|&kind| kind == first_kind) {
            first_kind
        } else {
            let known = lists.iter().position(|known| *known == kinds_of_states);
            let place = known.unwrap_or(lists.len());
            if known.is_none() {
                lists.push(kinds_of_states);
            }
            LISTS + lists[..place].iter().map(Vec::len).sum::<usize>()
        };
        let sound = survival.instrument(name)?;
        let instrument = INSTRUMENTS.split(' ').position(|name| name == sound);
        let instrument = instrument.ok_or_else(|| format!("no instrument {sound}"))?;
        let mut soil = 0;
        if let Some(needed) = supports.get(name).filter(|_| stands) {
            soil = soils
                .iter()
                .position(|known| *known == needed)
                .unwrap_or(soils.len());
            if soil == soils.len() {
                soils.push(needed);
            }
        }
        let odds = survival.burning(name);
        let fire = burning.iter().position(|known| *known == odds);
        let fire = fire.unwrap_or(burning.len());
        if fire == burning.len() {
            burning.push(odds);
        }
        let one_of = |names: &str| names.split_whitespace().any(|n| n == name);
        let need = if part("carpet") {
            "Anything"
        } else if part("banner") || part("sign") && !part("hanging") || part("cake") {
            "Solid"
        } else if name == "sea_pickle" {
            "Top"
        } else if name == "cocoa" {
            "Jungle"
        } else if name == "lily_pad" {
            "Water"
        } else if hangs && !part("sign") && !one_of("spore_blossom hanging_roots")
            || part("twisting_vines")
            || part("kelp") && !part("dried")
            || one_of("big_dripleaf_stem pointed_dripstone sulfur_spike")
        {
            "Kin"
        } else if part("rail") || one_of("repeater comparator redstone_wire") {
            "Rim"
        } else if plates.contains(name) {
            "RimOrMiddle"
        } else if part("wall_torch")
            || part("button")
            || part("amethyst_bud")
            || part("coral") && !part("block")
            || doors.contains(name)
            || one_of("lever ladder tripwire_hook amethyst_cluster shelf_mushroom bell")
            || name == "hanging_roots"
        {
            "Whole"
        } else if part("torch") && !part("torchflower")
            || part("candle") && !part("cake")
            || part("lantern") && !one_of("jack_o_lantern sea_lantern")
            || name == "cactus_flower"
            || hangs
        {
            "Middle"
        } else if stands && soil == 0 && !part("pot") {
            "Whole"
        } else {
            "Nothing"
        };
        writeln!(
            rows,
            "    Block {{ first: {first}, default: {default}, wall: {wall}, rule: Rule::{rule}, need: Need::{need}, flags: {flags}, instrument: {instrument}, height: {height}, sides: {sides}, soil: {soil}, holds: HOLDS{number}, burning: {fire}, schema: {schema}, {breaking} }}, // {name}"
        )?;
    }
    println!("blocks that face the player: {}", fronts.join(" "));

    // Few blocks hold any plants, and many of those the same ones.
    for (number, name) in names.iter().enumerate() {
        let groups = soils.iter().enumerate();
        let held = groups.filter(|(_, soil)| soil.contains(name));
        let bits = held.fold(0u32, |bits, (group, _)| bits | 1 << group);
        let known = holds.iter().position(|known| *known == bits);
        let place = known.unwrap_or(holds.len());
        if known.is_none() {
            holds.push(bits);
        }
        rows = rows.replacen(
            &format!("holds: HOLDS{number},"),
            &format!("holds: {place},"),
            1,
        );
    }
    assert!(soils.len() <= 32, "too many kinds of soil");

    let mut items = Vec::new();
    for item in &built_in["item"] {
        let other = ITEMS.iter().find(|(name, _)| name == item);
        let block = other.map_or(item.as_str(), |(_, block)| block);
        let index = names.iter().position(|n| n == block);
        if other.is_some() && index.is_none() {
            return Err(format!("no block {block}").into());
        }
        // The item `air` stands for an empty hand.
        let index = index.filter(|_| item != "air");
        items.push(index.map_or("NONE".into(), |index| index.to_string()));
    }

    let mut code = format!(
        "// Generated by `codegen` from the reports of Minecraft {VERSION}. Do not edit.\n\n\
         use crate::{{\n    blocks::{{Block, NONE, Need, Property::*, PropertyInfo as P, Rule, flags::*}},\n    mining::{{Drop as D, Drops, Luck as L, Needs as N, When as W}},\n}};\n\n\
         #[rustfmt::skip]\n\
         pub static BLOCKS: [Block; {}] = [\n{rows}];\n\n\
         /// The block each item places.\n\
         #[rustfmt::skip]\n\
         pub static ITEMS: [u16; {}] = [\n",
        names.len(),
        items.len(),
    );
    for line in items.chunks(16) {
        writeln!(code, "    {},", line.join(", "))?;
    }
    code += "];\n\n";
    writeln!(
        code,
        "/// The states of signs and campfires. Each range ends before the second number.\n#[rustfmt::skip]\npub static WITH_CONTENTS: [(u16, u16); {}] = {with_contents:?};\n",
        with_contents.len()
    )?;
    let combined = combined(names, &built_in["item"], report)?;
    writeln!(
        code,
        "/// Items that go into a block: the item, the block, and what comes out of that.\n#[rustfmt::skip]\npub static COMBINED: [(u16, u16, u16); {}] = [",
        combined.len()
    )?;
    for line in combined.chunks(8) {
        writeln!(code, "    {},", line.join(", "))?;
    }
    code += "];\n\n";
    let kinds: Vec<String> = kinds.iter().map(u16::to_string).collect();
    writeln!(
        code,
        "/// What the sides of blocks are like. See `Block::sides`.\n#[rustfmt::skip]\npub static SIDE_KINDS: [u16; {}] = [{}];\n",
        kinds.len(),
        kinds.join(", ")
    )?;
    let lists: Vec<String> = lists.iter().flatten().map(usize::to_string).collect();
    writeln!(
        code,
        "/// The kinds of sides for the states of blocks where they differ.\n#[rustfmt::skip]\npub static SIDES: [u8; {}] = [",
        lists.len()
    )?;
    for line in lists.chunks(40) {
        writeln!(code, "    {},", line.join(", "))?;
    }
    code += "];\n\n";
    let holds: Vec<String> = holds.iter().map(u32::to_string).collect();
    writeln!(
        code,
        "/// Which groups of plants a block can hold, one bit each.\n#[rustfmt::skip]\npub static HOLDS: [u32; {}] = [{}];\n",
        holds.len(),
        holds.join(", ")
    )?;
    writeln!(
        code,
        "/// How easily blocks catch fire, and how fast they burn down.\n#[rustfmt::skip]\npub static BURNING: [(u8, u8); {}] = {burning:?};\n",
        burning.len(),
    )?;
    let lights = survival.lights()?;
    writeln!(
        code,
        "/// The states that give light, as the first and the last of a row, and how bright they are.\n#[rustfmt::skip]\npub static LIGHTS: [(u16, u16, u8); {}] = [",
        lights.len()
    )?;
    for line in lights.chunks(8) {
        writeln!(code, "    {},", line.join(", "))?;
    }
    code += "];\n\n";
    writeln!(
        code,
        "/// What blocks drop. See `Block::drops`.\n#[rustfmt::skip]\npub static DROPS: [D; {}] = [\n    {},\n];\n",
        drops.rows.len(),
        drops.rows.join(",\n    ")
    )?;
    writeln!(
        code,
        "/// What the state of a block has to be to drop something. See `Drop::when`.\n#[rustfmt::skip]\npub static CONDITIONS: [&[W]; {}] = [",
        drops.conditions.len()
    )?;
    for condition in &drops.conditions {
        writeln!(code, "    &[{condition}],")?;
    }
    code += "];\n\n";
    let mut schemas: Vec<(usize, String)> = (schemas.into_iter())
        .map(|(properties, schema)| (schema, properties))
        .collect();
    schemas.sort();
    writeln!(
        code,
        "/// The properties of blocks. See `Block::properties`.\n#[rustfmt::skip]\npub static SCHEMAS: [&[P]; {}] = [",
        schemas.len()
    )?;
    for (_, properties) in &schemas {
        writeln!(code, "    &[{properties}],")?;
    }
    code += "];\n";
    Ok(code)
}

/// Plants in flower pots, and candles on cakes, with the first states of the blocks.
fn combined(blocks: &[String], items: &[String], report: &Value) -> Result<Vec<String>> {
    let state = |name: &str| {
        let first = &report[format!("minecraft:{name}")]["states"][0]["id"];
        first.as_u64().ok_or_else(|| format!("no block {name}"))
    };
    let (pot, cake) = (state("flower_pot")?, state("cake")?);
    let mut rows = Vec::new();
    for name in blocks {
        let (item, block) = if let Some(plant) = name.strip_prefix("potted_") {
            (plant.trim_end_matches("_bush").to_owned(), pot)
        } else if name.ends_with("candle_cake") {
            (name.trim_end_matches("_cake").to_owned(), cake)
        } else {
            continue;
        };
        // `potted_azalea_bush` holds an azalea, but `potted_dead_bush` a dead bush.
        let is_it = |i: &&String| **i == item || **i == format!("{item}_bush");
        let item = items.iter().find(is_it);
        let item = item.ok_or_else(|| format!("nothing for {name}"))?;
        let item = items.iter().position(|i| i == item).unwrap();
        rows.push(format!("({item}, {block}, {})", state(name)?));
    }
    Ok(rows)
}

/// The known properties of a block, as source code.
fn properties(block: &Value, first: u64) -> Result<String> {
    let mut code = Vec::new();
    let Some(properties) = block["properties"].as_object() else {
        return Ok(String::new());
    };
    let states = block["states"].as_array().ok_or("no states")?;
    for (property, values) in properties {
        let values: Vec<&str> = values
            .as_array()
            .ok_or("no values")?
            .iter()
            .filter_map(|v| v.as_str())
            .collect();
        // How much the state's number grows with each value. The first state has all first values.
        let number = |value: &str| {
            let state = states.iter().find(|s| {
                properties.iter().all(|(other, others)| {
                    let wanted = if other == property {
                        value
                    } else {
                        others[0].as_str().unwrap_or_default()
                    };
                    s["properties"][other] == wanted
                })
            });
            state.and_then(|s| s["id"].as_u64())
        };
        let stride = number(values[1]).ok_or("no such state")? - first;
        for (i, value) in values.iter().enumerate() {
            if number(value) != Some(first + stride * i as u64) {
                return Err(format!("the states of {property} are not in order").into());
            }
        }
        let text = values.join(" ");
        if let Some((name, ..)) = PROPERTIES
            .iter()
            .find(|(_, p, v)| p == property && *v == text)
        {
            code.push(format!("P({name}, {}, {stride})", values.len()));
        } else if PROPERTIES
            .iter()
            .any(|(_, p, v)| p == property && v.split(' ').count() == values.len())
        {
            return Err(format!("{property} has the unexpected values {text}").into());
        }
    }
    Ok(code.join(", "))
}
