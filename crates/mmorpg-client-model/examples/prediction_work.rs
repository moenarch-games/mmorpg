//! Deterministic work of the shared hosted movement predictor. Nothing is timed.

use mmorpg_client_model::prediction::PredictedMovement;
use mmorpg_core::{ZoneCommand, ZoneId};
use mmorpg_greyhaven::greyhaven_vale::{self, units::templates::TIMBER_WOLF};
use serde_json::json;

// Keep exercising the earlier directed-strike predictor on its own rules.
fn solo_work() -> serde_json::Value {
    let arena = mmorpg_greyhaven::sandbox::content(&[]).unwrap();
    let content = std::sync::Arc::new(
        arena
            .as_ref()
            .clone()
            .with_player_combat(mmorpg_core::PlayerCombatPolicy::Safe),
    );
    let mut prediction =
        PredictedMovement::new(mmorpg_core::sandbox::ZONE_ID, content.clone()).unwrap();
    use mmorpg_core::{
        ClassChoice, CreatureId, EntityKind, EntityRef, MeleeStance, PlayerClass, ResourceKind,
        ResourceView, Sex, WeaponFamily, ZoneEvent, ZoneSimulation,
    };
    let mut zone =
        ZoneSimulation::with_content(mmorpg_core::sandbox::ZONE_ID, content.clone()).unwrap();
    zone.add_player(1).unwrap();
    let mut snapshot = zone.snapshot_for_player(1).unwrap();
    let own = &mut snapshot.entities[0];
    own.flags.weapon = Some(WeaponFamily::Sword);
    let at = own.position;
    snapshot.viewer.class = Some(ClassChoice {
        class: PlayerClass::Warden,
        sex: Sex::Male,
    });
    snapshot.viewer.resource = Some(ResourceView {
        kind: ResourceKind::Rage,
        value: 50,
        max: 100,
    });
    snapshot.viewer.stance = Some(MeleeStance::Planted);
    snapshot.viewer.training = None;
    snapshot.viewer.target = Some(EntityRef::Creature(CreatureId::new(108)));
    snapshot.entities.truncate(1);
    let mut wolf = snapshot.entities[0].clone();
    wolf.kind = EntityKind::Creature;
    wolf.id = 108;
    wolf.appearance = TIMBER_WOLF.get();
    wolf.flags.attackable = true;
    wolf.position = [at[0], at[1] - 30, at[2] + 110];
    snapshot.entities.push(wolf);
    snapshot.events.resize(
        mmorpg_core::MAX_EVENTS_PER_PLAYER,
        ZoneEvent::AttackPerformed {
            source: EntityRef::Creature(CreatureId::new(108)),
            target: None,
        },
    );
    prediction.enable_solo_combat(&content);
    prediction.observe_combat(&snapshot);
    prediction
        .sent(
            2,
            ZoneCommand::DirectedStrike {
                ability: mmorpg_core::ability::ids::HEROIC_STRIKE.get(),
                facing: 0,
                aim: mmorpg_core::StrikeAim::new(
                    mmorpg_core::StrikeSide::Centre,
                    mmorpg_core::StrikeHeight::Low,
                ),
            },
        )
        .unwrap();
    let overlay_values = prediction.combat_overlay().components().len();
    let timing = content.timed_combat().unwrap();
    for _ in 0..(timing.startup_ticks() + timing.active_ticks()) {
        prediction.step().unwrap();
    }
    let work = prediction.solo_combat_work();
    json!({
        "combat_entities_checked": work.entities_checked,
        "combat_events_checked": work.events_checked,
        "combat_contacts_tested": work.contacts_tested,
        "combat_overlay_values": overlay_values
    })
}

fn main() {
    // The workload runs on Greyhaven's rules (#1633).
    mmorpg_greyhaven::install();
    let samples = [3, 6, 9, 180].map(|pending_ticks| {
        let content = greyhaven_vale::content();
        let mut prediction = PredictedMovement::new(ZoneId::new(1), content.clone()).unwrap();
        let (centre, facing) = prediction.position().unwrap();
        #[allow(clippy::cast_possible_truncation)]
        let centre = centre.map(|axis| axis.round() as i32);
        prediction
            .sent(
                1,
                ZoneCommand::Move {
                    forward: 1,
                    strafe: 0,
                    facing,
                },
            )
            .unwrap();
        for _ in 0..pending_ticks {
            prediction.step().unwrap();
        }
        let replayed = prediction
            .reconcile(0, centre, [0; 3], facing, mmorpg_core::Footing::STILL)
            .unwrap();
        prediction.step().unwrap();
        let mut metrics = solo_work();
        // Reconcile an actual held slot after replay. A level view requires a downward probe.
        let mut zone = mmorpg_core::ZoneSimulation::with_content(ZoneId::new(1), content).unwrap();
        zone.add_player(1).unwrap();
        zone.apply_command(
            1,
            1,
            ZoneCommand::ChooseClass {
                class: mmorpg_core::PlayerClass::Arcanist.code(),
                sex: 0,
            },
        )
        .unwrap();
        zone.advance_tick().unwrap();
        let aim = mmorpg_core::FightAim {
            yaw: facing,
            pitch: 0,
        };
        zone.apply_command(
            1,
            2,
            ZoneCommand::Fight {
                input: mmorpg_core::FightInput::Place(2),
                aim,
            },
        )
        .unwrap();
        zone.advance_tick().unwrap();
        prediction
            .reconcile_snapshot(&zone.snapshot_for_player(1).unwrap())
            .unwrap();
        let (_, _, rays) = prediction.placement_preview(aim).expect("held Flamestrike");
        metrics["placement_rays"] = json!(rays);
        metrics["physics_ticks"] = json!(replayed + 1);
        json!({
            "dimensions": {"pending_ticks": pending_ticks},
            "metrics": metrics
        })
    });
    println!(
        "{}",
        json!({
            "operations": [{"id": "own-movement-prediction", "samples": samples}]
        })
    );
}
