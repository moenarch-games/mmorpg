//! Reviewers signed in with their Moenarch account (ADR 0021).
//!
//! On moenarch.com the studio shares the host with the Moenarch account service, so a signed-in
//! browser sends the account service's `moenarch_session` cookie to the studio too. The studio
//! never reads that opaque token: it asks the account service, as its session contract
//! (moenarch.com `services/accounts/docs/session-contract.md`) prescribes, and keeps a positive
//! answer for at most 60 seconds. The verified account ID is the reviewer's subject under the
//! account service's URL as issuer, so a project lists Moenarch reviewers exactly like OpenID
//! Connect ones.
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

use axum::body::Bytes;
use axum::http::{Request, StatusCode, Uri, header};
use http_body_util::{BodyExt, Full, Limited};
use hyper_util::client::legacy::Client;
use hyper_util::client::legacy::connect::HttpConnector;
use hyper_util::rt::TokioExecutor;
use serde::Deserialize;

use crate::auth::Principal;
use crate::manifest::Sha256;

/// The account service's session cookie.
pub const SESSION_COOKIE: &str = "moenarch_session";
/// How long a verified session is trusted without asking again (the contract's maximum).
pub const CACHE_SECS: u64 = 60;
const MAX_TOKEN_BYTES: usize = 512;
const MAX_CACHED: usize = 4096;
const MAX_ANSWER_BYTES: usize = 64 * 1024;
const TIMEOUT: Duration = Duration::from_secs(5);

/// `[moenarch]`: reviewers sign in with their Moenarch account.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MoenarchConfig {
    /// The account service's public page (`https://moenarch.com/accounts/`). Reviewers sign in
    /// there, and the configuration lists them with it as `issuer` and their account ID as
    /// `subject`. Its origin is the only one cookie-authenticated writes are accepted from.
    pub accounts_url: String,
    /// The account service's verification endpoint on the private network
    /// (`http://127.0.0.1:8790/v1/sessions/verify`).
    pub verify_url: String,
}

impl MoenarchConfig {
    pub(crate) fn check(&self) -> Result<(), String> {
        let rest = self
            .accounts_url
            .strip_prefix("https://")
            .ok_or("moenarch.accounts_url must be an https:// URL")?;
        let host = rest.split('/').next().unwrap_or_default();
        if host.is_empty() || !self.accounts_url.ends_with('/') {
            return Err("moenarch.accounts_url must be an https:// URL ending in /".into());
        }
        if !self.verify_url.starts_with("http://") {
            return Err(
                "moenarch.verify_url must be the account service's private http:// endpoint".into(),
            );
        }
        Ok(())
    }

    /// The origin of the account service, which the studio shares (`https://moenarch.com`).
    #[must_use]
    pub fn origin(&self) -> &str {
        let host_end = "https://".len()
            + self.accounts_url["https://".len()..]
                .find('/')
                .unwrap_or(self.accounts_url.len() - "https://".len());
        &self.accounts_url[..host_end]
    }
}

/// Why a session cookie is not a reviewer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SessionError {
    /// Unknown, expired or revoked: the browser is signed out.
    SignedOut,
    /// The account service did not answer as its contract says.
    Unavailable,
}

#[derive(Deserialize)]
struct Verified {
    account_id: String,
    expires_at: u64,
}

struct Cached {
    subject: String,
    until: u64,
}

type HttpClient = Client<HttpConnector, Full<Bytes>>;

/// Verifies `moenarch_session` tokens with the account service.
pub struct Sessions {
    config: MoenarchConfig,
    verify_uri: Uri,
    client: HttpClient,
    /// Positive answers by the token's digest, so the token itself is not kept.
    cache: Mutex<HashMap<Sha256, Cached>>,
}

impl Sessions {
    pub fn new(config: MoenarchConfig) -> Result<Self, String> {
        let verify_uri: Uri = config
            .verify_url
            .parse()
            .map_err(|error| format!("moenarch.verify_url is not a URL: {error}"))?;
        let client = Client::builder(TokioExecutor::new()).build_http();
        Ok(Self {
            config,
            verify_uri,
            client,
            cache: Mutex::new(HashMap::new()),
        })
    }

    /// Posts `token` to the verification endpoint: its status and (bounded) body.
    async fn ask(&self, token: &str) -> Option<(StatusCode, Bytes)> {
        let body = serde_json::to_vec(&serde_json::json!({ "token": token })).ok()?;
        let request = Request::post(self.verify_uri.clone())
            .header(header::CONTENT_TYPE, "application/json")
            .body(Full::new(Bytes::from(body)))
            .ok()?;
        let exchange = async {
            let response = self.client.request(request).await.ok()?;
            let status = response.status();
            let body = Limited::new(response.into_body(), MAX_ANSWER_BYTES)
                .collect()
                .await
                .ok()?
                .to_bytes();
            Some((status, body))
        };
        tokio::time::timeout(TIMEOUT, exchange).await.ok()?
    }

    /// The account service's public page, where reviewers sign in.
    #[must_use]
    pub fn accounts_url(&self) -> &str {
        &self.config.accounts_url
    }

    /// The only origin cookie-authenticated writes may come from.
    #[must_use]
    pub fn origin(&self) -> &str {
        self.config.origin()
    }

    /// The reviewer a session token belongs to at `now` (Unix seconds).
    pub async fn verify(&self, token: &str, now: u64) -> Result<Principal, SessionError> {
        if token.is_empty() || token.len() > MAX_TOKEN_BYTES {
            return Err(SessionError::SignedOut);
        }
        let digest = Sha256::of(token.as_bytes());
        if let Some(cached) = self.lock().get(&digest)
            && now < cached.until
        {
            return Ok(self.principal(cached.subject.clone()));
        }
        let (status, body) = self.ask(token).await.ok_or(SessionError::Unavailable)?;
        match status {
            StatusCode::OK => {}
            StatusCode::UNAUTHORIZED => {
                self.lock().remove(&digest);
                return Err(SessionError::SignedOut);
            }
            _ => return Err(SessionError::Unavailable),
        }
        let verified: Verified =
            serde_json::from_slice(&body).map_err(|_| SessionError::Unavailable)?;
        if verified.account_id.is_empty() || verified.expires_at <= now {
            return Err(SessionError::SignedOut);
        }
        let mut cache = self.lock();
        if cache.len() >= MAX_CACHED {
            cache.retain(|_, cached| now < cached.until);
            if cache.len() >= MAX_CACHED {
                cache.clear();
            }
        }
        cache.insert(
            digest,
            Cached {
                subject: verified.account_id.clone(),
                until: verified.expires_at.min(now + CACHE_SECS),
            },
        );
        Ok(self.principal(verified.account_id))
    }

    fn principal(&self, subject: String) -> Principal {
        Principal {
            issuer: self.config.accounts_url.clone(),
            subject,
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<Sha256, Cached>> {
        self.cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// The `moenarch_session` cookie of a request's `Cookie` headers.
#[must_use]
pub fn session_cookie(headers: &axum::http::HeaderMap) -> Option<&str> {
    headers
        .get_all(axum::http::header::COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(';'))
        .find_map(|pair| {
            pair.trim()
                .strip_prefix(SESSION_COOKIE)
                .and_then(|rest| rest.strip_prefix('='))
        })
        .filter(|token| !token.is_empty())
}
