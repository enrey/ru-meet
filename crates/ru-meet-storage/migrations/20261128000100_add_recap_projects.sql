CREATE TABLE recap_projects (
    id TEXT PRIMARY KEY NOT NULL,
    title TEXT NOT NULL,
    created_at TEXT NOT NULL,
    source_text TEXT NOT NULL,
    text TEXT NOT NULL DEFAULT ''
);
