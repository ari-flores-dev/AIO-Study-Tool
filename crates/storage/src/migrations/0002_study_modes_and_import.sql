-- Milestones 2 to 4.

-- 0 standard (one card per template), 1 cloze (one card per cloze number).
ALTER TABLE note_types ADD COLUMN kind INTEGER NOT NULL DEFAULT 0;

-- Imported notes point back to where they came from (e.g. 'anki:<guid>'); this finds
-- duplicates when the same deck is imported twice.
CREATE INDEX notes_source ON notes(source_ref) WHERE source_ref IS NOT NULL AND deleted_at IS NULL;

-- Stats and tuning read only spaced repetition answers; study modes log with their own mode.
CREATE INDEX review_log_mode_at ON review_log(mode, at);

-- An import in progress: its pages and draft cards wait here until the user accepts them.
-- Local only; deleted once saved or discarded.
CREATE TABLE import_jobs (
    id          TEXT PRIMARY KEY,
    kind        TEXT NOT NULL,        -- 'pdf', 'photos', 'csv', 'quizlet', 'text'
    name        TEXT NOT NULL,
    status      TEXT NOT NULL,        -- 'reading', 'ready'
    data        TEXT NOT NULL,        -- JSON ImportJobData
    created_at  INTEGER NOT NULL,
    updated_at  INTEGER NOT NULL
);
