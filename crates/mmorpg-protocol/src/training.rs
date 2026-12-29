//! The trainee's bounded journal and the ordinary clocks held during practice.
use crate::{
    ProtocolError,
    wire::{decode_u8_count, decode_u16_count, encode_u8_count, encode_u16_count, read_u8, take},
};
use mmorpg_core::training::{
    Attack, DUMMY_COUNT, Journal, LOG_LIMIT, Outcome, ResourceClock, Session, TrainingStrike,
    TrainingView, WINDOW,
};

pub(crate) const VIEW_HEADER: usize = 30;
pub(crate) const ATTACK_BYTES: usize = 16;

pub(crate) fn encode_view(
    out: &mut Vec<u8>,
    view: &TrainingView,
    room: usize,
) -> Result<(), ProtocolError> {
    let strike = view.strike.filter(|_| room >= VIEW_HEADER + 16);
    out.push(u8::from(strike.is_some()));
    if let Some(s) = strike {
        out.extend([s.family, s.variant]);
        out.extend(s.item.to_be_bytes());
        out.extend(s.pitch.to_be_bytes());
        for v in [s.reach, s.half_width, s.stretch, s.thickness] {
            out.extend(v.to_be_bytes());
        }
    }
    let count = view
        .log
        .len()
        .min(room.saturating_sub(VIEW_HEADER + usize::from(strike.is_some()) * 16) / ATTACK_BYTES);
    out.extend(view.started.to_be_bytes());
    out.extend(view.total.to_be_bytes());
    out.extend(view.hits.to_be_bytes());
    out.extend(view.crits.to_be_bytes());
    out.extend(view.rolling.to_be_bytes());
    out.push(encode_u8_count(
        count,
        LOG_LIMIT,
        "too many practice attacks",
    )?);
    for a in &view.log[view.log.len() - count..] {
        out.extend(a.tick.to_be_bytes());
        out.extend(a.ability.to_be_bytes());
        out.extend(a.damage.to_be_bytes());
        out.push(a.dummy);
        out.push(match a.outcome {
            Outcome::Hit => 0,
            Outcome::Critical => 1,
            Outcome::Miss => 2,
            Outcome::Block => 3,
        });
    }
    Ok(())
}

pub(crate) fn decode_view(data: &[u8], at: &mut usize) -> Result<TrainingView, ProtocolError> {
    let strike = if crate::wire::read_bool(data, at)? {
        let family = read_u8(data, at)?;
        let variant = read_u8(data, at)?;
        if mmorpg_core::WeaponFamily::from_code(family).is_none()
            || mmorpg_core::StrikeVariant::from_code(variant).is_none()
        {
            return Err(ProtocolError::new("unknown training strike"));
        }
        Some(TrainingStrike {
            family,
            variant,
            item: u32::from_be_bytes(take(data, at)?),
            pitch: i16::from_be_bytes(take(data, at)?),
            reach: u16::from_be_bytes(take(data, at)?),
            half_width: u16::from_be_bytes(take(data, at)?),
            stretch: u16::from_be_bytes(take(data, at)?),
            thickness: u16::from_be_bytes(take(data, at)?),
        })
    } else {
        None
    };
    let started = u64::from_be_bytes(take(data, at)?);
    let total = u64::from_be_bytes(take(data, at)?);
    let hits = u32::from_be_bytes(take(data, at)?);
    let crits = u32::from_be_bytes(take(data, at)?);
    let rolling = u32::from_be_bytes(take(data, at)?);
    let count = decode_u8_count(data, at, LOG_LIMIT, "too many practice attacks")?;
    let mut log = Vec::with_capacity(count);
    for _ in 0..count {
        let tick = u64::from_be_bytes(take(data, at)?);
        let ability = u32::from_be_bytes(take(data, at)?);
        let damage = u16::from_be_bytes(take(data, at)?);
        let dummy = read_u8(data, at)?;
        let outcome = match read_u8(data, at)? {
            0 => Outcome::Hit,
            1 => Outcome::Critical,
            2 => Outcome::Miss,
            3 => Outcome::Block,
            _ => return Err(ProtocolError::new("unknown training outcome")),
        };
        if usize::from(dummy) >= DUMMY_COUNT {
            return Err(ProtocolError::new("unknown training target"));
        }
        log.push(Attack {
            tick,
            ability,
            damage,
            dummy,
            outcome,
        });
    }
    Ok(TrainingView {
        strike,
        started,
        total,
        hits,
        crits,
        rolling,
        log,
    })
}

pub(crate) fn encode_session(out: &mut Vec<u8>, s: &Session) -> Result<(), ProtocolError> {
    for v in [
        s.resource.value,
        s.resource.ticks,
        s.resource.delay,
        s.global_cooldown,
        s.global_cooldown_total,
        s.swing_timer,
    ] {
        out.extend(v.to_be_bytes());
    }
    out.push(encode_u8_count(
        s.cooldowns.len(),
        mmorpg_core::MAX_COOLDOWNS,
        "invalid practice reserve",
    )?);
    for c in &s.cooldowns {
        out.extend(c.ability.get().to_be_bytes());
        out.extend(c.remaining.to_be_bytes());
    }
    encode_view(out, &s.journal.view, usize::MAX)?;
    out.extend(
        encode_u16_count(
            s.journal.samples.len(),
            WINDOW as usize,
            "invalid practice samples",
        )?
        .to_be_bytes(),
    );
    for (tick, damage) in &s.journal.samples {
        out.extend(tick.to_be_bytes());
        out.extend(damage.to_be_bytes());
    }
    Ok(())
}

pub(crate) fn decode_session(data: &[u8], at: &mut usize) -> Result<Session, ProtocolError> {
    let mut word = || take(data, at).map(u16::from_be_bytes);
    let resource = ResourceClock {
        value: word()?,
        ticks: word()?,
        delay: word()?,
    };
    let global_cooldown = word()?;
    let global_cooldown_total = word()?;
    let swing_timer = word()?;
    let n = decode_u8_count(
        data,
        at,
        mmorpg_core::MAX_COOLDOWNS,
        "invalid practice reserve",
    )?;
    let mut cooldowns = Vec::with_capacity(n);
    for _ in 0..n {
        cooldowns.push(mmorpg_core::Cooldown {
            ability: mmorpg_core::AbilityId::new(u32::from_be_bytes(take(data, at)?)),
            remaining: u16::from_be_bytes(take(data, at)?),
        });
    }
    let view = decode_view(data, at)?;
    let n = decode_u16_count(data, at, WINDOW as usize, "invalid practice samples")?;
    let mut samples = std::collections::VecDeque::with_capacity(n);
    for _ in 0..n {
        samples.push_back((
            u64::from_be_bytes(take(data, at)?),
            u32::from_be_bytes(take(data, at)?),
        ));
    }
    Ok(Session {
        resource,
        global_cooldown,
        global_cooldown_total,
        swing_timer,
        cooldowns,
        journal: Journal { view, samples },
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    pub(crate) fn session() -> Session {
        Session {
            resource: ResourceClock {
                value: 4,
                ..Default::default()
            },
            global_cooldown: 12,
            global_cooldown_total: 90,
            swing_timer: 11,
            cooldowns: vec![mmorpg_core::Cooldown {
                ability: mmorpg_core::ability::ids::FROST_NOVA,
                remaining: 11,
            }],
            journal: Journal {
                samples: [(84, 23)].into(),
                view: TrainingView {
                    started: 80,
                    total: 23,
                    rolling: 23,
                    hits: 1,
                    crits: 1,
                    strike: None,
                    log: vec![Attack {
                        tick: 84,
                        ability: 1,
                        dummy: 1,
                        damage: 23,
                        outcome: Outcome::Critical,
                    }],
                },
            },
        }
    }

    pub(crate) fn projection() -> mmorpg_core::ZoneSnapshot {
        let mut projection = crate::projection::tests::fixture_snapshot();
        let mut view = session().journal.view;
        view.strike = Some(TrainingStrike {
            family: mmorpg_core::WeaponFamily::Sword.code(),
            variant: mmorpg_core::StrikeVariant::First.code(),
            item: 1,
            pitch: -400,
            reach: 162,
            half_width: 8900,
            stretch: 1000,
            thickness: 1000,
        });
        projection.viewer.training = Some(view);
        projection
    }

    #[test]
    fn yard_projection_and_checkpoint_round_trip() {
        mmorpg_greyhaven::install();
        let original = projection();
        let bytes = crate::encode_snapshot(&original).unwrap();
        assert_eq!(
            crate::decode_snapshot(&bytes).unwrap().viewer.training,
            original.viewer.training
        );
        let mut state = crate::canonical::tests::snapshot();
        state.players[0].combat.training = Some(Box::new(session()));
        let bytes = crate::encode_canonical_snapshot(&state).unwrap();
        assert_eq!(crate::decode_canonical_snapshot(&bytes).unwrap(), state);
    }
}
