//! A zone's built places as data (#2118): one file per site under `content/<zone>/sites/`, a
//! village, a camp or a den, whose buildings and props collide as their art and are drawn from
//! the same rows. Isendale's stand in [`crate::isendale`]; another terrain zone loads its own.
//!
//! A site's rows name what they place:
//!
//! - `houses`: the Outpost kit's walk-in cottage or two-room farmhouse
//!   ([`cottages::Plan`]), its door open toward a compass point, furnished as Greyhaven's.
//! - `closed`: a kit composition with its door shut (`smithy`, `house`).
//! - `props`: any asset of `settlement.props` or of the site kits
//!   ([`settlement_props::parts`]), feet on the ground at its origin or on `floor` centimetres
//!   above it.
//! - `clearings`: circles the zone's trunks, boulders and undergrowth keep out of.
//! - `paths`: trodden ways, drawn as the zone's roads are. The ground under them is the zone's.
//! - `people`: the days of the site's residents ([`mmorpg_core::NpcRoutine`]): the house they
//!   sleep in, their way there from their post, what they hold at work and their errands.
//!
//! Positions are `[x, z]` in centimetres (units). Every collider ID follows from the site's
//! `slot` and the row's place in the file: a slot holds [`SLOT_IDS`] of [`COLLIDERS`].

use serde::Deserialize;

use mmorpg_core::content_sources::{self as sources, File, Note, Sources, shape};
use mmorpg_core::{Errand, HOUR_TICKS, Npc, NpcRoutine, StaticCollider, StaticMesh, Terrain};

use crate::greyhaven_vale::cottages::{self, Cottage, Plan};
use crate::greyhaven_vale::kit_buildings::{self, Frame};
use crate::greyhaven_vale::settlement_props;
use crate::greyhaven_vale::spawns::Facing;

/// The collider IDs every zone's sites take.
pub const COLLIDERS: std::ops::RangeInclusive<u32> = 50_000..=59_999;

/// Whether collider `id` is a built site's.
#[must_use]
pub fn owns(id: u32) -> bool {
    COLLIDERS.contains(&id)
}

/// The IDs of one site: its houses first, then its closed buildings, then its props.
pub const SLOT_IDS: u32 = 1_000;
/// A walk-in house's IDs: its kit modules and its furniture's parts.
const HOUSE_IDS: u32 = 64;
const HOUSES: usize = 8;
/// A closed building's: its own mesh and its outside parts.
const CLOSED_IDS: u32 = 16;
const CLOSED: usize = 8;
const FIRST_CLOSED: u32 = HOUSE_IDS * HOUSES as u32;
const FIRST_PROP: u32 = FIRST_CLOSED + CLOSED_IDS * CLOSED as u32;

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct Source {
    version: u32,
    #[serde(default, rename = "note")]
    _note: Note,
    /// The site's name.
    site: String,
    /// Its place in the zone's site colliders.
    slot: u32,
    #[serde(default)]
    clearings: Vec<ClearingRow>,
    #[serde(default)]
    paths: Vec<PathRow>,
    #[serde(default)]
    houses: Vec<HouseRow>,
    #[serde(default)]
    closed: Vec<ClosedRow>,
    #[serde(default)]
    props: Vec<PropGroup>,
    #[serde(default)]
    people: Vec<PersonRow>,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct ClearingRow {
    at: [i32; 2],
    radius: i32,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct PathRow {
    /// Half the way's width, centimetres.
    half_width: i32,
    points: Vec<[i32; 2]>,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct HouseRow {
    name: String,
    plan: Plan,
    at: [i32; 2],
    /// Where the doorway faces: a cardinal point.
    door: Facing,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct ClosedRow {
    name: String,
    /// The Outpost kit composition.
    template: String,
    at: [i32; 2],
    door: Facing,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct PropGroup {
    #[serde(default, rename = "note")]
    _note: Note,
    /// The rows' asset, unless a row names its own.
    #[serde(default)]
    asset: Option<String>,
    rows: Vec<PropRow>,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct PropRow {
    #[serde(default)]
    asset: Option<String>,
    at: [i32; 2],
    facing: Facing,
    /// The feet's height above the ground at `at`, centimetres.
    #[serde(default)]
    floor: i32,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct PersonRow {
    /// The NPC's name.
    name: String,
    /// The walk-in house of this site it sleeps in: at the bed, or as its second resident at the
    /// hearth.
    home: String,
    #[serde(default)]
    second: bool,
    /// Its way from its post to before the house's door.
    #[serde(default)]
    way: Vec<[i32; 2]>,
    /// What it holds at its post (`content/greyhaven/chores.json`'s chores).
    #[serde(default)]
    work: Option<String>,
    #[serde(default)]
    errands: Vec<ErrandRow>,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct ErrandRow {
    #[serde(default, rename = "note")]
    _note: Note,
    /// Tenths of an hour after midnight.
    leave: u32,
    path: Vec<[i32; 2]>,
    /// Tenths of an hour.
    stay: u32,
    facing: Facing,
    #[serde(default)]
    chore: Option<String>,
}

/// A closed building: its composition and frame.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Closed {
    pub id: u32,
    pub name: String,
    pub template: String,
    pub frame: Frame,
}

/// A placed prop: its asset, feet and yaw.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Prop {
    pub id: u32,
    pub asset: String,
    pub position: [i32; 3],
    pub yaw: u16,
}

/// What a site's resident holds: at its post and on each errand, by chore name.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Chores {
    pub name: String,
    pub work: Option<String>,
    pub errands: Vec<Option<String>>,
}

/// One site, resolved on its zone's ground.
#[derive(Clone, Debug)]
pub struct Site {
    pub name: String,
    /// Circles `(centre, radius)` trunks, boulders and undergrowth keep out of.
    pub clearings: Vec<([i32; 2], i32)>,
    /// Trodden ways `(points, half width)`, for presentation.
    pub paths: Vec<(Vec<[i32; 2]>, i32)>,
    /// The walk-in houses; each [`Cottage::house`] is its first collider ID.
    pub houses: Vec<Cottage>,
    pub closed: Vec<Closed>,
    pub props: Vec<Prop>,
}

/// The quarter turns of a building whose door faces `door`.
fn quarters(door: &Facing) -> Result<u8, String> {
    let yaw = door.yaw()?;
    if yaw.is_multiple_of(mmorpg_core::trig::YAW_QUARTER_TURN) {
        Ok(u8::try_from(yaw / mmorpg_core::trig::YAW_QUARTER_TURN).unwrap_or(0))
    } else {
        Err(format!("a door faces {yaw}, not a cardinal point"))
    }
}

/// The lowest ground under the corners of the footprint `half` round `at`.
fn lowest(terrain: &Terrain, at: [i32; 2], half: [i32; 2]) -> i32 {
    [(-1, -1), (1, -1), (1, 1), (-1, 1)]
        .into_iter()
        .map(|(x, z)| terrain.height_at(at[0] + x * half[0], at[1] + z * half[1]))
        .min()
        .unwrap_or(0)
}

/// The files of a zone's sites under `dir`.
pub(crate) fn files_in(dir: &str, files: &[(&'static str, &'static str)]) -> Vec<File> {
    File::dir(dir, "site", files, shape::<Source>)
}

#[cfg(test)]
pub(crate) fn schemas() -> Vec<(&'static str, schemars::Schema)> {
    vec![("site", schemars::schema_for!(Source))]
}

/// A zone's site files, read and checked on their own: placed by [`Plans::placed`].
pub(crate) struct Plans(Vec<(&'static str, Source)>);

/// The site `files` under `dir`.
pub(crate) fn load_in(
    from: Sources,
    dir: &str,
    files: &[(&'static str, &'static str)],
) -> Result<Plans, String> {
    let mut plans: Vec<(&'static str, Source)> = Vec::new();
    for (stem, text) in from.dir(dir, files) {
        let fail = |error: String| format!("{dir}/{stem}.json: {error}");
        let source: Source = serde_json::from_str(text).map_err(|error| fail(error.to_string()))?;
        sources::version(source.version).map_err(fail)?;
        if source.houses.len() > HOUSES || source.closed.len() > CLOSED {
            return Err(fail(format!(
                "a site holds at most {HOUSES} walk-in houses and {CLOSED} closed buildings"
            )));
        }
        let props: usize = source.props.iter().map(|group| group.rows.len()).sum();
        if props > (SLOT_IDS - FIRST_PROP) as usize {
            return Err(fail(format!("{props} props are more than a slot holds")));
        }
        if COLLIDERS.start() + (source.slot + 1) * SLOT_IDS - 1 > *COLLIDERS.end()
            || plans.iter().any(|(_, plan)| plan.slot == source.slot)
        {
            return Err(fail(format!("slot {} is taken or unknown", source.slot)));
        }
        plans.push((stem, source));
    }
    Ok(Plans(plans))
}

impl Plans {
    /// Every site resolved on `terrain`.
    pub(crate) fn placed(&self, terrain: &Terrain) -> Result<Vec<Site>, String> {
        self.0
            .iter()
            .map(|(stem, source)| {
                source
                    .placed(terrain)
                    .map_err(|error| format!("{stem}.json: {error}"))
            })
            .collect()
    }

    /// The clearings of every site.
    pub(crate) fn clearings(&self) -> impl Iterator<Item = ([i32; 2], i32)> {
        self.0
            .iter()
            .flat_map(|(_, source)| source.clearings.iter().map(|row| (row.at, row.radius)))
    }

    /// What every site's residents hold.
    pub(crate) fn chores(&self) -> Vec<Chores> {
        self.0
            .iter()
            .flat_map(|(_, source)| &source.people)
            .map(|person| Chores {
                name: person.name.clone(),
                work: person.work.clone(),
                errands: person
                    .errands
                    .iter()
                    .map(|errand| errand.chore.clone())
                    .collect(),
            })
            .collect()
    }

    /// Every resident's day, its way home continued through its house's door: `sites` are these
    /// plans' ([`Self::placed`]), `npcs` the zone's.
    pub(crate) fn routines(&self, sites: &[Site], npcs: &[Npc]) -> Result<Vec<NpcRoutine>, String> {
        let mut routines = Vec::new();
        for ((stem, source), site) in self.0.iter().zip(sites) {
            for person in &source.people {
                routines.push(
                    person
                        .routine(source, site, npcs)
                        .map_err(|error| format!("{stem}.json: {}: {error}", person.name))?,
                );
            }
        }
        Ok(routines)
    }
}

impl PersonRow {
    fn routine(&self, source: &Source, site: &Site, npcs: &[Npc]) -> Result<NpcRoutine, String> {
        let npc = npcs
            .iter()
            .find(|npc| npc.name == self.name)
            .ok_or("no NPC has this name")?;
        let house = source
            .houses
            .iter()
            .position(|house| house.name == self.home)
            .and_then(|index| site.houses.get(index))
            .ok_or_else(|| format!("no walk-in house is named {:?}", self.home))?;
        let mut path = self.way.clone();
        // A post before the door needs no way to it.
        if path.is_empty() {
            path.push(house.spot(house.plan.doorstep()));
        }
        let home_facing = house.walk_in(&mut path, self.second);
        let hours = |tenths: u32| tenths * HOUR_TICKS / 10;
        Ok(NpcRoutine {
            npc: npc.id,
            path,
            home_facing,
            door: None,
            home_seat: None,
            work_seat: None,
            errands: self
                .errands
                .iter()
                .map(|errand| {
                    Ok(Errand {
                        leave: hours(errand.leave),
                        path: errand.path.clone(),
                        stay: hours(errand.stay),
                        facing: errand.facing.yaw()?,
                        seat: None,
                    })
                })
                .collect::<Result<_, String>>()?,
        })
    }
}

impl Source {
    fn placed(&self, terrain: &Terrain) -> Result<Site, String> {
        let base = COLLIDERS.start() + self.slot * SLOT_IDS;
        let houses = self
            .houses
            .iter()
            .zip((base..).step_by(HOUSE_IDS as usize))
            .map(|(row, house)| {
                let mut cottage = Cottage {
                    house,
                    centre: row.at,
                    floor: 0,
                    quarters: quarters(&row.door)?,
                    plan: row.plan,
                };
                cottage.floor = lowest(terrain, row.at, cottage.half());
                Ok(cottage)
            })
            .collect::<Result<_, String>>()?;
        let closed = self
            .closed
            .iter()
            .zip((base + FIRST_CLOSED..).step_by(CLOSED_IDS as usize))
            .map(|(row, id)| {
                let [hx, hz] = kit_buildings::half(&row.template)
                    .ok_or_else(|| format!("the kit has no composition {:?}", row.template))?;
                let mut frame = Frame {
                    origin: [row.at[0], 0, row.at[1]],
                    quarters: quarters(&row.door)?,
                };
                let [x, _, z] = frame.turn([hx, 0, hz]);
                frame.origin[1] = lowest(terrain, row.at, [x.abs(), z.abs()]);
                Ok(Closed {
                    id,
                    name: row.name.clone(),
                    template: row.template.clone(),
                    frame,
                })
            })
            .collect::<Result<_, String>>()?;
        let props = self
            .props
            .iter()
            .flat_map(|group| group.rows.iter().map(|row| (&group.asset, row)))
            .zip(base + FIRST_PROP..)
            .map(|((group, row), id)| {
                let asset = row
                    .asset
                    .as_ref()
                    .or(group.as_ref())
                    .ok_or_else(|| format!("the prop at {:?} names no asset", row.at))?;
                Ok(Prop {
                    id,
                    asset: asset.clone(),
                    position: [
                        row.at[0],
                        terrain.height_at(row.at[0], row.at[1]) + row.floor,
                        row.at[1],
                    ],
                    yaw: row.facing.yaw()?,
                })
            })
            .collect::<Result<_, String>>()?;
        Ok(Site {
            name: self.site.clone(),
            clearings: self
                .clearings
                .iter()
                .map(|row| (row.at, row.radius))
                .collect(),
            paths: self
                .paths
                .iter()
                .map(|row| (row.points.clone(), row.half_width))
                .collect(),
            houses,
            closed,
            props,
        })
    }
}

impl Site {
    /// Everything the site builds as it collides: the walk-in houses with their furniture, the
    /// closed buildings and the props with a solid part.
    #[must_use]
    pub fn meshes(&self) -> Vec<StaticMesh> {
        let mut meshes: Vec<StaticMesh> = self
            .houses
            .iter()
            .flat_map(|house| house.whole(house.house))
            .collect();
        for closed in &self.closed {
            meshes.extend(kit_buildings::closed_as(
                &closed.template,
                closed.frame,
                closed.id,
                closed.id + 1,
            ));
        }
        meshes.extend(self.props.iter().filter_map(|prop| {
            settlement_props::placed(&prop.asset, prop.id, prop.position, prop.yaw)
        }));
        meshes
    }

    /// The ground every building and prop covers, as one box each under its first ID: solid
    /// ones by their collision, a rug of bones or a fire as a metre round its foot. For
    /// presentation, which levels the drawn ground there and keeps the scatter out.
    #[must_use]
    pub fn footprints(&self) -> Vec<StaticCollider> {
        let height = cottages::WALL_HEIGHT / 2;
        let houses = self.houses.iter().map(|house| {
            let [hx, hz] = house.half();
            StaticCollider {
                id: house.house,
                position: [house.centre[0], house.floor + height, house.centre[1]],
                half_extents: [hx, height, hz],
            }
        });
        let closed = self.closed.iter().filter_map(|closed| {
            let [hx, hz] = kit_buildings::half(&closed.template)?;
            let Frame { origin, .. } = closed.frame;
            let [hx, _, hz] = closed.frame.turn([hx, 0, hz]).map(i32::abs);
            Some(StaticCollider {
                id: closed.id,
                position: [origin[0], origin[1] + height, origin[2]],
                half_extents: [hx, height, hz],
            })
        });
        let props = self.props.iter().map(|prop| {
            settlement_props::placed(&prop.asset, prop.id, prop.position, prop.yaw)
                .and_then(|mesh| mesh.bounds().ok())
                .unwrap_or(StaticCollider {
                    id: prop.id,
                    position: prop.position,
                    half_extents: [100, 10, 100],
                })
        });
        houses.chain(closed).chain(props).collect()
    }
}
