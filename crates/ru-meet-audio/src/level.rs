//! Sample level helpers.

/// Brings samples into the valid range -1.0..=1.0.
///
/// Audio that exceeds the range is scaled down by its peak; NaN and infinity
/// become silence. Returns the peak found before scaling so callers can log it.
pub fn normalize_samples(mut samples: Vec<f32>) -> (Vec<f32>, f32) {
    let max_abs = samples
        .iter()
        .filter(|sample| sample.is_finite())
        .map(|sample| sample.abs())
        .fold(0.0f32, f32::max);

    let scale = if max_abs > 1.0 { 1.0 / max_abs } else { 1.0 };
    for sample in &mut samples {
        *sample = if sample.is_finite() {
            (*sample * scale).clamp(-1.0, 1.0)
        } else {
            0.0
        };
    }
    (samples, max_abs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn samples_in_range_are_unchanged() {
        let samples = vec![0.5, -0.5, 0.0, 0.9, -0.9];
        let (result, _) = normalize_samples(samples.clone());
        for (got, expected) in result.iter().zip(&samples) {
            assert!((got - expected).abs() < 0.001);
        }
    }

    #[test]
    fn samples_beyond_the_range_are_scaled_by_the_peak() {
        let (result, peak) = normalize_samples(vec![0.5, -0.5, 2.0, -1.5]);
        assert_eq!(peak, 2.0);
        assert!((result[0] - 0.25).abs() < 0.001);
        assert!((result[1] + 0.25).abs() < 0.001);
        assert!((result[2] - 1.0).abs() < 0.001);
        assert!((result[3] + 0.75).abs() < 0.001);
    }

    #[test]
    fn nan_and_infinity_become_silence() {
        let (result, _) = normalize_samples(vec![0.5, f32::NAN, f32::INFINITY, -0.3]);
        assert!((result[0] - 0.5).abs() < 0.001);
        assert_eq!(result[1], 0.0);
        assert_eq!(result[2], 0.0);
        assert!((result[3] + 0.3).abs() < 0.001);
    }
}
