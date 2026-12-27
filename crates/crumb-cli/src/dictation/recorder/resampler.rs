//! Converts a device's sample rate to the one recordings use.

use std::f64::consts::PI;

use super::SAMPLE_RATE;

/// Zero crossings of the filter on each side; more make it steeper.
const CROSSINGS: f64 = 8.0;

/// Turns mono sound of any rate into 16 kHz samples, chunk by chunk. A
/// windowed-sinc filter keeps tones above 8 kHz from folding back into speech.
pub(super) struct Resampler {
    /// Input samples per output sample.
    step: f64,
    /// Highest frequency kept, as a share of what the input can hold.
    cutoff: f64,
    /// Input samples the filter looks at on each side.
    reach: usize,
    /// Input still needed, starting with silence before the first sample.
    input: Vec<f32>,
    /// Where in `input` the next output sample lies.
    next: f64,
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss
)]
impl Resampler {
    pub(super) fn new(rate: u32) -> Self {
        let step = f64::from(rate.max(1)) / f64::from(SAMPLE_RATE);
        let cutoff = step.recip().min(1.0);
        let reach = (CROSSINGS / cutoff).ceil() as usize;
        Self {
            step,
            cutoff,
            reach,
            input: vec![0.0; reach],
            next: reach as f64,
        }
    }

    pub(super) fn push(&mut self, sound: &[f32]) -> Vec<i16> {
        self.input.extend_from_slice(sound);
        let mut samples = Vec::new();
        while self.next as usize + self.reach < self.input.len() {
            samples.push(self.sample());
            self.next += self.step;
        }
        let used = (self.next as usize - self.reach).min(self.input.len());
        self.input.drain(..used);
        self.next -= used as f64;
        samples
    }

    /// The filtered input at `next`.
    fn sample(&self) -> i16 {
        let first = self.next as usize + 1 - self.reach;
        let sum: f64 = self.input[first..]
            .iter()
            .take(2 * self.reach)
            .zip(first..)
            .map(|(sample, index)| f64::from(*sample) * self.weight(index as f64 - self.next))
            .sum();
        (sum.clamp(-1.0, 1.0) * f64::from(i16::MAX)).round() as i16
    }

    /// The filter at `distance` input samples from its centre.
    fn weight(&self, distance: f64) -> f64 {
        let angle = PI * distance * self.cutoff;
        let sinc = if angle.abs() < 1e-9 {
            1.0
        } else {
            angle.sin() / angle
        };
        let window = (PI * distance / (2.0 * self.reach as f64)).cos().powi(2);
        self.cutoff * sinc * window
    }
}

#[cfg(test)]
mod tests {
    use super::Resampler;

    /// Loudest sample of one second of a tone, once the filter has settled,
    /// and how many samples it became. The tone arrives in uneven chunks.
    #[allow(clippy::cast_possible_truncation)]
    fn tone(rate: u32, frequency: f64) -> (u16, usize) {
        let sound: Vec<f32> = (0..rate)
            .map(|index| {
                let time = f64::from(index) / f64::from(rate);
                (0.5 * (std::f64::consts::TAU * frequency * time).sin()) as f32
            })
            .collect();
        let mut resampler = Resampler::new(rate);
        let samples: Vec<i16> = sound
            .chunks(441)
            .flat_map(|chunk| resampler.push(chunk))
            .collect();
        let peak = samples[100..].iter().map(|sample| sample.unsigned_abs());
        (peak.max().unwrap_or(0), samples.len())
    }

    #[test]
    fn speech_keeps_its_loudness_and_length_at_every_device_rate() {
        for rate in [8_000, 16_000, 22_050, 44_100, 48_000, 96_000, 192_000] {
            let (peak, length) = tone(rate, 1_000.0);
            assert!((15_900..16_900).contains(&peak), "{rate}: {peak}");
            assert!((15_980..=16_000).contains(&length), "{rate}: {length}");
        }
    }

    #[test]
    fn tones_that_do_not_fit_are_removed() {
        for rate in [44_100, 48_000, 96_000] {
            let (peak, _) = tone(rate, 12_000.0);
            assert!(peak < 100, "{rate}: {peak}");
        }
    }

    #[test]
    fn recordings_already_at_the_right_rate_are_unchanged() {
        let samples = Resampler::new(16_000).push(&[0.5; 100]);
        assert_eq!(samples, [16_384; 92]);
    }
}
