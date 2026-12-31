//! How creatures' chases go (#1882), in canonical snapshots.

use mmorpg_core::{CreatureId, GivenUp, MAX_CREATURE_SPAWNS, MAX_GIVEN_UP, Pursuit};

use crate::ProtocolError;
use crate::wire::{
    decode_entity_ref, decode_u8_count, decode_u16_count, encode_entity_ref, encode_u8_count,
    encode_u16_count, take,
};

const TOO_MANY: &str = "too many pursuits";
const TOO_MANY_SPOTS: &str = "a creature gave up on too many spots";

/// The creatures' pursuits that are not at rest: a count (`u16`), then per creature in ID order
/// its ID (`u32`), the unit it chases (an entity reference, none allowed), the ticks it stalled
/// (`u16`) and the spots it gave up on: a count (`u8`), then per spot its centre (`3 × i32`) and
/// the tick until which it holds (`u64`).
pub(crate) fn encode_pursuits(
    payload: &mut Vec<u8>,
    pursuits: &[(CreatureId, Pursuit)],
) -> Result<(), ProtocolError> {
    let count = encode_u16_count(pursuits.len(), MAX_CREATURE_SPAWNS, TOO_MANY)?;
    payload.extend_from_slice(&count.to_be_bytes());
    for (id, pursuit) in pursuits {
        payload.extend_from_slice(&id.get().to_be_bytes());
        encode_entity_ref(payload, pursuit.target);
        payload.extend_from_slice(&pursuit.stalled.to_be_bytes());
        payload.push(encode_u8_count(
            pursuit.given_up.len(),
            MAX_GIVEN_UP,
            TOO_MANY_SPOTS,
        )?);
        for spot in &pursuit.given_up {
            for axis in spot.at {
                payload.extend_from_slice(&axis.to_be_bytes());
            }
            payload.extend_from_slice(&spot.until.to_be_bytes());
        }
    }
    Ok(())
}

/// The pursuits [`encode_pursuits`] wrote; the zone checks them against its creatures.
pub(crate) fn decode_pursuits(
    payload: &[u8],
    offset: &mut usize,
) -> Result<Vec<(CreatureId, Pursuit)>, ProtocolError> {
    let count = decode_u16_count(payload, offset, MAX_CREATURE_SPAWNS, TOO_MANY)?;
    let mut pursuits = Vec::new();
    for _ in 0..count {
        let id = CreatureId::new(u32::from_be_bytes(take(payload, offset)?));
        let target = decode_entity_ref(payload, offset)?;
        let stalled = u16::from_be_bytes(take(payload, offset)?);
        let spots = decode_u8_count(payload, offset, MAX_GIVEN_UP, TOO_MANY_SPOTS)?;
        let mut given_up = Vec::with_capacity(spots);
        for _ in 0..spots {
            let mut at = [0; 3];
            for axis in &mut at {
                *axis = i32::from_be_bytes(take(payload, offset)?);
            }
            given_up.push(GivenUp {
                at,
                until: u64::from_be_bytes(take(payload, offset)?),
            });
        }
        pursuits.push((
            id,
            Pursuit {
                target,
                stalled,
                given_up,
            },
        ));
    }
    Ok(pursuits)
}
