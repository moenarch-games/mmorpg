//! World traps (#300) in both clients: the pressure plate and its rocks, the swinging blades and
//! the spike pit as the `greyhaven-workings` kit's pieces ([`super::workings`]), placed from
//! content and the projection's tick. A blade's pose and a rock's fall are the zone's own
//! functions (`Blade::pose_at`, `Rockfall::rock_at`), and only a fired trap's age comes from the
//! projection, so nothing here is simulated. What hurts is what is drawn: the blades fill the
//! head's box and the stakes stand in the spikes' volume.
use std::f64::consts::{FRAC_PI_2, PI};

use mmorpg_core::{
    Blade, Rockfall, TICK_HZ, Trap, TrapEffect, TrapTrigger, TriggerVolume, ZoneSnapshot,
};

use super::kit::{Frame, IQ, child, from_axes, qa, qm};
use super::workings::{self, Pieces};
use super::{UnitFrame, UnitPresenter, rendered_on};
use crate::geometry::{V, cross, metres};

/// Traps within this range (metres) of the viewer are drawn.
const DRAW_RANGE_METRES: f64 = 90.;
/// How far the cave's drawn floor rides over the zone's: a plate and its kerb lie on it (metres).
const FLOOR_SKIN: f64 = 0.06;
/// An armed plate's middle above that floor, and a spent one's, sunk into its kerb (metres).
const PLATE_ARMED: f64 = 0.045;
const PLATE_SPENT: f64 = 0.002;
/// How long a plate takes to sink, and before it re-arms to rise again (seconds).
const PLATE_SINKS_SECONDS: f64 = 0.12;
const PLATE_RISES_SECONDS: f64 = 1.;
/// The rocks' cradle: where its two leaves are hinged off its middle (metres).
const LEAF_HINGE: f64 = 0.68;

impl UnitPresenter {
    /// Draws every world trap near the viewer (`viewer` is its feet, metres).
    pub(super) fn traps(
        &mut self,
        out: &mut UnitFrame,
        snapshot: &ZoneSnapshot,
        viewer: Option<V>,
    ) {
        let content = std::sync::Arc::clone(&self.content);
        let scenery = std::sync::Arc::clone(&self.scenery);
        let at = |units: [i32; 3]| rendered_on(&scenery, units).map(f64::from);
        let mut pieces = self.pieces(out);
        for trap in content.traps() {
            let [x, z] = trap.anchor();
            if let Some(from) = viewer {
                let (dx, dz) = (from[0] - metres(x), from[2] - metres(z));
                if dx.hypot(dz) > DRAW_RANGE_METRES {
                    continue;
                }
            }
            let age = snapshot
                .traps
                .iter()
                .find(|view| view.id == trap.id)
                .map(|view| u32::from(view.age));
            plate(&mut pieces, trap, age, at);
            match &trap.effect {
                TrapEffect::Rockfall(fall) => rocks(&mut pieces, trap, fall, age, at),
                TrapEffect::Blade(swing) => blade(&mut pieces, trap, swing, snapshot.tick, at),
                TrapEffect::Spikes(volume) => spikes(&mut pieces, trap, *volume, at),
            }
        }
    }
}

/// Seconds until a plate fired `age` ticks ago is armed again.
fn rearms_in(trap: &Trap, age: u32) -> f64 {
    match trap.trigger {
        TrapTrigger::Pressure { rearm_ticks, .. } => {
            f64::from(rearm_ticks.saturating_sub(age)) / f64::from(TICK_HZ)
        }
        TrapTrigger::Live => 0.,
    }
}

/// A pressure plate in its kerb: it stands proud while armed, sinks as it fires, lies flush while
/// spent and rises again over its last second.
fn plate(pieces: &mut Pieces<'_>, trap: &Trap, age: Option<u32>, at: impl Fn([i32; 3]) -> V) {
    let TrapTrigger::Pressure { plate, .. } = trap.trigger else {
        return;
    };
    let id = trap.id.get();
    let mut floor = at([plate.centre[0], plate.floor, plate.centre[1]]);
    floor[1] += FLOOR_SKIN;
    let scale = [metres(plate.half[0]) / 0.7, 1., metres(plate.half[1]) / 0.7];
    let sunk = age.map_or(0., |age| {
        let since = f64::from(age) / f64::from(TICK_HZ);
        (since / PLATE_SINKS_SECONDS)
            .min(rearms_in(trap, age) / PLATE_RISES_SECONDS)
            .clamp(0., 1.)
    });
    pieces.scaled(
        || format!("trap-{id}-plate-base"),
        workings::PLATE_FRAME,
        Frame { p: floor, q: IQ },
        scale,
        1.,
    );
    let height = PLATE_ARMED + (PLATE_SPENT - PLATE_ARMED) * sunk;
    pieces.scaled(
        || format!("trap-{id}-plate"),
        workings::PRESSURE_PLATE,
        Frame {
            p: [floor[0], floor[1] + height, floor[2]],
            q: IQ,
        },
        scale,
        1.,
    );
}

/// Rocks wait in a cradle under the roof (they are the plate's other tell). Its two leaves drop
/// open, the rocks tumble down and lie as rubble, and it shuts before the plate re-arms.
fn rocks(
    pieces: &mut Pieces<'_>,
    trap: &Trap,
    fall: &Rockfall,
    age: Option<u32>,
    at: impl Fn([i32; 3]) -> V,
) {
    let id = trap.id.get();
    let radius = metres(fall.radius);
    let shapes = [
        workings::FALL_ROCK_A,
        workings::FALL_ROCK_B,
        workings::FALL_ROCK_C,
    ];
    let count = i32::try_from(fall.rocks.len()).unwrap_or(1).max(1);
    let middle =
        [0, 1].map(|axis| fall.rocks.iter().map(|rock| rock.at[axis]).sum::<i32>() / count);
    let hung = at([middle[0], fall.start_y - fall.radius, middle[1]]);
    let cradle = Frame { p: hung, q: IQ };
    let open = age.map_or(0., |age| {
        let since = f64::from(age) / f64::from(TICK_HZ);
        let dropped = 1. - (-since * 5.).exp() * (since * 11.).cos();
        (dropped * rearms_in(trap, age).clamp(0., 1.)).clamp(0., 1.25)
    });
    pieces.put(
        || format!("trap-{id}-cradle"),
        workings::ROCK_CRADLE,
        cradle,
    );
    for (leaf, (x, turn)) in [(-LEAF_HINGE, 0.), (LEAF_HINGE, PI)]
        .into_iter()
        .enumerate()
    {
        pieces.put(
            || format!("trap-{id}-leaf-{leaf}"),
            workings::CRADLE_LEAF,
            child(
                cradle,
                [x, 0., 0.],
                qm(qa(1, turn), qa(2, -open * FRAC_PI_2)),
            ),
        );
    }
    for (index, rock) in fall.rocks.iter().enumerate() {
        let age = age.unwrap_or(0);
        let pose = fall.rock_at(rock, age);
        if pose.cleared {
            continue;
        }
        // It turns as it falls and stops where it lands.
        let falls = age
            .min(fall.landing_age(rock))
            .saturating_sub(u32::from(rock.delay));
        let spin = f64::from(falls) * 0.055;
        #[allow(clippy::cast_precision_loss)]
        let first = index as f64 * 1.9;
        pieces.scaled(
            || format!("trap-{id}-rock-{index}"),
            shapes[index % shapes.len()],
            Frame {
                p: at(pose.centre),
                q: qm(qa(1, first), qm(qa(index % 2 * 2, spin), qa(2, first))),
            },
            [radius / 0.25; 3],
            1.,
        );
    }
}

/// A blade at the projection's tick, hung from its oak beam: the whole pendulum turns about the
/// pivot, its head where the zone has it.
fn blade(
    pieces: &mut Pieces<'_>,
    trap: &Trap,
    blade: &Blade,
    tick: u64,
    at: impl Fn([i32; 3]) -> V,
) {
    let pose = blade.pose_at(tick);
    let id = trap.id.get();
    let pivot = at(blade.pivot);
    let up = pose.arm.map(|axis| -axis);
    let hinge = pose.hinge;
    pieces.put(
        || format!("trap-{id}-mount"),
        workings::BLADE_MOUNT,
        Frame {
            p: pivot,
            q: from_axes(hinge, [0., 1., 0.], cross(hinge, [0., 1., 0.])),
        },
    );
    // The kit's pendulum is 2.8 m long with a head of 0.2 × 0.6 × 0.7 m half extents.
    let [across, along, wide] = blade.half_extents.map(metres);
    let reach = metres(blade.arm);
    pieces.scaled(
        || format!("trap-{id}-head"),
        workings::SWING_BLADE,
        Frame {
            p: pivot,
            q: from_axes(hinge, up, cross(hinge, up)),
        },
        [wide / 0.7, (reach + along) / 3.4, across / 0.2],
        1.,
    );
}

/// A spike pit: stakes in dug earth inside a kerb of stones, as wide as the ground that hurts.
fn spikes(pieces: &mut Pieces<'_>, trap: &Trap, volume: TriggerVolume, at: impl Fn([i32; 3]) -> V) {
    pieces.scaled(
        || format!("trap-{}-spikes", trap.id.get()),
        workings::SPIKE_PIT,
        Frame {
            p: at([volume.centre[0], volume.floor, volume.centre[1]]),
            q: IQ,
        },
        [metres(volume.half[0]) / 1.5, 1., metres(volume.half[1])],
        1.,
    );
}
