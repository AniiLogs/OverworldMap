//! The map over the game, up to 60 times a second and only while something moved. What a frame needs is made ready
//! before (the art around the player at the size shown, with its pins: a `Sheet`, drawn on a thread of its own), so a
//! frame is one copy out of it plus the arrow. Nothing here reads the game: more frames never mean more pictures of it.

use crate::follow::{Seen, Shared, below_normal};
use crate::route::Shown;
use crate::settings::{START, Settings};
use crate::world::{Pin, World};
use alogs_capture::layered::{self, Layered, Mouse};
use alogs_sanctum::cv::Mat;
use alogs_sanctum::overlay::text;
use alogs_sanctum::vision::{P2, ui_scale};
use std::collections::HashSet;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use tiny_skia::{Color, FillRule, FilterQuality, GradientStop, Mask, Paint, PathBuilder, Pixmap, PixmapMut, PixmapPaint, PixmapRef, Point, RadialGradient, SpreadMode, Stroke, Transform};

/// How fast the shown place closes in on the read one: a critically damped spring (no overshoot, no sudden change of
/// speed), the motion Genshin-helper's radar has (github.com/tuanminh26596/Genshin-helper, MIT).
const SPRING: f64 = 14.0;
/// Further than this (map pixels) is a teleport: shown at once.
const JUMP: f64 = 60.0;
/// The place read is this old at most when it is carried on along the player's speed.
const AHEAD: f64 = 0.15;

/// The same for which way the player and the camera look. (They are read 30 times a second. Closing in on each reading
/// by a share of what was left, the arrow went nearly twice as far in one frame as in the next, over and over, while
/// the camera turned evenly: `an_even_turn_is_shown_evenly`.)
const TURN: f64 = 36.0;

/// One step of the spring towards `target`: (place, speed).
pub fn spring(at: f64, speed: f64, target: f64, dt: f64) -> (f64, f64) {
    springs(SPRING, at, speed, target, dt)
}

/// The same, as stiff as told.
fn springs(k: f64, at: f64, speed: f64, target: f64, dt: f64) -> (f64, f64) {
    let x = at - target;
    let e = (-k * dt).exp();
    (target + (x + (speed + k * x) * dt) * e, (speed - (speed + k * x) * k * dt) * e)
}

/// The shortest way from one angle to another, in degrees.
fn way(to: f64, from: f64) -> f64 {
    (to - from + 540.0).rem_euclid(360.0) - 180.0
}

/// What is shown now, gliding after what was read.
#[derive(Default)]
struct Glide {
    scene: i64,
    at: Option<P2>,
    speed: P2,
    heading: Option<f64>,
    camera: Option<f64>,
    /// How fast the two turn, degrees a second.
    turning: (f64, f64),
}

impl Glide {
    /// A step of `dt` seconds; whether anything moved.
    fn step(&mut self, seen: &Seen, now: Instant, dt: f64) -> bool {
        let (Some(world), Some(place)) = (&seen.world, seen.place) else {
            return std::mem::take(&mut self.at).is_some();
        };
        let ahead = seen.at.map_or(0.0, |t| now.saturating_duration_since(t).as_secs_f64()).min(AHEAD);
        let target = (place.0 + seen.speed.0 * ahead, place.1 + seen.speed.1 * ahead);
        let mut moved = false;
        match self.at {
            Some(at) if self.scene == world.region.scene && (at.0 - target.0).hypot(at.1 - target.1) <= JUMP => {
                // at rest: held still, so a standing player's map doesn't shiver
                if (at.0 - target.0).hypot(at.1 - target.1) > 0.12 || self.speed.0.hypot(self.speed.1) > 0.6 {
                    let (x, vx) = spring(at.0, self.speed.0, target.0, dt);
                    let (y, vy) = spring(at.1, self.speed.1, target.1, dt);
                    (self.at, self.speed) = (Some((x, y)), (vx, vy));
                    moved = true;
                } else {
                    self.speed = (0.0, 0.0);
                }
            }
            _ => {
                (self.at, self.speed, self.scene) = (Some(target), (0.0, 0.0), world.region.scene);
                moved = true;
            }
        }
        for (shown, speed, read) in [(&mut self.heading, &mut self.turning.0, seen.heading), (&mut self.camera, &mut self.turning.1, seen.camera)] {
            match (*shown, read) {
                (Some(s), Some(r)) if way(r, s).abs() > 0.25 || speed.abs() > 4.0 => {
                    let (to, v) = springs(TURN, 0.0, *speed, way(r, s), dt);
                    (*shown, *speed) = (Some((s + to).rem_euclid(360.0)), v);
                    moved = true;
                }
                (Some(_), Some(_)) => *speed = 0.0,
                (None, Some(r)) => {
                    (*shown, *speed) = (Some(r), 0.0);
                    moved = true;
                }
                (Some(_), None) => {
                    (*shown, *speed) = (None, 0.0);
                    moved = true;
                }
                _ => {}
            }
        }
        moved
    }
}

/// How the map is drawn: what a sheet is made for.
#[derive(Clone, PartialEq)]
struct Look {
    scene: i64,
    /// The map's side, and screen pixels a map pixel.
    side: usize,
    scale: f64,
    pin: f64,
    settings: Settings,
    /// The route's version: which pins are collected and left out.
    route: u64,
    /// The version of the pins' marks (height.rs): those the player can't walk to are drawn faint, marked up or down.
    marks: u64,
    /// The café's ground is golden: its tea party is on (party.rs).
    party: bool,
}

impl Look {
    fn new(s: &Settings, world: &World, client: (i32, i32, i32, i32), route: u64, marks: u64) -> Look {
        let (ui, side) = (ui_scale(client.2.max(1) as usize, client.3.max(1) as usize), side_of(s, client));
        // a smaller art (Astra's) covers more world a pixel: the same zoom shows as much of each world as its own minimap
        Look { scene: world.region.scene, side, scale: s.zoom * ui, pin: s.pin_size * ui, settings: s.clone(), route, marks, party: world.region.scene == crate::party::SCENE && crate::party::on() }
    }
}

/// The art around a place, at the size shown, opaque; with the pins on it while north is up.
pub struct Sheet {
    look: Look,
    centre: P2,
    side: usize,
    data: Vec<u8>,
}

impl Sheet {
    fn make(world: &World, look: Look, centre: P2, hidden: &HashSet<usize>, done: &HashSet<usize>, marks: &[i8]) -> Sheet {
        let reach = if look.settings.turn { look.side as f64 * std::f64::consts::SQRT_2 } else { look.side as f64 };
        let side = (reach + look.side as f64 * 0.6).ceil() as usize + 4;
        let mut data = vec![0u8; side * side * 4];
        art_into(&world.art, centre, look.scale, side, &mut data);
        if look.party && let Some(mut to) = PixmapMut::from_bytes(&mut data, side as u32, side as u32) {
            golden(&mut to, world, centre, look.scale);
        }
        if !look.settings.turn
            && let Some(mut to) = PixmapMut::from_bytes(&mut data, side as u32, side as u32)
        {
            pins(&mut to, world, &look, hidden, done, marks, |x, y| ((x - centre.0) * look.scale + side as f64 / 2.0, (y - centre.1) * look.scale + side as f64 / 2.0));
        }
        Sheet { look, centre, side, data }
    }

    /// Still good for this place: all of the map shown lies on it, with room to spare.
    fn holds(&self, look: &Look, at: P2) -> bool {
        self.look == *look && self.off(at) < look.side as f64 * 0.27
    }

    fn off(&self, at: P2) -> f64 {
        (at.0 - self.centre.0).abs().max((at.1 - self.centre.1).abs()) * self.look.scale
    }
}

/// The café's ground golden with a pale edge, as the game's full map has it during the tea party (party.rs).
fn golden(to: &mut PixmapMut, world: &World, centre: P2, scale: f64) {
    let (x0, kx, y0, ky) = world.region.lies;
    let middle = f64::from(to.width()) / 2.0;
    let mut b = PathBuilder::new();
    for (i, (x, z)) in crate::party::OUTLINE.into_iter().enumerate() {
        let at = (((x0 + x * kx - centre.0) * scale + middle) as f32, ((y0 - z * ky - centre.1) * scale + middle) as f32);
        if i == 0 { b.move_to(at.0, at.1) } else { b.line_to(at.0, at.1) }
    }
    b.close();
    let Some(path) = b.finish() else { return };
    let mut paint = Paint { anti_alias: true, ..Paint::default() };
    paint.set_color_rgba8(250, 205, 90, 90);
    to.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
    paint.set_color_rgba8(255, 240, 150, 255);
    let line = Stroke { width: (scale * 1.1).clamp(1.5, 5.0) as f32, line_join: tiny_skia::LineJoin::Round, ..Stroke::default() };
    to.stroke_path(&path, &paint, &line, Transform::identity(), None);
}

/// The art (BGR) around `centre` at `scale`, as RGBA; outside the art, its dark ground. Shrunk art is averaged: each
/// pixel is the mean of n x n places of the art, each between its four pixels. A place's share along x is the same in
/// every row and along y in every column, so each row of the art is mixed along x once (and kept for the next pixel
/// rows that need it) and those rows then along y: the same sums as place by place (`art_place_by_place` in the tests,
/// which this must equal to the last bit). A sheet on a 1440p screen then takes 4 to 28 ms where it took 21 to 242
/// (zoom_cost, 21 Dec 2026): the time a new zoom's sharp picture is behind the wheel.
fn art_into(art: &Mat, centre: P2, scale: f64, side: usize, out: &mut [u8]) {
    let n = if scale < 0.75 { (1.0 / scale).ceil().min(4.0) as usize } else { 1 };
    // along one axis, for each pixel's n places: the art pixel before it and how far past it in 16ths; none off the art
    let along = |c: f64, len: usize| -> Vec<Option<(usize, u32)>> {
        (0..side * n).map(|k| {
            let at = c + ((k / n) as f64 + ((k % n) as f64 + 0.5) / n as f64 - side as f64 / 2.0) / scale - 0.5;
            let before = at.floor();
            (before >= 0.0 && before as usize + 1 < len).then(|| (before as usize, ((at - before) * 16.0) as u32))
        }).collect()
    };
    let (xs, ys) = (along(centre.0, art.w), along(centre.1, art.h));
    // a row of the art mixed along x: for each pixel, the sum over its n places (x 16)
    let mixed = |r: usize, to: &mut [u32]| {
        let line = &art.data[r * art.w * 3..(r + 1) * art.w * 3];
        for (o, places) in to.chunks_exact_mut(3).zip(xs.chunks_exact(n)) {
            let mut sum = [0u32; 3];
            for place in places {
                match *place {
                    Some((x, fx)) => {
                        for (c, v) in sum.iter_mut().enumerate() {
                            *v += u32::from(line[x * 3 + c]) * (16 - fx) + u32::from(line[x * 3 + 3 + c]) * fx;
                        }
                    }
                    None => sum.iter_mut().for_each(|v| *v += GROUND * 16),
                }
            }
            o.copy_from_slice(&sum);
        }
    };
    // the mixed rows last used, by their number: a pixel row needs those of its n places, and the next one mostly the same
    const KEPT: usize = 16;
    let mut rows: Vec<(usize, Vec<u32>)> = (0..KEPT).map(|_| (usize::MAX, vec![0u32; side * 3])).collect();
    let mut sum = vec![0u32; side * 3];
    let d = (n * n) as u32 * 256;
    for (row, places) in out.chunks_exact_mut(side * 4).zip(ys.chunks_exact(n)) {
        sum.fill(0);
        for place in places {
            let Some((y, fy)) = *place else {
                sum.iter_mut().for_each(|v| *v += n as u32 * GROUND * 256);
                continue;
            };
            for (r, share) in [(y, 16 - fy), (y + 1, fy)] {
                if share == 0 {
                    continue;
                }
                let kept = &mut rows[r % KEPT];
                if kept.0 != r {
                    mixed(r, &mut kept.1);
                    kept.0 = r;
                }
                for (v, m) in sum.iter_mut().zip(&kept.1) {
                    *v += m * share;
                }
            }
        }
        for (p, v) in row.chunks_exact_mut(4).zip(sum.chunks_exact(3)) {
            p.copy_from_slice(&[(v[2] / d) as u8, (v[1] / d) as u8, (v[0] / d) as u8, 255]);
        }
    }
}

/// What lies outside the art: a dark grey.
const GROUND: u32 = 20;

/// The Journey Journal's pages that lie at another pin's very place (World::beside), each with the first pin there that
/// `shows`: the page is a small mark on that pin while both show, not a pin over it.
fn pages_on(world: &World, shows: impl Fn(usize) -> bool) -> Vec<(usize, usize)> {
    world.beside.iter().filter(|(page, _)| shows(*page)).filter_map(|(page, there)| Some((*page, *there.iter().find(|j| shows(**j))?))).collect()
}

/// A page's mark on a pin at (x, y), `r` half the pin's width: its middle and its width. The pin's upper left; its
/// Alpha badge is at the lower left, its tick at the lower right, up or down at the upper right.
fn page_mark(x: f64, y: f64, r: f64) -> (P2, f64) {
    ((x - r * 0.62, y - r * 0.62), r * 1.1)
}

/// A pin's picture at the size it is drawn (`across` its longer side), faint or not, made once and kept: drawn from
/// the picture as it is, made smaller each time, a pin took 38 millionths of a second, 44 ms for the 1159 of a 4K map
/// zoomed all the way out (full_map_drawing_cost, 22 Dec 2026).
fn sprite(world: &World, icon: usize, across: f64, faint: bool) -> Option<Arc<Pixmap>> {
    static KEPT: Mutex<Option<std::collections::HashMap<(usize, usize, u32, bool), Arc<Pixmap>>>> = Mutex::new(None);
    let from = world.icons.get(icon).and_then(Option::as_ref)?;
    let key = (world.icons.as_ptr() as usize, icon, (across * 8.0).round() as u32, faint);
    let mut kept = KEPT.lock().unwrap();
    let kept = kept.get_or_insert_with(Default::default);
    if let Some(s) = kept.get(&key) {
        return Some(s.clone());
    }
    // (another world's, another size: the old ones go)
    if kept.len() > 4000 {
        kept.clear();
    }
    let k = (across / f64::from(from.width().max(from.height()))) as f32;
    let mut made = Pixmap::new(((f64::from(from.width()) * f64::from(k)).ceil() as u32).max(1), ((f64::from(from.height()) * f64::from(k)).ceil() as u32).max(1))?;
    let paint = PixmapPaint { quality: FilterQuality::Bilinear, opacity: if faint { 0.4 } else { 1.0 }, ..PixmapPaint::default() };
    made.draw_pixmap(0, 0, from.as_ref(), &paint, Transform::from_scale(k, k), None);
    let made = Arc::new(made);
    kept.insert(key, made.clone());
    Some(made)
}

/// A picture (`sprite`) put on the drawing with its corner at (x, y), whole pixels: over what is there.
fn stamp(to: &mut PixmapMut, s: &Pixmap, x: i32, y: i32) {
    let (w, h, sw, sh) = (to.width() as i32, to.height() as i32, s.width() as i32, s.height() as i32);
    let (x0, y0, x1, y1) = (x.max(0), y.max(0), (x + sw).min(w), (y + sh).min(h));
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    let (src, dst) = (s.data(), to.data_mut());
    let n = (x1 - x0) as usize * 4;
    for py in y0..y1 {
        let (si, di) = (((py - y) * sw + (x0 - x)) as usize * 4, (py * w + x0) as usize * 4);
        for (d, s) in dst[di..di + n].chunks_exact_mut(4).zip(src[si..si + n].chunks_exact(4)) {
            match s[3] {
                0 => {}
                255 => d.copy_from_slice(s),
                a => {
                    let under = 255 - u32::from(a);
                    for c in 0..4 {
                        d[c] = (u32::from(s[c]) + (u32::from(d[c]) * under + 127) / 255).min(255) as u8;
                    }
                }
            }
        }
    }
}

fn pins(to: &mut PixmapMut, world: &World, look: &Look, hidden: &HashSet<usize>, done: &HashSet<usize>, marks: &[i8], place: impl Fn(f64, f64) -> P2) {
    pins_as(to, world, look, hidden, done, marks, place, false);
}

/// `pins`; `stamped`: each pin's picture from `sprite`, at whole pixels (the pins over the full map, which are many,
/// lie in a window put at whole pixels anyway, and are drawn again as the map moves).
#[allow(clippy::too_many_arguments)]
fn pins_as(to: &mut PixmapMut, world: &World, look: &Look, hidden: &HashSet<usize>, done: &HashSet<usize>, marks: &[i8], place: impl Fn(f64, f64) -> P2, stamped: bool) {
    let (w, h, r) = (f64::from(to.width()), f64::from(to.height()), look.pin / 2.0);
    let paint = PixmapPaint { quality: FilterQuality::Bilinear, ..PixmapPaint::default() };
    let faint = PixmapPaint { opacity: 0.4, ..paint };
    // (a picture `across` its longer side with its corner at (left, top): stamped, or drawn made smaller)
    let put = |to: &mut PixmapMut, icon: usize, across: f64, left: f64, top: f64, pale: bool| {
        if stamped {
            if let Some(s) = sprite(world, icon, across, pale) {
                stamp(to, &s, left.round() as i32, top.round() as i32);
            }
        } else if let Some(from) = world.icons.get(icon).and_then(Option::as_ref) {
            let k = (across / f64::from(from.width().max(from.height()))) as f32;
            to.draw_pixmap(0, 0, from.as_ref(), if pale { &faint } else { &paint }, Transform::from_translate(left as f32, top as f32).pre_scale(k, k), None);
        }
    };
    // what is being collected shows whatever its layer's switch says; collected ones don't
    let chosen: Vec<bool> = world.kinds.iter().map(|k| look.settings.kinds().contains(&k.id)).collect();
    let shows = |i: usize| !hidden.contains(&i) && (look.settings.shows(&world.pins[i]) || chosen[world.pins[i].kind]);
    let on = pages_on(world, shows);
    let on_sheet = |x: f64, y: f64| x >= -r && y >= -r && x <= w + r && y <= h + r;
    // the Journal's pages first: they are ours, and what the game's own map pins (a Lumin Amber a few metres off) lies
    // over them, not under
    for pages in [true, false] {
        for (i, p) in world.pins.iter().enumerate() {
            if p.page() != pages || !shows(i) || (pages && on.iter().any(|(page, _)| *page == i)) {
                continue;
            }
            let (x, y) = place(f64::from(p.x), f64::from(p.y));
            if !on_sheet(x, y) {
                continue;
            }
            let Some(icon) = world.icons.get(p.icon).and_then(Option::as_ref) else { continue };
            let k = look.pin / f64::from(icon.width().max(icon.height()));
            // where the player can't walk to (a cave below, a ledge above; height.rs): faint, with which way
            let other = marks.get(i).copied().filter(|m| *m != 0);
            put(to, p.icon, look.pin, x - f64::from(icon.width()) * k / 2.0, y - f64::from(icon.height()) * k / 2.0, other.is_some());
            // an Alpha's or an Omega's badge, at its lower left as on the game's map
            if let Some((badge, b)) = p.badge.and_then(|b| Some((b, world.icons.get(b)?.as_ref()?))) {
                let kb = look.pin * 0.55 / f64::from(b.width().max(b.height()));
                put(to, badge, look.pin * 0.55, x - r * 1.05, y + r * 0.45 - f64::from(b.height()) * kb / 2.0, other.is_some());
            }
            if let Some(d) = other {
                updown(to, x + r * 0.62, y - r * 0.62, r * 0.42, d > 0);
            }
            // done and kept on the map: the game's green tick at its lower right
            if done.contains(&i) {
                tick(to, x + r * 0.62, y + r * 0.62, r * 0.42);
            }
        }
    }
    // a page given where another pin is: small, on that pin's upper left; faint once found
    for &(page, pin) in &on {
        let (p, q) = (&world.pins[page], &world.pins[pin]);
        let (x, y) = place(f64::from(q.x), f64::from(q.y));
        let Some(icon) = world.icons.get(p.icon).and_then(Option::as_ref).filter(|_| on_sheet(x, y)) else { continue };
        let ((mx, my), wide) = page_mark(x, y, r);
        let k = wide / f64::from(icon.width().max(icon.height()));
        let pale = done.contains(&page) || marks.get(pin).is_some_and(|m| *m != 0);
        put(to, p.icon, wide, mx - f64::from(icon.width()) * k / 2.0, my - f64::from(icon.height()) * k / 2.0, pale);
    }
}

/// A pin for the page's own picture of the map (preview.rs), in the order they are drawn.
#[derive(Clone, PartialEq)]
pub struct Placed {
    pub x: f64,
    pub y: f64,
    pub icon: usize,
    pub badge: Option<usize>,
    /// 1 above the player, -1 below.
    pub level: i8,
    pub done: bool,
    /// A Journal's page given where another pin is: its small mark on that pin, which is the one at (x, y).
    pub on_pin: bool,
}

/// How big the page's picture is, in the game's pixels at a scale of 1.
const PREVIEW: (f64, f64) = (330.0, 210.0);

fn preview_size(ui: f64) -> (usize, usize) {
    ((PREVIEW.0 * ui).round() as usize, (PREVIEW.1 * ui).round() as usize)
}

/// The pins around a place as `pins_as` draws them, from the picture's top left. (page/preview.js draws them alike.)
pub fn placed(world: &World, s: &Settings, client: (i32, i32, i32, i32), at: P2, route: &Shown) -> Vec<Placed> {
    let (ui, look) = (ui_scale(client.2.max(1) as usize, client.3.max(1) as usize), Look::new(s, world, client, 0, 0));
    let (w, h) = preview_size(ui);
    let place = |p: &Pin| ((f64::from(p.x) - at.0) * look.scale + w as f64 / 2.0, (f64::from(p.y) - at.1) * look.scale + h as f64 / 2.0);
    // (the biggest pin there is, half of it in)
    let near = |(x, y): P2| { let r = 24.0 * ui; x >= -r && y >= -r && x <= w as f64 + r && y <= h as f64 + r };
    let level = |i: usize| route.marks.get(i).copied().unwrap_or(0);
    let shows = |i: usize| !route.hidden.contains(&i) && (s.shows(&world.pins[i]) || s.kinds().contains(&world.kinds[world.pins[i].kind].id));
    let on = pages_on(world, shows);
    let mut out = vec![];
    for pages in [true, false] {
        for (i, p) in world.pins.iter().enumerate() {
            let (x, y) = place(p);
            if p.page() == pages && near((x, y)) && shows(i) && !(pages && on.iter().any(|(page, _)| *page == i)) {
                out.push(Placed { x, y, icon: p.icon, badge: p.badge, level: level(i), done: route.done.contains(&i), on_pin: false });
            }
        }
    }
    for &(page, pin) in &on {
        let (x, y) = place(&world.pins[pin]);
        if near((x, y)) {
            out.push(Placed { x, y, icon: world.pins[page].icon, badge: None, level: level(pin), done: route.done.contains(&page), on_pin: true });
        }
    }
    // none about here: the nearest one in the middle, for its size
    if out.is_empty()
        && let Some((_, p)) = world.pins.iter().enumerate().filter(|(i, _)| shows(*i)).min_by(|a, b| {
            let far = |p: &Pin| (f64::from(p.x) - at.0).hypot(f64::from(p.y) - at.1);
            far(a.1).total_cmp(&far(b.1))
        })
    {
        out.push(Placed { x: w as f64 / 2.0, y: h as f64 / 2.0, icon: p.icon, badge: p.badge, level: 0, done: false, on_pin: false });
    }
    out
}

/// The art under them: its width, its height, the game's scale, and it as RGB.
pub fn ground(world: &World, s: &Settings, client: (i32, i32, i32, i32), at: P2) -> (usize, usize, f64, Vec<u8>) {
    let (ui, look) = (ui_scale(client.2.max(1) as usize, client.3.max(1) as usize), Look::new(s, world, client, 0, 0));
    let (w, h) = preview_size(ui);
    let side = w.max(h);
    let mut all = vec![0u8; side * side * 4];
    art_into(&world.art, at, look.scale, side, &mut all);
    let (left, top) = ((side - w) / 2, (side - h) / 2);
    let rgb = (top..top + h).flat_map(|y| all[(y * side + left) * 4..][..w * 4].chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]])).collect();
    (w, h, ui, rgb)
}

/// A pin's picture as a PNG with its width and height, its longer side `across` at most.
pub fn icon_png(world: &World, icon: usize, across: f64) -> Option<(Vec<u8>, u32, u32)> {
    let from = world.icons.get(icon).and_then(Option::as_ref)?;
    let k = (across / f64::from(from.width().max(from.height()))).min(1.0);
    let (w, h) = ((f64::from(from.width()) * k).ceil().max(1.0) as u32, (f64::from(from.height()) * k).ceil().max(1.0) as u32);
    let mut to = Pixmap::new(w, h)?;
    let paint = PixmapPaint { quality: FilterQuality::Bilinear, ..PixmapPaint::default() };
    to.draw_pixmap(0, 0, from.as_ref(), &paint, Transform::from_scale(k as f32, k as f32), None);
    Some((to.encode_png().ok()?, w, h))
}

/// A green disc with a tick, like the game's on what was collected.
fn tick(to: &mut PixmapMut, x: f64, y: f64, r: f64) {
    let (x, y, r) = (x as f32, y as f32, r as f32);
    let Some(disc) = PathBuilder::from_circle(x, y, r) else { return };
    let fill = Paint { shader: tiny_skia::Shader::SolidColor(Color::from_rgba8(122, 205, 70, 255)), anti_alias: true, ..Paint::default() };
    to.fill_path(&disc, &fill, FillRule::Winding, Transform::identity(), None);
    let edge = Paint { shader: tiny_skia::Shader::SolidColor(Color::from_rgba8(20, 40, 20, 230)), anti_alias: true, ..Paint::default() };
    to.stroke_path(&disc, &edge, &Stroke { width: (r * 0.18).max(1.0), ..Stroke::default() }, Transform::identity(), None);
    let mut b = PathBuilder::new();
    b.move_to(x - r * 0.5, y);
    b.line_to(x - r * 0.12, y + r * 0.4);
    b.line_to(x + r * 0.52, y - r * 0.38);
    let Some(path) = b.finish() else { return };
    let white = Paint { shader: tiny_skia::Shader::SolidColor(Color::from_rgba8(255, 255, 255, 255)), anti_alias: true, ..Paint::default() };
    to.stroke_path(&path, &white, &Stroke { width: (r * 0.3).max(1.2), line_cap: tiny_skia::LineCap::Round, line_join: tiny_skia::LineJoin::Round, ..Stroke::default() }, Transform::identity(), None);
}

/// A small triangle at (x, y): sky blue pointing up for above the player, brown pointing down for below.
fn updown(to: &mut PixmapMut, x: f64, y: f64, r: f64, up: bool) {
    let (x, y, r) = (x as f32, y as f32, r as f32);
    let s = if up { -1.0 } else { 1.0 };
    let mut b = PathBuilder::new();
    b.move_to(x, y + s * r);
    b.line_to(x - r * 0.95, y - s * r * 0.65);
    b.line_to(x + r * 0.95, y - s * r * 0.65);
    b.close();
    let Some(path) = b.finish() else { return };
    let fill = Paint { shader: tiny_skia::Shader::SolidColor(if up { Color::from_rgba8(125, 205, 255, 255) } else { Color::from_rgba8(150, 96, 52, 255) }), anti_alias: true, ..Paint::default() };
    to.fill_path(&path, &fill, FillRule::Winding, Transform::identity(), None);
    let edge = Paint { shader: tiny_skia::Shader::SolidColor(Color::from_rgba8(20, 20, 20, 230)), anti_alias: true, ..Paint::default() };
    to.stroke_path(&path, &edge, &Stroke { width: (r * 0.22).max(1.0), ..Stroke::default() }, Transform::identity(), None);
}

/// The map's shape: how much of each pixel is in it.
fn shape(side: usize, circle: bool) -> Vec<u8> {
    let r = side as f64 / 2.0;
    let corner = if circle { r } else { r * 0.12 };
    (0..side * side).map(|i| {
        let (x, y) = (((i % side) as f64 + 0.5 - r).abs(), ((i / side) as f64 + 0.5 - r).abs());
        let (dx, dy) = ((x - (r - corner)).max(0.0), (y - (r - corner)).max(0.0));
        ((corner - dx.hypot(dy) - 0.5).clamp(0.0, 1.0) * 255.0) as u8
    }).collect()
}

/// One frame of `look`: the sheet around `at`, cut to the shape, turned by `turn` degrees (what is up on the map). The
/// sheet may be one made for another zoom or size (the wheel was turned and the new sheet is not there yet): it is drawn
/// at this look's, every place of it where it belongs, so the map answers the wheel in the same frame. What the sheet
/// doesn't reach is the dark ground outside the art, never a place drawn where it isn't.
fn frame(sheet: &Sheet, look: &Look, mask: &[u8], at: P2, turn: f64, out: &mut [u8]) {
    let side = look.side;
    let half = side as f64 / 2.0;
    let mid = sheet.side as f64 / 2.0;
    // sheet pixels a pixel of the frame
    let by = sheet.look.scale / look.scale;
    let (ox, oy) = ((at.0 - sheet.centre.0) * sheet.look.scale + mid, (at.1 - sheet.centre.1) * sheet.look.scale + mid);
    // the sheet made for this look, north up, and all of the frame on it: whole rows at once
    let most = sheet.side as f64 - side as f64 - 1.01;
    if turn == 0.0 && by == 1.0 && sheet.look.side == side && (0.0..=most).contains(&(ox - half)) && (0.0..=most).contains(&(oy - half)) {
        return straight(sheet, mask, ox - half, oy - half, out);
    }
    let (sin, cos) = turn.to_radians().sin_cos();
    const ONE: f64 = 65536.0;
    let (du, dv) = ((cos * by * ONE) as i64, (sin * by * ONE) as i64);
    let last = sheet.side as i64 - 2;
    for (y, (row, mask)) in out.chunks_exact_mut(side * 4).zip(mask.chunks_exact(side)).enumerate() {
        let (dx, dy) = (0.5 - half, y as f64 + 0.5 - half);
        let mut u = ((ox + (dx * cos - dy * sin) * by - 0.5) * ONE) as i64;
        let mut v = ((oy + (dx * sin + dy * cos) * by - 0.5) * ONE) as i64;
        for (p, &m) in row.chunks_exact_mut(4).zip(mask) {
            if m == 0 {
                p.copy_from_slice(&[0; 4]);
            } else if !(0..=last).contains(&(u >> 16)) || !(0..=last).contains(&(v >> 16)) {
                // off the sheet: the ground outside the art (art_into's), in the shape
                let g = (GROUND * u32::from(m) / 255) as u8;
                p.copy_from_slice(&[g, g, g, m]);
            } else {
                let (ux, vy) = ((u >> 16) as usize, (v >> 16) as usize);
                let (fx, fy) = (((u >> 8) & 255) as u32, ((v >> 8) & 255) as u32);
                let i = (vy * sheet.side + ux) * 4;
                let j = i + sheet.side * 4;
                let (a, b) = (&sheet.data[i..i + 8], &sheet.data[j..j + 8]);
                for c in 0..3 {
                    let top = u32::from(a[c]) * (256 - fx) + u32::from(a[c + 4]) * fx;
                    let low = u32::from(b[c]) * (256 - fx) + u32::from(b[c + 4]) * fx;
                    let v = (top * (256 - fy) + low * fy + 32768) >> 16;
                    p[c] = if m == 255 { v as u8 } else { (v * u32::from(m) / 255) as u8 };
                }
                p[3] = m;
            }
            u += du;
            v += dv;
        }
    }
}

/// `frame` with north up, from (x, y) of the sheet on (all of the frame on the sheet): every pixel lies between its
/// four the same way, so whole rows are mixed at once (the compiler makes it work on many bytes a step).
fn straight(sheet: &Sheet, mask: &[u8], x: f64, y: f64, out: &mut [u8]) {
    let side = sheet.look.side;
    let (x0, y0) = (x as usize, y as usize);
    let (fx, fy) = (((x - x0 as f64) * 16.0) as u16, ((y - y0 as f64) * 16.0) as u16);
    let part = [(16 - fx) * (16 - fy), fx * (16 - fy), (16 - fx) * fy, fx * fy];
    let n = side * 4;
    for (j, (row, mask)) in out.chunks_exact_mut(n).zip(mask.chunks_exact(side)).enumerate() {
        let at = ((y0 + j) * sheet.side + x0) * 4;
        let (a, b) = (&sheet.data[at..at + n + 4], &sheet.data[at + sheet.side * 4..at + sheet.side * 4 + n + 4]);
        for ((((p, &a0), &a1), &b0), &b1) in row.iter_mut().zip(&a[..n]).zip(&a[4..]).zip(&b[..n]).zip(&b[4..]) {
            *p = ((u16::from(a0) * part[0] + u16::from(a1) * part[1] + u16::from(b0) * part[2] + u16::from(b1) * part[3] + 127) >> 8) as u8;
        }
        // the shape: only its edge needs work of its own
        for (p, &m) in row.chunks_exact_mut(4).zip(mask) {
            match m {
                255 => {}
                0 => p.copy_from_slice(&[0; 4]),
                m => p.iter_mut().for_each(|v| *v = (u32::from(*v) * u32::from(m) / 255) as u8),
            }
        }
    }
}

fn paint(c: Color) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color(c);
    p.anti_alias = true;
    p
}

/// The ring around the map, the way the camera looks and the player's arrow.
fn marks(to: &mut PixmapMut, look: &Look, ui: f32, turn: f64, heading: Option<f64>, camera: Option<f64>) {
    let side = look.side as f32;
    let c = side / 2.0;
    if let Some(cam) = camera.filter(|_| look.settings.cone) {
        let a = ((cam - turn) as f32).to_radians();
        let r = (c * 0.62).min(90.0 * ui);
        let mut b = PathBuilder::new();
        b.move_to(c, c);
        for i in 0..=12 {
            let t = a - std::f32::consts::FRAC_PI_4 + std::f32::consts::FRAC_PI_2 * i as f32 / 12.0;
            b.line_to(c + r * t.sin(), c - r * t.cos());
        }
        b.close();
        let stops = vec![GradientStop::new(0.0, Color::from_rgba8(255, 255, 255, 120)), GradientStop::new(1.0, Color::from_rgba8(255, 255, 255, 0))];
        if let (Some(path), Some(shader)) = (b.finish(), RadialGradient::new(Point::from_xy(c, c), Point::from_xy(c, c), r, stops, SpreadMode::Pad, Transform::identity())) {
            to.fill_path(&path, &Paint { shader, anti_alias: true, ..Paint::default() }, FillRule::Winding, Transform::identity(), None);
        }
    }
    let mut b = PathBuilder::new();
    if look.settings.shape == "square" {
        let (o, r) = (1.5 * ui, side * 0.06);
        let e = side - o;
        b.move_to(o + r, o);
        b.line_to(e - r, o);
        b.quad_to(e, o, e, o + r);
        b.line_to(e, e - r);
        b.quad_to(e, e, e - r, e);
        b.line_to(o + r, e);
        b.quad_to(o, e, o, e - r);
        b.line_to(o, o + r);
        b.quad_to(o, o, o + r, o);
        b.close();
    } else {
        b.push_circle(c, c, c - 1.5 * ui);
    }
    if let Some(path) = b.finish() {
        to.stroke_path(&path, &paint(Color::from_rgba8(255, 255, 255, 170)), &Stroke { width: 2.0 * ui, ..Stroke::default() }, Transform::identity(), None);
    }
    let r = 11.0 * ui;
    let mut b = PathBuilder::new();
    if heading.is_some() {
        b.move_to(0.0, -r);
        b.line_to(r * 0.72, r * 0.8);
        b.line_to(0.0, r * 0.42);
        b.line_to(-r * 0.72, r * 0.8);
        b.close();
    } else {
        b.push_circle(0.0, 0.0, r * 0.55);
    }
    if let Some(path) = b.finish() {
        let at = Transform::from_translate(c, c).pre_rotate((heading.unwrap_or(0.0) - turn) as f32);
        to.fill_path(&path, &paint(Color::from_rgba8(255, 206, 64, 255)), FillRule::Winding, at, None);
        to.stroke_path(&path, &paint(Color::from_rgba8(40, 32, 12, 255)), &Stroke { width: 1.6 * ui, ..Stroke::default() }, at, None);
    }
}

/// A whole frame as it goes on the screen.
#[cfg(test)]
pub(crate) fn picture(world: &World, s: &Settings, client: (i32, i32, i32, i32), at: P2, heading: Option<f64>, camera: Option<f64>, route: &Shown) -> Option<Pixmap> {
    let look = Look::new(s, world, client, route.version, route.marks_version);
    let sheet = Sheet::make(world, look.clone(), at, &route.hidden, &route.done, &route.marks);
    let mask = shape(look.side, s.shape != "square");
    let ui = ui_scale(client.2 as usize, client.3 as usize);
    let mut out = Pixmap::new(look.side as u32, (look.side + strip(route, ui)) as u32)?;
    compose(world, &sheet, &look, &mask, at, heading, camera, client, route, out.data_mut());
    Some(out)
}

/// Room under the map for the target's name and distance (or, without a route, those of what the player is at), while
/// there is one, and for the shortcut that marks it.
fn strip(route: &Shown, ui: f64) -> usize {
    name_room(route, ui) + if route.room || !route.hint.is_empty() { (24.0 * ui).ceil() as usize } else { 0 }
}

fn name_room(route: &Shown, ui: f64) -> usize {
    if route.stops.is_empty() && route.at.is_none() { 0 } else { (28.0 * ui).ceil() as usize }
}

#[allow(clippy::too_many_arguments)]
fn compose(world: &World, sheet: &Sheet, look: &Look, mask: &[u8], at: P2, heading: Option<f64>, camera: Option<f64>, client: (i32, i32, i32, i32), route: &Shown, out: &mut [u8]) {
    let side = look.side;
    let (out, under) = out.split_at_mut(side * side * 4);
    under.fill(0);
    let turn = if look.settings.turn { camera.or(heading).unwrap_or(0.0) } else { 0.0 };
    frame(sheet, look, mask, at, turn, out);
    let side = look.side as u32;
    if look.settings.turn {
        // turning: the pins stay upright, so they are drawn on the frame, then cut to the shape
        let mut over = Pixmap::new(side, side);
        if let Some(over) = &mut over {
            let (sin, cos) = turn.to_radians().sin_cos();
            let c = f64::from(side) / 2.0;
            pins(&mut over.as_mut(), world, look, &route.hidden, &route.done, &route.marks, |x, y| {
                let (x, y) = ((x - at.0) * look.scale, (y - at.1) * look.scale);
                (c + x * cos + y * sin, c - x * sin + y * cos)
            });
            for (p, &m) in over.data_mut().chunks_exact_mut(4).zip(mask) {
                if m != 255 {
                    p.iter_mut().for_each(|v| *v = (u32::from(*v) * u32::from(m) / 255) as u8);
                }
            }
            if let (Some(mut to), Some(from)) = (PixmapMut::from_bytes(out, side, side), PixmapRef::from_bytes(over.data(), side, side)) {
                to.draw_pixmap(0, 0, from, &PixmapPaint::default(), Transform::identity(), None);
            }
        }
    }
    let ui = ui_scale(client.2.max(1) as usize, client.3.max(1) as usize) as f32;
    if let Some(mut to) = PixmapMut::from_bytes(out, side, side) {
        trail(&mut to, look, mask, ui, turn, at, route);
        marks(&mut to, look, ui, turn, heading, camera);
        target(&mut to, look, ui, turn, at, route);
    }
    let (under, below) = under.split_at_mut(name_room(route, f64::from(ui)) * look.side * 4);
    if let (Some((p, name)), Some(mut to)) = (route.at.as_ref().filter(|_| route.stops.is_empty()), PixmapMut::from_bytes(under, side, name_room(route, f64::from(ui)) as u32)) {
        label(&mut to, ui, 15.0, &format!("{name} · {}", distance((p.0 - at.0).hypot(p.1 - at.1) / world.region.metre)));
    }
    if !route.hint.is_empty() && let Some(mut to) = PixmapMut::from_bytes(below, side, (strip(route, f64::from(ui)) - name_room(route, f64::from(ui))) as u32) {
        hint(&mut to, ui, &route.hint);
    }
    if let (Some(&stop), Some(mut to)) = (route.stops.first(), PixmapMut::from_bytes(under, side, name_room(route, f64::from(ui)) as u32)) {
        // along the way when there is one
        let on = if route.path.is_empty() { std::slice::from_ref(&stop) } else { &route.path[..] };
        let metres = on.iter().fold((0.0, at), |(far, from), &p| (far + (p.0 - from.0).hypot(p.1 - from.1), p)).0 / world.region.metre;
        // up or down from the player when that is known (height.rs), else whether it lies under the ground
        let rise = route.height.zip(route.me).map(|(h, me)| h - me).filter(|_| route.level != 0);
        let level = match rise {
            Some(d) => format!(" · {:.0} m {}", d.abs(), if route.level > 0 { "above" } else { "below" }),
            None if route.below && route.me.is_none() => " · underground".to_string(),
            None => String::new(),
        };
        label(&mut to, ui, 15.0, &format!("{} · {}{level}", route.name, distance(metres)));
    }
}

/// A distance as it is said: to 5 m when far, to the metre when near.
fn distance(metres: f64) -> String {
    match metres {
        m if m < 4.0 => "here".into(),
        m if m < 100.0 => format!("{m:.0} m"),
        m if m < 995.0 => format!("{:.0} m", (m / 5.0).round() * 5.0),
        m => format!("{:.1} km", m / 1000.0),
    }
}

/// Where a place of the art is on the frame.
fn on_frame(look: &Look, turn: f64, at: P2, p: P2) -> (f32, f32) {
    let (x, y) = ((p.0 - at.0) * look.scale, (p.1 - at.1) * look.scale);
    let (sin, cos) = turn.to_radians().sin_cos();
    let c = look.side as f64 / 2.0;
    ((c + x * cos + y * sin) as f32, (c - x * sin + y * cos) as f32)
}

const GOLD: (u8, u8, u8) = (255, 214, 92);

/// The way from the player to the target and the stops after it, inside the map's shape.
fn trail(to: &mut PixmapMut, look: &Look, mask: &[u8], ui: f32, turn: f64, at: P2, route: &Shown) {
    if !look.settings.way || route.stops.is_empty() {
        return;
    }
    let size = tiny_skia::IntSize::from_wh(look.side as u32, look.side as u32);
    let Some(mask) = size.and_then(|s| Mask::from_vec(mask.to_vec(), s)) else { return };
    let mut b = PathBuilder::new();
    let c = look.side as f32 / 2.0;
    b.move_to(c, c);
    // over the ground to the target, then straight from stop to stop
    for &s in route.path.iter().chain(route.stops.iter().skip(usize::from(!route.path.is_empty()))) {
        let (x, y) = on_frame(look, turn, at, s);
        b.line_to(x, y);
    }
    if let Some(path) = b.finish() {
        let line = |width: f32| Stroke { width, line_cap: tiny_skia::LineCap::Round, line_join: tiny_skia::LineJoin::Round, ..Stroke::default() };
        to.stroke_path(&path, &paint(Color::from_rgba8(20, 16, 6, 110)), &line(4.5 * ui), Transform::identity(), Some(&mask));
        to.stroke_path(&path, &paint(Color::from_rgba8(GOLD.0, GOLD.1, GOLD.2, 200)), &line(2.0 * ui), Transform::identity(), Some(&mask));
    }
}

/// The target: a ring around it on the map, or an arrow at the map's edge towards it.
fn target(to: &mut PixmapMut, look: &Look, ui: f32, turn: f64, at: P2, route: &Shown) {
    let Some(&stop) = route.stops.first() else { return };
    let (x, y) = on_frame(look, turn, at, stop);
    let c = look.side as f32 / 2.0;
    let (dx, dy) = (x - c, y - c);
    // how far from the middle the map reaches that way, in shares of its half
    let out = if look.settings.shape == "square" { dx.abs().max(dy.abs()) } else { dx.hypot(dy) } / c;
    let (gold, dark) = (paint(Color::from_rgba8(GOLD.0, GOLD.1, GOLD.2, 255)), paint(Color::from_rgba8(40, 32, 12, 255)));
    let r = look.pin as f32 * 0.72;
    if out * c + r * 0.6 < c {
        if let Some(ring) = PathBuilder::from_circle(x, y, r) {
            to.stroke_path(&ring, &dark, &Stroke { width: 4.5 * ui, ..Stroke::default() }, Transform::identity(), None);
            to.stroke_path(&ring, &gold, &Stroke { width: 2.5 * ui, ..Stroke::default() }, Transform::identity(), None);
        }
        return;
    }
    let k = (c - 15.0 * ui) / (out * c);
    let mut b = PathBuilder::new();
    let a = 11.0 * ui;
    b.move_to(0.0, -a);
    b.line_to(a * 0.85, a * 0.7);
    b.line_to(-a * 0.85, a * 0.7);
    b.close();
    if let Some(path) = b.finish() {
        let t = Transform::from_translate(c + dx * k, c + dy * k).pre_rotate(dx.atan2(-dy).to_degrees());
        to.fill_path(&path, &gold, FillRule::Winding, t, None);
        to.stroke_path(&path, &dark, &Stroke { width: 1.8 * ui, ..Stroke::default() }, t, None);
    }
}

/// One line, this high (1080p pixels), in the middle of the room under the map, dark around the letters so it reads on any ground.
fn label(to: &mut PixmapMut, ui: f32, size: f64, words: &str) {
    let w = to.width() as f32;
    let mut size = size * f64::from(ui);
    let (wide, _) = text::measure(words, size);
    if wide > f64::from(w) - 8.0 {
        size *= (f64::from(w) - 8.0) / wide; // a long name is written smaller, whole
    }
    written(to, ui, size, words, w / 2.0);
}

/// Words with a dark line around them, their middle this far from the left.
fn written(to: &mut PixmapMut, ui: f32, size: f64, words: &str, middle: f32) {
    let Some((path, _, high)) = text::label_path(words, size, false) else { return };
    let t = Transform::from_translate(middle, (to.height() as f32 - high as f32) / 2.0);
    let around = Stroke { width: 4.0 * ui, line_join: tiny_skia::LineJoin::Round, ..Stroke::default() };
    to.stroke_path(&path, &paint(Color::from_rgba8(16, 14, 20, 220)), &around, t, None);
    to.fill_path(&path, &paint(Color::from_rgba8(255, 244, 214, 255)), FillRule::Winding, t, None);
}

/// The line that says what marks the thing the player is at: words, and a controller's buttons as their icons (icons.rs).
fn hint(to: &mut PixmapMut, ui: f32, line: &str) {
    let mut parts: Vec<(Option<u32>, String)> = Vec::new();
    for c in line.chars() {
        match (crate::icons::button(c), parts.last_mut()) {
            (Some(b), _) => parts.push((Some(b), String::new())),
            (None, Some((None, words))) => words.push(c),
            (None, _) => parts.push((None, c.to_string())),
        }
    }
    parts.iter_mut().for_each(|p| p.1 = p.1.trim().to_string());
    let room = f64::from(to.width()) - 8.0;
    let wide = |by: f64| {
        let (size, side, gap) = (11.5 * by, (19.0 * by).round(), 4.0 * by);
        let each: Vec<f64> = parts.iter().map(|p| if p.0.is_some() { side } else { text::measure(&p.1, size).0 }).collect();
        let all = each.iter().sum::<f64>() + gap * each.len().saturating_sub(1) as f64;
        (each, all, gap, size, side)
    };
    let mut found = wide(f64::from(ui));
    if found.1 > room {
        found = wide(f64::from(ui) * room / found.1); // a long line is written smaller, whole
    }
    let (each, all, gap, size, side) = found;
    let mut x = (f64::from(to.width()) - all) / 2.0;
    for ((button, words), wide) in parts.iter().zip(each) {
        if let Some(b) = button {
            let rim = (1.5 * ui).round().max(1.0) as u32;
            let icon = crate::icons::icon(*b, (side as u32).max(1), rim);
            let y = (to.height() as i32 - icon.height() as i32) / 2;
            to.draw_pixmap(x.round() as i32 - rim as i32, y, (*icon).as_ref(), &PixmapPaint::default(), Transform::identity(), None);
        } else {
            written(to, ui, size, words, (x + wide / 2.0) as f32);
        }
        x += wide + gap;
    }
}

/// For the page: frames drawn in the last second, and what one costs.
#[derive(Clone, Copy, Default)]
pub struct Drawn {
    pub fps: u32,
    pub ms: f64,
    pub shown: bool,
}

/// The mouse on the map: dragged it moves, the wheel zooms, Shift and the wheel make it bigger or smaller. In the game
/// only while the cursor shows (Alt), and everywhere while the page has it unlocked to be placed.
#[derive(Default)]
struct Hand {
    /// Where on the map it was taken hold of.
    held: Option<(i32, i32)>,
    /// Changed, and not in the file yet, since.
    changed: Option<Instant>,
    through: Option<bool>,
    /// Right-clicked there (screen pixels): the pin under it gets its menu.
    right: Option<(i32, i32)>,
    /// The pin menu shown (screen pixels: left, top, width, height), and a click on it (true) or elsewhere (false).
    popup: Option<(i32, i32, i32, i32)>,
    pick: Option<bool>,
}

impl Hand {
    /// `spot`: where the map is now and its side, when it shows. What changed is in `s` at once and in the file once the
    /// hand rests.
    fn step(&mut self, win: &Layered, events: &[(usize, Mouse, i32, i32)], s: &mut Settings, client: (i32, i32, i32, i32), spot: Option<(i32, i32, i32)>, locked: bool, save: &dyn Fn(&Settings)) {
        let reach = spot.is_some_and(|(x, y, side)| cursor().is_some_and(|(cx, cy)| (x..x + side).contains(&cx) && (y..y + side).contains(&cy)));
        // locked (settings): the mouse always goes through to the game
        let through = locked || self.held.is_none() && !reach;
        if locked {
            self.held = None;
        }
        if self.through != Some(through) {
            win.click_through(through);
            self.through = Some(through);
        }
        for &(hwnd, what, x, y) in events {
            let (true, Some((sx, sy, _))) = (hwnd == win.hwnd, spot) else { continue };
            match what {
                _ if locked => {}
                // the pin menu open: a click on it chooses, one anywhere else closes it
                Mouse::Down if self.popup.is_some() => {
                    let (px, py, pw, ph) = self.popup.unwrap();
                    self.pick = Some((px..px + pw).contains(&x) && (py..py + ph).contains(&y));
                }
                Mouse::Down => self.held = Some((x - sx, y - sy)),
                Mouse::Move if self.held.is_some() => {
                    let (hx, hy) = self.held.unwrap();
                    if drag(s, client, (x - hx, y - hy)) {
                        self.changed = Some(Instant::now());
                    }
                }
                Mouse::Up => self.held = None,
                Mouse::Right if s.menu => self.right = Some((x, y)),
                Mouse::WheelUp | Mouse::WheelDown => {
                    let up = what == Mouse::WheelUp;
                    if shift() {
                        resize(s, client, up);
                    } else {
                        // to the hundredth the file keeps (settings::keep_hand): read back from it, the zoom is the same, and
                        // the map doesn't shift a hair a moment after the wheel stopped
                        s.zoom = ((s.zoom * if up { 1.15 } else { 1.0 / 1.15 }).clamp(0.3, 4.0) * 100.0).round() / 100.0;
                    }
                    self.changed = Some(Instant::now());
                }
                _ => {}
            }
        }
        if self.held.is_none() && self.changed.is_some_and(|t| t.elapsed() > Duration::from_millis(400)) {
            self.changed = None;
            save(s);
        }
    }
}

/// A number for a world's done and hidden pins, another when they are others: what is drawn is drawn anew by it.
fn told_by(done: &HashSet<usize>, hidden: &HashSet<usize>) -> u64 {
    let of = |s: &HashSet<usize>, by: u64| s.iter().fold(0u64, |a, i| a.wrapping_add((*i as u64 + 1).wrapping_mul(by).rotate_left(23).wrapping_mul(by)));
    of(done, 0x9E37_79B9_7F4A_7C15) ^ of(hidden, 0xC2B2_AE3D_27D4_EB4F)
}

/// The pin drawn under a spot of the map (pixels from its corner), of those the player can mark: one-time finds and what
/// comes back, not where an Aniimo lives. A Journal page drawn as a mark on another pin is found at that mark.
fn pin_under(world: &World, look: &Look, way: &Shown, at: P2, turn: f64, (sx, sy): P2) -> Option<usize> {
    let c = look.side as f64 / 2.0;
    let (sin, cos) = turn.to_radians().sin_cos();
    let chosen = look.settings.kinds();
    let shows = |i: usize| !way.hidden.contains(&i) && (look.settings.shows(&world.pins[i]) || chosen.contains(&world.kinds[world.pins[i].kind].id));
    let on = pages_on(world, shows);
    let drawn = |p: &Pin| {
        let (x, y) = ((f64::from(p.x) - at.0) * look.scale, (f64::from(p.y) - at.1) * look.scale);
        (c + x * cos + y * sin, c - x * sin + y * cos)
    };
    world.pins.iter().enumerate()
        .filter(|(i, p)| shows(*i) && look.settings.markable(p))
        .map(|(i, p)| match on.iter().find(|(page, _)| *page == i) {
            Some(&(_, pin)) => {
                let (x, y) = drawn(&world.pins[pin]);
                let ((mx, my), wide) = page_mark(x, y, look.pin / 2.0);
                (i, (mx - sx).hypot(my - sy), wide * 0.7)
            }
            None => {
                let (x, y) = drawn(p);
                (i, (x - sx).hypot(y - sy), look.pin * 0.7)
            }
        })
        .filter(|(_, d, reach)| d <= reach)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(i, _, _)| i)
}

/// The map's side on the screen, in pixels.
fn side_of(s: &Settings, client: (i32, i32, i32, i32)) -> usize {
    (s.size * ui_scale(client.2.max(1) as usize, client.3.max(1) as usize)).round().clamp(80.0, 1600.0) as usize
}

/// The map's corner, from the picture's: where the player put it, in percent of the room it leaves in the picture; else
/// where it starts (`START`), in percent of the room it leaves in the game's interface. That is a 16:9 box as large as
/// the picture has room for (`ui_scale`), at the picture's lower left corner: what the game says there hangs at that
/// corner on a wider or a taller picture too, and the map starts at the same place to it on them all.
fn corner(s: &Settings, client: (i32, i32, i32, i32), side: usize) -> P2 {
    let share = |percent: f64, all: f64| percent / 100.0 * (all - side as f64).max(0.0);
    let Some((x, y)) = s.x.zip(s.y) else {
        let ui = ui_scale(client.2.max(1) as usize, client.3.max(1) as usize);
        return (share(START.0, 1920.0 * ui), f64::from(client.3) - 1080.0 * ui + share(START.1, 1080.0 * ui));
    };
    (share(x, client.2.into()), share(y, client.3.into()))
}

/// Where the map goes on the screen, `high` with the words' room under it.
fn place_of(s: &Settings, client: (i32, i32, i32, i32), side: usize, high: usize) -> (i32, i32) {
    let (x, y) = corner(s, client, side);
    (client.0 + x.round() as i32, client.1 + (y.round() as i32).min((client.3 - high as i32).max(0)))
}

/// The map dragged until its corner is `to` on the screen: that is the player's place for it from then on. False: it is
/// there already. (Windows tells of moves of a mouse that stands, too: a click on the map doesn't take it from where it
/// starts.)
fn drag(s: &mut Settings, client: (i32, i32, i32, i32), to: (i32, i32)) -> bool {
    let side = side_of(s, client);
    if to == place_of(s, client, side, side) {
        return false;
    }
    let share = |at: i32, all: i32| Some((f64::from(at) / f64::from((all - side as i32).max(1)) * 100.0).clamp(0.0, 100.0));
    (s.x, s.y) = (share(to.0 - client.0, client.2), share(to.1 - client.1, client.3));
    true
}

/// Shift and the wheel: the map a step bigger or smaller about its middle, from where it stands, and that is the player's
/// place for it from then on. As large or small as it gets, it stays where it is.
fn resize(s: &mut Settings, client: (i32, i32, i32, i32), up: bool) {
    // (its side by its size now, not by the frame shown last: the wheel may turn twice before the next one)
    let was = side_of(s, client);
    let at = corner(s, client, was);
    s.size = (s.size + if up { 20.0 } else { -20.0 }).clamp(120.0, 640.0);
    let now = side_of(s, client);
    if now != was {
        let grown = now as f64 - was as f64;
        let share = |at: f64, all: i32| Some(((at - grown / 2.0) / (f64::from(all) - now as f64).max(1.0) * 100.0).clamp(0.0, 100.0));
        (s.x, s.y) = (share(at.0, client.2), share(at.1, client.3));
    }
}

/// Where the cursor is, while it shows.
fn cursor() -> Option<(i32, i32)> {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::UI::WindowsAndMessaging::{CURSOR_SHOWING, CURSORINFO, GetCursorInfo};
        let mut c: CURSORINFO = std::mem::zeroed();
        c.cbSize = size_of::<CURSORINFO>() as u32;
        return (GetCursorInfo(&mut c) != 0 && c.flags & CURSOR_SHOWING != 0).then_some((c.ptScreenPos.x, c.ptScreenPos.y));
    }
    #[cfg(not(windows))]
    None
}

fn shift() -> bool {
    #[cfg(windows)]
    unsafe {
        return windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState(0x10) < 0;
    }
    #[cfg(not(windows))]
    false
}

/// The map to place by hand where there is none to show (no world yet, or aLogs in front): its shape, with the words.
fn example(s: &Settings, side: usize, mask: &[u8], ui: f32, out: &mut [u8]) {
    for (i, (p, &m)) in out.chunks_exact_mut(4).zip(mask).enumerate() {
        let (x, y) = (i % side, i / side);
        let line = x % (side / 6) < 2 || y % (side / 6) < 2;
        let c = if line { [62, 92, 78] } else { [44, 68, 58] };
        let m = u32::from(m);
        p.copy_from_slice(&[(c[0] * m / 255) as u8, (c[1] * m / 255) as u8, (c[2] * m / 255) as u8, m as u8]);
    }
    if let Some(mut to) = PixmapMut::from_bytes(out, side as u32, side as u32) {
        let look = Look { scene: 0, side, scale: 1.0, pin: 0.0, settings: s.clone(), route: 0, marks: 0, party: false };
        marks(&mut to, &look, ui, 0.0, Some(0.0), None);
    }
    let high = (26.0 * ui) as usize;
    for (i, words) in ["Drag to move", "Scroll: zoom", "Shift + scroll: size"].into_iter().enumerate() {
        let top = side * 62 / 100 + i * high;
        if top + high < side
            && let Some(mut to) = PixmapMut::from_bytes(&mut out[top * side * 4..(top + high) * side * 4], side as u32, high as u32)
        {
            label(&mut to, ui, 15.0, words);
        }
    }
}

/// The small map in a window that copies of the screen leave out, for Pickup Feed to read the game's loot messages
/// behind it (`feed_runs`) where aLogs copies the screen: Windows 10 keeps no window like the map's own (`Layered`) out of them. The map's own
/// stays where it is for the mouse, so faint that nobody sees it, and the graphics card's (card.rs) shows the map.
#[derive(Default)]
struct Face {
    win: Option<crate::card::Window>,
    /// It could not be had: when that was, and how often in a row.
    no: Option<(Instant, u32)>,
    /// A frame is with it that it has not shown yet; and where the map's own window was last put, and how large.
    asked: bool,
    /// The map is seen in it.
    seen: bool,
    /// (none: the map's own window is to get the next picture too)
    under: Option<(i32, i32, i32, i32)>,
}

struct Frame {
    rgba: Vec<u8>,
    size: (usize, usize),
}

impl crate::card::Picture for Frame {
    fn bits(self: Box<Self>) -> crate::keyed::Bits {
        crate::keyed::ready_in(&self.rgba, self.size.0, self.size.1, &[[0, 0, self.size.0, self.size.1]])
    }

    fn hand(self: Box<Self>, to: crate::card::Take) {
        to(&self.rgba, self.size.0, self.size.1, &[[0, 0, self.size.0, self.size.1]]);
    }

    fn in_front(&self) -> bool {
        false
    }
}

impl Face {
    /// Whether the map is to be shown in it.
    fn ready(&mut self, wanted: bool) -> bool {
        if !wanted {
            if self.win.take().is_some() {
                crate::proof::line("the map is drawn in its own window again");
            }
            (self.no, self.asked, self.seen, self.under) = (None, false, false, None);
            return false;
        }
        if self.win.as_ref().is_some_and(crate::card::Window::gone) {
            self.lost();
        }
        if self.win.is_none() && self.no.is_none_or(|(since, times)| since.elapsed() >= Face::pause(times)) {
            self.win = crate::card::Window::new().filter(|w| w.card() && w.hide_from_capture(true));
            self.no = if self.win.is_some() { None } else { Some((Instant::now(), self.no.map_or(1, |n| n.1 + 1))) };
            crate::proof::line(if self.no.is_some() { "Pickup Feed can't read behind the map for now: Windows gave no window that it keeps out of copies of the screen (tried again later)" } else {
                "the map is drawn in a window that copies of the screen leave out: Pickup Feed reads behind it" });
        }
        self.win.is_some()
    }

    /// The graphics card let go of the window: as good as refused once. The map is in its own again in this turn, not
    /// only once another is made, and a card that fails at every picture isn't asked for a new one at every turn.
    fn lost(&mut self) {
        (self.win, self.no, self.asked, self.seen, self.under) = (None, Some((Instant::now(), 1)), false, false, None);
    }

    /// How long until it is tried again after so many refusals in a row: Windows may only have been slow (a loading
    /// screen), but a PC that never has one isn't asked all the time.
    fn pause(times: u32) -> Duration {
        Duration::from_secs(10 << times.saturating_sub(1).min(5))
    }

    /// The last frame asked for, seen as soon as it is painted; true while one is still being painted.
    fn turn(&mut self) -> bool {
        if self.asked && let Some(w) = &self.win {
            self.asked = !w.turn((0, 0, 0, 0), crate::card::Lies { by: 1.0, at: (0.0, 0.0) });
            self.seen |= !self.asked;
        }
        self.asked
    }

    fn show(&mut self, out: &[u8], at: (i32, i32, i32, i32), opacity: f64) {
        let Some(w) = &self.win else { return };
        let by = (opacity.clamp(0.0, 1.0) * 256.0) as u16;
        let rgba = out.iter().map(|v| (u16::from(*v) * by >> 8) as u8).collect();
        w.draw(Box::new(Frame { rgba, size: (at.2 as usize, at.3 as usize) }), at);
        self.asked = true;
        // (painted within a millisecond or two, mostly: seen in this frame still)
        let since = Instant::now();
        while self.turn() && since.elapsed() < Duration::from_millis(5) {
            std::thread::sleep(Duration::from_micros(300));
        }
    }

    fn park(&mut self) {
        if let Some(w) = &self.win {
            w.park();
        }
        (self.asked, self.seen, self.under) = (false, false, None);
    }
}

/// What the plug-in Pickup Feed (it copies the game's loot messages) holds for as long as it runs. That it exists is all
/// it says; Windows takes it away when that program ends, however it ends.
const FEED: &str = "Local\\AniiLogs.PickupFeed.Running";

/// Whether a program holds the event of this name.
fn feed_runs(name: &str) -> bool {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::Threading::OpenEventW;
        const SYNCHRONIZE: u32 = 0x0010_0000;
        let name: Vec<u16> = name.encode_utf16().chain([0]).collect();
        unsafe {
            let event = OpenEventW(SYNCHRONIZE, 0, name.as_ptr());
            !event.is_null() && CloseHandle(event) != 0
        }
    }
    #[cfg(not(windows))]
    {
        let _ = name;
        false
    }
}

/// How strongly the map's own window shows, of 255: as the player set it, or, with the map in `Face`, as faint as
/// Windows has it (still there for the mouse).
fn strength(face_on: bool, opacity: f64) -> i32 {
    if face_on { 1 } else { (opacity.clamp(0.0, 1.0) * 255.0) as i32 }
}

/// The thread that draws: while nothing is shown it waits, and the follower wakes it with the first place (follow.rs).
pub static DRAWING: std::sync::OnceLock<std::thread::Thread> = std::sync::OnceLock::new();

pub fn run(sh: Arc<Shared>, settings: Arc<Mutex<Settings>>, route: Arc<Mutex<Shown>>, drawn: Arc<Mutex<Drawn>>, save: impl Fn(&Settings)) {
    let Some(win) = Layered::new() else { return };
    let _ = DRAWING.set(std::thread::current());
    win.click_through(true);
    let mut hand = Hand::default();
    let mut placing = false;
    let mut excluded = None;
    // aLogs was seen copying the screen
    let mut copied = false;
    let mut glide = Glide::default();
    let mut sheet: Option<Sheet> = None;
    let mut making: Option<JoinHandle<Sheet>> = None;
    let mut mask: (usize, bool, Vec<u8>) = (0, true, vec![]);
    let mut out: Vec<u8> = vec![];
    let mut parked = true;
    let mut alpha = -1;
    let mut last = Instant::now();
    let mut pace = Pace::new();
    let mut spot = (0, 0);
    let mut was = Shown::default();
    // the size and zoom of the frame last shown; since when another is asked for whose sharp sheet is not there yet
    let mut drew: Option<(usize, f64)> = None;
    let mut turned: Option<Instant> = None;
    let mut popup: Option<Popup> = None;
    let (mut since, mut frames, mut spent) = (last, 0u32, Duration::ZERO);
    let mut over = Over::default();
    let (mut turns, mut did) = (crate::cost::Turns::default(), "drawing: nothing shown");
    let mut surface = crate::surface::Surface::new();
    let mut face = Face::default();
    let mut faced = false;
    // whether Pickup Feed runs, and when that was last looked at
    let (mut looked, mut feeding) = (None::<Instant>, false);
    // something moved while the graphics card still had the frame before
    let mut late = false;
    let mut shots = (last, None::<std::path::PathBuf>);
    // (with the full map's trace: each frame of the small one, into `small-map.csv`: when, its zoom and size, the place,
    // the way the player looks, how long it took, and whether its sheet is of this zoom)
    let mut small: Option<std::fs::File> = None;
    while !sh.quit.load(Ordering::Relaxed) {
        turns.turn(did);
        did = "drawing: nothing shown";
        layered::pump();
        let events = layered::take_events();
        let now = Instant::now();
        let dt = now.duration_since(last).as_secs_f64().min(0.1);
        last = now;
        if since.elapsed() >= Duration::from_secs(1) {
            let t = since.elapsed().as_secs_f64();
            let ms = if frames == 0 { 0.0 } else { (spent.as_secs_f64() * 100_000.0 / f64::from(frames)).round() / 100.0 };
            *drawn.lock().unwrap() = Drawn { fps: (f64::from(frames) / t).round() as u32, ms, shown: !parked };
            (since, frames, spent) = (now, 0, Duration::ZERO);
        }
        let (window, unlocked) = (*sh.window.lock().unwrap(), sh.placing.load(Ordering::Relaxed));
        if let Some(client) = window {
            let mut s = settings.lock().unwrap();
            let side = side_of(&s, client) as i32;
            let locked = s.locked && !unlocked;
            hand.step(&win, &events, &mut s, client, (!parked).then_some((spot.0, spot.1, side)), locked, &save);
        }
        let s = settings.lock().unwrap().clone();
        let seen = sh.seen.lock().unwrap().clone();
        // The copy of the screen other readers use must not have this map in it; a window's own picture never does.
        // aLogs lists no place for this window that readers could cover (shared-capture.md: the meter, Sanctum Helper
        // and the app's button only), so it stays out itself. That aLogs copies the screen is known from the first
        // such picture read, a frame or two after it began: once it did, the map stays out for as long as the plug-in
        // runs, so that no later change back and forth (Windows 10: every time the game comes to the front) leaves it
        // in a copy for those frames.
        copied |= seen.screen_copy;
        let hide = !s.recordable || copied || alogs_sanctum::shared_capture::clean_now();
        if excluded != Some(hide) {
            win.hide_from_capture(hide);
            excluded = Some(hide);
            crate::proof::line(match (hide, s.recordable, copied) {
                (false, ..) => "the map is in screenshots and recordings",
                (true, false, _) => "the map is out of screenshots and recordings: its setting is off",
                (true, true, true) => "the map is out of screenshots and recordings: aLogs copies the screen to read the game",
                (true, true, false) => "the map is out of screenshots and recordings for a moment: the meter takes a proof",
            });
        }
        // the pins over the game's own full map, in a window of their own
        {
            let way = route.lock().unwrap().clone();
            over.step(&sh, &s, &way, window, hide, &events);
        }
        let mut moved = glide.step(&seen, now, dt);
        if looked.is_none_or(|t| t.elapsed() >= Duration::from_millis(500)) {
            (looked, feeding) = (Some(now), feed_runs(FEED));
        }
        let face_on = face.ready(feeding && s.show && copied);
        if face_on != faced {
            (faced, moved, alpha) = (face_on, true, -1);
        }
        // (its window was lost and made anew: nothing is in it yet)
        moved |= face_on && face.under.is_none();
        let painting = face.turn();
        if shots.0.elapsed() >= Duration::from_secs(1) {
            shots = (now, shot_asked("shot-small-map"));
            let file = std::env::current_exe().ok().and_then(|e| e.parent().map(|d| d.join("trace-full-map"))).filter(|f| f.is_file());
            small = small.take().filter(|_| file.is_some()).or_else(|| std::fs::OpenOptions::new().create(true).append(true).open(file?.with_file_name("small-map.csv")).ok());
        }
        moved |= shots.1.is_some();
        let (Some(client), Some(world), Some(at), true) = (seen.client, &seen.world, glide.at, s.show) else {
            if let (true, Some(client)) = (unlocked, window) {
                let (ui, side) = (ui_scale(client.2.max(1) as usize, client.3.max(1) as usize), side_of(&s, client));
                let circle = s.shape != "square";
                let (x, y) = place_of(&s, client, side, side);
                let new = (mask.0, mask.1) != (side, circle);
                if new {
                    mask = (side, circle, shape(side, circle));
                }
                if new || parked || !placing || spot != (x, y) {
                    out.clear();
                    out.resize(side * side * 4, 0);
                    example(&s, side, &mask.2, ui as f32, &mut out);
                    face.park();
                    win.show_premultiplied(&out, side as i32, side as i32, x, y);
                    win.set_alpha(235);
                    (alpha, parked, placing, spot) = (235, false, true, (x, y));
                }
                std::thread::sleep(Duration::from_millis(10));
                continue;
            }
            placing = false;
            if !parked {
                win.park();
                face.park();
                parked = true;
                crate::proof::line(&format!("the map is taken off: {}", if !s.show { "switched off" } else if seen.client.is_none() { "the game is not in front" } else if seen.world.is_none() { "no world's map yet" } else { "no place" }));
            }
            // hidden for a while: the big pictures go
            if making.as_ref().is_some_and(JoinHandle::is_finished) {
                making = None;
            }
            sheet = None;
            // The pins over the game's full map go with it frame by frame: while they are shown, a turn as often as the
            // map itself is drawn. (It was every 60 ms and what the turn took, as for a map that shows nothing: ten
            // times a second by the pins' own trace, 22 Dec 2026, which is what a dragged map's pins looked like.)
            // One turn for each frame the screen itself draws (120 a second on the owner's), begun as that frame is
            // shown: put 60 times a second on a screen that draws 120, the pins went in steps twice the map's, 20 px
            // back and forth against it at a stroke's speed (the map dragged by a program with the pins' trace
            // beside it, 22 Dec 2026).
            if over.shown() {
                did = "drawing: pins over the full map";
                let waited = Instant::now();
                if !screen_drawn() {
                    let each = Duration::from_secs_f64(1.0 / f64::from(crate::perf::frames(s.fps).max(1)));
                    std::thread::sleep(each.saturating_sub(now.elapsed()));
                } else if waited.elapsed() < Duration::from_millis(1) {
                    // (it came back at once: not a turn after the other without a breath)
                    std::thread::sleep(Duration::from_millis(2));
                }
            } else {
                // (looked at every 60 ms, a place found was shown up to that much later)
                std::thread::park_timeout(Duration::from_millis(60));
            }
            continue;
        };
        if std::mem::take(&mut placing) {
            moved = true;
        }
        let way = route.lock().unwrap().clone();
        if way != was {
            was.clone_from(&way);
            moved = true;
        }
        let look = Look::new(&s, world, client, way.version, way.marks_version);
        // a sheet made for a look that has changed since (the wheel went on) is still nearer to it than the one before
        if let Some(h) = making.take_if(|h| h.is_finished())
            && let Ok(made) = h.join()
            && made.look.scene == look.scene
            && (made.look == look || !sheet.as_ref().is_some_and(|h| h.holds(&look, at)))
        {
            sheet = Some(made);
            moved = true;
        }
        // the wheel turned (closer, further, bigger, smaller): shown in this frame, from the sheet there is
        if drew != Some((look.side, look.scale)) {
            moved = true;
            if drew.is_some() {
                turned.get_or_insert(now);
            }
        }
        if let Some(since) = turned.filter(|_| sheet.as_ref().is_some_and(|h| h.holds(&look, at))) {
            turned = None;
            crate::proof::line(&format!("the map's zoom or size changed (zoom {:.2}, {} px): shown in the same frame, sharp {} ms later", s.zoom, look.side, since.elapsed().as_millis()));
        }
        if !sheet.as_ref().is_some_and(|h| h.holds(&look, at)) && making.is_none() {
            let (world, look) = (world.clone(), look.clone());
            // a little ahead along the player's way, so it lasts longer
            let to = (at.0 + glide.speed.0 * 0.3, at.1 + glide.speed.1 * 0.3);
            let to = if (to.0 - at.0).hypot(to.1 - at.1) * look.scale < look.side as f64 * 0.15 { to } else { at };
            let (hidden, done, marks) = (way.hidden.clone(), way.done.clone(), way.marks.clone());
            making = Some(std::thread::spawn(move || {
                below_normal();
                crate::cost::spent("map sheet", || Sheet::make(&world, look, to, &hidden, &done, &marks))
            }));
        }
        // the old sheet serves until the new one is there, at this look's zoom and size (`frame`), unless it is of another
        // world or the player is no longer on it
        let usable = sheet.as_ref().filter(|h| h.look.scene == look.scene && h.off(at) < h.side as f64 / 2.0);
        if let Some(h) = usable {
            let circle = s.shape != "square";
            if (mask.0, mask.1) != (look.side, circle) {
                mask = (look.side, circle, shape(look.side, circle));
                (moved, face.under) = (true, None);
            }
            // the words' room hangs under the map: the map itself stays where it is, unless it would push them off
            let high = look.side + strip(&way, ui_scale(client.2.max(1) as usize, client.3.max(1) as usize));
            let (x, y) = place_of(&s, client, look.side, high);
            // the pin menu: opened by a right-click on a pin, chosen by a click on it, gone by one anywhere else
            let ui = ui_scale(client.2.max(1) as usize, client.3.max(1) as usize);
            if let Some((cx, cy)) = hand.right.take() {
                let turn = if look.settings.turn { glide.camera.or(glide.heading).unwrap_or(0.0) } else { 0.0 };
                popup = pin_under(world, &look, &way, at, turn, (f64::from(cx - spot.0), f64::from(cy - spot.1))).map(|i| {
                    let p = &world.pins[i];
                    let done = way.done.contains(&i);
                    let what = p.done_word();
                    let name = &world.kinds[p.kind].name;
                    let words = if done { format!("{name}: mark as not {what}") } else { format!("{name}: mark as {what}") };
                    Popup::new(world.region.id, p.key.clone(), !done, words, (cx - spot.0, cy - spot.1), look.side, ui)
                });
                // (the map's own window takes the clicks, and only where its picture has something: it gets the menu too)
                (moved, face.under) = (true, None);
                front(sh.game.load(Ordering::Relaxed));
            }
            if let Some(chosen) = hand.pick.take() {
                if let (true, Some(m)) = (chosen, popup.take()) {
                    sh.marking.lock().unwrap().push((m.map, m.key, m.on));
                }
                popup = None;
                (moved, face.under) = (true, None);
                front(sh.game.load(Ordering::Relaxed));
            }
            if popup.as_ref().is_some_and(|m| m.since.elapsed() > Duration::from_secs(8) || m.map != world.region.id) {
                popup = None;
                (moved, face.under) = (true, None);
            }
            hand.popup = popup.as_ref().map(|m| (spot.0 + m.rect.0, spot.1 + m.rect.1, m.rect.2, m.rect.3));
            late |= moved;
            if (late || parked || spot != (x, y)) && !painting {
                late = false;
                let t0 = Instant::now();
                out.resize(look.side * high * 4, 0);
                compose(world, h, &look, &mask.2, at, glide.heading, glide.camera, client, &way, &mut out);
                if let (Some(m), Some(mut to)) = (&popup, PixmapMut::from_bytes(&mut out, look.side as u32, high as u32)) {
                    m.draw(&mut to, ui as f32);
                }
                if let Some(file) = shots.1.take() {
                    shot(&file, (&out, look.side, high), (x, y), "");
                }
                // through one kept bitmap (surface.rs), not a new one a frame
                let place = (x, y, look.side as i32, high as i32);
                // (the window copies leave out first: the map's own turns faint only once the map is seen there)
                if face_on {
                    face.show(&out, place, s.opacity);
                }
                if !face_on || face.under != Some(place) {
                    alpha = strength(face_on && face.seen, s.opacity);
                    surface.show(win.hwnd, &out, (place.2, place.3), (x, y), alpha as u8);
                    face.under = face_on.then_some(place);
                }
                if parked {
                    crate::proof::line(&format!("the map is shown: {} at zoom {:.2}, {} px, at {x},{y} of the screen", world.region.name, s.zoom, look.side));
                }
                if let Some(file) = &mut small {
                    use std::io::Write;
                    let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis());
                    let _ = writeln!(file, "{ms},{:.3},{},{:.2},{:.2},{:.1},{:.2},{}", s.zoom, look.side, at.0, at.1, glide.heading.unwrap_or(-1.0), t0.elapsed().as_secs_f64() * 1000.0, u8::from(h.look == look));
                }
                (spot, parked, drew) = ((x, y), false, Some((look.side, look.scale)));
                (frames, spent) = (frames + 1, spent + t0.elapsed());
                did = "drawing: a frame";
            } else {
                did = "drawing: nothing moved";
            }
            // (changed with no new picture)
            let a = strength(face_on && face.seen, s.opacity);
            if a != alpha {
                win.set_alpha(a);
                alpha = a;
            }
        }
        pace.wait(crate::perf::frames(s.fps));
    }
    win.park();
    face.park();
    if let Some(w) = &over.win {
        w.park();
    }
}

/// Our pins over the game's own full map (fullmap.rs): a window of their own over the part of the game's picture they
/// are in (redrawn only when the view or the pins change), and their right-click menu.
#[derive(Default)]
struct Over {
    win: Option<crate::card::Window>,
    excluded: Option<bool>,
    /// The window is kept out of copies of the screen now (asked for, and Windows did it): the pictures the full map
    /// is read from have no pin of ours in them, and nothing need be left out of them.
    unseen: bool,
    /// What is drawn now: the view it was read at, the route's and marks' versions, the settings, the game's place on
    /// the screen, the menu open or not, and which list of pins the game leaves us.
    drawn: Option<Key>,
    /// The view the pins were drawn at, where the window was put then, the pins' places in it, and how far it has been
    /// moved on since with the map (a later view, and the mouse dragging it: `Drag`).
    drawn_at: Option<crate::fullmap::View>,
    put: (i32, i32),
    places: Vec<(f32, f32)>,
    moved: (i32, i32),
    told: (i32, i32),
    /// The graphics card let go of the window: the one with a see-through colour from then on (card.rs).
    plain: bool,
    /// Where the map is now: by the views read off its pictures and by the mouse (tracker.rs).
    track: crate::tracker::Tracker,
    /// The last look taken in (when its picture was taken).
    seen: Option<Instant>,
    /// Glances at the map's middle while it moves (fullmap.rs), and when one last gave a view.
    glancer: Option<crate::fullmap::Glancer>,
    glanced: Option<Instant>,
    /// For measuring by hand: while a file `trace-full-map` lies beside the program, where the pins are put, frame by
    /// frame, into `full-map-trace.csv` there (looked for once a second).
    trace: (Option<Instant>, Option<std::fs::File>),
    /// For measuring by hand: while a file `mark-full-map` lies there too, the pins are left in copies of the
    /// screen with green squares on the ground, so that a copy of the screen shows where the pins really are on it
    /// beside where the game's map is (shake.rs; not what a player has: no glance is taken so).
    marked: bool,
    /// With the trace: each view taken in, into `full-map-views.csv` (when, a look's 1 or a glance's 0, how old its
    /// picture was, the zoom, the place).
    views: Option<std::fs::File>,
    parked: bool,
    /// The view at which no pin of ours was in the picture (`rest`): nothing is asked for again until it moves.
    empty: Option<crate::fullmap::View>,
    /// A drawing being made on another thread (`Drawing`), for the view and of the things it is made for.
    job: Option<Job>,
    /// Whether the game's map is still there under them.
    gone: crate::fullmap::Gone,
    /// The mouse had the map (its left button down) at the last event heard.
    pressed: bool,
    /// The mouse, event by event (mouse.rs), while the pins are shown; and whether listening was tried.
    hand: Option<crate::mouse::Hand>,
    hand_tried: bool,
    /// The controller's sticks (stick.rs), while the pins are shown.
    sticks: Option<crate::stick::Sticks>,
    /// For the trace: the wheel's turn since its last line, whether a new drawing was put on the screen (1 made on
    /// the side, 2 at once), and how many things the mouse was heard to do.
    wheel: i32,
    redrawn: u8,
    heard: usize,
    glances: usize,
    /// Since when the map has stood (for a new drawing), and when the last drawing was asked for.
    rested: Option<Instant>,
    asked_at: Option<Instant>,
    /// With the trace: each drawing asked for, with its pins and where, into `full-map-drawn.csv`.
    drawn_list: Option<std::fs::File>,
    /// Asked for once, for measuring by hand (`shot_asked`).
    shot: Option<std::path::PathBuf>,
    /// The pane with the drawing is on the screen (not taken off while the zoom changes): for the trace.
    seen_now: bool,
    /// For the trace: why the drawings since its last line were asked for (`step`).
    why: u32,
    /// The menu open: it, and where on the screen the game's picture's corner was.
    popup: Option<Popup>,
    right: bool,
    left: bool,
    through: Option<bool>,
}

/// What a drawing is made for: the zoom, the route's and marks' versions, the settings, the game's place on the
/// screen, the menu open or not, and which lists of pins the game leaves us.
type Key = (f64, u64, u64, Settings, (i32, i32, i32, i32), Option<Instant>, usize);

/// A drawing of the pins asked of the pane not seen (keyed.rs): for which view, of what, and where its pins are in it.
struct Job {
    view: crate::fullmap::View,
    key: Key,
    places: Vec<(f32, f32)>,
}

/// Where the game's map of this world ends, past which it does not let its picture go (world.rs `map_ends`): on a map
/// of its own, where its art does. (Astra's, dragged against each of its four sides by a program, 23 Dec 2026: the
/// picture's edges came to lie at 0 and 5131 across and at 0 and 3418 down of its 5120 x 3413, and the pins, which
/// were held at no end there, went on with the mouse 890 px. Should a map go on past it, the tracker sees that and
/// holds nothing there.)
fn ends_of(shown: &crate::fullmap::Shown) -> Option<(f64, f64, f64, f64)> {
    // (the art's size by what the views are told from: a world looked at from another keeps no picture of its own)
    shown.world.region.map_ends().or_else(|| shown.arts.iter().find(|a| a.1 == (0.0, 0.0)).map(|a| (0.0, 0.0, a.0.size.0 as f64, a.0.size.1 as f64)))
}

/// How far the marks for measuring by hand lie from one another (`Over::marked`, shake.rs), in the art's pixels.
pub const MARKS: f64 = 240.0;

/// All a drawing of the pins over the full map is made from, to be made on any thread: each world on the game's map
/// with its view, how it is drawn, which of its pins, and the route's done ones and marks; the menu; the size of the
/// game's picture.
///
/// Made in the drawing loop, a drawing held the pins where they were for as long as it took: 40 to 146 ms at 4K, at
/// nearly every look while the map was dragged (each tells of more pins the game leaves us), so the pins stood and
/// leapt several times a stroke (the pins' trace, 22 Dec 2026). It is made by the thread of the pane it is painted in
/// (keyed.rs) while the loop goes on moving the pane that is seen with the map.
struct Drawing {
    worlds: Vec<(Arc<World>, crate::fullmap::View, Look, HashSet<usize>, Arc<HashSet<usize>>, Arc<Vec<i8>>)>,
    popup: Option<Popup>,
    size: (i32, i32),
    ui: f32,
    /// Green squares on the ground, `MARKS` apart (`Over::marked`).
    mark: bool,
}

impl Drawing {
    /// The window's pixels (keyed.rs), all of the game's picture. Each pin's picture is stamped at its size
    /// (`sprite`), and only the boxes around the pins and the menu are made the window's: all 8 million pixels of a 4K
    /// picture took 17 ms whatever was on them, and the pins 38 millionths of a second each on top
    /// (full_map_drawing_cost, 22 Dec 2026).
    fn bits(&self) -> crate::keyed::Bits {
        let mut bits = None;
        self.made(&mut |canvas, w, h, boxes| bits = Some(crate::keyed::ready_in(canvas, w, h, boxes)));
        bits.expect("made() hands the drawing on once")
    }

    /// The drawing made and handed on: its pixels (premultiplied RGBA), its size, and the boxes around the pins.
    fn made(&self, to: crate::card::Take) {
        let (w, h) = (self.size.0.max(1) as usize, self.size.1.max(1) as usize);
        let (mut canvas, boxes) = self.canvas(true);
        to(&canvas, w, h, &boxes);
        // the drawing's own pixels are kept for the next, nothing in them again
        for [x0, y0, x1, y1] in boxes {
            for y in y0..y1 {
                canvas[(y * w + x0) * 4..(y * w + x1) * 4].fill(0);
            }
        }
        *CANVAS.lock().unwrap() = Some((canvas, w, h));
    }

    /// The drawing (premultiplied RGBA, `size`), and the boxes (left, top, right, bottom) outside which it is nothing.
    fn canvas(&self, stamped: bool) -> (Vec<u8>, Vec<[usize; 4]>) {
        let (w, h) = (self.size.0.max(1) as usize, self.size.1.max(1) as usize);
        let mut out = CANVAS.lock().unwrap().take().filter(|c| (c.1, c.2) == (w, h)).map_or_else(|| vec![0u8; w * h * 4], |c| c.0);
        // (told in squares 16 pixels a side, each once: the boxes around pins that crowd a map zoomed far out lie
        // over one another many times)
        const SQUARE: usize = 16;
        let across = w.div_ceil(SQUARE);
        let mut squares = vec![false; across * h.div_ceil(SQUARE)];
        let mut touched = |x0: f64, y0: f64, x1: f64, y1: f64| {
            if x1 > 0.0 && y1 > 0.0 && x0 < w as f64 && y0 < h as f64 {
                let (sx0, sy0) = (x0.max(0.0) as usize / SQUARE, y0.max(0.0) as usize / SQUARE);
                let (sx1, sy1) = ((x1.ceil() as usize).min(w - 1) / SQUARE, (y1.ceil() as usize).min(h - 1) / SQUARE);
                for sy in sy0..=sy1 {
                    squares[sy * across + sx0..=sy * across + sx1].fill(true);
                }
            }
        };
        if let Some(mut to) = PixmapMut::from_bytes(&mut out, w as u32, h as u32) {
            for (world, view, look, keep, done, marks) in &self.worlds {
                let not_drawn: HashSet<usize> = (0..world.pins.len()).filter(|i| !keep.contains(i)).collect();
                pins_as(&mut to, world, look, &not_drawn, done, marks, |x, y| view.to_screen((x, y)), stamped);
                // (a pin's picture, its badge, tick and marks lie within three fifths of its size each way of its place)
                let reach = look.pin * 0.6 + 3.0;
                for &i in keep {
                    let (x, y) = view.to_screen((f64::from(world.pins[i].x), f64::from(world.pins[i].y)));
                    touched(x - reach, y - reach, x + reach, y + reach);
                }
            }
            if let Some(m) = &self.popup {
                m.draw(&mut to, self.ui);
                touched(f64::from(m.rect.0) - 8.0, f64::from(m.rect.1) - 8.0, f64::from(m.rect.0 + m.rect.2) + 8.0, f64::from(m.rect.1 + m.rect.3) + 8.0);
            }
        }
        if let Some((_, view, ..)) = self.worlds.first().filter(|_| self.mark) {
            let (from, to) = (view.at, view.to_art((w as f64, h as f64)));
            let every = |a: f64, b: f64| (a / MARKS).ceil() as i64..=(b / MARKS).floor() as i64;
            for (i, j) in every(from.1, to.1).flat_map(|j| every(from.0, to.0).map(move |i| (i, j))) {
                let (x, y) = view.to_screen((i as f64 * MARKS, j as f64 * MARKS));
                let (cx, cy) = (x.round() as usize, y.round() as usize);
                if cx < 8 || cy < 8 || cx + 8 > w || cy + 8 > h {
                    continue;
                }
                for y in cy - 8..cy + 8 {
                    out[(y * w + cx - 8) * 4..(y * w + cx + 8) * 4].chunks_exact_mut(4).for_each(|p| p.copy_from_slice(&[0, 255, 0, 255]));
                }
                touched(x - 9.0, y - 9.0, x + 9.0, y + 9.0);
            }
        }
        // each run of squares in a row is one box
        let mut boxes = vec![];
        for (sy, row) in squares.chunks(across).enumerate() {
            let mut sx = 0;
            while sx < across {
                if !row[sx] {
                    sx += 1;
                    continue;
                }
                let from = sx;
                while sx < across && row[sx] {
                    sx += 1;
                }
                boxes.push([from * SQUARE, sy * SQUARE, (sx * SQUARE).min(w), ((sy + 1) * SQUARE).min(h)]);
            }
        }
        (out, boxes)
    }
}

impl crate::card::Picture for Drawing {
    fn bits(self: Box<Self>) -> crate::keyed::Bits {
        Drawing::bits(&self)
    }

    fn hand(self: Box<Self>, to: crate::card::Take) {
        self.made(to);
    }
}

/// The last drawing's own pixels (and their size), nothing in them, for the next: 33 MB at 4K, which fresh from
/// Windows cost as long to touch as the pins to draw. Let go with the pins off the map (`Over::park`).
static CANVAS: Mutex<Option<(Vec<u8>, usize, usize)>> = Mutex::new(None);

/// Our pins over the full map this many times the size of the minimap's: the game's own icons there are about so
/// large (a chest's 60 px across at 4K, where a pin of the size the plug-in starts with is 32).
const FULL_MAP_PINS: f64 = 1.75;

/// A drawing of the pins over the full map goes on this far past each side of the picture (at 1080p), so that the pins
/// beyond it come in and go out with the map as it is dragged. (Made as large as the picture, a strip along the edge
/// had no pins until the next drawing, and they came and went there in lots, 23 Dec 2026.)
const PAST_THE_EDGE: f64 = 128.0;

/// For measuring by hand: a file of this name beside the program (`shot-full-map`, `shot-small-map`) asks once for what
/// is drawn there, written as it is (shake.rs lays it over a copy of the game's picture, which has none of it).
fn shot_asked(name: &str) -> Option<std::path::PathBuf> {
    let dir = std::env::current_exe().ok()?.parent()?.to_path_buf();
    let file = dir.join(name);
    (file.is_file() && std::fs::remove_file(&file).is_ok()).then_some(file)
}

/// The drawing (premultiplied RGBA, `w` x `h`) whose corner lies at `x`, `y` of the screen, and what is told of it.
fn shot(file: &std::path::Path, (data, w, h): (&[u8], usize, usize), (x, y): (i32, i32), told: &str) {
    let _ = std::fs::write(file.with_extension("rgba"), data);
    let _ = std::fs::write(file.with_extension("txt"), format!("{w} {h} {x} {y}\n{told}"));
}

/// The pins drawn over the full map: where on the game's picture (px), those of its world shown with these settings,
/// none under the game's interface, nor for a pin past the picture's edge under what is of it at the edge there.
/// `past`: those that far outside the picture too (0: only those all of which is in it).
#[allow(clippy::too_many_arguments)]
fn over_pins(world: &World, look: &Look, hidden: &HashSet<usize>, free: &HashSet<usize>, menus: &(usize, Vec<bool>), view: crate::fullmap::View, size: (usize, usize), past: f64) -> Vec<(usize, f64, f64)> {
    let chosen: Vec<bool> = world.kinds.iter().map(|k| look.settings.kinds().contains(&k.id)).collect();
    let r = if past > 0.0 { -past - look.pin / 2.0 } else { look.pin / 2.0 };
    // only where the game's own map shows nothing of its own (`free`)
    world.pins.iter().enumerate().filter(|(i, p)| free.contains(i) && !hidden.contains(i) && (look.settings.layer(&p.layer) || chosen[p.kind])).filter_map(|(i, p)| {
        let (x, y) = view.to_screen((f64::from(p.x), f64::from(p.y)));
        let inside = x >= r && y >= r && x <= size.0 as f64 - r && y <= size.1 as f64 - r;
        // (not under the game's own buttons, nor under a menu it has open over its map)
        let near = (x.clamp(0.0, size.0 as f64 - 1.0), y.clamp(0.0, size.1 as f64 - 1.0));
        (inside && !crate::fullmap::covered(near, size) && !crate::fullmap::under_menu(menus, near, size)).then_some((i, x, y))
    }).collect()
}

impl Over {
    fn park(&mut self, sh: &Shared) {
        if !self.parked
            && let Some(w) = &self.win
        {
            w.park();
        }
        (self.parked, self.drawn, self.drawn_at, self.popup, self.seen, self.glanced, self.empty) = (true, None, None, None, None, None, None);
        (self.job, self.hand, self.hand_tried, self.sticks, self.glancer) = (None, None, false, None, None);
        if let Some(told) = self.track.sticks_told() {
            crate::proof::line(&told);
        }
        self.track.forget();
        sh.near.lock().unwrap().clear();
        CANVAS.lock().unwrap().take();
        Over::tell(sh, vec![], 0.0);
    }

    /// No pin of ours is in the picture (open water, the dark beyond the map): the pane is put away, and all that
    /// is known of where the map is stays. (This was `park`: the mouse's listener stopped and the place forgotten,
    /// every twelfth of a second for as long as the map showed no pin, and begun again from the last look's view
    /// each time: the place kept by the mouse was 244 px off when land came back. The map dragged against its ends
    /// by a program, 22 Dec 2026.)
    fn rest(&mut self, sh: &Shared, view: crate::fullmap::View) {
        if !self.parked
            && let Some(w) = &self.win
        {
            w.park();
        }
        (self.parked, self.drawn, self.drawn_at, self.job, self.seen_now, self.empty) = (true, None, None, None, false, Some(view));
        CANVAS.lock().unwrap().take();
        Over::tell(sh, vec![], 0.0);
    }

    /// Pins are over the full map now, or may be at the next frame: a turn for each of the screen's frames. A map
    /// dragged on over ground without a pin of ours (`rest`) counts too: looked at every 60 ms then, as a map that
    /// shows nothing, the pins of the ground after it came in late and 130 px off, and the mouse's way was let go by
    /// in steps as long (the map dragged by a program with the pins' trace beside it, 23 Dec 2026). And so does a first
    /// drawing on its way, which is there within a frame or two and was only seen at the next look.
    fn shown(&self) -> bool {
        self.drawn.is_some() || self.job.is_some() || self.empty.is_some() && self.track.stirring(Instant::now())
    }

    /// Whether the pins' places are being written down (see `trace`).
    fn trace(&mut self) -> bool {
        if self.trace.0.is_none_or(|t| t.elapsed() > Duration::from_secs(1)) {
            self.trace.0 = Some(Instant::now());
            let beside = std::env::current_exe().ok().and_then(|e| e.parent().map(std::path::Path::to_path_buf));
            let wanted = beside.as_ref().is_some_and(|d| d.join("trace-full-map").is_file());
            self.marked = beside.as_ref().is_some_and(|d| d.join("mark-full-map").is_file());
            if wanted && self.trace.1.is_none() {
                let open = |name: &str| beside.as_ref().and_then(|d| std::fs::OpenOptions::new().create(true).append(true).open(d.join(name)).ok());
                (self.trace.1, self.views, self.drawn_list) = (open("full-map-trace.csv"), open("full-map-views.csv"), open("full-map-drawn.csv"));
            } else if !wanted {
                (self.trace.1, self.views, self.drawn_list) = (None, None, None);
            }
            self.shot = self.shot.take().or_else(|| shot_asked("shot-full-map").filter(|_| wanted));
        }
        self.trace.1.is_some()
    }

    /// What is over the full map from now on, for the watch (fullmap.rs): a copy of the screen it reads may have our
    /// pins in it. What was there until now is kept a little longer: a picture read now may be that old.
    fn tell(sh: &Shared, places: Vec<(f32, f32)>, reach: f32) {
        let mut told = sh.over.lock().unwrap();
        if places.is_empty() && told.last().is_none_or(|l| l.1.is_empty()) {
            return;
        }
        told.push((Instant::now(), Arc::new(places), reach));
        // one is over when the next began
        while told.len() > 1 && told[1].0.elapsed() > crate::fullmap::LINGER {
            told.remove(0);
        }
    }

    fn step(&mut self, sh: &Shared, s: &Settings, way: &Shown, window: Option<(i32, i32, i32, i32)>, hide: bool, events: &[(usize, Mouse, i32, i32)]) {
        let full = sh.full.lock().unwrap().clone();
        let on_interface = |pointer: Option<(i32, i32)>| window.is_some_and(|c| pointer.is_none_or(|(x, y)| x < c.0 || y < c.1 || x >= c.0 + c.2 || y >= c.1 + c.3
            || crate::fullmap::covered((f64::from(x - c.0), f64::from(y - c.1)), (c.2.max(1) as usize, c.3.max(1) as usize))));
        // (where the game may have something of its own: the map is waited for there)
        self.track.held_fast = window.map(|c| ((c.0, c.1), crate::fullmap::held_fast((c.2.max(1) as usize, c.3.max(1) as usize))));
        // what the mouse did since the last frame, each at its own moment (mouse.rs); then where it is now
        let did = self.hand.as_ref().map(crate::mouse::Hand::take).unwrap_or_default();
        self.heard += did.len();
        let swapped = crate::mouse::swapped();
        // (where the button went down since the last frame: a quick tap is over before the next one looks)
        let mut tap = None;
        for (when, p, down, wheel) in did {
            let pressed = crate::mouse::drags(down, swapped);
            if pressed && !self.pressed {
                tap = Some(p);
            }
            self.pressed = pressed;
            self.track.mouse(when, Some(p), crate::mouse::drags(down, swapped) && self.popup.is_none(), on_interface(Some(p)));
            if wheel != 0 {
                // (over the map itself, with where on the game's picture the pointer is: the map zooms about it)
                let on_map = window.filter(|_| !on_interface(Some(p))).map(|c| (f64::from(p.0 - c.0), f64::from(p.1 - c.1)));
                self.track.wheel(when, f64::from(wheel) / 120.0, on_map);
            }
            self.wheel += wheel;
        }
        let at = Instant::now();
        let held = crate::mouse::drags(u8::from(button(0x01)) | u8::from(button(0x02)) << 1, swapped);
        let pointer = cursor();
        self.track.mouse(at, pointer, held && self.popup.is_none(), on_interface(pointer));
        // and what the controller's sticks did
        for (when, left, right) in self.sticks.as_ref().map(crate::stick::Sticks::take).unwrap_or_default() {
            self.track.stick(when, left);
            self.track.turn(when, right);
        }
        // the map going with the hand, at a speed of its own, or followed by glances: the watch keeps the view it has
        // through a look that finds none (the pins know where the map is)
        let dragging = self.track.dragging() || self.track.going() || self.glanced.is_some_and(|t| t.elapsed() < Duration::from_millis(300));
        sh.dragging.store(dragging, Ordering::Relaxed);
        // Shown while the follower has a view: it takes it away itself when the map is gone or cannot be lined up, so
        // this is only for a follower that has stopped. (700 ms took the pins off a map that stood whenever one look
        // ran long.)
        let fresh = Duration::from_millis(2000);
        let (Some(f), Some(client), true) = (full.filter(|f| f.alive.elapsed() < fresh), window, s.show && s.full_map && !crate::filter::hides()) else {
            self.gone.rest();
            self.park(sh);
            return;
        };
        let mut f = f;
        if f.blind {
            self.gone.rest();
        } else {
            f.blind = self.gone.look(&sh.full, &sh.went, sh.game.load(Ordering::Relaxed), (client.2, client.3), f.taken);
        }
        if !self.hand_tried {
            (self.hand, self.hand_tried, self.sticks) = (crate::mouse::Hand::start(), true, Some(crate::stick::Sticks::start()));
            crate::proof::line(if self.hand.is_some() { "the pins over the full map go with the mouse as it moves, event by event" } else { "the mouse's events could not be listened to: the pins over the full map go by where it is each frame" });
        }
        // Where the map is now (tracker.rs): told of the game's picture and its map's ends, of each new look, of the
        // watch seeing the picture change, and of the glances taken meanwhile.
        let ui_now = ui_scale(client.2.max(1) as usize, client.3.max(1) as usize);
        self.track.of((client.2.max(1) as usize, client.3.max(1) as usize), ui_now, ends_of(&f));
        self.track.zooms(f.world.region.wheel_zooms());
        let traced = self.trace();
        let wrote = |file: &mut Option<std::fs::File>, exact: bool, v: crate::fullmap::View, taken: Instant| {
            use std::io::Write;
            if let Some(file) = file {
                let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis());
                let _ = writeln!(file, "{ms},{},{},{:.6},{:.2},{:.2}", u8::from(exact), taken.elapsed().as_millis(), v.by, v.at.0, v.at.1);
            }
        };
        if self.seen != Some(f.taken) {
            self.seen = Some(f.taken);
            self.track.view(f.view, f.taken, at, true);
            wrote(&mut self.views, true, f.view, f.taken);
        }
        if sh.stir.swap(false, Ordering::Relaxed) {
            self.track.stir(at);
        }
        for (view, taken) in self.glancer.as_ref().map(crate::fullmap::Glancer::take).unwrap_or_default() {
            self.track.view(view, taken, at, false);
            wrote(&mut self.views, false, view, taken);
            (self.glanced, self.glances) = (Some(at), self.glances + 1);
        }
        // the map dragged on since: the pins with it, where the mouse had the map `PANE_AHEAD` ago
        // (counted from the screen's own frame, not from when this turn happens to begin)
        let frame = screen_clock().and_then(|(next, each)| next.checked_sub(each)).filter(|t| *t <= at && at.duration_since(*t) < Duration::from_millis(20)).unwrap_or(at);
        self.track.turned(frame.checked_sub(PANE_AHEAD).unwrap_or(at));
        let view = self.track.at(frame.checked_sub(PANE_AHEAD).unwrap_or(at)).unwrap_or(f.view);
        // (and on its way to the zoom the wheel has sent it to: where the pane goes; `view` is where that ends)
        let going = self.track.on_its_way(frame.checked_sub(PANE_AHEAD).unwrap_or(at)).unwrap_or(view);
        let was = {
            let mut was = sh.near.lock().unwrap();
            was.push_back((view, at));
            while was.front().is_some_and(|w| at.saturating_duration_since(w.1) > crate::fullmap::WAS) {
                was.pop_front();
            }
            was.clone()
        };
        // Glances while the map moves or may be about to, when no pin of ours is in a copy of the screen (a glance
        // leaves nothing out of its picture).
        let stirring = self.track.stirring(at);
        if self.unseen && stirring && !f.blind {
            let ask = crate::fullmap::Ask { game: sh.game.load(Ordering::Relaxed), size: (client.2, client.3), near: view, was, arts: f.arts.clone(), zooming: self.track.zooming(at), fast: self.track.let_go_lately(at) || self.track.drag_begins(at) };
            self.glancer.get_or_insert_with(crate::fullmap::Glancer::start).ask(Some(ask));
        } else if let Some(g) = &self.glancer {
            g.ask(None);
        }
        if traced {
            use std::io::Write;
            let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis());
            if let Some(file) = &mut self.trace.1 {
                let (px, py) = pointer.unwrap_or((-1, -1));
                let lags = self.track.lags();
                let _ = writeln!(file, "{ms},{:.6},{:.2},{:.2},{:.6},{:.2},{:.2},{},{},{},{},{},{px},{py},{},{},{},{},{},{},{},{},{:.6},{},{},{}", going.by, going.at.0, going.at.1, f.view.by, f.view.at.0, f.view.at.1,
                    f.taken.elapsed().as_millis(), u8::from(self.track.dragging()), u8::from(held), u8::from(self.track.going()), lags.0.as_millis(),
                    self.wheel, self.redrawn, u8::from(self.job.is_some()), self.heard, self.glances, u8::from(stirring), lags.1.as_millis(),
                    u8::from(self.seen_now), self.drawn.as_ref().map_or(0.0, |d| d.0), std::mem::take(&mut self.why), u8::from(f.blind), if self.parked { 0 } else { self.places.len() });
                (self.wheel, self.redrawn, self.heard, self.glances) = (0, 0, 0, 0);
            }
        }
        // (the graphics card let go of it: the pins off, and another window from the next turn)
        if self.win.as_ref().is_some_and(crate::card::Window::gone) {
            self.park(sh);
            (self.win, self.excluded, self.through, self.plain) = (None, None, None, true);
        }
        if self.win.is_none() {
            self.win = if self.plain { crate::card::Window::plain() } else { crate::card::Window::new() };
            if let Some(w) = &self.win {
                w.click_through(true);
            }
        }
        let Some(win) = &self.win else { return };
        let hide = hide && !self.marked;
        // Nothing in the picture tells where the map is (fullmap.rs `Shown::blind`): no pins by a place only the
        // mouse knows. The place is kept, above, for the watch to follow on from.
        if f.blind {
            if !self.parked && self.seen_now {
                win.show(false);
            }
            self.seen_now = false;
            return;
        }
        if self.excluded != Some(hide) {
            self.unseen = win.hide_from_capture(hide);
            self.excluded = Some(hide);
            crate::proof::line(match (hide, self.unseen) {
                (false, _) => "the pins over the full map are in screenshots and recordings",
                (true, true) => "the pins over the full map are out of screenshots and recordings: aLogs' pictures of the map have none of them",
                (true, false) => "the pins over the full map could not be kept out of copies of the screen: their places are left out of the pictures the map is read from",
            });
        }
        let world = &f.world;
        // the route's done and hidden pins when they are this world's
        let (none, no_marks) = (Arc::new(HashSet::new()), Arc::new(vec![]));
        let ours = way.map == world.region.id;
        let (hidden, done, marks) = if ours { (&way.hidden, &way.done, &way.marks) } else { (&none, &none, &no_marks) };
        let mut look = Look::new(s, world, client, if ours { way.version } else { 0 }, if ours { way.marks_version } else { 0 });
        look.pin *= FULL_MAP_PINS;
        let ui = ui_scale(client.2.max(1) as usize, client.3.max(1) as usize);
        // the worlds beside this one on the game's map: each with its view (its art lies so far from this one's), and
        // the route's done and hidden pins when it is the route's world
        let beside: Vec<_> = f.also.iter().map(|(w, lies, free)| {
            let theirs = way.map == w.region.id;
            let mut look = Look::new(s, w, client, if theirs { way.version } else { way.beside.iter().find(|b| b.0 == w.region.id).map_or(0, |b| told_by(&b.1, &b.2)) }, if theirs { way.marks_version } else { 0 });
            look.pin *= FULL_MAP_PINS;
            let (hidden, done, marks) = if theirs { (&way.hidden, &way.done, &way.marks) } else { way.beside.iter().find(|b| b.0 == w.region.id).map_or((&none, &none, &no_marks), |b| (&b.2, &b.1, &no_marks)) };
            (w, crate::fullmap::View { by: view.by, at: (view.at.0 + lies.0, view.at.1 + lies.1) }, look, free, hidden, done, marks)
        }).collect();
        // the menu: a right-click on a pin opens it (the mouse goes on to the game too), a click on it chooses, a click
        // anywhere else closes it
        let mouse = cursor().map(|(x, y)| (x - client.0, y - client.1));
        let (right, left) = (button(0x02), button(0x01));
        let mut changed = false;
        if right && !self.right && s.menu
            && let Some((mx, my)) = mouse
        {
            // (this world's pins, and those of the worlds beside it)
            let all = std::iter::once((world, view, &look, &*f.free, hidden, done)).chain(beside.iter().map(|b| (b.0, b.1, &b.2, &**b.3, b.4, b.5)));
            let at = all.flat_map(|(world, view, look, free, hidden, done)| {
                over_pins(world, look, hidden, free, &f.menus, view, f.size, 0.0).into_iter().filter(move |(i, _, _)| s.markable(&world.pins[*i]))
                    .map(move |(i, x, y)| (world, done, i, (x - f64::from(mx)).hypot(y - f64::from(my))))
            }).filter(|(_, _, _, d)| *d <= look.pin * 0.7).min_by(|a, b| a.3.total_cmp(&b.3));
            self.popup = at.map(|(world, done, i, _)| {
                let p = &world.pins[i];
                let is_done = done.contains(&i);
                let what = p.done_word();
                let name = &world.kinds[p.kind].name;
                let words = if is_done { format!("{name}: mark as not {what}") } else { format!("{name}: mark as {what}") };
                Popup::within(world.region.id, p.key.clone(), !is_done, words, (mx, my), (client.2 as usize, client.3 as usize), ui)
            });
            changed = true;
        }
        // a place to teleport to, clicked: likely where the player is next (arrive.rs)
        if let Some((mx, my)) = tap.map(|(x, y)| (x - client.0, y - client.1)).or(mouse.filter(|_| left && !self.left)) {
            let near = std::iter::once((world, view)).chain(beside.iter().map(|b| (b.0, b.1)))
                .flat_map(|(w, view)| crate::arrive::teleports(w).map(move |p| { let q = view.to_screen(p); (w.region.id, p, (q.0 - f64::from(mx)).hypot(q.1 - f64::from(my))) }))
                // (Astra's Horizon Square has its icon 50 px of 2160 above its place)
                .filter(|n| n.2 < 45.0 * ui).min_by(|a, b| a.2.total_cmp(&b.2));
            if let Some((id, p, _)) = near {
                *sh.aimed.lock().unwrap() = Some((id, p, Instant::now()));
            }
        }
        let on_popup = |m: &Popup| mouse.is_some_and(|(x, y)| (m.rect.0..m.rect.0 + m.rect.2).contains(&x) && (m.rect.1..m.rect.1 + m.rect.3).contains(&y));
        let _ = events;
        if win.clicked()
            && let Some(m) = self.popup.take()
        {
            if on_popup(&m) {
                sh.marking.lock().unwrap().push((m.map, m.key, m.on));
            }
            changed = true;
            front(sh.game.load(Ordering::Relaxed));
        }
        // a click on the game (not on the menu) closes it; so does time
        if left && !self.left && self.popup.as_ref().is_some_and(|m| !on_popup(m))
            || self.popup.as_ref().is_some_and(|m| m.since.elapsed() > Duration::from_secs(8) || m.map != world.region.id && !beside.iter().any(|b| b.0.region.id == m.map))
        {
            self.popup = None;
            changed = true;
        }
        (self.right, self.left) = (right, left);
        let through = !self.popup.as_ref().is_some_and(on_popup);
        if self.through != Some(through) {
            win.click_through(through);
            self.through = Some(through);
        }
        // The pane seen is put where the view now has its drawing's pins, every turn. When other pins are wanted (the
        // game leaves us more or fewer, the route, the settings or the zoom changed, or so much new ground has come
        // into the picture) a new drawing is asked of the pane not seen, which makes and paints it on a thread of its
        // own (keyed.rs) while this goes on, and the two change places once it is painted.
        // (which lists of pins the game leaves us: this world's and those of the worlds beside it)
        let _ = changed;
        let lists = f.also.iter().fold(Arc::as_ptr(&f.free) as usize, |all, a| all.wrapping_mul(31).wrapping_add(Arc::as_ptr(&a.2) as usize)).wrapping_mul(31).wrapping_add(Arc::as_ptr(&f.menus) as usize);
        let now: Key = (view.by, beside.iter().fold(look.route, |a, b| a.wrapping_mul(31).wrapping_add(b.2.route)), look.marks, s.clone(), client, self.popup.as_ref().map(|m| m.since), lists);
        let reach = (look.pin * 0.6) as f32;
        // How far a drawing made for the view `from` lies from the game's picture's corner now: so that the ground in
        // the picture's middle is the same in both. (At the same zoom that is all of it; at another, until the
        // drawing at this zoom is there, the middle is right and the edges are off by how much the zoom changed.)
        let middle = (f64::from(client.2) / 2.0, f64::from(client.3) / 2.0);
        let from_to = |from: crate::fullmap::View, to: crate::fullmap::View| {
            let there = from.to_screen(to.to_art(middle));
            ((middle.0 - there.0).round() as i32, (middle.1 - there.1).round() as i32)
        };
        let gone = |from| from_to(from, going);
        // The card's window shows a drawing at any zoom: at its own, whole pixels off (each pin as sharp as drawn);
        // at another, as much larger or smaller as the map is now, all of it where it belongs.
        let free = win.free();
        // (such a drawing goes on past the picture's edges: its own corner lies so far outside the picture's)
        let past = if free { (PAST_THE_EDGE * ui).round() as i32 } else { 0 };
        let wide = |v: crate::fullmap::View| crate::fullmap::View { by: v.by, at: (v.at.0 - f64::from(past) * v.by, v.at.1 - f64::from(past) * v.by) };
        let lies = |from: crate::fullmap::View| {
            let by = from.by / going.by;
            if !free || (by - 1.0).abs() < 1e-6 {
                let m = gone(from);
                return crate::card::Lies { by: 1.0, at: (f64::from(m.0 - past), f64::from(m.1 - past)) };
            }
            crate::card::Lies { by, at: going.to_screen(wide(from).at) }
        };
        // The map stands (for the drawing: neither dragged, nor going, nor its zoom changing), and since when.
        let moving = self.track.dragging() || self.track.going() || !self.track.zoom_stands(at);
        self.rested = if moving { None } else { self.rested.or(Some(at)) };
        // the drawing asked for is painted: put where it belongs now, and seen from the turn after; not while the
        // map moves (it comes to be seen at a cost to the whole screen, see below), unless there is none yet
        let none_yet = self.parked;
        if let Some(job) = self.job.take_if(|j| (!moving || none_yet || free) && win.turn(client, lies(j.view))) {
            let moved = gone(job.view);
            (self.put, self.drawn_at, self.moved, self.told, self.places) = ((client.0, client.1), Some(job.view), moved, moved, job.places);
            (self.parked, self.drawn, self.redrawn) = (false, Some(job.key), 1);
            Over::tell(sh, if self.unseen { vec![] } else { self.places.iter().map(|p| (p.0 + moved.0 as f32, p.1 + moved.1 as f32)).collect() }, reach);
        }
        // the pane seen goes with the map
        if !self.parked
            && let Some(was) = self.drawn_at
        {
            let moved = gone(was);
            if free {
                win.move_to(client, lies(was));
            }
            if moved != self.moved {
                win.move_to(client, lies(was));
                self.moved = moved;
                // told to the watch every few pixels: the pins are in its next picture where they are now
                if !self.unseen && (moved.0 - self.told.0).abs().max((moved.1 - self.told.1).abs()) >= 4 {
                    Over::tell(sh, self.places.iter().map(|p| (p.0 + moved.0 as f32, p.1 + moved.1 as f32)).collect(), reach);
                    self.told = moved;
                }
            }
        }
        // In the window with a see-through colour: a new drawing only while the map stands, or when there is none, or when the one there has gone half out of
        // the picture: a window as large as the screen that comes to show a new picture costs the whole screen a
        // frame or four (keyed.rs), which is not seen on a map that stands and is a jolt of the game's own picture on
        // one that moves. So while the map is dragged or goes the pane seen is only moved, and the pins of the new
        // ground come when the hand lets go; and while the zoom changes the pane, which is of another zoom, is taken
        // off, and the pins come back at the zoom the map stops at.
        // (Off from the moment the wheel turns: the map zooms at its next frame. And on at a zoom within six parts in
        // a thousand of the drawing's, 13 px at a 4K picture's corner: a glance tells the zoom the map stops at that
        // nearly, and the look that then tells it exactly has the drawing made anew where it is, on a map that
        // stands, without the pins going off again.)
        let zoom_of = self.drawn.as_ref().filter(|_| !self.parked).map(|d| d.0);
        self.seen_now = zoom_of.is_some_and(|of| free || (of / view.by - 1.0).abs() < 0.006) && if free { self.track.zoom_known(at) } else { self.track.zoom_stands(at) };
        if zoom_of.is_some() {
            win.show(self.seen_now);
        }
        // (from where the drawing was made to where the map is going)
        let to_go = self.drawn_at.map_or(self.moved, |was| from_to(was, view));
        let gone_far = f64::from(to_go.0.abs()) > 0.5 * f64::from(client.2) || f64::from(to_go.1.abs()) > 0.5 * f64::from(client.3);
        let wanted = self.shot.is_some() || self.parked || self.drawn.as_ref() != Some(&now) || to_go.0.abs().max(to_go.1.abs()) > (match (moving, free) { (false, _) => 8.0, (true, true) => 24.0, _ => 40.0 } * ui) as i32;
        // (one at once when the map comes to stand, for the ground that came into the picture; another only when it
        // has stood a third of a second: between two strokes a quarter of a second apart the second drawing came to
        // be seen as the next stroke began)
        let first_of_rest = self.rested.is_some_and(|r| self.asked_at.is_none_or(|a| a < r));
        let long_rest = self.rested.is_some_and(|r| at.duration_since(r) >= Duration::from_millis(350)) && self.asked_at.is_none_or(|a| at.duration_since(a) >= Duration::from_millis(350));
        // For another zoom at once, while the map is still on its way there (the wheel says where it is going,
        // tracker.rs): the drawing is ready when it arrives, and is seen when it stands. One still being made for a
        // zoom the map is no longer going to gives way to the one for where it is.
        let hand_off = !self.track.dragging() && !self.track.going();
        let zoom_new = hand_off && self.drawn.as_ref().is_some_and(|d| (d.0 / now.0 - 1.0).abs() > 1e-9);
        // (not while the stick zooms it, which is another zoom at every frame: the one being made is finished)
        let overtaken = zoom_new && !self.track.turning() && self.job.as_ref().is_some_and(|j| (j.key.0 / now.0 - 1.0).abs() > 1e-9);
        // The card's window: whenever other pins are wanted, moving or not (none of this costs the screen anything).
        let may = free || self.shot.is_some() || self.parked || first_of_rest || long_rest || gone_far && self.track.zoom_stands(at) || zoom_new;
        if self.job.is_some() && !overtaken || !wanted || !may {
            return;
        }
        // (no pin was in the picture at this view, give or take a few pixels: none is asked for again until it moves)
        if self.parked && self.empty.is_some_and(|e| (e.by / view.by - 1.0).abs() < 1e-9 && (e.at.0 - view.at.0).hypot(e.at.1 - view.at.1) / view.by < 8.0 * ui) {
            return;
        }
        // (for the trace: why this drawing is asked for, a bit for each reason)
        if let Some(d) = self.drawn.as_ref().filter(|_| !self.parked) {
            self.why |= u32::from((d.0 / now.0 - 1.0).abs() > 1e-9) | u32::from(d.1 != now.1 || d.2 != now.2) << 1 | u32::from(d.3 != now.3) << 2 | u32::from(d.4 != now.4) << 3
                | u32::from(d.5 != now.5) << 4 | u32::from(d.6 != now.6) << 5 | u32::from(self.moved.0.abs().max(self.moved.1.abs()) > (8.0 * ui) as i32) << 6;
        } else {
            self.why |= 1 << 7;
        }
        self.why |= u32::from(first_of_rest) << 8 | u32::from(long_rest) << 9 | u32::from(gone_far) << 10 | u32::from(zoom_new) << 11 | u32::from(overtaken) << 12;
        self.asked_at = Some(at);
        if client.2 <= 0 || client.3 <= 0 {
            self.park(sh);
            return;
        }
        let drawn = over_pins(world, &look, hidden, &f.free, &f.menus, view, f.size, f64::from(past));
        let drawn_beside: Vec<Vec<(usize, f64, f64)>> = beside.iter().map(|b| over_pins(b.0, &b.2, b.4, b.3, &f.menus, b.1, f.size, f64::from(past))).collect();
        if drawn.is_empty() && drawn_beside.iter().all(Vec::is_empty) && self.popup.is_none() {
            self.rest(sh, view);
            return;
        }
        self.empty = None;
        // (a pin's picture and its marks lie within three fifths of its size each way)
        let mut places: Vec<(f32, f32)> = drawn.iter().chain(drawn_beside.iter().flatten()).map(|&(_, x, y)| (x as f32, y as f32)).collect();
        if self.marked {
            places.push((client.2 as f32 / 2.0, client.3 as f32 / 2.0));
        }
        let keep = |d: &[(usize, f64, f64)]| d.iter().map(|d| d.0).collect::<HashSet<usize>>();
        let drawing = Drawing {
            worlds: std::iter::once((world.clone(), wide(view), look.clone(), keep(&drawn), done.clone(), marks.clone()))
                .chain(beside.iter().zip(&drawn_beside).map(|(b, d)| (b.0.clone(), wide(b.1), b.2.clone(), keep(d), b.5.clone(), b.6.clone()))).collect(),
            popup: self.popup.clone().map(|m| Popup { rect: (m.rect.0 + past, m.rect.1 + past, m.rect.2, m.rect.3), ..m }),
            size: (client.2 + 2 * past, client.3 + 2 * past),
            ui: ui as f32,
            mark: self.marked,
        };
        if let Some(file) = self.shot.take() {
            // every pin these settings show whose place is in the picture, drawn or why not
            let told: String = std::iter::once((world, view, &look, &*f.free, hidden, &drawn)).chain(beside.iter().zip(&drawn_beside).map(|(b, d)| (b.0, b.1, &b.2, &**b.3, b.4, d))).flat_map(|(w, v, look, free, hidden, drawn)| {
                let is: HashSet<usize> = drawn.iter().map(|d| d.0).collect();
                w.pins.iter().enumerate().filter_map(move |(i, p)| {
                    let (x, y) = v.to_screen((f64::from(p.x), f64::from(p.y)));
                    let inside = x >= 0.0 && y >= 0.0 && x < f64::from(client.2) && y < f64::from(client.3);
                    let shows = look.settings.layer(&p.layer) || look.settings.kinds().contains(&w.kinds[p.kind].id);
                    let why = if is.contains(&i) { "drawn" } else if hidden.contains(&i) { "left out by the route" } else if !free.contains(&i) { "the game shows it" } else { "under the interface" };
                    (inside && shows).then(|| format!("{why}\t{}\t{}\t{x:.0}\t{y:.0}\n", w.region.id, w.kinds[p.kind].name))
                }).collect::<Vec<_>>()
            }).collect();
            drawing.made(&mut |data, w, h, _| shot(&file, (data, w, h), (client.0 - past, client.1 - past), &told));
        }
        if let Some(file) = &mut self.drawn_list {
            use std::io::Write;
            let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis());
            let ids: Vec<String> = drawn.iter().map(|d| format!("{}:{:.0}:{:.0}", d.0, d.1, d.2)).collect();
            let _ = writeln!(file, "{ms},{:.4},{}", view.by, ids.join(" "));
        }
        win.draw(Box::new(drawing), client);
        self.job = Some(Job { view, key: now, places });
    }
}

/// The pane is put where the mouse had the map this long ago. A pane moved now is on the screen at its next frame;
/// the game's map takes a frame of the game's to take the mouse's place, another to draw it, and then the screen's:
/// put by the mouse at once, the pane was ahead of the map on the screen by 8 to 15 ms in 14 strokes as a hand makes
/// them, 12 in the middle, which is 21 px in the middle of such a stroke and 30 at one copy in ten (a green mark in
/// the pane's middle left in copies of the screen, beside the map's own way in them, 22 Dec 2026). What is left is
/// the game's frames against the screen's, some 4 ms either way from one frame to the next.
///
/// Counted from the frame the screen shows now (`screen_clock`): this thread begins its turn 0 to 2 ms after it, and
/// counted from the turn itself the pins went in uneven steps on a map that went evenly: 2.0 px of shake from frame
/// to frame usually and 7.6 at one frame in ten, against 1.4 and 4.5 so (every frame of the screen read while the map
/// was dragged by a program, shake.rs, 23 Dec 2026).
const PANE_AHEAD: Duration = Duration::from_millis(13);

/// The map's frames, each begun as the screen shows one of its own: every one, or every second, third... so that there
/// are about as many a second as asked for. (Begun by the clock instead, 60 a second on a screen that draws 120, some
/// frames of the map were on the screen for one of the screen's, some for two or three: `frames_go_with_the_screen`.)
struct Pace {
    /// When the last frame began, and how long the screen takes over one of its own (seconds, as last measured).
    last: Instant,
    screen: f64,
    flushed: Option<Instant>,
}

impl Pace {
    fn new() -> Pace {
        Pace { last: Instant::now(), screen: 1.0 / 60.0, flushed: None }
    }

    /// Waits for the frame of the screen the next of the map's is to begin with.
    fn wait(&mut self, fps: u32) {
        let each = 1.0 / f64::from(fps.max(1));
        // (never more than a few: a screen that says nothing holds nothing up)
        for _ in 0..16 {
            let asked = Instant::now();
            if !screen_drawn() || asked.elapsed() < Duration::from_micros(200) && self.flushed.is_some_and(|f| asked.duration_since(f) < Duration::from_millis(1)) {
                // (Windows does not draw its windows together now: by the clock)
                std::thread::sleep(Duration::from_secs_f64(each).saturating_sub(self.last.elapsed()));
                (self.last, self.flushed) = (Instant::now(), None);
                return;
            }
            let now = Instant::now();
            // (two in a row, nothing between them: a frame of the screen's)
            if let Some(took) = self.flushed.map(|f| now.duration_since(f).as_secs_f64()).filter(|t| (0.002..0.035).contains(t)) {
                self.screen += (took.min(self.screen * 1.5) - self.screen) * 0.1;
            }
            self.flushed = Some(now);
            if self.enough(now.duration_since(self.last).as_secs_f64(), each) {
                break;
            }
        }
        self.last = Instant::now();
    }

    /// So long since the last frame, this one of the screen's is nearer to when the next is wanted than the one after.
    fn enough(&self, since: f64, each: f64) -> bool {
        since + self.screen / 2.0 >= each
    }
}

/// Waits until the screen has drawn its next frame (Windows' own drawing of all its windows together). Whether it
/// did: not where Windows does not draw its windows together.
fn screen_drawn() -> bool {
    #[cfg(windows)]
    unsafe {
        return windows_sys::Win32::Graphics::Dwm::DwmFlush() >= 0;
    }
    #[cfg(not(windows))]
    false
}

#[cfg(not(windows))]
fn screen_clock() -> Option<(Instant, Duration)> {
    None
}

/// When the screen shows its next frame, and how long each takes, by the screen's own clock (Windows' own drawing of
/// all its windows together). None where that can't be told.
#[cfg(windows)]
fn screen_clock() -> Option<(Instant, Duration)> {
    use windows_sys::Win32::Graphics::Dwm::{DWM_TIMING_INFO, DwmGetCompositionTimingInfo};
    use windows_sys::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
    unsafe {
        let mut info: DWM_TIMING_INFO = std::mem::zeroed();
        info.cbSize = size_of::<DWM_TIMING_INFO>() as u32;
        let (mut now, mut a_second) = (0i64, 0i64);
        if DwmGetCompositionTimingInfo(std::ptr::null_mut(), &mut info) < 0 || QueryPerformanceFrequency(&mut a_second) == 0 || QueryPerformanceCounter(&mut now) == 0 || a_second <= 0 {
            return None;
        }
        let at = Instant::now();
        let (shown, each) = (info.qpcVBlank as i64, info.qpcRefreshPeriod as i64);
        let time = |ticks: i64| Duration::from_secs_f64(ticks as f64 / a_second as f64);
        // (a frame's time that no screen has, or a clock far from now: not to be gone by)
        if !(a_second / 500..=a_second / 20).contains(&each) || (now - shown).abs() > a_second / 4 {
            return None;
        }
        Some((if now >= shown { at.checked_sub(time(now - shown))? } else { at + time(shown - now) }, time(each)))
    }
}

/// A mouse button held down now (Windows' virtual key: 1 left, 2 right).
fn button(key: i32) -> bool {
    #[cfg(windows)]
    unsafe {
        return windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState(key) < 0;
    }
    #[cfg(not(windows))]
    {
        let _ = key;
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What is over the full map is told to the watch as it changes, what was there kept until it is too old to be in
    /// a picture; nothing there is told once.
    /// Golden inside the café's outline only, and only while the party is on.
    #[test]
    fn the_cafe_is_golden_during_the_tea_party() {
        let region = &crate::world::REGIONS[2];
        let (x0, kx, y0, ky) = region.lies;
        let on_art = |x: f64, z: f64| (x0 + x * kx, y0 - z * ky);
        let art = Mat { w: 5120, h: 3413, c: 3, data: vec![100; 5120 * 3413 * 3] };
        let mut world = World::of(region, vec![], vec![]);
        world.art = Arc::new(art);
        let centre = on_art(14.0, 400.0);
        let look = Look { scene: 501, side: 400, scale: 1.0, pin: 16.0, settings: Settings::default(), route: 0, marks: 0, party: true };
        let px = |s: &Sheet, x: f64, z: f64| { let p = on_art(x, z); let c = s.side as f64 / 2.0; let i = ((p.1 - centre.1 + c) as usize * s.side + (p.0 - centre.0 + c) as usize) * 4; [s.data[i], s.data[i + 1], s.data[i + 2]] };
        let s = Sheet::make(&world, look.clone(), centre, &HashSet::new(), &HashSet::new(), &[]);
        for (x, z) in [(14.0, 400.0), (28.0, 378.0), (-5.0, 394.0)] {
            assert!(px(&s, x, z)[0] > 140 && px(&s, x, z)[2] < 100, "{x} {z}: {:?}", px(&s, x, z));
        }
        for (x, z) in [(-9.0, 410.0), (40.0, 390.0), (0.0, 375.0)] {
            assert_eq!(px(&s, x, z), [100; 3], "{x} {z}");
        }
        let s = Sheet::make(&world, Look { party: false, ..look }, centre, &HashSet::new(), &HashSet::new(), &[]);
        assert_eq!(px(&s, 14.0, 400.0), [100; 3]);
    }

    #[test]
    fn the_pins_over_the_full_map_are_told_as_they_were_and_are() {
        let sh = Shared::default();
        Over::tell(&sh, vec![], 0.0);
        assert!(sh.over.lock().unwrap().is_empty(), "nothing over it yet");
        Over::tell(&sh, vec![(10.0, 20.0)], 25.0);
        Over::tell(&sh, vec![(12.0, 20.0)], 25.0);
        Over::tell(&sh, vec![], 0.0);
        Over::tell(&sh, vec![], 0.0);
        assert_eq!(sh.over.lock().unwrap().iter().map(|t| t.1.len()).collect::<Vec<_>>(), [1, 1, 0], "as they were, as they are, then gone (once)");
        // made old: only the last is still so
        let long_ago = Instant::now() - crate::fullmap::LINGER * 2;
        sh.over.lock().unwrap().iter_mut().for_each(|t| t.0 = long_ago);
        Over::tell(&sh, vec![(1.0, 1.0)], 25.0);
        assert_eq!(sh.over.lock().unwrap().iter().map(|t| t.1.len()).collect::<Vec<_>>(), [0, 1]);
    }

    /// The pins' place is looked at with each of the screen's frames for as long as the map is dragged, over ground without
    /// a pin of ours too; a map that stands there is left alone.
    #[test]
    fn a_map_dragged_over_ground_without_pins_is_followed_at_every_frame() {
        let view = crate::fullmap::View { by: 0.36, at: (1000.0, 1000.0) };
        let (sh, mut over) = (Shared::default(), Over::default());
        assert!(!over.shown(), "no map");
        over.rest(&sh, view);
        assert!(!over.shown(), "none of ours in it, and it stands");
        over.track.mouse(Instant::now(), Some((1900, 1000)), true, false);
        assert!(over.shown(), "dragged: the next pins may come in at any frame");
        over.track = Default::default();
        over.empty = None;
        over.job = Some(Job { view, key: (0.36, 0, 0, Settings::default(), (0, 0, 1920, 1080), None, 0), places: vec![] });
        assert!(over.shown(), "its first drawing is on its way");
        over.park(&sh);
        assert!(!over.shown(), "the map closed");
    }

    /// By hand, with the game's full map open on the screen (`OW_DATA`, `OW_WORLD`; `OW_SECONDS`, 8 if not given): the
    /// watch and the pins over the map run as the plug-in runs them, against the game's own picture. The pins are on
    /// the owner's screen meanwhile (in copies of it too unless `OW_HIDE` is set, so that one can be taken to look at
    /// them); `OW_STIR`: the map is said to stir twice a second, so that glances are taken though it stands. Says
    /// once a second what the watch and the pins have, and at the end what was counted. Presses and moves nothing.
    #[test]
    #[ignore]
    fn over_the_live_map() {
        use alogs_sanctum::capture::GameWindow;
        crate::true_pixels();
        let var = |k: &str| std::env::var(k).ok();
        let data = std::path::PathBuf::from(var("OW_DATA").unwrap());
        let region = crate::world::REGIONS.iter().find(|r| r.id == var("OW_WORLD").unwrap()).unwrap();
        let mut s: Settings = std::fs::read_to_string(data.join("settings.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        (s.show, s.full_map) = (true, true);
        let world = Arc::new(crate::world::load(&data, region, &|_| {}).unwrap());
        let sh = Shared::default();
        sh.full_map.store(true, Ordering::Relaxed);
        let (mut game, mut watch, mut over, way) = (GameWindow::default(), crate::fullmap::Maps::default(), Over::default(), Shown::default());
        let (hide, stir) = (var("OW_HIDE").is_some(), var("OW_STIR").is_some());
        let secs = var("OW_SECONDS").and_then(|v| v.parse().ok()).unwrap_or(8u64);
        let t0 = Instant::now();
        let (mut said, mut stirred, mut frames, mut worst) = (Instant::now(), Instant::now(), 0u32, Duration::ZERO);
        // how often the pins went off or came on, how often they were put somewhere else, and the furthest they were
        // from where they first were (px)
        let (mut was_shown, mut flips, mut first, mut last_at, mut moves, mut furthest) = (false, 0u32, None::<crate::fullmap::View>, None::<crate::fullmap::View>, 0u32, 0.0f64);
        while t0.elapsed() < Duration::from_secs(secs) {
            let began = Instant::now();
            game.refresh("Aniimo");
            sh.game.store(game.handle, Ordering::Relaxed);
            watch.step(&sh.full, &sh.over, (&sh.near, &sh.stir), sh.dragging.load(Ordering::Relaxed), &data, &world, &game, true, true, None, None);
            if stir && stirred.elapsed() > Duration::from_millis(500) {
                sh.stir.store(true, Ordering::Relaxed);
                stirred = Instant::now();
            }
            let turn = Instant::now();
            over.step(&sh, &s, &way, Some(game.client), hide, &[]);
            worst = worst.max(turn.elapsed());
            layered::pump();
            frames += 1;
            if over.shown() != was_shown {
                (was_shown, flips) = (over.shown(), flips + 1);
                println!("  {:.2} s: the pins {}", t0.elapsed().as_secs_f64(), if was_shown { "came on" } else { "went off" });
            }
            if let Some(v) = over.track.at(Instant::now()).filter(|_| over.shown()) {
                let from = *first.get_or_insert(v);
                if last_at.is_some_and(|l| (l.by / v.by - 1.0).abs() > 1e-9 || (l.at.0 - v.at.0).hypot(l.at.1 - v.at.1) / v.by > 0.25) {
                    moves += 1;
                }
                furthest = furthest.max(if (from.by / v.by - 1.0).abs() > 1e-9 { f64::INFINITY } else { (from.at.0 - v.at.0).hypot(from.at.1 - v.at.1) / v.by });
                last_at = Some(v);
            }
            if said.elapsed() > Duration::from_secs(1) {
                said = Instant::now();
                let full = sh.full.lock().unwrap().clone();
                println!("{:.1} s: the watch has {}; the pins are {} at {}; {} pins drawn; the slowest turn of the pins so far {:.1} ms", t0.elapsed().as_secs_f64(),
                    full.as_ref().map_or("no view".to_string(), |f| format!("x{:.3} at ({:.1}, {:.1}), {} pins left to us", 1.0 / f.view.by, f.view.at.0, f.view.at.1, f.free.len() + f.also.iter().map(|a| a.2.len()).sum::<usize>())),
                    if over.shown() { "shown" } else { "not shown" }, over.track.at(Instant::now()).map_or("no view".to_string(), |v| format!("x{:.3} ({:.1}, {:.1})", 1.0 / v.by, v.at.0, v.at.1)),
                    over.places.len(), worst.as_secs_f64() * 1000.0);
            }
            std::thread::sleep(Duration::from_millis(16).saturating_sub(began.elapsed()));
        }
        println!("the pins came on or went off {flips} times, were put somewhere else {moves} times, and were at most {furthest:.2} px from where they first were");
        println!("{frames} turns in {secs} s; {} glances taken in; counted: {}; spent: {:?}", over.glances, crate::cost::take_counted(),
            crate::cost::take().iter().map(|(what, (cycles, times))| format!("{what}: {times} times, {:.1} million cycles each", *cycles as f64 / (*times).max(1) as f64 / 1e6)).collect::<Vec<_>>());
        over.park(&sh);
    }

    /// A camera that turns evenly, read 30 times a second (each reading a little early or late), is shown turning
    /// evenly at every frame; and it is where the camera is a moment after that stops, without going past it.
    #[test]
    fn an_even_turn_is_shown_evenly() {
        let world = Arc::new(World::of(&crate::world::REGIONS[0], vec![], vec![]));
        for fps in [60.0, 120.0, 144.0] {
            let (t0, mut g, mut before, mut steps) = (Instant::now(), Glide::default(), None::<f64>, vec![]);
            // (as it was: a share of what is left, each frame)
            let (mut old, mut olds) = (350.0f64, vec![]);
            // 90 degrees a second for two seconds from 350, through north
            let real = |t: f64| 350.0 + 90.0 * t.min(2.0);
            for f in 0..(fps * 3.0) as usize {
                let t = f as f64 / fps;
                let read = ((t * 30.0).floor() / 30.0 - 0.002 * ((t * 30.0).floor() % 3.0)).max(0.0);
                let seen = Seen { world: Some(world.clone()), place: Some((100.0, 100.0)), camera: Some(real(read).rem_euclid(360.0)), ..Default::default() };
                g.step(&seen, t0 + Duration::from_secs_f64(t), 1.0 / fps);
                let now = g.camera.unwrap();
                let went = way(real(read), old) * (1.0 - (-1.0 / fps / 0.03f64).exp());
                old += went;
                if (0.5..2.0).contains(&t) {
                    olds.push(went);
                }
                if let Some(b) = before.replace(now)
                    && (0.5..2.0).contains(&t)
                {
                    steps.push(way(now, b));
                }
                if t > 2.0 {
                    assert!(way(now, real(9.0)) < 0.6, "{fps}: past where the camera stopped, by {}", way(now, real(9.0)));
                }
            }
            let (least, most) = (steps.iter().copied().fold(f64::MAX, f64::min), steps.iter().copied().fold(0.0, f64::max));
            println!("{fps} frames a second: {least:.2} to {most:.2} degrees a frame (as it was {:.2} to {:.2}), {:.2} the camera's own", olds.iter().copied().fold(f64::MAX, f64::min), olds.iter().copied().fold(0.0, f64::max), 90.0 / fps);
            assert!(most / least < 1.35, "{fps}: {least} to {most} degrees a frame");
            assert!(way(g.camera.unwrap(), real(9.0)).abs() < 0.3);
        }
    }

    /// The map's frames fall on the screen's: every second one on a screen that draws 120 a second when 60 are asked
    /// for, each one on one that draws 60, and as near as whole ones come on the others.
    #[test]
    fn frames_go_with_the_screen() {
        for (screen, fps, every) in [(120.0, 60, 2), (60.0, 60, 1), (144.0, 60, 2), (165.0, 60, 3), (240.0, 60, 4), (75.0, 60, 1), (120.0, 30, 4), (59.94, 30, 2)] {
            let pace = Pace { last: Instant::now(), screen: 1.0 / screen, flushed: None };
            // (a frame of the screen told of half a thousandth early or late)
            for off in [-0.0005, 0.0, 0.0005] {
                let n = (1..20).find(|n| pace.enough(f64::from(*n) / screen + off, 1.0 / f64::from(fps))).unwrap();
                assert_eq!(n, every, "{screen} a second, {fps} asked for");
            }
        }
    }

    /// By hand (a screen is needed; 16 s, nothing is shown): how long before the next frame by the screen's own clock each turn of the drawing
    /// begins, at the usual priority and above it.
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn how_late_turns_begin() {
        use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority};
        for priority in [0, 2, 0, 2] {
            unsafe { SetThreadPriority(GetCurrentThread(), priority) };
            let (t, mut late, mut clock) = (Instant::now(), vec![], vec![]);
            let mut last: Option<Instant> = None;
            while t.elapsed() < Duration::from_secs(4) {
                screen_drawn();
                let now = Instant::now();
                let Some((shown, each)) = screen_clock() else { println!("no clock"); return };
                late.push((shown.saturating_duration_since(now).as_secs_f64() - now.saturating_duration_since(shown).as_secs_f64()) * 1000.0);
                if let Some(l) = last { clock.push(shown.saturating_duration_since(l).as_secs_f64() / each.as_secs_f64()); }
                last = Some(shown);
                let w = Instant::now();
                while w.elapsed() < Duration::from_micros(300) {}
            }
            late.sort_by(f64::total_cmp);
            let at = |p: f64| late[((late.len() - 1) as f64 * p) as usize];
            println!("LATE priority {priority}: {} turns, begun {:.2} ms before the next frame (1 in 100 before {:.2}, 5% {:.2}, 95% {:.2}, 99% {:.2}, most {:.2}); frames apart: {} not one", late.len(), at(0.5), at(0.01), at(0.05), at(0.95), at(0.99), at(1.0),
                clock.iter().filter(|c| (**c - 1.0).abs() > 0.05).count());
        }
    }

    /// By hand (a screen is needed; 13 s, nothing is shown): how many of the screen's frames each frame of the map stays
    /// on it, begun by the clock as it was and by the screen as it is, 60 a second asked for.
    #[test]
    #[ignore]
    fn how_evenly_frames_come() {
        crate::true_pixels();
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let shown = { let stop = stop.clone(); std::thread::spawn(move || { let mut v = vec![]; while !stop.load(Ordering::Relaxed) { screen_drawn(); v.push(Instant::now()); } v }) };
        let work = |n: usize| { let t = Instant::now(); while t.elapsed() < Duration::from_micros(2000 + (n as u64 * 37 % 5) * 250) {} };
        let (mut clock, mut screen) = (vec![], vec![]);
        // (begun at sixteen moments of the screen's frame, half a second each: the clock's own does not stay at one)
        let (each, mut n) = (Duration::from_secs_f64(1.0 / 60.0), 0);
        for late in 0..16 {
            screen_drawn();
            std::thread::sleep(Duration::from_micros(520 * late));
            let (t, mut next, mut put) = (Instant::now(), Instant::now(), vec![]);
            while t.elapsed() < Duration::from_millis(500) {
                (work(n), put.push(Instant::now()), n += 1);
                next = (next + each).max(Instant::now());
                std::thread::sleep(next.saturating_duration_since(Instant::now()).min(each));
            }
            clock.push(put);
        }
        let (t, mut pace) = (Instant::now(), Pace::new());
        while t.elapsed() < Duration::from_secs(4) {
            (work(n), screen.push(Instant::now()), n += 1);
            pace.wait(60);
        }
        stop.store(true, Ordering::Relaxed);
        let frames = shown.join().unwrap();
        for (name, runs) in [("by the clock", clock), ("by the screen", vec![screen])] {
            let mut many = std::collections::BTreeMap::<usize, usize>::new();
            let mut worst = 0;
            for put in &runs {
                let at: Vec<usize> = put.iter().skip(4).map(|p| frames.partition_point(|f| f < p)).collect();
                at.windows(2).for_each(|w| *many.entry(w[1] - w[0]).or_default() += 1);
                worst = worst.max(100 * at.windows(2).filter(|w| w[1] - w[0] != 2).count() / (at.len() - 1).max(1));
            }
            let (all, usual) = (many.values().sum::<usize>(), many.values().max().unwrap());
            println!("{name}: {all} frames; on the screen for so many of its own: {many:?}; {:.1}% not as the rest, {worst}% in the worst run", 100.0 * (1.0 - *usual as f64 / all as f64));
        }
    }

    /// By hand (a screen is needed; 8 s for each window, the pins are on it meanwhile): the pins over a made-up full map
    /// that is moved, let stand and zoomed, in the graphics card's window and in the one with a see-through colour.
    /// `OW_DATA`, a data folder with Whisperwake's map. Says how long the screen waited for its next frame, and how
    /// much new ground had come into the picture without its pins.
    #[test]
    #[ignore]
    fn over_a_made_up_map() {
        use crate::fullmap::View;
        crate::true_pixels();
        let data = std::path::PathBuf::from(std::env::var("OW_DATA").unwrap());
        let world = Arc::new(crate::world::load(&data, &crate::world::REGIONS[1], &|_| {}).unwrap());
        let client = (0, 0, 3840, 2160);
        let s = Settings { show: true, full_map: true, ..Default::default() };
        let free: Arc<HashSet<usize>> = Arc::new((0..world.pins.len()).collect());
        for plain in [true, false] {
            let (sh, mut over, way) = (Shared::default(), Over { plain, ..Default::default() }, Shown::default());
            let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let frames = { let stop = stop.clone(); std::thread::spawn(move || { let mut v = vec![]; while !stop.load(Ordering::Relaxed) { let t = Instant::now(); screen_drawn(); v.push((t, t.elapsed().as_secs_f64() * 1e3)); } v }) };
            let (t0, mut slowest, mut drawn, mut gap, mut off, mut turns) = (Instant::now(), 0.0f64, 0, 0, 0, 0);
            let mut told = None::<Instant>;
            // (0 to 1 s it stands, to 4 s it moves at 1200 px a second, stands to 5 s, then a new zoom every 0.6 s)
            loop {
                let t = t0.elapsed().as_secs_f64();
                if t > 8.0 {
                    break;
                }
                let zoom = if t < 5.0 { 1.272 } else { [1.386, 1.51, 1.272, 1.17, 1.272, 1.272][((t - 5.0) / 0.6) as usize] };
                let at = (1500.0 + (t.clamp(1.0, 4.0) - 1.0) * 1200.0 / 1.272 * 0.6, 1200.0 + (t.clamp(1.0, 4.0) - 1.0) * 300.0);
                if told.is_none_or(|t| t.elapsed() > Duration::from_millis(40)) {
                    let now = Instant::now();
                    told = Some(now);
                    *sh.full.lock().unwrap() = Some(crate::fullmap::Shown { world: world.clone(), view: View { by: 1.0 / zoom, at }, size: (3840, 2160), taken: now, alive: now, free: free.clone(), also: vec![], menus: Arc::new((0, vec![])), arts: Arc::new(vec![]), blind: false });
                }
                let turn = Instant::now();
                over.step(&sh, &s, &way, Some(client), false, &[]);
                if t > 0.5 {
                    slowest = slowest.max(turn.elapsed().as_secs_f64() * 1e3);
                    turns += 1;
                    off += usize::from(!over.seen_now);
                    if (1.0..5.0).contains(&t) {
                        gap = gap.max(over.moved.0.abs().max(over.moved.1.abs()));
                    }
                }
                drawn += usize::from(std::mem::take(&mut over.redrawn) > 0);
                layered::pump();
                screen_drawn();
            }
            stop.store(true, Ordering::Relaxed);
            let v = frames.join().unwrap();
            let within = |from: f64, to: f64| { let mut v: Vec<f64> = v.iter().filter(|f| (from..to).contains(&f.0.saturating_duration_since(t0).as_secs_f64())).map(|f| f.1).collect(); v.sort_by(f64::total_cmp); format!("{:.1} in the middle, {:.1} at the longest, {} over 16", v[v.len() / 2], v[v.len() - 1], v.iter().filter(|w| **w > 16.0).count()) };
            println!("{}: {drawn} drawings, {} pins in the last; the screen's next frame after (ms): moving {}; let stand {}; zooming {}. The most ground without pins {gap} px; pins off in {off} of {turns} turns; the slowest turn {slowest:.1} ms",
                if plain { "one see-through colour" } else { "the graphics card" }, over.places.len(), within(1.0, 4.0), within(4.0, 5.0), within(5.0, 8.0));
            assert!(plain || over.win.as_ref().is_some_and(|w| w.free() && !w.gone()));
            over.park(&sh);
        }
    }

    #[test]
    fn the_spring_arrives_without_overshooting_at_any_frame_rate() {
        for fps in [30.0, 60.0, 144.0] {
            let (mut x, mut v) = (0.0, 0.0);
            for _ in 0..(fps as usize) {
                let before = x;
                (x, v) = spring(x, v, 100.0, 1.0 / fps);
                assert!(x <= 100.0001 && x >= before - 1e-9, "{fps}: {x}");
            }
            assert!(x > 99.9, "{fps}: {x}");
        }
        assert_eq!(way(10.0, 350.0), 20.0);
        assert_eq!(way(350.0, 10.0), -20.0);
    }

    /// Where a map with these settings goes on such a picture: its corner and its side.
    fn lies(s: &Settings, client: (i32, i32, i32, i32)) -> (i32, i32, i32) {
        let side = side_of(s, client);
        let (x, y) = place_of(s, client, side, side);
        (x, y, side as i32)
    }

    /// The map starts where the owner has it on their 4K screen, at the same place in the game's interface on every
    /// screen: on a wider and a taller one too it is as far from the lower left corner, where the interface hangs.
    #[test]
    fn the_map_keeps_its_place_on_every_screen() {
        let s = Settings::default();
        for (w, h, place) in [
            (1280, 720, (27, 312, 267)), (1920, 1080, (41, 468, 400)), (2560, 1440, (55, 624, 533)), (3840, 2160, (82, 936, 800)),
            (1920, 1200, (41, 588, 400)), (1280, 1024, (27, 616, 267)), (1024, 768, (22, 442, 213)),
            (3440, 1440, (55, 624, 533)), (2560, 1080, (41, 468, 400)), (5120, 1440, (55, 624, 533)),
        ] {
            assert_eq!(lies(&s, (0, 0, w, h)), place, "{w}x{h}");
            assert_eq!(lies(&s, (-7, 31, w, h)), (place.0 - 7, place.1 + 31, place.2), "{w}x{h}, not at the screen's corner");
            // the interface's own unit, 2700 to a 16:9 picture's height: 102.6 from the left, 1530.4 above the foot, 1000 a side
            let k = (f64::from(w) / 4800.0).min(f64::from(h) / 2700.0);
            let off = [f64::from(place.0) - 102.6 * k, f64::from(h - place.1) - 1530.4 * k, f64::from(place.2) - 1000.0 * k];
            assert!(off.iter().all(|o| o.abs() <= 1.0), "{w}x{h}: {off:?} px off");
            // the words under it have their room: it isn't pushed up for them
            let words = strip(&Shown { stops: vec![(0.0, 0.0)], room: true, ..Shown::default() }, ui_scale(w as usize, h as usize));
            assert!(words > 0 && place_of(&s, (0, 0, w, h), place.2 as usize, place.2 as usize + words) == (place.0, place.1), "{w}x{h}");
            // at 16:9 it is where the same numbers put it as the player's, and so is one of another size (set on the page)
            if w * 9 == h * 16 {
                for size in [120.0, 400.0, 640.0] {
                    let (starts, put) = (Settings { size, ..s.clone() }, Settings { size, x: Some(START.0), y: Some(START.1), ..s.clone() });
                    assert_eq!(lies(&starts, (0, 0, w, h)), lies(&put, (0, 0, w, h)), "{w}x{h}, {size}");
                }
            }
        }
        // the player's own place is in percent of the whole picture on every screen: at a wide one's middle and right edge
        let put = |x: f64| lies(&Settings { size: 320.0, x: Some(x), y: Some(100.0), ..s.clone() }, (0, 0, 3440, 1440));
        assert_eq!([put(0.0), put(50.0), put(100.0)], [(0, 1013, 427), (1507, 1013, 427), (3013, 1013, 427)]);
    }

    /// Dragged or resized from where it starts, the map goes on from where it stands, and the file has that place after. A
    /// click on it, and a turn of the wheel when it gets no bigger or smaller, leave it where it starts.
    #[test]
    fn a_map_moved_from_where_it_starts_goes_on_from_there() {
        let data = std::env::temp_dir().join(format!("overworld-moved-{}", std::process::id()));
        std::fs::create_dir_all(&data).unwrap();
        let start = crate::settings::File::open(&data).now;
        assert_eq!(start, Settings::default());
        for (w, h) in [(1280, 720), (1920, 1080), (3840, 2160), (1920, 1200), (1024, 768), (3440, 1440), (5120, 1440)] {
            let client = (100, 50, w, h);
            let (x, y, side) = lies(&start, client);
            let kept = |s: &Settings| {
                crate::settings::keep_hand(&data, s).unwrap();
                let (now, then) = (lies(s, client), lies(&crate::settings::File::open(&data).now, client));
                // (the file has tenths of a percent)
                assert!((now.0 - then.0).abs() <= 1 + w / 2000 && (now.1 - then.1).abs() <= 1 + h / 2000 && now.2 == then.2, "{w}x{h}: {now:?}, from the file {then:?}");
            };
            let mut s = start.clone();
            assert!(!drag(&mut s, client, (x, y)) && s == start, "{w}x{h}: a click");
            for (dx, dy) in [(1, 0), (0, -1), (37, -113), (200, 50)] {
                let mut s = start.clone();
                assert!(drag(&mut s, client, (x + dx, y + dy)) && s.x.is_some() && s.y.is_some());
                assert_eq!(lies(&s, client), (x + dx, y + dy, side), "{w}x{h}");
                kept(&s);
                // back again with the button still held: from now on it is there because the player put it there
                assert!(!drag(&mut s, client, (x + dx, y + dy)) && drag(&mut s, client, (x, y)));
                assert_eq!((lies(&s, client), s.x.is_some()), ((x, y, side), true), "{w}x{h}");
            }
            // about its middle, turn after turn before the next frame (half pixels of the corner and of the side); a fifth
            // turn up would bring it against the picture's edge
            let middle = |s: &Settings| { let (x, y, side) = lies(s, client); (2 * x + side, 2 * y + side) };
            for up in [true, false] {
                let mut s = start.clone();
                for turns in 1..=4 {
                    resize(&mut s, client, up);
                    assert_eq!(s.size, 400.0 + f64::from(turns) * if up { 20.0 } else { -20.0 });
                    let (is, was) = (middle(&s), middle(&start));
                    assert!(s.x.is_some() && s.y.is_some() && (is.0 - was.0).abs() <= 2 && (is.1 - was.1).abs() <= 2, "{w}x{h}, {turns} turns: {is:?}, not {was:?}");
                }
                kept(&s);
            }
            for (size, up) in [(640.0, true), (120.0, false)] {
                let mut s = Settings { size, ..start.clone() };
                resize(&mut s, client, up);
                assert_eq!(s, Settings { size, ..start.clone() }, "{w}x{h}");
            }
        }
        // on a small screen the smallest sizes are as large (80 px): the wheel still gets past them
        let mut s = Settings { size: 120.0, ..start };
        (0..3).for_each(|_| resize(&mut s, (0, 0, 1024, 768), true));
        assert_eq!((s.size, side_of(&s, (0, 0, 1024, 768))), (180.0, 96));
        let _ = std::fs::remove_dir_all(&data);
    }

    fn sheet(turn: bool) -> Sheet {
        // a sheet whose red is its x and green its y
        let side = 200;
        let settings = Settings { turn, ..Settings::default() };
        let data = (0..side * side).flat_map(|i| [(i % side) as u8, (i / side) as u8, 0, 255]).collect();
        Sheet { look: Look { scene: 1, side: 100, scale: 2.0, pin: 10.0, settings, route: 0, marks: 0, party: false }, centre: (500.0, 500.0), side, data }
    }

    /// The art around a place as it was made up to 0.5.6, place by place: what `art_into` must equal.
    fn art_place_by_place(art: &Mat, centre: P2, scale: f64, side: usize, out: &mut [u8]) {
        let n = if scale < 0.75 { (1.0 / scale).ceil().min(4.0) as usize } else { 1 };
        for (y, row) in out.chunks_exact_mut(side * 4).enumerate() {
            for (x, p) in row.chunks_exact_mut(4).enumerate() {
                let mut sum = [0u32; 3];
                for j in 0..n {
                    for i in 0..n {
                        let f = |v: usize, k: usize| v as f64 + (k as f64 + 0.5) / n as f64 - side as f64 / 2.0;
                        let c = sample(art, centre.0 + f(x, i) / scale - 0.5, centre.1 + f(y, j) / scale - 0.5);
                        for (s, v) in sum.iter_mut().zip(c) {
                            *s += v;
                        }
                    }
                }
                let d = (n * n) as u32 * 256;
                p.copy_from_slice(&[(sum[2] / d) as u8, (sum[1] / d) as u8, (sum[0] / d) as u8, 255]);
            }
        }
    }

    /// Between four pixels of the art, x 256.
    fn sample(m: &Mat, x: f64, y: f64) -> [u32; 3] {
        const GROUND: [u32; 3] = [super::GROUND * 256; 3];
        let (x0, y0) = (x.floor(), y.floor());
        if x0 < 0.0 || y0 < 0.0 || x0 as usize + 1 >= m.w || y0 as usize + 1 >= m.h {
            return GROUND;
        }
        let (fx, fy) = (((x - x0) * 16.0) as u32, ((y - y0) * 16.0) as u32);
        let at = (y0 as usize * m.w + x0 as usize) * 3;
        let below = at + m.w * 3;
        std::array::from_fn(|c| {
            let v = |i: usize| u32::from(m.data[i + c]);
            (v(at) * (16 - fx) + v(at + 3) * fx) * (16 - fy) + (v(below) * (16 - fx) + v(below + 3) * fx) * fy
        })
    }

    #[test]
    fn the_art_mixed_row_by_row_is_the_art_mixed_place_by_place() {
        // art with no pattern to it, so a place taken from the wrong pixel shows
        let (w, h) = (97, 61);
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let data = (0..w * h * 3).map(|_| { seed ^= seed << 13; seed ^= seed >> 7; seed ^= seed << 17; (seed >> 24) as u8 }).collect();
        let art = Mat { w, h, c: 3, data };
        // every way of shrinking (1 to 4 places a side), kept as it is and enlarged; in the art, over each edge, and off it
        for scale in [0.2, 0.26, 0.3, 0.4, 0.53, 0.67, 0.74, 0.75, 1.0, 1.33, 2.7, 5.3] {
            for centre in [(48.3, 30.9), (0.0, 0.0), (96.6, 60.2), (-40.0, 20.0), (50.0, 400.0), (13.37, 58.01)] {
                for side in [1, 2, 37, 120] {
                    let (mut a, mut b) = (vec![0u8; side * side * 4], vec![7u8; side * side * 4]);
                    art_place_by_place(&art, centre, scale, side, &mut a);
                    art_into(&art, centre, scale, side, &mut b);
                    assert!(a == b, "scale {scale} around {centre:?}, {side} px");
                }
            }
        }
    }

    #[test]
    fn a_frame_is_the_sheet_around_the_player() {
        let mut out = vec![0; 100 * 100 * 4];
        let mask = shape(100, true);
        let mid = |out: &[u8], x: usize, y: usize| (out[(y * 100 + x) * 4], out[(y * 100 + x) * 4 + 1], out[(y * 100 + x) * 4 + 3]);
        let (north, turning) = (sheet(false), sheet(true));
        frame(&north, &north.look, &mask, (500.0, 500.0), 0.0, &mut out);
        assert_eq!(mid(&out, 50, 50), (100, 100, 255));
        assert_eq!(mid(&out, 0, 0).2, 0, "outside the circle");
        // five map pixels east are ten on the screen
        frame(&north, &north.look, &mask, (505.0, 500.0), 0.0, &mut out);
        assert_eq!(mid(&out, 50, 50), (110, 100, 255));
        // looking east: east is up, so what is above the player has the larger x
        frame(&turning, &turning.look, &mask, (500.0, 500.0), 90.0, &mut out);
        let (x, y, _) = mid(&out, 50, 20);
        assert!((129..=131).contains(&x) && (99..=101).contains(&y), "{x} {y}");
    }

    #[test]
    fn a_turn_of_the_wheel_shows_at_once_from_the_sheet_there_is() {
        // the sheet was made at 2 screen pixels a map pixel, 100 across; its red is its x and its green its y
        let made = sheet(false);
        let px = |out: &[u8], side: usize, x: usize, y: usize| (i32::from(out[(y * side + x) * 4]), i32::from(out[(y * side + x) * 4 + 1]), out[(y * side + x) * 4 + 3]);
        let near = |got: (i32, i32, u8), want: (i32, i32)| (got.0 - want.0).abs() <= 1 && (got.1 - want.1).abs() <= 1 && got.2 == 255;
        let show = |scale: f64, side: usize, at: P2| {
            let look = Look { scale, side, ..made.look.clone() };
            let mut out = vec![0; side * side * 4];
            frame(&made, &look, &shape(side, false), at, 0.0, &mut out);
            out
        };
        // closer (4 a map pixel): the player still in the middle, and 20 screen pixels east now 5 map pixels, 10 of the sheet
        let out = show(4.0, 100, (500.0, 500.0));
        assert!(near(px(&out, 100, 50, 50), (100, 100)) && near(px(&out, 100, 70, 50), (110, 100)) && near(px(&out, 100, 50, 30), (100, 90)), "{:?} {:?}", px(&out, 100, 50, 50), px(&out, 100, 70, 50));
        // further (1 a map pixel): 20 screen pixels east are 20 map pixels, 40 of the sheet
        let out = show(1.0, 100, (500.0, 500.0));
        assert!(near(px(&out, 100, 50, 50), (100, 100)) && near(px(&out, 100, 70, 50), (140, 100)), "{:?}", px(&out, 100, 70, 50));
        // further than the sheet reaches (60 map pixels east of the player; it has 50): the ground, not the sheet's edge
        let out = show(0.5, 100, (500.0, 500.0));
        assert!(near(px(&out, 100, 60, 50), (141, 101)), "{:?}", px(&out, 100, 60, 50));
        assert_eq!(px(&out, 100, 80, 50), (20, 20, 255));
        // bigger (150 across) at the same zoom: the middle the same, and what the sheet has around it
        let out = show(2.0, 150, (500.0, 500.0));
        assert!(near(px(&out, 150, 75, 75), (100, 100)) && near(px(&out, 150, 95, 75), (120, 100)) && near(px(&out, 150, 5, 75), (30, 100)), "{:?}", px(&out, 150, 5, 75));
        // the player walked on meanwhile: the place under them is the one shown
        let out = show(4.0, 100, (510.0, 495.0));
        assert!(near(px(&out, 100, 50, 50), (120, 90)), "{:?}", px(&out, 100, 50, 50));
        // and the frame of the look it was made for is the one the fast way gives, to the last bit
        let (mut fast, mut slow) = (vec![0; 100 * 100 * 4], vec![0; 100 * 100 * 4]);
        let mask = shape(100, false);
        straight(&made, &mask, 37.3, 61.8, &mut fast);
        frame(&made, &made.look, &mask, (500.0 + (37.3 + 50.0 - 100.0) / 2.0, 500.0 + (61.8 + 50.0 - 100.0) / 2.0), 0.0, &mut slow);
        assert!(fast == slow);
    }

    /// A world with a Lumin Amber at (40, 40) and (100, 40), a Journal page at the first one's very place and one 5 map
    /// pixels west of the second; the Ambers' icon red, the pages' purple.
    fn pages() -> World {
        use crate::world::{Kind, Pin};
        let pin = |x: f32, layer: &str, icon: usize, key: &str| Pin { x, y: 40.0, layer: layer.into(), icon, kind: icon, key: key.into(), respawn: Some(crate::world::NEVER), check: None, height: None, badge: None, rematch: 0, when: vec![] };
        let kind = |layer: &str, name: &str| Kind { id: format!("{layer}|{name}"), name: name.into(), layer: layer.into() };
        let pins = vec![pin(40.0, "ambers", 0, "a@1"), pin(100.0, "ambers", 0, "a@2"), pin(40.0, "misc", 1, "journal@1@3000_1"), pin(95.0, "misc", 1, "journal@2@3000_2")];
        let mut world = World::of(&crate::world::REGIONS[0], pins, vec![kind("ambers", "Lumin Amber"), kind("misc", "Journal: Curio")]);
        world.icons = [(255, 0, 0), (150, 80, 200)].into_iter().map(|(r, g, b)| {
            let mut p = Pixmap::new(16, 16)?;
            p.fill(Color::from_rgba8(r, g, b, 255));
            Some(p)
        }).collect();
        world
    }

    #[test]
    fn a_journal_page_never_covers_what_the_games_map_pins() {
        let world = pages();
        assert_eq!(world.beside, vec![(2, vec![0])], "only the page at a pin's very place is its mark");
        let draw = |settings: Settings, done: &[usize]| {
            let look = Look { scene: 3000, side: 140, scale: 1.0, pin: 16.0, settings, route: 0, marks: 0, party: false };
            let mut to = Pixmap::new(140, 80).unwrap();
            pins(&mut to.as_mut(), &world, &look, &HashSet::new(), &done.iter().copied().collect(), &[], |x, y| (x, y));
            to
        };
        let at = |p: &Pixmap, x: u32, y: u32| { let c = p.pixel(x, y).unwrap(); (c.red(), c.green(), c.blue(), c.alpha()) };
        let (amber, page) = ((255, 0, 0, 255), (150, 80, 200, 255));
        let shown = draw(Settings::default(), &[]);
        // the Amber with a page at its place: the Amber itself, whole but for the page's mark on its upper left
        assert_eq!((at(&shown, 40, 40), at(&shown, 46, 46), at(&shown, 46, 34), at(&shown, 34, 46)), (amber, amber, amber, amber));
        assert_eq!(at(&shown, 35, 35), page);
        // the Amber with a page 5 pixels west: over the page, which shows beside it
        assert_eq!((at(&shown, 100, 40), at(&shown, 93, 40), at(&shown, 89, 40)), (amber, amber, page));
        // found and kept on the map: the mark pale
        assert!(at(&draw(Settings::default(), &[2]), 35, 35) != page);
        // the Lumin layer off: the page at the Amber's place is a pin of its own again, where it is
        let alone = draw(Settings { lumin: false, ..Settings::default() }, &[]);
        assert_eq!((at(&alone, 40, 40), at(&alone, 46, 46), at(&alone, 105, 40).3), (page, page, 0));
        // a right-click finds each where it is drawn: the mark at the mark, the Amber on the rest of it
        let look = Look { scene: 3000, side: 140, scale: 1.0, pin: 16.0, settings: Settings::default(), route: 0, marks: 0, party: false };
        let under = |x: f64, y: f64| pin_under(&world, &look, &Shown::default(), (70.0, 70.0), 0.0, (x, y));
        assert_eq!((under(35.0, 35.0), under(41.0, 41.0), under(46.0, 44.0), under(100.0, 40.0), under(90.0, 40.0), under(70.0, 70.0)), (Some(2), Some(0), Some(0), Some(1), Some(3), None));
    }

    #[test]
    fn a_standing_player_moves_nothing() {
        let seen = Seen::default();
        let mut g = Glide { at: Some((1.0, 1.0)), ..Glide::default() };
        assert!(g.step(&seen, Instant::now(), 0.016), "gone: one last change");
        assert!(!g.step(&seen, Instant::now(), 0.016));
    }

    /// By hand: the map as it looks, and what a frame costs on a 4K screen (`OW_DATA`, `OW_OUT`: a folder).
    #[test]
    #[ignore]
    fn drawn() {
        let data = std::path::PathBuf::from(std::env::var("OW_DATA").unwrap());
        let out = std::path::PathBuf::from(std::env::var("OW_OUT").unwrap());
        let client = (0, 0, 3840, 2160);
        for (i, at, settings) in [
            (1, (2181.0, 1094.0), Settings::default()),
            (1, (946.0, 1705.0), Settings { turn: true, zoom: 1.6, ..Settings::default() }),
            (0, (2800.0, 1500.0), Settings { shape: "square".into(), collecting: true, collect: vec!["items|Chest".into()], zoom: 0.8, size: 400.0, ..Settings::default() }),
            (2, (2161.0, 2591.0), Settings::default()),
            (2, (2440.0, 2645.0), Settings { shape: "square".into(), zoom: 1.14, turn: true, ..Settings::default() }),
        ] {
            crate::party::set(settings.zoom == 1.14);
            let world = crate::world::load(&data, &crate::world::REGIONS[i], &|_| {}).unwrap();
            let mut route = Shown::default();
            if i == 0 {
                let kinds = vec!["items|Chest".to_string()];
                let mut r = crate::route::Route::new(crate::route::Done::open(out.join("none.json")));
                route = r.step(&world, Some(at), &kinds, &Default::default());
                let l = crate::ground::folder(world.region.ground).map(crate::ground::Level::new);
                if let (Some(mut l), Some(&to)) = (l, route.stops.get(2)) {
                    route.stops.drain(..2);
                    let way = l.way(crate::ground::cell_of(world.region, at), crate::ground::cell_of(world.region, to));
                    route.path = way.unwrap_or_default().into_iter().skip(1).map(|c| crate::ground::place_of(world.region, c)).collect();
                }
            } else if i == 1 {
                route = Shown { stops: vec![(at.0 + 300.0, at.1 - 160.0), (at.0 + 360.0, at.1 - 100.0)], name: "Lumin Amber".into(), hint: "\u{E009} + \u{E00A} to mark Coral Branch as collected".into(), ..Shown::default() };
            } else if i == 2 {
                route = Shown { at: Some(((at.0 + 2.0, at.1), "Pathfinder Challenge".into())), hint: "] to mark as completed".into(), ..Shown::default() };
            }
            let p = picture(&world, &settings, client, at, Some(60.0), Some(35.0), &route).unwrap();
            p.save_png(out.join(format!("map-{i}-{}.png", settings.turn))).unwrap();
            let look = Look::new(&settings, &world, client, route.version, 0);
            let t = Instant::now();
            let sheet = Sheet::make(&world, look.clone(), at, &route.hidden, &route.done, &route.marks);
            let made = t.elapsed();
            let mask = shape(look.side, settings.shape != "square");
            let mut buf = vec![0; look.side * (look.side + strip(&route, 2.0)) * 4];
            let t = Instant::now();
            for n in 0..100 {
                compose(&world, &sheet, &look, &mask, (at.0 + f64::from(n) * 0.3, at.1), Some(60.0), Some(35.0), client, &route, &mut buf);
            }
            println!("{} {} px: a frame {:.2} ms, a sheet {} ms, {} pins", world.region.name, look.side, t.elapsed().as_secs_f64() * 10.0, made.as_millis(), world.pins.len());
        }
    }

    /// By hand: the map as a new install shows it on a 1440p screen around places of a world's art, and closer
    /// (`OW_DATA`; `OW_REGION`: 0, Breezy Plains, to 2, Astra; `OW_AT`: "x,y;x,y"; `OW_OUT`: a folder).
    #[test]
    #[ignore]
    fn around() {
        let data = std::path::PathBuf::from(std::env::var("OW_DATA").unwrap());
        let out = std::path::PathBuf::from(std::env::var("OW_OUT").unwrap());
        let region = std::env::var("OW_REGION").ok().and_then(|n| n.parse().ok()).unwrap_or(0usize);
        let world = crate::world::load(&data, &crate::world::REGIONS[region], &|_| {}).unwrap();
        println!("pages at another pin's place: {:?}", world.beside.iter().map(|(p, there)| (world.pins[*p].key.clone(), there.iter().map(|j| world.kinds[world.pins[*j].kind].name.clone()).collect::<Vec<_>>())).collect::<Vec<_>>());
        for (n, at) in std::env::var("OW_AT").unwrap().split(';').enumerate() {
            let (x, y) = at.split_once(',').unwrap();
            let at = (x.parse().unwrap(), y.parse().unwrap());
            for (name, zoom) in [("far", 0.5), ("close", 1.6)] {
                let p = picture(&world, &Settings { zoom, ..Settings::default() }, (0, 0, 2560, 1440), at, Some(0.0), None, &Shown::default()).unwrap();
                p.save_png(out.join(format!("around-{n}-{name}.png"))).unwrap();
            }
        }
    }

    /// By hand: what a turn of the wheel costs before the map shows it, at each step from far to close, on a 1440p
    /// screen (`OW_DATA`; `OW_AT`: "x,y" on Breezy Plains' art, its middle if not given).
    #[test]
    #[ignore]
    fn zoom_cost() {
        let data = std::path::PathBuf::from(std::env::var("OW_DATA").unwrap());
        let world = crate::world::load(&data, &crate::world::REGIONS[0], &|_| {}).unwrap();
        let at = std::env::var("OW_AT").ok().and_then(|v| v.split_once(',').map(|(x, y)| (x.parse().unwrap(), y.parse().unwrap()))).unwrap_or((world.art.w as f64 / 2.0, world.art.h as f64 / 2.0));
        let client = (0, 0, 2560, 1440);
        let route = Shown::default();
        for (name, settings) in [("as installed", Settings::default()), ("every layer", Settings { items: true, aniimo: true, ..Settings::default() }), ("turning", Settings { turn: true, ..Settings::default() })] {
            let mut zoom = 0.3;
            let mut line = String::new();
            while zoom <= 4.0 {
                let s = Settings { zoom, ..settings.clone() };
                let look = Look::new(&s, &world, client, 0, 0);
                let t = Instant::now();
                let sheet = Sheet::make(&world, look, at, &route.hidden, &route.done, &route.marks);
                line += &format!(" {zoom:.2}:{:.0}ms/{}px", t.elapsed().as_secs_f64() * 1000.0, sheet.side);
                zoom *= 1.15;
            }
            println!("{name}:{line}");
        }
    }

    /// By hand: what a drawing of the pins over the full map costs at 4K, at four zooms on the middle of Whisperwake
    /// Isles with Breezy Plains beside it, every pin left to us (`OW_DATA`; its settings.json when it reads).
    #[test]
    #[ignore]
    fn full_map_drawing_cost() {
        use crate::fullmap::View;
        let data = std::path::PathBuf::from(std::env::var("OW_DATA").unwrap());
        let s: Settings = std::fs::read_to_string(data.join("settings.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        let ours = Arc::new(crate::world::load(&data, &crate::world::REGIONS[1], &|_| {}).unwrap());
        let beside = Arc::new(crate::world::load(&data, &crate::world::REGIONS[0], &|_| {}).unwrap());
        let lies = ours.region.beside(beside.region).unwrap();
        let client = (0, 0, 3840, 2160);
        let size = (3840usize, 2160usize);
        let (none, no_marks, no_menus) = (Arc::new(HashSet::new()), Arc::new(vec![]), (0usize, vec![]));
        for zoom in [0.888, 1.272, 1.913, 3.2] {
            let by = 1.0 / zoom;
            let view = View { by, at: (ours.art.w as f64 / 2.0 - by * 1920.0, ours.art.h as f64 / 2.0 - by * 1080.0) };
            let t = Instant::now();
            let worlds: Vec<_> = [(&ours, view), (&beside, View { by, at: (view.at.0 + lies.0, view.at.1 + lies.1) })].into_iter().map(|(w, v)| {
                let mut look = Look::new(&s, w, client, 0, 0);
                look.pin *= FULL_MAP_PINS;
                let all: HashSet<usize> = (0..w.pins.len()).collect();
                let keep: HashSet<usize> = over_pins(w, &look, &none, &all, &no_menus, v, size, 0.0).into_iter().map(|d| d.0).collect();
                (w.clone(), v, look, keep, none.clone(), no_marks.clone())
            }).collect();
            let chosen = t.elapsed();
            let pins_drawn: usize = worlds.iter().map(|w| w.3.len()).sum();
            let drawing = Drawing { worlds, popup: None, size: (3840, 2160), ui: 2.0, mark: false };
            let lit = |b: &[u8]| b.chunks_exact(4).filter(|p| p[..3] != [255, 0, 255]).count();
            // as before: each pin's picture made smaller as it is drawn, every pixel of the drawing looked at
            let t = Instant::now();
            let (slow, _) = drawing.canvas(false);
            let slow = crate::keyed::ready(&slow, 3840);
            let before = t.elapsed();
            // as now, and all of that drawing looked at: nothing of a pin may lie outside its box
            let (canvas, boxes) = drawing.canvas(true);
            let whole = crate::keyed::ready(&canvas, 3840);
            let boxed = crate::keyed::ready_in(&canvas, 3840, 2160, &boxes);
            let outside = lit(&whole) - lit(&boxed.data_for_test());
            // OW_OUT: a part of each, side by side on gray, to look at (never to commit: the game's own pictures)
            if let Ok(out) = std::env::var("OW_OUT") {
                let (pw, ph, x0, y0) = (700usize, 500usize, 1500usize, 800usize);
                let mut img = image::RgbImage::new((pw * 2 + 10) as u32, ph as u32);
                for (n, from) in [&slow, &whole].into_iter().enumerate() {
                    for y in 0..ph {
                        for x in 0..pw {
                            let i = ((y0 + y) * 3840 + x0 + x) * 4;
                            let p = if from[i..i + 3] == [255, 0, 255] { [90, 100, 110] } else { [from[i + 2], from[i + 1], from[i]] };
                            img.put_pixel((n * (pw + 10) + x) as u32, y as u32, image::Rgb(p));
                        }
                    }
                }
                img.save(std::path::Path::new(&out).join(format!("drawing-x{zoom}.png"))).unwrap();
            }
            let unlike = whole.chunks_exact(4).zip(slow.chunks_exact(4)).filter(|(a, b)| (a[..3] == [255, 0, 255]) != (b[..3] == [255, 0, 255])).count();
            let mut times = vec![];
            for _ in 0..4 {
                let again = Drawing { worlds: drawing.worlds.iter().map(|w| (w.0.clone(), w.1, w.2.clone(), w.3.clone(), w.4.clone(), w.5.clone())).collect(), popup: None, size: (3840, 2160), ui: 2.0, mark: false };
                let t = Instant::now();
                let bits = again.bits();
                times.push(t.elapsed().as_secs_f64() * 1e3);
                // (as a window gives back what it showed when it is given the next)
                crate::keyed::spare_for_test(bits);
            }
            println!("x{zoom}: {pins_drawn} pins; chosen {:.1} ms; drawing {:.1} ms at first, then {:.1}, {:.1}, {:.1} (as before {:.1}); {} pixels of pins (as before {}), {unlike} lit in only one of the two, {outside} outside the boxes",
                chosen.as_secs_f64() * 1e3, times[0], times[1], times[2], times[3], before.as_secs_f64() * 1e3, lit(&whole), lit(&slow));
        }
    }

    #[test]
    fn distances_are_said_as_people_say_them() {
        assert_eq!([2.0, 47.4, 143.0, 1240.0].map(distance), ["here", "47 m", "145 m", "1.2 km"]);
    }
}

/// That window to the front (the game, after the map's menu).
fn front(hwnd: usize) {
    #[cfg(windows)]
    unsafe {
        if hwnd != 0 {
            windows_sys::Win32::UI::WindowsAndMessaging::SetForegroundWindow(hwnd as windows_sys::Win32::Foundation::HWND);
        }
    }
}

/// The pin menu, drawn on the map itself: a window of a plug-in can't keep a menu of Windows open while the game is
/// in front. One line: what a click on it does.
#[derive(Clone)]
struct Popup {
    map: &'static str,
    key: String,
    /// Marked done by it, or not done.
    on: bool,
    words: String,
    /// Where on the map (pixels from its corner): left, top, width, height.
    rect: (i32, i32, i32, i32),
    since: Instant,
}

impl Popup {
    /// Beside the spot right-clicked (`at`, from the map's corner), inside a map `side` across.
    fn new(map: &'static str, key: String, on: bool, words: String, at: (i32, i32), side: usize, ui: f64) -> Popup {
        Popup::within(map, key, on, words, at, (side, side), ui)
    }

    /// The same inside an area `room` wide and high.
    fn within(map: &'static str, key: String, on: bool, words: String, at: (i32, i32), room: (usize, usize), ui: f64) -> Popup {
        let size = 14.0 * ui;
        let (wide, _) = text::measure(&words, size);
        let (w, h) = ((wide + 20.0 * ui).min(room.0 as f64 - 8.0) as i32, (28.0 * ui) as i32);
        let (rw, rh) = (room.0 as i32, room.1 as i32);
        let x = (at.0 + (10.0 * ui) as i32).min(rw - w - 4).max(4);
        let y = (at.1 - h / 2).clamp(4, (rh - h - 4).max(4));
        Popup { map, key, on, words, rect: (x, y, w, h), since: Instant::now() }
    }

    fn draw(&self, to: &mut PixmapMut, ui: f32) {
        let (x, y, w, h) = (self.rect.0 as f32, self.rect.1 as f32, self.rect.2 as f32, self.rect.3 as f32);
        let Some(rect) = tiny_skia::Rect::from_xywh(x, y, w, h) else { return };
        let r = 6.0 * ui;
        let mut b = PathBuilder::new();
        b.move_to(x + r, y);
        b.line_to(x + w - r, y);
        b.quad_to(x + w, y, x + w, y + r);
        b.line_to(x + w, y + h - r);
        b.quad_to(x + w, y + h, x + w - r, y + h);
        b.line_to(x + r, y + h);
        b.quad_to(x, y + h, x, y + h - r);
        b.line_to(x, y + r);
        b.quad_to(x, y, x + r, y);
        b.close();
        let Some(path) = b.finish() else { return };
        to.fill_path(&path, &paint(Color::from_rgba8(24, 22, 30, 240)), FillRule::Winding, Transform::identity(), None);
        to.stroke_path(&path, &paint(Color::from_rgba8(255, 206, 64, 255)), &Stroke { width: 1.5 * ui, ..Stroke::default() }, Transform::identity(), None);
        let mut size = 14.0 * f64::from(ui);
        let (wide, _) = text::measure(&self.words, size);
        if wide > f64::from(w) - 12.0 {
            size *= (f64::from(w) - 12.0) / wide;
        }
        let Some((words, _, high)) = text::label_path(&self.words, size, false) else { return };
        let t = Transform::from_translate(rect.x() + w / 2.0, y + (h - high as f32) / 2.0);
        to.fill_path(&words, &paint(Color::from_rgba8(255, 244, 214, 255)), FillRule::Winding, t, None);
    }
}

#[cfg(test)]
mod cost_by_hand {
    use super::*;
    use alogs_capture::shared::SharedCapture;
    use alogs_sanctum::capture::GameWindow;

    /// By hand, with the game open: what the map's window costs the game, by how it is shown, for `OW_SECONDS` (12).
    /// `OW_CASE`: `none`; `60` (a 640 x 680 window at the map's usual place, a new picture 60 times a second, kept out
    /// of screen copies as the map is); `60seen` (the same, not kept out); `60kept` (through surface.rs's kept bitmap);
    /// `30`; `still` (shown once). The game's frames
    /// a second are read off Steam's counter (top right) once a second.
    #[test]
    #[ignore]
    fn window_cost() {
        crate::true_pixels();
        let case = std::env::var("OW_CASE").unwrap_or_else(|_| "60".into());
        let secs: u64 = std::env::var("OW_SECONDS").ok().and_then(|s| s.parse().ok()).unwrap_or(12);
        let mut game = GameWindow::default();
        game.refresh("Aniimo");
        let (gx, gy, _, gh) = game.client;
        let ocr = alogs_sanctum::ocr::OcrService::new(Some("en-US"));
        let mut counter = SharedCapture::new(2);
        let win = Layered::new().unwrap();
        win.click_through(true);
        win.hide_from_capture(case != "60seen");
        let (w, h) = (640usize, 680usize);
        let mut out = vec![0u8; w * h * 4];
        let every = match case.as_str() { "60" | "60seen" | "60kept" => Some(Duration::from_secs_f64(1.0 / 60.0)), "30" => Some(Duration::from_secs_f64(1.0 / 30.0)), _ => None };
        let mut kept = crate::surface::Surface::new();
        let t0 = Instant::now();
        let (mut frames, mut fps, mut said, mut spent) = (0u32, vec![], Instant::now(), Duration::ZERO);
        while t0.elapsed() < Duration::from_secs(secs) {
            let t = Instant::now();
            layered::pump();
            if case != "none" && (every.is_some() || frames == 0) {
                // a picture that differs each time, as the map does while the player moves
                let k = frames as usize;
                for (i, p) in out.chunks_exact_mut(4).enumerate() {
                    let v = ((i % w + i / w + k * 3) & 0xFF) as u8;
                    p.copy_from_slice(&[v, 255 - v, 90, 255]);
                }
                let shown = Instant::now();
                if case == "60kept" {
                    kept.show(win.hwnd, &out, (w as i32, h as i32), (gx + 96, gy + gh * 55 / 100), 255);
                } else {
                    win.show_premultiplied(&out, w as i32, h as i32, gx + 96, gy + gh * 55 / 100);
                }
                frames += 1;
                spent += shown.elapsed();
            }
            if said.elapsed() >= Duration::from_secs(1) {
                said = Instant::now();
                if let Some(im) = counter.read_area(game.handle, (0.82, 0.0, 0.94, 0.03), 0) {
                    let m = Mat { w: im.width, h: im.height, c: 3, data: im.data.chunks_exact(3).flat_map(|p| [p[2], p[1], p[0]]).collect() };
                    let text = ocr.read(&m);
                    if let Some(v) = text.split("FPS").nth(1).and_then(|r| r.split_whitespace().next()).filter(|n| (2..=3).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_digit())).and_then(|n| n.parse::<f64>().ok()) {
                        fps.push(v);
                    }
                }
            }
            std::thread::sleep(every.unwrap_or(Duration::from_millis(16)).saturating_sub(t.elapsed()));
        }
        win.park();
        fps.drain(..fps.len().min(2));
        fps.sort_by(f64::total_cmp);
        let mean = if fps.is_empty() { 0.0 } else { fps.iter().sum::<f64>() / fps.len() as f64 };
        println!("{case}: {frames} pictures shown ({:.2} ms each); the game {:.0} frames a second usually (mean {mean:.1}, lowest {:.0}, {} readings)",
            spent.as_secs_f64() * 1000.0 / f64::from(frames.max(1)), fps.get(fps.len() / 2).copied().unwrap_or(0.0), fps.first().copied().unwrap_or(0.0), fps.len());
    }
}

#[cfg(test)]
mod feed_tests {
    /// Pickup Feed is seen for as long as it holds its event, and no longer. (Under a name of this test's own: the real
    /// one may be running on this PC.)
    #[cfg(windows)]
    #[test]
    fn pickup_feed_is_seen_while_it_runs() {
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::Threading::CreateEventW;
        let name = format!("{}.test{}", super::FEED, std::process::id());
        assert!(!super::feed_runs(&name));
        let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
        let held = unsafe { CreateEventW(std::ptr::null(), 1, 0, wide.as_ptr()) };
        assert!(super::feed_runs(&name) && super::feed_runs(&name));
        unsafe { CloseHandle(held) };
        assert!(!super::feed_runs(&name));
    }

    /// A window that Windows did not give is asked for again, later each time.
    #[test]
    fn a_window_refused_is_asked_for_again() {
        assert_eq!([1, 2, 3, 6, 40].map(|n| super::Face::pause(n).as_secs()), [10, 20, 40, 320, 320]);
    }

    /// One the graphics card let go of is asked for again later, not in the same turn.
    #[test]
    fn a_window_lost_is_asked_for_again_later() {
        let mut face = super::Face { asked: true, seen: true, under: Some((41, 468, 400, 400)), ..Default::default() };
        face.lost();
        let no = face.no;
        assert!(no.is_some_and(|n| n.1 == 1) && !face.ready(true) && face.no == no, "asked for in the same turn");
        assert!(!face.asked && !face.seen && face.under.is_none(), "the map's own window gets the next picture");
    }

    /// Faint under the window that copies leave out, else as the player set it.
    #[test]
    fn the_maps_own_window_is_faint_under_the_other() {
        assert_eq!([(true, 1.0), (true, 0.2), (false, 1.0), (false, 0.2)].map(|(face, o)| super::strength(face, o)), [1, 1, 255, 51]);
    }
}

#[cfg(test)]
mod popup_tests {
    use super::*;

    /// The menu stays inside the map, right-clicked near its edge too; by hand (`OW_OUT`) a picture of it.
    #[test]
    fn the_menu_stays_on_the_map() {
        let m = Popup::new("w", "k".into(), true, "Elite Egg: mark as collected".into(), (300, 150), 320, 2.0);
        assert!(m.rect.0 >= 4 && m.rect.0 + m.rect.2 <= 316 && m.rect.1 >= 4, "{:?}", m.rect);
        if let Ok(out) = std::env::var("OW_OUT") {
            let mut p = Pixmap::new(640, 640).unwrap();
            p.fill(Color::from_rgba8(90, 120, 80, 255));
            let m = Popup::new("w", "k".into(), true, "Elite Egg: mark as collected".into(), (200, 300), 640, 2.0);
            m.draw(&mut p.as_mut(), 2.0);
            p.save_png(std::path::Path::new(&out).join("popup.png")).unwrap();
        }
    }
}
