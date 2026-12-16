use std::{
    io::{self, Read, Write},
    path::Path,
    process::{Child, ChildStdin, ChildStdout},
};

use crate::{
    audio::{BITRATE, CHANNELS, SAMPLE_RATE},
    process::ProcessRunner,
    sandbox::{Sandbox, INPUT_PATH},
};

const FFMPEG_BIN: &str = "/usr/bin/ffmpeg";

pub const BLOCK_FRAMES: usize = 960;

const FRAME_BYTES: usize = CHANNELS as usize * size_of::<f32>();

const BLOCK_BYTES: usize = BLOCK_FRAMES * FRAME_BYTES;

struct ManagedChild {
    child: Child,
}

impl Drop for ManagedChild {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub struct Decoder {
    process: ManagedChild,
    stdout: ChildStdout,
    finished: bool,
}

impl Decoder {
    pub fn open(path: &Path) -> io::Result<Self> {
        let sandbox = Sandbox::new(ProcessRunner::default());

        let sample_rate = SAMPLE_RATE.to_string();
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
            &sample_rate,
            "-ac",
            &channels,
            "-c:a",
            "pcm_f32le",
            "-f",
            "f32le",
            "pipe:1",
        ];

        let mut process = ManagedChild {
            child: sandbox
                .spawn_stream(Path::new(FFMPEG_BIN), &args, Some(path))
                .map_err(io::Error::other)?,
        };

        let stdout = process
            .child
            .stdout
            .take()
            .ok_or_else(|| io::Error::other("Missing decoder output"))?;

        Ok(Self { process, stdout, finished: false })
    }

    pub fn read_block(&mut self) -> io::Result<Vec<f32>> {
        if self.finished {
            return Ok(Vec::new())
        }

        let mut bytes = [0u8; BLOCK_BYTES];
        let mut filled = 0;

        while filled < bytes.len() {
            match self.stdout.read(&mut bytes[filled..]) {
                Ok(0) => {
                    self.finished = true;

                    let status = self.process.child.wait()?;

                    if !status.success() {
                        return Err(io::Error::other("Audio decoder failed"))
                    }

                    break
                }

                Ok(count) => filled += count,

                Err(err) if err.kind() == io::ErrorKind::Interrupted => {}

                Err(err) => return Err(err),
            }
        }

        decode_samples(&bytes[..filled])
    }
}

pub struct StreamEncoder {
    process: ManagedChild,
    stdin: Option<ChildStdin>,
    stdout: Option<ChildStdout>,
}

impl StreamEncoder {
    pub fn open() -> io::Result<Self> {
        let sandbox = Sandbox::new(ProcessRunner::default());

        let sample_rate = SAMPLE_RATE.to_string();
        let channels = CHANNELS.to_string();

        let args = [
            "-hide_banner",
            "-loglevel",
            "error",
            "-nostdin",
            "-xerror",
            "-protocol_whitelist",
            "pipe",
            "-f",
            "f32le",
            "-ar",
            &sample_rate,
            "-ac",
            &channels,
            "-i",
            "pipe:0",
            "-map_metadata",
            "-1",
            "-map_chapters",
            "-1",
            "-c:a",
            "libvorbis",
            "-b:a",
            BITRATE,
            "-page_duration",
            "200000",
            "-flush_packets",
            "1",
            "-f",
            "ogg",
            "pipe:1",
        ];

        let mut process = ManagedChild {
            child: sandbox
                .spawn_stream(Path::new(FFMPEG_BIN), &args, None)
                .map_err(io::Error::other)?,
        };

        let stdin =
            process.child.stdin.take().ok_or_else(|| io::Error::other("Missing encoder input"))?;

        let stdout = process
            .child
            .stdout
            .take()
            .ok_or_else(|| io::Error::other("Missing encoder output"))?;

        Ok(Self { process, stdin: Some(stdin), stdout: Some(stdout) })
    }

    pub fn take_output(&mut self) -> io::Result<ChildStdout> {
        self.stdout.take().ok_or_else(|| io::Error::other("Encoder output already taken"))
    }

    pub fn write_block(&mut self, samples: &[f32]) -> io::Result<()> {
        if samples.len() > BLOCK_FRAMES * CHANNELS as usize {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "PCM block exceeds permitted size",
            ))
        }

        let bytes = encode_samples(samples)?;

        let stdin =
            self.stdin.as_mut().ok_or_else(|| io::Error::other("Encoder input is closed"))?;

        stdin.write_all(&bytes)
    }

    pub fn finish(mut self) -> io::Result<()> {
        if self.stdout.is_some() {
            return Err(io::Error::other("Encoder output must be consumed concurrently"))
        }

        drop(self.stdin.take());

        let status = self.process.child.wait()?;

        if !status.success() {
            return Err(io::Error::other("Audio encoder failed"))
        }

        Ok(())
    }
}

fn decode_samples(bytes: &[u8]) -> io::Result<Vec<f32>> {
    if !bytes.len().is_multiple_of(FRAME_BYTES) {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "Incomplete PCM frame"))
    }

    let mut samples = Vec::with_capacity(bytes.len() / 4);

    for chunk in bytes.as_chunks::<4>().0 {
        let sample = f32::from_le_bytes(*chunk);

        if !sample.is_finite() {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "Invalid PCM sample"))
        }

        samples.push(sample);
    }

    Ok(samples)
}

fn encode_samples(samples: &[f32]) -> io::Result<Vec<u8>> {
    if !samples.len().is_multiple_of(CHANNELS as usize) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "Incomplete stereo frame"))
    }

    let mut bytes = Vec::with_capacity(samples.len() * 4);

    for &sample in samples {
        if !sample.is_finite() {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "Invalid PCM sample"))
        }

        bytes.extend_from_slice(&sample.clamp(-1.0, 1.0).to_le_bytes());
    }

    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_pcm_samples() {
        let samples = [0.5, -0.5, 0.25, -0.25];

        let bytes = encode_samples(&samples).unwrap();

        assert_eq!(decode_samples(&bytes).unwrap(), samples);
    }

    #[test]
    fn rejects_incomplete_frame() {
        assert!(decode_samples(&[0; 7]).is_err());
        assert!(encode_samples(&[0.0]).is_err());
    }

    #[test]
    fn rejects_non_finite_samples() {
        assert!(encode_samples(&[f32::NAN, 0.0]).is_err());
    }

    #[test]
    fn clamps_excessive_amplitude() {
        let bytes = encode_samples(&[2.0, -2.0]).unwrap();

        assert_eq!(decode_samples(&bytes).unwrap(), vec![1.0, -1.0]);
    }

    #[test]
    fn configures_twenty_millisecond_blocks() {
        assert_eq!(BLOCK_FRAMES, 960);
        assert_eq!(BLOCK_BYTES, 7680);
    }

    #[test]
    fn accepts_empty_pcm() {
        assert!(decode_samples(&[]).unwrap().is_empty());
        assert!(encode_samples(&[]).unwrap().is_empty());
    }
}
