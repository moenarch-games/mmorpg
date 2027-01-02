//! The fighters that close a canonical snapshot (#1904): every player whose state under the fresh
//! fighting rules is not at rest, whole, so a replay continues mid-move exactly, and the tokens
//! their shots in flight carry.
//!
//! A count (`u16`, at most one per player), then per fighter in player order:
//!
//! - its player ID (`u32`), the heading its keys walk from (a flag and a yaw `u16`) and its aim (a flag, yaw
//!   `u16` and pitch `i16`; #2098); the weapon it holds is its equipped items' and is not written
//!   (#1908);
//! - flags (`u8`: 1 alive, 2 the basic input held, 4 in the air, 8 stunned), the chain's next
//!   step (`u8`), the ticks of chain window, recovery, lock, opening and charge (`u16` each), the
//!   placed slot whose ring is held (`u8`, 255 for none), the ticks the basic input, forward and
//!   back were held (`u16` each), the stride's phase (`f32`), the flinch's ticks (`u8`), the
//!   ticks since death (`u16`), the stride's share (`f32`) and a roll's progress (a flag and an
//!   `f32`);
//! - the next token (`u32`) and the eight uses whose shots may still fly: ID (`u32`), bar left
//!   (`u16`) and flags (`u8`: 1 opens, 2 opened);
//! - the press that waits (`u8`: 0 none, 1 basic, 2 the charge's release, 3 a slot, 4 a roll),
//!   and for a slot its index (`u8`) and its ground (a flag, the point as three `f32` and
//!   whether it is allowed);
//! - the move in progress (a flag), then its name (kind, index and whether it is the stronger
//!   version, `u8` each), its tick (`u16`), its lean (`f32`), its token (`u32`, 0 for none), its
//!   ground (a flag and three `f32`), the units it struck (a count `u8` and eight `u64`) and the
//!   pose it began from (a flag and the channels as `f32`).
//!
//! Then the shots: a count (`u16`) and per projectile with a token, in ID order, its ID and its
//! token (`u32` each).

use mmorpg_core::sim_fight::fighter::{Act, Body, Ledger, MAX_CLEAVE, Queued, TOKENS};
use mmorpg_core::sim_fight::figure::CHANNELS;
use mmorpg_core::sim_fight::{Fighter, Ground, MoveRef, Token};
use mmorpg_core::{CanonicalPlayerSnapshot, FightAim, FightState, MAX_PLAYERS_PER_ZONE};

use crate::ProtocolError;
use crate::upgrade::Layout;
use crate::wire::{decode_u16_count, encode_u16_count, read_bool, read_u8, take};

/// No slot.
const NONE: u8 = u8::MAX;
const ALIVE: u8 = 1;
const BASIC_HELD: u8 = 2;
const IN_THE_AIR: u8 = 4;
const STUNNED: u8 = 8;
const OPENS: u8 = 1;
const OPENED: u8 = 2;
const QUEUED_NONE: u8 = 0;
const QUEUED_BASIC: u8 = 1;
const QUEUED_RELEASE: u8 = 2;
const QUEUED_SLOT: u8 = 3;
const QUEUED_ROLL: u8 = 4;
const MOVE_CHAIN: u8 = 0;
const MOVE_RUNNING: u8 = 1;
const MOVE_BACKING: u8 = 2;
const MOVE_AIRBORNE: u8 = 3;
const MOVE_CHARGED: u8 = 4;
const MOVE_SLOT: u8 = 5;

fn malformed() -> ProtocolError {
    ProtocolError::new("malformed fighter")
}

fn put_f32s(payload: &mut Vec<u8>, values: &[f32]) {
    for value in values {
        payload.extend_from_slice(&value.to_be_bytes());
    }
}

fn read_f32(payload: &[u8], offset: &mut usize) -> Result<f32, ProtocolError> {
    let value = f32::from_be_bytes(take(payload, offset)?);
    if value.is_finite() {
        Ok(value)
    } else {
        Err(malformed())
    }
}

fn read_f32s<const N: usize>(
    payload: &[u8],
    offset: &mut usize,
) -> Result<[f32; N], ProtocolError> {
    let mut values = [0.0; N];
    for value in &mut values {
        *value = read_f32(payload, offset)?;
    }
    Ok(values)
}

fn put_option(payload: &mut Vec<u8>, slot: Option<u8>) -> Result<(), ProtocolError> {
    match slot {
        Some(NONE) => Err(malformed()),
        Some(slot) => {
            payload.push(slot);
            Ok(())
        }
        None => {
            payload.push(NONE);
            Ok(())
        }
    }
}

fn read_option(payload: &[u8], offset: &mut usize) -> Result<Option<u8>, ProtocolError> {
    Ok(Some(read_u8(payload, offset)?).filter(|&slot| slot != NONE))
}

fn encode_move(payload: &mut Vec<u8>, named: MoveRef) {
    payload.extend_from_slice(&match named {
        MoveRef::Chain(step) => [MOVE_CHAIN, step, 0],
        MoveRef::Running => [MOVE_RUNNING, 0, 0],
        MoveRef::Backing => [MOVE_BACKING, 0, 0],
        MoveRef::Airborne => [MOVE_AIRBORNE, 0, 0],
        MoveRef::Charged(tier) => [MOVE_CHARGED, tier, 0],
        MoveRef::Slot { slot, empowered } => [MOVE_SLOT, slot, u8::from(empowered)],
    });
}

fn decode_move(payload: &[u8], offset: &mut usize) -> Result<MoveRef, ProtocolError> {
    let kind = read_u8(payload, offset)?;
    let index = read_u8(payload, offset)?;
    let empowered = read_bool(payload, offset)?;
    match (kind, index, empowered) {
        (MOVE_CHAIN, step, false) => Ok(MoveRef::Chain(step)),
        (MOVE_RUNNING, 0, false) => Ok(MoveRef::Running),
        (MOVE_BACKING, 0, false) => Ok(MoveRef::Backing),
        (MOVE_AIRBORNE, 0, false) => Ok(MoveRef::Airborne),
        (MOVE_CHARGED, tier, false) => Ok(MoveRef::Charged(tier)),
        (MOVE_SLOT, slot, empowered) => Ok(MoveRef::Slot { slot, empowered }),
        _ => Err(malformed()),
    }
}

fn encode_fighter(payload: &mut Vec<u8>, fight: &FightState) -> Result<(), ProtocolError> {
    let fighter = &fight.fighter;
    payload.push(u8::from(fight.heading.is_some()));
    payload.extend_from_slice(&fight.heading.unwrap_or_default().to_be_bytes());
    let aim = fight.aim.unwrap_or_default();
    payload.push(u8::from(fight.aim.is_some()));
    payload.extend_from_slice(&aim.yaw.to_be_bytes());
    payload.extend_from_slice(&aim.pitch.to_be_bytes());
    let flag = |on: bool, bit: u8| if on { bit } else { 0 };
    payload.push(
        flag(fighter.alive, ALIVE)
            | flag(fighter.basic_held, BASIC_HELD)
            | flag(fighter.body.air, IN_THE_AIR)
            | flag(fighter.body.stunned, STUNNED),
    );
    payload.push(fighter.chain);
    for ticks in [
        fighter.chain_window,
        fighter.recovery,
        fighter.lock,
        fighter.opening,
        fighter.charge,
    ] {
        payload.extend_from_slice(&ticks.to_be_bytes());
    }
    put_option(payload, fighter.ring)?;
    for ticks in [
        fighter.basic_held_ticks,
        fighter.run_ticks,
        fighter.back_ticks,
    ] {
        payload.extend_from_slice(&ticks.to_be_bytes());
    }
    put_f32s(payload, &[fighter.gait]);
    payload.push(fighter.flinch);
    payload.extend_from_slice(&fighter.fallen.to_be_bytes());
    put_f32s(payload, &[fighter.body.moving]);
    payload.push(u8::from(fighter.body.rolling.is_some()));
    put_f32s(payload, &[fighter.body.rolling.unwrap_or(0.0)]);
    payload.extend_from_slice(&fighter.next_token.to_be_bytes());
    for ledger in fighter.tokens {
        payload.extend_from_slice(&ledger.id.to_be_bytes());
        payload.extend_from_slice(&ledger.left.to_be_bytes());
        payload.push(flag(ledger.opens, OPENS) | flag(ledger.opened, OPENED));
    }
    match fighter.queued {
        None => payload.push(QUEUED_NONE),
        Some(Queued::Basic) => payload.push(QUEUED_BASIC),
        Some(Queued::Release) => payload.push(QUEUED_RELEASE),
        Some(Queued::Roll) => payload.push(QUEUED_ROLL),
        Some(Queued::Slot { slot, ground }) => {
            payload.extend_from_slice(&[QUEUED_SLOT, slot, u8::from(ground.is_some())]);
            let ground = ground.unwrap_or(Ground {
                point: [0.0; 3],
                ok: false,
            });
            put_f32s(payload, &ground.point);
            payload.push(u8::from(ground.ok));
        }
    }
    let Some(act) = &fighter.act else {
        payload.push(0);
        return Ok(());
    };
    payload.push(1);
    encode_move(payload, act.mv);
    payload.extend_from_slice(&act.tick.to_be_bytes());
    put_f32s(payload, &[act.dip]);
    payload.extend_from_slice(&act.token.map_or(0, |token| token.0).to_be_bytes());
    payload.push(u8::from(act.ground.is_some()));
    put_f32s(payload, &act.ground.unwrap_or([0.0; 3]));
    payload.push(act.struck_count);
    for unit in act.struck {
        payload.extend_from_slice(&unit.to_be_bytes());
    }
    payload.push(u8::from(act.from_pose.is_some()));
    put_f32s(payload, &act.from_pose.unwrap_or([0.0; CHANNELS]));
    Ok(())
}

/// One fighter, as `layout` wrote it. Before #2098 one look stood for the heading and the aim; the
/// release before #1908 wrote the fight weapon in hand after it, which is read past: a fighter
/// holds what its equipped items say.
fn decode_fighter(
    payload: &[u8],
    offset: &mut usize,
    layout: Layout,
) -> Result<FightState, ProtocolError> {
    let one_look = layout >= Layout::PreFightAim;
    let mut heading = None;
    if !one_look {
        let walks = read_bool(payload, offset)?;
        let yaw = u16::from_be_bytes(take(payload, offset)?);
        if !walks && yaw != 0 {
            return Err(malformed());
        }
        heading = walks.then_some(yaw);
    }
    let looks = read_bool(payload, offset)?;
    let aim = FightAim {
        yaw: u16::from_be_bytes(take(payload, offset)?),
        pitch: i16::from_be_bytes(take(payload, offset)?),
    };
    if !looks && aim != FightAim::default() {
        return Err(malformed());
    }
    let mut aim = looks.then_some(aim);
    if layout == Layout::PreEquippedWeapon {
        read_option(payload, offset)?;
    }
    let flags = read_u8(payload, offset)?;
    if flags & !(ALIVE | BASIC_HELD | IN_THE_AIR | STUNNED) != 0 {
        return Err(malformed());
    }
    let chain = read_u8(payload, offset)?;
    let mut ticks = [0_u16; 5];
    for value in &mut ticks {
        *value = u16::from_be_bytes(take(payload, offset)?);
    }
    let [chain_window, recovery, lock, opening, charge] = ticks;
    let ring = read_option(payload, offset)?;
    let mut held = [0_u16; 3];
    for value in &mut held {
        *value = u16::from_be_bytes(take(payload, offset)?);
    }
    let [basic_held_ticks, run_ticks, back_ticks] = held;
    let gait = read_f32(payload, offset)?;
    let flinch = read_u8(payload, offset)?;
    let fallen = u16::from_be_bytes(take(payload, offset)?);
    let moving = read_f32(payload, offset)?;
    let rolls = read_bool(payload, offset)?;
    // The field is always written, so it is always read.
    let rolling = rolls.then_some(read_f32(payload, offset)?);
    let next_token = u32::from_be_bytes(take(payload, offset)?);
    let mut tokens = [Ledger::default(); TOKENS];
    for ledger in &mut tokens {
        let id = u32::from_be_bytes(take(payload, offset)?);
        let left = u16::from_be_bytes(take(payload, offset)?);
        let flags = read_u8(payload, offset)?;
        if flags & !(OPENS | OPENED) != 0 {
            return Err(malformed());
        }
        *ledger = Ledger {
            id,
            left,
            opens: flags & OPENS != 0,
            opened: flags & OPENED != 0,
        };
    }
    let queued = match read_u8(payload, offset)? {
        QUEUED_NONE => None,
        QUEUED_BASIC => Some(Queued::Basic),
        QUEUED_RELEASE => Some(Queued::Release),
        QUEUED_ROLL => Some(Queued::Roll),
        QUEUED_SLOT => {
            let slot = read_u8(payload, offset)?;
            let placed = read_bool(payload, offset)?;
            let point = read_f32s(payload, offset)?;
            let ok = read_bool(payload, offset)?;
            Some(Queued::Slot {
                slot,
                ground: placed.then_some(Ground { point, ok }),
            })
        }
        _ => return Err(malformed()),
    };
    let act = if read_bool(payload, offset)? {
        let mv = decode_move(payload, offset)?;
        let tick = u16::from_be_bytes(take(payload, offset)?);
        let dip = read_f32(payload, offset)?;
        let token = u32::from_be_bytes(take(payload, offset)?);
        let placed = read_bool(payload, offset)?;
        let ground = placed.then_some(read_f32s(payload, offset)?);
        let struck_count = read_u8(payload, offset)?;
        let mut struck = [0_u64; MAX_CLEAVE];
        for unit in &mut struck {
            *unit = u64::from_be_bytes(take(payload, offset)?);
        }
        let posed = read_bool(payload, offset)?;
        let from_pose = posed.then_some(read_f32s::<CHANNELS>(payload, offset)?);
        Some(Act {
            mv,
            tick,
            from_pose,
            dip,
            token: (token != 0).then_some(Token(token)),
            ground,
            struck,
            struck_count,
        })
    } else {
        None
    };
    let fighter = Fighter {
        alive: flags & ALIVE != 0,
        act,
        chain,
        chain_window,
        recovery,
        lock,
        opening,
        charge,
        ring,
        queued,
        basic_held: flags & BASIC_HELD != 0,
        basic_held_ticks,
        run_ticks,
        back_ticks,
        gait,
        flinch,
        fallen,
        body: Body {
            air: flags & IN_THE_AIR != 0,
            moving,
            rolling,
            stunned: flags & STUNNED != 0,
        },
        tokens,
        next_token,
    };
    if one_look {
        heading = aim.map(|look| look.yaw);
        aim = aim.filter(|_| fighter.aiming());
    }
    Ok(FightState {
        fighter,
        heading,
        aim,
    })
}

/// The fighters not at rest, then the tokens of the shots in flight (see the module).
pub(crate) fn encode_fights(
    payload: &mut Vec<u8>,
    players: &[CanonicalPlayerSnapshot],
    projectiles: &[mmorpg_core::Projectile],
) -> Result<(), ProtocolError> {
    let fights: Vec<_> = players
        .iter()
        .filter(|player| !player.combat.fight.is_quiet())
        .collect();
    payload.extend_from_slice(
        &encode_u16_count(fights.len(), MAX_PLAYERS_PER_ZONE, "too many fighters")?.to_be_bytes(),
    );
    for player in fights {
        payload.extend_from_slice(&player.player_id.to_be_bytes());
        encode_fighter(payload, &player.combat.fight)?;
    }
    let shots: Vec<_> = projectiles
        .iter()
        .filter(|projectile| projectile.token != 0)
        .collect();
    payload.extend_from_slice(
        &encode_u16_count(
            shots.len(),
            mmorpg_core::MAX_PROJECTILES,
            "too many fighters' shots",
        )?
        .to_be_bytes(),
    );
    for shot in shots {
        payload.extend_from_slice(&shot.id.to_be_bytes());
        payload.extend_from_slice(&shot.token.to_be_bytes());
    }
    Ok(())
}

/// The fighters [`encode_fights`] wrote, onto their players, and their shots' tokens onto the
/// projectiles, as `layout` wrote them. A fighter of the release before #1908 that was not at rest
/// only for the fight weapon it had taken in hand stays at rest.
pub(crate) fn decode_fights(
    payload: &[u8],
    offset: &mut usize,
    players: &mut [CanonicalPlayerSnapshot],
    projectiles: &mut [mmorpg_core::Projectile],
    layout: Layout,
) -> Result<(), ProtocolError> {
    let count = decode_u16_count(payload, offset, MAX_PLAYERS_PER_ZONE, "too many fighters")?;
    for _ in 0..count {
        let player_id = u32::from_be_bytes(take(payload, offset)?);
        let fight = decode_fighter(payload, offset, layout)?;
        let player = players
            .iter_mut()
            .find(|player| player.player_id == player_id)
            .ok_or_else(|| ProtocolError::new("a fight names no player"))?;
        if !player.combat.fight.is_quiet()
            || (fight.is_quiet() && layout != Layout::PreEquippedWeapon)
            || !fight.is_valid()
        {
            return Err(malformed());
        }
        player.combat.fight = fight;
    }
    let shots = decode_u16_count(
        payload,
        offset,
        mmorpg_core::MAX_PROJECTILES,
        "too many fighters' shots",
    )?;
    for _ in 0..shots {
        let id = u32::from_be_bytes(take(payload, offset)?);
        let token = u32::from_be_bytes(take(payload, offset)?);
        let projectile = projectiles
            .iter_mut()
            .find(|projectile| projectile.id == id)
            .ok_or_else(|| ProtocolError::new("a fighter's token names no shot"))?;
        if token == 0 || projectile.token != 0 {
            return Err(ProtocolError::new("malformed fighter's shot"));
        }
        projectile.token = token;
    }
    Ok(())
}

/// The pacing the release before #1904 closed its snapshot with (#1896): a count (`u16`), then
/// per fighter its player ID (`u32`), five tick counts (`u16` each) and its chain step (`u8`).
/// No fighter plays by those first rules any more: each is read and stands at rest.
pub(crate) fn skip_fight_pacing(
    payload: &[u8],
    offset: &mut usize,
    players: &[CanonicalPlayerSnapshot],
) -> Result<(), ProtocolError> {
    let count = decode_u16_count(payload, offset, MAX_PLAYERS_PER_ZONE, "too many fighters")?;
    for _ in 0..count {
        let player_id = u32::from_be_bytes(take(payload, offset)?);
        let _pacing: [u8; 11] = take(payload, offset)?;
        if !players.iter().any(|player| player.player_id == player_id) {
            return Err(ProtocolError::new("a fight names no player"));
        }
    }
    Ok(())
}

/// Most foes one snapshot holds: one per creature.
const MAX_FOES: usize = u16::MAX as usize;
const FOE_ALIVE: u8 = 1;
const FOE_STUNNED: u8 = 2;
const FOE_BRACED: u8 = 4;

/// The creatures fighting as foes not at rest (#1916), closing the snapshot after the fighters:
/// a count (`u16`), then per creature in ID order its ID (`u32`); flags (`u8`: 1 alive, 2
/// stunned, 4 braced since #2145); its crouch, stretch, stride phase and stride share (`f32`
/// each); its flinch's ticks (`u8`) and the ticks since death (`u16`); and the attack in progress
/// (a flag), then which of its foe's attacks (`u8`), its tick (`u16`), the pose it began from (a
/// flag and the channels as `f32`), the unit it struck (a flag and the host's code, `u64`) and
/// where its ring lies (a flag and three `f32`).
pub(crate) fn encode_foes(
    payload: &mut Vec<u8>,
    foes: &[(mmorpg_core::CreatureId, mmorpg_core::FoeState)],
) -> Result<(), ProtocolError> {
    payload
        .extend_from_slice(&encode_u16_count(foes.len(), MAX_FOES, "too many foes")?.to_be_bytes());
    for (id, state) in foes {
        let foe = &state.foe;
        payload.extend_from_slice(&id.get().to_be_bytes());
        payload.push(
            if foe.alive { FOE_ALIVE } else { 0 }
                | if foe.stunned { FOE_STUNNED } else { 0 }
                | if foe.braced { FOE_BRACED } else { 0 },
        );
        put_f32s(payload, &[foe.crouch, foe.lunge, foe.gait, foe.moving]);
        payload.push(foe.flinch);
        payload.extend_from_slice(&foe.fallen.to_be_bytes());
        let Some(act) = &foe.act else {
            payload.push(0);
            continue;
        };
        payload.push(1);
        payload.push(act.attack);
        payload.extend_from_slice(&act.tick.to_be_bytes());
        match &act.from_pose {
            Some(pose) => {
                payload.push(1);
                put_f32s(payload, pose);
            }
            None => payload.push(0),
        }
        match act.struck {
            Some(unit) => {
                payload.push(1);
                payload.extend_from_slice(&unit.to_be_bytes());
            }
            None => payload.push(0),
        }
        match &act.ring {
            Some(ring) => {
                payload.push(1);
                put_f32s(payload, ring);
            }
            None => payload.push(0),
        }
    }
    Ok(())
}

/// The foes [`encode_foes`] wrote, each naming one of `creatures`, in ID order.
pub(crate) fn decode_foes(
    payload: &[u8],
    offset: &mut usize,
    creatures: &[mmorpg_core::CanonicalCreatureSnapshot],
) -> Result<Vec<(mmorpg_core::CreatureId, mmorpg_core::FoeState)>, ProtocolError> {
    let count = decode_u16_count(payload, offset, MAX_FOES, "too many foes")?;
    let mut foes: Vec<(mmorpg_core::CreatureId, mmorpg_core::FoeState)> = Vec::new();
    for _ in 0..count {
        let id = mmorpg_core::CreatureId::new(u32::from_be_bytes(take(payload, offset)?));
        let flags = read_u8(payload, offset)?;
        if flags & !(FOE_ALIVE | FOE_STUNNED | FOE_BRACED) != 0 {
            return Err(ProtocolError::new("malformed foe"));
        }
        let [crouch, lunge, gait, moving] = read_f32s::<4>(payload, offset)?;
        let flinch = read_u8(payload, offset)?;
        let fallen = u16::from_be_bytes(take(payload, offset)?);
        let act = if read_bool(payload, offset)? {
            let attack = read_u8(payload, offset)?;
            let tick = u16::from_be_bytes(take(payload, offset)?);
            let from_pose = if read_bool(payload, offset)? {
                Some(read_f32s::<CHANNELS>(payload, offset)?)
            } else {
                None
            };
            let struck = if read_bool(payload, offset)? {
                Some(u64::from_be_bytes(take(payload, offset)?))
            } else {
                None
            };
            let ring = if read_bool(payload, offset)? {
                Some(read_f32s::<3>(payload, offset)?)
            } else {
                None
            };
            Some(mmorpg_core::sim_fight::foe::FoeAct {
                attack,
                tick,
                from_pose,
                struck,
                ring,
            })
        } else {
            None
        };
        let state = mmorpg_core::FoeState {
            foe: mmorpg_core::sim_fight::Foe {
                alive: flags & FOE_ALIVE != 0,
                act,
                crouch,
                lunge,
                gait,
                moving,
                flinch,
                stunned: flags & FOE_STUNNED != 0,
                braced: flags & FOE_BRACED != 0,
                fallen,
            },
        };
        let ordered = foes.last().is_none_or(|(last, _)| *last < id);
        let named = creatures.iter().any(|creature| creature.creature_id == id);
        if !ordered || !named || state.is_quiet() || !state.is_valid() {
            return Err(ProtocolError::new("malformed foe"));
        }
        foes.push((id, state));
    }
    Ok(foes)
}
