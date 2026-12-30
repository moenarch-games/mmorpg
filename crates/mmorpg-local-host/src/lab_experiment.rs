//! Action Lab experiments (#382, Atlas 5.6.2/5.6.4) on the fresh fighting rules (#1896): edited
//! rules, recorded input scenarios, deterministic replay and A/B comparison.
//!
//! The lab owns no rules and no second simulation. An experiment is a list of [`Edit`]s to the
//! rule files under `content/fight/` ([`Config`]), which the loader a build uses checks
//! ([`mmorpg_core::authoring::fight_experiment`]); a zone plays by them only in a fresh, unsaved
//! lab world. Production rules and stored characters never see them.
//!
//! A [`ScenarioFile`] is the lab setup, seed, content revision, protocol ID and the command-wire
//! bytes the player sent with the tick each was applied at. [`run`] replays it through the
//! ordinary [`LocalZoneHost`] submit/tick path and reports every tick's fighter, events, health,
//! class bar and canonical-snapshot digest; [`compare`] runs it under two configurations and
//! reports the first tick whose canonical state differs.

use std::collections::BTreeMap;
use std::fmt::Debug;

use mmorpg_core::authoring::{authored_fight_rules, fight_experiment, fight_rule_files};
use mmorpg_core::rng::{FNV1A, fnv1a};
use mmorpg_core::sim_fight::MoveRef;
use mmorpg_core::{EntityRef, FightInput, FightRules, ZoneCommand, ZoneEvent};
use mmorpg_protocol::{PROTOCOL_ID, decode_command, encode_canonical_snapshot};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::action_lab::{self, LabSetup};
use crate::host::LocalZoneHost;
use crate::lab_diagnostics::{self, Finding};

/// The `format` of an exported experiment configuration. The earlier combat's edited its action
/// graph and are not read.
pub const CONFIG_FORMAT: &str = "mmorpg-fight-lab-config";
/// The `format` of an exported scenario.
pub const SCENARIO_FORMAT: &str = "mmorpg-action-lab-scenario";
/// The longest scenario the lab replays: 2 minutes of ticks.
pub const MAX_SCENARIO_TICKS: u32 = 120 * mmorpg_core::TICK_HZ as u32;
const SWORD: &str = "fight/weapons/sword.json";
const MOTIONS: &str = "fight/motions.json";

pub(crate) fn name<T: Debug>(value: T) -> String {
    format!("{value:?}")
}

/// One value of a rule file replaced.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Edit {
    /// The file under `content/`: `fight/weapons/sword.json`.
    pub file: String,
    /// The value's JSON pointer in it: `/chain/2/recovery_ms`.
    pub path: String,
    pub value: Value,
}

/// An experiment: the shipped rules with [`Edit`]s, none for the shipped rules themselves.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Config {
    pub format: String,
    pub name: String,
    pub edits: Vec<Edit>,
}

impl Config {
    /// The shipped rules.
    #[must_use]
    pub fn baseline() -> Self {
        Self {
            format: CONFIG_FORMAT.to_owned(),
            name: "Production baseline".to_owned(),
            edits: Vec::new(),
        }
    }

    pub fn parse(json: &str) -> Result<Self, String> {
        let config: Self =
            serde_json::from_str(json).map_err(|error| format!("configuration: {error}"))?;
        if config.format != CONFIG_FORMAT {
            return Err(format!(
                "configuration format {:?} is not {CONFIG_FORMAT:?}",
                config.format
            ));
        }
        Ok(config)
    }

    /// The rule files with the edits applied; a file without one keeps its text.
    pub fn files(&self) -> Result<BTreeMap<String, String>, String> {
        let mut files = fight_rule_files();
        let mut edited: BTreeMap<&str, Value> = BTreeMap::new();
        for edit in &self.edits {
            let shipped = files
                .get(&edit.file)
                .ok_or_else(|| format!("{:?} is no fight rule file", edit.file))?;
            let file = match edited.entry(&edit.file) {
                std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
                std::collections::btree_map::Entry::Vacant(entry) => entry.insert(
                    serde_json::from_str(shipped)
                        .map_err(|error| format!("{}: {error}", edit.file))?,
                ),
            };
            let value = file
                .pointer_mut(&edit.path)
                .ok_or_else(|| format!("{} has no {}", edit.file, edit.path))?;
            *value = edit.value.clone();
        }
        for (path, value) in edited {
            files.insert(path.to_owned(), value.to_string());
        }
        Ok(files)
    }

    /// Whether the sword's basic chain still plays its sampled take. The take carries its own
    /// timing, so an experiment that edits the chain's timing or motions plays them posed.
    #[must_use]
    pub fn sampled_sword(&self) -> bool {
        !self.edits.iter().any(|edit| {
            let timing = [
                "/chain/0/motion",
                "/chain/1/motion",
                "/chain/2/motion",
                "/chain/0/recovery_ms",
                "/chain/1/recovery_ms",
                "/chain/2/recovery_ms",
            ];
            let motions = [
                "/motions/sword-cut-1",
                "/motions/sword-cut-2",
                "/motions/sword-chop",
            ];
            match edit.file.as_str() {
                SWORD => timing.contains(&edit.path.as_str()),
                MOTIONS => motions.iter().any(|motion| edit.path.starts_with(motion)),
                _ => false,
            }
        })
    }

    /// The validated rules.
    pub fn rules(&self) -> Result<&'static FightRules, String> {
        if self.edits.is_empty() {
            return Ok(authored_fight_rules());
        }
        fight_experiment(&self.files()?, self.sampled_sword())
    }
}

/// The identity of `rules`: a hash of what they were compiled from.
#[must_use]
pub fn identity(rules: &FightRules) -> String {
    format!("exp-{:016x}", rules.fingerprint())
}

/// The lab setup of a scenario, as the page carries it.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SetupDto {
    pub class_name: String,
    pub level: u8,
    pub gear: String,
    pub main_hand: u32,
    pub resource: Option<u16>,
    /// The sword's and spear's mastery level; absent for an untrained character.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mastery: Option<u8>,
}

impl SetupDto {
    pub fn setup(&self) -> Result<LabSetup, String> {
        LabSetup::parse(
            &self.class_name,
            self.level,
            &self.gear,
            self.main_hand,
            self.resource,
        )
        .map(|setup| setup.with_mastery(self.mastery.unwrap_or(0)))
    }
}

/// One recorded command: the command-wire bytes (hex) applied before tick `tick + 1`.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CommandDto {
    pub tick: u32,
    pub bytes: String,
}

/// What the recording itself produced, for checking that a replay reproduces it.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RecordedDto {
    /// The identity of the rules the recording ran.
    pub config: String,
    /// The canonical-snapshot digest after its last tick.
    pub digest: String,
}

/// A named, exportable input scenario.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ScenarioFile {
    pub format: String,
    pub name: String,
    pub setup: SetupDto,
    /// The world seed, decimal (a `u64` does not fit a JSON number).
    pub seed: String,
    /// The content revision recorded, decimal.
    pub content_revision: String,
    pub protocol_id: u32,
    /// Ticks the scenario lasts.
    pub ticks: u32,
    pub commands: Vec<CommandDto>,
    pub recorded: Option<RecordedDto>,
}

fn hex_bytes(text: &str) -> Result<Vec<u8>, String> {
    if !text.len().is_multiple_of(2) || !text.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(format!("command bytes {text:?} are not hex"));
    }
    (0..text.len())
        .step_by(2)
        .map(|index| {
            u8::from_str_radix(&text[index..index + 2], 16).map_err(|error| error.to_string())
        })
        .collect()
}

impl ScenarioFile {
    pub fn parse(json: &str) -> Result<Self, String> {
        let scenario: Self =
            serde_json::from_str(json).map_err(|error| format!("scenario: {error}"))?;
        if scenario.format != SCENARIO_FORMAT {
            return Err(format!(
                "scenario format {:?} is not {SCENARIO_FORMAT:?}",
                scenario.format
            ));
        }
        if scenario.protocol_id != PROTOCOL_ID {
            return Err(format!(
                "the scenario's commands are protocol {:#08x}, this build reads {PROTOCOL_ID:#08x}",
                scenario.protocol_id
            ));
        }
        if scenario.ticks > MAX_SCENARIO_TICKS {
            return Err(format!(
                "the scenario lasts {} ticks, at most {MAX_SCENARIO_TICKS} replay",
                scenario.ticks
            ));
        }
        Ok(scenario)
    }

    fn seed(&self) -> Result<u64, String> {
        self.seed
            .parse()
            .map_err(|_| format!("seed {:?} is not a u64", self.seed))
    }

    /// The commands in application order, decoded, with their bytes.
    fn commands(&self) -> Result<Vec<(u32, Vec<u8>, ZoneCommand)>, String> {
        let mut commands = self
            .commands
            .iter()
            .map(|command| {
                let bytes = hex_bytes(&command.bytes)?;
                let decoded = decode_command(&bytes)
                    .map_err(|error| format!("command at tick {}: {error:?}", command.tick))?;
                Ok((command.tick, bytes, decoded))
            })
            .collect::<Result<Vec<_>, String>>()?;
        // Stable: commands of one tick keep their recorded order.
        commands.sort_by_key(|(tick, ..)| *tick);
        Ok(commands)
    }
}

/// A simulated network between the scenario's player and the lab world (#415, Atlas 5.9.6): each
/// input arrives one round trip (plus jitter) after its recorded tick, in order. The presets are
/// illustrative, not production thresholds.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Network {
    /// The round trip: the projection's way to the player and the input's way back.
    pub round_trip_ms: u32,
    /// Each input arrives up to this much later again, deterministically per input and seed.
    pub jitter_ms: u32,
}

/// The longest simulated round trip plus jitter: two seconds.
pub const MAX_NETWORK_MS: u32 = 2_000;

impl Network {
    /// No network: the local arena.
    pub const LOCAL: Self = Self {
        round_trip_ms: 0,
        jitter_ms: 0,
    };

    pub fn parse(json: &str) -> Result<Self, String> {
        let network: Self =
            serde_json::from_str(json).map_err(|error| format!("network: {error}"))?;
        if network.round_trip_ms.saturating_add(network.jitter_ms) > MAX_NETWORK_MS {
            return Err(format!(
                "a simulated network delays at most {MAX_NETWORK_MS} ms"
            ));
        }
        Ok(network)
    }

    /// The ticks input `index` of a scenario seeded `seed` travels.
    fn delay_ticks(&self, seed: u64, index: usize) -> u32 {
        let jitter = u64::from(mmorpg_core::ticks_from_ms(self.jitter_ms));
        let roll = if jitter == 0 {
            0
        } else {
            let mut bytes = seed.to_be_bytes().to_vec();
            bytes.extend_from_slice(&(index as u64).to_be_bytes());
            fnv1a(FNV1A, &bytes) % (jitter + 1)
        };
        u32::from(mmorpg_core::ticks_from_ms(self.round_trip_ms)) + roll as u32
    }
}

/// The canonical-snapshot digest of the lab world.
pub fn digest(host: &LocalZoneHost) -> Result<u64, String> {
    let snapshot = host.zone().snapshot().map_err(|error| error.to_string())?;
    let bytes = encode_canonical_snapshot(&snapshot).map_err(|error| format!("{error:?}"))?;
    Ok(fnv1a(FNV1A, &bytes))
}

/// One replayed tick.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TickRecord {
    pub tick: u64,
    /// Per row of the lab ([`action_lab::REGIONS`]): `action·Phase`, or empty.
    pub regions: Vec<String>,
    pub events: Vec<String>,
    pub health: u32,
    pub resource: Option<u16>,
    /// The body centre in whole cm and its horizontal speed in cm/s after the tick's physics
    /// step (#413).
    pub position: [i32; 3],
    pub speed: u32,
    pub digest: String,
}

/// What one command led to.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandResult {
    pub index: usize,
    pub tick: u32,
    pub label: String,
    /// Errors the zone reported in the tick that applied it; empty when accepted.
    pub refused: Vec<String>,
    /// For a press that asks for a move, a jump or a roll: the first tick it began, before the
    /// next such press.
    pub effect_tick: Option<u64>,
    /// `effect_tick - tick`, the input-to-effect delay in ticks, network included.
    pub delay_ticks: Option<u64>,
    /// The scenario tick the input reached the zone at under the run's network; `None` when the
    /// scenario ended first.
    pub arrived_tick: Option<u32>,
    /// The move the press began.
    pub began: Option<String>,
    /// Whether the command asks the fighter to begin something.
    #[serde(skip)]
    pub asks: bool,
}

/// One move the fighter played.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MoveRecord {
    pub name: String,
    pub tick: u64,
    /// The hits it landed and the damage they dealt.
    pub hits: u32,
    pub damage: u32,
    /// Whether it strikes with the weapon, so landing nothing is a miss.
    pub cuts: bool,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    pub damage_dealt: u32,
    pub damage_taken: u32,
    pub refusals: u32,
    pub kills: u32,
    pub final_health: u32,
    pub final_resource: Option<u16>,
    pub final_digest: String,
}

/// A replay of a scenario under one configuration.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Run {
    pub config: String,
    pub config_name: String,
    pub baseline: bool,
    pub content_revision: String,
    /// The scenario was recorded on other content than this build's.
    pub content_changed: bool,
    /// The recording's final digest, when it was recorded under these rules.
    pub reproduces_recording: Option<bool>,
    pub ticks: Vec<TickRecord>,
    pub commands: Vec<CommandResult>,
    pub moves: Vec<MoveRecord>,
    pub summary: Summary,
    /// Explained diagnostics of this run (#383).
    pub findings: Vec<Finding>,
}

/// Whether `command` asks the fighter or its body to begin something.
fn asks(command: &ZoneCommand) -> bool {
    match command {
        ZoneCommand::Fight { input, .. } => matches!(
            input,
            FightInput::Basic | FightInput::Release | FightInput::Ability(_)
        ),
        ZoneCommand::Jump | ZoneCommand::Roll => true,
        _ => false,
    }
}

fn region_text((action, phase): (String, String)) -> String {
    if action.is_empty() {
        action
    } else {
        format!("{action}·{phase}")
    }
}

/// What the fighter was doing after a tick: the move and how far in, and whether its body rolls
/// or is in the air.
#[derive(Clone, Copy, Default)]
struct Doing {
    act: Option<(MoveRef, u16)>,
    rolling: bool,
    air: bool,
}

impl Doing {
    /// What began since `before`, if anything did.
    fn began(self, before: Self) -> Option<String> {
        match (self.act, before.act) {
            (Some((named, tick)), earlier)
                if earlier.is_none_or(|(other, at)| other != named || at >= tick) =>
            {
                Some(action_lab::move_name(named))
            }
            _ if self.rolling && !before.rolling => Some("roll".to_owned()),
            _ if self.air && !before.air => Some("jump".to_owned()),
            _ => None,
        }
    }
}

/// Replays `scenario` under `config` in a fresh lab world, its inputs crossing `network`.
pub fn run(scenario: &ScenarioFile, config: &Config, network: &Network) -> Result<Run, String> {
    let rules = config.rules()?;
    let commands = scenario.commands()?;
    let seed = scenario.seed()?;
    let setup = scenario.setup.setup()?;
    let (mut host, player) =
        LocalZoneHost::action_lab(setup, seed, Some(rules)).map_err(|error| error.to_string())?;
    let me = EntityRef::Player(player);
    let mut ticks = Vec::with_capacity(scenario.ticks as usize);
    let mut results: Vec<CommandResult> = Vec::with_capacity(commands.len());
    let mut moves: Vec<MoveRecord> = Vec::new();
    let mut summary = Summary::default();
    let (mut next, mut sequence) = (0, 0);
    // Inputs on their way, in order: arrival tick and result index.
    let mut travelling = std::collections::VecDeque::new();
    let mut last_arrival = 0;
    // The press still waiting for what it asked for.
    let mut waiting: Option<usize> = None;
    let mut before = Doing::default();
    for tick in 0..scenario.ticks {
        while let Some((at, _, command)) = commands.get(next).filter(|(at, ..)| *at == tick) {
            // In order: an input never overtakes an earlier one.
            last_arrival = (at + network.delay_ticks(seed, next)).max(last_arrival);
            travelling.push_back((last_arrival, results.len()));
            results.push(CommandResult {
                index: next,
                tick: *at,
                label: format!("{command:?}"),
                refused: Vec::new(),
                effect_tick: None,
                delay_ticks: None,
                arrived_tick: None,
                began: None,
                asks: asks(command),
            });
            next += 1;
        }
        let mut delivered = Vec::new();
        while let Some(&(_, index)) = travelling.front().filter(|(at, _)| *at == tick) {
            travelling.pop_front();
            let result = &mut results[index];
            result.arrived_tick = Some(tick);
            if result.asks {
                waiting = Some(index);
            }
            sequence += 1;
            host.submit(player, sequence, &commands[result.index].1)
                .map_err(|error| error.to_string())?;
            delivered.push(index);
        }
        host.tick().map_err(|error| error.to_string())?;
        let zone = host.zone();
        let projection = zone
            .snapshot_for_player(player)
            .map_err(|error| error.to_string())?;
        let snapshot = zone.snapshot().map_err(|error| error.to_string())?;
        let mut players = snapshot.players.iter();
        let body = players
            .find(|candidate| candidate.player_id == player)
            .ok_or("the lab character is missing")?;
        let class = body.combat.abilities.class.map(|choice| choice.class);
        let arms = zone.fight_view(player).ok_or("no fighter")?.arms;
        let kit = rules.kit(arms, class);
        let fighter = &body.combat.fight.fighter;
        let now = Doing {
            act: fighter.act.map(|act| (act.mv, act.tick)),
            rolling: fighter.body.rolling.is_some(),
            air: fighter.body.air,
        };
        if let Some(began) = now.began(before) {
            if let Some((named, _)) = now.act
                && began == action_lab::move_name(named)
            {
                moves.push(MoveRecord {
                    name: began.clone(),
                    tick: projection.tick,
                    hits: 0,
                    damage: 0,
                    cuts: kit
                        .kit
                        .mv(named)
                        .is_some_and(|one| one.motion.cut.is_some()),
                });
            }
            if let Some(index) = waiting.take() {
                let result = &mut results[index];
                result.effect_tick = Some(projection.tick);
                result.delay_ticks = Some(projection.tick - u64::from(result.tick));
                result.began = Some(began);
            }
        }
        before = now;
        for hit in zone.fight_hits(player) {
            summary.damage_dealt += hit.amount;
            if let Some(last) = moves.last_mut() {
                last.hits += 1;
                last.damage += hit.amount;
            }
        }
        let mut events = Vec::with_capacity(projection.events.len());
        for event in &projection.events {
            match *event {
                ZoneEvent::Error { code, .. } => {
                    summary.refusals += 1;
                    for &index in &delivered {
                        results[index].refused.push(name(code));
                    }
                }
                ZoneEvent::DamageTaken { target, amount, .. } if target == me => {
                    summary.damage_taken += u32::from(amount);
                }
                ZoneEvent::Died {
                    killer: Some(killer),
                    ..
                } if killer == me => summary.kills += 1,
                _ => {}
            }
            events.push(name(event));
        }
        let state = projection.viewer;
        summary.final_health = state.health;
        summary.final_resource = state.resource.map(|resource| resource.value);
        let hz = f32::from(mmorpg_core::TICK_HZ);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let (position, speed) = (
            body.position.map(|axis| axis.round() as i32),
            (body.velocity[0].hypot(body.velocity[2]) * hz).round() as u32,
        );
        let bytes = encode_canonical_snapshot(&snapshot).map_err(|error| format!("{error:?}"))?;
        ticks.push(TickRecord {
            tick: projection.tick,
            regions: action_lab::regions(kit, body).map(region_text).into(),
            events,
            health: state.health,
            resource: summary.final_resource,
            position,
            speed,
            digest: format!("{:016x}", fnv1a(FNV1A, &bytes)),
        });
    }
    let last = ticks.last();
    summary.final_digest = last.map(|tick| tick.digest.clone()).unwrap_or_default();
    // The rules are part of the content: what the scenario was recorded on is the shipped content.
    let shipped = crate::host::hosted_content().revision().to_string();
    let identity = identity(rules);
    let mut run = Run {
        config_name: config.name.clone(),
        baseline: rules == authored_fight_rules(),
        content_changed: shipped != scenario.content_revision,
        content_revision: shipped,
        reproduces_recording: scenario
            .recorded
            .as_ref()
            .filter(|recorded| recorded.config == identity)
            .map(|recorded| recorded.digest == summary.final_digest),
        config: identity,
        ticks,
        commands: results,
        moves,
        summary,
        findings: Vec::new(),
    };
    run.findings = lab_diagnostics::diagnose(&run);
    Ok(run)
}

/// A tick where the two runs differ in what the lab shows.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Difference {
    pub tick: u64,
    pub a: TickRecord,
    pub b: TickRecord,
}

/// The same scenario under two configurations.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Comparison {
    pub a: Run,
    pub b: Run,
    /// The first tick whose canonical state differs; `None` when the runs agree.
    pub diverges_at: Option<u64>,
    /// Ticks whose regions, events, health or resource differ, at most 200.
    pub differences: Vec<Difference>,
    /// Moves that landed under A and miss or never begin under B (#383).
    pub regressions: Vec<Finding>,
}

/// Runs `scenario` under `a` and `b` across one `network` and reports where they diverge.
pub fn compare(
    scenario: &ScenarioFile,
    a: &Config,
    b: &Config,
    network: &Network,
) -> Result<Comparison, String> {
    let a = run(scenario, a, network)?;
    let b = run(scenario, b, network)?;
    let diverges_at = a
        .ticks
        .iter()
        .zip(&b.ticks)
        .find(|(left, right)| left.digest != right.digest)
        .map(|(left, _)| left.tick);
    let shown = |tick: &TickRecord| {
        (
            tick.regions.clone(),
            tick.events.clone(),
            tick.health,
            tick.resource,
            tick.position,
        )
    };
    let differences = a
        .ticks
        .iter()
        .zip(&b.ticks)
        .filter(|(left, right)| shown(left) != shown(right))
        .take(200)
        .map(|(left, right)| Difference {
            tick: left.tick,
            a: left.clone(),
            b: right.clone(),
        })
        .collect();
    let regressions = lab_diagnostics::regressions(&a, &b, diverges_at);
    Ok(Comparison {
        a,
        b,
        diverges_at,
        differences,
        regressions,
    })
}

/// A configuration's identity and validation: `{identity, baseline, sampledSword, error}`.
#[must_use]
pub fn check(json: &str) -> Value {
    match Config::parse(json).and_then(|config| Ok((config.rules()?, config.sampled_sword()))) {
        Ok((rules, sampled)) => serde_json::json!({
            "identity": identity(rules),
            "baseline": rules == authored_fight_rules(),
            "sampledSword": sampled,
            "error": null,
        }),
        Err(error) => serde_json::json!({
            "identity": null, "baseline": false, "sampledSword": false, "error": error,
        }),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use mmorpg_core::FightAim;
    use mmorpg_protocol::encode_command;

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|byte| format!("{byte:02x}")).collect()
    }

    /// A Warden at the wolves, for 90 ticks.
    pub(crate) fn scenario(commands: &[(u32, ZoneCommand)]) -> ScenarioFile {
        ScenarioFile {
            format: SCENARIO_FORMAT.to_owned(),
            name: "test".to_owned(),
            setup: SetupDto {
                class_name: "warden".to_owned(),
                level: 6,
                gear: "standard".to_owned(),
                main_hand: 0,
                resource: Some(60),
                mastery: None,
            },
            seed: "0".to_owned(),
            content_revision: crate::host::hosted_content().revision().to_string(),
            protocol_id: PROTOCOL_ID,
            ticks: 90,
            commands: commands
                .iter()
                .map(|(tick, command)| CommandDto {
                    tick: *tick,
                    bytes: hex(&encode_command(*command)),
                })
                .collect(),
            recorded: None,
        }
    }

    pub(crate) fn press(input: FightInput) -> ZoneCommand {
        let aim = FightAim {
            yaw: 49_152,
            pitch: 0,
        };
        ZoneCommand::Fight { input, aim }
    }

    pub(crate) fn edit(file: &str, path: &str, value: impl Into<Value>) -> Edit {
        Edit {
            file: file.to_owned(),
            path: path.to_owned(),
            value: value.into(),
        }
    }

    #[test]
    fn edits_are_checked_by_the_loader_and_isolated() {
        let baseline = Config::baseline();
        let json = serde_json::to_string(&baseline).unwrap();
        assert_eq!(Config::parse(&json).unwrap(), baseline);
        assert_eq!(check(&json)["baseline"], true);
        // The shipped files compile to the shipped rules, an edit back to a shipped value too.
        assert_eq!(
            fight_experiment(&fight_rule_files(), true).unwrap(),
            authored_fight_rules()
        );
        let mut config = baseline.clone();
        config.name = "Faster chop".to_owned();
        config.edits = vec![edit(SWORD, "/chain/2/recovery_ms", 200)];
        let rules = config.rules().unwrap();
        assert_ne!(rules, authored_fight_rules());
        // The name is not part of the identity, and the same rules are kept once.
        config.name = "Renamed".to_owned();
        assert!(std::ptr::eq(config.rules().unwrap(), rules));
        // What the loader refuses is refused here, with its words.
        for (file, path, value) in [
            (SWORD, "/chain/2/recovery_ms", Value::from("soon")),
            (SWORD, "/chain/2/motion", Value::from("no-such-motion")),
            (SWORD, "/chain/9/recovery_ms", Value::from(1)),
            ("feel/movement.json", "/walk/stop_ms", Value::from(1)),
        ] {
            let mut broken = Config::baseline();
            broken.edits = vec![edit(file, path, value)];
            assert!(broken.rules().is_err(), "{file} {path}");
        }
        assert!(
            Config::parse(r#"{"format":"mmorpg-action-lab-config","name":"x","edits":[]}"#)
                .is_err()
        );
    }

    #[test]
    fn editing_the_sword_chains_timing_plays_it_posed() {
        let mut config = Config::baseline();
        config.edits = vec![edit(SWORD, "/chain/0/strike/damage_percent", 150)];
        assert!(config.sampled_sword(), "its damage keeps the take");
        config.edits = vec![edit(MOTIONS, "/motions/sword-cut-1/ms", 300)];
        assert!(!config.sampled_sword());
        let scenario = scenario(&[
            (2, press(FightInput::Basic)),
            (3, press(FightInput::BasicUp)),
        ]);
        let shipped = run(&scenario, &Config::baseline(), &Network::LOCAL).unwrap();
        let quicker = run(&scenario, &config, &Network::LOCAL).unwrap();
        let startup = |run: &Run| {
            let ticks = run.ticks.iter();
            ticks
                .filter(|tick| tick.regions[1] == "chain 1·Startup")
                .count()
        };
        assert_ne!(startup(&shipped), startup(&quicker));
    }

    #[test]
    fn a_scenario_replays_deterministically_and_compares() {
        let scenario = scenario(&[
            (2, ZoneCommand::Jump),
            (50, press(FightInput::Basic)),
            (51, press(FightInput::BasicUp)),
        ]);
        let baseline = Config::baseline();
        let first = run(&scenario, &baseline, &Network::LOCAL).unwrap();
        assert_eq!(first, run(&scenario, &baseline, &Network::LOCAL).unwrap());
        assert!(first.baseline && !first.content_changed);
        assert_eq!(first.ticks.len(), 90);
        assert_eq!(first.commands[0].began.as_deref(), Some("jump"));
        assert_eq!(first.commands[1].began.as_deref(), Some("chain 1"));
        assert_eq!(first.commands[1].delay_ticks, Some(1));
        let same = compare(&scenario, &baseline, &baseline, &Network::LOCAL).unwrap();
        assert_eq!(same.diverges_at, None);
        assert!(same.differences.is_empty() && same.regressions.is_empty());
        // A longer recovery is a later end of the same move.
        let mut slower = baseline.clone();
        slower.edits = vec![edit("fight/tuning.json", "/feel/pace_percent", 220)];
        let changed = compare(&scenario, &baseline, &slower, &Network::LOCAL).unwrap();
        assert!(changed.diverges_at.is_some_and(|tick| tick > 50));
    }

    #[test]
    fn a_recording_is_reproduced_only_under_its_rules() {
        let mut scenario = scenario(&[(5, press(FightInput::Ability(0)))]);
        let first = run(&scenario, &Config::baseline(), &Network::LOCAL).unwrap();
        scenario.recorded = Some(RecordedDto {
            config: first.config.clone(),
            digest: first.summary.final_digest.clone(),
        });
        let again = run(&scenario, &Config::baseline(), &Network::LOCAL).unwrap();
        assert_eq!(again.reproduces_recording, Some(true));
        let mut other = Config::baseline();
        other.edits = vec![edit("fight/tuning.json", "/bar/gain_percent", 9)];
        let other = run(&scenario, &other, &Network::LOCAL).unwrap();
        assert_eq!(other.reproduces_recording, None);
    }

    #[test]
    fn a_network_delays_every_input_in_order() {
        let scenario = scenario(&[
            (5, press(FightInput::Basic)),
            (6, press(FightInput::BasicUp)),
        ]);
        let network = Network {
            round_trip_ms: 100,
            jitter_ms: 40,
        };
        let run = run(&scenario, &Config::baseline(), &network).unwrap();
        let arrived: Vec<_> = run
            .commands
            .iter()
            .map(|one| one.arrived_tick.unwrap())
            .collect();
        assert!(arrived[0] >= 11 && arrived[1] >= arrived[0], "{arrived:?}");
        assert_eq!(
            run.commands[0].delay_ticks,
            Some(u64::from(arrived[0]) - 5 + 1)
        );
        assert!(Network::parse(r#"{"roundTripMs":1900,"jitterMs":200}"#).is_err());
    }
}
