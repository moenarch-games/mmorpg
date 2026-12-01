//! Upgrading a stopped persistent world to this release (#1357, ADR 0015).
//!
//! A zone's checkpoint is written under the release's derived protocol ID and content
//! revision, and its journal replays only under the release that wrote it. A release with
//! other identities therefore refuses to serve the world until this step, run while no host
//! serves it, converts the checkpoint the journal ends at:
//!
//! 1. The zone's last writer is retired and its journal ends at its checkpoint: the producing
//!    release stopped gracefully (`greyhavenctl stop`), which folds the journal into a final
//!    checkpoint. A crashed world first runs its producing release once more and stops it.
//! 2. The checkpoint's canonical snapshot is decoded in its layout
//!    ([`mmorpg_protocol::PREVIOUS_LAYOUTS`]); content of another revision carries onto this
//!    release's ([`mmorpg_core::ZoneSimulation::carried_from`]). The world must hold no
//!    sessions or characters: their progress is in their durable records.
//! 3. The converted world is checked by the shared restore path, published as an immutable,
//!    content-addressed checkpoint and committed as the stream's next timeline under the
//!    same world UUID, so committed grants keep their identities, exactly as a world reset
//!    commits its baseline: fenced by the retired writer, in one transaction.
//!
//! Every step is safe to repeat. A crash before the commit leaves the old timeline (the next
//! attempt uploads the same object again); after it, the stream is current and a repeated run
//! reports nothing to do. Characters, grants and the zone directory are untouched; rolling
//! back means restoring the backup taken before the upgrade.

use super::backend::GlobalBackend;
use super::checkpoints::{CheckpointObjects, VerifiedWorldReset};
use super::postgres::StreamFence;
use mmorpg_core::{CarryReport, ZoneContent, ZoneId};
use std::{fmt, sync::Arc};

/// What one zone's upgrade did.
#[derive(Debug)]
pub(crate) enum Outcome {
    /// The checkpoint already has this release's identities.
    Current,
    Upgraded {
        from_protocol: u32,
        from_content: u64,
        tick: u64,
        timeline: u64,
        /// `None` when the content was unchanged and the world carried over whole.
        carried: Option<CarryReport>,
    },
}

impl fmt::Display for Outcome {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Current => f.write_str("already at this release's protocol and content"),
            Self::Upgraded {
                from_protocol,
                from_content,
                tick,
                timeline,
                carried,
            } => {
                write!(
                    f,
                    "upgraded from protocol {from_protocol:06x}, content {from_content:016x} at \
                     tick {tick}: timeline {timeline} starts at protocol {:06x}",
                    mmorpg_protocol::PROTOCOL_ID
                )?;
                match carried {
                    None => f.write_str("; the content is unchanged, the world carried over whole"),
                    Some(report) => write!(
                        f,
                        "; content changed: {} creatures stand again as their next life, {} new, \
                         {} retired; ore veins {}; structures {}",
                        report.creatures_carried,
                        report.creatures_added,
                        report.creatures_retired,
                        if report.veins_carried {
                            "kept"
                        } else {
                            "full again"
                        },
                        report.structures_reset.as_deref().map_or_else(
                            || "kept".to_owned(),
                            |why| format!("as authored ({why})")
                        )
                    ),
                }
            }
        }
    }
}

/// A converted checkpoint uploaded for `previous`'s next timeline, not yet committed.
pub(crate) struct Prepared {
    previous: StreamFence,
    verified: VerifiedWorldReset,
    outcome: Outcome,
}

/// Steps 1 and 2 and the upload of step 3 (see the module documentation).
pub(crate) fn prepare(
    backend: &mut GlobalBackend,
    objects: &CheckpointObjects,
    runtime: &tokio::runtime::Runtime,
    zone: ZoneId,
    content: &Arc<ZoneContent>,
) -> Result<Option<Prepared>, String> {
    let previous = backend.retired_fence(zone, None).map_err(|cause| {
        format!(
            "zone {}: {cause}. Stop its host gracefully first (`greyhavenctl stop`); after a \
             crash, retire it (`greyhavenctl retire --confirm-stopped`), start the release that \
             wrote the world and stop it gracefully, so its journal ends at a checkpoint",
            zone.get()
        )
    })?;
    let (reference, last_position) = backend
        .stream_checkpoint(&previous)
        .map_err(|cause| format!("zone {}: {cause}", zone.get()))?;
    if reference.protocol_id == mmorpg_protocol::PROTOCOL_ID
        && reference.content_revision == content.revision()
    {
        return Ok(None);
    }
    if last_position != reference.position {
        return Err(format!(
            "zone {}'s journal holds {} batches after its checkpoint, which only the release \
             that wrote them (protocol {:06x}, content {:016x}) can replay: start that release \
             and stop it gracefully, then upgrade",
            zone.get(),
            last_position.saturating_sub(reference.position),
            reference.protocol_id,
            reference.content_revision
        ));
    }
    let image = runtime
        .block_on(objects.load_any(&previous, &reference))
        .map_err(|cause| format!("zone {}: {cause}", zone.get()))?;
    let identity = crate::world_upgrade::CheckpointIdentity {
        protocol_id: reference.protocol_id,
        content_revision: reference.content_revision,
        tick: reference.tick,
    };
    let (converted, carried) = crate::world_upgrade::convert_boundary(image, identity, content)
        .map_err(|cause| format!("zone {}: {cause}", zone.get()))?;
    let prepared = objects
        .prepare_world_reset(&previous, Arc::clone(content), &converted)
        .map_err(|cause| {
            format!(
                "zone {}: the converted world is refused: {cause}",
                zone.get()
            )
        })?;
    let verified = runtime
        .block_on(objects.upload_world_reset(&prepared))
        .map_err(|cause| format!("zone {}: {cause}", zone.get()))?;
    let outcome = Outcome::Upgraded {
        from_protocol: reference.protocol_id,
        from_content: reference.content_revision,
        tick: reference.tick,
        timeline: previous.timeline + 1,
        carried,
    };
    Ok(Some(Prepared {
        previous,
        verified,
        outcome,
    }))
}

/// Step 3's commit: the converted checkpoint becomes the stream's next timeline.
pub(crate) fn commit(backend: &mut GlobalBackend, prepared: Prepared) -> Result<Outcome, String> {
    backend
        .reset_retired(&prepared.previous, &prepared.verified)
        .map_err(|cause| {
            format!(
                "zone {}: committing the upgraded checkpoint failed: {cause}",
                prepared.previous.lease.zone_id.get()
            )
        })?;
    Ok(prepared.outcome)
}

/// Upgrades one stopped zone (the whole step; see the module documentation).
pub(crate) fn upgrade_zone(
    backend: &mut GlobalBackend,
    objects: &CheckpointObjects,
    runtime: &tokio::runtime::Runtime,
    zone: ZoneId,
    content: &Arc<ZoneContent>,
) -> Result<Outcome, String> {
    match prepare(backend, objects, runtime, zone, content)? {
        None => Ok(Outcome::Current),
        Some(prepared) => commit(backend, prepared),
    }
}
