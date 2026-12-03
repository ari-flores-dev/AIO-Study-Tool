//! Stripe: Checkout (with Managed Payments, so Stripe is the merchant of record and handles
//! sales tax and VAT), the Customer Portal, and cancelling. Card details never touch this
//! server. A trait, so tests run without Stripe.

use async_trait::async_trait;
use serde_json::Value;

use crate::config::StripeConfig;

#[derive(Debug, thiserror::Error)]
#[error("the payment service is unavailable ({0})")]
pub struct BillingError(pub String);

#[async_trait]
pub trait Billing: Send + Sync {
    /// A Checkout page for a new subscription, linked back to `account_id`.
    async fn checkout_url(
        &self,
        account_id: &str,
        price_id: &str,
        customer: Option<&str>,
    ) -> Result<String, BillingError>;
    /// The Customer Portal, where people change plan, update their card or see receipts.
    async fn portal_url(&self, customer: &str) -> Result<String, BillingError>;
    /// One-click cancel (`true`) or undo it (`false`): access lasts to the end of the period.
    async fn set_cancel_at_period_end(
        &self,
        subscription: &str,
        cancel: bool,
    ) -> Result<(), BillingError>;
    /// End a subscription now, used when the account is deleted.
    async fn cancel_now(&self, subscription: &str) -> Result<(), BillingError>;
}

pub struct Stripe {
    http: reqwest::Client,
    cfg: StripeConfig,
    base_url: String,
}

impl Stripe {
    pub fn new(cfg: StripeConfig) -> Stripe {
        Stripe {
            http: reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(30))
                .build()
                .expect("HTTP client builds"),
            cfg,
            base_url: "https://api.stripe.com/v1".into(),
        }
    }

    async fn call(
        &self,
        method: reqwest::Method,
        path: &str,
        form: &[(&str, &str)],
    ) -> Result<Value, BillingError> {
        let res = self
            .http
            .request(method, format!("{}{path}", self.base_url))
            .basic_auth(&self.cfg.secret_key, Option::<&str>::None)
            .header("Stripe-Version", &self.cfg.api_version)
            .form(form)
            .send()
            .await
            .map_err(|e| BillingError(e.without_url().to_string()))?;
        let status = res.status();
        let v: Value = res
            .json()
            .await
            .map_err(|e| BillingError(e.without_url().to_string()))?;
        if !status.is_success() {
            let kind = v["error"]["type"].as_str().unwrap_or("unknown");
            let code = v["error"]["code"].as_str().unwrap_or("");
            return Err(BillingError(format!("HTTP {status} {kind} {code}")));
        }
        Ok(v)
    }
}

/// Form fields for a subscription Checkout Session (public for tests).
pub fn checkout_form<'a>(
    cfg: &'a StripeConfig,
    account_id: &'a str,
    price_id: &'a str,
    customer: Option<&'a str>,
) -> Vec<(&'a str, &'a str)> {
    let mut form = vec![
        ("mode", "subscription"),
        ("line_items[0][price]", price_id),
        ("line_items[0][quantity]", "1"),
        ("success_url", cfg.success_url.as_str()),
        ("cancel_url", cfg.cancel_url.as_str()),
        // Both point back to the random account id, never to a person.
        ("client_reference_id", account_id),
        ("subscription_data[metadata][account_id]", account_id),
    ];
    if cfg.managed_payments {
        form.push(("managed_payments[enabled]", "true"));
    }
    if let Some(c) = customer {
        form.push(("customer", c));
    }
    form
}

#[async_trait]
impl Billing for Stripe {
    async fn checkout_url(
        &self,
        account_id: &str,
        price_id: &str,
        customer: Option<&str>,
    ) -> Result<String, BillingError> {
        let form = checkout_form(&self.cfg, account_id, price_id, customer);
        let v = self
            .call(reqwest::Method::POST, "/checkout/sessions", &form)
            .await?;
        v["url"]
            .as_str()
            .map(str::to_string)
            .ok_or_else(|| BillingError("no checkout URL".into()))
    }

    async fn portal_url(&self, customer: &str) -> Result<String, BillingError> {
        let v = self
            .call(
                reqwest::Method::POST,
                "/billing_portal/sessions",
                &[
                    ("customer", customer),
                    ("return_url", &self.cfg.portal_return_url),
                ],
            )
            .await?;
        v["url"]
            .as_str()
            .map(str::to_string)
            .ok_or_else(|| BillingError("no portal URL".into()))
    }

    async fn set_cancel_at_period_end(
        &self,
        subscription: &str,
        cancel: bool,
    ) -> Result<(), BillingError> {
        self.call(
            reqwest::Method::POST,
            &format!("/subscriptions/{subscription}"),
            &[(
                "cancel_at_period_end",
                if cancel { "true" } else { "false" },
            )],
        )
        .await
        .map(|_| ())
    }

    async fn cancel_now(&self, subscription: &str) -> Result<(), BillingError> {
        self.call(
            reqwest::Method::DELETE,
            &format!("/subscriptions/{subscription}"),
            &[],
        )
        .await
        .map(|_| ())
    }
}

/// The parts of a Stripe subscription object the backend uses.
#[derive(Debug, Clone, PartialEq)]
pub struct SubscriptionInfo {
    pub id: String,
    pub customer: String,
    pub account_id: Option<String>,
    pub price_id: Option<String>,
    pub status: String,
    pub cancel_at_period_end: bool,
    pub period_start: Option<i64>,
    pub period_end: Option<i64>,
}

/// Read a subscription object from a webhook. Newer API versions moved the current period
/// onto each subscription item, so both places are checked.
pub fn parse_subscription(obj: &Value) -> Option<SubscriptionInfo> {
    let item = &obj["items"]["data"][0];
    let customer = match &obj["customer"] {
        Value::String(s) => s.clone(),
        v => v["id"].as_str()?.to_string(),
    };
    Some(SubscriptionInfo {
        id: obj["id"].as_str()?.to_string(),
        customer,
        account_id: obj["metadata"]["account_id"].as_str().map(str::to_string),
        price_id: item["price"]["id"].as_str().map(str::to_string),
        status: obj["status"].as_str()?.to_string(),
        // `cancel_at` set without the flag also means it ends on that date.
        cancel_at_period_end: obj["cancel_at_period_end"].as_bool().unwrap_or(false)
            || obj["cancel_at"].as_i64().is_some(),
        period_start: item["current_period_start"]
            .as_i64()
            .or_else(|| obj["current_period_start"].as_i64()),
        period_end: item["current_period_end"]
            .as_i64()
            .or_else(|| obj["current_period_end"].as_i64())
            .or_else(|| obj["cancel_at"].as_i64()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_period_from_items_or_top_level() {
        let new = json!({
            "id": "sub_1", "customer": "cus_1", "status": "active",
            "cancel_at_period_end": false, "metadata": {"account_id": "acc"},
            "items": {"data": [{"price": {"id": "price_p"},
                "current_period_start": 10, "current_period_end": 20}]}
        });
        let s = parse_subscription(&new).unwrap();
        assert_eq!(s.price_id.as_deref(), Some("price_p"));
        assert_eq!((s.period_start, s.period_end), (Some(10), Some(20)));
        assert_eq!(s.account_id.as_deref(), Some("acc"));

        let old = json!({
            "id": "sub_1", "customer": {"id": "cus_1"}, "status": "canceled",
            "current_period_start": 1, "current_period_end": 2,
            "items": {"data": [{"price": {"id": "price_p"}}]}
        });
        let s = parse_subscription(&old).unwrap();
        assert_eq!(s.customer, "cus_1");
        assert_eq!((s.period_start, s.period_end), (Some(1), Some(2)));
    }
}
