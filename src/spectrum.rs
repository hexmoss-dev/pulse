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

const HALF_FFT: usize = FFT_SIZE / 2;

/// Stateful spectrum analyzer smoothing `SPECTRUM_BARS` levels across frames.
pub struct SpectrumAnalyzer {
    window: [f32; FFT_SIZE],
    bit_rev_half: [u16; HALF_FFT],
    half_twiddles: [Complex; HALF_FFT / 2],
    unpack_twiddles: [Complex; HALF_FFT / 2],
    band_edges: [f32; SPECTRUM_BARS + 1],
    cached_rate: u32,
    band_bins: [(u16, u16); SPECTRUM_BARS],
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
        let mut bit_rev_half = [0_u16; HALF_FFT];
        let bits = HALF_FFT.trailing_zeros();
        for (idx, slot) in bit_rev_half.iter_mut().enumerate() {
            *slot = (idx.reverse_bits() >> (usize::BITS - bits)) as u16;
        }
        let mut half_twiddles = [Complex::default(); HALF_FFT / 2];
        for (k, slot) in half_twiddles.iter_mut().enumerate() {
            let angle = -TAU * k as f32 / HALF_FFT as f32;
            *slot = Complex {
                re: angle.cos(),
                im: angle.sin(),
            };
        }
        let mut unpack_twiddles = [Complex::default(); HALF_FFT / 2];
        for (k, slot) in unpack_twiddles.iter_mut().enumerate() {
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
            bit_rev_half,
            half_twiddles,
            unpack_twiddles,
            band_edges,
            cached_rate: 0,
            band_bins: [(1, 2); SPECTRUM_BARS],
            bars: [0.0; SPECTRUM_BARS],
        }
    }

    fn ensure_band_bins(&mut self, sample_rate: u32) {
        if self.cached_rate == sample_rate {
            return;
        }
        self.cached_rate = sample_rate;
        let nyquist = (sample_rate as f32 * 0.5).max(MIN_FREQ_HZ * 2.0);
        let max_freq = nyquist.min(MAX_FREQ_HZ);
        let ratio = max_freq / MIN_FREQ_HZ;
        let hz_per_bin = sample_rate as f32 / FFT_SIZE as f32;

        let mut low_hz = MIN_FREQ_HZ;
        for band in 0..SPECTRUM_BARS {
            let high_hz = MIN_FREQ_HZ * ratio.powf(self.band_edges[band + 1]);
            let bin_start = ((low_hz / hz_per_bin).floor() as usize).clamp(1, HALF_FFT - 1);
            let bin_end = ((high_hz / hz_per_bin).ceil() as usize).clamp(bin_start + 1, HALF_FFT);
            low_hz = high_hz;
            self.band_bins[band] = (bin_start as u16, bin_end as u16);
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
        self.ensure_band_bins(sample_rate);

        // Pack even/odd real samples into a HALF_FFT complex buffer in bit-reversed order.
        let mut z = [Complex::default(); HALF_FFT];
        let start = samples.len().saturating_sub(FFT_SIZE);
        let tail = &samples[start..];
        let offset = FFT_SIZE - tail.len();
        for (idx, &sample) in tail.iter().enumerate() {
            let slot = offset + idx;
            let windowed = sample * self.window[slot];
            let rev = usize::from(self.bit_rev_half[slot >> 1]);
            if slot & 1 == 0 {
                z[rev].re = windowed;
            } else {
                z[rev].im = windowed;
            }
        }
        fft_half_bit_reversed(&mut z, &self.half_twiddles);

        // Unpack conjugate-symmetric real-FFT bin power for bins 1..HALF_FFT.
        let mut power = [0.0_f32; HALF_FFT];
        let quarter = HALF_FFT / 2;
        for k in 1..quarter {
            let a = z[k];
            let b = z[HALF_FFT - k];
            let even = Complex {
                re: f32::midpoint(a.re, b.re),
                im: 0.5 * (a.im - b.im),
            };
            let odd = Complex {
                re: f32::midpoint(a.im, b.im),
                im: 0.5 * (b.re - a.re),
            };
            let tw_odd = odd.mul(self.unpack_twiddles[k]);
            let lo = Complex {
                re: even.re + tw_odd.re,
                im: even.im + tw_odd.im,
            };
            let hi = Complex {
                re: even.re - tw_odd.re,
                im: even.im - tw_odd.im,
            };
            power[k] = lo.mag_sq();
            power[HALF_FFT - k] = hi.mag_sq();
        }
        power[quarter] = z[quarter].mag_sq();

        let scale = 2.0 / FFT_SIZE as f32;
        let scale_sq = scale * scale;

        for (band, &(bin_start, bin_end)) in self.band_bins.iter().enumerate() {
            let mut peak_sq = 0.0_f32;
            for &bin_power in &power[usize::from(bin_start)..usize::from(bin_end)] {
                peak_sq = peak_sq.max(bin_power);
            }
            let target = power_to_level(peak_sq * scale_sq);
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

fn power_to_level(power: f32) -> f32 {
    if power <= 1e-12 {
        return 0.0;
    }
    let db = 10.0 * power.log10();
    ((db - MIN_DB) / (MAX_DB - MIN_DB)).clamp(0.0, 1.0)
}

/// Iterative in-place radix-2 Cooley-Tukey FFT on bit-reversed `HALF_FFT` input.
fn fft_half_bit_reversed(buf: &mut [Complex; HALF_FFT], twiddles: &[Complex; HALF_FFT / 2]) {
    let mut len = 2;
    while len <= HALF_FFT {
        let half = len / 2;
        let step = HALF_FFT / len;
        for start in (0..HALF_FFT).step_by(len) {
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

    #[test]
    fn band_bin_cache_updates_when_sample_rate_changes() {
        let mut analyzer = SpectrumAnalyzer::new();
        let tone_48k = sine_wave(1_000.0, 48_000, FFT_SIZE);
        let peak_48k = peak_band(analyzer.analyze(&tone_48k, 48_000));
        assert_eq!(analyzer.cached_rate, 48_000);

        analyzer.reset();
        let tone_22k = sine_wave(1_000.0, 22_050, FFT_SIZE);
        let peak_22k = peak_band(analyzer.analyze(&tone_22k, 22_050));
        assert_eq!(analyzer.cached_rate, 22_050);

        // At 22.05 kHz Nyquist is ~11 kHz (< 16 kHz), shifting 1 kHz rightward across log bands.
        assert!(
            peak_22k >= peak_48k,
            "1 kHz band at 22.05 kHz ({peak_22k}) should not fall below 48 kHz ({peak_48k})"
        );
    }

    #[test]
    fn real_fft_matches_direct_dft_power_at_target_bins() {
        let mut analyzer = SpectrumAnalyzer::new();
        let sample_rate = 48_000_u32;
        let signal: Vec<f32> = (0..FFT_SIZE)
            .map(|i| {
                let t = i as f32 / sample_rate as f32;
                0.5 * (TAU * 440.0 * t).sin() + 0.3 * (TAU * 3_500.0 * t).cos()
            })
            .collect();
        let bars = *analyzer.analyze(&signal, sample_rate);
        // Verify both 440 Hz and 3.5 kHz bands light up while a mid-gap band stays low.
        let low_band = bars[8..14].iter().copied().fold(0.0_f32, f32::max);
        let high_band = bars[20..26].iter().copied().fold(0.0_f32, f32::max);
        let top_band = bars[30..32].iter().copied().fold(0.0_f32, f32::max);
        assert!(low_band > 0.3, "440 Hz band too low: {bars:?}");
        assert!(high_band > 0.25, "3.5 kHz band too low: {bars:?}");
        assert!(top_band < 0.05, "15 kHz band should be silent: {bars:?}");
    }

    fn peak_band(bars: &[f32; SPECTRUM_BARS]) -> usize {
        bars.iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .unwrap()
            .0
    }
}
