// The Home view: two tracks (delegation and proxy), and the numbers of the last 30 days.
// Names in the JSON come from files: put them in text nodes only.
"use strict";

const HOME_DAYS = 30;
const PLUGIN_COMMANDS = [
  "claude plugin marketplace add tessovix/beaver",
  "claude plugin install beaver@tessovix",
];
const DELEGATE_STEPS = [
  ["Add a provider", "Save the address and the key of a provider.", "providers", "Open Providers"],
  ["Allow delegation", "Tell Beaver that Claude can give tasks to a provider.", "providers",
    "Open Providers"],
  ["Install the Claude Code plugin", "Run these two commands in a terminal.", null, null],
];
const HOME_STEPS = [
  ["Add a provider", "Save the address and the key of a provider.", "providers", "Open Providers"],
  ["Make a Beaver key", "Your agent uses this key for the proxy.", "key", "Go to Connect"],
  ["Connect an agent", "Beaver writes the proxy address in the file of the agent.", "agents",
    "Open Agents"],
];

const homeStatus = (text) => (byId("home-status").textContent = text);

// The two install commands, each with a Copy button.
function installCommands() {
  const list = element("ul", undefined, "rows install-commands");
  for (const command of PLUGIN_COMMANDS) {
    const row = element("li", undefined, "row");
    row.append(element("code", command), copyControl(command, command));
    list.append(row);
  }
  return list;
}

function stepItem([title, hint, view, label], done) {
  const item = element("li", undefined, done ? "step done" : "step");
  const mark = element("span", done ? "Done" : "To do", done ? "mark ok" : "mark");
  const text = element("div");
  text.append(element("strong", title), element("p", hint, "hint"));
  if (!view && !done) {
    text.append(installCommands(), element("p", "Restart Claude Code after the install.", "hint"));
  }
  item.append(mark, text);
  if (view && !done) {
    const open = element("button", label);
    open.type = "button";
    open.setAttribute("aria-label", `${label} for the step: ${title}`);
    open.addEventListener("click", () => {
      if (view === "key") byId("home-key-button")?.focus();
      else showView(view);
    });
    item.append(open);
  }
  return item;
}

function addressRow(label, value) {
  const row = element("li", undefined, "row");
  row.append(element("span", label), element("code", value), copyControl(value, label));
  return row;
}

// The new key stays in this variable until the next load of the view.
let homeKeyShown = null;
// The last data of the steps, to draw them again after a new key.
let homeData = null;

function keyButton(label, primary) {
  const node = element("button", label, primary ? "primary" : "");
  node.type = "button";
  node.id = "home-key-button";
  node.addEventListener("click", makeBeaverKey);
  return node;
}

// Beaver keeps no clear key: the page shows a new key one time.
function apiKeyRow() {
  const row = element("li", undefined, "row");
  row.append(element("span", "API key"));
  if (homeKeyShown) {
    row.append(
      element("code", homeKeyShown),
      copyControl(homeKeyShown, "the Beaver key"),
      element("p", "Shown one time when you make it. Copy it now.", "hint"),
      keyButton("Make a new key", false),
    );
  } else if (homeData?.providers.beaver_key) {
    row.append(element("span", "A Beaver key exists."), keyButton("Make a new key", false));
  } else {
    row.append(
      keyButton("Make a Beaver key", true),
      element("p", "Beaver shows the key one time, when you make it.", "hint"),
    );
  }
  return row;
}

async function makeBeaverKey() {
  if (homeData?.providers.beaver_key && !confirm("Make a new Beaver key? The old key stops.")) {
    return;
  }
  homeStatus("");
  try {
    const { key } = await api("/api/providers/beaver-key", {});
    homeKeyShown = key;
    homeData.providers.beaver_key = true;
    showSteps(homeData.providers, homeData.agents);
    homeStatus("A new Beaver key is ready. Copy it now.");
  } catch (error) {
    homeStatus(`No new key: ${error.message}`);
  }
}

// The base address of the format. OpenAI agents use /v1. Anthropic agents use the bare address.
function showConnect(url, format) {
  byId("home-connect").hidden = !url;
  for (const tab of document.querySelectorAll("[data-format]")) {
    tab.setAttribute("aria-pressed", String(tab.dataset.format === format));
  }
  if (!url) return;
  const base = format === "openai" ? `${url}/v1` : url;
  byId("home-rows").replaceChildren(addressRow("Base URL", base), apiKeyRow());
}

let homeUrl = null;
let homeFormat = "openai";
for (const tab of document.querySelectorAll("[data-format]")) {
  tab.addEventListener("click", () => {
    homeFormat = tab.dataset.format;
    showConnect(homeUrl, homeFormat);
  });
}

function showSteps(providers, agents) {
  homeData = { providers, agents };
  const done = [
    providers.providers.length > 0,
    providers.beaver_key,
    agents.agents.some((agent) => agent.state === "connected"),
  ];
  const delegateDone = [
    providers.providers.length > 0,
    providers.providers.some((provider) => provider.delegate),
    providers.plugin_enabled === true,
  ];
  byId("home-steps").replaceChildren(
    ...DELEGATE_STEPS.map((step, i) => stepItem(step, delegateDone[i])),
  );
  byId("home-proxy-steps").replaceChildren(
    ...HOME_STEPS.map((step, i) => stepItem(step, done[i])),
  );
  byId("home-steps-section").hidden = false;
  homeUrl = providers.proxy_url;
  showConnect(homeUrl, homeFormat);
}

// The rate of the proxy: requests with a status below 400. It needs requests to rate.
function successTile(moneyReport) {
  const proxy = moneyReport?.proxy;
  if (!proxy) return ["Success rate", "-", ["No data"]];
  if (proxy.requests === 0) return ["Success rate", "-", ["no request yet"]];
  const failed = proxy.failed ?? 0;
  const rate = percent((proxy.requests - failed) / proxy.requests);
  return ["Success rate", rate, [`${count(failed)} failed of ${count(proxy.requests)}`]];
}

function showKpi(summary, moneyReport, providers) {
  const proxy = moneyReport?.proxy;
  const items = [
    successTile(moneyReport),
    ["Providers saved", providers ? count(providers.providers.length) : "-", ["in Providers"]],
    ["Requests", proxy ? count(proxy.requests) : "-",
      ["through Beaver", summary ? `agent logs: ${count(summary.totals.requests)}` : "agent logs: -"]],
    ["Cost", summary ? money(summary.totals.cost_usd) : "-",
      [proxy ? `proxy: ${money(proxy.cost_usd)}` : "at list price"]],
  ];
  byId("home-kpi").replaceChildren(
    ...items.map(([label, value, notes]) => {
      const tile = element("div");
      tile.append(element("dt", label), element("dd", value), ...notes.map((n) => element("p", n, "hint")));
      return tile;
    }),
  );
}

// The question about the usage report. The card shows only while the user must answer. Only
// textContent sets the text: the report is data, not markup.
const CONSENT_NOTE = "Nothing is sent unless you answer Yes. You can change it in Settings.";

async function loadConsent() {
  const card = byId("home-consent");
  card.hidden = true;
  if (!token) return;
  try {
    const report = await api("/api/telemetry");
    byId("home-consent-text").textContent = report.summary;
    byId("home-consent-note").textContent = CONSENT_NOTE;
    byId("home-consent-payload").hidden = true;
    card.hidden = !report.question_due;
  } catch (error) {
    // A failed read keeps the card hidden: Beaver does not ask without the text.
    card.hidden = true;
  }
}

async function answerConsent(answer) {
  const buttons = ["home-consent-yes", "home-consent-no"].map(byId);
  buttons.forEach((button) => (button.disabled = true));
  try {
    await api("/api/telemetry", { answer });
    byId("home-consent").hidden = true;
  } catch (error) {
    byId("home-consent-note").textContent = `Not saved: ${error.message}`;
  }
  buttons.forEach((button) => (button.disabled = false));
}

byId("home-consent-yes").addEventListener("click", () => answerConsent("yes"));
byId("home-consent-no").addEventListener("click", () => answerConsent("no"));
byId("home-consent-show").addEventListener("click", async () => {
  const out = byId("home-consent-payload");
  try {
    out.textContent = JSON.stringify((await api("/api/telemetry")).payload, null, 2);
    out.hidden = false;
  } catch (error) {
    byId("home-consent-note").textContent = `Cannot show the report: ${error.message}`;
    out.hidden = true;
  }
});

// A new key must not stay in the hidden Home DOM when the user opens another view.
function forgetHomeKey() {
  homeKeyShown = null;
  byId("home-rows").replaceChildren();
}

// The number of the newest load. An older reply does not change the page.
let homeNewest = 0;

async function loadHome() {
  const number = ++homeNewest;
  homeStatus("");
  homeKeyShown = null;
  loadConsent();
  const days = `days=${HOME_DAYS}`;
  const [providers, agents, summary, moneyResult] = await Promise.allSettled([
    token ? api("/api/providers") : Promise.reject(new Error(NO_TOKEN)),
    token ? api("/api/agents") : Promise.reject(new Error(NO_TOKEN)),
    api(`/api/summary?${days}`),
    token ? api(`/api/money?${days}`) : Promise.reject(new Error(NO_TOKEN)),
  ]);
  if (number !== homeNewest) return;
  showKpi(summary.value, moneyResult.value, providers.value);
  const failed = [providers, agents].find((result) => result.status === "rejected");
  if (failed) {
    byId("home-steps-section").hidden = true;
    byId("home-connect").hidden = true;
    homeStatus(token ? `Cannot show the steps: ${failed.reason.message}` : NO_TOKEN);
    return;
  }
  showSteps(providers.value, agents.value);
}

views.home = loadHome;
