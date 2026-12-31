//! The map over the game, up to 60 times a second and only while something moved. What a frame needs is made ready
//! before (the art around the player at the size shown, with its pins: a `Sheet`, drawn on a thread of its own), so a
//! frame is one copy out of it plus the arrow. Nothing here reads the game: more frames never mean more pictures of it.

use crate::follow::{Seen, Shared, below_normal};
use crate::route::Shown;
use crate::settings::{Change, Own, SIZES, START, Settings};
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
    /// (without the map's place and size: a sheet is as good wherever it is, and `side` is how large)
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
        let (ui, side) = (ui_of(client), side_of(s, client));
        let settings = Settings { x: None, y: None, size: 0.0, ..s.clone() };
        // a smaller art (Astra's) covers more world a pixel: the same zoom shows as much of each world as its own minimap
        Look { scene: world.region.scene, side, scale: s.zoom * ui, pin: s.pin_size * ui, settings, route, marks, party: world.region.scene == crate::party::SCENE && crate::party::on() }
    }

    /// The same but for how large the map is.
    fn like(&self, other: &Look) -> bool {
        let Look { scene, side: _, scale, pin, settings, route, marks, party } = self;
        (*scene, *scale, *pin, *route, *marks, *party) == (other.scene, other.scale, other.pin, other.route, other.marks, other.party) && *settings == other.settings
    }

    /// How much of the art the map takes, pixels: its side, or the line between two corners where it turns.
    fn reach(&self) -> f64 {
        if self.settings.turn { self.side as f64 * std::f64::consts::SQRT_2 } else { self.side as f64 }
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
        let side = (look.reach() + look.side as f64 * 0.6).ceil() as usize + 4;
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

    /// Still good for this place: all of the map shown lies on it, with room to spare. (One made for a map of another size
    /// too, as far as it reaches: a corner of the map pulled doesn't need a new one at every step.)
    fn holds(&self, look: &Look, at: P2) -> bool {
        self.look.like(look) && self.off(at) < (self.side as f64 - look.reach()) / 2.0 - look.side as f64 * 0.03 - 2.0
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

/// How a pin's picture is drawn: as it is; faint, where the player can't walk to it from here (another level); or grey and
/// dim, picked up and not back yet (the owner, 26 Dec 2026: "it should go greyscale and dim so that i know it's there").
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
enum Shade {
    Plain,
    Faint,
    Grey,
}

impl Shade {
    fn of(grey: bool, faint: bool) -> Shade {
        if grey { Shade::Grey } else if faint { Shade::Faint } else { Shade::Plain }
    }

    /// (page/preview.js has the same numbers.)
    fn opacity(self) -> f32 {
        match self {
            Shade::Plain => 1.0,
            Shade::Faint => 0.4,
            Shade::Grey => 0.65,
        }
    }
}

/// How bright a grey pin is, of what it was.
const DIM: f32 = 0.7;

/// A picture without its colours, and darker (its pixels are premultiplied: they stay below their alpha).
fn greyed(from: &Pixmap) -> Pixmap {
    let mut to = from.clone();
    for p in to.data_mut().chunks_exact_mut(4) {
        let light = (0.2126 * f32::from(p[0]) + 0.7152 * f32::from(p[1]) + 0.0722 * f32::from(p[2])) * DIM;
        p[..3].fill(light as u8);
    }
    to
}

/// Picked up, and there again after a time: on the map meanwhile, grey, whatever is kept there of the rest.
fn away(world: &World, done: &HashSet<usize>, i: usize) -> bool {
    done.contains(&i) && world.pins[i].respawns()
}

/// A pin's picture at the size it is drawn (`across` its longer side), in one of its shades, made once and kept: drawn from
/// the picture as it is, made smaller each time, a pin took 38 millionths of a second, 44 ms for the 1159 of a 4K map
/// zoomed all the way out (full_map_drawing_cost, 22 Dec 2026).
fn sprite(world: &World, icon: usize, across: f64, shade: Shade) -> Option<Arc<Pixmap>> {
    type Kept = std::collections::HashMap<(u64, usize, usize, u32, Shade), Arc<Pixmap>>;
    static KEPT: Mutex<Option<Kept>> = Mutex::new(None);
    let from = world.icons.get(icon).and_then(Option::as_ref)?;
    // (by the world's number: once one was let go, the next one read had its list at the same place, and its pins the pictures of
    // the other until the program was started anew)
    let key = (world.number, world.icons.as_ptr() as usize, icon, (across * 8.0).round() as u32, shade);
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
    let paint = PixmapPaint { quality: FilterQuality::Bilinear, opacity: shade.opacity(), ..PixmapPaint::default() };
    made.draw_pixmap(0, 0, from.as_ref(), &paint, Transform::from_scale(k, k), None);
    let made = if shade == Shade::Grey { greyed(&made) } else { made };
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

/// What pins are drawn on: a drawing's own pixels, or a list of small pictures and where each goes, for the graphics card to
/// put together (card.rs).
enum On<'a, 'b> {
    Pixels(&'a mut PixmapMut<'b>),
    List(&'a mut Vec<crate::card::Piece>),
}

impl On<'_, '_> {
    fn put(&mut self, p: Arc<Pixmap>, x: i32, y: i32) {
        match self {
            On::Pixels(to) => stamp(to, &p, x, y),
            On::List(list) => list.push((p, x, y)),
        }
    }
}

fn pins(to: &mut PixmapMut, world: &World, look: &Look, hidden: &HashSet<usize>, done: &HashSet<usize>, marks: &[i8], place: impl Fn(f64, f64) -> P2) {
    let size = (f64::from(to.width()), f64::from(to.height()));
    pins_as(&mut On::Pixels(to), size, world, look, (0..world.pins.len(), |i| !hidden.contains(&i)), done, marks, place, false);
}

/// `pins`, on a drawing of this size; which, in the order of the world's, and whether one is among them; `stamped`: each
/// pin's picture from `sprite`, at whole pixels (the pins over the full map, which are many, lie in a window put at whole
/// pixels anyway, and are drawn again as the map moves), as it always is in a list.
#[allow(clippy::too_many_arguments)]
fn pins_as(to: &mut On, (w, h): P2, world: &World, look: &Look, (which, drawn): (impl Iterator<Item = usize> + Clone, impl Fn(usize) -> bool), done: &HashSet<usize>, marks: &[i8], place: impl Fn(f64, f64) -> P2, stamped: bool) {
    let r = look.pin / 2.0;
    let paint = PixmapPaint { quality: FilterQuality::Bilinear, ..PixmapPaint::default() };
    // (the grey ones of this drawing, by icon)
    let mut greys: std::collections::HashMap<usize, Pixmap> = std::collections::HashMap::new();
    // (a picture `across` its longer side with its corner at (left, top): stamped, or drawn made smaller)
    let mut put = |to: &mut On, icon: usize, across: f64, left: f64, top: f64, shade: Shade| {
        if let On::Pixels(to) = to && !stamped {
            if let Some(from) = world.icons.get(icon).and_then(Option::as_ref) {
                let k = (across / f64::from(from.width().max(from.height()))) as f32;
                let from = if shade == Shade::Grey { &*greys.entry(icon).or_insert_with(|| greyed(from)) } else { from };
                to.draw_pixmap(0, 0, from.as_ref(), &PixmapPaint { opacity: shade.opacity(), ..paint }, Transform::from_translate(left as f32, top as f32).pre_scale(k, k), None);
            }
        } else if let Some(s) = sprite(world, icon, across, shade) {
            to.put(s, left.round() as i32, top.round() as i32);
        }
    };
    // what is being collected shows whatever its layer's switch says; collected ones don't
    let chosen: Vec<bool> = world.kinds.iter().map(|k| look.settings.kinds().contains(&k.id)).collect();
    let shows = |i: usize| drawn(i) && (look.settings.shows(&world.pins[i]) || chosen[world.pins[i].kind]);
    let on = pages_on(world, shows);
    let on_sheet = |x: f64, y: f64| x >= -r && y >= -r && x <= w + r && y <= h + r;
    // the Journal's pages first: they are ours, and what the game's own map pins (a Lumin Amber a few metres off) lies
    // over them, not under
    for pages in [true, false] {
        for i in which.clone() {
            let p = &world.pins[i];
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
            // picked up and not back yet: grey, on another level too (its arrow says that)
            let grey = away(world, done, i);
            let shade = Shade::of(grey, other.is_some());
            put(to, p.icon, look.pin, x - f64::from(icon.width()) * k / 2.0, y - f64::from(icon.height()) * k / 2.0, shade);
            // an Alpha's or an Omega's badge, at its lower left as on the game's map
            if let Some((badge, b)) = p.badge.and_then(|b| Some((b, world.icons.get(b)?.as_ref()?))) {
                let kb = look.pin * 0.55 / f64::from(b.width().max(b.height()));
                put(to, badge, look.pin * 0.55, x - r * 1.05, y + r * 0.45 - f64::from(b.height()) * kb / 2.0, shade);
            }
            if let Some(d) = other {
                (if d > 0 { Mark::Up } else { Mark::Down }).put(to, (x + r * 0.62, y - r * 0.62), r * 0.42, stamped);
            }
            // found once, done and kept on the map: the game's green tick at its lower right
            if done.contains(&i) && !grey {
                Mark::Tick.put(to, (x + r * 0.62, y + r * 0.62), r * 0.42, stamped);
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
        put(to, p.icon, wide, mx - f64::from(icon.width()) * k / 2.0, my - f64::from(icon.height()) * k / 2.0, Shade::of(false, pale));
    }
}

/// What is drawn on a pin.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
enum Mark {
    Up,
    Down,
    Tick,
}

impl Mark {
    /// With its middle there, `r` half as wide: drawn, or (`stamped`) its own small picture at whole pixels, made once and kept.
    fn put(self, to: &mut On, (x, y): P2, r: f64, stamped: bool) {
        let draw = |to: &mut PixmapMut, x: f64, y: f64| if self == Mark::Tick { tick(to, x, y, r) } else { updown(to, x, y, r, self == Mark::Up) };
        if let On::Pixels(to) = to && !stamped {
            return draw(to, x, y);
        }
        static KEPT: Mutex<Vec<((Mark, u32), Arc<Pixmap>)>> = Mutex::new(vec![]);
        // (its edge is a little wider than `r`)
        let (key, half) = ((self, (r * 8.0).round() as u32), (r * 1.4).ceil() + 1.0);
        let mut kept = KEPT.lock().unwrap();
        if !kept.iter().any(|k| k.0 == key) {
            let Some(mut made) = Pixmap::new(half as u32 * 2, half as u32 * 2) else { return };
            draw(&mut made.as_mut(), half, half);
            if kept.len() > 30 {
                kept.clear();
            }
            kept.push((key, Arc::new(made)));
        }
        if let Some((_, p)) = kept.iter().find(|k| k.0 == key) {
            to.put(p.clone(), (x - f64::from(p.width() / 2)).round() as i32, (y - f64::from(p.height() / 2)).round() as i32);
        }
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
    /// Done and kept, with a tick; or picked up and not back yet, grey.
    pub done: bool,
    pub grey: bool,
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
                out.push(Placed { x, y, icon: p.icon, badge: p.badge, level: level(i), done: route.done.contains(&i) && !away(world, &route.done, i), grey: away(world, &route.done, i), on_pin: false });
            }
        }
    }
    for &(page, pin) in &on {
        let (x, y) = place(&world.pins[pin]);
        if near((x, y)) {
            out.push(Placed { x, y, icon: world.pins[page].icon, badge: None, level: level(pin), done: route.done.contains(&page), grey: false, on_pin: true });
        }
    }
    // none about here: the nearest one in the middle, for its size
    if out.is_empty()
        && let Some((_, p)) = world.pins.iter().enumerate().filter(|(i, _)| shows(*i)).min_by(|a, b| {
            let far = |p: &Pin| (f64::from(p.x) - at.0).hypot(f64::from(p.y) - at.1);
            far(a.1).total_cmp(&far(b.1))
        })
    {
        out.push(Placed { x: w as f64 / 2.0, y: h as f64 / 2.0, icon: p.icon, badge: p.badge, level: 0, done: false, grey: false, on_pin: false });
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

/// The map's shape: how much of each pixel is in it. Its quarters are alike, and in a row all is in it from the first pixel
/// that is: only those before it are worked out. (Each pixel was, up to 0.5.19: 17 ms for the largest round map at 4K, 1.3
/// ms now, and that at each step of a corner of it pulled: `pull_cost`.)
fn shape(side: usize, circle: bool) -> Vec<u8> {
    let r = side as f64 / 2.0;
    let corner = if circle { r } else { r * 0.12 };
    let past = |i: usize| ((i as f64 + 0.5 - r).abs() - (r - corner)).max(0.0);
    let half = side.div_ceil(2);
    let mut all = vec![255u8; side * side];
    let (top, _) = all.split_at_mut(half * side);
    for (y, row) in top.chunks_exact_mut(side).enumerate() {
        let dy = past(y);
        for x in 0..half {
            let much = ((corner - past(x).hypot(dy) - 0.5).clamp(0.0, 1.0) * 255.0) as u8;
            if much == 255 {
                break;
            }
            (row[x], row[side - 1 - x]) = (much, much);
        }
    }
    for y in half..side {
        all.copy_within((side - 1 - y) * side..(side - y) * side, y * side);
    }
    all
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
    // a sheet of this look's zoom, north up, and all of the frame on it: whole rows at once
    let most = sheet.side as f64 - side as f64 - 1.01;
    if turn == 0.0 && by == 1.0 && (0.0..=most).contains(&(ox - half)) && (0.0..=most).contains(&(oy - half)) {
        return straight(sheet, side, mask, ox - half, oy - half, out);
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
fn straight(sheet: &Sheet, side: usize, mask: &[u8], x: f64, y: f64, out: &mut [u8]) {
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
        cut(row, mask);
    }
}

/// A row of the map cut to its shape: only the shape's edge needs work of its own.
fn cut(row: &mut [u8], mask: &[u8]) {
    for (p, &m) in row.chunks_exact_mut(4).zip(mask) {
        match m {
            255 => {}
            0 => p.copy_from_slice(&[0; 4]),
            m => p.iter_mut().for_each(|v| *v = (u32::from(*v) * u32::from(m) / 255) as u8),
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
    name_room(route, ui) + if route.room || !route.hint.is_empty() { high(24.0, ui) } else { 0 }
}

/// So many units of the interface in whole pixels, the same for a scale that went through an f32: at 1440p 24 of them were 32
/// px here and 33 there, and the shortcut's line was never drawn (0.5.10 to 0.5.20).
fn high(units: f64, ui: f64) -> usize {
    (units * ui - 1e-3).ceil() as usize
}

fn name_room(route: &Shown, ui: f64) -> usize {
    if route.stops.is_empty() && route.at.is_none() { 0 } else { high(28.0, ui) }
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
    /// The map lies on the game's list of pickups, and Pickup Feed isn't there to read behind it.
    pub covers: bool,
}

/// The mouse on the map: dragged it moves, a corner of it pulled makes it bigger or smaller, and so do Shift and the wheel;
/// the wheel alone zooms. In the game only while the cursor shows (Alt), and everywhere while the page has it unlocked to be
/// placed.
#[derive(Default)]
struct Hand {
    held: Option<Held>,
    /// The mouse as it took hold, and the game's picture then (`client`).
    with: Now,
    taken: (i32, i32, i32, i32),
    /// Where the mouse was told last with what it holds, and the words' room under the map then.
    told: (i32, i32),
    words: i32,
    /// It has not moved since it took hold: a click so far, which changes nothing, whatever comes up under the map.
    still: bool,
    /// Where the mouse was at the last look: the frame and the pointer go by that.
    at: Option<(i32, i32)>,
    /// Changed, and not in the file yet, since.
    changed: Option<Instant>,
    /// What it sets, as it left it at the last look, and as the settings file has it.
    own: Option<Own>,
    file: Option<Own>,
    through: Option<bool>,
    /// It can take hold of the map now: the frame with the four corners shows (`framed`). And what the pointer is to be.
    framed: bool,
    looks: Pointer,
    /// Right-clicked there (screen pixels): the pin under it gets its menu.
    right: Option<(i32, i32)>,
    /// The pin menu shown (screen pixels: left, top, width, height), and a click on it (true) or elsewhere (false).
    popup: Option<(i32, i32, i32, i32)>,
    pick: Option<bool>,
}

/// What the mouse has hold of: the map, so far from its corner, or one of its four corners.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Held {
    Map(i32, i32),
    Corner(Grip),
}

/// The mouse now, and what a hold hangs on: its button is down, Alt is (the game shows the cursor for as long), and Windows
/// tells the map's window whatever it does (layered.rs asks for that as the button goes down).
#[derive(Clone, Copy, Default)]
struct Now {
    /// Where the cursor is, while it shows.
    at: Option<(i32, i32)>,
    button: bool,
    alt: bool,
    ours: bool,
    shift: bool,
}

/// A test's own mouse on the map's window, instead of the player's: how it is now, and what it did since the last turn.
#[cfg(test)]
static PLAYED: Mutex<Option<(usize, Now, Vec<(Mouse, i32, i32)>)>> = Mutex::new(None);

impl Now {
    /// (All that is asked for while no cursor shows is whether one does.)
    fn look(hwnd: usize) -> Now {
        #[cfg(test)]
        if let Some((_, now, _)) = PLAYED.lock().unwrap().as_ref().filter(|p| p.0 == hwnd) {
            return *now;
        }
        // where it is comes first: with Alt still down after that, the game had not put it elsewhere yet
        cursor().map_or(Now::default(), |at| Now { at: Some(at), button: down(if crate::mouse::swapped() { 0x02 } else { 0x01 }), alt: down(0x12), ours: captured(hwnd), shift: down(0x10) })
    }
}

impl Hand {
    /// `spot`: where the map is now, its side and how far the words' room goes on under it, when it shows. `free`: the page
    /// has it unlocked. What changed is in `s` at once and in the file once the hand rests.
    fn step(&mut self, win: &Layered, events: &[(usize, Mouse, i32, i32)], s: &mut Settings, client: (i32, i32, i32, i32), spot: Option<(i32, i32, i32, i32)>, free: bool, save: &dyn Fn(&Change)) {
        self.read(s);
        let now = if spot.is_some() || self.held.is_some() { Now::look(win.hwnd) } else { Now::default() };
        let (through, looks, held) = (self.through, self.looks, self.held.is_some());
        self.take(win.hwnd, &now, events, s, client, spot, free);
        if self.through != through {
            win.click_through(self.through == Some(true));
        }
        if self.looks != looks {
            self.looks.show(win.hwnd);
        }
        // (let go of with the button still down: from now on the window the mouse is on is told what it does)
        if held && self.held.is_none() && now.ours {
            release();
        }
        if let Some(change) = self.done(s) {
            save(&change);
        }
    }

    /// The settings may be the file's again since the last look (main.rs reads it whenever it changed, also when the page
    /// saved something else, or this hand itself a moment ago). What the hand did since stays then: of its own the file is
    /// only news where it says something else than it was known to.
    fn read(&mut self, s: &mut Settings) {
        let now = Own::of(s);
        let (Some(own), Some(file)) = (self.own, &mut self.file) else {
            self.file = Some(now);
            return;
        };
        fn stays<T: PartialEq + Copy>(now: T, own: T, file: &mut T) -> bool {
            let old = now == *file;
            if now != own {
                *file = now;
            }
            now != own && old
        }
        if stays(now.place, own.place, &mut file.place) {
            (s.x, s.y) = own.place.unzip();
        }
        if stays(now.zoom, own.zoom, &mut file.zoom) {
            s.zoom = own.zoom;
        }
        if stays(now.size, own.size, &mut file.size) {
            s.size = own.size;
        }
    }

    /// The look is over: what is to go into the file, once the hand has rested.
    fn done(&mut self, s: &Settings) -> Option<Change> {
        let now = Own::of(s);
        self.own = Some(now);
        if self.held.is_some() || self.changed.is_none_or(|t| t.elapsed() <= Duration::from_millis(400)) {
            return None;
        }
        self.changed = None;
        self.file.replace(now).map(|was| Change { was, now })
    }

    /// All that `step` does but ask Windows and tell it.
    fn take(&mut self, hwnd: usize, now: &Now, events: &[(usize, Mouse, i32, i32)], s: &mut Settings, client: (i32, i32, i32, i32), spot: Option<(i32, i32, i32, i32)>, free: bool) {
        // locked (settings): the mouse always goes through to the game
        let spot = spot.filter(|_| free || !s.locked);
        // The map gone or locked, the cursor gone, Alt let go: the map is let go of, and that before what the mouse did is
        // looked at. With Alt up the game puts the cursor in the middle of its window, and the map would go there with it.
        // And so where the game's picture is another than the hold was taken in: a corner is held in pixels of that one.
        if spot.is_none() || now.at.is_none() || self.with.alt && !now.alt || self.taken != client {
            self.held = None;
        }
        for &(on, what, x, y) in events {
            let (true, Some(spot)) = (on == hwnd, spot) else { continue };
            match what {
                // the pin menu open: a click on it chooses, one anywhere else closes it
                Mouse::Down | Mouse::Double if self.popup.is_some() => {
                    let (px, py, pw, ph) = self.popup.unwrap();
                    self.pick = Some((px..px + pw).contains(&x) && (py..py + ph).contains(&y));
                }
                // The second of two quick presses is told as a double click, for which the window doesn't ask for the mouse
                // (layered.rs). Where Windows doesn't say either that the button is down (a game run as administrator), nobody
                // would tell when it is let go beside the map: not taken hold of then.
                Mouse::Double if !now.button && !now.ours => {}
                Mouse::Down | Mouse::Double => {
                    // the map as it is by now: another event of this look may have moved it from where it was shown last
                    let side = side_of(s, client);
                    let at = place_of(s, client, side, side + spot.3 as usize);
                    let map = (at.0, at.1, side as i32, spot.3);
                    // Windows says where the mouse is when it is asked, up to a look after the press. What is taken hold of is
                    // what the pointer said until then: a mouse on its way was still at the corner, or not there yet. (One that
                    // is far from there was put here, by a pen or a program.)
                    let far = 2 * near(side, ui_of(client)) as i32;
                    let saw = self.at.filter(|p| map == spot && on_map(map, client, *p) && (p.0 - x).abs() <= far && (p.1 - y).abs() <= far);
                    self.held = Some(Grip::at(map, client, saw.unwrap_or((x, y))).map_or(Held::Map(x - at.0, y - at.1), |g| Held::Corner(Grip { from: (x, y), ..g })));
                    (self.with, self.taken, self.still, self.told, self.words) = (*now, client, true, (x, y), spot.3);
                }
                Mouse::Move => self.follow(s, client, spot.3, (x, y)),
                Mouse::Up => self.held = None,
                // (a corner in the hand: no menu on a map that changes under it, and no second way to resize it)
                Mouse::Right if s.menu && self.grip().is_none() => self.right = Some((x, y)),
                Mouse::WheelUp | Mouse::WheelDown if !now.shift || self.grip().is_none() => {
                    let up = what == Mouse::WheelUp;
                    if now.shift {
                        resize(s, client, up);
                        // (a map in the hand grew about its middle, and its corner is elsewhere)
                        self.anew(s, client, spot.3);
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
        // The game is in front, not the map's window: what the mouse does beside it (a corner is pulled out there) Windows
        // may not tell. So where it is now counts too, and so does a button that is up, or another window that has the mouse.
        let here = spot.zip(now.at);
        if self.with.button && !now.button || self.with.ours && !now.ours {
            self.held = None;
        } else if let Some((spot, at)) = here {
            // (with a game run as administrator nobody says whether the button is still down: the mouse is where it was told
            // last then, and what it holds goes only by the words under the map)
            self.follow(s, client, spot.3, if now.button { at } else { self.told });
        }
        self.at = here.map(|(_, at)| at);
        let on = here.filter(|(spot, at)| on_map(*spot, client, *at));
        self.through = Some(self.held.is_none() && on.is_none());
        self.framed = spot.is_some() && (free || self.held.is_some() || on.is_some());
        self.looks = match (self.held, on) {
            (Some(Held::Corner(g)), _) => g.looks(),
            (None, Some((spot, at))) if self.popup.is_none() => Grip::at(spot, client, at).map_or(Pointer::Plain, |g| g.looks()),
            _ => Pointer::Plain,
        };
    }

    /// The mouse is there now, with what it holds (`words`: their room under the map).
    fn follow(&mut self, s: &mut Settings, client: (i32, i32, i32, i32), words: i32, (x, y): (i32, i32)) {
        if self.held.is_none() || self.still && self.told == (x, y) {
            return;
        }
        // Other words may have moved the map since the mouse was told last, and it goes on from where it is shown. (Not so with
        // a corner that was pulled: what it has set, it goes on setting, and `Grip::over` has the words.)
        if std::mem::take(&mut self.still) || self.words != words && self.grip().is_none() {
            self.anew(s, client, words);
        }
        self.told = (x, y);
        let changed = match self.held {
            // (At the picture's foot the words push the map up, as high as it can be with them. While it is shown there, the
            // place it has without them only goes further down: a click that shakes doesn't lose it the foot.)
            Some(Held::Map(hx, hy)) => {
                let (side, to) = (side_of(s, client), (x - hx, y - hy));
                let down = |high: usize| place_of(s, client, side, high).1;
                let pushed = down(side + words as usize);
                let to = (to.0, if to.1 >= pushed && pushed < down(side) { to.1.max(down(side)) } else { to.1 });
                drag(s, client, to)
            }
            Some(Held::Corner(g)) => pull(s, client, &g.over(words, client), (x, y)),
            None => false,
        };
        if changed {
            self.changed = Some(Instant::now());
        }
    }

    /// What it holds it holds from now on as the map is shown now, the mouse where it was told last.
    fn anew(&mut self, s: &Settings, client: (i32, i32, i32, i32), words: i32) {
        let (side, (x, y)) = (side_of(s, client), self.told);
        let at = place_of(s, client, side, side + words as usize);
        self.words = words;
        self.held = self.held.map(|held| match held {
            Held::Map(..) => Held::Map(x - at.0, y - at.1),
            Held::Corner(g) => Held::Corner(Grip::of((at.0, at.1, side as i32, words), client, (g.right, g.under), (x, y))),
        });
    }

    /// The corner of the map in the hand.
    fn grip(&self) -> Option<Grip> {
        match self.held {
            Some(Held::Corner(g)) => Some(g),
            _ => None,
        }
    }

    /// The window that shows the map there (left, top, width, height): as large as the map; with a corner of it in the hand,
    /// as large as it can get. So the mouse is still on it, and has its double arrow, when it is ahead of the corner
    /// (`cover`). And from step to step only the map in it changes: another size costs Windows 4 ms at 4K each time
    /// (`pull_cost`), and the graphics card's window (`Face`) is moved first and shows its new picture after, so that with a
    /// corner at the left or the top pulled the map would jump back and forth between the two.
    fn room(&self, at: (i32, i32, i32, i32)) -> (i32, i32, i32, i32) {
        self.grip().map(|g| g.over(at.3 - at.2, self.taken).room(at.3 - at.2)).filter(|r| r.0 <= at.0 && r.1 <= at.1 && at.0 + at.2 <= r.0 + r.2 && at.1 + at.3 <= r.1 + r.3).unwrap_or(at)
    }

    /// A window gets the mouse only where its picture has some cover: the map's is given it for its own window (as strong as
    /// that is, `strength`) wherever the mouse can take hold of it. With a corner in the hand all of that window has it, the
    /// room round the map too: this much (`Surface::show`).
    fn cover(&self, out: &mut [u8], mask: &[u8], side: usize, ui: f64, strength: i32) -> u8 {
        let least = faintest(strength);
        if self.grip().is_some() {
            return least;
        }
        if self.framed {
            solid(out, mask, side, ui, least);
        }
        0
    }
}

/// A corner of the map that the mouse has hold of. As with a window the opposite corner stays where it is; the map keeps its
/// shape and is as large as the mouse is far from there.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Grip {
    /// Where the opposite corner is on the screen, and whether the one held is right of it and under it.
    stays: (i32, i32),
    right: bool,
    under: bool,
    /// Where the mouse took hold, and the map's side then.
    from: (i32, i32),
    side: i32,
    /// No larger than this: the largest there is, or as far as the game's picture goes.
    most: i32,
}

impl Grip {
    /// The corner the mouse is at, on a map that lies there (`Hand::step`).
    fn at(map: (i32, i32, i32, i32), client: (i32, i32, i32, i32), (mx, my): (i32, i32)) -> Option<Grip> {
        let (x, y, side, _) = map;
        let near = near(side as usize, ui_of(client)) as i32;
        let end = |v: i32| if (-near..near).contains(&v) { Some(false) } else { (side - near..side + near).contains(&v).then_some(true) };
        Some(Grip::of(map, client, (end(mx - x)?, end(my - y)?), (mx, my)))
    }

    /// This corner of it, right or left and under or over, taken hold of with the mouse there.
    fn of((x, y, side, words): (i32, i32, i32, i32), client: (i32, i32, i32, i32), (right, under): (bool, bool), from: (i32, i32)) -> Grip {
        let stays = (if right { x } else { x + side }, if under { y } else { y + side });
        let across = if right { client.0 + client.2 - stays.0 } else { stays.0 - client.0 };
        // (the words under the map keep their room: they would push it up, and with it the corner that stays)
        let down = if under { client.1 + client.3 - words - stays.1 } else { stays.1 - client.1 };
        Grip { stays, right, under, from, side, most: across.min(down).min(side_at(SIZES.1, client) as i32).max(side) }
    }

    /// Where on the screen the map lies with a side this long.
    fn place(&self, side: i32) -> (i32, i32) {
        (self.stays.0 - if self.right { 0 } else { side }, self.stays.1 - if self.under { 0 } else { side })
    }

    /// All of the screen that the map can take up while this corner is held (left, top, width, height), `words` under it.
    fn room(&self, words: i32) -> (i32, i32, i32, i32) {
        let (x, y) = self.place(self.most);
        (x, y, self.most, self.most + words)
    }

    /// The same with so much room for the words under the map: they may have come, or got longer, since it was taken, and
    /// would push it up, and with it the corner that stays. It is no larger than they leave room for.
    fn over(self, words: i32, client: (i32, i32, i32, i32)) -> Grip {
        let down = client.1 + client.3 - words - self.stays.1;
        Grip { most: if self.under { self.most.min(down) } else { self.most }, ..self }
    }

    fn looks(&self) -> Pointer {
        if self.right == self.under { Pointer::Falls } else { Pointer::Rises }
    }
}

/// This many pixels from a corner of the map, on it and beside it, the mouse is at that corner: fewer on a small map, most of
/// which is still for moving it.
fn near(side: usize, ui: f64) -> usize {
    (22.0 * ui).max(14.0).min(side as f64 * 0.3) as usize
}

/// Whether the mouse is on a map that lies there (`Hand::step`): on its square, or at a lower corner of it in the words' room
/// (the window ends with the map everywhere else).
fn on_map(spot: (i32, i32, i32, i32), client: (i32, i32, i32, i32), at: (i32, i32)) -> bool {
    let (x, y, side, words) = spot;
    (x..x + side).contains(&at.0) && ((y..y + side).contains(&at.1) || (y + side..y + side + words).contains(&at.1) && Grip::at(spot, client, at).is_some())
}

/// What the mouse's pointer looks like on the map: Windows' arrow, or at a corner the double arrow a window has there, which
/// falls to the right or rises.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Pointer {
    #[default]
    Plain,
    Falls,
    Rises,
}

impl Pointer {
    /// The map's window has it from now on. What its messages do is aLogs' (layered.rs): at every move of the mouse they give
    /// it the pointer of the window's class. So the class gets this one, and the mouse too, for it may stand.
    fn show(self, hwnd: usize) {
        #[cfg(windows)]
        unsafe {
            use windows_sys::Win32::UI::WindowsAndMessaging::{GCLP_HCURSOR, IDC_ARROW, IDC_SIZENESW, IDC_SIZENWSE, LoadCursorW, SetClassLongPtrW, SetCursor};
            let cursor = LoadCursorW(std::ptr::null_mut(), match self { Pointer::Plain => IDC_ARROW, Pointer::Falls => IDC_SIZENWSE, Pointer::Rises => IDC_SIZENESW });
            SetClassLongPtrW(hwnd as windows_sys::Win32::Foundation::HWND, GCLP_HCURSOR, cursor as isize);
            SetCursor(cursor);
        }
        #[cfg(not(windows))]
        let _ = hwnd;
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

/// How large the game's interface is in a picture at `client` of the screen (1 at 1080p).
fn ui_of(client: (i32, i32, i32, i32)) -> f64 {
    ui_scale(client.2.max(1) as usize, client.3.max(1) as usize)
}

/// The map's side on the screen, in pixels.
fn side_of(s: &Settings, client: (i32, i32, i32, i32)) -> usize {
    side_at(s.size, client)
}

/// The same for a map of this size (`Settings::size`).
fn side_at(size: f64, client: (i32, i32, i32, i32)) -> usize {
    (size * ui_of(client)).round().clamp(80.0, 1600.0) as usize
}

/// The map's corner, from the picture's: where the player put it, in percent of the room it leaves in the picture; else
/// where it starts (`START`), in percent of the room it leaves in the game's interface. That is a 16:9 box as large as
/// the picture has room for (`ui_scale`), at the picture's lower left corner: what the game says there hangs at that
/// corner on a wider or a taller picture too, and the map starts at the same place to it on them all.
fn corner(s: &Settings, client: (i32, i32, i32, i32), side: usize) -> P2 {
    let share = |percent: f64, all: f64| percent / 100.0 * (all - side as f64).max(0.0);
    let Some((x, y)) = s.x.zip(s.y) else {
        let ui = ui_of(client);
        return (share(START.0, 1920.0 * ui), f64::from(client.3) - 1080.0 * ui + share(START.1, 1080.0 * ui));
    };
    (share(x, client.2.into()), share(y, client.3.into()))
}

/// Where the map goes on the screen, `high` with the words' room under it.
fn place_of(s: &Settings, client: (i32, i32, i32, i32), side: usize, high: usize) -> (i32, i32) {
    let (x, y) = corner(s, client, side);
    (client.0 + x.round() as i32, client.1 + (y.round() as i32).min((client.3 - high as i32).max(0)))
}

/// Whether the map there on the screen lies on the game's list of pickups.
fn on_the_list(client: (i32, i32, i32, i32), map: (i32, i32, i32, i32)) -> bool {
    let list = crate::rows::words_part((client.2, client.3));
    let (x, y) = (map.0 - client.0, map.1 - client.1);
    x < list.0 + list.2 && list.0 < x + map.2 && y < list.1 + list.3 && list.1 < y + map.3
}

/// Whether the map's place, where the player has it now, is on that list, with both of them in use.
fn in_the_way(s: &Settings, client: (i32, i32, i32, i32), words: usize) -> bool {
    let side = side_of(s, client);
    let (x, y) = place_of(s, client, side, side + words);
    s.show && s.listed && on_the_list(client, (x, y, side as i32, (side + words) as i32))
}

/// The line of a pin's menu. One that nothing gives its colour back by itself says so.
fn menu_words(world: &World, i: usize, done: bool) -> String {
    let p = &world.pins[i];
    let (name, what) = (&world.kinds[p.kind].name, p.done_word());
    match done {
        false => format!("{name}: mark as {what}"),
        true if p.unsure() && p.when.is_empty() && crate::prompt::says(world, i).is_none() => format!("{name}: mark as not {what} (grey until you do)"),
        true => format!("{name}: mark as not {what}"),
    }
}

/// The map dragged until its corner is `to` on the screen: that is the player's place for it from then on. False: it is
/// there already. (Windows tells of moves of a mouse that stands, too: a click on the map doesn't take it from where it
/// starts.)
fn drag(s: &mut Settings, client: (i32, i32, i32, i32), to: (i32, i32)) -> bool {
    let side = side_of(s, client);
    if to == place_of(s, client, side, side) {
        return false;
    }
    put(s, client, (f64::from(to.0 - client.0), f64::from(to.1 - client.1)));
    true
}

/// The map's corner so far from the picture's, as large as the map is now: the player's place for it. In percent of the room it
/// leaves, to the thousandth the file keeps (settings::keep_hand): read back from there a moment later it is the same one.
fn put(s: &mut Settings, client: (i32, i32, i32, i32), to: P2) {
    let side = side_of(s, client) as f64;
    let share = |at: f64, all: i32| Some(((at / (f64::from(all) - side).max(1.0) * 100.0).clamp(0.0, 100.0) * 1000.0).round() / 1000.0);
    (s.x, s.y) = (share(to.0, client.2), share(to.1, client.3));
}

/// A corner of the map pulled, the mouse there now: the map's side is longer or shorter by as much as the mouse went along
/// the line between the two corners since it took hold, and the other corner stays where it is: the player's place for it
/// from then on. False: the map is that large already.
fn pull(s: &mut Settings, client: (i32, i32, i32, i32), g: &Grip, (x, y): (i32, i32)) -> bool {
    let out = |to: i32, from: i32, on: bool| if on { to - from } else { from - to };
    let went = f64::from(out(x, g.from.0, g.right) + out(y, g.from.1, g.under)) / 2.0;
    let side = (g.side + went.round() as i32).min(g.most).max(side_at(SIZES.0, client) as i32);
    if side == side_of(s, client) as i32 {
        return false;
    }
    // (to the tenth the file keeps)
    s.size = ((f64::from(side) / ui_of(client) * 10.0).round() / 10.0).clamp(SIZES.0, SIZES.1);
    let (x, y) = g.place(side);
    put(s, client, (f64::from(x - client.0), f64::from(y - client.1)));
    true
}

/// Shift and the wheel: the map a step bigger or smaller about its middle, from where it stands, and that is the player's
/// place for it from then on. As large or small as it gets, it stays where it is.
fn resize(s: &mut Settings, client: (i32, i32, i32, i32), up: bool) {
    // (its side by its size now, not by the frame shown last: the wheel may turn twice before the next one)
    let was = side_of(s, client);
    let at = corner(s, client, was);
    s.size = (s.size + if up { 20.0 } else { -20.0 }).clamp(SIZES.0, SIZES.1);
    let now = side_of(s, client);
    if now != was {
        let grown = (now as f64 - was as f64) / 2.0;
        put(s, client, (at.0 - grown, at.1 - grown));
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

/// Whether Windows tells this window of ours whatever the mouse does, wherever it is.
fn captured(hwnd: usize) -> bool {
    #[cfg(windows)]
    unsafe {
        return windows_sys::Win32::UI::Input::KeyboardAndMouse::GetCapture() as usize == hwnd;
    }
    #[cfg(not(windows))]
    {
        let _ = hwnd;
        false
    }
}

/// And no longer: only the window the mouse is on.
fn release() {
    #[cfg(windows)]
    unsafe {
        windows_sys::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture();
    }
}

/// The frame while the mouse can take hold of the map: a thin line round its square, a round map's too, and a mark at each
/// corner, where it can be pulled larger and smaller.
fn framed(out: &mut [u8], side: usize, ui: f64) {
    let px = |v: f64, least: f64| (v * ui).round().max(least) as usize;
    let (thin, thick, long) = (px(0.9, 1.0), px(2.8, 3.0), px(17.6, 12.0).min(side / 3));
    let mut fill = |(x0, x1): (usize, usize), (y0, y1): (usize, usize), percent: u32| {
        for row in out.chunks_exact_mut(side * 4).take(y1).skip(y0) {
            for p in row[x0 * 4..x1 * 4].chunks_exact_mut(4) {
                p.iter_mut().zip([98, 217, 179, 255]).for_each(|(v, own)| *v = ((own * percent + u32::from(*v) * (100 - percent) + 50) / 100) as u8);
            }
        }
    };
    let far = side - thin;
    for (x, y) in [((0, side), (0, thin)), ((0, side), (far, side)), ((0, thin), (thin, far)), ((far, side), (thin, far))] {
        fill(x, y, 70);
    }
    let ends = |long: usize| [(0, long), (side - long, side)];
    for (x_long, x_thick) in ends(long).into_iter().zip(ends(thick)) {
        for (y_long, y_thick) in ends(long).into_iter().zip(ends(thick)) {
            fill(x_long, y_thick, 100);
            fill(x_thick, y_long, 100);
        }
    }
}

/// While the frame shows, the mouse can take hold of all that is in it, and of the lower corners from under it (`on_map`):
/// the picture is no fainter than this where the map's shape leaves it empty, and in the words' room as far as a corner goes.
fn solid(out: &mut [u8], mask: &[u8], side: usize, ui: f64, least: u8) {
    let ends = |row: &mut [u8], n: usize| (0..n).chain(side - n..side).for_each(|x| row[x * 4 + 3] = row[x * 4 + 3].max(least));
    let (map, under) = out.split_at_mut(side * side * 4);
    for (row, mask) in map.chunks_exact_mut(side * 4).zip(mask.chunks_exact(side)) {
        // (a row of the shape is full from its first full pixel to the one as far from the row's end: `shape`)
        ends(row, mask.iter().position(|m| *m == 255).unwrap_or(side.div_ceil(2)));
    }
    under.chunks_exact_mut(side * 4).take(near(side, ui)).for_each(|row| ends(row, near(side, ui)));
}

/// The faintest picture that gets a window as strong as this (`strength`) the mouse: one step of 255 once both are taken
/// together (half of one is enough, `the_window_gets_the_mouse_all_over_the_frame`). Nobody sees it.
fn faintest(strength: i32) -> u8 {
    (255.0 / f64::from(strength.clamp(1, 255))).ceil() as u8
}

/// The map to place by hand where there is none to show (no world yet, or aLogs in front): its shape, with the words.
fn example(s: &Settings, side: usize, mask: &[u8], ui: f32, out: &mut [u8]) {
    let (every, ground, line) = (side / 6, [44, 68, 58, 255], [62, 92, 78, 255]);
    let row = |across: bool| (0..side).flat_map(|x| if across || x % every < 2 { line } else { ground }).collect::<Vec<u8>>();
    let (across, down) = (row(true), row(false));
    for (y, (to, mask)) in out.chunks_exact_mut(side * 4).zip(mask.chunks_exact(side)).enumerate() {
        to.copy_from_slice(if y % every < 2 { &across } else { &down });
        cut(to, mask);
    }
    if let Some(mut to) = PixmapMut::from_bytes(out, side as u32, side as u32) {
        let look = Look { scene: 0, side, scale: 1.0, pin: 0.0, settings: s.clone(), route: 0, marks: 0, party: false };
        marks(&mut to, &look, ui, 0.0, Some(0.0), None);
    }
    let (top, high, lines, size) = lines(side, ui);
    for (i, words) in SAYS.into_iter().take(lines).enumerate() {
        let top = top + i * high;
        if let Some(mut to) = PixmapMut::from_bytes(&mut out[top * side * 4..(top + high) * side * 4], side as u32, high as u32) {
            label(&mut to, ui, size, words);
        }
    }
}

/// What the example says can be done with it, what matters most first.
const SAYS: [&str; 4] = ["Drag to move", "Pull a corner: size", "Scroll: zoom", "Shift + scroll: size"];

/// Where those lines go under the arrow: from there on, so high each, and so many, their words this large (at 1080p). On a
/// small map they are closer together and smaller, and those that have no room are left out.
fn lines(side: usize, ui: f32) -> (usize, usize, usize, f64) {
    let room = side as f32 * 0.35;
    let lines = ((room / (17.0 * ui).max(13.0)) as usize).clamp(1, SAYS.len());
    let high = (room / lines as f32).min(26.0 * ui) as usize;
    (side * 62 / 100, high, lines, f64::from((high as f32 * 0.68 / ui).min(side as f32 * 0.11 / ui).min(15.0)))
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
    /// The map is seen in its own window as this one comes; and since when it is seen in both.
    comes: bool,
    both: Option<Instant>,
    /// The one before, which goes: the map is still seen in it until its own window has shown it for a moment, since then.
    goes: Option<(crate::card::Window, Option<Instant>)>,
    /// Where the window is with the last frame asked for, and where in it the map.
    lies: Option<((i32, i32), (usize, usize))>,
    /// (none: the map's own window is to get the next picture too)
    under: Option<(i32, i32, i32, i32)>,
}

struct Frame {
    rgba: Vec<u8>,
    size: (usize, usize),
    /// Where in it the map is (left, top, right, bottom); there is nothing beside it.
    map: [usize; 4],
    jumps: bool,
}

impl Frame {
    /// The map's picture there on the screen, this strong, for a window that is as large as `room`.
    fn of(out: &[u8], at: (i32, i32, i32, i32), room: (i32, i32, i32, i32), opacity: f64) -> Frame {
        let by = (opacity.clamp(0.0, 1.0) * 256.0) as u16;
        let (x, y, side, size) = ((at.0 - room.0) as usize, (at.1 - room.1) as usize, at.2 as usize, (room.2 as usize, room.3 as usize));
        let mut rgba = vec![0u8; size.0 * size.1 * 4];
        for (to, from) in rgba.chunks_exact_mut(size.0 * 4).skip(y).zip(out.chunks_exact(side * 4)) {
            to[x * 4..(x + side) * 4].iter_mut().zip(from).for_each(|(to, v)| *to = (u16::from(*v) * by >> 8) as u8);
        }
        Frame { rgba, size, map: [x, y, x + side, y + at.3 as usize], jumps: false }
    }
}

impl crate::card::Picture for Frame {
    fn bits(self: Box<Self>) -> crate::keyed::Bits {
        crate::keyed::ready_in(&self.rgba, self.size.0, self.size.1, &[self.map])
    }

    fn hand(self: Box<Self>, to: crate::card::Take) {
        to(&self.rgba, self.size.0, self.size.1, &[self.map]);
    }

    fn in_front(&self) -> bool {
        false
    }

    fn jumps(&self) -> bool {
        self.jumps
    }
}

/// So long the map is seen in both windows as it goes from one to the other. Windows shows a window's new picture with the next
/// frame of the screen, or the one after: with the old window gone at once there was no map in between.
const BOTH: Duration = Duration::from_millis(40);

impl Face {
    /// Whether the map is to be shown in it.
    fn ready(&mut self, wanted: bool) -> bool {
        self.goes.take_if(|g| g.1.is_some_and(|since| since.elapsed() >= BOTH));
        if !wanted {
            if let Some(w) = self.win.take() {
                crate::proof::line("the map is drawn in its own window again");
                self.goes = self.seen.then_some((w, None));
            }
            (self.no, self.asked, self.seen, self.both, self.under) = (None, false, false, None, None);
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
        (self.win, self.no, self.asked, self.seen, self.both, self.under) = (None, Some((Instant::now(), 1)), false, false, None, None);
    }

    /// The map's own window may be faint: the map is seen in this one, and if it was in its own until now, for long enough.
    fn alone(&self) -> bool {
        self.seen && self.both.is_none_or(|since| since.elapsed() >= BOTH)
    }

    /// The map's own window shows it: for all to see, unless it is seen in this one.
    fn own(&mut self) {
        self.comes |= !self.seen;
        if let Some(g) = &mut self.goes {
            g.1.get_or_insert_with(Instant::now);
        }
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
            if !self.asked && !self.seen {
                self.seen = true;
                self.both = std::mem::take(&mut self.comes).then(Instant::now);
            }
        }
        self.asked
    }

    /// The map's picture there on the screen, in a window as large as `room` (`Hand::room`).
    fn show(&mut self, out: &[u8], at: (i32, i32, i32, i32), room: (i32, i32, i32, i32), opacity: f64) {
        let Some(w) = &self.win else { return };
        let mut frame = Frame::of(out, at, room, opacity);
        let lies = ((room.0, room.1), (frame.map[0], frame.map[1]));
        frame.jumps = self.seen && self.lies.is_some_and(|was| was.0 != lies.0 && was.1 != lies.1);
        self.lies = Some(lies);
        w.draw(Box::new(frame), room);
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
        (self.asked, self.seen, self.comes, self.both, self.goes, self.under) = (false, false, false, None, None, None);
    }
}

/// What the plug-in Pickup Feed (it copies the game's loot messages) holds for as long as it runs. That it exists is all
/// it says; Windows takes it away when that program ends, however it ends. (In tests one of their own: the real one may be
/// running on this PC, and so may the tests of another copy.)
fn feed() -> String {
    let own = if cfg!(test) { format!(".InTests{}", std::process::id()) } else { String::new() };
    format!("Local\\AniiLogs.PickupFeed.Running{own}")
}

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

pub fn run(sh: Arc<Shared>, settings: Arc<Mutex<Settings>>, route: Arc<Mutex<Shown>>, drawn: Arc<Mutex<Drawn>>, save: impl Fn(&Change)) {
    let Some(win) = Layered::new() else { return };
    let _ = DRAWING.set(std::thread::current());
    win.click_through(true);
    let mut hand = Hand::default();
    let mut placing = false;
    let mut excluded = None;
    // whether that worked: Windows 10 keeps no window like this one out of copies
    let mut unseen = false;
    // since when the map lies on the game's list of pickups in aLogs' copy of the screen, and whether the log has it
    let mut on_list: Option<(Instant, bool)> = None;
    // the map is in that list's way where the player has it, for the page: also while the game is behind (`in_the_way`)
    let mut covers = false;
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
    // where the map was last shown, and its side
    let mut spot = (0, 0);
    let mut size = 0;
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
        #[cfg(test)]
        corner_tests::turned((!parked).then_some(alpha), face.both);
        did = "drawing: nothing shown";
        layered::pump();
        let events = layered::take_events();
        #[cfg(test)]
        let events = corner_tests::played(win.hwnd, events);
        let now = Instant::now();
        let dt = now.duration_since(last).as_secs_f64().min(0.1);
        last = now;
        if since.elapsed() >= Duration::from_secs(1) {
            let t = since.elapsed().as_secs_f64();
            let ms = if frames == 0 { 0.0 } else { (spent.as_secs_f64() * 100_000.0 / f64::from(frames)).round() / 100.0 };
            *drawn.lock().unwrap() = Drawn { fps: (f64::from(frames) / t).round() as u32, ms, shown: !parked, covers };
            (since, frames, spent) = (now, 0, Duration::ZERO);
        }
        let (window, unlocked) = (*sh.window.lock().unwrap(), sh.placing.load(Ordering::Relaxed));
        let had = (hand.framed, hand.grip().is_some());
        // (the words' room as it is in this frame: words that come up under a corner in the hand don't push the map up first)
        let words = window.filter(|_| !placing).map_or(0, |client| strip(&route.lock().unwrap(), ui_of(client)) as i32);
        // (in one: the file read in between by the main loop would be seen for a frame, `Hand::read`)
        let s = {
            let mut s = settings.lock().unwrap();
            hand.step(&win, &events, &mut s, window.unwrap_or_default(), window.filter(|_| !parked).map(|_| (spot.0, spot.1, size, words)), unlocked, &save);
            s.clone()
        };
        // the frame comes or goes, or a corner is taken hold of or let go of: drawn anew, in both windows
        let other = (hand.framed, hand.grip().is_some()) != had;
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
            unseen = win.hide_from_capture(hide) && hide;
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
            (looked, feeding) = (Some(now), feed_runs(&feed()));
            covers = copied && !unseen && !feeding && window.is_some_and(|client| in_the_way(&s, client, words as usize));
        }
        let face_on = face.ready(feeding && s.show && copied);
        if face_on != faced {
            (faced, moved, alpha) = (face_on, true, -1);
        }
        if other {
            (moved, face.under) = (true, None);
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
            // (the pin menu goes with the map it is on: the mouse on the example clicks nothing of it, it has the map)
            (popup, hand.popup, hand.pick, hand.right) = (None, None, None, None);
            if let (true, Some(client)) = (unlocked, window) {
                let (ui, side) = (ui_scale(client.2.max(1) as usize, client.3.max(1) as usize), side_of(&s, client));
                let circle = s.shape != "square";
                let (x, y) = place_of(&s, client, side, side);
                let new = (mask.0, mask.1) != (side, circle);
                if new {
                    mask = (side, circle, shape(side, circle));
                }
                if new || other || parked || !placing || spot != (x, y) {
                    out.clear();
                    out.resize(side * side * 4, 0);
                    example(&s, side, &mask.2, ui as f32, &mut out);
                    framed(&mut out, side, ui);
                    face.park();
                    let place = (x, y, side as i32, side as i32);
                    let cover = hand.cover(&mut out, &mask.2, side, ui, 235);
                    surface.show(win.hwnd, &out, place, hand.room(place), cover, 235);
                    face.own();
                    (alpha, parked, placing, spot, size) = (235, false, true, (x, y), side as i32);
                }
                // (moved or resized: as often as the map is drawn, with the screen's own frames)
                if hand.held.is_some() {
                    pace.wait(crate::perf::frames(s.fps));
                } else {
                    std::thread::sleep(Duration::from_millis(10));
                }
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
            && (made.holds(&look, at) || !sheet.as_ref().is_some_and(|h| h.holds(&look, at)))
        {
            sheet = Some(made);
            moved = true;
        }
        // the wheel turned (closer, further, bigger, smaller): shown in this frame, from the sheet there is
        if drew != Some((look.side, look.scale)) {
            moved = true;
            // (a line of the log for a turn of the wheel, not for every step of a corner pulled)
            if drew.is_some() && hand.grip().is_none() {
                turned.get_or_insert(now);
            }
        }
        if let Some(since) = turned.filter(|_| sheet.as_ref().is_some_and(|h| h.holds(&look, at))) {
            turned = None;
            crate::proof::line(&format!("the map's zoom or size changed (zoom {:.2}, {} px): shown in the same frame, sharp {} ms later", s.zoom, look.side, since.elapsed().as_millis()));
        }
        // (a corner in the hand: one large enough for all that the map can be pulled to, begun as it is taken hold of)
        let wanted = Look { side: hand.grip().map_or(0, |g| g.most as usize).max(look.side), ..look.clone() };
        if !sheet.as_ref().is_some_and(|h| h.holds(&wanted, at)) && making.is_none() {
            let (world, look) = (world.clone(), wanted);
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
                if mask.1 != circle {
                    face.under = None;
                }
                mask = (look.side, circle, shape(look.side, circle));
                moved = true;
            }
            // the words' room hangs under the map: the map itself stays where it is, unless it would push them off
            let high = look.side + strip(&way, ui_scale(client.2.max(1) as usize, client.3.max(1) as usize));
            let (x, y) = place_of(&s, client, look.side, high);
            if copied && !unseen && !face_on && on_the_list(client, (x, y, look.side as i32, high as i32)) {
                let (since, said) = on_list.get_or_insert((now, false));
                // (not while the other window for it is still being made)
                if since.elapsed() > Duration::from_secs(5) && !std::mem::replace(said, true) {
                    crate::proof::line("loot: the map lies on the game's list of pickups, in aLogs' copy of the screen too: what it covers isn't read (it is with Pickup Feed on, or with the map elsewhere)");
                }
            } else if on_list.take().is_some_and(|l| l.1) {
                crate::proof::line("loot: the map is off the game's list of pickups, or behind it can be read now");
            }
            // the pin menu: opened by a right-click on a pin, chosen by a click on it, gone by one anywhere else
            let ui = ui_scale(client.2.max(1) as usize, client.3.max(1) as usize);
            if let Some((cx, cy)) = hand.right.take() {
                let turn = if look.settings.turn { glide.camera.or(glide.heading).unwrap_or(0.0) } else { 0.0 };
                popup = pin_under(world, &look, &way, at, turn, (f64::from(cx - spot.0), f64::from(cy - spot.1))).map(|i| {
                    let p = &world.pins[i];
                    let done = way.done.contains(&i);
                    let words = menu_words(world, i, done);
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
                if hand.framed {
                    framed(&mut out, look.side, ui);
                }
                if let (Some(m), Some(mut to)) = (&popup, PixmapMut::from_bytes(&mut out, look.side as u32, high as u32)) {
                    m.draw(&mut to, ui as f32);
                }
                if let Some(file) = shots.1.take() {
                    shot(&file, (&out, look.side, high), (x, y), "");
                }
                // through one kept bitmap (surface.rs), not a new one a frame
                let place = (x, y, look.side as i32, high as i32);
                let room = hand.room(place);
                // (the window copies leave out first: the map's own turns faint only once the map is seen there)
                if face_on {
                    face.show(&out, place, room, s.opacity);
                }
                // (with the map in the other window its own is there for the mouse only: drawn again when it is to be elsewhere)
                if !face_on || face.under != Some(room) {
                    alpha = strength(face_on && face.alone(), s.opacity);
                    let cover = hand.cover(&mut out, &mask.2, look.side, ui, alpha);
                    surface.show(win.hwnd, &out, place, room, cover, alpha as u8);
                    face.own();
                    face.under = face_on.then_some(room);
                }
                if parked {
                    crate::proof::line(&format!("the map is shown: {} at zoom {:.2}, {} px, at {x},{y} of the screen", world.region.name, s.zoom, look.side));
                }
                if let Some(file) = &mut small {
                    use std::io::Write;
                    let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis());
                    let _ = writeln!(file, "{ms},{:.3},{},{:.2},{:.2},{:.1},{:.2},{}", s.zoom, look.side, at.0, at.1, glide.heading.unwrap_or(-1.0), t0.elapsed().as_secs_f64() * 1000.0, u8::from(h.look.like(&look)));
                }
                (spot, size, parked, drew) = ((x, y), place.2, false, Some((look.side, look.scale)));
                (frames, spent) = (frames + 1, spent + t0.elapsed());
                #[cfg(test)]
                corner_tests::PICTURES.fetch_add(1, Ordering::Relaxed);
                did = "drawing: a frame";
            } else {
                did = "drawing: nothing moved";
            }
            // (changed with no new picture)
            let a = strength(face_on && face.alone(), s.opacity);
            if a != alpha {
                win.set_alpha(a);
                face.own();
                alpha = a;
                if hand.framed {
                    (late, face.under) = (true, None); // (its picture goes by that: `Hand::cover`)
                }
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
    /// The pictures the full map is read from have no pin of ours in them, and nothing need be left out of them: the window is kept
    /// out of copies of the screen now (asked for, and Windows did it), or they are of the game's window alone.
    unseen: bool,
    /// They are kept off for a moment: until it is told how the sticks are, and whether the map goes with one that is pushed.
    waits: bool,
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
    /// Which of the game's steps of zoom its map was at last (`Region::step`).
    step: Option<u8>,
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
    worlds: Vec<Layer>,
    popup: Option<Popup>,
    size: (i32, i32),
    ui: f32,
    /// Green squares on the ground, `MARKS` apart (`Over::marked`).
    mark: bool,
}

type Layer = (Arc<World>, crate::fullmap::View, Look, HashSet<usize>, Arc<HashSet<usize>>, Arc<Vec<i8>>);

impl Drawing {
    /// One world's pins put on it.
    fn pins(&self, to: &mut On, (world, view, look, keep, done, marks): &Layer, stamped: bool) {
        let mut which: Vec<usize> = keep.iter().copied().collect();
        which.sort_unstable();
        pins_as(to, (f64::from(self.size.0), f64::from(self.size.1)), world, look, (which.iter().copied(), |i| keep.contains(&i)), done, marks, |x, y| view.to_screen((x, y)), stamped);
    }

    /// Where the green squares go (`mark`): the middles of those all of which is on the drawing.
    fn greens(&self) -> Vec<(usize, usize)> {
        let Some((_, view, ..)) = self.worlds.first().filter(|_| self.mark) else { return vec![] };
        let (w, h) = (self.size.0.max(1) as usize, self.size.1.max(1) as usize);
        let (from, to) = (view.at, view.to_art((w as f64, h as f64)));
        let every = |a: f64, b: f64| (a / MARKS).ceil() as i64..=(b / MARKS).floor() as i64;
        every(from.1, to.1).flat_map(|j| every(from.0, to.0).map(move |i| (i, j))).filter_map(|(i, j)| {
            let (x, y) = view.to_screen((i as f64 * MARKS, j as f64 * MARKS));
            let (cx, cy) = (x.round() as usize, y.round() as usize);
            (cx >= 8 && cy >= 8 && cx + 8 <= w && cy + 8 <= h).then_some((cx, cy))
        }).collect()
    }

    /// The drawing as small pictures and where each goes, the undermost first: what the card puts together (card.rs).
    fn list(&self) -> Vec<crate::card::Piece> {
        let mut list = vec![];
        for of in &self.worlds {
            self.pins(&mut On::List(&mut list), of, true);
        }
        if let Some(m) = &self.popup {
            // (nothing of it lies further out: `canvas`)
            const OUT: i32 = 8;
            if let Some(mut p) = Pixmap::new((m.rect.2 + 2 * OUT).max(1) as u32, (m.rect.3 + 2 * OUT).max(1) as u32) {
                Popup { rect: (OUT, OUT, m.rect.2, m.rect.3), ..m.clone() }.draw(&mut p.as_mut(), self.ui);
                list.push((Arc::new(p), m.rect.0 - OUT, m.rect.1 - OUT));
            }
        }
        let greens = self.greens();
        if let Some(mut p) = Pixmap::new(16, 16).filter(|_| !greens.is_empty()) {
            p.data_mut().chunks_exact_mut(4).for_each(|p| p.copy_from_slice(&[0, 255, 0, 255]));
            let p = Arc::new(p);
            list.extend(greens.iter().map(|g| (p.clone(), g.0 as i32 - 8, g.1 as i32 - 8)));
        }
        list
    }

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
            for of in &self.worlds {
                self.pins(&mut On::Pixels(&mut to), of, stamped);
                let (world, view, look, keep, ..) = of;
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
        for (cx, cy) in self.greens() {
            for y in cy - 8..cy + 8 {
                out[(y * w + cx - 8) * 4..(y * w + cx + 8) * 4].chunks_exact_mut(4).for_each(|p| p.copy_from_slice(&[0, 255, 0, 255]));
            }
            let (x, y) = (cx as f64, cy as f64);
            touched(x - 9.0, y - 9.0, x + 9.0, y + 9.0);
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
    fn pieces(&self) -> Option<((usize, usize), Vec<crate::card::Piece>)> {
        Some(((self.size.0.max(1) as usize, self.size.1.max(1) as usize), self.list()))
    }

    fn bits(self: Box<Self>) -> crate::keyed::Bits {
        Drawing::bits(&self)
    }

    fn hand(self: Box<Self>, to: crate::card::Take) {
        self.made(to);
    }
}

/// The last drawing's own pixels (and their size), nothing in them, for the next: 33 MB at 4K, which fresh from
/// Windows cost as long to touch as the pins to draw. Let go with the pins off the map (`Over::park`). (Not needed where the
/// card puts the pins together itself.)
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
    world.sorts().iter().enumerate().filter_map(|(i, p)| {
        // (where it is first: that leaves out most of the 17,000)
        let (x, y) = view.to_screen((f64::from(p.x), f64::from(p.y)));
        if !(x >= r && y >= r && x <= size.0 as f64 - r && y <= size.1 as f64 - r) || !free.contains(&i) || hidden.contains(&i) || !(look.settings.layer(&world.pins[i].layer) || chosen[p.kind]) {
            return None;
        }
        // (not under the game's own buttons, nor under a menu it has open over its map)
        let near = (x.clamp(0.0, size.0 as f64 - 1.0), y.clamp(0.0, size.1 as f64 - 1.0));
        (!crate::fullmap::covered(near, size) && !crate::fullmap::under_menu(menus, near, size)).then_some((i, x, y))
    }).collect()
}

impl Over {
    fn park(&mut self, sh: &Shared) {
        if !self.parked
            && let Some(w) = &self.win
        {
            w.park();
        }
        (self.parked, self.waits, self.drawn, self.drawn_at, self.popup, self.seen, self.glanced, self.empty) = (true, false, None, None, None, None, None, None);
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
    /// drawing on its way, which is there within a frame or two and was only seen at the next look. And pins kept off for a moment
    /// (`waits`): what they wait for is told within a few hundredths of a second, and every opening of the map took those 60 ms longer.
    fn shown(&self) -> bool {
        self.drawn.is_some() || self.job.is_some() || self.waits || self.empty.is_some() && self.track.stirring(Instant::now())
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

    /// Which of the game's steps of zoom its map is at by now (`Region::step`), for the marks it may stand at. Halfway between two steps
    /// that is the one it came from: as a new look has it once the zoom stands, for the pins may have passed the middle on their way to
    /// that zoom where the game did not.
    fn step_now(&mut self, f: &crate::fullmap::Shown, at: Instant, ui: f64) -> u8 {
        let from = if self.seen != Some(f.taken) && self.track.zoom_stands(at) { f.step } else { self.step };
        let step = f.world.region.step(1.0 / (self.track.place(at).unwrap_or(f.view).by * ui), from);
        self.step = Some(step);
        step
    }

    fn step(&mut self, sh: &Shared, s: &Settings, way: &Shown, window: Option<(i32, i32, i32, i32)>, hide: bool, events: &[(usize, Mouse, i32, i32)]) {
        self.waits = false;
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
        let held = crate::mouse::drags(u8::from(down(0x01)) | u8::from(down(0x02)) << 1, swapped);
        let pointer = cursor();
        self.track.mouse(at, pointer, held && self.popup.is_none(), on_interface(pointer));
        // and what the controller's sticks did
        let since = self.sticks.as_ref().map(|s| s.since);
        let known = self.sticks.as_ref().is_some_and(crate::stick::Sticks::known);
        self.track.steers(crate::filter::steers(), at);
        for (when, left, right) in self.sticks.as_ref().map(crate::stick::Sticks::take).unwrap_or_default() {
            if since == Some(when) {
                self.track.held(when, left, right);
            }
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
        // (those at the zoom it has by now)
        let step = self.step_now(&f, at, ui_now);
        self.track.marks(&f.stops[usize::from(step) - 1]);
        let traced = self.trace();
        let wrote = |file: &mut Option<std::fs::File>, exact: bool, v: crate::fullmap::View, taken: Instant| {
            use std::io::Write;
            if let Some(file) = file {
                let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis());
                let _ = writeln!(file, "{ms},{},{},{:.6},{:.2},{:.2}", u8::from(exact), taken.elapsed().as_millis(), v.by, v.at.0, v.at.1);
            }
        };
        if self.seen != Some(f.taken) {
            if self.seen.replace(f.taken).is_none() && let Some(opens) = *sh.opens.lock().unwrap() {
                self.track.opened(opens);
            }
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
        // the map gone on since: the pins with it, where the mouse had the map `PANE_AHEAD` ago, or the stick so long ago as it takes
        // (counted from the screen's own frame, not from when this turn happens to begin)
        let clock = screen_clock();
        let frame = clock.and_then(|(next, each)| next.checked_sub(each)).filter(|t| *t <= at && at.duration_since(*t) < Duration::from_millis(20)).unwrap_or(at);
        let ahead = clock.and_then(|(_, each)| self.track.ahead(each)).unwrap_or(PANE_AHEAD);
        let then = frame.checked_sub(ahead).unwrap_or(at);
        self.track.turned(then);
        let view = self.track.at(then).unwrap_or(f.view);
        // (it is looked for from where it is thought to be: the pins may be waiting for it, up to 200 px (1080p) ahead)
        let thought = self.track.place(then).unwrap_or(view);
        // (and on its way to the zoom the wheel has sent it to: where the pane goes; `view` is where that ends)
        let going = self.track.on_its_way(then).unwrap_or(view);
        let was = {
            let mut was = sh.near.lock().unwrap();
            was.push_back((thought, at));
            while was.front().is_some_and(|w| at.saturating_duration_since(w.1) > crate::fullmap::WAS) {
                was.pop_front();
            }
            was.clone()
        };
        crate::perf::followed_by_glances(self.track.led(at) && self.glanced.is_some_and(|t| t.elapsed() < Duration::from_millis(100)));
        // Glances while the map moves or may be about to, when no pin of ours is in the pictures (a glance
        // leaves nothing out of its picture).
        let stirring = self.track.stirring(at);
        if self.unseen && stirring && !f.blind {
            let ask = crate::fullmap::Ask { game: sh.game.load(Ordering::Relaxed), size: (client.2, client.3), near: thought, was, arts: f.arts.clone(), zooming: self.track.zooming(at), fast: self.track.let_go_lately(at) || self.track.drag_begins(at) || self.track.pushed_lately(at) };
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
        let (window_alone, hide) = (!hide, hide && !self.marked);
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
            // (they need to be hidden from a copy of the screen alone. A picture of the game's own window, which aLogs takes wherever
            // Windows lets it, never has another window in it (`window_alone`). Their places were left out of those all the same, and the pins
            // had no glances to follow a controller by, on every PC with Windows 11)
            self.unseen = win.hide_from_capture(hide) || window_alone;
            sh.kept_out.store(self.unseen, Ordering::Relaxed);
            self.excluded = Some(hide);
            crate::proof::line(match (hide, self.unseen) {
                (false, true) => "the pins over the full map are in screenshots and recordings; aLogs' pictures are of the game's window alone and have none of them",
                (false, false) => "the pins over the full map are in screenshots and recordings",
                (true, true) => "the pins over the full map are out of screenshots and recordings: aLogs' pictures of the map have none of them",
                (true, false) => "the pins over the full map could not be kept out of copies of the screen: their places are left out of the pictures the map is read from",
            });
        }
        // The pins come up while a stick is pushed: they are kept off until it is seen whether the map goes with it (tracker.rs `held`).
        self.waits = !known || self.track.asks(at);
        if self.waits {
            if !self.parked && self.seen_now {
                win.show(false);
            }
            self.seen_now = false;
            return;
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
        let (right, left) = (down(0x02), down(0x01));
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
                let words = menu_words(world, i, is_done);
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
        let wanted = self.shot.is_some() || self.parked || self.drawn.as_ref() != Some(&now) || to_go.0.abs().max(to_go.1.abs()) > (match (moving, free) { (false, _) => 8.0, (true, true) => 48.0, _ => 40.0 } * ui) as i32;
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
        // (on a map that moves no more than thirty a second, however fast it goes and whatever the looks tell of the pins)
        let soon = free && moving && !self.parked && !zoom_new && self.asked_at.is_some_and(|a| at.duration_since(a) < Duration::from_millis(33));
        if self.job.is_some() && !overtaken || !wanted || !may || soon {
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
///
/// By the controller's stick the game's map is 18 to 34 ms behind it, another time each time the game is played: what the views have
/// told of that is taken there (`Tracker::ahead`). With these 13 ms the pins were 9 ms behind a map quick to follow, 18 px of a 4K
/// picture at full push, and went back onto it when the stick was let go: they moved with the stick (30 Dec 2026).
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

/// A mouse button or a key held down now (Windows' virtual key: 1 the left button, 2 the right one).
fn down(key: i32) -> bool {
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

    /// Told of by where the player has the map, and only with both of them in use.
    #[test]
    fn the_map_in_the_lists_way() {
        let client = (0, 0, 3840, 2160);
        let s = crate::settings::Settings::default();
        assert!(super::in_the_way(&s, client, 0));
        assert!(!super::in_the_way(&crate::settings::Settings { show: false, ..s.clone() }, client, 0) && !super::in_the_way(&crate::settings::Settings { listed: false, ..s.clone() }, client, 0));
        let mut away = s;
        super::put(&mut away, client, (3000.0, 100.0));
        assert!(!super::in_the_way(&away, client, 0));
    }

    /// Whether the map lies on the game's list of pickups: any corner of it does, beside it not.
    #[test]
    fn the_map_on_the_list_of_pickups() {
        for (w, h) in [(1280, 720), (1920, 1080), (2560, 1440), (3840, 2160)] {
            let (client, l) = ((-7, 31, w, h), crate::rows::words_part((w, h)));
            let at = |x: i32, y: i32| super::on_the_list(client, (x - 7, y + 31, 300, 320));
            assert!(at(l.0, l.1) && at(l.0 + l.2 - 1, l.1 + l.3 - 1) && at(l.0 - 299, l.1 - 319));
            assert!(!at(l.0 + l.2, l.1) && !at(l.0, l.1 + l.3) && !at(l.0 - 300, l.1) && !at(l.0, l.1 - 320));
        }
    }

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
                    *sh.full.lock().unwrap() = Some(crate::fullmap::Shown { world: world.clone(), view: View { by: 1.0 / zoom, at }, size: (3840, 2160), taken: now, alive: now, free: free.clone(), also: vec![], stops: Default::default(), step: None, menus: Arc::new((0, vec![])), arts: Arc::new(vec![]), blind: false });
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

    /// The map let stand halfway between two of the game's steps of zoom: a new look's step counts, not the one the pins' zoom passed.
    #[test]
    fn halfway_between_two_steps_of_zoom_a_look_tells_which() {
        let t0 = Instant::now() + Duration::from_secs(5);
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        let region = &crate::world::REGIONS[0];
        let view = crate::fullmap::View { by: 2.5 / (3.267 * 2.0), at: (1000.0, 1000.0) };
        let world = Arc::new(crate::world::World::of(region, vec![], vec![]));
        let look = |step: u8, ms: u64| crate::fullmap::Shown {
            world: world.clone(), view, size: (3840, 2160), taken: at(ms), alive: at(ms), free: Arc::default(), also: vec![],
            stops: Default::default(), step: Some(step), menus: Arc::default(), arts: Arc::default(), blind: false,
        };
        for (pins, game) in [(1, 2), (2, 1), (1, 1), (2, 2)] {
            let mut over = Over { step: Some(pins), ..Over::default() };
            over.track.of((3840, 2160), 2.0, None);
            over.track.zooms(region.wheel_zooms());
            over.track.view(view, at(0), at(0), true);
            let new = look(game, 300);
            assert_eq!(over.step_now(&new, at(400), 2.0), game);
            over.seen = Some(new.taken);
            assert_eq!(over.step_now(&new, at(410), 2.0), game, "and from then on");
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
                crate::settings::keep_hand(&data, &corner_tests::all_of(s)).unwrap();
                let then = crate::settings::File::open(&data).now;
                assert_eq!((then.x, then.y, lies(&then, client)), (s.x, s.y, lies(s, client)), "{w}x{h}: read back from the file it is where it was");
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
        straight(&made, 100, &mask, 37.3, 61.8, &mut fast);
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

    /// Picked up and not back yet: on the map without its colours and dim, no tick; on another level too, where only the arrow
    /// says so. Over the full map the same, and in the page's picture. What is found once keeps its colours and gets the tick.
    #[test]
    fn what_comes_back_is_grey_until_then() {
        let mut world = pages();
        world.pins[0].respawn = Some(28_800);
        let draw = |done: &[usize], marks: &[i8], stamped: bool| {
            let look = Look { scene: 3000, side: 140, scale: 1.0, pin: 16.0, settings: Settings::default(), route: 0, marks: 0, party: false };
            let mut to = Pixmap::new(140, 80).unwrap();
            let size = (f64::from(to.width()), f64::from(to.height()));
            pins_as(&mut On::Pixels(&mut to.as_mut()), size, &world, &look, (0..world.pins.len(), |_| true), &done.iter().copied().collect(), marks, |x, y| (x, y), stamped);
            to
        };
        let at = |p: &Pixmap, x: u32, y: u32| { let c = p.pixel(x, y).unwrap(); (c.red(), c.green(), c.blue(), c.alpha()) };
        for stamped in [false, true] {
            let picked = draw(&[0, 1], &[], stamped);
            let (r, g, b, a) = at(&picked, 40, 40);
            assert!(r == g && g == b && r > 0 && (155..=176).contains(&a), "{stamped}: {:?}", (r, g, b, a));
            assert_eq!(at(&picked, 45, 45), (r, g, b, a), "{stamped}: no tick");
            assert_eq!(at(&picked, 100, 40), (255, 0, 0, 255), "{stamped}: found once");
            assert_ne!(at(&picked, 105, 45), (255, 0, 0, 255), "{stamped}: its tick");
            let above = draw(&[0], &[1, 0, 0, 0], stamped);
            assert_eq!((at(&above, 40, 40), at(&above, 45, 35) != (r, g, b, a)), ((r, g, b, a), true), "{stamped}: grey, with the arrow");
            assert_eq!(at(&draw(&[], &[], stamped), 40, 40), (255, 0, 0, 255), "{stamped}: back again");
        }
    }

    /// How many of their pixels are unlike by more than `by` in any colour.
    fn off_by(a: &[u8], b: &[u8], by: u8) -> usize {
        assert_eq!(a.len(), b.len());
        a.chunks_exact(4).zip(b.chunks_exact(4)).filter(|(a, b)| a.iter().zip(*b).any(|(a, b)| a.abs_diff(*b) > by)).count()
    }

    /// A pin has its own world's picture, though the pictures of a world let go lay at the same place in memory before: kept by that
    /// place, the pins of the next region had the icons of the last until the program was started anew.
    #[test]
    fn a_pins_picture_is_its_own_worlds() {
        let all = |red: u8, green: u8| { let mut p = Pixmap::new(40, 40).unwrap(); p.fill(Color::from_rgba8(red, green, 0, 255)); Some(p) };
        let mut world = World::of(&crate::world::REGIONS[0], vec![], vec![]);
        world.icons = vec![all(250, 0)];
        let is = |world: &World| { let p = sprite(world, 0, 20.0, Shade::Plain).unwrap().pixel(10, 10).unwrap(); (p.red() > 200, p.green() > 200) };
        assert_eq!((is(&world), is(&world)), ((true, false), (true, false)));
        let next = World::of(&crate::world::REGIONS[0], vec![], vec![]);
        assert_ne!(next.number, world.number);
        (world.icons[0], world.number) = (all(0, 250), next.number);
        assert_eq!(is(&world), (false, true), "the next world's list where the last one's was");
    }

    /// The pins over the full map put together by the graphics card are those the processor draws: with their badges, arrows and
    /// ticks, the grey and the faint ones, one over the other, half out of the picture, the menu over them, and the squares of a
    /// test; also when the card has them already, when its sheet is full, and with nothing on it.
    #[cfg(windows)]
    #[test]
    fn the_card_draws_what_the_processor_draws() {
        let mut world = pages();
        world.pins[0].respawn = Some(28_800);
        // (edges and colours of their own: a picture turned, moved or drawn in another order is seen)
        world.icons = (0..3u32).map(|n| {
            let mut p = Pixmap::new(37 + n * 6, 41)?;
            let w = p.width();
            p.pixels_mut().iter_mut().enumerate().for_each(|(i, c)| {
                let (x, y) = (i as u32 % w, i as u32 / w);
                *c = tiny_skia::ColorU8::from_rgba((x * 6) as u8, (y * 6) as u8, (n * 100) as u8, if (x + y * 2) % 11 < 3 { 90 } else if x < 4 { 0 } else { 255 }).premultiply();
            });
            Some(p)
        }).collect();
        let first = world.pins[1].clone();
        world.pins.extend((0..60u32).map(|n| crate::world::Pin { x: (n * 23 % 150) as f32 - 5.0, y: (n * 37 % 90) as f32 - 5.0, icon: n as usize % 2, badge: (n % 3 == 0).then_some(2), key: format!("a@{}", n + 10), ..first.clone() }));
        let all: HashSet<usize> = (0..world.pins.len()).filter(|n| n % 7 != 3).collect();
        let marks: Vec<i8> = (0..world.pins.len()).map(|n| [0, 0, 1, 0, -1][n % 5]).collect();
        let world = Arc::new(world);
        let menu = Popup::within("t", "a@1".into(), true, "Mark as collected".into(), (150, 60), (560, 320), 1.0);
        let drawing = |pin: f64, by: f64, at: P2, popup: Option<Popup>, mark: bool| {
            let look = Look { scene: 3000, side: 140, scale: 1.0, pin, settings: Settings::default(), route: 0, marks: 0, party: false };
            let done: HashSet<usize> = [0, 4, 9, 17, 30].into();
            Drawing { worlds: vec![(world.clone(), crate::fullmap::View { by, at }, look, all.clone(), Arc::new(done), Arc::new(marks.clone()))], popup, size: (560, 320), ui: 1.0, mark }
        };
        let mut nothing = drawing(20.0, 0.25, (0.0, 0.0), None, false);
        nothing.worlds.clear();
        // (sizes of which each needs its own small pictures: with 300 the first sheet is full, once and again)
        let many = (0..150).map(|n| drawing(30.0 + f64::from(n), 0.25, (0.0, 0.0), None, false));
        let drawings: Vec<Drawing> = [drawing(26.0, 0.25, (0.0, 0.0), None, false), drawing(26.0, 0.31, (3.3, -6.2), Some(menu), true), nothing, drawing(26.0, 0.25, (0.0, 0.0), None, false)].into_iter().chain(many).collect();
        let did = std::cell::RefCell::new(vec![]);
        let draws: Vec<Box<dyn Fn(&mut _) -> _>> = drawings.iter().map(|d| { let did = &did; Box::new(move |to: &mut crate::card::Unseen| { let r = to.put(&d.list()); did.borrow_mut().push(to.sheet()); r }) as Box<dyn Fn(&mut _) -> _> }).collect();
        let made = crate::card::unseen(false, (560, 320), &draws.iter().map(|d| &**d).collect::<Vec<_>>()).expect("Windows' stand-in for a graphics card");
        for (n, (d, (card, ..))) in drawings.iter().zip(&made).enumerate() {
            let (canvas, boxes) = d.canvas(true);
            assert_eq!(off_by(&canvas, card, 2), 0, "drawing {n}: of {} lit", canvas.chunks_exact(4).filter(|p| p[3] > 0).count());
            assert_eq!(boxes.is_empty(), n == 2);
        }
        // (and what Windows is given to show, where there is a graphics card: its two sides by turns, one of them of another size once)
        let mut last: Vec<&Drawing> = drawings[..5].iter().collect();
        let small = Drawing { size: (300, 200), ..drawing(26.0, 0.25, (0.0, 0.0), None, false) };
        last.insert(3, &small);
        if let Some(shown) = crate::card::painted(&last.iter().map(|d| *d as &dyn crate::card::Picture).collect::<Vec<_>>()) {
            for (n, (d, got)) in last.iter().zip(shown).enumerate() {
                assert_eq!(off_by(&d.canvas(true).0, &got.expect("the card puts it together"), 2), 0, "shown {n}");
            }
        }
        let sheets = did.borrow().clone();
        assert!(sheets.iter().all(|s| s.1 == 2048) && sheets.windows(2).any(|s| s[1].0 < s[0].0), "rubbed out when full, and large enough: {sheets:?}");
    }

    /// The line under the map is there on a screen of any height.
    #[test]
    fn the_words_are_drawn_at_every_size() {
        let world = pages();
        for (w, h) in [(1280, 720), (1366, 768), (1600, 900), (1920, 1080), (1920, 1200), (2560, 1440), (3440, 1440), (2560, 1600), (3840, 2160)] {
            for at in [None, Some(((0.0, 0.0), "Here".to_string()))] {
                let named = at.is_some();
                let route = Shown { hint: "] to mark as collected".into(), at, ..Shown::default() };
                let p = picture(&world, &Settings::default(), (0, 0, w, h), (50.0, 50.0), Some(0.0), None, &route).unwrap();
                // (its last line of pixels but a few is the hint's: some of it is written on)
                let room = high(24.0, ui_scale(w as usize, h as usize)) * p.width() as usize;
                assert!(p.pixels()[p.pixels().len() - room..].iter().any(|c| c.alpha() > 200), "{w}x{h} {named}");
            }
        }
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

    /// By hand: words under the map in languages with letters of their own, and what comes back in grey beside what is there,
    /// on bright and on dark ground (`OW_DATA`; `OW_OUT`: a folder).
    #[test]
    #[ignore]
    fn words_and_grey_pins() {
        let data = std::path::PathBuf::from(std::env::var("OW_DATA").unwrap());
        let out = std::path::PathBuf::from(std::env::var("OW_OUT").unwrap());
        for (n, (i, at, code)) in [(0usize, (2800.0, 1500.0), "ja_JP"), (1, (946.0, 1705.0), "ko_KR"), (2, (2161.0, 2591.0), "th_TH"), (0, (1800.0, 2200.0), "ru_RU"), (1, (2181.0, 1094.0), "zh_CN")].into_iter().enumerate() {
            let world = crate::world::kept_pins(&data, &crate::world::REGIONS[i]).unwrap();
            let world = World { art: crate::world::kept(&data, &crate::world::REGIONS[i]).unwrap().art, ..world };
            alogs_sanctum::lang::apply(code, code);
            for (k, words) in [crate::say::Say::Loose.words(code).to_string(), format!("{}Simple Clay Pot", crate::say::marked(code))].into_iter().enumerate() {
                let done: HashSet<usize> = (0..world.pins.len()).filter(|j| k == 0 && world.pins[*j].respawns() && j % 2 == 0).collect();
                let route = Shown { hint: words, done: Arc::new(done), ..Shown::default() };
                let p = picture(&world, &Settings { items: true, zoom: 1.2, size: 400.0, ..Settings::default() }, (0, 0, 2560, 1440), at, Some(0.0), None, &route).unwrap();
                p.save_png(out.join(format!("look-{n}-{k}.png"))).unwrap();
            }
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
        for zoom in [0.888, 1.272, 1.913, 2.16, 2.7, 3.2] {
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
            // on the card, where nobody sees it: every pin's small picture there already, put together; and the drawing's boxes sent
            #[cfg(windows)]
            {
                let time = |f: &dyn Fn()| { let t = Instant::now(); (0..10).for_each(|_| f()); t.elapsed().as_secs_f64() * 100.0 };
                let made = time(&|| { std::hint::black_box(drawing.list()); });
                let list = drawing.list();
                let of = |n: usize| -> Vec<(Vec<u8>, f64, f64)> {
                    let put = |to: &mut crate::card::Unseen| to.put(&list);
                    let send = |to: &mut crate::card::Unseen| to.send(&canvas, size, &boxes);
                    let all: Vec<&dyn Fn(&mut crate::card::Unseen) -> _> = (0..12).map(|_| if n == 0 { &put as &dyn Fn(&mut _) -> _ } else { &send as _ }).collect();
                    crate::card::unseen(true, size, &all).unwrap()
                };
                let (put, sent) = (of(0), of(1));
                let mid = |of: &[(Vec<u8>, f64, f64)], which: fn(&(Vec<u8>, f64, f64)) -> f64| { let mut t: Vec<f64> = of[2..].iter().map(|o| which(o) * 1e3).collect(); t.sort_by(f64::total_cmp); t[t.len() / 2] };
                let bytes: usize = boxes.iter().map(|b| (b[2] - b[0]) * (b[3] - b[1]) * 4).sum();
                println!("x{zoom}: {} small pictures: listed {made:.2} ms, put together {:.2} ms (the card itself {:.2}); the boxes sent {:.2} ms ({:.2}), {:.1} MB; {} pixels unlike by more than 2, {} by more than 1", list.len(),
                    mid(&put, |o| o.1), mid(&put, |o| o.2), mid(&sent, |o| o.1), mid(&sent, |o| o.2), bytes as f64 / 1e6, off_by(&canvas, &put[11].0, 2), off_by(&canvas, &put[11].0, 1));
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
                    let at = (gx + 96, gy + gh * 55 / 100, w as i32, h as i32);
                    kept.show(win.hwnd, &out, at, at, 0, 255);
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
        let name = super::feed() + ".seen";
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

    /// The map goes from one window to the other and back (off the screen): the one it was in stays until the other has shown
    /// it for a moment. Nothing stays of one it was not seen in.
    #[cfg(windows)]
    #[test]
    fn the_map_is_seen_as_it_goes_from_window_to_window() {
        use std::time::{Duration, Instant};
        let mut face = super::Face::default();
        if !(0..3).any(|_| face.ready(true) || { face.no = None; false }) {
            println!("no window of the graphics card to be had here: not tried");
            return;
        }
        let wait = |more: Duration| std::thread::sleep(super::BOTH + more);
        let at = (-20000, -20000, 200, 200);
        let shown = |face: &mut super::Face| {
            face.show(&[200; 200 * 200 * 4], at, at, 1.0);
            let since = Instant::now();
            while face.turn() {
                assert!(since.elapsed() < Duration::from_secs(20), "not painted");
                std::thread::sleep(Duration::from_millis(1));
            }
        };
        // it comes: the map's own stays as strong as it is for a moment
        face.own();
        assert!(face.ready(true) && !face.alone());
        shown(&mut face);
        let early = face.both.unwrap().elapsed() < super::BOTH;
        assert!(face.seen && (!face.alone() || !early));
        wait(Duration::ZERO);
        assert!(face.alone(), "and is faint then");
        // The map is taken off and comes back: seen in this one at once, it is seen in no other; but not so where its own had to
        // show it first
        face.park();
        shown(&mut face);
        assert!(face.alone());
        face.park();
        face.own();
        shown(&mut face);
        assert!(face.both.is_some());
        wait(Duration::ZERO);
        face.own();
        assert!(face.alone(), "and it stays faint, wherever it is put");
        // it goes, but only once the map's own window has shown the map for a moment
        assert!(!face.ready(false) && face.win.is_none() && !face.turn() && !face.alone());
        wait(Duration::ZERO);
        assert!(!face.ready(false) && face.goes.is_some(), "nothing else shows the map yet");
        face.own();
        assert!(!face.ready(false));
        wait(Duration::ZERO);
        assert!(!face.ready(false) && face.goes.is_none());
        // the map taken off meanwhile: nothing of it stays. And one it was not seen in goes at once
        if (0..3).any(|_| face.ready(true) || { face.no = None; false }) {
            shown(&mut face);
            assert!(!face.ready(false) && face.goes.is_some());
            face.park();
            assert!(face.goes.is_none());
        }
        if (0..3).any(|_| face.ready(true) || { face.no = None; false }) {
            assert!(!face.ready(false) && face.goes.is_none());
        }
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

/// The map taken hold of by its corners (`Grip`, `Hand`), and the frame that shows them.
#[cfg(test)]
mod corner_tests {
    use super::*;

    type Client = (i32, i32, i32, i32);

    const SCREENS: [(i32, i32); 5] = [(1280, 720), (1920, 1080), (3840, 2160), (3440, 1440), (1024, 768)];

    /// Where a map with these settings is shown, its side and the words' room under it (`Hand::step`'s spot).
    fn shown(s: &Settings, client: Client, words: i32) -> (i32, i32, i32, i32) {
        let side = side_of(s, client);
        let (x, y) = place_of(s, client, side, side + words as usize);
        (x, y, side as i32, words)
    }

    /// The corner right or left, under or over, of a map shown there.
    fn end((x, y, side, _): (i32, i32, i32, i32), right: bool, under: bool) -> (i32, i32) {
        (if right { x + side } else { x }, if under { y + side } else { y })
    }

    /// All that the mouse on the map sets, for the file.
    pub fn all_of(s: &Settings) -> Change {
        Change { was: Own { place: None, zoom: f64::NAN, size: f64::NAN }, now: Own::of(s) }
    }

    const CORNERS: [(bool, bool); 4] = [(false, false), (true, false), (false, true), (true, true)];

    /// Each corner, on every screen, of small and large maps wherever they are, with words under them and without: the
    /// opposite corner stays where it is, to the pixel; the map is as much larger or smaller as the mouse went along the
    /// line between the two; it stops at the smallest and the largest size and at the picture's edge; and the file has it
    /// to the pixel, too.
    #[test]
    fn a_corner_pulls_the_map_larger_and_smaller() {
        let data = std::env::temp_dir().join(format!("overworld-corners-{}", std::process::id()));
        std::fs::create_dir_all(&data).unwrap();
        for (w, h) in SCREENS {
            let client = (-7, 31, w, h);
            let (least, largest) = (side_at(SIZES.0, client) as i32, side_at(SIZES.1, client) as i32);
            for size in [120.0, 236.5, 400.0, 640.0] {
                for place in [None, Some((0.0, 0.0)), Some((100.0, 100.0)), Some((0.0, 100.0)), Some((100.0, 0.0)), Some((37.31, 61.907))] {
                    for words in [0, (52.0 * ui_of(client)) as i32] {
                        let start = Settings { size, x: place.map(|p| p.0), y: place.map(|p| p.1), ..Settings::default() };
                        let spot = shown(&start, client, words);
                        for (right, under) in CORNERS {
                            let what = format!("{w}x{h}, size {size} at {place:?}, {words} px of words, right {right}, under {under}");
                            let (corner, stays) = (end(spot, right, under), end(spot, !right, !under));
                            // taken a little way in: further along one side than along the other
                            let from = (corner.0 + if right { -9 } else { 9 }, corner.1 + if under { -2 } else { 2 });
                            let g = Grip::at(spot, client, from).unwrap();
                            assert_eq!((g.stays, g.right, g.under, g.side), (stays, right, under, spot.2), "{what}");
                            let room = g.room(words);
                            assert!(room.0 >= client.0 && room.1 >= client.1 && room.0 + room.2 <= client.0 + w && room.1 + room.3 <= client.1 + h, "{what}: {room:?}");
                            let mut s = start.clone();
                            assert!(!pull(&mut s, client, &g, from) && s == start, "{what}: a click");
                            // the mouse so far out along the line between the corners, and so far beside it
                            let to = |along: i32, beside: i32| (from.0 + (along + beside) * if right { 1 } else { -1 }, from.1 + (along - beside) * if under { 1 } else { -1 });
                            let across = if right { client.0 + w - stays.0 } else { stays.0 - client.0 };
                            let down = if under { client.1 + h - words - stays.1 } else { stays.1 - client.1 };
                            let most = across.min(down).min(largest);
                            for (along, beside) in [(1, 0), (2, 0), (3, 5), (41, -11), (w, 0), (w, h), (7, 7), (-1, 0), (-33, 8), (-w, 3), (0, 0)] {
                                pull(&mut s, client, &g, to(along, beside));
                                let now = shown(&s, client, words);
                                assert_eq!(end(now, !right, !under), stays, "{what}, {along} out: the opposite corner");
                                assert_eq!(now.2, (spot.2 + along).min(most).max(least), "{what}, {along} out");
                                assert!(now.0 >= room.0 && now.1 >= room.1 && now.0 + now.2 <= room.0 + room.2 && now.1 + now.2 + words <= room.1 + room.3, "{what}, {along} out: {now:?}, past {room:?}");
                                let hand = Hand { held: Some(Held::Corner(g)), taken: client, ..Hand::default() };
                                assert_eq!(hand.room((now.0, now.1, now.2, now.2 + words)), room, "{what}: the window stays as it is");
                                assert!(s.size >= SIZES.0 && s.size <= SIZES.1, "{what}: {}", s.size);
                                if along == 41 && words == 0 && s != start {
                                    crate::settings::keep_hand(&data, &all_of(&s)).unwrap();
                                    let then = crate::settings::File::open(&data).now;
                                    assert_eq!((shown(&then, client, words), then.size, then.x, then.y), (now, s.size, s.x, s.y), "{what}: from the file");
                                }
                            }
                            assert_eq!(shown(&s, client, words), spot, "{what}: back where it was taken, as it was");
                            // the first pixel the mouse goes counts already, whichever way
                            for (d, out) in [((1, 0), true), ((0, 1), true), ((-1, 0), false), ((0, -1), false)] {
                                let mut s = start.clone();
                                pull(&mut s, client, &g, (from.0 + d.0 * if right { 1 } else { -1 }, from.1 + d.1 * if under { 1 } else { -1 }));
                                assert_eq!(side_of(&s, client) as i32, (spot.2 + if out { 1 } else { -1 }).min(most).max(least), "{what}: {d:?}");
                            }
                        }
                    }
                }
            }
        }
        let _ = std::fs::remove_dir_all(&data);
    }

    /// Pulled as far as it goes from where it starts: the numbers of a 1080p and a 4K screen.
    #[test]
    fn a_pulled_map_stops_at_the_pictures_edge() {
        for (client, by) in [((0, 0, 1920, 1080), 1), ((0, 0, 3840, 2160), 2)] {
            let start = Settings::default();
            let spot = shown(&start, client, 0);
            assert_eq!(spot, (41 * by, 468 * by, 400 * by, 0));
            for ((right, under), size) in CORNERS.into_iter().zip([441.0, 640.0, 441.0, 612.0]) {
                let from = end(spot, right, under);
                let g = Grip::at(spot, client, from).unwrap();
                let far = |out: i32| (from.0 + if right { out } else { -out }, from.1 + if under { out } else { -out });
                let mut s = start.clone();
                assert!(pull(&mut s, client, &g, far(9000)) && !pull(&mut s, client, &g, far(9001)), "there it stops");
                assert_eq!(s.size, size, "right {right}, under {under}");
                assert!(pull(&mut s, client, &g, far(-9000)) && !pull(&mut s, client, &g, far(-9001)));
                assert_eq!((s.size, end(shown(&s, client, 0), !right, !under)), (120.0, end(spot, !right, !under)));
            }
        }
    }

    /// The map over the game and the mouse on it as the drawing loop has them, without a screen: 1080p, the map where it
    /// starts (400 px at 41, 468), the cursor shown by Alt.
    struct Game {
        hand: Hand,
        s: Settings,
        now: Now,
        spot: Option<(i32, i32, i32, i32)>,
        free: bool,
        client: Client,
    }

    const CLIENT: Client = (0, 0, 1920, 1080);

    impl Game {
        fn new() -> Game {
            let s = Settings::default();
            Game { hand: Hand::default(), spot: Some(shown(&s, CLIENT, 0)), s, now: Now { at: Some((1000, 300)), alt: true, ..Now::default() }, free: false, client: CLIENT }
        }

        /// One turn of the loop: what Windows told of the mouse, and the map drawn as it is then.
        fn turn(&mut self, told: &[(Mouse, (i32, i32))]) -> &mut Game {
            // (another window's event among them, which is not about the map)
            let events: Vec<_> = told.iter().map(|&(what, (x, y))| (7, what, x, y)).chain([(8, Mouse::Down, 50, 500)]).collect();
            self.hand.take(7, &self.now, &events, &mut self.s, self.client, self.spot, self.free);
            self.spot = self.spot.map(|p| shown(&self.s, self.client, p.3));
            self
        }

        fn to(&mut self, at: (i32, i32)) -> &mut Game {
            self.now.at = Some(at);
            self.turn(&[(Mouse::Move, at)])
        }

        fn press(&mut self, at: (i32, i32)) -> &mut Game {
            (self.now.at, self.now.button, self.now.ours) = (Some(at), true, true);
            self.turn(&[(Mouse::Down, at)])
        }

        fn map(&self) -> (i32, i32, i32) {
            let p = shown(&self.s, self.client, 0);
            (p.0, p.1, p.2)
        }

        /// The map with these settings on such a picture, so many pixels of words under it.
        fn on(client: Client, s: Settings, words: i32) -> Game {
            Game { client, spot: Some(shown(&s, client, words)), s, ..Game::new() }
        }

        /// The words under the map are others from this look on: the map is still where it was shown.
        fn words(&mut self, words: i32) -> &mut Game {
            self.spot.as_mut().unwrap().3 = words;
            self.turn(&[])
        }

        /// The mouse comes there; and there its button goes up.
        fn comes(&mut self, at: (i32, i32)) -> &mut Game {
            (self.now.at, self.now.button, self.now.ours) = (Some(at), false, false);
            self.turn(&[(Mouse::Move, at)])
        }

        fn up(&mut self) -> &mut Game {
            (self.now.button, self.now.ours) = (false, false);
            let at = self.now.at.unwrap();
            self.turn(&[(Mouse::Up, at)])
        }
    }

    /// The game's picture gets another size, or another place, with the map in the hand: it is let go of, and the map is as
    /// large as it was.
    #[test]
    fn another_picture_of_the_game_ends_a_hold() {
        for (from, to) in [((1920, 1080), (1280, 720)), ((1280, 720), (1920, 1080)), ((2560, 1440), (1920, 1080)), ((1920, 1080), (3840, 2160)), ((3840, 2160), (1920, 1080))] {
            let (from, to) = ((0, 0, from.0, from.1), (0, 0, to.0, to.1));
            let spot = shown(&Settings::default(), from, 0);
            for at in CORNERS.map(|(right, under)| end(spot, right, under)).into_iter().chain([(spot.0 + spot.2 / 2, spot.1 + spot.2 / 2)]) {
                let mut g = Game::on(from, Settings::default(), 0);
                g.press(at).to((at.0 + 3, at.1 - 3)).to(at);
                let was = g.s.clone();
                g.client = to;
                g.turn(&[]).turn(&[(Mouse::Move, at)]).turn(&[]);
                assert_eq!((&g.s, g.hand.held), (&was, None), "{from:?} to {to:?}, held at {at:?}");
            }
        }
    }

    /// The second of two quick presses in a game run as administrator (nothing is known of the button then, and the window
    /// doesn't ask for the mouse): not taken hold of, for nobody would say when it is let go beside the map.
    #[test]
    fn nothing_sticks_to_the_mouse_after_two_quick_presses() {
        for (at, then) in [((438, 865), (300, 700)), ((241, 668), (330, 710))] {
            let mut g = Game::new();
            g.now.alt = false;
            g.comes(at).turn(&[(Mouse::Down, at)]).turn(&[(Mouse::Up, at)]).turn(&[(Mouse::Double, at)]);
            // let go of beside the map, which nobody tells, and back on it
            g.now.at = Some((1000, 300));
            g.turn(&[]).to(then);
            assert_eq!((g.map(), g.hand.held), ((41, 468, 400), None), "{at:?}");
            // one press takes hold, and what is told ends it
            g.to(at).turn(&[(Mouse::Down, at)]).to((at.0 + 10, at.1 + 10));
            assert!(g.hand.held.is_some() && g.map() != (41, 468, 400));
            assert_eq!(g.turn(&[(Mouse::Up, (at.0 + 10, at.1 + 10))]).hand.held, None);
        }
    }

    /// A press is told with where the mouse is up to a look after it. What it takes hold of is what the pointer said until
    /// then; and nothing jumps.
    #[test]
    fn a_press_takes_hold_of_what_the_pointer_said() {
        // the double arrow, and the mouse on its way into the map or out of it as the button goes down
        for (saw, told) in [((420, 847), (415, 842)), ((438, 865), (408, 835)), ((420, 847), (414, 860)), ((62, 489), (70, 497)), ((438, 865), (463, 890))] {
            let mut g = Game::new();
            assert_eq!(g.comes(saw).hand.looks, Pointer::Falls);
            assert_eq!((g.press(told).map(), g.hand.looks), ((41, 468, 400), Pointer::Falls), "{saw:?}, {told:?}");
            let out = if saw.0 > 200 { 1 } else { -1 };
            assert_eq!(g.to((told.0 - 40 * out, told.1 - 40 * out)).map().2, 360, "{saw:?}, {told:?}: pulled by its corner");
        }
        // the plain arrow, and the mouse on its way to the corner
        let mut g = Game::new();
        assert_eq!(g.comes((414, 841)).hand.looks, Pointer::Plain);
        assert_eq!(g.press((422, 849)).to((462, 839)).map(), (81, 458, 400));
        // nothing seen, or far from there (a pen): what is where it is told
        let mut g = Game::new();
        assert_eq!(g.press((438, 865)).to((448, 875)).map(), (41, 468, 410));
        g.up();
        g.press((43, 470)).to((53, 480));
        assert_eq!(g.map(), (51, 478, 400));
    }

    /// Several things of the mouse told in one look: each goes by the map as the one before left it.
    #[test]
    fn two_things_in_one_look_are_two() {
        // the map in the hand moved on, let go of and pressed again at its corner
        let mut g = Game::new();
        g.press((241, 668)).to((251, 678));
        assert_eq!(g.map(), (51, 478, 400));
        let at = (91 + 398, 508 + 398);
        g.now.at = Some(at);
        g.turn(&[(Mouse::Move, (291, 708)), (Mouse::Up, (291, 708)), (Mouse::Down, at)]);
        assert_eq!(g.map(), (91, 508, 400));
        assert_eq!(g.to((at.0 + 1, at.1 + 1)).map(), (91, 508, 401));
        // Shift and the wheel, then a press on the corner it has then
        let mut g = Game::new();
        g.comes((436, 863)).now.shift = true;
        (g.now.button, g.now.ours) = (true, true);
        g.turn(&[(Mouse::WheelUp, (436, 863)), (Mouse::Down, (436, 863))]);
        assert_eq!(g.map(), (31, 458, 420));
        assert_eq!(g.to((437, 864)).map(), (31, 458, 421));
    }

    /// A click on the map changes nothing, on every screen, wherever the map is and however large, and whatever comes up
    /// under it or goes meanwhile. Moved along the picture's foot, it is still at the foot once the words are gone.
    #[test]
    fn a_click_changes_nothing_whatever_the_words_do() {
        for (w, h) in SCREENS.into_iter().chain([(2560, 1080), (1920, 1200), (1366, 768), (1600, 900)]) {
            let client = (-7, 31, w, h);
            let some = [0.0, 24.0, 28.0, 52.0].map(|v: f64| (v * ui_of(client)).ceil() as i32);
            for size in [120.0, 200.0, 236.5, 400.0, 640.0] {
                for place in [None, Some((0.0, 100.0)), Some((100.0, 100.0)), Some((37.31, 61.907)), Some((12.345, 97.777)), Some((60.0, 93.1))] {
                    let start = Settings { size, x: place.map(|p| p.0), y: place.map(|p| p.1), ..Settings::default() };
                    for (was, then) in some.into_iter().flat_map(|a| some.map(|b| (a, b))) {
                        let spot = shown(&start, client, was);
                        let ats = CORNERS.map(|(right, under)| end((spot.0 + 2, spot.1 + 2, spot.2 - 4, 0), right, under)).into_iter().chain([(spot.0 + spot.2 / 2, spot.1 + spot.2 / 2)]);
                        for at in ats {
                            let what = || format!("{w}x{h}, size {size} at {place:?}, words {was} then {then}, clicked at {at:?}");
                            let mut g = Game::on(client, start.clone(), was);
                            g.comes(at).press(at).words(then).to(at).up();
                            assert_eq!((&g.s, g.hand.changed, g.hand.held), (&start, None, None), "{}", what());
                            // the other words are there as the press is told
                            let mut g = Game::on(client, start.clone(), was);
                            g.comes(at).spot.as_mut().unwrap().3 = then;
                            g.press(at).to(at).up();
                            assert_eq!((&g.s, g.hand.changed, g.hand.held), (&start, None, None), "{}, told late", what());
                        }
                        // moved along the foot
                        if place == Some((0.0, 100.0)) {
                            let at = (spot.0 + spot.2 / 2, spot.1 + spot.2 / 2);
                            let mut g = Game::on(client, start.clone(), was);
                            g.comes(at).press(at).to((at.0 + 1, at.1)).to((at.0 + 9, at.1)).up();
                            assert_eq!((g.map(), g.s.y), ((spot.0 + 9, client.1 + h - spot.2, spot.2), Some(100.0)), "{w}x{h}, size {size}, words {was}");
                        }
                    }
                }
            }
        }
    }

    /// Words come up, or get longer, under a map whose lower corner is in the hand at the picture's foot: it gets smaller, and
    /// the corner that stays stays. Once they are gone it is as large as the mouse has it.
    #[test]
    fn words_that_come_up_leave_the_corner_that_stays() {
        for (client, by) in [((0, 0, 1920, 1080), 1), ((-7, 31, 1920, 1080), 1), ((0, 0, 3840, 2160), 2)] {
            for (right, under) in CORNERS {
                for (was, then) in [(0, 28), (0, 52), (28, 52), (52, 0)].map(|(a, b)| (a * by, b * by)) {
                    let mut g = Game::on(client, Settings { x: Some(40.0), y: Some(68.8), ..Settings::default() }, was);
                    let start = g.spot.unwrap();
                    let (at, stays) = (end(start, right, under), end(start, !right, !under));
                    let out = |by: i32| (at.0 + if right { by } else { -by }, at.1 + if under { by } else { -by });
                    g.press(at).to(out(1)).to(out(9000));
                    let largest = g.spot.unwrap().2;
                    g.words(then);
                    let now = g.spot.unwrap();
                    assert_eq!(end(now, !right, !under), stays, "right {right}, under {under}, {was} then {then}");
                    assert!(now.1 + now.2 + then <= client.1 + client.3, "{now:?}");
                    assert_eq!(now.2, if under { largest - (then - was).max(0) } else { largest }, "right {right}, under {under}, {was} then {then}");
                    let room = g.hand.room((now.0, now.1, now.2, now.2 + then));
                    assert!(room.1 >= client.1 && room.1 + room.3 <= client.1 + client.3, "the window stays in the picture: {room:?}");
                    g.words(was);
                    assert_eq!((g.spot.unwrap().2, end(g.spot.unwrap(), !right, !under)), (largest, stays));
                }
            }
        }
    }

    /// A map or its corner held by a mouse that stands, while something else changes how it is shown: Shift and the wheel, words
    /// that come up or go. With its first move, and with every one after, it goes on from where it is shown.
    #[test]
    fn what_is_held_goes_on_from_where_it_is_shown() {
        for (w, h) in SCREENS {
            let client = (-7, 31, w, h);
            let some = [0.0, 28.0, 52.0].map(|v: f64| (v * ui_of(client)).ceil() as i32);
            for (y, was, then, wheel) in [40.0, 100.0].into_iter().flat_map(|y| some.into_iter().flat_map(move |a| some.into_iter().flat_map(move |b| [0, 1, 6].map(|n| (y, a, b, n))))) {
                let start = Settings { x: Some(40.0), y: Some(y), ..Settings::default() };
                let spot = shown(&start, client, was);
                let what = || format!("{w}x{h}, at {y}%, words {was} then {then}, the wheel {wheel} times");
                // the map, in the hand still, and moved before
                for before in [0, 1] {
                    let at = (spot.0 + spot.2 / 2, spot.1 + spot.2 / 2);
                    let mut g = Game::on(client, start.clone(), was);
                    g.comes(at).press(at).to((at.0 + before, at.1));
                    g.now.shift = true;
                    for _ in 0..wheel {
                        g.turn(&[(Mouse::WheelUp, (at.0 + before, at.1))]);
                    }
                    g.now.shift = false;
                    g.words(then);
                    let (is, x) = (g.spot.unwrap(), at.0 + before);
                    assert_eq!(is.2, side_at(400.0 + 20.0 * f64::from(wheel), client) as i32, "{}", what());
                    assert_eq!(g.to((x + 1, at.1)).spot.unwrap(), (is.0 + 1, is.1, is.2, then), "{}", what());
                    assert_eq!(g.to((x + 3, at.1 - 2)).spot.unwrap(), (is.0 + 3, is.1 - 2, is.2, then), "{}", what());
                }
                // a corner in the hand still: a pixel out or in is a pixel of the map, where there is room
                if wheel > 0 {
                    continue;
                }
                for (right, under) in CORNERS {
                    let at = end((spot.0 + 2, spot.1 + 2, spot.2 - 4, 0), right, under);
                    let mut g = Game::on(client, start.clone(), was);
                    g.comes(at).press(at).words(then);
                    let is = g.spot.unwrap();
                    g.to((at.0 + if right { -3 } else { 3 }, at.1 + if under { -3 } else { 3 }));
                    let now = g.spot.unwrap();
                    assert_eq!((now.2, end(now, !right, !under)), (is.2 - 3, end(is, !right, !under)), "{}, right {right}, under {under}", what());
                }
            }
        }
    }

    /// A click that shakes by a pixel, at the picture's foot with words under the map that change meanwhile: the map is at the
    /// foot once they are gone. And one dragged down there is no higher than it was shown.
    #[test]
    fn a_click_that_shakes_doesnt_lose_the_foot() {
        for (w, h) in SCREENS {
            let client = (-7, 31, w, h);
            let some = [0.0, 28.0, 52.0].map(|v: f64| (v * ui_of(client)).ceil() as i32);
            let start = Settings { x: Some(40.0), y: Some(100.0), ..Settings::default() };
            for (was, then, down) in some.into_iter().flat_map(|a| some.into_iter().flat_map(move |b| [0, 1, 3].map(|d| (a, b, d)))) {
                let spot = shown(&start, client, was);
                let at = (spot.0 + spot.2 / 2, spot.1 + spot.2 / 2);
                for late in [false, true] {
                    let mut g = Game::on(client, start.clone(), was);
                    g.comes(at).press(at);
                    if late {
                        g.words(then).to((at.0 + 1, at.1 + down)).up();
                    } else {
                        g.to((at.0 + 1, at.1 + down)).words(then).up();
                    }
                    assert_eq!((g.s.y, g.map().0), (Some(100.0), spot.0 + 1), "{w}x{h}, words {was} then {then}, {down} px down, late {late}");
                }
            }
        }
    }

    /// The same with a game run as administrator, where all that is known of the button is that the map's window has the
    /// mouse: words that come up under a corner that was pulled leave the one that stays, before the mouse moves again. And the
    /// map goes only where the mouse is told to be: nobody may have said that it was let go of.
    #[test]
    fn words_leave_the_corner_that_stays_as_administrator_too() {
        let mut g = Game::on(CLIENT, Settings { x: Some(40.0), y: Some(80.0), ..Settings::default() }, 0);
        let start = g.spot.unwrap();
        let at = end(start, true, true);
        g.now = Now { at: Some(at), ours: true, ..Now::default() };
        g.turn(&[(Mouse::Down, at)]).to((at.0 + 500, at.1 + 500));
        let largest = g.spot.unwrap().2;
        assert_eq!(start.1 + largest, 1080);
        assert_eq!(g.words(28).spot.unwrap(), (start.0, start.1, largest - 28, 28));
        assert_eq!(g.to((at.0 + 501, at.1 + 501)).spot.unwrap(), (start.0, start.1, largest - 28, 28));
        assert_eq!(g.words(0).spot.unwrap(), (start.0, start.1, largest, 0));
        g.now.at = Some((at.0 - 100, at.1 - 100));
        assert_eq!(g.turn(&[]).spot.unwrap().2, largest, "nothing was told of that");
    }

    /// The hand, the main loop and the page at one settings file: what the hand did last is not taken back by what is read
    /// from the file, and what the page writes arrives, whenever that is.
    #[test]
    fn the_file_takes_nothing_back_from_the_hand() {
        use crate::settings::{File, keep_hand};
        let data = std::env::temp_dir().join(format!("overworld-back-{}", std::process::id()));
        std::fs::create_dir_all(&data).unwrap();
        let _ = std::fs::remove_file(data.join("settings.json"));
        let mut file = File::open(&data);
        let mut s = file.now.clone();
        let mut hand = Hand::default();
        // one look: the settings as main.rs left them, one turn of the wheel or none, and the hand rested or not
        let look = |hand: &mut Hand, s: &mut Settings, wheel: bool, rested: bool| {
            hand.read(s);
            if wheel {
                s.zoom = ((s.zoom * 1.15).clamp(0.3, 4.0) * 100.0).round() / 100.0;
                hand.changed = Some(Instant::now());
            }
            if rested {
                hand.changed = hand.changed.and_then(|_| Instant::now().checked_sub(Duration::from_millis(500)));
            }
            let change = hand.done(s);
            if let Some(c) = &change {
                keep_hand(&data, c).unwrap();
            }
            change.is_some()
        };
        // (the file's time is that fine only: a change right after another would not be seen)
        let read = |file: &mut File, s: &mut Settings| { std::thread::sleep(Duration::from_millis(20)); if file.reload() { *s = file.now.clone(); } };
        let page = |key: &str, value: serde_json::Value| {
            let mut all: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(data.join("settings.json")).unwrap()).unwrap();
            all[key] = value;
            std::thread::sleep(Duration::from_millis(20));
            std::fs::write(data.join("settings.json"), all.to_string()).unwrap();
        };
        look(&mut hand, &mut s, false, false);
        // every turn of the wheel counts, kept in the file as the next one comes, and the file read in between
        for zoom in [0.57, 0.66, 0.76, 0.87] {
            look(&mut hand, &mut s, true, false);
            read(&mut file, &mut s);
            look(&mut hand, &mut s, false, false);
            assert_eq!(s.zoom, zoom);
            assert!(look(&mut hand, &mut s, false, true));
        }
        // the page saves something else while the hand is at it: that arrives, and the hand's stays
        look(&mut hand, &mut s, true, false);
        page("lumin", false.into());
        read(&mut file, &mut s);
        look(&mut hand, &mut s, false, false);
        assert_eq!((s.zoom, s.lumin), (1.0, false));
        // and its size: read before the hand's is kept, or only after
        page("size", 500.into());
        read(&mut file, &mut s);
        look(&mut hand, &mut s, false, false);
        assert_eq!((s.zoom, s.size), (1.0, 500.0));
        page("size", 520.into());
        assert!(look(&mut hand, &mut s, false, true));
        read(&mut file, &mut s);
        look(&mut hand, &mut s, false, false);
        assert_eq!((s.zoom, s.size, s.lumin), (1.0, 520.0, false));
        // the hand at rest: whatever the page writes is so, back to what it was before the hand too
        for (zoom, size) in [(0.87, 400.0), (0.5, 500.0), (1.0, 520.0)] {
            page("zoom", zoom.into());
            page("size", size.into());
            read(&mut file, &mut s);
            look(&mut hand, &mut s, false, false);
            assert_eq!((s.zoom, s.size), (zoom, size));
        }
        // dragged, kept, and put back where it starts right after, before the program has read the file again
        assert!(drag(&mut s, CLIENT, (100, 100)));
        hand.changed = Some(Instant::now());
        assert!(look(&mut hand, &mut s, false, true));
        page("x", serde_json::Value::Null);
        page("y", serde_json::Value::Null);
        read(&mut file, &mut s);
        look(&mut hand, &mut s, false, false);
        assert_eq!((s.x, s.y), (None, None));
        read(&mut file, &mut s);
        assert_eq!(s, file.now);
        let _ = std::fs::remove_dir_all(&data);
    }

    /// Whatever ends a hold, on the map or on its corner, the map stays as it was then and nothing sticks to the mouse; and
    /// the next press takes hold again.
    #[test]
    fn a_hold_is_over_whatever_ends_it() {
        // the map by its middle, and by its lower right corner; where the mouse goes with it, and what the map is then
        for (from, to, then) in [((241, 668), (281, 678), (81, 478, 400)), ((438, 865), (468, 895), (41, 468, 430))] {
            type End = fn(&mut Game);
            let ends: [(&str, End); 8] = [
                ("the button up", |g| { let at = g.now.at.unwrap(); (g.now.button, g.now.ours) = (false, false); g.turn(&[(Mouse::Up, at)]); }),
                ("the button up over the game, which Windows doesn't say", |g| { (g.now.at, g.now.button) = (Some((900, 200)), false); g.turn(&[]); }),
                // the game has its mouse again, and puts it in the middle of its window
                ("Alt up", |g| { (g.now.at, g.now.alt) = (Some((960, 540)), false); g.turn(&[(Mouse::Move, (960, 540))]); }),
                ("the cursor gone", |g| { g.now.at = None; g.turn(&[(Mouse::Move, (960, 540))]); }),
                ("the map gone, a loading screen", |g| { g.spot = None; g.turn(&[(Mouse::Move, (960, 540))]); }),
                ("locked on the page", |g| { g.s.locked = true; g.now.at = Some((700, 700)); g.turn(&[(Mouse::Move, (700, 700))]); g.s.locked = false; }),
                ("another window has the mouse", |g| { (g.now.at, g.now.ours) = (Some((900, 200)), false); g.turn(&[]); }),
                ("the game closed", |g| { (g.spot, g.now) = (None, Now::default()); g.turn(&[]); }),
            ];
            for (what, end) in ends {
                let mut g = Game::new();
                g.press(from).to(to);
                assert_eq!((g.map(), g.hand.held.is_some(), g.hand.framed, g.hand.through), (then, true, true, Some(false)), "{what}");
                end(&mut g);
                assert_eq!((g.map(), g.hand.held), (then, None), "{what}");
                assert!(g.hand.changed.is_some(), "{what}: to be put into the file");
                // the button still down, or pressed on something else: the map stays where it is, back in sight too
                (g.spot, g.now) = (Some(shown(&g.s, CLIENT, 0)), Now { at: Some((1000, 300)), button: true, alt: true, ours: false, shift: false });
                g.turn(&[(Mouse::Move, (1000, 300))]).to((950, 340));
                assert_eq!((g.map(), g.hand.held, g.hand.framed, g.hand.looks, g.hand.through), (then, None, false, Pointer::Plain, Some(true)), "{what}");
                g.press((then.0 + 200, then.1 + 200)).to((then.0 + 210, then.1 + 200));
                assert_eq!(g.map(), (then.0 + 10, then.1, then.2), "{what}: taken again");
            }
        }
    }

    /// A corner is pulled beside the map, over the game: where Windows tells the map's window nothing of the mouse there,
    /// the map goes with it all the same.
    #[test]
    fn a_corner_follows_the_mouse_where_windows_tells_nothing_of_it() {
        let mut g = Game::new();
        g.press((438, 865));
        for (at, side) in [((460, 887), 422), ((538, 965), 500), ((3000, 3000), 612), ((400, 827), 362)] {
            g.now.at = Some(at);
            g.turn(&[]);
            assert_eq!(g.map(), (41, 468, side), "{at:?}");
        }
        // And where only Windows' telling is to be had (a game run as administrator: Windows keeps the keys and buttons
        // pressed over it to itself), that does, as before.
        let mut g = Game::new();
        g.now = Now { at: Some((438, 865)), ..Now::default() };
        g.turn(&[(Mouse::Down, (438, 865))]).turn(&[(Mouse::Move, (468, 895))]).turn(&[]);
        assert_eq!((g.map(), g.hand.held.is_some()), ((41, 468, 430), true));
        g.turn(&[(Mouse::Move, (470, 897)), (Mouse::Up, (470, 897)), (Mouse::Move, (600, 600))]);
        assert_eq!((g.map(), g.hand.held), ((41, 468, 432), None));
    }

    /// A click on a corner changes nothing: not the map, not where it starts, nothing for the file. Two at once, the second
    /// held on to, are a click and a pull.
    #[test]
    fn a_click_on_a_corner_changes_nothing() {
        let mut g = Game::new();
        for at in [(43, 470), (438, 470), (43, 865), (438, 865)] {
            g.press(at).to(at).turn(&[(Mouse::Up, at)]);
            assert_eq!((&g.s, g.hand.changed.is_none(), g.hand.held), (&Settings::default(), true, None), "{at:?}");
        }
        // (the second is a double click to Windows, for which the window's messages don't ask for the mouse: layered.rs)
        (g.now.at, g.now.button, g.now.ours) = (Some((438, 865)), true, false);
        g.turn(&[(Mouse::Down, (438, 865)), (Mouse::Up, (438, 865)), (Mouse::Double, (438, 865))]).to((448, 875));
        assert_eq!(g.map(), (41, 468, 410));
        (g.now.at, g.now.button) = (Some((500, 900)), false);
        g.turn(&[]);
        assert_eq!((g.map(), g.hand.held), ((41, 468, 410), None));
        // the same of the map itself, at the picture's foot too, where words under it push it up
        let mut g = Game::new();
        (g.s.x, g.s.y) = (Some(50.0), Some(100.0));
        g.spot = Some(shown(&g.s, CLIENT, 52));
        assert_eq!(g.spot, Some((760, 628, 400, 52)));
        g.press((960, 828)).to((960, 828)).turn(&[(Mouse::Up, (960, 828))]);
        assert_eq!((g.s.x, g.s.y, g.hand.changed), (Some(50.0), Some(100.0), None));
        g.press((960, 828)).to((961, 828));
        assert_eq!(g.spot, Some((761, 628, 400, 52)));
    }

    /// The frame shows while the mouse can take hold of the map, and the pointer at its corners is a window's: 22 px of
    /// 1080p into the map, and as far beside it where the window goes on, under it with the words.
    #[test]
    fn the_frame_and_the_pointer_say_what_the_mouse_can_do() {
        let mut g = Game::new();
        let at = |g: &mut Game, at: Option<(i32, i32)>| { g.now.at = at; g.turn(&[]); (g.hand.framed, g.hand.looks, g.hand.through == Some(false)) };
        let (off, plain) = ((false, Pointer::Plain, false), (true, Pointer::Plain, true));
        let (falls, rises) = ((true, Pointer::Falls, true), (true, Pointer::Rises, true));
        assert_eq!([at(&mut g, Some((1000, 300))), at(&mut g, None), at(&mut g, Some((40, 500))), at(&mut g, Some((241, 868)))], [off; 4]);
        assert_eq!([at(&mut g, Some((241, 668))), at(&mut g, Some((41, 668))), at(&mut g, Some((63, 489))), at(&mut g, Some((62, 490)))], [plain; 4]);
        assert_eq!([at(&mut g, Some((41, 468))), at(&mut g, Some((62, 489))), at(&mut g, Some((440, 867))), at(&mut g, Some((419, 846)))], [falls; 4]);
        assert_eq!([at(&mut g, Some((440, 468))), at(&mut g, Some((419, 489))), at(&mut g, Some((41, 867))), at(&mut g, Some((62, 846)))], [rises; 4]);
        // the words' room under the map: at its ends the corners, between them nothing; and nothing where there are none
        assert_eq!(at(&mut g, Some((50, 880))), off);
        g.spot = Some(shown(&g.s, CLIENT, 28));
        assert_eq!([at(&mut g, Some((50, 880))), at(&mut g, Some((430, 880))), at(&mut g, Some((241, 880))), at(&mut g, Some((50, 892)))], [rises, falls, off, off]);
        g.spot = Some(shown(&g.s, CLIENT, 0));
        // the pin menu open: a click there is the menu's, on a corner too
        g.hand.popup = Some((100, 500, 200, 28));
        assert_eq!(at(&mut g, Some((440, 867))), plain);
        g.press((440, 867));
        assert_eq!((g.hand.pick, g.hand.held), (Some(false), None));
        (g.hand.popup, g.now.button, g.now.ours) = (None, false, false);
        // locked: nothing. Unlocked on the page: the frame always
        g.s.locked = true;
        assert_eq!([at(&mut g, Some((241, 668))), at(&mut g, Some((440, 867)))], [off; 2]);
        g.free = true;
        assert_eq!([at(&mut g, Some((1000, 300))), at(&mut g, None)], [(true, Pointer::Plain, false); 2]);
        assert_eq!(at(&mut g, Some((440, 867))), falls);
        // the pointer of the corner in the hand, wherever the mouse goes
        g.press((440, 867)).to((900, 300));
        assert_eq!((g.hand.looks, g.hand.through), (Pointer::Falls, Some(false)));
        g.turn(&[(Mouse::Up, (900, 300))]);
        assert_eq!((g.hand.looks, g.hand.through, g.hand.framed), (Pointer::Plain, Some(true), true));
    }

    /// The wheel and the right button do what they did, but for what would get in the way of a corner in the hand.
    #[test]
    fn the_wheel_and_the_menu_are_as_they_were() {
        let mut g = Game::new();
        g.to((241, 668)).turn(&[(Mouse::WheelUp, (241, 668)), (Mouse::Right, (241, 668))]);
        assert_eq!((g.s.zoom, g.s.size, g.hand.right.take()), (0.57, 400.0, Some((241, 668))));
        g.now.shift = true;
        g.turn(&[(Mouse::WheelDown, (241, 668))]);
        assert_eq!((g.s.zoom, g.map()), (0.57, (51, 478, 380)));
        // on a corner, not held: the same
        g.to((52, 479)).turn(&[(Mouse::WheelUp, (52, 479))]);
        assert_eq!(g.map(), (41, 468, 400));
        g.press((440, 867)).to((450, 877)).turn(&[(Mouse::WheelUp, (450, 877)), (Mouse::Right, (450, 877))]);
        assert_eq!((g.s.zoom, g.map(), g.hand.right), (0.57, (41, 468, 410), None));
        g.now.shift = false;
        g.turn(&[(Mouse::WheelDown, (450, 877))]);
        assert_eq!((g.s.zoom, g.map()), (0.5, (41, 468, 410)));
    }

    /// What the frame draws, round a round map and a square one: its colour, how thick and how long at 1080p and 4K, and
    /// nothing else of the picture changed, but that it is more than nothing wherever the mouse can take hold of the map.
    #[test]
    fn the_frame_as_it_is_drawn() {
        let own = [98, 217, 179, 255];
        for (ui, side, thin, thick, long) in [(1.0, 400usize, 1usize, 3usize, 18usize), (2.0, 800, 2, 6, 35), (2.0, 1280, 2, 6, 35), (0.5333, 80, 1, 3, 12), (1.0, 120, 1, 3, 18)] {
            for circle in [true, false] {
                let (high, near) = (side + 28, near(side, ui));
                let (mask, mut was) = (shape(side, circle), vec![0u8; side * high * 4]);
                was.chunks_exact_mut(4).zip(&mask).for_each(|(p, &m)| p.copy_from_slice(&[m / 2, m / 3, m / 4, m]));
                let mut out = was.clone();
                framed(&mut out, side, ui);
                solid(&mut out, &mask, side, ui, 2);
                let what = format!("{side} px, round {circle}");
                assert!(out.chunks_exact(4).all(|p| p[..3].iter().all(|c| *c <= p[3])), "{what}: more colour than cover");
                for (y, (row, before)) in out.chunks_exact(side * 4).zip(was.chunks_exact(side * 4)).enumerate() {
                    for (x, (p, before)) in row.chunks_exact(4).zip(before.chunks_exact(4)).enumerate() {
                        // how far from the nearest edge of the square, along each axis
                        let (dx, dy) = (x.min(side - 1 - x), if y < side { y.min(side - 1 - y) } else { usize::MAX });
                        if dx < long && dy < thick || dx < thick && dy < long {
                            assert_eq!(p, own, "{what}: a corner's mark at {x},{y}");
                        } else if dy < side && dx.min(dy) < thin {
                            assert!(p[3] >= 178 && p[1] > p[0] && p[1] > p[2], "{what}: the line at {x},{y}: {p:?}");
                        } else if y < side || y < side + near && dx < near {
                            assert_eq!((&p[..3], p[3]), (&before[..3], before[3].max(2)), "{what}: {x},{y}");
                        } else {
                            assert_eq!(p, [0; 4], "{what}: {x},{y}, under the map");
                        }
                    }
                }
                assert!((14..=44).contains(&near) && near * 10 <= side * 3, "{what}: {near}");
            }
        }
    }

    /// In the graphics card's window the map is where it belongs, whether that is as large as the map or, a corner in the
    /// hand, as large as it can get; as strong as it is set, and nothing beside it.
    #[test]
    fn the_map_lies_in_its_place_in_a_larger_window() {
        let (side, high) = (90usize, 104usize);
        let out: Vec<u8> = (0..side * high * 4).map(|i| (i * 31 % 251) as u8).collect();
        for (room, map) in [((300, 200, 90, 104), [0, 0, 90, 104]), ((180, 90, 210, 224), [120, 110, 210, 214]), ((300, 90, 210, 224), [0, 110, 90, 214])] {
            let f = Frame::of(&out, (300, 200, side as i32, high as i32), room, 0.5);
            assert_eq!((f.size, f.map, f.rgba.len()), ((room.2 as usize, room.3 as usize), map, (room.2 * room.3 * 4) as usize));
            for (i, p) in f.rgba.chunks_exact(4).enumerate() {
                let (x, y) = (i % f.size.0, i / f.size.0);
                let there = (map[0]..map[2]).contains(&x) && (map[1]..map[3]).contains(&y);
                let own = there.then(|| &out[((y - map[1]) * side + x - map[0]) * 4..][..4]);
                assert_eq!(p, own.map_or([0; 4], |o| std::array::from_fn(|c| o[c] / 2)), "{x},{y} of {room:?}");
            }
        }
    }

    /// What the example says fits on the smallest map: how to move it and how to resize it, at least; everything from the
    /// size it starts with on.
    #[test]
    fn the_examples_words_fit_on_the_smallest_map() {
        for (w, h) in SCREENS {
            let client = (0, 0, w, h);
            let ui = ui_of(client) as f32;
            for size in 0..=52 {
                let side = side_at(120.0 + 10.0 * f64::from(size), client);
                let (top, high, lines, words) = lines(side, ui);
                assert!(lines >= 2 && top + lines * high < side && high as f32 >= 12.9f32.max(16.9 * ui).min(side as f32 * 0.17), "{w}x{h}, {side} px: {lines} lines of {high}");
                let wide = SAYS.iter().take(lines).map(|s| text::measure(s, words * f64::from(ui)).0).fold(0.0, f64::max);
                assert!(wide <= side as f64 * 0.9 && words * f64::from(ui) >= 7.9, "{w}x{h}, {side} px: {wide:.0} px of words {words:.1} large");
                assert!(120.0 + 10.0 * f64::from(size) < Settings::default().size || lines == SAYS.len(), "{w}x{h}, {side} px: {lines}");
                // (drawn at whatever size: small, large and odd ones)
                if size < 6 || size % 9 == 0 {
                    let mut out = vec![0u8; side * side * 4];
                    example(&Settings::default(), side, &shape(side, size % 2 == 0), ui, &mut out);
                }
            }
        }
    }

    /// The shape as it was made up to 0.5.19, pixel by pixel: what `shape` must equal.
    fn shape_pixel_by_pixel(side: usize, circle: bool) -> Vec<u8> {
        let r = side as f64 / 2.0;
        let corner = if circle { r } else { r * 0.12 };
        (0..side * side).map(|i| {
            let (x, y) = (((i % side) as f64 + 0.5 - r).abs(), ((i / side) as f64 + 0.5 - r).abs());
            let (dx, dy) = ((x - (r - corner)).max(0.0), (y - (r - corner)).max(0.0));
            ((corner - dx.hypot(dy) - 0.5).clamp(0.0, 1.0) * 255.0) as u8
        }).collect()
    }

    #[test]
    fn the_shape_is_the_one_made_pixel_by_pixel() {
        for side in (80..=140).chain([213, 266, 267, 400, 533, 800, 801, 1280]) {
            for circle in [true, false] {
                assert!(shape(side, circle) == shape_pixel_by_pixel(side, circle), "{side} px, round {circle}");
            }
        }
    }

    /// A made-up world: land, sand, water and woods as waves have them, and pins of two colours all over it.
    fn made_up() -> World {
        use crate::world::{Kind, Pin};
        let (w, h) = (1700usize, 1700usize);
        let mut data = vec![0u8; w * h * 3];
        for (i, p) in data.chunks_exact_mut(3).enumerate() {
            let (x, y) = ((i % w) as f32, (i / w) as f32);
            let hill = (x * 0.021).sin() + (y * 0.017 + 1.3).sin() + ((x + y) * 0.013).sin() + 0.35 * (x * 0.09 + (y * 0.05).sin()).sin() * (y * 0.08).cos();
            let grain = ((x * 1.7).sin() * (y * 2.3).cos() * 6.0) as i32;
            let c: [i32; 3] = if hill < -1.0 { [70, 128, 158] } else if hill < -0.8 { [198, 182, 132] } else if hill < 0.9 { [104, 142, 82] } else if hill < 1.8 { [74, 112, 66] } else { [136, 126, 112] };
            p.copy_from_slice(&[(c[2] + grain) as u8, (c[1] + grain) as u8, (c[0] + grain) as u8]);
        }
        let pin = |i: usize| Pin { x: ((i * 617) % w) as f32, y: ((i * 389 + 40) % h) as f32, layer: if i % 3 == 0 { "ambers" } else { "misc" }.into(), icon: usize::from(i % 3 != 0), kind: usize::from(i % 3 != 0),
            key: format!("k@{i}"), respawn: Some(crate::world::NEVER), check: None, height: None, badge: None, rematch: 0, when: vec![] };
        let kind = |layer: &str, name: &str| Kind { id: format!("{layer}|{name}"), name: name.into(), layer: layer.into() };
        let mut world = World::of(&crate::world::REGIONS[0], (0..260).map(pin).collect(), vec![kind("ambers", "Lumin Amber"), kind("misc", "Pathfinder")]);
        world.art = Arc::new(Mat { w, h, c: 3, data });
        world.icons = [(255, 178, 74), (150, 120, 226)].into_iter().map(|(r, g, b)| {
            let mut p = Pixmap::new(48, 48)?;
            let disc = PathBuilder::from_circle(24.0, 24.0, 21.0)?;
            p.fill_path(&disc, &paint(Color::from_rgba8(r, g, b, 255)), FillRule::Winding, Transform::identity(), None);
            p.stroke_path(&disc, &paint(Color::from_rgba8(255, 255, 255, 255)), &Stroke { width: 4.0, ..Stroke::default() }, Transform::identity(), None);
            Some(p)
        }).collect();
        world
    }

    /// A sheet does for a smaller map and for a larger one as far as it reaches, wherever on the screen the map is, and what
    /// is shown of it is the same picture; for another zoom or other pins it doesn't.
    #[test]
    fn a_sheet_does_for_a_map_of_another_size() {
        let world = made_up();
        let look = |s: Settings| Look::new(&s, &world, (0, 0, 1920, 1080), 0, 0);
        let of = |size: f64| look(Settings { size, ..Settings::default() });
        let at = (840.3, 851.8);
        let none = HashSet::new();
        for turn in [false, true] {
            let of = |size: f64| look(Settings { size, turn, ..Settings::default() });
            let sheet = Sheet::make(&world, of(300.0), at, &none, &none, &[]);
            assert!([120.0, 299.0, 300.0, 301.0, 400.0].iter().all(|s| sheet.holds(&of(*s), at)), "turning {turn}");
            assert!(![460.0, 640.0].iter().any(|s| sheet.holds(&of(*s), at)), "turning {turn}");
            // for the map it was made for it is good as far on as ever
            let on = |far: f64| (at.0 + far * 300.0 / sheet.look.scale, at.1);
            assert!(sheet.holds(&of(300.0), on(0.265)) && !sheet.holds(&of(300.0), on(0.275)), "turning {turn}");
            assert!(sheet.holds(&of(200.0), on(0.4)) && !sheet.holds(&of(400.0), on(0.265)), "turning {turn}");
        }
        let sheet = Sheet::make(&world, of(300.0), at, &none, &none, &[]);
        let start = Settings { size: 300.0, ..Settings::default() };
        assert!(sheet.holds(&look(Settings { x: Some(12.0), y: Some(90.0), ..start.clone() }), at), "moved");
        assert!(!sheet.holds(&look(Settings { zoom: 0.58, ..start.clone() }), at) && !sheet.holds(&look(Settings { lumin: false, ..start.clone() }), at));
        assert!(!sheet.holds(&Look { route: 1, ..of(300.0) }, at) && !sheet.holds(&Look { marks: 1, ..of(300.0) }, at) && !sheet.holds(&Look { scene: 1, ..of(300.0) }, at));
        // the same picture from this sheet, from one of the map's own size, and place by place (a hair turned: `frame` then
        // goes by each pixel)
        for size in [160.0, 301.0, 420.0] {
            let look = of(size);
            let side = look.side;
            let mask = shape(side, true);
            let own = Sheet::make(&world, look.clone(), at, &none, &none, &[]);
            let show = |sheet: &Sheet, turn: f64| { let mut out = vec![0u8; side * side * 4]; frame(sheet, &look, &mask, at, turn, &mut out); out };
            let (this, theirs, slow) = (show(&sheet, 0.0), show(&own, 0.0), show(&sheet, 1e-9));
            for (name, other) in [("its own", &theirs), ("place by place", &slow)] {
                let off: Vec<u8> = this.iter().zip(other).map(|(a, b)| a.abs_diff(*b)).collect();
                let mean = off.iter().map(|d| f64::from(*d)).sum::<f64>() / off.len() as f64;
                assert!(mean < 1.5, "{size}, {name}: {mean:.2} on average, {} at the most", off.iter().max().unwrap());
            }
        }
    }

    /// The map in a picture of the game that is made up as well, larger by `by`, for a look.
    fn over_a_game(map: &[u8], side: usize, by: u32) -> image::RgbImage {
        let (w, h, margin) = (side, map.len() / 4 / side, side / 8);
        let small = image::RgbImage::from_fn((w + 2 * margin) as u32, (h + 2 * margin) as u32, |x, y| {
            let down = y as f32 / (h + 2 * margin) as f32;
            let back = [126.0 + 40.0 * down, 164.0 - 8.0 * down, 188.0 - 110.0 * down];
            let (mx, my) = (x as i32 - margin as i32, y as i32 - margin as i32);
            if mx < 0 || my < 0 || mx >= w as i32 || my >= h as i32 {
                return image::Rgb(back.map(|v| v as u8));
            }
            let p = &map[(my as usize * w + mx as usize) * 4..][..4];
            image::Rgb(std::array::from_fn(|c| (f32::from(p[c]) + back[c] * (1.0 - f32::from(p[3]) / 255.0)).min(255.0) as u8))
        });
        image::imageops::resize(&small, small.width() * by, small.height() * by, image::imageops::FilterType::Nearest)
    }

    /// By hand (`OW_OUT`: a folder): the made-up map with its frame, round and square, at 1080p and 4K, with and without
    /// words; its corners close up; and the example of the page's button at its sizes.
    #[test]
    #[ignore]
    fn pictures_of_the_frame() {
        let out = std::path::PathBuf::from(std::env::var("OW_OUT").unwrap());
        std::fs::create_dir_all(&out).unwrap();
        let world = made_up();
        let at = (842.0, 760.0);
        let route = Shown { stops: vec![(at.0 + 160.0, at.1 - 110.0), (at.0 + 230.0, at.1 - 20.0)], name: "Lumin Amber".into(), hint: "] to mark as collected".into(), ..Shown::default() };
        for (name, client) in [("1080p", (0, 0, 1920, 1080)), ("4k", (0, 0, 3840, 2160))] {
            let ui = ui_of(client);
            for shape_is in ["circle", "square"] {
                let s = Settings { shape: shape_is.into(), ..Settings::default() };
                let side = side_of(&s, client);
                let mut p = picture(&world, &s, client, at, Some(60.0), Some(35.0), &route).unwrap();
                framed(p.data_mut(), side, ui);
                solid(p.data_mut(), &shape(side, shape_is == "circle"), side, ui, faintest(strength(false, s.opacity)));
                over_a_game(p.data(), side, 1).save(out.join(format!("map-{shape_is}-{name}.png"))).unwrap();
                // the upper left and the lower right corner, 48 px of 1080p each way, six times as large at 1080p
                let whole = over_a_game(p.data(), side, 1);
                let (cut, margin, by) = ((48.0 * ui) as u32, (side / 8) as u32, if ui < 1.5 { 6 } else { 3 });
                let mut two = image::RgbImage::new(cut * 2 * by + 12, cut * by);
                for (n, (x, y)) in [(margin - cut / 4, margin - cut / 4), (margin + side as u32 - cut * 3 / 4, margin + side as u32 - cut * 3 / 4)].into_iter().enumerate() {
                    let part = image::imageops::crop_imm(&whole, x, y, cut, cut).to_image();
                    let part = image::imageops::resize(&part, cut * by, cut * by, image::imageops::FilterType::Nearest);
                    image::imageops::replace(&mut two, &part, (n as u32 * (cut * by + 12)).into(), 0);
                }
                two.save(out.join(format!("corners-{shape_is}-{name}.png"))).unwrap();
            }
        }
        // the example, small to large, over one another in a row
        for (name, client) in [("1080p", (0, 0, 1920, 1080)), ("4k", (0, 0, 3840, 2160)), ("1024x768", (0, 0, 1024, 768))] {
            let ui = ui_of(client);
            let sizes = [120.0, 160.0, 200.0, 280.0, 400.0];
            let all: Vec<image::RgbImage> = ["square", "circle"].into_iter().flat_map(|shape_is| sizes.map(|size| {
                let s = Settings { shape: shape_is.into(), size, ..Settings::default() };
                let side = side_of(&s, client);
                let (mask, mut p) = (shape(side, shape_is == "circle"), vec![0u8; side * side * 4]);
                example(&s, side, &mask, ui as f32, &mut p);
                framed(&mut p, side, ui);
                solid(&mut p, &mask, side, ui, faintest(235));
                p.iter_mut().for_each(|v| *v = (u32::from(*v) * 235 / 255) as u8);
                over_a_game(&p, side, 1)
            })).collect();
            let (high, wide) = (all.iter().map(|i| i.height()).max().unwrap(), all[..sizes.len()].iter().map(|i| i.width() + 8).sum::<u32>());
            let mut sheet = image::RgbImage::from_pixel(wide, high * 2 + 8, image::Rgb([24, 26, 30]));
            for (n, row) in all.chunks(sizes.len()).enumerate() {
                let mut x = 0;
                for i in row {
                    image::imageops::replace(&mut sheet, i, x, (n as u32 * (high + 8)).into());
                    x += i64::from(i.width() + 8);
                }
            }
            sheet.save(out.join(format!("example-{name}.png"))).unwrap();
        }
    }

    /// By hand (`--release`, as it ships): what one step of a corner pulled costs at 4K, part by part, from the size the map
    /// starts with to the largest and back, with words under it; beside it what a frame of the map costs that stays as large
    /// as it is in the middle of that (the player walks). The windows are off the screen meanwhile. Each as it is drawn in
    /// its own window and, with Pickup Feed on Windows 10, in the graphics card's (`Face`); and the page's example.
    #[test]
    #[ignore]
    fn pull_cost() {
        crate::true_pixels();
        let client = (0, 0, 3840, 2160);
        let ui = ui_of(client);
        let world = made_up();
        let at = (842.0, 760.0);
        let route = Shown { stops: vec![(at.0 + 160.0, at.1 - 110.0)], name: "Lumin Amber".into(), hint: "] to mark as collected".into(), ..Shown::default() };
        let words = strip(&route, ui) as i32;
        let ms = |t: Instant| t.elapsed().as_secs_f64() * 1e3;
        // (the PC does other things meanwhile: the quickest tenth is nearest to what it takes by itself)
        let told = |mut v: Vec<f64>| { v.sort_by(f64::total_cmp); format!("{:5.2} at one in ten, {:5.2} in the middle, {:5.2} at nineteen in twenty, {:5.2} at the most", v[v.len() / 10], v[v.len() / 2], v[v.len() * 95 / 100], v[v.len() - 1]) };
        let win = Layered::new().unwrap();
        for (shape_is, turn) in [("square", false), ("circle", false), ("circle", true)] {
            // (its upper right corner, the way to the largest there is)
            let start = Settings { shape: shape_is.into(), turn, ..Settings::default() };
            let spot = shown(&start, client, words);
            let from = end(spot, true, false);
            let g = Grip::at(spot, client, from).unwrap();
            let largest = Look { side: g.most as usize, ..Look::new(&start, &world, client, 0, 0) };
            let t = Instant::now();
            let sheet = Sheet::make(&world, largest, at, &route.hidden, &route.done, &route.marks);
            println!("{shape_is}, turning {turn}: {} px to {} px; the sheet for all of it, once, on a thread of its own: {:.0} ms", spot.2, g.most, ms(t));
            for (face_on, pulled) in [(false, false), (false, true), (true, false), (true, true)] {
                let mut face = Face::default();
                if face_on && !face.ready(true) {
                    println!("  no window of the graphics card to be had here");
                    continue;
                }
                let mut surface = crate::surface::Surface::new();
                let mut parts: [Vec<f64>; 7] = Default::default();
                let (mut s, mut out, mut mask) = (start.clone(), vec![], vec![]);
                let steps = (g.most - spot.2) / 5;
                for i in (0..=steps).chain((0..steps).rev()) {
                    let all = Instant::now();
                    let t = Instant::now();
                    let i = if pulled { i } else { steps / 2 };
                    if pull(&mut s, client, &g, (from.0 + i * 5, from.1 - i * 5)) || mask.is_empty() {
                        mask = shape(side_of(&s, client), shape_is == "circle");
                    }
                    let look = Look::new(&s, &world, client, 0, 0);
                    assert!(sheet.holds(&look, at));
                    parts[0].push(ms(t));
                    let t = Instant::now();
                    let (side, high) = (look.side, look.side + words as usize);
                    out.resize(side * high * 4, 0);
                    compose(&world, &sheet, &look, &mask, at, Some(60.0), Some(35.0), client, &route, &mut out);
                    parts[1].push(ms(t));
                    if pulled {
                        let t = Instant::now();
                        framed(&mut out, side, ui);
                        parts[2].push(ms(t));
                    }
                    let (x, y) = place_of(&s, client, side, high);
                    let hand = Hand { held: pulled.then_some(Held::Corner(g)), ..Hand::default() };
                    let (off, place) = (|r: (i32, i32, i32, i32)| (r.0 - 20000, r.1 - 20000, r.2, r.3), (x, y, side as i32, high as i32));
                    let (place, room) = (off(place), off(hand.room(place)));
                    let t = Instant::now();
                    if face_on {
                        face.show(&out, place, room, s.opacity);
                        parts[3].push(ms(t));
                    } else {
                        let alpha = strength(false, s.opacity);
                        let cover = hand.cover(&mut out, &mask, side, ui, alpha);
                        assert!(surface.show(win.hwnd, &out, place, room, cover, alpha as u8));
                        parts[4].push(ms(t));
                    }
                    parts[5].push(ms(all));
                    let t = Instant::now();
                    while face.turn() {
                        std::thread::sleep(Duration::from_micros(300));
                    }
                    if face_on {
                        parts[6].push(ms(t));
                    }
                    layered::pump();
                }
                println!("  {}, {}: {}", if face_on { "with the graphics card's window" } else { "in its own window" }, if pulled { "a corner pulled" } else { "as large as it is" }, told(parts[5].clone()));
                for (name, v) in ["pulled, and the shape", "the map drawn", "the frame", "the card's window", "its own window"].into_iter().zip(parts.clone()).filter(|p| !p.1.is_empty()) {
                    println!("    {name:<22} {}", told(v));
                }
                if face_on {
                    println!("    (until it is seen, after that: {})", told(parts[6].clone()));
                }
                face.park();
            }
        }
        // the shape up to 0.5.19, for the difference
        for side in [800usize, 1280] {
            let (t, a) = (Instant::now(), shape_pixel_by_pixel(side, true));
            let (before, t) = (ms(t), Instant::now());
            assert!(shape(side, true) == a);
            println!("the round shape alone, {side} px: {:.2} ms, pixel by pixel {before:.2}", ms(t));
        }
        let (mut surface, mut v, room) = (crate::surface::Surface::new(), vec![], (-20000, -20000, 1280, 1280));
        for i in (0..96).chain((0..96).rev()) {
            let side = 800 + i * 5;
            let t = Instant::now();
            let mask = shape(side, true);
            let mut out = vec![0u8; side * side * 4];
            example(&Settings::default(), side, &mask, ui as f32, &mut out);
            framed(&mut out, side, ui);
            assert!(surface.show(win.hwnd, &out, (-20000, -20000, side as i32, side as i32), room, 2, 235));
            v.push(ms(t));
        }
        println!("the example, 800 px to 1275: {}", told(v));
        win.park();
    }

    /// Asked of Windows itself: with the frame showing, a round map's window gets the mouse all over it, at the four corners
    /// most of all, and at the lower two from under the map; as faint as the player can set it and as faint as it is under
    /// the graphics card's window (`Face`). Not between them in the words' room; and without the frame, not beside the map.
    #[cfg(windows)]
    fn gets_the_mouse(corner: (i32, i32)) {
        use windows_sys::Win32::Foundation::POINT;
        use windows_sys::Win32::UI::WindowsAndMessaging::WindowFromPoint;
        if !windows_tells((corner.0 - 16, corner.1 - 16)) {
            return;
        }
        let win = Layered::new().unwrap();
        win.click_through(false);
        let mut surface = crate::surface::Surface::new();
        for (ui, side) in [(1.0, 401usize), (2.0, 800)] {
            let high = side + (52.0 * ui) as usize;
            let (cx, cy) = (corner.0 - side as i32, corner.1 - high as i32);
            let hit = |x: usize, y: usize| unsafe { WindowFromPoint(POINT { x: cx + x as i32, y: cy + y as i32 }) as usize == win.hwnd };
            let at = (cx, cy, side as i32, high as i32);
            let mut show = |out: &[u8], strength: i32| assert!(surface.show(win.hwnd, out, at, at, 0, strength as u8));
            let near = near(side, ui);
            let (mask, mut round) = (shape(side, true), vec![0u8; side * high * 4]);
            round.chunks_exact_mut(4).zip(&mask).for_each(|(p, &m)| p.copy_from_slice(&[m / 2, m / 2, m / 2, m]));
            let far = side - 1;
            for (opacity, face) in [(1.0, false), (0.95, false), (0.5, false), (0.2, false), (0.95, true), (0.2, true)] {
                let what = format!("{side} px at {opacity}, under the other window {face}");
                show(&round, strength(face, opacity));
                assert!(![(3, 3), (far - 3, 3), (near, near), (3, far - 3), (3, side + 3)].iter().any(|p| hit(p.0, p.1)) && hit(side / 2, side / 2), "{what}: without the frame");
                let mut out = round.clone();
                framed(&mut out, side, ui);
                solid(&mut out, &mask, side, ui, faintest(strength(face, opacity)));
                show(&out, strength(face, opacity));
                let corner = |d: usize| [d, far - d];
                for x in [0, 4, near / 2, near - 1].into_iter().flat_map(corner) {
                    for y in [0, 4, near / 2, near - 1].into_iter().flat_map(corner).chain([side + 2, side + near - 1]) {
                        assert!(hit(x, y), "{what}: at a corner, {x},{y}");
                    }
                }
                for (x, y) in (0..side).step_by(23).flat_map(|x| (0..side).step_by(23).map(move |y| (x, y))) {
                    assert!(hit(x, y), "{what}: {x},{y}");
                }
                assert!(![(side / 2, side + 3), (near + 1, side + 3), (3, side + near + 1)].iter().any(|p| hit(p.0, p.1)), "{what}: under the map");
            }
        }
        win.park();
    }

    #[cfg(windows)]
    #[test]
    fn the_window_gets_the_mouse_all_over_the_frame() {
        crate::true_pixels();
        gets_the_mouse((-20000, -20000)); // (off the screen)
    }

    /// By hand: the same at the lower right corner of the first screen, for a moment. Not with the game in front.
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn the_window_gets_the_mouse_on_the_screen() {
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW};
        use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetSystemMetrics, GetWindowThreadProcessId, SM_CXSCREEN, SM_CYSCREEN};
        crate::true_pixels();
        let front = unsafe {
            let (mut id, mut name, mut len) = (0u32, [0u16; 1024], 1024u32);
            GetWindowThreadProcessId(GetForegroundWindow(), &mut id);
            let program = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, id);
            let ok = !program.is_null() && QueryFullProcessImageNameW(program, 0, name.as_mut_ptr(), &mut len) != 0;
            CloseHandle(program);
            ok.then(|| String::from_utf16_lossy(&name[..len as usize]))
        };
        match front {
            Some(program) if !program.to_lowercase().ends_with("\\aniimo.exe") => {
                let t = Instant::now();
                gets_the_mouse(unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) });
                println!("asked on the screen, {} ms", t.elapsed().as_millis());
            }
            _ => println!("NOT TRIED: the game is in front, or it can't be told what is"),
        }
    }

    /// What the drawing loop is told of the mouse: what a test's own did (`PLAYED`), while there is one.
    pub fn played(hwnd: usize, events: Vec<(usize, Mouse, i32, i32)>) -> Vec<(usize, Mouse, i32, i32)> {
        let mut played = PLAYED.lock().unwrap();
        let Some(p) = played.as_mut() else { return events };
        p.0 = hwnd;
        p.2.drain(..).map(|(what, x, y)| (hwnd, what, x, y)).collect()
    }

    /// The pictures of the map the drawing loop made: this only goes up. (What the page is told of them, `Drawn`, is of the last
    /// second: a test that got no turn in that one second waited for it in vain.)
    pub static PICTURES: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

    /// The windows of a test's own drawing loop share their class with the other tests', and with it the pointer.
    static CLASS: Mutex<()> = Mutex::new(());

    /// The drawing loop on a thread of its own, over a picture of the game off the screen, with a test's own mouse.
    #[cfg(windows)]
    struct Loop {
        sh: Arc<Shared>,
        settings: Arc<Mutex<Settings>>,
        saved: Arc<Mutex<Vec<Change>>>,
        run: Option<JoinHandle<()>>,
    }

    #[cfg(windows)]
    impl Loop {
        fn begin(client: Client, seen: Seen, placing: bool, way: Shown) -> Loop {
            let (sh, saved) = (Arc::new(Shared::default()), Arc::new(Mutex::new(vec![])));
            let settings = Arc::new(Mutex::new(Settings { shape: "circle".into(), ..Settings::default() }));
            *sh.window.lock().unwrap() = Some(client);
            *sh.seen.lock().unwrap() = seen;
            sh.placing.store(placing, Ordering::Relaxed);
            *PLAYED.lock().unwrap() = Some((0, Now::default(), vec![]));
            let (a, b, c, e) = (sh.clone(), settings.clone(), Arc::new(Mutex::new(way)), saved.clone());
            let run = Some(std::thread::spawn(move || run(a, b, c, Default::default(), |change| e.lock().unwrap().push(*change))));
            Loop { sh, settings, saved, run }
        }

        /// The mouse is so now, and did this since the last turn.
        fn mouse(&self, now: Now, did: &[Mouse]) {
            let mut played = PLAYED.lock().unwrap();
            let p = played.as_mut().unwrap();
            let at = now.at.unwrap_or_default();
            p.1 = now;
            p.2.extend(did.iter().map(|what| (*what, at.0, at.1)));
        }

        fn window(&self) -> usize {
            PLAYED.lock().unwrap().as_ref().unwrap().0
        }

        /// Whether the map's own window gets the mouse there.
        fn gets(&self, (x, y): (i32, i32)) -> bool {
            use windows_sys::Win32::{Foundation::POINT, UI::WindowsAndMessaging::WindowFromPoint};
            let on = unsafe { WindowFromPoint(POINT { x, y }) as usize };
            on != 0 && on == self.window()
        }

        /// The class's pointer, which the map's window has on it.
        fn pointer(&self) -> Option<Pointer> {
            use windows_sys::Win32::UI::WindowsAndMessaging::{GCLP_HCURSOR, GetClassLongPtrW, IDC_ARROW, IDC_SIZENESW, IDC_SIZENWSE, LoadCursorW};
            let now = unsafe { GetClassLongPtrW(self.window() as windows_sys::Win32::Foundation::HWND, GCLP_HCURSOR) };
            [(Pointer::Falls, IDC_SIZENWSE), (Pointer::Rises, IDC_SIZENESW), (Pointer::Plain, IDC_ARROW)].into_iter().find(|p| unsafe { LoadCursorW(std::ptr::null_mut(), p.1) } as usize == now).map(|p| p.0)
        }
    }

    #[cfg(windows)]
    impl Drop for Loop {
        fn drop(&mut self) {
            self.sh.quit.store(true, Ordering::Relaxed);
            let _ = self.run.take().map(JoinHandle::join);
            *PLAYED.lock().unwrap() = None;
        }
    }

    /// Where on the screen this program's windows are shown (left, top, width, height).
    #[cfg(windows)]
    fn windows() -> Vec<(i32, i32, i32, i32)> {
        use windows_sys::Win32::Foundation::{HWND, LPARAM, RECT};
        use windows_sys::Win32::UI::WindowsAndMessaging::{EnumWindows, GetWindowRect, GetWindowThreadProcessId, IsWindowVisible};
        unsafe extern "system" fn each(hwnd: HWND, all: LPARAM) -> windows_sys::core::BOOL {
            unsafe {
                let (mut of, mut r) = (0, RECT { left: 0, top: 0, right: 0, bottom: 0 });
                GetWindowThreadProcessId(hwnd, &mut of);
                if of == std::process::id() && IsWindowVisible(hwnd) != 0 && GetWindowRect(hwnd, &mut r) != 0 {
                    (*(all as *mut Vec<(i32, i32, i32, i32)>)).push((r.left, r.top, r.right - r.left, r.bottom - r.top));
                }
            }
            1
        }
        let mut all = vec![];
        unsafe { EnumWindows(Some(each), &raw mut all as LPARAM) };
        all
    }

    /// Whether Windows says here where the mouse goes: a solid picture there gets it.
    #[cfg(windows)]
    fn windows_tells((x, y): (i32, i32)) -> bool {
        use windows_sys::Win32::{Foundation::POINT, UI::WindowsAndMessaging::WindowFromPoint};
        let Some(win) = Layered::new() else { return false };
        win.click_through(false);
        let at = (x, y, 16, 16);
        let told = crate::surface::Surface::new().show(win.hwnd, &[255; 16 * 16 * 4], at, at, 0, 255) && unsafe { WindowFromPoint(POINT { x: x + 8, y: y + 8 }) } as usize == win.hwnd;
        if !told {
            println!("Windows says of no window here where the mouse goes: not tried");
        }
        told
    }

    /// The map's own window by the drawing loop's turns: whether it is faint under the graphics card's, or there for all to see;
    /// how often it turned from the second to the first, and how long the map had been seen in both where that was too short.
    #[derive(Default)]
    pub struct Turned {
        faint: bool,
        own: bool,
        times: usize,
        early: Vec<Duration>,
    }

    static TURNED: Mutex<Turned> = Mutex::new(Turned { faint: false, own: false, times: 0, early: vec![] });

    /// Told at every turn: how strong the map's own window is while the map shows (-1: to be told anew), and since when the map
    /// is seen in both.
    pub fn turned(own: Option<i32>, both: Option<Instant>) {
        if own == Some(-1) {
            return;
        }
        let mut t = TURNED.lock().unwrap();
        let faint = own == Some(1);
        if t.own && faint {
            t.times += 1;
            let both = both.map_or(Duration::ZERO, |since| since.elapsed());
            if both < BOTH {
                t.early.push(both);
            }
        }
        (t.faint, t.own) = (faint, own.is_some() && !faint);
    }

    fn until(what: &str, mut so: impl FnMut() -> bool) {
        let since = Instant::now();
        while !so() {
            assert!(since.elapsed() < Duration::from_secs(40), "not within 40 s: {what}");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// The drawing loop itself, its windows off the screen and the mouse the test's own: the map gets its frame as the mouse
    /// comes to it and loses it again, in a new picture each time and in none while nothing changes; a corner pulled, the
    /// window takes the mouse as far as the map goes and no further, and once it is let go of it is as large as the map; with
    /// the graphics card's window (`Face`) both are; and so it is on the page's example. Asked of Windows, all of it.
    #[cfg(windows)]
    #[test]
    fn a_corner_pulled_in_the_drawing_loop() {
        use windows_sys::Win32::{Foundation::CloseHandle, System::Threading::CreateEventW};
        let _one = CLASS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        crate::true_pixels();
        let client = (-20000, -20000, 1920, 1080);
        if !windows_tells((client.0, client.1)) {
            return;
        }
        let world = Arc::new(made_up());
        let at = (842.0, 760.0);
        for (face, example) in [(false, false), (true, false), (false, true)] {
            let what = format!("graphics card's window {face}, example {example}");
            let t = Instant::now();
            if face && !(0..3).any(|_| Face::default().ready(true)) {
                println!("no window of the graphics card to be had here, asked for {:.1} s: not tried", t.elapsed().as_secs_f64());
                continue;
            }
            // (Pickup Feed runs, as far as this program can tell)
            let name: Vec<u16> = feed().encode_utf16().chain([0]).collect();
            let feed = if face { unsafe { CreateEventW(std::ptr::null(), 1, 0, name.as_ptr()) } } else { std::ptr::null_mut() };
            let seen = if example { Seen::default() } else { Seen { world: Some(world.clone()), client: Some(client), place: Some(at), screen_copy: face, ..Seen::default() } };
            let way = Shown { stops: vec![(at.0 + 160.0, at.1 - 110.0)], name: "Lumin Amber".into(), hint: "] to mark as collected".into(), ..Shown::default() };
            let words = if example { 0 } else { strip(&way, 1.0) as i32 };
            let l = Loop::begin(client, seen, example, way);
            // the map, and its window as large with the words under it: one, or both
            let map = || shown(&l.settings.lock().unwrap(), client, words);
            let there = |m: (i32, i32, i32, i32)| windows().iter().filter(|w| **w == (m.0, m.1, m.2, m.2 + words)).count();
            let all = if face { 2 } else { 1 };
            let start = map();
            until(&format!("{what}: the map is shown"), || there(start) == all);
            let middle = (start.0 + 200, start.1 + 200);
            assert!(!l.gets(middle), "{what}: the mouse goes through to the game");
            // the cursor shows and comes to it (Alt; no key on the page's button)
            let on = |at: (i32, i32), button: bool| Now { at: Some(at), button, ours: button, alt: !example, shift: false };
            let corners = |m: (i32, i32, i32, i32)| CORNERS.map(|(right, under)| (m.0 + if right { m.2 - 3 } else { 2 }, m.1 + if under { m.2 - 3 } else { 2 }));
            l.mouse(on(middle, false), &[]);
            until(&format!("{what}: a round map takes the mouse at its corners"), || corners(start).iter().all(|c| l.gets(*c)));
            assert_eq!(l.pointer(), Some(Pointer::Plain), "{what}");
            // the lower right corner pulled, bit by bit: meanwhile the windows go from the map's upper left corner to the
            // picture's foot, and the mouse is on the map's own wherever it is there, ahead of the corner too
            let (from, room) = (corners(start)[3], (start.0, start.1, 612 - words, 612));
            let ahead = [(room.0 + room.2 - 1, room.1 + room.3 - 1), (room.0 + room.2 - 1, room.1), (room.0, room.1 + room.3 - 1), (room.0 + room.2 - 9, room.1 + 300)];
            l.mouse(on(from, false), &[]);
            until(&format!("{what}: the double arrow"), || l.pointer() == Some(Pointer::Falls));
            l.mouse(on(from, true), &[Mouse::Down]);
            for by in [0, 1, 2, 50, 120, 70] {
                l.mouse(on((from.0 + by, from.1 + by), true), &[Mouse::Move]);
                let now = (start.0, start.1, 400 + by, words);
                until(&format!("{what}: {by} px larger"), || map() == now && windows().iter().filter(|w| **w == room).count() == all && ahead.iter().all(|p| l.gets(*p)));
                assert!(!l.gets((room.0 + room.2, room.1 + 9)) && !l.gets((room.0 - 1, room.1 + 9)), "{what}");
            }
            assert!(l.saved.lock().unwrap().is_empty() && l.pointer() == Some(Pointer::Falls), "{what}: kept only once it is let go of");
            l.mouse(on((from.0 + 70, from.1 + 70), false), &[Mouse::Up]);
            let now = (start.0, start.1, 470, words);
            until(&format!("{what}: let go of, and the windows as large as the map"), || there(now) == all && corners(now).iter().all(|c| l.gets(*c)));
            assert!(!ahead.iter().any(|p| l.gets(*p)), "{what}: and the mouse only on it");
            until(&format!("{what}: kept"), || !l.saved.lock().unwrap().is_empty());
            let kept = Change { was: Own::of(&Settings::default()), now: Own::of(&l.settings.lock().unwrap()) };
            assert_eq!((l.saved.lock().unwrap().as_slice(), map()), (&[kept][..], now), "{what}");
            // the upper left one, and what ends it is the cursor gone with the button still down
            let from = corners(now)[0];
            l.mouse(on(from, true), &[Mouse::Down]);
            l.mouse(on((from.0 + 30, from.1 + 30), true), &[Mouse::Move]);
            let less = (now.0 + 30, now.1 + 30, 440, words);
            until(&format!("{what}: smaller"), || map() == less);
            l.mouse(Now { button: true, ..Now::default() }, &[]);
            until(&format!("{what}: the arrow again, and the mouse goes through"), || l.pointer() == Some(Pointer::Plain) && there(less) == all && !l.gets((less.0 + 220, less.1 + 220)));
            l.mouse(on((from.0 + 90, from.1 + 90), true), &[Mouse::Move]);
            until(&format!("{what}: back on it"), || l.gets((less.0 + 220, less.1 + 220)));
            assert_eq!(map(), less, "{what}: nothing sticks to the mouse");
            l.mouse(on((from.0 + 90, from.1 + 90), false), &[Mouse::Up]);
            // the frame goes with the mouse and comes with the page's button: a new picture each time, and none after it
            let last = std::cell::Cell::new(0);
            let frames = |some: bool| {
                let count = || PICTURES.load(Ordering::Relaxed);
                if some {
                    return until(&format!("{what}: a new picture"), || count() != last.get());
                }
                let mut since = Instant::now();
                last.set(count());
                until(&format!("{what}: nothing drawn for a second"), || {
                    if last.replace(count()) != last.get() {
                        since = Instant::now();
                    }
                    since.elapsed() >= Duration::from_secs(1)
                });
            };
            if !face && !example {
                frames(false);
                l.mouse(Now { at: Some((0, 0)), alt: true, ..Now::default() }, &[]);
                frames(true);
                frames(false);
                l.sh.placing.store(true, Ordering::Relaxed);
                frames(true);
                frames(false);
                // the menu of the pin nearest to the player is open as the game goes to the back: the mouse gets hold of the
                // example then, not of a menu that is no longer there
                let look = Look::new(&l.settings.lock().unwrap(), &world, client, 0, 0);
                let off = |p: &Pin| ((f64::from(p.x) - at.0) * look.scale, (f64::from(p.y) - at.1) * look.scale);
                let pin = world.pins.iter().map(off).min_by(|a, b| a.0.hypot(a.1).total_cmp(&b.0.hypot(b.1))).unwrap();
                l.mouse(on((less.0 + 220 + pin.0.round() as i32, less.1 + 220 + pin.1.round() as i32), false), &[Mouse::Right]);
                frames(true);
                let from = corners(less)[3];
                l.mouse(on(from, false), &[]);
                frames(false);
                assert_eq!(l.pointer(), Some(Pointer::Plain), "{what}: the menu is open, and closed by the next click");
                *l.sh.seen.lock().unwrap() = Seen::default();
                until(&format!("{what}: the example"), || windows().contains(&(less.0, less.1, less.2, less.2)));
                l.mouse(on(from, true), &[Mouse::Down]);
                l.mouse(on((from.0 + 20, from.1 + 20), true), &[Mouse::Move]);
                until(&format!("{what}: the example pulled"), || map() == (less.0, less.1, less.2 + 20, words));
                l.mouse(on((from.0 + 20, from.1 + 20), false), &[Mouse::Up]);
                // (the next loop's window has this one's pointer: their class is the same)
                l.mouse(Now::default(), &[]);
                until(&format!("{what}: the arrow again"), || l.pointer() == Some(Pointer::Plain));
                assert!(l.sh.marking.lock().unwrap().is_empty(), "{what}");
            }
            if !feed.is_null() {
                unsafe { CloseHandle(feed) };
                until(&format!("{what}: Pickup Feed is closed, and the map in its own window alone"), || there(less) == 1);
            }
        }
    }

    /// Pickup Feed runs, and the map is taken off and comes back, as at a loading screen and after the page's example. The
    /// graphics card's window often has its first picture only after the map's own had to show it; that one never turns faint
    /// before the other has shown the map for a moment.
    #[cfg(windows)]
    #[test]
    fn a_map_that_comes_back_doesnt_blink() {
        use windows_sys::Win32::{Foundation::CloseHandle, System::Threading::CreateEventW};
        let _one = CLASS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        crate::true_pixels();
        if !(0..3).any(|_| Face::default().ready(true)) {
            println!("no window of the graphics card to be had here: not tried");
            return;
        }
        let name: Vec<u16> = feed().encode_utf16().chain([0]).collect();
        let feed = unsafe { CreateEventW(std::ptr::null(), 1, 0, name.as_ptr()) };
        let world = Arc::new(made_up());
        let there = || Seen { world: Some(world.clone()), client: Some((-20000, -20000, 1920, 1080)), place: Some((842.0, 760.0)), screen_copy: true, ..Seen::default() };
        *TURNED.lock().unwrap() = Default::default();
        let l = Loop::begin((-20000, -20000, 1920, 1080), there(), false, Shown::default());
        let faint = || TURNED.lock().unwrap().faint;
        until("the map is shown in the graphics card's window", faint);
        for example in [false, true] {
            for _ in 0..15 {
                l.sh.placing.store(example, Ordering::Relaxed);
                *l.sh.seen.lock().unwrap() = Seen { screen_copy: true, ..Seen::default() };
                until("the map is taken off", || !faint());
                std::thread::sleep(Duration::from_millis(30));
                *l.sh.seen.lock().unwrap() = there();
                until("and is back", faint);
            }
            let t = TURNED.lock().unwrap();
            println!("example {example}: from window to window {} times, too early {:?}", t.times, t.early);
            assert!(t.early.is_empty() && (!example || t.times >= 15), "example {example}: {} times, too early {:?}", t.times, t.early);
        }
        unsafe { CloseHandle(feed) };
    }

    /// Two turns of the wheel in the drawing loop, and the file with the first one read as the second is done already: both
    /// count.
    #[cfg(windows)]
    #[test]
    fn a_turn_of_the_wheel_is_not_taken_back_by_the_file() {
        let _one = CLASS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        crate::true_pixels();
        let client = (-20000, -20000, 1920, 1080);
        let seen = Seen { world: Some(Arc::new(made_up())), client: Some(client), place: Some((842.0, 760.0)), ..Seen::default() };
        let l = Loop::begin(client, seen, false, Shown::default());
        let zoom = || l.settings.lock().unwrap().zoom;
        let now = Now { at: Some((client.0 + 241, client.1 + 668)), alt: true, ..Now::default() };
        until("the map is shown", || PICTURES.load(Ordering::Relaxed) > 0 && l.window() != 0);
        l.mouse(now, &[]);
        // (a turn of the wheel before the map takes the mouse is the game's: a tenth of a second was not enough on a busy PC)
        until("the map takes the mouse", || l.gets(now.at.unwrap()));
        l.mouse(now, &[Mouse::WheelUp]);
        until("kept", || !l.saved.lock().unwrap().is_empty());
        let file = l.settings.lock().unwrap().clone();
        assert_eq!(file.zoom, 0.57);
        l.mouse(now, &[Mouse::WheelUp]);
        until("the second turn", || zoom() == 0.66);
        // the main loop, late, with something of the page's in the file too
        *l.settings.lock().unwrap() = Settings { lumin: false, ..file };
        until("kept again", || l.saved.lock().unwrap().len() == 2);
        assert_eq!((zoom(), l.settings.lock().unwrap().lumin), (0.66, false));
        assert_eq!(l.saved.lock().unwrap()[1].now.zoom, 0.66);
    }

    /// The pointer of a window's corner is given to the window's class, where its messages take it from, and the arrow
    /// back.
    #[cfg(windows)]
    #[test]
    fn the_pointer_goes_by_the_windows_class() {
        use windows_sys::Win32::UI::WindowsAndMessaging::{GCLP_HCURSOR, GetClassLongPtrW, IDC_ARROW, IDC_SIZENESW, IDC_SIZENWSE, LoadCursorW};
        let _one = CLASS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some(win) = Layered::new() else { return };
        for (looks, id) in [(Pointer::Falls, IDC_SIZENWSE), (Pointer::Rises, IDC_SIZENESW), (Pointer::Plain, IDC_ARROW)] {
            looks.show(win.hwnd);
            let now = unsafe { GetClassLongPtrW(win.hwnd as windows_sys::Win32::Foundation::HWND, GCLP_HCURSOR) };
            assert_eq!(now, unsafe { LoadCursorW(std::ptr::null_mut(), id) } as usize, "{looks:?}");
        }
        assert_eq!([(false, false), (true, false), (false, true), (true, true)].map(|(right, under)| Grip { stays: (0, 0), right, under, from: (0, 0), side: 100, most: 100 }.looks()), [Pointer::Falls, Pointer::Rises, Pointer::Rises, Pointer::Falls]);
    }

    /// By hand: a press told to the map's window (a message to it alone, off the screen; no button is pressed) gives it the
    /// mouse, as `Now` reads it, and `release` gives it back.
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn a_press_gives_the_window_the_mouse() {
        use windows_sys::Win32::UI::WindowsAndMessaging::{SendMessageW, WM_LBUTTONDOWN, WM_LBUTTONUP};
        let win = Layered::new().unwrap();
        let hwnd = win.hwnd as windows_sys::Win32::Foundation::HWND;
        assert!(!captured(win.hwnd));
        for by_itself in [true, false] {
            unsafe { SendMessageW(hwnd, WM_LBUTTONDOWN, 1, 0) };
            assert!(captured(win.hwnd) && Now::look(win.hwnd).ours && layered::take_events().iter().any(|e| (e.0, e.1) == (win.hwnd, Mouse::Down)));
            if by_itself {
                release();
            } else {
                unsafe { SendMessageW(hwnd, WM_LBUTTONUP, 0, 0) };
            }
            assert!(!captured(win.hwnd) && !Now::look(win.hwnd).ours);
        }
        layered::take_events();
    }
}
