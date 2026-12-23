#![forbid(unsafe_code)]

//! Wire encoding of zone commands and snapshots (docs/PROTOCOL.md), identified
//! by [`PROTOCOL_ID`].
//!
//! Snapshots come in two scopes: canonical (trusted replay and recovery) and
//! player-visible (one player's projection within a single-datagram byte
//! budget). All multibyte fields are big-endian and every decoder is strict.

pub mod account;
mod canonical;
mod character;
mod chat;
mod codec;
mod command;
mod depths;
mod fighters;
mod fights;
#[doc(hidden)]
pub mod fixture;
mod inventory;
mod layout;
mod loot;
pub mod party;
mod projection;
mod quest;
mod raid;
mod records;
mod redirect;
mod rewards;
mod sheet;
mod training;
mod transfer;
mod upgrade;
mod wire;

pub use canonical::{decode_canonical_snapshot, encode_canonical_snapshot};
pub use character::{
    CHARACTER_RECORD_WIRE_VERSION, decode_appearance_bytes, decode_character_record,
    encode_appearance_bytes, encode_character_record,
};
pub use command::{
    CommandEnvelope, decode_command, decode_command_envelope, decode_observed_command,
    encode_command, encode_observed_command,
};
pub use depths::{
    decode_boss_outcome, decode_depths_run_start, encode_boss_outcome, encode_depths_run_start,
};
pub use projection::{
    COMPLETE_SNAPSHOT_BYTES, DEBRIS_RECORD_BYTES, ENTITY_RECORD_BYTES, EVENT_RECORD_BYTES,
    MAX_WIRE_ENTITIES, PLAYER_SNAPSHOT_FIXED_BYTES, PackedSnapshot, SnapshotDecoder,
    decode_complete_snapshot, decode_snapshot, encode_complete_snapshot, encode_snapshot,
    pack_projection_cached, pack_snapshot, pack_snapshot_acknowledged, pack_snapshot_cached,
};
pub use redirect::{
    MAX_REDIRECT_ROUTE_BYTES, RedirectNotice, decode_redirect_notice, encode_redirect_notice,
    is_redirect_notice,
};
pub use rewards::{MAX_REWARD_RECEIPT_BYTES, decode_reward_receipt, encode_reward_receipt};
pub use sheet::{
    SHEET_REVISIONS_BYTES, SheetEncodingCache, SheetRevisions, encode_acknowledged_command,
};
pub use transfer::{
    CHARACTER_TRANSFER_WIRE_VERSION, decode_character_transfer, encode_character_transfer,
};
pub use upgrade::{
    CanonicalHeader, PREVIOUS_LAYOUTS, PreviousLayout, canonical_header,
    decode_upgradable_canonical_snapshot, reads_canonical_layout,
};
pub use wire::{decode_error_code as error_code_from_wire, error_code as error_code_to_wire};

use std::error::Error;
use std::fmt;

/// Identity of the host <-> client wire format: commands, player projections, presentation
/// observations and canonical snapshots (and so checkpoints and saved browser worlds).
///
/// A 24-bit hash, not a counter, derived at compile time from the layout description
/// `fixtures/protocol/layout.txt` and the byte fixtures (#1066, `src/layout.rs`). A layout change
/// rewrites some of their lines and the build derives a new ID, with no manual step. The browser
/// reads it through `mmorpg-wasm` (#541). Decoders accept only this exact value
/// (docs/adr/0006-merge-safe-format-identities.md). Snapshots lead with its three bytes and
/// commands with its low byte.
pub const PROTOCOL_ID: u32 = layout::PROTOCOL_ID;

/// Smallest WebTransport datagram payload measured over the pinned stack:
/// QUIC's 1,200-byte initial MTU before path MTU discovery, observed as 1,161
/// bytes by both peers (`mmorpg-client` `connected_world` tests). This remains
/// the current projection-policy budget even though the transport can fragment
/// larger session frames.
pub const MEASURED_MIN_DATAGRAM_BYTES: usize = 1_161;
/// `game-server` session frame header in front of every snapshot payload.
pub const SESSION_SNAPSHOT_HEADER_BYTES: usize = 20;
/// Headroom for transport overhead the measurement does not cover.
pub const DATAGRAM_SAFETY_MARGIN_BYTES: usize = 64;
/// Largest player projection payload under the current MMO relevance policy.
/// Transport fragmentation permits future sections to grow beyond this budget
/// once the projection policy and both decoders change together.
pub const MAX_PLAYER_PROJECTION_BYTES: usize =
    MEASURED_MIN_DATAGRAM_BYTES - SESSION_SNAPSHOT_HEADER_BYTES - DATAGRAM_SAFETY_MARGIN_BYTES;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProtocolError {
    message: String,
}

impl ProtocolError {
    #[must_use]
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl fmt::Display for ProtocolError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl Error for ProtocolError {}
