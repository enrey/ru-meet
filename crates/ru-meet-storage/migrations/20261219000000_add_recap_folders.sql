CREATE TABLE IF NOT EXISTS recap_folders (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    position INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS recap_folder_assignments (
    recap_id TEXT PRIMARY KEY,
    folder_id TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    FOREIGN KEY (folder_id) REFERENCES recap_folders(id) ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS idx_recap_folder_assignments_folder
    ON recap_folder_assignments(folder_id);
