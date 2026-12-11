// The startup, carry, session, tool, and notes parts of the overview.
"use strict";

// The first request of each session. The block stays hidden when the report has no startup, no
// unused MCP server, and no unused skill or agent. `textContent` shows the server names as text,
// never as markup.
function startup(report) {
  const s = report.startup;
  const unused = report.unused_mcp;
  byId("startup").hidden = !s && !unused && !report.unused_listings;
  unusedListings(report.unused_listings);
  byId("startup-mcp").textContent = unused
    ? `Configured MCP servers with no call in this period: ${unused.servers.join(", ")}`
    : "";
  byId("startup-mcp-note").textContent = unused ? unused.note : "";
  if (!s) {
    byId("startup-table").replaceChildren();
    byId("startup-note").textContent = "";
    return;
  }
  table(
    "startup-table",
    ["Measure", "Value"],
    [
      ["Sessions (skipped)", `${count(s.sessions)} (${count(s.skipped_sessions)})`],
      ["Prompt tokens, 10th percentile", count(s.p10_tokens)],
      ["Prompt tokens, median", count(s.median_tokens)],
      ["Prompt tokens, 90th percentile", count(s.p90_tokens)],
      ["Prompt tokens, largest", count(s.max_tokens)],
      ["Cost of the first requests", money(s.startup_cost_usd)],
      ["Prefix read again (estimate)", money(s.prefix_reread_usd_estimate)],
      ...(s.share_of_cost === undefined
        ? []
        : [["Share of the total cost (estimate)", percent(s.share_of_cost)]]),
    ],
  );
  byId("startup-note").textContent = s.note;
}

// The carry cost of tool results and the idle gaps. The block stays hidden with no data.
function carry(report) {
  const c = report.carry;
  const g = report.idle_gaps;
  byId("carry").hidden = !c && !g;
  table(
    "carry-table",
    ["Tool", "Calls", "Result tokens (estimate)", "Carry cost", "Share", "Requests carried"],
    (c ? c.rows : []).map((r) => [
      r.name,
      count(r.calls),
      count(r.result_tokens),
      money(r.carry_cost_usd),
      percent(r.share),
      r.mean_remaining_requests.toFixed(1),
    ]),
  );
  byId("carry-note").textContent = c ? c.note : "";
  const b = c && c.bash_programs;
  byId("bash-programs").hidden = !b;
  table(
    "bash-table",
    ["Program", "Calls", "Result tokens (estimate)", "Results over 2,000 tokens", "Carry cost"],
    (b ? b.rows : []).map((r) => [
      r.name,
      count(r.calls),
      count(r.result_tokens),
      count(r.large_results),
      money(r.carry_cost_usd),
    ]),
  );
  byId("bash-note").textContent = b ? b.note : "";
  table(
    "gaps-table",
    ["Gap", "Cold restarts", "Extra cost", "Share of the total cost"],
    (g ? g.bands : []).map((b) => [
      b.band,
      count(b.restarts),
      money(b.extra_usd),
      percent(b.share_of_cost),
    ]),
  );
  byId("gaps-note").textContent = g ? g.note : "";
}

function sessions(report) {
  showSection("sessions", report.top_sessions);
  table(
    "sessions",
    ["Session", "Requests", "Prompts", "Prompt tokens per request", "Cache hit", "Cost"],
    report.top_sessions.map((s) => [
      s.session,
      count(s.requests),
      count(s.prompts),
      count(s.mean_prompt_tokens),
      percent(s.cache_hit_share),
      money(s.cost_usd),
    ]),
  );
}

function errorCell(tool) {
  if (tool.calls === 0) return element("td", "-");
  const share = tool.errors / tool.calls;
  const often = tool.errors > 0 && share >= FREQUENT_ERROR_SHARE;
  return element("td", often ? `⚠ ${percent(share)}` : percent(share), often ? "flag" : "");
}

function tools(report) {
  showSection("tools", report.tools);
  table(
    "tools",
    ["Tool", "Calls", "Errors", "Error share", "Result tokens (estimate)"],
    report.tools.map((t) => [
      t.name,
      count(t.calls),
      count(t.errors),
      errorCell(t),
      count(t.est_result_tokens),
    ]),
  );
}

// The same notes as the text report of `beaver meter`.
function notes(report, project) {
  const list = [[report.note], [`Files read: ${count(report.files_read)}.`]];
  const add = (show, text, important) => show && list.push([text, important]);
  add(report.entry_cap_reached, "The entry limit was reached. The numbers are too low.", true);
  add(
    report.unreadable_files > 0,
    `Unreadable files or directories: ${count(report.unreadable_files)}.`,
    true,
  );
  add(
    report.saved_only_requests > 0,
    `Requests in saved hours (their logs are gone or changed): ` +
      `${count(report.saved_only_requests ?? 0)}. The other numbers come from the logs only.`,
  );
  add(project, "With a project filter, the weekday and hour numbers have no saved hours.");
  add(report.history_note, report.history_note, true);
  add(report.skipped_lines > 0, `Skipped lines: ${count(report.skipped_lines)}.`);
  add(
    report.unpriced_models.length > 0,
    `Models with no price: ${report.unpriced_models.join(", ")}.`,
    true,
  );
  add(report.seller_note, report.seller_note);
  add(
    report.non_standard_speed_requests > 0,
    `Requests with a non-standard speed: ${count(report.non_standard_speed_requests)}. ` +
      "Their price can be higher.",
  );
  add(
    report.multi_iteration_requests > 0,
    `Requests with more than 1 iteration: ${count(report.multi_iteration_requests)}. ` +
      "The meter uses the top level counters.",
  );
  byId("notes").replaceChildren(
    ...list.map(([text, important]) => element("li", text, important ? "flag" : "")),
  );
}
