//! Import decks from the first prototype: one JSON file per deck, SM-2 schedules, sides
//! that are text or an image path relative to the deck file.

use std::path::Path;

use serde::{Deserialize, Serialize};
use study_core::{BASIC, Block, DAY, Fields, Millis};
use study_srs::Scheduler;

use crate::{Collection, Result};

#[derive(Deserialize)]
struct OldDeck {
    name: String,
    cards: Vec<OldCard>,
}

#[derive(Deserialize)]
struct OldCard {
    front: OldSide,
    back: OldSide,
    #[serde(default)]
    schedule: Option<OldSchedule>,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum OldSide {
    Text {
        text: String,
    },
    Image {
        path: String,
        caption: Option<String>,
    },
}

#[derive(Deserialize)]
struct OldSchedule {
    ease: f64,
    interval_days: u32,
    reps: u32,
    lapses: u32,
    due_day: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ImportReport {
    pub deck_id: String,
    pub deck_name: String,
    pub notes: u32,
    /// Image paths that could not be read; those sides keep a text placeholder.
    pub missing_images: Vec<String>,
}

pub(crate) fn import(col: &mut Collection, path: &Path, now: Millis) -> Result<ImportReport> {
    let old: OldDeck = serde_json::from_str(&std::fs::read_to_string(path)?)?;
    let base = path.parent().unwrap_or(Path::new("."));
    let deck = col.create_deck(&old.name, now)?;
    let scheduler = Scheduler::new(deck.settings.desired_retention);
    let mut missing = Vec::new();
    let mut notes = 0;

    for c in old.cards {
        let mut side = |s: OldSide| -> Result<Vec<Block>> {
            Ok(match s {
                OldSide::Text { text } => vec![Block::text(text)],
                OldSide::Image { path: p, caption } => match std::fs::read(base.join(&p)) {
                    Ok(bytes) => match col.add_media(&bytes, Some(&p), now) {
                        Ok(info) => vec![Block::Image {
                            media: info.sha256,
                            alt: caption,
                            crop: None,
                        }],
                        Err(_) => {
                            missing.push(p.clone());
                            placeholder(&p, caption)
                        }
                    },
                    Err(_) => {
                        missing.push(p.clone());
                        placeholder(&p, caption)
                    }
                },
            })
        };
        let mut fields = Fields::new();
        fields.insert("Front".into(), side(c.front)?);
        fields.insert("Back".into(), side(c.back)?);
        let note = match col.add_note(&deck.id, BASIC, fields, vec!["prototype".into()], None, now)
        {
            Ok(n) => n,
            Err(crate::StorageError::EmptyNote) => continue,
            Err(e) => return Err(e),
        };
        notes += 1;

        if let Some(s) = c.schedule {
            let due = if s.due_day == i64::MIN {
                now
            } else {
                s.due_day * DAY
            };
            let sched =
                scheduler.from_sm2(s.ease as f32, s.interval_days, due, s.reps, s.lapses, now)?;
            let card = &col.cards_of_note(&note.id)?[0];
            let tx = col.conn.transaction()?;
            Collection::set_schedule(&tx, &card.id, &sched, now)?;
            tx.commit()?;
        }
    }

    Ok(ImportReport {
        deck_id: deck.id,
        deck_name: deck.name,
        notes,
        missing_images: missing,
    })
}

fn placeholder(path: &str, caption: Option<String>) -> Vec<Block> {
    let mut text = format!("[image not found: {path}]");
    if let Some(c) = caption {
        text.push(' ');
        text.push_str(&c);
    }
    vec![Block::text(text)]
}
