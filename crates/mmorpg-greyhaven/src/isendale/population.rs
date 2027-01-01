//! Isendale's population (#2118): its creatures, people, vendors, loot, practice yard, waystone,
//! quests, finds and sites, each from its own files under `content/isendale/` through the loader
//! Greyhaven's of the kind use. Which rows stand where is data; this binds them to the zone.
//!
//! IDs that a character's record keeps or that travel with the carried quests are unique over
//! every zone, so Isendale's NPCs, quests, evidence, loads, caches and rares count from 2 001,
//! its creature templates from 201 and its spawns from 20 001. The breakable props and the
//! practice dummies are Greyhaven's templates.

use mmorpg_core::content_sources::{File, Sources};
use mmorpg_core::{
    AbilityId, CreatureTemplate, CreatureTemplateId, LootTable, Quest, Terrain, VendorStock,
    WaystoneSite, ZoneAreas, ZoneContent, ZoneError, content_files,
};

use crate::discoveries::{self, Discoveries};
use crate::greyhaven_vale::items::{self, Catalog};
use crate::greyhaven_vale::practice_yard::{self, PracticeYard};
use crate::greyhaven_vale::{economy, quests, spawns, units, waystones};
use crate::site;

const CREATURES: [(&str, &str); 3] =
    content_files!("isendale/creatures": "redbrand", "vermin", "wolf");
const LOOT: [(&str, &str); 3] = content_files!("isendale/loot": "redbrand", "vermin", "wolf");
const VENDORS: [(&str, &str); 2] =
    content_files!("isendale/vendors": "smith-halvard-ness", "trader-signe-vik");
const SPAWNS: [(&str, &str); 6] = content_files!("isendale/spawns":
    "isen-meadows", "isen-tarn", "isendale-pines", "isendale-tor", "tarnwick", "west-shelf");
const QUESTS: [(&str, &str); 1] = content_files!("isendale/quests": "the-first-hour");
const SITES: [(&str, &str); 3] =
    content_files!("isendale/sites": "tarnwick", "the-toll-camp", "the-wilds");

mmorpg_core::content_file!(YARD_PATH, YARD = "isendale/practice-yard.json");
mmorpg_core::content_file!(WAYSTONES_PATH, WAYSTONES = "isendale/waystones.json");
mmorpg_core::content_file!(DISCOVERIES_PATH, DISCOVERIES = "isendale/discoveries.json");

pub(crate) fn creature_files() -> Vec<File> {
    units::files_in("isendale/creatures", &CREATURES)
}

pub(crate) fn vendor_files() -> Vec<File> {
    economy::vendor_files_in("isendale/vendors", &VENDORS)
}

pub(crate) fn loot_files() -> Vec<File> {
    economy::loot_files_in("isendale/loot", &LOOT)
}

pub(crate) fn spawn_files() -> Vec<File> {
    spawns::files_in("isendale/spawns", &SPAWNS)
}

pub(crate) fn yard_file() -> File {
    practice_yard::file(YARD_PATH, YARD)
}

pub(crate) fn waystones_file() -> File {
    waystones::file(WAYSTONES_PATH, WAYSTONES)
}

pub(crate) fn quest_files() -> Vec<File> {
    quests::files_in("isendale/quests", &QUESTS)
}

pub(crate) fn site_files() -> Vec<File> {
    site::files_in("isendale/sites", &SITES)
}

pub(crate) fn discoveries_file() -> File {
    discoveries::file(DISCOVERIES_PATH, DISCOVERIES)
}

/// The site files of `sources`, not yet placed on the ground.
pub(super) fn plans(sources: Sources) -> Result<site::Plans, String> {
    site::load_in(sources, "isendale/sites", &SITES)
}

/// The practice yard on its own: its dummies are Greyhaven's templates.
pub(super) fn yard(sources: Sources) -> Result<mmorpg_core::training::Yard, String> {
    let templates = units::creature_templates();
    practice_yard::load_from(sources, YARD_PATH, YARD, &templates).map(|yard| yard.yard())
}

/// The zone's stones of `sources`.
pub(crate) fn waystones(sources: Sources) -> Result<Vec<WaystoneSite>, String> {
    waystones::load_from(sources, WAYSTONES_PATH, WAYSTONES, super::ZONE)
}

/// The creatures and people the quests name.
struct Units {
    templates: Vec<CreatureTemplate>,
    foes: Vec<(CreatureTemplateId, String)>,
    placed: spawns::Placed,
}

impl Units {
    fn load(sources: Sources, areas: &ZoneAreas) -> Result<Self, String> {
        let (mut templates, foes) = units::load_in(sources, "isendale/creatures", &CREATURES)?;
        // The breakable props and practice dummies are the game's.
        let (shared, _) = units::load(sources)?;
        templates.extend(shared.into_iter().filter(|row| row.prop().is_some()));
        templates.sort_by_key(|template| template.id);
        let placed = spawns::load_in(
            sources,
            "isendale/spawns",
            &SPAWNS,
            &templates,
            &spawns::Ground::of(areas),
        )?;
        Ok(Self {
            templates,
            foes,
            placed,
        })
    }

    fn quests(
        &self,
        sources: Sources,
        areas: &ZoneAreas,
        catalog: &Catalog,
    ) -> Result<quests::Parsed, String> {
        quests::load_in(
            sources,
            "isendale/quests",
            &QUESTS,
            quests::Zone {
                templates: &self.templates,
                npcs: &self.placed.npcs,
                catalog,
                areas,
                pieces: Vec::new(),
                sequences: Vec::new(),
                hooks: Vec::new(),
                evidence_at: |_| None,
            },
        )
    }
}

/// Isendale's quests of `sources` alone, for the zones that carry them.
pub(super) fn quest_list(sources: Sources, areas: &ZoneAreas) -> Result<Vec<Quest>, String> {
    let units = Units::load(sources, areas)?;
    Ok(units.quests(sources, areas, items::committed())?.quests)
}

/// Everything that lives in the zone and what it owns.
pub(super) struct Population {
    units: Units,
    yard: PracticeYard,
    vendors: Vec<(mmorpg_core::NpcId, VendorStock)>,
    loot: Vec<(CreatureTemplateId, LootTable)>,
    waystones: Vec<WaystoneSite>,
    quests: quests::Parsed,
    discoveries: Discoveries,
    routines: Vec<mmorpg_core::NpcRoutine>,
}

impl Population {
    /// The population of `sources` on `terrain`, its items of `catalog`.
    pub(super) fn load(
        sources: Sources,
        areas: &ZoneAreas,
        catalog: &Catalog,
        terrain: &Terrain,
    ) -> Result<Self, String> {
        let units = Units::load(sources, areas)?;
        let yard = practice_yard::load_from(sources, YARD_PATH, YARD, &units.templates)?;
        let creatures: Vec<CreatureTemplate> = units
            .templates
            .iter()
            .filter(|template| template.prop().is_none())
            .cloned()
            .collect();
        let (vendors, loot) = economy::load_in(
            sources,
            ("isendale/vendors", &VENDORS),
            ("isendale/loot", &LOOT),
            &creatures,
            &units.placed.npcs,
            catalog,
        )?
        .into_parts();
        let plans = plans(sources)?;
        let sites = plans.placed(terrain)?;
        Ok(Self {
            quests: units.quests(sources, areas, catalog)?,
            discoveries: discoveries::load_from(
                sources,
                DISCOVERIES_PATH,
                DISCOVERIES,
                catalog,
                terrain,
            )?,
            routines: plans.routines(&sites, &units.placed.npcs)?,
            waystones: waystones(sources)?,
            units,
            yard,
            vendors,
            loot,
        })
    }

    /// The special each creature uses, by the way it fights, as Greyhaven's of the same kind.
    fn abilities(&self) -> Vec<(CreatureTemplateId, AbilityId)> {
        use mmorpg_core::ability::ids;
        self.units
            .foes
            .iter()
            .filter_map(|(template, foe)| {
                let ability = match foe.as_str() {
                    "bandit" => ids::CRUDE_BANDAGE,
                    "marksman" => ids::CROSSBOW_BOLT,
                    "enforcer" | "brute" => ids::OVERHEAD_SMASH,
                    "captain" => ids::REDBRAND_WHIRL,
                    _ => return None,
                };
                Some((*template, ability))
            })
            .collect()
    }

    /// The creatures that carry a brute's shield.
    fn shielded(&self) -> Vec<CreatureTemplateId> {
        self.units
            .foes
            .iter()
            .filter(|(_, foe)| foe == "brute")
            .map(|(template, _)| *template)
            .collect()
    }

    /// The zone's content over `definition`: its units, then everything that names them, in the
    /// order the builder needs (evidence and loads before the quests, the dens and rares after
    /// every group).
    pub(super) fn bind(
        self,
        definition: mmorpg_core::ZoneDefinition,
        areas: ZoneAreas,
        graveyard: [i32; 2],
        start: mmorpg_core::AreaId,
    ) -> Result<ZoneContent, ZoneError> {
        let (abilities, shielded) = (self.abilities(), self.shielded());
        let mut creatures = self.units.placed.creatures;
        creatures.extend(self.yard.spawns());
        // Every named place but the start is a discovery, as in Greyhaven (#916).
        let discoveries = areas
            .areas()
            .iter()
            .map(mmorpg_core::Area::id)
            .filter(|&id| id != start)
            .collect();
        let content = ZoneContent::new(
            definition,
            areas,
            self.units.templates,
            creatures,
            self.units.placed.npcs,
            graveyard,
        )?
        .with_rng_seed(super::RNG_SEED)
        .with_loot_tables(self.loot)?
        // Binds the class and ability catalog too, so characters choose a class here.
        .with_creature_abilities(abilities)?
        .with_shielded(shielded)?
        .with_vendors(self.vendors)?
        .with_evidence(self.quests.evidence)?
        .with_loads(self.quests.loads)?
        .with_quests(self.quests.quests)?
        .with_routines(self.routines, Vec::new())?
        .with_dens(self.discoveries.dens)?
        .with_caches(self.discoveries.caches)?
        .with_rares(self.discoveries.rares)?
        .with_landmarks(self.discoveries.landmarks)?
        .with_waystones(self.waystones.iter().map(|site| site.id).collect())?
        .with_discoveries(discoveries)?
        .with_gather_nodes(self.discoveries.veins)?
        .with_training_yard(self.yard.yard())?;
        crate::greyhaven_vale::bind_roster(content, true, self.units.foes)
    }
}
