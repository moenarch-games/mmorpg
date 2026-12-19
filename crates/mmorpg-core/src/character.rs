//! The durable character record (#30): the player facts that outlive a
//! session and a zone, captured from and admitted into a zone simulation.
//!
//! A zone keys live players by session [`PlayerId`]; a [`CharacterId`] names
//! the durable character independently of any session, process or zone. The
//! record holds only durable facts. Session and tick-local state (held
//! movement, queued intents, events, chat, target, casts, auras, guard and the
//! zone-local inventory revision) is not part of it and starts fresh on
//! admission. Health, the class resource and running cooldowns are kept, so
//! leaving and re-entering neither heals nor resets anything.
//!
//! Capture and admission are pure and deterministic: admitting a captured
//! record and capturing it again yields the same record. Who may hold a
//! character live is decided by the character store's lease, not here.

use std::fmt;

use crate::physics::{RigidBody, Vec3i};

use crate::entity::body_id;
use crate::snapshot::{CanonicalPlayerAbilities, validate_player_abilities};
use crate::zone::{PLAYER_HALF_EXTENTS, PlayerState, vector, within_world_limits};
use crate::{
    ClassChoice, Cooldown, EntityRef, Equipment, Inventory, MAX_PLAYERS_PER_ZONE, PlayerId,
    QuestLog, ZoneError, ZoneId, ZoneSimulation,
};

/// Identity of the [`CharacterRecord`] schema: a random token (ADR 0006), replaced with a
/// fresh one on every change to the record's fields or their meaning. The decoder
/// (`mmorpg_protocol::decode_character_record`) also reads each earlier schema it lists,
/// filling the fields that schema lacked with their starting values; a record of any other
/// schema is rejected rather than reinterpreted.
pub const CHARACTER_RECORD_SCHEMA_VERSION: u16 = 0x3025;

/// Longest [`CharacterId`] in bytes.
pub const MAX_CHARACTER_ID_BYTES: usize = 64;

/// Stable identity of a durable character: 1–64 bytes of lowercase ASCII
/// letters, digits and `-`, starting with a letter or digit. It is safe as a
/// file name and a storage key, and never derived from a session.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct CharacterId(String);

impl CharacterId {
    pub fn new(value: impl Into<String>) -> Result<Self, ZoneError> {
        let value = value.into();
        let valid = !value.is_empty()
            && value.len() <= MAX_CHARACTER_ID_BYTES
            && value
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
            && !value.starts_with('-');
        if valid {
            Ok(Self(value))
        } else {
            Err(ZoneError::new("character ID is invalid"))
        }
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for CharacterId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// Where a character was when its record was captured: the zone and the
/// body centre and facing in that zone's coordinates.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CharacterLocation {
    pub zone_id: ZoneId,
    pub position: [i32; 3],
    pub facing: u16,
}

/// The durable facts of one character.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CharacterRecord {
    pub character_id: CharacterId,
    /// Class and sex: chosen once, at creation.
    pub class: ClassChoice,
    pub level: u8,
    pub experience: u32,
    pub copper: u32,
    pub inventory: Inventory,
    pub equipment: Equipment,
    pub quests: QuestLog,
    /// Waystones unlocked by exploration (#145).
    pub waystones: crate::WaystoneSet,
    /// Named areas discovered (#916), each rewarded once.
    pub discoveries: std::collections::BTreeSet<crate::AreaId>,
    /// Discovery caches opened (#913), each rewarded once.
    pub caches: std::collections::BTreeSet<u32>,
    /// Rare enemies recorded in the journal (#1388), each once.
    pub rares: std::collections::BTreeSet<u32>,
    /// Weapon-family mastery (#915).
    pub mastery: crate::WeaponMastery,
    /// The Redbrand Depths' durable facts about this character (#404 part 3).
    pub depths: DepthsRecord,
    /// Zero means dead (a corpse or a released spirit).
    pub health: u32,
    pub resource: u16,
    pub resource_ticks: u16,
    pub mana_delay: u16,
    pub global_cooldown: u16,
    /// Running cooldowns in ability order.
    pub cooldowns: Vec<Cooldown>,
    /// Ticks until Reset Character may be used again (#1588): a logout or a handoff keeps it
    /// running where it stood.
    pub reset_cooldown: u16,
    pub location: CharacterLocation,
    /// Cosmetic appearance (#1371): physique morphs, hair and face; records saved before a
    /// part of it load that part at its default.
    pub appearance: crate::Appearance,
}

/// The durable receipts a character holds for its Redbrand Depths runs (#404 part 3), written in
/// the same step as the reward they guard so that recovery cannot grant one twice.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct DepthsRecord {
    /// Evidence that this character beat Captain Thorn: the deferred story credit (5.1.37).
    pub thorn_defeated: bool,
    /// The run the receipts below belong to; 0 before a first boss reward. Only a character's
    /// newest run matters: a character is on one live run at a time.
    pub receipt_run: u64,
    /// Whether this run's boss experience and victory evidence were given.
    pub credited: bool,
    /// The drops of this run already received, one bit per drop index.
    pub drops: u8,
}

impl DepthsRecord {
    pub(crate) fn has_drop(&self, run: u64, bit: u8) -> bool {
        self.receipt_run == run && self.drops & bit != 0
    }

    pub(crate) fn record_drop(&mut self, run: u64, bit: u8) {
        self.move_to(run);
        self.drops |= bit;
    }

    pub(crate) fn credited(&self, run: u64) -> bool {
        self.receipt_run == run && self.credited
    }

    pub(crate) fn record_credit(&mut self, run: u64) {
        self.move_to(run);
        self.credited = true;
        self.thorn_defeated = true;
    }

    fn move_to(&mut self, run: u64) {
        if self.receipt_run != run {
            self.receipt_run = run;
            self.credited = false;
            self.drops = 0;
        }
    }
}

fn require_durable_characters(content: &crate::ZoneContent) -> Result<(), ZoneError> {
    if content.character_persistence() == crate::CharacterPersistence::Ephemeral {
        return Err(ZoneError::new(
            "ephemeral zones cannot import or capture durable character records",
        ));
    }
    Ok(())
}

/// One player's durable facts as a live zone or a canonical snapshot holds them (#1449): the one
/// mapping [`ZoneSimulation::capture_character`] and [`CanonicalZoneSnapshot::capture_character`]
/// both build a record through, so the two cannot drift. A new record field fails to compile
/// here until both sides supply it.
///
/// [`CanonicalZoneSnapshot::capture_character`]: crate::CanonicalZoneSnapshot::capture_character
struct DurableFacts<'a> {
    training: Option<&'a crate::training::Session>,
    class: Option<ClassChoice>,
    level: u8,
    experience: u32,
    copper: u32,
    inventory: &'a Inventory,
    equipment: &'a Equipment,
    quests: &'a QuestLog,
    waystones: &'a crate::WaystoneSet,
    discoveries: &'a std::collections::BTreeSet<crate::AreaId>,
    caches: &'a std::collections::BTreeSet<u32>,
    rares: &'a std::collections::BTreeSet<u32>,
    mastery: crate::WeaponMastery,
    depths: DepthsRecord,
    health: u32,
    resource: u16,
    resource_ticks: u16,
    mana_delay: u16,
    global_cooldown: u16,
    cooldowns: &'a [Cooldown],
    reset_cooldown: u16,
    /// The body centre in whole units, as gameplay sees it.
    position: Vec3i,
    facing: u16,
    appearance: crate::Appearance,
}

impl DurableFacts<'_> {
    fn record(
        self,
        zone_id: ZoneId,
        character_id: CharacterId,
    ) -> Result<CharacterRecord, ZoneError> {
        let class = self
            .class
            .ok_or_else(|| ZoneError::new("a character record needs a chosen class"))?;
        Ok(CharacterRecord {
            character_id,
            class,
            level: self.level,
            experience: self.experience,
            copper: self.copper,
            inventory: self.inventory.clone(),
            equipment: *self.equipment,
            quests: self.quests.clone(),
            waystones: self.waystones.clone(),
            discoveries: self.discoveries.clone(),
            caches: self.caches.clone(),
            rares: self.rares.clone(),
            mastery: self.mastery,
            depths: self.depths,
            health: self.health,
            resource: self.training.map_or(self.resource, |r| r.resource.value),
            resource_ticks: self
                .training
                .map_or(self.resource_ticks, |r| r.resource.ticks),
            mana_delay: self.training.map_or(self.mana_delay, |r| r.resource.delay),
            global_cooldown: self
                .training
                .map_or(self.global_cooldown, |r| r.global_cooldown),
            cooldowns: self
                .training
                .map_or(self.cooldowns, |r| r.cooldowns.as_slice())
                .to_vec(),
            reset_cooldown: self.reset_cooldown,
            location: CharacterLocation {
                zone_id,
                position: [self.position.x, self.position.y, self.position.z],
                facing: self.facing,
            },
            appearance: self.appearance,
        })
    }
}

impl crate::CanonicalZoneSnapshot {
    /// The durable record of `player_id` read straight from this snapshot (#1449): exactly what
    /// [`ZoneSimulation::capture_character`] gives on the zone this snapshot restores to, without
    /// restoring it. `content` is the zone's own. The snapshot is trusted as a host's own tick
    /// boundary: this validates only what capture needs, never the whole zone.
    pub fn capture_character(
        &self,
        content: &crate::ZoneContent,
        player_id: PlayerId,
        character_id: CharacterId,
    ) -> Result<CharacterRecord, ZoneError> {
        require_durable_characters(content)?;
        let player = self
            .players
            .binary_search_by_key(&player_id, |player| player.player_id)
            .ok()
            .and_then(|index| self.players.get(index))
            .ok_or_else(|| ZoneError::new("unknown player"))?;
        let combat = &player.combat;
        let abilities = &combat.abilities;
        DurableFacts {
            training: combat.training.as_deref(),
            class: abilities.class,
            level: combat.level,
            experience: combat.experience,
            copper: player.copper,
            inventory: &player.inventory,
            equipment: &player.equipment,
            quests: &player.quests,
            waystones: &player.waystones,
            discoveries: &player.discoveries,
            caches: &player.caches,
            rares: &player.rares,
            mastery: player.mastery,
            depths: player.depths,
            // Restore caps a pre-#1370 snapshot's health at the fixed maximum.
            health: crate::snapshot::restored_health(
                combat.level,
                &player.equipment,
                combat.health,
            ),
            resource: abilities.resource,
            resource_ticks: abilities.resource_ticks,
            mana_delay: abilities.mana_delay,
            global_cooldown: abilities.global_cooldown,
            cooldowns: &abilities.cooldowns,
            reset_cooldown: player.reset_cooldown,
            position: crate::physics::round_units(player.position),
            facing: player.facing,
            appearance: player.appearance,
        }
        .record(self.zone_id, character_id)
    }
}

impl CharacterRecord {
    /// The first record of a never-stored character `id` of `class` in zone `zone_id` with
    /// `content` (#1275): built in a throwaway zone, so no hosting world's state or RNG moves.
    /// Every host that creates characters starts them here.
    pub fn fresh(
        zone_id: ZoneId,
        content: std::sync::Arc<crate::ZoneContent>,
        class: ClassChoice,
        id: CharacterId,
    ) -> Result<Self, ZoneError> {
        let mut scratch = ZoneSimulation::with_content(zone_id, content)?;
        scratch.create_character(1, class)?;
        scratch.capture_character(1, id)
    }
}

impl ZoneSimulation {
    /// The durable record of an admitted player who has chosen a class.
    pub fn capture_character(
        &self,
        player_id: PlayerId,
        character_id: CharacterId,
    ) -> Result<CharacterRecord, ZoneError> {
        require_durable_characters(&self.content)?;
        let player = self
            .players
            .get(&player_id)
            .ok_or_else(|| ZoneError::new("unknown player"))?;
        DurableFacts {
            training: player.training.as_deref(),
            class: player.class,
            level: player.level,
            experience: player.experience,
            copper: player.copper,
            inventory: &player.inventory,
            equipment: &player.equipment,
            quests: &player.quests,
            waystones: &player.waystones,
            discoveries: &player.discoveries,
            caches: &player.caches,
            rares: &player.rares,
            mastery: player.mastery,
            depths: *player.depths,
            health: player.health,
            resource: player.resource.value,
            resource_ticks: player.resource.ticks,
            mana_delay: player.resource.delay,
            global_cooldown: player.global_cooldown,
            cooldowns: &player.cooldowns,
            reset_cooldown: player.reset_cooldown,
            position: self.player_position(player_id)?,
            facing: player.facing,
            appearance: player.appearance,
        }
        .record(self.zone_id, character_id)
    }

    /// Admits `player_id` as a newly created character of `class`: a fresh
    /// player at a spawn slot that has already made its one class choice, so
    /// it can be captured at once.
    pub fn create_character(
        &mut self,
        player_id: PlayerId,
        class: ClassChoice,
    ) -> Result<(), ZoneError> {
        self.require_durable_characters()?;
        self.add_player(player_id)?;
        if self
            .choose_class(player_id, class.class.code(), class.sex.code())
            .is_some()
        {
            self.remove_player(player_id);
            return Err(ZoneError::new("the zone content offers no classes"));
        }
        Ok(())
    }

    /// Admits `player_id` as the character `record` describes. A record
    /// captured in this zone resumes at its position; one from another zone
    /// enters at a free spawn slot. The record is validated against this
    /// zone's content first, and a refused record changes nothing.
    pub fn admit_character(
        &mut self,
        player_id: PlayerId,
        record: &CharacterRecord,
    ) -> Result<(), ZoneError> {
        self.require_durable_characters()?;
        if self.players.contains_key(&player_id) {
            return Err(ZoneError::new("player already exists in zone"));
        }
        if self.players.len() >= MAX_PLAYERS_PER_ZONE {
            return Err(ZoneError::new("zone player capacity reached"));
        }
        self.validate_character(record)?;
        let spawn_slot = self
            .available_spawn_slot()
            .ok_or_else(|| ZoneError::new("zone spawn capacity reached"))?;
        let returning = self.depths_entrance_for(record);
        let position = if record.location.zone_id == self.zone_id {
            vector(record.location.position)
        } else if let Some(entrance) = returning {
            vector(entrance.0)
        } else {
            self.spawn_position(spawn_slot)?
        };
        let entity = EntityRef::Player(player_id);
        self.world
            .add_body(RigidBody::dynamic(
                body_id(entity),
                position,
                Vec3i::ZERO,
                PLAYER_HALF_EXTENTS,
            ))
            .map_err(crate::zone::physics_error)?;
        self.interest.insert(entity, position.x, position.z);
        self.interest_work.bucket_inserts += 1;
        let mut state = PlayerState::new(spawn_slot);
        state.facing = if record.location.zone_id == self.zone_id {
            record.location.facing
        } else {
            returning.map_or(0, |entrance| entrance.1)
        };
        state.class = Some(record.class);
        state.level = record.level;
        state.experience = record.experience;
        state.copper = record.copper;
        state.inventory = record.inventory.clone().into();
        state.equipment = record.equipment.into();
        state.quests = crate::quest::fit_log(&self.content, &record.quests).into();
        state.waystones = record.waystones.clone().into();
        state.discoveries = record.discoveries.clone().into();
        state.caches = record.caches.clone();
        state.rares = record.rares.clone().into();
        state.mastery = record.mastery;
        state.depths = record.depths.into();
        // The explicit migration to cosmetic-only appearance (#1370): retired physique values
        // neutral, and legacy health capped at the fixed maximum, never raised.
        state.appearance = record.appearance.cosmetic();
        state.character = Some(record.character_id.clone());
        state.health = record.health.min(crate::equipment::max_health(
            record.level,
            &record.equipment,
        ));
        state.resource.value = record.resource;
        state.resource.ticks = record.resource_ticks;
        state.resource.delay = record.mana_delay;
        state.global_cooldown = record.global_cooldown;
        state.global_cooldown_total = record.global_cooldown;
        state.cooldowns = record.cooldowns.clone();
        state.reset_cooldown = record.reset_cooldown;
        self.players.insert(player_id, state);
        Ok(())
    }

    /// Validates a record a transfer brings into this zone, as admission would.
    pub(crate) fn validate_transfer_record(
        &self,
        record: &CharacterRecord,
    ) -> Result<(), ZoneError> {
        self.require_durable_characters()?;
        self.validate_character(record)
    }

    fn require_durable_characters(&self) -> Result<(), ZoneError> {
        require_durable_characters(&self.content)
    }

    fn validate_character(&self, record: &CharacterRecord) -> Result<(), ZoneError> {
        if !self.content.binds_abilities() {
            return Err(ZoneError::new(
                "a class player needs content that binds the ability catalog",
            ));
        }
        // A record saved before #1370 may hold up to the retired physique's +2 %: admission caps
        // it at the fixed maximum.
        let max_health = crate::equipment::max_health(record.level, &record.equipment);
        if !crate::progression::valid_progression(record.level, record.experience)
            || record.health > crate::physique::legacy_health_ceiling(max_health)
        {
            return Err(ZoneError::new("character unit state is out of range"));
        }
        if record.reset_cooldown > crate::RESET_CHARACTER_COOLDOWN_TICKS {
            return Err(ZoneError::new("character reset cooldown is out of range"));
        }
        if !record.mastery.is_valid() {
            return Err(ZoneError::new("character weapon mastery is out of range"));
        }
        crate::quest::validate_log(
            &self.content,
            &crate::quest::fit_log(&self.content, &record.quests),
        )?;
        let alive = record.health > 0;
        validate_player_abilities(
            &CanonicalPlayerAbilities {
                class: Some(record.class),
                resource: record.resource,
                resource_ticks: record.resource_ticks,
                mana_delay: record.mana_delay,
                global_cooldown: record.global_cooldown,
                // The record keeps only what remains, and admission resumes it as the whole
                // length (#985); without it a record saved mid-cooldown never enters again.
                global_cooldown_total: record.global_cooldown,
                cooldowns: record.cooldowns.clone(),
                ..CanonicalPlayerAbilities::default()
            },
            record.level,
            alive,
            self.content.fight_rules(),
        )?;
        if record.location.zone_id == self.zone_id
            && !within_world_limits(vector(record.location.position))
        {
            return Err(ZoneError::new("character position is out of range"));
        }
        Ok(())
    }
}
