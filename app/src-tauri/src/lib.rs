//! The Tauri shell. It only translates UI calls into the core crates: no study logic lives
//! here, so the same crates can sit behind a different UI later.
//!
//! Database work runs on Tauri's blocking thread pool behind one lock, so the webview never
//! waits on disk.

mod ai;
mod courses;
mod crash;
mod imports;
mod media_protocol;
mod picked;
mod sessions;
mod tutor;

use std::sync::{Arc, Mutex};

use chrono::{Duration, Local, TimeZone};
use serde::Serialize;
use study_core::{Card, Deck, DeckSettings, Fields, Millis, Note, NoteType, Rating, Schedule};
use study_storage::{
    BackupInfo, Collection, DayWindow, DeckSummary, ImportReport, MediaInfo, Stats, StorageError,
    StudyCard, TuneReport,
};
use tauri::{Manager, State};

/// The study day rolls over at 4 AM local time, like Anki, so a late-night session counts
/// as the same day.
const DAY_START_HOUR: u32 = 4;
const CRASH_SETTING: &str = "crash_reports";

struct AppState {
    col: Arc<Mutex<Collection>>,
    sessions: sessions::Sessions,
    ocr: imports::OcrState,
    ai: ai::AiState,
}

type CmdResult<T> = Result<T, String>;

fn now_ms() -> Millis {
    chrono::Utc::now().timestamp_millis()
}

fn day_window() -> DayWindow {
    let now = Local::now();
    let today = now.date_naive();
    let start_at = |d: chrono::NaiveDate| {
        let naive = d.and_hms_opt(DAY_START_HOUR, 0, 0).expect("valid time");
        Local
            .from_local_datetime(&naive)
            .earliest()
            .unwrap_or_else(|| Local.from_utc_datetime(&naive))
    };
    let mut start = start_at(today);
    if now < start {
        start = start_at(today - Duration::days(1));
    }
    let end = start_at(start.date_naive() + Duration::days(1));
    DayWindow {
        now: now.timestamp_millis(),
        day_start: start.timestamp_millis(),
        day_end: end.timestamp_millis(),
    }
}

/// Local date and time for backup file names: (`2026-11-30`, `2026-11-30_093000`).
fn stamps() -> (String, String) {
    let now = Local::now();
    (
        now.format("%Y-%m-%d").to_string(),
        now.format("%Y-%m-%d_%H%M%S").to_string(),
    )
}

/// Run `f` against the collection off the async runtime.
async fn with_col<T, F>(state: &State<'_, AppState>, f: F) -> CmdResult<T>
where
    T: Send + 'static,
    F: FnOnce(&mut Collection) -> Result<T, StorageError> + Send + 'static,
{
    let col = state.col.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mut guard = col.lock().unwrap_or_else(|p| p.into_inner());
        f(&mut guard).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[derive(Serialize)]
struct AppInfo {
    version: String,
    collection_dir: String,
    /// `None` until the user has answered the first-launch question.
    crash_reports: Option<bool>,
}

#[tauri::command]
async fn app_info(app: tauri::AppHandle, state: State<'_, AppState>) -> CmdResult<AppInfo> {
    let version = app.package_info().version.to_string();
    with_col(&state, move |c| {
        Ok(AppInfo {
            version,
            collection_dir: c.dir().display().to_string(),
            crash_reports: c.setting(CRASH_SETTING)?.map(|v| v == "on"),
        })
    })
    .await
}

#[tauri::command]
async fn set_crash_reports(enabled: bool, state: State<'_, AppState>) -> CmdResult<()> {
    crash::set_enabled(enabled);
    with_col(&state, move |c| {
        c.set_setting(CRASH_SETTING, if enabled { "on" } else { "off" })
    })
    .await
}

#[tauri::command]
async fn list_decks(state: State<'_, AppState>) -> CmdResult<Vec<DeckSummary>> {
    with_col(&state, |c| c.deck_summaries(day_window())).await
}

#[tauri::command]
async fn create_deck(name: String, state: State<'_, AppState>) -> CmdResult<Deck> {
    with_col(&state, move |c| c.create_deck(&name, now_ms())).await
}

#[tauri::command]
async fn update_deck(
    id: String,
    name: String,
    description: String,
    settings: DeckSettings,
    state: State<'_, AppState>,
) -> CmdResult<Deck> {
    with_col(&state, move |c| {
        c.update_deck(&id, &name, &description, settings, now_ms())
    })
    .await
}

#[tauri::command]
async fn delete_deck(id: String, state: State<'_, AppState>) -> CmdResult<()> {
    with_col(&state, move |c| c.delete_deck(&id, now_ms())).await
}

#[tauri::command]
async fn note_types(state: State<'_, AppState>) -> CmdResult<Vec<NoteType>> {
    with_col(&state, |c| c.note_types()).await
}

#[tauri::command]
async fn list_notes(deck_id: String, state: State<'_, AppState>) -> CmdResult<Vec<Note>> {
    with_col(&state, move |c| c.notes_in_deck(&deck_id)).await
}

#[tauri::command]
async fn search_notes(query: String, state: State<'_, AppState>) -> CmdResult<Vec<Note>> {
    with_col(&state, move |c| c.search_notes(&query, 200)).await
}

#[tauri::command]
async fn add_note(
    deck_id: String,
    note_type_id: String,
    fields: Fields,
    tags: Vec<String>,
    state: State<'_, AppState>,
) -> CmdResult<Note> {
    with_col(&state, move |c| {
        c.add_note(&deck_id, &note_type_id, fields, tags, None, now_ms())
    })
    .await
}

#[tauri::command]
async fn update_note(
    id: String,
    fields: Fields,
    tags: Vec<String>,
    state: State<'_, AppState>,
) -> CmdResult<Note> {
    with_col(&state, move |c| c.update_note(&id, fields, tags, now_ms())).await
}

#[tauri::command]
async fn delete_note(id: String, state: State<'_, AppState>) -> CmdResult<()> {
    with_col(&state, move |c| c.delete_note(&id, now_ms())).await
}

#[tauri::command]
async fn note_cards(note_id: String, state: State<'_, AppState>) -> CmdResult<Vec<Card>> {
    with_col(&state, move |c| c.cards_of_note(&note_id)).await
}

/// Takes the file as the raw request body (no JSON encoding of large files). The original
/// file name comes URL-encoded in the `x-file-name` header.
#[tauri::command]
async fn add_media(
    request: tauri::ipc::Request<'_>,
    state: State<'_, AppState>,
) -> CmdResult<MediaInfo> {
    let tauri::ipc::InvokeBody::Raw(bytes) = request.body() else {
        return Err("expected the file as raw bytes".into());
    };
    let bytes = bytes.clone();
    let name = request
        .headers()
        .get("x-file-name")
        .and_then(|v| v.to_str().ok())
        .map(percent_decode);
    with_col(&state, move |c| {
        c.add_media(&bytes, name.as_deref(), now_ms())
    })
    .await
}

#[tauri::command]
async fn next_card(
    deck_id: Option<String>,
    state: State<'_, AppState>,
) -> CmdResult<Option<StudyCard>> {
    with_col(&state, move |c| {
        c.next_card(deck_id.as_deref(), day_window())
    })
    .await
}

#[tauri::command]
async fn answer_card(
    card_id: String,
    rating: Rating,
    elapsed_ms: Millis,
    state: State<'_, AppState>,
) -> CmdResult<Schedule> {
    with_col(&state, move |c| {
        c.answer_card(&card_id, rating, now_ms(), elapsed_ms)
    })
    .await
}

#[tauri::command]
async fn undo_review(state: State<'_, AppState>) -> CmdResult<Option<String>> {
    with_col(&state, |c| c.undo_last_review(now_ms())).await
}

#[tauri::command]
async fn stats(deck_id: Option<String>, state: State<'_, AppState>) -> CmdResult<Stats> {
    with_col(&state, move |c| c.stats(deck_id.as_deref(), day_window())).await
}

#[tauri::command]
async fn tune_fsrs(state: State<'_, AppState>) -> CmdResult<TuneReport> {
    with_col(&state, |c| c.tune_fsrs(now_ms())).await
}

#[tauri::command]
async fn reset_fsrs(state: State<'_, AppState>) -> CmdResult<()> {
    with_col(&state, |c| c.reset_fsrs(now_ms())).await
}

#[tauri::command]
async fn list_backups(state: State<'_, AppState>) -> CmdResult<Vec<BackupInfo>> {
    with_col(&state, |c| c.list_backups()).await
}

#[tauri::command]
async fn backup_now(state: State<'_, AppState>) -> CmdResult<BackupInfo> {
    with_col(&state, |c| c.create_backup("manual", &stamps().1)).await
}

/// Restore from a backup (`.sqlite`) or an exported collection (`.zip`). Returns the
/// automatic backup made just before, so the restore can be undone.
#[tauri::command]
async fn restore_backup(
    app: tauri::AppHandle,
    path: String,
    state: State<'_, AppState>,
) -> CmdResult<BackupInfo> {
    state.sessions.clear();
    with_col(&state, move |c| {
        let file = picked::local(&app, &path)?;
        c.restore(file.path(), &stamps().1)
    })
    .await
}

#[tauri::command]
async fn export_collection(
    app: tauri::AppHandle,
    path: String,
    state: State<'_, AppState>,
) -> CmdResult<u64> {
    with_col(&state, move |c| {
        picked::save(&app, &path, "zip", |p| c.export_zip(p, &stamps().1))
    })
    .await
}

/// Prototype decks name their images relative to the JSON file, so on phones (where the
/// picked file is copied out first) only the text comes across.
#[tauri::command]
async fn import_prototype_deck(
    app: tauri::AppHandle,
    path: String,
    state: State<'_, AppState>,
) -> CmdResult<ImportReport> {
    with_col(&state, move |c| {
        let file = picked::local(&app, &path)?;
        c.import_prototype_deck(file.path(), now_ms())
    })
    .await
}

/// The file name of something picked in the file dialog, when it can be told.
#[tauri::command]
fn picked_name(path: String) -> Option<String> {
    picked::display_name(&path)
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = b
            .get(i + 1..i + 3)
            .and_then(|h| std::str::from_utf8(h).ok())
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        if let (b'%', Some(v)) = (b[i], hex) {
            out.push(v);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_fs::init())
        .plugin(tauri_plugin_opener::init())
        .register_asynchronous_uri_scheme_protocol("media", media_protocol::handle)
        .setup(|app| {
            let data_dir = app.path().app_data_dir()?;
            let col = Collection::open(&data_dir.join("collection"))?;
            let crash_on = col.setting(CRASH_SETTING)?.as_deref() == Some("on");
            let ai_server = col
                .setting(ai::SERVER_SETTING)?
                .unwrap_or_else(ai::default_server);
            crash::install(
                app.path().app_log_dir()?.join("crash-reports"),
                app.package_info().version.to_string(),
                crash_on,
            );
            app.manage(media_protocol::MediaState {
                media: col.media_store(),
                imports: col.imports_dir(),
            });
            let ocr_dir = app
                .path()
                .resolve("ocr", tauri::path::BaseDirectory::Resource)?;
            let col = Arc::new(Mutex::new(col));
            // Today's backup, in the background so start-up isn't slowed.
            let for_backup = col.clone();
            std::thread::spawn(move || {
                let (day, stamp) = stamps();
                let guard = for_backup.lock().unwrap_or_else(|p| p.into_inner());
                if let Err(e) = guard.daily_backup(&day, &stamp) {
                    eprintln!("daily backup failed: {e}");
                }
            });
            app.manage(AppState {
                col,
                sessions: sessions::Sessions::default(),
                ocr: imports::OcrState::new(app.handle().clone(), ocr_dir),
                ai: ai::AiState::new(ai_server, data_dir),
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            app_info,
            set_crash_reports,
            list_decks,
            create_deck,
            update_deck,
            delete_deck,
            note_types,
            list_notes,
            search_notes,
            add_note,
            update_note,
            delete_note,
            note_cards,
            add_media,
            next_card,
            answer_card,
            undo_review,
            stats,
            tune_fsrs,
            reset_fsrs,
            list_backups,
            backup_now,
            restore_backup,
            export_collection,
            import_prototype_deck,
            picked_name,
            sessions::start_session,
            sessions::session_next,
            sessions::session_answer,
            sessions::end_session,
            imports::read_text_file,
            imports::read_file_bytes,
            imports::sniff_text,
            imports::preview_text,
            imports::import_text,
            imports::import_anki,
            imports::create_import_job,
            imports::save_job_source,
            imports::job_file,
            imports::add_pdf_page,
            imports::add_image_page,
            imports::finish_import_job,
            imports::list_import_jobs,
            imports::get_import_job,
            imports::save_job_drafts,
            imports::delete_import_job,
            imports::commit_import,
            imports::use_job_image,
            imports::ocr_available,
            ai::ai_status,
            ai::ai_set_consent,
            ai::ai_set_server,
            ai::ai_sign_in_start,
            ai::ai_sign_in_verify,
            ai::ai_sign_out,
            ai::ai_delete_account,
            ai::ai_start_trial,
            ai::ai_cancel,
            ai::ai_resume,
            ai::ai_checkout,
            ai::ai_manage_billing,
            ai::ai_cards,
            ai::ai_explain,
            ai::ai_tutor,
            ai::ai_distractors,
            ai::ai_grade,
            tutor::material_from_job,
            tutor::list_materials,
            tutor::get_material,
            tutor::update_material,
            tutor::delete_material,
            tutor::material_file,
            tutor::add_figure,
            tutor::cut_figure,
            tutor::set_figure_caption,
            tutor::delete_figure,
            tutor::tutor_chat,
            tutor::material_parts,
            tutor::make_lessons,
            tutor::list_units,
            tutor::get_unit,
            tutor::delete_unit,
            tutor::save_lesson_cards,
            courses::list_courses,
            courses::start_starter,
            courses::create_course,
            courses::get_course,
            courses::rename_course,
            courses::delete_course,
            courses::course_add_unit,
            courses::course_remove_unit,
            courses::course_move_unit,
            courses::course_unit_from_deck,
            courses::course_unit_from_topic,
            courses::place_in_course,
            courses::accept_medical_disclaimer,
            courses::repair_streak,
            courses::complete_lesson,
        ])
        .run(tauri::generate_context!())
        .expect("error while running the app");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_file_names() {
        assert_eq!(percent_decode("caf%C3%A9%20menu.png"), "café menu.png");
        assert_eq!(percent_decode("100%"), "100%");
        assert_eq!(percent_decode("a%2"), "a%2");
    }

    #[test]
    fn day_window_contains_now() {
        let w = day_window();
        assert!(w.day_start <= w.now && w.now < w.day_end);
        let len = w.day_end - w.day_start;
        // 23 to 25 hours, allowing for daylight saving changes.
        assert!((23 * 3_600_000..=25 * 3_600_000).contains(&len));
    }
}
