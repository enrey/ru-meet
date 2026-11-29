//! Mixing of the microphone and system streams into the recording mix.

use log::{debug, error, info, warn};
use std::collections::VecDeque;

/// Buffers microphone and system audio and hands out aligned mixing windows.
///
/// Each window is 600 ms; a stream that has less audio is padded with
/// silence. Each buffer holds at most eight windows and drops its oldest
/// samples beyond that.
pub struct MixerRingBuffer {
    microphone: VecDeque<f32>,
    system: VecDeque<f32>,
    window_size_samples: usize,
    max_buffer_size: usize,
    pushes: u64,
}

impl MixerRingBuffer {
    pub fn new(sample_rate: u32) -> Self {
        let window_ms = 600.0;
        let window_size_samples = (sample_rate as f32 * window_ms / 1000.0) as usize;
        let max_buffer_size = window_size_samples * 8;

        info!(
            "🔊 Ring buffer initialized: window={}ms ({} samples), max={}ms ({} samples)",
            window_ms,
            window_size_samples,
            window_ms * 8.0,
            max_buffer_size
        );

        Self {
            microphone: VecDeque::with_capacity(max_buffer_size),
            system: VecDeque::with_capacity(max_buffer_size),
            window_size_samples,
            max_buffer_size,
            pushes: 0,
        }
    }

    pub fn push_microphone(&mut self, samples: Vec<f32>) {
        self.microphone.extend(samples);
        self.after_push();
    }

    pub fn push_system(&mut self, samples: Vec<f32>) {
        self.system.extend(samples);
        self.after_push();
    }

    fn after_push(&mut self) {
        self.pushes += 1;
        if self.pushes % 200 == 0 {
            debug!(
                "📊 Ring buffer status: mic={} samples, sys={} samples (max={})",
                self.microphone.len(),
                self.system.len(),
                self.max_buffer_size
            );
        }

        if self.microphone.len() > self.max_buffer_size {
            warn!(
                "⚠️ Microphone buffer overflow: {} > {} samples, dropping oldest {} samples",
                self.microphone.len(),
                self.max_buffer_size,
                self.microphone.len() - self.max_buffer_size
            );
            let excess = self.microphone.len() - self.max_buffer_size;
            self.microphone.drain(..excess);
        }
        if self.system.len() > self.max_buffer_size {
            error!(
                "🔴 SYSTEM AUDIO BUFFER OVERFLOW: {} > {} samples, dropping {} samples - THIS CAUSES DISTORTION!",
                self.system.len(),
                self.max_buffer_size,
                self.system.len() - self.max_buffer_size
            );
            let excess = self.system.len() - self.max_buffer_size;
            self.system.drain(..excess);
        }
    }

    pub fn can_mix(&self) -> bool {
        self.microphone.len() >= self.window_size_samples
            || self.system.len() >= self.window_size_samples
    }

    /// Takes the next `(microphone, system)` window, both exactly one window long.
    pub fn extract_window(&mut self) -> Option<(Vec<f32>, Vec<f32>)> {
        if !self.can_mix() {
            return None;
        }
        let window = self.window_size_samples;
        Some((take_window(&mut self.microphone, window), take_window(&mut self.system, window)))
    }
}

fn take_window(buffer: &mut VecDeque<f32>, window: usize) -> Vec<f32> {
    let available = buffer.len().min(window);
    let mut samples: Vec<f32> = buffer.drain(..available).collect();
    samples.resize(window, 0.0);
    samples
}

/// Sums the two windows; a sum beyond ±1.0 is scaled back proportionally
/// instead of hard-clipped, which sounded like "radio breaks".
pub fn mix_window(microphone: &[f32], system: &[f32]) -> Vec<f32> {
    let len = microphone.len().max(system.len());
    (0..len)
        .map(|i| {
            let sum = microphone.get(i).copied().unwrap_or(0.0) + system.get(i).copied().unwrap_or(0.0);
            let magnitude = sum.abs();
            if magnitude > 1.0 {
                sum / magnitude
            } else {
                sum
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_short_stream_is_padded_with_silence() {
        let mut buffer = MixerRingBuffer::new(1000);
        buffer.push_microphone(vec![0.5; 600]);
        buffer.push_system(vec![0.25; 100]);
        let (microphone, system) = buffer.extract_window().unwrap();
        assert_eq!(microphone, vec![0.5; 600]);
        assert_eq!(&system[..100], &[0.25; 100]);
        assert!(system[100..].iter().all(|&sample| sample == 0.0));
        assert!(!buffer.can_mix());
    }

    #[test]
    fn overflow_drops_the_oldest_samples() {
        let mut buffer = MixerRingBuffer::new(1000);
        buffer.push_system((0..5000).map(|i| i as f32).collect());
        let (_, system) = buffer.extract_window().unwrap();
        assert_eq!(system[0], 200.0);
    }

    #[test]
    fn loud_sums_are_scaled_not_clipped() {
        let mixed = mix_window(&[0.8, 0.2], &[0.8, -0.1]);
        assert_eq!(mixed[0], 1.0);
        assert!((mixed[1] - 0.1).abs() < 1e-6);
        assert_eq!(mix_window(&[-0.9], &[-0.9]), vec![-1.0]);
    }
}
