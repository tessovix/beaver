// The page of Beaver: the shared parts and the overview of the meter report.
// Names in the JSON come from log files and config files: put them in text nodes only.
"use strict";

// A tool with this share of failed calls gets a mark.
const FREQUENT_ERROR_SHARE = 0.1;

const byId = (id) => document.getElementById(id);
const count = (n) => n.toLocaleString("en-US");
const percent = (share) => `${(100 * share).toFixed(1)}%`;

// A cost is null when no price is known.
function money(usd) {
  if (usd === null) return "-";
  const digits = usd !== 0 && Math.abs(usd) < 1 ? 4 : 2;
  return `$${usd.toLocaleString("en-US", {
    minimumFractionDigits: digits,
    maximumFractionDigits: digits,
  })}`;
}

function element(tag, text, className) {
  const node = document.createElement(tag);
  if (text !== undefined) node.textContent = text;
  if (className) node.className = className;
  return node;
}

// The token of this run comes in the address fragment. It stays in this tab only.
const TOKEN_KEY = "beaver-token";
const hashToken = () => new URLSearchParams(location.hash.slice(1)).get("token");
const cleanAddress = () => history.replaceState(null, "", location.pathname + location.search);

function takeToken() {
  const given = hashToken();
  if (given) cleanAddress();
  try {
    if (given) sessionStorage.setItem(TOKEN_KEY, given);
    return given || sessionStorage.getItem(TOKEN_KEY);
  } catch {
    // The browser blocks the storage: the token stays until the next load.
    return given;
  }
}

const token = takeToken();
// A page with no token cannot call a protected route: the views show one card instead.
byId("no-token").hidden = Boolean(token);
window.addEventListener("hashchange", () => {
  const given = hashToken();
  // The new load reads the new token from the address.
  if (given && given !== token) location.reload();
  else if (given) cleanAddress();
});

// A request with the token. A `body` makes it a POST. Do not set `mode`: with the default mode,
// the browser sends the origin of the page, which the server checks.
async function api(path, body) {
  if (!token) throw new Error("no token");
  const options = { headers: { "x-beaver-token": token } };
  if (body !== undefined) {
    options.method = "POST";
    options.headers["content-type"] = "application/json";
    options.body = JSON.stringify(body);
  }
  const response = await fetch(path, options);
  const reply = await response.json();
  if (!response.ok) {
    const error = new Error(reply.error.message);
    error.status = response.status;
    throw error;
  }
  return reply;
}

const views = {}; // Each view file adds the function that loads its view.

// A bar from 0 to 1 with its value after it.
function bar(part, label) {
  const cell = element("td", undefined, "bar");
  const track = element("div", undefined, "track");
  const fill = element("i");
  fill.setAttribute("aria-hidden", "true");
  fill.style.setProperty("--part", String(part));
  track.append(fill, element("span", label));
  cell.append(track);
  return cell;
}

// Each row is a list of cells. A cell is a text or a `td` node. The first cell names the row.
function table(id, headers, rows) {
  const head = element("tr");
  for (const title of headers) {
    const cell = element("th", title);
    cell.scope = "col";
    head.append(cell);
  }
  const body = element("tbody");
  for (const [name, ...cells] of rows) {
    const row = element("tr");
    const title = element("th", name);
    title.scope = "row";
    row.append(title);
    for (const cell of cells) {
      row.append(cell instanceof Node ? cell : element("td", cell));
    }
    body.append(row);
  }
  const thead = element("thead");
  thead.append(head);
  byId(id).replaceChildren(thead, body);
}

// A section of a table with no rows stays hidden: the logs of an agent can lack that data.
function showSection(id, rows) {
  byId(id).closest("section").hidden = rows.length === 0;
}

function tiles(report) {
  const totals = report.totals;
  const items = [
    ["Cost at list price", money(totals.cost_usd)],
    ["Cache hit share", percent(report.cache_hit_share)],
    ["Requests", count(totals.requests)],
    ["Sessions", count(totals.sessions)],
    ["User prompts", count(totals.user_prompts)],
    ["Failure loops", count(report.failure_loops)],
  ];
  byId("tiles").replaceChildren(
    ...items.map(([label, value]) => {
      const tile = element("div");
      tile.append(element("dt", label), element("dd", value));
      return tile;
    }),
  );
}

function tokenTypes(report) {
  table(
    "types",
    ["Token type", "Tokens", "Token share", "Cost", "Cost share"],
    report.token_types.map((t) => [
      t.name,
      count(t.tokens),
      percent(t.token_share),
      money(t.cost_usd),
      bar(t.cost_share, percent(t.cost_share)),
    ]),
  );
}

function models(report) {
  showSection("models", report.models);
  const largest = Math.max(0, ...report.models.map((m) => m.cost_usd ?? 0));
  table(
    "models",
    ["Model", "Requests", "Tokens", "Cache hit", "Cost"],
    report.models.map((m) => [
      m.model,
      count(m.requests),
      count(m.tokens),
      percent(m.cache_hit_share),
      bar(largest > 0 ? (m.cost_usd ?? 0) / largest : 0, money(m.cost_usd)),
    ]),
  );
}

function sources(report) {
  const sides = [["main", report.main], ["subagents", report.subagents]];
  table(
    "sources",
    ["Source", "Requests", "Tokens", "Cache hit", "Cost"],
    sides.map(([name, g]) => [
      name,
      count(g.requests),
      count(g.tokens),
      percent(g.cache_hit_share),
      money(g.cost_usd),
    ]),
  );
}

// The skills and agents that each request lists and no line uses. `table` and `textContent` show
// the names as text, never as markup.
function unusedListings(listings) {
  byId("startup-listings").textContent = listings
    ? "Skills and agents listed in each request but not used in this period (estimate):"
    : "";
  table(
    "startup-listings-table",
    ["Group", "Skills (used)", "Agents (used)", "Unused tokens (estimate)", "Largest unused"],
    (listings ? listings.groups : []).map((g) => [
      g.name,
      `${count(g.skills)} (${count(g.skills_used)})`,
      `${count(g.agents)} (${count(g.agents_used)})`,
      count(g.unused_tokens),
      g.largest_unused.join(", "),
    ]),
  );
  if (!listings) {
    byId("startup-listings-table").replaceChildren();
    byId("startup-listings-note").textContent = "";
    return;
  }
  const share = listings.share_of_median_first_prompt;
  const total = `Total unused: ${count(listings.unused_tokens)} tokens in each request`;
  byId("startup-listings-note").textContent =
    (share === undefined ? `${total}. ` : `${total}, ${percent(share)} of the median first prompt. `) +
    listings.note;
}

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

// `project` is the filter of the report.
function render(report, project) {
  for (const part of [tiles, tokenTypes, models, startup, carry, sources, sessions, tools, heatmap, notes]) {
    part(report, project);
  }
}

// The number of the newest request. An older reply does not change the page.
let newest = 0;

async function load() {
  const number = ++newest;
  const form = new FormData(byId("filter"));
  const query = new URLSearchParams({ days: form.get("days"), agent: form.get("agent") });
  const project = form.get("project").trim();
  if (project) query.set("project", project);

  const status = byId("status");
  const view = byId("report");
  status.textContent = "Reading the logs…";
  view.setAttribute("aria-busy", "true");
  try {
    const response = await fetch(`/api/summary?${query}`);
    const body = await response.json();
    if (number !== newest) return;
    // The agent has no log location on this machine: the message says it in full.
    if (response.status === 404) {
      status.textContent = body.error.message;
      view.hidden = true;
      view.removeAttribute("aria-busy");
      return;
    }
    if (!response.ok) throw new Error(body.error.message);
    render(body, project);
    // Saved hours show also when no log holds a request.
    const empty =
      body.totals.requests === 0 && body.totals.user_prompts === 0 && body.hours.length === 0;
    status.textContent = empty ? "No requests match this period and project." : "";
    view.hidden = empty;
  } catch (error) {
    if (number !== newest) return;
    status.textContent = `Cannot show the report: ${error.message}. Does Beaver run?`;
    view.hidden = true;
  }
  view.removeAttribute("aria-busy");
}

byId("filter").addEventListener("submit", (event) => {
  event.preventDefault();
  load();
});
byId("filter").addEventListener("change", (event) => {
  if (event.target.name === "days" || event.target.name === "agent") load();
});
views.overview = load;
