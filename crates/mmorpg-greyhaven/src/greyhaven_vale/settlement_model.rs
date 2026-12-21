//! Greyhaven's typed settlement model (#1655, the Fenford pilot of campaign #1568): a settlement's
//! named places and people, authored as relations instead of coordinates in code comments, and
//! the properties its people take from three layers.
//!
//! - `content/greyhaven/archetypes.json`: reusable functional archetypes (innkeeper, miller,
//!   ferryman, …), each a set of properties: the chore held at work and on errands, and for a
//!   trader its buy-back rates.
//! - `content/greyhaven/settlements/<settlement>.json`: one settlement of
//!   [`super::settlements::SETTLEMENTS`]: its geographic `defaults` (the same properties), the
//!   item `origins` its stalls carry, its `places` by stable ID, each naming a structure of the
//!   settlement's table or a placed village prop by kind and position, and its `people` by NPC
//!   name, each with one archetype, the place it works at and the place it lives in, and any
//!   property of its own.
//!
//! A person's property resolves from its own explicit value, else its archetype's, else the
//! settlement's default (owner decisions 1, 2 and 15 of #1568), and each [`Sourced`] value keeps
//! the layer it came from. A trader's buy-back rates merge category by category the same way.
//! An archetype edit therefore reaches every person of the archetype on the next content build,
//! except where a person states its own value.
//!
//! Loading resolves names and checks the relations: each place is the structure or prop it says,
//! each person a single NPC with a routine whose walk home ends inside its home, its post near its
//! workplace and its home near its work unless it says why not (`lives_away`). The resolved
//! values feed what the game already runs: a vendor's markup and buy-back rates
//! ([`super::economy`], which refuses a vendor file that sets them too, and offers whose item
//! comes from no origin the settlement carries) and the presentation's chores
//! (`mmorpg-presentation/src/units/chores.rs`, which refuses a `chores.json` row for a settlement
//! person). Nothing here is read per tick: everything resolves once, when content loads.

use std::sync::LazyLock;

use serde::Deserialize;

use super::files::content_files;
use super::settlements::{self, Building};
use super::village_props;
use mmorpg_core::Npc;
use mmorpg_core::authoring::Entries;
use mmorpg_core::content_sources::{self as sources, File, Note, Sources, shape};
use mmorpg_core::{ItemCategory, NpcId, NpcRoutine};

/// The archetypes file, `content/greyhaven/archetypes.json`.
const ARCHETYPES_PATH: &str = "greyhaven/archetypes.json";
const ARCHETYPES: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../content/greyhaven/archetypes.json"
));

/// One file per migrated settlement; the stem is its name in kebab case.
const SETTLEMENTS: [(&str, &str); 1] = content_files!("settlements": "fenford");

/// How near a person's post stands to its workplace: 12 m from the place's footprint.
const WORK_REACH: i64 = 1_200;
/// How near a person's home stands to its workplace, centre to centre, unless it says why not.
const HOME_REACH: i64 = 6_000;

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct ArchetypesSource {
    version: u32,
    #[serde(rename = "note")]
    _note: Note,
    /// By name.
    archetypes: Entries<Traits>,
}

/// The properties a layer may set; a property it leaves out falls to the layer below.
#[derive(Default, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct Traits {
    #[serde(default, rename = "note")]
    _note: Note,
    /// The chore held at work by day, a `chores.json` chore.
    #[serde(default)]
    work: Option<String>,
    /// The chore held on every errand.
    #[serde(default)]
    errand: Option<String>,
    /// What a trader charges and pays back.
    #[serde(default)]
    vendor: Option<VendorTraits>,
}

#[derive(Default, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct VendorTraits {
    /// Percent of value charged for an offer without its own price.
    #[serde(default)]
    markup: Option<u32>,
    /// Percent of value paid back per item category name, `default` for the rest; merged
    /// category by category over the layers below.
    #[serde(default)]
    buys: Entries<u16>,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct SettlementSource {
    version: u32,
    /// The settlement's name in `settlements::SETTLEMENTS`.
    settlement: String,
    #[serde(rename = "note")]
    _note: Note,
    /// The settlement's geographic defaults, beneath every person's archetype.
    #[serde(default)]
    defaults: Traits,
    /// The item origins its stalls carry: every item its vendors offer names one of them.
    #[serde(default)]
    origins: Vec<String>,
    /// By stable ID.
    places: Entries<PlaceSource>,
    /// By NPC name.
    people: Entries<PersonSource>,
}

/// A named place: exactly one of a `structure` of the settlement's table or a placed village
/// `prop` (`settlement.props.<prop>`), standing at `at`.
#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct PlaceSource {
    name: String,
    #[serde(default, rename = "note")]
    _note: Note,
    #[serde(default)]
    structure: Option<StructureSource>,
    #[serde(default)]
    prop: Option<String>,
    /// The structure's centre or the prop's origin, in units.
    at: [i32; 2],
}

#[derive(Clone, Copy, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case")]
enum StructureSource {
    House,
    Farmhouse,
    Barn,
    Windmill,
    Well,
    Tower,
    Tent,
    Campfire,
    Crate,
    Barrel,
    Cart,
    Fence,
    Stone,
    Waystone,
    MineEntrance,
    Rock,
}

impl StructureSource {
    const fn building(self) -> Building {
        match self {
            Self::House => Building::House,
            Self::Farmhouse => Building::Farmhouse,
            Self::Barn => Building::Barn,
            Self::Windmill => Building::Windmill,
            Self::Well => Building::Well,
            Self::Tower => Building::Tower,
            Self::Tent => Building::Tent,
            Self::Campfire => Building::Campfire,
            Self::Crate => Building::Crate,
            Self::Barrel => Building::Barrel,
            Self::Cart => Building::Cart,
            Self::Fence => Building::Fence,
            Self::Stone => Building::Stone,
            Self::Waystone => Building::Waystone,
            Self::MineEntrance => Building::MineEntrance,
            Self::Rock => Building::Rock,
        }
    }
}

/// One person: its archetype, places and its own explicit properties.
#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct PersonSource {
    #[serde(default, rename = "note")]
    _note: Note,
    /// An `archetypes.json` archetype.
    archetype: String,
    /// The place it works at by day.
    works_at: String,
    /// The place it sleeps in, a structure.
    lives_at: String,
    /// Why it lives further than 60 m from its work, when it does.
    #[serde(default)]
    lives_away: Option<String>,
    #[serde(default)]
    work: Option<String>,
    #[serde(default)]
    errand: Option<String>,
    #[serde(default)]
    vendor: Option<VendorTraits>,
}

/// Which layer a resolved property came from (#1568 decision 2: property provenance).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Layer {
    /// The settlement's geographic default.
    Default,
    /// The person's archetype.
    Archetype,
    /// The person's own explicit value.
    Local,
}

impl Layer {
    /// Its name in a report.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Default => "settlement default",
            Self::Archetype => "archetype",
            Self::Local => "local",
        }
    }
}

/// A resolved property and the layer it came from.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Sourced<T> {
    pub value: T,
    pub from: Layer,
}

/// What a named place is.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PlaceKind {
    /// A structure of the settlement's table.
    Structure(Building),
    /// A placed village prop, `settlement.props.<name>`.
    Prop(&'static str),
}

/// A named place with its stable ID.
#[derive(Clone, Debug)]
pub struct Place {
    pub id: String,
    pub name: String,
    pub kind: PlaceKind,
    /// The structure's centre or the prop's origin, in units.
    pub at: [i32; 2],
    /// Its footprint `(min, max)` in units.
    pub footprint: ([i32; 2], [i32; 2]),
}

/// A trader's resolved terms.
#[derive(Clone, Debug)]
pub struct VendorTerms {
    pub markup: Sourced<u32>,
    /// Percent of value paid back by category name (`default` for the rest), in the order the
    /// layers first name them.
    pub buys: Vec<(String, Sourced<u16>)>,
}

/// A settlement person, resolved.
#[derive(Clone, Debug)]
pub struct Person {
    pub npc: NpcId,
    pub name: String,
    pub archetype: String,
    /// Place IDs.
    pub works_at: String,
    pub lives_at: String,
    pub lives_away: Option<String>,
    /// The chore at work; `None` for empty hands.
    pub work: Option<Sourced<String>>,
    /// The chore on every errand; `None` for empty hands.
    pub errand: Option<Sourced<String>>,
    /// How many errands its routine runs.
    pub errands: usize,
    /// Its terms, for a person whose archetype or own values make it a trader.
    pub vendor: Option<VendorTerms>,
}

impl Person {
    /// The chore of each of its routine's errands, in order.
    #[must_use]
    pub fn errand_chores(&self) -> Vec<Option<&str>> {
        vec![self.errand.as_ref().map(|chore| chore.value.as_str()); self.errands]
    }
}

/// A migrated settlement, resolved.
#[derive(Clone, Debug)]
pub struct Settlement {
    pub name: String,
    pub origins: Vec<String>,
    pub places: Vec<Place>,
    pub people: Vec<Person>,
}

impl Settlement {
    /// The place with stable ID `id`.
    #[must_use]
    pub fn place(&self, id: &str) -> Option<&Place> {
        self.places.iter().find(|place| place.id == id)
    }
}

/// Every migrated settlement.
#[derive(Clone, Debug, Default)]
pub struct Settlements {
    pub settlements: Vec<Settlement>,
}

impl Settlements {
    /// The settlement person named `name`, with its settlement.
    #[must_use]
    pub fn person(&self, name: &str) -> Option<(&Settlement, &Person)> {
        self.settlements.iter().find_map(|settlement| {
            settlement
                .people
                .iter()
                .find(|person| person.name == name)
                .map(|person| (settlement, person))
        })
    }

    /// Every settlement person.
    pub fn people(&self) -> impl Iterator<Item = &Person> {
        self.settlements
            .iter()
            .flat_map(|settlement| &settlement.people)
    }
}

/// The value of the first layer, highest first, that sets it.
fn resolve<T: Clone>(layers: [(Layer, Option<&T>); 3]) -> Option<Sourced<T>> {
    layers.into_iter().find_map(|(from, value)| {
        value.map(|value| Sourced {
            value: value.clone(),
            from,
        })
    })
}

/// The squared distance from `point` to the rectangle `(min, max)`.
fn distance_squared(point: [i32; 2], (min, max): ([i32; 2], [i32; 2])) -> i64 {
    let gap = |axis: usize| {
        let below = i64::from(min[axis]) - i64::from(point[axis]);
        let above = i64::from(point[axis]) - i64::from(max[axis]);
        below.max(above).max(0)
    };
    gap(0).pow(2) + gap(1).pow(2)
}

fn inside(point: [i32; 2], footprint: ([i32; 2], [i32; 2])) -> bool {
    distance_squared(point, footprint) == 0
}

/// The footprint of prop `prop` as placed: its solid parts' boxes, turned.
fn prop_footprint(prop: &village_props::Prop) -> ([i32; 2], [i32; 2]) {
    let mut min = prop.position;
    let mut max = prop.position;
    for part in village_props::parts(prop.name) {
        let (low, high) = part.bounds();
        for corner in [
            [low[0], low[2]],
            [low[0], high[2]],
            [high[0], low[2]],
            [high[0], high[2]],
        ] {
            let [dx, dz] = prop.turn(corner);
            let at = [prop.position[0] + dx, prop.position[1] + dz];
            for axis in 0..2 {
                min[axis] = min[axis].min(at[axis]);
                max[axis] = max[axis].max(at[axis]);
            }
        }
    }
    (min, max)
}

fn parse_place(
    file: &str,
    table: &settlements::Settlement,
    id: String,
    row: PlaceSource,
) -> Result<Place, String> {
    let (kind, footprint) = match (row.structure, row.prop) {
        (Some(structure), None) => {
            let building = structure.building();
            let &(_, _, size, _) = table
                .structures
                .iter()
                .find(|(kind, centre, ..)| *kind == building && *centre == row.at)
                .ok_or_else(|| {
                    format!(
                        "{file}: place {id:?}: {} has no {building:?} centred at {:?}",
                        table.name, row.at
                    )
                })?;
            let half = [size[0] / 2, size[1] / 2];
            (
                PlaceKind::Structure(building),
                (
                    [row.at[0] - half[0], row.at[1] - half[1]],
                    [row.at[0] + half[0], row.at[1] + half[1]],
                ),
            )
        }
        (None, Some(name)) => {
            let prop = village_props::PROPS
                .iter()
                .chain(&village_props::SETTLEMENT_PROPS)
                .find(|prop| prop.name == name && prop.position == row.at)
                .ok_or_else(|| {
                    format!(
                        "{file}: place {id:?}: no {name:?} prop stands at {:?}",
                        row.at
                    )
                })?;
            (PlaceKind::Prop(prop.name), prop_footprint(prop))
        }
        _ => {
            return Err(format!(
                "{file}: place {id:?} names exactly one of structure and prop"
            ));
        }
    };
    Ok(Place {
        id,
        name: row.name,
        kind,
        at: row.at,
        footprint,
    })
}

/// A trader's terms over the three layers, or `None` when neither its archetype nor its own
/// values make it one.
fn vendor_terms(
    file: &str,
    name: &str,
    defaults: Option<&VendorTraits>,
    archetype: Option<&VendorTraits>,
    local: Option<&VendorTraits>,
) -> Result<Option<VendorTerms>, String> {
    if archetype.is_none() && local.is_none() {
        return Ok(None);
    }
    let markup = resolve([
        (Layer::Local, local.and_then(|terms| terms.markup.as_ref())),
        (
            Layer::Archetype,
            archetype.and_then(|terms| terms.markup.as_ref()),
        ),
        (
            Layer::Default,
            defaults.and_then(|terms| terms.markup.as_ref()),
        ),
    ])
    .ok_or_else(|| format!("{file}: {name:?} is a trader, but no layer sets its markup"))?;
    let mut buys: Vec<(String, Sourced<u16>)> = Vec::new();
    for (from, layer) in [
        (Layer::Default, defaults),
        (Layer::Archetype, archetype),
        (Layer::Local, local),
    ] {
        for (category, rate) in layer.iter().flat_map(|terms| &terms.buys.0) {
            if category != "default" && ItemCategory::from_name(category).is_none() {
                return Err(format!(
                    "{file}: {name:?} buys unknown category {category:?} ({})",
                    from.name()
                ));
            }
            let sourced = Sourced { value: *rate, from };
            match buys.iter_mut().find(|(named, _)| named == category) {
                Some((_, held)) => *held = sourced,
                None => buys.push((category.clone(), sourced)),
            }
        }
    }
    Ok(Some(VendorTerms { markup, buys }))
}

fn parse_settlement(
    file: &str,
    source: &str,
    archetypes: &[(String, Traits)],
    npcs: &[Npc],
    routines: &[NpcRoutine],
) -> Result<Settlement, String> {
    let source: SettlementSource =
        serde_json::from_str(source).map_err(|error| format!("{file}: {error}"))?;
    if source.version != 1 {
        return Err(format!("{file}: unknown version {}", source.version));
    }
    let table = settlements::SETTLEMENTS
        .iter()
        .find(|settlement| settlement.name == source.settlement)
        .ok_or_else(|| format!("{file}: no settlement is named {:?}", source.settlement))?;
    if let Some(origin) = source.origins.iter().find(|origin| origin.is_empty()) {
        return Err(format!("{file}: an empty origin {origin:?}"));
    }
    let places = source
        .places
        .0
        .into_iter()
        .map(|(id, row)| parse_place(file, table, id, row))
        .collect::<Result<Vec<_>, String>>()?;
    let place = |name: &str, id: &str| {
        places
            .iter()
            .find(|place| place.id == id)
            .ok_or_else(|| format!("{file}: {name:?}: no place {id:?}"))
    };
    let defaults = &source.defaults;
    let mut people = Vec::with_capacity(source.people.0.len());
    for (name, row) in source.people.0 {
        let mut named = npcs.iter().filter(|npc| npc.name == name);
        let npc = match (named.next(), named.next()) {
            (Some(npc), None) => npc,
            _ => return Err(format!("{file}: no single NPC is named {name:?}")),
        };
        let archetype = archetypes
            .iter()
            .find(|(archetype, _)| *archetype == row.archetype)
            .map(|(_, traits)| traits)
            .ok_or_else(|| format!("{file}: {name:?}: no archetype {:?}", row.archetype))?;
        let works_at = place(&name, &row.works_at)?;
        let lives_at = place(&name, &row.lives_at)?;
        if !matches!(lives_at.kind, PlaceKind::Structure(_)) {
            return Err(format!(
                "{file}: {name:?} lives at {:?}, which is no structure",
                lives_at.id
            ));
        }
        if distance_squared(npc.position, works_at.footprint) > WORK_REACH.pow(2) {
            return Err(format!(
                "{file}: {name:?} stands at {:?}, over 12 m from {:?}",
                npc.position, works_at.id
            ));
        }
        let routine = routines
            .iter()
            .find(|routine| routine.npc == npc.id)
            .ok_or_else(|| format!("{file}: {name:?} has no routine"))?;
        let home = routine.path.last().copied().unwrap_or(npc.position);
        if !inside(home, lives_at.footprint) {
            return Err(format!(
                "{file}: {name:?}'s walk home ends at {home:?}, outside {:?}",
                lives_at.id
            ));
        }
        let apart = distance_squared(works_at.at, (lives_at.at, lives_at.at));
        match (&row.lives_away, apart > HOME_REACH.pow(2)) {
            (None, true) => {
                return Err(format!(
                    "{file}: {name:?} lives over 60 m from its work at {:?}; say why in lives_away",
                    works_at.id
                ));
            }
            (Some(_), false) => {
                return Err(format!(
                    "{file}: {name:?} lives within 60 m of its work; drop lives_away"
                ));
            }
            _ => {}
        }
        let work = resolve([
            (Layer::Local, row.work.as_ref()),
            (Layer::Archetype, archetype.work.as_ref()),
            (Layer::Default, defaults.work.as_ref()),
        ]);
        let errand = resolve([
            (Layer::Local, row.errand.as_ref()),
            (Layer::Archetype, archetype.errand.as_ref()),
            (Layer::Default, defaults.errand.as_ref()),
        ]);
        let vendor = vendor_terms(
            file,
            &name,
            defaults.vendor.as_ref(),
            archetype.vendor.as_ref(),
            row.vendor.as_ref(),
        )?;
        people.push(Person {
            npc: npc.id,
            name,
            archetype: row.archetype,
            works_at: row.works_at,
            lives_at: row.lives_at,
            lives_away: row.lives_away,
            work,
            errand,
            errands: routine.errands.len(),
            vendor,
        });
    }
    Ok(Settlement {
        name: source.settlement,
        origins: source.origins,
        places,
        people,
    })
}

fn parse(
    archetypes: &str,
    files: &[(&str, &str)],
    npcs: &[Npc],
    routines: &[NpcRoutine],
) -> Result<Settlements, String> {
    let archetypes: ArchetypesSource =
        serde_json::from_str(archetypes).map_err(|error| format!("archetypes.json: {error}"))?;
    if archetypes.version != 1 {
        return Err(format!(
            "archetypes.json: unknown version {}",
            archetypes.version
        ));
    }
    let mut settlements: Vec<Settlement> = Vec::with_capacity(files.len());
    for (stem, source) in files {
        let file = format!("settlements/{stem}.json");
        let settlement = parse_settlement(&file, source, &archetypes.archetypes.0, npcs, routines)?;
        if let Some(person) = settlement.people.iter().find(|person| {
            settlements
                .iter()
                .any(|other| other.people.iter().any(|p| p.npc == person.npc))
        }) {
            return Err(format!(
                "{file}: {:?} belongs to two settlements",
                person.name
            ));
        }
        settlements.push(settlement);
    }
    Ok(Settlements { settlements })
}

/// The archetypes and settlement files the loaders read.
pub(crate) fn files() -> Vec<File> {
    let mut files = vec![File::new(
        ARCHETYPES_PATH,
        "archetypes",
        ARCHETYPES,
        shape::<ArchetypesSource>,
    )];
    files.extend(File::dir(
        "settlements",
        "settlement",
        &SETTLEMENTS,
        shape::<SettlementSource>,
    ));
    files
}

/// The settlements of `sources`, their people resolved against `npcs` and the residents'
/// routines.
pub(crate) fn load(sources: Sources, npcs: &[Npc]) -> Result<Settlements, String> {
    parse(
        sources.text(ARCHETYPES_PATH, ARCHETYPES),
        &sources.dir("settlements", &SETTLEMENTS),
        npcs,
        &super::units::routines(),
    )
}

#[cfg(test)]
pub(crate) fn schemas() -> Vec<(&'static str, schemars::Schema)> {
    vec![
        ("archetypes", schemars::schema_for!(ArchetypesSource)),
        ("settlement", schemars::schema_for!(SettlementSource)),
    ]
}

static COMMITTED: LazyLock<Settlements> = LazyLock::new(|| {
    load(sources::active(), &super::units::npcs())
        .expect("committed Greyhaven settlements are valid")
});

/// The migrated settlements as the game resolves them (#1655).
#[must_use]
pub fn committed() -> &'static Settlements {
    &COMMITTED
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sources::check;
    use std::collections::BTreeMap;

    fn sourced<T>(value: T, from: Layer) -> Sourced<T> {
        Sourced { value, from }
    }

    fn person<'a>(settlements: &'a Settlements, name: &str) -> &'a Person {
        settlements.person(name).expect("a Fenford person").1
    }

    /// The settlements with `path`'s text edited by `edit`, through the tuning loop's overrides.
    fn edited(path: &str, edit: impl FnOnce(&str) -> String) -> BTreeMap<String, String> {
        let file = crate::sources::files()
            .into_iter()
            .find(|file| file.path == path)
            .expect("a tuning file");
        let text = edit(file.compiled);
        assert_ne!(text, file.compiled, "the edit applies");
        BTreeMap::from([(path.to_owned(), text)])
    }

    fn errors(overrides: &BTreeMap<String, String>) -> String {
        check(Sources::overriding(overrides)).join("\n")
    }

    #[test]
    fn the_compiled_file_list_matches_the_content_directory() {
        crate::install();
        use super::super::files::{listed, stems};
        assert_eq!(stems(&SETTLEMENTS), listed("settlements"));
    }

    /// Each Fenford person resolves to its places, and each property names the layer it came
    /// from: Maren's markup is Fenford's, her trade's rates her archetype's and her rate for river
    /// food her own; Wynne's mill sack is his trade's and his water errand Fenford's.
    #[test]
    fn fenford_resolves_its_people_places_and_provenance() {
        crate::install();
        let settlements = committed();
        let (fenford, maren) = settlements.person("Trader Maren").unwrap();
        assert_eq!(fenford.name, "Fenford");
        assert_eq!(fenford.origins, ["Fenwater"]);
        assert_eq!(
            (maren.works_at.as_str(), maren.lives_at.as_str()),
            ("maren-stall", "mill-cottage")
        );
        assert_eq!(
            fenford.place("maren-stall").unwrap().kind,
            PlaceKind::Prop("stall")
        );
        let terms = maren.vendor.as_ref().expect("Maren trades");
        assert_eq!(terms.markup, sourced(125, Layer::Default));
        assert_eq!(
            terms.buys,
            [
                ("trophy".to_owned(), sourced(30, Layer::Archetype)),
                ("default".to_owned(), sourced(25, Layer::Archetype)),
                ("provisions".to_owned(), sourced(40, Layer::Local)),
            ]
        );

        let wynne = person(settlements, "Miller Wynne");
        assert_eq!(
            wynne.work,
            Some(sourced("sack".to_owned(), Layer::Archetype))
        );
        assert_eq!(
            wynne.errand,
            Some(sourced("bucket".to_owned(), Layer::Default))
        );
        assert_eq!(wynne.errand_chores(), [Some("bucket")]);
        let osk = person(settlements, "Ferryman Osk");
        assert_eq!(
            (osk.works_at.as_str(), osk.work.as_ref()),
            ("osk-ford-post", None)
        );
        assert!(osk.lives_away.is_some());
        assert_eq!(
            person(settlements, "Innkeeper Hob Ferris").work,
            Some(sourced("tankard".to_owned(), Layer::Archetype))
        );
        assert!(
            settlements
                .people()
                .all(|person| person.vendor.is_some() == (person.name == "Trader Maren"))
        );
    }

    /// An archetype edit (#1568 decision 15) reaches every Fenford person of the archetype on
    /// the next content build, down to the game's vendor, while a person's own explicit value
    /// survives the same archetype now setting it too.
    #[test]
    fn an_archetype_change_reaches_fenford_without_erasing_a_local_override() {
        crate::install();
        let overrides = edited(ARCHETYPES_PATH, |text| {
            text.replacen(
                r#""buys": {"trophy": 30, "default": 25}"#,
                r#""buys": {"trophy": 30, "default": 30, "provisions": 20}"#,
                1,
            )
            .replacen(
                r#""work": "basket", "errand": "basket""#,
                r#""work": "fishing-rod", "errand": "basket""#,
                1,
            )
        });
        assert_eq!(errors(&overrides), "");
        let sources = Sources::overriding(&overrides);
        let npcs = super::super::units::npcs();
        let settlements = load(sources, &npcs).unwrap();

        let terms = person(&settlements, "Trader Maren").vendor.clone().unwrap();
        assert_eq!(
            terms.buys,
            [
                ("trophy".to_owned(), sourced(30, Layer::Archetype)),
                ("default".to_owned(), sourced(30, Layer::Archetype)),
                // Her own 40 stands over the archetype's new 20.
                ("provisions".to_owned(), sourced(40, Layer::Local)),
            ]
        );
        assert_eq!(terms.markup, sourced(125, Layer::Default));
        assert_eq!(
            person(&settlements, "Netter Ilsa").work,
            Some(sourced("fishing-rod".to_owned(), Layer::Archetype))
        );

        // The game's vendor takes the change: a great weapon (default rate, value 60) fetches
        // 18 copper instead of 15, smoked eel still Maren's own 40%.
        let economy = super::super::economy::load(
            sources,
            &super::super::units::creature_templates(),
            &npcs,
            super::super::items::committed(),
            &settlements,
        )
        .unwrap();
        let maren = economy
            .stock(super::super::economy::FENFORD_TRADER)
            .unwrap();
        let committed = super::super::economy::fenford_trader_stock();
        let maul = mmorpg_core::ItemId::new(32);
        assert_eq!(
            (committed.sale_price(maul), maren.sale_price(maul)),
            (Some(15), Some(18))
        );
        let eel = super::super::items::committed()
            .named("Smoked Eel")
            .unwrap();
        assert_eq!(maren.sale_price(eel), committed.sale_price(eel));
    }

    /// A vendor file that sets what its settlement resolves holds two equally authoritative
    /// values for one property (#1568 decision 2): loading names both rather than pick one.
    #[test]
    fn a_vendor_file_may_not_set_what_its_settlement_resolves() {
        crate::install();
        let overrides = edited("greyhaven/vendors/trader-maren.json", |text| {
            text.replacen("\"offers\"", "\"markup\": 110, \"offers\"", 1)
        });
        let errors = errors(&overrides);
        assert!(
            errors.contains("vendors/trader-maren.json")
                && errors.contains("settlements/fenford.json"),
            "{errors}"
        );
    }

    /// A Fenford stall carries only the Fenwater's goods (#1568 decision 8).
    #[test]
    fn a_settlement_stall_refuses_goods_from_elsewhere() {
        crate::install();
        let overrides = edited("greyhaven/vendors/trader-maren.json", |text| {
            text.replacen(
                "{\"item\": \"Netting Twine\"}",
                "{\"item\": \"Netting Twine\"}, {\"item\": \"Brute-Breaker Mace\"}",
                1,
            )
        });
        let errors = errors(&overrides);
        assert!(errors.contains("Brute-Breaker Mace"), "{errors}");
        assert!(errors.contains("none of the origins"), "{errors}");
    }

    /// Places name what stands there; people stand by their work and sleep in their homes, near
    /// their work unless they say why not.
    #[test]
    fn loading_checks_places_and_people() {
        crate::install();
        const FENFORD: &str = "greyhaven/settlements/fenford.json";
        for (from, to, says) in [
            (
                r#""structure": "windmill", "at": [101800, 23800]"#,
                r#""structure": "windmill", "at": [101800, 23900]"#,
                "no Windmill centred",
            ),
            (
                r#""prop": "stall", "at": [102150, 20600]"#,
                r#""prop": "stall", "at": [102150, 20700]"#,
                "no \"stall\" prop",
            ),
            (
                r#""archetype": "village-trader", "works_at": "maren-stall""#,
                r#""archetype": "village-trader", "works_at": "ford-inn""#,
                "over 12 m",
            ),
            (
                r#""works_at": "wynne-mill", "lives_at": "mill-cottage""#,
                r#""works_at": "wynne-mill", "lives_at": "osk-cottage""#,
                "outside \"osk-cottage\"",
            ),
            (
                r#""lives_at": "osk-cottage", "lives_away""#,
                r#""lives_at": "osk-cottage", "lives_awayy""#,
                "unknown field",
            ),
            (
                r#""archetype": "netter""#,
                r#""archetype": "fisher""#,
                "no archetype",
            ),
        ] {
            let overrides = edited(FENFORD, |text| text.replacen(from, to, 1));
            let errors = errors(&overrides);
            assert!(errors.contains(says), "{to}: {errors}");
        }
        // Osk lives some 100 m from his post: without his reason, loading asks for one.
        let overrides = edited(FENFORD, |text| {
            let start = text.find(", \"lives_away\"").unwrap();
            let end = start + text[start..].find("\"}").unwrap() + 1;
            format!("{}{}", &text[..start], &text[end..])
        });
        assert!(
            errors(&overrides).contains("say why"),
            "{}",
            errors(&overrides)
        );
    }
}
