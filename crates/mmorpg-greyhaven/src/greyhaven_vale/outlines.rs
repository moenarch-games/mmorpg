//! A terrain zone's named areas as traced from its geography (#1063, #2082):
//! `content/<zone>/areas.json`, made by `content/greyhaven/authoring/areas.py` from the zone's
//! outline, terrain and design. The polygons tile the zone's outline; the committed JSON is the
//! zone's content, parsed once. Greyhaven's are [`areas`]; another zone reads its own file with
//! [`load_from`].
use serde::Deserialize;

use mmorpg_core::content_sources::{self as sources, File, Sources, shape};
use mmorpg_core::{Area, AreaId};

mmorpg_core::content_file!(PATH, SOURCE = "greyhaven/areas.json");

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct Source {
    version: u32,
    #[serde(rename = "note")]
    _note: mmorpg_core::content_sources::Note,
    areas: Vec<Outline>,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct Outline {
    id: u32,
    name: String,
    centre: [i32; 2],
    radius: i32,
    rings: Vec<Vec<[i32; 2]>>,
}

fn parse(text: &str) -> Result<Vec<Area>, String> {
    let source: Source = serde_json::from_str(text).map_err(|error| error.to_string())?;
    sources::version(source.version).map_err(|error| format!("areas: {error}"))?;
    source
        .areas
        .into_iter()
        .map(|outline| {
            Area::polygon(
                AreaId::new(outline.id),
                outline.name,
                outline.rings,
                outline.centre,
                outline.radius,
            )
            .map_err(|error| error.to_string())
        })
        .collect()
}

/// A zone's areas file at `path` under `content/`, with its compiled-in text (#1591).
pub(crate) fn file(path: &'static str, compiled: &'static str) -> File {
    File::new(path, "areas", compiled, shape::<Source>)
}

/// The traced areas of `sources` in the file at `path`, in file order.
pub(crate) fn load_from(
    sources: Sources,
    path: &'static str,
    compiled: &'static str,
) -> Result<Vec<Area>, String> {
    parse(sources.text(path, compiled)).map_err(|error| format!("{path}: {error}"))
}

/// Greyhaven's areas file.
pub(crate) fn files() -> Vec<File> {
    vec![file(PATH, SOURCE)]
}

#[cfg(test)]
pub(crate) fn schemas() -> Vec<(&'static str, schemars::Schema)> {
    vec![("areas", schemars::schema_for!(Source))]
}

/// Greyhaven's traced areas of `sources`, in file order.
pub(crate) fn load_from_greyhaven(sources: Sources) -> Result<Vec<Area>, String> {
    load_from(sources, PATH, SOURCE)
}

/// Greyhaven's traced areas, in file order.
pub(super) fn areas() -> Result<Vec<Area>, String> {
    load_from_greyhaven(sources::active())
}
