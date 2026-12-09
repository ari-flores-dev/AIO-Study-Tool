//! HTTP routes. Request bodies are never logged; the trace layer records method, path,
//! status and timing only.

use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, FromRequestParts, State};
use axum::http::request::Parts;
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use study_ai_api::*;

use crate::billing::parse_subscription;
use crate::db::{self, Account, Meter};
use crate::llm::{LlmRequest, LlmResponse};
use crate::plan::{Entitlement, PlanRow, dev_entitlement, entitlement};
use crate::{AppError, AppState, crypto, now, prompts};

type St = State<Arc<AppState>>;
type ApiResult<T> = Result<Json<T>, AppError>;

/// Sign-in sessions last 90 days; signing in again is one emailed code.
const SESSION_TTL: i64 = 90 * 86_400;

pub fn router(state: Arc<AppState>) -> Router {
    Router::new()
        .route("/healthz", get(|| async { "ok" }))
        .route("/v1/auth/email/start", post(sign_in_start))
        .route("/v1/auth/email/verify", post(sign_in_verify))
        .route("/v1/auth/sign-out", post(sign_out))
        .route("/v1/me", get(me))
        .route("/v1/account", delete(delete_account))
        .route("/v1/trial", post(start_trial))
        .route("/v1/billing/checkout", post(checkout))
        .route("/v1/billing/portal", post(portal))
        .route("/v1/billing/cancel", post(cancel))
        .route("/v1/billing/resume", post(resume))
        .route("/v1/billing/apple", post(store_purchase))
        .route("/v1/billing/google", post(store_purchase))
        .route("/v1/webhooks/stripe", post(stripe_webhook))
        .route("/v1/ai/cards", post(ai_cards))
        .route("/v1/ai/explain", post(ai_explain))
        .route("/v1/ai/tutor", post(ai_tutor))
        .route("/v1/ai/distractors", post(ai_distractors))
        .route("/v1/ai/grade", post(ai_grade))
        .route("/v1/ai/study", post(ai_study))
        .route("/v1/ai/lessons", post(ai_lessons))
        .route("/v1/admin/stats", get(admin_stats))
        .layer(DefaultBodyLimit::max(256 * 1024))
        .layer(tower_http::trace::TraceLayer::new_for_http())
        .with_state(state)
}

/// Parse JSON ourselves so a bad body gets the same error shape as everything else.
fn parse<T: DeserializeOwned>(body: &Bytes) -> Result<T, AppError> {
    serde_json::from_slice(body).map_err(|e| AppError::bad(format!("Invalid request: {e}")))
}

/// A signed-in request: `Authorization: Bearer <token>`.
pub struct Authed {
    account: Account,
    token_hash: Vec<u8>,
}

impl FromRequestParts<Arc<AppState>> for Authed {
    type Rejection = AppError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &Arc<AppState>,
    ) -> Result<Self, Self::Rejection> {
        let unauthorized = || {
            AppError::new(
                StatusCode::UNAUTHORIZED,
                ErrorCode::Unauthorized,
                "Please sign in again.",
            )
        };
        let token = parts
            .headers
            .get(axum::http::header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "))
            .ok_or_else(unauthorized)?;
        let token_hash = crypto::sha256(token.trim().as_bytes());
        let account = db::account_by_session(&state.db, &token_hash, now())
            .await?
            .ok_or_else(unauthorized)?;
        Ok(Authed {
            account,
            token_hash,
        })
    }
}

// ---------------------------------------------------------------------------------------
// Sign-in

async fn sign_in_start(State(st): St, body: Bytes) -> Result<StatusCode, AppError> {
    let req: SignInStart = parse(&body)?;
    if !crypto::valid_email(&req.email) {
        return Err(AppError::bad("Please enter a valid email address."));
    }
    let t = now();
    // A global ceiling, so the endpoint can't be used to flood inboxes.
    if !st.limiter.allow("sign-in:global", 120, t) {
        return Err(rate_limited());
    }
    let identity = st.crypto.identity(&req.email);
    let code = crypto::new_code();
    let code_hash = st
        .crypto
        .keyed_hash("code", &format!("{}:{code}", hex(&identity)));
    if !db::put_code(&st.db, &identity, &code_hash, t).await? {
        return Err(AppError::new(
            StatusCode::TOO_MANY_REQUESTS,
            ErrorCode::RateLimited,
            "Too many codes sent to this address. Please wait an hour and try again.",
        ));
    }
    st.mailer
        .send_code(crypto::normalize_email(&req.email).as_str(), &code)
        .await
        .map_err(|e| {
            tracing::error!("{e}");
            AppError::new(
                StatusCode::SERVICE_UNAVAILABLE,
                ErrorCode::Unavailable,
                "We couldn't send the email just now. Please try again.",
            )
        })?;
    Ok(StatusCode::NO_CONTENT)
}

async fn sign_in_verify(State(st): St, body: Bytes) -> ApiResult<SignInResult> {
    let req: SignInVerify = parse(&body)?;
    let t = now();
    let identity = st.crypto.identity(&req.email);
    let code: String = req.code.chars().filter(|c| c.is_ascii_digit()).collect();
    let code_hash = st
        .crypto
        .keyed_hash("code", &format!("{}:{code}", hex(&identity)));
    if !db::take_code(&st.db, &identity, &code_hash, t).await? {
        return Err(AppError::new(
            StatusCode::UNAUTHORIZED,
            ErrorCode::Unauthorized,
            "That code is wrong or has expired. Ask for a new one.",
        ));
    }
    let account = db::account_for_identity(&st.db, &identity, t).await?;
    let token = crypto::new_token();
    let expires_at = t + SESSION_TTL;
    db::create_session(
        &st.db,
        &account.id,
        &crypto::sha256(token.as_bytes()),
        expires_at,
    )
    .await?;
    Ok(Json(SignInResult { token, expires_at }))
}

async fn sign_out(State(st): St, a: Authed) -> Result<StatusCode, AppError> {
    db::delete_session(&st.db, &a.token_hash).await?;
    Ok(StatusCode::NO_CONTENT)
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

// ---------------------------------------------------------------------------------------
// Account and plan

async fn me(State(st): St, a: Authed) -> ApiResult<Me> {
    Ok(Json(me_for(&st, &a.account).await?))
}

async fn me_for(st: &AppState, account: &Account) -> Result<Me, AppError> {
    let t = now();
    let ent = entitlement_or_dev(st, account, t);
    let trial_available =
        ent.is_none() && !db::trial_claimed(&st.db, &account.identity_hash).await?;
    Ok(match ent {
        Some(e) => Me {
            usage: db::usage(&st.db, &account.id, e.window.0).await?,
            limits: e.limits,
            resets_at: Some(e.window.1.min(e.plan.ends_at.unwrap_or(i64::MAX))),
            plan: Some(e.plan),
            trial_available,
        },
        None => Me {
            plan: None,
            trial_available,
            usage: Usage::default(),
            limits: Limits::default(),
            resets_at: None,
        },
    })
}

/// Delete the account. A Stripe subscription ends at once so nobody is billed for an
/// account that no longer exists; billing records stay only with Stripe, as the law needs.
async fn delete_account(State(st): St, a: Authed) -> Result<StatusCode, AppError> {
    let acct = &a.account;
    if let Some(sub) = acct
        .stripe_subscription_enc
        .as_deref()
        .and_then(|e| st.crypto.decrypt(e))
    {
        let live = matches!(
            acct.plan.status.as_deref(),
            Some("active" | "trialing" | "past_due" | "unpaid" | "incomplete")
        );
        if live && let Err(e) = st.billing.cancel_now(&sub).await {
            tracing::error!("cancel on delete: {e}");
            return Err(AppError::new(
                StatusCode::SERVICE_UNAVAILABLE,
                ErrorCode::Unavailable,
                "We couldn't end your subscription just now, so the account wasn't deleted. Please try again.",
            ));
        }
    }
    db::delete_account(&st.db, &acct.id).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn start_trial(State(st): St, a: Authed) -> ApiResult<Me> {
    let t = now();
    if entitlement(&a.account.plan, t).is_some() {
        return Err(AppError::new(
            StatusCode::CONFLICT,
            ErrorCode::Conflict,
            "You already have AI on this account.",
        ));
    }
    if !db::claim_trial(&st.db, &a.account.identity_hash, t).await? {
        return Err(AppError::new(
            StatusCode::CONFLICT,
            ErrorCode::TrialUsed,
            "The free trial has already been used with this email address.",
        ));
    }
    let plan = PlanRow {
        plan_source: Some(PlanSource::Trial.as_str().into()),
        tier: Some(TRIAL_TIER.as_str().into()),
        status: Some("trialing".into()),
        period_start: Some(t),
        period_end: Some(t + TRIAL_DAYS * 86_400),
        cancel_at_period_end: true,
    };
    db::set_plan(&st.db, &a.account.id, &plan).await?;
    let mut account = a.account;
    account.plan = plan;
    Ok(Json(me_for(&st, &account).await?))
}

// ---------------------------------------------------------------------------------------
// Billing

fn billing_down(e: impl std::fmt::Display) -> AppError {
    tracing::error!("{e}");
    AppError::new(
        StatusCode::SERVICE_UNAVAILABLE,
        ErrorCode::Unavailable,
        "The payment service isn't reachable just now. Please try again.",
    )
}

async fn checkout(State(st): St, a: Authed, body: Bytes) -> ApiResult<UrlResponse> {
    let req: CheckoutRequest = parse(&body)?;
    if let Some(e) = entitlement(&a.account.plan, now())
        && e.plan.source != PlanSource::Trial
    {
        let msg = match e.plan.source {
            PlanSource::Stripe => {
                "You already have a plan. Use Manage billing to switch plans; the change is prorated."
            }
            _ => "Your plan was bought in the App Store or Google Play. Change it there.",
        };
        return Err(AppError::new(
            StatusCode::CONFLICT,
            ErrorCode::Conflict,
            msg,
        ));
    }
    let price = st
        .cfg
        .stripe
        .price_for(req.tier, req.interval)
        .ok_or_else(|| AppError::bad("That plan isn't on sale yet."))?;
    let customer = a
        .account
        .stripe_customer_enc
        .as_deref()
        .and_then(|e| st.crypto.decrypt(e));
    let url = st
        .billing
        .checkout_url(&a.account.id, price, customer.as_deref())
        .await
        .map_err(billing_down)?;
    Ok(Json(UrlResponse { url }))
}

async fn portal(State(st): St, a: Authed) -> ApiResult<UrlResponse> {
    let customer = a
        .account
        .stripe_customer_enc
        .as_deref()
        .and_then(|e| st.crypto.decrypt(e))
        .ok_or_else(|| {
            AppError::new(
                StatusCode::NOT_FOUND,
                ErrorCode::NotFound,
                "There's no web subscription on this account.",
            )
        })?;
    let url = st
        .billing
        .portal_url(&customer)
        .await
        .map_err(billing_down)?;
    Ok(Json(UrlResponse { url }))
}

/// One-click cancel: no survey, no offers. AI keeps working until the paid period ends.
async fn cancel(State(st): St, a: Authed) -> ApiResult<Me> {
    set_cancel(st, a, true).await
}

async fn resume(State(st): St, a: Authed) -> ApiResult<Me> {
    set_cancel(st, a, false).await
}

async fn set_cancel(st: Arc<AppState>, a: Authed, cancel: bool) -> ApiResult<Me> {
    let mut account = a.account;
    let ent = entitlement(&account.plan, now());
    match ent.as_ref().map(|e| e.plan.source) {
        Some(PlanSource::Stripe) => {
            let sub = account
                .stripe_subscription_enc
                .as_deref()
                .and_then(|e| st.crypto.decrypt(e))
                .ok_or_else(|| AppError::internal("stripe plan without subscription id"))?;
            st.billing
                .set_cancel_at_period_end(&sub, cancel)
                .await
                .map_err(billing_down)?;
        }
        // A trial never turns into a charge, so ending it early just ends it now.
        Some(PlanSource::Trial) if cancel => {
            let mut plan = account.plan.clone();
            plan.period_end = Some(now());
            plan.status = Some("canceled".into());
            db::set_plan(&st.db, &account.id, &plan).await?;
            account.plan = plan;
            return Ok(Json(me_for(&st, &account).await?));
        }
        Some(PlanSource::Apple | PlanSource::Google) => {
            return Err(AppError::new(
                StatusCode::CONFLICT,
                ErrorCode::Conflict,
                "This plan is managed in the App Store or Google Play.",
            ));
        }
        _ => {
            return Err(AppError::new(
                StatusCode::NOT_FOUND,
                ErrorCode::NotFound,
                "There's no subscription to change.",
            ));
        }
    }
    db::set_cancel_flag(&st.db, &account.id, cancel).await?;
    account.plan.cancel_at_period_end = cancel;
    Ok(Json(me_for(&st, &account).await?))
}

/// Apple and Google purchases arrive with the mobile release (milestone 7).
async fn store_purchase() -> AppError {
    AppError::new(
        StatusCode::NOT_IMPLEMENTED,
        ErrorCode::NotImplemented,
        "In-app purchases on phones aren't available yet.",
    )
}

async fn stripe_webhook(
    State(st): St,
    headers: HeaderMap,
    body: Bytes,
) -> Result<StatusCode, AppError> {
    let sig = headers
        .get("stripe-signature")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if !crypto::verify_stripe_signature(&st.cfg.stripe.webhook_secret, sig, &body, now(), 300) {
        return Err(AppError::bad("bad signature"));
    }
    let event: Value = parse(&body)?;
    let id = event["id"].as_str().unwrap_or_default().to_string();
    if id.is_empty() || db::event_seen(&st.db, &id, now()).await? {
        return Ok(StatusCode::OK);
    }
    if let Err(e) = handle_event(&st, &event).await {
        // Let Stripe retry later.
        db::forget_event(&st.db, &id).await.ok();
        return Err(e);
    }
    Ok(StatusCode::OK)
}

async fn handle_event(st: &AppState, event: &Value) -> Result<(), AppError> {
    let obj = &event["data"]["object"];
    match event["type"].as_str().unwrap_or("") {
        "checkout.session.completed" => {
            let (Some(account_id), Some(customer)) = (
                obj["client_reference_id"].as_str(),
                obj["customer"].as_str(),
            ) else {
                return Ok(());
            };
            if db::account_by_id(&st.db, account_id).await?.is_none() {
                return Ok(());
            }
            let sub_enc = obj["subscription"].as_str().map(|s| st.crypto.encrypt(s));
            db::set_stripe_ids(
                &st.db,
                account_id,
                &st.crypto.keyed_hash("stripe_customer", customer),
                &st.crypto.encrypt(customer),
                sub_enc.as_deref(),
            )
            .await?;
        }
        "customer.subscription.created"
        | "customer.subscription.updated"
        | "customer.subscription.deleted"
        | "customer.subscription.paused"
        | "customer.subscription.resumed" => {
            let Some(sub) = parse_subscription(obj) else {
                return Ok(());
            };
            let customer_hash = st.crypto.keyed_hash("stripe_customer", &sub.customer);
            let account = match &sub.account_id {
                Some(id) => db::account_by_id(&st.db, id).await?,
                None => None,
            };
            let account = match account {
                Some(a) => Some(a),
                None => db::account_by_customer(&st.db, &customer_hash).await?,
            };
            let Some(account) = account else {
                return Ok(());
            };
            let live = matches!(sub.status.as_str(), "active" | "trialing" | "past_due");
            let current = account
                .stripe_subscription_enc
                .as_deref()
                .and_then(|e| st.crypto.decrypt(e));
            // A late event about an old subscription must not end a newer one.
            if !live && current.as_deref().is_some_and(|c| c != sub.id) {
                return Ok(());
            }
            let Some((tier, _)) = sub
                .price_id
                .as_deref()
                .and_then(|p| st.cfg.stripe.plan_for_price(p))
            else {
                tracing::warn!("subscription with an unknown price; ignored");
                return Ok(());
            };
            db::set_stripe_ids(
                &st.db,
                &account.id,
                &customer_hash,
                &st.crypto.encrypt(&sub.customer),
                Some(&st.crypto.encrypt(&sub.id)),
            )
            .await?;
            let status = if event["type"] == "customer.subscription.deleted" {
                "canceled".to_string()
            } else {
                sub.status.clone()
            };
            db::set_plan(
                &st.db,
                &account.id,
                &PlanRow {
                    plan_source: Some(PlanSource::Stripe.as_str().into()),
                    tier: Some(tier.as_str().into()),
                    status: Some(status),
                    period_start: sub.period_start,
                    period_end: sub.period_end,
                    cancel_at_period_end: sub.cancel_at_period_end,
                },
            )
            .await?;
        }
        _ => {}
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------
// AI

fn rate_limited() -> AppError {
    AppError::new(
        StatusCode::TOO_MANY_REQUESTS,
        ErrorCode::RateLimited,
        "Too many requests at once. Please wait a moment.",
    )
}

fn unavailable() -> AppError {
    AppError::new(
        StatusCode::SERVICE_UNAVAILABLE,
        ErrorCode::Unavailable,
        "AI isn't available just now. Everything else in the app still works; please try again later.",
    )
}

fn month(t: i64) -> String {
    chrono::DateTime::<chrono::Utc>::from_timestamp(t, 0)
        .unwrap_or_default()
        .format("%Y-%m")
        .to_string()
}

/// The account's plan, or free Pro limits when the server runs with `DEV_FREE_AI`.
fn entitlement_or_dev(st: &AppState, account: &Account, t: i64) -> Option<Entitlement> {
    entitlement(&account.plan, t).or_else(|| st.cfg.dev_free_ai.then(|| dev_entitlement(t)))
}

/// Checks before any AI call: a plan, the per-minute rate, and the monthly spending cap.
async fn gate(st: &AppState, account: &Account) -> Result<Entitlement, AppError> {
    let t = now();
    let ent = entitlement_or_dev(st, account, t).ok_or_else(|| {
        AppError::new(
            StatusCode::PAYMENT_REQUIRED,
            ErrorCode::NoPlan,
            "AI needs a plan. Start the free trial or pick a plan in Settings.",
        )
    })?;
    if !st
        .limiter
        .allow(&format!("ai:{}", account.id), st.cfg.rate_per_minute, t)
    {
        return Err(rate_limited());
    }
    let spent = month_spend_usd(st, &month(t)).await?;
    if spent >= st.cfg.openai.monthly_cap_usd {
        tracing::error!("monthly OpenAI spending cap reached");
        return Err(unavailable());
    }
    Ok(ent)
}

pub async fn month_spend_usd(st: &AppState, month: &str) -> Result<f64, AppError> {
    let prices = &st.cfg.openai.prices;
    // An unpriced model is costed at the dearest known price, to stay on the safe side.
    let worst = prices
        .values()
        .fold((0.0f64, 0.0f64), |a, b| (a.0.max(b.0), a.1.max(b.1)));
    Ok(db::month_spend(&st.db, month)
        .await?
        .into_iter()
        .map(|(model, i, o, _)| {
            let (pi, po) = prices.get(&model).copied().unwrap_or(worst);
            (i as f64 * pi + o as f64 * po) / 1e6
        })
        .sum())
}

async fn reserve(
    st: &AppState,
    account: &Account,
    ent: &Entitlement,
    meter: Meter,
    want: u32,
) -> Result<u32, AppError> {
    let limit = match meter {
        Meter::Chat => ent.limits.chat,
        Meter::Cards => ent.limits.cards,
        Meter::Lessons => ent.limits.lessons,
    };
    let granted = db::reserve(&st.db, &account.id, ent.window.0, meter, want, limit).await?;
    if granted == 0 {
        let what = match meter {
            Meter::Chat => "AI messages",
            Meter::Cards => "AI cards",
            Meter::Lessons => "AI lessons",
        };
        let when = chrono::DateTime::<chrono::Utc>::from_timestamp(ent.window.1, 0)
            .map(|d| d.format("%B %-d").to_string())
            .unwrap_or_default();
        let upgrade = if ent.plan.tier == Tier::Pro {
            ""
        } else {
            " A bigger plan has more."
        };
        return Err(AppError::new(
            StatusCode::PAYMENT_REQUIRED,
            ErrorCode::LimitReached,
            format!(
                "You've used this month's {what}. They reset on {when}.{upgrade} Nothing is charged automatically."
            ),
        ));
    }
    Ok(granted)
}

async fn refund(st: &AppState, account: &Account, ent: &Entitlement, meter: Meter, n: u32) {
    if let Err(e) = db::refund(&st.db, &account.id, ent.window.0, meter, n).await {
        tracing::error!("refund failed: {e}");
    }
}

async fn call(st: &AppState, req: LlmRequest) -> Result<LlmResponse, AppError> {
    let model = req.model.clone();
    let res = st.llm.complete(req).await.map_err(|e| {
        tracing::error!("{e}");
        unavailable()
    })?;
    if let Err(e) = db::add_spend(
        &st.db,
        &month(now()),
        &model,
        res.input_tokens,
        res.output_tokens,
    )
    .await
    {
        tracing::error!("spend not recorded: {e}");
    }
    Ok(res)
}

fn chat_model(st: &AppState, tier: Tier) -> String {
    st.cfg.openai.chat_models[&tier].clone()
}

fn check_len(what: &str, s: &str, max: usize) -> Result<(), AppError> {
    if s.chars().count() > max {
        return Err(AppError::bad(format!("{what} is too long.")));
    }
    Ok(())
}

fn clip(s: &str, max: usize) -> String {
    s.trim().chars().take(max).collect()
}

async fn usage_now(st: &AppState, account: &Account, ent: &Entitlement) -> Result<Usage, AppError> {
    Ok(db::usage(&st.db, &account.id, ent.window.0).await?)
}

#[derive(serde::Deserialize)]
struct CardsOut {
    cards: Vec<GeneratedCard>,
}

/// Keep cards that are well formed: text on the front, an answer, and real cloze markup.
/// A figure id the request didn't list is dropped.
pub fn clean_cards(
    cards: Vec<GeneratedCard>,
    max: usize,
    figures: &[FigureRef],
) -> Vec<GeneratedCard> {
    let mut seen = std::collections::HashSet::new();
    cards
        .into_iter()
        .map(|c| GeneratedCard {
            kind: c.kind,
            front: clip(&c.front, MAX_FIELD_CHARS),
            back: clip(&c.back, MAX_FIELD_CHARS),
            source_quote: clip(&c.source_quote, 300),
            figure: known_figure(c.figure.as_deref(), figures),
        })
        .filter(|c| !c.front.is_empty())
        .filter(|c| match c.kind {
            CardKind::Basic => !c.back.is_empty(),
            CardKind::Cloze => c.front.contains("{{c") && c.front.contains("}}"),
        })
        .filter(|c| seen.insert(c.front.to_lowercase()))
        .take(max)
        .collect()
}

async fn ai_cards(State(st): St, a: Authed, body: Bytes) -> ApiResult<CardsResponse> {
    let req: CardsRequest = parse(&body)?;
    let text = req.text.trim();
    if text.is_empty() {
        return Err(AppError::bad("There's no text to make cards from."));
    }
    check_len("The text", text, MAX_CHUNK_CHARS)?;
    if let Some(f) = &req.focus {
        check_len("The focus", f, 300)?;
    }
    check_figures(&req.figures)?;
    let want = req.max_cards.clamp(1, MAX_CARDS_PER_REQUEST);
    let ent = gate(&st, &a.account).await?;
    let granted = reserve(&st, &a.account, &ent, Meter::Cards, want).await?;
    let llm_req = LlmRequest {
        model: st.cfg.openai.cards_model.clone(),
        system: prompts::cards_system(req.subject, req.language.as_deref(), req.focus.as_deref()),
        messages: vec![("user", prompts::cards_user(text, granted, &req.figures))],
        schema: Some(("cards", prompts::cards_schema())),
        max_output_tokens: 1_000 + granted * 250,
    };
    // One retry on output that doesn't parse, then give up.
    let mut cards = None;
    for _ in 0..2 {
        match call(&st, llm_req.clone()).await {
            Ok(res) => {
                if let Ok(out) = serde_json::from_str::<CardsOut>(&res.text) {
                    cards = Some(out.cards);
                    break;
                }
            }
            Err(e) => {
                refund(&st, &a.account, &ent, Meter::Cards, granted).await;
                return Err(e);
            }
        }
    }
    let Some(cards) = cards else {
        refund(&st, &a.account, &ent, Meter::Cards, granted).await;
        return Err(unavailable());
    };
    let cards = clean_cards(cards, granted as usize, &req.figures);
    refund(
        &st,
        &a.account,
        &ent,
        Meter::Cards,
        granted - cards.len() as u32,
    )
    .await;
    Ok(Json(CardsResponse {
        cards,
        usage: usage_now(&st, &a.account, &ent).await?,
    }))
}

async fn ai_explain(State(st): St, a: Authed, body: Bytes) -> ApiResult<TextResponse> {
    let req: ExplainRequest = parse(&body)?;
    check_len("The card", &req.front, MAX_FIELD_CHARS)?;
    check_len("The answer", &req.back, MAX_FIELD_CHARS)?;
    if let Some(x) = &req.answer {
        check_len("Your answer", x, MAX_FIELD_CHARS)?;
    }
    let ent = gate(&st, &a.account).await?;
    reserve(&st, &a.account, &ent, Meter::Chat, 1).await?;
    let res = call(
        &st,
        LlmRequest {
            model: chat_model(&st, ent.plan.tier),
            system: prompts::explain_system(req.subject, req.language.as_deref()),
            messages: vec![(
                "user",
                prompts::explain_user(&req.front, &req.back, req.answer.as_deref()),
            )],
            schema: None,
            max_output_tokens: 1_500,
        },
    )
    .await;
    let res = match res {
        Ok(r) => r,
        Err(e) => {
            refund(&st, &a.account, &ent, Meter::Chat, 1).await;
            return Err(e);
        }
    };
    Ok(Json(TextResponse {
        text: res.text.trim().to_string(),
        usage: usage_now(&st, &a.account, &ent).await?,
    }))
}

fn flagged() -> AppError {
    AppError::new(
        StatusCode::UNPROCESSABLE_ENTITY,
        ErrorCode::Flagged,
        "The tutor can't answer that. If you're going through something hard, please reach out to someone you trust or a local crisis line.",
    )
}

async fn ai_tutor(State(st): St, a: Authed, body: Bytes) -> ApiResult<TextResponse> {
    let req: TutorRequest = parse(&body)?;
    check_len("The card", &req.front, MAX_FIELD_CHARS)?;
    check_len("The answer", &req.back, MAX_FIELD_CHARS)?;
    if req.messages.is_empty() || req.messages.len() > MAX_TUTOR_TURNS {
        return Err(AppError::bad(
            "The conversation is too long. Start a new one.",
        ));
    }
    for m in &req.messages {
        check_len("A message", &m.text, MAX_FIELD_CHARS)?;
    }
    let last = req.messages.last().expect("not empty");
    if last.role != Role::User || last.text.trim().is_empty() {
        return Err(AppError::bad("The last message must be the learner's."));
    }
    let ent = gate(&st, &a.account).await?;
    if st.llm.flagged(&last.text).await.map_err(|e| {
        tracing::error!("{e}");
        unavailable()
    })? {
        return Err(flagged());
    }
    reserve(&st, &a.account, &ent, Meter::Chat, 1).await?;
    let res = call(
        &st,
        LlmRequest {
            model: chat_model(&st, ent.plan.tier),
            system: prompts::tutor_system(
                req.subject,
                req.language.as_deref(),
                &req.front,
                &req.back,
            ),
            messages: prompts::tutor_messages(&req.messages),
            schema: None,
            max_output_tokens: 1_500,
        },
    )
    .await;
    let res = match res {
        Ok(r) => r,
        Err(e) => {
            refund(&st, &a.account, &ent, Meter::Chat, 1).await;
            return Err(e);
        }
    };
    if st.llm.flagged(&res.text).await.unwrap_or(false) {
        return Err(flagged());
    }
    Ok(Json(TextResponse {
        text: res.text.trim().to_string(),
        usage: usage_now(&st, &a.account, &ent).await?,
    }))
}

#[derive(serde::Deserialize)]
struct OptionsOut {
    options: Vec<String>,
}

async fn ai_distractors(State(st): St, a: Authed, body: Bytes) -> ApiResult<DistractorsResponse> {
    let req: DistractorsRequest = parse(&body)?;
    check_len("The card", &req.front, MAX_FIELD_CHARS)?;
    check_len("The answer", &req.back, MAX_FIELD_CHARS)?;
    let count = req.count.clamp(1, MAX_DISTRACTORS);
    let ent = gate(&st, &a.account).await?;
    reserve(&st, &a.account, &ent, Meter::Chat, 1).await?;
    let res = call(
        &st,
        LlmRequest {
            model: st.cfg.openai.cards_model.clone(),
            system: prompts::distractors_system(req.subject, req.language.as_deref()),
            messages: vec![(
                "user",
                prompts::distractors_user(&req.front, &req.back, count),
            )],
            schema: Some(("options", prompts::distractors_schema())),
            max_output_tokens: 800,
        },
    )
    .await;
    let parsed = res
        .ok()
        .and_then(|r| serde_json::from_str::<OptionsOut>(&r.text).ok());
    let Some(out) = parsed else {
        refund(&st, &a.account, &ent, Meter::Chat, 1).await;
        return Err(unavailable());
    };
    let right = req.back.trim().to_lowercase();
    let mut options: Vec<String> = Vec::new();
    for o in out.options {
        let o = clip(&o, MAX_FIELD_CHARS);
        if !o.is_empty()
            && o.to_lowercase() != right
            && !options.iter().any(|x| x.eq_ignore_ascii_case(&o))
        {
            options.push(o);
        }
    }
    options.truncate(count as usize);
    Ok(Json(DistractorsResponse {
        options,
        usage: usage_now(&st, &a.account, &ent).await?,
    }))
}

#[derive(serde::Deserialize)]
struct GradeOut {
    verdict: GradeVerdict,
    feedback: String,
}

async fn ai_grade(State(st): St, a: Authed, body: Bytes) -> ApiResult<GradeResponse> {
    let req: GradeRequest = parse(&body)?;
    for (what, s) in [
        ("The question", &req.prompt),
        ("The expected answer", &req.expected),
        ("Your answer", &req.answer),
    ] {
        check_len(what, s, MAX_FIELD_CHARS)?;
    }
    let ent = gate(&st, &a.account).await?;
    reserve(&st, &a.account, &ent, Meter::Chat, 1).await?;
    let res = call(
        &st,
        LlmRequest {
            model: chat_model(&st, ent.plan.tier),
            system: prompts::grade_system(req.language.as_deref()),
            messages: vec![(
                "user",
                prompts::grade_user(&req.prompt, &req.expected, &req.answer),
            )],
            schema: Some(("grade", prompts::grade_schema())),
            max_output_tokens: 800,
        },
    )
    .await;
    let parsed = res
        .ok()
        .and_then(|r| serde_json::from_str::<GradeOut>(&r.text).ok());
    let Some(out) = parsed else {
        refund(&st, &a.account, &ent, Meter::Chat, 1).await;
        return Err(unavailable());
    };
    Ok(Json(GradeResponse {
        verdict: out.verdict,
        feedback: clip(&out.feedback, MAX_FIELD_CHARS),
        usage: usage_now(&st, &a.account, &ent).await?,
    }))
}

// ---------------------------------------------------------------------------------------
// Studying the learner's own material: tutor chat and lesson plans.

/// The id if the request listed a figure with it, else `None` (models sometimes invent).
fn known_figure(id: Option<&str>, figures: &[FigureRef]) -> Option<String> {
    let id = id?.trim();
    figures.iter().any(|f| f.id == id).then(|| id.to_string())
}

fn check_figures(figures: &[FigureRef]) -> Result<(), AppError> {
    if figures.len() > MAX_FIGURES {
        return Err(AppError::bad("Too many pictures in one request."));
    }
    for f in figures {
        if !is_figure_id(&f.id) {
            return Err(AppError::bad("A picture id is not valid."));
        }
        check_len("A picture caption", &f.caption, 300)?;
        check_len("A page label", &f.label, 40)?;
    }
    Ok(())
}

fn check_material(
    title: &str,
    excerpts: &[Excerpt],
    figures: &[FigureRef],
) -> Result<(), AppError> {
    check_len("The title", title, 200)?;
    if excerpts.is_empty() || excerpts.iter().all(|e| e.text.trim().is_empty()) {
        return Err(AppError::bad(
            "There's no text from your material to study.",
        ));
    }
    if excerpts.len() > MAX_EXCERPTS {
        return Err(AppError::bad("Too many pages in one request."));
    }
    let total: usize = excerpts.iter().map(|e| e.text.chars().count()).sum();
    if total > MAX_MATERIAL_CHARS {
        return Err(AppError::bad("The material sent is too long."));
    }
    for e in excerpts {
        check_len("A page label", &e.label, 40)?;
    }
    check_figures(figures)
}

/// Keep `[[fig:ID]]` markers for listed pictures, on lines of their own, and drop the rest.
/// Returns the text and the ids shown, in order, without repeats.
pub fn clean_reply_figures(text: &str, figures: &[FigureRef]) -> (String, Vec<String>) {
    let mut out = String::new();
    let mut shown: Vec<String> = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find("[[fig:") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 6..];
        let Some(end) = after.find("]]") else {
            rest = after;
            break;
        };
        let id = after[..end].trim();
        if figures.iter().any(|f| f.id == id) && !shown.iter().any(|s| s == id) {
            if !out.is_empty() && !out.ends_with('\n') {
                out.push('\n');
            }
            out.push_str(&format!("[[fig:{id}]]\n"));
            shown.push(id.to_string());
        }
        rest = after[end + 2..].trim_start_matches([' ', '\t']);
        rest = rest.strip_prefix('\n').unwrap_or(rest);
    }
    out.push_str(rest);
    (out.trim().to_string(), shown)
}

async fn ai_study(State(st): St, a: Authed, body: Bytes) -> ApiResult<StudyChatResponse> {
    let req: StudyChatRequest = parse(&body)?;
    check_material(&req.title, &req.excerpts, &req.figures)?;
    if req.messages.is_empty() || req.messages.len() > MAX_TUTOR_TURNS {
        return Err(AppError::bad(
            "The conversation is too long. Start a new one.",
        ));
    }
    for m in &req.messages {
        check_len("A message", &m.text, MAX_FIELD_CHARS)?;
    }
    let last = req.messages.last().expect("not empty");
    if last.role != Role::User || last.text.trim().is_empty() {
        return Err(AppError::bad("The last message must be the learner's."));
    }
    let ent = gate(&st, &a.account).await?;
    if st.llm.flagged(&last.text).await.map_err(|e| {
        tracing::error!("{e}");
        unavailable()
    })? {
        return Err(flagged());
    }
    reserve(&st, &a.account, &ent, Meter::Chat, 1).await?;
    let res = call(
        &st,
        LlmRequest {
            model: chat_model(&st, ent.plan.tier),
            system: prompts::study_system(
                req.subject,
                req.language.as_deref(),
                &req.title,
                &req.excerpts,
                &req.figures,
            ),
            messages: prompts::tutor_messages(&req.messages),
            schema: None,
            max_output_tokens: 2_000,
        },
    )
    .await;
    let res = match res {
        Ok(r) => r,
        Err(e) => {
            refund(&st, &a.account, &ent, Meter::Chat, 1).await;
            return Err(e);
        }
    };
    if st.llm.flagged(&res.text).await.unwrap_or(false) {
        return Err(flagged());
    }
    let (text, figures) = clean_reply_figures(res.text.trim(), &req.figures);
    Ok(Json(StudyChatResponse {
        text,
        figures,
        usage: usage_now(&st, &a.account, &ent).await?,
    }))
}

/// The flat step the model writes (every field present, unused ones empty).
#[derive(serde::Deserialize)]
struct StepOut {
    kind: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    body: String,
    #[serde(default)]
    front: String,
    #[serde(default)]
    back: String,
    #[serde(default)]
    question: String,
    #[serde(default)]
    options: Vec<String>,
    #[serde(default)]
    answer: i64,
    #[serde(default)]
    explanation: String,
    #[serde(default)]
    figure: String,
}

#[derive(serde::Deserialize)]
struct LessonOut {
    title: String,
    #[serde(default)]
    objectives: Vec<String>,
    #[serde(default)]
    steps: Vec<StepOut>,
}

#[derive(serde::Deserialize)]
struct PlanOut {
    title: String,
    #[serde(default)]
    summary: String,
    lessons: Vec<LessonOut>,
}

fn clean_step(s: StepOut, figures: &[FigureRef]) -> Option<PlannedStep> {
    let figure = known_figure(Some(&s.figure), figures);
    match s.kind.as_str() {
        "teach" => {
            let body = clip(&s.body, MAX_FIELD_CHARS);
            (!body.is_empty() || figure.is_some()).then(|| PlannedStep::Teach {
                title: clip(&s.title, 200),
                body,
                figure,
            })
        }
        "card" => {
            let (front, back) = (
                clip(&s.front, MAX_FIELD_CHARS),
                clip(&s.back, MAX_FIELD_CHARS),
            );
            (!front.is_empty() && !back.is_empty()).then_some(PlannedStep::Card {
                front,
                back,
                figure,
            })
        }
        "quiz" => {
            let question = clip(&s.question, MAX_FIELD_CHARS);
            let answer = usize::try_from(s.answer).ok()?;
            let right = clip(s.options.get(answer)?, 500);
            // Drop empty and repeated options, keeping track of where the right one went.
            let mut options: Vec<String> = Vec::new();
            for o in &s.options {
                let o = clip(o, 500);
                if !o.is_empty() && !options.iter().any(|x| x.eq_ignore_ascii_case(&o)) {
                    options.push(o);
                }
            }
            options.truncate(5);
            let answer = options.iter().position(|o| *o == right)?;
            (!question.is_empty() && options.len() >= 2).then(|| PlannedStep::Quiz {
                question,
                options,
                answer: answer as u32,
                explanation: clip(&s.explanation, MAX_FIELD_CHARS),
                figure,
            })
        }
        _ => None,
    }
}

/// Check a plan from the model: known kinds, real answers, known pictures, sane sizes.
/// Lessons left with no steps are dropped.
fn clean_plan(out: PlanOut, max_lessons: usize, figures: &[FigureRef]) -> Option<LessonPlan> {
    let lessons: Vec<PlannedLesson> = out
        .lessons
        .into_iter()
        .filter_map(|l| {
            let steps: Vec<PlannedStep> = l
                .steps
                .into_iter()
                .filter_map(|s| clean_step(s, figures))
                .take(MAX_STEPS_PER_LESSON)
                .collect();
            let title = clip(&l.title, 200);
            (!steps.is_empty() && !title.is_empty()).then(|| PlannedLesson {
                title,
                objectives: l
                    .objectives
                    .iter()
                    .map(|o| clip(o, 300))
                    .filter(|o| !o.is_empty())
                    .take(4)
                    .collect(),
                steps,
            })
        })
        .take(max_lessons)
        .collect();
    (!lessons.is_empty()).then(|| LessonPlan {
        title: clip(&out.title, 200),
        summary: clip(&out.summary, 500),
        lessons,
    })
}

async fn ai_lessons(State(st): St, a: Authed, body: Bytes) -> ApiResult<LessonPlanResponse> {
    let req: LessonPlanRequest = parse(&body)?;
    let topic = req
        .topic
        .as_deref()
        .map(str::trim)
        .filter(|t| !t.is_empty() && req.excerpts.is_empty());
    match topic {
        Some(t) => {
            check_len("The title", &req.title, 200)?;
            check_len("The topic", t, 200)?;
            if !req.figures.is_empty() {
                return Err(AppError::bad("A topic has no pictures."));
            }
        }
        None => check_material(&req.title, &req.excerpts, &req.figures)?,
    }
    if let Some(f) = &req.focus {
        check_len("The goal", f, 300)?;
    }
    let lessons = req.lessons.clamp(1, MAX_LESSONS_PER_PLAN);
    let ent = gate(&st, &a.account).await?;
    reserve(&st, &a.account, &ent, Meter::Lessons, 1).await?;
    let llm_req = LlmRequest {
        model: chat_model(&st, ent.plan.tier),
        system: match topic {
            Some(_) => prompts::topic_lessons_system(
                req.subject,
                req.language.as_deref(),
                req.focus.as_deref(),
            ),
            None => {
                prompts::lessons_system(req.subject, req.language.as_deref(), req.focus.as_deref())
            }
        },
        messages: vec![(
            "user",
            match topic {
                Some(t) => prompts::topic_lessons_user(t, lessons),
                None => prompts::lessons_user(&req.title, &req.excerpts, &req.figures, lessons),
            },
        )],
        schema: Some(("lessons", prompts::lessons_schema())),
        max_output_tokens: 1_200 + lessons * 900,
    };
    // One retry on output that doesn't parse or has nothing usable, then give up.
    let mut plan = None;
    for _ in 0..2 {
        match call(&st, llm_req.clone()).await {
            Ok(res) => {
                if let Some(p) = serde_json::from_str::<PlanOut>(&res.text)
                    .ok()
                    .and_then(|o| clean_plan(o, lessons as usize, &req.figures))
                {
                    plan = Some(p);
                    break;
                }
            }
            Err(e) => {
                refund(&st, &a.account, &ent, Meter::Lessons, 1).await;
                return Err(e);
            }
        }
    }
    let Some(mut plan) = plan else {
        refund(&st, &a.account, &ent, Meter::Lessons, 1).await;
        return Err(unavailable());
    };
    if plan.title.is_empty() {
        plan.title = clip(&req.title, 200);
    }
    Ok(Json(LessonPlanResponse {
        plan,
        usage: usage_now(&st, &a.account, &ent).await?,
    }))
}

// ---------------------------------------------------------------------------------------
// Operator view: aggregate numbers only. There is no endpoint that lists people.

async fn admin_stats(State(st): St, headers: HeaderMap) -> ApiResult<Value> {
    let ok = st.cfg.admin_token.as_deref().is_some_and(|t| {
        headers
            .get(axum::http::header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "))
            .is_some_and(|given| crypto::constant_time_eq(given.as_bytes(), t.as_bytes()))
    });
    if !ok {
        return Err(AppError::new(
            StatusCode::UNAUTHORIZED,
            ErrorCode::Unauthorized,
            "unauthorized",
        ));
    }
    let t = now();
    let m = month(t);
    let plans: Vec<Value> = db::plan_counts(&st.db, t)
        .await?
        .into_iter()
        .map(|(source, tier, n)| json!({ "source": source, "tier": tier, "count": n }))
        .collect();
    let models: Vec<Value> = db::month_spend(&st.db, &m)
        .await?
        .into_iter()
        .map(|(model, i, o, r)| {
            json!({ "model": model, "input_tokens": i, "output_tokens": o, "requests": r })
        })
        .collect();
    Ok(Json(json!({
        "month": m,
        "active_plans": plans,
        "openai": models,
        "openai_spend_usd": month_spend_usd(&st, &m).await?,
        "openai_cap_usd": st.cfg.openai.monthly_cap_usd,
    })))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(kind: CardKind, front: &str, back: &str) -> GeneratedCard {
        GeneratedCard {
            kind,
            front: front.into(),
            back: back.into(),
            source_quote: String::new(),
            figure: Some("f1".into()),
        }
    }

    fn fig(id: &str) -> FigureRef {
        FigureRef {
            id: id.into(),
            caption: String::new(),
            label: String::new(),
        }
    }

    #[test]
    fn cleans_generated_cards() {
        let out = clean_cards(
            vec![
                card(CardKind::Basic, " Q1 ", " A1 "),
                card(CardKind::Basic, "q1", "dup"),
                card(CardKind::Basic, "no answer", ""),
                card(CardKind::Cloze, "no markup", ""),
                card(CardKind::Cloze, "The {{c1::heart}} pumps", ""),
                card(CardKind::Basic, "Q3", "A3"),
            ],
            2,
            &[fig("f2")],
        );
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].front, "Q1");
        assert_eq!(out[1].kind, CardKind::Cloze);
        // f1 wasn't in the request, so it's dropped.
        assert_eq!(out[0].figure, None);
    }

    #[test]
    fn reply_figures_keep_known_ids_on_their_own_lines() {
        let figs = [fig("f1"), fig("f2")];
        let (text, ids) = clean_reply_figures(
            "Look at this: [[fig:f2]] it shows mitosis.\n[[fig:f9]]\nAnd again [[fig:f2]]. Also [[fig:f1]]",
            &figs,
        );
        assert_eq!(ids, vec!["f2", "f1"]);
        assert_eq!(
            text,
            "Look at this: \n[[fig:f2]]\nit shows mitosis.\nAnd again . Also \n[[fig:f1]]"
        );
        let (t, ids) = clean_reply_figures("no pictures [[fig:", &figs);
        assert!(ids.is_empty());
        assert_eq!(t, "no pictures");
    }

    fn step(kind: &str) -> StepOut {
        StepOut {
            kind: kind.into(),
            title: "T".into(),
            body: "B".into(),
            front: "F".into(),
            back: "K".into(),
            question: "Q?".into(),
            options: vec!["a".into(), "".into(), "b".into(), "A".into(), "c".into()],
            answer: 2,
            explanation: "because".into(),
            figure: "f1".into(),
        }
    }

    #[test]
    fn plans_are_cleaned() {
        let figs = [fig("f1")];
        let quiz = clean_step(step("quiz"), &figs).unwrap();
        assert_eq!(
            quiz,
            PlannedStep::Quiz {
                question: "Q?".into(),
                options: vec!["a".into(), "b".into(), "c".into()],
                answer: 1,
                explanation: "because".into(),
                figure: Some("f1".into()),
            }
        );
        // An answer pointing at nothing makes the question useless.
        assert!(
            clean_step(
                StepOut {
                    answer: 9,
                    ..step("quiz")
                },
                &figs
            )
            .is_none()
        );
        assert!(
            clean_step(
                StepOut {
                    answer: -1,
                    ..step("quiz")
                },
                &figs
            )
            .is_none()
        );
        assert!(clean_step(step("video"), &figs).is_none());
        assert!(
            clean_step(
                StepOut {
                    back: " ".into(),
                    ..step("card")
                },
                &figs
            )
            .is_none()
        );
        let teach = clean_step(
            StepOut {
                figure: "f7".into(),
                ..step("teach")
            },
            &figs,
        )
        .unwrap();
        assert_eq!(teach.figure(), None);

        let out = PlanOut {
            title: "Cells".into(),
            summary: "s".into(),
            lessons: vec![
                LessonOut {
                    title: "One".into(),
                    objectives: vec!["x".into(), " ".into()],
                    steps: vec![step("teach"), step("card")],
                },
                LessonOut {
                    title: "Empty".into(),
                    objectives: vec![],
                    steps: vec![step("nope")],
                },
                LessonOut {
                    title: "Two".into(),
                    objectives: vec![],
                    steps: vec![step("quiz")],
                },
                LessonOut {
                    title: "Three".into(),
                    objectives: vec![],
                    steps: vec![step("quiz")],
                },
            ],
        };
        let plan = clean_plan(out, 2, &figs).unwrap();
        assert_eq!(plan.lessons.len(), 2);
        assert_eq!(plan.lessons[0].objectives, vec!["x"]);
        assert_eq!(plan.lessons[1].title, "Two");
        assert!(
            clean_plan(
                PlanOut {
                    title: "t".into(),
                    summary: String::new(),
                    lessons: vec![]
                },
                3,
                &figs
            )
            .is_none()
        );
    }
}
