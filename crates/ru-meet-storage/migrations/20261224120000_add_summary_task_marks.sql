CREATE TABLE IF NOT EXISTS summary_task_marks (
    meeting_id TEXT NOT NULL,
    task TEXT NOT NULL,
    done INTEGER NOT NULL,
    updated_at TEXT NOT NULL,
    PRIMARY KEY (meeting_id, task),
    FOREIGN KEY (meeting_id) REFERENCES meetings(id) ON DELETE CASCADE
);
