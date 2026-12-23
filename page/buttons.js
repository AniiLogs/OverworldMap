// A controller's buttons as icons: the ones src/icons.rs has for the player's controller, in the text's colour, and
// their names until it has sent them. And the settings' pickers of a button: a <select> can't show pictures, so each is
// kept, hidden, for its value, with a button and a list of icons in its place.
"use strict";
const NAMED = { 256: "LB", 512: "RB", 65536: "LT", 131072: "RT", 64: "LS", 128: "RS", 1024: "Xbox", 32: "View", 16: "Menu", 4096: "A", 8192: "B", 16384: "X", 32768: "Y", 1: "D-pad up", 2: "D-pad down", 4: "D-pad left", 8: "D-pad right" };
let icons = {}, iconSet = "", iconsAsked = 0;

function button(bit) {
  const at = document.createElement("span"), [mask, name] = icons[bit] || [null, NAMED[bit] || ""];
  if (!mask) { at.textContent = name; return at; }
  at.className = "pad";
  at.setAttribute("role", "img");
  at.setAttribute("aria-label", name);
  at.title = name;
  at.style.maskImage = `url(${mask})`;
  return at;
}

// why a button can't be the one to press (settings.js pairs()), with what is held
const WHY = {
  held: (hold, press) => [button(press), " is already the button you hold."],
  steam: (hold, press) => [button(hold), " + ", button(press), " opens Steam's menu."],
  game: (hold, press) => ["The game already uses ", ...(hold ? [button(hold), " + "] : []), button(press), "."],
  mark: (hold, press) => [...(hold ? [button(hold), " + "] : []), button(press), " is already used for Mark as collected or completed."],
  skip: (hold, press) => [...(hold ? [button(hold), " + "] : []), button(press), " is already used for Skip for now."],
};
const pickers = [];
let opened = null;
for (const select of document.querySelectorAll("select[data-pad]")) {
  const box = document.createElement("div"), face = document.createElement("button"), list = document.createElement("div");
  box.className = "picker";
  face.type = "button";
  face.setAttribute("aria-haspopup", "listbox");
  list.className = "choices"; list.hidden = true;
  list.setAttribute("role", "listbox");
  list.setAttribute("aria-label", select.getAttribute("aria-label"));
  select.before(box);
  box.append(face, list, select);
  const why = document.createElement("p");
  why.className = "why note";
  why.setAttribute("role", "status");
  select.hidden = true;
  const open = (on) => {
    if (on && opened && opened !== open) opened(false);
    opened = on ? open : opened === open ? null : opened;
    list.hidden = !on;
    face.setAttribute("aria-expanded", String(on));
    if (on) { why.replaceChildren(); fill(); (list.querySelector('[aria-selected="true"]') || list.querySelector("button"))?.focus(); }
  };
  const fill = () => list.replaceChildren(...[...select.options].map((o) => {
    const one = document.createElement("button"), bit = Number(o.value);
    one.type = "button";
    one.setAttribute("role", "option");
    one.setAttribute("aria-selected", String(o.selected));
    // (not `disabled`: it can still be pointed at, and says why it can't be chosen)
    if (o.disabled) one.setAttribute("aria-disabled", "true");
    const say = () => why.replaceChildren(...(o.disabled ? WHY[o.dataset.why](Number(document.querySelector(`[data-key="${select.dataset.pad}"]`).value), bit) : []));
    one.addEventListener("pointerenter", say);
    one.addEventListener("focus", say);
    one.addEventListener("pointerleave", () => why.replaceChildren());
    if (bit) one.append(button(bit)); else { one.className = "words"; one.textContent = o.textContent; }
    one.addEventListener("click", () => { if (o.disabled) { say(); return; } select.value = o.value; open(false); face.focus(); select.dispatchEvent(new Event("input")); });
    return one;
  }), why);
  face.addEventListener("click", () => open(list.hidden));
  box.addEventListener("keydown", (e) => {
    if (list.hidden) return;
    if (e.key === "Escape") { open(false); face.focus(); return; }
    const all = [...list.querySelectorAll("button")], by = { ArrowRight: 1, ArrowLeft: -1, ArrowDown: 4, ArrowUp: -4 }[e.key];
    if (!by) return;
    e.preventDefault();
    all[Math.min(all.length - 1, Math.max(0, all.indexOf(document.activeElement) + by))]?.focus();
  });
  pickers.push(() => {
    const bit = Number(select.value), held = select.dataset.key === "pad_press" || select.dataset.key === "pad_skip" ? Number(document.querySelector(`[data-key="${select.dataset.pad}"]`).value) : 0;
    // something to hold and nothing to press yet: it still wants choosing
    face.replaceChildren(bit ? button(bit) : held ? "Choose…" : select.selectedOptions[0]?.textContent || "");
    face.setAttribute("aria-label", `${select.getAttribute("aria-label")}: ${bit ? icons[bit]?.[1] || NAMED[bit] : "none"}`);
  });
}
document.addEventListener("pointerdown", (e) => { if (opened && !e.target.closest(".picker")) opened(false); });
function pickersShown() { for (const show of pickers) show(); }

// with each look of the page
window.buttons_of = (s) => {
  const pad = s.status?.pad;
  if (!pad) return;
  const MAKE = { xbox: "an Xbox controller, or one that works like it", ps5: "a PlayStation 5 controller", ps4: "a PlayStation 4 controller", switch: "a Nintendo Switch controller" };
  document.getElementById("padfound").textContent = document.querySelector('[data-key="pad_icons"]').value === "auto" ? `Automatic uses the icons of the controller that's connected. Now: ${MAKE[pad.found] || MAKE.xbox}.` : "";
  if (pad.set !== iconSet) {
    if (pad.icons) {
      [icons, iconSet, iconsAsked] = [pad.icons, pad.set, 0];
      for (const at of document.querySelectorAll("[data-button]")) at.replaceChildren(button(Number(at.dataset.button)));
      pickersShown();
    } else if (Date.now() - iconsAsked > 2500) {
      iconsAsked = Date.now();
      alogs.command("icons", { have: iconSet }).catch(() => {});
    }
  }
};
