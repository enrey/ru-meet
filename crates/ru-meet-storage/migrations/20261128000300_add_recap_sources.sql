CREATE TABLE recap_sources (
    recap_id TEXT PRIMARY KEY NOT NULL,
    project_id TEXT REFERENCES recap_projects(id) ON DELETE CASCADE,
    meeting_id TEXT REFERENCES meetings(id) ON DELETE CASCADE,
    sources_json TEXT NOT NULL,
    CHECK (
        (project_id IS NOT NULL AND project_id = recap_id AND meeting_id IS NULL)
        OR (meeting_id IS NOT NULL AND meeting_id = recap_id AND project_id IS NULL)
    )
);

CREATE INDEX recap_sources_project_id ON recap_sources(project_id);
CREATE INDEX recap_sources_meeting_id ON recap_sources(meeting_id);

INSERT INTO recap_sources (recap_id, project_id, sources_json)
SELECT id, id, json_array(json_object('id', 'original', 'kind', 'text', 'text', source_text))
FROM recap_projects
WHERE trim(source_text) <> '';
