//! HTTP server: job API, limits and the embedded frontend.

mod assets;
pub mod config;
mod error;
mod filename;
mod handlers;
pub mod jobs;
mod security;
mod storage;

use std::sync::Arc;

use axum::{
    Router,
    extract::DefaultBodyLimit,
    http::{HeaderValue, header},
    middleware,
    routing::{get, post},
};
use tower_http::set_header::SetResponseHeaderLayer;

pub use config::{Config, ConfigError};
pub use jobs::{Converter, JobManager};
pub use storage::StorageError;

const CONTENT_SECURITY_POLICY: &str = "default-src 'self'; script-src 'self'; style-src 'self'; img-src 'self' blob:; connect-src 'self'; font-src 'self'; object-src 'none'; base-uri 'self'; frame-ancestors 'none'";

#[derive(Clone)]
pub struct AppState {
    jobs: Arc<JobManager>,
}

/// Build the router. Serve it with connect info so that per-client limits work.
pub fn app(jobs: Arc<JobManager>) -> Router {
    let body_limit = jobs
        .config()
        .max_upload_bytes
        .saturating_add(handlers::FORM_OVERHEAD_BYTES);
    let state = AppState { jobs };
    Router::new()
        .route("/api/health", get(handlers::health))
        .route("/api/formats", get(handlers::formats))
        .route(
            "/api/jobs",
            post(handlers::create_job).layer(DefaultBodyLimit::max(
                usize::try_from(body_limit).unwrap_or(usize::MAX),
            )),
        )
        .route(
            "/api/jobs/{id}",
            get(handlers::get_job).delete(handlers::delete_job),
        )
        .route("/api/jobs/{id}/result", get(handlers::get_result))
        .method_not_allowed_fallback(async || error::ApiError::METHOD_NOT_ALLOWED)
        .fallback(assets::route_fallback)
        .with_state(state.clone())
        .layer(middleware::from_fn_with_state(
            state,
            security::validate_request,
        ))
        .layer(SetResponseHeaderLayer::overriding(
            header::X_CONTENT_TYPE_OPTIONS,
            HeaderValue::from_static("nosniff"),
        ))
        .layer(SetResponseHeaderLayer::overriding(
            header::CONTENT_SECURITY_POLICY,
            HeaderValue::from_static(CONTENT_SECURITY_POLICY),
        ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::Frontend;
    use axum::{
        body::{Body, to_bytes},
        http::{Request, StatusCode},
        response::Response,
    };
    use tower::ServiceExt;

    fn test_app() -> Router {
        let temp = tempfile::tempdir().expect("temp dir");
        let config = Config {
            allowed_hosts: config::parse_allowed_hosts(Some("example.test,[::1]"))
                .expect("valid test hosts"),
            temp_dir: temp.path().to_owned(),
            ..Config::default()
        };
        app(JobManager::start(config, Arc::new(codec::convert)).expect("start"))
    }

    async fn response(path: &str, host: &str, origin: Option<&str>) -> Response {
        let mut builder = Request::builder().uri(path).header(header::HOST, host);
        if let Some(origin) = origin {
            builder = builder.header(header::ORIGIN, origin);
        }
        test_app()
            .oneshot(builder.body(Body::empty()).expect("valid request"))
            .await
            .expect("response")
    }

    #[tokio::test]
    async fn health_and_unknown_api_return_json() {
        let ok = response("/api/health", "LOCALHOST:3000", None).await;
        assert_eq!(ok.status(), StatusCode::OK);
        assert_eq!(ok.headers()[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
        assert_eq!(
            ok.headers()[header::CONTENT_SECURITY_POLICY],
            "default-src 'self'; script-src 'self'; style-src 'self'; img-src 'self' blob:; connect-src 'self'; font-src 'self'; object-src 'none'; base-uri 'self'; frame-ancestors 'none'"
        );
        let body = to_bytes(ok.into_body(), usize::MAX).await.expect("body");
        let json: serde_json::Value = serde_json::from_slice(&body).expect("health JSON");
        assert_eq!(json["status"], "ok");
        assert_eq!(json["version"], env!("CARGO_PKG_VERSION"));

        let missing = response("/api/unknown", "localhost", None).await;
        assert_eq!(missing.status(), StatusCode::NOT_FOUND);
        let body = to_bytes(missing.into_body(), usize::MAX)
            .await
            .expect("body");
        let json: serde_json::Value = serde_json::from_slice(&body).expect("error JSON");
        assert_eq!(json["error"]["code"], "NOT_FOUND");
    }

    #[tokio::test]
    async fn validates_host_origin_and_ipv6_authority() {
        assert_eq!(
            response("/", "evil.test", None).await.status(),
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            response("/", "localhost:3000", Some("null")).await.status(),
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            response("/", "localhost:3000", Some("http://other:3000"))
                .await
                .status(),
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            response("/", "localhost:3000", Some("https://localhost:3000"))
                .await
                .status(),
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            response("/", "localhost:3000", Some("http://localhost:3001"))
                .await
                .status(),
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            response("/", "localhost:3000", Some("http://localhost:3000"))
                .await
                .status(),
            if Frontend::get("index.html").is_some() {
                StatusCode::OK
            } else {
                StatusCode::SERVICE_UNAVAILABLE
            }
        );
        assert_eq!(
            response("/", "[::1]:3000", Some("http://[::1]:3000"))
                .await
                .status(),
            if Frontend::get("index.html").is_some() {
                StatusCode::OK
            } else {
                StatusCode::SERVICE_UNAVAILABLE
            }
        );
        let missing_host = test_app()
            .oneshot(
                Request::builder()
                    .uri("/api/health")
                    .body(Body::empty())
                    .expect("valid request"),
            )
            .await
            .expect("response");
        assert_eq!(missing_host.status(), StatusCode::FORBIDDEN);
        assert_eq!(
            missing_host.headers()[header::X_CONTENT_TYPE_OPTIONS],
            "nosniff"
        );
        assert!(
            missing_host
                .headers()
                .contains_key(header::CONTENT_SECURITY_POLICY)
        );
    }

    #[tokio::test]
    async fn missing_frontend_and_unknown_assets_have_expected_responses() {
        let health = response("/api/health", "localhost", None).await;
        assert_eq!(health.status(), StatusCode::OK);
        let root = response("/", "localhost", None).await;
        let unknown = response("/unknown-path", "localhost", None).await;
        assert_eq!(root.status(), unknown.status());
        assert_eq!(
            to_bytes(root.into_body(), usize::MAX)
                .await
                .expect("root body"),
            to_bytes(unknown.into_body(), usize::MAX)
                .await
                .expect("unknown body")
        );
        let missing = response("/missing.js", "localhost", None).await;
        assert_eq!(missing.status(), StatusCode::NOT_FOUND);
    }
}
