// The page's Settings tab. (Shape, size, zoom and moving the map are in index.html.)
"use strict";
(() => {
// the same as Settings::default() in src/settings.rs (a test there compares them); x and y null: where the map starts
const DEFAULTS = { "show": true, "shape": "square", "size": 400, "x": null, "y": null, "zoom": 0.5, "opacity": 0.95, "turn": false, "cone": true, "fps": 60, "performance": "auto", "recordable": true, "travel": true, "lumin": true, "eggs": true, "explore": true, "items": false, "aniimo": false, "alphas": true, "rematches": "none", "pin_size": 16, "collecting": false, "collect": [], "lists_open": [], "way": true, "walk": true, "sync": true, "key_done": 221, "key_skip": 219, "key_hold": 0, "key_skip_hold": 0, "pad_hold": 0, "pad_press": 1, "pad_skip_hold": 0, "pad_skip": 2, "key_how": "press", "key_skip_how": "press", "pad_how": "double", "pad_skip_how": "double", "pad_icons": "auto", "hint": true, "locked": false, "menu": true, "ticks": true, "listed": true, "keep_travel": true, "keep_lumin": true, "keep_alphas": true, "keep_eggs": true, "keep_explore": true, "keep_items": true, "full_map": true, "full_map_other": false };
const fields = [...document.querySelectorAll("[data-key]:not(.key)")];
const keys = [...document.querySelectorAll(".key")];
let picking = null, touched = 0;
// what the game itself uses (src/controls.rs): its keys, its buttons alone, and its pairs of buttons
let game = { keys: [], alone: [], pairs: [] };
const paired = (a, b) => game.pairs.some(([x, y]) => x === Math.min(a, b) && y === Math.max(a, b));
const gameHas = (hold, press) => press !== 0 && (hold ? paired(hold, press) : game.alone.includes(press));
const clash = (key) => document.querySelector(`[data-clash~="${key}"]`);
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
  if (game.keys.includes(code) && howOf(k.dataset.key) === "press") { clash(k.dataset.key).textContent = `The game already uses ${keyName(code)}. Press another key, Esc for none, or choose another way to press it.`; return; }
  picking = null;
  const other = keys.find((o) => o !== k);
  const changes = { [k.dataset.key]: code };
  // one key can't be both, unless they differ in what is held
  if (code && Number(other.value) === code && holdOf(k).value === holdOf(other).value && howOf(k.dataset.key) === howOf(other.dataset.key)) { changes[other.dataset.key] = 0; keyShown(other, 0); }
  keyShown(k, code);
  pairs();
  save(changes);
});
// how the shortcut of this key or button is pressed
const howOf = (key) => fields.find((f) => f.dataset.how === key).value;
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
  for (const f of fields.filter((f) => f.dataset.key === "pad_press" || f.dataset.key === "pad_skip")) {
    const partner = Number(of(f.dataset.pad).value), skip = f.dataset.key.startsWith("pad_skip");
    const [a, b] = (skip ? ["pad_hold", "pad_press"] : ["pad_skip_hold", "pad_skip"]).map((k) => Number(of(k).value));
    for (const o of f.options) {
      const v = Number(o.value), both = v | partner;
      // (why, for the picker to say: buttons.js)
      o.dataset.why = v === 0 ? "" : v === partner ? "held" : both === (256 | 1024) ? "steam" : b !== 0 && both === (a | b) && howOf("pad_press") === howOf("pad_skip") ? (skip ? "mark" : "skip") : howOf(f.dataset.key) === "press" && gameHas(partner, v) ? "game" : "";
      o.disabled = o.dataset.why !== "";
    }
  }
  pickersShown();
  // one that was set before and is the game's too: it stays, and says so
  if (!picking) for (const at of document.querySelectorAll("[data-clash]")) {
    const [key, pad] = at.dataset.clash.split(" "), code = Number(document.querySelector(`[data-key="${key}"]`).value), press = Number(of(pad).value), hold = Number(of(of(pad).dataset.pad).value);
    const once = howOf(key) === "press", padOnce = howOf(pad) === "press";
    const two = [...(game.keys.includes(code) ? [keyName(code)] : []), ...(gameHas(hold, press) ? [[...(hold ? [button(hold), " + "] : []), button(press)]] : [])];
    const both = two.length && (game.keys.includes(code) && once || gameHas(hold, press) && padOnce);
    at.replaceChildren(...(two.length ? ["The game also uses ", ...two.flatMap((t, i) => [...(i ? [" and "] : []), ...[t].flat()]), both ? ", so both happen when you press it." : " and still reacts to each press."] : []));
  }
}
// anything can be held: what is pressed with it goes when the two can't be together, and another is chosen then
function held(f) {
  const key = f.dataset.with || f.dataset.how;
  if (keys.some((k) => k.dataset.key === key)) {
    const k = keys.find((k) => k.dataset.key === key), other = keys.find((o) => o !== k);
    if (Number(k.value) && k.value === other.value && holdOf(k).value === holdOf(other).value && howOf(k.dataset.key) === howOf(other.dataset.key)) { keyShown(k, 0); soon(k.dataset.key, 0); }
  } else if (f.dataset.key === "pad_hold" || f.dataset.key === "pad_skip_hold" || f.dataset.how) {
    const press = fields.find((p) => p.dataset.key === (f.dataset.how || f.dataset.pad));
    if (press.selectedOptions[0]?.disabled) { press.value = "0"; soon(press.dataset.key, 0); pairs(); }
  }
}
const NAMES = { 0: "None", 8: "Backspace", 9: "Tab", 13: "Enter", 19: "Pause", 20: "Caps Lock", 32: "Space", 33: "Page Up", 34: "Page Down", 35: "End", 36: "Home", 37: "Left", 38: "Up", 39: "Right", 40: "Down", 45: "Insert", 46: "Delete", 106: "Num *", 107: "Num +", 109: "Num -", 110: "Num .", 111: "Num /", 144: "Num Lock", 145: "Scroll Lock", 186: ";", 187: "=", 188: ",", 189: "-", 190: ".", 191: "/", 192: "`", 219: "[", 220: "\\", 221: "]", 222: "'", 226: "<" };
function keyShown(k, code) {
  code = Number(code) || 0;
  k.value = String(code);
  k.textContent = keyName(code);
}
function keyName(code) {
  return NAMES[code] || (code >= 96 && code <= 105 ? `Num ${code - 96}` : code >= 112 && code <= 135 ? `F${code - 111}` : code >= 48 && code <= 90 ? String.fromCharCode(code) : `Key ${code}`);
}
const value = (f) => f.type === "checkbox" ? f.checked : f.type === "range" || "number" in f.dataset ? Number(f.value) : f.value;
let waiting = {}, timer = 0;
// The file as last read (null: not yet). The program brings one of an older version up to this one (VERSION in
// src/settings.rs) when it next starts, and by then it can't tell what was chosen here from what was left as it came. So
// what is saved before that says it (index.html saves by this too):
// - Into an empty file, a new install's: with the version. All that isn't in it is as it comes now.
// - The map's size, where size and place are as they came before version 4 (WAS): with the place, null, where it starts
//   now. With the size alone changed the map would stay where it started then.
// - A controller shortcut into a file older than version 3: with all parts of both, as they are shown (`steps`), and the
//   version that was about them (PADS). Not this one: the program would leave out the steps after that, for the map's
//   size and place. (The one step before them is the switch for screenshots, turned on once.)
const VERSION = 4, PADS = 3, PAD = ["pad_hold", "pad_press", "pad_how", "pad_skip_hold", "pad_skip", "pad_skip_how"], WAS = { size: 320, x: 3, y: 67 };
let stored = null;
// The controller's shortcuts as the program will have them once it has started with this file: its own two steps for them
// (migrate in src/settings.rs). Left as they came they are the ones of now; of one changed in part, the rest is as it came
// then.
function steps(file) {
  const version = file.settings_version || 0, all = { ...file };
  const step = (was, stays) => {
    const had = { ...all }, left = !stays && Object.keys(was).every((k) => (had[k] ?? was[k]) === was[k]);
    for (const k in was) if (left) delete all[k]; else all[k] ??= was[k];
    return left;
  };
  // up to 0.5.13: RB and RT, each with the Xbox button
  if (version < 2 && !step({ pad_hold: 512, pad_press: 1024, pad_skip_hold: 131072, pad_skip: 1024 })) all.pad_how = all.pad_skip_how = "press";
  // up to 0.5.19: the sticks' buttons, tapped and then held; one stays where the other shortcut has the button it would get
  if (version < PADS) {
    const mark = [all.pad_skip_hold, all.pad_skip].includes(DEFAULTS.pad_press), skip = [all.pad_hold, all.pad_press].includes(DEFAULTS.pad_skip);
    step({ pad_hold: 0, pad_press: 64, pad_how: "double_hold" }, mark);
    step({ pad_skip_hold: 0, pad_skip: 128, pad_skip_how: "double_hold" }, skip);
  }
  return all;
}
window.steps = steps;
function whole(changes) {
  if (!stored) return changes;
  if (!Object.keys(stored).length) return { settings_version: VERSION, ...changes };
  const version = stored.settings_version || 0;
  if (version < 4 && "size" in changes && Object.keys(WAS).every((k) => (stored[k] ?? WAS[k]) === WAS[k])) changes = { x: null, y: null, ...changes };
  if (version < PADS && PAD.some((k) => k in changes)) changes = { settings_version: PADS, ...(version < 1 && { recordable: true }), ...Object.fromEntries(PAD.map((k) => [k, value(fields.find((f) => f.dataset.key === k))])), ...changes };
  return changes;
}
window.whole = whole;
window.keyName = keyName;
async function save(changes) {
  touched = Date.now();
  changes = whole(changes);
  try { await alogs.save(changes); said.textContent = "Saved."; } catch (e) { said.textContent = String(e.message || e); }
}
// sliders save while they move, a few times a second, so the map over the game follows
function soon(key, v) {
  touched = Date.now();
  waiting[key] = v;
  if (!timer) timer = setTimeout(() => { const all = waiting; waiting = {}; timer = 0; save(all); }, 150);
}
for (const f of fields) f.addEventListener("input", () => { shown(f); pairs(); soon(f.dataset.key, value(f)); held(f); });
// what is being collected stays; with the version, as nothing in the file is an older one's then
document.getElementById("reset").addEventListener("click", () => { const { collect, collecting, ...look } = DEFAULTS; fill({}); save({ ...look, settings_version: VERSION }); });
fill({});
// with each look of the page, unless something was changed here a moment ago
window.controls_of = (s) => {
  const c = s.status?.controls; if (c?.keys) game = c;
  const p = s.status?.performance; document.getElementById("level").textContent = p && value(document.querySelector('[data-key="performance"]')) === "auto" ? ` (now: ${p})` : "";
};
window.settings_of = (s) => { stored = s || {}; if (Date.now() - touched > 2500) fill(steps(stored)); };
})();
