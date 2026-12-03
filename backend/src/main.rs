use std::time::Duration;

use sqlx::postgres::PgPoolOptions;
use study_backend::{AppState, app, config::Config, db, now};
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let cfg = match Config::from_env() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("configuration error: {e}\nSee backend/.env.example.");
            std::process::exit(2);
        }
    };
    if cfg.dev_mode {
        tracing::warn!(
            "DEV_MODE is on: sign-in codes print to the console. Never use in production."
        );
    }
    match cfg.provider {
        study_backend::config::Provider::Ollama => tracing::warn!(
            "AI runs on the local Ollama model {} at {} (free, no moderation check on tutor chat).",
            cfg.ollama.model,
            cfg.ollama.base_url
        ),
        study_backend::config::Provider::OpenAi => tracing::info!("AI runs on OpenAI."),
    }
    if cfg.dev_free_ai {
        tracing::warn!("DEV_FREE_AI is on: everyone signed in gets Pro limits without paying.");
    }

    let pool = PgPoolOptions::new()
        .max_connections(10)
        .acquire_timeout(Duration::from_secs(5))
        .connect(&cfg.database_url)
        .await
        .expect("connect to Postgres");
    db::migrate(&pool).await.expect("run database migrations");

    // Hourly clean-up of expired sessions, old usage counters and old trial claims.
    let for_cleanup = pool.clone();
    tokio::spawn(async move {
        loop {
            if let Err(e) = db::cleanup(&for_cleanup, now()).await {
                tracing::error!("cleanup failed: {e}");
            }
            tokio::time::sleep(Duration::from_secs(3600)).await;
        }
    });

    let addr = cfg.bind_addr.clone();
    let router = app(AppState::production(pool, cfg));
    let listener = tokio::net::TcpListener::bind(&addr)
        .await
        .expect("bind address");
    tracing::info!("listening on {addr}");
    axum::serve(listener, router)
        .with_graceful_shutdown(async {
            tokio::signal::ctrl_c().await.ok();
        })
        .await
        .expect("server runs");
}
