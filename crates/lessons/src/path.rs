//! Lesson paths: a **course** lines units up into one path, Duolingo style. Lessons unlock
//! in order: the next one opens once the one before is passed. Finishing a lesson earns
//! XP, and any study day (a lesson or spaced repetition) keeps the streak going.
//!
//! Courses come from the bundled starter courses ([`crate::starter`]), the learner's decks
//! ([`Unit::from_cards`]), their material or a topic (AI lesson plans), or units they
//! gather by hand. The path never needs to know which.

use serde::{Deserialize, Serialize};
use study_ai_api::Subject;
use study_core::{Block, Language, Millis, Side, new_id};

use crate::{Lesson, Step, Unit};

/// Share of quiz questions to get right to pass a lesson and open the next one.
pub const PASS_SCORE: f32 = 0.7;
/// XP for finishing a lesson, and the bonus for getting every question right.
pub const LESSON_XP: u32 = 10;
pub const PERFECT_BONUS_XP: u32 = 5;
/// Flashcards per lesson when lessons are made from a deck.
pub const CARDS_PER_LESSON: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    /// Bundled with the app.
    Starter,
    /// Gathered by the learner.
    User,
}

/// Which bundled course (and which version of it) a course was installed from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StarterRef {
    pub key: String,
    pub version: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Course {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub description: String,
    pub origin: Origin,
    #[serde(default)]
    pub subject: Subject,
    #[serde(default)]
    pub language: Option<Language>,
    #[serde(default)]
    pub starter: Option<StarterRef>,
    /// Unit ids, in path order.
    #[serde(default)]
    pub units: Vec<String>,
    /// The deck that finished lessons' flashcards go to, made on first need.
    #[serde(default)]
    pub deck_id: Option<String>,
    pub created_at: Millis,
    pub updated_at: Millis,
}

impl Course {
    pub fn new(title: &str, subject: Subject, language: Option<Language>, now: Millis) -> Course {
        Course {
            id: new_id(),
            title: title.trim().to_string(),
            description: String::new(),
            origin: Origin::User,
            subject,
            language,
            starter: None,
            units: Vec::new(),
            deck_id: None,
            created_at: now,
            updated_at: now,
        }
    }

    /// Premed and medicine courses need the medical disclaimer acknowledged first.
    pub fn is_medical(&self) -> bool {
        matches!(self.subject, Subject::Science | Subject::Medicine)
    }

    pub fn add_unit(&mut self, unit_id: &str, now: Millis) {
        if !self.units.iter().any(|u| u == unit_id) {
            self.units.push(unit_id.to_string());
            self.updated_at = now;
        }
    }

    pub fn remove_unit(&mut self, unit_id: &str, now: Millis) -> bool {
        let before = self.units.len();
        self.units.retain(|u| u != unit_id);
        self.updated_at = now;
        self.units.len() != before
    }

    /// Move a unit one place earlier (`up`) or later in the path. False at either end.
    pub fn move_unit(&mut self, unit_id: &str, up: bool, now: Millis) -> bool {
        let Some(i) = self.units.iter().position(|u| u == unit_id) else {
            return false;
        };
        let j = if up { i.checked_sub(1) } else { Some(i + 1) };
        match j {
            Some(j) if j < self.units.len() => {
                self.units.swap(i, j);
                self.updated_at = now;
                true
            }
            _ => false,
        }
    }
}

impl Lesson {
    /// Finished with a passing score (or finished, when it has no questions).
    pub fn passed(&self) -> bool {
        self.completed_at.is_some() && self.best_score.is_none_or(|s| s >= PASS_SCORE)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LessonState {
    /// Passed; can be done again any time.
    Done,
    /// The next lesson on the path.
    Next,
    /// Opens once the lessons before it are passed.
    Locked,
}

/// The state of every lesson on a path (units in order), shaped like the units.
pub fn path_states(units: &[Unit]) -> Vec<Vec<LessonState>> {
    let mut open = true;
    units
        .iter()
        .map(|u| {
            u.lessons
                .iter()
                .map(|l| {
                    if l.passed() {
                        LessonState::Done
                    } else if open {
                        open = false;
                        LessonState::Next
                    } else {
                        LessonState::Locked
                    }
                })
                .collect()
        })
        .collect()
}

/// The next lesson on a path: (unit id, lesson id), or `None` when all are passed.
pub fn next_lesson(units: &[Unit]) -> Option<(&Unit, &Lesson)> {
    units
        .iter()
        .flat_map(|u| u.lessons.iter().map(move |l| (u, l)))
        .find(|(_, l)| !l.passed())
}

impl Unit {
    /// Placement: mark every lesson not yet passed as passed, because the learner showed
    /// on a placement test that they already know this unit. Scores they earned stay;
    /// a failing one is cleared so the lesson counts as passed.
    pub fn place(&mut self, now: Millis) {
        for l in self.lessons.iter_mut().filter(|l| !l.passed()) {
            l.completed_at = Some(now);
            if l.best_score.is_some_and(|s| s < PASS_SCORE) {
                l.best_score = None;
            }
        }
        self.updated_at = now;
    }
}

/// XP for finishing a lesson with this quiz score (`None` without questions).
pub fn lesson_xp(score: Option<f32>) -> u32 {
    LESSON_XP
        + if score.is_some_and(|s| s >= 1.0) {
            PERFECT_BONUS_XP
        } else {
            0
        }
}

/// The text blocks of a side, for quiz options.
fn side_text(side: &[Block]) -> String {
    side.iter()
        .filter_map(|b| match b {
            Block::Text { text } => Some(text.trim()),
            _ => None,
        })
        .filter(|t| !t.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// A multiple-choice question for card `i` of `cards`: show one side, pick the other
/// from up to four options. Wrong options are the matching sides of the lesson's other
/// cards, then of cards in `pool`. Even-numbered cards ask front to back, odd ones back to
/// front, so both directions get practice. `None` when the answer has no text or there's
/// nothing to mix it with.
fn quiz_for(i: usize, cards: &[(Side, Side)], pool: &[(Side, Side)]) -> Option<Step> {
    let card = &cards[i];
    let forward = i.is_multiple_of(2);
    let pick = |c: &(Side, Side)| side_text(if forward { &c.1 } else { &c.0 });
    let prompt = if forward {
        card.0.clone()
    } else {
        card.1.clone()
    };
    let answer = pick(card);
    if answer.is_empty() {
        return None;
    }
    let n = cards.len();
    // The lesson's own cards first, starting after this one so each question differs.
    let others = (1..n).map(|k| &cards[(i + k) % n]).chain(pool);
    let mut wrong: Vec<String> = Vec::new();
    for other in others {
        let other = pick(other);
        if !other.is_empty() && other != answer && !wrong.contains(&other) {
            wrong.push(other);
            if wrong.len() == 3 {
                break;
            }
        }
    }
    if wrong.is_empty() {
        return None;
    }
    let at = (i * 7 + 1) % (wrong.len() + 1);
    let mut options = wrong;
    options.insert(at, answer.clone());
    let shown = side_text(&prompt);
    let explanation = if shown.is_empty() {
        String::new()
    } else {
        format!("“{shown}” → “{answer}”")
    };
    Some(Step::Quiz {
        prompt,
        options,
        answer: at as u32,
        explanation,
    })
}

/// A lesson that shows its flashcards, then asks about each one. `pool` holds the cards
/// wrong answers may come from (the whole unit, so there's enough variety).
pub fn lesson_from_cards(
    id: String,
    title: &str,
    objectives: Vec<String>,
    teach: Vec<Step>,
    cards: &[(Side, Side)],
    pool: &[(Side, Side)],
) -> Lesson {
    let card_steps = cards.iter().map(|(f, b)| Step::Card {
        front: f.clone(),
        back: b.clone(),
    });
    let quizzes = (0..cards.len()).filter_map(|i| quiz_for(i, cards, pool));
    Lesson {
        id,
        title: title.trim().to_string(),
        objectives,
        steps: teach.into_iter().chain(card_steps).chain(quizzes).collect(),
        completed_at: None,
        best_score: None,
    }
}

impl Unit {
    /// A unit from existing flashcards (a deck), [`CARDS_PER_LESSON`] to a lesson.
    pub fn from_cards(
        title: &str,
        cards: &[(Side, Side)],
        subject: Subject,
        language: Option<Language>,
        now: Millis,
    ) -> Unit {
        let lessons = cards
            .chunks(CARDS_PER_LESSON)
            .enumerate()
            .map(|(i, chunk)| {
                lesson_from_cards(
                    new_id(),
                    &format!("Part {}", i + 1),
                    Vec::new(),
                    Vec::new(),
                    chunk,
                    cards,
                )
            })
            .collect();
        Unit {
            id: new_id(),
            title: title.trim().to_string(),
            summary: String::new(),
            material_id: None,
            pages: Vec::new(),
            subject,
            language,
            lessons,
            deck_id: None,
            created_at: now,
            updated_at: now,
        }
    }

    /// Carry progress over from an older copy of this unit (a starter course update):
    /// lessons with the same id keep their best score and when they were finished.
    pub fn keep_progress_from(&mut self, old: &Unit) {
        for l in &mut self.lessons {
            if let Some(o) = old.lessons.iter().find(|o| o.id == l.id) {
                l.completed_at = o.completed_at;
                l.best_score = o.best_score;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(f: &str, b: &str) -> (Side, Side) {
        (vec![Block::text(f)], vec![Block::text(b)])
    }

    fn deck() -> Vec<(Side, Side)> {
        (1..=10)
            .map(|i| card(&format!("q{i}"), &format!("a{i}")))
            .collect()
    }

    #[test]
    fn placement_passes_every_lesson_and_keeps_good_scores() {
        let mut unit = Unit::from_cards("Verbs", &deck(), Subject::Language, None, 0);
        unit.complete(&unit.lessons[0].id.clone(), Some(0.9), 1);
        unit.complete(&unit.lessons[1].id.clone(), Some(0.2), 1);
        unit.place(2);
        assert!(unit.lessons.iter().all(|l| l.passed()));
        assert_eq!(unit.lessons[0].best_score, Some(0.9));
        assert_eq!(unit.lessons[0].completed_at, Some(1));
        assert_eq!(unit.lessons[1].best_score, None);
    }

    #[test]
    fn decks_become_lessons_with_quizzes() {
        let unit = Unit::from_cards("Verbs", &deck(), Subject::Language, None, 0);
        assert_eq!(unit.lessons.len(), 2);
        assert_eq!(unit.lessons[0].title, "Part 1");
        let l = &unit.lessons[0];
        let cards = l.steps.iter().filter(|s| matches!(s, Step::Card { .. }));
        assert_eq!(cards.count(), CARDS_PER_LESSON);
        let quizzes: Vec<_> = l
            .steps
            .iter()
            .filter_map(|s| match s {
                Step::Quiz {
                    prompt,
                    options,
                    answer,
                    ..
                } => Some((prompt, options, *answer)),
                _ => None,
            })
            .collect();
        assert_eq!(quizzes.len(), CARDS_PER_LESSON);
        // Card 0 asks front → back, card 1 back → front.
        let (p0, o0, a0) = &quizzes[0];
        assert_eq!(p0, &&vec![Block::text("q1")]);
        assert_eq!(o0[*a0 as usize], "a1");
        assert_eq!(o0.len(), 4);
        let (p1, o1, a1) = &quizzes[1];
        assert_eq!(p1, &&vec![Block::text("a2")]);
        assert_eq!(o1[*a1 as usize], "q2");
        for (_, o, _) in &quizzes {
            let mut seen = o.to_vec();
            seen.sort();
            seen.dedup();
            assert_eq!(seen.len(), o.len(), "options repeat: {o:?}");
        }
    }

    #[test]
    fn quizzes_need_text_and_something_to_mix_with() {
        let pic = (
            vec![Block::text("Which organ?")],
            vec![Block::Image {
                media: "a".repeat(64),
                alt: None,
                crop: None,
            }],
        );
        assert!(quiz_for(0, std::slice::from_ref(&pic), &deck()).is_none());
        let only = [card("q", "a")];
        assert!(quiz_for(0, &only, &only).is_none());
    }

    fn unit_with(lessons: usize) -> Unit {
        let mut u = Unit::from_cards("U", &deck(), Subject::General, None, 0);
        u.lessons.truncate(lessons);
        u
    }

    #[test]
    fn lessons_unlock_in_order() {
        let mut a = unit_with(2);
        let b = unit_with(2);
        use LessonState::*;
        assert_eq!(
            path_states(&[a.clone(), b.clone()]),
            vec![vec![Next, Locked], vec![Locked, Locked]]
        );
        let first = a.lessons[0].id.clone();
        a.complete(&first, Some(0.5), 1);
        assert!(!a.lessons[0].passed(), "below the pass score");
        assert_eq!(path_states(std::slice::from_ref(&a))[0], vec![Next, Locked]);
        a.complete(&first, Some(PASS_SCORE), 2);
        let second = a.lessons[1].id.clone();
        a.complete(&second, None, 3);
        let units = [a, b];
        assert_eq!(
            path_states(&units),
            vec![vec![Done, Done], vec![Next, Locked]]
        );
        let (u, l) = next_lesson(&units).unwrap();
        assert_eq!(
            (u.id.as_str(), l.id.as_str()),
            (units[1].id.as_str(), units[1].lessons[0].id.as_str())
        );
    }

    #[test]
    fn xp_rewards_finishing_and_perfect_runs() {
        assert_eq!(lesson_xp(None), 10);
        assert_eq!(lesson_xp(Some(0.4)), 10);
        assert_eq!(lesson_xp(Some(1.0)), 15);
    }

    #[test]
    fn courses_reorder_units() {
        let mut c = Course::new(" Mine ", Subject::General, None, 0);
        assert_eq!(c.title, "Mine");
        for id in ["a", "b", "c", "a"] {
            c.add_unit(id, 1);
        }
        assert_eq!(c.units, ["a", "b", "c"]);
        assert!(c.move_unit("c", true, 2));
        assert!(!c.move_unit("a", true, 2));
        assert!(!c.move_unit("b", false, 2));
        assert_eq!(c.units, ["a", "c", "b"]);
        assert!(c.remove_unit("c", 3));
        assert!(!c.remove_unit("zz", 3));
        assert_eq!(c.units, ["a", "b"]);
    }

    #[test]
    fn updates_keep_progress() {
        let mut old = unit_with(2);
        let id = old.lessons[1].id.clone();
        old.complete(&id, Some(0.9), 5);
        let mut new = old.clone();
        for l in &mut new.lessons {
            l.completed_at = None;
            l.best_score = None;
        }
        new.lessons[0].id = "renamed".into();
        new.keep_progress_from(&old);
        assert_eq!(new.lessons[1].best_score, Some(0.9));
        assert_eq!(new.lessons[1].completed_at, Some(5));
        assert_eq!(new.lessons[0].completed_at, None);
    }
}
