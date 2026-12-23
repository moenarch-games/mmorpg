//! Predicted own movement for hosted play, reconciled against `acknowledged_sequence`
//! (#1508, Atlas 5.9.i680-4).
//!
//! The client moves its own body at once with [`mmorpg_core::MovementPredictor`] (the zone's
//! own movement rules and physics) and keeps every command it sent until the zone
//! acknowledges it. Each projection then restarts the prediction from the zone's answer for
//! the own body and replays the movement sent since, so the client never drifts from the
//! zone: whatever the zone decided (a collision with another unit, a stun, a knockback) wins
//! within one round trip.
//!
//! Time on the two sides is matched by acknowledgements alone. A command sent after local
//! tick `l` moves the prediction from tick `l + 1`; the first projection that acknowledges it,
//! at zone tick `t`, is the tick the zone moved it. Their difference maps every later zone
//! tick onto the prediction's own timeline, so nothing but the zone's own tick numbers and
//! sequences crosses the wire.

use std::collections::VecDeque;
use std::sync::Arc;

use mmorpg_core::{MovementPredictor, ZoneCommand, ZoneContent, ZoneError, ZoneId, ZoneSnapshot};

use crate::ability_start::AbilityStarts;
use crate::interpolation::Pose;
use crate::solo_combat::{CombatOverlay, PresentedCombatEvents, SoloCombat, SoloCombatWork};

/// The local viewer's presented movement, in the same units as a projected entity.
#[derive(Clone, Copy, Debug)]
pub struct OwnBodyPose {
    pub pose: Pose,
    pub velocity: [i8; 3],
    /// The prediction holds the body off the ground (#1527): it stands in for the projection's
    /// [`mmorpg_core::EntityFlags::airborne`], which trails the predicted pose by a round trip.
    /// `None` keeps the projection's.
    pub airborne: Option<bool>,
}

impl OwnBodyPose {
    #[must_use]
    pub fn new(pose: Pose, velocity: [f64; 3]) -> Self {
        #[allow(clippy::cast_possible_truncation)]
        let velocity = velocity.map(|axis| axis.round() as i8);
        Self {
            pose,
            velocity,
            airborne: None,
        }
    }

    /// The same pose with the prediction's airborne state.
    #[must_use]
    pub const fn with_airborne(self, airborne: bool) -> Self {
        Self {
            airborne: Some(airborne),
            ..self
        }
    }

    /// The browser's optional own-body override: seven scalar components, and an eighth, non-zero
    /// while the prediction holds the body off the ground (#1527).
    #[must_use]
    pub fn from_components(body: &[f64]) -> Option<Self> {
        let (&[x, y, z, facing, vx, vy, vz], airborne) = (body.get(..7)?, body.get(7)) else {
            return None;
        };
        if body.len() > 8 {
            return None;
        }
        let pose = Self::new(
            Pose {
                position: [x, y, z],
                facing,
            },
            [vx, vy, vz],
        );
        Some(match airborne {
            Some(&airborne) => pose.with_airborne(airborne != 0.),
            None => pose,
        })
    }

    /// The projected record of the own body with this pose's velocity and airborne state.
    pub fn apply(&self, record: &mut mmorpg_core::EntitySnapshot) {
        record.velocity = self.velocity;
        if let Some(airborne) = self.airborne {
            record.flags.airborne = airborne;
        }
    }
}

/// The most ticks one reconciliation replays; a longer gap restarts from the zone's answer.
pub const MAX_REPLAY_TICKS: u64 = 120;

/// A command the zone has not acknowledged yet.
#[derive(Clone, Copy, Debug)]
struct Sent {
    sequence: u32,
    /// The local tick it was sent after.
    after: u64,
    /// Its movement, if it moves the body.
    movement: Option<ZoneCommand>,
}

/// One client's predicted own body (#680).
pub struct PredictedMovement {
    predictor: MovementPredictor,
    sent: VecDeque<Sent>,
    /// The newest acknowledged `Move` and `Rise`: the zone's held movement.
    held: [Option<ZoneCommand>; 2],
    acknowledged: u32,
    /// Local tick minus zone tick for the same moment of the prediction.
    offset: i64,
    /// Local ticks run.
    local: u64,
    combat: Option<SoloCombat>,
    /// Predicted ability starts (#1764), with solo combat.
    starts: Option<AbilityStarts>,
    /// Follows a dev feel panel's live tuning (#1763).
    live: bool,
}

impl PredictedMovement {
    /// A prediction over `content`, the content the zone runs.
    ///
    /// # Errors
    /// Fails when the content cannot host a player.
    pub fn new(zone_id: ZoneId, content: Arc<ZoneContent>) -> Result<Self, ZoneError> {
        Ok(Self {
            predictor: MovementPredictor::new(zone_id, content)?,
            sent: VecDeque::new(),
            held: [None, None],
            acknowledged: 0,
            offset: 0,
            local: 0,
            combat: None,
            starts: None,
            live: false,
        })
    }

    /// The client submitted `command` under `sequence`: movement moves the prediction from the
    /// next tick on. A queued held intent can be replaced under the same sequence before delivery.
    ///
    /// # Errors
    /// Fails for malformed movement.
    pub fn sent(&mut self, sequence: u32, command: ZoneCommand) -> Result<(), ZoneError> {
        let movement = self.predictor.predicts(command).then_some(command);
        if let Some(movement) = movement {
            self.predictor.apply(movement)?;
        }
        if self
            .sent
            .back()
            .is_some_and(|sent| sent.sequence == sequence)
        {
            self.sent.pop_back();
        }
        self.sent.push_back(Sent {
            sequence,
            after: self.local,
            movement,
        });
        if let Some(combat) = &mut self.combat {
            combat.sent(sequence, command, self.local, &self.predictor);
        }
        if let Some(starts) = &mut self.starts {
            starts.sent(sequence, command, self.local);
        }
        Ok(())
    }

    /// Runs one local tick of the prediction.
    ///
    /// # Errors
    /// Fails when the private zone does.
    pub fn step(&mut self) -> Result<(), ZoneError> {
        self.retune_live();
        self.local += 1;
        self.predictor.step()?;
        if let Some(combat) = &mut self.combat {
            combat.step(self.local, &self.predictor);
        }
        Ok(())
    }

    /// A projection at zone tick `tick` acknowledged commands up to `acknowledged`; call it
    /// for every projection, in order, so the first acknowledgement of each command dates it.
    pub fn acknowledge(&mut self, tick: u64, acknowledged: u32) {
        if acknowledged <= self.acknowledged {
            return;
        }
        self.acknowledged = acknowledged;
        while let Some(sent) = self.sent.front().copied() {
            if sent.sequence > acknowledged {
                break;
            }
            self.sent.pop_front();
            #[allow(clippy::cast_possible_wrap)]
            {
                self.offset = (sent.after + 1) as i64 - tick as i64;
            }
            match sent.movement {
                Some(command @ ZoneCommand::Move { .. }) => self.held[0] = Some(command),
                Some(command @ ZoneCommand::Rise(_)) => self.held[1] = Some(command),
                _ => {}
            }
        }
    }

    /// Restarts the prediction from the zone's own body at zone tick `tick` (centre in
    /// units, velocity in subunits per tick, facing, and the viewer's footing, #1763) and returns
    /// the number of replayed ticks.
    ///
    /// # Errors
    /// Fails when the private zone does.
    pub fn reconcile(
        &mut self,
        tick: u64,
        centre: [i32; 3],
        velocity: [i32; 3],
        facing: u16,
        footing: mmorpg_core::Footing,
    ) -> Result<u64, ZoneError> {
        self.reconcile_from(tick, (centre, velocity, facing, footing), None)
    }

    fn reconcile_from(
        &mut self,
        tick: u64,
        (centre, velocity, facing, footing): ([i32; 3], [i32; 3], u16, mmorpg_core::Footing),
        fight: Option<&ZoneSnapshot>,
    ) -> Result<u64, ZoneError> {
        self.retune_live();
        self.predictor
            .reset(tick, centre, velocity, facing, footing)?;
        self.predictor.stop();
        for command in self.held.into_iter().flatten() {
            self.predictor.apply(command)?;
        }
        if let Some(snapshot) = fight {
            self.predictor.reset_fight(snapshot);
        }
        // The zone had not applied the oldest unacknowledged command by `tick`, so `tick` is at
        // most the local tick it was sent after: a bound before the first acknowledgement and
        // when the delay grew since the last one.
        #[allow(clippy::cast_possible_wrap)]
        let offset = self.sent.front().map_or(self.offset, |sent| {
            self.offset.min(sent.after as i64 - tick as i64)
        });
        #[allow(clippy::cast_possible_wrap, clippy::cast_sign_loss)]
        let from = (tick as i64 + offset).max(0) as u64;
        let ticks = self.local.saturating_sub(from).min(MAX_REPLAY_TICKS);
        let start = self.local - ticks;
        let mut pending = self
            .sent
            .iter()
            .filter_map(|sent| Some((sent.after, sent.movement?)))
            .peekable();
        for local in start..self.local {
            while let Some((_, command)) = pending.next_if(|(after, _)| *after <= local) {
                self.predictor.apply(command)?;
            }
            self.predictor.step()?;
        }
        for (_, command) in pending {
            self.predictor.apply(command)?;
        }
        Ok(ticks)
    }

    /// [`Self::acknowledge`] and [`Self::reconcile`] with `snapshot`, the newest projection,
    /// whose own body it reads; nothing when the projection does not show it.
    ///
    /// # Errors
    /// Fails when the private zone does.
    pub fn reconcile_snapshot(&mut self, snapshot: &ZoneSnapshot) -> Result<(), ZoneError> {
        self.acknowledge(snapshot.tick, snapshot.acknowledged_sequence);
        let Some(own) = snapshot.entities.iter().find(|entity| {
            entity.kind == mmorpg_core::EntityKind::Player && entity.id == snapshot.viewer_id
        }) else {
            return Ok(());
        };
        self.reconcile_from(
            snapshot.tick,
            (
                own.position,
                // The viewer's exact velocity (#1763), not the entity record's rounded one.
                snapshot.viewer.velocity,
                own.facing,
                snapshot.viewer.footing,
            ),
            Some(snapshot),
        )
        .map(|_| ())
    }

    /// Follows a dev feel panel's live tuning from now on (#1763, [`mmorpg_core::live_tuning`]):
    /// for a prediction of an authored zone the client hosts itself, which retunes to it at the
    /// same tick boundary. Nothing changes while no panel tunes.
    pub fn follow_live_tuning(&mut self) {
        self.live = true;
        self.retune_live();
    }

    fn retune_live(&mut self) {
        if !self.live {
            return;
        }
        let Some((walk, rules)) = mmorpg_core::live_tuning() else {
            return;
        };
        if self.predictor.retune(walk, rules).unwrap_or(false)
            && let Some(starts) = self.starts.as_mut()
        {
            starts.set_window(rules.queue_window_ticks);
        }
    }

    /// The predictor, whose fresh fighter (#1945) a client draws and aims from.
    #[must_use]
    pub const fn predictor(&self) -> &MovementPredictor {
        &self.predictor
    }

    /// Enables solo combat for a content-verified ordinary hosted session. A zone under the fresh
    /// fighting rules predicts its fighter instead (#1945), never the earlier strikes beside it.
    pub fn enable_solo_combat(&mut self, content: &ZoneContent) {
        if self.predictor.fights() {
            return;
        }
        if content.player_combat_policy() == mmorpg_core::PlayerCombatPolicy::Safe
            && content.hit_rewind().is_none()
        {
            self.combat = Some(SoloCombat::default());
        }
        // Every class's abilities start predicted (#1764), within the zone's queue window.
        self.starts = Some(AbilityStarts::new(
            content.combat_rules().queue_window_ticks,
        ));
    }

    /// Feeds each delivered projection to combat at most once.
    pub fn observe_combat(&mut self, snapshot: &ZoneSnapshot) -> PresentedCombatEvents {
        let mut presented = self
            .combat
            .as_mut()
            .map_or_else(PresentedCombatEvents::default, |combat| {
                combat.observe(snapshot, self.local)
            });
        if let Some(starts) = &mut self.starts {
            presented.cast = starts.observe(snapshot, self.local).presented;
        }
        presented
    }

    /// Current visual-only overrides from one tentative strike and one predicted ability start.
    #[must_use]
    pub fn combat_overlay(&self) -> CombatOverlay {
        let mut overlay = self
            .combat
            .as_ref()
            .map_or_else(CombatOverlay::default, |combat| combat.overlay(self.local));
        if let Some(starts) = &self.starts {
            overlay.cast = starts.current(self.local);
            overlay.refused_cast = starts.refused();
        }
        overlay
    }

    /// The local tick a pressed ability is predicted to start on (#1764), for the feel report.
    #[must_use]
    pub fn predicted_start(&self) -> Option<u64> {
        self.starts
            .as_ref()
            .and_then(AbilityStarts::predicted_start)
    }

    /// Work from the same observation and contact path both clients drive.
    #[must_use]
    pub fn solo_combat_work(&self) -> SoloCombatWork {
        self.combat
            .as_ref()
            .map_or_else(SoloCombatWork::default, |combat| combat.work)
    }

    /// The predicted centre in exact units, and the facing.
    #[must_use]
    pub fn position(&self) -> Option<([f32; 3], u16)> {
        self.predictor.position()
    }

    /// The prediction holds the body off the ground after its last tick (#1527).
    #[must_use]
    pub fn airborne(&self) -> bool {
        self.predictor.airborne()
    }

    /// Local ticks run so far.
    #[must_use]
    pub const fn local_tick(&self) -> u64 {
        self.local
    }
}
