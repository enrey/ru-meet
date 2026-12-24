CREATE TABLE IF NOT EXISTS recording_marks (
    meeting_id TEXT NOT NULL,
    time REAL NOT NULL,
    FOREIGN KEY (meeting_id) REFERENCES meetings(id) ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS idx_recording_marks_meeting
    ON recording_marks(meeting_id, time);
