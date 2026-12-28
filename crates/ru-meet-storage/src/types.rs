//! Data the storage reads and writes, shared with the app. The app re-exports
//! each type from its old path (`crate::api::TranscriptSegment`,
//! `crate::audio::diarization::SpeakerTurn`, ...), so call sites keep working.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpeakerTurn {
    pub start: f64,
    pub end: f64,
    pub speaker: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WordTiming {
    pub byte_start: usize,
    pub start: f64,
    pub end: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecordingSource {
    Mix,
    Microphone,
    System,
}

impl RecordingSource {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Mix => "mix",
            Self::Microphone => "microphone",
            Self::System => "system",
        }
    }

    pub fn from_str(value: &str) -> Option<Self> {
        match value {
            "mix" => Some(Self::Mix),
            "microphone" => Some(Self::Microphone),
            "system" => Some(Self::System),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TermCorrection {
    pub original: String,
    pub replacement: String,
    pub start: Option<f64>,
    pub end: Option<f64>,
    pub method: String,
}

/// Custom OpenAI-compatible endpoint configuration
/// Stored as JSON in the database and used for connecting to any OpenAI-compatible API server
#[derive(Debug, Clone)]
pub struct CustomOpenAIConfig {
    /// Base URL of the OpenAI-compatible API endpoint (e.g., "http://localhost:8000/v1")
    pub endpoint: String,
    /// API key for authentication (optional if server doesn't require it)
    pub api_key: Option<String>,
    /// Model identifier to use (e.g., "gpt-4", "llama-3-70b", "mistral-7b")
    pub model: String,
    /// Maximum tokens for completion (optional)
    pub max_tokens: Option<i32>,
    /// Temperature parameter (0.0-2.0, optional)
    pub temperature: Option<f32>,
    /// Top-P sampling parameter (0.0-1.0, optional)
    pub top_p: Option<f32>,
}

#[derive(Debug)]
pub struct LibrarySearch {
    pub words: Vec<String>,
    pub corrected: Option<String>,
    pub scattered: bool,
    pub meetings: Vec<FoundMeeting>,
}

#[derive(Debug)]
pub struct FoundMeeting {
    pub id: String,
    pub in_title: bool,
    pub speakers: Vec<String>,
    pub lines: Vec<FoundLine>,
    pub summary: Vec<FoundSummaryLine>,
}

#[derive(Debug)]
pub struct FoundLine {
    pub id: String,
    pub text: String,
    pub speaker: Option<String>,
    pub start: Option<f64>,
}

#[derive(Debug)]
pub struct FoundSummaryLine {
    pub section: String,
    pub text: String,
}

#[derive(Debug, Default)]
pub struct TranscriptSearch {
    pub words: Vec<String>,
    pub lines: Vec<(String, i64)>,
}

#[derive(Debug)]
pub struct MeetingDetails {
    pub id: String,
    pub title: String,
    pub created_at: String,
    pub updated_at: String,
    pub transcripts: Vec<MeetingTranscript>,
}

#[derive(Debug)]
pub struct MeetingTranscript {
    pub id: String,
    pub text: String,
    pub timestamp: String,
    pub audio_start_time: Option<f64>,
    pub audio_end_time: Option<f64>,
    pub duration: Option<f64>,
    pub speaker: Option<String>,
    /// When each word (whitespace-separated token with a letter or digit) is
    /// said, for highlighting during playback; `null` for a word without timing.
    pub word_starts: Option<Vec<Option<f64>>>,
}

#[derive(Debug)]
pub struct TranscriptSegment {
    pub id: String,
    pub text: String,
    pub timestamp: String,
    pub audio_start_time: Option<f64>,
    pub audio_end_time: Option<f64>,
    pub duration: Option<f64>,
    pub speaker: Option<String>,
    pub words: Vec<WordTiming>,
    pub recording_source: Option<RecordingSource>,
    pub term_corrections: Vec<TermCorrection>,
}
