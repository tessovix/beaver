// The Breakdown view: parts of the cost. The parts overlap, so this view shows no total.
// Text goes in text nodes only.
"use strict";

const NOT_AVAILABLE = "not available";

// A value that Beaver cannot know is null.
const costText = (usd) => (usd === null ? "unknown" : money(usd));

const breakdownStatus = (text) => (byId("breakdown-status").textContent = text);

function partRows(detail) {
  const media = detail.images_and_documents;
  return [
    ["Large reads (5,000 tokens or more)", count(detail.large_reads.count), count(detail.large_reads.tokens), costText(detail.large_reads.cost_usd)],
    ["Repeated reads", count(detail.repeated_reads.count), count(detail.repeated_reads.tokens), costText(detail.repeated_reads.cost_usd)],
    [
      `Images and documents (${count(media.images)} images, ${count(media.documents)} documents)`,
      count(media.images + media.documents),
      count(media.tokens),
      costText(media.cost_usd),
    ],
    ["Failure loop (requests)", count(detail.failure_loop.requests), "-", costText(detail.failure_loop.cost_usd)],
  ];
}

function showParts(report) {
  const headers = ["Part", "Count", "Estimated tokens", "Estimated cost"];
  const detail = report.detail;
  const rows = detail
    ? partRows(detail)
    : ["Large reads", "Repeated reads", "Images and documents"].map((name) => [name, NOT_AVAILABLE, "-", "-"]);
  const loops = report.failure_loops === null ? NOT_AVAILABLE : count(report.failure_loops);
  if (!detail) rows.push(["Failure loop cost", NOT_AVAILABLE, "-", "-"]);
  rows.push(["Failure loops (3 failed results in a row)", loops, "-", "-"]);
  table("breakdown-parts", headers, rows);
  const check = detail?.estimate_check;
  byId("breakdown-check").textContent = !detail
    ? ""
    : check
      ? `Checked: the estimate is ${check.ratio.toFixed(2)} times the measured growth of the prompt (${count(check.pairs)} pairs of requests).`
      : "Not checked: no measured growth of the prompt.";
}

function showTurns(report) {
  const turns = report.detail?.turns;
  byId("breakdown-turns").replaceChildren();
  if (!turns) {
    byId("breakdown-turns").append(element("caption", `Turns: ${NOT_AVAILABLE}`));
    return;
  }
  table(
    "breakdown-turns",
    ["Turn length", "Turns", "Requests", "Cost"],
    turns.map((row) => [row.length, count(row.turns), count(row.requests), costText(row.cost_usd)]),
  );
}

function showCompaction(report) {
  const compaction = report.detail?.compaction;
  byId("breakdown-compaction").textContent = !compaction
    ? `Compaction: ${NOT_AVAILABLE}`
    : `Compactions: ${count(compaction.count)}. With token counts: ${count(compaction.measured)}. ` +
      `Tokens before: ${count(compaction.tokens_before)}. Tokens after: ${count(compaction.tokens_after)}.`;
}

function showTasks(report) {
  const tasks = report.detail?.tasks;
  const rows = !tasks
    ? [["Tasks", NOT_AVAILABLE]]
    : [
        ["Passed tasks (end with a commit)", count(tasks.passed)],
        ["Cost of passed tasks", costText(tasks.passed_cost_usd)],
        ["Median / mean cost of a passed task", `${costText(tasks.median_passed_cost_usd)} / ${costText(tasks.mean_passed_cost_usd)}`],
        ["Tasks with no commit", `${count(tasks.no_commit)} (${costText(tasks.no_commit_cost_usd)})`],
        ["Re-edits of a file from a commit of the last 24 h", count(tasks.re_edits)],
        ["Failure loops in tasks", count(tasks.failure_loops)],
        ["User interrupts", count(tasks.user_interrupts)],
        ["Revert or fix-up commits", count(tasks.revert_or_fixup_commits)],
        ["Passed tasks with a rework signal", count(tasks.passed_with_signal)],
        ["Repositories / directories with no git data", `${count(tasks.repos)} / ${count(tasks.cwds_without_git_data)}`],
      ];
  table("breakdown-tasks", ["Task number", "Value"], rows);
}

function showEffort(report) {
  const rows = report.detail?.tasks?.by_effort;
  const headers = ["Effort", "Passed tasks", "No-commit tasks", "Median / mean cost of a passed task", "Passed tasks with a rework signal", "Output tokens of a passed task (mean)"];
  const lines = !rows
    ? [["Effort levels", NOT_AVAILABLE, "-", "-", "-", "-"]]
    : rows.map((row) => [
        row.effort,
        count(row.passed),
        count(row.no_commit),
        row.passed === 0 ? "-" : `${costText(row.median_passed_cost_usd)} / ${costText(row.mean_passed_cost_usd)}`,
        row.passed_with_signal_share === null ? "-" : percent(row.passed_with_signal_share),
        row.mean_output_tokens === null ? "-" : count(row.mean_output_tokens),
      ]);
  table("breakdown-effort", headers, lines);
}

// The text of each reason for no advice. An unknown reason shows its name.
const NO_ADVICE_TEXT = {
  no_effort: "no effort level in the chat",
  already_lowest: "already the lowest level",
  no_stats: "no numbers for this level",
  old_stats: "numbers older than 7 days",
  few_current_tasks: "too few tasks at this level",
  no_cost: "no price",
  small_saving: "small saving",
  more_rework: "more rework at the lower level",
};

// Counts such as "medium ×2, low ×1", or "none".
const outcomeText = (counts, text = {}) => {
  const parts = Object.entries(counts).map(([name, n]) => `${text[name] ?? name} ×${count(n)}`);
  return parts.length === 0 ? "none" : parts.join(", ");
};

const shadowSummaryText = (summary) => {
  const untested = summary.untested ? ` (untested ×${count(summary.untested)})` : "";
  const advice = `${outcomeText(summary.advised)}${untested}`;
  return `Shadow outcomes: ${count(summary.total)} events — advice: ${advice} — no advice: ${outcomeText(summary.no_advice, NO_ADVICE_TEXT)}`;
};

function showEffortShadow(report) {
  const shadow = report.detail?.tasks?.effort_shadow;
  const headers = ["Advice (shadow)", "Passed tasks at a level that has a lower level", "Median cost of a passed task", "Passed tasks with a rework signal"];
  const group = (name, row) => [
    name,
    count(row.passed),
    row.passed === 0 ? "-" : costText(row.median_cost_usd),
    row.rework_share === null ? "-" : percent(row.rework_share),
  ];
  const lines = !shadow
    ? [["Effort advice", NOT_AVAILABLE, "-", "-"]]
    : [
        group("advised", shadow.advised),
        group("none", shadow.not_advised),
        ["Advice followed (a request at the advised level)", count(shadow.advice_followed), "-", "-"],
        ["Shadow events", count(shadow.events), "-", "-"],
      ];
  table("breakdown-shadow", headers, lines);
  byId("breakdown-shadow-summary").textContent = shadow ? shadowSummaryText(shadow.shadow_summary) : "";
}

const SHADOW_NOTE = "Shadow mode: Beaver shows no advice. The numbers show what the advice would have been. A task gets the advice of its first prompt.";
const AB_NOTE = "A/B test: the show arm sees one advice line for each session. The control arm sees none. The numbers show what the advice would have been. A task gets the advice of its first prompt.";

// The text of each result of the A/B test.
const AB_RESULT_TEXT = {
  running: "running",
  cheaper: "cheaper: the show arm costs less with no more rework",
  no_saving: "no saving",
};

function showEffortAb(report) {
  const ab = report.detail?.tasks?.effort_ab;
  byId("breakdown-shadow-note").textContent = ab ? AB_NOTE : SHADOW_NOTE;
  byId("breakdown-ab").replaceChildren();
  byId("breakdown-ab-note").textContent = "";
  if (!ab) return;
  const headers = ["Arm", "Sessions", "Passed tasks", "Median cost of a passed task", "Passed tasks with a rework signal", "Failure loops", "Tasks with no commit", "Advice followed"];
  const arm = (name, row) => [
    name,
    count(row.sessions),
    count(row.passed),
    row.passed === 0 ? "-" : costText(row.median_cost_usd),
    row.rework_share === null ? "-" : percent(row.rework_share),
    count(row.failure_loops),
    count(row.no_commit),
    count(row.followed),
  ];
  table("breakdown-ab", headers, [arm("show", ab.show), arm("control", ab.control)]);
  byId("breakdown-ab-note").textContent = `A/B test of the effort advice: ${AB_RESULT_TEXT[ab.result] ?? ab.result}. The result shows when each arm has ${count(ab.min_passed)} passed tasks, or ${count(ab.max_days)} days after the first A/B event.`;
}

// The number of the newest request. An older reply does not change the page.
let breakdownNewest = 0;

async function loadBreakdown() {
  if (!token) return;
  const number = ++breakdownNewest;
  const days = new FormData(byId("breakdown-filter")).get("days");
  breakdownStatus("Reading the files…");
  try {
    const report = await api(`/api/breakdown?${new URLSearchParams({ days })}`);
    if (number !== breakdownNewest) return;
    showParts(report);
    showTurns(report);
    showCompaction(report);
    showTasks(report);
    showEffort(report);
    showEffortShadow(report);
    showEffortAb(report);
    const note = report.entry_cap_reached ? `WARNING: the entry limit was reached. ${report.note}` : report.note;
    byId("breakdown-note").textContent = note;
    byId("breakdown-body").hidden = false;
    breakdownStatus("");
  } catch (error) {
    if (number !== breakdownNewest) return;
    byId("breakdown-body").hidden = true;
    breakdownStatus(`Cannot show the numbers: ${error.message}`);
  }
}

byId("breakdown-filter").addEventListener("change", loadBreakdown);

views.breakdown = loadBreakdown;
