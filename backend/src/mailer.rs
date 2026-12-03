//! Sends sign-in codes. The address is used in memory for this one email and never stored.

use async_trait::async_trait;
use serde_json::json;

#[derive(Debug, thiserror::Error)]
#[error("could not send the email ({0})")]
pub struct MailError(pub String);

#[async_trait]
pub trait Mailer: Send + Sync {
    async fn send_code(&self, to: &str, code: &str) -> Result<(), MailError>;
}

/// Resend's HTTP API (https://resend.com). Any provider with an HTTP API fits the trait.
pub struct Resend {
    http: reqwest::Client,
    api_key: String,
    from: String,
}

impl Resend {
    pub fn new(api_key: String, from: String) -> Resend {
        Resend {
            http: reqwest::Client::new(),
            api_key,
            from,
        }
    }
}

pub fn code_email_text(code: &str) -> String {
    format!(
        "Your AIO Study Tool sign-in code is {code}\n\n\
         It works for 15 minutes. If you didn't ask for it, you can ignore this email.\n"
    )
}

#[async_trait]
impl Mailer for Resend {
    async fn send_code(&self, to: &str, code: &str) -> Result<(), MailError> {
        let res = self
            .http
            .post("https://api.resend.com/emails")
            .bearer_auth(&self.api_key)
            .json(&json!({
                "from": self.from,
                "to": [to],
                "subject": format!("{code} is your sign-in code"),
                "text": code_email_text(code),
            }))
            .send()
            .await
            .map_err(|e| MailError(e.without_url().to_string()))?;
        if res.status().is_success() {
            Ok(())
        } else {
            Err(MailError(format!("HTTP {}", res.status())))
        }
    }
}

/// Dev mode only: prints the code instead of sending it.
pub struct ConsoleMailer;

#[async_trait]
impl Mailer for ConsoleMailer {
    async fn send_code(&self, _to: &str, code: &str) -> Result<(), MailError> {
        println!("[dev] sign-in code: {code}");
        Ok(())
    }
}
