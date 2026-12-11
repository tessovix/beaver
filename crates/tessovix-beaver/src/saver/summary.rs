//! The count of the shadow events by outcome. This module has no I/O.

use std::collections::BTreeMap;

use serde::Serialize;

use super::effort::{NoAdvice, ShadowEvent};
use crate::meter::Effort;

/// What the saver would have done in the shadow events.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct ShadowSummary {
    /// All events.
    pub total: u64,
    /// Events with an advice, by the advised level.
    pub advised: BTreeMap<Effort, u64>,
    /// Events with an untested advice. They also count in `advised`.
    pub untested: u64,
    /// Events with no advice, by the reason.
    pub no_advice: BTreeMap<NoAdvice, u64>,
    /// The time of the newest event, in Unix milliseconds. `None`: no event.
    pub latest_ms: Option<u64>,
}

/// Count the events by outcome. An event with neither a level nor a reason counts in `total` only.
pub fn summarize_shadow(events: &[ShadowEvent]) -> ShadowSummary {
    let mut summary = ShadowSummary {
        total: events.len() as u64,
        ..ShadowSummary::default()
    };
    for event in events {
        summary.latest_ms = summary.latest_ms.max(Some(event.ts_ms));
        if let Some(level) = event.advised {
            *summary.advised.entry(level).or_default() += 1;
            summary.untested += u64::from(event.untested);
        } else if let Some(reason) = event.reason {
            *summary.no_advice.entry(reason).or_default() += 1;
        }
    }
    summary
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(ts_ms: u64, advised: Option<Effort>, reason: Option<NoAdvice>) -> ShadowEvent {
        ShadowEvent {
            ts_ms,
            session: "s".to_owned(),
            current: Some(Effort::High),
            advised,
            reason,
            untested: false,
            arm: None,
            shown: false,
        }
    }

    #[test]
    fn no_events_give_an_empty_summary() {
        assert_eq!(summarize_shadow(&[]), ShadowSummary::default());
    }

    #[test]
    fn the_events_are_counted_by_outcome() {
        let events = [
            event(1, Some(Effort::Medium), None),
            event(2, Some(Effort::Medium), None),
            event(3, Some(Effort::Low), None),
            event(4, None, Some(NoAdvice::AlreadyLowest)),
            event(5, None, Some(NoAdvice::AlreadyLowest)),
            event(6, None, Some(NoAdvice::NoStats)),
            ShadowEvent {
                untested: true,
                ..event(7, Some(Effort::Low), None)
            },
        ];
        let summary = summarize_shadow(&events);
        assert_eq!(summary.total, 7);
        assert_eq!(summary.advised.get(&Effort::Medium), Some(&2));
        assert_eq!(summary.advised.get(&Effort::Low), Some(&2));
        assert_eq!(summary.untested, 1);
        assert_eq!(summary.no_advice.get(&NoAdvice::AlreadyLowest), Some(&2));
        assert_eq!(summary.no_advice.get(&NoAdvice::NoStats), Some(&1));
    }

    #[test]
    fn the_newest_time_wins_in_any_order() {
        let events = [
            event(30, None, Some(NoAdvice::NoEffort)),
            event(90, None, Some(NoAdvice::NoEffort)),
            event(10, None, Some(NoAdvice::NoEffort)),
        ];
        assert_eq!(summarize_shadow(&events).latest_ms, Some(90));
    }

    #[test]
    fn the_summary_has_string_keys_in_json() {
        let events = [
            event(1, Some(Effort::Low), None),
            event(2, None, Some(NoAdvice::AlreadyLowest)),
        ];
        let json = serde_json::to_value(summarize_shadow(&events)).unwrap_or_default();
        assert_eq!(json["advised"]["low"], 1);
        assert_eq!(json["no_advice"]["already_lowest"], 1);
        assert_eq!(json["latest_ms"], 2);
    }
}
