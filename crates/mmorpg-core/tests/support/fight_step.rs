//! The `fight-step` workload (#1904, `.performance/contract.json`): on wide flat ground under
//! the fresh fighting rules, `fighters` players each stand 10 m from the next with an axe in
//! each hand, holding the basic input in step, so each chain runs through its two chops and
//! its cleaving finisher; `near` bandits stand round each fighter inside the cut's reach, and
//! `far` bandits stand beyond every fighter's. Each measured tick counts what the zone's fight
//! step did: fighters ticked, samples of the cutting limbs' lines and bodies placed for them.
//! Shared by `mmorpg-core`'s `fight_step` test and `step_work` example.
//! Counters only; nothing is timed.
#![allow(dead_code)]

use std::{error::Error, sync::Arc};

use mmorpg_core::{
    CreatureBehaviour, CreatureFamily, CreatureId, CreatureSpawn, CreatureTemplate,
    CreatureTemplateId, FightAim, FightInput, SpawnGrid, StaticCollider, ZoneAreas, ZoneCommand,
    ZoneContent, ZoneDefinition, ZoneEvent, ZoneId, ZoneSimulation,
};

const BANDIT: CreatureTemplateId = CreatureTemplateId::new(1);
/// The two-weapon kit whose chain ends in a cleave of three.
const WEAPON: &str = "axes";
/// Warm ticks before the measurement: every body has settled on the ground.
pub const WARM_UP_TICKS: usize = 4;
/// Measured ticks; each metric is the largest of them: the held chain through its finisher.
pub const MEASURED_TICKS: usize = 120;
/// Yaw 0 faces +Z, where the first bandits stand.
const NORTH: u16 = 0;
const SOUTH: u16 = 32_768;

/// The largest per-tick work of the measured ticks.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct FightStepRun {
    /// IDs collected for legacy player cast resolution.
    pub player_cast_candidates: usize,
    /// Fighters the fight step ticked.
    pub fight_fighters_ticked: usize,
    /// Samples of the cutting limbs' lines.
    pub fight_sweep_samples: usize,
    /// Bodies placed near the cutting fighters.
    pub fight_cut_bodies: usize,
    /// Blows accepted to land together (#1912).
    pub fight_blows_accepted: usize,
    /// Blows the fighters dealt over the measured ticks.
    pub landed: usize,
}

/// Where fighter `index` (from 0) stands: a row along X, 10 m apart.
fn spot(index: usize) -> Result<[i32; 2], Box<dyn Error>> {
    Ok([i32::try_from(index)? * 1_000 - 16_000, 0])
}

/// Where the bandits stand round a fighter (units from its feet; it faces +Z): before it and
/// to its sides, then behind, all inside the reach a cut places bodies within.
pub const NEAR: [[i32; 2]; 6] = [
    [0, 120],
    [-110, 70],
    [110, 70],
    [-150, -40],
    [150, -40],
    [0, -150],
];

fn content(fighters: usize, near: usize, far: usize) -> Result<Arc<ZoneContent>, Box<dyn Error>> {
    let definition = ZoneDefinition::with_spawn_grid(
        mmorpg_core::STANDARD_GRAVITY,
        SpawnGrid {
            origin: [-3_200, -3_200],
            columns: 64,
            spacing: 100,
        },
        vec![StaticCollider {
            id: 1,
            position: [0, -50, 0],
            half_extents: [40_000, 50, 40_000],
        }],
    )?;
    let bandit = CreatureTemplate {
        id: BANDIT,
        name: "Work Bandit".into(),
        family: CreatureFamily::Redbrand,
        behaviour: CreatureBehaviour::Neutral,
        min_level: 1,
        max_level: 1,
        elite: false,
        health: 50_000,
        health_per_level: 0,
        damage: [1, 1],
        damage_per_level: 0,
        swing_ticks: 60,
        respawn_ticks: 1_800,
        half_extents: [40, 90, 40],
    };
    let spawn =
        |id: usize, position: [i32; 2], facing: u16| -> Result<CreatureSpawn, Box<dyn Error>> {
            Ok(CreatureSpawn {
                id: CreatureId::new(u32::try_from(id)? + 1),
                template: BANDIT,
                position,
                facing,
                wander_radius: 0,
                levels: None,
            })
        };
    let mut spawns = Vec::new();
    for index in 0..fighters {
        let [x, z] = spot(index)?;
        for [dx, dz] in NEAR.iter().take(near) {
            spawns.push(spawn(spawns.len(), [x + dx, z + dz], SOUTH)?);
        }
    }
    // The rest stand far south, beyond every fighter's reach.
    for index in 0..far {
        let value = i32::try_from(index)?;
        let at = [
            (value % 16) * 1_500 - 12_000,
            -30_000 - (value / 16) * 1_500,
        ];
        spawns.push(spawn(spawns.len(), at, NORTH)?);
    }
    Ok(Arc::new(
        ZoneContent::new(
            definition,
            ZoneAreas::default(),
            vec![bandit],
            spawns,
            Vec::new(),
            [0, -3_000],
        )?
        .with_creature_abilities(Vec::new())?
        .with_fight_rules(mmorpg_core::fight_rules()),
    ))
}

/// The zone of the workload, warmed up: every fighter in its spot with its axes in hand.
pub fn warm_zone(
    fighters: usize,
    near: usize,
    far: usize,
) -> Result<ZoneSimulation, Box<dyn Error>> {
    let content = content(fighters, near, far)?;
    let mut zone = ZoneSimulation::with_content(ZoneId::new(1), Arc::clone(&content))?;
    for player in 1..=fighters {
        zone.add_player(u32::try_from(player)?)?;
    }
    zone.advance_tick()?;
    // A fighter fights with what it has equipped (#1908): the pair of axes, one item in both
    // hands, before its class's starter kit fills the empty slots.
    let axes = mmorpg_greyhaven::sandbox::fight_kits()
        .into_iter()
        .find(|kit| kit.weapon.name() == WEAPON)
        .ok_or("no item names the axes")?
        .main_hand;
    let mut hands = [None; mmorpg_core::EQUIPMENT_SLOTS];
    hands[0] = Some(axes);
    let hands = mmorpg_core::Equipment::from_slots(hands).map_err(|error| format!("{error:?}"))?;
    let mut state = zone.snapshot()?;
    for (index, player) in state.players.iter_mut().enumerate() {
        let [x, z] = spot(index)?;
        #[allow(clippy::cast_precision_loss)]
        let (x, z) = (x as f32, z as f32);
        player.position = [x, 90.0, z];
        player.facing = NORTH;
        player.equipment = hands;
    }
    let mut zone = ZoneSimulation::from_snapshot(state, content)?;
    for player in 1..=fighters {
        let player = u32::try_from(player)?;
        zone.apply_command(player, 1, ZoneCommand::ChooseClass { class: 0, sex: 0 })?;
        zone.apply_command(
            player,
            2,
            ZoneCommand::Move {
                forward: 0,
                strafe: 0,
                facing: NORTH,
            },
        )?;
    }
    for _ in 0..WARM_UP_TICKS {
        zone.advance_tick()?;
    }
    for player in 1..=fighters {
        let held = zone
            .fight_view(u32::try_from(player)?)
            .and_then(|view| view.arms.weapon)
            .map(mmorpg_core::FightWeapon::name);
        if held != Some(WEAPON) {
            return Err(format!("fighter {player} holds {held:?}, not the {WEAPON}").into());
        }
    }
    Ok(zone)
}

/// Measures [`MEASURED_TICKS`] warm ticks of the workload: every fighter presses the basic input
/// before the first and holds it.
pub fn measure(fighters: usize, near: usize, far: usize) -> Result<FightStepRun, Box<dyn Error>> {
    let mut zone = warm_zone(fighters, near, far)?;
    for player in 1..=fighters {
        zone.apply_command(
            u32::try_from(player)?,
            3,
            ZoneCommand::Fight {
                input: FightInput::Basic,
                aim: FightAim {
                    yaw: NORTH,
                    pitch: 0,
                },
            },
        )?;
    }
    let mut run = FightStepRun::default();
    for _ in 0..MEASURED_TICKS {
        zone.advance_tick()?;
        let work = zone.tick_work();
        run.player_cast_candidates = run.player_cast_candidates.max(work.player_cast_candidates);
        run.fight_fighters_ticked = run.fight_fighters_ticked.max(work.fight_fighters_ticked);
        run.fight_sweep_samples = run.fight_sweep_samples.max(work.fight_sweep_samples);
        run.fight_cut_bodies = run.fight_cut_bodies.max(work.fight_cut_bodies);
        run.fight_blows_accepted = run.fight_blows_accepted.max(work.fight_blows_accepted);
        for player in 1..=fighters {
            let view = zone.snapshot_for_player(u32::try_from(player)?)?;
            run.landed += view
                .events
                .iter()
                .filter(|event| {
                    matches!(
                        event,
                        ZoneEvent::DamageDealt {
                            source: mmorpg_core::EntityRef::Player(_),
                            ..
                        }
                    )
                })
                .count();
        }
    }
    Ok(run)
}

/// One `fight-step` sample in the work-evidence shape.
pub fn sample(fighters: usize, near: usize, far: usize) -> Result<String, Box<dyn Error>> {
    let run = measure(fighters, near, far)?;
    Ok(format!(
        "{{\"dimensions\":{{\"fighters\":{fighters},\"near\":{near},\"far\":{far}}},\"metrics\":{{\"player_cast_candidates\":{},\"fight_fighters_ticked\":{},\"fight_sweep_samples\":{},\"fight_cut_bodies\":{},\"fight_blows_accepted\":{}}}}}",
        run.player_cast_candidates,
        run.fight_fighters_ticked,
        run.fight_sweep_samples,
        run.fight_cut_bodies,
        run.fight_blows_accepted
    ))
}

/// The contract's scale points: (fighters, near, far).
pub const SCALE_POINTS: [(usize, usize, usize); 6] = [
    (1, 3, 16),
    (8, 3, 16),
    (32, 3, 16),
    (8, 1, 16),
    (8, 6, 16),
    (8, 3, 64),
];
