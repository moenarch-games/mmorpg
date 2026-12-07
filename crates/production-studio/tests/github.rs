//! Reviewer decisions and comments posted to the linked GitHub issue (#1669), end to end against
//! a fake GitHub REST API: what is posted, that a GitHub outage never blocks a review, and that
//! neither a lost answer nor a restart ever posts a comment twice.
use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::path::Path;
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::Body;
use axum::extract::{Path as Route, State};
use axum::http::{HeaderMap, Method, Request, StatusCode};
use axum::routing::get;
use http_body_util::BodyExt;
use production_studio::auth::{Access, Config, DevTokens};
use production_studio::github::{self, Github};
use production_studio::manifest::Sha256;
use production_studio::server::{App, router, unix_now};
use production_studio::studio::Studio;
use serde_json::{Value, json};
use tower::ServiceExt;

const REVIEWER: &str = "dev-reviewer-test";
const PRODUCER: &str = "dev-producer-test";
const GITHUB_TOKEN: &str = "github-token-never-posted";
const OWNER_TOKEN: &str = "github-token-of-moritzbrantner";
const ISSUE: &str = "moenarch-games/mmorpg#1436";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Mode {
    Up,
    /// Every request answers 503.
    Down,
    /// Comments are stored, but the answer is lost (502).
    LoseAnswer,
    /// The issue does not exist (404).
    Missing,
}

#[derive(Default)]
struct Fake {
    mode: Option<Mode>,
    /// Comment bodies by `owner/repo#number`.
    comments: BTreeMap<String, Vec<String>>,
    posts: usize,
    authorizations: Vec<String>,
}

type Shared = Arc<Mutex<Fake>>;

async fn list(
    State(fake): State<Shared>,
    Route((owner, repo, number)): Route<(String, String, u64)>,
) -> (StatusCode, axum::Json<Value>) {
    let fake = fake.lock().unwrap();
    match fake.mode.unwrap_or(Mode::Up) {
        Mode::Down => (StatusCode::SERVICE_UNAVAILABLE, axum::Json(json!({}))),
        Mode::Missing => (StatusCode::NOT_FOUND, axum::Json(json!({}))),
        Mode::Up | Mode::LoseAnswer => {
            let bodies = fake
                .comments
                .get(&format!("{owner}/{repo}#{number}"))
                .cloned()
                .unwrap_or_default();
            let listed: Vec<Value> = bodies
                .into_iter()
                .enumerate()
                .map(|(id, body)| json!({ "id": id, "body": body }))
                .collect();
            (StatusCode::OK, axum::Json(Value::Array(listed)))
        }
    }
}

async fn post(
    State(fake): State<Shared>,
    Route((owner, repo, number)): Route<(String, String, u64)>,
    headers: HeaderMap,
    axum::Json(body): axum::Json<Value>,
) -> StatusCode {
    let mut fake = fake.lock().unwrap();
    fake.authorizations.push(
        headers
            .get("authorization")
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default()
            .to_owned(),
    );
    let mode = fake.mode.unwrap_or(Mode::Up);
    match mode {
        Mode::Down => return StatusCode::SERVICE_UNAVAILABLE,
        Mode::Missing => return StatusCode::NOT_FOUND,
        Mode::Up | Mode::LoseAnswer => {}
    }
    fake.posts += 1;
    fake.comments
        .entry(format!("{owner}/{repo}#{number}"))
        .or_default()
        .push(body["body"].as_str().unwrap_or_default().to_owned());
    if mode == Mode::LoseAnswer {
        StatusCode::BAD_GATEWAY
    } else {
        StatusCode::CREATED
    }
}

async fn fake_github(fake: Shared) -> SocketAddr {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let app = Router::new()
        .route(
            "/repos/{owner}/{repo}/issues/{number}/comments",
            get(list).post(post),
        )
        .with_state(fake);
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    address
}

struct Harness {
    dir: tempfile::TempDir,
    fake: Shared,
    api: SocketAddr,
    app: Arc<App>,
    github: Github,
}

fn open(dir: &Path, api: SocketAddr) -> (Arc<App>, Github) {
    std::fs::write(dir.join("github-token"), format!("{GITHUB_TOKEN}\n")).unwrap();
    std::fs::write(dir.join("github-token-moritzbrantner"), OWNER_TOKEN).unwrap();
    let path = dir.join("studio.toml");
    std::fs::write(
        &path,
        format!(
            r#"
[github]
studio_url = "https://studio.test/"
token_file = "github-token"
owner_token_files = {{ MoritzBrantner = "github-token-moritzbrantner" }}
api_url = "http://{api}"

[[projects]]
id = "mmorpg"
title = "MMORPG"
"#
        ),
    )
    .unwrap();
    let config = Config::load(&path).unwrap();
    let section = config.github.clone().unwrap();
    let github = Github::new(&section.api_url, section.tokens(dir).unwrap()).unwrap();
    let dev = DevTokens {
        reviewer: REVIEWER.into(),
        producer: PRODUCER.into(),
    };
    let access = Access::new(config, None, Some(dev));
    let studio = Studio::open(&dir.join("data"), access.project_ids())
        .unwrap()
        .with_github(&section.studio_url);
    (Arc::new(App::new(studio, access)), github)
}

impl Harness {
    async fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let fake = Shared::default();
        let address = fake_github(Arc::clone(&fake)).await;
        let (app, github) = open(dir.path(), address);
        Self {
            dir,
            fake,
            api: address,
            app,
            github,
        }
    }

    /// The service after a restart over the same data and fake.
    fn restart(&mut self) {
        (self.app, self.github) = open(self.dir.path(), self.api);
    }

    fn set_mode(&self, mode: Mode) {
        self.fake.lock().unwrap().mode = Some(mode);
    }

    fn posted(&self, issue: &str) -> Vec<String> {
        self.fake
            .lock()
            .unwrap()
            .comments
            .get(issue)
            .cloned()
            .unwrap_or_default()
    }

    fn notices(&self) -> Vec<github::Notice> {
        self.app.studio.notices("mmorpg").unwrap()
    }

    async fn deliver(&self, now: u64) -> usize {
        github::deliver_due(&self.app, &self.github, now).await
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
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    async fn send(
        &self,
        method: Method,
        uri: &str,
        token: &str,
        body: Value,
    ) -> (StatusCode, Value) {
        self.call(method, uri, token, Body::from(body.to_string()))
            .await
    }

    /// Uploads and submits a candidate of `asset`, linked to `github_ref` when given.
    async fn submit(
        &self,
        asset: &str,
        model: &[u8],
        github_ref: Option<&str>,
    ) -> (StatusCode, Value) {
        for bytes in [b"{\"candidate\":1}".as_slice(), model] {
            let uri = format!("/api/projects/mmorpg/blobs/{}", Sha256::of(bytes));
            let (status, _) = self
                .call(Method::PUT, &uri, PRODUCER, Body::from(bytes.to_vec()))
                .await;
            assert!(status.is_success());
        }
        let reference = |name: &str, bytes: &[u8]| json!({ "name": name, "sha256": Sha256::of(bytes), "bytes": bytes.len() });
        let mut manifest = json!({
            "schema": "production-studio/candidate/1",
            "asset": asset,
            "candidate": reference("candidate.json", b"{\"candidate\":1}"),
            "artifacts": [reference("lod0.glb", model)],
            "game_revision": "mmorpg@ce91f31d",
        });
        if let Some(github_ref) = github_ref {
            // asset-tooling writes the issue's camelCase name; snake_case is accepted as well.
            manifest["githubRef"] = json!(github_ref);
        }
        self.send(
            Method::POST,
            "/api/projects/mmorpg/tasks",
            PRODUCER,
            manifest,
        )
        .await
    }

    async fn decide(&self, task: u64, verdict: &str, note: &str) -> StatusCode {
        let uri = format!("/api/projects/mmorpg/tasks/{task}/decisions");
        let body = json!({ "revision": 1, "verdict": verdict, "note": note });
        self.send(Method::POST, &uri, REVIEWER, body).await.0
    }
}

#[tokio::test]
async fn decisions_and_reviewer_comments_reach_the_linked_issue_once() {
    let h = Harness::new().await;
    let (status, submitted) = h.submit("figure/ranger", b"model-1", Some(ISSUE)).await;
    assert_eq!(status, StatusCode::CREATED);
    let (_, task) = h
        .call(
            Method::GET,
            "/api/projects/mmorpg/tasks/1",
            REVIEWER,
            Body::empty(),
        )
        .await;
    assert_eq!(task["github_ref"], ISSUE);
    let (_, tasks) = h
        .call(
            Method::GET,
            "/api/projects/mmorpg/tasks",
            REVIEWER,
            Body::empty(),
        )
        .await;
    assert_eq!(tasks["tasks"][0]["github_ref"], ISSUE);
    // The link is not reviewed content: the same candidate unlinked is the same submission.
    let (status, again) = h.submit("figure/ranger", b"model-1", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(again["identity"], submitted["identity"]);

    // A producer's comment and a claim stay in the studio.
    let comments = "/api/projects/mmorpg/tasks/1/comments";
    let (status, _) = h
        .send(
            Method::POST,
            comments,
            PRODUCER,
            json!({ "revision": 1, "body": "Rebuilt with fixed weights." }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, _) = h
        .send(
            Method::POST,
            "/api/projects/mmorpg/tasks/1/claim",
            REVIEWER,
            json!({ "revision": 1 }),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert!(h.notices().is_empty());

    let anchor =
        json!({ "component": "legs", "lod": 1, "clip": "run", "time_ms": 1250, "camera": "orbit" });
    let (status, comment) = h
        .send(
            Method::POST,
            comments,
            REVIEWER,
            json!({ "revision": 1, "body": "The knee pops here.", "anchor": anchor }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(
        h.decide(1, "request_changes", "Sleeves clip through the elbow.")
            .await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(h.notices().len(), 2);

    assert_eq!(h.deliver(unix_now()).await, 2);
    let posted = h.posted(ISSUE);
    assert_eq!(posted.len(), 2, "{posted:?}");
    let comment_link = format!(
        "https://studio.test/#/mmorpg/tasks/1/r/1/c/{}",
        comment["id"]
    );
    assert!(posted[0].contains("comment · `mmorpg` task 1 `figure/ranger`, revision 1"));
    assert!(
        posted[0].contains("On component `legs` · LOD 1 · clip `run` at 1.250 s · camera `orbit`")
    );
    assert!(posted[0].contains("> The knee pops here."));
    assert!(posted[0].contains(&comment_link));
    assert!(
        posted[1].contains("**Changes requested** · `mmorpg` task 1 `figure/ranger`, revision 1")
    );
    assert!(posted[1].contains("> Sleeves clip through the elbow."));
    assert!(posted[1].contains("(https://studio.test/#/mmorpg/tasks/1/r/1)"));
    for body in &posted {
        assert!(body.starts_with("<!-- production-studio notice "));
        assert!(!body.contains(GITHUB_TOKEN) && !body.contains(REVIEWER) && !body.contains("dev"));
    }
    assert!(
        h.fake
            .lock()
            .unwrap()
            .authorizations
            .iter()
            .all(|value| value == &format!("Bearer {GITHUB_TOKEN}"))
    );
    assert!(h.notices().is_empty());
    assert_eq!(h.deliver(unix_now() + 7200).await, 0);
    assert_eq!(h.posted(ISSUE).len(), 2);

    // A task without a link posts nothing.
    let (status, _) = h.submit("figure/warden", b"model-2", None).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(h.decide(2, "approve", "").await, StatusCode::NO_CONTENT);
    assert!(h.notices().is_empty());

    // A producer links it later; reviewers cannot, and a malformed reference is refused.
    let link = "/api/projects/mmorpg/tasks/2/github";
    let other = "moritzbrantner/asset-tooling#913";
    let (status, _) = h
        .send(Method::PUT, link, REVIEWER, json!({ "github_ref": other }))
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = h
        .send(
            Method::PUT,
            link,
            PRODUCER,
            json!({ "github_ref": "asset-tooling#913" }),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let (status, _) = h
        .send(Method::PUT, link, PRODUCER, json!({ "github_ref": other }))
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, audit) = h
        .call(
            Method::GET,
            "/api/projects/mmorpg/audit",
            PRODUCER,
            Body::empty(),
        )
        .await;
    assert!(
        audit["events"]
            .as_array()
            .unwrap()
            .iter()
            .any(|event| event["action"] == "github_linked" && event["detail"] == other)
    );
    let (status, _) = h
        .send(
            Method::POST,
            link.replace("github", "comments").as_str(),
            REVIEWER,
            json!({ "revision": 1, "body": "Looks right now." }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(h.deliver(unix_now()).await, 1);
    assert_eq!(h.posted(other).len(), 1);
    // The owner's own token posts there.
    assert_eq!(
        h.fake.lock().unwrap().authorizations.last().unwrap(),
        &format!("Bearer {OWNER_TOKEN}")
    );
    assert!(h.posted(other)[0].contains("`figure/warden`"));
}

#[tokio::test]
async fn a_github_outage_never_blocks_a_review_and_nothing_posts_twice() {
    let mut h = Harness::new().await;
    assert_eq!(
        h.submit("figure/ranger", b"model-1", Some(ISSUE)).await.0,
        StatusCode::CREATED
    );

    // Queued, then the service restarts before posting: the notice survives and posts once.
    let comments = "/api/projects/mmorpg/tasks/1/comments";
    let (status, _) = h
        .send(
            Method::POST,
            comments,
            REVIEWER,
            json!({ "revision": 1, "body": "First look." }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);
    h.restart();
    assert_eq!(h.notices().len(), 1);
    assert_eq!(h.deliver(unix_now()).await, 1);
    assert_eq!(h.posted(ISSUE).len(), 1);

    // GitHub is down: the decision still lands, and its notice waits with backoff.
    h.set_mode(Mode::Down);
    assert_eq!(
        h.decide(1, "reject", "Wrong silhouette.").await,
        StatusCode::NO_CONTENT
    );
    let (_, task) = h
        .call(
            Method::GET,
            "/api/projects/mmorpg/tasks/1",
            REVIEWER,
            Body::empty(),
        )
        .await;
    assert_eq!(task["state"], "rejected");
    let now = unix_now();
    assert_eq!(h.deliver(now).await, 0);
    let waiting = h.notices();
    assert_eq!(waiting.len(), 1);
    assert_eq!(waiting[0].attempts, 1);
    assert_eq!(waiting[0].next_at, now + 30);
    assert!(
        waiting[0].last_error.contains("503"),
        "{}",
        waiting[0].last_error
    );
    assert_eq!(h.deliver(now + 29).await, 0, "not due yet");
    assert_eq!(h.notices()[0].attempts, 1);

    // GitHub stores the comment but the answer is lost: still queued, posted once.
    h.set_mode(Mode::LoseAnswer);
    assert_eq!(h.deliver(now + 30).await, 0);
    assert_eq!(h.posted(ISSUE).len(), 2);
    assert_eq!(h.notices()[0].attempts, 2);

    // After a restart the retry finds its marker on the issue and does not post again.
    h.restart();
    h.set_mode(Mode::Up);
    assert_eq!(h.notices().len(), 1);
    assert_eq!(h.deliver(now + 90).await, 1);
    assert!(h.notices().is_empty());
    let posted = h.posted(ISSUE);
    assert_eq!(posted.len(), 2, "{posted:?}");
    assert_eq!(h.fake.lock().unwrap().posts, 2);
    assert!(posted[1].contains("**Rejected**") && posted[1].contains("> Wrong silhouette."));
    h.restart();
    assert!(h.notices().is_empty());
    assert_eq!(h.deliver(now + 7200).await, 0);
    assert_eq!(h.posted(ISSUE).len(), 2);
}

#[tokio::test]
async fn a_notice_for_a_missing_issue_is_dropped() {
    let h = Harness::new().await;
    assert_eq!(
        h.submit(
            "figure/ranger",
            b"model-1",
            Some("moenarch-games/mmorpg#999999")
        )
        .await
        .0,
        StatusCode::CREATED
    );
    h.set_mode(Mode::Missing);
    assert_eq!(h.decide(1, "approve", "").await, StatusCode::NO_CONTENT);
    assert_eq!(h.deliver(unix_now()).await, 0);
    assert!(h.notices().is_empty());
    assert_eq!(h.fake.lock().unwrap().posts, 0);
}
