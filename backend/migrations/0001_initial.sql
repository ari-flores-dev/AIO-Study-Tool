-- The backend keeps only what it needs to sell AI and enforce limits. No names, no email
-- addresses, no study material, no IP addresses. Identifiers are keyed hashes or encrypted.
-- Times are seconds since 1970.

CREATE TABLE accounts (
    id TEXT PRIMARY KEY,                       -- random ULID, tied to nothing else
    identity_hash BYTEA NOT NULL UNIQUE,       -- HMAC of the normalised sign-in email
    created_at BIGINT NOT NULL,
    plan_source TEXT,                          -- trial | stripe | apple | google
    tier TEXT,                                 -- basic | plus | pro
    status TEXT,                               -- the provider's status (active, past_due, canceled, ...)
    period_start BIGINT,                       -- anchors the monthly usage reset
    period_end BIGINT,
    cancel_at_period_end BOOLEAN NOT NULL DEFAULT FALSE,
    stripe_customer_hash BYTEA UNIQUE,         -- lookup key for webhooks
    stripe_customer_enc BYTEA,                 -- AES-GCM, needed to open the billing portal
    stripe_subscription_enc BYTEA              -- AES-GCM, needed to cancel
);

CREATE TABLE sessions (
    token_hash BYTEA PRIMARY KEY,              -- SHA-256 of the bearer token the app holds
    account_id TEXT NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    expires_at BIGINT NOT NULL
);
CREATE INDEX sessions_account ON sessions (account_id);

CREATE TABLE sign_in_codes (
    identity_hash BYTEA PRIMARY KEY,
    code_hash BYTEA NOT NULL,
    expires_at BIGINT NOT NULL,
    attempts INT NOT NULL DEFAULT 0,
    sent_count INT NOT NULL DEFAULT 1,         -- codes sent in the current hour
    window_start BIGINT NOT NULL
);

-- One trial per sign-in identity. Kept for 12 months, even after the account is deleted,
-- and holds nothing but the keyed hash and a date.
CREATE TABLE trial_claims (
    identity_hash BYTEA PRIMARY KEY,
    claimed_at BIGINT NOT NULL
);

-- One row per account per billing month: three counters. Deleted after 13 months.
CREATE TABLE usage (
    account_id TEXT NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    period_start BIGINT NOT NULL,
    chat INT NOT NULL DEFAULT 0,
    cards INT NOT NULL DEFAULT 0,
    lessons INT NOT NULL DEFAULT 0,
    PRIMARY KEY (account_id, period_start)
);

-- OpenAI spend, aggregate only (no account id), for the spending cap and margin report.
CREATE TABLE spend (
    month TEXT NOT NULL,                       -- YYYY-MM
    model TEXT NOT NULL,
    input_tokens BIGINT NOT NULL DEFAULT 0,
    output_tokens BIGINT NOT NULL DEFAULT 0,
    requests BIGINT NOT NULL DEFAULT 0,
    PRIMARY KEY (month, model)
);

-- Stripe webhook ids already handled, so a retried delivery is applied once. Kept 30 days.
CREATE TABLE stripe_events (
    id TEXT PRIMARY KEY,
    received_at BIGINT NOT NULL
);
