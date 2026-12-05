CREATE TABLE meeting_recap_titles (
    meeting_id TEXT PRIMARY KEY NOT NULL REFERENCES meetings(id) ON DELETE CASCADE,
    title TEXT NOT NULL
);
