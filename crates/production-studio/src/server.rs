//! The HTTP API (docs/PRODUCTION_STUDIO.md). Every route under `/api/projects/{project}` needs a
//! bearer credential of a member of that project; another project's tasks answer 404.
use std::net::SocketAddr;
use std::sync::Arc;

use axum::Router;
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Json, Response};
use axum::routing::{any, get, post, put};
use serde::Deserialize;
use serde_json::json;
use tower_http::services::{ServeDir, ServeFile};

use crate::auth::Access;
use crate::manifest::{MAX_ARTIFACT_BYTES, Manifest, SCHEMA, Sha256};
use crate::review::{Actor, Claim, Decide, Integrate, NewComment, Refusal, Revise, TaskState};
use crate::studio::Studio;

pub const DEFAULT_PORT: u16 = 8738;

/// The studio and who may use it.
pub struct App {
    pub studio: Studio,
    pub access: Access,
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

fn identity(app: &App, headers: &HeaderMap) -> ApiResult<crate::auth::Identity> {
    let bearer = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .ok_or_else(|| unauthorized("send Authorization: Bearer <token>"))?;
    app.access
        .authenticate(bearer.trim(), unix_now())
        .map_err(unauthorized)
}

/// The caller acting in `project`; a project the caller is not a member of does not exist.
fn actor(app: &App, headers: &HeaderMap, project: &str) -> ApiResult<Actor> {
    let identity = identity(app, headers)?;
    app.access
        .actor(&identity, project)
        .ok_or_else(|| Refusal::NotFound.into())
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

async fn describe() -> Json<serde_json::Value> {
    Json(json!({
        "service": "production-studio",
        "manifest_schema": SCHEMA,
        "max_artifact_bytes": MAX_ARTIFACT_BYTES,
        "docs": "docs/PRODUCTION_STUDIO.md",
    }))
}

async fn projects(State(app): Shared, headers: HeaderMap) -> ApiResult<Json<serde_json::Value>> {
    let identity = identity(&app, &headers)?;
    Ok(Json(json!({ "projects": app.access.projects(&identity) })))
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
    let actor = actor(&app, &headers, &project)?;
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
    actor(&app, &headers, &project)?;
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
    actor(&app, &headers, &project)?;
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
    let actor = actor(&app, &headers, &project)?;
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
    actor(&app, &headers, &project)?;
    let task = blocking(&app, move |app| app.studio.task(&project, task)).await?;
    Ok(Json(json!(task)))
}

async fn revise(
    State(app): Shared,
    headers: HeaderMap,
    Path((project, task)): Path<(String, u64)>,
    Json(request): Json<Revise>,
) -> ApiResult<Response> {
    let actor = actor(&app, &headers, &project)?;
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
    let actor = actor(&app, &headers, &project)?;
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
    let actor = actor(&app, &headers, &project)?;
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
    let actor = actor(&app, &headers, &project)?;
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
    let actor = actor(&app, &headers, &project)?;
    blocking(&app, move |app| {
        app.studio
            .integrate(&actor, &project, task, request, unix_now())
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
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
    actor(&app, &headers, &project)?;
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
    actor(&app, &headers, &project)?;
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
        .route("/api/projects/{project}/audit", get(audit))
        .route("/api/projects/{project}/feedback", get(feedback))
        .route("/api/{*rest}", any(unknown_route))
        .with_state(app)
}

/// Headers of every answer: the reviewer inbox runs only its own scripts and styles, cannot be
/// framed, and sends no referrer. The 3D viewer (#1435) instantiates the meshopt decoder's
/// WebAssembly and reads a model's embedded images through blob URLs.
async fn secure(mut response: Response) -> Response {
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        header::HeaderValue::from_static(
            "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; img-src 'self' blob: data:; connect-src 'self' blob: data:; object-src 'none'; base-uri 'none'; frame-ancestors 'none'",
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
    axum::serve(listener, site(app, frontend))
        .await
        .map_err(|error| format!("server stopped: {error}"))
}
