//! Interactive OpenID Connect for deployment-configured account hosts (ADR 0017).
use crate::{ClientError, account_characters};
use axum::{
    Router,
    extract::Query,
    http::{HeaderMap, StatusCode},
    response::{Html, IntoResponse},
    routing::get,
};
use openidconnect::{
    AuthType, AuthorizationCode, ClientId, ClientSecret, CsrfToken, IssuerUrl, Nonce,
    PkceCodeChallenge, RedirectUrl, TokenResponse,
    core::{CoreAuthenticationFlow, CoreClient, CoreProviderMetadata},
};
use serde::Deserialize;
use std::{
    env, fs,
    sync::{Arc, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::{net::TcpListener, sync::oneshot};
use url::Url;

const ORIGINS: &str = "MMORPG_ACCOUNT_ORIGINS";

/// An explicit, local list of HTTPS recipients. A handoff or a peer's capability
/// answer cannot extend it. No configuration is needed to play an ordinary world.
pub(crate) fn trusted(url: &Url) -> bool {
    url.scheme() == "https"
        && env::var(ORIGINS).is_ok_and(|value| {
            value
                .split(',')
                .any(|origin| origin.trim() == url.origin().ascii_serialization())
        })
}

struct Credential {
    token: String,
    expires: u64,
}

static CACHED: tokio::sync::Mutex<Option<Credential>> = tokio::sync::Mutex::const_new(None);

pub(crate) async fn forget() {
    *CACHED.lock().await = None;
}

/// Called before opening the zone connection: human sign-in may exceed the
/// host's unclaimed-session deadline. A file credential is read at admission.
pub(crate) async fn prepare(url: &Url) -> Result<(), ClientError> {
    if trusted(url) && env::var_os(account_characters::TOKEN_FILE_VARIABLE).is_none() {
        integrated().await?;
    }
    Ok(())
}

pub(crate) async fn token(url: &Url, explicit_native_target: bool) -> Result<String, ClientError> {
    if env::var_os(account_characters::TOKEN_FILE_VARIABLE).is_some()
        && (trusted(url) || (env::var_os(ORIGINS).is_none() && explicit_native_target))
    {
        return Ok(account_characters::id_token()?);
    }
    if !trusted(url) {
        return Err(
            "Account sign-in requires a trusted world origin in MMORPG_ACCOUNT_ORIGINS.".into(),
        );
    }
    integrated().await
}

async fn integrated() -> Result<String, ClientError> {
    let mut cached = CACHED.lock().await;
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
    if let Some(credential) = cached.as_ref().filter(|c| c.expires > now + 30) {
        return Ok(credential.token.clone());
    }
    let issuer = IssuerUrl::new(
        env::var("MMORPG_OIDC_ISSUER")
            .map_err(|_| "Set MMORPG_OIDC_ISSUER for account sign-in.")?,
    )?;
    let audience = env::var("MMORPG_OIDC_AUDIENCE")
        .map_err(|_| "Set MMORPG_OIDC_AUDIENCE to the registered desktop client ID.")?;
    let secret = env::var_os("MMORPG_OIDC_DESKTOP_SECRET_FILE")
        .map(fs::read_to_string)
        .transpose()?
        .map(|s| ClientSecret::new(s.trim().to_owned()));
    let http = reqwest::Client::builder()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(10))
        .build()?;
    let credential = sign_in(&http, issuer, ClientId::new(audience), secret, |url| {
        open::that_detached(url.as_str())
            .map_err(|_| "Could not open the system browser for sign-in.".into())
    })
    .await?;
    let token = credential.token.clone();
    *cached = Some(credential);
    Ok(token)
}

async fn sign_in(
    http: &reqwest::Client,
    issuer: IssuerUrl,
    client_id: ClientId,
    secret: Option<ClientSecret>,
    launch: impl FnOnce(&Url) -> Result<(), ClientError>,
) -> Result<Credential, ClientError> {
    let provider = CoreProviderMetadata::discover_async(issuer.clone(), http)
        .await
        .map_err(|_| "Could not verify the configured identity provider's discovery or keys.")?;
    if provider.authorization_endpoint().url().scheme() != "https" {
        return Err("The provider's authorization endpoint must use HTTPS.".into());
    }
    let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).await?;
    let authority = listener.local_addr()?.to_string();
    let redirect = RedirectUrl::new(format!("http://{authority}/"))?;
    let client = CoreClient::from_provider_metadata(provider, client_id, secret)
        .set_auth_type(AuthType::RequestBody)
        .set_redirect_uri(redirect);
    let (challenge, verifier) = PkceCodeChallenge::new_random_sha256();
    let (url, state, nonce) = client
        .authorize_url(
            CoreAuthenticationFlow::AuthorizationCode,
            CsrfToken::new_random,
            Nonce::new_random,
        )
        .set_pkce_challenge(challenge)
        .url();
    let code = callback(listener, authority, issuer.as_str(), state, || launch(&url)).await?;
    let response = client
        .exchange_code(AuthorizationCode::new(code))?
        .set_pkce_verifier(verifier)
        .request_async(http)
        .await
        .map_err(|_| "The provider refused the authorization code exchange.")?;
    let id = response
        .id_token()
        .ok_or("The provider returned no ID token.")?;
    let claims = id
        .claims(&client.id_token_verifier(), &nonce)
        .map_err(|_| "The provider ID token failed verification.")?;
    let token = id.to_string();
    mmorpg_protocol::account::encode_authenticate(&token)?;
    Ok(Credential {
        token,
        expires: claims.expiration().timestamp().try_into()?,
    })
}

#[derive(Deserialize)]
struct Answer {
    state: String,
    code: Option<String>,
    error: Option<String>,
    iss: Option<String>,
}

async fn callback(
    listener: TcpListener,
    authority: String,
    issuer: &str,
    state: CsrfToken,
    launch: impl FnOnce() -> Result<(), ClientError>,
) -> Result<String, ClientError> {
    let (send, receive) = oneshot::channel();
    let send = Arc::new(Mutex::new(Some(send)));
    let issuer = issuer.to_owned();
    let accept = move |headers: HeaderMap, Query(answer): Query<Answer>| async move {
        if headers.get("host").and_then(|v| v.to_str().ok()) != Some(&authority)
            || CsrfToken::new(answer.state) != state
            || answer.iss.as_ref().is_some_and(|iss| *iss != issuer)
        {
            return StatusCode::BAD_REQUEST.into_response();
        }
        let result = match (answer.code, answer.error) {
            (Some(code), None) if !code.is_empty() => Ok(code),
            _ => Err("Account sign-in was declined or interrupted."),
        };
        if let Some(send) = send.lock().expect("callback sender").take() {
            let _ = send.send(result);
        }
        ([("cache-control", "no-store"), ("referrer-policy", "no-referrer")], Html(
            "<!doctype html><meta charset=utf-8><title>Greyhaven sign-in</title><script>history.replaceState(null,'','/')</script>Return to the game to continue."
        )).into_response()
    };
    let app = Router::new().route("/", get(accept));
    let (stop, stopped) = oneshot::channel::<()>();
    let service = axum::serve(listener, app).with_graceful_shutdown(async {
        let _ = stopped.await;
    });
    tokio::spawn(async move {
        let _ = service.await;
    });
    launch()?;
    let result = tokio::time::timeout(Duration::from_secs(180), receive)
        .await
        .map_err(|_| "Account sign-in timed out. Enter the world to try again.")??;
    drop(stop);
    Ok(result?)
}
