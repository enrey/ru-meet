CREATE TABLE recap_voiceovers (
    id TEXT PRIMARY KEY NOT NULL,
    project_id TEXT REFERENCES recap_projects(id) ON DELETE CASCADE,
    meeting_id TEXT REFERENCES meetings(id) ON DELETE CASCADE,
    title TEXT NOT NULL,
    text TEXT NOT NULL,
    source_ids_json TEXT NOT NULL,
    created_at TEXT NOT NULL,
    CHECK ((project_id IS NULL) <> (meeting_id IS NULL))
);

CREATE INDEX recap_voiceovers_project_id ON recap_voiceovers(project_id);
CREATE INDEX recap_voiceovers_meeting_id ON recap_voiceovers(meeting_id);

INSERT INTO recap_voiceovers (id, project_id, title, text, source_ids_json, created_at)
SELECT
    'voiceover-' || lower(hex(randomblob(16))),
    p.id,
    'Озвучка',
    p.text,
    (SELECT json_group_array(json_extract(j.value, '$.id'))
     FROM recap_sources s, json_each(s.sources_json) j WHERE s.project_id = p.id),
    p.created_at
FROM recap_projects p
WHERE trim(p.text) <> '';

INSERT INTO recap_voiceovers (id, meeting_id, title, text, source_ids_json, created_at)
SELECT
    'voiceover-' || lower(hex(randomblob(16))),
    r.meeting_id,
    'Озвучка',
    r.text,
    CASE
        WHEN EXISTS (SELECT 1 FROM recap_sources s WHERE s.meeting_id = r.meeting_id)
        THEN (SELECT json_group_array(json_extract(j.value, '$.id'))
              FROM recap_sources s, json_each(s.sources_json) j WHERE s.meeting_id = r.meeting_id)
        ELSE json_array('original')
    END,
    m.created_at
FROM recap_texts r JOIN meetings m ON m.id = r.meeting_id
WHERE trim(r.text) <> '';
