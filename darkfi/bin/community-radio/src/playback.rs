use std::{collections::VecDeque, io, path::Path};

use crate::{
    audio::{CHANNELS, SAMPLE_RATE},
    mixer::{Mixer, DEFAULT_FADE_SECONDS},
    pcm::{Decoder, BLOCK_FRAMES},
};

pub const BLOCK_SAMPLES: usize = BLOCK_FRAMES * CHANNELS as usize;

const MAX_BOUNDARY_SILENCE_SECONDS: usize = 5;
const MIN_SILENCE_BLOCKS: usize = 25;
const SILENCE_THRESHOLD: f32 = 0.001;

pub const MAX_BOUNDARY_SILENCE_SAMPLES: usize =
    SAMPLE_RATE as usize * CHANNELS as usize * MAX_BOUNDARY_SILENCE_SECONDS;

fn boundary_silence(buffer: &VecDeque<f32>, trailing: bool) -> usize {
    let limit = buffer.len().min(MAX_BOUNDARY_SILENCE_SAMPLES);
    let mut silent = 0;

    for offset in (0..limit).step_by(BLOCK_SAMPLES) {
        if offset + BLOCK_SAMPLES > limit {
            break
        }

        let start = if trailing { buffer.len() - offset - BLOCK_SAMPLES } else { offset };

        let quiet = buffer
            .range(start..start + BLOCK_SAMPLES)
            .all(|sample| sample.abs() <= SILENCE_THRESHOLD);

        if !quiet {
            break
        }

        silent += BLOCK_SAMPLES;
    }

    if silent >= MIN_SILENCE_BLOCKS * BLOCK_SAMPLES {
        silent
    } else {
        0
    }
}

pub struct BufferedTrack {
    decoder: Decoder,
    buffer: VecDeque<f32>,
    eof: bool,
}

impl BufferedTrack {
    pub fn open(path: &Path) -> io::Result<Self> {
        Ok(Self { decoder: Decoder::open(path)?, buffer: VecDeque::new(), eof: false })
    }

    pub fn fill(&mut self, samples: usize) -> io::Result<()> {
        while self.buffer.len() < samples && !self.eof {
            let block = self.decoder.read_block()?;

            if block.is_empty() {
                self.eof = true;
                break
            }

            self.buffer.extend(block);
        }

        Ok(())
    }

    pub fn remaining(&self) -> usize {
        self.buffer.len()
    }

    pub fn ended(&self) -> bool {
        self.eof
    }

    pub fn take(&mut self, samples: usize) -> Vec<f32> {
        let count = samples.min(self.buffer.len());

        self.buffer.drain(..count).collect()
    }

    pub fn next_block(&mut self, reserve: usize) -> io::Result<Vec<f32>> {
        self.fill(reserve + BLOCK_SAMPLES)?;

        let available = self.buffer.len().saturating_sub(reserve);

        Ok(self.take(available.min(BLOCK_SAMPLES)))
    }

    pub fn trim_leading_silence(&mut self) -> usize {
        let samples = boundary_silence(&self.buffer, false);

        self.buffer.drain(..samples);

        samples
    }

    pub fn trim_trailing_silence(&mut self) -> usize {
        if !self.eof {
            return 0
        }

        let samples = boundary_silence(&self.buffer, true);

        self.buffer.truncate(self.buffer.len() - samples);

        samples
    }

    pub fn crossfade(&mut self, next: &mut Self, mixer: &Mixer) -> io::Result<Option<Vec<f32>>> {
        let samples = mixer.samples();

        if !self.eof || self.remaining() != samples {
            return Ok(None)
        }

        next.fill(samples)?;

        if next.remaining() < samples {
            return Ok(None)
        }

        let outgoing: Vec<f32> = self.buffer.iter().copied().collect();

        let incoming: Vec<f32> = next.buffer.iter().take(samples).copied().collect();

        let mixed = mixer.mix(&outgoing, &incoming)?;

        self.buffer.clear();
        next.buffer.drain(..samples);

        Ok(Some(mixed))
    }
}

pub fn default_mixer() -> io::Result<Mixer> {
    Mixer::new(DEFAULT_FADE_SECONDS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_sustained_leading_silence() {
        let mut buffer = VecDeque::from(vec![0.0; BLOCK_SAMPLES * 50]);

        buffer.extend(vec![0.2; BLOCK_SAMPLES * 50]);

        assert_eq!(boundary_silence(&buffer, false), BLOCK_SAMPLES * 50);
    }

    #[test]
    fn detects_sustained_trailing_silence() {
        let mut buffer = VecDeque::from(vec![0.2; BLOCK_SAMPLES * 50]);

        buffer.extend(vec![0.0; BLOCK_SAMPLES * 50]);

        assert_eq!(boundary_silence(&buffer, true), BLOCK_SAMPLES * 50);
    }

    #[test]
    fn preserves_short_boundary_pauses() {
        let mut buffer = VecDeque::from(vec![0.0; BLOCK_SAMPLES * 10]);

        buffer.extend(vec![0.2; BLOCK_SAMPLES * 50]);

        assert_eq!(boundary_silence(&buffer, false), 0);
    }

    #[test]
    fn preserves_quiet_audio() {
        let buffer = VecDeque::from(vec![0.005; BLOCK_SAMPLES * 100]);

        assert_eq!(boundary_silence(&buffer, false), 0);
        assert_eq!(boundary_silence(&buffer, true), 0);
    }

    #[test]
    fn preserves_internal_silence() {
        let mut buffer = VecDeque::from(vec![0.2; BLOCK_SAMPLES * 50]);

        buffer.extend(vec![0.0; BLOCK_SAMPLES * 50]);
        buffer.extend(vec![0.2; BLOCK_SAMPLES * 50]);

        assert_eq!(boundary_silence(&buffer, false), 0);
        assert_eq!(boundary_silence(&buffer, true), 0);
    }

    #[test]
    fn bounds_silence_removal() {
        let buffer = VecDeque::from(vec![0.0; MAX_BOUNDARY_SILENCE_SAMPLES * 2]);

        assert_eq!(boundary_silence(&buffer, false), MAX_BOUNDARY_SILENCE_SAMPLES);

        assert_eq!(boundary_silence(&buffer, true), MAX_BOUNDARY_SILENCE_SAMPLES);
    }

    #[test]
    fn preserves_audio_in_either_channel() {
        let mut buffer = VecDeque::from(vec![0.0; BLOCK_SAMPLES * 50]);

        for sample in buffer.iter_mut().step_by(CHANNELS as usize) {
            *sample = 0.01;
        }

        assert_eq!(boundary_silence(&buffer, false), 0);
        assert_eq!(boundary_silence(&buffer, true), 0);
    }
}
