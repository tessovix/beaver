// The add panel: one step adds a provider, saves its key, checks the key, and selects it.
// Names and addresses come from a file or from the catalog: put them in text nodes only.
// WARNING: The key stays in the field only. The code clears it before the first request.
"use strict";

// Official pages where a user makes a key. Add a link only if the lead checked it.
// A row of the catalog table can give its own link in `key_url`.
const KEY_LINKS = { OpenRouter: "https://openrouter.ai/keys" };
const OTHER_CHOICE = { name: "Other address", base_url: "", messages_auth: "x-api-key" };
// The proxy reloads its config every 2 s. The wait makes the first request work.
const SETTLE_MS = 2500;
const AUTO_SELECT = [["chat", "Chat completions"], ["messages", "Messages"]];
const REFUSED = "The provider refused the key.";
const REFUSED_STATUS = /status 40[13]\b/;

// The item that the user pressed. `null` until the first fill.
let choice = null;
let isAdding = false;

const addStatus = (text) => (byId("add-status").textContent = text);
const addFields = () => byId("add-provider").elements;
const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

// The verdict of a model list: the key works, or the text of the reason.
function modelsVerdict(provider) {
  const models = provider?.models;
  if (!models) return { ok: false, text: "The check gave no model list." };
  if (models.error) {
    const refused = REFUSED_STATUS.test(models.error);
    return { ok: false, text: refused ? REFUSED : `The check failed: ${models.error}.` };
  }
  return { ok: true, text: `Key works, ${count(models.list.length)} models`, models };
}

// The choices in groups: the checked group first, then the unchecked group.
function choiceGroups() {
  const known = new Set(presets.map((preset) => preset.base_url));
  const suggested = catalogChoices.filter((item) => !known.has(item.base_url));
  const unchecked = suggested.filter((item) => !item.reviewed);
  const checked = [...presets, ...suggested.filter((item) => item.reviewed), OTHER_CHOICE];
  return { checked, unchecked };
}

function choiceButton(item) {
  const node = element("button");
  node.type = "button";
  node.append(element("strong", item.name));
  if (item.models) node.append(element("span", `${count(item.models.length)} free models`, "hint"));
  node.setAttribute("aria-pressed", String(choice?.name === item.name));
  node.addEventListener("click", () => {
    chooseProvider(item);
    // The user picked a provider: the next step is the key.
    addFields().key.focus();
  });
  return node;
}

// True for an absolute `https:` address. Other links are not shown.
function isSecureLink(text) {
  if (typeof text !== "string") return false;
  try {
    return new URL(text).protocol === "https:";
  } catch {
    return false;
  }
}

// Fills the form from an item. "Other address" opens the Advanced fold.
function chooseProvider(item) {
  choice = item;
  const fields = addFields();
  fields.name.value = item === OTHER_CHOICE ? "" : item.name;
  fields.base_url.value = item.base_url;
  fields.messages_auth.value = item.messages_auth;
  if (item === OTHER_CHOICE) byId("add-advanced").open = true;
  const link = byId("add-link");
  const fixed = Object.hasOwn(KEY_LINKS, item.name) ? KEY_LINKS[item.name] : null;
  const url = isSecureLink(item.key_url) ? item.key_url : fixed;
  link.hidden = !url;
  if (url) link.href = url;
  showChoices();
}

// Draws the choice row. The first fill picks the first preset, with no focus change.
function showChoices() {
  if (choice === null && presets.length > 0) {
    chooseProvider(presets[0]);
    return;
  }
  const { checked, unchecked } = choiceGroups();
  const nodes = checked.map(choiceButton);
  if (unchecked.length > 0) {
    const text = `${UNCHECKED_LABEL}. ${unchecked[0].note ?? ""}`;
    const label = element("p", text, "flag group-label");
    nodes.push(label, ...unchecked.map(choiceButton));
  }
  byId("add-choices").replaceChildren(...nodes);
}

function showAddForm() {
  byId("add-provider").hidden = false;
  byId("add-done").hidden = true;
  addStatus("");
  addFields().key.focus();
}

// Selects the new provider for Chat and Messages if no provider is selected there yet.
// It never selects Responses. Returns the newest view.
async function selectDefaults(id, view) {
  let latest = view;
  for (const [apiName] of AUTO_SELECT) {
    if (latest.selected[apiName] === null) {
      latest = await api("/api/providers", { action: "select", api: apiName, provider: id });
    }
  }
  return latest;
}

// The steps after the check. Each step shows its status line.
async function finishAdd(provider, id, checked, verdict) {
  const view = await selectDefaults(id, checked);
  addStatus("Waiting for the proxy to load the change…");
  await wait(SETTLE_MS);
  showProviders(view);
  const free = verdict.models.free;
  const found = `${count(verdict.models.list.length)} models found, ${count(free)} free.`;
  addStatus(`${provider.name} is ready. ${found} Next: allow delegation so Claude Code can use it.`);
  byId("add-provider").hidden = true;
  byId("add-done").hidden = false;
  byId("add-beaver-key").focus();
}

// Removes a provider that this run added, so that no half state stays.
async function undoAdd(id) {
  try {
    showProviders(await api("/api/providers", { action: "remove_provider", id }));
    return "";
  } catch (error) {
    return ` The provider stays saved: remove it in the list (${error.message}).`;
  }
}

// `keyBody` holds the key. The function clears it after the request.
async function runAdd(provider, keyBody) {
  isAdding = true;
  byId("add-submit").disabled = true;
  let id = null;
  try {
    addStatus("Saving the provider…");
    const before = new Set(knownProviders.map((known) => known.id));
    const added = await api("/api/providers", { action: "add_provider", ...provider });
    id = added.providers.find((known) => !before.has(known.id))?.id ?? null;
    if (id === null) throw new Error("the new provider is not in the list");
    addStatus("Saving the key…");
    keyBody.provider = id;
    await api("/api/providers", keyBody);
    keyBody.key = "";
    addStatus("Checking the key…");
    const checked = await api("/api/providers/models", { provider: id });
    const verdict = modelsVerdict(checked.providers.find((known) => known.id === id));
    if (!verdict.ok) throw new Error(verdict.text);
    await finishAdd(provider, id, checked, verdict);
  } catch (error) {
    keyBody.key = "";
    const undone = id === null ? "" : await undoAdd(id);
    addStatus(`Not added: ${error.message}${undone}`);
  }
  isAdding = false;
  byId("add-submit").disabled = false;
}

byId("add-provider").addEventListener("submit", (event) => {
  event.preventDefault();
  if (isAdding) return;
  const fields = addFields();
  const provider = {
    name: fields.name.value.trim(),
    base_url: fields.base_url.value.trim(),
    messages_auth: fields.messages_auth.value,
  };
  if (!provider.name || !provider.base_url) {
    byId("add-advanced").open = true;
    addStatus("Choose a provider, or type a name and a base address in Advanced.");
    return;
  }
  // A suggested address can have this text, which is not an account.
  if (provider.base_url.includes("ACCOUNT_ID")) {
    byId("add-advanced").open = true;
    addStatus("Not saved: replace ACCOUNT_ID in the base address with your account id.");
    return;
  }
  const keyBody = { action: "add_key", name: fields.label.value.trim() || "main" };
  keyBody.key = fields.key.value.trim();
  // The key leaves the page before the first request.
  fields.key.value = "";
  setKeyShown(false);
  runAdd(provider, keyBody);
});

function setKeyShown(shown) {
  addFields().key.type = shown ? "text" : "password";
  const toggle = byId("add-show");
  toggle.textContent = shown ? "Hide" : "Show";
  toggle.setAttribute("aria-pressed", String(shown));
}

byId("add-show").addEventListener("click", () => {
  setKeyShown(addFields().key.type === "password");
});
byId("add-another").addEventListener("click", showAddForm);
byId("add-beaver-key").addEventListener("click", () => showView("home"));
