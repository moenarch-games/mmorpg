//! Public hosted worlds compose game-owned entitlement with existing character/party
//! control. The development/LAN arbitrary-ID claim remains inaccessible to guests.
use crate::{
    ZoneGameServerAdapter,
    guest_access::{GuestAccess, GuestView},
    invitation::{InvitationView, Invitations, JoinInvite},
};
use game_server::webrtc_transport::{Lobby, WebRtcControlService, WebRtcHost, WebRtcHostConfig};
use game_server::{
    ControlContext, ControlServiceError, LiveMatchHost, MatchControlService, MatchId,
};
use ring::hmac;
use serde::{Deserialize, Serialize};
use std::{
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct ShareStatus {
    pub invitation: Option<String>,
    pub problem: Option<String>,
    pub guests: Vec<GuestView>,
    /// A dedicated world's invitation to new guests (#1353); `None` on Host World,
    /// whose link admits new keys whenever it is shared.
    #[serde(default)]
    pub admission: Option<InvitationView>,
    /// When the current link's setup lobby can be renewed no longer, Unix milliseconds;
    /// a dedicated world then registers a fresh link.
    #[serde(default)]
    pub link_expires_at: Option<u64>,
}

#[derive(Clone)]
pub struct ManagedWorld {
    pub access: GuestAccess,
    pub owner_key: hmac::Key,
    shared: Arc<Mutex<ShareStatus>>,
    requested: Arc<AtomicBool>,
    /// `Some` on a dedicated world: new keys need the owner's open invitation, its link
    /// uses a persistent setup lobby and registration retries on its own.
    invitations: Option<Invitations>,
    /// Never shared: its world starts in a zone invitations do not join (#2117).
    private: bool,
}

/// How long a dedicated world waits before registering again after its link failed,
/// doubling up to the maximum.
const RESHARE_DELAY: Duration = Duration::from_secs(15);
const MAX_RESHARE_DELAY: Duration = Duration::from_secs(300);

impl ManagedWorld {
    pub fn open(directory: &Path, token: &[u8]) -> Result<Self, String> {
        Ok(Self {
            access: GuestAccess::open(directory)?,
            owner_key: hmac::Key::new(hmac::HMAC_SHA256, token),
            shared: Arc::default(),
            requested: Arc::new(AtomicBool::new(true)),
            invitations: None,
            private: false,
        })
    }

    /// Keeps the world its owner's own: an invitation joins Greyhaven (zone 1), so a world that
    /// starts elsewhere registers no link (#2117).
    pub fn keep_private(&mut self) {
        self.private = true;
    }

    /// A dedicated persistent world (#1353): the same guest keys and entitlements as
    /// Host World, kept in `directory`, with an owner-issued invitation that starts
    /// closed.
    pub fn open_dedicated(directory: &Path, token: &[u8]) -> Result<Self, String> {
        Ok(Self {
            invitations: Some(Invitations::default()),
            ..Self::open(directory, token)?
        })
    }

    pub fn status(&self) -> ShareStatus {
        let mut status = self
            .shared
            .lock()
            .map(|s| s.clone())
            .unwrap_or_else(|_| ShareStatus {
                problem: Some("Hosting status unavailable. Check host.log.".into()),
                ..ShareStatus::default()
            });
        status.guests = self.access.guests();
        status.admission = self.invitations.as_ref().map(Invitations::view);
        status
    }
    pub fn request_share(&self) {
        self.requested.store(true, Ordering::Relaxed);
    }
    pub fn clear(&self, problem: Option<String>) {
        if let Ok(mut status) = self.shared.lock() {
            status.invitation = None;
            status.link_expires_at = None;
            status.problem = problem;
        }
    }

    pub async fn run<C>(&self, host: LiveMatchHost<ZoneGameServerAdapter>, control: Arc<C>)
    where
        C: WebRtcControlService + 'static,
    {
        // Read/verify once outside the simulation lock; every peer sees one immutable release.
        let content = crate::shared_assets::installed_directory().and_then(|path| {
            crate::shared_assets::Catalogue::open(
                &path,
                mmorpg_greyhaven::content_for_zone(mmorpg_core::ZoneId::new(1)).revision(),
            )
        });
        if let Err(error) = &content {
            eprintln!(
                "Optional host detail unavailable: {error}. Install assets/ambient or set MMORPG_SHARED_ART_DIR."
            );
        }
        let content = Arc::new(crate::shared_assets::ContentService(content));
        let mut reshare_delay = RESHARE_DELAY;
        loop {
            tokio::time::sleep(Duration::from_millis(100)).await;
            if !host.is_serving() || !self.requested.swap(false, Ordering::Relaxed) {
                continue;
            }
            if self.private {
                self.clear(Some(
                    "Only a world that starts in Greyhaven can be shared.".into(),
                ));
                continue;
            }
            if std::env::var_os(crate::settings::hooks::TEST_OFFLINE_HOST).is_some() {
                continue;
            }
            self.clear(Some("Registering the ready world…".into()));
            let started = tokio::time::Instant::now();
            let result = async {
                let config = crate::invitation::setup_config()?;
                let lobby = if self.invitations.is_some() {
                    Lobby::create_persistent(config, 16).await
                } else {
                    Lobby::create(config, 16).await
                }
                .map_err(|e| e.to_string())?;
                let lobby_id = lobby.lobby_id().to_owned();
                let link_expires_at = self.invitations.is_some().then(|| lobby.max_expires_at());
                let matched =
                    crate::zone_match_id(mmorpg_core::ZoneId::new(1)).map_err(|e| e.to_string())?;
                let authorizer = self.access.clone();
                let invitations = self.invitations.clone();
                let validator = self.access.clone();
                let match_text = matched.as_str().to_owned();
                let rtc_control: Arc<dyn WebRtcControlService> = control.clone();
                let rtc = WebRtcHost::attach(
                    lobby,
                    host.clone(),
                    matched.clone(),
                    rtc_control,
                    WebRtcHostConfig {
                        bind_ip: crate::invitation::bind_ip()?,
                        relay_only: false,
                    },
                )
                .map_err(|e| e.to_string())?
                .with_content_service(content.clone());
                let link = JoinInvite {
                    lobby_id: lobby_id.clone(),
                    match_id: matched,
                }
                .url();
                if self.invitations.is_some() {
                    // The link only locates the world; it is no credential.
                    eprintln!("World link registered: {link}");
                }
                if let Ok(mut status) = self.shared.lock() {
                    status.invitation = Some(link);
                    status.link_expires_at = link_expires_at;
                    status.problem = None;
                }
                rtc.run_with_authorization(
                    move |participant, proof| {
                        let access = authorizer.clone();
                        let invitations = invitations.clone();
                        let lobby = lobby_id.clone();
                        let matched = match_text.clone();
                        async move {
                            access
                                .authorize_gated(lobby, matched, participant, proof, || {
                                    invitations
                                        .as_ref()
                                        .is_none_or(Invitations::admit_new_request)
                                })
                                .await
                        }
                    },
                    move |participant| validator.character(participant).is_some(),
                    std::future::pending(),
                )
                .await
                .map_err(|e| e.to_string())
            }
            .await;
            if self.invitations.is_none() {
                self.clear(Some(match result { Ok(()) => "Sharing stopped. Start sharing again to create a current invitation.".into(), Err(error) => format!("Sharing unavailable: {error}. Check the network and retry sharing. Previous invitations may be expired or unavailable.") }));
                continue;
            }
            if !host.is_serving() {
                // The host is stopping: its link ends with it.
                self.clear(None);
                continue;
            }
            // A dedicated world registers again on its own: its owner is not watching.
            // The old link is gone; admitted guests rejoin through the new one.
            if started.elapsed() >= MAX_RESHARE_DELAY {
                reshare_delay = RESHARE_DELAY;
            }
            let problem = match result {
                Ok(()) => "The world link ended".to_owned(),
                Err(error) => format!("The world link is unavailable: {error}"),
            };
            eprintln!(
                "{problem}; registering a new link in {} s.",
                reshare_delay.as_secs()
            );
            self.clear(Some(format!(
                "{problem}. A new link is registered automatically; check status again shortly."
            )));
            tokio::time::sleep(reshare_delay).await;
            reshare_delay = (reshare_delay * 2).min(MAX_RESHARE_DELAY);
            self.request_share();
        }
    }
}

/// The owner-control protocol shared by Host World and dedicated worlds: one loopback
/// TCP request `TOKEN ACTION [ARGUMENT]\n`, answered `OK` (status adds a length-prefixed
/// JSON body) or `NO`. Only a holder of the private per-run token can act.
pub fn serve_owner_control(
    listener: std::net::TcpListener,
    token: String,
    managed: ManagedWorld,
    shutdown: tokio::sync::mpsc::Sender<()>,
) -> std::io::Result<()> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    listener.set_nonblocking(true)?;
    let listener = tokio::net::TcpListener::from_std(listener)?;
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let mut bytes = [0; 256];
            let request = tokio::time::timeout(Duration::from_secs(1), async {
                let mut length = 0;
                while length < bytes.len() {
                    let read = socket.read(&mut bytes[length..]).await?;
                    if read == 0 {
                        break;
                    }
                    length += read;
                    if bytes[..length].contains(&b'\n') {
                        break;
                    }
                }
                Ok::<_, std::io::Error>(String::from_utf8_lossy(&bytes[..length]).trim().to_owned())
            })
            .await;
            let Ok(Ok(request)) = request else { continue };
            let Some(action) = request.strip_prefix(&format!("{token} ")) else {
                continue;
            };
            let (kind, argument) = action.split_once(' ').unwrap_or((action, ""));
            match (kind, argument) {
                ("status", "") => {
                    if let Ok(bytes) = serde_json::to_vec(&managed.status()) {
                        let mut response = b"OK".to_vec();
                        response.extend_from_slice(&(bytes.len() as u32).to_be_bytes());
                        response.extend_from_slice(&bytes);
                        let _ = socket.write_all(&response).await;
                    }
                }
                ("share", "") => {
                    managed.request_share();
                    let _ = socket.write_all(b"OK").await;
                }
                ("invite", seconds) => {
                    let issued = managed
                        .invitations
                        .as_ref()
                        .zip(seconds.parse::<u64>().ok())
                        .is_some_and(|(invitations, seconds)| invitations.issue(seconds).is_ok());
                    let _ = socket.write_all(if issued { b"OK" } else { b"NO" }).await;
                }
                ("revoke", "") => {
                    let revoked = managed
                        .invitations
                        .as_ref()
                        .inspect(|i| i.revoke())
                        .is_some();
                    let _ = socket.write_all(if revoked { b"OK" } else { b"NO" }).await;
                }
                ("stop", "") => {
                    managed.clear(None);
                    let _ = socket.write_all(b"OK").await;
                    let _ = shutdown.send(()).await;
                    break;
                }
                (kind, key) => {
                    let Some(decision) = crate::guest_access::GuestDecision::parse(kind) else {
                        let _ = socket.write_all(b"NO").await;
                        continue;
                    };
                    let access = managed.access.clone();
                    let key = key.to_owned();
                    let success =
                        tokio::task::spawn_blocking(move || access.decide(&key, decision))
                            .await
                            .is_ok_and(|r| r.is_ok());
                    let _ = socket.write_all(if success { b"OK" } else { b"NO" }).await;
                }
            }
        }
    });
    Ok(())
}

pub(crate) struct ScopedControl<C> {
    inner: Arc<C>,
    managed: Option<ManagedWorld>,
}
impl<C> Clone for ScopedControl<C> {
    fn clone(&self) -> Self {
        Self {
            inner: self.inner.clone(),
            managed: self.managed.clone(),
        }
    }
}
impl<C> ScopedControl<C> {
    pub fn new(inner: C, managed: Option<ManagedWorld>) -> Self {
        Self {
            inner: Arc::new(inner),
            managed,
        }
    }
}

impl<C: MatchControlService> MatchControlService for ScopedControl<C> {
    fn handle(
        &self,
        id: &MatchId,
        context: ControlContext,
        payload: &[u8],
    ) -> Result<Vec<u8>, ControlServiceError> {
        if let Some(managed) = &self.managed {
            if let [1, 3, signature_and_body @ ..] = payload {
                if signature_and_body.len() < 32 {
                    return Err(ControlServiceError::new("Invalid owner claim"));
                }
                let (signature, body) = signature_and_body.split_at(32);
                hmac::verify(
                    &managed.owner_key,
                    &{
                        let mut message = context.player_id.to_be_bytes().to_vec();
                        message.extend_from_slice(&context.connection_epoch.to_be_bytes());
                        message.extend_from_slice(body);
                        message
                    },
                    signature,
                )
                .map_err(|_| ControlServiceError::new("Owner authorization required"))?;
                if !body.starts_with(&[1, 1]) {
                    return Err(ControlServiceError::new("Invalid owner operation"));
                }
                return self.inner.handle(id, context, body);
            }
            if payload.starts_with(&[1, 1]) {
                return Err(ControlServiceError::new(
                    "Managed worlds require authenticated character admission",
                ));
            }
        }
        self.inner.handle(id, context, payload)
    }
}

impl<C: MatchControlService> WebRtcControlService for ScopedControl<C> {
    fn handle(
        &self,
        participant: &str,
        id: &MatchId,
        context: ControlContext,
        payload: &[u8],
    ) -> Result<Vec<u8>, ControlServiceError> {
        let character = self
            .managed
            .as_ref()
            .and_then(|m| m.access.character(participant))
            .ok_or_else(|| ControlServiceError::new("Guest access revoked"))?;
        if let [1, 1, appearance, ..] = payload {
            let mut claim = vec![1, 1, *appearance];
            claim.extend_from_slice(character.as_str().as_bytes());
            // The authenticated participant's entitlement supplies the identity. Any
            // client-supplied CharacterId is deliberately ignored.
            return self.inner.handle(id, context, &claim);
        }
        if payload.starts_with(&[1, 3]) {
            return Err(ControlServiceError::new(
                "Owner operation unavailable to guests",
            ));
        }
        self.inner.handle(id, context, payload)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::guest_access::GuestDecision;
    use ring::{
        rand::SystemRandom,
        signature::{Ed25519KeyPair, KeyPair},
    };

    /// Records the claims that reach character control.
    #[derive(Clone, Default)]
    struct Recorder(Arc<Mutex<Vec<Vec<u8>>>>);
    impl MatchControlService for Recorder {
        fn handle(
            &self,
            _: &MatchId,
            _: ControlContext,
            payload: &[u8],
        ) -> Result<Vec<u8>, ControlServiceError> {
            self.0.lock().unwrap().push(payload.to_vec());
            Ok(vec![1, 1])
        }
    }

    fn context() -> ControlContext {
        ControlContext {
            player_id: 7,
            connection_epoch: 3,
        }
    }

    /// A guest the owner admitted, signalling as `participant`.
    async fn admitted(world: &ManagedWorld, participant: &str) -> mmorpg_core::CharacterId {
        let pkcs8 = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap();
        let key = Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).unwrap();
        let mut proof = key.public_key().as_ref().to_vec();
        proof.extend_from_slice(
            key.sign(&crate::invitation::admission_message(
                "lobby",
                participant,
                "zone-1",
            ))
            .as_ref(),
        );
        let access = world.access.clone();
        let participant = participant.to_owned();
        let asking = participant.clone();
        let admission = tokio::spawn(async move {
            access
                .authorize_gated("lobby".into(), "zone-1".into(), asking, proof, || true)
                .await
        });
        let hex = crate::guest_access::hex(key.public_key().as_ref());
        loop {
            if world.access.decide(&hex, GuestDecision::Approve).is_ok() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert!(admission.await.unwrap());
        world.access.character(&participant).unwrap()
    }

    #[tokio::test]
    async fn guests_claim_only_their_entitlement_and_raw_claims_are_refused() {
        let directory = tempfile::tempdir().unwrap();
        let world = ManagedWorld::open_dedicated(directory.path(), b"owner token").unwrap();
        let inner = Recorder::default();
        let control = ScopedControl::new(inner.clone(), Some(world.clone()));
        let matched = MatchId::new("zone-1").unwrap();
        let mut raw_claim = vec![1, 1, 0];
        raw_claim.extend_from_slice(b"someone-elses-character");

        // WebTransport: no arbitrary CharacterId claim without the owner's capability.
        let error = MatchControlService::handle(&control, &matched, context(), &raw_claim)
            .err()
            .unwrap();
        assert!(
            error
                .to_string()
                .contains("authenticated character admission")
        );
        // WebRTC: a participant without an admitted key reaches no character.
        assert!(
            WebRtcControlService::handle(&control, "stranger", &matched, context(), &raw_claim)
                .is_err()
        );
        assert!(inner.0.lock().unwrap().is_empty());

        // An admitted guest names someone else's ID: the entitlement replaces it.
        let character = admitted(&world, "guest").await;
        WebRtcControlService::handle(&control, "guest", &matched, context(), &raw_claim).unwrap();
        let mut expected = vec![1, 1, 0];
        expected.extend_from_slice(character.as_str().as_bytes());
        assert_eq!(inner.0.lock().unwrap().as_slice(), [expected]);
        // Guests cannot use the owner operation.
        assert!(
            WebRtcControlService::handle(&control, "guest", &matched, context(), &[1, 3, 0])
                .is_err()
        );
    }
}
