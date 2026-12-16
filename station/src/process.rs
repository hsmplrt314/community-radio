use std::{
    fs::{self, OpenOptions},
    io::{self, Read, Write},
    os::unix::fs::OpenOptionsExt,
    path::Path,
    process::{Command, ExitStatus, Stdio},
    thread,
    time::Duration,
};

use thiserror::Error;

const TIMEOUT_BIN: &str = "/usr/bin/timeout";
const DEFAULT_TIMEOUT: Duration = Duration::from_secs(60);
const DEFAULT_STDOUT_LIMIT: usize = 2 * 1024 * 1024;
const DEFAULT_STDERR_LIMIT: usize = 64 * 1024;

#[derive(Debug, Error)]
pub enum ProcessError {
    #[error("Invalid executable path")]
    InvalidExecutable,

    #[error("Invalid execution timeout")]
    InvalidTimeout,

    #[error("Subprocess I/O error: {0}")]
    Io(#[from] io::Error),

    #[error("Subprocess execution timed out")]
    Timeout,

    #[error("Subprocess output exceeds the permitted limit")]
    OutputLimitExceeded,

    #[error("Subprocess output reader failed")]
    ReaderFailed,
}

pub type Result<T> = std::result::Result<T, ProcessError>;

#[derive(Debug)]
pub struct ProcessOutput {
    pub status: ExitStatus,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

#[derive(Debug)]
pub struct FileOutput {
    pub status: ExitStatus,
    pub size: u64,
    pub stderr: Vec<u8>,
}

pub struct ProcessRunner {
    timeout: Duration,
    stdout_limit: usize,
    stderr_limit: usize,
}

impl Default for ProcessRunner {
    fn default() -> Self {
        Self::new(DEFAULT_TIMEOUT, DEFAULT_STDOUT_LIMIT, DEFAULT_STDERR_LIMIT)
    }
}

impl ProcessRunner {
    pub fn new(timeout: Duration, stdout_limit: usize, stderr_limit: usize) -> Self {
        Self { timeout, stdout_limit, stderr_limit }
    }

    pub fn run(&self, executable: &Path, args: &[&str]) -> Result<ProcessOutput> {
        if !executable.is_absolute() || !executable.is_file() {
            return Err(ProcessError::InvalidExecutable)
        }

        if self.timeout.is_zero() {
            return Err(ProcessError::InvalidTimeout)
        }

        let timeout = format!("{:.9}s", self.timeout.as_secs_f64());

        let mut child = Command::new(TIMEOUT_BIN)
            .arg("--kill-after=2s")
            .arg(timeout)
            .arg(executable)
            .args(args)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("LANG", "C.UTF-8")
            .env("LC_ALL", "C.UTF-8")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;

        let stdout = child.stdout.take().unwrap();
        let stderr = child.stderr.take().unwrap();

        let stdout_limit = self.stdout_limit;
        let stderr_limit = self.stderr_limit;

        let stdout_reader = thread::spawn(move || read_output(stdout, stdout_limit));
        let stderr_reader = thread::spawn(move || read_output(stderr, stderr_limit));

        let status = child.wait();

        let stdout = stdout_reader.join();
        let stderr = stderr_reader.join();

        let status = status?;

        let (stdout, stdout_exceeded) = stdout.map_err(|_| ProcessError::ReaderFailed)??;

        let (stderr, stderr_exceeded) = stderr.map_err(|_| ProcessError::ReaderFailed)??;

        if matches!(status.code(), Some(124 | 137)) {
            return Err(ProcessError::Timeout)
        }

        if stdout_exceeded || stderr_exceeded {
            return Err(ProcessError::OutputLimitExceeded)
        }

        Ok(ProcessOutput { status, stdout, stderr })
    }

    pub fn run_to_file(
        &self,
        executable: &Path,
        args: &[&str],
        destination: &Path,
        limit: u64,
    ) -> Result<FileOutput> {
        if !executable.is_absolute() || !executable.is_file() {
            return Err(ProcessError::InvalidExecutable)
        }

        if self.timeout.is_zero() {
            return Err(ProcessError::InvalidTimeout)
        }

        let file = OpenOptions::new().write(true).create_new(true).mode(0o600).open(destination)?;

        let result = self.capture_file(executable, args, file, limit);

        if !matches!(&result, Ok(output) if output.status.success()) {
            fs::remove_file(destination)?;
        }

        result
    }

    fn capture_file(
        &self,
        executable: &Path,
        args: &[&str],
        file: fs::File,
        limit: u64,
    ) -> Result<FileOutput> {
        let timeout = format!("{:.9}s", self.timeout.as_secs_f64());

        let mut child = Command::new(TIMEOUT_BIN)
            .arg("--kill-after=2s")
            .arg(timeout)
            .arg(executable)
            .args(args)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("LANG", "C.UTF-8")
            .env("LC_ALL", "C.UTF-8")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;

        let stdout = child.stdout.take().unwrap();
        let stderr = child.stderr.take().unwrap();

        let stderr_limit = self.stderr_limit;

        let stdout_reader = thread::spawn(move || write_output(stdout, file, limit));
        let stderr_reader = thread::spawn(move || read_output(stderr, stderr_limit));

        let status = child.wait();

        let stdout = stdout_reader.join();
        let stderr = stderr_reader.join();

        let status = status?;

        let (size, stdout_exceeded) = stdout.map_err(|_| ProcessError::ReaderFailed)??;

        let (stderr, stderr_exceeded) = stderr.map_err(|_| ProcessError::ReaderFailed)??;

        if matches!(status.code(), Some(124 | 137)) {
            return Err(ProcessError::Timeout)
        }

        if stdout_exceeded || stderr_exceeded {
            return Err(ProcessError::OutputLimitExceeded)
        }

        Ok(FileOutput { status, size, stderr })
    }
}

fn read_output(mut reader: impl Read, limit: usize) -> io::Result<(Vec<u8>, bool)> {
    let mut output = Vec::new();
    let mut buffer = [0u8; 8192];
    let mut exceeded = false;

    loop {
        let count = match reader.read(&mut buffer) {
            Ok(0) => break,
            Ok(count) => count,
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(err) => return Err(err),
        };

        let remaining = limit.saturating_sub(output.len());
        let retained = remaining.min(count);

        output.extend_from_slice(&buffer[..retained]);

        if retained < count {
            exceeded = true;
        }
    }

    Ok((output, exceeded))
}

fn write_output(
    mut reader: impl Read,
    mut writer: impl Write,
    limit: u64,
) -> io::Result<(u64, bool)> {
    let mut size = 0u64;
    let mut buffer = [0u8; 8192];
    let mut exceeded = false;

    loop {
        let count = match reader.read(&mut buffer) {
            Ok(0) => break,
            Ok(count) => count,
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(err) => return Err(err),
        };

        let remaining = limit.saturating_sub(size);
        let retained = remaining.min(count as u64) as usize;

        writer.write_all(&buffer[..retained])?;

        size += retained as u64;

        if retained < count {
            exceeded = true;
        }
    }

    writer.flush()?;

    Ok((size, exceeded))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn captures_stdout() {
        let output = ProcessRunner::default()
            .run(Path::new("/usr/bin/printf"), &["%s", "hello radio"])
            .unwrap();

        assert!(output.status.success());
        assert_eq!(output.stdout, b"hello radio");
        assert!(output.stderr.is_empty());
    }

    #[test]
    fn preserves_literal_arguments() {
        let input = "$(echo injected); echo injected";

        let output =
            ProcessRunner::default().run(Path::new("/usr/bin/printf"), &["%s", input]).unwrap();

        assert!(output.status.success());
        assert_eq!(output.stdout, input.as_bytes());
    }

    #[test]
    fn reports_nonzero_exit_status() {
        let output = ProcessRunner::default().run(Path::new("/usr/bin/false"), &[]).unwrap();

        assert!(!output.status.success());
    }

    #[test]
    fn rejects_relative_executable() {
        let result = ProcessRunner::default().run(Path::new("printf"), &[]);

        assert!(matches!(result, Err(ProcessError::InvalidExecutable)));
    }

    #[test]
    fn rejects_missing_executable() {
        let result =
            ProcessRunner::default().run(Path::new("/nonexistent/community-radio-test"), &[]);

        assert!(matches!(result, Err(ProcessError::InvalidExecutable)));
    }

    #[test]
    fn rejects_zero_timeout() {
        let runner = ProcessRunner::new(Duration::ZERO, 1024, 1024);

        let result = runner.run(Path::new("/usr/bin/true"), &[]);

        assert!(matches!(result, Err(ProcessError::InvalidTimeout)));
    }

    #[test]
    fn terminates_timed_out_process() {
        let runner = ProcessRunner::new(Duration::from_millis(100), 1024, 1024);

        let result = runner.run(Path::new("/usr/bin/sleep"), &["10"]);

        assert!(matches!(result, Err(ProcessError::Timeout)));
    }

    #[test]
    fn rejects_oversized_stdout() {
        let runner = ProcessRunner::new(Duration::from_secs(5), 4, 1024);

        let result = runner.run(Path::new("/usr/bin/printf"), &["%s", "12345"]);

        assert!(matches!(result, Err(ProcessError::OutputLimitExceeded)));
    }

    #[test]
    fn accepts_stdout_at_limit() {
        let runner = ProcessRunner::new(Duration::from_secs(5), 4, 1024);

        let output = runner.run(Path::new("/usr/bin/printf"), &["%s", "1234"]).unwrap();

        assert_eq!(output.stdout, b"1234");
    }

    #[test]
    fn captures_stderr() {
        let output = ProcessRunner::default()
            .run(Path::new("/usr/bin/ls"), &["/nonexistent/community-radio-test"])
            .unwrap();

        assert!(!output.status.success());
        assert!(!output.stderr.is_empty());
    }

    #[test]
    fn rejects_oversized_stderr() {
        let runner = ProcessRunner::new(Duration::from_secs(5), 1024, 1);

        let result = runner.run(Path::new("/usr/bin/ls"), &["/nonexistent/community-radio-test"]);

        assert!(matches!(result, Err(ProcessError::OutputLimitExceeded)));
    }

    #[test]
    fn bounds_retained_output() {
        let input = vec![b'a'; 16384];

        let (output, exceeded) = read_output(input.as_slice(), 1024).unwrap();

        assert_eq!(output.len(), 1024);
        assert!(exceeded);
    }

    #[test]
    fn disables_standard_input() {
        let output = ProcessRunner::default().run(Path::new("/usr/bin/cat"), &[]).unwrap();

        assert!(output.status.success());
        assert!(output.stdout.is_empty());
    }

    #[test]
    fn writes_binary_output() {
        let input = b"OggS\x00\x01\xff";
        let mut output = Vec::new();

        let (size, exceeded) = write_output(input.as_slice(), &mut output, 1024).unwrap();

        assert_eq!(size, input.len() as u64);
        assert_eq!(output, input);
        assert!(!exceeded);
    }

    #[test]
    fn bounds_file_output() {
        let input = vec![42u8; 16384];
        let mut output = Vec::new();

        let (size, exceeded) = write_output(input.as_slice(), &mut output, 1024).unwrap();

        assert_eq!(size, 1024);
        assert_eq!(output.len(), 1024);
        assert!(exceeded);
    }

    #[test]
    fn accepts_file_output_at_limit() {
        let input = b"1234";
        let mut output = Vec::new();

        let (size, exceeded) = write_output(input.as_slice(), &mut output, 4).unwrap();

        assert_eq!(size, 4);
        assert_eq!(output, input);
        assert!(!exceeded);
    }

    #[test]
    fn handles_empty_file_output() {
        let mut output = Vec::new();

        let (size, exceeded) = write_output(b"".as_slice(), &mut output, 1024).unwrap();

        assert_eq!(size, 0);
        assert!(output.is_empty());
        assert!(!exceeded);
    }

    #[test]
    fn enforces_zero_file_limit() {
        let mut output = Vec::new();

        let (size, exceeded) = write_output(b"audio".as_slice(), &mut output, 0).unwrap();

        assert_eq!(size, 0);
        assert!(output.is_empty());
        assert!(exceeded);
    }

    #[test]
    fn writes_multiple_file_buffers() {
        let input = vec![42u8; 32768];
        let mut output = Vec::new();

        let (size, exceeded) = write_output(input.as_slice(), &mut output, 65536).unwrap();

        assert_eq!(size, 32768);
        assert_eq!(output, input);
        assert!(!exceeded);
    }

    #[test]
    fn propagates_file_write_failure() {
        struct FailedWriter;

        impl Write for FailedWriter {
            fn write(&mut self, _: &[u8]) -> io::Result<usize> {
                Err(io::Error::other("Write failed"))
            }

            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }

        let result = write_output(b"audio".as_slice(), FailedWriter, 1024);

        assert!(result.is_err());
    }
}
