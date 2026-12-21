//! Lessons, Duolingo style: a **unit** is a short course of **lessons**, and a lesson is a
//! few minutes of **steps**: teaching slides, flashcards to keep, and quiz questions.
//!
//! Units come from the learner's own material (a PDF or photos), planned by the AI tutor
//! ([`Unit::from_plan`]), and steps can show pictures cut from that material. Units line
//! up into courses ([`path`]), which also come bundled ([`starter`]).
//!
//! - [`context`]: which pages of the material go to the AI with a question.
//! - [`path`]: courses, unlocking lessons in order, and XP.
//! - [`starter`]: the starter courses bundled with the app.

pub mod context;
pub mod path;
pub mod starter;

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use study_ai_api::{LessonPlan, PlannedStep, Subject};
use study_core::{Block, Language, Millis, Side, new_id};

/// A picture from the material, as a lesson step can show it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Picture {
    /// sha256 of the image in the media store.
    pub media: String,
    /// Caption, used as the image description for screen readers.
    pub caption: String,
}

impl Picture {
    pub fn block(&self) -> Block {
        Block::Image {
            media: self.media.clone(),
            alt: (!self.caption.trim().is_empty()).then(|| self.caption.trim().to_string()),
            crop: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Unit {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub summary: String,
    /// The material it was made from, if any.
    #[serde(default)]
    pub material_id: Option<String>,
    /// Pages of the material it covers, as labels ("Page 1", "Photo 2").
    #[serde(default)]
    pub pages: Vec<String>,
    #[serde(default)]
    pub subject: Subject,
    #[serde(default)]
    pub language: Option<Language>,
    pub lessons: Vec<Lesson>,
    /// The deck its flashcards came from, when made from a deck (so finishing a lesson
    /// doesn't add them again).
    #[serde(default)]
    pub deck_id: Option<String>,
    pub created_at: Millis,
    pub updated_at: Millis,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Lesson {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub objectives: Vec<String>,
    pub steps: Vec<Step>,
    /// When it was last finished.
    #[serde(default)]
    pub completed_at: Option<Millis>,
    /// Share of quiz questions right on the best run, 0 to 1.
    #[serde(default)]
    pub best_score: Option<f32>,
}

/// One screen of a lesson. Every side can mix text and pictures.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Step {
    /// A teaching slide.
    Teach { title: String, body: Side },
    /// A flashcard: shown, flipped, and can be saved to a deck for spaced repetition.
    Card { front: Side, back: Side },
    /// A multiple-choice question; `answer` is the index of the right option.
    Quiz {
        prompt: Side,
        options: Vec<String>,
        answer: u32,
        #[serde(default)]
        explanation: String,
    },
}

fn text(s: &str) -> Option<Block> {
    let s = s.trim();
    (!s.is_empty()).then(|| Block::text(s))
}

impl Step {
    /// The step from the AI's plan, with its picture (looked up by figure id) in place.
    /// Pictures go after the text on slides and quiz questions, and first on a card's front
    /// so the card asks about the picture.
    pub fn from_planned(step: &PlannedStep, pictures: &HashMap<String, Picture>) -> Step {
        let pic = step
            .figure()
            .and_then(|id| pictures.get(id))
            .map(Picture::block);
        match step {
            PlannedStep::Teach { title, body, .. } => Step::Teach {
                title: title.trim().to_string(),
                body: text(body).into_iter().chain(pic).collect(),
            },
            PlannedStep::Card { front, back, .. } => Step::Card {
                front: pic.into_iter().chain(text(front)).collect(),
                back: text(back).into_iter().collect(),
            },
            PlannedStep::Quiz {
                question,
                options,
                answer,
                explanation,
                ..
            } => Step::Quiz {
                prompt: text(question).into_iter().chain(pic).collect(),
                options: options.clone(),
                answer: *answer,
                explanation: explanation.trim().to_string(),
            },
        }
    }
}

impl Unit {
    /// A unit from the AI's lesson plan. `pictures` maps the figure ids sent with the
    /// request to the pictures they stand for; unknown ids are left out.
    pub fn from_plan(
        plan: &LessonPlan,
        pictures: &HashMap<String, Picture>,
        subject: Subject,
        language: Option<Language>,
        now: Millis,
    ) -> Unit {
        Unit {
            id: new_id(),
            title: plan.title.trim().to_string(),
            summary: plan.summary.trim().to_string(),
            material_id: None,
            pages: Vec::new(),
            subject,
            language,
            lessons: plan
                .lessons
                .iter()
                .map(|l| Lesson {
                    id: new_id(),
                    title: l.title.trim().to_string(),
                    objectives: l.objectives.clone(),
                    steps: l
                        .steps
                        .iter()
                        .map(|s| Step::from_planned(s, pictures))
                        .collect(),
                    completed_at: None,
                    best_score: None,
                })
                .collect(),
            deck_id: None,
            created_at: now,
            updated_at: now,
        }
    }

    /// The flashcards in a lesson (or the whole unit, with `None`), front and back, to save
    /// to a deck for spaced repetition.
    pub fn cards(&self, lesson: Option<&str>) -> Vec<(Side, Side)> {
        self.lessons
            .iter()
            .filter(|l| lesson.is_none_or(|id| l.id == id))
            .flat_map(|l| &l.steps)
            .filter_map(|s| match s {
                Step::Card { front, back } => Some((front.clone(), back.clone())),
                _ => None,
            })
            .collect()
    }

    /// Record a finished lesson and its quiz score (right answers / questions, or `None`
    /// when it had no questions). Keeps the best score. Returns false if there's no such
    /// lesson.
    pub fn complete(&mut self, lesson: &str, score: Option<f32>, now: Millis) -> bool {
        let Some(l) = self.lessons.iter_mut().find(|l| l.id == lesson) else {
            return false;
        };
        l.completed_at = Some(now);
        if let Some(s) = score {
            let s = s.clamp(0.0, 1.0);
            l.best_score = Some(l.best_score.map_or(s, |b| b.max(s)));
        }
        self.updated_at = now;
        true
    }

    /// Lessons finished at least once.
    pub fn done(&self) -> usize {
        self.lessons
            .iter()
            .filter(|l| l.completed_at.is_some())
            .count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use study_ai_api::PlannedLesson;

    fn plan() -> LessonPlan {
        LessonPlan {
            title: " Mitosis ".into(),
            summary: "How cells divide.".into(),
            lessons: vec![PlannedLesson {
                title: "Phases".into(),
                objectives: vec!["Name the phases".into()],
                steps: vec![
                    PlannedStep::Teach {
                        title: "Four phases".into(),
                        body: "- Prophase\n- Metaphase".into(),
                        figure: Some("f1".into()),
                    },
                    PlannedStep::Card {
                        front: "Name the phase shown".into(),
                        back: "Metaphase".into(),
                        figure: Some("f1".into()),
                    },
                    PlannedStep::Card {
                        front: "First phase?".into(),
                        back: "Prophase".into(),
                        figure: Some("f404".into()),
                    },
                    PlannedStep::Quiz {
                        question: "Which comes first?".into(),
                        options: vec!["Anaphase".into(), "Prophase".into()],
                        answer: 1,
                        explanation: "It starts mitosis.".into(),
                        figure: None,
                    },
                ],
            }],
        }
    }

    fn pictures() -> HashMap<String, Picture> {
        HashMap::from([(
            "f1".to_string(),
            Picture {
                media: "a".repeat(64),
                caption: "Figure 1. Mitosis".into(),
            },
        )])
    }

    #[test]
    fn plans_become_units_with_pictures() {
        let unit = Unit::from_plan(&plan(), &pictures(), Subject::Science, None, 5);
        assert_eq!(unit.title, "Mitosis");
        let steps = &unit.lessons[0].steps;
        let img = Block::Image {
            media: "a".repeat(64),
            alt: Some("Figure 1. Mitosis".into()),
            crop: None,
        };
        assert_eq!(
            steps[0],
            Step::Teach {
                title: "Four phases".into(),
                body: vec![Block::text("- Prophase\n- Metaphase"), img.clone()],
            }
        );
        assert_eq!(
            steps[1],
            Step::Card {
                front: vec![img, Block::text("Name the phase shown")],
                back: vec![Block::text("Metaphase")],
            }
        );
        // An unknown picture is simply not shown.
        assert_eq!(
            steps[2],
            Step::Card {
                front: vec![Block::text("First phase?")],
                back: vec![Block::text("Prophase")],
            }
        );
        assert!(matches!(steps[3], Step::Quiz { answer: 1, .. }));
        assert_eq!(unit.cards(None).len(), 2);
        assert_eq!(unit.cards(Some("nope")).len(), 0);
    }

    #[test]
    fn completing_keeps_the_best_score() {
        let mut unit = Unit::from_plan(&plan(), &pictures(), Subject::General, None, 0);
        let id = unit.lessons[0].id.clone();
        assert_eq!(unit.done(), 0);
        assert!(unit.complete(&id, Some(0.5), 10));
        assert!(unit.complete(&id, Some(0.25), 20));
        assert!(unit.complete(&id, Some(7.0), 30));
        assert_eq!(unit.lessons[0].best_score, Some(1.0));
        assert_eq!(unit.lessons[0].completed_at, Some(30));
        assert_eq!(unit.done(), 1);
        assert!(!unit.complete("missing", None, 40));
        let json = serde_json::to_string(&unit).unwrap();
        assert_eq!(serde_json::from_str::<Unit>(&json).unwrap(), unit);
    }
}
