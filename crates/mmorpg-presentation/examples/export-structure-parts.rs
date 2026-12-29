//! Offline: the parts Greyhaven's procedural structure models draw (#683, owner decision
//! 2026-11-29), for the one collision generator.
//!
//! Every keep, ruined house, barn, windmill, well, tent, campfire, palisade, gate post,
//! gravestone, mine entrance, dock, loading dock, ramp, placed cliff rock and the village brook's
//! culvert that presentation draws as its final art (not a kit's fallback or stand-in) is
//! written with its collider ID, the ground under it and each drawn part's world-space vertices
//! in metres. `content/greyhaven/authoring/collision.py` runs this and makes each structure
//! collide as the convex hulls of those parts (a ramp as one hull of all it draws).
//!
//! The structures whose art is kit pieces that presentation places (the ladders' and ropes'
//! climbing kit sections, the limestone over the brook's sink) are written as those pieces
//! instead: each kit entry with its frame (`m`, row-major, and `t`, metres). The generator makes
//! them collide as the kit's own declared collision at those frames. The zone reads only the
//! generator's committed output.
//!
//! `cargo run --quiet --locked -p mmorpg-presentation --example export-structure-parts`
use std::collections::BTreeMap;

use mmorpg_presentation::geometry::Affine;
use mmorpg_scenery::PropKind;

/// The procedural kinds that collide as they are drawn.
const STRUCTURES: [PropKind; 15] = [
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
    PropKind::MineEntrance,
    PropKind::LoadingDock,
    PropKind::Dock,
    PropKind::Ramp,
    PropKind::Cliff,
];

/// Millimetres are plenty: the generator rounds to whole centimetres.
fn mm(value: f64) -> f64 {
    (value * 1000.).round() / 1000.
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let scenery = mmorpg_scenery::greyhaven_vale_scenery();
    // A rock the zone already collides with as authored rock (the quarry's and the caves' walls,
    // the crags) keeps that collision: only a cliff drawn over a placement box collides as drawn.
    let authored: std::collections::BTreeSet<u32> =
        mmorpg_greyhaven::greyhaven_vale::greyhaven_vale_definition()
            .static_meshes()
            .iter()
            .map(|mesh| mesh.id)
            .filter(|&id| !mmorpg_greyhaven::greyhaven_vale::structures::contains(id))
            .collect();
    let mut structures = BTreeMap::<u32, (PropKind, Vec<Vec<[f64; 3]>>)>::new();
    for part in mmorpg_presentation::drawn_parts(&scenery) {
        if !STRUCTURES.contains(&part.kind)
            || (part.kind == PropKind::Cliff && authored.contains(&part.collider))
        {
            continue;
        }
        structures
            .entry(part.collider)
            .or_insert_with(|| (part.kind, Vec::new()))
            .1
            .push(part.points);
    }
    let mut out = BTreeMap::new();
    for (id, (kind, parts)) in structures {
        // The ground under the structure's prop, or under its parts' middle where no prop
        // stands for it (the brook's culvert).
        let [x, z] = scenery
            .props
            .iter()
            .find(|prop| prop.collider == Some(id))
            .map_or_else(
                || {
                    let points = parts.iter().flatten();
                    let count = points.clone().count() as f64;
                    let [x, z] = points.fold([0., 0.], |[x, z], p| [x + p[0], z + p[2]]);
                    [(x / count * 100.) as i32, (z / count * 100.) as i32]
                },
                |prop| [prop.position[0], prop.position[2]],
            );
        let ground = f64::from(scenery.surface_at(x, z)) / 100.;
        let parts: Vec<Vec<[f64; 3]>> = parts
            .into_iter()
            .map(|points| points.into_iter().map(|p| p.map(mm)).collect())
            .collect();
        out.insert(
            id,
            serde_json::json!({
                "id": id,
                "kind": format!("{kind:?}"),
                "ground": ground,
                "parts": parts,
            }),
        );
    }
    // The kit-drawn structures: the ladders and ropes, and the brook's sink rock.
    let mut kits = BTreeMap::<u32, (String, Vec<serde_json::Value>)>::new();
    let piece = |entry: &str, frame: Affine| serde_json::json!({"asset": entry, "m": frame.m.map(mm), "t": frame.t.map(mm)});
    for (collider, entry, frame) in mmorpg_presentation::climbing::aids(&scenery) {
        let Some(id) = collider else { continue };
        let kind = scenery
            .props
            .iter()
            .find(|prop| prop.collider == Some(id))
            .ok_or("a climbing aid's collider has no prop")?
            .kind;
        kits.entry(id)
            .or_insert_with(|| (format!("{kind:?}"), Vec::new()))
            .1
            .push(piece(entry, frame));
    }
    for (entry, frame) in mmorpg_presentation::river::sink_parts(&scenery) {
        kits.entry(mmorpg_greyhaven::greyhaven_vale::brook::SINK_ROCK)
            .or_insert_with(|| ("Sink".to_owned(), Vec::new()))
            .1
            .push(piece(entry, frame));
    }
    for (id, (kind, pieces)) in kits {
        if out.contains_key(&id) {
            return Err(format!("structure {id} is both drawn and kit pieces").into());
        }
        out.insert(
            id,
            serde_json::json!({"id": id, "kind": kind, "kit": pieces}),
        );
    }
    let out: Vec<_> = out.into_values().collect();
    println!("{}", serde_json::to_string(&out)?);
    Ok(())
}
