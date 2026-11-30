//! Forgiving answer checking for typed answers.
//!
//! The rules come from each launch language's profile in the architecture doc:
//!
//! - Case, punctuation and extra spaces never matter.
//! - Latin and Cyrillic accents, Russian stress marks and ё/е are optional unless the deck
//!   is strict. ß and ss are always the same.
//! - Arabic vowel marks are optional unless strict; alef and hamza forms are normalised.
//! - Hindi and Korean are compared after Unicode normalisation, so the same syllable typed
//!   two ways matches.
//! - Japanese hiragana and katakana are interchangeable; kanji or kana spellings both work
//!   when the card gives both, e.g. `食べる (たべる)`.
//! - Mandarin pinyin works with tone marks or tone numbers (`ni3 hao3` = `nǐ hǎo`); Chinese
//!   and Japanese ignore spaces.
//! - A small typo (one or two letters, depending on length) counts as right but shows the
//!   correct spelling. Not for CJK scripts, where one character is a whole word, and not
//!   for strict decks.
//!
//! A card can list several accepted answers separated by `;`, `/` or new lines, and text in
//! brackets is optional.

use serde::Serialize;
use study_core::Language;
use unicode_normalization::UnicodeNormalization;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Correct,
    /// Close enough to count, but not spelled right: show the correct spelling.
    AlmostCorrect,
    Wrong,
}

impl Verdict {
    pub fn counts_as_correct(self) -> bool {
        self != Verdict::Wrong
    }
}

/// How answers in a deck are compared.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AnswerRules {
    pub language: Option<Language>,
    pub strict: bool,
}

pub fn check(given: &str, expected: &str, rules: AnswerRules) -> Verdict {
    let given_n = normalize(given, rules);
    if given_n.is_empty() {
        return Verdict::Wrong;
    }
    let cands: Vec<String> = candidates(expected)
        .into_iter()
        .map(|c| normalize(&c, rules))
        .filter(|c| !c.is_empty())
        .collect();
    if cands.contains(&given_n) {
        return Verdict::Correct;
    }
    if rules.strict {
        return Verdict::Wrong;
    }
    // Mandarin typed without any tones: right syllables, so close enough.
    if rules.language == Some(Language::Mandarin) {
        let bare = strip_marks(&given_n);
        // Only when typed with no tones at all: a wrong tone is a wrong answer.
        if bare == given_n && cands.iter().any(|c| strip_marks(c) == bare) {
            return Verdict::AlmostCorrect;
        }
    }
    let cjk = rules.language.is_some_and(Language::is_cjk) || given_n.chars().any(is_cjk_char);
    if !cjk {
        for c in &cands {
            if c.chars().any(is_cjk_char) {
                continue;
            }
            let len = c.chars().count();
            let allowed = match len {
                0..=3 => 0,
                4..=7 => 1,
                _ => 2,
            };
            if allowed > 0 && edit_distance(&given_n, c) <= allowed {
                return Verdict::AlmostCorrect;
            }
        }
    }
    Verdict::Wrong
}

/// The accepted spellings in an answer: alternatives split on `;`, `/` and new lines, each
/// with and without its bracketed parts, plus the bracketed parts on their own (so
/// `食べる (たべる)` accepts either spelling).
pub fn candidates(expected: &str) -> Vec<String> {
    let mut out = vec![expected.to_string()];
    for alt in expected.split([';', '/', '\n', '；', '／']) {
        let alt = alt.trim();
        if alt.is_empty() {
            continue;
        }
        out.push(alt.to_string());
        let (outside, inside) = split_brackets(alt);
        if !outside.trim().is_empty() {
            out.push(outside);
        }
        out.extend(inside);
    }
    out.sort();
    out.dedup();
    out
}

fn split_brackets(s: &str) -> (String, Vec<String>) {
    let mut outside = String::new();
    let mut inside = Vec::new();
    let mut depth = 0;
    let mut cur = String::new();
    for ch in s.chars() {
        match ch {
            '(' | '[' | '（' | '【' => {
                depth += 1;
                if depth == 1 {
                    cur.clear();
                    continue;
                }
            }
            ')' | ']' | '）' | '】' if depth > 0 => {
                depth -= 1;
                if depth == 0 {
                    if !cur.trim().is_empty() {
                        inside.push(cur.trim().to_string());
                    }
                    continue;
                }
            }
            _ => {}
        }
        if depth == 0 {
            outside.push(ch);
        } else {
            cur.push(ch);
        }
    }
    (outside, inside)
}

/// Bring an answer to the form answers are compared in.
pub fn normalize(s: &str, rules: AnswerRules) -> String {
    let lang = rules.language;
    let mut t: String = s.nfkc().collect::<String>().to_lowercase();
    if lang == Some(Language::Mandarin) {
        t = numbered_pinyin_to_marks(&t);
    }
    // Punctuation becomes a space, then runs of spaces collapse.
    t = t
        .chars()
        .map(|c| if is_punct(c) { ' ' } else { c })
        .collect();
    t = t.replace('ß', "ss");
    if !rules.strict {
        if lang != Some(Language::Mandarin) {
            t = strip_marks(&t);
        }
        if lang == Some(Language::Arabic) || t.chars().any(is_arabic) {
            t = normalize_arabic(&t);
        }
    }
    if lang == Some(Language::Japanese) || t.chars().any(is_kana) {
        t = t.chars().map(katakana_to_hiragana).collect();
    }
    let no_spaces = lang.is_some_and(Language::is_cjk);
    let words: Vec<&str> = t.split_whitespace().collect();
    let joined = if no_spaces {
        words.concat()
    } else {
        words.join(" ")
    };
    joined.nfc().collect()
}

/// Remove Latin/Cyrillic combining accents (U+0300 to U+036F). Marks in other blocks, such
/// as Devanagari vowel signs or Japanese dakuten, are part of the letter and stay.
fn strip_marks(s: &str) -> String {
    s.nfd()
        .filter(|c| !('\u{0300}'..='\u{036F}').contains(c))
        .nfc()
        .collect()
}

fn normalize_arabic(s: &str) -> String {
    s.chars()
        .filter_map(|c| match c {
            // Harakat, superscript alef and tatweel are optional.
            '\u{064B}'..='\u{065F}' | '\u{0670}' | '\u{0640}' => None,
            'أ' | 'إ' | 'آ' | 'ٱ' => Some('ا'),
            'ؤ' => Some('و'),
            'ئ' | 'ى' => Some('ي'),
            other => Some(other),
        })
        .collect()
}

fn is_arabic(c: char) -> bool {
    ('\u{0600}'..='\u{06FF}').contains(&c)
}

fn is_kana(c: char) -> bool {
    ('\u{3041}'..='\u{30FF}').contains(&c)
}

fn katakana_to_hiragana(c: char) -> char {
    if ('\u{30A1}'..='\u{30F6}').contains(&c) {
        char::from_u32(c as u32 - 0x60).unwrap_or(c)
    } else {
        c
    }
}

fn is_cjk_char(c: char) -> bool {
    matches!(c,
        '\u{3040}'..='\u{30FF}' | '\u{3400}'..='\u{4DBF}' | '\u{4E00}'..='\u{9FFF}'
        | '\u{F900}'..='\u{FAFF}' | '\u{20000}'..='\u{2FFFF}')
}

fn is_punct(c: char) -> bool {
    c.is_ascii_punctuation()
        || matches!(
            c,
            '¿' | '¡'
                | '‘'
                | '’'
                | '“'
                | '”'
                | '«'
                | '»'
                | '„'
                | '–'
                | '—'
                | '…'
                | '·'
                | '、'
                | '。'
                | '，'
                | '．'
                | '！'
                | '？'
                | '「'
                | '」'
                | '『'
                | '』'
                | '：'
                | '；'
                | '《'
                | '》'
                | '〈'
                | '〉'
                | '～'
                | '・'
                | '،'
                | '؛'
                | '؟'
                | '।'
                | '॥'
        )
}

/// Turn tone-numbered pinyin syllables (`ni3`, `lv4`, `ma5`) into tone marks (`nǐ`, `lǜ`,
/// `ma`). Text without numbers is left as it is.
pub fn numbered_pinyin_to_marks(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < chars.len() {
        // Find a run of pinyin letters followed by a tone digit.
        let start = i;
        let mut j = i;
        while j < chars.len()
            && (chars[j].is_ascii_alphabetic() || chars[j] == 'ü' || chars[j] == ':')
        {
            j += 1;
        }
        if j > start && j < chars.len() && ('1'..='5').contains(&chars[j]) {
            let syl: String = chars[start..j].iter().collect();
            out.push_str(&mark_syllable(&syl, chars[j] as u32 - '0' as u32));
            i = j + 1;
        } else if j > start {
            out.extend(&chars[start..j]);
            i = j;
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

fn mark_syllable(syl: &str, tone: u32) -> String {
    let syl = syl.replace("u:", "ü").replace('v', "ü");
    if !(1..=4).contains(&tone) {
        return syl;
    }
    let chars: Vec<char> = syl.chars().collect();
    let pos = chars
        .iter()
        .position(|&c| c == 'a' || c == 'e')
        .or_else(|| syl.find("ou").map(|b| syl[..b].chars().count()))
        .or_else(|| chars.iter().rposition(|c| "aeiouü".contains(*c)));
    let Some(pos) = pos else { return syl };
    let table: [char; 4] = match chars[pos] {
        'a' => ['ā', 'á', 'ǎ', 'à'],
        'e' => ['ē', 'é', 'ě', 'è'],
        'i' => ['ī', 'í', 'ǐ', 'ì'],
        'o' => ['ō', 'ó', 'ǒ', 'ò'],
        'u' => ['ū', 'ú', 'ǔ', 'ù'],
        'ü' => ['ǖ', 'ǘ', 'ǚ', 'ǜ'],
        _ => return syl,
    };
    let mut out = chars.clone();
    out[pos] = table[tone as usize - 1];
    out.into_iter().collect()
}

/// Optimal string alignment distance (Levenshtein plus swapping two neighbours).
pub fn edit_distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let (n, m) = (a.len(), b.len());
    if n.abs_diff(m) > 2 {
        return n.abs_diff(m);
    }
    let mut d = vec![vec![0usize; m + 1]; n + 1];
    for (i, row) in d.iter_mut().enumerate() {
        row[0] = i;
    }
    for (j, cell) in d[0].iter_mut().enumerate() {
        *cell = j;
    }
    for i in 1..=n {
        for j in 1..=m {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            d[i][j] = (d[i - 1][j] + 1)
                .min(d[i][j - 1] + 1)
                .min(d[i - 1][j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                d[i][j] = d[i][j].min(d[i - 2][j - 2] + 1);
            }
        }
    }
    d[n][m]
}

#[cfg(test)]
mod tests {
    use super::*;
    use Verdict::*;

    fn lang(l: Language) -> AnswerRules {
        AnswerRules {
            language: Some(l),
            strict: false,
        }
    }
    fn strict(l: Language) -> AnswerRules {
        AnswerRules {
            language: Some(l),
            strict: true,
        }
    }
    const ANY: AnswerRules = AnswerRules {
        language: None,
        strict: false,
    };

    /// (given, expected, rules, verdict) for every launch language.
    #[test]
    fn answer_table() {
        use Language::*;
        let cases: &[(&str, &str, AnswerRules, Verdict)] = &[
            // English and general rules
            ("Mitochondria", "mitochondria", lang(English), Correct),
            (
                "  the   powerhouse!",
                "The powerhouse",
                lang(English),
                Correct,
            ),
            ("mitocondria", "mitochondria", lang(English), AlmostCorrect),
            ("mitcohondria", "mitochondria", lang(English), AlmostCorrect),
            ("mito", "mitochondria", lang(English), Wrong),
            ("cat", "car", lang(English), Wrong),
            ("", "anything", ANY, Wrong),
            ("ATP", "adenosine triphosphate (ATP)", ANY, Correct),
            (
                "adenosine triphosphate",
                "adenosine triphosphate (ATP)",
                ANY,
                Correct,
            ),
            ("glucose", "glucose; dextrose", ANY, Correct),
            ("dextrose", "glucose / dextrose", ANY, Correct),
            // Spanish
            ("el nino", "el niño", lang(Spanish), Correct),
            ("el nino", "el niño", strict(Spanish), Wrong),
            ("el niño", "el niño", strict(Spanish), Correct),
            ("cancion", "¿canción?", lang(Spanish), Correct),
            // French
            ("a bientot", "à bientôt", lang(French), Correct),
            ("l'ecole", "l’école", lang(French), Correct),
            // German
            ("strasse", "Straße", lang(German), Correct),
            ("Strasse", "Straße", strict(German), Correct),
            ("uber", "über", lang(German), Correct),
            ("uber", "über", strict(German), Wrong),
            // Italian
            ("perche", "perché", lang(Italian), Correct),
            // Russian: stress marks and ё
            ("молоко", "молоко\u{301}", lang(Russian), Correct),
            ("еж", "ёж", lang(Russian), Correct),
            ("еж", "ёж", strict(Russian), Wrong),
            ("привет", "Привет!", lang(Russian), Correct),
            ("превет", "привет", lang(Russian), AlmostCorrect),
            // Arabic: vowel marks and alef/hamza forms
            ("كتب", "كَتَبَ", lang(Arabic), Correct),
            ("كتب", "كَتَبَ", strict(Arabic), Wrong),
            ("اسلام", "إسلام", lang(Arabic), Correct),
            ("مسؤول", "مسوول", lang(Arabic), Correct),
            // Hindi: the same syllable written decomposed or composed
            ("\u{0915}\u{093C}", "\u{0958}", lang(Hindi), Correct),
            ("नमस्ते", "नमस्ते", lang(Hindi), Correct),
            ("नमस्त", "नमस्ते", lang(Hindi), AlmostCorrect),
            ("धन्यवाद", "नमस्ते", lang(Hindi), Wrong),
            // Japanese: kana or kanji, hiragana or katakana, spaces ignored
            ("たべる", "食べる (たべる)", lang(Japanese), Correct),
            ("食べる", "食べる (たべる)", lang(Japanese), Correct),
            ("タベル", "たべる", lang(Japanese), Correct),
            ("こんにち は", "こんにちは", lang(Japanese), Correct),
            ("たべた", "たべる", lang(Japanese), Wrong),
            // Mandarin: characters, tone marks or tone numbers
            ("你好", "你好 (nǐ hǎo)", lang(Mandarin), Correct),
            ("ni3 hao3", "你好 (nǐ hǎo)", lang(Mandarin), Correct),
            ("ni3hao3", "nǐ hǎo", lang(Mandarin), Correct),
            ("nǐhǎo", "ni3 hao3", lang(Mandarin), Correct),
            ("lv4", "lǜ", lang(Mandarin), Correct),
            ("ni hao", "nǐ hǎo", lang(Mandarin), AlmostCorrect),
            ("ni hao", "nǐ hǎo", strict(Mandarin), Wrong),
            ("ni2 hao3", "nǐ hǎo", lang(Mandarin), Wrong),
            ("你", "您", lang(Mandarin), Wrong),
            // Cantonese: characters or Jyutping with tone numbers
            ("你好", "你好 (nei5 hou2)", lang(Cantonese), Correct),
            ("nei5hou2", "你好 (nei5 hou2)", lang(Cantonese), Correct),
            ("nei5 hou3", "nei5 hou2", lang(Cantonese), Wrong),
            // Korean: composed and decomposed Hangul
            ("\u{1100}\u{1161}", "가", lang(Korean), Correct),
            ("안녕하세요", "안녕하세요.", lang(Korean), Correct),
            ("안녕", "안녕하세요", lang(Korean), Wrong),
        ];
        for (given, expected, rules, want) in cases {
            assert_eq!(
                check(given, expected, *rules),
                *want,
                "{given:?} vs {expected:?} ({rules:?})"
            );
        }
    }

    #[test]
    fn pinyin_marks() {
        assert_eq!(numbered_pinyin_to_marks("zhong1 guo2"), "zhōng guó");
        assert_eq!(numbered_pinyin_to_marks("xiu1 dou4"), "xiū dòu");
        assert_eq!(numbered_pinyin_to_marks("gou3"), "gǒu");
        assert_eq!(numbered_pinyin_to_marks("nu:3 ma5"), "nǚ ma");
        assert_eq!(numbered_pinyin_to_marks("plain text 42"), "plain text 42");
    }

    #[test]
    fn distances() {
        assert_eq!(edit_distance("kitten", "sitting"), 3);
        assert_eq!(edit_distance("ab", "ba"), 1);
        assert_eq!(edit_distance("", "abc"), 3);
    }

    #[test]
    fn candidate_list() {
        let c = candidates("食べる (たべる)");
        assert!(c.contains(&"食べる ".to_string()) || c.contains(&"食べる".to_string()));
        assert!(c.contains(&"たべる".to_string()));
    }
}
