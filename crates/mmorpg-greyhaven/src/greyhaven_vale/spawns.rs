//! A zone's static units as a level designer places them (#1564): one file per named area,
//! `content/<zone>/spawns/<area>.json`, holding the area's ordinary respawning creatures,
//! breakable props and stationary NPCs. Greyhaven's are listed here ([`load`]); another zone
//! passes its own ([`load_in`], #2118).
//!
//! Each file names its area from the zone's `areas.json`, and every row in it stands
//! inside that area. Rows come in groups, each with an optional design `note`; a group may give
//! its rows' creature (props: `prop`; NPCs: `role`), `wander` radius and `levels`, and a row may
//! set its own. Positions (`at`) and wander radii are in centimetres (units), facings a compass
//! point (`south` is +Z, `east` +X) or a yaw (65 536 to the turn). Creatures and props are named
//! by template (`content/greyhaven/creatures/`), NPCs by name. A creature without `wander` idles
//! within [`super::units::WANDER_RADIUS_UNITS`] of its spawn; a prop never moves. Spawn and NPC
//! IDs stay the stable handles behaviour code refers to: loading checks every handle below
//! resolves.
//!
//! Spawns owned by an event or quest policy (raids, the cart robbers, hunts, patrols, the
//! vault's warden, the confrontation foes, …) stay in their modules' code.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use serde::Deserialize;

use mmorpg_core::content_files;
use mmorpg_core::content_sources::{self as sources, File, Sources, shape};
use mmorpg_core::{CreatureBehaviour, CreatureSpawn, CreatureTemplate, Npc, NpcRole, ZoneAreas};
use mmorpg_core::{CreatureId, NpcId};

/// One file per named area with static units; the stem is the area's name in kebab case.
const AREAS: [(&str, &str); 25] = content_files!("greyhaven/spawns":
    "bandit-highlands", "barrowdown", "crown-foothills", "delving-heights", "delving-workings",
    "eastwater-fen", "farmland-and-hamlets", "fenford", "fenwater-crossing", "greyfang-approach",
    "greyfang-ridge", "greyfang-watch", "greyhaven-outpost", "hollowpine-reach", "hunters-camp",
    "kings-road-downs", "marsh-lake-wetlands", "millbrook-farm", "redbrand-hollow",
    "southmeadow-downs", "southwood", "stillwater-lake", "westmere-lodge", "westmere-woods",
    "wolfrun-woods",
);

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct AreaSource {
    version: u32,
    /// The area's name in `areas.json`.
    area: String,
    #[serde(default, rename = "note")]
    _note: mmorpg_core::content_sources::Note,
    #[serde(default)]
    creatures: Vec<CreatureGroup>,
    #[serde(default)]
    props: Vec<PropGroup>,
    #[serde(default)]
    npcs: Vec<NpcGroup>,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct CreatureGroup {
    #[serde(default, rename = "note")]
    _note: mmorpg_core::content_sources::Note,
    #[serde(default)]
    creature: Option<String>,
    #[serde(default)]
    wander: Option<i32>,
    #[serde(default)]
    levels: Option<[u8; 2]>,
    spawns: Vec<CreatureRow>,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct CreatureRow {
    id: u32,
    #[serde(default, rename = "note")]
    _note: mmorpg_core::content_sources::Note,
    #[serde(default)]
    creature: Option<String>,
    at: [i32; 2],
    facing: Facing,
    #[serde(default)]
    wander: Option<i32>,
    #[serde(default)]
    levels: Option<[u8; 2]>,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct PropGroup {
    #[serde(default, rename = "note")]
    _note: mmorpg_core::content_sources::Note,
    #[serde(default)]
    prop: Option<String>,
    spawns: Vec<PropRow>,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct PropRow {
    id: u32,
    #[serde(default, rename = "note")]
    _note: mmorpg_core::content_sources::Note,
    #[serde(default)]
    prop: Option<String>,
    at: [i32; 2],
    facing: Facing,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct NpcGroup {
    #[serde(default, rename = "note")]
    _note: mmorpg_core::content_sources::Note,
    /// An [`NpcRole::name`].
    #[serde(default)]
    role: Option<String>,
    people: Vec<NpcRow>,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct NpcRow {
    id: u32,
    name: String,
    #[serde(default, rename = "note")]
    _note: mmorpg_core::content_sources::Note,
    #[serde(default)]
    role: Option<String>,
    level: u8,
    at: [i32; 2],
    facing: Facing,
}

/// A compass point or a yaw.
#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(untagged)]
pub(crate) enum Facing {
    Yaw(u16),
    Compass(String),
}

/// The eight compass points by name: south faces +Z and each eighth turn on turns toward +X
/// ([`mmorpg_core::trig::facing`]).
const COMPASS: [(&str, u16); 8] = [
    ("south", 0),
    ("south-east", 8_192),
    ("east", 16_384),
    ("north-east", 24_576),
    ("north", 32_768),
    ("north-west", 40_960),
    ("west", 49_152),
    ("south-west", 57_344),
];

impl Facing {
    pub(crate) fn yaw(&self) -> Result<u16, String> {
        match self {
            Self::Yaw(yaw) => Ok(*yaw),
            Self::Compass(name) => COMPASS
                .iter()
                .find(|(point, _)| point == name)
                .map(|&(_, yaw)| yaw)
                .ok_or_else(|| format!("unknown facing {name:?}")),
        }
    }
}

const ROLES: [NpcRole; 5] = [
    NpcRole::QuestGiver,
    NpcRole::Vendor,
    NpcRole::SpiritHealer,
    NpcRole::Guard,
    NpcRole::Resident,
];

/// The static units of every area file.
pub(crate) struct Placed {
    pub creatures: Vec<CreatureSpawn>,
    pub npcs: Vec<Npc>,
}

/// The kebab-case file stem of an area's name: `King's Road Downs` is `kings-road-downs`.
fn stem_of(area: &str) -> String {
    area.chars()
        .filter(|c| *c != '\'')
        .map(|c| {
            if c == ' ' {
                '-'
            } else {
                c.to_ascii_lowercase()
            }
        })
        .collect()
}

/// A row's own value, else its group's.
fn either<T: Clone>(row: Option<&T>, group: Option<&T>) -> Option<T> {
    row.or(group).cloned()
}

/// The zone the area files stand in: its named areas, and where a terrain candidate stands a
/// spawn or an NPC instead of its row (#1598).
pub(crate) struct Ground<'a> {
    pub areas: &'a ZoneAreas,
    pub creature_at: fn(u32) -> Option<[i32; 2]>,
    pub npc_at: fn(u32) -> Option<[i32; 2]>,
}

impl<'a> Ground<'a> {
    /// A zone whose spawns and NPCs stand where their rows say.
    pub(crate) const fn of(areas: &'a ZoneAreas) -> Self {
        Self {
            areas,
            creature_at: |_| None,
            npc_at: |_| None,
        }
    }
}

fn parse(
    files: &[(&str, &str)],
    templates: &[CreatureTemplate],
    ground: &Ground,
) -> Result<Placed, String> {
    let by_name: BTreeMap<&str, &CreatureTemplate> = templates
        .iter()
        .map(|template| (template.name.as_str(), template))
        .collect();
    if by_name.len() != templates.len() {
        return Err("two creature templates share a name".to_owned());
    }
    let mut placed = Placed {
        creatures: Vec::new(),
        npcs: Vec::new(),
    };
    let mut spawn_ids = BTreeSet::new();
    let mut npc_ids = BTreeSet::new();
    for &(stem, source) in files {
        let file = format!("spawns/{stem}.json");
        let source: AreaSource =
            serde_json::from_str(source).map_err(|error| format!("{file}: {error}"))?;
        sources::version(source.version).map_err(|error| format!("{file}: {error}"))?;
        if stem_of(&source.area) != stem {
            return Err(format!("{file}: holds the area {:?}", source.area));
        }
        let inside = |id: u32, at: [i32; 2]| match ground
            .areas
            .area_at(at[0], at[1])
            .map(mmorpg_core::Area::name)
        {
            Some(area) if area == source.area => Ok(()),
            other => Err(format!(
                "{file}: {id} at {at:?} stands in {other:?}, not {:?}",
                source.area
            )),
        };
        let template = |id: u32, name: Option<String>| -> Result<&CreatureTemplate, String> {
            let name = name.ok_or_else(|| format!("{file}: spawn {id} names no template"))?;
            by_name
                .get(name.as_str())
                .copied()
                .ok_or_else(|| format!("{file}: spawn {id}: unknown template {name:?}"))
        };
        for group in source.creatures {
            for mut row in group.spawns {
                // A terrain candidate may stand the spawn elsewhere (#1598).
                row.at = (ground.creature_at)(row.id).unwrap_or(row.at);
                let creature = template(
                    row.id,
                    either(row.creature.as_ref(), group.creature.as_ref()),
                )?;
                if matches!(creature.behaviour, CreatureBehaviour::Prop(_)) {
                    return Err(format!(
                        "{file}: creature {} is the prop {:?}",
                        row.id, creature.name
                    ));
                }
                inside(row.id, row.at)?;
                if !spawn_ids.insert(row.id) {
                    return Err(format!("{file}: spawn {} appears twice", row.id));
                }
                placed.creatures.push(CreatureSpawn {
                    id: CreatureId::new(row.id),
                    template: creature.id,
                    position: row.at,
                    facing: row
                        .facing
                        .yaw()
                        .map_err(|error| format!("{file}: {error}"))?,
                    wander_radius: either(row.wander.as_ref(), group.wander.as_ref())
                        .unwrap_or(super::units::WANDER_RADIUS_UNITS),
                    levels: either(row.levels.as_ref(), group.levels.as_ref()),
                });
            }
        }
        for group in source.props {
            for mut row in group.spawns {
                // A terrain candidate may stand the spawn elsewhere (#1598).
                row.at = (ground.creature_at)(row.id).unwrap_or(row.at);
                let prop = template(row.id, either(row.prop.as_ref(), group.prop.as_ref()))?;
                if !matches!(prop.behaviour, CreatureBehaviour::Prop(_)) {
                    return Err(format!(
                        "{file}: prop {} is the creature {:?}",
                        row.id, prop.name
                    ));
                }
                inside(row.id, row.at)?;
                if !spawn_ids.insert(row.id) {
                    return Err(format!("{file}: spawn {} appears twice", row.id));
                }
                placed.creatures.push(CreatureSpawn {
                    id: CreatureId::new(row.id),
                    template: prop.id,
                    position: row.at,
                    facing: row
                        .facing
                        .yaw()
                        .map_err(|error| format!("{file}: {error}"))?,
                    wander_radius: 0,
                    levels: None,
                });
            }
        }
        for group in source.npcs {
            for mut row in group.people {
                row.at = (ground.npc_at)(row.id).unwrap_or(row.at);
                let role = either(row.role.as_ref(), group.role.as_ref())
                    .ok_or_else(|| format!("{file}: NPC {} has no role", row.id))?;
                let role = ROLES
                    .into_iter()
                    .find(|known| known.name() == role)
                    .ok_or_else(|| format!("{file}: NPC {}: unknown role {role:?}", row.id))?;
                inside(row.id, row.at)?;
                if !npc_ids.insert(row.id) {
                    return Err(format!("{file}: NPC {} appears twice", row.id));
                }
                placed.npcs.push(Npc {
                    id: NpcId::new(row.id),
                    name: row.name,
                    role,
                    level: row.level,
                    position: row.at,
                    facing: row
                        .facing
                        .yaw()
                        .map_err(|error| format!("{file}: {error}"))?,
                });
            }
        }
    }
    placed.creatures.sort_by_key(|spawn| spawn.id);
    placed.npcs.sort_by_key(|npc| npc.id);
    Ok(placed)
}

/// Greyhaven's `files`, with every handle its code refers to.
fn parse_greyhaven(
    files: &[(&str, &str)],
    templates: &[CreatureTemplate],
) -> Result<Placed, String> {
    let ground = Ground {
        areas: super::areas(),
        creature_at: super::world_changes::creature_at,
        npc_at: super::world_changes::npc_at,
    };
    let placed = parse(files, templates, &ground)?;
    check_handles(&placed)?;
    Ok(placed)
}

/// Code refers to these spawns and NPCs by ID: each must stand in some area file, as the
/// template its handle expects.
fn check_handles(placed: &Placed) -> Result<(), String> {
    use super::units::templates::*;
    use super::{
        badger, granary, highland_bandits, millbrook_defence, powder_watch, rares, rimewood,
        westmere,
    };
    let spawn = |id: u32| {
        placed
            .creatures
            .iter()
            .find(|spawn| spawn.id.get() == id)
            .ok_or_else(|| format!("spawn handle {id} is in no area file"))
    };
    // The powder watch's barrels and bandits, who keep their posts (#954).
    for barrel in powder_watch::BARRELS {
        if spawn(barrel.get())?.template != EXPLOSIVE_BARREL {
            return Err(format!(
                "powder barrel {} is no powder barrel",
                barrel.get()
            ));
        }
    }
    for post in powder_watch::PAIR
        .into_iter()
        .chain([powder_watch::COVERED])
    {
        let post = spawn(post.get())?;
        if post.template != REDBRAND_BANDIT
            || post.wander_radius != powder_watch::POST_WANDER_RADIUS_UNITS
        {
            return Err(format!(
                "powder watch bandit {} must keep its post",
                post.id.get()
            ));
        }
    }
    // The badger stands 1.5 m west of its sett's mouth, which the sett's dressing places (#998).
    let [x, z] = badger::SETT;
    if spawn(badger::BADGER)?.position != [x - 150, z] {
        return Err("the badger must stand 1.5 m west of badger::SETT".to_owned());
    }
    // The den wolf, a new hunter's first fight on the Wolfrun Trail, is always level 1 (#861).
    if spawn(super::units::DEN_WOLF)?.levels != Some([1, 1]) {
        return Err("the den wolf must be level 1".to_owned());
    }
    // The Highlands' Lookout crossbowman keeps to the tower's foot (#502).
    let lookout = spawn(highland_bandits::LOOKOUT.get())?;
    if lookout.template != REDBRAND_CROSSBOWMAN
        || lookout.wander_radius != highland_bandits::LOOKOUT_WANDER_RADIUS_UNITS
    {
        return Err("the Highlands lookout must be a crossbowman at the tower's foot".to_owned());
    }
    // The Rimewood scouts keep their formation round rimewood::PAIR_AT (#933).
    for (id, at) in rimewood::formation() {
        if spawn(id.get())?.position != at {
            return Err(format!(
                "Rimewood scout {} must keep the formation round rimewood::PAIR_AT",
                id.get()
            ));
        }
    }
    // The rares stand at the homes their encounters name: Ironback in its hollow, the Deserter at
    // the first camp of his route (#1388).
    for (id, template, at) in rares::homes() {
        let rare = spawn(id.get())?;
        if rare.template != template || rare.position != at {
            return Err(format!("rare {} must stand at its home", id.get()));
        }
    }
    let npc = |id: NpcId| {
        placed
            .npcs
            .iter()
            .find(|npc| npc.id == id)
            .ok_or_else(|| format!("NPC handle {} is in no area file", id.get()))
    };
    // The apprenticeship's wounded road guard stands where its drill expects him.
    if npc(NpcId::new(73))?.position != mmorpg_core::apprenticeship::GUARD_AT {
        return Err("the wounded road guard must stand at apprenticeship::GUARD_AT".to_owned());
    }
    let handles = [
        super::economy::STARTER_VENDOR,
        super::economy::FENFORD_TRADER,
        super::economy::SMITH,
        millbrook_defence::MARTA_MILL,
        millbrook_defence::FARMHAND_COLE,
        millbrook_defence::FARMHAND_EDDA,
        granary::GOODWIFE_ENA,
        granary::HAL_TOLLY,
        granary::WENNA_TOLLY,
        granary::BRAM_TOLLY,
        westmere::ANGLER_DUNN,
        westmere::DRIFTER_IVO,
        westmere::NETMENDER_GERDA,
        westmere::LODGE_HAND_ORM,
    ];
    for handle in handles.into_iter().chain(granary::GRANARY_HANDS) {
        npc(handle)?;
    }
    Ok(())
}

/// The area files the loaders read (#1591).
pub(crate) fn files() -> Vec<File> {
    files_in("greyhaven/spawns", &AREAS)
}

/// A zone's area files under `dir`.
pub(crate) fn files_in(dir: &str, files: &[(&'static str, &'static str)]) -> Vec<File> {
    File::dir(dir, "spawns", files, shape::<AreaSource>)
}

/// The static units of `sources`, their templates resolved against `templates`.
pub(crate) fn load(sources: Sources, templates: &[CreatureTemplate]) -> Result<Placed, String> {
    parse_greyhaven(&sources.dir("greyhaven/spawns", &AREAS), templates)
}

/// The static units of a zone's area `files` under `dir`, standing on its `ground`, their
/// templates resolved against `templates`.
pub(crate) fn load_in(
    sources: Sources,
    dir: &str,
    files: &[(&'static str, &'static str)],
    templates: &[CreatureTemplate],
    ground: &Ground,
) -> Result<Placed, String> {
    parse(&sources.dir(dir, files), templates, ground)
}

#[cfg(test)]
pub(crate) fn schemas() -> Vec<(&'static str, schemars::Schema)> {
    vec![("spawns", schemars::schema_for!(AreaSource))]
}

static PLACED: LazyLock<Placed> = LazyLock::new(|| {
    load(sources::active(), &super::units::creature_templates())
        .expect("committed Greyhaven spawns are valid")
});

/// The areas' static creatures and props, by ID.
pub(super) fn creature_spawns() -> &'static [CreatureSpawn] {
    &PLACED.creatures
}

/// The areas' stationary NPCs, by ID.
pub(super) fn npcs() -> &'static [Npc] {
    &PLACED.npcs
}

/// The NPC `id` of an area file. Panics on an unknown ID: callers pass the handles loading
/// checked.
pub(super) fn npc(id: NpcId) -> &'static Npc {
    PLACED
        .npcs
        .iter()
        .find(|npc| npc.id == id)
        .expect("NPC handles resolve")
}

#[cfg(test)]
mod tests {
    use super::super::files::with;
    use super::*;

    fn templates() -> Vec<CreatureTemplate> {
        super::super::units::creature_templates()
    }

    #[test]
    fn a_row_outside_its_area_is_refused() {
        let moved = r#"{"version": 1, "area": "Fenford", "creatures": [
            {"creature": "Timber Wolf", "spawns": [{"id": 1, "at": [0, 0], "facing": "north"}]}
        ]}"#;
        let error = parse_greyhaven(&with(&AREAS, "fenford", moved), &templates())
            .err()
            .unwrap();
        assert!(error.contains("not \"Fenford\""), "{error}");
    }

    #[test]
    fn a_prop_must_name_a_prop_template_and_a_creature_a_creature() {
        let fenford = npcs()
            .iter()
            .find(|npc| npc.name == "Trader Maren")
            .unwrap();
        let [x, z] = fenford.position;
        let prop_as_creature = format!(
            r#"{{"version": 1, "area": "Fenford", "creatures": [
                {{"creature": "Crate", "spawns": [{{"id": 1, "at": [{x}, {z}], "facing": 0}}]}}
            ]}}"#
        );
        let prop_as_creature: &'static str = Box::leak(prop_as_creature.into_boxed_str());
        let error = parse_greyhaven(&with(&AREAS, "fenford", prop_as_creature), &templates())
            .err()
            .unwrap();
        assert!(error.contains("is the prop"), "{error}");
    }

    #[test]
    fn a_handle_missing_from_every_file_is_refused() {
        let without_maren = AREAS
            .iter()
            .filter(|(stem, _)| *stem != "fenford")
            .copied()
            .collect::<Vec<_>>();
        let error = parse_greyhaven(&without_maren, &templates()).err().unwrap();
        assert!(error.contains("in no area file"), "{error}");
    }

    #[test]
    fn facings_read_compass_points_and_yaws() {
        assert_eq!(Facing::Compass("north-east".into()).yaw(), Ok(24_576));
        assert_eq!(Facing::Yaw(2_048).yaw(), Ok(2_048));
        assert!(Facing::Compass("up".into()).yaw().is_err());
        assert_eq!(stem_of("King's Road Downs"), "kings-road-downs");
    }
}
