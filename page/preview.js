// The game's minimap and the player's own map beside the pin size, as src/preview.rs sends them. The pins are drawn here, the way
// src/draw.rs draws them, so they follow the slider at once.
"use strict";
(() => {
const box = document.getElementById("sizes"), game = document.getElementById("ingame"), canvas = document.getElementById("preview"), note = document.getElementById("previewed"), size = document.querySelector('[data-key="pin_size"]');
let now = null, asked = 0;
const load = (src) => new Promise((done) => { const i = new Image(); i.onload = () => done(i); i.onerror = () => done(null); i.src = src; });

function draw() {
  box.hidden = !now;
  note.textContent = now ? "Both are the size they are on your screen in the game, from where you last were. Your pins change as you move the slider." : "To compare your pins with the game's icons here, open the game and wait until the map follows you.";
  if (!now) return;
  // the game's pixels on the screen's own: as big here as there; what doesn't fit is cut off at the sides
  const dpr = devicePixelRatio || 1, wide = Math.min(now.w, Math.floor(box.clientWidth * dpr) || now.w);
  const sized = (c, w, h) => { c.width = w; c.height = h; c.style.width = `${w / dpr}px`; c.style.height = `${h / dpr}px`; };
  const [shot, gw, gh] = now.game;
  sized(game, gw, gh);
  if (shot) game.getContext("2d").drawImage(shot, 0, 0);
  sized(canvas, wide, now.h);
  const to = canvas.getContext("2d");
  to.imageSmoothingQuality = "high";
  to.translate(Math.round((wide - now.w) / 2), 0);
  if (now.art) to.drawImage(now.art, 0, 0);
  const pin = Number(size.value) * now.ui, r = pin / 2;
  const put = (icon, across, x, y, pale, grey) => {
    const [image, w, h] = now.icons[icon] || [];
    if (!image) return;
    const k = across / Math.max(w, h);
    // (picked up and not back yet: src/draw.rs Shade, DIM)
    to.globalAlpha = grey ? 0.65 : pale ? 0.4 : 1;
    to.filter = grey ? "grayscale(1) brightness(0.7)" : "none";
    to.drawImage(image, x - w * k / 2, y - h * k / 2, w * k, h * k);
    to.globalAlpha = 1;
    to.filter = "none";
  };
  for (const p of now.pins) {
    if (p.page) { put(p.icon, r * 1.1, p.x - r * 0.62, p.y - r * 0.62, p.done || p.level !== 0); continue; }
    if (!now.icons[p.icon]?.[0]) continue;
    put(p.icon, pin, p.x, p.y, p.level !== 0, p.grey);
    const b = now.icons[p.badge];
    if (b) put(p.badge, pin * 0.55, p.x - r * 1.05 + pin * 0.55 * b[1] / Math.max(b[1], b[2]) / 2, p.y + r * 0.45, p.level !== 0, p.grey);
    if (p.level) updown(to, p.x + r * 0.62, p.y - r * 0.62, r * 0.42, p.level > 0);
    if (p.done) tick(to, p.x + r * 0.62, p.y + r * 0.62, r * 0.42);
  }
}
function tick(to, x, y, r) {
  to.beginPath(); to.arc(x, y, r, 0, 7); to.fillStyle = "rgb(122 205 70)"; to.fill();
  to.lineWidth = Math.max(1, r * 0.18); to.strokeStyle = "rgb(20 40 20 / 0.9)"; to.stroke();
  to.beginPath(); to.moveTo(x - r * 0.5, y); to.lineTo(x - r * 0.12, y + r * 0.4); to.lineTo(x + r * 0.52, y - r * 0.38);
  to.lineWidth = Math.max(1.2, r * 0.3); to.lineCap = to.lineJoin = "round"; to.strokeStyle = "#fff"; to.stroke();
}
function updown(to, x, y, r, up) {
  const s = up ? -1 : 1;
  to.beginPath(); to.moveTo(x, y + s * r); to.lineTo(x - r * 0.95, y - s * r * 0.65); to.lineTo(x + r * 0.95, y - s * r * 0.65); to.closePath();
  to.fillStyle = up ? "rgb(125 205 255)" : "rgb(150 96 52)"; to.fill();
  to.lineWidth = Math.max(1, r * 0.22); to.strokeStyle = "rgb(20 20 20 / 0.9)"; to.stroke();
}
size.addEventListener("input", draw);
document.getElementById("reset").addEventListener("click", draw);
addEventListener("resize", draw);

// with each look of the page
window.preview_of = async (s) => {
  if (canvas.closest("[data-panel]").hidden) return;
  if (Date.now() - asked > 2500) { asked = Date.now(); alogs.command("preview", now ? { have: now.id } : {}).catch(() => {}); }
  const p = s.status?.preview;
  if (p?.art && p.id !== now?.id) {
    const icons = Object.fromEntries(await Promise.all(Object.entries(p.icons).map(async ([i, [src, w, h]]) => [i, [await load(src), w, h]])));
    now = { ...p, icons, art: await load(p.art), game: [await load(p.game[0]), p.game[1], p.game[2]] };
    asked = 0;      // told at the next look that it is here
  }
  draw();
};
})();
