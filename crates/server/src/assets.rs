use axum::{
    body::Body,
    http::{HeaderValue, Request, StatusCode, header},
    response::{IntoResponse, Response},
};
use rust_embed::RustEmbed;

use crate::{error::ApiError, security::is_api_path};

#[derive(RustEmbed)]
#[folder = "../../frontend/dist/"]
#[allow_missing = true]
pub(crate) struct Frontend;

pub async fn route_fallback(request: Request<Body>) -> Response {
    let path = request.uri().path();
    if is_api_path(path) {
        return ApiError::NOT_FOUND.into_response();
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
    response
        .headers_mut()
        .insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
    response
}
