//! Destructible structures (#305): a blast breaks walls and the deck resting on them falls,
//! a broken wall leaves its rubble blocker, a shot chips a piece, pieces regrow on their
//! site's timer, a player's free repair speeds that up, and a restored zone continues exactly.
use crate::support;

use std::sync::Arc;

use mmorpg_core::ability::ids;
use mmorpg_core::{
    CreatureId, EntityRef, PieceId, PieceStage, PieceView, ZoneCommand, ZoneContent, ZoneSimulation,
};
use support::solo::{Solo, solo};
use support::{arena, props};

const ARCANIST: u8 = 2;
const RANGER: u8 = 1;
/// Spawn slots lie along +X and +Z, so the post stands toward −Z.
const SOUTH: u16 = 32_768;

/// The yaw facing `(x, z)` from the origin.
fn yaw(x: f64, z: f64) -> u16 {
    let turn = x.atan2(z) / std::f64::consts::TAU * 65_536.0;
    u16::try_from((turn.round() as i64).rem_euclid(65_536)).unwrap()
}

/// Flat ground, a sturdy neutral boar 14.5 m south between two weak walls and a deck on both.
fn content(regrowth_ticks: u32) -> Arc<ZoneContent> {
    let rubble = Some(([-300, 20, -1_450], [40, 20, 150]));
    Arc::new(props::watch_post(Vec::new(), regrowth_ticks, rubble))
}

solo!(Player);

impl Player {
    fn new(content: Arc<ZoneContent>, class: u8) -> Self {
        Self(Solo::hero(content, class, 6, None, SOUTH).charged())
    }

    fn pieces(&self) -> Vec<PieceView> {
        self.zone.snapshot_for_player(1).unwrap().pieces
    }

    fn health(&self, piece: u32) -> u32 {
        self.zone
            .snapshot()
            .unwrap()
            .pieces
            .iter()
            .find(|record| record.piece == PieceId::new(piece))
            .unwrap()
            .health
    }

    fn blast_the_boar(&mut self) {
        self.send(ZoneCommand::UseAbility {
            ability: ids::FIRE_BLAST.get(),
            target: Some(EntityRef::Creature(CreatureId::new(1))),
            facing: None,
        });
        self.ticks(mmorpg_core::golden::t30(50));
    }
}

fn view(piece: u32, stage: PieceStage) -> PieceView {
    PieceView {
        piece: PieceId::new(piece),
        stage,
    }
}

#[test]
fn a_blast_breaks_the_walls_the_deck_falls_and_rubble_stays() {
    let mut arcanist = Player::new(content(9_000), ARCANIST);
    assert!(arcanist.pieces().is_empty(), "every piece starts intact");
    arcanist.blast_the_boar();
    assert_eq!(
        arcanist.pieces(),
        [
            view(1, PieceStage::Destroyed),
            view(2, PieceStage::Destroyed),
            view(3, PieceStage::Destroyed)
        ],
        "both walls broke and the deck resting on them fell"
    );
    // Restored from its canonical snapshot, the broken post stays broken.
    let restored = ZoneSimulation::from_snapshot(
        arcanist.zone.snapshot().unwrap(),
        Arc::clone(arcanist.zone.content()),
    )
    .unwrap();
    assert_eq!(
        restored.snapshot().unwrap(),
        arcanist.zone.snapshot().unwrap()
    );
}

#[test]
fn a_shot_chips_a_piece() {
    let mut ranger = Player::new(content(9_000), RANGER);
    // The boar between the walls would draw the shot's aim (#884): it wanders off east first.
    let mut state = ranger.zone.snapshot().unwrap();
    state.creatures[0].position[0] = 3_000.0;
    ranger.zone = ZoneSimulation::from_snapshot(state, Arc::clone(ranger.zone.content())).unwrap();
    // Aimed Shot with no unit in its cone flies along the facing; turn toward the east wall's face.
    ranger.send(arena::stand(yaw(280.0, -1_450.0)));
    ranger.send(ZoneCommand::UseAbility {
        ability: ids::AIMED_SHOT.get(),
        target: None,
        facing: None,
    });
    ranger.ticks(mmorpg_core::golden::t30(40));
    assert_eq!(ranger.health(2), 7, "the arrow chipped the east wall");
    // Seven of ten is still above two thirds: intact, so not projected.
    assert!(ranger.pieces().is_empty());
    assert_eq!(PieceStage::of(6, 10), PieceStage::Damaged);
}

#[test]
fn pieces_regrow_on_their_timer_and_repair_speeds_that_up() {
    let regrow = |repair: bool| {
        let mut arcanist = Player::new(content(300), ARCANIST);
        arcanist.blast_the_boar();
        assert_eq!(arcanist.health(2), 0);
        if repair {
            // Walk up to the east wall and repair it.
            arcanist.send(arena::walk(yaw(471.0, -1_168.0)));
            arcanist.ticks(mmorpg_core::golden::t30(60));
            arcanist.send(arena::stand(SOUTH));
            arcanist.ticks(1);
            arcanist.send(ZoneCommand::Repair {
                piece: Some(PieceId::new(2)),
            });
        }
        let mut ticks = 0;
        while arcanist.health(2) == 0 {
            arcanist.ticks(1);
            ticks += 1;
            assert!(ticks < 400, "the wall regrew");
        }
        // The deck regrows once a wall stands again.
        arcanist.ticks(mmorpg_core::golden::t30(2));
        (ticks, arcanist.health(3))
    };
    let (alone, deck) = regrow(false);
    assert_eq!(deck, 10, "the deck regrew on its wall");
    let (repaired, _) = regrow(true);
    assert!(
        repaired * 2 < alone,
        "repairing regrows it much sooner: {repaired} vs {alone}"
    );
}

#[cfg(feature = "physics-ab")]
#[test]
fn a_fixed_world_blast_has_identical_piece_health_on_both_backends() {
    use mmorpg_core::physics::{Backend, using_backend};
    let results = [Backend::Engine, Backend::Rapier].map(|backend| {
        using_backend(backend, || {
            let original = content(9000);
            let pieces = original
                .pieces()
                .iter()
                .cloned()
                .map(|mut piece| {
                    piece.health = 100;
                    piece
                })
                .collect();
            let sites = original.sites().to_vec();
            let content = Arc::new(
                Arc::unwrap_or_clone(original)
                    .with_structures(sites, pieces)
                    .unwrap(),
            );
            let mut player = Player::new(content, ARCANIST);
            player.send(arena::stand(yaw(-300.0, -1450.0)));
            player.send(ZoneCommand::UseAbility {
                ability: ids::FIRE_BLAST.get(),
                target: None,
                facing: None,
            });
            player.ticks(120);
            player.zone.snapshot().unwrap().pieces
        })
    });
    assert_eq!(results[0], results[1]);
    assert!(results[0].iter().any(|piece| piece.health < 100));
}
