//! Draft cards from page text without AI, using patterns students already write:
//!
//! - Two-column tables: a line whose text has a wide gap in the middle (term | meaning).
//! - `term: definition`, `term - definition`, `term – definition`, `term = definition`.
//! - `Q: ... / A: ...` pairs, on one line or consecutive lines.
//! - A question line ending in `?` followed by its answer.
//!
//! A line that follows a definition and doesn't start a new card continues that
//! definition. Everything else is ignored; with AI on (milestone 5) the model proposes
//! cards from the whole text instead.

use crate::{Draft, TextItem};

/// One line of a page: its runs of text left to right, with the gaps between them.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub parts: Vec<String>,
    /// Width of the gap before each part after the first, in units of the line height.
    pub gaps: Vec<f32>,
    pub y: f32,
    pub h: f32,
}

impl Line {
    pub fn text(&self) -> String {
        self.parts.join(" ")
    }
}

/// Group text items into lines (items whose vertical centres are close), sorted top to
/// bottom and in reading order: left to right, or right to left for Arabic lines.
pub fn lines(items: &[TextItem]) -> Vec<Line> {
    let mut items: Vec<&TextItem> = items.iter().filter(|i| !i.text.trim().is_empty()).collect();
    items.sort_by(|a, b| (a.y + a.h / 2.0).total_cmp(&(b.y + b.h / 2.0)));
    let mut rows: Vec<Vec<&TextItem>> = Vec::new();
    for it in items {
        let cy = it.y + it.h / 2.0;
        match rows.last_mut() {
            Some(row)
                if {
                    let r = row[0];
                    (cy - (r.y + r.h / 2.0)).abs() < r.h.max(it.h) * 0.5
                } =>
            {
                row.push(it)
            }
            _ => rows.push(vec![it]),
        }
    }
    rows.into_iter()
        .map(|row| {
            // Arabic lines read right to left: mirror them so the first run is the
            // rightmost one and the term of a two-column row comes first.
            let rtl = is_rtl(row.iter().map(|i| i.text.as_str()));
            let h = row.iter().map(|i| i.h).fold(0.0, f32::max).max(1.0);
            let y = row[0].y;
            let mut row: Vec<(f32, f32, &str)> = row
                .iter()
                .map(|i| (if rtl { -(i.x + i.w) } else { i.x }, i.w, i.text.trim()))
                .collect();
            row.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut parts: Vec<String> = Vec::new();
            let mut gaps = Vec::new();
            let mut right = f32::MIN;
            for &(x, w, text) in &row {
                let gap = (x - right) / h;
                // Runs closer than about one space apart are the same phrase.
                if right > f32::MIN && gap < 0.9 {
                    let last = parts.last_mut().expect("not first");
                    // Chinese and Japanese runs join without a space.
                    let tight = last.chars().next_back().is_some_and(no_spaces_char)
                        && text.chars().next().is_some_and(no_spaces_char);
                    if gap > 0.15 && !tight {
                        last.push(' ');
                    }
                    last.push_str(text);
                } else {
                    if right > f32::MIN {
                        gaps.push(gap);
                    }
                    parts.push(text.to_string());
                }
                right = right.max(x + w);
            }
            Line { parts, gaps, y, h }
        })
        .collect()
}

/// Whether a line's text is mostly right-to-left script (Arabic, Hebrew).
fn is_rtl<'a>(texts: impl Iterator<Item = &'a str>) -> bool {
    let (mut rtl, mut ltr) = (0, 0);
    for c in texts.flat_map(str::chars) {
        if matches!(c as u32, 0x0590..=0x08FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF) {
            rtl += 1;
        } else if c.is_alphabetic() {
            ltr += 1;
        }
    }
    rtl > ltr
}

/// Plain lines from text without positions (e.g. pasted notes).
pub fn lines_from_text(text: &str) -> Vec<Line> {
    text.lines()
        .enumerate()
        .map(|(i, l)| Line {
            parts: vec![l.trim().to_string()],
            gaps: vec![],
            y: i as f32,
            h: 1.0,
        })
        .collect()
}

fn strip_bullet(s: &str) -> &str {
    let s = s.trim();
    let s = s.trim_start_matches(['•', '◦', '▪', '‣', '●', '○', '■', '*', '-', '–', '·']);
    // "1." "12)" "a)" "iv."
    let mut chars = s.char_indices();
    let mut end = 0;
    for (i, c) in chars.by_ref() {
        if c.is_ascii_alphanumeric() && i < 4 {
            end = i + c.len_utf8();
            continue;
        }
        if (c == '.' || c == ')') && end > 0 && s[..end].len() <= 3 {
            let rest = s[end + 1..].trim_start();
            if !rest.is_empty() && rest.len() < s.len() - end {
                let label = &s[..end];
                if label.chars().all(|c| c.is_ascii_digit())
                    || (label.len() == 1 && c == ')')
                    || label.chars().all(|c| "ivxlc".contains(c))
                {
                    return rest;
                }
            }
        }
        break;
    }
    s.trim()
}

const SEPARATORS: [&str; 6] = [": ", " – ", " — ", " - ", " = ", " → "];

/// Separators that need no spaces around them: the full-width colon of Chinese and
/// Japanese notes, and the Japanese wave dash.
const TIGHT_SEPARATORS: [&str; 2] = ["：", "～"];

fn split_term(line: &str) -> Option<(String, String)> {
    for sep in SEPARATORS.iter().chain(&TIGHT_SEPARATORS) {
        if let Some((t, d)) = line.split_once(sep) {
            let (t, d) = (t.trim(), d.trim());
            let words = t.split_whitespace().count();
            if !t.is_empty() && !d.is_empty() && words <= 8 && t.chars().count() <= 80 {
                // "Q: ..." is handled separately.
                if is_q_label(t) || is_a_label(t) {
                    return None;
                }
                return Some((t.to_string(), d.to_string()));
            }
        }
    }
    // OCR often drops the space after a colon ("사과:과일"). Accept a bare colon between
    // letters, but not in times (10:30) or links (https://).
    if let Some((t, d)) = line.split_once(':') {
        let (t, d) = (t.trim(), d.trim());
        let letter_before = t.chars().last().is_some_and(char::is_alphabetic);
        let letter_after = d.chars().next().is_some_and(char::is_alphabetic);
        if letter_before
            && letter_after
            && t.split_whitespace().count() <= 8
            && t.chars().count() <= 80
            && !is_q_label(t)
            && !is_a_label(t)
        {
            return Some((t.to_string(), d.to_string()));
        }
    }
    None
}

fn label_rest<'a>(line: &'a str, labels: &[&str]) -> Option<&'a str> {
    let lower = line.to_lowercase();
    for l in labels {
        if lower.starts_with(l) {
            let rest = line[l.len()..].trim_start_matches([':', '.', ')', ' ']);
            return Some(rest.trim());
        }
    }
    None
}

fn is_q_label(s: &str) -> bool {
    matches!(s.to_lowercase().as_str(), "q" | "question")
}
fn is_a_label(s: &str) -> bool {
    matches!(s.to_lowercase().as_str(), "a" | "answer" | "ans")
}

fn q_line(line: &str) -> Option<&str> {
    label_rest(line, &["question:", "q:", "q."])
}
fn a_line(line: &str) -> Option<&str> {
    label_rest(line, &["answer:", "ans:", "a:", "a."])
}

/// Latin, full-width (Chinese, Japanese) and Arabic question marks.
const QUESTION_MARKS: [char; 3] = ['?', '？', '؟'];

/// A line that asks something: ends in a question mark and is more than one word (or,
/// in scripts written without spaces, a few characters).
fn is_question(text: &str) -> bool {
    text.ends_with(QUESTION_MARKS)
        && (text.split_whitespace().count() >= 2
            || (text.chars().count() >= 4 && text.chars().any(no_spaces_char)))
}

/// Characters of scripts written without spaces between words: Chinese, Japanese kana
/// and Thai-like scripts aren't spaced, Korean is.
pub(crate) fn no_spaces_char(c: char) -> bool {
    matches!(c as u32,
        0x3040..=0x30FF   // hiragana, katakana
        | 0x3400..=0x4DBF // CJK extension A
        | 0x4E00..=0x9FFF // CJK unified ideographs
        | 0xF900..=0xFAFF // CJK compatibility ideographs
        | 0xFF66..=0xFF9F // half-width katakana
        | 0x20000..=0x2FFFF)
}

/// Propose drafts from the lines of one page.
pub fn propose(lines: &[Line]) -> Vec<Draft> {
    let mut out: Vec<Draft> = Vec::new();
    // The draft whose back may continue onto following lines.
    let mut open: Option<usize> = None;
    let mut pending_q: Option<String> = None;
    let mut i = 0;
    while i < lines.len() {
        let line = &lines[i];
        let text = strip_bullet(&line.text()).to_string();
        i += 1;
        if text.is_empty() {
            open = None;
            continue;
        }

        // Q/A pairs. OCR often reads "Q:" as "O:" or "0:", so any one-letter label
        // followed by an "A:" line counts as a question too.
        let ocr_q = text
            .split_once(": ")
            .filter(|(l, _)| l.chars().count() == 1)
            .filter(|_| {
                lines
                    .get(i)
                    .is_some_and(|n| a_line(strip_bullet(&n.text())).is_some())
            })
            .map(|(_, q)| q);
        if let Some(q) = q_line(&text).or(ocr_q) {
            if let Some((q, a)) = q.split_once(" A: ").or_else(|| q.split_once(" Answer: ")) {
                out.push(Draft::text(q, a));
                open = Some(out.len() - 1);
                pending_q = None;
            } else {
                pending_q = Some(q.to_string());
                open = None;
            }
            continue;
        }
        if let Some(a) = a_line(&text) {
            if let Some(q) = pending_q.take() {
                out.push(Draft::text(q, a));
                open = Some(out.len() - 1);
            }
            continue;
        }
        if let Some(q) = pending_q.as_mut() {
            // A question that wraps onto a second line.
            q.push(' ');
            q.push_str(&text);
            continue;
        }

        // Two columns with a wide gap: a table row.
        if line.parts.len() == 2 && line.gaps.first().is_some_and(|g| *g >= 1.5) {
            let (t, d) = (strip_bullet(&line.parts[0]), line.parts[1].trim());
            if t.split_whitespace().count() <= 10 && !d.is_empty() {
                out.push(Draft::text(t, d));
                open = Some(out.len() - 1);
                continue;
            }
        }

        if let Some((t, d)) = split_term(&text) {
            out.push(Draft::text(t, d));
            open = Some(out.len() - 1);
            continue;
        }

        // "What is ...?" followed by an answer line.
        if is_question(&text)
            && let Some(next) = lines.get(i)
        {
            let ans = strip_bullet(&next.text()).to_string();
            if !ans.is_empty() && !ans.ends_with(QUESTION_MARKS) && q_line(&ans).is_none() {
                out.push(Draft::text(&text, &ans));
                open = Some(out.len() - 1);
                i += 1;
                continue;
            }
        }

        // A continuation of the last definition: starts lower case or with a connector.
        if let Some(k) = open {
            let first = text.chars().next().unwrap_or(' ');
            if (first.is_lowercase() || first == '(')
                && let Some(study_core::Block::Text { text: back }) = out[k].back.last_mut()
            {
                back.push(' ');
                back.push_str(&text);
                continue;
            }
        }
        open = None;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use study_core::{Block, plain_text};

    fn pairs(d: &[Draft]) -> Vec<(String, String)> {
        d.iter()
            .map(|d| (plain_text(&d.front), plain_text(&d.back)))
            .collect()
    }

    fn p(s: &str) -> Vec<(String, String)> {
        pairs(&propose(&lines_from_text(s)))
    }

    #[test]
    fn colon_without_space_from_ocr() {
        let got = p("한국어 단어\n사과:과일의 한 종류\n학교:공부하는 곳");
        assert_eq!(
            got,
            vec![
                ("사과".to_string(), "과일의 한 종류".to_string()),
                ("학교".to_string(), "공부하는 곳".to_string()),
            ]
        );
        // Times and links are not term/definition pairs.
        assert!(split_term("Meeting at 10:30").is_none());
        assert!(split_term("https://example.com").is_none());
    }

    #[test]
    fn term_definition_lines() {
        let got = p("Cell biology\n\
             • Mitochondria: site of oxidative phosphorylation\n\
             and the Krebs cycle\n\
             2. Ribosome – makes proteins\n\
             Lysosome = digests waste\n\
             In this lecture we will cover the following important topics: cells\n\
             Next heading");
        assert_eq!(
            got,
            vec![
                (
                    "Mitochondria".into(),
                    "site of oxidative phosphorylation and the Krebs cycle".into()
                ),
                ("Ribosome".into(), "makes proteins".into()),
                ("Lysosome".into(), "digests waste".into()),
            ]
        );
    }

    #[test]
    fn question_answer_pairs() {
        let got = p("Q: What enzyme unwinds DNA?\nA: Helicase\n\
             Question: Normal resting membrane\npotential?\nAnswer: about -70 mV\n\
             Q: Capital of France? A: Paris\n\
             What carries oxygen in blood?\nHemoglobin\n\
             O: Misread question label?\nA: Still works");
        assert_eq!(
            got,
            vec![
                ("What enzyme unwinds DNA?".into(), "Helicase".into()),
                (
                    "Normal resting membrane potential?".into(),
                    "about -70 mV".into()
                ),
                ("Capital of France?".into(), "Paris".into()),
                ("What carries oxygen in blood?".into(), "Hemoglobin".into()),
                ("Misread question label?".into(), "Still works".into()),
            ]
        );
    }

    #[test]
    fn two_column_table_from_positions() {
        let item = |text: &str, x: f32, y: f32| TextItem {
            text: text.into(),
            x,
            y,
            w: text.len() as f32 * 5.0,
            h: 10.0,
        };
        let items = vec![
            item("hola", 50.0, 100.0),
            item("hello", 300.0, 101.0),
            item("adiós", 50.0, 120.0),
            item("good", 300.0, 119.0),
            item("bye", 322.0, 119.0),
        ];
        let ls = lines(&items);
        assert_eq!(ls.len(), 2);
        assert_eq!(ls[1].parts, vec!["adiós", "good bye"]);
        let got = pairs(&propose(&ls));
        assert_eq!(
            got,
            vec![
                ("hola".into(), "hello".into()),
                ("adiós".into(), "good bye".into())
            ]
        );
    }

    #[test]
    fn other_scripts() {
        let got = p("线粒体：细胞的能量工厂\n\
             勉強する ～ べんきょうする\n\
             사과: 과일\n\
             كتاب: شيء نقرأه\n\
             Книга – то, что мы читаем\n\
             细胞的能量工厂是什么？\n\
             线粒体\n\
             ما هي عاصمة مصر؟\n\
             القاهرة");
        assert_eq!(
            got,
            vec![
                ("线粒体".into(), "细胞的能量工厂".into()),
                ("勉強する".into(), "べんきょうする".into()),
                ("사과".into(), "과일".into()),
                ("كتاب".into(), "شيء نقرأه".into()),
                ("Книга".into(), "то, что мы читаем".into()),
                ("细胞的能量工厂是什么？".into(), "线粒体".into()),
                ("ما هي عاصمة مصر؟".into(), "القاهرة".into()),
            ]
        );
    }

    #[test]
    fn right_to_left_table_and_tight_cjk_runs() {
        let item = |text: &str, x: f32, w: f32| TextItem {
            text: text.into(),
            x,
            y: 100.0,
            w,
            h: 10.0,
        };
        // An Arabic two-column row: the term is on the right.
        let ls = lines(&[item("شيء نقرأه", 50.0, 60.0), item("كتاب", 300.0, 30.0)]);
        assert_eq!(ls[0].parts, vec!["كتاب", "شيء نقرأه"]);
        assert_eq!(
            pairs(&propose(&ls)),
            vec![("كتاب".into(), "شيء نقرأه".into())]
        );
        // Chinese runs a little apart (as pdf.js gives them) join without a space.
        let ls = lines(&[item("线粒", 50.0, 20.0), item("体", 72.0, 10.0)]);
        assert_eq!(ls[0].parts, vec!["线粒体"]);
    }

    #[test]
    fn plain_prose_proposes_nothing() {
        assert!(p("The heart pumps blood through the body.\nIt has four chambers.").is_empty());
    }

    #[test]
    fn drafts_have_text_blocks() {
        let d = propose(&lines_from_text("ATP: energy"));
        assert_eq!(d[0].front, vec![Block::text("ATP")]);
        assert!(d[0].include);
    }
}
