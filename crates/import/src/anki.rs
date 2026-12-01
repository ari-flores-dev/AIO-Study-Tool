//! Anki packages (`.apkg` for decks, `.colpkg` for a whole collection).
//!
//! A package is a zip holding a SQLite database and media files. Three layouts exist:
//!
//! - `collection.anki2` / `collection.anki21`: plain SQLite, note types and decks as JSON in
//!   the `col` table, a `media` file mapping `"0"` to `"heart.jpg"`.
//! - `collection.anki21b` (Anki 2.1.50 and later): the database is zstd-compressed and uses
//!   separate `notetypes`, `fields`, `templates` and `decks` tables with protobuf configs;
//!   the `media` list is zstd-compressed protobuf and each media file is compressed too.
//!
//! Review history comes along in `revlog`, and Anki 23.10+ stores each card's FSRS memory
//! in `cards.data`, so schedules carry over.

use std::collections::HashMap;
use std::io::{Cursor, Read};

use rusqlite::{Connection, OptionalExtension};

use crate::{ImportError, Result};

#[derive(Debug, Clone, PartialEq)]
pub struct AnkiDeck {
    pub id: i64,
    /// Full name; sub-decks are written `Parent::Child`.
    pub name: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AnkiTemplate {
    pub name: String,
    pub qfmt: String,
    pub afmt: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AnkiNotetype {
    pub id: i64,
    pub name: String,
    pub cloze: bool,
    pub fields: Vec<String>,
    pub templates: Vec<AnkiTemplate>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AnkiNote {
    pub id: i64,
    pub guid: String,
    pub notetype_id: i64,
    /// Field contents (HTML), in the note type's field order.
    pub fields: Vec<String>,
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AnkiCard {
    pub id: i64,
    pub note_id: i64,
    pub deck_id: i64,
    pub ord: u32,
    /// 0 new, 1 learning, 2 review, 3 relearning.
    pub ctype: i64,
    /// -1 suspended, -2/-3 buried, otherwise like `ctype`.
    pub queue: i64,
    /// Review cards: days since the collection was created. Learning cards: a Unix time
    /// in seconds (or a day number for multi-day learning steps).
    pub due: i64,
    pub interval_days: i64,
    /// Ease in permille (2500 = 250%).
    pub factor: i64,
    pub reps: u32,
    pub lapses: u32,
    /// FSRS stability and difficulty, when Anki had FSRS on.
    pub fsrs: Option<(f32, f32)>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AnkiReview {
    pub card_id: i64,
    /// Milliseconds since the Unix epoch.
    pub at: i64,
    /// 1 again to 4 easy.
    pub ease: u8,
    /// 0 learn, 1 review, 2 relearn.
    pub kind: u8,
    pub taken_ms: i64,
}

#[derive(Debug, Default)]
pub struct AnkiPackage {
    /// Collection creation time, Unix seconds; review due days count from it.
    pub created_secs: i64,
    pub decks: Vec<AnkiDeck>,
    pub notetypes: Vec<AnkiNotetype>,
    pub notes: Vec<AnkiNote>,
    pub cards: Vec<AnkiCard>,
    /// Real answers only (manual reschedules and cram reviews are left out), oldest first.
    pub reviews: Vec<AnkiReview>,
    /// Media file name to bytes.
    pub media: HashMap<String, Vec<u8>>,
}

impl AnkiPackage {
    /// Fields a template shows: `(front, back)`, by name. For cloze types the front is the
    /// cloze field(s).
    pub fn template_fields(nt: &AnkiNotetype, t: &AnkiTemplate) -> (Vec<String>, Vec<String>) {
        let known = |n: &String| nt.fields.contains(n);
        let mut front: Vec<String> = field_refs(&t.qfmt).into_iter().filter(known).collect();
        if nt.cloze {
            let clozes: Vec<String> = cloze_refs(&t.qfmt).into_iter().filter(known).collect();
            if !clozes.is_empty() {
                front = clozes;
            }
        }
        if front.is_empty() {
            front = nt.fields.first().cloned().into_iter().collect();
        }
        let back = field_refs(&t.afmt)
            .into_iter()
            .filter(|n| known(n) && !front.contains(n))
            .collect();
        (front, back)
    }
}

/// Field names a template references, in order and without repeats. Skips special fields
/// (`FrontSide`, `Tags`...) and section tags (`{{#Field}}`), and strips filters
/// (`{{text:Field}}`, `{{type:Field}}`).
pub fn field_refs(template: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for tag in tags(template) {
        if tag.starts_with(['#', '^', '/', '!']) {
            continue;
        }
        let name = tag.rsplit(':').next().unwrap_or("").trim().to_string();
        let special = [
            "FrontSide",
            "Tags",
            "Deck",
            "Subdeck",
            "Card",
            "CardFlag",
            "Type",
            "CardID",
        ];
        if name.is_empty() || special.contains(&name.as_str()) || out.contains(&name) {
            continue;
        }
        out.push(name);
    }
    out
}

fn cloze_refs(template: &str) -> Vec<String> {
    tags(template)
        .into_iter()
        .filter(|t| t.split(':').any(|f| f.trim() == "cloze"))
        .filter_map(|t| t.rsplit(':').next().map(|n| n.trim().to_string()))
        .collect()
}

fn tags(template: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = template;
    while let Some(i) = rest.find("{{") {
        let after = &rest[i + 2..];
        let Some(end) = after.find("}}") else { break };
        out.push(after[..end].trim());
        rest = &after[end + 2..];
    }
    out
}

/// Read a package from its bytes.
pub fn read_package(bytes: &[u8]) -> Result<AnkiPackage> {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes))
        .map_err(|_| ImportError::BadFile("Anki package"))?;
    let names: Vec<String> = zip
        .file_names()
        .filter_map(|n| n.ok().map(|n| n.into_owned()))
        .collect();
    let has = |n: &str| names.iter().any(|x| x == n);

    let db = if has("collection.anki21b") {
        let raw = read_entry(&mut zip, "collection.anki21b")?;
        zstd_decode(&raw)?
    } else if has("collection.anki21") {
        read_entry(&mut zip, "collection.anki21")?
    } else if has("collection.anki2") {
        read_entry(&mut zip, "collection.anki2")?
    } else {
        return Err(ImportError::BadFile("Anki package"));
    };
    let conn = open_db(db)?;
    let mut pkg = read_collection(&conn)?;

    if has("media") {
        let raw = read_entry(&mut zip, "media")?;
        let list = media_list(&raw)?;
        for (index, name, compressed) in list {
            if !has(&index) {
                continue;
            }
            let mut data = read_entry(&mut zip, &index)?;
            if compressed {
                data = zstd_decode(&data)?;
            }
            pkg.media.insert(name, data);
        }
    }
    Ok(pkg)
}

fn read_entry<R: Read + std::io::Seek>(
    zip: &mut zip::ZipArchive<R>,
    name: &str,
) -> Result<Vec<u8>> {
    let mut f = zip.by_name(name)?;
    let mut out = Vec::with_capacity(f.size() as usize);
    f.read_to_end(&mut out)?;
    Ok(out)
}

fn zstd_decode(data: &[u8]) -> Result<Vec<u8>> {
    let mut dec = ruzstd::decoding::StreamingDecoder::new(Cursor::new(data))
        .map_err(|_| ImportError::BadFile("Anki package (compressed data)"))?;
    let mut out = Vec::new();
    dec.read_to_end(&mut out)?;
    Ok(out)
}

/// Open database bytes in memory, read only.
fn open_db(mut db: Vec<u8>) -> Result<Connection> {
    if db.len() < 100 || !db.starts_with(b"SQLite format 3\0") {
        return Err(ImportError::BadFile("Anki package (database)"));
    }
    // A database saved in WAL mode can't be opened from memory; mark it as a plain one.
    db[18] = 1;
    db[19] = 1;
    let mut conn = Connection::open_in_memory()?;
    let len = db.len();
    conn.deserialize_read_exact(rusqlite::MAIN_DB, Cursor::new(db), len, true)?;
    Ok(conn)
}

/// (index in the zip, real name, compressed?)
fn media_list(raw: &[u8]) -> Result<Vec<(String, String, bool)>> {
    if raw.is_empty() {
        return Ok(Vec::new());
    }
    if let Ok(map) = serde_json::from_slice::<HashMap<String, String>>(raw) {
        return Ok(map.into_iter().map(|(k, v)| (k, v, false)).collect());
    }
    // New format: zstd-compressed `MediaEntries { repeated MediaEntry entries = 1; }`
    // where `MediaEntry { string name = 1; uint32 size = 2; bytes sha1 = 3; }`, and the
    // file for entry i is stored as "i".
    let data = zstd_decode(raw)?;
    let mut out = Vec::new();
    for (i, entry) in proto::fields(&data)
        .into_iter()
        .filter(|f| f.0 == 1)
        .enumerate()
    {
        let proto::Value::Bytes(bytes) = entry.1 else {
            continue;
        };
        let name = proto::fields(bytes)
            .into_iter()
            .find_map(|(n, v)| match (n, v) {
                (1, proto::Value::Bytes(b)) => String::from_utf8(b.to_vec()).ok(),
                _ => None,
            });
        if let Some(name) = name {
            out.push((i.to_string(), name, true));
        }
    }
    Ok(out)
}

fn table_exists(conn: &Connection, name: &str) -> Result<bool> {
    Ok(conn
        .query_row(
            "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1",
            [name],
            |_| Ok(()),
        )
        .optional()?
        .is_some())
}

fn column_exists(conn: &Connection, table: &str, col: &str) -> Result<bool> {
    let mut stmt = conn.prepare(&format!("PRAGMA table_info({table})"))?;
    let cols: Vec<String> = stmt
        .query_map([], |r| r.get::<_, String>(1))?
        .collect::<std::result::Result<_, _>>()?;
    Ok(cols.iter().any(|c| c == col))
}

fn read_collection(conn: &Connection) -> Result<AnkiPackage> {
    let created_secs: i64 = conn.query_row("SELECT crt FROM col", [], |r| r.get(0))?;
    let modern = table_exists(conn, "notetypes")?;
    let (decks, notetypes) = if modern {
        (modern_decks(conn)?, modern_notetypes(conn)?)
    } else {
        legacy_decks_and_notetypes(conn)?
    };

    let mut notes = Vec::new();
    {
        let mut stmt = conn.prepare("SELECT id, guid, mid, flds, tags FROM notes ORDER BY id")?;
        let rows = stmt.query_map([], |r| {
            let flds: String = r.get(3)?;
            let tags: String = r.get(4)?;
            Ok(AnkiNote {
                id: r.get(0)?,
                guid: r.get(1)?,
                notetype_id: r.get(2)?,
                fields: flds.split('\x1f').map(str::to_string).collect(),
                tags: tags.split_whitespace().map(str::to_string).collect(),
            })
        })?;
        for n in rows {
            notes.push(n?);
        }
    }

    let has_data = column_exists(conn, "cards", "data")?;
    let mut cards = Vec::new();
    {
        let sql = format!(
            "SELECT id, nid, did, ord, type, queue, due, ivl, factor, reps, lapses, {} FROM cards ORDER BY id",
            if has_data { "data" } else { "''" }
        );
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map([], |r| {
            let data: String = r.get::<_, Option<String>>(11)?.unwrap_or_default();
            Ok(AnkiCard {
                id: r.get(0)?,
                note_id: r.get(1)?,
                deck_id: r.get(2)?,
                ord: r.get(3)?,
                ctype: r.get(4)?,
                queue: r.get(5)?,
                due: r.get(6)?,
                interval_days: r.get(7)?,
                factor: r.get(8)?,
                reps: r.get(9)?,
                lapses: r.get(10)?,
                fsrs: fsrs_memory(&data),
            })
        })?;
        for c in rows {
            cards.push(c?);
        }
    }

    let mut reviews = Vec::new();
    {
        let mut stmt = conn.prepare(
            "SELECT cid, id, ease, type, time FROM revlog
             WHERE ease BETWEEN 1 AND 4 AND type IN (0, 1, 2) ORDER BY id",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(AnkiReview {
                card_id: r.get(0)?,
                at: r.get(1)?,
                ease: r.get(2)?,
                kind: r.get(3)?,
                taken_ms: r.get(4)?,
            })
        })?;
        for rv in rows {
            reviews.push(rv?);
        }
    }

    Ok(AnkiPackage {
        created_secs,
        decks,
        notetypes,
        notes,
        cards,
        reviews,
        media: HashMap::new(),
    })
}

fn fsrs_memory(data: &str) -> Option<(f32, f32)> {
    let v: serde_json::Value = serde_json::from_str(data).ok()?;
    let s = v.get("s")?.as_f64()? as f32;
    let d = v.get("d")?.as_f64()? as f32;
    (s > 0.0 && (1.0..=10.0).contains(&d)).then_some((s, d))
}

fn legacy_decks_and_notetypes(conn: &Connection) -> Result<(Vec<AnkiDeck>, Vec<AnkiNotetype>)> {
    let (models, decks): (String, String) =
        conn.query_row("SELECT models, decks FROM col", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })?;
    let bad = |_| ImportError::BadFile("Anki package (note types)");
    let models: HashMap<String, serde_json::Value> = serde_json::from_str(&models).map_err(bad)?;
    let decks: HashMap<String, serde_json::Value> = serde_json::from_str(&decks).map_err(bad)?;

    let mut out_decks: Vec<AnkiDeck> = decks
        .values()
        .filter_map(|d| {
            Some(AnkiDeck {
                id: d.get("id")?.as_i64()?,
                name: d.get("name")?.as_str()?.to_string(),
            })
        })
        .collect();
    out_decks.sort_by_key(|d| d.id);

    let mut nts = Vec::new();
    for m in models.values() {
        let str_of = |v: &serde_json::Value, k: &str| {
            v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string()
        };
        let mut flds: Vec<(i64, String)> = m
            .get("flds")
            .and_then(|f| f.as_array())
            .map(|a| {
                a.iter()
                    .map(|f| {
                        (
                            f.get("ord").and_then(|o| o.as_i64()).unwrap_or(0),
                            str_of(f, "name"),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();
        flds.sort();
        let mut tmpls: Vec<(i64, AnkiTemplate)> = m
            .get("tmpls")
            .and_then(|f| f.as_array())
            .map(|a| {
                a.iter()
                    .map(|t| {
                        (
                            t.get("ord").and_then(|o| o.as_i64()).unwrap_or(0),
                            AnkiTemplate {
                                name: str_of(t, "name"),
                                qfmt: str_of(t, "qfmt"),
                                afmt: str_of(t, "afmt"),
                            },
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();
        tmpls.sort_by_key(|t| t.0);
        let id = m
            .get("id")
            .and_then(|i| {
                i.as_i64()
                    .or_else(|| i.as_str().and_then(|s| s.parse().ok()))
            })
            .ok_or(ImportError::BadFile("Anki package (note types)"))?;
        nts.push(AnkiNotetype {
            id,
            name: str_of(m, "name"),
            cloze: m.get("type").and_then(|t| t.as_i64()) == Some(1),
            fields: flds.into_iter().map(|f| f.1).collect(),
            templates: tmpls.into_iter().map(|t| t.1).collect(),
        });
    }
    nts.sort_by_key(|n| n.id);
    Ok((out_decks, nts))
}

fn modern_decks(conn: &Connection) -> Result<Vec<AnkiDeck>> {
    let mut stmt = conn.prepare("SELECT id, name FROM decks ORDER BY id")?;
    let rows = stmt.query_map([], |r| {
        let name: String = r.get(1)?;
        Ok(AnkiDeck {
            id: r.get(0)?,
            name: name.replace('\x1f', "::"),
        })
    })?;
    Ok(rows.collect::<std::result::Result<_, _>>()?)
}

fn modern_notetypes(conn: &Connection) -> Result<Vec<AnkiNotetype>> {
    let mut out = Vec::new();
    let mut stmt = conn.prepare("SELECT id, name, config FROM notetypes ORDER BY id")?;
    let types: Vec<(i64, String, Vec<u8>)> = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<std::result::Result<_, _>>()?;
    for (id, name, config) in types {
        // NotetypeConfig: kind = 1 (0 normal, 1 cloze).
        let cloze = proto::fields(&config)
            .into_iter()
            .any(|f| matches!(f, (1, proto::Value::Varint(1))));
        let mut fstmt = conn.prepare("SELECT name FROM fields WHERE ntid = ?1 ORDER BY ord")?;
        let fields: Vec<String> = fstmt
            .query_map([id], |r| r.get(0))?
            .collect::<std::result::Result<_, _>>()?;
        let mut tstmt =
            conn.prepare("SELECT name, config FROM templates WHERE ntid = ?1 ORDER BY ord")?;
        let templates: Vec<AnkiTemplate> = tstmt
            .query_map([id], |r| {
                let name: String = r.get(0)?;
                let config: Vec<u8> = r.get(1)?;
                Ok((name, config))
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?
            .into_iter()
            .map(|(name, config)| {
                // TemplateConfig: q_format = 1, a_format = 2.
                let mut t = AnkiTemplate {
                    name,
                    qfmt: String::new(),
                    afmt: String::new(),
                };
                for (n, v) in proto::fields(&config) {
                    if let proto::Value::Bytes(b) = v {
                        let s = String::from_utf8_lossy(b).into_owned();
                        match n {
                            1 => t.qfmt = s,
                            2 => t.afmt = s,
                            _ => {}
                        }
                    }
                }
                t
            })
            .collect();
        out.push(AnkiNotetype {
            id,
            name,
            cloze,
            fields,
            templates,
        });
    }
    Ok(out)
}

/// Just enough protobuf to read Anki's config blobs: top-level fields only.
mod proto {
    pub enum Value<'a> {
        Varint(u64),
        Bytes(&'a [u8]),
        Other,
    }

    fn varint(b: &[u8], i: &mut usize) -> Option<u64> {
        let mut out = 0u64;
        for shift in (0..64).step_by(7) {
            let byte = *b.get(*i)?;
            *i += 1;
            out |= u64::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                return Some(out);
            }
        }
        None
    }

    pub fn fields(b: &[u8]) -> Vec<(u64, Value<'_>)> {
        let mut out = Vec::new();
        let mut i = 0;
        while i < b.len() {
            let Some(key) = varint(b, &mut i) else { break };
            let (num, wire) = (key >> 3, key & 7);
            let v = match wire {
                0 => match varint(b, &mut i) {
                    Some(v) => Value::Varint(v),
                    None => break,
                },
                1 => {
                    i += 8;
                    Value::Other
                }
                2 => {
                    let Some(len) = varint(b, &mut i) else { break };
                    let end = i.saturating_add(len as usize);
                    if end > b.len() {
                        break;
                    }
                    let v = Value::Bytes(&b[i..end]);
                    i = end;
                    v
                }
                5 => {
                    i += 4;
                    Value::Other
                }
                _ => break,
            };
            out.push((num, v));
        }
        out
    }
}

#[cfg(test)]
pub(crate) mod tests;
