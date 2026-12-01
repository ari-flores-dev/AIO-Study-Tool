//! Writing a parsed Anki package into the collection.
//!
//! - Each Anki note type becomes a note type here with the same fields; each template
//!   shows the fields its Anki template shows. Cloze types stay cloze.
//! - Each Anki deck becomes a deck (sub-decks keep their `Parent::Child` name).
//! - Field HTML becomes text, image and audio blocks; media is added to the media store.
//! - Schedules carry over: FSRS memory from Anki when it has it, otherwise replayed from the
//!   review history, otherwise converted from SM-2. Due dates stay as Anki had them.
//! - Review history is copied, so stats and FSRS tuning include it.
//! - Notes already imported (same Anki note id) are skipped, so importing again is safe.

use std::collections::HashMap;

use rusqlite::{OptionalExtension, params};
use serde::Serialize;
use study_core::{
    CardState, CardTemplate, DAY, Fields, Memory, Millis, NoteKind, NoteType, Rating, Schedule,
    new_id,
};
use study_import::anki::{AnkiPackage, AnkiReview};
use study_import::html;
use study_srs::{PastReview, Scheduler};

use crate::{Collection, Result, StorageError, insert_note};

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AnkiReport {
    pub decks: Vec<String>,
    pub notes: u32,
    pub cards: u32,
    /// Cards that came with a schedule (not new).
    pub scheduled: u32,
    pub reviews: u32,
    pub media: u32,
    /// Notes already in the collection from an earlier import.
    pub duplicates: u32,
    /// Media files referenced by cards but missing or of an unsupported type.
    pub missing_media: Vec<String>,
}

impl Collection {
    pub fn import_anki(&mut self, pkg: &AnkiPackage, now: Millis) -> Result<AnkiReport> {
        let scheduler = Scheduler::default();

        // Media first (it uses its own statements), only what the notes reference.
        let mut media: HashMap<String, Option<String>> = HashMap::new();
        let mut missing = Vec::new();
        let mut media_added = 0;
        for note in &pkg.notes {
            for f in &note.fields {
                for p in html::pieces(f) {
                    let name = match p {
                        html::Piece::Image(n) | html::Piece::Sound(n) => n,
                        html::Piece::Text(_) => continue,
                    };
                    if media.contains_key(&name) {
                        continue;
                    }
                    let sha = pkg
                        .media
                        .get(&name)
                        .and_then(|bytes| self.add_media(bytes, Some(&name), now).ok())
                        .map(|m| m.sha256);
                    if sha.is_some() {
                        media_added += 1;
                    } else {
                        missing.push(name.clone());
                    }
                    media.insert(name, sha);
                }
            }
        }

        let deck_names: HashMap<i64, &str> =
            pkg.decks.iter().map(|d| (d.id, d.name.as_str())).collect();
        let mut cards_of: HashMap<i64, Vec<&study_import::anki::AnkiCard>> = HashMap::new();
        for c in &pkg.cards {
            cards_of.entry(c.note_id).or_default().push(c);
        }
        let mut reviews_of: HashMap<i64, Vec<&AnkiReview>> = HashMap::new();
        for r in &pkg.reviews {
            reviews_of.entry(r.card_id).or_default().push(r);
        }

        let tx = self.conn.transaction()?;
        let mut note_types: HashMap<i64, NoteType> = HashMap::new();
        let mut decks: HashMap<i64, String> = HashMap::new();
        let mut report = AnkiReport {
            decks: Vec::new(),
            notes: 0,
            cards: 0,
            scheduled: 0,
            reviews: 0,
            media: media_added,
            duplicates: 0,
            missing_media: missing,
        };

        for note in &pkg.notes {
            let source = format!("anki:{}", note.guid);
            let dup = tx
                .query_row(
                    "SELECT 1 FROM notes WHERE source_ref = ?1 AND deleted_at IS NULL",
                    [&source],
                    |_| Ok(()),
                )
                .optional()?
                .is_some();
            if dup {
                report.duplicates += 1;
                continue;
            }
            let Some(at) = pkg.notetypes.iter().find(|t| t.id == note.notetype_id) else {
                continue;
            };
            let mut cards = cards_of.get(&note.id).cloned().unwrap_or_default();
            cards.sort_by_key(|c| c.ord);
            let Some(first) = cards.first() else { continue };

            if let std::collections::hash_map::Entry::Vacant(e) = note_types.entry(at.id) {
                let nt = NoteType {
                    id: new_id(),
                    name: at.name.clone(),
                    kind: if at.cloze {
                        NoteKind::Cloze
                    } else {
                        NoteKind::Standard
                    },
                    fields: at.fields.clone(),
                    templates: at
                        .templates
                        .iter()
                        .map(|t| {
                            let (front, back) = AnkiPackage::template_fields(at, t);
                            CardTemplate {
                                name: t.name.clone(),
                                front,
                                back,
                            }
                        })
                        .collect(),
                };
                tx.execute(
                    "INSERT INTO note_types (id, name, kind, fields, templates, updated_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![
                        nt.id,
                        nt.name,
                        crate::kind_to_i64(nt.kind),
                        serde_json::to_string(&nt.fields)?,
                        serde_json::to_string(&nt.templates)?,
                        now
                    ],
                )?;
                e.insert(nt);
            }
            let nt = &note_types[&at.id];

            if let std::collections::hash_map::Entry::Vacant(e) = decks.entry(first.deck_id) {
                let name = deck_names
                    .get(&first.deck_id)
                    .copied()
                    .unwrap_or("Anki import");
                let id = new_id();
                tx.execute(
                    "INSERT INTO decks (id, name, parent_id, description, settings, created_at, updated_at)
                     VALUES (?1, ?2, NULL, 'Imported from Anki', ?3, ?4, ?4)",
                    params![
                        id,
                        name.chars().take(200).collect::<String>(),
                        serde_json::to_string(&study_core::DeckSettings::default())?,
                        now
                    ],
                )?;
                report.decks.push(name.to_string());
                e.insert(id);
            }
            let deck_id = decks[&first.deck_id].clone();

            let mut fields = Fields::new();
            for (name, value) in at.fields.iter().zip(&note.fields) {
                let side = html::to_side(value, |n, _| media.get(n).cloned().flatten());
                fields.insert(name.clone(), side);
            }
            let ours = match insert_note(
                &tx,
                &deck_id,
                nt,
                fields,
                note.tags.clone(),
                Some(source),
                now,
            ) {
                Ok(n) => n,
                Err(StorageError::EmptyNote) => continue,
                Err(e) => return Err(e),
            };
            report.notes += 1;

            for card in cards {
                let card_id: Option<String> = tx
                    .query_row(
                        "SELECT id FROM cards WHERE note_id = ?1 AND template_ord = ?2",
                        params![ours.id, card.ord],
                        |r| r.get(0),
                    )
                    .optional()?;
                let Some(card_id) = card_id else { continue };
                report.cards += 1;
                let history: Vec<&AnkiReview> =
                    reviews_of.get(&card.id).cloned().unwrap_or_default();
                for (i, r) in history.iter().enumerate() {
                    let prev_state = if i == 0 { 0 } else { r.kind as i64 + 1 };
                    tx.execute(
                        "INSERT INTO review_log (id, card_id, at, rating, mode, elapsed_ms, prev_state, prev_due)
                         VALUES (?1, ?2, ?3, ?4, 'srs', ?5, ?6, ?3)",
                        params![
                            new_id(),
                            card_id,
                            r.at,
                            r.ease,
                            r.taken_ms.clamp(0, 3_600_000),
                            prev_state.min(3)
                        ],
                    )?;
                    report.reviews += 1;
                }
                if let Some(s) = schedule(&scheduler, pkg.created_secs, card, &history, now)? {
                    crate::Collection::set_schedule(&tx, &card_id, &s, now)?;
                    report.scheduled += 1;
                }
            }
        }
        tx.commit()?;
        Ok(report)
    }
}

fn schedule(
    scheduler: &Scheduler,
    created_secs: i64,
    c: &study_import::anki::AnkiCard,
    history: &[&AnkiReview],
    now: Millis,
) -> Result<Option<Schedule>> {
    let state = match c.ctype {
        1 => CardState::Learning,
        2 => CardState::Review,
        3 => CardState::Relearning,
        _ => return Ok(None),
    };
    let due = if c.ctype == 2 || c.due < 1_000_000_000 {
        (created_secs + c.due * 86_400) * 1000
    } else {
        c.due * 1000
    };
    let past: Vec<PastReview> = history
        .iter()
        .filter_map(|r| {
            Some(PastReview {
                at: r.at,
                rating: Rating::from_u8(r.ease)?,
            })
        })
        .collect();
    let memory = match c.fsrs {
        Some((stability, difficulty)) => Some(Memory {
            stability,
            difficulty,
            stability_fast: stability,
        }),
        None => scheduler.memory_from_history(&past)?,
    };
    let interval = c.interval_days.max(0);
    let last_review = past
        .last()
        .map(|r| r.at)
        .or(Some(due - interval.max(1) * DAY));
    Ok(Some(match memory {
        Some(memory) => Schedule {
            state,
            due,
            memory: Some(memory),
            reps: c.reps,
            lapses: c.lapses,
            last_review,
        },
        None => {
            let mut s = scheduler.from_sm2(
                c.factor.max(1300) as f32 / 1000.0,
                interval as u32,
                due,
                c.reps.max(1),
                c.lapses,
                now,
            )?;
            s.state = state;
            s
        }
    }))
}
