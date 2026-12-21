//! The Outpost layout's houses and decoration composed after base generation.
//!
//! Core parses and validates the layout (`mmorpg_greyhaven::greyhaven_vale::layout`); its lamps and
//! signposts collide there (#577), and this draws each decoration where core put it.
use mmorpg_core::ZoneDefinition;
use mmorpg_greyhaven::greyhaven_vale;
use mmorpg_greyhaven::greyhaven_vale::layout::{self as core_layout, DecorationKind};

pub use core_layout::Decoration;

use crate::{Prop, PropKind, Scenery, base_half_extents, base_scenery, dressing_prop};

/// The layout's decorations, validated by core.
pub fn decorations(source: &str) -> Result<Vec<Decoration>, String> {
    core_layout::parse(source)
        .map(|layout| layout.decoration)
        .map_err(|error| error.to_string())
}

/// The drawn kind of a decoration prefab.
#[must_use]
pub const fn kind(kind: DecorationKind) -> PropKind {
    match kind {
        DecorationKind::Lamp => PropKind::Lamp,
        DecorationKind::Signpost => PropKind::Signpost,
        DecorationKind::Flowers => PropKind::Flowers,
    }
}

fn house(collider: &mmorpg_core::StaticCollider) -> Prop {
    Prop {
        kind: PropKind::House,
        position: [
            collider.position[0],
            collider.position[1] - collider.half_extents[1],
            collider.position[2],
        ],
        yaw: 0,
        scale_permille: 1_000,
        collider: Some(collider.id),
        half_extents: collider.half_extents,
    }
}

pub fn compose(source: &str, definition: &ZoneDefinition) -> Result<Scenery, String> {
    let mut scenery = dress(base_scenery(), source, definition)?;
    // The scenery belongs to the content revision this exact definition hosts.
    scenery.content_revision = greyhaven_vale::content_with_definition(definition.clone())
        .map_err(|error| error.to_string())?
        .revision();
    Ok(scenery)
}

/// [`compose`] of the hosted Greyhaven Vale (`greyhaven_vale::content`) over `scenery`, its base:
/// that content is validated once per process, so its revision is read there rather than
/// validated again for the scenery (#855: about 25 ms on the browser's page, beside the catalog).
pub(crate) fn compose_hosted(
    scenery: Scenery,
    definition: &ZoneDefinition,
    content: &mmorpg_core::ZoneContent,
) -> Result<Scenery, String> {
    let mut scenery = dress(scenery, core_layout::SOURCE, definition)?;
    scenery.content_revision = content.revision();
    Ok(scenery)
}

/// The layout's houses and decoration over `scenery`, without its content revision.
fn dress(
    mut scenery: Scenery,
    source: &str,
    definition: &ZoneDefinition,
) -> Result<Scenery, String> {
    let layout = core_layout::parse(source).map_err(|error| error.to_string())?;
    // Worn tracks join the main roads across the open gathering/spawn lawn. They are paint
    // on the existing walkable floor, not navigation or an extra movement authority.
    scenery.roads.extend([
        crate::Road {
            name: "Outpost gathering track",
            points: vec![[0, 1200], [-70, 1700], [50, 2300], [0, 2800]],
            half_width: 120,
        },
        crate::Road {
            name: "Outpost cross track",
            points: vec![
                [-1600, 2000],
                [-800, 1950],
                [0, 2000],
                [800, 2050],
                [1600, 2000],
            ],
            half_width: 120,
        },
    ]);
    scenery.roads.extend([
        // The quarry's floor (#1195): from the gateway past the fire to the old mine's adit,
        // and out to the tents.
        crate::Road {
            name: "Hollow camp track",
            points: vec![
                [-2800, -11300],
                [-1100, -11250],
                [-100, -11300],
                [1100, -11300],
                [1750, -11300],
            ],
            half_width: 90,
        },
        crate::Road {
            name: "Hollow north tent track",
            points: vec![[-100, -11300], [-150, -11900], [-250, -12500]],
            half_width: 70,
        },
        crate::Road {
            name: "Hollow south tent track",
            points: vec![[-100, -11300], [50, -10700], [50, -10300]],
            half_width: 70,
        },
        crate::Road {
            name: "Hollow lookout tent track",
            points: vec![[-1100, -11300], [-1100, -11900], [-1250, -12400]],
            half_width: 70,
        },
    ]);
    // Preserve the frozen base and placement order. Overrides replace existing logical
    // objects in place; only author additions append. Never reroll the scatter RNG.
    scenery.props.retain_mut(|prop| {
        if let Some(id) = prop.collider.filter(|id| (103..=106).contains(id)) {
            // Elden's walk-in house (#158) collides through its parts; its anchor stands for it.
            let anchor = (id == mmorpg_greyhaven::greyhaven_vale::ids::MARSHAL_HOUSE)
                .then(crate::marshal_house_anchor);
            if let Some(collider) = anchor.as_ref().or_else(|| {
                definition
                    .colliders()
                    .iter()
                    .find(|collider| collider.id == id)
            }) {
                *prop = house(collider);
            } else {
                return false;
            }
        }
        true
    });
    for collider in definition
        .colliders()
        .iter()
        .filter(|collider| (60_000..65_000).contains(&collider.id))
    {
        scenery.props.push(house(collider));
    }
    let dressing: Vec<Prop> = layout
        .dressing()
        .iter()
        .map(|(_, piece)| dressing_prop(piece))
        .collect();
    // Suppress cosmetic scatter under the houses, the market square (which follows house 106)
    // and the layout's solid decorations rather than move or reroll it.
    let keep_out: Vec<_> = scenery
        .props
        .iter()
        .filter(|prop| {
            prop.collider
                .is_some_and(|id| (103..=106).contains(&id) || (60_000..65_000).contains(&id))
        })
        .chain(&dressing)
        .map(Prop::footprint)
        .chain(
            definition
                .colliders()
                .iter()
                .filter(|collider| greyhaven_vale::ids::MARKET.contains(&collider.id))
                .map(|collider| {
                    crate::Rect::around(
                        [collider.position[0], collider.position[2]],
                        [collider.half_extents[0], collider.half_extents[2]],
                    )
                }),
        )
        .collect();
    scenery.props.retain(|prop| {
        if prop.collider.is_none()
            && greyhaven_vale::brook::wet_ground(prop.position[0], prop.position[2])
        {
            return false;
        }
        prop.collider.is_some()
            || !keep_out
                .iter()
                .any(|bounds| prop.footprint().intersects(*bounds))
    });
    scenery.props.extend(dressing);
    scenery.props.extend(
        layout
            .decoration
            .iter()
            .filter(|decoration| decoration.kind.solid().is_none())
            .map(|decoration| {
                let kind = kind(decoration.kind);
                Prop {
                    kind,
                    position: [decoration.position[0], 0, decoration.position[1]],
                    yaw: decoration.yaw,
                    scale_permille: 1_000,
                    collider: None,
                    half_extents: base_half_extents(kind),
                }
            }),
    );
    // Saved cosmetic anchors retain their XZ authoring coordinates, while their feet
    // follow the current physical terrain after a landscape edit.
    if let Some(ground) = &scenery.ground {
        for prop in scenery
            .props
            .iter_mut()
            .filter(|prop| prop.collider.is_none() && prop.kind != PropKind::Ramp)
        {
            prop.position[1] = ground.height_at(prop.position[0], prop.position[2]);
        }
    }
    Ok(scenery)
}

/// An offline dressing exporter's input: the layout file at `path`, or the committed layout,
/// compiled by core and composed into scenery.
///
/// # Errors
///
/// When the file cannot be read or the layout does not compile or compose.
pub fn exporter_input(
    path: Option<String>,
) -> Result<(ZoneDefinition, Scenery), Box<dyn std::error::Error>> {
    let source = match path {
        Some(path) => std::fs::read_to_string(path)?,
        None => core_layout::SOURCE.to_owned(),
    };
    let definition = core_layout::compile(&source)?;
    let scenery = compose(&source, &definition)?;
    Ok((definition, scenery))
}

/// A committed world-dressing file (`content/greyhaven/dressing/<area>.json`): its version,
/// area and one placement per line, so a re-export diffs placement by placement.
///
/// # Errors
///
/// When a placement does not serialize.
pub fn dressing_json<T: serde::Serialize>(
    area: &str,
    placements: &[T],
) -> serde_json::Result<String> {
    let mut out = format!("{{\n  \"version\": 1,\n  \"area\": \"{area}\",\n  \"placements\": [\n");
    for (index, placement) in placements.iter().enumerate() {
        let comma = if index + 1 == placements.len() {
            ""
        } else {
            ","
        };
        out += &format!("    {}{comma}\n", serde_json::to_string(placement)?);
    }
    out += "  ]\n}";
    Ok(out)
}
