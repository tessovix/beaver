//! The use of the account limits that the logs record.

use std::collections::BTreeMap;

use serde::Serialize;
use serde_json::Value;

use super::parse::clean_name;

/// Most limits that the meter keeps.
const MAX_LIMITS: usize = 16;

/// One time window of a limit.
#[derive(Debug, Clone, Serialize)]
pub(super) struct Window {
    /// "primary" or "secondary".
    pub(super) window: &'static str,
    pub(super) used_percent: f64,
    pub(super) window_minutes: Option<u64>,
    /// Unix seconds.
    pub(super) resets_at: Option<u64>,
}

/// A snapshot of one limit.
#[derive(Debug, Clone, Serialize)]
pub(super) struct Quota {
    pub(super) limit: String,
    pub(super) plan: Option<String>,
    /// Unix seconds of the line that holds the snapshot.
    pub(super) observed_at: u64,
    pub(super) windows: Vec<Window>,
}

impl Quota {
    /// Reads a `rate_limits` object. `None` if it has no window. [`Quotas::add`] sets the time.
    pub(super) fn parse(limits: &Value) -> Option<Self> {
        let windows: Vec<Window> = ["primary", "secondary"]
            .into_iter()
            .filter_map(|name| window(name, limits.get(name)?))
            .collect();
        if windows.is_empty() {
            return None;
        }
        let text = |key: &str| limits.get(key).and_then(Value::as_str);
        Some(Self {
            limit: clean_name(text("limit_id")),
            plan: text("plan_type").map(|plan| clean_name(Some(plan))),
            observed_at: 0,
            windows,
        })
    }
}

fn window(name: &'static str, value: &Value) -> Option<Window> {
    let number = |key: &str| value.get(key).and_then(Value::as_u64);
    Some(Window {
        window: name,
        used_percent: value.get("used_percent")?.as_f64()?,
        window_minutes: number("window_minutes"),
        resets_at: number("resets_at"),
    })
}

/// The newest snapshot of each limit, with its time in milliseconds.
#[derive(Debug, Default)]
pub(super) struct Quotas(BTreeMap<String, (u64, Quota)>);

impl Quotas {
    /// Keeps `quota` if no newer snapshot of its limit is known.
    pub(super) fn add(&mut self, ts_ms: u64, mut quota: Quota) {
        let known = self.0.get(&quota.limit).map(|(time, _)| *time);
        let keep = match known {
            Some(time) => ts_ms >= time,
            None => self.0.len() < MAX_LIMITS,
        };
        if keep {
            quota.observed_at = ts_ms / 1000;
            self.0.insert(quota.limit.clone(), (ts_ms, quota));
        }
    }

    /// The snapshots, in the order of the limit names.
    pub(super) fn list(&self) -> Vec<Quota> {
        self.0.values().map(|(_, quota)| quota.clone()).collect()
    }
}
