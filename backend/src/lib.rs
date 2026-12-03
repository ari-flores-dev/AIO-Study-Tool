//! The AI backend: a small Axum service with Postgres that the app talks to for AI.
//!
//! It holds the OpenAI key, signs people in with an emailed code, sells Basic, Plus and Pro
//! through Stripe, enforces each plan's monthly limits, and forwards AI requests to OpenAI.
//! It stores no study material, no email addresses and no IP addresses (see
//! `migrations/0001_initial.sql` for everything it does store).

pub mod billing;
pub mod config;
pub mod crypto;
pub mod db;
pub mod llm;
pub mod mailer;
pub mod plan;
pub mod prompts;
mod routes;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use sqlx::PgPool;
use study_ai_api::{ApiError, ErrorCode};

pub use routes::router;

pub struct AppState {
    pub db: PgPool,
    pub cfg: config::Config,
    pub crypto: crypto::Crypto,
    pub llm: Arc<dyn llm::Llm>,
    pub mailer: Arc<dyn mailer::Mailer>,
    pub billing: Arc<dyn billing::Billing>,
    pub limiter: RateLimiter,
}

impl AppState {
    pub fn new(
        db: PgPool,
        cfg: config::Config,
        llm: Arc<dyn llm::Llm>,
        mailer: Arc<dyn mailer::Mailer>,
        billing: Arc<dyn billing::Billing>,
    ) -> AppState {
        AppState {
            crypto: crypto::Crypto::new(cfg.identity_key, cfg.data_key),
            limiter: RateLimiter::default(),
            db,
            cfg,
            llm,
            mailer,
            billing,
        }
    }

    /// The real services, from config.
    pub fn production(db: PgPool, cfg: config::Config) -> AppState {
        let llm: Arc<dyn llm::Llm> = match cfg.provider {
            config::Provider::OpenAi => Arc::new(llm::OpenAi::new(
                cfg.openai.api_key.clone(),
                cfg.openai.base_url.clone(),
                cfg.openai.reasoning_effort.clone(),
            )),
            config::Provider::Ollama => Arc::new(llm::Ollama::new(
                cfg.ollama.base_url.clone(),
                cfg.ollama.think,
                cfg.ollama.num_ctx,
            )),
        };
        let mailer: Arc<dyn mailer::Mailer> = if cfg.dev_mode && cfg.email.resend_api_key.is_empty()
        {
            Arc::new(mailer::ConsoleMailer)
        } else {
            Arc::new(mailer::Resend::new(
                cfg.email.resend_api_key.clone(),
                cfg.email.from.clone(),
            ))
        };
        let billing = Arc::new(billing::Stripe::new(cfg.stripe.clone()));
        AppState::new(db, cfg, llm, mailer, billing)
    }
}

pub fn app(state: AppState) -> Router {
    router(Arc::new(state))
}

/// Fixed one-minute windows per key, in memory. Keys are account ids or keyed hashes,
/// never IP addresses, and nothing here is written anywhere.
#[derive(Default)]
pub struct RateLimiter {
    windows: Mutex<HashMap<String, (i64, u32)>>,
}

impl RateLimiter {
    pub fn allow(&self, key: &str, per_minute: u32, now: i64) -> bool {
        let minute = now / 60;
        let mut w = self.windows.lock().unwrap_or_else(|p| p.into_inner());
        if w.len() > 50_000 {
            w.retain(|_, (m, _)| *m == minute);
        }
        let e = w.entry(key.to_string()).or_insert((minute, 0));
        if e.0 != minute {
            *e = (minute, 0);
        }
        if e.1 >= per_minute {
            return false;
        }
        e.1 += 1;
        true
    }
}

/// An error response: an HTTP status and the JSON body the app reads.
#[derive(Debug)]
pub struct AppError(pub StatusCode, pub ApiError);

impl AppError {
    pub fn new(status: StatusCode, code: ErrorCode, message: impl Into<String>) -> AppError {
        AppError(
            status,
            ApiError {
                code,
                message: message.into(),
            },
        )
    }

    pub fn bad(message: impl Into<String>) -> AppError {
        AppError::new(StatusCode::BAD_REQUEST, ErrorCode::BadRequest, message)
    }

    /// Log the cause (never a request body) and answer with a plain message.
    pub fn internal(cause: impl std::fmt::Display) -> AppError {
        tracing::error!("internal error: {cause}");
        AppError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            ErrorCode::Internal,
            "Something went wrong on our side. Please try again.",
        )
    }
}

impl From<sqlx::Error> for AppError {
    fn from(e: sqlx::Error) -> AppError {
        AppError::internal(e)
    }
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        (self.0, axum::Json(self.1)).into_response()
    }
}

pub fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rate_limiter_resets_each_minute() {
        let r = RateLimiter::default();
        assert!(r.allow("a", 2, 60));
        assert!(r.allow("a", 2, 61));
        assert!(!r.allow("a", 2, 62));
        assert!(r.allow("b", 2, 62));
        assert!(r.allow("a", 2, 120));
    }
}
