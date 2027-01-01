//! The local single-player zone host behind the wasm-bindgen surface.
//!
//! It owns one `ZoneSimulation`, of the zone the world was asked to start in (#2117: Greyhaven
//! unless a caller names another [`TerrainZone`]), built from the same content as
//! `mmorpg-zone-host` and plays the session role that `game-server`'s
//! `MatchRuntime` plays for network hosts: it allocates player IDs, drops
//! stale command sequences, and publishes only encoded player-scoped
//! projections. Gameplay rules stay in `mmorpg-core`; encoding stays in
//! `mmorpg-protocol`.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::Arc;

use crate::action_lab::LabSetup;
use crate::sandbox::{self as sandbox_fight, Behaviour, Fight};
use crate::sandbox_recording::{Ending, Recorder, Recording};
use crate::scenario::Scenario;
use mmorpg_characters::{CharacterLease, CharacterStore, EntryBackend, LeaseHolder, StoreError};
use mmorpg_control_plane::instance::{
    InstanceDirectory, SlotReport, ThresholdAnswer, ThresholdHolds, entry_candidates,
};
use mmorpg_core::{
    Appearance, CharacterId, CharacterLocation, ClassChoice, EphemeralCharacterBuild, Physique,
    PlayerId, TransferId, ZoneContent, ZoneError, ZoneId, ZoneSimulation,
};
use mmorpg_greyhaven::greyhaven_vale;
use mmorpg_greyhaven::redbrand_depths::{self, is_depths_zone};
use mmorpg_greyhaven::sandbox::{self as sandbox_zone, SandboxMove};
use mmorpg_greyhaven::terrain_zone::TerrainZone;
use mmorpg_protocol::{
    ProtocolError, SheetRevisions, decode_boss_outcome, decode_observed_command,
    decode_upgradable_canonical_snapshot, encode_boss_outcome, encode_canonical_snapshot,
    encode_command, pack_snapshot_acknowledged,
};

/// The zone the local host simulates by default, and the zone every review scenario runs in. It
/// is also the one lease holder a page is, whatever zone its world starts in: a character's lease
/// passes from page to page by its epoch alone. It matches `mmorpg-zone-host`'s default
/// `MMORPG_ZONE_IDS=1`, so local and network projections carry the same zone ID.
pub const LOCAL_ZONE_ID: ZoneId = ZoneId::new(1);

/// The zone a Battle Royale arena projection carries, hosted or practised locally.
pub const ARENA_ZONE_ID: ZoneId = ZoneId::new(100);

/// The content every host loads for [`LOCAL_ZONE_ID`]; `mmorpg-game-server`'s
/// `build_zone_matches` installs the same content (checked by tests).
#[must_use]
pub fn hosted_content() -> Arc<ZoneContent> {
    greyhaven_vale::content()
}

pub use greyhaven_vale::base_seed::{
    encode as hosted_content_seed, install as seed_hosted_content,
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum LocalZoneError {
    /// The player never joined or has left.
    UnknownPlayer(PlayerId),
    /// Sequence 0 is never valid.
    InvalidSequence,
    /// The command bytes are malformed.
    Command(ProtocolError),
    /// The zone refused the operation, e.g. at capacity or on tick overflow.
    Zone(ZoneError),
    /// Player IDs are never reused, and all have been issued.
    PlayerIdsExhausted,
    /// The character store refused or failed; see [`StoreError`].
    Store(StoreError),
    /// The player does not hold a character lease.
    NoCharacter(PlayerId),
}

impl fmt::Display for LocalZoneError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownPlayer(player_id) => {
                write!(formatter, "player {player_id} is not in the local zone")
            }
            Self::InvalidSequence => formatter.write_str("command sequence 0 is invalid"),
            Self::Command(error) => write!(formatter, "malformed command: {error}"),
            Self::Zone(error) => write!(formatter, "zone error: {error}"),
            Self::PlayerIdsExhausted => formatter.write_str("local player IDs are exhausted"),
            Self::Store(error) => error.fmt(formatter),
            Self::NoCharacter(player_id) => {
                write!(formatter, "player {player_id} plays no stored character")
            }
        }
    }
}

impl std::error::Error for LocalZoneError {}

/// What happened to a well-formed command.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SubmitOutcome {
    Applied,
    /// A sequence at or below the last applied one changes nothing, like
    /// `game_server::CommandOutcome::IgnoredStale`.
    IgnoredStale,
}

/// Host time for this host's run directory. It never sweeps: a run lives as long as this host,
/// so retention has no clock here.
const LOCAL_RUN_CLOCK_MS: u64 = 0;

/// The health the boss review brings a standing Thorn down to.
const REVIEW_BOSS_HEALTH: u32 = 60;

/// A sandbox recording that could not be kept (#1784): its canonical snapshot failed.
fn recording_error(error: String) -> LocalZoneError {
    LocalZoneError::Zone(ZoneError::new(error))
}

/// This host's run directory: the one depths slot this host plays.
fn local_directory() -> InstanceDirectory {
    let mut directory = InstanceDirectory::new();
    directory.bind_slots([ZoneId::new(redbrand_depths::ZONE_IDS.start)]);
    directory
}

/// The review scenarios' changes to a depths run (#404), applied only through named entry
/// points: the directory's progress report and the zone's review-only boss health.
#[derive(Clone, Debug, Default)]
struct DepthsReview {
    /// Chambers every run starts with cleared.
    cleared: BTreeSet<u32>,
    /// Whether Thorn is brought down to [`REVIEW_BOSS_HEALTH`] once he stands.
    weaken_boss: bool,
}

impl DepthsReview {
    /// The boss review (`redbrand-thorn`): the chambers cleared and Thorn weakened, so his adds
    /// and loot prompt can be reviewed in a short fight.
    fn boss() -> Self {
        Self {
            cleared: BTreeSet::from([0, 1, 2]),
            weaken_boss: true,
        }
    }
}

pub struct LocalZoneHost {
    zone: ZoneSimulation,
    next_player_id: PlayerId,
    last_sequences: BTreeMap<PlayerId, u32>,
    /// The character lease each stored character's player holds.
    characters: BTreeMap<PlayerId, CharacterLease>,
    /// The zone not being played: Greyhaven while a character is in the Redbrand Depths,
    /// the depths (keeping its run) while none is (#404).
    away: Option<ZoneSimulation>,
    /// Refused at the threshold; not offered again until they leave its strip.
    threshold_held: ThresholdHolds,
    /// Transfer ids; they only need to be unique within this host.
    next_transfer: u64,
    /// This host's run directory (#1160): the same admission, run identity and roster rules as a
    /// network host's, over the one depths slot this host plays.
    directory: InstanceDirectory,
    /// The boss review's presets (`redbrand-thorn`, #404); none in any other world.
    review: DepthsReview,
    /// The netcode trial's sparring partner (#680), whom the page drives like any player.
    sparring_partner: Option<PlayerId>,
    /// The world's seed (#1111), which the depths it opens share; its saved world keeps it.
    world_seed: u64,
    /// The combat sandbox a trainee plays in (#1783), holding the zone it left.
    sandbox: Option<Box<SandboxSession>>,
    /// The fight the sandbox builds; it outlasts a visit, so a return finds the same fight.
    fight: Fight,
    /// The sandbox fight recorded before the current one (#1784): the one a reset, a new fight
    /// or leaving ended.
    last_recording: Option<Box<Recording>>,
}

/// The local world built a part at a time (#1919, [`mmorpg_core::ZoneBuild`]): the page joins its
/// world without building its zone in one task. [`LocalZoneHost::with_world_seed`] and
/// [`LocalZoneHost::from_world_checkpoint`] are this build finished at once.
pub struct LocalWorldBuild {
    build: mmorpg_core::ZoneBuild,
    ending: WorldEnding,
    world_seed: u64,
}

enum WorldEnding {
    Fresh,
    Restore(Box<mmorpg_core::CanonicalZoneSnapshot>),
    /// A checkpoint of a supported previous release, carried onto the hosted content.
    Carry(Box<mmorpg_core::CanonicalZoneSnapshot>),
}

impl LocalWorldBuild {
    /// A fresh world of the zone `start` whose rolls derive from `world_seed`; see
    /// [`LocalZoneHost::with_world_seed`].
    pub fn fresh(start: TerrainZone, world_seed: u64) -> Result<Self, LocalZoneError> {
        // The browser's single-player world is Greyhaven's game (#1633).
        mmorpg_greyhaven::install();
        let build = mmorpg_core::ZoneBuild::new(start.id(), start.content(), world_seed)
            .map_err(LocalZoneError::Zone)?;
        Ok(Self {
            build,
            ending: WorldEnding::Fresh,
            world_seed,
        })
    }

    /// The world of a checkpoint, in the zone it was saved from; see
    /// [`LocalZoneHost::from_world_checkpoint`]. Refuses bytes of another version or of a zone no
    /// world starts in now; the rest of the checkpoint's validation is the finish's.
    pub fn from_checkpoint(bytes: &[u8]) -> Result<Self, LocalZoneError> {
        let snapshot =
            decode_upgradable_canonical_snapshot(bytes).map_err(LocalZoneError::Command)?;
        let Some(start) =
            TerrainZone::of_id(snapshot.zone_id).filter(|_| snapshot.players.is_empty())
        else {
            return Err(LocalZoneError::Zone(ZoneError::new(
                "a world checkpoint is a start zone without players",
            )));
        };
        mmorpg_greyhaven::install();
        let world_seed = snapshot.world_seed;
        let content = start.content();
        let ending = if snapshot.content_revision == content.revision() {
            WorldEnding::Restore(Box::new(snapshot))
        } else {
            WorldEnding::Carry(Box::new(snapshot))
        };
        let build = mmorpg_core::ZoneBuild::new(start.id(), content, world_seed)
            .map_err(LocalZoneError::Zone)?;
        Ok(Self {
            build,
            ending,
            world_seed,
        })
    }

    /// Builds the next part of the static world, up to `colliders` authored colliders; returns
    /// whether only [`Self::finish`] is left.
    pub fn step(&mut self, colliders: usize) -> Result<bool, LocalZoneError> {
        self.build.step(colliders).map_err(LocalZoneError::Zone)
    }

    /// The local world's host: the rest of the static world, then its creatures spawned or the
    /// checkpoint restored.
    pub fn finish(self) -> Result<LocalZoneHost, LocalZoneError> {
        let zone = match self.ending {
            WorldEnding::Fresh => self.build.fresh(),
            WorldEnding::Restore(snapshot) => self.build.restore(*snapshot),
            WorldEnding::Carry(snapshot) => self.build.carry(&snapshot).map(|(zone, _)| zone),
        }
        .map_err(LocalZoneError::Zone)?;
        Ok(LocalZoneHost::around(zone, self.world_seed))
    }
}

/// A trainee's visit to the combat sandbox (#1783): the zone it left, the record that entered
/// (restored when it leaves, so nothing in the sandbox changes the character), its partner and
/// the recording of the fight (#1784).
struct SandboxSession {
    home: ZoneSimulation,
    player: PlayerId,
    entry: mmorpg_core::CharacterRecord,
    /// Whether the trainee's weapon was drawn as it entered, restored as it leaves (#1838).
    entry_drawn: bool,
    partner: Option<(PlayerId, Behaviour)>,
    partner_sequence: u32,
    /// The bots of a fight by the fresh rules (#1906): the one that plays a sparring partner,
    /// and the one that plays the trainee when the fight asks for it.
    partner_bot: Option<mmorpg_fight_bot::Bot>,
    trainee_bot: Option<mmorpg_fight_bot::Bot>,
    recorder: Option<Recorder>,
}

impl LocalZoneHost {
    pub fn new() -> Result<Self, LocalZoneError> {
        Self::with_world_seed(0)
    }

    /// A fresh Greyhaven whose rolls derive from `world_seed` (#1111) as well as the content's
    /// seed; the page draws one per new world. 0 is the content seed alone, as [`Self::new`].
    pub fn with_world_seed(world_seed: u64) -> Result<Self, LocalZoneError> {
        LocalWorldBuild::fresh(TerrainZone::default(), world_seed)?.finish()
    }

    /// The local world's host around `zone`, a fresh or restored local zone.
    fn around(mut zone: ZoneSimulation, world_seed: u64) -> Self {
        zone.enable_depths_entry();
        zone.enable_sandbox_entry();
        Self {
            zone,
            next_player_id: 1,
            last_sequences: BTreeMap::new(),
            characters: BTreeMap::new(),
            away: None,
            threshold_held: ThresholdHolds::default(),
            next_transfer: 1,
            directory: local_directory(),
            review: DepthsReview::default(),
            sparring_partner: None,
            sandbox: None,
            fight: Fight::training(),
            last_recording: None,
            world_seed,
        }
    }

    #[must_use]
    pub const fn zone_id(&self) -> ZoneId {
        self.zone.zone_id()
    }

    #[must_use]
    pub fn content_revision(&self) -> u64 {
        self.zone.content().revision()
    }

    #[must_use]
    pub const fn current_tick(&self) -> u64 {
        self.zone.current_tick()
    }

    /// Spawns a new player. IDs start at 1 and are never reused, so a
    /// projection addressed to a player who left can never alias a newcomer.
    pub fn join(&mut self) -> Result<PlayerId, LocalZoneError> {
        let player_id = self.next_player_id;
        let next = player_id
            .checked_add(1)
            .ok_or(LocalZoneError::PlayerIdsExhausted)?;
        self.zone
            .add_player(player_id)
            .map_err(LocalZoneError::Zone)?;
        self.next_player_id = next;
        self.last_sequences.insert(player_id, 0);
        Ok(player_id)
    }

    /// A fresh world for the review scenario (#371): its reseeded content
    /// and its ephemeral character admitted as player 1, whose commands start
    /// at sequence 1. The character holds no lease, so `save` and `exit`
    /// refuse it; it lives and ends with this host.
    pub fn scenario(scenario: Scenario, seed: u64) -> Result<(Self, PlayerId), LocalZoneError> {
        let content = scenario.content(seed);
        let record = scenario.record(&content)?;
        let (mut host, player) = Self::with_ephemeral(content, &record)?;
        if matches!(scenario, Scenario::RedbrandThorn) {
            host.review = DepthsReview::boss();
        }
        // A sandbox review (#1783) starts in the sandbox, as if the trainee had just asked.
        if let Some(fight) = scenario.sandbox_fight() {
            host.fight = fight;
            host.world_seed = seed;
            host.enter_sandbox(player)?;
        }
        Ok((host, player))
    }

    /// A fresh world for the Action Lab (#381) with the configured ephemeral
    /// character admitted, like a review scenario: nothing is stored. `rules`, an experiment's
    /// (#382), replace the shipped fight rules in this world alone.
    pub fn action_lab(
        setup: LabSetup,
        seed: u64,
        rules: Option<&'static mmorpg_core::FightRules>,
    ) -> Result<(Self, PlayerId), LocalZoneError> {
        let mut content = Scenario::OgreCombat.content(seed);
        if let Some(rules) = rules {
            content = Arc::new((*content).clone().with_trial_rules(rules));
        }
        let record = setup.record(&content)?;
        Self::with_ephemeral(content, &record)
    }

    /// A fresh Battle Royale practice arena (#550): the flat arena with its training targets
    /// and `build` admitted at the maximum level as player 1 at spawn slot 0, whose commands
    /// start at sequence 1. Nothing is stored; a reset is a fresh host.
    pub fn practice_arena(
        build: &EphemeralCharacterBuild,
    ) -> Result<(Self, PlayerId), LocalZoneError> {
        let mut host = Self::empty(ARENA_ZONE_ID, crate::arena::content())?;
        let player_id = host.next_player_id;
        host.zone
            .admit_ephemeral(player_id, build)
            .map_err(LocalZoneError::Zone)?;
        host.next_player_id += 1;
        host.last_sequences.insert(player_id, 0);
        Ok((host, player_id))
    }

    /// A fresh practice arena for a netcode trial (#680): players may fight, `build` is
    /// player 1 and a standard Warden sparring partner player 2 (the page drives it), with
    /// capped hit rewind when `rewind`. Nothing is stored.
    pub fn arena_trial(
        build: &EphemeralCharacterBuild,
        rewind: bool,
    ) -> Result<(Self, PlayerId), LocalZoneError> {
        let mut host = Self::empty(ARENA_ZONE_ID, crate::arena::trial_content(rewind))?;
        let partner = EphemeralCharacterBuild::standard(mmorpg_core::ClassChoice {
            class: mmorpg_core::PlayerClass::Warden,
            sex: mmorpg_core::Sex::Male,
        })
        .map_err(|error| LocalZoneError::Zone(ZoneError::new(error.to_string())))?;
        for build in [build, &partner] {
            let player_id = host.next_player_id;
            host.zone
                .admit_ephemeral(player_id, build)
                .map_err(LocalZoneError::Zone)?;
            host.next_player_id += 1;
            host.last_sequences.insert(player_id, 0);
        }
        host.sparring_partner = Some(2);
        Ok((host, 1))
    }

    /// The netcode trial's sparring partner (#680), if this is a trial.
    #[must_use]
    pub const fn sparring_partner(&self) -> Option<PlayerId> {
        self.sparring_partner
    }

    fn empty(zone_id: ZoneId, content: Arc<ZoneContent>) -> Result<Self, LocalZoneError> {
        let mut zone =
            ZoneSimulation::with_content(zone_id, content).map_err(LocalZoneError::Zone)?;
        zone.enable_depths_entry();
        zone.enable_sandbox_entry();
        Ok(Self {
            zone,
            next_player_id: 1,
            last_sequences: BTreeMap::new(),
            characters: BTreeMap::new(),
            away: None,
            threshold_held: ThresholdHolds::default(),
            next_transfer: 1,
            directory: local_directory(),
            review: DepthsReview::default(),
            sparring_partner: None,
            sandbox: None,
            fight: Fight::training(),
            last_recording: None,
            world_seed: 0,
        })
    }

    /// The hosted zone, read-only (the Action Lab inspector reads it).
    #[must_use]
    pub const fn zone(&self) -> &ZoneSimulation {
        &self.zone
    }

    fn with_ephemeral(
        content: Arc<ZoneContent>,
        record: &mmorpg_core::CharacterRecord,
    ) -> Result<(Self, PlayerId), LocalZoneError> {
        let mut host = Self::empty(LOCAL_ZONE_ID, content)?;
        let player_id = host.next_player_id;
        host.zone
            .admit_character(player_id, record)
            .map_err(LocalZoneError::Zone)?;
        host.next_player_id += 1;
        host.last_sequences.insert(player_id, 0);
        Ok((host, player_id))
    }

    /// Resumes the world of a [`Self::world_checkpoint`]: the hosted content
    /// at the saved tick with its creatures, corpses, timers and RNG, and no
    /// players. A supported previous release carries its stopped world forward through
    /// the same content migration as a durable host.
    pub fn from_world_checkpoint(bytes: &[u8]) -> Result<Self, LocalZoneError> {
        LocalWorldBuild::from_checkpoint(bytes)?.finish()
    }

    /// Rehearses a local entry into the zone `start` on a private copy without acquiring a lease
    /// or writing storage. Restore the same checkpoint the real entry can use, and project only
    /// the viewer's sheet.
    pub fn entry_preview(
        start: TerrainZone,
        checkpoint: Option<&[u8]>,
        record: Option<mmorpg_core::CharacterRecord>,
        class: ClassChoice,
        look: Appearance,
    ) -> Result<Vec<u8>, LocalZoneError> {
        const VIEWER: PlayerId = 1;
        let mut host = checkpoint
            .and_then(|bytes| Self::from_world_checkpoint(bytes).ok())
            .filter(|host| host.zone_id() == start.id())
            .map_or_else(
                || LocalWorldBuild::fresh(start, 0).and_then(LocalWorldBuild::finish),
                Ok,
            )?;
        match record {
            Some(mut record) => {
                if let Some(migrated) = migrated_look(&record.appearance, look) {
                    record.customize_appearance(migrated);
                }
                host.zone.admit_character(VIEWER, &record)
            }
            None => host
                .zone
                .create_character(VIEWER, class)
                .and_then(|()| host.zone.customize_appearance(VIEWER, look)),
        }
        .map_err(LocalZoneError::Zone)?;
        let projection = host
            .zone
            .snapshot_for_player(VIEWER)
            .map_err(LocalZoneError::Zone)?;
        mmorpg_protocol::encode_complete_snapshot(&projection).map_err(LocalZoneError::Command)
    }

    /// The world without its players, as canonical snapshot bytes (#40,
    /// Atlas 3.3.7): characters persist in their own records, the world in
    /// this checkpoint. Players depart the snapshot exactly as a departing player
    /// leaves the zone, so creatures drop them from threat and loot rights, without
    /// restoring a second simulation (#1003).
    pub fn world_checkpoint(&self) -> Result<Vec<u8>, LocalZoneError> {
        // The checkpoint is the home zone even while the character plays in the depths (#404)
        // or the combat sandbox (#1783).
        let home = match &self.sandbox {
            Some(session) => &session.home,
            None => self
                .away
                .as_ref()
                .filter(|_| is_depths_zone(self.zone.zone_id()))
                .unwrap_or(&self.zone),
        };
        let snapshot = home.playerless_snapshot().map_err(LocalZoneError::Zone)?;
        encode_canonical_snapshot(&snapshot).map_err(LocalZoneError::Command)
    }

    /// Removes the player's unit from the zone immediately. A stored
    /// character's lease stays with its last commit; see [`Self::exit`].
    pub fn leave(&mut self, player_id: PlayerId) -> bool {
        self.last_sequences.remove(&player_id);
        self.characters.remove(&player_id);
        self.threshold_held.release(player_id);
        // A trainee leaving the page from the sandbox leaves it behind with its partner (#1783).
        if self
            .sandbox
            .as_ref()
            .is_some_and(|session| session.player == player_id)
        {
            self.close_sandbox();
        }
        let removed = self.zone.remove_player(player_id);
        // A new entry starts at home even when the character left from the depths (#404).
        if is_depths_zone(self.zone.zone_id())
            && let Some(home) = self.away.take()
        {
            self.away = Some(std::mem::replace(&mut self.zone, home));
        }
        removed
    }

    /// Spawns the stored character `character_id` as a new player, playing
    /// the zone role of the character store's contract: it acquires the
    /// character's lease as `holder`, then admits the committed record, or
    /// creates the character with `class` and commits it at once when it has
    /// never been stored. The player's commands start at sequence 1.
    ///
    /// A never-stored character is created with `appearance` (#1371: the look the picker confirmed
    /// before the character's first entry; retired physique values are held neutral). A stored
    /// character keeps its own.
    pub fn enter_with_appearance<B: EntryBackend>(
        &mut self,
        store: &mut CharacterStore<B>,
        character_id: CharacterId,
        class: ClassChoice,
        appearance: Appearance,
        holder: LeaseHolder,
    ) -> Result<PlayerId, LocalZoneError> {
        let player_id = self.next_player_id;
        let next = player_id
            .checked_add(1)
            .ok_or(LocalZoneError::PlayerIdsExhausted)?;
        let acquired = store
            .acquire(&character_id, holder)
            .map_err(LocalZoneError::Store)?;
        let admitted = match &acquired.record {
            Some(record) => self.zone.admit_character(player_id, record),
            None => self
                .zone
                .create_character(player_id, class)
                .and_then(|()| self.zone.customize_appearance(player_id, appearance)),
        }
        .map_err(LocalZoneError::Zone)
        .and_then(|()| {
            if acquired.record.is_some() {
                return Ok(());
            }
            let created = self
                .zone
                .capture_character(player_id, character_id)
                .map_err(LocalZoneError::Zone)?;
            store
                .commit(&acquired.lease, &created)
                .map(drop)
                .map_err(LocalZoneError::Store)
        });
        if let Err(error) = admitted {
            self.zone.remove_player(player_id);
            // The refusal stands even if handing the lease back fails too.
            let _ = store.release(&acquired.lease, None);
            return Err(error);
        }
        self.next_player_id = next;
        self.last_sequences.insert(player_id, 0);
        self.characters.insert(player_id, acquired.lease);
        Ok(player_id)
    }

    /// Commits the stored character's current record; returns its revision.
    pub fn save<B: EntryBackend>(
        &mut self,
        store: &mut CharacterStore<B>,
        player_id: PlayerId,
    ) -> Result<u64, LocalZoneError> {
        let lease = self
            .characters
            .get(&player_id)
            .ok_or(LocalZoneError::NoCharacter(player_id))?;
        let record = self
            .captured(player_id, lease.character_id.clone())
            .map_err(LocalZoneError::Zone)?;
        store.commit(lease, &record).map_err(LocalZoneError::Store)
    }

    /// The player's durable record now: in the combat sandbox, the record that entered it, so
    /// nothing the sandbox did is ever stored (#1783).
    fn captured(
        &self,
        player_id: PlayerId,
        character_id: CharacterId,
    ) -> Result<mmorpg_core::CharacterRecord, ZoneError> {
        match &self.sandbox {
            Some(session) if session.player == player_id => Ok(session.entry.clone()),
            _ => self.zone.capture_character(player_id, character_id),
        }
    }

    /// Commits the stored character, returns it to the store and removes
    /// its unit. The unit is removed even when the store refuses, so a
    /// fenced zone never keeps playing the character.
    pub fn exit<B: EntryBackend>(
        &mut self,
        store: &mut CharacterStore<B>,
        player_id: PlayerId,
    ) -> Result<u64, LocalZoneError> {
        let lease = self
            .characters
            .get(&player_id)
            .cloned()
            .ok_or(LocalZoneError::NoCharacter(player_id))?;
        let released = self
            .captured(player_id, lease.character_id.clone())
            .map_err(LocalZoneError::Zone)
            .and_then(|record| {
                store
                    .release(&lease, Some(&record))
                    .map_err(LocalZoneError::Store)
            });
        self.leave(player_id);
        released
    }

    /// Checks follow `MatchRuntime::submit_command`: sequence 0 and unknown
    /// players are errors, stale sequences are ignored before decoding, and
    /// malformed bytes are errors that change nothing.
    pub fn submit(
        &mut self,
        player_id: PlayerId,
        sequence: u32,
        payload: &[u8],
    ) -> Result<SubmitOutcome, LocalZoneError> {
        if sequence == 0 {
            return Err(LocalZoneError::InvalidSequence);
        }
        let last = self
            .last_sequences
            .get_mut(&player_id)
            .ok_or(LocalZoneError::UnknownPlayer(player_id))?;
        if sequence <= *last {
            return Ok(SubmitOutcome::IgnoredStale);
        }
        let (command, observed) =
            decode_observed_command(payload).map_err(LocalZoneError::Command)?;
        match observed {
            Some(observed) => self
                .zone
                .apply_observed_command(player_id, sequence, command, observed),
            None => self.zone.apply_command(player_id, sequence, command),
        }
        .map_err(LocalZoneError::Zone)?;
        *last = sequence;
        // The sandbox records every command its fight applies (#1784).
        let tick = self.zone.current_tick();
        if let Some(recorder) = self
            .sandbox
            .as_mut()
            .and_then(|session| session.recorder.as_mut())
        {
            recorder.command(tick, player_id, sequence, payload);
        }
        Ok(SubmitOutcome::Applied)
    }

    /// Advances one fixed [`TICK_HZ`](mmorpg_core::TICK_HZ) tick and returns the new tick. A
    /// character reaching the threshold or the depths' exit changes zones here (#404): the
    /// directory answers the threshold and binds the run as it does for a network host
    /// (`mmorpg_control_plane::instance`), and the character moves by the same freeze, stage and
    /// activate, with no second authority to fence.
    /// A dev feel panel's live tuning (#1763, [`mmorpg_core::live_tuning`]): every zone this host
    /// keeps (the one played, the one away and the sandbox's home) plays the tick by it.
    /// Nothing changes while no panel tunes.
    fn follow_live_tuning(&mut self) {
        let Some((walk, rules)) = mmorpg_core::live_tuning() else {
            return;
        };
        let zones = std::iter::once(&mut self.zone)
            .chain(self.away.as_mut())
            .chain(self.sandbox.as_mut().map(|session| &mut session.home));
        for zone in zones {
            // A feel outside its bounds never reaches here: the panel parses it with the loaders.
            let _ = zone.retune(walk, rules);
        }
    }

    pub fn tick(&mut self) -> Result<u64, LocalZoneError> {
        self.follow_live_tuning();
        self.drive_partner()?;
        self.zone.advance_tick().map_err(LocalZoneError::Zone)?;
        self.record_depths().map_err(LocalZoneError::Zone)?;
        self.settle_depths().map_err(LocalZoneError::Zone)?;
        self.settle_sandbox()?;
        if let Some(recorder) = self
            .sandbox
            .as_mut()
            .and_then(|session| session.recorder.as_mut())
        {
            recorder.finish_tick(&self.zone).map_err(recording_error)?;
        }
        self.weaken_boss_for_review();
        Ok(self.zone.current_tick())
    }

    /// The recording of the fight in the sandbox now (#1784), live or ended; `None` outside it.
    #[must_use]
    pub fn sandbox_recording(&self) -> Option<Recording> {
        self.sandbox
            .as_ref()
            .and_then(|session| session.recorder.as_ref())
            .map(Recorder::recording)
    }

    /// The sandbox fight recorded before the current one: the one a reset, another fight or
    /// leaving ended (#1784).
    #[must_use]
    pub fn previous_sandbox_recording(&self) -> Option<&Recording> {
        self.last_recording.as_deref()
    }

    /// Starts recording the sandbox's fight as it stands now (#1784).
    fn start_recording(&mut self) -> Result<(), LocalZoneError> {
        let Some(session) = self.sandbox.as_mut() else {
            return Ok(());
        };
        let partner = session.partner.map(|(partner, _)| partner);
        session.recorder = Some(
            Recorder::start(
                &self.zone,
                &self.fight,
                self.world_seed,
                session.player,
                partner,
            )
            .map_err(recording_error)?,
        );
        Ok(())
    }

    /// Ends the sandbox fight's recording for `ending` and keeps it as the previous one.
    fn end_recording(&mut self, ending: Ending) {
        if let Some(mut recorder) = self
            .sandbox
            .as_mut()
            .and_then(|session| session.recorder.take())
        {
            recorder.end(ending);
            self.last_recording = Some(Box::new(recorder.recording()));
        }
    }

    /// The combat sandbox's fight (#1783), its world seed, and whether a trainee is in it.
    #[must_use]
    pub fn sandbox_fight(&self) -> (&Fight, u64, bool) {
        (&self.fight, self.world_seed, self.sandbox.is_some())
    }

    /// Sets the sandbox's fight; a trainee in the sandbox starts it at once, as a reset does.
    pub fn set_sandbox_fight(&mut self, fight: Fight) -> Result<(), LocalZoneError> {
        fight
            .check()
            .map_err(|error| LocalZoneError::Zone(ZoneError::new(error)))?;
        self.fight = fight.for_play();
        self.reset_sandbox()
    }

    /// Starts the sandbox's fight again (#1783): a fresh floor from the same fight and seed, the
    /// trainee back at the start with full health and resource, the partner beside it anew. The
    /// same fight and seed always start the same way. Nothing outside a sandbox.
    pub fn reset_sandbox(&mut self) -> Result<(), LocalZoneError> {
        self.end_recording(Ending::Reset);
        let Some(session) = self.sandbox.as_mut() else {
            return Ok(());
        };
        let mut zone = self.fight.zone(self.world_seed)?;
        zone.admit_character(session.player, &self.fight.trainee(&session.entry)?)
            .map_err(LocalZoneError::Zone)?;
        zone.ready_sandbox_fighter(session.player)
            .map_err(LocalZoneError::Zone)?;
        if let Some((partner, _)) = session.partner.take() {
            self.last_sequences.remove(&partner);
        }
        self.zone = zone;
        self.admit_partner()?;
        self.start_recording()
    }

    /// The sandbox partner's player ID, if a sparring partner stands in the sandbox.
    #[must_use]
    pub fn sandbox_partner(&self) -> Option<PlayerId> {
        self.sandbox
            .as_ref()
            .and_then(|session| session.partner.map(|(partner, _)| partner))
    }

    /// Admits the fight's partner into the sandbox zone, if it has one, and seats the fight's
    /// bots (#1906): each starts its dice from the fight's seed, so a fight started again
    /// starts them again.
    fn admit_partner(&mut self) -> Result<(), LocalZoneError> {
        if let Some(session) = self.sandbox.as_mut() {
            session.partner_bot = None;
            session.trainee_bot = self.fight.trainee_bot(self.world_seed);
        }
        let Some(partner) = self.fight.partner.clone() else {
            return Ok(());
        };
        let record = sandbox_fight::partner_record(&partner)?;
        let player_id = self.next_player_id;
        self.next_player_id = player_id
            .checked_add(1)
            .ok_or(LocalZoneError::PlayerIdsExhausted)?;
        self.zone
            .admit_character(player_id, &record)
            .map_err(LocalZoneError::Zone)?;
        self.zone
            .ready_sandbox_fighter(player_id)
            .map_err(LocalZoneError::Zone)?;
        self.last_sequences.insert(player_id, 0);
        if let Some(session) = self.sandbox.as_mut() {
            session.partner = Some((player_id, partner.behaviour));
            session.partner_sequence = 0;
            session.partner_bot = self.fight.partner_bot(self.world_seed);
        }
        Ok(())
    }

    /// Whether a bot plays the trainee in the sandbox's fight (#1906): the page then sends
    /// [`Self::sandbox_bot_commands`] as the trainee's and none of the player's own movement or
    /// fighting.
    #[must_use]
    pub fn sandbox_bot_plays(&self) -> bool {
        self.sandbox
            .as_ref()
            .is_some_and(|session| session.trainee_bot.is_some())
    }

    /// The commands the trainee's bot sends before the coming tick (#1906), encoded as a
    /// player's: the page submits them under the trainee's own sequence numbers, so they are
    /// applied, acknowledged and recorded like the player's. Empty when no bot plays it.
    pub fn sandbox_bot_commands(&mut self) -> Vec<Vec<u8>> {
        let Some(session) = self.sandbox.as_mut() else {
            return Vec::new();
        };
        let player = session.player;
        session.trainee_bot.as_mut().map_or_else(Vec::new, |bot| {
            bot.play(&self.zone, player)
                .into_iter()
                .map(encode_command)
                .collect()
        })
    }

    /// Apply and record the bot's commands exactly as for a player.
    fn drive_partner(&mut self) -> Result<(), LocalZoneError> {
        let Some(session) = self.sandbox.as_mut() else {
            return Ok(());
        };
        let Some((partner, Behaviour::Spar)) = session.partner else {
            return Ok(());
        };
        let bot = session.partner_bot.as_mut().ok_or_else(|| {
            LocalZoneError::Zone(ZoneError::new("sparring partner has no fight brain"))
        })?;
        for command in bot.play(&self.zone, partner) {
            session.partner_sequence += 1;
            self.zone
                .apply_command(partner, session.partner_sequence, command)
                .map_err(LocalZoneError::Zone)?;
            if let Some(recorder) = session.recorder.as_mut() {
                let tick = self.zone.current_tick();
                recorder.command(
                    tick,
                    partner,
                    session.partner_sequence,
                    &encode_command(command),
                );
            }
        }
        Ok(())
    }

    /// Moves trainees into and out of the combat sandbox (#1783) by the same freeze, stage and
    /// activate a depths entry uses, with no second authority to fence: this host plays one zone
    /// at a time. The sandbox is private and never reported to a run directory; leaving restores
    /// the record that entered. One move a tick, as the zone changes with it: one sandbox at a
    /// time, so another trainee's ask is refused and may be made again.
    fn settle_sandbox(&mut self) -> Result<(), LocalZoneError> {
        let mut moves = self.zone.take_sandbox_moves().into_iter();
        let Some((player, motion)) = moves.next() else {
            return Ok(());
        };
        for (other, _) in moves {
            self.refuse_move(other)?;
        }
        let in_sandbox = self.sandbox.as_ref().map(|session| session.player);
        match motion {
            SandboxMove::Enter if in_sandbox.is_none() => self.enter_sandbox(player),
            SandboxMove::Leave if in_sandbox == Some(player) => self.leave_sandbox(),
            SandboxMove::Enter | SandboxMove::Leave => self.refuse_move(player),
        }
    }

    fn enter_sandbox(&mut self, player: PlayerId) -> Result<(), LocalZoneError> {
        let zone_error = LocalZoneError::Zone;
        let character = self.character_of(player).map_err(zone_error)?;
        let entry = self
            .zone
            .capture_character(player, character.clone())
            .map_err(zone_error)?;
        // The trainee as the fight arms it (#1908), before anything is frozen.
        let trainee = self.fight.trainee(&entry)?;
        let mut sandbox = self.fight.zone(self.world_seed)?;
        let transfer = self.fresh_transfer().map_err(zone_error)?;
        let start = sandbox_fight::location(sandbox_zone::START, sandbox_zone::START_FACING);
        // A trainee mid-roll or climbing stays; it may ask again.
        let Ok(mut frozen) = self
            .zone
            .freeze_for_transfer(player, character, transfer, start)
        else {
            return self.refuse_move(player);
        };
        frozen.record = trainee;
        let entry_drawn = frozen.motion.weapon_drawn;
        sandbox.stage_transfer(frozen).map_err(zone_error)?;
        sandbox
            .activate_transfer(transfer, player)
            .map_err(zone_error)?;
        // Combat-ready from the fight's first snapshot (#1838), whatever the yard's posture.
        sandbox.ready_sandbox_fighter(player).map_err(zone_error)?;
        self.zone.retire_transfer(transfer);
        let home = std::mem::replace(&mut self.zone, sandbox);
        self.sandbox = Some(Box::new(SandboxSession {
            home,
            player,
            entry,
            entry_drawn,
            partner: None,
            partner_sequence: 0,
            partner_bot: None,
            trainee_bot: None,
            recorder: None,
        }));
        self.admit_partner()?;
        self.start_recording()
    }

    /// Returns the trainee to where it entered with the record that entered.
    fn leave_sandbox(&mut self) -> Result<(), LocalZoneError> {
        let zone_error = LocalZoneError::Zone;
        let Some(session) = self.sandbox.as_ref() else {
            return Ok(());
        };
        let (player, entry, entry_drawn) =
            (session.player, session.entry.clone(), session.entry_drawn);
        // The recording's last tick is the one the trainee leaves in, as it stood (#1784).
        let last_tick = session
            .recorder
            .as_ref()
            .map(|recorder| recorder.tick_record(&self.zone))
            .transpose()
            .map_err(recording_error)?
            .flatten();
        let character = self.character_of(player).map_err(zone_error)?;
        let transfer = self.fresh_transfer().map_err(zone_error)?;
        let Ok(mut frozen) =
            self.zone
                .freeze_for_transfer(player, character, transfer, entry.location)
        else {
            return self.refuse_move(player);
        };
        frozen.record = entry;
        // The yard gets the posture that entered, not the sandbox's (#1838).
        frozen.motion.weapon_drawn = entry_drawn;
        let tick = self.zone.current_tick();
        if let Some(recorder) = self
            .sandbox
            .as_mut()
            .and_then(|session| session.recorder.as_mut())
            && let Some(last_tick) = last_tick
        {
            recorder.commit(tick, last_tick);
        }
        self.end_recording(Ending::Left);
        let home = self.close_sandbox();
        home.stage_transfer(frozen).map_err(zone_error)?;
        home.activate_transfer(transfer, player)
            .map_err(zone_error)?;
        Ok(())
    }

    /// Tells `player` its sandbox move must wait: it was rolling, climbing or owed rewards.
    fn refuse_move(&mut self, player: PlayerId) -> Result<(), LocalZoneError> {
        self.zone
            .queue_notice(player, mmorpg_core::ErrorCode::NotReady)
            .map_err(LocalZoneError::Zone)
    }

    /// Ends the sandbox visit, its zone and partner dropped, and plays the home zone again;
    /// returns it to finish the trainee's return.
    fn close_sandbox(&mut self) -> &mut ZoneSimulation {
        if let Some(session) = self.sandbox.take() {
            if let Some((partner, _)) = session.partner {
                self.last_sequences.remove(&partner);
            }
            self.zone = session.home;
        }
        &mut self.zone
    }

    /// Records the depths run's report in this host's directory, then confirms its boss outcome
    /// to the zone: this host's directory commits at once.
    fn record_depths(&mut self) -> Result<(), ZoneError> {
        let slot = self.zone.zone_id();
        if !is_depths_zone(slot) {
            return Ok(());
        }
        let outcome = self
            .zone
            .boss_report()
            .map(|report| {
                let bytes = encode_boss_outcome(&report.outcome)?;
                Ok((report, bytes))
            })
            .transpose()
            .map_err(|error: ProtocolError| ZoneError::new(error.to_string()))?;
        let report = SlotReport {
            occupied: self.zone.player_count() > 0,
            progress: self
                .zone
                .depths_run()
                .map(|run| (run.run_id, run.cleared.clone(), run.checkpoint)),
            outcome,
        };
        self.directory
            .record_slot(slot, &report, LOCAL_RUN_CLOCK_MS);
        if let Some((run, version)) = report.confirmation() {
            self.zone.confirm_boss_outcome(run, version);
        }
        Ok(())
    }

    /// The boss review (`redbrand-thorn`, #404) brings a standing Thorn down once, through the
    /// zone's review-only entry point, so the review fight stays short.
    fn weaken_boss_for_review(&mut self) {
        if self.review.weaken_boss
            && is_depths_zone(self.zone.zone_id())
            && self.zone.weaken_boss_for_review(REVIEW_BOSS_HEALTH)
        {
            self.review.weaken_boss = false;
        }
    }

    fn fresh_transfer(&mut self) -> Result<TransferId, ZoneError> {
        self.next_transfer += 1;
        TransferId::new(self.next_transfer)
    }

    fn character_of(&self, player: PlayerId) -> Result<CharacterId, ZoneError> {
        match self.characters.get(&player) {
            Some(lease) => Ok(lease.character_id.clone()),
            // A review scenario's character holds no lease; it only needs an identity here.
            None => CharacterId::new("local-character"),
        }
    }

    /// Moves a character at the threshold into the Redbrand Depths, or one at the exit home.
    fn settle_depths(&mut self) -> Result<(), ZoneError> {
        for request in self.threshold_held.pending(self.zone.threshold_requests()) {
            // Mid-climb or mid-roll it goes on a later tick.
            if !self.zone.free_to_transfer(request.player) {
                continue;
            }
            let Some(candidates) =
                entry_candidates(&request, |player| self.character_of(player).ok())
            else {
                continue;
            };
            match self
                .directory
                .answer_threshold(&candidates, LOCAL_RUN_CLOCK_MS)
            {
                ThresholdAnswer::Refuse(code) => {
                    self.threshold_held.hold(request.player);
                    self.zone.queue_notice(request.player, code)?;
                }
                ThresholdAnswer::Enter(destination) => {
                    self.enter_depths(request.player, destination)?;
                    return Ok(()); // The zone changed; the rest wait for the next tick.
                }
            }
        }
        if is_depths_zone(self.zone.zone_id())
            && let Some(leaving) = self.zone.departures().into_iter().next()
            && self.zone.free_to_transfer(leaving.player)
        {
            let character = self.character_of(leaving.player)?;
            let transfer = self.fresh_transfer()?;
            let frozen = self.zone.freeze_for_transfer(
                leaving.player,
                character,
                transfer,
                leaving.destination,
            )?;
            let mut home = self
                .away
                .take()
                .ok_or_else(|| ZoneError::new("the home zone is gone"))?;
            home.stage_transfer(frozen)?;
            home.activate_transfer(transfer, leaving.player)?;
            self.zone.retire_transfer(transfer);
            self.away = Some(std::mem::replace(&mut self.zone, home));
        }
        Ok(())
    }

    /// Sends `player` on to `destination`, the depths zone of the run the directory placed its
    /// character on, binding that run first as a network depths zone does before an arrival.
    fn enter_depths(
        &mut self,
        player: PlayerId,
        destination: CharacterLocation,
    ) -> Result<(), ZoneError> {
        let character = self.character_of(player)?;
        let slot = destination.zone_id;
        self.apply_review_presets(slot);
        let start = self
            .directory
            .arrival_run(slot, &character, decode_boss_outcome)
            .map_err(|error| ZoneError::new(error.to_string()))?
            .ok_or_else(|| ZoneError::new("this character holds no run in these depths"))?;
        let mut depths = match self.away.take() {
            Some(zone) if zone.zone_id() == slot => zone,
            _ => {
                ZoneSimulation::with_world_seed(slot, redbrand_depths::content(), self.world_seed)?
            }
        };
        // A zone still holding another roster's run starts over; one holding this character's
        // finished run is rebound to the directory's next run, which clears its residue.
        if !depths.depths_admits(&character) {
            depths =
                ZoneSimulation::with_world_seed(slot, redbrand_depths::content(), self.world_seed)?;
        }
        depths.begin_depths_run(start)?;
        let transfer = self.fresh_transfer()?;
        let frozen = self
            .zone
            .freeze_for_transfer(player, character, transfer, destination)?;
        depths.stage_transfer(frozen)?;
        depths.activate_transfer(transfer, player)?;
        self.zone.retire_transfer(transfer);
        self.away = Some(std::mem::replace(&mut self.zone, depths));
        Ok(())
    }

    /// The boss review's chambers count as cleared in the run on `slot`, reported to the
    /// directory as the run's own progress would be, so a review run starts at Thorn's door.
    fn apply_review_presets(&mut self, slot: ZoneId) {
        if self.review.cleared.is_empty() {
            return;
        }
        if let Some(run) = self.directory.run_in_slot(slot).map(|run| run.id) {
            self.directory
                .report(slot, run, &self.review.cleared, false);
        }
    }

    /// The encoded player-scoped projection addressed to `player_id` for a client that holds
    /// no sheet, the same budget-packed bytes a network host sends first. Canonical state never
    /// leaves this type.
    pub fn projection(&self, player_id: PlayerId) -> Result<Vec<u8>, LocalZoneError> {
        self.projection_acknowledged(player_id, SheetRevisions::default())
    }

    /// [`Self::projection`] for a client that holds the sheets of `acknowledged` (#544). They
    /// stay out of the bytes, as a network host leaves them out, so the budget they would take
    /// carries units instead.
    pub fn projection_acknowledged(
        &self,
        player_id: PlayerId,
        acknowledged: SheetRevisions,
    ) -> Result<Vec<u8>, LocalZoneError> {
        if !self.last_sequences.contains_key(&player_id) {
            return Err(LocalZoneError::UnknownPlayer(player_id));
        }
        let snapshot = self
            .zone
            .snapshot_for_player(player_id)
            .map_err(LocalZoneError::Zone)?;
        pack_snapshot_acknowledged(&snapshot, acknowledged)
            .map(|packed| packed.payload)
            .map_err(LocalZoneError::Command)
    }
}

/// The picker's physique change (#634) for a stored character outside any zone: acquires the
/// character's lease as `holder`, applies `CharacterRecord::customize_physique` and commits and
/// releases the record. Returns `false`, changing nothing, for a character never stored.
pub fn customize_stored_physique<B: EntryBackend>(
    store: &mut CharacterStore<B>,
    character_id: &CharacterId,
    physique: Physique,
    holder: LeaseHolder,
) -> Result<bool, LocalZoneError> {
    edit_stored(store, character_id, holder, |record| {
        record.customize_physique(physique);
        true
    })
}

/// The picker's look change (#1371) for a stored character outside any zone, like
/// [`customize_stored_physique`] with `CharacterRecord::customize_appearance`.
pub fn customize_stored_appearance<B: EntryBackend>(
    store: &mut CharacterStore<B>,
    character_id: &CharacterId,
    appearance: Appearance,
    holder: LeaseHolder,
) -> Result<bool, LocalZoneError> {
    edit_stored(store, character_id, holder, |record| {
        record.customize_appearance(appearance);
        true
    })
}

/// The one-time migration of a browser appearance save into a stored record (#1371): a record
/// saved before the durable look holds the default hair and face, so `saved`'s hair, hair colour
/// and face replace them; the record's own physique (durable since #634) is kept. A record that
/// already holds a chosen look is the authority and stays as it is. Returns whether the record
/// changed; `false` too for a character never stored.
pub fn migrate_stored_look<B: EntryBackend>(
    store: &mut CharacterStore<B>,
    character_id: &CharacterId,
    saved: Appearance,
    holder: LeaseHolder,
) -> Result<bool, LocalZoneError> {
    if !has_saved_look(saved) {
        return Ok(false);
    }
    let held = store
        .committed(character_id)
        .map_err(LocalZoneError::Store)?;
    if held.is_none_or(|committed| migrated_look(&committed.record.appearance, saved).is_none()) {
        return Ok(false);
    }
    edit_stored(store, character_id, holder, |record| {
        let Some(migrated) = migrated_look(&record.appearance, saved) else {
            return false;
        };
        record.customize_appearance(migrated);
        true
    })
}

/// A pre-durable look supplies hair and face only when the stored record has never chosen them.
fn migrated_look(stored: &Appearance, saved: Appearance) -> Option<Appearance> {
    (has_saved_look(saved) && !has_saved_look(*stored)).then_some(Appearance {
        physique: stored.physique,
        ..saved
    })
}

/// The record may already have a durable physique before hair and face were first stored.
fn has_saved_look(look: Appearance) -> bool {
    look.with_physique(Appearance::DEFAULT.physique) != Appearance::DEFAULT
}

/// Acquires a stored character's lease as `holder`, applies `edit` to its record and commits and
/// releases it (only when `edit` reports a change). Returns `false`, changing nothing, for a
/// character never stored.
fn edit_stored<B: EntryBackend>(
    store: &mut CharacterStore<B>,
    character_id: &CharacterId,
    holder: LeaseHolder,
    edit: impl FnOnce(&mut mmorpg_core::CharacterRecord) -> bool,
) -> Result<bool, LocalZoneError> {
    if store
        .committed(character_id)
        .map_err(LocalZoneError::Store)?
        .is_none()
    {
        return Ok(false);
    }
    let acquired = store
        .acquire(character_id, holder)
        .map_err(LocalZoneError::Store)?;
    let Some(mut record) = acquired.record else {
        let _ = store.release(&acquired.lease, None);
        return Ok(false);
    };
    let changed = edit(&mut record);
    store
        .release(&acquired.lease, changed.then_some(&record))
        .map_err(LocalZoneError::Store)?;
    Ok(changed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_server::{
        CommandOutcome, MatchRuntime, RECONNECT_TOKEN_BYTES, ReconnectToken, RuntimeError,
    };
    use mmorpg_core::{EntityKind, ErrorCode, ZoneCommand, trig::YAW_QUARTER_TURN};
    use mmorpg_game_server::{ZoneGameServerAdapter, build_zone_matches};
    use mmorpg_protocol::{decode_snapshot, encode_command};

    const EAST: u16 = YAW_QUARTER_TURN;

    /// The network runtime of the same zone, with `grace` ticks to reconnect.
    fn network(grace: u64) -> MatchRuntime<ZoneGameServerAdapter> {
        let mut matches = build_zone_matches([LOCAL_ZONE_ID]).unwrap();
        MatchRuntime::new(matches.remove(0).1, grace)
    }

    fn run(facing: u16) -> Vec<u8> {
        encode_command(ZoneCommand::Move {
            forward: 1,
            strafe: 0,
            facing,
        })
    }

    /// Joins and chooses a class as the player's first command.
    fn join_as(host: &mut LocalZoneHost, class: u8, sex: u8) -> PlayerId {
        let player = host.join().unwrap();
        let choice = encode_command(ZoneCommand::ChooseClass { class, sex });
        host.submit(player, 1, &choice).unwrap();
        player
    }

    fn own_position(host: &LocalZoneHost, player_id: PlayerId) -> [i32; 3] {
        let snapshot = decode_snapshot(&host.projection(player_id).unwrap()).unwrap();
        assert_eq!(snapshot.viewer_id, player_id);
        snapshot
            .entities
            .iter()
            .find(|entity| entity.kind == EntityKind::Player && entity.id == player_id)
            .unwrap()
            .position
    }

    #[test]
    fn a_netcode_trial_arena_admits_a_sparring_partner_and_sets_rewind_per_match() {
        mmorpg_greyhaven::install();
        let build = EphemeralCharacterBuild::standard(ClassChoice {
            class: mmorpg_core::PlayerClass::Ranger,
            sex: mmorpg_core::Sex::Female,
        })
        .unwrap();
        for rewind in [false, true] {
            let (host, player) = LocalZoneHost::arena_trial(&build, rewind).unwrap();
            assert_eq!((player, host.sparring_partner()), (1, Some(2)));
            assert_eq!(host.zone().player_count(), 2);
            assert_eq!(
                host.zone().hit_rewind(),
                rewind.then_some(mmorpg_core::HitRewind::ARENA_TRIAL)
            );
            assert_eq!(
                host.zone().content().player_combat_policy(),
                mmorpg_core::PlayerCombatPolicy::FreeForAll
            );
        }
        let (practice, _) = LocalZoneHost::practice_arena(&build).unwrap();
        assert_eq!(practice.sparring_partner(), None);
    }

    #[test]
    fn the_practice_arena_admits_a_max_level_build_that_walks_and_hits_a_target() {
        mmorpg_greyhaven::install();
        let build = EphemeralCharacterBuild::standard(ClassChoice {
            class: mmorpg_core::PlayerClass::Warden,
            sex: mmorpg_core::Sex::Male,
        })
        .unwrap();
        let (mut host, player) = LocalZoneHost::practice_arena(&build).unwrap();
        let snapshot = decode_snapshot(&host.projection(player).unwrap()).unwrap();
        assert_eq!(snapshot.viewer.level, mmorpg_core::MAX_PLAYER_LEVEL);
        let targets: Vec<_> = snapshot
            .entities
            .iter()
            .filter(|entity| entity.kind == EntityKind::Creature)
            .collect();
        assert_eq!(targets.len(), 5, "every training target is in view");
        let target = mmorpg_core::EntityRef::Creature(mmorpg_core::CreatureId::new(2));
        // Walk about 7 m toward the middle target (9 m ahead, +Z), select it and swing.
        host.submit(player, 1, &run(0)).unwrap();
        for _ in 0..70 {
            host.tick().unwrap();
        }
        let walked = own_position(&host, player);
        assert!(
            walked[2] > -7_600 + 300,
            "the player walks forward from the south gate: {walked:?}"
        );
        let stop = encode_command(ZoneCommand::Move {
            forward: 0,
            strafe: 0,
            facing: 0,
        });
        host.submit(player, 2, &stop).unwrap();
        host.submit(
            player,
            3,
            &encode_command(ZoneCommand::SelectTarget(Some(target))),
        )
        .unwrap();
        for sequence in 4..16 {
            host.submit(
                player,
                sequence,
                &encode_command(ZoneCommand::Swing {
                    facing: 0,
                    aim: None,
                }),
            )
            .unwrap();
            for _ in 0..10 {
                host.tick().unwrap();
            }
        }
        let snapshot = decode_snapshot(&host.projection(player).unwrap()).unwrap();
        let health = snapshot
            .entities
            .iter()
            .find(|entity| entity.kind == EntityKind::Creature && entity.id == 2)
            .map(|entity| entity.health_percent);
        assert!(
            health.is_some_and(|percent| percent < 100),
            "the target takes real damage: {health:?}"
        );
    }

    #[test]
    fn a_scenario_starts_by_the_ogre_and_replays_from_its_seed() {
        assert_eq!(
            Scenario::from_name("ogre-combat"),
            Some(Scenario::OgreCombat)
        );
        assert_eq!(Scenario::from_name("greyfang-combat"), None);
        let play = |seed| {
            let (mut host, player) = LocalZoneHost::scenario(Scenario::OgreCombat, seed).unwrap();
            assert_eq!(player, 1);
            let start = own_position(&host, player);
            assert_eq!([start[0], start[2]], [7_450, 16_650]);
            // Walk into the ogre's aggro radius and let the fight run.
            host.submit(player, 1, &run(0)).unwrap();
            for _ in 0..150 {
                host.tick().unwrap();
            }
            host.projection(player).unwrap()
        };
        assert_eq!(play(7), play(7), "the same seed replays the same fight");
        let (host, player) = LocalZoneHost::scenario(Scenario::OgreCombat, 0).unwrap();
        let viewer = decode_snapshot(&host.projection(player).unwrap())
            .unwrap()
            .viewer;
        assert_eq!(viewer.level, 5);
        assert_eq!(viewer.health, viewer.max_health);
    }

    /// `?scenario=` names are read by scripts, so each is spelled out. Each start is admitted into
    /// a world and read back from its projection.
    #[test]
    fn review_scenarios_start_their_class_and_level_where_they_say() {
        use mmorpg_core::{PlayerClass::*, ResourceKind};
        use mmorpg_greyhaven::greyhaven_vale::quests::quest_named;
        let downs = quest_named("Word from the Downs").get();
        for (name, class, level, at, quest) in [
            ("ranger-range", Ranger, 6, [-5_000, -4_800], None),
            ("arcanist-pack", Arcanist, 8, [-5_000, -2_800], None),
            ("necromancer-drain", Necromancer, 6, [-5_000, -2_800], None),
            ("rogue-melee", Rogue, 6, [-5_000, -2_800], None),
            ("cleric-holy", Cleric, 6, [-5_000, -2_800], None),
            ("druid-nature", Druid, 6, [-5_000, -2_800], None),
            ("sunken-shrine", Warden, 5, [-6_200, -5_300], Some(10)),
            ("greyhaven-downs", Warden, 4, [54_700, 65_000], Some(downs)),
            ("redbrand-cavern", Warden, 6, [6_400, -15_600], Some(11)),
        ] {
            let scenario = Scenario::from_name(name).unwrap();
            let (host, player) = LocalZoneHost::scenario(scenario, 0).unwrap();
            let start = own_position(&host, player);
            assert_eq!([start[0], start[2]], at, "{name}");
            let snapshot = decode_snapshot(&host.projection(player).unwrap()).unwrap();
            let viewer = snapshot.viewer;
            assert_eq!(viewer.level, level, "{name}");
            assert_eq!(viewer.class.map(|choice| choice.class), Some(class));
            let quests = snapshot.quests.unwrap();
            let accepted = quests.entries.first().map(|entry| entry.quest.get());
            assert_eq!(accepted, quest, "{name}");
            let resource = viewer.resource.unwrap();
            match class {
                Cleric => assert_eq!(resource.value, 0, "faith starts empty"),
                Druid => assert_eq!(resource.kind, ResourceKind::Mana),
                _ => {}
            }
        }
    }

    /// Moves the player's body to `at` (body centre) in the live zone.
    fn teleport(host: &mut LocalZoneHost, player: PlayerId, at: [f32; 3]) {
        let mut state = host.zone.snapshot().unwrap();
        let record = state
            .players
            .iter_mut()
            .find(|record| record.player_id == player)
            .unwrap();
        record.position = at;
        record.velocity = [0.0; 3];
        let content = Arc::clone(host.zone.content());
        host.zone = ZoneSimulation::from_snapshot(state, content).unwrap();
        host.zone.enable_depths_entry();
    }

    /// The sparring Warden closes to its sword's reach before it swings (#1789): against a
    /// trainee standing still, its swings meet the body instead of falling short from 2.2 m.
    #[test]
    fn the_sparring_partner_swings_from_within_its_reach() {
        let (mut host, player) = LocalZoneHost::scenario(Scenario::SandboxSpar, 0).unwrap();
        let mut reached = 0;
        let mut short = 0;
        // A fresh fight has no AttackPerformed event. Count each continuous
        // sweep once, and check its actual damage ledger before the next cut.
        for _ in 0..20 {
            let partner = host.sandbox_partner().unwrap();
            let mut cut = None;
            for _ in 0..30 * u64::from(mmorpg_core::TICK_HZ) {
                host.tick().unwrap();
                let zone = host.zone();
                // Shield Bash sweeps the shield arm and can stun without dealing sword damage.
                let swinging = zone
                    .fight_tell(partner)
                    .unwrap()
                    .doing
                    .is_some_and(|(mv, _)| {
                        !matches!(mv, mmorpg_core::sim_fight::MoveRef::Slot { .. })
                    });
                let sweeping = swinging && !zone.fight_skeleton(partner).unwrap().swept.is_empty();
                if sweeping {
                    let landed = zone.fight_hits(partner).iter().any(|hit| {
                        hit.target == mmorpg_core::EntityRef::Player(player) && hit.amount > 0
                    });
                    *cut.get_or_insert(false) |= landed;
                } else if let Some(landed) = cut.take() {
                    if landed {
                        reached += 1;
                    } else {
                        short += 1;
                    }
                }
                if reached >= 20 || zone.player_is_alive(player) != Some(true) {
                    break;
                }
            }
            if reached >= 20 {
                break;
            }
            host.reset_sandbox().unwrap();
        }
        assert!(
            reached >= 20 && short <= 2,
            "{reached} swings reached the trainee, {short} fell short"
        );
    }

    /// In a fight by the fresh rules the sparring partner fights through the bot brain with the
    /// items and skill its setup names, and a bot plays the trainee when the fight asks for it
    /// (#1906, #1908): its commands are the page's to submit as the trainee's. Two bots fight
    /// until one is down, both land blows, and the recording holds what both sent.
    #[test]
    fn two_bots_fight_a_fresh_sandbox_fight_to_its_end() {
        let (mut host, player) = LocalZoneHost::scenario(Scenario::FreshWarden, 3).unwrap();
        assert!(!host.sandbox_bot_plays() && host.sandbox_bot_commands().is_empty());
        // The trainee keeps its starter sword and buckler; the partner takes the Outpost
        // Greatsword (item 35) in both hands.
        host.set_sandbox_fight(
            Fight::parse(
                r#"{"opponents":[],"fresh":true,"bot":"expert",
                "partner":{"className":"warden","level":6,"gear":"standard","mainHand":35,
                "skill":{"reactMs":450,"aimTenths":80,"dodgePercent":15,"thinkMs":300,"witsPercent":40},
                "behaviour":"spar","distance":800,"bearing":0}}"#,
            )
            .unwrap(),
        )
        .unwrap();
        let partner = host.sandbox_partner().unwrap();
        let held = |id| {
            let arms = host.zone().fight_view(id).unwrap().arms;
            (arms.weapon.map(mmorpg_core::FightWeapon::name), arms.shield)
        };
        assert_eq!(held(partner), (Some("greatsword"), false));
        assert_eq!(held(player), (Some("sword"), true));
        assert!(host.sandbox_bot_plays());
        let mut sequence = *host.last_sequences.get(&player).unwrap();
        let mut dealt = [0_u32; 2];
        let mut ticks = 0;
        let alive = |host: &LocalZoneHost, id| host.zone().player_is_alive(id) == Some(true);
        while alive(&host, player) && alive(&host, partner) {
            assert!(ticks < 90 * u32::from(mmorpg_core::TICK_HZ), "{dealt:?}");
            for command in host.sandbox_bot_commands() {
                sequence += 1;
                assert_eq!(
                    host.submit(player, sequence, &command).unwrap(),
                    SubmitOutcome::Applied
                );
            }
            host.tick().unwrap();
            ticks += 1;
            for (index, id) in [player, partner].into_iter().enumerate() {
                dealt[index] += host
                    .zone()
                    .fight_hits(id)
                    .iter()
                    .map(|hit| hit.amount)
                    .sum::<u32>();
            }
        }
        assert!(dealt[0] > 0 && dealt[1] > 0, "{dealt:?}");
        let recording = host.sandbox_recording().unwrap();
        for id in [player, partner] {
            assert!(
                recording
                    .commands
                    .iter()
                    .any(|command| command.player == id),
                "player {id}'s commands are recorded"
            );
        }
        // An idle partner sends nothing, and a fight by the earlier rules has no bots.
        host.set_sandbox_fight(
            Fight::parse(
                r#"{"opponents":[],"fresh":true,
                "partner":{"className":"ranger","level":6,"gear":"standard","behaviour":"idle","distance":800,"bearing":0}}"#,
            )
            .unwrap(),
        )
        .unwrap();
        host.tick().unwrap();
        assert!(!host.sandbox_bot_plays());
        assert!(host.sandbox_recording().unwrap().commands.is_empty());
        assert!(Fight::parse(r#"{"opponents":[],"partner":null,"bot":"expert"}"#).is_err());
        assert!(
            Fight::parse(r#"{"opponents":[],"partner":null,"fresh":true,"bot":"master"}"#).is_err()
        );
    }

    /// A trainee in the yard asks for the sandbox (#1783): it fights a sparring Warden and a wolf
    /// there, a reset starts the same fight again, and leaving returns the record that entered
    /// to the yard, whatever the sandbox did.
    #[test]
    fn a_trainee_enters_the_sandbox_spars_and_leaves_unchanged() {
        let content = hosted_content();
        let yard = content.training_yard().unwrap();
        let centre = [
            (yard.min[0] + yard.max[0]) / 2,
            (yard.min[2] + yard.max[2]) / 2,
        ];
        let record = crate::scenario::fresh_record(
            &content,
            ClassChoice {
                class: mmorpg_core::PlayerClass::Warden,
                sex: mmorpg_core::Sex::Female,
            },
            6,
            "sandbox-trainee",
            (centre, 0),
        )
        .unwrap();
        let (mut host, player) = LocalZoneHost::with_ephemeral(content, &record).unwrap();
        let wolf = sandbox_zone::opponent_templates()
            .into_iter()
            .find(|(_, name, _)| name == "Timber Wolf")
            .unwrap()
            .0;
        host.fight = Fight::parse(&format!(
            r#"{{"opponents":[{{"template":{},"level":4,"count":1,"distance":1500,"bearing":40}}],
            "partner":{{"className":"warden","level":6,"gear":"standard","behaviour":"spar","distance":600,"bearing":0}}}}"#,
            wolf.get()
        ))
        .unwrap();
        let entered = host
            .zone
            .capture_character(player, CharacterId::new("local-character").unwrap())
            .unwrap();
        let enter = encode_command(ZoneCommand::Training(
            mmorpg_core::training::Control::EnterSandbox,
        ));
        // The projected weapon mode (#1838): drawn, apart from being in combat.
        let mode = |host: &LocalZoneHost, id: PlayerId| {
            let viewer = decode_snapshot(&host.projection(id).unwrap())
                .unwrap()
                .viewer;
            (viewer.weapon_drawn, viewer.in_combat)
        };
        assert_eq!(
            mode(&host, player),
            (false, false),
            "the yard starts sheathed"
        );
        host.submit(player, 1, &enter).unwrap();
        host.tick().unwrap();
        assert_eq!(host.zone_id(), sandbox_zone::ZONE_ID);
        let partner = host.sandbox_partner().unwrap();
        // Both fighters start combat-ready from the first snapshot, without threat.
        let start = host.sandbox_recording().unwrap().start;
        let start = mmorpg_protocol::decode_canonical_snapshot(&start).unwrap();
        assert!(
            start
                .players
                .iter()
                .all(|fighter| fighter.combat.weapon_drawn)
        );
        assert_eq!(mode(&host, player), (true, false));
        assert!(mode(&host, partner).0);
        // The trainee may still sheathe as anywhere.
        host.submit(
            player,
            2,
            &encode_command(ZoneCommand::SetWeaponDrawn(false)),
        )
        .unwrap();
        host.tick().unwrap();
        assert!(!mode(&host, player).0);
        host.reset_sandbox().unwrap();
        assert!(mode(&host, player).0, "a reset readies the trainee again");
        assert!(mode(&host, host.sandbox_partner().unwrap()).0);
        host.set_sandbox_fight(host.fight.clone()).unwrap();
        assert!(mode(&host, player).0, "so does changing the fight");
        let partner = host.sandbox_partner().unwrap();
        for _ in 0..120 {
            host.tick().unwrap();
        }
        let (moved, _) = host.zone.player_motion(partner).unwrap();
        assert!(
            (moved[2] - (sandbox_zone::START[1] - 600) as f32).abs() > 100.0,
            "the sparring partner closes in: {moved:?}"
        );
        // A reset starts the same fight: the same creatures at tick 0, run alike.
        let run = |host: &mut LocalZoneHost| {
            host.reset_sandbox().unwrap();
            for _ in 0..60 {
                host.tick().unwrap();
            }
            host.zone.snapshot().unwrap().creatures
        };
        assert_eq!(run(&mut host), run(&mut host));

        let leave = encode_command(ZoneCommand::Training(
            mmorpg_core::training::Control::LeaveSandbox,
        ));
        host.submit(player, 3, &leave).unwrap();
        host.tick().unwrap();
        assert_eq!(host.zone_id(), LOCAL_ZONE_ID);
        assert_eq!(host.sandbox_partner(), None);
        assert!(
            !mode(&host, player).0,
            "the yard gets the sheathed trainee back"
        );
        let back = host
            .zone
            .capture_character(player, CharacterId::new("local-character").unwrap())
            .unwrap();
        assert_eq!(back.experience, entered.experience);
        assert_eq!(back.health, entered.health);
        assert!(host.zone.in_training_yard(player));
    }

    #[test]
    fn a_roll_into_a_depths_strip_does_not_end_the_visit() {
        let roll = |host: &mut LocalZoneHost, player, facing| {
            let turn = ZoneCommand::Move {
                forward: 0,
                strafe: 0,
                facing,
            };
            for (sequence, command) in [(1, turn), (2, ZoneCommand::Roll)] {
                host.submit(player, sequence, &encode_command(command))
                    .unwrap();
            }
            host.tick().unwrap();
        };
        // Toward the wall behind each strip, so the roll ends inside it.
        let (mut host, player) = LocalZoneHost::scenario(Scenario::RedbrandDepths, 0).unwrap();
        roll(&mut host, player, 16_384);
        assert_eq!(host.zone_id(), LOCAL_ZONE_ID, "it is still rolling");

        let (mut host, player) = LocalZoneHost::scenario(Scenario::RedbrandDepths, 0).unwrap();
        host.tick().unwrap();
        let exit = redbrand_depths::content().handoff_corridors()[0].crossing;
        let middle = (exit.min[0] + exit.max[0]) as f32 / 2.0;
        teleport(&mut host, player, [middle, 90.0, 0.0]);
        roll(&mut host, player, 49_152);
        assert!(is_depths_zone(host.zone_id()), "it is still rolling");
        for _ in 0..mmorpg_core::TICK_HZ {
            host.tick().unwrap();
        }
        assert_eq!(host.zone_id(), LOCAL_ZONE_ID, "it left once the roll ended");
    }

    #[test]
    fn a_qualified_character_enters_the_depths_and_walks_back_out() {
        let (mut host, player) = LocalZoneHost::scenario(Scenario::RedbrandDepths, 0).unwrap();
        assert_eq!(host.zone_id(), LOCAL_ZONE_ID);
        host.tick().unwrap();
        assert!(
            is_depths_zone(host.zone_id()),
            "the first tick in the strip enters a private run"
        );
        assert!(host.zone().fight_view(player).is_some());
        assert!(
            host.zone()
                .content()
                .foe(redbrand_depths::THORN_TEMPLATE)
                .is_some()
        );
        let run = host.zone().depths_run().unwrap();
        assert_eq!(run.profile(), 1);
        let run_id = run.run_id;
        assert!(
            decode_snapshot(&host.projection(player).unwrap())
                .unwrap()
                .zone_id
                == host.zone_id()
        );

        // The exit corridor's strip returns the character to the public cave's mouth.
        let exit = redbrand_depths::content().handoff_corridors()[0];
        teleport(
            &mut host,
            player,
            [
                (exit.crossing.min[0] + exit.crossing.max[0]) as f32 / 2.0,
                90.0,
                0.0,
            ],
        );
        host.tick().unwrap();
        assert_eq!(host.zone_id(), LOCAL_ZONE_ID);
        let snapshot = host.zone().snapshot().unwrap();
        assert!(snapshot.players[0].position[0] > 6_000.0);

        // The directory holds the run while it is unfinished: walking back in resumes it.
        let floor = (mmorpg_greyhaven::greyhaven_vale::cave::GREYFANG.floor_y + 90) as f32;
        teleport(&mut host, player, [7_890.0, floor, -13_620.0]);
        host.tick().unwrap();
        assert!(is_depths_zone(host.zone_id()));
        assert_eq!(host.zone().depths_run().unwrap().run_id, run_id);
    }

    #[test]
    fn the_boss_review_starts_at_thorns_door_and_weakens_him_once() {
        let (mut host, _player) = LocalZoneHost::scenario(Scenario::RedbrandThorn, 0).unwrap();
        host.tick().unwrap();
        assert!(is_depths_zone(host.zone_id()));
        assert_eq!(
            host.zone().depths_run().unwrap().cleared,
            BTreeSet::from([0, 1, 2])
        );
        let thorn = |host: &LocalZoneHost| {
            host.zone()
                .snapshot()
                .unwrap()
                .creatures
                .into_iter()
                .find(|creature| {
                    creature.creature_id == redbrand_depths::THORN
                        && creature.life == mmorpg_core::CreatureLife::Alive
                })
                .map(|creature| creature.health)
        };
        for _ in 0..200 {
            if thorn(&host).is_some() {
                break;
            }
            host.tick().unwrap();
        }
        assert_eq!(thorn(&host), Some(REVIEW_BOSS_HEALTH));
        assert!(!host.review.weaken_boss, "weakened once");
    }

    #[test]
    fn an_unqualified_character_is_refused_at_the_threshold() {
        let mut host = LocalZoneHost::new().unwrap();
        let player = join_as(&mut host, 0, 1);
        for _ in 0..3 {
            host.tick().unwrap();
        }
        teleport(
            &mut host,
            player,
            [
                7_890.0,
                (mmorpg_greyhaven::greyhaven_vale::cave::GREYFANG.floor_y + 90) as f32,
                -13_620.0,
            ],
        );
        host.tick().unwrap();
        assert_eq!(
            host.zone_id(),
            LOCAL_ZONE_ID,
            "no run for a character without Garrick"
        );
        // The notice lands in the next tick's events and the character is not asked again.
        host.tick().unwrap();
        assert!(
            host.zone()
                .snapshot_for_player(player)
                .unwrap()
                .events
                .iter()
                .any(|event| matches!(
                    event,
                    mmorpg_core::ZoneEvent::Error {
                        code: ErrorCode::DepthsLocked,
                        ..
                    }
                ))
        );
    }

    #[test]
    fn selection_preview_uses_the_saved_position_class_and_look() {
        let mut host = LocalZoneHost::new().unwrap();
        let viewer = join_as(&mut host, 0, 1);
        host.tick().unwrap();
        let checkpoint = host.world_checkpoint().unwrap();
        let mut record = host
            .zone
            .capture_character(viewer, CharacterId::new("selected").unwrap())
            .unwrap();
        record.location.position[0] += 500;
        record.location.facing = 12345;
        record.appearance.hair = mmorpg_core::HairStyle::Bald;
        let other = ClassChoice {
            class: mmorpg_core::PlayerClass::Ranger,
            sex: mmorpg_core::Sex::Female,
        };
        let bytes = LocalZoneHost::entry_preview(
            TerrainZone::default(),
            Some(&checkpoint),
            Some(record.clone()),
            other,
            Appearance::DEFAULT,
        )
        .unwrap();
        let preview = mmorpg_protocol::decode_complete_snapshot(&bytes).unwrap();
        assert_eq!(preview.tick, host.current_tick());
        assert_eq!(preview.viewer.class, Some(record.class));
        assert_eq!(preview.entities[0].position, record.location.position);
        assert_eq!(preview.entities[0].facing, record.location.facing);
        assert_eq!(preview.looks[0].look.hair, mmorpg_core::HairStyle::Bald);
    }

    #[test]
    fn a_world_checkpoint_resumes_the_world_without_its_players() {
        let mut host = LocalZoneHost::new().unwrap();
        let player = join_as(&mut host, 0, 1);
        for _ in 0..90 {
            host.tick().unwrap();
        }
        let bytes = host.world_checkpoint().unwrap();
        // Byte for byte the checkpoint of restoring the zone and removing its players (#1003).
        let mut copy = ZoneSimulation::from_snapshot(
            host.zone.snapshot().unwrap(),
            Arc::clone(host.zone.content()),
        )
        .unwrap();
        assert!(copy.remove_player(player));
        assert_eq!(
            bytes,
            encode_canonical_snapshot(&copy.snapshot().unwrap()).unwrap()
        );
        let restored = LocalZoneHost::from_world_checkpoint(&bytes).unwrap();
        assert_eq!(restored.current_tick(), host.current_tick());
        let world = restored.zone.snapshot().unwrap();
        assert!(world.players.is_empty());
        assert_eq!(world.creatures, host.zone.snapshot().unwrap().creatures);
        assert_eq!(restored.world_checkpoint().unwrap(), bytes);
        // The live player is untouched, and a checkpoint is no place for players.
        assert!(host.projection(player).is_ok());
        let live = encode_canonical_snapshot(&host.zone.snapshot().unwrap()).unwrap();
        assert!(LocalZoneHost::from_world_checkpoint(&live).is_err());
        assert!(LocalZoneHost::from_world_checkpoint(&bytes[..bytes.len() - 1]).is_err());
    }

    /// #2117: a world can start in any terrain zone. A character made in Isendale enters on its
    /// spawn, and its record and that zone's checkpoint bring it back where it left, under the
    /// page's one lease holder; the default world stays Greyhaven.
    #[test]
    fn a_world_started_in_isendale_resumes_there() {
        let id = || CharacterId::new("local-character").unwrap();
        let class = ClassChoice {
            class: mmorpg_core::PlayerClass::Warden,
            sex: mmorpg_core::Sex::Male,
        };
        let holder = |zone_epoch| LeaseHolder {
            zone_id: LOCAL_ZONE_ID,
            zone_epoch,
        };
        let start = TerrainZone::Isendale;
        let mut store = CharacterStore::new(mmorpg_characters::MemoryEntries::default());
        let mut host = LocalWorldBuild::fresh(start, 7).unwrap().finish().unwrap();
        assert_eq!(host.zone_id(), start.id());
        assert_eq!(host.content_revision(), start.content().revision());
        let player = host
            .enter_with_appearance(&mut store, id(), class, Appearance::DEFAULT, holder(1))
            .unwrap();
        let spawn = own_position(&host, player);
        assert_eq!([spawn[0], spawn[2]], start.spawn_grid().origin);
        for sequence in 1..40 {
            host.submit(player, sequence, &run(EAST)).unwrap();
            host.tick().unwrap();
        }
        let left = own_position(&host, player);
        assert!(left[0] > spawn[0] + 300, "it walked: {spawn:?} to {left:?}");
        host.exit(&mut store, player).unwrap();
        let checkpoint = host.world_checkpoint().unwrap();
        let record = store.committed(&id()).unwrap().unwrap().record;
        assert_eq!(record.location.zone_id, start.id());

        let mut resumed = LocalZoneHost::from_world_checkpoint(&checkpoint).unwrap();
        assert_eq!(resumed.zone_id(), start.id());
        assert_eq!(resumed.current_tick(), host.current_tick());
        let player = resumed
            .enter_with_appearance(&mut store, id(), class, Appearance::DEFAULT, holder(2))
            .unwrap();
        assert_eq!(own_position(&resumed, player), left);

        // The entry preview rehearses that zone, and never another zone's checkpoint.
        let preview = |checkpoint: Option<&[u8]>| {
            let bytes = LocalZoneHost::entry_preview(
                start,
                checkpoint,
                Some(record.clone()),
                class,
                Appearance::DEFAULT,
            )
            .unwrap();
            mmorpg_protocol::decode_complete_snapshot(&bytes).unwrap()
        };
        let greyhaven = LocalZoneHost::new().unwrap();
        assert_eq!(greyhaven.zone_id(), LOCAL_ZONE_ID);
        assert_eq!(preview(Some(&checkpoint)).tick, host.current_tick());
        let other = preview(Some(&greyhaven.world_checkpoint().unwrap()));
        assert_eq!(other.zone_id, start.id());
        assert_eq!(other.entities[0].position, left);
    }

    /// The local world built in steps (#1919) is the world built at once, byte for byte in its
    /// canonical snapshot, fresh and from a checkpoint, and both play on alike.
    #[test]
    fn a_world_built_in_steps_is_the_world_built_at_once() {
        let canonical = |host: &LocalZoneHost| {
            encode_canonical_snapshot(&host.zone.snapshot().unwrap()).unwrap()
        };
        let stepped = |mut build: LocalWorldBuild, colliders: usize| {
            let mut steps = 1;
            while !build.step(colliders).unwrap() {
                steps += 1;
            }
            assert!(steps > 2, "the build took {steps} steps");
            build.finish().unwrap()
        };
        let play = |host: &mut LocalZoneHost| {
            let player = join_as(host, 0, 1);
            for sequence in 2..32 {
                host.submit(player, sequence, &run(EAST)).unwrap();
                host.tick().unwrap();
                host.tick().unwrap();
            }
            player
        };
        let mut at_once = LocalZoneHost::with_world_seed(7).unwrap();
        let mut in_steps = stepped(
            LocalWorldBuild::fresh(TerrainZone::default(), 7).unwrap(),
            37,
        );
        assert_eq!(canonical(&in_steps), canonical(&at_once));
        let player = play(&mut at_once);
        assert_eq!(play(&mut in_steps), player);
        assert_eq!(canonical(&in_steps), canonical(&at_once));
        assert!(at_once.zone.content().definition().colliders().len() > 1_000);

        let checkpoint = at_once.world_checkpoint().unwrap();
        let mut restored = LocalZoneHost::from_world_checkpoint(&checkpoint).unwrap();
        let mut restored_in_steps = stepped(
            LocalWorldBuild::from_checkpoint(&checkpoint).unwrap(),
            1_000,
        );
        assert_eq!(canonical(&restored_in_steps), canonical(&restored));
        assert_eq!(play(&mut restored_in_steps), play(&mut restored));
        assert_eq!(canonical(&restored_in_steps), canonical(&restored));
    }

    #[test]
    fn hosts_the_same_zone_and_content_as_the_network_zone_host() {
        let matches = build_zone_matches([LOCAL_ZONE_ID]).unwrap();
        let (_, network) = &matches[0];
        let host = LocalZoneHost::new().unwrap();
        assert_eq!(host.zone_id(), network.zone().zone_id());
        assert_eq!(hosted_content().definition(), network.zone().definition());
        assert_eq!(hosted_content().as_ref(), network.zone().content().as_ref());
        assert_eq!(host.content_revision(), network.zone().content().revision());
    }

    #[test]
    fn join_move_and_jump_drive_the_shared_simulation() {
        let mut host = LocalZoneHost::new().unwrap();
        let player = host.join().unwrap();
        assert_eq!(player, 1);
        let spawn = own_position(&host, player);
        assert_eq!(
            host.submit(player, 1, &run(EAST)),
            Ok(SubmitOutcome::Applied)
        );
        for _ in 0..10 {
            host.tick().unwrap();
        }
        let moved = own_position(&host, player);
        assert!(moved[0] > spawn[0], "facing east runs toward +X");
        assert_eq!(moved[2], spawn[2]);

        assert_eq!(
            host.submit(player, 2, &encode_command(ZoneCommand::Jump)),
            Ok(SubmitOutcome::Applied)
        );
        host.tick().unwrap();
        assert!(
            own_position(&host, player)[1] > moved[1],
            "a grounded jump rises"
        );
        assert_eq!(host.current_tick(), 11);
    }

    #[test]
    fn session_rules_match_the_network_runtime() {
        let mut local = LocalZoneHost::new().unwrap();
        let mut network = network(120);
        let lease = network
            .admit(ReconnectToken([1; RECONNECT_TOKEN_BYTES]))
            .unwrap();
        let player = local.join().unwrap();
        assert_eq!(player, lease.player_id, "both hosts issue player 1 first");

        let malformed = [2, 1, 2, 0, 0, 0];
        let cases: [(u32, Vec<u8>); 6] = [
            (0, run(EAST)),
            (3, run(EAST)),
            (3, run(0)),
            (2, run(0)),
            (4, malformed.to_vec()),
            (5, encode_command(ZoneCommand::Jump)),
        ];
        for (sequence, payload) in cases {
            let network_outcome =
                network.submit_command(lease.player_id, lease.connection_epoch, sequence, &payload);
            let local_outcome = local.submit(player, sequence, &payload);
            match (network_outcome, local_outcome) {
                (Ok(CommandOutcome::Applied), Ok(SubmitOutcome::Applied))
                | (Ok(CommandOutcome::IgnoredStale), Ok(SubmitOutcome::IgnoredStale))
                | (Err(RuntimeError::InvalidSequence), Err(LocalZoneError::InvalidSequence))
                | (Err(RuntimeError::Simulation(_)), Err(LocalZoneError::Command(_))) => {}
                (network, local) => {
                    panic!("sequence {sequence}: network {network:?} but local {local:?}")
                }
            }
        }
        for _ in 0..12 {
            network.advance_tick().unwrap();
            local.tick().unwrap();
            assert_eq!(
                network.snapshot_for(lease.player_id).unwrap().payload,
                local.projection(player).unwrap(),
                "identical projection bytes at tick {}",
                local.current_tick()
            );
        }
    }

    /// Targeting and attack intents, including refused ones, produce the
    /// same projection bytes (events included) on both hosts.
    #[test]
    fn combat_intents_project_identically_on_both_hosts() {
        use mmorpg_core::{EntityRef, NpcId};
        let mut local = LocalZoneHost::new().unwrap();
        let mut network = network(120);
        let lease = network
            .admit(ReconnectToken([4; RECONNECT_TOKEN_BYTES]))
            .unwrap();
        let player = local.join().unwrap();
        assert!(local.zone().fight_view(player).is_some());
        let commands = [
            ZoneCommand::Fight {
                input: mmorpg_core::FightInput::Basic,
                aim: mmorpg_core::FightAim { yaw: 0, pitch: 0 },
            },
            ZoneCommand::Fight {
                input: mmorpg_core::FightInput::BasicUp,
                aim: mmorpg_core::FightAim { yaw: 0, pitch: 0 },
            },
            ZoneCommand::Swing {
                facing: 0,
                aim: None,
            },
            ZoneCommand::SelectTarget(Some(EntityRef::Npc(NpcId::new(1)))),
            ZoneCommand::Swing {
                facing: 0,
                aim: None,
            },
            ZoneCommand::ReleaseSpirit,
            ZoneCommand::SelectTarget(None),
        ];
        for (sequence, command) in (1..).zip(commands) {
            let payload = encode_command(command);
            assert_eq!(
                network.submit_command(lease.player_id, lease.connection_epoch, sequence, &payload),
                Ok(CommandOutcome::Applied)
            );
            assert_eq!(
                local.submit(player, sequence, &payload),
                Ok(SubmitOutcome::Applied)
            );
        }
        for _ in 0..30 {
            network.advance_tick().unwrap();
            local.tick().unwrap();
            assert_eq!(
                network.snapshot_for(lease.player_id).unwrap().payload,
                local.projection(player).unwrap()
            );
        }
        let first = decode_snapshot(&local.projection(player).unwrap()).unwrap();
        assert_eq!(first.viewer.target, None);
        assert!(first.events.is_empty(), "events last one tick");
    }

    /// A step of `scenarios/bots/browser-local-session.toml`.
    enum SessionStep {
        Join,
        Command(ZoneCommand),
        Leave,
    }

    /// Replays the browser demo's scripted session against both hosts. While
    /// the player is joined, every projection must be byte-identical. Leaving
    /// differs by design: the local host removes the unit at once, the network
    /// host only after reconnect grace, so nothing is compared while away.
    #[test]
    fn browser_local_session_projections_match_the_network_runtime() {
        const GRACE_TICKS: u64 = 6;
        const TICKS: u64 = 108;
        let intent = |forward, strafe| ZoneCommand::Move {
            forward,
            strafe,
            facing: EAST,
        };
        let steps = [
            (0, SessionStep::Join),
            (0, SessionStep::Command(intent(1, 0))),
            (20, SessionStep::Command(ZoneCommand::Jump)),
            (40, SessionStep::Command(intent(0, 1))),
            (60, SessionStep::Command(intent(0, 0))),
            (88, SessionStep::Leave),
            (100, SessionStep::Join),
        ];
        let mut local = LocalZoneHost::new().unwrap();
        let mut network = network(GRACE_TICKS);
        let mut tokens = 0_u8;
        let mut session = None;
        let mut sequence = 0_u32;
        let mut compared = Vec::new();
        let mut steps = steps.into_iter().peekable();
        for tick in 0..TICKS {
            while let Some((_, step)) = steps.next_if(|(at, _)| *at == tick) {
                match step {
                    SessionStep::Join => {
                        tokens += 1;
                        let lease = network
                            .admit(ReconnectToken([tokens; RECONNECT_TOKEN_BYTES]))
                            .unwrap();
                        assert_eq!(local.join().unwrap(), lease.player_id);
                        session = Some(lease);
                        sequence = 0;
                    }
                    SessionStep::Command(command) => {
                        let lease = session.unwrap();
                        sequence += 1;
                        let payload = encode_command(command);
                        assert_eq!(
                            network.submit_command(
                                lease.player_id,
                                lease.connection_epoch,
                                sequence,
                                &payload
                            ),
                            Ok(CommandOutcome::Applied)
                        );
                        assert_eq!(
                            local.submit(lease.player_id, sequence, &payload),
                            Ok(SubmitOutcome::Applied)
                        );
                    }
                    SessionStep::Leave => {
                        let lease = session.take().unwrap();
                        assert!(network.disconnect(lease.player_id, lease.connection_epoch));
                        assert!(local.leave(lease.player_id));
                    }
                }
            }
            network.advance_tick().unwrap();
            assert_eq!(local.tick().unwrap(), tick + 1);
            if let Some(lease) = session {
                assert_eq!(
                    network.snapshot_for(lease.player_id).unwrap().payload,
                    local.projection(lease.player_id).unwrap(),
                    "identical projection bytes for player {} at tick {}",
                    lease.player_id,
                    tick + 1
                );
                compared.push((lease.player_id, tick + 1));
            }
        }
        assert!(steps.next().is_none(), "every scripted step ran");
        let expected: Vec<_> = (1..=88)
            .map(|tick| (1, tick))
            .chain((101..=TICKS).map(|tick| (2, tick)))
            .collect();
        assert_eq!(
            compared, expected,
            "compared the first session and the re-entered one"
        );
    }

    #[test]
    fn unknown_players_and_left_players_fail_closed() {
        let mut host = LocalZoneHost::new().unwrap();
        assert_eq!(
            host.submit(7, 1, &run(0)),
            Err(LocalZoneError::UnknownPlayer(7))
        );
        assert_eq!(host.projection(7), Err(LocalZoneError::UnknownPlayer(7)));
        let first = host.join().unwrap();
        assert!(host.leave(first));
        assert!(!host.leave(first), "leaving twice changes nothing");
        assert_eq!(
            host.projection(first),
            Err(LocalZoneError::UnknownPlayer(first))
        );
        assert_eq!(
            host.submit(first, 1, &run(0)),
            Err(LocalZoneError::UnknownPlayer(first))
        );
        let second = host.join().unwrap();
        assert_eq!(second, first + 1, "IDs are never reused");
        let snapshot = decode_snapshot(&host.projection(second).unwrap()).unwrap();
        assert_eq!(
            snapshot
                .entities
                .iter()
                .filter(|entity| entity.kind == EntityKind::Player)
                .map(|entity| entity.id)
                .collect::<Vec<_>>(),
            [second],
            "the departed unit is gone"
        );
    }

    #[test]
    fn malformed_commands_change_nothing() {
        let mut host = LocalZoneHost::new().unwrap();
        let player = host.join().unwrap();
        let before = host.projection(player).unwrap();
        for payload in [
            &[][..],
            &[1, 1, 1, 0],
            &[2, 9],
            &[2, 2, 0],
            &[2, 1, 0, 0, 0],
        ] {
            assert!(matches!(
                host.submit(player, 1, payload),
                Err(LocalZoneError::Command(_))
            ));
        }
        assert_eq!(host.projection(player).unwrap(), before);
        assert_eq!(host.submit(player, 1, &run(0)), Ok(SubmitOutcome::Applied));
    }

    #[test]
    fn projections_are_player_scoped_not_canonical() {
        let mut host = LocalZoneHost::new().unwrap();
        let player = host.join().unwrap();
        let bytes = host.projection(player).unwrap();
        assert!(decode_snapshot(&bytes).is_ok());
        assert!(
            mmorpg_protocol::decode_canonical_snapshot(&bytes).is_err(),
            "canonical recovery state never reaches the browser"
        );
    }

    /// The sheets filled the budget every tick and a boulder ranked behind every foe, so the
    /// loose boulder on the Redbrand quarry's spur was never drawn.
    #[test]
    fn a_client_that_holds_its_sheets_receives_more_units_and_the_boulder_beside_it() {
        use mmorpg_core::EntityKind;
        let (host, player) = LocalZoneHost::scenario(Scenario::BoulderTrap, 7).unwrap();
        let mut client = mmorpg_protocol::SnapshotDecoder::new();
        let first = client.decode(&host.projection(player).unwrap()).unwrap();
        let bytes = host
            .projection_acknowledged(player, client.revisions())
            .unwrap();
        let second = client.decode(&bytes).unwrap();
        let nearest = &second.entities[1];
        assert_eq!((nearest.kind, nearest.id), (EntityKind::Creature, 925));
        assert!(second.entities.len() > first.entities.len());
        assert_eq!(second.inventory, first.inventory);
        assert_eq!(second.quests, first.quests);
    }

    /// The rares' review spots (#1388) start a Warden within sight of each rare.
    #[test]
    fn the_rare_review_spots_start_in_sight_of_their_rare() {
        use mmorpg_core::{CreatureId, EntityRef};
        for (name, rare) in [("ironback", 3_300), ("redbrand-deserter", 3_301)] {
            let scenario = Scenario::from_name(name).unwrap();
            let (host, player) = LocalZoneHost::scenario(scenario, 0).unwrap();
            let view = decode_snapshot(&host.projection(player).unwrap()).unwrap();
            assert_eq!(view.viewer.level, 6, "{name}");
            assert!(
                view.entities
                    .iter()
                    .any(|unit| unit.entity() == EntityRef::Creature(CreatureId::new(rare))),
                "{name}: the rare is in view"
            );
        }
    }

    /// The review spot for the Rogue's three-enemy fight (#949): walking east pulls exactly the
    /// quarry camp's three west bandits, and on the authored ground a Gouge on the nearest and
    /// a circle round another's side land a flanking Sinister Strike.
    #[test]
    fn the_rogue_redbrands_pull_three_bandits_and_a_circle_flanks_one() {
        use mmorpg_core::{CreatureAi, CreatureId, EntityRef, ZoneEvent, ability::ids};
        assert_eq!(
            Scenario::from_name("rogue-redbrands"),
            Some(Scenario::RogueRedbrands)
        );
        let (mut host, player) = LocalZoneHost::scenario(Scenario::RogueRedbrands, 0).unwrap();
        let start = own_position(&host, player);
        assert_eq!([start[0], start[2]], [-2_900, -10_850]);
        let viewer = decode_snapshot(&host.projection(player).unwrap())
            .unwrap()
            .viewer;
        assert_eq!(viewer.level, 8);
        assert_eq!(viewer.resource.map(|resource| resource.value), Some(100));

        let mut sequence = 0;
        let mut send = |host: &mut LocalZoneHost, command: ZoneCommand| {
            sequence += 1;
            host.submit(player, sequence, &encode_command(command))
                .unwrap();
        };
        let engaged = |host: &LocalZoneHost| -> BTreeSet<u32> {
            host.zone()
                .snapshot()
                .unwrap()
                .creatures
                .iter()
                .filter(|creature| creature.ai == CreatureAi::Engaged)
                .map(|creature| creature.creature_id.get())
                .collect()
        };
        // The bearing and XZ distance from the Rogue to `id` in its projection.
        let aim = |host: &LocalZoneHost, id: u32| -> (u16, i64) {
            let view = host.zone().snapshot_for_player(player).unwrap();
            let at = |entity: EntityRef| {
                view.entities
                    .iter()
                    .find(|unit| unit.entity() == entity)
                    .unwrap()
                    .position
            };
            let (me, them) = (
                at(EntityRef::Player(player)),
                at(EntityRef::Creature(CreatureId::new(id))),
            );
            let (dx, dz) = (them[0] - me[0], them[2] - me[2]);
            (
                mmorpg_core::trig::yaw_from_vector(dx, dz).unwrap_or(0),
                i64::from(dx).pow(2) + i64::from(dz).pow(2),
            )
        };
        let on_flank = |host: &LocalZoneHost, id: u32| {
            let facing = host
                .zone()
                .snapshot()
                .unwrap()
                .creatures
                .iter()
                .find(|creature| creature.creature_id.get() == id)
                .unwrap()
                .facing;
            mmorpg_core::flanks(facing, aim(host, id).0.wrapping_add(2 * EAST))
        };
        let stand = |facing| ZoneCommand::Move {
            forward: 0,
            strafe: 0,
            facing,
        };

        // Walk east until the camp notices, then let the trio close in.
        send(
            &mut host,
            ZoneCommand::Move {
                forward: 1,
                strafe: 0,
                facing: EAST,
            },
        );
        let mut walked = 0;
        while engaged(&host).is_empty() {
            assert!(walked < 300, "the camp never noticed the Rogue");
            host.tick().unwrap();
            walked += 1;
        }
        send(&mut host, stand(EAST));
        for _ in 0..90 {
            host.tick().unwrap();
        }
        assert_eq!(engaged(&host), BTreeSet::from([401, 403, 411]));

        // Gouge the nearest bandit, the one in the way.
        let mut trio: Vec<u32> = engaged(&host).into_iter().collect();
        trio.sort_by_key(|&id| aim(&host, id).1);
        let blocker = trio[0];
        // The Rogue's slots of Gouge and Sinister Strike (`content/fight/classes/rogue.json`).
        let slot = |slot: u8, yaw: u16| ZoneCommand::Fight {
            input: mmorpg_core::FightInput::Ability(slot),
            aim: mmorpg_core::FightAim { yaw, pitch: 0 },
        };
        let stunned = |host: &LocalZoneHost| {
            let state = host.zone().snapshot().unwrap();
            let mut creatures = state.creatures.iter();
            let held = creatures.find(|creature| creature.creature_id.get() == blocker);
            let auras = &held.unwrap().abilities.auras;
            auras.iter().any(|aura| aura.ability == ids::GOUGE)
        };
        let facing = aim(&host, blocker).0;
        send(&mut host, slot(0, facing));
        let mut waited = 0;
        while !stunned(&host) {
            assert!(waited < 120, "the Gouge never landed");
            host.tick().unwrap();
            waited += 1;
        }
        // Circle it while the Gouge holds it, until the Rogue stands on its flank: a bandit on
        // its feet turns faster than anyone runs round it. A way round blocked by another turns
        // back.
        let target = blocker;
        let mut circled = 0;
        let (mut strafe, mut was) = (1, [0.0, 0.0]);
        while !on_flank(&host, target) {
            assert!(circled < 180, "circling never reached the flank");
            let (facing, distance) = aim(&host, target);
            if circled % 15 == 0 {
                let at = host.zone().snapshot().unwrap().players[0].position;
                if circled > 0 && (at[0] - was[0]).hypot(at[2] - was[1]) < 15.0 {
                    strafe = -strafe;
                }
                was = [at[0], at[2]];
            }
            let forward = match distance.isqrt() {
                ..=90 => -1,
                91..=115 => 0,
                _ => 1,
            };
            send(
                &mut host,
                ZoneCommand::Move {
                    forward,
                    strafe,
                    facing,
                },
            );
            host.tick().unwrap();
            circled += 1;
        }
        let facing = aim(&host, target).0;
        send(&mut host, stand(facing));
        send(&mut host, slot(1, facing));
        let mut flanked = false;
        for _ in 0..90 {
            host.tick().unwrap();
            flanked |= host
                .zone()
                .snapshot_for_player(player)
                .unwrap()
                .events
                .iter()
                .any(|event| {
                    matches!(*event, ZoneEvent::Flanked { target: hit, .. }
                    if hit == EntityRef::Creature(CreatureId::new(target)))
                });
        }
        assert!(
            flanked,
            "circled {circled} ticks round {target} without a flank"
        );
    }
}
