//! Courses: Duolingo-style lesson paths, the bundled starter courses, XP and streaks.
//! The logic is in `study_lessons::path` and `study_storage::courses`; this only wires
//! it to the UI.

use serde::Serialize;
use study_ai_api::{LessonPlanRequest, LessonPlanResponse, Subject};
use study_core::{BASIC, Language};
use study_lessons::Unit;
use study_lessons::path::{Course, LessonState, lesson_xp, next_lesson, path_states};
use study_lessons::starter::{self, StarterSummary};
use study_storage::courses::Progress;
use study_storage::{Collection, StorageError};
use tauri::State;

use crate::tutor::{lang_code, lesson_drafts};
use crate::{AppState, CmdResult, day_window, now_ms, with_col};

/// Set once the learner has acknowledged the medical disclaimer.
const MEDICAL_OK_SETTING: &str = "medical_disclaimer_ok";

#[derive(Serialize)]
pub struct NextLesson {
    unit_id: String,
    lesson_id: String,
    title: String,
}

#[derive(Serialize)]
pub struct CourseSummary {
    course: Course,
    lessons: usize,
    done: usize,
    next: Option<NextLesson>,
}

#[derive(Serialize)]
pub struct Home {
    courses: Vec<CourseSummary>,
    /// Starter courses not added yet.
    starters: Vec<StarterSummary>,
    progress: Progress,
    medical_ok: bool,
}

#[derive(Serialize)]
pub struct CourseView {
    course: Course,
    units: Vec<Unit>,
    /// Per unit, per lesson.
    states: Vec<Vec<LessonState>>,
    medical_ok: bool,
}

fn summary(c: &Collection, course: Course) -> Result<CourseSummary, StorageError> {
    let units = c.course_units(&course)?;
    let lessons = units.iter().map(|u| u.lessons.len()).sum();
    let done = units
        .iter()
        .flat_map(|u| &u.lessons)
        .filter(|l| l.passed())
        .count();
    let next = next_lesson(&units).map(|(u, l)| NextLesson {
        unit_id: u.id.clone(),
        lesson_id: l.id.clone(),
        title: l.title.clone(),
    });
    Ok(CourseSummary {
        course,
        lessons,
        done,
        next,
    })
}

fn medical_ok(c: &Collection) -> Result<bool, StorageError> {
    Ok(c.setting(MEDICAL_OK_SETTING)?.is_some())
}

fn view(c: &Collection, course: Course) -> Result<CourseView, StorageError> {
    let units = c.course_units(&course)?;
    Ok(CourseView {
        states: path_states(&units),
        units,
        course,
        medical_ok: medical_ok(c)?,
    })
}

/// The Learn screen: the learner's courses, starter courses to add, XP and streak.
#[tauri::command]
pub async fn list_courses(state: State<'_, AppState>) -> CmdResult<Home> {
    with_col(&state, |c| {
        c.update_starters(now_ms())?;
        let courses: Vec<Course> = c.courses()?;
        let installed: Vec<&str> = courses
            .iter()
            .filter_map(|x| x.starter.as_ref().map(|s| s.key.as_str()))
            .collect();
        let starters = starter::catalog()
            .iter()
            .filter(|s| !installed.contains(&s.key.as_str()))
            .map(|s| s.summary())
            .collect();
        let courses = courses
            .into_iter()
            .map(|x| summary(c, x))
            .collect::<Result<_, _>>()?;
        Ok(Home {
            courses,
            starters,
            progress: c.progress(day_window())?,
            medical_ok: medical_ok(c)?,
        })
    })
    .await
}

#[tauri::command]
pub async fn start_starter(key: String, state: State<'_, AppState>) -> CmdResult<Course> {
    let s = starter::find(&key).ok_or("That starter course isn't in this version of the app.")?;
    with_col(&state, move |c| c.install_starter(s, now_ms())).await
}

#[tauri::command]
pub async fn create_course(
    title: String,
    subject: Subject,
    language: Option<Language>,
    state: State<'_, AppState>,
) -> CmdResult<Course> {
    if title.trim().is_empty() {
        return Err("Give the course a name.".into());
    }
    with_col(&state, move |c| {
        let course = Course::new(&title, subject, language, now_ms());
        c.save_course(&course)?;
        Ok(course)
    })
    .await
}

#[tauri::command]
pub async fn get_course(id: String, state: State<'_, AppState>) -> CmdResult<CourseView> {
    with_col(&state, move |c| {
        let course = c.course(&id)?;
        view(c, course)
    })
    .await
}

#[tauri::command]
pub async fn rename_course(
    id: String,
    title: String,
    state: State<'_, AppState>,
) -> CmdResult<CourseView> {
    if title.trim().is_empty() {
        return Err("Give the course a name.".into());
    }
    with_col(&state, move |c| {
        let mut course = c.course(&id)?;
        course.title = title.trim().to_string();
        course.updated_at = now_ms();
        c.save_course(&course)?;
        view(c, course)
    })
    .await
}

#[tauri::command]
pub async fn delete_course(id: String, state: State<'_, AppState>) -> CmdResult<()> {
    with_col(&state, move |c| c.delete_course(&id, now_ms())).await
}

/// Put a unit that already exists (one made from material) on a course's path.
#[tauri::command]
pub async fn course_add_unit(
    course_id: String,
    unit_id: String,
    state: State<'_, AppState>,
) -> CmdResult<CourseView> {
    with_col(&state, move |c| {
        c.unit(&unit_id)?;
        let mut course = c.course(&course_id)?;
        course.add_unit(&unit_id, now_ms());
        c.save_course(&course)?;
        view(c, course)
    })
    .await
}

/// Take a unit off the path. A unit that belongs to no material and no other course is
/// deleted with it; one made from material stays in the Tutor.
#[tauri::command]
pub async fn course_remove_unit(
    course_id: String,
    unit_id: String,
    state: State<'_, AppState>,
) -> CmdResult<CourseView> {
    with_col(&state, move |c| {
        let now = now_ms();
        let mut course = c.course(&course_id)?;
        course.remove_unit(&unit_id, now);
        c.save_course(&course)?;
        let elsewhere = c.courses()?.iter().any(|o| o.units.contains(&unit_id));
        if let Ok(u) = c.unit(&unit_id)
            && u.material_id.is_none()
            && !elsewhere
        {
            c.delete_unit(&unit_id, now)?;
        }
        view(c, course)
    })
    .await
}

#[tauri::command]
pub async fn course_move_unit(
    course_id: String,
    unit_id: String,
    up: bool,
    state: State<'_, AppState>,
) -> CmdResult<CourseView> {
    with_col(&state, move |c| {
        let mut course = c.course(&course_id)?;
        course.move_unit(&unit_id, up, now_ms());
        c.save_course(&course)?;
        view(c, course)
    })
    .await
}

/// A unit of lessons from one of the learner's decks: its cards, then questions on them.
#[tauri::command]
pub async fn course_unit_from_deck(
    course_id: String,
    deck_id: String,
    state: State<'_, AppState>,
) -> CmdResult<CourseView> {
    with_col(&state, move |c| {
        let now = now_ms();
        let mut course = c.course(&course_id)?;
        let deck = c.deck(&deck_id)?;
        let (items, _) = c.study_items(&deck_id)?;
        if items.is_empty() {
            return Err(StorageError::NothingToStudy);
        }
        let cards: Vec<_> = items.into_iter().map(|i| (i.prompt, i.answer)).collect();
        let mut unit = Unit::from_cards(
            &deck.name,
            &cards,
            course.subject,
            deck.settings.language.or(course.language),
            now,
        );
        unit.deck_id = Some(deck.id);
        c.save_unit(&unit)?;
        course.add_unit(&unit.id, now);
        c.save_course(&course)?;
        view(c, course)
    })
    .await
}

/// A unit the AI plans on a topic the learner names ("Spanish A1 travel"). Uses one of
/// the plan's AI lessons.
#[tauri::command]
pub async fn course_unit_from_topic(
    course_id: String,
    topic: String,
    lessons: u32,
    state: State<'_, AppState>,
) -> CmdResult<CourseView> {
    state.ai.require_sign_in()?;
    let topic = topic.trim().to_string();
    if topic.is_empty() {
        return Err("Say what the lessons should teach.".into());
    }
    let id = course_id.clone();
    let course = with_col(&state, move |c| c.course(&id)).await?;
    let req = LessonPlanRequest {
        title: course.title.chars().take(200).collect(),
        excerpts: Vec::new(),
        figures: Vec::new(),
        subject: course.subject,
        language: lang_code(course.language),
        focus: None,
        lessons,
        topic: Some(topic.chars().take(200).collect()),
    };
    let res: LessonPlanResponse = state.ai.post("/v1/ai/lessons", &req).await?;
    with_col(&state, move |c| {
        let now = now_ms();
        let mut course = c.course(&course_id)?;
        let unit = Unit::from_plan(
            &res.plan,
            &Default::default(),
            course.subject,
            course.language,
            now,
        );
        c.save_unit(&unit)?;
        course.add_unit(&unit.id, now);
        c.save_course(&course)?;
        view(c, course)
    })
    .await
}

/// Placement test result: the learner knows these units, so their lessons count as
/// passed and the path opens at the first unit after them. No XP and no flashcards for
/// skipped lessons; they can still be played or reviewed any time.
#[tauri::command]
pub async fn place_in_course(
    course_id: String,
    unit_ids: Vec<String>,
    state: State<'_, AppState>,
) -> CmdResult<CourseView> {
    with_col(&state, move |c| {
        let now = now_ms();
        let course = c.course(&course_id)?;
        for id in course.units.iter().filter(|u| unit_ids.contains(u)) {
            let mut unit = c.unit(id)?;
            unit.place(now);
            c.save_unit(&unit)?;
        }
        view(c, course)
    })
    .await
}

#[tauri::command]
pub async fn accept_medical_disclaimer(state: State<'_, AppState>) -> CmdResult<()> {
    with_col(&state, |c| c.set_setting(MEDICAL_OK_SETTING, "yes")).await
}

#[tauri::command]
pub async fn repair_streak(state: State<'_, AppState>) -> CmdResult<Progress> {
    with_col(&state, |c| {
        let w = day_window();
        c.repair_streak(w)?;
        c.progress(w)
    })
    .await
}

#[derive(Serialize)]
pub struct LessonDone {
    unit: Unit,
    xp: u32,
    progress: Progress,
    /// Flashcards added to the course's deck for spaced repetition.
    cards_added: u32,
}

/// Record a finished lesson and its quiz score (0 to 1, or none without questions), and
/// award XP. In a course, the first time a lesson is finished its flashcards go to the
/// course's deck (made on first need), so review keeps what the lesson taught.
#[tauri::command]
pub async fn complete_lesson(
    unit_id: String,
    lesson_id: String,
    score: Option<f32>,
    course_id: Option<String>,
    state: State<'_, AppState>,
) -> CmdResult<LessonDone> {
    with_col(&state, move |c| {
        let now = now_ms();
        let mut unit = c.unit(&unit_id)?;
        let first_time = unit
            .lessons
            .iter()
            .find(|l| l.id == lesson_id)
            .ok_or(StorageError::NotFound("lesson"))?
            .completed_at
            .is_none();
        unit.complete(&lesson_id, score, now);
        c.save_unit(&unit)?;
        let xp = lesson_xp(score);
        c.log_xp(xp, "lesson", now)?;

        let mut cards_added = 0;
        if let Some(course_id) = course_id
            && first_time
            && unit.deck_id.is_none()
        {
            let drafts = lesson_drafts(&unit, Some(&lesson_id), "course");
            if !drafts.is_empty() {
                let mut course = c.course(&course_id)?;
                let deck_id = match course.deck_id.as_deref().map(|d| c.deck(d)) {
                    Some(Ok(d)) => d.id,
                    _ => {
                        let mut deck = c.create_deck(&course.title, now)?;
                        deck.settings.language = course.language;
                        c.update_deck(&deck.id, &deck.name, "", deck.settings, now)?;
                        deck.id
                    }
                };
                if course.deck_id.as_deref() != Some(&deck_id) {
                    course.deck_id = Some(deck_id.clone());
                    course.updated_at = now;
                    c.save_course(&course)?;
                }
                cards_added = c.add_drafts(&deck_id, BASIC, &drafts, now)?;
            }
        }
        Ok(LessonDone {
            unit,
            xp,
            progress: c.progress(day_window())?,
            cards_added,
        })
    })
    .await
}
