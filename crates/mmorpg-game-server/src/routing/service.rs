//! The route service (#1356, TECH-006/007, ADR 0018): the global backend's routing module.
//!
//! `POST /v1/route` with `{"character": ID | null}` answers the published route to the
//! character's authoritative zone (the zone holding its lease, else the zone it was saved
//! in; a character never saved, or none named, starts in the world's starting zone):
//!
//! 1. **Authorization.** On an account world the request carries the player's OpenID Connect
//!    ID token (`Authorization: Bearer`), verified as zone hosts verify it (ADR 0017); the
//!    account's standing must admit the token and the server-owned roster must own the
//!    character. A trusted-LAN fleet, whose hosts accept unauthenticated claims anyway, may
//!    run the service without accounts, on a private network only.
//! 2. **Place.** The committed character record, read through the read-only routing login.
//! 3. **Route.** The zone's routing facts, resolved by `mmorpg-control-plane::routing`.
//!
//! Every refusal is an answer, never a guess: no other host, older epoch or replacement
//! character. The service holds no gameplay, grant or character authority and proxies
//! nothing; clients connect to the zone host directly.

use std::convert::Infallible;
use std::future::Future;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use http_body_util::{BodyExt, Full, Limited};
use hyper::body::{Bytes, Incoming};
use hyper::{Method, Request, Response, StatusCode};
use mmorpg_characters::{AccountRoster, CharacterStore, PostgresEntries, PostgresRoster};
use mmorpg_control_plane::routing::postgres::PostgresRoutes;
use mmorpg_control_plane::routing::{CharacterPlace, resolve_character};
use mmorpg_core::{CharacterId, ZoneId};
use tokio::net::TcpListener;

use super::{ROUTE_PATH, RouteAnswer, RouteErrorBody, RouteRequest};
use crate::accounts::{IdTokenVerifier, unix_now};

/// The largest request body accepted.
const MAX_BODY_BYTES: usize = 4 * 1024;
/// Connections served at once; more wait for the listener.
const MAX_CONNECTIONS: usize = 256;
/// How long one connection may take, including the TLS handshake.
const CONNECTION_TIMEOUT: Duration = Duration::from_secs(10);
/// Route requests answered per minute, service-wide; more are refused to retry later.
pub const MAX_REQUESTS_PER_MINUTE: u64 = 6_000;

/// Who may ask for routes.
pub enum RouteAuthorization {
    /// Players sign in with the world's issuer; a route is answered only for the account's
    /// own characters.
    Accounts(Arc<IdTokenVerifier>),
    /// A trusted-LAN fleet without accounts: any character, as its hosts' claims allow.
    TrustedLan,
}

/// The route service's configuration.
pub struct RouteServiceConfig {
    /// The read-only routing login (`mmorpg_zone_routes`) on the directory's database.
    pub database_url: String,
    /// Bounds connecting and every statement.
    pub timeout: Duration,
    /// Where a character never saved starts.
    pub start_zone: ZoneId,
    pub authorization: RouteAuthorization,
}

/// A refusal: HTTP status and body.
#[derive(Debug)]
pub struct Refusal {
    pub status: StatusCode,
    pub body: RouteErrorBody,
}

fn refusal(status: StatusCode, error: &str, retry: bool, message: impl Into<String>) -> Refusal {
    Refusal {
        status,
        body: RouteErrorBody {
            error: error.into(),
            retry,
            message: message.into(),
        },
    }
}

fn unavailable() -> Refusal {
    refusal(
        StatusCode::SERVICE_UNAVAILABLE,
        "directory-unavailable",
        true,
        "the directory cannot be read now",
    )
}

/// The blocking database clients; dropped off the async runtime.
struct Databases {
    routes: PostgresRoutes,
    characters: CharacterStore<PostgresEntries>,
    roster: Option<PostgresRoster>,
}

struct OffRuntime(Option<Databases>);
impl Drop for OffRuntime {
    fn drop(&mut self) {
        if let Some(databases) = self.0.take() {
            let _ = std::thread::spawn(move || drop(databases)).join();
        }
    }
}

/// The route service's state.
pub struct RouteService {
    databases: Mutex<OffRuntime>,
    database_url: String,
    timeout: Duration,
    start_zone: ZoneId,
    authorization: RouteAuthorization,
    window: AtomicU64,
}

impl RouteService {
    /// Connects to the directory and character databases. Blocking.
    pub fn connect(config: RouteServiceConfig) -> Result<Self, String> {
        let databases = connect_databases(
            &config.database_url,
            config.timeout,
            matches!(config.authorization, RouteAuthorization::Accounts(_)),
        )?;
        Ok(Self {
            databases: Mutex::new(OffRuntime(Some(databases))),
            database_url: config.database_url,
            timeout: config.timeout,
            start_zone: config.start_zone,
            authorization: config.authorization,
            window: AtomicU64::new(0),
        })
    }

    /// Answers one route request. Blocking: call it from a blocking worker.
    pub fn route(
        &self,
        token: Option<&str>,
        request: &RouteRequest,
    ) -> Result<RouteAnswer, Refusal> {
        if !self.admit_request() {
            return Err(refusal(
                StatusCode::TOO_MANY_REQUESTS,
                "busy",
                true,
                "too many route requests; ask again shortly",
            ));
        }
        let character = request
            .character
            .as_deref()
            .map(CharacterId::new)
            .transpose()
            .map_err(|_| {
                refusal(
                    StatusCode::BAD_REQUEST,
                    "invalid-character",
                    false,
                    "invalid character ID",
                )
            })?;
        let mut guard = self.databases.lock().map_err(|_| unavailable())?;
        if guard.0.is_none() {
            guard.0 = Some(
                connect_databases(
                    &self.database_url,
                    self.timeout,
                    matches!(self.authorization, RouteAuthorization::Accounts(_)),
                )
                .map_err(|_| unavailable())?,
            );
        }
        let databases = guard.0.as_mut().ok_or_else(unavailable)?;
        let answer = self.route_with(databases, token, character.as_ref());
        if matches!(&answer, Err(refused) if refused.body.error == "directory-unavailable") {
            // Reconnect on the next request.
            let failed = guard.0.take();
            std::thread::spawn(move || drop(failed));
        }
        answer
    }

    fn route_with(
        &self,
        databases: &mut Databases,
        token: Option<&str>,
        character: Option<&CharacterId>,
    ) -> Result<RouteAnswer, Refusal> {
        if let RouteAuthorization::Accounts(verifier) = &self.authorization {
            let token = token.ok_or_else(|| {
                refusal(
                    StatusCode::UNAUTHORIZED,
                    "unauthenticated",
                    false,
                    "sign in first",
                )
            })?;
            let principal = verifier.verify(token, unix_now()).map_err(|error| {
                refusal(
                    StatusCode::UNAUTHORIZED,
                    "unauthenticated",
                    false,
                    error.to_string(),
                )
            })?;
            let roster = databases.roster.as_mut().ok_or_else(unavailable)?;
            let status = roster
                .status(&principal.account)
                .map_err(|_| unavailable())?;
            if !status.admits(principal.issued_at) {
                return Err(refusal(
                    StatusCode::FORBIDDEN,
                    "account-refused",
                    false,
                    "this sign-in is revoked or the account is blocked",
                ));
            }
            if let Some(character) = character {
                let owner = roster.owner(character).map_err(|_| unavailable())?;
                if owner.is_none_or(|(account, _)| account != principal.account) {
                    return Err(refusal(
                        StatusCode::FORBIDDEN,
                        "not-your-character",
                        false,
                        "the account does not own this character",
                    ));
                }
            }
        }
        let place = match character {
            Some(id) => match databases
                .characters
                .committed(id)
                .map_err(|_| unavailable())?
            {
                Some(committed) => match committed.leased_by {
                    Some(holder) => CharacterPlace {
                        zone_id: holder.zone_id,
                        lease_epoch: Some(holder.zone_epoch),
                    },
                    None => CharacterPlace {
                        zone_id: committed.record.location.zone_id,
                        lease_epoch: None,
                    },
                },
                None => self.start(),
            },
            None => self.start(),
        };
        let facts = databases
            .routes
            .facts(place.zone_id)
            .map_err(|_| unavailable())?;
        let route = resolve_character(place, &facts).map_err(|refused| {
            refusal(
                StatusCode::SERVICE_UNAVAILABLE,
                refused.code(),
                true,
                format!("zone {}: {refused}", place.zone_id.get()),
            )
        })?;
        Ok(RouteAnswer {
            zone: route.zone_id.get(),
            url: route.session_url,
            epoch: route.epoch,
            host: route.host_id.as_str().to_owned(),
            valid_until_ms: route.valid_until_ms,
        })
    }

    const fn start(&self) -> CharacterPlace {
        CharacterPlace {
            zone_id: self.start_zone,
            lease_epoch: None,
        }
    }

    fn admit_request(&self) -> bool {
        let minute = unix_now() / 60;
        // The high bits hold the minute, the low 24 the requests in it.
        let mut current = self.window.load(Ordering::Relaxed);
        loop {
            let (window, count) = (current >> 24, current & 0xff_ffff);
            let next = if window == minute {
                if count >= MAX_REQUESTS_PER_MINUTE {
                    return false;
                }
                current + 1
            } else {
                (minute << 24) | 1
            };
            match self
                .window
                .compare_exchange(current, next, Ordering::AcqRel, Ordering::Relaxed)
            {
                Ok(_) => return true,
                Err(actual) => current = actual,
            }
        }
    }
}

fn connect_databases(url: &str, timeout: Duration, accounts: bool) -> Result<Databases, String> {
    Ok(Databases {
        routes: PostgresRoutes::connect(url, timeout).map_err(|error| error.to_string())?,
        characters: CharacterStore::new(
            PostgresEntries::connect(url, timeout).map_err(|error| error.to_string())?,
        ),
        roster: if accounts {
            Some(PostgresRoster::connect(url, timeout).map_err(|error| error.to_string())?)
        } else {
            None
        },
    })
}

/// The TLS configuration from a certificate chain and private key in PEM files.
pub fn tls_config(
    certificate_pem: &Path,
    private_key_pem: &Path,
) -> Result<Arc<rustls::ServerConfig>, String> {
    use rustls::pki_types::pem::PemObject;
    use rustls::pki_types::{CertificateDer, PrivateKeyDer};
    let certificates = CertificateDer::pem_file_iter(certificate_pem)
        .and_then(Iterator::collect::<Result<Vec<_>, _>>)
        .map_err(|error| format!("route service certificate: {error}"))?;
    let key = PrivateKeyDer::from_pem_file(private_key_pem)
        .map_err(|error| format!("route service key: {error}"))?;
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let mut config = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|error| error.to_string())?
        .with_no_client_auth()
        .with_single_cert(certificates, key)
        .map_err(|error| format!("route service certificate: {error}"))?;
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    Ok(Arc::new(config))
}

/// Serves `service` over HTTPS on `listener` until `shutdown` completes.
pub async fn serve(
    listener: TcpListener,
    tls: Arc<rustls::ServerConfig>,
    service: Arc<RouteService>,
    shutdown: impl Future<Output = ()>,
) -> std::io::Result<()> {
    let acceptor = tokio_rustls::TlsAcceptor::from(tls);
    let slots = Arc::new(tokio::sync::Semaphore::new(MAX_CONNECTIONS));
    tokio::pin!(shutdown);
    loop {
        let permit = tokio::select! {
            () = &mut shutdown => return Ok(()),
            permit = Arc::clone(&slots).acquire_owned() => permit.map_err(std::io::Error::other)?,
        };
        let (stream, _) = tokio::select! {
            () = &mut shutdown => return Ok(()),
            accepted = listener.accept() => accepted?,
        };
        let acceptor = acceptor.clone();
        let service = Arc::clone(&service);
        tokio::spawn(async move {
            let _permit = permit;
            let _ = tokio::time::timeout(CONNECTION_TIMEOUT, async move {
                let Ok(stream) = acceptor.accept(stream).await else {
                    return;
                };
                let handler = hyper::service::service_fn(move |request| {
                    let service = Arc::clone(&service);
                    async move { Ok::<_, Infallible>(handle(service, request).await) }
                });
                let _ = hyper::server::conn::http1::Builder::new()
                    .serve_connection(hyper_util::rt::TokioIo::new(stream), handler)
                    .await;
            })
            .await;
        });
    }
}

fn json(status: StatusCode, body: &impl serde::Serialize) -> Response<Full<Bytes>> {
    let bytes = serde_json::to_vec(body).unwrap_or_default();
    let mut response = Response::new(Full::new(Bytes::from(bytes)));
    *response.status_mut() = status;
    response.headers_mut().insert(
        hyper::header::CONTENT_TYPE,
        hyper::header::HeaderValue::from_static("application/json"),
    );
    response.headers_mut().insert(
        hyper::header::CACHE_CONTROL,
        hyper::header::HeaderValue::from_static("no-store"),
    );
    response
}

fn refused(refusal: &Refusal) -> Response<Full<Bytes>> {
    json(refusal.status, &refusal.body)
}

async fn handle(service: Arc<RouteService>, request: Request<Incoming>) -> Response<Full<Bytes>> {
    match (request.method(), request.uri().path()) {
        (&Method::GET, "/healthz") => json(StatusCode::OK, &serde_json::json!({"live": true})),
        (&Method::POST, ROUTE_PATH) => {
            let token = match request.headers().get(hyper::header::AUTHORIZATION) {
                None => None,
                Some(value) => match value
                    .to_str()
                    .ok()
                    .and_then(|value| value.strip_prefix("Bearer "))
                    .filter(|token| !token.is_empty() && token.len() <= 16 * 1024)
                {
                    Some(token) => Some(token.to_owned()),
                    None => {
                        return refused(&refusal(
                            StatusCode::UNAUTHORIZED,
                            "unauthenticated",
                            false,
                            "malformed authorization",
                        ));
                    }
                },
            };
            let body = match Limited::new(request.into_body(), MAX_BODY_BYTES)
                .collect()
                .await
            {
                Ok(collected) => collected.to_bytes(),
                Err(_) => {
                    return refused(&refusal(
                        StatusCode::PAYLOAD_TOO_LARGE,
                        "invalid-request",
                        false,
                        "request too large",
                    ));
                }
            };
            let Ok(route_request) = serde_json::from_slice::<RouteRequest>(&body) else {
                return refused(&refusal(
                    StatusCode::BAD_REQUEST,
                    "invalid-request",
                    false,
                    "expected {\"character\": ID or null}",
                ));
            };
            match tokio::task::spawn_blocking(move || {
                service.route(token.as_deref(), &route_request)
            })
            .await
            {
                Ok(Ok(answer)) => json(StatusCode::OK, &answer),
                Ok(Err(refusal)) => refused(&refusal),
                Err(_) => refused(&unavailable()),
            }
        }
        _ => refused(&refusal(
            StatusCode::NOT_FOUND,
            "not-found",
            false,
            "POST /v1/route",
        )),
    }
}
