//! Makes the tables for survival mode: items and tools, what blocks drop, and recipes.

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write as _,
    fs,
    path::Path,
};

use serde_json::{Value, json};

use crate::{Registries, Result, VERSION, index, json as read, json_files, resolve_tag, short};

/// The reports about survival mode, and names of items and blocks.
pub struct Survival<'a> {
    /// From `Facts.java`.
    facts: Value,
    /// The components of every item.
    components: Vec<Value>,
    data: &'a Path,
    built_in: &'a Registries,
    /// The groups of blocks that tools differ on.
    groups: Vec<BTreeSet<usize>>,
    /// The groups each block is in, one bit each.
    memberships: Vec<u32>,
    items: String,
}

impl<'a> Survival<'a> {
    pub fn read(
        reports: &Path,
        data: &'a Path,
        built_in: &'a Registries,
        states: &Value,
    ) -> Result<Self> {
        let folder = reports.join("reports/minecraft/components/item");
        let components = built_in["item"].iter().map(|name| {
            let item = read(&folder.join(format!("{name}.json")))?;
            Ok(item["components"].clone())
        });
        let mut survival = Self {
            facts: read(&reports.join("facts.json"))?,
            components: components.collect::<Result<_>>()?,
            data,
            built_in,
            groups: Vec::new(),
            memberships: vec![0; built_in["block"].len()],
            items: String::new(),
        };
        survival.items = survival.make_items(states)?;
        Ok(survival)
    }

    /// The source code of `items.rs`.
    pub fn items(&self) -> &str {
        &self.items
    }

    fn item(&self, name: &str) -> Result<usize> {
        index(self.built_in, "item", short(name))
    }

    /// Resolves the name of an entry, a tag that starts with `#`, or a list of them.
    fn entries(&self, registry: &str, names: &Value) -> Result<BTreeSet<usize>> {
        let mut entries = BTreeSet::new();
        let list = names.as_array().map_or(std::slice::from_ref(names), |l| l);
        for name in list {
            let name = name.as_str().ok_or("bad name")?;
            if let Some(tag) = name.strip_prefix('#') {
                let folder = self.data.join("tags").join(registry);
                resolve_tag(&folder, short(tag), &self.built_in[registry], &mut entries)?;
            } else {
                entries.insert(index(self.built_in, registry, short(name))?);
            }
        }
        Ok(entries)
    }

    /// What happens to whoever eats something.
    fn effects(&self, all: &Value) -> Result<String> {
        let mut rows = Vec::new();
        for row in all.as_array().into_iter().flatten() {
            let kind = |name: &Value| {
                let name = short(name.as_str().ok_or("bad effect")?);
                Ok::<_, Box<dyn std::error::Error>>(format!("effect::{}", name.to_uppercase()))
            };
            let mut add = |kind: &str, level: u64, ticks: &Value, share: f64| {
                let percent = (share * 100.0).round();
                rows.push(format!(
                    "Given {{ kind: {kind}, level: {level}, ticks: {ticks}, percent: {percent} }}"
                ));
            };
            match short(row["type"].as_str().ok_or("no type")?) {
                "apply_effects" => {
                    let share = row["probability"].as_f64().unwrap_or(1.0);
                    for effect in row["effects"].as_array().into_iter().flatten() {
                        let level = 1 + effect["amplifier"].as_u64().unwrap_or(0);
                        add(&kind(&effect["id"])?, level, &effect["duration"], share);
                    }
                }
                "remove_effects" => add(&kind(&row["effects"])?, 0, &json!(0), 1.0),
                "clear_all_effects" => add("ALL_EFFECTS", 0, &json!(0), 1.0),
                "teleport_randomly" => add("AWAY", 0, &json!(0), 1.0),
                other => return Err(format!("{other} is new").into()),
            }
        }
        Ok(rows.join(", "))
    }

    fn make_items(&mut self, states: &Value) -> Result<String> {
        let mut tools = vec!["Tool { speed: 1.0, wear: 1, rules: &[], changes: &[] }".to_owned()];
        let mut changes = BTreeMap::new();
        let mut kinds: Vec<String> = Vec::new();
        let mut kind_of = Vec::new();
        let mut spears = Vec::new();
        let swords = self.entries("item", &Value::from("#minecraft:swords"))?;
        for (name, item) in self.built_in["item"].iter().zip(self.components.clone()) {
            let get = |component: &str| &item[format!("minecraft:{component}")];
            let mut kind = get("block_transformer").as_str().map(short);
            if let Some(kind) = kind {
                changes.insert(kind.to_uppercase(), self.changes(kind, states)?);
            }
            if name == "honeycomb" {
                kind = Some("wax");
                changes.insert("WAX".into(), self.waxing(states)?);
            }
            let tool = self.tool(get("tool"), kind)?;
            let tool = tools.iter().position(|t| *t == tool).unwrap_or_else(|| {
                tools.push(tool);
                tools.len() - 1
            });
            let slot = match get("equippable")["slot"].as_str() {
                Some("head") => 5,
                Some("chest") => 6,
                Some("legs") => 7,
                Some("feet") => 8,
                Some("offhand") => 45,
                _ => 0,
            };
            let sound = match get("equippable").is_object() {
                true => {
                    let name = get("equippable")["equip_sound"].as_str();
                    let name = name.map_or("item.armor.equip_generic", short);
                    index(self.built_in, "sound_event", name)?
                }
                false => 0,
            };
            let food = &get("food");
            // Players drink these like food, but only for what they do.
            let drink = json!({ "nutrition": 0, "can_always_eat": true });
            let is_drink = matches!(name.as_str(), "milk_bucket" | "potion");
            let food = if is_drink { &drink } else { food };
            let food = if food.is_object() {
                let effects = self.effects(&get("consumable")["on_consume_effects"])?;
                let seconds = get("consumable")["consume_seconds"].as_f64().unwrap_or(1.6);
                let leftover = match get("use_remainder")["id"].as_str() {
                    Some(name) => self.item(name)?,
                    None => 0,
                };
                format!(
                    "Some(Food {{ nutrition: {}, saturation: {:?}, always: {}, ticks: {}, leftover: {leftover}, effects: &[{effects}] }})",
                    food["nutrition"],
                    food["saturation"].as_f64().unwrap_or(0.0) as f32,
                    food["can_always_eat"].as_bool().unwrap_or(false),
                    seconds * 20.0,
                )
            } else {
                "None".into()
            };
            let full_name = format!("minecraft:{name}");
            // What it is good for in a fight.
            let is_sword = swords.contains(&kind_of.len());
            let mut special: Vec<_> = [
                (is_sword, "SWEEPS"),
                (get("blocks_attacks").is_object(), "BLOCKS"),
                (
                    get("weapon")["disable_blocking_for_seconds"].is_number(),
                    "DISARMS",
                ),
                (
                    get("damage_resistant")["types"] == "#minecraft:is_fire",
                    "FIREPROOF",
                ),
            ]
            .into_iter()
            .filter_map(|(applies, name)| applies.then_some(name))
            .collect();
            if special.is_empty() {
                special.push("0");
            }
            let leftover = match self.facts["crafting_leftovers"][&full_name].as_str() {
                Some(name) => self.item(name)?,
                None if name.ends_with("_bucket") => self.item("bucket")?, // of powder snow
                None => 0,
            };
            // How much it changes what a player can do, in tenths.
            let worn = (5..9).contains(&slot);
            let attribute = |name: &str| {
                let place = match worn {
                    true => &get("equippable")["slot"],
                    false => &Value::from("mainhand"),
                };
                let all = get("attribute_modifiers").as_array().into_iter().flatten();
                let name = format!("minecraft:{name}");
                let own = all.filter(|a| a["type"] == *name && a["slot"] == *place);
                let sum: f64 = own.filter_map(|a| a["amount"].as_f64()).sum();
                (sum * 10.0).round() as i32
            };
            if get("kinetic_weapon").is_object() {
                spears.push(self.spear(kind_of.len(), &item)?);
            }
            const HITS_PER_SECOND: i32 = 40;
            let weapon = get("weapon");
            let hit_wear = match weapon.is_object() {
                true => weapon["item_damage_per_attack"].as_u64().unwrap_or(1),
                false => 0,
            };
            let kind = format!(
                "Item {{ most: {}, durability: {}, slot: {slot}, tool: {tool}, damage: {}, pace: {}, hit_wear: {hit_wear}, armour: {}, toughness: {}, steadiness: {}, special: {}, sound: {sound}, leftover: {leftover}, fuel: {}, food: {food} }}",
                get("max_stack_size").as_u64().unwrap_or(64),
                get("max_damage").as_u64().unwrap_or(0),
                u8::try_from(attribute("attack_damage"))?,
                u8::try_from(HITS_PER_SECOND + attribute("attack_speed"))?,
                attribute("armor") / 10,
                attribute("armor_toughness") / 10,
                attribute("knockback_resistance"),
                special.join(" | "),
                self.burn_time(get("cooking_fuel"))?,
            );
            let index = kinds.iter().position(|k| *k == kind).unwrap_or_else(|| {
                kinds.push(kind);
                kinds.len() - 1
            });
            kind_of.push(u8::try_from(index)?.to_string());
        }

        let mut code = format!(
            "// Generated by `codegen` from the reports of Minecraft {VERSION}. Do not edit.\n\n\
             use crate::{{generated::ids::effect, items::{{ALL_EFFECTS, AWAY, Change as C, Food, Given, Item, Rule as R, Tool, Way::*, special::*}}, spears::Spear}};\n\n\
             /// The kind of each item, an index into [`KINDS`].\n\
             #[rustfmt::skip]\n\
             pub static KIND_OF: [u8; {}] = [\n",
            kind_of.len(),
        );
        for line in kind_of.chunks(24) {
            writeln!(code, "    {},", line.join(", "))?;
        }
        let changes = changes
            .iter()
            .map(|(name, rows)| (name.as_str(), "C", rows));
        let tables = [
            ("KINDS", "Item", &kinds),
            ("TOOLS", "Tool", &tools),
            ("SPEARS", "Spear", &spears),
        ];
        for (name, kind, rows) in tables.into_iter().chain(changes) {
            writeln!(
                code,
                "];\n\n#[rustfmt::skip]\npub static {name}: [{kind}; {}] = [",
                rows.len()
            )?;
            rows.iter()
                .try_for_each(|row| writeln!(code, "    {row},"))?;
        }
        let compost = self.compost()?;
        writeln!(
            code,
            "];\n\n/// Items that composters take, and how likely each one adds a layer, in percent.\n#[rustfmt::skip]\npub static COMPOST: [(u16, u8); {}] = [",
            compost.len()
        )?;
        for line in compost.chunks(12) {
            writeln!(code, "    {},", line.join(", "))?;
        }
        code += "];\n";
        println!("{} kinds of items, {} tools", kinds.len(), tools.len());
        Ok(code)
    }

    /// What someone can do with a spear.
    fn spear(&self, id: usize, item: &Value) -> Result<String> {
        let spear = &item["minecraft:kinetic_weapon"];
        let limit = |what: &str, speed: &str| {
            let rules = &spear[format!("{what}_conditions")];
            let ticks = rules["max_duration_ticks"].as_u64();
            Ok::<_, &str>((
                ticks.ok_or("no limit")?,
                rules[speed].as_f64().ok_or("no speed")?,
            ))
        };
        let (harms, harms_from) = limit("damage", "min_relative_speed")?;
        let (throws, throws_from) = limit("knockback", "min_speed")?;
        let (unseats, unseats_from) = limit("dismount", "min_speed")?;
        // These are constants in `spears.rs`.
        if (harms_from, throws_from) != (4.6, 5.1) {
            return Err("spears need another speed".into());
        }
        let stab = &item["minecraft:piercing_weapon"];
        let sounds = [&stab["sound"], &stab["hit_sound"], &spear["sound"]].map(|name| {
            index(
                self.built_in,
                "sound_event",
                short(name.as_str().unwrap_or("")),
            )
        });
        let sounds = sounds.into_iter().collect::<Result<Vec<_>>>()?;
        Ok(format!(
            "Spear {{ item: {id}, delay: {}, harms: {harms}, throws: {throws}, unseats: {unseats}, unseats_from: {unseats_from:?}, harm: {:?}, stab: {}, sounds: {sounds:?} }}",
            spear["delay_ticks"],
            spear["damage_multiplier"].as_f64().ok_or("no harm")?,
            item["minecraft:attack_animation"]["duration"],
        ))
    }

    /// The source code for a tool, whose rules refer to groups of blocks.
    fn tool(&mut self, tool: &Value, changes: Option<&str>) -> Result<String> {
        let mut rules = Vec::new();
        for rule in tool["rules"].as_array().into_iter().flatten() {
            let blocks = self.entries("block", &rule["blocks"])?;
            let group = match self.groups.iter().position(|g| *g == blocks) {
                Some(group) => group,
                None => {
                    for &block in &blocks {
                        self.memberships[block] |= 1 << self.groups.len();
                    }
                    self.groups.push(blocks);
                    self.groups.len() - 1
                }
            };
            assert!(group < 32, "too many groups of blocks");
            rules.push(format!(
                "R({group}, {:?}, {:?})",
                rule["speed"].as_f64().map(|s| s as f32),
                rule["correct_for_drops"].as_bool(),
            ));
        }
        Ok(format!(
            "Tool {{ speed: {:?}, wear: {}, rules: &[{}], changes: {} }}",
            tool["default_mining_speed"].as_f64().unwrap_or(1.0),
            tool["damage_per_block"].as_u64().unwrap_or(1),
            rules.join(", "),
            changes.map_or("&[]".into(), |name| format!("&{}", name.to_uppercase())),
        ))
    }

    /// What a kind of tool turns blocks into when it is used on them.
    fn changes(&self, kind: &str, states: &Value) -> Result<Vec<String>> {
        let table = read(&self.data.join(format!("block_transformer/{kind}.json")))?;
        let mut rows = Vec::new();
        for group in list(&table) {
            if group["item_damage_per_use"] != 1 {
                return Err(format!("{kind} wears out in an unknown way").into());
            }
            let has_roots = match group["loot"].as_str() {
                None => false,
                Some("minecraft:till/rooted_dirt") => true,
                other => return Err(format!("{kind} gives {other:?}").into()),
            };
            let from_below = group["disallowed_faces"] != json!(["down"]);
            for rule in list(&group["block_state_provider"]["rules"]) {
                let (block, open) = match list(&rule["if_true"]["predicates"]) {
                    [] => (&rule["if_true"], false),
                    [block, above]
                        if above["offset"] == json!([0, 1, 0])
                            && above["tag"] == "minecraft:air" =>
                    {
                        (block, true)
                    }
                    _ => return Err(format!("{kind} has an unknown condition").into()),
                };
                let blocks = match block["tag"].as_str() {
                    Some(tag) => self.entries("block", &json!(format!("#{tag}")))?,
                    None => self.entries("block", &block["blocks"])?,
                };
                let new = &rule["then"];
                let is_alike = new["type"] == "minecraft:copy_properties";
                let new = if is_alike { &new["source"] } else { new };
                let new_block = &states[new["id"].as_str().ok_or("no block")?];
                let mut new_states = list(&new_block["states"]).iter();
                let new_state = match &new["properties"] {
                    _ if is_alike => new_states.next(),
                    Value::Null => new_states.find(|state| state["default"] == true),
                    properties => new_states.find(|state| state["properties"] == *properties),
                };
                let to = &new_state.ok_or("no such state")?["id"];
                let way = match (is_alike, open, has_roots) {
                    (true, false, false) => "Alike",
                    (false, true, false) => "Open",
                    (false, false, true) => "Roots",
                    _ => return Err(format!("{kind} changes blocks in an unknown way").into()),
                };
                if open == from_below {
                    return Err(format!("{kind} works from unexpected sides").into());
                }
                for block in blocks {
                    let old = &states[format!("minecraft:{}", self.built_in["block"][block])];
                    if is_alike && old["properties"] != new_block["properties"] {
                        return Err(format!("{kind}: the properties differ").into());
                    }
                    rows.push(format!("C({}, {to}, {way})", old["states"][0]["id"]));
                }
            }
        }
        Ok(rows)
    }

    /// The blocks that wax protects.
    fn waxing(&self, states: &Value) -> Result<Vec<String>> {
        let waxed = self.facts["waxed"].as_object().ok_or("no waxed blocks")?;
        let rows = waxed.iter().map(|(from, to)| {
            let (from, to) = (&states[from], &states[to.as_str().ok_or("no block")?]);
            if from["properties"] != to["properties"] {
                return Err("the properties of a waxed block differ".into());
            }
            let first = |block: &Value| block["states"][0]["id"].clone();
            Ok(format!("C({}, {}, Alike)", first(from), first(to)))
        });
        rows.collect()
    }

    /// Items that composters take, and how likely each one adds a layer, in percent.
    fn compost(&self) -> Result<Vec<String>> {
        let mut rows = Vec::new();
        for (item, components) in self.components.iter().enumerate() {
            let Some(layers) = components["minecraft:compostable"]["layers"].as_str() else {
                continue;
            };
            let chance = match short(layers) {
                "compostable/low" => 30,
                "compostable/low_medium" => 50,
                "compostable/medium" => 65,
                "compostable/medium_high" => 85,
                "compostable/always_add_one" => 100,
                other => return Err(format!("unknown compost {other}").into()),
            };
            let table = self.data.join("context_int_provider");
            let table: Value = match chance {
                100 => json!(1),
                _ => read(&table.join(format!("{}.json", short(layers))))?["default"].clone(),
            };
            let expected =
                json!([{"data": 1, "weight": chance}, {"data": 0, "weight": 100 - chance}]);
            if chance < 100 && table["distribution"] != expected {
                return Err(format!("{layers} is unusual").into());
            }
            rows.push(format!("({item}, {chance})"));
        }
        Ok(rows)
    }

    /// The name of what a note block sounds like on top of a block, or below one of the heads.
    pub fn instrument(&self, block: &str) -> Result<&str> {
        let name = self.facts["instruments"][format!("minecraft:{block}")].as_str();
        Ok(name.ok_or("no instrument")?)
    }

    /// What each state of a block offers to the blocks around it, one bit for each fact.
    pub fn sides(&self, states: &[Value]) -> Result<Vec<u16>> {
        let all = list(&self.facts["sides"]);
        let sides = states.iter().map(|state| {
            let id = state["id"].as_u64().ok_or("no ID")?;
            let bits = all.get(id as usize).and_then(Value::as_u64);
            Ok(bits.ok_or("no sides")? as u16)
        });
        sides.collect()
    }

    /// For how many ticks an item keeps a furnace burning.
    fn burn_time(&self, fuel: &Value) -> Result<u64> {
        let Some(time) = fuel["burn_time"].as_str() else {
            return Ok(0);
        };
        if fuel["speed_multiplier"] != "minecraft:cooking/speed_default" {
            return Err("a fuel with an unusual speed".into());
        }
        let folder = self.data.join("context_int_provider");
        let time = read(&folder.join(format!("{}.json", short(time))))?;
        // Blast furnaces and smokers halve it, and are twice as fast.
        if time["right"]["on_true"] != "minecraft:cooking/fast_burn_time_reduction_factor" {
            return Err("a fuel with an unusual time".into());
        }
        Ok(time["left"].as_u64().ok_or("no time")?)
    }

    /// Whether a block is whole and lets nothing through, so that a chest below stays closed.
    pub fn is_opaque(&self, block: &str) -> bool {
        self.is_listed("conductors", block)
    }

    /// Whether no light from above gets through a block.
    pub fn gives_shade(&self, block: &str) -> bool {
        self.is_listed("shades", block)
    }

    pub fn is_listed(&self, fact: &str, block: &str) -> bool {
        let names = list(&self.facts[fact]);
        names
            .iter()
            .any(|name| *name == format!("minecraft:{block}"))
    }

    /// How easily fire spreads to a block, and how fast it burns down.
    pub fn burning(&self, block: &str) -> (u64, u64) {
        let odds = &self.facts["burning"][format!("minecraft:{block}")];
        let odd = |i: usize| odds[i].as_u64().unwrap_or(0);
        (odd(0), odd(1))
    }

    /// How a block gets along with water and lava: the sides that let them through, one bit for
    /// each, whether it can be waterlogged, and whether they wash it away.
    pub fn fluids(&self, block: &str) -> Result<(u64, bool, bool)> {
        let fact = &self.facts["fluids"][format!("minecraft:{block}")];
        let (sides, holds, washed) = (fact[0].as_u64(), fact[1].as_bool(), fact[2].as_bool());
        Ok(sides
            .zip(holds)
            .zip(washed)
            .map(|((sides, holds), washed)| (sides, holds, washed))
            .ok_or("no facts about fluids")?)
    }

    /// The blocks that each picky plant can stand on. Those that only hang somewhere are left out.
    pub fn supports(&self) -> Result<BTreeMap<String, BTreeSet<String>>> {
        let supports = self.facts["supports"].as_object().ok_or("no supports")?;
        let names = |value| {
            let names = list(value).iter().filter_map(Value::as_str);
            names.map(|name| short(name).to_owned()).collect()
        };
        let all = supports
            .iter()
            .map(|(name, on)| (short(name).to_owned(), names(on)));
        Ok(all
            .filter(|(_, on): &(_, BTreeSet<_>)| !on.is_empty())
            .collect())
    }

    /// The states that give light, as source code.
    pub fn lights(&self) -> Result<Vec<String>> {
        let rows = self.facts["lights"].as_array().ok_or("no lights")?;
        Ok(rows
            .iter()
            .map(|row| format!("({}, {}, {})", row[0], row[1], row[2]))
            .collect())
    }

    /// How high the things are that stand on a block, or 0 if they fall through it.
    pub fn height(&self, block: &str) -> Result<f64> {
        let height = &self.facts["heights"][format!("minecraft:{block}")];
        Ok(height.as_f64().ok_or("no height")?)
    }

    /// The fields of a block that matter for breaking it, and whether it needs a tool.
    pub fn block(
        &self,
        number: usize,
        report: &Value,
        lists: &mut DropLists,
    ) -> Result<(String, bool)> {
        let name = &self.built_in["block"][number];
        let full_name = format!("minecraft:{name}");
        let hardness = self.facts["hardness"][&full_name].as_f64();
        let hardness = match hardness.ok_or("no hardness")? {
            ..0.0 => "NONE".into(),
            hardness => format!("{}", (hardness * 100.0).round()),
        };
        let resistance = self.facts["resistances"][&full_name].as_f64();
        let resistance = (resistance.ok_or("no resistance")? * 10.0).round();
        let needs_tool = self.facts["needs_tool"].as_array();
        let needs_tool = needs_tool.is_some_and(|l| l.iter().any(|n| *n == *full_name));
        let table = self.data.join(format!("loot_table/blocks/{name}.json"));
        let drops = if table.exists() {
            self.drops(&full_name, report, &read(&table)?)
                .map_err(|e| format!("drops of {name}: {e}"))?
        } else {
            Vec::new()
        };
        let drops = match drops.as_slice() {
            [] => "Drops::NOTHING".into(),
            [row] if row.is_plain() => format!("Drops::one({})", row.item),
            rows => format!("Drops::rows({}, {})", lists.place_of(rows), rows.len()),
        };
        let groups = self.memberships[number];
        let code = format!(
            "hardness: {hardness}, resistance: {}, groups: {groups}, drops: {drops}",
            resistance.min(255.0)
        );
        Ok((code, needs_tool))
    }

    /// What a block drops, without enchantments and explosions.
    fn drops(&self, block: &str, report: &Value, table: &Value) -> Result<Vec<Row>> {
        let mut rows = Vec::new();
        for pool in list(&table["pools"]) {
            let Some(condition) = Condition::new(&pool["condition"], report)? else {
                continue;
            };
            let first = rows.len();
            for entry in list(&pool["entries"]) {
                let mut own = Vec::new();
                self.entry(entry, &condition, report, &mut own)?;
                for row in &mut own {
                    modify(row, &pool["modifier"])?;
                }
                rows.extend(own);
            }
            // Only one row of each pool applies, unless they are parts of one stack.
            for (i, row) in rows[first..].iter_mut().enumerate() {
                row.otherwise = i > 0 && !row.is_part;
            }
        }
        if rows.iter().any(|row| row.item == 0) {
            return Err(format!("{block} drops air").into());
        }
        Ok(rows)
    }

    fn entry(
        &self,
        entry: &Value,
        condition: &Condition,
        report: &Value,
        rows: &mut Vec<Row>,
    ) -> Result<()> {
        let Some(own) = Condition::new(&entry["condition"], report)? else {
            return Ok(());
        };
        let condition = condition.and(&own);
        match entry["type"].as_str().map(short) {
            Some("alternatives") => {
                for child in list(&entry["children"]) {
                    self.entry(child, &condition, report, rows)?;
                    if rows.last().is_some_and(|row| row.condition == condition) {
                        break; // the others never get a chance
                    }
                }
            }
            Some("item") => {
                let item = self.item(entry["name"].as_str().ok_or("no name")?)?;
                let row = Row {
                    item,
                    least: 1,
                    condition,
                    ..Row::default()
                };
                // Counts that depend on the state become rows of their own.
                let mut plain = row.clone();
                let mut parts = Vec::new();
                for modifier in list(&entry["modifier"]) {
                    let Some(when) = Condition::new(&modifier["condition"], report)? else {
                        continue;
                    };
                    if when == Condition::default() {
                        if modifier["add"] != true {
                            modify(&mut plain, modifier)?;
                        }
                        continue;
                    }
                    let mut part = row.clone();
                    part.condition = part.condition.and(&when);
                    part.is_part = modifier["add"] == true;
                    if !part.is_part {
                        modify(&mut part, modifier)?;
                    }
                    parts.push(part);
                }
                let only_parts = parts.iter().any(|part| part.is_part);
                rows.extend(parts);
                if !only_parts {
                    rows.push(plain);
                }
            }
            // The pieces of a decorated pot. All of them are bricks, because there are no sherds.
            Some("dynamic") => rows.push(Row {
                item: self.item("minecraft:brick")?,
                least: 4,
                condition,
                ..Row::default()
            }),
            other => return Err(format!("unknown entry {other:?}").into()),
        }
        Ok(())
    }

    /// Everything that recipes use as an ingredient and that stands for more than one item: what it is,
    /// and its name. Clients know these names, which are shorter than long lists.
    fn ingredient_tags(&self, recipes: &[Value]) -> Result<(Vec<BTreeSet<usize>>, Vec<String>)> {
        let (mut sets, mut names) = (Vec::new(), Vec::new());
        for recipe in recipes {
            let keys = recipe["key"].as_object().into_iter();
            let others = ["ingredient", "input", "material"].map(|name| &recipe[name]);
            let all = (keys.flat_map(|keys| keys.values()))
                .chain(list(&recipe["ingredients"]))
                .chain(others);
            for name in all.filter_map(Value::as_str) {
                let items = self.entries("item", &Value::from(name))?;
                if items.len() > 1 && !sets.contains(&items) {
                    sets.push(items);
                    names.push(short(name.trim_start_matches('#')).to_owned());
                }
            }
        }
        Ok((sets, names))
    }

    /// The source code of `recipes.rs`.
    pub fn recipes(&self) -> Result<String> {
        let folder = self.data.join("recipe");
        let names = json_files(&folder)?;
        let read_one = |name: &String| read(&folder.join(format!("{name}.json")));
        let all: Vec<Value> = names.iter().map(read_one).collect::<Result<_>>()?;
        let usual = |recipe: &&Value| {
            let kind = recipe["type"].as_str().map(short).unwrap_or("");
            let is_cooking = matches!(kind, "smelting" | "blasting" | "smoking");
            is_cooking
                || kind.starts_with("crafting_") && !recipe["result"]["components"].is_object()
        };
        let in_book: Vec<Value> = all.iter().filter(usual).cloned().collect();
        let (mut sets, tags) = self.ingredient_tags(&in_book)?;
        // Each pair of a group and a category in the recipe book has a number. Groups come first.
        let code = |recipe: &Value| {
            let group = recipe["group"].as_str().unwrap_or("");
            let station = match recipe["type"].as_str().map(short) {
                Some("smelting") => "furnace",
                Some("blasting") => "blast_furnace",
                Some("smoking") => "smoker",
                _ => "crafting",
            };
            let category = match recipe["category"].as_str().unwrap_or("misc") {
                "building" => "building_blocks",
                other => other,
            };
            (
                group.is_empty(),
                group.to_owned(),
                format!("{station}_{category}"),
            )
        };
        let codes: BTreeSet<_> = in_book.iter().map(code).collect();
        let code = |recipe: &Value| -> Result<u16> {
            let code = code(recipe);
            let number = codes.iter().position(|other| *other == code);
            Ok(number.ok_or("unknown group")? as u16)
        };
        let mut ingredient = |names: &Value| -> Result<u16> {
            let items = self.entries("item", names)?;
            if items.len() == 1 {
                return Ok(*items.first().unwrap() as u16);
            }
            let set = sets.iter().position(|s| *s == items).unwrap_or_else(|| {
                sets.push(items);
                sets.len() - 1
            });
            Ok(SETS_FROM + set as u16)
        };
        let mut shaped: BTreeMap<(usize, usize), Vec<Vec<u16>>> = BTreeMap::new();
        let mut shapeless: BTreeMap<usize, Vec<Vec<u16>>> = BTreeMap::new();
        let mut shaped_codes: BTreeMap<(usize, usize), Vec<u16>> = BTreeMap::new();
        let mut shapeless_codes: BTreeMap<usize, Vec<u16>> = BTreeMap::new();
        let mut cooking = Vec::new();
        let mut cooked: BTreeMap<usize, (usize, u8, u8)> = BTreeMap::new();
        let cuts = self.cuts()?;
        let mut upgrades = Vec::new();
        let mut left_out = BTreeMap::new();
        for (name, recipe) in names.iter().zip(&all) {
            let kind = recipe["type"].as_str().map(short).ok_or("no type")?;
            let result = &recipe["result"];
            let start = || -> Result<Vec<u16>> {
                let item = self.item(result["id"].as_str().ok_or("no result")?)?;
                let count = result["count"].as_u64().unwrap_or(1);
                Ok(vec![item as u16, count as u16])
            };
            let has_components = result["components"].is_object();
            match kind {
                "crafting_shaped" if !has_components => {
                    let pattern: Vec<&[u8]> = list(&recipe["pattern"])
                        .iter()
                        .filter_map(|line| line.as_str().map(str::as_bytes))
                        .collect();
                    let key = |x: usize, y: usize| pattern[y].get(x).filter(|&&c| c != b' ');
                    let filled = |x: usize, y: usize| key(x, y).is_some();
                    let rows: Vec<_> = (0..pattern.len())
                        .filter(|&y| (0..3).any(|x| filled(x, y)))
                        .collect();
                    let columns: Vec<_> = (0..3)
                        .filter(|&x| rows.iter().any(|&y| filled(x, y)))
                        .collect();
                    let (first_x, last_x) = (columns[0], columns[columns.len() - 1]);
                    let (first_y, last_y) = (rows[0], rows[rows.len() - 1]);
                    let mut row = start()?;
                    let places =
                        (first_y..=last_y).flat_map(|y| (first_x..=last_x).map(move |x| (x, y)));
                    for (x, y) in places {
                        row.push(match key(x, y) {
                            Some(&key) => ingredient(&recipe["key"][char::from(key).to_string()])?,
                            None => 0,
                        });
                    }
                    let size = (last_x - first_x + 1, last_y - first_y + 1);
                    shaped.entry(size).or_default().push(row);
                    shaped_codes.entry(size).or_default().push(code(recipe)?);
                }
                "crafting_shapeless" if !has_components => {
                    let mut row = start()?;
                    for names in list(&recipe["ingredients"]) {
                        row.push(ingredient(names)?);
                    }
                    let count = row.len() - 2;
                    shapeless.entry(count).or_default().push(row);
                    shapeless_codes
                        .entry(count)
                        .or_default()
                        .push(code(recipe)?);
                }
                "crafting_transmute" if recipe["material_count"].is_null() => {
                    let mut row = start()?;
                    row.push(ingredient(&recipe["input"])?);
                    row.push(ingredient(&recipe["material"])?);
                    shapeless.entry(2).or_default().push(row);
                    shapeless_codes.entry(2).or_default().push(code(recipe)?);
                }
                "smelting" | "blasting" | "smoking" | "campfire_cooking" => {
                    let time = if kind == "campfire_cooking" { 600 } else { 200 };
                    if recipe["cookingtime"] != time || start()?[1] != 1 || has_components {
                        return Err(format!("{name} is unusual").into());
                    }
                    let way = match kind {
                        "smelting" => 1,
                        "blasting" => 2,
                        "smoking" => 4,
                        _ => 8,
                    };
                    let result = start()?[0].into();
                    let points = recipe["experience"].as_f64().unwrap_or(0.0) * 100.0;
                    if points > u8::MAX.into() {
                        return Err(format!("{name} is worth too much").into());
                    }
                    let points = points.round() as u8;
                    if way < 8 {
                        let item = ingredient(&recipe["ingredient"])?;
                        cooking.push(format!("({item}, {way}, {}),", code(recipe)?));
                    }
                    for item in self.entries("item", &recipe["ingredient"])? {
                        let entry = cooked.entry(item).or_insert((result, 0, points));
                        if (entry.0, entry.2) != (result, points) || entry.1 & way != 0 {
                            return Err(format!("{name} contradicts another recipe").into());
                        }
                        entry.1 |= way;
                    }
                }
                "stonecutting" if !has_components => {}
                "brewing" => {} // see `potions`
                "smithing_transform" if !has_components => {
                    let [template, material] = ["template", "addition"]
                        .map(|name| self.entries("item", &recipe[name]).unwrap_or_default());
                    let is_usual = template.iter().eq([&self.item(UPGRADE)?])
                        && material.iter().eq([&self.item("netherite_ingot")?]);
                    if !is_usual || start()?[1] != 1 {
                        return Err(format!("{name} is unusual").into());
                    }
                    for item in self.entries("item", &recipe["base"])? {
                        upgrades.push([item as u16, start()?[0]]);
                    }
                }
                _ => *left_out.entry(kind.to_owned()).or_insert(0) += 1,
            }
        }
        println!("recipes left out: {left_out:?}");

        let mut code = format!(
            "// Generated by `codegen` from the reports of Minecraft {VERSION}. Do not edit.\n\n\
             /// Ingredients from here on are not items, but indexes into [`SETS`].\n\
             pub const SETS_FROM: u16 = {SETS_FROM};\n\n\
             /// Ingredients that can be different items, in ascending order. The first ones are [`TAGS`].\n\
             #[rustfmt::skip]\n\
             pub static SETS: [&[u16]; {}] = [\n",
            sets.len()
        );
        for set in &sets {
            let items: Vec<_> = set.iter().map(usize::to_string).collect();
            writeln!(code, "    &[{}],", items.join(", "))?;
        }
        write!(
            code,
            "];\n\n\
             /// The names of the first [`SETS`].\n\
             #[rustfmt::skip]\n\
             pub static TAGS: [&str; {}] = [\n",
            tags.len()
        )?;
        for name in tags {
            writeln!(code, "    {name:?},")?;
        }
        let table = |recipes: Option<&Vec<Vec<u16>>>| {
            let recipes = recipes.into_iter().flatten().map(|recipe| {
                let numbers: Vec<_> = recipe.iter().map(u16::to_string).collect();
                format!("\n        {},", numbers.join(", "))
            });
            format!("&[{}]", recipes.collect::<String>())
        };
        code += "];\n\n\
             /// Recipes where the place matters, by width and height. Each consists of the result, how\n\
             /// many of it, and the ingredients from left to right and from top to bottom.\n\
             #[rustfmt::skip]\n\
             pub static SHAPED: [[&[u16]; 3]; 3] = [\n";
        for width in 1..=3 {
            code += "    [\n";
            for height in 1..=3 {
                writeln!(code, "    {},", table(shaped.get(&(width, height))))?;
            }
            code += "    ],\n";
        }
        code += "];\n\n\
             /// Recipes where the place does not matter, by the number of ingredients.\n\
             #[rustfmt::skip]\n\
             pub static SHAPELESS: [&[u16]; 10] = [\n";
        for count in 0..10 {
            writeln!(code, "    {},", table(shapeless.get(&count)))?;
        }
        write!(
            code,
            "];\n\n\
             /// What comes out of a furnace: the item that goes in, the result, where it works, and how\n\
             /// many hundredths of a point it is worth. It works in furnaces for 1, in blast furnaces\n\
             /// for 2, and in smokers for 4. Sorted by the first item.\n\
             #[rustfmt::skip]\n\
             pub static COOKED: [(u16, u16, u8, u8); {}] = [\n",
            cooked.len()
        )?;
        let cooked: Vec<_> = cooked
            .iter()
            .map(|(item, (result, ways, points))| format!("({item}, {result}, {ways}, {points}),"))
            .collect();
        for line in cooked.chunks(8) {
            writeln!(code, "    {}", line.join(" "))?;
        }
        write!(
            code,
            "];\n\n\
             /// What a stonecutter makes: the item, the result, and how many. Sorted by the item, and\n\
             /// then in the order that clients know from `recipes.bin`.\n\
             #[rustfmt::skip]\n\
             pub static CUTS: [(u16, u16, u8); {}] = [\n",
            cuts.len()
        )?;
        for line in cuts.chunks(8) {
            let line = line
                .iter()
                .map(|[item, result, count]| format!("({item}, {result}, {count}),"));
            writeln!(code, "    {}", line.collect::<Vec<_>>().join(" "))?;
        }
        write!(
            code,
            "];\n\n\
             /// What a smithing table turns into something better, with a template and netherite.\n\
             pub static UPGRADES: [(u16, u16); {}] = [\n",
            upgrades.len()
        )?;
        for [item, result] in upgrades {
            writeln!(code, "    ({item}, {result}),")?;
        }
        code += "];\n";
        write!(
            code,
            "\n/// What belongs together in the recipe book: the category of each group. Only the first\n\
             /// [`GROUPED`] are really groups.\n\
             pub const GROUPED: usize = {};\n\
             #[rustfmt::skip]\n\
             pub static GROUPS: [u8; {}] = [\n",
            codes.iter().filter(|code| !code.0).count(),
            codes.len()
        )?;
        for codes in codes.iter().collect::<Vec<_>>().chunks(24) {
            let category = |code: &&(bool, String, String)| -> Result<String> {
                let number = index(self.built_in, "recipe_book_category", &code.2)?;
                Ok(number.to_string())
            };
            let line: Vec<_> = codes.iter().map(category).collect::<Result<_>>()?;
            writeln!(code, "    {},", line.join(", "))?;
        }
        let sizes = (1..=3).flat_map(|width| (1..=3).map(move |height| (width, height)));
        let with_shape = sizes
            .filter_map(|size| shaped_codes.remove(&size))
            .flatten();
        let others = shapeless_codes.into_values().flatten();
        let book: Vec<_> = with_shape
            .chain(others)
            .map(|code| code.to_string())
            .collect();
        write!(
            code,
            "];\n\n\
             /// The place in [`GROUPS`] for everything in [`SHAPED`] and [`SHAPELESS`], one after the\n\
             /// other.\n\
             #[rustfmt::skip]\n\
             pub static BOOK: [u8; {}] = [\n",
            book.len()
        )?;
        for line in book.chunks(24) {
            writeln!(code, "    {},", line.join(", "))?;
        }
        write!(
            code,
            "];\n\n\
             /// The recipes for furnaces: the ingredient, where it works as in [`COOKED`], and the place\n\
             /// in [`GROUPS`].\n\
             #[rustfmt::skip]\n\
             pub static COOKING: [(u16, u8, u8); {}] = [\n",
            cooking.len()
        )?;
        for line in cooking.chunks(8) {
            writeln!(code, "    {}", line.join(" "))?;
        }
        code += "];\n";
        code += &self.repairs()?;
        let count = shaped.values().chain(shapeless.values()).map(Vec::len);
        println!("{} recipes, {} sets", count.sum::<usize>(), sets.len());
        Ok(code)
    }

    /// What anvils repair things with.
    fn repairs(&self) -> Result<String> {
        let mut rows: BTreeMap<BTreeSet<usize>, Vec<usize>> = BTreeMap::new();
        for (item, components) in self.components.iter().enumerate() {
            let materials = &components["minecraft:repairable"]["items"];
            if !materials.is_null() {
                let materials = self.entries("item", materials)?;
                rows.entry(materials).or_default().push(item);
            }
        }
        let mut code = format!(
            "\n/// What anvils repair: the items, and what they are made of.\n\
             #[rustfmt::skip]\n\
             pub static REPAIRS: [(&[u16], &[u16]); {}] = [\n",
            rows.len()
        );
        for (materials, items) in rows {
            let materials: Vec<_> = materials.into_iter().collect();
            writeln!(code, "    (&{items:?}, &{materials:?}),")?;
        }
        code += "];\n";
        Ok(code)
    }

    /// The items that can go into something, by the name that clients have for these places.
    pub fn accepted(&self) -> Result<BTreeMap<&'static str, BTreeSet<usize>>> {
        let folder = self.data.join("recipe");
        let mut accepted = BTreeMap::<_, BTreeSet<usize>>::new();
        for name in json_files(&folder)? {
            let recipe: Value = read(&folder.join(format!("{name}.json")))?;
            let kind = recipe["type"].as_str().map(short).ok_or("no type")?;
            if kind == "brewing" {
                for (place, part) in [("brewing_input", "input"), ("brewing_reagent", "reagent")] {
                    let items = self.entries("item", &recipe[part]["item"])?;
                    accepted.entry(place).or_default().extend(items);
                }
                continue;
            }
            let places: &[_] = match kind {
                "smelting" => &[("furnace_input", "ingredient")],
                "blasting" => &[("blast_furnace_input", "ingredient")],
                "smoking" => &[("smoker_input", "ingredient")],
                "campfire_cooking" => &[("campfire_input", "ingredient")],
                "smithing_transform" => &[
                    ("smithing_template", "template"),
                    ("smithing_base", "base"),
                    ("smithing_addition", "addition"),
                ],
                _ => &[],
            };
            for (place, part) in places {
                let items = self.entries("item", &recipe[part])?;
                accepted.entry(*place).or_default().extend(items);
            }
        }
        Ok(accepted)
    }

    /// What is in each potion, and how to brew them.
    fn potions(&self) -> Result<String> {
        let all = self.built_in["potion"].iter();
        let names: Vec<&str> = all.map(String::as_str).collect();
        let mut potions = Vec::new();
        for name in &names {
            let fact = &self.facts["potions"][format!("minecraft:{name}")];
            let mut effects = Vec::new();
            for effect in list(&fact[1]) {
                let kind = short(effect[0].as_str().ok_or("no effect")?).to_uppercase();
                let level = 1 + effect[1].as_u64().ok_or("no level")?;
                let ticks = &effect[2];
                effects.push(format!(
                    "Given {{ kind: effect::{kind}, level: {level}, ticks: {ticks}, percent: 100 }}"
                ));
            }
            let effects = effects.join(", ");
            potions.push(format!(
                "Potion {{ colour: {}, effects: &[{effects}] }}, // {name}",
                fact[0]
            ));
        }
        let potion = |contents: &Value| -> Result<usize> {
            let name = short(contents.as_str().ok_or("no potion")?);
            Ok(names
                .iter()
                .position(|&n| n == name)
                .ok_or("unknown potion")?)
        };
        let folder = self.data.join("recipe");
        // For each kind of bottle, what is brewed in it.
        let mut brews: BTreeMap<String, BTreeSet<(usize, usize, usize)>> = BTreeMap::new();
        let mut others: BTreeMap<(String, String, usize), BTreeSet<usize>> = BTreeMap::new();
        for name in json_files(&folder)? {
            let recipe: Value = read(&folder.join(format!("{name}.json")))?;
            if recipe["type"] != "minecraft:brewing" {
                continue;
            }
            let (input, output) = (&recipe["input"], &recipe["output"]);
            let added = self.item(recipe["reagent"]["item"].as_str().ok_or("no item")?)?;
            let before = potion(&input["potion_contents"]["potions"])?;
            let after = potion(&output["components"]["minecraft:potion_contents"]["potion"])?;
            let bottle = input["item"].as_str().ok_or("no bottle")?.to_owned();
            let new = output["id"].as_str().ok_or("no result")?.to_owned();
            if bottle == new {
                let own = brews.entry(bottle).or_default();
                own.insert((added, before, after));
            } else if before != after {
                return Err(format!("{name} changes too much").into());
            } else {
                others
                    .entry((bottle, new, added))
                    .or_default()
                    .insert(before);
            }
        }
        let rows = brews.first_key_value().ok_or("nothing to brew")?.1;
        if brews.values().any(|own| own != rows) {
            return Err("bottles differ in what can be brewed in them".into());
        }
        for ((bottle, new, _), own) in &others {
            let missing = (0..names.len()).filter(|number| !own.contains(number));
            let missing: Vec<_> = missing.map(|number| names[number]).collect();
            println!("from {bottle} to {new}: all but {missing:?}");
        }
        let mut code = format!(
            "// Generated by `codegen` from the reports of Minecraft {VERSION}. Do not edit.\n\n\
             use crate::{{generated::ids::effect, items::Given, potions::Potion}};\n\n\
             #[rustfmt::skip]\n\
             pub static POTIONS: [Potion; {}] = [\n",
            potions.len()
        );
        for potion in potions {
            writeln!(code, "    {potion}")?;
        }
        write!(
            code,
            "];\n\n\
             /// What is brewed: the item that is added, the number of the potion before, and the one\n\
             /// after. In ascending order.\n\
             #[rustfmt::skip]\n\
             pub static BREWS: [(u16, u8, u8); {}] = [\n",
            rows.len()
        )?;
        let rows: Vec<_> = rows
            .iter()
            .map(|(a, b, c)| format!("({a}, {b}, {c}),"))
            .collect();
        for line in rows.chunks(8) {
            writeln!(code, "    {}", line.join(" "))?;
        }
        code += "];\n";
        Ok(code)
    }

    /// What a stonecutter makes: the item, the result, and how many.
    pub fn cuts(&self) -> Result<Vec<[usize; 3]>> {
        let folder = self.data.join("recipe");
        let mut cuts = Vec::new();
        for name in json_files(&folder)? {
            let recipe: Value = read(&folder.join(format!("{name}.json")))?;
            if recipe["type"] != "minecraft:stonecutting" {
                continue;
            }
            let result = &recipe["result"];
            let count = result["count"].as_u64().unwrap_or(1) as usize;
            let result = self.item(result["id"].as_str().ok_or("no result")?)?;
            for item in self.entries("item", &recipe["ingredient"])? {
                cuts.push([item, result, count]);
            }
        }
        // Stays in the same order for each item, because clients choose a result by its number.
        cuts.sort_by_key(|cut| cut[0]);
        Ok(cuts)
    }

    pub fn write(&self, out: &Path) -> Result<()> {
        fs::write(out.join("items.rs"), self.items())?;
        fs::write(out.join("recipes.rs"), self.recipes()?)?;
        fs::write(out.join("potions.rs"), self.potions()?)?;
        Ok(())
    }
}

const SETS_FROM: u16 = 0x8000;
/// The template for things made of netherite.
const UPGRADE: &str = "netherite_upgrade_smithing_template";

/// A list, or a single value as a list of one. Nothing for a missing value.
fn list(value: &Value) -> &[Value] {
    match value {
        Value::Null => &[],
        Value::Array(list) => list,
        value => std::slice::from_ref(value),
    }
}

/// What the tool that breaks a block has to be.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Needs {
    #[default]
    Nothing,
    Shears,
    SilkTouch,
    NoSilkTouch,
    /// One of shears and silk touch.
    Either,
    Neither,
}

/// When something is dropped. By default always.
#[derive(Clone, Debug, PartialEq)]
struct Condition {
    /// Properties of the block, as arguments of `When`.
    states: Vec<String>,
    needs: Needs,
    /// Without the enchantment Fortune, and with its three levels.
    chances: [f64; 4],
}

impl Default for Condition {
    fn default() -> Self {
        Self {
            states: Vec::new(),
            needs: Needs::Nothing,
            chances: [1.0; 4],
        }
    }
}

impl Condition {
    /// `None` if it can never be true.
    fn new(condition: &Value, report: &Value) -> Result<Option<Self>> {
        let mut result = Self::default();
        for condition in list(condition) {
            if let Some(name) = condition.as_str() {
                match short(name) {
                    "tool/can_shear" => result.needs = Needs::Shears,
                    "tool/can_silk_touch" => result.needs = Needs::SilkTouch,
                    other => return Err(format!("unknown condition {other}").into()),
                }
                continue;
            }
            let chance = |value: &Value| value.as_f64().ok_or("no chance");
            match condition["type"].as_str().map(short) {
                // Nothing explodes here, and the only one who breaks blocks is a player.
                Some("survives_explosion" | "entity_properties") => {}
                Some("match_tool") => {}
                // Half of a tall plant. The other half drops nothing, so it is not dropped twice.
                Some("location_check") => {
                    if condition["offsetY"] != 1 {
                        return Ok(None);
                    }
                }
                Some("table_bonus") => {
                    for (i, product) in result.chances.iter_mut().enumerate() {
                        *product *= chance(&condition["chances"][i])?;
                    }
                }
                Some("random_chance") => {
                    let chance = chance(&condition["chance"])?;
                    result.chances = result.chances.map(|product| product * chance);
                }
                Some("match_block") => {
                    for (property, value) in condition["state"].as_object().into_iter().flatten() {
                        let value = value.as_str().ok_or("bad value")?;
                        result.states.push(when(report, property, value)?);
                    }
                }
                Some("all_of") => {
                    for term in list(&condition["terms"]) {
                        match Self::new(term, report)? {
                            Some(term) => result = result.and(&term),
                            None => return Ok(None),
                        }
                    }
                }
                Some("any_of") => {
                    let mut terms = Vec::new();
                    for term in list(&condition["terms"]) {
                        terms.extend(Self::new(term, report)?);
                    }
                    let needs = |needs| Self {
                        needs,
                        ..Self::default()
                    };
                    match terms.as_slice() {
                        [] => return Ok(None),
                        [a, b] if *a == needs(Needs::Shears) && *b == needs(Needs::SilkTouch) => {
                            result = result.and(&needs(Needs::Either));
                        }
                        [term] => result = result.and(term),
                        _ => return Err("a condition with several ways".into()),
                    }
                }
                Some("inverted") => match Self::new(&condition["term"], report)? {
                    None => {}
                    Some(term) if term == Self::default() => return Ok(None),
                    Some(term) => {
                        let needs = match term.needs {
                            Needs::Either if term.states.is_empty() => Needs::Neither,
                            Needs::SilkTouch if term.states.is_empty() => Needs::NoSilkTouch,
                            _ => return Err(format!("can't invert {term:?}").into()),
                        };
                        result = result.and(&Self { needs, ..term });
                    }
                },
                other => return Err(format!("unknown condition {other:?}").into()),
            }
        }
        Ok(Some(result))
    }

    fn and(&self, other: &Self) -> Self {
        Self {
            states: [&self.states[..], &other.states[..]].concat(),
            needs: match self.needs {
                Needs::Nothing => other.needs,
                needs => needs,
            },
            chances: std::array::from_fn(|i| self.chances[i] * other.chances[i]),
        }
    }
}

/// The source code that checks whether a property of a state has a value.
fn when(report: &Value, property: &str, value: &str) -> Result<String> {
    let values = &report["properties"][property];
    let values = values.as_array().ok_or("unknown property")?;
    let states = report["states"].as_array().ok_or("no states")?;
    let first = &states[0];
    // The state that only differs from the first one in this property.
    let second = states.iter().position(|state| {
        let properties = state["properties"].as_object().unwrap();
        properties.iter().all(|(name, value)| {
            let wanted = if name == property {
                &values[1]
            } else {
                &first["properties"][name]
            };
            value == wanted
        })
    });
    let stride = second.ok_or("no such state")?;
    let index = values.iter().position(|v| v == value);
    let index = index.ok_or("unknown value")?;
    Ok(format!("W({stride}, {}, {index})", values.len()))
}

/// The chances that Fortune changes, for its three levels, in 1/65535. `LUCKY` in `mining.rs` has to
/// be the same.
const LUCKY: [[u16; 3]; 6] = [
    [1456, 1638, 2185],
    [4096, 5461, 6554],
    [36044, 50462, 65535],
    [364, 410, 546],
    [9362, 16384, 65535],
    [1820, 2048, 2731],
];

/// One thing that a block can drop.
#[derive(Clone, Debug, Default)]
struct Row {
    item: usize,
    condition: Condition,
    /// This many, and up to `more` on top.
    least: i64,
    more: i64,
    /// The chance of each of `more`. If 0, all counts are equally likely.
    each: f64,
    /// What Fortune does to the count, as source code.
    luck: Option<String>,
    /// Never more than this.
    most: Option<i64>,
    otherwise: bool,
    is_part: bool,
}

/// The rows that say what blocks drop, one after the other, as source code. Blocks that drop the
/// same share them.
#[derive(Default)]
pub struct DropLists {
    pub rows: Vec<String>,
    /// What the state of a block has to be for some of the rows. Few lists are different.
    pub conditions: Vec<String>,
}

impl DropLists {
    /// Where these rows begin.
    fn place_of(&mut self, rows: &[Row]) -> usize {
        let rows: Vec<String> = rows.iter().map(|row| row.code(self)).collect();
        let mut known = self.rows.windows(rows.len());
        let place = known.position(|known| known == rows);
        place.unwrap_or_else(|| {
            let place = self.rows.len();
            self.rows.extend(rows);
            place
        })
    }

    fn condition(&mut self, states: &str) -> usize {
        let place = self.conditions.iter().position(|known| known == states);
        place.unwrap_or_else(|| {
            self.conditions.push(states.to_owned());
            self.conditions.len() - 1
        })
    }
}

impl Row {
    fn is_plain(&self) -> bool {
        let is_one = (self.least, self.more, &self.luck) == (1, 0, &None);
        self.condition == Condition::default() && is_one
    }

    fn code(&self, lists: &mut DropLists) -> String {
        let part = |share: f64| (share * 65535.0).round() as u16;
        let [chance, lucky @ ..] = self.condition.chances.map(part);
        let luck = match &self.luck {
            _ if lucky != [chance; 3] => {
                let number = LUCKY.iter().position(|chances| *chances == lucky);
                format!(
                    "Chance({})",
                    number.unwrap_or_else(|| panic!("new chances for Fortune: {lucky:?}"))
                )
            }
            Some(luck) => luck.clone(),
            None => "Nothing".to_owned(),
        };
        format!(
            "D {{ item: {}, least: {}, more: {}, each: {}, chance: {}, needs: N::{:?}, luck: L::{luck}, most: {}, when: {}, otherwise: {} }}",
            self.item,
            self.least,
            self.more,
            part(self.each),
            chance,
            self.condition.needs,
            self.most.unwrap_or(64),
            lists.condition(&self.condition.states.join(", ")),
            self.otherwise,
        )
    }
}

/// Applies what a table does to the number of items.
fn modify(row: &mut Row, modifiers: &Value) -> Result<()> {
    for modifier in list(modifiers) {
        match modifier["type"].as_str().map(short) {
            // There is no way to lose or copy anything yet.
            Some("explosion_decay" | "copy_components" | "copy_state") => {}
            Some("limit_count") => row.most = modifier["limit"]["max"].as_i64(),
            Some("set_count") => {
                let count = &modifier["count"];
                let number = |name: &str| count[name].as_f64().ok_or("bad count");
                match count["type"].as_str().map(short) {
                    None => row.least = count.as_f64().ok_or("bad count")? as i64,
                    Some("uniform") => {
                        row.least = number("min")? as i64;
                        row.more = number("max")? as i64 - row.least;
                    }
                    Some("binomial") => {
                        (row.least, row.more, row.each) = (0, number("n")? as i64, number("p")?);
                    }
                    other => return Err(format!("unknown count {other:?}").into()),
                }
            }
            Some("apply_bonus") => {
                let parameters = &modifier["parameters"];
                row.luck = Some(match modifier["formula"].as_str().map(short) {
                    Some("ore_drops") => "Times".to_owned(),
                    Some("uniform_bonus_count") => {
                        let more = parameters["bonusMultiplier"].as_i64();
                        format!("More({})", more.ok_or("no multiplier")?)
                    }
                    Some("binomial_with_bonus_count") => {
                        row.more = parameters["extra"].as_i64().ok_or("no extra")?;
                        row.each = parameters["probability"].as_f64().ok_or("no probability")?;
                        "Tries".to_owned()
                    }
                    other => return Err(format!("unknown formula {other:?}").into()),
                });
            }
            other => return Err(format!("unknown modifier {other:?}").into()),
        }
    }
    Ok(())
}
