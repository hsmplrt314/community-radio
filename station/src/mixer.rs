use std::{f32::consts::FRAC_PI_2, io};

use crate::audio::{CHANNELS, SAMPLE_RATE};

pub const DEFAULT_FADE_SECONDS: u32 = 7;
pub const MAX_FADE_SECONDS: u32 = 10;

pub struct Mixer {
    frames: usize,
}

impl Mixer {
    pub fn new(seconds: u32) -> io::Result<Self> {
        if seconds == 0 || seconds > MAX_FADE_SECONDS {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "Invalid mixer duration"))
        }

        Ok(Self { frames: SAMPLE_RATE as usize * seconds as usize })
    }

    pub fn frames(&self) -> usize {
        self.frames
    }

    pub fn samples(&self) -> usize {
        self.frames * CHANNELS as usize
    }

    pub fn mix(&self, outgoing: &[f32], incoming: &[f32]) -> io::Result<Vec<f32>> {
        if outgoing.len() != self.samples() || incoming.len() != self.samples() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Invalid crossfade buffer length",
            ))
        }

        let channels = CHANNELS as usize;

        let mut output = Vec::with_capacity(self.samples());

        for frame in 0..self.frames {
            let position = frame as f32 / (self.frames - 1) as f32;

            let angle = position * FRAC_PI_2;

            let fade_out = angle.cos();
            let fade_in = angle.sin();

            let mut mixed = [0.0f32; CHANNELS as usize];

            for (channel, sample) in mixed.iter_mut().enumerate() {
                let index = frame * channels + channel;

                let first = outgoing[index];
                let second = incoming[index];

                if !first.is_finite() || !second.is_finite() {
                    return Err(io::Error::new(io::ErrorKind::InvalidData, "Invalid PCM sample"))
                }

                *sample = first * fade_out + second * fade_in;
            }

            let peak = mixed.iter().fold(0.0f32, |peak, sample| peak.max(sample.abs()));

            let gain = if peak > 1.0 { 1.0 / peak } else { 1.0 };

            output.extend(mixed.iter().map(|sample| sample * gain));
        }

        Ok(output)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn configures_seven_second_buffer() {
        let mixer = Mixer::new(DEFAULT_FADE_SECONDS).unwrap();

        assert_eq!(mixer.frames(), 336000);
        assert_eq!(mixer.samples(), 672000);
    }

    #[test]
    fn rejects_invalid_duration() {
        assert!(Mixer::new(0).is_err());
        assert!(Mixer::new(11).is_err());
    }

    #[test]
    fn rejects_incorrect_buffer_size() {
        let mixer = Mixer::new(1).unwrap();

        assert!(mixer.mix(&[], &[]).is_err());
    }

    #[test]
    fn preserves_transition_endpoints() {
        let mixer = Mixer::new(1).unwrap();

        let first = vec![0.5; mixer.samples()];
        let second = vec![0.25; mixer.samples()];

        let mixed = mixer.mix(&first, &second).unwrap();

        assert!((mixed[0] - 0.5).abs() < 0.00001);

        assert!((mixed[mixed.len() - 1] - 0.25).abs() < 0.00001);
    }

    #[test]
    fn prevents_sample_clipping() {
        let mixer = Mixer::new(1).unwrap();

        let first = vec![1.0; mixer.samples()];
        let second = vec![1.0; mixer.samples()];

        let mixed = mixer.mix(&first, &second).unwrap();

        assert!(mixed.iter().all(|sample| { sample.abs() <= 1.0 }));
    }

    #[test]
    fn preserves_silence() {
        let mixer = Mixer::new(1).unwrap();

        let silence = vec![0.0; mixer.samples()];

        let mixed = mixer.mix(&silence, &silence).unwrap();

        assert!(mixed.iter().all(|sample| *sample == 0.0));
    }

    #[test]
    fn rejects_non_finite_samples() {
        let mixer = Mixer::new(1).unwrap();

        let mut first = vec![0.0; mixer.samples()];
        let second = vec![0.0; mixer.samples()];

        first[0] = f32::NAN;

        assert!(mixer.mix(&first, &second).is_err());
    }
}
