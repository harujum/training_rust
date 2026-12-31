use axum::{
    body::Body,
    extract::State,
    http::{HeaderValue, Request, Uri, header},
    middleware::Next,
    response::{IntoResponse, Response},
};

use crate::{AppState, error::ApiError};

/// Reject requests from other sites, and keep API responses out of caches.
pub async fn validate_request(
    State(state): State<AppState>,
    request: Request<Body>,
    next: Next,
) -> Response {
    let is_api = is_api_path(request.uri().path());
    let mut response = match check(&state, &request) {
        Ok(()) => next.run(request).await,
        Err(error) => error.into_response(),
    };
    if is_api {
        response
            .headers_mut()
            .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    }
    response
}

pub fn is_api_path(path: &str) -> bool {
    path == "/api" || path.starts_with("/api/")
}

fn check(state: &AppState, request: &Request<Body>) -> Result<(), ApiError> {
    let host_header = request
        .headers()
        .get(header::HOST)
        .and_then(|value| value.to_str().ok())
        .ok_or(ApiError::HOST_REQUIRED)?;
    let host = parse_authority_host(host_header).ok_or(ApiError::HOST_NOT_ALLOWED)?;
    if !state
        .jobs
        .config()
        .allowed_hosts
        .contains(&host.to_ascii_lowercase())
    {
        return Err(ApiError::HOST_NOT_ALLOWED);
    }
    if let Some(origin) = request.headers().get(header::ORIGIN) {
        let origin = origin.to_str().map_err(|_| ApiError::ORIGIN_NOT_ALLOWED)?;
        let scheme = "http://";
        let matches = origin
            .get(..scheme.len())
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case(scheme))
            && origin[scheme.len()..].eq_ignore_ascii_case(host_header);
        if !matches {
            return Err(ApiError::ORIGIN_NOT_ALLOWED);
        }
    }
    Ok(())
}

pub(crate) fn parse_authority_host(authority: &str) -> Option<String> {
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
