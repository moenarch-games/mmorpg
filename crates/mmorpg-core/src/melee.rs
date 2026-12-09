//! The basic attack as movement-state strikes (#885, Atlas 5.2.i885).
//!
//! A pressed swing (#517) becomes one of [`StrikeVariant`]'s strikes, picked from the
//! striker's movement when it begins: airborne the jumping strike, running forward on the
//! ground the running strike, otherwise the next strike of the standing chain. The weapon's
//! [`WeaponFamily`] row ([`FamilyMelee`]) times, shapes and weights it. Every class strikes
//! this way; the Warden's stance (#155) still scales its damage on top.
//!
//! A strike runs on the same swing path as before, with the swing timer as its recovery:
//!
//! - **Wind-up.** The strike begins when the swing timer allows: observers see
//!   [`ZoneEvent::StrikeBegan`], and the swing timer runs for the strike's interval. A running
//!   strike's lunge carries the body forward through its wind-up ([`Self::lunge_velocity`]).
//! - **First contact (#1618).** Through the last ticks of its wind-up the weapon's slash
//!   sweeps ahead of the striker's facing at that tick: each tick tests only the frames its
//!   blade newly passes ([`sim_combat::trace::tick_frames`]) against the bodies where they stand
//!   that tick, and a unit the blade meets takes the ordinary hit table's blow then, once per
//!   strike, at most [`STRIKE_HITS`] units. The contact tick tests the rest of the slash, its
//!   follow-through included, and ends the strike: its rewards and a whiff are decided there.
//!   A jumping strike lands on touchdown, never before its wind-up, in a small area ahead, and
//!   its landing recovery follows.
//! - **Chain.** A chain strike opens [`CHAIN_WINDOW_TICKS`] after its recovery in which the
//!   next press continues the chain; the finisher, a running and a jumping strike start it
//!   over.
//! - **Timing rewards (#928).** A jumping strike whose touchdown meets the end of its wind-up
//!   within [`LANDING_STRIKE_TOLERANCE_TICKS`] is a landing strike: its landing recovery is
//!   halved. A first or second chain strike that connects opens [`FOLLOW_UP_WINDOW_TICKS`] at
//!   its contact in which a fresh press begins the next chain strike at once, cutting the rest
//!   of the recovery; a press already waiting at the contact keeps the ordinary chain. A spear
//!   master's running strike that connects does the same into the chain's second thrust: the
//!   Running Thrust (#915, [`crate::mastery::running_thrust`]). The striker sees
//!   [`ZoneEvent::StrikeRewarded`] for each.
//!
//! The chain, its windows, a pending strike and the strike that last made contact are
//! canonical player state, so replay and recovery continue mid-chain exactly. The struck body's
//! hit reaction (#1627) is the zone's: a flinch, or a stagger on a critical; a sword strike
//! (#1802, the strike table's [`sim_combat::melee::sword_strike`]) carves through up to its
//! row's cleave and staggers, knocks back or launches what it lands on along its cut
//! ([`crate::cleave`]).
//!
//! This module *executes* the strike: its variant, profile, contact and lunge. Whether a
//! pressed strike may begin, which chain strike it continues, what a stun does to its wind-up
//! and which phase it is in belong to the action graph ([`crate::action`], #1221), which
//! reads the same canonical state as [`crate::action::ActionId::BasicMelee`].

use crate::physics::RigidBody;
use crate::zone::PlayerState;
use crate::{
    CHAIN_WINDOW_TICKS, EntityRef, FOLLOW_UP_WINDOW_TICKS, FamilyMelee,
    LANDING_STRIKE_RECOVERY_PERCENT, LANDING_STRIKE_TOLERANCE_TICKS, MAX_INTERVAL_TICKS,
    MeleeStance, PlayerClass, PlayerId, StrikeProfile, StrikeReward, StrikeVariant, WeaponFamily,
    ZoneError, ZoneEvent, ZoneSimulation,
};
use sim_combat::melee::scaled_damage;

/// Horizontal speed (subunits per tick) from which a forward-moving striker runs: three
/// quarters of [`crate::RUN_SPEED_UNITS_PER_SECOND`] (4.5 m/s), as the Warden's charge (#155).
const RUNNING_SPEED_SUBUNITS_PER_TICK: i64 = crate::subunits_per_tick(450) as i64;
/// A run heads within acos(0.7) ≈ 45° of the facing: cos² ≥ 49/100.
const RUNNING_COS_SQUARED: [i64; 2] = [49, 100];
/// A lunge stops once an attackable unit stands this close (XZ centre distance) in its arc.
const LUNGE_STOP_UNITS: i32 = 150;
/// A jumping strike that has not touched down this long (1.5 s) after its press lands in the air,
/// so a long fall never holds the weapon.
pub const JUMP_STRIKE_AIR_TICKS: u16 = crate::ticks_from_ms(1_500);
/// The most units one basic strike's blade strikes (#1618), each once: more than one slash
/// has ever had room to meet.
pub const STRIKE_HITS: usize = 8;

/// A strike between its press and its contact.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PendingStrike {
    pub family: WeaponFamily,
    pub variant: StrikeVariant,
    /// Ticks of wind-up left. A jumping strike counts down [`JUMP_STRIKE_AIR_TICKS`] instead:
    /// it lands on touchdown once its wind-up has passed, and in the air when they run out.
    pub contact: u16,
    /// The Warden's stance when the strike began (#155), which scales its damage.
    pub stance: Option<MeleeStance>,
    /// Ticks a jumping strike has stood on the ground since its last touchdown (saturating),
    /// so its landing can be timed against its wind-up (#928); `0` while airborne.
    pub grounded: u8,
    /// The camera aim the strike was pressed with (#1319); `None` aims at each body.
    pub aim: Option<i16>,
    /// The units its blade already struck (#1618), in strike order, packed from the front.
    pub struck: [Option<EntityRef>; STRIKE_HITS],
}

impl PendingStrike {
    /// Whether `struck` holds no unit after a gap and none twice.
    #[must_use]
    pub fn struck_is_valid(&self) -> bool {
        let count = self.struck.iter().take_while(|unit| unit.is_some()).count();
        self.struck[count..].iter().all(Option::is_none)
            && (0..count).all(|index| !self.struck[..index].contains(&self.struck[index]))
    }

    /// The countdown the strike begins with: its wind-up, or a jumping strike's longest flight.
    #[must_use]
    pub const fn countdown(family: WeaponFamily, variant: StrikeVariant) -> u16 {
        match variant {
            StrikeVariant::Jumping => JUMP_STRIKE_AIR_TICKS,
            _ => FamilyMelee::of(family).strike(variant).contact_ticks,
        }
    }

    /// Whether the strike lands this tick, its countdown already advanced: on contact, or a
    /// jumping strike on the ground after its wind-up.
    const fn lands(self, airborne: bool) -> bool {
        if self.contact == 0 {
            return true;
        }
        let StrikeVariant::Jumping = self.variant else {
            return false;
        };
        let flown = JUMP_STRIKE_AIR_TICKS - self.contact;
        !airborne && flown >= FamilyMelee::of(self.family).jumping.contact_ticks
    }

    /// Whether a jumping strike landing now is a timed landing strike (#928): it touched down
    /// within [`LANDING_STRIKE_TOLERANCE_TICKS`] either side of the end of its wind-up. A
    /// touchdown before it waited `grounded - 1` ticks; one after it is late by the flight
    /// beyond the wind-up. A strike that ran out of air never times.
    const fn timed_landing(self) -> bool {
        if self.grounded == 0 {
            return false;
        }
        let flown = JUMP_STRIKE_AIR_TICKS - self.contact;
        let late = flown.saturating_sub(FamilyMelee::of(self.family).jumping.contact_ticks);
        (self.grounded as u16) <= LANDING_STRIKE_TOLERANCE_TICKS + 1
            && late <= LANDING_STRIKE_TOLERANCE_TICKS
    }
}

/// A player's basic-strike state, as canonical snapshots carry it.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct MeleeState {
    /// The chain strike a standing press makes next, `0` for the first.
    pub chain: u8,
    /// Ticks left in which a standing press continues the chain; at zero it starts over.
    pub window: u16,
    /// Ticks left in which a fresh press follows up a standing hit at once (#928).
    pub follow_up: u16,
    pub pending: Option<PendingStrike>,
    /// The strike that made contact last, while its recovery (the swing timer) or its chain
    /// window runs (#1221): the action graph's recovery and follow-up identity. Never set
    /// while another strike is pending.
    pub last: Option<StrikeVariant>,
}

impl MeleeState {
    /// Within range: a known chain strike, a window no longer than the longest interval and
    /// its window, a follow-up window only within a running chain and between strikes, a
    /// pending strike no further from its contact than its own wind-up, and a struck strike
    /// only between strikes.
    #[must_use]
    pub fn is_valid(self) -> bool {
        if self.follow_up > FOLLOW_UP_WINDOW_TICKS
            || (self.follow_up > 0 && (self.chain == 0 || self.pending.is_some()))
            || (self.last.is_some() && self.pending.is_some())
        {
            return false;
        }
        let pending_ok = match self.pending {
            None => true,
            Some(pending) => {
                pending.contact <= PendingStrike::countdown(pending.family, pending.variant)
                    && pending.struck_is_valid()
            }
        };
        self.chain < crate::CHAIN_LENGTH
            && self.window <= MAX_INTERVAL_TICKS + CHAIN_WINDOW_TICKS
            && (self.window > 0 || self.chain == 0)
            && pending_ok
    }
}

/// The melee family a player strikes with: the main-hand weapon's, else the class's own
/// weapon (the Warden's sword, the Ranger's bow, the Rogue's daggers, the Cleric's mace,
/// the other casters' staves), else bare hands.
/// A strike of `family` as the main-hand weapon shapes it: its find's trait (#918) while the
/// weapon is of that family.
fn strike_profile(
    state: &PlayerState,
    family: WeaponFamily,
    variant: StrikeVariant,
) -> StrikeProfile {
    let main_hand = state.equipment.item(crate::EquipmentSlot::MainHand);
    crate::shaped_strike(family, variant, main_hand)
}

/// The strike profile a pending strike of `family` and `variant` resolves with, for the hitbox
/// debug view (#1311): the same one its contact uses.
pub(crate) fn strike_profile_of(
    state: &PlayerState,
    family: WeaponFamily,
    variant: StrikeVariant,
) -> StrikeProfile {
    strike_profile(state, family, variant)
}

/// The strike table's row of a sword strike (#1802); `None` for another family's.
pub const fn sword_row(
    family: WeaponFamily,
    variant: StrikeVariant,
) -> Option<sim_combat::melee::StrikeRow> {
    match family {
        WeaponFamily::Sword => Some(sim_combat::melee::sword_strike(
            sim_combat::melee::StrikeId::Basic(variant),
        )),
        _ => None,
    }
}

pub(crate) fn weapon_family(state: &PlayerState) -> WeaponFamily {
    let weapon = state.equipment.slots()[usize::from(crate::EquipmentSlot::MainHand.index())]
        .and_then(crate::item_template)
        .and_then(|template| template.weapon);
    weapon.unwrap_or(match state.class.map(|choice| choice.class) {
        None => WeaponFamily::Unarmed,
        Some(PlayerClass::Warden) => WeaponFamily::Sword,
        Some(PlayerClass::Ranger) => WeaponFamily::Bow,
        Some(PlayerClass::Rogue) => WeaponFamily::Dagger,
        Some(PlayerClass::Cleric) => WeaponFamily::Mace,
        Some(PlayerClass::Arcanist | PlayerClass::Necromancer | PlayerClass::Druid) => {
            WeaponFamily::Staff
        }
    })
}

impl ZoneSimulation {
    /// The weapon family a player's basic strikes take (#885): its main hand's, else its
    /// class's; `None` for one not in the zone. A scripted fighter reads it to step in to its
    /// reach (`FamilyMelee::step_in_units`).
    #[must_use]
    pub fn player_weapon_family(&self, player_id: PlayerId) -> Option<WeaponFamily> {
        self.players.get(&player_id).map(weapon_family)
    }

    /// The player's main-hand item, whose look a strike reaches with (#1378).
    pub(crate) fn main_hand(&self, player_id: PlayerId) -> Option<crate::ItemId> {
        self.players
            .get(&player_id)
            .and_then(|state| state.equipment.item(crate::EquipmentSlot::MainHand))
    }

    /// Whether the grounded player runs forward: forward intent held, and the body moving at
    /// least at [`RUNNING_SPEED_SUBUNITS_PER_TICK`] within 45° of its facing.
    fn runs_forward(&self, player_id: PlayerId, state: &PlayerState) -> Result<bool, ZoneError> {
        if state.forward.get() <= 0 {
            return Ok(false);
        }
        let velocity = self.player_body(player_id).map(RigidBody::velocity)?;
        let (vx, vz) = (i64::from(velocity.x), i64::from(velocity.z));
        let speed_squared = vx * vx + vz * vz;
        if speed_squared < RUNNING_SPEED_SUBUNITS_PER_TICK.pow(2) {
            return Ok(false);
        }
        let (dx, dz) = crate::trig::direction(state.facing);
        let along = i128::from(vx * i64::from(dx) + vz * i64::from(dz));
        let one = i128::from(crate::trig::TRIG_ONE);
        let [numerator, denominator] = RUNNING_COS_SQUARED.map(i128::from);
        Ok(along > 0
            && along * along * denominator >= numerator * i128::from(speed_squared) * one * one)
    }

    /// Begins the pressed strike: picks it from the movement and the chain, starts the swing
    /// timer and the wind-up, and shows it to everyone watching.
    pub(crate) fn begin_strike(&mut self, player_id: PlayerId) -> Result<(), ZoneError> {
        let Some(state) = self.players.get(&player_id) else {
            return Ok(());
        };
        let airborne = state.landing.airborne && !state.swimming;
        let running = !airborne && self.runs_forward(player_id, state)?;
        let chain = crate::action::basic_chain_step(state);
        let variant = StrikeVariant::select(airborne, running, chain);
        let family = weapon_family(state);
        let profile = strike_profile(state, family, variant);
        let interval = crate::aura::hasted_swing(profile.interval_ticks, &state.auras);
        let target = state.target;
        let state_aim = state.swing_aim;
        // The Warden's stance is read as the strike begins: a jump strike lands as an
        // airborne blow, and lengthens its landing (#155).
        let stance = self.melee_stance(player_id, target)?;
        self.update_player(player_id, |player| {
            if stance == Some(MeleeStance::Airborne) {
                player.landing.attacked_airborne = true;
            }
            player.swing_queued = false;
            player.swing_aim = None;
            // A jumping strike's recovery begins when it lands.
            player.swing_timer = if variant == StrikeVariant::Jumping {
                0
            } else {
                interval
            };
            player.melee = MeleeState {
                chain: variant.next_chain(),
                window: if variant.is_chain() && variant.next_chain() > 0 {
                    interval.saturating_add(CHAIN_WINDOW_TICKS)
                } else {
                    0
                },
                follow_up: 0,
                pending: Some(PendingStrike {
                    family,
                    variant,
                    contact: PendingStrike::countdown(family, variant),
                    stance,
                    grounded: 0,
                    aim: state_aim,
                    struck: [None; STRIKE_HITS],
                }),
                last: None,
            };
        });
        let source = EntityRef::Player(player_id);
        self.notify_observers(
            &[source],
            &std::collections::BTreeSet::new(),
            ZoneEvent::StrikeBegan {
                source,
                family,
                variant,
                contact: profile.contact_ticks,
                aim: state_aim,
            },
        );
        Ok(())
    }

    /// Advances the player's chain window and pending strike by one tick; `true` while a
    /// strike is still winding up, so no other may begin. Death drops it; a reaction does what
    /// the action graph's interruption rules say (the baseline's stun cancels the wind-up).
    pub(crate) fn advance_strike(
        &mut self,
        player_id: PlayerId,
        now: u64,
    ) -> Result<bool, ZoneError> {
        let graph = self.action_graph;
        let Some(state) = self.players.get_mut(&player_id) else {
            return Ok(false);
        };
        let reaction = crate::action::basic_melee_interruption(graph, state);
        let interrupted = !state.is_alive() || reaction == crate::action::Consequence::Cancel;
        let airborne = state.landing.airborne;
        let swinging = state.swing_timer > 0;
        let melee = &mut state.melee;
        melee.window = melee.window.saturating_sub(1);
        melee.follow_up = melee.follow_up.saturating_sub(1);
        if melee.window == 0 {
            melee.chain = 0;
            melee.follow_up = 0;
        }
        if !swinging && melee.window == 0 {
            melee.last = None;
        }
        let Some(mut pending) = melee.pending else {
            return Ok(false);
        };
        if interrupted {
            melee.pending = None;
            return Ok(false);
        }
        // A suspended wind-up keeps its place, and no other strike begins meanwhile.
        if reaction == crate::action::Consequence::Suspend {
            return Ok(true);
        }
        pending.contact = pending.contact.saturating_sub(1);
        pending.grounded = if airborne {
            0
        } else {
            pending.grounded.saturating_add(1)
        };
        if !pending.lands(airborne) {
            melee.pending = Some(pending);
            // The blade meets bodies through its wind-up (#1618); a jumping strike slams on
            // touchdown instead.
            if pending.variant != StrikeVariant::Jumping {
                let victims = self.strike_sweep(player_id, &pending)?;
                self.explain_strike(player_id, &pending, &victims);
                self.strike_victims(player_id, &mut pending, &victims, now)?;
                if let Some(Some(waiting)) = self
                    .players
                    .get_mut(&player_id)
                    .map(|state| state.melee.pending.as_mut())
                {
                    waiting.struck = pending.struck;
                }
            }
            return Ok(true);
        }
        melee.pending = None;
        let mut landing_strike = None;
        if pending.variant == StrikeVariant::Jumping {
            let mut recovery =
                strike_profile(state, pending.family, StrikeVariant::Jumping).interval_ticks;
            // A timed landing strike halves its landing recovery (#928).
            if pending.timed_landing() {
                recovery =
                    (u32::from(recovery) * u32::from(LANDING_STRIKE_RECOVERY_PERCENT) / 100) as u16;
            }
            state.swing_timer = crate::aura::hasted_swing(recovery, &state.auras);
            landing_strike = pending.timed_landing().then_some(state.swing_timer);
        }
        // The struck strike names its recovery and chain window while either runs.
        if state.swing_timer > 0 || state.melee.window > 0 {
            state.melee.last = Some(pending.variant);
        }
        self.strike_contact(player_id, pending, now)?;
        if let Some(ticks) = landing_strike {
            self.notify(
                player_id,
                ZoneEvent::StrikeRewarded {
                    source: EntityRef::Player(player_id),
                    reward: StrikeReward::LandingStrike,
                    ticks,
                },
            );
        }
        Ok(false)
    }

    /// The units a non-jumping strike's blade meets this tick (#1315, #1618), in `EntityRef`
    /// order: the slash's frames it passes this tick toward the striker's facing now, against
    /// each body where it stands now, but none it already struck.
    fn strike_sweep(
        &self,
        player_id: PlayerId,
        pending: &PendingStrike,
    ) -> Result<Vec<EntityRef>, ZoneError> {
        let Some(state) = self.players.get(&player_id) else {
            return Ok(Vec::new());
        };
        let frames = sim_combat::trace::tick_frames(
            pending.contact,
            PendingStrike::countdown(pending.family, pending.variant),
        );
        self.trace_coverage(
            player_id,
            state.facing,
            (pending.family, pending.variant),
            pending.aim,
            strike_profile(state, pending.family, pending.variant),
            frames,
            &pending.struck,
        )
    }

    /// `victims` take the strike's blow, scaled by the strike and the Warden's stance, in
    /// order, each kept in its `struck` list (#1618); none past its [`STRIKE_HITS`].
    fn strike_victims(
        &mut self,
        player_id: PlayerId,
        pending: &mut PendingStrike,
        victims: &[EntityRef],
        now: u64,
    ) -> Result<(), ZoneError> {
        let Some(state) = self.players.get(&player_id) else {
            return Ok(());
        };
        let profile = strike_profile(state, pending.family, pending.variant);
        let weapon = state.melee_damage();
        let facing = state.facing;
        let damage = scaled_damage(weapon, profile.damage_percent);
        if !victims.is_empty() {
            self.explain_range(player_id, weapon, profile.damage_percent, damage);
        }
        // A sword strike carves through up to its row's cleave and throws or staggers what it
        // lands on as its row says (#1802); other families strike every body their blade meets.
        let row = sword_row(pending.family, pending.variant);
        let cap = row.map_or(STRIKE_HITS, |row| usize::from(row.cleave));
        // The blade's frames this tick, as the hit test swept them: where each blow lands is
        // announced with it (#1817).
        let trace = crate::combat::BasicTrace::new(
            pending.family,
            pending.variant,
            self.main_hand(player_id),
            profile,
        );
        let frames = sim_combat::trace::tick_frames(
            pending.contact,
            PendingStrike::countdown(pending.family, pending.variant),
        );
        let mut slammed = 0;
        for &target in victims {
            // A slam strikes every unit its area covers, up to the cap; a blade keeps count of
            // its own.
            if pending.variant == StrikeVariant::Jumping {
                if slammed >= cap {
                    break;
                }
                slammed += 1;
            } else {
                if pending.struck.iter().flatten().count() >= cap {
                    break;
                }
                let Some(slot) = pending.struck.iter_mut().find(|slot| slot.is_none()) else {
                    break;
                };
                *slot = Some(target);
            }
            let before = self.struck_health(target);
            let practice_before = self.training_hits(player_id);
            let contact = (pending.variant != StrikeVariant::Jumping)
                .then(|| {
                    self.blade_contact(
                        player_id,
                        target,
                        (&trace, facing, pending.aim),
                        frames.clone(),
                        0,
                    )
                })
                .flatten();
            self.attack_unit(player_id, target, damage, pending.stance, now)?;
            let landed = self.struck_health(target) < before
                || self.training_hits(player_id) > practice_before;
            if landed && let Some(contact) = contact {
                self.announce_contact(contact);
            }
            if let Some(row) = row
                && landed
            {
                self.cleave_reaction(player_id, target, row, facing);
            }
            // A landed sword blow banks practice against a real foe (#915).
            self.practise(
                player_id,
                pending.family,
                target,
                before,
                crate::BLOW_PRACTICE,
            );
        }
        Ok(())
    }

    /// The strike's contact: the rest of its blade's slash (or a jumping strike's slam) strikes
    /// what it meets as through the wind-up; a strike that struck a unit at any tick
    /// connects and earns its rewards, and a whiff still swings.
    fn strike_contact(
        &mut self,
        player_id: PlayerId,
        mut pending: PendingStrike,
        now: u64,
    ) -> Result<(), ZoneError> {
        let Some(state) = self.players.get(&player_id) else {
            return Ok(());
        };
        let row = FamilyMelee::of(pending.family);
        let profile = strike_profile(state, pending.family, pending.variant);
        let facing = state.facing;
        // A jumping strike lands as a slam over its radius; every other basic strike hits
        // where its weapon's trace goes (#1315), the rest of it now.
        let victims = if pending.variant == StrikeVariant::Jumping {
            self.swing_coverage(
                player_id,
                facing,
                profile.reach_units,
                profile.half_width,
                row.band,
            )?
        } else {
            self.strike_sweep(player_id, &pending)?
        };
        self.explain_strike(player_id, &pending, &victims);
        let Some(state) = self.players.get(&player_id) else {
            return Ok(());
        };
        if !victims.is_empty() || pending.struck[0].is_some() {
            // A first or second chain strike that connects opens the follow-up (#928), unless
            // a press already waits: that one continues the chain after the recovery as before.
            let chained = pending.variant.is_chain()
                && pending.variant.next_chain() > 0
                && state.melee.chain > 0;
            // A spear master's running strike that connects is a Running Thrust (#915): it
            // opens the chain at its second thrust, so the next press thrusts again instead of
            // starting over, and like a chain strike the follow-up, so a fresh press does so at
            // once; a press already waiting thrusts after the recovery.
            let thrust = crate::mastery::running_thrust(state, pending.family, pending.variant);
            let follow_up = (chained || thrust) && !state.swing_queued;
            self.update_player(player_id, |player| {
                if player.training.is_none() {
                    player.combat_timer = crate::unit::COMBAT_LINGER_TICKS;
                }
                if thrust {
                    player.melee.chain = 1;
                    player.melee.window = player.swing_timer.saturating_add(CHAIN_WINDOW_TICKS);
                }
                if follow_up {
                    player.melee.follow_up = FOLLOW_UP_WINDOW_TICKS;
                }
            });
            if follow_up {
                self.notify(
                    player_id,
                    ZoneEvent::StrikeRewarded {
                        source: EntityRef::Player(player_id),
                        reward: StrikeReward::FollowUp,
                        ticks: FOLLOW_UP_WINDOW_TICKS,
                    },
                );
            }
        }
        if victims.is_empty() && pending.struck[0].is_none() {
            let source = EntityRef::Player(player_id);
            self.notify_observers(
                &[source],
                &std::collections::BTreeSet::new(),
                ZoneEvent::AttackPerformed {
                    source,
                    target: None,
                },
            );
            // A strike that covered no unit may still strike summoned terrain (#293).
            return self.swing_at_summoned(player_id, facing);
        }
        self.strike_victims(player_id, &mut pending, &victims, now)
    }

    /// The running strike's lunge for the movement step (subunits per tick, XZ): its distance
    /// over its wind-up along the facing, and none once an attackable unit stands within
    /// [`LUNGE_STOP_UNITS`] in its arc, so the lunge closes the gap instead of running past.
    /// `None` while no lunge runs.
    pub(crate) fn lunge_velocity(
        &self,
        player_id: PlayerId,
        state: &PlayerState,
    ) -> Result<Option<[i32; 2]>, ZoneError> {
        let Some(pending) = state
            .melee
            .pending
            .filter(|pending| pending.variant == StrikeVariant::Running && pending.contact > 0)
        else {
            return Ok(None);
        };
        let row = FamilyMelee::of(pending.family);
        let arrived = !self
            .swing_coverage(
                player_id,
                state.facing,
                LUNGE_STOP_UNITS,
                row.running.half_width,
                row.band,
            )?
            .is_empty();
        if arrived {
            return Ok(Some([0, 0]));
        }
        let speed = row.lunge_units * crate::physics::SUBUNITS_PER_UNIT
            / i32::from(row.running.contact_ticks);
        let (dx, dz) = crate::trig::direction(state.facing);
        Ok(Some([
            crate::trig::checked_scale(speed, dx).unwrap_or(0),
            crate::trig::checked_scale(speed, dz).unwrap_or(0),
        ]))
    }
}
