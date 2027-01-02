//! What a zone's explorers find, as data (#2118): `content/<zone>/discoveries.json` holds its
//! ore veins, guarded caches, landmarks, dens and territorial rares by name, the file another
//! terrain zone would load too. Greyhaven's stand in its modules' code.
//!
//! Positions are `[x, z]` in centimetres (units); a cache lies on the ground there. Spawns are
//! named by ID (the zone's `spawns/` files hold them) and items by name.

use serde::Deserialize;

use mmorpg_core::content_sources::{self as sources, File, Note, Sources, shape};
use mmorpg_core::{
    CreatureId, DiscoveryCache, GatherNode, Landmark, LandmarkKind, RareEncounter, RareHabit,
    Terrain, WildlifeDen, long_ticks_from_ms,
};

use crate::greyhaven_vale::items::Catalog;

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct Source {
    version: u32,
    #[serde(default, rename = "note")]
    _note: Note,
    veins: Vec<VeinRow>,
    caches: Vec<CacheRow>,
    landmarks: Vec<LandmarkRow>,
    dens: Vec<DenRow>,
    rares: Vec<RareRow>,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct VeinRow {
    at: [i32; 2],
    item: String,
    quantity: u16,
    regrow_ms: u32,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct CacheRow {
    #[serde(default, rename = "note")]
    _note: Note,
    /// Stable for good: characters' receipts store it, so no other zone's cache shares it.
    id: u32,
    name: String,
    at: [i32; 2],
    reach: i32,
    /// The spawns that keep it shut while one is alive.
    guards: Vec<u32>,
    item: String,
    copper: u32,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
enum Kind {
    Dungeon,
    Sight,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct LandmarkRow {
    name: String,
    kind: Kind,
    at: [i32; 2],
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct DenRow {
    name: String,
    at: [i32; 2],
    pack: Vec<u32>,
    outings: Vec<[i32; 2]>,
    #[serde(default)]
    prey: Vec<u32>,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct RareRow {
    /// Stable for good, as a cache's.
    id: u32,
    name: String,
    spawn: u32,
    rumour: String,
    entry: String,
}

/// A zone's finds.
pub(crate) struct Discoveries {
    pub veins: Vec<GatherNode>,
    /// On the ground of the terrain [`load_from`] read.
    pub caches: Vec<DiscoveryCache>,
    pub landmarks: Vec<Landmark>,
    pub dens: Vec<WildlifeDen>,
    pub rares: Vec<RareEncounter>,
}

/// A zone's file at `path`.
pub(crate) fn file(path: &str, compiled: &'static str) -> File {
    File::new(path, "discoveries", compiled, shape::<Source>)
}

#[cfg(test)]
pub(crate) fn schemas() -> Vec<(&'static str, schemars::Schema)> {
    vec![("discoveries", schemars::schema_for!(Source))]
}

fn creatures(ids: Vec<u32>) -> Vec<CreatureId> {
    ids.into_iter().map(CreatureId::new).collect()
}

/// A zone's finds at `path`, their items of `catalog`, on `terrain`.
pub(crate) fn load_from(
    from: Sources,
    path: &str,
    compiled: &'static str,
    catalog: &Catalog,
    terrain: &Terrain,
) -> Result<Discoveries, String> {
    parse(from.text(path, compiled), catalog, terrain).map_err(|error| format!("{path}: {error}"))
}

fn parse(text: &str, catalog: &Catalog, terrain: &Terrain) -> Result<Discoveries, String> {
    let source: Source = serde_json::from_str(text).map_err(|error| error.to_string())?;
    sources::version(source.version)?;
    Ok(Discoveries {
        veins: source
            .veins
            .into_iter()
            .map(|row| {
                Ok(GatherNode {
                    at: row.at,
                    item: catalog.named(&row.item)?,
                    quantity: row.quantity,
                    respawn_ticks: long_ticks_from_ms(row.regrow_ms),
                })
            })
            .collect::<Result<_, String>>()?,
        caches: source
            .caches
            .into_iter()
            .map(|row| {
                Ok(DiscoveryCache {
                    id: row.id,
                    at: [
                        row.at[0],
                        terrain.height_at(row.at[0], row.at[1]),
                        row.at[1],
                    ],
                    reach: row.reach,
                    guards: creatures(row.guards),
                    item: catalog.named(&row.item)?,
                    copper: row.copper,
                    name: row.name,
                })
            })
            .collect::<Result<_, String>>()?,
        landmarks: source
            .landmarks
            .into_iter()
            .map(|row| Landmark {
                name: row.name,
                kind: match row.kind {
                    Kind::Dungeon => LandmarkKind::Dungeon,
                    Kind::Sight => LandmarkKind::Sight,
                },
                at: row.at,
            })
            .collect(),
        dens: source
            .dens
            .into_iter()
            .map(|row| WildlifeDen {
                name: row.name,
                den: row.at,
                pack: creatures(row.pack),
                outings: row.outings,
                prey: creatures(row.prey),
            })
            .collect(),
        rares: source
            .rares
            .into_iter()
            .map(|row| RareEncounter {
                id: row.id,
                name: row.name,
                creature: CreatureId::new(row.spawn),
                habit: RareHabit::Territorial,
                rumour: row.rumour,
                entry: row.entry,
            })
            .collect(),
    })
}
