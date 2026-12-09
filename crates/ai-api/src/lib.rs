//! The contract between the app and the AI backend: request and response bodies, plans and
//! their monthly limits. Both sides depend on this crate, so they always agree on the JSON.
//!
//! Prices and limits come from the pricing decision of Dec 3, 2026: Basic $4.99, Plus $9.99,
//! Pro $19.99 a month (about a third off yearly), and a 7-day Plus trial with no card.

use serde::{Deserialize, Serialize};

/// Paid plans. Everything without AI is free, so there is no "free" tier here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tier {
    Basic,
    Plus,
    Pro,
}

impl Tier {
    pub const ALL: [Tier; 3] = [Tier::Basic, Tier::Plus, Tier::Pro];

    pub fn as_str(self) -> &'static str {
        match self {
            Tier::Basic => "basic",
            Tier::Plus => "plus",
            Tier::Pro => "pro",
        }
    }

    pub fn parse(s: &str) -> Option<Tier> {
        Tier::ALL.into_iter().find(|t| t.as_str() == s)
    }

    pub fn name(self) -> &'static str {
        match self {
            Tier::Basic => "Basic",
            Tier::Plus => "Plus",
            Tier::Pro => "Pro",
        }
    }

    /// Price in US cents. The store and checkout pages are the source of truth for what a
    /// customer pays; these are shown in the app before they click through.
    pub fn price_cents(self, interval: Interval) -> u32 {
        match (self, interval) {
            (Tier::Basic, Interval::Month) => 499,
            (Tier::Plus, Interval::Month) => 999,
            (Tier::Pro, Interval::Month) => 1999,
            (Tier::Basic, Interval::Year) => 3999,
            (Tier::Plus, Interval::Year) => 7999,
            (Tier::Pro, Interval::Year) => 15999,
        }
    }

    /// Monthly limits for a paying subscriber.
    pub fn limits(self) -> Limits {
        match self {
            Tier::Basic => Limits {
                chat: 300,
                cards: 2_000,
                lessons: 5,
            },
            Tier::Plus => Limits {
                chat: 600,
                cards: 5_000,
                lessons: 20,
            },
            Tier::Pro => Limits {
                chat: 1_000,
                cards: 10_000,
                lessons: 50,
            },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Interval {
    Month,
    Year,
}

impl Interval {
    pub fn as_str(self) -> &'static str {
        match self {
            Interval::Month => "month",
            Interval::Year => "year",
        }
    }
}

/// The trial is Plus for 7 days, with a small cap so a trial costs about 50 cents at most.
pub const TRIAL_DAYS: i64 = 7;
pub const TRIAL_TIER: Tier = Tier::Plus;
pub const TRIAL_LIMITS: Limits = Limits {
    chat: 100,
    cards: 1_000,
    lessons: 3,
};

/// Request size limits, checked by the backend and respected by the app.
pub const MAX_CHUNK_CHARS: usize = 12_000;
pub const MAX_FIELD_CHARS: usize = 2_000;
pub const MAX_CARDS_PER_REQUEST: u32 = 30;
pub const MAX_TUTOR_TURNS: usize = 20;
pub const MAX_DISTRACTORS: u32 = 5;

/// Allowances per month (per billing month, also on yearly plans).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Limits {
    /// Tutor messages, explanations, wrong options and grading each count as one.
    pub chat: u32,
    /// AI-made cards.
    pub cards: u32,
    /// AI-built lessons and courses (lesson generation arrives with milestone 6).
    pub lessons: u32,
}

/// What has been used in the current billing month.
pub type Usage = Limits;

/// Where a plan was bought, which decides where it is managed and cancelled.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanSource {
    Trial,
    Stripe,
    Apple,
    Google,
    /// Free AI from a server running in developer mode (`DEV_FREE_AI`). Never stored and
    /// never sold: the server makes it up for each request while it runs in dev mode.
    Dev,
}

impl PlanSource {
    pub fn as_str(self) -> &'static str {
        match self {
            PlanSource::Trial => "trial",
            PlanSource::Stripe => "stripe",
            PlanSource::Apple => "apple",
            PlanSource::Google => "google",
            PlanSource::Dev => "dev",
        }
    }

    pub fn parse(s: &str) -> Option<PlanSource> {
        [
            PlanSource::Trial,
            PlanSource::Stripe,
            PlanSource::Apple,
            PlanSource::Google,
        ]
        .into_iter()
        .find(|p| p.as_str() == s)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Plan {
    pub tier: Tier,
    pub source: PlanSource,
    /// The payment provider's status, e.g. `active`, `trialing`, `past_due`.
    pub status: String,
    /// End of the paid period (or of the trial), seconds since 1970.
    pub ends_at: Option<i64>,
    /// True once cancelled: AI keeps working until `ends_at`, then stops. Nothing renews.
    pub cancel_at_period_end: bool,
}

/// `GET /v1/me`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Me {
    /// `None` when there is no active plan or trial.
    pub plan: Option<Plan>,
    pub trial_available: bool,
    pub usage: Usage,
    pub limits: Limits,
    /// When usage next resets, seconds since 1970.
    pub resets_at: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SignInStart {
    pub email: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SignInVerify {
    pub email: String,
    pub code: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SignInResult {
    pub token: String,
    pub expires_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CheckoutRequest {
    pub tier: Tier,
    pub interval: Interval,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UrlResponse {
    pub url: String,
}

/// Which prompt set to use. Medicine gets the strictest source-only rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Subject {
    #[default]
    General,
    Language,
    Science,
    Medicine,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CardKind {
    Basic,
    Cloze,
}

/// `POST /v1/ai/cards`: make cards from one chunk of text the device extracted.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CardsRequest {
    pub text: String,
    #[serde(default)]
    pub subject: Subject,
    /// Language code of the deck (`es`, `ja`, ...), if set.
    #[serde(default)]
    pub language: Option<String>,
    /// At most this many cards (capped at [`MAX_CARDS_PER_REQUEST`]).
    pub max_cards: u32,
    /// Free-text focus such as "exam on chapter 3".
    #[serde(default)]
    pub focus: Option<String>,
    /// Pictures on these pages, by caption, so cards can use them.
    #[serde(default)]
    pub figures: Vec<FigureRef>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GeneratedCard {
    pub kind: CardKind,
    pub front: String,
    pub back: String,
    /// A short quote from the source that backs the card, shown on the review screen.
    pub source_quote: String,
    /// The id of a picture from the request to show on the front, if the card is about it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub figure: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CardsResponse {
    pub cards: Vec<GeneratedCard>,
    pub usage: Usage,
}

/// `POST /v1/ai/explain`: explain a card's answer, after a miss.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExplainRequest {
    pub front: String,
    pub back: String,
    /// What the learner answered, if they typed something.
    #[serde(default)]
    pub answer: Option<String>,
    #[serde(default)]
    pub subject: Subject,
    #[serde(default)]
    pub language: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    User,
    Assistant,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChatMessage {
    pub role: Role,
    pub text: String,
}

/// `POST /v1/ai/tutor`: chat about the current card. The app sends the whole (short)
/// conversation each time, because the server keeps nothing.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TutorRequest {
    pub front: String,
    pub back: String,
    pub messages: Vec<ChatMessage>,
    #[serde(default)]
    pub subject: Subject,
    #[serde(default)]
    pub language: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TextResponse {
    pub text: String,
    pub usage: Usage,
}

/// `POST /v1/ai/distractors`: plausible wrong options for multiple choice.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DistractorsRequest {
    pub front: String,
    pub back: String,
    pub count: u32,
    #[serde(default)]
    pub subject: Subject,
    #[serde(default)]
    pub language: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DistractorsResponse {
    pub options: Vec<String>,
    pub usage: Usage,
}

/// `POST /v1/ai/grade`: grade a free-text answer the local checker marked wrong.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GradeRequest {
    pub prompt: String,
    pub expected: String,
    pub answer: String,
    #[serde(default)]
    pub subject: Subject,
    #[serde(default)]
    pub language: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GradeVerdict {
    Correct,
    PartlyCorrect,
    Wrong,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GradeResponse {
    pub verdict: GradeVerdict,
    pub feedback: String,
    pub usage: Usage,
}

/// Most material text sent with one tutor message or one lesson request. Big enough for
/// several pages, small enough for a local model's context (about 3,000 to 4,000 tokens).
pub const MAX_MATERIAL_CHARS: usize = 12_000;
/// Most excerpts (pages or parts of pages) in one request.
pub const MAX_EXCERPTS: usize = 24;
/// Most pictures described in one request.
pub const MAX_FIGURES: usize = 40;
/// Most lessons asked for in one lesson plan.
pub const MAX_LESSONS_PER_PLAN: u32 = 6;
/// Most steps kept in one lesson.
pub const MAX_STEPS_PER_LESSON: usize = 14;

/// Part of the learner's own material (a page of a PDF, a photo), chosen on the device.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Excerpt {
    /// Where it is, as the learner would say it: "Page 4", "Photo 2".
    pub label: String,
    pub text: String,
}

/// A picture from the material. Only its caption and where it is are sent, never the image:
/// the model can point at it by `id`, and the app shows it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FigureRef {
    /// Short id the model writes back, such as `f3`. Letters, digits, `-` and `_`.
    pub id: String,
    /// The caption or the learner's description; may be empty.
    #[serde(default)]
    pub caption: String,
    /// Label of the page it is on, like the excerpts' labels.
    #[serde(default)]
    pub label: String,
}

/// True for ids the app makes for figures (`f1`, `fig-2`, ...).
pub fn is_figure_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 24
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

/// `POST /v1/ai/study`: chat with a tutor about the learner's uploaded material. The app
/// picks the pages that fit the question and sends them with the (short) conversation; the
/// server keeps nothing. Replies can show a picture by writing `[[fig:ID]]` on its own line.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StudyChatRequest {
    /// Name of the material, e.g. the PDF's file name.
    pub title: String,
    pub excerpts: Vec<Excerpt>,
    #[serde(default)]
    pub figures: Vec<FigureRef>,
    pub messages: Vec<ChatMessage>,
    #[serde(default)]
    pub subject: Subject,
    #[serde(default)]
    pub language: Option<String>,
}

/// A tutor reply. `figures` lists the ids of pictures the reply shows, in order; the markers
/// stay in `text` where the pictures go.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StudyChatResponse {
    pub text: String,
    #[serde(default)]
    pub figures: Vec<String>,
    pub usage: Usage,
}

/// `POST /v1/ai/lessons`: plan lessons from the learner's material: short teaching slides,
/// flashcards and quiz questions, with pictures from the material where they help. One plan
/// becomes one unit of a lesson path in the app.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LessonPlanRequest {
    pub title: String,
    pub excerpts: Vec<Excerpt>,
    #[serde(default)]
    pub figures: Vec<FigureRef>,
    #[serde(default)]
    pub subject: Subject,
    #[serde(default)]
    pub language: Option<String>,
    /// Free-text goal such as "exam on chapter 3" or "I'm a beginner".
    #[serde(default)]
    pub focus: Option<String>,
    /// How many lessons, at most [`MAX_LESSONS_PER_PLAN`].
    pub lessons: u32,
    /// Plan from general knowledge of a topic the learner names ("Spanish A1 travel",
    /// "cardiac physiology") instead of material; `excerpts` and `figures` are then empty.
    #[serde(default)]
    pub topic: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LessonPlan {
    pub title: String,
    pub summary: String,
    pub lessons: Vec<PlannedLesson>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlannedLesson {
    pub title: String,
    /// What the learner can do after the lesson, one short line each.
    pub objectives: Vec<String>,
    pub steps: Vec<PlannedStep>,
}

/// One screen of a lesson. `figure` is the id of a picture from the request, if one helps.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PlannedStep {
    /// A teaching slide: a title and a few short paragraphs or bullet lines.
    Teach {
        title: String,
        body: String,
        #[serde(default)]
        figure: Option<String>,
    },
    /// A flashcard to learn now and keep in spaced repetition. With a figure, the picture
    /// goes on the front (e.g. "Name the labelled structure").
    Card {
        front: String,
        back: String,
        #[serde(default)]
        figure: Option<String>,
    },
    /// A multiple-choice question; `answer` is the index of the right option.
    Quiz {
        question: String,
        options: Vec<String>,
        answer: u32,
        explanation: String,
        #[serde(default)]
        figure: Option<String>,
    },
}

impl PlannedStep {
    pub fn figure(&self) -> Option<&str> {
        match self {
            PlannedStep::Teach { figure, .. }
            | PlannedStep::Card { figure, .. }
            | PlannedStep::Quiz { figure, .. } => figure.as_deref(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LessonPlanResponse {
    pub plan: LessonPlan,
    pub usage: Usage,
}

/// Every error body. `code` is stable for the app to branch on; `message` is shown to people.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApiError {
    pub code: ErrorCode,
    pub message: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    BadRequest,
    Unauthorized,
    /// No plan or trial: show the plans.
    NoPlan,
    /// A monthly limit is used up: say when it resets and offer a bigger plan.
    LimitReached,
    RateLimited,
    TrialUsed,
    /// The moderation check stopped the message.
    Flagged,
    NotFound,
    Conflict,
    /// The backend or OpenAI is down or over its spending cap; try later.
    Unavailable,
    NotImplemented,
    Internal,
}

/// Medical disclaimer (wording set by Ari, Nov 26). Shown before AI is first used and
/// beside AI answers on science and medicine cards.
pub const MEDICAL_DISCLAIMER: &str = "This app is solely a study tool. It does not provide medical advice and must not be used as a substitute for professional medical advice, diagnosis, treatment, or clinical decisions. Its content is generated or assisted by AI and may contain errors. Always verify information against authoritative sources and consult a qualified healthcare professional for any medical question.";

pub const MEDICAL_SHORT: &str =
    "Study tool only, not medical advice. AI content may contain errors.";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn yearly_is_about_a_third_off() {
        for t in Tier::ALL {
            let month = t.price_cents(Interval::Month) as f64 * 12.0;
            let year = t.price_cents(Interval::Year) as f64;
            let off = 1.0 - year / month;
            assert!((0.30..0.36).contains(&off), "{t:?} {off}");
        }
    }

    #[test]
    fn tiers_grow() {
        let [b, p, r] = Tier::ALL.map(Tier::limits);
        assert!(b.chat < p.chat && p.chat < r.chat);
        assert!(b.cards < p.cards && p.cards < r.cards);
        assert!(TRIAL_LIMITS.chat <= p.chat);
    }

    #[test]
    fn json_shapes() {
        let e = ApiError {
            code: ErrorCode::LimitReached,
            message: "x".into(),
        };
        assert_eq!(
            serde_json::to_string(&e).unwrap(),
            r#"{"code":"limit_reached","message":"x"}"#
        );
        assert_eq!(Tier::parse("pro"), Some(Tier::Pro));
        let r: CardsRequest = serde_json::from_str(r#"{"text":"t","max_cards":5}"#).unwrap();
        assert_eq!(r.subject, Subject::General);
        assert!(r.figures.is_empty());
        let step: PlannedStep = serde_json::from_str(
            r#"{"kind":"quiz","question":"q","options":["a","b"],"answer":1,"explanation":"e"}"#,
        )
        .unwrap();
        assert_eq!(step.figure(), None);
        assert!(is_figure_id("f12") && is_figure_id("fig-3"));
        assert!(!is_figure_id("") && !is_figure_id("f 1") && !is_figure_id("f]]"));
    }
}
