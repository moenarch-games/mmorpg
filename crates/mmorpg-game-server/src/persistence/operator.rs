//! The durable host's answers to its operator (#1358, ADR 0016): status, inspection,
//! the audited release of a stuck character and the audited drain. Every mutation is
//! recorded first, by the zone's own journal writer under its grant, and acts only
//! through the game's existing paths: a release ends the character's session at the
//! zone's next tick (the runtime's expired-admission removal, journalled like any
//! other), a drain is the host's graceful stop. No SQL touches gameplay state.
use super::{
    backend::{BackendConfig, GlobalBackend},
    hosted::{HostedPersistence, OperatorQuery},
    postgres::{AuditEntry, AuditRecorded},
};
use crate::ZoneGameServerAdapter;
use crate::operations::{Authorization, OperatorAnswer, OperatorRequest, ReleaseQueue, ZoneOps};
use game_server::{LiveMatchHost, MatchId};
use mmorpg_control_plane::LocalZonePermit;
use mmorpg_core::{CharacterId, ZoneId};
use std::{
    sync::{
        Arc,
        atomic::{AtomicU8, Ordering},
    },
    time::Duration,
};
use tokio::sync::mpsc;

/// How long a release waits for the zone to commit the character's departure.
const RELEASE_WAIT: Duration = Duration::from_secs(10);

/// The host's lifecycle as operators see it; liveness and readiness derive from it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub(crate) enum Phase {
    Starting = 0,
    Serving = 1,
    Draining = 2,
}

impl Phase {
    fn name(value: u8) -> &'static str {
        match value {
            0 => "starting",
            1 => "serving",
            _ => "draining",
        }
    }
}

/// One zone this host writes, with what the operator reads and acts through.
pub(crate) struct OperatorZone {
    pub match_id: MatchId,
    pub zone: ZoneId,
    pub ops: Arc<ZoneOps>,
    pub permit: Arc<LocalZonePermit>,
    pub releases: Arc<ReleaseQueue>,
    pub store: Arc<HostedPersistence>,
}

pub(crate) struct OperatorContext {
    pub host: LiveMatchHost<ZoneGameServerAdapter>,
    pub host_id: String,
    pub startup: &'static str,
    pub phase: Arc<AtomicU8>,
    pub zones: Vec<OperatorZone>,
    pub transfers: Option<Box<dyn Fn() -> serde_json::Value + Send + Sync>>,
    pub backend: BackendConfig,
    pub drain: mpsc::Sender<()>,
    pub diagnostics: Option<Arc<crate::diagnostics::incident::Diagnostics>>,
}

fn refused(cause: impl std::fmt::Display) -> String {
    cause.to_string()
}

impl OperatorContext {
    pub(crate) async fn handle(self: Arc<Self>, request: OperatorRequest) -> OperatorAnswer {
        match request {
            OperatorRequest::Status => Ok(self.status().await),
            OperatorRequest::Zone { zone } => self.zone(ZoneId::new(zone)).await,
            OperatorRequest::Character { character } => {
                let id = CharacterId::new(character).map_err(refused)?;
                self.character(id).await
            }
            OperatorRequest::Audit { limit } => self
                .first()?
                .store
                .operator_query(OperatorQuery::Audit(limit))
                .await
                .map_err(refused),
            OperatorRequest::Ledger => {
                let mut zones = Vec::new();
                for zone in &self.zones {
                    let mut ledger = zone
                        .store
                        .operator_query(OperatorQuery::Ledger)
                        .await
                        .map_err(refused)?;
                    ledger["zone"] = zone.zone.get().into();
                    zones.push(ledger);
                }
                Ok(serde_json::json!({ "zones": zones }))
            }
            OperatorRequest::Release {
                character,
                zone,
                epoch,
                authorization,
            } => {
                let id = CharacterId::new(character).map_err(refused)?;
                self.release(id, ZoneId::new(zone), epoch, authorization)
                    .await
            }
            OperatorRequest::Drain { authorization } => self.drain(authorization).await,
            OperatorRequest::Mark { label } => {
                let Some(diagnostics) = &self.diagnostics else {
                    return Err(
                        "diagnostics are off: start the host with MMORPG_DIAGNOSTICS_DIR".into(),
                    );
                };
                let label = label
                    .map(|label| crate::diagnostics::incident::label(&label))
                    .transpose()?;
                Ok(diagnostics.mark(label).await)
            }
        }
    }

    fn first(&self) -> Result<&OperatorZone, String> {
        self.zones
            .first()
            .ok_or_else(|| "this host writes no zone".to_owned())
    }

    fn zone_entry(&self, zone: ZoneId) -> Option<&OperatorZone> {
        self.zones.iter().find(|entry| entry.zone == zone)
    }

    /// Liveness (ticks commit), readiness (serving with current grants and storage) and
    /// every zone's storage, permit and players. Nothing per character.
    pub(crate) async fn status(&self) -> serde_json::Value {
        let phase = self.phase.load(Ordering::Acquire);
        let statuses = self.host.statuses().await;
        let mut zones = Vec::new();
        let mut degraded = Vec::new();
        let (mut live, mut ready) = (
            true,
            phase == Phase::Serving as u8 && self.host.is_serving(),
        );
        for entry in &self.zones {
            let status = statuses.iter().find(|status| status.id == entry.match_id);
            let current_tick = status.map_or(0, |status| status.current_tick);
            let permit_current = entry.permit.ensure_current(entry.zone).is_ok();
            live &= entry.ops.is_live();
            ready &= permit_current && !entry.ops.is_fenced();
            if let Some(problem) = entry.ops.degraded() {
                degraded.push(problem);
            }
            if !permit_current {
                degraded.push(format!(
                    "zone {} epoch {}: this host's grant lapsed or was revoked",
                    entry.zone.get(),
                    entry.ops.epoch()
                ));
            }
            zones.push(serde_json::json!({
                "zone": entry.zone.get(),
                "epoch": entry.ops.epoch(),
                "tick": current_tick,
                "players": {
                    "active": status.map_or(0, |status| status.active_players),
                    "sessions": status.map_or(0, |status| status.occupied_player_slots),
                    "capacity": status.map_or(0, |status| status.max_players),
                },
                "permit": {
                    "current": permit_current,
                    "remainingMs": entry.permit.remaining().map(|left| u64::try_from(left.as_millis()).unwrap_or(u64::MAX)),
                },
                "storage": entry.ops.report(current_tick),
            }));
        }
        serde_json::json!({
            "host": self.host_id,
            "phase": Phase::name(phase),
            "startup": self.startup,
            "live": live,
            "ready": ready,
            "degraded": degraded,
            "zones": zones,
            "transfers": self.transfers.as_ref().map(|report| report()),
            "diagnostics": self.diagnostics.as_ref().map(|diagnostics| diagnostics.status()),
        })
    }

    /// One zone: this host's view when it writes it, and the directory's grant and
    /// journal stream either way (a peer's zone, for a transfer that waits on it).
    async fn zone(&self, zone: ZoneId) -> OperatorAnswer {
        let config = self.backend.clone();
        let directory = tokio::task::spawn_blocking(move || {
            GlobalBackend::connect(config)?.operator_zone(zone)
        })
        .await
        .map_err(refused)?
        .map_err(refused)?;
        let local = match self.zone_entry(zone) {
            Some(_) => self.status().await["zones"].as_array().and_then(|zones| {
                zones
                    .iter()
                    .find(|entry| entry["zone"] == zone.get())
                    .cloned()
            }),
            None => None,
        };
        Ok(serde_json::json!({"zone": zone.get(), "thisHost": local, "directory": directory}))
    }

    async fn character(&self, id: CharacterId) -> OperatorAnswer {
        let first = self.first()?;
        let committed = first
            .store
            .operator_query(OperatorQuery::Character(id.clone()))
            .await
            .map_err(refused)?;
        let mut bound = serde_json::Value::Null;
        for entry in &self.zones {
            let binding = entry
                .store
                .operator_query(OperatorQuery::Binding(id.clone()))
                .await
                .map_err(refused)?;
            if !binding.is_null() {
                bound = serde_json::json!({"zone": entry.zone.get(), "epoch": entry.ops.epoch(), "binding": binding});
                break;
            }
        }
        Ok(serde_json::json!({"committed": committed, "boundHere": bound}))
    }

    /// Records `action` on `target` under `zone`'s writer fence; `Ok(Some(outcome))` when
    /// this operation already finished, so the repeat does nothing.
    async fn record(
        zone: &OperatorZone,
        action: &str,
        target: String,
        authorization: &Authorization,
    ) -> Result<Option<String>, String> {
        authorization.validate()?;
        let entry = AuditEntry {
            operation: authorization.operation.clone(),
            actor: authorization.actor.clone(),
            action: action.to_owned(),
            target,
            reason: authorization.reason.trim().to_owned(),
        };
        match zone.store.record_operation(entry).await {
            Ok(AuditRecorded::New | AuditRecorded::Repeat { outcome: None }) => Ok(None),
            Ok(AuditRecorded::Repeat {
                outcome: Some(outcome),
            }) => Ok(Some(outcome)),
            Err(cause) => Err(format!(
                "not recorded, so not done (zone {} epoch {}): {cause}",
                zone.zone.get(),
                zone.ops.epoch()
            )),
        }
    }

    /// Checks that `zone` at `epoch` is this host's current writer: a stale view (another
    /// epoch) or a lapsed grant refuses before anything is recorded.
    fn writer(&self, zone: ZoneId, epoch: u64) -> Result<&OperatorZone, String> {
        let entry = self
            .zone_entry(zone)
            .ok_or_else(|| format!("this host does not write zone {}", zone.get()))?;
        if entry.ops.epoch() != epoch {
            return Err(format!(
                "stale epoch: this host writes zone {} at epoch {}, not {epoch}; read the status again",
                zone.get(),
                entry.ops.epoch()
            ));
        }
        entry.permit.ensure_current(zone).map_err(|cause| {
            format!(
                "zone {} epoch {epoch}: this host's grant is not current ({cause}); it may not act",
                zone.get()
            )
        })?;
        if entry.ops.is_fenced() {
            return Err(format!(
                "zone {} epoch {epoch}: storage stopped this writer",
                zone.get()
            ));
        }
        Ok(entry)
    }

    /// Ends the character's session in `zone` at the next tick, through the runtime's own
    /// removal: the zone commits its final record and releases its lease under the grant.
    async fn release(
        &self,
        id: CharacterId,
        zone: ZoneId,
        epoch: u64,
        authorization: Authorization,
    ) -> OperatorAnswer {
        let entry = self.writer(zone, epoch)?;
        let target = format!("character:{}", id.as_str());
        let answer = |outcome: &str, released: bool, repeat: bool| serde_json::json!({"operation": authorization.operation, "outcome": outcome, "released": released, "repeat": repeat});
        if let Some(outcome) = Self::record(entry, "release", target, &authorization).await? {
            return Ok(answer(&outcome, outcome.starts_with("released"), true));
        }
        let binding = entry
            .store
            .operator_query(OperatorQuery::Binding(id.clone()))
            .await
            .map_err(refused)?;
        let (outcome, released) = if binding.is_null() {
            (
                format!(
                    "nothing to release: the character is not bound in zone {}",
                    zone.get()
                ),
                false,
            )
        } else if let Some(transit) = binding.get("transit").filter(|transit| !transit.is_null()) {
            (
                format!(
                    "refused: the character is in transfer {} ({}); the transfer settles it",
                    transit["transfer"], transit["phase"]
                ),
                false,
            )
        } else if binding.get("arrival").is_some() {
            (
                "refused: the character arrived by transfer and waits for its claim; its arrival deadline releases it".to_owned(),
                false,
            )
        } else {
            let player = binding["player"]
                .as_u64()
                .and_then(|player| u32::try_from(player).ok())
                .ok_or("the binding names no player")?;
            entry.releases.request(player);
            let deadline = tokio::time::Instant::now() + RELEASE_WAIT;
            let mut gone = false;
            while tokio::time::Instant::now() < deadline {
                tokio::time::sleep(Duration::from_millis(100)).await;
                let binding = entry
                    .store
                    .operator_query(OperatorQuery::Binding(id.clone()))
                    .await
                    .map_err(refused)?;
                if binding.is_null() {
                    gone = true;
                    break;
                }
            }
            if gone {
                (
                    format!(
                        "released: session ended, final record committed and lease released by zone {} epoch {epoch}",
                        zone.get()
                    ),
                    true,
                )
            } else {
                entry.releases.settled(player);
                (
                    format!(
                        "not released within {} s; the request was withdrawn",
                        RELEASE_WAIT.as_secs()
                    ),
                    false,
                )
            }
        };
        eprintln!(
            "ops event=operator-release operation={} actor={} zone={} epoch={epoch} character={} released={released}",
            authorization.operation,
            authorization.actor,
            zone.get(),
            id.as_str()
        );
        entry
            .store
            .finish_operation(authorization.operation.clone(), outcome.clone())
            .await
            .map_err(refused)?;
        Ok(answer(&outcome, released, false))
    }

    /// The host's graceful stop, recorded first: final checkpoints, grants retired.
    async fn drain(&self, authorization: Authorization) -> OperatorAnswer {
        let entry = self.first()?;
        let epoch = entry.ops.epoch();
        let entry = self.writer(entry.zone, epoch)?;
        let target = format!("host:{}", self.host_id);
        let repeat = Self::record(entry, "drain", target, &authorization).await?;
        let outcome = repeat.clone().unwrap_or_else(|| {
            "drain started: final checkpoint, then the grants retire".to_owned()
        });
        if repeat.is_none() {
            entry
                .store
                .finish_operation(authorization.operation.clone(), outcome.clone())
                .await
                .map_err(refused)?;
            eprintln!(
                "ops event=operator-drain operation={} actor={} host={}",
                authorization.operation, authorization.actor, self.host_id
            );
            self.phase.store(Phase::Draining as u8, Ordering::Release);
            let _ = self.drain.try_send(());
        }
        Ok(
            serde_json::json!({"operation": authorization.operation, "outcome": outcome, "repeat": repeat.is_some()}),
        )
    }
}
