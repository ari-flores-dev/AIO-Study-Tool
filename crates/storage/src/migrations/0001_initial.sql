-- Milestone 1 schema. Every syncable row has a ULID id, updated_at and a soft delete
-- (deleted_at) so cross-device sync can be added later without changing keys.
-- Times are milliseconds since the Unix epoch, UTC.

CREATE TABLE decks (
    id          TEXT PRIMARY KEY,
    name        TEXT NOT NULL,
    parent_id   TEXT REFERENCES decks(id),
    description TEXT NOT NULL DEFAULT '',
    settings    TEXT NOT NULL,           -- JSON DeckSettings
    created_at  INTEGER NOT NULL,
    updated_at  INTEGER NOT NULL,
    deleted_at  INTEGER
);

CREATE TABLE note_types (
    id          TEXT PRIMARY KEY,
    name        TEXT NOT NULL,
    fields      TEXT NOT NULL,           -- JSON list of field names
    templates   TEXT NOT NULL,           -- JSON list of CardTemplate
    updated_at  INTEGER NOT NULL,
    deleted_at  INTEGER
);

CREATE TABLE notes (
    id           TEXT PRIMARY KEY,
    deck_id      TEXT NOT NULL REFERENCES decks(id),
    note_type_id TEXT NOT NULL REFERENCES note_types(id),
    fields       TEXT NOT NULL,          -- JSON map of field name to list of blocks
    tags         TEXT NOT NULL DEFAULT '[]',
    source_ref   TEXT,
    created_at   INTEGER NOT NULL,
    updated_at   INTEGER NOT NULL,
    deleted_at   INTEGER
);
CREATE INDEX notes_deck ON notes(deck_id) WHERE deleted_at IS NULL;

CREATE TABLE cards (
    id             TEXT PRIMARY KEY,
    note_id        TEXT NOT NULL REFERENCES notes(id),
    deck_id        TEXT NOT NULL REFERENCES decks(id),
    template_ord   INTEGER NOT NULL,
    state          INTEGER NOT NULL,     -- 0 new, 1 learning, 2 review, 3 relearning
    due            INTEGER NOT NULL,
    stability      REAL,                 -- FSRS memory state, NULL until first review
    difficulty     REAL,
    stability_fast REAL,
    reps           INTEGER NOT NULL DEFAULT 0,
    lapses         INTEGER NOT NULL DEFAULT 0,
    last_review    INTEGER,
    created_at     INTEGER NOT NULL,
    updated_at     INTEGER NOT NULL,
    deleted_at     INTEGER,
    UNIQUE (note_id, template_ord)
);
CREATE INDEX cards_queue ON cards(deck_id, state, due) WHERE deleted_at IS NULL;

-- Append-only. Feeds stats and, later, tuning FSRS to the user.
CREATE TABLE review_log (
    id                  TEXT PRIMARY KEY,
    card_id             TEXT NOT NULL REFERENCES cards(id),
    at                  INTEGER NOT NULL,
    rating              INTEGER NOT NULL, -- 1 again, 2 hard, 3 good, 4 easy
    mode                TEXT NOT NULL,    -- 'srs' now; study modes and lessons later
    elapsed_ms          INTEGER NOT NULL,
    prev_state          INTEGER NOT NULL,
    prev_due            INTEGER NOT NULL,
    prev_stability      REAL,
    prev_difficulty     REAL,
    prev_stability_fast REAL,
    prev_last_review    INTEGER
);
CREATE INDEX review_log_card ON review_log(card_id, at);
CREATE INDEX review_log_at ON review_log(at);

-- Files live in media/ named by sha256; this table only describes them.
CREATE TABLE media (
    sha256        TEXT PRIMARY KEY,
    mime          TEXT NOT NULL,
    size          INTEGER NOT NULL,
    width         INTEGER,
    height        INTEGER,
    original_name TEXT,
    created_at    INTEGER NOT NULL
);

-- Local preferences, never sent anywhere.
CREATE TABLE settings (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

-- Full-text search over note text. Kept in step with notes by the storage code.
CREATE VIRTUAL TABLE notes_fts USING fts5(note_id UNINDEXED, text, tokenize = 'unicode61 remove_diacritics 2');
