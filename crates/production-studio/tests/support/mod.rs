//! Shared by the API tests: one request through the service's router.
use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use production_studio::server::{App, router};
use serde_json::Value;
use tower::ServiceExt;

/// The status and JSON body `app` answers `request` with; `Null` for a body that is not JSON.
pub async fn answer(app: &Arc<App>, request: Request<Body>) -> (StatusCode, Value) {
    let response = router(Arc::clone(app)).oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}
