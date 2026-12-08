//! Creature attacks with a wind-up (#889, Atlas 5.2.i889).
//!
//! The beasts whose bodies the wildlife release animates (wolves, boars, rats, bears, cave
//! spiders and marsh lurkers) bite like a player's basic strike (#885) instead of hitting the
//! moment their swing is ready:
//!
//! - **Wind-up.** When the swing timer allows and its target stands in reach, the creature
//!   begins one of its two attacks, drawn from its own random stream (#861): the quick
//!   [`CreatureAttack::Quick`] two times in three, else the slower, harder
//!   [`CreatureAttack::Heavy`]. Observers see [`ZoneEvent::CreatureAttackBegan`] and the swing
//!   timer starts its interval, so the bite comes on screen before it lands.
//! - **Contact.** On its contact tick, the family's authored contact frame ([`contact_ticks`]),
//!   the attack resolves against the unit it began on, through the ordinary hit table, if that
//!   unit still stands within reach and a step. A target that got away is missed; a guard
//!   blocks it as any creature blow. The heavy attack deals half again.
//! - **Interruption.** Death, a stun, a cast, an evade or the loss of its fight drops a
//!   pending attack.
//! - **Pounce.** The lynx (#989) has one attack, a pounce: it begins it from
//!   [`POUNCE_LEAP_UNITS`] beyond its reach, crouches through the wind-up turning toward its
//!   target at a bounded rate, leaps along its facing for the last [`POUNCE_LEAP_TICKS`] and,
//!   after the contact, holds still for [`POUNCE_RECOVER_TICKS`]. Stepping aside during the
//!   wind-up dodges it; its recovery is the opening to hit back.
//! - **Coiled strike.** The marsh adder (#990) has one attack too: from its reach it holds
//!   still, coiled and hissing, through [`ADDER_WARN_TICKS`] (one `Warn_Hiss_Loop`), turning
//!   toward its target, strikes on its `Strike` clip's contact and holds still through the
//!   rest of the strike and its `Strike_Recover`, [`ADDER_RECOVER_TICKS`]. Backing off during
//!   the hiss dodges it.
//! - **Dive.** The cave bat (#995) flies ([`crate::flight`]) and has one attack, a dive: from
//!   [`BAT_DIVE_UNITS`] beyond its reach it flares and hisses, hovering through its
//!   `Dive_Windup`, then stoops along its facing and down to its target over [`BAT_DIVE_TICKS`]
//!   to `Dive_Contact`'s contact, and hangs low and labouring through [`BAT_RECOVER_TICKS`],
//!   within a sword's reach, before it climbs back out of it. Its bite lands only on a target
//!   still within reach and a step and within [`crate::flight::BITE_HEIGHT_UNITS`] of its
//!   height, so stepping away through the wind-up dodges it.
//! - **Claw pinch.** The river crayfish (#996) has one attack too: from its reach it holds
//!   still, turning toward its target, through its `Attack_A` claw raise to the pinch at
//!   [`CRAYFISH_CONTACT_TICKS`], then holds the committed pinch through the clip's rest,
//!   [`CRAYFISH_RECOVER_TICKS`]. Its shell and claws turn blows at its front (a shielded
//!   template, like the Redbrand Brute's guard, #953), so the pinch's recovery and its
//!   flanks are the openings.
//! - **Charge.** The stag (#997) is neutral but territorial and has one attack, an antler charge:
//!   from [`STAG_CHARGE_UNITS`] beyond its reach it stands head up through its `Alert`
//!   ([`STAG_ALERT_TICKS`]), turning toward its target, then lowers its antlers and charges
//!   along its facing over [`STAG_CHARGE_TICKS`] to `Attack_A`'s contact, and stands blown
//!   through the rest of the clip, [`STAG_RECOVER_TICKS`]. Stepping aside as it charges dodges
//!   it; its recovery is the opening to hit back.
//! - **Flurry.** The badger (#998) is neutral but keeps its sett ([`crate::SETT_RADIUS_UNITS`])
//!   and hunkers low behind a front guard between attacks (a shielded template). From its
//!   reach it rises out of that guard into a two-blow flurry: `Attack_A`'s claw on
//!   [`BADGER_CLAW_CONTACT_TICKS`], then straight on ([`follow_up`]) into `Attack_B`'s bite on
//!   [`BADGER_BITE_CONTACT_TICKS`], dealing half again. Each blow lands only on a target
//!   still in reach and a step. It holds its ground through the flurry, turning toward its
//!   target, and stands open through the bite's rest, [`BADGER_RECOVER_TICKS`]; its guard is
//!   down from the claw's start to the end of that recovery, which is the opening.
//! - **Rush.** The highland ram (#999) is neutral but territorial and has one attack: from
//!   [`RAM_RUSH_UNITS`] beyond its reach it stands head down and stamping through its `Alert`
//!   ([`RAM_ALERT_TICKS`]), turning toward its target, then rushes along its facing over
//!   [`RAM_RUSH_TICKS`] to `Attack_B`'s butt and stands winded through [`RAM_RECOVER_TICKS`].
//!   A butt that lands also shoves its target [`RAM_SHOVE_UNITS`] along the ram's facing, an
//!   ordinary forced move (walls stop it, immunity follows). Stepping aside as it rushes
//!   dodges it; its recovery is the opening.
//! - **Boar charge.** The boar (#1770), the starter beast, charges like the ram instead of
//!   biting: from [`BOAR_RUSH_UNITS`] beyond its reach it paws and stamps through its `Alert`
//!   ([`BOAR_ALERT_TICKS`]), turning toward its target, then rushes along its facing over
//!   [`BOAR_RUSH_TICKS`] to `Attack_B`'s gore and stands through [`BOAR_RECOVER_TICKS`].
//! - **Winded.** A set-piece attack (every family above) or an ordinary beast's heavy attack
//!   that misses, dodged or missed by the hit table, leaves the beast winded
//!   ([`winded_ticks`], #1770): it holds still and begins nothing, and every blow on it deals
//!   the combat tuning's extra damage, the punish window.
//! - **Hop and spit.** The bog toad (#1000) fights at two ranges. Its Bog Spit is a creature
//!   ability: within 12 m and in sight it stands and casts for `Attack_A`'s 0.542 s up to the
//!   spit, and a green glob carries the bolt (`projectile`), so cover or a raised shield stops
//!   it. Close in, its one attack is a hop: from [`TOAD_HOP_UNITS`] beyond its reach it
//!   crouches through `Attack_B`, hops along its facing over [`TOAD_HOP_TICKS`] to the slam
//!   and sits still through [`TOAD_RECOVER_TICKS`]. Between them it crawls slowly, so the
//!   player chooses the range.
//!
//! - **Monsters.** The Mirefin Lurker and the Hill Ogre (#1704) wind up too, on the
//!   `greyhaven-monsters` kit's contact times: the Mirefin's quick claw rake and heavy bite, the
//!   ogre's quick backhand and heavy club. Their blows strike from each attack's recorded strike
//!   position (`strikeAtContact`), not a reference sword.
//!
//! A pending attack is canonical creature state, so replay and recovery continue mid-bite.
//! Outcomes stay health only, no knockback or hitstun, but for the ram's shove (#999).

use crate::{CreatureFamily, EntityRef};

/// How far past the reach it began from (units) a target of a beast's bite may still stand at
/// the contact tick and be bitten, for a target standing still: the blow's slack past the body
/// it measured from (#1539). A real step away dodges.
pub const CREATURE_ATTACK_SLACK_UNITS: i32 = crate::hurt_volume::BLOW_SLACK_UNITS;
/// Half the arc in front of a creature (#1313): a quarter turn, its front half, which its head
/// and claws reach (#1539).
pub const BITE_HALF_ARC: u16 = crate::trig::YAW_QUARTER_TURN;
/// One attack in this many is the heavy one.
pub const HEAVY_ATTACK_ODDS: u32 = 3;

/// How far past a beast's striking part its bite or claw carries (units, #1307, #1539): the
/// blow's slack.
pub const MUZZLE_REACH_UNITS: i32 = crate::hurt_volume::BLOW_SLACK_UNITS;

/// The body height (units) of `family`'s common template: the size its reach is measured at.
#[must_use]
pub const fn family_height(family: CreatureFamily) -> i32 {
    match family {
        CreatureFamily::Vermin => 30,
        CreatureFamily::Wolf | CreatureFamily::Boar => 90,
        CreatureFamily::Bear => 130,
        CreatureFamily::Spider => 46,
        CreatureFamily::Lurker => 30,
        CreatureFamily::Lynx => 80,
        CreatureFamily::Adder => 20,
        CreatureFamily::Bat => 38,
        CreatureFamily::Crayfish => 32,
        CreatureFamily::Stag => 200,
        CreatureFamily::Badger | CreatureFamily::Toad => 36,
        CreatureFamily::Ram => 100,
        CreatureFamily::Ogre => 280,
        CreatureFamily::Mirefin => 160,
        CreatureFamily::Marauder | CreatureFamily::Redbrand | CreatureFamily::Prop => 180,
    }
}

/// How far (units) from its centre a `family` creature begins its blow, before the target's own
/// half-width (#1307, #1539): as far as its striking part reaches at its quick attack's contact
/// pose (its muzzle, claw or antlers, measured from its model and clips), or for a humanoid its
/// reference sword's tip, at its common template's height ([`family_height`]). A wolf begins
/// about 1.2 m centre to centre from a player and a humanoid 1.5 m.
#[must_use]
pub const fn attack_reach(family: CreatureFamily) -> i32 {
    attack_reach_at(family, family_height(family))
}

/// [`attack_reach`] of a `family` body `height` units tall: a larger one (an elite) reaches
/// further.
#[must_use]
pub const fn attack_reach_at(family: CreatureFamily, height: i32) -> i32 {
    match crate::hurt_volume::family_plan(family) {
        Some(plan) => crate::hurt_volume::blow_reach(plan, height),
        None => crate::unit::CREATURE_REACH_UNITS,
    }
}

/// The lynx's pounce (#989), from the wildlife descriptor's `greyhaven.wild.lynx` clips: its
/// `Pounce_Windup` lasts 0.5 s and its `Pounce_Lunge` makes contact 0.333 s in, its root
/// travelling 1.37 m between 0.125 s and that contact; `Pounce_Recover` lasts 0.833 s.
const POUNCE_WINDUP_MS: u32 = 500;
const POUNCE_CONTACT_MS: u32 = POUNCE_WINDUP_MS + 333;
const POUNCE_LEAP_START_MS: u32 = POUNCE_WINDUP_MS + 125;
/// How far beyond its reach (units) a pouncer begins its pounce: the lunge's 1.37 m.
pub const POUNCE_LEAP_UNITS: i32 = 137;
/// The last ticks of a pounce's wind-up, from the lunge's take-off to its contact, in which
/// the pouncer leaps along its facing.
pub const POUNCE_LEAP_TICKS: u16 =
    crate::ticks_from_ms(POUNCE_CONTACT_MS) - crate::ticks_from_ms(POUNCE_LEAP_START_MS);
/// The leap's speed, covering [`POUNCE_LEAP_UNITS`] in [`POUNCE_LEAP_TICKS`] (6.9 m/s).
pub const POUNCE_LEAP_SPEED_SUBUNITS_PER_TICK: i32 = crate::subunits_per_tick(690);
/// Ticks after its contact a pouncer holds still in its `Pounce_Recover`, open to a counter.
pub const POUNCE_RECOVER_TICKS: u16 = crate::ticks_from_ms(833);

/// The marsh adder's coiled strike (#990), from the wildlife descriptor's
/// `greyhaven.wild.marsh-adder` clips: it hisses through one 1.333 s `Warn_Hiss_Loop`, then
/// its `Strike` (0.417 s) makes contact 0.208 s in; `Strike_Recover` lasts 0.833 s.
const ADDER_WARN_MS: u32 = 1_333;
const ADDER_CONTACT_MS: u32 = ADDER_WARN_MS + 208;
/// The adder's warning: the ticks it holds still, coiled and hissing, before it strikes.
pub const ADDER_WARN_TICKS: u16 = crate::ticks_from_ms(ADDER_WARN_MS);
/// Ticks after its contact the adder holds still, the rest of its `Strike` and its
/// `Strike_Recover`, open to a counter.
pub const ADDER_RECOVER_TICKS: u16 = crate::ticks_from_ms(417 - 208 + 833);
/// The adder slithers after a target at 1.2 m/s: a player who walks away leaves it behind.
pub const ADDER_SLITHER_SPEED_SUBUNITS_PER_TICK: i32 = crate::subunits_per_tick(120);

/// The cave bat's dive (#995), from the wildlife descriptor's `greyhaven.wild.cave-bat` clips:
/// its `Dive_Windup` lasts 0.5 s and its `Dive_Contact` makes contact 0.333 s in, its root
/// travelling 2.4 m along the dive line from the start to that contact, about 35° down;
/// `Dive_Contact` lasts 0.5 s and `Dive_Recover` 0.833 s.
const BAT_WINDUP_MS: u32 = 500;
const BAT_CONTACT_MS: u32 = BAT_WINDUP_MS + 333;
/// How far beyond its reach (units) the bat begins its dive: the dive line's 2 m across.
pub const BAT_DIVE_UNITS: i32 = 200;
/// The last ticks of the dive's wind-up, `Dive_Contact` up to its contact, in which the bat
/// stoops along its facing and down.
pub const BAT_DIVE_TICKS: u16 =
    crate::ticks_from_ms(BAT_CONTACT_MS) - crate::ticks_from_ms(BAT_WINDUP_MS);
/// The stoop's speed across, covering [`BAT_DIVE_UNITS`] in [`BAT_DIVE_TICKS`] (6 m/s).
pub const BAT_DIVE_SPEED_SUBUNITS_PER_TICK: i32 = crate::subunits_per_tick(600);
/// Ticks after its contact the bat hangs low, the rest of `Dive_Contact` and its
/// `Dive_Recover`, open to a counter.
pub const BAT_RECOVER_TICKS: u16 = crate::ticks_from_ms(500 - 333 + 833);
/// The bat flies after a target at 4.2 m/s: a running player outpaces it.
pub const BAT_FLIGHT_SPEED_SUBUNITS_PER_TICK: i32 = crate::subunits_per_tick(420);

/// The river crayfish's claw pinch (#996), from the wildlife descriptor's
/// `greyhaven.wild.river-crayfish` clips: `Attack_A` (1.25 s) raises a claw and pinches on its
/// contact 0.75 s in.
const CRAYFISH_CONTACT_MS: u32 = 750;
/// The crayfish's warning: ticks from the start of its claw raise to the pinch.
pub const CRAYFISH_CONTACT_TICKS: u16 = crate::ticks_from_ms(CRAYFISH_CONTACT_MS);
/// Ticks after its contact the crayfish holds its pinch still, the rest of `Attack_A`.
pub const CRAYFISH_RECOVER_TICKS: u16 = crate::ticks_from_ms(1_250 - CRAYFISH_CONTACT_MS);
/// The crayfish scuttles after a target at 1.5 m/s: a player who walks away leaves it behind.
pub const CRAYFISH_SCUTTLE_SPEED_SUBUNITS_PER_TICK: i32 = crate::subunits_per_tick(150);

/// The stag's antler charge (#997), from the wildlife descriptor's `greyhaven.wild.stag` clips
/// (asset-tooling #804): it warns through one 1 s `Alert`, then its `Attack_A` (1.333 s) makes
/// contact 0.625 s in, its root travelling 2 m between 0.333 s and that contact. The release's
/// `Attack_B` is a rearing swipe the zone does not use.
const STAG_ALERT_MS: u32 = 1_000;
const STAG_CONTACT_MS: u32 = STAG_ALERT_MS + 625;
const STAG_CHARGE_START_MS: u32 = STAG_ALERT_MS + 333;
/// The stag's warning: the ticks it stands head up before it lowers its antlers.
pub const STAG_ALERT_TICKS: u16 = crate::ticks_from_ms(STAG_ALERT_MS);
/// How far beyond its reach (units) the stag begins its charge: `Attack_A`'s 2 m.
pub const STAG_CHARGE_UNITS: i32 = 200;
/// The last ticks of the charge's wind-up, from its take-off to its contact, in which the
/// stag charges along its facing.
pub const STAG_CHARGE_TICKS: u16 =
    crate::ticks_from_ms(STAG_CONTACT_MS) - crate::ticks_from_ms(STAG_CHARGE_START_MS);
/// The charge's speed, covering [`STAG_CHARGE_UNITS`] in [`STAG_CHARGE_TICKS`] (6.9 m/s).
pub const STAG_CHARGE_SPEED_SUBUNITS_PER_TICK: i32 = crate::subunits_per_tick(690);
/// Ticks after its contact the stag stands still, the rest of `Attack_A`, open to a counter.
pub const STAG_RECOVER_TICKS: u16 = crate::ticks_from_ms(1_333 - 625);

/// The badger's flurry (#998), from the wildlife descriptor's `greyhaven.wild.badger` clips
/// (asset-tooling #783): `Attack_A` (0.667 s) rakes a claw on its contact 0.292 s in, and
/// `Attack_B` (0.917 s), played straight after it, bites on its contact 0.458 s in.
const BADGER_CLAW_CONTACT_MS: u32 = 292;
const BADGER_CLAW_MS: u32 = 667;
const BADGER_BITE_CONTACT_MS: u32 = BADGER_CLAW_MS + 458;
const BADGER_BITE_MS: u32 = 917;
/// Ticks from the start of the badger's flurry to its claw's contact.
pub const BADGER_CLAW_CONTACT_TICKS: u16 = crate::ticks_from_ms(BADGER_CLAW_CONTACT_MS);
/// Ticks from the start of the badger's flurry to its bite's contact, `Attack_B`'s contact
/// after the whole `Attack_A`.
pub const BADGER_BITE_CONTACT_TICKS: u16 = crate::ticks_from_ms(BADGER_BITE_CONTACT_MS);
/// Ticks after its bite the badger stands open, the rest of `Attack_B`, before it hunkers
/// back behind its guard.
pub const BADGER_RECOVER_TICKS: u16 =
    crate::ticks_from_ms(BADGER_CLAW_MS + BADGER_BITE_MS) - BADGER_BITE_CONTACT_TICKS;
/// The badger shuffles after a target at 1.8 m/s: a stubborn short pursuit a walking player
/// still leaves behind.
pub const BADGER_SHUFFLE_SPEED_SUBUNITS_PER_TICK: i32 = crate::subunits_per_tick(180);

/// The highland ram's rush (#999), from the wildlife descriptor's `greyhaven.wild.highland-ram`
/// clips (asset-tooling #782): it lowers its head and stamps through one 1 s `Alert`, then its
/// `Attack_B` (1.25 s) rushes, its root travelling 1.6 m between 0.25 s and its butt's contact
/// 0.542 s in. The release's `Attack_A` is a standing headbutt the zone does not use.
const RAM_ALERT_MS: u32 = 1_000;
const RAM_CONTACT_MS: u32 = RAM_ALERT_MS + 542;
const RAM_RUSH_START_MS: u32 = RAM_ALERT_MS + 250;
/// The ram's warning: the ticks it stands head down and stamping before it rushes.
pub const RAM_ALERT_TICKS: u16 = crate::ticks_from_ms(RAM_ALERT_MS);
/// How far beyond its reach (units) the ram begins its rush: `Attack_B`'s 1.6 m.
pub const RAM_RUSH_UNITS: i32 = 160;
/// The last ticks of the rush's wind-up, from its take-off to its butt, in which the ram
/// rushes along its facing.
pub const RAM_RUSH_TICKS: u16 =
    crate::ticks_from_ms(RAM_CONTACT_MS) - crate::ticks_from_ms(RAM_RUSH_START_MS);
/// The rush's top speed, enough to cover [`RAM_RUSH_UNITS`] in [`RAM_RUSH_TICKS`] (6 m/s); like
/// every leap it closes only the gap to its reach.
pub const RAM_RUSH_SPEED_SUBUNITS_PER_TICK: i32 = crate::subunits_per_tick(600);
/// Ticks after its butt the ram stands winded, the rest of `Attack_B`, open to a counter.
pub const RAM_RECOVER_TICKS: u16 = crate::ticks_from_ms(1_250 - 542);
/// How far (units) a landed butt shoves its target along the ram's facing: 1.2 m, a large
/// creature's shove (#297).
pub const RAM_SHOVE_UNITS: i32 = crate::SHOVE_UNITS;

/// The boar's charge (#1770), from the wildlife descriptor's `greyhaven.wild.boar` clips: it
/// paws and stamps through one 0.833 s `Alert`, then its `Attack_B` (1 s) gores on its contact
/// 0.625 s in. The clip holds its body in place; the zone rushes it along its facing from
/// 0.25 s into `Attack_B` to that contact. Its quick `Attack_A` bite goes unused: the starter
/// beast teaches reading a wind-up and stepping out of its line.
const BOAR_ALERT_MS: u32 = 833;
const BOAR_CONTACT_MS: u32 = BOAR_ALERT_MS + 625;
const BOAR_RUSH_START_MS: u32 = BOAR_ALERT_MS + 250;
/// The boar's warning: the ticks it paws and stamps before it rushes.
pub const BOAR_ALERT_TICKS: u16 = crate::ticks_from_ms(BOAR_ALERT_MS);
/// How far beyond its reach (units) the boar begins its charge: 1.4 m, a short rush the
/// stamping warns of.
pub const BOAR_RUSH_UNITS: i32 = 140;
/// The last ticks of the charge's wind-up, from its take-off to its gore, in which the boar
/// rushes along its facing.
pub const BOAR_RUSH_TICKS: u16 =
    crate::ticks_from_ms(BOAR_CONTACT_MS) - crate::ticks_from_ms(BOAR_RUSH_START_MS);
/// The rush's top speed, enough to cover [`BOAR_RUSH_UNITS`] in [`BOAR_RUSH_TICKS`] (4.5 m/s);
/// like every leap it closes only the gap to its reach.
pub const BOAR_RUSH_SPEED_SUBUNITS_PER_TICK: i32 = crate::subunits_per_tick(450);
/// Ticks after its gore the boar stands still, the rest of `Attack_B`.
pub const BOAR_RECOVER_TICKS: u16 = crate::ticks_from_ms(1_000 - 625);

/// The bog toad's hop (#1000), from the wildlife descriptor's `greyhaven.wild.bog-toad` clips:
/// its `Attack_B` (1 s) crouches and hops, its root travelling 0.6 m between 0.25 s and the
/// slam's contact 0.583 s in. Its `Attack_A` is the spit, a creature ability (Bog Spit).
const TOAD_CONTACT_MS: u32 = 583;
const TOAD_HOP_START_MS: u32 = 250;
/// How far beyond its reach (units) the toad begins its hop: `Attack_B`'s 0.6 m.
pub const TOAD_HOP_UNITS: i32 = 60;
/// The hop's last ticks, from take-off to the slam, in which the toad hops along its facing.
pub const TOAD_HOP_TICKS: u16 =
    crate::ticks_from_ms(TOAD_CONTACT_MS) - crate::ticks_from_ms(TOAD_HOP_START_MS);
/// The hop's top speed, enough for [`TOAD_HOP_UNITS`] in [`TOAD_HOP_TICKS`] (1.8 m/s).
pub const TOAD_HOP_SPEED_SUBUNITS_PER_TICK: i32 = crate::subunits_per_tick(180);
/// Ticks after its slam the toad sits still, the rest of `Attack_B`, open to a counter.
pub const TOAD_RECOVER_TICKS: u16 = crate::ticks_from_ms(1_000 - TOAD_CONTACT_MS);
/// The toad crawls after a target at 1.2 m/s, so a player can open the range it spits across.
pub const TOAD_CRAWL_SPEED_SUBUNITS_PER_TICK: i32 = crate::subunits_per_tick(120);

/// A set-piece attack (#989, #990): one attack, begun from [`Self::leap_units`] beyond the
/// creature's reach, wound up standing still and turning toward its target, closed with a leap
/// over the wind-up's last [`Self::leap_ticks`], then a still recovery of
/// [`Self::recover_ticks`] after its contact. Between attacks it closes in at
/// [`Self::approach_speed`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Lunge {
    pub leap_units: i32,
    pub leap_ticks: u16,
    pub leap_speed: i32,
    pub recover_ticks: u16,
    pub approach_speed: i32,
}

/// The set-piece attack of `family`, if it has one: the lynx's pounce (#989), the marsh
/// adder's coiled strike (#990), the cave bat's dive (#995), the river crayfish's claw pinch
/// (#996) and the stag's antler charge (#997).
#[must_use]
pub const fn lunge(family: CreatureFamily) -> Option<Lunge> {
    match family {
        CreatureFamily::Lynx => Some(Lunge {
            leap_units: POUNCE_LEAP_UNITS,
            leap_ticks: POUNCE_LEAP_TICKS,
            leap_speed: POUNCE_LEAP_SPEED_SUBUNITS_PER_TICK,
            recover_ticks: POUNCE_RECOVER_TICKS,
            approach_speed: crate::CREATURE_WALK_SPEED_SUBUNITS_PER_TICK,
        }),
        CreatureFamily::Adder => Some(Lunge {
            leap_units: 0,
            leap_ticks: 0,
            leap_speed: 0,
            recover_ticks: ADDER_RECOVER_TICKS,
            approach_speed: ADDER_SLITHER_SPEED_SUBUNITS_PER_TICK,
        }),
        CreatureFamily::Bat => Some(Lunge {
            leap_units: BAT_DIVE_UNITS,
            leap_ticks: BAT_DIVE_TICKS,
            leap_speed: BAT_DIVE_SPEED_SUBUNITS_PER_TICK,
            recover_ticks: BAT_RECOVER_TICKS,
            approach_speed: BAT_FLIGHT_SPEED_SUBUNITS_PER_TICK,
        }),
        CreatureFamily::Crayfish => Some(Lunge {
            leap_units: 0,
            leap_ticks: 0,
            leap_speed: 0,
            recover_ticks: CRAYFISH_RECOVER_TICKS,
            approach_speed: CRAYFISH_SCUTTLE_SPEED_SUBUNITS_PER_TICK,
        }),
        CreatureFamily::Stag => Some(Lunge {
            leap_units: STAG_CHARGE_UNITS,
            leap_ticks: STAG_CHARGE_TICKS,
            leap_speed: STAG_CHARGE_SPEED_SUBUNITS_PER_TICK,
            recover_ticks: STAG_RECOVER_TICKS,
            approach_speed: crate::CREATURE_WALK_SPEED_SUBUNITS_PER_TICK,
        }),
        CreatureFamily::Badger => Some(Lunge {
            leap_units: 0,
            leap_ticks: 0,
            leap_speed: 0,
            recover_ticks: BADGER_RECOVER_TICKS,
            approach_speed: BADGER_SHUFFLE_SPEED_SUBUNITS_PER_TICK,
        }),
        CreatureFamily::Ram => Some(Lunge {
            leap_units: RAM_RUSH_UNITS,
            leap_ticks: RAM_RUSH_TICKS,
            leap_speed: RAM_RUSH_SPEED_SUBUNITS_PER_TICK,
            recover_ticks: RAM_RECOVER_TICKS,
            approach_speed: crate::CREATURE_WALK_SPEED_SUBUNITS_PER_TICK,
        }),
        CreatureFamily::Boar => Some(Lunge {
            leap_units: BOAR_RUSH_UNITS,
            leap_ticks: BOAR_RUSH_TICKS,
            leap_speed: BOAR_RUSH_SPEED_SUBUNITS_PER_TICK,
            recover_ticks: BOAR_RECOVER_TICKS,
            approach_speed: crate::CREATURE_WALK_SPEED_SUBUNITS_PER_TICK,
        }),
        CreatureFamily::Toad => Some(Lunge {
            leap_units: TOAD_HOP_UNITS,
            leap_ticks: TOAD_HOP_TICKS,
            leap_speed: TOAD_HOP_SPEED_SUBUNITS_PER_TICK,
            recover_ticks: TOAD_RECOVER_TICKS,
            approach_speed: TOAD_CRAWL_SPEED_SUBUNITS_PER_TICK,
        }),
        _ => None,
    }
}

/// The attack a `family` creature's `attack` runs straight on into once it lands or misses,
/// with that attack's contact ticks after this one's: the badger's claw into its bite (#998).
/// One `CreatureAttackBegan` opens the whole flurry, so clients play both clips back to back.
#[must_use]
pub const fn follow_up(
    family: CreatureFamily,
    attack: CreatureAttack,
) -> Option<(CreatureAttack, u16)> {
    match (family, attack) {
        (CreatureFamily::Badger, CreatureAttack::Quick) => Some((
            CreatureAttack::Heavy,
            BADGER_BITE_CONTACT_TICKS - BADGER_CLAW_CONTACT_TICKS,
        )),
        _ => None,
    }
}

/// How long a `family` beast stands winded after its `attack` missed (#1770, Atlas 5.2.i1770),
/// dodged or missed by the hit table: a set-piece attacker's charge, pounce or dive for the
/// combat tuning's `charge_ms`, an ordinary beast's heavy attack for its `heavy_ms`. A quick
/// bite and a flurry's first blow (#998), whose next one still follows, wind nothing. Both
/// clients read it to show the window the zone opened.
#[must_use]
pub fn winded_ticks(family: CreatureFamily, attack: CreatureAttack) -> Option<u16> {
    if follow_up(family, attack).is_some() {
        return None;
    }
    let tuning = crate::content::greyhaven_vale::combat_tuning::winded();
    let ticks = if lunge(family).is_some() {
        tuning.charge_ticks
    } else if attack == CreatureAttack::Heavy && contact_ticks(family, attack).is_some() {
        tuning.heavy_ticks
    } else {
        return None;
    };
    (ticks > 0).then_some(ticks)
}

/// Ticks from the start of `family`'s set-piece attack to its last contact: a flurry's last
/// blow (#998), else its one attack's.
#[must_use]
pub const fn last_contact_ticks(family: CreatureFamily) -> Option<u16> {
    match follow_up(family, CreatureAttack::Quick) {
        Some((attack, _)) => contact_ticks(family, attack),
        None => contact_ticks(family, CreatureAttack::Quick),
    }
}

/// One of a beast's two attacks, its `Attack_A` and `Attack_B` clips.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, strum::VariantArray)]
pub enum CreatureAttack {
    /// The quick bite or swipe.
    Quick,
    /// The slower lunge with a longer wind-up, dealing half again.
    Heavy,
}

impl CreatureAttack {
    /// Stable wire and canonical code.
    #[must_use]
    pub const fn code(self) -> u8 {
        match self {
            Self::Quick => 0,
            Self::Heavy => 1,
        }
    }

    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Quick),
            1 => Some(Self::Heavy),
            _ => None,
        }
    }

    /// Its damage from a rolled `amount`.
    #[must_use]
    pub const fn damage(self, amount: u32) -> u32 {
        match self {
            Self::Quick => amount,
            Self::Heavy => amount * 3 / 2,
        }
    }
}

/// Ticks from the start of `family`'s `attack` to its bite, the wildlife descriptor's
/// `contactSeconds` (asset-tooling #716, #723); `None` for families that swing at once.
#[must_use]
pub const fn contact_ticks(family: CreatureFamily, attack: CreatureAttack) -> Option<u16> {
    let [quick, heavy] = match family {
        CreatureFamily::Wolf => [375, 583],
        // The boar (#1770) charges only: its `Alert`, then `Attack_B`'s gore.
        CreatureFamily::Boar => [BOAR_CONTACT_MS, BOAR_CONTACT_MS],
        CreatureFamily::Vermin => [417, 500],
        CreatureFamily::Bear => [458, 833],
        CreatureFamily::Spider => [375, 583],
        CreatureFamily::Lurker => [333, 583],
        // The lynx (#989) pounces only: `Pounce_Windup`'s 0.5 s, then `Pounce_Lunge`'s contact.
        CreatureFamily::Lynx => [POUNCE_CONTACT_MS, POUNCE_CONTACT_MS],
        // The adder (#990) strikes only: its hiss, then `Strike`'s contact.
        CreatureFamily::Adder => [ADDER_CONTACT_MS, ADDER_CONTACT_MS],
        // The bat (#995) dives only: `Dive_Windup`'s 0.5 s, then `Dive_Contact`'s contact.
        CreatureFamily::Bat => [BAT_CONTACT_MS, BAT_CONTACT_MS],
        // The crayfish (#996) pinches only: `Attack_A`'s claw raise, then its contact.
        CreatureFamily::Crayfish => [CRAYFISH_CONTACT_MS, CRAYFISH_CONTACT_MS],
        // The stag (#997) charges only: its `Alert`, then `Attack_A`'s contact.
        CreatureFamily::Stag => [STAG_CONTACT_MS, STAG_CONTACT_MS],
        // The badger (#998) opens its flurry with the claw, and its bite follows (`follow_up`),
        // both counted from the flurry's start.
        CreatureFamily::Badger => [BADGER_CLAW_CONTACT_MS, BADGER_BITE_CONTACT_MS],
        // The ram (#999) rushes only: its `Alert`, then `Attack_B`'s butt.
        CreatureFamily::Ram => [RAM_CONTACT_MS, RAM_CONTACT_MS],
        // The toad (#1000) hops only: `Attack_B`'s slam.
        CreatureFamily::Toad => [TOAD_CONTACT_MS, TOAD_CONTACT_MS],
        // The monsters kit's descriptor (#1704, asset-tooling #971): the Mirefin rakes with its
        // claw in `Attack_A` and bites in `Attack_B`; the ogre backhands with its free hand in
        // `Attack_B` and brings its club down in `Attack_A`.
        CreatureFamily::Mirefin => [333, 542],
        CreatureFamily::Ogre => [625, 917],
        CreatureFamily::Marauder | CreatureFamily::Redbrand | CreatureFamily::Prop => {
            return None;
        }
    };
    Some(crate::ticks_from_ms(match attack {
        CreatureAttack::Quick => quick,
        CreatureAttack::Heavy => heavy,
    }))
}

/// A creature attack between its start and its bite.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PendingAttack {
    pub attack: CreatureAttack,
    /// The unit it began on, which it bites if still in reach.
    pub target: EntityRef,
    /// Ticks of wind-up left.
    pub contact: u16,
}

impl PendingAttack {
    /// Whether a `family` creature holding it is in its leap (#989): its [`Lunge`]'s last
    /// [`Lunge::leap_ticks`] of the wind-up.
    #[must_use]
    pub const fn leaping(self, family: CreatureFamily) -> bool {
        match lunge(family) {
            Some(lunge) => self.contact <= lunge.leap_ticks,
            None => false,
        }
    }

    /// Whether a `family` creature may hold it: a family that winds up, no further from its
    /// bite than the attack's whole wind-up.
    #[must_use]
    pub const fn is_valid(self, family: CreatureFamily) -> bool {
        match contact_ticks(family, self.attack) {
            Some(ticks) => self.contact > 0 && self.contact <= ticks,
            None => false,
        }
    }
}

/// A creature's blow at a scripted objective (#1019, #1229): a raid's barn or civilians, a
/// crossing's cart, a watched flock's sheep. These are not units with bodies, so the blow lands
/// on the swing timer at the incident's reach, for its level's damage midpoint; each incident
/// keeps its own objective, reach, scaling and outcome.
impl crate::ZoneSimulation {
    /// Whether creature `id`'s swing is ready for an objective: idle (in no fight), neither
    /// stunned nor casting, its swing timer run out. Life and reach are the caller's.
    pub(crate) fn objective_swing_ready(&self, id: crate::CreatureId) -> bool {
        self.creatures.get(&id).is_some_and(|creature| {
            matches!(creature.ai, crate::CreatureAi::Idle { .. })
                && !crate::aura::has_kind(&creature.auras, crate::AuraKind::Stun)
                && creature.swing_timer == 0
                && creature.cast.is_none()
        })
    }

    /// Creature `id` strikes an objective: its swing timer starts, observers see the blow at
    /// `target` (`None` for a structure), and the midpoint of its level's damage range is the
    /// hit, for the caller to apply. `None` when the creature is gone.
    pub(crate) fn strike_objective(
        &mut self,
        id: crate::CreatureId,
        template: &crate::CreatureTemplate,
        target: Option<EntityRef>,
    ) -> Option<u32> {
        let creature = self.creatures.get_mut(&id)?;
        let [low, high] = template.damage_at(creature.level);
        creature.swing_timer = template.swing_ticks;
        let source = EntityRef::Creature(id);
        self.notify_observers(
            &[source],
            &std::collections::BTreeSet::new(),
            crate::ZoneEvent::AttackPerformed { source, target },
        );
        Some((u32::from(low) + u32::from(high)).div_ceil(2))
    }
}
