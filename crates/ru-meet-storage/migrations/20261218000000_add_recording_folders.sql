CREATE TABLE IF NOT EXISTS recording_folders (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    icon TEXT,
    position INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS recording_folder_assignments (
    meeting_id TEXT PRIMARY KEY,
    folder_id TEXT,
    source TEXT NOT NULL CHECK (source IN ('manual', 'ai', 'unclear')),
    is_new INTEGER NOT NULL DEFAULT 0,
    updated_at TEXT NOT NULL,
    FOREIGN KEY (meeting_id) REFERENCES meetings(id) ON DELETE CASCADE,
    FOREIGN KEY (folder_id) REFERENCES recording_folders(id) ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS idx_recording_folder_assignments_folder
    ON recording_folder_assignments(folder_id);

CREATE TABLE IF NOT EXISTS recording_folder_settings (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    auto_classify INTEGER NOT NULL DEFAULT 0
);
