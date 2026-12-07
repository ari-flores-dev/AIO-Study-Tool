//! Imports waiting on the review screen. A job holds the pages read so far and the draft
//! cards proposed from them, so leaving the screen (or closing the app) loses nothing.
//! Files a job needs (the PDF, photos, scanned page images) live in
//! `collection/imports/<job id>/` and are deleted with the job.

use std::fs;
use std::path::PathBuf;

use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use study_core::{Millis, new_id};
use study_import::Draft;
use study_import::figures::FoundFigure;

use crate::{Collection, Result, StorageError};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ImportPage {
    /// From 1.
    pub number: u32,
    /// Image of the page in the job folder (photos and scanned pages), if any.
    #[serde(default)]
    pub image: Option<String>,
    #[serde(default)]
    pub text: String,
    /// True when the text came from OCR rather than a text layer.
    #[serde(default)]
    pub ocr: bool,
    /// Pictures found on the page (diagrams, photos, tables), suggested for cards and lessons.
    #[serde(default)]
    pub figures: Vec<FoundFigure>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ImportJobData {
    /// The original file in the job folder (e.g. `source.pdf`), if kept.
    #[serde(default)]
    pub source_file: Option<String>,
    #[serde(default)]
    pub page_count: u32,
    #[serde(default)]
    pub pages: Vec<ImportPage>,
    #[serde(default)]
    pub drafts: Vec<Draft>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ImportJob {
    pub id: String,
    pub kind: String,
    pub name: String,
    pub status: String,
    pub data: ImportJobData,
    pub created_at: Millis,
    pub updated_at: Millis,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct JobSummary {
    pub id: String,
    pub kind: String,
    pub name: String,
    pub status: String,
    pub drafts: usize,
    pub pages: usize,
    pub updated_at: Millis,
}

/// Job ids are ULIDs; checking keeps a request from reaching outside the imports folder.
pub fn is_job_id(id: &str) -> bool {
    id.len() == 26 && id.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// File names inside a job folder are made by the app: letters, digits, `-`, `_`, `.`.
pub fn is_job_file(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && !name.starts_with('.')
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

impl Collection {
    pub fn imports_dir(&self) -> PathBuf {
        self.dir.join("imports")
    }

    /// The folder for a job's files, created if needed.
    pub fn job_dir(&self, id: &str) -> Result<PathBuf> {
        if !is_job_id(id) {
            return Err(StorageError::NotFound("import"));
        }
        let d = self.imports_dir().join(id);
        fs::create_dir_all(&d)?;
        Ok(d)
    }

    /// Path of a file in a job folder, if the names are valid.
    pub fn job_file(&self, id: &str, name: &str) -> Option<PathBuf> {
        (is_job_id(id) && is_job_file(name)).then(|| self.imports_dir().join(id).join(name))
    }

    pub fn create_import_job(&self, kind: &str, name: &str, now: Millis) -> Result<ImportJob> {
        let job = ImportJob {
            id: new_id(),
            kind: kind.to_string(),
            name: name.chars().take(200).collect(),
            status: "reading".into(),
            data: ImportJobData::default(),
            created_at: now,
            updated_at: now,
        };
        self.conn.execute(
            "INSERT INTO import_jobs (id, kind, name, status, data, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6)",
            params![
                job.id,
                job.kind,
                job.name,
                job.status,
                serde_json::to_string(&job.data)?,
                now
            ],
        )?;
        Ok(job)
    }

    pub fn import_job(&self, id: &str) -> Result<ImportJob> {
        let row = self
            .conn
            .query_row(
                "SELECT id, kind, name, status, data, created_at, updated_at FROM import_jobs WHERE id = ?1",
                [id],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, String>(4)?,
                        r.get::<_, Millis>(5)?,
                        r.get::<_, Millis>(6)?,
                    ))
                },
            )
            .optional()?
            .ok_or(StorageError::NotFound("import"))?;
        Ok(ImportJob {
            id: row.0,
            kind: row.1,
            name: row.2,
            status: row.3,
            data: serde_json::from_str(&row.4)?,
            created_at: row.5,
            updated_at: row.6,
        })
    }

    pub fn save_import_job(&self, job: &ImportJob, now: Millis) -> Result<()> {
        let n = self.conn.execute(
            "UPDATE import_jobs SET name = ?2, status = ?3, data = ?4, updated_at = ?5 WHERE id = ?1",
            params![
                job.id,
                job.name,
                job.status,
                serde_json::to_string(&job.data)?,
                now
            ],
        )?;
        if n == 0 {
            return Err(StorageError::NotFound("import"));
        }
        Ok(())
    }

    /// Imports waiting for review, newest first.
    pub fn import_jobs(&self) -> Result<Vec<JobSummary>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id FROM import_jobs ORDER BY updated_at DESC")?;
        let ids: Vec<String> = stmt
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        ids.iter()
            .map(|id| {
                let j = self.import_job(id)?;
                Ok(JobSummary {
                    drafts: j.data.drafts.len(),
                    pages: j.data.pages.len(),
                    id: j.id,
                    kind: j.kind,
                    name: j.name,
                    status: j.status,
                    updated_at: j.updated_at,
                })
            })
            .collect()
    }

    /// Delete a job and its files.
    pub fn delete_import_job(&self, id: &str) -> Result<()> {
        self.conn
            .execute("DELETE FROM import_jobs WHERE id = ?1", [id])?;
        if is_job_id(id) {
            let d = self.imports_dir().join(id);
            if d.exists() {
                fs::remove_dir_all(d)?;
            }
        }
        Ok(())
    }
}
