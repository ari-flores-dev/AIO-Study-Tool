//! Import commands. Parsing lives in `study-import`, saving in `study-storage`; this wires
//! them to the UI.
//!
//! PDFs are read in the webview with pdf.js (text with positions, and page images for
//! scanned pages), which needs no native library on any platform. Each page then comes
//! here: text pages are turned into draft cards directly, scanned pages and photos go
//! through offline OCR first. Drafts wait in an import job until the user saves them.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use study_core::Language;
use study_import::delimited::{self, ColumnMap, DelimitedOptions};
use study_import::figures::{self, FoundFigure};
use study_import::paddle::{self, Script};
use study_import::{Draft, TextItem, ocr::Ocr, photo, propose};
use study_storage::{AnkiReport, ImportJob, ImportPage, JobSummary, MediaInfo};
use tauri::AppHandle;
use tauri::ipc::{InvokeBody, Request, Response};

use crate::{AppState, CmdResult, now_ms, percent_decode, picked, with_col};

/// Largest text file read for CSV / Quizlet import.
const MAX_TEXT_BYTES: u64 = 20 * 1024 * 1024;
/// Largest Anki package accepted.
const MAX_APKG_BYTES: u64 = 2 * 1024 * 1024 * 1024;

/// The OCR engines, each loaded on first use from the app's bundled models: ocrs for Latin
/// script, and PaddleOCR's shared line finder plus one reader per other script.
#[derive(Clone)]
pub struct OcrState {
    app: AppHandle,
    dir: PathBuf,
    latin: Arc<Mutex<Option<Arc<Ocr>>>>,
    detector: Arc<Mutex<Option<Arc<paddle::Detector>>>>,
    readers: Arc<Mutex<HashMap<Script, Arc<paddle::Recognizer>>>>,
}

impl OcrState {
    pub fn new(app: AppHandle, dir: PathBuf) -> Self {
        OcrState {
            app,
            dir,
            latin: Arc::default(),
            detector: Arc::default(),
            readers: Arc::default(),
        }
    }

    /// A model file's bytes. Every model is read through here, so a platform whose bundled
    /// files aren't plain files (Android assets) only needs to change this.
    ///
    /// On Android the models are assets inside the APK, with no plain path; the fs plugin
    /// reads those as well as ordinary files.
    fn read_model(&self, name: &str) -> CmdResult<Vec<u8>> {
        use tauri_plugin_fs::FsExt;
        self.app
            .fs()
            .read(self.dir.join(name))
            .map_err(|e| format!("the text recognition model {name} couldn't be loaded ({e})"))
    }

    fn has_model(&self, name: &str) -> bool {
        if cfg!(target_os = "android") {
            // Assets can't be checked with `exists`; a model is there if the build bundled it.
            let target = format!("ocr/{name}");
            return match &self.app.config().bundle.resources {
                Some(tauri::utils::config::BundleResources::Map(map)) => {
                    map.values().any(|t| *t == target)
                }
                _ => false,
            };
        }
        self.dir.join(name).exists()
    }

    fn latin(&self) -> CmdResult<Arc<Ocr>> {
        let mut slot = self.latin.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(e) = slot.as_ref() {
            return Ok(e.clone());
        }
        let e = Arc::new(
            Ocr::from_bytes(
                self.read_model(study_import::ocr::DETECTION_MODEL)?,
                self.read_model(study_import::ocr::RECOGNITION_MODEL)?,
            )
            .map_err(|e| e.to_string())?,
        );
        *slot = Some(e.clone());
        Ok(e)
    }

    fn script(
        &self,
        script: Script,
    ) -> CmdResult<(Arc<paddle::Detector>, Arc<paddle::Recognizer>)> {
        let det = {
            let mut slot = self.detector.lock().unwrap_or_else(|p| p.into_inner());
            match slot.as_ref() {
                Some(d) => d.clone(),
                None => {
                    let d = Arc::new(
                        paddle::Detector::from_bytes(self.read_model(paddle::DETECTION_MODEL)?)
                            .map_err(|e| e.to_string())?,
                    );
                    *slot = Some(d.clone());
                    d
                }
            }
        };
        let mut readers = self.readers.lock().unwrap_or_else(|p| p.into_inner());
        let rec = match readers.get(&script) {
            Some(r) => r.clone(),
            None => {
                let r = Arc::new(
                    paddle::Recognizer::from_bytes(self.read_model(script.model_file())?, script)
                        .map_err(|e| e.to_string())?,
                );
                readers.insert(script, r.clone());
                r
            }
        };
        Ok((det, rec))
    }

    /// Whether text in `language` (Latin script when `None`) can be read in this build.
    fn available(&self, language: Option<Language>) -> bool {
        match language.and_then(Script::for_language) {
            None => self.has_model(study_import::ocr::DETECTION_MODEL),
            Some(s) => self.has_model(paddle::DETECTION_MODEL) && self.has_model(s.model_file()),
        }
    }

    /// Read the text of a page or photo written in `language` (Latin script when `None`).
    fn read(
        &self,
        img: &image::DynamicImage,
        language: Option<Language>,
    ) -> CmdResult<Vec<TextItem>> {
        match language.and_then(Script::for_language) {
            None => self.latin()?.read(img).map_err(|e| e.to_string()),
            Some(s) => {
                let (det, rec) = self.script(s)?;
                paddle::read(&det, &rec, img).map_err(|e| e.to_string())
            }
        }
    }
}

pub(crate) fn header(req: &Request<'_>, name: &str) -> Option<String> {
    req.headers()
        .get(name)
        .and_then(|v| v.to_str().ok())
        .map(percent_decode)
}

pub(crate) fn raw_body(req: &Request<'_>) -> CmdResult<Vec<u8>> {
    match req.body() {
        InvokeBody::Raw(b) => Ok(b.clone()),
        _ => Err("expected the file as raw bytes".into()),
    }
}

// ---- CSV and Quizlet ----------------------------------------------------------------------

#[tauri::command]
pub async fn read_text_file(app: AppHandle, path: String) -> CmdResult<String> {
    tauri::async_runtime::spawn_blocking(move || {
        let bytes = picked::read(
            &app,
            &path,
            MAX_TEXT_BYTES,
            "this file is too large to import as text (limit 20 MB)",
        )?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Largest PDF or photo read for import.
const MAX_FILE_BYTES: u64 = 500 * 1024 * 1024;

/// A file the user picked, as raw bytes (PDFs and photos for import).
#[tauri::command]
pub async fn read_file_bytes(app: AppHandle, path: String) -> CmdResult<Response> {
    tauri::async_runtime::spawn_blocking(move || {
        let bytes = picked::read(
            &app,
            &path,
            MAX_FILE_BYTES,
            "this file is too large to import (limit 500 MB)",
        )?;
        Ok(Response::new(bytes))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn sniff_text(text: String) -> DelimitedOptions {
    delimited::sniff(&text)
}

#[derive(Serialize)]
pub struct TextPreview {
    header: Option<Vec<String>>,
    /// The first rows, for the preview table.
    rows: Vec<Vec<String>>,
    total: usize,
    columns: usize,
}

#[tauri::command]
pub fn preview_text(text: String, options: DelimitedOptions) -> TextPreview {
    let (header, rows) = delimited::parse(&text, &options);
    let columns = rows
        .iter()
        .map(Vec::len)
        .chain(header.iter().map(Vec::len))
        .max()
        .unwrap_or(0);
    TextPreview {
        header,
        total: rows.len(),
        rows: rows.into_iter().take(50).collect(),
        columns,
    }
}

/// Turn CSV or Quizlet text into an import job with one draft per row.
#[tauri::command]
pub async fn import_text(
    kind: String,
    name: String,
    text: String,
    options: DelimitedOptions,
    map: ColumnMap,
    state: tauri::State<'_, AppState>,
) -> CmdResult<ImportJob> {
    let kind = if kind == "quizlet" { "quizlet" } else { "csv" }.to_string();
    with_col(&state, move |c| {
        let (_, rows) = delimited::parse(&text, &options);
        let mut job = c.create_import_job(&kind, &name, now_ms())?;
        job.data.drafts = delimited::to_drafts(&rows, &map, &format!("{kind}:{name}"));
        job.status = "ready".into();
        c.save_import_job(&job, now_ms())?;
        Ok(job)
    })
    .await
}

// ---- Anki ---------------------------------------------------------------------------------

#[tauri::command]
pub async fn import_anki(
    app: AppHandle,
    path: String,
    state: tauri::State<'_, AppState>,
) -> CmdResult<AnkiReport> {
    let pkg = tauri::async_runtime::spawn_blocking(move || {
        let bytes = picked::read(
            &app,
            &path,
            MAX_APKG_BYTES,
            "this package is too large (limit 2 GB)",
        )?;
        study_import::anki::read_package(&bytes).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())??;
    with_col(&state, move |c| c.import_anki(&pkg, now_ms())).await
}

// ---- PDF and photos -----------------------------------------------------------------------

#[tauri::command]
pub async fn create_import_job(
    kind: String,
    name: String,
    state: tauri::State<'_, AppState>,
) -> CmdResult<ImportJob> {
    with_col(&state, move |c| c.create_import_job(&kind, &name, now_ms())).await
}

/// Keep the original PDF with the job, so its pages can be shown again for cropping.
/// Raw body; the job id in the `x-job-id` header.
#[tauri::command]
pub async fn save_job_source(
    request: Request<'_>,
    state: tauri::State<'_, AppState>,
) -> CmdResult<()> {
    let bytes = raw_body(&request)?;
    let job_id = header(&request, "x-job-id").ok_or("missing job")?;
    let page_count: u32 = header(&request, "x-page-count")
        .and_then(|p| p.parse().ok())
        .unwrap_or(0);
    with_col(&state, move |c| {
        let dir = c.job_dir(&job_id)?;
        std::fs::write(dir.join("source.pdf"), &bytes)?;
        let mut job = c.import_job(&job_id)?;
        job.data.source_file = Some("source.pdf".into());
        job.data.page_count = page_count;
        c.save_import_job(&job, now_ms())
    })
    .await
}

/// A file from a job folder, as raw bytes (used to reopen the PDF).
#[tauri::command]
pub async fn job_file(
    job_id: String,
    name: String,
    state: tauri::State<'_, AppState>,
) -> CmdResult<Response> {
    let path = with_col(&state, move |c| {
        c.job_file(&job_id, &name)
            .ok_or(study_storage::StorageError::NotFound("file"))
    })
    .await?;
    let bytes = tauri::async_runtime::spawn_blocking(move || std::fs::read(path))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;
    Ok(Response::new(bytes))
}

fn add_page(
    job: &mut ImportJob,
    number: u32,
    items: &[TextItem],
    image: Option<String>,
    ocr: bool,
    figures: Vec<FoundFigure>,
) -> usize {
    let lines = propose::lines(items);
    let text = lines
        .iter()
        .map(|l| l.text())
        .collect::<Vec<_>>()
        .join("\n");
    let mut drafts = propose::propose(&lines);
    let source = format!("{}:{}#page={number}", job.kind, job.name);
    for d in &mut drafts {
        d.page = Some(number);
        d.source = Some(source.clone());
    }
    let n = drafts.len();
    job.data.pages.retain(|p| p.number != number);
    job.data.pages.push(ImportPage {
        number,
        image,
        text,
        ocr,
        figures,
    });
    job.data.pages.sort_by_key(|p| p.number);
    job.data.drafts.retain(|d| d.page != Some(number));
    job.data.drafts.extend(drafts);
    job.data.drafts.sort_by_key(|d| d.page.unwrap_or(0));
    n
}

/// A PDF page with a text layer: its text runs with positions, from pdf.js, and the boxes
/// of the images drawn on it (`images`, same units; the page is `width` × `height`).
#[tauri::command]
pub async fn add_pdf_page(
    job_id: String,
    number: u32,
    items: Vec<TextItem>,
    images: Option<Vec<TextItem>>,
    width: Option<f32>,
    height: Option<f32>,
    state: tauri::State<'_, AppState>,
) -> CmdResult<usize> {
    let found = match (images, width, height) {
        (Some(b), Some(w), Some(h)) => figures::from_boxes(&b, &items, w, h),
        _ => Vec::new(),
    };
    with_col(&state, move |c| {
        let mut job = c.import_job(&job_id)?;
        let n = add_page(&mut job, number, &items, None, false, found);
        c.save_import_job(&job, now_ms())?;
        Ok(n)
    })
    .await
}

#[derive(Serialize)]
pub struct PageResult {
    number: u32,
    drafts: usize,
    /// Characters of text found; zero means nothing readable on the page.
    chars: usize,
}

/// A photo, or a scanned PDF page rendered to an image: saved without metadata, read with
/// OCR, and turned into drafts. Raw body; `x-job-id` header, `x-page` (from 1) for a PDF
/// page (photos are numbered after the last page), and `x-language` (a language code such
/// as `ja`) when the text isn't in Latin script.
#[tauri::command]
pub async fn add_image_page(
    request: Request<'_>,
    state: tauri::State<'_, AppState>,
) -> CmdResult<PageResult> {
    let bytes = raw_body(&request)?;
    let job_id = header(&request, "x-job-id").ok_or("missing job")?;
    let page: Option<u32> = header(&request, "x-page").and_then(|p| p.parse().ok());
    let language: Option<Language> = header(&request, "x-language")
        .filter(|l| !l.is_empty())
        .map(|l| serde_json::from_value(serde_json::Value::String(l)))
        .transpose()
        .map_err(|_| "unknown text language")?;
    let ocr = state.ocr.clone();

    // Decode and recognise outside the collection lock: OCR takes a few seconds.
    let (jpeg, items, found) = tauri::async_runtime::spawn_blocking(move || -> CmdResult<_> {
        let img = photo::load(&bytes).map_err(|e| {
            format!("{e}. Photos must be JPEG, PNG, WebP, GIF or BMP (iPhone HEIC photos need converting first).")
        })?;
        let jpeg = photo::to_jpeg(&img).map_err(|e| e.to_string())?;
        let items = if ocr.available(language) {
            ocr.read(&img, language)?
        } else {
            Vec::new()
        };
        // Pictures on the page, found around the text OCR read.
        let found = figures::detect(&img, &items);
        Ok((jpeg, items, found))
    })
    .await
    .map_err(|e| e.to_string())??;

    with_col(&state, move |c| {
        let mut job = c.import_job(&job_id)?;
        let number =
            page.unwrap_or_else(|| job.data.pages.iter().map(|p| p.number).max().unwrap_or(0) + 1);
        let name = format!("page-{number:04}.jpg");
        std::fs::write(c.job_dir(&job_id)?.join(&name), &jpeg)?;
        let chars = items.iter().map(|i| i.text.chars().count()).sum();
        let drafts = add_page(&mut job, number, &items, Some(name), true, found);
        if page.is_none() {
            job.data.page_count = job.data.page_count.max(number);
        }
        c.save_import_job(&job, now_ms())?;
        Ok(PageResult {
            number,
            drafts,
            chars,
        })
    })
    .await
}

#[tauri::command]
pub async fn finish_import_job(
    job_id: String,
    state: tauri::State<'_, AppState>,
) -> CmdResult<ImportJob> {
    with_col(&state, move |c| {
        let mut job = c.import_job(&job_id)?;
        job.status = "ready".into();
        c.save_import_job(&job, now_ms())?;
        Ok(job)
    })
    .await
}

/// Whether text recognition is installed for Latin script, or for `language` if given.
#[tauri::command]
pub fn ocr_available(language: Option<Language>, state: tauri::State<'_, AppState>) -> bool {
    state.ocr.available(language)
}

// ---- review screen ------------------------------------------------------------------------

#[tauri::command]
pub async fn list_import_jobs(state: tauri::State<'_, AppState>) -> CmdResult<Vec<JobSummary>> {
    with_col(&state, |c| c.import_jobs()).await
}

#[tauri::command]
pub async fn get_import_job(
    job_id: String,
    state: tauri::State<'_, AppState>,
) -> CmdResult<ImportJob> {
    with_col(&state, move |c| c.import_job(&job_id)).await
}

/// Save the drafts after the user edits them on the review screen.
#[tauri::command]
pub async fn save_job_drafts(
    job_id: String,
    drafts: Vec<Draft>,
    state: tauri::State<'_, AppState>,
) -> CmdResult<()> {
    with_col(&state, move |c| {
        let mut job = c.import_job(&job_id)?;
        job.data.drafts = drafts;
        c.save_import_job(&job, now_ms())
    })
    .await
}

#[tauri::command]
pub async fn delete_import_job(job_id: String, state: tauri::State<'_, AppState>) -> CmdResult<()> {
    with_col(&state, move |c| c.delete_import_job(&job_id)).await
}

#[derive(Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum Target {
    Existing(String),
    New(String),
}

#[derive(Serialize)]
pub struct CommitResult {
    pub deck_id: String,
    pub notes: u32,
}

/// Save the ticked drafts as notes, then delete the job.
#[tauri::command]
pub async fn commit_import(
    job_id: String,
    target: Target,
    note_type_id: String,
    drafts: Vec<Draft>,
    state: tauri::State<'_, AppState>,
) -> CmdResult<CommitResult> {
    with_col(&state, move |c| {
        let deck_id = match target {
            Target::Existing(id) => id,
            Target::New(name) => c.create_deck(&name, now_ms())?.id,
        };
        let notes = c.add_drafts(&deck_id, &note_type_id, &drafts, now_ms())?;
        c.delete_import_job(&job_id)?;
        Ok(CommitResult { deck_id, notes })
    })
    .await
}

/// Add a job's page image (photo or scan) to the media store, so a card side can show a
/// cropped part of it.
#[tauri::command]
pub async fn use_job_image(
    job_id: String,
    name: String,
    state: tauri::State<'_, AppState>,
) -> CmdResult<MediaInfo> {
    with_col(&state, move |c| {
        let path = c
            .job_file(&job_id, &name)
            .ok_or(study_storage::StorageError::NotFound("page image"))?;
        let bytes = std::fs::read(path)?;
        c.add_media(&bytes, Some(&name), now_ms())
    })
    .await
}
