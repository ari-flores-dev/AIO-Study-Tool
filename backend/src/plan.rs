//! Who may use AI right now, with which limits, and which month of usage counts.

use chrono::{DateTime, Months, Utc};
use study_ai_api::{Limits, Plan, PlanSource, TRIAL_LIMITS, Tier};

/// The plan columns of an account row.
#[derive(Debug, Clone, Default, sqlx::FromRow)]
pub struct PlanRow {
    pub plan_source: Option<String>,
    pub tier: Option<String>,
    pub status: Option<String>,
    pub period_start: Option<i64>,
    pub period_end: Option<i64>,
    pub cancel_at_period_end: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Entitlement {
    pub plan: Plan,
    pub limits: Limits,
    /// The billing month usage counts toward: `[start, end)`.
    pub window: (i64, i64),
}

/// Days a payment can be overdue (Stripe is retrying the card) before AI pauses.
const PAST_DUE_GRACE: i64 = 3 * 86_400;

pub fn entitlement(row: &PlanRow, now: i64) -> Option<Entitlement> {
    let source = PlanSource::parse(row.plan_source.as_deref()?)?;
    let tier = Tier::parse(row.tier.as_deref()?)?;
    let status = row.status.clone().unwrap_or_default();
    let end = row.period_end;
    let active = match source {
        PlanSource::Trial => end.is_some_and(|e| now < e),
        _ => match status.as_str() {
            "active" | "trialing" => end.is_none_or(|e| now < e + PAST_DUE_GRACE),
            "past_due" => end.is_some_and(|e| now < e + PAST_DUE_GRACE),
            _ => false,
        },
    };
    if !active {
        return None;
    }
    let limits = if source == PlanSource::Trial {
        TRIAL_LIMITS
    } else {
        tier.limits()
    };
    let anchor = row.period_start.unwrap_or(now);
    Some(Entitlement {
        plan: Plan {
            tier,
            source,
            status,
            ends_at: end,
            cancel_at_period_end: row.cancel_at_period_end,
        },
        limits,
        window: usage_window(anchor, now),
    })
}

/// Limits are monthly and reset on the billing date, also on yearly plans: the window is the
/// month (counted from `anchor`) that contains `now`.
pub fn usage_window(anchor: i64, now: i64) -> (i64, i64) {
    let a = DateTime::<Utc>::from_timestamp(anchor, 0).unwrap_or_default();
    let n = DateTime::<Utc>::from_timestamp(now, 0).unwrap_or_default();
    let add = |m: u32| {
        a.checked_add_months(Months::new(m))
            .map(|d| d.timestamp())
            .unwrap_or(i64::MAX)
    };
    if n <= a {
        return (anchor, add(1));
    }
    let mut months = {
        use chrono::Datelike;
        ((n.year() - a.year()) * 12 + n.month() as i32 - a.month() as i32).max(0) as u32
    };
    while months > 0 && add(months) > now {
        months -= 1;
    }
    (add(months), add(months + 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(source: &str, status: &str, end: Option<i64>) -> PlanRow {
        PlanRow {
            plan_source: Some(source.into()),
            tier: Some("pro".into()),
            status: Some(status.into()),
            period_start: Some(0),
            period_end: end,
            cancel_at_period_end: false,
        }
    }

    #[test]
    fn who_gets_ai() {
        assert!(entitlement(&PlanRow::default(), 5).is_none());
        assert!(entitlement(&row("stripe", "active", Some(100)), 50).is_some());
        assert!(entitlement(&row("stripe", "canceled", Some(100)), 50).is_none());
        assert!(entitlement(&row("stripe", "past_due", Some(100)), 100 + 86_400).is_some());
        assert!(entitlement(&row("stripe", "past_due", Some(100)), 100 + 4 * 86_400).is_none());
        assert!(entitlement(&row("stripe", "incomplete", Some(100)), 50).is_none());
        let trial = entitlement(&row("trial", "trialing", Some(100)), 50).unwrap();
        assert_eq!(trial.limits, TRIAL_LIMITS);
        assert!(entitlement(&row("trial", "trialing", Some(100)), 100).is_none());
    }

    #[test]
    fn monthly_window_from_the_billing_date() {
        // Jan 31 2026 00:00 UTC.
        let jan31 = 1_769_817_600;
        let (s, e) = usage_window(jan31, jan31 + 10);
        assert_eq!(s, jan31);
        // Feb has no 31st: chrono clamps to Feb 28.
        assert_eq!(e, 1_772_236_800);
        // Mid-March falls in the window from Feb 28 to Mar 31 (each step counts from Jan 31).
        let mar15 = 1_773_532_800;
        let (s, e) = usage_window(jan31, mar15);
        assert_eq!(s, 1_772_236_800);
        assert!(s <= mar15 && mar15 < e);
        // A year on, still monthly.
        let (s, e) = usage_window(jan31, jan31 + 400 * 86_400);
        assert!(e - s <= 31 * 86_400 && e - s >= 28 * 86_400);
    }
}
