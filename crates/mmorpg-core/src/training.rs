//! Greyhaven Outpost's combat practice yard (#1466).
use crate::greyhaven_vale::units::templates;
use crate::{CreatureId, CreatureTemplateId, EntityRef, PlayerId, ZoneSimulation};

/// A stationary creature prop and the scale of its settlement scarecrow model (thousandths).
pub struct Dummy {
    pub id: CreatureId,
    pub template: CreatureTemplateId,
    pub position: [i32; 2],
    pub scale: u16,
}

/// Facing the east wall of the keep from the gate road, the small dummy is on the left.
pub const DUMMIES: [Dummy; 3] = [
    Dummy {
        id: CreatureId::new(905),
        template: templates::SMALL_DUMMY,
        position: [-600, 375],
        scale: 650,
    },
    Dummy {
        id: CreatureId::new(906),
        template: templates::TALL_DUMMY,
        position: [-600, 200],
        scale: 1200,
    },
    Dummy {
        id: CreatureId::new(907),
        template: templates::ARMORED_DUMMY,
        position: [-600, 15],
        scale: 900,
    },
];

/// The yard between the keep and the north gate road, in centimetres.
pub const fn within_yard([x, y, z]: [i32; 3]) -> bool {
    x >= -735 && x <= -230 && z >= -245 && z <= 655 && y >= 0 && y <= 550
}

impl ZoneSimulation {
    pub(crate) fn is_training_dummy(&self, unit: EntityRef) -> bool {
        let EntityRef::Creature(id) = unit else {
            return false;
        };
        if !(905..=907).contains(&id.get()) {
            return false;
        }
        self.content
            .creature_spawn(id)
            .and_then(|spawn| self.content.creature_template(spawn.template))
            .is_some_and(|template| template.prop() == Some(crate::PropKind::TrainingDummy))
    }

    /// The authority checks the character and the zone's content, including on hosted joins.
    #[must_use]
    pub fn in_training_yard(&self, player: PlayerId) -> bool {
        self.player_position(player)
            .is_ok_and(|at| within_yard([at.x, at.y, at.z]))
            && self.is_training_dummy(EntityRef::Creature(DUMMIES[1].id))
    }
}

/// Training-only controls over the authenticated sender's own character.
#[derive(Clone, Copy, Debug, Eq, PartialEq, strum::VariantArray)]
#[repr(u8)]
pub enum Control {
    ResetResource = 0,
    RefillResource = 1,
    ResetCooldowns = 2,
    ClearStats = 3,
}

impl Control {
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::ResetResource),
            1 => Some(Self::RefillResource),
            2 => Some(Self::ResetCooldowns),
            3 => Some(Self::ClearStats),
            _ => None,
        }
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
                    && usize::from(a.dummy) < DUMMIES.len()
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
    pub(crate) fn with_training_ability<T>(
        &mut self,
        source: EntityRef,
        ability: crate::AbilityId,
        resolve: impl FnOnce(&mut Self) -> T,
    ) -> T {
        let prior = self.training_ability.replace((source, ability));
        let result = resolve(self);
        self.training_ability = prior;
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

    pub(crate) fn start_training(&mut self, id: PlayerId, now: u64) {
        if self.practising(id) || !self.in_training_yard(id) || self.player_in_combat(id) {
            return;
        }
        let source = EntityRef::Player(id);
        let Some(p) = self.players.get_mut(&id) else {
            return;
        };
        // An ordinary cast, buff or shot must finish before practice takes any clocks.
        if !p.is_alive()
            || p.cast.is_some()
            || !p.auras.is_empty()
            || p.swing.is_some()
            || p.melee != crate::MeleeState::default()
            || p.strike_recovery != 0
            || p.combo.is_some()
            || self
                .projectiles
                .values()
                .any(|shot| shot.owner == source && !shot.is_stuck())
        {
            return;
        }
        let mut journal = Journal::default();
        journal.view.started = now;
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
        p.swing_queued = false;
        p.swing = None;
        p.melee = crate::MeleeState::default();
        p.combo = None;
        p.strike_recovery = 0;
        p.cast = None;
        let source = EntityRef::Player(id);
        self.projectiles.retain(|_, shot| shot.owner != source);
        for dummy in &DUMMIES {
            if let Some(target) = self.creatures.get_mut(&dummy.id) {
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
            Control::ClearStats => {
                session.journal = Journal::default();
                session.journal.view.started = now;
            }
            Control::ResetCooldowns => {
                p.global_cooldown = 0;
                p.global_cooldown_total = 0;
                p.cooldowns.clear();
            }
            Control::ResetResource | Control::RefillResource => {
                let Some(choice) = p.class else {
                    return Some((crate::ErrorCode::NoClass, None));
                };
                let kind = choice.class.resource();
                p.resource = crate::class::ResourceClock {
                    value: if control == Control::RefillResource {
                        kind.max(p.level)
                    } else {
                        kind.start(p.level)
                    },
                    ..Default::default()
                };
            }
        }
        None
    }

    pub(crate) fn training_event(&mut self, id: PlayerId, event: crate::ZoneEvent) {
        use crate::ZoneEvent::{Blocked, DamageDealt, Miss};
        let Some(session) = self.players.get_mut(&id).and_then(|p| p.training.as_mut()) else {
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
            Blocked { source, target, .. } => (source, target, 0, Outcome::Block),
            _ => return,
        };
        if source != EntityRef::Player(id) {
            return;
        }
        let Some(dummy) = DUMMIES
            .iter()
            .position(|dummy| EntityRef::Creature(dummy.id) == target)
        else {
            return;
        };
        session.journal.record(Attack {
            tick: self.tick.saturating_add(1),
            ability: self
                .training_ability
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
