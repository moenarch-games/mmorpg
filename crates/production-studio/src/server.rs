//! The HTTP API (docs/PRODUCTION_STUDIO.md). Every route under `/api/projects` needs a
//! credential (a bearer token, or a Moenarch session cookie where configured) of a member of that
//! project; another project's tasks answer 404.
use std::net::SocketAddr;
use std::sync::Arc;

use axum::Router;
use axum::body::Bytes;
use axum::extract::{ConnectInfo, DefaultBodyLimit, Path, Query, Request, State};
use axum::http::{HeaderMap, Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Json, Response};
use axum::routing::{any, get, post, put};
use serde::Deserialize;
use serde_json::json;
use tower_http::services::{ServeDir, ServeFile};

use crate::auth::{Access, Identity};
use crate::limit::FailureLimit;
use crate::manifest::{MAX_ARTIFACT_BYTES, Manifest, SCHEMA, Sha256};
use crate::review::{
    Actor, Claim, Decide, Integrate, LinkGithub, NewComment, Refusal, Revise, SetReference,
    TaskState,
};
use crate::session::{SessionError, session_cookie};
use crate::studio::Studio;

pub const DEFAULT_PORT: u16 = 8738;

/// The studio and who may use it.
pub struct App {
    pub studio: Studio,
    pub access: Access,
    /// Failed authentication per client address.
    pub failures: FailureLimit,
}

impl App {
    #[must_use]
    pub fn new(studio: Studio, access: Access) -> Self {
        Self {
            studio,
            access,
            failures: FailureLimit::default(),
        }
    }
}

type Shared = State<Arc<App>>;

/// The current Unix time in seconds.
#[must_use]
pub fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

/// An API error: a status and a JSON body `{ "error": kind, "message": text }`.
pub struct ApiError(StatusCode, &'static str, String);

impl From<Refusal> for ApiError {
    fn from(refusal: Refusal) -> Self {
        let message = refusal.to_string();
        let (status, kind) = match refusal {
            Refusal::NotFound => (StatusCode::NOT_FOUND, "not_found"),
            Refusal::Forbidden(_) => (StatusCode::FORBIDDEN, "forbidden"),
            Refusal::Invalid(_) => (StatusCode::UNPROCESSABLE_ENTITY, "invalid"),
            Refusal::Stale(_) => (StatusCode::CONFLICT, "stale"),
            Refusal::Conflict(_) => (StatusCode::CONFLICT, "conflict"),
            Refusal::Missing(_) => (StatusCode::UNPROCESSABLE_ENTITY, "missing_artifact"),
            Refusal::Tampered(_) => (StatusCode::UNPROCESSABLE_ENTITY, "digest_mismatch"),
            Refusal::Storage(_) => (StatusCode::INTERNAL_SERVER_ERROR, "storage"),
        };
        Self(status, kind, message)
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let Self(status, kind, message) = self;
        (status, Json(json!({ "error": kind, "message": message }))).into_response()
    }
}

type ApiResult<T> = Result<T, ApiError>;

fn unauthorized(message: &str) -> ApiError {
    ApiError(StatusCode::UNAUTHORIZED, "unauthorized", message.into())
}

/// Who the request is: its bearer credential, or else its Moenarch session cookie.
async fn identity(app: &App, headers: &HeaderMap) -> ApiResult<Identity> {
    if let Some(value) = headers.get(header::AUTHORIZATION) {
        let bearer = value
            .to_str()
            .ok()
            .and_then(|value| value.strip_prefix("Bearer "))
            .ok_or_else(|| unauthorized("send Authorization: Bearer <token>"))?;
        return app
            .access
            .authenticate(bearer.trim(), unix_now())
            .map_err(unauthorized);
    }
    let Some(sessions) = app.access.sessions() else {
        return Err(unauthorized("send Authorization: Bearer <token>"));
    };
    let Some(token) = session_cookie(headers) else {
        return Err(unauthorized("sign in with your Moenarch account"));
    };
    match sessions.verify(token, unix_now()).await {
        Ok(principal) => Ok(Identity::Reviewer(principal)),
        Err(SessionError::SignedOut) => Err(unauthorized(
            "your Moenarch session has ended; sign in again",
        )),
        Err(SessionError::Unavailable) => Err(ApiError(
            StatusCode::SERVICE_UNAVAILABLE,
            "accounts_unavailable",
            "the Moenarch account service did not answer; try again shortly".into(),
        )),
    }
}

/// The caller acting in `project`; a project the caller is not a member of does not exist.
async fn actor(app: &App, headers: &HeaderMap, project: &str) -> ApiResult<Actor> {
    let identity = identity(app, headers).await?;
    app.access
        .actor(&identity, project)
        .ok_or_else(|| Refusal::NotFound.into())
}

/// The client address the failure limit counts by: the reverse proxy's header when configured,
/// else the connection's peer.
fn client_key(app: &App, request: &Request) -> String {
    if let Some(name) = app.access.client_ip_header() {
        return request
            .headers()
            .get(name)
            .and_then(|value| value.to_str().ok())
            .map_or("unknown", str::trim)
            .chars()
            .take(64)
            .collect();
    }
    request
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map_or_else(|| "local".into(), |info| info.0.ip().to_string())
}

/// Whether a request writes on the strength of a session cookie from another origin. Browsers
/// send `Origin` with every non-GET request, so a write without the account service's own origin
/// is refused (cross-site request forgery), as the account service refuses its own.
fn cross_origin_cookie_write(app: &App, request: &Request) -> bool {
    let Some(sessions) = app.access.sessions() else {
        return false;
    };
    let headers = request.headers();
    if matches!(*request.method(), Method::GET | Method::HEAD)
        || headers.contains_key(header::AUTHORIZATION)
        || session_cookie(headers).is_none()
    {
        return false;
    }
    headers
        .get(header::ORIGIN)
        .and_then(|value| value.to_str().ok())
        != Some(sessions.origin())
}

/// Every API request: refused while its client is over the failure limit, refused when it is a
/// cross-origin cookie write, and counted when its credential is refused.
async fn guard(State(app): Shared, request: Request, next: Next) -> Response {
    let now = unix_now();
    let client = client_key(&app, &request);
    if app.failures.blocked(&client, now) {
        return ApiError(
            StatusCode::TOO_MANY_REQUESTS,
            "rate_limited",
            "too many refused credentials; wait a minute".into(),
        )
        .into_response();
    }
    if cross_origin_cookie_write(&app, &request) {
        return ApiError(
            StatusCode::FORBIDDEN,
            "cross_origin",
            "a signed-in write must come from the studio's own page".into(),
        )
        .into_response();
    }
    // A request without any credential is a signed-out page, not a guess.
    let presented = request.headers().contains_key(header::AUTHORIZATION)
        || session_cookie(request.headers()).is_some();
    let response = next.run(request).await;
    if presented && response.status() == StatusCode::UNAUTHORIZED {
        app.failures.fail(&client, now);
    }
    response
}

/// Runs blocking studio work (file reads, hashing, the state file) off the async workers.
async fn blocking<T: Send + 'static>(
    app: &Arc<App>,
    work: impl FnOnce(&App) -> Result<T, Refusal> + Send + 'static,
) -> ApiResult<T> {
    let app = Arc::clone(app);
    tokio::task::spawn_blocking(move || work(&app))
        .await
        .map_err(|_| ApiError::from(Refusal::Storage("worker failed".into())))?
        .map_err(ApiError::from)
}

/// What the service is and how a person signs in; the one API answer without a credential.
async fn describe(State(app): Shared) -> Json<serde_json::Value> {
    Json(json!({
        "service": "production-studio",
        "manifest_schema": SCHEMA,
        "max_artifact_bytes": MAX_ARTIFACT_BYTES,
        "docs": "docs/PRODUCTION_STUDIO.md",
        "sign_in": {
            "moenarch": app.access.sessions().map(crate::session::Sessions::accounts_url),
        },
    }))
}

async fn projects(State(app): Shared, headers: HeaderMap) -> ApiResult<Json<serde_json::Value>> {
    let identity = identity(&app, &headers).await?;
    // A signed-in person sees who they are even before any project lists them.
    let principal = match &identity {
        Identity::Reviewer(principal) => Some(principal.actor_id()),
        _ => None,
    };
    Ok(Json(json!({
        "projects": app.access.projects(&identity),
        "principal": principal,
    })))
}

fn digest(text: String) -> ApiResult<Sha256> {
    Sha256::try_from(text).map_err(|message| Refusal::Invalid(message).into())
}

async fn put_blob(
    State(app): Shared,
    headers: HeaderMap,
    Path((project, sha)): Path<(String, String)>,
    body: Bytes,
) -> ApiResult<StatusCode> {
    let actor = actor(&app, &headers, &project).await?;
    let sha = digest(sha)?;
    let created = blocking(&app, move |app| {
        app.studio.put_blob(&actor, &project, &sha, &body)
    })
    .await?;
    Ok(if created {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    })
}

async fn get_blob(
    State(app): Shared,
    headers: HeaderMap,
    Path((project, sha)): Path<(String, String)>,
) -> ApiResult<Response> {
    actor(&app, &headers, &project).await?;
    let sha = digest(sha)?;
    let bytes = blocking(&app, move |app| app.studio.blob(&project, &sha)).await?;
    Ok(([(header::CONTENT_TYPE, "application/octet-stream")], bytes).into_response())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TaskFilter {
    state: Option<TaskState>,
    asset: Option<String>,
}

async fn list_tasks(
    State(app): Shared,
    headers: HeaderMap,
    Path(project): Path<String>,
    Query(filter): Query<TaskFilter>,
) -> ApiResult<Json<serde_json::Value>> {
    actor(&app, &headers, &project).await?;
    let tasks = blocking(&app, move |app| {
        app.studio
            .tasks(&project, filter.state, filter.asset.as_deref())
    })
    .await?;
    Ok(Json(json!({ "tasks": tasks })))
}

async fn submit(
    State(app): Shared,
    headers: HeaderMap,
    Path(project): Path<String>,
    Json(manifest): Json<Manifest>,
) -> ApiResult<Response> {
    let actor = actor(&app, &headers, &project).await?;
    let submitted = blocking(&app, move |app| {
        app.studio.submit(&actor, &project, manifest, unix_now())
    })
    .await?;
    let status = if submitted.duplicate {
        StatusCode::OK
    } else {
        StatusCode::CREATED
    };
    Ok((status, Json(submitted)).into_response())
}

async fn get_task(
    State(app): Shared,
    headers: HeaderMap,
    Path((project, task)): Path<(String, u64)>,
) -> ApiResult<Json<serde_json::Value>> {
    actor(&app, &headers, &project).await?;
    let task = blocking(&app, move |app| app.studio.task(&project, task)).await?;
    Ok(Json(json!(task)))
}

async fn revise(
    State(app): Shared,
    headers: HeaderMap,
    Path((project, task)): Path<(String, u64)>,
    Json(request): Json<Revise>,
) -> ApiResult<Response> {
    let actor = actor(&app, &headers, &project).await?;
    let submitted = blocking(&app, move |app| {
        app.studio
            .revise(&actor, &project, task, request, unix_now())
    })
    .await?;
    let status = if submitted.duplicate {
        StatusCode::OK
    } else {
        StatusCode::CREATED
    };
    Ok((status, Json(submitted)).into_response())
}

async fn claim(
    State(app): Shared,
    headers: HeaderMap,
    Path((project, task)): Path<(String, u64)>,
    Json(request): Json<Claim>,
) -> ApiResult<StatusCode> {
    let actor = actor(&app, &headers, &project).await?;
    blocking(&app, move |app| {
        app.studio
            .claim(&actor, &project, task, request.revision, unix_now())
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn decide(
    State(app): Shared,
    headers: HeaderMap,
    Path((project, task)): Path<(String, u64)>,
    Json(request): Json<Decide>,
) -> ApiResult<StatusCode> {
    let actor = actor(&app, &headers, &project).await?;
    blocking(&app, move |app| {
        app.studio
            .decide(&actor, &project, task, request, unix_now())
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn comment(
    State(app): Shared,
    headers: HeaderMap,
    Path((project, task)): Path<(String, u64)>,
    Json(request): Json<NewComment>,
) -> ApiResult<Response> {
    let actor = actor(&app, &headers, &project).await?;
    let id = blocking(&app, move |app| {
        app.studio
            .comment(&actor, &project, task, request, unix_now())
    })
    .await?;
    Ok((StatusCode::CREATED, Json(json!({ "id": id }))).into_response())
}

async fn integrate(
    State(app): Shared,
    headers: HeaderMap,
    Path((project, task)): Path<(String, u64)>,
    Json(request): Json<Integrate>,
) -> ApiResult<StatusCode> {
    let actor = actor(&app, &headers, &project).await?;
    blocking(&app, move |app| {
        app.studio
            .integrate(&actor, &project, task, request, unix_now())
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// A producer links a task to a GitHub issue or pull request (#1669): 204 changed or unchanged.
async fn link_github(
    State(app): Shared,
    headers: HeaderMap,
    Path((project, task)): Path<(String, u64)>,
    Json(request): Json<LinkGithub>,
) -> ApiResult<StatusCode> {
    let actor = actor(&app, &headers, &project).await?;
    blocking(&app, move |app| {
        app.studio
            .link_github(&actor, &project, task, request.github_ref, unix_now())
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// A producer points a project reference at uploaded bytes (#1541): 204 changed or unchanged.
async fn set_reference(
    State(app): Shared,
    headers: HeaderMap,
    Path((project, name)): Path<(String, String)>,
    Json(request): Json<SetReference>,
) -> ApiResult<StatusCode> {
    let actor = actor(&app, &headers, &project).await?;
    blocking(&app, move |app| {
        app.studio
            .set_reference(&actor, &project, &name, request, unix_now())
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// The project's references, for every member.
async fn list_references(
    State(app): Shared,
    headers: HeaderMap,
    Path(project): Path<String>,
) -> ApiResult<Json<serde_json::Value>> {
    actor(&app, &headers, &project).await?;
    let references = blocking(&app, move |app| app.studio.references(&project)).await?;
    Ok(Json(json!({ "references": references })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FeedbackQuery {
    asset: Option<String>,
}

/// What producers (agents) act on: the decisions that sent revisions back, with the comments
/// anchored to those revisions.
async fn feedback(
    State(app): Shared,
    headers: HeaderMap,
    Path(project): Path<String>,
    Query(query): Query<FeedbackQuery>,
) -> ApiResult<Json<serde_json::Value>> {
    actor(&app, &headers, &project).await?;
    let feedback = blocking(&app, move |app| {
        app.studio.feedback(&project, query.asset.as_deref())
    })
    .await?;
    Ok(Json(json!({ "feedback": feedback })))
}

async fn unknown_route() -> ApiError {
    Refusal::NotFound.into()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AuditQuery {
    #[serde(default)]
    after: u64,
}

async fn audit(
    State(app): Shared,
    headers: HeaderMap,
    Path(project): Path<String>,
    Query(query): Query<AuditQuery>,
) -> ApiResult<Json<serde_json::Value>> {
    actor(&app, &headers, &project).await?;
    let events = blocking(&app, move |app| app.studio.audit(&project, query.after)).await?;
    Ok(Json(json!({ "events": events })))
}

/// The service's routes.
pub fn router(app: Arc<App>) -> Router {
    let blob_limit = usize::try_from(MAX_ARTIFACT_BYTES).unwrap_or(usize::MAX);
    Router::new()
        .route("/api", get(describe))
        .route("/api/projects", get(projects))
        .route(
            "/api/projects/{project}/blobs/{sha256}",
            put(put_blob)
                .get(get_blob)
                .layer(DefaultBodyLimit::max(blob_limit)),
        )
        .route(
            "/api/projects/{project}/tasks",
            get(list_tasks).post(submit),
        )
        .route("/api/projects/{project}/tasks/{task}", get(get_task))
        .route(
            "/api/projects/{project}/tasks/{task}/revisions",
            post(revise),
        )
        .route("/api/projects/{project}/tasks/{task}/claim", post(claim))
        .route(
            "/api/projects/{project}/tasks/{task}/decisions",
            post(decide),
        )
        .route(
            "/api/projects/{project}/tasks/{task}/comments",
            post(comment),
        )
        .route(
            "/api/projects/{project}/tasks/{task}/integrations",
            post(integrate),
        )
        .route(
            "/api/projects/{project}/tasks/{task}/github",
            put(link_github),
        )
        .route("/api/projects/{project}/references", get(list_references))
        .route(
            "/api/projects/{project}/references/{name}",
            put(set_reference),
        )
        .route("/api/projects/{project}/audit", get(audit))
        .route("/api/projects/{project}/feedback", get(feedback))
        .route("/api/{*rest}", any(unknown_route))
        .layer(axum::middleware::from_fn_with_state(
            Arc::clone(&app),
            guard,
        ))
        .with_state(app)
}

/// Headers of every answer: the reviewer inbox runs only its own scripts and styles, cannot be
/// framed, and sends no referrer. The 3D viewer (#1435) instantiates the meshopt decoder's
/// WebAssembly and reads a model's embedded images through blob URLs. KTX2 textures (#1471) are
/// transcoded in a worker that three.js starts from a blob URL; the worker inherits this policy, so
/// the Basis transcoder is served patched to run without eval (no `'unsafe-eval'`).
async fn secure(mut response: Response) -> Response {
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        header::HeaderValue::from_static(
            "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; worker-src blob:; img-src 'self' blob: data:; connect-src 'self' blob: data:; object-src 'none'; base-uri 'none'; frame-ancestors 'none'",
        ),
    );
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        header::HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        header::REFERRER_POLICY,
        header::HeaderValue::from_static("no-referrer"),
    );
    response
}

/// The API and, beside it, the reviewer inbox built into `frontend`: any other path serves its
/// `index.html`, which routes in the browser (docs/PRODUCTION_STUDIO.md).
pub fn site(app: Arc<App>, frontend: &std::path::Path) -> Router {
    router(app)
        .fallback_service(
            ServeDir::new(frontend).fallback(ServeFile::new(frontend.join("index.html"))),
        )
        .layer(axum::middleware::map_response(secure))
}

/// Serves `app` and the inbox in `frontend` on `listen` until the process stops.
pub async fn serve(
    app: Arc<App>,
    listen: SocketAddr,
    frontend: &std::path::Path,
) -> Result<(), String> {
    let listener = tokio::net::TcpListener::bind(listen)
        .await
        .map_err(|error| format!("could not listen on {listen}: {error}"))?;
    if !frontend.join("index.html").is_file() {
        eprintln!(
            "The reviewer inbox is not built in {}; the API still serves. Build it with: \
             (cd crates/production-studio/frontend && bun install --frozen-lockfile && bun run build)",
            frontend.display()
        );
    }
    println!("Production Studio: http://{listen}/ (API under /api)");
    axum::serve(
        listener,
        site(app, frontend).into_make_service_with_connect_info::<SocketAddr>(),
    )
    .await
    .map_err(|error| format!("server stopped: {error}"))
}
