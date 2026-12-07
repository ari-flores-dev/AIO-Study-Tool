-- AI tutor and lessons: the learner's material, pictures cut from it, and lesson units.
-- Local only, like everything in the collection.

-- An uploaded PDF or set of photos, kept so the tutor can teach from it. Page text and
-- page images (media hashes) are in `data`; the original PDF is in materials/<id>/.
CREATE TABLE materials (
    id          TEXT PRIMARY KEY,
    name        TEXT NOT NULL,
    kind        TEXT NOT NULL,        -- 'pdf', 'photos'
    subject     TEXT NOT NULL,        -- 'general', 'language', 'science', 'medicine'
    language    TEXT,                 -- deck language code, if any
    data        TEXT NOT NULL,        -- JSON MaterialData
    created_at  INTEGER NOT NULL,
    updated_at  INTEGER NOT NULL,
    deleted_at  INTEGER
);

-- A picture cut from a material page, stored once in the media store. `number` is the
-- short id the tutor uses for it (f1, f2, ...), unique within the material.
CREATE TABLE figures (
    id          TEXT PRIMARY KEY,
    material_id TEXT NOT NULL REFERENCES materials(id),
    number      INTEGER NOT NULL,
    page        INTEGER,
    media       TEXT NOT NULL,
    caption     TEXT NOT NULL DEFAULT '',
    created_at  INTEGER NOT NULL,
    updated_at  INTEGER NOT NULL,
    deleted_at  INTEGER,
    UNIQUE (material_id, number)
);
CREATE INDEX figures_material ON figures(material_id) WHERE deleted_at IS NULL;

-- A unit of lessons (milestone 6 groups units into paths). `data` is JSON study_lessons::Unit.
CREATE TABLE lesson_units (
    id          TEXT PRIMARY KEY,
    material_id TEXT REFERENCES materials(id),
    title       TEXT NOT NULL,
    data        TEXT NOT NULL,
    created_at  INTEGER NOT NULL,
    updated_at  INTEGER NOT NULL,
    deleted_at  INTEGER
);
CREATE INDEX lesson_units_material ON lesson_units(material_id) WHERE deleted_at IS NULL;
