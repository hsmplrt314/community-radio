use std::{
    fs, io,
    path::{Path, PathBuf},
    time::Duration,
};

use thiserror::Error;

use crate::{
    audio::{self, AudioError, AudioMetadata},
    cache::{AudioCache, CacheError},
    encoder::Encoder,
    process::{ProcessError, ProcessRunner},
    resolver::{MetadataPolicy, ResolveError, TrackMetadata},
    sandbox::{Sandbox, INPUT_PATH},
    source::SourceUrl,
};

const YTDLP_BIN: &str = "/usr/bin/yt-dlp";
const FFMPEG_BIN: &str = "/usr/bin/ffmpeg";
const FFPROBE_BIN: &str = "/usr/bin/ffprobe";

const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(600);
const ENCODE_TIMEOUT: Duration = Duration::from_secs(600);
const PROBE_TIMEOUT: Duration = Duration::from_secs(60);

const MAX_SOURCE_SIZE: u64 = 1024 * 1024 * 1024;
const MAX_AUDIO_SIZE: u64 = 256 * 1024 * 1024;

pub const PREPARATION_RESERVE: u64 = MAX_SOURCE_SIZE + MAX_AUDIO_SIZE;

const STDOUT_LIMIT: usize = 2 * 1024 * 1024;
const STDERR_LIMIT: usize = 64 * 1024;

#[derive(Debug, Error)]
pub enum PrepareError {
    #[error("Cache error: {0}")]
    Cache(#[from] CacheError),

    #[error("Subprocess error: {0}")]
    Process(#[from] ProcessError),

    #[error("Audio verification error: {0}")]
    Audio(#[from] AudioError),

    #[error("Source metadata error: {0}")]
    Metadata(#[from] ResolveError),

    #[error("Audio preparation I/O error: {0}")]
    Io(#[from] io::Error),

    #[error("Audio download failed")]
    DownloadFailed,

    #[error("Audio encoding failed")]
    EncodingFailed,

    #[error("Audio verification failed")]
    VerificationFailed,

    #[error("Audio decoding failed")]
    DecodingFailed,

    #[error("Invalid audio output size")]
    InvalidSize,

    #[error("Audio duration does not match resolved metadata")]
    DurationMismatch,

    #[error("Audio preparation files already exist")]
    AlreadyExists,
}

pub type Result<T> = std::result::Result<T, PrepareError>;

#[derive(Debug)]
pub struct PreparedAudio {
    pub path: PathBuf,
    pub metadata: AudioMetadata,
}

pub struct AudioPreparer {
    downloader: Sandbox,
    encoder: Sandbox,
    verifier: Sandbox,
}

impl AudioPreparer {
    pub fn new(certificate_bundle: &Path) -> Self {
        Self {
            downloader: Sandbox::online(
                ProcessRunner::new(DOWNLOAD_TIMEOUT, STDOUT_LIMIT, STDERR_LIMIT),
                certificate_bundle,
            ),
            encoder: Sandbox::new(ProcessRunner::new(ENCODE_TIMEOUT, STDOUT_LIMIT, STDERR_LIMIT)),
            verifier: Sandbox::new(ProcessRunner::new(PROBE_TIMEOUT, STDOUT_LIMIT, STDERR_LIMIT)),
        }
    }

    pub fn prepare(
        &self,
        cache: &AudioCache,
        id: i64,
        source: &SourceUrl,
        metadata: &TrackMetadata,
    ) -> Result<PreparedAudio> {
        MetadataPolicy::default().validate(metadata)?;

        let source_path = cache.source_path(id)?;
        let partial_path = cache.partial_path(id)?;
        let track_path = cache.track_path(id)?;

        for path in [&source_path, &partial_path, &track_path] {
            match fs::symlink_metadata(path) {
                Ok(_) => return Err(PrepareError::AlreadyExists),
                Err(err) if err.kind() == io::ErrorKind::NotFound => {}
                Err(err) => return Err(err.into()),
            }
        }

        let result = self.prepare_audio(cache, id, source, metadata, &source_path, &partial_path);

        let source_cleanup = remove_file(&source_path);
        let partial_cleanup = cache.discard_partial(id);

        source_cleanup?;
        partial_cleanup?;

        result
    }

    fn prepare_audio(
        &self,
        cache: &AudioCache,
        id: i64,
        source: &SourceUrl,
        metadata: &TrackMetadata,
        source_path: &Path,
        partial_path: &Path,
    ) -> Result<PreparedAudio> {
        let limit = cache.available_bytes()?.min(MAX_SOURCE_SIZE);

        if limit == 0 {
            return Err(CacheError::CapacityExceeded.into())
        }

        let output = self.downloader.run_to_file(
            Path::new(YTDLP_BIN),
            &download_args(source),
            source_path,
            limit,
        )?;

        if !output.status.success() {
            return Err(PrepareError::DownloadFailed)
        }

        if output.size == 0 || fs::metadata(source_path)?.len() != output.size {
            return Err(PrepareError::InvalidSize)
        }

        let limit = cache.available_bytes()?.min(MAX_AUDIO_SIZE);

        if limit == 0 {
            return Err(CacheError::CapacityExceeded.into())
        }

        let encoder = Encoder::default();

        let output = self.encoder.run_with_input_to_file(
            Path::new(FFMPEG_BIN),
            &encoder.arguments(INPUT_PATH),
            source_path,
            partial_path,
            limit,
        )?;

        if !output.status.success() {
            return Err(PrepareError::EncodingFailed)
        }

        let size = fs::metadata(partial_path)?.len();

        if size == 0 || size != output.size {
            return Err(PrepareError::InvalidSize)
        }

        let output = self.verifier.run_with_input(
            Path::new(FFPROBE_BIN),
            &audio::probe_args(INPUT_PATH),
            partial_path,
        )?;

        if !output.status.success() {
            return Err(PrepareError::VerificationFailed)
        }

        let audio = audio::parse_metadata(&output.stdout)?;

        if audio.size != size {
            return Err(PrepareError::InvalidSize)
        }

        validate_duration(metadata.duration(), audio.duration)?;

        let output =
            self.encoder.run_with_input(Path::new(FFMPEG_BIN), &decode_args(), partial_path)?;

        if !output.status.success() {
            return Err(PrepareError::DecodingFailed)
        }

        remove_file(source_path)?;

        cache.commit(id)?;

        Ok(PreparedAudio { path: cache.track_path(id)?, metadata: audio })
    }
}

fn download_args(source: &SourceUrl) -> Vec<&str> {
    vec![
        "--ignore-config",
        "--no-plugin-dirs",
        "--no-cache-dir",
        "--no-cookies",
        "--no-cookies-from-browser",
        "--no-playlist",
        "--no-progress",
        "--no-part",
        "--socket-timeout",
        "15",
        "--retries",
        "1",
        "--extractor-retries",
        "1",
        "--format",
        "bestaudio",
        "--output",
        "-",
        "--",
        source.as_str(),
    ]
}

fn decode_args() -> Vec<&'static str> {
    vec![
        "-hide_banner",
        "-loglevel",
        "error",
        "-nostdin",
        "-xerror",
        "-protocol_whitelist",
        "file",
        "-i",
        INPUT_PATH,
        "-map",
        "0:a:0",
        "-f",
        "null",
        "-",
    ]
}

fn validate_duration(expected: u64, actual: u64) -> Result<()> {
    if expected.abs_diff(actual) > 2 {
        return Err(PrepareError::DurationMismatch)
    }

    Ok(())
}

fn remove_file(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::source::SourcePolicy;

    #[test]
    fn constructs_download_arguments() {
        let policy = SourcePolicy::new(vec!["example.org".into()]);
        let source = policy.validate("https://example.org/track").unwrap();

        let args = download_args(&source);

        assert!(args.contains(&"--ignore-config"));
        assert!(args.contains(&"--no-cookies"));
        assert!(args.contains(&"--no-playlist"));
        assert!(args.contains(&"--no-plugin-dirs"));

        assert!(args.windows(2).any(|args| { args == ["--format", "bestaudio"] }));

        assert!(args.windows(2).any(|args| { args == ["--output", "-"] }));

        assert_eq!(&args[args.len() - 2..], &["--", "https://example.org/track"]);
    }

    #[test]
    fn constructs_offline_decode_arguments() {
        let args = decode_args();

        assert!(args.contains(&"-xerror"));

        assert!(args.windows(2).any(|args| { args == ["-protocol_whitelist", "file"] }));

        assert!(args.windows(2).any(|args| { args == ["-i", INPUT_PATH] }));

        assert_eq!(&args[args.len() - 3..], &["-f", "null", "-"]);
    }

    #[test]
    fn accepts_matching_duration() {
        assert!(validate_duration(209, 209).is_ok());
    }

    #[test]
    fn accepts_small_duration_difference() {
        assert!(validate_duration(209, 208).is_ok());
        assert!(validate_duration(209, 210).is_ok());
        assert!(validate_duration(209, 211).is_ok());
    }

    #[test]
    fn rejects_truncated_audio() {
        assert!(matches!(validate_duration(209, 100), Err(PrepareError::DurationMismatch)));
    }

    #[test]
    fn rejects_unexpected_audio_duration() {
        assert!(matches!(validate_duration(209, 300), Err(PrepareError::DurationMismatch)));
    }
}
