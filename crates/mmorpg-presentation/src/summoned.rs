//! Summoned terrain (#293): the replicated Ice Walls and Earth Pillars of the shared world, as
//! the `greyhaven-workings` kit's crystals, pillar and clods ([`crate::units::workings`]).
//! The zone owns position, health and lifetime; this module only draws what the latest
//! projection names. An Ice Wall grows out of the ground crystal by crystal from its middle and
//! bursts into splinters; an Earth Pillar breaks up through the ground with what it threw aside
//! and falls back into clods. Both crack as they are worn down, and both fill the box the zone
//! blocks with.
use crate::geometry::{V, metres};
use crate::units::kit::{Frame, child, qa, qm};
use crate::units::workings::{self, Entry, Pieces};
use mmorpg_core::{SummonedTerrainKind, SummonedView};
use std::{collections::BTreeMap, f64::consts::PI};

/// How long a new obstacle takes to rise (seconds); a cold first frame is already up.
const RISE_SECONDS: f64 = 0.4;
/// How long a gone obstacle's pieces remain (seconds).
const CRUMBLE_SECONDS: f64 = 1.1;
/// How much of that they fade over.
const FADE_SECONDS: f64 = 0.35;
/// The fall of what breaks off (m/s²).
const GRAVITY: f64 = 9.81;

/// One of a wall's crystals: its shape, whether it is turned round, the health percent at which
/// it cracks, its width and height against the kit's and how far it leans (radians).
struct Crystal {
    shape: usize,
    turned: bool,
    cracks_at: u8,
    wide: f64,
    high: f64,
    lean: f64,
}
const fn grown(shape: usize, turned: bool, cracks_at: u8, form: [f64; 3]) -> Crystal {
    let [wide, high, lean] = form;
    Crystal {
        shape,
        turned,
        cracks_at,
        wide,
        high,
        lean,
    }
}
/// A wall's crystals side by side along its length, no two alike.
const CRYSTALS: [Crystal; 8] = [
    grown(0, false, 80, [1.10, 0.93, 0.030]),
    grown(2, true, 45, [0.80, 1.00, -0.012]),
    grown(1, false, 65, [1.30, 1.02, 0.018]),
    grown(3, true, 90, [0.72, 1.00, -0.035]),
    grown(0, true, 55, [1.18, 1.00, 0.010]),
    grown(2, false, 85, [0.86, 0.90, 0.034]),
    grown(3, false, 35, [1.26, 1.08, -0.014]),
    grown(1, true, 70, [0.90, 0.98, -0.030]),
];
/// The kit's crystals, sound and cracked: 0.6 m wide and 3 m high.
const ICE: [[Entry; 2]; 4] = [
    [workings::ICE_A, workings::ICE_A_CRACKED],
    [workings::ICE_B, workings::ICE_B_CRACKED],
    [workings::ICE_C, workings::ICE_C_CRACKED],
    [workings::ICE_D, workings::ICE_D_CRACKED],
];
const SHARDS: [Entry; 3] = [
    workings::ICE_SHARD_A,
    workings::ICE_SHARD_B,
    workings::ICE_SHARD_C,
];
const CLODS: [Entry; 3] = [
    workings::EARTH_CLOD_A,
    workings::EARTH_CLOD_B,
    workings::EARTH_CLOD_C,
];
/// How deep the crystals and the pillar start under the ground (metres).
const CRYSTAL_RISE: f64 = 3.05;
const PILLAR_RISE: f64 = 3.65;

#[derive(Clone, Copy)]
struct Seen {
    view: SummonedView,
    /// The rendered centre (metres).
    at: V,
    risen: f64,
    gone: Option<f64>,
}

impl Seen {
    /// The obstacle's foot, turned to its facing.
    fn foot(&self) -> Frame {
        let half = metres(self.view.kind.half_extents()[1]);
        Frame {
            p: [self.at[0], self.at[1] - half, self.at[2]],
            q: qa(
                1,
                f64::from(self.view.facing) / 65_536.0 * std::f64::consts::TAU,
            ),
        }
    }
}

/// A number in [0, 1) that stays the same for the same `seed` and `salt`.
fn scatter(seed: u32, salt: u32) -> f64 {
    let v = (f64::from(seed) * 12.9898 + f64::from(salt) * 78.233).sin() * 43_758.545_3;
    v - v.floor()
}

/// 0 to 1 fast and then slower.
fn eased(t: f64) -> f64 {
    let left = 1. - t.clamp(0., 1.);
    1. - left * left * left
}

/// One client-local presenter of summoned terrain.
#[derive(Default)]
pub struct Summoned {
    seen: BTreeMap<u32, Seen>,
    initialized: bool,
}

impl Summoned {
    /// Draws `views` (the latest projection), each given with its rendered centre in metres.
    /// The clock is cosmetic.
    pub(crate) fn frame(
        &mut self,
        pieces: &mut Pieces<'_>,
        views: &[(SummonedView, [f32; 3])],
        seconds: f64,
        reduced_motion: bool,
    ) {
        let seconds = if seconds.is_finite() {
            seconds.max(0.0)
        } else {
            0.0
        };
        for &(view, at) in views {
            let at = at.map(f64::from);
            let risen = if self.initialized {
                seconds
            } else {
                f64::NEG_INFINITY
            };
            self.seen
                .entry(view.id)
                .and_modify(|seen| {
                    seen.view = view;
                    seen.at = at;
                    seen.gone = None;
                })
                .or_insert(Seen {
                    view,
                    at,
                    risen,
                    gone: None,
                });
        }
        self.initialized = true;
        for (id, seen) in &mut self.seen {
            if seen.gone.is_none() && !views.iter().any(|(view, _)| view.id == *id) {
                seen.gone = Some(seconds);
            }
        }
        self.seen.retain(|_, seen| {
            seen.gone
                .is_none_or(|gone| seconds - gone < CRUMBLE_SECONDS)
        });
        for (&id, seen) in &self.seen {
            if let Some(gone) = seen.gone {
                if !reduced_motion {
                    crumble(pieces, id, seen, (seconds - gone).max(0.0));
                }
                continue;
            }
            let age = if reduced_motion {
                f64::INFINITY
            } else {
                (seconds - seen.risen).max(0.0)
            };
            match seen.view.kind {
                SummonedTerrainKind::IceWall => wall(pieces, id, seen, age),
                SummonedTerrainKind::EarthPillar => pillar(pieces, id, seen, age),
            }
        }
    }
}

/// Where crystal `index` stands in the wall's frame, and how wide it is drawn against the kit's:
/// the eight fill the wall's length.
fn crystal(seen: &Seen, index: usize) -> (V, f64) {
    let length = metres(seen.view.kind.half_extents()[0]) * 2.;
    let whole: f64 = CRYSTALS.iter().map(|crystal| crystal.wide).sum();
    let before: f64 = CRYSTALS[..index].iter().map(|crystal| crystal.wide).sum();
    let wide = CRYSTALS[index].wide / whole * length;
    let place = before / whole * length + wide / 2. - length / 2.;
    // The kit's are 0.6 m wide, a little of it in their neighbours.
    ([place, 0., 0.], wide / 0.56)
}

fn wall(pieces: &mut Pieces<'_>, id: u32, seen: &Seen, age: f64) {
    let foot = seen.foot();
    for (index, grown) in CRYSTALS.iter().enumerate() {
        let (place, wide) = crystal(seen, index);
        // From the middle outwards, each shooting up over half the rise.
        let late = place[0].abs() / metres(seen.view.kind.half_extents()[0]) * 0.5;
        let up = eased((age / RISE_SECONDS - late) / 0.5);
        if up <= 0. {
            continue;
        }
        let cracked = seen.view.health_percent < grown.cracks_at;
        pieces.scaled(
            || format!("summoned-{id}-body-{index}"),
            ICE[grown.shape][usize::from(cracked)],
            child(
                foot,
                [place[0], -CRYSTAL_RISE * (1. - up), 0.],
                qm(qa(2, grown.lean), qa(1, if grown.turned { PI } else { 0. })),
            ),
            [wide, grown.high, 1.],
            1.,
        );
    }
}

fn pillar(pieces: &mut Pieces<'_>, id: u32, seen: &Seen, age: f64) {
    let foot = seen.foot();
    let up = eased(age / RISE_SECONDS);
    let entry = if seen.view.health_percent < 60 {
        workings::EARTH_PILLAR_CRACKED
    } else {
        workings::EARTH_PILLAR
    };
    pieces.put(
        || format!("summoned-{id}-body-0"),
        entry,
        child(foot, [0., -PILLAR_RISE * (1. - up), 0.], qa(1, 0.)),
    );
    let heaved = 0.6 + 0.4 * eased(age / (RISE_SECONDS * 0.6));
    pieces.scaled(
        || format!("summoned-{id}-collar"),
        workings::EARTH_COLLAR,
        foot,
        [heaved, heaved, heaved],
        1.,
    );
    // Clods the breaking ground throws up and aside.
    let flight = 0.9;
    if age < flight {
        for clod in 0..9 {
            let turn = f64::from(clod) * 2.399 + scatter(id, clod);
            let speed = 1.6 + 1.6 * scatter(id, clod + 20);
            let rise = 3.2 + 1.8 * scatter(id, clod + 40);
            let out = 0.95 + speed * age;
            thrown(
                pieces,
                || format!("summoned-{id}-clod-{clod}"),
                CLODS[clod as usize % CLODS.len()],
                child(
                    foot,
                    [
                        turn.sin() * out,
                        (rise * age - GRAVITY / 2. * age * age).max(0.05),
                        turn.cos() * out,
                    ],
                    qa(1, turn),
                ),
                age * 7.,
                (flight - age) / 0.25,
            );
        }
    }
}

/// One loose piece turning as it goes; `left` of it shows once below one.
fn thrown(
    pieces: &mut Pieces<'_>,
    id: impl FnOnce() -> String,
    entry: Entry,
    at: Frame,
    spin: f64,
    left: f64,
) {
    #[allow(clippy::cast_possible_truncation)]
    let fade = left.clamp(0.02, 1.) as f32;
    pieces.scaled(
        id,
        entry,
        Frame {
            p: at.p,
            q: qm(at.q, qm(qa(0, spin), qa(2, spin * 0.6))),
        },
        [1.; 3],
        fade,
    );
}

/// What is left of a gone obstacle: an Ice Wall's splinters, or a pillar slumping into clods.
fn crumble(pieces: &mut Pieces<'_>, id: u32, seen: &Seen, age: f64) {
    let foot = seen.foot();
    let left = (CRUMBLE_SECONDS - age) / FADE_SECONDS;
    // Falls from `high`, thrown up at `rise`, and lies where it lands.
    let height = |high: f64, rise: f64| (high + rise * age - GRAVITY / 2. * age * age).max(0.07);
    match seen.view.kind {
        SummonedTerrainKind::IceWall => {
            for shard in 0..24 {
                let (place, _) = crystal(seen, shard as usize % CRYSTALS.len());
                let high = 0.35 + 0.9 * f64::from(shard / 8) + 0.5 * scatter(id, shard);
                let push = (scatter(id, shard + 30) - 0.5) * 5.;
                let along = (scatter(id, shard + 60) - 0.5) * 2.4;
                let landed = age.min(0.75);
                thrown(
                    pieces,
                    || format!("summoned-{id}-shard-{shard}"),
                    SHARDS[shard as usize % SHARDS.len()],
                    child(
                        foot,
                        [place[0] + along * landed, height(high, 0.8), push * landed],
                        qa(1, f64::from(shard) * 1.7),
                    ),
                    landed * (6. + 5. * scatter(id, shard + 90)),
                    left,
                );
            }
        }
        SummonedTerrainKind::EarthPillar => {
            let sunk = (age / 0.45).min(1.);
            if sunk < 1. {
                pieces.put(
                    || format!("summoned-{id}-slump"),
                    workings::EARTH_PILLAR_CRACKED,
                    child(foot, [0., -PILLAR_RISE * sunk * sunk, 0.], qa(1, 0.)),
                );
            }
            pieces.scaled(
                || format!("summoned-{id}-collar"),
                workings::EARTH_COLLAR,
                foot,
                [1.; 3],
                #[allow(clippy::cast_possible_truncation)]
                {
                    left.clamp(0.02, 1.) as f32
                },
            );
            for clod in 0..18 {
                let turn = f64::from(clod) * 2.399 + scatter(id, clod);
                let high = 0.4 + 3. * scatter(id, clod + 30);
                let landed = age.min(0.8);
                let out = 0.6 + (0.6 + 1.7 * scatter(id, clod + 60)) * landed;
                thrown(
                    pieces,
                    || format!("summoned-{id}-shard-{clod}"),
                    CLODS[clod as usize % CLODS.len()],
                    child(
                        foot,
                        [turn.sin() * out, height(high, 0.5), turn.cos() * out],
                        qa(1, turn),
                    ),
                    landed * 6.,
                    left,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Draw;
    use crate::units::kit::Resources;

    fn wall(id: u32, percent: u8) -> (SummonedView, [f32; 3]) {
        (
            SummonedView {
                id,
                kind: SummonedTerrainKind::IceWall,
                centre: [0, 0, 400],
                facing: 0,
                health_percent: percent,
            },
            [0.0, 1.5, 4.0],
        )
    }

    /// A frame of `presenter` while the kit is not drawn: every piece as its named box.
    fn boxes(
        presenter: &mut Summoned,
        views: &[(SummonedView, [f32; 3])],
        seconds: f64,
        reduced: bool,
    ) -> Vec<Draw> {
        let (mut draws, mut pieces) = (Vec::new(), Vec::new());
        presenter.frame(
            &mut Pieces {
                resources: &mut Resources::default(),
                drawn: false,
                draws: &mut draws,
                pieces: &mut pieces,
            },
            views,
            seconds,
            reduced,
        );
        draws
    }

    fn count(draws: &[Draw], prefix: &str) -> usize {
        draws
            .iter()
            .filter(|draw| draw.id.starts_with(prefix))
            .count()
    }

    #[test]
    fn a_wall_rises_stands_and_crumbles_when_it_is_gone() {
        let mut presenter = Summoned::default();
        let cold = boxes(&mut presenter, &[wall(1, 100)], 1.0, false);
        assert_eq!(count(&cold, "summoned-1-body"), 8, "a cold frame shows it");
        let both = [wall(1, 100), wall(2, 100)];
        let first = boxes(&mut presenter, &both, 2.0, false);
        assert_eq!(count(&first, "summoned-2-body"), 0);
        let growing = boxes(&mut presenter, &both, 2.1, false);
        assert!((1..8).contains(&count(&growing, "summoned-2-body")));
        let grown = boxes(&mut presenter, &both, 3.0, false);
        assert_eq!(grown.len(), 16);
        let gone = boxes(&mut presenter, &[wall(2, 100)], 4.0, false);
        assert_eq!(count(&gone, "summoned-1-shard"), 24);
        let settled = boxes(&mut presenter, &[wall(2, 100)], 6.0, false);
        assert_eq!(settled.len(), 8, "splinters fade after a moment");
    }

    /// The crystals fill the box the zone blocks with, to within a hand.
    #[test]
    fn a_grown_wall_fills_its_box() {
        let mut presenter = Summoned::default();
        let half = SummonedTerrainKind::IceWall.half_extents().map(metres);
        let grown = boxes(&mut presenter, &[wall(1, 100)], 1.0, false);
        let mut reach = [0_f64; 2];
        for draw in &grown {
            for p in &draw.geometry.p {
                let m = draw.model.map(f64::from);
                for axis in 0..2 {
                    let at =
                        m[axis] * p[0] + m[4 + axis] * p[1] + m[8 + axis] * p[2] + m[12 + axis];
                    reach[axis] = reach[axis].max((at - [0., 1.5][axis]).abs());
                }
            }
        }
        assert!((reach[0] - half[0]).abs() < 0.1, "{reach:?}");
        assert!((reach[1] - half[1]).abs() < 0.15, "{reach:?}");
    }

    #[test]
    fn reduced_motion_skips_the_crumble() {
        let mut presenter = Summoned::default();
        let _ = boxes(&mut presenter, &[wall(1, 100)], 1.0, true);
        assert!(boxes(&mut presenter, &[], 2.0, true).is_empty());
    }
}
