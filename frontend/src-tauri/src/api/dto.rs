//! What the meeting commands send to and take from the frontend.
//!
//! The storage types carry no serde: the JSON the frontend sees is defined
//! here and converted from them, so a change for the UI stays in the app and a
//! change of the storage does not alter the frontend's contract (ADR 0015).

use ru_meet_storage::repositories::meeting::{RecordingRecoveryCandidate, RecordingRecoveryMatch};
use ru_meet_storage::types::{self as storage, RecordingSource, TermCorrection, WordTiming};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct LibrarySearchDto {
    pub words: Vec<String>,
    pub corrected: Option<String>,
    pub scattered: bool,
    pub meetings: Vec<FoundMeetingDto>,
}

#[derive(Debug, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct FoundMeetingDto {
    pub id: String,
    pub in_title: bool,
    pub speakers: Vec<String>,
    pub lines: Vec<FoundLineDto>,
    pub summary: Vec<FoundSummaryLineDto>,
}

#[derive(Debug, Serialize, TS)]
pub struct FoundLineDto {
    pub id: String,
    pub text: String,
    pub speaker: Option<String>,
    pub start: Option<f64>,
}

#[derive(Debug, Serialize, TS)]
pub struct FoundSummaryLineDto {
    pub section: String,
    pub text: String,
}

#[derive(Debug, Serialize, TS)]
pub struct TranscriptSearchDto {
    pub words: Vec<String>,
    pub lines: Vec<TranscriptMatchDto>,
}

#[derive(Debug, Serialize, TS)]
pub struct TranscriptMatchDto {
    pub id: String,
    #[ts(type = "number")]
    pub offset: i64,
}

impl From<storage::LibrarySearch> for LibrarySearchDto {
    fn from(found: storage::LibrarySearch) -> Self {
        Self {
            words: found.words,
            corrected: found.corrected,
            scattered: found.scattered,
            meetings: found.meetings.into_iter().map(FoundMeetingDto::from).collect(),
        }
    }
}

impl From<storage::FoundMeeting> for FoundMeetingDto {
    fn from(meeting: storage::FoundMeeting) -> Self {
        Self {
            id: meeting.id,
            in_title: meeting.in_title,
            speakers: meeting.speakers,
            lines: meeting
                .lines
                .into_iter()
                .map(|line| FoundLineDto { id: line.id, text: line.text, speaker: line.speaker, start: line.start })
                .collect(),
            summary: meeting
                .summary
                .into_iter()
                .map(|line| FoundSummaryLineDto { section: line.section, text: line.text })
                .collect(),
        }
    }
}

impl From<storage::TranscriptSearch> for TranscriptSearchDto {
    fn from(found: storage::TranscriptSearch) -> Self {
        Self {
            words: found.words,
            lines: found.lines.into_iter().map(|(id, offset)| TranscriptMatchDto { id, offset }).collect(),
        }
    }
}

#[derive(Debug, Serialize, TS)]
pub struct MeetingDetails {
    pub id: String,
    pub title: String,
    pub created_at: String,
    pub updated_at: String,
    pub transcripts: Vec<MeetingTranscript>,
}

impl From<storage::MeetingDetails> for MeetingDetails {
    fn from(meeting: storage::MeetingDetails) -> Self {
        Self {
            id: meeting.id,
            title: meeting.title,
            created_at: meeting.created_at,
            updated_at: meeting.updated_at,
            transcripts: meeting.transcripts.into_iter().map(MeetingTranscript::from).collect(),
        }
    }
}

#[derive(Debug, Serialize, TS)]
pub struct MeetingTranscript {
    pub id: String,
    pub text: String,
    pub timestamp: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub audio_start_time: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub audio_end_time: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub duration: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub speaker: Option<String>,
    /// When each word (whitespace-separated token with a letter or digit) is
    /// said, for highlighting during playback; `null` for a word without timing.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub word_starts: Option<Vec<Option<f64>>>,
}

impl From<storage::MeetingTranscript> for MeetingTranscript {
    fn from(transcript: storage::MeetingTranscript) -> Self {
        Self {
            id: transcript.id,
            text: transcript.text,
            timestamp: transcript.timestamp,
            audio_start_time: transcript.audio_start_time,
            audio_end_time: transcript.audio_end_time,
            duration: transcript.duration,
            speaker: transcript.speaker,
            word_starts: transcript.word_starts,
        }
    }
}

/// A transcript segment as the frontend sends it to be saved.
#[derive(Debug, Deserialize)]
pub struct TranscriptSegmentDto {
    pub id: String,
    pub text: String,
    pub timestamp: String,
    pub audio_start_time: Option<f64>,
    pub audio_end_time: Option<f64>,
    pub duration: Option<f64>,
    #[serde(default)]
    pub speaker: Option<String>,
    #[serde(default)]
    pub words: Vec<WordTiming>,
    #[serde(default)]
    pub recording_source: Option<RecordingSource>,
    #[serde(default)]
    pub term_corrections: Vec<TermCorrection>,
}

impl From<TranscriptSegmentDto> for storage::TranscriptSegment {
    fn from(segment: TranscriptSegmentDto) -> Self {
        Self {
            id: segment.id,
            text: segment.text,
            timestamp: segment.timestamp,
            audio_start_time: segment.audio_start_time,
            audio_end_time: segment.audio_end_time,
            duration: segment.duration,
            speaker: segment.speaker,
            words: segment.words,
            recording_source: segment.recording_source,
            term_corrections: segment.term_corrections,
        }
    }
}

/// A recording draft the browser kept, to match against saved meetings.
#[derive(Debug, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RecordingRecoveryCandidateDto {
    pub draft_id: String,
    pub folder_path: Option<String>,
}

impl From<RecordingRecoveryCandidateDto> for RecordingRecoveryCandidate {
    fn from(candidate: RecordingRecoveryCandidateDto) -> Self {
        Self { draft_id: candidate.draft_id, folder_path: candidate.folder_path }
    }
}

#[derive(Debug, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RecordingRecoveryMatchDto {
    pub draft_id: String,
    pub meeting_id: String,
}

impl From<RecordingRecoveryMatch> for RecordingRecoveryMatchDto {
    fn from(found: RecordingRecoveryMatch) -> Self {
        Self { draft_id: found.draft_id, meeting_id: found.meeting_id }
    }
}

/// The OpenAI-compatible server settings as the settings screen shows them.
#[derive(Debug, Serialize, TS)]
pub struct CustomOpenAIConfigDto {
    pub endpoint: String,
    #[serde(rename = "apiKey")]
    pub api_key: Option<String>,
    pub model: String,
    #[serde(rename = "maxTokens")]
    pub max_tokens: Option<i32>,
    pub temperature: Option<f32>,
    #[serde(rename = "topP")]
    pub top_p: Option<f32>,
}

impl From<storage::CustomOpenAIConfig> for CustomOpenAIConfigDto {
    fn from(config: storage::CustomOpenAIConfig) -> Self {
        Self {
            endpoint: config.endpoint,
            api_key: config.api_key,
            model: config.model,
            max_tokens: config.max_tokens,
            temperature: config.temperature,
            top_p: config.top_p,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The frontend reads these exact keys; the storage types have no say in them.
    #[test]
    fn the_frontend_contract_keeps_its_keys() {
        let details = MeetingDetails::from(storage::MeetingDetails {
            id: "m".into(),
            title: "T".into(),
            created_at: "c".into(),
            updated_at: "u".into(),
            transcripts: vec![storage::MeetingTranscript {
                id: "t".into(),
                text: "x".into(),
                timestamp: "00:00:01".into(),
                audio_start_time: Some(1.0),
                audio_end_time: None,
                duration: None,
                speaker: Some("A".into()),
                word_starts: Some(vec![Some(1.0), None]),
            }],
        });
        assert_eq!(
            serde_json::to_string(&details).unwrap(),
            r#"{"id":"m","title":"T","created_at":"c","updated_at":"u","transcripts":[{"id":"t","text":"x","timestamp":"00:00:01","audio_start_time":1.0,"speaker":"A","word_starts":[1.0,null]}]}"#
        );
        let found = LibrarySearchDto::from(storage::LibrarySearch {
            words: vec!["w".into()],
            corrected: None,
            scattered: false,
            meetings: vec![storage::FoundMeeting {
                id: "m".into(),
                in_title: true,
                speakers: vec!["A".into()],
                lines: vec![storage::FoundLine { id: "t".into(), text: "x".into(), speaker: None, start: Some(1.0) }],
                summary: vec![storage::FoundSummaryLine { section: "S".into(), text: "y".into() }],
            }],
        });
        assert_eq!(
            serde_json::to_string(&found).unwrap(),
            r#"{"words":["w"],"corrected":null,"scattered":false,"meetings":[{"id":"m","inTitle":true,"speakers":["A"],"lines":[{"id":"t","text":"x","speaker":null,"start":1.0}],"summary":[{"section":"S","text":"y"}]}]}"#
        );
        let config = CustomOpenAIConfigDto::from(storage::CustomOpenAIConfig {
            endpoint: "e".into(),
            api_key: None,
            model: "m".into(),
            max_tokens: Some(1),
            temperature: None,
            top_p: Some(0.5),
        });
        assert_eq!(
            serde_json::to_string(&config).unwrap(),
            r#"{"endpoint":"e","apiKey":null,"model":"m","maxTokens":1,"temperature":null,"topP":0.5}"#
        );
        let segment: TranscriptSegmentDto = serde_json::from_str(
            r#"{"id":"s","text":"x","timestamp":"t","audio_start_time":1.0,"audio_end_time":null,"duration":null}"#,
        )
        .unwrap();
        assert!(segment.words.is_empty() && segment.speaker.is_none());
    }
}
