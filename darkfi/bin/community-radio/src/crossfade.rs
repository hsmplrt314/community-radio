use std::{io, path::Path, time::Duration};

use crate::{
    process::ProcessRunner,
    sandbox::{Sandbox, INPUT_PATH},
};

pub const DEFAULT_CROSSFADE_SECONDS: u32 = 7;

const MAX_CROSSFADE_SECONDS: u32 = 10;
const MAX_OUTPUT_SIZE: u64 = 512 * 1024 * 1024;
const FFMPEG_BIN: &str = "/usr/bin/ffmpeg";

pub struct Crossfade {
    sandbox: Sandbox,
    seconds: u32,
}

impl Crossfade {
    pub fn new(seconds: u32) -> io::Result<Self> {
        if seconds == 0 || seconds > MAX_CROSSFADE_SECONDS {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "Invalid crossfade duration"))
        }

        Ok(Self {
            sandbox: Sandbox::new(ProcessRunner::new(
                Duration::from_secs(600),
                2 * 1024 * 1024,
                64 * 1024,
            )),
            seconds,
        })
    }

    pub fn render(
        &self,
        first: &Path,
        second: &Path,
        destination: &Path,
        available_bytes: u64,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let limit = available_bytes.min(MAX_OUTPUT_SIZE);

        if limit == 0 {
            return Err("Insufficient crossfade storage".into())
        }

        let filter = filter_expression(self.seconds);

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
            "-protocol_whitelist",
            "file",
            "-i",
            "/work/second",
            "-filter_complex",
            &filter,
            "-map",
            "[mixed]",
            "-map_metadata",
            "-1",
            "-map_chapters",
            "-1",
            "-c:a",
            "libvorbis",
            "-b:a",
            "192k",
            "-ar",
            "48000",
            "-ac",
            "2",
            "-f",
            "ogg",
            "pipe:1",
        ];

        let output = self.sandbox.run_with_two_inputs_to_file(
            Path::new(FFMPEG_BIN),
            &args,
            first,
            second,
            destination,
            limit,
        )?;

        if !output.status.success() || output.size == 0 {
            std::fs::remove_file(destination)?;

            return Err("Crossfade rendering failed".into())
        }

        Ok(())
    }
}

fn filter_expression(seconds: u32) -> String {
    format!(
        "[0:a][1:a]acrossfade=d={seconds}:\
         o=1:c1=qsin:c2=qsin,\
         alimiter=limit=0.95:level=false:latency=true[mixed]"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_default_crossfade_duration() {
        assert!(Crossfade::new(DEFAULT_CROSSFADE_SECONDS).is_ok());
    }

    #[test]
    fn rejects_zero_crossfade_duration() {
        assert!(Crossfade::new(0).is_err());
    }

    #[test]
    fn rejects_excessive_crossfade_duration() {
        assert!(Crossfade::new(11).is_err());
    }

    #[test]
    fn accepts_maximum_crossfade_duration() {
        assert!(Crossfade::new(10).is_ok());
    }

    #[test]
    fn configures_overlapping_audio() {
        let filter = filter_expression(5);

        assert!(filter.contains("acrossfade=d=5"));
        assert!(filter.contains("o=1"));
    }

    #[test]
    fn configures_equal_power_curves() {
        let filter = filter_expression(5);

        assert!(filter.contains("c1=qsin:c2=qsin"));
    }

    #[test]
    fn configures_peak_limiting() {
        let filter = filter_expression(5);

        assert!(filter.contains("alimiter=limit=0.95"));
        assert!(filter.contains("level=false"));
    }
}
