//! Arcade cleave reactions (#1802, Atlas 5.2.i1802): how a body a sword strike carves through
//! reacts, by the strike table's reaction class and the direction its blade cuts.
//!
//! The ordinary hit reaction (#1627) runs first: a flinch toward the blow's side, a stagger on
//! a critical. Then the strike's row asks for more:
//!
//! - **Flinch**: nothing more.
//! - **Stagger**: the body staggers, cutting its action in progress short.
//! - **Knockback** and **launch**: the body is thrown along the cut, through the forced-move
//!   path (Atlas 5.2.72) like every other knockback: deterministic, stopped by walls, followed by
//!   a second's immunity so nobody is juggled. A forehand carries it to the striker's left, a
//!   backhand to its right, an overhead or a thrust straight away; a launch throws it further.
//! - A large creature (#297) shrugs all of it off: only the ordinary flinch or critical stagger.
//! - A unit casting or channelling keeps its cast: breaking one stays the interrupts' (Shield Bash).

//!
//! Only a blow that landed reacts (it took health, or a practice hit counted); a dead body
//! falls as its presentation draws it.

use crate::{EntityRef, HitReaction, PlayerId, ZoneSimulation};
use sim_combat::melee::{ReactionClass, StrikeRow};

impl ZoneSimulation {
    /// `player_id`'s strike of `row`, facing `facing`, landed on `target`: its row's reaction.
    pub(crate) fn cleave_reaction(
        &mut self,
        player_id: PlayerId,
        target: EntityRef,
        row: StrikeRow,
        facing: u16,
    ) {
        if !self.unit_alive_now(target) || self.is_prop(target) {
            return;
        }
        let large = match target {
            EntityRef::Creature(id) => Self::creature_content(&self.content.clone(), id)
                .is_ok_and(|(_, template)| template.is_large()),
            _ => false,
        };
        // A cast or channel stays the interrupts' to break (Shield Bash, #157): a telegraphed
        // special the blade lands on keeps winding up.
        let casting = match target {
            EntityRef::Creature(id) => self.creatures.get(&id).is_some_and(|c| c.cast.is_some()),
            EntityRef::Player(id) => self.players.get(&id).is_some_and(|p| p.cast.is_some()),
            EntityRef::Npc(_) | EntityRef::Minion(_) => false,
        };
        let source = EntityRef::Player(player_id);
        match row.reaction {
            _ if casting => {}
            // A large creature (#297) shrugs the blade off: a chain of sword strikes must never lock
            // a brute or a boss out of its own attacks.
            _ if large => {}
            ReactionClass::Flinch => {}
            ReactionClass::Stagger => self.stagger(target, source),
            reaction @ (ReactionClass::Knockback | ReactionClass::Launch) => {
                let direction = cut_direction(row, facing);
                self.tick_work.cleave_throws += 1;
                self.knock_back(
                    target,
                    direction,
                    reaction.throw_units(),
                    Some(player_id),
                    HitReaction::Knockback,
                );
            }
        }
    }
}

/// An accepted strike victim. A jumping area slam has no blade/capsule witness.
#[derive(Clone, Copy, Debug)]
pub(crate) struct StrikeVictim {
    pub(crate) target: EntityRef,
    event: Option<crate::ZoneEvent>,
}

impl StrikeVictim {
    pub(crate) const fn slam(target: EntityRef) -> Self {
        Self {
            target,
            event: None,
        }
    }

    /// Encodes the accepted trace's witness, without placing the body or blade again.
    pub(crate) fn blade(
        player_id: PlayerId,
        target: EntityRef,
        centre: crate::physics::Vec3i,
        facing: u16,
        witness: (sim_combat::hurt::SegmentContact, [i32; 3]),
    ) -> Self {
        let contact = crate::BladeContact::from_witness(centre, facing, witness);
        Self {
            target,
            event: Some(contact.event(player_id, target)),
        }
    }
}

impl ZoneSimulation {
    /// Announces a landed blow's contact (#1817) to the striker, the struck unit and those
    /// watching.
    pub(crate) fn announce_contact(&mut self, hit: StrikeVictim) {
        if let Some(event @ crate::ZoneEvent::StrikeContact { source, target, .. }) = hit.event {
            self.notify_units([Some(source), Some(target)], event);
        }
    }
}

/// The XZ direction a strike of `row` facing `facing` throws a body (Q16 components, not
/// normalised): straight ahead, carried toward the striker's left or right by the cut's
/// sideways share.
#[must_use]
pub fn cut_direction(row: StrikeRow, facing: u16) -> [i64; 2] {
    let (fx, fz) = crate::trig::direction(facing);
    // Yaw 0 faces +Z with its left at +X: the left is the facing turned a quarter clockwise.
    let (lx, lz) = (fz, -fx);
    let across = row.cut.across().map_or(0, |[left, _]| left);
    // Ahead weighs 0.6 against the cut's full sideways share, in thousandths.
    let ahead = 600;
    [
        i64::from(fx) * ahead + i64::from(lx) * i64::from(across),
        i64::from(fz) * ahead + i64::from(lz) * i64::from(across),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim_combat::melee::{Cell, StrikeId, sword_strike};

    #[test]
    fn a_forehand_throws_left_a_backhand_right_an_overhead_ahead() {
        // Facing +Z (yaw 0), the striker's left is +X.
        let row = |id| sword_strike(id);
        let forehand = cut_direction(row(StrikeId::Directed(Cell { height: 1, side: 0 })), 0);
        assert!(forehand[0] > 0 && forehand[1] > 0, "{forehand:?}");
        let backhand = cut_direction(row(StrikeId::Basic(crate::StrikeVariant::Second)), 0);
        assert!(backhand[0] < 0 && backhand[1] > 0, "{backhand:?}");
        let overhead = cut_direction(row(StrikeId::Basic(crate::StrikeVariant::Finisher)), 0);
        assert_eq!(overhead[0], 0);
        assert!(overhead[1] > 0);
    }
}
