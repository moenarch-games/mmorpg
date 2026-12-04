//! Reviewers signed in with their Moenarch account (ADR 0021): the session cookie verified with
//! a stand-in account service, cross-origin cookie writes, and the limit on refused credentials.
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use axum::routing::post;
use http_body_util::BodyExt;
use production_studio::auth::{Access, Config, check_serving};
use production_studio::limit::MAX_FAILURES;
use production_studio::manifest::Sha256;
use production_studio::server::{App, router, unix_now};
use production_studio::session::Sessions;
use production_studio::studio::Studio;
use serde_json::{Value, json};
use tower::ServiceExt;

const ACCOUNTS: &str = "https://moenarch.test/accounts/";
const ORIGIN: &str = "https://moenarch.test";
const OWNER: &str = "5f0c7b8e-0d3a-4a4e-9b1f-2a6c1c4e7d10";
const PRODUCER: &str = "producer-token-mmorpg";

/// The account service's verification endpoint: `mns_owner` and `mns_other` are signed in.
async fn accounts(calls: Arc<AtomicUsize>) -> SocketAddr {
    let verify = move |axum::Json(body): axum::Json<Value>| {
        let calls = Arc::clone(&calls);
        async move {
            calls.fetch_add(1, Ordering::SeqCst);
            let account = match body["token"].as_str() {
                Some("mns_owner") => OWNER,
                Some("mns_other") => "11111111-2222-3333-4444-555555555555",
                _ => {
                    return (
                        StatusCode::UNAUTHORIZED,
                        axum::Json(json!({ "error": "invalid_session" })),
                    );
                }
            };
            (
                StatusCode::OK,
                axum::Json(json!({
                    "account_id": account, "display_name": "Owner",
                    "session_id": "ses_x", "expires_at": unix_now() + 3600,
                })),
            )
        }
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let app = axum::Router::new().route("/v1/sessions/verify", post(verify));
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    address
}

struct Harness {
    _dir: tempfile::TempDir,
    app: Arc<App>,
    calls: Arc<AtomicUsize>,
}

impl Harness {
    async fn new() -> Self {
        let calls = Arc::new(AtomicUsize::new(0));
        let address = accounts(Arc::clone(&calls)).await;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("studio.toml");
        std::fs::write(
            &path,
            format!(
                r#"
client_ip_header = "x-real-ip"

[moenarch]
accounts_url = "{ACCOUNTS}"
verify_url = "http://{address}/v1/sessions/verify"

[[projects]]
id = "mmorpg"
title = "MMORPG"
reviewers = [{{ issuer = "{ACCOUNTS}", subject = "{OWNER}" }}]
producers = [{{ name = "asset-tooling", token_sha256 = "{}" }}]
"#,
                Sha256::of(PRODUCER.as_bytes())
            ),
        )
        .unwrap();
        let config = Config::load(&path).unwrap();
        let sessions = Sessions::new(config.moenarch.clone().unwrap()).unwrap();
        let access = Access::new(config, None, None).with_sessions(sessions);
        let studio = Studio::open(&dir.path().join("data"), access.project_ids()).unwrap();
        Self {
            _dir: dir,
            app: Arc::new(App::new(studio, access)),
            calls,
        }
    }

    /// One request with optional `cookie`, `bearer` and `origin`, from client `ip`.
    async fn call(
        &self,
        method: Method,
        uri: &str,
        credentials: (Option<&str>, Option<&str>, Option<&str>),
        body: Body,
    ) -> (StatusCode, Value) {
        let (cookie, bearer, origin) = credentials;
        let mut request = Request::builder()
            .method(method)
            .uri(uri)
            .header("content-type", "application/json")
            .header("x-real-ip", "203.0.113.7");
        if let Some(cookie) = cookie {
            request = request.header("cookie", format!("theme=dark; moenarch_session={cookie}"));
        }
        if let Some(bearer) = bearer {
            request = request.header("authorization", format!("Bearer {bearer}"));
        }
        if let Some(origin) = origin {
            request = request.header("origin", origin);
        }
        let response = router(Arc::clone(&self.app))
            .oneshot(request.body(body).unwrap())
            .await
            .unwrap();
        let status = response.status();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    async fn submit(&self) -> u64 {
        let reference = |name: &str, bytes: &[u8]| json!({ "name": name, "sha256": Sha256::of(bytes), "bytes": bytes.len() });
        for bytes in [b"{\"candidate\":1}".as_slice(), b"glb"] {
            let uri = format!("/api/projects/mmorpg/blobs/{}", Sha256::of(bytes));
            let (status, _) = self
                .call(
                    Method::PUT,
                    &uri,
                    (None, Some(PRODUCER), None),
                    Body::from(bytes.to_vec()),
                )
                .await;
            assert!(status.is_success());
        }
        let manifest = json!({
            "schema": "production-studio/candidate/1",
            "asset": "figure/ranger",
            "candidate": reference("candidate.json", b"{\"candidate\":1}"),
            "artifacts": [reference("lod0.glb", b"glb")],
            "game_revision": "mmorpg@ce91f31d",
            "review_config": {},
            "technical": [],
        });
        let (status, answer) = self
            .call(
                Method::POST,
                "/api/projects/mmorpg/tasks",
                (None, Some(PRODUCER), None),
                Body::from(manifest.to_string()),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "{answer}");
        answer["task"].as_u64().unwrap()
    }
}

#[tokio::test]
async fn a_listed_moenarch_account_reviews_with_its_session_cookie() {
    let h = Harness::new().await;
    let (status, describe) = h
        .call(Method::GET, "/api", (None, None, None), Body::empty())
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(describe["sign_in"]["moenarch"], ACCOUNTS);

    let owner = (Some("mns_owner"), None, None);
    let (status, projects) = h
        .call(Method::GET, "/api/projects", owner, Body::empty())
        .await;
    assert_eq!(status, StatusCode::OK);
    let actor = format!("reviewer:{ACCOUNTS}#{OWNER}");
    assert_eq!(projects["principal"], actor);
    assert_eq!(projects["projects"][0]["role"], "reviewer");
    assert_eq!(projects["projects"][0]["actor"], actor);
    // A positive answer is reused for up to a minute.
    h.call(Method::GET, "/api/projects", owner, Body::empty())
        .await;
    assert_eq!(h.calls.load(Ordering::SeqCst), 1);

    // An account no project lists sees who it is and nothing else.
    let (status, other) = h
        .call(
            Method::GET,
            "/api/projects",
            (Some("mns_other"), None, None),
            Body::empty(),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(other["projects"], json!([]));
    let (status, _) = h
        .call(
            Method::GET,
            "/api/projects/mmorpg/tasks",
            (Some("mns_other"), None, None),
            Body::empty(),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Signed out (unknown, expired or revoked at the account service), or no cookie at all.
    for cookie in [Some("mns_revoked"), None] {
        let (status, _) = h
            .call(
                Method::GET,
                "/api/projects",
                (cookie, None, None),
                Body::empty(),
            )
            .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }

    // The owner claims and decides from the studio's own page; the same cookie sent by another
    // site's form or script is refused before it reaches the review.
    let task = h.submit().await;
    let claim = format!("/api/projects/mmorpg/tasks/{task}/claim");
    let body = || Body::from(json!({ "revision": 1 }).to_string());
    for origin in [None, Some("https://evil.test"), Some("null")] {
        let (status, answer) = h
            .call(
                Method::POST,
                &claim,
                (Some("mns_owner"), None, origin),
                body(),
            )
            .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{origin:?}");
        assert_eq!(answer["error"], "cross_origin");
    }
    let (status, _) = h
        .call(
            Method::POST,
            &claim,
            (Some("mns_owner"), None, Some(ORIGIN)),
            body(),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let decide = format!("/api/projects/mmorpg/tasks/{task}/decisions");
    let (status, _) = h
        .call(
            Method::POST,
            &decide,
            (Some("mns_owner"), None, Some(ORIGIN)),
            Body::from(
                json!({ "revision": 1, "verdict": "request_changes", "note": "x" }).to_string(),
            ),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    // A producer's bearer token never needs an origin and still cannot decide.
    let (status, _) = h
        .call(
            Method::POST,
            &decide,
            (Some("mns_owner"), Some(PRODUCER), None),
            Body::from(json!({ "revision": 1, "verdict": "approve" }).to_string()),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn refused_credentials_are_limited_per_client() {
    let h = Harness::new().await;
    for _ in 0..MAX_FAILURES {
        let (status, _) = h
            .call(
                Method::GET,
                "/api/projects",
                (None, Some("guess"), None),
                Body::empty(),
            )
            .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }
    // Over the limit even a valid credential waits, from that client only.
    let (status, answer) = h
        .call(
            Method::GET,
            "/api/projects",
            (None, Some(PRODUCER), None),
            Body::empty(),
        )
        .await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(answer["error"], "rate_limited");
    let request = Request::get("/api/projects")
        .header("authorization", format!("Bearer {PRODUCER}"))
        .header("x-real-ip", "198.51.100.1")
        .body(Body::empty())
        .unwrap();
    let response = router(Arc::clone(&h.app)).oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
}

#[tokio::test]
async fn moenarch_sign_in_serves_beyond_loopback_and_never_beside_development_tokens() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("studio.toml");
    let write = |text: &str| std::fs::write(&path, text).unwrap();
    write(&format!(
        "[moenarch]\naccounts_url = \"{ACCOUNTS}\"\nverify_url = \"http://127.0.0.1:8790/v1/sessions/verify\"\n\n[[projects]]\nid = \"mmorpg\"\ntitle = \"MMORPG\"\n"
    ));
    let config = Config::load(&path).unwrap();
    let local: SocketAddr = "127.0.0.1:8738".parse().unwrap();
    let public: SocketAddr = "0.0.0.0:8738".parse().unwrap();
    assert!(check_serving(&config, public, false).is_ok());
    assert!(check_serving(&config, local, true).is_err());
    assert_eq!(config.moenarch.as_ref().unwrap().origin(), ORIGIN);

    // Development reviewers, a plain-HTTP sign-in page or an HTTPS verifier are refused.
    for bad in [
        format!(
            "[moenarch]\naccounts_url = \"{ACCOUNTS}\"\nverify_url = \"http://127.0.0.1:8790/v1/sessions/verify\"\n\n[[projects]]\nid = \"mmorpg\"\ntitle = \"MMORPG\"\nreviewers = [{{ issuer = \"dev\", subject = \"reviewer\" }}]\n"
        ),
        "[moenarch]\naccounts_url = \"http://moenarch.test/accounts/\"\nverify_url = \"http://127.0.0.1:8790/v1/sessions/verify\"\n\n[[projects]]\nid = \"mmorpg\"\ntitle = \"MMORPG\"\n".to_owned(),
        format!(
            "[moenarch]\naccounts_url = \"{ACCOUNTS}\"\nverify_url = \"https://moenarch.test/accounts/v1/sessions/verify\"\n\n[[projects]]\nid = \"mmorpg\"\ntitle = \"MMORPG\"\n"
        ),
    ] {
        write(&bad);
        assert!(Config::load(&path).is_err(), "{bad}");
    }
}
