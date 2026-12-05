//! Synthesized speech made even before it is stitched: the silence a TTS
//! model leaves around a phrase is cut, and every phrase is brought to one
//! loudness with a speech peak limiter instead of compression, so sentences,
//! paragraphs and recaps sound alike. Taken from Speech Studio's
//! `audio/trim.rs` and `audio/loudness.rs` (MIT); BS.1770 itself is `ebur128`.

use crate::limiter::{limit_mono, SPEECH};

/// Loudness of spoken-word podcasts.
pub const SPEECH_TARGET_LUFS: f64 = -16.0;
/// Highest sample after levelling, −1 dBFS.
const CEILING: f32 = 0.891;
/// Most a quiet phrase is raised.
const MAX_GAIN_DB: f64 = 30.0;
/// Frame of the silence measure.
const FRAME_SECONDS: f32 = 0.02;
/// Silence is this far below the loudest frame, but never above −70 dBFS.
const SILENCE_BELOW_PEAK_DB: f32 = 40.0;
const SILENCE_FLOOR_DB: f32 = -70.0;
/// Kept on each side of the speech so the first and last sounds are not cut.
const MARGIN_SECONDS: f32 = 0.06;

fn db(value: f32) -> f32 {
    20.0 * value.max(1e-9).log10()
}

/// The speech in `x` as a sample range: frames quieter than the silence
/// threshold are cut from both ends, keeping a short margin.
pub fn speech_range(x: &[f32], rate: u32) -> std::ops::Range<usize> {
    let frame = ((FRAME_SECONDS * rate as f32) as usize).max(1);
    let levels: Vec<f32> = x
        .chunks(frame)
        .map(|chunk| db((chunk.iter().map(|v| v * v).sum::<f32>() / chunk.len() as f32).sqrt()))
        .collect();
    let Some(peak) = levels.iter().copied().reduce(f32::max) else {
        return 0..0;
    };
    let threshold = (peak - SILENCE_BELOW_PEAK_DB).max(SILENCE_FLOOR_DB);
    let (Some(first), Some(last)) = (
        levels.iter().position(|level| *level > threshold),
        levels.iter().rposition(|level| *level > threshold),
    ) else {
        return 0..0;
    };
    let margin = (MARGIN_SECONDS * rate as f32) as usize;
    (first * frame).saturating_sub(margin)..((last + 1) * frame + margin).min(x.len())
}

/// Integrated loudness of `x` in LUFS. A phrase shorter than one gating
/// block (0.4 s) is measured by the mean square of its loud samples instead.
pub fn loudness(x: &[f32], rate: u32) -> Option<f64> {
    let peak = x.iter().fold(0.0f32, |max, v| max.max(v.abs()));
    if peak < 1e-4 {
        return None;
    }
    if x.len() >= (0.4 * rate as f64) as usize {
        let mut meter = ebur128::EbuR128::new(1, rate, ebur128::Mode::I).ok()?;
        meter.add_frames_f32(x).ok()?;
        if let Some(lufs) = meter.loudness_global().ok().filter(|l| l.is_finite() && *l > -70.0) {
            return Some(lufs);
        }
    }
    let loud: Vec<f64> = x
        .iter()
        .filter(|v| v.abs() > peak * 0.05)
        .map(|&v| v as f64 * v as f64)
        .collect();
    (!loud.is_empty()).then(|| -0.691 + 10.0 * (loud.iter().sum::<f64>() / loud.len() as f64).max(1e-12).log10())
}

/// Bring a phrase to `target` LUFS: linear gain (at most +30 dB), then the
/// speech limiter holds peaks under −1 dBFS. Silence is left as it is.
pub fn level(x: &mut [f32], rate: u32, target: f64) {
    let Some(now) = loudness(x, rate) else {
        return;
    };
    let gain = 10f64.powf(((target - now).min(MAX_GAIN_DB)) / 20.0) as f32;
    x.iter_mut().for_each(|v| *v *= gain);
    limit_mono(x, rate, CEILING as f64, &SPEECH);
    x.iter_mut().for_each(|v| *v = v.clamp(-CEILING, CEILING));
}

/// Trim and level one synthesized phrase.
pub fn even_phrase(x: &[f32], rate: u32) -> Vec<f32> {
    let mut phrase = x[speech_range(x, rate)].to_vec();
    level(&mut phrase, rate, SPEECH_TARGET_LUFS);
    phrase
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(seconds: f32, amplitude: f32, rate: u32) -> Vec<f32> {
        (0..(seconds * rate as f32) as usize)
            .map(|i| amplitude * (i as f32 * 2.0 * std::f32::consts::PI * 220.0 / rate as f32).sin())
            .collect()
    }

    #[test]
    fn silence_around_speech_is_cut_with_a_margin() {
        let rate = 24_000;
        let mut x = vec![0.0; rate as usize];
        x.extend(tone(1.0, 0.3, rate));
        x.extend(vec![0.0001; rate as usize]);
        let range = speech_range(&x, rate);
        let margin = (MARGIN_SECONDS * rate as f32) as usize;
        assert!(range.start.abs_diff(rate as usize - margin) <= 480, "{range:?}");
        assert!(range.end.abs_diff(2 * rate as usize + margin) <= 480, "{range:?}");
        assert_eq!(speech_range(&vec![0.0; 1000], rate), 0..0);
    }

    #[test]
    fn quiet_and_loud_phrases_come_to_the_same_loudness() {
        let rate = 24_000;
        let quiet = even_phrase(&tone(2.0, 0.02, rate), rate);
        let loud = even_phrase(&tone(2.0, 0.9, rate), rate);
        let (a, b) = (loudness(&quiet, rate).unwrap(), loudness(&loud, rate).unwrap());
        assert!((a - SPEECH_TARGET_LUFS).abs() < 1.0, "{a}");
        assert!((b - SPEECH_TARGET_LUFS).abs() < 1.0, "{b}");
        assert!(quiet.iter().chain(&loud).all(|v| v.abs() <= CEILING));
    }

    #[test]
    fn silence_stays_silent() {
        let mut x = vec![0.0; 24_000];
        level(&mut x, 24_000, SPEECH_TARGET_LUFS);
        assert!(x.iter().all(|v| *v == 0.0));
    }
}
