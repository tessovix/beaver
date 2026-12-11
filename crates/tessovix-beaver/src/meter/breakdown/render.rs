//! A [`Breakdown`] as plain text or JSON.

use std::fmt::Write as _;

use super::super::render::money;
use super::super::tasks::TaskRow;
use super::super::tasks::ab::AbRow;
use super::super::tasks::advice::{ShadowGroup, ShadowRow};
use super::super::tasks::effort::EffortRow;
use super::{Breakdown, ContentRow, Detail};
use crate::saver::{AB_MAX_DAYS, AB_MIN_PASSED, ArmNumbers};

const NOT_AVAILABLE: &str = "not available";
const EFFORT_NOTE: &str =
    "The effort levels are not an A/B test: harder tasks can get a higher effort.";
const SHADOW_NOTE: &str = "Shadow mode: Beaver shows no advice. The numbers show what the advice \
     would have been.";

const AB_NOTE: &str = "A/B test: the show arm sees one advice line for each session. The control \
     arm sees none. The numbers show what the advice would have been.";

/// The breakdown as indented JSON.
pub fn to_json(breakdown: &Breakdown) -> Result<String, serde_json::Error> {
    serde_json::to_string_pretty(breakdown)
}

/// The breakdown as a plain-text report.
pub fn to_text(breakdown: &Breakdown) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "agent: {}", breakdown.agent);
    let _ = writeln!(out, "user prompts: {}", breakdown.user_prompts);
    let loops = breakdown
        .failure_loops
        .map_or_else(|| NOT_AVAILABLE.to_owned(), |n| n.to_string());
    let _ = writeln!(out, "failure loops: {loops}");
    match &breakdown.detail {
        Some(detail) => parts(&mut out, detail),
        None => {
            let _ = writeln!(
                out,
                "large reads, repeated reads, images and documents, failure loop cost, turns, \
                 compaction: {NOT_AVAILABLE}"
            );
        }
    }
    if breakdown.entry_cap_reached {
        let _ = writeln!(
            out,
            "WARNING: the entry limit was reached. The numbers are too low."
        );
    }
    let _ = writeln!(out, "NOTE: {}", breakdown.note);
    out
}

fn parts(out: &mut String, detail: &Detail) {
    let _ = writeln!(
        out,
        "\n{:<28}{:>10}{:>16}{:>14}",
        "part", "count", "est. tokens", "est. cost"
    );
    let rows = [
        ("large reads (5000+ tokens)", &detail.large_reads),
        ("repeated reads", &detail.repeated_reads),
    ];
    for (name, row) in rows {
        content(out, name, row);
    }
    let media = &detail.images_and_documents;
    let count = media.images + media.documents;
    let _ = writeln!(
        out,
        "{:<28}{count:>10}{:>16}{:>14}",
        "images and documents",
        media.tokens,
        money(media.cost_usd)
    );
    let _ = writeln!(
        out,
        "  images: {}, documents: {}",
        media.images, media.documents
    );
    let failure = &detail.failure_loop;
    let _ = writeln!(
        out,
        "{:<28}{:>10}{:>16}{:>14}",
        "failure loop (requests)",
        failure.requests,
        "-",
        money(failure.cost_usd)
    );
    let _ = writeln!(
        out,
        "\n{:<28}{:>10}{:>10}{:>14}",
        "turn length", "turns", "requests", "cost"
    );
    for turn in &detail.turns {
        let _ = writeln!(
            out,
            "{:<28}{:>10}{:>10}{:>14}",
            turn.length,
            turn.turns,
            turn.requests,
            money(turn.cost_usd)
        );
    }
    let c = &detail.compaction;
    let _ = writeln!(
        out,
        "\ncompactions: {} (with token counts: {}), tokens before: {}, tokens after: {}",
        c.count, c.measured, c.tokens_before, c.tokens_after
    );
    match &detail.estimate_check {
        Some(check) => {
            let _ = writeln!(
                out,
                "checked: estimate / measured prompt growth = {:.2} ({} pairs of requests)",
                check.ratio, check.pairs
            );
        }
        None => {
            let _ = writeln!(out, "not checked: no measured prompt growth");
        }
    }
    if let Some(tasks) = &detail.tasks {
        task_lines(out, tasks);
    }
}

fn task_lines(out: &mut String, tasks: &TaskRow) {
    let _ = writeln!(
        out,
        "\ntasks (one session in one git repository, up to a commit of the repository)"
    );
    let _ = writeln!(
        out,
        "  passed (end with a commit): {}, cost: {}, median: {}, mean: {}",
        tasks.passed,
        money(tasks.passed_cost_usd),
        money(tasks.median_passed_cost_usd),
        money(tasks.mean_passed_cost_usd)
    );
    let _ = writeln!(
        out,
        "  no commit: {}, cost: {}",
        tasks.no_commit,
        money(tasks.no_commit_cost_usd)
    );
    let _ = writeln!(
        out,
        "rework signals: re-edits: {}, failure loops: {}, user interrupts: {}, revert or fix-up \
         commits: {}",
        tasks.re_edits, tasks.failure_loops, tasks.user_interrupts, tasks.revert_or_fixup_commits
    );
    let _ = writeln!(
        out,
        "  passed tasks with a rework signal: {}",
        tasks.passed_with_signal
    );
    let _ = writeln!(
        out,
        "repositories with git data: {}, working directories with no git data: {}",
        tasks.repos, tasks.cwds_without_git_data
    );
    effort_lines(out, &tasks.by_effort);
    shadow_lines(out, tasks.effort_shadow.as_ref(), tasks.effort_ab.is_some());
    if let Some(ab) = &tasks.effort_ab {
        ab_lines(out, ab);
    }
}

fn effort_lines(out: &mut String, rows: &[EffortRow]) {
    let _ = writeln!(
        out,
        "\n{:<10}{:>8}{:>11}{:>12}{:>12}{:>13}{:>16}",
        "effort", "passed", "no commit", "median", "mean", "with signal", "output tokens"
    );
    for row in rows {
        let share = row
            .passed_with_signal_share
            .map_or_else(|| "-".to_owned(), |share| format!("{:.0}%", share * 100.0));
        let output = row
            .mean_output_tokens
            .map_or_else(|| "-".to_owned(), |tokens| tokens.to_string());
        let _ = writeln!(
            out,
            "{:<10}{:>8}{:>11}{:>12}{:>12}{share:>13}{output:>16}",
            row.effort,
            row.passed,
            row.no_commit,
            money(row.median_passed_cost_usd),
            money(row.mean_passed_cost_usd)
        );
    }
    let _ = writeln!(
        out,
        "  median and mean: cost of a passed task. output tokens: mean of a passed task."
    );
    let _ = writeln!(out, "NOTE: {EFFORT_NOTE}");
}

fn shadow_lines(out: &mut String, shadow: Option<&ShadowRow>, is_ab: bool) {
    let Some(shadow) = shadow else {
        let _ = writeln!(out, "\neffort advice (shadow): {NOT_AVAILABLE}");
        return;
    };
    let _ = writeln!(
        out,
        "\neffort advice (shadow), passed tasks at a level that has a lower level"
    );
    let _ = writeln!(
        out,
        "{:<18}{:>8}{:>12}{:>13}",
        "advice", "passed", "median", "with signal"
    );
    for (name, group) in [("advised", &shadow.advised), ("none", &shadow.not_advised)] {
        shadow_group(out, name, group);
    }
    let _ = writeln!(
        out,
        "  advice followed: {} (advised tasks with a request at the advised level), shadow events: {}",
        shadow.advice_followed, shadow.events
    );
    let _ = writeln!(out, "NOTE: {}", if is_ab { AB_NOTE } else { SHADOW_NOTE });
}

fn ab_lines(out: &mut String, ab: &AbRow) {
    let _ = writeln!(out, "\neffort advice A/B test: {}", ab.result.name());
    let _ = writeln!(
        out,
        "{:<10}{:>10}{:>8}{:>12}{:>13}{:>8}{:>11}{:>10}",
        "arm", "sessions", "passed", "median", "with signal", "loops", "no commit", "followed"
    );
    for (name, arm) in [("show", &ab.show), ("control", &ab.control)] {
        ab_arm(out, name, arm);
    }
    let _ = writeln!(
        out,
        "NOTE: The result shows when each arm has {AB_MIN_PASSED} passed tasks, or {AB_MAX_DAYS} \
         days after the first A/B event. The test runs on your normal sessions."
    );
}

fn ab_arm(out: &mut String, name: &str, arm: &ArmNumbers) {
    let share = arm
        .rework_share
        .map_or_else(|| "-".to_owned(), |share| format!("{:.0}%", share * 100.0));
    let _ = writeln!(
        out,
        "{name:<10}{:>10}{:>8}{:>12}{share:>13}{:>8}{:>11}{:>10}",
        arm.sessions,
        arm.passed,
        money(arm.median_cost_usd),
        arm.failure_loops,
        arm.no_commit,
        arm.followed
    );
}

fn shadow_group(out: &mut String, name: &str, group: &ShadowGroup) {
    let share = group
        .rework_share
        .map_or_else(|| "-".to_owned(), |share| format!("{:.0}%", share * 100.0));
    let _ = writeln!(
        out,
        "{name:<18}{:>8}{:>12}{share:>13}",
        group.passed,
        money(group.median_cost_usd)
    );
}

fn content(out: &mut String, name: &str, row: &ContentRow) {
    let _ = writeln!(
        out,
        "{name:<28}{:>10}{:>16}{:>14}",
        row.count,
        row.tokens,
        money(row.cost_usd)
    );
}
