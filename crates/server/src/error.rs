use axum::{
    Json,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde::Serialize;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ApiError {
    pub status: StatusCode,
    pub code: &'static str,
    pub message: &'static str,
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct ErrorBody {
    pub code: &'static str,
    pub message: &'static str,
}

#[derive(Serialize)]
struct ErrorEnvelope {
    error: ErrorBody,
}

macro_rules! api_errors {
    ($($name:ident = $status:ident, $code:literal, $message:literal;)*) => {
        impl ApiError {
            $(pub const $name: Self = Self {
                status: StatusCode::$status,
                code: $code,
                message: $message,
            };)*
        }
    };
}

api_errors! {
    HOST_REQUIRED = FORBIDDEN, "HOST_NOT_ALLOWED", "Host ヘッダーが必要です";
    HOST_NOT_ALLOWED = FORBIDDEN, "HOST_NOT_ALLOWED", "許可されていない Host です";
    ORIGIN_NOT_ALLOWED = FORBIDDEN, "ORIGIN_NOT_ALLOWED", "許可されていない Origin です";
    NOT_FOUND = NOT_FOUND, "NOT_FOUND", "APIが見つかりません";
    METHOD_NOT_ALLOWED = METHOD_NOT_ALLOWED, "METHOD_NOT_ALLOWED", "このメソッドは使えません";
    JOB_NOT_FOUND = NOT_FOUND, "JOB_NOT_FOUND", "ジョブがないか、保持期限が切れています";
    RESULT_NOT_READY = CONFLICT, "RESULT_NOT_READY", "変換結果はまだありません";
    FILE_TOO_LARGE = PAYLOAD_TOO_LARGE, "FILE_TOO_LARGE", "ファイルサイズが上限を超えています";
    UNSUPPORTED_INPUT = UNSUPPORTED_MEDIA_TYPE, "UNSUPPORTED_INPUT", "対応していない画像形式です";
    JPEG_TO_JPEG = UNPROCESSABLE_ENTITY, "JPEG_TO_JPEG_NOT_ALLOWED", "JPEGからJPEGには変換できません。別の出力形式を指定してください";
    TOO_MANY_JOBS = TOO_MANY_REQUESTS, "TOO_MANY_JOBS", "この端末から同時に受け付けられる数を超えています";
    QUEUE_FULL = SERVICE_UNAVAILABLE, "QUEUE_FULL", "変換待ちが上限に達しています";
    STORAGE_FULL = SERVICE_UNAVAILABLE, "STORAGE_FULL", "サーバーの一時保存領域が不足しています";
    SHUTTING_DOWN = SERVICE_UNAVAILABLE, "SHUTTING_DOWN", "サーバーを終了しています";
    UPLOAD_TIMEOUT = REQUEST_TIMEOUT, "UPLOAD_TIMEOUT", "アップロードが途中で止まりました";
    INTERNAL = INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", "サーバー内部でエラーが発生しました";
}

impl ApiError {
    pub const fn invalid_options(message: &'static str) -> Self {
        Self {
            status: StatusCode::BAD_REQUEST,
            code: "INVALID_OPTIONS",
            message,
        }
    }

    pub const fn body(self) -> ErrorBody {
        ErrorBody {
            code: self.code,
            message: self.message,
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.status, Json(ErrorEnvelope { error: self.body() })).into_response()
    }
}

/// User-facing text for a failed conversion. Details that could contain file data stay out.
pub fn conversion_error(code: &'static str) -> ErrorBody {
    let message = match code {
        "UNSUPPORTED_INPUT" => "この画像の形式または内容には対応していません",
        "DIMENSIONS_TOO_LARGE" => "画像の寸法または必要なメモリが上限を超えています",
        "LOSSLESS_NOT_POSSIBLE" => "指定した形式では無劣化で保存できません",
        "BACKGROUND_REQUIRED" => "透明部分があるため、背景色の指定が必要です",
        "DECODE_FAILED" => "画像を読み込めませんでした。破損している可能性があります",
        "VERIFICATION_FAILED" => "変換結果の検証に通らなかったため、結果を破棄しました",
        "JPEG_TO_JPEG_NOT_ALLOWED" => ApiError::JPEG_TO_JPEG.message,
        "INVALID_OPTIONS" => "変換の設定が正しくありません",
        "STORAGE_FULL" => ApiError::STORAGE_FULL.message,
        "INTERNAL_ERROR" => ApiError::INTERNAL.message,
        _ => "画像の変換に失敗しました",
    };
    ErrorBody { code, message }
}
