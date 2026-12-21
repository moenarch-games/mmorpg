//! Greyhaven Vale's creatures, NPCs and graveyard (content revision 3).
//!
//! Numbers follow the design contract's starting table in `docs/STARTER_ZONE.md`. The creature
//! templates live in `content/greyhaven/creatures/<family>.json` (#1557, #1564); [`templates`] names
//! their IDs. The static creatures, props and NPCs stand in one file per named area,
//! `content/greyhaven/spawns/<area>.json` (`spawns`, #1564): spawn points sit on corners
//! of the Wolfrun Woods trunk grid (always clear of trunks) or in open ground of their area, and
//! every creature's wander area stays more than the interest radius away from the hub spawn
//! plaza. Tests validate both. Spawns an event, quest or encounter owns stay in its module.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use serde::Deserialize;
use strum::VariantArray;

use mmorpg_core::{
    CreatureBehaviour, CreatureFamily, CreatureSpawn, CreatureTemplate, Npc, PropKind,
};
use mmorpg_core::{CreatureTemplateId, NpcId, SeatId};

use super::files::content_files;
use mmorpg_core::content_sources::{self as sources, File, Sources, shape};

/// Creature templates by ID; each names exactly one template in `creatures/`.
pub mod templates {
    use mmorpg_core::CreatureTemplateId;

    pub const YARD_PARTNER: CreatureTemplateId = CreatureTemplateId::new(40);
    pub const HORN_SCOUT: CreatureTemplateId = CreatureTemplateId::new(41);
    pub const PATROL_RAIDER: CreatureTemplateId = CreatureTemplateId::new(42);
    pub const TIMBER_WOLF: CreatureTemplateId = CreatureTemplateId::new(1);
    pub const YOUNG_BOAR: CreatureTemplateId = CreatureTemplateId::new(2);
    pub const GRAIN_RAT: CreatureTemplateId = CreatureTemplateId::new(3);
    pub const FIELD_MARAUDER: CreatureTemplateId = CreatureTemplateId::new(4);
    pub const MIREFIN_LURKER: CreatureTemplateId = CreatureTemplateId::new(5);
    pub const REDBRAND_BANDIT: CreatureTemplateId = CreatureTemplateId::new(6);
    pub const GARRICK_REDBRAND: CreatureTemplateId = CreatureTemplateId::new(7);
    /// The Greyfang outriders, who shoot crossbow bolts (#286).
    pub const REDBRAND_CROSSBOWMAN: CreatureTemplateId = CreatureTemplateId::new(8);
    /// Breakable props (#288).
    pub const CRATE: CreatureTemplateId = CreatureTemplateId::new(9);
    pub const BARREL: CreatureTemplateId = CreatureTemplateId::new(10);
    pub const EXPLOSIVE_BARREL: CreatureTemplateId = CreatureTemplateId::new(11);
    pub const FENCE: CreatureTemplateId = CreatureTemplateId::new(12);
    /// A large creature (#297) that body-blocks, shoves and stomps.
    pub const HILL_OGRE: CreatureTemplateId = CreatureTemplateId::new(13);
    /// A movable crate (#58) that knockbacks and blasts slide.
    pub const HEAVY_CRATE: CreatureTemplateId = CreatureTemplateId::new(14);
    /// The rolling boulder trap above Redbrand Hollow (#299).
    pub const BOULDER: CreatureTemplateId = CreatureTemplateId::new(17);
    /// The Greyfang cavern's heavy shield-bearers (#160): slow overhead smashes, and arrows
    /// and bolts at their front stop on their shields.
    pub const REDBRAND_BRUTE: CreatureTemplateId = CreatureTemplateId::new(15);
    /// The beasts of #889: a bear in the deep woods, spiders in the caves and lurkers in the
    /// marsh, biting with the wildlife release's wind-ups.
    pub const BROWN_BEAR: CreatureTemplateId = CreatureTemplateId::new(18);
    pub const CAVE_SPIDER: CreatureTemplateId = CreatureTemplateId::new(19);
    pub const MARSH_LURKER: CreatureTemplateId = CreatureTemplateId::new(20);
    /// Old Scarback, the elite bear that holds the Wolfrun hunter's cache (#913).
    pub const OLD_SCARBACK: CreatureTemplateId = CreatureTemplateId::new(21);
    /// The Southwood lynx (#989): an ambusher that stalks in and pounces.
    pub const FOREST_LYNX: CreatureTemplateId = CreatureTemplateId::new(22);
    /// The Eastwater Fen adder (#990): an ambusher that coils, hisses and strikes close.
    pub const MARSH_ADDER: CreatureTemplateId = CreatureTemplateId::new(23);
    /// The Greyfang cave bat (#995): a flier that roosts on the cave roof and dives.
    pub const CAVE_BAT: CreatureTemplateId = CreatureTemplateId::new(24);
    /// The Fenwater river crayfish (#996): an armoured bank ambusher whose front turns blows.
    pub const RIVER_CRAYFISH: CreatureTemplateId = CreatureTemplateId::new(25);
    /// The Southwood stag (#997): neutral but territorial; it charges a player who comes close.
    pub const SOUTHWOOD_STAG: CreatureTemplateId = CreatureTemplateId::new(26);
    /// The courier at the east gate once he drops his act (#1019).
    pub const REDBRAND_COURIER: CreatureTemplateId = CreatureTemplateId::new(27);
    /// The Sunken Shrine's guardian in its sealed vault (#1019): warded until a glyph exposes its
    /// weak point.
    pub const SHRINE_WARDEN: CreatureTemplateId = CreatureTemplateId::new(28);
    /// Cobb the Digger once he fights for the barrow's torc (#1019).
    pub const GRAVE_ROBBER: CreatureTemplateId = CreatureTemplateId::new(29);
    /// The Downs supply patrol's carrier, who bears its order pouch (#1019).
    pub const REDBRAND_PACKBEARER: CreatureTemplateId = CreatureTemplateId::new(30);
    /// The Millbrook badger (#998): neutral at its sett, guarded in front between flurries.
    pub const MILLBROOK_BADGER: CreatureTemplateId = CreatureTemplateId::new(31);
    /// The highland ram (#999): neutral but territorial; it rushes and shoves a player who
    /// comes close.
    pub const HIGHLAND_RAM: CreatureTemplateId = CreatureTemplateId::new(32);
    /// The Heron Pool's bog toad (#1000): it spits at range and hops in close.
    pub const BOG_TOAD: CreatureTemplateId = CreatureTemplateId::new(33);
    /// Westmere Tarn's great lurker (#1019): it rises only for Brann's lure at the beck's mouth.
    pub const OLD_TARNJAW: CreatureTemplateId = CreatureTemplateId::new(34);
    /// Ironback (#1388), the territorial rare: a great scarred boar in a Southwood rock hollow.
    pub const IRONBACK: CreatureTemplateId = CreatureTemplateId::new(35);
    /// The Redbrand Deserter (#1388), the wandering rare: a former enforcer roaming abandoned
    /// camps on the Westwood Track.
    pub const SMALL_DUMMY: CreatureTemplateId = CreatureTemplateId::new(37);
    pub const TALL_DUMMY: CreatureTemplateId = CreatureTemplateId::new(38);
    pub const ARMORED_DUMMY: CreatureTemplateId = CreatureTemplateId::new(39);
    pub const REDBRAND_DESERTER: CreatureTemplateId = CreatureTemplateId::new(36);

    /// Every named ID above; loading `creatures/` checks each names one template.
    pub(super) const NAMED: [CreatureTemplateId; 41] = [
        YARD_PARTNER,
        HORN_SCOUT,
        PATROL_RAIDER,
        TIMBER_WOLF,
        YOUNG_BOAR,
        GRAIN_RAT,
        FIELD_MARAUDER,
        MIREFIN_LURKER,
        REDBRAND_BANDIT,
        GARRICK_REDBRAND,
        REDBRAND_CROSSBOWMAN,
        CRATE,
        BARREL,
        EXPLOSIVE_BARREL,
        FENCE,
        HILL_OGRE,
        HEAVY_CRATE,
        BOULDER,
        REDBRAND_BRUTE,
        BROWN_BEAR,
        CAVE_SPIDER,
        MARSH_LURKER,
        OLD_SCARBACK,
        FOREST_LYNX,
        MARSH_ADDER,
        CAVE_BAT,
        RIVER_CRAYFISH,
        SOUTHWOOD_STAG,
        REDBRAND_COURIER,
        SHRINE_WARDEN,
        GRAVE_ROBBER,
        REDBRAND_PACKBEARER,
        MILLBROOK_BADGER,
        HIGHLAND_RAM,
        BOG_TOAD,
        OLD_TARNJAW,
        IRONBACK,
        SMALL_DUMMY,
        TALL_DUMMY,
        ARMORED_DUMMY,
        REDBRAND_DESERTER,
    ];
}

/// Idle creatures wander within 6 m of their spawn point.
pub const WANDER_RADIUS_UNITS: i32 = 600;
/// Wolf 108 at the den clearing where the Wolfrun Trail ends: always level 1, a new hunter's first
/// fight (#861; `content/greyhaven/spawns/`).
pub(super) const DEN_WOLF: u32 = 108;
/// Released spirits return beside the graveyard, south of the gravestones'
/// western end and clear of houses.
pub const GRAVEYARD: [i32; 2] = [-2_000, 4_150];

/// The creature templates (#1557, #1564): one committed file per [`CreatureFamily`], whose stem is
/// the family's name, parsed once.
const CREATURES: [(&str, &str); 19] = content_files!("creatures":
    "adder", "badger", "bat", "bear", "boar", "crayfish", "lurker", "lynx", "marauder",
    "mirefin", "ogre", "prop", "ram", "redbrand", "spider", "stag", "toad", "vermin", "wolf",
);

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct CreaturesSource {
    version: u32,
    #[serde(default, rename = "note")]
    _note: mmorpg_core::content_sources::Note,
    templates: Vec<TemplateSource>,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct TemplateSource {
    id: u32,
    name: String,
    #[serde(default, rename = "note")]
    _note: mmorpg_core::content_sources::Note,
    /// A [`CreatureBehaviour::name`]; a prop also names its [`PropKind::name`] in `prop`.
    behaviour: String,
    #[serde(default)]
    prop: Option<String>,
    levels: [u8; 2],
    elite: bool,
    health: u32,
    health_per_level: u32,
    damage: [u16; 2],
    damage_per_level: u16,
    swing_ms: u32,
    respawn_ms: u32,
    /// The collision box's half extents, for a body whose width is not derived: humanoids,
    /// props, and beasts wider than they are tall.
    #[serde(default)]
    half_extents_cm: Option<[i32; 3]>,
    /// The body's one height (#1692) for a beast whose capsule takes its radius from its width
    /// (`hurt::body::collision_half_width`): its box is that height and that width.
    #[serde(default)]
    height_cm: Option<i32>,
    /// The foe it is under the fresh fighting rules (#1916): a name of `content/fight/foes.json`.
    /// Only a zone that plays by those rules gives it that body and those attacks.
    #[serde(default)]
    fight: Option<String>,
}

/// A template's collision box: authored, or for a beast whose radius comes from its width
/// (owner decision, Atlas 5.2.i1692) its height and the width its body description derives.
fn template_half_extents(
    row: &TemplateSource,
    family: CreatureFamily,
    prop: bool,
) -> Result<[i32; 3], String> {
    let derived = |height: i32| {
        mmorpg_core::hurt_volume::family_plan(family)
            .filter(|_| !prop)
            .and_then(|plan| mmorpg_core::hurt::body::collision_half_width(plan, height))
    };
    match (row.half_extents_cm, row.height_cm) {
        (Some(half), None) => match derived(2 * half[1]) {
            Some(width) => Err(format!(
                "template {} ({}): a {family:?} collides at its width ({width} cm across at \
                 {} cm, #1692); give its `height_cm` instead of `half_extents_cm`",
                row.id,
                row.name,
                2 * half[1]
            )),
            None => Ok(half),
        },
        (None, Some(height)) if height > 0 && height % 2 == 0 => derived(height)
            .map(|width| [width, height / 2, width])
            .ok_or_else(|| {
                format!(
                    "template {} ({}): a {family:?} {height} cm tall has no width derived from its \
                     body; give its `half_extents_cm`",
                    row.id, row.name
                )
            }),
        (None, Some(height)) => Err(format!(
            "template {} ({}): height_cm {height} is not a positive even number",
            row.id, row.name
        )),
        _ => Err(format!(
            "template {} ({}): give exactly one of `height_cm` and `half_extents_cm`",
            row.id, row.name
        )),
    }
}

/// Every family file's templates, ordered by ID.
fn parse_templates(files: &[(&str, &str)]) -> Result<Vec<CreatureTemplate>, String> {
    let mut ids = BTreeSet::new();
    let mut parsed = Vec::new();
    for &(stem, source) in files {
        let family = CreatureFamily::VARIANTS
            .iter()
            .copied()
            .find(|family| family.name() == stem)
            .ok_or_else(|| format!("creatures/{stem}.json: unknown family"))?;
        let source: CreaturesSource = serde_json::from_str(source)
            .map_err(|error| format!("creatures/{stem}.json: {error}"))?;
        if source.version != 1 {
            return Err(format!(
                "creatures/{stem}.json: unknown version {}",
                source.version
            ));
        }
        for row in source.templates {
            parsed.push(parse_template(row, family, &mut ids)?);
        }
    }
    parsed.sort_by_key(|template| template.id);
    let named: BTreeSet<_> = templates::NAMED.into_iter().collect();
    if named.len() != templates::NAMED.len() {
        return Err("two named creature templates share an ID".to_owned());
    }
    if let Some(missing) = named.difference(&ids).next() {
        return Err(format!(
            "named creature template {} is missing",
            missing.get()
        ));
    }
    Ok(parsed)
}

fn parse_template(
    row: TemplateSource,
    family: CreatureFamily,
    ids: &mut BTreeSet<CreatureTemplateId>,
) -> Result<CreatureTemplate, String> {
    let id = CreatureTemplateId::new(row.id);
    if !ids.insert(id) {
        return Err(format!("creature template {} appears twice", row.id));
    }
    let behaviour = match (row.behaviour.as_str(), row.prop.as_deref()) {
        ("aggressive", None) => CreatureBehaviour::Aggressive,
        ("neutral", None) => CreatureBehaviour::Neutral,
        ("prop", Some(kind)) => CreatureBehaviour::Prop(
            PropKind::VARIANTS
                .iter()
                .copied()
                .find(|prop| prop.name() == kind)
                .ok_or_else(|| format!("template {}: unknown prop {kind:?}", row.id))?,
        ),
        (behaviour, prop) => {
            return Err(format!(
                "template {}: behaviour {behaviour:?} with prop {prop:?}",
                row.id
            ));
        }
    };
    let swing_ticks = u16::try_from(mmorpg_core::long_ticks_from_ms(row.swing_ms))
        .map_err(|_| format!("template {}: swing too long", row.id))?;
    let half_extents = template_half_extents(
        &row,
        family,
        matches!(behaviour, CreatureBehaviour::Prop(_)),
    )?;
    Ok(CreatureTemplate {
        id,
        name: row.name,
        family,
        behaviour,
        min_level: row.levels[0],
        max_level: row.levels[1],
        elite: row.elite,
        health: row.health,
        health_per_level: row.health_per_level,
        damage: row.damage,
        damage_per_level: row.damage_per_level,
        swing_ticks,
        respawn_ticks: mmorpg_core::long_ticks_from_ms(row.respawn_ms),
        half_extents,
    })
}

/// The creature files the loaders read (#1591).
pub(crate) fn files() -> Vec<File> {
    File::dir(
        "creatures",
        "creatures",
        &CREATURES,
        shape::<CreaturesSource>,
    )
}

/// Every creature template of `sources`, ordered by ID.
pub(crate) fn load(sources: Sources) -> Result<Vec<CreatureTemplate>, String> {
    parse_templates(&sources.dir("creatures", &CREATURES))
}

#[cfg(test)]
pub(crate) fn schemas() -> Vec<(&'static str, schemars::Schema)> {
    vec![("creatures", schemars::schema_for!(CreaturesSource))]
}

/// The foe each template names under the fresh fighting rules (#1916), by template ID.
fn parse_foes(files: &[(&str, &str)]) -> Result<Vec<(CreatureTemplateId, String)>, String> {
    let mut foes = Vec::new();
    for &(stem, source) in files {
        let source: CreaturesSource = serde_json::from_str(source)
            .map_err(|error| format!("creatures/{stem}.json: {error}"))?;
        foes.extend(
            source
                .templates
                .into_iter()
                .filter_map(|row| Some((CreatureTemplateId::new(row.id), row.fight?))),
        );
    }
    foes.sort();
    Ok(foes)
}

static FOES: LazyLock<Vec<(CreatureTemplateId, String)>> = LazyLock::new(|| {
    parse_foes(&sources::active().dir("creatures", &CREATURES))
        .expect("committed Greyhaven creatures are valid")
});

/// The foe each creature template is under the fresh fighting rules (#1916, `fight` in its
/// file), by template ID: what a zone that binds those rules gives it ([`mmorpg_core::ZoneContent::with_foes`]).
#[must_use]
pub fn foes() -> Vec<(CreatureTemplateId, String)> {
    FOES.clone()
}

static TEMPLATES: LazyLock<Vec<CreatureTemplate>> =
    LazyLock::new(|| load(sources::active()).expect("committed Greyhaven creatures are valid"));

pub(crate) fn creature_templates() -> Vec<CreatureTemplate> {
    TEMPLATES.clone()
}

/// The training yard's lesson opponents (#1633: core's apprenticeship drills name these IDs),
/// waiting off the map until a recruit starts their encounter.
fn apprenticeship_spawns() -> impl Iterator<Item = CreatureSpawn> {
    use mmorpg_core::apprenticeship::{
        FARM_RAIDERS, RAID_AT, REINFORCEMENT, ROAD_RAIDER, SCOUT, SPARRING_PARTNER,
    };
    use templates::{HORN_SCOUT, PATROL_RAIDER, REDBRAND_BANDIT, YARD_PARTNER};
    [
        (SPARRING_PARTNER, YARD_PARTNER, [-530, 920], 1),
        (SCOUT, HORN_SCOUT, [3550, 2380], 2),
        (REINFORCEMENT, HORN_SCOUT, [4200, 100], 2),
        (ROAD_RAIDER, PATROL_RAIDER, RAID_AT, 3),
        (FARM_RAIDERS[0], REDBRAND_BANDIT, [6440, 3420], 4),
        (FARM_RAIDERS[1], REDBRAND_BANDIT, [6680, 3420], 4),
    ]
    .into_iter()
    .map(|(id, template, position, level)| CreatureSpawn {
        id,
        template,
        position,
        facing: mmorpg_core::trig::facing::WEST,
        wander_radius: 0,
        levels: Some([level, level]),
    })
}

pub(super) fn creature_spawns() -> Vec<CreatureSpawn> {
    // The areas' static creatures and props (`content/greyhaven/spawns/`, #1564), then the training
    // dummies (`content/greyhaven/practice-yard.json`, #1575) and the spawns that events, quests
    // and encounters own.
    super::spawns::creature_spawns()
        .iter()
        .cloned()
        .chain(super::practice_yard::spawns())
        .chain(apprenticeship_spawns())
        .chain(super::raid::raider_spawns())
        // The Greyfang Approach's Redbrand patrol (#911).
        .chain(super::redbrand_patrol::spawns())
        // The Eastwater Fen wolf pack (#932).
        .chain(super::fen_pack::spawns())
        // The Rimewood signal post, a target-priority fight (#952).
        .chain(super::signal_post::spawns())
        // Trapper Sela's hunt's bear (#991).
        .chain(super::hunt::spawns())
        // Peddler Rowan's cart robbers (#992).
        .chain(super::cart::spawns())
        // The Sunken Shrine's warden in its sealed vault (#1019).
        .chain(super::shrine::vault::spawns())
        // The Core Vale's confrontation foes (#1019).
        .chain(super::quests::spawns())
        // The prowlers of the watch over Lise's fold (#1019).
        .chain(super::flock::spawns())
        // The granary's raiders (#1019).
        .chain(super::granary::raider_spawns())
        // Barrowdown's grave robber once he fights (#1019).
        .chain(super::barrowdown::spawns())
        // The Downs road's supply patrol, standing only while it marches (#1019).
        .chain(super::downs::spawns())
        // Fenford's crossing raiders, standing only while Carter Aldo crosses (#1019).
        .chain(super::fenford::spawns())
        // Westmere Lodge's night raiders and Old Tarnjaw, standing only when called (#1019).
        .chain(super::westmere::spawns())
        .collect()
}

pub(super) fn npcs() -> Vec<Npc> {
    npcs_with(super::spawns::npcs())
}

/// The areas' stationary NPCs `placed` (`content/greyhaven/spawns/`, #1564), then the ones quests
/// own.
pub(crate) fn npcs_with(placed: &[Npc]) -> Vec<Npc> {
    placed
        .iter()
        .cloned()
        // The farmland tower's watchman (#1019).
        .chain(super::hamlet_stories::npcs())
        // Lise's stray ewe and her fold's ewes (#1019).
        .chain(super::flock::npcs())
        // Barrowdown's grave robber (#1019).
        .chain(super::barrowdown::npcs())
        // The Downs road's lookout (#1019).
        .chain(super::downs::npcs())
        // Fenford's watchman at the ford, the boatman above it, the carter on the south bank and
        // the reed-cutter on the Marsh Lake's island (#1019).
        .chain(super::fenford::npcs())
        .collect()
}

/// Creature abilities of this revision.
#[must_use]
pub fn creature_abilities() -> Vec<(CreatureTemplateId, mmorpg_core::AbilityId)> {
    vec![
        (
            templates::GARRICK_REDBRAND,
            mmorpg_core::ability::ids::REDBRAND_WHIRL,
        ),
        (
            templates::MIREFIN_LURKER,
            mmorpg_core::ability::ids::MUCK_BOLT,
        ),
        (templates::BOG_TOAD, mmorpg_core::ability::ids::BOG_SPIT),
        (
            templates::REDBRAND_BANDIT,
            mmorpg_core::ability::ids::CRUDE_BANDAGE,
        ),
        (
            templates::REDBRAND_CROSSBOWMAN,
            mmorpg_core::ability::ids::CROSSBOW_BOLT,
        ),
        (templates::HILL_OGRE, mmorpg_core::ability::ids::STOMP),
        (
            templates::REDBRAND_BRUTE,
            mmorpg_core::ability::ids::OVERHEAD_SMASH,
        ),
        // The rares (#1388): telegraphed specials a player answers by where it stands. Ironback
        // rears and stamps the ground around it; the Deserter smashes down the arc before him.
        (templates::IRONBACK, mmorpg_core::ability::ids::STOMP),
        (
            templates::REDBRAND_DESERTER,
            mmorpg_core::ability::ids::OVERHEAD_SMASH,
        ),
    ]
}

/// The Redbrand Brute's shield stops arrows, bolts and melee blows at its front (#160, #953).
#[must_use]
pub fn shielded() -> Vec<CreatureTemplateId> {
    vec![templates::REDBRAND_BRUTE]
}

/// Greyhaven's shielded templates: the Brute ([`shielded`]), the River Crayfish, whose shell
/// and claws turn blows at its front the same way (#996), and the Millbrook Badger, hunkered
/// low behind its guard between flurries (#998).
#[must_use]
pub fn greyhaven_shielded() -> Vec<CreatureTemplateId> {
    let mut shields = shielded();
    shields.push(templates::RIVER_CRAYFISH);
    shields.push(templates::MILLBROOK_BADGER);
    shields.push(templates::ARMORED_DUMMY);
    shields
}

/// Garrick Redbrand is the shared outdoor boss (#276): +60% health and +10% damage per extra
/// participant (up to five), and his camp rallies at the mine mouth for 20 s when he falls.
#[must_use]
pub fn bosses() -> Vec<mmorpg_core::BossRules> {
    vec![mmorpg_core::BossRules {
        template: templates::GARRICK_REDBRAND,
        health_percent_per_extra: 60,
        damage_percent_per_extra: 10,
        engage_radius: 2_500,
        reaction_radius: 3_000,
        reaction_ticks: mmorpg_core::ticks_from_ms(20_000),
        rally_point: [0, -10_100],
    }]
}

/// Tanner Hilda Brook (NPC 2) works by her tannery and spends the night in the inn's common
/// room, crossing the square and opening the inn door on the way (#158, Atlas 5.1.45). Her
/// quests stay available wherever she is. Marshal Elden Greywatch (NPC 1) walks home to house
/// 103 at dusk and sleeps by his bed until dawn (#158, Atlas 5.1.48). Hilda takes a chair at the
/// inn's table for the night; Apprentice Finn (NPC 21) sits on the market bench by day (#619).
pub(crate) fn routines() -> Vec<mmorpg_core::NpcRoutine> {
    let mut routines = vec![
        mmorpg_core::NpcRoutine {
            npc: NpcId::new(1),
            path: super::marshal_house::path(),
            home_facing: super::marshal_house::BEDSIDE_FACING,
            door: Some(super::marshal_house::DOOR),
            home_seat: None,
            work_seat: None,
            errands: Vec::new(),
        },
        mmorpg_core::NpcRoutine {
            npc: NpcId::new(2),
            path: vec![
                [-1_500, 2_000],
                [1_500, 1_000],
                [1_500, 620],
                [1_500, 350],
                [1_600, 100],
                [1_302, 10],
            ],
            home_facing: 32_768,
            door: Some(super::inn::DOOR),
            home_seat: Some(SeatId::new(3)),
            work_seat: None,
            errands: Vec::new(),
        },
        mmorpg_core::NpcRoutine {
            npc: NpcId::new(21),
            path: vec![[2_300, 2_700]],
            home_facing: 16_384,
            door: None,
            home_seat: None,
            work_seat: Some(SeatId::new(1)),
            errands: Vec::new(),
        },
    ];
    // Everyone else's day (#819).
    routines.extend(super::residents::routines());
    routines
}

/// The authored seats (#619): the market bench's two places, then two chairs at the inn's third
/// table. Stable IDs; add new ones at the end.
pub(crate) fn seats() -> Vec<mmorpg_core::Seat> {
    use super::{inn, market};
    let [x, z] = market::BENCH;
    let bench = [(1, -1), (2, 1)].map(|(id, side)| mmorpg_core::Seat {
        id: SeatId::new(id),
        stand: [
            x + side * market::BENCH_SEAT_OFFSET,
            z + market::BENCH_STAND_Z,
        ],
        root: [
            x + side * market::BENCH_SEAT_OFFSET,
            z + market::BENCH_ROOT_Z,
        ],
        facing: 0,
    });
    let chairs = inn::SEATS.map(|(id, chair)| mmorpg_core::Seat {
        id: SeatId::new(id),
        stand: [inn::ORIGIN[0] + chair, inn::ORIGIN[2] + inn::SEAT_STAND_Z],
        root: [inn::ORIGIN[0] + chair, inn::ORIGIN[2] + inn::SEAT_ROOT_Z],
        facing: 32_768,
    });
    bench.into_iter().chain(chairs).collect()
}

/// Bram (NPC 3) closes his shop at night (#158, Atlas 5.1.47), and so does Trader Maren at Fenford
/// (NPC 42, #826).
pub(crate) fn closed_at_night() -> Vec<NpcId> {
    vec![NpcId::new(3), NpcId::new(42)]
}

#[cfg(test)]
mod tests {
    use super::super::files::{listed, stems};
    use super::*;

    #[test]
    fn the_compiled_family_list_matches_the_content_directory() {
        assert_eq!(stems(&CREATURES), listed("creatures"));
    }

    #[test]
    fn a_template_in_an_unknown_familys_file_is_refused() {
        let error = parse_templates(&[("dragon", r#"{"version": 1, "templates": []}"#)])
            .err()
            .unwrap();
        assert!(error.contains("unknown family"), "{error}");
    }
}
