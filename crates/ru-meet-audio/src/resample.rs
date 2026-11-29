//! Sample-rate conversion.

use anyhow::Result;
use log::{info, warn};
use rayon::prelude::*;
use rubato::{
    Resampler, SincFixedIn, SincInterpolationParameters, SincInterpolationType, WindowFunction,
};

/// Sinc parameters chosen by conversion ratio (`to / from`).
///
/// Large up- and downsampling get a long cubic sinc for anti-aliasing; ratios
/// close to 1 get a shorter linear one. Shared by one-shot resampling and the
/// persistent live-capture resampler so both paths sound the same.
pub fn sinc_params(ratio: f64) -> SincInterpolationParameters {
    let (sinc_len, interpolation, oversampling_factor) = if ratio >= 2.0 {
        (512, SincInterpolationType::Cubic, 512)
    } else if ratio >= 1.5 {
        (384, SincInterpolationType::Cubic, 384)
    } else if ratio > 1.0 {
        (256, SincInterpolationType::Linear, 256)
    } else if ratio <= 0.5 {
        (512, SincInterpolationType::Cubic, 512)
    } else {
        (384, SincInterpolationType::Linear, 384)
    };
    SincInterpolationParameters {
        sinc_len,
        f_cutoff: 0.95,
        interpolation,
        oversampling_factor,
        window: WindowFunction::BlackmanHarris2,
    }
}

/// High-quality sinc resampling of a whole mono buffer.
pub fn resample(input: &[f32], from_sample_rate: u32, to_sample_rate: u32) -> Result<Vec<f32>> {
    if input.is_empty() {
        return Ok(Vec::new());
    }
    if from_sample_rate == to_sample_rate {
        return Ok(input.to_vec());
    }

    let ratio = to_sample_rate as f64 / from_sample_rate as f64;
    let params = sinc_params(ratio);

    // One `process` call returns about half a filter length (`output_delay`)
    // less than the input covers: the last input samples stay inside the
    // filter. Its content is not delayed, though (checked by
    // `chunked_resample_keeps_the_timeline`). Pad the input so the tail comes
    // out and cut to the exact length: pieces resampled one after another
    // then stay where they belong on the timeline.
    let padding = params.sinc_len;
    let mut resampler = SincFixedIn::<f32>::new(
        ratio,
        2.0, // Maximum relative deviation
        params,
        input.len() + padding,
        1, // Mono
    )?;

    let mut padded = Vec::with_capacity(input.len() + padding);
    padded.extend_from_slice(input);
    padded.resize(input.len() + padding, 0.0);
    let waves_out = resampler.process(&[padded], None)?;
    let expected = (input.len() as f64 * ratio).round() as usize;
    let mut output: Vec<f32> = waves_out
        .into_iter()
        .next()
        .unwrap_or_default()
        .into_iter()
        .take(expected)
        .collect();
    output.resize(expected, 0.0);
    Ok(output)
}

/// [`resample`] that returns the input unchanged when resampling fails.
pub fn resample_audio(input: &[f32], from_sample_rate: u32, to_sample_rate: u32) -> Vec<f32> {
    match resample(input, from_sample_rate, to_sample_rate) {
        Ok(result) => result,
        Err(error) => {
            warn!("Resampling failed: {error}, returning original audio");
            input.to_vec()
        }
    }
}

/// Resamples a long recording in parallel 60-second chunks.
///
/// Chunks overlap by 100 ms and are joined with a cross-fade, which avoids the
/// memory spike of one huge sinc pass while keeping its anti-aliasing quality
/// (critical for VAD accuracy downstream). `on_progress(done, total)` is
/// called after each chunk is merged. Falls back to a single-pass
/// [`resample_audio`] if any chunk fails.
pub fn chunked_resample(
    input: &[f32],
    from_rate: u32,
    to_rate: u32,
    on_progress: Option<&dyn Fn(usize, usize)>,
) -> Vec<f32> {
    if input.is_empty() || from_rate == to_rate {
        return input.to_vec();
    }

    let chunk_samples = from_rate as usize * 60;
    let overlap_input = from_rate as usize / 10;
    let ratio = to_rate as f64 / from_rate as f64;
    let overlap_output = (overlap_input as f64 * ratio) as usize;
    let estimated_output = (input.len() as f64 * ratio) as usize + 1024;

    let mut chunk_ranges: Vec<(usize, usize)> = Vec::new();
    let mut start = 0usize;
    while start < input.len() {
        let end = (start + chunk_samples + overlap_input).min(input.len());
        chunk_ranges.push((start, end));
        start += chunk_samples;
    }

    let total_chunks = chunk_ranges.len();
    info!(
        "Parallel chunked sinc resampling: {} chunks of ~60s each with 100ms cross-fade ({} total samples)",
        total_chunks,
        input.len()
    );

    let resampled_chunks: Vec<Result<Vec<f32>>> = chunk_ranges
        .par_iter()
        .map(|&(chunk_start, chunk_end)| resample(&input[chunk_start..chunk_end], from_rate, to_rate))
        .collect();

    let mut output = Vec::with_capacity(estimated_output);
    for (chunk_idx, result) in resampled_chunks.into_iter().enumerate() {
        match result {
            Ok(resampled) => {
                let fade_len = if chunk_idx == 0 {
                    0
                } else {
                    overlap_output.min(resampled.len()).min(output.len())
                };
                if fade_len > 0 {
                    let out_start = output.len() - fade_len;
                    for i in 0..fade_len {
                        let t = i as f32 / fade_len as f32;
                        output[out_start + i] = output[out_start + i] * (1.0 - t) + resampled[i] * t;
                    }
                }
                output.extend_from_slice(&resampled[fade_len..]);
            }
            Err(error) => {
                warn!(
                    "Resampling failed on chunk {}/{}: {}, falling back to single-pass sinc resampler",
                    chunk_idx + 1,
                    total_chunks,
                    error
                );
                return resample_audio(input, from_rate, to_rate);
            }
        }
        if let Some(on_progress) = on_progress {
            on_progress(chunk_idx + 1, total_chunks);
        }
    }

    info!(
        "Parallel chunked sinc resampling complete: {} -> {} samples",
        input.len(),
        output.len()
    );
    output
}

/// Cheap downsampling to 16 kHz for the VAD: a short moving-average low-pass
/// filter followed by linear interpolation. Not for audio that is listened to
/// or transcribed; use [`resample`] for that.
pub fn downsample_to_16k(samples: &[f32], sample_rate: u32) -> Vec<f32> {
    if sample_rate == 16000 {
        return samples.to_vec();
    }

    let ratio = sample_rate as f64 / 16000.0;
    let output_len = (samples.len() as f64 / ratio) as usize;

    // Normalized cutoff 0.4 * Nyquist; the window is capped at 5 samples.
    let cutoff_freq = 0.4;
    let filter_size = (sample_rate as f64 / (cutoff_freq * sample_rate as f64)) as usize;
    let filter_size = filter_size.clamp(1, 5);

    let filtered: Vec<f32> = (0..samples.len())
        .map(|i| {
            let start = i.saturating_sub(filter_size);
            let end = (i + filter_size + 1).min(samples.len());
            samples[start..end].iter().sum::<f32>() / (end - start) as f32
        })
        .collect();

    let mut resampled = Vec::with_capacity(output_len);
    for i in 0..output_len {
        let source_pos = i as f64 * ratio;
        let source_index = source_pos as usize;
        let fraction = (source_pos - source_index as f64) as f32;
        if source_index + 1 < filtered.len() {
            let first = filtered[source_index];
            let second = filtered[source_index + 1];
            resampled.push(first + (second - first) * fraction);
        } else if source_index < filtered.len() {
            resampled.push(filtered[source_index]);
        }
    }
    resampled
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chunked_resample_same_rate_is_identity() {
        let input = vec![0.1, 0.2, 0.3, 0.4, 0.5];
        assert_eq!(chunked_resample(&input, 16000, 16000, None), input);
    }

    #[test]
    fn chunked_resample_empty_input() {
        assert!(chunked_resample(&[], 48000, 16000, None).is_empty());
    }

    #[test]
    fn chunked_resample_downsamples_correctly() {
        let input: Vec<f32> = (0..96000).map(|i| i as f32 / 96000.0).collect();
        let result = chunked_resample(&input, 48000, 16000, None);
        let expected_len = 96000.0 * (16000.0 / 48000.0);
        assert!(
            (result.len() as f64 - expected_len).abs() < 200.0,
            "Expected ~{} samples, got {}",
            expected_len,
            result.len()
        );
    }

    #[test]
    fn chunked_resample_preserves_signal_range() {
        let input: Vec<f32> = (0..44100)
            .map(|i| (2.0 * std::f32::consts::PI * 440.0 * i as f32 / 44100.0).sin())
            .collect();
        for sample in chunked_resample(&input, 44100, 16000, None) {
            assert!((-1.1..=1.1).contains(&sample), "Sample {sample} out of expected range");
        }
    }

    #[test]
    fn chunked_resample_keeps_the_timeline() {
        // A click 130 s into a 150 s recording must stay at 130 s after
        // the 60-second chunks are resampled and joined.
        let mut input = vec![0.0f32; 48000 * 150];
        for sample in &mut input[48000 * 130..48000 * 130 + 48] {
            *sample = 0.9;
        }
        let progress = std::sync::Mutex::new(Vec::new());
        let record = |done: usize, total: usize| progress.lock().unwrap().push((done, total));
        let output = chunked_resample(&input, 48000, 16000, Some(&record));
        assert_eq!(output.len(), 16000 * 150);
        let peak = output
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.abs().total_cmp(&b.1.abs()))
            .map(|(index, _)| index)
            .unwrap();
        assert!((peak as i64 - 16000 * 130 - 8).abs() <= 8, "click moved to sample {peak}");
        assert_eq!(*progress.lock().unwrap(), [(1, 3), (2, 3), (3, 3)]);
    }

    #[test]
    fn chunked_resample_matches_single_pass() {
        let input: Vec<f32> = (0..48000)
            .map(|i| (2.0 * std::f32::consts::PI * 300.0 * i as f32 / 48000.0).sin() * 0.5)
            .collect();
        let single_pass = resample_audio(&input, 48000, 16000);
        let chunked = chunked_resample(&input, 48000, 16000, None);
        assert!((single_pass.len() as i64 - chunked.len() as i64).unsigned_abs() < 50);
        let max_diff = single_pass
            .iter()
            .zip(&chunked)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f32, f32::max);
        assert!(max_diff < 0.15, "Max sample difference too large: {max_diff}");
    }

    #[test]
    fn downsample_to_16k_keeps_duration() {
        let input = vec![0.25f32; 48000];
        let output = downsample_to_16k(&input, 48000);
        assert_eq!(output.len(), 16000);
        assert!(output.iter().all(|sample| (sample - 0.25).abs() < 1e-6));
    }
}
