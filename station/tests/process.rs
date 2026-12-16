use std::{
    fs::{self, DirBuilder},
    io,
    os::unix::fs::{DirBuilderExt, PermissionsExt},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};

use community_radio::process::{ProcessError, ProcessRunner};

static NEXT_TEST_ID: AtomicU64 = AtomicU64::new(0);

struct TestDirectory {
    path: PathBuf,
}

impl TestDirectory {
    fn new() -> Self {
        loop {
            let id = NEXT_TEST_ID.fetch_add(1, Ordering::Relaxed);

            let path = std::env::temp_dir()
                .join(format!("community-radio-process-{}-{id}", std::process::id()));

            match DirBuilder::new().mode(0o700).create(&path) {
                Ok(()) => return Self { path },
                Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(err) => panic!("Failed creating test directory: {err}"),
            }
        }
    }

    fn destination(&self) -> PathBuf {
        self.path.join("track.part")
    }
}

impl Drop for TestDirectory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

#[test]
fn captures_subprocess_output_to_file() {
    let directory = TestDirectory::new();
    let destination = directory.destination();

    let output = ProcessRunner::default()
        .run_to_file(Path::new("/usr/bin/printf"), &["%s", "hello radio"], &destination, 1024)
        .unwrap();

    assert!(output.status.success());
    assert_eq!(output.size, 11);
    assert!(output.stderr.is_empty());
    assert_eq!(fs::read(destination).unwrap(), b"hello radio");
}

#[test]
fn captures_binary_subprocess_output() {
    let directory = TestDirectory::new();
    let destination = directory.destination();

    let output = ProcessRunner::default()
        .run_to_file(Path::new("/usr/bin/printf"), &[r"OggS\000\001\377"], &destination, 1024)
        .unwrap();

    assert!(output.status.success());
    assert_eq!(output.size, 7);
    assert_eq!(fs::read(destination).unwrap(), b"OggS\x00\x01\xff");
}

#[test]
fn creates_private_output_file() {
    let directory = TestDirectory::new();
    let destination = directory.destination();

    ProcessRunner::default()
        .run_to_file(Path::new("/usr/bin/printf"), &["audio"], &destination, 1024)
        .unwrap();

    let metadata = fs::metadata(destination).unwrap();

    assert_eq!(metadata.permissions().mode() & 0o777, 0o600);
}

#[test]
fn preserves_existing_destination() {
    let directory = TestDirectory::new();
    let destination = directory.destination();

    fs::write(&destination, b"original").unwrap();

    let result = ProcessRunner::default().run_to_file(
        Path::new("/usr/bin/printf"),
        &["replacement"],
        &destination,
        1024,
    );

    assert!(matches!(
        result,
        Err(ProcessError::Io(err))
            if err.kind() == io::ErrorKind::AlreadyExists
    ));

    assert_eq!(fs::read(destination).unwrap(), b"original");
}

#[test]
fn removes_output_after_process_failure() {
    let directory = TestDirectory::new();
    let destination = directory.destination();

    let output = ProcessRunner::default()
        .run_to_file(Path::new("/usr/bin/false"), &[], &destination, 1024)
        .unwrap();

    assert!(!output.status.success());
    assert!(!destination.exists());
}

#[test]
fn removes_output_after_size_limit() {
    let directory = TestDirectory::new();
    let destination = directory.destination();

    let result = ProcessRunner::default().run_to_file(
        Path::new("/usr/bin/printf"),
        &["12345"],
        &destination,
        4,
    );

    assert!(matches!(result, Err(ProcessError::OutputLimitExceeded)));
    assert!(!destination.exists());
}

#[test]
fn accepts_output_at_size_limit() {
    let directory = TestDirectory::new();
    let destination = directory.destination();

    let output = ProcessRunner::default()
        .run_to_file(Path::new("/usr/bin/printf"), &["1234"], &destination, 4)
        .unwrap();

    assert!(output.status.success());
    assert_eq!(output.size, 4);
    assert_eq!(fs::read(destination).unwrap(), b"1234");
}

#[test]
fn removes_output_after_timeout() {
    let directory = TestDirectory::new();
    let destination = directory.destination();

    let runner = ProcessRunner::new(Duration::from_millis(100), 1024, 1024);

    let result = runner.run_to_file(Path::new("/usr/bin/sleep"), &["10"], &destination, 1024);

    assert!(matches!(result, Err(ProcessError::Timeout)));
    assert!(!destination.exists());
}

#[test]
fn removes_output_after_stderr_limit() {
    let directory = TestDirectory::new();
    let destination = directory.destination();

    let runner = ProcessRunner::new(Duration::from_secs(5), 1024, 1);

    let result = runner.run_to_file(
        Path::new("/usr/bin/ls"),
        &["/nonexistent/community-radio-test"],
        &destination,
        1024,
    );

    assert!(matches!(result, Err(ProcessError::OutputLimitExceeded)));
    assert!(!destination.exists());
}

#[test]
fn rejects_invalid_executable_without_creating_file() {
    let directory = TestDirectory::new();
    let destination = directory.destination();

    let result =
        ProcessRunner::default().run_to_file(Path::new("printf"), &["audio"], &destination, 1024);

    assert!(matches!(result, Err(ProcessError::InvalidExecutable)));
    assert!(!destination.exists());
}
