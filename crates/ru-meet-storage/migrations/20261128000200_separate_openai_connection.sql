CREATE TABLE openai_compatible_connection (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    config TEXT NOT NULL
);

INSERT INTO openai_compatible_connection (id, config)
SELECT 1, customOpenAIConfig
FROM settings
WHERE id = '1' AND customOpenAIConfig IS NOT NULL;
