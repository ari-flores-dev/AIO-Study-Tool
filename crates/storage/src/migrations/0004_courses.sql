-- Lesson paths: courses that line lesson units up in order, and XP for finished lessons.

-- `data` is JSON study_lessons::path::Course, which lists its unit ids in path order.
-- `starter_key` is set for courses installed from the starter courses bundled with the app.
CREATE TABLE courses (
    id          TEXT PRIMARY KEY,
    title       TEXT NOT NULL,
    starter_key TEXT,
    data        TEXT NOT NULL,
    created_at  INTEGER NOT NULL,
    updated_at  INTEGER NOT NULL,
    deleted_at  INTEGER
);
CREATE UNIQUE INDEX courses_starter ON courses(starter_key)
    WHERE deleted_at IS NULL AND starter_key IS NOT NULL;

-- XP earned, and streak repairs (xp 0). Any row counts as a study day for the streak.
CREATE TABLE xp_log (
    id      INTEGER PRIMARY KEY,
    at      INTEGER NOT NULL,
    xp      INTEGER NOT NULL,
    source  TEXT NOT NULL      -- 'lesson', 'repair'
);
CREATE INDEX xp_log_at ON xp_log(at);
