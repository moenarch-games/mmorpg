//! Offline layout → the nature bundle's committed world dressing (#683), for any terrain zone
//! (#2102).
//!
//! ```sh
//! cargo run --quiet --locked -p mmorpg-presentation --example export-nature-dressing [layout] \
//!     > content/greyhaven/dressing/nature.json
//! cargo run --quiet --locked -p mmorpg-presentation --example export-nature-dressing -- \
//!     --zone isendale > content/isendale/dressing/nature.json
//! ```
//!
//! A zone other than Greyhaven composes its own scenery's props. A trunk another of the zone's
//! committed dressing files draws (a placement naming it as `fallbackCollider`, as the taiga's
//! cover does) is left to that file.

use std::collections::BTreeSet;

use mmorpg_greyhaven::terrain_zone::TerrainZone;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let zone = match args.iter().position(|arg| arg == "--zone") {
        Some(index) => {
            let name = args.get(index + 1).ok_or("--zone needs a zone")?;
            TerrainZone::named(name).ok_or_else(|| format!("no terrain zone {name}"))?
        }
        None => TerrainZone::Greyhaven,
    };
    let (area, scenery) = if zone == TerrainZone::Greyhaven {
        let (_, scenery) = mmorpg_scenery::layout::exporter_input(args.first().cloned())?;
        ("greyhaven-nature".to_owned(), scenery)
    } else {
        mmorpg_greyhaven::install();
        (
            format!("{}-nature", zone.directory()),
            mmorpg_scenery::scenery_for_zone(zone.id()),
        )
    };
    // The trunks the zone's other dressing draws.
    let drawn: BTreeSet<String> = mmorpg_presentation::world_dressing::zone_placed(zone)
        .iter()
        .filter_map(|placed| placed.fallback_collider)
        .map(|collider| format!("nature:{collider}"))
        .collect();
    let placed: Vec<_> = mmorpg_presentation::nature::compose_all(&scenery)
        .iter()
        .filter(|composed| !drawn.contains(&composed.id))
        .map(mmorpg_presentation::nature::Composed::placed)
        .collect();
    println!("{}", mmorpg_scenery::layout::dressing_json(&area, &placed)?);
    Ok(())
}
