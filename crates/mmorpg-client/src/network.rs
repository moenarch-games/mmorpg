//! MMO client adapter over the pinned session protocol and WebTransport.
//! Reconnect tokens stay private to this in-memory session; server authority owns
//! their rotation, grace period, and connection epochs.

use crate::ClientError;
use game_server::{
    BrowserRoutePrefix, MatchId, ReconnectToken, SnapshotFrame, SnapshotReassembler, WELCOME_BYTES,
    Welcome,
};
use mmorpg_client_model::{
    interpolation::Pose,
    prediction::{OwnBodyPose, PredictedMovement},
};
use mmorpg_core::{
    CharacterId, ClassChoice, EntityKind, EntityRef, TICK_HZ, TransferId, ZoneCommand, ZoneId,
    ZoneSnapshot,
};
use mmorpg_protocol::{RedirectNotice, SnapshotDecoder};
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};
use std::{
    collections::BTreeSet,
    error::Error,
    fmt,
    path::Path,
    time::{Duration, Instant},
};
use tokio::sync::{Mutex, watch};
use url::Url;
use wtransport::{
    ClientConfig, Connection, Endpoint, VarInt,
    endpoint::endpoint_side::Client,
    error::{ConnectionError, SendDatagramError},
    tls::Certificate,
};

/// The global route service (#1356, ADR 0018): where the character is authoritative now.
/// A routed session connects to the zone host the directory publishes, never to a URL a
/// redirect notice or an earlier session named, and after a lost session resolves anew.
#[derive(Clone)]
pub struct RouteDirectory {
    url: Url,
    client: mmorpg_game_server::routing::RouteClient,
}

impl RouteDirectory {
    /// The service at `url` (`https://host:port`); `certificate` (the zone hosts' PEM in
    /// development) is trusted besides the system's authorities.
    pub fn new(url: &str, certificate: Option<&Path>) -> Result<Self, ClientError> {
        let pem = certificate.map(std::fs::read).transpose()?;
        Ok(Self {
            url: Url::parse(url)?,
            client: mmorpg_game_server::routing::RouteClient::new(url, pem.as_deref())?,
        })
    }

    /// The route to `character` (or the starting zone), signed in with the account's
    /// current ID token when `MMORPG_ACCOUNT_TOKEN_FILE` is set. A refusal that may pass
    /// (a host restarting, a zone between hosts) is asked again until `patience` runs out;
    /// an authorization refusal ends at once.
    pub async fn resolve(
        &self,
        character: Option<&CharacterId>,
        patience: Duration,
    ) -> Result<mmorpg_game_server::routing::RouteAnswer, ClientError> {
        let authenticated = crate::account_signin::trusted(&self.url)
            || std::env::var_os(crate::account_characters::TOKEN_FILE_VARIABLE).is_some();
        let token = if authenticated {
            Some(crate::account_signin::token(&self.url, true).await?)
        } else {
            None
        };
        let deadline = tokio::time::Instant::now() + patience;
        loop {
            match self.client.resolve(token.as_deref(), character).await {
                Ok(answer) => return Ok(answer),
                Err(failure) if failure.retryable() && tokio::time::Instant::now() < deadline => {
                    tokio::time::sleep(RECONNECT_SETTLE).await;
                }
                Err(mmorpg_game_server::routing::RouteFailure::Refused(_)) if authenticated => {
                    crate::account_signin::forget().await;
                    return Err("The directory refused the account route. Check the character and sign in again.".into());
                }
                Err(failure) => return Err(format!("No route to the world: {failure}").into()),
            }
        }
    }
}

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const SNAPSHOT_TIMEOUT: Duration = Duration::from_secs(5);
const RECONNECT_SETTLE: Duration = Duration::from_millis(250);
/// How long a redirect may take to reach a destination that takes the character (#145).
const FOLLOW_TIMEOUT: Duration = Duration::from_secs(20);

#[derive(Debug)]
pub enum SessionError {
    Receive(ConnectionError),
    Send(SendDatagramError),
    SnapshotTimeout,
    WebRtc(game_server::webrtc_transport::WebRtcError),
    InvalidData(ClientError),
    InvalidMovement,
    SequenceExhausted,
    /// The zone handed the character to another zone (#145): follow the notice with
    /// [`ClientSession::follow`]. Not an interruption to resume.
    Redirected(Box<RedirectNotice>),
}

impl fmt::Display for SessionError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Redirected(notice) => write!(
                formatter,
                "the character moved on to zone {}",
                notice.destination.get()
            ),
            Self::Receive(error) => error.fmt(formatter),
            Self::Send(error) => error.fmt(formatter),
            Self::SnapshotTimeout => formatter.write_str("server snapshot timed out"),
            Self::WebRtc(error) => error.fmt(formatter),
            Self::InvalidData(error) => write!(formatter, "invalid session data: {error}"),
            Self::InvalidMovement => {
                formatter.write_str("forward and strafe intent must be in [-1, 1]")
            }
            Self::SequenceExhausted => formatter.write_str("command sequence exhausted"),
        }
    }
}

impl Error for SessionError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Receive(error) => Some(error),
            Self::Send(error) => Some(error),
            Self::InvalidData(error) => Some(error.as_ref()),
            Self::WebRtc(error) => Some(error),
            _ => None,
        }
    }
}

// Parse and build routes through the same contract as the server. Never accept
// a credential-bearing reconnect URL from CLI configuration.
struct SessionRoute {
    url: Url,
    prefix: BrowserRoutePrefix,
    match_id: MatchId,
}

impl SessionRoute {
    fn parse(value: &str) -> Result<Self, ClientError> {
        let url = Url::parse(value).map_err(|_| "invalid session URL")?;
        if url.scheme() != "https"
            || url.host_str().is_none()
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
        {
            return Err("session URL must be HTTPS without credentials, query, or fragment".into());
        }
        let (prefix, id) = url
            .path()
            .rsplit_once("/matches/")
            .ok_or("session URL must name a hosted match")?;
        let prefix = BrowserRoutePrefix::new(prefix)?;
        let match_id = MatchId::new(id)?;
        Ok(Self {
            url,
            prefix,
            match_id,
        })
    }

    fn reconnect_url(&self, token: [u8; 16]) -> Url {
        let mut url = self.url.clone();
        url.set_path(
            &self
                .prefix
                .reconnect_path(&self.match_id, ReconnectToken(token)),
        );
        url
    }
}

/// The host's answer to the character capability request.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum CharacterService {
    /// No durable characters: the zone's own class choice.
    Anonymous,
    /// Development/LAN claims by character ID (or the owner's signed claim).
    Development,
    /// Account sign-in first, then only the account's characters (#1354).
    Account { authenticated: bool },
}

pub struct ClientSession {
    // The endpoint and its verified TLS configuration outlive every connection.
    endpoint: Option<Endpoint<Client>>,
    certificate: Option<std::path::PathBuf>,
    connection: Option<Connection>,
    reassembler: Mutex<SnapshotReassembler>,
    route: Option<SessionRoute>,
    initial_origin: Option<url::Origin>,
    rtc: Option<Mutex<Option<game_server::webrtc_transport::WebRtcClient>>>,
    owner: Option<mmorpg_game_server::local_world::RunningWorld>,
    welcome: Welcome,
    sequence: u32,
    /// Facing of the latest movement intent, reused by the stopped resume intent.
    facing: u16,
    /// One more than the newest projection tick received, 0 before the first
    /// (#415); combo inputs report it as their observation.
    observed: AtomicU64,
    /// The newest copy of every sheet (#544); every command echoes the revisions it holds.
    sheets: std::sync::Mutex<SnapshotDecoder>,
    practice: std::sync::Mutex<mmorpg_client_model::training::Practice>,
    resume_available: bool,
    zone_id: ZoneId,
    content_revision: u64,
    durable_character: bool,
    /// What the host's character service is, once asked (`None` before).
    character_service: Option<CharacterService>,
    created_account_character: bool,
    /// The claimed character, which a redirect notice moves to another zone (#145).
    character: Option<(CharacterId, ClassChoice)>,
    /// The transfer this session followed last; its notice is never followed twice.
    followed: Option<TransferId>,
    /// The route service this session resolves its character through (#1356).
    directory: Option<RouteDirectory>,
    prediction: Option<MovementPrediction>,
}

use mmorpg_client_model::solo_combat::{CombatOverlay, PresentedCombatEvents};

/// Two successive locally simulated poses for presentation between prediction ticks.
#[derive(Clone, Copy, Debug)]
pub struct PredictedBody {
    /// Centre and radius in zone units, while holding a ground placement.
    pub placement: Option<([i32; 3], i32)>,
    pub combat: CombatOverlay,
    previous: [f64; 3],
    current: Pose,
    /// The prediction holds the body off the ground (#1527).
    airborne: bool,
    at: Instant,
}

impl PredictedBody {
    #[must_use]
    pub fn sample(self, now: Instant) -> OwnBodyPose {
        let fraction =
            (now.saturating_duration_since(self.at).as_secs_f64() * f64::from(TICK_HZ)).min(1.0);
        let speed = std::array::from_fn::<_, 3, _>(|axis| {
            self.current.position[axis] - self.previous[axis]
        });
        let position = std::array::from_fn(|axis| self.previous[axis] + speed[axis] * fraction);
        OwnBodyPose::new(
            Pose {
                position,
                ..self.current
            },
            speed,
        )
        .with_airborne(self.airborne)
    }
}

struct MovementPrediction {
    model: PredictedMovement,
    body: watch::Sender<Option<PredictedBody>>,
}

#[derive(Default)]
pub(crate) struct ReconciledPrediction {
    pub body: Option<watch::Receiver<Option<PredictedBody>>>,
    pub presented: PresentedCombatEvents,
}

impl ClientSession {
    pub(crate) fn reset_prediction(&mut self) {
        self.prediction = None;
    }

    /// Only content verified by this connection may provide collision for the own-body view.
    pub(crate) fn reconcile_prediction(
        &mut self,
        snapshot: &ZoneSnapshot,
    ) -> Result<ReconciledPrediction, mmorpg_core::ZoneError> {
        if snapshot.viewer.dead {
            self.reset_prediction();
            return Ok(ReconciledPrediction::default());
        }
        if self.prediction.is_none() {
            let content = mmorpg_core::content_for_zone(snapshot.zone_id);
            if content.revision() != snapshot.content_revision {
                return Ok(ReconciledPrediction::default());
            }
            let mut model = PredictedMovement::new(snapshot.zone_id, Arc::clone(&content))?;
            if std::env::var_os("MMORPG_BASELINE_COMBAT").is_none() {
                model.enable_solo_combat(&content);
            }
            self.prediction = Some(MovementPrediction {
                model,
                body: watch::channel(None).0,
            });
        }
        let Some(prediction) = &mut self.prediction else {
            return Ok(ReconciledPrediction::default());
        };
        prediction.model.reconcile_snapshot(snapshot)?;
        let presented = prediction.model.observe_combat(snapshot);
        prediction.body.send_modify(|body| {
            if let Some(body) = body {
                body.combat = prediction.model.combat_overlay();
            }
        });
        Ok(ReconciledPrediction {
            body: Some(prediction.body.subscribe()),
            presented,
        })
    }

    pub(crate) fn step_prediction(
        &mut self,
        aim: Option<mmorpg_core::FightAim>,
    ) -> Result<(), mmorpg_core::ZoneError> {
        if let Some(prediction) = &mut self.prediction {
            prediction.model.step()?;
            if let Some((position, facing)) = prediction.model.position() {
                let position = position.map(f64::from);
                let previous = prediction
                    .body
                    .borrow()
                    .map_or(position, |body| body.current.position);
                let placement = aim
                    .and_then(|aim| prediction.model.placement_preview(aim))
                    .map(|(point, radius, _)| (point, radius));
                prediction.body.send_replace(Some(PredictedBody {
                    placement,
                    combat: prediction.model.combat_overlay(),
                    previous,
                    current: Pose {
                        position,
                        facing: f64::from(facing),
                    },
                    airborne: prediction.model.airborne(),
                    at: Instant::now(),
                }));
            }
        }
        Ok(())
    }

    #[must_use]
    pub fn is_peer_session(&self) -> bool {
        self.rtc.is_some()
    }

    /// Independent content handle: file requests never hold the gameplay client mutex.
    pub async fn content_client(
        &self,
    ) -> Option<game_server::webrtc_transport::WebRtcContentClient> {
        self.rtc.as_ref()?.lock().await.as_ref()?.content_client()
    }

    pub async fn connectivity_metrics(
        &self,
    ) -> Option<game_server::webrtc_transport::ConnectionMetrics> {
        let rtc = self.rtc.as_ref()?.lock().await;
        Some(rtc.as_ref()?.metrics().await)
    }

    fn connection(&self) -> Result<&Connection, ClientError> {
        self.connection
            .as_ref()
            .ok_or_else(|| "WebTransport session unavailable".into())
    }

    pub fn set_local_owner(&mut self, owner: mmorpg_game_server::local_world::RunningWorld) {
        self.owner = Some(owner);
    }

    pub async fn connect_invite(
        invite: &mmorpg_game_server::invitation::JoinInvite,
        local_id: &str,
        progress: impl Fn(String),
    ) -> Result<Self, ClientError> {
        use game_server::webrtc_transport::{Lobby, WebRtcClient};
        let lobby = Lobby::join(mmorpg_game_server::invitation::setup_config()?, &invite.lobby_id).await
            .map_err(|_| "This invitation is expired, full or unavailable. Ask the host to check hosting and share a current link.")?;
        let directory = crate::roster::config_dir()
            .ok_or("No configuration directory for the guest identity")?;
        let proof = crate::guest_identity::proof(
            &directory,
            local_id,
            lobby.lobby_id(),
            lobby.participant_id(),
            invite.match_id.as_str(),
        )?;
        progress(format!(
            "Waiting for host approval · guest {}. The host can approve this code in the game menu.",
            mmorpg_game_server::guest_access::hex(&proof[..6])
        ));
        let transport = WebRtcClient::connect_with_content_authorization(lobby, invite.match_id.clone(), &mmorpg_game_server::invitation::bind_ip()?, false, proof).await
            .map_err(|error| format!("The host could not admit this guest ({error}). Ask the host to approve your guest request, check that the world is running, then retry the invitation."))?;
        let welcome = validate_welcome(*transport.welcome())?;
        let zone_id = ZoneId::new(1);
        Ok(Self {
            endpoint: None,
            certificate: None,
            connection: None,
            route: None,
            initial_origin: None,
            rtc: Some(Mutex::new(Some(transport))),
            owner: None,
            reassembler: Mutex::new(SnapshotReassembler::new()),
            welcome,
            sequence: 0,
            facing: 0,
            observed: AtomicU64::new(0),
            sheets: std::sync::Mutex::new(SnapshotDecoder::new()),
            practice: std::sync::Mutex::default(),
            resume_available: true,
            zone_id,
            content_revision: mmorpg_core::content_for_zone(zone_id).revision(),
            durable_character: false,
            character_service: None,
            created_account_character: false,
            character: None,
            followed: None,
            directory: None,
            prediction: None,
        })
    }

    pub async fn connect(
        url: &str,
        certificate: Option<&Path>,
        zone_id: ZoneId,
        content_revision: u64,
    ) -> Result<Self, ClientError> {
        let route = SessionRoute::parse(url)?;
        crate::account_signin::prepare(&route.url).await?;
        tokio::time::timeout(CONNECT_TIMEOUT, async {
            let builder = ClientConfig::builder().with_bind_default();
            let config = match certificate {
                Some(path) => {
                    builder.with_server_certificate_hashes([Certificate::load_pemfile(path)
                        .await?
                        .hash()])
                }
                None => builder.with_native_certs(),
            }
            .keep_alive_interval(Some(Duration::from_secs(1)))
            .build();
            let endpoint = Endpoint::client(config)?;
            let connection = endpoint.connect(route.url.as_str()).await?;
            let welcome = read_welcome(&connection).await?;
            Ok(Self {
                endpoint: Some(endpoint),
                certificate: certificate.map(Path::to_owned),
                connection: Some(connection),
                reassembler: Mutex::new(SnapshotReassembler::new()),
                initial_origin: Some(route.url.origin()),
                route: Some(route),
                rtc: None,
                owner: None,
                welcome,
                sequence: 0,
                facing: 0,
                observed: AtomicU64::new(0),
                sheets: std::sync::Mutex::new(SnapshotDecoder::new()),
                practice: std::sync::Mutex::default(),
                resume_available: true,
                zone_id,
                content_revision,
                durable_character: false,
                character_service: None,
                created_account_character: false,
                character: None,
                followed: None,
                directory: None,
                prediction: None,
            })
        })
        .await
        .map_err(|_| "connection or welcome timed out")?
    }

    /// Connects to the zone host `directory` routes `character` to (#1356): the zone holding
    /// its lease, else where it was saved; with `None`, the world's starting zone. The
    /// session keeps the directory for its redirects and for rejoining after a lost resume.
    pub async fn connect_routed(
        directory: RouteDirectory,
        character: Option<&CharacterId>,
        certificate: Option<&Path>,
    ) -> Result<Self, ClientError> {
        let route = directory.resolve(character, FOLLOW_TIMEOUT).await?;
        let zone = ZoneId::new(route.zone);
        let mut session = Self::connect(
            &route.url,
            certificate,
            zone,
            mmorpg_core::content_for_zone(zone).revision(),
        )
        .await?;
        session.directory = Some(directory);
        Ok(session)
    }

    /// Resolves this session's redirects and rejoins through `directory` from now on.
    pub fn set_directory(&mut self, directory: RouteDirectory) {
        self.directory = Some(directory);
    }

    /// Whether this session resolves its zone host through the route service.
    #[must_use]
    pub const fn is_routed(&self) -> bool {
        self.directory.is_some()
    }

    async fn character_control(
        &self,
        payload: &[u8],
    ) -> Result<game_server::ControlResponse, ClientError> {
        if let Some(rtc) = &self.rtc {
            return rtc
                .lock()
                .await
                .as_mut()
                .ok_or("WebRTC session unavailable")?
                .control(payload)
                .await
                .map_err(Into::into);
        }
        tokio::time::timeout(Duration::from_secs(5), async {
            let (mut send, mut receive) = self.connection()?.open_bi().await?.await?;
            send.write_all(&game_server::encode_control_request(payload)?)
                .await?;
            send.finish().await?;
            let mut header = [0_u8; game_server::CONTROL_HEADER_BYTES];
            receive.read_exact(&mut header).await?;
            let length = usize::from(u16::from_be_bytes([header[6], header[7]]));
            if length > game_server::MAX_CONTROL_PAYLOAD_BYTES {
                return Err::<_, ClientError>("oversized character control response".into());
            }
            let mut frame = header.to_vec();
            frame.resize(header.len() + length, 0);
            receive.read_exact(&mut frame[header.len()..]).await?;
            let mut trailing = [0_u8; 1];
            if receive.read(&mut trailing).await?.is_some() {
                return Err("trailing character control response bytes".into());
            }
            Ok(game_server::decode_control_response(&frame)?)
        })
        .await
        .map_err(|_| "character control request timed out")?
    }

    /// Discover once per session; an unavailable exchange never becomes anonymous entry.
    pub async fn character_service_enabled(&mut self) -> Result<bool, ClientError> {
        if let Some(service) = self.character_service {
            return Ok(service != CharacterService::Anonymous);
        }
        let capability = self.character_control(&[1, 0]).await?;
        let service = match (capability.accepted, capability.payload.as_slice()) {
            (false, _) => CharacterService::Anonymous,
            (true, [1, 1]) => CharacterService::Development,
            (true, payload) if payload == mmorpg_protocol::account::ACCOUNT_SERVICE => {
                CharacterService::Account {
                    authenticated: false,
                }
            }
            (true, _) => return Err("unsupported character service".into()),
        };
        if self
            .route
            .as_ref()
            .is_some_and(|route| crate::account_signin::trusted(&route.url))
            && !matches!(service, CharacterService::Account { .. })
        {
            return Err("The configured account world did not offer account admission.".into());
        }
        self.character_service = Some(service);
        Ok(service != CharacterService::Anonymous)
    }

    /// Whether this world admits characters only through account sign-in (#1354).
    pub async fn account_service(&mut self) -> Result<bool, ClientError> {
        self.character_service_enabled().await?;
        Ok(matches!(
            self.character_service,
            Some(CharacterService::Account { .. })
        ))
    }

    /// Signs this session in with the current ID token
    /// and returns the account's roster. Every session (another zone, another device)
    /// signs in anew; the world refuses expired, revoked or foreign tokens.
    pub async fn authenticate_account(
        &mut self,
    ) -> Result<Vec<mmorpg_protocol::account::RosterEntry>, ClientError> {
        let token = self.account_token().await?;
        self.authenticate_with(&token).await
    }

    pub(crate) async fn account_token(&self) -> Result<String, ClientError> {
        let url = &self
            .route
            .as_ref()
            .ok_or("Account credentials require a direct TLS connection.")?
            .url;
        crate::account_signin::token(
            url,
            self.initial_origin.as_ref() == Some(&url.origin()) || self.directory.is_some(),
        )
        .await
    }

    pub(crate) async fn authenticate_with(
        &mut self,
        token: &str,
    ) -> Result<Vec<mmorpg_protocol::account::RosterEntry>, ClientError> {
        let request = mmorpg_protocol::account::encode_authenticate(token)
            .map_err(|error| error.to_string())?;
        let response = self.character_control(&request).await?;
        if !response.accepted {
            crate::account_signin::forget().await;
            return Err(
                "The world refused account sign-in. Sign in again or contact the world operator."
                    .into(),
            );
        }
        let roster = mmorpg_protocol::account::decode_roster(&response.payload)
            .map_err(|error| error.to_string())?;
        self.character_service = Some(CharacterService::Account {
            authenticated: true,
        });
        Ok(roster)
    }

    /// The account character the local roster slot `local_id` plays here: the one it
    /// played before, else the account's character of its class from another device,
    /// else a new one the world creates (#1354, [`crate::account_characters`]).
    pub async fn account_character(
        &mut self,
        local_id: &str,
        class: ClassChoice,
    ) -> Result<CharacterId, ClientError> {
        let roster = self.authenticate_account().await?;
        let directory =
            crate::roster::config_dir().ok_or("no character configuration directory")?;
        if let Some(id) = crate::account_characters::chosen(&directory, local_id, class, &roster)? {
            crate::account_characters::remember(&directory, local_id, &id)?;
            return Ok(id);
        }
        let id = self.create_account_character(class).await?;
        crate::account_characters::remember(&directory, local_id, &id)?;
        Ok(id)
    }

    /// The roster-only session closes before the human chooses. Re-resolve the chosen
    /// character and admit a fresh session before creating or claiming a character.
    pub async fn reopen_account(
        &mut self,
        character: Option<&CharacterId>,
    ) -> Result<(), ClientError> {
        let session = if let Some(directory) = self.directory.clone() {
            Self::connect_routed(directory, character, self.certificate.as_deref()).await?
        } else {
            let route = self
                .route
                .as_ref()
                .ok_or("Account play requires a direct TLS connection.")?;
            Self::connect(
                route.url.as_str(),
                self.certificate.as_deref(),
                self.zone_id,
                self.content_revision,
            )
            .await?
        };
        *self = session;
        if !self.account_service().await? {
            return Err("The destination did not offer account admission.".into());
        }
        Ok(())
    }

    pub async fn create_account_character(
        &mut self,
        class: ClassChoice,
    ) -> Result<CharacterId, ClientError> {
        let request =
            mmorpg_protocol::account::encode_create(class).map_err(|error| error.to_string())?;
        let response = self.character_control(&request).await?;
        if !response.accepted {
            let reason = String::from_utf8_lossy(&response.payload);
            return Err(format!("The world could not create the character: {reason}").into());
        }
        let id = mmorpg_protocol::account::decode_created(&response.payload)?;
        self.created_account_character = true;
        Ok(id)
    }

    /// A server-side lease claim: in explicit development/LAN trust mode, or for one of
    /// the signed-in account's characters on an account world.
    /// A rejected capability means an anonymous host; a failed claim never falls back.
    pub async fn claim_character(
        &mut self,
        id: &mmorpg_core::CharacterId,
        class: mmorpg_core::ClassChoice,
    ) -> Result<bool, ClientError> {
        if !self.character_service_enabled().await? {
            return Ok(false);
        }
        if self.character_service
            == Some(CharacterService::Account {
                authenticated: false,
            })
        {
            self.authenticate_account().await?;
        }
        // A restarted host restores the previous offline session under its existing
        // reconnect grace. Keep the authenticated entitlement fixed and wait for that
        // holder's normal release; never steal its fenced lease or choose another ID.
        let deadline = std::time::Instant::now()
            + Duration::from_secs_f64(
                self.welcome.reconnect_grace_ticks as f64 / f64::from(TICK_HZ),
            )
            + Duration::from_secs(2);
        loop {
            if self.try_claim(id, class).await? {
                break;
            }
            if self.rtc.is_none() || std::time::Instant::now() >= deadline {
                return Err("The host could not restore this saved character. It may still be in play, or its saved class differs. Close the other client and retry with this character's original class.".into());
            }
            // Keep projections draining while the old lease expires. Leaving the
            // realtime channel unread can exhaust SCTP's association receive window
            // and stall the independent reliable character-control response.
            let retry = tokio::time::sleep(Duration::from_millis(250));
            tokio::pin!(retry);
            loop {
                tokio::select! {
                    _ = &mut retry => break,
                    snapshot = self.receive_snapshot() => { snapshot?; }
                }
            }
        }
        self.durable_character = true;
        self.character = Some((id.clone(), class));
        Ok(true)
    }

    async fn try_claim(&self, id: &CharacterId, class: ClassChoice) -> Result<bool, ClientError> {
        let mut request = vec![1, 1, class.appearance() as u8];
        request.extend_from_slice(id.as_str().as_bytes());
        if let Some(owner) = &self.owner {
            request = owner.sign_owner_claim(&request, self.player_id(), self.connection_epoch());
        }
        let result = self.character_control(&request).await?;
        Ok(result.accepted && result.payload == [1, 1])
    }

    /// Announces the character's display name to this zone's party service (#404). A host
    /// without one (a rejected request) is fine: parties are simply unavailable there.
    pub async fn party_hello(&self, name: &str) -> Result<(), ClientError> {
        self.party_request(&mmorpg_protocol::party::PartyRequest::Hello {
            name: name.to_owned(),
        })
        .await
        .map(|_| ())
    }

    /// One party request over reliable control; refusals come back as the second layer.
    pub async fn party_request(
        &self,
        request: &mmorpg_protocol::party::PartyRequest,
    ) -> Result<Result<(), mmorpg_core::PartyRefusal>, ClientError> {
        let payload = request
            .encode()
            .map_err(|error| error.to_string())
            .map_err(ClientError::from)?;
        let response = self.character_control(&payload).await?;
        if !response.accepted {
            return Err("the host offers no party service".into());
        }
        mmorpg_protocol::party::decode_party_reply(&response.payload)
            .map_err(|error| ClientError::from(error.to_string()))
    }

    /// The zone this session plays.
    #[must_use]
    pub const fn zone_id(&self) -> ZoneId {
        self.zone_id
    }

    /// Follows a redirect notice (#145, TECH-007): connects to the destination zone's route
    /// and claims the same character there, keeping the command sequence, so the destination
    /// applies only commands after the cutover. The source's route and resume token are
    /// dropped: this session never returns to them. A notice for another zone, back to this
    /// zone, of an already followed transfer or naming a route of another zone is refused,
    /// and so is a destination that does not take the character within the connect timeout.
    pub async fn follow(&mut self, notice: &RedirectNotice) -> Result<(), ClientError> {
        if self.rtc.is_some() {
            return Err("This hosted world does not offer cross-host travel.".into());
        }
        let (id, class) = self
            .character
            .clone()
            .ok_or("an anonymous session cannot follow a redirect")?;
        if notice.zone_id != self.zone_id
            || notice.destination == self.zone_id
            || self.followed == Some(notice.transfer_id)
        {
            return Err("the redirect notice does not move this session's character".into());
        }
        let route = SessionRoute::parse(&notice.route)?;
        if mmorpg_game_server::match_zone(&route.match_id).ok() != Some(notice.destination) {
            return Err("the redirect route does not name the destination zone".into());
        }
        self.followed = Some(notice.transfer_id);
        // The source retired the character: its connection and resume token are spent.
        self.connection()?
            .close(VarInt::from_u32(0), b"followed redirect");
        self.resume_available = false;
        tokio::time::timeout(FOLLOW_TIMEOUT, async {
            // A routed session goes where the directory publishes the character once the
            // transfer reached its cutover (#1356), never merely where the notice points.
            let route = match self.directory.clone() {
                Some(directory) => loop {
                    let answer = directory.resolve(Some(&id), FOLLOW_TIMEOUT).await?;
                    if answer.zone == notice.destination.get() {
                        break SessionRoute::parse(&answer.url)?;
                    }
                    tokio::time::sleep(RECONNECT_SETTLE).await;
                },
                None => route,
            };
            self.enter(route, notice.destination, &id, class).await
        })
        .await
        .map_err(|_| "the destination zone did not take the character in time")?
    }

    /// After a session that could not be resumed (its host stopped, restarted or gave the
    /// zone to another host), a routed session resolves its character's route anew and
    /// claims the same character there (#1356). Never an anonymous or new character.
    pub async fn rejoin(&mut self) -> Result<(), ClientError> {
        let directory = self
            .directory
            .clone()
            .ok_or("only a routed session can rejoin")?;
        let (id, class) = self
            .character
            .clone()
            .ok_or("an anonymous session cannot rejoin")?;
        self.disconnect().await;
        self.resume_available = false;
        tokio::time::timeout(FOLLOW_TIMEOUT * 2, async {
            let answer = directory.resolve(Some(&id), FOLLOW_TIMEOUT).await?;
            let route = SessionRoute::parse(&answer.url)?;
            let zone = ZoneId::new(answer.zone);
            if mmorpg_game_server::match_zone(&route.match_id).ok() != Some(zone) {
                return Err::<(), ClientError>("the route does not name its zone".into());
            }
            self.enter(route, zone, &id, class).await
        })
        .await
        .map_err(|_| "the world did not take the character back in time")?
    }

    /// Connects to `route`, the session route of `zone`, and claims `id` there as a new
    /// session, keeping the command sequence.
    async fn enter(
        &mut self,
        route: SessionRoute,
        zone: ZoneId,
        id: &CharacterId,
        class: ClassChoice,
    ) -> Result<(), ClientError> {
        {
            // The destination serves its route once its host is up; it takes the claim
            // once the source retired the character.
            let connection = loop {
                match self
                    .endpoint
                    .as_ref()
                    .ok_or("WebTransport endpoint unavailable")?
                    .connect(route.url.as_str())
                    .await
                {
                    Ok(connection) => break connection,
                    Err(_) => tokio::time::sleep(RECONNECT_SETTLE).await,
                }
            };
            self.welcome = read_welcome(&connection).await?;
            self.connection = Some(connection);
            self.reassembler = Mutex::new(SnapshotReassembler::new());
            self.observed.store(0, Ordering::Relaxed);
            // Another zone sends its own sheets.
            *self.sheets_mut() = SnapshotDecoder::new();
            self.zone_id = zone;
            self.content_revision = mmorpg_core::content_for_zone(zone).revision();
            let from_account = matches!(
                self.character_service,
                Some(CharacterService::Account { .. })
            );
            self.route = Some(route);
            self.character_service = None;
            if !self.character_service_enabled().await? {
                return Err("the destination zone has no character service".into());
            }
            // A new session in the destination zone signs in again (#1354).
            if self.account_service().await? {
                self.authenticate_account().await?;
            } else if from_account {
                return Err("The destination did not offer account admission.".into());
            }
            while !self.try_claim(id, class).await? {
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            self.resume_available = true;
            Ok(())
        }
    }

    #[must_use]
    pub(crate) fn accepts_slot_look(&self) -> bool {
        !matches!(
            self.character_service,
            Some(CharacterService::Account { .. })
        ) || self.created_account_character
    }

    #[must_use]
    pub const fn has_durable_character(&self) -> bool {
        self.durable_character
    }

    /// Explicit logout; interrupted paths retain the session for reconnect instead.
    pub async fn release_character(&mut self) -> Result<(), ClientError> {
        if self.durable_character {
            let result = self.character_control(&[1, 2]).await?;
            if !result.accepted || result.payload != [1, 2] {
                return Err("the zone host did not confirm character logout".into());
            }
            self.durable_character = false;
            self.character = None;
        }
        Ok(())
    }

    #[must_use]
    pub const fn player_id(&self) -> u32 {
        self.welcome.player_id
    }

    #[must_use]
    pub const fn connection_epoch(&self) -> u32 {
        self.welcome.connection_epoch
    }

    /// The largest datagram this connection currently negotiates, or `None`
    /// when the peer does not support datagrams. Both peers run the pinned
    /// WebTransport stack with default transport configuration; the host
    /// observes its own current budget when sending each snapshot.
    #[must_use]
    pub fn max_datagram_size(&self) -> Option<usize> {
        if self.rtc.is_some() {
            Some(1200)
        } else {
            self.connection
                .as_ref()
                .and_then(Connection::max_datagram_size)
        }
    }

    /// Interrupt transport while retaining the in-memory resume identity.
    pub async fn disconnect(&self) {
        self.practice
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .reset();
        if let Some(rtc) = &self.rtc {
            if let Some(rtc) = rtc.lock().await.as_ref() {
                let _ = rtc.disconnect().await;
            }
        } else if let Some(connection) = &self.connection {
            connection.close(VarInt::from_u32(0), b"client disconnected");
        }
    }

    /// One bounded resume attempt, never a fallback to fresh admission. A failure
    /// ends the session: the server may already have rotated the one-time token.
    /// Cancellation is supported by dropping this future and its owning session.
    pub async fn reconnect(&mut self) -> Result<ZoneSnapshot, ClientError> {
        if !self.resume_available {
            return Err("session resume is unavailable after an incomplete attempt".into());
        }
        self.resume_available = false;
        let grace =
            Duration::from_secs_f64(self.welcome.reconnect_grace_ticks as f64 / f64::from(TICK_HZ));
        let bound = CONNECT_TIMEOUT.min(grace);
        self.disconnect().await;
        let result = tokio::time::timeout(bound, async {
            // Let the server observe connection closure before it handles resume.
            // There is no protocol-level disconnect acknowledgement in this pin.
            tokio::time::sleep(RECONNECT_SETTLE).await;
            if let Some(rtc) = &self.rtc {
                let transport = rtc
                    .lock()
                    .await
                    .take()
                    .ok_or("WebRTC session unavailable")?;
                let transport = transport.reconnect().await?;
                let welcome = validate_welcome(*transport.welcome())?;
                if welcome.player_id != self.welcome.player_id
                    || welcome.connection_epoch <= self.welcome.connection_epoch
                    || welcome.reconnect_token == self.welcome.reconnect_token
                {
                    return Err("Server did not resume the expected guest session".into());
                }
                self.welcome = welcome;
                *rtc.lock().await = Some(transport);
            } else {
                let url = self
                    .route
                    .as_ref()
                    .ok_or("Session route unavailable")?
                    .reconnect_url(self.welcome.reconnect_token);
                // Do not propagate an error containing the credential-bearing URL.
                self.connection = Some(
                    self.endpoint
                        .as_ref()
                        .ok_or("WebTransport endpoint unavailable")?
                        .connect(url.as_str())
                        .await
                        .map_err(|_| "could not reconnect to the existing session")?,
                );
                // Fragment and delivered-tick state belongs to the old connection.
                self.reassembler = Mutex::new(SnapshotReassembler::new());
                let welcome = read_welcome(self.connection()?).await?;
                if welcome.player_id != self.welcome.player_id
                    || welcome.connection_epoch <= self.welcome.connection_epoch
                    || welcome.reconnect_token == self.welcome.reconnect_token
                {
                    return Err("server did not resume the expected player and epoch".into());
                }
                self.welcome = welcome;
            }
            // Keep the highest *sent* sequence, even if its acknowledgement was
            // lost. Never replay old inputs. Start the resumed connection stopped.
            let facing = self.facing;
            self.send_move(0, 0, facing).await?;
            let stopped_sequence = self.sequence;
            let mut resend = tokio::time::interval(Duration::from_millis(50));
            resend.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                tokio::select! {
                    snapshot = self.receive_snapshot() => {
                        let snapshot = snapshot?;
                        if snapshot.acknowledged_sequence >= stopped_sequence {
                            return Ok(snapshot);
                        }
                    }
                    _ = resend.tick() => self.send_move(0, 0, facing).await?,
                }
            }
        })
        .await
        .map_err(|_| ClientError::from("session reconnect timed out"))
        .and_then(|result| result);
        if result.is_err() {
            self.disconnect().await;
        } else {
            self.resume_available = true;
        }
        result
    }

    /// Only interruption/timeouts are candidates for resume. Server application
    /// rejection, malformed snapshots and protocol errors terminate the session.
    pub async fn can_reconnect(&self, error: &SessionError) -> bool {
        if !self.resume_available {
            return false;
        }
        if self.rtc.is_some() {
            return matches!(
                error,
                SessionError::SnapshotTimeout | SessionError::WebRtc(_)
            );
        }
        match error {
            SessionError::SnapshotTimeout => true,
            SessionError::Receive(error) => transient_connection_error(error),
            SessionError::Send(SendDatagramError::NotConnected) => {
                tokio::time::timeout(Duration::from_secs(1), async {
                    match self.connection.as_ref() {
                        Some(connection) => transient_connection_error(&connection.closed().await),
                        None => false,
                    }
                })
                .await
                .unwrap_or(false)
            }
            _ => false,
        }
    }

    /// Held movement relative to `facing`; positive strafe is the character's right.
    pub async fn send_move(
        &mut self,
        forward: i8,
        strafe: i8,
        facing: u16,
    ) -> Result<(), SessionError> {
        if !(-1..=1).contains(&forward) || !(-1..=1).contains(&strafe) {
            return Err(SessionError::InvalidMovement);
        }
        self.send_command(ZoneCommand::Move {
            forward,
            strafe,
            facing,
        })
        .await?;
        self.facing = facing;
        Ok(())
    }

    /// One edge-triggered jump; the server ignores it unless grounded.
    pub async fn send_jump(&mut self) -> Result<(), SessionError> {
        self.send_command(ZoneCommand::Jump).await
    }

    /// Selects a unit, or clears the selection; the zone validates it.
    pub async fn send_select_target(
        &mut self,
        target: Option<EntityRef>,
    ) -> Result<(), SessionError> {
        self.send_command(ZoneCommand::SelectTarget(target)).await
    }

    /// Swings the weapon toward `facing` (#517), aimed at the camera's `aim` (#1319); the zone
    /// resolves what it hits.
    pub async fn send_swing(&mut self, facing: u16, aim: i16) -> Result<(), SessionError> {
        self.send_command(ZoneCommand::Swing {
            facing,
            aim: Some(aim),
        })
        .await
    }

    /// Asks a dead character to return to the graveyard.
    pub async fn send_release_spirit(&mut self) -> Result<(), SessionError> {
        self.send_command(ZoneCommand::ReleaseSpirit).await
    }

    /// Chooses the class and sex once; the zone refuses a repeat with an event.
    pub async fn send_choose_class(&mut self, class: u8, sex: u8) -> Result<(), SessionError> {
        self.send_command(ZoneCommand::ChooseClass { class, sex })
            .await
    }

    /// Uses a class ability aimed along `facing` (#884): the zone turns the character first, so
    /// the cast never races a facing move. The zone validates it.
    pub async fn send_use_ability(
        &mut self,
        ability: u32,
        facing: u16,
    ) -> Result<(), SessionError> {
        self.send_command(ZoneCommand::UseAbility {
            ability,
            target: None,
            facing: Some(facing),
        })
        .await
    }

    /// Stops the character's own cast or channel.
    pub async fn send_cancel_cast(&mut self) -> Result<(), SessionError> {
        self.send_command(ZoneCommand::CancelCast).await
    }

    /// Claims all remaining rewards from the projected corpse death.
    pub async fn send_loot(&mut self, claim: mmorpg_core::LootClaim) -> Result<(), SessionError> {
        self.send_command(ZoneCommand::Loot(claim)).await
    }

    /// Queues a move within the player's own authoritative bag.
    pub async fn send_move_item(
        &mut self,
        source: u8,
        destination: u8,
        quantity: u16,
    ) -> Result<(), SessionError> {
        self.send_command(ZoneCommand::MoveItem {
            source,
            destination,
            quantity,
        })
        .await
    }

    /// Sends any zone command under the next sequence; the zone validates it.
    pub async fn send_command(&mut self, command: ZoneCommand) -> Result<(), SessionError> {
        if self
            .practice
            .get_mut()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .consume(command)
            .map_err(|error| SessionError::InvalidData(Box::new(error)))?
        {
            return Ok(());
        }
        let sequence = self
            .sequence
            .checked_add(1)
            .ok_or(SessionError::SequenceExhausted)?;
        // Combo inputs report the newest projection they were made against, so
        // the zone can make up for their travel time within its bounded grace
        // (#415); it still judges them on arrival.
        let observed = self.observed.load(Ordering::Relaxed).checked_sub(1);
        let payload = match (command, observed) {
            (ZoneCommand::UseAbility { .. } | ZoneCommand::DirectedStrike { .. }, Some(tick)) => {
                mmorpg_protocol::encode_observed_command(command, tick)
            }
            _ => mmorpg_protocol::encode_command(command),
        };
        let payload =
            mmorpg_protocol::encode_acknowledged_command(self.sheets_mut().revisions(), &payload);
        let frame = game_server::encode_command(sequence, &payload)
            .map_err(|error| SessionError::InvalidData(error.into()))?;
        if let Some(rtc) = &self.rtc {
            rtc.lock()
                .await
                .as_ref()
                .ok_or_else(|| SessionError::InvalidData("WebRTC session unavailable".into()))?
                .send_intent(sequence, &payload)
                .await
                .map_err(SessionError::WebRtc)?;
        } else {
            self.connection
                .as_ref()
                .ok_or_else(|| {
                    SessionError::InvalidData("WebTransport session unavailable".into())
                })?
                .send_datagram(frame)
                .map_err(SessionError::Send)?;
        }
        self.sequence = sequence;
        if let Some(prediction) = &mut self.prediction {
            prediction
                .model
                .sent(sequence, command)
                .map_err(|error| SessionError::InvalidData(error.into()))?;
        }
        Ok(())
    }

    pub async fn receive_snapshot(&self) -> Result<ZoneSnapshot, SessionError> {
        tokio::time::timeout(SNAPSHOT_TIMEOUT, async {
            loop {
                let frame = if let Some(rtc) = &self.rtc {
                    Some(
                        rtc.lock()
                            .await
                            .as_mut()
                            .ok_or_else(|| {
                                SessionError::InvalidData("WebRTC session unavailable".into())
                            })?
                            .snapshot()
                            .await
                            .map_err(SessionError::WebRtc)?,
                    )
                } else {
                    let datagram = self
                        .connection
                        .as_ref()
                        .ok_or_else(|| {
                            SessionError::InvalidData("WebTransport session unavailable".into())
                        })?
                        .receive_datagram()
                        .await
                        .map_err(SessionError::Receive)?;
                    self.reassembler
                        .lock()
                        .await
                        .accept(&datagram)
                        .map_err(|error| SessionError::InvalidData(error.into()))?
                };
                if let Some(frame) = frame {
                    if mmorpg_protocol::is_redirect_notice(&frame.payload) {
                        return Err(self
                            .decode_redirect(&frame)
                            .map_or_else(SessionError::InvalidData, |notice| {
                                SessionError::Redirected(Box::new(notice))
                            }));
                    }
                    let mut snapshot = self
                        .decode_snapshot(frame)
                        .map_err(SessionError::InvalidData)?;
                    if self.durable_character && snapshot.viewer.class.is_none() {
                        continue;
                    }
                    self.observed
                        .fetch_max(snapshot.tick.saturating_add(1), Ordering::Relaxed);
                    self.practice
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .receive(&mut snapshot)
                        .map_err(|error| SessionError::InvalidData(Box::new(error)))?;
                    return Ok(snapshot);
                }
            }
        })
        .await
        .map_err(|_| SessionError::SnapshotTimeout)?
    }

    /// A redirect notice must come from this session's zone for a claimed character.
    fn decode_redirect(&self, frame: &SnapshotFrame) -> Result<RedirectNotice, ClientError> {
        let notice = mmorpg_protocol::decode_redirect_notice(&frame.payload)?;
        if notice.zone_id != self.zone_id || notice.tick != frame.tick || !self.durable_character {
            return Err("unexpected redirect notice".into());
        }
        Ok(notice)
    }

    fn sheets_mut(&self) -> std::sync::MutexGuard<'_, SnapshotDecoder> {
        self.sheets
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn decode_snapshot(&self, frame: SnapshotFrame) -> Result<ZoneSnapshot, ClientError> {
        let snapshot = self.sheets_mut().decode(&frame.payload)?;
        if snapshot.zone_id != self.zone_id || snapshot.content_revision != self.content_revision {
            return Err(format!(
                "the world serves zone {} with content {:016x}, this client expects zone {} with \
                 content {:016x}: the client and the world host must run the same release",
                snapshot.zone_id.get(),
                snapshot.content_revision,
                self.zone_id.get(),
                self.content_revision
            )
            .into());
        }
        if frame.tick != snapshot.tick {
            return Err("session and zone snapshot ticks disagree".into());
        }
        if snapshot.viewer_id != self.player_id() {
            return Err("player projection is addressed to another player".into());
        }
        let mut entities = BTreeSet::new();
        if snapshot
            .entities
            .iter()
            .any(|entity| !entities.insert((entity.kind, entity.id)))
        {
            return Err("duplicate entity in snapshot".into());
        }
        if !entities.contains(&(EntityKind::Player, self.player_id())) {
            return Err("player projection does not contain the local player".into());
        }
        Ok(snapshot)
    }
}

async fn read_welcome(connection: &Connection) -> Result<Welcome, ClientError> {
    let mut stream = connection.accept_uni().await?;
    let mut bytes = [0; WELCOME_BYTES];
    stream.read_exact(&mut bytes).await?;
    let mut trailing = [0];
    if stream.read(&mut trailing).await?.is_some() {
        return Err("welcome contains trailing bytes".into());
    }
    let welcome = game_server::decode_welcome(&bytes)?;
    validate_welcome(welcome)
}

fn validate_welcome(welcome: Welcome) -> Result<Welcome, ClientError> {
    if welcome.tick_hz != TICK_HZ || welcome.player_id == 0 || welcome.connection_epoch == 0 {
        return Err("server welcome is incompatible with this client".into());
    }
    Ok(welcome)
}

fn transient_connection_error(error: &ConnectionError) -> bool {
    matches!(
        error,
        ConnectionError::TimedOut | ConnectionError::LocallyClosed
    )
}

impl Drop for ClientSession {
    fn drop(&mut self) {
        if let Some(connection) = &self.connection {
            connection.close(VarInt::from_u32(0), b"client disconnected");
        }
        // Dropping the WebRTC provider owners releases its reactor/channels. Explicit
        // async disconnect retains the lobby identity for the resume path.
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resume_route_preserves_origin_and_uses_shared_route_contract() {
        let route =
            SessionRoute::parse("https://localhost:4433/custom/game/matches/zone-2").unwrap();
        let token = [0xab; 16];
        let resumed = route.reconnect_url(token);
        assert_eq!(resumed.origin(), route.url.origin());
        let parsed = route.prefix.parse(resumed.path()).unwrap().unwrap();
        assert_eq!(parsed.match_id, route.match_id);
        assert_eq!(
            parsed.admission,
            game_server::BrowserAdmission::Reconnect(ReconnectToken(token))
        );
        for invalid in [
            "http://localhost/game/matches/zone-1",
            "https://user:secret@localhost/game/matches/zone-1",
            "https://localhost/game/matches/zone-1?token=secret",
            "https://localhost/game/matches/zone-1#fragment",
            "https://localhost/game/matches/zone-1/reconnect/secret",
            "https://localhost/game/matches/zone-1/",
        ] {
            assert!(SessionRoute::parse(invalid).is_err());
        }
    }
}
