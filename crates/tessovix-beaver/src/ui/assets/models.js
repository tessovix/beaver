// The model list of a provider, the "free only" switch of a key, and the delegation switch.
// A provider gives the model ids: put them in text nodes only.
"use strict";

const MAX_MODEL_ROWS = 200;
const FREE_ONLY_NOTE = "Beaver refuses other models. The provider decides what it charges.";
const DELEGATE_NOTE = "The task and the files that it names go to this provider. A free "
  + "provider can keep them or train a model on them.";
const PRICES = [
  ["input", "Input"],
  ["output", "Output"],
  ["cache_read", "Cache read"],
  ["cache_write", "Cache write"],
];

// `save` gets the new value, and returns true on success.
function freeOnlySwitch(checked, what, save) {
  const wrap = element("div");
  const label = element("label", undefined, "toggle");
  const box = element("input");
  box.type = "checkbox";
  box.checked = checked;
  box.setAttribute("aria-label", `Free only for ${what}`);
  box.addEventListener("change", async () => {
    if (!(await save(box.checked))) box.checked = checked;
  });
  label.append(box, element("span", "Free only"));
  wrap.append(label, element("p", FREE_ONLY_NOTE, "hint"));
  return wrap;
}

// The consent of the user: with it off, a coding agent cannot give a task to this provider.
function delegateSwitch(provider) {
  const wrap = element("div", undefined, "delegate");
  const label = element("label", undefined, "toggle");
  const box = element("input");
  box.type = "checkbox";
  box.checked = provider.delegate;
  box.setAttribute("aria-label", `Allow delegation to ${provider.name}`);
  box.addEventListener("change", async () => {
    const body = { action: "set_delegate", id: provider.id, delegate: box.checked };
    if (!(await change(body, "Saved."))) box.checked = provider.delegate;
  });
  label.append(box, element("span", "Allow Claude to give tasks to this provider"));
  wrap.append(label, element("p", DELEGATE_NOTE, "hint"));
  return wrap;
}

async function updateModels(provider) {
  providersStatus("Getting the model list…");
  try {
    const view = await api("/api/providers/models", { provider });
    showProviders(view);
    const error = view.providers.find((p) => p.id === provider)?.models?.error;
    providersStatus(error ? `No new model list: ${error}.` : "The model list is new.");
  } catch (error) {
    providersStatus(`No new model list: ${error.message}`);
  }
}

function ageText(seconds) {
  if (seconds === null) return "No list yet";
  const minutes = Math.floor(seconds / 60);
  if (minutes < 60) return `${minutes} min old`;
  const hours = Math.floor(minutes / 60);
  return hours < 48 ? `${hours} h old` : `${Math.floor(hours / 24)} days old`;
}

const priceText = (price) => (price === null ? "?" : `$${Number(price.toPrecision(6))}`);

function modelRow(model) {
  const row = element("tr");
  const name = element("th", model.id);
  name.scope = "row";
  if (model.free) name.append(" ", element("strong", "free"));
  row.append(name, ...PRICES.map(([key]) => element("td", priceText(model[key]))));
  return row;
}

function modelTable(models) {
  const details = element("details");
  const [filterLabel, filter] = field("Filter by model id", "", "text", 200);
  filter.required = false;
  const count = element("p", undefined, "hint");
  const head = element("tr");
  head.append(...["Model", ...PRICES.map(([, text]) => text)].map((t) => element("th", t)));
  const thead = element("thead");
  thead.append(head);
  const body = element("tbody");
  const table = element("table");
  table.append(thead, body);
  const scroll = element("div", undefined, "scroll");
  scroll.append(table);
  const show = () => {
    const text = filter.value.trim().toLowerCase();
    const found = models.filter((model) => model.id.toLowerCase().includes(text));
    const shown = found.slice(0, MAX_MODEL_ROWS);
    body.replaceChildren(...shown.map(modelRow));
    count.textContent = `${shown.length} of ${found.length} models shown. `
      + "Prices are for 1 million tokens.";
  };
  filter.addEventListener("input", show);
  // The rows exist only after the user opens the list.
  details.addEventListener("toggle", () => {
    if (details.open) show();
  });
  details.append(element("summary", "Show the models"), filterLabel, count, scroll);
  return details;
}

function modelSection(provider) {
  const wrap = element("div", undefined, "key");
  const models = provider.models;
  const parts = [ageText(models?.age_seconds ?? null)];
  if (models) parts.unshift(`${models.list.length} models, ${models.free} free`);
  wrap.append(element("p", `Model list: ${parts.join(". ")}.`));
  if (models?.error) {
    wrap.append(element("p", `The last update failed: ${models.error}.`, "flag"));
  }
  if (models?.stale && provider.keys.some((key) => key.free_only)) {
    const text = "A \"Free only\" key needs a list from the last 24 hours.";
    wrap.append(element("p", text, "flag"));
  }
  if (provider.keys.some((key) => key.enabled)) {
    const actions = element("div", undefined, "actions");
    actions.append(button("Update model list", `Update model list of ${provider.name}`,
      () => updateModels(provider.id)));
    wrap.append(actions);
  }
  if (models?.list.length) wrap.append(modelTable(models.list));
  return wrap;
}
