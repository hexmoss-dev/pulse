//! Live frequency spectrum analyzer: Hann-windowed radix-2 Cooley-Tukey FFT
//! mapped to logarithmically spaced bars with smooth attack/release and decay.

use std::f32::consts::TAU;

/// Number of spectrum bars driven through `meridian_toolkit::LevelsHandle`.
pub const SPECTRUM_BARS: usize = 32;

/// Radix-2 FFT window length (~21 ms at 48 kHz).
pub const FFT_SIZE: usize = 1024;

const MIN_FREQ_HZ: f32 = 40.0;
const MAX_FREQ_HZ: f32 = 16_000.0;
const MIN_DB: f32 = -60.0;
const MAX_DB: f32 = -3.0;
const ATTACK_FACTOR: f32 = 0.65;
const RELEASE_FACTOR: f32 = 0.28;
const DECAY_MULTIPLIER: f32 = 0.78;
const SILENCE_EPSILON: f32 = 0.005;

#[derive(Clone, Copy, Default)]
struct Complex {
    re: f32,
    im: f32,
}

impl Complex {
    fn mul(self, other: Self) -> Self {
        Self {
            re: self.re * other.re - self.im * other.im,
            im: self.re * other.im + self.im * other.re,
        }
    }

    fn mag_sq(self) -> f32 {
        self.re * self.re + self.im * self.im
    }
}

/// Stateful spectrum analyzer smoothing `SPECTRUM_BARS` levels across frames.
pub struct SpectrumAnalyzer {
    window: [f32; FFT_SIZE],
    bit_rev: [u16; FFT_SIZE],
    twiddles: [Complex; FFT_SIZE / 2],
    band_edges: [f32; SPECTRUM_BARS + 1],
    bars: [f32; SPECTRUM_BARS],
}

impl Default for SpectrumAnalyzer {
    fn default() -> Self {
        Self::new()
    }
}

impl SpectrumAnalyzer {
    pub fn new() -> Self {
        let mut window = [0.0_f32; FFT_SIZE];
        let denom = (FFT_SIZE - 1) as f32;
        for (idx, slot) in window.iter_mut().enumerate() {
            *slot = 0.5 * (1.0 - (TAU * idx as f32 / denom).cos());
        }
        let mut bit_rev = [0_u16; FFT_SIZE];
        let bits = FFT_SIZE.trailing_zeros();
        for (idx, slot) in bit_rev.iter_mut().enumerate() {
            *slot = (idx.reverse_bits() >> (usize::BITS - bits)) as u16;
        }
        let mut twiddles = [Complex::default(); FFT_SIZE / 2];
        for (k, slot) in twiddles.iter_mut().enumerate() {
            let angle = -TAU * k as f32 / FFT_SIZE as f32;
            *slot = Complex {
                re: angle.cos(),
                im: angle.sin(),
            };
        }
        let mut band_edges = [0.0_f32; SPECTRUM_BARS + 1];
        for (idx, slot) in band_edges.iter_mut().enumerate() {
            *slot = idx as f32 / SPECTRUM_BARS as f32;
        }
        Self {
            window,
            bit_rev,
            twiddles,
            band_edges,
            bars: [0.0; SPECTRUM_BARS],
        }
    }

    /// Current smoothed bar heights in `0.0..=1.0`.
    pub fn bars(&self) -> &[f32; SPECTRUM_BARS] {
        &self.bars
    }

    /// Computes updated spectrum bar heights from the most recent mono `samples`
    /// at `sample_rate` Hz.
    pub fn analyze(&mut self, samples: &[f32], sample_rate: u32) -> &[f32; SPECTRUM_BARS] {
        if samples.is_empty() || sample_rate == 0 {
            let _ = self.decay();
            return &self.bars;
        }
        let mut buf = [Complex::default(); FFT_SIZE];
        let start = samples.len().saturating_sub(FFT_SIZE);
        let tail = &samples[start..];
        let offset = FFT_SIZE - tail.len();
        for (idx, &sample) in tail.iter().enumerate() {
            let slot = offset + idx;
            buf[slot].re = sample * self.window[slot];
        }
        fft_in_place(&mut buf, &self.bit_rev, &self.twiddles);

        let nyquist = (sample_rate as f32 * 0.5).max(MIN_FREQ_HZ * 2.0);
        let max_freq = nyquist.min(MAX_FREQ_HZ);
        let ratio = max_freq / MIN_FREQ_HZ;
        let half = FFT_SIZE / 2;
        let hz_per_bin = sample_rate as f32 / FFT_SIZE as f32;
        let scale = 2.0 / FFT_SIZE as f32;

        let mut low_hz = MIN_FREQ_HZ;
        for band in 0..SPECTRUM_BARS {
            let high_hz = MIN_FREQ_HZ * ratio.powf(self.band_edges[band + 1]);
            let bin_start = ((low_hz / hz_per_bin).floor() as usize).clamp(1, half - 1);
            let bin_end = ((high_hz / hz_per_bin).ceil() as usize).clamp(bin_start + 1, half);
            low_hz = high_hz;

            let mut peak_sq = 0.0_f32;
            for bin in &buf[bin_start..bin_end] {
                peak_sq = peak_sq.max(bin.mag_sq());
            }
            let target = magnitude_to_level(peak_sq.sqrt() * scale);
            let prev = self.bars[band];
            let alpha = if target > prev {
                ATTACK_FACTOR
            } else {
                RELEASE_FACTOR
            };
            self.bars[band] = (prev + (target - prev) * alpha).clamp(0.0, 1.0);
        }
        &self.bars
    }

    /// Decays all bars smoothly toward zero, returning `true` if any bar is still active.
    pub fn decay(&mut self) -> bool {
        let mut active = false;
        for bar in &mut self.bars {
            *bar *= DECAY_MULTIPLIER;
            if *bar < SILENCE_EPSILON {
                *bar = 0.0;
            } else {
                active = true;
            }
        }
        active
    }

    /// Immediately clears all bars to zero.
    pub fn reset(&mut self) {
        self.bars.fill(0.0);
    }
}

fn magnitude_to_level(magnitude: f32) -> f32 {
    if magnitude <= 1e-6 {
        return 0.0;
    }
    let db = 20.0 * magnitude.log10();
    ((db - MIN_DB) / (MAX_DB - MIN_DB)).clamp(0.0, 1.0)
}

/// Iterative in-place radix-2 Cooley-Tukey FFT using precomputed bit-reversal
/// and twiddle tables.
fn fft_in_place(
    buf: &mut [Complex; FFT_SIZE],
    bit_rev: &[u16; FFT_SIZE],
    twiddles: &[Complex; FFT_SIZE / 2],
) {
    for (i, &rev) in bit_rev.iter().enumerate() {
        let rev = usize::from(rev);
        if i < rev {
            buf.swap(i, rev);
        }
    }

    let mut len = 2;
    while len <= FFT_SIZE {
        let half = len / 2;
        let step = FFT_SIZE / len;
        for start in (0..FFT_SIZE).step_by(len) {
            for k in 0..half {
                let twiddle = twiddles[k * step];
                let odd = buf[start + k + half].mul(twiddle);
                let even = buf[start + k];
                buf[start + k] = Complex {
                    re: even.re + odd.re,
                    im: even.im + odd.im,
                };
                buf[start + k + half] = Complex {
                    re: even.re - odd.re,
                    im: even.im - odd.im,
                };
            }
        }
        len <<= 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine_wave(freq_hz: f32, sample_rate: u32, len: usize) -> Vec<f32> {
        (0..len)
            .map(|idx| (TAU * freq_hz * idx as f32 / sample_rate as f32).sin() * 0.8)
            .collect()
    }

    #[test]
    fn pure_tone_activates_its_frequency_band_above_neighbors() {
        let mut low_analyzer = SpectrumAnalyzer::new();
        let low_tone = sine_wave(120.0, 48_000, FFT_SIZE);
        let low_bars = *low_analyzer.analyze(&low_tone, 48_000);

        let mut high_analyzer = SpectrumAnalyzer::new();
        let high_tone = sine_wave(6_000.0, 48_000, FFT_SIZE);
        let high_bars = *high_analyzer.analyze(&high_tone, 48_000);

        let low_peak_idx = low_bars
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .unwrap()
            .0;
        let high_peak_idx = high_bars
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .unwrap()
            .0;

        assert!(
            low_bars[low_peak_idx] > 0.4,
            "low tone peak too weak: {low_bars:?}"
        );
        assert!(
            high_bars[high_peak_idx] > 0.4,
            "high tone peak too weak: {high_bars:?}"
        );
        assert!(
            low_peak_idx < high_peak_idx,
            "120 Hz band ({low_peak_idx}) should be below 6 kHz band ({high_peak_idx})"
        );
    }

    #[test]
    fn silence_stays_zero_and_decay_parks_at_zero() {
        let mut analyzer = SpectrumAnalyzer::new();
        let silence = vec![0.0_f32; FFT_SIZE];
        let bars = analyzer.analyze(&silence, 48_000);
        assert!(bars.iter().all(|&value| value == 0.0));

        let tone = sine_wave(1_000.0, 48_000, FFT_SIZE);
        analyzer.analyze(&tone, 48_000);
        assert!(analyzer.bars().iter().any(|&value| value > 0.1));

        let mut steps = 0;
        while analyzer.decay() {
            steps += 1;
            assert!(steps < 64, "decay must reach zero promptly");
        }
        assert!(analyzer.bars().iter().all(|&value| value == 0.0));
    }
}
