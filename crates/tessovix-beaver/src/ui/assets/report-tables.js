// The tables and the tiles of the overview. app.js holds the helpers that they use.
"use strict";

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
