//! Turns the official server's data reports into `core/src/generated/` and `land/src/ids.rs`.
//!
//! Only needed for a new Minecraft version. To make the reports, download the server from the
//! address in Mojang's version list into `rust/mc-data/`, and there run (with Java 25):
//!
//! `java -DbundlerMainClass=net.minecraft.data.Main -jar server.jar --reports --server --output generated`
//!
//! `java -cp "versions/<version>/*;libraries/<all of them>" ../codegen/Facts.java generated/facts.json`
//!
//! Then run `cargo run -p codegen` in `rust/`.

mod blocks;
mod clicks;
mod discs;
mod enchantments;
mod feats;
mod paintings;
mod survival;

use std::{
    collections::{BTreeMap, BTreeSet},
    error::Error,
    fmt::Write as _,
    fs,
    path::{Path, PathBuf},
};

use serde_json::Value;
use survival::Survival;

type Result<T> = std::result::Result<T, Box<dyn Error>>;

/// The version these reports belong to. The client must have the same one.
const VERSION: &str = "26.3";
const PROTOCOL: i32 = 777;
/// Packets from this size on may be compressed.
///
/// It applies to both directions. The client's packets that matter are all smaller, so the server
/// never has to decompress anything.
const COMPRESSION_THRESHOLD: usize = 1024;

/// Registries whose contents the server decides, in the order the protocol documentation lists
/// them: https://minecraft.wiki/w/Java_Edition_protocol/Registries
///
/// The last one is missing there, but the client refuses to join without it.
const SYNCHRONIZED: &[&str] = &[
    "banner_pattern",
    "block_transformer",
    "chat_type",
    "damage_type",
    "dialog",
    "dimension_type",
    "enchantment",
    "instrument",
    "jukebox_song",
    "painting_variant",
    "sulfur_cube_archetype",
    "test_environment",
    "test_instance",
    "timeline",
    "trim_material",
    "trim_pattern",
    "world_clock",
    "worldgen/biome",
    "cat_variant",
    "cat_sound_variant",
    "chicken_variant",
    "chicken_sound_variant",
    "cow_variant",
    "cow_sound_variant",
    "frog_variant",
    "pig_variant",
    "pig_sound_variant",
    "wolf_variant",
    "wolf_sound_variant",
    "zombie_nautilus_variant",
    "decorated_pot_pattern",
];

/// Block states the server needs besides the default ones: name, block, property and value.
const EXTRA_STATES: &[(&str, &str, &str, &str)] =
    &[("SNOWY_GRASS_BLOCK", "grass_block", "snowy", "true")];

const SOUNDS: &[&str] = &[
    "item.spear.lunge_1",
    "item.spear.lunge_2",
    "item.spear.lunge_3",
    "particle.soul_escape",
    "block.enchantment_table.use",
    "block.barrel.close",
    "block.barrel.open",
    "block.bell.use",
    "block.cake.add_candle",
    "block.candle.extinguish",
    "block.cave_vines.pick_berries",
    "block.chest.close",
    "block.chest.open",
    "block.chiseled_bookshelf.insert",
    "block.chiseled_bookshelf.insert.enchanted",
    "block.chiseled_bookshelf.pickup",
    "block.chiseled_bookshelf.pickup.enchanted",
    "block.composter.empty",
    "block.composter.ready",
    "block.copper_bulb.turn_off",
    "block.copper_bulb.turn_on",
    "block.copper_chest.close",
    "block.copper_chest.open",
    "block.copper_chest_oxidized.close",
    "block.copper_chest_oxidized.open",
    "block.copper_chest_weathered.close",
    "block.copper_chest_weathered.open",
    "block.decorated_pot.insert",
    "block.decorated_pot.insert_fail",
    "block.ender_chest.close",
    "block.ender_chest.open",
    "block.hanging_sign.waxed_interact_fail",
    "block.iron_door.close",
    "block.iron_door.open",
    "block.lever.click",
    "block.note_block.banjo",
    "block.note_block.basedrum",
    "block.note_block.bass",
    "block.note_block.bell",
    "block.note_block.bit",
    "block.note_block.chime",
    "block.note_block.cow_bell",
    "block.note_block.didgeridoo",
    "block.note_block.flute",
    "block.note_block.guitar",
    "block.note_block.harp",
    "block.note_block.hat",
    "block.note_block.imitate.creeper",
    "block.note_block.imitate.ender_dragon",
    "block.note_block.imitate.piglin",
    "block.note_block.imitate.skeleton",
    "block.note_block.imitate.wither_skeleton",
    "block.note_block.imitate.zombie",
    "block.note_block.iron_xylophone",
    "block.note_block.pling",
    "block.note_block.snare",
    "block.note_block.trumpet",
    "block.note_block.trumpet_exposed",
    "block.note_block.trumpet_oxidized",
    "block.note_block.trumpet_weathered",
    "block.note_block.xylophone",
    "block.pumpkin.carve",
    "block.sign.waxed_interact_fail",
    "block.stone_button.click_on",
    "block.straw_bed.break_leave",
    "block.sweet_berry_bush.pick_berries",
    "block.wooden_button.click_off",
    "block.wooden_button.click_on",
    "block.wooden_door.open",
    "block.wooden_pressure_plate.click_off",
    "block.wooden_pressure_plate.click_on",
    "entity.armor_stand.break",
    "entity.armor_stand.fall",
    "entity.armor_stand.place",
    "entity.arrow.hit",
    "entity.arrow.shoot",
    "entity.cat.ambient",
    "entity.cat.eat",
    "entity.cat.purr",
    "entity.cat.purreow",
    "entity.cat.stray_ambient",
    "entity.chicken.ambient",
    "entity.chicken.egg",
    "entity.cod.ambient",
    "entity.cod.flop",
    "entity.cow.ambient",
    "entity.cow.milk",
    "entity.creeper.primed",
    "entity.drowned.ambient",
    "entity.drowned.ambient_water",
    "entity.drowned.shoot",
    "entity.enderman.ambient",
    "entity.enderman.scream",
    "entity.enderman.teleport",
    "entity.egg.throw",
    "entity.ender_pearl.throw",
    "entity.experience_bottle.throw",
    "entity.boat.paddle_land",
    "entity.boat.paddle_water",
    "entity.fishing_bobber.retrieve",
    "entity.fishing_bobber.splash",
    "entity.fishing_bobber.throw",
    "entity.generic.burn",
    "entity.generic.explode",
    "entity.generic.extinguish_fire",
    "entity.pig.ambient",
    "entity.pig.eat",
    "entity.player.attack.crit",
    "entity.polar_bear.ambient",
    "entity.polar_bear.ambient_baby",
    "entity.polar_bear.warning",
    "entity.player.attack.knockback",
    "entity.player.attack.nodamage",
    "entity.player.attack.strong",
    "entity.player.attack.sweep",
    "entity.player.attack.weak",
    "entity.player.levelup",
    "item.chorus_fruit.teleport",
    "entity.player.teleport",
    "entity.salmon.ambient",
    "entity.salmon.flop",
    "entity.sheep.ambient",
    "entity.sheep.shear",
    "entity.fox.ambient",
    "entity.fox.bite",
    "entity.fox.eat",
    "entity.fox.sleep",
    "entity.fox.sniff",
    "entity.glow_item_frame.add_item",
    "entity.glow_item_frame.break",
    "entity.glow_item_frame.place",
    "entity.glow_item_frame.remove_item",
    "entity.glow_item_frame.rotate_item",
    "entity.item_frame.add_item",
    "entity.item_frame.break",
    "entity.item_frame.place",
    "entity.item_frame.remove_item",
    "entity.item_frame.rotate_item",
    "entity.painting.break",
    "entity.painting.place",
    "entity.goat.ambient",
    "entity.goat.eat",
    "entity.goat.horn_break",
    "entity.goat.long_jump",
    "entity.goat.milk",
    "entity.goat.prepare_ram",
    "entity.goat.ram_impact",
    "entity.goat.screaming.ambient",
    "entity.goat.step",
    "entity.horse.ambient",
    "entity.horse.angry",
    "entity.horse.armor",
    "entity.horse.breathe",
    "entity.horse.eat",
    "entity.horse.gallop",
    "entity.horse.jump",
    "entity.horse.land",
    "entity.horse.saddle",
    "entity.husk.ambient",
    "entity.iron_golem.attack",
    "entity.iron_golem.damage",
    "entity.iron_golem.repair",
    "entity.snow_golem.ambient",
    "entity.snow_golem.shear",
    "entity.snow_golem.shoot",
    "entity.parched.ambient",
    "entity.rabbit.ambient",
    "entity.rabbit.jump",
    "entity.skeleton.ambient",
    "entity.splash_potion.throw",
    "entity.lingering_potion.throw",
    "entity.squid.ambient",
    "entity.squid.squirt",
    "entity.stray.ambient",
    "entity.skeleton.shoot",
    "entity.snowball.throw",
    "entity.spider.ambient",
    "entity.tnt.primed",
    "entity.witch.ambient",
    "entity.witch.drink",
    "entity.wind_charge.wind_burst",
    "entity.witch.throw",
    "entity.wolf.ambient",
    "entity.wolf.growl",
    "entity.wolf.pant",
    "entity.wolf.whine",
    "entity.zombie.ambient",
    "item.axe.scrape",
    "item.axe.strip",
    "item.axe.wax_off",
    "item.bottle.empty",
    "item.bottle.fill",
    "item.bucket.empty",
    "item.bucket.empty_fish",
    "item.bucket.empty_lava",
    "item.bucket.empty_powder_snow",
    "item.bucket.fill",
    "item.bucket.fill_fish",
    "item.bucket.fill_lava",
    "item.bucket.fill_powder_snow",
    "item.crossbow.hit",
    "item.crossbow.loading_end",
    "item.crossbow.loading_middle",
    "item.crossbow.loading_start",
    "item.crossbow.quick_charge_1",
    "item.crossbow.quick_charge_2",
    "item.crossbow.quick_charge_3",
    "item.crossbow.shoot",
    "item.dye.use",
    "item.firecharge.use",
    "item.flintandsteel.use",
    "item.glow_ink_sac.use",
    "item.goat_horn.sound.0",
    "item.hoe.till",
    "item.honeycomb.wax_on",
    "item.ink_sac.use",
    "item.lead.break",
    "item.lead.tied",
    "item.lead.untied",
    "item.mace.smash_air",
    "item.mace.smash_ground",
    "item.mace.smash_ground_heavy",
    "item.shears.snip",
    "item.shield.block",
    "item.shield.break",
    "ui.stonecutter.take_result",
    "item.shovel.flatten",
    "item.trident.hit",
    "item.trident.hit_ground",
    "item.trident.return",
    "item.trident.riptide_1",
    "item.trident.riptide_2",
    "item.trident.riptide_3",
    "item.trident.throw",
    "item.trident.thunder",
];

/// Entry names of each registry, without `minecraft:`. The position is the numeric ID.
type Registries = BTreeMap<String, Vec<String>>;

fn main() -> Result<()> {
    let rust = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let reports = rust.join("mc-data/generated");
    let out = rust.join("core/src/generated");

    let packets = json(&reports.join("reports/packets.json"))?;
    let blocks = json(&reports.join("reports/blocks.json"))?;
    let data = reports.join("data/minecraft");

    let mut synchronized = Registries::new();
    for &registry in SYNCHRONIZED {
        let names = json_files(&data.join(registry))?;
        if names.is_empty() {
            return Err(format!("no entries for {registry}").into());
        }
        synchronized.insert(registry.to_owned(), names);
    }
    let built_in = built_in_registries(&json(&reports.join("reports/registries.json"))?)?;

    fs::write(
        rust.join("land/src/ids.rs"),
        ids(&packets, &blocks, &synchronized, &built_in)?,
    )?;
    let survival = Survival::read(&reports, &data, &built_in, &blocks)?;
    survival.write(&out)?;
    let table = blocks::blocks(&blocks, &data.join("tags"), &built_in, &survival)?;
    fs::write(out.join("blocks.rs"), table)?;
    fs::write(out.join("feats.rs"), feats::feats(&data, &built_in)?)?;
    let enchantments = enchantments::enchantments(&reports, &data, &synchronized, &built_in)?;
    fs::write(out.join("enchantments.rs"), enchantments)?;
    let songs = discs::discs(&data, &synchronized, &built_in)?;
    fs::write(out.join("discs.rs"), songs)?;
    fs::write(out.join("clicks.rs"), clicks::clicks(&blocks, &built_in)?)?;
    let sizes = paintings::paintings(&data, &synchronized)?;
    fs::write(out.join("paintings.rs"), sizes)?;
    let configuration = configuration(&packets, &data, &synchronized, &built_in)?;
    fs::write(out.join("configuration.bin"), &configuration)?;
    println!("configuration.bin: {} bytes", configuration.len());
    let recipes = recipes(&packets, &survival, &built_in)?;
    fs::write(out.join("recipes.bin"), &recipes)?;
    println!("recipes.bin: {} bytes", recipes.len());
    Ok(())
}

fn json(path: &Path) -> Result<Value> {
    let text = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(serde_json::from_slice(&text)?)
}

/// Names of all JSON files in `folder` and below, relative to it and sorted.
fn json_files(folder: &Path) -> Result<Vec<String>> {
    fn visit(folder: &Path, prefix: &str, names: &mut Vec<String>) -> Result<()> {
        let entries = fs::read_dir(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
        for entry in entries {
            let path = entry?.path();
            let name = path.file_name().unwrap().to_str().ok_or("bad file name")?;
            if path.is_dir() {
                visit(&path, &format!("{prefix}{name}/"), names)?;
            } else if let Some(name) = name.strip_suffix(".json") {
                names.push(format!("{prefix}{name}"));
            }
        }
        Ok(())
    }
    let mut names = Vec::new();
    visit(folder, "", &mut names)?;
    names.sort();
    Ok(names)
}

/// Registries that are the same in every client, such as blocks and items.
fn built_in_registries(report: &Value) -> Result<Registries> {
    let mut registries = Registries::new();
    for (registry, contents) in report.as_object().ok_or("bad registries.json")? {
        let entries = contents["entries"].as_object().ok_or("bad registry")?;
        let mut names = vec![String::new(); entries.len()];
        for (name, entry) in entries {
            let id = entry["protocol_id"].as_u64().ok_or("no protocol_id")? as usize;
            *names.get_mut(id).ok_or("the IDs have gaps")? = short(name).to_owned();
        }
        registries.insert(short(registry).to_owned(), names);
    }
    Ok(registries)
}

fn short(name: &str) -> &str {
    name.strip_prefix("minecraft:").unwrap_or(name)
}

fn index(registries: &Registries, registry: &str, name: &str) -> Result<usize> {
    registries
        .get(registry)
        .and_then(|names| names.iter().position(|n| n == name))
        .ok_or_else(|| format!("{registry} has no {name}").into())
}

/// The source code of `ids.rs`.
fn ids(
    packets: &Value,
    blocks: &Value,
    synchronized: &Registries,
    built_in: &Registries,
) -> Result<String> {
    let constant = |name: &str| short(name).replace(['/', '.'], "_").to_uppercase();
    let mut code = format!(
        "// Generated by `codegen` from the reports of Minecraft {VERSION}. Do not edit.\n\n\
         /// The Minecraft version these numbers belong to.\n\
         pub const VERSION: &str = \"{VERSION}\";\n\
         pub const PROTOCOL: i32 = {PROTOCOL};\n\n\
         /// `configuration.bin` relies on this limit, so both come from here.\n\
         pub const COMPRESSION_THRESHOLD: usize = {COMPRESSION_THRESHOLD};\n\n"
    );

    code += "/// Packet IDs.\npub mod packet {\n";
    for (state, directions) in packets.as_object().ok_or("bad packets.json")? {
        writeln!(code, "    pub mod {state} {{")?;
        for (direction, packets) in directions.as_object().ok_or("bad packets.json")? {
            writeln!(code, "        pub mod {direction} {{")?;
            for (name, packet) in packets.as_object().ok_or("bad packets.json")? {
                let id = &packet["protocol_id"];
                writeln!(
                    code,
                    "            pub const {}: i32 = {id};",
                    constant(name)
                )?;
            }
            code += "        }\n";
        }
        code += "    }\n";
    }
    code += "}\n\n";

    code += "/// The default state of each block.\npub mod block {\n";
    let mut states = 0;
    for (name, block) in blocks.as_object().ok_or("bad blocks.json")? {
        let all = block["states"].as_array().ok_or("a block has no states")?;
        states += all.len();
        let default = all.iter().find(|s| s["default"] == true);
        let id = &default.ok_or("a block has no default state")?["id"];
        writeln!(code, "    pub const {}: u16 = {id};", constant(name))?;
    }
    for &(constant, block, property, value) in EXTRA_STATES {
        let states = blocks[format!("minecraft:{block}")]["states"].as_array();
        let mut states = states.ok_or("unknown block")?.iter();
        let id = &states
            .find(|s| s["properties"][property] == value)
            .ok_or("unknown state")?["id"];
        writeln!(code, "    /// `{block}` with `{property}={value}`.")?;
        writeln!(code, "    pub const {constant}: u16 = {id};")?;
    }
    writeln!(
        code,
        "}}\n\n/// Number of block states.\npub const BLOCK_STATES: u32 = {states};\n"
    )?;

    code += "/// The number of each item.\npub mod item {\n";
    for (id, name) in built_in["item"].iter().enumerate() {
        writeln!(code, "    pub const {}: u16 = {id};", constant(name))?;
    }
    code += "}\n\n/// The number of each effect.\npub mod effect {\n";
    let effects = &built_in["mob_effect"];
    for (id, name) in effects.iter().enumerate() {
        writeln!(code, "    pub const {}: u8 = {id};", constant(name))?;
    }
    let names: Vec<_> = effects
        .iter()
        .map(|name| format!("{:?}", short(name)))
        .collect();
    writeln!(
        code,
        "    pub static NAMES: [&str; {}] = [{}];",
        names.len(),
        names.join(", "),
    )?;
    code += "}\n\n/// Numbers of entries in registries.\n";
    code += "pub mod registry {\n";
    for (name, registry, entry) in [
        ("DIMENSION_OVERWORLD", "dimension_type", "overworld"),
        ("CLOCK_OVERWORLD", "world_clock", "overworld"),
        ("DAMAGE_ARROW", "damage_type", "arrow"),
        ("DAMAGE_CACTUS", "damage_type", "cactus"),
        ("DAMAGE_CAMPFIRE", "damage_type", "campfire"),
        ("DAMAGE_CRAMMING", "damage_type", "cramming"),
        ("DAMAGE_DROWN", "damage_type", "drown"),
        ("DAMAGE_FALL", "damage_type", "fall"),
        ("DAMAGE_FALLING_ANVIL", "damage_type", "falling_anvil"),
        ("DAMAGE_HOT_FLOOR", "damage_type", "hot_floor"),
        ("DAMAGE_INDIRECT_MAGIC", "damage_type", "indirect_magic"),
        ("DAMAGE_IN_FIRE", "damage_type", "in_fire"),
        ("DAMAGE_IN_WALL", "damage_type", "in_wall"),
        ("DAMAGE_LAVA", "damage_type", "lava"),
        ("DAMAGE_MACE_SMASH", "damage_type", "mace_smash"),
        ("DAMAGE_MAGIC", "damage_type", "magic"),
        ("DAMAGE_MOB_ATTACK", "damage_type", "mob_attack"),
        ("DAMAGE_LIGHTNING_BOLT", "damage_type", "lightning_bolt"),
        ("DAMAGE_ON_FIRE", "damage_type", "on_fire"),
        ("DAMAGE_OUT_OF_WORLD", "damage_type", "out_of_world"),
        ("DAMAGE_PLAYER_ATTACK", "damage_type", "player_attack"),
        ("DAMAGE_PLAYER_EXPLOSION", "damage_type", "player_explosion"),
        ("DAMAGE_SPEAR", "damage_type", "spear"),
        ("DAMAGE_STARVE", "damage_type", "starve"),
        ("DAMAGE_THORNS", "damage_type", "thorns"),
        ("DAMAGE_THROWN", "damage_type", "thrown"),
        ("DAMAGE_TRIDENT", "damage_type", "trident"),
        ("DAMAGE_WITHER", "damage_type", "wither"),
        ("CAT_BLACK", "cat_variant", "black"),
        ("CAT_WHITE", "cat_variant", "white"),
        ("VARIANT_COLD", "cow_variant", "cold"),
        ("VARIANT_TEMPERATE", "cow_variant", "temperate"),
        ("VARIANT_WARM", "cow_variant", "warm"),
        ("WOLF_ASHEN", "wolf_variant", "ashen"),
        ("WOLF_WOODS", "wolf_variant", "woods"),
    ] {
        let id = index(synchronized, registry, entry)?;
        writeln!(code, "    pub const {name}: i32 = {id};")?;
    }
    for registry in ["chicken_variant", "pig_variant"] {
        if synchronized[registry] != synchronized["cow_variant"] {
            return Err("the variants of animals have different numbers".into());
        }
    }
    for (name, registry, entry) in [
        ("ATTRIBUTE_ARMOR", "attribute", "armor"),
        ("ATTRIBUTE_ATTACK_SPEED", "attribute", "attack_speed"),
        ("ATTRIBUTE_JUMP_STRENGTH", "attribute", "jump_strength"),
        ("ATTRIBUTE_MAX_HEALTH", "attribute", "max_health"),
        ("ATTRIBUTE_MOVEMENT_SPEED", "attribute", "movement_speed"),
        (
            "ATTRIBUTE_MINING_EFFICIENCY",
            "attribute",
            "mining_efficiency",
        ),
        (
            "ATTRIBUTE_MOVEMENT_EFFICIENCY",
            "attribute",
            "movement_efficiency",
        ),
        ("ATTRIBUTE_SNEAKING_SPEED", "attribute", "sneaking_speed"),
        (
            "ATTRIBUTE_SUBMERGED_MINING_SPEED",
            "attribute",
            "submerged_mining_speed",
        ),
        (
            "ATTRIBUTE_WATER_MOVEMENT_EFFICIENCY",
            "attribute",
            "water_movement_efficiency",
        ),
        (
            "COMPONENT_CHARGED_PROJECTILES",
            "data_component_type",
            "charged_projectiles",
        ),
        (
            "COMPONENT_CUSTOM_NAME",
            "data_component_type",
            "custom_name",
        ),
        ("COMPONENT_DAMAGE", "data_component_type", "damage"),
        (
            "COMPONENT_ENCHANTMENTS",
            "data_component_type",
            "enchantments",
        ),
        (
            "COMPONENT_GLINT",
            "data_component_type",
            "enchantment_glint_override",
        ),
        (
            "COMPONENT_REPAIR_COST",
            "data_component_type",
            "repair_cost",
        ),
        (
            "COMPONENT_STORED_ENCHANTMENTS",
            "data_component_type",
            "stored_enchantments",
        ),
        ("COMPONENT_FIREWORKS", "data_component_type", "fireworks"),
        ("COMPONENT_INSTRUMENT", "data_component_type", "instrument"),
        (
            "COMPONENT_PAINTING",
            "data_component_type",
            "painting/variant",
        ),
        (
            "COMPONENT_POTION_CONTENTS",
            "data_component_type",
            "potion_contents",
        ),
        ("DATA_CAMPFIRE", "block_entity_type", "campfire"),
        ("DATA_HANGING_SIGN", "block_entity_type", "hanging_sign"),
        ("DATA_SIGN", "block_entity_type", "sign"),
        ("ENTITY_ARROW", "entity_type", "arrow"),
        ("ENTITY_ARMOR_STAND", "entity_type", "armor_stand"),
        ("ENTITY_GLOW_ITEM_FRAME", "entity_type", "glow_item_frame"),
        ("ENTITY_ITEM_FRAME", "entity_type", "item_frame"),
        ("ENTITY_LEASH_KNOT", "entity_type", "leash_knot"),
        ("ENTITY_PAINTING", "entity_type", "painting"),
        ("ENTITY_BAMBOO_RAFT", "entity_type", "bamboo_raft"),
        ("ENTITY_ACACIA_BOAT", "entity_type", "acacia_boat"),
        ("ENTITY_BIRCH_BOAT", "entity_type", "birch_boat"),
        ("ENTITY_CHERRY_BOAT", "entity_type", "cherry_boat"),
        ("ENTITY_DARK_OAK_BOAT", "entity_type", "dark_oak_boat"),
        ("ENTITY_JUNGLE_BOAT", "entity_type", "jungle_boat"),
        ("ENTITY_MANGROVE_BOAT", "entity_type", "mangrove_boat"),
        ("ENTITY_OAK_BOAT", "entity_type", "oak_boat"),
        ("ENTITY_PALE_OAK_BOAT", "entity_type", "pale_oak_boat"),
        ("ENTITY_POPLAR_BOAT", "entity_type", "poplar_boat"),
        ("ENTITY_SPRUCE_BOAT", "entity_type", "spruce_boat"),
        ("ENTITY_CAT", "entity_type", "cat"),
        ("ENTITY_CHICKEN", "entity_type", "chicken"),
        ("ENTITY_COD", "entity_type", "cod"),
        ("ENTITY_COW", "entity_type", "cow"),
        ("ENTITY_CREEPER", "entity_type", "creeper"),
        ("ENTITY_DROWNED", "entity_type", "drowned"),
        ("ENTITY_EGG", "entity_type", "egg"),
        ("ENTITY_ENDER_PEARL", "entity_type", "ender_pearl"),
        (
            "ENTITY_EXPERIENCE_BOTTLE",
            "entity_type",
            "experience_bottle",
        ),
        ("ENTITY_ENDERMAN", "entity_type", "enderman"),
        ("ENTITY_EXPERIENCE_ORB", "entity_type", "experience_orb"),
        ("ENTITY_FALLING_BLOCK", "entity_type", "falling_block"),
        ("ENTITY_FIREWORK_ROCKET", "entity_type", "firework_rocket"),
        ("ENTITY_FISHING_BOBBER", "entity_type", "fishing_bobber"),
        ("ENTITY_FOX", "entity_type", "fox"),
        ("ENTITY_GOAT", "entity_type", "goat"),
        ("ENTITY_HORSE", "entity_type", "horse"),
        ("ENTITY_HUSK", "entity_type", "husk"),
        ("ENTITY_ITEM", "entity_type", "item"),
        ("ENTITY_LIGHTNING_BOLT", "entity_type", "lightning_bolt"),
        ("ENTITY_PARCHED", "entity_type", "parched"),
        ("ENTITY_PIG", "entity_type", "pig"),
        ("ENTITY_PLAYER", "entity_type", "player"),
        ("ENTITY_POLAR_BEAR", "entity_type", "polar_bear"),
        ("ENTITY_RABBIT", "entity_type", "rabbit"),
        ("ENTITY_SALMON", "entity_type", "salmon"),
        ("ENTITY_SHEEP", "entity_type", "sheep"),
        ("ENTITY_SKELETON", "entity_type", "skeleton"),
        ("ENTITY_SNOWBALL", "entity_type", "snowball"),
        ("ENTITY_SPIDER", "entity_type", "spider"),
        ("ENTITY_SPLASH_POTION", "entity_type", "splash_potion"),
        ("ENTITY_LINGERING_POTION", "entity_type", "lingering_potion"),
        (
            "ENTITY_AREA_EFFECT_CLOUD",
            "entity_type",
            "area_effect_cloud",
        ),
        ("ENTITY_SPECTRAL_ARROW", "entity_type", "spectral_arrow"),
        ("ENTITY_SQUID", "entity_type", "squid"),
        ("ENTITY_STRAY", "entity_type", "stray"),
        ("ENTITY_TNT", "entity_type", "tnt"),
        ("ENTITY_TRIDENT", "entity_type", "trident"),
        ("ENTITY_WITCH", "entity_type", "witch"),
        ("ENTITY_WOLF", "entity_type", "wolf"),
        ("ENTITY_IRON_GOLEM", "entity_type", "iron_golem"),
        ("ENTITY_SNOW_GOLEM", "entity_type", "snow_golem"),
        ("ENTITY_ZOMBIE", "entity_type", "zombie"),
        ("MENU_ANVIL", "menu", "anvil"),
        ("MENU_GRINDSTONE", "menu", "grindstone"),
        ("MENU_BLAST_FURNACE", "menu", "blast_furnace"),
        ("MENU_BREWING_STAND", "menu", "brewing_stand"),
        ("MENU_CHEST", "menu", "generic_9x3"),
        ("MENU_CRAFTING", "menu", "crafting"),
        ("MENU_DOUBLE_CHEST", "menu", "generic_9x6"),
        ("MENU_ENCHANTMENT", "menu", "enchantment"),
        ("MENU_FURNACE", "menu", "furnace"),
        ("MENU_HOPPER", "menu", "hopper"),
        ("MENU_SMITHING", "menu", "smithing"),
        ("MENU_SMOKER", "menu", "smoker"),
        ("MENU_STONECUTTER", "menu", "stonecutter"),
        ("PARTICLE_BUBBLE", "particle_type", "bubble"),
        ("PARTICLE_DAMAGE", "particle_type", "damage_indicator"),
        ("PARTICLE_ENTITY_EFFECT", "particle_type", "entity_effect"),
        ("PARTICLE_EXPLOSION", "particle_type", "explosion_emitter"),
        ("PARTICLE_FISHING", "particle_type", "fishing"),
        ("PARTICLE_GUST", "particle_type", "gust_emitter_large"),
        ("PARTICLE_NOTE", "particle_type", "note"),
        ("PARTICLE_POOF", "particle_type", "poof"),
        ("PARTICLE_SMOKE", "particle_type", "smoke"),
        ("PARTICLE_SOUL", "particle_type", "soul"),
        ("PARTICLE_SPLASH", "particle_type", "splash"),
        ("PARTICLE_SQUID_INK", "particle_type", "squid_ink"),
        ("PARTICLE_SWEEP", "particle_type", "sweep_attack"),
        ("SHOWS_EMPTY", "slot_display", "empty"),
        ("SHOWS_ANY_FUEL", "slot_display", "any_fuel"),
        ("SHOWS_ITEM", "slot_display", "item"),
        ("SHOWS_STACK", "slot_display", "item_stack"),
        ("SHOWS_ITEMS", "slot_display", "tag"),
        ("RECIPE_SHAPED", "recipe_display", "crafting_shaped"),
        ("RECIPE_SHAPELESS", "recipe_display", "crafting_shapeless"),
        ("RECIPE_FURNACE", "recipe_display", "furnace"),
    ] {
        let id = index(built_in, registry, entry)?;
        writeln!(code, "    pub const {name}: i32 = {id};")?;
    }
    for name in SOUNDS {
        let id = index(built_in, "sound_event", name)?;
        let name = name.split_once('.').ok_or("bad sound")?.1;
        let name = constant(name);
        writeln!(code, "    pub const SOUND_{name}: i32 = {id};")?;
    }
    code += "}\n\n/// Numbers of the biomes.\npub mod biome {\n";
    for (id, name) in synchronized["worldgen/biome"].iter().enumerate() {
        writeln!(code, "    pub const {}: u8 = {id};", constant(name))?;
    }
    code += "}\n";
    Ok(code)
}

/// Every packet of the configuration phase, ready to send with compression turned on.
///
/// The client has the contents of the registries itself (in its "core" data pack), so only the
/// names are sent. Their order decides the numeric IDs. Tags always have to be sent.
fn configuration(
    packets: &Value,
    data: &Path,
    synchronized: &Registries,
    built_in: &Registries,
) -> Result<Vec<u8>> {
    let id = |name: &str| -> Result<i32> {
        let packet = &packets["configuration"]["clientbound"][format!("minecraft:{name}")];
        let id = packet["protocol_id"].as_i64();
        Ok(id.ok_or_else(|| format!("no packet {name}"))? as i32)
    };
    let mut out = Vec::new();

    let mut brand = packet(id("custom_payload")?);
    string(&mut brand, "minecraft:brand");
    string(&mut brand, "McMultiPotato");
    frame(&mut out, &brand);

    let mut features = packet(id("update_enabled_features")?);
    int(&mut features, 1);
    string(&mut features, "minecraft:vanilla");
    frame(&mut out, &features);

    let mut packs = packet(id("select_known_packs")?);
    int(&mut packs, 1);
    for part in ["minecraft", "core", VERSION] {
        string(&mut packs, part);
    }
    frame(&mut out, &packs);

    for &registry in SYNCHRONIZED {
        let mut contents = packet(id("registry_data")?);
        string(&mut contents, &format!("minecraft:{registry}"));
        let names = &synchronized[registry];
        int(&mut contents, names.len());
        for name in names {
            string(&mut contents, &format!("minecraft:{name}"));
            contents.push(0); // the client takes the rest from its own data pack
        }
        frame(&mut out, &contents);
    }

    let mut tags = packet(id("update_tags")?);
    let tagged: Vec<(&String, &Vec<String>, PathBuf)> = built_in
        .iter()
        .chain(synchronized)
        .map(|(registry, names)| (registry, names, data.join("tags").join(registry)))
        .filter(|(_, _, folder)| folder.is_dir())
        .collect();
    int(&mut tags, tagged.len());
    for (registry, names, folder) in tagged {
        string(&mut tags, &format!("minecraft:{registry}"));
        let tag_names = json_files(&folder)?;
        int(&mut tags, tag_names.len());
        for tag in tag_names {
            string(&mut tags, &format!("minecraft:{tag}"));
            let mut entries = BTreeSet::new();
            resolve_tag(&folder, &tag, names, &mut entries)?;
            int(&mut tags, entries.len());
            for entry in entries {
                int(&mut tags, entry);
            }
        }
    }
    println!("tags: {} bytes before compression", tags.len());
    frame(&mut out, &tags);

    frame(&mut out, &packet(id("finish_configuration")?));
    Ok(out)
}

/// What clients have to know about recipes: which items fit into furnaces and smithing tables, and
/// what stonecutters make.
fn recipes(packets: &Value, survival: &Survival, built_in: &Registries) -> Result<Vec<u8>> {
    let id = &packets["play"]["clientbound"]["minecraft:update_recipes"]["protocol_id"];
    let mut contents = packet(id.as_i64().ok_or("no packet update_recipes")? as i32);
    let accepted = survival.accepted()?;
    int(&mut contents, accepted.len());
    for (place, items) in accepted {
        string(&mut contents, &format!("minecraft:{place}"));
        int(&mut contents, items.len());
        for item in items {
            int(&mut contents, item);
        }
    }
    let ways = built_in["slot_display"].iter();
    let as_stack = ways.clone().position(|way| way == "item_stack");
    let as_stack = as_stack.ok_or("no way to show a stack")?;
    let cuts = survival.cuts()?;
    int(&mut contents, cuts.len());
    for [item, result, count] in cuts {
        int(&mut contents, 1 + 1); // a list of one item, not a tag
        int(&mut contents, item);
        int(&mut contents, as_stack);
        int(&mut contents, result);
        int(&mut contents, count);
        contents.extend([0, 0]); // nothing special about it
    }
    println!("recipes: {} bytes before compression", contents.len());
    let mut out = Vec::new();
    frame(&mut out, &contents);
    Ok(out)
}

/// Adds the numeric IDs of everything in `tag`, including the tags it refers to.
fn resolve_tag(
    folder: &Path,
    tag: &str,
    names: &[String],
    entries: &mut BTreeSet<usize>,
) -> Result<()> {
    let file = json(&folder.join(format!("{tag}.json")))?;
    for value in file["values"].as_array().ok_or("a tag has no values")? {
        let (name, required) = match value {
            Value::String(name) => (name.as_str(), true),
            other => (
                other["id"].as_str().ok_or("a tag entry has no ID")?,
                other["required"] != false,
            ),
        };
        if let Some(inner) = name.strip_prefix('#') {
            resolve_tag(folder, short(inner), names, entries)?;
        } else if let Some(id) = names.iter().position(|n| n == short(name)) {
            entries.insert(id);
        } else if required {
            return Err(format!("tag {tag} refers to the unknown entry {name}").into());
        }
    }
    Ok(())
}

fn packet(id: i32) -> Vec<u8> {
    let mut packet = Vec::new();
    int(&mut packet, id as usize);
    packet
}

/// Adds a VarInt.
fn int(out: &mut Vec<u8>, mut value: usize) {
    while value >= 0x80 {
        out.push(value as u8 | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
}

fn string(out: &mut Vec<u8>, text: &str) {
    int(out, text.len());
    out.extend(text.as_bytes());
}

/// Adds `packet` to the stream in the format used once compression is on.
fn frame(out: &mut Vec<u8>, packet: &[u8]) {
    let mut body = Vec::new();
    if packet.len() < COMPRESSION_THRESHOLD {
        int(&mut body, 0);
        body.extend(packet);
    } else {
        int(&mut body, packet.len());
        body.extend(miniz_oxide::deflate::compress_to_vec_zlib(packet, 10));
    }
    int(out, body.len());
    out.extend(body);
}
