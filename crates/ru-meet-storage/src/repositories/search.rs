use std::collections::HashMap;

use sqlx::SqlitePool;

use crate::search::{summary_lines, Query, SummaryLine, Vocabulary, Words};
use crate::types::{FoundLine, FoundMeeting, FoundSummaryLine, LibrarySearch, TranscriptSearch};

pub struct SearchRepository;

type LineRow = (String, String, String, Option<String>, Option<f64>);

struct Meeting {
    id: String,
    title: String,
    summary: Vec<SummaryLine>,
    lines: Vec<LineRow>,
}

struct Parts<T> {
    title: T,
    summary: Vec<T>,
    lines: Vec<T>,
}

impl Parts<Words> {
    fn read(meeting: &Meeting, vocabulary: &mut Vocabulary) -> Self {
        Self {
            title: vocabulary.add(&meeting.title),
            summary: meeting.summary.iter().map(|line| vocabulary.add(&line.text)).collect(),
            lines: meeting.lines.iter().map(|(_, _, text, _, _)| vocabulary.add(text)).collect(),
        }
    }

    fn masks(&self, query: &Query) -> Parts<u32> {
        Parts {
            title: query.mask(&self.title),
            summary: self.summary.iter().map(|words| query.mask(words)).collect(),
            lines: self.lines.iter().map(|words| query.mask(words)).collect(),
        }
    }
}

impl Parts<u32> {
    fn all(&self) -> impl Iterator<Item = u32> + '_ {
        std::iter::once(self.title).chain(self.summary.iter().copied()).chain(self.lines.iter().copied())
    }
}

impl SearchRepository {
    pub async fn library(pool: &SqlitePool, text: &str) -> Result<LibrarySearch, sqlx::Error> {
        let nothing = LibrarySearch { words: Vec::new(), corrected: None, scattered: false, meetings: Vec::new() };
        if text.trim().is_empty() {
            return Ok(nothing);
        }
        let meetings = Self::meetings(pool).await?;
        let mut vocabulary = Vocabulary::default();
        let parts: Vec<Parts<Words>> = meetings.iter().map(|meeting| Parts::read(meeting, &mut vocabulary)).collect();
        let Some(query) = Query::resolve(text, &vocabulary) else {
            return Ok(nothing);
        };
        let masks: Vec<Parts<u32>> = parts.iter().map(|parts| parts.masks(&query)).collect();
        let scattered = !masks.iter().any(|masks| masks.all().any(|mask| query.is_whole(mask)));
        let mut speakers = Self::speakers(pool).await?;
        let mut found = Vec::new();
        for (meeting, masks) in meetings.into_iter().zip(masks) {
            if scattered && !query.is_whole(masks.all().fold(0, |all, mask| all | mask)) {
                continue;
            }
            let hit = |mask: u32| if scattered { mask != 0 } else { query.is_whole(mask) };
            let in_title = hit(masks.title);
            let lines: Vec<FoundLine> = meeting
                .lines
                .into_iter()
                .zip(&masks.lines)
                .filter(|(_, mask)| hit(**mask))
                .map(|((_, id, text, speaker, start), _)| FoundLine { id, text, speaker, start })
                .collect();
            let summary: Vec<FoundSummaryLine> = meeting
                .summary
                .into_iter()
                .zip(&masks.summary)
                .filter(|(_, mask)| hit(**mask))
                .map(|(line, _)| FoundSummaryLine { section: line.section, text: line.text })
                .collect();
            if in_title || !lines.is_empty() || !summary.is_empty() {
                let speakers = speakers.remove(&meeting.id).unwrap_or_default();
                found.push(FoundMeeting { id: meeting.id, in_title, speakers, lines, summary });
            }
        }
        Ok(LibrarySearch {
            scattered: scattered && !found.is_empty(),
            corrected: query.corrected,
            words: query.words,
            meetings: found,
        })
    }

    pub async fn meeting_transcript(
        pool: &SqlitePool,
        meeting_id: &str,
        text: &str,
    ) -> Result<TranscriptSearch, sqlx::Error> {
        if text.trim().is_empty() {
            return Ok(TranscriptSearch::default());
        }
        let rows: Vec<(String, String)> = sqlx::query_as(
            "SELECT id, transcript FROM transcripts
             WHERE meeting_id = ? ORDER BY audio_start_time ASC, id ASC",
        )
        .bind(meeting_id)
        .fetch_all(pool)
        .await?;
        let mut vocabulary = Vocabulary::default();
        let words: Vec<Words> = rows.iter().map(|(_, line)| vocabulary.add(line)).collect();
        let Some(query) = Query::resolve(text, &vocabulary) else {
            return Ok(TranscriptSearch::default());
        };
        let masks: Vec<u32> = words.iter().map(|words| query.mask(words)).collect();
        let scattered = !masks.iter().any(|mask| query.is_whole(*mask));
        let lines = rows
            .into_iter()
            .zip(masks)
            .enumerate()
            .filter(|(_, (_, mask))| if scattered { *mask != 0 } else { query.is_whole(*mask) })
            .map(|(offset, ((id, _), _))| (id, offset as i64))
            .collect();
        Ok(TranscriptSearch { words: query.words, lines })
    }

    async fn meetings(pool: &SqlitePool) -> Result<Vec<Meeting>, sqlx::Error> {
        let rows: Vec<(String, String, Option<String>)> = sqlx::query_as(
            "SELECT m.id, m.title,
                    CASE WHEN json_valid(s.result) THEN json_extract(s.result, '$.markdown') END
             FROM meetings m LEFT JOIN summary_processes s ON s.meeting_id = m.id
             ORDER BY m.created_at DESC",
        )
        .fetch_all(pool)
        .await?;
        let mut meetings: Vec<Meeting> = rows
            .into_iter()
            .map(|(id, title, markdown)| Meeting {
                id,
                title,
                summary: markdown.as_deref().map(summary_lines).unwrap_or_default(),
                lines: Vec::new(),
            })
            .collect();
        let positions: HashMap<String, usize> =
            meetings.iter().enumerate().map(|(index, meeting)| (meeting.id.clone(), index)).collect();
        let lines: Vec<LineRow> = sqlx::query_as(
            "SELECT meeting_id, id, transcript, speaker, audio_start_time FROM transcripts
             ORDER BY audio_start_time ASC, id ASC",
        )
        .fetch_all(pool)
        .await?;
        for line in lines {
            if let Some(index) = positions.get(&line.0) {
                meetings[*index].lines.push(line);
            }
        }
        Ok(meetings)
    }

    async fn speakers(pool: &SqlitePool) -> Result<HashMap<String, Vec<String>>, sqlx::Error> {
        let rows: Vec<(String, String)> = sqlx::query_as(
            "SELECT meeting_id, speaker FROM diarization_turns
             WHERE TRIM(speaker) <> '' GROUP BY meeting_id, speaker ORDER BY MIN(start_time)",
        )
        .fetch_all(pool)
        .await?;
        let mut speakers: HashMap<String, Vec<String>> = HashMap::new();
        for (meeting, speaker) in rows {
            speakers.entry(meeting).or_default().push(speaker);
        }
        Ok(speakers)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::memory_pool;

    async fn library() -> SqlitePool {
        let pool = memory_pool().await;
        for statement in [
            "INSERT INTO meetings (id, title, created_at, updated_at) VALUES
             ('old', 'Смета', '2026-01-01', '2026-01-01'), ('new', 'Планёрка', '2026-02-01', '2026-02-01')",
            "INSERT INTO transcripts (id, meeting_id, transcript, timestamp, speaker, audio_start_time) VALUES
             ('c', 'old', 'Третий: ПРИВЕТ бюджету', '', 'B', 30.0), ('a', 'old', 'первый', '', 'A', 10.0),
             ('b', 'old', 'Аудит отложили', '', 'A', 20.0), ('x', 'new', 'Про бюджет позже', '', NULL, 5.0)",
            "INSERT INTO diarization_turns (meeting_id, start_time, end_time, speaker) VALUES
             ('old', 28, 40, 'B'), ('old', 1, 25, 'A')",
            r#"INSERT INTO summary_processes (meeting_id, status, created_at, updated_at, result) VALUES
             ('old', 'completed', '', '', '{"markdown":"**Задачи**\n\n- Пересчитать бюджет"}')"#,
        ] {
            sqlx::query(statement).execute(&pool).await.unwrap();
        }
        pool
    }

    #[tokio::test]
    async fn finds_transcripts_titles_and_summaries_newest_first() {
        let pool = library().await;
        let found = SearchRepository::library(&pool, "бюджеты").await.unwrap();
        assert_eq!(found.words, ["бюджет", "бюджету"]);
        assert!(!found.scattered);
        assert_eq!(found.meetings.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["new", "old"]);
        let old = &found.meetings[1];
        assert_eq!(old.speakers, ["A", "B"]);
        assert_eq!((old.lines[0].id.as_str(), old.lines[0].start), ("c", Some(30.0)));
        assert_eq!((old.summary[0].section.as_str(), old.summary[0].text.as_str()), ("Задачи", "Пересчитать бюджет"));

        let title = SearchRepository::library(&pool, "смету").await.unwrap();
        assert!(title.meetings[0].in_title && title.meetings[0].lines.is_empty());
        assert!(SearchRepository::library(&pool, "космос").await.unwrap().meetings.is_empty());
    }

    #[tokio::test]
    async fn words_from_different_phrases_are_found_when_no_phrase_has_them_all() {
        let pool = library().await;
        let found = SearchRepository::library(&pool, "бюджет аудит").await.unwrap();
        assert!(found.scattered);
        assert_eq!(found.meetings.len(), 1);
        assert_eq!(found.meetings[0].lines.iter().map(|line| line.id.as_str()).collect::<Vec<_>>(), ["b", "c"]);
    }

    #[tokio::test]
    async fn meeting_search_returns_page_offsets_in_transcript_order() {
        let pool = library().await;
        let found = SearchRepository::meeting_transcript(&pool, "old", "бюджет").await.unwrap();
        assert_eq!(found.lines, [("c".to_string(), 2)]);
        assert_eq!(found.words, ["бюджету"]);
    }

    #[tokio::test]
    #[ignore = "reads the database named by RU_MEET_DB"]
    async fn search_speed_on_a_real_library() {
        let pool = crate::testing::read_only_pool(&std::env::var("RU_MEET_DB").unwrap()).await;
        for text in ["договор", "база данных", "ошибка", "задача", "да", "бюжет", "бюджет сервер", "прило", "проверить"] {
            let started = std::time::Instant::now();
            let found = SearchRepository::library(&pool, text).await.unwrap();
            println!(
                "{text}: {} meetings, {} lines, {} summary, {} forms, corrected {:?}, scattered {}, {:?}",
                found.meetings.len(),
                found.meetings.iter().map(|m| m.lines.len()).sum::<usize>(),
                found.meetings.iter().map(|m| m.summary.len()).sum::<usize>(),
                found.words.len(),
                found.corrected,
                found.scattered,
                started.elapsed()
            );
        }
    }
}
