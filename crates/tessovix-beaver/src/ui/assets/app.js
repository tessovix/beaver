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
