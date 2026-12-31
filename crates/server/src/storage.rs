//! Temporary files. Every byte on disk is accounted for, and files disappear with their handle.

use std::{
    fs::{self, File, TryLockError},
    io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
};

use thiserror::Error;
use uuid::Uuid;

const APP_DIR: &str = "image-converter";
const LOCK_FILE: &str = ".lock";
const EXTENSIONS: [&str; 3] = ["upload", "partial", "result"];

#[derive(Debug, Error)]
pub enum StorageError {
    #[error("一時ディレクトリ {path} を使えません: {source}")]
    Io { path: PathBuf, source: io::Error },
    #[error("一時ディレクトリ {0} がシンボリックリンクか、ディレクトリではありません")]
    NotADirectory(PathBuf),
    #[error(
        "一時ディレクトリ {0} は別のサーバーが使用中です。そのサーバーを終了するか、TEMP_DIR で別の場所を指定してください"
    )]
    InUse(PathBuf),
}

#[derive(Debug, Error)]
#[error("temporary storage is full")]
pub struct StorageFull;

#[derive(Debug)]
struct Usage {
    used: Mutex<u64>,
    max: u64,
}

impl Usage {
    fn reserve(&self, bytes: u64) -> Result<(), StorageFull> {
        let mut used = self.used.lock().unwrap_or_else(PoisonError::into_inner);
        let next = used
            .checked_add(bytes)
            .filter(|&next| next <= self.max)
            .ok_or(StorageFull)?;
        *used = next;
        Ok(())
    }

    fn release(&self, bytes: u64) {
        let mut used = self.used.lock().unwrap_or_else(PoisonError::into_inner);
        *used = used.saturating_sub(bytes);
    }
}

#[derive(Debug)]
pub struct Storage {
    dir: PathBuf,
    usage: Arc<Usage>,
    // Held for the lifetime of the server so that two servers never clean up each other's files.
    _lock: File,
}

impl Storage {
    pub fn open(temp_dir: &Path, max_bytes: u64) -> Result<Self, StorageError> {
        let dir = temp_dir.join(APP_DIR);
        let at = |source| StorageError::Io {
            path: dir.clone(),
            source,
        };
        if let Err(error) = fs::create_dir_all(temp_dir).and_then(|()| fs::create_dir(&dir))
            && error.kind() != io::ErrorKind::AlreadyExists
        {
            return Err(at(error));
        }
        if !fs::symlink_metadata(&dir).map_err(at)?.is_dir() {
            return Err(StorageError::NotADirectory(dir));
        }
        // Fails when another user owns the directory, which is what we want in a shared /tmp.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).map_err(at)?;
        }
        let lock = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(dir.join(LOCK_FILE))
            .map_err(at)?;
        match lock.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => return Err(StorageError::InUse(dir)),
            Err(TryLockError::Error(source)) => return Err(at(source)),
        }
        let storage = Self {
            usage: Arc::new(Usage {
                used: Mutex::new(0),
                max: max_bytes,
            }),
            _lock: lock,
            dir,
        };
        storage.sweep().map_err(|source| StorageError::Io {
            path: storage.dir.clone(),
            source,
        })?;
        Ok(storage)
    }

    /// Remove leftovers. Only regular files named by this module are touched.
    pub fn sweep(&self) -> io::Result<()> {
        for entry in fs::read_dir(&self.dir)? {
            let entry = entry?;
            if entry.file_type()?.is_file() && is_own_name(&entry.path()) {
                match fs::remove_file(entry.path()) {
                    Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
                    _ => {}
                }
            }
        }
        Ok(())
    }

    /// Reserve a file name. The caller creates the file and calls [`StoredFile::grow`] first.
    pub fn new_upload(&self) -> StoredFile {
        self.new_file("upload")
    }

    fn new_file(&self, extension: &str) -> StoredFile {
        StoredFile {
            path: self.dir.join(format!("{}.{extension}", Uuid::new_v4())),
            size: 0,
            usage: Arc::clone(&self.usage),
        }
    }

    /// Write a result under a partial name and rename it once it is complete.
    pub fn save_result(&self, bytes: &[u8]) -> Result<StoredFile, SaveError> {
        let mut file = self.new_file("partial");
        file.grow(bytes.len() as u64)?;
        fs::write(&file.path, bytes)?;
        let complete = file.path.with_extension("result");
        fs::rename(&file.path, &complete)?;
        file.path = complete;
        Ok(file)
    }

    pub fn used_bytes(&self) -> u64 {
        *self
            .usage
            .used
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

#[derive(Debug, Error)]
pub enum SaveError {
    #[error(transparent)]
    Full(#[from] StorageFull),
    #[error(transparent)]
    Io(#[from] io::Error),
}

fn is_own_name(path: &Path) -> bool {
    let known_extension = path
        .extension()
        .and_then(|value| value.to_str())
        .is_some_and(|value| EXTENSIONS.contains(&value));
    known_extension
        && path
            .file_stem()
            .and_then(|value| value.to_str())
            .is_some_and(|stem| {
                Uuid::parse_str(stem).is_ok_and(|id| id.hyphenated().to_string() == stem)
            })
}

/// A temporary file. Dropping it deletes the file and returns its space.
#[derive(Debug)]
pub struct StoredFile {
    path: PathBuf,
    size: u64,
    usage: Arc<Usage>,
}

impl StoredFile {
    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn size(&self) -> u64 {
        self.size
    }

    pub fn grow(&mut self, bytes: u64) -> Result<(), StorageFull> {
        self.usage.reserve(bytes)?;
        self.size += bytes;
        Ok(())
    }
}

impl Drop for StoredFile {
    fn drop(&mut self) {
        match fs::remove_file(&self.path) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => {
                tracing::warn!(kind = ?error.kind(), "一時ファイルを削除できませんでした");
            }
            _ => {}
        }
        self.usage.release(self.size);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sweep_only_removes_files_created_by_this_app() {
        let temp = tempfile::tempdir().expect("temp dir");
        let app = temp.path().join(APP_DIR);
        fs::create_dir(&app).expect("app dir");
        let id = Uuid::new_v4();
        let own = [
            app.join(format!("{id}.upload")),
            app.join(format!("{id}.partial")),
            app.join(format!("{id}.result")),
        ];
        let foreign = [
            temp.path().join(format!("{id}.result")),
            temp.path().join("photo.png"),
            app.join("notes.txt"),
            app.join("photo.result"),
            app.join(format!("{id}.png")),
        ];
        for path in own.iter().chain(&foreign) {
            fs::write(path, b"x").expect("write");
        }
        let nested = app.join(format!("{}.result", Uuid::new_v4()));
        fs::create_dir(&nested).expect("directory with a matching name");

        let storage = Storage::open(temp.path(), 100).expect("open");
        assert!(own.iter().all(|path| !path.exists()));
        assert!(foreign.iter().all(|path| path.exists()));
        assert!(nested.exists());
        fs::write(&own[0], b"x").expect("write");
        storage.sweep().expect("sweep");
        assert!(!own[0].exists());
    }

    #[test]
    fn a_second_server_cannot_share_the_directory() {
        let temp = tempfile::tempdir().expect("temp dir");
        let first = Storage::open(temp.path(), 100).expect("first");
        assert!(matches!(
            Storage::open(temp.path(), 100),
            Err(StorageError::InUse(_))
        ));
        drop(first);
        assert!(Storage::open(temp.path(), 100).is_ok());
    }

    #[cfg(unix)]
    #[test]
    fn directory_is_private_and_symlinks_are_rejected() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let temp = tempfile::tempdir().expect("temp dir");
        let storage = Storage::open(temp.path(), 100).expect("open");
        let mode = fs::metadata(&storage.dir)
            .expect("metadata")
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o700);

        let other = tempfile::tempdir().expect("temp dir");
        symlink(temp.path(), other.path().join(APP_DIR)).expect("symlink");
        assert!(matches!(
            Storage::open(other.path(), 100),
            Err(StorageError::NotADirectory(_))
        ));
    }

    #[test]
    fn space_is_limited_and_returned_with_the_file() {
        let temp = tempfile::tempdir().expect("temp dir");
        let storage = Storage::open(temp.path(), 10).expect("open");
        let first = storage.save_result(&[1; 6]).expect("fits");
        assert_eq!(storage.used_bytes(), 6);
        assert!(matches!(
            storage.save_result(&[1; 5]),
            Err(SaveError::Full(_))
        ));
        assert_eq!(storage.used_bytes(), 6);
        let path = first.path().to_owned();
        assert!(path.exists());
        drop(first);
        assert!(!path.exists());
        assert_eq!(storage.used_bytes(), 0);
        assert!(storage.save_result(&[1; 10]).is_ok());
    }
}
