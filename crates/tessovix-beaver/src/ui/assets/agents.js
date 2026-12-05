// The view of the agents. A change shows first, and writes only after Confirm.
"use strict";

const STATE_TEXT = {
  connected: "Connected",
  not_connected: "Not connected",
  other: "The key has a different value",
  unavailable: "Unavailable",
  manual: "Change this file on the host",
};
const MANUAL_TEXT =
  "Beaver in a container cannot change this file. On the host, set this key to this value.";

const PLUGIN_HINT = "Claude subscription? Do not connect here. Use the plugin: see Home.";

// The change on the page that waits for Confirm.
let pending = null;
// The number of the newest preview request. An older reply does not change the page.
let newestPreview = 0;

const agentsStatus = (text) => (byId("agents-status").textContent = text);

// A list of names and values.
function facts(list, pairs) {
  list.replaceChildren(
    ...pairs.flatMap(([name, value]) => [element("dt", name), element("dd", value)]),
  );
}

function closePreview() {
  newestPreview += 1;
  pending = null;
  byId("preview").hidden = true;
}

const STATE_LEVEL = { connected: "chip ok", not_connected: "chip", other: "chip warn" };

// The Connect switch shows the state. A click opens the preview: only Confirm writes.
function connectSwitch(agent) {
  const connected = agent.state === "connected";
  const label = element("label", undefined, "toggle switch");
  const box = element("input");
  box.type = "checkbox";
  box.setAttribute("role", "switch");
  box.checked = connected;
  box.disabled = agent.state === "unavailable";
  box.setAttribute("aria-label", `Connect ${agent.name}`);
  box.addEventListener("change", () => {
    box.checked = connected;
    preview(agent, connected, box);
  });
  label.append(box, element("span", connected ? "Connected" : "Not connected"));
  return label;
}

// The value that Beaver sets: Codex needs the /v1 address. A manual agent shows the value.
function targetValue(agent, url) {
  if (agent.state === "manual") return agent.value;
  return agent.id === "codex" ? `${url}/v1` : url;
}

// The line to paste in the agent, as a name and a value.
function snippet(agent, value) {
  const wrap = element("div", undefined, "snippet");
  wrap.append(
    element("p", "Paste this in your agent:", "hint"),
    element("code", `${agent.key} = ${value}`),
    copyControl(`${agent.key} = ${value}`, `the line for ${agent.name}`),
  );
  return wrap;
}

function agentCard(agent, url) {
  const card = element("section", undefined, "card");
  const list = element("dl", undefined, "facts");
  const manual = agent.state === "manual";
  const rows = [
    ["File", agent.path ?? "-"],
    ["Key", agent.key],
    [manual ? "Value to set" : "Value", agent.value ?? "none"],
  ];
  if (agent.reason) rows.push([manual ? "Note" : "Reason", agent.reason]);
  facts(list, rows);
  const details = element("details");
  details.append(element("summary", "Details"), list);
  card.append(element("h3", agent.name));
  // The switch text says "Connected" or "Not connected". Other states need a chip.
  if (!["connected", "not_connected"].includes(agent.state)) {
    card.append(element("p", STATE_TEXT[agent.state], STATE_LEVEL[agent.state] ?? "chip"));
  }
  if (agent.id === "claude-code") card.append(element("p", PLUGIN_HINT, "hint"));
  const value = targetValue(agent, url);
  if (value) card.append(snippet(agent, value));
  if (manual) {
    card.append(element("p", MANUAL_TEXT), details);
    return card;
  }
  const actions = element("div", undefined, "actions");
  actions.append(connectSwitch(agent));
  card.append(actions, details);
  return card;
}

async function loadAgents() {
  closePreview();
  if (!token) {
    agentsStatus(NO_TOKEN);
    return;
  }
  try {
    const list = await api("/api/agents");
    byId("agents-url").textContent = `A connected agent uses ${list.url}`;
    byId("agents").replaceChildren(...list.agents.map((agent) => agentCard(agent, list.url)));
  } catch (error) {
    byId("agents-url").textContent = "";
    byId("agents").replaceChildren();
    agentsStatus(`Cannot show the agents: ${error.message}`);
  }
}

async function preview(agent, remove, trigger) {
  closePreview();
  const number = newestPreview;
  agentsStatus("");
  try {
    const plan = await api("/api/agents/preview", { agent: agent.id, remove });
    if (number !== newestPreview) return;
    const { before, after } = plan;
    pending = { agent: agent.id, remove, before, after, trigger };
    byId("preview-title").textContent = `${remove ? "Remove" : "Connect"} ${agent.name}`;
    facts(byId("preview-change"), [
      ["File", plan.path],
      ["Key", plan.key],
      ["Old value", plan.before ?? "none"],
      ["New value", plan.changes ? (plan.after ?? "none") : (plan.before ?? "none")],
      ["Backup", plan.backup ?? "no new backup"],
    ]);
    let note = "Confirm writes this change. Beaver changes no other value.";
    if (plan.creates_file) note = "Confirm makes this file.";
    if (!plan.changes) note = "Nothing changes in this file.";
    byId("preview-note").textContent = note;
    byId("preview-confirm").hidden = !plan.changes;
    byId("preview-confirm").disabled = false;
    byId("preview").hidden = false;
    byId("preview-title").focus();
  } catch (error) {
    if (number !== newestPreview) return;
    agentsStatus(`Cannot show the change: ${error.message}`);
  }
}

byId("preview-cancel").addEventListener("click", () => {
  const trigger = pending?.trigger;
  closePreview();
  trigger?.focus();
});

byId("preview-confirm").addEventListener("click", async () => {
  if (!pending) return;
  const { agent, remove, before, after } = pending;
  byId("preview-confirm").disabled = true;
  let result;
  try {
    const change = { agent, remove, before, after };
    result = (await api("/api/agents/apply", change)).message;
  } catch (error) {
    result = `Beaver did not write the change: ${error.message}`;
  }
  agentsStatus(result);
  await loadAgents();
  byId("agents-status").focus();
});

views.agents = () => {
  agentsStatus("");
  loadAgents();
};
