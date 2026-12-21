//! Study material for the AI tutor and lessons: an uploaded PDF or photos, kept after the
//! import so the tutor can teach from it; pictures cut from its pages; and the lesson units
//! made from it. Everything stays in the local collection. The original PDF is kept in
//! `collection/materials/<id>/` so pages can be shown again to cut more pictures.

use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;

use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use study_ai_api::{FigureRef, Subject};
use study_core::{Crop, Language, Millis, new_id};
use study_import::figures::cut_jpeg;
use study_lessons::context::PageText;
use study_lessons::{Picture, Unit};

use crate::jobs::{is_job_file, is_job_id};
use crate::{Collection, Result, StorageError};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MaterialPage {
    /// From 1.
    pub number: u32,
    /// How the learner and the tutor name it: "Page 3", "Photo 2".
    pub label: String,
    #[serde(default)]
    pub text: String,
    /// The page image in the media store (photos and scanned pages); PDF pages with a text
    /// layer are drawn from the PDF instead.
    #[serde(default)]
    pub image: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct MaterialData {
    #[serde(default)]
    pub pages: Vec<MaterialPage>,
    /// The original file in the material folder (`source.pdf`), if kept.
    #[serde(default)]
    pub source_file: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Material {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub subject: Subject,
    pub language: Option<Language>,
    pub data: MaterialData,
    pub created_at: Millis,
    pub updated_at: Millis,
}

impl Material {
    /// Pages as the tutor's context chooser wants them.
    pub fn page_texts(&self) -> Vec<PageText<'_>> {
        self.data
            .pages
            .iter()
            .map(|p| PageText {
                number: p.number,
                label: &p.label,
                text: &p.text,
            })
            .collect()
    }

    pub fn label(&self, page: u32) -> String {
        self.data
            .pages
            .iter()
            .find(|p| p.number == page)
            .map(|p| p.label.clone())
            .unwrap_or_else(|| format!("Page {page}"))
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MaterialSummary {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub subject: Subject,
    pub pages: usize,
    pub figures: u32,
    pub units: u32,
    pub updated_at: Millis,
}

/// A picture cut from a material page.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Figure {
    pub id: String,
    pub material_id: String,
    /// Short id for the tutor: figure 3 is `f3`.
    pub number: u32,
    pub page: Option<u32>,
    /// sha256 in the media store.
    pub media: String,
    pub caption: String,
    pub created_at: Millis,
}

impl Figure {
    pub fn ref_id(&self) -> String {
        format!("f{}", self.number)
    }

    pub fn picture(&self) -> Picture {
        Picture {
            media: self.media.clone(),
            caption: self.caption.clone(),
        }
    }
}

/// Figure ids the tutor knows, with captions and page labels, for an AI request.
pub fn figure_refs(material: &Material, figures: &[Figure]) -> Vec<FigureRef> {
    figures
        .iter()
        .map(|f| FigureRef {
            id: f.ref_id(),
            caption: f.caption.chars().take(300).collect(),
            label: f.page.map(|p| material.label(p)).unwrap_or_default(),
        })
        .collect()
}

/// `f3` → the picture, for turning a lesson plan into a unit.
pub fn pictures_by_ref(figures: &[Figure]) -> HashMap<String, Picture> {
    figures.iter().map(|f| (f.ref_id(), f.picture())).collect()
}

/// A picture found on a PDF page that the app still has to draw and cut out (the storage
/// layer can't render PDFs; pdf.js in the webview does).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PendingFigure {
    pub page: u32,
    pub crop: Crop,
    pub caption: String,
}

fn subject_str(s: Subject) -> &'static str {
    match s {
        Subject::General => "general",
        Subject::Language => "language",
        Subject::Science => "science",
        Subject::Medicine => "medicine",
    }
}

fn parse_subject(s: &str) -> Subject {
    match s {
        "language" => Subject::Language,
        "science" => Subject::Science,
        "medicine" => Subject::Medicine,
        _ => Subject::General,
    }
}

fn lang_str(l: Option<Language>) -> Option<String> {
    l.and_then(|l| serde_json::to_value(l).ok())
        .and_then(|v| v.as_str().map(str::to_string))
}

fn parse_lang(s: Option<String>) -> Option<Language> {
    s.and_then(|s| serde_json::from_value(serde_json::Value::String(s)).ok())
}

impl Collection {
    pub fn materials_dir(&self) -> PathBuf {
        self.dir.join("materials")
    }

    /// Path of a file in a material's folder, if the names are valid (ids are ULIDs).
    pub fn material_file(&self, id: &str, name: &str) -> Option<PathBuf> {
        (is_job_id(id) && is_job_file(name)).then(|| self.materials_dir().join(id).join(name))
    }

    /// Keep an import (PDF or photos) as study material. Page images move to the media
    /// store and the PDF to the material folder. Pictures found on photos and scanned pages
    /// are cut out here; those on PDF pages with a text layer are returned for the app to
    /// draw and add with [`Collection::add_figure`].
    pub fn material_from_job(
        &self,
        job_id: &str,
        subject: Subject,
        language: Option<Language>,
        now: Millis,
    ) -> Result<(Material, Vec<PendingFigure>)> {
        let job = self.import_job(job_id)?;
        if job
            .data
            .pages
            .iter()
            .all(|p| p.text.trim().is_empty() && p.image.is_none())
        {
            return Err(StorageError::NotFound("pages to study"));
        }
        let photos = job.kind == "photos";
        let mut pages = Vec::new();
        let mut cut = Vec::new();
        let mut pending = Vec::new();
        for p in &job.data.pages {
            let label = if photos {
                format!("Photo {}", p.number)
            } else {
                format!("Page {}", p.number)
            };
            let mut image = None;
            if let Some(name) = &p.image
                && let Some(path) = self.job_file(job_id, name)
                && let Ok(bytes) = fs::read(&path)
            {
                image = Some(self.add_media(&bytes, Some(name), now)?.sha256);
                for f in &p.figures {
                    match cut_jpeg(&bytes, f.crop) {
                        Ok(jpg) => cut.push((p.number, jpg, f.caption.clone())),
                        Err(e) => eprintln!("couldn't cut a picture from page {}: {e}", p.number),
                    }
                }
            } else {
                pending.extend(p.figures.iter().map(|f| PendingFigure {
                    page: p.number,
                    crop: f.crop,
                    caption: f.caption.clone(),
                }));
            }
            pages.push(MaterialPage {
                number: p.number,
                label,
                text: p.text.clone(),
                image,
            });
        }
        let id = new_id();
        let mut data = MaterialData {
            pages,
            source_file: None,
        };
        if let Some(src) = &job.data.source_file
            && let Some(path) = self.job_file(job_id, src)
            && path.is_file()
        {
            let dir = self.materials_dir().join(&id);
            fs::create_dir_all(&dir)?;
            fs::copy(&path, dir.join("source.pdf"))?;
            data.source_file = Some("source.pdf".into());
        }
        let material = Material {
            id,
            name: job.name.clone(),
            kind: job.kind.clone(),
            subject,
            language,
            data,
            created_at: now,
            updated_at: now,
        };
        self.conn.execute(
            "INSERT INTO materials (id, name, kind, subject, language, data, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7)",
            params![
                material.id,
                material.name,
                material.kind,
                subject_str(subject),
                lang_str(language),
                serde_json::to_string(&material.data)?,
                now
            ],
        )?;
        for (page, jpg, caption) in cut {
            self.add_figure(&material.id, Some(page), &jpg, &caption, now)?;
        }
        Ok((material, pending))
    }

    pub fn material(&self, id: &str) -> Result<Material> {
        let row = self
            .conn
            .query_row(
                "SELECT id, name, kind, subject, language, data, created_at, updated_at
                 FROM materials WHERE id = ?1 AND deleted_at IS NULL",
                [id],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, Option<String>>(4)?,
                        r.get::<_, String>(5)?,
                        r.get::<_, Millis>(6)?,
                        r.get::<_, Millis>(7)?,
                    ))
                },
            )
            .optional()?
            .ok_or(StorageError::NotFound("material"))?;
        Ok(Material {
            id: row.0,
            name: row.1,
            kind: row.2,
            subject: parse_subject(&row.3),
            language: parse_lang(row.4),
            data: serde_json::from_str(&row.5)?,
            created_at: row.6,
            updated_at: row.7,
        })
    }

    /// All materials, most recently used first.
    pub fn materials(&self) -> Result<Vec<MaterialSummary>> {
        let mut stmt = self.conn.prepare(
            "SELECT m.id, m.name, m.kind, m.subject, m.data, m.updated_at,
                (SELECT COUNT(*) FROM figures f WHERE f.material_id = m.id AND f.deleted_at IS NULL),
                (SELECT COUNT(*) FROM lesson_units u WHERE u.material_id = m.id AND u.deleted_at IS NULL)
             FROM materials m WHERE m.deleted_at IS NULL ORDER BY m.updated_at DESC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, Millis>(5)?,
                r.get::<_, u32>(6)?,
                r.get::<_, u32>(7)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (id, name, kind, subject, data, updated_at, figures, units) = row?;
            let data: MaterialData = serde_json::from_str(&data)?;
            out.push(MaterialSummary {
                id,
                name,
                kind,
                subject: parse_subject(&subject),
                pages: data.pages.len(),
                figures,
                units,
                updated_at,
            });
        }
        Ok(out)
    }

    /// Rename a material or change its subject or language.
    pub fn update_material(
        &self,
        id: &str,
        name: &str,
        subject: Subject,
        language: Option<Language>,
        now: Millis,
    ) -> Result<Material> {
        let name = name.trim();
        if name.is_empty() {
            return Err(StorageError::EmptyName);
        }
        let n = self.conn.execute(
            "UPDATE materials SET name = ?2, subject = ?3, language = ?4, updated_at = ?5
             WHERE id = ?1 AND deleted_at IS NULL",
            params![
                id,
                name.chars().take(200).collect::<String>(),
                subject_str(subject),
                lang_str(language),
                now
            ],
        )?;
        if n == 0 {
            return Err(StorageError::NotFound("material"));
        }
        self.material(id)
    }

    /// Mark a material as just used, so it sorts first.
    pub fn touch_material(&self, id: &str, now: Millis) -> Result<()> {
        self.conn.execute(
            "UPDATE materials SET updated_at = ?2 WHERE id = ?1",
            params![id, now],
        )?;
        Ok(())
    }

    /// Delete a material, its pictures and its lesson units, and its folder. Cards already
    /// saved to decks keep their pictures.
    pub fn delete_material(&self, id: &str, now: Millis) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        let n = tx.execute(
            "UPDATE materials SET deleted_at = ?2, data = '{}' WHERE id = ?1 AND deleted_at IS NULL",
            params![id, now],
        )?;
        if n == 0 {
            return Err(StorageError::NotFound("material"));
        }
        tx.execute(
            "UPDATE figures SET deleted_at = ?2 WHERE material_id = ?1 AND deleted_at IS NULL",
            params![id, now],
        )?;
        tx.execute(
            "UPDATE lesson_units SET deleted_at = ?2, data = '{}' WHERE material_id = ?1 AND deleted_at IS NULL",
            params![id, now],
        )?;
        tx.commit()?;
        if is_job_id(id) {
            let d = self.materials_dir().join(id);
            if d.exists() {
                fs::remove_dir_all(d)?;
            }
        }
        Ok(())
    }

    // ---- pictures ---------------------------------------------------------------------

    /// Add a picture (image bytes) to a material. It gets the next number.
    pub fn add_figure(
        &self,
        material_id: &str,
        page: Option<u32>,
        bytes: &[u8],
        caption: &str,
        now: Millis,
    ) -> Result<Figure> {
        self.material(material_id)?;
        let media = self.add_media(bytes, Some("figure.jpg"), now)?.sha256;
        let number: u32 = self.conn.query_row(
            "SELECT COALESCE(MAX(number), 0) + 1 FROM figures WHERE material_id = ?1",
            [material_id],
            |r| r.get(0),
        )?;
        let f = Figure {
            id: new_id(),
            material_id: material_id.to_string(),
            number,
            page,
            media,
            caption: caption.trim().chars().take(300).collect(),
            created_at: now,
        };
        self.conn.execute(
            "INSERT INTO figures (id, material_id, number, page, media, caption, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7)",
            params![f.id, f.material_id, f.number, f.page, f.media, f.caption, now],
        )?;
        Ok(f)
    }

    /// A material's pictures in page order.
    pub fn figures(&self, material_id: &str) -> Result<Vec<Figure>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, material_id, number, page, media, caption, created_at FROM figures
             WHERE material_id = ?1 AND deleted_at IS NULL ORDER BY COALESCE(page, 0), number",
        )?;
        let rows = stmt.query_map([material_id], |r| {
            Ok(Figure {
                id: r.get(0)?,
                material_id: r.get(1)?,
                number: r.get(2)?,
                page: r.get(3)?,
                media: r.get(4)?,
                caption: r.get(5)?,
                created_at: r.get(6)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn set_figure_caption(&self, id: &str, caption: &str, now: Millis) -> Result<()> {
        let n = self.conn.execute(
            "UPDATE figures SET caption = ?2, updated_at = ?3 WHERE id = ?1 AND deleted_at IS NULL",
            params![
                id,
                caption.trim().chars().take(300).collect::<String>(),
                now
            ],
        )?;
        if n == 0 {
            return Err(StorageError::NotFound("picture"));
        }
        Ok(())
    }

    /// Remove a picture from the material. Its number isn't reused, so older tutor answers
    /// never point at a different picture.
    pub fn delete_figure(&self, id: &str, now: Millis) -> Result<()> {
        self.conn.execute(
            "UPDATE figures SET deleted_at = ?2 WHERE id = ?1 AND deleted_at IS NULL",
            params![id, now],
        )?;
        Ok(())
    }

    // ---- lesson units -----------------------------------------------------------------

    /// Save a unit (new or changed).
    pub fn save_unit(&self, unit: &Unit) -> Result<()> {
        if let Some(m) = &unit.material_id {
            self.material(m)?;
        }
        self.conn.execute(
            "INSERT INTO lesson_units (id, material_id, title, data, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(id) DO UPDATE SET title = excluded.title, data = excluded.data,
                updated_at = excluded.updated_at, deleted_at = NULL",
            params![
                unit.id,
                unit.material_id,
                unit.title,
                serde_json::to_string(unit)?,
                unit.created_at,
                unit.updated_at
            ],
        )?;
        Ok(())
    }

    pub fn unit(&self, id: &str) -> Result<Unit> {
        let data: String = self
            .conn
            .query_row(
                "SELECT data FROM lesson_units WHERE id = ?1 AND deleted_at IS NULL",
                [id],
                |r| r.get(0),
            )
            .optional()?
            .ok_or(StorageError::NotFound("lesson unit"))?;
        Ok(serde_json::from_str(&data)?)
    }

    /// Units of a material (or every unit, with `None`), oldest first, as a path reads.
    pub fn units(&self, material_id: Option<&str>) -> Result<Vec<Unit>> {
        let mut stmt = self.conn.prepare(
            "SELECT data FROM lesson_units WHERE deleted_at IS NULL
               AND (?1 IS NULL OR material_id = ?1) ORDER BY created_at, id",
        )?;
        let rows = stmt.query_map([material_id], |r| r.get::<_, String>(0))?;
        rows.map(|d| Ok(serde_json::from_str(&d?)?)).collect()
    }

    pub fn delete_unit(&self, id: &str, now: Millis) -> Result<()> {
        self.conn.execute(
            "UPDATE lesson_units SET deleted_at = ?2, data = '{}' WHERE id = ?1 AND deleted_at IS NULL",
            params![id, now],
        )?;
        Ok(())
    }
}
