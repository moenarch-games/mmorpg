//! Greyhaven's read-only content inventory and cross-domain coherence report (#1644, step 1 of
//! campaign #1568):
//!
//! ```sh
//! cargo run -p mmorpg-core --example content-coherence [-- --out docs/reviews/coherence/greyhaven.md]
//! ```
//!
//! Builds nothing of its own: it reads the zone's validated content (`greyhaven_vale::content()`,
//! the same value every host binds), the item catalog, the loot tables, the settlements' structure
//! tables and the presentation's chore table (`content/greyhaven/chores.json`, by NPC name), and
//! relates them through their real IDs. It prints Markdown to stdout, or writes it to `--out`.
//!
//! Findings are split in two. A *contradiction* is something the content says that cannot hold
//! for a player: a step no spawn can satisfy, an item a quest consumes that nothing grants, a
//! presentation row naming an NPC that does not exist, a vendor outside any settlement. A
//! *warning* is a design question the content cannot settle on its own (an outlier reward, an
//! orphan item, a wide level spread), for the owner to judge. What the loaders already refuse
//! (dangling names in tuning files, a spawn outside its area file's area, departures that strand
//! a quest, …) is listed as enforced and not checked again.
//!
//! The report is a view, not an authority: nothing here is edited or fed back into content.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::PathBuf;
use std::process::ExitCode;

use mmorpg_core::{
    CreatureTemplate, CreatureTemplateId, ItemId, LootOutcome, Npc, NpcId, NpcRole, Quest, QuestId,
    QuestObjective, ZoneContent, item_catalog, item_finds, item_template,
};
use mmorpg_greyhaven::greyhaven_vale::settlement_model::{self, Layer, PlaceKind, Sourced};
use mmorpg_greyhaven::greyhaven_vale::{self, cottages, settlements};
use mmorpg_greyhaven::{item_origin, item_value, loot_table, redbrand_depths};

const USAGE: &str = "usage: content-coherence [--out FILE]";

/// Creatures within this distance of an NPC's post are its neighbours in the settlement view.
const NEARBY_UNITS: i64 = 150 * 100;

/// A fight step whose nearest standing target is farther than this from the giver is flagged.
const FAR_TARGET_METRES: i64 = 500;

/// A reward or loot ratio this many times above or below the median is an outlier.
const OUTLIER_FACTOR: u64 = 3;

/// The settlement pilot's people (#1568).
const FENFORD_PEOPLE: [&str; 5] = [
    "Innkeeper Hob Ferris",
    "Miller Wynne",
    "Ferryman Osk",
    "Netter Ilsa",
    "Trader Maren",
];

/// The presentation's chore table, read by NPC name (`mmorpg-presentation/src/units/chores.rs`).
const CHORES: &str = include_str!("../../../content/greyhaven/chores.json");

fn main() -> ExitCode {
    mmorpg_greyhaven::install();
    let mut out = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match (arg.as_str(), args.next()) {
            ("--out", Some(path)) => out = Some(PathBuf::from(path)),
            _ => {
                eprintln!("{USAGE}");
                return ExitCode::from(2);
            }
        }
    }
    let report = Report::new().render();
    match out {
        Some(path) => match std::fs::write(&path, report) {
            Ok(()) => {
                eprintln!("wrote {}", path.display());
                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("{}: {error}", path.display());
                ExitCode::FAILURE
            }
        },
        None => {
            print!("{report}");
            ExitCode::SUCCESS
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum Class {
    Contradiction,
    Warning,
}

#[derive(Debug, Eq, Ord, PartialEq, PartialOrd)]
struct Finding {
    class: Class,
    domain: &'static str,
    text: String,
}

/// One settlement structure: its settlement, kind, footprint centre and size.
struct Structure {
    settlement: &'static str,
    kind: String,
    centre: [i32; 2],
    size: [i32; 2],
    /// The walk-in plan when a cottage replaced its box.
    walk_in: Option<String>,
}

struct Report {
    content: std::sync::Arc<ZoneContent>,
    depths: std::sync::Arc<ZoneContent>,
    npc_names: BTreeMap<NpcId, String>,
    templates: BTreeMap<CreatureTemplateId, CreatureTemplate>,
    structures: Vec<Structure>,
    chores: BTreeMap<String, ChoreDay>,
    sources: BTreeMap<ItemId, BTreeSet<String>>,
    findings: Vec<Finding>,
}

struct ChoreDay {
    work: Option<String>,
    errands: Vec<Option<String>>,
}

impl Report {
    fn new() -> Self {
        let content = greyhaven_vale::content();
        let depths = redbrand_depths::content();
        let npc_names = content
            .npcs()
            .iter()
            .map(|npc| (npc.id, npc.name.clone()))
            .collect();
        let templates = content
            .creature_templates()
            .iter()
            .chain(depths.creature_templates())
            .map(|template| (template.id, template.clone()))
            .collect();
        let mut report = Self {
            content,
            depths,
            npc_names,
            templates,
            structures: structures(),
            chores: chores(),
            sources: BTreeMap::new(),
            findings: Vec::new(),
        };
        report.sources = report.item_sources();
        report.check();
        report.findings.sort();
        report
    }

    fn npc(&self, id: NpcId) -> String {
        self.npc_names
            .get(&id)
            .cloned()
            .unwrap_or_else(|| format!("NPC {}", id.get()))
    }

    fn template(&self, id: CreatureTemplateId) -> String {
        self.templates
            .get(&id)
            .map_or_else(|| format!("template {}", id.get()), |t| t.name.clone())
    }

    fn quest_name(&self, id: QuestId) -> String {
        self.content
            .quest(id)
            .map_or_else(|| format!("quest {}", id.get()), |q| q.name.clone())
    }

    fn area_name(&self, [x, z]: [i32; 2]) -> String {
        greyhaven_vale::area_at(x, z)
            .map_or_else(|| "(no area)".to_owned(), |a| a.name().to_owned())
    }

    fn warn(&mut self, domain: &'static str, text: String) {
        self.findings.push(Finding {
            class: Class::Warning,
            domain,
            text,
        });
    }

    fn contradict(&mut self, domain: &'static str, text: String) {
        self.findings.push(Finding {
            class: Class::Contradiction,
            domain,
            text,
        });
    }

    /// Every way a character can come by each item, by item.
    fn item_sources(&self) -> BTreeMap<ItemId, BTreeSet<String>> {
        let mut sources: BTreeMap<ItemId, BTreeSet<String>> = BTreeMap::new();
        let mut add = |item: ItemId, source: String| {
            sources.entry(item).or_default().insert(source);
        };
        for zone in [&self.content, &self.depths] {
            for (template, table) in zone.loot_tables() {
                for outcome in table.outcomes() {
                    if let LootOutcome::Item { item, .. } = outcome {
                        add(*item, format!("loot: {}", self.template(*template)));
                    }
                }
            }
        }
        for (npc, stock) in self.content.vendors() {
            for offer in stock.offers() {
                let how = if offer.materials.is_empty() {
                    "vendor"
                } else {
                    "recipe"
                };
                add(offer.item, format!("{how}: {}", self.npc(*npc)));
            }
        }
        for quest in self.content.quests() {
            for &item in &quest.rewards.choices {
                add(item, format!("quest reward: {}", quest.name));
            }
            for supply in &quest.supplies {
                add(supply.item, format!("quest supply: {}", quest.name));
            }
            for option in &quest.decision {
                if let Some(item) = option.hands {
                    add(item, format!("quest decision: {}", quest.name));
                }
            }
            for objective in &quest.objectives {
                match *objective {
                    QuestObjective::Collect { item, source, .. } => {
                        add(item, format!("quest drop: {}", self.template(source)));
                    }
                    QuestObjective::Retrieve { item, .. }
                    | QuestObjective::Transcribe { item, .. } => {
                        add(item, format!("quest spot: {}", quest.name));
                    }
                    _ => {}
                }
            }
        }
        for cache in self.content.caches() {
            add(cache.item, format!("cache: {}", cache.name));
        }
        for node in self.content.gather_nodes() {
            add(node.item, "gathering".to_owned());
        }
        // Skinning a beast's corpse (#917), by its family.
        for spawn in self.content.creature_spawns() {
            if let Some(template) = self.templates.get(&spawn.template) {
                for &(item, _) in mmorpg_core::skin_yield(template.family) {
                    add(item, format!("skinning: {}", template.name));
                }
            }
        }
        // The Depths boss's chest (#404).
        if let Some(boss) = self
            .depths
            .depths_site()
            .and_then(|site| site.boss.as_ref())
        {
            let name = self.depths.creature_spawn(boss.creature).map_or_else(
                || "the Depths boss".to_owned(),
                |s| self.template(s.template),
            );
            for &item in &boss.pool {
                add(item, format!("boss chest: {name}"));
            }
        }
        // A find is a variant its base item rolls as when that drops (#918).
        for find in item_finds() {
            if let Some(base) = find.base {
                add(find.item, format!("find of {}", item_name(base)));
            }
        }
        sources
    }

    fn check(&mut self) {
        self.check_objectives();
        self.check_roles();
        self.check_vendors();
        self.check_chores();
        self.check_items();
        self.check_templates();
        self.check_quest_rewards();
        self.check_loot_values();
        self.check_level_spreads();
        self.check_equipment_budgets();
        self.check_solids();
        self.check_target_distances();
    }

    /// Every creature a step needs spawns somewhere, and every item a step consumes has a source.
    fn check_objectives(&mut self) {
        let spawned: BTreeSet<CreatureTemplateId> = self
            .content
            .creature_spawns()
            .iter()
            .chain(self.depths.creature_spawns())
            .map(|spawn| spawn.template)
            .collect();
        let mut found = Vec::new();
        for quest in self.content.quests() {
            for objective in &quest.objectives {
                let template = match *objective {
                    QuestObjective::Kill { template, .. }
                    | QuestObjective::DefeatWithLoan { template, .. }
                    | QuestObjective::Crush { template, .. }
                    | QuestObjective::Outflank { template, .. }
                    | QuestObjective::Collect {
                        source: template, ..
                    } => Some(template),
                    _ => None,
                };
                if let Some(template) = template
                    && !spawned.contains(&template)
                {
                    found.push((
                        Class::Contradiction,
                        format!(
                            "quest {} *{}* needs {} but no spawn of that template exists",
                            quest.id.get(),
                            quest.name,
                            self.template(template)
                        ),
                    ));
                }
                let consumed = match *objective {
                    QuestObjective::UseItem { item, .. } | QuestObjective::Lay { item, .. } => {
                        Some(item)
                    }
                    _ => None,
                };
                if let Some(item) = consumed
                    && !self.sources.contains_key(&item)
                {
                    found.push((
                        Class::Contradiction,
                        format!(
                            "quest {} *{}* consumes {} but nothing grants it",
                            quest.id.get(),
                            quest.name,
                            item_name(item)
                        ),
                    ));
                }
            }
        }
        for (class, text) in found {
            self.findings.push(Finding {
                class,
                domain: "quests",
                text,
            });
        }
    }

    /// An NPC's role marker matches what it does.
    fn check_roles(&mut self) {
        let vendors: BTreeSet<NpcId> = self.content.vendors().iter().map(|(npc, _)| *npc).collect();
        let quest_people: BTreeSet<NpcId> = self
            .content
            .quests()
            .iter()
            .flat_map(|quest| [quest.giver, quest.ender])
            .collect();
        let npcs: Vec<Npc> = self.content.npcs().to_vec();
        for npc in &npcs {
            let sells = vendors.contains(&npc.id);
            let quests = quest_people.contains(&npc.id);
            match npc.role {
                NpcRole::Vendor if !sells => self.contradict(
                    "npcs",
                    format!(
                        "{} (NPC {}) has the vendor role but no vendor file",
                        npc.name,
                        npc.id.get()
                    ),
                ),
                NpcRole::QuestGiver if !quests && !self.content.quest_npcs().contains(&npc.id) => {
                    self.warn(
                        "npcs",
                        format!(
                            "{} (NPC {}) has the quest-giver role but gives, ends and takes part in no quest",
                            npc.name,
                            npc.id.get()
                        ),
                    );
                }
                _ => {}
            }
            if sells && npc.role != NpcRole::Vendor {
                self.warn(
                    "npcs",
                    format!(
                        "{} (NPC {}) sells but its role is {}",
                        npc.name,
                        npc.id.get(),
                        npc.role.name()
                    ),
                );
            }
            if quests && !matches!(npc.role, NpcRole::QuestGiver) {
                self.warn(
                    "npcs",
                    format!(
                        "{} (NPC {}) gives or ends quests but its role is {}, so it shows no quest-giver role",
                        npc.name,
                        npc.id.get(),
                        npc.role.name()
                    ),
                );
            }
        }
    }

    /// Every vendor stands in a settlement or the Outpost.
    fn check_vendors(&mut self) {
        let towns: BTreeSet<&str> = settlements::AREAS
            .iter()
            .map(|(_, name, _)| *name)
            .chain(["Greyhaven Outpost"])
            .collect();
        let mut found = Vec::new();
        for (npc, _) in self.content.vendors() {
            let Some(person) = self.content.npc(*npc) else {
                continue;
            };
            let area = self.area_name(person.position);
            if !towns.contains(area.as_str()) {
                found.push(format!(
                    "{} (NPC {}) sells in {area}, which is no settlement",
                    person.name,
                    npc.get()
                ));
            }
        }
        for text in found {
            self.contradict("vendors", text);
        }
    }

    /// The presentation's chore rows name real routine residents and one chore per errand.
    fn check_chores(&mut self) {
        let by_name: BTreeMap<String, NpcId> = self
            .content
            .npcs()
            .iter()
            .map(|npc| (npc.name.clone(), npc.id))
            .collect();
        let mut found = Vec::new();
        for (name, day) in &self.chores {
            let Some(&id) = by_name.get(name) else {
                found.push((
                    Class::Contradiction,
                    format!("chores.json names {name}, who is no NPC"),
                ));
                continue;
            };
            match self.content.routine(id) {
                None => found.push((
                    Class::Contradiction,
                    format!("chores.json gives {name} a day, but {name} has no routine"),
                )),
                Some(routine) if routine.errands.len() != day.errands.len() => {
                    found.push((
                        Class::Contradiction,
                        format!(
                            "chores.json lists {} errand chore(s) for {name}, whose routine has {} errand(s)",
                            day.errands.len(),
                            routine.errands.len()
                        ),
                    ));
                }
                Some(_) => {}
            }
        }
        let unlisted: Vec<String> = self
            .content
            .routines()
            .iter()
            .map(|routine| self.npc(routine.npc))
            .filter(|name| !self.chores.contains_key(name))
            .collect();
        if !unlisted.is_empty() {
            found.push((
                Class::Warning,
                format!(
                    "{} routine resident(s) hold nothing at work or on errands (no chores row): {}",
                    unlisted.len(),
                    unlisted.join(", ")
                ),
            ));
        }
        for (class, text) in found {
            self.findings.push(Finding {
                class,
                domain: "routines",
                text,
            });
        }
    }

    /// Items nothing grants.
    fn check_items(&mut self) {
        let orphans: Vec<String> = item_catalog()
            .iter()
            .filter(|item| !self.sources.contains_key(&item.id))
            .map(|item| format!("{} ({})", item.name, item.id.get()))
            .collect();
        if !orphans.is_empty() {
            self.warn(
                "items",
                format!(
                    "{} catalog item(s) have no source in loot, vendors, recipes, quests, caches, gathering or finds (starter kit and code-granted items included): {}",
                    orphans.len(),
                    orphans.join(", ")
                ),
            );
        }
    }

    /// Creature templates no spawn uses.
    fn check_templates(&mut self) {
        let spawned: BTreeSet<CreatureTemplateId> = self
            .content
            .creature_spawns()
            .iter()
            .chain(self.depths.creature_spawns())
            .map(|spawn| spawn.template)
            .collect();
        let unused: Vec<String> = self
            .templates
            .values()
            .filter(|template| !spawned.contains(&template.id))
            .map(|template| format!("{} ({})", template.name, template.id.get()))
            .collect();
        if !unused.is_empty() {
            self.warn(
                "creatures",
                format!(
                    "{} creature template(s) have no spawn in Greyhaven or the Depths: {}",
                    unused.len(),
                    unused.join(", ")
                ),
            );
        }
    }

    /// Quests whose copper-equivalent reward per 100 experience is far from the median.
    fn check_quest_rewards(&mut self) {
        let rated: Vec<(u64, String)> = self
            .content
            .quests()
            .iter()
            .filter(|quest| quest.rewards.experience > 0)
            .map(|quest| {
                (
                    reward_value(quest) * 100 / u64::from(quest.rewards.experience),
                    format!("{} *{}*", quest.id.get(), quest.name),
                )
            })
            .collect();
        let Some(median) = median(rated.iter().map(|(rate, _)| *rate)) else {
            return;
        };
        let (high, low) = outliers(&rated, median);
        if !high.is_empty() {
            self.warn(
                "rewards",
                format!(
                    "quests paying over {OUTLIER_FACTOR}× the median {median} copper-equivalent per 100 XP (copper + best choice + best decision reward): {}",
                    high.join(", ")
                ),
            );
        }
        if !low.is_empty() {
            self.warn(
                "rewards",
                format!(
                    "quests paying under 1/{OUTLIER_FACTOR} of the median {median} copper-equivalent per 100 XP: {}",
                    low.join(", ")
                ),
            );
        }
    }

    /// Creatures whose expected loot value per level is far from the median.
    fn check_loot_values(&mut self) {
        let mut rated = Vec::new();
        for zone in [&self.content, &self.depths] {
            for (template, table) in zone.loot_tables() {
                let Some(creature) = self.templates.get(template) else {
                    continue;
                };
                let level = u64::from(creature.max_level.max(1));
                rated.push((
                    expected_loot(table) / level,
                    format!(
                        "{} ({}, level {}, {}{})",
                        creature.name,
                        template.get(),
                        creature.max_level,
                        cents(expected_loot(table)),
                        if creature.elite { ", elite" } else { "" }
                    ),
                ));
            }
        }
        let Some(median) = median(rated.iter().map(|(rate, _)| *rate)) else {
            return;
        };
        let (high, low) = outliers(&rated, median);
        if !high.is_empty() {
            self.warn(
                "loot",
                format!(
                    "creatures dropping over {OUTLIER_FACTOR}× the median {} expected copper-equivalent per level and kill: {}",
                    cents(median),
                    high.join(", ")
                ),
            );
        }
        if !low.is_empty() {
            self.warn(
                "loot",
                format!(
                    "creatures dropping under 1/{OUTLIER_FACTOR} of the median {} expected copper-equivalent per level and kill: {}",
                    cents(median),
                    low.join(", ")
                ),
            );
        }
    }

    /// Areas whose ordinary creatures span a wide level range.
    fn check_level_spreads(&mut self) {
        let bands = self.level_bands();
        for (area, band) in bands {
            if band.ordinary[1] >= band.ordinary[0].saturating_add(3) {
                let members: Vec<String> = band
                    .members
                    .iter()
                    .map(|(name, range)| format!("{name} {}", levels(*range)))
                    .collect();
                self.warn(
                    "levels",
                    format!(
                        "ordinary creatures in {area} span levels {}, with no authored band to say whether that is meant: {}",
                        levels(band.ordinary),
                        members.join(", ")
                    ),
                );
            }
        }
    }

    /// Equipment whose stat points per copper of value are far from the median.
    fn check_equipment_budgets(&mut self) {
        let rated: Vec<(u64, String)> = item_catalog()
            .iter()
            .filter(|item| item.slot.is_some())
            .filter_map(|item| {
                let value = u64::from(item_value(item.id)?.copper);
                let stats = item.stats;
                let points = u64::from(stats.stamina)
                    + u64::from(stats.strength)
                    + u64::from(stats.agility)
                    + u64::from(stats.intellect);
                (value > 0 && points > 0).then(|| {
                    (
                        points * 1_000 / value,
                        format!("{} ({points} points, {value} copper)", item.name),
                    )
                })
            })
            .collect();
        let Some(median) = median(rated.iter().map(|(rate, _)| *rate)) else {
            return;
        };
        let (high, low) = outliers(&rated, median);
        for (side, items) in [("over", high), ("under", low)] {
            if !items.is_empty() {
                self.warn(
                    "items",
                    format!(
                        "equipment with stat points per copper {side} {OUTLIER_FACTOR}× off the median (no authored power budget to compare against): {}",
                        items.join(", ")
                    ),
                );
            }
        }
    }

    /// Each area's creature levels, from its static and reserved spawns.
    fn level_bands(&self) -> BTreeMap<String, Band> {
        let mut bands: BTreeMap<String, Band> = BTreeMap::new();
        let rares: BTreeSet<_> = self.content.rares().iter().map(|r| r.creature).collect();
        for spawn in self.content.creature_spawns() {
            let Some(template) = self.templates.get(&spawn.template) else {
                continue;
            };
            if template.prop().is_some() {
                continue;
            }
            let [min, max] = spawn
                .levels
                .unwrap_or([template.min_level, template.max_level]);
            let special = template.elite
                || rares.contains(&spawn.id)
                || self.content.boss(template.id).is_some();
            let incident = !matches!(self.spawn_kind(spawn.id), "always" | "patrol" | "rare");
            let band = bands.entry(self.area_name(spawn.position)).or_insert(Band {
                ordinary: [u8::MAX, 0],
                special: [u8::MAX, 0],
                incident: [u8::MAX, 0],
                spawns: 0,
                members: BTreeMap::new(),
            });
            if !special && !incident {
                let member = band
                    .members
                    .entry(template.name.clone())
                    .or_insert([u8::MAX, 0]);
                *member = [member[0].min(min), member[1].max(max)];
            }
            let range = if special {
                &mut band.special
            } else if incident {
                &mut band.incident
            } else {
                &mut band.ordinary
            };
            range[0] = range[0].min(min);
            range[1] = range[1].max(max);
            band.spawns += 1;
        }
        bands
    }

    fn render(&self) -> String {
        let mut out = String::new();
        let contradictions = self
            .findings
            .iter()
            .filter(|f| f.class == Class::Contradiction)
            .count();
        let warnings = self.findings.len() - contradictions;
        let _ = writeln!(
            out,
            "# Greyhaven content coherence\n\n\
             Generated by `cargo run -p mmorpg-core --example content-coherence -- --out docs/reviews/coherence/greyhaven.md` \
             (#1644, step 1 of #1568); do not edit by hand. Content revision `{:016x}`.\n\n\
             A read-only view over the zone's validated content: every relation below is resolved through the IDs the \
             loaders produced, and nothing here is an authority or fed back into content. \
             **{contradictions} contradiction(s), {warnings} warning(s).** See [README.md](README.md) for how to read it.\n",
            self.content.revision()
        );
        self.render_owners(&mut out);
        self.render_enforced(&mut out);
        self.render_findings(&mut out);
        self.render_bands(&mut out);
        self.render_gaps(&mut out);
        self.render_fenford(&mut out);
        out
    }

    fn render_owners(&self, out: &mut String) {
        let c = &self.content;
        let structures = self.structures.len();
        let walk_in = self
            .structures
            .iter()
            .filter(|s| s.walk_in.is_some())
            .count();
        let placed_npcs = c.npcs().len() - c.quest_npcs().len().min(c.npcs().len());
        let rows: Vec<(String, usize, &str, &str)> = vec![
            (
                "Named areas".into(),
                greyhaven_vale::areas().areas().len(),
                "`content/greyhaven/areas.json` (generated by `authoring/areas.py`)",
                "`greyhaven_vale::areas`",
            ),
            (
                "NPCs".into(),
                c.npcs().len(),
                "`spawns/<area>.json` (placed); quest NPCs in Rust (`fenford.rs`, `hamlet_stories.rs`, `flock.rs`, `barrowdown.rs`, `downs.rs`)",
                "`greyhaven_vale/spawns.rs`, `units::npcs_with`",
            ),
            (
                "Routines".into(),
                c.routines().len(),
                "Rust: `greyhaven_vale/residents.rs`, `units.rs` (`routines`, `closed_at_night`)",
                "`ZoneContent::with_routines`",
            ),
            (
                "Chores (presentation)".into(),
                self.chores.len(),
                "`content/greyhaven/chores.json`, by NPC name; a migrated settlement's people from its settlement file",
                "`mmorpg-presentation/src/units/chores.rs`",
            ),
            (
                format!(
                    "Named places (in {} migrated settlement(s))",
                    settlement_model::committed().settlements.len()
                ),
                settlement_model::committed()
                    .settlements
                    .iter()
                    .map(|s| s.places.len())
                    .sum::<usize>(),
                "`settlements/<settlement>.json` (places by stable ID, people, geographic defaults), `archetypes.json`",
                "`greyhaven_vale/settlement_model.rs`",
            ),
            (
                "Regional settlement structures".into(),
                structures,
                "Rust table `settlements::SETTLEMENTS` (the hamlets in `farmland::BUILDINGS` and the Outpost in `layout.json` are not counted)",
                "`greyhaven_vale::settlements`, `cottages`",
            ),
            (
                format!("Walk-in houses (of {structures})"),
                walk_in,
                "Rust: `greyhaven_vale/cottages.rs`",
                "`cottages::cottages`",
            ),
            (
                "Creature templates".into(),
                self.templates.len(),
                "`creatures/<family>.json` (+ the Depths' in Rust)",
                "`greyhaven_vale/units.rs`",
            ),
            (
                "Creature spawns".into(),
                c.creature_spawns().len(),
                "`spawns/<area>.json`; incident and quest spawns in Rust modules",
                "`greyhaven_vale/spawns.rs`, `units::creature_spawns`",
            ),
            (
                "Loot tables".into(),
                c.loot_tables().len() + self.depths.loot_tables().len(),
                "`loot/<family>.json`",
                "`greyhaven_vale/economy.rs`",
            ),
            (
                "Items".into(),
                item_catalog().len(),
                "`items/<category>.json`",
                "`greyhaven_vale/items.rs`",
            ),
            (
                "Item finds".into(),
                item_finds().len(),
                "`items/finds.json`",
                "`greyhaven_vale/finds.rs`",
            ),
            (
                "Vendors".into(),
                c.vendors().len(),
                "`vendors/<npc>.json`",
                "`greyhaven_vale/economy.rs`",
            ),
            (
                "Quests".into(),
                c.quests().len(),
                "`quests/<chain>.json`",
                "`greyhaven_vale/quests.rs`",
            ),
            (
                "Evidence spots / load sources".into(),
                c.evidence().len() + c.load_spots().len(),
                "`quests/<chain>.json` (`evidence`, `loads`)",
                "`greyhaven_vale/quests.rs`",
            ),
            (
                "Incidents".into(),
                mmorpg_greyhaven::sources::files()
                    .iter()
                    .filter(|f| f.kind.starts_with("incident-"))
                    .count(),
                "`incidents/<incident>.json` (tuning); sites and members in Rust",
                "`content/incidents.rs`",
            ),
            (
                "Creature abilities bound".into(),
                c.creature_abilities().len(),
                "abilities: `abilities/creatures.json`; binding to templates in Rust (`units::creature_abilities`)",
                "`ability/catalog.rs`",
            ),
            (
                "Rares / caches / dens / landmarks".into(),
                c.rares().len() + c.caches().len() + c.dens().len() + c.landmarks().len(),
                "Rust: `rares.rs`, `discoveries.rs`, `dens.rs`, `landmarks.rs`",
                "`ZoneContent::with_*`",
            ),
            (
                "Gather nodes".into(),
                c.gather_nodes().len(),
                "Rust: `ore.rs`",
                "`ZoneContent::with_gather_nodes`",
            ),
            (
                "Waystones".into(),
                c.waystones().len(),
                "`waystones.json`",
                "`greyhaven_vale/waystones.rs`",
            ),
            (
                "Figures / visual identity".into(),
                0,
                "`mmorpg-presentation/src/units/imported/catalogue.rs`, by display name",
                "presentation only",
            ),
        ];
        let _ = writeln!(out, "## Inventory and authoritative owners\n");
        let _ = writeln!(out, "| Domain | Count | Authoritative data | Loader |");
        let _ = writeln!(out, "| --- | ---: | --- | --- |");
        for (domain, count, data, loader) in rows {
            let count = if count == 0 {
                "—".to_owned()
            } else {
                count.to_string()
            };
            let _ = writeln!(out, "| {domain} | {count} | {data} | {loader} |");
        }
        let _ = writeln!(
            out,
            "\nPlaced NPCs (in area files) are the {placed_npcs} not owned by a quest module. Tuning files are listed in \
             `content_sources::files()` and checked by `check-content`; geometry, layout and Rust-authored tables are not.\n"
        );
    }

    fn render_enforced(&self, out: &mut String) {
        let _ = writeln!(
            out,
            "## Already enforced by the loaders\n\n\
             These hold whenever content builds, so the report does not re-check them: every name in a tuning file \
             resolves (NPCs, creatures, items, areas, quests, spots, loads, pieces, sequences); quest IDs, spawn IDs \
             and NPC IDs are unique; every static spawn and NPC stands inside its area file's area; every creature \
             template has a loot table; no vendor buys back above any sell price; an NPC who departs after a decision \
             gives and ends no quest after it; code handles (`QUEST_HANDLES`, `NPC_HANDLES`, …) keep their names.\n"
        );
    }

    fn render_findings(&self, out: &mut String) {
        for (class, title) in [
            (Class::Contradiction, "Proven contradictions"),
            (Class::Warning, "Design warnings"),
        ] {
            let _ = writeln!(out, "## {title}\n");
            let mut any = false;
            for finding in self.findings.iter().filter(|f| f.class == class) {
                any = true;
                let _ = writeln!(out, "- **{}:** {}", finding.domain, finding.text);
            }
            if !any {
                let _ = writeln!(out, "None.");
            }
            let _ = writeln!(out);
        }
    }

    fn render_bands(&self, out: &mut String) {
        let _ = writeln!(
            out,
            "## Observed level bands by area\n\n\
             No area authors a level band (Atlas decision 7 of #1568 asks for them); these are the bands its spawns \
             imply: always-standing ordinary creatures, apart from elites, rares and bosses and from spawns that stand only during an incident. `docs/GREYHAVEN_REGION.md` states intended \
             levels per sub-region in prose only.\n"
        );
        let _ = writeln!(
            out,
            "| Area | Spawns | Ordinary levels | Ordinary creatures | Elite/rare/boss | Incident-only |"
        );
        let _ = writeln!(out, "| --- | ---: | --- | --- | --- | --- |");
        for (area, band) in self.level_bands() {
            let members: Vec<String> = band
                .members
                .iter()
                .map(|(name, range)| format!("{name} {}", levels(*range)))
                .collect();
            let _ = writeln!(
                out,
                "| {area} | {} | {} | {} | {} | {} |",
                band.spawns,
                levels(band.ordinary),
                members.join(", "),
                levels(band.special),
                levels(band.incident)
            );
        }
        let _ = writeln!(out);
    }

    fn render_gaps(&self, out: &mut String) {
        let unnamed = self.structures.len();
        let rust_routines = self.content.routines().len();
        let quest_npcs = self.content.quest_npcs().len();
        let _ = writeln!(
            out,
            "## Gaps for the #1568 schema slice\n\n\
             What a typed relational slice would have to add or move before a settlement can be authored by relation \
             rather than by coordinate. Each is evidenced by the inventory above. Fenford, the pilot (#1655), now \
             names its places, links its people to them and resolves their chores and trade terms through layers; \
             the gaps below stand for the other settlements and for what the pilot left in place.\n\n\
             1. **Buildings have no identity** outside Fenford. The {unnamed} settlement structures are rows of \
             `(kind, centre, size, height)` in Rust tables, addressed only by collider ID; a migrated settlement's \
             places name them by kind and position, which loading checks, but the geometry stays in the tables.\n\
             2. **Routines are Rust.** All {rust_routines} routines (home path, errands, seats, doors) are authored in \
             `residents.rs`/`units.rs` as coordinates; a migrated settlement checks that each person's walk home ends \
             in the place it lives at, and resolves its chores, but the paths stay in code.\n\
             3. **No authored level bands or quest levels.** Areas carry no intended band, quests no level, items no \
             level or power budget; the bands above are inferred from spawns, the quest levels are implicit in their \
             chains, and item levels appear only in notes.\n\
             4. **Quest NPCs are split.** {quest_npcs} NPCs that quests escort, interview or confront are built in Rust \
             modules, beside the placed NPCs of the area files.\n\
             5. **Cross-domain names are strings.** Figures (`mmorpg-presentation` catalogue) and chores refer to NPCs by \
             display name; renaming an NPC silently changes its look and its chores.\n\
             6. **Code-owned bindings.** Creature-to-ability bindings, shielded templates, bosses, rares, caches, dens, \
             landmarks and gather nodes are Rust lists, outside `check-content`.\n\
             7. **Origin only on items, and only some.** Items may name an `origin` (decision 8), and a migrated \
             settlement's stalls carry only goods of its origins; creatures and NPCs have no origin, culture or \
             faction field yet (decisions 14, 21).\n\
             8. **One settlement entity so far.** Fenford has a settlement file; every other settlement is a named \
             area plus a yard in `settlements.rs`, its people, vendors, quests and structures related to it only by \
             standing inside its polygon. Quests relate to a migrated settlement's places through their giver.\n"
        );
    }

    fn render_fenford(&self, out: &mut String) {
        let _ = writeln!(
            out,
            "## Fenford (pilot, migrated in #1655)\n\n\
             The five people #1568 names, resolved through their IDs. Fenford is authored through the typed settlement \
             model (`settlements/fenford.json`, `archetypes.json`): its places carry stable IDs its people name for \
             where they work and live, and each resolved property names its layer (local, archetype or settlement \
             default). Creatures are every spawn within {} m of the NPC's post.\n",
            NEARBY_UNITS / 100
        );
        if let Some(settlement) = settlement_model::committed()
            .settlements
            .iter()
            .find(|s| s.name == "Fenford")
        {
            let _ = writeln!(out, "### Named places\n");
            let _ = writeln!(
                out,
                "| ID | Name | Is | At | Who works here | Who lives here |"
            );
            let _ = writeln!(out, "| --- | --- | --- | --- | --- | --- |");
            for place in &settlement.places {
                let is = match place.kind {
                    PlaceKind::Structure(building) => {
                        format!("{} structure", format!("{building:?}").to_lowercase())
                    }
                    PlaceKind::Prop(name) => format!("`{name}` prop"),
                };
                let who = |pick: fn(&settlement_model::Person) -> &str| {
                    let names: Vec<&str> = settlement
                        .people
                        .iter()
                        .filter(|person| pick(person) == place.id)
                        .map(|person| person.name.as_str())
                        .collect();
                    if names.is_empty() {
                        "—".to_owned()
                    } else {
                        names.join(", ")
                    }
                };
                let _ = writeln!(
                    out,
                    "| `{}` | {} | {is} | {:?} | {} | {} |",
                    place.id,
                    place.name,
                    place.at,
                    who(|person| person.works_at.as_str()),
                    who(|person| person.lives_at.as_str())
                );
            }
            let _ = writeln!(
                out,
                "\nStalls carry goods of origin: {}.\n",
                settlement.origins.join(", ")
            );
        }
        let fenford: Vec<&Structure> = self
            .structures
            .iter()
            .filter(|s| s.settlement == "Fenford")
            .collect();
        let _ = writeln!(out, "### Structures\n");
        let _ = writeln!(out, "| Kind | Centre | Size (m) | Walk-in |");
        let _ = writeln!(out, "| --- | --- | --- | --- |");
        for s in &fenford {
            let _ = writeln!(
                out,
                "| {} | {:?} | {}×{} | {} |",
                s.kind,
                s.centre,
                s.size[0] / 100,
                s.size[1] / 100,
                s.walk_in.as_deref().unwrap_or("no")
            );
        }
        let props: Vec<String> = village_props()
            .into_iter()
            .filter(|(_, at)| self.area_name(*at) == "Fenford")
            .map(|(name, at)| format!("{name} {at:?}"))
            .collect();
        let _ = writeln!(
            out,
            "\nProps in Fenford (`village_props.rs`, presentation dressing that collides): {}.\n",
            props.join(", ")
        );
        for name in FENFORD_PEOPLE {
            let Some(npc) = self.content.npcs().iter().find(|npc| npc.name == name) else {
                let _ = writeln!(out, "### {name}\n\nNot an NPC of this content revision.\n");
                continue;
            };
            self.render_person(out, npc);
        }
    }

    fn render_person(&self, out: &mut String, npc: &Npc) {
        let c = &self.content;
        let _ = writeln!(
            out,
            "### {} (NPC {})\n\n\
             - **Role, level, post:** {}, level {}, at {:?} in {}{}.",
            npc.name,
            npc.id.get(),
            npc.role.name(),
            npc.level,
            npc.position,
            self.area_name(npc.position),
            if c.closed_at_night(npc.id) {
                "; closes at night"
            } else {
                ""
            }
        );
        match settlement_model::committed().person(&npc.name) {
            Some((settlement, person)) => {
                let place = |id: &str| {
                    settlement
                        .place(id)
                        .map_or_else(|| id.to_owned(), |p| format!("{} (`{id}`)", p.name))
                };
                let _ = writeln!(
                    out,
                    "- **Archetype:** {}. **Works at** {}; **lives at** {}{}.",
                    person.archetype,
                    place(&person.works_at),
                    place(&person.lives_at),
                    person
                        .lives_away
                        .as_ref()
                        .map(|why| format!(" (lives away: {})", why.trim_end_matches('.')))
                        .unwrap_or_default()
                );
                let chore = |chore: &Option<Sourced<String>>| {
                    chore.as_ref().map_or_else(
                        || "nothing".to_owned(),
                        |c| format!("{} ({})", c.value, c.from.name()),
                    )
                };
                let mut resolved = vec![format!("work chore {}", chore(&person.work))];
                if person.errands > 0 {
                    resolved.push(format!("errand chore {}", chore(&person.errand)));
                }
                if let Some(terms) = &person.vendor {
                    resolved.push(format!(
                        "markup {}% ({})",
                        terms.markup.value,
                        terms.markup.from.name()
                    ));
                    for (category, rate) in &terms.buys {
                        resolved.push(format!(
                            "buys {category} at {}% ({})",
                            rate.value,
                            rate.from.name()
                        ));
                    }
                }
                let _ = writeln!(out, "- **Resolved properties:** {}.", resolved.join("; "));
                let overrides = person
                    .vendor
                    .iter()
                    .flat_map(|t| &t.buys)
                    .any(|(_, r)| r.from == Layer::Local)
                    || [&person.work, &person.errand]
                        .into_iter()
                        .flatten()
                        .any(|c| c.from == Layer::Local);
                if overrides {
                    let _ = writeln!(
                        out,
                        "- **Explicit local overrides:** kept over any archetype or default change."
                    );
                }
            }
            None => {
                let _ = writeln!(out, "- **Workplace:** {}.", self.nearest(npc.position));
            }
        }
        match c.routine(npc.id) {
            Some(routine) => {
                let home = routine.path.last().copied().unwrap_or(npc.position);
                let _ = writeln!(
                    out,
                    "- **Home (routine's end):** {:?}, {}{}.",
                    home,
                    self.nearest(home),
                    routine
                        .door
                        .map(|door| format!(", through door {}", door.get()))
                        .unwrap_or_default()
                );
                for errand in &routine.errands {
                    let to = errand.path.last().copied().unwrap_or(npc.position);
                    let _ = writeln!(
                        out,
                        "- **Errand at {:02}:{:02}:** to {:?}, {}, for {} min.",
                        errand.leave / mmorpg_core::HOUR_TICKS,
                        errand.leave % mmorpg_core::HOUR_TICKS * 60 / mmorpg_core::HOUR_TICKS,
                        to,
                        self.nearest(to),
                        errand.stay * 60 / mmorpg_core::HOUR_TICKS
                    );
                }
            }
            None => {
                let _ = writeln!(
                    out,
                    "- **Routine:** none; stands at its post day and night."
                );
            }
        }
        if let Some(day) = self.chores.get(&npc.name) {
            let errands: Vec<String> = day
                .errands
                .iter()
                .map(|chore| chore.clone().unwrap_or_else(|| "nothing".to_owned()))
                .collect();
            let _ = writeln!(
                out,
                "- **Chores (presentation):** at work {}; errands: {}.",
                day.work.as_deref().unwrap_or("nothing"),
                if errands.is_empty() {
                    "none".to_owned()
                } else {
                    errands.join(", ")
                }
            );
        }
        let quests: Vec<&Quest> = c
            .quests()
            .iter()
            .filter(|q| q.giver == npc.id || q.ender == npc.id || self.mentions(q, npc.id))
            .collect();
        if quests.is_empty() {
            let _ = writeln!(out, "- **Quests:** none.");
        } else {
            let _ = writeln!(out, "- **Quests:**");
            for quest in quests {
                let part = match (quest.giver == npc.id, quest.ender == npc.id) {
                    (true, true) => "gives and ends".to_owned(),
                    (true, false) => format!("gives; ends at {}", self.npc(quest.ender)),
                    (false, true) => format!("ends; given by {}", self.npc(quest.giver)),
                    (false, false) => format!("takes part; given by {}", self.npc(quest.giver)),
                };
                let after = quest
                    .prerequisite
                    .map(|p| format!(", after *{}*", self.quest_name(p)))
                    .unwrap_or_default();
                let choices: Vec<String> = quest
                    .rewards
                    .choices
                    .iter()
                    .map(|&item| format!("{} ({}c)", item_name(item), value_of(item)))
                    .collect();
                let objectives: Vec<String> = quest
                    .objectives
                    .iter()
                    .map(|o| {
                        let target = self.nearest_target(quest, o).map(|(metres, area)| {
                            format!(
                                " (nearest standing spawn {metres} m from the giver, in {area})"
                            )
                        });
                        format!("{}{}", self.objective(o), target.unwrap_or_default())
                    })
                    .collect();
                let _ = writeln!(
                    out,
                    "  - {} *{}* ({part}{after}): {}. Rewards {} XP, {} copper{}.",
                    quest.id.get(),
                    quest.name,
                    objectives.join("; "),
                    quest.rewards.experience,
                    quest.rewards.copper,
                    if choices.is_empty() {
                        String::new()
                    } else {
                        format!(", choice of {}", choices.join(" / "))
                    }
                );
            }
        }
        if let Some(stock) = c.vendor_stock(npc.id) {
            let _ = writeln!(out, "- **Sells:**");
            for offer in stock.offers() {
                let limit = offer
                    .limit
                    .map(|l| {
                        format!(
                            ", {} per {} per {} real minutes",
                            l.count,
                            format!("{:?}", l.scope).to_lowercase(),
                            l.refill_ticks / u32::from(mmorpg_core::ticks_from_ms(60_000))
                        )
                    })
                    .unwrap_or_default();
                let origin = item_origin(offer.item)
                    .map(|origin| format!(", from {origin}"))
                    .unwrap_or_default();
                let _ = writeln!(
                    out,
                    "  - {} for {}c (value {}c{origin}){limit}; also from: {}.",
                    item_name(offer.item),
                    offer.price,
                    value_of(offer.item),
                    self.other_sources(offer.item, &format!("vendor: {}", npc.name))
                );
            }
        }
        let mut nearby: BTreeMap<(String, &str), (usize, [u8; 2], CreatureTemplateId)> =
            BTreeMap::new();
        for spawn in c.creature_spawns() {
            if distance2(spawn.position, npc.position) > NEARBY_UNITS * NEARBY_UNITS {
                continue;
            }
            let Some(template) = self.templates.get(&spawn.template) else {
                continue;
            };
            if template.prop().is_some() {
                continue;
            }
            let [min, max] = spawn
                .levels
                .unwrap_or([template.min_level, template.max_level]);
            let entry = nearby
                .entry((template.name.clone(), self.spawn_kind(spawn.id)))
                .or_insert((0, [u8::MAX, 0], template.id));
            entry.0 += 1;
            entry.1 = [entry.1[0].min(min), entry.1[1].max(max)];
        }
        if nearby.is_empty() {
            let _ = writeln!(out, "- **Creatures nearby:** none.");
        } else {
            let _ = writeln!(out, "- **Creatures nearby:**");
            for ((name, kind), (count, range, template)) in nearby {
                let _ = writeln!(
                    out,
                    "  - {count}× {name} (level {}, {kind}); {}.",
                    levels(range),
                    loot_words(template)
                );
            }
        }
        let props: Vec<String> = village_props()
            .into_iter()
            .filter(|(_, at)| distance2(*at, npc.position) <= 1_000 * 1_000)
            .map(|(name, at)| {
                format!(
                    "{name} ({} m)",
                    (distance2(at, npc.position) as f64).sqrt().round() as i64 / 100
                )
            })
            .collect();
        let _ = writeln!(
            out,
            "- **Props within 10 m:** {}.",
            if props.is_empty() {
                "none".to_owned()
            } else {
                props.join(", ")
            }
        );
        let _ = writeln!(out);
    }

    /// Whether a spawn stands always or only for an incident, and which.
    fn spawn_kind(&self, id: mmorpg_core::CreatureId) -> &'static str {
        let c = &self.content;
        if c.crossing_of(id).is_some() {
            "only during the ford crossing"
        } else if c.is_cart_bandit(id) {
            "only during the cart run"
        } else if c.is_raider(id) {
            "only during a raid"
        } else if c.is_hunt_beast(id) {
            "only during the hunt"
        } else if c.supply_patrol_of(id).is_some() {
            "only while the supply patrol marches"
        } else if c.is_prowler(id) {
            "only during the flock's watch"
        } else if c.is_lure_risen(id) {
            "only when lured"
        } else if c.is_confrontation_foe(id) {
            "only in a confrontation"
        } else if c.rare_of(id).is_some() {
            "rare"
        } else if c.patrol_member(id).is_some() {
            "patrol"
        } else {
            "always"
        }
    }

    /// The creature template an objective asks the player to fight.
    fn target_of(objective: &QuestObjective) -> Option<CreatureTemplateId> {
        match *objective {
            QuestObjective::Kill { template, .. }
            | QuestObjective::DefeatWithLoan { template, .. }
            | QuestObjective::Crush { template, .. }
            | QuestObjective::Outflank { template, .. }
            | QuestObjective::Collect {
                source: template, ..
            } => Some(template),
            _ => None,
        }
    }

    /// The distance in metres from `quest`'s giver to the nearest always-standing spawn of the
    /// template `objective` fights, and that spawn's area.
    fn nearest_target(&self, quest: &Quest, objective: &QuestObjective) -> Option<(i64, String)> {
        let template = Self::target_of(objective)?;
        let giver = self.content.npc(quest.giver)?.position;
        let spawn = self
            .content
            .creature_spawns()
            .iter()
            .filter(|s| s.template == template && self.spawn_kind(s.id) == "always")
            .min_by_key(|s| (distance2(s.position, giver), s.id))?;
        let metres = (distance2(spawn.position, giver) as f64).sqrt().round() as i64 / 100;
        Some((metres, self.area_name(spawn.position)))
    }

    /// Fight steps whose nearest standing target is far from the quest's giver.
    fn check_target_distances(&mut self) {
        let mut far = Vec::new();
        for quest in self.content.quests() {
            for objective in &quest.objectives {
                if let Some((metres, area)) = self.nearest_target(quest, objective)
                    && metres > FAR_TARGET_METRES
                {
                    far.push(format!(
                        "{} *{}* ({} from {}, {metres} m, in {area})",
                        quest.id.get(),
                        quest.name,
                        self.template(Self::target_of(objective).expect("a fight step")),
                        self.npc(quest.giver)
                    ));
                }
            }
        }
        if !far.is_empty() {
            self.warn(
                "quests",
                format!(
                    "fight steps whose nearest always-standing target is over {FAR_TARGET_METRES} m from the quest's giver: {}",
                    far.join("; ")
                ),
            );
        }
    }

    /// People and creatures placed inside a solid settlement structure.
    fn check_solids(&mut self) {
        let solid: Vec<&Structure> = self
            .structures
            .iter()
            .filter(|s| s.walk_in.is_none())
            .collect();
        let inside = |at: [i32; 2]| {
            solid
                .iter()
                .find(|s| edge_distance2(s, at) == 0)
                .map(|s| format!("{} {} at {:?}", s.settlement, s.kind, s.centre))
        };
        let mut found = Vec::new();
        for npc in self.content.npcs() {
            if let Some(what) = inside(npc.position) {
                found.push(format!(
                    "{} (NPC {}) stands inside {what}",
                    npc.name,
                    npc.id.get()
                ));
            }
            if let Some(routine) = self.content.routine(npc.id) {
                let points = routine
                    .path
                    .iter()
                    .chain(routine.errands.iter().flat_map(|errand| errand.path.iter()));
                for &point in points {
                    if let Some(what) = inside(point) {
                        found.push(format!(
                            "{}'s routine walks through {point:?}, inside {what}",
                            npc.name
                        ));
                    }
                }
            }
        }
        for spawn in self.content.creature_spawns() {
            if let Some(what) = inside(spawn.position) {
                found.push(format!(
                    "{} spawn {} stands inside {what}",
                    self.template(spawn.template),
                    spawn.id.get()
                ));
            }
        }
        for text in found {
            self.contradict("placement", text);
        }
    }

    /// Whether any objective of `quest` names `npc`.
    fn mentions(&self, quest: &Quest, npc: NpcId) -> bool {
        quest.objectives.iter().any(|objective| {
            matches!(
                *objective,
                QuestObjective::Talk { npc: n }
                | QuestObjective::UseItem { npc: n, .. }
                | QuestObjective::Escort { npc: n, .. }
                | QuestObjective::Interview { npc: n }
                | QuestObjective::DeliverLoad { npc: n, .. }
                | QuestObjective::Defend { npc: n }
                | QuestObjective::Decide { npc: n }
                | QuestObjective::Herd { npc: n }
                | QuestObjective::Watch { npc: n }
                | QuestObjective::Recruit { npc: n }
                | QuestObjective::Sight { npc: n }
                | QuestObjective::Ambush { npc: n }
                | QuestObjective::Crossing { npc: n }
                | QuestObjective::Lead { npc: n, .. } if n == npc
            ) || matches!(*objective, QuestObjective::EscortTo { npc: a, to: b } if a == npc || b == npc)
        })
    }

    /// One objective in words, names resolved.
    fn objective(&self, objective: &QuestObjective) -> String {
        let spot = |id: mmorpg_core::EvidenceId| {
            self.content
                .evidence_spot(id)
                .map_or_else(|| format!("spot {}", id.get()), |s| s.name.clone())
        };
        let load = |id: mmorpg_core::LoadSpotId| {
            self.content
                .load_spot(id)
                .map_or_else(|| format!("load {}", id.get()), |s| s.name.clone())
        };
        let area = |id: mmorpg_core::AreaId| {
            greyhaven_vale::areas()
                .areas()
                .iter()
                .find(|a| a.id() == id)
                .map_or_else(|| format!("area {}", id.get()), |a| a.name().to_owned())
        };
        match *objective {
            QuestObjective::Kill { template, count } => {
                format!("kill {count} {}", self.template(template))
            }
            QuestObjective::Collect {
                item,
                count,
                source,
            } => format!(
                "collect {count} {} from {}",
                item_name(item),
                self.template(source)
            ),
            QuestObjective::Talk { npc } => format!("talk to {}", self.npc(npc)),
            QuestObjective::Explore { area: a } => format!("explore {}", area(a)),
            QuestObjective::Retrieve { item, area: a } => {
                format!("retrieve {} in {}", item_name(item), area(a))
            }
            QuestObjective::Inspect { spot: s } => format!("inspect {}", spot(s)),
            QuestObjective::UseItem { item, npc } => {
                format!("use {} on {}", item_name(item), self.npc(npc))
            }
            QuestObjective::Escort { npc, area: a } => {
                format!("escort {} to {}", self.npc(npc), area(a))
            }
            QuestObjective::EscortTo { npc, to } => {
                format!("lead {} to {}", self.npc(npc), self.npc(to))
            }
            QuestObjective::Interview { npc } => format!("hear {} out", self.npc(npc)),
            QuestObjective::DeliverLoad { source, npc } => {
                format!("carry {} to {}", load(source), self.npc(npc))
            }
            QuestObjective::Build { piece } => format!("build piece {}", piece.get()),
            QuestObjective::Decide { npc } => format!("decide at {}", self.npc(npc)),
            QuestObjective::Crossing { npc } => format!("see {}'s crossing", self.npc(npc)),
            QuestObjective::Defend { npc } => format!("defend with {}", self.npc(npc)),
            QuestObjective::Lay { spot: s, item } => {
                format!("lay {} at {}", item_name(item), spot(s))
            }
            QuestObjective::Transcribe { spot: s, item } => {
                format!("take {} at {}", item_name(item), spot(s))
            }
            QuestObjective::Outflank { template, count } => {
                format!("outflank {count} {}", self.template(template))
            }
            QuestObjective::Lead { npc, spot: s } => {
                format!("lead {} by {}", self.npc(npc), spot(s))
            }
            other => format!("{other:?}"),
        }
    }

    /// The structure nearest `at` in words, with its distance.
    fn nearest(&self, at: [i32; 2]) -> String {
        let Some(best) = self
            .structures
            .iter()
            .min_by_key(|s| (edge_distance2(s, at), s.centre))
        else {
            return "no structure".to_owned();
        };
        let metres = (edge_distance2(best, at) as f64).sqrt() / 100.0;
        let what = match &best.walk_in {
            Some(plan) => format!("{} {} (walk-in {plan})", best.settlement, best.kind),
            None => format!("{} {}", best.settlement, best.kind),
        };
        if metres < 0.5 {
            format!("inside {what} at {:?}", best.centre)
        } else {
            format!("{metres:.0} m from {what} at {:?}", best.centre)
        }
    }

    fn other_sources(&self, item: ItemId, except: &str) -> String {
        let others: Vec<&str> = self
            .sources
            .get(&item)
            .into_iter()
            .flatten()
            .map(String::as_str)
            .filter(|source| *source != except)
            .collect();
        if others.is_empty() {
            "nowhere else".to_owned()
        } else {
            others.join("; ")
        }
    }
}

struct Band {
    ordinary: [u8; 2],
    special: [u8; 2],
    /// Spawns that stand only during an incident: a raid, a crossing, a patrol's march, ….
    incident: [u8; 2],
    spawns: usize,
    /// The ordinary templates' levels, by name.
    members: BTreeMap<String, [u8; 2]>,
}

/// A level range in words.
fn levels([min, max]: [u8; 2]) -> String {
    if min == u8::MAX {
        "—".to_owned()
    } else if min == max {
        min.to_string()
    } else {
        format!("{min}–{max}")
    }
}

/// What a template's loot table holds, in words.
fn loot_words(template: CreatureTemplateId) -> String {
    let Some(table) = loot_table(template) else {
        return "no loot table".to_owned();
    };
    let [low, high] = table.money_range();
    let items: BTreeSet<String> = table
        .outcomes()
        .iter()
        .filter_map(|outcome| match *outcome {
            LootOutcome::Item { item, .. } => Some(item_name(item)),
            LootOutcome::Nothing { .. } => None,
        })
        .collect();
    let items: Vec<String> = items.into_iter().collect();
    if items.is_empty() {
        format!("drops {low}–{high} copper and no item")
    } else {
        format!("drops {low}–{high} copper, {}", items.join(", "))
    }
}

/// The settlements' props (#851, #891) by kit name and position.
fn village_props() -> Vec<(&'static str, [i32; 2])> {
    use greyhaven_vale::village_props::{PROPS, SETTLEMENT_PROPS};
    PROPS
        .iter()
        .chain(SETTLEMENT_PROPS.iter())
        .map(|prop| (prop.name, prop.position))
        .collect()
}

fn item_name(item: ItemId) -> String {
    item_template(item).map_or_else(|| format!("item {}", item.get()), |t| t.name.to_owned())
}

fn value_of(item: ItemId) -> u32 {
    item_value(item).map_or(0, |v| v.copper)
}

/// Copper plus the best item choice plus the best decision reward.
fn reward_value(quest: &Quest) -> u64 {
    let choice = quest
        .rewards
        .choices
        .iter()
        .map(|&item| value_of(item))
        .max()
        .unwrap_or(0);
    let decision = quest.decision.iter().map(|o| o.reward).max().unwrap_or(0);
    u64::from(quest.rewards.copper) + u64::from(choice) + u64::from(decision)
}

/// Hundredths of a copper in words.
fn cents(hundredths: u64) -> String {
    format!("{}.{:02}c", hundredths / 100, hundredths % 100)
}

/// A table's expected copper-equivalent per roll, in hundredths of a copper: mean money plus
/// weighted mean item value.
fn expected_loot(table: &mmorpg_core::LootTable) -> u64 {
    let [low, high] = table.money_range();
    let money = (u64::from(low) + u64::from(high)) * 50;
    let total: u64 = table.outcomes().iter().map(|o| u64::from(o.weight())).sum();
    if total == 0 {
        return money;
    }
    let items: u64 = table
        .outcomes()
        .iter()
        .map(|outcome| match *outcome {
            LootOutcome::Item {
                weight,
                item,
                quantity,
            } => {
                u64::from(weight)
                    * u64::from(value_of(item))
                    * (u64::from(quantity[0]) + u64::from(quantity[1]))
                    * 50
            }
            LootOutcome::Nothing { .. } => 0,
        })
        .sum();
    money + items / total
}

fn median(values: impl Iterator<Item = u64>) -> Option<u64> {
    let mut values: Vec<u64> = values.collect();
    values.sort_unstable();
    values.get(values.len() / 2).copied()
}

/// Labels rated over `OUTLIER_FACTOR` × `median`, then under 1 / `OUTLIER_FACTOR` of it.
fn outliers(rated: &[(u64, String)], median: u64) -> (Vec<String>, Vec<String>) {
    let high = rated
        .iter()
        .filter(|(rate, _)| *rate > median * OUTLIER_FACTOR)
        .map(|(_, label)| label.clone())
        .collect();
    let low = rated
        .iter()
        .filter(|(rate, _)| rate * OUTLIER_FACTOR < median)
        .map(|(_, label)| label.clone())
        .collect();
    (high, low)
}

fn distance2(a: [i32; 2], b: [i32; 2]) -> i64 {
    let dx = i64::from(a[0]) - i64::from(b[0]);
    let dz = i64::from(a[1]) - i64::from(b[1]);
    dx * dx + dz * dz
}

/// Squared distance from `at` to a structure's footprint, zero inside it.
fn edge_distance2(s: &Structure, at: [i32; 2]) -> i64 {
    let axis = |i: usize| {
        let half = i64::from(s.size[i]) / 2;
        let d = (i64::from(at[i]) - i64::from(s.centre[i])).abs() - half;
        d.max(0)
    };
    let (dx, dz) = (axis(0), axis(1));
    dx * dx + dz * dz
}

/// The settlements' structures, with the walk-in houses that replaced their boxes.
fn structures() -> Vec<Structure> {
    let walk_in: BTreeMap<u32, String> = cottages::cottages()
        .into_iter()
        .map(|cottage| (cottage.house, format!("{:?}", cottage.plan).to_lowercase()))
        .collect();
    let mut id = *greyhaven_vale::ids::SETTLEMENTS.start();
    let mut out = Vec::new();
    for settlement in settlements::SETTLEMENTS {
        for &(kind, centre, size, _) in settlement.structures {
            out.push(Structure {
                settlement: settlement.name,
                kind: format!("{kind:?}").to_lowercase(),
                centre,
                size,
                walk_in: walk_in.get(&id).cloned(),
            });
            id += 1;
        }
    }
    out
}

/// The days the presentation draws: `chores.json`'s rows and, for the people of a migrated
/// settlement (#1655), the days their settlement file resolves, as the presentation merges them.
fn chores() -> BTreeMap<String, ChoreDay> {
    let table: serde_json::Value =
        serde_json::from_str(CHORES).expect("chores.json is resident-chores-v1");
    let text = |value: &serde_json::Value| value.as_str().map(str::to_owned);
    let mut days: BTreeMap<String, ChoreDay> = table["residents"]
        .as_object()
        .expect("chores.json has residents")
        .iter()
        .map(|(name, day)| {
            (
                name.clone(),
                ChoreDay {
                    work: text(&day["work"]),
                    errands: day["errands"]
                        .as_array()
                        .map(|errands| errands.iter().map(text).collect())
                        .unwrap_or_default(),
                },
            )
        })
        .collect();
    for person in settlement_model::committed().people() {
        days.insert(
            person.name.clone(),
            ChoreDay {
                work: person.work.as_ref().map(|chore| chore.value.clone()),
                errands: person
                    .errand_chores()
                    .into_iter()
                    .map(|chore| chore.map(str::to_owned))
                    .collect(),
            },
        );
    }
    days
}
