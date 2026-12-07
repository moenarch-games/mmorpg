//! The review API end to end over its HTTP routes: authentication and roles, project isolation,
//! idempotent and stale submissions, decisions, byte verification, persistence and integration.
use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;

use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use base64::Engine as _;
use http_body_util::BodyExt;
use jsonwebtoken::{Algorithm, EncodingKey, Header};
use production_studio::auth::{Access, Config, DevTokens, Verifier, check_serving};
use production_studio::manifest::Sha256;
use production_studio::server::{App, router, unix_now};
use production_studio::studio::Studio;
use ring::rand::SystemRandom;
use ring::signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair};
use serde_json::{Value, json};
use tower::ServiceExt;

const ISSUER: &str = "https://id.example";
const AUDIENCE: &str = "production-studio";
const MMORPG_PRODUCER: &str = "producer-token-mmorpg";
const SAMPLE_PRODUCER: &str = "producer-token-sample";

/// An ES256 issuer key: the private key and its public key set.
struct Issuer {
    private: Vec<u8>,
    jwks: Value,
}

impl Issuer {
    fn new() -> Self {
        let random = SystemRandom::new();
        let pkcs8 =
            EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &random).unwrap();
        let pair =
            EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, pkcs8.as_ref(), &random)
                .unwrap();
        let point = pair.public_key().as_ref();
        let b64 = |bytes: &[u8]| base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes);
        Self {
            private: pkcs8.as_ref().to_vec(),
            jwks: json!({"keys": [{
                "kty": "EC", "crv": "P-256", "use": "sig", "alg": "ES256", "kid": "k1",
                "x": b64(&point[1..33]), "y": b64(&point[33..65]),
            }]}),
        }
    }

    /// An ID token of `subject`, issued `age` seconds ago.
    fn token(&self, subject: &str, age: u64) -> String {
        let issued = unix_now() - age;
        let mut header = Header::new(Algorithm::ES256);
        header.kid = Some("k1".into());
        jsonwebtoken::encode(
            &header,
            &json!({ "iss": ISSUER, "sub": subject, "aud": AUDIENCE, "iat": issued, "exp": issued + 3600 }),
            &EncodingKey::from_ec_der(&self.private),
        )
        .unwrap()
    }
}

/// alice reviews MMORPG, bob reviews the sample game; each project has one producer.
fn write_config(dir: &Path, issuer: &Issuer) -> std::path::PathBuf {
    std::fs::write(dir.join("jwks.json"), issuer.jwks.to_string()).unwrap();
    let config = format!(
        r#"
[oidc]
issuer = "{ISSUER}"
audience = "{AUDIENCE}"
jwks_file = "jwks.json"

[[projects]]
id = "mmorpg"
title = "MMORPG"
reviewers = [{{ issuer = "{ISSUER}", subject = "alice" }}]
producers = [{{ name = "asset-tooling", token_sha256 = "{}" }}]

[[projects]]
id = "sample-game"
title = "Sample game"
reviewers = [{{ issuer = "{ISSUER}", subject = "bob" }}]
producers = [{{ name = "sample-tool", token_sha256 = "{}" }}]
"#,
        Sha256::of(MMORPG_PRODUCER.as_bytes()),
        Sha256::of(SAMPLE_PRODUCER.as_bytes()),
    );
    let path = dir.join("studio.toml");
    std::fs::write(&path, config).unwrap();
    path
}

struct Harness {
    dir: tempfile::TempDir,
    issuer: Issuer,
    app: Arc<App>,
}

fn open(dir: &Path, issuer: &Issuer) -> Arc<App> {
    let path = write_config(dir, issuer);
    let config = Config::load(&path).unwrap();
    let verifier = Verifier::load(config.oidc.as_ref().unwrap(), dir).unwrap();
    let access = Access::new(config, Some(verifier), None);
    let studio = Studio::open(&dir.join("data"), access.project_ids()).unwrap();
    Arc::new(App::new(studio, access))
}

impl Harness {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let issuer = Issuer::new();
        let app = open(dir.path(), &issuer);
        Self { dir, issuer, app }
    }

    /// The service after a restart over the same data.
    fn restart(&mut self) {
        self.app = open(self.dir.path(), &self.issuer);
    }

    fn alice(&self) -> String {
        self.issuer.token("alice", 10)
    }

    async fn call(
        &self,
        method: Method,
        uri: &str,
        token: &str,
        body: Body,
    ) -> (StatusCode, Value) {
        let request = Request::builder()
            .method(method)
            .uri(uri)
            .header("authorization", format!("Bearer {token}"))
            .header("content-type", "application/json")
            .body(body)
            .unwrap();
        let response = router(Arc::clone(&self.app))
            .oneshot(request)
            .await
            .unwrap();
        let status = response.status();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        let value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        (status, value)
    }

    async fn get(&self, uri: &str, token: &str) -> (StatusCode, Value) {
        self.call(Method::GET, uri, token, Body::empty()).await
    }

    async fn post(&self, uri: &str, token: &str, body: Value) -> (StatusCode, Value) {
        self.call(Method::POST, uri, token, Body::from(body.to_string()))
            .await
    }

    async fn upload(&self, project: &str, token: &str, bytes: &[u8]) -> StatusCode {
        let uri = format!("/api/projects/{project}/blobs/{}", Sha256::of(bytes));
        self.call(Method::PUT, &uri, token, Body::from(bytes.to_vec()))
            .await
            .0
    }

    fn blob_path(&self, project: &str, bytes: &[u8]) -> std::path::PathBuf {
        self.dir
            .path()
            .join("data/projects")
            .join(project)
            .join("blobs")
            .join(Sha256::of(bytes).as_str())
    }
}

fn reference(name: &str, bytes: &[u8]) -> Value {
    json!({ "name": name, "sha256": Sha256::of(bytes), "bytes": bytes.len() })
}

/// A candidate of `asset` whose model is `model`.
fn manifest(asset: &str, model: &[u8]) -> Value {
    json!({
        "schema": "production-studio/candidate/1",
        "asset": asset,
        "candidate": reference("candidate.json", b"{\"candidate\":1}"),
        "artifacts": [reference("lod0.glb", model)],
        "game_revision": "mmorpg@ce91f31d",
        "geometry_export": reference("geometry.json", b"{\"colliders\":[]}"),
        "review_config": { "cameras": ["game", "orbit"] },
        "technical": [{ "name": "triangle-budget", "status": "pass" }],
    })
}

/// Uploads a candidate's bytes and submits it; returns the response.
async fn submit(h: &Harness, project: &str, token: &str, model: &[u8]) -> (StatusCode, Value) {
    for bytes in [
        b"{\"candidate\":1}".as_slice(),
        b"{\"colliders\":[]}",
        model,
    ] {
        assert!(h.upload(project, token, bytes).await.is_success());
    }
    h.post(
        &format!("/api/projects/{project}/tasks"),
        token,
        manifest("figure/ranger", model),
    )
    .await
}

#[tokio::test]
async fn a_candidate_is_reviewed_revised_approved_and_integrated_exactly() {
    let mut h = Harness::new();
    let alice = h.alice();
    let (status, first) = submit(&h, "mmorpg", MMORPG_PRODUCER, b"model v1").await;
    assert_eq!(status, StatusCode::CREATED, "{first}");
    assert_eq!(
        (first["task"].as_u64(), first["revision"].as_u64()),
        (Some(1), Some(1))
    );

    // The same submission again is the same task, not a second one.
    let (status, again) = submit(&h, "mmorpg", MMORPG_PRODUCER, b"model v1").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(again["duplicate"], true);
    assert_eq!(again["identity"], first["identity"]);

    let task = "/api/projects/mmorpg/tasks/1";
    let (status, _) = h
        .post(&format!("{task}/claim"), &alice, json!({ "revision": 1 }))
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = h
        .post(
            &format!("{task}/comments"),
            &alice,
            json!({ "revision": 1, "body": "The bow clips the cape when running.",
                    "anchor": { "lod": 0, "clip": "run", "time_ms": 420, "layer": "collision" } }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, _) = h
        .post(
            &format!("{task}/decisions"),
            &alice,
            json!({ "revision": 1, "verdict": "request_changes", "note": "see comment 1" }),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    // The producer reads the feedback and submits a revision based on revision 1.
    let (_, view) = h.get(task, MMORPG_PRODUCER).await;
    assert_eq!(view["state"], "changes_requested");
    assert_eq!(view["comments"][0]["anchor"]["clip"], "run");
    assert!(
        h.upload("mmorpg", MMORPG_PRODUCER, b"model v2")
            .await
            .is_success()
    );
    let revise = json!({ "based_on": 1, "manifest": manifest("figure/ranger", b"model v2") });
    let (status, second) = h
        .post(
            &format!("{task}/revisions"),
            MMORPG_PRODUCER,
            revise.clone(),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{second}");
    assert_eq!(second["revision"], 2);
    // A retried revision is the same revision.
    let (status, retried) = h
        .post(&format!("{task}/revisions"), MMORPG_PRODUCER, revise)
        .await;
    assert_eq!(
        (status, &retried["revision"], &retried["duplicate"]),
        (StatusCode::OK, &json!(2), &json!(true))
    );

    // Deciding the old revision is stale.
    let (status, body) = h
        .post(
            &format!("{task}/decisions"),
            &alice,
            json!({ "revision": 1, "verdict": "approve" }),
        )
        .await;
    assert_eq!(
        (status, body["error"].as_str()),
        (StatusCode::CONFLICT, Some("stale"))
    );
    let (status, _) = h
        .post(
            &format!("{task}/decisions"),
            &alice,
            json!({ "revision": 2, "verdict": "approve" }),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    // A second, concurrent decision on the decided revision conflicts.
    let (status, body) = h
        .post(
            &format!("{task}/decisions"),
            &alice,
            json!({ "revision": 2, "verdict": "reject" }),
        )
        .await;
    assert_eq!(
        (status, body["error"].as_str()),
        (StatusCode::CONFLICT, Some("conflict"))
    );

    // Integration names exactly the approved revision, and survives a restart.
    let (status, _) = h
        .post(
            &format!("{task}/integrations"),
            MMORPG_PRODUCER,
            json!({ "revision": 1, "reference": "pr-1" }),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, _) = h
        .post(
            &format!("{task}/integrations"),
            MMORPG_PRODUCER,
            json!({ "revision": 2, "reference": "mmorpg#1436" }),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    h.restart();
    let (status, view) = h.get(task, &h.alice()).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(view["state"], "approved");
    assert_eq!(view["revisions"].as_array().unwrap().len(), 2);
    assert_eq!(view["integrations"][0]["revision"], 2);
    assert_eq!(
        view["decisions"][1]["reviewer"],
        format!("reviewer:{ISSUER}#alice")
    );
    let (_, audit) = h.get("/api/projects/mmorpg/audit", MMORPG_PRODUCER).await;
    let actions: Vec<&str> = audit["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|event| event["action"].as_str().unwrap())
        .collect();
    assert_eq!(
        actions,
        [
            "submitted",
            "claimed",
            "commented",
            "changes_requested",
            "revised",
            "approved",
            "integrated"
        ]
    );
    // The same identity is still recognized after the restart.
    let (status, again) = submit(&h, "mmorpg", MMORPG_PRODUCER, b"model v1").await;
    assert_eq!((status, &again["task"]), (StatusCode::OK, &json!(1)));
}

#[tokio::test]
async fn a_new_revision_invalidates_approval() {
    let h = Harness::new();
    let alice = h.alice();
    submit(&h, "mmorpg", MMORPG_PRODUCER, b"model v1").await;
    let task = "/api/projects/mmorpg/tasks/1";
    h.post(
        &format!("{task}/decisions"),
        &alice,
        json!({ "revision": 1, "verdict": "approve" }),
    )
    .await;
    assert!(
        h.upload("mmorpg", MMORPG_PRODUCER, b"model v2")
            .await
            .is_success()
    );
    let (status, _) = h
        .post(
            &format!("{task}/revisions"),
            MMORPG_PRODUCER,
            json!({ "based_on": 1, "manifest": manifest("figure/ranger", b"model v2") }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);
    let (_, view) = h.get(task, &alice).await;
    assert_eq!(view["state"], "pending");
    // The earlier approval no longer integrates anything.
    let (status, body) = h
        .post(
            &format!("{task}/integrations"),
            MMORPG_PRODUCER,
            json!({ "revision": 1, "reference": "x" }),
        )
        .await;
    assert_eq!(
        (status, body["error"].as_str()),
        (StatusCode::CONFLICT, Some("stale"))
    );
    let (status, _) = h
        .post(
            &format!("{task}/integrations"),
            MMORPG_PRODUCER,
            json!({ "revision": 2, "reference": "x" }),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "revision 2 is not approved");
    // A producer building on the superseded revision is stale.
    assert!(
        h.upload("mmorpg", MMORPG_PRODUCER, b"model v3")
            .await
            .is_success()
    );
    let (status, body) = h
        .post(
            &format!("{task}/revisions"),
            MMORPG_PRODUCER,
            json!({ "based_on": 1, "manifest": manifest("figure/ranger", b"model v3") }),
        )
        .await;
    assert_eq!(
        (status, body["error"].as_str()),
        (StatusCode::CONFLICT, Some("stale"))
    );
    let (_, audit) = h.get("/api/projects/mmorpg/audit", &alice).await;
    assert!(
        audit["events"]
            .as_array()
            .unwrap()
            .iter()
            .any(|event| event["action"] == "approval_invalidated" && event["revision"] == 1)
    );
}

#[tokio::test]
async fn only_authenticated_reviewers_of_the_project_decide() {
    let h = Harness::new();
    submit(&h, "mmorpg", MMORPG_PRODUCER, b"model").await;
    let decide = |verdict: &str| json!({ "revision": 1, "verdict": verdict });
    let task = "/api/projects/mmorpg/tasks/1/decisions";

    // A producer cannot approve, nor claim, and cannot name a reviewer.
    let (status, _) = h.post(task, MMORPG_PRODUCER, decide("approve")).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = h
        .post(
            task,
            MMORPG_PRODUCER,
            json!({ "revision": 1, "verdict": "approve", "reviewer": "alice" }),
        )
        .await;
    assert_eq!(
        status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "unknown fields are refused"
    );
    // No token, an unknown token, an expired or forged ID token.
    let (status, _) = h.post(task, "", decide("approve")).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = h.post(task, "guess", decide("approve")).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = h
        .post(task, &h.issuer.token("alice", 7200), decide("approve"))
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "expired");
    let forged = Issuer::new().token("alice", 10);
    let (status, _) = h.post(task, &forged, decide("approve")).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "another key");
    // bob is a reviewer, but not of this project: it does not exist for him.
    let bob = h.issuer.token("bob", 10);
    let (status, _) = h.post(task, &bob, decide("approve")).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    // A reviewer cannot submit or upload.
    let (status, _) = submit_as_reviewer(&h).await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let (status, _) = h.post(task, &h.alice(), decide("approve")).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, projects) = h.get("/api/projects", &h.alice()).await;
    assert_eq!(
        projects["projects"],
        json!([{ "id": "mmorpg", "title": "MMORPG", "role": "reviewer",
                 "actor": format!("reviewer:{ISSUER}#alice") }])
    );
}

async fn submit_as_reviewer(h: &Harness) -> (StatusCode, Value) {
    let status = h.upload("mmorpg", &h.alice(), b"x").await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    h.post(
        "/api/projects/mmorpg/tasks",
        &h.alice(),
        manifest("figure/x", b"x"),
    )
    .await
}

#[tokio::test]
async fn projects_are_isolated() {
    let h = Harness::new();
    submit(&h, "mmorpg", MMORPG_PRODUCER, b"model").await;
    // The sample game's producer sees no MMORPG task, bytes or audit trail.
    let (status, _) = h.get("/api/projects/mmorpg/tasks/1", SAMPLE_PRODUCER).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = h.get("/api/projects/mmorpg/audit", SAMPLE_PRODUCER).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let sha = Sha256::of(b"model");
    let (status, _) = h
        .get(
            &format!("/api/projects/sample-game/blobs/{sha}"),
            SAMPLE_PRODUCER,
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "bytes stay in their project");
    // The same candidate in the other project is its own task there; its bytes must be
    // uploaded there.
    let (status, body) = h
        .post(
            "/api/projects/sample-game/tasks",
            SAMPLE_PRODUCER,
            manifest("figure/ranger", b"model"),
        )
        .await;
    assert_eq!(
        (status, body["error"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("missing_artifact"))
    );
    let (status, body) = submit(&h, "sample-game", SAMPLE_PRODUCER, b"model").await;
    assert_eq!(
        (status, &body["task"], &body["duplicate"]),
        (StatusCode::CREATED, &json!(1), &json!(false))
    );
    let (_, list) = h
        .get(
            "/api/projects/sample-game/tasks?state=pending",
            &h.issuer.token("bob", 1),
        )
        .await;
    assert_eq!(list["tasks"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn missing_and_tampered_bytes_fail_closed() {
    let h = Harness::new();
    // Uploaded bytes must match the digest they are stored under.
    let (status, _) = h
        .call(
            Method::PUT,
            &format!("/api/projects/mmorpg/blobs/{}", Sha256::of(b"other")),
            MMORPG_PRODUCER,
            Body::from("model"),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    // A manifest naming bytes that were never uploaded is refused.
    let (status, body) = h
        .post(
            "/api/projects/mmorpg/tasks",
            MMORPG_PRODUCER,
            manifest("figure/ranger", b"never sent"),
        )
        .await;
    assert_eq!(
        (status, body["error"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("missing_artifact"))
    );
    // A declared size that disagrees with the bytes is refused.
    submit(&h, "mmorpg", MMORPG_PRODUCER, b"model").await;
    let mut wrong = manifest("figure/other", b"model");
    wrong["artifacts"][0]["bytes"] = json!(1);
    let (status, _) = h
        .post("/api/projects/mmorpg/tasks", MMORPG_PRODUCER, wrong)
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    // Bytes altered on disk after submission: neither served nor approvable.
    std::fs::write(h.blob_path("mmorpg", b"model"), b"altered").unwrap();
    let (status, body) = h
        .get(
            &format!("/api/projects/mmorpg/blobs/{}", Sha256::of(b"model")),
            &h.alice(),
        )
        .await;
    assert_eq!(
        (status, body["error"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("digest_mismatch"))
    );
    let (status, body) = h
        .post(
            "/api/projects/mmorpg/tasks/1/decisions",
            &h.alice(),
            json!({ "revision": 1, "verdict": "approve" }),
        )
        .await;
    assert_eq!(
        (status, body["error"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("digest_mismatch"))
    );
    let (_, view) = h.get("/api/projects/mmorpg/tasks/1", &h.alice()).await;
    assert_eq!(view["state"], "pending");
    let (_, audit) = h
        .get("/api/projects/mmorpg/audit?after=1", &h.alice())
        .await;
    assert_eq!(audit["events"][0]["action"], "verification_failed");
    // Re-uploading the true bytes repairs the store, and the revision can be approved.
    assert_eq!(
        h.upload("mmorpg", MMORPG_PRODUCER, b"model").await,
        StatusCode::CREATED
    );
    let (status, _) = h
        .post(
            "/api/projects/mmorpg/tasks/1/decisions",
            &h.alice(),
            json!({ "revision": 1, "verdict": "approve" }),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn failed_technical_checks_and_rejection_block_approval_and_revisions() {
    let h = Harness::new();
    for bytes in [
        b"{\"candidate\":1}".as_slice(),
        b"{\"colliders\":[]}",
        b"model",
    ] {
        h.upload("mmorpg", MMORPG_PRODUCER, bytes).await;
    }
    let mut failing = manifest("figure/ranger", b"model");
    failing["technical"] =
        json!([{ "name": "triangle-budget", "status": "fail", "detail": "LOD1 over budget" }]);
    h.post("/api/projects/mmorpg/tasks", MMORPG_PRODUCER, failing)
        .await;
    let decisions = "/api/projects/mmorpg/tasks/1/decisions";
    let (status, _) = h
        .post(
            decisions,
            &h.alice(),
            json!({ "revision": 1, "verdict": "approve" }),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, _) = h
        .post(
            decisions,
            &h.alice(),
            json!({ "revision": 1, "verdict": "reject" }),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = h
        .post(
            "/api/projects/mmorpg/tasks/1/revisions",
            MMORPG_PRODUCER,
            json!({ "based_on": 1, "manifest": manifest("figure/ranger", b"model") }),
        )
        .await;
    assert_eq!(
        status,
        StatusCode::CONFLICT,
        "a rejected task takes no revisions"
    );
}

#[test]
fn development_tokens_never_serve_beyond_loopback_or_beside_an_issuer() {
    let dir = tempfile::tempdir().unwrap();
    let issuer = Issuer::new();
    let with_issuer = Config::load(&write_config(dir.path(), &issuer)).unwrap();
    let local: SocketAddr = "127.0.0.1:8738".parse().unwrap();
    let public: SocketAddr = "0.0.0.0:8738".parse().unwrap();
    assert!(check_serving(&with_issuer, local, false).is_ok());
    assert!(check_serving(&with_issuer, public, false).is_ok());
    assert!(check_serving(&with_issuer, local, true).is_err());

    let dev_config = dir.path().join("dev.toml");
    std::fs::write(
        &dev_config,
        "[[projects]]\nid = \"mmorpg\"\ntitle = \"MMORPG\"\n",
    )
    .unwrap();
    let without_issuer = Config::load(&dev_config).unwrap();
    assert!(check_serving(&without_issuer, local, true).is_ok());
    assert!(check_serving(&without_issuer, public, true).is_err());
    assert!(check_serving(&without_issuer, public, false).is_err());

    // Development tokens act only as what they are.
    let tokens = DevTokens::mint().unwrap();
    let access = Access::new(without_issuer, None, Some(tokens.clone()));
    let reviewer = access.authenticate(&tokens.reviewer, 0).unwrap();
    let producer = access.authenticate(&tokens.producer, 0).unwrap();
    assert_eq!(
        access.actor(&reviewer, "mmorpg").unwrap().role,
        production_studio::review::Role::Reviewer
    );
    assert_eq!(
        access.actor(&producer, "mmorpg").unwrap().role,
        production_studio::review::Role::Producer
    );
    assert!(access.authenticate("dev-reviewer-guess", 0).is_err());
}

#[tokio::test]
async fn shipped_content_is_reviewed_as_an_established_task() {
    let h = Harness::new();
    for bytes in [
        b"{\"candidate\":1}".as_slice(),
        b"{\"colliders\":[]}",
        b"shipped bear",
        b"new boar",
    ] {
        h.upload("mmorpg", MMORPG_PRODUCER, bytes).await;
    }
    // An established revision must name the shipped release entry it is.
    let mut shipped = manifest("greyhaven.wild.bear", b"shipped bear");
    shipped["established"] = json!(true);
    let (status, _) = h
        .post(
            "/api/projects/mmorpg/tasks",
            MMORPG_PRODUCER,
            shipped.clone(),
        )
        .await;
    assert!(status.is_client_error(), "{status}");
    shipped["baseline"] = json!("greyhaven-wildlife:greyhaven.wild.bear:default@0003a9ac");
    let (status, bear) = h
        .post("/api/projects/mmorpg/tasks", MMORPG_PRODUCER, shipped)
        .await;
    assert_eq!(status, StatusCode::CREATED, "{bear}");
    let (status, _) = h
        .post(
            "/api/projects/mmorpg/tasks",
            MMORPG_PRODUCER,
            manifest("greyhaven.wild.boar", b"new boar"),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);

    let (_, list) = h.get("/api/projects/mmorpg/tasks", &h.alice()).await;
    let established: Vec<(&str, bool)> = list["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|task| {
            (
                task["asset"].as_str().unwrap(),
                task["established"].as_bool().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        established,
        [
            ("greyhaven.wild.bear", true),
            ("greyhaven.wild.boar", false)
        ]
    );
    let (_, task) = h
        .get(
            &format!("/api/projects/mmorpg/tasks/{}", bear["task"]),
            &h.alice(),
        )
        .await;
    assert_eq!(task["revisions"][0]["manifest"]["established"], true);
}

#[tokio::test]
async fn each_reviewer_sees_their_projects_and_producers_read_actionable_feedback() {
    let h = Harness::new();
    let alice = h.alice();
    let bob = h.issuer.token("bob", 1);
    // The inbox learns who the caller acts as in each project it may enter.
    let (_, projects) = h.get("/api/projects", &alice).await;
    assert_eq!(
        projects["projects"],
        json!([{ "id": "mmorpg", "title": "MMORPG", "role": "reviewer",
                 "actor": format!("reviewer:{ISSUER}#alice") }])
    );
    let (_, projects) = h.get("/api/projects", &bob).await;
    assert_eq!(projects["projects"][0]["id"], "sample-game");

    submit(&h, "mmorpg", MMORPG_PRODUCER, b"model v1").await;
    submit(&h, "sample-game", SAMPLE_PRODUCER, b"model v1").await;
    let (_, list) = h.get("/api/projects/mmorpg/tasks", &alice).await;
    assert_eq!(
        (
            &list["tasks"][0]["checks"],
            &list["tasks"][0]["failed_checks"]
        ),
        (&json!(1), &json!(0))
    );

    // Nothing is actionable until a reviewer sends a revision back.
    let (status, feedback) = h
        .get("/api/projects/mmorpg/feedback", MMORPG_PRODUCER)
        .await;
    assert_eq!(
        (status, feedback),
        (StatusCode::OK, json!({ "feedback": [] }))
    );
    let task = "/api/projects/mmorpg/tasks/1";
    h.post(
        &format!("{task}/comments"),
        &alice,
        json!({ "revision": 1, "body": "The cape clips the quiver.",
                "anchor": { "component": "cape", "lod": 1, "camera": "orbit" } }),
    )
    .await;
    let (status, _) = h
        .post(
            &format!("{task}/decisions"),
            &alice,
            json!({ "revision": 1, "verdict": "request_changes", "note": "see the cape" }),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let (_, feedback) = h
        .get(
            "/api/projects/mmorpg/feedback?asset=figure/ranger",
            MMORPG_PRODUCER,
        )
        .await;
    let item = &feedback["feedback"][0];
    assert_eq!(
        (&item["task"], &item["state"], &item["revision"]),
        (&json!(1), &json!("changes_requested"), &json!(1))
    );
    assert_eq!(item["decision"]["note"], "see the cape");
    assert_eq!(item["comments"][0]["anchor"]["component"], "cape");

    // Another project's reviewer and producer see none of it, and its own feedback is empty.
    let (status, _) = h.get("/api/projects/mmorpg/feedback", &bob).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = h
        .get("/api/projects/mmorpg/feedback", SAMPLE_PRODUCER)
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (_, feedback) = h.get("/api/projects/sample-game/feedback", &bob).await;
    assert_eq!(feedback, json!({ "feedback": [] }));
}

#[tokio::test]
async fn the_inbox_is_served_beside_the_api() {
    let h = Harness::new();
    let frontend = h.dir.path().join("frontend");
    std::fs::create_dir_all(&frontend).unwrap();
    std::fs::write(
        frontend.join("index.html"),
        "<!doctype html><title>inbox</title>",
    )
    .unwrap();
    let site = production_studio::server::site(Arc::clone(&h.app), &frontend);
    let get = |uri: &str| Request::get(uri).body(Body::empty()).unwrap();

    // Deep links route in the browser, so any page path is the inbox.
    let response = site.clone().oneshot(get("/")).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert!(
        response.headers()["content-security-policy"]
            .to_str()
            .unwrap()
            .contains("default-src 'self'")
    );
    let response = site.clone().oneshot(get("/mmorpg/tasks/1")).await.unwrap();
    let body = response.into_body().collect().await.unwrap().to_bytes();
    assert!(body.starts_with(b"<!doctype html>"));
    // An unknown API path is a JSON refusal, not the page.
    let response = site.oneshot(get("/api/nothing")).await.unwrap();
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let body = response.into_body().collect().await.unwrap().to_bytes();
    assert_eq!(
        serde_json::from_slice::<Value>(&body).unwrap()["error"],
        "not_found"
    );
}

#[tokio::test]
async fn producers_point_references_that_every_member_reads_and_that_survive_a_restart() {
    let mut h = Harness::new();
    let catalogue = b"{\"format\":\"catalogue\"}";
    let body = json!({ "sha256": Sha256::of(catalogue), "bytes": catalogue.len(), "media_type": "application/json", "note": "mmorpg@abc" });
    async fn put(h: &Harness, token: &str, body: &Value) -> (StatusCode, Value) {
        let uri = "/api/projects/mmorpg/references/gameplay-geometry";
        h.call(Method::PUT, uri, token, Body::from(body.to_string()))
            .await
    }

    // Bytes must be uploaded first, of the declared length, and only producers point.
    let (status, error) = put(&h, MMORPG_PRODUCER, &body).await;
    assert_eq!(
        (status, error["error"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("missing_artifact"))
    );
    assert!(
        h.upload("mmorpg", MMORPG_PRODUCER, catalogue)
            .await
            .is_success()
    );
    let mut short = body.clone();
    short["bytes"] = json!(3);
    assert_eq!(
        put(&h, MMORPG_PRODUCER, &short).await.0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    assert_eq!(put(&h, &h.alice(), &body).await.0, StatusCode::FORBIDDEN);
    let (status, _) = h
        .call(
            Method::PUT,
            "/api/projects/mmorpg/references/Bad%20Name",
            MMORPG_PRODUCER,
            Body::from(body.to_string()),
        )
        .await;
    assert_ne!(status, StatusCode::NO_CONTENT);
    assert_eq!(
        put(&h, MMORPG_PRODUCER, &body).await.0,
        StatusCode::NO_CONTENT
    );
    // Pointing again at the same bytes records nothing.
    assert_eq!(
        put(&h, MMORPG_PRODUCER, &body).await.0,
        StatusCode::NO_CONTENT
    );
    let (_, audit) = h.get("/api/projects/mmorpg/audit", &h.alice()).await;
    let set: Vec<_> = audit["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|event| event["action"] == "reference_set")
        .collect();
    assert_eq!(set.len(), 1);
    assert!(set[0]["task"].is_null());

    // Every member reads it; another project's members do not.
    h.restart();
    let (status, listed) = h.get("/api/projects/mmorpg/references", &h.alice()).await;
    assert_eq!(status, StatusCode::OK);
    let reference = &listed["references"][0];
    assert_eq!(reference["name"], "gameplay-geometry");
    assert_eq!(reference["sha256"], json!(Sha256::of(catalogue)));
    assert_eq!(reference["note"], "mmorpg@abc");
    assert_eq!(reference["by"], "producer:asset-tooling");
    let (status, _) = h
        .get(
            "/api/projects/mmorpg/references",
            &h.issuer.token("bob", 10),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}
