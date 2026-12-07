//! End-to-end tests of the HTTP API against a real Postgres, with OpenAI, email and Stripe
//! replaced by fakes. Set `TEST_DATABASE_URL` (CI does); without it these tests skip.
//! Each test runs in its own schema, so tests run in parallel.

use std::str::FromStr;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use study_backend::billing::{Billing, BillingError};
use study_backend::config::Config;
use study_backend::crypto::stripe_signature;
use study_backend::llm::{Llm, LlmError, LlmRequest, LlmResponse};
use study_backend::mailer::{MailError, Mailer};
use study_backend::{AppState, app, db, now};
use tower::ServiceExt;

#[derive(Default)]
struct FakeLlm {
    calls: Mutex<Vec<LlmRequest>>,
}

#[async_trait]
impl Llm for FakeLlm {
    async fn complete(&self, req: LlmRequest) -> Result<LlmResponse, LlmError> {
        let text = match req.schema.as_ref().map(|s| s.0) {
            Some("cards") => json!({"cards": [
                {"kind": "basic", "front": "Powerhouse of the cell?", "back": "Mitochondria", "source_quote": "the mitochondria is"},
                {"kind": "cloze", "front": "ATP is made in the {{c1::mitochondria}}", "back": "", "source_quote": ""},
                {"kind": "basic", "front": "empty back", "back": "", "source_quote": ""}
            ]})
            .to_string(),
            Some("options") => json!({"options": ["Ribosome", "mitochondria", "Nucleus"]}).to_string(),
            Some("grade") => json!({"verdict": "partly_correct", "feedback": "Close."}).to_string(),
            Some("lessons") => {
                let step = |kind: &str, figure: &str| json!({
                    "kind": kind, "title": "Phases", "body": "- Prophase\n- Metaphase",
                    "front": "First phase of mitosis?", "back": "Prophase",
                    "question": "Which phase comes first?", "options": ["Metaphase", "Prophase", "Anaphase"],
                    "answer": 1, "explanation": "Prophase starts mitosis.", "figure": figure
                });
                json!({"title": "Mitosis", "summary": "How cells divide.", "lessons": [
                    {"title": "The phases", "objectives": ["Name the phases"],
                     "steps": [step("teach", "f1"), step("card", "f9"), step("quiz", "")]}
                ]})
                .to_string()
            }
            _ if req.system.contains("study material") => {
                "Mitosis has four phases (Page 2).\n[[fig:f1]]\nSee also [[fig:nope]].".to_string()
            }
            _ => "Because it makes ATP.".to_string(),
        };
        self.calls.lock().unwrap().push(req);
        Ok(LlmResponse {
            text,
            input_tokens: 1_000,
            output_tokens: 500,
        })
    }

    async fn flagged(&self, text: &str) -> Result<bool, LlmError> {
        Ok(text.contains("FLAGME"))
    }
}

#[derive(Default)]
struct FakeMailer {
    sent: Mutex<Vec<(String, String)>>,
}

#[async_trait]
impl Mailer for FakeMailer {
    async fn send_code(&self, to: &str, code: &str) -> Result<(), MailError> {
        self.sent.lock().unwrap().push((to.into(), code.into()));
        Ok(())
    }
}

#[derive(Default)]
struct FakeBilling {
    calls: Mutex<Vec<String>>,
}

#[async_trait]
impl Billing for FakeBilling {
    async fn checkout_url(
        &self,
        account_id: &str,
        price_id: &str,
        customer: Option<&str>,
    ) -> Result<String, BillingError> {
        self.calls.lock().unwrap().push(format!(
            "checkout {account_id} {price_id} {}",
            customer.unwrap_or("-")
        ));
        Ok("https://checkout.example/session".into())
    }
    async fn portal_url(&self, customer: &str) -> Result<String, BillingError> {
        self.calls
            .lock()
            .unwrap()
            .push(format!("portal {customer}"));
        Ok("https://portal.example".into())
    }
    async fn set_cancel_at_period_end(&self, sub: &str, cancel: bool) -> Result<(), BillingError> {
        self.calls
            .lock()
            .unwrap()
            .push(format!("cancel {sub} {cancel}"));
        Ok(())
    }
    async fn cancel_now(&self, sub: &str) -> Result<(), BillingError> {
        self.calls.lock().unwrap().push(format!("cancel_now {sub}"));
        Ok(())
    }
}

const WHSEC: &str = "whsec_test";

struct Harness {
    router: axum::Router,
    pool: sqlx::PgPool,
    llm: Arc<FakeLlm>,
    mailer: Arc<FakeMailer>,
    billing: Arc<FakeBilling>,
}

async fn harness(cap: &str) -> Option<Harness> {
    harness_with(cap, false).await
}

async fn harness_with(cap: &str, dev_free_ai: bool) -> Option<Harness> {
    let Ok(url) = std::env::var("TEST_DATABASE_URL") else {
        eprintln!("TEST_DATABASE_URL not set; skipping backend API test");
        return None;
    };
    let schema = format!("t{}", ulid::Ulid::new().to_string().to_lowercase());
    let admin = PgPoolOptions::new()
        .max_connections(1)
        .connect(&url)
        .await
        .unwrap();
    sqlx::query(sqlx::AssertSqlSafe(format!("CREATE SCHEMA {schema}")))
        .execute(&admin)
        .await
        .unwrap();
    let opts = PgConnectOptions::from_str(&url)
        .unwrap()
        .options([("search_path", schema.as_str())]);
    let pool = PgPoolOptions::new()
        .max_connections(5)
        .connect_with(opts)
        .await
        .unwrap();
    db::migrate(&pool).await.unwrap();

    let cap = cap.to_string();
    let cfg = Config::from_lookup(move |k| {
        Some(
            match k {
                "DATABASE_URL" => "unused",
                "IDENTITY_KEY" => {
                    "0101010101010101010101010101010101010101010101010101010101010101"
                }
                "DATA_KEY" => "0202020202020202020202020202020202020202020202020202020202020202",
                "STRIPE_WEBHOOK_SECRET" => WHSEC,
                "STRIPE_PRICE_BASIC_MONTH" => "price_basic_m",
                "STRIPE_PRICE_BASIC_YEAR" => "price_basic_y",
                "STRIPE_PRICE_PLUS_MONTH" => "price_plus_m",
                "STRIPE_PRICE_PLUS_YEAR" => "price_plus_y",
                "STRIPE_PRICE_PRO_MONTH" => "price_pro_m",
                "STRIPE_PRICE_PRO_YEAR" => "price_pro_y",
                "OPENAI_MONTHLY_CAP_USD" => cap.as_str(),
                "ADMIN_TOKEN" => "admintoken",
                "DEV_MODE" => "1",
                "AI_PROVIDER" => "openai",
                "DEV_FREE_AI" if dev_free_ai => "1",
                _ => return None,
            }
            .to_string(),
        )
    })
    .unwrap();
    let llm = Arc::new(FakeLlm::default());
    let mailer = Arc::new(FakeMailer::default());
    let billing = Arc::new(FakeBilling::default());
    let router = app(AppState::new(
        pool.clone(),
        cfg,
        llm.clone(),
        mailer.clone(),
        billing.clone(),
    ));
    Some(Harness {
        router,
        pool,
        llm,
        mailer,
        billing,
    })
}

impl Harness {
    async fn req(
        &self,
        method: &str,
        path: &str,
        token: Option<&str>,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let mut b = Request::builder().method(method).uri(path);
        if let Some(t) = token {
            b = b.header("authorization", format!("Bearer {t}"));
        }
        let body = match body {
            Some(v) => {
                b = b.header("content-type", "application/json");
                Body::from(v.to_string())
            }
            None => Body::empty(),
        };
        let res = self
            .router
            .clone()
            .oneshot(b.body(body).unwrap())
            .await
            .unwrap();
        let status = res.status();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        let v = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        (status, v)
    }

    async fn sign_in(&self, email: &str) -> String {
        let (s, _) = self
            .req(
                "POST",
                "/v1/auth/email/start",
                None,
                Some(json!({"email": email})),
            )
            .await;
        assert_eq!(s, StatusCode::NO_CONTENT);
        let code = self.mailer.sent.lock().unwrap().last().unwrap().1.clone();
        let (s, v) = self
            .req(
                "POST",
                "/v1/auth/email/verify",
                None,
                Some(json!({"email": email, "code": code})),
            )
            .await;
        assert_eq!(s, StatusCode::OK, "{v}");
        v["token"].as_str().unwrap().to_string()
    }

    async fn webhook(&self, event: Value) -> StatusCode {
        let body = event.to_string();
        let sig = stripe_signature(WHSEC, body.as_bytes(), now());
        let res = self
            .router
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/v1/webhooks/stripe")
                    .header("stripe-signature", sig)
                    .body(Body::from(body))
                    .unwrap(),
            )
            .await
            .unwrap();
        res.status()
    }

    async fn account_id(&self, token: &str) -> String {
        let hash = study_backend::crypto::sha256(token.as_bytes());
        db::account_by_session(&self.pool, &hash, now())
            .await
            .unwrap()
            .unwrap()
            .id
    }
}

fn cards_body() -> Value {
    json!({"text": "The mitochondria is the powerhouse of the cell.", "subject": "science", "max_cards": 10})
}

#[tokio::test]
async fn dev_free_ai_needs_no_plan() {
    let Some(h) = harness_with("1000", true).await else {
        return;
    };
    let token = h.sign_in("dev@example.com").await;
    let (s, me) = h.req("GET", "/v1/me", Some(&token), None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(me["plan"]["source"], "dev");
    assert_eq!(me["plan"]["tier"], "pro");
    assert_eq!(me["trial_available"], false);
    let (s, v) = h
        .req("POST", "/v1/ai/cards", Some(&token), Some(cards_body()))
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["usage"]["cards"], 2);
    // Nothing to cancel: there is no subscription.
    let (s, _) = h
        .req("POST", "/v1/billing/cancel", Some(&token), None)
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

fn material() -> Value {
    json!({
        "title": "Bio 101.pdf",
        "excerpts": [{"label": "Page 2", "text": "Mitosis has four phases: prophase, metaphase, anaphase, telophase."}],
        "figures": [{"id": "f1", "caption": "Figure 1. Mitosis", "label": "Page 2"}],
        "subject": "science"
    })
}

#[tokio::test]
async fn tutoring_and_lessons_from_material() {
    let Some(h) = harness_with("1000", true).await else {
        return;
    };
    let token = h.sign_in("study@example.com").await;

    let mut chat = material();
    chat["messages"] = json!([{"role": "user", "text": "Teach me mitosis"}]);
    let (s, v) = h
        .req("POST", "/v1/ai/study", Some(&token), Some(chat.clone()))
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["figures"], json!(["f1"]));
    assert!(v["text"].as_str().unwrap().contains("[[fig:f1]]"));
    assert!(!v["text"].as_str().unwrap().contains("nope"));
    assert_eq!(v["usage"]["chat"], 1);
    {
        let calls = h.llm.calls.lock().unwrap();
        let sys = &calls.last().unwrap().system;
        assert!(sys.contains("Mitosis has four phases") && sys.contains("f1 (Page 2)"));
    }

    chat["messages"] = json!([{"role": "user", "text": "FLAGME"}]);
    let (s, _) = h
        .req("POST", "/v1/ai/study", Some(&token), Some(chat.clone()))
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);

    let mut empty = chat.clone();
    empty["excerpts"] = json!([]);
    empty["messages"] = json!([{"role": "user", "text": "hi"}]);
    let (s, _) = h
        .req("POST", "/v1/ai/study", Some(&token), Some(empty))
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);

    let mut long = chat.clone();
    long["excerpts"] = json!([{"label": "Page 1", "text": "x".repeat(12_001)}]);
    long["messages"] = json!([{"role": "user", "text": "hi"}]);
    let (s, _) = h
        .req("POST", "/v1/ai/study", Some(&token), Some(long))
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);

    let mut bad_fig = chat.clone();
    bad_fig["figures"] = json!([{"id": "f]]1", "caption": "", "label": ""}]);
    bad_fig["messages"] = json!([{"role": "user", "text": "hi"}]);
    let (s, _) = h
        .req("POST", "/v1/ai/study", Some(&token), Some(bad_fig))
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);

    let mut plan = material();
    plan["lessons"] = json!(3);
    plan["focus"] = json!("exam on chapter 3");
    let (s, v) = h
        .req("POST", "/v1/ai/lessons", Some(&token), Some(plan))
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let steps = &v["plan"]["lessons"][0]["steps"];
    assert_eq!(steps.as_array().unwrap().len(), 3);
    assert_eq!(steps[0]["kind"], "teach");
    assert_eq!(steps[0]["figure"], "f1");
    assert_eq!(
        steps[1]["figure"],
        Value::Null,
        "an unknown picture id is dropped"
    );
    assert_eq!(steps[2]["answer"], 1);
    assert_eq!(v["usage"]["lessons"], 1);
}

#[tokio::test]
async fn sign_in_trial_and_ai() {
    let Some(h) = harness("1000").await else {
        return;
    };

    // Wrong code, then the right one.
    h.req(
        "POST",
        "/v1/auth/email/start",
        None,
        Some(json!({"email": "Ari@Example.com"})),
    )
    .await;
    let (s, v) = h
        .req(
            "POST",
            "/v1/auth/email/verify",
            None,
            Some(json!({"email": "ari@example.com", "code": "000000x"})),
        )
        .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED, "{v}");
    let token = h.sign_in("ari@example.com").await;

    // The email address itself is stored nowhere.
    let leaked: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM accounts WHERE encode(identity_hash, 'escape') LIKE '%example%'",
    )
    .fetch_one(&h.pool)
    .await
    .unwrap();
    assert_eq!(leaked, 0);

    let (s, me) = h.req("GET", "/v1/me", Some(&token), None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(me["plan"], Value::Null);
    assert_eq!(me["trial_available"], true);

    // No plan, no AI.
    let (s, v) = h
        .req("POST", "/v1/ai/cards", Some(&token), Some(cards_body()))
        .await;
    assert_eq!(s, StatusCode::PAYMENT_REQUIRED);
    assert_eq!(v["code"], "no_plan");

    let (s, me) = h.req("POST", "/v1/trial", Some(&token), None).await;
    assert_eq!(s, StatusCode::OK, "{me}");
    assert_eq!(me["plan"]["tier"], "plus");
    assert_eq!(me["plan"]["source"], "trial");
    assert_eq!(me["limits"]["chat"], 100);
    let (s, v) = h.req("POST", "/v1/trial", Some(&token), None).await;
    assert_eq!(s, StatusCode::CONFLICT, "{v}");

    // Cards: two of the three fake cards are valid, so two are counted.
    let (s, v) = h
        .req("POST", "/v1/ai/cards", Some(&token), Some(cards_body()))
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["cards"].as_array().unwrap().len(), 2);
    assert_eq!(v["usage"]["cards"], 2);
    {
        let calls = h.llm.calls.lock().unwrap();
        let last = calls.last().unwrap();
        assert!(last.system.contains("premed science"));
        assert!(last.messages[0].1.contains("powerhouse"));
    }

    let (s, v) = h
        .req(
            "POST",
            "/v1/ai/explain",
            Some(&token),
            Some(json!({"front": "Q", "back": "A", "answer": "B"})),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["usage"]["chat"], 1);

    let (s, v) = h
        .req(
            "POST",
            "/v1/ai/distractors",
            Some(&token),
            Some(json!({"front": "Powerhouse?", "back": "Mitochondria", "count": 3})),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(
        v["options"],
        json!(["Ribosome", "Nucleus"]),
        "the right answer is removed"
    );

    let (s, v) = h
        .req(
            "POST",
            "/v1/ai/grade",
            Some(&token),
            Some(json!({"prompt": "Q", "expected": "A", "answer": "a-ish"})),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["verdict"], "partly_correct");

    let tutor = |text: &str| json!({"front": "Q", "back": "A", "messages": [{"role": "user", "text": text}]});
    let (s, v) = h
        .req("POST", "/v1/ai/tutor", Some(&token), Some(tutor("why?")))
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let (s, v) = h
        .req("POST", "/v1/ai/tutor", Some(&token), Some(tutor("FLAGME")))
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(v["code"], "flagged");
    let (_, me) = h.req("GET", "/v1/me", Some(&token), None).await;
    assert_eq!(me["usage"]["chat"], 4, "a flagged message isn't counted");

    // Use up the trial's chat allowance.
    let id = h.account_id(&token).await;
    sqlx::query("UPDATE usage SET chat = 100 WHERE account_id = $1")
        .bind(&id)
        .execute(&h.pool)
        .await
        .unwrap();
    let (s, v) = h
        .req("POST", "/v1/ai/tutor", Some(&token), Some(tutor("again")))
        .await;
    assert_eq!(s, StatusCode::PAYMENT_REQUIRED);
    assert_eq!(v["code"], "limit_reached");
    assert!(v["message"].as_str().unwrap().contains("bigger plan"));

    // Ending the trial early ends it now.
    let (s, me) = h
        .req("POST", "/v1/billing/cancel", Some(&token), None)
        .await;
    assert_eq!(s, StatusCode::OK, "{me}");
    assert_eq!(me["plan"], Value::Null);
    assert_eq!(me["trial_available"], false);

    // Spend was recorded in aggregate, and the admin view shows only totals.
    let (s, v) = h
        .req("GET", "/v1/admin/stats", Some("admintoken"), None)
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert!(v["openai_spend_usd"].as_f64().unwrap() > 0.0);
    let (s, _) = h.req("GET", "/v1/admin/stats", Some(&token), None).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);

    // Sign out ends the session.
    let (s, _) = h.req("POST", "/v1/auth/sign-out", Some(&token), None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (s, _) = h.req("GET", "/v1/me", Some(&token), None).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn stripe_subscription_lifecycle() {
    let Some(h) = harness("1000").await else {
        return;
    };
    let token = h.sign_in("pro@example.com").await;
    let id = h.account_id(&token).await;

    let (s, v) = h
        .req(
            "POST",
            "/v1/billing/checkout",
            Some(&token),
            Some(json!({"tier": "pro", "interval": "year"})),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(
        h.billing.calls.lock().unwrap()[0],
        format!("checkout {id} price_pro_y -")
    );

    // A bad signature is refused.
    let res = h
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/webhooks/stripe")
                .header("stripe-signature", "t=1,v1=00")
                .body(Body::from("{}"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);

    let t = now();
    assert_eq!(
        h.webhook(json!({"id": "evt_1", "type": "checkout.session.completed",
            "data": {"object": {"client_reference_id": id, "customer": "cus_9", "subscription": "sub_9"}}}))
            .await,
        StatusCode::OK
    );
    let sub = |status: &str, cancel: bool| {
        json!({"id": "sub_9", "customer": "cus_9", "status": status, "cancel_at_period_end": cancel,
            "metadata": {"account_id": id},
            "items": {"data": [{"price": {"id": "price_pro_y"},
                "current_period_start": t - 100, "current_period_end": t + 365 * 86_400}]}})
    };
    assert_eq!(
        h.webhook(json!({"id": "evt_2", "type": "customer.subscription.created", "data": {"object": sub("active", false)}}))
            .await,
        StatusCode::OK
    );
    let (_, me) = h.req("GET", "/v1/me", Some(&token), None).await;
    assert_eq!(me["plan"]["tier"], "pro");
    assert_eq!(me["plan"]["source"], "stripe");
    assert_eq!(me["limits"]["chat"], 1000);
    // Yearly plans still reset monthly.
    assert!(me["resets_at"].as_i64().unwrap() < t + 32 * 86_400);

    // Stripe ids are stored encrypted, not in the clear.
    let plain: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM accounts WHERE position('cus_9'::bytea in stripe_customer_enc) > 0",
    )
    .fetch_one(&h.pool)
    .await
    .unwrap();
    assert_eq!(plain, 0);

    // A second checkout is refused while subscribed; the portal works.
    let (s, _) = h
        .req(
            "POST",
            "/v1/billing/checkout",
            Some(&token),
            Some(json!({"tier": "basic", "interval": "month"})),
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT);
    let (s, v) = h
        .req("POST", "/v1/billing/portal", Some(&token), None)
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");

    // One-click cancel, then undo.
    let (s, me) = h
        .req("POST", "/v1/billing/cancel", Some(&token), None)
        .await;
    assert_eq!(s, StatusCode::OK, "{me}");
    assert_eq!(me["plan"]["cancel_at_period_end"], true);
    assert_eq!(
        me["plan"]["tier"], "pro",
        "AI lasts to the end of the period"
    );
    let (_, me) = h
        .req("POST", "/v1/billing/resume", Some(&token), None)
        .await;
    assert_eq!(me["plan"]["cancel_at_period_end"], false);
    assert!(
        h.billing
            .calls
            .lock()
            .unwrap()
            .contains(&"cancel sub_9 true".to_string())
    );

    // A retried event is applied once; deletion ends AI.
    assert_eq!(
        h.webhook(json!({"id": "evt_2", "type": "customer.subscription.deleted", "data": {"object": sub("canceled", false)}}))
            .await,
        StatusCode::OK
    );
    let (_, me) = h.req("GET", "/v1/me", Some(&token), None).await;
    assert_eq!(me["plan"]["tier"], "pro", "duplicate event id ignored");
    h.webhook(json!({"id": "evt_3", "type": "customer.subscription.deleted", "data": {"object": sub("canceled", false)}}))
        .await;
    let (_, me) = h.req("GET", "/v1/me", Some(&token), None).await;
    assert_eq!(me["plan"], Value::Null);
}

#[tokio::test]
async fn deleting_the_account() {
    let Some(h) = harness("1000").await else {
        return;
    };
    let token = h.sign_in("gone@example.com").await;
    let id = h.account_id(&token).await;
    h.req("POST", "/v1/trial", Some(&token), None).await;
    h.req("POST", "/v1/ai/cards", Some(&token), Some(cards_body()))
        .await;

    let (s, _) = h.req("DELETE", "/v1/account", Some(&token), None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    for table in ["accounts", "sessions", "usage"] {
        let n: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT COUNT(*) FROM {table} WHERE {} = $1",
            if table == "accounts" {
                "id"
            } else {
                "account_id"
            }
        )))
        .bind(&id)
        .fetch_one(&h.pool)
        .await
        .unwrap();
        assert_eq!(n, 0, "{table}");
    }
    // Signing up again with the same email doesn't give a second trial.
    let token = h.sign_in("gone@example.com").await;
    let (_, me) = h.req("GET", "/v1/me", Some(&token), None).await;
    assert_eq!(me["trial_available"], false);
}

#[tokio::test]
async fn spending_cap_pauses_ai() {
    let Some(h) = harness("0.0001").await else {
        return;
    };
    let token = h.sign_in("cap@example.com").await;
    h.req("POST", "/v1/trial", Some(&token), None).await;
    // The first call goes through and costs more than the tiny cap.
    let (s, _) = h
        .req("POST", "/v1/ai/cards", Some(&token), Some(cards_body()))
        .await;
    assert_eq!(s, StatusCode::OK);
    let (s, v) = h
        .req("POST", "/v1/ai/cards", Some(&token), Some(cards_body()))
        .await;
    assert_eq!(s, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(v["code"], "unavailable");
}

#[tokio::test]
async fn sign_in_codes_are_limited() {
    let Some(h) = harness("1000").await else {
        return;
    };
    let start = || {
        h.req(
            "POST",
            "/v1/auth/email/start",
            None,
            Some(json!({"email": "x@example.com"})),
        )
    };
    for _ in 0..db::MAX_CODES_PER_HOUR {
        assert_eq!(start().await.0, StatusCode::NO_CONTENT);
    }
    assert_eq!(start().await.0, StatusCode::TOO_MANY_REQUESTS);
    let (s, _) = h
        .req(
            "POST",
            "/v1/auth/email/start",
            None,
            Some(json!({"email": "not an email"})),
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);

    // Five wrong guesses lock the code, even the right one after that.
    let token_test = h.sign_in("y@example.com").await;
    assert!(!token_test.is_empty());
    h.req(
        "POST",
        "/v1/auth/email/start",
        None,
        Some(json!({"email": "y@example.com"})),
    )
    .await;
    let code = h.mailer.sent.lock().unwrap().last().unwrap().1.clone();
    for _ in 0..db::MAX_CODE_ATTEMPTS {
        h.req(
            "POST",
            "/v1/auth/email/verify",
            None,
            Some(json!({"email": "y@example.com", "code": "999999"})),
        )
        .await;
    }
    let (s, _) = h
        .req(
            "POST",
            "/v1/auth/email/verify",
            None,
            Some(json!({"email": "y@example.com", "code": code})),
        )
        .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
}
