//! Domain types shared by every crate. Nothing here touches disk, the network or Tauri,
//! so the same types work on desktop, mobile and in tests.
//!
//! The model follows Anki: a [`Note`] is the content you write, and each [`Card`] is one
//! thing you get quizzed on. A "Basic + reverse" note makes two cards with their own
//! schedules while the content lives in one place.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Ids are ULID strings: unique without a server and sortable by creation time, so sync can
/// be added later without changing keys.
pub type Id = String;

/// Milliseconds since the Unix epoch, UTC.
pub type Millis = i64;

pub const SECOND: Millis = 1_000;
pub const MINUTE: Millis = 60 * SECOND;
pub const HOUR: Millis = 60 * MINUTE;
pub const DAY: Millis = 24 * HOUR;

pub fn new_id() -> Id {
    ulid::Ulid::new().to_string()
}

/// Part of an image, as fractions (0.0 to 1.0) of its width and height. Lets one PDF page
/// or photo feed many cards without saving copies.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Crop {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// One piece of a card side. A side is a list of blocks, so it can mix text and images.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Block {
    Text {
        text: String,
    },
    /// `media` is the sha256 of a file in the media store.
    Image {
        media: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        alt: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        crop: Option<Crop>,
    },
    Audio {
        media: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label: Option<String>,
    },
}

impl Block {
    pub fn text(s: impl Into<String>) -> Self {
        Block::Text { text: s.into() }
    }

    /// The media hash this block points at, if any.
    pub fn media(&self) -> Option<&str> {
        match self {
            Block::Text { .. } => None,
            Block::Image { media, .. } | Block::Audio { media, .. } => Some(media),
        }
    }

    fn is_empty(&self) -> bool {
        matches!(self, Block::Text { text } if text.trim().is_empty())
    }
}

pub type Side = Vec<Block>;

/// True when a side has nothing to show (no media and only blank text).
pub fn side_is_empty(side: &[Block]) -> bool {
    side.iter().all(Block::is_empty)
}

/// The searchable text of a side: text blocks plus image alt text and audio labels.
pub fn plain_text(side: &[Block]) -> String {
    let parts: Vec<&str> = side
        .iter()
        .filter_map(|b| match b {
            Block::Text { text } => Some(text.as_str()),
            Block::Image { alt, .. } => alt.as_deref(),
            Block::Audio { label, .. } => label.as_deref(),
        })
        .filter(|s| !s.trim().is_empty())
        .collect();
    parts.join(" ")
}

/// The launch languages. A deck's language decides how typed answers are checked (see the
/// `study-modes` crate) and, later, which voice reads it aloud.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Language {
    #[serde(rename = "en")]
    English,
    #[serde(rename = "es")]
    Spanish,
    #[serde(rename = "fr")]
    French,
    #[serde(rename = "de")]
    German,
    #[serde(rename = "it")]
    Italian,
    #[serde(rename = "ru")]
    Russian,
    #[serde(rename = "ar")]
    Arabic,
    #[serde(rename = "hi")]
    Hindi,
    #[serde(rename = "ja")]
    Japanese,
    #[serde(rename = "zh")]
    Mandarin,
    #[serde(rename = "yue")]
    Cantonese,
    #[serde(rename = "ko")]
    Korean,
}

impl Language {
    pub const ALL: [Language; 12] = [
        Language::English,
        Language::Spanish,
        Language::French,
        Language::German,
        Language::Italian,
        Language::Russian,
        Language::Arabic,
        Language::Hindi,
        Language::Japanese,
        Language::Mandarin,
        Language::Cantonese,
        Language::Korean,
    ];

    /// True for scripts where one character is often a whole word, so "one typo" makes no
    /// sense and spaces between words are optional.
    pub fn is_cjk(self) -> bool {
        matches!(
            self,
            Language::Japanese | Language::Mandarin | Language::Cantonese
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DeckSettings {
    /// Target chance of remembering a card when it comes due (FSRS desired retention).
    pub desired_retention: f32,
    /// New cards introduced per day.
    pub new_per_day: u32,
    /// The language the answers are in, if the deck is a language deck.
    pub language: Option<Language>,
    /// Typed answers must match accents, vowel marks and stress marks exactly.
    pub strict_answers: bool,
}

impl Default for DeckSettings {
    fn default() -> Self {
        DeckSettings {
            desired_retention: 0.9,
            new_per_day: 20,
            language: None,
            strict_answers: false,
        }
    }
}

impl DeckSettings {
    /// Clamp values into the range the scheduler accepts.
    pub fn sanitized(self) -> Self {
        DeckSettings {
            desired_retention: self.desired_retention.clamp(0.7, 0.99),
            new_per_day: self.new_per_day.min(9_999),
            ..self
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Deck {
    pub id: Id,
    pub name: String,
    pub parent_id: Option<Id>,
    pub description: String,
    pub settings: DeckSettings,
    pub created_at: Millis,
    pub updated_at: Millis,
}

/// Which fields go on the front and back of one card made from a note.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CardTemplate {
    pub name: String,
    pub front: Vec<String>,
    pub back: Vec<String>,
}

/// How a note type turns fields into cards.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoteKind {
    /// One card per template.
    #[default]
    Standard,
    /// One card per cloze number: `{{c1::mitochondria}}` in a front field makes card 1,
    /// which hides that text on the front and shows it on the back. Uses only the first
    /// template.
    Cloze,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NoteType {
    pub id: Id,
    pub name: String,
    #[serde(default)]
    pub kind: NoteKind,
    pub fields: Vec<String>,
    pub templates: Vec<CardTemplate>,
}

pub const BASIC: &str = "basic";
pub const BASIC_REVERSE: &str = "basic-reverse";
pub const CLOZE: &str = "cloze";

impl NoteType {
    /// Note types every collection starts with. Image occlusion and vocabulary come in
    /// later milestones.
    pub fn builtins() -> Vec<NoteType> {
        let fields = vec!["Front".to_string(), "Back".to_string()];
        let forward = CardTemplate {
            name: "Card 1".into(),
            front: vec!["Front".into()],
            back: vec!["Back".into()],
        };
        let reverse = CardTemplate {
            name: "Card 2 (reverse)".into(),
            front: vec!["Back".into()],
            back: vec!["Front".into()],
        };
        vec![
            NoteType {
                id: BASIC.into(),
                name: "Basic".into(),
                kind: NoteKind::Standard,
                fields: fields.clone(),
                templates: vec![forward.clone()],
            },
            NoteType {
                id: BASIC_REVERSE.into(),
                name: "Basic + reverse".into(),
                kind: NoteKind::Standard,
                fields,
                templates: vec![forward, reverse],
            },
            NoteType {
                id: CLOZE.into(),
                name: "Cloze".into(),
                kind: NoteKind::Cloze,
                fields: vec!["Text".into(), "Back Extra".into()],
                templates: vec![CardTemplate {
                    name: "Cloze".into(),
                    front: vec!["Text".into()],
                    back: vec!["Back Extra".into()],
                }],
            },
        ]
    }

    fn collect(fields: &Fields, names: &[String]) -> Side {
        names
            .iter()
            .filter_map(|n| fields.get(n))
            .flat_map(|side| side.iter().cloned())
            .collect()
    }

    /// Front and back of the card made by template `ord` (for cloze types, cloze number
    /// `ord + 1`), or `None` if there is no such card.
    pub fn render(&self, fields: &Fields, ord: u32) -> Option<(Side, Side)> {
        match self.kind {
            NoteKind::Standard => {
                let t = self.templates.get(ord as usize)?;
                Some((
                    Self::collect(fields, &t.front),
                    Self::collect(fields, &t.back),
                ))
            }
            NoteKind::Cloze => {
                let t = self.templates.first()?;
                let text = Self::collect(fields, &t.front);
                let n = ord + 1;
                if !cloze::numbers(&text).contains(&n) {
                    return None;
                }
                let front = cloze::apply(&text, cloze::Show::Hide(n));
                let mut back = cloze::apply(&text, cloze::Show::Reveal(n));
                back.extend(Self::collect(fields, &t.back));
                Some((front, back))
            }
        }
    }

    /// The text a learner should type to answer card `ord`: the hidden words for a cloze
    /// card, the whole back otherwise.
    pub fn answer_text(&self, fields: &Fields, ord: u32) -> Option<String> {
        match self.kind {
            NoteKind::Standard => self.render(fields, ord).map(|(_, back)| plain_text(&back)),
            NoteKind::Cloze => {
                let t = self.templates.first()?;
                let text = Self::collect(fields, &t.front);
                let words = cloze::answers(&text, ord + 1);
                (!words.is_empty()).then(|| words.join(", "))
            }
        }
    }

    /// Card numbers that would make a card with something on its front.
    pub fn card_ords(&self, fields: &Fields) -> Vec<u32> {
        match self.kind {
            NoteKind::Standard => (0..self.templates.len() as u32)
                .filter(|&ord| {
                    self.render(fields, ord)
                        .is_some_and(|(front, _)| !side_is_empty(&front))
                })
                .collect(),
            NoteKind::Cloze => self
                .templates
                .first()
                .map(|t| {
                    cloze::numbers(&Self::collect(fields, &t.front))
                        .into_iter()
                        .map(|n| n - 1)
                        .collect()
                })
                .unwrap_or_default(),
        }
    }
}

/// Cloze deletions: `{{c1::answer}}` or `{{c1::answer::hint}}`, the syntax Anki uses.
pub mod cloze {
    use super::{Block, Side};

    /// Highest cloze number accepted, so a typo can't create thousands of cards.
    pub const MAX: u32 = 500;

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Show {
        /// Front of card `n`: deletion `n` becomes `[...]` or `[hint]`, others show their text.
        Hide(u32),
        /// Back of card `n`: every deletion shows its text.
        Reveal(u32),
    }

    struct Deletion<'a> {
        start: usize,
        end: usize,
        n: u32,
        answer: &'a str,
        hint: Option<&'a str>,
    }

    fn deletions(text: &str) -> Vec<Deletion<'_>> {
        let mut out = Vec::new();
        let mut from = 0;
        while let Some(rel) = text[from..].find("{{c") {
            let start = from + rel;
            let rest = &text[start + 3..];
            let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
            let parsed = rest[..digits].parse::<u32>().ok();
            let body_start = start + 3 + digits;
            match (parsed, text[body_start..].starts_with("::")) {
                (Some(n), true) if (1..=MAX).contains(&n) => {
                    let body_from = body_start + 2;
                    let Some(close) = text[body_from..].find("}}") else {
                        break;
                    };
                    let body = &text[body_from..body_from + close];
                    let (answer, hint) = match body.split_once("::") {
                        Some((a, h)) => (a, Some(h)),
                        None => (body, None),
                    };
                    let end = body_from + close + 2;
                    out.push(Deletion {
                        start,
                        end,
                        n,
                        answer,
                        hint,
                    });
                    from = end;
                }
                _ => from = start + 3,
            }
        }
        out
    }

    /// Cloze numbers used in a side, sorted and without repeats.
    pub fn numbers(side: &[Block]) -> Vec<u32> {
        let mut ns: Vec<u32> = side
            .iter()
            .filter_map(|b| match b {
                Block::Text { text } => Some(text),
                _ => None,
            })
            .flat_map(|t| deletions(t).into_iter().map(|d| d.n))
            .collect();
        ns.sort_unstable();
        ns.dedup();
        ns
    }

    /// The hidden texts of deletion `n`, in order.
    pub fn answers(side: &[Block], n: u32) -> Vec<String> {
        side.iter()
            .filter_map(|b| match b {
                Block::Text { text } => Some(text),
                _ => None,
            })
            .flat_map(|t| {
                deletions(t)
                    .into_iter()
                    .filter(|d| d.n == n)
                    .map(|d| d.answer.to_string())
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    pub fn apply_text(text: &str, show: Show) -> String {
        let mut out = String::with_capacity(text.len());
        let mut last = 0;
        for d in deletions(text) {
            out.push_str(&text[last..d.start]);
            match show {
                Show::Hide(n) if d.n == n => {
                    out.push('[');
                    out.push_str(d.hint.unwrap_or("..."));
                    out.push(']');
                }
                _ => out.push_str(d.answer),
            }
            last = d.end;
        }
        out.push_str(&text[last..]);
        out
    }

    pub fn apply(side: &[Block], show: Show) -> Side {
        side.iter()
            .map(|b| match b {
                Block::Text { text } => Block::text(apply_text(text, show)),
                other => other.clone(),
            })
            .collect()
    }
}

/// Field name to content.
pub type Fields = BTreeMap<String, Side>;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Note {
    pub id: Id,
    pub deck_id: Id,
    pub note_type_id: Id,
    pub fields: Fields,
    pub tags: Vec<String>,
    /// Where the note came from (an import file, page and crop box). Empty for typed notes.
    pub source_ref: Option<String>,
    pub created_at: Millis,
    pub updated_at: Millis,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CardState {
    New,
    Learning,
    Review,
    Relearning,
}

impl CardState {
    pub fn as_i64(self) -> i64 {
        match self {
            CardState::New => 0,
            CardState::Learning => 1,
            CardState::Review => 2,
            CardState::Relearning => 3,
        }
    }

    pub fn from_i64(n: i64) -> Option<Self> {
        Some(match n {
            0 => CardState::New,
            1 => CardState::Learning,
            2 => CardState::Review,
            3 => CardState::Relearning,
            _ => return None,
        })
    }
}

/// FSRS memory state. `stability` is in days; `difficulty` is 1 to 10; `stability_fast`
/// is the short-term trace FSRS-7 adds.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Memory {
    pub stability: f32,
    pub difficulty: f32,
    pub stability_fast: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Schedule {
    pub state: CardState,
    pub due: Millis,
    /// `None` until the first review.
    pub memory: Option<Memory>,
    pub reps: u32,
    pub lapses: u32,
    pub last_review: Option<Millis>,
}

impl Schedule {
    pub fn new_card(now: Millis) -> Self {
        Schedule {
            state: CardState::New,
            due: now,
            memory: None,
            reps: 0,
            lapses: 0,
            last_review: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Card {
    pub id: Id,
    pub note_id: Id,
    pub deck_id: Id,
    pub template_ord: u32,
    pub schedule: Schedule,
}

/// The four answer buttons.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Rating {
    Again,
    Hard,
    Good,
    Easy,
}

impl Rating {
    pub const ALL: [Rating; 4] = [Rating::Again, Rating::Hard, Rating::Good, Rating::Easy];

    /// 1 to 4, the numbering FSRS and Anki use.
    pub fn as_u8(self) -> u8 {
        match self {
            Rating::Again => 1,
            Rating::Hard => 2,
            Rating::Good => 3,
            Rating::Easy => 4,
        }
    }

    pub fn from_u8(n: u8) -> Option<Self> {
        Rating::ALL.get((n as usize).wrapping_sub(1)).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fields(front: &str, back: &str) -> Fields {
        let mut f = Fields::new();
        f.insert("Front".into(), vec![Block::text(front)]);
        f.insert("Back".into(), vec![Block::text(back)]);
        f
    }

    #[test]
    fn reverse_note_makes_two_cards() {
        let types = NoteType::builtins();
        let rev = types.iter().find(|t| t.id == BASIC_REVERSE).unwrap();
        let f = fields("perro", "dog");
        assert_eq!(rev.card_ords(&f), vec![0, 1]);
        let (front, back) = rev.render(&f, 1).unwrap();
        assert_eq!(front, vec![Block::text("dog")]);
        assert_eq!(back, vec![Block::text("perro")]);
    }

    #[test]
    fn blank_back_skips_reverse_card() {
        let types = NoteType::builtins();
        let rev = types.iter().find(|t| t.id == BASIC_REVERSE).unwrap();
        assert_eq!(rev.card_ords(&fields("perro", "  ")), vec![0]);
    }

    #[test]
    fn image_only_side_is_not_empty() {
        let side = vec![Block::Image {
            media: "ab".into(),
            alt: None,
            crop: None,
        }];
        assert!(!side_is_empty(&side));
        assert!(side_is_empty(&[Block::text(" ")]));
    }

    #[test]
    fn blocks_round_trip_as_tagged_json() {
        let b = Block::Image {
            media: "ab".into(),
            alt: Some("a cat".into()),
            crop: None,
        };
        let json = serde_json::to_string(&b).unwrap();
        assert_eq!(json, r#"{"kind":"image","media":"ab","alt":"a cat"}"#);
        assert_eq!(serde_json::from_str::<Block>(&json).unwrap(), b);
    }

    #[test]
    fn cloze_cards() {
        let types = NoteType::builtins();
        let cloze = types.iter().find(|t| t.id == CLOZE).unwrap();
        let mut f = Fields::new();
        f.insert(
            "Text".into(),
            vec![Block::text(
                "{{c1::ATP}} is made in the {{c2::mitochondria::organelle}}, {{c1::mostly}}",
            )],
        );
        f.insert("Back Extra".into(), vec![Block::text("Krebs cycle")]);
        assert_eq!(cloze.card_ords(&f), vec![0, 1]);
        let (front, back) = cloze.render(&f, 1).unwrap();
        assert_eq!(
            front,
            vec![Block::text("ATP is made in the [organelle], mostly")]
        );
        assert_eq!(
            back,
            vec![
                Block::text("ATP is made in the mitochondria, mostly"),
                Block::text("Krebs cycle")
            ]
        );
        let (front, _) = cloze.render(&f, 0).unwrap();
        assert_eq!(
            front,
            vec![Block::text("[...] is made in the mitochondria, [...]")]
        );
        assert_eq!(cloze.answer_text(&f, 0).unwrap(), "ATP, mostly");
        assert!(cloze.render(&f, 2).is_none());
    }

    #[test]
    fn broken_cloze_markup_is_left_alone() {
        assert_eq!(
            cloze::apply_text(
                "{{c::x}} {{c1:y}} {{c0::z}} {{c2::open",
                cloze::Show::Hide(1)
            ),
            "{{c::x}} {{c1:y}} {{c0::z}} {{c2::open"
        );
        assert!(cloze::numbers(&[Block::text("{{c9999::x}}")]).is_empty());
    }

    #[test]
    fn old_deck_settings_still_load() {
        let s: DeckSettings =
            serde_json::from_str(r#"{"desired_retention":0.85,"new_per_day":10}"#).unwrap();
        assert_eq!(s.new_per_day, 10);
        assert_eq!(s.language, None);
        let s: DeckSettings = serde_json::from_str(r#"{"language":"yue"}"#).unwrap();
        assert_eq!(s.language, Some(Language::Cantonese));
    }

    #[test]
    fn rating_numbers() {
        for r in Rating::ALL {
            assert_eq!(Rating::from_u8(r.as_u8()), Some(r));
        }
        assert_eq!(Rating::from_u8(0), None);
        assert_eq!(Rating::from_u8(5), None);
    }
}
