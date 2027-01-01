//! Canonical snapshots: every authoritative field needed to continue a zone
//! exactly, for trusted replay and recovery. Content is referenced by its
//! revision (a content hash), never embedded: recovery needs the identical
//! [`ZoneContent`] and fails closed on any mismatch.

use std::collections::BTreeSet;
use std::sync::Arc;

use crate::physics::RigidBody;

use crate::ability::{
    AbilityId, AuraKind, CREATURE_ABILITY_JITTER_TICKS, GLOBAL_COOLDOWN_TICKS, MAX_AURAS,
    MAX_COOLDOWNS, ability_by_id, learned,
};
use crate::ai::is_wander_point;
use crate::class::ResourceClock;
use crate::content::within_content_range;
use crate::creature::{CreatureState, Life, MAX_THREAT_ENTRIES};
use crate::entity::body_id;
use crate::rng::ZoneRng;
use crate::unit::{PLAYER_START_LEVEL, player_max_health};
use crate::zone::{Axis, MAX_PENDING_INTENTS, PLAYER_HALF_EXTENTS, PlayerState, physics_error};
use crate::{
    Aura, CastState, ClassChoice, Cooldown, CreatureId, EntityRef, MAX_EVENTS_PER_PLAYER,
    MAX_PLAYERS_PER_ZONE, PlayerId, ZoneContent, ZoneError, ZoneEvent, ZoneId, ZoneSimulation,
};

/// A queued discrete intent, consumed by the next tick in sequence order.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PlayerIntent {
    Training(crate::training::Control),
    SelectTarget(Option<EntityRef>),
    Loot(crate::LootClaim),
    /// A weapon swing (#517) toward `facing`, resolved by the next tick or once the swing
    /// timer allows.
    Swing {
        facing: u16,
        aim: Option<i16>,
    },
    /// A fighting input under the fresh rules (#1896), resolved by the next tick or once the
    /// fighter is free: see [`crate::ZoneCommand::Fight`].
    Fight {
        input: crate::FightInput,
        aim: crate::FightAim,
    },
    ReleaseSpirit,
    /// Reset Character (#1525): see [`crate::ZoneCommand::ResetCharacter`].
    ResetCharacter,
    MoveItem {
        source: u8,
        destination: u8,
        quantity: u16,
    },
    UseAbility {
        ability: u32,
        target: Option<EntityRef>,
        facing: Option<u16>,
    },
    /// A directed strike (#154), resolved by the next tick.
    DirectedStrike {
        ability: u32,
        facing: u16,
        aim: crate::StrikeAim,
    },
    /// Holds or releases the shield guard (#156), in order with strikes so
    /// the last-pressed gesture wins.
    Guard(Option<crate::StrikeHeight>),
    SetWeaponDrawn(bool),
    UseDoor {
        door: crate::DoorId,
        open: bool,
    },
    /// Sits on a seat or, with `None`, the ground (#619).
    Sit(Option<crate::SeatId>),
    /// Starts or stops repairing a destructible piece (#305).
    Repair(Option<crate::PieceId>),
    CancelCast,
    /// A group order for the player's minions (#295).
    CommandMinions(crate::MinionOrder),
    ChooseClass {
        class: u8,
        sex: u8,
    },
    EquipItem {
        bag_slot: u8,
    },
    UnequipItem {
        equipment_slot: u8,
    },
    BuyItem {
        npc: crate::NpcId,
        offer: u32,
        quantity: u16,
    },
    SellItem {
        npc: crate::NpcId,
        bag_slot: u8,
        quantity: u16,
    },
    /// A chat line or an emote (#69).
    Chat(crate::ChatMessage),
    AcceptQuest {
        npc: crate::NpcId,
        quest: u32,
    },
    CompleteQuest {
        npc: crate::NpcId,
        quest: u32,
        choice: u8,
    },
    AbandonQuest {
        quest: u32,
    },
    /// Waystone travel (#145).
    UseWaystone(crate::WaystoneId),
    /// Night raid aftermath aid (#531): the task's index.
    RaidAid(u32),
    /// Night raid preparation (#532).
    RaidPrepare(crate::RaidPrep),
    /// Gathering an ore vein (#917): its content index.
    Gather(u32),
    /// Inspecting quest evidence (#1019): its ID.
    Inspect(u32),
    /// A quest action at an NPC (#1019): using an item on it, an interview or an escort.
    QuestAction(crate::NpcId),
    /// A quest decision at an NPC (#1019): the NPC and the 1-based option.
    Decide(crate::NpcId, u8),
    /// Working a mechanism (#1019): its ID.
    Operate(u32),
    /// Lifting a load (#1077): its source, or `None` for the player's own set-down load.
    Lift(Option<crate::LoadSpotId>),
    /// Setting the carried load down (#1077).
    SetDown,
    /// Skinning a beast corpse (#917).
    Skin(crate::CreatureId),
    /// A Need/Greed/Pass answer to a boss drop (#404).
    RollDepthsDrop {
        run: u64,
        drop: u8,
        choice: crate::RollChoice,
    },
    /// A manual claim of a held boss drop (#404).
    ClaimDepthsDrop {
        run: u64,
        drop: u8,
    },
    /// A host notice for the player (#404): the error line it sees, in order with commands.
    Notice(crate::ErrorCode),
}

/// A pending intent and the ticks of lateness its command's observation
/// reported (Atlas 5.9.6, #415): at most
/// [`crate::action::LATE_INPUT_GRACE_TICKS`], 0 without an observation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct QueuedIntent {
    pub intent: PlayerIntent,
    pub late: u8,
}

impl From<PlayerIntent> for QueuedIntent {
    /// An intent that is not late.
    fn from(intent: PlayerIntent) -> Self {
        Self { intent, late: 0 }
    }
}

/// A creature's decision state.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CreatureAi {
    /// Waiting `timer` ticks, or walking to `destination` for at most `timer` ticks.
    Idle {
        timer: u16,
        destination: Option<[i32; 2]>,
    },
    /// Fighting its threat leader.
    Engaged,
    /// Running home for `ticks` ticks so far.
    Evading { ticks: u16 },
    /// Holding a boss's rally `point` for `ticks` more ticks after the boss fell (#276).
    Rallying { ticks: u16, point: [i32; 2] },
    /// An aquatic creature following submerged `player` for `ticks` more ticks, without
    /// combat (#274).
    Trailing { player: crate::PlayerId, ticks: u16 },
}

/// A creature's life cycle; the tick numbers are those of its death.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CreatureLife {
    Alive,
    Corpse { died_at: u64 },
    Despawned { died_at: u64 },
}

/// One threat table row.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ThreatEntry {
    pub entity: EntityRef,
    pub threat: u32,
}

/// Unit and combat state of a player.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CanonicalPlayerCombat {
    pub training: Option<Box<crate::training::Session>>,
    pub level: u8,
    /// Current-level XP; zero at the starter cap.
    pub experience: u32,
    /// Zero means dead.
    pub health: u32,
    pub target: Option<EntityRef>,
    /// A pressed weapon swing (#517) waiting for the swing timer, a stun or a held landing.
    pub swing_queued: bool,
    /// The queued swing's camera aim (#1319), `None` to aim at each body.
    pub swing_aim: Option<i16>,
    pub swing_timer: u16,
    pub combat_timer: u16,
    pub environmental_damage_until: u64,
    /// Explicit weapon mode, independent of the combat threat/regen timer (#802).
    pub weapon_drawn: bool,
    pub calm_ticks: u16,
    /// Queued intents in sequence order.
    pub intents: Vec<QueuedIntent>,
    /// A later intent found the queue full and was dropped; the next tick
    /// reports it. Only a full queue drops intents.
    pub intents_dropped: bool,
    /// The latest zone tick a command of the player reported having observed
    /// (#415); a later observation may not be older. 0 before the first.
    pub last_observed: u64,
    /// Events of the current tick.
    pub events: Vec<ZoneEvent>,
    pub abilities: CanonicalPlayerAbilities,
    /// Airborne state and landing recovery (#155).
    pub landing: crate::LandingState,
    /// A climb or mantle in progress (#490).
    pub traversal: crate::Traversal,
    /// What the player sits on (#619).
    pub sitting: crate::Sitting,
    /// A pending press, a dodge roll in progress or its cooldown (#516).
    pub roll: crate::Roll,
    /// The roll or landing the clients still draw the body finishing (#1692).
    pub tail: Option<crate::hurt_volume::TrackTail>,
    /// The walk's drive, time off the ground and buffered jump (#1763).
    pub footing: sim_movement::Footing,
    /// A pending sword → Shield Bash follow-up (#157).
    pub combo: Option<crate::ComboOpening>,
    /// Ticks left of a directed strike's committed recovery (#156).
    pub strike_recovery: u16,
    /// A running timed swing (#679).
    pub swing: Option<crate::Swing>,
    /// The basic strike's chain and pending strike (#885).
    pub melee: crate::MeleeState,
    /// The fighter's pacing under the fresh rules (#1896); quiet outside them.
    pub fight: crate::FightState,
    /// The destructible piece the player is repairing (#305).
    pub repairing: Option<crate::PieceId>,
}

/// Class, resource and ability state of a player; all zero and empty until
/// the player chooses a class.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct CanonicalPlayerAbilities {
    pub class: Option<ClassChoice>,
    pub resource: u16,
    /// Ticks counted toward the next resource step.
    pub resource_ticks: u16,
    /// Arcanist five-second rule: ticks left without mana regeneration.
    pub mana_delay: u16,
    pub global_cooldown: u16,
    /// The length the running global cooldown began with (#885).
    pub global_cooldown_total: u16,
    /// Running cooldowns in ability order.
    pub cooldowns: Vec<Cooldown>,
    pub cast: Option<CastState>,
    /// Auras in slot order.
    pub auras: Vec<Aura>,
    /// The held shield guard and its break recovery (#156).
    pub guard: crate::GuardState,
    /// A Cleric's Divine Reckoning pools in ascending creature order (#936).
    pub reckoning: Vec<crate::Harm>,
}

/// Ability state of a creature: its content-bound ability's timer, its cast
/// and its auras.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct CanonicalCreatureAbilities {
    pub ability_timer: u16,
    pub cast: Option<CastState>,
    /// Auras in slot order.
    pub auras: Vec<Aura>,
}

impl Default for CanonicalPlayerCombat {
    /// A freshly admitted player: level 1, full health, no target.
    fn default() -> Self {
        Self {
            training: None,
            level: PLAYER_START_LEVEL,
            experience: 0,
            health: player_max_health(PLAYER_START_LEVEL),
            target: None,
            swing_queued: false,
            swing_aim: None,
            swing_timer: 0,
            combat_timer: 0,
            environmental_damage_until: 0,
            weapon_drawn: false,
            calm_ticks: 0,
            intents: Vec::new(),
            intents_dropped: false,
            last_observed: 0,
            events: Vec::new(),
            abilities: CanonicalPlayerAbilities::default(),
            landing: crate::LandingState::default(),
            traversal: crate::Traversal::Free,
            sitting: crate::Sitting::No,
            roll: crate::Roll::Ready,
            tail: None,
            footing: sim_movement::Footing::STILL,
            combo: None,
            strike_recovery: 0,
            swing: None,
            melee: crate::MeleeState::default(),
            fight: crate::FightState::default(),
            repairing: None,
        }
    }
}

/// The capsule of a player whose save names none (#1951): low, so the first movement pass grows it
/// as far as there is room and never starts it inside a ceiling.
pub const UNSAVED_TRIM: crate::physics::Trim = sim_movement::Posture::Low.trim();

/// `position` (body centre, units) and `velocity` (units per tick) are the exact `f32`
/// physics state (#271), so recovery continues exactly.
#[derive(Clone, Debug, PartialEq)]
pub struct CanonicalPlayerSnapshot {
    pub player_id: PlayerId,
    pub position: [f32; 3],
    pub velocity: [f32; 3],
    /// How much of the box its collision capsule leaves out now (#1605): how far a body has
    /// grown back into the room around it depends on its way there, so a restored one takes it
    /// from here (#1951).
    pub trim: crate::physics::Trim,
    pub facing: u16,
    pub forward: i8,
    pub strafe: i8,
    pub jump_pending: bool,
    /// Held swim ascent or descent, `-1..=1` (#274).
    pub rise: i8,
    /// Breath and drowning clock (#274).
    pub breath: crate::Breath,
    pub last_sequence: u32,
    pub spawn_slot: u16,
    pub copper: u32,
    pub inventory: crate::Inventory,
    pub inventory_revision: u64,
    /// Equipped items; validated against the catalog by construction.
    pub equipment: crate::Equipment,
    pub combat: CanonicalPlayerCombat,
    /// The first tick the player may speak again.
    pub chat_ready_at: u64,
    /// Chat lines the player heard this tick, at most [`crate::MAX_CHAT_PER_TICK`].
    pub chat: Vec<crate::ChatLine>,
    /// Active and turned-in quests; validated against the content.
    pub quests: crate::QuestLog,
    /// Waystones unlocked by exploration (#145).
    pub waystones: crate::WaystoneSet,
    /// Named areas discovered (#916).
    pub discoveries: std::collections::BTreeSet<crate::AreaId>,
    /// Weapon-family mastery (#915) and the practice banked against living foes.
    pub mastery: crate::WeaponMastery,
    pub practice: Vec<crate::Practice>,
    /// Discovery caches opened (#913).
    pub caches: std::collections::BTreeSet<u32>,
    /// Rare enemies recorded in the journal (#1388).
    pub rares: std::collections::BTreeSet<u32>,
    /// The durable character this session plays and its depths receipts (#404).
    pub character: Option<crate::CharacterId>,
    pub depths: crate::DepthsRecord,
    /// Cosmetic appearance (#1371).
    pub appearance: crate::Appearance,
    /// Ticks until Reset Character may be used again (#1588), at most
    /// [`crate::RESET_CHARACTER_COOLDOWN_TICKS`].
    pub reset_cooldown: u16,
}

/// A creature; `position` is its body or corpse, zero once despawned, and
/// `velocity` is zero unless it is alive.
#[derive(Clone, Debug, PartialEq)]
pub struct CanonicalCreatureSnapshot {
    pub generation: u64,
    /// This life's own random stream (#861).
    pub rng_state: u64,
    pub creature_id: CreatureId,
    pub level: u8,
    pub health: u32,
    pub facing: u16,
    /// Exact `f32` body state while alive; a corpse's whole-unit position.
    pub position: [f32; 3],
    pub velocity: [f32; 3],
    pub life: CreatureLife,
    pub ai: CreatureAi,
    /// Ordered by entity.
    pub threat: Vec<ThreatEntry>,
    pub swing_timer: u16,
    /// A beast's attack winding up toward its bite (#889).
    pub attack: Option<crate::PendingAttack>,
    pub combat_timer: u16,
    /// Ticks it still guards its flank after one was struck (#949).
    pub wary_ticks: u16,
    /// Ticks it still stands winded after a missed charge or heavy attack (#1770).
    pub winded: u16,
    pub tapped_by: Option<PlayerId>,
    /// Tick of the claim. Older layouts retain reward ownership with no attempt stamp.
    pub claimed_at: Option<u64>,
    pub environmental_damage_until: u64,
    pub loot: Option<crate::LootRewards>,
    /// The tapper's party members who share the corpse (#404), ascending.
    pub loot_party: Vec<PlayerId>,
    pub abilities: CanonicalCreatureAbilities,
    /// A fighting boss's attempt (#276): locked participants and contributors.
    pub encounter: Option<crate::BossEncounter>,
    /// A night raider's incident and march (#530).
    pub raid: Option<crate::RaidMember>,
}

/// Everything authoritative about a zone at a tick boundary, with its
/// content referenced by identity.
#[derive(Clone, Debug, PartialEq)]
pub struct CanonicalZoneSnapshot {
    pub rewards: Option<crate::RewardHistory>,
    pub zone_id: ZoneId,
    pub tick: u64,
    pub content_revision: u64,
    pub rng_state: u64,
    pub loot_rng_state: u64,
    /// The host's secret world seed (#1111) that creature lives and event days derive from
    /// with the content seed; 0 for none. Canonical only: no projection carries it.
    pub world_seed: u64,
    /// Ordered by player ID.
    pub players: Vec<CanonicalPlayerSnapshot>,
    /// One record per content spawn, in creature-ID order.
    pub creatures: Vec<CanonicalCreatureSnapshot>,
    /// One state per content door, in door-ID order (#158).
    pub doors: Vec<crate::CanonicalDoor>,
    /// Each player's party view (#404), ordered by player ID.
    pub parties: Vec<(PlayerId, crate::PartyState)>,
    /// Flying and stuck projectiles in ID order, and the next projectile ID (#286).
    pub projectiles: Vec<crate::Projectile>,
    pub next_projectile: u32,
    /// Forced moves in progress and immunities, in unit order (#287).
    pub forced: Vec<(crate::EntityRef, crate::ForcedState)>,
    /// Hit reactions running on living players and creatures, in unit order (#1627).
    pub reactions: Vec<(crate::EntityRef, crate::ReactionState)>,
    /// Pieces of broken props in ID order, and the next piece ID (#288).
    pub debris: Vec<crate::Debris>,
    pub next_debris: u32,
    /// Boulders' spin, pusher and return timer in creature-ID order (#299).
    pub boulders: Vec<crate::CanonicalBoulder>,
    /// World traps' firing and hit memory in trap-ID order (#300).
    pub traps: Vec<crate::CanonicalTrap>,
    /// Every destructible piece's health and last change, in content order (#305).
    pub pieces: Vec<crate::CanonicalPiece>,
    /// Standing summoned terrain in ID order, and the next ID (#293).
    pub summoned_terrain: Vec<crate::SummonedTerrain>,
    pub next_summoned_terrain: u32,
    /// Summoned minions in ID order, and the next minion ID (#295).
    pub minions: Vec<crate::CanonicalMinion>,
    pub next_minion: u32,
    /// The night raid (#530).
    pub raid: crate::RaidState,
    /// Each further raid site's state (#1019), in content order; empty with one site or none.
    pub site_raids: Vec<crate::RaidState>,
    /// When each ore vein is full again and which corpses were skinned (#917).
    pub gathering: crate::GatheringState,
    /// Private-home residents a knock woke, in NPC-ID order (#158).
    pub wakes: Vec<crate::NpcWake>,
    /// Running quest escorts (#1019), in NPC order.
    pub escorts: Vec<crate::EscortState>,
    /// Strays away from their scatter points (#1019), in NPC order.
    pub strays: Vec<crate::StrayState>,
    /// The running or settling watch over the flock (#1019).
    pub watch: Option<crate::WatchState>,
    /// Supply patrols' runs under way or at rest (#1019), in lookout order.
    pub supply_runs: Vec<crate::SupplyRun>,
    /// Carts crossing the ford or settling after it (#1019), in carter order.
    pub crossing_runs: Vec<crate::CrossingRun>,
    /// Lures lying at their spots (#1019), in spot order.
    pub lures: Vec<crate::LureState>,
    /// Standing smoke clouds (#949), oldest first.
    pub smoke: Vec<crate::SmokeCloud>,
    /// Limited vendor offers' purchase counts (#1589): global ones first, then each buyer's.
    pub vendor_sales: Vec<crate::VendorSale>,
    /// Every player's one load, carried or set down (#1077), in player-ID order.
    pub loads: Vec<crate::LoadState>,
    /// Every construction site's material and raising (#1019), in content order.
    pub constructions: Vec<crate::ConstructionState>,
    /// Every seal's set mechanisms and opening (#1019), in content order.
    pub seals: Vec<crate::SealState>,
    /// Every ward's exposure (#1019), in content order.
    pub wards: Vec<crate::WardState>,
    /// The private run bound to a depths zone (#404).
    pub depths: Option<crate::DepthsRun>,
    /// Where bodies stood over the last ticks of a match with hit rewind (#680), oldest
    /// first; empty without it.
    pub rewind_history: Vec<crate::RewindFrame>,
    /// The creatures that fight on a skeleton under the fresh rules (#1916) and are not at rest,
    /// with their foe's state, in creature-ID order.
    pub foes: Vec<(CreatureId, crate::FoeState)>,
    /// The living creatures' chases in progress and the spots they gave up on (#1882), in
    /// creature-ID order.
    pub pursuits: Vec<(CreatureId, crate::Pursuit)>,
}

impl CanonicalZoneSnapshot {
    /// The snapshot as if `player_id` left the zone at this tick boundary: exactly the
    /// canonical effect of [`ZoneSimulation::remove_player`], applied to the record instead of
    /// a restored simulation (#1003). Its unit, party view and reward receipts go, its minions
    /// vanish with it, and every creature, forced move and remaining player drops it from
    /// threat, casts, charges, selection and corpse claims. An absent player changes nothing.
    /// A load it still carries is gone: the record knows no ground to set it down on, which
    /// [`ZoneSimulation::playerless_snapshot`] does first.
    pub fn depart_player(&mut self, player_id: PlayerId) -> bool {
        let Some(index) = self
            .players
            .iter()
            .position(|player| player.player_id == player_id)
        else {
            return false;
        };
        let departing = self.players.remove(index);
        if departing.combat.training.is_some() {
            self.projectiles
                .retain(|shot| shot.owner != EntityRef::Player(player_id));
        }
        self.parties.retain(|(player, _)| *player != player_id);
        self.loads
            .retain(|load| load.player != player_id || !load.carried());
        if let Some(rewards) = &mut self.rewards {
            rewards.remove_player(player_id);
        }
        let entity = EntityRef::Player(player_id);
        // `forget_caster`: its auras end on every unit.
        for player in &mut self.players {
            player
                .combat
                .abilities
                .auras
                .retain(|aura| aura.caster != entity);
        }
        for creature in &mut self.creatures {
            creature
                .abilities
                .auras
                .retain(|aura| aura.caster != entity);
        }
        self.forget_forced_unit(entity);
        let minions: Vec<EntityRef> = self
            .minions
            .iter()
            .filter(|record| record.minion.summoner == player_id)
            .map(|record| EntityRef::Minion(record.minion.id))
            .collect();
        self.minions
            .retain(|record| record.minion.summoner != player_id);
        for &minion in &minions {
            self.forget_forced_unit(minion);
        }
        for creature in &mut self.creatures {
            for &minion in &minions {
                crate::creature::forget_departed(
                    &mut creature.threat,
                    &mut creature.abilities.cast,
                    minion,
                );
            }
            crate::creature::forget_departed(
                &mut creature.threat,
                &mut creature.abilities.cast,
                entity,
            );
            crate::creature::release_departed_loot(
                &mut creature.tapped_by,
                &mut creature.claimed_at,
                &mut creature.loot_party,
                &mut creature.loot,
                player_id,
            );
        }
        for player in &mut self.players {
            let combat = &mut player.combat;
            if combat
                .target
                .is_some_and(|target| target == entity || minions.contains(&target))
            {
                combat.target = None;
            }
            if combat
                .abilities
                .cast
                .is_some_and(|cast| cast.target == Some(entity))
            {
                combat.abilities.cast = None;
            }
            if combat.combo.is_some_and(|combo| combo.target == entity) {
                combat.combo = None;
            }
        }
        true
    }

    /// `ZoneSimulation::forget_forced_unit` on the record: the unit's own move goes and
    /// charges aimed at it end with the usual immunity.
    fn forget_forced_unit(&mut self, departed: EntityRef) {
        self.forced.retain(|(unit, _)| *unit != departed);
        self.reactions.retain(|(unit, _)| *unit != departed);
        for (_, state) in &mut self.forced {
            if state
                .moving
                .and_then(|moving| moving.charge)
                .is_some_and(|(target, _)| target == departed)
            {
                state.moving = None;
                state.immune = crate::forced::FORCED_IMMUNITY_TICKS;
            }
        }
    }
}

impl ZoneSimulation {
    /// The canonical snapshot of this zone with every player departed, as if each left in
    /// player-ID order (#40, #1003): the world a checkpoint saves while characters persist in
    /// their own records. It restores no second simulation or physics world.
    pub fn playerless_snapshot(&self) -> Result<CanonicalZoneSnapshot, ZoneError> {
        let mut snapshot = self.snapshot()?;
        snapshot.loads = self.departed_loads();
        let players: Vec<PlayerId> = self.players.keys().copied().collect();
        for player_id in players {
            snapshot.depart_player(player_id);
        }
        Ok(snapshot)
    }

    pub fn snapshot(&self) -> Result<CanonicalZoneSnapshot, ZoneError> {
        let players = self
            .players
            .iter()
            .map(|(&player_id, state)| {
                let body = self.player_body(player_id)?;
                Ok(CanonicalPlayerSnapshot {
                    player_id,
                    position: body.exact_position(),
                    velocity: body.exact_velocity(),
                    trim: body.trim(),
                    facing: state.facing,
                    forward: state.forward.get(),
                    strafe: state.strafe.get(),
                    jump_pending: state.jump_pending,
                    rise: state.rise.get(),
                    breath: state.breath,
                    last_sequence: state.last_sequence,
                    spawn_slot: state.spawn_slot,
                    copper: state.copper,
                    inventory: (*state.inventory).clone(),
                    inventory_revision: state.inventory_revision,
                    equipment: *state.equipment,
                    combat: CanonicalPlayerCombat {
                        training: state.training.clone(),
                        level: state.level,
                        experience: state.experience,
                        health: state.health,
                        target: state.target,
                        swing_queued: state.swing_queued,
                        swing_aim: state.swing_aim,
                        swing_timer: state.swing_timer,
                        combat_timer: state.combat_timer,
                        environmental_damage_until: if state.environmental_damage_until > self.tick
                        {
                            state.environmental_damage_until
                        } else {
                            0
                        },
                        weapon_drawn: state.weapon_drawn,
                        calm_ticks: state.calm_ticks,
                        intents: state.intents.clone(),
                        intents_dropped: state.intents_dropped,
                        last_observed: state.last_observed,
                        events: state.events.clone(),
                        abilities: CanonicalPlayerAbilities {
                            class: state.class,
                            resource: state.resource.value,
                            resource_ticks: state.resource.ticks,
                            mana_delay: state.resource.delay,
                            global_cooldown: state.global_cooldown,
                            global_cooldown_total: state.global_cooldown_total,
                            cooldowns: state.cooldowns.clone(),
                            cast: state.cast,
                            auras: state.auras.clone(),
                            guard: state.guard,
                            reckoning: state.reckoning.clone(),
                        },
                        landing: state.landing,
                        traversal: state.traversal,
                        sitting: state.sitting,
                        roll: state.roll,
                        tail: state.tail,
                        footing: state.footing,
                        combo: state.combo,
                        strike_recovery: state.strike_recovery,
                        swing: state.swing,
                        melee: state.melee,
                        fight: state.fight,
                        repairing: state.repairing,
                    },
                    chat_ready_at: state.chat_ready_at,
                    chat: state.chat.clone(),
                    quests: (*state.quests).clone(),
                    waystones: (*state.waystones).clone(),
                    discoveries: (*state.discoveries).clone(),
                    mastery: state.mastery,
                    practice: state.practice.clone(),
                    caches: state.caches.clone(),
                    rares: (*state.rares).clone(),
                    character: state.character.clone(),
                    depths: *state.depths,
                    appearance: state.appearance,
                    reset_cooldown: state.reset_cooldown,
                })
            })
            .collect::<Result<Vec<_>, ZoneError>>()?;
        let creatures = self
            .creatures
            .iter()
            .map(|(&creature_id, creature)| {
                let (position, velocity, life) = match creature.life {
                    Life::Alive => {
                        let body = self
                            .world
                            .body(body_id(EntityRef::Creature(creature_id)))
                            .ok_or_else(|| ZoneError::new("creature physics body is missing"))?;
                        // A movable prop's exact slide state (#58).
                        let (position, velocity) = self
                            .prop_motion_of(creature_id)
                            .map_or((body.exact_position(), body.exact_velocity()), |motion| {
                                (motion.position, motion.velocity)
                            });
                        (position, velocity, CreatureLife::Alive)
                    }
                    Life::Corpse { died_at, position } => (
                        position.map(|axis| axis as f32),
                        [0.0; 3],
                        CreatureLife::Corpse { died_at },
                    ),
                    Life::Despawned { died_at } => {
                        ([0.0; 3], [0.0; 3], CreatureLife::Despawned { died_at })
                    }
                };
                Ok(CanonicalCreatureSnapshot {
                    generation: creature.generation,
                    rng_state: creature.rng.state(),
                    creature_id,
                    level: creature.level,
                    health: creature.health,
                    facing: creature.facing,
                    position,
                    velocity,
                    life,
                    ai: creature.ai,
                    threat: creature.threat.clone(),
                    swing_timer: creature.swing_timer,
                    attack: creature.attack,
                    combat_timer: creature.combat_timer,
                    wary_ticks: creature.wary_ticks,
                    winded: creature.winded,
                    tapped_by: creature.tapped_by,
                    claimed_at: creature.claimed_at,
                    environmental_damage_until: if creature.environmental_damage_until > self.tick {
                        creature.environmental_damage_until
                    } else {
                        0
                    },
                    loot_party: creature.loot_party.clone(),
                    loot: creature.loot,
                    abilities: CanonicalCreatureAbilities {
                        ability_timer: creature.ability_timer,
                        cast: creature.cast,
                        auras: creature.auras.clone(),
                    },
                    encounter: creature.encounter.clone(),
                    raid: creature.raid,
                })
            })
            .collect::<Result<Vec<_>, ZoneError>>()?;
        Ok(CanonicalZoneSnapshot {
            rewards: self.rewards.clone(),
            zone_id: self.zone_id,
            tick: self.tick,
            content_revision: self.content.revision(),
            rng_state: self.rng.state(),
            loot_rng_state: self.loot_rng.state(),
            world_seed: self.world_seed,
            players,
            creatures,
            doors: self.canonical_doors(),
            parties: self
                .parties
                .iter()
                .map(|(player, state)| (*player, state.clone()))
                .collect(),
            projectiles: self.projectiles.values().copied().collect(),
            next_projectile: self.next_projectile,
            forced: self.forced_states(),
            reactions: self.reaction_states(),
            debris: self.debris.values().copied().collect(),
            next_debris: self.next_debris,
            boulders: self.canonical_boulders(),
            traps: self.canonical_traps(),
            pieces: self.canonical_pieces(),
            summoned_terrain: self.summoned_terrain.values().copied().collect(),
            next_summoned_terrain: self.next_summoned_terrain,
            minions: self.canonical_minions()?,
            next_minion: self.next_minion,
            raid: self.raid.clone(),
            site_raids: self.site_raids.clone(),
            gathering: (*self.gathering).clone(),
            wakes: self.canonical_wakes(),
            escorts: self.canonical_escorts(),
            strays: self.canonical_strays(),
            watch: self.watch.clone(),
            supply_runs: self.canonical_supply_runs(),
            crossing_runs: self.canonical_crossing_runs(),
            lures: self.canonical_lures(),
            smoke: self.smoke.clone(),
            vendor_sales: self.canonical_vendor_sales(),
            loads: self.canonical_loads(),
            constructions: self.canonical_constructions(),
            seals: self.canonical_seals(),
            wards: self.ward_views(),
            depths: self.depths.clone(),
            rewind_history: self.canonical_rewind_history(),
            foes: self
                .creatures
                .iter()
                .filter(|(_, creature)| !creature.foe.is_quiet())
                .map(|(&id, creature)| (id, creature.foe))
                .collect(),
            pursuits: self.canonical_pursuits(),
        })
    }

    /// Restores a zone from a canonical snapshot and the content it was
    /// taken with. Any content identity mismatch or inconsistent state fails
    /// closed; the restored zone continues exactly.
    pub fn from_snapshot(
        snapshot: CanonicalZoneSnapshot,
        content: Arc<ZoneContent>,
    ) -> Result<Self, ZoneError> {
        crate::ZoneBuild::new(snapshot.zone_id, content, snapshot.world_seed)?.restore(snapshot)
    }

    /// Refuses `snapshot` as [`Self::from_snapshot`] does before building anything.
    pub(crate) fn check_restorable(
        snapshot: &CanonicalZoneSnapshot,
        content: &ZoneContent,
    ) -> Result<(), ZoneError> {
        if snapshot.content_revision != content.revision() {
            return Err(ZoneError::new(
                "snapshot content identity does not match the supplied zone content",
            ));
        }
        if snapshot.players.len() > MAX_PLAYERS_PER_ZONE {
            return Err(ZoneError::new("zone player capacity reached"));
        }
        Ok(())
    }

    /// [`Self::from_snapshot`] onto `zone`, the static world of [`Self::without_creatures_in`] for
    /// the snapshot's zone, content and world seed, which [`Self::check_restorable`] admitted.
    pub(crate) fn restore_onto(
        mut zone: Self,
        snapshot: CanonicalZoneSnapshot,
    ) -> Result<Self, ZoneError> {
        zone.tick = snapshot.tick;
        zone.rng = ZoneRng::from_state(snapshot.rng_state);
        zone.loot_rng = ZoneRng::from_state(snapshot.loot_rng_state);
        snapshot.raid.validate(snapshot.tick, zone.content.raid())?;
        if zone.content.raid().is_none() && snapshot.raid != crate::RaidState::default() {
            return Err(ZoneError::new("snapshot raid state needs a raid site"));
        }
        zone.raid = snapshot.raid;
        // Each further site's state (#1019), one per site after the first.
        if snapshot.site_raids.len() != zone.content.raids().len().saturating_sub(1) {
            return Err(ZoneError::new(
                "snapshot raid sites do not match the content",
            ));
        }
        let further = zone.content.raids().get(1..).unwrap_or_default();
        for (state, site) in snapshot.site_raids.iter().zip(further) {
            // Quest defence sites are never forewarned and pay no raid rewards.
            if !state.scouted.is_empty()
                || state.warned
                || !state.rewarded.is_empty()
                || !state.cart_rewarded.is_empty()
            {
                return Err(ZoneError::new(
                    "a defence site's raid state is out of range",
                ));
            }
            state.validate(snapshot.tick, Some(site))?;
        }
        zone.site_raids = snapshot.site_raids;
        let mut spawn_slots = BTreeSet::new();
        for player in snapshot.players {
            zone.restore_player(player, &mut spawn_slots)?;
        }
        if snapshot.creatures.len() != zone.content.creature_spawns().len() {
            return Err(ZoneError::new(
                "snapshot creatures do not match the content spawns",
            ));
        }
        for record in snapshot.creatures {
            zone.restore_creature(record)?;
        }
        zone.restore_foes(&snapshot.foes)?;
        zone.restore_pursuits(snapshot.pursuits)?;
        zone.restore_gathering(snapshot.gathering, snapshot.tick)?;
        for (player, state) in snapshot.parties {
            state.validate()?;
            if !zone.players.contains_key(&player) || zone.parties.insert(player, state).is_some() {
                return Err(ZoneError::new("snapshot party view names an absent player"));
            }
        }
        zone.restore_minions(snapshot.minions, snapshot.next_minion)?;
        let doors = zone.content.doors().to_vec();
        if snapshot.doors.len() != doors.len()
            || snapshot
                .doors
                .iter()
                .zip(&doors)
                .any(|(view, door)| view.door != door.id)
        {
            return Err(ZoneError::new(
                "snapshot doors do not match the content doors",
            ));
        }
        zone.restore_pieces(&snapshot.pieces, snapshot.tick)?;
        zone.restore_summoned(
            snapshot.summoned_terrain.clone(),
            snapshot.next_summoned_terrain,
            snapshot.tick,
        )?;
        for (view, door) in snapshot.doors.iter().zip(&doors) {
            if view.changed_tick > snapshot.tick {
                return Err(ZoneError::new(
                    "snapshot door changed after the snapshot tick",
                ));
            }
            if view.open || view.changed_tick != 0 {
                zone.set_door(door, view.open, view.changed_tick)?;
            }
        }
        if snapshot.projectiles.len() > crate::MAX_PROJECTILES
            || snapshot
                .projectiles
                .windows(2)
                .any(|pair| pair[0].id >= pair[1].id)
            || snapshot.projectiles.iter().any(|projectile| {
                crate::ability_by_id(projectile.ability).is_none()
                    || projectile
                        .position
                        .iter()
                        .chain(&projectile.velocity)
                        .any(|value| !value.is_finite())
            })
        {
            return Err(ZoneError::new("snapshot projectiles are invalid"));
        }
        zone.projectiles = snapshot
            .projectiles
            .into_iter()
            .map(|projectile| (projectile.id, projectile))
            .collect();
        zone.next_projectile = snapshot.next_projectile;
        zone.restore_forced(snapshot.forced)?;
        zone.restore_reactions(snapshot.reactions)?;
        zone.restore_debris(snapshot.debris, snapshot.next_debris)?;
        zone.restore_boulders(&snapshot.boulders)?;
        zone.restore_traps(&snapshot.traps)?;
        // The snapshot tick's routine placements and platforms (#56); doors are already as that
        // tick left them.
        zone.restore_wakes(&snapshot.wakes, snapshot.tick)?;
        zone.restore_escorts(&snapshot.escorts, snapshot.tick)?;
        zone.restore_flock(&snapshot.strays, snapshot.watch.as_ref(), snapshot.tick)?;
        zone.restore_supply_runs(&snapshot.supply_runs, snapshot.tick)?;
        zone.restore_crossing_runs(&snapshot.crossing_runs, snapshot.tick)?;
        zone.restore_lures(&snapshot.lures, snapshot.tick)?;
        zone.restore_smoke(&snapshot.smoke, snapshot.tick)?;
        zone.restore_vendor_sales(&snapshot.vendor_sales, snapshot.tick)?;
        zone.restore_loads(&snapshot.loads)?;
        zone.restore_constructions(&snapshot.constructions, snapshot.tick)?;
        zone.restore_mechanisms(&snapshot.seals, &snapshot.wards, snapshot.tick)?;
        // One unit per seat, and nobody on a seat its routine NPC holds at this tick (#619).
        let mut held = BTreeSet::new();
        for (&id, player) in &zone.players {
            if let crate::Sitting::On(seat) = player.sitting
                && (!held.insert(seat) || zone.seat_held(seat, Some(id)))
            {
                return Err(ZoneError::new("a seat is held twice"));
            }
        }
        if let Some(run) = &snapshot.depths {
            let site = zone
                .content
                .depths_site()
                .ok_or_else(|| ZoneError::new("snapshot depths run needs a depths site"))?;
            run.validate(site)?;
        }
        zone.depths = snapshot.depths;
        zone.restore_rewind_history(snapshot.rewind_history, snapshot.tick)?;
        zone.place_npcs(false)?;
        zone.schedule_platforms(zone.tick, true)?;
        if let Some(rewards) = &snapshot.rewards {
            rewards.validate()?;
            if rewards
                .players
                .keys()
                .any(|player| !zone.players.contains_key(player))
                || rewards
                    .grants
                    .iter()
                    .chain(rewards.deferred.iter().map(|entry| &entry.grant))
                    .any(|grant| !zone.players.contains_key(&grant.player))
            {
                return Err(ZoneError::new("reward history references an absent player"));
            }
            for key in rewards
                .world
                .iter()
                .chain(rewards.players.values().flatten())
                .chain(rewards.deferred.iter().map(|entry| &entry.grant.key))
            {
                if key
                    .creature_life()
                    .is_some_and(|(id, _)| !zone.creatures.contains_key(&id))
                {
                    return Err(ZoneError::new(
                        "reward history references an unknown creature",
                    ));
                }
            }
        }
        zone.rewards = snapshot.rewards;
        zone.validate_references()?;
        zone.rebuild_interest()?;
        zone.track_swimming()?;
        let trainees: Vec<_> = zone
            .players
            .iter()
            .filter_map(|(&id, p)| p.training.is_some().then_some(id))
            .collect();
        for player in trainees {
            zone.end_training(player);
        }
        Ok(zone)
    }

    fn restore_player(
        &mut self,
        player: CanonicalPlayerSnapshot,
        spawn_slots: &mut BTreeSet<u16>,
    ) -> Result<(), ZoneError> {
        let forward = Axis::new(player.forward)?;
        let strafe = Axis::new(player.strafe)?;
        let rise = Axis::new(player.rise)?;
        if !player.breath.is_valid() {
            return Err(ZoneError::new("player breath is out of range"));
        }
        if usize::from(player.spawn_slot) >= MAX_PLAYERS_PER_ZONE {
            return Err(ZoneError::new("player spawn slot is out of range"));
        }
        if self.players.contains_key(&player.player_id) {
            return Err(ZoneError::new("snapshot contains duplicate player"));
        }
        if !spawn_slots.insert(player.spawn_slot) {
            return Err(ZoneError::new("snapshot contains duplicate spawn slot"));
        }
        let combat = player.combat;
        if player.inventory_revision == 0 {
            return Err(ZoneError::new("player inventory revision is invalid"));
        }
        let max_health = crate::equipment::max_health(combat.level, &player.equipment);
        if !crate::progression::valid_progression(combat.level, combat.experience)
            || combat.health > max_health
        {
            return Err(ZoneError::new("player unit state is out of range"));
        }
        if combat.intents.len() > MAX_PENDING_INTENTS || combat.events.len() > MAX_EVENTS_PER_PLAYER
        {
            return Err(ZoneError::new("player queues exceed their capacity"));
        }
        if player.reset_cooldown > crate::RESET_CHARACTER_COOLDOWN_TICKS {
            return Err(ZoneError::new("player reset cooldown is out of range"));
        }
        if player.chat.len() > crate::MAX_CHAT_PER_TICK
            || player.chat_ready_at > self.tick.saturating_add(crate::CHAT_INTERVAL_TICKS)
        {
            return Err(ZoneError::new("player chat state is out of range"));
        }
        crate::quest::validate_log(&self.content, &player.quests)?;
        if !player.mastery.is_valid() || !crate::valid_practice(&player.practice) {
            return Err(ZoneError::new("player weapon mastery is out of range"));
        }
        if combat.intents_dropped && combat.intents.len() != MAX_PENDING_INTENTS {
            return Err(ZoneError::new("only a full intent queue drops intents"));
        }
        if combat.last_observed > self.tick
            || combat
                .intents
                .iter()
                .any(|queued| queued.late > crate::action::LATE_INPUT_GRACE_TICKS)
        {
            return Err(ZoneError::new("player observation state is out of range"));
        }
        if combat.health == 0 && combat.swing_queued {
            return Err(ZoneError::new("a dead player cannot hold a queued swing"));
        }
        // A pending strike (#885) belongs to the living, and stays within its own wind-up; the
        // strike that struck last is named only while its recovery or chain window runs (#1221).
        if !combat.melee.is_valid()
            || (combat.health == 0 && combat.melee.pending.is_some())
            || (combat.melee.last.is_some() && combat.swing_timer == 0 && combat.melee.window == 0)
        {
            return Err(ZoneError::new("player strike state is out of range"));
        }
        // A fighter's state (#1904) runs only where the content binds the fresh rules. The
        // weapon it holds is its equipped items' (#1908), valid with them.
        let fight_rules = self.content.fight_rules();
        if !combat.fight.is_valid() || (fight_rules.is_none() && !combat.fight.is_quiet()) {
            return Err(ZoneError::new("player fight state is out of range"));
        }
        // Under the fresh rules the fighter alone decides what a press begins: nothing of the
        // earlier combat runs beside it. No swing waits or recovers, no strike winds up, no
        // guard is raised, no follow-up is open and nothing is cast.
        if fight_rules.is_some()
            && (combat.swing_queued
                || combat.swing_aim.is_some()
                || combat.swing_timer != 0
                || combat.swing.is_some()
                || combat.melee != crate::MeleeState::default()
                || combat.strike_recovery != 0
                || combat.combo.is_some()
                || combat.abilities.guard.raised.is_some()
                || combat.abilities.cast.is_some())
        {
            return Err(ZoneError::new(
                "the earlier combat runs beside the fresh fighting rules",
            ));
        }
        // Dead players hold no movement. Earlier builds kept it at death, so a
        // v11 checkpoint may still carry it: recovery lets go of it, exactly as
        // death now does, instead of refusing a checkpoint of the same format.
        let alive = combat.health > 0;
        let (forward, strafe, rise, jump_pending) = if alive {
            (forward, strafe, rise, player.jump_pending)
        } else {
            (Axis::Zero, Axis::Zero, Axis::Zero, false)
        };
        if combat.abilities.class.is_some() && !self.content.binds_abilities() {
            return Err(ZoneError::new(
                "a class player needs content that binds the ability catalog",
            ));
        }
        validate_player_abilities(
            &combat.abilities,
            combat.level,
            combat.health > 0,
            self.content.fight_rules(),
        )?;
        if let Some(session) = &combat.training {
            let reserve = CanonicalPlayerAbilities {
                class: combat.abilities.class,
                resource: session.resource.value,
                resource_ticks: session.resource.ticks,
                mana_delay: session.resource.delay,
                global_cooldown: session.global_cooldown,
                global_cooldown_total: session.global_cooldown_total,
                cooldowns: session.cooldowns.clone(),
                ..Default::default()
            };
            validate_player_abilities(&reserve, combat.level, true, self.content.fight_rules())?;
            if !session.journal.valid_at(self.tick) {
                return Err(ZoneError::new("invalid training journal"));
            }
        }
        if combat
            .combo
            .is_some_and(|combo| !combo.is_valid() || combat.health == 0)
        {
            return Err(ZoneError::new("player combo state is out of range"));
        }
        if combat.strike_recovery > crate::STRIKE_RECOVERY_TICKS {
            return Err(ZoneError::new("player strike recovery is out of range"));
        }
        // A running swing (#679) needs content with timed combat, whose timing it carries.
        if let Some(swing) = combat.swing {
            let timed = self.content.timed_combat();
            if !swing.is_valid()
                || combat.health == 0
                || timed.is_none_or(|timed| {
                    timed.startup_ticks() != swing.startup || timed.active_ticks() != swing.active
                })
                // Its rewind (#680) stays within the content's cap.
                || swing.rewind
                    > self
                        .content
                        .hit_rewind()
                        .map_or(0, |rewind| rewind.max_ticks())
            {
                return Err(ZoneError::new("player timed swing is invalid"));
            }
        }
        if combat.repairing.is_some_and(|piece| {
            !alive || !self.content.pieces().iter().any(|known| known.id == piece)
        }) {
            return Err(ZoneError::new("player repair is invalid"));
        }
        if !combat.landing.is_valid() {
            return Err(ZoneError::new("player landing state is out of range"));
        }
        if !combat.traversal.is_valid() {
            return Err(ZoneError::new("player climb or mantle is out of range"));
        }
        if (!alive && combat.sitting.is_sitting())
            || matches!(combat.sitting, crate::Sitting::On(seat) if self.content.seat(seat).is_none())
        {
            return Err(ZoneError::new("player sit is invalid"));
        }
        if !combat.roll.is_valid() || (!alive && combat.roll != crate::Roll::Ready) {
            return Err(ZoneError::new("player dodge roll is out of range"));
        }
        if combat.tail.is_some_and(|tail| !tail.is_valid()) {
            return Err(ZoneError::new("player action tail is out of range"));
        }
        let guard = combat.abilities.guard;
        if guard.broken > crate::GUARD_BREAK_TICKS
            || (!alive && guard != crate::GuardState::default())
        {
            return Err(ZoneError::new("player guard state is out of range"));
        }
        let body = body_id(EntityRef::Player(player.player_id));
        self.world
            .add_body(RigidBody::moving(
                body,
                player.position,
                player.velocity,
                PLAYER_HALF_EXTENTS,
            ))
            .map_err(physics_error)?;
        self.world
            .set_trim(body, player.trim)
            .map_err(physics_error)?;
        // A roll never steps (#1640), as [`Self::settle_postures`] sets it.
        self.world
            .set_stepless(body, alive && combat.roll.rolling().is_some());
        self.players.insert(
            player.player_id,
            PlayerState {
                facing: player.facing,
                forward,
                strafe,
                jump_pending,
                rise,
                breath: player.breath,
                guard,
                landing: combat.landing,
                traversal: if alive {
                    combat.traversal
                } else {
                    crate::Traversal::Free
                },
                sitting: combat.sitting,
                roll: combat.roll,
                tail: combat.tail,
                footing: combat.footing,
                swimming: false,
                impulse: None,
                authored: None,
                holds: crate::action::authored::Holds::default(),
                combo: combat.combo,
                strike_recovery: combat.strike_recovery,
                swing: combat.swing,
                melee: combat.melee,
                fight: combat.fight,
                repairing: combat.repairing,
                last_sequence: player.last_sequence,
                spawn_slot: player.spawn_slot,
                copper: player.copper,
                inventory: player.inventory.into(),
                inventory_revision: player.inventory_revision,
                equipment: player.equipment.into(),
                level: combat.level,
                experience: combat.experience,
                health: combat.health,
                target: combat.target,
                swing_queued: combat.swing_queued,
                swing_aim: combat.swing_aim,
                swing_timer: combat.swing_timer,
                combat_timer: combat.combat_timer,
                environmental_damage_until: combat.environmental_damage_until,
                weapon_drawn: combat.weapon_drawn,
                calm_ticks: combat.calm_ticks,
                intents: combat.intents,
                intents_dropped: combat.intents_dropped,
                last_observed: combat.last_observed,
                events: combat.events,
                training: combat.training,
                class: combat.abilities.class,
                resource: ResourceClock {
                    value: combat.abilities.resource,
                    ticks: combat.abilities.resource_ticks,
                    delay: combat.abilities.mana_delay,
                },
                global_cooldown: combat.abilities.global_cooldown,
                global_cooldown_total: combat.abilities.global_cooldown_total,
                cooldowns: combat.abilities.cooldowns,
                cast: combat.abilities.cast,
                auras: combat.abilities.auras,
                reckoning: combat.abilities.reckoning,
                chat_ready_at: player.chat_ready_at,
                chat: player.chat,
                quests: player.quests.into(),
                waystones: player.waystones.into(),
                discoveries: player.discoveries.into(),
                mastery: player.mastery,
                practice: player.practice,
                caches: player.caches,
                rares: player.rares.into(),
                character: player.character,
                depths: player.depths.into(),
                appearance: player.appearance,
                reset_cooldown: player.reset_cooldown,
            },
        );
        Ok(())
    }

    /// The creatures fighting as foes (#1916), onto the restored creatures: only a living or
    /// fallen creature whose template names a foe under this zone's rules, in ID order, with a
    /// reachable state and no beast's attack of the earlier rules beside it.
    fn restore_foes(&mut self, foes: &[(CreatureId, crate::FoeState)]) -> Result<(), ZoneError> {
        if foes.windows(2).any(|pair| pair[0].0 >= pair[1].0) {
            return Err(ZoneError::new("snapshot foes are out of order"));
        }
        for &(id, state) in foes {
            let named = Self::creature_content(&self.content, id)
                .is_ok_and(|(_, template)| self.content.foe(template.id).is_some());
            let Some(creature) = self.creatures.get_mut(&id) else {
                return Err(ZoneError::new("snapshot foe names an absent creature"));
            };
            if !named
                || !state.is_valid()
                || state.is_quiet()
                || creature.attack.is_some()
                || (state.foe.act.is_some() && creature.cast.is_some())
            {
                return Err(ZoneError::new("snapshot foe state is inconsistent"));
            }
            creature.foe = state;
        }
        Ok(())
    }

    fn restore_creature(&mut self, mut record: CanonicalCreatureSnapshot) -> Result<(), ZoneError> {
        // A death takes a player off every threat table, but a blast that kills the player who
        // set it off still turns the creatures it reaches afterwards on them. Recovery lets go of
        // a fallen player, exactly as its death did, instead of refusing the checkpoint.
        record.threat.retain(|entry| match entry.entity {
            EntityRef::Player(id) => self.players.get(&id).is_none_or(PlayerState::is_alive),
            _ => true,
        });
        if record.generation == 0 {
            return Err(ZoneError::new("creature life identity must be nonzero"));
        }
        if record
            .claimed_at
            .is_some_and(|tick| tick > self.tick || record.tapped_by.is_none())
        {
            return Err(ZoneError::new("invalid PvE claim time"));
        }
        let content = Arc::clone(&self.content);
        let expected = content
            .creature_spawns()
            .get(self.creatures.len())
            .map(|spawn| spawn.id);
        if expected != Some(record.creature_id) {
            return Err(ZoneError::new(
                "snapshot creatures do not match the content spawns",
            ));
        }
        let (spawn, template) = Self::creature_content(&content, record.creature_id)?;
        self.validate_raid_member(&record)?;
        // Bodies and corpses stay inside the world limits and wander points
        // near their spawn (a raider's near its anchor, a pack wolf's near its range), so AI arithmetic stays in range.
        let home = record.raid.map_or(spawn.position, |member| member.anchor);
        let wanders_off = matches!(
            record.ai,
            CreatureAi::Idle { destination: Some(to), .. }
                if !is_wander_point(home, to, spawn.wander_radius)
                    && !crate::den::is_pack_wander_point(
                        &content, record.creature_id, to, spawn.wander_radius
                    )
                    && !crate::rare::is_roam_wander_point(
                        &content, record.creature_id, to, spawn.wander_radius
                    )
        );
        if !record
            .position
            .iter()
            .chain(&record.velocity)
            .all(|axis| axis.is_finite())
            || !whole_units(record.position)
                .into_iter()
                .all(within_content_range)
            || wanders_off
            || matches!(record.ai, CreatureAi::Rallying { point, .. }
                if !point.into_iter().all(within_content_range))
            || matches!(record.ai, CreatureAi::Trailing { ticks, .. }
                if ticks > crate::water::TRAIL_TICKS)
        {
            return Err(ZoneError::new(
                "creature position or wander destination is out of range",
            ));
        }
        if !(template.min_level..=template.max_level).contains(&record.level)
            || record.wary_ticks > crate::FLANK_WARY_TICKS
            || record.winded > crate::content::combat_tuning::winded().max_ticks()
            || record.health > scaled_max_health(&content, template, &record)
            || record.threat.len() > MAX_THREAT_ENTRIES
            || record
                .threat
                .windows(2)
                .any(|pair| pair[0].entity >= pair[1].entity)
            // A pending bite (#889) belongs to a living beast. The unit it began on may have died
            // or left since, off its threat table: the bite then runs out against nobody.
            || record.attack.is_some_and(|attack| {
                !attack.is_valid(template.family) || record.life != CreatureLife::Alive
            })
        {
            return Err(ZoneError::new("creature state is out of range"));
        }
        let at_rest = record.ai
            == CreatureAi::Idle {
                timer: 0,
                destination: None,
            }
            && record.threat.is_empty()
            && record.swing_timer == 0
            && record.attack.is_none()
            && record.combat_timer == 0
            && record.velocity == [0.0; 3]
            && record.health == 0;
        let life = match record.life {
            CreatureLife::Alive => {
                if record.health == 0 {
                    return Err(ZoneError::new("a living creature needs health"));
                }
                let movable = template.prop().is_some_and(crate::PropKind::movable);
                if template.prop().is_some()
                    && !movable
                    && (record.velocity != [0.0; 3] || record.position.map(f32::fract) != [0.0; 3])
                {
                    return Err(ZoneError::new("a standing prop is fixed in whole units"));
                }
                if movable {
                    self.place_movable_prop(record.creature_id, record.position);
                    if let Some(motion) = self.prop_motion.get_mut(&record.creature_id) {
                        motion.velocity = record.velocity;
                    }
                }
                self.world
                    .add_body(crate::creature::creature_body(
                        record.creature_id,
                        template,
                        record.facing,
                        record.position,
                        record.velocity,
                    ))
                    .map_err(physics_error)?;
                Life::Alive
            }
            CreatureLife::Corpse { died_at }
                if at_rest
                    && died_at <= self.tick
                    && record.position.map(|axis| axis.fract()) == [0.0; 3] =>
            {
                Life::Corpse {
                    died_at,
                    position: whole_units(record.position),
                }
            }
            CreatureLife::Despawned { died_at }
                if at_rest && died_at <= self.tick && record.position == [0.0; 3] =>
            {
                Life::Despawned { died_at }
            }
            CreatureLife::Corpse { .. } | CreatureLife::Despawned { .. } => {
                return Err(ZoneError::new("dead creature state is inconsistent"));
            }
        };
        if let Some(rewards) = record.loot {
            let valid_corpse = matches!(record.life, CreatureLife::Corpse { died_at }
                if self.tick < died_at.saturating_add(u64::from(crate::unit::CORPSE_TICKS)));
            let valid_rewards = content.loot_table(spawn.template).map_or(
                rewards.money == 0 && rewards.item.is_none(),
                |table| {
                    let [min, max] = table.money_range();
                    (min..=max).contains(&rewards.money)
                        && table
                            .outcomes()
                            .iter()
                            .any(|outcome| match (outcome, rewards.item) {
                                (crate::LootOutcome::Nothing { .. }, None) => true,
                                (crate::LootOutcome::Item { item, quantity, .. }, Some(stack)) => {
                                    crate::rolls_as(*item, stack.item())
                                        && (quantity[0]..=quantity[1]).contains(&stack.quantity())
                                }
                                _ => false,
                            })
                },
            );
            // A party member took the rest and left the tapper its quest item.
            let valid_rewards = valid_rewards
                || rewards.quest_item.is_some() && rewards.money == 0 && rewards.item.is_none();
            let valid_quest_item = rewards.quest_item.is_none_or(|stack| {
                stack.quantity() == 1
                    && crate::quest::drops_quest_item(&content, spawn.template, stack.item())
            });
            if !valid_corpse || record.tapped_by.is_none() || !valid_rewards || !valid_quest_item {
                return Err(ZoneError::new(
                    "corpse loot is inconsistent with life, owner or content",
                ));
            }
        }
        if !record.loot_party.is_empty()
            && (record.life == CreatureLife::Alive
                || record.tapped_by.is_none()
                || record.loot_party.len() >= crate::MAX_PARTY_MEMBERS
                || record.loot_party.windows(2).any(|pair| pair[0] >= pair[1])
                || record.loot_party.iter().any(|mate| {
                    !self.players.contains_key(mate) || Some(*mate) == record.tapped_by
                }))
        {
            return Err(ZoneError::new("corpse loot party is inconsistent"));
        }
        if !matches!(record.ai, CreatureAi::Engaged) && !record.threat.is_empty() {
            return Err(ZoneError::new("only engaged creatures have threat"));
        }
        if let Some(encounter) = &record.encounter {
            let ordered = |players: &[crate::PlayerId]| {
                players.len() <= crate::MAX_ENCOUNTER_PLAYERS
                    && players.windows(2).all(|pair| pair[0] < pair[1])
            };
            if content.boss(spawn.template).is_none()
                || record.life != CreatureLife::Alive
                || record.ai != CreatureAi::Engaged
                || encounter.participants.is_empty()
                || !ordered(&encounter.participants)
                || !ordered(&encounter.contributors)
            {
                return Err(ZoneError::new("only a fighting boss has an encounter"));
            }
        }
        validate_creature_abilities(
            &record.abilities,
            &content.creature_casts(record.creature_id, spawn.template),
            record.life == CreatureLife::Alive,
            record.ai == CreatureAi::Engaged,
        )?;
        self.creatures.insert(
            record.creature_id,
            CreatureState {
                generation: record.generation,
                rng: ZoneRng::from_state(record.rng_state),
                level: record.level,
                health: record.health,
                facing: record.facing,
                life,
                ai: record.ai,
                threat: record.threat,
                swing_timer: record.swing_timer,
                attack: record.attack,
                foe: crate::FoeState::REST,
                pursuit: crate::Pursuit::REST,
                combat_timer: record.combat_timer,
                wary_ticks: record.wary_ticks,
                winded: record.winded,
                tapped_by: record.tapped_by,
                claimed_at: record.claimed_at,
                environmental_damage_until: record.environmental_damage_until,
                loot: record.loot,
                loot_party: record.loot_party,
                ability_timer: record.abilities.ability_timer,
                cast: record.abilities.cast,
                auras: record.abilities.auras,
                encounter: record.encounter,
                raid: record.raid,
            },
        );
        Ok(())
    }

    /// Player selections and threat tables name units that exist; threat
    /// tables hold only living players.
    fn validate_references(&self) -> Result<(), ZoneError> {
        let exists = |entity: EntityRef| match entity {
            EntityRef::Player(player_id) => self.players.contains_key(&player_id),
            EntityRef::Creature(creature_id) => self.creatures.contains_key(&creature_id),
            EntityRef::Npc(npc_id) => self.content.npc(npc_id).is_some(),
            EntityRef::Minion(minion_id) => self.minions.contains_key(&minion_id),
        };
        let unit_refs_exist = |cast: Option<CastState>, auras: &[Aura]| {
            cast.and_then(|cast| cast.target).is_none_or(exists)
                && auras.iter().all(|aura| exists(aura.caster))
        };
        if self.players.iter().any(|(&attacker, player)| {
            player.combo.is_some_and(|combo| match combo.target {
                EntityRef::Creature(id) => !self.creatures.contains_key(&id),
                EntityRef::Player(victim) => !self.players_are_hostile(attacker, victim),
                EntityRef::Npc(_) | EntityRef::Minion(_) => true,
            })
        }) {
            return Err(ZoneError::new("a combo follows up on an ineligible unit"));
        }
        // Players cast at creatures or explicitly eligible arena opponents; creatures at players.
        let player_targets = self
            .players
            .iter()
            .filter_map(|(&id, player)| Some((id, player.cast?.target?)));
        let creature_targets = self
            .creatures
            .values()
            .filter_map(|creature| creature.cast?.target);
        if player_targets
            .into_iter()
            .any(|(attacker, target)| match target {
                EntityRef::Creature(_) => false,
                EntityRef::Player(victim) => !self.players_are_hostile(attacker, victim),
                EntityRef::Npc(_) | EntityRef::Minion(_) => true,
            })
            || creature_targets
                .clone()
                .any(|target| !matches!(target, EntityRef::Player(_)))
        {
            return Err(ZoneError::new("a cast names a target of the wrong kind"));
        }
        // A player's death removes every creature cast aimed at them.
        if creature_targets.into_iter().any(|target| {
            let EntityRef::Player(player_id) = target else {
                return false;
            };
            self.players
                .get(&player_id)
                .is_some_and(|player| !player.is_alive())
        }) {
            return Err(ZoneError::new("a creature casts at a dead player"));
        }
        for player in self.players.values() {
            if player.target.is_some_and(|target| !exists(target)) {
                return Err(ZoneError::new("player target does not exist"));
            }
            if !unit_refs_exist(player.cast, &player.auras) {
                return Err(ZoneError::new(
                    "a cast target or aura caster does not exist",
                ));
            }
        }
        for creature in self.creatures.values() {
            if !unit_refs_exist(creature.cast, &creature.auras) {
                return Err(ZoneError::new(
                    "a cast target or aura caster does not exist",
                ));
            }
        }
        // Every aura is reachable: a living player cast it with a learned
        // ability, on itself for self-centred auras and on a creature otherwise.
        let reachable = |unit: EntityRef, aura: &Aura| {
            // A corpse mark (#935) names the corpse a living Necromancer who knows Raise Dead
            // may spend.
            if aura.kind() == Some(AuraKind::Corpse) {
                return matches!(aura.caster, EntityRef::Creature(id)
                    if self.creatures.get(&id).is_some_and(|corpse| matches!(corpse.life, Life::Corpse { .. })))
                    && matches!(unit, EntityRef::Player(id) if self.players.get(&id).is_some_and(|player| {
                        player.is_alive() && player.class.is_some_and(|choice| {
                            learned(choice.class, player.level, aura.ability).is_some() || self.content.fight_rules().is_some_and(|rules| rules.permits_aura(choice.class, aura.ability))
                        })
                    }));
            }
            let EntityRef::Player(caster_id) = aura.caster else {
                return false;
            };
            // A status (#1771) came from a learned ability whose combo applies it.
            let learned = self.players.get(&caster_id).is_some_and(|caster| {
                caster.is_alive()
                    && caster.class.is_some_and(|choice| {
                        learned(choice.class, caster.level, aura.ability).is_some()
                            || crate::ability::applied_by(choice.class, caster.level, aura.ability)
                            || self
                                .content
                                .fight_rules()
                                .is_some_and(|rules| rules.permits_aura(choice.class, aura.ability))
                    })
            });
            let ability = ability_by_id(aura.ability);
            let on_caster = ability.is_some_and(|ability| ability.aura_on_caster());
            let friendly = ability.is_some_and(|ability| ability.is_friendly());
            learned
                && if friendly {
                    // A Cleric's heal or shield (#303) rests on the caster or a friendly player.
                    unit == aura.caster
                        || matches!(unit, EntityRef::Player(friend) if !self.players_are_hostile(caster_id, friend))
                } else if on_caster {
                    unit == aura.caster
                } else {
                    matches!(unit, EntityRef::Creature(_))
                        || matches!(unit, EntityRef::Player(victim) if self.players_are_hostile(caster_id, victim))
                }
        };
        let units = self
            .players
            .iter()
            .map(|(&id, player)| (EntityRef::Player(id), &player.auras))
            .chain(
                self.creatures
                    .iter()
                    .map(|(&id, creature)| (EntityRef::Creature(id), &creature.auras)),
            );
        for (unit, auras) in units {
            if !auras.iter().all(|aura| reachable(unit, aura)) {
                return Err(ZoneError::new(
                    "an aura's caster or recipient is unreachable",
                ));
            }
        }
        for creature in self.creatures.values() {
            if creature
                .tapped_by
                .is_some_and(|player| !self.players.contains_key(&player))
            {
                return Err(ZoneError::new("creature tap names an absent player"));
            }
            for entry in &creature.threat {
                // Minions (#295) exist only while their summoner lives.
                if let EntityRef::Minion(minion) = entry.entity
                    && self.minions.contains_key(&minion)
                {
                    continue;
                }
                let EntityRef::Player(player_id) = entry.entity else {
                    return Err(ZoneError::new(
                        "only players and minions can be on a threat table",
                    ));
                };
                if !self
                    .players
                    .get(&player_id)
                    .is_some_and(PlayerState::is_alive)
                {
                    return Err(ZoneError::new("threat table names an absent player"));
                }
            }
        }
        Ok(())
    }
}

/// Auras on a recovered unit: bounded, from catalog abilities that apply an
/// aura, with time left within the duration and the amount their kind fixes.
fn validate_auras(auras: &[Aura]) -> Result<(), ZoneError> {
    if auras.len() > MAX_AURAS {
        return Err(ZoneError::new("unit has too many auras"));
    }
    for (index, aura) in auras.iter().enumerate() {
        let Some(spec) = aura.spec() else {
            return Err(ZoneError::new("aura names an ability without an aura"));
        };
        // Fixed amounts must match; variable ones lie in 1..= the largest
        // amount any player level reaches (an absorb only shrinks).
        let top = crate::progression::MAX_PLAYER_LEVEL;
        let valid_amount = match ability_by_id(aura.ability).map(|ability| ability.effect) {
            Some(
                crate::AbilityEffect::Snare { percent, .. }
                | crate::AbilityEffect::Cone { percent, .. }
                | crate::AbilityEffect::Haste { percent, .. }
                | crate::AbilityEffect::Shapeshift { speed: percent, .. }
                | crate::AbilityEffect::Status { percent, .. },
            ) => aura.amount == percent,
            Some(
                crate::AbilityEffect::DamageOverTime {
                    base, per_level, ..
                }
                | crate::AbilityEffect::Splash {
                    base, per_level, ..
                }
                | crate::AbilityEffect::Absorb {
                    base, per_level, ..
                },
            ) => (1..=crate::ability::scaled(base, per_level, top)).contains(&aura.amount),
            Some(crate::AbilityEffect::HealOverTime { percent, .. }) => {
                let most_health = player_max_health(top)
                    + u32::from(crate::max_equipped_stamina()) * crate::HEALTH_PER_STAMINA;
                let most = crate::unit::percent_of(most_health, u32::from(percent));
                aura.amount > 0 && u32::from(aura.amount) <= most
            }
            _ => {
                matches!(
                    spec.kind,
                    AuraKind::Root | AuraKind::Stun | AuraKind::Corpse
                ) && aura.amount == 0
            }
        };
        if aura.remaining == 0 || aura.remaining > spec.duration || !valid_amount {
            return Err(ZoneError::new("aura state is out of range"));
        }
        if auras[..index]
            .iter()
            .any(|other| other.ability == aura.ability && other.caster == aura.caster)
        {
            return Err(ZoneError::new("a caster's aura of one ability is unique"));
        }
    }
    Ok(())
}

/// A recovered cast: `ability` casts or channels, the elapsed time stays
/// below its cast time, a hostile ability has a target (unless it aims freely, #289) and only a
/// channel keeps a target point.
fn validate_cast(cast: CastState) -> Result<(), ZoneError> {
    let valid = ability_by_id(cast.ability).is_some_and(|ability| {
        cast.elapsed < ability.cast.ticks()
            && cast.point.is_some() == ability.cast.is_channel()
            && (cast.target.is_some() == ability.needs_target()
                || (cast.target.is_none() && ability.aims_freely()))
            && cast
                .point
                .is_none_or(|point| point.into_iter().all(within_content_range))
    });
    if valid {
        Ok(())
    } else {
        Err(ZoneError::new("cast state is out of range"))
    }
}

pub(crate) fn validate_player_abilities(
    abilities: &CanonicalPlayerAbilities,
    level: u8,
    alive: bool,
    rules: Option<&crate::FightRules>,
) -> Result<(), ZoneError> {
    let Some(ClassChoice { class, .. }) = abilities.class else {
        if *abilities != CanonicalPlayerAbilities::default() {
            return Err(ZoneError::new(
                "a player without a class has no ability state",
            ));
        }
        return Ok(());
    };
    let clock = ResourceClock {
        value: abilities.resource,
        ticks: abilities.resource_ticks,
        delay: abilities.mana_delay,
    };
    let cooldowns_valid = abilities.cooldowns.len() <= MAX_COOLDOWNS
        && abilities
            .cooldowns
            .windows(2)
            .all(|pair| pair[0].ability < pair[1].ability)
        && abilities.cooldowns.iter().all(|cooldown: &Cooldown| {
            cooldown.remaining > 0
                && (rules.is_some_and(|rules| rules.permits_cooldown(class, cooldown))
                    || learned(class, level, cooldown.ability)
                        .is_some_and(|ability| cooldown.remaining <= ability.cooldown))
        });
    if !clock.is_valid(class.resource(), level)
        || abilities.global_cooldown > abilities.global_cooldown_total
        || abilities.global_cooldown_total > GLOBAL_COOLDOWN_TICKS
        || !cooldowns_valid
    {
        return Err(ZoneError::new("player ability state is out of range"));
    }
    if let Some(cast) = abilities.cast {
        if learned(class, level, cast.ability).is_none() {
            return Err(ZoneError::new("cast state is out of range"));
        }
        validate_cast(cast)?;
    }
    validate_auras(&abilities.auras)?;
    let (_, cap) = crate::reckoning::reckoning_rule();
    let pools = &abilities.reckoning;
    if pools.len() > crate::MAX_RECKONING_POOLS
        || (!pools.is_empty() && (class != crate::PlayerClass::Cleric || !alive))
        || pools
            .windows(2)
            .any(|pair| pair[0].creature >= pair[1].creature)
        || pools
            .iter()
            .any(|harm| harm.amount == 0 || harm.amount > cap)
    {
        return Err(ZoneError::new("player reckoning pools are out of range"));
    }
    if !alive && (abilities.cast.is_some() || !abilities.auras.is_empty()) {
        return Err(ZoneError::new("the dead neither cast nor keep auras"));
    }
    // Death drains rage and faith and their decay clock.
    if !alive
        && class.resource().is_built()
        && (abilities.resource != 0 || abilities.resource_ticks != 0)
    {
        return Err(ZoneError::new("a dead player has no rage or faith"));
    }
    Ok(())
}

/// The record's maximum health under its boss attempt, if any (#276).
fn scaled_max_health(
    content: &crate::ZoneContent,
    template: &crate::CreatureTemplate,
    record: &CanonicalCreatureSnapshot,
) -> u32 {
    let base = template.max_health(record.level);
    match (content.boss(template.id), &record.encounter) {
        (Some(rules), Some(encounter)) => encounter.scale_health(rules, base),
        _ => base,
    }
}

fn validate_creature_abilities(
    abilities: &CanonicalCreatureAbilities,
    allowed: &[AbilityId],
    alive: bool,
    engaged: bool,
) -> Result<(), ZoneError> {
    if !alive && *abilities != CanonicalCreatureAbilities::default() {
        return Err(ZoneError::new("dead creature state is inconsistent"));
    }
    let timer_limit = allowed
        .iter()
        .filter_map(|id| ability_by_id(*id))
        .map(|ability| {
            (ability.cooldown + CREATURE_ABILITY_JITTER_TICKS)
                .max(crate::casting::SHIELD_BASH_LOCKOUT_TICKS)
        })
        .max()
        .unwrap_or(0);
    if abilities.ability_timer > timer_limit {
        return Err(ZoneError::new("creature ability timer is out of range"));
    }
    if let Some(cast) = abilities.cast {
        if !allowed.contains(&cast.ability) || !engaged {
            return Err(ZoneError::new("cast state is out of range"));
        }
        validate_cast(cast)?;
    }
    validate_auras(&abilities.auras)
}

/// An `f32` position rounded to whole units; the caller has checked it is finite.
#[allow(clippy::cast_possible_truncation)]
fn whole_units(position: [f32; 3]) -> [i32; 3] {
    position.map(|axis| axis.round() as i32)
}
