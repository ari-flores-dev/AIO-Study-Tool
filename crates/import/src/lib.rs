//! Turning outside material into cards. Every importer here only parses: it takes bytes or
//! text and returns drafts or a parsed package, and the storage crate writes what the user
//! accepts. Imports never write cards directly.
//!
//! - [`delimited`]: CSV and Quizlet's text export, with any separators.
//! - [`anki`]: Anki `.apkg` / `.colpkg` packages, including review history.
//! - [`propose`]: draft cards from page text (PDF text layers or OCR) using simple patterns
//!   such as `term: definition`, Q/A lines and two-column tables.
//! - [`ocr`]: offline text recognition with ocrs, a pure Rust engine (Latin script).
//! - [`paddle`]: offline text recognition for Chinese, Japanese, Korean, Arabic, Hindi and
//!   Russian, with PaddleOCR models on the same engine.
//! - [`photo`]: loading photos the right way up, without their location metadata.
//! - [`html`]: Anki-style field HTML to card blocks.
//! - [`figures`]: pictures on a page (diagrams, photos, tables) with their captions, so they
//!   can go on cards and lessons.

pub mod anki;
pub mod delimited;
pub mod figures;
pub mod html;
pub mod ocr;
pub mod paddle;
pub mod photo;
pub mod propose;

use serde::{Deserialize, Serialize};
use study_core::Side;

#[derive(Debug, thiserror::Error)]
pub enum ImportError {
    #[error("this file isn't a valid {0}")]
    BadFile(&'static str),
    #[error("couldn't read the package: {0}")]
    Zip(#[from] zip::result::ZipError),
    #[error("couldn't read the deck database: {0}")]
    Sql(#[from] rusqlite::Error),
    #[error("file error: {0}")]
    Io(#[from] std::io::Error),
    #[error("couldn't read the image: {0}")]
    Image(#[from] image::ImageError),
    #[error("text recognition failed: {0}")]
    Ocr(String),
    #[error("this Anki package was made by a newer Anki that this app can't read yet")]
    AnkiTooNew,
}

pub type Result<T> = std::result::Result<T, ImportError>;

/// A run of text on a page with its box, in page units (PDF points or image pixels).
/// `y` grows downwards.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TextItem {
    pub text: String,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// A proposed card, waiting on the review screen until the user accepts it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Draft {
    pub id: String,
    pub front: Side,
    pub back: Side,
    #[serde(default)]
    pub tags: Vec<String>,
    /// Where it came from, e.g. `pdf:Lecture 3.pdf#page=4`.
    #[serde(default)]
    pub source: Option<String>,
    /// Page number (from 1) in the import it came from, if any.
    #[serde(default)]
    pub page: Option<u32>,
    /// Unticked drafts are kept on the review screen but not saved.
    #[serde(default = "yes")]
    pub include: bool,
}

fn yes() -> bool {
    true
}

impl Draft {
    pub fn text(front: impl Into<String>, back: impl Into<String>) -> Self {
        Draft {
            id: study_core::new_id(),
            front: text_side(front.into()),
            back: text_side(back.into()),
            tags: Vec::new(),
            source: None,
            page: None,
            include: true,
        }
    }
}

fn text_side(s: String) -> Side {
    let s = s.trim().to_string();
    if s.is_empty() {
        Vec::new()
    } else {
        vec![study_core::Block::text(s)]
    }
}
