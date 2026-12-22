//! The fresh fight in a player projection (#1945), present only where the zone plays by the fresh
//! rules ([`FIGHT_BIT`] of the sheet mask): the viewer's own fight after the sheets, then one
//! figure behind every entity's record, so a unit's fight is seen exactly where the unit is.
//!
//! The own fight ([`OWN_FIGHT_BYTES`]): flags (`u8`: 1 it looks somewhere, 2 the basic input held,
//! 4 carried), where it looks (yaw `u16`, pitch `i16`), the chain's next step (`u8`), the ticks of
//! chain window, recovery, lock and opening (`u16` each), the placed slot whose ring is held (`u8`,
//! 255 for none), the press that waits (`u8`: 0 none, 1 basic, 2 the charge's release, 3 a roll,
//! 4 plus a slot), the ticks the basic input, forward and back were held (`u16` each) and the
//! roll (kind `u8`, yaw and ticks `u16`).
//!
//! A figure: its kind (`u8`: 0 none, 1 a fighter, 2 a foe), then flags (`u8`) that say which
//! optional fields follow, and:
//!
//! - a fighter: main and off hand items (`u16` each, 0 empty), stride share (`u8`) and phase
//!   (`u16`); while in a move its name (three `u8`, as in the canonical snapshot), tick (`u16`) and
//!   lean (`i16`), and while it blends in the pose it began from (25 `i16`); then a roll's progress
//!   (`u8`), a flinch's ticks (`u8`), the ticks since death (`u16`) and a charge's ticks (`u16`),
//!   each while there is one;
//! - a foe: stride share and phase; while attacking which attack (`u8`), its tick (`u16`), the pose
//!   as above and a heavy blow's ring (three `i32`); a beast's crouch and stretch (`u8` each); a
//!   flinch's ticks and the ticks since death.

use mmorpg_core::projected_fight::{
    BlendPose, FighterFigure, Figure, FigureAct, FoeFigure, FoeFigureAct, OwnFight, OwnQueued,
};
use mmorpg_core::sim_fight::figure::CHANNELS;
use mmorpg_core::{EntityKind, FightAim, ItemId, MAX_AIM_PITCH, item_template};

use crate::ProtocolError;
use crate::canonical::{decode_roll, encode_roll};
use crate::fighters::{decode_move, encode_move, put_option, read_option};
use crate::wire::{flag_byte, read_flags, read_u8, take};

/// The sheet mask's bit that says a fight travels.
pub(crate) const FIGHT_BIT: u16 = 1 << 15;
/// The viewer's own fight.
pub(crate) const OWN_FIGHT_BYTES: usize = 1 + 4 + 1 + 4 * 2 + 1 + 1 + 3 * 2 + 5;
/// The most a figure takes without the pose its move blends out of.
pub(crate) const STEADY_FIGURE_BYTES: usize = {
    let fighter = 2 + 4 + 3 + 7 + 1 + 1 + 2 + 2;
    let foe = 2 + 3 + 3 + 12 + 2 + 1 + 2;
    if fighter > foe { fighter } else { foe }
};
/// What a fight adds to every tick: the own fight and the viewer's and its target's figures.
pub(crate) const FIGHT_TICK_BYTES: usize = OWN_FIGHT_BYTES + 2 * STEADY_FIGURE_BYTES;

const KIND_NONE: u8 = 0;
const KIND_FIGHTER: u8 = 1;
const KIND_FOE: u8 = 2;
/// A waiting slot press: this plus the slot.
const QUEUED_SLOT: u8 = 4;

fn malformed() -> ProtocolError {
    ProtocolError::new("malformed fight in a projection")
}

fn slot(slot: u8) -> Result<u8, ProtocolError> {
    if usize::from(slot) < mmorpg_core::FIGHT_SLOTS {
        Ok(slot)
    } else {
        Err(malformed())
    }
}

fn read_u16(payload: &[u8], offset: &mut usize) -> Result<u16, ProtocolError> {
    Ok(u16::from_be_bytes(take(payload, offset)?))
}

pub(crate) fn encode_own(payload: &mut Vec<u8>, own: &OwnFight) -> Result<(), ProtocolError> {
    let start = payload.len();
    payload.push(flag_byte(&[own.aim.is_some(), own.basic_held, own.carried]));
    let aim = own.aim.unwrap_or_default();
    payload.extend_from_slice(&aim.yaw.to_be_bytes());
    payload.extend_from_slice(&aim.pitch.to_be_bytes());
    payload.push(own.chain);
    for ticks in [own.chain_window, own.recovery, own.lock, own.opening] {
        payload.extend_from_slice(&ticks.to_be_bytes());
    }
    put_option(payload, own.ring)?;
    payload.push(match own.queued {
        None => 0,
        Some(OwnQueued::Basic) => 1,
        Some(OwnQueued::Release) => 2,
        Some(OwnQueued::Roll) => 3,
        Some(OwnQueued::Slot(index)) => QUEUED_SLOT + slot(index)?,
    });
    for ticks in [own.basic_held_ticks, own.run_ticks, own.back_ticks] {
        payload.extend_from_slice(&ticks.to_be_bytes());
    }
    encode_roll(payload, own.roll);
    debug_assert_eq!(payload.len() - start, OWN_FIGHT_BYTES);
    Ok(())
}

pub(crate) fn decode_own(payload: &[u8], offset: &mut usize) -> Result<OwnFight, ProtocolError> {
    let [looks, basic_held, carried] = read_flags(read_u8(payload, offset)?)?;
    let aim = FightAim {
        yaw: read_u16(payload, offset)?,
        pitch: i16::from_be_bytes(take(payload, offset)?),
    };
    if aim.pitch.unsigned_abs() > MAX_AIM_PITCH.unsigned_abs()
        || (!looks && aim != FightAim::default())
    {
        return Err(malformed());
    }
    let chain = read_u8(payload, offset)?;
    let chain_window = read_u16(payload, offset)?;
    if chain > 2 || (chain > 0 && chain_window == 0) {
        return Err(malformed());
    }
    Ok(OwnFight {
        aim: looks.then_some(aim),
        chain,
        chain_window,
        recovery: read_u16(payload, offset)?,
        lock: read_u16(payload, offset)?,
        opening: read_u16(payload, offset)?,
        ring: read_option(payload, offset)?.map(slot).transpose()?,
        queued: match read_u8(payload, offset)? {
            0 => None,
            1 => Some(OwnQueued::Basic),
            2 => Some(OwnQueued::Release),
            3 => Some(OwnQueued::Roll),
            code => Some(OwnQueued::Slot(slot(code - QUEUED_SLOT)?)),
        },
        basic_held,
        basic_held_ticks: read_u16(payload, offset)?,
        run_ticks: read_u16(payload, offset)?,
        back_ticks: read_u16(payload, offset)?,
        roll: decode_roll(payload, offset)?,
        carried,
    })
}

fn put_pose(payload: &mut Vec<u8>, pose: Option<&BlendPose>) {
    for value in pose.into_iter().flatten() {
        payload.extend_from_slice(&value.to_be_bytes());
    }
}

fn read_pose(
    payload: &[u8],
    offset: &mut usize,
    blends: bool,
) -> Result<Option<BlendPose>, ProtocolError> {
    if !blends {
        return Ok(None);
    }
    let mut pose = [0; CHANNELS];
    for value in &mut pose {
        *value = i16::from_be_bytes(take(payload, offset)?);
    }
    Ok(Some(pose))
}

/// Reads a field that travels only while `present`; a tick count never travels as 0.
fn ticks(payload: &[u8], offset: &mut usize, present: bool) -> Result<u16, ProtocolError> {
    if !present {
        return Ok(0);
    }
    match read_u16(payload, offset)? {
        0 => Err(malformed()),
        ticks => Ok(ticks),
    }
}

fn flinch(payload: &[u8], offset: &mut usize, present: bool) -> Result<u8, ProtocolError> {
    if !present {
        return Ok(0);
    }
    match read_u8(payload, offset)? {
        0 => Err(malformed()),
        ticks => Ok(ticks),
    }
}

/// `figure`, without the pose its move blends out of when `steady`.
pub(crate) fn encode_figure(figure: &Figure, steady: bool) -> Result<Vec<u8>, ProtocolError> {
    let mut payload = Vec::with_capacity(STEADY_FIGURE_BYTES);
    match figure {
        Figure::None => payload.push(KIND_NONE),
        Figure::Fighter(fighter) => encode_fighter(&mut payload, fighter, steady)?,
        Figure::Foe(foe) => encode_foe(&mut payload, foe, steady),
    }
    Ok(payload)
}

fn encode_fighter(
    payload: &mut Vec<u8>,
    figure: &FighterFigure,
    steady: bool,
) -> Result<(), ProtocolError> {
    let from = figure.act.and_then(|act| act.from).filter(|_| !steady);
    payload.push(KIND_FIGHTER);
    payload.push(flag_byte(&[
        figure.act.is_some(),
        from.is_some(),
        figure.air,
        figure.rolling.is_some(),
        figure.stunned,
        figure.flinch > 0,
        figure.fallen.is_some(),
        figure.charge > 0,
    ]));
    for item in figure.hands {
        let id = u16::try_from(item.map_or(0, ItemId::get)).map_err(|_| malformed())?;
        payload.extend_from_slice(&id.to_be_bytes());
    }
    payload.push(figure.moving);
    payload.extend_from_slice(&figure.gait.to_be_bytes());
    if let Some(act) = figure.act {
        encode_move(payload, act.mv);
        payload.extend_from_slice(&act.tick.to_be_bytes());
        payload.extend_from_slice(&act.dip.to_be_bytes());
    }
    put_pose(payload, from.as_ref());
    payload.extend(figure.rolling);
    if figure.flinch > 0 {
        payload.push(figure.flinch);
    }
    if let Some(fallen) = figure.fallen {
        payload.extend_from_slice(&fallen.to_be_bytes());
    }
    if figure.charge > 0 {
        payload.extend_from_slice(&figure.charge.to_be_bytes());
    }
    Ok(())
}

fn decode_fighter(payload: &[u8], offset: &mut usize) -> Result<FighterFigure, ProtocolError> {
    let [acts, blends, air, rolls, stunned, flinches, fell, charges] =
        read_flags(read_u8(payload, offset)?)?;
    if blends && !acts {
        return Err(malformed());
    }
    let mut hands = [None; 2];
    for hand in &mut hands {
        let id = u32::from(read_u16(payload, offset)?);
        let item = (id != 0).then(|| ItemId::new(id));
        if item.is_some_and(|item| item_template(item).is_none()) {
            return Err(ProtocolError::new("a fighter holds an unknown item"));
        }
        *hand = item;
    }
    let moving = read_u8(payload, offset)?;
    let gait = read_u16(payload, offset)?;
    let act = if acts {
        let mv = decode_move(payload, offset)?;
        let known = match mv {
            mmorpg_core::sim_fight::MoveRef::Chain(step) => step < 3,
            mmorpg_core::sim_fight::MoveRef::Slot { slot: index, .. } => slot(index).is_ok(),
            _ => true,
        };
        if !known {
            return Err(malformed());
        }
        let tick = read_u16(payload, offset)?;
        let dip = i16::from_be_bytes(take(payload, offset)?);
        Some(FigureAct {
            mv,
            tick,
            dip,
            from: read_pose(payload, offset, blends)?,
        })
    } else {
        None
    };
    Ok(FighterFigure {
        hands,
        act,
        moving,
        gait,
        air,
        rolling: rolls.then(|| read_u8(payload, offset)).transpose()?,
        stunned,
        flinch: flinch(payload, offset, flinches)?,
        fallen: fell.then(|| read_u16(payload, offset)).transpose()?,
        charge: ticks(payload, offset, charges)?,
    })
}

fn encode_foe(payload: &mut Vec<u8>, figure: &FoeFigure, steady: bool) {
    let from = figure.act.and_then(|act| act.from).filter(|_| !steady);
    let ring = figure.act.and_then(|act| act.ring);
    let beast = [figure.crouch, figure.lunge];
    payload.push(KIND_FOE);
    payload.push(flag_byte(&[
        figure.act.is_some(),
        from.is_some(),
        ring.is_some(),
        beast != [0, 0],
        figure.stunned,
        figure.flinch > 0,
        figure.fallen.is_some(),
    ]));
    payload.push(figure.moving);
    payload.extend_from_slice(&figure.gait.to_be_bytes());
    if let Some(act) = figure.act {
        payload.push(act.attack);
        payload.extend_from_slice(&act.tick.to_be_bytes());
    }
    put_pose(payload, from.as_ref());
    for axis in ring.into_iter().flatten() {
        payload.extend_from_slice(&axis.to_be_bytes());
    }
    if beast != [0, 0] {
        payload.extend_from_slice(&beast);
    }
    if figure.flinch > 0 {
        payload.push(figure.flinch);
    }
    if let Some(fallen) = figure.fallen {
        payload.extend_from_slice(&fallen.to_be_bytes());
    }
}

fn decode_foe(payload: &[u8], offset: &mut usize) -> Result<FoeFigure, ProtocolError> {
    let [acts, blends, rings, beast, stunned, flinches, fell] =
        read_flags(read_u8(payload, offset)?)?;
    if (blends || rings) && !acts {
        return Err(malformed());
    }
    let moving = read_u8(payload, offset)?;
    let gait = read_u16(payload, offset)?;
    let act = if acts {
        let attack = read_u8(payload, offset)?;
        let tick = read_u16(payload, offset)?;
        let from = read_pose(payload, offset, blends)?;
        let ring = if rings {
            let mut ring = [0; 3];
            for axis in &mut ring {
                *axis = i32::from_be_bytes(take(payload, offset)?);
            }
            Some(ring)
        } else {
            None
        };
        Some(FoeFigureAct {
            attack,
            tick,
            from,
            ring,
        })
    } else {
        None
    };
    let [crouch, lunge] = if beast {
        [read_u8(payload, offset)?, read_u8(payload, offset)?]
    } else {
        [0, 0]
    };
    if beast && [crouch, lunge] == [0, 0] {
        return Err(malformed());
    }
    Ok(FoeFigure {
        act,
        crouch,
        lunge,
        moving,
        gait,
        stunned,
        flinch: flinch(payload, offset, flinches)?,
        fallen: fell.then(|| read_u16(payload, offset)).transpose()?,
    })
}

/// The figure behind the record of a unit of `kind`.
pub(crate) fn decode_figure(
    payload: &[u8],
    offset: &mut usize,
    kind: EntityKind,
) -> Result<Figure, ProtocolError> {
    match (read_u8(payload, offset)?, kind) {
        (KIND_NONE, _) => Ok(Figure::None),
        (KIND_FIGHTER, EntityKind::Player) => Ok(Figure::Fighter(decode_fighter(payload, offset)?)),
        (KIND_FOE, EntityKind::Creature) => Ok(Figure::Foe(decode_foe(payload, offset)?)),
        _ => Err(malformed()),
    }
}

/// The figures behind the entities a projection packs, and so how many it packs.
pub(crate) struct FigurePlan {
    pub(crate) encoded: Vec<Vec<u8>>,
}

impl FigurePlan {
    /// The longest prefix of `figures` whose entity records of `record` bytes fit `room` with a
    /// figure behind each. The pose a move blends out of (the first ticks of a move) gives way
    /// when it would cost the viewer's target its record.
    pub(crate) fn new(
        figures: &[Figure],
        record: usize,
        mut room: usize,
    ) -> Result<Self, ProtocolError> {
        let mut encoded = Vec::with_capacity(figures.len());
        for (index, figure) in figures.iter().enumerate() {
            let kept = if index == 0 && figures.len() > 1 {
                record + STEADY_FIGURE_BYTES
            } else {
                0
            };
            let mut bytes = encode_figure(figure, false)?;
            if record + bytes.len() + kept > room {
                bytes = encode_figure(figure, true)?;
            }
            let Some(left) = room.checked_sub(record + bytes.len()) else {
                break;
            };
            room = left;
            encoded.push(bytes);
        }
        Ok(Self { encoded })
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use mmorpg_core::projected_fight::FightProjection;
    use mmorpg_core::sim_fight::MoveRef;
    use mmorpg_core::{Roll, ZoneSnapshot};

    use super::*;
    use crate::{decode_snapshot, encode_snapshot, pack_snapshot};

    fn pose(seed: i16) -> BlendPose {
        std::array::from_fn(|at| seed + i16::try_from(at).unwrap() * 300 - 3_000)
    }

    /// Every field of each record set to a value of its own.
    fn own() -> OwnFight {
        OwnFight {
            aim: Some(FightAim {
                yaw: 40_000,
                pitch: -1_234,
            }),
            chain: 2,
            chain_window: 17,
            recovery: 9,
            lock: 5,
            opening: 31,
            ring: Some(1),
            queued: Some(OwnQueued::Slot(2)),
            basic_held: true,
            basic_held_ticks: 12,
            run_ticks: 40,
            back_ticks: 3,
            roll: Roll::Recovering { ticks: 6 },
            carried: true,
        }
    }

    fn fighter() -> FighterFigure {
        FighterFigure {
            hands: [Some(ItemId::new(62)), Some(ItemId::new(66))],
            act: Some(FigureAct {
                mv: MoveRef::Slot {
                    slot: 3,
                    empowered: true,
                },
                tick: 2,
                dip: -640,
                from: Some(pose(5)),
            }),
            charge: 11,
            moving: 200,
            gait: 50_000,
            air: true,
            rolling: Some(128),
            stunned: true,
            flinch: 7,
            fallen: Some(90),
        }
    }

    fn foe() -> FoeFigure {
        FoeFigure {
            act: Some(FoeFigureAct {
                attack: 1,
                tick: 3,
                from: Some(pose(-9)),
                ring: Some([-120, 0, 4_500]),
            }),
            crouch: 60,
            lunge: 70,
            moving: 80,
            gait: 1_234,
            stunned: true,
            flinch: 4,
            fallen: Some(12),
        }
    }

    /// The figure a unit of `kind` may show, with everything set.
    fn figure(kind: EntityKind) -> Figure {
        match kind {
            EntityKind::Player => Figure::Fighter(fighter()),
            EntityKind::Creature => Figure::Foe(foe()),
            _ => Figure::None,
        }
    }

    /// The observation sample's units in a fresh fight.
    pub(crate) fn fight_fixture_snapshot() -> ZoneSnapshot {
        let mut view = crate::projection::tests::observation_fixture_snapshot();
        view.events.clear();
        let kinds: Vec<_> = view.entities.iter().map(|entity| entity.kind).collect();
        assert!(kinds.contains(&EntityKind::Player) && kinds.contains(&EntityKind::Creature));
        view.fight = Some(FightProjection {
            own: own(),
            figures: kinds.into_iter().map(figure).collect(),
        });
        view
    }

    #[test]
    fn a_fight_round_trips_through_the_shared_fixture() {
        mmorpg_greyhaven::install();
        let view = fight_fixture_snapshot();
        let bytes = encode_snapshot(&view).unwrap();
        let expected = crate::fixture::golden_wire_hex(
            mmorpg_core::golden::workspace_root().join("fixtures/protocol/player-fight.hex"),
            &bytes,
        );
        assert_eq!(bytes, expected);
        assert_eq!(decode_snapshot(&bytes).unwrap(), view);
        // At rest most fields stay home.
        for resting in [
            Figure::Fighter(FighterFigure::default()),
            Figure::Foe(FoeFigure::default()),
        ] {
            let kind = match resting {
                Figure::Fighter(_) => EntityKind::Player,
                _ => EntityKind::Creature,
            };
            let bytes = encode_figure(&resting, false).unwrap();
            assert!(bytes.len() <= 9);
            assert_eq!(decode_figure(&bytes, &mut 0, kind).unwrap(), resting);
            assert!(
                decode_figure(&bytes, &mut 0, EntityKind::Npc).is_err(),
                "a figure belongs to its own kind of unit"
            );
        }
        for kind in [EntityKind::Player, EntityKind::Creature] {
            let bytes = encode_figure(&figure(kind), true).unwrap();
            assert!(bytes.len() <= STEADY_FIGURE_BYTES);
        }
    }

    /// The busiest tick still carries the viewer's fight and its target's, and a crowd is cut to
    /// whole units, each with its figure.
    #[test]
    fn a_crowded_fight_keeps_the_viewer_and_its_target_within_the_budget() {
        mmorpg_greyhaven::install();
        let mut view = fight_fixture_snapshot();
        let foe = view
            .entities
            .iter()
            .find(|entity| entity.kind == EntityKind::Creature)
            .unwrap()
            .clone();
        view.entities.truncate(1);
        view.entities.extend((0..40).map(|index| {
            let mut other = foe.clone();
            other.id = 500 + index;
            other
        }));
        view.viewer.target = Some(view.entities[1].entity());
        view.events = vec![
            mmorpg_core::ZoneEvent::DamageTaken {
                source: view.entities[1].entity(),
                target: view.entities[0].entity(),
                amount: 9,
                critical: false,
            };
            mmorpg_core::MAX_EVENTS_PER_PLAYER
        ];
        let line = mmorpg_core::ChatLine {
            speaker: u32::MAX,
            message: mmorpg_core::ChatMessage::Yell(
                mmorpg_core::ChatText::new(&"€".repeat(26)).unwrap(),
            ),
        };
        view.fight.as_mut().unwrap().figures =
            view.entities.iter().map(|unit| figure(unit.kind)).collect();
        for chat in [Vec::new(), vec![line; mmorpg_core::MAX_CHAT_PER_TICK]] {
            view.chat = chat;
            let packed = pack_snapshot(&view).unwrap();
            assert!(packed.payload.len() <= crate::MAX_PLAYER_PROJECTION_BYTES);
            assert!((2..40).contains(&packed.packed_entities));
            let seen = decode_snapshot(&packed.payload).unwrap();
            let fight = seen.fight.unwrap();
            assert_eq!(fight.own, own());
            assert_eq!(fight.figures.len(), seen.entities.len());
            assert!(matches!(
                fight.figures[..2],
                [Figure::Fighter(_), Figure::Foe(_)]
            ));
        }
    }
}
