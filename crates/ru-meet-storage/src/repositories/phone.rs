use chrono::{DateTime, Utc};
use sqlx::{Error as SqlxError, SqlitePool};

pub struct PhoneRepository;

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct PhoneVoiceover {
    pub voiceover_id: String,
    pub disk_id: String,
    pub text_digest: String,
    pub audio: String,
    pub words: String,
    pub duration: f64,
    pub bytes: i64,
    pub audio_digest: String,
    pub sent_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct PhoneLibraryItem {
    #[sqlx(flatten)]
    pub sent: PhoneVoiceover,
    pub title: Option<String>,
    pub recap_title: Option<String>,
    pub folder_id: Option<String>,
    pub wanted: bool,
}

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct WantedVoiceover {
    pub recap_id: String,
    pub recap_title: Option<String>,
    pub id: String,
    pub title: String,
    pub text: String,
}

impl PhoneRepository {
    pub async fn get(pool: &SqlitePool, disk_id: &str, voiceover_id: &str) -> Result<Option<PhoneVoiceover>, SqlxError> {
        sqlx::query_as("SELECT * FROM phone_voiceovers WHERE voiceover_id = ? AND disk_id = ?")
            .bind(voiceover_id)
            .bind(disk_id)
            .fetch_optional(pool)
            .await
    }

    pub async fn save(pool: &SqlitePool, sent: &PhoneVoiceover) -> Result<(), SqlxError> {
        sqlx::query(
            "INSERT OR REPLACE INTO phone_voiceovers
             (voiceover_id, disk_id, text_digest, audio, words, duration, bytes, audio_digest, sent_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&sent.voiceover_id)
        .bind(&sent.disk_id)
        .bind(&sent.text_digest)
        .bind(&sent.audio)
        .bind(&sent.words)
        .bind(sent.duration)
        .bind(sent.bytes)
        .bind(&sent.audio_digest)
        .bind(sent.sent_at)
        .execute(pool)
        .await?;
        Ok(())
    }

    pub async fn forget(pool: &SqlitePool, disk_id: &str, voiceover_id: &str) -> Result<(), SqlxError> {
        sqlx::query("DELETE FROM phone_voiceovers WHERE voiceover_id = ? AND disk_id = ?")
            .bind(voiceover_id)
            .bind(disk_id)
            .execute(pool)
            .await?;
        Ok(())
    }

    pub async fn library(pool: &SqlitePool, disk_id: &str) -> Result<Vec<PhoneLibraryItem>, SqlxError> {
        sqlx::query_as(
            "SELECT p.*, v.title AS title, COALESCE(project.title, renamed.title, meeting.title) AS recap_title,
                    filed.folder_id AS folder_id,
                    EXISTS(SELECT 1 FROM phone_recaps w WHERE w.recap_id = COALESCE(v.project_id, v.meeting_id)) AS wanted
             FROM phone_voiceovers p
             LEFT JOIN recap_voiceovers v ON v.id = p.voiceover_id
             LEFT JOIN recap_projects project ON project.id = v.project_id
             LEFT JOIN meetings meeting ON meeting.id = v.meeting_id
             LEFT JOIN meeting_recap_titles renamed ON renamed.meeting_id = v.meeting_id
             LEFT JOIN recap_folder_assignments filed ON filed.recap_id = COALESCE(v.project_id, v.meeting_id)
             WHERE p.disk_id = ? ORDER BY p.sent_at DESC, p.voiceover_id",
        )
        .bind(disk_id)
        .fetch_all(pool)
        .await
    }

    pub async fn want(pool: &SqlitePool, recap_id: &str, on: bool) -> Result<(), SqlxError> {
        let statement = if on {
            "INSERT OR IGNORE INTO phone_recaps (recap_id) VALUES (?)"
        } else {
            "DELETE FROM phone_recaps WHERE recap_id = ?"
        };
        sqlx::query(statement).bind(recap_id).execute(pool).await?;
        Ok(())
    }

    pub async fn wanted(pool: &SqlitePool) -> Result<Vec<String>, SqlxError> {
        sqlx::query_scalar("SELECT recap_id FROM phone_recaps ORDER BY recap_id").fetch_all(pool).await
    }

    pub async fn wanted_voiceovers(pool: &SqlitePool) -> Result<Vec<WantedVoiceover>, SqlxError> {
        sqlx::query_as(
            "SELECT w.recap_id, COALESCE(project.title, renamed.title, meeting.title) AS recap_title,
                    v.id, v.title, v.text
             FROM phone_recaps w
             JOIN recap_voiceovers v ON COALESCE(v.project_id, v.meeting_id) = w.recap_id
             LEFT JOIN recap_projects project ON project.id = v.project_id
             LEFT JOIN meetings meeting ON meeting.id = v.meeting_id
             LEFT JOIN meeting_recap_titles renamed ON renamed.meeting_id = v.meeting_id
             WHERE TRIM(v.text) <> '' ORDER BY w.recap_id, v.created_at, v.id",
        )
        .fetch_all(pool)
        .await
    }

    pub async fn voiceover_text(pool: &SqlitePool, voiceover_id: &str) -> Result<Option<String>, SqlxError> {
        sqlx::query_scalar("SELECT text FROM recap_voiceovers WHERE id = ?")
            .bind(voiceover_id)
            .fetch_optional(pool)
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::repositories::recap::RecapRepository;
    use crate::repositories::recap_folder::RecapFoldersRepository;

    #[tokio::test]
    async fn the_library_follows_titles_folders_and_deleted_voiceovers() {
        let pool = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::MIGRATOR.run(&pool).await.unwrap();
        for statement in [
            "INSERT INTO recap_projects (id, title, created_at, source_text) VALUES ('recap-1', 'Лекция', '2027-01-01T00:00:00Z', '')",
            "INSERT INTO meetings (id, title, created_at, updated_at) VALUES ('m', 'Планёрка', '2027-01-01T00:00:00Z', '2027-01-01T00:00:00Z')",
        ] {
            sqlx::query(statement).execute(&pool).await.unwrap();
        }
        let add = |recap: &'static str| {
            let pool = pool.clone();
            async move { RecapRepository::add_voiceover(&pool, recap, "Озвучка".into(), "Текст".into(), vec![]).await.unwrap().id }
        };
        let (lecture, meeting) = (add("recap-1").await, add("m").await);
        for (id, disk) in [(&lecture, "disk"), (&meeting, "disk")] {
            PhoneRepository::save(
                &pool,
                &PhoneVoiceover {
                    voiceover_id: id.clone(),
                    disk_id: disk.into(),
                    text_digest: "d".into(),
                    audio: "audio/a.m4a".into(),
                    words: "text/a.json".into(),
                    duration: 1.5,
                    bytes: 10,
                    audio_digest: "a".into(),
                    sent_at: "2027-01-02T00:00:00Z".parse().unwrap(),
                },
            )
            .await
            .unwrap();
        }
        PhoneRepository::want(&pool, "recap-1", true).await.unwrap();
        PhoneRepository::want(&pool, "recap-1", true).await.unwrap();
        assert_eq!(PhoneRepository::wanted(&pool).await.unwrap(), ["recap-1"]);
        let waiting = PhoneRepository::wanted_voiceovers(&pool).await.unwrap();
        assert_eq!((waiting.len(), &waiting[0].id, waiting[0].recap_title.as_deref()), (1, &lecture, Some("Лекция")));
        RecapFoldersRepository::save(&pool, "f", "Лекции").await.unwrap();
        RecapFoldersRepository::assign(&pool, "recap-1", Some("f")).await.unwrap();
        let find = |items: Vec<PhoneLibraryItem>, id: &str| items.into_iter().find(|item| item.sent.voiceover_id == id).unwrap();

        let items = PhoneRepository::library(&pool, "disk").await.unwrap();
        assert_eq!(items.len(), 2);
        let found = find(items.clone(), &lecture);
        assert_eq!((found.recap_title.as_deref(), found.folder_id.as_deref()), (Some("Лекция"), Some("f")));
        assert!(found.wanted);
        let found = find(items, &meeting);
        assert_eq!((found.recap_title.as_deref(), found.wanted), (Some("Планёрка"), false));

        RecapRepository::delete_voiceover(&pool, &lecture).await.unwrap();
        let found = find(PhoneRepository::library(&pool, "disk").await.unwrap(), &lecture);
        assert_eq!((found.title, found.wanted), (None, false));

        assert!(PhoneRepository::library(&pool, "other").await.unwrap().is_empty());
        assert!(PhoneRepository::get(&pool, "other", &meeting).await.unwrap().is_none());
        PhoneRepository::forget(&pool, "disk", &meeting).await.unwrap();
        assert!(PhoneRepository::get(&pool, "disk", &meeting).await.unwrap().is_none());
        assert_eq!(PhoneRepository::voiceover_text(&pool, &meeting).await.unwrap().as_deref(), Some("Текст"));
    }
}
