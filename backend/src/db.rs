//! Postgres queries. Plain runtime queries (no compile-time database needed to build).

use sqlx::{PgPool, Row};
use study_ai_api::Usage;

use crate::plan::PlanRow;

pub type DbResult<T> = Result<T, sqlx::Error>;

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Account {
    pub id: String,
    pub identity_hash: Vec<u8>,
    #[sqlx(flatten)]
    pub plan: PlanRow,
    pub stripe_customer_enc: Option<Vec<u8>>,
    pub stripe_subscription_enc: Option<Vec<u8>>,
}

const ACCOUNT_COLS: &str = "id, identity_hash, plan_source, tier, status, period_start, \
     period_end, cancel_at_period_end, stripe_customer_enc, stripe_subscription_enc";

pub async fn migrate(pool: &PgPool) -> Result<(), sqlx::migrate::MigrateError> {
    sqlx::migrate!("./migrations").run(pool).await
}

pub async fn account_by_session(
    pool: &PgPool,
    token_hash: &[u8],
    now: i64,
) -> DbResult<Option<Account>> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {} FROM accounts a JOIN sessions s ON s.account_id = a.id \
         WHERE s.token_hash = $1 AND s.expires_at > $2",
        ACCOUNT_COLS
            .split(", ")
            .map(|c| format!("a.{c}"))
            .collect::<Vec<_>>()
            .join(", ")
    )))
    .bind(token_hash)
    .bind(now)
    .fetch_optional(pool)
    .await
}

pub async fn account_by_id(pool: &PgPool, id: &str) -> DbResult<Option<Account>> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {ACCOUNT_COLS} FROM accounts WHERE id = $1"
    )))
    .bind(id)
    .fetch_optional(pool)
    .await
}

pub async fn account_by_customer(pool: &PgPool, customer_hash: &[u8]) -> DbResult<Option<Account>> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {ACCOUNT_COLS} FROM accounts WHERE stripe_customer_hash = $1"
    )))
    .bind(customer_hash)
    .fetch_optional(pool)
    .await
}

/// The account for this sign-in identity, created on first sign-in.
pub async fn account_for_identity(pool: &PgPool, identity: &[u8], now: i64) -> DbResult<Account> {
    sqlx::query(
        "INSERT INTO accounts (id, identity_hash, created_at) VALUES ($1, $2, $3) \
         ON CONFLICT (identity_hash) DO NOTHING",
    )
    .bind(ulid::Ulid::new().to_string())
    .bind(identity)
    .bind(now)
    .execute(pool)
    .await?;
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {ACCOUNT_COLS} FROM accounts WHERE identity_hash = $1"
    )))
    .bind(identity)
    .fetch_one(pool)
    .await
}

pub async fn create_session(
    pool: &PgPool,
    account_id: &str,
    token_hash: &[u8],
    expires_at: i64,
) -> DbResult<()> {
    sqlx::query("INSERT INTO sessions (token_hash, account_id, expires_at) VALUES ($1, $2, $3)")
        .bind(token_hash)
        .bind(account_id)
        .bind(expires_at)
        .execute(pool)
        .await
        .map(|_| ())
}

pub async fn delete_session(pool: &PgPool, token_hash: &[u8]) -> DbResult<()> {
    sqlx::query("DELETE FROM sessions WHERE token_hash = $1")
        .bind(token_hash)
        .execute(pool)
        .await
        .map(|_| ())
}

/// Deletes the account, its sessions and usage (by cascade). The trial claim stays.
pub async fn delete_account(pool: &PgPool, id: &str) -> DbResult<()> {
    sqlx::query("DELETE FROM accounts WHERE id = $1")
        .bind(id)
        .execute(pool)
        .await
        .map(|_| ())
}

pub const MAX_CODES_PER_HOUR: i32 = 5;
pub const MAX_CODE_ATTEMPTS: i32 = 5;
pub const CODE_TTL: i64 = 15 * 60;

/// Store a new code for this identity. False when too many were sent this hour.
pub async fn put_code(
    pool: &PgPool,
    identity: &[u8],
    code_hash: &[u8],
    now: i64,
) -> DbResult<bool> {
    let row = sqlx::query(
        "INSERT INTO sign_in_codes (identity_hash, code_hash, expires_at, attempts, sent_count, window_start) \
         VALUES ($1, $2, $3, 0, 1, $4) \
         ON CONFLICT (identity_hash) DO UPDATE SET \
           code_hash = EXCLUDED.code_hash, expires_at = EXCLUDED.expires_at, attempts = 0, \
           sent_count = CASE WHEN sign_in_codes.window_start > $4 - 3600 \
                             THEN sign_in_codes.sent_count + 1 ELSE 1 END, \
           window_start = CASE WHEN sign_in_codes.window_start > $4 - 3600 \
                               THEN sign_in_codes.window_start ELSE $4 END \
         WHERE sign_in_codes.window_start <= $4 - 3600 OR sign_in_codes.sent_count < $5 \
         RETURNING sent_count",
    )
    .bind(identity)
    .bind(code_hash)
    .bind(now + CODE_TTL)
    .bind(now)
    .bind(MAX_CODES_PER_HOUR)
    .fetch_optional(pool)
    .await?;
    Ok(row.is_some())
}

/// Check a code. A right code is used up; a wrong one counts toward the attempt limit.
pub async fn take_code(
    pool: &PgPool,
    identity: &[u8],
    code_hash: &[u8],
    now: i64,
) -> DbResult<bool> {
    let row = sqlx::query(
        "SELECT code_hash, expires_at, attempts FROM sign_in_codes WHERE identity_hash = $1",
    )
    .bind(identity)
    .fetch_optional(pool)
    .await?;
    let Some(row) = row else { return Ok(false) };
    let stored: Vec<u8> = row.get(0);
    let expires: i64 = row.get(1);
    let attempts: i32 = row.get(2);
    if expires <= now || attempts >= MAX_CODE_ATTEMPTS {
        return Ok(false);
    }
    if crate::crypto::constant_time_eq(&stored, code_hash) {
        sqlx::query("DELETE FROM sign_in_codes WHERE identity_hash = $1")
            .bind(identity)
            .execute(pool)
            .await?;
        Ok(true)
    } else {
        sqlx::query("UPDATE sign_in_codes SET attempts = attempts + 1 WHERE identity_hash = $1")
            .bind(identity)
            .execute(pool)
            .await?;
        Ok(false)
    }
}

pub async fn trial_claimed(pool: &PgPool, identity: &[u8]) -> DbResult<bool> {
    Ok(
        sqlx::query("SELECT 1 FROM trial_claims WHERE identity_hash = $1")
            .bind(identity)
            .fetch_optional(pool)
            .await?
            .is_some(),
    )
}

/// Claim the one trial for this identity. False if it was already used.
pub async fn claim_trial(pool: &PgPool, identity: &[u8], now: i64) -> DbResult<bool> {
    let r = sqlx::query(
        "INSERT INTO trial_claims (identity_hash, claimed_at) VALUES ($1, $2) ON CONFLICT DO NOTHING",
    )
    .bind(identity)
    .bind(now)
    .execute(pool)
    .await?;
    Ok(r.rows_affected() == 1)
}

pub async fn set_plan(pool: &PgPool, account_id: &str, plan: &PlanRow) -> DbResult<()> {
    sqlx::query(
        "UPDATE accounts SET plan_source = $2, tier = $3, status = $4, period_start = $5, \
         period_end = $6, cancel_at_period_end = $7 WHERE id = $1",
    )
    .bind(account_id)
    .bind(&plan.plan_source)
    .bind(&plan.tier)
    .bind(&plan.status)
    .bind(plan.period_start)
    .bind(plan.period_end)
    .bind(plan.cancel_at_period_end)
    .execute(pool)
    .await
    .map(|_| ())
}

pub async fn set_cancel_flag(pool: &PgPool, account_id: &str, cancel: bool) -> DbResult<()> {
    sqlx::query("UPDATE accounts SET cancel_at_period_end = $2 WHERE id = $1")
        .bind(account_id)
        .bind(cancel)
        .execute(pool)
        .await
        .map(|_| ())
}

pub async fn set_stripe_ids(
    pool: &PgPool,
    account_id: &str,
    customer_hash: &[u8],
    customer_enc: &[u8],
    subscription_enc: Option<&[u8]>,
) -> DbResult<()> {
    sqlx::query(
        "UPDATE accounts SET stripe_customer_hash = $2, stripe_customer_enc = $3, \
         stripe_subscription_enc = COALESCE($4, stripe_subscription_enc) WHERE id = $1",
    )
    .bind(account_id)
    .bind(customer_hash)
    .bind(customer_enc)
    .bind(subscription_enc)
    .execute(pool)
    .await
    .map(|_| ())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Meter {
    Chat,
    Cards,
    Lessons,
}

impl Meter {
    fn column(self) -> &'static str {
        match self {
            Meter::Chat => "chat",
            Meter::Cards => "cards",
            Meter::Lessons => "lessons",
        }
    }
}

pub async fn usage(pool: &PgPool, account_id: &str, period_start: i64) -> DbResult<Usage> {
    let row = sqlx::query(
        "SELECT chat, cards, lessons FROM usage WHERE account_id = $1 AND period_start = $2",
    )
    .bind(account_id)
    .bind(period_start)
    .fetch_optional(pool)
    .await?;
    Ok(row
        .map(|r| Usage {
            chat: r.get::<i32, _>(0).max(0) as u32,
            cards: r.get::<i32, _>(1).max(0) as u32,
            lessons: r.get::<i32, _>(2).max(0) as u32,
        })
        .unwrap_or_default())
}

/// Reserve up to `want` units under `limit`, atomically. Returns how many were granted:
/// fewer than asked near the limit, 0 at it.
pub async fn reserve(
    pool: &PgPool,
    account_id: &str,
    period_start: i64,
    meter: Meter,
    want: u32,
    limit: u32,
) -> DbResult<u32> {
    let col = meter.column();
    let mut tx = pool.begin().await?;
    sqlx::query(
        "INSERT INTO usage (account_id, period_start) VALUES ($1, $2) ON CONFLICT DO NOTHING",
    )
    .bind(account_id)
    .bind(period_start)
    .execute(&mut *tx)
    .await?;
    let used: i32 = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT {col} FROM usage WHERE account_id = $1 AND period_start = $2 FOR UPDATE"
    )))
    .bind(account_id)
    .bind(period_start)
    .fetch_one(&mut *tx)
    .await?;
    let granted = (limit as i64 - used as i64).clamp(0, want as i64) as i32;
    if granted > 0 {
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "UPDATE usage SET {col} = {col} + $3 WHERE account_id = $1 AND period_start = $2"
        )))
        .bind(account_id)
        .bind(period_start)
        .bind(granted)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(granted as u32)
}

/// Give back units reserved but not used (a failed call, or fewer cards than asked).
pub async fn refund(
    pool: &PgPool,
    account_id: &str,
    period_start: i64,
    meter: Meter,
    n: u32,
) -> DbResult<()> {
    if n == 0 {
        return Ok(());
    }
    let col = meter.column();
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "UPDATE usage SET {col} = GREATEST({col} - $3, 0) WHERE account_id = $1 AND period_start = $2"
    )))
    .bind(account_id)
    .bind(period_start)
    .bind(n as i32)
    .execute(pool)
    .await
    .map(|_| ())
}

pub async fn add_spend(
    pool: &PgPool,
    month: &str,
    model: &str,
    input: u64,
    output: u64,
) -> DbResult<()> {
    sqlx::query(
        "INSERT INTO spend (month, model, input_tokens, output_tokens, requests) VALUES ($1, $2, $3, $4, 1) \
         ON CONFLICT (month, model) DO UPDATE SET input_tokens = spend.input_tokens + EXCLUDED.input_tokens, \
         output_tokens = spend.output_tokens + EXCLUDED.output_tokens, requests = spend.requests + 1",
    )
    .bind(month)
    .bind(model)
    .bind(input as i64)
    .bind(output as i64)
    .execute(pool)
    .await
    .map(|_| ())
}

/// `(model, input tokens, output tokens, requests)` for a month.
pub async fn month_spend(pool: &PgPool, month: &str) -> DbResult<Vec<(String, i64, i64, i64)>> {
    let rows = sqlx::query(
        "SELECT model, input_tokens, output_tokens, requests FROM spend WHERE month = $1",
    )
    .bind(month)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| (r.get(0), r.get(1), r.get(2), r.get(3)))
        .collect())
}

/// Record a Stripe event id. True if it was already handled.
pub async fn event_seen(pool: &PgPool, id: &str, now: i64) -> DbResult<bool> {
    let r = sqlx::query(
        "INSERT INTO stripe_events (id, received_at) VALUES ($1, $2) ON CONFLICT DO NOTHING",
    )
    .bind(id)
    .bind(now)
    .execute(pool)
    .await?;
    Ok(r.rows_affected() == 0)
}

pub async fn forget_event(pool: &PgPool, id: &str) -> DbResult<()> {
    sqlx::query("DELETE FROM stripe_events WHERE id = $1")
        .bind(id)
        .execute(pool)
        .await
        .map(|_| ())
}

/// Active plans per (source, tier): the only view of customers the operator gets.
pub async fn plan_counts(pool: &PgPool, now: i64) -> DbResult<Vec<(String, String, i64)>> {
    let rows = sqlx::query(
        "SELECT plan_source, tier, COUNT(*) FROM accounts \
         WHERE plan_source IS NOT NULL AND tier IS NOT NULL \
           AND (status IN ('active', 'trialing', 'past_due')) \
           AND (period_end IS NULL OR period_end > $1) \
         GROUP BY plan_source, tier ORDER BY plan_source, tier",
    )
    .bind(now)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| (r.get(0), r.get(1), r.get(2)))
        .collect())
}

/// Delete what has outlived its purpose. Runs hourly.
pub async fn cleanup(pool: &PgPool, now: i64) -> DbResult<()> {
    let day = 86_400;
    sqlx::query("DELETE FROM sessions WHERE expires_at <= $1")
        .bind(now)
        .execute(pool)
        .await?;
    sqlx::query("DELETE FROM sign_in_codes WHERE expires_at <= $1 AND window_start <= $1 - 3600")
        .bind(now)
        .execute(pool)
        .await?;
    sqlx::query("DELETE FROM usage WHERE period_start < $1")
        .bind(now - 396 * day)
        .execute(pool)
        .await?;
    sqlx::query("DELETE FROM trial_claims WHERE claimed_at < $1")
        .bind(now - 365 * day)
        .execute(pool)
        .await?;
    sqlx::query("DELETE FROM stripe_events WHERE received_at < $1")
        .bind(now - 30 * day)
        .execute(pool)
        .await?;
    Ok(())
}
