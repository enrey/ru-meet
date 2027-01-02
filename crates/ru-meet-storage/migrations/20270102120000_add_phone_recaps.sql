CREATE TABLE phone_recaps (
    recap_id TEXT PRIMARY KEY NOT NULL
);

INSERT INTO phone_recaps (recap_id)
SELECT DISTINCT COALESCE(v.project_id, v.meeting_id)
FROM phone_voiceovers p JOIN recap_voiceovers v ON v.id = p.voiceover_id;

ALTER TABLE phone_voiceovers ADD COLUMN audio_digest TEXT NOT NULL DEFAULT '';
