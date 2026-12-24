//! The JSON the database keeps inside columns, one record per format.
//!
//! These shapes are stored data, like the migrations: a user's database holds
//! them as they were written, so a field is never renamed or retyped here
//! without a migration of the stored values. The types the app works with
//! (`crate::types`, the repositories' own) convert to and from these records,
//! so changing those, or their serialization for the frontend, cannot change
//! what is stored. The tests pin each format with JSON literals.

use crate::repositories::recap::{RecapSource, SourceKind};
use crate::types::{CustomOpenAIConfig, TermCorrection, WordTiming};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use sqlx::Error as SqlxError;

pub(crate) fn decode<T: DeserializeOwned>(json: &str) -> Result<T, SqlxError> {
    serde_json::from_str(json).map_err(|error| SqlxError::Decode(error.into()))
}

pub(crate) fn encode<T: Serialize + ?Sized>(value: &T) -> Result<String, SqlxError> {
    serde_json::to_string(value).map_err(|error| SqlxError::Encode(error.into()))
}

/// `transcripts.diarization_source.words[]`.
#[derive(Serialize, Deserialize)]
pub(crate) struct WordTimingRecord {
    byte_start: usize,
    start: f64,
    end: f64,
}

impl From<&WordTiming> for WordTimingRecord {
    fn from(word: &WordTiming) -> Self {
        Self { byte_start: word.byte_start, start: word.start, end: word.end }
    }
}

impl From<WordTimingRecord> for WordTiming {
    fn from(word: WordTimingRecord) -> Self {
        Self { byte_start: word.byte_start, start: word.start, end: word.end }
    }
}

/// `#[serde(with)]` for a `Vec<WordTiming>` stored as `WordTimingRecord`s.
pub(crate) mod word_timings {
    use super::WordTimingRecord;
    use crate::types::WordTiming;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub(crate) fn serialize<S: Serializer>(words: &[WordTiming], serializer: S) -> Result<S::Ok, S::Error> {
        words
            .iter()
            .map(WordTimingRecord::from)
            .collect::<Vec<_>>()
            .serialize(serializer)
    }

    pub(crate) fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<WordTiming>, D::Error> {
        Ok(Vec::<WordTimingRecord>::deserialize(deserializer)?
            .into_iter()
            .map(WordTiming::from)
            .collect())
    }
}

/// `transcripts.term_corrections[]`.
#[derive(Serialize, Deserialize)]
pub(crate) struct TermCorrectionRecord {
    original: String,
    replacement: String,
    start: Option<f64>,
    end: Option<f64>,
    method: String,
}

impl From<&TermCorrection> for TermCorrectionRecord {
    fn from(correction: &TermCorrection) -> Self {
        Self {
            original: correction.original.clone(),
            replacement: correction.replacement.clone(),
            start: correction.start,
            end: correction.end,
            method: correction.method.clone(),
        }
    }
}

impl From<TermCorrectionRecord> for TermCorrection {
    fn from(correction: TermCorrectionRecord) -> Self {
        Self {
            original: correction.original,
            replacement: correction.replacement,
            start: correction.start,
            end: correction.end,
            method: correction.method,
        }
    }
}

pub(crate) fn encode_term_corrections(corrections: &[TermCorrection]) -> Result<String, SqlxError> {
    encode(&corrections.iter().map(TermCorrectionRecord::from).collect::<Vec<_>>())
}

pub(crate) fn decode_term_corrections(json: &str) -> Result<Vec<TermCorrection>, SqlxError> {
    Ok(decode::<Vec<TermCorrectionRecord>>(json)?
        .into_iter()
        .map(TermCorrection::from)
        .collect())
}

/// `openai_compatible_connection.config`.
#[derive(Serialize, Deserialize)]
pub(crate) struct CustomOpenAIConfigRecord {
    endpoint: String,
    #[serde(rename = "apiKey")]
    api_key: Option<String>,
    model: String,
    #[serde(rename = "maxTokens")]
    max_tokens: Option<i32>,
    temperature: Option<f32>,
    #[serde(rename = "topP")]
    top_p: Option<f32>,
}

impl From<&CustomOpenAIConfig> for CustomOpenAIConfigRecord {
    fn from(config: &CustomOpenAIConfig) -> Self {
        Self {
            endpoint: config.endpoint.clone(),
            api_key: config.api_key.clone(),
            model: config.model.clone(),
            max_tokens: config.max_tokens,
            temperature: config.temperature,
            top_p: config.top_p,
        }
    }
}

impl From<CustomOpenAIConfigRecord> for CustomOpenAIConfig {
    fn from(config: CustomOpenAIConfigRecord) -> Self {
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

/// `recap_sources.sources_json[].kind`.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum SourceKindRecord {
    Document,
    Text,
    Transcript,
    MediaFile,
    VideoLink,
}

/// `recap_sources.sources_json[]`.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RecapSourceRecord {
    id: String,
    kind: SourceKindRecord,
    text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    media_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    link: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    recorded_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

impl From<&RecapSource> for RecapSourceRecord {
    fn from(source: &RecapSource) -> Self {
        Self {
            id: source.id.clone(),
            kind: match source.kind {
                SourceKind::Document => SourceKindRecord::Document,
                SourceKind::Text => SourceKindRecord::Text,
                SourceKind::Transcript => SourceKindRecord::Transcript,
                SourceKind::MediaFile => SourceKindRecord::MediaFile,
                SourceKind::VideoLink => SourceKindRecord::VideoLink,
            },
            text: source.text.clone(),
            title: source.title.clone(),
            media_path: source.media_path.clone(),
            link: source.link.clone(),
            recorded_at: source.recorded_at.clone(),
            error: source.error.clone(),
        }
    }
}

impl From<RecapSourceRecord> for RecapSource {
    fn from(source: RecapSourceRecord) -> Self {
        Self {
            id: source.id,
            kind: match source.kind {
                SourceKindRecord::Document => SourceKind::Document,
                SourceKindRecord::Text => SourceKind::Text,
                SourceKindRecord::Transcript => SourceKind::Transcript,
                SourceKindRecord::MediaFile => SourceKind::MediaFile,
                SourceKindRecord::VideoLink => SourceKind::VideoLink,
            },
            text: source.text,
            title: source.title,
            media_path: source.media_path,
            link: source.link,
            recorded_at: source.recorded_at,
            error: source.error,
        }
    }
}

pub(crate) fn encode_recap_sources(sources: &[RecapSource]) -> Result<String, SqlxError> {
    encode(&sources.iter().map(RecapSourceRecord::from).collect::<Vec<_>>())
}

pub(crate) fn decode_recap_sources(json: &str) -> Result<Vec<RecapSource>, SqlxError> {
    Ok(decode::<Vec<RecapSourceRecord>>(json)?
        .into_iter()
        .map(RecapSource::from)
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Decoding stored JSON and encoding it again gives the same bytes.
    fn round_trip<T: Serialize + DeserializeOwned>(json: &str) {
        assert_eq!(encode(&decode::<T>(json).unwrap()).unwrap(), json);
    }

    #[test]
    fn stored_formats_stay_as_written() {
        round_trip::<Vec<WordTimingRecord>>(r#"[{"byte_start":0,"start":1.5,"end":2.25}]"#);
        round_trip::<Vec<TermCorrectionRecord>>(
            r#"[{"original":"гит","replacement":"git","start":1.0,"end":null,"method":"dictionary"}]"#,
        );
        round_trip::<CustomOpenAIConfigRecord>(
            r#"{"endpoint":"http://localhost:8000/v1","apiKey":null,"model":"m","maxTokens":512,"temperature":0.5,"topP":null}"#,
        );
        round_trip::<Vec<RecapSourceRecord>>(
            r#"[{"id":"a","kind":"text","text":"Текст"},{"id":"b","kind":"document","text":"","title":"lecture.pdf","mediaPath":"C:/talk.mp4","error":"No speech"},{"id":"c","kind":"mediaFile","text":"x"},{"id":"d","kind":"videoLink","text":"y","title":"https://example.com/v.mp4"},{"id":"e","kind":"transcript","text":"z","title":"Встреча"}]"#,
        );
    }

    #[test]
    fn recap_sources_convert_without_loss() {
        let json = r#"[{"id":"b","kind":"document","text":"","title":"lecture.pdf","mediaPath":"C:/talk.mp4","error":"No speech"}]"#;
        let sources = decode_recap_sources(json).unwrap();
        assert_eq!(sources[0].kind, SourceKind::Document);
        assert_eq!(encode_recap_sources(&sources).unwrap(), json);
    }
}
