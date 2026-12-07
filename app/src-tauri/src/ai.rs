//! AI features through the backend Ari hosts (`backend/`). The app never talks to OpenAI
//! and never holds an OpenAI key: it sends a request to the backend with the sign-in token,
//! and the backend checks the plan, calls the model and returns the result.
//!
//! Only what the user asks AI about leaves the device: one page of text, or one card and
//! the tutor conversation about it. Nothing else does, and the backend stores none of it.

use std::path::PathBuf;
use std::sync::Mutex;

use serde::Serialize;
use serde::de::DeserializeOwned;
use study_ai_api::{
    ApiError, CardKind, CardsRequest, CardsResponse, CheckoutRequest, DistractorsRequest,
    DistractorsResponse, ExplainRequest, FigureRef, GradeRequest, GradeResponse, Interval, Me,
    SignInResult, SignInStart, SignInVerify, Subject, TextResponse, Tier, TutorRequest,
    UrlResponse, Usage,
};
use study_import::Draft;
use tauri::State;
use tauri_plugin_opener::OpenerExt;

use crate::{AppState, CmdResult, with_col};

pub const SERVER_SETTING: &str = "ai_server";
pub const CONSENT_SETTING: &str = "ai_consent";

/// The backend address built into release builds (`AIO_AI_SERVER` at build time), else a
/// local backend for development. It can be changed in Settings.
pub fn default_server() -> String {
    option_env!("AIO_AI_SERVER")
        .unwrap_or("http://localhost:8787")
        .to_string()
}

pub struct AiState {
    http: reqwest::Client,
    server: Mutex<String>,
    token: Mutex<Option<String>>,
    store: TokenStore,
}

impl AiState {
    pub fn new(server: String, data_dir: PathBuf) -> AiState {
        let store = TokenStore { dir: data_dir };
        AiState {
            http: reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(150))
                .build()
                .expect("HTTP client builds"),
            server: Mutex::new(server),
            token: Mutex::new(store.load()),
            store,
        }
    }

    fn server(&self) -> String {
        self.server
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }

    fn token(&self) -> Option<String> {
        self.token.lock().unwrap_or_else(|p| p.into_inner()).clone()
    }

    fn set_token(&self, token: Option<String>) {
        match &token {
            Some(t) => self.store.save(t),
            None => self.store.clear(),
        }
        *self.token.lock().unwrap_or_else(|p| p.into_inner()) = token;
    }

    async fn send<T: DeserializeOwned>(
        &self,
        method: reqwest::Method,
        path: &str,
        body: Option<&impl Serialize>,
    ) -> Result<T, String> {
        let mut req = self.http.request(
            method,
            format!("{}{path}", self.server().trim_end_matches('/')),
        );
        if let Some(t) = self.token() {
            req = req.bearer_auth(t);
        }
        if let Some(b) = body {
            req = req.json(b);
        }
        let res = req.send().await.map_err(|_| {
            "Can't reach the AI service. Check your internet connection; everything else in the app works offline.".to_string()
        })?;
        let status = res.status();
        let bytes = res.bytes().await.map_err(|e| e.to_string())?;
        if status.is_success() {
            // 204 No Content decodes as JSON `null`.
            let bytes = if bytes.is_empty() {
                &b"null"[..]
            } else {
                &bytes[..]
            };
            return serde_json::from_slice(bytes).map_err(|e| e.to_string());
        }
        if status == reqwest::StatusCode::UNAUTHORIZED && path != "/v1/auth/email/verify" {
            self.set_token(None);
        }
        Err(serde_json::from_slice::<ApiError>(&bytes)
            .map(|e| e.message)
            .unwrap_or_else(|_| format!("The AI service answered with an error ({status}).")))
    }

    async fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T, String> {
        self.send(reqwest::Method::GET, path, None::<&()>).await
    }

    pub(crate) async fn post<T: DeserializeOwned>(
        &self,
        path: &str,
        body: &impl Serialize,
    ) -> Result<T, String> {
        self.send(reqwest::Method::POST, path, Some(body)).await
    }

    pub(crate) fn require_sign_in(&self) -> Result<(), String> {
        if self.token().is_none() {
            return Err("Sign in under Settings → AI to use AI features.".into());
        }
        Ok(())
    }
}

/// Where the sign-in token is kept: the OS keychain on macOS, iOS and Windows; elsewhere a
/// file only this app can read, inside its own data folder. The token unlocks only the AI
/// account and can be revoked by signing out.
struct TokenStore {
    #[allow(dead_code)]
    dir: PathBuf,
}

#[cfg(any(target_os = "macos", target_os = "ios", target_os = "windows"))]
impl TokenStore {
    fn entry() -> Option<keyring::Entry> {
        keyring::Entry::new("aio-study-tool", "ai-session").ok()
    }
    fn load(&self) -> Option<String> {
        Self::entry()?.get_password().ok()
    }
    fn save(&self, token: &str) {
        if let Some(e) = Self::entry()
            && let Err(err) = e.set_password(token)
        {
            eprintln!("could not save the sign-in to the keychain: {err}");
        }
    }
    fn clear(&self) {
        if let Some(e) = Self::entry() {
            let _ = e.delete_credential();
        }
    }
}

#[cfg(not(any(target_os = "macos", target_os = "ios", target_os = "windows")))]
impl TokenStore {
    fn path(&self) -> PathBuf {
        self.dir.join("ai-session")
    }
    fn load(&self) -> Option<String> {
        std::fs::read_to_string(self.path())
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
    }
    fn save(&self, token: &str) {
        let _ = std::fs::create_dir_all(&self.dir);
        let path = self.path();
        if let Err(e) = std::fs::write(&path, token) {
            eprintln!("could not save the sign-in: {e}");
            return;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
        }
    }
    fn clear(&self) {
        let _ = std::fs::remove_file(self.path());
    }
}

#[derive(Serialize)]
pub struct AiStatus {
    server: String,
    consented: bool,
    signed_in: bool,
    me: Option<Me>,
    /// Set when signed in but the service couldn't be reached.
    error: Option<String>,
}

#[tauri::command]
pub async fn ai_status(state: State<'_, AppState>) -> CmdResult<AiStatus> {
    let consented = with_col(&state, |c| c.setting(CONSENT_SETTING))
        .await?
        .is_some_and(|v| v == "yes");
    let ai = &state.ai;
    let (me, error) = if ai.token().is_some() {
        match ai.get::<Me>("/v1/me").await {
            Ok(me) => (Some(me), None),
            Err(e) => (None, Some(e)),
        }
    } else {
        (None, None)
    };
    Ok(AiStatus {
        server: ai.server(),
        consented,
        signed_in: ai.token().is_some(),
        me,
        error,
    })
}

#[tauri::command]
pub async fn ai_set_consent(consented: bool, state: State<'_, AppState>) -> CmdResult<()> {
    with_col(&state, move |c| {
        c.set_setting(CONSENT_SETTING, if consented { "yes" } else { "no" })
    })
    .await
}

#[tauri::command]
pub async fn ai_set_server(url: String, state: State<'_, AppState>) -> CmdResult<()> {
    let url = url.trim().trim_end_matches('/').to_string();
    let url = if url.is_empty() {
        default_server()
    } else {
        url
    };
    let local = url.starts_with("http://localhost") || url.starts_with("http://127.0.0.1");
    if !url.starts_with("https://") && !local {
        return Err("The AI server address must start with https://".into());
    }
    if url != state.ai.server() {
        state.ai.set_token(None);
    }
    *state.ai.server.lock().unwrap_or_else(|p| p.into_inner()) = url.clone();
    with_col(&state, move |c| c.set_setting(SERVER_SETTING, &url)).await
}

#[tauri::command]
pub async fn ai_sign_in_start(email: String, state: State<'_, AppState>) -> CmdResult<()> {
    state
        .ai
        .post::<()>("/v1/auth/email/start", &SignInStart { email })
        .await
}

#[tauri::command]
pub async fn ai_sign_in_verify(
    email: String,
    code: String,
    state: State<'_, AppState>,
) -> CmdResult<()> {
    let r: SignInResult = state
        .ai
        .post("/v1/auth/email/verify", &SignInVerify { email, code })
        .await?;
    state.ai.set_token(Some(r.token));
    Ok(())
}

#[tauri::command]
pub async fn ai_sign_out(state: State<'_, AppState>) -> CmdResult<()> {
    // Forget the token here even if the server can't be reached.
    let _ = state.ai.post::<()>("/v1/auth/sign-out", &()).await;
    state.ai.set_token(None);
    Ok(())
}

#[tauri::command]
pub async fn ai_delete_account(state: State<'_, AppState>) -> CmdResult<()> {
    state.ai.require_sign_in()?;
    state
        .ai
        .send::<()>(reqwest::Method::DELETE, "/v1/account", None::<&()>)
        .await?;
    state.ai.set_token(None);
    Ok(())
}

#[tauri::command]
pub async fn ai_start_trial(state: State<'_, AppState>) -> CmdResult<Me> {
    state.ai.require_sign_in()?;
    state.ai.post("/v1/trial", &()).await
}

#[tauri::command]
pub async fn ai_cancel(state: State<'_, AppState>) -> CmdResult<Me> {
    state.ai.require_sign_in()?;
    state.ai.post("/v1/billing/cancel", &()).await
}

#[tauri::command]
pub async fn ai_resume(state: State<'_, AppState>) -> CmdResult<Me> {
    state.ai.require_sign_in()?;
    state.ai.post("/v1/billing/resume", &()).await
}

/// Open Stripe's checkout page in the browser. The plan shows up in the app once paid.
#[tauri::command]
pub async fn ai_checkout(
    tier: Tier,
    interval: Interval,
    app: tauri::AppHandle,
    state: State<'_, AppState>,
) -> CmdResult<()> {
    state.ai.require_sign_in()?;
    let r: UrlResponse = state
        .ai
        .post("/v1/billing/checkout", &CheckoutRequest { tier, interval })
        .await?;
    open_https(&app, &r.url)
}

/// Stripe's customer portal: switch plans, update the card, see receipts.
#[tauri::command]
pub async fn ai_manage_billing(app: tauri::AppHandle, state: State<'_, AppState>) -> CmdResult<()> {
    state.ai.require_sign_in()?;
    let r: UrlResponse = state.ai.post("/v1/billing/portal", &()).await?;
    open_https(&app, &r.url)
}

fn open_https(app: &tauri::AppHandle, url: &str) -> CmdResult<()> {
    if !url.starts_with("https://") {
        return Err("The payment page address looks wrong, so it wasn't opened.".into());
    }
    app.opener()
        .open_url(url, None::<&str>)
        .map_err(|e| e.to_string())
}

/// Turn a cloze card into a plain question, so it works with any note type on the review
/// screen: `The {{c1::heart}} pumps` becomes `The [...] pumps` / `heart`.
pub fn cloze_to_basic(front: &str) -> (String, String) {
    let mut q = String::new();
    let mut answers = Vec::new();
    let mut rest = front;
    while let Some(start) = rest.find("{{c") {
        let Some(end) = rest[start..].find("}}") else {
            break;
        };
        let inner = &rest[start + 2..start + end];
        // inner = "c1::answer" or "c1::answer::hint"
        let mut parts = inner.splitn(3, "::");
        let _num = parts.next();
        let answer = parts.next().unwrap_or("").to_string();
        let hint = parts.next();
        q.push_str(&rest[..start]);
        q.push_str(&match hint {
            Some(h) => format!("[{h}]"),
            None => "[...]".to_string(),
        });
        answers.push(answer);
        rest = &rest[start + end + 2..];
    }
    q.push_str(rest);
    (q, answers.join(", "))
}

#[derive(Serialize)]
pub struct AiCards {
    drafts: Vec<Draft>,
    /// For each draft, the id of the picture from `figures` it is about, if any; the app
    /// puts that part of the page on the card's front.
    figures: Vec<Option<String>>,
    usage: Usage,
}

/// Make draft cards from one page of an import. They land on the review screen tagged
/// `ai-generated`, like every other draft: nothing is added until the user saves.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn ai_cards(
    text: String,
    subject: Subject,
    language: Option<String>,
    max_cards: u32,
    focus: Option<String>,
    page: Option<u32>,
    source: Option<String>,
    figures: Option<Vec<FigureRef>>,
    state: State<'_, AppState>,
) -> CmdResult<AiCards> {
    state.ai.require_sign_in()?;
    let text: String = text.chars().take(study_ai_api::MAX_CHUNK_CHARS).collect();
    let r: CardsResponse = state
        .ai
        .post(
            "/v1/ai/cards",
            &CardsRequest {
                text,
                subject,
                language,
                max_cards,
                focus,
                figures: figures.unwrap_or_default(),
            },
        )
        .await?;
    let figures = r.cards.iter().map(|c| c.figure.clone()).collect();
    let drafts = r
        .cards
        .into_iter()
        .map(|c| {
            let (front, back) = match c.kind {
                CardKind::Cloze => {
                    let (q, a) = cloze_to_basic(&c.front);
                    let back = if c.back.trim().is_empty() {
                        a
                    } else {
                        format!("{a}\n{}", c.back.trim())
                    };
                    (q, back)
                }
                CardKind::Basic => (c.front, c.back),
            };
            let mut d = Draft::text(front, back);
            d.tags = vec!["ai-generated".to_string()];
            d.page = page;
            d.source = source.clone();
            d
        })
        .collect();
    Ok(AiCards {
        drafts,
        figures,
        usage: r.usage,
    })
}

#[tauri::command]
pub async fn ai_explain(
    req: ExplainRequest,
    state: State<'_, AppState>,
) -> CmdResult<TextResponse> {
    state.ai.require_sign_in()?;
    state.ai.post("/v1/ai/explain", &req).await
}

#[tauri::command]
pub async fn ai_tutor(req: TutorRequest, state: State<'_, AppState>) -> CmdResult<TextResponse> {
    state.ai.require_sign_in()?;
    state.ai.post("/v1/ai/tutor", &req).await
}

#[tauri::command]
pub async fn ai_distractors(
    req: DistractorsRequest,
    state: State<'_, AppState>,
) -> CmdResult<DistractorsResponse> {
    state.ai.require_sign_in()?;
    state.ai.post("/v1/ai/distractors", &req).await
}

#[tauri::command]
pub async fn ai_grade(req: GradeRequest, state: State<'_, AppState>) -> CmdResult<GradeResponse> {
    state.ai.require_sign_in()?;
    state.ai.post("/v1/ai/grade", &req).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cloze_becomes_a_question() {
        assert_eq!(
            cloze_to_basic("The {{c1::heart}} pumps {{c2::blood::fluid}}."),
            (
                "The [...] pumps [fluid].".to_string(),
                "heart, blood".to_string()
            )
        );
        assert_eq!(
            cloze_to_basic("no markup"),
            ("no markup".to_string(), String::new())
        );
        assert_eq!(
            cloze_to_basic("broken {{c1::x"),
            ("broken {{c1::x".to_string(), String::new())
        );
    }
}
