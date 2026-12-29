//! Account authentication for public play (#1354, ADR 0017, Atlas 7.2.i1354).
//!
//! A deployment names one OpenID Connect issuer and the audience (client ID) its ID
//! tokens must carry. A session authenticates over reliable control with a signed ID
//! token; the host verifies it against the issuer's JWKS and binds the session to the
//! principal (issuer, subject). Only then may the session list its account's roster,
//! create a character (with a server-assigned ID) or claim one of its own characters,
//! and only an owned character reaches the durable character control that acquires the
//! exclusive lease. Raw development/LAN `CharacterId` claims never reach it.
//!
//! The account identity, the durable character, the game-server session (player and
//! connection epoch, rotating reconnect tokens) and a cross-zone transfer stay distinct:
//! a binding lives for one session of one zone, a reconnect within the session's grace
//! keeps it, and every new session (another device, another zone, after the grace)
//! authenticates again with a token that is still valid.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use game_server::{ControlContext, ControlServiceError, MatchControlService, MatchId, PlayerId};
use jsonwebtoken::{
    Algorithm, DecodingKey, Validation,
    jwk::{Jwk, JwkSet, PublicKeyUse},
};
use mmorpg_characters::{AccountId, AccountRoster, RosterError};
use mmorpg_core::{CharacterId, ClassChoice};
use mmorpg_protocol::account::{self as wire, RosterEntry};
use serde::Deserialize;

/// Signature algorithms an ID token may use. Symmetric (`HS*`) and `none` are refused:
/// a client secret must never be able to mint identities.
const ALLOWED_ALGORITHMS: [Algorithm; 9] = [
    Algorithm::RS256,
    Algorithm::RS384,
    Algorithm::RS512,
    Algorithm::PS256,
    Algorithm::PS384,
    Algorithm::PS512,
    Algorithm::ES256,
    Algorithm::ES384,
    Algorithm::EdDSA,
];
/// Clock skew tolerated between the issuer and this host, in seconds.
pub const CLOCK_LEEWAY_SECS: u64 = 60;
/// The longest lifetime (`exp - iat`) an accepted ID token may claim.
pub const MAX_TOKEN_LIFETIME_SECS: u64 = 24 * 60 * 60;
/// Authentication attempts one session may make.
pub const MAX_SESSION_ATTEMPTS: u8 = 5;
/// Authentication attempts of not yet authenticated sessions, host-wide, per minute.
pub const MAX_ATTEMPTS_PER_MINUTE: u32 = 120;
/// Sessions whose authentication state the host tracks at once.
const MAX_TRACKED_SESSIONS: usize = 4096;
/// How long an unused session entry is kept before it may be pruned.
const SESSION_IDLE_SECS: u64 = 600;
/// How often the remote JWKS is refreshed, and how soon an unknown key may refresh it.
const KEYS_MAX_AGE: Duration = Duration::from_secs(3600);
const KEYS_RETRY: Duration = Duration::from_secs(60);
const FETCH_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_DOCUMENT_BYTES: usize = 256 * 1024;

/// Why an ID token or session was refused. The message never contains the token.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AuthError {
    Malformed,
    Algorithm,
    UnknownKey,
    Signature,
    Issuer,
    Audience,
    Expired,
    NotYetValid,
    Lifetime,
    KeysUnavailable,
}

impl std::fmt::Display for AuthError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::Malformed => "malformed ID token",
            Self::Algorithm => "ID token algorithm not accepted",
            Self::UnknownKey => "ID token signed by an unknown key",
            Self::Signature => "ID token signature invalid",
            Self::Issuer => "ID token from another issuer",
            Self::Audience => "ID token for another world",
            Self::Expired => "ID token expired",
            Self::NotYetValid => "ID token not yet valid",
            Self::Lifetime => "ID token lifetime too long",
            Self::KeysUnavailable => "identity provider keys unavailable",
        })
    }
}

/// The deployment's OpenID Connect issuer and the audience its tokens must name.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OidcSettings {
    /// The issuer identifier, exactly as tokens carry it in `iss` (HTTPS).
    pub issuer: String,
    /// This world's client ID: tokens for other clients or worlds are refused.
    pub audience: String,
    /// The JWKS location; `None` reads it from the issuer's discovery document.
    pub jwks_uri: Option<String>,
}

impl OidcSettings {
    /// Checks the settings: an HTTPS issuer and JWKS, a non-empty audience.
    pub fn validate(&self) -> Result<(), String> {
        https(&self.issuer, "MMORPG_OIDC_ISSUER")?;
        AccountId::new(self.issuer.clone(), "x").map_err(|error| error.to_string())?;
        if self.audience.is_empty() || self.audience.len() > 256 {
            return Err("MMORPG_OIDC_AUDIENCE must name this world's client ID".into());
        }
        if let Some(uri) = &self.jwks_uri {
            https(uri, "MMORPG_OIDC_JWKS_URI")?;
        }
        Ok(())
    }
}

fn https(value: &str, name: &str) -> Result<(), String> {
    match url::Url::parse(value) {
        Ok(url) if url.scheme() == "https" && url.host().is_some() => Ok(()),
        _ => Err(format!("{name} must be an https:// URL")),
    }
}

/// A verified ID token's principal and validity.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Principal {
    pub account: AccountId,
    /// `iat`, Unix seconds: revocation refuses credentials issued at or before a time.
    pub issued_at: u64,
    /// `exp`, Unix seconds: the binding allows new admissions until then.
    pub expires_at: u64,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Audience {
    One(String),
    Many(Vec<String>),
}

#[derive(Deserialize)]
struct Claims {
    iss: String,
    sub: String,
    aud: Audience,
    exp: u64,
    iat: u64,
    nbf: Option<u64>,
    azp: Option<String>,
}

struct KeyCache {
    keys: JwkSet,
    fetched: Option<Instant>,
    attempted: Option<Instant>,
}

struct Remote {
    http: reqwest::Client,
    jwks_uri: Mutex<Option<String>>,
    runtime: tokio::runtime::Handle,
}

/// Verifies OpenID Connect ID tokens of one issuer and audience.
pub struct IdTokenVerifier {
    settings: OidcSettings,
    cache: RwLock<KeyCache>,
    remote: Option<Remote>,
}

impl IdTokenVerifier {
    /// A verifier over a fixed key set (tests and offline tools).
    #[must_use]
    pub fn with_keys(settings: OidcSettings, keys: JwkSet) -> Self {
        Self {
            settings,
            cache: RwLock::new(KeyCache {
                keys,
                fetched: Some(Instant::now()),
                attempted: None,
            }),
            remote: None,
        }
    }

    /// A verifier that fetches the issuer's JWKS over HTTPS and refreshes it hourly and
    /// when a token names an unknown key (at most once a minute). Blocking verification
    /// waits on `runtime` for a fetch; call it from a blocking worker.
    pub fn remote(settings: OidcSettings, runtime: tokio::runtime::Handle) -> Result<Self, String> {
        settings.validate()?;
        if rustls::crypto::CryptoProvider::get_default().is_none() {
            // Another caller may install one concurrently; keep it.
            let _ = rustls::crypto::ring::default_provider().install_default();
        }
        let http = reqwest::Client::builder()
            .timeout(FETCH_TIMEOUT)
            .redirect(reqwest::redirect::Policy::none())
            .https_only(true)
            .build()
            .map_err(|_| "identity provider HTTP client unavailable".to_string())?;
        Ok(Self {
            remote: Some(Remote {
                http,
                jwks_uri: Mutex::new(settings.jwks_uri.clone()),
                runtime,
            }),
            settings,
            cache: RwLock::new(KeyCache {
                keys: JwkSet { keys: Vec::new() },
                fetched: None,
                attempted: None,
            }),
        })
    }

    /// Fetches the key set now, reporting why it failed.
    pub async fn refresh(&self) -> Result<usize, String> {
        let remote = self.remote.as_ref().ok_or("fixed key set")?;
        if let Ok(mut cache) = self.cache.write() {
            cache.attempted = Some(Instant::now());
        }
        let keys = fetch_keys(&self.settings, remote).await?;
        let count = keys.keys.len();
        let mut cache = self.cache.write().map_err(|_| "key cache poisoned")?;
        cache.keys = keys;
        cache.fetched = Some(Instant::now());
        Ok(count)
    }

    fn key(&self, kid: Option<&str>) -> Result<Jwk, AuthError> {
        let find = |cache: &KeyCache| -> Option<Jwk> {
            match kid {
                Some(kid) => cache.keys.find(kid).cloned(),
                // A token without `kid` is accepted only from an issuer with one key.
                None => match cache.keys.keys.as_slice() {
                    [only] => Some(only.clone()),
                    _ => None,
                },
            }
        };
        let (found, stale, may_retry) = {
            let cache = self.cache.read().map_err(|_| AuthError::KeysUnavailable)?;
            (
                find(&cache),
                cache.fetched.is_none_or(|at| at.elapsed() > KEYS_MAX_AGE),
                cache.attempted.is_none_or(|at| at.elapsed() > KEYS_RETRY),
            )
        };
        if let Some(remote) = &self.remote
            && (found.is_none() || stale)
            && may_retry
        {
            // A failed refresh keeps the previous keys (and the token's verdict on them).
            let _ = remote.runtime.block_on(self.refresh());
            let cache = self.cache.read().map_err(|_| AuthError::KeysUnavailable)?;
            if cache.fetched.is_none() {
                return Err(AuthError::KeysUnavailable);
            }
            return find(&cache).ok_or(AuthError::UnknownKey);
        }
        found.ok_or(AuthError::UnknownKey)
    }

    /// Verifies `token` at `now` (Unix seconds): signature by a current issuer key,
    /// issuer, audience (and `azp` when several), expiry, not-before and issue time
    /// within [`CLOCK_LEEWAY_SECS`], and a lifetime of at most [`MAX_TOKEN_LIFETIME_SECS`].
    pub fn verify(&self, token: &str, now: u64) -> Result<Principal, AuthError> {
        let header = jsonwebtoken::decode_header(token).map_err(|_| AuthError::Malformed)?;
        if !ALLOWED_ALGORITHMS.contains(&header.alg) {
            return Err(AuthError::Algorithm);
        }
        let jwk = self.key(header.kid.as_deref())?;
        if jwk.common.public_key_use == Some(PublicKeyUse::Encryption) {
            return Err(AuthError::UnknownKey);
        }
        if let Some(declared) = &jwk.common.key_algorithm
            && serde_json::to_value(declared).ok() != serde_json::to_value(header.alg).ok()
        {
            return Err(AuthError::Algorithm);
        }
        let key = DecodingKey::from_jwk(&jwk).map_err(|_| AuthError::UnknownKey)?;
        if key.family() != header.alg.family() {
            return Err(AuthError::Algorithm);
        }
        // The signature only; every claim is checked below against the injected clock.
        let mut validation = Validation::new(header.alg);
        validation.validate_exp = false;
        validation.validate_nbf = false;
        validation.validate_aud = false;
        validation.required_spec_claims.clear();
        let claims = jsonwebtoken::decode::<Claims>(token, &key, &validation)
            .map_err(|error| match error.kind() {
                jsonwebtoken::errors::ErrorKind::InvalidSignature => AuthError::Signature,
                jsonwebtoken::errors::ErrorKind::InvalidAlgorithm => AuthError::Algorithm,
                _ => AuthError::Malformed,
            })?
            .claims;
        if claims.iss != self.settings.issuer {
            return Err(AuthError::Issuer);
        }
        let audience = &self.settings.audience;
        let audience_ok = match &claims.aud {
            Audience::One(one) => one == audience,
            Audience::Many(many) => {
                many.contains(audience)
                    && (many.len() == 1 || claims.azp.as_ref() == Some(audience))
            }
        };
        if !audience_ok {
            return Err(AuthError::Audience);
        }
        if now > claims.exp.saturating_add(CLOCK_LEEWAY_SECS) {
            return Err(AuthError::Expired);
        }
        if claims.iat > now.saturating_add(CLOCK_LEEWAY_SECS)
            || claims
                .nbf
                .is_some_and(|nbf| nbf > now.saturating_add(CLOCK_LEEWAY_SECS))
        {
            return Err(AuthError::NotYetValid);
        }
        if claims.exp < claims.iat || claims.exp - claims.iat > MAX_TOKEN_LIFETIME_SECS {
            return Err(AuthError::Lifetime);
        }
        let account = AccountId::new(claims.iss, claims.sub).map_err(|_| AuthError::Malformed)?;
        Ok(Principal {
            account,
            issued_at: claims.iat,
            expires_at: claims.exp,
        })
    }
}

async fn fetch_json<T: serde::de::DeserializeOwned>(
    http: &reqwest::Client,
    uri: &str,
) -> Result<T, String> {
    let response = http
        .get(uri)
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|error| format!("fetching {uri} failed: {error}"))?;
    if response
        .content_length()
        .is_some_and(|length| length > MAX_DOCUMENT_BYTES as u64)
    {
        return Err(format!("{uri} is too large"));
    }
    let body = response
        .bytes()
        .await
        .map_err(|error| format!("reading {uri} failed: {error}"))?;
    if body.len() > MAX_DOCUMENT_BYTES {
        return Err(format!("{uri} is too large"));
    }
    serde_json::from_slice(&body).map_err(|error| format!("{uri} is not valid: {error}"))
}

async fn fetch_keys(settings: &OidcSettings, remote: &Remote) -> Result<JwkSet, String> {
    let known = remote.jwks_uri.lock().map_err(|_| "poisoned")?.clone();
    let jwks_uri = match known {
        Some(uri) => uri,
        None => {
            #[derive(Deserialize)]
            struct Discovery {
                issuer: String,
                jwks_uri: String,
            }
            let uri = format!(
                "{}/.well-known/openid-configuration",
                settings.issuer.trim_end_matches('/')
            );
            let discovery: Discovery = fetch_json(&remote.http, &uri).await?;
            if discovery.issuer != settings.issuer {
                return Err("the discovery document names another issuer".into());
            }
            https(&discovery.jwks_uri, "the discovered jwks_uri")?;
            *remote.jwks_uri.lock().map_err(|_| "poisoned")? = Some(discovery.jwks_uri.clone());
            discovery.jwks_uri
        }
    };
    fetch_json(&remote.http, &jwks_uri).await
}

/// A session's authentication state.
#[derive(Default)]
struct Binding {
    principal: Option<Principal>,
    attempts: u8,
    last_seen: u64,
}

#[derive(Default)]
struct Sessions {
    bindings: BTreeMap<(MatchId, PlayerId), Binding>,
    window_minute: u64,
    window_attempts: u32,
}

/// The production admission path: verified principals, their server-owned rosters and
/// the per-session bindings between them.
pub struct AccountAdmission {
    verifier: IdTokenVerifier,
    roster: Mutex<Box<dyn AccountRoster + Send>>,
    sessions: Mutex<Sessions>,
    clock: Arc<dyn Fn() -> u64 + Send + Sync>,
}

/// Unix seconds now.
#[must_use]
pub fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

fn refuse(message: impl Into<String>) -> ControlServiceError {
    ControlServiceError::new(message)
}

fn roster_error(error: RosterError) -> ControlServiceError {
    match error {
        RosterError::Full | RosterError::Taken | RosterError::Invalid(_) => {
            refuse(error.to_string())
        }
        RosterError::Store(_) => refuse("account storage unavailable"),
    }
}

impl AccountAdmission {
    pub fn new(
        verifier: IdTokenVerifier,
        roster: Box<dyn AccountRoster + Send>,
        clock: Arc<dyn Fn() -> u64 + Send + Sync>,
    ) -> Self {
        Self {
            verifier,
            roster: Mutex::new(roster),
            sessions: Mutex::new(Sessions::default()),
            clock,
        }
    }

    fn roster(
        &self,
    ) -> Result<std::sync::MutexGuard<'_, Box<dyn AccountRoster + Send>>, ControlServiceError> {
        self.roster
            .lock()
            .map_err(|_| refuse("account storage unavailable"))
    }

    /// Verifies the token, binds the session to its account and lists its roster.
    fn authenticate(
        &self,
        id: &MatchId,
        context: ControlContext,
        token: &[u8],
    ) -> Result<Vec<u8>, ControlServiceError> {
        let now = (self.clock)();
        let key = (id.clone(), context.player_id);
        {
            let mut sessions = self.sessions.lock().map_err(|_| refuse("unavailable"))?;
            if !sessions.bindings.contains_key(&key)
                && sessions.bindings.len() >= MAX_TRACKED_SESSIONS
            {
                sessions
                    .bindings
                    .retain(|_, binding| now.saturating_sub(binding.last_seen) < SESSION_IDLE_SECS);
                if sessions.bindings.len() >= MAX_TRACKED_SESSIONS {
                    return Err(refuse("authentication busy; retry later"));
                }
            }
            let minute = now / 60;
            if sessions.window_minute != minute {
                sessions.window_minute = minute;
                sessions.window_attempts = 0;
            }
            let unauthenticated = sessions
                .bindings
                .get(&key)
                .is_none_or(|binding| binding.principal.is_none());
            if unauthenticated && sessions.window_attempts >= MAX_ATTEMPTS_PER_MINUTE {
                return Err(refuse("authentication busy; retry later"));
            }
            let binding = sessions.bindings.entry(key.clone()).or_default();
            if binding.attempts >= MAX_SESSION_ATTEMPTS {
                return Err(refuse("too many authentication attempts; reconnect"));
            }
            binding.attempts += 1;
            binding.last_seen = now;
            if unauthenticated {
                sessions.window_attempts += 1;
            }
        }
        let token = wire::decode_authenticate(token).map_err(|_| refuse("malformed ID token"))?;
        let principal = self
            .verifier
            .verify(token, now)
            .map_err(|error| refuse(error.to_string()))?;
        let mut roster = self.roster()?;
        if !roster
            .status(&principal.account)
            .map_err(roster_error)?
            .admits(principal.issued_at)
        {
            return Err(refuse("account access revoked"));
        }
        {
            let mut sessions = self.sessions.lock().map_err(|_| refuse("unavailable"))?;
            let binding = sessions.bindings.entry(key).or_default();
            if binding
                .principal
                .as_ref()
                .is_some_and(|bound| bound.account != principal.account)
            {
                return Err(refuse("this session belongs to another account"));
            }
            binding.principal = Some(principal.clone());
        }
        let characters = roster
            .characters(&principal.account)
            .map_err(roster_error)?;
        wire::encode_roster(
            &characters
                .into_iter()
                .map(|character| RosterEntry {
                    character_id: character.character_id,
                    class: character.class,
                    level: character.level,
                })
                .collect::<Vec<_>>(),
        )
        .map_err(|error| refuse(error.to_string()))
    }

    /// The session's account, while its token is valid and the account is not revoked.
    fn authorized(
        &self,
        id: &MatchId,
        context: ControlContext,
        roster: &mut dyn AccountRoster,
    ) -> Result<AccountId, ControlServiceError> {
        let now = (self.clock)();
        let principal = {
            let mut sessions = self.sessions.lock().map_err(|_| refuse("unavailable"))?;
            let Some(Binding {
                principal: Some(principal),
                last_seen,
                ..
            }) = sessions.bindings.get_mut(&(id.clone(), context.player_id))
            else {
                return Err(refuse("authenticate with your account first"));
            };
            *last_seen = now;
            principal.clone()
        };
        if now > principal.expires_at.saturating_add(CLOCK_LEEWAY_SECS) {
            return Err(refuse("account authentication expired; authenticate again"));
        }
        if !roster
            .status(&principal.account)
            .map_err(roster_error)?
            .admits(principal.issued_at)
        {
            return Err(refuse("account access revoked"));
        }
        Ok(principal.account)
    }

    fn create(
        &self,
        id: &MatchId,
        context: ControlContext,
        body: &[u8],
    ) -> Result<Vec<u8>, ControlServiceError> {
        let class = wire::decode_create(body).map_err(|error| refuse(error.to_string()))?;
        let mut roster = self.roster()?;
        let account = self.authorized(id, context, roster.as_mut())?;
        // Server-assigned: the client never chooses a durable character ID.
        for _ in 0..3 {
            let character = random_character_id()?;
            match roster.create(&account, &character, class) {
                Ok(()) => return Ok(wire::encode_created(&character)),
                Err(RosterError::Taken) => {}
                Err(error) => return Err(roster_error(error)),
            }
        }
        Err(refuse("could not assign a character ID"))
    }

    /// Admits a claim only for a character of the session's account, of its class.
    fn check_claim(
        &self,
        id: &MatchId,
        context: ControlContext,
        claim: &[u8],
    ) -> Result<(), ControlServiceError> {
        let (class, character): (ClassChoice, CharacterId) =
            crate::decode_character_claim(claim).map_err(refuse)?;
        let mut roster = self.roster()?;
        let account = self.authorized(id, context, roster.as_mut())?;
        match roster.owner(&character).map_err(roster_error)? {
            // Both refusals read alike: another account's ID reveals nothing.
            Some((owner, _)) if owner != account => Err(refuse("not a character of this account")),
            None => Err(refuse("not a character of this account")),
            Some((_, owned)) if owned != class => {
                Err(refuse("the character's class does not match"))
            }
            Some(_) => Ok(()),
        }
    }
}

/// `settings`' verifier with the issuer's keys over HTTPS. Unavailable keys do not stop
/// `service`; its `requests` fail closed until a refresh loads them.
#[cfg(feature = "postgres")]
pub async fn connect_verifier(
    settings: OidcSettings,
    service: &str,
    requests: &str,
) -> Result<IdTokenVerifier, String> {
    let issuer = settings.issuer.clone();
    let verifier = IdTokenVerifier::remote(settings, tokio::runtime::Handle::current())?;
    match verifier.refresh().await {
        Ok(keys) => eprintln!("{service}: {keys} signing keys from {issuer}."),
        Err(error) => eprintln!(
            "{service}: signing keys unavailable ({error}); {requests} fail until they load."
        ),
    }
    Ok(verifier)
}

/// The production admission of a durable host: the issuer's keys over HTTPS and the
/// rosters in the character database at `database_url`.
#[cfg(feature = "postgres")]
pub async fn connect(
    settings: OidcSettings,
    database_url: String,
    timeout: Duration,
) -> Result<AccountAdmission, String> {
    let verifier = connect_verifier(settings, "Account authentication", "sign-ins").await?;
    let roster = tokio::task::spawn_blocking(move || {
        mmorpg_characters::PostgresRoster::connect(&database_url, timeout)
    })
    .await
    .map_err(|error| error.to_string())?
    .map_err(|error| format!("account rosters unavailable: {error}"))?;
    Ok(AccountAdmission::new(
        verifier,
        Box::new(roster),
        Arc::new(unix_now),
    ))
}

/// The operator's account commands (`mmorpg-zone-host --account …`, #1354) against the
/// character database at `database_url`: `status`, `characters`, `revoke` (refuses every
/// credential issued until now), `block` and `unblock`. Returns the line to print.
#[cfg(feature = "postgres")]
pub fn account_command(
    database_url: &str,
    command: &str,
    issuer: &str,
    subject: &str,
) -> Result<String, String> {
    let account = AccountId::new(issuer, subject).map_err(|error| error.to_string())?;
    let mut roster = mmorpg_characters::PostgresRoster::connect(database_url, FETCH_TIMEOUT)
        .map_err(|error| error.to_string())?;
    let mut status = roster.status(&account).map_err(|error| error.to_string())?;
    match command {
        "status" => {}
        "characters" => {
            let characters = roster
                .characters(&account)
                .map_err(|error| error.to_string())?;
            return Ok(serde_json::json!(
                characters
                    .iter()
                    .map(|character| serde_json::json!({
                        "character": character.character_id.as_str(),
                        "appearance": character.class.appearance(),
                        "level": character.level,
                    }))
                    .collect::<Vec<_>>()
            )
            .to_string());
        }
        "revoke" => status.revoked_before = Some(unix_now()),
        "block" => status.blocked = true,
        "unblock" => status.blocked = false,
        _ => return Err(format!("unknown account command {command:?}")),
    }
    if command != "status" {
        roster
            .set_status(&account, status)
            .map_err(|error| error.to_string())?;
    }
    Ok(serde_json::json!({
        "blocked": status.blocked,
        "revoked_before": status.revoked_before,
    })
    .to_string())
}

fn random_character_id() -> Result<CharacterId, ControlServiceError> {
    let mut bytes = [0_u8; 12];
    getrandom::fill(&mut bytes).map_err(|_| refuse("randomness unavailable"))?;
    CharacterId::new(format!("a-{}", crate::guest_access::hex(&bytes)))
        .map_err(|_| refuse("could not assign a character ID"))
}

/// Character control behind account authentication. Without accounts it passes
/// everything through, so a host's control type is the same either way.
#[derive(Clone)]
pub(crate) struct AccountControl<C> {
    inner: C,
    accounts: Option<Arc<AccountAdmission>>,
}

impl<C> AccountControl<C> {
    pub fn new(inner: C, accounts: Option<Arc<AccountAdmission>>) -> Self {
        Self { inner, accounts }
    }
}

impl<C: MatchControlService> MatchControlService for AccountControl<C> {
    fn handle(
        &self,
        id: &MatchId,
        context: ControlContext,
        payload: &[u8],
    ) -> Result<Vec<u8>, ControlServiceError> {
        let Some(accounts) = &self.accounts else {
            return self.inner.handle(id, context, payload);
        };
        match payload {
            [1, 0] => Ok(wire::ACCOUNT_SERVICE.to_vec()),
            [1, wire::AUTHENTICATE, token @ ..] => accounts.authenticate(id, context, token),
            [1, wire::CREATE, body @ ..] => accounts.create(id, context, body),
            [1, 1, claim @ ..] => {
                accounts.check_claim(id, context, claim)?;
                self.inner.handle(id, context, payload)
            }
            [1, 3, ..] => Err(refuse("owner claims are unavailable on an account host")),
            // Logout, parties and every other request keep their own rules.
            _ => self.inner.handle(id, context, payload),
        }
    }
}

#[cfg(test)]
#[path = "accounts_tests.rs"]
mod tests;
