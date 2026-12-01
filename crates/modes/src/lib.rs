//! Quizlet-style study modes. Each mode is a [`StudySession`]: it gives the next prompt,
//! takes an answer, returns feedback and says when it is finished. Sessions are plain data
//! with no IO, so the shell keeps them in memory and logs results to the collection.
//!
//! | Mode       | What it does                                                          |
//! |------------|-----------------------------------------------------------------------|
//! | Flashcards | Flip through cards, mark known or still learning; repeat the rest     |
//! | Learn      | Multiple choice first, then typed answers, until each card is right twice |
//! | Write      | Typed answers with forgiving matching; missed cards come back          |
//! | Match      | Pair terms with definitions or pictures (timing is the UI's job)       |
//! | Test       | A quiz of multiple choice, true/false and written questions, scored at the end |
//!
//! Wrong options for multiple choice come from other cards in the same set. Image sides
//! work as prompts and as options in every mode.

pub mod answer;

use std::collections::VecDeque;

use serde::{Deserialize, Serialize};
use study_core::{Id, Side, plain_text, side_is_empty};

pub use answer::{AnswerRules, Verdict};

/// One thing to study: a prompt and its answer. Usually a card's front and back.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StudyItem {
    pub card_id: Id,
    pub prompt: Side,
    pub answer: Side,
    /// What a learner should type. Empty when the answer is only a picture or sound, in
    /// which case written questions become multiple choice.
    pub answer_text: String,
}

impl StudyItem {
    fn typeable(&self) -> bool {
        !self.answer_text.trim().is_empty()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    Flashcards,
    Learn,
    Write,
    Match,
    Test,
}

impl Mode {
    pub fn as_str(self) -> &'static str {
        match self {
            Mode::Flashcards => "flashcards",
            Mode::Learn => "learn",
            Mode::Write => "write",
            Mode::Match => "match",
            Mode::Test => "test",
        }
    }
}

/// Options chosen when starting a session.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SessionOptions {
    pub shuffle: bool,
    /// Swap prompt and answer (answer with the front).
    pub reverse: bool,
    /// Test only: number of questions.
    pub test_questions: usize,
    pub test_multiple_choice: bool,
    pub test_true_false: bool,
    pub test_written: bool,
    /// Match only: pairs on the board.
    pub match_pairs: usize,
}

impl Default for SessionOptions {
    fn default() -> Self {
        SessionOptions {
            shuffle: true,
            reverse: false,
            test_questions: 20,
            test_multiple_choice: true,
            test_true_false: true,
            test_written: true,
            match_pairs: 6,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MatchTile {
    pub id: usize,
    pub side: Side,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Question {
    MultipleChoice {
        prompt: Side,
        options: Vec<Side>,
    },
    /// Is `statement` the answer to `prompt`?
    TrueFalse {
        prompt: Side,
        statement: Side,
    },
    Written {
        prompt: Side,
    },
}

/// What the learner sees next.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Prompt {
    Flashcard { front: Side, back: Side, round: u32 },
    MultipleChoice { prompt: Side, options: Vec<Side> },
    Written { prompt: Side },
    Match { tiles: Vec<MatchTile> },
    Test { questions: Vec<Question> },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum Answer {
    /// Flashcards: true for "Know it", false for "Still learning".
    Known(bool),
    /// Multiple choice: the index of the chosen option.
    Choice(usize),
    /// Written: the typed text. An empty string means "I don't know".
    Text(String),
    /// Written, after a wrong answer: "I was right" (e.g. a synonym the card didn't list).
    Override,
    /// Match: two tile ids.
    Pair(usize, usize),
    /// Test: one answer per question, in order; `None` for skipped.
    Test(Vec<Option<TestAnswer>>),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum TestAnswer {
    Choice(usize),
    TrueFalse(bool),
    Text(String),
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct QuestionResult {
    pub correct: bool,
    pub verdict: Verdict,
    /// The right answer, to show.
    pub expected: Side,
    /// For multiple choice, the right option's index; for true/false, the right value.
    pub expected_choice: Option<usize>,
    pub expected_bool: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Feedback {
    pub correct: bool,
    pub verdict: Verdict,
    /// The right answer, to show after a mistake or a near miss.
    pub expected: Side,
    pub expected_choice: Option<usize>,
    /// Test only: one result per question.
    pub results: Vec<QuestionResult>,
    /// Test only: percentage right.
    pub score: Option<u32>,
    /// Cards answered by this step, for the review log: (card id, right or wrong).
    #[serde(skip)]
    pub log: Vec<(Id, bool)>,
}

impl Feedback {
    fn simple(correct: bool, verdict: Verdict, expected: Side) -> Self {
        Feedback {
            correct,
            verdict,
            expected,
            expected_choice: None,
            results: Vec::new(),
            score: None,
            log: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Progress {
    /// Items finished (known, mastered, matched).
    pub done: usize,
    pub total: usize,
    pub correct: usize,
    pub wrong: usize,
}

#[derive(Debug, PartialEq, Eq)]
pub enum SessionError {
    NoItems,
    /// The answer doesn't fit the current prompt (e.g. a Choice on a written question).
    WrongAnswerKind,
    Finished,
}

impl std::fmt::Display for SessionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            SessionError::NoItems => "there are no cards to study",
            SessionError::WrongAnswerKind => "that answer doesn't fit this question",
            SessionError::Finished => "this session is already finished",
        })
    }
}

impl std::error::Error for SessionError {}

pub trait StudySession: Send {
    /// The current prompt, or `None` when finished. Calling it again without answering
    /// returns the same prompt.
    fn next(&mut self) -> Option<Prompt>;
    fn answer(&mut self, answer: Answer) -> Result<Feedback, SessionError>;
    fn progress(&self) -> Progress;
    fn finished(&self) -> bool;
}

/// Start a session of `mode` over `items`.
pub fn start(
    mode: Mode,
    mut items: Vec<StudyItem>,
    rules: AnswerRules,
    options: SessionOptions,
    seed: u64,
) -> Result<Box<dyn StudySession>, SessionError> {
    items.retain(|i| !side_is_empty(&i.prompt) && !side_is_empty(&i.answer));
    if options.reverse {
        for i in &mut items {
            std::mem::swap(&mut i.prompt, &mut i.answer);
            i.answer_text = plain_text(&i.answer);
        }
    }
    if items.is_empty() {
        return Err(SessionError::NoItems);
    }
    let mut rng = fastrand::Rng::with_seed(seed);
    let mut order: Vec<usize> = (0..items.len()).collect();
    if options.shuffle || matches!(mode, Mode::Match | Mode::Test) {
        rng.shuffle(&mut order);
    }
    let base = Base {
        items,
        rules,
        rng,
        correct: 0,
        wrong: 0,
    };
    Ok(match mode {
        Mode::Flashcards => Box::new(Flashcards::new(base, order)),
        Mode::Learn => Box::new(Learn::new(base, order)),
        Mode::Write => Box::new(Write::new(base, order)),
        Mode::Match => Box::new(Match::new(base, order, options.match_pairs)),
        Mode::Test => Box::new(Test::new(base, order, options)),
    })
}

struct Base {
    items: Vec<StudyItem>,
    rules: AnswerRules,
    rng: fastrand::Rng,
    correct: usize,
    wrong: usize,
}

impl Base {
    fn tally(&mut self, correct: bool) {
        if correct {
            self.correct += 1;
        } else {
            self.wrong += 1;
        }
    }

    /// Up to `n` options for item `i`: its answer plus wrong options from other items,
    /// shuffled. Returns (options as item indices, index of the right one).
    fn options(&mut self, i: usize, n: usize) -> (Vec<usize>, usize) {
        let me = &self.items[i];
        let key = |it: &StudyItem| answer::normalize(&plain_text(&it.answer), self.rules);
        let my_key = key(me);
        let has_image = |s: &Side| {
            s.iter()
                .any(|b| matches!(b, study_core::Block::Image { .. }))
        };
        let my_img = has_image(&me.answer);
        let my_len = me.answer_text.chars().count() as i64;

        let mut pool: Vec<(i64, usize)> = Vec::new();
        let mut seen = vec![my_key.clone()];
        for (j, it) in self.items.iter().enumerate() {
            if j == i {
                continue;
            }
            let k = key(it);
            // Two picture-only answers have empty keys but are still different options.
            let dup = if k.is_empty() {
                it.answer == me.answer
            } else {
                seen.contains(&k)
            };
            if dup {
                continue;
            }
            seen.push(k);
            // Prefer options that look like the right answer: same kind (picture or
            // text) and similar length, so the answer doesn't stand out.
            let len = it.answer_text.chars().count() as i64;
            let score = (has_image(&it.answer) != my_img) as i64 * 1000 + (len - my_len).abs();
            pool.push((score, j));
        }
        // Shuffle first so ties break randomly, then take the closest few at random.
        self.rng.shuffle(&mut pool);
        pool.sort_by_key(|(s, _)| *s);
        let mut close: Vec<usize> = pool.iter().take((n - 1) * 2).map(|(_, j)| *j).collect();
        self.rng.shuffle(&mut close);
        close.truncate(n.saturating_sub(1));
        close.push(i);
        self.rng.shuffle(&mut close);
        let right = close.iter().position(|&j| j == i).expect("added above");
        (close, right)
    }

    fn check_text(&self, i: usize, given: &str) -> Verdict {
        answer::check(given, &self.items[i].answer_text, self.rules)
    }
}

// ---- Flashcards -------------------------------------------------------------------------

struct Flashcards {
    b: Base,
    queue: VecDeque<usize>,
    still_learning: Vec<usize>,
    known: usize,
    round: u32,
}

impl Flashcards {
    fn new(b: Base, order: Vec<usize>) -> Self {
        Flashcards {
            b,
            queue: order.into(),
            still_learning: Vec::new(),
            known: 0,
            round: 1,
        }
    }

    fn refill(&mut self) {
        if self.queue.is_empty() && !self.still_learning.is_empty() {
            self.queue = std::mem::take(&mut self.still_learning).into();
            self.round += 1;
        }
    }
}

impl StudySession for Flashcards {
    fn next(&mut self) -> Option<Prompt> {
        self.refill();
        let &i = self.queue.front()?;
        let it = &self.b.items[i];
        Some(Prompt::Flashcard {
            front: it.prompt.clone(),
            back: it.answer.clone(),
            round: self.round,
        })
    }

    fn answer(&mut self, answer: Answer) -> Result<Feedback, SessionError> {
        self.refill();
        let Answer::Known(known) = answer else {
            return Err(SessionError::WrongAnswerKind);
        };
        let i = self.queue.pop_front().ok_or(SessionError::Finished)?;
        self.b.tally(known);
        if known {
            self.known += 1;
        } else {
            self.still_learning.push(i);
        }
        let mut f = Feedback::simple(known, verdict(known), self.b.items[i].answer.clone());
        f.log.push((self.b.items[i].card_id.clone(), known));
        Ok(f)
    }

    fn progress(&self) -> Progress {
        Progress {
            done: self.known,
            total: self.b.items.len(),
            correct: self.b.correct,
            wrong: self.b.wrong,
        }
    }

    fn finished(&self) -> bool {
        self.queue.is_empty() && self.still_learning.is_empty()
    }
}

fn verdict(correct: bool) -> Verdict {
    if correct {
        Verdict::Correct
    } else {
        Verdict::Wrong
    }
}

// ---- Learn ------------------------------------------------------------------------------

/// Cards per round, as in Quizlet's Learn.
const LEARN_ROUND: usize = 7;
const OPTIONS: usize = 4;

#[derive(Clone)]
enum Current {
    Choice {
        item: usize,
        options: Vec<usize>,
        right: usize,
    },
    Written {
        item: usize,
    },
}

struct Learn {
    b: Base,
    /// 0 = asked as multiple choice, 1 = right once (now asked in writing), 2 = mastered.
    level: Vec<u8>,
    waiting: VecDeque<usize>,
    round: VecDeque<usize>,
    current: Option<Current>,
    /// After a wrong written answer: (item, its level before) so "I was right" can undo it.
    overridable: Option<(usize, u8)>,
}

impl Learn {
    fn new(b: Base, order: Vec<usize>) -> Self {
        let n = b.items.len();
        Learn {
            b,
            level: vec![0; n],
            waiting: order.into(),
            round: VecDeque::new(),
            current: None,
            overridable: None,
        }
    }

    fn fill_round(&mut self) {
        if !self.round.is_empty() {
            return;
        }
        // Cards already started come first, then new ones, up to a round's worth.
        let mut next: Vec<usize> = (0..self.level.len())
            .filter(|&i| self.level[i] < 2 && !self.waiting.contains(&i))
            .collect();
        while next.len() < LEARN_ROUND {
            match self.waiting.pop_front() {
                Some(i) => next.push(i),
                None => break,
            }
        }
        self.b.rng.shuffle(&mut next);
        self.round = next.into();
    }
}

impl StudySession for Learn {
    fn next(&mut self) -> Option<Prompt> {
        if self.current.is_none() {
            self.fill_round();
            let i = self.round.pop_front()?;
            let written = self.level[i] >= 1 && self.b.items[i].typeable();
            self.current = Some(if written {
                Current::Written { item: i }
            } else {
                let (options, right) = self.b.options(i, OPTIONS);
                Current::Choice {
                    item: i,
                    options,
                    right,
                }
            });
        }
        Some(match self.current.as_ref()? {
            Current::Choice { item, options, .. } => Prompt::MultipleChoice {
                prompt: self.b.items[*item].prompt.clone(),
                options: options
                    .iter()
                    .map(|&j| self.b.items[j].answer.clone())
                    .collect(),
            },
            Current::Written { item } => Prompt::Written {
                prompt: self.b.items[*item].prompt.clone(),
            },
        })
    }

    fn answer(&mut self, answer: Answer) -> Result<Feedback, SessionError> {
        if let Answer::Override = answer {
            let (i, before) = self
                .overridable
                .take()
                .ok_or(SessionError::WrongAnswerKind)?;
            self.b.wrong = self.b.wrong.saturating_sub(1);
            self.b.correct += 1;
            self.level[i] = before + 1;
            if let Some(pos) = self.round.iter().rposition(|&j| j == i) {
                self.round.remove(pos);
            }
            let mut f = Feedback::simple(true, Verdict::Correct, self.b.items[i].answer.clone());
            f.log.push((self.b.items[i].card_id.clone(), true));
            return Ok(f);
        }
        let cur = self.current.clone().ok_or(SessionError::Finished)?;
        let (i, verdict, expected_choice) = match (&cur, answer) {
            (Current::Choice { item, right, .. }, Answer::Choice(c)) => {
                (*item, verdict(c == *right), Some(*right))
            }
            (Current::Written { item }, Answer::Text(t)) => {
                (*item, self.b.check_text(*item, &t), None)
            }
            _ => return Err(SessionError::WrongAnswerKind),
        };
        self.current = None;
        self.overridable = None;
        let correct = verdict.counts_as_correct();
        self.b.tally(correct);
        if correct {
            self.level[i] += 1;
        } else {
            if matches!(cur, Current::Written { .. }) {
                self.overridable = Some((i, self.level[i]));
            }
            // Back to multiple choice, and asked again later this round.
            self.level[i] = 0;
            self.round.push_back(i);
        }
        let mut f = Feedback::simple(correct, verdict, self.b.items[i].answer.clone());
        f.expected_choice = expected_choice;
        f.log.push((self.b.items[i].card_id.clone(), correct));
        Ok(f)
    }

    fn progress(&self) -> Progress {
        Progress {
            done: self.level.iter().filter(|&&l| l >= 2).count(),
            total: self.level.len(),
            correct: self.b.correct,
            wrong: self.b.wrong,
        }
    }

    fn finished(&self) -> bool {
        self.level.iter().all(|&l| l >= 2)
    }
}

// ---- Write ------------------------------------------------------------------------------

struct Write {
    b: Base,
    queue: VecDeque<usize>,
    missed: Vec<usize>,
    done: usize,
    /// The last answer was wrong; "I was right" may still apply to it.
    last_wrong: Option<usize>,
    round: u32,
}

impl Write {
    fn new(b: Base, order: Vec<usize>) -> Self {
        Write {
            b,
            queue: order.into(),
            missed: Vec::new(),
            done: 0,
            last_wrong: None,
            round: 1,
        }
    }

    fn refill(&mut self) {
        if self.queue.is_empty() && !self.missed.is_empty() {
            self.queue = std::mem::take(&mut self.missed).into();
            self.round += 1;
        }
    }
}

impl StudySession for Write {
    fn next(&mut self) -> Option<Prompt> {
        self.refill();
        let &i = self.queue.front()?;
        Some(if self.b.items[i].typeable() {
            Prompt::Written {
                prompt: self.b.items[i].prompt.clone(),
            }
        } else {
            // A picture answer can't be typed; ask it as multiple choice instead. The
            // options are rebuilt each call, so keep them stable by seeding from the item.
            let saved = self.b.rng.get_seed();
            self.b.rng.seed(i as u64 ^ 0x5eed);
            let (options, _) = self.b.options(i, OPTIONS);
            self.b.rng.seed(saved);
            Prompt::MultipleChoice {
                prompt: self.b.items[i].prompt.clone(),
                options: options
                    .iter()
                    .map(|&j| self.b.items[j].answer.clone())
                    .collect(),
            }
        })
    }

    fn answer(&mut self, answer: Answer) -> Result<Feedback, SessionError> {
        if let Answer::Override = answer {
            let i = self
                .last_wrong
                .take()
                .ok_or(SessionError::WrongAnswerKind)?;
            self.missed.retain(|&j| j != i);
            self.done += 1;
            self.b.wrong = self.b.wrong.saturating_sub(1);
            self.b.correct += 1;
            let mut f = Feedback::simple(true, Verdict::Correct, self.b.items[i].answer.clone());
            f.log.push((self.b.items[i].card_id.clone(), true));
            return Ok(f);
        }
        self.refill();
        let &i = self.queue.front().ok_or(SessionError::Finished)?;
        let (verdict, expected_choice) = match answer {
            Answer::Text(t) if self.b.items[i].typeable() => (self.b.check_text(i, &t), None),
            Answer::Choice(c) if !self.b.items[i].typeable() => {
                let saved = self.b.rng.get_seed();
                self.b.rng.seed(i as u64 ^ 0x5eed);
                let (_, right) = self.b.options(i, OPTIONS);
                self.b.rng.seed(saved);
                (verdict(c == right), Some(right))
            }
            _ => return Err(SessionError::WrongAnswerKind),
        };
        self.queue.pop_front();
        let correct = verdict.counts_as_correct();
        self.b.tally(correct);
        if correct {
            self.done += 1;
            self.last_wrong = None;
        } else {
            self.missed.push(i);
            self.last_wrong = expected_choice.is_none().then_some(i);
        }
        let mut f = Feedback::simple(correct, verdict, self.b.items[i].answer.clone());
        f.expected_choice = expected_choice;
        f.log.push((self.b.items[i].card_id.clone(), correct));
        Ok(f)
    }

    fn progress(&self) -> Progress {
        Progress {
            done: self.done,
            total: self.b.items.len(),
            correct: self.b.correct,
            wrong: self.b.wrong,
        }
    }

    fn finished(&self) -> bool {
        self.queue.is_empty() && self.missed.is_empty()
    }
}

// ---- Match ------------------------------------------------------------------------------

struct Match {
    b: Base,
    /// Tile id to (item, is_prompt).
    tiles: Vec<(usize, bool)>,
    shown: Vec<MatchTile>,
    matched: Vec<bool>,
}

impl Match {
    fn new(b: Base, order: Vec<usize>, pairs: usize) -> Self {
        let pairs = pairs.clamp(2, 10);
        let mut tiles = Vec::new();
        for &i in order.iter().take(pairs) {
            tiles.push((i, true));
            tiles.push((i, false));
        }
        let mut b = b;
        b.rng.shuffle(&mut tiles);
        let shown = tiles
            .iter()
            .enumerate()
            .map(|(id, &(i, p))| MatchTile {
                id,
                side: if p {
                    b.items[i].prompt.clone()
                } else {
                    b.items[i].answer.clone()
                },
            })
            .collect();
        let n = tiles.len();
        Match {
            b,
            tiles,
            shown,
            matched: vec![false; n],
        }
    }
}

impl StudySession for Match {
    fn next(&mut self) -> Option<Prompt> {
        (!self.finished()).then(|| Prompt::Match {
            tiles: self.shown.clone(),
        })
    }

    fn answer(&mut self, answer: Answer) -> Result<Feedback, SessionError> {
        let Answer::Pair(a, b) = answer else {
            return Err(SessionError::WrongAnswerKind);
        };
        let (Some(&(ia, pa)), Some(&(ib, pb))) = (self.tiles.get(a), self.tiles.get(b)) else {
            return Err(SessionError::WrongAnswerKind);
        };
        if self.matched[a] || self.matched[b] || a == b {
            return Err(SessionError::WrongAnswerKind);
        }
        let correct = ia == ib && pa != pb;
        self.b.tally(correct);
        if correct {
            self.matched[a] = true;
            self.matched[b] = true;
        }
        let mut f = Feedback::simple(correct, verdict(correct), self.b.items[ia].answer.clone());
        // Only log the card the learner was trying to match from.
        f.log.push((self.b.items[ia].card_id.clone(), correct));
        Ok(f)
    }

    fn progress(&self) -> Progress {
        Progress {
            done: self.matched.iter().filter(|&&m| m).count() / 2,
            total: self.tiles.len() / 2,
            correct: self.b.correct,
            wrong: self.b.wrong,
        }
    }

    fn finished(&self) -> bool {
        self.matched.iter().all(|&m| m)
    }
}

// ---- Test -------------------------------------------------------------------------------

enum Graded {
    Choice { item: usize, right: usize },
    TrueFalse { item: usize, truth: bool },
    Written { item: usize },
}

struct Test {
    b: Base,
    questions: Vec<Question>,
    keys: Vec<Graded>,
    result: Option<(usize, usize)>,
}

impl Test {
    fn new(mut b: Base, order: Vec<usize>, o: SessionOptions) -> Self {
        let mut kinds = Vec::new();
        if o.test_multiple_choice {
            kinds.push(0);
        }
        if o.test_true_false {
            kinds.push(1);
        }
        if o.test_written {
            kinds.push(2);
        }
        if kinds.is_empty() {
            kinds.push(0);
        }
        let n = o.test_questions.clamp(1, 200).min(order.len());
        let mut questions = Vec::new();
        let mut keys = Vec::new();
        for (q, &i) in order.iter().take(n).enumerate() {
            let mut kind = kinds[q % kinds.len()];
            if kind == 2 && !b.items[i].typeable() {
                kind = 0;
            }
            // Multiple choice needs at least one other answer.
            if kind == 0 && b.items.len() < 2 {
                kind = if b.items[i].typeable() { 2 } else { 1 };
            }
            let prompt = b.items[i].prompt.clone();
            match kind {
                0 => {
                    let (options, right) = b.options(i, OPTIONS);
                    questions.push(Question::MultipleChoice {
                        prompt,
                        options: options.iter().map(|&j| b.items[j].answer.clone()).collect(),
                    });
                    keys.push(Graded::Choice { item: i, right });
                }
                1 => {
                    let (options, right) = b.options(i, 2);
                    let truth = options.len() < 2 || b.rng.bool();
                    let statement = if truth {
                        b.items[i].answer.clone()
                    } else {
                        b.items[options[1 - right]].answer.clone()
                    };
                    questions.push(Question::TrueFalse { prompt, statement });
                    keys.push(Graded::TrueFalse { item: i, truth });
                }
                _ => {
                    questions.push(Question::Written { prompt });
                    keys.push(Graded::Written { item: i });
                }
            }
        }
        // Group by kind, as a printed test would be.
        let mut idx: Vec<usize> = (0..questions.len()).collect();
        idx.sort_by_key(|&q| match questions[q] {
            Question::TrueFalse { .. } => 0,
            Question::MultipleChoice { .. } => 1,
            Question::Written { .. } => 2,
        });
        let mut qs: Vec<Option<Question>> = questions.into_iter().map(Some).collect();
        let mut ks: Vec<Option<Graded>> = keys.into_iter().map(Some).collect();
        let questions = idx
            .iter()
            .map(|&q| qs[q].take().expect("each once"))
            .collect();
        let keys = idx
            .iter()
            .map(|&q| ks[q].take().expect("each once"))
            .collect();
        Test {
            b,
            questions,
            keys,
            result: None,
        }
    }
}

impl StudySession for Test {
    fn next(&mut self) -> Option<Prompt> {
        self.result.is_none().then(|| Prompt::Test {
            questions: self.questions.clone(),
        })
    }

    fn answer(&mut self, answer: Answer) -> Result<Feedback, SessionError> {
        if self.result.is_some() {
            return Err(SessionError::Finished);
        }
        let Answer::Test(answers) = answer else {
            return Err(SessionError::WrongAnswerKind);
        };
        let mut results = Vec::new();
        let mut log = Vec::new();
        for (q, key) in self.keys.iter().enumerate() {
            let given = answers.get(q).cloned().flatten();
            let (item, verdict, expected_choice, expected_bool) = match (key, given) {
                (Graded::Choice { item, right }, g) => (
                    *item,
                    verdict(g == Some(TestAnswer::Choice(*right))),
                    Some(*right),
                    None,
                ),
                (Graded::TrueFalse { item, truth }, g) => (
                    *item,
                    verdict(g == Some(TestAnswer::TrueFalse(*truth))),
                    None,
                    Some(*truth),
                ),
                (Graded::Written { item }, Some(TestAnswer::Text(t))) => {
                    (*item, self.b.check_text(*item, &t), None, None)
                }
                (Graded::Written { item }, _) => (*item, Verdict::Wrong, None, None),
            };
            let correct = verdict.counts_as_correct();
            log.push((self.b.items[item].card_id.clone(), correct));
            results.push(QuestionResult {
                correct,
                verdict,
                expected: self.b.items[item].answer.clone(),
                expected_choice,
                expected_bool,
            });
        }
        let right = results.iter().filter(|r| r.correct).count();
        let total = results.len();
        self.b.correct = right;
        self.b.wrong = total - right;
        self.result = Some((right, total));
        let score = (right * 100 + total / 2) / total.max(1);
        Ok(Feedback {
            correct: right == total,
            verdict: verdict(right == total),
            expected: Vec::new(),
            expected_choice: None,
            results,
            score: Some(score as u32),
            log,
        })
    }

    fn progress(&self) -> Progress {
        Progress {
            done: if self.result.is_some() {
                self.questions.len()
            } else {
                0
            },
            total: self.questions.len(),
            correct: self.b.correct,
            wrong: self.b.wrong,
        }
    }

    fn finished(&self) -> bool {
        self.result.is_some()
    }
}

#[cfg(test)]
mod tests;
