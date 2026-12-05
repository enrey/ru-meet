CREATE TABLE recap_texts (
    meeting_id TEXT PRIMARY KEY NOT NULL REFERENCES meetings(id) ON DELETE CASCADE,
    text TEXT NOT NULL
);
