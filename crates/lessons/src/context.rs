//! Which parts of the learner's material go to the AI with a question. A local model has a
//! small context, and sending less also means sending less of the learner's material, so
//! the device picks the pages that matter (keyword overlap, scored like a search engine
//! would), keeps pages the learner pinned, and stays under a character budget.
//!
//! Words are split on spaces for most scripts; Chinese, Japanese and Korean text, which
//! needn't have spaces, is matched on pairs of characters.

use std::collections::{HashMap, HashSet};

use study_ai_api::Excerpt;

/// A page of material: its label ("Page 3") and text.
#[derive(Debug, Clone, PartialEq)]
pub struct PageText<'a> {
    pub number: u32,
    pub label: &'a str,
    pub text: &'a str,
}

/// Smallest piece of a page worth sending when the budget is nearly used.
const MIN_PIECE: usize = 300;

fn is_cjk(c: char) -> bool {
    matches!(c as u32,
        0x3040..=0x30FF   // kana
        | 0x3400..=0x4DBF // CJK extension A
        | 0x4E00..=0x9FFF // CJK unified
        | 0xAC00..=0xD7AF // Hangul syllables
        | 0xF900..=0xFAFF)
}

/// Search terms in a text: lowercase words of 3+ characters (2+ for non-Latin scripts),
/// and pairs of characters for CJK runs.
pub fn terms(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut word = String::new();
    let mut cjk: Vec<char> = Vec::new();
    let flush_word = |w: &mut String, out: &mut Vec<String>| {
        let n = w.chars().count();
        let latin = w.is_ascii();
        if (latin && n >= 3) || (!latin && n >= 2) {
            out.push(std::mem::take(w));
        }
        w.clear();
    };
    let flush_cjk = |run: &mut Vec<char>, out: &mut Vec<String>| {
        if run.len() == 1 {
            out.push(run[0].to_string());
        }
        for pair in run.windows(2) {
            out.push(pair.iter().collect());
        }
        run.clear();
    };
    for c in text.chars() {
        if is_cjk(c) {
            flush_word(&mut word, &mut out);
            cjk.push(c);
        } else if c.is_alphanumeric() {
            flush_cjk(&mut cjk, &mut out);
            word.extend(c.to_lowercase());
        } else {
            flush_word(&mut word, &mut out);
            flush_cjk(&mut cjk, &mut out);
        }
    }
    flush_word(&mut word, &mut out);
    flush_cjk(&mut cjk, &mut out);
    out
}

/// Common words that say nothing about which page is meant.
const STOP: &[&str] = &[
    "the",
    "and",
    "for",
    "are",
    "but",
    "not",
    "you",
    "all",
    "any",
    "can",
    "had",
    "her",
    "was",
    "one",
    "our",
    "out",
    "has",
    "him",
    "his",
    "how",
    "its",
    "may",
    "who",
    "did",
    "get",
    "let",
    "say",
    "she",
    "too",
    "use",
    "what",
    "when",
    "where",
    "which",
    "why",
    "with",
    "this",
    "that",
    "these",
    "those",
    "from",
    "they",
    "them",
    "then",
    "than",
    "there",
    "their",
    "about",
    "does",
    "into",
    "more",
    "some",
    "such",
    "also",
    "explain",
    "tell",
    "teach",
    "please",
    "help",
    "understand",
    "question",
    "answer",
    "page",
    "pages",
    "que",
    "los",
    "las",
    "una",
    "por",
    "para",
    "con",
    "der",
    "die",
    "das",
    "und",
    "les",
    "des",
    "est",
];

/// Score each page against `query` (BM25). Pages are indexed by position in `pages`.
pub fn scores(pages: &[PageText<'_>], query: &str) -> Vec<f32> {
    let stop: HashSet<&str> = STOP.iter().copied().collect();
    let q: HashSet<String> = terms(query)
        .into_iter()
        .filter(|t| !stop.contains(t.as_str()))
        .collect();
    if q.is_empty() || pages.is_empty() {
        return vec![0.0; pages.len()];
    }
    let docs: Vec<HashMap<String, u32>> = pages
        .iter()
        .map(|p| {
            let mut m = HashMap::new();
            for t in terms(p.text) {
                *m.entry(t).or_insert(0) += 1;
            }
            m
        })
        .collect();
    let lens: Vec<f32> = docs
        .iter()
        .map(|d| d.values().sum::<u32>() as f32)
        .collect();
    let avg = (lens.iter().sum::<f32>() / lens.len() as f32).max(1.0);
    let n = pages.len() as f32;
    let (k1, b) = (1.2f32, 0.75f32);
    docs.iter()
        .zip(&lens)
        .map(|(d, len)| {
            q.iter()
                .map(|t| {
                    let tf = *d.get(t).unwrap_or(&0) as f32;
                    if tf == 0.0 {
                        return 0.0;
                    }
                    let df = docs.iter().filter(|x| x.contains_key(t)).count() as f32;
                    let idf = ((n - df + 0.5) / (df + 0.5) + 1.0).ln();
                    idf * tf * (k1 + 1.0) / (tf + k1 * (1.0 - b + b * len / avg))
                })
                .sum()
        })
        .collect()
}

fn piece(text: &str, max: usize) -> String {
    let t = text.trim();
    if t.chars().count() <= max {
        return t.to_string();
    }
    let cut: String = t.chars().take(max.saturating_sub(1)).collect();
    // End on a whole word where there is one.
    let cut = match cut.rfind(char::is_whitespace) {
        Some(i) if i > max / 2 => cut[..i].to_string(),
        _ => cut,
    };
    format!("{cut}…")
}

/// Pages for a question: the `pinned` page numbers first (the page the learner is looking
/// at), then the best matches for `query`, then, when nothing matches (an overview question
/// such as "summarize this"), pages from the start. At most `budget` characters, returned
/// in page order.
pub fn select(pages: &[PageText<'_>], query: &str, pinned: &[u32], budget: usize) -> Vec<Excerpt> {
    let s = scores(pages, query);
    let mut order: Vec<usize> = (0..pages.len())
        .filter(|&i| pinned.contains(&pages[i].number))
        .collect();
    let mut ranked: Vec<usize> = (0..pages.len())
        .filter(|&i| !order.contains(&i) && s[i] > 0.0)
        .collect();
    ranked.sort_by(|&a, &b| s[b].total_cmp(&s[a]).then(a.cmp(&b)));
    order.extend(ranked);
    if order.len() == pinned.len().min(pages.len()) {
        let rest: Vec<usize> = (0..pages.len()).filter(|i| !order.contains(i)).collect();
        order.extend(rest);
    }

    let mut left = budget;
    let mut chosen: Vec<(usize, String)> = Vec::new();
    for i in order {
        let text = pages[i].text.trim();
        if text.is_empty() {
            continue;
        }
        let n = text.chars().count();
        if n <= left {
            chosen.push((i, text.to_string()));
            left -= n;
        } else if left >= MIN_PIECE {
            chosen.push((i, piece(text, left)));
            left = 0;
        }
        if left < MIN_PIECE {
            break;
        }
    }
    chosen.sort_by_key(|(i, _)| *i);
    chosen
        .into_iter()
        .map(|(i, text)| Excerpt {
            label: pages[i].label.to_string(),
            text,
        })
        .collect()
}

/// Split the material into runs of whole pages of at most `budget` characters each, for
/// lessons: one run becomes one unit. A page longer than the budget is a run on its own
/// (and is cut when sent). Returns the page numbers of each run.
pub fn groups(pages: &[PageText<'_>], budget: usize) -> Vec<Vec<u32>> {
    let mut out: Vec<Vec<u32>> = Vec::new();
    let mut size = 0;
    for p in pages.iter().filter(|p| !p.text.trim().is_empty()) {
        let n = p.text.trim().chars().count();
        match out.last_mut() {
            Some(run) if size + n <= budget => {
                run.push(p.number);
                size += n;
            }
            _ => {
                out.push(vec![p.number]);
                size = n;
            }
        }
    }
    out
}

/// The excerpts for a run of pages from [`groups`], cut to `budget` characters in total.
pub fn excerpts_of(pages: &[PageText<'_>], numbers: &[u32], budget: usize) -> Vec<Excerpt> {
    let mut left = budget;
    let mut out = Vec::new();
    for p in pages.iter().filter(|p| numbers.contains(&p.number)) {
        let text = p.text.trim();
        if text.is_empty() || left < MIN_PIECE.min(text.chars().count()) {
            continue;
        }
        let t = piece(text, left);
        left -= t.chars().count().min(left);
        out.push(Excerpt {
            label: p.label.to_string(),
            text: t,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pages() -> Vec<PageText<'static>> {
        vec![
            PageText {
                number: 1,
                label: "Page 1",
                text: "Introduction to the course. Cells are the unit of life.",
            },
            PageText {
                number: 2,
                label: "Page 2",
                text: "Mitosis has four phases: prophase, metaphase, anaphase and telophase. Mitosis makes two cells.",
            },
            PageText {
                number: 3,
                label: "Page 3",
                text: "The Krebs cycle runs in the mitochondria and makes NADH.",
            },
            PageText {
                number: 4,
                label: "Page 4",
                text: "",
            },
            PageText {
                number: 5,
                label: "Page 5",
                text: "光合作用は葉緑体で行われる。",
            },
        ]
    }

    #[test]
    fn terms_split_words_and_cjk_pairs() {
        assert_eq!(terms("The Krebs-cycle, ok"), vec!["the", "krebs", "cycle"]);
        assert_eq!(terms("葉緑体"), vec!["葉緑", "緑体"]);
        assert_eq!(terms("Ser o no ser"), vec!["ser", "ser"]);
        assert_eq!(terms("Митоз"), vec!["митоз"]);
    }

    #[test]
    fn picks_matching_pages_in_page_order() {
        let p = pages();
        let got = select(&p, "What happens in metaphase of mitosis?", &[], 10_000);
        assert_eq!(got[0].label, "Page 2");
        assert_eq!(got.len(), 1);
        let got = select(&p, "葉緑体とは", &[], 10_000);
        assert_eq!(got[0].label, "Page 5");
        // Pinned first, but returned in page order.
        let got = select(&p, "mitochondria", &[2], 10_000);
        let labels: Vec<_> = got.iter().map(|e| e.label.as_str()).collect();
        assert_eq!(labels, vec!["Page 2", "Page 3"]);
    }

    #[test]
    fn overview_questions_get_pages_from_the_start_within_budget() {
        let p = pages();
        let got = select(&p, "summarize this please", &[], 10_000);
        assert_eq!(got.len(), 4, "the empty page is skipped");
        let got = select(&p, "summarize", &[], 400);
        let total: usize = got.iter().map(|e| e.text.chars().count()).sum();
        assert!(total <= 400, "{total}");
        assert_eq!(got[0].label, "Page 1");
    }

    #[test]
    fn long_pages_are_cut_on_a_word() {
        let long = "word ".repeat(400);
        let p = [PageText {
            number: 1,
            label: "Page 1",
            text: &long,
        }];
        let got = select(&p, "word", &[], 500);
        assert!(got[0].text.ends_with('…'));
        assert!(got[0].text.chars().count() <= 500);
    }

    #[test]
    fn groups_pack_whole_pages() {
        let p = pages();
        assert_eq!(groups(&p, 10_000), vec![vec![1, 2, 3, 5]]);
        assert_eq!(groups(&p, 100), vec![vec![1], vec![2], vec![3, 5]]);
        let ex = excerpts_of(&p, &[3, 5], 10_000);
        assert_eq!(ex.len(), 2);
        assert_eq!(ex[1].label, "Page 5");
    }
}
