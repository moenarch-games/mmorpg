//! How much of its box each player's collision capsule leaves out (#1951), in canonical snapshots.

use mmorpg_core::{CanonicalPlayerSnapshot, MAX_PLAYERS_PER_ZONE, physics::Trim};

use crate::ProtocolError;
use crate::wire::{decode_u16_count, encode_u16_count, take};

const TOO_MANY: &str = "too many trims";

/// The players whose capsule is trimmed: a count (`u16`), then per player in ID order the ID
/// (`u32`) and what its capsule leaves out below, above and all round, in units (`3 × u16`). A
/// whole capsule is not written.
pub(crate) fn encode_trims(
    payload: &mut Vec<u8>,
    players: &[CanonicalPlayerSnapshot],
) -> Result<(), ProtocolError> {
    let trimmed = || players.iter().filter(|player| player.trim != Trim::NONE);
    let count = encode_u16_count(trimmed().count(), MAX_PLAYERS_PER_ZONE, TOO_MANY)?;
    payload.extend_from_slice(&count.to_be_bytes());
    for player in trimmed() {
        payload.extend_from_slice(&player.player_id.to_be_bytes());
        for part in [player.trim.bottom, player.trim.top, player.trim.side] {
            payload.extend_from_slice(&part.to_be_bytes());
        }
    }
    Ok(())
}

/// The trims [`encode_trims`] wrote, onto their players. Whether a trim leaves a capsule is the
/// core's check.
pub(crate) fn decode_trims(
    payload: &[u8],
    offset: &mut usize,
    players: &mut [CanonicalPlayerSnapshot],
) -> Result<(), ProtocolError> {
    let count = decode_u16_count(payload, offset, MAX_PLAYERS_PER_ZONE, TOO_MANY)?;
    for _ in 0..count {
        let player_id = u32::from_be_bytes(take(payload, offset)?);
        let mut part = || Ok(u16::from_be_bytes(take(payload, offset)?));
        let trim = Trim {
            bottom: part()?,
            top: part()?,
            side: part()?,
        };
        let player = players
            .iter_mut()
            .find(|player| player.player_id == player_id)
            .ok_or_else(|| ProtocolError::new("a trim names no player"))?;
        if player.trim != Trim::NONE || trim == Trim::NONE {
            return Err(ProtocolError::new(
                "a player's trim is written twice or whole",
            ));
        }
        player.trim = trim;
    }
    Ok(())
}
