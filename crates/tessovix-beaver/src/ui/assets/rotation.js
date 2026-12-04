// The rotation switch of a provider, and the state that rotation gives a key.
"use strict";

const ROTATE_LABEL = "Use the next key after a limit or a key error";
const ROTATE_WARNING =
  "A provider can forbid this. It can block these keys and your accounts, also paid ones.";
const OFF_TEXT = {
  unauthorized: "the provider refused the key (401)",
  blocked: "the provider blocked the key (403)",
};

function keyOrderText(provider) {
  const first = "Beaver uses the first usable key.";
  if (!provider.rotate) return first;
  return `${first} After a limit or a key error, it uses the next key with the same `
    + "\"Free only\" value.";
}

function keyStateNotes(key) {
  const notes = [];
  // The page can be older than the end of the pause.
  if (key.paused && key.paused.until_ms > Date.now()) {
    const until = new Date(key.paused.until_ms).toLocaleString();
    notes.push(element("p", `Paused until ${until} (status ${key.paused.status})`, "flag"));
  }
  if (key.off_reason) {
    const reason = OFF_TEXT[key.off_reason.cause];
    notes.push(element("p", `Beaver turned this key off: ${reason}`, "flag"));
  }
  return notes;
}

// Off until the user turns it on and confirms the warning.
function rotationSwitch(provider) {
  const wrap = element("div", undefined, "key");
  const label = element("label", undefined, "toggle");
  const box = element("input");
  box.type = "checkbox";
  box.checked = provider.rotate;
  box.setAttribute("aria-label", `${ROTATE_LABEL}: ${provider.name}`);
  box.addEventListener("change", async () => {
    const rotate = box.checked;
    const body = { action: "set_rotate", id: provider.id, rotate };
    const agreed = !rotate || confirm(ROTATE_WARNING);
    if (!agreed || !(await change(body, "Saved."))) box.checked = provider.rotate;
  });
  label.append(box, element("span", ROTATE_LABEL));
  wrap.append(label, element("p", ROTATE_WARNING, "hint"));
  return wrap;
}
