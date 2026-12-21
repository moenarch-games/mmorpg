//! Greyhaven's waters against the ground under them (#1598): how deep each channel and lake is,
//! and whether its banks hold the water or the surface hangs past them.
//!
//! cargo run --release -p mmorpg-core --example water_survey [-- --json OUT.json]
//!
//! Every water volume of the zone is surveyed on the zone's terrain grid (a candidate build,
//! `MMORPG_TERRAIN_CANDIDATE`, surveys the candidate's ground):
//!
//! - a channel every 4 m along its centre line: the depth at the centre and at 80 % of the half
//!   width, and the bank's height over the surface 1 m and 2 m past the water's edge on both sides;
//! - a lake or pool along 16 rays from its centre: depth at fractions of the radius, the shelf
//!   (depth under 0.5 m) at the shore, and the bank 1 m and 2 m past the edge.
//!
//! A bank below the surface is where the water's sheet stands in the air beside the ground.
//! Tooling only: nothing here is a rule.
use std::fmt::Write as _;

use mmorpg_core::{Terrain, WaterVolume};
use mmorpg_greyhaven::greyhaven_vale;
use serde_json::{Value, json};

/// Metres between channel samples.
const STEP: f64 = 4.0;

/// The ground at `(x, z)` in metres, in metres.
fn ground(terrain: &Terrain, x: f64, z: f64) -> f64 {
    #[allow(clippy::cast_possible_truncation)]
    let height = terrain.height_at((x * 100.).round() as i32, (z * 100.).round() as i32);
    f64::from(height) / 100.
}

fn quantile(values: &[f64], at: f64) -> f64 {
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss
    )]
    sorted
        .get(((sorted.len().saturating_sub(1)) as f64 * at) as usize)
        .copied()
        .unwrap_or(f64::NAN)
}

fn spread(values: &[f64]) -> Value {
    let round = |v: f64| (v * 100.).round() / 100.;
    json!({
        "min": round(quantile(values, 0.)),
        "p10": round(quantile(values, 0.1)),
        "median": round(quantile(values, 0.5)),
        "max": round(quantile(values, 1.)),
    })
}

#[allow(clippy::cast_precision_loss)]
fn share(count: usize, of: usize) -> f64 {
    if of == 0 {
        0.
    } else {
        (count as f64 / of as f64 * 1000.).round() / 1000.
    }
}

fn channel(terrain: &Terrain, water: &WaterVolume, points: &[[i32; 2]], half: f64) -> Value {
    let surface = f64::from(water.surface) / 100.;
    let (mut centre, mut edge, mut bank1, mut bank2) = (vec![], vec![], vec![], vec![]);
    let mut length = 0.;
    for pair in points.windows(2) {
        let a = [f64::from(pair[0][0]) / 100., f64::from(pair[0][1]) / 100.];
        let b = [f64::from(pair[1][0]) / 100., f64::from(pair[1][1]) / 100.];
        let (dx, dz) = (b[0] - a[0], b[1] - a[1]);
        let span = dx.hypot(dz);
        if span <= 0. {
            continue;
        }
        let (nx, nz) = (-dz / span, dx / span);
        let mut s = 0.;
        while s < span {
            let (x, z) = (a[0] + dx * s / span, a[1] + dz * s / span);
            let at = |d: f64| ground(terrain, x + nx * d, z + nz * d);
            centre.push(surface - at(0.));
            edge.push((surface - at(-0.8 * half)).min(surface - at(0.8 * half)));
            bank1.push((at(-half - 1.) - surface).min(at(half + 1.) - surface));
            bank2.push((at(-half - 2.) - surface).min(at(half + 2.) - surface));
            s += STEP;
        }
        length += span;
    }
    let n = centre.len();
    json!({
        "name": water.name,
        "kind": "channel",
        "surface": surface,
        "halfWidth": half,
        "lengthM": length.round(),
        "samples": n,
        "centreDepth": spread(&centre),
        "edgeDepth": spread(&edge),
        "bank1m": spread(&bank1),
        "bank2m": spread(&bank2),
        "shareCentreUnder50cm": share(centre.iter().filter(|&&d| d < 0.5).count(), n),
        "shareCentreUnder1m": share(centre.iter().filter(|&&d| d < 1.0).count(), n),
        "shareDryCentre": share(centre.iter().filter(|&&d| d <= 0.).count(), n),
        "shareBankBelowSurface": share(bank1.iter().filter(|&&d| d < 0.).count(), n),
    })
}

fn lake(terrain: &Terrain, water: &WaterVolume) -> Value {
    let surface = f64::from(water.surface) / 100.;
    let centre = [
        f64::from(water.centre[0]) / 100.,
        f64::from(water.centre[1]) / 100.,
    ];
    let radii = [
        f64::from(water.radii[0]) / 100.,
        f64::from(water.radii[1]) / 100.,
    ];
    let fractions = [0.0, 0.25, 0.5, 0.7, 0.8, 0.9, 0.95, 1.0];
    let (mut bank1, mut bank2, mut shelves, mut rays) = (vec![], vec![], vec![], vec![]);
    let mut deepest = f64::MIN;
    for k in 0..16 {
        let angle = f64::from(k) * std::f64::consts::TAU / 16.;
        let (ux, uz) = (angle.cos(), angle.sin());
        let radius = 1. / ((ux / radii[0]).powi(2) + (uz / radii[1]).powi(2)).sqrt();
        let at = |r: f64| ground(terrain, centre[0] + ux * r, centre[1] + uz * r);
        let depths: Vec<f64> = fractions.iter().map(|f| surface - at(f * radius)).collect();
        // Metres in from the edge before the water is 0.5 m deep.
        let mut shelf = 0.;
        while shelf < radius && surface - at(radius - shelf) < 0.5 {
            shelf += 0.5;
        }
        let mut r = 0.;
        while r < radius {
            deepest = deepest.max(surface - at(r));
            r += 1.;
        }
        shelves.push(shelf);
        bank1.push(at(radius + 1.) - surface);
        bank2.push(at(radius + 2.) - surface);
        rays.push(json!({
            "degrees": k * 360 / 16,
            "radiusM": (radius * 10.).round() / 10.,
            "depthAtFraction": fractions.iter().zip(&depths)
                .map(|(f, d)| json!([f, (d * 100.).round() / 100.])).collect::<Vec<_>>(),
        }));
    }
    let n = bank1.len();
    json!({
        "name": water.name,
        "kind": "lake",
        "surface": surface,
        "radii": radii,
        "deepestM": (deepest * 100.).round() / 100.,
        "centreDepth": ((surface - ground(terrain, centre[0], centre[1])) * 100.).round() / 100.,
        "shelfM": spread(&shelves),
        "bank1m": spread(&bank1),
        "bank2m": spread(&bank2),
        "shareBankBelowSurface": share(bank1.iter().filter(|&&d| d < 0.).count(), n),
        "rays": rays,
    })
}

fn main() {
    let mut args = std::env::args().skip(1);
    let mut json_out = None;
    while let Some(arg) = args.next() {
        if arg == "--json" {
            json_out = args.next();
        }
    }
    let terrain = greyhaven_vale::terrain();
    let content = greyhaven_vale::content();
    let mut waters = vec![];
    let mut table = String::new();
    for water in content.waters() {
        let survey = if let Some(course) = &water.channel {
            channel(
                &terrain,
                water,
                &course.points,
                f64::from(course.half_width) / 100.,
            )
        } else {
            lake(&terrain, water)
        };
        let get = |key: &str, field: &str| survey[key][field].as_f64().unwrap_or(f64::NAN);
        let _ = writeln!(
            table,
            "{:28} {:7} surface {:7.2} depth centre min/med/max {:5.2}/{:5.2}/{:5.2}  bank+1m min/med {:+5.2}/{:+5.2}  bank below surface {:5.1}%",
            survey["name"].as_str().unwrap_or(""),
            survey["kind"].as_str().unwrap_or(""),
            survey["surface"].as_f64().unwrap_or(f64::NAN),
            if water.channel.is_some() {
                get("centreDepth", "min")
            } else {
                survey["centreDepth"].as_f64().unwrap_or(f64::NAN)
            },
            if water.channel.is_some() {
                get("centreDepth", "median")
            } else {
                f64::NAN
            },
            if water.channel.is_some() {
                get("centreDepth", "max")
            } else {
                survey["deepestM"].as_f64().unwrap_or(f64::NAN)
            },
            get("bank1m", "min"),
            get("bank1m", "median"),
            survey["shareBankBelowSurface"].as_f64().unwrap_or(0.) * 100.,
        );
        waters.push(survey);
    }
    print!("{table}");
    if let Some(path) = json_out {
        let doc = json!({
            "candidateBuild": greyhaven_vale::candidate::embedded(),
            "waters": waters,
        });
        std::fs::write(
            &path,
            serde_json::to_string_pretty(&doc).unwrap_or_default() + "\n",
        )
        .expect("the survey file is writable");
    }
}
