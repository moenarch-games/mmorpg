//! The incident tuning's types and accessors (#1570, #1633): how often and how hard each public
//! incident comes, in ticks and units. A game authors the values (Greyhaven's in
//! `mmorpg-greyhaven`, from `content/greyhaven/incidents/`) and hands them to its
//! [`crate::ruleset::Ruleset`]; the incident modules ([`crate::raid`], [`crate::cart`],
//! [`crate::hunt`], [`crate::crossing`], [`crate::supply`], [`crate::flock`], [`crate::patrol`])
//! read the parsed values and never the files.
//!
//! The values decide gameplay in every zone, so [`fingerprint`] feeds every
//! [`crate::ZoneContent::revision`] (ADR 0006). Capacity and encoding bounds (`MAX_*`) and the
//! reaches clients mirror stay in code.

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
