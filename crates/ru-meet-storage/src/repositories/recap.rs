//! Recaps: projects of their own (`recap-…`) and recaps of a meeting's
//! summary (keyed by the meeting id), their source lists and voiceovers.
//!
//! A source list is stored as JSON in the format of `records::RecapSourceRecord`.

use crate::models::DateTimeUtc;
use crate::records::{decode, decode_recap_sources, encode, encode_recap_sources};
use sqlx::{Error as SqlxError, SqliteExecutor, SqlitePool};

/// Ids of recaps that are projects of their own, not a meeting's.
pub const PROJECT_PREFIX: &str = "recap-";
const VOICEOVER_PREFIX: &str = "voiceover-";

/// Whether the meeting `m` (joined with its `meeting_recap_titles` row `r`)
/// has a recap: sources, voiceovers or a title of its own.
const MEETING_RECAP_LINKED: &str = "(
    EXISTS (SELECT 1 FROM recap_sources WHERE meeting_id = m.id)
    OR EXISTS (SELECT 1 FROM recap_voiceovers WHERE meeting_id = m.id)
    OR r.meeting_id IS NOT NULL
)";

pub fn is_project(id: &str) -> bool {
    id.starts_with(PROJECT_PREFIX)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceKind {
    Document,
    Text,
    Transcript,
    MediaFile,
    VideoLink,
}

/// What a recap is written from: a text, a document, a meeting transcript or
/// the transcript of a media file.
#[derive(Debug, Clone, PartialEq)]
pub struct RecapSource {
    pub id: String,
    pub kind: SourceKind,
    pub text: String,
    pub title: Option<String>,
    /// The audio or video whose transcript the text will be, while a task
    /// transcribes it; cleared once the text is in.
    pub media_path: Option<String>,
    /// The web link a task still has to fetch: its text, or the media to
    /// transcribe; cleared once fetched.
    pub link: Option<String>,
    /// When a fetched recording was made, as RFC 3339 in UTC: link sources follow it.
    pub recorded_at: Option<String>,
    /// Why the transcription failed; it can be retried from the tasks.
    pub error: Option<String>,
}

impl RecapSource {
    pub fn new(kind: SourceKind, title: Option<String>, text: String) -> Self {
        Self { id: uuid::Uuid::new_v4().to_string(), kind, text, title, media_path: None, link: None, recorded_at: None, error: None }
    }

    /// Audio or video whose transcript is still to come: a recap cannot be written yet.
    pub fn awaits_transcript(&self) -> bool {
        self.media_path.is_some() || self.link.is_some()
    }
}

/// A text to read aloud, written from some of the recap's sources: one or
/// several. A recap keeps any number of them.
#[derive(Debug, Clone)]
pub struct RecapVoiceover {
    pub id: String,
    pub title: String,
    pub text: String,
    /// The sources it was written from. A source removed since stays here
    /// and is not shown.
    pub source_ids: Vec<String>,
    pub created_at: DateTimeUtc,
}

#[derive(Debug, Clone)]
pub struct RecapProject {
    pub id: String,
    pub title: String,
    pub created_at: DateTimeUtc,
}

/// A meeting as a recap: its recap title (or its own) and whether it has one.
#[derive(Debug, Clone)]
pub struct MeetingRecap {
    pub meeting_id: String,
    pub title: String,
    pub created_at: DateTimeUtc,
    pub folder_path: Option<String>,
    pub linked: bool,
}

pub struct RecapRepository;

impl RecapRepository {
    pub async fn list_voiceovers(
        pool: &SqlitePool,
        recap_id: &str,
    ) -> Result<Vec<RecapVoiceover>, SqlxError> {
        let rows = sqlx::query_as::<_, (String, String, String, String, DateTimeUtc)>(
            "SELECT id, title, text, source_ids_json, created_at FROM recap_voiceovers
             WHERE project_id = ?1 OR meeting_id = ?1 ORDER BY created_at, rowid",
        )
        .bind(recap_id)
        .fetch_all(pool)
        .await?;
        rows.into_iter()
            .map(|(id, title, text, source_ids, created_at)| {
                Ok(RecapVoiceover {
                    id,
                    title,
                    text,
                    source_ids: decode(&source_ids)?,
                    created_at,
                })
            })
            .collect()
    }

    /// The text of a meeting recap's first voiceover.
    pub async fn first_voiceover_text(
        pool: &SqlitePool,
        meeting_id: &str,
    ) -> Result<Option<String>, SqlxError> {
        sqlx::query_scalar(
            "SELECT text FROM recap_voiceovers WHERE meeting_id = ? ORDER BY created_at, rowid LIMIT 1",
        )
        .bind(meeting_id)
        .fetch_optional(pool)
        .await
    }

    async fn insert_voiceover<'e, E: SqliteExecutor<'e>>(
        executor: E,
        recap_id: &str,
        title: String,
        text: String,
        source_ids: Vec<String>,
    ) -> Result<RecapVoiceover, SqlxError> {
        let voiceover = RecapVoiceover {
            id: format!("{VOICEOVER_PREFIX}{}", uuid::Uuid::new_v4().simple()),
            title,
            text,
            source_ids,
            created_at: DateTimeUtc(chrono::Utc::now()),
        };
        let project = is_project(recap_id);
        sqlx::query(
            "INSERT INTO recap_voiceovers (id, project_id, meeting_id, title, text, source_ids_json, created_at)
             VALUES (?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&voiceover.id)
        .bind(project.then_some(recap_id))
        .bind((!project).then_some(recap_id))
        .bind(&voiceover.title)
        .bind(&voiceover.text)
        .bind(encode(&voiceover.source_ids)?)
        .bind(&voiceover.created_at)
        .execute(executor)
        .await?;
        Ok(voiceover)
    }

    pub async fn add_voiceover(
        pool: &SqlitePool,
        recap_id: &str,
        title: String,
        text: String,
        source_ids: Vec<String>,
    ) -> Result<RecapVoiceover, SqlxError> {
        Self::insert_voiceover(pool, recap_id, title, text, source_ids).await
    }

    /// `false` when the voiceover is gone.
    pub async fn set_voiceover_text(
        pool: &SqlitePool,
        voiceover_id: &str,
        text: &str,
    ) -> Result<bool, SqlxError> {
        let saved = sqlx::query("UPDATE recap_voiceovers SET text = ? WHERE id = ?")
            .bind(text)
            .bind(voiceover_id)
            .execute(pool)
            .await?;
        Ok(saved.rows_affected() > 0)
    }

    /// `false` when the voiceover is gone.
    pub async fn rename_voiceover(
        pool: &SqlitePool,
        voiceover_id: &str,
        title: &str,
    ) -> Result<bool, SqlxError> {
        let saved = sqlx::query("UPDATE recap_voiceovers SET title = ? WHERE id = ?")
            .bind(title)
            .bind(voiceover_id)
            .execute(pool)
            .await?;
        Ok(saved.rows_affected() > 0)
    }

    pub async fn delete_voiceover(pool: &SqlitePool, voiceover_id: &str) -> Result<(), SqlxError> {
        sqlx::query("DELETE FROM recap_voiceovers WHERE id = ?")
            .bind(voiceover_id)
            .execute(pool)
            .await?;
        Ok(())
    }

    /// Meetings with some transcript text, newest first: what a recap can take.
    pub async fn transcribed_meetings(pool: &SqlitePool) -> Result<Vec<RecapProject>, SqlxError> {
        let rows = sqlx::query_as::<_, (String, String, DateTimeUtc)>(
            "SELECT m.id, m.title, m.created_at FROM meetings m
             WHERE EXISTS (SELECT 1 FROM transcripts t WHERE t.meeting_id = m.id AND trim(t.transcript) <> '')
             ORDER BY m.created_at DESC, m.id",
        )
        .fetch_all(pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|(id, title, created_at)| RecapProject { id, title, created_at })
            .collect())
    }

    /// A meeting's transcript lines in order: text and speaker. `None` when
    /// the meeting is gone; also gives its title.
    pub async fn meeting_transcript(
        pool: &SqlitePool,
        meeting_id: &str,
    ) -> Result<Option<(String, Vec<(String, Option<String>)>)>, SqlxError> {
        let Some(title) = sqlx::query_scalar::<_, String>("SELECT title FROM meetings WHERE id = ?")
            .bind(meeting_id)
            .fetch_optional(pool)
            .await?
        else {
            return Ok(None);
        };
        let lines = sqlx::query_as::<_, (String, Option<String>)>(
            "SELECT transcript, speaker FROM transcripts WHERE meeting_id = ?
             ORDER BY audio_start_time, timestamp, rowid",
        )
        .bind(meeting_id)
        .fetch_all(pool)
        .await?;
        Ok(Some((title, lines)))
    }

    pub async fn list_projects(pool: &SqlitePool) -> Result<Vec<RecapProject>, SqlxError> {
        let rows = sqlx::query_as::<_, (String, String, DateTimeUtc)>(
            "SELECT id, title, created_at FROM recap_projects",
        )
        .fetch_all(pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|(id, title, created_at)| RecapProject { id, title, created_at })
            .collect())
    }

    /// The kind of every saved source, recap by recap, in list order.
    pub async fn source_kinds(
        pool: &SqlitePool,
    ) -> Result<std::collections::HashMap<String, Vec<String>>, SqlxError> {
        let kinds = sqlx::query_as::<_, (String, String)>(
            "SELECT s.recap_id, json_extract(j.value, '$.kind')
             FROM recap_sources s, json_each(s.sources_json) j ORDER BY s.recap_id, j.key",
        )
        .fetch_all(pool)
        .await?;
        let mut sources = std::collections::HashMap::<String, Vec<String>>::new();
        for (id, kind) in kinds {
            sources.entry(id).or_default().push(kind);
        }
        Ok(sources)
    }

    /// Recaps with a voiceover that has text to read.
    pub async fn voiced_recaps(
        pool: &SqlitePool,
    ) -> Result<std::collections::HashSet<String>, SqlxError> {
        Ok(sqlx::query_scalar::<_, String>(
            "SELECT COALESCE(project_id, meeting_id) FROM recap_voiceovers WHERE trim(text) <> ''",
        )
        .fetch_all(pool)
        .await?
        .into_iter()
        .collect())
    }

    /// The media files every recap's sources still wait to transcribe.
    pub async fn pending_media_paths(pool: &SqlitePool) -> Result<Vec<String>, SqlxError> {
        let lists = sqlx::query_scalar::<_, String>("SELECT sources_json FROM recap_sources")
            .fetch_all(pool)
            .await?;
        let mut paths = Vec::new();
        for json in lists {
            paths.extend(decode_recap_sources(&json)?.into_iter().filter_map(|source| source.media_path));
        }
        Ok(paths)
    }

    /// The source list saved for `recap_id`, if any.
    pub async fn saved_sources(
        pool: &SqlitePool,
        recap_id: &str,
    ) -> Result<Option<Vec<RecapSource>>, SqlxError> {
        sqlx::query_scalar::<_, String>("SELECT sources_json FROM recap_sources WHERE recap_id = ?")
            .bind(recap_id)
            .fetch_optional(pool)
            .await?
            .as_deref()
            .map(decode_recap_sources)
            .transpose()
    }

    /// A project's title and saved sources; `None` when it is gone.
    pub async fn project(
        pool: &SqlitePool,
        id: &str,
    ) -> Result<Option<(String, Vec<RecapSource>)>, SqlxError> {
        let row = sqlx::query_as::<_, (String, Option<String>)>(
            "SELECT p.title, s.sources_json
             FROM recap_projects p LEFT JOIN recap_sources s ON s.project_id = p.id WHERE p.id = ?",
        )
        .bind(id)
        .fetch_optional(pool)
        .await?;
        row.map(|(title, sources)| {
            let sources = sources.as_deref().map(decode_recap_sources).transpose()?.unwrap_or_default();
            Ok((title, sources))
        })
        .transpose()
    }

    /// A new project with its sources; returns its id.
    pub async fn create_project(
        pool: &SqlitePool,
        title: &str,
        source_text: &str,
        sources: &[RecapSource],
    ) -> Result<String, SqlxError> {
        let id = format!("{PROJECT_PREFIX}{}", uuid::Uuid::new_v4());
        let mut transaction = pool.begin_with(crate::WRITE_TRANSACTION).await?;
        sqlx::query(
            "INSERT INTO recap_projects (id, title, created_at, source_text) VALUES (?, ?, ?, ?)",
        )
        .bind(&id)
        .bind(title)
        .bind(chrono::Utc::now())
        .bind(source_text)
        .execute(&mut *transaction)
        .await?;
        Self::store_sources(&mut transaction, &id, sources).await?;
        transaction.commit().await?;
        Ok(id)
    }

    async fn store_sources(
        transaction: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
        id: &str,
        sources: &[RecapSource],
    ) -> Result<(), SqlxError> {
        let project = is_project(id);
        sqlx::query(
            "INSERT INTO recap_sources (recap_id, project_id, meeting_id, sources_json)
             VALUES (?, ?, ?, ?) ON CONFLICT(recap_id) DO UPDATE SET sources_json = excluded.sources_json",
        )
        .bind(id)
        .bind(project.then_some(id))
        .bind((!project).then_some(id))
        .bind(encode_recap_sources(sources)?)
        .execute(&mut **transaction)
        .await?;
        Ok(())
    }

    /// Whether `recap_id` has a saved source list.
    pub async fn has_sources(pool: &SqlitePool, recap_id: &str) -> Result<bool, SqlxError> {
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM recap_sources WHERE recap_id = ?)")
            .bind(recap_id)
            .fetch_one(pool)
            .await
    }

    /// Change the saved source list of `recap_id` under the writer lock, so
    /// concurrent changes never lose one another. Without a saved list,
    /// `change` starts from `original`. When `change` fails nothing is saved
    /// and its error is returned inside `Ok`.
    pub async fn change_sources<E>(
        pool: &SqlitePool,
        recap_id: &str,
        original: Vec<RecapSource>,
        change: impl FnOnce(&mut Vec<RecapSource>) -> Result<(), E>,
    ) -> Result<Result<Vec<RecapSource>, E>, SqlxError> {
        let mut transaction = pool.begin_with(crate::WRITE_TRANSACTION).await?;
        let saved = sqlx::query_scalar::<_, String>(
            "SELECT sources_json FROM recap_sources WHERE recap_id = ?",
        )
        .bind(recap_id)
        .fetch_optional(&mut *transaction)
        .await?;
        let mut sources = match saved {
            Some(json) => decode_recap_sources(&json)?,
            None => original,
        };
        if let Err(error) = change(&mut sources) {
            return Ok(Err(error));
        }
        Self::store_sources(&mut transaction, recap_id, &sources).await?;
        transaction.commit().await?;
        Ok(Ok(sources))
    }

    /// Make the meeting's summary its recap: one source and a voiceover of
    /// it, unless it has a recap already. `false` when the meeting is gone.
    pub async fn link_meeting(
        pool: &SqlitePool,
        meeting_id: &str,
        source: &RecapSource,
        voiceover_title: String,
        voiceover_text: String,
        source_id: String,
    ) -> Result<bool, SqlxError> {
        let mut transaction = pool.begin_with(crate::WRITE_TRANSACTION).await?;
        let query = format!(
            "SELECT {MEETING_RECAP_LINKED} FROM meetings m
             LEFT JOIN meeting_recap_titles r ON r.meeting_id = m.id WHERE m.id = ?"
        );
        let Some(linked) = sqlx::query_scalar::<_, bool>(&query)
            .bind(meeting_id)
            .fetch_optional(&mut *transaction)
            .await?
        else {
            return Ok(false);
        };
        if !linked {
            Self::insert_voiceover(
                &mut *transaction,
                meeting_id,
                voiceover_title,
                voiceover_text,
                vec![source_id],
            )
            .await?;
            Self::store_sources(&mut transaction, meeting_id, std::slice::from_ref(source)).await?;
        }
        transaction.commit().await?;
        Ok(true)
    }

    /// `false` when the recap is gone.
    pub async fn rename(pool: &SqlitePool, id: &str, title: &str) -> Result<bool, SqlxError> {
        let statement = if is_project(id) {
            "UPDATE recap_projects SET title = ? WHERE id = ?"
        } else {
            "INSERT INTO meeting_recap_titles (title, meeting_id)
             SELECT ?, id FROM meetings WHERE id = ?
             ON CONFLICT(meeting_id) DO UPDATE SET title = excluded.title"
        };
        let saved = sqlx::query(statement)
            .bind(title)
            .bind(id)
            .execute(pool)
            .await?;
        Ok(saved.rows_affected() > 0)
    }

    /// The meeting as a recap; `None` when it is gone.
    pub async fn meeting_recap(
        pool: &SqlitePool,
        meeting_id: &str,
    ) -> Result<Option<MeetingRecap>, SqlxError> {
        let query = format!(
            "SELECT m.id, COALESCE(r.title, m.title), m.created_at, m.folder_path, {MEETING_RECAP_LINKED}
             FROM meetings m LEFT JOIN meeting_recap_titles r ON r.meeting_id = m.id WHERE m.id = ?"
        );
        Ok(sqlx::query_as::<_, (String, String, DateTimeUtc, Option<String>, bool)>(&query)
            .bind(meeting_id)
            .fetch_optional(pool)
            .await?
            .map(meeting_recap))
    }

    /// Every meeting as a recap, newest first.
    pub async fn meeting_recaps(pool: &SqlitePool) -> Result<Vec<MeetingRecap>, SqlxError> {
        let query = format!(
            "SELECT m.id, COALESCE(r.title, m.title), m.created_at, m.folder_path, {MEETING_RECAP_LINKED}
             FROM meetings m LEFT JOIN meeting_recap_titles r ON r.meeting_id = m.id
             ORDER BY m.created_at DESC, m.id"
        );
        Ok(sqlx::query_as::<_, (String, String, DateTimeUtc, Option<String>, bool)>(&query)
            .fetch_all(pool)
            .await?
            .into_iter()
            .map(meeting_recap)
            .collect())
    }
}

fn meeting_recap(
    (meeting_id, title, created_at, folder_path, linked): (String, String, DateTimeUtc, Option<String>, bool),
) -> MeetingRecap {
    MeetingRecap { meeting_id, title, created_at, folder_path, linked }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source(id: &str) -> RecapSource {
        RecapSource { id: id.into(), ..RecapSource::new(SourceKind::Text, None, id.into()) }
    }

    async fn pool() -> SqlitePool {
        let pool = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::MIGRATOR.run(&pool).await.unwrap();
        pool
    }

    #[tokio::test]
    async fn a_project_keeps_its_sources_and_voiceovers_in_order() {
        let pool = pool().await;
        let id = RecapRepository::create_project(&pool, "P", "a", &[source("a")]).await.unwrap();
        assert!(is_project(&id));

        let changed = RecapRepository::change_sources(&pool, &id, Vec::new(), |sources| {
            sources.push(source("b"));
            Ok::<_, String>(())
        })
        .await
        .unwrap()
        .unwrap();
        assert_eq!(changed, [source("a"), source("b")]);
        let failed = RecapRepository::change_sources(&pool, &id, Vec::new(), |sources: &mut Vec<RecapSource>| {
            sources.clear();
            Err("no")
        })
        .await
        .unwrap();
        assert_eq!(failed, Err("no"));
        let (title, sources) = RecapRepository::project(&pool, &id).await.unwrap().unwrap();
        assert_eq!((title.as_str(), sources.len()), ("P", 2));
        assert_eq!(
            RecapRepository::source_kinds(&pool).await.unwrap()[&id],
            ["text", "text"]
        );

        let first = RecapRepository::add_voiceover(&pool, &id, "1".into(), "Один".into(), vec!["a".into()])
            .await
            .unwrap();
        RecapRepository::add_voiceover(&pool, &id, "2".into(), " ".into(), vec!["b".into()])
            .await
            .unwrap();
        assert!(RecapRepository::set_voiceover_text(&pool, &first.id, "Первый").await.unwrap());
        assert!(RecapRepository::rename_voiceover(&pool, &first.id, "Первая").await.unwrap());
        assert!(!RecapRepository::rename_voiceover(&pool, "gone", "x").await.unwrap());
        let voiceovers = RecapRepository::list_voiceovers(&pool, &id).await.unwrap();
        assert_eq!(
            voiceovers.iter().map(|v| (v.title.as_str(), v.text.as_str())).collect::<Vec<_>>(),
            [("Первая", "Первый"), ("2", " ")]
        );
        assert!(RecapRepository::voiced_recaps(&pool).await.unwrap().contains(&id));
        RecapRepository::delete_voiceover(&pool, &first.id).await.unwrap();
        assert!(!RecapRepository::voiced_recaps(&pool).await.unwrap().contains(&id));
    }

    #[tokio::test]
    async fn a_meeting_summary_becomes_its_recap_once() {
        let pool = pool().await;
        sqlx::query(
            "INSERT INTO meetings (id, title, created_at, updated_at) VALUES ('m', 'Встреча', '2026-11-01T00:00:00Z', '2026-11-01T00:00:00Z')",
        )
        .execute(&pool)
        .await
        .unwrap();
        assert!(!RecapRepository::meeting_recap(&pool, "m").await.unwrap().unwrap().linked);
        assert!(!RecapRepository::link_meeting(&pool, "gone", &source("original"), "t".into(), "x".into(), "original".into())
            .await
            .unwrap());

        for _ in 0..2 {
            assert!(RecapRepository::link_meeting(&pool, "m", &source("original"), "Озвучка 1".into(), "Саммари".into(), "original".into())
                .await
                .unwrap());
        }
        assert_eq!(RecapRepository::list_voiceovers(&pool, "m").await.unwrap().len(), 1);
        assert_eq!(
            RecapRepository::first_voiceover_text(&pool, "m").await.unwrap().as_deref(),
            Some("Саммари")
        );
        assert!(RecapRepository::has_sources(&pool, "m").await.unwrap());
        assert!(RecapRepository::rename(&pool, "m", "Пересказ").await.unwrap());
        assert!(!RecapRepository::rename(&pool, "recap-gone", "x").await.unwrap());
        let recaps = RecapRepository::meeting_recaps(&pool).await.unwrap();
        assert_eq!((recaps[0].title.as_str(), recaps[0].linked), ("Пересказ", true));
    }

    /// A recap's one text becomes its first voiceover, written from all its sources.
    #[tokio::test]
    async fn the_recap_text_becomes_its_first_voiceover() {
        let pool = SqlitePool::connect("sqlite::memory:").await.unwrap();
        let before = sqlx::migrate::Migrator {
            migrations: crate::MIGRATOR
                .iter()
                .filter(|migration| migration.version < 20261202000000)
                .cloned()
                .collect::<Vec<_>>()
                .into(),
            ..sqlx::migrate::Migrator::DEFAULT
        };
        before.run(&pool).await.unwrap();
        for statement in [
            "INSERT INTO meetings (id, title, created_at, updated_at) VALUES ('m1', 'M', '2026-11-01T00:00:00Z', '2026-11-01T00:00:00Z')",
            "INSERT INTO meetings (id, title, created_at, updated_at) VALUES ('m2', 'M', '2026-11-02T00:00:00Z', '2026-11-02T00:00:00Z')",
            "INSERT INTO recap_texts (meeting_id, text) VALUES ('m1', 'Текст встречи'), ('m2', 'Свой список')",
            r#"INSERT INTO recap_sources (recap_id, meeting_id, sources_json) VALUES ('m2', 'm2', '[{"id":"x","kind":"text","text":"a"}]')"#,
            "INSERT INTO recap_projects (id, title, created_at, source_text, text) VALUES ('recap-1', 'P', '2026-11-03T00:00:00Z', '', 'Текст пересказа'), ('recap-2', 'P', '2026-11-03T00:00:00Z', '', '  ')",
            r#"INSERT INTO recap_sources (recap_id, project_id, sources_json) VALUES ('recap-1', 'recap-1', '[{"id":"s1","kind":"text","text":"a"},{"id":"s2","kind":"text","text":"b"}]')"#,
        ] {
            sqlx::query(statement).execute(&pool).await.unwrap();
        }
        crate::MIGRATOR.run(&pool).await.unwrap();

        let rows = sqlx::query_as::<_, (String, String, String)>(
            "SELECT COALESCE(project_id, meeting_id), text, source_ids_json FROM recap_voiceovers ORDER BY 1",
        )
        .fetch_all(&pool)
        .await
        .unwrap();
        assert_eq!(
            rows,
            [
                ("m1".into(), "Текст встречи".into(), r#"["original"]"#.into()),
                ("m2".into(), "Свой список".into(), r#"["x"]"#.into()),
                ("recap-1".into(), "Текст пересказа".into(), r#"["s1","s2"]"#.into()),
            ]
        );
    }
}
