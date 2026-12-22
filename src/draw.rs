//! The map over the game, up to 60 times a second and only while something moved. What a frame needs is made ready
//! before (the art around the player at the size shown, with its pins: a `Sheet`, drawn on a thread of its own), so a
//! frame is one copy out of it plus the arrow. Nothing here reads the game: more frames never mean more pictures of it.

use crate::follow::{Seen, Shared, below_normal};
use crate::route::Shown;
use crate::settings::Settings;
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

/// One step of the spring towards `target`: (place, speed).
pub fn spring(at: f64, speed: f64, target: f64, dt: f64) -> (f64, f64) {
    let x = at - target;
    let e = (-SPRING * dt).exp();
    (target + (x + (speed + SPRING * x) * dt) * e, (speed - (speed + SPRING * x) * SPRING * dt) * e)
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
        let a = 1.0 - (-dt / 0.03).exp();
        for (shown, read) in [(&mut self.heading, seen.heading), (&mut self.camera, seen.camera)] {
            match (*shown, read) {
                (Some(s), Some(r)) if way(r, s).abs() > 0.25 => {
                    *shown = Some((s + way(r, s) * a).rem_euclid(360.0));
                    moved = true;
                }
                (None, Some(r)) => {
                    *shown = Some(r);
                    moved = true;
                }
                (Some(_), None) => {
                    *shown = None;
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
}

impl Look {
    fn new(s: &Settings, world: &World, client: (i32, i32, i32, i32), route: u64, marks: u64) -> Look {
        let ui = ui_scale(client.2.max(1) as usize, client.3.max(1) as usize);
        let side = (s.size * ui).round().clamp(80.0, 1600.0) as usize;
        // a smaller art (Astra's) covers more world a pixel: the same zoom shows as much of each world as its own minimap
        Look { scene: world.region.scene, side, scale: s.zoom * ui, pin: s.pin_size * ui, settings: s.clone(), route, marks }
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

/// Room under the map for the target's name and distance, while there is one.
fn strip(route: &Shown, ui: f64) -> usize {
    if route.stops.is_empty() { 0 } else { (28.0 * ui).ceil() as usize }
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
    if let (Some(&stop), Some(mut to)) = (route.stops.first(), PixmapMut::from_bytes(under, side, strip(route, f64::from(ui)) as u32)) {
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
        label(&mut to, ui, &format!("{} · {}{level}", route.name, distance(metres)));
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

/// One line in the middle of the room under the map, dark around the letters so it reads on any ground.
fn label(to: &mut PixmapMut, ui: f32, words: &str) {
    let (w, h) = (to.width() as f32, to.height() as f32);
    let mut size = 15.0 * f64::from(ui);
    let (wide, _) = text::measure(words, size);
    if wide > f64::from(w) - 8.0 {
        size *= (f64::from(w) - 8.0) / wide; // a long name is written smaller, whole
    }
    let Some((path, _, high)) = text::label_path(words, size, false) else { return };
    let t = Transform::from_translate(w / 2.0, (h - high as f32) / 2.0);
    let around = Stroke { width: 4.0 * ui, line_join: tiny_skia::LineJoin::Round, ..Stroke::default() };
    to.stroke_path(&path, &paint(Color::from_rgba8(16, 14, 20, 220)), &around, t, None);
    to.fill_path(&path, &paint(Color::from_rgba8(255, 244, 214, 255)), FillRule::Winding, t, None);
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
            let (true, Some((sx, sy, side))) = (hwnd == win.hwnd, spot) else { continue };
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
                    let share = |at: i32, from: i32, all: i32| (f64::from(at - from) / f64::from((all - side).max(1)) * 100.0).clamp(0.0, 100.0);
                    (s.x, s.y) = (share(x - hx, client.0, client.2), share(y - hy, client.1, client.3));
                    self.changed = Some(Instant::now());
                }
                Mouse::Up => self.held = None,
                Mouse::Right if s.menu => self.right = Some((x, y)),
                Mouse::WheelUp | Mouse::WheelDown => {
                    let up = what == Mouse::WheelUp;
                    if shift() {
                        let (size, by) = (s.size, if up { 20.0 } else { -20.0 });
                        s.size = (size + by).clamp(120.0, 640.0);
                        // about its middle
                        let grown = f64::from(side) * (s.size / size - 1.0);
                        for (v, all) in [(&mut s.x, client.2), (&mut s.y, client.3)] {
                            let at = *v / 100.0 * f64::from(all - side) - grown / 2.0;
                            *v = (at / (f64::from(all - side) - grown).max(1.0) * 100.0).clamp(0.0, 100.0);
                        }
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
        .filter(|(i, p)| shows(*i) && (p.check.is_some() || p.respawn.is_some()))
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


/// Where the map's corner goes: its place in percent of the room there is.
fn place_of(s: &Settings, client: (i32, i32, i32, i32), side: usize, high: usize) -> (i32, i32) {
    let room = |all: i32| f64::from((all - side as i32).max(0));
    let x = client.0 + (s.x / 100.0 * room(client.2)).round() as i32;
    (x, client.1 + ((s.y / 100.0 * room(client.3)).round() as i32).min((client.3 - high as i32).max(0)))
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
        let look = Look { scene: 0, side, scale: 1.0, pin: 0.0, settings: s.clone(), route: 0, marks: 0 };
        marks(&mut to, &look, ui, 0.0, Some(0.0), None);
    }
    let high = (26.0 * ui) as usize;
    for (i, words) in ["Drag to move", "Scroll: zoom", "Shift + scroll: size"].into_iter().enumerate() {
        let top = side * 62 / 100 + i * high;
        if top + high < side
            && let Some(mut to) = PixmapMut::from_bytes(&mut out[top * side * 4..(top + high) * side * 4], side as u32, high as u32)
        {
            label(&mut to, ui, words);
        }
    }
}

pub fn run(sh: Arc<Shared>, settings: Arc<Mutex<Settings>>, route: Arc<Mutex<Shown>>, drawn: Arc<Mutex<Drawn>>, save: impl Fn(&Settings)) {
    let Some(win) = Layered::new() else { return };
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
    let mut next = last;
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
            let side = (s.size * ui_scale(client.2.max(1) as usize, client.3.max(1) as usize)).round() as i32;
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
        let (Some(client), Some(world), Some(at), true) = (seen.client, &seen.world, glide.at, s.show) else {
            if let (true, Some(client)) = (unlocked, window) {
                let ui = ui_scale(client.2.max(1) as usize, client.3.max(1) as usize);
                let side = (s.size * ui).round().clamp(80.0, 1600.0) as usize;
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
                    win.show_premultiplied(&out, side as i32, side as i32, x, y);
                    win.set_alpha(235);
                    (alpha, parked, placing, spot) = (235, false, true, (x, y));
                }
                std::thread::sleep(Duration::from_millis(10));
                next = Instant::now();
                continue;
            }
            placing = false;
            if !parked {
                win.park();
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
            if over.shown() {
                did = "drawing: pins over the full map";
                let each = Duration::from_secs_f64(1.0 / f64::from(s.fps.max(1)));
                std::thread::sleep(each.saturating_sub(now.elapsed()));
            } else {
                std::thread::sleep(Duration::from_millis(60));
            }
            next = Instant::now();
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
                moved = true;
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
                    // a Sanctum (the game's own dungeons) or an event is done; the rest is collected
                    let what = if p.layer == "teleports" || p.layer == "misc" { "completed" } else { "collected" };
                    let name = &world.kinds[p.kind].name;
                    let words = if done { format!("{name}: mark as not {what}") } else { format!("{name}: mark as {what}") };
                    Popup::new(world.region.id, p.key.clone(), !done, words, (cx - spot.0, cy - spot.1), look.side, ui)
                });
                moved = true;
                front(sh.game.load(Ordering::Relaxed));
            }
            if let Some(chosen) = hand.pick.take() {
                if let (true, Some(m)) = (chosen, popup.take()) {
                    sh.marking.lock().unwrap().push((m.map, m.key, m.on));
                }
                popup = None;
                moved = true;
                front(sh.game.load(Ordering::Relaxed));
            }
            if popup.as_ref().is_some_and(|m| m.since.elapsed() > Duration::from_secs(8) || m.map != world.region.id) {
                popup = None;
                moved = true;
            }
            hand.popup = popup.as_ref().map(|m| (spot.0 + m.rect.0, spot.1 + m.rect.1, m.rect.2, m.rect.3));
            if moved || parked || spot != (x, y) {
                let t0 = Instant::now();
                out.resize(look.side * high * 4, 0);
                compose(world, h, &look, &mask.2, at, glide.heading, glide.camera, client, &way, &mut out);
                if let (Some(m), Some(mut to)) = (&popup, PixmapMut::from_bytes(&mut out, look.side as u32, high as u32)) {
                    m.draw(&mut to, ui as f32);
                }
                // through one kept bitmap (surface.rs), not a new one a frame
                surface.show(win.hwnd, &out, look.side as i32, high as i32, x, y);
                if parked {
                    crate::proof::line(&format!("the map is shown: {} at zoom {:.2}, {} px, at {x},{y} of the screen", world.region.name, s.zoom, look.side));
                }
                (spot, parked, drew) = ((x, y), false, Some((look.side, look.scale)));
                (frames, spent) = (frames + 1, spent + t0.elapsed());
                did = "drawing: a frame";
            } else {
                did = "drawing: nothing moved";
            }
            let a = (s.opacity * 255.0) as i32;
            if a != alpha {
                win.set_alpha(a);
                alpha = a;
            }
        }
        let each = Duration::from_secs_f64(1.0 / f64::from(s.fps));
        next = (next + each).max(Instant::now());
        std::thread::sleep(next.saturating_duration_since(Instant::now()).min(each));
    }
    win.park();
    if let Some(w) = &over.win {
        w.park();
    }
}

/// Our pins over the game's own full map (fullmap.rs): a window of their own over the part of the game's picture they
/// are in (redrawn only when the view or the pins change), and their right-click menu.
#[derive(Default)]
struct Over {
    win: Option<crate::keyed::Keyed>,
    excluded: Option<bool>,
    /// The window is kept out of copies of the screen now (asked for, and Windows did it): the pictures the full map
    /// is read from have no pin of ours in them, and nothing need be left out of them.
    unseen: bool,
    /// What is drawn now: the view it was read at, the route's and marks' versions, the settings, the game's place on
    /// the screen, the menu open or not, and which list of pins the game leaves us.
    drawn: Option<Key>,
    /// The view the pins were drawn at, where the window was put then, the pins' places in it, and how far it has been
    /// moved on since with the map (a later view of the same zoom, and the mouse dragging it: `Drag`).
    drawn_at: Option<crate::fullmap::View>,
    put: (i32, i32),
    places: Vec<(f32, f32)>,
    moved: (i32, i32),
    told: (i32, i32),
    drag: Drag,
    seen: Option<Instant>,
    /// The view the last pictures told, and the mouse's moment it is of: the view now is that, gone on with the mouse.
    told_view: Option<(crate::fullmap::View, Instant)>,
    /// For measuring by hand: while a file `trace-full-map` lies beside the program, where the pins are put, frame by
    /// frame, into `full-map-trace.csv` there (looked for once a second).
    trace: (Option<Instant>, Option<std::fs::File>),
    /// The view the last picture showed as it was read, and when; and how fast the map was going between the last two
    /// (art pixels a second) when no mouse was dragging it: moved by the controller's stick or the keys, it goes on
    /// at that speed until the next view says otherwise.
    looked: Option<(crate::fullmap::View, Instant)>,
    going: Option<(f64, f64)>,
    parked: bool,
    /// A drawing being made on another thread (`Drawing`), for the view and of the things it is made for.
    job: Option<Job>,
    /// The mouse, event by event (mouse.rs), while the pins are shown; and whether listening was tried.
    hand: Option<crate::mouse::Hand>,
    hand_tried: bool,
    /// What the last view set right (art px), and when: let in over `SETTLES`, not at once.
    settle: Option<((f64, f64), Instant)>,
    /// For the trace: the wheel's turn since its last line, whether a new drawing was put on the screen (1 made on
    /// the side, 2 at once), and how many things the mouse was heard to do.
    wheel: i32,
    redrawn: u8,
    heard: usize,
    /// The menu open: it, and where on the screen the game's picture's corner was.
    popup: Option<Popup>,
    right: bool,
    left: bool,
    through: Option<bool>,
}

/// What a drawing is made for: the zoom, the route's and marks' versions, the settings, the game's place on the
/// screen, the menu open or not, and which lists of pins the game leaves us.
type Key = (f64, u64, u64, Settings, (i32, i32, i32, i32), bool, usize);

/// A drawing of the pins being made on another thread: for which view, of what, and where its pins are in it.
struct Job {
    made: JoinHandle<crate::keyed::Bits>,
    view: crate::fullmap::View,
    key: Key,
    places: Vec<(f32, f32)>,
    client: (i32, i32, i32, i32),
}

/// All a drawing of the pins over the full map is made from, to be made on any thread: each world on the game's map
/// with its view, how it is drawn, which of its pins, and the route's done ones and marks; the menu; the size of the
/// game's picture.
///
/// Made in the drawing loop, a drawing held the pins where they were for as long as it took: 40 to 146 ms at 4K, at
/// nearly every look while the map was dragged (each tells of more pins the game leaves us), so the pins stood and
/// leapt several times a stroke (the pins' trace, 22 Dec 2026). Made here, on the side, the loop goes on moving the
/// drawing it has with the map, and puts the new one on the screen when it is ready, where its pins are by then.
struct Drawing {
    worlds: Vec<(Arc<World>, crate::fullmap::View, Look, HashSet<usize>, Arc<HashSet<usize>>, Arc<Vec<i8>>)>,
    popup: Option<Popup>,
    size: (i32, i32),
    ui: f32,
}

impl Drawing {
    /// The window's pixels (keyed.rs), all of the game's picture. Each pin's picture is stamped at its size
    /// (`sprite`), and only the boxes around the pins and the menu are made the window's: all 8 million pixels of a 4K
    /// picture took 17 ms whatever was on them, and the pins 38 millionths of a second each on top
    /// (full_map_drawing_cost, 22 Dec 2026).
    fn bits(self) -> crate::keyed::Bits {
        let (w, h) = (self.size.0.max(1) as usize, self.size.1.max(1) as usize);
        let (mut canvas, boxes) = self.canvas(true);
        let bits = crate::keyed::ready_in(&canvas, w, h, &boxes);
        // the drawing's own pixels are kept for the next, nothing in them again
        for [x0, y0, x1, y1] in boxes {
            for y in y0..y1 {
                canvas[(y * w + x0) * 4..(y * w + x1) * 4].fill(0);
            }
        }
        *CANVAS.lock().unwrap() = Some((canvas, w, h));
        bits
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

/// The last drawing's own pixels (and their size), nothing in them, for the next: 33 MB at 4K, which fresh from
/// Windows cost as long to touch as the pins to draw. Let go with the pins off the map (`Over::park`).
static CANVAS: Mutex<Option<(Vec<u8>, usize, usize)>> = Mutex::new(None);

/// A view that sets the pins right is let in over this long (seconds): four frames, not one.
const SETTLES: f64 = 0.07;

/// Our pins over the full map this many times the size of the minimap's: the game's own icons there are about so
/// large (a chest's 60 px across at 4K, where a pin of the size the plug-in starts with is 32).
const FULL_MAP_PINS: f64 = 1.75;

/// The mouse while the game's map is dragged with it. The game's map goes with the hand, pixel for pixel (a recording
/// of 150 s of dragging on Whisperwake Isles with the mouse's path beside it, 22 Dec 2026), in strokes a fifth to half
/// a second long, hundreds of pixels each. A view is read from a picture 100 to 300 ms old by the time its pins are
/// drawn, so pins drawn where the views said were a stroke behind: 89 px off in the middle of that recording, 434 at
/// the worst, and half a second catching up after it. So from the moment a button goes down on the map the pins go
/// with the mouse, and the views only set right what is left; a button held while the map stands (told from two views)
/// moves nothing more until it is let go.
#[derive(Default)]
struct Drag {
    /// When, where the cursor was, and whether the map was being dragged.
    trail: std::collections::VecDeque<(Instant, Option<(i32, i32)>, bool)>,
    /// A button is down, and went down on the map (not on the game's own buttons, where a look leaves out).
    down: bool,
    on_map: bool,
    /// Held and moved while the map stood: not the map dragged. Until the button is let go.
    not_the_map: bool,
    last: Option<(crate::fullmap::View, Instant)>,
    /// When the button was last let go.
    released: Option<Instant>,
    /// How far each of `LAGS` has put the mouse's way from the map's, of late, and from how many pairs of views: the
    /// least is how long before a picture's time the mouse was where its map shows it (the game draws a frame or two
    /// after the hand, and the screen is copied after that).
    off: [f64; LAGS.len()],
    pairs: u32,
}

/// How long before a picture was taken the mouse may have been where its map shows it (ms), and which is taken until
/// the views have said.
const LAGS: [u64; 7] = [0, 20, 40, 60, 80, 100, 130];
const LAG_AT_FIRST: Duration = Duration::from_millis(30);
/// A map moved without the mouse goes on at the speed its last two pictures showed for this long past the last one at
/// most (seconds): a look comes every tenth of a second or so while it moves; let go, it has stopped by the next.
const GOES_ON: f64 = 0.25;

impl Drag {
    fn seen(&mut self, now: Instant, at: Option<(i32, i32)>, down: bool, on_interface: bool) {
        // (never before the last: what the mouse did comes from a thread of its own, a moment apart)
        let now = self.trail.back().map_or(now, |l| now.max(l.0));
        if down && !self.down {
            (self.on_map, self.not_the_map) = (at.is_some() && !on_interface, false);
        }
        if !down && self.down {
            self.released = Some(now);
        }
        self.down = down;
        self.trail.push_back((now, at, self.dragging()));
        while self.trail.front().is_some_and(|t| now.duration_since(t.0) > Duration::from_secs(3)) {
            self.trail.pop_front();
        }
    }

    /// The map is being dragged with the mouse now.
    fn dragging(&self) -> bool {
        self.down && self.on_map && !self.not_the_map
    }

    /// The mouse's way while it dragged the map, between two moments (px).
    fn way(&self, from: Instant, to: Instant) -> (f64, f64) {
        let mut sum = (0.0, 0.0);
        for (a, b) in self.trail.iter().zip(self.trail.iter().skip(1)) {
            let (Some(p), Some(q), true, true) = (a.1, b.1, a.2, b.2) else { continue };
            let (t0, t1) = (a.0.max(from), b.0.min(to));
            let whole = b.0.duration_since(a.0).as_secs_f64();
            if t1 <= t0 || whole <= 0.0 {
                continue;
            }
            let share = t1.duration_since(t0).as_secs_f64() / whole;
            sum = (sum.0 + f64::from(q.0 - p.0) * share, sum.1 + f64::from(q.1 - p.1) * share);
        }
        sum
    }

    /// How long before a picture's time the mouse was where its map shows it.
    fn lag(&self) -> Duration {
        if self.pairs < 4 {
            return LAG_AT_FIRST;
        }
        let best = (0..LAGS.len()).min_by(|a, b| self.off[*a].total_cmp(&self.off[*b])).unwrap_or(0);
        Duration::from_millis(LAGS[best])
    }

    /// The mouse's moment a picture taken at `taken` shows the map of.
    fn moment(&self, taken: Instant) -> Instant {
        taken.checked_sub(self.lag()).unwrap_or(taken)
    }

    /// The mouse's moment the pins are to be put for now: now. The game's own map is some 10 ms behind the hand (the
    /// recordings: its pictures against the mouse's path), which is what our window takes to show. (The pins were
    /// held back by how far the pictures' times are behind the hand, 30 to 60 ms: that is the way the pictures come,
    /// not the map, and it left the pins 20 to 60 px behind a map moving as fast as the owner drags it.)
    fn now(&self, now: Instant) -> Instant {
        now
    }

    /// A view read from the picture taken at `taken`: against the one before it, how the map went with the mouse.
    fn view(&mut self, view: crate::fullmap::View, taken: Instant) {
        if let Some((had, when)) = self.last.filter(|l| (l.0.by / view.by - 1.0).abs() < 1e-6 && taken > l.1) {
            let went = ((had.at.0 - view.at.0) / view.by, (had.at.1 - view.at.1) / view.by);
            let back = |t: Instant, ms: u64| t.checked_sub(Duration::from_millis(ms)).unwrap_or(t);
            let hands: Vec<(f64, f64)> = LAGS.iter().map(|ms| self.way(back(when, *ms), back(taken, *ms))).collect();
            let far = hands.iter().map(|h| h.0.hypot(h.1)).fold(0.0, f64::max);
            if far >= 8.0 {
                for (off, hand) in self.off.iter_mut().zip(&hands) {
                    *off = 0.8 * *off + 0.2 * (went.0 - hand.0).hypot(went.1 - hand.1);
                }
                self.pairs += 1;
                // a long way of the hand and the map all but stood, whichever lag: something else is held (the
                // game's own menu, a window over it)
                if far >= 60.0 && went.0.hypot(went.1) < 0.2 * far && hands.iter().all(|h| h.0.hypot(h.1) >= 0.5 * far) {
                    self.not_the_map = true;
                    self.trail.iter_mut().rev().take_while(|t| t.2).for_each(|t| t.2 = false);
                }
            }
        }
        self.last = Some((view, taken));
    }
}

/// The pins drawn over the full map: where on the game's picture (px), those of its world shown with these settings,
/// none under the game's interface.
fn over_pins(world: &World, look: &Look, hidden: &HashSet<usize>, free: &HashSet<usize>, menus: &(usize, Vec<bool>), view: crate::fullmap::View, size: (usize, usize)) -> Vec<(usize, f64, f64)> {
    let chosen: Vec<bool> = world.kinds.iter().map(|k| look.settings.kinds().contains(&k.id)).collect();
    let r = look.pin / 2.0;
    // only where the game's own map shows nothing of its own (`free`)
    world.pins.iter().enumerate().filter(|(i, p)| free.contains(i) && !hidden.contains(i) && (look.settings.layer(&p.layer) || chosen[p.kind])).filter_map(|(i, p)| {
        let (x, y) = view.to_screen((f64::from(p.x), f64::from(p.y)));
        let inside = x >= r && y >= r && x <= size.0 as f64 - r && y <= size.1 as f64 - r;
        // (not under the game's own buttons, nor under a menu it has open over its map)
        (inside && !crate::fullmap::covered((x, y), size) && !crate::fullmap::under_menu(menus, (x, y), size)).then_some((i, x, y))
    }).collect()
}

impl Over {
    fn park(&mut self, sh: &Shared) {
        if !self.parked
            && let Some(w) = &self.win
        {
            w.park();
        }
        (self.parked, self.drawn, self.drawn_at, self.popup, self.told_view, self.seen, self.looked, self.going) = (true, None, None, None, None, None, None, None);
        (self.job, self.settle, self.hand, self.hand_tried) = (None, None, None, false);
        CANVAS.lock().unwrap().take();
        Over::tell(sh, vec![], 0.0);
    }

    /// Where the map is at `at` by what was told last: that view, gone on with the mouse since (and at the speed a map
    /// moved without it had), with what the last view set right still being let in.
    fn view_at(&self, at: Instant) -> Option<crate::fullmap::View> {
        let (told, when) = self.told_view?;
        let way = self.drag.way(when, self.drag.now(at));
        let mut v = crate::fullmap::View { by: told.by, at: (told.at.0 - told.by * way.0, told.at.1 - told.by * way.1) };
        if let Some(speed) = self.going {
            let dt = at.saturating_duration_since(when).as_secs_f64().min(GOES_ON);
            v.at = (v.at.0 + speed.0 * dt, v.at.1 + speed.1 * dt);
        }
        if let Some((off, since)) = self.settle {
            let left = 1.0 - at.saturating_duration_since(since).as_secs_f64() / SETTLES;
            if left > 0.0 {
                v.at = (v.at.0 + off.0 * left, v.at.1 + off.1 * left);
            }
        }
        Some(v)
    }

    /// Pins are over the full map now.
    fn shown(&self) -> bool {
        self.drawn.is_some()
    }

    /// Whether the pins' places are being written down (see `trace`).
    fn trace(&mut self) -> bool {
        if self.trace.0.is_none_or(|t| t.elapsed() > Duration::from_secs(1)) {
            self.trace.0 = Some(Instant::now());
            let beside = std::env::current_exe().ok().and_then(|e| e.parent().map(std::path::Path::to_path_buf));
            let wanted = beside.as_ref().is_some_and(|d| d.join("trace-full-map").is_file());
            if wanted && self.trace.1.is_none() {
                self.trace.1 = beside.and_then(|d| std::fs::OpenOptions::new().create(true).append(true).open(d.join("full-map-trace.csv")).ok());
            } else if !wanted {
                self.trace.1 = None;
            }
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
        // what the mouse did since the last frame, each at its own moment (mouse.rs); then where it is now
        let did = self.hand.as_ref().map(crate::mouse::Hand::take).unwrap_or_default();
        self.heard += did.len();
        for (when, p, down, wheel) in did {
            self.drag.seen(when, Some(p), down != 0 && self.popup.is_none(), on_interface(Some(p)));
            self.wheel += wheel;
        }
        let at = Instant::now();
        // (whichever button the game drags its map with)
        let held = button(0x01) || button(0x02) || button(0x04);
        let pointer = cursor();
        self.drag.seen(at, pointer, held && self.popup.is_none(), on_interface(pointer));
        // the map going with the hand: the watch keeps the view it has through a look that finds none (the mouse says
        // where the map is), and the view may be a little older
        let dragging = self.drag.dragging() || self.going.is_some();
        sh.dragging.store(dragging, Ordering::Relaxed);
        // Shown while the follower has a view: it takes it away itself when the map is gone or cannot be lined up, so
        // this is only for a follower that has stopped. (700 ms took the pins off a map that stood whenever one look
        // ran long.)
        let _ = dragging;
        let fresh = Duration::from_millis(2000);
        let (Some(f), Some(client), true) = (full.filter(|f| f.taken.elapsed() < fresh), window, s.show && s.full_map) else {
            self.park(sh);
            return;
        };
        if !self.hand_tried {
            (self.hand, self.hand_tried) = (crate::mouse::Hand::start(), true);
            crate::proof::line(if self.hand.is_some() { "the pins over the full map go with the mouse as it moves, event by event" } else { "the mouse's events could not be listened to: the pins over the full map go by where it is each frame" });
        }
        let on = |v: crate::fullmap::View, way: (f64, f64)| crate::fullmap::View { by: v.by, at: (v.at.0 - v.by * way.0, v.at.1 - v.by * way.1) };
        if self.seen != Some(f.taken) {
            self.drag.view(f.view, f.taken);
            self.seen = Some(f.taken);
            // A new view: of the mouse's moment its picture shows. While the map is dragged, the view had, gone on
            // with the mouse to that moment, is where the pins are; what the new one says otherwise is set right by
            // half each time (all of it at once made the pins jump at every look: neither the pictures' times nor the
            // views are that exact), or at once when it is far, another zoom, or nothing is dragged.
            let moment = self.drag.moment(f.taken);
            let ui = window.map_or(1.0, |c| ui_scale(c.2.max(1) as usize, c.3.max(1) as usize));
            let by_mouse = self.drag.way(moment.checked_sub(Duration::from_millis(250)).unwrap_or(moment), at) != (0.0, 0.0);
            // Not dragged by the mouse and yet moved between the last two pictures (the controller's stick, the
            // keys): how fast. Under 40 px a second (1080p) it stands.
            let was_going = self.going;
            self.going = match self.looked.filter(|l| !by_mouse && (l.0.by / f.view.by - 1.0).abs() < 1e-6) {
                Some((had, when)) if (0.03..0.5).contains(&f.taken.saturating_duration_since(when).as_secs_f64()) => {
                    let dt = f.taken.duration_since(when).as_secs_f64();
                    let v = ((f.view.at.0 - had.at.0) / dt, (f.view.at.1 - had.at.1) / dt);
                    (v.0.hypot(v.1) / f.view.by >= 40.0 * ui).then_some(match was_going {
                        Some(w) => (0.5 * (v.0 + w.0), 0.5 * (v.1 + w.1)),
                        None => v,
                    })
                }
                _ => None,
            };
            self.looked = Some((f.view, f.taken));
            let moving = by_mouse || was_going.is_some() && self.going.is_some();
            let before = self.view_at(at);
            self.told_view = Some(match self.told_view.filter(|t| moving && (t.0.by / f.view.by - 1.0).abs() < 1e-6) {
                Some((had, when)) => {
                    let mut there = on(had, self.drag.way(when, moment));
                    if let Some(v) = was_going {
                        let dt = moment.saturating_duration_since(when).as_secs_f64().min(GOES_ON);
                        there.at = (there.at.0 + v.0 * dt, there.at.1 + v.1 * dt);
                    }
                    let apart = ((f.view.at.0 - there.at.0) / there.by, (f.view.at.1 - there.at.1) / there.by);
                    // How much of what the view says otherwise is taken. The mouse's own way is exact; a picture's
                    // time is known to some 40 ms, which at the speed of a stroke (2000 px a second and more at 4K) is
                    // 80 px of the map's way: half of that taken at every look threw the pins about by as much as the
                    // looks set right. So the faster the hand was going at the picture's moment, the less of it; all
                    // of it from a picture taken after the button was let go (the map stands in it); and the view
                    // itself when it is further off than the picture's time can make it.
                    let back = moment.checked_sub(Duration::from_millis(60)).unwrap_or(moment);
                    let hand = self.drag.way(back, moment);
                    let speed = hand.0.hypot(hand.1) / 0.06;
                    let stood = !self.drag.dragging() && self.drag.released.is_some_and(|r| f.taken >= r + Duration::from_millis(40));
                    let take = if !by_mouse { 0.5 } else if stood { 1.0 } else { 0.5 * (300.0 * ui / speed.max(1.0)).min(1.0) };
                    if apart.0.hypot(apart.1) > 100.0 * ui + 0.1 * speed {
                        (f.view, moment)
                    } else {
                        (crate::fullmap::View { by: there.by, at: (there.at.0 + take * apart.0 * there.by, there.at.1 + take * apart.1 * there.by) }, moment)
                    }
                }
                None => (f.view, moment),
            });
            // what that set right is let in over a few frames: the pins go there, they do not leap (unless it is far,
            // or another zoom)
            self.settle = None;
            if let (Some(b), Some(a)) = (before, self.view_at(at))
                && (b.by / a.by - 1.0).abs() < 1e-6
            {
                let off = (b.at.0 - a.at.0, b.at.1 - a.at.1);
                if (0.5..=100.0 * ui).contains(&(off.0.hypot(off.1) / a.by)) {
                    self.settle = Some((off, at));
                }
            }
        }
        // the map dragged on since: the pins with it
        let traced = self.trace();
        let view = self.view_at(at).unwrap_or(f.view);
        if traced {
            use std::io::Write;
            let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis());
            if let Some(file) = &mut self.trace.1 {
                let (px, py) = pointer.unwrap_or((-1, -1));
                let _ = writeln!(file, "{ms},{:.6},{:.2},{:.2},{:.6},{:.2},{:.2},{},{},{},{},{},{px},{py},{},{},{},{}", view.by, view.at.0, view.at.1, f.view.by, f.view.at.0, f.view.at.1,
                    f.taken.elapsed().as_millis(), u8::from(self.drag.dragging()), u8::from(held), u8::from(self.going.is_some()), self.drag.lag().as_millis(),
                    self.wheel, self.redrawn, u8::from(self.job.is_some()), self.heard);
                (self.wheel, self.redrawn, self.heard) = (0, 0, 0);
            }
        }
        if self.win.is_none() {
            self.win = crate::keyed::Keyed::new();
            if let Some(w) = &self.win {
                w.click_through(true);
            }
        }
        let Some(win) = &self.win else { return };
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
            let mut look = Look::new(s, w, client, if theirs { way.version } else { 0 }, if theirs { way.marks_version } else { 0 });
            look.pin *= FULL_MAP_PINS;
            let (hidden, done, marks) = if theirs { (&way.hidden, &way.done, &way.marks) } else { (&none, &none, &no_marks) };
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
                over_pins(world, look, hidden, free, &f.menus, view, f.size).into_iter().filter(move |(i, _, _)| world.pins[*i].check.is_some() || world.pins[*i].respawn.is_some())
                    .map(move |(i, x, y)| (world, done, i, (x - f64::from(mx)).hypot(y - f64::from(my))))
            }).filter(|(_, _, _, d)| *d <= look.pin * 0.7).min_by(|a, b| a.3.total_cmp(&b.3));
            self.popup = at.map(|(world, done, i, _)| {
                let p = &world.pins[i];
                let is_done = done.contains(&i);
                let what = if p.layer == "teleports" || p.layer == "misc" { "completed" } else { "collected" };
                let name = &world.kinds[p.kind].name;
                let words = if is_done { format!("{name}: mark as not {what}") } else { format!("{name}: mark as {what}") };
                Popup::within(world.region.id, p.key.clone(), !is_done, words, (mx, my), (client.2 as usize, client.3 as usize), ui)
            });
            changed = true;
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
        // The same zoom as was drawn: the window is put where the view now has its pins, every frame. When other pins
        // are wanted (the game leaves us more or fewer, the route or the settings changed, or so much new ground has
        // come into the picture) they are drawn on the side (`Drawing`) while this goes on, and put on the screen when
        // they are ready. Only when nothing of this zoom is on the screen is a drawing made here, at once.
        // (which lists of pins the game leaves us: this world's and those of the worlds beside it)
        let lists = f.also.iter().fold(Arc::as_ptr(&f.free) as usize, |all, a| all.wrapping_mul(31).wrapping_add(Arc::as_ptr(&a.2) as usize)).wrapping_mul(31).wrapping_add(Arc::as_ptr(&f.menus) as usize);
        let now: Key = (f.view.by, look.route, look.marks, s.clone(), client, self.popup.is_some(), lists);
        let reach = (look.pin * 0.6) as f32;
        let gone = |from: crate::fullmap::View| (((from.at.0 - view.at.0) / view.by).round() as i32, ((from.at.1 - view.at.1) / view.by).round() as i32);
        if let Some(job) = self.job.take_if(|j| j.made.is_finished())
            && let Ok(bits) = job.made.join()
            && !changed
            && (job.view.by / view.by - 1.0).abs() < 1e-6
            && job.client == client
        {
            // where its pins are now: the map may have gone on while it was made
            let moved = gone(job.view);
            win.show_ready(bits, client.0 + moved.0, client.1 + moved.1);
            (self.put, self.drawn_at, self.moved, self.told, self.places) = ((client.0, client.1), Some(job.view), moved, moved, job.places);
            (self.parked, self.drawn, self.redrawn) = (false, Some(job.key), 1);
            Over::tell(sh, if self.unseen { vec![] } else { self.places.iter().map(|p| (p.0 + moved.0 as f32, p.1 + moved.1 as f32)).collect() }, reach);
        }
        let with_map = !changed && !self.parked && self.drawn.as_ref().is_some_and(|d| d.0 == now.0 && d.4 == client);
        if with_map
            && let Some(was) = self.drawn_at
        {
            let moved = gone(was);
            if moved != self.moved {
                win.move_to(self.put.0 + moved.0, self.put.1 + moved.1);
                self.moved = moved;
                // told to the watch every few pixels: the pins are in its next picture where they are now
                if !self.unseen && (moved.0 - self.told.0).abs().max((moved.1 - self.told.1).abs()) >= 4 {
                    Over::tell(sh, self.places.iter().map(|p| (p.0 + moved.0 as f32, p.1 + moved.1 as f32)).collect(), reach);
                    self.told = moved;
                }
            }
            let far = f64::from(moved.0.abs().max(moved.1.abs())) > 320.0 * ui;
            if self.drawn.as_ref() == Some(&now) && !far || self.job.is_some() {
                return;
            }
        }
        if client.2 <= 0 || client.3 <= 0 {
            self.park(sh);
            return;
        }
        let drawn = over_pins(world, &look, hidden, &f.free, &f.menus, view, f.size);
        let drawn_beside: Vec<Vec<(usize, f64, f64)>> = beside.iter().map(|b| over_pins(b.0, &b.2, b.4, b.3, &f.menus, b.1, f.size)).collect();
        if drawn.is_empty() && drawn_beside.iter().all(Vec::is_empty) && self.popup.is_none() {
            self.park(sh);
            return;
        }
        // (a pin's picture and its marks lie within three fifths of its size each way)
        let places: Vec<(f32, f32)> = drawn.iter().chain(drawn_beside.iter().flatten()).map(|&(_, x, y)| (x as f32, y as f32)).collect();
        let keep = |d: &[(usize, f64, f64)]| d.iter().map(|d| d.0).collect::<HashSet<usize>>();
        let drawing = Drawing {
            worlds: std::iter::once((world.clone(), view, look.clone(), keep(&drawn), done.clone(), marks.clone()))
                .chain(beside.iter().zip(&drawn_beside).map(|(b, d)| (b.0.clone(), b.1, b.2.clone(), keep(d), b.5.clone(), b.6.clone()))).collect(),
            popup: self.popup.clone(),
            size: (client.2, client.3),
            ui: ui as f32,
        };
        if with_map {
            self.job = Some(Job { made: std::thread::spawn(move || {
                below_normal();
                drawing.bits()
            }), view, key: now, places, client });
            return;
        }
        self.job = None;
        self.places = places;
        // (in no copy of the screen: nothing of ours is in the watch's pictures)
        Over::tell(sh, if self.unseen { vec![] } else { self.places.clone() }, reach);
        win.show_ready(drawing.bits(), client.0, client.1);
        (self.put, self.drawn_at, self.moved, self.told) = ((client.0, client.1), Some(view), (0, 0), (0, 0));
        (self.parked, self.drawn, self.redrawn) = (false, Some(now), 2);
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

    /// The pins go with the mouse from the moment a button goes down on the map: only its way with the button down, not
    /// one that went down on the game's own buttons, and not once two views have shown the map standing under it; and
    /// the pictures' lag behind the hand is told from the views.
    #[test]
    fn pins_over_a_dragged_map_go_with_the_mouse() {
        use crate::fullmap::View;
        let t = Instant::now() + Duration::from_secs(5);
        let ms = |n: u64| t + Duration::from_millis(n);
        let near = |a: (f64, f64), b: (f64, f64)| (a.0 - b.0).abs() < 0.01 && (a.1 - b.1).abs() < 0.01;
        // the mouse goes right, 1 px a ms, the button down on the map from 100 ms to 300 ms
        let mut d = Drag::default();
        for n in (0..=400).step_by(10) {
            d.seen(ms(n), Some((1000 + n as i32, 500)), (100..=300).contains(&n), false);
        }
        assert!(near(d.way(ms(0), ms(400)), (200.0, 0.0)), "only with the button down: {:?}", d.way(ms(0), ms(400)));
        assert!(near(d.way(ms(150), ms(230)), (80.0, 0.0)));
        // down on the game's own buttons: its way is not the map's
        let mut d = Drag::default();
        for n in (0..=400).step_by(10) {
            d.seen(ms(n), Some((1000 + n as i32, 500)), n >= 100, n == 100);
        }
        assert!(near(d.way(ms(0), ms(400)), (0.0, 0.0)));
        // down on the map, the hand going a long way, the views saying the map stands: no more of it until let go
        let mut d = Drag::default();
        for n in (0..=300).step_by(10) {
            d.seen(ms(n), Some((1000 + n as i32, 500)), n >= 50, false);
        }
        let stands = View { by: 0.5, at: (900.0, 700.0) };
        d.view(stands, ms(100));
        d.view(stands, ms(300));
        assert!(!d.dragging() && near(d.way(ms(0), ms(300)), (0.0, 0.0)));
        d.seen(ms(310), Some((1310, 500)), false, false);
        d.seen(ms(320), Some((1310, 500)), true, false);
        assert!(d.dragging(), "a new press is the map's again");
        // pictures that show the map where the hand was 40 ms before their time: told from the views of a hand that
        // speeds up and slows down
        let mut d = Drag::default();
        let hand = |n: f64| 1000.0 + 300.0 * (n / 150.0).sin() + n * 0.5;
        for n in (0..=2000).step_by(8) {
            d.seen(ms(n), Some((hand(n as f64).round() as i32, 500)), true, false);
        }
        assert_eq!(d.lag(), LAG_AT_FIRST, "until the views have said");
        for n in (200..=1900).step_by(100) {
            d.view(View { by: 0.5, at: (900.0 - 0.5 * (hand(n as f64 - 40.0) - 1000.0), 700.0) }, ms(n));
        }
        assert_eq!(d.lag(), Duration::from_millis(40));
        assert!(d.dragging());
        assert_eq!(d.now(ms(2000)), ms(2000));
    }

    /// What is over the full map is told to the watch as it changes, what was there kept until it is too old to be in
    /// a picture; nothing there is told once.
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

    #[test]
    fn the_map_keeps_its_place_on_every_screen() {
        let s = Settings::default();
        // under the quest text on the left, the same share of a 1080p, 1440p and 4K screen
        for (w, h) in [(1920, 1080), (2560, 1440), (3840, 2160)] {
            let k = f64::from(h) / 1080.0;
            let side = (s.size * ui_scale(w as usize, h as usize)).round() as usize;
            let (x, y) = place_of(&s, (0, 0, w, h), side, side);
            assert!((f64::from(x) / k - 48.0).abs() < 1.5 && (f64::from(y) / k - 509.0).abs() < 1.5 && (side as f64 / k - 320.0).abs() < 1.0, "{w}x{h}: {x} {y} {side}");
        }
        // an ultrawide: still at the left edge, and whole
        let side = (s.size * ui_scale(3440, 1440)).round() as usize;
        let (x, y) = place_of(&s, (0, 0, 3440, 1440), side, side + 40);
        assert!((0..120).contains(&x) && y + side as i32 + 40 <= 1440);
    }

    fn sheet(turn: bool) -> Sheet {
        // a sheet whose red is its x and green its y
        let side = 200;
        let settings = Settings { turn, ..Settings::default() };
        let data = (0..side * side).flat_map(|i| [(i % side) as u8, (i / side) as u8, 0, 255]).collect();
        Sheet { look: Look { scene: 1, side: 100, scale: 2.0, pin: 10.0, settings, route: 0, marks: 0 }, centre: (500.0, 500.0), side, data }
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
        let pin = |x: f32, layer: &str, icon: usize, key: &str| Pin { x, y: 40.0, layer: layer.into(), icon, kind: icon, key: key.into(), respawn: Some(crate::world::NEVER), check: None, height: None, badge: None };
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
            let look = Look { scene: 3000, side: 140, scale: 1.0, pin: 16.0, settings, route: 0, marks: 0 };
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
        let look = Look { scene: 3000, side: 140, scale: 1.0, pin: 16.0, settings: Settings::default(), route: 0, marks: 0 };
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
        ] {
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
                route = Shown { stops: vec![(at.0 + 300.0, at.1 - 160.0), (at.0 + 360.0, at.1 - 100.0)], name: "Lumin Amber".into(), ..Shown::default() };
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

    /// By hand: the map as a new install shows it on a 1440p screen around places of Breezy Plains' art, and closer
    /// (`OW_DATA`; `OW_AT`: "x,y;x,y"; `OW_OUT`: a folder).
    #[test]
    #[ignore]
    fn around() {
        let data = std::path::PathBuf::from(std::env::var("OW_DATA").unwrap());
        let out = std::path::PathBuf::from(std::env::var("OW_OUT").unwrap());
        let world = crate::world::load(&data, &crate::world::REGIONS[0], &|_| {}).unwrap();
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
                let keep: HashSet<usize> = over_pins(w, &look, &none, &all, &no_menus, v, size).into_iter().map(|d| d.0).collect();
                (w.clone(), v, look, keep, none.clone(), no_marks.clone())
            }).collect();
            let chosen = t.elapsed();
            let pins_drawn: usize = worlds.iter().map(|w| w.3.len()).sum();
            let drawing = Drawing { worlds, popup: None, size: (3840, 2160), ui: 2.0 };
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
                let again = Drawing { worlds: drawing.worlds.iter().map(|w| (w.0.clone(), w.1, w.2.clone(), w.3.clone(), w.4.clone(), w.5.clone())).collect(), popup: None, size: (3840, 2160), ui: 2.0 };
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
                    kept.show(win.hwnd, &out, w as i32, h as i32, gx + 96, gy + gh * 55 / 100);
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
