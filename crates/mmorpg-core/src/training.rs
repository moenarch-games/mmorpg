//! Private combat practice (#1466): a yard whose stationary dummies a player strikes alone,
//! with a damage journal and resets. A zone's content binds its yard
//! ([`crate::ZoneContent::with_training_yard`]); Greyhaven's is the Outpost's,
//! `content/greyhaven/practice-yard.json` (`mmorpg_greyhaven::greyhaven_vale::practice_yard`).
use crate::{CreatureId, CreatureTemplateId, EntityRef, PlayerId, ZoneSimulation};

/// Every yard holds this many dummies; the journal and the wire name one by its index.
pub const DUMMY_COUNT: usize = 3;

/// A stationary creature prop and the scale of its settlement scarecrow model (thousandths).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Dummy {
    pub id: CreatureId,
    pub template: CreatureTemplateId,
    pub position: [i32; 2],
    pub scale: u16,
}

/// The authored region and bodies admitted to private combat practice, in centimetres.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Yard {
    pub min: [i32; 3],
    pub max: [i32; 3],
    pub dummies: [Dummy; DUMMY_COUNT],
}

impl Yard {
    #[must_use]
    pub fn contains(self, point: [i32; 3]) -> bool {
        (0..3).all(|axis| (self.min[axis]..=self.max[axis]).contains(&point[axis]))
    }

    #[must_use]
    pub fn targets(self) -> [CreatureId; DUMMY_COUNT] {
        self.dummies.map(|dummy| dummy.id)
    }

    /// The index of the dummy `target` names.
    #[must_use]
    pub fn dummy_index(self, target: EntityRef) -> Option<usize> {
        self.dummies
            .iter()
            .position(|dummy| target == EntityRef::Creature(dummy.id))
    }

    #[must_use]
    pub fn holds(self, target: EntityRef) -> bool {
        self.dummy_index(target).is_some()
    }
}

impl ZoneSimulation {
    pub(crate) fn is_training_dummy(&self, unit: EntityRef) -> bool {
        self.content
            .training_yard()
            .is_some_and(|yard| yard.holds(unit))
    }

    /// The authority checks the character and the zone's content, including on hosted joins.
    #[must_use]
    pub fn in_training_yard(&self, player: PlayerId) -> bool {
        self.content.training_yard().is_some_and(|yard| {
            self.player_position(player)
                .is_ok_and(|at| yard.contains([at.x, at.y, at.z]))
        })
    }
}

/// Training-only controls over the authenticated sender's own character.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Control {
    ResetResource = 0,
    RefillResource = 1,
    ResetCooldowns = 2,
    ClearStats = 3,
    /// Takes the trainee alone into a private combat sandbox (#1783); the host that opens it
    /// moves the character ([`crate::ZoneSimulation::take_sandbox_moves`]).
    EnterSandbox = 4,
    /// Leaves the combat sandbox for the training yard (#1783).
    LeaveSandbox = 5,
}

impl Control {
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::ResetResource),
            1 => Some(Self::RefillResource),
            2 => Some(Self::ResetCooldowns),
            3 => Some(Self::ClearStats),
            4 => Some(Self::EnterSandbox),
            5 => Some(Self::LeaveSandbox),
            _ => None,
        }
    }

    /// Whether the authoritative zone, not the client's private practice range, answers it:
    /// entering and leaving the sandbox (#1783).
    #[must_use]
    pub const fn moves_to_sandbox(self) -> bool {
        matches!(self, Self::EnterSandbox | Self::LeaveSandbox)
    }
}

pub use crate::class::ResourceClock;

pub const WINDOW: u64 = crate::TICK_HZ as u64 * 5;
pub const LOG_LIMIT: usize = 8;

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Outcome {
    Hit,
    Critical,
    Miss,
    Block,
}

/// One resolution addressed to this trainee; ability zero denotes a basic attack.
#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Attack {
    pub tick: u64,
    pub ability: u32,
    pub dummy: u8,
    pub damage: u16,
    pub outcome: Outcome,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TrainingView {
    pub strike: Option<TrainingStrike>,
    pub started: u64,
    pub total: u64,
    pub hits: u32,
    pub crits: u32,
    pub rolling: u32,
    pub log: Vec<Attack>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Journal {
    pub view: TrainingView,
    /// At most one sample per simulation tick in the last five seconds.
    pub samples: std::collections::VecDeque<(u64, u32)>,
}

impl Journal {
    pub(crate) fn valid_at(&self, now: u64) -> bool {
        let v = &self.view;
        let inside = |t: u64| (v.started..=now).contains(&t);
        v.started <= now
            && v.crits <= v.hits
            && v.strike.is_none()
            && v.rolling == 0
            && v.log.len() <= LOG_LIMIT
            && v.log.windows(2).all(|p| p[0].tick <= p[1].tick)
            && v.log.iter().all(|a| {
                inside(a.tick)
                    && usize::from(a.dummy) < DUMMY_COUNT
                    && (a.ability == 0
                        || crate::ability_by_id(crate::AbilityId::new(a.ability)).is_some())
            })
            && self.samples.len() <= WINDOW as usize
            && self.samples.iter().all(|(tick, _)| inside(*tick))
            && self
                .samples
                .iter()
                .zip(self.samples.iter().skip(1))
                .all(|(a, b)| a.0 < b.0)
    }

    /// Append one resolved attack in simulation tick order.
    pub fn record(&mut self, attack: Attack) {
        let v = &mut self.view;
        if matches!(attack.outcome, Outcome::Hit | Outcome::Critical) {
            v.total = v.total.saturating_add(u64::from(attack.damage));
            v.hits = v.hits.saturating_add(1);
            v.crits = v
                .crits
                .saturating_add(u32::from(attack.outcome == Outcome::Critical));
            while self
                .samples
                .front()
                .is_some_and(|(tick, _)| attack.tick.saturating_sub(*tick) >= WINDOW)
            {
                self.samples.pop_front();
            }
            if let Some((tick, damage)) = self.samples.back_mut()
                && *tick == attack.tick
            {
                *damage = damage.saturating_add(u32::from(attack.damage));
            } else {
                self.samples
                    .push_back((attack.tick, u32::from(attack.damage)));
            }
        }
        if v.log.len() == LOG_LIMIT {
            v.log.remove(0);
        }
        v.log.push(attack);
    }

    /// The readout plus the number of tick buckets visited by this projection.
    #[must_use]
    pub fn project(&self, now: u64) -> (TrainingView, usize) {
        let mut view = self.view.clone();
        let mut visited = 0;
        for &(tick, damage) in self.samples.iter().rev() {
            visited += 1;
            if now.saturating_sub(tick) >= WINDOW {
                break;
            }
            view.rolling = view.rolling.saturating_add(damage);
        }
        (view, visited)
    }
}

/// The ordinary clocks are frozen at entry. Saving, handoff and leaving return these clocks.
/// Practice owns no durable character fields.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Session {
    pub resource: crate::class::ResourceClock,
    pub global_cooldown: u16,
    pub global_cooldown_total: u16,
    pub cooldowns: Vec<crate::Cooldown>,
    pub swing_timer: u16,
    pub journal: Journal,
}

impl ZoneSimulation {
    /// Effects may nest (for example a projectile that triggers a burst). Restore the enclosing
    /// attribution as soon as the individual resolution finishes, including on an error.
    /// Both authoritative trainer lessons and the private practice journal consume it.
    pub(crate) fn with_ability_attribution<T>(
        &mut self,
        source: EntityRef,
        ability: crate::AbilityId,
        resolve: impl FnOnce(&mut Self) -> T,
    ) -> T {
        let prior = self.resolving_ability.replace((source, ability));
        let result = resolve(self);
        self.resolving_ability = prior;
        result
    }

    pub(crate) fn training_hits(&self, id: PlayerId) -> u32 {
        self.players
            .get(&id)
            .and_then(|p| p.training.as_ref())
            .map_or(0, |s| s.journal.view.hits)
    }

    pub(crate) fn practising(&self, id: PlayerId) -> bool {
        self.players.get(&id).is_some_and(|p| p.training.is_some())
    }

    pub(crate) fn training_eligible(&self, id: PlayerId, in_combat: bool) -> bool {
        if in_combat || !self.in_training_yard(id) || self.carrying(id) {
            return false;
        }
        let source = EntityRef::Player(id);
        self.players.get(&id).is_some_and(|p| {
            p.is_alive()
                && p.cast.is_none()
                && p.auras.is_empty()
                && p.swing.is_none()
                && p.melee == crate::MeleeState::default()
                && !p.swing_queued
                && p.strike_recovery == 0
                && p.combo.is_none()
        }) && !self
            .projectiles
            .values()
            .any(|shot| shot.owner == source && !shot.is_stuck())
    }

    pub(crate) fn start_training(&mut self, id: PlayerId, now: u64) {
        if !self.practice_only
            || self.practising(id)
            || !self.training_eligible(id, self.player_in_combat(id))
        {
            return;
        }
        let mut journal = Journal::default();
        journal.view.started = now;
        let p = self.players.get_mut(&id).expect("eligible trainee");
        p.training = Some(Box::new(Session {
            resource: p.resource,
            global_cooldown: p.global_cooldown,
            global_cooldown_total: p.global_cooldown_total,
            cooldowns: p.cooldowns.clone(),
            swing_timer: p.swing_timer,
            journal,
        }));
    }

    pub(crate) fn end_training(&mut self, id: PlayerId) {
        let Some(p) = self.players.get_mut(&id) else {
            return;
        };
        let Some(reserve) = p.training.take() else {
            return;
        };
        p.resource = reserve.resource;
        p.global_cooldown = reserve.global_cooldown;
        p.global_cooldown_total = reserve.global_cooldown_total;
        p.cooldowns = reserve.cooldowns;
        p.swing_timer = reserve.swing_timer;
        p.fight = Default::default();
        p.swing_queued = false;
        p.swing = None;
        p.melee = crate::MeleeState::default();
        p.combo = None;
        p.strike_recovery = 0;
        p.cast = None;
        let source = EntityRef::Player(id);
        self.projectiles.retain(|_, shot| shot.owner != source);
        let targets = self.content.training_yard().map(Yard::targets);
        for dummy in targets.iter().flatten() {
            if let Some(target) = self.creatures.get_mut(dummy) {
                target.auras.retain(|aura| aura.caster != source);
            }
        }
    }

    pub(crate) fn check_training_exit(&mut self, id: PlayerId) {
        if self.practising(id)
            && (!self.in_training_yard(id)
                || self.player_in_combat(id)
                || !self.players[&id].is_alive())
        {
            self.end_training(id);
        }
    }

    pub(crate) fn training_control(
        &mut self,
        id: PlayerId,
        control: Control,
        now: u64,
    ) -> Option<(crate::ErrorCode, Option<EntityRef>)> {
        if !self.practice_only {
            return Some((crate::ErrorCode::NotAttackable, None));
        }
        if !self.in_training_yard(id) {
            return Some((crate::ErrorCode::OutOfRange, None));
        }
        self.check_training_exit(id);
        self.start_training(id, now);
        let p = self.players.get_mut(&id)?;
        let Some(session) = p.training.as_mut() else {
            return Some((crate::ErrorCode::InCombat, None));
        };
        match control {
            // The authoritative zone moves a character to and from the sandbox, never a range.
            Control::EnterSandbox | Control::LeaveSandbox => {
                return Some((crate::ErrorCode::NotReady, None));
            }
            Control::ClearStats => {
                session.journal = Journal::default();
                session.journal.view.started = now;
            }
            Control::ResetCooldowns => p.reset_cooldowns(),
            Control::ResetResource | Control::RefillResource => {
                if !p.reset_resource(control == Control::RefillResource) {
                    return Some((crate::ErrorCode::NoClass, None));
                }
            }
        }
        None
    }

    pub(crate) fn training_event(&mut self, id: PlayerId, event: crate::ZoneEvent) {
        if !self.practice_only {
            return;
        }
        use crate::ZoneEvent::{AttackPerformed, Blocked, DamageDealt, Miss, StrikeSwept};
        let Some(player) = self.players.get_mut(&id) else {
            return;
        };
        let Some(session) = player.training.as_mut() else {
            return;
        };
        let (source, target, damage, outcome) = match event {
            DamageDealt {
                source,
                target,
                amount,
                critical,
            } => (
                source,
                target,
                amount,
                if critical {
                    Outcome::Critical
                } else {
                    Outcome::Hit
                },
            ),
            Miss { source, target } => (source, target, 0, Outcome::Miss),
            AttackPerformed {
                source,
                target: None,
            }
            | StrikeSwept {
                source,
                target: None,
                ..
            } => {
                let Some(target) = player.target else { return };
                (source, target, 0, Outcome::Miss)
            }
            Blocked { source, target, .. } => (source, target, 0, Outcome::Block),
            _ => return,
        };
        if source != EntityRef::Player(id) {
            return;
        }
        let Some(dummy) = self
            .content
            .training_yard()
            .and_then(|yard| yard.dummy_index(target))
        else {
            return;
        };
        session.journal.record(Attack {
            tick: self.tick.saturating_add(1),
            ability: self
                .resolving_ability
                .filter(|(owner, _)| *owner == source)
                .map_or(0, |(_, ability)| ability.get()),
            dummy: u8::try_from(dummy).unwrap_or_default(),
            damage,
            outcome,
        });
    }

    pub(crate) fn training_blocks(&self, source: EntityRef, target: EntityRef) -> bool {
        let EntityRef::Player(id) = source else {
            return false;
        };
        if self.practising(id) {
            !self.is_training_dummy(target)
        } else {
            self.is_training_dummy(target)
        }
    }
}

/// Offensive exercises run through their normal hit, range, cost and timing paths.
/// Persistent summons, traversal and effects on friendly units require ordinary combat state.
pub(crate) const fn exercise(effect: crate::AbilityEffect) -> bool {
    use crate::AbilityEffect as E;
    matches!(
        effect,
        E::WeaponStrike { .. }
            | E::Bash { .. }
            | E::Cleave { .. }
            | E::DamageOverTime { .. }
            | E::Snare { .. }
            | E::Bolt { .. }
            | E::Nova { .. }
            | E::Blizzard { .. }
            | E::Blast { .. }
            | E::Cone { .. }
            | E::Beam { .. }
            | E::Chain { .. }
            | E::Root { .. }
            | E::Splash { .. }
            | E::Drain { .. }
    )
}

/// Reconstructs the same aimed slash as the local hitbox overlay, including main-hand look and item traits.
#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TrainingStrike {
    pub family: u8,
    pub variant: u8,
    pub item: u32,
    pub pitch: i16,
    pub reach: u16,
    pub half_width: u16,
    pub stretch: u16,
    pub thickness: u16,
}

impl TrainingStrike {
    #[must_use]
    pub fn slash(self, [x, y, z]: [i32; 3], facing: u16) -> crate::trace::PlacedTrace {
        let Some(family) = crate::WeaponFamily::from_code(self.family) else {
            return Default::default();
        };
        let Some(variant) = crate::StrikeVariant::from_code(self.variant) else {
            return Default::default();
        };
        if variant == crate::StrikeVariant::Jumping {
            return Default::default();
        }
        let item = (self.item != 0).then(|| crate::ItemId::new(self.item));
        let (_, trace) = crate::strike_geometry(family, variant, crate::WeaponLook::of_item(item));
        crate::trace::place(
            crate::physics::Vec3i::new(x, y, z),
            facing,
            &trace,
            self.pitch,
            crate::trace::TraceScale {
                reach_permille: self.stretch.into(),
                radius_permille: self.thickness.into(),
            },
        )
    }
}

/// Maximum combat steps a range will catch up when a projected pose arrives.
pub const MAX_RANGE_CATCH_UP_TICKS: u64 = 8;

/// Work done by one client-side combat update.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct RangeWork {
    pub combat_ticks_advanced: u64,
    pub fighter_ticks: usize,
    pub damage_buckets_read: usize,
    pub attack_rows_copied: usize,
}

/// A disposable combat range driven by an admitted character's projected pose. The range
/// owns no session, character record, world tick or network output.
pub struct Range {
    zone: ZoneSimulation,
    player: PlayerId,
    facing: u16,
    inventory_revision: u64,
}

impl Range {
    pub fn new(
        snapshot: &crate::ZoneSnapshot,
        content: std::sync::Arc<crate::ZoneContent>,
    ) -> Result<Self, crate::ZoneError> {
        if snapshot.viewer.training.is_none() || content.revision() != snapshot.content_revision {
            return Err(crate::ZoneError::new(
                "practice requires an admitted yard projection",
            ));
        }
        let targets = content
            .training_yard()
            .ok_or_else(|| crate::ZoneError::new("practice yard is missing from zone content"))?
            .targets();
        let player = snapshot.viewer_id;
        let mut zone = ZoneSimulation::without_creatures_in(snapshot.zone_id, content, 0, true)?;
        for target in targets {
            zone.spawn_creature(target)?;
        }
        zone.add_player(player)?;
        zone.tick = snapshot.tick;
        zone.update_player(player, |p| {
            p.facing = snapshot.entities.first().map_or(0, |entity| entity.facing);
            p.health = snapshot.viewer.health;
            p.weapon_drawn = snapshot.viewer.weapon_drawn;
            p.global_cooldown = snapshot.viewer.global_cooldown;
            p.global_cooldown_total = snapshot.viewer.global_cooldown_total;
            p.cooldowns.clone_from(&snapshot.cooldowns);
            p.resource.value = snapshot.viewer.resource.map_or(0, |r| r.value);
            p.target = None;
        });
        let mut range = Self {
            zone,
            player,
            facing: snapshot.entities.first().map_or(0, |entity| entity.facing),
            inventory_revision: u64::MAX,
        };
        range.observe_pose(snapshot)?;
        Ok(range)
    }

    /// The projected host position is the pose practice resolves against. Private combat
    /// does not advance physics, drive a second movement controller, or tick world content.
    fn observe_pose(&mut self, snapshot: &crate::ZoneSnapshot) -> Result<(), crate::ZoneError> {
        use crate::zone::{physics_error, vector};
        let pose = snapshot
            .entities
            .first()
            .filter(|entity| entity.entity() == EntityRef::Player(self.player))
            .ok_or_else(|| crate::ZoneError::new("practice projection has no own pose"))?;
        let body = crate::entity::body_id(EntityRef::Player(self.player));
        if self
            .zone
            .world
            .body(body)
            .is_some_and(|b| b.position() != vector(pose.position))
        {
            self.zone
                .world
                .set_position(body, vector(pose.position))
                .map_err(physics_error)?;
            self.zone.update_interest()?;
        }
        let velocity = pose
            .velocity
            .map(|axis| i32::from(axis) * crate::physics::SUBUNITS_PER_UNIT);
        self.zone
            .world
            .set_velocity(body, vector(velocity))
            .map_err(physics_error)?;
        let facing_changed = self.facing != pose.facing;
        self.facing = pose.facing;
        let equipment_changed = snapshot.inventory_revision != self.inventory_revision;
        self.inventory_revision = snapshot.inventory_revision;
        let fresh = self.zone.content.fight_rules().is_some();
        self.zone.update_player(self.player, |p| {
            // The host never hears of a practice blow: its body keeps to the camera's heading, and
            // the one that strikes here to the aim until the blow is done (#2098).
            if fresh {
                p.fight.heading = Some(pose.facing);
            }
            if facing_changed && p.fight.aim.is_none() {
                p.facing = pose.facing;
            }
            p.class = snapshot.viewer.class;
            p.level = snapshot.viewer.level;
            p.mastery = snapshot.viewer.mastery;
            if equipment_changed {
                p.equipment = snapshot.equipment.unwrap_or_default().into();
            }
        });
        Ok(())
    }

    /// The same underlying geometry used by this range's live combat.
    #[doc(hidden)]
    #[must_use]
    pub fn hitbox_debug(&self) -> crate::HitboxDebug {
        self.zone.hitbox_debug()
    }

    #[must_use]
    pub fn target(&self) -> Option<EntityRef> {
        self.zone.players[&self.player].target
    }

    /// Keep traversal, summons and friendly effects in the real world.
    #[must_use]
    pub fn exercise_input(&self, input: crate::FightInput) -> bool {
        use crate::FightInput as I;
        if self.zone.content.fight_rules().is_none() {
            return false;
        }
        match input {
            I::Basic | I::BasicUp | I::Hold | I::Release | I::Cancel | I::Aim => true,
            I::Ability(index) | I::Place(index) => {
                self.zone.fight_view(self.player).is_some_and(|view| {
                    view.slots.get(usize::from(index)).is_some_and(|slot| {
                        let ability = if view.opening > 0 {
                            slot.empowered.unwrap_or(slot.ability)
                        } else {
                            slot.ability
                        };
                        exercise_ability(ability.get())
                    })
                })
            }
        }
    }

    /// These commands can change the range. Every command beyond this allowlist remains
    /// a host command, and a range has no way to forward one or publish a canonical image.
    pub fn submit(&mut self, command: crate::ZoneCommand) -> Result<(), crate::ZoneError> {
        use crate::ZoneCommand as C;
        let yard = self.zone.content.training_yard();
        let dummy_target = |target| yard.is_some_and(|yard| yard.holds(target));
        let permitted = match command {
            C::Fight { input, .. } => self.exercise_input(input),
            C::Training(_)
            | C::Swing { .. }
            | C::CancelCast
            | C::Guard { .. }
            | C::SetWeaponDrawn(_) => true,
            C::SelectTarget(target) => target.is_none_or(dummy_target),
            C::UseAbility {
                ability, target, ..
            } => exercise_ability(ability) && target.is_none_or(dummy_target),
            C::DirectedStrike { ability, .. } => exercise_ability(ability),
            _ => false,
        };
        if !permitted {
            return Err(crate::ZoneError::new("command cannot run in practice"));
        }
        // Selection is UI state. Apply it immediately so another input in the same frame
        // routes based on the newly selected dummy, before the next projection arrives.
        if let C::SelectTarget(target) = command {
            self.zone.update_player(self.player, |p| p.target = target);
        } else {
            let sequence = self.zone.players[&self.player]
                .last_sequence
                .saturating_add(1);
            self.zone.apply_command(self.player, sequence, command)?;
            let aims = matches!(
                command,
                C::Fight {
                    input: crate::FightInput::Aim,
                    ..
                }
            );
            if !aims
                && matches!(
                    command,
                    C::Fight { .. }
                        | C::Swing { .. }
                        | C::DirectedStrike { .. }
                        | C::UseAbility { .. }
                )
            {
                self.zone
                    .start_training(self.player, self.zone.tick.saturating_add(1));
            }
        }
        Ok(())
    }

    pub fn present(
        &mut self,
        snapshot: &mut crate::ZoneSnapshot,
        show_private_combat: bool,
    ) -> Result<RangeWork, crate::ZoneError> {
        if snapshot.tick <= self.zone.tick {
            return Ok(RangeWork::default());
        }
        self.observe_pose(snapshot)?;
        // A dropped projection can be followed by a burst. Bound catch-up and age clocks
        // in host ticks rather than treating presentation frames as simulation time.
        self.zone.tick = self
            .zone
            .tick
            .max(snapshot.tick.saturating_sub(MAX_RANGE_CATCH_UP_TICKS));
        let combat_ticks_advanced = snapshot.tick - self.zone.tick;
        let mut feedback = Vec::new();
        let mut fighter_ticks = 0;
        while self.zone.tick < snapshot.tick {
            let zone = &mut self.zone;
            let now = zone.tick + 1;
            zone.players
                .get_mut(&self.player)
                .expect("range player")
                .events
                .clear();
            zone.tick_work = Default::default();
            zone.consume_intents()?;
            zone.advance_fight(now)?;
            fighter_ticks += zone.tick_work.fight_fighters_ticked;
            zone.update_landings()?;
            if zone.content.fight_rules().is_some() {
                zone.check_training_exit(self.player);
            }
            zone.advance_player_combat(now)?;
            zone.update_timers(now)?;
            if zone.content.fight_rules().is_none() {
                zone.advance_combos();
            }
            zone.tick = now;
            feedback.extend_from_slice(&zone.players[&self.player].events);
        }
        self.zone
            .world
            .take_query_failure()
            .map_err(crate::zone::physics_error)?;
        let (damage_buckets_read, attack_rows_copied) =
            self.overlay(snapshot, show_private_combat, feedback);
        Ok(RangeWork {
            combat_ticks_advanced,
            fighter_ticks,
            damage_buckets_read,
            attack_rows_copied,
        })
    }

    fn overlay(
        &self,
        snapshot: &mut crate::ZoneSnapshot,
        show_private_combat: bool,
        feedback: Vec<crate::ZoneEvent>,
    ) -> (usize, usize) {
        let p = &self.zone.players[&self.player];
        let (mut view, buckets) = p.training.as_ref().map_or_else(
            || {
                (
                    TrainingView {
                        started: self.zone.tick,
                        ..Default::default()
                    },
                    0,
                )
            },
            |session| session.journal.project(self.zone.tick),
        );
        let rows = view.log.len();
        if show_private_combat && p.training.is_some() {
            if let Some(pose) = self.zone.fight_pose(self.player) {
                snapshot.viewer.fight = self.zone.fight_bar(p);
                if let Some(own) = snapshot
                    .fight_poses
                    .iter_mut()
                    .find(|own| own.player == self.player)
                {
                    *own = pose;
                }
                if let Some(unit) = snapshot.entities.first_mut() {
                    unit.facing = p.facing;
                }
            }
            view.strike = p.melee.pending.map(|pending| {
                let profile = crate::melee::strike_profile(p, pending.family, pending.variant);
                self.zone
                    .strike_descriptor(self.player, p.facing, pending, profile)
            });
            if let Some(target) = p.target {
                snapshot.viewer.target = Some(target);
                snapshot.target_of_target = None;
                snapshot.target_detail = self.zone.target_detail(target);
            }
            snapshot.viewer.resource =
                snapshot
                    .viewer
                    .resource
                    .map(|resource| crate::ResourceView {
                        value: p.resource.value,
                        ..resource
                    });
            snapshot.viewer.cast = p.cast.and_then(crate::projection::cast_view);
            snapshot.viewer.global_cooldown = p.global_cooldown;
            snapshot.viewer.global_cooldown_total = p.global_cooldown_total;
            snapshot.viewer.stance = self.zone.melee_stance(self.player, p.target).ok().flatten();
            snapshot.viewer.combo = self.zone.combo_phase(p);
            snapshot.viewer.weapon_drawn |= p.weapon_drawn;
            snapshot.cooldowns.clone_from(&p.cooldowns);
            if let Some(own) = snapshot.entities.first_mut() {
                own.flags.weapon_drawn |= p.weapon_drawn;
                // Private combat faces its aim, while the host still supplies the body position.
                if view.strike.is_some() || p.cast.is_some() {
                    own.facing = p.facing;
                }
            }
        }
        snapshot.viewer.training = Some(view);
        // Keep ordinary feedback first and stay within the projection's wire limits.
        snapshot.events.extend(
            feedback
                .into_iter()
                .take(crate::events::MAX_EVENTS_PER_PLAYER.saturating_sub(snapshot.events.len())),
        );
        let remaining =
            crate::projectile::MAX_VISIBLE_PROJECTILES.saturating_sub(snapshot.projectiles.len());
        if let Some(own) = snapshot.entities.first() {
            for mut shot in self
                .zone
                .projectile_views(own.position)
                .into_iter()
                .take(remaining)
            {
                shot.id = u16::MAX.wrapping_sub(shot.id);
                if snapshot.projectiles.iter().all(|host| host.id != shot.id) {
                    snapshot.projectiles.push(shot);
                }
            }
        }
        (buckets, rows)
    }
}

#[must_use]
pub fn exercise_ability(ability: u32) -> bool {
    crate::ability_by_id(crate::AbilityId::new(ability)).is_some_and(|a| exercise(a.effect))
}
