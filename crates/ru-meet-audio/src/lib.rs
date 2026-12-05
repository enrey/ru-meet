//! CPU-bound audio processing for Ru-Meet.
//!
//! Everything here is pure computation over sample buffers: no Tauri, no ONNX
//! Runtime, no database and no file I/O. The workspace builds this crate at
//! `opt-level = 3` even in development profiles, while the application crate
//! stays at `opt-level = 0` for fast rebuilds (ADR 0009). Code belongs here
//! when it runs per sample or per frame and would be slow unoptimized.

pub mod channels;
pub mod ctc;
pub mod filters;
pub mod level;
pub mod limiter;
pub mod mel;
pub mod mixer;
pub mod resample;
pub mod speech;
pub mod vad;
