//! Starter courses bundled with the app, so anyone can study at once, free and offline:
//! each launch language from A1 to C1 (CEFR) and each premed subject (the MCAT outline for MCAT subjects).
//!
//! They're versioned data files (`starter/*.json`). Each lesson lists teaching slides and
//! flashcards; the quiz questions are made from the cards ([`lesson_from_cards`]). Unit
//! and lesson ids are fixed, so when a file's `version` goes up, an installed course is
//! rebuilt and keeps the learner's progress ([`Unit::keep_progress_from`]).
//!
//! The content is a first draft: a native speaker for each language and a qualified
//! reviewer for science should check it before a public release.

use std::sync::LazyLock;

use serde::{Deserialize, Serialize};
use study_ai_api::Subject;
use study_core::{Block, Language, Millis};

use crate::path::{Course, Origin, StarterRef, lesson_from_cards};
use crate::{Step, Unit};

#[derive(Debug, Clone, Deserialize)]
pub struct StarterCourse {
    /// Stable name, e.g. "es" or "premed-gen-chem".
    pub key: String,
    pub version: u32,
    pub title: String,
    pub description: String,
    pub subject: Subject,
    #[serde(default)]
    pub language: Option<Language>,
    pub units: Vec<StarterUnit>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct StarterUnit {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub summary: String,
    pub lessons: Vec<StarterLesson>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct StarterLesson {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub objectives: Vec<String>,
    #[serde(default)]
    pub teach: Vec<Slide>,
    /// Front and back.
    pub cards: Vec<[String; 2]>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Slide {
    pub title: String,
    /// Lines; "- " starts a bullet.
    pub body: String,
}

/// What the course list shows about a starter course.
#[derive(Debug, Clone, Serialize)]
pub struct StarterSummary {
    pub key: String,
    pub title: String,
    pub description: String,
    pub subject: Subject,
    pub language: Option<Language>,
    pub lessons: usize,
}

static CATALOG: LazyLock<Vec<StarterCourse>> = LazyLock::new(|| {
    [
        include_str!("../starter/languages.json"),
        include_str!("../starter/premed.json"),
    ]
    .iter()
    .flat_map(|s| {
        serde_json::from_str::<Vec<StarterCourse>>(s).expect("bundled starter courses parse")
    })
    .collect()
});

/// Every bundled starter course: the languages first, then premed.
pub fn catalog() -> &'static [StarterCourse] {
    &CATALOG
}

pub fn find(key: &str) -> Option<&'static StarterCourse> {
    catalog().iter().find(|c| c.key == key)
}

impl StarterCourse {
    pub fn summary(&self) -> StarterSummary {
        StarterSummary {
            key: self.key.clone(),
            title: self.title.clone(),
            description: self.description.clone(),
            subject: self.subject,
            language: self.language,
            lessons: self.units.iter().map(|u| u.lessons.len()).sum(),
        }
    }

    pub fn unit_id(&self, unit: &StarterUnit) -> String {
        format!("starter-{}-{}", self.key, unit.id)
    }

    /// The course's units, ready to study.
    pub fn units(&self, now: Millis) -> Vec<Unit> {
        self.units
            .iter()
            .map(|u| {
                let pool: Vec<_> = u.lessons.iter().flat_map(|l| sides(&l.cards)).collect();
                let unit_id = self.unit_id(u);
                Unit {
                    id: unit_id.clone(),
                    title: u.title.clone(),
                    summary: u.summary.clone(),
                    material_id: None,
                    pages: Vec::new(),
                    subject: self.subject,
                    language: self.language,
                    lessons: u
                        .lessons
                        .iter()
                        .map(|l| {
                            let teach = l
                                .teach
                                .iter()
                                .map(|s| Step::Teach {
                                    title: s.title.clone(),
                                    body: vec![Block::text(s.body.trim())],
                                })
                                .collect();
                            lesson_from_cards(
                                format!("{unit_id}-{}", l.id),
                                &l.title,
                                l.objectives.clone(),
                                teach,
                                &sides(&l.cards),
                                &pool,
                            )
                        })
                        .collect(),
                    deck_id: None,
                    created_at: now,
                    updated_at: now,
                }
            })
            .collect()
    }

    /// A new course for this starter, pointing at the units from [`Self::units`].
    pub fn course(&self, now: Millis) -> Course {
        let mut c = Course::new(&self.title, self.subject, self.language, now);
        c.description = self.description.clone();
        c.origin = Origin::Starter;
        c.starter = Some(StarterRef {
            key: self.key.clone(),
            version: self.version,
        });
        c.units = self.units.iter().map(|u| self.unit_id(u)).collect();
        c
    }
}

fn sides(cards: &[[String; 2]]) -> Vec<(Vec<Block>, Vec<Block>)> {
    cards
        .iter()
        .map(|[f, b]| (vec![Block::text(f.trim())], vec![Block::text(b.trim())]))
        .collect()
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn every_launch_language_and_premed_subject_has_a_course() {
        let langs: HashSet<_> = catalog().iter().filter_map(|c| c.language).collect();
        for l in Language::ALL {
            assert!(langs.contains(&l), "no starter course for {l:?}");
        }
        let premed = catalog()
            .iter()
            .filter(|c| c.subject == Subject::Science)
            .count();
        assert_eq!(premed, 12);
    }

    #[test]
    fn starter_courses_are_well_formed() {
        let mut keys = HashSet::new();
        for c in catalog() {
            assert!(keys.insert(&c.key), "duplicate key {}", c.key);
            assert!(c.version >= 1);
            assert!(!c.title.trim().is_empty() && !c.description.trim().is_empty());
            let units = c.units(0);
            let mut ids = HashSet::new();
            for u in &units {
                assert!(ids.insert(u.id.clone()), "{}: duplicate unit id", c.key);
                for l in &u.lessons {
                    assert!(ids.insert(l.id.clone()), "{}: duplicate lesson id", c.key);
                    let cards = l.steps.iter().filter(|s| matches!(s, Step::Card { .. }));
                    let quizzes = l.steps.iter().filter(|s| matches!(s, Step::Quiz { .. }));
                    assert!(cards.count() >= 4, "{}/{}: too few cards", c.key, l.title);
                    assert!(
                        quizzes.count() >= 4,
                        "{}/{}: too few questions",
                        c.key,
                        l.title
                    );
                    for s in &l.steps {
                        if let Step::Quiz { options, .. } = s {
                            assert_eq!(options.len(), 4, "{}/{}: {options:?}", c.key, l.title);
                        }
                    }
                }
            }
            let course = c.course(0);
            assert_eq!(
                course.units,
                units.iter().map(|u| u.id.clone()).collect::<Vec<_>>()
            );
            assert!(find(&c.key).is_some());
        }
    }
}
