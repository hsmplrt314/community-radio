use std::{
    fs, io,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use serde::Deserialize;
use tracing::warn;

use crate::{
    audio::{CHANNELS, SAMPLE_RATE},
    process::ProcessRunner,
    sandbox::{Sandbox, INPUT_PATH},
};

pub const DEFAULT_INTERVAL_SECONDS: u64 = 3600;
pub const MAX_IDENT_SECONDS: usize = 30;
pub const MAX_IDENT_FILES: usize = 16;

const MAX_FILE_BYTES: u64 = 8 * 1024 * 1024;

const MAX_SAMPLES: usize = SAMPLE_RATE as usize * CHANNELS as usize * MAX_IDENT_SECONDS;

const MAX_PCM_BYTES: usize = MAX_SAMPLES * size_of::<f32>();

const DECODE_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IdentConfig {
    #[serde(default = "default_interval")]
    pub interval_seconds: u64,
    pub files: Vec<PathBuf>,
}

fn default_interval() -> u64 {
    DEFAULT_INTERVAL_SECONDS
}

impl IdentConfig {
    pub fn validate(&self) -> io::Result<()> {
        if !(60..=86400).contains(&self.interval_seconds) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Ident interval must be between 60 and 86400 seconds",
            ))
        }

        if self.files.is_empty() || self.files.len() > MAX_IDENT_FILES {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "Invalid number of ident files"))
        }

        let mut unique = std::collections::HashSet::new();

        for path in &self.files {
            if !path.is_absolute() || path.extension().and_then(|ext| ext.to_str()) != Some("ogg") {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "Ident files must use absolute Ogg paths",
                ))
            }

            if !unique.insert(path) {
                return Err(io::Error::new(io::ErrorKind::InvalidInput, "Duplicate ident file"))
            }
        }

        Ok(())
    }
}

fn decode_ident(path: &Path) -> io::Result<Vec<f32>> {
    let metadata = fs::metadata(path)?;

    if !metadata.is_file() || metadata.len() == 0 || metadata.len() > MAX_FILE_BYTES {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "Invalid ident file"))
    }

    let sandbox = Sandbox::new(ProcessRunner::new(DECODE_TIMEOUT, MAX_PCM_BYTES + 4096, 64 * 1024));

    let rate = SAMPLE_RATE.to_string();
    let channels = CHANNELS.to_string();

    let args = [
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
        "-vn",
        "-sn",
        "-dn",
        "-ar",
        &rate,
        "-ac",
        &channels,
        "-c:a",
        "pcm_f32le",
        "-f",
        "f32le",
        "pipe:1",
    ];

    let output = sandbox
        .run_with_input(Path::new("/usr/bin/ffmpeg"), &args, path)
        .map_err(io::Error::other)?;

    if !output.status.success() ||
        output.stdout.is_empty() ||
        output.stdout.len() > MAX_PCM_BYTES ||
        !output.stdout.len().is_multiple_of(CHANNELS as usize * size_of::<f32>())
    {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "Invalid ident audio"))
    }

    let mut samples = Vec::with_capacity(output.stdout.len() / size_of::<f32>());

    for chunk in output.stdout.as_chunks::<4>().0 {
        let sample = f32::from_le_bytes(*chunk);

        if !sample.is_finite() {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "Invalid ident PCM sample"))
        }

        samples.push(sample.clamp(-1., 1.));
    }

    Ok(samples)
}

pub struct IdentScheduler {
    recordings: Vec<Vec<f32>>,
    interval: Duration,
    next_due: Instant,
    previous: Option<usize>,
}

impl IdentScheduler {
    pub fn load(config: IdentConfig) -> io::Result<Self> {
        config.validate()?;

        let mut recordings = Vec::new();

        for path in &config.files {
            match decode_ident(path) {
                Ok(samples) => recordings.push(samples),

                Err(err) => {
                    warn!(
                        path = %path.display(),
                        "Unable to load station ident: {err}"
                    );
                }
            }
        }

        let interval = Duration::from_secs(config.interval_seconds);

        Ok(Self { recordings, interval, next_due: Instant::now() + interval, previous: None })
    }

    pub fn is_due(&self) -> bool {
        !self.recordings.is_empty() && Instant::now() >= self.next_due
    }

    pub fn select(&mut self) -> Option<&[f32]> {
        if !self.is_due() {
            return None
        }

        let count = self.recordings.len();

        let index = match self.previous {
            Some(previous) if count > 1 => {
                let index = fastrand::usize(..count - 1);

                if index >= previous {
                    index + 1
                } else {
                    index
                }
            }

            _ => fastrand::usize(..count),
        };

        self.previous = Some(index);

        Some(&self.recordings[index])
    }

    pub fn completed(&mut self) {
        self.next_due = Instant::now() + self.interval;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scheduler(count: usize) -> IdentScheduler {
        IdentScheduler {
            recordings: (0..count).map(|index| vec![index as f32; 2]).collect(),
            interval: Duration::from_secs(3600),
            next_due: Instant::now(),
            previous: None,
        }
    }

    #[test]
    fn defaults_to_one_hour() {
        assert_eq!(default_interval(), 3600);
    }

    #[test]
    fn empty_scheduler_is_disabled() {
        let mut scheduler = scheduler(0);

        assert!(!scheduler.is_due());
        assert!(scheduler.select().is_none());
    }

    #[test]
    fn avoids_consecutive_repetition() {
        let mut scheduler = scheduler(4);

        let mut previous = None;

        for _ in 0..100 {
            let selected = scheduler.select().unwrap()[0];

            assert_ne!(previous, Some(selected));

            previous = Some(selected);
        }
    }

    #[test]
    fn supports_single_recording() {
        let mut scheduler = scheduler(1);

        assert!(scheduler.select().is_some());
        assert!(scheduler.select().is_some());
    }

    #[test]
    fn completion_reschedules_ident() {
        let mut scheduler = scheduler(2);

        assert!(scheduler.is_due());

        scheduler.completed();

        assert!(!scheduler.is_due());
        assert!(scheduler.select().is_none());
    }

    #[test]
    fn rejects_relative_paths() {
        let config =
            IdentConfig { interval_seconds: 3600, files: vec![PathBuf::from("ident.ogg")] };

        assert!(config.validate().is_err());
    }

    #[test]
    fn rejects_duplicate_files() {
        let config = IdentConfig {
            interval_seconds: 3600,
            files: vec![PathBuf::from("/radio/ident.ogg"), PathBuf::from("/radio/ident.ogg")],
        };

        assert!(config.validate().is_err());
    }

    #[test]
    fn rejects_invalid_interval() {
        let config =
            IdentConfig { interval_seconds: 0, files: vec![PathBuf::from("/radio/ident.ogg")] };

        assert!(config.validate().is_err());
    }
}
