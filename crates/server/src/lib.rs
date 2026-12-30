use std::{collections::HashSet, net::SocketAddr, str::FromStr};

use axum::{
    Json, Router,
    body::Body,
    extract::State,
    http::{HeaderValue, Request, StatusCode, Uri, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::get,
};
use rust_embed::RustEmbed;
use serde::Serialize;
use thiserror::Error;

#[derive(RustEmbed)]
#[folder = "../../frontend/dist/"]
#[allow_missing = true]
struct Frontend;

#[derive(Clone)]
pub struct AppState {
    allowed_hosts: HashSet<String>,
}

#[derive(Debug, Error, Eq, PartialEq)]
pub enum ConfigError {
    #[error("BIND_ADDR の値「{0}」は有効なソケットアドレスではありません")]
    InvalidBindAddress(String),
    #[error("ALLOWED_HOSTS に無効なホスト「{0}」が含まれています")]
    InvalidAllowedHost(String),
    #[error("環境変数 {0} の値がUTF-8ではありません")]
    NonUnicodeEnvironment(String),
}

pub fn parse_bind_addr(value: Option<&str>) -> Result<SocketAddr, ConfigError> {
    let raw = value.unwrap_or("0.0.0.0:3000");
    SocketAddr::from_str(raw).map_err(|_| ConfigError::InvalidBindAddress(raw.to_owned()))
}

pub fn parse_allowed_hosts(value: Option<&str>) -> Result<HashSet<String>, ConfigError> {
    let mut hosts = HashSet::from(["localhost".to_owned(), "127.0.0.1".to_owned()]);
    if let Some(value) = value {
        for item in value
            .split(',')
            .map(str::trim)
            .filter(|item| !item.is_empty())
        {
            let host = parse_authority_host(item)
                .ok_or_else(|| ConfigError::InvalidAllowedHost(item.to_owned()))?;
            hosts.insert(host.to_ascii_lowercase());
        }
    }
    Ok(hosts)
}

pub fn app(allowed_hosts: HashSet<String>) -> Router {
    let state = AppState { allowed_hosts };
    Router::new()
        .route("/api/health", get(health))
        .fallback(route_fallback)
        .with_state(state.clone())
        .layer(middleware::from_fn_with_state(state, validate_request))
        .layer(tower_http::set_header::SetResponseHeaderLayer::overriding(
            header::X_CONTENT_TYPE_OPTIONS,
            HeaderValue::from_static("nosniff"),
        ))
        .layer(tower_http::set_header::SetResponseHeaderLayer::overriding(
            header::CONTENT_SECURITY_POLICY,
            HeaderValue::from_static("default-src 'self'; script-src 'self'; style-src 'self'; img-src 'self' blob:; connect-src 'self'; font-src 'self'; object-src 'none'; base-uri 'self'; frame-ancestors 'none'"),
        ))
}

#[derive(Serialize)]
struct HealthResponse {
    status: &'static str,
    version: &'static str,
}

async fn health() -> Json<HealthResponse> {
    Json(HealthResponse {
        status: "ok",
        version: env!("CARGO_PKG_VERSION"),
    })
}

async fn validate_request(
    State(state): State<AppState>,
    request: Request<Body>,
    next: Next,
) -> Response {
    let Some(host_header) = request
        .headers()
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
    else {
        return api_error(
            StatusCode::FORBIDDEN,
            "HOST_NOT_ALLOWED",
            "Host ヘッダーが必要です",
        );
    };
    let Some(host) = parse_authority_host(host_header) else {
        return api_error(
            StatusCode::FORBIDDEN,
            "HOST_NOT_ALLOWED",
            "許可されていない Host です",
        );
    };
    if !state.allowed_hosts.contains(&host.to_ascii_lowercase()) {
        return api_error(
            StatusCode::FORBIDDEN,
            "HOST_NOT_ALLOWED",
            "許可されていない Host です",
        );
    }
    if let Some(origin) = request.headers().get(header::ORIGIN) {
        let Ok(origin) = origin.to_str() else {
            return api_error(
                StatusCode::FORBIDDEN,
                "ORIGIN_NOT_ALLOWED",
                "許可されていない Origin です",
            );
        };
        let scheme = "http://";
        let matches = origin
            .get(..scheme.len())
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case(scheme))
            && origin[scheme.len()..].eq_ignore_ascii_case(host_header);
        if !matches {
            return api_error(
                StatusCode::FORBIDDEN,
                "ORIGIN_NOT_ALLOWED",
                "許可されていない Origin です",
            );
        }
    }
    next.run(request).await
}

fn parse_authority_host(authority: &str) -> Option<String> {
    if authority.is_empty() || authority.contains(['/', '@', '?', '#']) {
        return None;
    }
    let uri: Uri = format!("http://{authority}/").parse().ok()?;
    let parsed = uri.authority()?;
    let host = parsed.host();
    if host.is_empty() {
        None
    } else {
        Some(host.trim_matches(['[', ']']).to_owned())
    }
}

async fn route_fallback(request: Request<Body>) -> Response {
    let path = request.uri().path();
    if path.starts_with("/api/") || path == "/api" {
        return api_error(StatusCode::NOT_FOUND, "NOT_FOUND", "APIが見つかりません");
    }
    let asset_path = path.trim_start_matches('/');
    if !asset_path.is_empty() {
        if let Some(file) = Frontend::get(asset_path) {
            return asset_response(asset_path, file.data.into_owned());
        }
        if has_extension(asset_path) {
            return StatusCode::NOT_FOUND.into_response();
        }
    }
    match Frontend::get("index.html") {
        Some(file) => asset_response("index.html", file.data.into_owned()),
        None => (
            StatusCode::SERVICE_UNAVAILABLE,
            "フロントエンド未ビルドです。frontend で npm run build を実行してください。",
        )
            .into_response(),
    }
}

fn has_extension(path: &str) -> bool {
    path.rsplit('/').next().is_some_and(|name| {
        name.rsplit_once('.')
            .is_some_and(|(_, ext)| !ext.is_empty())
    })
}

fn asset_response(path: &str, bytes: Vec<u8>) -> Response {
    let content_type = match path.rsplit('.').next().unwrap_or_default() {
        "html" => "text/html; charset=utf-8",
        "js" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "ico" => "image/x-icon",
        "json" => "application/json",
        _ => "application/octet-stream",
    };
    let mut response = Response::new(Body::from(bytes));
    *response.status_mut() = StatusCode::OK;
    if let Ok(value) = HeaderValue::from_str(content_type) {
        response.headers_mut().insert(header::CONTENT_TYPE, value);
    }
    response
}

#[derive(Serialize)]
struct ErrorEnvelope {
    error: ApiError,
}

#[derive(Serialize)]
struct ApiError {
    code: &'static str,
    message: &'static str,
}

fn api_error(status: StatusCode, code: &'static str, message: &'static str) -> Response {
    (
        status,
        Json(ErrorEnvelope {
            error: ApiError { code, message },
        }),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{body::to_bytes, http::Request};
    use tower::ServiceExt;

    fn test_app() -> Router {
        app(parse_allowed_hosts(Some("example.test,[::1]")).expect("valid test hosts"))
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

    #[test]
    fn parses_environment_values_without_process_environment() {
        assert_eq!(
            parse_bind_addr(None).expect("default"),
            "0.0.0.0:3000".parse().expect("socket address")
        );
        assert!(parse_bind_addr(Some("nope")).is_err());
        assert!(parse_allowed_hosts(Some("bad host")).is_err());
        let hosts = parse_allowed_hosts(Some("EXAMPLE.test, [::1]")).expect("hosts");
        assert!(hosts.contains("example.test"));
        assert!(hosts.contains("::1"));
        assert!(hosts.contains("localhost"));
    }
}
