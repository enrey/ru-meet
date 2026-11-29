//! Speech segmentation on top of a per-frame speech classifier.
//!
//! The classifier (Silero VAD in the application) only answers "how likely is
//! this 32 ms frame speech"; [`SpeechSegmenter`] turns those answers into
//! complete speech segments with padding, hysteresis and redemption time.

use anyhow::{anyhow, Result};
use log::{debug, info, warn};
use std::collections::VecDeque;

/// Sample rate the classifier works at.
pub const SAMPLE_RATE: u32 = 16000;
/// Samples per classified frame: 32 ms at 16 kHz, the official Silero frame.
pub const FRAME_SIZE: usize = 512;

const POSITIVE_SPEECH_THRESHOLD: f32 = 0.50;
const NEGATIVE_SPEECH_THRESHOLD: f32 = 0.35;
const PRE_SPEECH_PAD_MS: usize = 300;
const POST_SPEECH_PAD_MS: usize = 400;
const MIN_SPEECH_MS: usize = 250;

/// Speech probability of one [`FRAME_SIZE`]-sample frame at [`SAMPLE_RATE`].
///
/// Implementations may keep recurrent state: frames arrive in stream order.
pub trait FrameClassifier {
    fn probability(&mut self, frame: &[f32]) -> Result<f32>;
}

/// A complete speech segment at 16 kHz.
#[derive(Debug, Clone)]
pub struct SpeechSegment {
    pub samples: Vec<f32>,
    pub start_timestamp_ms: f64,
    pub end_timestamp_ms: f64,
    pub confidence: f32,
}

/// Classifies audio in [`FRAME_SIZE`] frames and returns complete speech segments.
pub struct SpeechSegmenter<C> {
    classifier: C,
    sample_rate: u32,
    buffer: Vec<f32>,
    speech_segments: VecDeque<SpeechSegment>,
    current_speech: Vec<f32>,
    in_speech: bool,
    processed_samples: usize,
    speech_start_sample: usize,
    redemption_samples: usize,
    pre_speech_pad_samples: usize,
    post_speech_pad_samples: usize,
    min_speech_samples: usize,
    silence_samples: usize,
    pre_speech: VecDeque<f32>,
}

fn ms_to_samples(ms: usize) -> usize {
    ms * SAMPLE_RATE as usize / 1000
}

fn samples_to_ms(samples: usize) -> f64 {
    samples as f64 * 1000.0 / SAMPLE_RATE as f64
}

impl<C: FrameClassifier> SpeechSegmenter<C> {
    /// `input_sample_rate` is the rate of the audio passed to
    /// [`process_audio`](Self::process_audio); it is downsampled to 16 kHz.
    /// `redemption_time_ms` is how long a silence must last to end a segment.
    pub fn new(classifier: C, input_sample_rate: u32, redemption_time_ms: u32) -> Self {
        Self {
            classifier,
            sample_rate: input_sample_rate,
            buffer: Vec::with_capacity(FRAME_SIZE * 2),
            speech_segments: VecDeque::new(),
            current_speech: Vec::new(),
            in_speech: false,
            processed_samples: 0,
            speech_start_sample: 0,
            redemption_samples: ms_to_samples(redemption_time_ms as usize),
            pre_speech_pad_samples: ms_to_samples(PRE_SPEECH_PAD_MS),
            post_speech_pad_samples: ms_to_samples(POST_SPEECH_PAD_MS),
            min_speech_samples: ms_to_samples(MIN_SPEECH_MS),
            silence_samples: 0,
            pre_speech: VecDeque::with_capacity(ms_to_samples(PRE_SPEECH_PAD_MS)),
        }
    }

    /// Whether the last processed frame left a speech segment open.
    pub fn in_speech(&self) -> bool {
        self.in_speech
    }

    /// Samples at 16 kHz classified so far.
    pub fn processed_samples(&self) -> usize {
        self.processed_samples
    }

    /// Start (at 16 kHz) of the open speech segment, pre-padding included.
    pub fn speech_start_sample(&self) -> usize {
        self.speech_start_sample
    }

    /// Processes incoming audio and returns the speech segments it completed.
    pub fn process_audio(&mut self, samples: &[f32]) -> Result<Vec<SpeechSegment>> {
        let resampled = crate::resample::downsample_to_16k(samples, self.sample_rate);
        self.buffer.extend_from_slice(&resampled);
        let mut completed_segments = Vec::new();

        while self.buffer.len() >= FRAME_SIZE {
            let frame: Vec<f32> = self.buffer.drain(..FRAME_SIZE).collect();
            self.process_frame(&frame, frame.len())?;
            completed_segments.extend(self.speech_segments.drain(..));
        }

        Ok(completed_segments)
    }

    /// Lightweight activity mode: keeps the classifier's recurrent state and
    /// only one partial frame, without accumulating audio for transcription.
    /// Returns `(rms, probability)` per frame.
    pub fn process_activity(&mut self, samples: &[f32]) -> Result<Vec<(f32, f32)>> {
        let samples = crate::resample::downsample_to_16k(samples, self.sample_rate);
        self.buffer.extend(samples);
        let mut frames = Vec::new();
        while self.buffer.len() >= FRAME_SIZE {
            let frame: Vec<f32> = self.buffer.drain(..FRAME_SIZE).collect();
            let rms = (frame.iter().map(|sample| sample * sample).sum::<f32>() / FRAME_SIZE as f32).sqrt();
            let probability = self.classifier.probability(&frame)?;
            frames.push((rms, probability));
        }
        Ok(frames)
    }

    /// Processes the buffered remainder and ends any open speech segment.
    pub fn flush(&mut self) -> Result<Vec<SpeechSegment>> {
        debug!(
            "VAD flush: in_speech={}, current_speech_len={}, buffer_len={}, speech_segments_queued={}",
            self.in_speech,
            self.current_speech.len(),
            self.buffer.len(),
            self.speech_segments.len()
        );

        // Preserve the real post-resampling endpoint before padding the final frame.
        let real_end_sample = self.processed_samples + self.buffer.len();

        if !self.buffer.is_empty() {
            let mut frame = std::mem::take(&mut self.buffer);
            let valid_samples = frame.len();
            frame.resize(FRAME_SIZE.max(valid_samples), 0.0);
            self.process_frame(&frame, valid_samples)?;
        }

        if self.in_speech && !self.current_speech.is_empty() {
            let real_sample_count = real_end_sample
                .checked_sub(self.speech_start_sample)
                .filter(|count| *count > 0)
                .ok_or_else(|| {
                    anyhow!(
                        "VAD flush invariant violated: active speech interval [{}, {}) is empty or reversed",
                        self.speech_start_sample,
                        real_end_sample
                    )
                })?;
            if self.current_speech.len() < real_sample_count {
                return Err(anyhow!(
                    "VAD flush invariant violated: active speech buffer has {} samples, but [{}, {}) requires {}",
                    self.current_speech.len(),
                    self.speech_start_sample,
                    real_end_sample,
                    real_sample_count
                ));
            }
            let samples = self.current_speech[..real_sample_count].to_vec();
            let start_ms = samples_to_ms(self.speech_start_sample);
            let end_ms = samples_to_ms(real_end_sample);
            debug!(
                "VAD flush: Force-ending speech - start={}ms, end={}ms, duration={}ms, samples={}",
                start_ms,
                end_ms,
                end_ms - start_ms,
                samples.len()
            );
            self.speech_segments.push_back(SpeechSegment {
                samples,
                start_timestamp_ms: start_ms,
                end_timestamp_ms: end_ms,
                confidence: 0.8, // Estimated confidence for a forced end
            });
            self.current_speech.clear();
            self.in_speech = false;
        }

        Ok(self.speech_segments.drain(..).collect())
    }

    fn process_frame(&mut self, frame: &[f32], valid_samples: usize) -> Result<()> {
        if self.current_speech.len() > 1_000_000 {
            // More than ~62 seconds of accumulated speech at 16 kHz.
            warn!(
                "VAD: Accumulated speech buffer is large: {} samples ({:.1}s) - possible memory issue",
                self.current_speech.len(),
                self.current_speech.len() as f64 / SAMPLE_RATE as f64
            );
        }

        let probability = self.classifier.probability(frame)?;
        let valid = &frame[..valid_samples];

        if !self.in_speech && probability >= POSITIVE_SPEECH_THRESHOLD {
            self.in_speech = true;
            self.silence_samples = 0;
            self.speech_start_sample = self.processed_samples.saturating_sub(self.pre_speech.len());
            self.current_speech = self.pre_speech.iter().copied().collect();
            debug!(
                "VAD: Speech started at {:.0}ms (probability={probability:.3})",
                samples_to_ms(self.speech_start_sample)
            );
        }

        if self.in_speech {
            self.current_speech.extend_from_slice(valid);
            if probability < NEGATIVE_SPEECH_THRESHOLD {
                self.silence_samples += valid.len();
            } else {
                self.silence_samples = 0;
            }

            if self.silence_samples >= self.redemption_samples {
                let keep_silence = self.post_speech_pad_samples.min(self.silence_samples);
                let trim = self.silence_samples - keep_silence;
                let end_len = self.current_speech.len().saturating_sub(trim);
                let samples = self.current_speech[..end_len].to_vec();
                if samples.len() >= self.min_speech_samples {
                    let start_timestamp_ms = samples_to_ms(self.speech_start_sample);
                    let end_timestamp_ms = start_timestamp_ms + samples_to_ms(samples.len());
                    info!(
                        "VAD: Completed speech segment: {:.1}ms duration, {} samples",
                        end_timestamp_ms - start_timestamp_ms,
                        samples.len()
                    );
                    self.speech_segments.push_back(SpeechSegment {
                        samples,
                        start_timestamp_ms,
                        end_timestamp_ms,
                        confidence: probability,
                    });
                }
                self.current_speech.clear();
                self.in_speech = false;
                self.silence_samples = 0;
            }
        }

        self.pre_speech.extend(valid.iter().copied());
        while self.pre_speech.len() > self.pre_speech_pad_samples {
            self.pre_speech.pop_front();
        }
        self.processed_samples += valid.len();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Treats a frame as speech when its mean absolute level exceeds 0.1.
    struct LevelClassifier;

    impl FrameClassifier for LevelClassifier {
        fn probability(&mut self, frame: &[f32]) -> Result<f32> {
            let level = frame.iter().map(|sample| sample.abs()).sum::<f32>() / frame.len() as f32;
            Ok(if level > 0.1 { 0.9 } else { 0.0 })
        }
    }

    fn audio(parts: &[(f32, usize)]) -> Vec<f32> {
        parts
            .iter()
            .flat_map(|&(level, ms)| std::iter::repeat(level).take(ms_to_samples(ms)))
            .collect()
    }

    #[test]
    fn speech_gets_pre_padding_and_ends_after_the_redemption_time() {
        let mut segmenter = SpeechSegmenter::new(LevelClassifier, 16000, 400);
        let segments = segmenter
            .process_audio(&audio(&[(0.0, 1024), (0.5, 1024), (0.0, 1024)]))
            .unwrap();
        assert_eq!(segments.len(), 1);
        let segment = &segments[0];
        // Speech starts at frame 32 (1024 ms); 300 ms of pre-padding.
        assert_eq!(segment.start_timestamp_ms, 724.0);
        // 300 ms pre-pad + 1024 ms speech + 400 ms post-pad.
        assert_eq!(segment.samples.len(), ms_to_samples(300 + 1024 + 400));
        assert!(!segmenter.in_speech());
    }

    #[test]
    fn flush_ends_open_speech_at_the_real_end_of_the_audio() {
        let mut segmenter = SpeechSegmenter::new(LevelClassifier, 16000, 2000);
        // 1000 ms of speech: not a multiple of the 32 ms frame.
        let input = audio(&[(0.5, 1000)]);
        assert!(segmenter.process_audio(&input).unwrap().is_empty());
        assert!(segmenter.in_speech());
        let segments = segmenter.flush().unwrap();
        assert_eq!(segments.len(), 1);
        assert_eq!(segments[0].end_timestamp_ms, 1000.0);
        assert_eq!(segments[0].samples.len(), input.len());
        assert!(segmenter.flush().unwrap().is_empty());
    }

    #[test]
    fn input_at_48k_is_segmented_on_the_16k_timeline() {
        let mut segmenter = SpeechSegmenter::new(LevelClassifier, 48000, 2000);
        let input: Vec<f32> = vec![0.5; 48000];
        segmenter.process_audio(&input).unwrap();
        let segments = segmenter.flush().unwrap();
        assert_eq!(segments.len(), 1);
        assert!((segments[0].end_timestamp_ms - 1000.0).abs() < 1.0);
    }
}
