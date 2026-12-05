use crate::types::{TranscriptSearchResult, TranscriptSegment};
use crate::types::SpeakerTurn;
use crate::types::WordTiming;
use crate::repositories::voiceprint::VoiceprintRepository;
use chrono::Utc;
use serde::{Deserialize, Serialize};
use sqlx::{Connection, Error as SqlxError, SqlitePool};
use tracing::{error, info};
use uuid::Uuid;

pub struct TranscriptsRepository;

#[derive(Debug)]
pub struct SpeakerLabelUpdate {
    pub audio_start_time: f64,
    pub audio_end_time: f64,
    pub speaker: String,
}

#[derive(Serialize, Deserialize)]
struct DiarizationSource {
    text: String,
    start: f64,
    end: f64,
    #[serde(with = "crate::records::word_timings")]
    words: Vec<WordTiming>,
}

#[derive(sqlx::FromRow)]
struct DiarizationRow {
    id: String,
    transcript: String,
    timestamp: String,
    audio_start_time: Option<f64>,
    audio_end_time: Option<f64>,
    diarization_source: Option<String>,
    diarization_parent: Option<String>,
    recording_source: Option<String>,
    term_corrections: Option<String>,
}

/// A tied turn at most this share of the longest tied one counts as an
/// interjection inside it and takes the word.
const INTERJECTION_SHARE: f64 = 0.5;

fn overlap(start: f64, end: f64, turn: &SpeakerTurn) -> f64 {
    (end.min(turn.end) - start.max(turn.start)).max(0.0)
}

fn segment_speaker(start: f64, end: f64, turns: &[SpeakerTurn]) -> Option<&str> {
    turns
        .iter()
        .map(|turn| (overlap(start, end, turn), turn.speaker.as_str()))
        .filter(|(amount, _)| *amount > 0.0)
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, speaker)| speaker)
}

impl DiarizationSource {
    fn is_usable(&self) -> bool {
        self.start.is_finite()
            && self.end.is_finite()
            && self.start >= 0.0
            && self.end > self.start
            && self.words.first().is_some_and(|word| word.byte_start == 0)
            && self.words.iter().all(|word| {
                word.byte_start < self.text.len()
                    && self.text.is_char_boundary(word.byte_start)
                    && word.start >= self.start
                    && word.end <= self.end + 1e-6
                    && word.end >= word.start
            })
            && self.words.windows(2).all(|pair| {
                pair[0].byte_start < pair[1].byte_start && pair[0].start <= pair[1].start
            })
            && (self.words.len() == 1 || self.words[0].start < self.words.last().unwrap().start)
    }

    fn split<'a>(&'a self, turns: &'a [SpeakerTurn]) -> Vec<(&'a str, f64, f64, Option<&'a str>)> {
        let fallback = segment_speaker(self.start, self.end, turns);
        let mut parts = Vec::new();
        let (mut byte, mut start, mut speaker) = (0, self.start, None);
        let mut spoken_end = start;
        for word in &self.words {
            // Zero-length token ranges can still locate a word. Treat the end
            // of a turn as exclusive at such a boundary.
            let score = |turn: &SpeakerTurn| {
                if word.start == word.end {
                    f64::from(turn.start <= word.start && word.start < turn.end)
                } else {
                    overlap(word.start, word.end, turn)
                }
            };
            let best = turns.iter().map(score).fold(0.0, f64::max);
            let next = if best > 0.0 {
                // On near ties a short interjection nested in a much longer
                // turn wins ("да" over the overlapped monologue); otherwise
                // keep the current speaker. For an initial tie use the
                // midpoint, then a deterministic speaker order.
                let midpoint = (word.start + word.end) / 2.0;
                let tied: Vec<&SpeakerTurn> = turns
                    .iter()
                    .filter(|turn| score(turn) > 0.0 && best - score(turn) <= 0.001)
                    .collect();
                let longest = tied
                    .iter()
                    .map(|turn| turn.end - turn.start)
                    .fold(0.0, f64::max);
                tied.into_iter()
                    .min_by_key(|turn| {
                        (
                            turn.end - turn.start > INTERJECTION_SHARE * longest,
                            speaker != Some(turn.speaker.as_str()),
                            !(turn.start <= midpoint && midpoint < turn.end),
                            turn.speaker.as_str(),
                        )
                    })
                    .map(|turn| turn.speaker.as_str())
            } else {
                speaker.or(fallback)
            };

            if word.byte_start == 0 {
                speaker = next;
            } else if next != speaker && word.start > start {
                parts.push((
                    &self.text[byte..word.byte_start],
                    start,
                    spoken_end.min(word.start),
                    speaker,
                ));
                (byte, start, speaker) = (word.byte_start, word.start, next);
                spoken_end = start;
            }
            spoken_end = spoken_end.max(word.end);
        }
        parts.push((&self.text[byte..], start, self.end, speaker));
        parts
    }
}

/// A new speaker takes a user's name when at least this share of its speech
/// falls where that name was given before.
const NAME_CARRY_MIN_SHARE: f64 = 0.3;

/// Names the user gave speakers, as time ranges: renamed turns of the stored
/// timeline, and transcript rows renamed by older versions (`speaker_edited`),
/// whose timeline may already have lost the names.
async fn named_ranges(
    transaction: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    meeting_id: &str,
) -> Result<Vec<(f64, f64, String)>, SqlxError> {
    let mut named = sqlx::query_as::<_, (f64, f64, String)>(
        "SELECT start_time, end_time, speaker FROM diarization_turns
         WHERE meeting_id = ? AND original_speaker IS NOT NULL",
    )
    .bind(meeting_id)
    .fetch_all(&mut **transaction)
    .await?;
    named.extend(
        sqlx::query_as::<_, (f64, f64, String)>(
            "SELECT audio_start_time, audio_end_time, speaker FROM transcripts
             WHERE meeting_id = ? AND speaker_edited = 1 AND speaker IS NOT NULL
               AND audio_start_time IS NOT NULL AND audio_end_time IS NOT NULL",
        )
        .bind(meeting_id)
        .fetch_all(&mut **transaction)
        .await?,
    );
    Ok(named)
}

/// Which diarizer label takes which user-given name: each label the name it
/// overlaps most in time, one label per name, largest overlaps first.
fn carry_names(
    turns: &[SpeakerTurn],
    named: &[(f64, f64, String)],
) -> std::collections::HashMap<String, String> {
    use std::collections::{HashMap, HashSet};
    let mut speech: HashMap<&str, f64> = HashMap::new();
    let mut shared: HashMap<(&str, &str), f64> = HashMap::new();
    for turn in turns {
        *speech.entry(turn.speaker.as_str()).or_default() += (turn.end - turn.start).max(0.0);
        for (start, end, name) in named {
            let seconds = overlap(*start, *end, turn);
            if seconds > 0.0 {
                *shared.entry((turn.speaker.as_str(), name.as_str())).or_default() += seconds;
            }
        }
    }
    let mut pairs: Vec<_> = shared.into_iter().collect();
    pairs.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let (mut labels, mut names) = (HashSet::new(), HashSet::new());
    let mut carried = HashMap::new();
    for ((label, name), seconds) in pairs {
        let enough = speech
            .get(label)
            .is_some_and(|total| seconds >= NAME_CARRY_MIN_SHARE * total);
        if enough && !labels.contains(label) && !names.contains(name) {
            labels.insert(label);
            names.insert(name);
            carried.insert(label.to_owned(), name.to_owned());
        }
    }
    carried
}

/// Store a new speaker timeline, carrying over the names the user gave
/// speakers before; each renamed turn keeps the diarizer's label as
/// `original_speaker`. Returns the turns as stored.
async fn replace_speaker_turns(
    transaction: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    meeting_id: &str,
    turns: &[SpeakerTurn],
) -> Result<Vec<SpeakerTurn>, SqlxError> {
    let turns: Vec<SpeakerTurn> = turns
        .iter()
        .filter(|turn| {
            turn.start.is_finite()
                && turn.end.is_finite()
                && turn.start >= 0.0
                && turn.end > turn.start
        })
        .cloned()
        .collect();
    let names = carry_names(&turns, &named_ranges(transaction, meeting_id).await?);
    sqlx::query("DELETE FROM diarization_turns WHERE meeting_id = ?")
        .bind(meeting_id)
        .execute(&mut **transaction)
        .await?;
    let mut applied = Vec::with_capacity(turns.len());
    for turn in turns {
        let name = names.get(&turn.speaker).cloned();
        sqlx::query("INSERT INTO diarization_turns (meeting_id, start_time, end_time, speaker, original_speaker) VALUES (?, ?, ?, ?, ?)")
            .bind(meeting_id)
            .bind(turn.start)
            .bind(turn.end)
            .bind(name.as_deref().unwrap_or(&turn.speaker))
            .bind(name.as_ref().map(|_| &turn.speaker))
            .execute(&mut **transaction)
            .await?;
        applied.push(SpeakerTurn {
            speaker: name.unwrap_or(turn.speaker),
            ..turn
        });
    }
    // The names now live in the timeline; rows follow it from here on.
    sqlx::query("UPDATE transcripts SET speaker_edited = 0 WHERE meeting_id = ? AND speaker_edited = 1")
        .bind(meeting_id)
        .execute(&mut **transaction)
        .await?;
    Ok(applied)
}

/// When each whitespace-separated token of a row is said, for highlighting
/// words during playback: the start of the first timed word inside the token,
/// `None` for a token without one. Only tokens with a letter or digit count,
/// as the transcript view counts words. `offset` is where the row's text
/// starts in the recognized utterance the timings refer to.
fn token_starts(text: &str, offset: usize, words: &[WordTiming]) -> Vec<Option<f64>> {
    let mut tokens = Vec::new();
    let mut position = 0;
    for token in text.split_whitespace() {
        let start = position + text[position..].find(token).unwrap_or(0);
        position = start + token.len();
        if !token.chars().any(char::is_alphanumeric) {
            continue;
        }
        let (from, to) = (offset + start, offset + position);
        let first = words.partition_point(|word| word.byte_start < from);
        tokens.push(
            words
                .get(first)
                .filter(|word| word.byte_start < to && word.start.is_finite())
                .map(|word| word.start),
        );
    }
    tokens
}

impl TranscriptsRepository {
    /// Per-token word starts (see `token_starts`) of the given rows, from the
    /// word timings stored with the utterance each row was split from. Rows of
    /// an utterance whose text was edited since get none.
    pub async fn word_starts(
        pool: &SqlitePool,
        meeting_id: &str,
        ids: &[String],
    ) -> Result<std::collections::HashMap<String, Vec<Option<f64>>>, SqlxError> {
        let wanted = serde_json::to_string(ids).map_err(|error| SqlxError::Encode(error.into()))?;
        let rows = sqlx::query_as::<_, (String, String, String, Option<String>)>(
            "SELECT id, transcript, COALESCE(diarization_parent, id) AS root, diarization_source
             FROM transcripts
             WHERE meeting_id = ?1 AND COALESCE(diarization_parent, id) IN (
                 SELECT COALESCE(diarization_parent, id) FROM transcripts
                 WHERE meeting_id = ?1 AND id IN (SELECT value FROM json_each(?2)))
             ORDER BY root, id",
        )
        .bind(meeting_id)
        .bind(wanted)
        .fetch_all(pool)
        .await?;

        let mut starts = std::collections::HashMap::new();
        for group in rows.chunk_by(|a, b| a.2 == b.2) {
            // The utterance's own row sorts first: its id prefixes its parts'.
            let Some(source) = group
                .first()
                .filter(|row| row.0 == row.2)
                .and_then(|row| row.3.as_deref())
                .and_then(|source| serde_json::from_str::<DiarizationSource>(source).ok())
                .filter(DiarizationSource::is_usable)
            else {
                continue;
            };
            if !source.text.bytes().eq(group.iter().flat_map(|row| row.1.bytes())) {
                continue;
            }
            let mut offset = 0;
            for (id, text, ..) in group {
                if ids.contains(id) {
                    starts.insert(id.clone(), token_starts(text, offset, &source.words));
                }
                offset += text.len();
            }
        }
        Ok(starts)
    }

    /// Find the phrase at the selected speaker/time and its index in the
    /// transcript's stable pagination order. A nearby phrase is used when the
    /// diarizer's speech interval falls between transcription segments.
    pub async fn find_transcript_at_time(
        pool: &SqlitePool,
        meeting_id: &str,
        speaker: &str,
        time: f64,
    ) -> Result<Option<(String, i64)>, SqlxError> {
        let selected = sqlx::query_as::<_, (String, f64)>(
            "SELECT id, audio_start_time FROM transcripts
             WHERE meeting_id = ? AND audio_start_time IS NOT NULL
             ORDER BY
               CASE
                 WHEN speaker = ? AND audio_start_time <= ? AND audio_end_time >= ? THEN 0
                 WHEN audio_start_time <= ? AND audio_end_time >= ? THEN 1
                 WHEN speaker = ? THEN 2
                 ELSE 3
               END,
               ABS(audio_start_time - ?), id
             LIMIT 1",
        )
        .bind(meeting_id)
        .bind(speaker)
        .bind(time)
        .bind(time)
        .bind(time)
        .bind(time)
        .bind(speaker)
        .bind(time)
        .fetch_optional(pool)
        .await?;
        let Some((id, start)) = selected else {
            return Ok(None);
        };
        let (offset,): (i64,) = sqlx::query_as(
            "SELECT COUNT(*) FROM transcripts
             WHERE meeting_id = ? AND (audio_start_time IS NULL
               OR audio_start_time < ? OR (audio_start_time = ? AND id < ?))",
        )
        .bind(meeting_id)
        .bind(start)
        .bind(start)
        .bind(&id)
        .fetch_one(pool)
        .await?;
        Ok(Some((id, offset)))
    }

    /// Saves a new meeting and its associated transcript segments.
    /// This function uses a transaction to ensure that either both the meeting
    /// and all its transcripts are saved, or none of them are.
    pub async fn save_transcript(
        pool: &SqlitePool,
        meeting_title: &str,
        transcripts: &[TranscriptSegment],
        folder_path: Option<String>,
    ) -> Result<String, SqlxError> {
        let meeting_id = format!("meeting-{}", Uuid::new_v4());

        let mut conn = pool.acquire().await?;
        let mut transaction = conn.begin().await?;

        let now = Utc::now();

        // 1. Create the new meeting
        let result = sqlx::query(
            "INSERT INTO meetings (id, title, created_at, updated_at, folder_path) VALUES (?, ?, ?, ?, ?)",
        )
        .bind(&meeting_id)
        .bind(meeting_title)
        .bind(now)
        .bind(now)
        .bind(&folder_path)
        .execute(&mut *transaction)
        .await;

        if let Err(e) = result {
            error!("Failed to create meeting '{}': {}", meeting_title, e);
            transaction.rollback().await?;
            return Err(e);
        }

        info!("Successfully created meeting with id: {}", meeting_id);

        // 2. Save each transcript segment with audio timing fields
        for segment in transcripts {
            let transcript_id = format!("transcript-{}", Uuid::new_v4());
            let result =
                Self::insert_segment(&mut transaction, &meeting_id, &transcript_id, segment).await;

            if let Err(e) = result {
                error!(
                    "Failed to save transcript segment for meeting {}: {}",
                    meeting_id, e
                );
                transaction.rollback().await?;
                return Err(e);
            }
        }

        info!(
            "Successfully saved {} transcript segments for meeting {}",
            transcripts.len(),
            meeting_id
        );

        // Commit the transaction
        transaction.commit().await?;

        Ok(meeting_id)
    }

    pub(crate) async fn insert_segment(
        transaction: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
        meeting_id: &str,
        id: &str,
        segment: &TranscriptSegment,
    ) -> Result<(), SqlxError> {
        let source = match (segment.audio_start_time, segment.audio_end_time) {
            (Some(start), Some(end)) if !segment.words.is_empty() => {
                let source = DiarizationSource {
                    text: segment.text.clone(),
                    start,
                    end,
                    words: segment.words.clone(),
                };
                source
                    .is_usable()
                    .then(|| {
                        serde_json::to_string(&source)
                            .map_err(|error| SqlxError::Encode(error.into()))
                    })
                    .transpose()?
            }
            _ => None,
        };
        let corrections = (!segment.term_corrections.is_empty())
            .then(|| crate::records::encode_term_corrections(&segment.term_corrections))
            .transpose()?;
        sqlx::query(
            "INSERT INTO transcripts (id, meeting_id, transcript, timestamp, audio_start_time, audio_end_time, duration, speaker, diarization_source, recording_source, term_corrections)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)"
        )
        .bind(id)
        .bind(meeting_id)
        .bind(&segment.text)
        .bind(&segment.timestamp)
        .bind(segment.audio_start_time)
        .bind(segment.audio_end_time)
        .bind(segment.duration)
        .bind(&segment.speaker)
        .bind(source)
        .bind(segment.recording_source.map(|source| source.as_str()))
        .bind(corrections)
        .execute(&mut **transaction)
        .await?;
        Ok(())
    }

    /// Persists labels produced by the post-save diarization worker. Matching
    /// by recording-relative bounds is stable across frontend and SQLite data.
    pub async fn update_speakers(
        pool: &SqlitePool,
        meeting_id: &str,
        labels: &[SpeakerLabelUpdate],
        turns: &[SpeakerTurn],
    ) -> Result<(), SqlxError> {
        let mut conn = pool.acquire().await?;
        let mut transaction = conn.begin().await?;

        // First, so user-given names carry over to the new labels.
        let applied = replace_speaker_turns(&mut transaction, meeting_id, turns).await?;
        let names: std::collections::HashMap<String, String> = applied
            .iter()
            .zip(turns.iter().filter(|turn| {
                turn.start.is_finite() && turn.end.is_finite() && turn.start >= 0.0 && turn.end > turn.start
            }))
            .map(|(named, raw)| (raw.speaker.clone(), named.speaker.clone()))
            .collect();

        sqlx::query("UPDATE transcripts SET speaker = NULL WHERE meeting_id = ?")
            .bind(meeting_id)
            .execute(&mut *transaction)
            .await?;

        for label in labels {
            sqlx::query(
                "UPDATE transcripts
                 SET speaker = ?
                 WHERE meeting_id = ? AND audio_start_time = ? AND audio_end_time = ?",
            )
            .bind(names.get(&label.speaker).unwrap_or(&label.speaker))
            .bind(meeting_id)
            .bind(label.audio_start_time)
            .bind(label.audio_end_time)
            .execute(&mut *transaction)
            .await?;
        }

        VoiceprintRepository::reconcile_after_diarization(&mut transaction, meeting_id).await?;
        transaction.commit().await
    }

    pub async fn apply_speaker_turns(
        pool: &SqlitePool,
        meeting_id: &str,
        turns: &[SpeakerTurn],
    ) -> Result<(), SqlxError> {
        let mut transaction = pool.begin_with("BEGIN IMMEDIATE").await?;
        let turns = replace_speaker_turns(&mut transaction, meeting_id, turns).await?;
        Self::assign_speakers(&mut transaction, meeting_id, &turns).await?;
        VoiceprintRepository::reconcile_after_diarization(&mut transaction, meeting_id).await?;
        transaction.commit().await
    }

    /// Before the transcript rows are replaced: move the names the user gave
    /// speakers into the stored timeline, where the new rows will find them.
    /// Rows renamed by older versions still hold names their timeline lost.
    pub(crate) async fn keep_speaker_names(
        transaction: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
        meeting_id: &str,
    ) -> Result<(), SqlxError> {
        let turns = sqlx::query_as::<_, (f64, f64, String)>(
            "SELECT start_time, end_time, COALESCE(original_speaker, speaker) FROM diarization_turns
             WHERE meeting_id = ? ORDER BY start_time, end_time",
        )
        .bind(meeting_id)
        .fetch_all(&mut **transaction)
        .await?
        .into_iter()
        .map(|(start, end, speaker)| SpeakerTurn { start, end, speaker })
        .collect::<Vec<_>>();
        if !turns.is_empty() {
            replace_speaker_turns(transaction, meeting_id, &turns).await?;
        }
        Ok(())
    }

    /// Reuse the current speaker timeline when replacing a transcript from
    /// the same recording. In particular, carry over renamed speaker labels.
    pub(crate) async fn apply_stored_speaker_turns(
        transaction: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
        meeting_id: &str,
    ) -> Result<bool, SqlxError> {
        let turns = sqlx::query_as::<_, (f64, f64, String)>(
            "SELECT start_time, end_time, speaker FROM diarization_turns WHERE meeting_id = ? ORDER BY start_time, end_time",
        )
        .bind(meeting_id)
        .fetch_all(&mut **transaction)
        .await?
        .into_iter()
        .map(|(start, end, speaker)| SpeakerTurn { start, end, speaker })
        .collect::<Vec<_>>();
        if turns.is_empty() {
            return Ok(false);
        }
        Self::assign_speakers(transaction, meeting_id, &turns).await?;
        Ok(true)
    }

    async fn assign_speakers(
        transaction: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
        meeting_id: &str,
        turns: &[SpeakerTurn],
    ) -> Result<(), SqlxError> {
        let rows = sqlx::query_as::<_, DiarizationRow>(
            "SELECT id, transcript, timestamp, audio_start_time, audio_end_time, diarization_source,
                    diarization_parent, recording_source, term_corrections FROM transcripts WHERE meeting_id = ? ORDER BY id",
        )
        .bind(meeting_id)
        .fetch_all(&mut **transaction)
        .await?;
        let mut children = std::collections::HashMap::<_, Vec<_>>::new();
        for row in &rows {
            if let Some(parent) = &row.diarization_parent {
                children.entry(parent.as_str()).or_default().push(row);
            }
        }

        for row in rows.iter().filter(|row| {
            row.diarization_parent.is_none()
                && row.recording_source.as_deref() != Some("microphone")
        }) {
            let Some(source) = row
                .diarization_source
                .as_deref()
                .and_then(|source| serde_json::from_str::<DiarizationSource>(source).ok())
                .filter(DiarizationSource::is_usable)
            else {
                let speaker = row
                    .audio_start_time
                    .zip(row.audio_end_time)
                    .and_then(|(start, end)| segment_speaker(start, end, turns));
                sqlx::query("UPDATE transcripts SET speaker = ? WHERE id = ?")
                    .bind(speaker)
                    .bind(&row.id)
                    .execute(&mut **transaction)
                    .await?;
                continue;
            };

            let siblings = children
                .get(row.id.as_str())
                .map(Vec::as_slice)
                .unwrap_or_default();
            if !source.text.bytes().eq(std::iter::once(row)
                .chain(siblings.iter().copied())
                .flat_map(|part| part.transcript.bytes()))
            {
                // Keep edited text as stored.
                continue;
            }

            let nearby: Vec<_> = turns
                .iter()
                .filter(|turn| overlap(source.start, source.end, turn) > 0.0)
                .cloned()
                .collect();
            let parts = source.split(&nearby);
            if !siblings.is_empty() {
                sqlx::query(
                    "DELETE FROM transcripts WHERE meeting_id = ? AND diarization_parent = ?",
                )
                .bind(meeting_id)
                .bind(&row.id)
                .execute(&mut **transaction)
                .await?;
            }
            for (index, (text, start, end, speaker)) in parts.into_iter().enumerate() {
                if index == 0 {
                    sqlx::query("UPDATE transcripts SET transcript = ?, audio_start_time = ?, audio_end_time = ?, duration = ?, speaker = ? WHERE id = ?")
                        .bind(text).bind(start).bind(end).bind(end - start).bind(speaker).bind(&row.id)
                        .execute(&mut **transaction)
                        .await?;
                } else {
                    sqlx::query(
                        "INSERT INTO transcripts (id, meeting_id, transcript, timestamp, audio_start_time, audio_end_time, duration, speaker, diarization_parent, recording_source, term_corrections)
                         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)"
                    )
                    .bind(format!("{}-part-{index:08}", row.id))
                    .bind(meeting_id).bind(text).bind(&row.timestamp)
                    .bind(start).bind(end).bind(end - start).bind(speaker).bind(&row.id)
                    .bind(&row.recording_source).bind(&row.term_corrections)
                    .execute(&mut **transaction)
                    .await?;
                }
            }
        }

        Ok(())
    }

    pub(crate) async fn edited_rows(
        tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
        meeting_id: &str,
    ) -> Result<Vec<(String, Option<f64>, Option<f64>, Option<String>)>, SqlxError> {
        sqlx::query_as(
            "WITH edited_group AS (
                SELECT COALESCE(parent.diarization_parent, parent.id) AS root
                FROM transcripts AS parent WHERE parent.meeting_id = ?1
                AND ((
                    parent.diarization_parent IS NULL
                    AND json_valid(parent.diarization_source)
                    AND json_extract(parent.diarization_source, '$.text') != (parent.transcript || COALESCE((
                        SELECT group_concat(child_text, '') FROM (
                            SELECT transcript AS child_text FROM transcripts
                            WHERE meeting_id = parent.meeting_id AND diarization_parent = parent.id ORDER BY id
                        )
                    ), ''))
                ))
            )
            SELECT id, audio_start_time, audio_end_time, recording_source FROM transcripts
            WHERE meeting_id = ?1 AND COALESCE(diarization_parent, id) IN (SELECT root FROM edited_group)"
        ).bind(meeting_id).fetch_all(&mut **tx).await
    }

    /// Phrases in transcript order, as the markdown exports need them.
    pub async fn get_export_lines(
        pool: &SqlitePool,
        meeting_id: &str,
    ) -> Result<Vec<(Option<f64>, String, Option<String>)>, SqlxError> {
        sqlx::query_as::<_, (Option<f64>, String, Option<String>)>(
            "SELECT audio_start_time, transcript, speaker FROM transcripts \
             WHERE meeting_id = ? ORDER BY audio_start_time ASC, id ASC",
        )
        .bind(meeting_id)
        .fetch_all(pool)
        .await
    }

    /// Meetings diarized through the live-recording path can end up with speaker
    /// turns but unlabelled transcript rows: those labels were matched on exact
    /// float timestamps supplied by the frontend, which silently matches nothing
    /// when the frontend's copy of a segment has drifted. Re-derive the missing
    /// labels from the stored turns by overlap, so the speaker timeline and the
    /// transcript agree - and so renaming a speaker reaches both.
    ///
    /// Returns the number of transcript rows labelled. Meetings that already
    /// carry any label are left alone, so this never fights a manual rename.
    pub async fn backfill_speakers_from_turns(
        pool: &SqlitePool,
        meeting_id: &str,
    ) -> Result<u64, SqlxError> {
        let labelled: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM transcripts \
             WHERE meeting_id = ? AND speaker IS NOT NULL AND TRIM(speaker) != ''",
        )
        .bind(meeting_id)
        .fetch_one(pool)
        .await?;
        if labelled > 0 {
            return Ok(0);
        }

        let turns = sqlx::query_as::<_, (f64, f64, String)>(
            "SELECT start_time, end_time, speaker FROM diarization_turns WHERE meeting_id = ?",
        )
        .bind(meeting_id)
        .fetch_all(pool)
        .await?;
        if turns.is_empty() {
            return Ok(0);
        }

        let segments = sqlx::query_as::<_, (String, Option<f64>, Option<f64>)>(
            "SELECT id, audio_start_time, audio_end_time FROM transcripts WHERE meeting_id = ?",
        )
        .bind(meeting_id)
        .fetch_all(pool)
        .await?;

        let mut conn = pool.acquire().await?;
        let mut transaction = conn.begin().await?;
        let mut updated = 0u64;
        for (id, start, end) in segments {
            let (Some(start), Some(end)) = (start, end) else {
                continue;
            };
            let speaker = turns
                .iter()
                .filter_map(|(turn_start, turn_end, speaker)| {
                    let overlap = (end.min(*turn_end) - start.max(*turn_start)).max(0.0);
                    (overlap > 0.0).then_some((overlap, speaker))
                })
                .max_by(|left, right| left.0.total_cmp(&right.0))
                .map(|(_, speaker)| speaker);
            if let Some(speaker) = speaker {
                sqlx::query("UPDATE transcripts SET speaker = ? WHERE id = ?")
                    .bind(speaker)
                    .bind(id)
                    .execute(&mut *transaction)
                    .await?;
                updated += 1;
            }
        }
        transaction.commit().await?;
        Ok(updated)
    }

    pub async fn get_speaker_turns(
        pool: &SqlitePool,
        meeting_id: &str,
    ) -> Result<Vec<SpeakerTurn>, SqlxError> {
        let rows = sqlx::query_as::<_, (f64, f64, String)>(
            "SELECT start_time, end_time, speaker FROM diarization_turns WHERE meeting_id = ? ORDER BY start_time, end_time",
        )
        .bind(meeting_id)
        .fetch_all(pool)
        .await?;
        if !rows.is_empty() {
            return Ok(rows
                .into_iter()
                .map(|(start, end, speaker)| SpeakerTurn {
                    start,
                    end,
                    speaker,
                })
                .collect());
        }

        // Meetings diarized before this migration only have labels on their
        // transcript segments. Use those intervals until diarization is rerun.
        let legacy = sqlx::query_as::<_, (f64, f64, String)>(
            "SELECT audio_start_time, audio_end_time, speaker FROM transcripts \
             WHERE meeting_id = ? AND speaker IS NOT NULL AND TRIM(speaker) != '' \
             AND audio_start_time IS NOT NULL AND audio_end_time > audio_start_time \
             ORDER BY audio_start_time, audio_end_time",
        )
        .bind(meeting_id)
        .fetch_all(pool)
        .await?;
        Ok(legacy
            .into_iter()
            .map(|(start, end, speaker)| SpeakerTurn {
                start,
                end,
                speaker,
            })
            .collect())
    }

    /// Rename a speaker, merging into an existing one when the name is taken.
    ///
    /// Diarization routinely splits one person into several speakers - a voice
    /// that changes character partway through a recording is enough - so
    /// renaming onto an existing name is how the user says "these are the same
    /// person". Returns whether such a merge happened, so the caller can say so.
    /// Merging cannot be undone short of re-running diarization; the UI asks
    /// first.
    pub async fn rename_speaker(
        pool: &SqlitePool,
        meeting_id: &str,
        old_name: &str,
        new_name: &str,
    ) -> Result<bool, String> {
        let mut transaction = pool.begin().await.map_err(|error| error.to_string())?;
        let old_count: i64 = sqlx::query_scalar(
            "SELECT (SELECT COUNT(*) FROM diarization_turns WHERE meeting_id = ? AND speaker = ?) + \
                    (SELECT COUNT(*) FROM transcripts WHERE meeting_id = ? AND speaker = ?)",
        )
        .bind(meeting_id).bind(old_name).bind(meeting_id).bind(old_name)
        .fetch_one(&mut *transaction).await.map_err(|error| error.to_string())?;
        if old_count == 0 {
            return Err("Speaker was not found in this meeting".into());
        }
        let existing_count: i64 = sqlx::query_scalar(
            "SELECT (SELECT COUNT(*) FROM diarization_turns WHERE meeting_id = ? AND speaker = ?) + \
                    (SELECT COUNT(*) FROM transcripts WHERE meeting_id = ? AND speaker = ?)",
        )
        .bind(meeting_id).bind(new_name).bind(meeting_id).bind(new_name)
        .fetch_one(&mut *transaction).await.map_err(|error| error.to_string())?;
        // Not an error: the two speakers simply become one. Both statements
        // below are plain relabels, so no constraint stands in the way.
        let merged = existing_count > 0;
        sqlx::query(
            "UPDATE diarization_turns SET speaker = ?, original_speaker = COALESCE(original_speaker, speaker) WHERE meeting_id = ? AND speaker = ?",
        )
        .bind(new_name)
        .bind(meeting_id)
        .bind(old_name)
        .execute(&mut *transaction)
        .await
        .map_err(|error| error.to_string())?;
        // A rename relabels: the name lives in the timeline, which carries it
        // over to later diarizations, so the rows stay open to re-processing.
        sqlx::query("UPDATE transcripts SET speaker = ? WHERE meeting_id = ? AND speaker = ?")
            .bind(new_name)
            .bind(meeting_id)
            .bind(old_name)
            .execute(&mut *transaction)
            .await
            .map_err(|error| error.to_string())?;
        VoiceprintRepository::follow_speaker_rename(
            &mut transaction,
            meeting_id,
            old_name,
            new_name,
        )
        .await
        .map_err(|error| error.to_string())?;
        transaction
            .commit()
            .await
            .map_err(|error| error.to_string())?;
        Ok(merged)
    }

    /// Searches every meeting's transcript lines for `query`.
    ///
    /// Matching is done in Rust: SQLite's `LOWER`/`LIKE` only fold ASCII, so
    /// a Cyrillic query would otherwise be case-sensitive.
    pub async fn search_transcripts(
        pool: &SqlitePool,
        query: &str,
    ) -> Result<Vec<TranscriptSearchResult>, SqlxError> {
        use futures_util::TryStreamExt;

        let needle = query.trim().to_lowercase();
        if needle.is_empty() {
            return Ok(Vec::new());
        }

        let mut rows = sqlx::query_as::<_, (String, String, String, String)>(
            "SELECT m.id, m.title, t.transcript, t.timestamp
             FROM meetings m
             JOIN transcripts t ON m.id = t.meeting_id",
        )
        .fetch(pool);
        let mut results = Vec::new();
        while let Some((id, title, transcript, timestamp)) = rows.try_next().await? {
            if let Some(match_context) = Self::get_match_context(&transcript, &needle) {
                results.push(TranscriptSearchResult {
                    id,
                    title,
                    match_context,
                    timestamp,
                });
            }
        }
        Ok(results)
    }

    /// Lines of one meeting containing `query`, as `(id, offset)` where
    /// `offset` is the line's position in the paginated transcript order
    /// (`audio_start_time ASC, id ASC`), so the UI can load the right page.
    pub async fn search_meeting_transcript(
        pool: &SqlitePool,
        meeting_id: &str,
        query: &str,
    ) -> Result<Vec<(String, i64)>, SqlxError> {
        let needle = query.trim().to_lowercase();
        if needle.is_empty() {
            return Ok(Vec::new());
        }
        let rows = sqlx::query_as::<_, (String, String)>(
            "SELECT id, transcript FROM transcripts
             WHERE meeting_id = ? ORDER BY audio_start_time ASC, id ASC",
        )
        .bind(meeting_id)
        .fetch_all(pool)
        .await?;
        Ok(rows
            .into_iter()
            .enumerate()
            .filter(|(_, (_, text))| text.to_lowercase().contains(&needle))
            .map(|(offset, (id, _))| (id, offset as i64))
            .collect())
    }

    /// Up to 100 characters either side of the first case-insensitive match of
    /// the lowercase `needle`, or `None` when the text does not contain it.
    /// Works on characters, never bytes, so it cannot split a Cyrillic letter.
    fn get_match_context(transcript: &str, needle: &str) -> Option<String> {
        const AROUND: usize = 100;
        let chars: Vec<char> = transcript.chars().collect();
        let lower: Vec<char> = chars
            .iter()
            .map(|c| c.to_lowercase().next().unwrap_or(*c))
            .collect();
        let needle: Vec<char> = needle.chars().collect();
        let start = lower
            .windows(needle.len().max(1))
            .position(|window| window == needle.as_slice())?;
        let from = start.saturating_sub(AROUND);
        let to = (start + needle.len() + AROUND).min(chars.len());
        let mut context = String::new();
        if from > 0 {
            context.push_str("...");
        }
        context.extend(&chars[from..to]);
        if to < chars.len() {
            context.push_str("...");
        }
        Some(context)
    }
}

/// A transcript row as playback shows it: id, text and speaker.
pub type PlaybackRow = (String, String, Option<String>);

/// How replacing a meeting's transcript ended.
#[derive(Debug)]
pub enum Replaced {
    Saved {
        /// The rows now in the meeting.
        count: usize,
        /// The new segments that were saved.
        segments: Vec<TranscriptSegment>,
        /// Kept edits or the stored speaker timeline changed the rows, so
        /// they differ from `segments` and have to be read back.
        read_back: bool,
    },
    /// The transcript changed since the snapshot was taken; nothing saved.
    Changed,
    /// A row edited by hand has no timing to keep it by; nothing saved.
    UntimedEdit,
}

impl TranscriptsRepository {
    /// Start and end of every timed row of the meeting.
    pub async fn timed_rows(pool: &SqlitePool, meeting_id: &str) -> Result<Vec<(f64, f64)>, SqlxError> {
        sqlx::query_as(
            "SELECT audio_start_time, audio_end_time FROM transcripts
             WHERE meeting_id = ? AND audio_start_time IS NOT NULL AND audio_end_time IS NOT NULL",
        )
        .bind(meeting_id)
        .fetch_all(pool)
        .await
    }

    /// Whether the meeting was transcribed from separate microphone and system tracks.
    pub async fn has_source_tracks(pool: &SqlitePool, meeting_id: &str) -> Result<bool, SqlxError> {
        sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM transcripts WHERE meeting_id = ? AND recording_source IN ('microphone', 'system'))",
        )
        .bind(meeting_id)
        .fetch_one(pool)
        .await
    }

    /// Add rows to the meeting's transcript, all or none, keeping the segments' ids.
    pub async fn insert_segments(
        pool: &SqlitePool,
        meeting_id: &str,
        segments: &[TranscriptSegment],
    ) -> Result<(), SqlxError> {
        let mut transaction = pool.begin().await?;
        for segment in segments {
            Self::insert_segment(&mut transaction, meeting_id, &segment.id, segment).await?;
        }
        transaction.commit().await
    }

    /// A new meeting with its transcript, keeping the segments' ids; returns its id.
    pub async fn import_meeting(
        pool: &SqlitePool,
        title: &str,
        segments: &[TranscriptSegment],
        folder_path: &str,
    ) -> Result<String, SqlxError> {
        let meeting_id = format!("meeting-{}", Uuid::new_v4());
        let now = Utc::now();
        let mut transaction = pool.begin().await?;
        sqlx::query(
            "INSERT INTO meetings (id, title, created_at, updated_at, folder_path)
             VALUES (?, ?, ?, ?, ?)",
        )
        .bind(&meeting_id)
        .bind(title)
        .bind(now)
        .bind(now)
        .bind(folder_path)
        .execute(&mut *transaction)
        .await?;
        for segment in segments {
            Self::insert_segment(&mut transaction, &meeting_id, &segment.id, segment).await?;
        }
        transaction.commit().await?;
        Ok(meeting_id)
    }

    /// The meeting's rows as playback shows them, to tell later whether they changed.
    pub async fn playback_snapshot(pool: &SqlitePool, meeting_id: &str) -> Result<Vec<PlaybackRow>, SqlxError> {
        Self::playback_rows(pool, meeting_id).await
    }

    async fn playback_rows<'e, E: sqlx::SqliteExecutor<'e>>(
        executor: E,
        meeting_id: &str,
    ) -> Result<Vec<PlaybackRow>, SqlxError> {
        sqlx::query_as("SELECT id, transcript, speaker FROM transcripts WHERE meeting_id = ? ORDER BY id")
            .bind(meeting_id)
            .fetch_all(executor)
            .await
    }

    /// Replace the meeting's transcript with a new transcription, in one
    /// transaction. With a `snapshot` the rows edited by hand stay, and new
    /// segments overlapping them on the same track are dropped; the
    /// transcript must still match the snapshot. Speaker names and the stored
    /// speaker timeline carry over.
    pub async fn replace_transcript(
        pool: &SqlitePool,
        meeting_id: &str,
        snapshot: Option<Vec<PlaybackRow>>,
        mut segments: Vec<TranscriptSegment>,
    ) -> Result<Replaced, SqlxError> {
        let mut tx = pool.begin().await?;

        let edited = if let Some(before) = snapshot {
            if before != Self::playback_rows(&mut *tx, meeting_id).await? {
                return Ok(Replaced::Changed);
            }
            Self::edited_rows(&mut tx, meeting_id).await?
        } else {
            Vec::new()
        };
        if edited.iter().any(|(_, start, end, _)| start.is_none() || end.is_none()) {
            return Ok(Replaced::UntimedEdit);
        }

        segments.retain(|segment| {
            let Some((start, end)) = segment.audio_start_time.zip(segment.audio_end_time) else {
                return true;
            };
            let source = segment.recording_source.map(|source| source.as_str());
            !edited.iter().any(|(_, a, b, old_source)| {
                let old_source = old_source.as_deref();
                let same_track = source == old_source
                    || [source, old_source]
                        .iter()
                        .any(|stream| stream.is_none() || *stream == Some("mix"));
                same_track && a.zip(*b).is_some_and(|(a, b)| start < b && a < end)
            })
        });
        Self::keep_speaker_names(&mut tx, meeting_id).await?;
        let retained = serde_json::to_string(&edited.iter().map(|(id, ..)| id).collect::<Vec<_>>())
            .map_err(|error| SqlxError::Encode(error.into()))?;
        sqlx::query("DELETE FROM transcripts WHERE meeting_id = ? AND id NOT IN (SELECT value FROM json_each(?))")
            .bind(meeting_id)
            .bind(retained)
            .execute(&mut *tx)
            .await?;

        for segment in &segments {
            Self::insert_segment(&mut tx, meeting_id, &segment.id, segment).await?;
        }

        let reused_turns = Self::apply_stored_speaker_turns(&mut tx, meeting_id).await?;
        let read_back = reused_turns || !edited.is_empty();
        let count = if read_back {
            sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM transcripts WHERE meeting_id = ?")
                .bind(meeting_id)
                .fetch_one(&mut *tx)
                .await? as usize
        } else {
            segments.len()
        };
        tx.commit().await?;
        Ok(Replaced::Saved { count, segments, read_back })
    }
}

#[cfg(test)]
mod word_timing_tests {
    use super::*;
    use crate::repositories::meeting::MeetingsRepository;

    #[test]
    fn word_timing_ties_keep_context_and_points_use_half_open_turns() {
        let source = DiarizationSource {
            text: "Раз два три".to_owned(),
            start: 0.0,
            end: 3.0,
            words: [(0, 0.1, 0.5), (7, 0.8, 1.2), (14, 1.5, 1.5)]
                .into_iter()
                .map(|(byte_start, start, end)| WordTiming {
                    byte_start,
                    start,
                    end,
                })
                .collect(),
        };
        let turns = [
            SpeakerTurn {
                start: 0.0,
                end: 1.5,
                speaker: "А".into(),
            },
            SpeakerTurn {
                start: 0.8,
                end: 2.0,
                speaker: "Б".into(),
            },
        ];
        let parts = source.split(&turns);
        assert_eq!(
            parts,
            [
                ("Раз два ", 0.0, 1.2, Some("А")),
                ("три", 1.5, 3.0, Some("Б"))
            ]
        );
    }

    #[test]
    fn word_timing_ties_go_to_nested_interjection() {
        let source = DiarizationSource {
            text: "Значит да делаем".to_owned(),
            start: 0.0,
            end: 6.0,
            words: [(0, 0.5, 1.0), (13, 3.0, 3.3), (18, 4.5, 5.0)]
                .into_iter()
                .map(|(byte_start, start, end)| WordTiming {
                    byte_start,
                    start,
                    end,
                })
                .collect(),
        };
        let turns = [
            SpeakerTurn {
                start: 0.0,
                end: 6.0,
                speaker: "А".into(),
            },
            SpeakerTurn {
                start: 2.9,
                end: 3.5,
                speaker: "Б".into(),
            },
        ];
        let speakers: Vec<_> = source.split(&turns).into_iter().map(|part| part.3).collect();
        assert_eq!(speakers, [Some("А"), Some("Б"), Some("А")]);
    }

    #[tokio::test]
    async fn word_timing_splits_screen_rows_and_preserves_manual_edits() {
        let pool = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::MIGRATOR.run(&pool).await.unwrap();
        let turn = |start, end, speaker: &str| SpeakerTurn {
            start,
            end,
            speaker: speaker.into(),
        };
        let text = "Начинаем? «Да». Тогда отправлю документы.";
        let words = ["Начинаем", "«Да»", "Тогда", "отправлю", "документы"]
            .into_iter()
            .zip([
                (12.1, 12.8),
                (13.0, 13.22),
                (13.4, 13.6),
                (13.7, 14.1),
                (14.2, 14.8),
            ])
            .map(|(word, (start, end))| WordTiming {
                byte_start: text.find(word).unwrap(),
                start,
                end,
            })
            .collect();
        let segment = |text: &str, start, end, words| TranscriptSegment {
            id: String::new(),
            text: text.into(),
            timestamp: "00:00:00".into(),
            audio_start_time: Some(start),
            audio_end_time: Some(end),
            duration: Some(end - start),
            speaker: None,
            words,
            recording_source: None,
            term_corrections: Vec::new(),
        };
        let meeting = TranscriptsRepository::save_transcript(
            &pool,
            "word timing",
            &[
                segment(text, 12.0, 15.0, words),
                segment("Старая строка", 20.0, 23.0, vec![]),
            ],
            None,
        )
        .await
        .unwrap();
        let turns = [
            turn(12.0, 13.0, "А"),
            turn(13.0, 13.25, "Б"),
            turn(13.25, 15.0, "А"),
            turn(20.0, 22.0, "А"),
            turn(22.0, 23.0, "Б"),
        ];
        let read = || async {
            MeetingsRepository::get_meeting_transcripts_paginated(&pool, &meeting, 10, 0)
                .await
                .unwrap()
                .0
                .into_iter()
                .map(|row| (row.id, row.transcript, row.speaker.unwrap()))
                .collect::<Vec<_>>()
        };
        TranscriptsRepository::apply_speaker_turns(&pool, &meeting, &turns)
            .await
            .unwrap();
        let first = read().await;
        assert_eq!(
            first
                .iter()
                .map(|(_, text, speaker)| (text.trim(), speaker.as_str()))
                .collect::<Vec<_>>(),
            [
                ("Начинаем?", "А"),
                ("«Да».", "Б"),
                ("Тогда отправлю документы.", "А"),
                ("Старая строка", "А")
            ]
        );
        assert_eq!(
            first
                .iter()
                .take(3)
                .map(|(_, text, _)| text.as_str())
                .collect::<String>(),
            text
        );
        for _ in 0..2 {
            TranscriptsRepository::apply_speaker_turns(&pool, &meeting, &turns)
                .await
                .unwrap();
            assert_eq!(read().await, first);
        }
        {
            let mut tx = pool.begin().await.unwrap();
            assert!(TranscriptsRepository::edited_rows(&mut tx, &meeting)
                .await
                .unwrap()
                .is_empty());
        }

        TranscriptsRepository::apply_speaker_turns(&pool, &meeting, &[turn(12.0, 23.0, "А")])
            .await
            .unwrap();
        assert_eq!(read().await.len(), 2);
        TranscriptsRepository::apply_speaker_turns(&pool, &meeting, &turns)
            .await
            .unwrap();
        assert_eq!(read().await, first);
        TranscriptsRepository::rename_speaker(&pool, &meeting, "Б", "Борис")
            .await
            .unwrap();
        sqlx::query("UPDATE transcripts SET transcript = ? WHERE id = ?")
            .bind("Исправленный вопрос? ")
            .bind(&first[0].0)
            .execute(&pool)
            .await
            .unwrap();
        TranscriptsRepository::apply_speaker_turns(&pool, &meeting, &turns)
            .await
            .unwrap();
        let edited = read().await;
        assert_eq!(edited[0].1, "Исправленный вопрос? ");
        assert_eq!(edited[1].2, "Борис");
        {
            let mut tx = pool.begin().await.unwrap();
            let protected = TranscriptsRepository::edited_rows(&mut tx, &meeting)
                .await
                .unwrap();
            assert_eq!(protected.len(), 3);
            assert!(protected.iter().any(|entry| entry.0 == edited[0].0));
        }
        assert_eq!(
            TranscriptsRepository::get_speaker_turns(&pool, &meeting)
                .await
                .unwrap()[1]
                .speaker,
            "Борис"
        );
    }

    /// Rows renamed by older versions were frozen (`speaker_edited`) and their
    /// timeline lost the names; a new timeline takes the names by overlap and
    /// splits those rows again.
    #[tokio::test]
    async fn renamed_rows_lend_names_to_a_new_timeline_and_split_again() {
        let pool = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::MIGRATOR.run(&pool).await.unwrap();
        let turn = |start, end, speaker: &str| SpeakerTurn { start, end, speaker: speaker.into() };
        let text = "Раз два. Да. Три четыре.";
        let words = [("Раз", 0.5, 1.5), ("Да", 4.2, 4.6), ("Три", 6.0, 7.0)]
            .into_iter()
            .map(|(word, start, end)| WordTiming { byte_start: text.find(word).unwrap(), start, end })
            .collect();
        let segment = |text: &str, start: f64, end: f64, words| TranscriptSegment {
            id: String::new(),
            text: text.into(),
            timestamp: "00:00:00".into(),
            audio_start_time: Some(start),
            audio_end_time: Some(end),
            duration: Some(end - start),
            speaker: None,
            words,
            recording_source: None,
            term_corrections: Vec::new(),
        };
        let meeting = TranscriptsRepository::save_transcript(
            &pool,
            "legacy rename",
            &[segment(text, 0.0, 10.0, words), segment("Ответ.", 10.0, 20.0, vec![])],
            None,
        )
        .await
        .unwrap();
        // As an older version left it: names only in frozen rows.
        for (start, name) in [(0.0, "Максим"), (10.0, "Андрей")] {
            sqlx::query("UPDATE transcripts SET speaker = ?, speaker_edited = 1 WHERE meeting_id = ? AND audio_start_time = ?")
                .bind(name)
                .bind(&meeting)
                .bind(start)
                .execute(&pool)
                .await
                .unwrap();
        }

        let turns = [
            turn(0.0, 4.0, "Speaker 1"),
            turn(4.0, 5.0, "Speaker 2"),
            turn(5.0, 10.0, "Speaker 1"),
            turn(10.0, 20.0, "Speaker 2"),
        ];
        TranscriptsRepository::apply_speaker_turns(&pool, &meeting, &turns).await.unwrap();

        let rows = MeetingsRepository::get_meeting_transcripts_paginated(&pool, &meeting, 10, 0)
            .await
            .unwrap()
            .0
            .into_iter()
            .map(|row| (row.transcript.trim().to_owned(), row.speaker.unwrap()))
            .collect::<Vec<_>>();
        let expected = [("Раз два.", "Максим"), ("Да.", "Андрей"), ("Три четыре.", "Максим"), ("Ответ.", "Андрей")];
        assert_eq!(
            rows.iter().map(|(text, speaker)| (text.as_str(), speaker.as_str())).collect::<Vec<_>>(),
            expected
        );
        let flagged: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM transcripts WHERE meeting_id = ? AND speaker_edited = 1")
            .bind(&meeting)
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(flagged, 0, "the names moved into the timeline");

        // A later diarization with other intervals keeps the names.
        let shifted = [turn(0.0, 4.1, "Speaker 2"), turn(4.1, 5.0, "Speaker 1"), turn(5.0, 10.0, "Speaker 2"), turn(10.0, 20.0, "Speaker 1")];
        TranscriptsRepository::apply_speaker_turns(&pool, &meeting, &shifted).await.unwrap();
        let speakers = TranscriptsRepository::get_speaker_turns(&pool, &meeting)
            .await
            .unwrap()
            .into_iter()
            .map(|turn| turn.speaker)
            .collect::<Vec<_>>();
        assert_eq!(speakers, ["Максим", "Андрей", "Максим", "Андрей"]);
    }
}

#[cfg(test)]
mod token_start_tests {
    use super::*;

    #[test]
    fn tokens_take_the_start_of_their_first_timed_word() {
        // "Видно, да? " was the utterance's first row; this one follows it.
        let utterance = "Видно, да? — Угу, да, вижу. ";
        let row = "— Угу, да, вижу. ";
        let offset = utterance.find(row).unwrap();
        let mut from = 0;
        let words: Vec<WordTiming> = [("Видно", 0.0), ("да?", 0.5), ("Угу", 1.4), ("да", 1.8), ("вижу", 2.6)]
            .into_iter()
            .map(|(word, start)| {
                let byte_start = from + utterance[from..].find(word).unwrap();
                from = byte_start + word.len();
                WordTiming { byte_start, start, end: start + 0.3 }
            })
            .collect();
        assert_eq!(token_starts(row, offset, &words), [Some(1.4), Some(1.8), Some(2.6)]);
        // A word the timings do not cover stays unknown.
        assert_eq!(token_starts("вижу ещё", offset + row.find("вижу").unwrap(), &words), [Some(2.6), None]);
    }
}

#[cfg(test)]
mod search_tests {
    use super::TranscriptsRepository;

    #[test]
    fn match_context_is_case_insensitive_for_cyrillic_and_char_safe() {
        let text = format!("{}Привет, мир{}", "я".repeat(150), "ю".repeat(150));
        let context = TranscriptsRepository::get_match_context(&text, "привет").unwrap();
        assert!(context.starts_with("...") && context.ends_with("..."));
        assert!(context.contains("Привет, мир"));
        assert_eq!(
            TranscriptsRepository::get_match_context("Hello", "bye"),
            None
        );
    }

    #[tokio::test]
    async fn meeting_search_returns_page_offsets_in_transcript_order() {
        let pool = sqlx::SqlitePool::connect("sqlite::memory:").await.unwrap();
        sqlx::query("CREATE TABLE transcripts (id TEXT, meeting_id TEXT, transcript TEXT, audio_start_time REAL)")
            .execute(&pool).await.unwrap();
        sqlx::query(
            "INSERT INTO transcripts VALUES
            ('c', 'm', 'Третий: ПРИВЕТ', 30.0), ('a', 'm', 'первый', 10.0),
            ('b', 'm', 'Второй привет', 20.0), ('x', 'other', 'привет', 5.0)",
        )
        .execute(&pool)
        .await
        .unwrap();
        let found = TranscriptsRepository::search_meeting_transcript(&pool, "m", "Привет")
            .await
            .unwrap();
        assert_eq!(found, vec![("b".to_string(), 1), ("c".to_string(), 2)]);
    }
}

#[cfg(test)]
mod replace_tests {
    use super::{Replaced, TranscriptsRepository};
    use crate::types::TranscriptSegment;
    use sqlx::SqlitePool;

    fn segment(id: &str, text: &str, start: f64) -> TranscriptSegment {
        TranscriptSegment {
            id: id.into(),
            text: text.into(),
            timestamp: "00:00:00".into(),
            audio_start_time: Some(start),
            audio_end_time: Some(start + 1.0),
            duration: Some(1.0),
            speaker: None,
            words: Vec::new(),
            recording_source: None,
            term_corrections: Vec::new(),
        }
    }

    #[tokio::test]
    async fn a_new_transcription_replaces_the_rows_unless_they_changed_meanwhile() {
        let pool = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::MIGRATOR.run(&pool).await.unwrap();
        let meeting = TranscriptsRepository::import_meeting(&pool, "m", &[segment("a", "old", 0.0)], "folder")
            .await
            .unwrap();

        let snapshot = TranscriptsRepository::playback_snapshot(&pool, &meeting).await.unwrap();
        let Replaced::Saved { count, segments, read_back } = TranscriptsRepository::replace_transcript(
            &pool,
            &meeting,
            Some(snapshot),
            vec![segment("b", "new", 0.0), segment("c", "more", 2.0)],
        )
        .await
        .unwrap() else {
            panic!("not saved");
        };
        assert_eq!((count, segments.len(), read_back), (2, 2, false));
        let rows = TranscriptsRepository::playback_snapshot(&pool, &meeting).await.unwrap();
        assert_eq!(rows.iter().map(|row| row.0.as_str()).collect::<Vec<_>>(), ["b", "c"]);

        // Someone edited the transcript after the snapshot: nothing is replaced.
        let stale = rows.clone();
        sqlx::query("UPDATE transcripts SET transcript = 'edited' WHERE id = 'b'")
            .execute(&pool)
            .await
            .unwrap();
        assert!(matches!(
            TranscriptsRepository::replace_transcript(&pool, &meeting, Some(stale), vec![segment("d", "x", 0.0)])
                .await
                .unwrap(),
            Replaced::Changed
        ));
        assert_eq!(TranscriptsRepository::playback_snapshot(&pool, &meeting).await.unwrap().len(), 2);

        assert!(!TranscriptsRepository::has_source_tracks(&pool, &meeting).await.unwrap());
        assert_eq!(
            TranscriptsRepository::timed_rows(&pool, &meeting).await.unwrap(),
            [(0.0, 1.0), (2.0, 3.0)]
        );
    }
}
