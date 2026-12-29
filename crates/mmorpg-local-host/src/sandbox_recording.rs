//! Combat sandbox recordings and their playback (#1784, Atlas 5.6.i1784).
//!
//! Every fight in the combat sandbox ([`crate::sandbox`]) is recorded as it is played: the
//! sandbox zone's canonical snapshot when the fight started, every command applied to it (the
//! trainee's and the sparring partner's) with the tick, player and sequence it was applied at,
//! the canonical digest after every tick, and the timeline's markers read from the fighters'
//! events. A [`Recording`] carries the fight and the world seed too, so it names its setup.
//!
//! A [`Replay`] plays a recording back in a second, private sandbox zone: it restores the start
//! and applies the recorded commands through the same zone calls, checking every tick's digest
//! against the recording. It keeps a restore point every [`CHECKPOINT_TICKS`], so seeking
//! backwards restores the nearest one and re-simulates forward; a tick whose digest differs
//! stops playback before it and is reported, never drawn. Memory stays bounded: a digest a tick
//! and a canonical snapshot every five seconds, never every projection.
//!
//! It owns no rules: commands go through `ZoneSimulation::apply_command`, ticks through
//! `advance_tick`, and the host's own sandbox settlement is mirrored exactly (moves refused,
//! except the trainee's leave that ended a recording).
//!
//! Two more ways make a recording (#1785, Atlas 5.6.i1785), both by re-simulating commands
//! through the one [`Recorder`], so their digests and markers are the page's own:
//! - [`open`] reads a [`HeadlessFight`], the start and the bots' commands of a fight the
//!   headless fight lab played (`mmorpg-scenario fight-lab --record`), as a recording, so the
//!   page's *Load* plays it back, inspects it and compares it like a fight fought in the page.
//! - [`rerun`] plays a recording's commands again under an Action Lab configuration
//!   ([`Config`]): a second recording of the same fight that names its configuration, which
//!   its replay applies, to line up beside the first and see where the tuning parts the fight.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;

use mmorpg_core::action::ActionGraph;
use mmorpg_core::rng::{FNV1A, fnv1a};
use mmorpg_core::sandbox::SandboxMove;
use mmorpg_core::{EntityRef, ErrorCode, PlayerId, ZoneContent, ZoneEvent, ZoneSimulation};
use mmorpg_protocol::{
    PROTOCOL_ID, decode_canonical_snapshot, decode_observed_command, encode_canonical_snapshot,
};
use serde::{Deserialize, Serialize};

use crate::lab_experiment::Config;
use crate::sandbox::Fight;

/// The `format` of an exported recording.
pub const RECORDING_FORMAT: &str = "mmorpg-sandbox-recording";
/// The `format` of a headless fight's start and commands (#1785), which [`open`] records.
pub const HEADLESS_FORMAT: &str = "mmorpg-headless-fight";
/// Ticks between a replay's restore points: five seconds.
pub const CHECKPOINT_TICKS: u64 = 5 * mmorpg_core::TICK_HZ as u64;
/// The longest recording: thirty minutes of ticks. A longer fight stops recording there.
pub const MAX_RECORDING_TICKS: u64 = 30 * 60 * mmorpg_core::TICK_HZ as u64;
/// At most this many commands and markers in one recording.
const MAX_COMMANDS: usize = 400_000;
const MAX_MARKERS: usize = 100_000;

/// One command applied to the sandbox zone.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RecordedCommand {
    /// The zone's tick when it was applied; it acts in the next tick.
    pub tick: u64,
    pub player: PlayerId,
    pub sequence: u32,
    /// The command-wire bytes, as hex.
    #[serde(with = "hex_bytes")]
    pub bytes: Vec<u8>,
}

/// One timeline event (#1784): what happened, at which tick, between which units. Rich enough
/// for a per-hit inspector (#1785) to find the decision it stands for.
#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Marker {
    /// The tick whose events held it.
    pub tick: u64,
    /// `hit`, `miss`, `dodge`, `block`, `guard-break`, `absorb`, `clash`, `cast-start`, `cast`,
    /// `interrupt`, `status-on`, `status-off`, `heal`, `death`, `attack`, `flank` or `reward`.
    pub kind: String,
    /// The acting unit, `player:1`, `creature:4`, …
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub amount: Option<u16>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub critical: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ability: Option<u32>,
    /// The rest of the event: an attack's family and contact, a block's lane, an aura's length.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

/// Why a recording stopped.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Ending {
    /// Still recording.
    #[default]
    Live,
    /// The trainee left the sandbox at its last tick.
    Left,
    /// The fight was reset or replaced.
    Reset,
    /// It reached [`MAX_RECORDING_TICKS`].
    Full,
    /// A headless fight ended: a side fell or its time ran out (#1785).
    Over,
}

/// A recorded sandbox fight (#1784), as it is saved and exported.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Recording {
    pub format: String,
    /// The fight it started as and the world seed (decimal): its setup.
    pub fight: Fight,
    pub seed: String,
    /// The sandbox content's revision (16 hex digits) and the command protocol.
    pub content_revision: String,
    pub protocol_id: u32,
    /// The trainee, whose projection playback draws, and its sparring partner.
    pub viewer: PlayerId,
    #[serde(default)]
    pub partner: Option<PlayerId>,
    pub start_tick: u64,
    /// The last recorded tick.
    pub end_tick: u64,
    pub ending: Ending,
    /// The sandbox zone's canonical snapshot at `start_tick`, as hex.
    #[serde(with = "hex_bytes")]
    pub start: Vec<u8>,
    pub commands: Vec<RecordedCommand>,
    /// The canonical digest after each tick from `start_tick` through `end_tick`, 16 hex digits
    /// each, concatenated.
    pub digests: String,
    pub markers: Vec<Marker>,
    /// The Action Lab configuration the fight was played again under ([`rerun`], #1785);
    /// absent for the rules it was fought by. Its replay plays under it too.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub config: Option<Config>,
}

impl Recording {
    /// Parses an exported recording.
    pub fn parse(json: &str) -> Result<Self, String> {
        let recording: Self =
            serde_json::from_str(json).map_err(|error| format!("recording: {error}"))?;
        if recording.format != RECORDING_FORMAT {
            return Err(format!(
                "a {RECORDING_FORMAT} is needed, not {:?}",
                recording.format
            ));
        }
        Ok(recording)
    }

    /// The digest after each tick, oldest first.
    fn digest_list(&self) -> Result<Vec<u64>, String> {
        let text = self.digests.as_bytes();
        if !text.len().is_multiple_of(16) {
            return Err("the recording's digests are malformed".to_owned());
        }
        text.chunks(16)
            .map(|chunk| {
                std::str::from_utf8(chunk)
                    .ok()
                    .and_then(|hex| u64::from_str_radix(hex, 16).ok())
                    .ok_or_else(|| "the recording's digests are malformed".to_owned())
            })
            .collect()
    }
}

fn canonical(zone: &ZoneSimulation) -> Result<Vec<u8>, String> {
    let snapshot = zone.snapshot().map_err(|error| error.to_string())?;
    encode_canonical_snapshot(&snapshot).map_err(|error| format!("{error:?}"))
}

pub(crate) fn unit(entity: EntityRef) -> String {
    let (kind, id) = match entity {
        EntityRef::Player(id) => ("player", id),
        EntityRef::Creature(id) => ("creature", id.get()),
        EntityRef::Npc(id) => ("npc", id.get()),
        EntityRef::Minion(id) => ("minion", id.get()),
    };
    format!("{kind}:{id}")
}

/// The timeline marker of one event, or `None` for one the timeline does not show.
#[must_use]
pub fn marker(tick: u64, event: ZoneEvent) -> Option<Marker> {
    let mut marker = Marker {
        tick,
        kind: String::new(),
        source: None,
        target: None,
        amount: None,
        critical: false,
        ability: None,
        detail: None,
    };
    let pair = |marker: &mut Marker, source: EntityRef, target: EntityRef| {
        marker.source = Some(unit(source));
        marker.target = Some(unit(target));
    };
    let kind = match event {
        ZoneEvent::DamageDealt {
            source,
            target,
            amount,
            critical,
        }
        | ZoneEvent::DamageTaken {
            source,
            target,
            amount,
            critical,
        } => {
            pair(&mut marker, source, target);
            marker.amount = Some(amount);
            marker.critical = critical;
            "hit"
        }
        ZoneEvent::TrapHit { target, amount, .. } => {
            marker.target = Some(unit(target));
            marker.amount = Some(amount);
            "hit"
        }
        ZoneEvent::Miss { source, target } => {
            pair(&mut marker, source, target);
            "miss"
        }
        ZoneEvent::Evade { source, target } => {
            pair(&mut marker, source, target);
            "dodge"
        }
        ZoneEvent::Blocked {
            source,
            target,
            lane,
            amount,
        } => {
            pair(&mut marker, source, target);
            marker.amount = Some(amount);
            marker.detail = Some(format!("{lane:?}"));
            "block"
        }
        ZoneEvent::GuardBroken {
            source,
            target,
            lane,
            ticks,
        } => {
            pair(&mut marker, source, target);
            marker.detail = Some(format!("{lane:?}, guard back in {ticks} ticks"));
            "guard-break"
        }
        ZoneEvent::Absorbed {
            source,
            target,
            amount,
        } => {
            pair(&mut marker, source, target);
            marker.amount = Some(amount);
            "absorb"
        }
        ZoneEvent::Clashed {
            source,
            target,
            kind,
        } => {
            pair(&mut marker, source, target);
            marker.detail = Some(format!("{kind:?}"));
            "clash"
        }
        ZoneEvent::CastStarted {
            source,
            target,
            ability,
            ticks,
        } => {
            marker.source = Some(unit(source));
            marker.target = target.map(unit);
            marker.ability = Some(ability.get());
            marker.detail = Some(format!("{ticks} ticks"));
            "cast-start"
        }
        ZoneEvent::AbilityUsed {
            source,
            target,
            ability,
        } => {
            marker.source = Some(unit(source));
            marker.target = target.map(unit);
            marker.ability = Some(ability.get());
            "cast"
        }
        ZoneEvent::Interrupted {
            source,
            target,
            ability,
        } => {
            marker.source = source.map(unit);
            marker.target = Some(unit(target));
            marker.ability = Some(ability.get());
            "interrupt"
        }
        ZoneEvent::AuraApplied {
            source,
            target,
            ability,
            ticks,
        } => {
            pair(&mut marker, source, target);
            marker.ability = Some(ability.get());
            marker.detail = Some(format!("{ticks} ticks"));
            "status-on"
        }
        ZoneEvent::AuraRemoved {
            source,
            target,
            ability,
        } => {
            pair(&mut marker, source, target);
            marker.ability = Some(ability.get());
            "status-off"
        }
        ZoneEvent::Healed {
            source,
            target,
            ability,
            amount,
        } => {
            pair(&mut marker, source, target);
            marker.ability = Some(ability.get());
            marker.amount = Some(amount);
            "heal"
        }
        ZoneEvent::Died { entity, killer } => {
            marker.source = killer.map(unit);
            marker.target = Some(unit(entity));
            "death"
        }
        ZoneEvent::StrikeBegan {
            source,
            family,
            variant,
            contact,
            ..
        } => {
            marker.source = Some(unit(source));
            marker.detail = Some(format!(
                "{family:?} {variant:?}, contact in {contact} ticks"
            ));
            "attack"
        }
        ZoneEvent::SwingBegan {
            source,
            ability,
            startup,
            active,
            ..
        } => {
            marker.source = Some(unit(source));
            marker.ability = Some(ability.get());
            marker.detail = Some(format!("wind-up {startup} ticks, sweep {active}"));
            "attack"
        }
        ZoneEvent::CreatureAttackBegan {
            source,
            attack,
            contact,
        } => {
            marker.source = Some(unit(source));
            marker.detail = Some(format!("{attack:?}, contact in {contact} ticks"));
            "attack"
        }
        ZoneEvent::Flanked { source, target } => {
            pair(&mut marker, source, target);
            "flank"
        }
        ZoneEvent::StrikeRewarded {
            source,
            reward,
            ticks,
        } => {
            marker.source = Some(unit(source));
            marker.detail = Some(format!("{reward:?} for {ticks} ticks"));
            "reward"
        }
        _ => return None,
    };
    marker.kind = kind.to_owned();
    Some(marker)
}

/// The markers of the tick `zone` just ran, from what `fighters` heard; one each when both
/// heard the same thing (a hit is dealt to one and taken by the other).
fn tick_markers(zone: &ZoneSimulation, fighters: &[PlayerId]) -> Vec<Marker> {
    let tick = zone.current_tick();
    let mut seen = BTreeSet::new();
    let mut markers = Vec::new();
    for &fighter in fighters {
        if let Some(tell) = zone.fight_tell(fighter)
            && let Some((named, 1)) = tell.doing
            && let Some(mv) = mmorpg_core::fight_rules()
                .kit(tell.arms, tell.class)
                .kit
                .mv(named)
            && let Some(contact) = mv
                .motion
                .cut
                .map(|cut| cut.from)
                .or_else(|| mv.motion.release.map(|tick| tick.saturating_sub(1)))
        {
            markers.push(Marker {
                tick,
                kind: "attack".into(),
                source: Some(unit(EntityRef::Player(fighter))),
                target: None,
                amount: None,
                critical: false,
                ability: None,
                detail: Some(format!("{named:?}, contact in {contact} ticks")),
            });
        }
        for &event in zone.player_events(fighter) {
            if let Some(marker) = marker(tick, event)
                && seen.insert(marker.clone())
            {
                markers.push(marker);
            }
        }
    }
    markers
}

/// The live recording of a sandbox fight, kept by the local host while the trainee fights.
#[derive(Debug)]
pub(crate) struct Recorder {
    recording: Recording,
    digests: Vec<u64>,
}

impl Recorder {
    /// Starts recording the fight `zone` stands at now.
    pub(crate) fn start(
        zone: &ZoneSimulation,
        fight: &Fight,
        seed: u64,
        viewer: PlayerId,
        partner: Option<PlayerId>,
    ) -> Result<Self, String> {
        let start = canonical(zone)?;
        let digest = fnv1a(FNV1A, &start);
        let tick = zone.current_tick();
        Ok(Self {
            recording: Recording {
                format: RECORDING_FORMAT.to_owned(),
                fight: fight.clone(),
                seed: seed.to_string(),
                content_revision: format!("{:016x}", zone.content().revision()),
                protocol_id: PROTOCOL_ID,
                viewer,
                partner,
                start_tick: tick,
                end_tick: tick,
                ending: Ending::Live,
                start,
                commands: Vec::new(),
                digests: String::new(),
                markers: Vec::new(),
                config: None,
            },
            digests: vec![digest],
        })
    }

    pub(crate) fn live(&self) -> bool {
        self.recording.ending == Ending::Live
    }

    /// Records a command `zone` just applied.
    pub(crate) fn command(&mut self, tick: u64, player: PlayerId, sequence: u32, bytes: &[u8]) {
        if !self.live() {
            return;
        }
        if self.recording.commands.len() >= MAX_COMMANDS {
            self.recording.ending = Ending::Full;
            return;
        }
        self.recording.commands.push(RecordedCommand {
            tick,
            player,
            sequence,
            bytes: bytes.to_vec(),
        });
    }

    /// What the tick `zone` just finished adds: its markers and digest. `None` once recorded.
    pub(crate) fn tick_record(
        &self,
        zone: &ZoneSimulation,
    ) -> Result<Option<(Vec<Marker>, u64)>, String> {
        let tick = zone.current_tick();
        if !self.live() || tick <= self.recording.end_tick {
            return Ok(None);
        }
        let fighters: Vec<PlayerId> = [Some(self.recording.viewer), self.recording.partner]
            .into_iter()
            .flatten()
            .collect();
        Ok(Some((
            tick_markers(zone, &fighters),
            fnv1a(FNV1A, &canonical(zone)?),
        )))
    }

    /// Keeps a tick's record from [`Self::tick_record`].
    pub(crate) fn commit(&mut self, tick: u64, (markers, digest): (Vec<Marker>, u64)) {
        let room = MAX_MARKERS.saturating_sub(self.recording.markers.len());
        self.recording
            .markers
            .extend(markers.into_iter().take(room));
        self.digests.push(digest);
        self.recording.end_tick = tick;
        if tick - self.recording.start_tick >= MAX_RECORDING_TICKS {
            self.recording.ending = Ending::Full;
        }
    }

    /// Records the tick `zone` just finished.
    pub(crate) fn finish_tick(&mut self, zone: &ZoneSimulation) -> Result<(), String> {
        if let Some(record) = self.tick_record(zone)? {
            self.commit(zone.current_tick(), record);
        }
        Ok(())
    }

    /// Stops recording, for `ending`.
    pub(crate) fn end(&mut self, ending: Ending) {
        if self.live() {
            self.recording.ending = ending;
        }
    }

    /// The recording so far: commands applied after its last tick are left out, as no tick
    /// of it ran them yet.
    pub(crate) fn recording(&self) -> Recording {
        let mut recording = self.recording.clone();
        let end = recording.end_tick;
        recording.commands.retain(|command| command.tick < end);
        recording.digests = self
            .digests
            .iter()
            .map(|digest| format!("{digest:016x}"))
            .collect();
        recording
    }
}

/// Why playback stopped before a tick.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Mismatch {
    /// The first tick that did not reproduce the recording.
    pub tick: u64,
    pub reason: String,
}

/// A verified restore point also remembers the bounded contact history of its prefix.
/// Neither the history nor the checkpoint changes canonical state or the recording format.
struct RestorePoint {
    bytes: Vec<u8>,
    contacts: VecDeque<ZoneEvent>,
}

/// A recording played back (#1784): a private sandbox zone restored from the recording's start
/// and driven by its commands, every tick checked against the recorded digest.
pub struct Replay {
    recording: Recording,
    digests: Vec<u64>,
    content: Arc<ZoneContent>,
    zone: ZoneSimulation,
    /// The next recorded command to apply.
    next: usize,
    /// Canonical snapshots every [`CHECKPOINT_TICKS`] from the start, by tick.
    restore: BTreeMap<u64, RestorePoint>,
    contact_limit: usize,
    contacts: VecDeque<ZoneEvent>,
    mismatch: Option<Mismatch>,
    /// The action graph of the recording's configuration, applied after every restore.
    graph: Option<&'static ActionGraph>,
}

impl Replay {
    /// Prepares `recording` for playback at its first tick. Fails for a recording of another
    /// protocol or content, or a malformed one.
    pub fn new(recording: Recording) -> Result<Self, String> {
        Self::with_contact_history(recording, 0)
    }

    /// The same verified replay, retaining at most `limit` confirmed contacts for inspection.
    /// The presentation caller supplies its existing display limit; zero disables history.
    pub fn with_contact_history(recording: Recording, limit: usize) -> Result<Self, String> {
        if recording.protocol_id != PROTOCOL_ID {
            return Err(format!(
                "the recording's commands are protocol {:#08x}, this build reads {PROTOCOL_ID:#08x}",
                recording.protocol_id
            ));
        }
        let content = recording
            .fight
            .content()
            .map_err(|error| error.to_string())?;
        let revision = format!("{:016x}", content.revision());
        if revision != recording.content_revision {
            return Err(format!(
                "the recording is of content {}, this build's sandbox is {revision}",
                recording.content_revision
            ));
        }
        let digests = recording.digest_list()?;
        let span = recording
            .end_tick
            .checked_sub(recording.start_tick)
            .ok_or("the recording ends before it starts")?;
        if digests.len() as u64 != span + 1 {
            return Err("the recording's digests do not cover its ticks".to_owned());
        }
        if recording
            .commands
            .windows(2)
            .any(|pair| pair[0].tick > pair[1].tick)
            || recording.commands.iter().any(|command| {
                command.tick < recording.start_tick || command.tick >= recording.end_tick
            })
        {
            return Err("the recording's commands are out of order".to_owned());
        }
        let graph = recording.config.as_ref().map(Config::graph).transpose()?;
        let zone = restore(&recording.start, &content, graph)?;
        if zone.current_tick() != recording.start_tick
            || fnv1a(FNV1A, &recording.start) != digests[0]
        {
            return Err("the recording's start does not match its first digest".to_owned());
        }
        let mut restore_points = BTreeMap::new();
        restore_points.insert(
            recording.start_tick,
            RestorePoint {
                bytes: recording.start.clone(),
                contacts: VecDeque::new(),
            },
        );
        Ok(Self {
            recording,
            digests,
            content,
            zone,
            next: 0,
            restore: restore_points,
            contact_limit: limit,
            contacts: VecDeque::new(),
            mismatch: None,
            graph,
        })
    }

    #[must_use]
    pub const fn recording(&self) -> &Recording {
        &self.recording
    }

    #[must_use]
    pub const fn zone(&self) -> &ZoneSimulation {
        &self.zone
    }

    /// The replay's zone, for turning its decision log on and off (#1785); playback checks
    /// every tick's digest, so nothing else may change it.
    pub(crate) const fn zone_mut(&mut self) -> &mut ZoneSimulation {
        &mut self.zone
    }

    #[must_use]
    pub const fn tick(&self) -> u64 {
        self.zone.current_tick()
    }

    #[must_use]
    pub const fn mismatch(&self) -> Option<&Mismatch> {
        self.mismatch.as_ref()
    }

    /// The last tick playback may show: the recording's end, or the tick before a mismatch.
    #[must_use]
    pub fn limit(&self) -> u64 {
        self.mismatch
            .as_ref()
            .map_or(self.recording.end_tick, |mismatch| {
                mismatch.tick.saturating_sub(1)
            })
    }

    /// Confirmed contacts through the current verified tick, oldest first. Seeking restores
    /// the checkpoint's prefix before re-simulating; future or failing ticks never leak in.
    pub fn contacts(&self) -> impl Iterator<Item = ZoneEvent> + '_ {
        self.contacts.iter().copied()
    }

    /// Moves toward `target` (clamped to the recording), running at most `budget` ticks: back
    /// to the nearest restore point at or before it, then forward. Returns whether it is there;
    /// call again to go on. A tick that does not reproduce the recording sets
    /// [`Self::mismatch`] and playback stays before it.
    pub fn seek(&mut self, target: u64, budget: u32) -> Result<bool, String> {
        let mut budget = budget;
        let mut target = target.clamp(self.recording.start_tick, self.limit());
        if self.zone.current_tick() > target {
            self.restore_before(target)?;
        }
        while self.zone.current_tick() < target {
            if budget == 0 {
                return Ok(false);
            }
            budget -= 1;
            let failing = self.zone.current_tick() + 1;
            if let Err(reason) = self.step() {
                // The zone may stand half-way through the tick: go back before it.
                self.mismatch = Some(Mismatch {
                    tick: failing,
                    reason,
                });
                target = target.min(self.limit());
                self.restore_before(target)?;
            }
        }
        Ok(true)
    }

    /// Restores the latest restore point at or before `tick`.
    fn restore_before(&mut self, tick: u64) -> Result<(), String> {
        let (&at, point) = self
            .restore
            .range(..=tick)
            .next_back()
            .ok_or("no restore point precedes the tick")?;
        self.zone = restore(&point.bytes, &self.content, self.graph)?;
        self.contacts.clone_from(&point.contacts);
        if self.zone.current_tick() != at {
            return Err("a restore point is at the wrong tick".to_owned());
        }
        self.next = self
            .recording
            .commands
            .partition_point(|command| command.tick < at);
        Ok(())
    }

    /// Runs one tick as the host ran it, then checks its digest.
    fn step(&mut self) -> Result<(), String> {
        let now = self.zone.current_tick();
        while let Some(command) = self.recording.commands.get(self.next)
            && command.tick == now
        {
            apply(&mut self.zone, command)?;
            self.next += 1;
        }
        self.zone
            .advance_tick()
            .map_err(|error| error.to_string())?;
        let leaving = (self.zone.current_tick() == self.recording.end_tick
            && self.recording.ending == Ending::Left)
            .then_some(self.recording.viewer);
        settle(&mut self.zone, leaving)?;
        let tick = self.zone.current_tick();
        let index = usize::try_from(tick - self.recording.start_tick).map_err(|_| "too long")?;
        let expected = *self.digests.get(index).ok_or("past the recording's end")?;
        let bytes = canonical(&self.zone)?;
        let actual = fnv1a(FNV1A, &bytes);
        if actual != expected {
            return Err(format!(
                "the canonical digest is {actual:016x}, the recording has {expected:016x}"
            ));
        }
        // Only a tick whose canonical digest matched may contribute a kept contact.
        if self.contact_limit > 0 {
            let viewer = self.recording.viewer;
            let cuts = std::iter::once(viewer)
                .chain(self.recording.partner)
                .flat_map(|player| {
                    self.zone
                        .fight_hits(player)
                        .iter()
                        .filter_map(move |hit| Some(hit.contact?.event(player, hit.target)))
                });
            let recorded = self
                .zone
                .player_events(viewer)
                .iter()
                .copied()
                .filter(|event| matches!(event, ZoneEvent::StrikeContact { .. }));
            for event in recorded.chain(cuts) {
                if self.contacts.len() == self.contact_limit {
                    self.contacts.pop_front();
                }
                self.contacts.push_back(event);
            }
        }
        if (tick - self.recording.start_tick).is_multiple_of(CHECKPOINT_TICKS) {
            self.restore.entry(tick).or_insert_with(|| RestorePoint {
                bytes,
                contacts: self.contacts.clone(),
            });
        }
        Ok(())
    }
}

/// Applies one recorded command to `zone`, as the host applied it.
fn apply(zone: &mut ZoneSimulation, command: &RecordedCommand) -> Result<(), String> {
    let (decoded, observed) = decode_observed_command(&command.bytes)
        .map_err(|error| format!("a recorded command does not decode: {error:?}"))?;
    match observed {
        Some(observed) => {
            zone.apply_observed_command(command.player, command.sequence, decoded, observed)
        }
        None => zone.apply_command(command.player, command.sequence, decoded),
    }
    .map_err(|error| format!("a recorded command was refused: {error}"))
}

/// The host's sandbox settlement, as it went in the recording: every move is refused but the
/// leave of `leaving`, the trainee whose leave ended it at this tick.
fn settle(zone: &mut ZoneSimulation, leaving: Option<PlayerId>) -> Result<(), String> {
    let mut moves = zone.take_sandbox_moves().into_iter();
    let first = moves.next();
    let mut refused: Vec<PlayerId> = moves.map(|(player, _)| player).collect();
    if let Some((player, motion)) = first
        && !(Some(player) == leaving && motion == SandboxMove::Leave)
    {
        refused.push(player);
    }
    for player in refused {
        zone.queue_notice(player, ErrorCode::NotReady)
            .map_err(|error| error.to_string())?;
    }
    Ok(())
}

/// A sandbox zone restored from canonical `bytes`, playing by `graph` when one is given.
fn restore(
    bytes: &[u8],
    content: &Arc<ZoneContent>,
    graph: Option<&'static ActionGraph>,
) -> Result<ZoneSimulation, String> {
    let snapshot = decode_canonical_snapshot(bytes).map_err(|error| format!("{error:?}"))?;
    let mut zone = ZoneSimulation::from_snapshot(snapshot, Arc::clone(content))
        .map_err(|error| error.to_string())?;
    zone.enable_sandbox_entry();
    if let Some(graph) = graph {
        zone.set_action_graph(graph)
            .map_err(|error| format!("the configuration's action graph: {error:?}"))?;
    }
    Ok(zone)
}

/// A fight the headless fight lab played (#1785): what a [`Recording`] holds but its digests
/// and markers, which [`open`] makes by playing the commands again. Written by
/// `mmorpg-scenario fight-lab --record`, which cannot link this host.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HeadlessFight {
    pub format: String,
    /// The sandbox fight it is, so its content builds here; and the world seed, decimal.
    pub fight: Fight,
    pub seed: String,
    pub content_revision: String,
    pub protocol_id: u32,
    /// Side A, whose projection playback draws, and side B when it is a fighter.
    pub viewer: PlayerId,
    #[serde(default)]
    pub partner: Option<PlayerId>,
    pub start_tick: u64,
    pub end_tick: u64,
    /// The sandbox zone's canonical snapshot at `start_tick`, as hex.
    #[serde(with = "hex_bytes")]
    pub start: Vec<u8>,
    pub commands: Vec<RecordedCommand>,
}

/// What a re-simulation starts from and how it ends.
struct Script<'a> {
    fight: &'a Fight,
    seed: &'a str,
    content_revision: &'a str,
    protocol_id: u32,
    viewer: PlayerId,
    partner: Option<PlayerId>,
    start: &'a [u8],
    end_tick: u64,
    ending: Ending,
    commands: &'a [RecordedCommand],
}

/// Plays `script` through the one [`Recorder`], under `config` when one is given. Without one
/// every command must be taken as it was; under one a command the configuration refuses is
/// left out of the new recording, since its fight has parted from the first.
fn resimulate(script: &Script, config: Option<Config>) -> Result<Recording, String> {
    if script.protocol_id != PROTOCOL_ID {
        return Err(format!(
            "the fight's commands are protocol {:#08x}, this build reads {PROTOCOL_ID:#08x}",
            script.protocol_id
        ));
    }
    let seed: u64 = script
        .seed
        .parse()
        .map_err(|_| format!("the world seed {:?} is not a number", script.seed))?;
    let content = script.fight.content().map_err(|error| error.to_string())?;
    let revision = format!("{:016x}", content.revision());
    if revision != script.content_revision {
        return Err(format!(
            "the fight is of content {}, this build's sandbox is {revision}",
            script.content_revision
        ));
    }
    let graph = config.as_ref().map(Config::graph).transpose()?;
    let mut zone = restore(script.start, &content, graph)?;
    let start_tick = zone.current_tick();
    if script.end_tick < start_tick
        || script.end_tick - start_tick > MAX_RECORDING_TICKS
        || script
            .commands
            .windows(2)
            .any(|pair| pair[0].tick > pair[1].tick)
        || script
            .commands
            .iter()
            .any(|command| command.tick < start_tick || command.tick >= script.end_tick)
    {
        return Err("the fight's ticks or commands are out of order".to_owned());
    }
    let mut recorder = Recorder::start(&zone, script.fight, seed, script.viewer, script.partner)?;
    recorder.recording.config = config;
    let tolerant = graph.is_some();
    let mut commands = script.commands.iter().peekable();
    while zone.current_tick() < script.end_tick {
        let now = zone.current_tick();
        while let Some(command) = commands.next_if(|command| command.tick == now) {
            match apply(&mut zone, command) {
                Ok(()) => recorder.command(now, command.player, command.sequence, &command.bytes),
                Err(_) if tolerant => {}
                Err(error) => return Err(error),
            }
        }
        zone.advance_tick().map_err(|error| error.to_string())?;
        let leaving = (zone.current_tick() == script.end_tick && script.ending == Ending::Left)
            .then_some(script.viewer);
        settle(&mut zone, leaving)?;
        recorder.finish_tick(&zone)?;
    }
    recorder.end(script.ending);
    Ok(recorder.recording())
}

/// Reads an exported recording, or a [`HeadlessFight`] as the recording of its fight (#1785).
///
/// # Errors
/// A malformed file, or a headless fight of another protocol or content, or one whose commands
/// this build does not take as they were.
pub fn open(json: &str) -> Result<Recording, String> {
    #[derive(Deserialize)]
    struct Format {
        format: String,
    }
    let format = serde_json::from_str::<Format>(json)
        .map_err(|error| format!("recording: {error}"))?
        .format;
    if format != HEADLESS_FORMAT {
        return Recording::parse(json);
    }
    let fight: HeadlessFight =
        serde_json::from_str(json).map_err(|error| format!("headless fight: {error}"))?;
    resimulate(
        &Script {
            fight: &fight.fight,
            seed: &fight.seed,
            content_revision: &fight.content_revision,
            protocol_id: fight.protocol_id,
            viewer: fight.viewer,
            partner: fight.partner,
            start: &fight.start,
            end_tick: fight.end_tick,
            ending: Ending::Over,
            commands: &fight.commands,
        },
        None,
    )
}

/// `recording`'s fight played again from its start under `config` (#1785): the same commands
/// at the same ticks, by the Action Lab's rules in place of the ones it was fought by, as a
/// second recording to compare with the first. A fight by the fresh fighting rules plays by
/// `content/fight/`, which no action graph changes, so it is refused.
///
/// # Errors
/// A fight by the fresh rules, an invalid configuration, or a recording of another protocol or
/// content.
pub fn rerun(recording: &Recording, config: Config) -> Result<Recording, String> {
    if recording.fight.fresh {
        return Err(
            "a fight by the fresh rules plays by content/fight/, not by an Action Lab configuration"
                .to_owned(),
        );
    }
    resimulate(
        &Script {
            fight: &recording.fight,
            seed: &recording.seed,
            content_revision: &recording.content_revision,
            protocol_id: recording.protocol_id,
            viewer: recording.viewer,
            partner: recording.partner,
            start: &recording.start,
            end_tick: recording.end_tick,
            ending: recording.ending,
            commands: &recording.commands,
        },
        Some(config),
    )
}

/// Bytes as lowercase hex in JSON.
mod hex_bytes {
    use serde::{Deserialize, Deserializer, Serializer, de::Error};

    pub(super) fn serialize<S: Serializer>(bytes: &[u8], serializer: S) -> Result<S::Ok, S::Error> {
        let text: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
        serializer.serialize_str(&text)
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Vec<u8>, D::Error> {
        let text = String::deserialize(deserializer)?;
        if !text.len().is_multiple_of(2) {
            return Err(D::Error::custom("hex bytes have an odd length"));
        }
        (0..text.len())
            .step_by(2)
            .map(|at| {
                text.get(at..at + 2)
                    .and_then(|pair| u8::from_str_radix(pair, 16).ok())
                    .ok_or_else(|| D::Error::custom("malformed hex bytes"))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::LocalZoneHost;
    use crate::scenario::Scenario;
    use mmorpg_core::ZoneCommand;
    use mmorpg_protocol::encode_command;

    /// Plays `ticks` of the sparring review, the trainee drawing, closing in and swinging now
    /// and then, rolling once.
    fn fight(ticks: u64) -> (LocalZoneHost, PlayerId, u32) {
        let (mut host, player) = LocalZoneHost::scenario(Scenario::SandboxSpar, 7).unwrap();
        let mut sequence = 0;
        let mut send = |host: &mut LocalZoneHost, command| {
            sequence += 1;
            host.submit(player, sequence, &encode_command(command))
                .unwrap();
        };
        send(&mut host, ZoneCommand::SetWeaponDrawn(true));
        for tick in 0..ticks {
            match tick % 90 {
                0 => send(
                    &mut host,
                    ZoneCommand::Move {
                        forward: 1,
                        strafe: 0,
                        facing: 32_768,
                    },
                ),
                10 => send(
                    &mut host,
                    ZoneCommand::Move {
                        forward: 0,
                        strafe: 0,
                        facing: 32_768,
                    },
                ),
                30 | 31 => send(
                    &mut host,
                    ZoneCommand::Fight {
                        input: if tick % 90 == 30 {
                            mmorpg_core::FightInput::Basic
                        } else {
                            mmorpg_core::FightInput::BasicUp
                        },
                        aim: mmorpg_core::FightAim {
                            yaw: 32_768,
                            pitch: 0,
                        },
                    },
                ),
                60 => send(&mut host, ZoneCommand::Roll),
                _ => {}
            }
            host.tick().unwrap();
        }
        (host, player, sequence)
    }

    #[test]
    fn a_sparring_fight_replays_every_tick_and_seeks_back_through_restore_points() {
        let (host, player, _) = fight(2 * CHECKPOINT_TICKS + 77);
        let recording = host.sandbox_recording().unwrap();
        assert_eq!(recording.viewer, player);
        assert!(recording.partner.is_some());
        assert_eq!(recording.ending, Ending::Live);
        assert!(!recording.commands.is_empty());
        assert!(
            recording.markers.iter().any(|marker| marker.kind == "hit"),
            "the partner lands blows: {:?}",
            recording.markers
        );
        // It survives export.
        let json = serde_json::to_string(&recording).unwrap();
        let mut replay = Replay::new(Recording::parse(&json).unwrap()).unwrap();
        assert!(replay.seek(u64::MAX, u32::MAX).unwrap());
        assert_eq!(replay.tick(), recording.end_tick);
        assert_eq!(replay.mismatch(), None);
        assert_eq!(replay.restore.len(), 3);
        let end = super::canonical(replay.zone()).unwrap();
        // Back to the middle of a segment, then forward again: still every digest.
        assert!(replay.seek(CHECKPOINT_TICKS + 40, u32::MAX).unwrap());
        assert_eq!(replay.tick(), CHECKPOINT_TICKS + 40);
        assert!(replay.seek(recording.end_tick, u32::MAX).unwrap());
        assert_eq!(replay.mismatch(), None);
        assert_eq!(super::canonical(replay.zone()).unwrap(), end);
        // A budget moves only so far.
        assert!(!replay.seek(3, 0).unwrap() || replay.tick() == 3);
    }

    #[test]
    fn retained_contacts_follow_the_verified_tick_not_the_seek_path() {
        let (host, _, _) = fight(2 * CHECKPOINT_TICKS + 77);
        let recording = host.sandbox_recording().unwrap();
        let mut sequential = Replay::new(recording.clone()).unwrap();
        let mut expected = VecDeque::new();
        // Compare with raw authoritative hits, without relying on the history implementation.
        while sequential.tick() < recording.end_tick {
            assert!(sequential.seek(sequential.tick() + 1, 1).unwrap());
            for player in [Some(recording.viewer), recording.partner]
                .into_iter()
                .flatten()
            {
                for hit in sequential.zone().fight_hits(player) {
                    if let Some(contact) = hit.contact {
                        if expected.len() == 3 {
                            expected.pop_front();
                        }
                        expected.push_back(contact.event(player, hit.target));
                    }
                }
            }
        }
        assert!(
            !expected.is_empty(),
            "the recording must contain blade contacts"
        );
        let mut jumped = Replay::with_contact_history(recording.clone(), 3).unwrap();
        assert!(jumped.seek(recording.end_tick, u32::MAX).unwrap());
        assert_eq!(
            jumped.contacts().collect::<Vec<_>>(),
            expected.iter().copied().collect::<Vec<_>>()
        );
        assert!(jumped.seek(recording.start_tick, u32::MAX).unwrap());
        assert_eq!(jumped.contacts().count(), 0);
        assert!(
            jumped
                .seek(recording.start_tick + CHECKPOINT_TICKS, u32::MAX)
                .unwrap()
        );
        assert!(jumped.seek(recording.end_tick, u32::MAX).unwrap());
        assert_eq!(
            jumped.contacts().collect::<Vec<_>>(),
            expected.into_iter().collect::<Vec<_>>()
        );
    }

    #[test]
    fn a_tampered_recording_stops_before_the_tick_it_no_longer_reproduces() {
        let (host, _, _) = fight(CHECKPOINT_TICKS + 30);
        let mut recording = host.sandbox_recording().unwrap();
        let at = 100;
        let mut digests = recording.digests.into_bytes();
        let index = at * 16;
        digests[index] = if digests[index] == b'0' { b'1' } else { b'0' };
        recording.digests = String::from_utf8(digests).unwrap();
        let mut replay = Replay::new(recording).unwrap();
        assert!(!replay.seek(u64::MAX, u32::MAX).unwrap() || replay.tick() == at as u64 - 1);
        let mismatch = replay.mismatch().unwrap();
        assert_eq!(mismatch.tick, at as u64);
        assert_eq!(replay.limit(), at as u64 - 1);
        assert_eq!(replay.tick(), at as u64 - 1);
    }

    #[test]
    fn leaving_and_resetting_keep_the_fight_as_the_previous_recording() {
        let (mut host, player, sequence) = fight(200);
        host.reset_sandbox().unwrap();
        let reset = host.previous_sandbox_recording().unwrap().clone();
        assert_eq!(reset.ending, Ending::Reset);
        assert_eq!(reset.end_tick, 200);
        let mut replay = Replay::new(reset).unwrap();
        assert!(replay.seek(u64::MAX, u32::MAX).unwrap());
        assert_eq!(replay.mismatch(), None);

        for _ in 0..50 {
            host.tick().unwrap();
        }
        let leave = encode_command(ZoneCommand::Training(
            mmorpg_core::training::Control::LeaveSandbox,
        ));
        host.submit(player, sequence + 1, &leave).unwrap();
        host.tick().unwrap();
        assert_ne!(host.zone_id(), mmorpg_core::sandbox::ZONE_ID);
        assert_eq!(host.sandbox_recording(), None);
        let left = host.previous_sandbox_recording().unwrap().clone();
        assert_eq!(left.ending, Ending::Left);
        assert_eq!(left.end_tick, 51);
        let mut replay = Replay::new(left).unwrap();
        assert!(replay.seek(u64::MAX, u32::MAX).unwrap());
        assert_eq!(replay.mismatch(), None);
    }

    /// The start and the commands of `recording`'s fight alone.
    fn headless(recording: &Recording) -> HeadlessFight {
        HeadlessFight {
            format: HEADLESS_FORMAT.to_owned(),
            fight: recording.fight.clone(),
            seed: recording.seed.clone(),
            content_revision: recording.content_revision.clone(),
            protocol_id: recording.protocol_id,
            viewer: recording.viewer,
            partner: recording.partner,
            start_tick: recording.start_tick,
            end_tick: recording.end_tick,
            start: recording.start.clone(),
            commands: recording.commands.clone(),
        }
    }

    /// #1785: a headless fight, the start and the commands without digests or markers, opens as
    /// the very recording the page would have made of it.
    #[test]
    fn a_headless_fight_opens_as_the_recording_of_its_fight() {
        let (host, _, _) = fight(CHECKPOINT_TICKS + 40);
        let recording = host.sandbox_recording().unwrap();
        let headless = headless(&recording);
        let opened = open(&serde_json::to_string(&headless).unwrap()).unwrap();
        assert_eq!(opened.ending, Ending::Over);
        assert_eq!(opened.digests, recording.digests);
        assert_eq!(opened.markers, recording.markers);
        assert_eq!(opened.commands, recording.commands);
        assert_eq!(opened.start, recording.start);
        let mut replay = Replay::new(opened).unwrap();
        assert!(replay.seek(u64::MAX, u32::MAX).unwrap());
        assert_eq!(replay.mismatch(), None);
        // An exported recording opens as itself.
        let json = serde_json::to_string(&recording).unwrap();
        assert_eq!(open(&json).unwrap(), recording);
        // Another content's fight is refused.
        let mut stale = headless;
        stale.content_revision = "0000000000000000".to_owned();
        assert!(open(&serde_json::to_string(&stale).unwrap()).is_err());
    }

    /// #1785: a recording played again under an Action Lab configuration is a second recording
    /// that names it and replays under it; under the production graph it is the first again.
    #[test]
    fn a_rerun_under_a_configuration_replays_under_it() {
        let (host, _, _) = fight(CHECKPOINT_TICKS + 40);
        // Live fights play by the fresh rules; a fight of the earlier ones is only recorded.
        let mut earlier = headless(&host.sandbox_recording().unwrap());
        (earlier.fight.fresh, earlier.fight.authored) = (false, false);
        (earlier.fight.partner, earlier.partner) = (None, None);
        earlier
            .commands
            .retain(|command| command.player == earlier.viewer);
        let mut zone = earlier.fight.zone(7).unwrap();
        let warden = mmorpg_core::ClassChoice {
            class: mmorpg_core::PlayerClass::Warden,
            sex: mmorpg_core::Sex::Male,
        };
        zone.create_character(earlier.viewer, warden).unwrap();
        let start = Recorder::start(&zone, &earlier.fight, 7, earlier.viewer, None).unwrap();
        let start = start.recording();
        (earlier.start, earlier.content_revision) = (start.start, start.content_revision);
        let recording = open(&serde_json::to_string(&earlier).unwrap()).unwrap();
        let same = rerun(&recording, Config::baseline()).unwrap();
        assert_eq!(same.digests, recording.digests);
        assert_eq!(same.markers, recording.markers);
        assert_eq!(same.config, Some(Config::baseline()));

        let mut config = Config::baseline();
        config.name = "longer window".to_owned();
        config.edges[0].actionable_ms += 300;
        config.edges[1].actionable_ms += 300;
        let other = rerun(&recording, config.clone()).unwrap();
        assert_eq!(other.config, Some(config));
        assert_eq!(other.end_tick, recording.end_tick);
        let json = serde_json::to_string(&other).unwrap();
        let mut replay = Replay::new(Recording::parse(&json).unwrap()).unwrap();
        assert!(replay.seek(u64::MAX, u32::MAX).unwrap());
        assert_eq!(replay.mismatch(), None);
        // Seeking back restores a restore point under the configuration too.
        assert!(replay.seek(recording.start_tick + 5, u32::MAX).unwrap());
        assert!(replay.seek(u64::MAX, u32::MAX).unwrap());
        assert_eq!(replay.mismatch(), None);

        let mut fresh = recording;
        fresh.fight.fresh = true;
        assert!(rerun(&fresh, Config::baseline()).is_err());
    }
}
