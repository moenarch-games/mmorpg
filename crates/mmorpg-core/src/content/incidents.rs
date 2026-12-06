//! Greyhaven's incident tuning (#1570): how often and how hard each public incident comes, the
//! knobs a designer turns during playtests. Each incident has its own committed file,
//! `content/greyhaven/incidents/<incident>.json`, with named fields in readable units (zone
//! clock times, zone hours, real seconds and minutes, metres) and the design notes beside them.
//! Each is parsed once, into ticks and units, the first time a simulation asks for it, and
//! handed to Greyhaven's [`crate::ruleset::Ruleset`] (#1633); the
//! incident modules ([`crate::raid`], [`crate::cart`], [`crate::hunt`], [`crate::crossing`],
//! [`crate::supply`], [`crate::flock`], [`crate::patrol`]) read the parsed values and never the
//! files.
//!
//! The values decide gameplay in every zone, so [`fingerprint`] feeds every
//! [`crate::ZoneContent::revision`] (ADR 0006). Capacity and encoding bounds (`MAX_*`) and the
//! reaches clients mirror stay in code.

use crate::content::sources::{self, File, Note, Sources, shape};
use serde::Deserialize;

use crate::raid::MAX_RAID_PHASES;
use crate::routine::{DAY_TICKS, HOUR_TICKS};
use crate::{TICK_HZ, long_ticks_from_ms};

/// The night raid's tuning ([`crate::raid`]).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RaidTuning {
    /// The nightly check, in ticks since midnight.
    pub trigger_time: u32,
    /// `[won, in]` nights are raid nights.
    pub trigger_nights: [u64; 2],
    /// A new incident against the same target waits this long after the last one resolved.
    pub cooldown_ticks: u32,
    /// Forewarning signs lie on the approach from this time of day until the nightly check.
    pub forewarning_time: u32,
    /// `[won, in]` of the nights without a raid still show signs.
    pub false_alarm_nights: [u64; 2],
    /// Each accepted preparation takes this share off every raider's hit on the objective.
    pub prepared_hit_percent: u32,
    /// Assault phases per incident, `1..=MAX_RAID_PHASES`.
    pub phases: u8,
    /// One assault phase lasts this long.
    pub phase_ticks: u32,
    /// Raiders each phase commits for one participant, one per phase …
    pub wave_base: Vec<u8>,
    /// … plus this many for each further participant …
    pub wave_per_extra_participant: u8,
    /// … and at most this many.
    pub wave_max: u8,
    /// A staging slot counts as watched while a player is this close to it.
    pub staging_watch_radius_units: i32,
    /// The objective's full integrity.
    pub objective_integrity: u32,
    /// One integrity point grows back every this many ticks.
    pub recovery_ticks_per_point: u32,
    /// One accepted aid action gives the objective back this many integrity points.
    pub aid_restore_points: u32,
    /// An injured guard's projected health.
    pub injured_health_percent: u8,
    /// Survivors reinforce the camp this long.
    pub camp_stay_ticks: u32,
    /// A retreating raider not at the camp after this long leaves once no player is near.
    pub retreat_timeout_ticks: u32,
    /// A defence's open aid tasks close by themselves this long after it.
    pub civilian_recovery_ticks: u32,
    /// Players this close to the objective see the raid's signals.
    pub signal_radius_units: i32,
    /// The minimap's disturbance circle's radius …
    pub area_radius_units: i32,
    /// … centred this far from the objective's centre.
    pub area_offset_units: [i32; 2],
    /// Players who fought the raid count as participants while this close to the objective.
    pub participant_radius_units: i32,
    /// What a defender or helper earns once per incident.
    pub reward_experience: u32,
    pub reward_copper: u32,
    /// What a rewarded participant still near a defended objective earns more (#916).
    pub defence_experience: u32,
}

/// The merchant's cart journey's tuning ([`crate::cart`]).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CartTuning {
    /// `[won, in]` days the bandits wait on the road.
    pub ambush_days: [u64; 2],
    /// The merchant holds at the robbery site this long before it gives the cart up.
    pub hold_ticks: u32,
    /// Robbers stay over the spoils this long after the merchant flees.
    pub linger_ticks: u32,
    /// A merchant under threat's projected health.
    pub threatened_health_percent: u8,
    /// A robbed merchant's projected health.
    pub robbed_health_percent: u8,
    /// What a defender earns once per incident.
    pub reward_experience: u32,
    pub reward_copper: u32,
}

/// The hunter's outing's tuning ([`crate::hunt`]).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HuntTuning {
    /// `[won, in]` days the game turns on the hunter.
    pub confrontation_days: [u64; 2],
    /// A hurt hunter's projected health.
    pub injured_health_percent: u8,
    /// A successful hunter carries its catch at its post this long after it is back.
    pub dress_ticks: u32,
}

/// The ford crossing's tuning ([`crate::crossing`]).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CrossingTuning {
    /// The cart rolls this many units a tick.
    pub cart_units_per_tick: i32,
    /// A raider this close to the cart strikes it, and the cart halts while one stands there.
    pub strike_reach_units: i32,
    /// A crossing this long has failed: the cart is lost.
    pub crossing_ticks: u32,
    /// After a crossing the cart stands this long before the carter is back at his post.
    pub rest_ticks: u32,
}

/// The supply patrols' tuning ([`crate::supply`]).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SupplyTuning {
    /// Players this close to the carrier's body share its interception.
    pub intercept_radius_units: i32,
    /// A march this long has slipped through: it ends as arrived.
    pub march_ticks: u32,
    /// A patrol rests this long after a run before it may be called again.
    pub rest_ticks: u32,
}

/// The livestock's tuning ([`crate::flock`]).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FlockTuning {
    /// A stray shies from a living player this close.
    pub shy_radius_units: i32,
    /// A driven stray trots this many units per tick.
    pub stray_units_per_tick: i32,
    /// A stray driven home grazes in its pen this long before it slips out again.
    pub pen_rest_ticks: u32,
    /// A stray alone or stuck away from its scatter point this long bolts back there.
    pub stray_timeout_ticks: u16,
    /// A prowler at its gap is held there this long by the bait or snare laid there.
    pub gap_hold_ticks: u16,
    /// A watch lasts at most this long.
    pub watch_ticks: u32,
    /// After a watch the flock stands whole again this long after.
    pub recover_ticks: u32,
}

/// The coordinated patrols' tuning ([`crate::patrol`]).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PatrolTuning {
    /// A patrol has `[fewest, most]` members.
    pub size: [usize; 2],
    /// The share of its swing interval a skirmisher spends out of reach after a swing.
    pub recovery_percent: u16,
    /// How far beyond its reach a recovering skirmisher stands.
    pub recovery_standoff_units: i32,
    /// A marksman backs away from a target closer than this …
    pub marksman_min_units: i32,
    /// … and closes on one beyond this.
    pub marksman_max_units: i32,
}

/// Every incident's tuning.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct IncidentTuning {
    pub raid: RaidTuning,
    pub cart: CartTuning,
    pub hunt: HuntTuning,
    pub crossing: CrossingTuning,
    pub supply: SupplyTuning,
    pub flock: FlockTuning,
    pub patrol: PatrolTuning,
}

macro_rules! source {
    ($incident:literal) => {
        (
            $incident,
            include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../content/greyhaven/incidents/",
                $incident,
                ".json"
            )),
        )
    };
}

const FILES: Files<'static> = [
    source!("raid"),
    source!("cart"),
    source!("hunt"),
    source!("crossing"),
    source!("supply"),
    source!("flock"),
    source!("patrol"),
];

fn path(incident: &str) -> String {
    format!("greyhaven/incidents/{incident}.json")
}

/// The incident files the loaders read (#1591).
pub(crate) fn files() -> Vec<File> {
    let file = |(incident, text): (&'static str, &'static str), kind, shape| {
        File::new(path(incident), kind, text, shape)
    };
    let [raid, cart, hunt, crossing, supply, flock, patrol] = FILES;
    vec![
        file(raid, "incident-raid", shape::<RaidSource>),
        file(cart, "incident-cart", shape::<CartSource>),
        file(hunt, "incident-hunt", shape::<HuntSource>),
        file(crossing, "incident-crossing", shape::<CrossingSource>),
        file(supply, "incident-supply", shape::<SupplySource>),
        file(flock, "incident-flock", shape::<FlockSource>),
        file(patrol, "incident-patrol", shape::<PatrolSource>),
    ]
}

/// Every incident's tuning in `sources`.
pub(crate) fn load(sources: Sources) -> Result<IncidentTuning, String> {
    parse(FILES.map(|(incident, text)| (incident, sources.text(&path(incident), text))))
}

#[cfg(test)]
pub(crate) fn schemas() -> Vec<(&'static str, schemars::Schema)> {
    vec![
        ("incident-raid", schemars::schema_for!(RaidSource)),
        ("incident-cart", schemars::schema_for!(CartSource)),
        ("incident-hunt", schemars::schema_for!(HuntSource)),
        ("incident-crossing", schemars::schema_for!(CrossingSource)),
        ("incident-supply", schemars::schema_for!(SupplySource)),
        ("incident-flock", schemars::schema_for!(FlockSource)),
        ("incident-patrol", schemars::schema_for!(PatrolSource)),
    ]
}

/// Greyhaven's committed incident tuning, for its [`crate::ruleset::Ruleset`].
pub(crate) fn committed() -> IncidentTuning {
    load(sources::active()).expect("committed Greyhaven incident tuning is valid")
}

/// Every incident's tuning, from the running game's [`crate::ruleset::Ruleset`].
///
/// # Panics
///
/// If the running game has no incidents.
#[must_use]
pub fn tuning() -> &'static IncidentTuning {
    crate::ruleset::active()
        .incidents()
        .expect("the running game's ruleset has incident tuning")
}

/// The night raid's committed tuning.
#[must_use]
pub fn raid() -> &'static RaidTuning {
    &tuning().raid
}

/// The cart journey's committed tuning.
#[must_use]
pub fn cart() -> &'static CartTuning {
    &tuning().cart
}

/// The hunter's outing's committed tuning.
#[must_use]
pub fn hunt() -> &'static HuntTuning {
    &tuning().hunt
}

/// The ford crossing's committed tuning.
#[must_use]
pub fn crossing() -> &'static CrossingTuning {
    &tuning().crossing
}

/// The supply patrols' committed tuning.
#[must_use]
pub fn supply() -> &'static SupplyTuning {
    &tuning().supply
}

/// The livestock's committed tuning.
#[must_use]
pub fn flock() -> &'static FlockTuning {
    &tuning().flock
}

/// The coordinated patrols' committed tuning.
#[must_use]
pub fn patrol() -> &'static PatrolTuning {
    &tuning().patrol
}

/// Every parsed value in a fixed order, for the content revision: the parsed ticks and units,
/// not the files' text, so notes and formatting move nothing.
pub(crate) fn fingerprint() -> &'static [u64] {
    crate::ruleset::active().incident_fingerprint()
}

#[allow(clippy::cast_sign_loss)]
pub(crate) fn words(tuning: &IncidentTuning) -> Vec<u64> {
    let IncidentTuning {
        raid,
        cart,
        hunt,
        crossing,
        supply,
        flock,
        patrol,
    } = tuning;
    let signed = |value: i32| u64::from(value as u32);
    let mut words = vec![
        u64::from(raid.trigger_time),
        raid.trigger_nights[0],
        raid.trigger_nights[1],
        u64::from(raid.cooldown_ticks),
        u64::from(raid.forewarning_time),
        raid.false_alarm_nights[0],
        raid.false_alarm_nights[1],
        u64::from(raid.prepared_hit_percent),
        u64::from(raid.phases),
        u64::from(raid.phase_ticks),
    ];
    words.extend(raid.wave_base.iter().map(|&raiders| u64::from(raiders)));
    words.extend([
        u64::from(raid.wave_per_extra_participant),
        u64::from(raid.wave_max),
        signed(raid.staging_watch_radius_units),
        u64::from(raid.objective_integrity),
        u64::from(raid.recovery_ticks_per_point),
        u64::from(raid.aid_restore_points),
        u64::from(raid.injured_health_percent),
        u64::from(raid.camp_stay_ticks),
        u64::from(raid.retreat_timeout_ticks),
        u64::from(raid.civilian_recovery_ticks),
        signed(raid.signal_radius_units),
        signed(raid.area_radius_units),
        signed(raid.area_offset_units[0]),
        signed(raid.area_offset_units[1]),
        signed(raid.participant_radius_units),
        u64::from(raid.reward_experience),
        u64::from(raid.reward_copper),
        u64::from(raid.defence_experience),
        cart.ambush_days[0],
        cart.ambush_days[1],
        u64::from(cart.hold_ticks),
        u64::from(cart.linger_ticks),
        u64::from(cart.threatened_health_percent),
        u64::from(cart.robbed_health_percent),
        u64::from(cart.reward_experience),
        u64::from(cart.reward_copper),
        hunt.confrontation_days[0],
        hunt.confrontation_days[1],
        u64::from(hunt.injured_health_percent),
        u64::from(hunt.dress_ticks),
        signed(crossing.cart_units_per_tick),
        signed(crossing.strike_reach_units),
        u64::from(crossing.crossing_ticks),
        u64::from(crossing.rest_ticks),
        signed(supply.intercept_radius_units),
        u64::from(supply.march_ticks),
        u64::from(supply.rest_ticks),
        signed(flock.shy_radius_units),
        signed(flock.stray_units_per_tick),
        u64::from(flock.pen_rest_ticks),
        u64::from(flock.stray_timeout_ticks),
        u64::from(flock.gap_hold_ticks),
        u64::from(flock.watch_ticks),
        u64::from(flock.recover_ticks),
        patrol.size[0] as u64,
        patrol.size[1] as u64,
        u64::from(patrol.recovery_percent),
        signed(patrol.recovery_standoff_units),
        signed(patrol.marksman_min_units),
        signed(patrol.marksman_max_units),
    ]);
    words
}

// --- The files ---------------------------------------------------------------------------------

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct RaidSource {
    version: u32,
    #[serde(rename = "note")]
    _note: Note,
    trigger: RaidTrigger,
    forewarning: RaidForewarning,
    assault: RaidAssault,
    barn: RaidBarn,
    retreat: RaidRetreat,
    defence: RaidDefence,
    signals: RaidSignals,
    participation: RaidParticipation,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct RaidTrigger {
    #[serde(rename = "note")]
    _note: Note,
    check_at: String,
    raid_nights: NightOdds,
    cooldown_zone_hours: f64,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct RaidForewarning {
    #[serde(rename = "note")]
    _note: Note,
    from: String,
    false_alarm_nights: NightOdds,
    prepared_hit_percent: u32,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct RaidAssault {
    #[serde(rename = "note")]
    _note: Note,
    phase_seconds: f64,
    waves: Vec<Wave>,
    extra_raiders_per_participant: u8,
    raiders_at_most: u8,
    staging_watch_radius_m: f64,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct Wave {
    raiders: u8,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct RaidBarn {
    #[serde(rename = "note")]
    _note: Note,
    integrity: u32,
    full_recovery_minutes: f64,
    aid_restore_points: u32,
    injured_guard_health_percent: u8,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct RaidRetreat {
    #[serde(rename = "note")]
    _note: Note,
    camp_stay_minutes: f64,
    timeout_minutes: f64,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct RaidDefence {
    #[serde(rename = "note")]
    _note: Note,
    civilian_recovery_minutes: f64,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct RaidSignals {
    #[serde(rename = "note")]
    _note: Note,
    radius_m: f64,
    disturbance_radius_m: f64,
    disturbance_offset_m: [f64; 2],
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct RaidParticipation {
    #[serde(rename = "note")]
    _note: Note,
    radius_m: f64,
    experience: u32,
    copper: u32,
    defence_experience: u32,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct CartSource {
    version: u32,
    #[serde(rename = "note")]
    _note: Note,
    ambush: CartAmbush,
    outcome: CartOutcomeSource,
    reward: Reward,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct CartAmbush {
    #[serde(rename = "note")]
    _note: Note,
    ambush_days: DayOdds,
    hold_seconds: f64,
    threatened_health_percent: u8,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct CartOutcomeSource {
    #[serde(rename = "note")]
    _note: Note,
    robbed_health_percent: u8,
    linger_seconds: f64,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct Reward {
    #[serde(rename = "note")]
    _note: Note,
    experience: u32,
    copper: u32,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct HuntSource {
    version: u32,
    #[serde(rename = "note")]
    _note: Note,
    confrontation: HuntConfrontation,
    catch: HuntCatch,
    hurt: HuntHurt,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct HuntConfrontation {
    #[serde(rename = "note")]
    _note: Note,
    confrontation_days: DayOdds,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct HuntCatch {
    #[serde(rename = "note")]
    _note: Note,
    dress_zone_hours: f64,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct HuntHurt {
    #[serde(rename = "note")]
    _note: Note,
    injured_health_percent: u8,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct CrossingSource {
    version: u32,
    #[serde(rename = "note")]
    _note: Note,
    cart: CrossingCart,
    timing: CrossingTiming,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct CrossingCart {
    #[serde(rename = "note")]
    _note: Note,
    speed_m_per_s: f64,
    strike_reach_m: f64,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct CrossingTiming {
    #[serde(rename = "note")]
    _note: Note,
    lost_after_minutes: f64,
    rest_seconds: f64,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct SupplySource {
    version: u32,
    #[serde(rename = "note")]
    _note: Note,
    interception: SupplyInterception,
    timing: SupplyTiming,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct SupplyInterception {
    #[serde(rename = "note")]
    _note: Note,
    radius_m: f64,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct SupplyTiming {
    #[serde(rename = "note")]
    _note: Note,
    march_minutes: f64,
    rest_seconds: f64,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct FlockSource {
    version: u32,
    #[serde(rename = "note")]
    _note: Note,
    stray: FlockStray,
    watch: FlockWatch,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct FlockStray {
    #[serde(rename = "note")]
    _note: Note,
    shy_radius_m: f64,
    trot_m_per_s: f64,
    pen_rest_seconds: f64,
    bolt_after_seconds: f64,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct FlockWatch {
    #[serde(rename = "note")]
    _note: Note,
    gap_hold_seconds: f64,
    length_minutes: f64,
    recover_seconds: f64,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct PatrolSource {
    version: u32,
    #[serde(rename = "note")]
    _note: Note,
    members: PatrolMembers,
    skirmisher: PatrolSkirmisher,
    marksman: PatrolMarksman,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct PatrolMembers {
    #[serde(rename = "note")]
    _note: Note,
    fewest: usize,
    most: usize,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct PatrolSkirmisher {
    #[serde(rename = "note")]
    _note: Note,
    recovery_percent: u16,
    recovery_standoff_m: f64,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct PatrolMarksman {
    #[serde(rename = "note")]
    _note: Note,
    nearest_m: f64,
    farthest_m: f64,
}

/// `nights` of every `in` nights win the roll.
#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct NightOdds {
    nights: u64,
    #[serde(rename = "in")]
    of: u64,
}

/// `days` of every `in` days win the roll.
#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct DayOdds {
    days: u64,
    #[serde(rename = "in")]
    of: u64,
}

// --- Parsing -----------------------------------------------------------------------------------

type Files<'a> = [(&'static str, &'a str); 7];

fn parse(files: Files<'_>) -> Result<IncidentTuning, String> {
    let [raid, cart, hunt, crossing, supply, flock, patrol] = files;
    Ok(IncidentTuning {
        raid: within(raid, parse_raid)?,
        cart: within(cart, parse_cart)?,
        hunt: within(hunt, parse_hunt)?,
        crossing: within(crossing, parse_crossing)?,
        supply: within(supply, parse_supply)?,
        flock: within(flock, parse_flock)?,
        patrol: within(patrol, parse_patrol)?,
    })
}

/// Parses one incident's file, naming it in any error.
fn within<S: serde::de::DeserializeOwned, T>(
    (incident, text): (&str, &str),
    parse: impl FnOnce(S) -> Result<T, String>,
) -> Result<T, String> {
    let source = serde_json::from_str(text).map_err(|error| error.to_string());
    source
        .and_then(parse)
        .map_err(|error| format!("incidents/{incident}.json: {error}"))
}

fn version(version: u32) -> Result<(), String> {
    if version == 1 {
        Ok(())
    } else {
        Err(format!("unknown version {version}"))
    }
}

fn parse_raid(source: RaidSource) -> Result<RaidTuning, String> {
    version(source.version)?;
    let RaidSource {
        trigger,
        forewarning,
        assault,
        barn,
        retreat,
        defence,
        signals,
        participation,
        ..
    } = source;
    let trigger_time = clock(&trigger.check_at, "trigger.check_at")?;
    let forewarning_time = clock(&forewarning.from, "forewarning.from")?;
    if forewarning_time >= trigger_time {
        return Err("forewarning.from must come before trigger.check_at".to_owned());
    }
    let phases = u8::try_from(assault.waves.len())
        .ok()
        .filter(|phases| (1..=MAX_RAID_PHASES).contains(phases))
        .ok_or_else(|| format!("assault.waves: 1 to {MAX_RAID_PHASES} waves"))?;
    if assault.waves.iter().any(|wave| wave.raiders == 0) {
        return Err("assault.waves: every wave needs a raider".to_owned());
    }
    if barn.integrity == 0 {
        return Err("barn.integrity must be positive".to_owned());
    }
    let full_recovery = seconds(
        barn.full_recovery_minutes * 60.0,
        "barn.full_recovery_minutes",
    )?;
    let recovery_ticks_per_point = ((full_recovery + barn.integrity / 2) / barn.integrity).max(1);
    Ok(RaidTuning {
        trigger_time,
        trigger_nights: odds(
            trigger.raid_nights.nights,
            trigger.raid_nights.of,
            "trigger.raid_nights",
        )?,
        cooldown_ticks: zone_hours(trigger.cooldown_zone_hours, "trigger.cooldown_zone_hours")?,
        forewarning_time,
        false_alarm_nights: odds(
            forewarning.false_alarm_nights.nights,
            forewarning.false_alarm_nights.of,
            "forewarning.false_alarm_nights",
        )?,
        prepared_hit_percent: percent(
            forewarning.prepared_hit_percent,
            "forewarning.prepared_hit_percent",
        )?,
        phases,
        phase_ticks: seconds(assault.phase_seconds, "assault.phase_seconds")?,
        wave_base: assault.waves.iter().map(|wave| wave.raiders).collect(),
        wave_per_extra_participant: assault.extra_raiders_per_participant,
        wave_max: assault.raiders_at_most,
        staging_watch_radius_units: metres(
            assault.staging_watch_radius_m,
            "assault.staging_watch_radius_m",
        )?,
        objective_integrity: barn.integrity,
        recovery_ticks_per_point,
        aid_restore_points: barn.aid_restore_points,
        injured_health_percent: percent(
            barn.injured_guard_health_percent,
            "barn.injured_guard_health_percent",
        )?,
        camp_stay_ticks: seconds(
            retreat.camp_stay_minutes * 60.0,
            "retreat.camp_stay_minutes",
        )?,
        retreat_timeout_ticks: seconds(retreat.timeout_minutes * 60.0, "retreat.timeout_minutes")?,
        civilian_recovery_ticks: seconds(
            defence.civilian_recovery_minutes * 60.0,
            "defence.civilian_recovery_minutes",
        )?,
        signal_radius_units: metres(signals.radius_m, "signals.radius_m")?,
        area_radius_units: metres(signals.disturbance_radius_m, "signals.disturbance_radius_m")?,
        area_offset_units: [
            signed_metres(
                signals.disturbance_offset_m[0],
                "signals.disturbance_offset_m",
            )?,
            signed_metres(
                signals.disturbance_offset_m[1],
                "signals.disturbance_offset_m",
            )?,
        ],
        participant_radius_units: metres(participation.radius_m, "participation.radius_m")?,
        reward_experience: participation.experience,
        reward_copper: participation.copper,
        defence_experience: participation.defence_experience,
    })
}

fn parse_cart(source: CartSource) -> Result<CartTuning, String> {
    version(source.version)?;
    let CartSource {
        ambush,
        outcome,
        reward,
        ..
    } = source;
    Ok(CartTuning {
        ambush_days: odds(
            ambush.ambush_days.days,
            ambush.ambush_days.of,
            "ambush.ambush_days",
        )?,
        hold_ticks: seconds(ambush.hold_seconds, "ambush.hold_seconds")?,
        linger_ticks: seconds(outcome.linger_seconds, "outcome.linger_seconds")?,
        threatened_health_percent: percent(
            ambush.threatened_health_percent,
            "ambush.threatened_health_percent",
        )?,
        robbed_health_percent: percent(
            outcome.robbed_health_percent,
            "outcome.robbed_health_percent",
        )?,
        reward_experience: reward.experience,
        reward_copper: reward.copper,
    })
}

fn parse_hunt(source: HuntSource) -> Result<HuntTuning, String> {
    version(source.version)?;
    let days = source.confrontation.confrontation_days;
    Ok(HuntTuning {
        confrontation_days: odds(days.days, days.of, "confrontation.confrontation_days")?,
        injured_health_percent: percent(
            source.hurt.injured_health_percent,
            "hurt.injured_health_percent",
        )?,
        dress_ticks: zone_hours(source.catch.dress_zone_hours, "catch.dress_zone_hours")?,
    })
}

fn parse_crossing(source: CrossingSource) -> Result<CrossingTuning, String> {
    version(source.version)?;
    let strike_reach_units = metres(source.cart.strike_reach_m, "cart.strike_reach_m")?;
    if strike_reach_units <= crate::crossing::STRIKE_STOP_UNITS {
        return Err(format!(
            "cart.strike_reach_m must exceed the {} cm a raider stops from the cart",
            crate::crossing::STRIKE_STOP_UNITS
        ));
    }
    Ok(CrossingTuning {
        cart_units_per_tick: speed(source.cart.speed_m_per_s, "cart.speed_m_per_s")?,
        strike_reach_units,
        crossing_ticks: seconds(
            source.timing.lost_after_minutes * 60.0,
            "timing.lost_after_minutes",
        )?,
        rest_ticks: seconds(source.timing.rest_seconds, "timing.rest_seconds")?,
    })
}

fn parse_supply(source: SupplySource) -> Result<SupplyTuning, String> {
    version(source.version)?;
    Ok(SupplyTuning {
        intercept_radius_units: metres(source.interception.radius_m, "interception.radius_m")?,
        march_ticks: seconds(source.timing.march_minutes * 60.0, "timing.march_minutes")?,
        rest_ticks: seconds(source.timing.rest_seconds, "timing.rest_seconds")?,
    })
}

fn parse_flock(source: FlockSource) -> Result<FlockTuning, String> {
    version(source.version)?;
    let FlockSource { stray, watch, .. } = source;
    let short = |value: f64, what: &str| {
        u16::try_from(seconds(value, what)?)
            .map_err(|_| format!("{what}: at most {} ticks", u16::MAX))
    };
    Ok(FlockTuning {
        shy_radius_units: metres(stray.shy_radius_m, "stray.shy_radius_m")?,
        stray_units_per_tick: speed(stray.trot_m_per_s, "stray.trot_m_per_s")?,
        pen_rest_ticks: seconds(stray.pen_rest_seconds, "stray.pen_rest_seconds")?,
        stray_timeout_ticks: short(stray.bolt_after_seconds, "stray.bolt_after_seconds")?,
        gap_hold_ticks: short(watch.gap_hold_seconds, "watch.gap_hold_seconds")?,
        watch_ticks: seconds(watch.length_minutes * 60.0, "watch.length_minutes")?,
        recover_ticks: seconds(watch.recover_seconds, "watch.recover_seconds")?,
    })
}

fn parse_patrol(source: PatrolSource) -> Result<PatrolTuning, String> {
    version(source.version)?;
    let PatrolSource {
        members,
        skirmisher,
        marksman,
        ..
    } = source;
    if members.fewest == 0 || members.fewest > members.most {
        return Err("members: need 1 <= fewest <= most".to_owned());
    }
    let marksman_min_units = metres(marksman.nearest_m, "marksman.nearest_m")?;
    let marksman_max_units = metres(marksman.farthest_m, "marksman.farthest_m")?;
    if marksman_min_units >= marksman_max_units {
        return Err("marksman.nearest_m must be below marksman.farthest_m".to_owned());
    }
    Ok(PatrolTuning {
        size: [members.fewest, members.most],
        recovery_percent: percent(skirmisher.recovery_percent, "skirmisher.recovery_percent")?,
        recovery_standoff_units: metres(
            skirmisher.recovery_standoff_m,
            "skirmisher.recovery_standoff_m",
        )?,
        marksman_min_units,
        marksman_max_units,
    })
}

// --- Units -------------------------------------------------------------------------------------

/// `value × scale` as a whole number, or an error naming `what` when it is not one. Scaling and
/// rounding are exact IEEE operations, the same on every target.
#[allow(clippy::cast_possible_truncation)]
fn whole(value: f64, scale: f64, what: &str, unit: &str) -> Result<i64, String> {
    let scaled = value * scale;
    let rounded = scaled.round();
    if !scaled.is_finite() || (scaled - rounded).abs() > 1e-6 || rounded.abs() > 1e15 {
        return Err(format!("{what}: {value} is not a whole number of {unit}"));
    }
    Ok(rounded as i64)
}

/// A real-time duration in seconds as ticks, rounded as [`long_ticks_from_ms`] rounds.
fn seconds(value: f64, what: &str) -> Result<u32, String> {
    let ms = u32::try_from(whole(value, 1_000.0, what, "milliseconds")?)
        .map_err(|_| format!("{what}: {value} s is out of range"))?;
    let ticks = (u64::from(ms) * u64::from(TICK_HZ) + 500) / 1_000;
    if ms == 0 || ticks == 0 || ticks > u64::from(u32::MAX) {
        return Err(format!(
            "{what}: {value} s is not a positive number of ticks"
        ));
    }
    Ok(long_ticks_from_ms(ms))
}

/// Hours on the zone clock as ticks.
fn zone_hours(value: f64, what: &str) -> Result<u32, String> {
    let ticks = whole(value, f64::from(HOUR_TICKS), what, "ticks")?;
    u32::try_from(ticks)
        .ok()
        .filter(|&ticks| ticks > 0)
        .ok_or_else(|| format!("{what}: {value} zone hours is out of range"))
}

/// A zone-clock time of day, `"HH:MM"`, as ticks since midnight.
fn clock(value: &str, what: &str) -> Result<u32, String> {
    let parsed = value.split_once(':').and_then(|(hours, minutes)| {
        if hours.len() != 2 || minutes.len() != 2 {
            return None;
        }
        let (hours, minutes) = (hours.parse::<u32>().ok()?, minutes.parse::<u32>().ok()?);
        (minutes < 60).then_some(hours * 60 + minutes)
    });
    let ticks = parsed.map(|minutes| minutes * (HOUR_TICKS / 60));
    ticks
        .filter(|&ticks| ticks < DAY_TICKS)
        .ok_or_else(|| format!("{what}: {value:?} is not a time of day HH:MM"))
}

/// A non-negative distance in metres as units (centimetres).
fn metres(value: f64, what: &str) -> Result<i32, String> {
    signed_metres(value, what).and_then(|units| {
        if units > 0 {
            Ok(units)
        } else {
            Err(format!("{what}: {value} m must be positive"))
        }
    })
}

/// A signed distance in metres as units (centimetres).
fn signed_metres(value: f64, what: &str) -> Result<i32, String> {
    let units = whole(
        value,
        f64::from(crate::content::UNITS_PER_METRE),
        what,
        "centimetres",
    )?;
    i32::try_from(units).map_err(|_| format!("{what}: {value} m is out of range"))
}

/// A speed in metres per second as units per tick.
fn speed(value: f64, what: &str) -> Result<i32, String> {
    let per_second = metres(value, what)?;
    if per_second % i32::from(TICK_HZ) != 0 {
        return Err(format!(
            "{what}: {value} m/s is not a whole number of centimetres per tick"
        ));
    }
    Ok(per_second / i32::from(TICK_HZ))
}

/// Day-roll odds: `won` of every `of`.
fn odds(won: u64, of: u64, what: &str) -> Result<[u64; 2], String> {
    if of == 0 || won > of {
        return Err(format!("{what}: {won} in {of} is no chance"));
    }
    Ok([won, of])
}

fn percent<T: Copy + Into<u32>>(value: T, what: &str) -> Result<T, String> {
    if value.into() <= 100 {
        Ok(value)
    } else {
        Err(format!("{what}: at most 100"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn committed_tuning_parses() {
        let tuning = tuning();
        assert_eq!(tuning.raid.phases as usize, tuning.raid.wave_base.len());
        assert!(!fingerprint().is_empty());
    }

    #[test]
    fn units_convert_exactly() {
        assert_eq!(clock("22:00", "t"), Ok(22 * HOUR_TICKS));
        assert_eq!(clock("19:30", "t"), Ok(19 * HOUR_TICKS + HOUR_TICKS / 2));
        assert!(clock("24:00", "t").is_err());
        assert!(clock("7", "t").is_err());
        assert_eq!(seconds(0.5, "t"), Ok(long_ticks_from_ms(500)));
        assert_eq!(seconds(4.0 * 60.0, "t"), Ok(long_ticks_from_ms(240_000)));
        assert!(seconds(0.0, "t").is_err());
        assert!(seconds(0.0001, "t").is_err());
        assert_eq!(zone_hours(12.0, "t"), Ok(12 * HOUR_TICKS));
        assert_eq!(metres(1.5, "t"), Ok(150));
        assert_eq!(signed_metres(-6.0, "t"), Ok(-600));
        assert!(metres(0.123, "t").is_err());
        assert_eq!(speed(1.2, "t"), Ok(crate::units_per_tick(120)));
        assert_eq!(speed(2.4, "t"), Ok(crate::units_per_tick(240)));
        assert!(speed(1.0, "t").is_err());
        assert!(odds(3, 2, "t").is_err());
    }

    #[test]
    fn unknown_fields_are_refused() {
        let (name, text) = source!("hunt");
        let extra = text.replacen("\"version\": 1,", "\"version\": 1, \"surprise\": 1,", 1);
        assert!(within((name, &extra), parse_hunt).is_err());
    }
}
