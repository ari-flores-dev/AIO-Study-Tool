//! Offline text recognition with [ocrs](https://github.com/robertknight/ocrs), a pure Rust
//! engine, so it builds on every platform with no system libraries. It reads printed Latin
//! script (English, Spanish, French, German, Italian); other scripts are read by
//! [`crate::paddle`] on the same engine. Handwriting and diagrams go to the AI vision path
//! when AI is on (milestone 5).
//!
//! The two model files ship with the app (see `scripts/fetch-ocr-models.sh`) and load on
//! first use.

use std::path::Path;

use image::DynamicImage;
use ocrs::{ImageSource, OcrEngine, OcrEngineParams, TextItem as _};
use rten::Model;

use crate::{ImportError, Result, TextItem};

pub const DETECTION_MODEL: &str = "text-detection.onnx";
pub const RECOGNITION_MODEL: &str = "text-recognition.onnx";

pub struct Ocr {
    engine: OcrEngine,
}

impl Ocr {
    /// Load the models from `dir`.
    pub fn load(dir: &Path) -> Result<Ocr> {
        let read = |name: &str| {
            std::fs::read(dir.join(name)).map_err(|e| {
                ImportError::Ocr(format!(
                    "the text recognition model {name} couldn't be loaded ({e})"
                ))
            })
        };
        Ocr::from_bytes(read(DETECTION_MODEL)?, read(RECOGNITION_MODEL)?)
    }

    /// Load from the two model files' bytes (for platforms where bundled files aren't
    /// plain files, such as Android assets).
    pub fn from_bytes(detection: Vec<u8>, recognition: Vec<u8>) -> Result<Ocr> {
        let load = |name: &str, bytes| {
            Model::load(bytes).map_err(|e| {
                ImportError::Ocr(format!(
                    "the text recognition model {name} couldn't be loaded ({e})"
                ))
            })
        };
        let engine = OcrEngine::new(OcrEngineParams {
            detection_model: Some(load(DETECTION_MODEL, detection)?),
            recognition_model: Some(load(RECOGNITION_MODEL, recognition)?),
            ..Default::default()
        })
        .map_err(|e| ImportError::Ocr(e.to_string()))?;
        Ok(Ocr { engine })
    }

    /// Recognise the text lines in an image, with their boxes in pixels.
    pub fn read(&self, img: &DynamicImage) -> Result<Vec<TextItem>> {
        let err = |e: ocrs::OcrError| ImportError::Ocr(e.to_string());
        let rgb = img.to_rgb8();
        let source = ImageSource::from_bytes(rgb.as_raw(), rgb.dimensions())
            .map_err(|e| ImportError::Ocr(e.to_string()))?;
        let input = self.engine.prepare_input(source).map_err(err)?;
        let words = self.engine.detect_words(&input).map_err(err)?;
        let lines = self.engine.find_text_lines(&input, &words);
        let texts = self.engine.recognize_text(&input, &lines).map_err(err)?;
        let mut out = Vec::new();
        for line in texts.into_iter().flatten() {
            // Each word keeps its own box, so table columns stay apart.
            for word in line.words() {
                let r = word.bounding_rect();
                let text = word.to_string();
                if text.trim().is_empty() {
                    continue;
                }
                out.push(TextItem {
                    text,
                    x: r.left() as f32,
                    y: r.top() as f32,
                    w: r.width() as f32,
                    h: r.height() as f32,
                });
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::propose;

    /// Runs when the models have been fetched (`scripts/fetch-ocr-models.sh`; CI always
    /// does). Reads a picture of typed notes and proposes cards from it.
    #[test]
    fn reads_typed_notes() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../app/src-tauri/resources/ocr");
        if !dir.join(DETECTION_MODEL).exists() {
            eprintln!("OCR models not fetched; skipping");
            return;
        }
        let ocr = Ocr::load(&dir).unwrap();
        let bytes = include_bytes!("../tests/fixtures/notes.png");
        let img = crate::photo::load(bytes).unwrap();
        let items = ocr.read(&img).unwrap();
        let lines = propose::lines(&items);
        let text: Vec<String> = lines.iter().map(|l| l.text()).collect();
        assert_eq!(text.len(), 5, "{text:?}");
        assert!(text[1].contains("Mitochondria"), "{text:?}");
        let drafts = propose::propose(&lines);
        let fronts: Vec<String> = drafts
            .iter()
            .map(|d| study_core::plain_text(&d.front))
            .collect();
        assert!(fronts.iter().any(|f| f == "Mitochondria"), "{fronts:?}");
        assert!(
            fronts.iter().any(|f| f.contains("unwinds DNA")),
            "{fronts:?}"
        );
    }
}
