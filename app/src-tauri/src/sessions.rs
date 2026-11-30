//! Study mode sessions (Flashcards, Learn, Write, Match, Test). The session logic lives in
//! the `study-modes` crate; this keeps running sessions in memory and logs each answer to
//! the review log with its mode. Mode answers never change spaced repetition schedules.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use serde::Serialize;
use study_modes::{Answer, Feedback, Mode, Progress, Prompt, SessionOptions, StudySession};

use crate::{AppState, CmdResult, now_ms, with_col};

struct Running {
    mode: Mode,
    session: Box<dyn StudySession>,
}

#[derive(Clone, Default)]
pub struct Sessions(Arc<Mutex<HashMap<String, Running>>>);

impl Sessions {
    fn with<T>(&self, id: &str, f: impl FnOnce(&mut Running) -> CmdResult<T>) -> CmdResult<T> {
        let mut map = self.0.lock().unwrap_or_else(|p| p.into_inner());
        let r = map
            .get_mut(id)
            .ok_or("this study session has ended; start it again")?;
        f(r)
    }

    pub fn clear(&self) {
        self.0.lock().unwrap_or_else(|p| p.into_inner()).clear();
    }
}

#[derive(Serialize)]
pub struct SessionView {
    id: String,
    mode: Mode,
    prompt: Option<Prompt>,
    progress: Progress,
    finished: bool,
}

#[derive(Serialize)]
pub struct AnswerView {
    feedback: Feedback,
    progress: Progress,
    finished: bool,
}

#[tauri::command]
pub async fn start_session(
    deck_id: String,
    mode: Mode,
    options: Option<SessionOptions>,
    state: tauri::State<'_, AppState>,
) -> CmdResult<SessionView> {
    let (items, rules) = with_col(&state, move |c| c.study_items(&deck_id)).await?;
    let seed = now_ms() as u64;
    let mut session = study_modes::start(mode, items, rules, options.unwrap_or_default(), seed)
        .map_err(|e| e.to_string())?;
    let id = study_core::new_id();
    let view = SessionView {
        id: id.clone(),
        mode,
        prompt: session.next(),
        progress: session.progress(),
        finished: session.finished(),
    };
    let mut map = state.sessions.0.lock().unwrap_or_else(|p| p.into_inner());
    // One session at a time is all the UI shows; drop older ones.
    map.clear();
    map.insert(id, Running { mode, session });
    Ok(view)
}

#[tauri::command]
pub async fn session_next(id: String, state: tauri::State<'_, AppState>) -> CmdResult<SessionView> {
    state.sessions.with(&id, |r| {
        Ok(SessionView {
            id: id.clone(),
            mode: r.mode,
            prompt: r.session.next(),
            progress: r.session.progress(),
            finished: r.session.finished(),
        })
    })
}

#[tauri::command]
pub async fn session_answer(
    id: String,
    answer: Answer,
    state: tauri::State<'_, AppState>,
) -> CmdResult<AnswerView> {
    let (mode, view) = state.sessions.with(&id, |r| {
        let feedback = r.session.answer(answer).map_err(|e| e.to_string())?;
        Ok((
            r.mode,
            AnswerView {
                feedback,
                progress: r.session.progress(),
                finished: r.session.finished(),
            },
        ))
    })?;
    let log = view.feedback.log.clone();
    if !log.is_empty() {
        with_col(&state, move |c| {
            c.record_study_answers(mode.as_str(), &log, now_ms())
        })
        .await?;
    }
    Ok(view)
}

#[tauri::command]
pub async fn end_session(id: String, state: tauri::State<'_, AppState>) -> CmdResult<()> {
    state
        .sessions
        .0
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .remove(&id);
    Ok(())
}
