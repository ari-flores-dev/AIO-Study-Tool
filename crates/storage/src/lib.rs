//! The collection on disk. One folder holds everything, so a backup is a copy of it:
//!
//! ```text
//! collection/
//!   collection.sqlite   decks, notes, cards, reviews, settings
//!   media/9f/9f2c...    images and audio named by sha256
//!   backups/            daily copies of the database (last 7) and manual ones
//!   imports/<job>/      files of imports still on the review screen
//! ```
//!
//! SQLite is the bundled build (no system dependency), in WAL mode. Migrations are embedded
//! in the binary and run on open. [`Collection`] is not thread safe: the app keeps it on
//! one thread behind a lock so the UI never waits on disk.

mod anki;
mod backup;
pub mod courses;
pub mod jobs;
mod legacy;
pub mod materials;
pub mod media;
mod stats;

use std::path::{Path, PathBuf};

use rusqlite::{Connection, OptionalExtension, Row, Transaction, params};
use serde::Serialize;
use study_core::{
    Block, Card, CardState, Deck, DeckSettings, Fields, MINUTE, Memory, Millis, Note, NoteType,
    Rating, Schedule, Side, new_id, plain_text,
};
use study_srs::Scheduler;

pub use anki::AnkiReport;
pub use backup::BackupInfo;
pub use jobs::{ImportJob, ImportJobData, ImportPage, JobSummary};
pub use legacy::ImportReport;
pub use media::MediaStore;
pub use stats::{DayStat, Stats, TuneReport};
pub use study_import::Draft;
pub use study_modes::{AnswerRules, StudyItem};

#[derive(Debug, thiserror::Error)]
pub enum StorageError {
    #[error("database error: {0}")]
    Sql(#[from] rusqlite::Error),
    #[error("file error: {0}")]
    Io(#[from] std::io::Error),
    #[error("bad stored data: {0}")]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    Srs(#[from] study_srs::SrsError),
    #[error("{0} not found")]
    NotFound(&'static str),
    #[error("a deck name can't be empty")]
    EmptyName,
    #[error("this note would make no cards: its front is empty")]
    EmptyNote,
    #[error("unknown field '{0}' for this note type")]
    UnknownField(String),
    #[error("card refers to media that isn't in the collection: {0}")]
    UnknownMedia(String),
    #[error(
        "unsupported file type (use PNG, JPEG, GIF, WebP, AVIF, BMP, MP3, M4A, OGG, WAV, FLAC or WebM)"
    )]
    UnsupportedMedia,
    #[error("file is too large ({0} bytes, limit 50 MB)")]
    MediaTooLarge(usize),
    #[error("collection was made by a newer version of the app (schema {0})")]
    TooNew(i64),
    #[error(transparent)]
    Import(#[from] study_import::ImportError),
    #[error("couldn't write the zip file: {0}")]
    Zip(#[from] zip::result::ZipError),
    #[error("that file isn't a backup made by this app")]
    NotABackup,
    #[error("there are no cards in this deck to study")]
    NothingToStudy,
}

pub type Result<T> = std::result::Result<T, StorageError>;

const MIGRATIONS: &[&str] = &[
    include_str!("migrations/0001_initial.sql"),
    include_str!("migrations/0002_study_modes_and_import.sql"),
    include_str!("migrations/0003_materials_and_lessons.sql"),
    include_str!("migrations/0004_courses.sql"),
];

/// Settings key holding FSRS parameters tuned to this user, as a JSON list of numbers.
pub const FSRS_PARAMS_SETTING: &str = "fsrs_params";

/// How far ahead a learning card may be shown when nothing else is left.
pub const LEARN_AHEAD: Millis = 20 * MINUTE;

/// The current moment plus the bounds of the user's study day (which may start at, say,
/// 4 AM local time; the caller decides).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DayWindow {
    pub now: Millis,
    pub day_start: Millis,
    pub day_end: Millis,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DeckSummary {
    pub deck: Deck,
    pub total_cards: u32,
    /// New cards still allowed today.
    pub new_today: u32,
    /// Learning cards due now or within [`LEARN_AHEAD`].
    pub learning: u32,
    /// Review cards due before the day ends.
    pub review: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ButtonPreview {
    pub rating: Rating,
    pub interval_ms: Millis,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StudyCard {
    pub card: Card,
    pub deck_name: String,
    pub front: Side,
    pub back: Side,
    pub buttons: Vec<ButtonPreview>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MediaInfo {
    pub sha256: String,
    pub mime: String,
}

pub struct Collection {
    conn: Connection,
    dir: PathBuf,
    media: MediaStore,
}

impl Collection {
    /// Open the collection in `dir`, creating it and running migrations as needed.
    pub fn open(dir: &Path) -> Result<Self> {
        std::fs::create_dir_all(dir)?;
        let media = MediaStore::new(dir.join("media"))?;
        let mut conn = Connection::open(dir.join("collection.sqlite"))?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        migrate(&mut conn)?;
        let col = Collection {
            conn,
            dir: dir.to_path_buf(),
            media,
        };
        col.ensure_builtin_note_types()?;
        Ok(col)
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn ensure_builtin_note_types(&self) -> Result<()> {
        for nt in NoteType::builtins() {
            self.conn.execute(
                "INSERT OR IGNORE INTO note_types (id, name, kind, fields, templates, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, 0)",
                params![
                    nt.id,
                    nt.name,
                    kind_to_i64(nt.kind),
                    serde_json::to_string(&nt.fields)?,
                    serde_json::to_string(&nt.templates)?
                ],
            )?;
        }
        Ok(())
    }

    /// Add a note type (used by Anki import).
    pub fn create_note_type(&self, nt: &NoteType, now: Millis) -> Result<()> {
        self.conn.execute(
            "INSERT INTO note_types (id, name, kind, fields, templates, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                nt.id,
                nt.name,
                kind_to_i64(nt.kind),
                serde_json::to_string(&nt.fields)?,
                serde_json::to_string(&nt.templates)?,
                now
            ],
        )?;
        Ok(())
    }

    /// The scheduler for a deck: its target recall, with FSRS parameters tuned to this
    /// user when they have been (see [`Collection::tune_fsrs`]).
    pub fn scheduler(&self, deck: &Deck) -> Result<Scheduler> {
        let retention = deck.settings.desired_retention;
        if let Some(json) = self.setting(FSRS_PARAMS_SETTING)?
            && let Ok(params) = serde_json::from_str::<Vec<f32>>(&json)
            && let Ok(s) = Scheduler::with_parameters(&params, retention)
        {
            return Ok(s);
        }
        Ok(Scheduler::new(retention))
    }

    // ---- settings --------------------------------------------------------------------

    pub fn setting(&self, key: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| {
                r.get(0)
            })
            .optional()?)
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    // ---- decks -----------------------------------------------------------------------

    pub fn create_deck(&self, name: &str, now: Millis) -> Result<Deck> {
        let name = clean_name(name)?;
        let deck = Deck {
            id: new_id(),
            name,
            parent_id: None,
            description: String::new(),
            settings: DeckSettings::default(),
            created_at: now,
            updated_at: now,
        };
        self.conn.execute(
            "INSERT INTO decks (id, name, parent_id, description, settings, created_at, updated_at)
             VALUES (?1, ?2, NULL, '', ?3, ?4, ?4)",
            params![
                deck.id,
                deck.name,
                serde_json::to_string(&deck.settings)?,
                now
            ],
        )?;
        Ok(deck)
    }

    pub fn deck(&self, id: &str) -> Result<Deck> {
        self.conn
            .query_row(
                "SELECT id, name, parent_id, description, settings, created_at, updated_at
                 FROM decks WHERE id = ?1 AND deleted_at IS NULL",
                [id],
                deck_from_row,
            )
            .optional()?
            .ok_or(StorageError::NotFound("deck"))?
    }

    pub fn decks(&self) -> Result<Vec<Deck>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, name, parent_id, description, settings, created_at, updated_at
             FROM decks WHERE deleted_at IS NULL ORDER BY name COLLATE NOCASE, id",
        )?;
        let rows = stmt.query_map([], deck_from_row)?;
        rows.map(|r| r?).collect()
    }

    pub fn update_deck(
        &self,
        id: &str,
        name: &str,
        description: &str,
        settings: DeckSettings,
        now: Millis,
    ) -> Result<Deck> {
        let name = clean_name(name)?;
        let n = self.conn.execute(
            "UPDATE decks SET name = ?2, description = ?3, settings = ?4, updated_at = ?5
             WHERE id = ?1 AND deleted_at IS NULL",
            params![
                id,
                name,
                description,
                serde_json::to_string(&settings.sanitized())?,
                now
            ],
        )?;
        if n == 0 {
            return Err(StorageError::NotFound("deck"));
        }
        self.deck(id)
    }

    /// Soft-delete a deck with its notes and cards. Review history is kept.
    pub fn delete_deck(&mut self, id: &str, now: Millis) -> Result<()> {
        let tx = self.conn.transaction()?;
        let n = tx.execute(
            "UPDATE decks SET deleted_at = ?2, updated_at = ?2 WHERE id = ?1 AND deleted_at IS NULL",
            params![id, now],
        )?;
        if n == 0 {
            return Err(StorageError::NotFound("deck"));
        }
        tx.execute(
            "DELETE FROM notes_fts WHERE note_id IN (SELECT id FROM notes WHERE deck_id = ?1)",
            [id],
        )?;
        tx.execute(
            "UPDATE notes SET deleted_at = ?2, updated_at = ?2 WHERE deck_id = ?1 AND deleted_at IS NULL",
            params![id, now],
        )?;
        tx.execute(
            "UPDATE cards SET deleted_at = ?2, updated_at = ?2 WHERE deck_id = ?1 AND deleted_at IS NULL",
            params![id, now],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn deck_summaries(&self, w: DayWindow) -> Result<Vec<DeckSummary>> {
        self.decks()?
            .into_iter()
            .map(|deck| self.deck_summary(deck, w))
            .collect()
    }

    fn deck_summary(&self, deck: Deck, w: DayWindow) -> Result<DeckSummary> {
        let (total, new, learning, review): (u32, u32, u32, u32) = self.conn.query_row(
            "SELECT COUNT(*),
                    COALESCE(SUM(state = 0), 0),
                    COALESCE(SUM(state IN (1, 3) AND due <= ?2), 0),
                    COALESCE(SUM(state = 2 AND due < ?3), 0)
             FROM cards WHERE deck_id = ?1 AND deleted_at IS NULL",
            params![deck.id, w.now + LEARN_AHEAD, w.day_end],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )?;
        let quota = self.new_quota(&deck, w)?;
        Ok(DeckSummary {
            deck,
            total_cards: total,
            new_today: new.min(quota),
            learning,
            review,
        })
    }

    /// New cards the deck may still introduce today.
    fn new_quota(&self, deck: &Deck, w: DayWindow) -> Result<u32> {
        let introduced: u32 = self.conn.query_row(
            "SELECT COUNT(DISTINCT r.card_id) FROM review_log r JOIN cards c ON c.id = r.card_id
             WHERE c.deck_id = ?1 AND r.mode = 'srs' AND r.prev_state = 0 AND r.at >= ?2 AND r.at < ?3",
            params![deck.id, w.day_start, w.day_end],
            |r| r.get(0),
        )?;
        Ok(deck.settings.new_per_day.saturating_sub(introduced))
    }

    // ---- note types --------------------------------------------------------------------

    pub fn note_types(&self) -> Result<Vec<NoteType>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, name, fields, templates, kind FROM note_types WHERE deleted_at IS NULL
             ORDER BY updated_at, name",
        )?;
        let rows = stmt.query_map([], note_type_from_row)?;
        rows.map(|r| r?).collect()
    }

    pub fn note_type(&self, id: &str) -> Result<NoteType> {
        self.conn
            .query_row(
                "SELECT id, name, fields, templates, kind FROM note_types WHERE id = ?1 AND deleted_at IS NULL",
                [id],
                note_type_from_row,
            )
            .optional()?
            .ok_or(StorageError::NotFound("note type"))?
    }

    // ---- notes -------------------------------------------------------------------------

    pub fn add_note(
        &mut self,
        deck_id: &str,
        note_type_id: &str,
        fields: Fields,
        tags: Vec<String>,
        source_ref: Option<String>,
        now: Millis,
    ) -> Result<Note> {
        self.deck(deck_id)?;
        let nt = self.note_type(note_type_id)?;
        let fields = self.check_fields(&nt, fields)?;
        let tx = self.conn.transaction()?;
        let note = insert_note(&tx, deck_id, &nt, fields, tags, source_ref, now)?;
        tx.commit()?;
        Ok(note)
    }

    /// Change a note's content. Cards keep their schedules; a card whose front becomes
    /// empty is hidden, and comes back with its history if the front is filled again.
    pub fn update_note(
        &mut self,
        id: &str,
        fields: Fields,
        tags: Vec<String>,
        now: Millis,
    ) -> Result<Note> {
        let mut note = self.note(id)?;
        let nt = self.note_type(&note.note_type_id)?;
        let fields = self.check_fields(&nt, fields)?;
        let ords = nt.card_ords(&fields);
        if ords.is_empty() {
            return Err(StorageError::EmptyNote);
        }
        note.fields = fields;
        note.tags = clean_tags(tags);
        note.updated_at = now;

        let tx = self.conn.transaction()?;
        tx.execute(
            "UPDATE notes SET fields = ?2, tags = ?3, updated_at = ?4 WHERE id = ?1",
            params![
                note.id,
                serde_json::to_string(&note.fields)?,
                serde_json::to_string(&note.tags)?,
                now
            ],
        )?;
        // Every card number this note has had or should have (cloze numbers can be sparse).
        let mut all_ords: Vec<u32> = {
            let mut stmt = tx.prepare("SELECT template_ord FROM cards WHERE note_id = ?1")?;
            stmt.query_map([&note.id], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?
        };
        all_ords.extend(&ords);
        all_ords.extend(0..nt.templates.len() as u32);
        all_ords.sort_unstable();
        all_ords.dedup();
        for ord in all_ords {
            if ords.contains(&ord) {
                let restored = tx.execute(
                    "UPDATE cards SET deleted_at = NULL, updated_at = ?3
                     WHERE note_id = ?1 AND template_ord = ?2 AND deleted_at IS NOT NULL",
                    params![note.id, ord, now],
                )?;
                let exists: bool = tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM cards WHERE note_id = ?1 AND template_ord = ?2)",
                    params![note.id, ord],
                    |r| r.get(0),
                )?;
                if restored == 0 && !exists {
                    insert_card(&tx, &note, ord, now)?;
                }
            } else {
                tx.execute(
                    "UPDATE cards SET deleted_at = ?3, updated_at = ?3
                     WHERE note_id = ?1 AND template_ord = ?2 AND deleted_at IS NULL",
                    params![note.id, ord, now],
                )?;
            }
        }
        index_note(&tx, &note)?;
        tx.commit()?;
        Ok(note)
    }

    pub fn delete_note(&mut self, id: &str, now: Millis) -> Result<()> {
        let tx = self.conn.transaction()?;
        let n = tx.execute(
            "UPDATE notes SET deleted_at = ?2, updated_at = ?2 WHERE id = ?1 AND deleted_at IS NULL",
            params![id, now],
        )?;
        if n == 0 {
            return Err(StorageError::NotFound("note"));
        }
        tx.execute(
            "UPDATE cards SET deleted_at = ?2, updated_at = ?2 WHERE note_id = ?1 AND deleted_at IS NULL",
            params![id, now],
        )?;
        tx.execute("DELETE FROM notes_fts WHERE note_id = ?1", [id])?;
        tx.commit()?;
        Ok(())
    }

    pub fn note(&self, id: &str) -> Result<Note> {
        self.conn
            .query_row(
                &format!("SELECT {NOTE_COLS} FROM notes n WHERE id = ?1 AND deleted_at IS NULL"),
                [id],
                note_from_row,
            )
            .optional()?
            .ok_or(StorageError::NotFound("note"))?
    }

    /// Notes in a deck, newest first.
    pub fn notes_in_deck(&self, deck_id: &str) -> Result<Vec<Note>> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {NOTE_COLS} FROM notes n WHERE deck_id = ?1 AND deleted_at IS NULL ORDER BY id DESC"
        ))?;
        let rows = stmt.query_map([deck_id], note_from_row)?;
        rows.map(|r| r?).collect()
    }

    /// Full-text search over note text. Every word must match (as a prefix); accents and
    /// case are ignored.
    pub fn search_notes(&self, query: &str, limit: u32) -> Result<Vec<Note>> {
        let terms: Vec<String> = query
            .split_whitespace()
            .map(|t| format!("\"{}\"*", t.replace('"', "\"\"")))
            .collect();
        if terms.is_empty() {
            return Ok(Vec::new());
        }
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {NOTE_COLS} FROM notes_fts f JOIN notes n ON n.id = f.note_id
             WHERE notes_fts MATCH ?1 AND n.deleted_at IS NULL ORDER BY rank LIMIT ?2"
        ))?;
        let rows = stmt.query_map(params![terms.join(" "), limit], note_from_row)?;
        rows.map(|r| r?).collect()
    }

    fn check_fields(&self, nt: &NoteType, fields: Fields) -> Result<Fields> {
        for (name, side) in &fields {
            if !nt.fields.contains(name) {
                return Err(StorageError::UnknownField(name.clone()));
            }
            for sha in side.iter().filter_map(Block::media) {
                if self.media_info(sha)?.is_none() {
                    return Err(StorageError::UnknownMedia(sha.to_string()));
                }
            }
        }
        Ok(fields)
    }

    // ---- cards -------------------------------------------------------------------------

    pub fn cards_of_note(&self, note_id: &str) -> Result<Vec<Card>> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {CARD_COLS} FROM cards WHERE note_id = ?1 AND deleted_at IS NULL ORDER BY template_ord"
        ))?;
        let rows = stmt.query_map([note_id], card_from_row)?;
        rows.map(|r| r?).collect()
    }

    pub fn card(&self, id: &str) -> Result<Card> {
        self.conn
            .query_row(
                &format!("SELECT {CARD_COLS} FROM cards WHERE id = ?1 AND deleted_at IS NULL"),
                [id],
                card_from_row,
            )
            .optional()?
            .ok_or(StorageError::NotFound("card"))?
    }

    fn set_schedule(tx: &Transaction, card_id: &str, s: &Schedule, now: Millis) -> Result<()> {
        let m = s.memory;
        tx.execute(
            "UPDATE cards SET state = ?2, due = ?3, stability = ?4, difficulty = ?5,
                    stability_fast = ?6, reps = ?7, lapses = ?8, last_review = ?9, updated_at = ?10
             WHERE id = ?1",
            params![
                card_id,
                s.state.as_i64(),
                s.due,
                m.map(|m| m.stability),
                m.map(|m| m.difficulty),
                m.map(|m| m.stability_fast),
                s.reps,
                s.lapses,
                s.last_review,
                now
            ],
        )?;
        Ok(())
    }

    // ---- study -------------------------------------------------------------------------

    /// The next card to show for one deck, or for every deck when `deck_id` is `None`.
    /// Order: learning cards that are due, then reviews due today, then new cards within
    /// the daily limit, then learning cards due in the next few minutes.
    pub fn next_card(&self, deck_id: Option<&str>, w: DayWindow) -> Result<Option<StudyCard>> {
        let decks = match deck_id {
            Some(id) => vec![self.deck(id)?],
            None => self.decks()?,
        };
        if decks.is_empty() {
            return Ok(None);
        }
        let ids = decks
            .iter()
            .map(|d| format!("'{}'", d.id.replace('\'', "''")))
            .collect::<Vec<_>>()
            .join(",");
        let pick = |where_: &str,
                    order: &str,
                    p: &[&dyn rusqlite::ToSql]|
         -> Result<Option<Card>> {
            self
                .conn
                .query_row(
                    &format!(
                        "SELECT {CARD_COLS} FROM cards WHERE deleted_at IS NULL AND deck_id IN ({ids})
                         AND {where_} ORDER BY {order} LIMIT 1"
                    ),
                    p,
                    card_from_row,
                )
                .optional()?
                .transpose()
        };

        let mut card = pick("state IN (1, 3) AND due <= ?1", "due, id", &[&w.now])?;
        if card.is_none() {
            card = pick("state = 2 AND due < ?1", "due, id", &[&w.day_end])?;
        }
        if card.is_none() {
            for d in &decks {
                if self.new_quota(d, w)? > 0 {
                    card = pick(
                        "state = 0 AND deck_id = ?1",
                        "due, note_id, template_ord",
                        &[&d.id],
                    )?;
                    if card.is_some() {
                        break;
                    }
                }
            }
        }
        if card.is_none() {
            card = pick(
                "state IN (1, 3) AND due <= ?1",
                "due, id",
                &[&(w.now + LEARN_AHEAD)],
            )?;
        }
        let Some(card) = card else { return Ok(None) };

        let deck = decks
            .into_iter()
            .find(|d| d.id == card.deck_id)
            .expect("card came from one of these decks");
        let note = self.note(&card.note_id)?;
        let nt = self.note_type(&note.note_type_id)?;
        let (front, back) = nt
            .render(&note.fields, card.template_ord)
            .ok_or(StorageError::NotFound("card template"))?;
        let buttons = self
            .scheduler(&deck)?
            .preview(&card.schedule, w.now)?
            .iter()
            .map(|o| ButtonPreview {
                rating: o.rating,
                interval_ms: o.interval_ms,
            })
            .collect();
        Ok(Some(StudyCard {
            card,
            deck_name: deck.name,
            front,
            back,
            buttons,
        }))
    }

    /// Record an answer: reschedule the card and append to the review log, atomically.
    pub fn answer_card(
        &mut self,
        card_id: &str,
        rating: Rating,
        now: Millis,
        elapsed_ms: Millis,
    ) -> Result<Schedule> {
        let card = self.card(card_id)?;
        let deck = self.deck(&card.deck_id)?;
        let prev = card.schedule;
        let next = self.scheduler(&deck)?.answer(&prev, rating, now)?;
        let tx = self.conn.transaction()?;
        Self::set_schedule(&tx, card_id, &next, now)?;
        tx.execute(
            "INSERT INTO review_log (id, card_id, at, rating, mode, elapsed_ms, prev_state, prev_due,
                    prev_stability, prev_difficulty, prev_stability_fast, prev_last_review)
             VALUES (?1, ?2, ?3, ?4, 'srs', ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            params![
                new_id(),
                card_id,
                now,
                rating.as_u8(),
                elapsed_ms.clamp(0, 60 * MINUTE),
                prev.state.as_i64(),
                prev.due,
                prev.memory.map(|m| m.stability),
                prev.memory.map(|m| m.difficulty),
                prev.memory.map(|m| m.stability_fast),
                prev.last_review
            ],
        )?;
        tx.commit()?;
        Ok(next)
    }

    /// Undo the most recent spaced repetition answer: the card gets back the schedule it
    /// had and the review is removed from the log. Returns the card's id, or `None` if
    /// there is nothing to undo.
    pub fn undo_last_review(&mut self, now: Millis) -> Result<Option<String>> {
        let tx = self.conn.transaction()?;
        let last = tx
            .query_row(
                "SELECT r.id, r.card_id, r.rating, r.prev_state, r.prev_due, r.prev_stability,
                        r.prev_difficulty, r.prev_stability_fast, r.prev_last_review,
                        c.reps, c.lapses
                 FROM review_log r JOIN cards c ON c.id = r.card_id
                 WHERE r.mode = 'srs' ORDER BY r.at DESC, r.id DESC LIMIT 1",
                [],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, u8>(2)?,
                        r.get::<_, i64>(3)?,
                        r.get::<_, Millis>(4)?,
                        r.get::<_, Option<f32>>(5)?,
                        r.get::<_, Option<f32>>(6)?,
                        r.get::<_, Option<f32>>(7)?,
                        r.get::<_, Option<Millis>>(8)?,
                        r.get::<_, u32>(9)?,
                        r.get::<_, u32>(10)?,
                    ))
                },
            )
            .optional()?;
        let Some((log_id, card_id, rating, state, due, st, df, sf, last_review, reps, lapses)) =
            last
        else {
            return Ok(None);
        };
        let prev_state = CardState::from_i64(state).unwrap_or(CardState::New);
        let lapsed = rating == 1 && prev_state == CardState::Review;
        let memory = match (st, df) {
            (Some(stability), Some(difficulty)) => Some(Memory {
                stability,
                difficulty,
                stability_fast: sf.unwrap_or(stability),
            }),
            _ => None,
        };
        let schedule = Schedule {
            state: prev_state,
            due,
            memory,
            reps: reps.saturating_sub(1),
            lapses: lapses.saturating_sub(lapsed as u32),
            last_review,
        };
        Self::set_schedule(&tx, &card_id, &schedule, now)?;
        tx.execute("DELETE FROM review_log WHERE id = ?1", [&log_id])?;
        tx.commit()?;
        Ok(Some(card_id))
    }

    // ---- study modes -------------------------------------------------------------------

    /// What study modes work on for one deck: one item per note (its first card), plus one
    /// per cloze number for cloze notes, oldest first. Also returns how typed answers in
    /// this deck are checked.
    pub fn study_items(&self, deck_id: &str) -> Result<(Vec<StudyItem>, AnswerRules)> {
        let deck = self.deck(deck_id)?;
        let types: std::collections::HashMap<String, NoteType> = self
            .note_types()?
            .into_iter()
            .map(|t| (t.id.clone(), t))
            .collect();
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {NOTE_COLS}, c.id, c.template_ord FROM notes n
             JOIN cards c ON c.note_id = n.id AND c.deleted_at IS NULL
             WHERE n.deck_id = ?1 AND n.deleted_at IS NULL
             ORDER BY n.created_at, n.rowid, c.template_ord"
        ))?;
        let rows = stmt.query_map([deck_id], |r| {
            let note = note_from_row(r)?;
            Ok((note, r.get::<_, String>(8)?, r.get::<_, u32>(9)?))
        })?;
        let mut items = Vec::new();
        let mut last_note = String::new();
        for row in rows {
            let (note, card_id, ord) = row?;
            let note = note?;
            let Some(nt) = types.get(&note.note_type_id) else {
                continue;
            };
            let cloze = nt.kind == study_core::NoteKind::Cloze;
            if !cloze && note.id == last_note {
                continue;
            }
            last_note = note.id.clone();
            let Some((prompt, answer)) = nt.render(&note.fields, ord) else {
                continue;
            };
            let answer_text = nt.answer_text(&note.fields, ord).unwrap_or_default();
            items.push(StudyItem {
                card_id,
                prompt,
                answer,
                answer_text,
            });
        }
        let rules = AnswerRules {
            language: deck.settings.language,
            strict: deck.settings.strict_answers,
        };
        Ok((items, rules))
    }

    /// Log study mode answers. They show in history but don't change schedules: only
    /// spaced repetition ratings do.
    pub fn record_study_answers(
        &mut self,
        mode: &str,
        answers: &[(String, bool)],
        now: Millis,
    ) -> Result<()> {
        let tx = self.conn.transaction()?;
        for (card_id, correct) in answers {
            let Some(card) = tx
                .query_row(
                    &format!("SELECT {CARD_COLS} FROM cards WHERE id = ?1"),
                    [card_id],
                    card_from_row,
                )
                .optional()?
            else {
                continue;
            };
            let s = card?.schedule;
            tx.execute(
                "INSERT INTO review_log (id, card_id, at, rating, mode, elapsed_ms, prev_state, prev_due,
                        prev_stability, prev_difficulty, prev_stability_fast, prev_last_review)
                 VALUES (?1, ?2, ?3, ?4, ?5, 0, ?6, ?7, ?8, ?9, ?10, ?11)",
                params![
                    new_id(),
                    card_id,
                    now,
                    if *correct { 3 } else { 1 },
                    mode,
                    s.state.as_i64(),
                    s.due,
                    s.memory.map(|m| m.stability),
                    s.memory.map(|m| m.difficulty),
                    s.memory.map(|m| m.stability_fast),
                    s.last_review
                ],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Save accepted drafts as notes in a deck. Returns how many notes were made.
    pub fn add_drafts(
        &mut self,
        deck_id: &str,
        note_type_id: &str,
        drafts: &[Draft],
        now: Millis,
    ) -> Result<u32> {
        self.deck(deck_id)?;
        let nt = self.note_type(note_type_id)?;
        let (f1, f2) = (
            nt.fields.first().cloned().unwrap_or_else(|| "Front".into()),
            nt.fields.get(1).cloned().unwrap_or_else(|| "Back".into()),
        );
        let mut checked = Vec::new();
        // A draft with nothing on its front is unfinished, even if a reverse card could
        // be made from its back.
        for d in drafts
            .iter()
            .filter(|d| d.include && !study_core::side_is_empty(&d.front))
        {
            let mut fields = Fields::new();
            fields.insert(f1.clone(), d.front.clone());
            fields.insert(f2.clone(), d.back.clone());
            checked.push((self.check_fields(&nt, fields)?, d));
        }
        let tx = self.conn.transaction()?;
        let mut n = 0;
        for (fields, d) in checked {
            match insert_note(
                &tx,
                deck_id,
                &nt,
                fields,
                d.tags.clone(),
                d.source.clone(),
                now,
            ) {
                Ok(_) => n += 1,
                Err(StorageError::EmptyNote) => continue,
                Err(e) => return Err(e),
            }
        }
        tx.commit()?;
        Ok(n)
    }

    pub fn review_count(&self, card_id: &str) -> Result<u32> {
        Ok(self.conn.query_row(
            "SELECT COUNT(*) FROM review_log WHERE card_id = ?1",
            [card_id],
            |r| r.get(0),
        )?)
    }

    // ---- media -------------------------------------------------------------------------

    pub fn add_media(
        &self,
        bytes: &[u8],
        original_name: Option<&str>,
        now: Millis,
    ) -> Result<MediaInfo> {
        let (sha, mime) = self.media.put(bytes)?;
        self.conn.execute(
            "INSERT OR IGNORE INTO media (sha256, mime, size, original_name, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![sha, mime, bytes.len() as i64, original_name, now],
        )?;
        Ok(MediaInfo {
            sha256: sha,
            mime: mime.to_string(),
        })
    }

    pub fn media_info(&self, sha: &str) -> Result<Option<MediaInfo>> {
        Ok(self
            .conn
            .query_row(
                "SELECT sha256, mime FROM media WHERE sha256 = ?1",
                [sha],
                |r| {
                    Ok(MediaInfo {
                        sha256: r.get(0)?,
                        mime: r.get(1)?,
                    })
                },
            )
            .optional()?)
    }

    pub fn media_path(&self, sha: &str) -> Option<PathBuf> {
        self.media.path(sha)
    }

    /// A handle for reading media without holding the collection lock.
    pub fn media_store(&self) -> MediaStore {
        self.media.clone()
    }

    // ---- import ------------------------------------------------------------------------

    /// Import a deck file from the first prototype (JSON, SM-2 schedules). Images next to
    /// the deck file are copied into the media store; schedules carry over to FSRS.
    pub fn import_prototype_deck(&mut self, path: &Path, now: Millis) -> Result<ImportReport> {
        legacy::import(self, path, now)
    }
}

pub(crate) fn migrate(conn: &mut Connection) -> Result<()> {
    let version: i64 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
    if version > MIGRATIONS.len() as i64 {
        return Err(StorageError::TooNew(version));
    }
    for (i, sql) in MIGRATIONS.iter().enumerate().skip(version as usize) {
        let tx = conn.transaction()?;
        tx.execute_batch(sql)?;
        tx.pragma_update(None, "user_version", (i + 1) as i64)?;
        tx.commit()?;
    }
    Ok(())
}

fn clean_name(name: &str) -> Result<String> {
    let name = name.trim();
    if name.is_empty() {
        return Err(StorageError::EmptyName);
    }
    Ok(name.chars().take(200).collect())
}

fn clean_tags(tags: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = tags
        .into_iter()
        .map(|t| t.trim().replace(char::is_whitespace, "_"))
        .filter(|t| !t.is_empty())
        .collect();
    out.sort();
    out.dedup();
    out
}

pub(crate) fn kind_to_i64(k: study_core::NoteKind) -> i64 {
    match k {
        study_core::NoteKind::Standard => 0,
        study_core::NoteKind::Cloze => 1,
    }
}

/// Insert a note and its cards inside a transaction. Fields must already be checked.
pub(crate) fn insert_note(
    tx: &Transaction,
    deck_id: &str,
    nt: &NoteType,
    fields: Fields,
    tags: Vec<String>,
    source_ref: Option<String>,
    now: Millis,
) -> Result<Note> {
    let ords = nt.card_ords(&fields);
    if ords.is_empty() {
        return Err(StorageError::EmptyNote);
    }
    let note = Note {
        id: new_id(),
        deck_id: deck_id.to_string(),
        note_type_id: nt.id.clone(),
        fields,
        tags: clean_tags(tags),
        source_ref,
        created_at: now,
        updated_at: now,
    };
    tx.execute(
        "INSERT INTO notes (id, deck_id, note_type_id, fields, tags, source_ref, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7)",
        params![
            note.id,
            note.deck_id,
            note.note_type_id,
            serde_json::to_string(&note.fields)?,
            serde_json::to_string(&note.tags)?,
            note.source_ref,
            now
        ],
    )?;
    for ord in ords {
        insert_card(tx, &note, ord, now)?;
    }
    index_note(tx, &note)?;
    Ok(note)
}

fn insert_card(tx: &Transaction, note: &Note, ord: u32, now: Millis) -> Result<()> {
    tx.execute(
        "INSERT INTO cards (id, note_id, deck_id, template_ord, state, due, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, 0, ?5, ?5, ?5)",
        params![new_id(), note.id, note.deck_id, ord, now],
    )?;
    Ok(())
}

fn index_note(tx: &Transaction, note: &Note) -> Result<()> {
    let text: Vec<String> = note
        .fields
        .values()
        .map(|s| plain_text(s))
        .chain(note.tags.iter().cloned())
        .collect();
    tx.execute("DELETE FROM notes_fts WHERE note_id = ?1", [&note.id])?;
    tx.execute(
        "INSERT INTO notes_fts (note_id, text) VALUES (?1, ?2)",
        params![note.id, text.join(" ")],
    )?;
    Ok(())
}

// Row mappers return Result<Result<T>> so JSON errors surface as StorageError::Json
// instead of being squeezed into a rusqlite error.

fn deck_from_row(r: &Row) -> rusqlite::Result<Result<Deck>> {
    let settings: String = r.get(4)?;
    Ok((|| {
        Ok(Deck {
            id: r.get(0)?,
            name: r.get(1)?,
            parent_id: r.get(2)?,
            description: r.get(3)?,
            settings: serde_json::from_str(&settings)?,
            created_at: r.get(5)?,
            updated_at: r.get(6)?,
        })
    })())
}

fn note_type_from_row(r: &Row) -> rusqlite::Result<Result<NoteType>> {
    let fields: String = r.get(2)?;
    let templates: String = r.get(3)?;
    let kind: i64 = r.get(4)?;
    Ok((|| {
        Ok(NoteType {
            id: r.get(0)?,
            name: r.get(1)?,
            kind: if kind == 1 {
                study_core::NoteKind::Cloze
            } else {
                study_core::NoteKind::Standard
            },
            fields: serde_json::from_str(&fields)?,
            templates: serde_json::from_str(&templates)?,
        })
    })())
}

const NOTE_COLS: &str =
    "n.id, n.deck_id, n.note_type_id, n.fields, n.tags, n.source_ref, n.created_at, n.updated_at";

fn note_from_row(r: &Row) -> rusqlite::Result<Result<Note>> {
    let fields: String = r.get(3)?;
    let tags: String = r.get(4)?;
    Ok((|| {
        Ok(Note {
            id: r.get(0)?,
            deck_id: r.get(1)?,
            note_type_id: r.get(2)?,
            fields: serde_json::from_str(&fields)?,
            tags: serde_json::from_str(&tags)?,
            source_ref: r.get(5)?,
            created_at: r.get(6)?,
            updated_at: r.get(7)?,
        })
    })())
}

const CARD_COLS: &str = "id, note_id, deck_id, template_ord, state, due, stability, difficulty, stability_fast, reps, lapses, last_review";

fn card_from_row(r: &Row) -> rusqlite::Result<Result<Card>> {
    let state: i64 = r.get(4)?;
    let stability: Option<f32> = r.get(6)?;
    let difficulty: Option<f32> = r.get(7)?;
    let stability_fast: Option<f32> = r.get(8)?;
    let memory = match (stability, difficulty) {
        (Some(stability), Some(difficulty)) => Some(Memory {
            stability,
            difficulty,
            stability_fast: stability_fast.unwrap_or(stability),
        }),
        _ => None,
    };
    Ok(Ok(Card {
        id: r.get(0)?,
        note_id: r.get(1)?,
        deck_id: r.get(2)?,
        template_ord: r.get(3)?,
        schedule: Schedule {
            state: CardState::from_i64(state).unwrap_or(CardState::New),
            due: r.get(5)?,
            memory,
            reps: r.get(9)?,
            lapses: r.get(10)?,
            last_review: r.get(11)?,
        },
    }))
}

#[cfg(test)]
mod tests;
