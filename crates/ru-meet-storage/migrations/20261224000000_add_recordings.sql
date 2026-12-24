CREATE TABLE IF NOT EXISTS recordings (
    id TEXT PRIMARY KEY,
    title TEXT NOT NULL,
    folder_path TEXT,
    status TEXT NOT NULL CHECK (status IN ('recording', 'interrupted')),
    started_at TEXT NOT NULL
);
