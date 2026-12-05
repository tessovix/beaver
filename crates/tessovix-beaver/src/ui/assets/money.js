// The Money view: what you used, what some sources saved, and the cost of your script.
// Names in the JSON come from files: put them in text nodes only.
"use strict";

const SAVED_NAMES = {
  prompt_cache: "Prompt cache (proxy)",
  free_and_local: "Free and local models",
  cheaper_provider: "Cheaper provider (proxy)",
  subscription: "Subscription",
  beaver_saver: "Beaver saver",
  subagent_shadow: "Subagent on a cheaper model (shadow)",
};
const SCRIPT_NAMES = {
  latin: "Latin (such as English)",
  vietnamese: "Vietnamese",
  cjk: "Chinese, Japanese, Korean",
  cyrillic: "Cyrillic",
  arabic: "Arabic",
  devanagari: "Devanagari",
  other: "Other",
  mixed: "Mixed",
};

// A value that Beaver cannot know is null. A saving can be negative.
function dollars(usd) {
  if (usd === null) return "unknown";
  return (usd < 0 ? "-" : "") + money(Math.abs(usd));
}

const moneyStatus = (text) => (byId("money-status").textContent = text);

function usedRows(report) {
  const row = (name, used) => [
    name,
    count(used.requests),
    money(used.cost_usd),
    count(used.unpriced_requests),
  ];
  const rows = [row("Proxy (requests to a provider)", report.proxy)];
  rows.push(row("Delegation", report.delegation));
  const logs = report.agent_logs;
  rows.push(
    logs
      ? ["Agent logs (list value)", "-", money(logs.cost_usd), count(logs.unpriced_requests)]
      : ["Agent logs (list value)", "-", "unknown", "-"],
  );
  return rows;
}

function showUsed(report) {
  table("money-used", ["Source", "Requests", "Cost", "Requests with no price"], usedRows(report));
}

function showSaved(report) {
  const rows = report.saved.map((saved) => [
    SAVED_NAMES[saved.source] ?? saved.source,
    dollars(saved.usd),
    saved.requests > 0 ? count(saved.requests) : "-",
    saved.note,
  ]);
  table("money-saved", ["Source", "Saved", "Requests", "What it is"], rows);
}

function showScripts(report) {
  const english = report.english_tokens_per_char;
  byId("money-english").textContent =
    english === null
      ? "The English rate is unknown: no request with Latin text is in this period."
      : `The English rate is ${english.toFixed(3)} prompt tokens for each character.`;
  const rows = report.scripts.map((row) => [
    SCRIPT_NAMES[row.script] ?? row.script,
    count(row.requests),
    row.tokens_per_char.toFixed(3),
    dollars(row.extra_cost_usd),
  ]);
  byId("money-scripts-section").hidden = rows.length === 0;
  table("money-scripts", ["Script", "Requests", "Tokens for each character", "Extra cost"], rows);
}

function fillMoneyForm(report) {
  const form = byId("money-settings").elements;
  const choice = form.reference_model;
  const none = element("option", "No reference model");
  none.value = "";
  const options = report.reference_models.map((name) => {
    const option = element("option", name);
    option.value = name;
    return option;
  });
  choice.replaceChildren(none, ...options);
  choice.value = report.reference_model ?? "";
  form.monthly_fee_usd.value = report.monthly_fee_usd ?? "";
}

// The number of the newest request. An older reply does not change the page.
let moneyNewest = 0;

async function loadMoney(refillForm) {
  if (!token) {
    moneyStatus(NO_TOKEN);
    return;
  }
  const number = ++moneyNewest;
  const days = new FormData(byId("money-filter")).get("days");
  moneyStatus("Reading the files…");
  try {
    const report = await api(`/api/money?${new URLSearchParams({ days })}`);
    if (number !== moneyNewest) return;
    showUsed(report);
    showSaved(report);
    showScripts(report);
    if (refillForm) fillMoneyForm(report);
    byId("money-body").hidden = false;
    moneyStatus("");
  } catch (error) {
    if (number !== moneyNewest) return;
    byId("money-body").hidden = true;
    moneyStatus(`Cannot show the numbers: ${error.message}`);
  }
}

byId("money-filter").addEventListener("change", () => loadMoney(false));

// The form changes the money values only: the page reads the other settings and sends them back.
byId("money-settings").addEventListener("submit", async (event) => {
  event.preventDefault();
  const form = event.target.elements;
  const fee = form.monthly_fee_usd.value.trim();
  const moneyValues = {
    reference_model: form.reference_model.value || null,
    monthly_fee_usd: fee === "" ? null : Number(fee),
  };
  moneyStatus("Saving…");
  try {
    const { settings } = await api("/api/settings");
    await api("/api/settings", { ...settings, money: moneyValues });
    await loadMoney(true);
    moneyStatus("Saved.");
  } catch (error) {
    moneyStatus(`Not saved: ${error.message}`);
  }
});

views.money = () => loadMoney(true);
