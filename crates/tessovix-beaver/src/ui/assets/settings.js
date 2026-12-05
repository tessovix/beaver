// The view of the settings: the ports, the local model, the start at login, and the usage report.
"use strict";

const PROXY_TEXT = {
  this_process: "This process runs the proxy",
  other_process: "A different process runs the proxy",
  stopped: "The proxy does not run",
};
const DEFAULTS = { port: 4000, ui_port: 4001, local: null };
const OVERRIDE_TEXT = {
  flag: "A command line flag",
  environment: "An environment variable",
};

// The settings that the page read last, to see a port change.
let saved = null;

const settingsStatus = (text) => (byId("settings-status").textContent = text);

function fillForm(settings) {
  const form = byId("settings").elements;
  form.port.value = settings.port;
  form.ui_port.value = settings.ui_port;
  form.url.value = settings.local?.url ?? "";
  form.model.value = settings.local?.model ?? "";
}

function showAutostart(on, container) {
  const box = byId("autostart");
  byId("autostart-label").hidden = container === true;
  box.checked = on === true;
  box.disabled = on === null;
  let note = "A change applies at the next login.";
  if (on === null) note = "The state is unknown on this system.";
  if (container) {
    note = "Beaver runs in a container. The restart policy of the container starts it again.";
  }
  byId("autostart-note").textContent = note;
}

// Says that a flag or a variable replaces the saved port, and shows the port in use.
function showOverride(id, source, port) {
  byId(id).textContent = source
    ? `${OVERRIDE_TEXT[source]} sets this port. The port in use is ${port}. ` +
      "The saved value has no effect while that setting is there."
    : "";
}

function showSettings(view) {
  saved = view.settings;
  fillForm(view.settings);
  byId("settings-path").textContent = `File: ${view.path}`;
  showAutostart(view.autostart, view.container);
  byId("telemetry-on").checked = view.settings.telemetry?.enabled === true;
  const { proxy, ui } = view;
  showOverride("port-note", proxy.override, new URL(proxy.url).port);
  showOverride("ui-port-note", ui.override, ui.port);
  const warning = proxy.restart_needed
    ? " Restart Beaver: the proxy uses a port that is not the saved port."
    : "";
  byId("proxy-state").textContent = `${PROXY_TEXT[proxy.state]} (${proxy.url}).${warning}`;
  byId("page-state").textContent = ui.restart_needed
    ? `This page uses port ${ui.port}. Restart Beaver to use the saved port.`
    : `This page uses port ${ui.port}.`;
}

async function loadSettings() {
  if (!token) {
    settingsStatus(NO_TOKEN);
    return;
  }
  try {
    showSettings(await api("/api/settings"));
    byId("settings-body").hidden = false;
  } catch (error) {
    settingsStatus(`Cannot show the settings: ${error.message}`);
    // With a file that is not valid, the user can save new settings.
    byId("settings-body").hidden = error.status !== 500;
    saved = null;
    fillForm(DEFAULTS);
    showAutostart(null);
    for (const id of ["settings-path", "port-note", "ui-port-note", "page-state"]) {
      byId(id).textContent = "";
    }
    byId("proxy-state").textContent = "Unknown.";
  }
}

byId("settings").addEventListener("submit", async (event) => {
  event.preventDefault();
  const form = event.target.elements;
  const url = form.url.value.trim();
  const model = form.model.value.trim();
  const settings = {
    port: Number(form.port.value),
    ui_port: Number(form.ui_port.value),
    local: url || model ? { url, model } : null,
    // The Money view owns `money`, and the update and usage report settings have no field in
    // this form. The form keeps them as they are.
    ...(saved
      ? { money: saved.money, update: saved.update, telemetry: saved.telemetry }
      : {}),
  };
  settingsStatus("Saving…");
  try {
    const before = saved;
    showSettings(await api("/api/settings", settings));
    let message = "Saved.";
    if (before && before.ui_port !== settings.ui_port) {
      message = "Saved. Restart Beaver. Then open the new address that it prints.";
    }
    if (before && before.port !== settings.port) {
      message = "Saved. Restart Beaver. Then connect each agent again.";
    }
    settingsStatus(message);
  } catch (error) {
    settingsStatus(`Not saved: ${error.message}`);
  }
});

byId("autostart").addEventListener("change", async (event) => {
  const box = event.target;
  const on = box.checked;
  box.disabled = true;
  try {
    settingsStatus((await api("/api/autostart", { on })).message);
    box.disabled = false;
  } catch (error) {
    settingsStatus(`Not changed: ${error.message}`);
    box.checked = !on;
    box.disabled = false;
  }
});

byId("telemetry-on").addEventListener("change", async (event) => {
  const box = event.target;
  const enabled = box.checked;
  if (!saved) {
    box.checked = !enabled;
    return;
  }
  box.disabled = true;
  try {
    const telemetry = { ...saved.telemetry, enabled };
    showSettings(await api("/api/settings", { ...saved, telemetry }));
    settingsStatus(enabled ? "The usage report is on." : "The usage report is off.");
  } catch (error) {
    settingsStatus(`Not changed: ${error.message}`);
    box.checked = !enabled;
  }
  box.disabled = false;
});

// Shows the next report. Only textContent sets the text: the report is data, not markup.
byId("telemetry-show").addEventListener("click", async () => {
  const state = byId("telemetry-state");
  const out = byId("telemetry-payload");
  try {
    const report = await api("/api/telemetry");
    state.textContent = `${report.enabled ? "On" : "Off"}: ${report.reason}. ${report.send_note}`;
    out.textContent = JSON.stringify(report.payload, null, 2);
    out.hidden = false;
  } catch (error) {
    state.textContent = `Cannot show the report: ${error.message}`;
    out.hidden = true;
  }
});

views.settings = () => {
  settingsStatus("");
  byId("telemetry-payload").hidden = true;
  loadSettings();
};
