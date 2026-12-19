//! Analysing recorded sandbox fights (#1785, Atlas 5.6.i1785): the per-event inspector, the
//! fight summary and the comparison of two recordings.
//!
//! - **Inspector.** [`Replay::explain`] re-simulates a recording to the tick before an event
//!   and runs that tick with the zone's own decision log on (`mmorpg_core::explain`): every
//!   decision is written by the rule that made it, from the values it used. [`Inspection`]
//!   turns the decisions about the units of one marker into readable lines and the geometry to
//!   draw (the blade's slash and the frames tested, the bodies it tested, a creature's blow
//!   ball), in the hitbox view's own shape. Nothing here decides anything.
//! - **Summary.** [`summary`] reads a recording's markers: time to kill each creature, damage
//!   dealt and taken by source, the trainee's downtime, deaths.
//! - **Comparison.** [`compare`] lines two recordings up by ticks from their starts and names
//!   the first tick whose canonical digest differs, and the first whose markers differ.

use std::collections::{BTreeMap, BTreeSet};

use mmorpg_core::explain::{Explained, Step};
use mmorpg_core::{BiteArea, EntityRef, HitboxDebug, UnitBody};
use serde::Serialize;

use crate::sandbox_recording::{Marker, Recording, Replay, unit};

/// Stretches longer than this without an attack or cast begun count as the trainee's downtime.
pub const DOWNTIME_GAP_TICKS: u64 = 90;

/// One decision as the inspector shows it.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Decision {
    pub source: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    /// `sweep`, `slam`, `range`, `attack`, `blow`, `evading`, `hit-table`, `guard`, `shield`,
    /// `combo` or `damage`.
    pub kind: &'static str,
    pub title: String,
    pub lines: Vec<String>,
}

/// Why the zone decided what it did at one tick, about some units.
#[derive(Clone, Debug, Default)]
pub struct Inspection {
    pub tick: u64,
    pub decisions: Vec<Decision>,
    /// What to draw: the bodies, slashes and blow balls the decisions tested.
    pub geometry: HitboxDebug,
}

impl Replay {
    /// The zone's decisions at `tick` (clamped into the recording): replays to the tick
    /// before and runs `tick` with the decision log on. Fails at a tick past a mismatch.
    pub fn explain(&mut self, tick: u64) -> Result<Vec<Explained>, String> {
        let start = self.recording().start_tick;
        let tick = tick.clamp(start + 1, self.limit().max(start + 1));
        while !self.seek(tick - 1, u32::MAX)? {}
        self.zone_mut().set_explaining(true);
        let reached = self.seek(tick, u32::MAX);
        let log = self.zone_mut().take_explained();
        self.zone_mut().set_explaining(false);
        reached?;
        if self.tick() != tick {
            return Err(self.mismatch().map_or_else(
                || format!("tick {tick} could not be replayed"),
                |mismatch| {
                    format!(
                        "tick {} does not reproduce: {}",
                        mismatch.tick, mismatch.reason
                    )
                },
            ));
        }
        Ok(log)
    }

    /// [`Self::explain`] for the units `units` (`player:1`, `creature:4`, …; all for none).
    pub fn inspect(&mut self, tick: u64, units: &[String]) -> Result<Inspection, String> {
        let log = self.explain(tick)?;
        Ok(Inspection::new(self.tick(), &log, units))
    }
}

fn metres(units: i32) -> String {
    format!(
        "{:.2} m",
        f64::from(units) / f64::from(mmorpg_core::UNITS_PER_METRE)
    )
}

fn degrees(yaw: u16) -> String {
    format!("{:.0}°", f64::from(yaw) * 360.0 / 65_536.0)
}

/// A yaw as a signed turn from `facing`, in degrees.
fn off(yaw: u16, facing: u16) -> String {
    #[allow(clippy::cast_possible_wrap)]
    let turn = yaw.wrapping_sub(facing) as i16;
    format!("{:+.0}°", f64::from(turn) * 360.0 / 65_536.0)
}

/// The yaw from `from` toward `to` (XZ), 0 toward +Z and a quarter turn toward +X.
fn bearing(from: [i32; 3], to: [i32; 3]) -> Option<u16> {
    mmorpg_core::trig::yaw_from_vector(to[0] - from[0], to[2] - from[2])
}

fn xz_distance(from: [i32; 3], to: [i32; 3]) -> i32 {
    let (dx, dz) = (f64::from(to[0] - from[0]), f64::from(to[2] - from[2]));
    #[allow(clippy::cast_possible_truncation)]
    let distance = dx.hypot(dz).round() as i32;
    distance
}

/// The gap from a ball to the nearest of a body's volumes, surface to surface (negative where
/// they overlap), and that volume's part.
fn ball_gap(centre: [i32; 3], radius: i32, body: &UnitBody) -> Option<(i32, &'static str)> {
    body.volumes
        .iter()
        .map(|volume| {
            let [a, b] = volume.ends.map(|end| end.map(f64::from));
            let p = centre.map(f64::from);
            let ab = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
            let ap = [p[0] - a[0], p[1] - a[1], p[2] - a[2]];
            let length = ab.iter().map(|axis| axis * axis).sum::<f64>();
            let t = if length > 0.0 {
                (ab.iter().zip(ap).map(|(x, y)| x * y).sum::<f64>() / length).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let nearest = [a[0] + ab[0] * t, a[1] + ab[1] * t, a[2] + ab[2] * t];
            let distance = (0..3)
                .map(|axis| (p[axis] - nearest[axis]).powi(2))
                .sum::<f64>()
                .sqrt();
            #[allow(clippy::cast_possible_truncation)]
            let gap = (distance - f64::from(volume.radius + radius)).round() as i32;
            (gap, volume.part.name())
        })
        .min_by_key(|(gap, _)| *gap)
}

/// Whether a decision is about `units`: one of them acted, on one of them or on no unit in
/// particular (a sweep); every decision for none.
fn involves(explained: &Explained, units: &BTreeSet<&str>) -> bool {
    units.is_empty()
        || units.contains(unit(explained.source).as_str())
            && explained
                .target
                .is_none_or(|target| units.contains(unit(target).as_str()))
}

impl Inspection {
    /// The decisions of `log` about `units` (all for none), at `tick`.
    #[must_use]
    pub fn new(tick: u64, log: &[Explained], units: &[String]) -> Self {
        let units: BTreeSet<&str> = units.iter().map(String::as_str).collect();
        let mut inspection = Self {
            tick,
            ..Self::default()
        };
        let mut bodies = BTreeMap::new();
        for explained in log.iter().filter(|explained| involves(explained, &units)) {
            let (kind, title, lines) = describe(explained, &mut bodies, &mut inspection.geometry);
            inspection.decisions.push(Decision {
                source: unit(explained.source),
                target: explained.target.map(unit),
                kind,
                title,
                lines,
            });
        }
        inspection.geometry.bodies = bodies.into_values().collect();
        inspection
    }
}

/// One decision's kind, title and lines, and the geometry it adds.
#[allow(clippy::too_many_lines)]
fn describe(
    explained: &Explained,
    bodies: &mut BTreeMap<EntityRef, UnitBody>,
    geometry: &mut HitboxDebug,
) -> (&'static str, String, Vec<String>) {
    let mut keep = |body: &Option<UnitBody>| {
        if let Some(body) = body {
            bodies.entry(body.entity).or_insert_with(|| body.clone());
        }
    };
    match &explained.step {
        Step::Cut {
            contact,
            body,
            capsule,
        } => {
            bodies.entry(body.entity).or_insert_with(|| body.clone());
            geometry.cuts.push(contact.clone());
            let part = body.volumes[*capsule].part;
            (
                "sweep",
                format!("Cut reached the {part:?}"),
                vec![format!("Limb radius {}", metres(contact.radius))],
            )
        }
        Step::WeaponDamage {
            weapon,
            percent,
            amount,
        } => (
            "weapon-damage",
            "Weapon damage".into(),
            vec![format!("{weapon} × {percent}% gives {amount}")],
        ),
        Step::Sweep {
            strike,
            frames,
            aim,
            candidates,
        } => describe_strike(strike, Some((*frames, *aim)), candidates, bodies, geometry),
        Step::Slam { strike, candidates } => {
            describe_strike(strike, None, candidates, bodies, geometry)
        }
        Step::StrikeRange {
            weapon,
            percent,
            range,
        } => (
            "range",
            format!("Damage range {}–{}", range[0], range[1]),
            vec![format!(
                "Weapon {}–{} × {percent} % for the strike",
                weapon[0], weapon[1]
            )],
        ),
        Step::AttackBegins {
            attack,
            distance,
            reach,
            leap,
            contact,
        } => (
            "attack",
            format!(
                "{} begun at {}",
                attack.map_or_else(
                    || "Sword blow".to_owned(),
                    |attack| format!("{attack:?} attack")
                ),
                metres(*distance)
            ),
            vec![
                format!(
                    "Within reach {} (centre to centre){}",
                    metres(*reach),
                    if *leap > 0 {
                        format!(" plus its leap {}", metres(*leap))
                    } else {
                        String::new()
                    }
                ),
                contact.map_or_else(
                    || "Swings at once".to_owned(),
                    |ticks| format!("Contact in {ticks} ticks"),
                ),
            ],
        ),
        Step::Blow {
            attack,
            ball,
            slack,
            facing,
            half_arc,
            blocked,
            lands,
            attacker,
            roll,
            body,
        } => {
            let mut lines = Vec::new();
            match ball {
                Some((centre, radius)) => {
                    lines.push(format!(
                        "Striking part's ball at its contact pose: radius {} ({} of it slack)",
                        metres(*radius),
                        metres(*slack)
                    ));
                    if let Some((gap, part)) = body
                        .as_ref()
                        .and_then(|body| ball_gap(*centre, *radius, body))
                    {
                        lines.push(if gap <= 0 {
                            format!("Overlaps the target's {part} by {}", metres(-gap))
                        } else {
                            format!(
                                "Misses the target's nearest volume ({part}) by {}",
                                metres(gap)
                            )
                        });
                    }
                }
                None => lines.push("A sword's slash aimed at the target's body".to_owned()),
            }
            if let (Some(attacker), Some(body)) = (attacker, body) {
                lines.push(format!(
                    "Facing {}, target {} off it at {} (front arc ±{})",
                    degrees(*facing),
                    bearing(attacker.centre, body.centre)
                        .map_or_else(|| "0°".to_owned(), |yaw| off(yaw, *facing)),
                    metres(xz_distance(attacker.centre, body.centre)),
                    degrees(*half_arc)
                ));
            }
            if let Some(roll) = roll {
                lines.push(roll_line(roll));
            }
            if *blocked {
                lines.push("Combat between them is blocked (wall or safe ground)".to_owned());
            }
            keep(attacker);
            keep(body);
            if let (EntityRef::Creature(creature), Some(attacker), Some(target)) =
                (explained.source, attacker, explained.target)
            {
                geometry.bites.push(BiteArea {
                    creature,
                    centre: attacker.centre,
                    facing: *facing,
                    half_arc: *half_arc,
                    target,
                    reach: 0,
                    contact: Some(0),
                    blow: *ball,
                });
            }
            (
                "blow",
                format!(
                    "{attack:?} blow at its contact: {}",
                    match (lands, roll) {
                        (true, _) => "lands",
                        (false, Some(roll)) if roll.invulnerable => "misses: rolled through",
                        (false, _) => "misses",
                    }
                ),
                lines,
            )
        }
        Step::Evading { reason } => (
            "evading",
            "Turned aside".to_owned(),
            vec![(*reason).to_owned()],
        ),
        Step::Forgiven {
            tolerance,
            facing,
            turned,
        } => (
            "forgiven",
            "Met by the melee forgiveness".to_owned(),
            vec![
                "The exact blade missed this body".to_owned(),
                turned.map_or_else(
                    || format!("The blade {} thicker met it", metres(i32::from(*tolerance))),
                    |turned| {
                        format!(
                            "The blade {} thicker and turned {} toward it met it",
                            metres(i32::from(*tolerance)),
                            off(turned, *facing)
                        )
                    },
                ),
            ],
        ),
        Step::HitTable {
            range,
            roll,
            miss_below,
            critical_below,
            base,
            missed,
            critical,
            factors,
            amount,
        } => {
            let mut lines = vec![format!(
                "Roll {roll} of 100: below {miss_below} misses, below {critical_below} is critical"
            )];
            if !missed {
                lines.push(format!("Base {base} drawn in {}–{}", range[0], range[1]));
                if *critical {
                    lines.push("× 150 % critical".to_owned());
                }
                for factor in factors.iter().filter(|factor| factor.percent != 100) {
                    lines.push(format!("× {} % {}", factor.percent, factor.name));
                }
                lines.push(format!("= {amount}"));
            }
            let outcome = if *missed {
                "miss".to_owned()
            } else if *critical {
                format!("critical hit for {amount}")
            } else {
                format!("hit for {amount}")
            };
            ("hit-table", format!("Hit table: {outcome}"), lines)
        }
        Step::Guard {
            guarded,
            struck,
            facing,
            bearing,
            arc_centre,
            half_arc,
            impact,
            break_at,
            outcome,
        } => {
            let mut lines = vec![format!(
                "Guard lane {}, blow in {}",
                guarded.map_or_else(|| "none".to_owned(), |lane| format!("{lane:?}")),
                struck.map_or_else(|| "—".to_owned(), |lane| format!("{lane:?}"))
            )];
            if guarded.is_some() {
                lines.push(format!(
                    "Facing {}; the guard covers {} ±{}; attacker at {}",
                    degrees(*facing),
                    off(*arc_centre, *facing),
                    degrees(*half_arc),
                    bearing.map_or_else(|| "—".to_owned(), |yaw| off(yaw, *facing))
                ));
            }
            if let Some(impact) = impact {
                lines.push(format!(
                    "Impact {impact} (damage and momentum) against {break_at} to break"
                ));
            }
            ("guard", format!("Guard: {outcome}"), lines)
        }
        Step::Shield { facing, half_arc } => (
            "shield",
            "Shield front turned the blow".to_owned(),
            vec![format!(
                "Facing {}, front arc ±{}",
                degrees(*facing),
                degrees(*half_arc)
            )],
        ),
        Step::Combo {
            ability,
            index,
            combo,
            held,
        } => {
            let name = combo.name.unwrap_or("combo");
            let mut lines = vec![combo.condition.map_or_else(
                || "No condition".to_owned(),
                |condition| format!("Condition: {condition:?} on the target"),
            )];
            if *held {
                let mut payoff = Vec::new();
                if combo.damage_percent != 100 {
                    payoff.push(format!("damage {} %", combo.damage_percent));
                }
                if combo.leech_percent > 0 {
                    payoff.push(format!("leech {} %", combo.leech_percent));
                }
                if combo.detonate {
                    payoff.push("detonates".to_owned());
                }
                if combo.consume {
                    payoff.push("consumes".to_owned());
                }
                if combo.refresh {
                    payoff.push("refreshes".to_owned());
                }
                if let Some(apply) = combo.apply {
                    payoff.push(format!(
                        "applies {}",
                        mmorpg_core::ability_by_id(apply).map_or("?", |a| a.name)
                    ));
                }
                if combo.refund > 0 {
                    payoff.push(format!("refunds {}", combo.refund));
                }
                lines.push(format!("Payoff: {}", payoff.join(", ")));
            }
            let ability = mmorpg_core::ability_by_id(mmorpg_core::AbilityId::new(*ability))
                .map_or_else(
                    || format!("ability {ability}"),
                    |found| found.name.to_owned(),
                );
            (
                "combo",
                format!(
                    "{ability} combo {} ({name}): {}",
                    index + 1,
                    if *held { "held" } else { "condition not met" }
                ),
                lines,
            )
        }
        Step::Damage {
            incoming,
            roll,
            factors,
            absorbed,
            floor,
            dealt,
            outcome,
        } => {
            let mut lines = vec![format!("Incoming {incoming}")];
            if let Some(roll) = roll {
                lines.push(roll_line(roll));
            }
            for factor in factors.iter().filter(|factor| factor.percent != 100) {
                lines.push(format!("× {} % {}", factor.percent, factor.name));
            }
            if *absorbed > 0 {
                lines.push(format!("Absorbed {absorbed}"));
            }
            if *floor > 0 {
                lines.push(format!("Keeps at least {floor} health"));
            }
            lines.push(format!("Dealt {dealt}"));
            ("damage", format!("Damage: {outcome}"), lines)
        }
    }
}

/// A dodge roll's tick against its invulnerable window (#1763).
fn roll_line(roll: &mmorpg_core::explain::RollWindow) -> String {
    format!(
        "Rolling, tick {} of the roll; invulnerable over ticks {}–{}: {}",
        roll.ticks,
        roll.window[0],
        roll.window[1].saturating_sub(1),
        if roll.invulnerable {
            "inside the window"
        } else {
            "outside the window"
        }
    )
}

/// A strike's sweep (its frames tested and aim) or, without one, its slam.
fn describe_strike(
    strike: &mmorpg_core::StrikeArea,
    sweep: Option<([usize; 2], Option<i16>)>,
    candidates: &[mmorpg_core::explain::Candidate],
    bodies: &mut BTreeMap<EntityRef, UnitBody>,
    geometry: &mut HitboxDebug,
) -> (&'static str, String, Vec<String>) {
    let mut lines = Vec::new();
    if let Some(([from, to], aim)) = sweep {
        lines.push(format!(
            "Slash frames {from}–{} of {} tested this tick; contact {}",
            to.saturating_sub(1),
            strike.slash.segments.len(),
            if strike.contact == 0 {
                "now".to_owned()
            } else {
                format!("in {} ticks", strike.contact)
            }
        ));
        lines.push(format!(
            "Blade thickness {}; aimed {}",
            metres(strike.slash.radius),
            aim.map_or_else(
                || "at each body".to_owned(),
                #[allow(clippy::cast_sign_loss)]
                |pitch| format!("by the camera, pitch {}", off(pitch as u16, 0))
            )
        ));
        lines.push(format!(
            "Broad phase: reach {}, arc ±{}, height band {}–{}",
            metres(strike.reach),
            degrees(strike.half_width),
            metres(strike.band[0]),
            metres(strike.band[1])
        ));
    } else {
        lines.push(format!(
            "Slam sector: reach {}, arc ±{}, height band {}–{} above the feet",
            metres(strike.reach),
            degrees(strike.half_width),
            metres(strike.band[0]),
            metres(strike.band[1])
        ));
    }
    if candidates.is_empty() {
        lines.push("No body near enough to test".to_owned());
    }
    for candidate in candidates {
        let at = candidate.body.centre;
        let verdict = if candidate.covered {
            "covered: struck"
        } else if candidate.struck_before {
            "already struck earlier in this strike"
        } else {
            "not covered: the blade passed outside its volumes"
        };
        lines.push(format!(
            "{} at {}, {} off the facing: {verdict}",
            unit(candidate.body.entity),
            metres(xz_distance(strike.feet, at)),
            bearing(strike.feet, at).map_or_else(|| "0°".to_owned(), |yaw| off(yaw, strike.facing)),
        ));
        bodies
            .entry(candidate.body.entity)
            .or_insert_with(|| candidate.body.clone());
    }
    let mut drawn = strike.clone();
    if let Some(([_, to], _)) = sweep {
        drawn.swept = to;
    }
    geometry.strikes.push(drawn);
    let title = format!(
        "{:?} {:?} strike: {} of {} bodies covered",
        strike.family,
        strike.variant,
        candidates
            .iter()
            .filter(|candidate| candidate.covered)
            .count(),
        candidates.len()
    );
    (if sweep.is_some() { "sweep" } else { "slam" }, title, lines)
}

/// One unit's share of a fight.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UnitSummary {
    pub unit: String,
    pub dealt: u32,
    pub taken: u32,
    pub healed: u32,
    pub hits: u32,
    pub critical_hits: u32,
    pub misses: u32,
    /// Its blows that the target rolled through or that a ward or evasion turned.
    pub evaded: u32,
    /// Its blows a guard or shield stopped.
    pub blocked: u32,
    /// Attacks and casts it began.
    pub actions: u32,
}

/// Damage from one unit to another.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Flow {
    pub source: String,
    pub target: String,
    pub amount: u32,
    pub hits: u32,
}

/// A unit's death.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Death {
    pub unit: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub killer: Option<String>,
    pub tick: u64,
    /// Ticks from the first damage it took to its death.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub time_to_kill: Option<u64>,
}

/// What a recording's markers add up to (#1785).
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    pub ticks: u64,
    /// The trainee's first damage dealt to the last creature's death, when every creature it
    /// fought died.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub time_to_kill: Option<u64>,
    /// Ticks in stretches over [`DOWNTIME_GAP_TICKS`] in which the trainee began no attack or
    /// cast, from the start to its last action or death.
    pub downtime: u64,
    pub units: Vec<UnitSummary>,
    pub flows: Vec<Flow>,
    pub deaths: Vec<Death>,
}

/// The summary of `recording`'s markers.
#[must_use]
pub fn summary(recording: &Recording) -> Summary {
    let viewer = unit(EntityRef::Player(recording.viewer));
    let mut units: BTreeMap<String, UnitSummary> = BTreeMap::new();
    let mut flows: BTreeMap<(String, String), (u32, u32)> = BTreeMap::new();
    let mut first_hurt: BTreeMap<String, u64> = BTreeMap::new();
    let mut deaths = Vec::new();
    let mut actions = Vec::new();
    for marker in &recording.markers {
        let source = marker.source.as_deref();
        let target = marker.target.as_deref();
        let amount = u32::from(marker.amount.unwrap_or(0));
        let mut touch = |name: Option<&str>, update: &dyn Fn(&mut UnitSummary)| {
            if let Some(name) = name {
                update(units.entry(name.to_owned()).or_insert_with(|| UnitSummary {
                    unit: name.to_owned(),
                    ..UnitSummary::default()
                }));
            }
        };
        match marker.kind.as_str() {
            "hit" => {
                let critical = marker.critical;
                touch(source, &|unit| {
                    unit.dealt += amount;
                    unit.hits += 1;
                    unit.critical_hits += u32::from(critical);
                });
                touch(target, &|unit| unit.taken += amount);
                if let (Some(source), Some(target)) = (source, target) {
                    let flow = flows
                        .entry((source.to_owned(), target.to_owned()))
                        .or_default();
                    flow.0 += amount;
                    flow.1 += 1;
                }
                if let Some(target) = target {
                    first_hurt.entry(target.to_owned()).or_insert(marker.tick);
                }
            }
            "miss" => touch(source, &|unit| unit.misses += 1),
            "dodge" => touch(source, &|unit| unit.evaded += 1),
            "block" | "guard-break" => touch(source, &|unit| unit.blocked += 1),
            "heal" => touch(target, &|unit| unit.healed += amount),
            "attack" | "cast-start" => {
                touch(source, &|unit| unit.actions += 1);
                if source == Some(viewer.as_str()) {
                    actions.push(marker.tick);
                }
            }
            "death" => {
                if let Some(target) = target {
                    deaths.push(Death {
                        unit: target.to_owned(),
                        killer: source.map(str::to_owned),
                        tick: marker.tick,
                        time_to_kill: first_hurt.get(target).map(|first| marker.tick - first),
                    });
                }
            }
            _ => {}
        }
    }
    let ticks = recording.end_tick - recording.start_tick;
    let viewer_died = deaths
        .iter()
        .find(|death| death.unit == viewer)
        .map(|death| death.tick);
    let creatures_dead = deaths
        .iter()
        .filter(|death| death.unit.starts_with("creature:"))
        .map(|death| death.tick)
        .max();
    let fought: BTreeSet<&String> = flows
        .keys()
        .filter(|(source, target)| *source == viewer || *target == viewer)
        .flat_map(|(source, target)| [source, target])
        .filter(|name| name.starts_with("creature:"))
        .collect();
    let all_dead = !fought.is_empty()
        && fought
            .iter()
            .all(|name| deaths.iter().any(|death| &&death.unit == name));
    let first_dealt = recording
        .markers
        .iter()
        .find(|marker| marker.kind == "hit" && marker.source.as_deref() == Some(viewer.as_str()))
        .map(|marker| marker.tick);
    let time_to_kill = match (all_dead, first_dealt, creatures_dead) {
        (true, Some(first), Some(last)) if last >= first => Some(last - first),
        _ => None,
    };
    let end = viewer_died
        .or_else(|| actions.last().copied())
        .unwrap_or(recording.end_tick);
    let mut downtime = 0;
    let mut previous = recording.start_tick;
    for &tick in actions.iter().chain(std::iter::once(&end)) {
        if tick > previous && tick - previous > DOWNTIME_GAP_TICKS {
            downtime += tick - previous;
        }
        previous = previous.max(tick);
    }
    Summary {
        ticks,
        time_to_kill,
        downtime,
        units: units.into_values().collect(),
        flows: flows
            .into_iter()
            .map(|((source, target), (amount, hits))| Flow {
                source,
                target,
                amount,
                hits,
            })
            .collect(),
        deaths,
    }
}

/// Two recordings lined up by ticks from their starts.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Comparison {
    /// Each recording's length in ticks.
    pub ticks: [u64; 2],
    /// Whether they start from the same fight, seed and canonical start.
    pub same_start: bool,
    /// Ticks from the start to the first whose canonical digest differs; none while every tick
    /// both have agrees.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_divergence: Option<u64>,
    /// Ticks from the start to the first whose markers differ.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_marker_divergence: Option<u64>,
    /// Ticks from the start to the first command that differs (tick, player or bytes).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_command_divergence: Option<u64>,
}

/// Lines `a` and `b` up by ticks from their starts and names where they part.
#[must_use]
pub fn compare(a: &Recording, b: &Recording) -> Comparison {
    let span = |recording: &Recording| recording.end_tick - recording.start_tick;
    let same_start = a.fight == b.fight && a.seed == b.seed && a.start == b.start;
    let digests = |recording: &Recording| -> Vec<String> {
        recording
            .digests
            .as_bytes()
            .chunks(16)
            .map(|chunk| String::from_utf8_lossy(chunk).into_owned())
            .collect()
    };
    let (left, right) = (digests(a), digests(b));
    let first_divergence = if same_start {
        left.iter()
            .zip(&right)
            .position(|(x, y)| x != y)
            .map(|index| index as u64)
    } else {
        Some(0)
    };
    let markers = |recording: &Recording| -> BTreeMap<u64, Vec<Marker>> {
        let mut by_tick: BTreeMap<u64, Vec<Marker>> = BTreeMap::new();
        for marker in &recording.markers {
            let mut marker = marker.clone();
            marker.tick -= recording.start_tick;
            by_tick.entry(marker.tick).or_default().push(marker);
        }
        by_tick
    };
    let (left_markers, right_markers) = (markers(a), markers(b));
    let shared = span(a).min(span(b));
    let first_marker_divergence = left_markers
        .keys()
        .chain(right_markers.keys())
        .copied()
        .filter(|&tick| tick <= shared)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .find(|tick| left_markers.get(tick) != right_markers.get(tick));
    let commands = |recording: &Recording| -> Vec<(u64, u32, Vec<u8>)> {
        recording
            .commands
            .iter()
            .map(|command| {
                (
                    command.tick - recording.start_tick,
                    command.player,
                    command.bytes.clone(),
                )
            })
            .collect()
    };
    let (left_commands, right_commands) = (commands(a), commands(b));
    let first_command_divergence = left_commands
        .iter()
        .zip(&right_commands)
        .find(|(x, y)| x != y)
        .map(|(x, y)| x.0.min(y.0))
        .or_else(|| {
            let (longer, count) = if left_commands.len() > right_commands.len() {
                (&left_commands, right_commands.len())
            } else {
                (&right_commands, left_commands.len())
            };
            longer.get(count).map(|command| command.0)
        })
        .filter(|&tick| tick < shared);
    Comparison {
        ticks: [span(a), span(b)],
        same_start,
        first_divergence,
        first_marker_divergence,
        first_command_divergence,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::LocalZoneHost;
    use crate::scenario::Scenario;
    use mmorpg_core::ZoneCommand;
    use mmorpg_protocol::encode_command;

    /// How the trainee plays the three-boar review.
    #[derive(Clone, Copy)]
    enum Play {
        /// Walks in and swings every half second.
        Swing,
        /// Swings until `after` (at least long enough to anger the boars), then rolls into every
        /// bite it sees begin, timed so its
        /// contact falls inside the roll's invulnerable window.
        Dodge { after: u64 },
    }

    /// `ticks` of the three-boar review played as `play`.
    fn boars(ticks: u64, play: Play) -> Recording {
        fight(Scenario::SandboxBoars, ticks, play)
    }

    /// `ticks` of `scenario` played as `play`.
    fn fight(scenario: Scenario, ticks: u64, play: Play) -> Recording {
        let (mut host, player) = LocalZoneHost::scenario(scenario, 7).unwrap();
        let me = format!("player:{player}");
        let mut sequence = 0;
        let mut send = |host: &mut LocalZoneHost, command| {
            sequence += 1;
            host.submit(player, sequence, &encode_command(command))
                .unwrap();
        };
        send(&mut host, ZoneCommand::SetWeaponDrawn(true));
        let facing = mmorpg_core::sandbox::START_FACING;
        let mut roll_at = None;
        let mut stop_at = None;
        for tick in 0..ticks {
            if tick == 0 {
                send(
                    &mut host,
                    ZoneCommand::Move {
                        forward: 1,
                        strafe: 0,
                        facing,
                    },
                );
            }
            if tick == 70 {
                send(
                    &mut host,
                    ZoneCommand::Move {
                        forward: 0,
                        strafe: 0,
                        facing,
                    },
                );
            }
            // A dodging trainee swings until it rolls, so no wind-up holds a roll back.
            let swinging = match play {
                Play::Swing => true,
                Play::Dodge { after } => tick < after.max(100),
            };
            if swinging && tick > 70 && tick % 30 <= 1 {
                send(
                    &mut host,
                    ZoneCommand::Fight {
                        input: if tick % 30 == 0 {
                            mmorpg_core::FightInput::Basic
                        } else {
                            mmorpg_core::FightInput::BasicUp
                        },
                        aim: mmorpg_core::FightAim {
                            yaw: facing,
                            pitch: 0,
                        },
                    },
                );
            }
            if roll_at == Some(tick) {
                // Into the attacker, so its blow still meets the body the window protects.
                send(
                    &mut host,
                    ZoneCommand::Move {
                        forward: 1,
                        strafe: 0,
                        facing,
                    },
                );
                send(&mut host, ZoneCommand::Roll);
                roll_at = None;
                stop_at = Some(tick + 1);
            }
            if stop_at == Some(tick) {
                send(
                    &mut host,
                    ZoneCommand::Move {
                        forward: 0,
                        strafe: 0,
                        facing,
                    },
                );
                stop_at = None;
            }
            host.tick().unwrap();
            if let Play::Dodge { after } = play
                && tick >= after
                && roll_at.is_none()
            {
                let now = host.sandbox_recording().unwrap();
                let contact = now
                    .markers
                    .iter()
                    .filter(|marker| marker.tick == now.end_tick && marker.kind == "attack")
                    .filter(|marker| marker.source.as_ref().is_some_and(|source| *source != me))
                    .find_map(|marker| {
                        let detail = marker.detail.as_deref()?;
                        detail
                            .split("contact in ")
                            .nth(1)?
                            .split(' ')
                            .next()?
                            .parse::<u64>()
                            .ok()
                    });
                // The roll begins the tick after its press and its window opens 4 ticks in, so the
                // contact falls 5 ticks into it.
                roll_at = contact.map(|contact| tick + contact.saturating_sub(6).max(1));
            }
        }
        host.sandbox_recording().unwrap()
    }

    #[test]
    fn a_hit_is_explained_by_the_decisions_the_zone_made_at_its_tick() {
        let recording = boars(600, Play::Swing);
        let viewer = unit(EntityRef::Player(recording.viewer));
        let dealt = recording
            .markers
            .iter()
            .find(|marker| marker.kind == "hit" && marker.source.as_deref() == Some(&viewer))
            .expect("the trainee lands a blow")
            .clone();
        let taken = recording
            .markers
            .iter()
            .find(|marker| marker.kind == "hit" && marker.target.as_deref() == Some(&viewer))
            .expect("a boar bites")
            .clone();
        let mut replay = Replay::new(recording.clone()).unwrap();
        // The trainee's blow: its sweep covered the boar, the weapon roll was scaled by the move.
        let units = [dealt.source.clone().unwrap(), dealt.target.clone().unwrap()];
        let inspection = replay.inspect(dealt.tick, &units).unwrap();
        assert_eq!(inspection.tick, dealt.tick);
        let kinds: Vec<&str> = inspection.decisions.iter().map(|d| d.kind).collect();
        assert!(kinds.contains(&"sweep"), "{kinds:?}");
        assert!(kinds.contains(&"weapon-damage"), "{kinds:?}");
        let damage = inspection
            .decisions
            .iter()
            .find(|d| d.kind == "damage")
            .expect("the damage it took");
        assert!(
            damage
                .lines
                .last()
                .unwrap()
                .ends_with(&dealt.amount.unwrap().to_string()),
            "{damage:?} for {dealt:?}"
        );
        assert!(!inspection.geometry.cuts.is_empty());
        assert!(
            inspection
                .geometry
                .bodies
                .iter()
                .any(|body| unit(body.entity) == units[1])
        );
        // A boar's bite: its blow ball met the trainee's volumes.
        let units = [taken.source.clone().unwrap(), viewer.clone()];
        let inspection = replay.inspect(taken.tick, &units).unwrap();
        let blow = inspection
            .decisions
            .iter()
            .find(|d| d.kind == "blow")
            .expect("the blow at its contact");
        assert!(blow.title.ends_with("lands"), "{blow:?}");
        assert_eq!(
            inspection.geometry.bites.len(),
            1,
            "{:?}",
            inspection.decisions
        );
        // Explaining runs the tick exactly: playback still reproduces every digest.
        assert!(replay.seek(u64::MAX, u32::MAX).unwrap());
        assert_eq!(replay.mismatch(), None);
    }

    #[test]
    fn a_roll_through_a_blow_is_explained_by_its_invulnerable_window() {
        // A sparring partner's sword reaches the damage step, which the window evades.
        let recording = fight(Scenario::SandboxSpar, 900, Play::Dodge { after: 0 });
        let dodge = recording
            .markers
            .iter()
            .find(|marker| marker.kind == "dodge")
            .cloned()
            .unwrap_or_else(|| panic!("a roll evades a blow: {:?}", recording.markers));
        let mut replay = Replay::new(recording).unwrap();
        let units = [dodge.source.clone().unwrap(), dodge.target.clone().unwrap()];
        let inspection = replay.inspect(dodge.tick, &units).unwrap();
        let damage = inspection
            .decisions
            .iter()
            .find(|d| d.kind == "damage")
            .expect("the blow's damage step");
        assert_eq!(damage.title, "Damage: evaded: rolled through");
        assert!(
            damage
                .lines
                .iter()
                .any(|line| line.contains("inside the window")),
            "{damage:?}"
        );

        // A boar's bite passes through the roll at its contact (#1770): a miss, explained.
        let recording = boars(900, Play::Dodge { after: 0 });
        let mut replay = Replay::new(recording.clone()).unwrap();
        let rolled = recording
            .markers
            .iter()
            .filter(|marker| {
                marker.kind == "miss"
                    && marker
                        .source
                        .as_deref()
                        .is_some_and(|source| source.starts_with("creature:"))
            })
            .find_map(|miss| {
                let units = [miss.source.clone().unwrap(), miss.target.clone().unwrap()];
                let inspection = replay.inspect(miss.tick, &units).unwrap();
                inspection
                    .decisions
                    .into_iter()
                    .find(|d| d.kind == "blow" && d.title.ends_with("misses: rolled through"))
            })
            .unwrap_or_else(|| panic!("a roll passes a bite: {:?}", recording.markers));
        assert!(
            rolled
                .lines
                .iter()
                .any(|line| line.contains("inside the window")),
            "{rolled:?}"
        );
    }

    #[test]
    fn the_summary_adds_up_the_markers_and_a_recording_compared_with_itself_never_parts() {
        let recording = boars(600, Play::Swing);
        let summary = summary(&recording);
        assert_eq!(summary.ticks, 600);
        let viewer = unit(EntityRef::Player(recording.viewer));
        let trainee = summary.units.iter().find(|u| u.unit == viewer).unwrap();
        let dealt: u32 = summary
            .flows
            .iter()
            .filter(|flow| flow.source == viewer)
            .map(|flow| flow.amount)
            .sum();
        assert_eq!(trainee.dealt, dealt);
        assert!(trainee.dealt > 0 && trainee.taken > 0 && trainee.actions > 0);
        assert!(summary.downtime >= 50, "it walked in first: {summary:?}");

        let same = compare(&recording, &recording);
        assert!(same.same_start);
        assert_eq!(same.first_divergence, None);
        assert_eq!(same.first_marker_divergence, None);
        // The same fight played differently from tick 120 on.
        let other = boars(600, Play::Dodge { after: 240 });
        let parted = compare(&recording, &other);
        assert!(parted.same_start);
        let first = parted.first_command_divergence.unwrap();
        assert!(first >= 240, "{parted:?}");
        assert!(parted.first_divergence.unwrap() >= first, "{parted:?}");
    }
}
