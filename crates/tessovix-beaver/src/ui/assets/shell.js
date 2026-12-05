// The shell of the page: the side menu, the usage tabs, the proxy state, and the copy button.
// It loads last: each view file has added its loader to `views` before the first view opens.
"use strict";

const PROXY_FOOT = {
  this_process: ["ok", "Proxy: running"],
  other_process: ["ok", "Proxy: running in another process"],
  stopped: ["bad", "Proxy: stopped"],
};
const UNKNOWN_PROXY = ["unknown", "Proxy: unknown"];
const COPY_DONE = "Copied.";
const COPY_FAILED = "Copy is not possible here. Select the text and copy it.";

// The tab of the Usage view that is open.
let usageTab = "overview";

// A Copy button with its own message. The text goes to the clipboard only on a click.
function copyControl(text, what) {
  const wrap = element("span", undefined, "copy");
  const notice = element("span", undefined, "hint");
  notice.setAttribute("role", "status");
  const button = element("button", "Copy");
  button.type = "button";
  button.setAttribute("aria-label", `Copy ${what}`);
  button.addEventListener("click", async () => {
    try {
      await navigator.clipboard.writeText(text);
      notice.textContent = COPY_DONE;
    } catch {
      // No clipboard, or the browser refuses it.
      notice.textContent = COPY_FAILED;
    }
  });
  wrap.append(button, notice);
  return wrap;
}

function showTab(name) {
  usageTab = name;
  for (const button of document.querySelectorAll("[data-tab]")) {
    const tab = button.dataset.tab;
    byId(`view-${tab}`).hidden = tab !== name;
    if (tab === name) button.setAttribute("aria-current", "page");
    else button.removeAttribute("aria-current");
  }
  views[name]?.();
}

function setMenu(open) {
  byId("side").dataset.open = String(open);
  byId("menu-toggle").setAttribute("aria-expanded", String(open));
}

// The state of the proxy comes from the data of the settings view.
async function showProxyFoot() {
  let [level, text] = UNKNOWN_PROXY;
  if (token) {
    try {
      [level, text] = PROXY_FOOT[(await api("/api/settings")).proxy.state] ?? UNKNOWN_PROXY;
    } catch {
      // The foot keeps the text "unknown".
    }
  }
  byId("proxy-foot").hidden = !token;
  byId("proxy-dot").className = `dot ${level}`;
  byId("proxy-foot-text").textContent = text;
}

function showView(name) {
  for (const button of document.querySelectorAll("[data-view]")) {
    const view = button.dataset.view;
    byId(`view-${view}`).hidden = view !== name;
    if (view === name) button.setAttribute("aria-current", "page");
    else button.removeAttribute("aria-current");
  }
  setMenu(false);
  if (name !== "home") forgetHomeKey();
  if (name === "usage") showTab(usageTab);
  else views[name]?.();
  showProxyFoot();
}

for (const button of document.querySelectorAll("[data-view]")) {
  button.addEventListener("click", () => showView(button.dataset.view));
}
for (const button of document.querySelectorAll("[data-tab]")) {
  button.addEventListener("click", () => showTab(button.dataset.tab));
}
byId("menu-toggle").addEventListener("click", () => {
  setMenu(byId("side").dataset.open !== "true");
});

showView("home");
