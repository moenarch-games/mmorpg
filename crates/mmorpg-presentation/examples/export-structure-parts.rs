//! Offline: the parts Greyhaven's procedural structure models draw (#683, owner decision
//! 2026-11-29), for the one collision generator.
//!
//! Every keep, ruined house, barn, windmill, well, tent, campfire, palisade, gate post and
//! gravestone that presentation draws as its final art (not a kit's fallback or stand-in) is
//! written with its collider ID, the ground under it and each drawn part's world-space vertices
//! in metres. `content/greyhaven/authoring/collision.py` runs this and makes each structure
//! collide as the convex hulls of those parts; the zone reads only its committed output.
//!
//! `cargo run --quiet --locked -p mmorpg-presentation --example export-structure-parts`
use std::collections::BTreeMap;

use mmorpg_scenery::PropKind;

/// The procedural kinds that collide as they are drawn.
const STRUCTURES: [PropKind; 10] = [
    PropKind::Keep,
    PropKind::House,
    PropKind::Barn,
    PropKind::Windmill,
    PropKind::Well,
    PropKind::Tent,
    PropKind::Campfire,
    PropKind::PalisadeSegment,
    PropKind::GatePost,
    PropKind::Gravestone,
];

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let scenery = mmorpg_scenery::greyhaven_vale_scenery();
    let mut structures = BTreeMap::<u32, (PropKind, Vec<Vec<[f64; 3]>>)>::new();
    for part in mmorpg_presentation::drawn_parts(&scenery) {
        if !STRUCTURES.contains(&part.kind) {
            continue;
        }
        structures
            .entry(part.collider)
            .or_insert_with(|| (part.kind, Vec::new()))
            .1
            .push(part.points);
    }
    let mut out = Vec::new();
    for (id, (kind, parts)) in structures {
        let prop = scenery
            .props
            .iter()
            .find(|prop| prop.collider == Some(id))
            .ok_or("a drawn part's collider has no prop")?;
        let ground = f64::from(scenery.surface_at(prop.position[0], prop.position[2])) / 100.;
        // Millimetres are plenty: the generator rounds to whole centimetres.
        let parts: Vec<Vec<[f64; 3]>> = parts
            .into_iter()
            .map(|points| {
                points
                    .into_iter()
                    .map(|p| p.map(|v| (v * 1000.).round() / 1000.))
                    .collect()
            })
            .collect();
        out.push(serde_json::json!({
            "id": id,
            "kind": format!("{kind:?}"),
            "ground": ground,
            "parts": parts,
        }));
    }
    println!("{}", serde_json::to_string(&out)?);
    Ok(())
}
