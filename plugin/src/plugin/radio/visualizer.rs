use std::{
    f32::consts::{FRAC_1_SQRT_2, TAU},
    sync::atomic::{AtomicU32, Ordering},
};

const BANDS: usize = 4;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct VisualizerFrame {
    pub bands: [f32; BANDS],
}

pub(super) struct AudioMeter {
    sequence: AtomicU32,
    bands: [AtomicU32; BANDS],
}

impl AudioMeter {
    pub(super) fn new() -> Self {
        Self { sequence: AtomicU32::new(0), bands: std::array::from_fn(|_| AtomicU32::new(0)) }
    }

    pub(super) fn publish(&self, frame: VisualizerFrame) {
        self.sequence.fetch_add(1, Ordering::SeqCst);

        for (target, level) in self.bands.iter().zip(frame.bands) {
            target.store(level.to_bits(), Ordering::SeqCst);
        }

        self.sequence.fetch_add(1, Ordering::SeqCst);
    }

    pub(super) fn clear(&self) {
        self.publish(VisualizerFrame::default());
    }

    pub(super) fn snapshot(&self) -> VisualizerFrame {
        for _ in 0..2 {
            let before = self.sequence.load(Ordering::SeqCst);

            if before % 2 != 0 {
                continue
            }

            let frame = VisualizerFrame {
                bands: std::array::from_fn(|index| {
                    f32::from_bits(self.bands[index].load(Ordering::SeqCst))
                }),
            };

            if self.sequence.load(Ordering::SeqCst) == before {
                return frame
            }
        }

        VisualizerFrame::default()
    }
}

struct Biquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z1: f32,
    z2: f32,
}

impl Biquad {
    fn new(sample_rate: f32, frequency: f32, highpass: bool) -> Self {
        let frequency = frequency.clamp(1., sample_rate * 0.45);
        let omega = TAU * frequency / sample_rate;
        let (sin, cos) = omega.sin_cos();
        let alpha = sin * FRAC_1_SQRT_2;
        let a0 = 1. + alpha;

        let (b0, b1, b2) = if highpass {
            ((1. + cos) / 2., -(1. + cos), (1. + cos) / 2.)
        } else {
            ((1. - cos) / 2., 1. - cos, (1. - cos) / 2.)
        };

        Self {
            b0: b0 / a0,
            b1: b1 / a0,
            b2: b2 / a0,
            a1: -2. * cos / a0,
            a2: (1. - alpha) / a0,
            z1: 0.,
            z2: 0.,
        }
    }

    fn process(&mut self, sample: f32) -> f32 {
        let output = self.b0 * sample + self.z1;

        self.z1 = self.b1 * sample - self.a1 * output + self.z2;
        self.z2 = self.b2 * sample - self.a2 * output;

        output
    }

    fn reset(&mut self) {
        self.z1 = 0.;
        self.z2 = 0.;
    }
}

struct Bandpass {
    highpass: Biquad,
    lowpass: Biquad,
}

impl Bandpass {
    fn new(sample_rate: f32, lower: f32, upper: f32) -> Self {
        Self {
            highpass: Biquad::new(sample_rate, lower, true),
            lowpass: Biquad::new(sample_rate, upper, false),
        }
    }

    fn process(&mut self, sample: f32) -> f32 {
        self.lowpass.process(self.highpass.process(sample))
    }

    fn reset(&mut self) {
        self.highpass.reset();
        self.lowpass.reset();
    }
}

pub(super) struct AudioAnalyzer {
    sample_rate: f32,
    filters: [[Bandpass; BANDS]; 2],
    smoothed: [f32; BANDS],
}

impl AudioAnalyzer {
    pub(super) fn new(sample_rate: u32) -> Self {
        let sample_rate = (sample_rate as f32).max(100.);

        let ranges = [(20., 150.), (150., 500.), (500., 2500.), (2500., 12000.)];

        Self {
            sample_rate,
            filters: std::array::from_fn(|_| {
                std::array::from_fn(|index| {
                    let (lower, upper) = ranges[index];

                    Bandpass::new(sample_rate, lower, upper)
                })
            }),
            smoothed: [0.; BANDS],
        }
    }

    pub(super) fn reset(&mut self) {
        for filter in self.filters.iter_mut().flatten() {
            filter.reset();
        }

        self.smoothed = [0.; BANDS];
    }

    pub(super) fn analyze(&mut self, samples: &[f32], channels: usize) -> VisualizerFrame {
        if channels == 0 {
            return VisualizerFrame::default()
        }

        let frames = samples.len() / channels;

        if frames == 0 {
            return VisualizerFrame::default()
        }

        let right_channel = usize::from(channels > 1);
        let mut energy = [0.; BANDS];

        for frame in samples.chunks_exact(channels) {
            let stereo = [clean_sample(frame[0]), clean_sample(frame[right_channel])];

            for (channel, sample) in stereo.into_iter().enumerate() {
                for (index, filter) in self.filters[channel].iter_mut().enumerate() {
                    let filtered = filter.process(sample);

                    energy[index] += filtered * filtered;
                }
            }
        }

        let elapsed = frames as f32 / self.sample_rate;

        for (index, value) in energy.into_iter().enumerate() {
            let rms = (value / (frames as f32 * 2.)).sqrt();
            let target = (rms * 3.).clamp(0., 1.);

            let time = if target > self.smoothed[index] { 0.035 } else { 0.220 };

            let response = 1. - (-elapsed / time).exp();

            self.smoothed[index] += (target - self.smoothed[index]) * response;
        }

        VisualizerFrame { bands: self.smoothed }
    }
}

fn clean_sample(sample: f32) -> f32 {
    if sample.is_finite() {
        sample.clamp(-1., 1.)
    } else {
        0.
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn analyze_tone(frequency: f32) -> VisualizerFrame {
        let mut analyzer = AudioAnalyzer::new(48000);
        let mut result = VisualizerFrame::default();

        for block in 0..64 {
            let mut samples = Vec::with_capacity(2048);

            for frame in 0..1024 {
                let position = (block * 1024 + frame) as f32;
                let sample = (TAU * frequency * position / 48000.).sin() * 0.2;

                samples.extend([sample, sample]);
            }

            result = analyzer.analyze(&samples, 2);
        }

        result
    }

    #[test]
    fn bass_reacts_to_low_frequencies() {
        let frame = analyze_tone(60.);

        assert!(frame.bands[0] > frame.bands[1]);
        assert!(frame.bands[0] > frame.bands[2]);
        assert!(frame.bands[0] > frame.bands[3]);
    }

    #[test]
    fn midrange_does_not_drive_bass() {
        let frame = analyze_tone(1000.);

        assert!(frame.bands[2] > frame.bands[0]);
    }

    #[test]
    fn treble_reacts_to_high_frequencies() {
        let frame = analyze_tone(6000.);

        assert!(frame.bands[3] > frame.bands[0]);
        assert!(frame.bands[3] > frame.bands[1]);
        assert!(frame.bands[3] > frame.bands[2]);
    }

    #[test]
    fn both_channels_contribute_to_frequency_analysis() {
        let mut left = AudioAnalyzer::new(48_000);
        let mut right = AudioAnalyzer::new(48_000);

        let mut left_samples = Vec::with_capacity(2048);
        let mut right_samples = Vec::with_capacity(2048);

        for index in 0..1024 {
            let sample = (TAU * 1000. * index as f32 / 48_000.).sin() * 0.4;

            left_samples.extend([sample, 0.]);
            right_samples.extend([0., sample]);
        }

        let left_frame = left.analyze(&left_samples, 2);
        let right_frame = right.analyze(&right_samples, 2);

        assert!(left_frame.bands[2] > 0.);
        assert!(right_frame.bands[2] > 0.);

        for (a, b) in left_frame.bands.into_iter().zip(right_frame.bands) {
            assert!((a - b).abs() < 0.00001);
        }
    }

    #[test]
    fn reset_clears_frequency_history() {
        let mut analyzer = AudioAnalyzer::new(48_000);

        let samples: Vec<f32> =
            (0..2048).map(|index| (TAU * 1000. * index as f32 / 48_000.).sin() * 0.4).collect();

        let active = analyzer.analyze(&samples, 1);

        assert!(active.bands[2] > 0.);

        analyzer.reset();

        let silence = analyzer.analyze(&[0.; 2048], 1);

        assert_eq!(silence, VisualizerFrame::default());
    }

    #[test]
    fn invalid_samples_produce_finite_levels() {
        let mut analyzer = AudioAnalyzer::new(48_000);

        let samples = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 0.];

        let frame = analyzer.analyze(&samples, 2);

        for level in frame.bands {
            assert!(level.is_finite());
            assert!((0. ..=1.).contains(&level));
        }

        assert_eq!(analyzer.analyze(&[], 2), VisualizerFrame::default(),);

        assert_eq!(analyzer.analyze(&samples, 0), VisualizerFrame::default(),);
    }

    #[test]
    fn publishes_and_clears_frame() {
        let meter = AudioMeter::new();
        let frame = analyze_tone(60.);

        meter.publish(frame);

        assert_eq!(meter.snapshot(), frame);

        meter.clear();

        assert_eq!(meter.snapshot(), VisualizerFrame::default());
    }
}
