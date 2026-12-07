//! The AI tutor and lessons, from the learner's own material.
//!
//! An import (PDF or photos) can be kept as **study material**. The tutor chats about it,
//! and plans **lessons** from it: slides, flashcards and quizzes, with **pictures** cut from
//! its pages. The device picks which pages go with each request (see
//! `study_lessons::context`); only that text and the captions of the pictures leave the
//! device, never the files or the images, and the AI backend keeps none of it.

use std::collections::HashSet;

use serde::Serialize;
use study_ai_api::{
    ChatMessage, FigureRef, LessonPlanRequest, LessonPlanResponse, MAX_FIGURES, MAX_MATERIAL_CHARS,
    Role, StudyChatRequest, StudyChatResponse, Subject,
};
use study_core::{Crop, Language, Side};
use study_import::Draft;
use study_lessons::{Unit, context};
use study_storage::materials::{
    Figure, Material, MaterialSummary, PendingFigure, figure_refs, pictures_by_ref,
};
use tauri::State;
use tauri::ipc::{Request, Response};

use crate::imports::{CommitResult, Target, header, raw_body};
use crate::{AppState, CmdResult, now_ms, percent_decode, with_col};

#[derive(Serialize)]
pub struct NewMaterial {
    material: Material,
    /// Pictures found on PDF pages, for the app to draw, cut and add with `add_figure`.
    pending: Vec<PendingFigure>,
}

/// Keep an import as study material for the tutor (the import itself stays for review).
#[tauri::command]
pub async fn material_from_job(
    job_id: String,
    subject: Subject,
    language: Option<Language>,
    state: State<'_, AppState>,
) -> CmdResult<NewMaterial> {
    with_col(&state, move |c| {
        let (material, pending) = c.material_from_job(&job_id, subject, language, now_ms())?;
        Ok(NewMaterial { material, pending })
    })
    .await
}

#[tauri::command]
pub async fn list_materials(state: State<'_, AppState>) -> CmdResult<Vec<MaterialSummary>> {
    with_col(&state, |c| c.materials()).await
}

#[derive(Serialize)]
pub struct MaterialView {
    material: Material,
    figures: Vec<Figure>,
}

#[tauri::command]
pub async fn get_material(id: String, state: State<'_, AppState>) -> CmdResult<MaterialView> {
    with_col(&state, move |c| {
        let material = c.material(&id)?;
        c.touch_material(&id, now_ms())?;
        Ok(MaterialView {
            figures: c.figures(&id)?,
            material,
        })
    })
    .await
}

#[tauri::command]
pub async fn update_material(
    id: String,
    name: String,
    subject: Subject,
    language: Option<Language>,
    state: State<'_, AppState>,
) -> CmdResult<Material> {
    with_col(&state, move |c| {
        c.update_material(&id, &name, subject, language, now_ms())
    })
    .await
}

#[tauri::command]
pub async fn delete_material(id: String, state: State<'_, AppState>) -> CmdResult<()> {
    with_col(&state, move |c| c.delete_material(&id, now_ms())).await
}

/// A file from a material's folder, as raw bytes (the PDF, to draw its pages).
#[tauri::command]
pub async fn material_file(
    id: String,
    name: String,
    state: State<'_, AppState>,
) -> CmdResult<Response> {
    let path = with_col(&state, move |c| {
        c.material_file(&id, &name)
            .ok_or(study_storage::StorageError::NotFound("file"))
    })
    .await?;
    let bytes = tauri::async_runtime::spawn_blocking(move || std::fs::read(path))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;
    Ok(Response::new(bytes))
}

/// Add a picture cut from a page. Raw image bytes; headers `x-material-id`, `x-page` (if
/// it came from a page) and `x-caption` (percent-encoded).
#[tauri::command]
pub async fn add_figure(request: Request<'_>, state: State<'_, AppState>) -> CmdResult<Figure> {
    let bytes = raw_body(&request)?;
    let id = header(&request, "x-material-id").ok_or("missing material")?;
    let page: Option<u32> = header(&request, "x-page").and_then(|p| p.parse().ok());
    let caption = header(&request, "x-caption")
        .map(|c| percent_decode(&c))
        .unwrap_or_default();
    // Re-encode, which drops any metadata and checks it really is an image.
    let jpeg = tauri::async_runtime::spawn_blocking(move || {
        let img = study_import::photo::load(&bytes)?;
        study_import::photo::to_jpeg(&img)
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())?;
    with_col(&state, move |c| {
        c.add_figure(&id, page, &jpeg, &caption, now_ms())
    })
    .await
}

/// Cut a picture out of a page that has an image (a photo or a scanned page). Pages drawn
/// from a PDF are cut in the app, which can render them, and added with `add_figure`.
#[tauri::command]
pub async fn cut_figure(
    material_id: String,
    page: u32,
    crop: Crop,
    caption: String,
    state: State<'_, AppState>,
) -> CmdResult<Figure> {
    with_col(&state, move |c| {
        let m = c.material(&material_id)?;
        let sha = m
            .data
            .pages
            .iter()
            .find(|p| p.number == page)
            .and_then(|p| p.image.clone())
            .ok_or(study_storage::StorageError::NotFound("page image"))?;
        let path = c
            .media_store()
            .path(&sha)
            .ok_or(study_storage::StorageError::NotFound("page image"))?;
        let jpeg = study_import::figures::cut_jpeg(&std::fs::read(path)?, crop)?;
        c.add_figure(&material_id, Some(page), &jpeg, &caption, now_ms())
    })
    .await
}

#[tauri::command]
pub async fn set_figure_caption(
    id: String,
    caption: String,
    state: State<'_, AppState>,
) -> CmdResult<()> {
    with_col(&state, move |c| {
        c.set_figure_caption(&id, &caption, now_ms())
    })
    .await
}

#[tauri::command]
pub async fn delete_figure(id: String, state: State<'_, AppState>) -> CmdResult<()> {
    with_col(&state, move |c| c.delete_figure(&id, now_ms())).await
}

/// Pictures to describe to the AI: those on the pages sent first, then the rest, up to the
/// limit. Every picture is listed when there are few, so the tutor can point back at one.
fn pick_figures(material: &Material, figures: &[Figure], labels: &HashSet<&str>) -> Vec<FigureRef> {
    let refs = figure_refs(material, figures);
    let (mut on, off): (Vec<FigureRef>, Vec<FigureRef>) = refs
        .into_iter()
        .partition(|f| labels.contains(f.label.as_str()));
    on.extend(off);
    on.truncate(MAX_FIGURES);
    on
}

/// What to search the material for: the learner's last two messages.
fn query_of(messages: &[ChatMessage]) -> String {
    messages
        .iter()
        .rev()
        .filter(|m| m.role == Role::User)
        .take(2)
        .map(|m| m.text.as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

/// One tutor turn. `messages` is the conversation so far, ending with the learner's
/// message; `pinned` are pages the learner is looking at or picked.
#[tauri::command]
pub async fn tutor_chat(
    material_id: String,
    messages: Vec<ChatMessage>,
    pinned: Vec<u32>,
    state: State<'_, AppState>,
) -> CmdResult<StudyChatResponse> {
    state.ai.require_sign_in()?;
    let (material, figures) = with_col(&state, move |c| {
        Ok((c.material(&material_id)?, c.figures(&material_id)?))
    })
    .await?;
    let pages = material.page_texts();
    let excerpts = context::select(&pages, &query_of(&messages), &pinned, MAX_MATERIAL_CHARS);
    if excerpts.is_empty() {
        return Err("No text was found in this material, so the tutor has nothing to teach from. Add a page with text, or pick the text language on the Import screen and import it again.".into());
    }
    let labels: HashSet<&str> = excerpts.iter().map(|e| e.label.as_str()).collect();
    let figs = pick_figures(&material, &figures, &labels);
    let start = messages.len().saturating_sub(study_ai_api::MAX_TUTOR_TURNS);
    let req = StudyChatRequest {
        title: material.name.chars().take(200).collect(),
        excerpts,
        figures: figs,
        messages: messages[start..].to_vec(),
        subject: material.subject,
        language: lang_code(material.language),
    };
    state.ai.post("/v1/ai/study", &req).await
}

fn lang_code(l: Option<Language>) -> Option<String> {
    l.and_then(|l| serde_json::to_value(l).ok())
        .and_then(|v| v.as_str().map(str::to_string))
}

/// Runs of pages that each fit one lesson request, so a long PDF becomes several units.
#[tauri::command]
pub async fn material_parts(id: String, state: State<'_, AppState>) -> CmdResult<Vec<Vec<u32>>> {
    with_col(&state, move |c| {
        let m = c.material(&id)?;
        Ok(context::groups(&m.page_texts(), MAX_MATERIAL_CHARS))
    })
    .await
}

/// Plan lessons from some pages of a material and save them as a unit.
#[tauri::command]
pub async fn make_lessons(
    material_id: String,
    pages: Vec<u32>,
    lessons: u32,
    focus: Option<String>,
    state: State<'_, AppState>,
) -> CmdResult<Unit> {
    state.ai.require_sign_in()?;
    let id = material_id.clone();
    let (material, figures) =
        with_col(&state, move |c| Ok((c.material(&id)?, c.figures(&id)?))).await?;
    let all = material.page_texts();
    let pages = if pages.is_empty() {
        all.iter().map(|p| p.number).collect()
    } else {
        pages
    };
    let excerpts = context::excerpts_of(&all, &pages, MAX_MATERIAL_CHARS);
    if excerpts.is_empty() {
        return Err("These pages have no text to make lessons from.".into());
    }
    let labels: HashSet<&str> = excerpts.iter().map(|e| e.label.as_str()).collect();
    // Only pictures on these pages: a lesson about pages 1-5 shouldn't show page 40.
    let figs: Vec<FigureRef> = pick_figures(&material, &figures, &labels)
        .into_iter()
        .filter(|f| labels.contains(f.label.as_str()))
        .collect();
    let covered: Vec<String> = excerpts.iter().map(|e| e.label.clone()).collect();
    let req = LessonPlanRequest {
        title: material.name.chars().take(200).collect(),
        excerpts,
        figures: figs,
        subject: material.subject,
        language: lang_code(material.language),
        focus: focus.filter(|f| !f.trim().is_empty()),
        lessons,
    };
    let res: LessonPlanResponse = state.ai.post("/v1/ai/lessons", &req).await?;
    let mut unit = Unit::from_plan(
        &res.plan,
        &pictures_by_ref(&figures),
        material.subject,
        material.language,
        now_ms(),
    );
    unit.material_id = Some(material.id.clone());
    unit.pages = covered;
    let saved = unit.clone();
    with_col(&state, move |c| c.save_unit(&saved)).await?;
    Ok(unit)
}

#[tauri::command]
pub async fn list_units(
    material_id: Option<String>,
    state: State<'_, AppState>,
) -> CmdResult<Vec<Unit>> {
    with_col(&state, move |c| c.units(material_id.as_deref())).await
}

#[tauri::command]
pub async fn get_unit(id: String, state: State<'_, AppState>) -> CmdResult<Unit> {
    with_col(&state, move |c| c.unit(&id)).await
}

#[tauri::command]
pub async fn delete_unit(id: String, state: State<'_, AppState>) -> CmdResult<()> {
    with_col(&state, move |c| c.delete_unit(&id, now_ms())).await
}

/// Record a finished lesson and its quiz score (0 to 1, or none without questions).
#[tauri::command]
pub async fn complete_lesson(
    unit_id: String,
    lesson_id: String,
    score: Option<f32>,
    state: State<'_, AppState>,
) -> CmdResult<Unit> {
    with_col(&state, move |c| {
        let mut unit = c.unit(&unit_id)?;
        if !unit.complete(&lesson_id, score, now_ms()) {
            return Err(study_storage::StorageError::NotFound("lesson"));
        }
        c.save_unit(&unit)?;
        Ok(unit)
    })
    .await
}

/// The flashcards of a lesson as drafts, tagged so they can be found later.
pub fn lesson_drafts(unit: &Unit, lesson: Option<&str>) -> Vec<Draft> {
    unit.cards(lesson)
        .into_iter()
        .map(|(front, back): (Side, Side)| {
            let mut d = Draft::text("", "");
            d.front = front;
            d.back = back;
            d.tags = vec!["ai-lesson".to_string()];
            d.source = Some(format!("lesson:{}", unit.title));
            d
        })
        .collect()
}

/// Save a lesson's flashcards (or the whole unit's, without `lesson_id`) to a deck, for
/// spaced repetition. Pictures on the cards come along.
#[tauri::command]
pub async fn save_lesson_cards(
    unit_id: String,
    lesson_id: Option<String>,
    target: Target,
    note_type_id: String,
    state: State<'_, AppState>,
) -> CmdResult<CommitResult> {
    with_col(&state, move |c| {
        let unit = c.unit(&unit_id)?;
        let drafts = lesson_drafts(&unit, lesson_id.as_deref());
        let deck_id = match target {
            Target::Existing(id) => id,
            Target::New(name) => c.create_deck(&name, now_ms())?.id,
        };
        let notes = c.add_drafts(&deck_id, &note_type_id, &drafts, now_ms())?;
        Ok(CommitResult { deck_id, notes })
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn query_uses_the_learners_last_two_messages() {
        let m = |role, text: &str| ChatMessage {
            role,
            text: text.into(),
        };
        let msgs = [
            m(Role::User, "mitosis"),
            m(Role::Assistant, "Mitosis is..."),
            m(Role::User, "and meiosis?"),
            m(Role::Assistant, "Meiosis is..."),
            m(Role::User, "compare them"),
        ];
        assert_eq!(query_of(&msgs), "compare them\nand meiosis?");
    }
}
