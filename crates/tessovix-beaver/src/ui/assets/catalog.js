// The suggested providers with free models, on the view of the providers.
// Another service gives the model data: put it in text nodes only.
"use strict";

const TRAINING_TEXT = {
  no: "No.",
  unknown: "Unknown. Treat it as: trains on your data.",
  yes: "Yes.",
};
// The label above the providers whose privacy terms Beaver did not check.
const UNCHECKED_LABEL = "Not checked by Beaver: privacy unknown";
const CATALOG_SOURCE = "Source: freellmapi.co free tier, about 30 days late.";
const LIMITS = [
  ["rpm", "requests a minute"],
  ["rpd", "requests a day"],
  ["tpm", "tokens a minute"],
  ["tpd", "tokens a day"],
];

// The suggested providers that the page read last. The add panel offers them.
let catalogChoices = [];

const catalogStatus = (text) => (byId("catalog-status").textContent = text);

// The training label of a provider. Only "no" is not a warning.
function trainingNote(training) {
  const text = `Trains on your data: ${TRAINING_TEXT[training] ?? TRAINING_TEXT.unknown}`;
  return element("p", text, training === "no" ? "hint" : "flag");
}

function sourceLine(provider) {
  const line = element("p", undefined, "hint");
  if (!provider.source) {
    line.textContent = "No official source is checked for this provider.";
    return line;
  }
  const link = element("a", "Official source");
  link.href = provider.source;
  link.target = "_blank";
  link.rel = "noopener noreferrer";
  line.append(link, element("span", `, checked ${provider.checked}.`));
  return line;
}

function limitText(limits) {
  const known = LIMITS.filter(([key]) => limits[key] !== null);
  return known.map(([key, unit]) => `${count(limits[key])} ${unit}`).join(", ") || "unknown";
}

function suggestedRow(model) {
  const row = element("tr");
  const name = element("th", model.id);
  name.scope = "row";
  const context = model.context === null ? "unknown" : count(model.context);
  const cells = [context, limitText(model.limits), model.tools ? "yes" : "no"];
  row.append(name, ...cells.map((text) => element("td", text)));
  return row;
}

function suggestedModels(models) {
  const details = element("details");
  const head = element("tr");
  head.append(...["Model", "Context", "Free limits", "Tools"].map((t) => element("th", t)));
  const thead = element("thead");
  thead.append(head);
  const body = element("tbody");
  const table = element("table");
  table.append(thead, body);
  const scroll = element("div", undefined, "scroll");
  scroll.append(table);
  // The rows exist only after the user opens the list.
  details.addEventListener("toggle", () => {
    if (details.open) body.replaceChildren(...models.map(suggestedRow));
  });
  details.append(element("summary", "Show the free models"), scroll);
  return details;
}

// Picks the provider in the add panel. Only the user saves it.
function useSuggestion(provider) {
  chooseProvider(provider);
  catalogStatus(`The panel "Add a provider" has the data of ${provider.name}. It is not saved.`);
}

function suggestionCard(provider) {
  const card = element("section", undefined, "card");
  const list = element("dl", undefined, "facts");
  facts(list, [
    ["Base address", provider.base_url],
    ["Data retention", provider.retention ?? "Unknown"],
    ["Free models", count(provider.models.length)],
  ]);
  card.append(element("h3", provider.name), trainingNote(provider.training), list);
  if (provider.note) card.append(element("p", provider.note, "hint"));
  const actions = element("div", undefined, "actions");
  actions.append(button("Use this provider", `Use this provider: ${provider.name}`,
    () => useSuggestion(provider)));
  card.append(sourceLine(provider), suggestedModels(provider.models), actions);
  return card;
}

function showCatalog(view) {
  const version = view.version ? `Version ${view.version}.` : "No catalog is saved.";
  byId("catalog-source").textContent = `${CATALOG_SOURCE} ${version}`;
  const problem = byId("catalog-error");
  problem.textContent = view.error ? `The last update failed: ${view.error}.` : "";
  problem.hidden = !view.error;
  catalogChoices = view.providers;
  showChoices();
  const checked = view.providers.filter((provider) => provider.reviewed);
  const unchecked = view.providers.filter((provider) => !provider.reviewed);
  const cards = checked.map(suggestionCard);
  if (unchecked.length > 0) {
    cards.push(element("h3", UNCHECKED_LABEL, "flag"), ...unchecked.map(suggestionCard));
  }
  byId("suggestions").replaceChildren(...cards);
}

async function updateCatalog() {
  catalogStatus("Getting the catalog…");
  try {
    showCatalog(await api("/api/catalog/refresh", {}));
    catalogStatus("");
  } catch (error) {
    catalogStatus(`No new catalog: ${error.message}`);
  }
}

// Shows the saved catalog. Gets a new one if there was no try for a day.
async function loadCatalog() {
  catalogStatus("");
  if (!token) return;
  try {
    const view = await api("/api/catalog");
    showCatalog(view);
    if (view.due) await updateCatalog();
  } catch (error) {
    catalogStatus(`Cannot show the suggestions: ${error.message}`);
  }
}

byId("catalog-refresh").addEventListener("click", updateCatalog);

const loadProvidersView = views.providers;
views.providers = () => {
  loadProvidersView();
  loadCatalog();
};
