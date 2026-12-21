//! Speculative presentation of one ordinary sword strike. A server projection still owns the
//! battle, including the result, reward receipts and phase of all other actors.

use crate::ability_start::ProvisionalCast;
use mmorpg_core::{
    EntityKind, EntityRef, EntitySnapshot, EquipmentSlot, ItemId, MeleeStance, MovementPredictor,
    PlayerClass, PostureView, PredictedContact, PredictedStrike, RAGE_PER_HIT_DEALT, ResourceView,
    StrikeVariant, TraversalView, WeaponFamily, ZoneCommand, ZoneEvent, ZoneSnapshot,
    ability::ids::HEROIC_STRIKE, ability_by_id,
};
use mmorpg_greyhaven::greyhaven_vale::units::templates::TIMBER_WOLF;

const EXPIRES: u64 = (mmorpg_core::TICK_HZ as u64) / 2;
const CORRECTION: u64 = 6;

/// A short-lived local swing, keyed to one command in the session.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProvisionalSwing {
    pub sequence: u32,
    pub attack: PredictedStrike,
    pub contact_ticks: u16,
    pub facing: u16,
    pub active_ticks: u16,
}

/// A short-lived visual reaction. Its input sequence identifies it within the connection epoch.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProvisionalImpact {
    pub sequence: u32,
    pub target: EntityRef,
    pub damage: u16,
    pub geometry: mmorpg_core::BladeContact,
}

/// A presentation-only overlay. HP stays above zero until the zone projects a death.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CombatOverlay {
    pub swing: Option<ProvisionalSwing>,
    pub impact: Option<ProvisionalImpact>,
    pub target_health: Option<(EntityRef, f32)>,
    pub resource: Option<f32>,
    /// A pressed ability shown starting before the zone answers (#1764).
    pub cast: Option<ProvisionalCast>,
    /// The latest predicted start the zone refused, which stops showing.
    pub refused_cast: Option<u32>,
}

/// Values [`CombatOverlay::components`] packs.
const OVERLAY_COMPONENTS: usize = 25;

impl CombatOverlay {
    /// Packed cosmetic values for the browser's two Wasm modules. Empty means authority only.
    #[must_use]
    pub fn components(self) -> Vec<f64> {
        if self == Self::default() {
            return Vec::new();
        }
        let mut values = [-1.; OVERLAY_COMPONENTS];
        if let Some(cast) = self.cast {
            values[12] = f64::from(cast.sequence);
            values[13] = f64::from(cast.ability.get());
            values[14] = f64::from(cast.ticks);
            values[15] = f64::from(cast.elapsed);
            values[16] = f64::from(u8::from(cast.channel));
            values[17] = f64::from(cast.global_cooldown);
        }
        values[18] = self.refused_cast.map_or(-1., f64::from);
        if let Some(swing) = self.swing {
            values[0] = f64::from(swing.sequence);
            values[1] = f64::from(swing.contact_ticks);
            values[10] = f64::from(swing.facing);
            values[11] = f64::from(swing.active_ticks);
            match swing.attack {
                PredictedStrike::Basic { aim } => {
                    values[2] = 0.;
                    values[3] = aim.map_or(f64::from(i16::MAX) + 1., f64::from);
                }
                PredictedStrike::Directed { aim } => {
                    values[2] = 1.;
                    values[3] = f64::from(aim.side.code());
                    values[4] = f64::from(aim.height.code());
                }
            }
        }
        if let Some(impact) = self.impact {
            values[5] = f64::from(impact.sequence);
            values[6] = f64::from(impact.target.id());
            values[7] = f64::from(impact.damage);
            values[19..22].copy_from_slice(&impact.geometry.offset.map(f64::from));
            values[22] = f64::from(impact.geometry.part.code());
            values[23] = f64::from(impact.geometry.yaw);
            values[24] = f64::from(impact.geometry.rise);
        }
        if let Some((target, hp)) = self.target_health {
            // Only a Timber Wolf can be the projected target of this visual overlay.
            values[6] = f64::from(target.id());
            values[8] = f64::from(hp);
        }
        values[9] = self.resource.map_or(-1., f64::from);
        values.to_vec()
    }

    /// The page forwards these values between the two Wasm modules for rendering only.
    #[must_use]
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    pub fn from_components(values: &[f64]) -> Self {
        let &[
            swing,
            contact,
            attack,
            aim,
            height,
            impact,
            target,
            damage,
            hp,
            resource,
            facing,
            active,
            cast,
            ability,
            ticks,
            elapsed,
            channel,
            global_cooldown,
            refused_cast,
            x,
            y,
            z,
            part,
            yaw,
            rise,
        ] = values
        else {
            return Self::default();
        };
        let cast = (cast >= 0.).then(|| ProvisionalCast {
            sequence: cast as u32,
            ability: mmorpg_core::AbilityId::new(ability as u32),
            ticks: ticks as u16,
            elapsed: elapsed as u16,
            channel: channel > 0.,
            global_cooldown: global_cooldown as u16,
        });
        let refused_cast = (refused_cast >= 0.).then_some(refused_cast as u32);
        let attack = if attack == 0. {
            Some(PredictedStrike::Basic {
                aim: (aim <= f64::from(i16::MAX)).then_some(aim as i16),
            })
        } else {
            mmorpg_core::StrikeSide::from_code(aim as u8)
                .zip(mmorpg_core::StrikeHeight::from_code(height as u8))
                .map(|(side, height)| PredictedStrike::Directed {
                    aim: mmorpg_core::StrikeAim::new(side, height),
                })
        };
        let target = EntityRef::Creature(mmorpg_core::CreatureId::new(target as u32));
        Self {
            swing: attack
                .filter(|_| swing >= 0.)
                .map(|attack| ProvisionalSwing {
                    sequence: swing as u32,
                    attack,
                    contact_ticks: contact as u16,
                    facing: facing as u16,
                    active_ticks: active as u16,
                }),
            impact: mmorpg_core::hurt::BodyPart::from_code(part as u8)
                .filter(|_| impact >= 0.)
                .map(|part| ProvisionalImpact {
                    sequence: impact as u32,
                    target,
                    damage: damage as u16,
                    geometry: mmorpg_core::BladeContact {
                        offset: [x as i16, y as i16, z as i16],
                        part,
                        yaw: yaw as u16,
                        rise: rise as i8,
                    },
                }),
            target_health: (hp >= 0.).then_some((target, hp as f32)),
            resource: (resource >= 0.).then_some(resource as f32),
            cast,
            refused_cast,
        }
    }
}

/// Authority events that a matching provisional effect has already presented. Ordinals in
/// this list address only this projection's events. Other consumers get the original events.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PresentedCombatEvents {
    pub start: Option<(usize, u32)>,
    pub impact: Option<(usize, u32)>,
    /// The zone's start of a predicted ability (#1764).
    pub cast: Option<(usize, u32)>,
}

impl PresentedCombatEvents {
    /// Encodes the three optional ordinals and sequences for presentation in the page.
    #[must_use]
    pub fn components(self) -> Vec<f64> {
        if self == Self::default() {
            return Vec::new();
        }
        let encode = |entry: Option<(usize, u32)>| {
            entry.map_or([-1.; 2], |(index, sequence)| {
                [
                    f64::from(u32::try_from(index).unwrap_or(u32::MAX)),
                    f64::from(sequence),
                ]
            })
        };
        let [start, start_seq] = encode(self.start);
        let [impact, impact_seq] = encode(self.impact);
        let [cast, cast_seq] = encode(self.cast);
        vec![start, start_seq, impact, impact_seq, cast, cast_seq]
    }

    /// Reads the visual ordinals supplied by the page. These can only omit cosmetic animation.
    #[must_use]
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    pub fn from_components(values: &[f64]) -> Self {
        if let &[start, start_seq, impact, impact_seq, cast, cast_seq] = values {
            Self {
                start: (start >= 0.).then_some((start as usize, start_seq as u32)),
                impact: (impact >= 0.).then_some((impact as usize, impact_seq as u32)),
                cast: (cast >= 0.).then_some((cast as usize, cast_seq as u32)),
            }
        } else {
            Self::default()
        }
    }
}

/// Deterministic work of the ordinary hosted solo prediction.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct SoloCombatWork {
    pub entities_checked: u64,
    pub events_checked: u64,
    pub contacts_tested: u64,
}

#[derive(Clone)]
struct Candidate {
    wolf: EntitySnapshot,
    hand: Option<ItemId>,
    weapon: [u16; 2],
    stance: MeleeStance,
    rage: ResourceView,
    directed_cost: Option<u16>,
}

impl Candidate {
    fn from_snapshot(snapshot: &ZoneSnapshot, work: &mut SoloCombatWork) -> Option<Self> {
        let own = snapshot.entities.first()?;
        work.entities_checked += 1;
        let viewer = &snapshot.viewer;
        let target = viewer.target;
        let stance = viewer.stance?;
        let rage = viewer.resource?;
        let hand = snapshot.equipment?.item(EquipmentSlot::MainHand);
        let mut wolf = None;
        if snapshot.entities.len() == mmorpg_core::MAX_VISIBLE_ENTITIES
            || snapshot.party.is_some()
            || viewer.dead
            // A stagger or a fall (#1627) holds the viewer's strikes: nothing to predict.
            || viewer.hold.is_some()
            || viewer.training.is_some()
            || viewer.cast.is_some()
            || !snapshot.auras.is_empty()
            || viewer.class?.class != PlayerClass::Warden
            || own.entity() != EntityRef::Player(snapshot.viewer_id)
            || own.flags.weapon != Some(WeaponFamily::Sword)
            || own.flags.traversal != TraversalView::Free
            || own.flags.posture != PostureView::Free
            || own.flags.load.is_some()
            || !snapshot.target_detail.auras.is_empty()
            || !snapshot.summoned.is_empty()
        {
            return None;
        }
        for entity in &snapshot.entities[1..] {
            work.entities_checked += 1;
            if entity.kind == EntityKind::Player || entity.kind == EntityKind::Minion {
                return None;
            }
            let nearby = own.position[0].abs_diff(entity.position[0]) <= 700
                && own.position[2].abs_diff(entity.position[2]) <= 700;
            if !entity.flags.attackable || !(nearby || target == Some(entity.entity())) {
                continue;
            }
            // A second potential victim or a different selected target uses confirmed feedback.
            if wolf.is_some() || target.is_some_and(|target| target != entity.entity()) {
                return None;
            }
            wolf = Some(entity);
        }
        let wolf = wolf?;
        if wolf.kind != EntityKind::Creature
            || wolf.appearance != TIMBER_WOLF.get()
            || !wolf.flags.attackable
            || wolf.flags.dead
            || wolf.flags.evading
            || wolf.flags.tapped_by_other
            || (wolf.flags.in_combat && !wolf.flags.targets_viewer)
        {
            return None;
        }
        let ability = ability_by_id(HEROIC_STRIKE)?;
        let directed_cost = (viewer.level >= ability.level
            && viewer.trainer_access[0] & 1 == 0
            && viewer.trainer_access[1] & 1 == 0
            && viewer.global_cooldown == 0
            && !snapshot
                .cooldowns
                .iter()
                .any(|entry| entry.ability == HEROIC_STRIKE)
            && rage.value >= ability.cost)
            .then_some(ability.cost);
        Some(Self {
            wolf: wolf.clone(),
            hand,
            weapon: viewer.damage,
            stance,
            rage,
            directed_cost,
        })
    }
}

#[derive(Clone, Copy)]
struct Attempt {
    sequence: u32,
    attack: PredictedStrike,
    target: EntityRef,
    facing: u16,
    contact: u64,
    active: u16,
    accepted_start: bool,
    cancelled: bool,
    reacted: bool,
    predicted_contact: bool,
}

/// A single prediction and its short display correction, scoped to one connection.
#[derive(Default)]
pub struct SoloCombat {
    candidate: Option<Candidate>,
    attempt: Option<Attempt>,
    overlay: CombatOverlay,
    correction: Option<(u64, CombatOverlay)>,
    last_projection: Option<u64>,
    basic_busy_until: u64,
    pub(crate) work: SoloCombatWork,
}

impl SoloCombat {
    pub(crate) fn sent(
        &mut self,
        sequence: u32,
        command: ZoneCommand,
        tick: u64,
        movement: &MovementPredictor,
    ) {
        if let ZoneCommand::Move { facing, .. } = command
            && let Some(attempt) = &mut self.attempt
            && matches!(attempt.attack, PredictedStrike::Basic { .. })
            && !attempt.reacted
        {
            // Basic contact follows the player's current heading. An aimed slash has a fixed yaw.
            attempt.facing = facing;
        }
        let Some(candidate) = &self.candidate else {
            return;
        };
        let (facing, attack) = match command {
            ZoneCommand::Swing { facing, aim }
                if tick >= self.basic_busy_until && candidate.stance == MeleeStance::Planted =>
            {
                (facing, PredictedStrike::Basic { aim })
            }
            ZoneCommand::DirectedStrike {
                ability,
                facing,
                aim,
            } if ability == HEROIC_STRIKE.get() && candidate.directed_cost.is_some() => {
                (facing, PredictedStrike::Directed { aim })
            }
            ZoneCommand::Roll | ZoneCommand::Jump | ZoneCommand::SelectTarget(_) => {
                self.cancel(tick);
                return;
            }
            _ => return,
        };
        if self.attempt.is_some() {
            return;
        }
        let (startup, active) = match attack {
            PredictedStrike::Directed { .. } => movement.directed_timing().unwrap_or_default(),
            PredictedStrike::Basic { .. } => (attack.contact_ticks(candidate.hand), 0),
        };
        if matches!(attack, PredictedStrike::Basic { .. }) {
            self.basic_busy_until =
                tick + u64::from(
                    mmorpg_core::FamilyMelee::of(WeaponFamily::Sword)
                        .strike(StrikeVariant::First)
                        .interval_ticks,
                ) + u64::from(mmorpg_core::CHAIN_WINDOW_TICKS);
        }
        let contact = tick + u64::from(startup) + u64::from(active > 0);
        let resource = match attack {
            PredictedStrike::Directed { .. } => candidate
                .directed_cost
                .map(|cost| f32::from(candidate.rage.value.saturating_sub(cost))),
            PredictedStrike::Basic { .. } => None,
        };
        self.correction = None;
        self.overlay = CombatOverlay {
            swing: Some(ProvisionalSwing {
                sequence,
                attack,
                contact_ticks: startup,
                active_ticks: active,
                facing,
            }),
            resource,
            ..CombatOverlay::default()
        };
        self.attempt = Some(Attempt {
            sequence,
            attack,
            target: candidate.wolf.entity(),
            facing,
            contact,
            active,
            accepted_start: false,
            cancelled: false,
            reacted: false,
            predicted_contact: false,
        });
        self.step(tick, movement);
    }

    pub(crate) fn step(&mut self, tick: u64, movement: &MovementPredictor) {
        let Some(attempt) = self.attempt else { return };
        if tick >= attempt.contact + u64::from(attempt.active) + EXPIRES {
            self.finish(tick);
            return;
        }
        if attempt.cancelled || attempt.reacted {
            return;
        }
        let Some(candidate) = &self.candidate else {
            return;
        };
        let slice = if let PredictedStrike::Basic { .. } = attempt.attack {
            // A standing strike's blade meets the wolf on the first tick it passes it (#1618):
            // each tick of its approach tests the frames it passes then, the contact the rest.
            let countdown =
                mmorpg_core::PendingStrike::countdown(WeaponFamily::Sword, StrikeVariant::First);
            let Some(ticks) = attempt
                .contact
                .checked_sub(tick)
                .and_then(|ticks| u16::try_from(ticks).ok())
                .filter(|&ticks| ticks < countdown)
            else {
                return;
            };
            if mmorpg_core::trace::tick_frames(ticks, countdown).is_empty() {
                return;
            }
            Some(ticks)
        } else {
            if tick < attempt.contact {
                return;
            }
            let elapsed = tick - attempt.contact;
            if attempt.active == 0 {
                None
            } else if elapsed < u64::from(attempt.active) {
                u16::try_from(elapsed).ok()
            } else {
                return;
            }
        };
        self.work.contacts_tested += 1;
        let result = movement.solo_contact(
            (attempt.attack, slice),
            attempt.facing,
            &candidate.wolf,
            candidate.hand,
            candidate.weapon,
            match attempt.attack {
                PredictedStrike::Basic { .. } => MeleeStance::Planted,
                PredictedStrike::Directed { .. } => candidate.stance,
            },
        );
        self.attempt = Some(Attempt {
            reacted: result.is_some()
                || match attempt.attack {
                    PredictedStrike::Basic { .. } => slice == Some(0),
                    PredictedStrike::Directed { .. } => attempt.active == 0,
                },
            predicted_contact: result.is_some(),
            ..attempt
        });
        if matches!(attempt.attack, PredictedStrike::Basic { .. }) && result.is_some() {
            self.overlay.resource = Some(f32::from(
                candidate
                    .rage
                    .value
                    .saturating_add(RAGE_PER_HIT_DEALT)
                    .min(candidate.rage.max),
            ));
        }
        if let Some(PredictedContact {
            damage,
            health_percent,
            geometry,
        }) = result
        {
            self.overlay.target_health = Some((attempt.target, f32::from(health_percent)));
            self.overlay.impact = Some(ProvisionalImpact {
                sequence: attempt.sequence,
                target: attempt.target,
                damage,
                geometry,
            });
        }
    }

    fn cancel(&mut self, tick: u64) {
        if let Some(attempt) = &mut self.attempt {
            attempt.cancelled = true;
            self.start_correction(tick);
        }
    }

    fn start_correction(&mut self, tick: u64) {
        if self.overlay != CombatOverlay::default() {
            self.correction = Some((tick, self.overlay));
            self.overlay = CombatOverlay::default();
        }
    }

    fn finish(&mut self, tick: u64) {
        self.attempt = None;
        self.start_correction(tick);
    }

    /// Observes newer authoritative state before replay and returns matched visual event indices.
    pub(crate) fn observe(&mut self, snapshot: &ZoneSnapshot, tick: u64) -> PresentedCombatEvents {
        let mut shown = PresentedCombatEvents::default();
        if self
            .last_projection
            .is_some_and(|last| snapshot.tick <= last)
        {
            return shown;
        }
        self.last_projection = Some(snapshot.tick);
        self.candidate = Candidate::from_snapshot(snapshot, &mut self.work);
        let viewer = EntityRef::Player(snapshot.viewer_id);
        let mut result = false;
        let mut matched_contact = false;
        for (index, event) in snapshot.events.iter().enumerate() {
            self.work.events_checked += 1;
            match *event {
                ZoneEvent::StrikeBegan {
                    source,
                    family,
                    variant,
                    contact,
                    aim,
                } if source == viewer => {
                    // A chain not covered by this model retains its full zone presentation.
                    self.basic_busy_until = tick
                        + u64::from(contact)
                        + u64::from(
                            mmorpg_core::FamilyMelee::of(family)
                                .strike(variant)
                                .interval_ticks,
                        )
                        + u64::from(mmorpg_core::CHAIN_WINDOW_TICKS);
                    if let Some(attempt) = &mut self.attempt
                        && snapshot.acknowledged_sequence >= attempt.sequence
                        && family == WeaponFamily::Sword
                        && variant == StrikeVariant::First
                        && attempt.attack == (PredictedStrike::Basic { aim })
                    {
                        attempt.accepted_start = true;
                        shown.start = Some((index, attempt.sequence));
                    }
                }
                ZoneEvent::SwingBegan {
                    source,
                    ability,
                    aim,
                    facing,
                    ..
                } if source == viewer => {
                    if let Some(attempt) = &mut self.attempt
                        && snapshot.acknowledged_sequence >= attempt.sequence
                        && ability == HEROIC_STRIKE
                        && attempt.facing == facing
                        && attempt.attack == (PredictedStrike::Directed { aim })
                    {
                        attempt.accepted_start = true;
                        shown.start = Some((index, attempt.sequence));
                    }
                }
                ZoneEvent::StrikeSwept {
                    source,
                    ability,
                    aim,
                    ..
                } if source == viewer => {
                    if let Some(attempt) = &mut self.attempt
                        && snapshot.acknowledged_sequence >= attempt.sequence
                        && ability == HEROIC_STRIKE
                        && attempt.attack == (PredictedStrike::Directed { aim })
                    {
                        attempt.accepted_start = true;
                        if attempt.active == 0 {
                            shown.start = Some((index, attempt.sequence));
                        }
                        result = true;
                        matched_contact = true;
                    }
                }
                ZoneEvent::AttackPerformed { source, .. } if source == viewer => {
                    if self.attempt.is_some_and(|attempt| {
                        attempt.accepted_start
                            && matches!(attempt.attack, PredictedStrike::Basic { .. })
                    }) {
                        result = true;
                        matched_contact = true;
                    }
                }
                ZoneEvent::DamageDealt { source, target, .. } if source == viewer => {
                    if matched_contact
                        && let Some(attempt) = self.attempt
                        && attempt.predicted_contact
                        && attempt.target == target
                    {
                        shown.impact = Some((index, attempt.sequence));
                    }
                }
                ZoneEvent::Error { .. }
                    if self.attempt.is_some_and(|attempt| {
                        !attempt.accepted_start
                            && snapshot.acknowledged_sequence >= attempt.sequence
                    }) =>
                {
                    result = true;
                }
                ZoneEvent::Evade { source, target }
                    if source == viewer
                        && self.attempt.is_some_and(|attempt| {
                            attempt.target == target
                                && snapshot.acknowledged_sequence >= attempt.sequence
                        }) =>
                {
                    result = true;
                }
                _ => {}
            }
        }
        if result {
            self.finish(tick);
        } else if self
            .candidate
            .as_ref()
            .map(|candidate| candidate.wolf.entity())
            != self.attempt.map(|attempt| attempt.target)
        {
            self.cancel(tick);
        }
        shown
    }

    /// The current short-lived display correction against the latest received view.
    #[must_use]
    pub fn overlay(&self, tick: u64) -> CombatOverlay {
        let Some((started, previous)) = self.correction else {
            return self.overlay;
        };
        let remaining = (started + CORRECTION).saturating_sub(tick);
        if remaining == 0 {
            return self.overlay;
        }
        let Some(candidate) = &self.candidate else {
            return CombatOverlay::default();
        };
        #[allow(clippy::cast_precision_loss)]
        let blend = (remaining as f32) / (CORRECTION as f32);
        CombatOverlay {
            swing: None,
            impact: None,
            target_health: previous
                .target_health
                .filter(|(target, _)| *target == candidate.wolf.entity())
                .map(|(target, hp)| {
                    let actual = f32::from(candidate.wolf.health_percent);
                    (target, (hp - actual).mul_add(blend, actual))
                }),
            resource: previous.resource.map(|resource| {
                let actual = f32::from(candidate.rage.value);
                (resource - actual).mul_add(blend, actual)
            }),
            cast: None,
            refused_cast: None,
        }
    }
}
