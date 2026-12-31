use std::{
    net::SocketAddr,
    pin::Pin,
    sync::Arc,
    task::{Context, Poll},
    time::Duration,
};

use axum::{
    Json,
    body::Body,
    extract::{
        ConnectInfo, Multipart, Path, State,
        multipart::{Field, MultipartError, MultipartRejection},
    },
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use codec::{
    Effort, EncodeOptions, InputFormat, Mode, OutputFormat, Quality, Verification, Warning,
};
use serde::Serialize;
use tokio::{
    fs::File,
    io::{AsyncRead, AsyncWriteExt, ReadBuf},
};
use tokio_util::io::ReaderStream;
use uuid::Uuid;

use crate::{
    AppState,
    config::Config,
    error::{ApiError, ErrorBody},
    filename::{content_disposition, download_name},
    jobs::{JobManager, JobView, Status, Upload},
    storage::StoredFile,
};

/// Room for the text fields and multipart framing on top of the file itself.
pub const FORM_OVERHEAD_BYTES: u64 = 64 * 1024;
const MAX_TEXT_FIELD_BYTES: usize = 64;
/// Enough for the brand list of a HEIC `ftyp` box.
const HEADER_BYTES: usize = 4096;
const DRAIN_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Serialize)]
pub struct HealthResponse {
    status: &'static str,
    version: &'static str,
}

pub async fn health() -> Json<HealthResponse> {
    Json(HealthResponse {
        status: "ok",
        version: env!("CARGO_PKG_VERSION"),
    })
}

#[derive(Serialize)]
pub struct FormatsResponse {
    formats: Vec<FormatInfo>,
    limits: LimitsInfo,
}

#[derive(Serialize)]
struct FormatInfo {
    format: &'static str,
    modes: &'static [&'static str],
    default_mode: &'static str,
    max_dimension: Option<u32>,
}

#[derive(Serialize)]
struct LimitsInfo {
    max_upload_bytes: u64,
    max_pixels: u64,
    max_jobs_per_client: usize,
    result_ttl_seconds: u64,
}

/// In the order shown to the user.
const FORMATS: [OutputFormat; 5] = [
    OutputFormat::Jpeg,
    OutputFormat::Png,
    OutputFormat::Webp,
    OutputFormat::Avif,
    OutputFormat::Jxl,
];

fn format_info(format: OutputFormat) -> FormatInfo {
    let (modes, default_mode): (&[_], _) =
        match (format.supports_lossless(), format.supports_lossy()) {
            (true, true) => (&["lossless", "lossy"], "lossless"),
            (true, false) => (&["lossless"], "lossless"),
            _ => (&["lossy"], "lossy"),
        };
    FormatInfo {
        format: output_info(format).name,
        modes,
        default_mode,
        max_dimension: format.max_dimension(),
    }
}

pub async fn formats(State(state): State<AppState>) -> Json<FormatsResponse> {
    let config = state.jobs.config();
    Json(FormatsResponse {
        formats: FORMATS
            .into_iter()
            .filter(|format| format.is_available())
            .map(format_info)
            .collect(),
        limits: LimitsInfo {
            max_upload_bytes: config.max_upload_bytes,
            max_pixels: config.max_pixels,
            max_jobs_per_client: config.max_jobs_per_client,
            result_ttl_seconds: config.result_ttl.as_secs(),
        },
    })
}

#[derive(Serialize)]
struct JobResponse {
    id: String,
    status: &'static str,
    input: InputInfo,
    output: Option<OutputInfo>,
    verification: Option<&'static str>,
    warnings: Vec<&'static str>,
    error: Option<ErrorBody>,
}

#[derive(Serialize)]
struct InputInfo {
    format: &'static str,
    bytes: u64,
    width: Option<u32>,
    height: Option<u32>,
    bit_depth: Option<u8>,
}

#[derive(Serialize)]
struct OutputInfo {
    format: &'static str,
    mode: &'static str,
    quality: Option<u8>,
    bytes: u64,
    filename: String,
}

impl From<JobView> for JobResponse {
    fn from(view: JobView) -> Self {
        let mut response = Self {
            id: view.id.to_string(),
            status: "queued",
            input: InputInfo {
                format: input_name(view.input_format),
                bytes: view.input_bytes,
                width: None,
                height: None,
                bit_depth: None,
            },
            output: None,
            verification: None,
            warnings: Vec::new(),
            error: None,
        };
        match view.status {
            Status::Queued => {}
            Status::Running => response.status = "running",
            Status::Failed(error) => {
                response.status = "failed";
                response.error = Some(error);
            }
            Status::Succeeded(success) => {
                response.status = "succeeded";
                response.input.width = Some(success.input.width);
                response.input.height = Some(success.input.height);
                response.input.bit_depth = Some(success.input.bit_depth);
                let (mode, quality) = match view.options.mode {
                    Mode::Lossless => ("lossless", None),
                    Mode::Lossy { quality } => ("lossy", Some(quality.get())),
                };
                response.output = Some(OutputInfo {
                    format: output_info(view.options.format).name,
                    mode,
                    quality,
                    bytes: success.file.size(),
                    filename: view.download_name,
                });
                response.verification = Some(match success.verification {
                    Verification::PixelExact => "pixel_exact",
                    Verification::JpegReconstructible => "jpeg_reconstructible",
                    Verification::Decodable => "decodable",
                });
                response.warnings = success.warnings.iter().map(warning_name).collect();
            }
        }
        response
    }
}

fn input_name(format: InputFormat) -> &'static str {
    match format {
        InputFormat::Png => "png",
        InputFormat::Jpeg => "jpeg",
        InputFormat::Webp => "webp",
        InputFormat::Avif => "avif",
        InputFormat::Tiff => "tiff",
        InputFormat::Heic => "heic",
    }
}

struct OutputKind {
    name: &'static str,
    extension: &'static str,
    content_type: &'static str,
}

fn output_info(format: OutputFormat) -> OutputKind {
    let (name, extension, content_type) = match format {
        OutputFormat::Jpeg => ("jpeg", "jpg", "image/jpeg"),
        OutputFormat::Png => ("png", "png", "image/png"),
        OutputFormat::Webp => ("webp", "webp", "image/webp"),
        OutputFormat::Avif => ("avif", "avif", "image/avif"),
        OutputFormat::Jxl => ("jxl", "jxl", "image/jxl"),
    };
    OutputKind {
        name,
        extension,
        content_type,
    }
}

fn warning_name(warning: &Warning) -> &'static str {
    match warning {
        Warning::BitDepthReduced => "BIT_DEPTH_REDUCED",
        Warning::GenerationLoss => "GENERATION_LOSS",
        Warning::SizeMayIncrease => "SIZE_MAY_INCREASE",
        Warning::ColorMetadataDropped => "COLOR_METADATA_DROPPED",
        Warning::ExifDropped => "EXIF_DROPPED",
    }
}

pub async fn create_job(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    multipart: Result<Multipart, MultipartRejection>,
) -> Result<Response, ApiError> {
    let mut multipart = multipart
        .map_err(|_| ApiError::invalid_options("multipart/form-data で送信してください"))?;
    match accept(&state.jobs, peer, &mut multipart).await {
        Ok(view) => {
            let location = format!("/api/jobs/{}", view.id);
            Ok((
                StatusCode::ACCEPTED,
                [(header::LOCATION, location)],
                Json(JobResponse::from(view)),
            )
                .into_response())
        }
        Err(error) => {
            if error != ApiError::UPLOAD_TIMEOUT {
                drain(&mut multipart).await;
            }
            Err(error)
        }
    }
}

async fn accept(
    jobs: &JobManager,
    peer: SocketAddr,
    multipart: &mut Multipart,
) -> Result<JobView, ApiError> {
    let slot = jobs.reserve(peer.ip())?;
    let upload = receive(jobs, multipart).await?;
    jobs.submit(slot, upload)
}

/// Read and discard the rest of a refused upload. Closing the connection while the browser is
/// still sending would reset it, and the browser would report a network error instead of ours.
async fn drain(multipart: &mut Multipart) {
    let discard = async {
        while let Ok(Some(mut field)) = multipart.next_field().await {
            while let Ok(Some(_)) = field.chunk().await {}
        }
    };
    // Whether it finishes or not, the error response is sent next.
    let _ = tokio::time::timeout(DRAIN_TIMEOUT, discard).await;
}

struct ReceivedFile {
    file: StoredFile,
    header: Vec<u8>,
    name: Option<String>,
}

async fn receive(jobs: &JobManager, multipart: &mut Multipart) -> Result<Upload, ApiError> {
    let idle = jobs.config().upload_idle_timeout;
    let mut file = None;
    let mut fields = OptionFields::default();
    while let Some(mut field) = with_timeout(idle, multipart.next_field()).await? {
        let name = field.name().unwrap_or_default().to_owned();
        if name == "file" {
            if file.is_some() {
                return Err(ApiError::invalid_options("file は1つだけ指定してください"));
            }
            file = Some(receive_file(jobs, &mut field).await?);
        } else {
            let slot = fields.slot(&name)?;
            if slot.is_some() {
                return Err(ApiError::invalid_options("同じ項目が重複しています"));
            }
            *slot = Some(receive_text(idle, &mut field).await?);
        }
    }
    let options = fields.parse()?;
    let received =
        file.filter(|received| received.file.size() > 0)
            .ok_or(ApiError::invalid_options(
                "file に画像を1つ指定してください",
            ))?;
    // The leading bytes decide the format. Extensions and the declared type are ignored.
    let format = codec::identify(&received.header).ok_or(ApiError::UNSUPPORTED_INPUT)?;
    if format == InputFormat::Jpeg && options.format == OutputFormat::Jpeg {
        return Err(ApiError::JPEG_TO_JPEG);
    }
    Ok(Upload {
        file: received.file,
        format,
        download_name: download_name(
            received.name.as_deref(),
            output_info(options.format).extension,
        ),
        options,
    })
}

async fn receive_file(jobs: &JobManager, field: &mut Field<'_>) -> Result<ReceivedFile, ApiError> {
    let Config {
        max_upload_bytes,
        upload_idle_timeout,
        ..
    } = *jobs.config();
    let name = field.file_name().map(str::to_owned);
    let mut stored = jobs.storage().new_upload();
    let mut writer = File::create_new(stored.path())
        .await
        .map_err(|_| ApiError::INTERNAL)?;
    let mut header = Vec::new();
    while let Some(chunk) = with_timeout(upload_idle_timeout, field.chunk()).await? {
        let length = chunk.len() as u64;
        if stored.size() + length > max_upload_bytes {
            return Err(ApiError::FILE_TOO_LARGE);
        }
        stored.grow(length).map_err(|_| ApiError::STORAGE_FULL)?;
        let missing = HEADER_BYTES.saturating_sub(header.len()).min(chunk.len());
        header.extend_from_slice(&chunk[..missing]);
        writer
            .write_all(&chunk)
            .await
            .map_err(|_| ApiError::INTERNAL)?;
    }
    writer.flush().await.map_err(|_| ApiError::INTERNAL)?;
    Ok(ReceivedFile {
        file: stored,
        header,
        name,
    })
}

async fn receive_text(idle: Duration, field: &mut Field<'_>) -> Result<String, ApiError> {
    let mut bytes = Vec::new();
    while let Some(chunk) = with_timeout(idle, field.chunk()).await? {
        if bytes.len() + chunk.len() > MAX_TEXT_FIELD_BYTES {
            return Err(ApiError::invalid_options("設定の値が長すぎます"));
        }
        bytes.extend_from_slice(&chunk);
    }
    String::from_utf8(bytes).map_err(|_| ApiError::invalid_options("設定の値が正しくありません"))
}

async fn with_timeout<T>(
    idle: Duration,
    read: impl Future<Output = Result<T, MultipartError>>,
) -> Result<T, ApiError> {
    match tokio::time::timeout(idle, read).await {
        Ok(Ok(value)) => Ok(value),
        Ok(Err(error)) if error.status() == StatusCode::PAYLOAD_TOO_LARGE => {
            Err(ApiError::FILE_TOO_LARGE)
        }
        Ok(Err(_)) => Err(ApiError::invalid_options("送信内容を読み取れません")),
        Err(_) => Err(ApiError::UPLOAD_TIMEOUT),
    }
}

#[derive(Default)]
struct OptionFields {
    format: Option<String>,
    mode: Option<String>,
    quality: Option<String>,
    effort: Option<String>,
    background: Option<String>,
    strip_exif: Option<String>,
}

impl OptionFields {
    fn slot(&mut self, name: &str) -> Result<&mut Option<String>, ApiError> {
        match name {
            "format" => Ok(&mut self.format),
            "mode" => Ok(&mut self.mode),
            "quality" => Ok(&mut self.quality),
            "effort" => Ok(&mut self.effort),
            "background" => Ok(&mut self.background),
            "strip_exif" => Ok(&mut self.strip_exif),
            _ => Err(ApiError::invalid_options("使えない項目が含まれています")),
        }
    }

    fn parse(&self) -> Result<EncodeOptions, ApiError> {
        let invalid = ApiError::invalid_options;
        let format = match self.format.as_deref() {
            None | Some("jpeg") => OutputFormat::Jpeg,
            Some("png") => OutputFormat::Png,
            Some("webp") => OutputFormat::Webp,
            Some("avif") => OutputFormat::Avif,
            Some("jxl") => OutputFormat::Jxl,
            Some(_) => return Err(invalid("format の値が正しくありません")),
        };
        if !format.is_available() {
            return Err(invalid("このサーバーはこの出力形式に対応していません"));
        }
        let lossless = match self.mode.as_deref() {
            None => format != OutputFormat::Jpeg,
            Some("lossless") => true,
            Some("lossy") => false,
            Some(_) => return Err(invalid("mode の値が正しくありません")),
        };
        let mode = if lossless {
            if !format.supports_lossless() {
                return Err(invalid("この形式は可逆モードに対応していません"));
            }
            if self.quality.is_some() {
                return Err(invalid("quality は非可逆モードだけで指定できます"));
            }
            Mode::Lossless
        } else {
            if !format.supports_lossy() {
                return Err(invalid("この形式は非可逆モードに対応していません"));
            }
            let quality = match self.quality.as_deref() {
                None => 95,
                Some(value) => parse_digits(value)
                    .ok_or(invalid("quality は1から100の整数で指定してください"))?,
            };
            Mode::Lossy {
                quality: Quality::new(quality)
                    .map_err(|_| invalid("quality は1から100の整数で指定してください"))?,
            }
        };
        let effort = match self.effort.as_deref() {
            None | Some("balanced") => Effort::Balanced,
            Some("fast") => Effort::Fast,
            Some("max") => Effort::Max,
            Some(_) => return Err(invalid("effort の値が正しくありません")),
        };
        let background = match self.background.as_deref() {
            None => None,
            Some(_) if format != OutputFormat::Jpeg => {
                return Err(invalid("background はJPEGへの出力だけで指定できます"));
            }
            Some(value) => Some(
                parse_color(value).ok_or(invalid("background は #RRGGBB で指定してください"))?,
            ),
        };
        let strip_exif = match self.strip_exif.as_deref() {
            None | Some("false") => false,
            Some("true") => true,
            Some(_) => return Err(invalid("strip_exif の値が正しくありません")),
        };
        Ok(EncodeOptions {
            format,
            mode,
            effort,
            background,
            strip_exif,
        })
    }
}

fn parse_digits(value: &str) -> Option<u8> {
    // `parse` alone would accept "+95".
    value
        .bytes()
        .all(|byte| byte.is_ascii_digit())
        .then(|| value.parse().ok())
        .flatten()
}

fn parse_color(value: &str) -> Option<[u8; 3]> {
    let hex = value.strip_prefix('#')?;
    if hex.len() != 6 || !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let [_, r, g, b] = u32::from_str_radix(hex, 16).ok()?.to_be_bytes();
    Some([r, g, b])
}

fn find(jobs: &JobManager, id: &str) -> Result<JobView, ApiError> {
    Uuid::parse_str(id)
        .ok()
        .and_then(|id| jobs.get(id))
        .ok_or(ApiError::JOB_NOT_FOUND)
}

pub async fn get_job(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Response, ApiError> {
    Ok(Json(JobResponse::from(find(&state.jobs, &id)?)).into_response())
}

pub async fn delete_job(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    match Uuid::parse_str(&id) {
        Ok(id) if state.jobs.remove(id) => Ok(StatusCode::NO_CONTENT),
        _ => Err(ApiError::JOB_NOT_FOUND),
    }
}

/// Keeps the temporary file until the download ends, even if the job is deleted meanwhile.
struct Download {
    reader: File,
    _file: Arc<StoredFile>,
}

impl AsyncRead for Download {
    fn poll_read(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.reader).poll_read(context, buffer)
    }
}

pub async fn get_result(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Response, ApiError> {
    let view = find(&state.jobs, &id)?;
    let Status::Succeeded(success) = view.status else {
        return Err(ApiError::RESULT_NOT_READY);
    };
    let reader = File::open(success.file.path())
        .await
        .map_err(|_| ApiError::INTERNAL)?;
    let disposition = HeaderValue::from_str(&content_disposition(&view.download_name))
        .map_err(|_| ApiError::INTERNAL)?;
    let length = success.file.size();
    let body = Body::from_stream(ReaderStream::with_capacity(
        Download {
            reader,
            _file: success.file,
        },
        64 * 1024,
    ));
    let mut response = Response::new(body);
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static(output_info(view.options.format).content_type),
    );
    headers.insert(header::CONTENT_LENGTH, HeaderValue::from(length));
    headers.insert(header::CONTENT_DISPOSITION, disposition);
    Ok(response)
}
