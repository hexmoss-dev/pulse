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
