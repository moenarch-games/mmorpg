//! Account character control (#1354, ADR 0017): the reliable-control requests an
//! account host answers, inside game-server's opaque `GSCT` control payload.
//!
//! These are extensions of the character-control family (first byte `1`), like the
//! owner claim `[1, 3, …]` (ADR 0011). They change no zone command, projection,
//! observation or canonical layout, so they are not part of the protocol ID's layout
//! description; an older client meets the account host's capability answer and stops.
//!
//! | Request | Payload | Answer |
//! | --- | --- | --- |
//! | capability | `[1, 0]` | [`ACCOUNT_SERVICE`] on an account host |
//! | authenticate | `[1, 5]` + ID token (ASCII) | `[1, 5]` + roster |
//! | create | `[1, 6, appearance]` | `[1, 6]` + new character ID |
//! | claim | `[1, 1, appearance]` + character ID | `[1, 1]` |
//!
//! A roster is a count byte, then per character its appearance code, its committed
//! level (0 before its first commit) and its ID as a length-prefixed ASCII string.

use mmorpg_core::{CharacterId, ClassChoice, MAX_CHARACTER_ID_BYTES};

use crate::ProtocolError;
use crate::wire::{decode_u8_count, encode_u8_count, read_u8};

/// An account host's answer to the character capability request `[1, 0]`.
pub const ACCOUNT_SERVICE: [u8; 2] = [1, 5];
/// Second byte of the authenticate request and its answer.
pub const AUTHENTICATE: u8 = 5;
/// Second byte of the create request and its answer.
pub const CREATE: u8 = 6;
/// The largest ID token a request carries: game-server's 4 KiB control payload, less room.
pub const MAX_ID_TOKEN_BYTES: usize = 4000;
/// The most characters a roster answer lists.
pub const MAX_ROSTER_CHARACTERS: usize = 16;

/// One character of an account's roster as the host reports it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RosterEntry {
    pub character_id: CharacterId,
    pub class: ClassChoice,
    /// The committed level; `None` before the character's first commit.
    pub level: Option<u8>,
}

/// `[1, 5]` and the compact JWS ID token.
pub fn encode_authenticate(id_token: &str) -> Result<Vec<u8>, ProtocolError> {
    if id_token.is_empty() || id_token.len() > MAX_ID_TOKEN_BYTES || !id_token.is_ascii() {
        return Err(ProtocolError::new("invalid ID token"));
    }
    let mut payload = vec![1, AUTHENTICATE];
    payload.extend_from_slice(id_token.as_bytes());
    Ok(payload)
}

/// The ID token of an authenticate request's body (after `[1, 5]`).
pub fn decode_authenticate(body: &[u8]) -> Result<&str, ProtocolError> {
    if body.is_empty() || body.len() > MAX_ID_TOKEN_BYTES || !body.is_ascii() {
        return Err(ProtocolError::new("invalid ID token"));
    }
    std::str::from_utf8(body).map_err(|_| ProtocolError::new("invalid ID token"))
}

/// The authenticate answer: `[1, 5]` and the roster.
pub fn encode_roster(roster: &[RosterEntry]) -> Result<Vec<u8>, ProtocolError> {
    let mut payload = vec![1, AUTHENTICATE];
    payload.push(encode_u8_count(
        roster.len(),
        MAX_ROSTER_CHARACTERS,
        "roster is too long",
    )?);
    for entry in roster {
        payload.push(appearance_byte(entry.class)?);
        payload.push(entry.level.unwrap_or(0));
        encode_id(&mut payload, &entry.character_id)?;
    }
    Ok(payload)
}

pub fn decode_roster(payload: &[u8]) -> Result<Vec<RosterEntry>, ProtocolError> {
    let body = payload
        .strip_prefix(&[1, AUTHENTICATE])
        .ok_or_else(|| ProtocolError::new("not a roster answer"))?;
    let mut offset = 0;
    let count = decode_u8_count(
        body,
        &mut offset,
        MAX_ROSTER_CHARACTERS,
        "roster is too long",
    )?;
    let mut roster = Vec::with_capacity(count);
    for _ in 0..count {
        let class = class_from_byte(read_u8(body, &mut offset)?)?;
        let level = Some(read_u8(body, &mut offset)?).filter(|level| *level > 0);
        let character_id = decode_id(body, &mut offset)?;
        roster.push(RosterEntry {
            character_id,
            class,
            level,
        });
    }
    if offset != body.len() {
        return Err(ProtocolError::new("trailing roster bytes"));
    }
    Ok(roster)
}

/// `[1, 6, appearance]`: a new character of this class for the authenticated account.
pub fn encode_create(class: ClassChoice) -> Result<Vec<u8>, ProtocolError> {
    Ok(vec![1, CREATE, appearance_byte(class)?])
}

/// The class of a create request's body (after `[1, 6]`).
pub fn decode_create(body: &[u8]) -> Result<ClassChoice, ProtocolError> {
    match body {
        [appearance] => class_from_byte(*appearance),
        _ => Err(ProtocolError::new("invalid create request")),
    }
}

/// The create answer: `[1, 6]` and the server-assigned character ID.
#[must_use]
pub fn encode_created(id: &CharacterId) -> Vec<u8> {
    let mut payload = vec![1, CREATE];
    payload.extend_from_slice(id.as_str().as_bytes());
    payload
}

pub fn decode_created(payload: &[u8]) -> Result<CharacterId, ProtocolError> {
    let body = payload
        .strip_prefix(&[1, CREATE])
        .ok_or_else(|| ProtocolError::new("not a create answer"))?;
    let id = std::str::from_utf8(body).map_err(|_| ProtocolError::new("invalid character ID"))?;
    CharacterId::new(id).map_err(|_| ProtocolError::new("invalid character ID"))
}

fn appearance_byte(class: ClassChoice) -> Result<u8, ProtocolError> {
    u8::try_from(class.appearance()).map_err(|_| ProtocolError::new("invalid character class"))
}

fn class_from_byte(byte: u8) -> Result<ClassChoice, ProtocolError> {
    ClassChoice::from_appearance(u32::from(byte))
        .ok_or_else(|| ProtocolError::new("invalid character class"))
}

fn encode_id(payload: &mut Vec<u8>, id: &CharacterId) -> Result<(), ProtocolError> {
    payload.push(encode_u8_count(
        id.as_str().len(),
        MAX_CHARACTER_ID_BYTES,
        "character ID is too long",
    )?);
    payload.extend_from_slice(id.as_str().as_bytes());
    Ok(())
}

fn decode_id(payload: &[u8], offset: &mut usize) -> Result<CharacterId, ProtocolError> {
    let length = decode_u8_count(
        payload,
        offset,
        MAX_CHARACTER_ID_BYTES,
        "character ID is too long",
    )?;
    let end = offset
        .checked_add(length)
        .filter(|end| *end <= payload.len())
        .ok_or_else(|| ProtocolError::new("truncated character ID"))?;
    let id = std::str::from_utf8(&payload[*offset..end])
        .map_err(|_| ProtocolError::new("invalid character ID"))?;
    *offset = end;
    CharacterId::new(id).map_err(|_| ProtocolError::new("invalid character ID"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use mmorpg_core::{PlayerClass, Sex};

    #[test]
    fn account_requests_round_trip_and_reject_malformed_bytes() {
        let ranger = ClassChoice {
            class: PlayerClass::Ranger,
            sex: Sex::Male,
        };
        let roster = vec![
            RosterEntry {
                character_id: CharacterId::new("acct-1").unwrap(),
                class: ranger,
                level: Some(4),
            },
            RosterEntry {
                character_id: CharacterId::new("acct-2").unwrap(),
                class: ranger,
                level: None,
            },
        ];
        assert_eq!(
            decode_roster(&encode_roster(&roster).unwrap()).unwrap(),
            roster
        );
        let create = encode_create(ranger).unwrap();
        assert_eq!(decode_create(&create[2..]).unwrap(), ranger);
        let id = CharacterId::new("acct-3").unwrap();
        assert_eq!(decode_created(&encode_created(&id)).unwrap(), id);
        assert_eq!(&encode_authenticate("a.b.c").unwrap()[2..], b"a.b.c");
        assert_eq!(decode_authenticate(b"a.b.c").unwrap(), "a.b.c");

        assert!(encode_authenticate("").is_err());
        assert!(decode_authenticate(&vec![b'a'; MAX_ID_TOKEN_BYTES + 1]).is_err());
        let mut trailing = encode_roster(&roster).unwrap();
        trailing.push(0);
        assert!(decode_roster(&trailing).is_err());
        assert!(decode_create(&[0]).is_err());
        assert!(decode_created(&[1, CREATE, b'-']).is_err());
    }
}
