//! The movement feel report (#1763): a headless, deterministic measurement of how the walk, the
//! jump and the shoulder camera respond, before (the instant walk and rigid camera the game had
//! until #1763) and after (`content/feel/movement.json`). It drives a private zone through its
//! public commands and the shared camera at 60 frames a second; nothing reads the clock.
//!
//! `cargo run -p mmorpg-client-model --example feel-report` prints the table;
//! `-- --out docs/reviews/game-feel/report.md` writes it.

use std::sync::Arc;

use mmorpg_client_model::camera::OrbitCamera;
use mmorpg_core::physics::SUBUNITS_PER_UNIT;
use mmorpg_core::{
    CameraFeel, MovementFeel, PLAYER_HALF_EXTENTS_UNITS, RUN_SPEED_SUBUNITS_PER_TICK,
    StaticCollider, TICK_HZ, ZoneCommand, ZoneContent, ZoneDefinition, ZoneId, ZoneSimulation,
};

const EAST: u16 = 16_384;
const WEST: u16 = 49_152;
const NORTH: u16 = 32_768;
const REST_Y: f32 = PLAYER_HALF_EXTENTS_UNITS[1] as f32;
/// The block's east edge (x) and top (y) for the edge and landing probes.
const EDGE_X: f32 = -4_000.0;
const BLOCK_TOP: f32 = 200.0;
const MS_PER_TICK: f64 = 1_000.0 / TICK_HZ as f64;

/// A zone of flat ground and a 2 m block, with one player standing at `feet`.
struct Probe {
    zone: ZoneSimulation,
    sequence: u32,
}

impl Probe {
    fn new(feel: &MovementFeel, feet: [f32; 3]) -> Self {
        let ground = StaticCollider {
            id: 1,
            position: [0, -50, 0],
            half_extents: [20_000, 50, 20_000],
        };
        let block = StaticCollider {
            id: 2,
            position: [-5_000, 100, 0],
            half_extents: [1_000, 100, 1_000],
        };
        let definition =
            ZoneDefinition::new(mmorpg_core::STANDARD_GRAVITY, vec![ground, block]).unwrap();
        let content =
            Arc::new(ZoneContent::from_definition(definition).with_movement_feel(feel.walk));
        let mut zone = ZoneSimulation::with_content(ZoneId::new(1), Arc::clone(&content)).unwrap();
        zone.add_player(1).unwrap();
        let mut state = zone.snapshot().unwrap();
        state.players[0].position = [feet[0], feet[1] + REST_Y, feet[2]];
        let mut probe = Self {
            zone: ZoneSimulation::from_snapshot(state, content).unwrap(),
            sequence: 0,
        };
        probe.ticks(20);
        probe
    }

    fn send(&mut self, command: ZoneCommand) {
        self.sequence += 1;
        self.zone.apply_command(1, self.sequence, command).unwrap();
    }

    fn hold(&mut self, forward: i8, facing: u16) {
        self.send(ZoneCommand::Move {
            forward,
            strafe: 0,
            facing,
        });
    }

    fn tick(&mut self) {
        self.zone.advance_tick().unwrap();
    }

    fn ticks(&mut self, count: u32) {
        for _ in 0..count {
            self.tick();
        }
    }

    fn player(&self) -> mmorpg_core::CanonicalPlayerSnapshot {
        self.zone.snapshot().unwrap().players[0].clone()
    }

    fn position(&self) -> [f32; 3] {
        self.player().position
    }

    /// Horizontal velocity, subunits per tick.
    fn velocity(&self) -> [f64; 2] {
        let [x, _, z] = self.player().velocity;
        let scale = f64::from(SUBUNITS_PER_UNIT);
        [f64::from(x) * scale, f64::from(z) * scale]
    }

    fn speed(&self) -> f64 {
        let [x, z] = self.velocity();
        x.hypot(z)
    }

    fn airborne(&self) -> bool {
        self.player().combat.landing.airborne
    }

    fn rising(&self) -> bool {
        self.player().velocity[1] > 0.0
    }
}

/// A report line: its measure, how a row reads it and its unit.
type Line = (&'static str, fn(&Row) -> f64, &'static str);

/// One feel's measurements.
struct Row {
    first_tick_percent: f64,
    full_speed_ms: f64,
    stop_cm: f64,
    stop_ms: f64,
    quarter_turn_ms: f64,
    reversal_ms: f64,
    standing_jump_air_cm: f64,
    buffer_ms: f64,
    coyote_ms: f64,
    camera_lag_cm: f64,
    camera_settle_ms: f64,
    camera_jump_bob_cm: f64,
}

const RUN: f64 = RUN_SPEED_SUBUNITS_PER_TICK as f64;

fn measure(feel: &MovementFeel) -> Row {
    // Start: the first tick's speed and the ticks to the run speed.
    let mut probe = Probe::new(feel, [2_000.0, 0.0, 0.0]);
    probe.hold(1, EAST);
    probe.tick();
    let first_tick_percent = 100.0 * probe.speed() / RUN;
    let mut ticks = 1;
    while probe.speed() < RUN - 0.5 {
        probe.tick();
        ticks += 1;
    }
    let full_speed_ms = f64::from(ticks) * MS_PER_TICK;
    // Stop from a run: the distance and the time until it stands.
    probe.ticks(20);
    let from = probe.position()[0];
    probe.hold(0, EAST);
    let mut ticks = 0;
    loop {
        probe.tick();
        ticks += 1;
        if probe.speed() < 0.5 {
            break;
        }
    }
    let stop_cm = f64::from(probe.position()[0] - from);
    let stop_ms = f64::from(ticks) * MS_PER_TICK;

    // A quarter turn and a reversal at a run: ticks until the velocity is the new way's, at
    // the run speed, within 1°.
    let turn = |facing: u16| {
        let mut probe = Probe::new(feel, [2_000.0, 0.0, 0.0]);
        probe.hold(1, EAST);
        probe.ticks(30);
        probe.hold(1, facing);
        let angle = f64::from(facing) * std::f64::consts::TAU / 65_536.0;
        let way = [angle.sin(), angle.cos()];
        let mut ticks = 0;
        loop {
            probe.tick();
            ticks += 1;
            let [x, z] = probe.velocity();
            let along = (x * way[0] + z * way[1]) / RUN;
            if along > 0.9998 || ticks > 120 {
                break;
            }
        }
        f64::from(ticks) * MS_PER_TICK
    };
    let quarter_turn_ms = turn(NORTH);
    let reversal_ms = turn(WEST);

    // A standing jump with the run held from its first tick: how far it carries in the air.
    let mut probe = Probe::new(feel, [2_000.0, 0.0, 0.0]);
    let start = probe.position()[0];
    probe.hold(1, EAST);
    probe.send(ZoneCommand::Jump);
    probe.tick();
    while probe.airborne() || probe.rising() {
        probe.tick();
    }
    let standing_jump_air_cm = f64::from(probe.position()[0] - start);

    // Jump buffer: the earliest press before landing (ticks) that still fires on landing.
    let landing_tick = {
        let mut probe = Probe::new(feel, [2_000.0, 0.0, 0.0]);
        probe.send(ZoneCommand::Jump);
        let mut tick = 0;
        probe.tick();
        while probe.airborne() || probe.rising() {
            probe.tick();
            tick += 1;
        }
        tick
    };
    let mut buffer = 0;
    for early in 1..30 {
        let mut probe = Probe::new(feel, [2_000.0, 0.0, 0.0]);
        probe.send(ZoneCommand::Jump);
        probe.tick();
        probe.ticks(landing_tick - early);
        probe.send(ZoneCommand::Jump);
        let mut fired = false;
        for _ in 0..early + 2 {
            probe.tick();
            if probe.rising() && probe.position()[1] < REST_Y + 30.0 {
                fired = true;
                break;
            }
        }
        if fired {
            buffer = early;
        } else {
            break;
        }
    }
    let buffer_ms = f64::from(buffer) * MS_PER_TICK;

    // Coyote time: the latest press after the body leaves the block's edge that still jumps.
    let mut coyote = 0;
    for late in 0..30 {
        let mut probe = Probe::new(feel, [EDGE_X - 60.0, BLOCK_TOP, 0.0]);
        probe.hold(1, EAST);
        while !probe.airborne() {
            probe.tick();
        }
        probe.ticks(late);
        probe.send(ZoneCommand::Jump);
        probe.tick();
        if probe.rising() {
            coyote = late + 1;
        } else {
            break;
        }
    }
    let coyote_ms = f64::from(coyote) * MS_PER_TICK;

    // The camera at 60 frames a second, following the body's centre: its lag at a steady run,
    // how long it takes to settle on a stop, and how far a standing jump bobs its pivot.
    let mut camera = OrbitCamera::default();
    camera.set_follow(feel.camera);
    let dt = 1.0 / f64::from(TICK_HZ);
    let focus = |probe: &Probe| probe.position().map(|axis| f64::from(axis) / 100.0);
    let mut probe = Probe::new(feel, [2_000.0, 0.0, 0.0]);
    camera.track(focus(&probe), None, dt);
    probe.hold(1, EAST);
    for _ in 0..60 {
        probe.tick();
        camera.track(focus(&probe), None, dt);
    }
    let lag = camera.lag();
    let camera_lag_cm = 100.0 * lag[0].hypot(lag[2]);
    probe.hold(0, EAST);
    let mut frames = 0;
    loop {
        probe.tick();
        camera.track(focus(&probe), None, dt);
        frames += 1;
        let lag = camera.lag();
        if lag[0].hypot(lag[1]).hypot(lag[2]) < 0.01 || frames > 600 {
            break;
        }
    }
    let camera_settle_ms = f64::from(frames) * MS_PER_TICK;
    let mut probe = Probe::new(feel, [2_000.0, 0.0, 0.0]);
    let mut camera = OrbitCamera::default();
    camera.set_follow(feel.camera);
    camera.track(focus(&probe), None, dt);
    let rest = focus(&probe)[1];
    probe.send(ZoneCommand::Jump);
    let (mut body_peak, mut pivot_peak) = (rest, rest);
    for _ in 0..90 {
        probe.tick();
        let at = focus(&probe);
        camera.track(at, None, dt);
        body_peak = body_peak.max(at[1]);
        pivot_peak = pivot_peak.max(at[1] + camera.lag()[1]);
    }
    let camera_jump_bob_cm = 100.0 * (pivot_peak - rest);
    let _ = body_peak;

    Row {
        first_tick_percent,
        full_speed_ms,
        stop_cm,
        stop_ms,
        quarter_turn_ms,
        reversal_ms,
        standing_jump_air_cm,
        buffer_ms,
        coyote_ms,
        camera_lag_cm,
        camera_settle_ms,
        camera_jump_bob_cm,
    }
}

fn table(before: &Row, after: &Row, feel: &MovementFeel) -> String {
    let lines: [Line; 12] = [
        (
            "Key to motion: first tick's speed",
            |row| row.first_tick_percent,
            "% of run",
        ),
        ("Time to full run speed", |row| row.full_speed_ms, "ms"),
        (
            "Stopping distance from a run (after release)",
            |row| row.stop_cm,
            "cm",
        ),
        ("Time to stand from a run", |row| row.stop_ms, "ms"),
        (
            "90° turn at a run (velocity on the new way)",
            |row| row.quarter_turn_ms,
            "ms",
        ),
        (
            "180° turn at a run (full speed the other way)",
            |row| row.reversal_ms,
            "ms",
        ),
        (
            "Standing jump, run held: carry in the air",
            |row| row.standing_jump_air_cm,
            "cm",
        ),
        (
            "Jump buffer: earliest press before landing that fires",
            |row| row.buffer_ms,
            "ms",
        ),
        (
            "Coyote time: latest press after leaving an edge that jumps",
            |row| row.coyote_ms,
            "ms",
        ),
        (
            "Camera lag behind a steady run",
            |row| row.camera_lag_cm,
            "cm",
        ),
        (
            "Camera settle after a stop (to 1 cm)",
            |row| row.camera_settle_ms,
            "ms",
        ),
        (
            "Camera pivot rise in a standing jump",
            |row| row.camera_jump_bob_cm,
            "cm",
        ),
    ];
    let mut text =
        String::from("| Measure | Before | After | Unit |\n| --- | ---: | ---: | --- |\n");
    for (name, value, unit) in lines {
        text.push_str(&format!(
            "| {name} | {:.0} | {:.0} | {unit} |\n",
            value(before),
            value(after)
        ));
    }
    let walk = feel.walk;
    let [from, to] = walk.roll_invulnerable_ticks;
    text.push_str(&format!(
        "\nDodge roll (data, not measured): invulnerable ticks {from}–{to} of 36 ({:.0}–{:.0} ms), \
         a jump cancels it from tick {} ({:.0} ms); before #1763 neither.\n",
        f64::from(from) * MS_PER_TICK,
        f64::from(to) * MS_PER_TICK,
        walk.roll_cancel_ticks,
        f64::from(walk.roll_cancel_ticks) * MS_PER_TICK,
    ));
    text.push_str(&format!(
        "Drawn body turn: {:.0} ms time constant (before: snapped).\n",
        feel.body_turn_seconds * 1_000.0
    ));
    text
}

fn main() {
    let mut args = std::env::args().skip(1);
    let mut out = None;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--out" => out = args.next(),
            other => panic!("unknown argument {other}; use --out PATH"),
        }
    }
    let after = *mmorpg_core::movement_feel();
    let before = MovementFeel {
        camera: CameraFeel::RIGID,
        ..MovementFeel::INSTANT
    };
    let text = table(&measure(&before), &measure(&after), &after);
    match out {
        Some(path) => std::fs::write(&path, &text).unwrap(),
        None => print!("{text}"),
    }
}
