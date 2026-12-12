//! Batch projection of positioned meadow coverage sources for offline regional authoring.
//! Read one JSON request from stdin and write records of little-endian i32 X/Z tile indices
//! followed by the tile's row-major RGBA coverage bytes.

use std::{
    collections::BTreeMap,
    io::{self, Write},
};

use mmorpg_presentation::grass::{Card, pack_coverage, project_cards};
use serde::Deserialize;

#[derive(Deserialize)]
struct Request {
    origin: [f64; 2],
    size: f64,
    samples: usize,
    gain: f64,
    cards: Vec<(String, f64, f64, f64)>,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let request: Request = serde_json::from_reader(io::stdin().lock())?;
    if !(2..=257).contains(&request.samples)
        || !request.size.is_finite()
        || request.size <= 0.
        || !request.gain.is_finite()
        || request.gain <= 0.
    {
        return Err("Invalid grass tile size, sample count or gain".into());
    }
    let [ox, oz] = request.origin;
    let tile = |world: f64, origin: f64| {
        let index = ((world - origin) / request.size).floor();
        if (f64::from(i32::MIN)..=f64::from(i32::MAX)).contains(&index) {
            Ok(index as i32)
        } else {
            Err("Grass source outside the supported tile grid")
        }
    };
    let mut tiles = BTreeMap::<(i32, i32), Vec<Card>>::new();
    for (asset, x, z, scale) in request.cards {
        if !scale.is_finite() || scale <= 0. {
            return Err("Grass source scale must be finite and positive".into());
        }
        let card = Card::from_asset(&asset, x, z, scale).ok_or("Unknown grass asset")?;
        let [xmin, zmin, xmax, zmax] = card.bounds();
        let [tx_min, tx_max, tz_min, tz_max] = [
            tile(xmin, ox)?,
            tile(xmax, ox)?,
            tile(zmin, oz)?,
            tile(zmax, oz)?,
        ];
        if tx_max.abs_diff(tx_min) >= 64 || tz_max.abs_diff(tz_min) >= 64 {
            return Err("A grass source may influence at most 64 tiles along each axis".into());
        }
        for tz in tz_min..=tz_max {
            for tx in tx_min..=tx_max {
                tiles.entry((tz, tx)).or_default().push(card);
            }
        }
    }

    let mut stdout = io::BufWriter::new(io::stdout().lock());
    let step = request.size / (request.samples - 1) as f64;
    for ((tz, tx), cards) in tiles {
        let x = ox + f64::from(tx) * request.size;
        let z = oz + f64::from(tz) * request.size;
        stdout.write_all(&tx.to_le_bytes())?;
        stdout.write_all(&tz.to_le_bytes())?;
        let coverage = project_cards(&cards, [x, z], step, request.samples);
        let packed: Vec<u8> = coverage
            .into_iter()
            .flat_map(|sample| pack_coverage(sample, request.gain))
            .collect();
        stdout.write_all(&packed)?;
    }
    stdout.flush()?;
    Ok(())
}
