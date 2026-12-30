//! Replicated modular structure stages and disposable cosmetic transitions (#306).
//! No local health, support, repair timer, debris collision or gameplay prediction.
//! A piece is laid from the `greyhaven-workings` kit's boards ([`crate::units::workings`]),
//! stretched to its courses; a seal is the kit's carved stone.
use crate::Draw;
use crate::geometry::metres;
use crate::units::kit::{Frame, Resources, qa, qm};
use crate::units::workings::{self, Pieces};
use mmorpg_core::{PieceId, PieceStage, PieceView, StructurePiece};
use std::{collections::BTreeMap, f64::consts::FRAC_PI_2};

#[derive(Clone, Copy)]
struct Seen {
    stage: PieceStage,
    changed: f64,
}

/// One client-local presenter. Recreate it after a world/interest reset to snap to current state.
pub struct Structures {
    pieces: Vec<StructurePiece>,
    seen: BTreeMap<PieceId, Seen>,
    ground: BTreeMap<PieceId, f64>,
}
impl Structures {
    #[must_use]
    pub fn new(pieces: &[StructurePiece]) -> Self {
        Self {
            pieces: pieces.to_vec(),
            seen: BTreeMap::new(),
            ground: pieces.iter().map(|piece| (piece.id, 0.0)).collect(),
        }
    }

    /// Lift authored pieces and rubble by the same presentation relief as units.
    #[must_use]
    pub fn on_scenery(pieces: &[StructurePiece], scenery: &mmorpg_scenery::Scenery) -> Self {
        let mut pieces = pieces.to_vec();
        for piece in &mut pieces {
            piece.position[1] += scenery.height_at(piece.position[0], piece.position[2]);
            if let Some((position, _)) = &mut piece.rubble {
                position[1] += scenery.height_at(position[0], position[2]);
            }
        }
        let mut presenter = Self::new(&pieces);
        presenter.ground = pieces
            .iter()
            .map(|piece| {
                (
                    piece.id,
                    metres(scenery.height_at(piece.position[0], piece.position[2])),
                )
            })
            .collect();
        presenter
    }

    /// [`Self::frame`] while the client does not draw the kit: every board as its named box.
    #[must_use]
    pub fn stand_ins(
        &mut self,
        views: &[PieceView],
        seconds: f64,
        viewer: Option<[f64; 3]>,
        reduced_motion: bool,
    ) -> Vec<Draw> {
        let (mut draws, mut pieces) = (Vec::new(), Vec::new());
        self.frame(
            &mut Pieces {
                resources: &mut Resources::default(),
                drawn: false,
                draws: &mut draws,
                pieces: &mut pieces,
            },
            views,
            seconds,
            viewer,
            reduced_motion,
        );
        draws
    }

    /// `views` is the latest complete projection (intact pieces are omitted). Clock is cosmetic.
    /// A cold first frame snaps; only observed state changes emit debris/rebuild motion.
    pub(crate) fn frame(
        &mut self,
        pieces: &mut Pieces<'_>,
        views: &[PieceView],
        seconds: f64,
        viewer: Option<[f64; 3]>,
        reduced_motion: bool,
    ) {
        let seconds = if seconds.is_finite() {
            seconds.max(0.0)
        } else {
            0.0
        };
        for piece in &self.pieces {
            let stage = views
                .iter()
                .find(|v| v.piece == piece.id)
                .map_or(PieceStage::Intact, |v| v.stage);
            let entry = self.seen.entry(piece.id).or_insert(Seen {
                stage,
                changed: f64::NEG_INFINITY,
            });
            if entry.stage != stage {
                *entry = Seen {
                    stage,
                    changed: seconds,
                };
            }
            let age = (seconds - entry.changed).max(0.0);
            let p = piece.position.map(metres);
            let h = piece.half_extents.map(metres);
            // A seal's stone (#1019) sinks whole into the floor as it opens and rises as it
            // closes, over a second; it never breaks into planks or debris.
            if piece.material.is_stone() {
                let motion = if reduced_motion {
                    1.0
                } else {
                    (age / 1.0).min(1.0)
                };
                let sunk = if stage == PieceStage::Destroyed {
                    motion
                } else {
                    1.0 - motion
                };
                if sunk < 1.0 {
                    seal(pieces, piece.id, [p[0], p[1] - sunk * 2.0 * h[1], p[2]], h);
                }
                continue;
            }
            let roof = h[1] < h[0].min(h[2]);
            let inside = roof
                && viewer.is_some_and(|v| {
                    (v[0] - p[0]).abs() < h[0] && (v[2] - p[2]).abs() < h[2] && v[1] < p[1]
                });
            let rebuilding = stage == PieceStage::Intact && age < 0.6 && !reduced_motion;
            if stage != PieceStage::Destroyed && !inside {
                // Authored timber courses: stable, pre-cut segments for every damage stage.
                for plank in 0..7 {
                    if stage == PieceStage::Crumbling && plank % 3 == 1 {
                        continue;
                    }
                    let f = (f64::from(plank) + 0.5) / 7.0;
                    let damaged = stage != PieceStage::Intact;
                    let half = if roof {
                        [h[0] / 7.0 * 0.95, h[1], h[2]]
                    } else {
                        [h[0], h[1] / 7.0 * 0.92, h[2]]
                    };
                    let mut at = p;
                    let axis = if roof { 0 } else { 1 };
                    at[axis] += (f * 2.0 - 1.0) * h[axis];
                    if rebuilding {
                        at[1] -= (1.0 - age / 0.6) * (0.3 + f * 0.3);
                    }
                    let angle = if damaged {
                        (f - 0.5)
                            * if stage == PieceStage::Crumbling {
                                0.13
                            } else {
                                0.035
                            }
                    } else {
                        0.0
                    };
                    board(pieces, piece.id, plank, at, half, angle, 1.0);
                }
            }
            if stage == PieceStage::Destroyed {
                // The one gameplay rubble blocker is drawn exactly where content specifies it.
                if let Some((position, extents)) = piece.rubble {
                    let (at, half) = (position.map(metres), extents.map(metres));
                    board(pieces, piece.id, 20, at, half, 0.0, 1.0);
                }
                if age < 2.0 && !reduced_motion {
                    for shard in 0..8 {
                        let angle = f64::from(shard) * 2.399;
                        let travel = age.min(1.2);
                        let ground = self.ground[&piece.id];
                        let at = [
                            p[0] + angle.cos() * travel * 1.4,
                            (p[1] + travel * 1.5 - 4.0 * travel * travel).max(ground + 0.08),
                            p[2] + angle.sin() * travel * 1.4,
                        ];
                        #[allow(clippy::cast_possible_truncation)]
                        let fade = ((2.0 - age) / 0.4).clamp(0.02, 1.0) as f32;
                        let turn = angle + travel * 3.0;
                        board(
                            pieces,
                            piece.id,
                            30 + shard,
                            at,
                            [0.34, 0.09, 0.03],
                            turn,
                            fade,
                        );
                    }
                }
            }
        }
    }
}

/// A seal's carved stone about `at`, its carving on the wide faces.
fn seal(pieces: &mut Pieces<'_>, piece: PieceId, at: [f64; 3], half: [f64; 3]) {
    let (turn, scale) = if half[0] < half[2] {
        (FRAC_PI_2, [half[2], half[1], half[0]])
    } else {
        (0., half)
    };
    pieces.scaled(
        || format!("structure:{}:0", piece.get()),
        workings::SEAL_STONE,
        Frame {
            p: at,
            q: qa(1, turn),
        },
        scale,
        1.,
    );
}

/// One board of half extents `half` about `at`, leaning `angle` radians; `fade` of it shows. Its
/// grain runs along its longest side.
fn board(
    pieces: &mut Pieces<'_>,
    piece: PieceId,
    part: u32,
    at: [f64; 3],
    half: [f64; 3],
    angle: f64,
    fade: f32,
) {
    let lean = qm(qa(1, angle * 0.3), qa(2, angle));
    let (q, scale) = if half[2] > half[0] && half[2] > half[1] {
        (qm(lean, qa(1, FRAC_PI_2)), [half[2], half[1], half[0]])
    } else {
        (lean, half)
    };
    pieces.scaled(
        || format!("structure:{}:{part}", piece.get()),
        if part % 3 == 1 {
            workings::BOARD_B
        } else {
            workings::BOARD_A
        },
        Frame { p: at, q },
        scale,
        fade,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn projection_changes_drive_bounded_debris_and_rebuild_without_cold_replay() {
        let pieces = mmorpg_greyhaven::greyhaven_vale::watch_post();
        let destroyed = [PieceView {
            piece: pieces[0].id,
            stage: PieceStage::Destroyed,
        }];
        let mut presenter = Structures::new(&pieces);
        let initial = presenter.stand_ins(&destroyed, 0.0, None, false);
        assert!(
            initial
                .iter()
                .all(|draw| !draw.id.starts_with("structure:1:3")),
            "cold restore does not replay debris"
        );
        let _ = presenter.stand_ins(&[], 1.0, None, false);
        let debris = presenter.stand_ins(&destroyed, 2.0, None, false);
        assert_eq!(
            debris
                .iter()
                .filter(|draw| draw.id.starts_with("structure:1:3"))
                .count(),
            8
        );
        let settled = presenter.stand_ins(&destroyed, 5.0, None, false);
        assert!(
            settled
                .iter()
                .all(|draw| !draw.id.starts_with("structure:1:3"))
        );
        assert!(
            settled.iter().any(|draw| draw.id == "structure:1:20"),
            "authoritative rubble remains"
        );
        let restoring = presenter.stand_ins(&[], 6.0, None, false);
        let restored = presenter.stand_ins(&[], 7.0, None, false);
        assert_ne!(restoring[0].model, restored[0].model);
    }
    #[test]
    fn missing_deck_stays_missing_and_roof_cutaway_only_hides_standing_deck() {
        let pieces = mmorpg_greyhaven::greyhaven_vale::watch_post();
        let mut presenter = Structures::new(&pieces);
        let viewer = Some([-35.0, 0.0, -117.0]);
        let inside = presenter.stand_ins(&[], 0.0, viewer, true);
        assert!(
            inside
                .iter()
                .all(|draw| !draw.id.starts_with("structure:3:"))
        );
        let absent = presenter.stand_ins(
            &[PieceView {
                piece: PieceId::new(3),
                stage: PieceStage::Destroyed,
            }],
            1.0,
            None,
            true,
        );
        assert!(
            absent
                .iter()
                .all(|draw| !draw.id.starts_with("structure:3:"))
        );
    }
}
