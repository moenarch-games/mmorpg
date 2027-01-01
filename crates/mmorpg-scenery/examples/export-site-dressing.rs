//! Offline: a zone's site files (`content/<zone>/sites/`, #2118) → the world dressing clients
//! draw them from ([`mmorpg_scenery::site_dressing_json`]). Isendale is the only zone with sites.
//!
//! `cargo run -p mmorpg-scenery --example export-site-dressing > content/isendale/dressing/sites.json`
use mmorpg_greyhaven::isendale;

fn main() -> Result<(), String> {
    println!(
        "{}",
        mmorpg_scenery::site_dressing_json(isendale::sites(), &isendale::content())?
    );
    Ok(())
}
