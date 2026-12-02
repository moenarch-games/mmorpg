//! Authorized global zone routing (#1356, TECH-006/007, ADR 0018).
//!
//! The **route service** (`mmorpg-zone-host --route-service`, [`service`]) is the global
//! backend's routing module: an authorized client asks it where its character is
//! authoritative and connects directly to that zone host's WebTransport route. It reads the
//! routing facts of `mmorpg-control-plane::routing` and the committed character records
//! of `mmorpg-characters` through a read-only login, and owns neither: it publishes nothing,
//! proxies no gameplay and never chooses a host the directory did not publish.
//!
//! Durable hosts take part through the [`publisher`]: a static placement per configured
//! zone, a registration with a bounded heartbeat, and a grant-fenced route per served zone,
//! withdrawn when the host stops.
//!
//! This module also holds the wire and the client ([`RouteClient`]) both the native client
//! and the tests use. A route is not a credential: the zone host still admits the session
//! (account sign-in, invitation or trusted-LAN claim) and fences the character's lease.

use mmorpg_core::CharacterId;
use serde::{Deserialize, Serialize};

#[cfg(feature = "postgres")]
pub mod publisher;
#[cfg(feature = "postgres")]
pub mod service;

/// The route request path.
pub const ROUTE_PATH: &str = "/v1/route";

/// `POST /v1/route`: the route to `character`'s authoritative zone, or with `None` to the
/// world's starting zone (where an account creates its first character).
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RouteRequest {
    pub character: Option<String>,
}

/// A published route: connect to `url`, which serves `zone` under grant `epoch` on `host`.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct RouteAnswer {
    pub zone: u32,
    pub url: String,
    pub epoch: u64,
    pub host: String,
    /// Directory UNIX milliseconds after which the answer proves nothing.
    pub valid_until_ms: u64,
}

/// A refused request: `error` is a stable code; `retry` says whether asking again later
/// may succeed (a zone between hosts, a host restarting) or not (authorization).
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct RouteErrorBody {
    pub error: String,
    pub retry: bool,
    pub message: String,
}

/// Why a client got no route.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RouteFailure {
    /// The service answered with a refusal.
    Refused(RouteErrorBody),
    /// The service could not be reached or answered something else.
    Unavailable(String),
}

impl RouteFailure {
    /// Whether resolving again later may succeed.
    #[must_use]
    pub fn retryable(&self) -> bool {
        match self {
            Self::Refused(body) => body.retry,
            Self::Unavailable(_) => true,
        }
    }
}

impl std::fmt::Display for RouteFailure {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Refused(body) => write!(formatter, "{} ({})", body.message, body.error),
            Self::Unavailable(message) => write!(formatter, "route service unavailable: {message}"),
        }
    }
}

impl std::error::Error for RouteFailure {}

/// A client of one route service.
#[derive(Clone)]
pub struct RouteClient {
    http: reqwest::Client,
    endpoint: String,
}

impl RouteClient {
    /// A client of the service at `directory` (`https://host:port`). `extra_root_pem`
    /// additionally trusts that certificate (a development service's self-signed one).
    pub fn new(directory: &str, extra_root_pem: Option<&[u8]>) -> Result<Self, String> {
        let base = url::Url::parse(directory)
            .ok()
            .filter(|url| {
                url.scheme() == "https"
                    && url.host().is_some()
                    && url.path() == "/"
                    && url.query().is_none()
            })
            .ok_or("the route service must be an https://host:port URL")?;
        if rustls::crypto::CryptoProvider::get_default().is_none() {
            // Another caller may install one concurrently; keep it.
            let _ = rustls::crypto::ring::default_provider().install_default();
        }
        let mut builder = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(10))
            .redirect(reqwest::redirect::Policy::none())
            .https_only(true);
        if let Some(pem) = extra_root_pem {
            builder = builder.add_root_certificate(
                reqwest::Certificate::from_pem(pem)
                    .map_err(|_| "the route service certificate is not PEM")?,
            );
        }
        Ok(Self {
            http: builder
                .build()
                .map_err(|_| "route service HTTP client unavailable".to_string())?,
            endpoint: format!("{}{}", base.as_str().trim_end_matches('/'), ROUTE_PATH),
        })
    }

    /// Asks for the route to `character` (or the starting zone), signed in with `token`
    /// when the service authenticates accounts.
    pub async fn resolve(
        &self,
        token: Option<&str>,
        character: Option<&CharacterId>,
    ) -> Result<RouteAnswer, RouteFailure> {
        let mut request = self.http.post(&self.endpoint).json(&RouteRequest {
            character: character.map(|id| id.as_str().to_owned()),
        });
        if let Some(token) = token {
            request = request.bearer_auth(token);
        }
        // Never echo the request (it carries the token) in an error.
        let response = request
            .send()
            .await
            .map_err(|_| RouteFailure::Unavailable("no answer".into()))?;
        let status = response.status();
        let body = response
            .bytes()
            .await
            .map_err(|_| RouteFailure::Unavailable("incomplete answer".into()))?;
        if status.is_success() {
            return serde_json::from_slice(&body)
                .map_err(|_| RouteFailure::Unavailable("malformed route".into()));
        }
        Err(serde_json::from_slice(&body).map_or_else(
            |_| RouteFailure::Unavailable(format!("HTTP {}", status.as_u16())),
            RouteFailure::Refused,
        ))
    }
}
