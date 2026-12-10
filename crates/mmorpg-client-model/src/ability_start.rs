//! Predicted ability starts (#1764): on a press the client shows the ability beginning, its
//! cast bar, its cast clip and the global cooldown's sweep, at once instead of a round trip
//! later, while the zone still decides whether and when it starts.
//!
//! - **Press.** [`AbilityStarts::sent`] reads the newest projection's own state (class and
//!   level, life and hold, resource, the global cooldown, the running cast and the ability's
//!   own cooldown, aged by the local ticks since) and predicts a start only for a press the zone
//!   would take: at once, or within the content's queue window
//!   ([`mmorpg_core::CombatRules::queue_window_ticks`]), when the zone holds it and fires it the
//!   first tick it may. Anything else (an unknown or unlearned ability, a long cooldown, too
//!   little resource) shows nothing, as before: the zone's refusal speaks for it.
//! - **Confirm.** The zone's own start of that ability for the viewer (`CastStarted` or
//!   `AbilityUsed`) in a projection that acknowledged the press confirms it: from then on the
//!   projection shows the cast, and the start event it already presented is named
//!   ([`AbilityStarts::observe`]) so the presenter does not play it twice.
//! - **Refuse.** A refusal (`Error`) in a projection that acknowledged the press, no start by a
//!   few ticks after the predicted one, or no answer at all within [`EXPIRES_TICKS`], ends the
//!   prediction as refused: the presenter stops the clip ([`AbilityStarts::refused`]) and the
//!   HUD drops the bar. Nothing predicted is ever an outcome: no damage, resource or cooldown.

use mmorpg_core::{
    AbilityId, AbilityUser, EntityRef, ZoneCommand, ZoneEvent, ZoneSnapshot, ability_by_id,
};

/// A prediction no projection answered after this many local ticks is dropped as refused.
pub const EXPIRES_TICKS: u64 = mmorpg_core::TICK_HZ as u64;
/// Zone ticks past its predicted start after which an acknowledged press that did not start is
/// refused.
const LATE_TICKS: u64 = 3;

/// One predicted start the clients show: the ability, its cast length (0 for an instant), how
/// far it is into it and the global cooldown it began.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProvisionalCast {
    /// The press it answers, unique within the connection.
    pub sequence: u32,
    pub ability: AbilityId,
    /// The cast's length in ticks; 0 for an instant, whose clip plays once.
    pub ticks: u16,
    /// Ticks since the predicted start.
    pub elapsed: u16,
    pub channel: bool,
    /// The global cooldown the start began, in ticks.
    pub global_cooldown: u16,
}

impl ProvisionalCast {
    /// The cast bar the HUD shows while the projection shows none: `(elapsed, total)`, `None`
    /// for an instant or once the cast would have ended.
    #[must_use]
    pub const fn bar(self) -> Option<(u16, u16)> {
        if self.ticks == 0 || self.elapsed >= self.ticks {
            None
        } else {
            Some((self.elapsed, self.ticks))
        }
    }

    /// The global cooldown's sweep while the projection shows none: `(remaining, total)`.
    #[must_use]
    pub const fn cooldown(self) -> Option<(u16, u16)> {
        if self.elapsed >= self.global_cooldown {
            None
        } else {
            Some((self.global_cooldown - self.elapsed, self.global_cooldown))
        }
    }
}

/// The viewer's cast the HUD shows: the projection's, else a predicted start's (#1764).
#[must_use]
pub fn shown_cast(
    projected: Option<mmorpg_core::CastView>,
    predicted: Option<ProvisionalCast>,
) -> Option<mmorpg_core::CastView> {
    projected.or_else(|| {
        let cast = predicted?;
        let (elapsed, total) = cast.bar()?;
        Some(mmorpg_core::CastView {
            ability: cast.ability,
            elapsed,
            total,
            channel: cast.channel,
        })
    })
}

/// The action bar's slots with a predicted start's global cooldown (#1764) on every slot the
/// projection shows ready.
pub fn predict_cooldowns(slots: &mut [crate::hud::SlotState], predicted: Option<ProvisionalCast>) {
    let Some((remaining, total)) = predicted.and_then(ProvisionalCast::cooldown) else {
        return;
    };
    for slot in slots.iter_mut().filter(|slot| slot.cooldown.is_none()) {
        slot.cooldown = Some(crate::hud::SlotCooldown {
            kind: crate::hud::CooldownKind::Global,
            remaining,
            total,
        });
    }
}

/// The newest projection's own state a press is judged against.
#[derive(Clone, Debug, Default)]
struct Ready {
    /// The local tick it was observed at.
    local: u64,
    class: Option<mmorpg_core::PlayerClass>,
    level: u8,
    able: bool,
    resource: u16,
    global_cooldown: u16,
    /// Ticks left of the running cast or channel.
    cast: u16,
    cooldowns: Vec<(AbilityId, u16)>,
    hostiles: bool,
}

#[derive(Clone, Copy, Debug)]
struct Pending {
    sequence: u32,
    ability: AbilityId,
    /// The local tick it is predicted to start on.
    start: u64,
    ticks: u16,
    channel: bool,
    global_cooldown: u16,
    /// Ticks it waits in the zone's queue window.
    wait: u16,
    /// The zone tick of the first projection that acknowledged it.
    acknowledged: Option<u64>,
    confirmed: bool,
}

/// What a projection told the prediction.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct StartAnswer {
    /// The projection's start event (its index) that the prediction already presented.
    pub presented: Option<(usize, u32)>,
    /// The press the zone refused or never started.
    pub refused: Option<u32>,
}

/// One connection's predicted ability starts; at most one at a time, the latest press winning
/// as in the zone's queue.
#[derive(Clone, Debug, Default)]
pub struct AbilityStarts {
    window: u16,
    ready: Option<Ready>,
    pending: Option<Pending>,
    /// The latest refused press and the local tick it was refused at.
    refused: Option<(u32, u64)>,
}

impl AbilityStarts {
    /// Starts predicted under a zone whose queue window is `window` ticks.
    #[must_use]
    pub fn new(window: u16) -> Self {
        Self {
            window,
            ..Self::default()
        }
    }

    /// The zone's queue window changed (#1763, a dev feel panel's live tuning).
    pub fn set_window(&mut self, window: u16) {
        self.window = window;
    }

    /// The client sent `command` under `sequence` after local tick `local`; an ability the zone
    /// would start begins predicted.
    pub fn sent(&mut self, sequence: u32, command: ZoneCommand, local: u64) {
        let ZoneCommand::UseAbility { ability, .. } = command else {
            return;
        };
        let Some(ready) = &self.ready else {
            return;
        };
        let Some(definition) = ability_by_id(AbilityId::new(ability)) else {
            return;
        };
        let aged = |ticks: u16| {
            let since = u16::try_from(local.saturating_sub(ready.local)).unwrap_or(u16::MAX);
            ticks.saturating_sub(since)
        };
        let own = ready
            .cooldowns
            .iter()
            .filter(|(id, _)| *id == definition.id)
            .map(|&(_, remaining)| aged(remaining))
            .max()
            .unwrap_or(0);
        let wait = aged(ready.global_cooldown).max(aged(ready.cast)).max(own);
        let learned = ready
            .class
            .is_some_and(|class| definition.user == AbilityUser::Class(class))
            && definition.level <= ready.level;
        if !learned
            || !ready.able
            || ready.resource < definition.cost
            || wait > self.window
            || (definition.needs_target() && !ready.hostiles)
        {
            return;
        }
        self.pending = Some(Pending {
            sequence,
            ability: definition.id,
            start: local + 1 + u64::from(wait),
            ticks: definition.cast.ticks(),
            channel: definition.cast.is_channel(),
            global_cooldown: mmorpg_core::GLOBAL_COOLDOWN_TICKS,
            wait,
            acknowledged: None,
            confirmed: false,
        });
    }

    /// Reads a delivered projection at local tick `local`: the own state later presses are
    /// judged against, and the zone's answer to the pending press.
    pub fn observe(&mut self, snapshot: &ZoneSnapshot, local: u64) -> StartAnswer {
        let viewer = &snapshot.viewer;
        self.ready = Some(Ready {
            local,
            class: viewer.class.map(|choice| choice.class),
            level: viewer.level,
            able: !viewer.dead && viewer.hold.is_none(),
            resource: viewer.resource.map_or(0, |resource| resource.value),
            global_cooldown: viewer.global_cooldown,
            cast: viewer
                .cast
                .map_or(0, |cast| cast.total.saturating_sub(cast.elapsed)),
            cooldowns: snapshot
                .cooldowns
                .iter()
                .map(|cooldown| (cooldown.ability, cooldown.remaining))
                .collect(),
            hostiles: snapshot
                .entities
                .iter()
                .any(|entity| entity.flags.attackable && !entity.flags.dead),
        });
        let mut answer = StartAnswer::default();
        let Some(mut pending) = self.pending else {
            return answer;
        };
        let me = EntityRef::Player(snapshot.viewer_id);
        if snapshot.acknowledged_sequence >= pending.sequence {
            let acknowledged = *pending.acknowledged.get_or_insert(snapshot.tick);
            for (index, event) in snapshot.events.iter().enumerate() {
                match *event {
                    ZoneEvent::CastStarted {
                        source, ability, ..
                    }
                    | ZoneEvent::AbilityUsed {
                        source, ability, ..
                    } if source == me && ability == pending.ability && !pending.confirmed => {
                        pending.confirmed = true;
                        answer.presented = Some((index, pending.sequence));
                    }
                    ZoneEvent::Error { .. } if !pending.confirmed => {
                        answer.refused = Some(pending.sequence);
                    }
                    _ => {}
                }
            }
            let overdue = snapshot.tick > acknowledged + u64::from(pending.wait) + LATE_TICKS;
            if !pending.confirmed && overdue {
                answer.refused = Some(pending.sequence);
            }
        }
        if local > pending.start + EXPIRES_TICKS && !pending.confirmed {
            answer.refused = Some(pending.sequence);
        }
        if let Some(sequence) = answer.refused {
            self.refused = Some((sequence, local));
            self.pending = None;
        } else if pending.confirmed {
            // The projection shows the cast from here on.
            self.pending = None;
        } else {
            self.pending = Some(pending);
        }
        answer
    }

    /// The predicted start to show at local tick `local`: none before its predicted tick.
    #[must_use]
    pub fn current(&self, local: u64) -> Option<ProvisionalCast> {
        let pending = self.pending?;
        (local >= pending.start).then(|| ProvisionalCast {
            sequence: pending.sequence,
            ability: pending.ability,
            ticks: pending.ticks,
            elapsed: u16::try_from(local - pending.start).unwrap_or(u16::MAX),
            channel: pending.channel,
            global_cooldown: pending.global_cooldown,
        })
    }

    /// The latest press the zone refused, which the presenter stops showing.
    #[must_use]
    pub fn refused(&self) -> Option<u32> {
        self.refused.map(|(sequence, _)| sequence)
    }

    /// The local tick a pending press is predicted to start on, for the feel report.
    #[must_use]
    pub fn predicted_start(&self) -> Option<u64> {
        self.pending.map(|pending| pending.start)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::snapshot;
    use mmorpg_core::{
        CastView, ClassChoice, CreatureId, EntityFlags, EntityKind, EntitySnapshot, ErrorCode,
        PlayerClass, ResourceKind, ResourceView, Sex, ability::ids::SMITE,
    };

    fn cleric(tick: u64, acknowledged: u32) -> ZoneSnapshot {
        let mut projection = snapshot(1, tick);
        projection.acknowledged_sequence = acknowledged;
        projection.viewer.class = Some(ClassChoice {
            class: PlayerClass::Cleric,
            sex: Sex::Male,
        });
        projection.viewer.level = 1;
        projection.viewer.resource = Some(ResourceView {
            kind: ResourceKind::Mana,
            value: 100,
            max: 100,
        });
        projection.entities.push(EntitySnapshot {
            kind: EntityKind::Creature,
            id: 7,
            appearance: 1,
            position: [0, 0, -800],
            velocity: [0; 3],
            facing: 0,
            level: 1,
            health_percent: 100,
            flags: EntityFlags {
                attackable: true,
                ..EntityFlags::default()
            },
        });
        projection
    }

    fn smite(_sequence: u32) -> ZoneCommand {
        ZoneCommand::UseAbility {
            ability: SMITE.get(),
            target: None,
            facing: None,
        }
    }

    fn started(projection: &mut ZoneSnapshot) {
        projection.events.push(ZoneEvent::CastStarted {
            source: EntityRef::Player(1),
            target: Some(EntityRef::Creature(CreatureId::new(7))),
            ability: SMITE,
            ticks: 120,
        });
    }

    #[test]
    fn a_press_starts_at_once_and_the_zones_start_confirms_it_without_a_second_clip() {
        let mut starts = AbilityStarts::new(24);
        starts.observe(&cleric(100, 0), 10);
        starts.sent(1, smite(1), 10);
        assert_eq!(starts.current(10), None, "it starts on the next tick");
        let shown = starts.current(11).unwrap();
        assert_eq!((shown.ability, shown.ticks, shown.elapsed), (SMITE, 120, 0));
        assert_eq!(shown.bar(), Some((0, 120)));
        let mut answer = cleric(104, 1);
        started(&mut answer);
        answer.viewer.cast = Some(CastView {
            ability: SMITE,
            elapsed: 1,
            total: 120,
            channel: false,
        });
        assert_eq!(
            starts.observe(&answer, 14),
            StartAnswer {
                presented: Some((0, 1)),
                refused: None
            }
        );
        assert_eq!(starts.current(14), None, "the projection shows it now");
    }

    #[test]
    fn a_press_inside_the_queue_window_starts_when_the_global_cooldown_ends() {
        let mut starts = AbilityStarts::new(24);
        let mut busy = cleric(100, 0);
        busy.viewer.global_cooldown = 20;
        starts.observe(&busy, 10);
        // Five local ticks later fifteen are left.
        starts.sent(1, smite(1), 15);
        assert_eq!(starts.predicted_start(), Some(31));
        assert_eq!(starts.current(30), None);
        assert!(starts.current(31).is_some());
        // Outside the window nothing is predicted.
        let mut starts = AbilityStarts::new(24);
        busy.viewer.global_cooldown = 40;
        starts.observe(&busy, 10);
        starts.sent(1, smite(1), 10);
        assert_eq!(starts.predicted_start(), None);
    }

    #[test]
    fn a_refusal_or_a_missing_start_ends_the_prediction() {
        let mut starts = AbilityStarts::new(24);
        starts.observe(&cleric(100, 0), 10);
        starts.sent(1, smite(1), 10);
        let mut refusal = cleric(104, 1);
        refusal.events.push(ZoneEvent::Error {
            code: ErrorCode::NoTarget,
            target: None,
        });
        assert_eq!(starts.observe(&refusal, 14).refused, Some(1));
        assert_eq!(starts.refused(), Some(1));
        assert_eq!(starts.current(15), None);

        starts.sent(2, smite(2), 15);
        starts.observe(&cleric(110, 2), 18);
        assert!(
            starts.current(18).is_some(),
            "acknowledged, not yet overdue"
        );
        assert_eq!(starts.observe(&cleric(114, 2), 22).refused, Some(2));
    }

    #[test]
    fn nothing_is_predicted_for_an_ability_the_zone_would_refuse_at_once() {
        let mut starts = AbilityStarts::new(24);
        let mut projection = cleric(100, 0);
        projection.entities.clear();
        starts.observe(&projection, 10);
        starts.sent(1, smite(1), 10);
        assert_eq!(starts.predicted_start(), None, "no hostile to aim at");
        let mut projection = cleric(100, 0);
        projection.viewer.class = Some(ClassChoice {
            class: PlayerClass::Warden,
            sex: Sex::Male,
        });
        starts.observe(&projection, 10);
        starts.sent(1, smite(1), 10);
        assert_eq!(starts.predicted_start(), None, "not the Warden's");
    }
}
