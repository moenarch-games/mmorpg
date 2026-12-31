//! Greyhaven's waterfall, brook banks, timber crossing and moving foam (#513).
//! Authored course, water level and traversable structures come from core; this is only art.
use crate::{
    Animated, Draw, Group, Kit, Motion,
    batching::{Batcher, Cull, material},
    colour::{mix, rgb},
    geometry::matrix,
    geometry::metres,
    geometry::{Geometry, ID, at, blob, box_shape, frustum},
    ground::{self, Ground, Layer},
    terrain::{noise, surface},
};
use mmorpg_core::WaterChannel;
use mmorpg_greyhaven::greyhaven_vale::{brook as content, lake};
use mmorpg_scenery::{Scenery, TerrainGrid};
use std::sync::Arc;

fn draw(id: &str, g: Geometry, color: u32, opacity: f32) -> Draw {
    let mut m = material(color, false);
    m.opacity = opacity;
    Draw {
        id: id.to_owned(),
        resource_key: format!("scenery:{id}"),
        geometry: Arc::new(g),
        model: matrix(ID),
        material: m,
    }
}
fn offset(points: &[[i32; 2]], i: usize, width: f64) -> [f64; 2] {
    let a = points[i.saturating_sub(1)].map(metres);
    let b = points[(i + 1).min(points.len() - 1)].map(metres);
    let (dx, dz) = (b[0] - a[0], b[1] - a[1]);
    let l = dx.hypot(dz);
    [-dz / l * width, dx / l * width]
}

/// A stream's surface drawn with the shared stream water (#1342) flowing at `current`, core's
/// authored speed in units per second downstream.
fn stream_draw(id: &str, g: Geometry, current: i32) -> Draw {
    let mut d = draw(id, g, 0xffffff, 1.);
    d.material.water = Some(crate::water::stream(metres(current) as f32));
    d
}

/// The village brook as drawn: it goes underground at the sink ([`crate::river`]), one authored
/// point before the physics lane ends at the old drain, which lies behind the sink's rock.
pub(crate) fn village_drawn() -> &'static [[i32; 2]] {
    let points = content::village();
    &points[..points.len() - 1]
}

/// The authored course with its corners cut (Chaikin, twice) and stations at most a metre apart,
/// so the drawn water follows a curve. The polyline itself stays the physics lane and the bed.
pub(crate) fn water_course(points: &[[i32; 2]]) -> Vec<[f64; 2]> {
    let course: Vec<[f64; 2]> = points.iter().map(|point| point.map(metres)).collect();
    let line = mmorpg_greyhaven::greyhaven_vale::design::corner_cut(&course, 2, false);
    let mut stations = vec![line[0]];
    for pair in line.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let steps = (b[0] - a[0]).hypot(b[1] - a[1]).ceil().max(1.) as usize;
        for step in 1..=steps {
            let t = step as f64 / steps as f64;
            stations.push([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]);
        }
    }
    stations
}

/// Draw the lower channel through its limestone sink, and the two reaches that join Stillwater.
/// The water volumes and the rendered terrain jointly define their visible footprint.
pub(crate) fn outpost_water_ribbons(g: &TerrainGrid) -> [(&'static str, Geometry, i32); 3] {
    let village = content::channel();
    let lake = (lake::CENTRE.map(metres), lake::RADII.map(metres));
    [
        (
            "greyhaven-brook",
            village_drawn(),
            None,
            Some(&village),
            content::CURRENT,
        ),
        (
            "stillwater-inflow",
            content::inflow(),
            Some(lake),
            None,
            content::INFLOW_CURRENT,
        ),
        (
            "stillwater-outlet",
            content::outlet(),
            Some(lake),
            None,
            content::OUTLET_CURRENT,
        ),
    ]
    .map(|(name, points, joins, channel, current)| {
        let (width, surface) = if channel.is_some() {
            (content::HALF_WIDTH, content::SURFACE)
        } else {
            (content::UPPER_HALF_WIDTH, content::UPPER_SURFACE)
        };
        (
            name,
            water_ribbon(
                points,
                metres(width),
                metres(surface) + 0.012,
                g,
                joins,
                channel,
            ),
            current,
        )
    })
}

/// A terrain candidate's mill race (#1598, candidate 4) as drawn: the brook from the rim's
/// cascade to the mill's wheel at its own level. None in an ordinary build.
pub(crate) fn mill_race_ribbon(g: &TerrainGrid) -> Option<(&'static str, Geometry, i32)> {
    let race = content::mill_race()?;
    let channel = race.channel.as_ref()?;
    Some((
        "greyhaven-mill-race",
        water_ribbon(
            &channel.points,
            metres(channel.half_width),
            metres(race.surface) + 0.012,
            g,
            None,
            Some(channel),
        ),
        channel.current,
    ))
}

/// The fall from the rim outlet to the plunge pool.
pub(crate) fn cascade() -> Geometry {
    let profile = [
        [-48., metres(content::UPPER_SURFACE) + 0.012],
        [-46.4, 10.8],
        [-45.8, 4.8],
        [-44., 1.4],
        // Into the mill race where a terrain candidate has one, else the brook.
        content::mill_race().map_or(
            [
                metres(content::village()[0][0]),
                metres(content::SURFACE) + 0.012,
            ],
            |race| [metres(race.centre[0]), metres(race.surface) + 0.012],
        ),
    ];
    let mut fall = Geometry::default();
    for pair in profile.windows(2) {
        fall.face(&[
            [pair[0][0], pair[0][1], 23.45],
            [pair[0][0], pair[0][1], 24.55],
            [pair[1][0], pair[1][1], 24.55],
            [pair[1][0], pair[1][1], 23.45],
        ]);
    }
    fall
}

/// A stream surface vertex: position, texture coordinates in metres, tangent and the water's
/// per-vertex inputs ([`crate::water::stream_inputs`]).
type Vertex = ([f64; 3], [f64; 2], [f64; 4], [f64; 2]);

/// Distance in metres from a channel's centre to the wet edge in direction `normal`.
pub(crate) fn wet_edge(
    g: &TerrainGrid,
    [x, z]: [f64; 2],
    [nx, nz]: [f64; 2],
    reach: f64,
    level: f64,
) -> f64 {
    let wet = |d| surface(g, x + nx * d, z + nz * d) < level - 0.015;
    if wet(reach) {
        return reach;
    }
    let (mut inside, mut outside) = (0., reach);
    for _ in 0..7 {
        let middle = (inside + outside) / 2.;
        if wet(middle) {
            inside = middle;
        } else {
            outside = middle;
        }
    }
    inside
}

/// The part of convex polygon `corners` where `kept` holds, its new corners found by bisection
/// along the crossing edges with their attributes interpolated (Sutherland–Hodgman).
fn clip(corners: &[Vertex], kept: impl Fn([f64; 3]) -> bool) -> Vec<Vertex> {
    let lerp = |a: &Vertex, b: &Vertex, t: f64| -> Vertex {
        (
            std::array::from_fn(|k| a.0[k] + (b.0[k] - a.0[k]) * t),
            std::array::from_fn(|k| a.1[k] + (b.1[k] - a.1[k]) * t),
            std::array::from_fn(|k| a.2[k] + (b.2[k] - a.2[k]) * t),
            std::array::from_fn(|k| a.3[k] + (b.3[k] - a.3[k]) * t),
        )
    };
    let mut out = Vec::with_capacity(corners.len() + 2);
    let mut previous = &corners[corners.len() - 1];
    let mut was_kept = kept(previous.0);
    for next in corners {
        let is_kept = kept(next.0);
        if was_kept != is_kept {
            // `t` runs from the kept end towards the cut one.
            let (from, to) = if was_kept {
                (previous, next)
            } else {
                (next, previous)
            };
            let (mut inside, mut outside) = (0., 1.);
            for _ in 0..10 {
                let middle = (inside + outside) / 2.;
                if kept(lerp(from, to, middle).0) {
                    inside = middle;
                } else {
                    outside = middle;
                }
            }
            out.push(lerp(from, to, inside));
        }
        if is_kept {
            out.push(*next);
        }
        previous = next;
        was_kept = is_kept;
    }
    out
}

/// The water surface along `points` at the authoritative level, three vertices across, cut where
/// it meets the drawn ground and, for a stream joining a lake, at the lake's edge (`lake`: its
/// centre and radii in metres); the water material shows the bed through it by depth (#1342).
/// Presentation only; the authoritative water plane is unchanged.
fn water_ribbon(
    points: &[[i32; 2]],
    half_width: f64,
    level: f64,
    g: &TerrainGrid,
    lake: Option<([f64; 2], [f64; 2])>,
    village: Option<&WaterChannel>,
) -> Geometry {
    let line = water_course(points);
    let row = |i: usize| {
        let (before, after) = (line[i.saturating_sub(1)], line[(i + 1).min(line.len() - 1)]);
        let (dx, dz) = (after[0] - before[0], after[1] - before[1]);
        let length = dx.hypot(dz).max(1e-6);
        let (nx, nz) = (-dz / length, dx / length);
        let centre = line[i];
        let edge = |side: f64| {
            // Slightly uneven edges stay inside the authoritative water lane; world-space noise
            // keeps neighbouring rows joined.
            let width = if village.is_some() {
                half_width
            } else {
                half_width * (0.86 + 0.14 * noise(centre[0], centre[1], 1.7, 570. + side))
            };
            let distance = wet_edge(g, centre, [nx * side, nz * side], width, level);
            [
                centre[0] + nx * side * distance,
                level,
                centre[1] + nz * side * distance,
            ]
        };
        [edge(1.), [centre[0], level, centre[1]], edge(-1.)]
    };
    // Texture coordinates in metres for the water material's current (#1342): u the distance
    // downstream along the drawn course, v across it; tangents point downstream.
    let mut along = vec![0.; line.len()];
    for i in 1..line.len() {
        along[i] = along[i - 1] + (line[i][0] - line[i - 1][0]).hypot(line[i][1] - line[i - 1][1]);
    }
    let downstream = |i: usize| {
        let (before, after) = (line[i.saturating_sub(1)], line[(i + 1).min(line.len() - 1)]);
        let (dx, dz) = (after[0] - before[0], after[1] - before[1]);
        let length = dx.hypot(dz).max(1e-6);
        [dx / length, 0., dz / length, 1.]
    };
    // Where the stream runs into a lake, the lake's own surface is the water (#1342): two water
    // surfaces over one bed would show as a band.
    let kept = |p: [f64; 3]| {
        lake.is_none_or(|(c, r)| ((p[0] - c[0]) / r[0]).hypot((p[2] - c[1]) / r[1]) >= 1.)
            && village.is_none_or(|channel| {
                channel.contains((p[0] * 100.).round() as i32, (p[2] * 100.).round() as i32)
                    && surface(g, p[0], p[2]) < level - 0.015
            })
    };
    // The water's local inputs per station (#1530): its depth over the drawn bed on the centre
    // line, and how far up from a lake it lies (slack water where it widens into the lake).
    let inputs = |i: usize, across: f64| {
        let [x, z] = line[i];
        let depth = level - surface(g, x, z);
        let mouth = lake.map_or(1., |(c, r)| {
            let reach = ((x - c[0]) / r[0]).hypot((z - c[1]) / r[1]) - 1.;
            reach * r[0].min(r[1]) / 8.
        });
        crate::water::stream_inputs(across, depth, mouth)
    };
    let mut channel = Geometry::default();
    for i in 0..line.len() - 1 {
        let (near, far) = (row(i), row(i + 1));
        for (a, b) in [(0, 1), (1, 2)] {
            let corners = [near[a], far[a], far[b], near[b]].into_iter().zip([
                (i, a),
                (i + 1, a),
                (i + 1, b),
                (i, b),
            ]);
            let corners: Vec<Vertex> = corners
                .map(|(corner, (station, side))| {
                    let tangent = downstream(station);
                    let centre = line[station];
                    // Across: the offset from the centre line, perpendicular to downstream.
                    let across = (corner[0] - centre[0]) * -tangent[2]
                        + (corner[2] - centre[1]) * tangent[0];
                    let bank = if side == 1 { 0. } else { 1. };
                    (
                        corner,
                        [along[station], across],
                        tangent,
                        inputs(station, bank),
                    )
                })
                .collect();
            let clipped = clip(&corners, kept);
            if clipped.len() >= 3 {
                channel.face(&clipped.iter().map(|v| v.0).collect::<Vec<_>>());
                channel.uv.extend(clipped.iter().map(|v| v.1));
                channel.tangents.extend(clipped.iter().map(|v| v.2));
                channel.water.extend(clipped.iter().map(|v| v.3));
            }
        }
    }
    // A flat surface: the material's ripples are its only relief.
    channel.n.fill([0., 1., 0.]);
    channel
}

/// How far (metres) above a torrent's step its water starts to fall, how far below it it lands,
/// and how far white water runs on below that (#2102).
const LIP_METRES: f64 = 0.7;
const FALL_METRES: f64 = 1.6;
const PLUNGE_METRES: f64 = 2.5;
/// A torrent's stations: every quarter metre over a fall, every metre elsewhere.
const FALL_STATION_METRES: f64 = 0.25;
const STATIONS_PER_METRE: usize = 4;
/// How far past its wet edge a torrent's surface runs on under the bank (#2102), so the drawn
/// ground cuts it where the two meet (the renderer's depth test) instead of the mesh's own edge,
/// and the shore follows the ground's contour, its depth fading the water out.
const UNDER_BANK_METRES: f64 = 1.2;

/// How far past the wet edge `wet` (metres from `centre` along `normal`) the water may run on
/// under the bank at `level`: as far as the drawn ground stays above it, up to
/// [`UNDER_BANK_METRES`], so it never shows beyond a bank where the ground falls again.
fn under_bank(g: &TerrainGrid, [x, z]: [f64; 2], [nx, nz]: [f64; 2], wet: f64, level: f64) -> f64 {
    let mut reach = 0.;
    while reach < UNDER_BANK_METRES {
        let next = reach + 0.2;
        let d = wet + next;
        if surface(g, x + nx * d, z + nz * d) < level - 0.015 {
            break;
        }
        reach = next;
    }
    reach
}

/// A torrent's water (#2102): one surface down every reach, level along each reach at its
/// authoritative surface and falling over each step between two reaches as a sloped chute from
/// [`LIP_METRES`] above the step to [`FALL_METRES`] below it, white with foam and fast over the
/// fall and the plunge below it. Three vertices across, its edges where the water meets the
/// drawn ground as on a level reach. Presentation only: the water volumes stay the reaches'.
fn torrent_ribbon(
    river: &mmorpg_greyhaven::greyhaven_vale::design::River,
    g: &TerrainGrid,
) -> Geometry {
    // Stations every metre down the reaches: position, level, foam, current.
    let mut line: Vec<[f64; 2]> = Vec::new();
    let mut levels: Vec<f64> = Vec::new();
    let mut white: Vec<f64> = Vec::new();
    let surfaces: Vec<f64> = river
        .reaches
        .iter()
        .map(|reach| metres(reach.surface) + 0.012)
        .collect();
    for (index, reach) in river.reaches.iter().enumerate() {
        let course: Vec<[f64; 2]> = reach.points.iter().map(|point| point.map(metres)).collect();
        let reach_length: f64 = course
            .windows(2)
            .map(|pair| (pair[1][0] - pair[0][0]).hypot(pair[1][1] - pair[0][1]))
            .sum();
        // Stations every metre, and every quarter metre over a fall and its plunge, so the
        // chute bends smoothly instead of in facets (#2102).
        let mut stations = Vec::new();
        let mut run = 0.;
        for pair in course.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            let span = (b[0] - a[0]).hypot(b[1] - a[1]);
            let steps = (span / FALL_STATION_METRES).ceil().max(1.) as usize;
            for step in 0..steps {
                let t = step as f64 / steps as f64;
                let s = run + span * t;
                let falling =
                    reach_length - s < LIP_METRES + 0.5 || s < FALL_METRES + PLUNGE_METRES + 0.5;
                if falling || step % STATIONS_PER_METRE == 0 {
                    stations.push([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]);
                }
            }
            run += span;
        }
        if index + 1 == river.reaches.len()
            && let Some(last) = course.last()
        {
            stations.push(*last);
        }
        let mut along = vec![0.];
        for pair in stations.windows(2) {
            let last = along[along.len() - 1];
            along.push(last + (pair[1][0] - pair[0][0]).hypot(pair[1][1] - pair[0][1]));
        }
        let length = along.last().copied().unwrap_or(0.);
        let level = surfaces[index];
        // The fall into the next reach starts above its step; the fall from the previous one ends
        // below it; each takes at most half the reach.
        let next = surfaces
            .get(index + 1)
            .copied()
            .filter(|next| *next < level);
        let previous = index
            .checked_sub(1)
            .map(|before| surfaces[before])
            .filter(|before| *before > level);
        let lip = LIP_METRES.min(length / 2.);
        let fall = FALL_METRES.min(length / 2.);
        for (station, &s) in stations.iter().zip(&along) {
            let to_end = length - s;
            // The chute's profile eases over the lip and into the plunge pool (smoothstep over
            // the whole fall), so its surface has no crease at either end.
            let eased = |t: f64| t * t * (3. - 2. * t);
            let (y, foam) = match (next, previous) {
                (Some(below), _) if to_end < lip => {
                    let t = (lip - to_end) / (lip + FALL_METRES);
                    (level - (level - below) * eased(t), 1.)
                }
                (_, Some(above)) if s < fall => {
                    let t = (LIP_METRES + s) / (LIP_METRES + fall);
                    (above - (above - level) * eased(t), 1.)
                }
                (_, Some(_)) if s < fall + PLUNGE_METRES => {
                    (level, 1. - (s - fall) / PLUNGE_METRES)
                }
                _ => (level, 0.),
            };
            line.push(*station);
            levels.push(y);
            white.push(foam);
        }
    }
    let half_width = metres(river.half_width);
    let mut channel = Geometry::default();
    if line.len() < 2 {
        return channel;
    }
    let direction = |i: usize| {
        let (before, after) = (line[i.saturating_sub(1)], line[(i + 1).min(line.len() - 1)]);
        let (dx, dz) = (after[0] - before[0], after[1] - before[1]);
        let length = dx.hypot(dz).max(1e-6);
        [dx / length, dz / length, length]
    };
    let row = |i: usize| {
        let [dx, dz, _] = direction(i);
        let (nx, nz) = (-dz, dx);
        let centre = line[i];
        let level = levels[i];
        let edge = |side: f64| {
            let width = half_width * (0.86 + 0.14 * noise(centre[0], centre[1], 1.7, 570. + side));
            let normal = [nx * side, nz * side];
            let wet = wet_edge(g, centre, normal, width, level);
            let distance = wet + under_bank(g, centre, normal, wet, level);
            [
                centre[0] + nx * side * distance,
                level,
                centre[1] + nz * side * distance,
            ]
        };
        [edge(1.), [centre[0], level, centre[1]], edge(-1.)]
    };
    let mut along = vec![0.; line.len()];
    for i in 1..line.len() {
        along[i] = along[i - 1] + (line[i][0] - line[i - 1][0]).hypot(line[i][1] - line[i - 1][1]);
    }
    let inputs = |i: usize, across: f64| {
        let [x, z] = line[i];
        let depth = levels[i] - surface(g, x, z);
        let [current, foam] = crate::water::stream_inputs(across, depth, 1.);
        [
            current + white[i] * (1.9 - current).max(0.),
            foam + white[i] * (1. - foam),
        ]
    };
    // The surface's normal leans downstream by its slope.
    let normal = |i: usize| {
        let [dx, dz, _] = direction(i);
        let (before, after) = (i.saturating_sub(1), (i + 1).min(line.len() - 1));
        let run = (along[after] - along[before]).max(1e-6);
        let slope = (levels[before] - levels[after]) / run;
        let length = (1. + slope * slope).sqrt();
        [dx * slope / length, 1. / length, dz * slope / length]
    };
    let mut normals = Vec::new();
    for i in 0..line.len() - 1 {
        let (near, far) = (row(i), row(i + 1));
        for (a, b) in [(0, 1), (1, 2)] {
            let corners = [
                (near[a], i, a),
                (far[a], i + 1, a),
                (far[b], i + 1, b),
                (near[b], i, b),
            ];
            let points: Vec<[f64; 3]> = corners.iter().map(|corner| corner.0).collect();
            channel.face(&points);
            for (corner, station, side) in corners {
                let [dx, dz, _] = direction(station);
                let centre = line[station];
                let across = (corner[0] - centre[0]) * -dz + (corner[2] - centre[1]) * dx;
                channel.uv.push([along[station], across]);
                channel.tangents.push([dx, 0., dz, 1.]);
                channel
                    .water
                    .push(inputs(station, if side == 1 { 0. } else { 1. }));
                normals.push(normal(station));
            }
        }
    }
    channel.n = normals;
    channel
}

/// A terrain zone's designed rivers (#816, #2082), each reach at its own surface, from the
/// zone's own land: one draw a river, however many reaches a torrent has (#2096), a torrent's
/// steps drawn as falls (#2102).
fn designed_rivers(land: &mmorpg_greyhaven::land::Land, g: &TerrainGrid, water: &mut Vec<Draw>) {
    for river in &land.design.rivers {
        if river.torrent {
            water.push(stream_draw(
                &format!("river-{}", river.name.to_lowercase().replace(' ', "-")),
                torrent_ribbon(river, g),
                mmorpg_greyhaven::greyhaven_vale::design::RIVER_CURRENT,
            ));
            continue;
        }
        let mut ribbon = Geometry::default();
        for reach in &river.reaches {
            append(
                &mut ribbon,
                water_ribbon(
                    &reach.points,
                    metres(river.half_width),
                    metres(reach.surface) + 0.012,
                    g,
                    None,
                    None,
                ),
            );
        }
        water.push(stream_draw(
            &format!("river-{}", river.name.to_lowercase().replace(' ', "-")),
            ribbon,
            mmorpg_greyhaven::greyhaven_vale::design::RIVER_CURRENT,
        ));
    }
}

/// `part`'s vertices and triangles added to `out`, with the water surface's attributes.
fn append(out: &mut Geometry, part: Geometry) {
    let base = u32::try_from(out.p.len()).unwrap_or(u32::MAX);
    out.p.extend(part.p);
    out.n.extend(part.n);
    out.uv.extend(part.uv);
    out.tangents.extend(part.tangents);
    out.water.extend(part.water);
    out.indices
        .extend(part.indices.into_iter().map(|index| base + index));
}

/// Greyhaven's brook, waterfall, rivers and their dressing; elsewhere a terrain zone's designed
/// rivers alone.
pub(crate) fn build(
    b: &mut Batcher,
    s: &Scenery,
    g: &TerrainGrid,
    water: &mut Vec<Draw>,
    animated: &mut Vec<Animated>,
) -> Vec<Group> {
    if !s.greyhaven() {
        if let Some(land) = s.terrain_land() {
            designed_rivers(land, g, water);
        }
        return vec![];
    }
    let mut banks = Geometry::default();
    let mut shingle = Geometry::default();
    let half_width = metres(content::UPPER_HALF_WIDTH);
    for points in [content::inflow(), content::outlet()] {
        for i in 0..points.len() - 1 {
            let a = points[i].map(metres);
            let z = points[i + 1].map(metres);
            let left = offset(points, i, half_width);
            let right = offset(points, i + 1, half_width);
            let length = (z[0] - a[0]).hypot(z[1] - a[1]);
            let steps = (length / 2.).ceil() as usize;
            for step in 0..steps {
                let t0 = step as f64 / steps as f64;
                let t1 = (step + 1) as f64 / steps as f64;
                let p = |t: f64, side: f64, edge: f64| {
                    let x = a[0] + (z[0] - a[0]) * t;
                    let v = a[1] + (z[1] - a[1]) * t;
                    let nx = (left[0] + (right[0] - left[0]) * t) / half_width;
                    let nz = (left[1] + (right[1] - left[1]) * t) / half_width;
                    // Slightly uneven edges stay inside the authoritative water lane.
                    // World-space noise keeps adjoining segments joined at their endpoints.
                    let width = half_width * (0.86 + 0.14 * noise(x, v, 1.7, 570. + side))
                        + edge * (0.65 + 1.25 * noise(x, v, 4., 571.));
                    let x = x + nx * side * width;
                    let v = v + nz * side * width;
                    [x, surface(g, x, v) + 0.085, v]
                };
                for side in [-1., 1.] {
                    for [inner, outer] in [[0., 0.45], [0.45, 1.]] {
                        let q = [
                            p(t0, side, inner),
                            p(t1, side, inner),
                            p(t1, side, outer),
                            p(t0, side, outer),
                        ];
                        let weight = |edge: f64| (1. - edge) / f64::from(ground::OVERLAY_ALPHA);
                        let alpha = [weight(inner), weight(inner), weight(outer), weight(outer)];
                        if side > 0. {
                            banks.face(&[q[3], q[2], q[1], q[0]]);
                            banks.alpha.extend(alpha.into_iter().rev());
                        } else {
                            banks.face(&q);
                            banks.alpha.extend(alpha);
                        }
                    }
                }
            }
        }
    }
    water.extend(
        outpost_water_ribbons(g)
            .into_iter()
            .chain(mill_race_ribbon(g))
            .map(|(name, geometry, current)| stream_draw(name, geometry, current)),
    );
    let level = metres(content::SURFACE) + 0.012;
    water.push(draw("greyhaven-waterfall", cascade(), 0x9fb8af, 0.56));
    if let Some(land) = s.terrain_land() {
        designed_rivers(land, g, water);
    }
    // White strands move down the actual cliff face, with a small plunge-pool foam ring.
    for i in 0..7 {
        let mut strand = Geometry::default();
        strand.add(&box_shape(), at(0., 0., 0., 0.028, 0.35, 0.025));
        animated.push(Animated {
            draws: vec![draw(&format!("fall-strand-{i}"), strand, 0xcce8df, 0.8)],
            motion: Motion::Flow {
                start: [
                    -47.95,
                    metres(content::UPPER_SURFACE) + 0.02,
                    23.55 + i as f64 * 0.15,
                ],
                end: [-42.4, 0.02, 23.55 + i as f64 * 0.15],
                period: 1.5,
                phase: i as f64 / 7.,
            },
        });
    }
    // Aerated water belongs at disturbances, not along every quiet stretch. The cascade falls
    // into the mill race where there is one (#1598, Greyhaven ground 4), at its own level, and
    // its foam starts half a metre down the race, off the raised Wolfrun ford beside the fall.
    let (plunge, [plunge_start, plunge_end]) =
        content::mill_race().map_or((level, [[-41.9, 23.85], [-40.5, 22.5]]), |race| {
            (
                metres(race.surface) + 0.012,
                [[-41.5, 23.45], [-40.1, 22.1]],
            )
        });
    // The wheel's foam lies in the brook below it: with a mill race the brook begins half a
    // metre further down, where the race falls into it.
    let mill_x = if content::mill_race().is_some() {
        [-32.1, -30.6]
    } else {
        [-32.7, -31.2]
    };
    for (name, start, end, speed) in [
        (
            "plunge",
            [plunge_start[0], plunge + 0.006, plunge_start[1]],
            [plunge_end[0], plunge + 0.006, plunge_end[1]],
            0.9,
        ),
        (
            "mill",
            [mill_x[0], level + 0.006, 20.],
            [mill_x[1], level + 0.006, 20.],
            0.65,
        ),
        (
            "riffle",
            [-12.2, level + 0.006, 31.7],
            [-10.1, level + 0.006, 32.],
            0.75,
        ),
    ] {
        let dx = end[0] - start[0];
        let dz = end[2] - start[2];
        let length = dx.hypot(dz);
        for trail in 0..3 {
            let mut foam = Geometry::default();
            for segment in 0..12 {
                if (segment + trail) % 4 == 0 {
                    continue;
                }
                let point = |j: usize, edge: f64| {
                    let across = (j as f64 / 12. - 0.5) * 0.9;
                    let along = across * across * 0.7 + edge * 0.014;
                    [
                        (-dz * across + dx * along) / length,
                        0.,
                        (dx * across + dz * along) / length,
                    ]
                };
                foam.face(&[
                    point(segment, -1.),
                    point(segment + 1, -1.),
                    point(segment + 1, 1.),
                    point(segment, 1.),
                ]);
            }
            // Each disturbance at its own water's level: the start's, less its 6 mm lift.
            if wet_flow(g, &foam, start, end, start[1] - 0.006) {
                animated.push(Animated {
                    draws: vec![draw(
                        &format!("brook-{name}-foam-{trail}"),
                        foam,
                        0xc6d3bd,
                        0.38,
                    )],
                    motion: Motion::Flow {
                        start,
                        end,
                        period: length / speed,
                        phase: trail as f64 / 3.,
                    },
                });
            }
        }
    }
    // The settlement glTF supplies the textured crossing; retain this complete bridge
    // until that art is ready. Water, banks and culverts remain independent.
    let previous_fallback = b.fallback;
    b.fallback = Some(Kit::Outpost);
    // Deck and approach wedges follow the real bridge bodies; rails leave the same clear lane.
    for i in 0..40 {
        b.global("brook-deck", if i % 3 == 0 { 0x806040 } else { 0x9a7650 })
            .add(
                &box_shape(),
                at(0., 0.065, 30. + i as f64 * 0.1, 1.5, 0.055, 0.046),
            );
    }
    for (z, turn) in [(29., 0.), (35., std::f64::consts::PI)] {
        let shape = crate::geometry::wedge();
        b.global("brook-approach", 0x806040).add(
            &shape,
            crate::geometry::compose(&[
                crate::geometry::translate(0., 0., z),
                crate::geometry::ry(turn),
                crate::geometry::scale(1.5, 0.12, 1.),
            ]),
        );
    }
    for x in [-1.8, 1.8] {
        for z in [30., 31., 32., 33., 34.] {
            b.global("brook-posts", 0x6e4d30)
                .add(&box_shape(), at(x, 0.49, z, 0.08, 0.71, 0.08));
        }
        for y in [0.5, 1.05] {
            b.global("brook-rails", 0x896644)
                .add(&box_shape(), at(x, y, 32., 0.07, 0.06, 2.3));
        }
    }
    for z in [30., 31., 32., 33., 34.] {
        b.global("brook-crossbearers", 0x6e4d30)
            .add(&box_shape(), at(0., -0.12, z, 1.95, 0.10, 0.12));
    }
    b.fallback = previous_fallback;
    culvert(b);
    // The dark behind the sink's opening, where the brook goes underground under the limestone
    // rocks of `crate::river`.
    let course = village_drawn();
    let end = course[course.len() - 1].map(metres);
    b.global("brook-sink-void", 0x05060a).add(
        &box_shape(),
        at(
            end[0],
            surface(g, end[0], end[1]) + 0.45,
            end[1] + 0.9,
            1.6,
            0.55,
            0.3,
        ),
    );
    // Low, partly buried talus gathers at the western cliff foot. Decorative chips
    // remain below an ankle; supported ledges and walking collision stay authoritative.
    for row in 0..22 {
        for column in 0..8 {
            let seed = (row * 8 + column) as f64;
            let x = -49. + column as f64 * 1.8 + noise(seed, 0., 0.7, 51401.) * 1.1;
            let z = 16. + row as f64 * 2. + noise(seed, 1., 0.7, 51402.) * 1.2;
            if noise(x, z, 4., 51403.) < 0.51
                || s.road_distance([(x * 100.) as i32, (z * 100.) as i32]) < 250
            {
                continue;
            }
            let y = surface(g, x, z);
            if [[0.4, 0.], [-0.4, 0.], [0., 0.4], [0., -0.4]]
                .iter()
                .any(|[dx, dz]| (surface(g, x + dx, z + dz) - y).abs() > 0.12)
            {
                continue;
            }
            let r = 0.12 + 0.26 * noise(seed, 2., 0.7, 51404.);
            let mut chip = blob(0, true, 0.2, seed + 51400.);
            let color = rgb(mix(0x706c60, 0x99917e, noise(x, z, 1., 51405.))).map(f64::from);
            chip.colors = vec![color; chip.p.len()];
            shingle.add(&chip, at(x, y - 0.025, z, r, 0.045 + r * 0.08, r * 0.7));
        }
    }
    // Discrete colonies leave the gravel bars and the approaches in view.
    for (x, z) in [
        (-41., 24.9),
        (-27., 26.),
        (-19., 25.6),
        (-9., 34.8),
        (-2.5, 42.8),
        (-9.2, 55.8),
        (-4.2, 70.7),
    ] {
        reeds(b, g, x, z);
    }
    stillwater_reeds(b, g);
    banks.colors = banks
        .p
        .iter()
        .map(|[x, _, z]| rgb(mix(0x635d40, 0x8c805d, noise(*x, *z, 5., 573.))).map(f64::from))
        .collect();
    ground::project_top(&mut banks, Layer::Mud);
    let mut bank = draw("brook-wet-banks", banks, 0xffffff, 1.);
    bank.material.ground = Some(Ground::near(Layer::Mud, true));
    bank.material.opacity = ground::OVERLAY_ALPHA;
    ground::project_rock(&mut shingle);
    let mut stones = draw("brook-bank-shingle", shingle, 0xffffff, 1.);
    stones.material.ground = Some(Ground::near(Layer::Rock, false));
    vec![Group {
        draws: vec![bank, stones],
        cull: Cull::Always,
        instanced: false,
        fallback: None,
        min: [-73., -136.],
        max: [117., 99.],
    }]
}

/// The south palisade's culvert over the brook: its post and lintel stones, drawn at their
/// placements. They are the culvert's final art, which it collides as (#683): with the
/// batcher's `drawn` set, each stone is recorded as a drawn part of its collider.
pub(crate) fn culvert(b: &mut Batcher) {
    for c in content::placements()
        .iter()
        .filter(|c| (content::CULVERT_POST..=content::CULVERT_TOP).contains(&c.id))
    {
        // Where a terrain candidate moves it (#1598), as the zone's collider.
        let by = mmorpg_greyhaven::greyhaven_vale::world_changes::moved(c.id).unwrap_or([0; 3]);
        let p = [0, 1, 2].map(|axis| metres(c.position[axis] + by[axis]));
        let h = c.half_extents.map(metres);
        let shape = box_shape();
        let a = at(p[0], p[1], p[2], h[0], h[1], h[2]);
        b.global("brook-drain-stone", 0x77796c).add(&shape, a);
        if let Some(drawn) = b.drawn.as_mut() {
            drawn.push(crate::props::DrawnPart {
                collider: c.id,
                kind: mmorpg_scenery::PropKind::Cliff,
                points: shape
                    .p
                    .iter()
                    .map(|&v| crate::geometry::point(a, v))
                    .collect(),
            });
        }
    }
}

/// A short straight current animation must not sweep foam or glints over dry banks.
fn wet_flow(g: &TerrainGrid, shape: &Geometry, start: [f64; 3], end: [f64; 3], level: f64) -> bool {
    (0..=16).all(|step| {
        let t = f64::from(step) / 16.;
        shape.p.iter().all(|p| {
            let x = start[0] + (end[0] - start[0]) * t + p[0];
            let z = start[2] + (end[2] - start[2]) * t + p[2];
            surface(g, x, z) < level - 0.02
        })
    })
}

/// One clump of reeds: its leaves and three stems with seed heads.
fn reeds(b: &mut Batcher, g: &TerrainGrid, x: f64, z: f64) {
    reed_clump(b, g, x, z);
    for j in 0..3 {
        let y = surface(g, x + j as f64 * 0.12, z);
        b.global("brook-reeds", 0x84965c).add(
            &frustum(5, 0.25, true, true, 0.),
            at(
                x + j as f64 * 0.12,
                y,
                z,
                0.018,
                0.45 + j as f64 * 0.12,
                0.018,
            ),
        );
        b.global("brook-reed-seed-heads", 0x695235).add(
            &frustum(6, 0.65, true, true, 0.),
            at(
                x + j as f64 * 0.12,
                y + 0.45 + j as f64 * 0.12,
                z,
                0.025,
                0.15,
                0.025,
            ),
        );
    }
}

/// Where Stillwater's few reed beds grow (#1343), as angles (degrees) round its ellipse: by the
/// inflow's mouth, by the outlet's and in the northern shallows between two talus banks.
const STILLWATER_REED_BEDS: [f64; 3] = [-165., 36., -128.];

/// Stillwater's reeds: a handful of clumps in each of a few beds, rooted in its ankle-deep
/// margin, so the shore keeps its open views across the water.
fn stillwater_reeds(b: &mut Batcher, g: &TerrainGrid) {
    let lake = mmorpg_greyhaven::greyhaven_vale::stillwater_lake();
    let [cx, cz] = lake.centre.map(metres);
    let [rx, rz] = lake.radii.map(metres);
    let level = metres(lake.surface);
    for degrees in STILLWATER_REED_BEDS {
        let angle = degrees.to_radians();
        let (bx, bz) = (cx + angle.cos() * rx * 0.96, cz + angle.sin() * rz * 0.96);
        for clump in 0..7 {
            let seed = degrees + f64::from(clump) * 13.7;
            let (x, z) = (
                bx + (noise(seed, 1., 0.7, 51420.) - 0.5) * 5.,
                bz + (noise(seed, 2., 0.7, 51421.) - 0.5) * 5.,
            );
            let depth = level - surface(g, x, z);
            let inside = lake.contains((x * 100.).round() as i32, (z * 100.).round() as i32);
            if inside && (0.02..0.45).contains(&depth) {
                reeds(b, g, x, z);
            }
        }
    }
}

/// Folded, arching reed leaves rooted on the same ground as their stems.
fn reed_clump(b: &mut Batcher, g: &TerrainGrid, x: f64, z: f64) {
    use std::f64::consts::{PI, TAU};
    let y = surface(g, x, z) - 0.025;
    for leaf in 0..9 {
        let angle = leaf as f64 * TAU / 9. + noise(x, z, 2., 817.) * TAU;
        let (dx, dz) = (angle.sin(), angle.cos());
        let height = 0.45 + 0.4 * noise(leaf as f64, x, 0.7, 818.);
        let point = |step: usize, side: f64| {
            let t = step as f64 / 5.;
            let spread = (0.28 + height * 0.3) * t * t;
            let width = 0.045 * (PI * t).sin().max(0.).sqrt() * side;
            let fold = 0.018 * (PI * t).sin() * (1. - side.abs());
            [
                x + dx * spread - dz * width,
                y + height * (t * PI * 0.78).sin() + fold,
                z + dz * spread + dx * width,
            ]
        };
        let shape = b.global(
            "brook-reed-leaves",
            if leaf % 3 == 0 { 0x7f9050 } else { 0x596e39 },
        );
        for step in 0..5 {
            for side in [-1., 1.] {
                let q = [
                    point(step, side),
                    point(step + 1, side),
                    point(step + 1, 0.),
                    point(step, 0.),
                ];
                shape.face(&q);
                shape.face(&[q[3], q[2], q[1], q[0]]);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn currents_stay_in_water_and_foam_is_local_to_disturbances() {
        mmorpg_greyhaven::install();
        let scenery = mmorpg_scenery::greyhaven_vale_scenery();
        let grid = scenery.terrain_grid(crate::TERRAIN_STEP_UNITS);
        let mut animated = vec![];
        build(
            &mut Batcher::default(),
            &scenery,
            &grid,
            &mut vec![],
            &mut animated,
        );
        for disturbance in ["brook-plunge-foam", "brook-mill-foam", "brook-riffle-foam"] {
            assert!(
                animated.iter().any(|part| part
                    .draws
                    .iter()
                    .any(|draw| draw.id.starts_with(disturbance))),
                "missing {disturbance}"
            );
        }
        for part in &animated {
            if !part.draws.iter().any(|draw| draw.id.contains("-foam-")) {
                continue;
            }
            let Motion::Flow { period, .. } = part.motion else {
                panic!("current must flow")
            };
            for step in 0..20 {
                let transform = crate::motion(part.motion, f64::from(step) * period / 20., true);
                for draw in &part.draws {
                    assert!(
                        draw.geometry.n.iter().all(|n| n[1] > 0.99),
                        "{} faces away from the water surface",
                        draw.id
                    );
                    for p in &draw.geometry.p {
                        let p = crate::geometry::point(transform, *p);
                        assert!(
                            p[1] - surface(&grid, p[0], p[2]) > 0.015,
                            "{} crossed a dry bank at {p:?}",
                            draw.id
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn the_drawn_water_rounds_the_authored_corners() {
        for points in [content::village(), content::inflow(), content::outlet()] {
            let line = water_course(points);
            assert_eq!(line[0], points[0].map(metres));
            assert_eq!(line[line.len() - 1], points[points.len() - 1].map(metres));
            for run in line.windows(3) {
                let (ax, az) = (run[1][0] - run[0][0], run[1][1] - run[0][1]);
                let (bx, bz) = (run[2][0] - run[1][0], run[2][1] - run[1][1]);
                let turn = (ax * bz - az * bx).atan2(ax * bx + az * bz).abs();
                assert!(
                    turn < 40_f64.to_radians(),
                    "a {turn} rad corner at {:?}",
                    run[1]
                );
            }
        }
    }

    #[test]
    fn upper_water_clears_the_terrain_to_the_lake() {
        mmorpg_greyhaven::install();
        let scenery = mmorpg_scenery::greyhaven_vale_scenery();
        let grid = scenery.terrain_grid(crate::TERRAIN_STEP_UNITS);
        // Within half a metre of the centre line: Greyhaven ground 4 (#1598) shapes the banks to
        // rise out of the water toward its edge (1.3 m; on the outlet, levees whose crest stands
        // just above the surface), so the bed meets the surface there instead of lying under it
        // to the volume's full width.
        for (points, water_surface, width) in [
            (content::inflow(), content::UPPER_SURFACE, 0.5),
            (content::outlet(), content::UPPER_SURFACE, 0.5),
        ] {
            let water = metres(water_surface);
            for pair in points.windows(2) {
                let (a, b) = (pair[0].map(metres), pair[1].map(metres));
                let length = (b[0] - a[0]).hypot(b[1] - a[1]);
                let side = [-(b[1] - a[1]) / length, (b[0] - a[0]) / length];
                for step in 0..=20 {
                    let t = f64::from(step) / 20.;
                    for offset in [-width, 0., width] {
                        let x = a[0] + (b[0] - a[0]) * t + side[0] * offset;
                        let z = a[1] + (b[1] - a[1]) * t + side[1] * offset;
                        let bed = surface(&grid, x, z);
                        assert!(
                            bed < water - 0.02,
                            "water intersects terrain at {x:.2},{z:.2}: bed {bed:.3}, water {water}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn village_water_covers_the_course_and_meets_its_actual_banks() {
        mmorpg_greyhaven::install();
        let scenery = mmorpg_scenery::greyhaven_vale_scenery();
        let grid = scenery.terrain_grid(crate::TERRAIN_STEP_UNITS);
        let channel = content::channel();
        let [(_, ribbon, _), ..] = outpost_water_ribbons(&grid);
        let level = metres(content::SURFACE) + 0.012;
        let dry: Vec<_> = water_course(village_drawn())
            .into_iter()
            .filter(|&[x, z]| surface(&grid, x, z) >= level - 0.015)
            .collect();
        assert!(dry.is_empty(), "dry parts of the village course: {dry:?}");
        for &[x, y, z] in &ribbon.p {
            assert!(channel.contains((x * 100.).round() as i32, (z * 100.).round() as i32));
            assert!(
                surface(&grid, x, z) <= y - 0.014,
                "water on a bank at {x:.2},{z:.2}"
            );
        }
    }
}
