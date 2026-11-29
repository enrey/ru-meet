//! Channel layout conversion.

/// Downmixes interleaved audio to mono.
///
/// Microphone arrays (> 2 channels) only use the first two channels: their
/// auxiliary channels for beam-forming/noise cancellation can contain
/// anti-phase signals, and averaging all of them can cancel the speech out.
pub fn audio_to_mono(audio: &[f32], channels: u16) -> Vec<f32> {
    let channels = channels.max(1);
    let effective_channels = channels.min(2) as usize;
    audio
        .chunks(channels as usize)
        .map(|frame| frame.iter().take(effective_channels).sum::<f32>() / effective_channels as f32)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stereo_frames_are_averaged() {
        let mono = audio_to_mono(&[0.2, 0.4, 0.6, 0.8], 2);
        assert!((mono[0] - 0.3).abs() < 1e-6);
        assert!((mono[1] - 0.7).abs() < 1e-6);
    }

    #[test]
    fn microphone_arrays_use_only_the_first_two_channels() {
        let mono = audio_to_mono(&[0.2, 0.4, -1.0, -1.0], 4);
        assert_eq!(mono.len(), 1);
        assert!((mono[0] - 0.3).abs() < 1e-6);
    }
}
