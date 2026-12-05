//! Reads the local numbers for the payload. It reads files only.

use std::path::Path;

use super::payload::{Delegation, Machine, Payload};
use super::view::View;
use crate::delegate::{records_path, summary as delegation_summary};
use crate::meter::{self, Records, Source};
use crate::price::Prices;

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
    };
    Payload::build(&view, machine, inputs.unix_seconds)
}
