//! Settings, all from environment variables so no secret is ever in the repository.
//! `backend/.env.example` lists every variable with a comment.

use std::collections::HashMap;

use study_ai_api::{Interval, Tier};

#[derive(Debug, Clone)]
pub struct Config {
    pub database_url: String,
    pub bind_addr: String,
    /// 32-byte key for keyed hashes of sign-in emails and Stripe customer ids.
    pub identity_key: [u8; 32],
    /// 32-byte key for AES-GCM encryption of Stripe ids.
    pub data_key: [u8; 32],
    pub openai: OpenAiConfig,
    pub stripe: StripeConfig,
    pub email: EmailConfig,
    /// Optional bearer token for `GET /v1/admin/stats` (aggregate numbers only).
    pub admin_token: Option<String>,
    /// Prints sign-in codes to the console instead of emailing them, and lets the server
    /// start without Stripe or email keys. Never set this in production.
    pub dev_mode: bool,
    /// AI requests per account per minute.
    pub rate_per_minute: u32,
}

#[derive(Debug, Clone)]
pub struct OpenAiConfig {
    pub api_key: String,
    pub base_url: String,
    /// Model per plan for tutor chat, explanations, grading and wrong options.
    pub chat_models: HashMap<Tier, String>,
    /// Model for card generation on every plan.
    pub cards_model: String,
    /// Optional `reasoning.effort` to send (`low`, `medium`, ...). Empty sends none.
    pub reasoning_effort: Option<String>,
    /// US dollars per million tokens (input, output), per model, for the spending cap.
    pub prices: HashMap<String, (f64, f64)>,
    /// Hard monthly cap on OpenAI spend in US dollars. AI pauses above it.
    pub monthly_cap_usd: f64,
}

#[derive(Debug, Clone)]
pub struct StripeConfig {
    pub secret_key: String,
    pub webhook_secret: String,
    pub api_version: String,
    pub managed_payments: bool,
    pub prices: HashMap<(Tier, Interval), String>,
    pub success_url: String,
    pub cancel_url: String,
    pub portal_return_url: String,
}

impl StripeConfig {
    pub fn price_for(&self, tier: Tier, interval: Interval) -> Option<&str> {
        self.prices.get(&(tier, interval)).map(String::as_str)
    }

    pub fn plan_for_price(&self, price: &str) -> Option<(Tier, Interval)> {
        self.prices
            .iter()
            .find(|(_, p)| p.as_str() == price)
            .map(|(k, _)| *k)
    }
}

#[derive(Debug, Clone)]
pub struct EmailConfig {
    pub resend_api_key: String,
    pub from: String,
}

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("{0} is not set")]
    Missing(&'static str),
    #[error("{0} is invalid: {1}")]
    Invalid(&'static str, String),
}

impl Config {
    pub fn from_env() -> Result<Config, ConfigError> {
        Config::from_lookup(|k| std::env::var(k).ok().filter(|v| !v.trim().is_empty()))
    }

    pub fn from_lookup(get: impl Fn(&str) -> Option<String>) -> Result<Config, ConfigError> {
        let dev_mode = get("DEV_MODE").is_some_and(|v| v == "1" || v == "true");
        let need = |k: &'static str| get(k).ok_or(ConfigError::Missing(k));
        // Outside dev mode every payment and email setting is required.
        let need_live = |k: &'static str| -> Result<String, ConfigError> {
            match get(k) {
                Some(v) => Ok(v),
                None if dev_mode => Ok(String::new()),
                None => Err(ConfigError::Missing(k)),
            }
        };
        let or = |k: &str, d: &str| get(k).unwrap_or_else(|| d.to_string());

        let mut chat_models = HashMap::new();
        chat_models.insert(Tier::Basic, or("OPENAI_MODEL_BASIC", "gpt-6-luna"));
        chat_models.insert(Tier::Plus, or("OPENAI_MODEL_PLUS", "gpt-6-luna"));
        chat_models.insert(Tier::Pro, or("OPENAI_MODEL_PRO", "gpt-6-sol"));

        let mut stripe_prices = HashMap::new();
        for tier in Tier::ALL {
            for interval in [Interval::Month, Interval::Year] {
                let key: &'static str = match (tier, interval) {
                    (Tier::Basic, Interval::Month) => "STRIPE_PRICE_BASIC_MONTH",
                    (Tier::Basic, Interval::Year) => "STRIPE_PRICE_BASIC_YEAR",
                    (Tier::Plus, Interval::Month) => "STRIPE_PRICE_PLUS_MONTH",
                    (Tier::Plus, Interval::Year) => "STRIPE_PRICE_PLUS_YEAR",
                    (Tier::Pro, Interval::Month) => "STRIPE_PRICE_PRO_MONTH",
                    (Tier::Pro, Interval::Year) => "STRIPE_PRICE_PRO_YEAR",
                };
                let v = need_live(key)?;
                if !v.is_empty() {
                    stripe_prices.insert((tier, interval), v);
                }
            }
        }

        Ok(Config {
            database_url: need("DATABASE_URL")?,
            bind_addr: or("BIND_ADDR", "0.0.0.0:8787"),
            identity_key: key32("IDENTITY_KEY", &need("IDENTITY_KEY")?)?,
            data_key: key32("DATA_KEY", &need("DATA_KEY")?)?,
            openai: OpenAiConfig {
                api_key: need_live("OPENAI_API_KEY")?,
                base_url: or("OPENAI_BASE_URL", "https://api.openai.com/v1"),
                chat_models,
                cards_model: or("OPENAI_MODEL_CARDS", "gpt-6-luna"),
                reasoning_effort: get("OPENAI_REASONING_EFFORT"),
                prices: parse_prices(&or("OPENAI_PRICES", "gpt-6-luna=0.10/0.50,gpt-6-sol=2/10"))?,
                monthly_cap_usd: or("OPENAI_MONTHLY_CAP_USD", "300")
                    .parse()
                    .map_err(|e| ConfigError::Invalid("OPENAI_MONTHLY_CAP_USD", format!("{e}")))?,
            },
            stripe: StripeConfig {
                secret_key: need_live("STRIPE_SECRET_KEY")?,
                webhook_secret: need_live("STRIPE_WEBHOOK_SECRET")?,
                api_version: or("STRIPE_API_VERSION", "2026-04-22.dahlia"),
                managed_payments: or("STRIPE_MANAGED_PAYMENTS", "true") == "true",
                prices: stripe_prices,
                success_url: need_live("CHECKOUT_SUCCESS_URL")?,
                cancel_url: need_live("CHECKOUT_CANCEL_URL")?,
                portal_return_url: need_live("PORTAL_RETURN_URL")?,
            },
            email: EmailConfig {
                resend_api_key: need_live("RESEND_API_KEY")?,
                from: need_live("EMAIL_FROM")?,
            },
            admin_token: get("ADMIN_TOKEN"),
            dev_mode,
            rate_per_minute: or("AI_RATE_PER_MINUTE", "20")
                .parse()
                .map_err(|e| ConfigError::Invalid("AI_RATE_PER_MINUTE", format!("{e}")))?,
        })
    }
}

fn key32(name: &'static str, hex_key: &str) -> Result<[u8; 32], ConfigError> {
    let bytes = hex::decode(hex_key.trim())
        .map_err(|e| ConfigError::Invalid(name, format!("not hex: {e}")))?;
    bytes
        .try_into()
        .map_err(|_| ConfigError::Invalid(name, "must be 32 bytes (64 hex characters)".to_string()))
}

/// `model=in/out,model=in/out`, dollars per million tokens.
fn parse_prices(s: &str) -> Result<HashMap<String, (f64, f64)>, ConfigError> {
    let bad = |m: &str| ConfigError::Invalid("OPENAI_PRICES", m.to_string());
    let mut out = HashMap::new();
    for part in s.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        let (model, rest) = part.split_once('=').ok_or_else(|| bad(part))?;
        let (i, o) = rest.split_once('/').ok_or_else(|| bad(part))?;
        let i: f64 = i.trim().parse().map_err(|_| bad(part))?;
        let o: f64 = o.trim().parse().map_err(|_| bad(part))?;
        out.insert(model.trim().to_string(), (i, o));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base(k: &str) -> Option<String> {
        match k {
            "DATABASE_URL" => Some("postgres://x".into()),
            "IDENTITY_KEY" | "DATA_KEY" => Some("11".repeat(32)),
            "DEV_MODE" => Some("1".into()),
            _ => None,
        }
    }

    #[test]
    fn dev_mode_needs_only_database_and_keys() {
        let c = Config::from_lookup(base).unwrap();
        assert!(c.dev_mode);
        assert_eq!(c.openai.chat_models[&Tier::Pro], "gpt-6-sol");
        assert_eq!(c.openai.prices["gpt-6-luna"], (0.10, 0.50));
    }

    #[test]
    fn production_needs_payment_keys() {
        let err = Config::from_lookup(|k| if k == "DEV_MODE" { None } else { base(k) });
        assert!(matches!(err, Err(ConfigError::Missing(_))));
    }

    #[test]
    fn rejects_short_keys() {
        let err = Config::from_lookup(|k| {
            if k == "DATA_KEY" {
                Some("abcd".into())
            } else {
                base(k)
            }
        });
        assert!(matches!(err, Err(ConfigError::Invalid("DATA_KEY", _))));
    }
}
