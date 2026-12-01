//! Offline text recognition for scripts other than Latin: Chinese (Simplified and
//! Traditional), Japanese, Korean, Arabic, Devanagari (Hindi) and Cyrillic (Russian).
//!
//! It uses the PP-OCRv5 mobile models from PaddleOCR (Apache-2.0), converted to ONNX by the
//! RapidOCR project, and runs them with rten, the same pure Rust engine that runs ocrs. So
//! like the Latin path it needs no system libraries and builds for desktop, iOS and
//! Android. One detection model finds the lines of text; each script has its own
//! recognition model, loaded only when a page in that script is read. The models carry
//! their character lists inside the file, so there is nothing else to ship.
//!
//! The pipeline follows PaddleOCR's: a probability map of text pixels, boxes around
//! connected regions (turned to follow slightly tilted lines in photos), then each line
//! cropped to 48 pixels high and decoded with CTC. Vertical lines (tall boxes, as in
//! vertical Japanese) are turned so they read top to bottom.

use std::path::Path;

use image::{DynamicImage, RgbImage};
use rten::Model;
use rten_tensor::prelude::*;
use rten_tensor::{NdTensor, NdTensorView};
use study_core::Language;

use crate::{ImportError, Result, TextItem};

/// The shared line-finding model (`ch_PP-OCRv5_det_mobile`).
pub const DETECTION_MODEL: &str = "ppocr-det.onnx";

/// A writing system with its own recognition model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Script {
    /// Chinese (Simplified and Traditional) and Japanese, plus Latin letters and digits
    /// mixed in, as in most CJK study notes.
    Cjk,
    Korean,
    Arabic,
    /// Hindi and other languages written in Devanagari.
    Devanagari,
    /// Russian, Ukrainian and Belarusian.
    Cyrillic,
}

impl Script {
    pub const ALL: [Script; 5] = [
        Script::Cjk,
        Script::Korean,
        Script::Arabic,
        Script::Devanagari,
        Script::Cyrillic,
    ];

    /// The script for a language's text, or `None` for languages written in Latin script,
    /// which ocrs reads (see [`crate::ocr`]).
    pub fn for_language(language: Language) -> Option<Script> {
        use Language::*;
        match language {
            English | Spanish | French | German | Italian => None,
            Russian => Some(Script::Cyrillic),
            Arabic => Some(Script::Arabic),
            Hindi => Some(Script::Devanagari),
            Japanese | Mandarin | Cantonese => Some(Script::Cjk),
            Korean => Some(Script::Korean),
        }
    }

    /// The recognition model's file name.
    pub fn model_file(self) -> &'static str {
        match self {
            Script::Cjk => "ppocr-rec-cjk.onnx",
            Script::Korean => "ppocr-rec-korean.onnx",
            Script::Arabic => "ppocr-rec-arabic.onnx",
            Script::Devanagari => "ppocr-rec-devanagari.onnx",
            Script::Cyrillic => "ppocr-rec-cyrillic.onnx",
        }
    }

    /// Whether the recogniser returns characters in visual (left to right) order that
    /// need putting back in reading order.
    fn right_to_left(self) -> bool {
        self == Script::Arabic
    }
}

/// Finds lines of text in a page image.
pub struct Detector {
    model: Model,
}

/// Reads the text of one script from line images.
pub struct Recognizer {
    model: Model,
    /// Output class `i` is `chars[i]`; class 0 is the CTC blank.
    chars: Vec<String>,
    script: Script,
}

/// A found line: a (possibly tilted) rectangle in page pixels. `u` runs along the text in
/// reading direction and `v` across it, top to bottom of the glyphs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LineBox {
    pub cx: f32,
    pub cy: f32,
    pub u: (f32, f32),
    pub len: f32,
    pub thick: f32,
}

impl LineBox {
    fn v(&self) -> (f32, f32) {
        (-self.u.1, self.u.0)
    }

    /// The upright rectangle that holds the box: (x, y, w, h).
    pub fn bounds(&self) -> (f32, f32, f32, f32) {
        let (ux, uy) = self.u;
        let (vx, vy) = self.v();
        let hw = (ux * self.len / 2.0).abs() + (vx * self.thick / 2.0).abs();
        let hh = (uy * self.len / 2.0).abs() + (vy * self.thick / 2.0).abs();
        (self.cx - hw, self.cy - hh, 2.0 * hw, 2.0 * hh)
    }

    pub fn vertical(&self) -> bool {
        self.u.1.abs() > self.u.0.abs()
    }
}

fn load_err(name: &str, e: impl std::fmt::Display) -> ImportError {
    ImportError::Ocr(format!(
        "the text recognition model {name} couldn't be loaded ({e})"
    ))
}

fn run_err(e: impl std::fmt::Display) -> ImportError {
    ImportError::Ocr(e.to_string())
}

// ---- detection ---------------------------------------------------------------------------

/// Longest side of the image the detector sees. Text smaller than about 8 pixels high at
/// this size is missed; a phone photo of a page or a PDF page at 1800 pixels is fine.
const DET_MAX_SIDE: u32 = 1600;
/// Pixels above this probability are text.
const DET_THRESHOLD: f32 = 0.3;
/// Regions whose mean probability is below this are dropped.
const DET_BOX_THRESHOLD: f32 = 0.6;
/// How far boxes are grown past the shrunken text cores the model marks (PaddleOCR's
/// `unclip_ratio`).
const DET_UNCLIP: f32 = 1.5;

impl Detector {
    pub fn load(dir: &Path) -> Result<Detector> {
        let bytes =
            std::fs::read(dir.join(DETECTION_MODEL)).map_err(|e| load_err(DETECTION_MODEL, e))?;
        Detector::from_bytes(bytes)
    }

    /// Load from the model file's bytes (for platforms where bundled files aren't plain
    /// files, such as Android assets).
    pub fn from_bytes(bytes: Vec<u8>) -> Result<Detector> {
        let model = Model::load(bytes).map_err(|e| load_err(DETECTION_MODEL, e))?;
        Ok(Detector { model })
    }

    /// The text lines in `img`, top to bottom.
    pub fn detect(&self, img: &RgbImage) -> Result<Vec<LineBox>> {
        let (w, h) = img.dimensions();
        if w < 8 || h < 8 {
            return Ok(Vec::new());
        }
        let scale = (DET_MAX_SIDE as f32 / w.max(h) as f32).min(1.0);
        let round32 = |v: u32| ((v as f32 * scale / 32.0).round() as u32).max(1) * 32;
        let (dw, dh) = (round32(w), round32(h));
        let small = image::imageops::resize(img, dw, dh, image::imageops::FilterType::Triangle);

        // BGR, normalised with ImageNet statistics, as PaddleOCR's detector was trained.
        const MEAN: [f32; 3] = [0.485, 0.456, 0.406];
        const STD: [f32; 3] = [0.229, 0.224, 0.225];
        let mut input = NdTensor::<f32, 4>::zeros([1, 3, dh as usize, dw as usize]);
        for (x, y, p) in small.enumerate_pixels() {
            for c in 0..3 {
                let v = p.0[2 - c] as f32 / 255.0;
                input[[0, c, y as usize, x as usize]] = (v - MEAN[c]) / STD[c];
            }
        }
        let out = self
            .model
            .run_one(input.view().into(), None)
            .map_err(run_err)?;
        let prob: NdTensor<f32, 4> = out.try_into().map_err(run_err)?;
        let prob = prob.slice((0, 0));
        let sx = w as f32 / dw as f32;
        let sy = h as f32 / dh as f32;
        let mut boxes: Vec<LineBox> = regions(&prob)
            .into_iter()
            .map(|b| LineBox {
                cx: b.cx * sx,
                cy: b.cy * sy,
                // Scales are close to equal; keep the direction a unit vector.
                u: b.u,
                len: b.len * (b.u.0 * sx).hypot(b.u.1 * sy),
                thick: b.thick * (b.u.1 * sx).hypot(b.u.0 * sy),
            })
            .collect();
        boxes.sort_by(|a, b| {
            let (ay, by) = (a.bounds().1, b.bounds().1);
            ay.total_cmp(&by).then(a.cx.total_cmp(&b.cx))
        });
        Ok(boxes)
    }
}

/// Boxes around the connected text regions of a probability map, in map pixels.
fn regions(prob: &NdTensorView<f32, 2>) -> Vec<LineBox> {
    let [h, w] = prob.shape();
    let mut seen = vec![false; w * h];
    let on = |x: usize, y: usize| prob[[y, x]] > DET_THRESHOLD;
    let mut out = Vec::new();
    let mut stack = Vec::new();
    let mut pixels: Vec<(usize, usize)> = Vec::new();
    for y0 in 0..h {
        for x0 in 0..w {
            if seen[y0 * w + x0] || !on(x0, y0) {
                continue;
            }
            // Flood fill one region (8-connected).
            pixels.clear();
            seen[y0 * w + x0] = true;
            stack.push((x0, y0));
            while let Some((x, y)) = stack.pop() {
                pixels.push((x, y));
                for dy in -1i32..=1 {
                    for dx in -1i32..=1 {
                        let (nx, ny) = (x as i32 + dx, y as i32 + dy);
                        if nx < 0 || ny < 0 || nx >= w as i32 || ny >= h as i32 {
                            continue;
                        }
                        let (nx, ny) = (nx as usize, ny as usize);
                        if !seen[ny * w + nx] && on(nx, ny) {
                            seen[ny * w + nx] = true;
                            stack.push((nx, ny));
                        }
                    }
                }
            }
            if pixels.len() < 6 {
                continue;
            }
            let score =
                pixels.iter().map(|&(x, y)| prob[[y, x]]).sum::<f32>() / pixels.len() as f32;
            if score < DET_BOX_THRESHOLD {
                continue;
            }
            if let Some(b) = fit_box(&pixels) {
                out.push(b);
            }
        }
    }
    out
}

/// The rectangle around a region's pixels, along its main direction when it is clearly
/// elongated (a tilted line), grown by PaddleOCR's unclip distance.
fn fit_box(pixels: &[(usize, usize)]) -> Option<LineBox> {
    let n = pixels.len() as f32;
    let (mx, my) = pixels.iter().fold((0.0, 0.0), |(a, b), &(x, y)| {
        (a + x as f32 + 0.5, b + y as f32 + 0.5)
    });
    let (mx, my) = (mx / n, my / n);
    let (mut sxx, mut syy, mut sxy) = (0.0f32, 0.0f32, 0.0f32);
    for &(x, y) in pixels {
        let (dx, dy) = (x as f32 + 0.5 - mx, y as f32 + 0.5 - my);
        sxx += dx * dx;
        syy += dy * dy;
        sxy += dx * dy;
    }
    // Main axis of the pixel cloud.
    let angle = 0.5 * (2.0 * sxy).atan2(sxx - syy);
    let tr = sxx + syy;
    let det = sxx * syy - sxy * sxy;
    let disc = (tr * tr / 4.0 - det).max(0.0).sqrt();
    let (l1, l2) = (tr / 2.0 + disc, (tr / 2.0 - disc).max(1e-6));
    // Nearly square blobs (a single character) and nearly level lines use upright boxes.
    let mut u = if l1 / l2 < 4.0 || angle.abs() < 0.035 {
        (1.0f32, 0.0f32)
    } else if (angle.abs() - std::f32::consts::FRAC_PI_2).abs() < 0.035 {
        (0.0, 1.0)
    } else {
        (angle.cos(), angle.sin())
    };
    // Reading direction: rightwards for lines, downwards for vertical ones.
    if u.0.abs() >= u.1.abs() {
        if u.0 < 0.0 {
            u = (-u.0, -u.1);
        }
    } else if u.1 < 0.0 {
        u = (-u.0, -u.1);
    }
    let v = (-u.1, u.0);
    let (mut umin, mut umax, mut vmin, mut vmax) = (f32::MAX, f32::MIN, f32::MAX, f32::MIN);
    for &(x, y) in pixels {
        for (cx, cy) in [(x as f32, y as f32), (x as f32 + 1.0, y as f32 + 1.0)] {
            let pu = (cx - mx) * u.0 + (cy - my) * u.1;
            let pv = (cx - mx) * v.0 + (cy - my) * v.1;
            umin = umin.min(pu);
            umax = umax.max(pu);
            vmin = vmin.min(pv);
            vmax = vmax.max(pv);
        }
    }
    let (len, thick) = (umax - umin, vmax - vmin);
    if len < 3.0 || thick < 3.0 {
        return None;
    }
    let grow = len * thick * DET_UNCLIP / (2.0 * (len + thick));
    let (cu, cv) = ((umin + umax) / 2.0, (vmin + vmax) / 2.0);
    let mut b = LineBox {
        cx: mx + cu * u.0 + cv * v.0,
        cy: my + cu * u.1 + cv * v.1,
        u,
        len: len + 2.0 * grow,
        thick: thick + 2.0 * grow,
    };
    // A box much taller than wide is a vertical line (vertical Japanese or Chinese):
    // read it top to bottom. Upright boxes that are only a little taller (one character)
    // stay as they are.
    if b.u == (1.0, 0.0) && b.thick >= 1.5 * b.len {
        b = LineBox {
            u: (0.0, 1.0),
            len: b.thick,
            thick: b.len,
            ..b
        };
    }
    Some(b)
}

// ---- recognition -------------------------------------------------------------------------

const REC_HEIGHT: usize = 48;
/// PaddleOCR pads short lines to at least this width.
const REC_MIN_WIDTH: usize = 320;
const REC_MAX_WIDTH: usize = 3200;
/// Lines read with less mean confidence than this are dropped (PaddleOCR's `drop_score`).
const REC_MIN_SCORE: f32 = 0.5;

impl Recognizer {
    pub fn load(dir: &Path, script: Script) -> Result<Recognizer> {
        let name = script.model_file();
        let bytes = std::fs::read(dir.join(name)).map_err(|e| load_err(name, e))?;
        Recognizer::from_bytes(bytes, script)
    }

    /// Load from the model file's bytes.
    pub fn from_bytes(bytes: Vec<u8>, script: Script) -> Result<Recognizer> {
        let name = script.model_file();
        let dict = onnx_metadata(&bytes, "character")
            .ok_or_else(|| load_err(name, "it has no character list"))?;
        // Class 0 is the CTC blank; then the list; then a space.
        let mut chars = vec![String::new()];
        chars.extend(dict.lines().map(str::to_string));
        chars.push(" ".into());
        let model = Model::load(bytes).map_err(|e| load_err(name, e))?;
        Ok(Recognizer {
            model,
            chars,
            script,
        })
    }

    /// Read one line. Returns the text and the mean confidence of its characters.
    pub fn read_line(&self, img: &RgbImage, line: &LineBox) -> Result<(String, f32)> {
        let input = crop_line(img, line);
        let out = self
            .model
            .run_one(input.view().into(), None)
            .map_err(run_err)?;
        let probs: NdTensor<f32, 3> = out.try_into().map_err(run_err)?;
        let [_, steps, classes] = probs.shape();
        if classes != self.chars.len() {
            return Err(ImportError::Ocr(format!(
                "the {:?} model has {classes} outputs but {} characters",
                self.script,
                self.chars.len()
            )));
        }
        let mut text = String::new();
        let (mut sum, mut n) = (0.0, 0);
        let mut last = 0;
        for t in 0..steps {
            let (best, p) = (0..classes)
                .map(|c| (c, probs[[0, t, c]]))
                .fold((0, f32::MIN), |a, b| if b.1 > a.1 { b } else { a });
            if best != 0 && best != last {
                text.push_str(&self.chars[best]);
                sum += p;
                n += 1;
            }
            last = best;
        }
        let score = if n == 0 { 0.0 } else { sum / n as f32 };
        if self.script.right_to_left() {
            text = reading_order(&text);
        }
        Ok((text.trim().to_string(), score))
    }
}

/// The line cut out of the page, turned level, scaled to 48 pixels high and normalised
/// (BGR, to [-1, 1]), padded on the right to at least [`REC_MIN_WIDTH`].
fn crop_line(img: &RgbImage, b: &LineBox) -> NdTensor<f32, 4> {
    let width =
        ((REC_HEIGHT as f32 * b.len / b.thick.max(1.0)).ceil() as usize).clamp(8, REC_MAX_WIDTH);
    let padded = width.max(REC_MIN_WIDTH);
    let mut t = NdTensor::<f32, 4>::zeros([1, 3, REC_HEIGHT, padded]);
    let v = b.v();
    let (w, h) = (img.width() as f32, img.height() as f32);
    for oy in 0..REC_HEIGHT {
        let pv = ((oy as f32 + 0.5) / REC_HEIGHT as f32 - 0.5) * b.thick;
        for ox in 0..width {
            let pu = ((ox as f32 + 0.5) / width as f32 - 0.5) * b.len;
            let x = b.cx + pu * b.u.0 + pv * v.0;
            let y = b.cy + pu * b.u.1 + pv * v.1;
            let px = bilinear(img, x.clamp(0.0, w - 1.0), y.clamp(0.0, h - 1.0));
            for c in 0..3 {
                t[[0, c, oy, ox]] = px[2 - c] / 127.5 - 1.0;
            }
        }
    }
    t
}

fn bilinear(img: &RgbImage, x: f32, y: f32) -> [f32; 3] {
    let (x0, y0) = (x.floor() as u32, y.floor() as u32);
    let (x1, y1) = (
        (x0 + 1).min(img.width() - 1),
        (y0 + 1).min(img.height() - 1),
    );
    let (fx, fy) = (x - x0 as f32, y - y0 as f32);
    let p = |x, y| img.get_pixel(x, y).0;
    let (a, b, c, d) = (p(x0, y0), p(x1, y0), p(x0, y1), p(x1, y1));
    let mut out = [0.0; 3];
    for i in 0..3 {
        let top = a[i] as f32 * (1.0 - fx) + b[i] as f32 * fx;
        let bot = c[i] as f32 * (1.0 - fx) + d[i] as f32 * fx;
        out[i] = top * (1.0 - fy) + bot * fy;
    }
    out
}

/// The Arabic model reads glyphs left to right as they appear. Put them in reading order,
/// keeping runs of Latin letters, digits and number punctuation the right way round
/// (PaddleOCR's `pred_reverse`).
fn reading_order(visual: &str) -> String {
    let keep = |c: char| c.is_ascii_alphanumeric() || " :*./%+-".contains(c);
    let mut runs: Vec<String> = Vec::new();
    let mut run = String::new();
    for c in visual.chars() {
        if keep(c) {
            run.push(c);
        } else {
            if !run.is_empty() {
                runs.push(std::mem::take(&mut run));
            }
            runs.push(c.to_string());
        }
    }
    if !run.is_empty() {
        runs.push(run);
    }
    // Spaces at the ends of a Latin or number run separate it from the Arabic around it,
    // so they move with the order; spaces inside it (between Latin words) stay.
    let mut parts: Vec<&str> = Vec::new();
    for r in &runs {
        let core = r.trim_matches(' ');
        if core.is_empty() {
            parts.push(r);
            continue;
        }
        let start = r.len() - r.trim_start_matches(' ').len();
        let end = start + core.len();
        if start > 0 {
            parts.push(&r[..start]);
        }
        parts.push(core);
        if end < r.len() {
            parts.push(&r[end..]);
        }
    }
    parts.reverse();
    parts.concat()
}

/// A `metadata_props` value from an ONNX file (a `ModelProto`), read straight from the
/// protobuf without decoding the graph.
fn onnx_metadata(bytes: &[u8], key: &str) -> Option<String> {
    fn varint(b: &[u8], i: &mut usize) -> Option<u64> {
        let mut v = 0u64;
        for shift in (0..64).step_by(7) {
            let byte = *b.get(*i)?;
            *i += 1;
            v |= u64::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                return Some(v);
            }
        }
        None
    }
    /// The (field, bytes) of each length-delimited field in a message; skips the rest.
    fn fields(b: &[u8]) -> Option<Vec<(u64, &[u8])>> {
        let mut out = Vec::new();
        let mut i = 0;
        while i < b.len() {
            let tag = varint(b, &mut i)?;
            match tag & 7 {
                0 => {
                    varint(b, &mut i)?;
                }
                1 => i += 8,
                5 => i += 4,
                2 => {
                    let len = varint(b, &mut i)? as usize;
                    out.push((tag >> 3, b.get(i..i.checked_add(len)?)?));
                    i += len;
                }
                _ => return None,
            }
        }
        Some(out)
    }
    const METADATA_PROPS: u64 = 14;
    for (field, entry) in fields(bytes)? {
        if field != METADATA_PROPS {
            continue;
        }
        let kv = fields(entry)?;
        let get = |n| kv.iter().find(|(f, _)| *f == n).map(|(_, v)| *v);
        if get(1) == Some(key.as_bytes()) {
            return String::from_utf8(get(2)?.to_vec()).ok();
        }
    }
    None
}

/// Detect and read every line of a page in one script.
pub fn read(det: &Detector, rec: &Recognizer, img: &DynamicImage) -> Result<Vec<TextItem>> {
    let rgb = img.to_rgb8();
    let mut out = Vec::new();
    for line in det.detect(&rgb)? {
        let (text, score) = rec.read_line(&rgb, &line)?;
        if text.is_empty() || score < REC_MIN_SCORE {
            continue;
        }
        let (x, y, w, h) = line.bounds();
        out.push(TextItem { text, x, y, w, h });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arabic_reading_order() {
        // Visual order "ba ta 12" read right to left keeps "12" intact.
        assert_eq!(reading_order("12 بت"), "تب 12");
        assert_eq!(reading_order("abc"), "abc");
        assert_eq!(reading_order("DNA test بت"), "تب DNA test");
    }

    #[test]
    fn languages_map_to_scripts() {
        assert_eq!(Script::for_language(Language::Spanish), None);
        assert_eq!(Script::for_language(Language::Cantonese), Some(Script::Cjk));
        assert_eq!(
            Script::for_language(Language::Hindi),
            Some(Script::Devanagari)
        );
        for s in Script::ALL {
            assert!(s.model_file().ends_with(".onnx"));
        }
    }

    #[test]
    fn reads_onnx_metadata() {
        // ModelProto { ir_version: 8, metadata_props: [{ key: "character", value: "a\nb" }] }
        let entry = [&[0x0a, 9][..], b"character", &[0x12, 3], b"a\nb"].concat();
        let model = [&[0x08, 8, 0x72, entry.len() as u8][..], &entry].concat();
        assert_eq!(onnx_metadata(&model, "character").as_deref(), Some("a\nb"));
        assert_eq!(onnx_metadata(&model, "other"), None);
        assert_eq!(onnx_metadata(b"\xff\xff", "character"), None);
    }

    #[test]
    fn tilted_regions_get_tilted_boxes() {
        // A thin bar rising 1 pixel in 10.
        let mut px = Vec::new();
        for x in 0..200usize {
            for t in 0..6usize {
                px.push((x + 10, 100 - x / 10 + t));
            }
        }
        let b = fit_box(&px).unwrap();
        assert!(b.u.0 > 0.99 && b.u.1 < -0.05, "{b:?}");
        assert!(b.len > 200.0 && b.thick < 20.0, "{b:?}");
        // A tall narrow region reads downwards.
        let px: Vec<_> = (0..120)
            .flat_map(|y| (0..10).map(move |x| (x, y)))
            .collect();
        let b = fit_box(&px).unwrap();
        assert_eq!(b.u, (0.0, 1.0));
        assert!(b.vertical());
    }

    /// Runs for each script whose model has been fetched (`scripts/fetch-ocr-models.sh`;
    /// CI always does). Each picture is three lines of typed notes: a heading, then two
    /// `term: definition` lines.
    #[test]
    fn reads_each_script() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../app/src-tauri/resources/ocr");
        if !dir.join(DETECTION_MODEL).exists() {
            eprintln!("OCR models not fetched; skipping");
            return;
        }
        let det = Detector::load(&dir).unwrap();
        let cases: [(Script, &[u8], [&str; 2]); 7] = [
            (
                Script::Cjk,
                include_bytes!("../tests/fixtures/script-zh.png"),
                ["线粒体", "合成蛋白质"],
            ),
            (
                Script::Cjk,
                include_bytes!("../tests/fixtures/script-zh-hant.png"),
                ["粒線體", "合成蛋白質"],
            ),
            (
                Script::Cjk,
                include_bytes!("../tests/fixtures/script-ja.png"),
                ["林檎", "べんきょうする"],
            ),
            (
                Script::Korean,
                include_bytes!("../tests/fixtures/script-ko.png"),
                ["사과", "공부하는 곳"],
            ),
            (
                Script::Arabic,
                include_bytes!("../tests/fixtures/script-ar.png"),
                ["كتاب", "مكان للتعلم"],
            ),
            (
                Script::Devanagari,
                include_bytes!("../tests/fixtures/script-hi.png"),
                ["किताब", "पीने की"],
            ),
            (
                Script::Cyrillic,
                include_bytes!("../tests/fixtures/script-ru.png"),
                ["Книга", "место для учёбы"],
            ),
        ];
        // Every script is checked and all problems reported together, so one CI run shows
        // them all. OCR may drop a colon or the space after it (Korean and Arabic do on
        // CI), so the text is compared without spaces and colons, and at least one of the
        // two `term: definition` lines must still become a card.
        let squash = |s: &str| -> String {
            s.chars()
                .filter(|c| !c.is_whitespace() && *c != ':' && *c != '：')
                .collect()
        };
        let mut ran = 0;
        let mut problems = Vec::new();
        for (script, png, [front, back]) in cases {
            if !dir.join(script.model_file()).exists() {
                eprintln!("{script:?} model not fetched; skipping");
                continue;
            }
            let rec = Recognizer::load(&dir, script).unwrap();
            let img = crate::photo::load(png).unwrap();
            let items = read(&det, &rec, &img).unwrap();
            let lines = crate::propose::lines(&items);
            let text: Vec<String> = lines.iter().map(|l| l.text()).collect();
            let drafts = crate::propose::propose(&lines);
            let pairs: Vec<(String, String)> = drafts
                .iter()
                .map(|d| {
                    (
                        study_core::plain_text(&d.front),
                        study_core::plain_text(&d.back),
                    )
                })
                .collect();
            eprintln!("{script:?}: {text:?} -> {pairs:?}");
            ran += 1;
            if text.len() != 3 {
                problems.push(format!("{script:?}: expected 3 lines, got {text:?}"));
                continue;
            }
            if !squash(&text[1]).starts_with(&squash(front)) {
                problems.push(format!(
                    "{script:?}: line 2 should start with {front}: {text:?}"
                ));
            }
            if !squash(&text[2]).contains(&squash(back)) {
                problems.push(format!(
                    "{script:?}: line 3 should contain {back}: {text:?}"
                ));
            }
            if pairs.is_empty() {
                problems.push(format!("{script:?}: no cards proposed from {text:?}"));
            }
        }
        assert!(problems.is_empty(), "{}", problems.join("; "));
        eprintln!("read {ran} scripts");
    }
}
