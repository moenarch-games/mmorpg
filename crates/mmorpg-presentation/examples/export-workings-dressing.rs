//! Offline: Greyhaven's remaining procedural camps, stockade, watchtowers, quarry, jetty, graves,
//! fields and reeds → committed world dressing from asset-tooling's `greyhaven-workings` and
//! `greyhaven-marsh-plants` kits, and its remaining block-built houses, barns and windmills from
//! the kits that already draw the others.
//!
//! What stands over a prop names it as its `fallbackCollider`: the zone keeps colliding with the
//! shapes `content/greyhaven/authoring/collision.py` made of the procedural models, whose boxes
//! the art keeps to, and those models stay the stand-in while the kit is not drawn. A stockade, a
//! jetty and a rail line are tiled with their modules along their length; a watchtower is laid
//! from faces, turrets, a deck and battlements of two metres.
//!
//! `cargo run --quiet --locked -p mmorpg-presentation --example export-workings-dressing
//! > content/greyhaven/dressing/workings.json`
use std::f64::consts::{FRAC_PI_2, TAU};

use mmorpg_greyhaven::greyhaven_vale::fort;
use mmorpg_presentation::{
    prop_frame,
    world_dressing::{self, Placed},
};
use mmorpg_scenery::{Prop, PropKind, Scenery};

/// This file's placement IDs, skipped when reading which colliders are already dressed.
const PREFIX: &str = "workings-";

/// Collects the placements, metres and radians in.
struct Out<'a> {
    scenery: &'a Scenery,
    placed: Vec<Placed>,
}

/// One placement: its foot, turn, pitch about its own X and scale.
#[derive(Clone, Copy)]
struct At {
    p: [f64; 3],
    yaw: f64,
    pitch: f64,
    scale: [f64; 3],
}

impl At {
    fn new(p: [f64; 3], yaw: f64) -> Self {
        Self {
            p,
            yaw,
            pitch: 0.,
            scale: [1.; 3],
        }
    }

    fn scaled(self, scale: [f64; 3]) -> Self {
        Self { scale, ..self }
    }

    /// This place in the frame `at`, whose turn it shares.
    fn within(self, at: Self) -> Self {
        let (s, c) = at.yaw.sin_cos();
        let [x, y, z] = self.p;
        Self {
            p: [
                at.p[0] + x * c + z * s,
                at.p[1] + y,
                at.p[2] + z * c - x * s,
            ],
            yaw: self.yaw + at.yaw,
            ..self
        }
    }
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn steps(radians: f64) -> u16 {
    ((radians / TAU).rem_euclid(1.) * 65_536.).round() as u32 as u16
}

impl Out<'_> {
    /// The drawn ground at `(x, z)` metres.
    #[allow(clippy::cast_possible_truncation)]
    fn floor(&self, x: f64, z: f64) -> f64 {
        f64::from(
            self.scenery
                .surface_at((x * 100.).round() as i32, (z * 100.).round() as i32),
        ) / 100.
    }

    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn put(&mut self, id: String, asset: &str, at: At, over: Option<u32>) -> &mut Placed {
        let pitch = (at.pitch / TAU * 65_536.).round() as i16;
        self.placed.push(Placed {
            id: format!("{PREFIX}{id}"),
            asset: asset.to_owned(),
            position: at.p.map(|v| (v * 100.).round() as i32),
            yaw: steps(at.yaw),
            scale: at.scale.map(|v| (v * 1000.).round().max(1.) as u16),
            collider: None,
            grip: None,
            fallback_collider: over,
            wear: 0,
            ground_detail: false,
            cull: None,
            tilt: [pitch, 0],
            tint: 0,
        });
        self.placed.last_mut().expect("just placed")
    }

    fn kit(&mut self, id: String, piece: &str, at: At, over: Option<u32>) -> &mut Placed {
        self.put(id, &format!("greyhaven-workings.kit.{piece}"), at, over)
    }
}

/// A number in [0, 1) that stays the same for the same place.
fn hash(x: f64, z: f64) -> f64 {
    let v = (x * 12.9898 + z * 78.233).sin() * 43_758.545_3;
    v - v.floor()
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    mmorpg_greyhaven::install();
    let scenery = mmorpg_scenery::greyhaven_vale_scenery();
    let dressed: std::collections::BTreeSet<u32> = world_dressing::committed()
        .iter()
        .filter(|placed| !placed.id.starts_with(PREFIX))
        .flat_map(|placed| [placed.collider, placed.fallback_collider])
        .flatten()
        .collect();
    let mut out = Out {
        scenery: &scenery,
        placed: Vec::new(),
    };
    let mut gates: Vec<[f64; 3]> = Vec::new();
    let mut fields = 0;
    let mut beds = 0;
    for p in &scenery.props {
        let half = p.half_extents.map(|v| f64::from(v) / 100.);
        let [x, z] = [p.position[0], p.position[2]].map(|v| f64::from(v) / 100.);
        let foot = At::new([x, out.floor(x, z), z], f64::from(p.yaw) / 65_536. * TAU);
        let Some(id) = p.collider else {
            match p.kind {
                PropKind::CropRow => {
                    crop(&mut out, fields, foot, half[0]);
                    fields += 1;
                }
                PropKind::Reeds => {
                    reeds(&mut out, beds, foot);
                    beds += 1;
                }
                _ => {}
            }
            continue;
        };
        if dressed.contains(&id) || fort::dresses(id) {
            continue;
        }
        let over = Some(id);
        // A building faces its road or the plaza, as its procedural model does.
        let facing = |s: &Scenery| {
            let (frame, _) = prop_frame(s, p);
            At {
                yaw: frame.m[2].atan2(frame.m[0]),
                ..foot
            }
        };
        match p.kind {
            PropKind::Tent => {
                let piece = if hash(x, z) < 0.6 {
                    "tent"
                } else {
                    "tent-worn"
                };
                let at = facing(&scenery).scaled([half[0] / 1.5, half[1] / 1.1, half[2] / 1.5]);
                out.kit(format!("{id}-tent"), piece, at, over);
            }
            PropKind::Campfire => {
                let at = At {
                    yaw: hash(x, z) * TAU,
                    ..foot
                };
                out.kit(format!("{id}-campfire"), "campfire", at, over);
            }
            PropKind::MineEntrance => {
                let at = facing(&scenery);
                out.kit(format!("{id}-mine"), "mine-entrance", at, over);
                // The line it was worked by runs out of it: the quarry's reaches the Hollow's.
                if id != HOLLOW_MINE {
                    let from = At::new([0., 0., 0.9], 0.).within(at).p;
                    let to = At::new([0., 0., 7.2], 0.).within(at).p;
                    rails(&mut out, "far-mine", &[[from[0], from[2]], [to[0], to[2]]]);
                }
            }
            PropKind::PalisadeSegment => stockade(&mut out, id, foot, half),
            PropKind::GatePost => {
                out.kit(format!("{id}-post"), "gate-post", foot, over);
                if let Some(other) = gates.iter().find(|q| (q[0] - x).hypot(q[2] - z) < 7.) {
                    let gap = (other[0] - x).hypot(other[2] - z);
                    let beam = At::new(
                        [
                            (other[0] + x) / 2.,
                            other[1].midpoint(foot.p[1]),
                            (other[2] + z) / 2.,
                        ],
                        -(other[2] - z).atan2(other[0] - x),
                    )
                    .scaled([gap / 5.2, 1., 1.]);
                    out.kit(format!("{id}-beam"), "gate-beam", beam, None);
                }
                gates.push(foot.p);
            }
            PropKind::Dock => {
                #[allow(clippy::cast_possible_truncation)]
                let count = (half[0] / 1.).round().max(1.) as i32;
                for k in 0..count {
                    let along = -half[0] + (f64::from(k) + 0.5) * 2. * half[0] / f64::from(count);
                    let at = At::new([along, 0., 0.], 0.).within(foot).scaled([
                        half[0] / f64::from(count),
                        1.,
                        half[2] / 0.9,
                    ]);
                    let piece = ["dock-a", "dock-b"][usize::from(k % 2 == 1)];
                    out.kit(format!("{id}-dock-{k}"), piece, at, over);
                }
            }
            PropKind::LoadingDock => {
                let at = foot.scaled([half[0] / 1.5, half[1] / 0.75, half[2] / 1.5]);
                out.kit(format!("{id}-loading-dock"), "loading-dock", at, over);
            }
            PropKind::Ramp => {
                // The shallow cart ramp, the steep chute and the jetty's short one.
                let (piece, size) = if half[1] < 0.5 {
                    ("ramp-jetty", [1., 0.2, 0.5])
                } else if half[2] < 1. {
                    ("ramp-chute", [1., 0.75, 0.43])
                } else {
                    ("ramp-cart", [1., 0.75, 2.5])
                };
                let at = foot.scaled([0, 1, 2].map(|k| half[k] / size[k]));
                out.kit(format!("{id}-ramp"), piece, at, over);
            }
            PropKind::Gravestone => {
                let piece = ["headstone-a", "headstone-b", "headstone-c"]
                    [((hash(x, z) * 3.) as usize).min(2)];
                let turned = At {
                    yaw: foot.yaw + (hash(z, x) - 0.5) * 0.16,
                    ..foot
                };
                out.kit(format!("{id}-headstone"), piece, turned, over);
            }
            PropKind::Barn | PropKind::Windmill => building(&mut out, p, id, facing(&scenery)),
            PropKind::House if id != mmorpg_greyhaven::greyhaven_vale::ids::MARSHAL_HOUSE => {
                house(&mut out, id, facing(&scenery), prop_frame(&scenery, p).1)?;
            }
            PropKind::Keep => {
                let (_, [w, d]) = prop_frame(&scenery, p);
                let gaps = mmorpg_presentation::climbs_up(&scenery, p);
                tower(&mut out, id, facing(&scenery), [w, d, half[1] * 2.], &gaps);
            }
            _ => {}
        }
    }
    quarry(&mut out);
    torches(&mut out);
    println!(
        "{}",
        mmorpg_scenery::layout::dressing_json("greyhaven-workings", &out.placed)?
    );
    Ok(())
}

/// A field row: ridges of soil and standing wheat end to end.
fn crop(out: &mut Out<'_>, row: usize, at: At, half: f64) {
    #[allow(clippy::cast_possible_truncation)]
    let count = (half * 2. / 2.09).round().max(1.) as i32;
    let step = half * 2. / f64::from(count);
    for k in 0..count {
        let place = At::new([-half + (f64::from(k) + 0.5) * step, 0., 0.], 0.).within(at);
        let [x, _, z] = place.p;
        let turned = if hash(x, z) < 0.5 { 0. } else { TAU / 2. };
        let place = At {
            p: [x, out.floor(x, z), z],
            yaw: place.yaw + turned,
            ..place
        };
        let tall = 0.86 + 0.28 * hash(z, x);
        out.kit(
            format!("field-{row}-wheat-{k}"),
            "crop-wheat",
            place.scaled([step / 2.09, tall, 1.]),
            None,
        );
    }
}

/// A clump at the water: mostly cattails, thinner reeds and rushes between them.
fn reeds(out: &mut Out<'_>, clump: usize, at: At) {
    let [x, _, z] = at.p;
    let (piece, size) = match (hash(x, z) * 10.) as u32 {
        0..=4 => ("cattails", 0.85),
        5..=6 => ("reeds-edge", 0.62),
        7..=8 => ("rushes", 1.),
        _ => ("sedge-tussock", 1.),
    };
    let size = size * (0.85 + 0.3 * hash(z, x));
    out.put(
        format!("reeds-{clump}"),
        &format!("greyhaven-marsh-plants.kit.{piece}"),
        At {
            yaw: hash(x + 1., z) * TAU,
            ..at
        }
        .scaled([size; 3]),
        None,
    )
    .cull = Some(mmorpg_presentation::Cull::Scatter);
}

/// A run of stockade in 2.4 m modules, each on the ground under it.
fn stockade(out: &mut Out<'_>, id: u32, at: At, half: [f64; 3]) {
    let along_x = half[0] >= half[2];
    let long = half[0].max(half[2]);
    #[allow(clippy::cast_possible_truncation)]
    let count = (long * 2. / 2.4).round().max(1.) as i32;
    let step = long * 2. / f64::from(count);
    for k in 0..count {
        let offset = -long + (f64::from(k) + 0.5) * step;
        let place = At::new(
            if along_x {
                [offset, 0., 0.]
            } else {
                [0., 0., offset]
            },
            if along_x { 0. } else { FRAC_PI_2 },
        )
        .within(at);
        let [x, _, z] = place.p;
        let turned = if hash(x, z) < 0.5 { 0. } else { TAU / 2. };
        let piece = if hash(z, x) < 0.5 {
            "palisade-a"
        } else {
            "palisade-b"
        };
        let place = At {
            p: [x, out.floor(x, z), z],
            yaw: place.yaw + turned,
            ..place
        };
        out.kit(
            format!("{id}-palisade-{k}"),
            piece,
            place.scaled([step / 2.4, half[1] / 1.5, 1.]),
            Some(id),
        );
    }
}

/// The authored fort's barn and windmill stand at Millbrook, in the world's own frame: another
/// one is theirs moved and turned to its place.
fn building(out: &mut Out<'_>, p: &Prop, id: u32, at: At) {
    let (asset, model) = if p.kind == PropKind::Barn {
        ("greyhaven.fort.barn", MILLBROOK_BARN)
    } else {
        ("greyhaven.fort.windmill", MILLBROOK_WINDMILL)
    };
    let Some(first) = out.scenery.props.iter().find(|q| q.collider == Some(model)) else {
        return;
    };
    let (frame, _) = prop_frame(out.scenery, first);
    let turn = at.yaw - frame.m[2].atan2(frame.m[0]);
    let origin = [first.position[0], first.position[2]].map(|v| f64::from(v) / 100.);
    let ground = out.floor(origin[0], origin[1]);
    let place = At::new([-origin[0], -ground, -origin[1]], 0.).within(At { yaw: turn, ..at });
    let name = asset.rsplit('.').next().unwrap_or(asset);
    out.put(format!("{id}-{name}"), asset, place, Some(id));
}
const MILLBROOK_BARN: u32 = 200;
const MILLBROOK_WINDMILL: u32 = 202;

/// A house from the Outpost's composition, stretched to its footprint `[w, d]` (half extents).
fn house(
    out: &mut Out<'_>,
    id: u32,
    at: At,
    [w, d]: [f64; 2],
) -> Result<(), Box<dyn std::error::Error>> {
    #[derive(serde::Deserialize)]
    struct Module {
        id: String,
        asset: String,
        position: [i32; 3],
        quarters: u8,
    }
    #[derive(serde::Deserialize)]
    struct Compositions {
        templates: std::collections::BTreeMap<String, Vec<Module>>,
    }
    let compositions: Compositions = serde_json::from_str(include_str!(
        "../../../content/greyhaven/authoring/outpost-buildings.json"
    ))?;
    // Its ridge runs along the footprint's longer side, as the procedural model's does.
    let (at, [w, d]) = if w < d {
        (
            At {
                yaw: at.yaw + FRAC_PI_2,
                ..at
            },
            [d, w],
        )
    } else {
        (at, [w, d])
    };
    // The composition's door is in its +Z wall, 8 m wide and 6 m deep.
    let [sx, sz] = [w / 4., d / 3.];
    // It stands on the lowest ground under it, so no wall floats.
    let floor = [[-w, -d], [w, -d], [-w, d], [w, d]]
        .map(|[x, z]| {
            let p = At::new([x, 0., z], 0.).within(at).p;
            out.floor(p[0], p[2])
        })
        .into_iter()
        .fold(f64::INFINITY, f64::min);
    let at = At {
        p: [at.p[0], floor, at.p[2]],
        ..at
    };
    let wear = (id.wrapping_mul(0x9E37_79B1) >> 24) as u8;
    for module in &compositions.templates["house"] {
        let [x, y, z] = module.position.map(|v| f64::from(v) / 100.);
        let turned = module.quarters % 2 == 1;
        let place = At::new([x * sx, y, z * sz], f64::from(module.quarters) * FRAC_PI_2)
            .within(at)
            .scaled(if turned { [sz, 1., sx] } else { [sx, 1., sz] });
        out.put(
            format!("{id}-{}", module.id),
            &module.asset,
            place,
            Some(id),
        )
        .wear = wear;
    }
    Ok(())
}

/// A watchtower `w` × `d` (half extents) and `h` tall, its door in its +Z face: the body, corner
/// turrets and battlements of the procedural keep it stands over, which the zone collides with.
/// The battlements leave a gap where a ladder or rope tops out (`gaps`).
#[allow(clippy::cast_possible_truncation)]
fn tower(out: &mut Out<'_>, id: u32, at: At, [w, d, h]: [f64; 3], gaps: &[[f64; 2]]) {
    let over = Some(id);
    let mut put = |name: String, piece: &str, place: At| {
        out.kit(format!("{id}-{name}"), piece, place.within(at), over);
    };
    // Each face: its half width, how far out it lies and its turn.
    for (face, (half, away)) in [(w, d), (d, w), (w, d), (d, w)].into_iter().enumerate() {
        let turn = At::new([0.; 3], face as f64 * FRAC_PI_2);
        let columns = half.round() as i32;
        let rows = (h / 2.).round() as i32;
        let (wide, tall) = (half / f64::from(columns), h / 2. / f64::from(rows));
        let slits = ((h * 0.8 / 2. / tall) as i32).min(rows - 1);
        for column in 0..columns {
            let x = -half + (f64::from(column) + 0.5) * 2. * wide;
            for row in 0..rows {
                let y = f64::from(row) * 2. * tall;
                let slit = row == slits && (column == 0 || column == columns - 1) && half > 2.5
                    || row == slits && half <= 2.5 && column == 0;
                let piece = if slit {
                    "tower-wall-slit"
                } else {
                    "tower-wall"
                };
                put(
                    format!("face-{face}-{column}-{row}"),
                    piece,
                    At::new([x, y, away], 0.)
                        .scaled([wide, tall, 1.])
                        .within(turn),
                );
            }
            for (band, (y, tall, out)) in
                [(0.35, 2.4, 0.), (h * 0.62, 1., 0.02), (h + 0.22, 1.7, 0.16)]
                    .into_iter()
                    .enumerate()
            {
                put(
                    format!("band-{face}-{column}-{band}"),
                    "tower-band",
                    At::new([x, y, away + out], 0.)
                        .scaled([wide * 1.01, tall, 1.])
                        .within(turn),
                );
            }
        }
    }
    for i in 0..w.round() as i32 {
        for j in 0..d.round() as i32 {
            let [x, z] = [(i, w), (j, d)].map(|(k, half)| {
                let step = 2. * half / half.round();
                -half + (f64::from(k) + 0.5) * step
            });
            let size = [w / w.round(), 1., d / d.round()];
            put(
                format!("deck-{i}-{j}"),
                "tower-deck",
                At::new([x, h + 0.02, z], 0.).scaled(size),
            );
        }
    }
    let crenel = |x: f64, z: f64| gaps.iter().any(|[gx, gz]| (x - gx).hypot(z - gz) < 1.);
    let mut merlons = Vec::new();
    let mut x = -w + 0.6;
    while x <= w - 0.5 {
        merlons.extend([[x, d + 0.02], [x, -d - 0.02]]);
        x += 1.6;
    }
    let mut z = -d + 0.6;
    while z <= d - 0.5 {
        merlons.extend([[w + 0.02, z], [-w - 0.02, z]]);
        z += 1.6;
    }
    for (k, [x, z]) in merlons.into_iter().enumerate() {
        if !crenel(x, z) {
            put(
                format!("merlon-{k}"),
                "tower-merlon",
                At::new([x, h + 0.46, z], 0.).scaled([0.98, 1.02, 0.98]),
            );
        }
    }
    let r = 2.3_f64.min(w.min(d) / 2.);
    let top = h + 3.2;
    let storeys = (top / 2.).round() as i32;
    for (corner, [sx, sz]) in [[-1., -1.], [1., -1.], [1., 1.], [-1., 1.]]
        .into_iter()
        .enumerate()
    {
        let [x, z] = [sx * (w - r), sz * (d - r)];
        for k in 0..storeys {
            let tall = top / 2. / f64::from(storeys);
            put(
                format!("turret-{corner}-{k}"),
                "turret-storey",
                At::new(
                    [x, f64::from(k) * 2. * tall, z],
                    f64::from(k % 2) * TAU / 32.,
                )
                .scaled([r, tall, r]),
            );
        }
        put(
            format!("turret-{corner}-roof"),
            "turret-roof",
            At::new([x, top, z], 0.).scaled([r * 0.95, 1., r * 0.95]),
        );
    }
    // A small tower has a small door.
    let door = (w / 4.).clamp(0.55, 1.);
    put(
        "door".into(),
        "tower-door",
        At::new([0., 0., d + 0.02], 0.).scaled([door, door, 1.]),
    );
    for (side, sx) in [("left", -1.), ("right", 1.)] {
        let size = (w / 4.).clamp(0.5, 1.);
        put(
            format!("banner-{side}"),
            "banner",
            At::new([sx * (w - r), h * 0.62 - 0.35, d + 0.03], 0.).scaled([size, size, 1.]),
        );
    }
}

/// The Hollow's old mine, whose line the quarry's reaches.
const HOLLOW_MINE: u32 = 410;

/// Cart line along `line` in 0.9 m lengths, each on the ground and pitched with it.
fn rails(out: &mut Out<'_>, name: &str, line: &[[f64; 2]]) {
    for (part, pair) in line.windows(2).enumerate() {
        let ([ax, az], [bx, bz]) = (pair[0], pair[1]);
        let (dx, dz) = (bx - ax, bz - az);
        let long = dx.hypot(dz);
        #[allow(clippy::cast_possible_truncation)]
        let count = (long / 0.9).round().max(1.) as i32;
        let step = long / f64::from(count);
        for k in 0..count {
            let at = |t: f64| {
                let [x, z] = [ax + dx * t, az + dz * t];
                [x, out.floor(x, z), z]
            };
            let [a, b] = [0., 1.].map(|end| at((f64::from(k) + end) / f64::from(count)));
            let [x, _, z] = at((f64::from(k) + 0.5) / f64::from(count));
            let piece = match (hash(x, z) * 10.) as u32 {
                0..=5 => "rail-a",
                6..=8 => "rail-b",
                _ => "rail-c",
            };
            let place = At {
                p: [x, a[1].midpoint(b[1]), z],
                yaw: dx.atan2(dz),
                pitch: -((b[1] - a[1]) / step).atan(),
                scale: [1., 1., step / 0.9 * 1.005],
            };
            out.kit(format!("{name}-{part}-rail-{k}"), piece, place, None);
        }
    }
}

/// The Redbrand quarry's old workings (#1195, owner-approved mock-up "Redbrand quarry mock-up
/// (1195 3b)"): a cart line from the old mine's adit west across the floor and out through the
/// gateway, with a branch to a spoil heap in the north-east corner and a mine cart on the line; a
/// hand winch over an old shaft on the east rim above the adit; and a wooden derrick by the south
/// wall reaching over stacked cut blocks. Nothing here collides.
fn quarry(out: &mut Out<'_>) {
    rails(
        out,
        "quarry-main",
        &[
            [18.0, -113.0],
            [13.5, -113.0],
            [12.0, -113.0],
            [4.0, -112.0],
            [-8.0, -111.5],
            [-19.0, -112.5],
            [-30.0, -113.5],
        ],
    );
    rails(
        out,
        "quarry-branch",
        &[[12.0, -113.0], [13.0, -120.0], [11.5, -126.0]],
    );
    let place = |out: &Out<'_>, x: f64, z: f64, up: f64, yaw: f64| {
        At::new([x, out.floor(x, z) + up, z], yaw)
    };
    let cart = place(out, 14.5, -113.0, 0., FRAC_PI_2);
    out.kit("quarry-cart".into(), "mine-cart", cart, None);
    let heap = place(out, 10.5, -128.5, 0., 0.6);
    out.kit("quarry-spoil".into(), "spoil-heap", heap, None);
    let [wx, wz] = [26.0, -116.0];
    if let Some(top) = rock_top(out.scenery, wx, wz) {
        out.kit(
            "quarry-windlass".into(),
            "windlass",
            At::new([wx, top, wz], 0.),
            None,
        );
    }
    // Its boom reaches from the mast to over the hanging block.
    let ([mx, mz], [tx, tz]) = ([9.5_f64, -94.5_f64], [4.0, -98.5]);
    let derrick = place(out, mx, mz, 0., (tx - mx).atan2(tz - mz));
    out.kit("quarry-derrick".into(), "derrick", derrick, None);
    for (k, (x, z, up, yaw)) in [
        (6.0, -97.6, 0., 0.1),
        (7.4, -97.3, 0., -0.05),
        (6.7, -97.5, 0.9, 0.25),
        (-4.0, -130.4, 0., 0.3),
        (-2.6, -130.0, 0., 0.09),
        (-12.0, -96.4, 0., 0.),
        (3.6, -94.8, 0., 2.9),
    ]
    .into_iter()
    .enumerate()
    {
        let at = place(out, x, z, up, yaw);
        let piece = ["cut-block-a", "cut-block-b", "cut-block-c"][k % 3];
        out.kit(format!("quarry-block-{k}"), piece, at, None);
    }
}

/// The torches on the walls of Redbrand's public cave.
fn torches(out: &mut Out<'_>) {
    for (k, [x, y, z]) in mmorpg_presentation::lights::CAVE_TORCHES
        .into_iter()
        .enumerate()
    {
        let [nx, nz] = mmorpg_presentation::lights::cave_torch_faces(k);
        out.kit(
            format!("cave-torch-{k}"),
            "wall-torch",
            At::new([x, y, z], nx.atan2(nz)),
            None,
        );
    }
}

/// The highest upward face of the authored rock over `(x, z)` metres, if any: there, the
/// quarry's rim.
fn rock_top(scenery: &Scenery, x: f64, z: f64) -> Option<f64> {
    scenery
        .collision_surfaces
        .iter()
        .flat_map(|mesh| {
            let point = |i: u32| {
                let v = mesh.vertices[i as usize];
                std::array::from_fn::<f64, 3, _>(|a| f64::from(v[a] + mesh.position[a]) / 100.)
            };
            mesh.triangles.iter().filter_map(move |&[a, b, c]| {
                let [a, b, c] = [point(a), point(b), point(c)];
                let d = (b[0] - a[0]) * (c[2] - a[2]) - (b[2] - a[2]) * (c[0] - a[0]);
                if d.abs() < 1e-9 {
                    return None;
                }
                let u = ((x - a[0]) * (c[2] - a[2]) - (z - a[2]) * (c[0] - a[0])) / d;
                let v = ((b[0] - a[0]) * (z - a[2]) - (b[2] - a[2]) * (x - a[0])) / d;
                (u >= 0. && v >= 0. && u + v <= 1.)
                    .then(|| a[1] + u * (b[1] - a[1]) + v * (c[1] - a[1]))
            })
        })
        .reduce(f64::max)
}
