//! Job API tests. Conversions that must stay in progress wait on a [`Gate`], not on timing.
#![allow(clippy::expect_used, clippy::unwrap_used)]

use std::{
    io::Cursor,
    net::SocketAddr,
    path::Path,
    sync::{Arc, Condvar, Mutex},
    time::Duration,
};

use axum::{
    Router,
    body::{Body, Bytes, to_bytes},
    extract::ConnectInfo,
    http::{HeaderMap, Method, Request, StatusCode, header},
};
use image::{DynamicImage, ImageFormat, Rgb, RgbImage, Rgba, RgbaImage};
use serde_json::Value;
use server::{Config, Converter, JobManager, app};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tower::ServiceExt;

const BOUNDARY: &str = "test-boundary";
const CLIENT: &str = "192.0.2.1:5000";
const OTHER_CLIENT: &str = "192.0.2.2:5000";

struct Server {
    app: Router,
    jobs: Arc<JobManager>,
    temp: tempfile::TempDir,
}

struct Reply {
    status: StatusCode,
    headers: HeaderMap,
    body: Bytes,
}

impl Reply {
    fn json(&self) -> Value {
        serde_json::from_slice(&self.body).expect("JSON body")
    }

    #[track_caller]
    fn assert_error(&self, status: StatusCode, code: &str) {
        let json = self.json();
        assert_eq!(
            (self.status, json["error"]["code"].as_str()),
            (status, Some(code)),
            "{json}"
        );
        assert!(!json["error"]["message"].as_str().unwrap().is_empty());
    }
}

impl Server {
    fn new() -> Self {
        Self::with(|_| {}, Arc::new(codec::convert))
    }

    fn with(adjust: impl FnOnce(&mut Config), converter: Converter) -> Self {
        let temp = tempfile::tempdir().expect("temp dir");
        let mut config = Config {
            temp_dir: temp.path().to_owned(),
            ..Config::default()
        };
        adjust(&mut config);
        let jobs = JobManager::start(config, converter).expect("start");
        Self {
            app: app(Arc::clone(&jobs)),
            jobs,
            temp,
        }
    }

    async fn send(&self, mut request: Request<Body>, client: &str) -> Reply {
        let client: SocketAddr = client.parse().expect("address");
        request.extensions_mut().insert(ConnectInfo(client));
        request
            .headers_mut()
            .entry(header::HOST)
            .or_insert("localhost:3000".parse().unwrap());
        let response = self.app.clone().oneshot(request).await.expect("response");
        let (parts, body) = response.into_parts();
        Reply {
            status: parts.status,
            headers: parts.headers,
            body: to_bytes(body, usize::MAX).await.expect("body"),
        }
    }

    async fn call(&self, method: Method, path: &str) -> Reply {
        let request = Request::builder().method(method).uri(path);
        self.send(request.body(Body::empty()).unwrap(), CLIENT)
            .await
    }

    async fn post_from(&self, client: &str, form: Form) -> Reply {
        self.send(post(form.finish()), client).await
    }

    async fn post(&self, form: Form) -> Reply {
        self.post_from(CLIENT, form).await
    }

    async fn submit(&self, form: Form) -> String {
        let reply = self.post(form).await;
        assert_eq!(reply.status, StatusCode::ACCEPTED, "{:?}", reply.body);
        reply.json()["id"].as_str().expect("id").to_owned()
    }

    async fn wait_for(&self, id: &str, statuses: &[&str]) -> Value {
        for _ in 0..4000 {
            let reply = self.call(Method::GET, &format!("/api/jobs/{id}")).await;
            let json = reply.json();
            if json["status"]
                .as_str()
                .is_some_and(|status| statuses.contains(&status))
            {
                return json;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        panic!("job {id} did not reach {statuses:?}");
    }

    async fn finish(&self, id: &str) -> Value {
        self.wait_for(id, &["succeeded", "failed"]).await
    }

    fn files(&self) -> usize {
        std::fs::read_dir(self.temp.path().join("image-converter"))
            .expect("app directory")
            .filter(|entry| entry.as_ref().unwrap().file_name() != ".lock")
            .count()
    }

    /// Nothing is left behind, and a client can use its full allowance again.
    async fn assert_all_released(&self) {
        for _ in 0..2000 {
            if self.files() == 0 && self.jobs.storage().used_bytes() == 0 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert_eq!(self.files(), 0);
        assert_eq!(self.jobs.storage().used_bytes(), 0);
        let client = CLIENT.parse::<SocketAddr>().unwrap().ip();
        let slots: Vec<_> = (0..self.jobs.config().max_jobs_per_client)
            .map(|_| self.jobs.reserve(client).expect("free slot"))
            .collect();
        drop(slots);
    }
}

fn post(body: impl Into<Body>) -> Request<Body> {
    Request::builder()
        .method(Method::POST)
        .uri("/api/jobs")
        .header(
            header::CONTENT_TYPE,
            format!("multipart/form-data; boundary={BOUNDARY}"),
        )
        .body(body.into())
        .unwrap()
}

#[derive(Default)]
struct Form(Vec<u8>);

impl Form {
    fn file(bytes: &[u8]) -> Self {
        Self::default().and_file("photo.png", bytes)
    }

    fn and_file(mut self, name: &str, bytes: &[u8]) -> Self {
        self.0.extend_from_slice(
            format!(
                "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{name}\"\r\nContent-Type: image/png\r\n\r\n"
            )
            .as_bytes(),
        );
        self.0.extend_from_slice(bytes);
        self.0.extend_from_slice(b"\r\n");
        self
    }

    fn with(mut self, name: &str, value: &str) -> Self {
        self.0.extend_from_slice(
            format!(
                "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n"
            )
            .as_bytes(),
        );
        self
    }

    fn finish(mut self) -> Vec<u8> {
        self.0
            .extend_from_slice(format!("--{BOUNDARY}--\r\n").as_bytes());
        self.0
    }
}

fn encode(image: &DynamicImage, format: ImageFormat) -> Vec<u8> {
    let mut bytes = Cursor::new(Vec::new());
    image.write_to(&mut bytes, format).expect("encode");
    bytes.into_inner()
}

fn rgb() -> DynamicImage {
    RgbImage::from_fn(31, 17, |x, y| Rgb([x as u8 * 8, y as u8 * 15, 90])).into()
}

fn png() -> Vec<u8> {
    encode(&rgb(), ImageFormat::Png)
}

fn jpeg() -> Vec<u8> {
    encode(&rgb(), ImageFormat::Jpeg)
}

fn transparent_png() -> Vec<u8> {
    let image = RgbaImage::from_fn(9, 7, |x, _| Rgba([200, 10, 40, x as u8 * 28]));
    encode(&image.into(), ImageFormat::Png)
}

/// Holds every conversion until opened, and records the order in which they started.
#[derive(Default)]
struct Gate {
    open: Mutex<bool>,
    changed: Condvar,
    started: Mutex<Vec<usize>>,
}

impl Gate {
    fn converter(self: &Arc<Self>) -> Converter {
        let gate = Arc::clone(self);
        Arc::new(move |bytes, options, limits| {
            gate.started.lock().unwrap().push(bytes.len());
            let open = gate.open.lock().unwrap();
            drop(gate.changed.wait_while(open, |open| !*open).unwrap());
            codec::convert(bytes, options, limits)
        })
    }

    fn open(&self) {
        *self.open.lock().unwrap() = true;
        self.changed.notify_all();
    }
}

/// Lets blocked conversion threads finish even when an assertion fails.
struct OpenOnDrop(Arc<Gate>);

impl Drop for OpenOnDrop {
    fn drop(&mut self) {
        self.0.open();
    }
}

fn gated(adjust: impl FnOnce(&mut Config)) -> (Server, OpenOnDrop) {
    let gate = Arc::new(Gate::default());
    (
        Server::with(adjust, gate.converter()),
        OpenOnDrop(Arc::clone(&gate)),
    )
}

#[tokio::test]
async fn converts_png_to_jpeg_by_default_and_serves_the_result() {
    let server = Server::new();
    let input = png();
    let reply = server.post(Form::file(&input)).await;
    assert_eq!(reply.status, StatusCode::ACCEPTED);
    let id = reply.json()["id"].as_str().unwrap().to_owned();
    assert_eq!(reply.headers[header::LOCATION], format!("/api/jobs/{id}"));
    assert_eq!(reply.headers[header::CACHE_CONTROL], "no-store");

    let job = server.finish(&id).await;
    assert_eq!(job["status"], "succeeded");
    assert_eq!(
        job["input"],
        serde_json::json!({"format": "png", "bytes": input.len(), "width": 31, "height": 17, "bit_depth": 8})
    );
    assert_eq!(job["output"]["format"], "jpeg");
    assert_eq!(job["output"]["mode"], "lossy");
    assert_eq!(job["output"]["quality"], 95);
    assert_eq!(job["output"]["filename"], "photo.jpg");
    assert_eq!(job["verification"], "decodable");
    assert_eq!(job["warnings"], serde_json::json!([]));
    assert!(job["error"].is_null());

    let result = server
        .call(Method::GET, &format!("/api/jobs/{id}/result"))
        .await;
    assert_eq!(result.status, StatusCode::OK);
    assert_eq!(result.headers[header::CONTENT_TYPE], "image/jpeg");
    assert_eq!(result.headers[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
    assert_eq!(result.headers[header::CACHE_CONTROL], "no-store");
    assert_eq!(
        result.headers[header::CONTENT_LENGTH],
        result.body.len().to_string()
    );
    assert_eq!(
        result.headers[header::CONTENT_DISPOSITION],
        "attachment; filename=\"photo.jpg\"; filename*=UTF-8''photo.jpg"
    );
    assert_eq!(job["output"]["bytes"], result.body.len());
    let decoded = image::load_from_memory_with_format(&result.body, ImageFormat::Jpeg).unwrap();
    assert_eq!((decoded.width(), decoded.height()), (31, 17));
    // The upload is gone; only the result remains.
    assert_eq!(server.files(), 1);
}

#[tokio::test]
async fn lossless_webp_is_pixel_exact_with_fields_in_any_order() {
    let server = Server::new();
    let form = Form::default()
        .with("effort", "fast")
        .with("format", "webp")
        .and_file("a.png", &png())
        .with("strip_exif", "true");
    let id = server.submit(form).await;
    let job = server.finish(&id).await;
    assert_eq!(job["verification"], "pixel_exact");
    assert_eq!(job["output"]["mode"], "lossless");
    assert!(job["output"]["quality"].is_null());
    let result = server
        .call(Method::GET, &format!("/api/jobs/{id}/result"))
        .await;
    assert_eq!(result.headers[header::CONTENT_TYPE], "image/webp");
    let decoded = image::load_from_memory(&result.body).unwrap();
    assert_eq!(decoded.to_rgb8(), rgb().to_rgb8());
}

#[tokio::test]
async fn converts_heic_and_reports_generation_loss() {
    let server = Server::new();
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../codec/tests/fixtures/rgb8.heic");
    let heic = std::fs::read(path).expect("fixture");
    let id = server
        .submit(Form::default().and_file("IMG_1.HEIC", &heic))
        .await;
    let job = server.finish(&id).await;
    assert_eq!(job["status"], "succeeded", "{job}");
    assert_eq!(job["input"]["format"], "heic");
    assert_eq!(job["output"]["filename"], "IMG_1.jpg");
    assert_eq!(job["warnings"], serde_json::json!(["GENERATION_LOSS"]));
}

#[tokio::test]
async fn converts_to_avif_and_back() {
    let server = Server::new();
    let id = server
        .submit(
            Form::default()
                .with("format", "avif")
                .and_file("a.png", &png()),
        )
        .await;
    let job = server.finish(&id).await;
    assert_eq!(job["verification"], "pixel_exact", "{job}");
    assert_eq!(job["output"]["filename"], "a.avif");
    let reply = server
        .call(Method::GET, &format!("/api/jobs/{id}/result"))
        .await;
    assert_eq!(reply.headers["content-type"], "image/avif");

    let id = server
        .submit(
            Form::default()
                .with("format", "png")
                .and_file("a.avif", &reply.body),
        )
        .await;
    let job = server.finish(&id).await;
    assert_eq!(job["input"]["format"], "avif", "{job}");
    assert_eq!(job["verification"], "pixel_exact");
}

#[tokio::test]
async fn jpeg_to_jxl_is_reconstructible() {
    let server = Server::new();
    let id = server
        .submit(
            Form::default()
                .with("format", "jxl")
                .and_file("a.jpg", &jpeg()),
        )
        .await;
    let job = server.finish(&id).await;
    assert_eq!(job["verification"], "jpeg_reconstructible", "{job}");
    assert_eq!(job["output"]["mode"], "lossless");
    assert_eq!(job["output"]["filename"], "a.jxl");
    assert_eq!(job["warnings"], serde_json::json!([]));
    let reply = server
        .call(Method::GET, &format!("/api/jobs/{id}/result"))
        .await;
    assert_eq!(reply.headers["content-type"], "image/jxl");
}

#[tokio::test]
async fn rejects_invalid_options() {
    let server = Server::new();
    let cases: &[&[(&str, &str)]] = &[
        &[("format", "gif")],
        &[("format", "avif"), ("quality", "90")],
        &[("format", "jxl"), ("background", "#ffffff")],
        &[("mode", "best")],
        &[("mode", "lossless")],
        &[("format", "png"), ("mode", "lossy")],
        &[("quality", "0")],
        &[("quality", "101")],
        &[("quality", "+95")],
        &[("quality", "")],
        &[("quality", "9.5")],
        &[("format", "webp"), ("quality", "90")],
        &[("effort", "slow")],
        &[("background", "white")],
        &[("background", "#12345")],
        &[("background", "#+12345")],
        &[("format", "png"), ("background", "#ffffff")],
        &[("strip_exif", "yes")],
        &[("unknown", "1")],
        &[("effort", "fast"), ("effort", "fast")],
        &[(
            "effort",
            "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff",
        )],
    ];
    for fields in cases {
        // Both orders, because the file may already be stored when a bad field arrives.
        let after = fields
            .iter()
            .fold(Form::file(&png()), |form, (name, value)| {
                form.with(name, value)
            });
        let before = fields
            .iter()
            .fold(Form::default(), |form, (name, value)| {
                form.with(name, value)
            })
            .and_file("a.png", &png());
        for form in [after, before] {
            let reply = server.post(form).await;
            assert_eq!(reply.status, StatusCode::BAD_REQUEST, "{fields:?}");
            reply.assert_error(StatusCode::BAD_REQUEST, "INVALID_OPTIONS");
        }
    }
    server.assert_all_released().await;
}

#[tokio::test]
async fn rejects_missing_empty_duplicate_and_malformed_uploads() {
    let server = Server::new();
    let truncated = {
        let mut body = Form::file(&png()).0;
        body.truncate(body.len() - 20);
        body
    };
    let plain = Request::builder()
        .method(Method::POST)
        .uri("/api/jobs")
        .header(header::CONTENT_TYPE, "image/png")
        .body(Body::from(png()))
        .unwrap();
    for request in [
        post(Form::default().with("format", "png").finish()),
        post(Form::file(b"").finish()),
        post(Form::file(&png()).and_file("b.png", &png()).finish()),
        post("not multipart"),
        post(truncated),
        plain,
    ] {
        server
            .send(request, CLIENT)
            .await
            .assert_error(StatusCode::BAD_REQUEST, "INVALID_OPTIONS");
    }
    server.assert_all_released().await;
}

#[tokio::test]
async fn refuses_jpeg_to_jpeg_by_content() {
    let server = Server::new();
    for form in [
        Form::default().and_file("a.jpg", &jpeg()),
        Form::default()
            .and_file("disguised.png", &jpeg())
            .with("format", "jpeg"),
        Form::default()
            .with("quality", "100")
            .and_file("a", &jpeg()),
    ] {
        server
            .post(form)
            .await
            .assert_error(StatusCode::UNPROCESSABLE_ENTITY, "JPEG_TO_JPEG_NOT_ALLOWED");
    }
    server.assert_all_released().await;

    let id = server
        .submit(Form::file(&jpeg()).with("format", "webp"))
        .await;
    let job = server.finish(&id).await;
    assert_eq!(job["verification"], "pixel_exact");
    assert_eq!(job["warnings"], serde_json::json!(["SIZE_MAY_INCREASE"]));
    // The extension alone does not make a file a JPEG.
    server
        .submit(Form::default().and_file("really-a-png.jpg", &png()))
        .await;
}

#[tokio::test]
async fn refuses_unsupported_content() {
    let server = Server::new();
    for bytes in [&b"GIF89a......"[..], b"hello", b"\xff\xd8"] {
        server
            .post(Form::file(bytes))
            .await
            .assert_error(StatusCode::UNSUPPORTED_MEDIA_TYPE, "UNSUPPORTED_INPUT");
    }
    server.assert_all_released().await;
}

#[tokio::test]
async fn enforces_the_upload_size_exactly() {
    let input = png();
    let limit = input.len() as u64;
    let server = Server::with(
        |config| config.max_upload_bytes = limit,
        Arc::new(codec::convert),
    );
    let id = server.submit(Form::file(&input)).await;
    assert_eq!(server.finish(&id).await["status"], "succeeded");
    server
        .call(Method::DELETE, &format!("/api/jobs/{id}"))
        .await;

    let mut larger = input;
    larger.push(0);
    server
        .post(Form::file(&larger))
        .await
        .assert_error(StatusCode::PAYLOAD_TOO_LARGE, "FILE_TOO_LARGE");
    larger.resize(300_000, 0);
    server
        .post(Form::file(&larger))
        .await
        .assert_error(StatusCode::PAYLOAD_TOO_LARGE, "FILE_TOO_LARGE");
    server.assert_all_released().await;
}

#[tokio::test]
async fn conversion_failures_are_reported_on_the_job() {
    let server = Server::with(|config| config.max_pixels = 600, Arc::new(codec::convert));
    let mut corrupt = png();
    let middle = corrupt.len() / 2;
    corrupt.truncate(middle);
    let large = encode(&RgbImage::new(30, 21).into(), ImageFormat::Png);
    for (bytes, code) in [
        (transparent_png(), "BACKGROUND_REQUIRED"),
        (corrupt, "DECODE_FAILED"),
        (large, "DIMENSIONS_TOO_LARGE"),
    ] {
        let id = server.submit(Form::file(&bytes)).await;
        let job = server.finish(&id).await;
        assert_eq!(job["status"], "failed");
        assert_eq!(job["error"]["code"], code);
        assert!(job["output"].is_null());
        server
            .call(Method::GET, &format!("/api/jobs/{id}/result"))
            .await
            .assert_error(StatusCode::CONFLICT, "RESULT_NOT_READY");
    }
    server.assert_all_released().await;

    let id = server
        .submit(Form::file(&transparent_png()).with("background", "#FFffff"))
        .await;
    assert_eq!(server.finish(&id).await["status"], "succeeded");
}

#[tokio::test]
async fn a_panic_during_conversion_fails_only_that_job() {
    let server = Server::with(
        |config| config.max_concurrent_jobs = 1,
        Arc::new(|bytes, options, limits| {
            assert!(bytes.len() != 11, "simulated codec bug");
            codec::convert(bytes, options, limits)
        }),
    );
    let bad = server.submit(Form::file(b"\x89PNG\r\n\x1a\n...")).await;
    let good = server.submit(Form::file(&png())).await;
    assert_eq!(server.finish(&bad).await["error"]["code"], "ENCODE_FAILED");
    assert_eq!(server.finish(&good).await["status"], "succeeded");
    server
        .call(Method::DELETE, &format!("/api/jobs/{good}"))
        .await;
    server.assert_all_released().await;
}

#[tokio::test]
async fn limits_jobs_per_client_and_in_total() {
    let (server, gate) = gated(|config| {
        config.max_concurrent_jobs = 1;
        config.max_jobs_per_client = 3;
        config.max_queued_jobs = 3;
    });
    let first = server.submit(Form::file(&png())).await;
    server.wait_for(&first, &["running"]).await;
    // One running and two waiting jobs reach this client's limit.
    server.submit(Form::file(&png())).await;
    server.submit(Form::file(&png())).await;
    server
        .post(Form::file(&png()))
        .await
        .assert_error(StatusCode::TOO_MANY_REQUESTS, "TOO_MANY_JOBS");
    // Another client fits one more job, then the shared queue is full.
    let other = server.post_from(OTHER_CLIENT, Form::file(&png())).await;
    assert_eq!(other.status, StatusCode::ACCEPTED);
    server
        .post_from(OTHER_CLIENT, Form::file(&png()))
        .await
        .assert_error(StatusCode::SERVICE_UNAVAILABLE, "QUEUE_FULL");

    gate.0.open();
    server.finish(&first).await;
    let after = server.submit(Form::file(&png())).await;
    assert_eq!(server.finish(&after).await["status"], "succeeded");
}

#[tokio::test]
async fn parallel_uploads_cannot_exceed_the_client_limit() {
    let (server, _gate) = gated(|config| config.max_jobs_per_client = 4);
    let server = Arc::new(server);
    let requests: Vec<_> = (0..12)
        .map(|_| {
            let server = Arc::clone(&server);
            tokio::spawn(async move { server.post(Form::file(&png())).await.status })
        })
        .collect();
    let mut accepted = 0;
    for request in requests {
        match request.await.unwrap() {
            StatusCode::ACCEPTED => accepted += 1,
            status => assert_eq!(status, StatusCode::TOO_MANY_REQUESTS),
        }
    }
    assert_eq!(accepted, 4);
}

#[tokio::test]
async fn jobs_start_in_order_and_cancelled_jobs_never_run() {
    let (server, gate) = gated(|config| config.max_concurrent_jobs = 1);
    let sizes: Vec<usize> = (0..5).map(|extra| png().len() + extra).collect();
    let mut ids = Vec::new();
    for &size in &sizes {
        let mut bytes = png();
        bytes.resize(size, 0);
        ids.push(server.submit(Form::file(&bytes)).await);
    }
    server.wait_for(&ids[0], &["running"]).await;
    let queued = format!("/api/jobs/{}", ids[2]);
    server
        .call(Method::GET, &format!("{queued}/result"))
        .await
        .assert_error(StatusCode::CONFLICT, "RESULT_NOT_READY");
    let files = server.files();
    let deleted = server.call(Method::DELETE, &queued).await;
    assert_eq!(deleted.status, StatusCode::NO_CONTENT);
    assert_eq!(server.files(), files - 1);
    server
        .call(Method::GET, &queued)
        .await
        .assert_error(StatusCode::NOT_FOUND, "JOB_NOT_FOUND");
    gate.0.open();
    for id in [&ids[0], &ids[1], &ids[3], &ids[4]] {
        server.finish(id).await;
    }
    assert_eq!(
        *gate.0.started.lock().unwrap(),
        [sizes[0], sizes[1], sizes[3], sizes[4]]
    );
}

#[tokio::test]
async fn deleting_a_running_job_discards_the_result_but_keeps_its_slot() {
    let (server, gate) = gated(|config| config.max_jobs_per_client = 1);
    let id = server.submit(Form::file(&png())).await;
    server.wait_for(&id, &["running"]).await;
    let path = format!("/api/jobs/{id}");
    assert_eq!(
        server.call(Method::DELETE, &path).await.status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        server.call(Method::GET, &path).await.status,
        StatusCode::NOT_FOUND
    );
    // The CPU is still busy with it.
    server
        .post(Form::file(&png()))
        .await
        .assert_error(StatusCode::TOO_MANY_REQUESTS, "TOO_MANY_JOBS");
    gate.0.open();
    server.assert_all_released().await;
}

#[tokio::test]
async fn deleting_a_finished_job_removes_its_file() {
    let server = Server::new();
    let id = server.submit(Form::file(&png())).await;
    server.finish(&id).await;
    assert_eq!(server.files(), 1);
    let path = format!("/api/jobs/{id}");
    assert_eq!(
        server.call(Method::DELETE, &path).await.status,
        StatusCode::NO_CONTENT
    );
    server.assert_all_released().await;
    for (method, path) in [
        (Method::DELETE, path.clone()),
        (Method::GET, path.clone()),
        (Method::GET, format!("{path}/result")),
        (Method::GET, "/api/jobs/not-a-uuid".into()),
        (Method::DELETE, "/api/jobs/not-a-uuid".into()),
    ] {
        server
            .call(method, &path)
            .await
            .assert_error(StatusCode::NOT_FOUND, "JOB_NOT_FOUND");
    }
}

#[tokio::test]
async fn a_download_survives_deletion_of_the_job() {
    let server = Server::with(
        |_| {},
        Arc::new(|bytes, options, limits| {
            let mut output = codec::convert(bytes, options, limits)?;
            output.bytes.resize(1_000_000, 7);
            Ok(output)
        }),
    );
    let id = server.submit(Form::file(&png())).await;
    server.finish(&id).await;
    let mut request = Request::builder()
        .uri(format!("/api/jobs/{id}/result"))
        .header(header::HOST, "localhost")
        .body(Body::empty())
        .unwrap();
    request
        .extensions_mut()
        .insert(ConnectInfo(CLIENT.parse::<SocketAddr>().unwrap()));
    let response = server.app.clone().oneshot(request).await.unwrap();
    server
        .call(Method::DELETE, &format!("/api/jobs/{id}"))
        .await;
    let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    assert_eq!(body.len(), 1_000_000);
    server.assert_all_released().await;
}

#[tokio::test]
async fn expired_jobs_are_gone() {
    let server = Server::with(
        |config| config.result_ttl = Duration::ZERO,
        Arc::new(codec::convert),
    );
    let id = server.submit(Form::file(&png())).await;
    for _ in 0..2000 {
        let reply = server.call(Method::GET, &format!("/api/jobs/{id}")).await;
        if reply.status == StatusCode::NOT_FOUND {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    server
        .call(Method::GET, &format!("/api/jobs/{id}/result"))
        .await
        .assert_error(StatusCode::NOT_FOUND, "JOB_NOT_FOUND");
    server.assert_all_released().await;
}

#[tokio::test]
async fn storage_limit_applies_to_uploads_and_results() {
    let input = png();
    let limit = input.len() as u64 + 10;
    let server = Server::with(
        |config| config.max_storage_bytes = limit,
        Arc::new(|bytes, options, limits| {
            let mut output = codec::convert(bytes, options, limits)?;
            output.bytes.resize(100_000, 0);
            Ok(output)
        }),
    );
    let mut larger = input.clone();
    larger.resize(input.len() + 11, 0);
    server
        .post(Form::file(&larger))
        .await
        .assert_error(StatusCode::SERVICE_UNAVAILABLE, "STORAGE_FULL");
    server.assert_all_released().await;

    let id = server.submit(Form::file(&input)).await;
    let job = server.finish(&id).await;
    assert_eq!(job["error"]["code"], "STORAGE_FULL");
    server.assert_all_released().await;
}

#[tokio::test]
async fn stalled_and_aborted_uploads_release_everything() {
    let server = Server::with(
        |config| {
            config.upload_idle_timeout = Duration::from_millis(50);
            config.max_jobs_per_client = 1;
        },
        Arc::new(codec::convert),
    );
    let partial = |bytes: Vec<u8>| async move {
        let (mut sender, receiver) = tokio::io::duplex(64 * 1024);
        sender.write_all(&bytes).await.unwrap();
        let body = Body::from_stream(tokio_util::io::ReaderStream::new(receiver));
        (sender, post(body))
    };
    let mut start = Form::file(&png()).0;
    start.truncate(start.len() - 10);

    let (_sender, request) = partial(start.clone()).await;
    server
        .send(request, CLIENT)
        .await
        .assert_error(StatusCode::REQUEST_TIMEOUT, "UPLOAD_TIMEOUT");
    server.assert_all_released().await;

    // A disconnect makes hyper drop the request future.
    let (_sender, request) = partial(start).await;
    let sending = server.send(request, CLIENT);
    assert!(
        tokio::time::timeout(Duration::from_millis(20), sending)
            .await
            .is_err()
    );
    server.assert_all_released().await;
}

#[tokio::test]
async fn file_names_are_escaped_and_never_used_as_paths() {
    let server = Server::new();
    for (name, expected, encoded) in [
        ("写真.png", "写真.jpg", "%E5%86%99%E7%9C%9F.jpg"),
        ("../../evil.png", "evil.jpg", "evil.jpg"),
        ("", "converted.jpg", "converted.jpg"),
    ] {
        let id = server.submit(Form::default().and_file(name, &png())).await;
        let job = server.finish(&id).await;
        assert_eq!(job["output"]["filename"], expected);
        let result = server
            .call(Method::GET, &format!("/api/jobs/{id}/result"))
            .await;
        let disposition = result.headers[header::CONTENT_DISPOSITION]
            .to_str()
            .unwrap();
        assert!(
            disposition.ends_with(&format!("filename*=UTF-8''{encoded}")),
            "{disposition}"
        );
    }
    let outside = std::fs::read_dir(server.temp.path()).unwrap().count();
    assert_eq!(outside, 1);
}

#[tokio::test]
async fn other_sites_cannot_create_or_delete_jobs() {
    let server = Server::new();
    let id = server.submit(Form::file(&png())).await;
    let requests = |name: header::HeaderName, value: &str| {
        let mut create = post(Form::file(&png()).finish());
        let mut delete = Request::delete(format!("/api/jobs/{id}"))
            .body(Body::empty())
            .unwrap();
        for request in [&mut create, &mut delete] {
            request
                .headers_mut()
                .insert(name.clone(), value.parse().unwrap());
        }
        [create, delete]
    };
    for request in requests(header::HOST, "evil.test") {
        server
            .send(request, CLIENT)
            .await
            .assert_error(StatusCode::FORBIDDEN, "HOST_NOT_ALLOWED");
    }
    for request in requests(header::ORIGIN, "http://evil.test") {
        server
            .send(request, CLIENT)
            .await
            .assert_error(StatusCode::FORBIDDEN, "ORIGIN_NOT_ALLOWED");
    }
    assert_eq!(server.finish(&id).await["status"], "succeeded");
}

#[tokio::test]
async fn formats_lists_what_this_build_supports() {
    let server = Server::new();
    let reply = server.call(Method::GET, "/api/formats").await;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(
        reply.json(),
        serde_json::json!({
            "formats": [
                {"format": "jpeg", "modes": ["lossy"], "default_mode": "lossy", "max_dimension": 65500},
                {"format": "png", "modes": ["lossless"], "default_mode": "lossless", "max_dimension": null},
                {"format": "webp", "modes": ["lossless", "lossy"], "default_mode": "lossless", "max_dimension": 16383},
                {"format": "avif", "modes": ["lossless", "lossy"], "default_mode": "lossless", "max_dimension": 65536},
                {"format": "jxl", "modes": ["lossless", "lossy"], "default_mode": "lossless", "max_dimension": null}
            ],
            "limits": {"max_upload_bytes": 104_857_600, "max_pixels": 50_000_000, "max_jobs_per_client": 10, "result_ttl_seconds": 1800}
        })
    );
    server
        .call(Method::GET, "/api/jobs")
        .await
        .assert_error(StatusCode::METHOD_NOT_ALLOWED, "METHOD_NOT_ALLOWED");
}

/// Over a real socket the refusal must arrive even though the client is still sending.
#[tokio::test]
async fn a_refused_large_upload_still_receives_the_error() {
    let (server, _gate) = gated(|config| config.max_jobs_per_client = 1);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let service = server
        .app
        .clone()
        .into_make_service_with_connect_info::<SocketAddr>();
    tokio::spawn(async move { axum::serve(listener, service).await });

    let send = |body: Vec<u8>| async move {
        let mut stream = tokio::net::TcpStream::connect(address).await.unwrap();
        let head = format!(
            "POST /api/jobs HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\nContent-Type: multipart/form-data; boundary={BOUNDARY}\r\nContent-Length: {}\r\n\r\n",
            body.len()
        );
        stream.write_all(head.as_bytes()).await.unwrap();
        stream.write_all(&body).await.expect("upload is not reset");
        let mut reply = String::new();
        stream.read_to_string(&mut reply).await.expect("response");
        reply
    };
    let accepted = send(Form::file(&png()).finish()).await;
    assert!(accepted.starts_with("HTTP/1.1 202"), "{accepted}");
    let refused = send(Form::file(&vec![0; 20_000_000]).finish()).await;
    assert!(refused.starts_with("HTTP/1.1 429"), "{refused}");
    assert!(refused.contains("TOO_MANY_JOBS"));
}
