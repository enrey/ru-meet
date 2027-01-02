CREATE TABLE phone_voiceovers (
    voiceover_id TEXT PRIMARY KEY NOT NULL,
    disk_id TEXT NOT NULL,
    text_digest TEXT NOT NULL,
    audio TEXT NOT NULL,
    words TEXT NOT NULL,
    duration REAL NOT NULL,
    bytes INTEGER NOT NULL,
    sent_at TEXT NOT NULL
);
