//! When the viewer's target strikes next (#1770, Atlas 5.2.i1770): whether the viewer's cast
//! finishes in time to dodge it.
//!
//! The zone tells observers when a beast begins an attack and how many ticks its blow lands
//! after (`CreatureAttackBegan`), and when a creature begins a cast and how long it runs
//! (`CastStarted`). The clock keeps, per creature, the tick that blow or cast lands on, and
//! forgets it once it passed, the cast was interrupted or the creature died. The cast bar asks
//! it whether the viewer's own cast finishes at least [`DODGE_LEAD_TICKS`] before its target's
//! pending blow lands, so a caster learns when a cast is safe to finish and still step or roll
//! away; otherwise the bar marks where the blow lands. The zone alone decides the blow: this
//! only reads the timing it already sent, and movement still cancels a cast.

use std::collections::BTreeMap;

use mmorpg_core::{EntityRef, ZoneEvent, ZoneSnapshot};

/// A cast must finish this long before the blow lands to count as safe: time to start a dodge
/// roll or a step out of reach (0.25 s).
pub const DODGE_LEAD_TICKS: u64 = mmorpg_core::ticks_from_ms(250) as u64;

/// How the viewer's running cast meets its target's pending blow.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CastTiming {
    /// The cast finishes with time to dodge before the blow lands.
    Safe,
    /// The blow lands before that, at this share (0–1) of the cast bar.
    Blow(f32),
}

/// The ticks the visible creatures' pending blows and casts land on.
#[derive(Clone, Debug, Default)]
pub struct BlowClock {
    due: BTreeMap<EntityRef, u64>,
    tick: Option<u64>,
}

impl BlowClock {
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Reads one received projection's events once, however many frames show it.
    pub fn observe(&mut self, s: &ZoneSnapshot) {
        if self.tick.is_some_and(|tick| s.tick <= tick) {
            if self.tick.is_some_and(|tick| s.tick < tick) {
                // An older projection: a new session or a rewind starts over.
                self.reset();
            } else {
                return;
            }
        }
        self.tick = Some(s.tick);
        for event in &s.events {
            match *event {
                ZoneEvent::CreatureAttackBegan {
                    source, contact, ..
                } => {
                    self.due.insert(source, s.tick + u64::from(contact));
                }
                ZoneEvent::CastStarted {
                    source: source @ EntityRef::Creature(_),
                    ticks,
                    ..
                } => {
                    self.due.insert(source, s.tick + u64::from(ticks));
                }
                ZoneEvent::Interrupted { target, .. } => {
                    self.due.remove(&target);
                }
                ZoneEvent::Died { entity, .. } => {
                    self.due.remove(&entity);
                }
                _ => {}
            }
        }
        self.due.retain(|_, due| *due >= s.tick);
    }

    /// How the viewer's running cast in `s` meets its target creature's pending blow; `None`
    /// without a cast (a channel included), a creature target or a blow pending.
    #[must_use]
    pub fn timing(&self, s: &ZoneSnapshot) -> Option<CastTiming> {
        let cast = s
            .viewer
            .cast
            .filter(|cast| !cast.channel && cast.total > 0)?;
        let target = s
            .viewer
            .target
            .filter(|target| matches!(target, EntityRef::Creature(_)))?;
        let due = *self.due.get(&target).filter(|&&due| due > s.tick)?;
        let ends = s.tick + u64::from(cast.total.saturating_sub(cast.elapsed));
        if ends + DODGE_LEAD_TICKS <= due {
            return Some(CastTiming::Safe);
        }
        #[expect(
            clippy::cast_precision_loss,
            reason = "a blow lands within a few hundred ticks"
        )]
        let at = (f32::from(cast.elapsed) + (due - s.tick) as f32) / f32::from(cast.total);
        Some(CastTiming::Blow(at.clamp(0.0, 1.0)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mmorpg_core::{AbilityId, CastView, CreatureAttack, CreatureId, ZoneId, ZoneSimulation};
    use mmorpg_greyhaven::greyhaven_vale;
    use std::sync::LazyLock;

    /// One real projection, the fields each case sets changed.
    static BASE: LazyLock<ZoneSnapshot> = LazyLock::new(|| {
        let mut zone =
            ZoneSimulation::with_content(ZoneId::new(1), greyhaven_vale::content()).unwrap();
        zone.add_player(1).unwrap();
        zone.advance_tick().unwrap();
        zone.snapshot_for_player(1).unwrap()
    });

    const BOAR: EntityRef = EntityRef::Creature(CreatureId::new(4));

    fn projection(tick: u64, events: Vec<ZoneEvent>, cast: Option<(u16, u16)>) -> ZoneSnapshot {
        let mut s = BASE.clone();
        s.tick = tick;
        s.events = events;
        s.viewer.target = Some(BOAR);
        s.viewer.cast = cast.map(|(elapsed, total)| CastView {
            ability: AbilityId::new(9),
            elapsed,
            total,
            channel: false,
        });
        s
    }

    fn began(contact: u16) -> ZoneEvent {
        ZoneEvent::CreatureAttackBegan {
            source: BOAR,
            attack: CreatureAttack::Quick,
            contact,
        }
    }

    /// A 1.5 s cast begun as the boar's 1.458 s charge starts: the gore lands first, near the
    /// bar's end. Begun 0.5 s before the charge, it finishes with time to roll.
    #[test]
    fn a_cast_is_safe_only_when_it_finishes_before_the_blow_with_time_to_dodge() {
        let mut clock = BlowClock::default();
        clock.observe(&projection(100, vec![began(88)], Some((0, 90))));
        let late = clock.timing(&projection(100, vec![], Some((0, 90))));
        assert!(matches!(late, Some(CastTiming::Blow(at)) if (at - 88.0 / 90.0).abs() < 1e-6));
        let early = clock.timing(&projection(100, vec![], Some((30, 90))));
        assert_eq!(early, Some(CastTiming::Safe));
        // A channel, no cast, or another target shows nothing.
        let mut other = projection(100, vec![], Some((0, 90)));
        other.viewer.target = Some(EntityRef::Creature(CreatureId::new(5)));
        assert_eq!(clock.timing(&other), None);
        assert_eq!(clock.timing(&projection(100, vec![], None)), None);
    }

    #[test]
    fn a_landed_interrupted_or_dead_blow_is_forgotten() {
        let mut clock = BlowClock::default();
        clock.observe(&projection(10, vec![began(20)], None));
        clock.observe(&projection(31, vec![], None));
        assert_eq!(clock.timing(&projection(31, vec![], Some((0, 60)))), None);
        clock.observe(&projection(
            40,
            vec![ZoneEvent::CastStarted {
                source: BOAR,
                target: None,
                ability: AbilityId::new(18),
                ticks: 60,
            }],
            None,
        ));
        assert!(
            clock
                .timing(&projection(41, vec![], Some((0, 90))))
                .is_some()
        );
        clock.observe(&projection(
            42,
            vec![ZoneEvent::Interrupted {
                source: None,
                target: BOAR,
                ability: AbilityId::new(18),
            }],
            None,
        ));
        assert_eq!(clock.timing(&projection(43, vec![], Some((0, 90)))), None);
    }
}
