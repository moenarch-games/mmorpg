//! Explained diagnostics of Action Lab runs (#383, Atlas 5.6.6): what a replay's fighter did not
//! do and why, read off the authoritative ticks.
//!
//! - [`Kind::RefusedInput`]: the zone refused a press, with its reason;
//! - [`Kind::LostInput`]: an accepted press that began nothing before the next one;
//! - [`Kind::InputLag`]: a press that waited longer than [`LAG_MS`] for the fighter to be free;
//! - [`Kind::Whiff`]: a weapon move whose cut touched nobody;
//! - [`Kind::MoveRegression`]: a move that landed under A and misses or never begins under B.
//!
//! Diagnostics only, never a claim that one configuration is better.

use serde::Serialize;

use crate::lab_experiment::{MoveRecord, Run};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    RefusedInput,
    LostInput,
    InputLag,
    Whiff,
    MoveRegression,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Severity {
    Warning,
    Note,
}

/// The state a finding is explained by.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Trace {
    pub tick: u64,
    /// The lab's rows at that tick.
    pub regions: Vec<String>,
    pub events: Vec<String>,
    /// The command it is about, by index.
    pub command: Option<usize>,
    pub diverges_at: Option<u64>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Finding {
    pub kind: Kind,
    pub severity: Severity,
    pub tick: u64,
    pub summary: String,
    pub trace: Trace,
}

/// A press that waits longer than this feels late.
pub const LAG_MS: u64 = 100;

const fn ms(ticks: u64) -> u64 {
    ticks * 1_000 / mmorpg_core::TICK_HZ as u64
}

fn trace(run: &Run, tick: u64, command: Option<usize>) -> Trace {
    let record = run.ticks.iter().find(|record| record.tick == tick);
    Trace {
        tick,
        regions: record
            .map(|record| record.regions.clone())
            .unwrap_or_default(),
        events: record
            .map(|record| record.events.clone())
            .unwrap_or_default(),
        command,
        diverges_at: None,
    }
}

/// The findings of one run, in tick order.
#[must_use]
pub fn diagnose(run: &Run) -> Vec<Finding> {
    let mut findings = Vec::new();
    let mut find = |kind, severity, tick, command, summary: String| {
        findings.push(Finding {
            kind,
            severity,
            tick,
            summary,
            trace: trace(run, tick, command),
        });
    };
    for result in run.commands.iter().filter(|result| result.asks) {
        let Some(arrived) = result.arrived_tick else {
            continue;
        };
        // The tick that took the press in is the one after it arrived.
        let tick = u64::from(arrived) + 1;
        let index = Some(result.index);
        let label = &result.label;
        if let Some(why) = result.refused.first() {
            let summary = format!("{label} is refused: {why}");
            find(Kind::RefusedInput, Severity::Warning, tick, index, summary);
        } else if let Some(began) = result.effect_tick {
            let waited = began.saturating_sub(tick);
            if ms(waited) > LAG_MS {
                let what = result.began.as_deref().unwrap_or("its move");
                let waited = format!("{waited} ticks ({} ms)", ms(waited));
                let summary = format!("{label} waited {waited} for {what}");
                find(Kind::InputLag, Severity::Warning, tick, index, summary);
            }
        } else {
            let summary = format!("{label} began nothing before the next press or the end");
            find(Kind::LostInput, Severity::Note, tick, index, summary);
        }
    }
    let last = run.ticks.last().map_or(0, |tick| tick.tick);
    for one in run.moves.iter().filter(|one| one.cuts && one.hits == 0) {
        // One still in progress at the end may yet land.
        if one.tick + u64::from(mmorpg_core::TICK_HZ) < last {
            let summary = format!("{} touched nobody", one.name);
            find(Kind::Whiff, Severity::Note, one.tick, None, summary);
        }
    }
    findings.sort_by_key(|finding| finding.tick);
    findings
}

/// The moves that landed under `a` and, played as the same one in order, miss or never begin
/// under `b`.
#[must_use]
pub fn regressions(a: &Run, b: &Run, diverges_at: Option<u64>) -> Vec<Finding> {
    let nth = |name: &str, count: usize| -> Option<&MoveRecord> {
        b.moves.iter().filter(|one| one.name == name).nth(count)
    };
    let mut seen: Vec<&str> = Vec::new();
    let mut findings = Vec::new();
    for one in &a.moves {
        let count = seen.iter().filter(|name| **name == one.name).count();
        seen.push(&one.name);
        if one.hits == 0 {
            continue;
        }
        let (tick, how) = match nth(&one.name, count) {
            Some(other) if other.hits > 0 => continue,
            Some(other) => (other.tick, "touches nobody"),
            None => (one.tick, "never begins"),
        };
        let mut trace = trace(b, tick, None);
        trace.diverges_at = diverges_at;
        findings.push(Finding {
            kind: Kind::MoveRegression,
            severity: Severity::Warning,
            tick,
            summary: format!(
                "{} landed at tick {} under A and {how} under B",
                one.name, one.tick
            ),
            trace,
        });
    }
    findings
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lab_experiment::tests::{edit, press, scenario};
    use crate::lab_experiment::{Config, Network, compare, run};
    use mmorpg_core::{FightInput, ZoneCommand};

    #[test]
    fn refused_waiting_and_missing_presses_are_explained() {
        // Three Shield Bashes on a 60 % bar at the empty air: the third cannot be paid.
        let bash = press(FightInput::Ability(0));
        let scenario = scenario(&[(2, bash), (8, bash), (80, bash)]);
        let run = run(&scenario, &Config::baseline(), &Network::LOCAL).unwrap();
        let kinds: Vec<_> = run.findings.iter().map(|finding| finding.kind).collect();
        for kind in [Kind::InputLag, Kind::RefusedInput] {
            assert!(kinds.contains(&kind), "{kind:?}: {:?}", run.findings);
        }
    }

    #[test]
    fn a_move_that_no_longer_lands_is_a_regression() {
        // Turn to the nearest wolf, walk to it and hold the basic attack; the same inputs in a
        // posed chain that swings a stub of a blade land fewer moves.
        let mut scenario = scenario(&[]);
        scenario.ticks = 420;
        let setup = scenario.setup.setup().unwrap();
        let (mut host, player) = crate::host::LocalZoneHost::action_lab(setup, 0, None).unwrap();
        let mut commands = Vec::new();
        for tick in 0..scenario.ticks {
            if tick % 6 == 5 {
                let view = host.zone().snapshot_for_player(player).unwrap();
                let from = view.entities[0].position;
                let offset = |unit: &mmorpg_core::EntitySnapshot| {
                    [0, 2].map(|axis| (unit.position[axis] - from[axis]) as f32)
                };
                let wolves = view.entities.iter().filter(|unit| {
                    unit.kind == mmorpg_core::EntityKind::Creature && unit.health_percent > 0
                });
                let away = |[x, z]: [f32; 2]| x.hypot(z);
                let near = wolves
                    .map(offset)
                    .min_by(|a, b| away(*a).total_cmp(&away(*b)));
                let to = near.expect("the pack is in sight");
                let turn = to[0].atan2(to[1]) / std::f32::consts::TAU * 65_536.0;
                let yaw = (turn.round() as i32).rem_euclid(65_536) as u16;
                let walk = ZoneCommand::Move {
                    forward: i8::from(away(to) > 150.0),
                    strafe: 0,
                    facing: yaw,
                };
                let aim = mmorpg_core::FightAim { yaw, pitch: 0 };
                let input = if tick % 12 == 5 {
                    FightInput::Basic
                } else {
                    FightInput::BasicUp
                };
                for command in [walk, ZoneCommand::Fight { input, aim }] {
                    let bytes = mmorpg_protocol::encode_command(command);
                    let sequence = commands.len() as u32 + 1;
                    host.submit(player, sequence, &bytes).unwrap();
                    commands.push((tick, command));
                }
            }
            host.tick().unwrap();
        }
        scenario.commands = crate::lab_experiment::tests::scenario(&commands).commands;
        let mut stub = Config::baseline();
        let sword = "fight/weapons/sword.json";
        stub.edits = vec![
            edit(sword, "/gear/length_cm", 12),
            edit(sword, "/chain/0/recovery_ms", 340),
        ];
        let comparison = compare(&scenario, &Config::baseline(), &stub, &Network::LOCAL).unwrap();
        let landed = comparison.a.moves.iter().any(|one| one.hits > 0);
        assert!(
            landed,
            "the scenario reaches a wolf: {:?}",
            comparison.a.moves
        );
        let kinds: Vec<_> = comparison.regressions.iter().map(|one| one.kind).collect();
        assert!(
            kinds.contains(&Kind::MoveRegression),
            "{:?}",
            comparison.b.moves
        );
    }
}
