// The card grid of the saved providers. A card shows the state and opens the full panel.
// Names come from a file: put them in text nodes only.
"use strict";

const CHIPS = {
  active: ["chip ok", "Active"],
  paused: ["chip warn", "Paused"],
  key_error: ["chip bad", "Key error"],
  no_key: ["chip", "No key"],
};

// The id of the provider in the open panel.
let openProvider = null;

// A key can serve a request if it is on, readable, and not in a pause.
const isUsable = (key, now) =>
  key.enabled && key.readable && !(key.paused && key.paused.until_ms > now);

// One state for each provider. `now` is the time in ms.
function providerState(provider, now) {
  if (provider.keys.length === 0) return "no_key";
  if (provider.keys.some((key) => isUsable(key, now))) return "active";
  const broken = provider.keys.some((key) => key.off_reason || !key.readable);
  return broken ? "key_error" : "paused";
}

function modelsText(provider) {
  const models = provider.models;
  if (!models || models.age_seconds === null) return "Models: no list yet";
  return `Models: ${count(models.list.length)}`;
}

// The Enabled switch turns all keys of the provider on or off. The pause is the key state.
async function setEnabled(provider, enabled) {
  for (const key of provider.keys) {
    const body = {
      action: "update_key",
      provider: provider.id,
      key_id: key.id,
      name: key.name,
      enabled,
    };
    if (!(await change(body, enabled ? "Enabled." : "Paused."))) return;
  }
}

function enabledSwitch(provider) {
  const label = element("label", undefined, "toggle switch");
  const box = element("input");
  box.type = "checkbox";
  box.setAttribute("role", "switch");
  box.checked = provider.keys.some((key) => key.enabled);
  box.setAttribute("aria-label", `Enabled: ${provider.name}`);
  box.addEventListener("change", async () => {
    box.disabled = true;
    await setEnabled(provider, box.checked);
    box.disabled = false;
  });
  label.append(box, element("span", "Enabled"));
  return label;
}

function providerRow(view, provider) {
  const row = element("div", undefined, "provider-row");
  const [className, label] = CHIPS[providerState(provider, Date.now())];
  const isOpen = provider.id === openProvider;
  const edit = button(isOpen ? "Close" : "Edit", `${isOpen ? "Close" : "Edit"} ${provider.name}`,
    () => {
      openProvider = isOpen ? null : provider.id;
      showProviderList(view, !isOpen);
    });
  edit.setAttribute("aria-expanded", String(isOpen));
  const remove = button("Remove", `Remove provider ${provider.name}`, () => {
    if (confirm(`Remove the provider ${provider.name} and its keys?`)) {
      change({ action: "remove_provider", id: provider.id }, "Removed.");
    }
  });
  const info = element("div", undefined, "info");
  info.append(
    element("strong", provider.name),
    element("span", provider.base_url, "hint"),
    element("span", modelsText(provider), "hint"),
  );
  const actions = element("div", undefined, "actions");
  if (provider.keys.length > 0) actions.append(enabledSwitch(provider));
  actions.append(edit, remove);
  const routed = APIS.filter(([apiName]) => view.selected[apiName] === provider.id);
  row.append(info, element("span", label, className));
  if (routed.length > 0) {
    row.append(element("span", `Routing: ${routed.map(([, name]) => name).join(", ")}`, "chip ok"));
  }
  row.append(actions);
  return row;
}

// Draws the rows and the open panel. `focusPanel` moves the focus to the panel.
function showProviderList(view, focusPanel = false) {
  const isEmpty = view.providers.length === 0;
  byId("providers-empty").hidden = !isEmpty;
  byId("add-open").hidden = isEmpty;
  byId("provider-grid").replaceChildren(
    ...view.providers.map((provider) => providerRow(view, provider)),
  );
  const open = view.providers.find((provider) => provider.id === openProvider);
  if (!open) openProvider = null;
  byId("providers").replaceChildren(...(open ? [providerCard(open)] : []));
  const title = byId("providers").querySelector("h3");
  if (title && focusPanel) {
    title.tabIndex = -1;
    title.focus();
  }
}

// Both buttons show the add area. Only a press moves the focus to the Name field.
function showAddArea() {
  byId("add-area").hidden = false;
  byId("add-open").setAttribute("aria-expanded", "true");
  byId("add-provider").elements.name.focus();
}

byId("add-open").addEventListener("click", showAddArea);
byId("add-empty").addEventListener("click", showAddArea);
