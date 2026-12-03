//! Deterministic work of the shared hosted movement predictor. Nothing is timed.

use mmorpg_client_model::prediction::PredictedMovement;
use mmorpg_core::{ZoneCommand, ZoneId, greyhaven_vale};
use serde_json::json;

fn main() {
    let samples = [3, 6, 9, 180].map(|pending_ticks| {
        let mut prediction =
            PredictedMovement::new(ZoneId::new(1), greyhaven_vale::content()).unwrap();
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
        let replayed = prediction.reconcile(0, centre, [0; 3], facing).unwrap();
        prediction.step().unwrap();
        json!({
            "dimensions": {"pending_ticks": pending_ticks},
            "metrics": {"physics_ticks": replayed + 1}
        })
    });
    println!(
        "{}",
        json!({
            "operations": [{"id": "own-movement-prediction", "samples": samples}]
        })
    );
}
