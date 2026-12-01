// The view of the providers: keys, the selected provider, and the Beaver key.
// Names and addresses come from a file: put them in text nodes and input values only.
"use strict";

const APIS = [
  ["chat", "Chat completions"],
  ["messages", "Messages"],
  ["responses", "Responses"],
];
const AUTH_TEXT = {
  "x-api-key": "x-api-key header",
  bearer: "Authorization: Bearer header",
};

// The presets that the page read last.
let presets = [];

const providersStatus = (text) => (byId("providers-status").textContent = text);

function button(label, ariaLabel, action) {
  const node = element("button", label);
  node.type = "button";
  node.setAttribute("aria-label", ariaLabel);
  node.addEventListener("click", action);
  return node;
}

function option(value, text) {
  const node = element("option", text);
  node.value = value;
  return node;
}

// A label with a text input. A password input keeps a key off the screen.
function field(label, value, type = "text", maxLength = 64) {
  const wrap = element("label", label);
  const input = element("input");
  input.type = type;
  input.value = value;
  input.maxLength = maxLength;
  input.required = true;
  input.autocomplete = type === "password" ? "new-password" : "off";
  input.spellcheck = false;
  wrap.append(input);
  return [wrap, input];
}

function authField(value) {
  const wrap = element("label", "The Messages API sends the key in");
  const select = element("select");
  select.append(...Object.entries(AUTH_TEXT).map(([key, text]) => option(key, text)));
  select.value = value;
  wrap.append(select);
  return [wrap, select];
}

// A form with these fields and one submit button.
function form(submitLabel, fields, submit) {
  const node = element("form", undefined, "settings");
  const actions = element("div", undefined, "actions");
  const send = element("button", submitLabel);
  actions.append(send);
  node.append(...fields, actions);
  node.addEventListener("submit", (event) => {
    event.preventDefault();
    submit();
  });
  return node;
}

// Sends one change and shows the new state. Returns true on success.
async function change(body, done) {
  // A suggested address can have this text, which is not an account.
  if (body.base_url?.includes("ACCOUNT_ID")) {
    providersStatus("Not saved: replace ACCOUNT_ID in the base address with your account id.");
    byId("providers-status").scrollIntoView({ block: "nearest" });
    return false;
  }
  providersStatus("Saving…");
  try {
    showProviders(await api("/api/providers", body));
    providersStatus(done);
    return true;
  } catch (error) {
    providersStatus(`Not saved: ${error.message}`);
    return false;
  }
}

function keyRow(provider, key) {
  const row = element("div", undefined, "key");
  const [nameLabel, name] = field("Name of the key", key.name);
  const parts = [key.enabled ? "On" : "Off"];
  parts.push(key.last4 ? `ends with ${key.last4}` : "end not shown");
  if (!key.readable) parts.push("cannot be read: remove it and add it again");
  const target = { provider: provider.id, key_id: key.id };
  // A field that is not in `values` stays as it is.
  const update = (enabled, done, values = {}) =>
    change({ action: "update_key", ...target, name: name.value, enabled, ...values }, done);
  const what = `key ${key.name} of ${provider.name}`;
  const actions = element("div", undefined, "actions");
  actions.append(
    button("Save name", `Save name of ${what}`, () => update(key.enabled, "Saved.")),
    button(key.enabled ? "Disable" : "Enable", `${key.enabled ? "Disable" : "Enable"} ${what}`,
      () => update(!key.enabled, "Saved.")),
    button("Remove", `Remove ${what}`, () => {
      if (confirm(`Remove the ${what}?`)) {
        change({ action: "remove_key", ...target }, "Removed.");
      }
    }),
  );
  row.append(nameLabel, element("p", `${parts.join(", ")}.`, key.readable ? "hint" : "flag"));
  row.append(...keyStateNotes(key));
  row.append(freeOnlySwitch(key.free_only, what,
    (free_only) => update(key.enabled, "Saved.", { free_only })));
  row.append(actions);
  return row;
}

function addKeyForm(provider) {
  const [nameLabel, name] = field("Name of the new key", "");
  const [keyLabel, key] = field("Key", "", "password", 520);
  return form("Add key", [nameLabel, keyLabel], async () => {
    const body = { action: "add_key", provider: provider.id, name: name.value };
    body.key = key.value.trim();
    // The key does not stay on the page, also after an error.
    key.value = "";
    if (await change(body, "The key is saved.")) await updateModels(provider.id);
  });
}

function editForm(provider) {
  const [nameLabel, name] = field("Name", provider.name);
  const baseLabel = "Base address (Beaver removes a final /v1)";
  const [urlLabel, url] = field(baseLabel, provider.base_url, "text", 2048);
  const [authLabel, auth] = authField(provider.messages_auth);
  const details = element("details");
  details.append(
    element("summary", "Change this provider"),
    element("p", "A new base address removes the saved keys. Type them again.", "hint"),
    form("Save provider", [nameLabel, urlLabel, authLabel], () => {
      const moved = url.value.trim() !== provider.base_url && provider.keys.length > 0;
      if (moved && !confirm("The new address removes the saved keys. Continue?")) return;
      change({
        action: "update_provider",
        id: provider.id,
        name: name.value,
        base_url: url.value.trim(),
        messages_auth: auth.value,
      }, "Saved.");
    }),
  );
  return details;
}

function providerCard(provider) {
  const card = element("section", undefined, "card");
  const list = element("dl", undefined, "facts");
  facts(list, [
    ["Base address", provider.base_url],
    ["Messages API key", AUTH_TEXT[provider.messages_auth]],
  ]);
  const keys = provider.keys.map((key) => keyRow(provider, key));
  if (keys.length === 0) keys.push(element("p", "No key is saved.", "hint"));
  else keys.push(element("p", keyOrderText(provider), "hint"));
  const actions = element("div", undefined, "actions");
  actions.append(
    button("Remove provider", `Remove provider ${provider.name}`, () => {
      if (confirm(`Remove the provider ${provider.name} and its keys?`)) {
        change({ action: "remove_provider", id: provider.id }, "Removed.");
      }
    }),
  );
  card.append(element("h3", provider.name));
  if (provider.training) card.append(trainingNote(provider.training));
  card.append(list, ...keys, modelSection(provider));
  card.append(delegateSwitch(provider), rotationSwitch(provider));
  card.append(addKeyForm(provider), editForm(provider), actions);
  return card;
}

function selection(view, [apiName, label]) {
  const wrap = element("label", label);
  const select = element("select");
  select.append(option("", "None"), ...view.providers.map((p) => option(p.id, p.name)));
  select.value = view.selected[apiName] ?? "";
  select.addEventListener("change", async () => {
    const provider = select.value || null;
    const done = await change({ action: "select", api: apiName, provider }, "Saved.");
    if (!done) select.value = view.selected[apiName] ?? "";
  });
  wrap.append(select);
  return wrap;
}

// The OpenCode config for the proxy. The Beaver key stays in a variable.
function openCodeConfig(proxyUrl) {
  const beaver = {
    name: "Beaver",
    env: ["BEAVER_API_KEY"],
    package: "@opencode/ai/providers/openai-compatible",
    settings: { baseURL: `${proxyUrl}/v1` },
    models: { "<model id>": { name: "<model id>" } },
  };
  return JSON.stringify({ providers: { beaver } }, null, 2);
}

function showProviders(view) {
  presets = view.presets;
  const problem = byId("providers-error");
  problem.textContent = view.error ?? "";
  problem.hidden = !view.error;
  byId("beaver-state").textContent = view.beaver_key
    ? "A Beaver key exists. Beaver cannot show it again."
    : "No Beaver key exists.";
  byId("beaver-url").textContent = view.proxy_url
    ? `Base address of the proxy: ${view.proxy_url} (some agents need ${view.proxy_url}/v1).`
    : "The settings file is not valid, so the proxy address is unknown.";
  byId("opencode-config").textContent = view.proxy_url ? openCodeConfig(view.proxy_url) : "";
  byId("selected").replaceChildren(...APIS.map((entry) => selection(view, entry)));
  const cards = view.providers.map(providerCard);
  if (cards.length === 0) cards.push(element("p", "No provider is saved.", "hint"));
  byId("providers").replaceChildren(...cards);
  byId("providers-path").textContent = `File: ${view.path}`;
  const list = byId("add-provider").elements.preset;
  if (list.options.length === 0) {
    list.append(...presets.map((p, index) => option(String(index), p.name)));
    list.append(option("", "Custom address"));
    fillPreset();
  }
}

function fillPreset() {
  const fields = byId("add-provider").elements;
  const preset = presets[fields.preset.value === "" ? -1 : Number(fields.preset.value)];
  fields.name.value = preset?.name ?? "";
  fields.base_url.value = preset?.base_url ?? "";
  fields.messages_auth.value = preset?.messages_auth ?? "x-api-key";
}

// The new key stays on the page only until the next load of the view.
function hideBeaverKey() {
  byId("beaver-new").hidden = true;
  byId("beaver-key").textContent = "";
}

async function loadProviders() {
  hideBeaverKey();
  if (!token) {
    providersStatus(NO_TOKEN);
    return;
  }
  try {
    showProviders(await api("/api/providers"));
    byId("providers-body").hidden = false;
  } catch (error) {
    providersStatus(`Cannot show the providers: ${error.message}`);
    byId("providers-body").hidden = true;
  }
}

byId("add-provider").elements.preset.addEventListener("change", fillPreset);

byId("add-provider").addEventListener("submit", async (event) => {
  event.preventDefault();
  const fields = event.target.elements;
  const added = await change({
    action: "add_provider",
    name: fields.name.value,
    base_url: fields.base_url.value.trim(),
    messages_auth: fields.messages_auth.value,
  }, "The provider is saved. Add a key, then select the provider.");
  if (added) fillPreset();
});

byId("beaver-make").addEventListener("click", async () => {
  if (!confirm("Make a new Beaver key? The old key stops.")) return;
  hideBeaverKey();
  try {
    const { key } = await api("/api/providers/beaver-key", {});
    showProviders(await api("/api/providers"));
    byId("beaver-key").textContent = key;
    byId("beaver-new").hidden = false;
    providersStatus("A new Beaver key is ready. Copy it now.");
  } catch (error) {
    providersStatus(`No new key: ${error.message}`);
  }
});

views.providers = () => {
  providersStatus("");
  loadProviders();
};
