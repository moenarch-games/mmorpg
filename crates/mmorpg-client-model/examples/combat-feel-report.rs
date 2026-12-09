//! The combat feel report (#1764): `cargo run -p mmorpg-client-model --example combat-feel-report`
//! prints, as Markdown, what `content/feel/combat.json` does to a fight, measured headless on the
//! zone's own rules and the shared client model, without a GPU:
//!
//! - input to impact: ticks from a press to the zone's start and first blow;
//! - the predicted start: when a press shows its cast on screen, with and without the prediction,
//!   for a few round trips;
//! - queued input: when a press made shortly before the global cooldown ends fires, with the
//!   queue window and without it (a refused press re-pressed every 100 ms);
//! - melee forgiveness: the widest angle and the farthest reach a standing sword strike meets a
//!   wolf at, traced exactly and forgiven;
//! - the hit-stop of each weapon weight.
//!
//! Everything but the round trips is deterministic: the same build prints the same report.
#![allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]

use std::sync::Arc;

use mmorpg_client_model::prediction::PredictedMovement;
use mmorpg_core::{
    AbilityId, CombatRules, CreatureBehaviour, CreatureFamily, CreatureId, CreatureSpawn,
    CreatureTemplate, CreatureTemplateId, EntityRef, GLOBAL_COOLDOWN_TICKS, SpawnGrid,
    StaticCollider, TICK_HZ, ZoneAreas, ZoneCommand, ZoneContent, ZoneDefinition, ZoneEvent,
    ZoneId, ZoneSimulation,
    ability::ids::{SINISTER_STRIKE, SMITE},
};

const WOLF: CreatureTemplateId = CreatureTemplateId::new(1);
const SOUTH: u16 = 32_768;
const ZONE: ZoneId = ZoneId::new(9);

fn ms(ticks: f64) -> f64 {
    ticks * 1_000. / f64::from(TICK_HZ)
}

/// Flat ground, one sturdy neutral wolf at `at`, fighting by `rules`.
fn content(rules: CombatRules, at: [i32; 2]) -> Arc<ZoneContent> {
    let ground = ZoneDefinition::with_spawn_grid(
        mmorpg_core::STANDARD_GRAVITY,
        SpawnGrid {
            origin: [0, 0],
            columns: 32,
            spacing: 100,
        },
        vec![StaticCollider {
            id: 1,
            position: [0, -50, 0],
            half_extents: [10_000, 50, 10_000],
        }],
    )
    .expect("flat ground");
    let wolf = CreatureTemplate {
        id: WOLF,
        name: "Report Wolf".into(),
        family: CreatureFamily::Wolf,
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
        half_extents: [40, 45, 40],
    };
    let spawn = CreatureSpawn {
        id: CreatureId::new(1),
        template: WOLF,
        position: at,
        facing: 0,
        wander_radius: 0,
        levels: None,
    };
    Arc::new(
        ZoneContent::new(
            ground,
            ZoneAreas::default(),
            vec![wolf],
            vec![spawn],
            Vec::new(),
            [0, -3_000],
        )
        .and_then(|content| content.with_creature_abilities(Default::default()))
        .and_then(|content| content.with_combat_rules(rules))
        .expect("report arena"),
    )
}

struct Fighter {
    zone: ZoneSimulation,
    sequence: u32,
}

impl Fighter {
    fn new(rules: CombatRules, class: u8, wolf: [i32; 2]) -> Self {
        let mut zone = ZoneSimulation::with_content(ZONE, content(rules, wolf)).expect("zone");
        zone.add_player(1).expect("player");
        let mut fighter = Self { zone, sequence: 0 };
        fighter.send(ZoneCommand::ChooseClass { class, sex: 0 });
        fighter.send(ZoneCommand::Move {
            forward: 0,
            strafe: 0,
            facing: SOUTH,
        });
        fighter.tick();
        fighter
    }

    fn send(&mut self, command: ZoneCommand) {
        self.sequence += 1;
        self.zone
            .apply_command(1, self.sequence, command)
            .expect("command");
    }

    fn tick(&mut self) -> Vec<ZoneEvent> {
        self.zone.advance_tick().expect("tick");
        self.zone.snapshot_for_player(1).expect("projection").events
    }

    fn use_ability(&mut self, ability: AbilityId) {
        self.send(ZoneCommand::UseAbility {
            ability: ability.get(),
            target: Some(EntityRef::Creature(CreatureId::new(1))),
            facing: None,
        });
    }

    /// Ticks until `found` holds for an event, at most `limit`.
    fn until(&mut self, limit: u32, found: impl Fn(&ZoneEvent) -> bool) -> Option<u32> {
        (1..=limit).find(|_| self.tick().iter().any(&found))
    }

    fn global_cooldown(&self) -> u16 {
        self.zone
            .snapshot_for_player(1)
            .expect("projection")
            .viewer
            .global_cooldown
    }
}

fn started(ability: AbilityId) -> impl Fn(&ZoneEvent) -> bool {
    move |event| {
        matches!(*event,
            ZoneEvent::CastStarted { source: EntityRef::Player(1), ability: a, .. }
            | ZoneEvent::AbilityUsed { source: EntityRef::Player(1), ability: a, .. } if a == ability)
    }
}

fn blow(event: &ZoneEvent) -> bool {
    matches!(
        event,
        ZoneEvent::DamageDealt {
            source: EntityRef::Player(1),
            ..
        } | ZoneEvent::Miss {
            source: EntityRef::Player(1),
            ..
        }
    )
}

fn input_to_impact(rules: CombatRules) {
    println!("## Input to impact\n");
    println!(
        "Ticks on the zone's own clock, a press made just before a tick; add the round trip for hosted play.\n"
    );
    println!("| Action | Start | First blow |\n| --- | --- | --- |");
    let mut warden = Fighter::new(rules, 0, [0, -150]);
    warden.send(ZoneCommand::Swing {
        facing: SOUTH,
        aim: None,
    });
    let start = warden.until(5, |event| matches!(event, ZoneEvent::StrikeBegan { .. }));
    let hit = start.and_then(|start| warden.until(60, blow).map(|more| start + more));
    row("Warden standing sword strike", start, hit);
    let mut rogue = Fighter::new(rules, 4, [0, -120]);
    rogue.use_ability(SINISTER_STRIKE);
    let start = rogue.until(5, started(SINISTER_STRIKE));
    let hit = if start.is_some() { start } else { None };
    row("Rogue Sinister Strike (instant)", start, hit);
    let mut cleric = Fighter::new(rules, 5, [0, -800]);
    cleric.use_ability(SMITE);
    let start = cleric.until(5, started(SMITE));
    let hit = start.and_then(|start| cleric.until(300, blow).map(|more| start + more));
    row("Cleric Smite (2 s cast, 8 m)", start, hit);
    println!();
}

fn row(name: &str, start: Option<u32>, hit: Option<u32>) {
    let cell = |ticks: Option<u32>| {
        ticks.map_or_else(
            || "—".to_owned(),
            |ticks| format!("{ticks} ticks ({:.0} ms)", ms(f64::from(ticks))),
        )
    };
    println!("| {name} | {} | {} |", cell(start), cell(hit));
}

fn predicted_start(rules: CombatRules) {
    println!("## The predicted start\n");
    println!(
        "When a pressed Smite shows its cast bar and clip on the client. The prediction is the shared client model's (`ability_start`), fed the zone's own projection; without it the client waits for the zone's start to come back.\n"
    );
    let fighter = Fighter::new(rules, 5, [0, -800]);
    let projection = fighter.zone.snapshot_for_player(1).expect("projection");
    let content = content(rules, [0, -800]);
    let mut model = PredictedMovement::new(ZONE, Arc::clone(&content)).expect("prediction");
    model.enable_solo_combat(&content);
    model.reconcile_snapshot(&projection).expect("reconcile");
    model.observe_combat(&projection);
    let pressed = model.local_tick();
    model
        .sent(
            1,
            ZoneCommand::UseAbility {
                ability: SMITE.get(),
                target: None,
                facing: None,
            },
        )
        .expect("sent");
    let shown = model
        .predicted_start()
        .map_or(f64::NAN, |start| (start - pressed) as f64);
    println!("| Round trip | Predicted | Without prediction |\n| --- | --- | --- |");
    for rtt in [0., 50., 100., 150.] {
        println!(
            "| {rtt:.0} ms | {:.0} ms | {:.0} ms |",
            ms(shown),
            ms(1.) + rtt
        );
    }
    println!();
}

/// The tick (after the global cooldown ended) a second Sinister Strike pressed `before` ticks
/// before the end fires on; a refused press is pressed again every `repress` ticks.
fn queued_fire(rules: CombatRules, before: u16, repress: u32) -> Option<i64> {
    let mut rogue = Fighter::new(rules, 4, [0, -120]);
    rogue.use_ability(SINISTER_STRIKE);
    rogue.until(5, started(SINISTER_STRIKE))?;
    while rogue.global_cooldown() > before {
        rogue.tick();
    }
    let remaining = i64::from(rogue.global_cooldown());
    rogue.use_ability(SINISTER_STRIKE);
    let mut again = None;
    for tick in 1..=120_u32 {
        if again == Some(tick) {
            rogue.use_ability(SINISTER_STRIKE);
        }
        let events = rogue.tick();
        if events.iter().any(started(SINISTER_STRIKE)) {
            // The cooldown ran out during tick `remaining`; a press then fires on the next.
            return Some(i64::from(tick) - remaining - 1);
        }
        let refused = events.iter().any(|event| {
            matches!(
                event,
                ZoneEvent::Error {
                    code: mmorpg_core::ErrorCode::NotReady,
                    ..
                }
            )
        });
        if refused {
            again = Some(tick + repress);
        }
    }
    None
}

fn queued_input(rules: CombatRules) {
    let window = rules.queue_window_ticks;
    println!("## Queued input\n");
    println!(
        "A second Sinister Strike pressed shortly before the {:.0} ms global cooldown ends: how late it fires after the end. The queue window is {window} ticks ({:.0} ms). A refused press (outside the window, or without one) is pressed again every 100 ms (6 ticks).\n",
        ms(f64::from(GLOBAL_COOLDOWN_TICKS)),
        ms(f64::from(window))
    );
    println!(
        "Each row averages the six presses 0–83 ms apart that start there, so every phase of the 100 ms re-press is counted: mean and worst lateness.\n"
    );
    println!(
        "| Pressed before the end | With the queue | Without (re-pressed) |\n| --- | --- | --- |"
    );
    let cell = |rules: CombatRules, before: u16| {
        let late: Vec<i64> = (0..6)
            .filter_map(|phase| queued_fire(rules, before + phase, 6))
            .collect();
        if late.len() < 6 {
            return "—".to_owned();
        }
        let mean = late.iter().sum::<i64>() as f64 / late.len() as f64;
        let worst = late.iter().copied().max().unwrap_or(0);
        format!("+{:.0} ms (worst +{:.0})", ms(mean), ms(worst as f64))
    };
    for before in [30_u16, 19, 12, 6, 1] {
        println!(
            "| {:.0}–{:.0} ms | {} | {} |",
            ms(f64::from(before)),
            ms(f64::from(before + 5)),
            cell(rules, before),
            cell(CombatRules::NONE, before),
        );
    }
    println!();
}

/// Whether a Warden's standing strike facing south covers a wolf at `at`.
fn strike_meets(rules: CombatRules, at: [i32; 2]) -> bool {
    let mut warden = Fighter::new(rules, 0, at);
    warden.send(ZoneCommand::Swing {
        facing: SOUTH,
        aim: None,
    });
    for _ in 0..40 {
        for event in warden.tick() {
            if let ZoneEvent::AttackPerformed {
                source: EntityRef::Player(1),
                target,
            } = event
            {
                return target.is_some();
            }
        }
    }
    false
}

fn forgiveness(rules: CombatRules) {
    let off = |distance: f64, degrees: f64| {
        let radians = (180. + degrees).to_radians();
        [
            (distance * radians.sin()).round() as i32,
            (distance * radians.cos()).round() as i32,
        ]
    };
    let widest = |rules: CombatRules| {
        (0..=120)
            .take_while(|&degrees| strike_meets(rules, off(150., f64::from(degrees))))
            .last()
            .unwrap_or(0)
    };
    let farthest = |rules: CombatRules| {
        (20..=80)
            .map(|step| step * 5)
            .take_while(|&distance| strike_meets(rules, [0, -distance]))
            .last()
            .unwrap_or(0)
    };
    println!("## Melee forgiveness\n");
    println!(
        "A Warden's standing sword strike at a wolf: the widest angle off the facing it meets the wolf at 1.5 m, and the farthest straight ahead (wolf centre, 5 cm steps). Magnetism {:.1}°, reach tolerance {} cm.\n",
        f64::from(rules.magnetism_yaw) * 360. / 65_536.,
        rules.reach_tolerance_units
    );
    println!("| | Exact trace | Forgiven |\n| --- | --- | --- |");
    println!(
        "| Widest angle | {}° | {}° |",
        widest(CombatRules::NONE),
        widest(rules)
    );
    println!(
        "| Farthest reach | {} cm | {} cm |",
        farthest(CombatRules::NONE),
        farthest(rules)
    );
    println!();
}

fn hit_stop() {
    let feel = mmorpg_core::combat_feel();
    let [light, heavy] = feel.hit_stop_seconds;
    println!("## Hit-stop and feedback\n");
    println!(
        "Presentation only. Hit-stop {:.0}–{:.0} ms ({:.0}–{:.0} frames at 60 Hz), lightest weapon to heaviest; impact flash {:.0} ms; camera kick {:.0} cm and recoil {:.0} cm for the heaviest blow, settling over {:.0} ms; heavy hits {:+.1} dB, light {:+.1} dB. Reduced motion shows none of the motion.\n",
        light * 1_000.,
        heavy * 1_000.,
        light * 60.,
        heavy * 60.,
        feel.feedback.flash_seconds * 1_000.,
        feel.feedback.kick_metres * 100.,
        feel.feedback.recoil_metres * 100.,
        feel.feedback.settle_seconds * 1_000.,
        feel.heavy_gain_db,
        feel.light_gain_db,
    );
}

fn main() {
    let rules = mmorpg_core::combat_feel().rules;
    println!("# Combat feel report (#1764)\n");
    println!(
        "`cargo run -p mmorpg-client-model --example combat-feel-report`, from `content/feel/combat.json`.\n"
    );
    input_to_impact(rules);
    predicted_start(rules);
    queued_input(rules);
    forgiveness(rules);
    hit_stop();
}
