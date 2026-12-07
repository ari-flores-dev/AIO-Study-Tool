//! Finding pictures on a page: diagrams, photos, charts and tables that are worth putting on
//! a card, a lesson slide or a tutor answer, instead of only the text around them.
//!
//! - [`detect`] looks at a page image (a photo or a scanned page) for regions with ink that
//!   isn't text: the text boxes from OCR are masked out, what's left is grouped into blocks,
//!   and blocks big and dense enough to be a figure are kept.
//! - [`from_boxes`] cleans boxes that pdf.js found for images embedded in a PDF page.
//! - [`caption`] picks the caption for a box from the text near it ("Figure 3. ...").
//!
//! Boxes are fractions of the page's width and height ([`Crop`]), like every crop in the app.

use image::{DynamicImage, GrayImage, RgbImage};
use serde::{Deserialize, Serialize};
use study_core::Crop;

use crate::TextItem;
use crate::propose;

/// A picture found on a page, waiting for the user to keep it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FoundFigure {
    pub crop: Crop,
    /// Text found next to it, often "Figure 2. ...". Empty when nothing fits.
    #[serde(default)]
    pub caption: String,
}

/// At most this many figures per page; more usually means the page is a collage of noise.
pub const MAX_PER_PAGE: usize = 8;

/// Width of the grid used for detection. Pages are scaled to this many pixels across.
const WORK_WIDTH: u32 = 256;
/// Side of one grid cell, in work pixels.
const CELL: u32 = 4;

/// Regions of a page image that look like pictures rather than text. `items` are the text
/// boxes OCR found on this image, in its pixels.
pub fn detect(img: &DynamicImage, items: &[TextItem]) -> Vec<FoundFigure> {
    let (w0, h0) = (img.width().max(1), img.height().max(1));
    let scale = WORK_WIDTH as f32 / w0 as f32;
    let (w, h) = (WORK_WIDTH, ((h0 as f32 * scale).round() as u32).max(CELL));
    let small = img.resize_exact(w, h, image::imageops::FilterType::Triangle);
    let gray = small.to_luma8();
    let rgb = small.to_rgb8();
    let ink = ink_mask(&gray, &rgb);

    // Text is not a figure: clear the text boxes, grown a little to cover letter edges.
    let mut ink = ink;
    for it in items {
        // Scaling smears letters over a pixel or two, so the pad has a fixed part too.
        let pad = it.h * 0.4 * scale + 2.0;
        let x0 = (it.x * scale - pad).floor().max(0.0) as u32;
        let y0 = (it.y * scale - pad).floor().max(0.0) as u32;
        let x1 = (((it.x + it.w) * scale + pad).ceil() as u32).min(w);
        let y1 = (((it.y + it.h) * scale + pad).ceil() as u32).min(h);
        for y in y0..y1 {
            for x in x0..x1 {
                ink[(y * w + x) as usize] = false;
            }
        }
    }

    // Grid cells with enough ink, then closed so the parts of one figure join up.
    let (gw, gh) = (w / CELL, h / CELL);
    let mut on = vec![false; (gw * gh) as usize];
    for gy in 0..gh {
        for gx in 0..gw {
            let mut n = 0;
            for y in gy * CELL..(gy + 1) * CELL {
                for x in gx * CELL..(gx + 1) * CELL {
                    n += ink[(y * w + x) as usize] as u32;
                }
            }
            on[(gy * gw + gx) as usize] = n * 100 >= CELL * CELL * 8;
        }
    }
    let closed = erode(&dilate(&on, gw, gh, 2), gw, gh, 2);

    let mut found: Vec<(Crop, f32)> = components(&closed, gw, gh)
        .into_iter()
        .filter_map(|(x0, y0, x1, y1)| {
            // Density of real ink cells inside the box, so a frame of specks isn't a figure.
            let mut inside = 0u32;
            for gy in y0..=y1 {
                for gx in x0..=x1 {
                    inside += on[(gy * gw + gx) as usize] as u32;
                }
            }
            let cells = (x1 - x0 + 1) * (y1 - y0 + 1);
            let crop = Crop {
                x: x0 as f32 / gw as f32,
                y: y0 as f32 / gh as f32,
                w: (x1 - x0 + 1) as f32 / gw as f32,
                h: (y1 - y0 + 1) as f32 / gh as f32,
            };
            let edges = [x0 == 0, y0 == 0, x1 + 1 >= gw, y1 + 1 >= gh]
                .iter()
                .filter(|e| **e)
                .count();
            let density = inside as f32 / cells as f32;
            let keep = crop.w * crop.h >= 0.015
                && crop.w >= 0.08
                && crop.h >= 0.05
                && crop.w * crop.h <= 0.85
                && density >= 0.2
                // A shadow or the table under a photographed page touches three edges.
                && edges < 3;
            keep.then_some((crop, density))
        })
        .collect();
    found.sort_by(|a, b| (b.0.w * b.0.h).total_cmp(&(a.0.w * a.0.h)));
    let boxes = merge(found.into_iter().map(|(c, _)| pad(c, 0.012)).collect());
    let pixels: Vec<TextItem> = items.to_vec();
    finish(boxes, &pixels, w0 as f32, h0 as f32)
}

/// Clean image boxes that pdf.js found on a PDF page (`width` × `height` in the same units
/// as the boxes and `items`, PDF points): drop icons and full-page backgrounds, merge
/// overlaps, and add captions.
pub fn from_boxes(
    boxes: &[TextItem],
    items: &[TextItem],
    width: f32,
    height: f32,
) -> Vec<FoundFigure> {
    if width <= 0.0 || height <= 0.0 {
        return Vec::new();
    }
    let crops = boxes
        .iter()
        .filter_map(|b| {
            let x0 = (b.x / width).clamp(0.0, 1.0);
            let y0 = (b.y / height).clamp(0.0, 1.0);
            let x1 = ((b.x + b.w) / width).clamp(0.0, 1.0);
            let y1 = ((b.y + b.h) / height).clamp(0.0, 1.0);
            let c = Crop {
                x: x0,
                y: y0,
                w: x1 - x0,
                h: y1 - y0,
            };
            // Logos and bullets are small; a scan is the whole page.
            (c.w >= 0.08 && c.h >= 0.05 && c.w * c.h >= 0.012 && c.w * c.h <= 0.9).then_some(c)
        })
        .collect();
    finish(merge(crops), items, width, height)
}

fn finish(boxes: Vec<Crop>, items: &[TextItem], width: f32, height: f32) -> Vec<FoundFigure> {
    let mut out: Vec<FoundFigure> = boxes
        .into_iter()
        .take(MAX_PER_PAGE)
        .map(|crop| FoundFigure {
            caption: caption(crop, items, width, height),
            crop,
        })
        .collect();
    out.sort_by(|a, b| {
        a.crop
            .y
            .total_cmp(&b.crop.y)
            .then(a.crop.x.total_cmp(&b.crop.x))
    });
    out
}

const CAPTION_WORDS: &[&str] = &[
    "figure",
    "fig.",
    "fig ",
    "table",
    "diagram",
    "chart",
    "graph",
    "image",
    "scheme",
    "plate",
    "abbildung",
    "abb.",
    "tabelle",
    "figura",
    "tabla",
    "tableau",
    "tabella",
    "рис",
    "таблица",
    "图",
    "表",
    "図",
    "그림",
    "شكل",
    "चित्र",
];

/// The caption for a box: a nearby line that starts like a caption ("Figure 2", "Table 1",
/// "Abb. 3", "图 4"), else the line right under it if it's short. Text inside the box (labels
/// on a diagram) is never the caption.
pub fn caption(crop: Crop, items: &[TextItem], width: f32, height: f32) -> String {
    let (fx0, fx1) = (crop.x * width, (crop.x + crop.w) * width);
    let (fy0, fy1) = (crop.y * height, (crop.y + crop.h) * height);
    let slack = crop.w * width * 0.15;
    let near = |it: &&TextItem, from: f32, to: f32| {
        let cy = it.y + it.h / 2.0;
        it.x + it.w >= fx0 - slack && it.x <= fx1 + slack && cy >= from && cy <= to
    };
    let below: Vec<TextItem> = items
        .iter()
        .filter(|it| near(it, fy1 - height * 0.03, fy1 + height * 0.1))
        .cloned()
        .collect();
    let above: Vec<TextItem> = items
        .iter()
        .filter(|it| near(it, fy0 - height * 0.07, fy0))
        .cloned()
        .collect();
    let below = propose::lines(&below);
    let mut above = propose::lines(&above);
    above.reverse(); // closest first

    let starts_caption = |t: &str| {
        let l = t.trim_start().to_lowercase();
        CAPTION_WORDS.iter().any(|w| l.starts_with(w))
    };
    let joined = |lines: &[propose::Line], start: usize| {
        // A caption runs on over lines that follow closely; a gap means body text.
        let mut s = lines[start].text().trim().to_string();
        let mut prev = &lines[start];
        for l in &lines[start + 1..] {
            if s.chars().count() > 120 || l.y - (prev.y + prev.h) > prev.h * 0.8 {
                break;
            }
            s.push(' ');
            s.push_str(l.text().trim());
            prev = l;
        }
        clip(&s, 200)
    };
    if let Some(i) = below.iter().position(|l| starts_caption(&l.text())) {
        return joined(&below, i);
    }
    if let Some(l) = above.iter().find(|l| starts_caption(&l.text())) {
        return clip(l.text().trim(), 200);
    }
    match below.first() {
        Some(l) if l.text().chars().count() <= 90 => clip(l.text().trim(), 200),
        _ => String::new(),
    }
}

fn clip(s: &str, max: usize) -> String {
    let s: String = s.chars().take(max).collect();
    s.trim().to_string()
}

/// Cut a region out of an image, as a new image.
pub fn cut(img: &DynamicImage, crop: Crop) -> DynamicImage {
    let (w, h) = (img.width() as f32, img.height() as f32);
    let x = (crop.x.clamp(0.0, 1.0) * w) as u32;
    let y = (crop.y.clamp(0.0, 1.0) * h) as u32;
    let cw = ((crop.w * w) as u32).clamp(1, img.width() - x.min(img.width() - 1));
    let ch = ((crop.h * h) as u32).clamp(1, img.height() - y.min(img.height() - 1));
    img.crop_imm(x, y, cw, ch)
}

/// Cut a region out of an encoded page image (JPEG, PNG, ...) and return it as a JPEG with
/// no metadata, ready for the media store.
pub fn cut_jpeg(bytes: &[u8], crop: Crop) -> crate::Result<Vec<u8>> {
    let img = crate::photo::load(bytes)?;
    crate::photo::to_jpeg(&cut(&img, crop))
}

/// Pixels that differ from the paper: darker or lighter than the page's usual tone, or
/// coloured. Local contrast catches thin lines on uneven lighting.
fn ink_mask(gray: &GrayImage, rgb: &RgbImage) -> Vec<bool> {
    let (w, h) = gray.dimensions();
    let mut hist = [0u32; 256];
    for p in gray.pixels() {
        hist[p.0[0] as usize] += 1;
    }
    // The paper is the most common bright tone: the 70th percentile of brightness.
    let target = (w * h) as f32 * 0.7;
    let mut acc = 0f32;
    let mut paper = 255u8;
    for (v, n) in hist.iter().enumerate() {
        acc += *n as f32;
        if acc >= target {
            paper = v as u8;
            break;
        }
    }
    let blur = image::imageops::blur(gray, 6.0);
    let mut out = vec![false; (w * h) as usize];
    for y in 0..h {
        for x in 0..w {
            let g = gray.get_pixel(x, y).0[0] as i32;
            let b = blur.get_pixel(x, y).0[0] as i32;
            let [r, gg, bb] = rgb.get_pixel(x, y).0;
            let chroma = r.max(gg).max(bb) as i32 - r.min(gg).min(bb) as i32;
            out[(y * w + x) as usize] = (paper as i32 - g).abs() > 60 || b - g > 28 || chroma > 60;
        }
    }
    out
}

fn dilate(on: &[bool], w: u32, h: u32, r: i32) -> Vec<bool> {
    morph(on, w, h, r, true)
}

fn erode(on: &[bool], w: u32, h: u32, r: i32) -> Vec<bool> {
    morph(on, w, h, r, false)
}

fn morph(on: &[bool], w: u32, h: u32, r: i32, grow: bool) -> Vec<bool> {
    let (w, h) = (w as i32, h as i32);
    let mut out = vec![false; on.len()];
    for y in 0..h {
        for x in 0..w {
            let mut any = false;
            let mut all = true;
            for dy in -r..=r {
                for dx in -r..=r {
                    let (nx, ny) = (x + dx, y + dy);
                    let v = nx >= 0 && ny >= 0 && nx < w && ny < h && on[(ny * w + nx) as usize];
                    any |= v;
                    all &= v;
                }
            }
            out[(y * w + x) as usize] = if grow { any } else { all };
        }
    }
    out
}

/// Bounding boxes `(x0, y0, x1, y1)` (inclusive) of 4-connected groups of on cells.
fn components(on: &[bool], w: u32, h: u32) -> Vec<(u32, u32, u32, u32)> {
    let mut seen = vec![false; on.len()];
    let mut out = Vec::new();
    for start in 0..on.len() {
        if !on[start] || seen[start] {
            continue;
        }
        let mut stack = vec![start];
        seen[start] = true;
        let (mut x0, mut y0, mut x1, mut y1) = (u32::MAX, u32::MAX, 0, 0);
        while let Some(i) = stack.pop() {
            let (x, y) = (i as u32 % w, i as u32 / w);
            x0 = x0.min(x);
            y0 = y0.min(y);
            x1 = x1.max(x);
            y1 = y1.max(y);
            let mut push = |nx: u32, ny: u32| {
                let j = (ny * w + nx) as usize;
                if on[j] && !seen[j] {
                    seen[j] = true;
                    stack.push(j);
                }
            };
            if x > 0 {
                push(x - 1, y);
            }
            if x + 1 < w {
                push(x + 1, y);
            }
            if y > 0 {
                push(x, y - 1);
            }
            if y + 1 < h {
                push(x, y + 1);
            }
        }
        out.push((x0, y0, x1, y1));
    }
    out
}

fn pad(c: Crop, by: f32) -> Crop {
    let x0 = (c.x - by).max(0.0);
    let y0 = (c.y - by).max(0.0);
    let x1 = (c.x + c.w + by).min(1.0);
    let y1 = (c.y + c.h + by).min(1.0);
    Crop {
        x: x0,
        y: y0,
        w: x1 - x0,
        h: y1 - y0,
    }
}

fn overlaps(a: &Crop, b: &Crop) -> bool {
    a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
}

/// Join boxes that overlap until none do.
fn merge(mut boxes: Vec<Crop>) -> Vec<Crop> {
    loop {
        let mut joined = false;
        'outer: for i in 0..boxes.len() {
            for j in i + 1..boxes.len() {
                if overlaps(&boxes[i], &boxes[j]) {
                    let (a, b) = (boxes[i], boxes.remove(j));
                    let x0 = a.x.min(b.x);
                    let y0 = a.y.min(b.y);
                    let x1 = (a.x + a.w).max(b.x + b.w);
                    let y1 = (a.y + a.h).max(b.y + b.h);
                    boxes[i] = Crop {
                        x: x0,
                        y: y0,
                        w: x1 - x0,
                        h: y1 - y0,
                    };
                    joined = true;
                    break 'outer;
                }
            }
        }
        if !joined {
            return boxes;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgb, RgbImage};

    fn item(text: &str, x: f32, y: f32, w: f32, h: f32) -> TextItem {
        TextItem {
            text: text.into(),
            x,
            y,
            w,
            h,
        }
    }

    /// A white page 1000 × 1400 with lines of "text" (thin dark bars, reported as text
    /// boxes) and one filled diagram in the middle.
    fn page() -> (DynamicImage, Vec<TextItem>) {
        let mut img = RgbImage::from_pixel(1000, 1400, Rgb([250, 250, 246]));
        let mut items = Vec::new();
        let bar = |img: &mut RgbImage, y: u32, x0: u32, x1: u32| {
            for yy in y..y + 14 {
                for x in (x0..x1).step_by(3) {
                    img.put_pixel(x, yy, Rgb([20, 20, 20]));
                }
            }
        };
        for i in 0..8 {
            let y = 100 + i * 40;
            bar(&mut img, y, 80, 900);
            items.push(item("Some words on a line", 80.0, y as f32, 820.0, 14.0));
        }
        // The diagram: a blue box with a red circle-ish blob, 500 × 400 at (250, 520).
        for y in 520..920 {
            for x in 250..750 {
                let edge = !(254..746).contains(&x) || !(524..916).contains(&y);
                let blob = (x as i32 - 500).pow(2) + (y as i32 - 720).pow(2) < 120 * 120;
                let c = if edge {
                    Rgb([30, 60, 200])
                } else if blob {
                    Rgb([210, 40, 40])
                } else {
                    continue;
                };
                img.put_pixel(x, y, c);
            }
        }
        // Its caption, under it.
        bar(&mut img, 940, 250, 650);
        items.push(item("Figure 2. The cell cycle", 250.0, 940.0, 400.0, 14.0));
        for i in 0..6 {
            let y = 1000 + i * 40;
            bar(&mut img, y, 80, 900);
            items.push(item("More body text here", 80.0, y as f32, 820.0, 14.0));
        }
        (DynamicImage::ImageRgb8(img), items)
    }

    #[test]
    fn finds_the_diagram_and_its_caption() {
        let (img, items) = page();
        let found = detect(&img, &items);
        assert_eq!(found.len(), 1, "{found:?}");
        let c = found[0].crop;
        // 250..750 of 1000 wide, 520..920 of 1400 high, give or take the padding.
        assert!(
            (c.x - 0.25).abs() < 0.04 && (c.w - 0.5).abs() < 0.06,
            "{c:?}"
        );
        assert!(
            (c.y - 0.371).abs() < 0.04 && (c.h - 0.286).abs() < 0.06,
            "{c:?}"
        );
        assert_eq!(found[0].caption, "Figure 2. The cell cycle", "{c:?}");
    }

    #[test]
    fn a_page_of_text_has_no_figures() {
        let (img, items) = page();
        let mut img = img.to_rgb8();
        for y in 500..930 {
            for x in 200..800 {
                img.put_pixel(x, y, Rgb([250, 250, 246]));
            }
        }
        assert!(detect(&DynamicImage::ImageRgb8(img), &items).is_empty());
        let blank = DynamicImage::ImageRgb8(RgbImage::from_pixel(600, 800, Rgb([255, 255, 255])));
        assert!(detect(&blank, &[]).is_empty());
    }

    #[test]
    fn pdf_boxes_drop_icons_and_backgrounds_and_merge() {
        let boxes = [
            item("", 10.0, 10.0, 20.0, 20.0),     // icon
            item("", 0.0, 0.0, 600.0, 800.0),     // scanned page background
            item("", 100.0, 200.0, 300.0, 200.0), // figure
            item("", 350.0, 250.0, 150.0, 100.0), // overlapping part of it
        ];
        let items = [item("Table 1: Amino acids", 100.0, 410.0, 200.0, 10.0)];
        let found = from_boxes(&boxes, &items, 600.0, 800.0);
        assert_eq!(found.len(), 1);
        let c = found[0].crop;
        assert!((c.x - 100.0 / 600.0).abs() < 1e-4 && (c.w - 400.0 / 600.0).abs() < 1e-4);
        assert_eq!(found[0].caption, "Table 1: Amino acids");
        assert!(from_boxes(&boxes, &items, 0.0, 0.0).is_empty());
    }

    #[test]
    fn captions_prefer_caption_words_and_skip_long_body_text() {
        let crop = Crop {
            x: 0.2,
            y: 0.2,
            w: 0.6,
            h: 0.3,
        };
        let above = item("Table 4 Enzyme classes", 200.0, 170.0, 300.0, 12.0);
        let body = item(
            "This paragraph continues the discussion of the previous section at some length and is not a caption at all.",
            100.0,
            510.0,
            800.0,
            12.0,
        );
        assert_eq!(
            caption(crop, &[above.clone(), body.clone()], 1000.0, 1000.0),
            "Table 4 Enzyme classes"
        );
        assert_eq!(caption(crop, &[body], 1000.0, 1000.0), "");
        let short = item("Mitosis", 300.0, 505.0, 100.0, 12.0);
        assert_eq!(caption(crop, &[short], 1000.0, 1000.0), "Mitosis");
    }

    #[test]
    fn cut_stays_inside() {
        let img = DynamicImage::new_rgb8(100, 50);
        let c = cut(
            &img,
            Crop {
                x: 0.9,
                y: 0.9,
                w: 0.5,
                h: 0.5,
            },
        );
        assert_eq!((c.width(), c.height()), (10, 5));
        let jpg = crate::photo::to_jpeg(&DynamicImage::new_rgb8(200, 100)).unwrap();
        let part = cut_jpeg(
            &jpg,
            Crop {
                x: 0.5,
                y: 0.0,
                w: 0.5,
                h: 0.5,
            },
        )
        .unwrap();
        let back = crate::photo::load(&part).unwrap();
        assert_eq!((back.width(), back.height()), (100, 50));
    }
}
