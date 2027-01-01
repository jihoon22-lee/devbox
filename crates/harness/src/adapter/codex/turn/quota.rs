//! The app-server account notification is sparse and is not proof that a
//! turn failed. Forward only metered window timestamps and the turn they
//! were observed against. The actor pairs them with the actual failure.
use super::{Phase, Session, wire};
use crate::adapter::QuotaSignal;
use serde::Deserialize;
use serde::de::IgnoredAny;
use serde_json::value::RawValue;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Update {
    rate_limits: Box<RawValue>,
    thread_id: Option<String>,
    turn_id: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Bucket {
    limit_id: String,
    primary: Option<Box<RawValue>>,
    secondary: Option<Box<RawValue>>,
    rate_limit_reached_type: Option<String>,
    spend_control_reached: Option<bool>,
    individual_limit: Option<IgnoredAny>,
    credits: Option<Box<RawValue>>,
    #[serde(rename = "limitName")]
    _name: Option<IgnoredAny>,
    #[serde(rename = "normalModelSlug")]
    _model: Option<IgnoredAny>,
    #[serde(rename = "planType")]
    _plan: Option<IgnoredAny>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Credits {
    has_credits: bool,
    unlimited: bool,
    balance: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Window {
    used_percent: u32,
    window_duration_mins: Option<u32>,
    resets_at: Option<i64>,
}

fn object<T: serde::de::DeserializeOwned>(raw: &RawValue) -> Option<T> {
    if !raw.get().trim_start().starts_with('{') {
        return None;
    }
    wire::read(raw)
}

impl Bucket {
    fn reset(self) -> Option<(i64, i64)> {
        if self.limit_id != "codex"
            || self.spend_control_reached == Some(true)
            || self.individual_limit.is_some()
            || self
                .rate_limit_reached_type
                .as_deref()
                .is_some_and(|v| v != "rate_limit_reached")
        {
            return None;
        }
        if let Some(raw) = self.credits {
            let credits: Credits = object(&raw)?;
            if !credits.unlimited
                && (!credits.has_credits
                    || credits.balance.as_ref().is_some_and(|balance| {
                        !balance
                            .parse::<f64>()
                            .is_ok_and(|b| b.is_finite() && b > 0.0)
                    }))
            {
                return None;
            }
        }
        let mut times = Vec::new();
        for raw in [self.primary, self.secondary].into_iter().flatten() {
            let window: Window = object(&raw)?;
            if window.window_duration_mins == Some(0) {
                return None;
            }
            if window.used_percent >= 100 {
                // Reject units other than seconds and impossible civil dates.
                let seconds = window
                    .resets_at
                    .filter(|s| (1..=253_402_300_799).contains(s))?;
                times.push(seconds.checked_mul(1000)?);
            }
        }
        Some((*times.iter().min()?, *times.iter().max()?))
    }
}

impl Session {
    pub(in crate::adapter::codex) fn quota(
        &self,
        params: Option<&RawValue>,
    ) -> Option<QuotaSignal> {
        if self.0.phase != Phase::Opened || self.0.closing {
            return None;
        }
        let update: Update = object(params?)?;
        let thread = self.0.thread.as_ref()?;
        let turn = self.0.turn.as_ref().or(self.0.ended.as_ref())?;
        if update.thread_id.as_ref().is_some_and(|id| id != thread)
            || update
                .turn_id
                .as_ref()
                .is_some_and(|id| id != &self.full_turn(turn))
        {
            return None;
        }
        let (earliest_ms, reset_ms) = object::<Bucket>(&update.rate_limits)?.reset()?;
        Some(QuotaSignal::Window {
            turn: turn.clone(),
            earliest_ms,
            reset_ms,
        })
    }
}
