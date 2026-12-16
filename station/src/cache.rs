use std::{
    fs::{self, DirBuilder},
    io,
    os::unix::fs::{DirBuilderExt, PermissionsExt},
    path::{Path, PathBuf},
};

use thiserror::Error;

pub const DEFAULT_CACHE_CAPACITY: u64 = 20 * 1024 * 1024 * 1024;

#[derive(Debug, Error)]
pub enum CacheError {
    #[error("Cache I/O error: {0}")]
    Io(#[from] io::Error),

    #[error("Invalid request ID")]
    InvalidRequestId,

    #[error("Invalid cache directory")]
    InvalidDirectory,

    #[error("Invalid cache file")]
    InvalidFile,

    #[error("Cache capacity exceeded")]
    CapacityExceeded,

    #[error("Cached track already exists")]
    AlreadyExists,
}

pub type Result<T> = std::result::Result<T, CacheError>;

pub struct AudioCache {
    directory: PathBuf,
    capacity: u64,
}

impl AudioCache {
    pub fn open(directory: &Path, capacity: u64) -> Result<Self> {
        match DirBuilder::new().mode(0o700).create(directory) {
            Ok(()) => {}
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {}
            Err(err) => return Err(err.into()),
        }

        let metadata = fs::symlink_metadata(directory)?;

        if !metadata.is_dir() || metadata.permissions().mode() & 0o077 != 0 {
            return Err(CacheError::InvalidDirectory)
        }

        Ok(Self { directory: directory.canonicalize()?, capacity })
    }

    pub fn track_path(&self, id: i64) -> Result<PathBuf> {
        self.path(id, "ogg")
    }

    pub fn contains(&self, id: i64) -> Result<bool> {
        match fs::symlink_metadata(self.track_path(id)?) {
            Ok(metadata) => Ok(metadata.is_file() && metadata.len() > 0),

            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(false),

            Err(err) => Err(err.into()),
        }
    }

    pub fn partial_path(&self, id: i64) -> Result<PathBuf> {
        self.path(id, "part")
    }

    pub fn used_bytes(&self) -> Result<u64> {
        let mut total = 0u64;

        for entry in fs::read_dir(&self.directory)? {
            let entry = entry?;
            let metadata = match fs::symlink_metadata(entry.path()) {
                Ok(metadata) => metadata,

                Err(err) if err.kind() == io::ErrorKind::NotFound => continue,

                Err(err) => return Err(err.into()),
            };

            if !metadata.is_file() {
                return Err(CacheError::InvalidFile)
            }

            total = total.checked_add(metadata.len()).ok_or(CacheError::CapacityExceeded)?;
        }

        Ok(total)
    }

    pub fn commit(&self, id: i64) -> Result<()> {
        let partial = self.partial_path(id)?;
        let track = self.track_path(id)?;

        let metadata = fs::symlink_metadata(&partial)?;

        if !metadata.is_file() || metadata.len() == 0 {
            return Err(CacheError::InvalidFile)
        }

        if self.used_bytes()? > self.capacity {
            return Err(CacheError::CapacityExceeded)
        }

        fs::set_permissions(&partial, fs::Permissions::from_mode(0o600))?;

        match fs::hard_link(&partial, &track) {
            Ok(()) => {}
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {
                return Err(CacheError::AlreadyExists)
            }
            Err(err) => return Err(err.into()),
        }

        fs::remove_file(partial)?;

        Ok(())
    }

    pub fn remove(&self, id: i64) -> Result<()> {
        Self::remove_file(&self.track_path(id)?)
    }

    pub fn discard_partial(&self, id: i64) -> Result<()> {
        Self::remove_file(&self.partial_path(id)?)
    }

    fn path(&self, id: i64, extension: &str) -> Result<PathBuf> {
        if id <= 0 {
            return Err(CacheError::InvalidRequestId)
        }

        Ok(self.directory.join(format!("{id}.{extension}")))
    }

    fn remove_file(path: &Path) -> Result<()> {
        match fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(err) => Err(err.into()),
        }
    }
}

impl AudioCache {
    pub fn available_bytes(&self) -> Result<u64> {
        Ok(self.capacity.saturating_sub(self.used_bytes()?))
    }

    pub fn source_path(&self, id: i64) -> Result<PathBuf> {
        self.path(id, "source")
    }
}

#[cfg(test)]
mod tests {
    use std::{
        os::unix::fs::symlink,
        sync::atomic::{AtomicU64, Ordering},
    };

    use super::*;

    static NEXT_TEST_ID: AtomicU64 = AtomicU64::new(0);

    struct TestDirectory {
        path: PathBuf,
    }

    impl TestDirectory {
        fn new() -> Self {
            loop {
                let id = NEXT_TEST_ID.fetch_add(1, Ordering::Relaxed);

                let path = std::env::temp_dir()
                    .join(format!("community-radio-cache-{}-{id}", std::process::id()));

                match DirBuilder::new().mode(0o700).create(&path) {
                    Ok(()) => return Self { path },
                    Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
                    Err(err) => panic!("Failed creating test directory: {err}"),
                }
            }
        }

        fn cache(&self, capacity: u64) -> AudioCache {
            AudioCache::open(&self.path.join("cache"), capacity).unwrap()
        }
    }

    impl Drop for TestDirectory {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    #[test]
    fn creates_private_cache_directory() {
        let directory = TestDirectory::new();
        let cache = directory.cache(1024);

        let metadata = fs::metadata(&cache.directory).unwrap();

        assert!(metadata.is_dir());
        assert_eq!(metadata.permissions().mode() & 0o777, 0o700);
    }

    #[test]
    fn opens_existing_cache_directory() {
        let directory = TestDirectory::new();

        let first = directory.cache(1024);
        let second = directory.cache(1024);

        assert_eq!(first.directory, second.directory);
    }

    #[test]
    fn rejects_insecure_cache_directory() {
        let directory = TestDirectory::new();
        let path = directory.path.join("cache");

        fs::create_dir(&path).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();

        assert!(matches!(AudioCache::open(&path, 1024), Err(CacheError::InvalidDirectory)));
    }

    #[test]
    fn rejects_symlink_cache_directory() {
        let directory = TestDirectory::new();
        let path = directory.path.join("cache");

        symlink(&directory.path, &path).unwrap();

        assert!(matches!(AudioCache::open(&path, 1024), Err(CacheError::InvalidDirectory)));
    }

    #[test]
    fn generates_track_path() {
        let directory = TestDirectory::new();
        let cache = directory.cache(1024);

        assert_eq!(cache.track_path(42).unwrap(), cache.directory.join("42.ogg"));
    }

    #[test]
    fn generates_partial_path() {
        let directory = TestDirectory::new();
        let cache = directory.cache(1024);

        assert_eq!(cache.partial_path(42).unwrap(), cache.directory.join("42.part"));
    }

    #[test]
    fn rejects_invalid_request_ids() {
        let directory = TestDirectory::new();
        let cache = directory.cache(1024);

        for id in [0, -1] {
            assert!(matches!(cache.track_path(id), Err(CacheError::InvalidRequestId)));

            assert!(matches!(cache.partial_path(id), Err(CacheError::InvalidRequestId)));
        }
    }

    #[test]
    fn reports_empty_cache() {
        let directory = TestDirectory::new();
        let cache = directory.cache(1024);

        assert_eq!(cache.used_bytes().unwrap(), 0);
    }

    #[test]
    fn counts_partial_and_completed_files() {
        let directory = TestDirectory::new();
        let cache = directory.cache(1024);

        fs::write(cache.track_path(1).unwrap(), b"1234").unwrap();
        fs::write(cache.partial_path(2).unwrap(), b"123").unwrap();

        assert_eq!(cache.used_bytes().unwrap(), 7);
    }

    #[test]
    fn commits_partial_file() {
        let directory = TestDirectory::new();
        let cache = directory.cache(1024);

        let partial = cache.partial_path(1).unwrap();
        let track = cache.track_path(1).unwrap();

        fs::write(&partial, b"audio").unwrap();

        cache.commit(1).unwrap();

        assert!(!partial.exists());
        assert_eq!(fs::read(&track).unwrap(), b"audio");
        assert_eq!(fs::metadata(track).unwrap().permissions().mode() & 0o777, 0o600);
    }

    #[test]
    fn rejects_empty_partial_file() {
        let directory = TestDirectory::new();
        let cache = directory.cache(1024);

        fs::write(cache.partial_path(1).unwrap(), b"").unwrap();

        assert!(matches!(cache.commit(1), Err(CacheError::InvalidFile)));
    }

    #[test]
    fn rejects_symlink_partial_file() {
        let directory = TestDirectory::new();
        let cache = directory.cache(1024);

        let target = directory.path.join("outside");

        fs::write(&target, b"audio").unwrap();
        symlink(&target, cache.partial_path(1).unwrap()).unwrap();

        assert!(matches!(cache.commit(1), Err(CacheError::InvalidFile)));
    }

    #[test]
    fn rejects_cache_capacity_overflow() {
        let directory = TestDirectory::new();
        let cache = directory.cache(4);

        fs::write(cache.partial_path(1).unwrap(), b"12345").unwrap();

        assert!(matches!(cache.commit(1), Err(CacheError::CapacityExceeded)));

        assert!(!cache.track_path(1).unwrap().exists());
    }

    #[test]
    fn accepts_cache_at_capacity() {
        let directory = TestDirectory::new();
        let cache = directory.cache(4);

        fs::write(cache.partial_path(1).unwrap(), b"1234").unwrap();

        cache.commit(1).unwrap();

        assert_eq!(cache.used_bytes().unwrap(), 4);
    }

    #[test]
    fn preserves_existing_cached_track() {
        let directory = TestDirectory::new();
        let cache = directory.cache(1024);

        let track = cache.track_path(1).unwrap();

        fs::write(&track, b"original").unwrap();
        fs::write(cache.partial_path(1).unwrap(), b"replacement").unwrap();

        assert!(matches!(cache.commit(1), Err(CacheError::AlreadyExists)));
        assert_eq!(fs::read(track).unwrap(), b"original");
    }

    #[test]
    fn removes_cached_track() {
        let directory = TestDirectory::new();
        let cache = directory.cache(1024);

        let track = cache.track_path(1).unwrap();

        fs::write(&track, b"audio").unwrap();

        cache.remove(1).unwrap();

        assert!(!track.exists());
        assert_eq!(cache.used_bytes().unwrap(), 0);
    }

    #[test]
    fn discards_partial_file() {
        let directory = TestDirectory::new();
        let cache = directory.cache(1024);

        let partial = cache.partial_path(1).unwrap();

        fs::write(&partial, b"audio").unwrap();

        cache.discard_partial(1).unwrap();

        assert!(!partial.exists());
    }

    #[test]
    fn accepts_cleanup_of_missing_files() {
        let directory = TestDirectory::new();
        let cache = directory.cache(1024);

        cache.remove(1).unwrap();
        cache.discard_partial(1).unwrap();
    }

    #[test]
    fn reports_available_cache_capacity() {
        let directory = TestDirectory::new();
        let cache = directory.cache(1024);

        assert_eq!(cache.available_bytes().unwrap(), 1024);

        fs::write(cache.track_path(1).unwrap(), vec![0u8; 256]).unwrap();

        assert_eq!(cache.available_bytes().unwrap(), 768);
    }

    #[test]
    fn restores_capacity_after_playback_cleanup() {
        let directory = TestDirectory::new();
        let cache = directory.cache(1024);

        fs::write(cache.track_path(1).unwrap(), vec![0u8; 512]).unwrap();

        assert_eq!(cache.available_bytes().unwrap(), 512);

        cache.remove(1).unwrap();

        assert_eq!(cache.available_bytes().unwrap(), 1024);
    }

    #[test]
    fn reports_zero_available_capacity_when_full() {
        let directory = TestDirectory::new();
        let cache = directory.cache(4);

        fs::write(cache.track_path(1).unwrap(), b"1234").unwrap();

        assert_eq!(cache.available_bytes().unwrap(), 0);
    }
}
