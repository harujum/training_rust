//! In-memory job state, admission limits and the conversion queue.

use std::{
    collections::HashMap,
    net::IpAddr,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use codec::{ConvertError, EncodeOptions, InputFormat, Limits, Output, Verification, Warning};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, mpsc};
use uuid::Uuid;

use crate::{
    config::Config,
    error::{ApiError, ErrorBody, conversion_error},
    storage::{SaveError, Storage, StorageError, StoredFile},
};

pub type Converter =
    Arc<dyn Fn(&[u8], &EncodeOptions, &Limits) -> Result<Output, ConvertError> + Send + Sync>;

/// A fully received and validated upload.
#[derive(Debug)]
pub struct Upload {
    pub file: StoredFile,
    pub format: InputFormat,
    pub options: EncodeOptions,
    pub download_name: String,
}

#[derive(Clone, Copy, Debug)]
pub struct InputDetails {
    pub width: u32,
    pub height: u32,
    pub bit_depth: u8,
}

#[derive(Clone, Debug)]
pub struct Success {
    pub file: Arc<StoredFile>,
    pub input: InputDetails,
    pub verification: Verification,
    pub warnings: Vec<Warning>,
}

#[derive(Clone, Debug)]
pub enum Status {
    Queued,
    Running,
    Succeeded(Success),
    Failed(ErrorBody),
}

#[derive(Clone, Debug)]
pub struct JobView {
    pub id: Uuid,
    pub status: Status,
    pub input_format: InputFormat,
    pub input_bytes: u64,
    pub options: EncodeOptions,
    pub download_name: String,
}

struct Job {
    view: JobView,
    /// Present until a conversion starts.
    waiting: Option<(StoredFile, Slot)>,
    finished_at: Option<Instant>,
}

#[derive(Debug, Default)]
struct Counters {
    /// Uploading or waiting for a conversion slot.
    queued: usize,
    /// Uploading, waiting or running.
    per_client: HashMap<IpAddr, usize>,
}

#[derive(Debug)]
struct QueueSlot(Arc<Mutex<Counters>>);

impl Drop for QueueSlot {
    fn drop(&mut self) {
        let mut counters = lock(&self.0);
        counters.queued = counters.queued.saturating_sub(1);
    }
}

#[derive(Debug)]
struct ClientSlot(Arc<Mutex<Counters>>, IpAddr);

impl Drop for ClientSlot {
    fn drop(&mut self) {
        let mut counters = lock(&self.0);
        if let Some(count) = counters.per_client.get_mut(&self.1) {
            *count = count.saturating_sub(1);
            if *count == 0 {
                counters.per_client.remove(&self.1);
            }
        }
    }
}

/// Admission for one job. Dropping it at any stage gives the capacity back.
#[derive(Debug)]
pub struct Slot {
    queue: QueueSlot,
    client: ClientSlot,
}

pub struct JobManager {
    config: Config,
    storage: Storage,
    converter: Converter,
    jobs: Mutex<HashMap<Uuid, Job>>,
    counters: Arc<Mutex<Counters>>,
    queue: mpsc::UnboundedSender<Uuid>,
    closing: AtomicBool,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl JobManager {
    /// Open the temporary storage and start the background tasks. Needs a Tokio runtime.
    pub fn start(config: Config, converter: Converter) -> Result<Arc<Self>, StorageError> {
        let storage = Storage::open(&config.temp_dir, config.max_storage_bytes)?;
        let (queue, receiver) = mpsc::unbounded_channel();
        let permits = Arc::new(Semaphore::new(config.max_concurrent_jobs));
        let manager = Arc::new(Self {
            config,
            storage,
            converter,
            jobs: Mutex::default(),
            counters: Arc::default(),
            queue,
            closing: AtomicBool::new(false),
        });
        tokio::spawn(Arc::clone(&manager).dispatch(receiver, permits));
        tokio::spawn(Arc::clone(&manager).expire_periodically());
        Ok(manager)
    }

    pub fn config(&self) -> &Config {
        &self.config
    }

    pub fn storage(&self) -> &Storage {
        &self.storage
    }

    /// Claim capacity before reading a request body, so parallel uploads cannot exceed the limits.
    pub fn reserve(&self, client: IpAddr) -> Result<Slot, ApiError> {
        if self.closing.load(Ordering::Acquire) {
            return Err(ApiError::SHUTTING_DOWN);
        }
        let client = client.to_canonical();
        let mut counters = lock(&self.counters);
        let active = counters.per_client.get(&client).copied().unwrap_or(0);
        if active >= self.config.max_jobs_per_client {
            return Err(ApiError::TOO_MANY_JOBS);
        }
        if counters.queued >= self.config.max_queued_jobs {
            return Err(ApiError::QUEUE_FULL);
        }
        counters.queued += 1;
        counters.per_client.insert(client, active + 1);
        Ok(Slot {
            queue: QueueSlot(Arc::clone(&self.counters)),
            client: ClientSlot(Arc::clone(&self.counters), client),
        })
    }

    pub fn submit(&self, slot: Slot, upload: Upload) -> Result<JobView, ApiError> {
        let view = JobView {
            id: Uuid::new_v4(),
            status: Status::Queued,
            input_format: upload.format,
            input_bytes: upload.file.size(),
            options: upload.options,
            download_name: upload.download_name,
        };
        let job = Job {
            view: view.clone(),
            waiting: Some((upload.file, slot)),
            finished_at: None,
        };
        lock(&self.jobs).insert(view.id, job);
        if self.queue.send(view.id).is_err() {
            self.remove(view.id);
            return Err(ApiError::SHUTTING_DOWN);
        }
        tracing::info!(id = %view.id, input = ?view.input_format, output = ?view.options.format,
            bytes = view.input_bytes, "ジョブを受け付けました");
        Ok(view)
    }

    pub fn get(&self, id: Uuid) -> Option<JobView> {
        self.get_at(id, Instant::now())
    }

    fn get_at(&self, id: Uuid, now: Instant) -> Option<JobView> {
        let mut jobs = lock(&self.jobs);
        if self.is_expired(jobs.get(&id)?, now) {
            let expired = jobs.remove(&id);
            drop(jobs);
            drop(expired);
            return None;
        }
        jobs.get(&id).map(|job| job.view.clone())
    }

    /// Forget a job. A running conversion cannot be interrupted; its result is discarded later.
    pub fn remove(&self, id: Uuid) -> bool {
        let removed = lock(&self.jobs).remove(&id);
        removed.is_some_and(|job| !self.is_expired(&job, Instant::now()))
    }

    fn is_expired(&self, job: &Job, now: Instant) -> bool {
        job.finished_at
            .is_some_and(|at| now.saturating_duration_since(at) >= self.config.result_ttl)
    }

    pub fn purge_expired(&self, now: Instant) {
        let expired: Vec<Job> = {
            let mut jobs = lock(&self.jobs);
            jobs.extract_if(|_, job| self.is_expired(job, now))
                .map(|(_, job)| job)
                .collect()
        };
        // Files are deleted here, outside the lock.
        drop(expired);
    }

    /// Stop accepting uploads and starting conversions.
    pub fn close(&self) {
        self.closing.store(true, Ordering::Release);
    }

    /// Delete every job and temporary file.
    pub fn clear(&self) {
        self.close();
        let jobs = std::mem::take(&mut *lock(&self.jobs));
        drop(jobs);
        if let Err(error) = self.storage.sweep() {
            tracing::warn!(kind = ?error.kind(), "一時ファイルの掃除に失敗しました");
        }
    }

    async fn expire_periodically(self: Arc<Self>) {
        let period = self
            .config
            .result_ttl
            .clamp(Duration::from_secs(1), Duration::from_secs(30));
        let mut ticks = tokio::time::interval(period);
        loop {
            ticks.tick().await;
            self.purge_expired(Instant::now());
        }
    }

    /// Start jobs strictly in the order they were submitted.
    async fn dispatch(
        self: Arc<Self>,
        mut receiver: mpsc::UnboundedReceiver<Uuid>,
        permits: Arc<Semaphore>,
    ) {
        while let Ok(permit) = Arc::clone(&permits).acquire_owned().await {
            let (id, (file, slot)) = loop {
                let Some(id) = receiver.recv().await else {
                    return;
                };
                if self.closing.load(Ordering::Acquire) {
                    return;
                }
                // Cancelled jobs are already gone.
                if let Some(waiting) = self.begin(id) {
                    break (id, waiting);
                }
            };
            tokio::spawn(Arc::clone(&self).run(id, file, slot, permit));
        }
    }

    fn begin(&self, id: Uuid) -> Option<(StoredFile, Slot)> {
        let mut jobs = lock(&self.jobs);
        let job = jobs.get_mut(&id)?;
        let waiting = job.waiting.take()?;
        job.view.status = Status::Running;
        Some(waiting)
    }

    async fn run(
        self: Arc<Self>,
        id: Uuid,
        file: StoredFile,
        slot: Slot,
        permit: OwnedSemaphorePermit,
    ) {
        let Slot { queue, client } = slot;
        drop(queue);
        let started = Instant::now();
        let Some(options) = lock(&self.jobs)
            .get(&id)
            .map(|job| job.view.options.clone())
        else {
            return;
        };
        let manager = Arc::clone(&self);
        let status =
            match tokio::task::spawn_blocking(move || manager.convert(&file, &options)).await {
                Ok(Ok(success)) => Status::Succeeded(success),
                Ok(Err(code)) => Status::Failed(conversion_error(code)),
                // A panic in a decoder or encoder must not take the server down.
                Err(_) => Status::Failed(conversion_error("ENCODE_FAILED")),
            };
        let elapsed_ms = started.elapsed().as_millis();
        match &status {
            Status::Succeeded(success) => {
                tracing::info!(%id, bytes = success.file.size(), elapsed_ms, "変換が完了しました");
            }
            Status::Failed(error) => {
                tracing::info!(%id, code = error.code, elapsed_ms, "変換に失敗しました");
            }
            Status::Queued | Status::Running => {}
        }
        // Free the capacity first: whoever sees the job finished can submit the next one.
        drop(client);
        drop(permit);
        // If the job was deleted meanwhile, `status` is dropped and takes the result file with it.
        if let Some(job) = lock(&self.jobs).get_mut(&id) {
            job.view.status = status;
            job.finished_at = Some(Instant::now());
        }
    }

    fn convert(&self, file: &StoredFile, options: &EncodeOptions) -> Result<Success, &'static str> {
        let bytes = std::fs::read(file.path()).map_err(|_| "INTERNAL_ERROR")?;
        let limits = Limits {
            max_pixels: self.config.max_pixels,
            max_alloc: self.config.max_decode_bytes,
        };
        let output = (self.converter)(&bytes, options, &limits).map_err(|error| error.code())?;
        if self.closing.load(Ordering::Acquire) {
            return Err("INTERNAL_ERROR");
        }
        let saved = self
            .storage
            .save_result(&output.bytes)
            .map_err(|error| match error {
                SaveError::Full(_) => "STORAGE_FULL",
                SaveError::Io(_) => "INTERNAL_ERROR",
            })?;
        Ok(Success {
            file: Arc::new(saved),
            input: InputDetails {
                width: output.width,
                height: output.height,
                bit_depth: output.input_bit_depth,
            },
            verification: output.verification,
            warnings: output.warnings,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manager(temp: &tempfile::TempDir) -> Arc<JobManager> {
        let config = Config {
            temp_dir: temp.path().to_owned(),
            ..Config::default()
        };
        JobManager::start(config, Arc::new(codec::convert)).expect("start")
    }

    fn insert_finished(manager: &JobManager, at: Instant) -> (Uuid, std::path::PathBuf) {
        let id = Uuid::new_v4();
        let file = manager.storage.save_result(b"result").expect("save");
        let path = file.path().to_owned();
        lock(&manager.jobs).insert(
            id,
            Job {
                view: JobView {
                    id,
                    status: Status::Succeeded(Success {
                        file: Arc::new(file),
                        input: InputDetails {
                            width: 1,
                            height: 1,
                            bit_depth: 8,
                        },
                        verification: Verification::Decodable,
                        warnings: Vec::new(),
                    }),
                    input_format: InputFormat::Png,
                    input_bytes: 1,
                    options: EncodeOptions::default(),
                    download_name: "a.jpg".into(),
                },
                waiting: None,
                finished_at: Some(at),
            },
        );
        (id, path)
    }

    #[tokio::test]
    async fn results_expire_after_the_ttl_on_access_and_by_the_periodic_purge() {
        let temp = tempfile::tempdir().expect("temp dir");
        let manager = manager(&temp);
        let start = Instant::now();
        let almost = start + Duration::from_secs(1799);
        let after = start + Duration::from_secs(1800);

        let (id, path) = insert_finished(&manager, start);
        assert!(manager.get_at(id, almost).is_some());
        assert!(manager.get_at(id, after).is_none());
        assert!(!path.exists());

        let (id, path) = insert_finished(&manager, start);
        manager.purge_expired(almost);
        assert!(path.exists());
        manager.purge_expired(after);
        assert!(!path.exists());
        assert!(manager.get(id).is_none());
        assert_eq!(manager.storage.used_bytes(), 0);
    }

    #[tokio::test]
    async fn ipv4_mapped_addresses_count_as_the_same_client() {
        let temp = tempfile::tempdir().expect("temp dir");
        let manager = manager(&temp);
        let slots: Vec<Slot> = (0..10)
            .map(|i| {
                let ip = if i % 2 == 0 {
                    "192.0.2.1"
                } else {
                    "::ffff:192.0.2.1"
                };
                manager.reserve(ip.parse().expect("ip")).expect("slot")
            })
            .collect();
        let refused = manager.reserve("192.0.2.1".parse().expect("ip")).err();
        assert_eq!(refused, Some(ApiError::TOO_MANY_JOBS));
        assert!(manager.reserve("192.0.2.2".parse().expect("ip")).is_ok());
        drop(slots);
        assert!(lock(&manager.counters).per_client.is_empty());
        assert_eq!(lock(&manager.counters).queued, 0);
    }

    #[tokio::test]
    async fn closing_refuses_new_jobs_and_clear_removes_files() {
        let temp = tempfile::tempdir().expect("temp dir");
        let manager = manager(&temp);
        let (_, path) = insert_finished(&manager, Instant::now());
        manager.clear();
        assert!(!path.exists());
        let refused = manager.reserve("192.0.2.1".parse().expect("ip")).err();
        assert_eq!(refused, Some(ApiError::SHUTTING_DOWN));
    }
}
