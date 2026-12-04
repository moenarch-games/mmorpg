//! A stopped world's checkpoint image converted to this release (#1357, ADR 0015). The
//! persistence upgrade step (`MMORPG_PERSISTENCE_MODE=upgrade`) loads, verifies, publishes and
//! commits the image; this is the conversion alone, storage-free.

use crate::ZoneGameServerAdapter;
use game_server::{MatchRuntime, RecoveryImage, ReplayRecord};
use mmorpg_core::{CarryReport, ZoneContent, ZoneSimulation};
use std::sync::Arc;

/// What a checkpoint's reference says its object holds.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CheckpointIdentity {
    pub protocol_id: u32,
    pub content_revision: u64,
    pub tick: u64,
}

/// A stopped world's boundary image, written by any release this one upgrades from
/// ([`mmorpg_protocol::PREVIOUS_LAYOUTS`]), as this release's image of the same world at the
/// same tick for `content`. Unchanged content carries over whole; changed content through
/// [`ZoneSimulation::carried_from`], whose report comes back. The world must hold no
/// sessions or characters.
pub fn convert_boundary(
    image: RecoveryImage,
    identity: CheckpointIdentity,
    content: &Arc<ZoneContent>,
) -> Result<(RecoveryImage, Option<CarryReport>), String> {
    if !image.sessions.sessions.is_empty() {
        return Err(format!(
            "its checkpoint still holds {} sessions; let every player leave (or their \
             reconnect grace run out) before stopping the world to upgrade",
            image.sessions.sessions.len()
        ));
    }
    let [ReplayRecord::Baseline { baseline }] = image.replay.records() else {
        return Err("its checkpoint is not a boundary baseline".to_owned());
    };
    // An envelope that binds no character holds only the durable outbox of facts already
    // committed (#1449); the world converts from its canonical snapshot.
    let Some(payload) = ZoneGameServerAdapter::unbound_canonical(&baseline.snapshot.payload) else {
        return Err(
            "its checkpoint still binds characters; let every player leave before stopping \
             the world to upgrade"
                .to_owned(),
        );
    };
    let header = mmorpg_protocol::canonical_header(payload).map_err(|cause| cause.to_string())?;
    if header.protocol_id != identity.protocol_id
        || header.content_revision != identity.content_revision
        || header.tick != identity.tick
    {
        return Err("its checkpoint object differs from its reference".to_owned());
    }
    let previous = mmorpg_protocol::decode_upgradable_canonical_snapshot(payload)
        .map_err(|cause| cause.to_string())?;
    let (zone, carried) = if previous.content_revision == content.revision() {
        (
            ZoneSimulation::from_snapshot(previous, Arc::clone(content))
                .map_err(|cause| cause.to_string())?,
            None,
        )
    } else {
        let (zone, report) = ZoneSimulation::carried_from(&previous, Arc::clone(content))
            .map_err(|cause| format!("the world does not carry onto this content: {cause}"))?;
        (zone, Some(report))
    };
    let mut adapter = ZoneGameServerAdapter::with_content(header.zone_id, Arc::clone(content))
        .map_err(|cause| cause.to_string())?;
    *adapter.zone_mut() = zone;
    let mut converted = MatchRuntime::new_with_replay_capture(adapter, image.reconnect_grace_ticks)
        .checkpoint_replay()
        .map_err(|cause| cause.to_string())?;
    if converted.current_tick != image.current_tick {
        return Err("the converted world moved off its boundary tick".to_owned());
    }
    // Player identities continue: world state may still name earlier sessions' players.
    converted.sessions.next_player_id = image.sessions.next_player_id;
    converted.encode().map_err(|cause| cause.to_string())?;
    Ok((converted, carried))
}
