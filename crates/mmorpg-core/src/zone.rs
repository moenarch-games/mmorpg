//! The zone simulation: construction, admission, commands, player movement
//! and the fixed tick order. Combat, creature AI, projections and canonical
//! snapshots are further `impl ZoneSimulation` blocks in their own modules.

use std::collections::BTreeMap;
use std::sync::Arc;

use crate::physics::{RigidBody, Vec3i, World};
use sim_movement::walk;

use crate::creature::CreatureState;
use crate::entity::{WORLD_LIMIT_BODY_BASE, body_id};
use crate::interest::InterestIndex;
use crate::rng::ZoneRng;
use crate::snapshot::PlayerIntent;
use crate::trig::{self, YAW_QUARTER_TURN};
use crate::unit::{PLAYER_START_LEVEL, player_max_health};
use crate::{
    CreatureId, EntityRef, InterestMaintenanceStats, JUMP_VELOCITY_SUBUNITS_PER_TICK,
    MAX_CONTENT_COORDINATE_UNITS, MAX_PLAYERS_PER_ZONE, PLAYER_HALF_EXTENTS_UNITS, PlayerId,
    RUN_SPEED_SUBUNITS_PER_TICK, ZoneCommand, ZoneContent, ZoneDefinition, ZoneError, ZoneEvent,
    ZoneId,
};

/// Discrete intents (targeting, attacking, releasing) a player may queue
/// between two ticks. Further intents are accepted and dropped, and the next
/// tick reports [`crate::ErrorCode::TooManyIntents`] once.
pub const MAX_PENDING_INTENTS: usize = 16;

/// How far ahead of a player's last accepted command sequence a new one may be (#1151). Clients
/// number their commands consecutively and keep the count across a resume and a handoff, so a
/// gap only spans commands that never arrived: 65 536 is almost an hour of 20 Hz movement
/// resends. A sequence further ahead fails closed, so one garbage value (`u32::MAX`) cannot
/// exhaust the player's sequences for the rest of its session.
pub const MAX_SEQUENCE_GAP: u32 = 1 << 16;

/// Separates the loot streams from the combat streams of the same seed.
pub(crate) const LOOT_STREAM_SALT: u64 = 0x6c6f_6f74_2f76_3031;

/// The engine sweeps motion, so any positive thickness stops a body; a thick
/// slab also keeps contact correction pushing overlapping bodies back inside.
const WORLD_LIMIT_THICKNESS_UNITS: i32 = 1_000;
pub(crate) const PLAYER_HALF_EXTENTS: Vec3i = Vec3i::new(
    PLAYER_HALF_EXTENTS_UNITS[0],
    PLAYER_HALF_EXTENTS_UNITS[1],
    PLAYER_HALF_EXTENTS_UNITS[2],
);

/// One validated movement axis; the wire and canonical form is `-1`, `0` or `1`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum Axis {
    Negative,
    #[default]
    Zero,
    Positive,
}

impl Axis {
    pub(crate) fn new(value: i8) -> Result<Self, ZoneError> {
        match value {
            -1 => Ok(Self::Negative),
            0 => Ok(Self::Zero),
            1 => Ok(Self::Positive),
            _ => Err(ZoneError::new(
                "movement components must be between -1 and 1",
            )),
        }
    }

    pub(crate) const fn get(self) -> i8 {
        match self {
            Self::Negative => -1,
            Self::Zero => 0,
            Self::Positive => 1,
        }
    }
}

/// Authoritative state of one admitted player.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct PlayerState {
    pub(crate) facing: u16,
    pub(crate) forward: Axis,
    pub(crate) strafe: Axis,
    pub(crate) jump_pending: bool,
    /// Held swim ascent (+1) or descent (-1) (#274).
    pub(crate) rise: Axis,
    /// Breath and drowning clock (#274).
    pub(crate) breath: crate::Breath,
    /// The held shield guard and its break recovery (#156).
    pub(crate) guard: crate::GuardState,
    /// Airborne state and landing recovery of every class; Warden melee
    /// waits it out (#155).
    pub(crate) landing: crate::LandingState,
    /// In deep water after the last physics step: the action graph's swim
    /// (#413). Derived from the body's position, so not canonical; a
    /// restored zone derives it again.
    pub(crate) swimming: bool,
    /// A climb or mantle in progress (#490); canonical.
    pub(crate) traversal: crate::Traversal,
    /// The ground or seat the player sits on (#619); canonical.
    pub(crate) sitting: crate::Sitting,
    /// A pending press, a dodge roll in progress or its cooldown (#516); canonical.
    pub(crate) roll: crate::Roll,
    /// The roll or landing the zone has ended while the clients still draw the body finishing
    /// it (#1692), whose tail its volumes follow; canonical.
    pub(crate) tail: Option<crate::hurt_volume::TrackTail>,
    /// The walk's drive, time off the ground and buffered jump (#1763,
    /// `sim_movement::feel`); canonical.
    pub(crate) footing: sim_movement::Footing,
    /// The `[forward, up]` launch (cm/s) of an edge's follow-up resolved this
    /// tick (#413). Set by intents and spent by the same tick's movement, so
    /// never present between ticks and not canonical.
    pub(crate) impulse: Option<[i32; 2]>,
    /// A running authored action of the experimental graph (#414). Zone
    /// setup like the graph itself, so not canonical: a restored zone runs
    /// the baseline, which authors none.
    pub(crate) authored: Option<crate::action::authored::AuthoredRun>,
    /// Pressed and released ability inputs, in arrival ticks, while an
    /// experimental graph has hold-to-charge or chord triggers (#414). Zone
    /// setup like a running authored action, so not canonical.
    pub(crate) holds: crate::action::authored::Holds,
    /// A confirmed slash's pending Shield Bash follow-up (#157).
    pub(crate) combo: Option<crate::ComboOpening>,
    /// Ticks left of a directed strike's committed recovery; a guard raised
    /// meanwhile waits to protect (#156, Atlas 5.2.39, 5.2.41).
    pub(crate) strike_recovery: u16,
    /// A running timed swing (#679); canonical.
    pub(crate) swing: Option<crate::Swing>,
    /// The basic strike's chain and pending strike (#885); canonical.
    pub(crate) melee: crate::MeleeState,
    /// The fighter's whole state under the fresh rules (#1904): its `sim_fight::Fighter`, where
    /// it looks and the fight weapon in hand; canonical. Quiet outside them.
    pub(crate) fight: crate::FightState,
    /// The destructible piece the player is repairing (#305).
    pub(crate) repairing: Option<crate::PieceId>,
    pub(crate) last_sequence: u32,
    pub(crate) spawn_slot: u16,
    pub(crate) level: u8,
    pub(crate) experience: u32,
    pub(crate) copper: u32,
    pub(crate) inventory: crate::revisioned::Revisioned<crate::Inventory>,
    pub(crate) inventory_revision: u64,
    /// Equipped items; they share the bag's revision and sheet.
    pub(crate) equipment: crate::revisioned::Revisioned<crate::Equipment>,
    /// Zero means dead.
    pub(crate) health: u32,
    pub(crate) target: Option<EntityRef>,
    /// A pressed swing (#517) waiting for the swing timer; it resolves toward `facing`.
    pub(crate) swing_queued: bool,
    /// The queued swing's camera aim (#1319); `None` aims at each body.
    pub(crate) swing_aim: Option<i16>,
    /// Ticks until the next swing may happen.
    pub(crate) swing_timer: u16,
    /// Ticks the player stays in combat after dealing or taking an attack.
    pub(crate) combat_timer: u16,
    pub(crate) environmental_damage_until: u64,
    /// The owner's explicit draw/sheathe choice; not the threat timer (#802).
    pub(crate) weapon_drawn: bool,
    /// Ticks spent out of combat, driving regeneration.
    pub(crate) calm_ticks: u16,
    /// Discrete intents in sequence order, consumed by the next tick.
    pub(crate) intents: Vec<crate::QueuedIntent>,
    /// A well-formed intent arrived while `intents` was full and was dropped.
    pub(crate) intents_dropped: bool,
    /// The latest zone tick a command reported having observed (#415).
    pub(crate) last_observed: u64,
    /// Events of the current tick.
    pub(crate) events: Vec<ZoneEvent>,
    /// The one-time class choice; `None` keeps the class-agnostic baseline.
    pub(crate) training: Option<Box<crate::training::Session>>,
    pub(crate) class: Option<crate::ClassChoice>,
    /// The class resource and its regeneration timers (zero without a class).
    pub(crate) resource: crate::class::ResourceClock,
    pub(crate) global_cooldown: u16,
    /// The length the running global cooldown began with, which haste may shorten (#884);
    /// the action bar sweeps over it (#885).
    pub(crate) global_cooldown_total: u16,
    /// Running cooldowns ordered by ability.
    pub(crate) cooldowns: Vec<crate::Cooldown>,
    /// Ticks until Reset Character may be used again (#1588); canonical and durable.
    pub(crate) reset_cooldown: u16,
    pub(crate) cast: Option<crate::CastState>,
    /// Auras in slot order.
    pub(crate) auras: Vec<crate::Aura>,
    /// Divine Reckoning pools (#936) in creature order; canonical.
    pub(crate) reckoning: Vec<crate::Harm>,
    /// The first tick the player may speak again.
    pub(crate) chat_ready_at: u64,
    /// Chat lines heard this tick.
    pub(crate) chat: Vec<crate::ChatLine>,
    /// Active and turned-in quests.
    pub(crate) quests: crate::revisioned::Revisioned<crate::QuestLog>,
    /// Waystones the character unlocked by exploration (#145).
    pub(crate) waystones: crate::revisioned::Revisioned<crate::WaystoneSet>,
    /// Named areas the character discovered (#916): each paid its discovery experience once.
    pub(crate) discoveries:
        crate::revisioned::Revisioned<std::collections::BTreeSet<crate::AreaId>>,
    /// Weapon-family mastery (#915), durable, and the practice banked against living foes.
    pub(crate) mastery: crate::WeaponMastery,
    pub(crate) practice: Vec<crate::Practice>,
    /// Discovery caches the character opened (#913), each rewarded once.
    pub(crate) caches: std::collections::BTreeSet<u32>,
    /// Rare enemies recorded in the character's journal (#1388), each once.
    pub(crate) rares: crate::revisioned::Revisioned<std::collections::BTreeSet<u32>>,
    /// The durable character bound to this session (`None` for session-only players), and its
    /// depths receipts (#404).
    pub(crate) character: Option<crate::CharacterId>,
    pub(crate) depths: crate::revisioned::Revisioned<crate::DepthsRecord>,
    /// Cosmetic appearance (#1371): no gameplay effect.
    pub(crate) appearance: crate::Appearance,
}

impl PlayerState {
    /// Ends the global cooldown and every ability's.
    pub(crate) fn reset_cooldowns(&mut self) {
        self.global_cooldown = 0;
        self.global_cooldown_total = 0;
        self.cooldowns.clear();
    }

    /// Sets the class resource to its maximum or its start; `false` without a class.
    pub(crate) fn reset_resource(&mut self, full: bool) -> bool {
        let Some(kind) = self.class.map(|choice| choice.class.resource()) else {
            return false;
        };
        self.resource = crate::class::ResourceClock {
            value: if full {
                kind.max(self.level)
            } else {
                kind.start(self.level)
            },
            ..Default::default()
        };
        true
    }

    /// Commits a staged `bag`, and the equipment `hands` staged with it, all or nothing (#1269):
    /// the bag revision clients address advances by one exactly when either changed. A
    /// revision that cannot advance refuses with `InvalidInventoryMove` and changes nothing.
    pub(crate) fn commit_bag(
        &mut self,
        bag: crate::revisioned::Revisioned<crate::Inventory>,
        hands: Option<crate::Equipment>,
    ) -> Result<(), crate::ErrorCode> {
        let hands = hands.filter(|hands| *hands != *self.equipment);
        if bag == self.inventory && hands.is_none() {
            return Ok(());
        }
        let revision = self
            .inventory_revision
            .checked_add(1)
            .ok_or(crate::ErrorCode::InvalidInventoryMove)?;
        if bag != self.inventory {
            self.inventory = bag;
        }
        if let Some(hands) = hands {
            // Health follows a changed maximum (#1370): a loan taken back (#1019) lowers it as
            // taking the item off would, so the state stays restorable.
            let old_max = self.max_health();
            // A fresh fighter fights with what its hands hold (#1908): with other items in
            // them, what it did with the old ones ends.
            let held = |equipment: &crate::Equipment| {
                [
                    crate::EquipmentSlot::MainHand,
                    crate::EquipmentSlot::OffHand,
                ]
                .map(|slot| equipment.item(slot))
            };
            if held(&hands) != held(&self.equipment) {
                self.fight_rearmed();
            }
            *self.equipment = hands;
            if self.health > 0 {
                self.health =
                    crate::equipment::follow_max_health(self.health, old_max, self.max_health());
            }
        }
        self.inventory_revision = revision;
        Ok(())
    }

    pub(crate) fn new(spawn_slot: u16) -> Self {
        Self {
            facing: 0,
            forward: Axis::Zero,
            strafe: Axis::Zero,
            jump_pending: false,
            rise: Axis::Zero,
            breath: crate::Breath::FULL,
            guard: crate::GuardState::default(),
            landing: crate::LandingState::default(),
            swimming: false,
            traversal: crate::Traversal::Free,
            sitting: crate::Sitting::No,
            roll: crate::Roll::Ready,
            tail: None,
            footing: sim_movement::Footing::STILL,
            impulse: None,
            authored: None,
            holds: crate::action::authored::Holds::default(),
            combo: None,
            strike_recovery: 0,
            swing: None,
            repairing: None,
            last_sequence: 0,
            spawn_slot,
            level: PLAYER_START_LEVEL,
            experience: 0,
            copper: 0,
            inventory: crate::Inventory::starter().into(),
            inventory_revision: 1,
            equipment: crate::Equipment::default().into(),
            health: player_max_health(PLAYER_START_LEVEL),
            target: None,
            swing_queued: false,
            swing_aim: None,
            swing_timer: 0,
            melee: crate::MeleeState::default(),
            fight: crate::FightState::default(),
            combat_timer: 0,
            environmental_damage_until: 0,
            weapon_drawn: false,
            calm_ticks: 0,
            intents: Vec::new(),
            intents_dropped: false,
            last_observed: 0,
            events: Vec::new(),
            training: None,
            class: None,
            resource: crate::class::ResourceClock::default(),
            global_cooldown: 0,
            global_cooldown_total: 0,
            cooldowns: Vec::new(),
            reset_cooldown: 0,
            cast: None,
            auras: Vec::new(),
            reckoning: Vec::new(),
            chat_ready_at: 0,
            chat: Vec::new(),
            quests: crate::QuestLog::default().into(),
            waystones: crate::WaystoneSet::EMPTY.into(),
            discoveries: std::collections::BTreeSet::new().into(),
            mastery: crate::WeaponMastery::default(),
            practice: Vec::new(),
            caches: std::collections::BTreeSet::new(),
            rares: std::collections::BTreeSet::new().into(),
            character: None,
            depths: crate::DepthsRecord::default().into(),
            appearance: crate::Appearance::DEFAULT,
        }
    }

    pub(crate) const fn is_alive(&self) -> bool {
        self.health > 0
    }

    /// Level health plus the equipped stamina's bonus; appearance never changes it (#1370).
    pub(crate) fn max_health(&self) -> u32 {
        crate::equipment::max_health(self.level, &self.equipment)
    }

    /// The class damage bonus of the equipped primary stat.
    pub(crate) fn damage_bonus(&self) -> u16 {
        self.equipment
            .totals()
            .damage_bonus(self.class.map(|choice| choice.class))
    }

    /// The melee range with the equipment bonus on both ends.
    pub(crate) fn melee_damage(&self) -> [u16; 2] {
        let [low, high] = crate::unit::player_damage(self.level);
        let bonus = self.damage_bonus();
        [low + bonus, high + bonus]
    }
}

/// Diagnostic work for the latest attempted tick. Creation and recovery start
/// at zero. These counters never enter canonical state or player projections.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ZoneTickWork {
    /// Living creatures whose AI decision was evaluated, including idle units.
    pub creature_ai_evaluations: usize,
    /// Creature visits of the tick's creature systems (decisions, casts, auras, swings and
    /// corpse timers, #1086): each system visits only the creatures its activity bit holds.
    pub creatures_visited: usize,
    /// Navigation routes searched (#307): one per creature or minion whose straight way is
    /// blocked, and none while neither its cell, its goal's nor static geometry changes.
    pub routes_searched: usize,
    /// Interest query results that outgrew their buffer during the tick, so allocated
    /// (#1086): the creature tick's own queries reuse warm buffers.
    pub interest_query_allocations: usize,
    /// Deferred zone payouts the tick visited, paid or dropped (#1112); at most the tick's
    /// grant bound plus the dropped ones, and none while the backlog is empty.
    pub deferred_rewards_visited: usize,
    /// Expiry of incident receipts (#1128): on a tick whose raid or cart floor rose, one visit
    /// per player with receipts plus one per dropped receipt; otherwise only the previous
    /// tick's dropped grants, and none without reward tracking.
    pub incident_receipts_visited: usize,
    /// Escorts the escort step visited (#1019): each running escort once, following or resting.
    pub escorts_advanced: usize,
    /// Trail points the escort followers examined (#1019): a step's worth per following escort,
    /// however long its trail.
    pub escort_trail_points: usize,
    /// Confrontations checked for a foe out of its fight (#1019): the content's, every tick.
    pub confrontations_checked: usize,
    /// Loads the carry step visited (#1077): each carried or set-down load once.
    pub loads_visited: usize,
    /// Construction sites the construction step visited (#1019): each content site once.
    pub constructions_visited: usize,
    /// Seals and wards the mechanism step visited (#1019): each content seal and ward once.
    pub mechanisms_visited: usize,
    /// Bodies the mechanism step's chamber queries returned (#1019): only while an open seal is due to
    /// close, the bodies in its chamber's box, never the zone's idle players.
    pub seal_bodies_checked: usize,
    /// Raiders on the assault the raid step checked against the objective and, in a defence,
    /// its civilians (#1019): each living assault raider once.
    pub raid_raiders_visited: usize,
    /// Raid sites the raid step visited (#1019): each content site once, every tick.
    pub raid_sites_visited: usize,
    /// Strays the flock step visited (#1019): each content stray once, every tick.
    pub strays_visited: usize,
    /// Ways a driven stray tested for a blocker (#1019): at most five per stray a player drives.
    pub stray_ways_tested: usize,
    /// Prowlers the flock step visited (#1019): each prowler of a running watch once.
    pub prowlers_visited: usize,
    /// Supply patrols the supply step visited (#1019): each content patrol once, every tick.
    pub supply_patrols_visited: usize,
    /// Patrol members the supply step visited (#1019): each member of a run under way or at rest
    /// once.
    pub supply_members_visited: usize,
    /// Crossings the crossing step visited (#1019): each content crossing once, every tick.
    pub crossings_visited: usize,
    /// Crossing raiders the crossing step visited (#1019): each raider of a crossing under
    /// way once.
    pub crossing_raiders_visited: usize,
    /// Standing smoke clouds the smoke step visited (#949): each once, and none while none stands.
    pub smoke_clouds_visited: usize,
    /// Threat entries the creature decisions looked up against the standing smoke clouds (#949):
    /// each engaged creature's table once, and none while no cloud stands.
    pub smoke_entries_checked: usize,
    /// Player timed swings the swing step advanced (#1496): each swinging player once.
    pub player_swings_advanced: usize,
    /// Player IDs collected for the earlier cast and channel resolver.
    pub player_cast_candidates: usize,
    /// Player casts and channels the cast step advanced (#1496): each casting player once.
    pub player_casts_advanced: usize,
    /// Projectiles the projectile step advanced (#1496): each flying or stuck one once.
    pub projectiles_advanced: usize,
    /// Damage the tick dealt to players and creatures (training dummies included), each
    /// non-zero application its observers hear of once (#1496).
    pub damage_applications: usize,
    /// Bodies whose hurt volumes the tick placed for an attack (#1539).
    pub hurt_bodies_placed: usize,
    /// Hurt volumes those attacks tested (#1539): one per volume of each body a hit shape met.
    pub hurt_volume_tests: usize,
    /// Distances those tests evaluated (#1539): a slash or flight against one volume counts
    /// its search.
    pub hurt_distance_evaluations: usize,
    /// Whole-body bound tests those attacks ran before placing a body (#1653): one each, a
    /// distance or two and a turn.
    pub hurt_bound_tests: usize,
    /// Bodies a bound test ruled out, never placed or tested volume by volume (#1653).
    pub hurt_bound_rejections: usize,
    /// Basic strikes traced a second time turned toward a body they missed (#1764, the zone's
    /// aim magnetism): at most one per candidate a sweep tick, its volume tests counted above.
    pub strike_retraces: usize,
    /// Courtyard sparring partner lookups of the release step (#1584): one every tick.
    pub sparring_lookups: usize,
    /// Threat entries of the living sparring partner the release step checked for a recruit out
    /// of the lesson (#1584): its table once a tick, empty while it fights nobody.
    pub sparring_threat_scanned: usize,
    /// Hit reactions the reaction step advanced or ended (#1627): each running one once.
    pub reactions_advanced: usize,
    /// Roll and landing tails the tail step advanced or ended (#1692): each running one once.
    pub tails_advanced: usize,
    /// Bodies a sword strike threw along its cut (#1802): at most one per body it carved through.
    pub cleave_throws: usize,
    /// Fighters the fresh fight rules ticked (#1904): each player of a zone that plays by them
    /// once, none elsewhere.
    pub fight_fighters_ticked: usize,
    /// Samples of a cutting limb's lines the fresh fight rules' cuts took (#1904): at most
    /// `sim_fight::SWEEP_STEPS` per cutting fighter.
    pub fight_sweep_samples: usize,
    /// Bodies placed near a cutting fighter for those samples to be tested against (#1904):
    /// each attackable unit in reach once per cutting fighter.
    pub fight_cut_bodies: usize,
    /// Blows accepted to land together at the end of the tick's combat (#1912): a unit once per
    /// cut that touched it, an ability that strikes at once, a foe's blow.
    pub fight_blows_accepted: usize,
    /// Foes whose attack side ticked (#1916): each creature fighting on a skeleton with an
    /// attack, a crouch or a flinch running, once; a foe at rest is not visited.
    pub foe_attacks_ticked: usize,
    /// Samples of a foe's club line its cuts took (#1916): at most `sim_fight::SWEEP_STEPS` per
    /// cutting foe.
    pub foe_sweep_samples: usize,
    /// Bodies placed for a cutting foe's samples (#1916): each unit it fights, once a cut.
    pub foe_cut_bodies: usize,
    /// Looks at an engaged creature's chase (#1882): one per creature every
    /// [`crate::PURSUIT_CHECK_TICKS`] ticks, none for a creature at rest.
    pub pursuit_checks: usize,
    /// The engine's own report, present only after a successful physics step.
    pub physics: Option<crate::physics::StepStats>,
}

pub struct ZoneSimulation {
    pub(crate) rewards: Option<crate::RewardHistory>,
    pub(crate) zone_id: ZoneId,
    pub(crate) tick: u64,
    pub(crate) world: World,
    pub(crate) content: Arc<ZoneContent>,
    pub(crate) rng: ZoneRng,
    pub(crate) loot_rng: ZoneRng,
    /// The host's secret world seed (#1111), mixed into every seed the content declares; 0
    /// keeps the content seed alone. Canonical, never projected, not part of the content.
    pub(crate) world_seed: u64,
    pub(crate) players: BTreeMap<PlayerId, PlayerState>,
    pub(crate) creatures: crate::creature_store::CreatureStore,
    pub(crate) interest: InterestIndex,
    pub(crate) interest_work: InterestMaintenanceStats,
    pub(crate) tick_work: ZoneTickWork,
    /// The hurt-volume tests' work this tick (#1539); never canonical state.
    pub(crate) hurt_counters: crate::hurt_volume::HurtCounters,
    /// The combat decisions this tick made, while a replay explains it (#1785); never canonical.
    pub(crate) explain: Option<Vec<crate::explain::Explained>>,
    /// Reused buffers of the creature tick (#1086); never canonical state.
    pub(crate) creature_scratch: crate::creature_store::CreatureScratch,
    /// Door states by ID; absent means closed and never moved (#158).
    pub(crate) doors:
        crate::revisioned::Revisioned<BTreeMap<crate::DoorId, crate::door::DoorState>>,
    /// Flying and stuck projectiles by ID (#286).
    pub(crate) projectiles: BTreeMap<u32, crate::Projectile>,
    /// Only a client-owned range sets this. Runtime setup, never canonical.
    pub(crate) practice_only: bool,
    pub(crate) resolving_ability: Option<(EntityRef, crate::AbilityId)>,
    /// Under the fresh rules (#1904): what each fighter's tick left for this tick's movement and
    /// for its views, and the use of a move whose hits are landing right now. Transient like
    /// `resolving_ability`, never canonical.
    pub(crate) fight_frames: crate::fight::FightFrames,
    /// The lines each foe's weapon swept this tick (#1916); never canonical.
    pub(crate) foe_frames: crate::fight::FoeFrames,
    pub(crate) fight_credit: Option<crate::fight::FightCredit>,
    /// The blows of this tick under the fresh rules (#1912). Never canonical.
    pub(crate) exchange: crate::fight::Exchange,
    pub(crate) next_projectile: u32,
    /// Forced moves in progress and the immunity after them (#287).
    pub(crate) forced: BTreeMap<EntityRef, crate::ForcedState>,
    /// Hit reactions running (#1627).
    pub(crate) reactions: BTreeMap<EntityRef, crate::ReactionState>,
    /// Pieces of broken props by ID (#288).
    pub(crate) debris: BTreeMap<u32, crate::Debris>,
    pub(crate) next_debris: u32,
    /// Destructible pieces' health and last change (#305).
    pub(crate) pieces:
        crate::revisioned::Revisioned<BTreeMap<crate::PieceId, crate::structure::PieceState>>,
    /// Standing summoned terrain by ID (#293), and the next ID.
    pub(crate) summoned_terrain: BTreeMap<u32, crate::SummonedTerrain>,
    pub(crate) next_summoned_terrain: u32,
    /// World traps' firing and hit memory by ID (#300).
    pub(crate) traps: BTreeMap<crate::TrapId, crate::TrapRuntime>,
    /// Navigation cell results and routes (#307), derived from static geometry and dropped when
    /// it changes; not canonical state.
    pub(crate) nav_cache: crate::nav::NavCache,
    /// Standing movable props' exact state (#58).
    pub(crate) prop_motion: BTreeMap<CreatureId, crate::movable::PropMotion>,
    /// The validated action graph the zone runs (#380): the baseline unless
    /// a test or the lab configured another; zone setup, not canonical state.
    pub(crate) action_graph: &'static crate::action::ActionGraph,
    /// The lateness of the intent `consume_intents` is resolving (#415); 0
    /// outside it, so never present between ticks and not canonical.
    pub(crate) resolving_late: u8,
    /// Summoned minions by ID (#295), and the next minion ID.
    pub(crate) minions: crate::revisioned::Revisioned<BTreeMap<crate::MinionId, crate::Minion>>,
    /// The threatened-player set shared by recipient projections (#1006); derived, never canonical.
    pub(crate) threat_cache: crate::threat_cache::ThreatCache,
    /// Recipient claim queries share these derived combat edges (#1513).
    pub(crate) encounter_index: crate::encounter::EncounterIndex,
    /// The zone-wide projection views of the current tick (#1056); derived, never canonical.
    pub(crate) zone_view_cache: crate::zone_views::ZoneViewCache,
    pub(crate) next_minion: u32,
    /// Frozen, staged and activated character transfers (#145); host-phase
    /// state the handoff record reconciles, not canonical.
    pub(crate) transfers: crate::transfer::Transfers,
    /// The party directory's view of each player that has one (#404).
    pub(crate) parties: crate::party::Parties,
    /// The night raid's incidents, objective integrity and last resolution (#530).
    pub(crate) raid: crate::RaidState,
    /// Each further raid site's state (#1019), in content order after the night raid target.
    pub(crate) site_raids: Vec<crate::RaidState>,
    /// Private-home residents a knock woke, by NPC (#158).
    pub(crate) wakes: BTreeMap<crate::NpcId, crate::NpcWake>,
    /// Running quest escorts (#1019), canonical.
    pub(crate) escorts: BTreeMap<crate::NpcId, crate::EscortState>,
    /// Strays away from their scatter points (#1019), canonical.
    pub(crate) strays: BTreeMap<crate::NpcId, crate::StrayState>,
    /// The running or settling watch over the flock (#1019), canonical.
    pub(crate) watch: Option<crate::WatchState>,
    /// Supply patrols' runs under way or at rest (#1019), by lookout, canonical.
    pub(crate) supply_runs: BTreeMap<crate::NpcId, crate::SupplyRun>,
    /// Carts crossing the ford or settling after it (#1019), by carter, canonical.
    pub(crate) crossing_runs: BTreeMap<crate::NpcId, crate::CrossingRun>,
    /// Lures lying at their spots (#1019), canonical.
    pub(crate) lures: BTreeMap<crate::EvidenceId, crate::LureState>,
    /// Standing smoke clouds (#949), oldest first, canonical.
    pub(crate) smoke: Vec<crate::SmokeCloud>,
    /// Limited vendor offers' purchase counts (#1589), canonical; refill is computed on access.
    pub(crate) vendor_sales: crate::revisioned::Revisioned<crate::vendor::VendorSales>,
    /// Every player's one load, carried or set down (#1077), canonical.
    pub(crate) loads: BTreeMap<PlayerId, crate::LoadState>,
    /// Every construction site's material and raising (#1019), canonical.
    pub(crate) constructions: BTreeMap<crate::PieceId, crate::ConstructionState>,
    /// Every seal's set mechanisms and opening, and every ward's exposure (#1019), canonical, in
    /// content order.
    pub(crate) seals: Vec<crate::SealState>,
    pub(crate) wards: Vec<crate::WardState>,
    /// The private run bound to this depths zone (#404); `None` in every other zone.
    pub(crate) depths: Option<crate::DepthsRun>,
    /// Where bodies stood over the last ticks, for capped hit rewind (#680); canonical,
    /// empty without it.
    pub(crate) rewind_history: crate::rewind::RewindHistory,
    /// When each ore vein is full again and which corpses were skinned (#917); canonical.
    pub(crate) gathering: crate::revisioned::Revisioned<crate::GatheringState>,
}

/// [`ZoneSimulation::rng_seed`] of a zone with `content` and `world_seed`.
pub(crate) fn rng_seed(content: &ZoneContent, world_seed: u64) -> u64 {
    content.rng_seed() ^ world_seed
}

impl ZoneSimulation {
    /// An empty, zero-gravity test world without units.
    #[must_use]
    pub fn new(zone_id: ZoneId) -> Self {
        Self::with_definition(zone_id, ZoneDefinition::default())
            .expect("empty zone definition has no invalid physics bodies")
    }

    /// Physical content only; see [`ZoneContent::from_definition`].
    pub fn with_definition(zone_id: ZoneId, definition: ZoneDefinition) -> Result<Self, ZoneError> {
        Self::with_content(zone_id, Arc::new(ZoneContent::from_definition(definition)))
    }

    /// A fresh zone at tick 0: colliders, NPCs and every creature at its
    /// spawn point. Creature levels and first wander delays are drawn from
    /// the zone RNG in creature-ID order.
    pub fn with_content(zone_id: ZoneId, content: Arc<ZoneContent>) -> Result<Self, ZoneError> {
        Self::with_world_seed(zone_id, content, 0)
    }

    /// [`Self::with_content`] for a world whose host drew `world_seed` (#1111): every random
    /// draw derives from the content seed mixed with it, so the public content alone does not
    /// tell what a creature drops or which night the raid comes. 0 is the content seed alone.
    /// The seed is fixed at creation and kept by canonical snapshots.
    pub fn with_world_seed(
        zone_id: ZoneId,
        content: Arc<ZoneContent>,
        world_seed: u64,
    ) -> Result<Self, ZoneError> {
        crate::ZoneBuild::new(zone_id, content, world_seed)?.fresh()
    }

    /// Stands every creature of the content at its spawn point, on a zone without creatures.
    pub(crate) fn spawn_all(&mut self) -> Result<(), ZoneError> {
        let spawns: Vec<_> = self
            .content
            .creature_spawns()
            .iter()
            .map(|spawn| spawn.id)
            .collect();
        for id in spawns {
            // Night raiders (#530) stand only once an incident commits them, and the hunt's beast
            // (#991) only on a confrontation day, and the cart's bandits (#992) on an ambush.
            if self.waits_for_incident(id) {
                self.reserve_raider(id)?;
            } else {
                self.spawn_creature(id)?;
            }
        }
        Ok(())
    }

    /// Static world, NPC bodies and a freshly seeded RNG; recovery adds the
    /// recorded units on top.
    pub(crate) fn without_creatures_in(
        zone_id: ZoneId,
        content: Arc<ZoneContent>,
        world_seed: u64,
        practice_only: bool,
    ) -> Result<Self, ZoneError> {
        let world = authored_collision(&content)?;
        Self::around_authored(zone_id, content, world_seed, practice_only, world)
    }

    /// The zone of [`Self::without_creatures_in`] around `world`, which holds its content's
    /// authored collision: world limits, doors, ramps, pieces, platforms and NPC bodies, the
    /// response lanes, and the zone's fresh state.
    pub(crate) fn around_authored(
        zone_id: ZoneId,
        content: Arc<ZoneContent>,
        world_seed: u64,
        practice_only: bool,
        mut world: World,
    ) -> Result<Self, ZoneError> {
        let definition = content.definition();
        for body in world_limit_bodies() {
            world.add_body(body).map_err(physics_error)?;
        }
        // Every door starts closed.
        for door in content.doors() {
            world
                .add_body(RigidBody::fixed(
                    crate::physics::BodyId(u64::from(door.body)),
                    vector(door.closed.position),
                    vector(door.closed.half_extents),
                ))
                .map_err(physics_error)?;
        }
        // Ramps (#59) are fixed wedges.
        for ramp in content.ramps() {
            world
                .add_body(RigidBody::ramp(
                    crate::physics::BodyId(u64::from(ramp.body)),
                    vector(ramp.position),
                    vector(ramp.half_extents),
                    ramp.rises,
                ))
                .map_err(physics_error)?;
        }
        // Destructible pieces (#305) stand intact.
        let pieces = Self::build_pieces(&mut world, &content)?;
        // Platforms (#56) start at their tick-0 centre.
        for platform in content.platforms() {
            let [x, y, z] = platform.centre_at(0);
            world
                .add_body(RigidBody::platform(
                    crate::physics::BodyId(u64::from(platform.body)),
                    Vec3i::new(x, y, z),
                    vector(platform.half_extents),
                ))
                .map_err(physics_error)?;
        }
        for npc in content.npcs().iter().filter(|_| !practice_only) {
            world
                .add_body(RigidBody::fixed(
                    body_id(EntityRef::Npc(npc.id)),
                    Vec3i::new(
                        npc.position[0],
                        definition.ground_at(npc.position[0], npc.position[1])
                            + PLAYER_HALF_EXTENTS_UNITS[1],
                        npc.position[1],
                    ),
                    PLAYER_HALF_EXTENTS,
                ))
                .map_err(physics_error)?;
        }
        // The debris, prop and boulder response worlds hold the static world from the start, so
        // the first break does not build them (#666); later static changes sync incrementally.
        if !practice_only {
            world.prepare_response_lanes().map_err(physics_error)?;
        }
        Ok(Self::around_standing(
            zone_id,
            content,
            world_seed,
            practice_only,
            world,
            pieces.into(),
        ))
    }

    /// A second zone like this one, which must be as [`Self::around_authored`] left it: its
    /// standing world copied instead of built again (#1919).
    pub(crate) fn standing_copy(&self) -> Self {
        Self::around_standing(
            self.zone_id,
            Arc::clone(&self.content),
            self.world_seed,
            self.practice_only,
            self.world.clone(),
            self.pieces.clone(),
        )
    }

    /// The fresh state of a zone at tick 0 around `world`, which holds every body of
    /// [`Self::around_authored`], and its intact `pieces`.
    fn around_standing(
        zone_id: ZoneId,
        content: Arc<ZoneContent>,
        world_seed: u64,
        practice_only: bool,
        world: World,
        pieces: crate::revisioned::Revisioned<
            BTreeMap<crate::PieceId, crate::structure::PieceState>,
        >,
    ) -> Self {
        let constructions = Self::build_constructions(&content);
        let (seals, wards) = Self::build_mechanisms(&content);
        // Each further raid site keeps its own state (#1019).
        let site_raids = vec![crate::RaidState::default(); content.raids().len().saturating_sub(1)];
        let mut interest = InterestIndex::default();
        for npc in content.npcs().iter().filter(|_| !practice_only) {
            interest.insert(EntityRef::Npc(npc.id), npc.position[0], npc.position[1]);
        }
        Self {
            zone_id,
            tick: 0,
            world,
            rng: ZoneRng::seeded(content.rng_seed() ^ world_seed, zone_id),
            loot_rng: ZoneRng::seeded(content.rng_seed() ^ world_seed ^ LOOT_STREAM_SALT, zone_id),
            world_seed,
            traps: Self::fresh_traps(&content),
            gathering: crate::GatheringState::full(content.gather_nodes()).into(),
            content,
            players: BTreeMap::new(),
            creatures: crate::creature_store::CreatureStore::default(),
            interest,
            interest_work: InterestMaintenanceStats::default(),
            tick_work: ZoneTickWork::default(),
            hurt_counters: crate::hurt_volume::HurtCounters::default(),
            explain: None,
            creature_scratch: crate::creature_store::CreatureScratch::default(),
            doors: crate::revisioned::Revisioned::default(),
            projectiles: BTreeMap::new(),
            practice_only,
            resolving_ability: None,
            fight_frames: crate::fight::FightFrames::new(),
            foe_frames: crate::fight::FoeFrames::new(),
            fight_credit: None,
            exchange: crate::fight::Exchange::default(),
            next_projectile: 1,
            forced: BTreeMap::new(),
            reactions: BTreeMap::new(),
            debris: BTreeMap::new(),
            next_debris: 1,
            summoned_terrain: BTreeMap::new(),
            next_summoned_terrain: 1,
            pieces,
            nav_cache: crate::nav::NavCache::default(),
            prop_motion: BTreeMap::new(),
            action_graph: &crate::action::BASELINE,
            resolving_late: 0,
            minions: crate::revisioned::Revisioned::default(),
            threat_cache: crate::threat_cache::ThreatCache::default(),
            encounter_index: Default::default(),
            zone_view_cache: crate::zone_views::ZoneViewCache::default(),
            next_minion: 1,
            raid: crate::RaidState::default(),
            site_raids,
            wakes: BTreeMap::new(),
            escorts: BTreeMap::new(),
            strays: BTreeMap::new(),
            watch: None,
            supply_runs: BTreeMap::new(),
            crossing_runs: BTreeMap::new(),
            lures: BTreeMap::new(),
            smoke: Vec::new(),
            vendor_sales: crate::revisioned::Revisioned::default(),
            loads: BTreeMap::new(),
            constructions,
            seals,
            wards,
            depths: None,
            rewind_history: crate::rewind::RewindHistory::new(),
            rewards: None,
            transfers: crate::transfer::Transfers::default(),
            parties: crate::party::Parties::new(),
        }
    }

    /// The immutable content this zone simulates.
    #[must_use]
    pub const fn content(&self) -> &Arc<ZoneContent> {
        &self.content
    }

    /// The seed every runtime draw derives from (#1111): the content's declared seed mixed
    /// with the world seed. Never projected.
    pub(crate) fn rng_seed(&self) -> u64 {
        rng_seed(&self.content, self.world_seed)
    }

    #[must_use]
    pub fn definition(&self) -> &ZoneDefinition {
        self.content.definition()
    }

    #[must_use]
    pub const fn zone_id(&self) -> ZoneId {
        self.zone_id
    }

    #[must_use]
    pub const fn current_tick(&self) -> u64 {
        self.tick
    }

    /// The walk, jump and roll feel this zone moves players by (#1763).
    #[must_use]
    pub fn movement_feel(&self) -> sim_movement::Feel {
        self.content.movement_feel()
    }

    /// Plays on with players moving by `walk` and fighting by `rules` from the next tick (#1763):
    /// a dev feel panel's live tuning, for a client's own local zone and its predictor, which
    /// retune together. The content's revision follows. Returns whether anything changed.
    ///
    /// # Errors
    /// When the walk or the rules are outside their bounds; the zone keeps its feel.
    pub fn retune(
        &mut self,
        walk: sim_movement::Feel,
        rules: crate::CombatRules,
    ) -> Result<bool, ZoneError> {
        if walk == self.content.movement_feel() && rules == self.content.combat_rules() {
            return Ok(false);
        }
        if !walk.is_valid() {
            return Err(ZoneError::new("the walk feel is outside its bounds"));
        }
        let content = ZoneContent::clone(&self.content)
            .with_movement_feel(walk)
            .with_combat_rules(rules)?;
        self.content = Arc::new(content);
        Ok(true)
    }

    #[must_use]
    pub fn player_count(&self) -> usize {
        self.players.len()
    }

    /// Cumulative work since creation or recovery; subtract readings around a workload.
    #[must_use]
    pub const fn interest_maintenance_stats(&self) -> InterestMaintenanceStats {
        self.interest_work
    }

    #[must_use]
    pub fn tick_work(&self) -> ZoneTickWork {
        let [
            bodies,
            tests,
            evaluations,
            bound_tests,
            rejections,
            retraces,
        ] = self.hurt_counters.read();
        ZoneTickWork {
            hurt_bodies_placed: usize::try_from(bodies).unwrap_or(usize::MAX),
            hurt_volume_tests: usize::try_from(tests).unwrap_or(usize::MAX),
            hurt_distance_evaluations: usize::try_from(evaluations).unwrap_or(usize::MAX),
            hurt_bound_tests: usize::try_from(bound_tests).unwrap_or(usize::MAX),
            hurt_bound_rejections: usize::try_from(rejections).unwrap_or(usize::MAX),
            strike_retraces: usize::try_from(retraces).unwrap_or(usize::MAX),
            ..self.tick_work
        }
    }

    /// With `on`, every creature system visits every creature each tick, as before #1086:
    /// the simple reference that tests compare the activity-driven tick against. Never
    /// changes an outcome, only the work.
    #[doc(hidden)]
    pub fn visit_every_creature(&mut self, on: bool) {
        self.creatures.set_exhaustive(on);
    }

    /// Interest query results of this zone's indexes that outgrew their buffer.
    fn interest_query_allocations(&self) -> usize {
        self.interest.allocations() + self.creatures.resting_allocations()
    }

    /// How many creatures the decision step would visit now (#1086); workload evidence only.
    #[doc(hidden)]
    #[must_use]
    pub fn awake_creatures(&self) -> usize {
        self.creatures
            .active_count(crate::creature_store::Activity::Decide)
    }

    pub fn add_player(&mut self, player_id: PlayerId) -> Result<(), ZoneError> {
        if self.players.contains_key(&player_id) {
            return Err(ZoneError::new("player already exists in zone"));
        }
        if self.players.len() >= MAX_PLAYERS_PER_ZONE {
            return Err(ZoneError::new("zone player capacity reached"));
        }

        let spawn_slot = self
            .available_spawn_slot()
            .ok_or_else(|| ZoneError::new("zone spawn capacity reached"))?;
        let position = self.spawn_position(spawn_slot)?;
        let entity = EntityRef::Player(player_id);
        self.world
            .add_body(RigidBody::dynamic(
                body_id(entity),
                position,
                Vec3i::ZERO,
                PLAYER_HALF_EXTENTS,
            ))
            .map_err(physics_error)?;

        self.interest.insert(entity, position.x, position.z);
        self.interest_work.bucket_inserts += 1;
        self.players.insert(player_id, PlayerState::new(spawn_slot));
        Ok(())
    }

    /// Removes the player's unit at once: its body, its place on every
    /// threat table and every other player's selection of it.
    pub fn remove_player(&mut self, player_id: PlayerId) -> bool {
        // A carried load is set down where its carrier stood, footing allowing (#1077).
        if self.players.contains_key(&player_id) && self.release_load(player_id).is_err() {
            self.loads.remove(&player_id);
        }
        self.end_training(player_id);
        if self.players.remove(&player_id).is_none() {
            return false;
        }
        self.parties.remove(&player_id);
        self.transfers.waystone_departures.remove(&player_id);
        if let Some(rewards) = &mut self.rewards {
            rewards.remove_player(player_id);
        }
        let entity = EntityRef::Player(player_id);
        self.world.remove_body(body_id(entity));
        self.withdraw(entity);
        self.forget_caster(entity);
        self.forget_forced_unit(entity);
        self.reactions.remove(&entity);
        // Its minions vanish with it (#295).
        for minion in self.minions_of(player_id) {
            self.dismiss_minion(minion);
        }
        // Only the creatures it concerns change (#1086).
        self.creatures.update_where(
            |creature| {
                creature.concerns(entity)
                    || creature.tapped_by == Some(player_id)
                    || creature.loot_party.contains(&player_id)
            },
            |creature| {
                crate::creature::forget_departed(&mut creature.threat, &mut creature.cast, entity);
                crate::creature::release_departed_loot(
                    &mut creature.tapped_by,
                    &mut creature.claimed_at,
                    &mut creature.loot_party,
                    &mut creature.loot,
                    player_id,
                );
            },
        );
        for player in self.players.values_mut() {
            if player.cast.is_some_and(|cast| cast.target == Some(entity)) {
                player.cast = None;
            }
            if player.combo.is_some_and(|combo| combo.target == entity) {
                player.combo = None;
            }
        }
        true
    }

    /// Validates a command and records it for the next tick. Movement is
    /// held intent; discrete intents queue in sequence order and resolve in
    /// the tick. A malformed or stale command changes nothing. A well-formed
    /// intent beyond [`MAX_PENDING_INTENTS`] is a gameplay outcome, not an
    /// error: it consumes its sequence, is dropped, and the next tick reports
    /// it with an `Error` event. Dead units cannot move: while dead, `Move`
    /// and `Jump` consume their sequence and hold no intent, so nothing held
    /// before or during death moves the released spirit.
    pub fn apply_command(
        &mut self,
        player_id: PlayerId,
        sequence: u32,
        command: ZoneCommand,
    ) -> Result<(), ZoneError> {
        self.apply_command_observed(player_id, sequence, command, None)
    }

    /// [`Self::apply_command`] for a command sent after the client had
    /// observed the zone's completed tick `observed` (Atlas 5.9.6, #415). Its
    /// discrete intent is late by the ticks completed since, at most
    /// [`crate::action::LATE_INPUT_GRACE_TICKS`], which an action-graph edge
    /// window may make up for. An observation ahead of the zone, or older
    /// than the player's previous one, fails closed like a stale sequence.
    pub fn apply_observed_command(
        &mut self,
        player_id: PlayerId,
        sequence: u32,
        command: ZoneCommand,
        observed: u64,
    ) -> Result<(), ZoneError> {
        self.apply_command_observed(player_id, sequence, command, Some(observed))
    }

    fn apply_command_observed(
        &mut self,
        player_id: PlayerId,
        sequence: u32,
        command: ZoneCommand,
        observed: Option<u64>,
    ) -> Result<(), ZoneError> {
        let now = self.tick;
        let tracks_holds = self.action_graph.tracks_holds();
        // A stagger or a fall (#1627) drops a jump or roll pressed meanwhile.
        let held = self.held(EntityRef::Player(player_id));
        // Under the fresh fighting rules (#1904) the fighter alone decides what a press begins:
        // every command of the earlier combat is refused, so no other path starts beside it.
        let fresh = self.content.fight_rules();
        let earlier_combat = fresh.is_some()
            && match command {
                ZoneCommand::Swing { .. }
                | ZoneCommand::DirectedStrike { .. }
                | ZoneCommand::Guard { .. }
                | ZoneCommand::UseAbility { .. }
                | ZoneCommand::ReleaseAbility { .. }
                | ZoneCommand::CommandMinions(_)
                | ZoneCommand::CancelCast => true,
                // No enemy is selected (Atlas 5.2.i1896-2).
                ZoneCommand::SelectTarget(Some(target)) => match target {
                    EntityRef::Creature(_) => true,
                    EntityRef::Player(other) => self.players_are_hostile(player_id, other),
                    EntityRef::Npc(_) | EntityRef::Minion(_) => false,
                },
                _ => false,
            };
        let player = self
            .players
            .get_mut(&player_id)
            .ok_or_else(|| ZoneError::new("unknown player"))?;
        if sequence == 0 || sequence <= player.last_sequence {
            return Err(ZoneError::new("command sequence is stale"));
        }
        if sequence - player.last_sequence > MAX_SEQUENCE_GAP {
            return Err(ZoneError::new("command sequence is too far ahead"));
        }
        if let Some(observed) = observed {
            if observed > now {
                return Err(ZoneError::new("command observation is ahead of the zone"));
            }
            if observed < player.last_observed {
                return Err(ZoneError::new("command observation is stale"));
            }
        }
        let late = observed.map_or(0, |observed| {
            u8::try_from(now - observed)
                .unwrap_or(u8::MAX)
                .min(crate::action::LATE_INPUT_GRACE_TICKS)
        });

        // Validate completely before mutating: a malformed command changes nothing.
        let alive = player.is_alive();
        let intent = match command {
            // Well formed, so it consumes its sequence; the next tick tells the player.
            _ if earlier_combat => Some(PlayerIntent::Notice(crate::ErrorCode::NotReady)),
            ZoneCommand::Training(control) => Some(PlayerIntent::Training(control)),
            ZoneCommand::Move {
                forward,
                strafe,
                facing,
            } => {
                let forward = Axis::new(forward)?;
                let strafe = Axis::new(strafe)?;
                if alive {
                    player.forward = forward;
                    player.strafe = strafe;
                    match fresh {
                        // A fresh fighter walks from there, and looks there while it does not
                        // fight; its body turns as its fighter allows.
                        Some(_) => player.fight.heading = Some(facing),
                        None => player.facing = facing,
                    }
                }
                None
            }
            ZoneCommand::Rise(rise) => {
                let rise = Axis::new(rise)?;
                if alive {
                    player.rise = rise;
                }
                None
            }
            // Resolved during the next tick against the pre-step world.
            ZoneCommand::Jump => {
                player.jump_pending = alive && !held;
                None
            }
            // Resolved like a jump (#516); a press while rolling or recovering is dropped.
            ZoneCommand::Roll => {
                if alive && !held && player.roll == crate::Roll::Ready {
                    player.roll = crate::Roll::Pending;
                }
                None
            }
            // Queued so a guard pressed after a strike stays raised (5.2.37).
            ZoneCommand::Guard { lane } => Some(PlayerIntent::Guard(lane)),
            ZoneCommand::SetWeaponDrawn(drawn) => Some(PlayerIntent::SetWeaponDrawn(drawn)),
            // The sender's own look (#1371), applied on arrival: a session only ever commands
            // its own player, so the edit is the owner's. Cosmetic only.
            ZoneCommand::CustomizeAppearance(appearance) => {
                player.appearance = appearance.cosmetic();
                None
            }
            ZoneCommand::UseDoor { door, open } => Some(PlayerIntent::UseDoor { door, open }),
            ZoneCommand::Sit { seat } => Some(PlayerIntent::Sit(seat)),
            ZoneCommand::Repair { piece } => Some(PlayerIntent::Repair(piece)),
            ZoneCommand::SelectTarget(target) => Some(PlayerIntent::SelectTarget(target)),
            ZoneCommand::Swing { facing, aim } => Some(PlayerIntent::Swing { facing, aim }),
            ZoneCommand::Fight { input, aim } => {
                if !input.is_valid() {
                    return Err(ZoneError::new("a fight names an ability slot of the kit"));
                }
                // The aim holds from this command on, whatever a movement command says (#2098);
                // the press itself waits for the fighter's tick.
                if alive && fresh.is_some() {
                    player.fight.aim = Some(aim);
                }
                let pressed = fresh.is_none() || input != crate::FightInput::Aim;
                pressed.then_some(PlayerIntent::Fight { input, aim })
            }
            ZoneCommand::Loot(claim) => Some(PlayerIntent::Loot(claim)),
            ZoneCommand::ReleaseSpirit => Some(PlayerIntent::ReleaseSpirit),
            ZoneCommand::ResetCharacter => Some(PlayerIntent::ResetCharacter),
            ZoneCommand::MoveItem {
                source,
                destination,
                quantity,
            } => Some(PlayerIntent::MoveItem {
                source,
                destination,
                quantity,
            }),
            ZoneCommand::UseAbility {
                ability,
                target,
                facing,
            } => Some(PlayerIntent::UseAbility {
                ability,
                target,
                facing,
            }),
            // Held state like movement, in arrival ticks (#414).
            ZoneCommand::ReleaseAbility { ability, retired } => {
                if tracks_holds {
                    player
                        .holds
                        .release(crate::AbilityId::new(ability), now, retired);
                }
                None
            }
            ZoneCommand::DirectedStrike {
                ability,
                facing,
                aim,
            } => Some(PlayerIntent::DirectedStrike {
                ability,
                facing,
                aim,
            }),
            ZoneCommand::CancelCast => Some(PlayerIntent::CancelCast),
            ZoneCommand::CommandMinions(order) => Some(PlayerIntent::CommandMinions(order)),
            ZoneCommand::ChooseClass { class, sex } => {
                Some(PlayerIntent::ChooseClass { class, sex })
            }
            ZoneCommand::EquipItem { bag_slot } => Some(PlayerIntent::EquipItem { bag_slot }),
            ZoneCommand::UnequipItem { equipment_slot } => {
                Some(PlayerIntent::UnequipItem { equipment_slot })
            }
            ZoneCommand::BuyItem {
                npc,
                offer,
                quantity,
            } => Some(PlayerIntent::BuyItem {
                npc,
                offer,
                quantity,
            }),
            ZoneCommand::SellItem {
                npc,
                bag_slot,
                quantity,
            } => Some(PlayerIntent::SellItem {
                npc,
                bag_slot,
                quantity,
            }),
            ZoneCommand::Chat { channel, text } => Some(PlayerIntent::Chat(channel.message(text))),
            ZoneCommand::Emote(emote) => Some(PlayerIntent::Chat(crate::ChatMessage::Emote(emote))),
            ZoneCommand::AcceptQuest { npc, quest } => {
                Some(PlayerIntent::AcceptQuest { npc, quest })
            }
            ZoneCommand::CompleteQuest { npc, quest, choice } => {
                Some(PlayerIntent::CompleteQuest { npc, quest, choice })
            }
            ZoneCommand::AbandonQuest { quest } => Some(PlayerIntent::AbandonQuest { quest }),
            ZoneCommand::UseWaystone { waystone } => Some(PlayerIntent::UseWaystone(waystone)),
            ZoneCommand::RaidAid { task } => Some(PlayerIntent::RaidAid(task)),
            ZoneCommand::RaidPrepare { prep } => Some(PlayerIntent::RaidPrepare(prep)),
            ZoneCommand::Gather { node } => Some(PlayerIntent::Gather(node)),
            ZoneCommand::Inspect { spot } => Some(PlayerIntent::Inspect(spot)),
            ZoneCommand::QuestAction { npc } => Some(PlayerIntent::QuestAction(npc)),
            ZoneCommand::Decide { npc, option } => Some(PlayerIntent::Decide(npc, option)),
            ZoneCommand::Operate { mechanism } => Some(PlayerIntent::Operate(mechanism)),
            ZoneCommand::Lift { source } => Some(PlayerIntent::Lift(source)),
            ZoneCommand::SetDown => Some(PlayerIntent::SetDown),
            ZoneCommand::Skin { creature } => Some(PlayerIntent::Skin(creature)),
            ZoneCommand::RollDepthsDrop { run, drop, choice } => {
                Some(PlayerIntent::RollDepthsDrop { run, drop, choice })
            }
            ZoneCommand::ClaimDepthsDrop { run, drop } => {
                Some(PlayerIntent::ClaimDepthsDrop { run, drop })
            }
        };
        if let Some(intent) = intent {
            if player.intents.len() < MAX_PENDING_INTENTS {
                // A press an experimental hold-to-charge or chord may read
                // (#414); the production graph tracks none.
                if tracks_holds && let PlayerIntent::UseAbility { ability, .. } = intent {
                    player.holds.press(crate::AbilityId::new(ability), now);
                }
                player.intents.push(crate::QueuedIntent { intent, late });
            } else {
                player.intents_dropped = true;
            }
        }
        if let Some(observed) = observed {
            player.last_observed = observed;
        }
        player.last_sequence = sequence;
        Ok(())
    }

    /// Advances one tick in a fixed order:
    ///
    /// 0. running hit reactions count their tick and end (#1627); then, with reward tracking,
    ///    zone payouts deferred by earlier ticks, oldest first, while
    ///    the tick has room (#1112);
    /// 1. every player's pending intents, in `(player id, sequence)` order,
    ///    including class choices and ability use (instant abilities resolve
    ///    here, casts and channels start here); then, in a zone that plays by the fresh
    ///    fighting rules (#1904), each fighter's tick in player order: its presses, its
    ///    steering for this tick's movement, and what its moves loose and cut
    ///    (`crate::fight`); then the courtyard sparring partner drops
    ///    recruits whose lesson is done or who left its exercise ground (#1584);
    /// 2. creature AI decisions in creature-ID order (aggro, assist, chase,
    ///    wander, leash, evade and creature ability casts), which set
    ///    creature velocities; roots and stuns stop them, snares slow them; then minion
    ///    decisions in minion-ID order (#295: orders, fights, formation and separation);
    /// 3. player movement velocities and grounded jumps (dead and stunned
    ///    players stand still); movement or a jump interrupts a cast; large
    ///    creatures shove smaller units in their way (#297) and forced moves
    ///    set their units' velocities;
    /// 4. moving platforms take their scheduled centre for this tick (#56), carrying their
    ///    riders in one physics step, then one debris step for broken props' pieces (#288);
    /// 5. interest index maintenance from the new positions;
    /// 6. combat: global cooldowns, cooldowns and casts or channels (players,
    ///    then creatures), aura pulses and expiry in `(EntityRef, aura slot)`
    ///    order, then swings in `EntityRef` order: swing timers, range checks
    ///    after movement, damage, threat, deaths, tapping (minions after creatures), then
    ///    world traps (#300) in ID order, which may kill;
    /// 7. minions whose time ran out crumble, then health and class-resource regeneration,
    ///    corpse despawns and respawns in ID order, structure regrowth, then the night raid
    ///    (#530: barn hits, phases, outcome, marches and the nightly trigger), the hunt's beast
    ///    standing or withdrawing (#991), the cart's bandits standing, rewarding defenders or
    ///    withdrawing (#992), and a depths run's reinforcements, cleared chambers and wipe
    ///    (#404);
    /// 8. talk and explore quest objectives of living players in player-ID
    ///    order;
    /// 9. the tick counter, then, with reward tracking, the receipts of raid and cart incidents
    ///    that can no longer pay expire when this tick raised the zone's incident floors
    ///    (#1128; the previous tick's grants clear first, and their expired receipts with them).
    ///
    /// Events of the previous tick are cleared first, so each player's queue
    /// holds exactly this tick's events until the next tick starts.
    pub fn advance_tick(&mut self) -> Result<(), ZoneError> {
        let now = self
            .tick
            .checked_add(1)
            .ok_or_else(|| ZoneError::new("zone tick overflow"))?;
        self.tick_work = ZoneTickWork::default();
        self.hurt_counters.reset();
        // The previous tick's grants clear; the floors are this tick's starting point (#1128).
        let floors = self.begin_reward_tick();
        let queries = self.interest_query_allocations();
        for player in self.players.values_mut() {
            player.events.clear();
            player.chat.clear();
        }
        self.advance_reactions();
        self.advance_tails();
        self.pay_deferred_rewards()?;
        self.consume_intents()?;
        // Under the fresh rules (#1904) each fighter ticks on the commands just taken in: its
        // steering scales this tick's movement and its cut strikes before the bodies move.
        self.advance_fight(now)?;
        self.release_sparring();
        self.decide_creatures()?;
        self.decide_minions()?;
        self.drive_players()?;
        self.shove_with_large_creatures()?;
        self.apply_forced_moves()?;
        self.schedule_platforms(now, false)?;
        // Read before the step resolves units against the boulders they walk into (#299).
        let boulder_pushes = self.boulder_walk_pushes()?;
        self.tick_work.physics = Some(self.world.step().map_err(physics_error)?);
        self.settle_forced_moves(now)?;
        self.advance_debris();
        self.advance_movable_props()?;
        self.advance_boulders(&boulder_pushes, now)?;
        self.update_landings()?;
        self.update_breath()?;
        // A jump intent is consumed by the tick that evaluated it, grounded or not.
        for player in self.players.values_mut() {
            player.jump_pending = false;
        }
        self.update_interest()?;
        self.discover_waystones();
        self.discover_areas()?;
        self.open_caches()?;
        self.advance_player_combat(now)?;
        self.advance_traps(now)?;
        self.advance_sitting();
        self.update_timers(now)?;
        self.regrow_pieces(now)?;
        self.advance_constructions(now)?;
        self.advance_mechanisms(now)?;
        self.advance_summoned(now);
        self.advance_raid(now)?;
        self.advance_hunt(now)?;
        self.advance_cart(now)?;
        self.advance_npc_quests(now)?;
        self.advance_flock(now)?;
        self.advance_supply(now)?;
        self.advance_crossings(now)?;
        self.advance_lures(now);
        self.advance_smoke(now);
        self.advance_loads(now)?;
        self.advance_depths(now)?;
        self.advance_combos();
        self.advance_authored();
        self.advance_quest_objectives()?;
        self.settle_practice()?;
        self.tick = now;
        self.expire_incident_receipts(floors);
        // Routine NPCs stand where the new tick's time of day puts them (#158).
        self.place_npcs(true)?;
        self.advance_private_homes()?;
        self.record_rewind_frame(now)?;
        self.tick_work.interest_query_allocations =
            self.interest_query_allocations().saturating_sub(queries);
        // A physics query the engine refused this tick, or since the last one, fails the tick
        // instead of panicking the host (#1151).
        self.world.take_query_failure().map_err(physics_error)?;
        Ok(())
    }

    /// Combat tick shared by the authoritative simulation and the practice range.
    pub(crate) fn advance_player_combat(&mut self, now: u64) -> Result<(), ZoneError> {
        let fighting = self.content.fight_rules().is_some();
        if fighting {
            self.advance_fighter_cooldowns();
        } else {
            self.advance_player_casts(now)?;
        }
        // A creature's special lands as its cast ends, and counts as its attack of this tick
        // (#1912).
        self.open_exchange(true);
        self.advance_creature_casts()?;
        self.open_exchange(false);
        if !fighting {
            // Timed arena swings clash, parry and sweep before projectiles fly (#679).
            self.advance_swings(now)?;
            self.clash_projectiles();
        }
        self.advance_projectiles(now)?;
        self.advance_auras(now)?;
        // Under the fresh rules the tick's blows land together, after the last of them was
        // accepted (#1912).
        self.open_exchange(true);
        self.resolve_combat(now)?;
        self.settle_exchange(now)
    }

    /// Step 3: horizontal controller velocity from intent, vertical velocity
    /// from physics or a grounded jump. Stunned players stand still, roots
    /// and snares scale the controller velocity, and a non-zero movement
    /// intent or a jump interrupts a cast or channel (the action graph's
    /// `MovementCancelsCast`).
    pub(crate) fn drive_players(&mut self) -> Result<(), ZoneError> {
        if self.content.fight_rules().is_none() {
            for player_id in self.moves_cancelling_casts() {
                self.interrupt_cast(EntityRef::Player(player_id), None, None);
            }
        }
        // Moving or jumping stops a repair (#305).
        for player in self.players.values_mut() {
            if player.forward != Axis::Zero || player.strafe != Axis::Zero || player.jump_pending {
                player.repairing = None;
                // So does a sit (#619).
                player.sitting = crate::Sitting::No;
            }
        }
        let mut traversals = Vec::with_capacity(self.players.len());
        let mut rolls = Vec::with_capacity(self.players.len());
        let mut footings = Vec::with_capacity(self.players.len());
        // Carriers who pressed a dodge roll or jumped at a face (#1077).
        let mut laden = Vec::new();
        for (&player_id, state) in &self.players {
            let body_id = body_id(EntityRef::Player(player_id));
            let body = self
                .world
                .body(body_id)
                .ok_or_else(|| ZoneError::new("player physics body is missing"))?;
            let probe = crate::climb::Probe {
                world: &self.world,
                surfaces: self.content.climbing(),
                body: body_id,
            };
            // Setting velocities never moves bodies, so every grounded probe in
            // this pass observes the same pre-step positions regardless of order.
            let alive = state.is_alive();
            // Under the fresh rules (#1904) the fighter's steering scales this walk.
            let fight = self.fight_walk(player_id, state);
            // A fall (#1627) holds the body as a stun does until it is up; a stagger only its
            // actions: no roll or jump, but the legs stay free.
            let hold = self.hold(EntityRef::Player(player_id));
            let held = hold.is_some();
            let stunned = crate::aura::has_kind(&state.auras, crate::AuraKind::Stun)
                || hold.is_some_and(|hold| hold.movement);
            // A living swimmer (#274) has no gravity: held rise intent moves it up or down,
            // and the surface holds it with its head out of the water.
            let centre = body.position();
            let swim_depth = alive
                .then(|| {
                    let waters = self.content.waters_over(centre.x, centre.z);
                    crate::water::swim_depth(waters, feet_of(centre))
                })
                .flatten();
            let grounded = self.world.grounded(body.id());
            // A body cradled in a crease of faces too steep to stand on (#1526) stands on them
            // together: it jumps and grabs as from the ground, and its fall ends.
            let cradled = alive
                && !grounded
                && swim_depth.is_none()
                && !state.traversal.holds()
                && is_cradled(&self.world, body);
            let supported = grounded || cradled;
            // An authored surface hazard under a standing player's feet (#294).
            let surface = (alive && grounded)
                .then(|| crate::surface::under_feet(self.content.surfaces(), feet_of(centre)))
                .flatten();
            let carrying = self
                .loads
                .get(&player_id)
                .is_some_and(crate::LoadState::carried);
            // A dodge roll (#516) starts on the ground, out of deep water, off any face and
            // unstunned; a stun or deep water ends it early, and death outright.
            let roll = if alive {
                let mut roll = state.roll.advanced();
                // Past the feel's cancel tick a jump press ends the roll and jumps (#1763).
                let cancelled = state.jump_pending
                    && !stunned
                    && !held
                    && state.roll.cancellable(self.content.movement_feel());
                if stunned || swim_depth.is_some() || cancelled {
                    roll = roll.ended();
                }
                // Both arms round a load, nobody rolls (#1077).
                if carrying && roll == crate::Roll::Pending {
                    laden.push(player_id);
                }
                let can = !stunned
                    && !held
                    && swim_depth.is_none()
                    && grounded
                    && !state.traversal.holds()
                    && !carrying;
                let yaw = match fight {
                    // A fresh fighter rolls the way its keys point from its heading, and
                    // without keys ahead.
                    Some(steer) => walk::move_yaw(walk::Intent {
                        yaw: steer.heading,
                        ..walk_intent(state)
                    })
                    .unwrap_or(steer.heading),
                    None => movement_yaw(state)
                        .unwrap_or_else(|| state.facing.wrapping_add(2 * YAW_QUARTER_TURN)),
                };
                roll.start(can, yaw)
            } else {
                crate::Roll::Ready
            };
            rolls.push((player_id, roll));
            let rolling = roll.rolling();
            // A climb or mantle (#490) moves the body weightless along the zone's velocity. A
            // roller's intent is set aside until the roll ends, so it grabs nothing.
            let step = if alive && swim_depth.is_none() {
                let held = rolling.is_none();
                crate::climb::decide(
                    &probe,
                    body.exact_position(),
                    state.traversal,
                    crate::climb::Intent {
                        forward: if held {
                            i32::from(state.forward.get())
                        } else {
                            0
                        },
                        strafe: if held {
                            i32::from(state.strafe.get())
                        } else {
                            0
                        },
                        jump: held && state.jump_pending,
                        facing: state.facing,
                        grounded: supported,
                        stunned,
                    },
                )
            } else {
                crate::climb::Step::FREE
            };
            // A carrier grabs no face nor ledge (#1077); jumping at one is refused.
            let step = if carrying && step.traversal.holds() && !state.traversal.holds() {
                if state.jump_pending && grounded {
                    laden.push(player_id);
                }
                crate::climb::Step::FREE
            } else {
                step
            };
            traversals.push((player_id, step.traversal));
            // The roll moves the body through the controller at its own speed, under gravity.
            if let Some(yaw) = rolling
                && step.velocity.is_none()
            {
                let percent = crate::aura::movement_percent(&state.auras, surface);
                let [x, z] = crate::Roll::velocity(yaw, percent);
                self.world
                    .set_velocity(body_id, Vec3i::new(x, body.velocity().y, z))
                    .map_err(physics_error)?;
                self.world
                    .set_weightless(body_id, false)
                    .map_err(physics_error)?;
                // The run out of a roll keeps its way, at most the run speed (#1763).
                footings.push((
                    player_id,
                    sim_movement::Footing {
                        drive: carried(state, [x, z]),
                        air: if supported {
                            0
                        } else {
                            sim_movement::Footing::SPENT
                        },
                        jump_buffer: 0,
                    },
                ));
                continue;
            }
            if let Some(velocity) = step.velocity {
                // A face or ledge holds the body: nothing carries on from the walk.
                footings.push((player_id, sim_movement::Footing::ALOFT));
                self.world
                    .set_velocity(body_id, velocity)
                    .map_err(physics_error)?;
                self.world
                    .set_weightless(body_id, true)
                    .map_err(physics_error)?;
                continue;
            }
            // The jump with the feel's forgiveness (#1763): a buffered press fires on landing, and
            // one just after walking off an edge still fires. A swimmer rises instead.
            let jump = if swim_depth.is_some() || !alive {
                sim_movement::feel::Jump {
                    fires: false,
                    footing: sim_movement::Footing {
                        air: sim_movement::Footing::SPENT,
                        jump_buffer: 0,
                        ..state.footing
                    },
                }
            } else {
                sim_movement::feel::jump(
                    self.content.movement_feel(),
                    state.footing,
                    supported,
                    body.velocity().y > 0,
                    state.jump_pending,
                    !stunned && !held,
                )
            };
            let vertical_velocity = if let Some(depth) = swim_depth {
                let rise = if stunned { 0 } else { state.rise.get() };
                crate::water::swim_vertical_velocity(depth, rise)
            } else if jump.fires {
                JUMP_VELOCITY_SUBUNITS_PER_TICK
            } else if cradled {
                0
            } else if state.traversal.holds() {
                // Letting go of a face or landing a mantle keeps no upward climb.
                body.velocity().y.min(0)
            } else {
                body.velocity().y
            };
            // A protecting guard slows movement (#156): ready and grounded.
            let guarding =
                crate::guard::guard_ready(self.action_graph, state).is_some() && grounded;
            // The horizontal controller velocity, composed in one order (#1226): the drive
            // (an action's own, else the steered intent), then the running action phases'
            // authored movement, then the surface's grip; the current and a follow-up's
            // launch add to it below, and physics resolves every contact.
            let mut drive = [0, 0];
            let mut velocity = if alive {
                let mut steered = match self.lunge_velocity(player_id, state)? {
                    // A running strike's lunge (#885) drives the body along its facing, and the
                    // run out of it keeps its way (#1763).
                    Some(lunge) => {
                        drive = carried(state, lunge);
                        lunge
                    }
                    None => {
                        let speeds = self.content.movement_feel().speeds();
                        let free = match fight {
                            Some(steer) => fight_velocity(state, steer.heading, speeds)?,
                            None => movement_velocity(state, speeds)?,
                        };
                        let mut percent = crate::aura::movement_percent(&state.auras, surface);
                        // A fall (#1627) holds the body until it is up, as a stun does.
                        if hold.is_some_and(|hold| hold.movement) {
                            percent = 0;
                        }
                        // A load slows nobody, but no boost carries it past the run speed
                        // (#1077).
                        if carrying {
                            percent = percent.min(100);
                        }
                        if guarding {
                            percent = percent * crate::GUARD_SPEED_PERCENT / 100;
                        }
                        if swim_depth.is_some() {
                            percent = percent * crate::water::SWIM_SPEED_PERCENT / 100;
                        }
                        let mut target = crate::aura::scale_velocity([free.x, free.z], percent);
                        // The share of the run a fresh fighter's move leaves it (#1904).
                        if let Some(steer) = fight {
                            target = target.map(|axis| scaled_share(axis, steer.share));
                        }
                        // The drive eases toward the intent (#1763); a root, stun or fall
                        // stops it dead, and a swimmer's water carries it like ground.
                        let carried_on = supported || swim_depth.is_some();
                        drive = if percent == 0 {
                            [0, 0]
                        } else if state.traversal.holds() {
                            // Off a face or out of a mantle the walk goes on at once.
                            target
                        } else {
                            let eased = sim_movement::feel::drive(
                                self.content.movement_feel(),
                                RUN_SPEED_SUBUNITS_PER_TICK,
                                state.footing.drive,
                                target,
                                carried_on,
                            );
                            match fight {
                                // In the air a fresh fighter steers only by the share its
                                // rules leave.
                                Some(steer) if !carried_on => {
                                    let before = state.footing.drive;
                                    [0, 1].map(|axis| {
                                        before[axis]
                                            + scaled_share(eased[axis] - before[axis], steer.air)
                                    })
                                }
                                _ => eased,
                            }
                        };
                        // A motion's step carries a fresh fighter along its facing, over the
                        // walk; it is no part of the drive the walk keeps.
                        match fight {
                            Some(steer) if percent != 0 => [
                                drive[0].saturating_add(steer.step[0]),
                                drive[1].saturating_add(steer.step[1]),
                            ],
                            _ => drive,
                        }
                    }
                };
                // The running action phases' authored movement (#413), a lunge's strike
                // phase included: the controller is asked for a mix of the drive and the
                // velocity contact let the body realize last step.
                if let Some(movement) = crate::action::movement_of(self.action_graph, state) {
                    let last = body.velocity();
                    steered = movement.velocity(steered, [last.x, last.z]);
                }
                // Ice (#294): a slick surface limits how fast the velocity can change.
                if let Some(grip) = crate::surface::grip(surface) {
                    let last = body.velocity();
                    steered = crate::surface::slip([last.x, last.z], steered, grip);
                }
                let [x, z] = steered;
                Vec3i::new(x, 0, z)
            } else {
                Vec3i::ZERO
            };
            footings.push((
                player_id,
                if alive {
                    sim_movement::Footing {
                        drive,
                        ..jump.footing
                    }
                } else {
                    sim_movement::Footing::STILL
                },
            ));
            velocity.y = vertical_velocity;
            // A channel's current carries a swimmer, and a wader by depth (#667, Decision 17).
            if alive {
                let waters = self.content.waters_over(centre.x, centre.z);
                let [x, z] = crate::water::current_push(waters, feet_of(centre));
                velocity.x = velocity.x.saturating_add(x);
                velocity.z = velocity.z.saturating_add(z);
            }
            // A follow-up's launch (#413), along the facing and upward.
            if let Some([forward, up]) = state.impulse.filter(|_| alive) {
                let (dx, dz) = trig::direction(state.facing);
                let forward = crate::action::speed_subunits(forward);
                let along = |unit| trig::checked_scale(forward, unit).unwrap_or(0);
                velocity.x = velocity.x.saturating_add(along(dx));
                velocity.z = velocity.z.saturating_add(along(dz));
                velocity.y = velocity.y.max(crate::action::speed_subunits(up));
            }
            self.world
                .set_velocity(body_id, velocity)
                .map_err(physics_error)?;
            self.world
                .set_weightless(body_id, swim_depth.is_some())
                .map_err(physics_error)?;
        }
        for player in self.players.values_mut() {
            player.impulse = None;
        }
        laden.dedup();
        for player_id in laden {
            self.notify(
                player_id,
                crate::ZoneEvent::Error {
                    code: crate::ErrorCode::HandsFull,
                    target: None,
                },
            );
        }
        for (player_id, footing) in footings {
            if let Some(player) = self.players.get_mut(&player_id) {
                player.footing = footing;
            }
        }
        for (player_id, traversal) in traversals {
            if let Some(player) = self.players.get_mut(&player_id) {
                player.traversal = traversal;
            }
        }
        // A roll cancels the roller's cast and repair, and any started mid-roll (#516).
        let mut rollers = Vec::new();
        for (player_id, roll) in rolls {
            if let Some(player) = self.players.get_mut(&player_id) {
                // A roll that ran its full length leaves the body still drawn finishing it
                // (#1692).
                if let crate::Roll::Rolling { yaw, ticks } = player.roll
                    && ticks + 1 == crate::roll::ROLL_TICKS
                    && roll == (crate::Roll::Recovering { ticks: 0 })
                {
                    player.tail = crate::hurt_volume::TrackTail::roll(yaw, player.facing);
                }
                player.roll = roll;
                if roll.rolling().is_some() {
                    player.repairing = None;
                    rollers.push(player_id);
                }
            }
        }
        for player_id in rollers {
            self.interrupt_cast(EntityRef::Player(player_id), None, None);
        }
        self.settle_postures()
    }

    /// Every player's collision capsule takes its posture before the step (#1605,
    /// `sim_movement::posture`): low through a dodge roll, the legs tucked while it rises free
    /// from a jump or launch, else upright, and in wolf form the wolf's body (#1692,
    /// [`WOLF_FORM_TRIM`]), grown back only into room a cast finds clear. Read from this tick's
    /// authoritative state: the roll, life, shape, and the velocity and weight the movement pass
    /// just set.
    pub(crate) fn settle_postures(&mut self) -> Result<(), ZoneError> {
        for (&player_id, player) in &self.players {
            let body = body_id(EntityRef::Player(player_id));
            let rising_free = self
                .world
                .body(body)
                .is_some_and(|body| body.velocity().y > 0 && !body.weightless());
            let posture = sim_movement::Posture::of(
                player.is_alive(),
                player.roll.rolling().is_some(),
                rising_free,
            );
            // A roll never steps (#1640): from the canonical roll, as a restored zone sets it.
            self.world
                .set_stepless(body, posture == sim_movement::Posture::Low);
            let want = player_trim(player, posture);
            sim_movement::posture::settle_to(&mut self.world, body, want).map_err(physics_error)?;
        }
        Ok(())
    }

    /// Every player's capsule where its trim is not known (#1605): the client's prediction, whose
    /// projection carries none. Each body takes its posture from its roll, life and shape and
    /// grows from low as far as room allows ([`sim_movement::posture::restore_to`]). A rising
    /// body's tucked legs follow from its first tick's movement pass. A restored zone sets the
    /// trims its snapshot holds instead (#1951).
    pub(crate) fn guess_postures(&mut self) -> Result<(), ZoneError> {
        for (&player_id, player) in &self.players {
            let posture = sim_movement::Posture::of(
                player.is_alive(),
                player.roll.rolling().is_some(),
                false,
            );
            self.world.set_stepless(
                body_id(EntityRef::Player(player_id)),
                posture == sim_movement::Posture::Low,
            );
            sim_movement::posture::restore_to(
                &mut self.world,
                body_id(EntityRef::Player(player_id)),
                player_trim(player, posture),
            )
            .map_err(physics_error)?;
        }
        Ok(())
    }

    /// Step 5: re-reads every body's position and moves index memberships
    /// only when a cell changes. Corpses, NPCs and standing props (#288) do not move.
    pub(crate) fn update_interest(&mut self) -> Result<(), ZoneError> {
        let content = &self.content;
        let creatures = &self.creatures;
        // An awake creature's body holds its decision bit (#1086); the asleep ones are
        // skipped below anyway, so only those creatures are read.
        let awake = creatures
            .active(crate::creature_store::Activity::Decide)
            .filter(|&id| {
                creatures.get(&id).is_some_and(CreatureState::is_alive)
                    && content
                        .creature_entry(id)
                        .is_some_and(|(_, template)| template.prop().is_none())
            })
            .map(EntityRef::Creature);
        let bodies = self
            .players
            .keys()
            .map(|&id| EntityRef::Player(id))
            .chain(awake);
        let minions = self.minions.keys().map(|&id| EntityRef::Minion(id));
        for entity in bodies.chain(minions) {
            let body = self
                .world
                .body(body_id(entity))
                .ok_or_else(|| ZoneError::new("unit physics body is missing"))?;
            // An asleep creature sat the step out where it was (#814).
            if body.asleep() {
                continue;
            }
            let position = body.position();
            self.interest_work.units_inspected += 1;
            if self.interest.move_if_needed(entity, position.x, position.z) {
                self.interest_work.bucket_moves += 1;
                self.interest_work.bucket_removes += 1;
                self.interest_work.bucket_inserts += 1;
            }
        }
        Ok(())
    }

    /// Derived state is reconstructed on recovery, never serialized.
    pub(crate) fn rebuild_interest(&mut self) -> Result<(), ZoneError> {
        let mut interest = InterestIndex::default();
        let mut inserted = 0;
        for npc in self.content.npcs() {
            let [x, z] = self.npc_feet(npc.id).unwrap_or(npc.position);
            interest.insert(EntityRef::Npc(npc.id), x, z);
            inserted += 1;
        }
        for &player_id in self.players.keys() {
            let entity = EntityRef::Player(player_id);
            let position = self
                .world
                .body(body_id(entity))
                .ok_or_else(|| ZoneError::new("player physics body is missing"))?
                .position();
            interest.insert(entity, position.x, position.z);
            inserted += 1;
            self.interest_work.units_inspected += 1;
        }
        for (&id, creature) in &self.creatures {
            let entity = EntityRef::Creature(id);
            if let Some(position) = self.creature_position(id, creature)? {
                interest.insert(entity, position[0], position[2]);
                inserted += 1;
            }
        }
        for &id in self.minions.keys() {
            let entity = EntityRef::Minion(id);
            let position = self.unit_position(entity)?;
            interest.insert(entity, position[0], position[2]);
            inserted += 1;
        }
        self.interest = interest;
        self.interest_work.full_rebuilds += 1;
        self.interest_work.bucket_inserts += inserted;
        Ok(())
    }

    /// Places a unit in the index at `(x, z)`, whether or not it was indexed.
    pub(crate) fn place_in_interest(&mut self, entity: EntityRef, x: i32, z: i32) {
        if self.interest.move_if_needed(entity, x, z) {
            self.interest_work.bucket_inserts += 1;
        }
    }

    /// Puts `entity`'s body at `position`, standing still. The interest index does not follow
    /// ([`Self::place_in_interest`]).
    pub(crate) fn place_still(
        &mut self,
        entity: EntityRef,
        position: Vec3i,
    ) -> Result<(), ZoneError> {
        let body = body_id(entity);
        self.world
            .set_position(body, position)
            .map_err(physics_error)?;
        self.world
            .set_velocity(body, Vec3i::ZERO)
            .map_err(physics_error)
    }

    /// The authored ground's height at `(x, z)` in whole units (#159); 0 on flat content.
    pub(crate) fn ground_y(&self, x: i32, z: i32) -> i32 {
        // Heights stay within ±100 m, far inside `i32`.
        #[allow(clippy::cast_possible_truncation)]
        self.world
            .terrain_height(x, z)
            .map_or(0, |height| height.round() as i32)
    }

    /// The body centre height (units) at which a unit with `half_extents` stands at `(x, z)`
    /// on the authored ground, not in it (#534): its capsule's round bottom rests on the
    /// highest ground under its footprint, so a creature on a hillside is never spawned into
    /// the slope. On flat ground it is `ground_y + half_extents[1]`.
    #[must_use]
    pub fn stand_y(&self, x: i32, z: i32, half_extents: [i32; 3]) -> i32 {
        let [hx, hy, hz] = half_extents;
        let radius = f64::from(crate::physics::capsule_dimensions(Vec3i::new(hx, hy, hz)).1);
        // As `ground_y`: no terrain (a flat cell) is the floor at 0.
        let ground = |x: i32, z: i32| f64::from(self.world.terrain_height(x, z).unwrap_or(0.0));
        let mut feet = ground(x, z);
        // Rings at a quarter, half, three quarters and the whole radius, eight directions each:
        // the bottom hemisphere is `radius - sqrt(radius² - d²)` above its lowest point there.
        for ring in 1..=4_i32 {
            let d = radius * f64::from(ring) / 4.0;
            let lift = radius - (radius * radius - d * d).max(0.0).sqrt();
            #[allow(clippy::cast_possible_truncation)]
            let (straight, diagonal) = (
                d.round() as i32,
                (d * std::f64::consts::FRAC_1_SQRT_2).round() as i32,
            );
            for (dx, dz) in [
                (straight, 0),
                (-straight, 0),
                (0, straight),
                (0, -straight),
                (diagonal, diagonal),
                (diagonal, -diagonal),
                (-diagonal, diagonal),
                (-diagonal, -diagonal),
            ] {
                feet = feet.max(ground(x + dx, z + dz) - lift);
            }
        }
        // Heights stay within ±100 m, far inside `i32`; a flat sample reads within 0.01 of its
        // whole unit.
        #[allow(clippy::cast_possible_truncation)]
        let feet = (feet - 0.01).ceil() as i32;
        feet + hy
    }

    /// Whether a unit with `half_extents` standing with its body centre at `centre` (units) is a
    /// unit clear of every body with an extent all round: content boxes, props, door leaves and
    /// other units. The ground (floors and the terrain) is not in the way (#534).
    #[must_use]
    pub fn stands_clear(&self, centre: [i32; 3], half_extents: [i32; 3]) -> bool {
        self.stands_clear_of(centre, half_extents, None)
    }

    /// [`Self::stands_clear`], with `except` (a body about to leave) not in the way.
    pub(crate) fn stands_clear_of(
        &self,
        centre: [i32; 3],
        half_extents: [i32; 3],
        except: Option<crate::physics::BodyId>,
    ) -> bool {
        let [hx, hy, hz] = half_extents;
        let solid = |hit| {
            Some(hit) != except
                && self
                    .world
                    .body(hit)
                    .is_some_and(|body| body.half_extents() != Vec3i::ZERO)
        };
        // A capsule a unit wider and taller all round, its feet a unit up, swept a hair.
        #[allow(clippy::cast_precision_loss)]
        let origin = [centre[0] as f32, (centre[1] + 2) as f32, centre[2] as f32];
        self.world
            .cast_shape(
                origin,
                Vec3i::new(hx + 1, hy + 1, hz + 1),
                [0.0, 0.01, 0.0],
                solid,
            )
            .is_none()
    }

    /// A player's exact body centre (units) and the velocity (units per tick)
    /// contact let it realize in the last step, as canonical snapshots carry
    /// them; read-only, for the Action Lab's movement inspector (#413).
    #[must_use]
    pub fn player_motion(&self, player_id: PlayerId) -> Option<([f32; 3], [f32; 3])> {
        let body = self.world.body(body_id(EntityRef::Player(player_id)))?;
        Some((body.exact_position(), body.exact_velocity()))
    }

    /// The body position of a player.
    pub(crate) fn player_position(&self, player_id: PlayerId) -> Result<Vec3i, ZoneError> {
        Ok(self
            .world
            .body(body_id(EntityRef::Player(player_id)))
            .ok_or_else(|| ZoneError::new("player physics body is missing"))?
            .position())
    }

    /// Takes `entity` out of view (#1261): off the interest index and no player's target. Its
    /// body, if any, is the caller's to remove.
    pub(crate) fn withdraw(&mut self, entity: EntityRef) {
        if self.interest.remove(entity) {
            self.interest_work.bucket_removes += 1;
        }
        for player in self.players.values_mut() {
            if player.target == Some(entity) {
                player.target = None;
            }
        }
    }

    /// Where `player_id`'s feet stand (units): the bottom centre of its body.
    pub(crate) fn player_feet(&self, player_id: PlayerId) -> Result<[i32; 3], ZoneError> {
        self.player_position(player_id).map(feet_of)
    }

    pub(crate) fn available_spawn_slot(&self) -> Option<u16> {
        (0..MAX_PLAYERS_PER_ZONE)
            .find(|candidate| {
                self.players
                    .values()
                    .all(|state| usize::from(state.spawn_slot) != *candidate)
            })
            .and_then(|slot| u16::try_from(slot).ok())
    }

    /// Body centre for a slot of the content's validated spawn grid; feet
    /// rest on y = 0, the top of flat walkable ground.
    pub(crate) fn spawn_position(&self, spawn_slot: u16) -> Result<Vec3i, ZoneError> {
        let feet = self
            .definition()
            .spawn_grid()
            .feet(spawn_slot)
            .ok_or_else(|| ZoneError::new("player spawn slot is out of range"))?;
        Ok(Vec3i::new(feet[0], PLAYER_HALF_EXTENTS_UNITS[1], feet[2]))
    }
}

pub(crate) const fn vector(value: [i32; 3]) -> Vec3i {
    Vec3i::new(value[0], value[1], value[2])
}

/// Whether a body centre lies strictly inside the world-limit slabs, with
/// room for a player body.
pub(crate) fn within_world_limits(position: Vec3i) -> bool {
    [
        (position.x, PLAYER_HALF_EXTENTS_UNITS[0]),
        (position.y, PLAYER_HALF_EXTENTS_UNITS[1]),
        (position.z, PLAYER_HALF_EXTENTS_UNITS[2]),
    ]
    .into_iter()
    .all(|(component, half)| component.abs() <= MAX_CONTENT_COORDINATE_UNITS - half)
}

/// Six fixed slabs whose inner faces close the cube `±MAX_CONTENT_COORDINATE_UNITS`.
/// Content walls are the gameplay boundary; these bodies are not content. They
/// keep every body admitted at a spawn slot inside the range that player
/// projections encode, whatever the content's walls or gravity.
fn world_limit_bodies() -> impl Iterator<Item = RigidBody> {
    let limit = MAX_CONTENT_COORDINATE_UNITS;
    let half_thickness = WORLD_LIMIT_THICKNESS_UNITS / 2;
    let span = limit + WORLD_LIMIT_THICKNESS_UNITS;
    let slabs = (0..3_usize).flat_map(|axis| [(axis, -1), (axis, 1)]);
    (WORLD_LIMIT_BODY_BASE..)
        .zip(slabs)
        .map(move |(id, (axis, side))| {
            let mut position = [0; 3];
            position[axis] = side * (limit + half_thickness);
            let mut half_extents = [span; 3];
            half_extents[axis] = half_thickness;
            // The bottom limit is a floor half-space at its top face.
            if (axis, side) == (1, -1) {
                return RigidBody::floor(crate::physics::BodyId(id), -limit);
            }
            RigidBody::fixed(
                crate::physics::BodyId(id),
                vector(position),
                vector(half_extents),
            )
        })
}

/// A Druid in wolf form's capsule inside the player's box (#1692): the wolf form's height and
/// width ([`crate::WOLF_FORM_HALF_EXTENTS_UNITS`]) on the player's feet, so it collides as the
/// wolf it is drawn and struck as.
pub const WOLF_FORM_TRIM: crate::physics::Trim = {
    let [player_x, player_y, _] = crate::PLAYER_HALF_EXTENTS_UNITS;
    let [wolf_x, wolf_y, _] = crate::WOLF_FORM_HALF_EXTENTS_UNITS;
    crate::physics::Trim {
        bottom: 0,
        top: (2 * (player_y - wolf_y)) as u16,
        side: (player_x - wolf_x) as u16,
    }
};

/// The capsule `player`'s box is trimmed to in `posture`: the wolf's in wolf form, whatever
/// it does (its whole body is lower than a roll's), else the posture's.
fn player_trim(player: &PlayerState, posture: sim_movement::Posture) -> crate::physics::Trim {
    let wolf = player
        .auras
        .iter()
        .any(|aura| aura.kind() == Some(crate::AuraKind::Shapeshift));
    if wolf && player.is_alive() {
        WOLF_FORM_TRIM
    } else {
        posture.trim()
    }
}

/// The walk intent `state` holds: its facing, forward and strafe.
fn walk_intent(state: &PlayerState) -> walk::Intent {
    walk::Intent {
        forward: state.forward.get(),
        strafe: state.strafe.get(),
        yaw: state.facing,
    }
}

/// The intent's target velocity: run, backpedal or strafe speed along [`movement_yaw`]
/// (`sim_movement::walk`, #749) at the feel's `speeds` (#1763). Zero intent yields zero.
fn movement_velocity(state: &PlayerState, speeds: walk::Speeds) -> Result<Vec3i, ZoneError> {
    let [x, z] = walk::walk_velocity(walk_intent(state), speeds)
        .ok_or_else(|| ZoneError::new("movement velocity overflow"))?;
    Ok(Vec3i::new(x, 0, z))
}

/// A fresh fighter's target velocity (#1904): its keys measured from its `heading`,
/// and every way at the run speed, since its fighter slows backing off itself.
fn fight_velocity(
    state: &PlayerState,
    heading: u16,
    speeds: walk::Speeds,
) -> Result<Vec3i, ZoneError> {
    let intent = walk::Intent {
        yaw: heading,
        ..walk_intent(state)
    };
    let speeds = walk::Speeds {
        backward: speeds.forward,
        strafe: speeds.forward,
        ..speeds
    };
    let [x, z] = walk::walk_velocity(intent, speeds)
        .ok_or_else(|| ZoneError::new("movement velocity overflow"))?;
    Ok(Vec3i::new(x, 0, z))
}

/// `value` by a share in thousandths.
fn scaled_share(value: i32, thousandths: i32) -> i32 {
    i32::try_from(i64::from(value) * i64::from(thousandths) / 1_000).unwrap_or(value)
}

/// The drive a roll or lunge leaves the walk (#1763): its velocity cut to the run speed while
/// movement is held, so the run carries on from it; none without intent, so it stops dead.
fn carried(state: &PlayerState, velocity: [i32; 2]) -> [i32; 2] {
    if movement_yaw(state).is_none() {
        return [0, 0];
    }
    sim_movement::feel::approach([0, 0], velocity, RUN_SPEED_SUBUNITS_PER_TICK, 1)
}

/// The yaw held movement intent moves along: `facing` plus one of eight multiples of 45°, or
/// `None` without intent.
fn movement_yaw(state: &PlayerState) -> Option<u16> {
    walk::move_yaw(walk_intent(state))
}

/// Whether `body`, not rising, rests cradled between faces too steep to stand on (#1526,
/// `sim_movement::cradle`): held as if it stood. Ask it of a body [`World::grounded`] denies.
pub(crate) fn is_cradled(world: &World, body: &RigidBody) -> bool {
    body.velocity().y <= 0 && sim_movement::cradle::cradled(world, body.id())
}

pub(crate) fn saturate_i8(value: i32) -> i8 {
    i8::try_from(value).unwrap_or(if value < 0 { i8::MIN } else { i8::MAX })
}

pub(crate) fn physics_error(error: crate::physics::PhysicsError) -> ZoneError {
    ZoneError::new(error.to_string())
}

fn authored_collision(content: &ZoneContent) -> Result<World, ZoneError> {
    let mut world = authored_world(content)?;
    add_authored(
        &mut world,
        content,
        0..content.definition().colliders().len(),
    )?;
    Ok(world)
}

/// The zone's physical world before its authored colliders.
pub(crate) fn authored_world(content: &ZoneContent) -> Result<World, ZoneError> {
    let mut world = World::new(vector(content.definition().gravity()));
    // Characters walk up and down steps and kerbs (#1640); the zone's predictor builds the
    // same world, so prediction steps as the zone does.
    world.set_step_up(Some(sim_movement::STEP_UP));
    Ok(world)
}

/// Adds the authored colliders `range`, in content order, to `world`: the ground under the spawn
/// as the floor with the terrain, every other one as [`authored_collider`].
pub(crate) fn add_authored(
    world: &mut World,
    content: &ZoneContent,
    range: std::ops::Range<usize>,
) -> Result<(), ZoneError> {
    let definition = content.definition();
    let spawn = definition.spawn_grid().feet(0).unwrap_or([0; 3]);
    for collider in &definition.colliders()[range] {
        let meshes = definition.static_meshes();
        let body = if meshes
            .binary_search_by_key(&collider.id, |mesh| mesh.id)
            .is_err()
            && is_ground(collider, spawn)
        {
            let id = crate::physics::BodyId(u64::from(collider.id));
            world
                .add_body(RigidBody::floor(id, 0))
                .map_err(physics_error)?;
            if let Some(terrain) = definition.terrain() {
                world.set_terrain(id, terrain.clone());
            }
            continue;
        } else {
            authored_collider(content, collider)?
        };
        world.add_body(body).map_err(physics_error)?;
    }
    Ok(())
}

/// Prepares a content's authored collision for the production physics ahead of its first zone,
/// a part at a time (#1919): the terrain's heightfields, then its meshes' and rocks' shapes. A
/// zone built afterwards admits the prepared geometry instead of preparing it, which was most of
/// its construction, so the browser does this in idle moments before Enter World. Shared,
/// immutable cache fills only: no zone, and no result of one, changes.
#[derive(Debug, Default)]
pub struct CollisionPrewarm {
    /// Whether the terrain is prepared, and its preparation until then.
    terrain: bool,
    preparation: crate::physics::TerrainPreparation,
    /// The next collider, in content order.
    next: usize,
}

/// A terrain triangle's preparation is a normal; a mesh's is its share of a BVH, several times that.
const TERRAIN_TRIANGLES_PER_MESH_TRIANGLE: usize = 8;

impl CollisionPrewarm {
    /// Prepares the next part: the terrain while it is not prepared, then colliders, until their
    /// preparation took about `budget` (a mesh counts its triangles, see
    /// [`crate::physics::prepare_shape`]; a terrain's count for less). Returns whether all of
    /// `content` is prepared.
    ///
    /// # Errors
    ///
    /// When the backend refuses an authored shape, as building the zone would.
    pub fn step(&mut self, content: &ZoneContent, budget: usize) -> Result<bool, ZoneError> {
        let definition = content.definition();
        if !self.terrain {
            if let Some(terrain) = definition.terrain()
                && !self
                    .preparation
                    .step(terrain, budget * TERRAIN_TRIANGLES_PER_MESH_TRIANGLE)
            {
                return Ok(false);
            }
            self.terrain = true;
        }
        let meshes = definition.static_meshes();
        let mut work = 0;
        while work < budget {
            let Some(collider) = definition.colliders().get(self.next) else {
                break;
            };
            self.next += 1;
            let mesh = meshes.binary_search_by_key(&collider.id, |mesh| mesh.id);
            if mesh.is_err() && content.rock(collider.id).is_none() {
                continue;
            }
            let body = authored_collider(content, collider)?;
            // A shape prepared already still costs its lookup.
            work += crate::physics::prepare_shape(&body)
                .map_err(physics_error)?
                .max(1);
        }
        Ok(self.next >= definition.colliders().len())
    }
}

/// A fixed authored body in the same shape used by the zone.
pub fn authored_collider(
    content: &ZoneContent,
    collider: &crate::StaticCollider,
) -> Result<RigidBody, ZoneError> {
    let meshes = content.definition().static_meshes();
    if let Ok(index) = meshes.binary_search_by_key(&collider.id, |mesh| mesh.id) {
        return RigidBody::static_mesh(&meshes[index]).map_err(physics_error);
    }
    let id = crate::physics::BodyId(u64::from(collider.id));
    let (position, half) = (vector(collider.position), vector(collider.half_extents));
    Ok(match content.rock(collider.id) {
        Some(shape) => RigidBody::rock(id, position, half, shape),
        None => RigidBody::fixed(id, position, half),
    })
}

/// Whether `collider` is the flat ground the spawn grid stands on (feet at `spawn`): its top at
/// y = 0 under the spawn. It becomes the floor half-space, and the terrain shares its ID.
fn is_ground(collider: &crate::StaticCollider, spawn: [i32; 3]) -> bool {
    let [x, y, z] = collider.position;
    let [hx, hy, hz] = collider.half_extents;
    y + hy == 0 && (x - spawn[0]).abs() <= hx && (z - spawn[2]).abs() <= hz
}

impl ZoneDefinition {
    /// The floor under the spawn grid, which also identifies the authored heightfield.
    #[must_use]
    pub fn authored_floor(&self) -> Option<crate::physics::BodyId> {
        let spawn = self.spawn_grid().feet(0).unwrap_or([0; 3]);
        self.colliders()
            .iter()
            .find(|collider| is_ground(collider, spawn))
            .map(|collider| crate::physics::BodyId(u64::from(collider.id)))
    }
}

impl ZoneSimulation {
    /// The ground's body (#57): the floor half-space and the terrain rising from it.
    pub(crate) fn ground_body(&self) -> Option<crate::physics::BodyId> {
        self.content.definition().authored_floor()
    }
}

/// The feet (units) of a player body centred at `centre`: the bottom centre of its box, where
/// reach, water and surface tests stand (#1253).
pub(crate) const fn feet_of(centre: Vec3i) -> [i32; 3] {
    [centre.x, centre.y - PLAYER_HALF_EXTENTS_UNITS[1], centre.z]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::EntityKind;

    #[test]
    fn movement_is_driven_through_the_shared_physics() {
        let mut zone = ZoneSimulation::new(ZoneId::new(7));
        zone.add_player(1).unwrap();
        let before = zone.snapshot().unwrap().players[0].position;

        zone.apply_command(
            1,
            1,
            ZoneCommand::Move {
                forward: 1,
                strafe: 0,
                facing: YAW_QUARTER_TURN,
            },
        )
        .unwrap();
        for _ in 0..10 {
            zone.advance_tick().unwrap();
        }

        let after = zone.snapshot().unwrap().players[0].position;
        assert!(after[0] > before[0]);
        assert_eq!(after[2], before[2]);
    }

    #[test]
    fn configured_capacity_has_unique_spawn_positions() {
        use std::collections::BTreeSet;

        let mut zone = ZoneSimulation::new(ZoneId::new(1));
        for index in 0..MAX_PLAYERS_PER_ZONE {
            let player_id = u32::try_from(index)
                .expect("configured capacity fits player id")
                .checked_mul(1_024)
                .and_then(|value| value.checked_add(1))
                .expect("test player id fits u32");
            zone.add_player(player_id).unwrap();
        }

        let positions = zone
            .snapshot()
            .unwrap()
            .players
            .into_iter()
            .map(|player| {
                let [x, _, z] = crate::physics::to_units(player.position);
                (x, z)
            })
            .collect::<BTreeSet<_>>();

        assert_eq!(positions.len(), MAX_PLAYERS_PER_ZONE);
    }

    #[test]
    fn canonical_snapshot_restores_movement_sequence_and_spawn_allocation() {
        let mut original = ZoneSimulation::new(ZoneId::new(1));
        original.add_player(1).unwrap();
        original
            .apply_command(
                1,
                6,
                ZoneCommand::Move {
                    forward: 1,
                    strafe: -1,
                    facing: 1_234,
                },
            )
            .unwrap();
        original.apply_command(1, 7, ZoneCommand::Jump).unwrap();

        let snapshot = original.snapshot().unwrap();
        assert_eq!(snapshot.players[0].facing, 1_234);
        assert_eq!(snapshot.players[0].forward, 1);
        assert_eq!(snapshot.players[0].strafe, -1);
        assert!(snapshot.players[0].jump_pending);
        assert_eq!(snapshot.players[0].last_sequence, 7);

        let mut recovered =
            ZoneSimulation::from_snapshot(snapshot, Arc::clone(original.content())).unwrap();
        assert_eq!(
            recovered
                .apply_command(1, 7, ZoneCommand::Jump)
                .unwrap_err()
                .message(),
            "command sequence is stale"
        );

        original.advance_tick().unwrap();
        recovered.advance_tick().unwrap();
        assert_eq!(recovered.snapshot().unwrap(), original.snapshot().unwrap());

        recovered.add_player(1_025).unwrap();
        let recovered = recovered.snapshot().unwrap();
        assert_ne!(
            recovered.players[0].spawn_slot,
            recovered.players[1].spawn_slot
        );
    }

    #[test]
    fn player_projection_fails_closed_when_physics_state_is_incomplete() {
        let mut zone = ZoneSimulation::new(ZoneId::new(1));
        zone.add_player(1).unwrap();
        zone.add_player(2).unwrap();
        zone.world.remove_body(body_id(EntityRef::Player(2)));

        let error = zone.snapshot_for_player(1).unwrap_err();

        assert_eq!(error.message(), "player physics body is missing");
    }

    #[test]
    fn stale_commands_fail_closed() {
        let mut zone = ZoneSimulation::new(ZoneId::new(1));
        zone.add_player(1).unwrap();
        let run = ZoneCommand::Move {
            forward: 1,
            strafe: 0,
            facing: 0,
        };
        zone.apply_command(1, 5, run).unwrap();

        for (sequence, command) in [
            (5, run),
            (4, ZoneCommand::Jump),
            (5, ZoneCommand::Jump),
            (0, ZoneCommand::Jump),
            (
                5,
                ZoneCommand::Swing {
                    facing: 0,
                    aim: None,
                },
            ),
            (2, ZoneCommand::SelectTarget(None)),
        ] {
            let error = zone.apply_command(1, sequence, command).unwrap_err();
            assert_eq!(error.message(), "command sequence is stale");
        }
        let player = &zone.snapshot().unwrap().players[0];
        assert!(!player.jump_pending, "rejected commands change nothing");
        assert!(player.combat.intents.is_empty());
        assert_eq!(player.last_sequence, 5);
    }

    #[test]
    fn a_sequence_far_ahead_fails_closed_and_keeps_the_player_usable() {
        let mut zone = ZoneSimulation::new(ZoneId::new(1));
        zone.add_player(1).unwrap();
        zone.apply_command(1, 5, ZoneCommand::Jump).unwrap();

        // A garbage maximal sequence would leave no later one (#1151).
        for sequence in [u32::MAX, 5 + MAX_SEQUENCE_GAP + 1] {
            let error = zone
                .apply_command(1, sequence, ZoneCommand::SelectTarget(None))
                .unwrap_err();
            assert_eq!(error.message(), "command sequence is too far ahead");
        }
        let player = &zone.snapshot().unwrap().players[0];
        assert_eq!(
            player.last_sequence, 5,
            "a refused sequence is not consumed"
        );
        assert!(player.combat.intents.is_empty());

        // The client's next sequences still apply, up to the full gap.
        zone.apply_command(1, 6, ZoneCommand::CancelCast).unwrap();
        zone.apply_command(1, 6 + MAX_SEQUENCE_GAP, ZoneCommand::CancelCast)
            .unwrap();
    }

    #[test]
    fn a_refused_physics_query_fails_the_tick_instead_of_panicking() {
        let mut zone = ZoneSimulation::new(ZoneId::new(1));
        zone.add_player(1).unwrap();
        zone.advance_tick().unwrap();
        assert_eq!(
            zone.world
                .cast_ray([f32::NAN, 0.0, 0.0], [1.0, 0.0, 0.0], |_| true),
            None
        );
        let error = zone.advance_tick().unwrap_err();
        assert!(error.message().contains("ray query"), "{}", error.message());
    }

    #[test]
    fn excess_intents_are_dropped_and_reported_without_a_session_error() {
        let mut zone = ZoneSimulation::new(ZoneId::new(1));
        zone.add_player(1).unwrap();
        for sequence in 1..=u32::try_from(MAX_PENDING_INTENTS).unwrap() {
            zone.apply_command(1, sequence, ZoneCommand::CancelCast)
                .unwrap();
        }
        // A well-formed intent beyond the bound is an outcome, not an error.
        zone.apply_command(1, 100, ZoneCommand::SelectTarget(None))
            .unwrap();
        zone.apply_command(1, 101, ZoneCommand::ReleaseSpirit)
            .unwrap();
        let player = &zone.snapshot().unwrap().players[0];
        assert_eq!(player.last_sequence, 101, "the sequences are consumed");
        assert_eq!(
            player.combat.intents,
            [crate::QueuedIntent::from(PlayerIntent::CancelCast); MAX_PENDING_INTENTS],
            "the excess intents are dropped"
        );
        assert!(player.combat.intents_dropped);
        assert_eq!(
            zone.apply_command(1, 101, ZoneCommand::CancelCast)
                .unwrap_err()
                .message(),
            "command sequence is stale"
        );

        zone.advance_tick().unwrap();
        let player = &zone.snapshot().unwrap().players[0];
        assert!(player.combat.intents.is_empty() && !player.combat.intents_dropped);
        assert_eq!(
            zone.snapshot_for_player(1).unwrap().events,
            [ZoneEvent::Error {
                code: crate::ErrorCode::TooManyIntents,
                target: None,
            }],
            "the next tick reports the drop once"
        );
        zone.apply_command(1, 102, ZoneCommand::CancelCast).unwrap();
        zone.advance_tick().unwrap();
        assert!(zone.snapshot_for_player(1).unwrap().events.is_empty());
    }

    #[test]
    fn a_dropped_intent_survives_recovery_and_needs_a_full_queue() {
        let mut original = ZoneSimulation::new(ZoneId::new(1));
        original.add_player(1).unwrap();
        for sequence in 1..=u32::try_from(MAX_PENDING_INTENTS).unwrap() + 1 {
            original
                .apply_command(1, sequence, ZoneCommand::CancelCast)
                .unwrap();
        }
        let checkpoint = original.snapshot().unwrap();
        let mut recovered =
            ZoneSimulation::from_snapshot(checkpoint.clone(), Arc::clone(original.content()))
                .unwrap();
        original.advance_tick().unwrap();
        recovered.advance_tick().unwrap();
        assert_eq!(recovered.snapshot().unwrap(), original.snapshot().unwrap());

        let mut inconsistent = checkpoint;
        inconsistent.players[0].combat.intents.pop();
        assert_eq!(
            ZoneSimulation::from_snapshot(inconsistent, Arc::clone(original.content()))
                .err()
                .unwrap()
                .message(),
            "only a full intent queue drops intents"
        );
    }

    #[test]
    fn malformed_movement_fails_without_consuming_the_sequence() {
        let mut zone = ZoneSimulation::new(ZoneId::new(1));
        zone.add_player(1).unwrap();
        for (forward, strafe) in [(2, 0), (0, -2), (i8::MIN, 1), (1, i8::MAX)] {
            let error = zone
                .apply_command(
                    1,
                    3,
                    ZoneCommand::Move {
                        forward,
                        strafe,
                        facing: 9,
                    },
                )
                .unwrap_err();
            assert_eq!(
                error.message(),
                "movement components must be between -1 and 1"
            );
        }
        let player = &zone.snapshot().unwrap().players[0];
        assert_eq!(
            (
                player.facing,
                player.forward,
                player.strafe,
                player.last_sequence
            ),
            (0, 0, 0, 0)
        );
        zone.apply_command(
            1,
            3,
            ZoneCommand::Move {
                forward: -1,
                strafe: 1,
                facing: 9,
            },
        )
        .unwrap();
    }

    #[test]
    fn recovery_rejects_out_of_range_movement_intent() {
        let mut zone = ZoneSimulation::new(ZoneId::new(1));
        zone.add_player(1).unwrap();
        let valid = zone.snapshot().unwrap();
        for (forward, strafe) in [(2, 0), (0, -2)] {
            let mut invalid = valid.clone();
            invalid.players[0].forward = forward;
            invalid.players[0].strafe = strafe;
            assert_eq!(
                ZoneSimulation::from_snapshot(invalid, Arc::clone(zone.content()))
                    .err()
                    .unwrap()
                    .message(),
                "movement components must be between -1 and 1"
            );
        }
        let mut invalid_slot = valid;
        invalid_slot.players[0].spawn_slot = u16::try_from(MAX_PLAYERS_PER_ZONE).unwrap();
        assert!(ZoneSimulation::from_snapshot(invalid_slot, Arc::clone(zone.content())).is_err());
    }

    #[test]
    fn player_snapshot_applies_zone_owned_interest_policy() {
        let mut zone = ZoneSimulation::new(ZoneId::new(1));
        // The default grid spaces one row of spawn slots 200 units apart along
        // +X: player 24 stands 4 600 units from player 1, beyond 45 m.
        for player_id in 1..=24 {
            zone.add_player(player_id).unwrap();
        }

        let canonical = zone.snapshot().unwrap();
        let visible = zone.snapshot_for_player(1).unwrap();

        assert_eq!(canonical.players.len(), 24);
        assert_eq!(visible.viewer_id, 1);
        assert_eq!(visible.entities.len(), 23);
        assert!(
            visible
                .entities
                .iter()
                .all(|entity| entity.kind == EntityKind::Player && entity.id != 24)
        );
        // The viewer leads, then nearer units; equal distances order by ID.
        let middle = zone.project_for_player(3).unwrap();
        let order: Vec<_> = middle.snapshot.entities.iter().map(|e| e.id).collect();
        assert_eq!(order[..5], [3, 2, 4, 1, 5]);
        assert_eq!(middle.stats.relevant, 24);
    }

    #[test]
    fn projection_carries_facing_and_saturates_presentation_velocity() {
        let mut zone = ZoneSimulation::new(ZoneId::new(1));
        zone.add_player(1).unwrap();
        zone.add_player(2).unwrap();
        zone.apply_command(
            2,
            1,
            ZoneCommand::Move {
                forward: 0,
                strafe: 0,
                facing: 40_000,
            },
        )
        .unwrap();
        let mut canonical = zone.snapshot().unwrap();
        canonical.players[0].velocity = [70_000.0, -70_000.0, 32_767.0];
        let zone = ZoneSimulation::from_snapshot(canonical, Arc::clone(zone.content())).unwrap();

        let visible = zone.snapshot_for_player(2).unwrap();

        assert_eq!(visible.viewer_id, 2);
        assert_eq!(visible.acknowledged_sequence, 1);
        let [viewer, other] = &visible.entities[..] else {
            panic!("both players are relevant");
        };
        assert_eq!((viewer.id, viewer.facing), (2, 40_000), "the viewer leads");
        assert_eq!(other.id, 1);
        assert_eq!(other.velocity, [i8::MAX, i8::MIN, i8::MAX]);
        assert_eq!(other.facing, 0);
        assert_eq!(
            zone.snapshot().unwrap().players[0].velocity,
            [70_000.0, -70_000.0, 32_767.0],
            "canonical state keeps exact velocity"
        );
    }
}
