//! Deterministic work samples of `mmorpg-core`'s step operations in `.performance/contract.json`, printed as the
//! `operations` part of `coding-tooling/work-evidence/v1`; `scripts/operation-work.py` adds the envelope.
//! Counters only; nothing is timed. An operation ID as the argument samples that one alone.
#[path = "../tests/support/carry_step.rs"]
mod carry_step;
#[path = "../tests/support/crossing_step.rs"]
mod crossing_step;
#[path = "../tests/support/defence_step.rs"]
mod defence_step;
#[path = "../tests/support/escort_step.rs"]
mod escort_step;
#[path = "../tests/support/fight_step.rs"]
mod fight_step;
#[path = "../tests/support/flock_step.rs"]
mod flock_step;
#[path = "../tests/support/foe_step.rs"]
mod foe_step;
#[path = "../tests/support/hurt_step.rs"]
mod hurt_step;
#[path = "../tests/support/seal_step.rs"]
mod seal_step;
#[path = "../tests/support/smoke_step.rs"]
mod smoke_step;
#[path = "../tests/support/sparring_release.rs"]
mod sparring_release;
#[path = "../tests/support/supply_step.rs"]
mod supply_step;
#[path = "../tests/support/work_ground.rs"]
mod work_ground;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // The workloads run on Greyhaven's rules (#1633).
    mmorpg_greyhaven::install();
    let only = std::env::args().nth(1);
    let mut operations = Vec::new();
    macro_rules! operation {
        ($id:literal, $module:ident, $($scale:ident),+) => {
            if only.as_deref().is_none_or(|only| only == $id) {
                let samples = $module::SCALE_POINTS
                    .iter()
                    .map(|&($($scale),+)| $module::sample($($scale),+))
                    .collect::<Result<Vec<_>, _>>()?;
                let samples = samples.join(",");
                operations.push(format!("{{\"id\":\"{}\",\"samples\":[{samples}]}}", $id));
            }
        };
    }
    operation!("escort-step", escort_step, escorts, idle);
    operation!("carry-step", carry_step, carriers, idle);
    operation!("smoke-step", smoke_step, clouds, idle);
    operation!("defence-step", defence_step, raiders, idle);
    operation!("seal-step", seal_step, occupants, idle);
    operation!("flock-step", flock_step, strays, idle);
    operation!("supply-step", supply_step, patrols, idle);
    operation!("crossing-step", crossing_step, crossings, idle);
    operation!("hurt-test", hurt_step, pairs, idle, crowd);
    operation!("fight-step", fight_step, fighters, near, far);
    operation!("foe-step", foe_step, fighters, near, far);
    operation!("sparring-release", sparring_release, recruits, idle);
    println!("{{\"operations\":[{}]}}", operations.join(","));
    Ok(())
}
