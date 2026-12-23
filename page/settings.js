// The page's Settings tab. (Shape, size, zoom and moving the map are in index.html.)
"use strict";
(() => {
// the same as Settings::default() in src/settings.rs (a test there compares them)
const DEFAULTS = { "show": true, "shape": "square", "size": 320, "x": 3, "y": 67, "zoom": 0.5, "opacity": 0.95, "turn": false, "cone": true, "fps": 60, "recordable": true, "travel": true, "lumin": true, "eggs": true, "explore": true, "items": false, "aniimo": false, "alphas": true, "pin_size": 16, "collecting": false, "collect": [], "way": true, "walk": true, "sync": true, "key_done": 221, "key_skip": 219, "key_hold": 0, "key_skip_hold": 0, "pad_hold": 512, "pad_press": 1024, "pad_skip_hold": 131072, "pad_skip": 1024, "hint": true, "locked": false, "menu": true, "ticks": true, "keep_travel": true, "keep_lumin": true, "keep_alphas": true, "keep_eggs": true, "keep_explore": true, "keep_items": true, "full_map": true };
const fields = [...document.querySelectorAll("[data-key]:not(.key)")];
const keys = [...document.querySelectorAll(".key")];
let picking = null, touched = 0;
const said = document.getElementById("said");
for (const k of keys) {
  k.addEventListener("click", () => { picking = k; k.textContent = "Press a key…"; });
  k.addEventListener("blur", () => { if (picking === k) { picking = null; keyShown(k, k.value); } });
}
addEventListener("keydown", (e) => {
  if (!picking) return;
  e.preventDefault();
  const k = picking, code = e.keyCode === 27 ? 0 : e.keyCode;
  if ([16, 17, 18, 91].includes(code)) return;      // Shift, Ctrl, Alt and Windows are the game's and Windows' own
  picking = null;
  const other = keys.find((o) => o !== k);
  const changes = { [k.dataset.key]: code };
  // one key can't be both, unless they differ in what is held
  if (code && Number(other.value) === code && holdOf(k).value === holdOf(other).value) { changes[other.dataset.key] = 0; keyShown(other, 0); }
  keyShown(k, code);
  pairs();
  save(changes);
});
const holdOf = (k) => fields.find((f) => f.dataset.with === k.dataset.key);
function shown(f) {
  const out = f.parentElement.querySelector("output");
  if (out) out.textContent = "percent" in f.dataset ? `${Math.round(f.value * 100)}%` : `${f.value}${f.dataset.unit || ""}`;
}
function fill(settings) {
  const all = { ...DEFAULTS, ...(settings || {}) };
  for (const f of fields) {
    if (f.type === "checkbox") f.checked = all[f.dataset.key] === true; else f.value = String(all[f.dataset.key]);
    shown(f);
  }
  for (const k of keys) if (picking !== k) keyShown(k, all[k.dataset.key]);
  pairs();
}
// the controller's pairs that can't be chosen: a button with itself, LB + Xbox (Steam's menu), the other shortcut's pair
// (Settings::checked in src/settings.rs keeps to the same)
function pairs() {
  const of = (key) => fields.find((f) => f.dataset.key === key);
  for (const f of fields.filter((f) => f.dataset.pad)) {
    const partner = Number(of(f.dataset.pad).value), skip = f.dataset.key.startsWith("pad_skip");
    const [a, b] = (skip ? ["pad_hold", "pad_press"] : ["pad_skip_hold", "pad_skip"]).map((k) => Number(of(k).value));
    for (const o of f.options) {
      const v = Number(o.value), both = v | partner;
      const press = f.dataset.key === "pad_press" || f.dataset.key === "pad_skip";
      const off = press ? v === 0 : partner === 0;      // no button to press: any will do
      o.disabled = !off && (v === partner || both === (256 | 1024) || (b !== 0 && both === (a | b)));
    }
  }
  // the keyboard's: the same key for both only with something else held
  for (const k of keys) {
    const other = keys.find((o) => o !== k), same = Number(k.value) !== 0 && k.value === other.value;
    for (const o of holdOf(k).options) o.disabled = same && o.value === holdOf(other).value;
  }
}
const NAMES = { 0: "None", 8: "Backspace", 9: "Tab", 13: "Enter", 19: "Pause", 20: "Caps Lock", 32: "Space", 33: "Page Up", 34: "Page Down", 35: "End", 36: "Home", 37: "Left", 38: "Up", 39: "Right", 40: "Down", 45: "Insert", 46: "Delete", 106: "Num *", 107: "Num +", 109: "Num -", 110: "Num .", 111: "Num /", 144: "Num Lock", 145: "Scroll Lock", 186: ";", 187: "=", 188: ",", 189: "-", 190: ".", 191: "/", 192: "`", 219: "[", 220: "\\", 221: "]", 222: "'", 226: "<" };
function keyShown(k, code) {
  code = Number(code) || 0;
  k.value = String(code);
  k.textContent = NAMES[code] || (code >= 96 && code <= 105 ? `Num ${code - 96}` : code >= 112 && code <= 135 ? `F${code - 111}` : code >= 48 && code <= 90 ? String.fromCharCode(code) : `Key ${code}`);
}
const value = (f) => f.type === "checkbox" ? f.checked : f.type === "range" || "number" in f.dataset ? Number(f.value) : f.value;
let waiting = {}, timer = 0;
async function save(changes) {
  touched = Date.now();
  try { await alogs.save(changes); said.textContent = "Saved."; } catch (e) { said.textContent = String(e.message || e); }
}
// sliders save while they move, a few times a second, so the map over the game follows
function soon(key, v) {
  touched = Date.now();
  waiting[key] = v;
  if (!timer) timer = setTimeout(() => { const all = waiting; waiting = {}; timer = 0; save(all); }, 150);
}
for (const f of fields) f.addEventListener("input", () => { shown(f); pairs(); soon(f.dataset.key, value(f)); });
document.getElementById("reset").addEventListener("click", () => { const { collect, collecting, ...look } = DEFAULTS; fill({}); save(look); });      // what is being collected stays
fill({});
// with each look of the page, unless something was changed here a moment ago
window.settings_of = (s) => { if (Date.now() - touched > 2500) fill(s); };
})();
