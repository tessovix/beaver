//! Reads the local numbers for the payload. It reads files only.

use std::path::Path;

use super::payload::{Delegation, Machine, Payload};
use super::savers::{AbNumbers, EffortCounts, SaverFacts};
use super::view::View;
use crate::delegate::{records_path, summary as delegation_summary};
use crate::meter::{self, Records, Source};
use crate::price::Prices;
use crate::saver::{EffortMode, read_shadow, shadow_path, summarize_shadow};

/// The days that the report counts.
const DAYS: u32 = 7;

/// What `collect` reads.
pub struct Inputs<'a> {
    /// The Claude Code logs.
    pub source: &'a Source,
    /// The home directory, for the numbers of MCP servers and plugins.
    pub home: Option<&'a Path>,
    /// The data directory, for the delegation numbers.
    pub data: Option<&'a Path>,
    /// The clock: Unix seconds, UTC.
    pub unix_seconds: i64,
    /// The mode of the effort saver.
    pub effort_mode: EffortMode,
}

const MS_PER_SECOND: u64 = 1000;
const SECONDS_PER_DAY: u64 = 86_400;

/// The saver numbers of the report week. The A/B numbers come from the breakdown, which reads
/// the logs and runs `git log`: Beaver reads it only if the mode is `ab` or an event has an arm.
fn savers_of(inputs: &Inputs<'_>, view: &View) -> SaverFacts {
    let since_ms = u64::try_from(inputs.unix_seconds)
        .unwrap_or(0)
        .saturating_sub(u64::from(DAYS) * SECONDS_PER_DAY)
        .saturating_mul(MS_PER_SECOND);
    let mut events = inputs
        .data
        .map(|dir| read_shadow(&shadow_path(dir)))
        .unwrap_or_default();
    events.retain(|event| event.ts_ms >= since_ms);
    let summary = summarize_shadow(&events);
    let has_arm = events.iter().any(|event| event.arm.is_some());
    let ab = (inputs.effort_mode == EffortMode::Ab || has_arm).then(|| ab_numbers(inputs));
    SaverFacts {
        notices: view.nudges.unwrap_or_default(),
        mode: inputs.effort_mode,
        effort: EffortCounts {
            advised: summary.advised.values().sum(),
            untested: summary.untested,
            no_advice: summary.no_advice.values().sum(),
        },
        ab,
    }
}

/// The A/B numbers of the last 7 days. A breakdown that cannot run gives empty numbers.
fn ab_numbers(inputs: &Inputs<'_>) -> AbNumbers {
    let breakdown = inputs
        .source
        .breakdown(DAYS, None)
        .inspect_err(
            |e| tracing::warn!(error = %e.kind(), "cannot read the logs for the A/B numbers"),
        )
        .ok();
    breakdown
        .and_then(|b| serde_json::to_value(b).ok())
        .and_then(|value| {
            serde_json::from_value(value.pointer("/detail/tasks/effort_ab")?.clone()).ok()
        })
        .unwrap_or_default()
}

/// Builds the next payload from the last 7 days. Logs that cannot be read count as no use. The
/// delegation numbers cover all time.
pub fn collect(inputs: &Inputs<'_>) -> Payload {
    let summary = inputs.source.report(DAYS, None).unwrap_or_else(|e| {
        tracing::warn!(error = %e.kind(), "cannot read the session logs for the usage report");
        meter::summarize(&Records::default(), &Prices::default())
    });
    let view = View::of(&summary).unwrap_or_else(|| {
        tracing::warn!("the meter summary has an unexpected shape");
        View::default()
    });
    let delegation = inputs
        .data
        .and_then(|dir| {
            delegation_summary(&records_path(dir))
                .inspect_err(
                    |e| tracing::warn!(error = %e.kind(), "cannot read the delegation records"),
                )
                .ok()
        })
        .map(|d| Delegation {
            calls: d.calls,
            passed: d.passed,
            failed: d.failed,
        })
        .unwrap_or_default();
    let machine = Machine {
        mcp_configured: inputs.home.map_or(0, meter::configured_server_count),
        plugins_enabled: inputs.home.map_or(0, meter::enabled_plugin_count),
        delegation,
        savers: savers_of(inputs, &view),
    };
    Payload::build(&view, machine, inputs.unix_seconds)
}
