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

use std::sync::Arc;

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

/// Accepts exactly one certificate as the server's, still checking the handshake's
/// signatures with it.
#[derive(Debug)]
struct Pinned {
    certificate: rustls::pki_types::CertificateDer<'static>,
    provider: Arc<rustls::crypto::CryptoProvider>,
}

impl rustls::client::danger::ServerCertVerifier for Pinned {
    fn verify_server_cert(
        &self,
        end_entity: &rustls::pki_types::CertificateDer<'_>,
        _intermediates: &[rustls::pki_types::CertificateDer<'_>],
        _server_name: &rustls::pki_types::ServerName<'_>,
        _ocsp_response: &[u8],
        _now: rustls::pki_types::UnixTime,
    ) -> Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        if end_entity.as_ref() == self.certificate.as_ref() {
            Ok(rustls::client::danger::ServerCertVerified::assertion())
        } else {
            Err(rustls::Error::InvalidCertificate(
                rustls::CertificateError::UnknownIssuer,
            ))
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        certificate: &rustls::pki_types::CertificateDer<'_>,
        signature: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(
            message,
            certificate,
            signature,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        certificate: &rustls::pki_types::CertificateDer<'_>,
        signature: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(
            message,
            certificate,
            signature,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}

/// A client of one route service.
#[derive(Clone)]
pub struct RouteClient {
    http: reqwest::Client,
    endpoint: String,
}

impl RouteClient {
    /// A client of the service at `directory` (`https://host:port`). With `pinned_pem` it
    /// trusts exactly that certificate (a development service's self-signed one, as the
    /// clients pin a zone host's with `--certificate`); otherwise the system's authorities.
    pub fn new(directory: &str, pinned_pem: Option<&[u8]>) -> Result<Self, String> {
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
        if let Some(pem) = pinned_pem {
            use rustls::pki_types::{CertificateDer, pem::PemObject};
            let certificate = CertificateDer::from_pem_slice(pem)
                .map_err(|_| "the route service certificate is not PEM")?;
            let provider = Arc::new(rustls::crypto::ring::default_provider());
            let mut tls = rustls::ClientConfig::builder_with_provider(Arc::clone(&provider))
                .with_safe_default_protocol_versions()
                .map_err(|error| error.to_string())?
                .dangerous()
                .with_custom_certificate_verifier(Arc::new(Pinned {
                    certificate,
                    provider,
                }))
                .with_no_client_auth();
            tls.alpn_protocols = vec![b"http/1.1".to_vec()];
            builder = builder.tls_backend_preconfigured(tls);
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
