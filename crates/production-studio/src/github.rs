//! Reviewer decisions and comments posted to the GitHub issue or pull request a task is linked
//! to (#1669, docs/PRODUCTION_STUDIO.md).
//!
//! A producer names the issue or pull request when it submits (`github_ref`, e.g.
//! `moenarch-games/mmorpg#1436`) or links a task later. When the service has a `[github]`
//! section, every decision and every reviewer comment on a linked task queues a [`Notice`] in the
//! project's outbox, saved in the same state write as the decision itself. A worker posts the
//! outbox with the server's token through the REST API:
//!
//! - **Durable**: a queued notice survives a restart; a review never waits for GitHub.
//! - **Retried with backoff** while GitHub is unreachable, refuses the token or limits the rate
//!   (30 s doubling to an hour, [`MAX_ATTEMPTS`] attempts); dropped at once when GitHub answers
//!   that the issue does not exist or takes no comment (404, 410, 422).
//! - **Idempotent**: each attempt is saved before it is sent, and each comment carries its
//!   notice ID in a hidden marker. A notice that was attempted before (an answer lost, a crash
//!   between posting and saving) first looks for its marker among the issue's comments and is
//!   only posted when none has it, so a restart never posts twice.
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use axum::body::Bytes;
use axum::http::{Method, Request, StatusCode, Uri, header};
use http_body_util::{BodyExt, Full, Limited};
use hyper_rustls::HttpsConnector;
use hyper_util::client::legacy::Client;
use hyper_util::client::legacy::connect::HttpConnector;
use hyper_util::rt::TokioExecutor;
use serde::{Deserialize, Serialize};

use crate::review::{Anchor, Comment, Decision, Verdict};
use crate::server::{App, unix_now};

/// How often a notice is attempted before it is dropped (about two days of retries).
pub const MAX_ATTEMPTS: u32 = 48;
const FIRST_RETRY_SECS: u64 = 30;
const LONGEST_RETRY_SECS: u64 = 3600;
const TIMEOUT: Duration = Duration::from_secs(15);
const MAX_ANSWER_BYTES: usize = 16 << 20;
/// Pages of 100 comments searched for an earlier attempt's marker.
const MAX_LOOKUP_PAGES: u32 = 20;
/// Notices sent in one pass of the worker.
const BATCH: usize = 50;
/// The environment variable holding the token when `[github]` names no `token_file`.
pub const TOKEN_ENV: &str = "PRODUCTION_STUDIO_GITHUB_TOKEN";
const DEFAULT_API_URL: &str = "https://api.github.com";

/// An issue or pull request: `owner/repository#number`.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct GithubRef {
    pub owner: String,
    pub repo: String,
    pub number: u64,
}

fn github_name(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 100
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
        && value != "."
        && value != ".."
}

impl TryFrom<String> for GithubRef {
    type Error = String;

    fn try_from(value: String) -> Result<Self, String> {
        const SHAPE: &str = "a GitHub reference is owner/repository#number";
        let (path, number) = value.split_once('#').ok_or(SHAPE)?;
        let (owner, repo) = path.split_once('/').ok_or(SHAPE)?;
        let number: u64 = number.parse().map_err(|_| SHAPE)?;
        if !github_name(owner) || !github_name(repo) || number == 0 {
            return Err(SHAPE.into());
        }
        Ok(Self {
            owner: owner.into(),
            repo: repo.into(),
            number,
        })
    }
}

impl From<GithubRef> for String {
    fn from(value: GithubRef) -> Self {
        value.to_string()
    }
}

impl std::fmt::Display for GithubRef {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}/{}#{}", self.owner, self.repo, self.number)
    }
}

/// `[github]`: post reviewer decisions and comments to linked issues and pull requests.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GithubConfig {
    /// The studio's public address, for the deep link in every comment
    /// (`https://moenarch.com/production-studio/`), ending in `/`.
    pub studio_url: String,
    /// A file holding the token for every owner without its own, relative to the configuration
    /// file. Without it that token is read from [`TOKEN_ENV`], if set.
    #[serde(default)]
    pub token_file: Option<String>,
    /// Token files of single owners (`moritzbrantner = "github-token-moritzbrantner"`), relative
    /// to the configuration file: a fine-grained token reaches the repositories of one owner.
    #[serde(default)]
    pub owner_token_files: BTreeMap<String, String>,
    /// The REST API root; only tests point it elsewhere.
    #[serde(default = "default_api_url")]
    pub api_url: String,
}

fn default_api_url() -> String {
    DEFAULT_API_URL.into()
}

/// The tokens posting uses: one per owner, and one for every other owner.
#[derive(Clone, Default)]
pub struct Tokens {
    pub default: Option<String>,
    /// By lowercase owner name.
    pub owners: BTreeMap<String, String>,
}

impl Tokens {
    fn of(&self, owner: &str) -> Option<&str> {
        self.owners
            .get(&owner.to_ascii_lowercase())
            .or(self.default.as_ref())
            .map(String::as_str)
    }
}

/// A token as a file or variable holds it: one line of printable characters.
fn one_token(text: &str, from: &str) -> Result<String, String> {
    let token = text.trim();
    if token.is_empty() || token.bytes().any(|byte| !byte.is_ascii_graphic()) {
        return Err(format!(
            "the GitHub token in {from} must be one line of printable characters"
        ));
    }
    Ok(token.to_owned())
}

impl GithubConfig {
    pub(crate) fn check(&self) -> Result<(), String> {
        let web = |url: &str| url.starts_with("https://") || url.starts_with("http://");
        if !web(&self.studio_url) || !self.studio_url.ends_with('/') {
            return Err("github.studio_url must be an http(s):// URL ending in /".into());
        }
        if !web(&self.api_url) || self.api_url.parse::<Uri>().is_err() {
            return Err("github.api_url must be an http(s):// URL".into());
        }
        if let Some(owner) = self
            .owner_token_files
            .keys()
            .find(|owner| !github_name(owner))
        {
            return Err(format!(
                "github.owner_token_files names {owner:?}, not a GitHub owner"
            ));
        }
        Ok(())
    }

    /// The tokens: the files named (relative to `config_dir`), and [`TOKEN_ENV`] when no
    /// `token_file` is named. At least one is required.
    pub fn tokens(&self, config_dir: &std::path::Path) -> Result<Tokens, String> {
        let read = |file: &str| {
            let path = config_dir.join(file);
            let text = std::fs::read_to_string(&path)
                .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
            one_token(&text, &path.display().to_string())
        };
        let default = match &self.token_file {
            Some(file) => Some(read(file)?),
            None => match std::env::var(TOKEN_ENV) {
                Ok(text) => Some(one_token(&text, TOKEN_ENV)?),
                Err(_) => None,
            },
        };
        let owners = self
            .owner_token_files
            .iter()
            .map(|(owner, file)| Ok((owner.to_ascii_lowercase(), read(file)?)))
            .collect::<Result<BTreeMap<_, _>, String>>()?;
        if default.is_none() && owners.is_empty() {
            return Err(format!(
                "[github] needs a token: token_file, owner_token_files or {TOKEN_ENV}"
            ));
        }
        Ok(Tokens { default, owners })
    }
}

/// One queued GitHub comment, saved in its project's outbox until it is posted or dropped.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Notice {
    /// Unique across studios and data directories: `<instance>:<project>:<audit seq>`.
    pub id: String,
    pub target: GithubRef,
    /// The comment, written when the event happened.
    pub body: String,
    pub queued_at: u64,
    #[serde(default)]
    pub attempts: u32,
    /// Not attempted before this Unix time.
    #[serde(default)]
    pub next_at: u64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub last_error: String,
}

/// The hidden line that identifies the comment of notice `id`.
#[must_use]
pub fn marker(id: &str) -> String {
    format!("<!-- production-studio notice {id} -->")
}

/// The wait after attempt `attempts` (1-based) before the next one.
#[must_use]
pub fn backoff(attempts: u32) -> u64 {
    let doublings = attempts.saturating_sub(1).min(16);
    (FIRST_RETRY_SECS << doublings).min(LONGEST_RETRY_SECS)
}

/// What a comment is about: one task revision of one project.
pub struct Subject<'a> {
    /// The studio's public address, ending in `/`.
    pub studio_url: &'a str,
    pub project: &'a str,
    pub task: u64,
    pub asset: &'a str,
}

impl Subject<'_> {
    fn link(&self, revision: u32, comment: Option<u32>) -> String {
        let mut link = format!(
            "{}#/{}/tasks/{}/r/{revision}",
            self.studio_url, self.project, self.task
        );
        if let Some(comment) = comment {
            link.push_str(&format!("/c/{comment}"));
        }
        link
    }

    fn heading(&self, what: &str, revision: u32) -> String {
        format!(
            "**Production Studio** · {what} · `{}` task {} `{}`, revision {revision}",
            self.project, self.task, self.asset
        )
    }
}

/// Text inside inline code: no backticks or line breaks.
fn code(value: &str) -> String {
    let flat: String = value
        .chars()
        .map(|c| match c {
            '`' => '\'',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect();
    format!("`{flat}`")
}

/// The reviewer's text as a Markdown quote.
fn quote(text: &str) -> String {
    text.trim_end()
        .lines()
        .map(|line| {
            if line.trim().is_empty() {
                ">".to_owned()
            } else {
                format!("> {line}")
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Where a comment points, or `None` when it names no part.
#[must_use]
pub fn describe_anchor(anchor: &Anchor) -> Option<String> {
    let mut parts = Vec::new();
    if let Some(component) = &anchor.component {
        parts.push(format!("component {}", code(component)));
    }
    if let Some(lod) = anchor.lod {
        parts.push(format!("LOD {lod}"));
    }
    match (&anchor.clip, anchor.time_ms) {
        (Some(clip), Some(ms)) => parts.push(format!(
            "clip {} at {}.{:03} s",
            code(clip),
            ms / 1000,
            ms % 1000
        )),
        (Some(clip), None) => parts.push(format!("clip {}", code(clip))),
        (None, Some(ms)) => parts.push(format!("at {}.{:03} s", ms / 1000, ms % 1000)),
        (None, None) => {}
    }
    if let Some(camera) = &anchor.camera {
        parts.push(format!("camera {}", code(camera)));
    }
    if let Some(layer) = &anchor.layer {
        parts.push(format!("layer {}", code(layer)));
    }
    (!parts.is_empty()).then(|| parts.join(" · "))
}

/// The comment reporting `decision`.
#[must_use]
pub fn decision_body(id: &str, subject: &Subject<'_>, decision: &Decision) -> String {
    let verdict = match decision.verdict {
        Verdict::Approve => "**Approved**",
        Verdict::RequestChanges => "**Changes requested**",
        Verdict::Reject => "**Rejected**",
    };
    let mut body = format!(
        "{}\n{}\n",
        marker(id),
        subject.heading(verdict, decision.revision)
    );
    if !decision.note.trim().is_empty() {
        body.push('\n');
        body.push_str(&quote(&decision.note));
        body.push('\n');
    }
    body.push_str(&format!(
        "\n[Open revision {} in the studio]({})\n",
        decision.revision,
        subject.link(decision.revision, None)
    ));
    body
}

/// The comment reporting a reviewer's `comment`.
#[must_use]
pub fn comment_body(id: &str, subject: &Subject<'_>, comment: &Comment) -> String {
    let mut body = format!(
        "{}\n{}\n",
        marker(id),
        subject.heading("comment", comment.revision)
    );
    if let Some(anchor) = describe_anchor(&comment.anchor) {
        body.push_str(&format!("On {anchor}\n"));
    }
    body.push('\n');
    body.push_str(&quote(&comment.body));
    body.push_str(&format!(
        "\n\n[Open comment {} in the studio]({})\n",
        comment.id,
        subject.link(comment.revision, Some(comment.id))
    ));
    body
}

/// `secs` after the Unix epoch as an ISO 8601 UTC time.
#[must_use]
pub fn iso8601(secs: u64) -> String {
    let days = i64::try_from(secs / 86_400).unwrap_or(i64::MAX / 2);
    let rest = secs % 86_400;
    // Howard Hinnant's civil_from_days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rest / 3600,
        rest / 60 % 60,
        rest % 60
    )
}

/// What became of one attempt.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Delivery {
    /// The comment was posted, or an earlier attempt had posted it.
    Posted,
    /// Try again later: GitHub was unreachable, refused the token or limited the rate.
    Retry(String),
    /// GitHub will never take it: no such issue, or it takes no comment.
    Drop(String),
}

type HttpsClient = Client<HttpsConnector<HttpConnector>, Full<Bytes>>;

/// The GitHub REST API with the server's tokens.
pub struct Github {
    api: String,
    tokens: Tokens,
    client: HttpsClient,
}

impl Github {
    /// A client of the API at `api_url` (HTTPS, or plain HTTP for a test double).
    pub fn new(api_url: &str, tokens: Tokens) -> Result<Self, String> {
        let mut roots = rustls::RootCertStore::empty();
        roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        let tls = rustls::ClientConfig::builder_with_provider(Arc::new(
            rustls::crypto::ring::default_provider(),
        ))
        .with_safe_default_protocol_versions()
        .map_err(|error| error.to_string())?
        .with_root_certificates(roots)
        .with_no_client_auth();
        let connector = hyper_rustls::HttpsConnectorBuilder::new()
            .with_tls_config(tls)
            .https_or_http()
            .enable_http1()
            .build();
        Ok(Self {
            api: api_url.trim_end_matches('/').to_owned(),
            tokens,
            client: Client::builder(TokioExecutor::new()).build(connector),
        })
    }

    async fn send(
        &self,
        method: Method,
        path: &str,
        token: &str,
        body: Option<Vec<u8>>,
    ) -> Result<(StatusCode, Bytes), String> {
        let uri: Uri = format!("{}{path}", self.api)
            .parse()
            .map_err(|error| format!("bad request URI: {error}"))?;
        let mut request = Request::builder()
            .method(method)
            .uri(uri)
            .header(header::ACCEPT, "application/vnd.github+json")
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .header(header::USER_AGENT, "production-studio")
            .header("x-github-api-version", "2022-11-28");
        if body.is_some() {
            request = request.header(header::CONTENT_TYPE, "application/json");
        }
        let request = request
            .body(Full::new(Bytes::from(body.unwrap_or_default())))
            .map_err(|error| error.to_string())?;
        let exchange = async {
            let response = self
                .client
                .request(request)
                .await
                .map_err(|error| format!("GitHub unreachable: {error}"))?;
            let status = response.status();
            let body = Limited::new(response.into_body(), MAX_ANSWER_BYTES)
                .collect()
                .await
                .map_err(|error| format!("GitHub answer unreadable: {error}"))?
                .to_bytes();
            Ok((status, body))
        };
        tokio::time::timeout(TIMEOUT, exchange)
            .await
            .map_err(|_| "GitHub did not answer in time".to_owned())?
    }

    fn comments_path(target: &GithubRef) -> String {
        format!(
            "/repos/{}/{}/issues/{}/comments",
            target.owner, target.repo, target.number
        )
    }

    fn refused(status: StatusCode, target: &GithubRef) -> Delivery {
        let message = format!("GitHub answered {status} for {target}");
        match status {
            StatusCode::NOT_FOUND | StatusCode::GONE | StatusCode::UNPROCESSABLE_ENTITY => {
                Delivery::Drop(message)
            }
            _ => Delivery::Retry(message),
        }
    }

    /// Whether a comment on the notice's issue already carries its marker.
    async fn already_posted(&self, notice: &Notice, token: &str) -> Result<bool, Delivery> {
        #[derive(Deserialize)]
        struct Posted {
            #[serde(default)]
            body: Option<String>,
        }
        let marker = marker(&notice.id);
        // Comments touched since a minute before the notice was queued: it cannot be older.
        let since = iso8601(notice.queued_at.saturating_sub(60));
        for page in 1..=MAX_LOOKUP_PAGES {
            let path = format!(
                "{}?since={since}&per_page=100&page={page}",
                Self::comments_path(&notice.target)
            );
            let (status, body) = self
                .send(Method::GET, &path, token, None)
                .await
                .map_err(Delivery::Retry)?;
            if !status.is_success() {
                return Err(Self::refused(status, &notice.target));
            }
            let comments: Vec<Posted> = serde_json::from_slice(&body)
                .map_err(|error| Delivery::Retry(format!("GitHub comments unreadable: {error}")))?;
            if comments
                .iter()
                .any(|comment| comment.body.as_deref().is_some_and(|b| b.contains(&marker)))
            {
                return Ok(true);
            }
            if comments.len() < 100 {
                return Ok(false);
            }
        }
        Ok(false)
    }

    /// Posts `notice`. A notice attempted before (`retried`) is only posted when no comment
    /// carries its marker yet.
    pub async fn deliver(&self, notice: &Notice, retried: bool) -> Delivery {
        let Some(token) = self.tokens.of(&notice.target.owner) else {
            return Delivery::Retry(format!(
                "no GitHub token for {}: add one to owner_token_files or set token_file",
                notice.target.owner
            ));
        };
        if retried {
            match self.already_posted(notice, token).await {
                Ok(true) => return Delivery::Posted,
                Ok(false) => {}
                Err(delivery) => return delivery,
            }
        }
        let body =
            serde_json::to_vec(&serde_json::json!({ "body": notice.body })).unwrap_or_default();
        match self
            .send(
                Method::POST,
                &Self::comments_path(&notice.target),
                token,
                Some(body),
            )
            .await
        {
            Ok((status, _)) if status.is_success() => Delivery::Posted,
            Ok((status, _)) => Self::refused(status, &notice.target),
            Err(message) => Delivery::Retry(message),
        }
    }
}

async fn on_studio<T: Send + 'static>(
    app: &Arc<App>,
    work: impl FnOnce(&App) -> T + Send + 'static,
) -> Option<T> {
    let app = Arc::clone(app);
    tokio::task::spawn_blocking(move || work(&app)).await.ok()
}

/// Attempts every notice due at `now` once; returns how many were posted.
pub async fn deliver_due(app: &Arc<App>, github: &Github, now: u64) -> usize {
    let Some(Ok(due)) = on_studio(app, move |app| app.studio.due_notices(now, BATCH)).await else {
        return 0;
    };
    let mut posted = 0;
    for (project, notice) in due {
        // The attempt is saved before it is sent: a crash after sending is then known as a retry.
        let (begun_project, id) = (project.clone(), notice.id.clone());
        let begun = on_studio(app, move |app| {
            app.studio.begin_notice(&begun_project, &id, now)
        })
        .await;
        let previous = match begun {
            Some(Ok(Some(previous))) => previous,
            Some(Ok(None)) => continue,
            Some(Err(error)) => {
                eprintln!("GitHub notice {}: not attempted: {error}", notice.id);
                break;
            }
            None => break,
        };
        let delivery = github.deliver(&notice, previous > 0).await;
        if delivery == Delivery::Posted {
            posted += 1;
        }
        let id = notice.id.clone();
        let finished = on_studio(app, move |app| {
            app.studio.finish_notice(&project, &id, &delivery)
        })
        .await;
        if let Some(Err(error)) = finished {
            eprintln!("GitHub notice {}: outcome not saved: {error}", notice.id);
        }
    }
    posted
}

/// Posts the outbox until the process stops: whenever a notice is queued, and when the next
/// retry is due.
pub async fn run(app: Arc<App>, github: Github) {
    let Some(wake) = app.studio.github_wake() else {
        return;
    };
    loop {
        deliver_due(&app, &github, unix_now()).await;
        let next = on_studio(&app, |app| app.studio.next_notice_at())
            .await
            .and_then(Result::ok)
            .flatten();
        let wait = next.map_or(LONGEST_RETRY_SECS, |at| {
            at.saturating_sub(unix_now()).clamp(1, LONGEST_RETRY_SECS)
        });
        tokio::select! {
            () = wake.notified() => {}
            () = tokio::time::sleep(Duration::from_secs(wait)) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::review::Role;

    #[test]
    fn references_parse_and_print() {
        let parsed = GithubRef::try_from("moenarch-games/mmorpg#1436".to_owned()).unwrap();
        assert_eq!(parsed.owner, "moenarch-games");
        assert_eq!(parsed.number, 1436);
        assert_eq!(parsed.to_string(), "moenarch-games/mmorpg#1436");
        for bad in [
            "mmorpg#1", "a/b", "a/b#0", "a/b#x", "a/../b#1", "a b/c#1", "a/..#1", "/b#1",
        ] {
            assert!(GithubRef::try_from(bad.to_owned()).is_err(), "{bad}");
        }
    }

    #[test]
    fn backoff_doubles_to_an_hour() {
        assert_eq!(backoff(1), 30);
        assert_eq!(backoff(2), 60);
        assert_eq!(backoff(8), 3600);
        assert_eq!(backoff(MAX_ATTEMPTS), 3600);
    }

    #[test]
    fn times_are_iso8601() {
        assert_eq!(iso8601(0), "1970-01-01T00:00:00Z");
        assert_eq!(iso8601(951_782_400), "2000-02-29T00:00:00Z");
        assert_eq!(iso8601(1_796_687_999), "2026-12-07T23:59:59Z");
    }

    #[test]
    fn comments_carry_the_decision_text_anchor_and_link_but_no_reviewer_id() {
        let subject = Subject {
            studio_url: "https://studio.example/",
            project: "mmorpg",
            task: 7,
            asset: "figure/ranger",
        };
        let decision = Decision {
            revision: 2,
            verdict: Verdict::RequestChanges,
            reviewer: "reviewer:https://id.example#alice".into(),
            note: "Sleeves clip.\n\nFix the `elbow`.".into(),
            at: 0,
        };
        let body = decision_body("s1:mmorpg:9", &subject, &decision);
        assert_eq!(
            body,
            "<!-- production-studio notice s1:mmorpg:9 -->\n\
             **Production Studio** · **Changes requested** · `mmorpg` task 7 `figure/ranger`, revision 2\n\
             \n\
             > Sleeves clip.\n\
             >\n\
             > Fix the `elbow`.\n\
             \n\
             [Open revision 2 in the studio](https://studio.example/#/mmorpg/tasks/7/r/2)\n"
        );
        assert!(!body.contains("alice"));
        let comment = Comment {
            id: 3,
            revision: 2,
            author: "reviewer:https://id.example#alice".into(),
            role: Role::Reviewer,
            body: "Knee pops here.".into(),
            anchor: Anchor {
                component: Some("legs".into()),
                lod: Some(1),
                clip: Some("run`fast".into()),
                time_ms: Some(1250),
                camera: Some("orbit".into()),
                layer: None,
            },
            at: 0,
        };
        let body = comment_body("s1:mmorpg:10", &subject, &comment);
        assert!(body.contains(
            "On component `legs` · LOD 1 · clip `run'fast` at 1.250 s · camera `orbit`\n"
        ));
        assert!(body.contains("> Knee pops here."));
        assert!(body.contains("(https://studio.example/#/mmorpg/tasks/7/r/2/c/3)"));
        assert!(!body.contains("alice"));
    }
}
