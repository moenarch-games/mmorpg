//! Hit reactions (#1627, Atlas 5.2.i1627): how a struck body reacts, owned by the zone like
//! every other outcome so each viewer draws the same reaction and the hurt volumes follow it.
//!
//! - **Flinch.** An ordinary hit: the light hit to the side the blow came from.
//! - **Stagger.** A critical hit: the heavy hit from the front.
//! - **Knockback** and **shove.** A forced move (Atlas 5.2.72) throws the whole body: a bash,
//!   blast, charge or leap knocks it back, a large creature's step, butt, stomp or smash shoves
//!   it round.
//!
//! Each runs for a fixed number of ticks ([`HitReaction::ticks`]): the length of the clip the
//! clients draw for it on the struck body's plan, measured with its hurt track
//! ([`crate::hurt::reaction_ticks`]): the humanoid's, or a beast's own (#1672, Atlas
//! 5.2.i1672). A knockback's travel is the forced move's.
//!
//! **Holds** (owner decision, Atlas 5.2.i1627-3, superseding 5.2.i679-2 for these): a flinch
//! leaves the unit's actions alone; a stagger interrupts a cast, channel, swing or strike in
//! progress and locks the unit's actions for [`STAGGER_LOCKOUT_TICKS`]; a thrown body loses
//! its cast or strike too and can neither act nor move until it is back up, the get-up its
//! clip shows on its plan ([`HitReaction::hold_ticks`]).

use crate::hurt::BodyPlan;

/// How a struck body reacts.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, strum::VariantArray)]
pub enum HitReaction {
    /// An ordinary hit from the body's left (+X in its own frame).
    FlinchLeft,
    /// An ordinary hit from the body's right.
    FlinchRight,
    /// A critical hit.
    Stagger,
    /// A bash, blast, charge or leap's forced move.
    Knockback,
    /// A large creature's shove, butt, stomp or smash.
    Shove,
}

impl HitReaction {
    /// The wire and canonical code.
    #[must_use]
    pub const fn code(self) -> u8 {
        match self {
            Self::FlinchLeft => 0,
            Self::FlinchRight => 1,
            Self::Stagger => 2,
            Self::Knockback => 3,
            Self::Shove => 4,
        }
    }

    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        Some(match code {
            0 => Self::FlinchLeft,
            1 => Self::FlinchRight,
            2 => Self::Stagger,
            3 => Self::Knockback,
            4 => Self::Shove,
            _ => return None,
        })
    }

    /// An ordinary hit's flinch, toward the side the blow came from.
    #[must_use]
    pub const fn flinch(left: bool) -> Self {
        if left {
            Self::FlinchLeft
        } else {
            Self::FlinchRight
        }
    }

    /// How hard the reaction is: a flinch 0, a stagger 1, a thrown body 2.
    #[must_use]
    pub const fn weight(self) -> u8 {
        match self {
            Self::FlinchLeft | Self::FlinchRight => 0,
            Self::Stagger => 1,
            Self::Knockback | Self::Shove => 2,
        }
    }

    /// Whether this reaction takes over from a `running` one: at least as hard. A flinch never
    /// cuts a stagger or a thrown body short; a new blow of the same weight starts it over.
    #[must_use]
    pub const fn replaces(self, running: Self) -> bool {
        self.weight() >= running.weight()
    }

    /// A forced move throws the whole body, whatever it was doing; a flinch or stagger moves it
    /// all only while it stands, and the upper body alone on the move (Atlas 6.6.2).
    #[must_use]
    pub const fn throws(self) -> bool {
        self.weight() == 2
    }

    /// How many ticks the reaction runs on a `plan` body: its clip's length as the clients draw
    /// it, a beast's its own (#1672).
    #[must_use]
    pub const fn ticks(self, plan: BodyPlan) -> u16 {
        crate::hurt::reaction_ticks(plan, self)
    }

    /// Whether the reaction cuts the unit's action in progress short (Atlas 5.2.i1627-3): a
    /// stagger or a thrown body ends a cast, channel, swing or strike; a flinch never does.
    #[must_use]
    pub const fn interrupts(self) -> bool {
        self.weight() >= 1
    }

    /// How many ticks from the blow the reaction holds the unit's actions (Atlas 5.2.i1627-3):
    /// none for a flinch, [`STAGGER_LOCKOUT_TICKS`] for a stagger, and a thrown body until it
    /// is back on its feet, the get-up its clip shows on a `plan` body
    /// ([`crate::hurt::get_up_ticks`]): a beast its own (#1672).
    #[must_use]
    pub const fn hold_ticks(self, plan: BodyPlan) -> u16 {
        match self {
            Self::FlinchLeft | Self::FlinchRight => 0,
            Self::Stagger => STAGGER_LOCKOUT_TICKS,
            Self::Knockback | Self::Shove => crate::hurt::get_up_ticks(plan, self),
        }
    }

    /// Whether the hold also stops the unit's own movement: a thrown body's does until it is
    /// up; a stagger's lockout leaves the legs free.
    #[must_use]
    pub const fn holds_movement(self) -> bool {
        self.throws()
    }
}

/// A stagger's lockout after it interrupts (Atlas 5.2.i1627-3): 0.3 s.
pub const STAGGER_LOCKOUT_TICKS: u16 = sim_foundation::ticks_from_ms(300);

#[cfg(test)]
mod tests {
    use super::{BodyPlan, HitReaction};
    use strum::VariantArray;

    #[test]
    fn codes_round_trip_and_harder_reactions_win() {
        for &reaction in HitReaction::VARIANTS {
            assert_eq!(HitReaction::from_code(reaction.code()), Some(reaction));
            for &plan in BodyPlan::VARIANTS {
                assert!(reaction.ticks(plan) > 0, "{plan:?} {reaction:?}");
                // A thrown body is held no longer than its reaction runs.
                assert!(
                    reaction.hold_ticks(plan) <= reaction.ticks(plan),
                    "{plan:?}"
                );
            }
        }
        assert_eq!(HitReaction::from_code(5), None);
        assert!(HitReaction::Stagger.replaces(HitReaction::FlinchLeft));
        assert!(HitReaction::FlinchRight.replaces(HitReaction::FlinchLeft));
        assert!(!HitReaction::FlinchLeft.replaces(HitReaction::Stagger));
        assert!(HitReaction::Shove.replaces(HitReaction::Knockback));
        assert!(!HitReaction::Stagger.replaces(HitReaction::Knockback));
    }
}
