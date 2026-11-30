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

function agentButton(agent, label, remove, enabled) {
  const button = element("button", label);
  button.type = "button";
  button.disabled = !enabled;
  button.setAttribute("aria-label", `${label} ${agent.name}`);
  button.addEventListener("click", () => preview(agent, remove, button));
  return button;
}

function agentCard(agent) {
  const card = element("section", undefined, "card");
  const list = element("dl", undefined, "facts");
  const manual = agent.state === "manual";
  const rows = [
    ["State", STATE_TEXT[agent.state]],
    ["File", agent.path ?? "-"],
    ["Key", agent.key],
    [manual ? "Value to set" : "Value", agent.value ?? "none"],
  ];
  if (agent.reason) rows.push([manual ? "Note" : "Reason", agent.reason]);
  facts(list, rows);
  if (manual) {
    card.append(element("h3", agent.name), list, element("p", MANUAL_TEXT));
    return card;
  }
  const usable = agent.state !== "unavailable";
  const actions = element("div", undefined, "actions");
  actions.append(
    agentButton(agent, "Connect", false, usable && agent.state !== "connected"),
    agentButton(agent, "Remove", true, agent.state === "connected"),
  );
  card.append(element("h3", agent.name), list, actions);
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
    byId("agents").replaceChildren(...list.agents.map(agentCard));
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
