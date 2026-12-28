//! Our pins over the game's own full map (M): which part of the world it shows, read from the picture. Key points of
//! the picture (ORB, as Sanctum Helper places its island map) are matched to the art's, and the scale and shift that
//! most of them agree on is the view (the game neither turns nor stretches its map). A view is only used once the art
//! drawn at it looks like the picture, part by part (`check`): when it can't be told for sure, nothing is drawn.

use alogs_sanctum::cv::{self, Interp, Mat, MatF};
use alogs_sanctum::cv2;
use crate::follow::Trace;
use crate::world::{Pin, World};
use alogs_sanctum::capture::GameWindow;
use alogs_sanctum::features::{self, Desc};
use crate::part::Part;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Where the game's full map shows the art: art pixel = `at` + `by` x screen pixel (of the game's picture).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub by: f64,
    pub at: (f64, f64),
}

impl View {
    pub fn to_screen(&self, p: (f64, f64)) -> (f64, f64) {
        ((p.0 - self.at.0) / self.by, (p.1 - self.at.1) / self.by)
    }

    pub fn to_art(&self, q: (f64, f64)) -> (f64, f64) {
        (self.at.0 + self.by * q.0, self.at.1 + self.by * q.1)
    }
}

/// The picture's width it is looked at (px): key points are found on it, `check` compares at half of it.
const LOOK_W: usize = 960;
/// The art kept for `check`, this many times smaller.
const SMALL: f64 = 4.0;
/// Art pixels a cell of `Keys::cells`.
const CELL: f64 = 256.0;

/// The art's key points (where on the art, full size) and descriptors, by cell; and the art in gray, small, for `check`.
pub struct Keys {
    /// Only the last resort asks for them (`by_points`): read, or made, when it first does (making them takes 8 to 14 s
    /// of a thread, and nothing waits for it).
    points: std::sync::OnceLock<Points>,
    home: std::path::PathBuf,
    pub size: (usize, usize),
    small: Mat,
    /// `small` at half its size again, and at twice it (half the art's own): for the art drawn so small that a pixel
    /// of it is two of `small` or more, and so large that one is under one of `small` (`art_raw`).
    smaller: Mat,
    fine: Mat,
    /// The art as small, in colour (BGR), and half that again: for telling the game's own icons from it
    /// (`shown_by_game`), the smaller where the game shows the art small.
    colours: [Mat; 2],
    /// `small` at every zoom of `sweep` for a picture of one shape, with its margin: made at the first look for it.
    rungs: std::sync::OnceLock<Rungs>,
}

/// The art's key points and descriptors, by cell.
struct Points {
    pts: Vec<(f32, f32)>,
    desc: Vec<Desc>,
    cells: Vec<Vec<u32>>,
    across: usize,
}

/// The art made as small as `sweep` looks for a tiny picture (`tiny` across and down) in it, for each zoom: the art
/// pixels across the picture, and the art there with its own mean around it.
struct Rungs {
    tiny: (usize, usize),
    arts: Vec<(f64, Mat)>,
}

impl Points {
    /// From the art (BGR): ORB at full size, half and a quarter (the full map shows the art at about a third of its size
    /// up to twice it), CLAHE first as for the picture.
    fn of(art: &Mat) -> Points {
        let gray = cv::bgr2gray(art);
        let (mut pts, mut desc) = (vec![], vec![]);
        // (side by side: the full size is three quarters of the work)
        let each = crate::world::at_once(&[1.0, 0.5, 0.25], 3, |&s| {
            let g = if s == 1.0 { gray.clone() } else { cv::resize(&gray, 0, 0, s, s, Interp::Area) };
            let n = (g.w * g.h / 400).clamp(500, 40_000);
            (s, features::orb(&cv2::clahe(&g), n))
        }, |_| {});
        for (s, (k, d)) in each {
            pts.extend(k.iter().map(|p| ((f64::from(p.x) / s) as f32, (f64::from(p.y) / s) as f32)));
            desc.extend(d);
        }
        Points::with(pts, desc, (art.w, art.h))
    }

    fn with(pts: Vec<(f32, f32)>, desc: Vec<Desc>, size: (usize, usize)) -> Points {
        let across = (size.0 as f64 / CELL).ceil().max(1.0) as usize;
        let down = (size.1 as f64 / CELL).ceil().max(1.0) as usize;
        let mut cells = vec![vec![]; across * down];
        for (i, p) in pts.iter().enumerate() {
            let (cx, cy) = (((f64::from(p.0) / CELL) as usize).min(across - 1), ((f64::from(p.1) / CELL) as usize).min(down - 1));
            cells[cy * across + cx].push(i as u32);
        }
        Points { pts, desc, cells, across }
    }

    /// Those within an art rectangle (left, top, right, bottom), or all.
    fn within(&self, r: Option<(f64, f64, f64, f64)>) -> Vec<u32> {
        let Some((x0, y0, x1, y1)) = r else { return (0..self.pts.len() as u32).collect() };
        let down = self.cells.len() / self.across;
        let cx = |v: f64| ((v / CELL).floor().max(0.0) as usize).min(self.across - 1);
        let cy = |v: f64| ((v / CELL).floor().max(0.0) as usize).min(down - 1);
        let mut out = vec![];
        for y in cy(y0)..=cy(y1) {
            for x in cx(x0)..=cx(x1) {
                out.extend(&self.cells[y * self.across + x]);
            }
        }
        out
    }

    /// Kept next to the art (`keys.bin`), for the art.png it was made from (its size and time, as art.bgr).
    fn load_or_make(home: &Path, (w, h): (usize, usize)) -> Points {
        let from = crate::world::png_stamp(home);
        let file = home.join("keys.bin");
        if let Some(from) = from
            && let Some(p) = std::fs::read(&file).ok().and_then(|b| Points::read(&b, from, (w, h)))
        {
            return p;
        }
        // (no art to make them from: none, and nothing is found by them)
        let Ok(art) = crate::world::art_of(home, 0, (w as u32, h as u32)) else { return Points::with(vec![], vec![], (w, h)) };
        let p = Points::of(&art);
        if let Some(from) = from {
            let tmp = file.with_extension("tmp");
            let _ = std::fs::write(&tmp, p.bytes((w, h), from)).and_then(|()| std::fs::rename(&tmp, &file));
        }
        p
    }

    /// "OWKEY1", the art's width and height (u32 LE), the PNG's size and time (u64 LE), the count (u32 LE), then each
    /// point (x, y: f32 LE) and descriptor (4 x u64 LE).
    fn bytes(&self, size: (usize, usize), (len, ms): (u64, u64)) -> Vec<u8> {
        let mut out = b"OWKEY1".to_vec();
        out.extend((size.0 as u32).to_le_bytes());
        out.extend((size.1 as u32).to_le_bytes());
        out.extend(len.to_le_bytes());
        out.extend(ms.to_le_bytes());
        out.extend((self.pts.len() as u32).to_le_bytes());
        for (p, d) in self.pts.iter().zip(&self.desc) {
            out.extend(p.0.to_le_bytes());
            out.extend(p.1.to_le_bytes());
            for v in d {
                out.extend(v.to_le_bytes());
            }
        }
        out
    }

    fn read(b: &[u8], from: (u64, u64), size: (usize, usize)) -> Option<Points> {
        let u32_at = |i: usize| b.get(i..i + 4).map(|v| u32::from_le_bytes(v.try_into().unwrap()));
        let u64_at = |i: usize| b.get(i..i + 8).map(|v| u64::from_le_bytes(v.try_into().unwrap()));
        if b.get(..6)? != b"OWKEY1" || (u32_at(6)? as usize, u32_at(10)? as usize) != size || (u64_at(14)?, u64_at(22)?) != from {
            return None;
        }
        let n = u32_at(30)? as usize;
        if b.len() != 34 + n * 40 {
            return None;
        }
        let (mut pts, mut desc) = (Vec::with_capacity(n), Vec::with_capacity(n));
        for i in 0..n {
            let at = 34 + i * 40;
            let f = |k: usize| f32::from_le_bytes(b[at + k..at + k + 4].try_into().unwrap());
            pts.push((f(0), f(4)));
            desc.push(std::array::from_fn(|j| u64::from_le_bytes(b[at + 8 + j * 8..at + 16 + j * 8].try_into().unwrap())));
        }
        Some(Points::with(pts, desc, size))
    }
}

impl Keys {
    fn with(home: &Path, size: (usize, usize), small: Mat, fine: Mat, colours: Mat) -> Keys {
        let less = cv::resize(&colours, 0, 0, 0.5, 0.5, Interp::Area);
        let smaller = cv::resize(&small, 0, 0, 0.5, 0.5, Interp::Area);
        Keys { points: std::sync::OnceLock::new(), home: home.to_path_buf(), size, small, smaller, fine, colours: [colours, less], rungs: std::sync::OnceLock::new() }
    }

    /// What the first search all over the art needs, made ahead of it for a game `size` across and down (it was most of
    /// that search: 100 to 250 ms).
    fn ready_for(self, size: (usize, usize)) -> Keys {
        let h = (size.1 as f64 * LOOK_W as f64 / size.0.max(1) as f64).round() as usize / 2;
        let tiny = tiny_of((LOOK_W / 2, h));
        self.rungs.get_or_init(|| rungs(&self, tiny));
        self
    }

    fn points(&self) -> &Points {
        self.points.get_or_init(|| Points::load_or_make(&self.home, self.size))
    }

    /// The small arts a look uses, kept next to the art (`arts.bin`) for the art.png they were made from: read without
    /// the art, in a few milliseconds (they were made at every start, 270 to 490 ms). Not
    /// kept yet, they are made from `art`, or from the one in `home`.
    pub fn load_or_make(home: &Path, art: Option<&Mat>) -> Option<Keys> {
        let from = crate::world::png_stamp(home);
        let file = home.join("arts.bin");
        if let Some(from) = from
            && let Some(k) = std::fs::read(&file).ok().and_then(|b| Keys::read(&b, from, home))
        {
            return Some(k);
        }
        let read;
        let art = match art {
            Some(a) => a,
            None => { read = crate::world::art_of(home, 0, image::image_dimensions(home.join("art.png")).ok()?).ok()?; &read }
        };
        let gray = cv::bgr2gray(art);
        let less = |m: &Mat, by: f64| cv::resize(m, 0, 0, by / SMALL, by / SMALL, Interp::Area);
        let k = Keys::with(home, (art.w, art.h), less(&gray, 1.0), less(&gray, 2.0), less(art, 1.0));
        if let Some(from) = from {
            let tmp = file.with_extension("tmp");
            let _ = std::fs::write(&tmp, k.bytes(from)).and_then(|()| std::fs::rename(&tmp, &file));
        }
        Some(k)
    }

    /// "OWART1", the art's width and height (u32 LE), the PNG's size and time (u64 LE); then `small`, `fine` and the art
    /// as small in colour, each its width and height (u32 LE) and its bytes.
    fn bytes(&self, (len, ms): (u64, u64)) -> Vec<u8> {
        let mut out = b"OWART1".to_vec();
        out.extend((self.size.0 as u32).to_le_bytes());
        out.extend((self.size.1 as u32).to_le_bytes());
        out.extend(len.to_le_bytes());
        out.extend(ms.to_le_bytes());
        for m in [&self.small, &self.fine, &self.colours[0]] {
            out.extend((m.w as u32).to_le_bytes());
            out.extend((m.h as u32).to_le_bytes());
            out.extend(&m.data);
        }
        out
    }

    fn read(b: &[u8], from: (u64, u64), home: &Path) -> Option<Keys> {
        let u32_at = |i: usize| b.get(i..i + 4).map(|v| u32::from_le_bytes(v.try_into().unwrap()));
        let u64_at = |i: usize| b.get(i..i + 8).map(|v| u64::from_le_bytes(v.try_into().unwrap()));
        if b.get(..6)? != b"OWART1" || (u64_at(14)?, u64_at(22)?) != from {
            return None;
        }
        let mut at = 30;
        let mut arts = vec![];
        for c in [1, 1, 3] {
            let (w, h) = (u32_at(at)? as usize, u32_at(at + 4)? as usize);
            let len = w.checked_mul(h)?.checked_mul(c).filter(|n| *n > 0 && *n < 100_000_000)?;
            arts.push(Mat { w, h, c, data: b.get(at + 8..at + 8 + len)?.to_vec() });
            at += 8 + len;
        }
        let (colours, fine, small) = (arts.pop()?, arts.pop()?, arts.pop()?);
        (at == b.len()).then(|| Keys::with(home, (u32_at(6).unwrap_or(0) as usize, u32_at(10).unwrap_or(0) as usize), small, fine, colours))
    }
}

/// What `f` says of each of `n` things, in their order: on a few threads when `apart` (perf.rs), else on this one.
fn side_by_side<T: Send>(n: usize, apart: bool, f: impl Fn(usize) -> Option<T> + Sync) -> Vec<T> {
    let threads = crate::perf::parts();
    if !apart || threads < 2 {
        return (0..n).filter_map(f).collect();
    }
    let each = n.div_ceil(threads).max(1);
    std::thread::scope(|s| {
        let runs: Vec<_> = (0..n).step_by(each).map(|from| { let f = &f; s.spawn(move || { crate::follow::below_normal(); (from..(from + each).min(n)).filter_map(f).collect::<Vec<T>>() }) }).collect();
        runs.into_iter().flat_map(|h| h.join().unwrap_or_default()).collect()
    })
}

/// The game's interface over its full map, in 1080p pixels: left, top, width, height, a negative left or top being
/// from the right or the bottom: the title, the zoom bar, the world and the place, the other world and the buttons, the
/// energy. No pin is drawn there, and `check` leaves them out.
const COVERED: [(f64, f64, f64, f64); 5] = [(0.0, 0.0, 260.0, 110.0), (0.0, 300.0, 150.0, 420.0), (0.0, -170.0, 520.0, 170.0), (-440.0, -210.0, 440.0, 210.0), (-360.0, 0.0, 360.0, 110.0)];

/// Under the game's interface (a point of the picture, px).
pub fn covered((x, y): (f64, f64), size: (usize, usize)) -> bool {
    boxes(size).iter().any(|b| (b.0..b.2).contains(&x) && (b.1..b.3).contains(&y))
}

/// `COVERED` in a picture of the game this large (left, top, right, bottom, px).
fn boxes((w, h): (usize, usize)) -> [(f64, f64, f64, f64); 5] {
    let ui = h as f64 / 1080.0;
    COVERED.map(|(l, t, zw, zh)| {
        let (l, t) = (if l < 0.0 { w as f64 + l * ui } else { l * ui }, if t < 0.0 { h as f64 + t * ui } else { t * ui });
        (l, t, l + zw * ui, t + zh * ui)
    })
}

/// `covered` of the middle of each pixel of a smaller picture of the game, a pixel of it `per` of the game's. (Asked one by one they
/// were half the time of making a look's picture.)
fn covered_all((w, h): (usize, usize), per: f64, size: (usize, usize)) -> Vec<bool> {
    let mut out = vec![false; w * h];
    for b in boxes(size) {
        let within = |n: usize, from: f64, to: f64| {
            let mut are = (0..n).filter(|i| (from..to).contains(&((*i as f64 + 0.5) * per)));
            are.next().map(|first| first..are.last().unwrap_or(first) + 1)
        };
        if let (Some(across), Some(down)) = (within(w, b.0, b.2), within(h, b.1, b.3)) {
            for y in down {
                out[y * w + across.start..y * w + across.end].fill(true);
            }
        }
    }
    out
}

/// Where a button that goes down on the map may not take hold of it, told as `COVERED`: the row of the button above the
/// other world's (Idyll's map has one, Astra's none), and the list of what is new at the upper left, all of its room
/// though nothing may be seen in it (told by short drags begun at 60 places of the owner's game, 23 Dec 2026). The
/// pins wait there until the map is seen to go. What comes and goes elsewhere, or moves about, they find out about
/// (tracker.rs `LEFT_BEHIND`).
const HELD_FAST: [(f64, f64, f64, f64); 2] = [(-390.0, -272.0, 390.0, 62.0), (72.0, 110.0, 338.0, 174.0)];

/// Those parts of a game's picture of this size (left, top, right, bottom, px).
pub fn held_fast((w, h): (usize, usize)) -> [(f64, f64, f64, f64); 2] {
    let ui = h as f64 / 1080.0;
    HELD_FAST.map(|(l, t, zw, zh)| {
        let (l, t) = (if l < 0.0 { w as f64 + l * ui } else { l * ui }, if t < 0.0 { h as f64 + t * ui } else { t * ui });
        (l, t, l + zw * ui, t + zh * ui)
    })
}

/// Why no view was taken from a picture, for the measures and the log.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Miss {
    /// Too few key points on the picture (a plain or dark screen).
    Bare,
    /// Too few of them agree on one view.
    NoFit,
    /// A view, but not at a scale the game shows its map at.
    Scale,
    /// The art drawn at the view doesn't look enough like the picture.
    Unlike,
}

/// What a look at a picture came to: the view, how it was had, how many key points agreed on it (none when followed),
/// and how alike the art there is.
#[derive(Clone, Copy, Debug)]
pub struct Seen {
    pub view: View,
    pub followed: bool,
    pub agree: usize,
    pub matched: usize,
    pub alike: f64,
    pub parts: usize,
    /// The picture's own parts agree on this zoom and place (`trim`).
    pub parted: bool,
    /// How clearly the art lined up with the picture there (phase correlation's response, 0 to 1); 0 when it was
    /// not lined up so.
    pub clear: f64,
}

/// The picture of the game, made ready once: gray at `LOOK_W` wide and at half that, and its key points when asked.
#[derive(Clone)]
pub struct Picture {
    pub size: (usize, usize),
    f: f64,
    gray: Mat,
    half: Mat,
    /// `half` in colour (BGR).
    colours: Mat,
    /// The picture in colour at `LOOK_W` wide: for the ticks on the game's icons (`ticked`). Empty for a part.
    fine: Mat,
    /// The pixels of `half` a look leaves out: under the game's interface, under our own pins (`without`), and under
    /// a menu the game has over its map (`under`).
    out: Vec<bool>,
    /// `out` as it was before a menu's squares were left out too (empty when none were): what `menus` asks by.
    plain: Vec<bool>,
    keys: std::sync::OnceLock<(Vec<(f64, f64)>, Vec<Desc>)>,
    /// Of a part of the game's picture (`Picture::part`): none of the interface is in it, wherever in it.
    part: bool,
}

/// A glance's zoom this near the one had is taken to be it, even while the zoom may be changing.
const SAME_ZOOM: f64 = 0.004;
/// A glance's picture is looked at this many pixels across.
const GLANCE_W: usize = 192;

impl Picture {
    /// Of a whole picture of the game at its own size (the measures' and the tests').
    #[cfg(test)]
    pub fn of(game: &Mat) -> Picture {
        Picture::sized(game, (game.w, game.h))
    }

    /// Of a picture of the whole game that came smaller than the game is (`size`), as the watch's reader asks for it.
    pub fn sized(game: &Mat, size: (usize, usize)) -> Picture {
        let f = LOOK_W as f64 / size.0 as f64;
        let h = (size.1 as f64 * f).round() as usize;
        // straight to a quarter of 4K, then gray (four times fewer pixels to make gray); one that came at that size is
        // taken as it is
        let small = cv::resize(game, LOOK_W, h, 0.0, 0.0, Interp::Area);
        let colours = cv::resize(&small, LOOK_W / 2, h / 2, 0.0, 0.0, Interp::Area);
        let colours = if colours.c == 1 { cv::gray2bgr(&colours) } else { colours };
        let gray = if small.c == 1 { small.clone() } else { cv::bgr2gray(&small) };
        let half = cv::resize(&gray, LOOK_W / 2, h / 2, 0.0, 0.0, Interp::Area);
        let per = size.0 as f64 / half.w as f64;
        let out = covered_all((half.w, half.h), per, size);
        Picture { size, f, gray, half, colours, fine: small, out, plain: vec![], keys: std::sync::OnceLock::new(), part: false }
    }

    /// Of a part of the game's picture, `span` game pixels across and down, as it came (`m`, any size): the map's
    /// middle, for a glance. Its own corner is its (0, 0); none of the game's interface is in it.
    pub fn part(m: &Mat, span: (usize, usize)) -> Picture {
        let w = GLANCE_W.min(m.w).max(1);
        let h = (m.h * w / m.w.max(1)).max(1);
        // Gray and small in one go, each pixel the mean of its square of the part (a million pixels made gray and
        // then averaged down, one after the other, took 11 of a glance's 19 ms: glance_live, 22 Dec 2026).
        let mut half = Mat { w, h, c: 1, data: vec![0u8; w * h] };
        for y in 0..h {
            let (y0, y1) = (y * m.h / h, ((y + 1) * m.h / h).max(y * m.h / h + 1).min(m.h));
            for x in 0..w {
                let (x0, x1) = (x * m.w / w, ((x + 1) * m.w / w).max(x * m.w / w + 1).min(m.w));
                let (mut sum, mut n) = (0u32, 0u32);
                for sy in y0..y1 {
                    for sx in x0..x1 {
                        let i = (sy * m.w + sx) * m.c;
                        // (blue, green, red as 29, 150 and 77 of 256, as gray is made of them)
                        sum += if m.c >= 3 { (u32::from(m.data[i]) * 29 + u32::from(m.data[i + 1]) * 150 + u32::from(m.data[i + 2]) * 77) >> 8 } else { u32::from(m.data[i]) };
                        n += 1;
                    }
                }
                half.data[y * w + x] = (sum / n.max(1)) as u8;
            }
        }
        Picture { size: span, f: w as f64 / span.0 as f64, gray: half.clone(), colours: cv::gray2bgr(&half), fine: Mat { w: 0, h: 0, c: 3, data: vec![] }, out: vec![false; w * h], plain: vec![], keys: std::sync::OnceLock::new(), half, part: true }
    }

    /// With our own pins left out: squares `reach` game pixels each way around these places of the game's picture.
    /// Where aLogs reads the game from a copy of the screen, the pins we drew over the map are in the picture too
    /// (Windows 10 keeps no window like ours out of such a copy: SetWindowDisplayAffinity fails on it, error 8, as
    /// tried on that PC, 22 Dec 2026), and a map with fifty pins on it is not like the art any more: the view was
    /// dropped, the pins went, the map was like the art again, and they came back, about once a second.
    pub fn without(mut self, pins: &[(f32, f32)], reach: f32) -> Picture {
        let (w, h, per) = (self.half.w as i64, self.half.h as i64, self.per());
        for &(x, y) in pins {
            let (x0, x1) = (((f64::from(x - reach)) / per).floor() as i64, ((f64::from(x + reach)) / per).ceil() as i64);
            let (y0, y1) = (((f64::from(y - reach)) / per).floor() as i64, ((f64::from(y + reach)) / per).ceil() as i64);
            for py in y0.max(0)..=y1.min(h - 1) {
                for px in x0.max(0)..=x1.min(w - 1) {
                    self.out[(py * w + px) as usize] = true;
                }
            }
        }
        self
    }

    /// With the squares under the game's own menus (`menus`) left out: a look is of the map around them. (With the
    /// custom marker's panel up a quarter of the picture was not the map, the art was no longer like it, and no view
    /// was found for as long as the panel stayed.) Not when most of the picture is told to be under one: that is not
    /// the map with a menu over it.
    pub fn under(mut self, menus: &(usize, Vec<bool>)) -> Picture {
        if !menus.1.iter().any(|u| *u) || menus.1.iter().filter(|u| **u).count() * 2 > menus.1.len() {
            return self;
        }
        let (w, per) = (self.half.w, self.per());
        if self.plain.is_empty() {
            self.plain = self.out.clone();
        }
        for (i, out) in self.out.iter_mut().enumerate() {
            *out |= under_menu(menus, (((i % w) as f64 + 0.5) * per, ((i / w) as f64 + 0.5) * per), self.size);
        }
        self
    }

    /// Whether a look leaves this point of the game's picture out.
    fn left_out(&self, (x, y): (f64, f64)) -> bool {
        let per = self.per();
        let (px, py) = ((x / per) as usize, (y / per) as usize);
        px >= self.half.w || py >= self.half.h || self.out[py * self.half.w + px]
    }

    /// The picture for lining up: `m` (its `half`, or that made smaller again), less its mean, windowed; nothing where
    /// a look leaves it out.
    fn seen(&self, m: &Mat, window: &MatF) -> MatF {
        let by = (self.half.w / m.w).max(1);
        let kept = |i: usize| !self.out[(i / m.w * by).min(self.half.h - 1) * self.half.w + (i % m.w * by).min(self.half.w - 1)];
        let (mut sum, mut n) = (0.0, 0usize);
        for (i, v) in m.data.iter().enumerate() {
            if kept(i) {
                (sum, n) = (sum + f64::from(*v), n + 1);
            }
        }
        let mean = if n == 0 { 0.0 } else { sum / n as f64 };
        let mut o = MatF::new(m.w, m.h, 1);
        for (i, v) in m.data.iter().enumerate() {
            if kept(i) {
                o.data[i] = ((f64::from(*v) - mean) * f64::from(window.data[i])) as f32;
            }
        }
        o
    }

    /// Key points, none of the interface's.
    fn points(&self) -> &(Vec<(f64, f64)>, Vec<Desc>) {
        self.keys.get_or_init(|| {
            let (k, desc) = features::orb(&cv2::clahe(&self.gray), 3000);
            k.iter().map(|p| (f64::from(p.x) / self.f, f64::from(p.y) / self.f)).zip(desc).filter(|(p, _)| !self.left_out(*p)).unzip()
        })
    }

    #[cfg(test)]
    pub fn gray_data(&self) -> &[u8] {
        &self.gray.data
    }

    /// Game pixels a pixel of `half`.
    fn per(&self) -> f64 {
        self.size.0 as f64 / self.half.w as f64
    }
}

/// The view of the art the picture shows. With one had a moment ago (`near`), followed from there first (dragged or
/// zoomed: the art drawn there and around it, at a few zooms, lined up with the picture); then key points, near it
/// first.
#[cfg(test)]
pub fn look(pic: &Picture, keys: &Keys, near: Option<View>) -> Result<Seen, Miss> {
    if let Some(s) = near.and_then(|v| follow(pic, keys, v, false)) {
        return Ok(s);
    }
    find(pic, keys, near)
}

/// The view when none is had to follow from: looked for all over the art (`sweep`), which is the cheaper and holds
/// where the game's own icons crowd its map; else by key points (`by_points`), near `near` first.
#[cfg(test)]
pub fn find(pic: &Picture, keys: &Keys, near: Option<View>) -> Result<Seen, Miss> {
    by_sweep(pic, keys, &AtomicBool::new(false)).map_or_else(|| by_points(pic, keys, near), Ok)
}

/// The first half of `find`, the quicker: None when it finds nothing, or once `stop` is set (another art's found it).
fn by_sweep(pic: &Picture, keys: &Keys, stop: &AtomicBool) -> Option<Seen> {
    let (w, h) = (pic.half.w, pic.half.h);
    let window = cv2::hanning(w, h);
    let seen = pic.seen(&pic.half, &window);
    for v in sweep(pic, keys, stop) {
        if stop.load(Ordering::Relaxed) {
            return None;
        }
        // lined up on the whole picture (the tiny one tells the place to a pixel of its own), then the zoom set right
        // at the zooms next to it too: a rung off, the zoom could not be set right (Astra's map at 1.68, taken for 1.60)
        let c = v.to_art((pic.size.0 as f64 / 2.0, pic.size.1 as f64 / 2.0));
        let at = |by: f64| line_up(keys, View { by, at: (c.0 - by * pic.size.0 as f64 / 2.0, c.1 - by * pic.size.1 as f64 / 2.0) }, &seen, pic.per(), &window);
        let (mut clear, mut v) = at(v.by);
        let first = (clear, v.by);
        if clear > LINED_UP / 2.0 {
            let by = v.by;
            for (near, there) in std::thread::scope(|s| [1.0 / RUNG, RUNG].map(|r| s.spawn(move || at(by * r))).map(|h| h.join().unwrap_or((0.0, v)))) {
                if near > clear {
                    (clear, v) = (near, there);
                }
            }
        }
        if clear < LINED_UP {
            continue;
        }
        let told = |v: View| {
            let view = trim(pic, keys, v).or_else(|| zoomed(pic, keys, v, &seen, &window))?;
            let (alike, parts) = check(pic, keys, view);
            Some(Seen { view, followed: false, agree: 0, matched: 0, alike, parts, parted: true, clear: 0.0 }).filter(sure)
                // (as in `follow_zoomed`)
                .or_else(|| Some(Seen { followed: false, ..borne_out(pic, keys, view).filter(|_| alike >= 0.4)? }))
        };
        // (lined up beyond doubt but the zoom not told: tried at the zooms between the rungs. Astra's map zoomed all the
        // way out is a third of the picture, and lines up as clearly 3% off as 1%, but its parts tell a zoom from
        // nearer only: not found by this at all, 24 Dec 2026, and by key points 0.7 s later)
        let between = || {
            let tries = [0.25, -0.25, 0.5, -0.5].map(|k: f64| first.1 * RUNG.powf(k));
            let found = std::thread::scope(|s| tries.map(|by| s.spawn(move || {
                crate::follow::below_normal();
                if stop.load(Ordering::Relaxed) { None } else { told(at(by).1) }
            })).map(|h| h.join().ok().flatten()));
            found.into_iter().flatten().max_by(|a, b| a.alike.total_cmp(&b.alike))
        };
        if let Some(s) = told(v).or_else(|| if first.0 >= CLEARLY { between() } else { None }) {
            stop.store(true, Ordering::Relaxed);
            return Some(s);
        }
    }
    None
}

/// The picture's width when it is looked for all over the art (px), and the widest and narrowest piece of the art it
/// is looked for as (of the art's own width; the game shows Breezy Plains' between 0.28 and 1.02 of it), each `RUNG`
/// times the last.
/// (At 32 the right place comes first in all of 73 pictures, as at 48, for two fifths of the time; at 24 in 65.)
const TINY: usize = 32;
/// How clearly the art at a view of `sweep`'s must line up with the picture to be gone on with: the right ones do at
/// 0.41 and more, those of another world or a picture on its way from one map to the next hardly ever at 0.15, and
/// going on with those was most of a look that found nothing (300 to 600 ms, 23 Dec 2026).
const LINED_UP: f64 = 0.15;
/// Lined up as clearly as only the right place is.
const CLEARLY: f64 = 0.5;
/// (One step past 1.3 for 21:9 windows, which show up to 1.37 of Breezy Plains' width: 4 of 152 pictures of the game's
/// map put together to such windows were only found by key points without it, 0.7 s later. At 16:9 it changed nothing
/// in 317 pictures and took no longer, 25 Dec 2026.)
const WIDEST: f64 = 1.3 * RUNG;
const NARROWEST: f64 = 0.2;

/// Views looked for all over the art, the likeliest first (two at most): the picture made very small, less the
/// interface and our pins, matched on the art made as small, at every zoom the game may show its map at. Key points
/// fail where the game's map is close up: the art is soft there and the game's own icons (chests, Lumin, challenges,
/// only shown that close) are most of what stands out (no view found by them in any of 126 pictures at the two
/// closest zooms, 22 Dec 2026). Rough views only, a pixel of the tiny picture and half a rung of the zoom off: for
/// lining up and `trim`, which a view that is not there does not pass.
fn sweep(pic: &Picture, keys: &Keys, stop: &AtomicBool) -> Vec<View> {
    let (w, h) = (pic.half.w, pic.half.h);
    let (tw, th) = tiny_of((w, h));
    let tiny = cv::resize(&pic.half, tw, th, 0.0, 0.0, Interp::Area);
    let mask = Mat { w: tw, h: th, c: 1, data: (0..tw * th).map(|i| {
        let (x, y) = (((i % tw) * w + w / 2) / tw, ((i / tw) * h + h / 2) / th);
        if pic.out[y.min(h - 1) * w + x.min(w - 1)] { 0 } else { 255 }
    }).collect() };
    if mask.data.iter().filter(|m| **m > 0).count() * 2 < tw * th {
        return vec![];
    }
    let tiny = against_its_own(&tiny, |i| mask.data[i] > 0);
    // (made once for a shape of picture, 400 KB in all: a third of a look was spent making them again)
    let made;
    let rungs = match keys.rungs.get_or_init(|| rungs(keys, (tw, th))) {
        r if r.tiny == (tw, th) => r,
        _ => { made = rungs(keys, (tw, th)); &made }
    };
    let (pad_x, pad_y) = (tw / 3, th / 3);
    // the best place at each zoom: how alike, the view
    let at_zoom = |(across, wide): &(f64, Mat)| -> Option<(f32, View)> {
        let per = across / tw as f64;
        let scores = cv2::match_template_masked(wide, &tiny, &mask);
        let (i, v) = scores.data.iter().enumerate().filter(|(_, v)| v.is_finite()).max_by(|a, b| a.1.total_cmp(b.1))?;
        let (x, y) = (i % scores.w, i / scores.w);
        Some((*v, View { by: across / pic.size.0 as f64, at: ((x as f64 - pad_x as f64) * per, (y as f64 - pad_y as f64) * per) }))
    };
    // a few zooms at a time (perf.rs), the nearest first (the dearest: the art is largest there)
    let left = AtomicUsize::new(rungs.arts.len());
    let mut best: Vec<(f32, View)> = std::thread::scope(|s| {
        let runs: Vec<_> = (0..crate::perf::sweep()).map(|_| s.spawn(|| {
            crate::follow::below_normal();
            let mut mine = vec![];
            while !stop.load(Ordering::Relaxed)
                && let Ok(n) = left.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1))
            {
                mine.extend(at_zoom(&rungs.arts[n - 1]));
            }
            mine
        })).collect();
        runs.into_iter().flat_map(|h| h.join().unwrap_or_default()).collect()
    });
    best.sort_by(|a, b| b.0.total_cmp(&a.0));
    // (two places, not one at two zooms next to each other)
    let middle = |v: &View| v.to_art((pic.size.0 as f64 / 2.0, pic.size.1 as f64 / 2.0));
    let mut out: Vec<View> = vec![];
    for (_, v) in best.into_iter().filter(|b| b.0 >= 0.3) {
        let (x, y) = middle(&v);
        if out.len() < 2 && out.iter().all(|o| (o.by / v.by).ln().abs() > 0.1 || (middle(o).0 - x).hypot(middle(o).1 - y) > v.by * pic.size.0 as f64 / 8.0) {
            out.push(v);
        }
    }
    out
}

/// How large a picture (`Picture::half`, this many across and down) is made to be looked for all over the art.
fn tiny_of((w, h): (usize, usize)) -> (usize, usize) {
    (TINY, (h * TINY).div_ceil(w).max(8))
}

/// A tiny picture with each pixel told against those around it (two each way, of those `kept`): how much lighter or
/// darker, for how much they differ. As they are, a dark window over a corner of the map, the game's night or a wide
/// stretch of sea outweighs the land's own shapes: the right place then came first in 25 of 42 pictures, and among
/// the first six in 33; so, it came first in all 42 (`ways_to_sweep`, 23 Dec 2026).
fn against_its_own(m: &Mat, kept: impl Fn(usize) -> bool) -> Mat {
    let mut out = m.clone();
    for y in 0..m.h {
        for x in 0..m.w {
            let (mut n, mut sum, mut squares) = (0.0, 0.0, 0.0);
            for yy in y.saturating_sub(2)..=(y + 2).min(m.h - 1) {
                for i in (x.saturating_sub(2)..=(x + 2).min(m.w - 1)).map(|xx| yy * m.w + xx).filter(|i| kept(*i)) {
                    let v = f32::from(m.data[i]);
                    (n, sum, squares) = (n + 1.0, sum + v, squares + v * v);
                }
            }
            let mean = sum / f32::max(n, 1.0);
            let spread = (squares / f32::max(n, 1.0) - mean * mean).max(0.0).sqrt();
            let i = y * m.w + x;
            out.data[i] = (128.0 + 45.0 * (f32::from(m.data[i]) - mean) / (spread + 4.0)).clamp(0.0, 255.0) as u8;
        }
    }
    out
}

/// The art at each zoom `sweep` tries, for a tiny picture `tw` across and `th` down.
fn rungs(keys: &Keys, (tw, th): (usize, usize)) -> Rungs {
    let art = &keys.small;
    let (pad_x, pad_y) = (tw / 3, th / 3);
    let mut arts = vec![];
    let mut across = keys.size.0 as f64 * WIDEST;
    while across >= keys.size.0 as f64 * NARROWEST {
        // the art at `across` of its pixels a picture's width: so many to a pixel of the tiny picture
        let per = across / tw as f64;
        let (aw, ah) = ((keys.size.0 as f64 / per).round() as usize, (keys.size.1 as f64 / per).round() as usize);
        if aw >= 8 && ah >= 8 && aw + 2 * pad_x >= tw && ah + 2 * pad_y >= th {
            let shrunk = against_its_own(&cv::resize(art, aw, ah, 0.0, 0.0, Interp::Area), |_| true);
            // with nothing around it: a picture of the art's edge shows what lies beyond it too
            let mut wide = Mat { w: aw + 2 * pad_x, h: ah + 2 * pad_y, c: 1, data: vec![128; (aw + 2 * pad_x) * (ah + 2 * pad_y)] };
            for y in 0..ah {
                wide.data[(y + pad_y) * wide.w + pad_x..(y + pad_y) * wide.w + pad_x + aw].copy_from_slice(&shrunk.data[y * aw..(y + 1) * aw]);
            }
            arts.push((across, wide));
        }
        across /= RUNG;
    }
    Rungs { tiny: (tw, th), arts }
}

/// The view by key points, near `near` first.
fn by_points(pic: &Picture, keys: &Keys, near: Option<View>) -> Result<Seen, Miss> {
    let (kps, _) = pic.points();
    if kps.len() < 40 {
        return Err(Miss::Bare);
    }
    let around = near.map(|v| {
        let (a, b) = (v.to_art((0.0, 0.0)), v.to_art((pic.size.0 as f64, pic.size.1 as f64)));
        let (mx, my) = ((b.0 - a.0) * 0.75, (b.1 - a.1) * 0.75);
        (a.0 - mx, a.1 - my, b.0 + mx, b.1 + my)
    });
    let mut fit = around.and_then(|r| fit(pic, keys, &keys.points().within(Some(r))));
    if fit.is_none() {
        fit = self::fit(pic, keys, &keys.points().within(None));
    }
    let (view, agree, matched) = fit.ok_or(Miss::NoFit)?;
    if !(0.15..=4.0).contains(&view.by) {
        return Err(Miss::Scale);
    }
    // key points tell the zoom to a few parts in a thousand (some pixels at the picture's edges): the parts of the
    // picture tell it closer
    // (Where the nine parts cannot say, the art is lined up with the picture there and the small windows asked: key
    // points alone had the place 6 to 21 px off in four of 46 pictures of the map at its margins, the land only part
    // of the picture. `margins`, 22 Dec 2026.)
    let (mut view, mut parted) = trim(pic, keys, view).map_or((view, false), |v| (v, true));
    let mut clear = 0.0;
    if !parted {
        let (w, h) = (pic.half.w, pic.half.h);
        let window = cv2::hanning(w, h);
        let seen = pic.seen(&pic.half, &window);
        let lined = line_up_shown(pic, &art_raw(keys, view, (w, h), pic.per()), view, &seen, &window);
        if lined.0 > 0.25 {
            (clear, view) = lined;
            if let Some(v) = zoomed(pic, keys, view, &seen, &window) {
                (view, parted) = (v, true);
            }
        }
    }
    let (alike, parts) = check(pic, keys, view);
    let seen = Seen { view, followed: false, agree, matched, alike, parts, parted, clear };
    if sure(&seen) { Ok(seen) } else { Err(Miss::Unlike) }
}

/// Enough for drawing. The picture's parts agreeing on the view's zoom and place (`trim`) tells most: a view a little
/// off does not pass it (one 2% off in its zoom, 59 px off at the picture's edge, had the art "alike" in 0.73 of its
/// squares), and with it the art need only be like the picture in near half of them: where the game's own icons and
/// names crowd its map, the right view is like it in 0.58 to 0.67 (the two closest zooms and the farthest, 22 Dec
/// 2026). Without it: found by many key points agreeing, or followed closer still, and alike in most squares.
fn sure(s: &Seen) -> bool {
    // (found by key points alone, with the art telling in under twenty squares: 28 points on an edge of the picture
    // agreed on a zoom 0.6% off, 24 px at the corners)
    // (followed and lined up clearly, the art alike in half its squares: at the two farthest zooms the game's own
    // names, borders and icons crowd its map, and the right view, lined up to a pixel, was alike in 0.56 to 0.69
    // of them: 15 of 46 pictures there could not be followed from their own view, and the pins went and came)
    s.parts >= 10 && if s.parted { s.alike >= 0.5 } else if s.followed { s.alike >= 0.7 || s.clear >= CLEAR && s.alike >= 0.5 } else { s.parts >= 20 && s.agree >= 20 && s.agree * 4 >= s.matched && s.alike >= 0.6 }
}

/// How clearly the art must line up with the picture (phase correlation's response) for a view followed to be taken
/// with the art alike in only half its squares: 0.40 to 0.85 at the right view where the land is half the picture or
/// more, under 0.15 where nothing lines up.
const CLEAR: f64 = 0.35;
/// How far off the art's zoom may be, by what the picture's small windows say (`slope`; its two halves where they
/// cannot, `apart`), for it to be the zoom had: 0.15%, 3 px at a 4K picture's corner (the windows say 0.12% at most
/// of a zoom that is right, and 0.03% where the land fills the picture: `margins`). And from how far off the art
/// at that zoom is not the view, however alike: 0.6%.
const ZOOM_SAME: f64 = 0.0015;
const ZOOM_OFF: f64 = 0.006;

/// The zooms tried when the view had no longer lines up, this many either way, each `RUNG` times the last. The game
/// zooms its map about the middle of the picture, by steps that are not one ratio (at 4K it shows Breezy Plains' art
/// 1.656, 2.04, 2.424, 2.808 and 3.2 times its size, and glides from one to the next: a recording of the map lined up
/// by another program, 22 Dec 2026; five steps of 1.25 were looked for before, which took 1.63 for 1.656 and drew the
/// pins up to 27 px off, and found no view at all past 2.42). Lining up tells the art's place well within 2% of the
/// right zoom, and `trim` then sets the zoom itself right.
const LADDER: i32 = 16;
const RUNG: f64 = 1.04;

/// Followed from the view had. At the same zoom first (dragged, or standing): the art drawn there lined up with the
/// picture by phase correlation. Else at every zoom of the ladder, on the picture made smaller: the two that line up
/// most clearly, lined up again on the whole and their zoom set right by the picture's parts. The first that `check`
/// takes.
pub fn follow(pic: &Picture, keys: &Keys, had: View, settled: bool) -> Option<Seen> {
    follow_at(pic, keys, had, settled).or_else(|| follow_zoomed(pic, keys, had, &AtomicBool::new(false)))
}

/// `follow` at the zoom had (some 15 ms, found or not).
fn follow_at(pic: &Picture, keys: &Keys, had: View, settled: bool) -> Option<Seen> {
    let (w, h) = (pic.half.w, pic.half.h);
    let window = cv2::hanning(w, h);
    let seen = pic.seen(&pic.half, &window);
    let per = pic.per();
    let taken = |v: View, parted: bool, clear: f64| {
        let (alike, parts) = check(pic, keys, v);
        let s = Seen { view: v, followed: true, agree: 0, matched: 0, alike, parts, parted, clear };
        sure(&s).then_some(s)
    };
    let (response, moved) = line_up(keys, had, &seen, per, &window);
    // once more from there: the art drawn where the picture is, the last of the shift. Over what the picture shows
    // of the art alone where that is only part of it (`shows`): with open water, the dark beyond the map or a panel
    // of the game's over the rest, the whole picture lined up as well (a pixel or three off) but too faintly to tell
    // from nothing (0.08 to 0.14, where a picture full of land has 0.5 to 0.85).
    let raw = art_raw(keys, moved, (w, h), per);
    let (clear, v) = line_up_shown(pic, &raw, moved, &seen, &window);
    if response.max(clear) > 0.25 {
        // as it is while the zoom had is known to be right (`settled`), the two halves of what the picture shows lie
        // the same way from the art (a zoom gliding on moves them apart: 2% of it, one step of the glide, left the
        // art "alike" and the pins 60 px off for a second and a half) and the art there is like the picture; else
        // the picture's parts say (a zoom a little off, or the game's icons all over its map)
        // (a glance's small part is asked of its halves alone, as it was: the windows are 2 to 3 ms more of each)
        let said = (!pic.part).then(|| slope(pic, &raw)).flatten();
        // A zoom known is the zoom unless the picture says clearly otherwise. Where the land is only part of the
        // picture the windows tell it to 0.1 or 0.2%, and what they say within 0.6% of a zoom known is their own
        // doubt, not the map's zoom: the game zooms by 9% a notch, in glides of 2% a frame. (Taken at their word, a
        // view at the map's margin had its zoom set 0.2% off, 9 px at the picture's far corner, and kept it until
        // land filled the picture again.) Forty windows 80 px out, a picture full of land, are taken at their word.
        // Where the windows cannot say, and of a glance's part always, the two halves do, by how many pixels of
        // `half` they lie apart: half a pixel is the zoom had, a pixel and a half is not the view (as it was before
        // there were windows: a glance's part held to the windows' 0.15% was sent on to its nine parts nearly every
        // time, which on so small a picture said the map was a fifth of that part away, 205 px, and were believed:
        // the pins leapt there and back with every look, 22 Dec 2026).
        // (Sixty windows 100 px out tell the zoom to 0.03%, and are held to 0.06%: within the 0.15% the first zoom
        // told of a map was kept as it was for as long as the map stood at it, 0.1% off and 4 px at the corners of
        // 559 pictures of the recording, `replay`.)
        let (same, wrong) = match said {
            Some(s) if s.1 >= 60 && s.3 >= 100.0 => (s.0.abs() <= 0.0006, s.0.abs() > ZOOM_OFF),
            Some(s) => (s.0.abs() <= ZOOM_SAME || settled && (s.1 < 40 || s.3 < 80.0) && s.0.abs() <= ZOOM_OFF, s.0.abs() > ZOOM_OFF),
            None => apart(pic, &raw).map_or((false, false), |d| (d.0.abs() <= 0.5, d.0.abs() > 1.5)),
        };
        // (lined up clearly is only enough of a whole picture whose zoom its own windows or halves do not gainsay:
        // where nothing of the picture can say, a zoom that glides on unknown, as the game's own buttons set it
        // going, lined up as clearly 2% off, 73 px at the far corner)
        let plain = taken(v, false, if !pic.part && same { clear } else { 0.0 });
        if settled && same && plain.is_some() {
            return plain;
        }
        // (a zoom 0.6% off: then the art "alike" all the same is not the view, whether the parts can say which is
        // or not)
        let plain = plain.filter(|_| !wrong);
        if let Some(s) = (!pic.part).then(|| zoomed(pic, keys, v, &seen, &window)).flatten().or_else(|| trim(pic, keys, v)).and_then(|v| taken(v, true, clear)) {
            return Some(s);
        }
        if plain.is_some() {
            return plain;
        }
    }
    None
}

/// How far from the picture's middle (px at 1080p) the place the game writes on its map may lie by a view lined up from
/// there, for the two to bear each other out.
const WRITTEN: f64 = 4.0;

/// The view had at the zoom `by` with the place the game writes on its map in the picture's middle: it slides there when
/// one of its icons is clicked, further than can be followed. Where that place is on plain ground under a crowd of icons
/// the picture tells it too faintly for `follow_at` (Nimbus Fields, 24 Dec 2026: lined up to a pixel at 0.32, alike in
/// 0.46 of its squares; no pins for seven seconds). Two that know nothing of each other saying the same place to a few
/// pixels is proof enough for less of each.
fn follow_written(pic: &Picture, keys: &Keys, by: f64, place: (f64, f64), settled: bool) -> Option<Seen> {
    let middle = (pic.size.0 as f64 / 2.0, pic.size.1 as f64 / 2.0);
    let v = View { by, at: (place.0 - by * middle.0, place.1 - by * middle.1) };
    follow_at(pic, keys, v, settled).or_else(|| borne_out(pic, keys, v))
}

/// A view something else than the picture tells of (the place written, or where the mouse took the map), when the
/// picture lines up with it to a few pixels and at its zoom: enough with less of the art alike than `follow_at` asks,
/// as with another program's window over a part of the map.
fn borne_out(pic: &Picture, keys: &Keys, v: View) -> Option<Seen> {
    borne(pic, keys, v, false)
}

/// The view the game's map will open at (the player in the middle, at the zoom it was left at), in a picture of it still
/// coming in: borne out by next to nothing, but by all of it. A tenth of the way in it lines up at 0.09 only, the art
/// being alike in 0.38 of its squares, and 64 of the 69 small windows that say anything say that place and that zoom; at
/// a zoom a quarter off, or 300 px beside it, none and 0.02 (Whisperwake Isles', `as_the_map_fades_in`, 24 Dec 2026).
fn foretold(pic: &Picture, keys: &Keys, v: View) -> Option<Seen> {
    borne(pic, keys, v, false).or_else(|| borne(pic, keys, v, true))
}

fn borne(pic: &Picture, keys: &Keys, v: View, faint: bool) -> Option<Seen> {
    let middle = (pic.size.0 as f64 / 2.0, pic.size.1 as f64 / 2.0);
    let (w, h) = (pic.half.w, pic.half.h);
    let window = cv2::hanning(w, h);
    let raw = art_raw(keys, v, (w, h), pic.per());
    let (clear, view) = line_up_shown(pic, &raw, v, &pic.seen(&pic.half, &window), &window);
    let at = view.to_screen(v.to_art(middle));
    if clear < if faint { 0.05 } else { 0.2 } || (at.0 - middle.0).hypot(at.1 - middle.1) > WRITTEN * pic.size.1 as f64 / 1080.0 {
        return None;
    }
    // (0.3%: 3 px at the edges at 1080p)
    // (Sixty windows and more, over half of those asked, saying one zoom and that it is right are proof of their own:
    // with another program's window over a corner of the map its art was alike in a third of the squares only.)
    let told = slope(pic, &raw).filter(|s| s.1 >= 40 && s.0.abs() <= ZOOM_OFF / 2.0);
    let (alike, parts) = check(pic, keys, view);
    (told.is_some_and(|s| if faint { s.1 >= 60 && s.1 * 4 >= s.2 * 3 && alike >= 0.3 } else { alike >= if s.1 >= 60 && s.1 * 2 > s.2 { 0.25 } else { 0.4 } }) && parts >= 40).then_some(Seen { view, followed: true, agree: 0, matched: 0, alike, parts, parted: false, clear })
}

/// `follow` at every zoom of the ladder, four at a time (one after the other they took 200 ms): until `stop` is set.
fn follow_zoomed(pic: &Picture, keys: &Keys, had: View, stop: &AtomicBool) -> Option<Seen> {
    let (w, h) = (pic.half.w, pic.half.h);
    let window = cv2::hanning(w, h);
    let seen = pic.seen(&pic.half, &window);
    let per = pic.per();
    let small = cv::resize(&pic.half, w / 2, h / 2, 0.0, 0.0, Interp::Area);
    let small_window = cv2::hanning(small.w, small.h);
    let small_seen = pic.seen(&small, &small_window);
    let small_per = pic.size.0 as f64 / small.w as f64;
    let middle = (pic.size.0 as f64 / 2.0, pic.size.1 as f64 / 2.0);
    let c = had.to_art(middle);
    let left = AtomicUsize::new(0);
    let mut tried: Vec<(f64, View)> = std::thread::scope(|s| {
        let runs: Vec<_> = (0..crate::perf::ladder()).map(|_| s.spawn(|| {
            crate::follow::below_normal();
            let mut mine = vec![];
            while !stop.load(Ordering::Relaxed) {
                let n = left.fetch_add(1, Ordering::Relaxed) as i32 - LADDER;
                if n > LADDER {
                    break;
                }
                let by = had.by * RUNG.powi(n);
                mine.push(line_up(keys, View { by, at: (c.0 - by * middle.0, c.1 - by * middle.1) }, &small_seen, small_per, &small_window));
            }
            mine
        })).collect();
        runs.into_iter().flat_map(|h| h.join().unwrap_or_default()).collect()
    });
    tried.sort_by(|a, b| b.0.total_cmp(&a.0));
    for (_, v) in tried.into_iter().take(2) {
        if stop.load(Ordering::Relaxed) {
            return None;
        }
        let (clear, v) = line_up(keys, v, &seen, per, &window);
        if let Some(v) = (!pic.part).then(|| zoomed(pic, keys, v, &seen, &window)).flatten().or_else(|| trim(pic, keys, v)) {
            let (alike, parts) = check(pic, keys, v);
            let s = Seen { view: v, followed: true, agree: 0, matched: 0, alike, parts, parted: true, clear };
            if sure(&s) {
                return Some(s);
            }
            // (the game's icons all over its map at its nearer zooms: the right view was alike in 0.48 to 0.52 of the
            // squares, and one icon more or less had a map zoomed back in lost for two seconds, 24 Dec 2026. The
            // small windows agreeing on the place and the zoom are proof of their own, as in `borne`)
            if let Some(s) = (!pic.part && alike >= 0.4).then(|| borne_out(pic, keys, v)).flatten() {
                return Some(s);
            }
        }
    }
    None
}

/// A glance: the view a small part of the game's picture shows (`part`: its middle, `span` game pixels across and
/// down, its corner at `origin` of the game's picture), followed on from a view had a moment ago (`near`). Of the arts
/// on the game's map (each with where it lies from the first), the one the part's middle is on. `zooming`: the zoom
/// may be changing (the wheel was turned, or the last looks showed it change); else it is the one had, whatever so
/// small a part says of it. None when the part does not show the art near there.
///
/// A look reads the whole picture, a quarter its size, ten times a second at most, and is 100 to 200 ms old when its
/// pins are drawn: a map moved by the controller's stick or zoomed by the wheel was followed in steps that far
/// behind. A glance reads a ninth of the picture and lines up one small square of it: a few ms, so it can be taken
/// as often as the map is drawn while the map moves.
pub fn glance(part: &Mat, origin: (f64, f64), span: (usize, usize), arts: &[(&Keys, (f64, f64))], near: View, zooming: bool) -> Option<Seen> {
    let pic = Picture::part(part, span);
    let c = near.to_art((origin.0 + span.0 as f64 / 2.0, origin.1 + span.1 as f64 / 2.0));
    let (keys, lies) = arts.iter().copied().find(|(k, lies)| {
        let p = (c.0 + lies.0, c.1 + lies.1);
        p.0 >= 0.0 && p.1 >= 0.0 && p.0 < k.size.0 as f64 && p.1 < k.size.1 as f64
    })?;
    // the part as a picture of its own: its corner is its (0, 0)
    let corner = near.to_art(origin);
    let s = follow(&pic, keys, View { by: near.by, at: (corner.0 + lies.0, corner.1 + lies.1) }, !zooming)?;
    let view = View { by: s.view.by, at: (s.view.at.0 - lies.0 - s.view.by * origin.0, s.view.at.1 - lies.1 - s.view.by * origin.1) };
    // Unless the zoom may be changing, and then by more than 0.4%, it is the one had, the part's middle where the
    // glance has it: so small a part tells the zoom to a few parts in a thousand, which at a 4K picture's corners is
    // 10 px and more (15 of 916 glances at a map that stood were over 8 px off there, the worst 17: `glances`, 22 Dec
    // 2026).
    let view = if !zooming || (view.by / near.by - 1.0).abs() < SAME_ZOOM {
        let middle = (origin.0 + span.0 as f64 / 2.0, origin.1 + span.1 as f64 / 2.0);
        let c = view.to_art(middle);
        View { by: near.by, at: (c.0 - near.by * middle.0, c.1 - near.by * middle.1) }
    } else {
        view
    };
    Some(Seen { view, ..s })
}

/// A view's zoom and place set right by the picture's parts: nine windows of the picture (a quarter of it each, half
/// over the next), each lined up with the art drawn at the view. A zoom a little off moves the parts apart or together
/// in step with how far each lies from the others: that slope is how far off the zoom is, and the shift they agree on
/// is the place. Again from the view it gives while the zoom still changes. None when too few parts tell anything, or
/// they agree on no one zoom and place: not a view of this picture.
fn trim(pic: &Picture, keys: &Keys, mut v: View) -> Option<View> {
    let (w, h, per) = (pic.half.w, pic.half.h, pic.per());
    for turn in 0..4 {
        let art = art_raw(keys, v, (w, h), per);
        // The nine windows are laid over what the picture shows of the art (`shows`), not over all of it: with
        // open water, the dark beyond the map or a panel of the game's over a side of the picture, the windows on
        // that side told nothing and the rest were too few to say (15 of 46 pictures of the map at its margins and
        // at its farthest zoom, where the game opens a region's panel by itself: `margins`, 22 Dec 2026).
        let (bx, by, bx1, by1) = shows(pic, &art)?;
        let (bw, bh) = (bx1 - bx, by1 - by);
        let (ww, wh) = (bw / 2, bh / 2);
        let window = cv2::hanning(ww, wh);
        // where each window's middle is (pixels of `half`), how far the picture there lies from the art, how clearly
        let mut parts: Vec<(f64, f64, f64, f64, f64)> = side_by_side(9, !pic.part, |i| {
            let (ix, iy) = (i % 3, i / 3);
            let (x0, y0) = (bx + ix * (bw - ww) / 2, by + iy * (bh - wh) / 2);
            let (a, b) = pair(pic, &art, &window, (x0, y0))?;
            let (dx, dy, response) = crate::lineup::moved(&a, &b);
            // (Every window that tells anything is asked, also one that lies half of itself away, the edge of what
            // it can tell: it weighs against the rest. Left out, the rest agreed on a zoom 0.5% off for islands in
            // open water with a panel of the game's coming up beside them: 16 pictures of the recording of 1248
            // were 13 to 20 px off at their corners, `replay`, 22 Dec 2026.)
            (response > 0.05).then_some(((x0 + ww / 2) as f64, (y0 + wh / 2) as f64, dx, dy, response))
        });
        // the zoom's slope and the shift at the picture's corner, by the parts' weights; once more without those that
        // lie far from what the others say
        let fit = |parts: &[(f64, f64, f64, f64, f64)]| -> Option<(f64, (f64, f64))> {
            let sw: f64 = parts.iter().map(|p| p.4).sum();
            let mean = |f: &dyn Fn(&(f64, f64, f64, f64, f64)) -> f64| parts.iter().map(|p| p.4 * f(p)).sum::<f64>() / sw;
            let (mx, my, mdx, mdy) = (mean(&|p| p.0), mean(&|p| p.1), mean(&|p| p.2), mean(&|p| p.3));
            let spread: f64 = parts.iter().map(|p| p.4 * ((p.0 - mx).powi(2) + (p.1 - my).powi(2))).sum();
            if parts.len() < 5 || spread / sw < (ww * ww) as f64 / 64.0 {
                return None;
            }
            let e = parts.iter().map(|p| p.4 * ((p.0 - mx) * (p.2 - mdx) + (p.1 - my) * (p.3 - mdy))).sum::<f64>() / spread;
            Some((e, (mdx - e * mx, mdy - e * my)))
        };
        let off = |p: &(f64, f64, f64, f64, f64), (e, d): (f64, (f64, f64))| (p.2 - d.0 - e * p.0).hypot(p.3 - d.1 - e * p.1);
        let first = fit(&parts)?;
        parts.retain(|p| off(p, first) <= 1.5);
        let (e, d) = fit(&parts)?;
        if parts.iter().any(|p| off(p, (e, d)) > 1.0) {
            return None;
        }
        // the picture's point p (pixels of `half`) lies e x p + d from where the view puts it
        let by = v.by / (1.0 + e);
        v = View { by, at: (v.at.0 - d.0 * per * by, v.at.1 - d.1 * per * by) };
        // settled: what is left of the zoom is under half a game pixel at a 4K picture's edge
        if e.abs() < 0.0003 || turn == 3 && e.abs() < 0.003 {
            return Some(v);
        }
    }
    None
}

/// The art drawn at `v` lined up with the picture (`seen`, as `art_at` makes it): how clearly, and the view it shows.
fn line_up(keys: &Keys, v: View, seen: &MatF, per: f64, window: &MatF) -> (f64, View) {
    line_up_drawn(&art_at(keys, v, (seen.w, seen.h), per, window), v, seen, per)
}

/// `line_up` with the art at `v` drawn already (`windowed`).
fn line_up_drawn(drawn: &MatF, v: View, seen: &MatF, per: f64) -> (f64, View) {
    let (dx, dy, response) = crate::lineup::moved(drawn, seen);
    // (a shift of two fifths of the picture and more is the edge of what lining up can tell, not a shift)
    if dx.abs() >= 0.4 * seen.w as f64 || dy.abs() >= 0.4 * seen.h as f64 {
        return (0.0, v);
    }
    // the picture is the art moved by (dx, dy) of its pixels: the art's place there is that much back
    (response, View { by: v.by, at: (v.at.0 - dx * per * v.by, v.at.1 - dy * per * v.by) })
}

/// The art drawn (`art_raw` at `v`) lined up with the picture over what the picture shows of it alone (`shows`): how
/// clearly, and the view it shows. As `line_up_drawn` where the art fills the picture.
fn line_up_shown(pic: &Picture, raw: &[f32], v: View, seen: &MatF, window: &MatF) -> (f64, View) {
    let (w, h, per) = (pic.half.w, pic.half.h, pic.per());
    match shows(pic, raw) {
        // (a glance's small part is lined up whole, as it was)
        Some((x0, y0, x1, y1)) if !pic.part && (x1 - x0) * (y1 - y0) * 5 < w * h * 4 => {
            let within = cv2::hanning(x1 - x0, y1 - y0);
            match pair(pic, raw, &within, (x0, y0)) {
                // (A shift of two fifths of the window and more is not one: the two do not go together, and what
                // comes out is the edge of what a window can tell. Taken as a shift, glances at a part of the
                // picture with a coast in it said the map was half that part away, 512 px, every 30 ms, with the
                // looks saying where it was in between: the pins leapt to and fro. 22 Dec 2026, a day's work lost
                // had it gone out.)
                Some((a, b)) => match crate::lineup::moved(&a, &b) {
                    (dx, dy, response) if dx.abs() < 0.4 * (x1 - x0) as f64 && dy.abs() < 0.4 * (y1 - y0) as f64 => (response, View { by: v.by, at: (v.at.0 - dx * per * v.by, v.at.1 - dy * per * v.by) }),
                    _ => (0.0, v),
                },
                None => (0.0, v),
            }
        }
        _ => line_up_drawn(&windowed(raw, window), v, seen, per),
    }
}

/// A view's zoom and place set right by the picture's small windows (`slope`): the art drawn at the zoom they tell,
/// lined up again, until they say it is right (within 0.04%, a pixel at a 4K picture's corner). As `trim`, which
/// asks nine large parts and can say nothing where land is not most of the picture. None when the windows cannot
/// say, or do not come to agree: not a view of this picture.
fn zoomed(pic: &Picture, keys: &Keys, mut v: View, seen: &MatF, window: &MatF) -> Option<View> {
    let (w, h, per) = (pic.half.w, pic.half.h, pic.per());
    let middle = (pic.size.0 as f64 / 2.0, pic.size.1 as f64 / 2.0);
    for turn in 0..5 {
        let raw = art_raw(keys, v, (w, h), per);
        let (e, said, asked, _) = slope(pic, &raw)?;
        // (Seven in ten of the windows that tell anything must be among those that agree: 76 to 96 in a hundred do
        // at the picture's own view, where the game's names and icons take the rest, and under one in five 40 px or
        // more from it. `margins`.)
        if said * 10 < asked * 7 {
            return None;
        }
        if e.abs() <= 0.0004 {
            return Some(v);
        }
        if turn == 4 {
            break;
        }
        // about the picture's middle; then the place again
        let by = v.by / (1.0 + e);
        let c = v.to_art(middle);
        let turned = View { by, at: (c.0 - by * middle.0, c.1 - by * middle.1) };
        v = line_up_shown(pic, &art_raw(keys, turned, (w, h), per), turned, seen, window).1;
    }
    None
}

/// How far off the zoom of the art drawn (`art_raw`) is, by many small windows of what the picture shows of it: each
/// lined up with the art on its own lies off by the zoom's error times how far it is from the rest, and the slope all
/// of them agree on (those far from it left out, twice) is that error: the picture is so much larger than the art
/// drawn. With how many windows agree on it, of how many that told anything, and how far from their middle they lie
/// (root mean square; pixels of `half`). None when fewer than twenty agree, or they lie too close together to tell
/// a zoom.
///
/// The two halves of the picture (`apart`) tell the zoom to a quarter of a percent where the land is half the
/// picture, and the nine parts (`trim`) say nothing there: too few of them with land in.
fn slope(pic: &Picture, art: &[f32]) -> Option<(f64, usize, usize, f64)> {
    const SIDE: usize = 48;
    const STEP: usize = 24;
    let (w, h) = (pic.half.w, pic.half.h);
    if w < SIDE || h < SIDE {
        return None;
    }
    let window = cv2::hanning(SIDE, SIDE);
    // each window's middle, how far the picture there lies from the art, how clearly
    let across = (w - SIDE) / STEP + 1;
    let mut parts: Vec<(f64, f64, f64, f64, f64)> = side_by_side(across * ((h - SIDE) / STEP + 1), !pic.part, |i| {
        let (x0, y0) = (i % across * STEP, i / across * STEP);
        let (a, b) = pair(pic, art, &window, (x0, y0))?;
        // (plain art, the sea, lines up with anything)
        if a.data.iter().map(|v| f64::from(*v).powi(2)).sum::<f64>() / ((SIDE * SIDE) as f64) < 6.0 {
            return None;
        }
        let (dx, dy, response) = crate::lineup::moved(&a, &b);
        (response > 0.1 && dx.abs() <= 4.0 && dy.abs() <= 4.0).then_some(((x0 + SIDE / 2) as f64, (y0 + SIDE / 2) as f64, dx, dy, response))
    });
    let fit = |parts: &[(f64, f64, f64, f64, f64)]| -> Option<(f64, (f64, f64), f64)> {
        let sw: f64 = parts.iter().map(|p| p.4).sum();
        if parts.len() < 8 || sw <= 0.0 {
            return None;
        }
        let mean = |f: &dyn Fn(&(f64, f64, f64, f64, f64)) -> f64| parts.iter().map(|p| p.4 * f(p)).sum::<f64>() / sw;
        let (mx, my, mdx, mdy) = (mean(&|p| p.0), mean(&|p| p.1), mean(&|p| p.2), mean(&|p| p.3));
        let spread: f64 = parts.iter().map(|p| p.4 * ((p.0 - mx).powi(2) + (p.1 - my).powi(2))).sum();
        if spread / sw < 40.0 * 40.0 {
            return None;
        }
        let e = parts.iter().map(|p| p.4 * ((p.0 - mx) * (p.2 - mdx) + (p.1 - my) * (p.3 - mdy))).sum::<f64>() / spread;
        Some((e, (mdx - e * mx, mdy - e * my), (spread / sw).sqrt()))
    };
    let off = |p: &(f64, f64, f64, f64, f64), (e, d): (f64, (f64, f64))| (p.2 - d.0 - e * p.0).hypot(p.3 - d.1 - e * p.1);
    let asked = parts.len();
    let mut said = fit(&parts)?;
    // Those within a pixel of what the rest say, then within three quarters of one: of the picture's own view the
    // windows lie that close together, and of another place each lies wherever its own patch of ground happens to
    // look most like the art (a made-up art that repeats was "agreed on" 1,300 px from the view while the bar went
    // with how far apart they lay).
    for most in [1.0, 0.75] {
        parts.retain(|p| off(p, (said.0, said.1)) <= most);
        said = fit(&parts)?;
    }
    // (Twenty windows at least, and 50 px out: 17 of them 41 px out, on islands in open water with a panel of the
    // game's coming up beside them, said 0.2 to 0.3% of a zoom that was right and set it 0.5% off, 14 to 18 px at
    // the picture's corners: eight pictures of a recording of 1248, `replay`, 22 Dec 2026. From 22 windows 54 px
    // out they tell it to 0.1%.)
    (parts.len() >= 20 && said.2 >= 50.0).then_some((said.0, parts.len(), asked, said.2))
}

/// The box around what a look can line up of the picture: where the art drawn (`art_raw`) is and the picture is not
/// left out, in at least a fifth of a column's pixels and of a row's (left, top, right, bottom; pixels of `half`,
/// each side a multiple of four long). All of the picture where the art fills it; the land's side of it where open
/// water, the dark beyond the map or a panel of the game's has the rest. None when that is under a quarter of the
/// picture either way.
fn shows(pic: &Picture, art: &[f32]) -> Option<(usize, usize, usize, usize)> {
    let (w, h) = (pic.half.w, pic.half.h);
    // (all of a glance's part, as it was: it is too small to be asked of less)
    if pic.part {
        return Some((0, 0, w, h));
    }
    let both = |x: usize, y: usize| !art[y * w + x].is_nan() && !pic.out[y * w + x];
    let cols: Vec<usize> = (0..w).map(|x| (0..h).filter(|y| both(x, *y)).count()).collect();
    let (x0, x1) = (cols.iter().position(|c| c * 5 >= h)?, cols.iter().rposition(|c| c * 5 >= h)? + 1);
    let rows: Vec<usize> = (0..h).map(|y| (x0..x1).filter(|x| both(*x, y)).count()).collect();
    let (y0, y1) = (rows.iter().position(|c| c * 5 >= x1 - x0)?, rows.iter().rposition(|c| c * 5 >= x1 - x0)? + 1);
    let (x1, y1) = (x0 + (x1 - x0) / 4 * 4, y0 + (y1 - y0) / 4 * 4);
    ((x1 - x0) * 4 >= w && (y1 - y0) * 4 >= h).then_some((x0, y0, x1, y1))
}

/// How far apart the two halves of what the picture shows (`shows`) lie from the art drawn (`art_raw`), each lined
/// up with it on its own, and how far their middles are from each other (pixels of `half`): the one over the other
/// is how far off the art's zoom is. The left and right halves where that is wider than high, the upper and lower
/// else, and the other pair when the first cannot say. None when neither can: a half with nothing in it, or halves
/// that lie many pixels apart (one lined up on something else: 41 px once, of a picture with a panel of the game's
/// over its right).
fn apart(pic: &Picture, art: &[f32]) -> Option<(f64, f64)> {
    let (bx, by, bx1, by1) = shows(pic, art)?;
    let (bw, bh) = (bx1 - bx, by1 - by);
    let side = |x0: usize, y0: usize, ww: usize, wh: usize| -> Option<(f64, f64)> {
        let (a, b) = pair(pic, art, &cv2::hanning(ww, wh), (x0, y0))?;
        let (dx, dy, response) = crate::lineup::moved(&a, &b);
        (response > 0.05 && dx.abs() < 0.4 * ww as f64 && dy.abs() < 0.4 * wh as f64).then_some((dx, dy))
    };
    let across = || {
        let ww = bw / 2;
        Some(side(bx1 - ww, by, ww, bh)?.0 - side(bx, by, ww, bh)?.0).filter(|d: &f64| d.abs() <= 8.0).map(|d| (d, (bw - ww) as f64))
    };
    let down = || {
        let wh = bh / 2;
        Some(side(bx, by1 - wh, bw, wh)?.1 - side(bx, by, bw, wh)?.1).filter(|d: &f64| d.abs() <= 8.0).map(|d| (d, (bh - wh) as f64))
    };
    if pic.part { across() } else if bw >= bh { across().or_else(down) } else { down().or_else(across) }
}

/// A window of the art drawn (`art_raw`) and the same of the picture, its corner at `x0`, `y0` of `half`, each less
/// its mean and windowed, for lining the one up with the other. The art whole, nothing where it ends; the picture
/// nothing where a look leaves it out. (Not the art left out there too: what both lack lines them up as they are,
/// whatever they show, and with our pins all over a map zoomed far out, a third of the picture, that said "no shift"
/// of a zoom 3% off.) None when under two fifths of the window show both.
fn pair(pic: &Picture, art: &[f32], window: &MatF, (x0, y0): (usize, usize)) -> Option<(MatF, MatF)> {
    let (w, ww, wh) = (pic.half.w, window.w, window.h);
    let at = |x: usize, y: usize| (y0 + y) * w + x0 + x;
    let (mut sa, mut na, mut sb, mut nb, mut both) = (0.0, 0usize, 0.0, 0usize, 0usize);
    for y in 0..wh {
        for x in 0..ww {
            let i = at(x, y);
            let (on, kept) = (!art[i].is_nan(), !pic.out[i]);
            if on {
                (sa, na) = (sa + f64::from(art[i]), na + 1);
            }
            if kept {
                (sb, nb) = (sb + f64::from(pic.half.data[i]), nb + 1);
            }
            both += usize::from(on && kept);
        }
    }
    if both * 5 < ww * wh * 2 {
        return None;
    }
    let (ma, mb) = (sa / na as f64, sb / nb as f64);
    let (mut a, mut b) = (MatF::new(ww, wh, 1), MatF::new(ww, wh, 1));
    for y in 0..wh {
        for x in 0..ww {
            let (i, k) = (at(x, y), y * ww + x);
            if !art[i].is_nan() {
                a.data[k] = ((f64::from(art[i]) - ma) * f64::from(window.data[k])) as f32;
            }
            if !pic.out[i] {
                b.data[k] = ((f64::from(pic.half.data[i]) - mb) * f64::from(window.data[k])) as f32;
            }
        }
    }
    Some((a, b))
}

/// The art (gray) at a view, `w` x `h` pixels of `per` game pixels each, less its mean, windowed; outside the art, its
/// mean.
fn art_at(keys: &Keys, v: View, (w, h): (usize, usize), per: f64, window: &MatF) -> MatF {
    windowed(&art_raw(keys, v, (w, h), per), window)
}

/// The art drawn (`art_raw`) less its mean, windowed; outside the art, its mean.
fn windowed(vals: &[f32], window: &MatF) -> MatF {
    let (w, h) = (window.w, window.h);
    let (mut sum, mut n) = (0.0, 0usize);
    for g in vals.iter().filter(|g| !g.is_nan()) {
        (sum, n) = (sum + f64::from(*g), n + 1);
    }
    let mean = if n == 0 { 0.0 } else { (sum / n as f64) as f32 };
    let mut m = MatF::new(w, h, 1);
    for (i, v) in vals.iter().enumerate() {
        m.data[i] = (if v.is_nan() { 0.0 } else { v - mean }) * window.data[i];
    }
    m
}

/// The art (gray) at a view as it is, `w` x `h` pixels of `per` game pixels each; not a number outside the art. From
/// the art kept small; from the one half that size again where a pixel drawn is 1.8 of the small one's or more (taken
/// between four pixels of an art much finer than it is drawn, a pixel is not what the picture's is there, which is
/// all of that ground averaged: a glance at a map zoomed all the way out lined up 10 px off); and from the one twice
/// its size where a pixel drawn is under 0.9 of the small one's (at the closest zoom the small art was drawn at three
/// times its size, too soft to tell a zoom 1.2% off: a map that stood there had its pins 26 px off at its corners for
/// as long as it stood). `glances` and `replay`, 22 Dec 2026.
fn art_raw(keys: &Keys, v: View, (w, h): (usize, usize), per: f64) -> Vec<f32> {
    let drawn = per * v.by / SMALL;
    let (art, small) = if drawn >= 1.8 { (&keys.smaller, SMALL * 2.0) } else if drawn < 0.9 { (&keys.fine, SMALL / 2.0) } else { (&keys.small, SMALL) };
    let mut vals = vec![f32::NAN; w * h];
    for y in 0..h {
        for x in 0..w {
            let (ax, ay) = v.to_art(((x as f64 + 0.5) * per, (y as f64 + 0.5) * per));
            if let Some(g) = sample(art, ax / small - 0.5, ay / small - 0.5) {
                vals[y * w + x] = g as f32;
            }
        }
    }
    vals
}

/// The gray art between four pixels, or None off it.
fn sample(art: &Mat, sx: f64, sy: f64) -> Option<f64> {
    let (x0, y0) = (sx.floor(), sy.floor());
    if x0 < 0.0 || y0 < 0.0 || x0 as usize + 1 >= art.w || y0 as usize + 1 >= art.h {
        return None;
    }
    let (fx, fy) = (sx - x0, sy - y0);
    let i = y0 as usize * art.w + x0 as usize;
    let v = |j: usize| f64::from(art.data[j]);
    Some((v(i) * (1.0 - fx) + v(i + 1) * fx) * (1.0 - fy) + (v(i + art.w) * (1.0 - fx) + v(i + art.w + 1) * fx) * fy)
}

/// Key points matched to those of the art (`among` them), and the view most agree on.
fn fit(pic: &Picture, keys: &Keys, among: &[u32]) -> Option<(View, usize, usize)> {
    if among.len() < 20 {
        return None;
    }
    let (kps, desc) = pic.points();
    let train: Vec<Desc> = among.iter().map(|&i| keys.points().desc[i as usize]).collect();
    let (mut src, mut dst) = (vec![], vec![]);
    for (q, t, d1, d2) in features::knn2(desc, &train) {
        if f64::from(d1) <= 0.8 * f64::from(d2) {
            src.push(kps[q]);
            let p = keys.points().pts[among[t] as usize];
            dst.push((f64::from(p.0), f64::from(p.1)));
        }
    }
    let (view, agree) = scale_and_shift(&src, &dst, 2.0 / pic.f)?;
    Some((view, agree, src.len()))
}

/// RANSAC of art = at + by x screen over pairs (no turn), then least squares on those that agree: within `near`
/// screen pixels. The view and how many agree.
fn scale_and_shift(src: &[(f64, f64)], dst: &[(f64, f64)], near: f64) -> Option<(View, usize)> {
    let n = src.len();
    if n < 6 {
        return None;
    }
    let agreeing = |v: &View| -> Vec<usize> {
        (0..n).filter(|&i| {
            let (x, y) = v.to_art(src[i]);
            (x - dst[i].0).hypot(y - dst[i].1) <= near * v.by
        }).collect()
    };
    let mut seed = 0x2545_F491_4F6C_DD1Du64;
    let mut rnd = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    let (mut best, mut best_in): (Option<View>, Vec<usize>) = (None, vec![]);
    for _ in 0..800 {
        let (i, j) = (rnd(), rnd());
        let (sx, sy) = (src[j].0 - src[i].0, src[j].1 - src[i].1);
        let (dx, dy) = (dst[j].0 - dst[i].0, dst[j].1 - dst[i].1);
        let (ls, ld) = (sx.hypot(sy), dx.hypot(dy));
        // far enough apart to say a scale, and the same way on both
        if ls < 40.0 || ld < 1.0 || (sx * dy - sy * dx).abs() / (ls * ld) > 0.05 || sx * dx + sy * dy <= 0.0 {
            continue;
        }
        let by = ld / ls;
        let v = View { by, at: (dst[i].0 - by * src[i].0, dst[i].1 - by * src[i].1) };
        let inl = agreeing(&v);
        if inl.len() > best_in.len() {
            (best, best_in) = (Some(v), inl);
        }
    }
    let mut v = best?;
    for _ in 0..5 {
        let m = best_in.len() as f64;
        let (mut sx, mut sy, mut dx, mut dy) = (0.0, 0.0, 0.0, 0.0);
        for &i in &best_in {
            (sx, sy, dx, dy) = (sx + src[i].0, sy + src[i].1, dx + dst[i].0, dy + dst[i].1);
        }
        let (sx, sy, dx, dy) = (sx / m, sy / m, dx / m, dy / m);
        let (mut num, mut den) = (0.0, 0.0);
        for &i in &best_in {
            let (px, py, qx, qy) = (src[i].0 - sx, src[i].1 - sy, dst[i].0 - dx, dst[i].1 - dy);
            num += px * qx + py * qy;
            den += px * px + py * py;
        }
        if den < 1e-9 {
            break;
        }
        let by = num / den;
        let w = View { by, at: (dx - by * sx, dy - by * sy) };
        let inl = agreeing(&w);
        if inl.len() < best_in.len() {
            break;
        }
        let same = inl == best_in;
        (v, best_in) = (w, inl);
        if same {
            break;
        }
    }
    Some((v, best_in.len()))
}

/// How alike the art at `view` and the picture are: of the parts of the picture (a grid of squares, the interface left
/// out) where either shows anything, the share whose light and dark go together (correlation over 0.5); and how many
/// such parts there were.
pub fn check(pic: &Picture, keys: &Keys, view: View) -> (f64, usize) {
    let (w, h, half) = (pic.half.w, pic.half.h, &pic.half);
    let per = pic.per();
    let at = |x: usize, y: usize| -> Option<f64> {
        let (ax, ay) = view.to_art(((x as f64 + 0.5) * per, (y as f64 + 0.5) * per));
        sample(&keys.small, ax / SMALL - 0.5, ay / SMALL - 0.5)
    };
    let side = (h / 9).max(8);
    let (mut good, mut parts) = (0usize, 0usize);
    for ty in 0..h / side {
        for tx in 0..w / side {
            let (cx, cy) = (((tx as f64 + 0.5) * side as f64) * per, ((ty as f64 + 0.5) * side as f64) * per);
            if !pic.part && covered((cx, cy), pic.size) {
                continue;
            }
            let (mut a, mut b) = (Vec::with_capacity(side * side), Vec::with_capacity(side * side));
            for y in ty * side..(ty + 1) * side {
                for x in tx * side..(tx + 1) * side {
                    if !pic.out[y * w + x]
                        && let Some(v) = at(x, y)
                    {
                        a.push(f64::from(half.data[y * w + x]));
                        b.push(v);
                    }
                }
            }
            if a.len() < side * side / 2 {
                continue;
            }
            let n = a.len() as f64;
            let (ma, mb) = (a.iter().sum::<f64>() / n, b.iter().sum::<f64>() / n);
            let (mut sab, mut saa, mut sbb) = (0.0, 0.0, 0.0);
            for (x, y) in a.iter().zip(&b) {
                let (p, q) = (x - ma, y - mb);
                (sab, saa, sbb) = (sab + p * q, saa + p * p, sbb + q * q);
            }
            // Where the art is plain (the sea, the dark around it) it says nothing, whatever the picture has there:
            // the game lays a haze over its sea and its own names and icons on it, and a view of islands in open
            // water was "alike" in 0.51 to 0.56 of its squares, at the edge of what is taken: on a map that stood
            // there the pins went and came (64 of 1248 pictures of a recording had no view, 22 Dec 2026).
            if sbb / n < 16.0 {
                continue;
            }
            parts += 1;
            if saa > 0.0 && sbb > 0.0 && sab / (saa * sbb).sqrt() > 0.5 {
                good += 1;
            }
        }
    }
    (if parts == 0 { 0.0 } else { good as f64 / parts as f64 }, parts)
}

/// A picture's colour is off the art's by more than this (of 255, either with what lies around it taken off) where
/// the game draws something of its own over its map.
const ICON_OFF: f32 = 24.0;
/// What lies around a pixel, for `ICON_OFF`: this far each way (pixels of `half`).
const AROUND: usize = 12;

/// Sums of a `w` x `h` field over any rectangle of it.
struct Sums<const N: usize> {
    w: usize,
    s: Vec<[f64; N]>,
}

impl<const N: usize> Sums<N> {
    fn new(w: usize, h: usize) -> Sums<N> {
        Sums { w, s: vec![[0.0; N]; (w + 1) * (h + 1)] }
    }

    /// Of these numbers of each pixel, several at once: one after the other they went through the whole picture as many times.
    fn of(mut self, at: impl Fn(usize) -> [f64; N]) -> Sums<N> {
        let (w, line) = (self.w, self.w + 1);
        for y in 0..self.s.len() / line - 1 {
            let (above, row) = self.s[y * line..(y + 2) * line].split_at_mut(line);
            let mut sum = [0.0; N];
            for x in 0..w {
                let v = at(y * w + x);
                for k in 0..N {
                    sum[k] += v[k];
                    row[x + 1][k] = above[x + 1][k] + sum[k];
                }
            }
        }
        self
    }

    /// Over x0..x1, y0..y1 (the ends not in it).
    fn over(&self, x0: usize, y0: usize, x1: usize, y1: usize) -> [f64; N] {
        let w = self.w + 1;
        let (a, b, c, d) = (&self.s[y1 * w + x1], &self.s[y0 * w + x1], &self.s[y1 * w + x0], &self.s[y0 * w + x0]);
        std::array::from_fn(|k| a[k] - b[k] - c[k] + d[k])
    }
}

/// How far around a place the game's darkening of its map is told (pixels of `half` each way): several icons wide, so
/// that one icon there does not say it.
const SHADE: usize = 24;

/// Whether the game's own map shows something of its own at each of these places of its picture (the pin's number,
/// where, and whether the game has a map mark for what the pin is): our pin is not drawn over it. Told from the
/// picture, not from the game's tables: the game shows its chests, Lumin and challenges only at its two closest zooms
/// and by the player's own filters, and what a player has yet to find not at all (22 Dec 2026: 83 to 86% of the chest
/// pins in view had the game's icon on them at 2.81 and 3.2 times the art, 17% at 2.42).
///
/// Something of the game's own: the picture's colour off the art's there, each less what lies around it (the art's
/// tones are not the picture's to the last shade, and an icon is small). Under a pin the game has a mark for, three
/// tenths of the 7 x 7 pixels (of `half`) around it are; under any other, half of the 5 x 5 at its very place (an icon
/// beside it is not on it). None where too little of that is to be seen: under the game's interface, or our own pins.
///
/// What was told of a pin before (the last value given with it) holds until the picture says otherwise by a tenth more
/// or less than that: a pin at the very edge of the rule was drawn in one look and not in the next.
pub fn shown_by_game(pic: &Picture, keys: &Keys, view: View, pins: &[(usize, (f64, f64), bool, Option<bool>)]) -> Vec<(usize, Option<bool>)> {
    let sure = |was: Option<bool>| was.map_or(0.0, |was| if was { -0.1 } else { 0.1 });
    off_the_art(pic, keys, view, pins).into_iter().zip(pins).map(|((pin, off), p)| (pin, off.map(|off| off >= if p.2 { 0.3 } else { 0.5 } + sure(p.3)))).collect()
}

/// How much of the picture at each of these places is something of the game's own (`shown_by_game`): a share of the 7 x 7 pixels
/// there, or of 5 x 5.
fn off_the_art(pic: &Picture, keys: &Keys, view: View, pins: &[(usize, (f64, f64), bool, Option<bool>)]) -> Vec<(usize, Option<f64>)> {
    if pins.is_empty() {
        return vec![];
    }
    let per = pic.per();
    // (only the part of the picture that says anything of the pins asked. On a map that is pushed to one side they come in at one
    // edge, and the rest was 40 ms of work at every look)
    let (px, far) = (|v: f64| (v / per).floor() as i64, (SHADE.max(AROUND) + 4) as i64);
    let part = |size: usize, of: fn(&(f64, f64)) -> f64| {
        let (least, most) = pins.iter().map(|p| px(of(&p.1))).fold((i64::MAX, i64::MIN), |(a, b), v| (a.min(v), b.max(v)));
        ((least.saturating_sub(far)).clamp(0, size as i64) as usize, (most.saturating_add(far + 1)).clamp(0, size as i64) as usize)
    };
    let ((left, right), (top, bottom)) = (part(pic.half.w, |p| p.0), part(pic.half.h, |p| p.1));
    let (w, h) = (right.saturating_sub(left), bottom.saturating_sub(top));
    if w == 0 || h == 0 {
        return pins.iter().map(|p| (p.0, None)).collect();
    }
    let rows = |y: usize| ((top + y) * pic.half.w + left)..((top + y) * pic.half.w + right);
    let out: Vec<bool> = (0..h).flat_map(|y| pic.out[rows(y)].iter().copied()).collect();
    let colours: Vec<u8> = (0..h).flat_map(|y| pic.colours.data[rows(y).start * 3..rows(y).end * 3].iter().copied()).collect();
    // the art at the view, in colour; not a number off it. From the smaller art where a pixel here is more than one
    // and a half of the other's (the farthest zooms): between four pixels of an art much finer than the picture, its
    // fine lines come and go from pixel to pixel and look like something drawn over it
    let (art, shrunk) = if per * view.by / SMALL > 1.5 { (&keys.colours[1], SMALL * 2.0) } else { (&keys.colours[0], SMALL) };
    let mut drawn = vec![f32::NAN; w * h * 3];
    for y in 0..h {
        for x in 0..w {
            let (ax, ay) = view.to_art((((left + x) as f64 + 0.5) * per, ((top + y) as f64 + 0.5) * per));
            let (sx, sy) = (ax / shrunk - 0.5, ay / shrunk - 0.5);
            let (x0, y0) = (sx.floor(), sy.floor());
            if x0 < 0.0 || y0 < 0.0 || x0 as usize + 1 >= art.w || y0 as usize + 1 >= art.h {
                continue;
            }
            let (fx, fy) = ((sx - x0) as f32, (sy - y0) as f32);
            let i = (y0 as usize * art.w + x0 as usize) * 3;
            for c in 0..3 {
                let v = |j: usize| f32::from(art.data[j + c]);
                drawn[(y * w + x) * 3 + c] = (v(i) * (1.0 - fx) + v(i + 3) * fx) * (1.0 - fy) + (v(i + art.w * 3) * (1.0 - fx) + v(i + art.w * 3 + 3) * fx) * fy;
            }
        }
    }
    let on_art = |i: usize| !drawn[i * 3].is_nan();
    let told = |i: usize| on_art(i) && !out[i];
    // The square about each pin that is asked below, and the pixels in one: only they are worked out. (All of the picture's were, 30 ms
    // of work at every look at a map zoomed in, for the one in ten that a pin asks for.)
    let square = |&(_, (x, y), marked, _): &(usize, (f64, f64), bool, Option<bool>)| {
        let (cx, cy) = (px(x) - left as i64, px(y) - top as i64);
        let r = if marked { 3 } else { 2 };
        (cx >= 0 && cy >= 0 && cx < w as i64 && cy < h as i64)
            .then(|| (((cx - r).max(0) as usize, (cy - r).max(0) as usize, ((cx + r + 1) as usize).min(w), ((cy + r + 1) as usize).min(h)), ((2 * r + 1) * (2 * r + 1)) as f64))
    };
    let mut asked = vec![false; w * h];
    for ((x0, y0, x1, y1), _) in pins.iter().filter_map(square) {
        for y in y0..y1 {
            asked[y * w + x0..y * w + x1].fill(true);
        }
    }
    let asked: Vec<usize> = (0..w * h).filter(|i| asked[*i] && told(*i)).collect();
    // each colour less its mean around: of the art where it is drawn, of the picture everywhere
    let there = Sums::new(w, h).of(|i| [f64::from(u8::from(on_art(i))), f64::from(u8::from(told(i)))]);
    let mut sums = Sums::new(w, h);
    let mut off = vec![false; w * h];
    let mut most = vec![0f32; w * h];
    for c in 0..3 {
        // (the art's and the picture's; the same where the picture shows the art; and there the art's times itself and times the picture's)
        sums = sums.of(|i| {
            let (a, p) = (if on_art(i) { f64::from(drawn[i * 3 + c]) } else { 0.0 }, f64::from(colours[i * 3 + c]));
            if told(i) { [a, p, a, p, a * a, a * p] } else { [a, p, 0.0, 0.0, 0.0, 0.0] }
        });
        // How strongly the picture shows the art's tones about a place: the game draws its map darker towards the
        // picture's bottom and sides, and there a pond's edge was as far off the art as an icon is (chests beside
        // one were not drawn, 23 Dec 2026).
        let strength = |x: usize, y: usize| -> f32 {
            let (x0, y0, x1, y1) = (x.saturating_sub(SHADE), y.saturating_sub(SHADE), (x + SHADE + 1).min(w), (y + SHADE + 1).min(h));
            let ([_, n], [_, _, a, p, aa, ap]) = (there.over(x0, y0, x1, y1), sums.over(x0, y0, x1, y1));
            let (var, cov) = (aa - a * a / n.max(1.0), ap - a * p / n.max(1.0));
            // (ground all of one tone says nothing)
            if n < 1.0 || var < n * 9.0 { 1.0 } else { (cov / var).clamp(0.4, 1.0) as f32 }
        };
        for &i in &asked {
            let (x, y) = (i % w, i / w);
            let (x0, y0, x1, y1) = (x.saturating_sub(AROUND), y.saturating_sub(AROUND), (x + AROUND + 1).min(w), (y + AROUND + 1).min(h));
            let [n, _] = there.over(x0, y0, x1, y1);
            let [a, p, ..] = sums.over(x0, y0, x1, y1);
            let art_lifted = (drawn[i * 3 + c] - (a / n) as f32) * strength(x, y);
            let pic_lifted = f32::from(colours[i * 3 + c]) - (p / ((x1 - x0) * (y1 - y0)) as f64) as f32;
            most[i] = most[i].max((pic_lifted - art_lifted).abs());
        }
    }
    for i in asked {
        off[i] = most[i] > ICON_OFF;
    }
    pins.iter().map(|p| {
        let of = square(p).and_then(|((x0, y0, x1, y1), all)| {
            let [_, n] = there.over(x0, y0, x1, y1);
            let is = (y0..y1).flat_map(|y| &off[y * w + x0..y * w + x1]).filter(|off| **off).count();
            (n * 10.0 >= all * 6.0).then(|| is as f64 / n)
        });
        (p.0, of)
    }).collect()
}

/// A square of the picture for telling the game's own menus over its map: this many game pixels across at 1080p.
const MENU_CELL: f64 = 64.0;

/// Where the game has a menu of its own over its map (the custom marker's panel, a place's card, a teleport's): the
/// picture in squares of `MENU_CELL`, true where it is not the map. No pin is drawn there. Told from the picture
/// against the art at the view (each art given, the first that covers a square): under a panel the square's colour is
/// far off the art's (60 to 180 of 255 under the custom marker's panel in the owner's picture of it, 22 Dec 2026, and 0
/// to 20 on the open map, 30 to 60 in the shade at the map's left edge), or a little off it with the art's own shapes
/// gone. A square with most of those around it under a menu is under it too. With how many squares across.
pub fn menus(pic: &Picture, arts: &[(&Keys, View)]) -> (usize, Vec<bool>) {
    let (w, h, per) = (pic.half.w, pic.half.h, pic.per());
    let side = ((MENU_CELL * pic.size.1 as f64 / 1080.0 / per).round() as usize).max(4);
    let (across, down) = (w.div_ceil(side), h.div_ceil(side));
    // (asked of the picture as it is, the menus told before not left out of it)
    let left_out = if pic.plain.is_empty() { &pic.out } else { &pic.plain };
    let mut under = vec![false; across * down];
    for cy in 0..down {
        for cx in 0..across {
            for (keys, view) in arts {
                let art = &keys.colours[0];
                // every second pixel of the square each way: the picture's colour and the art's there
                let (mut n, mut seen, mut drawn) = (0usize, [0f64; 3], [0f64; 3]);
                let mut pairs: Vec<(f64, f64)> = vec![];
                let mut whole = 0usize;
                for y in (cy * side..((cy + 1) * side).min(h)).step_by(2) {
                    for x in (cx * side..((cx + 1) * side).min(w)).step_by(2) {
                        whole += 1;
                        if left_out[y * w + x] {
                            continue;
                        }
                        let (ax, ay) = view.to_art(((x as f64 + 0.5) * per, (y as f64 + 0.5) * per));
                        let (sx, sy) = ((ax / SMALL) as i64, (ay / SMALL) as i64);
                        if sx < 0 || sy < 0 || sx as usize >= art.w || sy as usize >= art.h {
                            continue;
                        }
                        let (i, j) = ((y * w + x) * 3, (sy as usize * art.w + sx as usize) * 3);
                        for c in 0..3 {
                            seen[c] += f64::from(pic.colours.data[i + c]);
                            drawn[c] += f64::from(art.data[j + c]);
                        }
                        pairs.push((f64::from(pic.colours.data[i + 1]), f64::from(art.data[j + 1])));
                        n += 1;
                    }
                }
                if n * 2 < whole {
                    continue;
                }
                let off = (0..3).map(|c| ((seen[c] - drawn[c]) / n as f64).abs()).fold(0.0, f64::max);
                let (mp, ma) = (pairs.iter().map(|p| p.0).sum::<f64>() / n as f64, pairs.iter().map(|p| p.1).sum::<f64>() / n as f64);
                let (mut pa, mut pp, mut aa) = (0.0, 0.0, 0.0);
                for (p, a) in &pairs {
                    (pa, pp, aa) = (pa + (p - mp) * (a - ma), pp + (p - mp) * (p - mp), aa + (a - ma) * (a - ma));
                }
                let shapes_gone = aa / n as f64 > 36.0 && (pp <= 0.0 || pa / (pp * aa).sqrt() < 0.25);
                // The game darkens its map along the picture's edges, most at the bottom (to a third and less): that is
                // the art's own colour, dimmer, and no menu. (Told by how far off alone, the strip above the area's name
                // was under a menu in half to nine in ten of the looks at a dragged map and not in the rest, and the
                // pins there went and came: 300 pictures of a drag, 23 Dec 2026.)
                let (seen, drawn) = (seen.map(|v| v / n as f64), drawn.map(|v| v / n as f64));
                let dimmed = (0..3).map(|c| seen[c] * drawn[c]).sum::<f64>() / drawn.iter().map(|v| v * v).sum::<f64>().max(1.0);
                let shade = (0.12..=1.0).contains(&dimmed) && (0..3).all(|c| (seen[c] - dimmed * drawn[c]).abs() <= 20.0);
                under[cy * across + cx] = off > 70.0 && !shade || off > 25.0 && shapes_gone;
                break;
            }
        }
    }
    let told = under.clone();
    for cy in 0..down {
        for cx in 0..across {
            let around = (-1i64..=1).flat_map(|dy| (-1i64..=1).map(move |dx| (dx, dy))).filter(|d| *d != (0, 0))
                .filter(|(dx, dy)| { let (x, y) = (cx as i64 + dx, cy as i64 + dy); x >= 0 && y >= 0 && (x as usize) < across && (y as usize) < down && told[y as usize * across + x as usize] }).count();
            under[cy * across + cx] = told[cy * across + cx] && around >= 2 || around >= 5;
        }
    }
    // a menu is a panel: squares in one piece of ten or more. Fewer together are something on the map itself (a name,
    // a cluster of the game's icons, the shade at its edge)
    let mut piece = vec![usize::MAX; across * down];
    for start in 0..across * down {
        if !under[start] || piece[start] != usize::MAX {
            continue;
        }
        let (mut stack, mut members) = (vec![start], vec![]);
        piece[start] = start;
        while let Some(i) = stack.pop() {
            members.push(i);
            let (x, y) = (i % across, i / across);
            for (nx, ny) in [(x.wrapping_sub(1), y), (x + 1, y), (x, y.wrapping_sub(1)), (x, y + 1)] {
                if nx < across && ny < down && under[ny * across + nx] && piece[ny * across + nx] == usize::MAX {
                    piece[ny * across + nx] = start;
                    stack.push(ny * across + nx);
                }
            }
        }
        if members.len() < 10 {
            members.iter().for_each(|i| under[*i] = false);
        }
    }
    (across, under)
}

/// Whether a place of the game's picture (px) is under one of the game's menus (`menus`).
pub fn under_menu(menus: &(usize, Vec<bool>), (x, y): (f64, f64), size: (usize, usize)) -> bool {
    let side = MENU_CELL * size.1 as f64 / 1080.0;
    let (cx, cy) = ((x / side).floor(), (y / side).floor());
    cx >= 0.0 && cy >= 0.0 && (cx as usize) < menus.0 && menus.1.get(cy as usize * menus.0 + cx as usize).copied().unwrap_or(false)
}

/// The menus told at a look (`now`), as they count: while the map moves a square is under one, or not any more, once two
/// looks in a row say so (`had`: as counted before, `last`: as told at the look before). A picture of a map on its way
/// and the art at a view a pixel or two off differ here and there, and each such look took the pins off a part of the
/// map and gave them back at the next.
fn calm(now: &(usize, Vec<bool>), last: &(usize, Vec<bool>), had: &(usize, Vec<bool>), moving: bool) -> (usize, Vec<bool>) {
    if !moving || (now.0, now.1.len()) != (last.0, last.1.len()) || (now.0, now.1.len()) != (had.0, had.1.len()) {
        return now.clone();
    }
    (now.0, (0..now.1.len()).map(|i| if now.1[i] == last.1[i] { now.1[i] } else { had.1[i] }).collect())
}

/// The tick on one of the full map's icons: its middle right of and below the icon's, its radius, and how far off that
/// its middle may be found, in pixels of `Picture::fine`. Measured on a recording of the owner's map (4K, 22 Dec 2026):
/// 462 of the 560 with much of its green about them had it within half a pixel of here.
const TICK: f64 = 6.0;
const TICK_R: f64 = 5.0;
const TICK_OFF: f64 = 1.2;

/// The green of the tick's badge on the full map: RGB about 184, 245, 107, in Astra and Idyll alike (4K, 23 Dec 2026; a
/// recording saved with red and blue the other way round had it as a mint).
fn green(p: &[u8]) -> bool {
    let (b, g, r) = (i32::from(p[0]), i32::from(p[1]), i32::from(p[2]));
    g > 170 && g - b > 75 && g - r > 35
}

/// Whether the game's icon at a place of the picture (`fine` pixels) has its tick: how much of the badge there is its
/// green (the tick itself is dark), and how much of a ring around it. A badge is a disc: much of the green outside it
/// is a lawn of the map's or another thing. The disc's own middle has to be where a badge's is, or it is a neighbour's.
fn tick_at(fine: &Mat, (x, y): (f64, f64)) -> (f64, f64, f64) {
    let (cx, cy, reach) = (x + TICK, y + TICK, TICK_R + 3.0);
    if fine.c < 3 || cx < reach || cy < reach || cx + reach >= fine.w as f64 || cy + reach >= fine.h as f64 {
        return (0.0, 0.0, 99.0);
    }
    let (mut disc, mut in_disc, mut ring, mut in_ring, mut sx, mut sy) = (0u32, 0u32, 0u32, 0u32, 0.0, 0.0);
    for py in (cy - reach) as usize..=(cy + reach) as usize {
        for px in (cx - reach) as usize..=(cx + reach) as usize {
            let (dx, dy) = (px as f64 + 0.5 - cx, py as f64 + 0.5 - cy);
            let (d, is) = (dx.hypot(dy), green(&fine.data[(py * fine.w + px) * fine.c..]));
            if d <= TICK_R {
                (disc, in_disc) = (disc + 1, in_disc + u32::from(is));
            } else if d > TICK_R + 1.5 && d <= reach {
                (ring, in_ring) = (ring + 1, in_ring + u32::from(is));
            }
            if is && d <= TICK_R + 1.5 {
                (sx, sy) = (sx + dx, sy + dy);
            }
        }
    }
    let n = f64::from(in_disc.max(1));
    (f64::from(in_disc) / f64::from(disc.max(1)), f64::from(in_ring) / f64::from(ring.max(1)), (sx / n).hypot(sy / n))
}

fn is_tick((disc, ring, off): (f64, f64, f64)) -> bool {
    disc >= 0.3 && ring <= 0.25 && off <= TICK_OFF
}

/// The pins on the checklist whose icon on the game's own map carries its tick in this picture: had already, the game
/// says. Only where the game was told to show an icon (`Icons`), and not where the badge may as well be another pin's.
fn ticked(pic: &Picture, view: View, world: &World, icons: &Icons) -> Vec<usize> {
    let at = |i: usize| { let q = view.to_screen((f64::from(world.pins[i].x), f64::from(world.pins[i].y))); (q.0 * pic.f, q.1 * pic.f) };
    let shown: Vec<(usize, (f64, f64), (f64, f64, f64))> = icons.shown.iter().filter(|(i, s)| **s && world.pins.get(**i).is_some_and(Pin::marked)).filter_map(|(&i, _)| {
        let q = at(i);
        let badge = ((q.0 + TICK) / pic.f, (q.1 + TICK) / pic.f);
        (q.0 >= 0.0 && q.1 >= 0.0 && badge.0 < pic.size.0 as f64 && badge.1 < pic.size.1 as f64 && !pic.left_out(badge)).then(|| (i, q, tick_at(&pic.fine, q)))
    }).filter(|s| is_tick(s.2)).collect();
    shown.iter().filter(|(i, q, t)| world.pins[*i].check.is_some()
        && !shown.iter().any(|(j, p, u)| j != i && (p.0 - q.0).hypot(p.1 - q.1) < TICK_R && (u.2 < t.2 + 0.5)))
        .map(|s| s.0).collect()
}

/// A pin's tick is believed once this many looks saw it.
const TICK_LOOKS: u8 = 2;

/// The ticks seen on the full map, by world and pin's key: how many looks saw each.
#[derive(Default)]
struct Ticked {
    looks: HashMap<(&'static str, String), u8>,
}

impl Ticked {
    /// What a look saw ticked: those of them believed by now, each once a run.
    fn saw(&mut self, world: &World, pins: &[usize]) -> Vec<usize> {
        pins.iter().copied().filter(|&i| {
            let n = self.looks.entry((world.region.id, world.pins[i].key.clone())).or_default();
            *n = n.saturating_add(1);
            *n == TICK_LOOKS
        }).collect()
    }
}

/// Whether our own pins may be in a look's picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ours {
    /// Some are in this one: their places are left out of it.
    Here,
    /// None is in this one, as none was drawn yet; they may be in the next.
    NotYet,
    /// They are in no picture ever: Windows keeps them out of copies of the screen, or the pictures are of the game's window alone.
    Never,
}

/// Which of the world's pins the game's own map shows itself, as its pictures told (`shown_by_game`), for one zoom of
/// one world's map: at another the game shows others.
#[derive(Clone, Default)]
pub struct Icons {
    /// Told otherwise than in `shown`, once.
    other: HashSet<usize>,
    /// Those of `shown` told at the zoom before, not at this one yet.
    before: HashSet<usize>,
    world: &'static str,
    by: f64,
    /// Which step of its zoom the game's map is at: at which it has no marks of some sorts, whatever a picture says.
    step: Option<u8>,
    /// Told: the game shows its own there, or not.
    shown: HashMap<usize, bool>,
    /// Of those of the kinds the game has marks for: told to have none, and not for sure yet (`COMES_ON`).
    unsure: HashMap<usize, Doubt>,
    /// Told to have none at the zoom before, and asked anew at this one as if never told (our own pins may be in the picture).
    none: HashSet<usize>,
    /// Not told yet, and how many pictures could not say.
    asked: HashMap<usize, u8>,
    /// Kinds of marks (`Kind::id`) of a world: whether the game had one at nearly every place it may, as far as it was told for sure
    /// (`NEARLY_ALL`). Kept from zoom to zoom, and when it is another world's turn.
    usual: Vec<(&'static str, String, bool)>,
}

/// The game nearly always has a mark of a kind: at three in four of its places or more, eight told at the least. (28 Dec 2026, ten
/// moments of the owner's: at 161 of 207 chests, 53 of 59 and 16 of 19 of two other kinds, and at 0 of 12, 0 of 5, 2 of 9 and 7 of 16
/// of four more.)
const NEARLY_ALL: (usize, usize) = (8, 3);

/// None of the game's icons at a place says that the game shows none there only once the place has been in the pictures this
/// long. While its map moves the game looks 20 times a second which of its marks have come into view, and puts them on after
/// that (`VIEWPORT_REFRESH_INTERVAL`, `loadVisibleMarks` of its script, build 4238634): a look 15 to 54 ms after a place came in
/// at the picture's edge had no icon there yet, and with what is told of a place not asked again while the map moves, that held
/// for the whole push. At all ten marks so told the pins ran on past the map's stand there by up to 280 px; at the eight first
/// looked at later than that they waited with it (24 stands in 29 s of the owner's pushes, 28 Dec 2026).
const COMES_ON: Duration = Duration::from_millis(250);

/// None of the game's icons was at a place, but one may come on yet.
#[derive(Clone, Copy)]
struct Doubt {
    /// When the first picture was taken that had the place whole, at this zoom. None: none had yet.
    since: Option<Instant>,
    /// The place came into the picture, and none was told of it before: the game may have a mark there for all we know. (Else it
    /// was told to have none at the zoom before: that holds until the game's icon is seen there.)
    came: bool,
}

impl Doubt {
    /// In a picture `taken` then the game's icon would be on.
    fn over(&self, taken: Instant) -> bool {
        self.since.is_some_and(|s| taken.saturating_duration_since(s) >= COMES_ON)
    }
}

/// Half of one of the game's icons, in pixels of a picture's `half`.
const WHOLE_ICON: f64 = 4.0;
/// One of the game's icons lies over a place this near (px, 1080p).
const LIES_OVER: f64 = 18.0;
/// And one of our pins this much further off still hides a third of the icon's place, where it is in the pictures.
const BESIDE: f64 = 10.0;

impl Icons {
    /// A look at a picture `taken` then settles a doubt: the game's icons would be on by now.
    fn due(&self, taken: Instant) -> bool {
        self.unsure.values().any(|d| d.over(taken))
    }

    /// After a look at `pic` gave `view` of `world`: every pin in the picture asked again but those we draw (our own
    /// pin is over them: left out of the picture, they cannot be told, and stay as they were told). One that three
    /// pictures could not tell is drawn. The pins free to draw.
    ///
    /// `moving`: the map is being moved. Only pins not told yet are asked then: what the game shows at a place does
    /// not change with the map's place, and asking every pin at every look was a fifth of a look's work, with pins
    /// near the rule's edge coming and going as the map went. And those not told for sure (`COMES_ON`; `taken`: when the
    /// picture was).
    ///
    /// A pin is only asked once the game's icon there would be in the picture whole: told from half of one at the
    /// picture's edge, some were drawn, and taken off again further in. With none of our pins in the picture (`ours`) one
    /// not told yet of a kind the game has no mark for is free until it is told, so that it comes in with the map. Where the files say
    /// so of its sort at this zoom it stays once drawn, though the next picture has it in it and tells nothing (they all went off then,
    /// and came back at the look after); any other is lifted for that look, as the game's icon may be under it. And one that comes in
    /// later is asked first: drawn at once, it would hide a mark of the game's beside it, which then counts as none (`stops`).
    ///
    /// And with our pins in no picture ever, those of the sorts the game's files have no mark for at this zoom are free without being
    /// asked, but where a mark it does have there lies over them, or the player's own arrow (`arrow`). With the map zoomed all the way
    /// out a picture says next to nothing: 46 in a hundred bare places looked like an icon, and 25 of the pins the game has none for
    /// there (5400 looks of the owner's, 28 Dec 2026), so they came in with the map as it was moved, and one in four went off each time
    /// it stopped.
    #[allow(clippy::too_many_arguments)]
    pub fn after(mut self, id: &'static str, world: &World, pic: &Picture, keys: &Keys, view: View, had: &Arc<HashSet<usize>>, moving: bool, ours: Ours, taken: Instant, arrow: Option<(f64, f64)>) -> (Icons, Arc<HashSet<usize>>) {
        let (unseen, never_seen) = (ours != Ours::Here, ours == Ours::Never);
        // (with our own pins in the picture it begins with nothing: one kept drawn would hide the icon that says otherwise)
        let another = (self.by / view.by - 1.0).abs() > 0.005;
        let same = self.world == id;
        let ui = alogs_sanctum::vision::ui_scale(pic.size.0, pic.size.1);
        // (halfway between two steps it goes by the one before)
        let step = Some(world.region.step(1.0 / (view.by * ui), self.step.filter(|_| same)));
        let sorts = world.sorts();
        let never = |i: usize| step.is_some_and(|s| s >= sorts[i].gone);
        if self.world != id || another && !unseen {
            // (but where the game had none, it is taken to have none until its icon is seen there)
            let had_none = |i: &usize| same && match self.shown.get(i) { Some(shown) => !shown && !self.unsure.get(i).is_some_and(|d| d.came), None => self.none.contains(i) };
            let none = self.shown.keys().chain(&self.none).copied().filter(had_none).collect();
            self = Icons { world: id, by: view.by, step, none, usual: self.usual, ..Icons::default() };
        } else if another {
            // Another zoom: the game may show others. What was told of the pins in the picture holds until two looks say
            // otherwise, as at one zoom: begun with nothing, by the first look alone, taken of a map still settling,
            // up to 9 of 360 pins went off for one drawing and came back (every drawing of 41 notches, 23 Dec 2026).
            let in_picture = |i: &usize| world.pins.get(*i).is_some_and(|p| {
                let q = view.to_screen((f64::from(p.x), f64::from(p.y)));
                q.0 >= 0.0 && q.1 >= 0.0 && q.0 < pic.size.0 as f64 && q.1 < pic.size.1 as f64
            });
            // (its marks of the sorts it has none of at this zoom are gone at once)
            let shown: HashMap<usize, bool> = self.shown.into_iter().filter(|(i, shown)| in_picture(i) && !(*shown && never(*i))).collect();
            // (its icons come on as they do on a map that moves)
            let unsure = shown.iter().filter(|(i, shown)| !**shown && sorts.get(**i).is_some_and(|p| p.mark && !never(**i)))
                .map(|(i, _)| (*i, Doubt { since: Some(taken), came: self.unsure.get(i).is_some_and(|d| d.came) })).collect();
            self = Icons { world: id, by: view.by, step, before: shown.keys().copied().collect(), shown, unsure, usual: self.usual, ..Icons::default() };
        }
        self.step = step;
        if never_seen {
            self.shown.retain(|i, shown| !(*shown && never(*i)));
        }
        let e = WHOLE_ICON * pic.per();
        let whole = |q: (f64, f64)| q.0 >= e && q.1 >= e && q.0 < pic.size.0 as f64 - e && q.1 < pic.size.1 as f64 - e;
        let in_view: Vec<(usize, (f64, f64), bool, Option<bool>)> = sorts.iter().enumerate().filter_map(|(i, p)| {
            if never_seen && never(i) {
                return None;
            }
            let q = view.to_screen((f64::from(p.x), f64::from(p.y)));
            if !whole(q) {
                return None;
            }
            let was = self.shown.get(&i).copied();
            if moving && was.is_some() && !self.before.contains(&i) && !self.unsure.contains_key(&i) {
                return None;
            }
            (![(-e, -e), (e, -e), (-e, e), (e, e)].iter().any(|d| covered((q.0 + d.0, q.1 + d.1), pic.size))).then_some((i, q, p.marked, was))
        }).collect();
        // (one in doubt that is not in the picture any more, or not whole, comes into it anew: seen once at the edge and then
        // again much later, it would be told for sure by the first look, too early once more. Of one that had none at the zoom
        // before only the time begins anew: our pin stays, beside the picture's edge and the game's interface too)
        if !self.unsure.is_empty() {
            let asked: HashSet<usize> = in_view.iter().map(|q| q.0).collect();
            let (shown, other, before) = (&mut self.shown, &mut self.other, &mut self.before);
            self.unsure.retain(|i, d| {
                match (asked.contains(i), d.since, d.came) {
                    (true, None, _) => *d = Doubt { since: Some(taken), came: true },
                    (true, ..) => {}
                    (false, _, false) => d.since = None,
                    (false, _, true) => {
                        (shown.remove(i), other.remove(i), before.remove(i));
                        return false;
                    }
                }
                true
            });
        }
        // Drawn and in the picture, but not told yet (free by its kind): it stays until two looks say otherwise of the
        // pin itself. One icon told of a kind took all of the kind not told yet off at once, up to 16 at a time, and
        // most came back within half a second (the map zoomed all the way out in one go, 23 Dec 2026).
        let held: HashSet<usize> = if same && unseen { in_view.iter().map(|q| q.0).filter(|i| had.contains(i) && !self.shown.contains_key(i)).collect() } else { HashSet::new() };
        for (i, said) in shown_by_game(pic, keys, view, &in_view) {
            match said {
                // (told otherwise than before: once more, before a pin goes or comes for it. Some pins were told one
                // way and the other in turn, 1170 times in 300 pictures of a drag.)
                Some(shown) if self.shown.get(&i).map_or(shown && held.contains(&i), |was| *was != shown) && self.other.insert(i) => {}
                Some(shown) => {
                    if self.shown.insert(i, shown).is_none() && !shown && sorts[i].mark && !never(i) {
                        self.unsure.insert(i, Doubt { since: Some(taken), came: !self.none.contains(&i) });
                    }
                    if shown || self.unsure.get(&i).is_some_and(|d| d.over(taken)) {
                        self.unsure.remove(&i);
                    }
                    self.asked.remove(&i);
                    self.other.remove(&i);
                    self.before.remove(&i);
                }
                None if !self.shown.contains_key(&i) => {
                    let n = self.asked.entry(i).or_default();
                    *n += 1;
                    if *n >= 3 {
                        self.shown.insert(i, false);
                    }
                }
                // (nor will a later one tell, as with our own pin over the place: it is as it was told)
                None => {
                    if self.unsure.get(&i).is_some_and(|d| d.over(taken)) {
                        self.unsure.remove(&i);
                    }
                }
            }
        }
        // (which kinds it has a mark of nearly wherever it may. Those in doubt are all places it seemed to have none at: left out,
        // eight marks and nine places without one would count as eight of eight each time the map is zoomed. So a kind is told only when
        // it comes out the same whatever those turn out to be)
        let mut told: HashMap<usize, [usize; 3]> = HashMap::new();
        for (i, shown) in self.shown.iter().filter(|(i, _)| sorts[**i].mark && !never(**i)) {
            told.entry(sorts[*i].kind).or_default()[if self.unsure.contains_key(i) { 2 } else { usize::from(*shown) }] += 1;
        }
        for (kind, [none, has, doubted]) in told {
            let (usual, not) = (has >= NEARLY_ALL.1 * (none + doubted), has + doubted < NEARLY_ALL.1 * none);
            if none + has >= NEARLY_ALL.0 && (usual || not) && let Some(kind) = world.kinds.get(kind) {
                match self.usual.iter_mut().find(|u| u.0 == id && u.1 == kind.id) {
                    Some(u) => u.2 = usual,
                    None => self.usual.push((id, kind.id.clone(), usual)),
                }
            }
        }
        // (of a kind the game may have marks for: when it showed none of three or more told at this zoom)
        let mut of_kind: HashMap<usize, (usize, usize)> = HashMap::new();
        for (i, shown) in &self.shown {
            let k = of_kind.entry(sorts[*i].kind).or_default();
            if *shown { k.1 += 1 } else { k.0 += 1 }
        }
        let none_of: Vec<usize> = of_kind.iter().filter(|(_, k)| k.0 >= 3 && k.1 == 0).map(|(kind, _)| *kind).collect();
        let ours = |i: usize, p: &crate::world::Sort| !p.marked || never(i) || none_of.contains(&p.kind);
        // (the marks it has, by the pictures; those it always has until a picture has none there)
        let told = self.shown.iter().filter(|(i, shown)| **shown && sorts[**i].mark).map(|(i, _)| *i);
        let always = sorts.iter().enumerate().filter(|(i, p)| p.always && !self.shown.contains_key(i)).map(|(i, _)| i);
        let arrow = arrow.map(|a| (a.0 as f32, a.1 as f32));
        let mut has: Vec<(f32, f32)> = if step.is_some() { told.chain(always).filter(|i| !never(*i)).map(|i| (sorts[i].x, sorts[i].y)).chain(arrow).collect() } else { vec![] };
        has.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        // (at another zoom its marks are asked anew: none of ours stays so near one that it hides a good part of it in the next picture)
        let far = ((LIES_OVER + if another && !unseen { BESIDE } else { 0.0 }) * ui * view.by) as f32;
        // (from left to right: Breezy Plains has 11,000 pins, and this is asked of most of them at every look)
        let under = |i: usize| never(i) && {
            let p = &sorts[i];
            has[has.partition_point(|m| m.0 <= p.x - far)..].iter().take_while(|m| m.0 < p.x + far).any(|m| (m.0 - p.x).hypot(m.1 - p.y) < far)
        };
        let mut free: HashSet<usize> = HashSet::with_capacity(had.len() + 64);
        free.extend(self.shown.iter().filter(|(_, shown)| !**shown).map(|(i, _)| *i)
            .chain(sorts.iter().enumerate().filter(|(i, p)| (if unseen { ours(*i, p) || held.contains(i) } else { same && had.contains(i) && never(*i) && whole(view.to_screen((f64::from(p.x), f64::from(p.y)))) }) && !self.shown.contains_key(i)).map(|(i, _)| i))
            .filter(|i| !under(*i)));
        // the same list as before stays the very same: the drawing tells by that that nothing is to be drawn anew
        let free = if free == **had { had.clone() } else { Arc::new(free) };
        (self, free)
    }
}

/// What the full map shows, for the drawing: the world, the view, and when the picture it was read from was taken.
#[derive(Clone)]
pub struct Shown {
    pub world: Arc<World>,
    pub view: View,
    pub size: (usize, usize),
    /// When the picture the view was read from was taken: a new one each time the view is told anew.
    pub taken: Instant,
    /// When the watch last stood by the view: the same moment, or later while it keeps a view it could not tell
    /// anew (the pins stay on by it; it is no news of where the map is).
    pub alive: Instant,
    /// The pins (of `world`) the game's own map shows nothing at: only those are drawn over it.
    pub free: Arc<HashSet<usize>>,
    /// The worlds the game shows on the same map (`Region::beside`): each, where its art lies on `world`'s, and its
    /// pins free to draw.
    pub also: Vec<(Arc<World>, (f64, f64), Arc<HashSet<usize>>)>,
    /// Where the game's map shows marks of its own (`stops_by_step`), on `world`'s art: at each of the steps it may be at by now.
    pub stops: Stops,
    /// Which of the game's steps of zoom the look was at (`Region::step`).
    pub step: Option<u8>,
    /// Where the game has a menu of its own over the map (`menus`): no pin there.
    pub menus: Arc<(usize, Vec<bool>)>,
    /// The arts on the game's map, for glances: `world`'s, and those of the worlds beside it with where each lies.
    pub arts: Arc<Vec<(Arc<Keys>, (f64, f64))>>,
    /// The picture has nothing to tell the view by (open water, the dark beyond the map, a panel of the game's over
    /// it): no pins are drawn. Where the map has gone since is still kept, by the mouse (tracker.rs), and looks
    /// follow on from there: so the pins are back at once when land comes into the picture again. (Before, the view
    /// was forgotten there, and looked for anew all over the art when the land came back: most of a second, after a
    /// wait of up to five. The map dragged against its ends by a program, 22 Dec 2026.)
    pub blind: bool,
}

/// Where the game's map shows marks of its own, at its steps of zoom 1 to 4 (`Region::step`).
pub type Stops = [Arc<Vec<(f64, f64)>>; 4];

/// Where the game's map shows marks of its own: its map stands for a moment as the controller's stick takes one of them past
/// the picture's middle (tracker.rs). Of each world in the picture, on the first one's art: the world, where that lies on its
/// own, and what the pictures told of its pins. Those a picture showed, and those that have come into it and are not told for
/// sure yet, unless the pictures tell that none of the kind is shown at this zoom. And its teleports, camps and trees, which it
/// shows at every zoom, before they come in too, unless told to have none. None of a sort that the game's files say it has no
/// marks of at this zoom, whatever a picture says: all the way out the look takes one place in three of bare ground for an icon.
/// (28 Dec 2026, the owner's map pushed from Whisperwake Isles to Breezy Plains all the way out: the pins over 100 px off
/// for 0.71 s of 9; by the marks it has there alone, 78 instead of 2,000, for 0.20 s. In 370 looks at 77 places the files have no
/// mark for one step closer, 4 in 100 told an icon, as at bare ground.)
///
/// For each step, as the controller's stick may have zoomed the map since: a look is a tenth of a second behind, and with the marks
/// of the closest zoom there is hardly a place all the way out without one. At a closer step than the look's: those the look told of,
/// and of the ones it has there alone, which no look has told of yet, those of a kind it nearly always has (`Icons::usual`; in a world
/// where that is not known, as in another). The first look after a zoom in tells a quarter of a second later, and by then the map may
/// have stood at one: played back, the pins were over 100 px off for 0.08 s after such a zoom instead of 0.21.
fn stops_by_step<'a>(worlds: impl Iterator<Item = (&'a World, (f64, f64), &'a Icons)>) -> Stops {
    let mut stops: [Vec<(f64, f64)>; 4] = Default::default();
    let worlds: Vec<_> = worlds.filter(|(w, _, icons)| icons.world == w.region.id).collect();
    for &(w, lies, icons) in &worlds {
        let (sorts, looked) = (w.sorts(), icons.step.unwrap_or(1));
        let sure = icons.shown.iter().filter(|(i, _)| !icons.unsure.contains_key(i));
        let mut of_kind: HashMap<usize, (usize, usize)> = HashMap::new();
        for (p, shown) in sure.clone().filter(|(i, _)| !icons.before.contains(i)).filter_map(|(i, shown)| Some((w.pins.get(*i)?, *shown))) {
            let k = of_kind.entry(p.kind).or_default();
            if shown { k.1 += 1 } else { k.0 += 1 }
        }
        let may = |i: &usize| w.pins.get(*i).and_then(|p| of_kind.get(&p.kind)).is_none_or(|k| k.0 < 3 || k.1 > 0);
        let none = |i: &usize| icons.shown.get(i) == Some(&false) && !icons.unsure.contains_key(i);
        let shown = sure.filter(|(_, shown)| **shown).map(|(i, _)| *i);
        let doubted = icons.unsure.iter().filter(|(_, d)| d.came).map(|(i, _)| *i).filter(may);
        let always = sorts.iter().enumerate().filter(|(i, p)| p.always && !none(i)).map(|(i, _)| i).filter(may);
        for i in shown.chain(doubted).filter(|i| sorts.get(*i).is_some_and(|s| !s.always)).chain(always) {
            let (Some(p), Some(sort)) = (w.pins.get(i), sorts.get(i).filter(|s| s.mark)) else { continue };
            for (_, stops) in (1..).zip(&mut stops).filter(|(step, _)| looked.max(*step) < sort.gone) {
                stops.push((f64::from(p.x) - lies.0, f64::from(p.y) - lies.1));
            }
        }
        if looked > 1 {
            let usual: Vec<bool> = w.kinds.iter().map(|kind| {
                let told = || worlds.iter().flat_map(|(_, _, icons)| &icons.usual).filter(|u| u.1 == kind.id);
                told().find(|u| u.0 == w.region.id).or_else(|| told().next()).is_some_and(|u| u.2)
            }).collect();
            let soon = |(i, s): &(usize, &crate::world::Sort)| s.mark && !s.always && s.gone <= looked && usual.get(s.kind) == Some(&true) && !none(i) && !icons.none.contains(i);
            for (_, s) in sorts.iter().enumerate().filter(soon) {
                for (_, stops) in (1..).zip(&mut stops).filter(|(step, _)| *step < s.gone) {
                    stops.push((f64::from(s.x) - lies.0, f64::from(s.y) - lies.1));
                }
            }
        }
    }
    stops.map(Arc::new)
}

/// Those at the zoom the look had them at.
#[cfg(test)]
fn stops<'a>(worlds: impl Iterator<Item = (&'a World, (f64, f64), &'a Icons)>) -> Arc<Vec<(f64, f64)>> {
    stops_by_step(worlds)[0].clone()
}

/// What a glance is asked of: the game's window and its picture's size, the view the pins have now, the arts, and
/// whether the zoom may be changing.
#[derive(Clone)]
pub struct Ask {
    pub game: usize,
    pub size: (i32, i32),
    /// Where the pins have the map, and had it of late.
    pub near: View,
    pub was: Near,
    pub arts: Arc<Vec<(Arc<Keys>, (f64, f64))>>,
    pub zooming: bool,
    /// As fast as they come, not one every 40 ms: for the quarter of a second after a stroke let go on the move, and while the
    /// controller's stick is pushed (the game's map stands and goes on again by it once a second).
    pub fast: bool,
}

/// Where the pins had the map of late (tracker.rs), each with when: the oldest first, `WAS` long.
pub type Near = VecDeque<(View, Instant)>;
pub const WAS: Duration = Duration::from_millis(400);

/// Where the pins had the map when a picture was taken, to look for it from there: a look's picture is 100 to 250 ms old
/// when it is looked at and a glance's 20 to 60, in which a map flung at 10,000 px a second goes 1,000 px and more, or
/// 400 of the 1,024 a glance sees. A map flung to and fro at up to 30,000 px a second by a program, twice each: 311 and
/// 328 glances and 150 and 187 looks had a view so, 172 and 174, 75 and 82 when looked for from where the pins had it
/// by then; at 10,000 it was all one (23 Dec 2026). (At another zoom since: where they have it now.)
pub fn near_at(was: &Near, taken: Instant) -> Option<View> {
    let now = was.back()?.0;
    let then = was.iter().rev().find(|w| w.1 <= taken).or(was.front())?.0;
    Some(if (then.by / now.by - 1.0).abs() < 1e-6 { then } else { now })
}

/// The share of the picture's height a glance reads, across and down, about its middle.
const GLANCED: f64 = 0.474;
/// From how wide on that part comes averaged down by the graphics card (px): by two, by four. What is left is more than twice
/// what a glance looks at (`GLANCE_W`).
const GLANCED_SMALLER: (i32, i32) = (768, 1536);
/// Glances as fast as they come: the app hands a reader a picture every 16 ms at most, so the next is asked for so long after
/// the last came, and then this often until it is there. (Asked for every 12 ms whether it was there or not, one was had 28 ms
/// after its picture in the middle and up to 42, in which the map goes 80 px.)
const GLANCES_APART: Duration = Duration::from_millis(14);
const GLANCES_ASKED: Duration = Duration::from_millis(2);

/// Where the part a glance was given lies in the game's picture, and how much of it that is (px): the app gives whole pixels
/// about the part asked for, and maybe made smaller, what is left over at its right and its foot not in it.
fn glanced_part(given: (i32, i32, i32, i32), came: (usize, usize)) -> ((f64, f64), (usize, usize)) {
    let by = (f64::from(given.2) / came.0.max(1) as f64).round().max(1.0) as usize;
    ((f64::from(given.0), f64::from(given.1)), (came.0 * by, came.1 * by))
}

/// Glances on a thread of their own, while they are asked for: at the last ask, twenty-five a second at most, each read
/// through a reader of its own (part.rs: the app copies that part of the picture only while it is read).
pub struct Glancer {
    ask: Arc<Mutex<Option<Ask>>>,
    got: Arc<Mutex<Vec<(View, Instant)>>>,
    stop: Arc<AtomicBool>,
    run: Option<JoinHandle<()>>,
}

impl Glancer {
    pub fn start() -> Glancer {
        let (ask, got, stop) = (Arc::new(Mutex::new(None::<Ask>)), Arc::new(Mutex::new(vec![])), Arc::new(AtomicBool::new(false)));
        let (a, g, s) = (ask.clone(), got.clone(), stop.clone());
        let run = std::thread::spawn(move || {
            crate::follow::below_normal();
            let mut reader = Part::new(7);
            let (mut last, mut came) = (0.0f64, None::<Instant>);
            while !s.load(Ordering::Relaxed) {
                let began = Instant::now();
                let Some(ask) = a.lock().unwrap().clone() else {
                    std::thread::sleep(Duration::from_millis(15));
                    continue;
                };
                let (w, h) = (ask.size.0.max(1), ask.size.1.max(1));
                let side = ((f64::from(h) * GLANCED / 4.0).round() as i32 * 4).clamp(16, w);
                // (Always the picture's middle. Another part where the middle is over open water was tried, 22 Dec
                // 2026: the app copies for a reader the box around all it asked for in the last two seconds and
                // gives that box, not the part asked for, so a part that changed place came back as a larger
                // picture from another corner, and the glances had the map a fifth and a half of the part away. A
                // reader for each place would do it.)
                let sub = ((w - side) / 2, (h - side) / 2, side, side);
                let smaller = if side >= GLANCED_SMALLER.1 { 4 } else if side >= GLANCED_SMALLER.0 { 2 } else { 1 };
                if let Some(m) = reader.small(ask.game, (w, h), sub, smaller).filter(|_| reader.stamp() != last) {
                    (last, came) = (reader.stamp(), Some(began));
                    let taken = Instant::now() - reader.age();
                    let (origin, span) = glanced_part(crate::part::given((w, h), sub), (m.w, m.h));
                    let arts: Vec<(&Keys, (f64, f64))> = ask.arts.iter().map(|(k, lies)| (&**k, *lies)).collect();
                    match crate::cost::spent("full map glances", || glance(&m, origin, span, &arts, near_at(&ask.was, taken).filter(|_| !ask.zooming).unwrap_or(ask.near), ask.zooming)) {
                        Some(seen) => g.lock().unwrap().push((seen.view, taken)),
                        None => crate::cost::count("full map glances: no view"),
                    }
                }
                // (one every 40 ms at most: each is 7 ms of this thread, glance_live, 22 Dec 2026; as they come for the
                // moment after a stroke let go on the move, when where the map stopped is not known to a frame, and by the stick)
                let wait = if ask.fast {
                    // (no new picture for a while: the map stands, and the game with it)
                    let asked = if came.is_none_or(|c| c.elapsed() > Duration::from_millis(100)) { Duration::from_millis(12) } else { GLANCES_ASKED };
                    came.map_or(Duration::ZERO, |c| (GLANCES_APART * crate::perf::glances()).saturating_sub(c.elapsed())).max(asked)
                } else {
                    (Duration::from_millis(40) * crate::perf::glances()).saturating_sub(began.elapsed()).max(Duration::from_millis(3))
                };
                std::thread::sleep(wait);
            }
        });
        Glancer { ask, got, stop, run: Some(run) }
    }

    /// What to glance at from now on; None: nothing, until asked again.
    pub fn ask(&self, ask: Option<Ask>) {
        *self.ask.lock().unwrap() = ask;
    }

    /// The views glanced since this was last asked, each with when its picture was taken.
    pub fn take(&self) -> Vec<(View, Instant)> {
        std::mem::take(&mut *self.got.lock().unwrap())
    }
}

impl Drop for Glancer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(run) = self.run.take() {
            let _ = run.join();
        }
    }
}

/// What a look told of the game's own icons: this world's, and those of the worlds beside it.
/// The menus over it follow, and the pins ticked there, by world.
type Told = (Icons, Arc<HashSet<usize>>, Vec<(Icons, Arc<HashSet<usize>>)>, Arc<(usize, Vec<bool>)>, (usize, Vec<bool>), Vec<(Arc<World>, Vec<usize>)>);

/// A world with the key points of its art, and where its art lies on another's.
type Other = (Arc<World>, Arc<Keys>, (f64, f64));

/// The full map whichever world's it shows: the player can look at any world's from any other (Breezy Plains' while
/// in Astra; no pin was drawn there, as only the player's own world was looked for, 23 Dec 2026).
#[derive(Default)]
pub struct Maps {
    ticks: Ticked,
    /// The watch of the map with the world the player is in.
    home: Watch,
    /// The world of another map while the game shows that, and its watch.
    away: Option<(Arc<World>, Watch)>,
    /// The worlds on other maps than the player's, for which world, once a map was seen that isn't its own.
    others: Option<(&'static str, Vec<Other>)>,
    loading: Option<(&'static str, JoinHandle<Vec<(World, Keys)>>)>,
    /// The player's world as it was given last: another copy of it (the site or the game brought something) is begun
    /// with anew, its pins being others.
    of: Option<std::sync::Weak<World>>,
    /// The other worlds brought up to the site and the game after they were loaded as kept: for which world, whether
    /// any changed.
    renewing: Option<(&'static str, JoinHandle<bool>)>,
    renewed: bool,
    /// When the map last went from under the pins, as last looked at here (`Watch::went`).
    went: Option<Instant>,
    /// Since when the game's map may be open, told to the drawing (follow.rs `Shared`).
    opens: Arc<Mutex<Option<Instant>>>,
    /// The views kept from the last time (`views.json`), as they stand in the file; None until read.
    views: Option<String>,
}

/// The map gone from under our pins (a loading screen, a menu, the world again): they go in that very frame, not when a
/// look for the view has failed. Told by the map's own title (sight.rs), a small part of the picture, by the pins'
/// drawing itself: the follower comes round only every 75 to 110 ms while the map is open (23 Dec 2026).
#[derive(Default)]
pub struct Gone {
    title: crate::sight::Title,
    reader: Option<Part>,
    last: f64,
    /// The title was seen since the pins are shown; or since when it is not, though they are.
    there: bool,
    missing: Option<Instant>,
}

impl Gone {
    /// `shown`: when the picture was taken that the pins' view was read from. True, once: the map went.
    pub fn look(&mut self, full: &Mutex<Option<Shown>>, went: &Mutex<Option<Instant>>, game: usize, size: (i32, i32), shown: Instant) -> bool {
        let reader = self.reader.get_or_insert_with(|| Part::new(8));
        let Some(m) = reader.read(game, size, crate::sight::Title::part(size)).filter(|_| reader.stamp() != self.last) else { return false };
        self.last = reader.stamp();
        let taken = Instant::now() - reader.age();
        // (a picture from before the view's says nothing of it)
        if taken < shown {
            return false;
        }
        match self.title.there(&m) {
            Some(true) => (self.there, self.missing) = (true, None),
            None => {}
            // still coming in with the map; or for long: it looks another way now, and is learned anew
            Some(false) if !self.there => {
                if self.missing.get_or_insert(taken).elapsed() > Duration::from_secs(2) {
                    self.title.forget();
                    self.missing = None;
                }
            }
            Some(false) => {
                self.there = false;
                *went.lock().unwrap() = Some(taken);
                if let Some(f) = full.lock().unwrap().as_mut() {
                    (f.blind, f.alive) = (true, Instant::now());
                }
                Trace::write("full map: the game's map went; no pins".into());
                return true;
            }
        }
        false
    }

    /// The pins are not shown.
    pub fn rest(&mut self) {
        (self.there, self.missing) = (false, None);
    }
}

const VIEWS: &str = "views.json";

/// Each world's view as its map was last seen, and as it comes in when the map is turned to it: by world, art pixels a
/// picture pixel, and the art's place at the picture's corner.
type Views = std::collections::HashMap<&'static str, View>;

fn views_text(last: &Views, comes: &Views) -> String {
    let of = |v: &Views| v.iter().map(|(id, v)| (id.to_string(), [v.by, v.at.0, v.at.1])).collect::<std::collections::BTreeMap<String, [f64; 3]>>();
    serde_json::to_string(&[of(last), of(comes)]).unwrap_or_default()
}

fn views_of(text: &str) -> (Views, Views) {
    let [last, comes] = serde_json::from_str::<[std::collections::BTreeMap<String, [f64; 3]>; 2]>(text).unwrap_or_default();
    let of = |v: std::collections::BTreeMap<String, [f64; 3]>| v.into_iter().filter(|(_, v)| v[0] > 0.01 && v.iter().all(|n| n.is_finite() && n.abs() < 1e6))
        .filter_map(|(id, v)| Some((crate::world::REGIONS.iter().find(|r| r.id == id)?.id, View { by: v[0], at: (v[1], v[2]) }))).collect();
    (of(last), of(comes))
}

impl Maps {
    pub fn new(went: Arc<Mutex<Option<Instant>>>, opens: Arc<Mutex<Option<Instant>>>, kept_out: Arc<AtomicBool>) -> Maps {
        Maps { home: Watch { went, kept_out, ..Default::default() }, opens, ..Default::default() }
    }

    /// The pins the full map was newly seen to tick, each once a run (one unmarked by hand after stays so).
    pub fn ticked(&mut self) -> Vec<(Arc<World>, Vec<usize>)> {
        let mut seen = std::mem::take(&mut self.home.ticks);
        seen.extend(self.away.iter_mut().flat_map(|a| std::mem::take(&mut a.1.ticks)));
        seen.into_iter().map(|(w, pins)| { let new = self.ticks.saw(&w, &pins); (w, new) }).filter(|t| !t.1.is_empty()).collect()
    }

    /// The game's map may be just coming in: each new picture of it is looked at as it is there.
    pub fn opening(&self) -> bool {
        self.home.opened.is_some_and(|t| t.elapsed() < OPENING)
    }

    /// Another world's map is open than the player's.
    pub fn away(&self) -> bool {
        self.away.is_some()
    }

    /// As `Watch::step`, `world` being the one the player is in.
    #[allow(clippy::too_many_arguments)]
    pub fn step(&mut self, full: &Arc<Mutex<Option<Shown>>>, over: &Mutex<Vec<(Instant, Arc<Vec<(f32, f32)>>, f32)>>, hints: (&Mutex<Near>, &AtomicBool), dragging: bool, data: &Path, world: &Arc<World>, game: &GameWindow, on: bool, open: bool, written: Option<Option<(f64, f64)>>, at: Option<(f64, f64)>) {
        // (a place that isn't on this world's art: its map's words were read all the same)
        let (map_said, written) = (written.is_some(), written.flatten());
        let id = world.region.id;
        if self.of.as_ref().is_none_or(|w| !std::ptr::eq(w.as_ptr(), Arc::as_ptr(world))) {
            // (another copy of the same world: only what was told of its pins goes)
            self.home.stop();
            self.of = Some(Arc::downgrade(world));
        }
        self.home.player = at;
        if self.home.written != written {
            (self.home.written, self.home.anew) = (written, written.is_some());
            // (an icon was clicked: the map stands elsewhere now, and that place is looked at without waiting)
            if written.is_some() && full.lock().unwrap().as_ref().is_some_and(|f| f.blind) {
                self.home.next = None;
            }
        }
        if self.others.as_ref().is_some_and(|o| o.0 != id) {
            (self.others, self.away) = (None, None);
            self.home.others.clear();
        }
        if self.views.is_none() {
            let text = std::fs::read_to_string(data.join(VIEWS)).unwrap_or_default();
            let (last, comes) = views_of(&text);
            self.home.last.lock().unwrap().extend(last);
            self.home.comes.lock().unwrap().extend(comes);
            self.views = Some(text);
        }
        if !(on && open) {
            // (closed: where it was, for the first time it is opened after the next start)
            if self.away.is_some() || self.home.had.is_some() {
                let text = views_text(&self.home.last.lock().unwrap(), &self.home.comes.lock().unwrap());
                if self.views.as_ref() != Some(&text) {
                    let _ = std::fs::write(data.join(VIEWS), &text);
                    self.views = Some(text);
                }
            }
            self.away = None;
        }
        {
            let mut opens = self.opens.lock().unwrap();
            *opens = (on && open).then(|| opens.unwrap_or_else(Instant::now));
        }
        let went = *self.home.went.lock().unwrap();
        if went != self.went {
            self.went = went;
            let watch = self.away.as_mut().map_or(&mut self.home, |a| &mut a.1);
            (watch.steady, watch.stood, watch.next) = (None, None, None);
        }
        if let Some((there, watch)) = &mut self.away {
            let there = there.clone();
            watch.step(full, over, hints, dragging, data, &there, game, on, open, map_said);
            if let Some((_, view)) = watch.turned.take() {
                Trace::write(format!("full map: back on the map with {}", world.region.name));
                self.away = None;
                self.home.start(view);
                // (nor is the new one followed on from where the pins had the old)
                (*full.lock().unwrap(), *hints.0.lock().unwrap()) = (None, Near::new());
            }
            return;
        }
        self.home.step(full, over, hints, dragging, data, world, game, on, open, map_said);
        // The worlds on other maps: as soon as this one's own is ready, before any map is opened (loaded when it was
        // opened, the first map had no pins for a second, and the first switch to another for more, 23 Dec 2026). One
        // the player hasn't been to is fetched only when it isn't this world's map.
        let here = || crate::world::REGIONS.iter().all(|r| r.id == id || world.region.beside(r).is_some() || data.join("maps").join(r.id).join("version.txt").is_file());
        if self.others.is_none() && self.loading.as_ref().is_none_or(|l| l.0 != id) && on && (self.home.lost() || self.home.keys.is_some() && here()) {
            let (data, from) = (data.to_path_buf(), world.region);
            let size = (game.client.2.max(0) as usize, game.client.3.max(0) as usize);
            self.loading = Some((id, std::thread::spawn(move || {
                crate::follow::below_normal();
                crate::world::REGIONS.iter().filter(|r| r.id != from.id && from.beside(r).is_none()).filter_map(|r| other(&data, r, size)).collect()
            })));
        }
        if let Some((of, h)) = self.loading.take_if(|l| l.1.is_finished()) {
            let loaded: Vec<Other> = h.join().unwrap_or_default().into_iter().map(|(w, k)| (Arc::new(w), Arc::new(k), (0.0, 0.0))).collect();
            if of == id {
                Trace::write(format!("full map: looked for on those with {} too", loaded.iter().map(|l| l.0.region.name).collect::<Vec<_>>().join(", ")));
                self.home.others = loaded.clone();
                (self.home.next, self.home.misses, self.home.missed) = (None, 0, None);
                self.others = Some((of, loaded));
            }
        }
        // what is kept of them was enough to begin with: now what the site and the game have since, once a start; taken up
        // while no map is open
        // (and the worlds the player has not been to, whole: their first visit then has their maps already, instead of
        // waiting for them to come from the site)
        if on && !self.renewed && self.renewing.is_none() && self.home.keys.is_some() && (self.others.is_some() || !here()) && self.home.beside.is_some() && self.home.looking.is_none() {
            let (data, from) = (data.to_path_buf(), world.region);
            self.renewing = Some((id, std::thread::spawn(move || {
                crate::follow::below_normal();
                let new = |r: &&crate::world::Region| -> bool {
                    let first = !data.join("maps").join(r.id).join("version.txt").is_file();
                    let t = Instant::now();
                    let new = crate::world::REGIONS.iter().find(|x| x.id == r.id).is_some_and(|r| crate::world::renewed(&data, r));
                    if first {
                        Trace::write(format!("the map of {} fetched ahead of a first visit: {} ({} ms)", r.name, if new { "kept" } else { "not had" }, t.elapsed().as_millis()));
                    }
                    new
                };
                let any = crate::world::REGIONS.iter().filter(|r| r.id != from.id).filter(new).count() > 0;
                if any {
                    crate::world::warm(&data);
                }
                any
            })));
        }
        if !open && self.home.looking.is_none()
            && let Some((_, h)) = self.renewing.take_if(|r| r.1.is_finished())
        {
            self.renewed = true;
            if h.join().unwrap_or(false) {
                Trace::write("full map: the other worlds' maps are loaded again, with what is new in them".into());
                (self.others, self.home.beside) = (None, None);
                self.home.others.clear();
            }
        }
        // every map was built anew from the settings (build.rs)
        if !open && self.home.looking.is_none() && self.loading.is_none() && crate::build::BUILT.swap(false, Ordering::Relaxed) {
            (self.others, self.home.beside, self.home.keys) = (None, None, None);
            self.home.others.clear();
        }
        let Some((i, view)) = self.home.turned.take() else { return };
        let (Some((_, others)), Some(keys)) = (&self.others, &self.home.keys) else { return };
        let (there, art, _) = others[i].clone();
        Trace::write(format!("full map: the one with {}, looked at from {}", there.region.name, world.region.name));
        let mut watch = Watch { keys: Some((there.region.id, art)), last: self.home.last.clone(), comes: self.home.comes.clone(), kept: self.home.kept.clone(), went: self.home.went.clone(), ..Default::default() };
        // the worlds beside that one are here already; and the way back: the player's world, and those beside it
        watch.beside = Some((there.region.id, others.iter().filter_map(|o| Some((o.0.clone(), o.1.clone(), there.region.beside(o.0.region)?))).collect()));
        watch.others = vec![(world.clone(), keys.1.clone(), (0.0, 0.0))];
        watch.others.extend(self.home.beside.iter().filter(|b| b.0 == id).flat_map(|b| b.1.iter().cloned()));
        watch.start(view);
        self.home.stop();
        (*full.lock().unwrap(), *hints.0.lock().unwrap()) = (None, Near::new());
        self.away = Some((there, watch));
    }
}

/// All that is made from a world's art for the full map, kept beside it.
pub fn ready(home: &Path, art: &Mat) {
    let _ = Keys::load_or_make(home, Some(art));
    let _ = Points::load_or_make(home, (art.w, art.h));
}

/// A world the player isn't in, for its pins and its map's key points.
fn other(data: &Path, r: &'static crate::world::Region, size: (usize, usize)) -> Option<(World, Keys)> {
    let home = data.join("maps").join(r.id);
    // as it was kept, at once (a tenth of a second for all of them); what is new since comes after (`Maps::renewing`)
    if let Some(w) = crate::world::kept_pins(data, r)
        && let Some(k) = Keys::load_or_make(&home, None)
    {
        return Some((w, k.ready_for(size)));
    }
    let mut w = crate::world::load_first(data, r, &|_| {}).ok()?;
    let k = Keys::load_or_make(&home, Some(&w.art))?.ready_for(size);
    // (its art is only for its key points and the small arts kept with them: 110 MB for Breezy Plains', held for as
    // long as the map had been opened once)
    w.art = Arc::new(Mat { w: 0, h: 0, c: 3, data: vec![] });
    // nor what finds the player on it, nor its caves' maps: nobody is there (75 MB a world, 23 Dec 2026)
    w.small = crate::place::Small::new(&Mat { w: 16, h: 16, c: 3, data: vec![0; 768] });
    (w.half, w.floors) = (None, vec![]);
    Some((w, k))
}

/// The full map's side of the follower: the key points of the world's art, and looks at the game's picture on a thread
/// of their own, one at a time.
#[derive(Default)]
pub struct Watch {
    /// What each look saw ticked, to be taken by `Maps::ticked`.
    ticks: Vec<(Arc<World>, Vec<usize>)>,
    keys: Option<(&'static str, Arc<Keys>)>,
    making: Option<(&'static str, JoinHandle<Option<Keys>>)>,
    looking: Option<JoinHandle<(Result<Seen, Miss>, Option<Told>, usize)>>,
    /// The worlds the game shows on one map with this one (Breezy Plains and Whisperwake Isles are one map: dragged
    /// from the one into the other, there was no art to line up with and no pin to draw), loaded when the full map is
    /// first opened: for which world, and each with its key points and where its art lies on this world's.
    beside: Option<(&'static str, Vec<(Arc<World>, Arc<Keys>, (f64, f64))>)>,
    loading: Option<(&'static str, JoinHandle<Vec<(World, Keys, (f64, f64))>>)>,
    /// Which of them the map was last lined up by: 0 this world, then those beside it.
    by_world: usize,
    icons_beside: Vec<Icons>,
    free_beside: Vec<Arc<HashSet<usize>>>,
    menus: Arc<(usize, Vec<bool>)>,
    /// As the last look told them (`calm`).
    menus_told: (usize, Vec<bool>),
    /// The world and view of the last look, for following on from it.
    had: Option<View>,
    next: Option<Instant>,
    misses: usize,
    said: Option<Instant>,
    /// The watch's own reader of the game's picture (part.rs).
    reader: Option<Part>,
    /// The picture the view was had from, for telling a later one that shows the same view; and the look on its way:
    /// its world, its picture and the squares of it that had changed.
    steady: Option<Steady>,
    sent: Option<(&'static str, Mat, Vec<bool>)>,
    /// When the last picture read showed the view standing.
    stood: Option<Instant>,
    /// When a picture that had not changed was last looked at all the same (the pins had the map elsewhere).
    asked: Option<Instant>,
    /// Where the pins had the map at the last look while nothing told the view (`Shown::blind`), when, and whether
    /// they had it elsewhere than at the look before (it was moving): the next such look once they have it
    /// elsewhere again, and one more a quarter of a second after it has come to stand (the last picture of a
    /// stroke is of the map still moving, and the one it stopped at was never looked at: a map stopped with land in
    /// its picture kept no pins until five seconds later).
    looked: Option<(View, Instant, bool)>,
    /// The picture the last look found no view in: one much unlike it is looked at without waiting.
    missed: Option<Mat>,
    /// When the game's picture was last read.
    read: Option<Instant>,
    /// Which pins the game's own map shows itself, and so those free to draw.
    icons: Icons,
    free: Arc<HashSet<usize>>,
    /// The zoom of the view had is known to be right: the picture's parts said so (`Seen::parted`), or were asked
    /// three times at this zoom and could not say.
    settled: (bool, u8),
    /// Worlds on other maps of the game's, looked for when this one's isn't in the picture; and which was found there,
    /// with the view of the art it lies on.
    others: Vec<Other>,
    found: Arc<Mutex<Option<(usize, View)>>>,
    turned: Option<(usize, View)>,
    /// The game's map is open for sure: seen, or its words read, since the minimap went. (With another world's map
    /// shown the game does not write the player's place on it.)
    sure: bool,
    /// The look on its way only follows on from where the pins have the map.
    hurried: bool,
    /// When the map was last dragged with the mouse.
    dragged: Option<Instant>,
    /// Where the player is on this world's art: the game opens its map there.
    player: Option<(f64, f64)>,
    /// Our pins are in no copy of the screen, as the drawing has it (draw.rs).
    kept_out: Arc<AtomicBool>,
    /// The place the game writes on its map, on this world's art: the player's, then the icon's clicked last.
    written: Option<(f64, f64)>,
    /// That place is another since the last look that found nothing: the next one follows at once.
    anew: bool,
    /// The view each world's map was last seen in, by its id: tried first when it is looked for.
    last: Arc<Mutex<std::collections::HashMap<&'static str, View>>>,
    /// The view each world's map comes in at when the game's map is turned to it, by its id (the game has its own for
    /// each, wherever it was left): tried as it comes in; and whether this one was just turned to.
    comes: Arc<Mutex<std::collections::HashMap<&'static str, View>>>,
    turned_to: bool,
    /// When the picture was last another altogether: the map opened, or turned to another world's. For `COMING` after it
    /// the looks that find nothing follow each other closely, the map still being on its way.
    another: Option<Instant>,
    /// When a look last went on to what is only worth it of a picture that stays (`thorough`).
    deeply: Option<Instant>,
    /// The search by key points, on a thread of its own.
    deep: Arc<Deep>,
    /// When the last look began.
    begun: Option<Instant>,
    /// The view the game's own icons were last told at, when, and by how many looks there (`ICONS`).
    icons_told: Arc<Mutex<Option<(View, Instant, u32)>>>,
    /// The last view told clearly, how clearly (`Seen::clear`), and when.
    clearest: Option<(View, f64, Instant)>,
    /// When a look last was one all over the art, or might have been.
    all_over: Option<Instant>,
    /// Since when the map may be open: the minimap went.
    opened: Option<Instant>,
    /// Which pins were free to draw when each world's map was last seen, and at which zoom (`Kept`).
    kept: Arc<Mutex<Kept>>,
    /// The map went at this moment: no view of an older picture is shown.
    went: Arc<Mutex<Option<Instant>>>,
}

/// The pins of a world free to draw over its map when it was last seen, by the zoom it had: what is drawn while the map
/// comes in, when the game's own icons can't be told yet.
type Kept = Vec<(std::sync::Weak<World>, f64, Arc<HashSet<usize>>)>;

/// As `Kept` has them for this zoom; else those of the kinds the game has no marks for.
fn free_before(kept: &Mutex<Kept>, world: &Arc<World>, by: f64) -> Arc<HashSet<usize>> {
    let had = kept.lock().unwrap().iter().find(|k| std::ptr::eq(k.0.as_ptr(), Arc::as_ptr(world)) && (k.1 / by - 1.0).abs() < 0.002).map(|k| k.2.clone());
    had.unwrap_or_else(|| Arc::new(world.pins.iter().enumerate().filter(|(_, p)| !p.marked()).map(|(i, _)| i).collect()))
}

/// While the map comes in, this long after the minimap went, it is only looked for where it opens (`foretold`): looks
/// all over the art found nothing in a picture that dark, and the next picture waited for them, a third of a second.
const OPENING: Duration = Duration::from_millis(600);
/// And this long a view as faint as that is followed on from.
const FADING: Duration = Duration::from_millis(1500);
/// Of a map that stands, the game's own icons are told by this many looks, then again this often: it is nearly half of
/// a look (32 of 70 ms of a processor core), and on a map with much moving over it there are ten looks a second.
const ICONS: (u32, Duration) = (4, Duration::from_millis(300));
/// The game's own icons are told from a picture that lines up with the art this clearly, while it comes in.
const BRIGHT: f64 = 0.6;

/// The dearest search (`by_points`: 0.6 to 0.9 s) goes on beside the looks, one at a time, of a picture that stayed;
/// what it finds is a view to be tried by the next look. It was part of a look: begun on a picture still fading from
/// one map to the next, it had the map that came looked at a second and more later (2.4 s to Astra's, 23 Dec 2026).
#[derive(Default)]
struct Deep {
    busy: AtomicBool,
    got: Mutex<Option<(&'static str, View)>>,
    failed: Mutex<Option<Failed>>,
}

/// The last picture the key points told nothing of: this world's, how many arts were asked, when, and how many in a row.
struct Failed {
    pic: Mat,
    world: &'static str,
    arts: usize,
    when: Instant,
    times: u32,
}

impl Failed {
    /// Whether they are worth asking of `pic`. Not of the same picture again, which tells the same. And of a screen not
    /// known to be the game's map less and less often: with one of its other menus open they were asked every 2.7 s,
    /// a second of a processor core each time (22 times in a minute, 23 Dec 2026).
    fn again(&self, pic: &Mat, world: &'static str, arts: usize, sure: bool, now: Instant) -> bool {
        if self.world != world || self.arts != arts {
            return true;
        }
        let squares = changed(&self.pic, pic);
        let same = squares.iter().filter(|c| **c).count() * 20 < squares.len();
        !same && (sure || now.saturating_duration_since(self.when) >= Duration::from_millis(1500) * 2u32.pow(self.times.min(3)))
    }
}

/// The zooms (picture pixels an art pixel, 1080p) the game opens its map at, but for one it was left at.
const OPENS_AT: [(&str, f64); 3] = [("country-of-time", 1.6), ("whisperwake-isles", 1.6), ("astra", 2.1)];

/// After a drag the pins stay where the mouse left the map for this long without a look that says so. One look that
/// found nothing took them off as the hand let go, and they were back 1 to 1.5 s later at the very same place (two of
/// three such times with the map dragged by the game's shores, 23 Dec 2026).
const LET_GO: Duration = Duration::from_secs(1);

/// Whether a look only follows on from where the pins have the map: while it goes with the hand (`held`), and before its
/// time while nothing tells the view (`early`), unless with no hand on it the picture is another altogether. A box of
/// the game's over its map had taken the view, and when it had gone, or the map had been turned to another world's,
/// nothing was looked for until the wait was over: 5 s and more without pins (23 Dec 2026).
fn only_follow(held: bool, dragging: bool, early: bool, another: bool) -> bool {
    held || early && (dragging || !another)
}

/// Whether the mouse's word for the map's place still holds with no look to say so: while it is dragged, and
/// `LET_GO` after.
fn by_hand(dragging: bool, dragged: Option<Instant>, now: Instant) -> bool {
    dragging || dragged.is_some_and(|t| now.saturating_duration_since(t) < LET_GO)
}

/// How long after our pins over the map were drawn anew or taken off a picture may still show them as they were: the
/// watch leaves those places out too.
pub const LINGER: Duration = Duration::from_millis(600);
/// Our pins as drawn this long before a picture was taken, and this long after, may be the ones in it.
const BEFORE: Duration = Duration::from_millis(80);
const AFTER: Duration = Duration::from_millis(25);
/// After a look that found no view the next waits this long, twice as long after each more in a row, up to `SELDOM`;
/// at once again when the picture has changed in a quarter of its squares (dragged, zoomed, another screen). A look
/// that finds nothing is the dearest (key points all over the art: half a second of a processor core at 4K), and one
/// after the other every 150 ms held most of a core for as long as the map stood where none was found (45 to 63% of
/// one in the plug-in's own count, 22 Dec 2026).
const SOON: Duration = Duration::from_millis(60);
const COMING: Duration = Duration::from_secs(2);
const SELDOM: Duration = Duration::from_secs(5);
/// A look that finds nothing on a picture little changed from the one the view was had from leaves the view and the
/// pins: on a map that stood, one look in some tens found nothing (the game's own icons move, a tip comes up under the
/// mouse), the pins were taken off at once and were back 140 to 200 ms later (the pins' trace of a map standing nine
/// minutes, 22 Dec 2026: 45 times). However many in a row: where the map shows a strip of land at the picture's edge
/// and open water else, a look found the view about every other time, and the pins went and came every second for as
/// long as the map stood there. The view kept so is not told anew (`Shown::alive`): told anew, the old place of a map
/// that had been dragged on over open water was news to the pins at every such look, and took them back to it.
/// While nothing tells the view, a look that only follows on from where the pins have the map: this long after the
/// last at least (it is some 15 ms of a processor core).
const QUICK: Duration = Duration::from_millis(150);
/// Whether a picture (the game's, small) is dark all over but for a few words: the game's map before it comes in.
fn dark(m: &Mat) -> bool {
    let (mut lit, mut all) = (0, 0);
    for y in (0..m.h).step_by(8) {
        for x in (0..m.w).step_by(8) {
            let i = (y * m.w + x) * m.c;
            (lit, all) = (lit + usize::from(m.data[i..i + m.c.min(3)].iter().any(|v| *v > 40)), all + 1);
        }
    }
    lit * 4 < all
}
/// Whether a picture changed in these squares is little changed: in fewer than a quarter of them (a menu over the map
/// covers more; a map dragged by one pixel changes most).
fn little(touched: &[bool]) -> bool {
    !touched.is_empty() && touched.iter().filter(|t| **t).count() * 4 < touched.len()
}
/// How long the next look waits after this many in a row found no view.
fn wait_after(misses: usize) -> Duration {
    (SOON * 2u32.saturating_pow(misses.saturating_sub(1).min(16) as u32)).min(SELDOM)
}

/// Squares across the picture for telling what changed in it (nine down at 16:9).
const ACROSS: usize = 16;
/// A sample of the picture has changed when it is off by more than this (of 255).
const OFF: u8 = 16;
/// Looks in a row that must have given the same view before pictures are told apart without one.
const SAME: u32 = 2;
/// A look this often all the same, while the view stands.
const STEADY: Duration = Duration::from_secs(1);
/// While the view stands the picture is read again only after this long (every other turn of the follower's loop,
/// 120 ms); every turn again from the first picture that wants a look. A read is 2.2 ms of the follower's thread and
/// telling it from the last 0.3 (read_cost, 21 Dec 2026).
const REST: Duration = Duration::from_millis(100);

/// The picture a view was had from. The map's picture is never the same twice (its icons move), so a look at every
/// one lined the art up 16 times a second for a view that stood still: half a processor core at 4K (the two builds side
/// by side, 21 Dec 2026). But what moves on a map that stands is a few icons, always in the same squares (10 of 144
/// on Astra's, in each of 191 pictures), where a drag of one game pixel at 4K changes 91 squares (look_parts). So a
/// picture is looked at only when it has changed in a square that does not change on its own, and once a second.
pub struct Steady {
    world: &'static str,
    pic: Mat,
    pub view: View,
    /// The squares that change on their own: those changed in the pictures whose look gave this same view again.
    lively: Vec<bool>,
    same: u32,
    looked: Instant,
}

/// The squares of the picture (`ACROSS` across) in which `b` is not `a`: one of its samples (every second pixel each
/// way, the green of it) off by more than `OFF`. Every square, when they are not of one size.
pub fn changed(a: &Mat, b: &Mat) -> Vec<bool> {
    let side = (a.w / ACROSS).max(1);
    let (across, down) = (a.w.div_ceil(side), a.h.div_ceil(side));
    if (a.w, a.h, a.c) != (b.w, b.h, b.c) {
        return vec![true; across * down];
    }
    let mut squares = vec![false; across * down];
    let green = usize::from(a.c > 1);
    for y in (0..a.h).step_by(2) {
        let row = y * a.w;
        for x in (0..a.w).step_by(2) {
            let i = (row + x) * a.c + green;
            if a.data[i].abs_diff(b.data[i]) > OFF {
                squares[y / side * across + x / side] = true;
            }
        }
    }
    squares
}

impl Steady {
    /// Whether the picture `m` wants a look: the squares of it that changed then, or None while the view stands.
    pub fn asks(&self, world: &'static str, m: &Mat, now: Instant) -> Option<Vec<bool>> {
        if self.world != world {
            return Some(vec![]);
        }
        let touched = changed(&self.pic, m);
        let new = touched.iter().zip(&self.lively).any(|(t, l)| *t && !*l);
        // where most of the picture changes on its own, the squares tell nothing
        let telling = self.lively.iter().filter(|l| **l).count() * 2 <= self.lively.len();
        (new || !telling || self.same < SAME || now.duration_since(self.looked) >= STEADY).then_some(touched)
    }

    /// After a look at `pic` (of `world`, changed in `touched`) gave `seen`: the same view again, and its squares
    /// change on their own; or another view, to be told from this picture on.
    pub fn after(had: Option<Steady>, world: &'static str, pic: Mat, touched: &[bool], seen: &Seen, now: Instant) -> Steady {
        match had {
            Some(mut st) if st.world == world && seen.followed && seen.view == st.view && touched.len() == st.lively.len() => {
                // (Much of it changed that never did, and the map did not move: its light did, as while it fades in. It
                // is told from this picture on. Taken for squares that change on their own, all 144 did from then on, and
                // a map that stood was looked at nine times a second for as long as it was open, more than a whole
                // processor core of work, 24 Dec 2026.)
                let new: Vec<bool> = touched.iter().zip(&st.lively).map(|(t, l)| *t && !*l).collect();
                if !little(&new) {
                    return Steady { world, lively: vec![false; new.len()], pic, view: st.view, same: 0, looked: now };
                }
                st.lively.iter_mut().zip(touched).for_each(|(l, t)| *l |= *t);
                (st.same, st.looked) = (st.same + 1, now);
                st
            }
            _ => Steady { world, lively: vec![false; changed(&pic, &pic).len()], pic, view: seen.view, same: 0, looked: now },
        }
    }
}

/// Whether the view a look followed to is the view it came from: nowhere on the picture moved by more than half a pixel
/// of the picture a look uses (two of the game's at 4K), which is within what lining up tells. It is kept as it was
/// then, so that pins on a map that stands do not tremble. (Its zoom had to be the very same before: looks at a map
/// that stood told it 0.04% one way and the other in turn, half a pixel at the corners, and as no view came twice the
/// map was looked at without a pause for as long as it stayed open, 24 Dec 2026.)
pub fn stands(had: View, now: View, size: (usize, usize)) -> bool {
    let half = 0.5 * size.0 as f64 / LOOK_W as f64 * had.by;
    let (w, h) = (size.0 as f64, size.1 as f64);
    [(0.0, 0.0), (w, 0.0), (0.0, h), (w, h)].into_iter().all(|q| {
        let (a, b) = (had.to_art(q), now.to_art(q));
        (a.0 - b.0).hypot(a.1 - b.1) <= half
    })
}

/// How many times smaller each way the watch asks for the game's picture, `w` across: as small as still gives a look
/// its `LOOK_W` (a quarter at 4K, half at 1080p and 1440p), which is all it uses of it.
pub fn shrink(w: usize) -> u8 {
    [4u8, 2].into_iter().find(|&s| w / usize::from(s) >= LOOK_W).unwrap_or(0)
}

/// A view held within the ends of the game's map, as the game holds its picture of it (`Region::map_ends`).
fn held(r: &crate::world::Region, v: View, size: (usize, usize)) -> View {
    let Some((x0, y0, x1, y1)) = r.map_ends() else { return v };
    let within = |at: f64, from: f64, to: f64, side: usize| at.min(to - v.by * side as f64).max(from);
    View { by: v.by, at: (within(v.at.0, x0, x1, size.0), within(v.at.1, y0, y1, size.1)) }
}

/// Whether a picture `got` across and down is the whole of a game `size` across and down, the same or evenly smaller.
fn whole((gw, gh): (usize, usize), (w, h): (usize, usize)) -> bool {
    [1, 2, 4].iter().any(|s| (gw, gh) == (w / s, h / s))
}

impl Watch {

    /// Begins at a view found by another watch.
    fn start(&mut self, view: View) {
        (self.had, self.sure, self.next, self.misses, self.missed, self.turned_to) = (Some(view), true, None, 0, None, true);
    }

    /// Forgets the map it had, as when it is closed.
    fn stop(&mut self) {
        (self.had, self.steady, self.stood, self.missed, self.misses, self.looked) = (None, None, None, None, 0, None);
        (self.icons, self.free) = Default::default();
        (self.icons_beside, self.free_beside, self.by_world, self.menus, self.menus_told) = Default::default();
        (self.sure, self.next, self.turned, self.dragged, self.opened) = (false, None, None, None, None);
        self.turned_to = false;
        *self.icons_told.lock().unwrap() = None;
        *self.deep.failed.lock().unwrap() = None;
    }

    /// The game's map is open and this world is not on it, as far as can be told (one look without a view is common
    /// as the map opens).
    fn lost(&self) -> bool {
        self.anywhere() && self.misses > 1
    }

    /// Whether the picture may be another world's map: while the game's map is open for sure, and for the first looks
    /// once the minimap went (the map may open on another world's at once, with nothing to tell that it is the map;
    /// it was only found once a spot on it was clicked, which has its place written, 23 Dec 2026).
    fn anywhere(&self) -> bool {
        self.sure || self.misses < 4
    }

    /// Each turn of the follower's loop, with the world (its own map, not a cave's or a floor's: the full map shows the
    /// world). `open`: the minimap is gone, so the full map may be open; `map_said`: the game's map wrote the player's
    /// place a moment ago (only it does), so it is open for sure.
    #[allow(clippy::too_many_arguments)]
    pub fn step(&mut self, full: &Arc<Mutex<Option<Shown>>>, over: &Mutex<Vec<(Instant, Arc<Vec<(f32, f32)>>, f32)>>, (hint, stir): (&Mutex<Near>, &AtomicBool), dragging: bool, data: &Path, world: &Arc<World>, game: &GameWindow, on: bool, open: bool, map_said: bool) {
        if dragging {
            self.dragged = Some(Instant::now());
        }
        let by_hand = by_hand(dragging, self.dragged, Instant::now());
        let id = world.region.id;
        // where the pins have the map now (tracker.rs: the views, gone on with the mouse)
        let was = hint.lock().unwrap().clone();
        let pins = was.back().filter(|h| h.1.elapsed() < Duration::from_millis(250)).map(|h| h.0);
        if self.keys.as_ref().is_none_or(|k| k.0 != id) && self.making.as_ref().is_none_or(|m| m.0 != id) && on {
            let (home, w, size) = (data.join("maps").join(id), world.clone(), (game.client.2.max(0) as usize, game.client.3.max(0) as usize));
            self.making = Some((id, std::thread::spawn(move || {
                crate::follow::below_normal();
                Keys::load_or_make(&home, Some(&w.art)).map(|k| k.ready_for(size))
            })));
        }
        if let Some((made, h)) = self.making.take_if(|m| m.1.is_finished())
            && let Ok(Some(k)) = h.join()
        {
            self.keys = Some((made, Arc::new(k)));
        }
        // the worlds beside this one on the game's map, before the map is opened: only those whose map is kept on this PC
        // already (a world the player has been to), loaded as it is when the player is there
        if on && self.keys.as_ref().is_some_and(|k| k.0 == id) && self.beside.as_ref().is_none_or(|b| b.0 != id) && self.loading.as_ref().is_none_or(|l| l.0 != id) {
            let (data, from) = (data.to_path_buf(), world.region);
            let size = (game.client.2.max(0) as usize, game.client.3.max(0) as usize);
            self.loading = Some((id, std::thread::spawn(move || {
                crate::follow::below_normal();
                crate::world::REGIONS.iter().filter_map(|r| Some((r, from.beside(r)?))).filter(|(r, _)| data.join("maps").join(r.id).join("version.txt").is_file())
                    .filter_map(|(r, lies)| other(&data, r, size).map(|(w, k)| (w, k, lies))).collect()
            })));
        }
        if let Some((of, h)) = self.loading.take_if(|l| l.1.is_finished()) {
            let loaded: Vec<(Arc<World>, Arc<Keys>, (f64, f64))> = h.join().unwrap_or_default().into_iter().map(|(w, k, lies)| (Arc::new(w), Arc::new(k), lies)).collect();
            if !loaded.is_empty() {
                Trace::write(format!("full map: {} is on the same map, its pins are shown there too", loaded.iter().map(|l| l.0.region.name).collect::<Vec<_>>().join(", ")));
            }
            // (a map opened on the world beside this one found nothing until now, and waited longer after each look:
            // 12 s to the first pins, 22 Dec 2026. With that world's art there, a look at once.)
            if !loaded.is_empty() && self.had.is_none() {
                (self.next, self.misses, self.missed) = (None, 0, None);
            }
            self.beside = Some((of, loaded));
        }
        self.sure |= map_said && open;
        if let Some(h) = self.looking.take_if(|h| h.is_finished()) {
            self.turned = self.found.lock().unwrap().take().filter(|_| on && open);
            let joined = h.join().map(|(got, told, by_world)| {
                if let Some((icons, free, beside, menus, menus_now, ticks)) = told {
                    self.ticks.extend(ticks);
                    (self.icons, self.free, self.menus, self.menus_told) = (icons, free, menus, menus_now);
                    (self.icons_beside, self.free_beside) = beside.into_iter().unzip();
                    self.by_world = by_world;
                }
                got
            });
            match joined {
                Ok(Ok(seen)) => {
                    self.sure = open;
                    self.last.lock().unwrap().insert(id, seen.view);
                    self.settled = match (seen.parted, self.had) {
                        (true, _) => (true, 0),
                        (false, Some(h)) if (h.by / seen.view.by - 1.0).abs() < 1e-6 => (self.settled.0 || self.settled.1 >= 2, self.settled.1.saturating_add(1)),
                        _ => (false, 0),
                    };
                    self.had = Some(seen.view);
                    if self.looked.take().is_some() {
                        Trace::write(format!("full map: the view is told again ({})", if seen.followed { "followed on from where the mouse had taken the map" } else { "found" }));
                    }
                    (self.misses, self.missed) = (0, None);
                    // The map standing where it was, and all at once much fainter: it is going, or being turned to
                    // another world's. A picture of that is none to tell the next ones from: they are as empty, so
                    // "little changed", and the pins stayed a second over a map no longer there.
                    let now = Instant::now();
                    // (told so faintly a view is a few pixels and a little of its zoom off)
                    let still = |a: View, b: View| { let q = a.to_screen(b.at); (b.by / a.by - 1.0).abs() < 0.01 && q.0.hypot(q.1) < 0.02 * game.client.2 as f64 };
                    let fainter = self.clearest.is_some_and(|(v, clear, t)| still(v, seen.view) && seen.clear < clear * 0.6 && now.duration_since(t) < Duration::from_millis(700));
                    if !fainter {
                        self.clearest = Some((seen.view, seen.clear, now));
                    }
                    self.steady = self.sent.take().filter(|_| !fainter).map(|(of, pic, touched)| Steady::after(self.steady.take(), of, pic, &touched, &seen, now));
                    if self.turned_to && !dragging && self.steady.as_ref().is_some_and(|s| s.same >= SAME) {
                        self.turned_to = false;
                        self.comes.lock().unwrap().insert(id, seen.view);
                    }
                    if self.said.is_none_or(|t| t.elapsed() > Duration::from_secs(5)) {
                        self.said = Some(Instant::now());
                        Trace::write(format!("full map: {} at x{:.2}, {}", world.region.name, 1.0 / seen.view.by, if seen.followed { "followed" } else { "found" }));
                    }
                }
                Ok(Err(why)) => {
                    let looked_at = self.sent.take();
                    let blind = full.lock().unwrap().as_ref().is_some_and(|f| f.blind);
                    // (while the map is dragged with the mouse the view had is kept, to follow on from, and the pins
                    // stay with the mouse until a view is too old: one look that found nothing took them off before,
                    // again and again as the map moved)
                    if !blind && !dragging && self.had.is_some() && looked_at.as_ref().is_some_and(|l| little(&l.2)) {
                        // the picture is all but the one the view was had from: the view and the pins stay
                        crate::cost::count("full map looks: nothing found, the view kept");
                        if let Some(f) = full.lock().unwrap().as_mut() {
                            f.alive = Instant::now();
                        }
                    } else {
                        self.steady = None;
                        if !dragging && by_hand {
                            if let Some(f) = full.lock().unwrap().as_mut() {
                                f.alive = Instant::now();
                            }
                        } else if !dragging {
                            // No pins from now on. Where they have the map is kept all the same, for the next looks
                            // to follow on from (`Shown::blind`); forgotten when they have it nowhere.
                            let mut f = full.lock().unwrap();
                            match (pins, f.as_mut()) {
                                (Some(v), Some(f)) => {
                                    if !f.blind {
                                        Trace::write(format!("full map: nothing to tell the view by ({why:?}); its place is kept by the mouse, no pins"));
                                    }
                                    (f.blind, f.alive, self.had) = (true, Instant::now(), Some(v));
                                }
                                _ => {
                                    if f.is_some() {
                                        Trace::write(format!("full map: no view ({why:?}) and the pins have no place for it: forgotten"));
                                    }
                                    (self.had, *f) = (None, None);
                                }
                            }
                        }
                    }
                    // (A quick look says nothing of the rest of the art, nor of another map: it doesn't put the thorough
                    // one off. With the mouse moving the map there was one every 150 ms, each time putting it off
                    // again, and a map turned to another world's was never found, 23 Dec 2026.)
                    self.misses += usize::from(!self.hurried);
                    // on the game's map, soon again, then less and less often; elsewhere (another menu) seldom: a look
                    // there costs most of a second
                    // (after many without a view or the map's words it is likely another of the game's screens by now)
                    let wait = if self.sure && !map_said && self.misses > 12 { SELDOM * 3 } else if self.sure || self.misses < 8 && self.opened.is_some_and(|t| t.elapsed() < FADING) { wait_after(self.misses.min(2)) } else { Duration::from_millis(1500) };
                    let wait = if self.sure && (self.another.is_some_and(|t| t.elapsed() < COMING) || std::mem::take(&mut self.anew)) { wait.min(SOON) } else { wait };
                    if !self.hurried {
                        self.next = Some(Instant::now() + wait);
                    }
                    self.missed = looked_at.as_ref().map(|l| l.1.clone());
                    if map_said && self.misses % 20 == 1 {
                        Trace::write(format!("full map: not lined up ({why:?}, {} times)", self.misses));
                        // the game's map as it was looked at, kept as proof while Diagnostic mode is on (proof.rs): only
                        // with the map's own words read, so it is that screen, which shows no name or UID
                        if let Some((_, mut pic, _)) = looked_at.filter(|_| crate::proof::on()) {
                            crate::part::to_bgr(&mut pic);
                            crate::proof::keep("full-map-not-lined-up", format!("the game's map of {} as it was when our pins could not be lined up with it ({why:?})", world.region.name), &pic);
                        }
                    }
                }
                Err(_) => (self.had, self.steady, self.sent) = (None, None, None),
            }
        }
        // (Another world's map: that one's watch goes on. One look more from here, begun on it, took the pins off again
        // that the other's had just put there.)
        if self.turned.is_some() {
            return;
        }
        if !(on && open) {
            self.stop();
            // (a look still on its way put the pins back for a moment after the map was closed)
            if self.looking.is_some() || full.lock().unwrap().is_some() {
                *self.went.lock().unwrap() = Some(Instant::now());
            }
            if full.lock().unwrap().take().is_some_and(|f| !f.blind) {
                Trace::write("full map: closed".into());
            }
            return;
        }
        let since = self.opened.get_or_insert_with(Instant::now).elapsed();
        // (a view kept while nothing tells it is stood by for as long as the map is open)
        let blind = {
            let mut f = full.lock().unwrap();
            f.as_mut().filter(|f| f.blind).map(|f| f.alive = Instant::now()).is_some()
        };
        let Some((kid, keys)) = self.keys.clone().filter(|k| k.0 == id) else { return };
        let beside = self.beside.as_ref().filter(|b| b.0 == id).map(|b| b.1.clone()).unwrap_or_default();
        if self.looking.is_some() || self.stood.is_some_and(|t| t.elapsed() < REST) || self.had.is_some() && !blind && self.begun.is_some_and(|t| t.elapsed() < crate::perf::between()) {
            return;
        }
        // after a look that found nothing: not before its time, off the game's map; on it, the picture is read (every
        // other turn) and looked at before its time only when it is another picture
        // (what the key points found is tried at once)
        let waiting = self.next.is_some_and(|t| Instant::now() < t) && self.deep.got.lock().unwrap().is_none();
        // While nothing tells the view (`Shown::blind`) a look before its time is only due once the pins have the
        // map elsewhere than at the last: followed on from there, and no more (`quick`).
        let ui = game.client.3.max(1) as f64 / 1080.0;
        let elsewhere = |had: View, h: View| (h.by / had.by - 1.0).abs() > 1e-6 || (h.at.0 - had.at.0).hypot(h.at.1 - had.at.1) / had.by > 8.0 * ui;
        let due = blind && pins.is_some_and(|h| self.looked.is_none_or(|(v, t, moving)| t.elapsed() >= QUICK && (elsewhere(v, h) || moving && t.elapsed() >= Duration::from_millis(250))));
        // (Not due, the picture is read all the same: another map's in it is looked at at once, below.)
        // (just after the map was found gone, or came: another picture in it is soon there)
        let rest = if self.misses < 8 { REST / 4 } else { REST };
        if waiting && (!self.sure || self.read.is_some_and(|t| t.elapsed() < rest)) {
            return;
        }
        let (_, _, w, h) = game.client;
        let size = (w.max(0) as usize, h.max(0) as usize);
        // through a reader of its own, as small as a look uses it (part.rs): not the whole picture through the
        // minimap's, which had the app copy all of it 30 times a second (its processor share 10% of a core with the
        // map open at 4K, and 1 to 4% so; small_reader and the two builds side by side, 21 Dec 2026)
        let reader = self.reader.get_or_insert_with(|| Part::new(3));
        // as the app gives it (red first): told from the last so, and turned only for a look
        let Some(m) = reader.whole_rgb(game.handle, shrink(size.0)) else { return };
        if !whole((m.w, m.h), size) {
            return;
        }
        self.read = Some(Instant::now());
        crate::filter::look(&m);
        let taken = Instant::now() - reader.age();
        // (the very picture that told nothing is not looked at again, wherever the pins have the map)
        let (new, of) = self.missed.as_ref().map_or((1, 1), |l| { let c = changed(l, &m); (c.iter().filter(|c| **c).count(), c.len()) });
        if new * 4 >= of && self.had.is_none_or(|_| blind) {
            self.another = Some(Instant::now());
        }
        // (still as dark as the last: the next)
        // (then all over the art too, but only every half a second, and never of a picture still all dark: begun just
        // before the map came in, such a look had it wait a quarter of a second more, on Astra's each time)
        let lately = self.all_over.is_some_and(|t| t.elapsed() < Duration::from_millis(500));
        let opens = self.had.is_none() && self.player.or(self.written).is_some() && {
            // (with no zoom known of this map there is nothing likely to try, and each picture is worth a search)
            let known = self.last.lock().unwrap().contains_key(world.region.id);
            if known { since < OPENING || since < FADING && (lately || dark(&m)) } else { since < FADING && dark(&m) }
        };
        // The same of a map turned to another world's, once it is known where each comes in: all over the art only
        // every half a second then (such a look takes a quarter of one, and the map came in meanwhile).
        let turns = blind && !dragging && lately
            && { let c = self.comes.lock().unwrap(); !self.others.is_empty() && self.others.iter().all(|o| c.contains_key(o.0.region.id)) };
        let early = opens || turns;
        if !early {
            self.all_over = Some(Instant::now());
        }
        if early && self.missed.is_some() && new == 0 {
            return;
        }
        if waiting && if due { new == 0 } else { new * 4 < of } {
            crate::cost::count("full map pictures: no view, waiting");
            if due {
                self.looked = pins.map(|h| (h, Instant::now(), false));
            }
            // (a view kept through a look that found nothing: still stood by)
            if !dragging
                && let Some(f) = full.lock().unwrap().as_mut()
            {
                f.alive = Instant::now();
            }
            return;
        }
        if blind {
            self.looked = pins.map(|h| (h, Instant::now(), self.looked.is_none_or(|l| elsewhere(l.0, h))));
        }
        // Followed on from where the pins have the map, and no more: while the map goes with the hand (the pins know
        // where it is, and a look for it all over the art, most of a second, is of where it was by then), and before
        // its time while nothing tells the view.
        // (But with no view for a while nothing is followed on from, dragged or not.)
        let gone = full.lock().unwrap().as_ref().is_none_or(|f| f.blind || f.alive.elapsed() > Duration::from_millis(700));
        let quick = only_follow(dragging && !gone, dragging, blind && waiting, new * 4 >= of);
        self.hurried = quick || early;
        crate::cost::count("full map pictures");
        // (where they had it when this picture was taken)
        let hint = pins.and_then(|_| near_at(&was, taken));
        // a picture changed nowhere but where the map's icons move shows the view it showed: no look (Steady)
        let mut unchanged = false;
        let touched = match self.steady.as_ref().map(|st| (st.view, st.asks(kid, &m, Instant::now()), st.lively.len())) {
            // Unless the pins have the map elsewhere: dragged on with the mouse while the picture did not change,
            // as over open water, where the map's picture is the same wherever the map is. Then the picture's not
            // changing does not tell that the map stands: a look says (three times a second at most), from the
            // view had; where it finds nothing the pins go on by the mouse and the map's ends.
            Some((view, None, squares)) if hint.is_some_and(|h| elsewhere(view, h)) => {
                if self.asked.is_some_and(|t| t.elapsed() < Duration::from_millis(300)) {
                    if let Some(f) = full.lock().unwrap().as_mut() {
                        f.alive = Instant::now();
                    }
                    self.stood = Some(Instant::now());
                    return;
                }
                (self.asked, unchanged) = (Some(Instant::now()), true);
                vec![false; squares]
            }
            // Nor while the game's icons may still have come on since the last look at them (`COMES_ON`): one more look, for a
            // push that begins now.
            Some((_, None, squares)) if self.icons.due(taken) || self.icons_beside.iter().any(|i| i.due(taken)) => {
                unchanged = true;
                vec![false; squares]
            }
            Some((view, None, _)) => {
                crate::cost::count("full map pictures: the view stands");
                let also = beside.iter().zip(&self.free_beside).map(|(b, free)| (b.0.clone(), b.2, free.clone())).collect();
                let arts = Arc::new(std::iter::once((keys.clone(), (0.0, 0.0))).chain(beside.iter().map(|b| (b.1.clone(), b.2))).collect::<Vec<_>>());
                let stops = stops_by_step(std::iter::once((&**world, (0.0, 0.0), &self.icons)).chain(beside.iter().zip(&self.icons_beside).map(|(b, icons)| (&*b.0, b.2, icons))));
                *full.lock().unwrap() = Some(Shown { world: world.clone(), view, size, taken, alive: Instant::now(), free: self.free.clone(), also, stops, step: self.icons.step, menus: self.menus.clone(), arts, blind: self.went.lock().unwrap().is_some_and(|w| taken <= w) });
                self.stood = Some(Instant::now());
                return;
            }
            Some((_, Some(touched), _)) => {
                // (changed where nothing changes on its own: the map may be moving, said before any look at it)
                if self.steady.as_ref().is_some_and(|st| st.world == kid && touched.len() == st.lively.len() && touched.iter().zip(&st.lively).any(|(t, l)| *t && !*l)) {
                    stir.store(true, Ordering::Relaxed);
                }
                touched
            }
            None => vec![],
        };
        crate::cost::count("full map looks");
        self.stood = None;
        let few = little(&touched);
        self.sent = Some((kid, m.clone(), touched));
        // Followed on from where the pins have the map now when that is not where the last look had it: after a
        // stroke the map is half a picture on, and followed from the old view it was looked for all over the art.
        // (not when the picture has not changed since the view was had: then that view first)
        let own = self.had;
        let near = match (own, hint) {
            (Some(had), Some(h)) if !unchanged && elsewhere(had, h) => Some(h),
            (had, _) => had,
        };
        // (the zoom is known to be right as long as it is the one the last looks had, wherever the map has gone at
        // it: taken as not known whenever the pins had the map elsewhere, every look at a dragged map set the zoom
        // anew, a few parts in ten thousand off the last each time, 26 times in half a minute of strokes)
        let zoom_had = near.zip(own).is_some_and(|(n, o)| (n.by / o.by - 1.0).abs() < 1e-6);
        let (settled, full, world, icons, free_had) = (self.settled.0 && zoom_had, full.clone(), world.clone(), self.icons.clone(), self.free.clone());
        let (by_world, mut icons_beside, mut free_beside, menus_had) = (self.by_world, self.icons_beside.clone(), self.free_beside.clone(), self.menus.clone());
        let menus_last = self.menus_told.clone();
        icons_beside.resize(beside.len(), Icons::default());
        free_beside.resize(beside.len(), Arc::default());
        // our own pins over the map as they were when the picture was taken, and a little before and after: what was
        // drawn from `BEFORE` ahead of it (the screen is copied a frame or two after a window changes) to `AFTER` past it
        let ours: Vec<(Arc<Vec<(f32, f32)>>, f32)> = {
            let o = over.lock().unwrap();
            o.iter().enumerate().filter(|(i, p)| p.0 <= taken + AFTER && o.get(i + 1).is_none_or(|n| n.0 + BEFORE >= taken)).map(|(_, p)| (p.1.clone(), p.2)).collect()
        };
        // (once in a while all the same: a map dragged all the while is never the same picture twice)
        let thorough = self.deeply.is_none_or(|t| t.elapsed() > Duration::from_millis(1500)) && self.misses > 2 || self.missed.as_ref().is_some_and(|l| little(&changed(l, &m)));
        let thorough = thorough && !early;
        if thorough {
            self.deeply = Some(Instant::now());
        }
        let (others, turned) = (if self.anywhere() && !quick { self.others.clone() } else { vec![] }, self.found.clone());
        // Where the map likely is, each tried by following on from there, a few ms: where the key points say, where each
        // world's map was last seen, and the player in the middle at the zoom it was last seen at or opens at.
        let mut tries: Vec<(&'static str, View)> = vec![];
        if !quick {
            tries.extend(self.deep.got.lock().unwrap().take());
            let last = self.last.lock().unwrap();
            // (where the player was followed to last, and where the game says they are, when that is elsewhere)
            let written = self.written.filter(|w| self.player.is_none_or(|p| (p.0 - w.0).hypot(p.1 - w.1) > 4.0));
            for p in self.player.into_iter().chain(written).filter(|_| own.is_none()) {
                let opens = OPENS_AT.iter().find(|o| o.0 == id).map(|o| 1.0 / (o.1 * ui));
                for by in last.get(id).map(|v| v.by).into_iter().chain(opens) {
                    tries.push((id, held(world.region, View { by, at: (p.0 - by * size.0 as f64 / 2.0, p.1 - by * size.1 as f64 / 2.0) }, size)));
                }
            }
            let comes = self.comes.lock().unwrap();
            for views in [&*last, &*comes] {
                tries.extend(std::iter::once(id).filter(|_| own.is_none()).chain(others.iter().map(|o| o.0.region.id)).filter_map(|i| Some((i, *views.get(i)?))));
            }
        }
        let (deep, went, kept) = (self.deep.clone(), self.went.clone(), self.kept.clone());
        let icons_told = self.icons_told.clone();
        let fading = since < FADING || self.another.is_some_and(|t| t.elapsed() < FADING);
        // (dragged or not: the picture has to bear it out, and "dragged" is also said of a map a glance was just had of,
        // every two seconds with something moving over it)
        let written = self.written;
        // (the picture as it was read, kept if the key points tell nothing of it)
        let arts_there = 1 + beside.len() + others.len();
        let to_ask = (thorough && !quick && deep.failed.lock().unwrap().as_ref().is_none_or(|f| f.again(&m, id, arts_there, self.sure, Instant::now()))).then(|| m.clone());
        self.begun = Some(Instant::now());
        let (kept_out, player) = (self.kept_out.load(Ordering::Relaxed), self.player);
        self.looking = Some(std::thread::spawn(move || {
            #[cfg(test)]
            let began = Instant::now();
            crate::follow::below_normal();
            let _counted = crate::cost::Counted::begin("full map: looks");
            let mut m = m;
            crate::part::to_bgr(&mut m);
            let mut pic = ours.iter().fold(Picture::sized(&m, size), |p, (places, reach)| p.without(places, *reach)).under(&menus_had);
            // The arts the picture may be of: this world's, and those of the worlds beside it on the game's map, each
            // where it lies on this one's. The one it was lined up by last comes first, and is followed on from; the
            // others are only looked for when that finds nothing.
            let on = |v: View, lies: (f64, f64)| View { by: v.by, at: (v.at.0 + lies.0, v.at.1 + lies.1) };
            let arts: Vec<(&Keys, (f64, f64))> = std::iter::once((&*keys, (0.0, 0.0))).chain(beside.iter().map(|b| (&*b.1, b.2))).collect();
            let first = by_world.min(arts.len() - 1);
            let (art, lies) = arts[first];
            let had = near.map(|v| on(v, lies));
            // All over the art of each world at once, a thread each: one after the other they took two seconds. This
            // world's, those beside it, and another map's (Astra's from Breezy Plains, and the other way); no two are
            // alike, so the first found ends it (before, the found one waited for the others to have failed, and a map
            // turned to another world's took three seconds, 23 Dec 2026). By key points, much the slower, only of a
            // picture that stays (`thorough`): one still fading from map to map is soon another.
            let everywhere = |tries: &[(&'static str, View)]| -> (Result<(usize, Seen), Miss>, Option<(usize, View)>) {
                // (its number among `arts`, or after them among `others`)
                let all: Vec<&Keys> = arts.iter().map(|a| a.0).chain(others.iter().map(|o| &*o.1)).collect();
                let ids: Vec<&'static str> = std::iter::once(world.region.id).chain(beside.iter().map(|b| b.0.region.id)).chain(others.iter().map(|o| o.0.region.id)).collect();
                let stop = AtomicBool::new(false);
                let got: Vec<Option<(usize, Seen)>> = std::thread::scope(|s| {
                    let (all, pic, stop) = (&all, &pic, &stop);
                    let likely: Vec<_> = tries.iter().filter_map(|(id, v)| Some((ids.iter().position(|i| i == id)?, *v))).map(|(i, v)| s.spawn(move || {
                        crate::follow::below_normal();
                        let _counted = crate::cost::Counted::begin("full map: where it likely is");
                        let got = if fading { foretold(pic, all[i], v) } else { None }.or_else(|| follow_at(pic, all[i], v, false))?;
                        stop.store(true, Ordering::Relaxed);
                        Some((i, got))
                    })).collect();
                    // (the ladder and, below, the menus: a tenth of a second each, only of a picture that stays, as the
                    // key points; on one fading from map to map they put off the look at the map that came)
                    let zoomed = had.filter(|_| thorough).map(|v| s.spawn(move || {
                        crate::follow::below_normal();
                        let got = follow_zoomed(pic, all[first], v, stop)?;
                        stop.store(true, Ordering::Relaxed);
                        Some((first, got))
                    }));
                    let sweeps: Vec<_> = (0..if early { 0 } else { all.len() }).map(|i| s.spawn(move || { crate::follow::below_normal(); let _counted = crate::cost::Counted::begin("full map: all over the art"); Some((i, by_sweep(pic, all[i], stop)?)) })).collect();
                    likely.into_iter().chain(zoomed).chain(sweeps).map(|h| h.join().unwrap_or_default()).collect()
                });
                let (found, why) = (got.into_iter().flatten().next(), Miss::Unlike);
                match found {
                    Some((i, s)) if i < arts.len() => (Ok((i, s)), None),
                    Some((i, s)) => { let (i, lies) = (i - arts.len(), others[i - arts.len()].2); (Err(why), Some((i, on(s.view, (-lies.0, -lies.1))))) }
                    None => (Err(why), None),
                }
            };
            let mut there = None;
            // (at its zoom; the other zooms beside the search all over the art, or here where there is none)
            // (Not where the pins have it: where the last look had it. They may be wrong, and stayed so with every look begun
            // from them: a list of the game's scrolled with the wheel or the right stick, the map under it standing.)
            let followed = had.and_then(|v| follow_at(&pic, art, v, settled).or_else(|| borne_out(&pic, art, v).filter(|_| settled)).or_else(|| if fading { foretold(&pic, art, v) } else { None })
                .or_else(|| own.filter(|o| near != Some(*o)).and_then(|o| follow_at(&pic, art, on(o, lies), false)))
                .or_else(|| if quick || few { follow_zoomed(&pic, art, v, &AtomicBool::new(false)) } else { None })
                .or_else(|| written.filter(|_| first == 0).and_then(|p| follow_written(&pic, art, v.by, p, settled))));
            let mut got = match followed {
                // where it was: the view is kept as it was
                Some(s) => Ok((first, Seen { view: had.filter(|n| settled && stands(*n, s.view, size)).unwrap_or(s.view), ..s })),
                None => {
                    // not where it was: nothing is drawn while it is looked for (but a map going with the mouse, and
                    // a picture all but the one the view was had from: see `little`)
                    if near.is_some() && !by_hand && !few
                        && let Some(f) = full.lock().unwrap().as_mut()
                    {
                        (f.blind, f.alive) = (true, Instant::now());
                    }
                    // (a picture all but the one the view was had from is not looked for all over the art: the view
                    // is kept, and looking for it took most of a second each time)
                    if few && near.is_some() || quick {
                        Err(Miss::Unlike)
                    } else {
                        let all = everywhere(&tries);
                        there = all.1;
                        all.0
                    }
                }
            };
            if got.is_err() && quick && !(few && near.is_some()) {
                for (i, (art, lies)) in arts.iter().enumerate().filter(|(i, _)| *i != first) {
                    let from = near.map(|v| on(v, *lies));
                    if let Some(s) = from.and_then(|v| follow(&pic, art, v, false)) {
                        got = Ok((i, s));
                        break;
                    }
                }
            }
            // Nothing found, with a view had: a menu may have come up over a map that stands. Where the picture is not
            // the art at that view is told, left out, and the view asked again of the rest.
            if got.is_err() && !quick && there.is_none() && (thorough || few)
                && let Some(v) = had
            {
                let came = menus(&pic, &arts.iter().map(|(art, lies)| (*art, on(v, (lies.0 - arts[first].1.0, lies.1 - arts[first].1.1)))).collect::<Vec<_>>());
                if came.1.iter().any(|u| *u) {
                    pic = pic.under(&came);
                    if let Some(s) = follow(&pic, art, v, settled) {
                        got = Ok((first, s));
                    }
                }
            }
            // the key points, beside the looks: of a picture that stayed, and none of it told
            if got.is_err() && there.is_none()
                && let Some(asked) = to_ask
                && !deep.busy.swap(true, Ordering::Relaxed)
            {
                let (pic, deep) = (pic.clone(), deep.clone());
                let arts: Vec<(&'static str, Arc<Keys>, Option<View>)> = std::iter::once((world.region.id, keys.clone(), near)).chain(beside.iter().map(|b| (b.0.region.id, b.1.clone(), near.map(|v| on(v, b.2)))))
                    .chain(others.iter().map(|o| (o.0.region.id, o.1.clone(), None))).collect();
                std::thread::spawn(move || {
                    crate::follow::below_normal();
                    let found = crate::cost::spent("full map: key points", || arts.iter().find_map(|(id, art, from)| Some((*id, by_points(&pic, art, *from).ok()?.view))));
                    let mut failed = deep.failed.lock().unwrap();
                    if found.is_some() {
                        (*deep.got.lock().unwrap(), *failed) = (found, None);
                    } else {
                        let times = failed.as_ref().map_or(0, |f| f.times) + 1;
                        *failed = Some(Failed { pic: asked, world: id, arts: arts_there, when: Instant::now(), times });
                    }
                    drop(failed);
                    deep.busy.store(false, Ordering::Relaxed);
                });
            }
            if got.is_err() && there.is_some() {
                *turned.lock().unwrap() = there;
            }
            // as a view of this world's art, whichever it was lined up by
            let by_world = got.as_ref().map_or(first, |g| g.0);
            let got = got.map(|(i, s)| Seen { view: on(s.view, (-arts[i].1.0, -arts[i].1.1)), ..s });
            let mut told = None;
            // Still coming in, too dark to tell the game's own icons in it: the pins as they were when it was last open.
            if let Some(s) = got.as_ref().ok().filter(|s| fading && s.clear < BRIGHT) {
                let had = |w: &Arc<World>, had: &Arc<HashSet<usize>>| if had.is_empty() { free_before(&kept, w, s.view.by) } else { had.clone() };
                let free = had(&world, &free_had);
                let others: Vec<(Icons, Arc<HashSet<usize>>)> = beside.iter().zip(icons_beside).zip(&free_beside).map(|((b, icons), f)| (icons, had(&b.0, f))).collect();
                let also = beside.iter().zip(&others).map(|(b, o)| (b.0.clone(), b.2, o.1.clone())).collect();
                let arts = Arc::new(std::iter::once((keys.clone(), (0.0, 0.0))).chain(beside.iter().map(|b| (b.1.clone(), b.2))).collect::<Vec<_>>());
                let first = full.lock().unwrap().is_none();
                let blind = went.lock().unwrap().is_some_and(|w| taken <= w);
                let stops = stops_by_step(std::iter::once((&*world, (0.0, 0.0), &icons)).chain(beside.iter().zip(&others).map(|(b, o)| (&*b.0, b.2, &o.0))));
                *full.lock().unwrap() = Some(Shown { world, view: s.view, size: pic.size, taken, alive: Instant::now(), free: free.clone(), also, stops, step: icons.step, menus: menus_had.clone(), arts, blind });
                if first && let Some(t) = crate::draw::DRAWING.get() {
                    t.unpark();
                }
                told = Some((icons, free, others, menus_had, menus_last, vec![]));
            } else if let Ok(s) = &got {
                // (the map moved since the last look, at the same zoom: only the pins not told yet are asked)
                let moving = own.is_some_and(|n| (n.by / s.view.by - 1.0).abs() < 1e-6 && !stands(n, s.view, size));
                let where_ours = if ours.iter().any(|o| !o.0.is_empty()) { Ours::Here } else if kept_out { Ours::Never } else { Ours::NotYet };
                // (the map where it was, and its icons told by a few looks there: asked again only now and then)
                let known = {
                    let mut told = icons_told.lock().unwrap();
                    let same = told.is_some_and(|(v, _, _)| v == s.view);
                    let due = icons.due(taken) || icons_beside.iter().any(|i| i.due(taken));
                    let known = same && !due && told.is_some_and(|(_, t, n)| n >= ICONS.0 && t.elapsed() < ICONS.1);
                    if !known {
                        *told = Some((s.view, Instant::now(), if same { told.map_or(1, |t| t.2 + 1) } else { 1 }));
                    }
                    known
                };
                let (icons, free) = if known { (icons, free_had) } else { icons.after(kid, &world, &pic, &keys, s.view, &free_had, moving, where_ours, taken, player) };
                let others: Vec<(Icons, Arc<HashSet<usize>>)> = beside.iter().zip(icons_beside).zip(&free_beside)
                    .map(|((b, icons), had)| if known { (icons, had.clone()) } else { icons.after(b.0.region.id, &b.0, &pic, &b.1, on(s.view, b.2), had, moving, where_ours, taken, None) }).collect();
                let also = beside.iter().zip(&others).map(|(b, o)| (b.0.clone(), b.2, o.1.clone())).collect();
                // the game's own menus over its map; the very same list while nothing in it changes
                let over: Vec<(&Keys, View)> = std::iter::once((&*keys, s.view)).chain(beside.iter().map(|b| (&*b.1, on(s.view, b.2)))).collect();
                let menus_now = menus(&pic, &over);
                let menus = Some(calm(&menus_now, &menus_last, &menus_had, moving)).map(|m| if m == *menus_had { menus_had.clone() } else { Arc::new(m) }).unwrap();
                let arts = Arc::new(std::iter::once((keys.clone(), (0.0, 0.0))).chain(beside.iter().map(|b| (b.1.clone(), b.2))).collect::<Vec<_>>());
                {
                    let mut kept = kept.lock().unwrap();
                    for (w, f) in std::iter::once((&world, &free)).chain(beside.iter().zip(&others).map(|(b, o)| (&b.0, &o.1))) {
                        kept.retain(|k| k.0.strong_count() > 0 && !std::ptr::eq(k.0.as_ptr(), Arc::as_ptr(w)));
                        kept.push((Arc::downgrade(w), s.view.by, f.clone()));
                    }
                }
                let first = full.lock().unwrap().is_none();
                let ticking = world.clone();
                // (the map went since: its view is kept to follow on from, with no pins)
                let blind = went.lock().unwrap().is_some_and(|w| taken <= w);
                let stops = stops_by_step(std::iter::once((&*world, (0.0, 0.0), &icons)).chain(beside.iter().zip(&others).map(|(b, o)| (&*b.0, b.2, &o.0))));
                *full.lock().unwrap() = Some(Shown { world, view: s.view, size: pic.size, taken, alive: Instant::now(), free: free.clone(), also, stops, step: icons.step, menus: menus.clone(), arts, blind });
                // (the drawing looks for something to show every 60 ms while there is nothing: now there is)
                if first && let Some(t) = crate::draw::DRAWING.get() {
                    t.unpark();
                }
                let ticks = if known { vec![] } else { std::iter::once((ticking.clone(), ticked(&pic, s.view, &ticking, &icons)))
                    .chain(beside.iter().zip(&others).map(|(b, o)| (b.0.clone(), ticked(&pic, on(s.view, b.2), &b.0, &o.0)))).filter(|t| !t.1.is_empty()).collect() };
                told = Some((icons, free, others, menus, menus_now, ticks));
            }
            #[cfg(test)]
            if std::env::var("OW_LOOKS").is_ok() {
                println!("    a look at a picture {} ms old took {:?}: {}", (began - taken).as_millis(), began.elapsed(), got.as_ref().map_or_else(|e| format!("{e:?}"), |s| format!("x{:.2}{}", 1.0 / s.view.by, if s.followed { " followed" } else { "" }) + &got.as_ref().map_or(String::new(), |s| format!(" clear {:.2} alike {:.2}", s.clear, s.alike))));
            }
            (got, told, by_world)
        }));
    }
}

/// A look as the watch takes it (the replay's): followed on from the view had, else found.
#[cfg(test)]
fn watch_look(pic: &Picture, keys: &Keys, near: Option<View>, settled: bool, size: (usize, usize)) -> Result<Seen, Miss> {
    match near.and_then(|v| follow(pic, keys, v, settled)) {
        Some(s) => Ok(Seen { view: near.filter(|n| settled && stands(*n, s.view, size)).unwrap_or(s.view), ..s }),
        None => find(pic, keys, near),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The tick is told by its green disc at the place it has on an icon: not from a lawn, a neighbour's or no badge.
    #[test]
    fn a_tick_on_the_full_map_is_told_from_what_is_as_green() {
        let size = (960usize, 540usize);
        let disc = |m: &mut Mat, (x, y): (f64, f64), r: f64| {
            for py in 0..size.1 { for px in 0..size.0 {
                let d = (px as f64 + 0.5 - x).hypot(py as f64 + 0.5 - y);
                if d <= r {
                    // (the tick across it is dark, as the game draws it)
                    let dark = d < 3.0 && (py as f64 - y - (px as f64 - x)).abs() < 1.5;
                    let i = (py * size.0 + px) * 3;
                    m.data[i..i + 3].copy_from_slice(if dark { &[73, 80, 73] } else { &[107, 245, 184] });
                }
            } }
        };
        let mut m = Mat::filled(size.0, size.1, 3, 120);
        disc(&mut m, (306.0, 206.0), 5.2);
        disc(&mut m, (506.0, 206.0), 40.0);
        assert!(is_tick(tick_at(&m, (300.0, 200.0))) && is_tick(tick_at(&m, (300.6, 199.5))), "{:?}", tick_at(&m, (300.0, 200.0)));
        for other in [(304.0, 200.0), (296.0, 203.0), (100.0, 100.0), (500.0, 200.0), (2.0, 535.0)] {
            assert!(!is_tick(tick_at(&m, other)), "{other:?}: {:?}", tick_at(&m, other));
        }
        // two icons nearly at one place, one badge: neither is taken to have it; one the game shows nothing at, never
        let pin = |x: f32, key: &str| crate::world::Pin { x, y: 200.0, layer: "items".into(), icon: 0, kind: 0, key: format!("chest:treasure@{key}"), respawn: None, check: Some(key.into()), height: None, badge: None, rematch: 0, when: vec![] };
        let view = View { by: 1.0, at: (0.0, 0.0) };
        let pic = Picture::of(&m);
        let shown = |pins: &[usize]| Icons { shown: pins.iter().map(|i| (*i, true)).collect(), ..Icons::default() };
        let w = World::of(&crate::world::REGIONS[0], vec![pin(300.0, "a"), pin(300.3, "b"), pin(700.0, "c")], vec![]);
        assert_eq!(ticked(&pic, view, &w, &shown(&[0, 2])), [0]);
        assert!(ticked(&pic, view, &w, &shown(&[0, 1, 2])).is_empty() && ticked(&pic, view, &w, &shown(&[2])).is_empty());
        // believed at the second look, and told once
        let mut seen = Ticked::default();
        assert_eq!([seen.saw(&w, &[0]), seen.saw(&w, &[0, 2]), seen.saw(&w, &[0])], [vec![], vec![0], vec![]]);
    }

    /// The views of the last time are read as they were written; a file that isn't one, or says nonsense, is none.
    #[test]
    fn the_views_of_the_last_time_are_kept() {
        let (last, comes) = (Views::from([("astra", View { by: 0.6, at: (12.5, -3.0) })]), Views::from([("country-of-time", View { by: 0.31, at: (7.0, 8.0) })]));
        assert_eq!(views_of(&views_text(&last, &comes)), (last, comes));
        for text in ["", "{", "[]", r#"[{"astra":[0,1,1],"nowhere":[1,1,1]},{}]"#] {
            assert_eq!(views_of(text), Default::default(), "{text}");
        }
    }

    /// A picture is looked at from where the pins had the map when it was taken, not where they have it by then; at
    /// another zoom since, from where they have it now.
    #[test]
    fn a_picture_is_looked_at_from_where_the_map_was() {
        let t = Instant::now() + Duration::from_secs(5);
        let ms = |n: u64| t + Duration::from_millis(n);
        let at = |x: f64, by: f64| View { by, at: (x, 0.0) };
        // flung: 80 art px every 8 ms
        let mut was: Near = (0..=40).map(|n| (at(80.0 * n as f64, 1.0), ms(8 * n))).collect();
        assert_eq!(near_at(&was, ms(200)).map(|v| v.at.0), Some(2000.0));
        assert_eq!(near_at(&was, ms(900)).map(|v| v.at.0), Some(3200.0), "none later: the last");
        assert_eq!(near_at(&was, t - Duration::from_millis(50)).map(|v| v.at.0), Some(0.0), "none before: the first");
        was.push_back((at(5000.0, 0.9), ms(330)));
        assert_eq!(near_at(&was, ms(200)).map(|v| v.at.0), Some(5000.0));
        assert_eq!(near_at(&Near::new(), t), None);
    }

    /// The dearest search is not asked of the same picture twice, and of a screen that may be another menu ever less.
    #[test]
    fn key_points_are_not_asked_the_same_again() {
        let pic = |v: u8| Mat { w: 160, h: 90, c: 3, data: vec![v; 160 * 90 * 3] };
        let t = Instant::now();
        let s = |n: u64| t + Duration::from_secs(n);
        let failed = |times| Failed { pic: pic(10), world: "a", arts: 2, when: t, times };
        assert!(!failed(1).again(&pic(12), "a", 2, true, s(60)), "the same picture");
        assert!(failed(1).again(&pic(12), "a", 3, true, s(0)), "another art to ask");
        assert!(failed(1).again(&pic(12), "b", 2, true, s(0)), "another world");
        assert!(failed(5).again(&pic(90), "a", 2, true, s(0)), "another picture of the game's map: at once");
        assert!(!failed(1).again(&pic(90), "a", 2, false, s(2)) && failed(1).again(&pic(90), "a", 2, false, s(3)));
        assert!(!failed(9).again(&pic(90), "a", 2, false, s(11)) && failed(9).again(&pic(90), "a", 2, false, s(12)));
    }

    /// A made-up art: blobs of light and dark at every size, like a map's.
    fn ground(x: f64, y: f64) -> f64 {
        let mut v = 128.0;
        for (k, a) in [(0.013, 40.0), (0.031, 30.0), (0.077, 20.0), (0.19, 10.0)] {
            v += a * ((x * k + 1.3).sin() * (y * k * 1.1 + 0.7).cos() + (x * k * 0.7 - y * k * 0.9 + 2.0).sin());
        }
        // shores and roads: edges along winding lines, none twice the same
        v += 14.0 * (x * 0.043 + 2.3 * (y * 0.017).sin() + 1.7 * (x * 0.0031 + y * 0.0057).sin()).sin().signum();
        v += 10.0 * (y * 0.037 + 1.9 * (x * 0.013).sin() + 2.1 * (x * 0.0047 - y * 0.0029).cos()).sin().signum();
        v.clamp(0.0, 255.0)
    }

    fn keys(w: usize, h: usize) -> Keys {
        let gray = Mat { w, h, c: 1, data: (0..w * h).map(|i| ground((i % w) as f64 + 0.5, (i / w) as f64 + 0.5) as u8).collect() };
        let colours = cv::gray2bgr(&cv::resize(&gray, 0, 0, 1.0 / SMALL, 1.0 / SMALL, Interp::Area));
        let less = |by: f64| cv::resize(&gray, 0, 0, by / SMALL, by / SMALL, Interp::Area);
        Keys::with(Path::new(""), (w, h), less(1.0), less(2.0), colours)
    }

    /// The game's picture of the art at a view, with the interface's corners dark.
    fn picture(v: View, (w, h): (usize, usize)) -> Mat {
        let data = (0..w * h).map(|i| {
            let q = ((i % w) as f64 + 0.5, (i / w) as f64 + 0.5);
            if covered(q, (w, h)) { 10 } else { ground(v.to_art(q).0, v.to_art(q).1) as u8 }
        }).collect();
        Mat { w, h, c: 1, data }
    }

    #[test]
    fn a_dragged_map_keeps_its_pins_for_a_moment_after_the_hand_lets_go() {
        let now = Instant::now();
        assert!(!by_hand(false, None, now), "never dragged");
        assert!(by_hand(true, Some(now), now));
        assert!(by_hand(false, Some(now), now + Duration::from_millis(600)), "just let go");
        assert!(!by_hand(false, Some(now), now + LET_GO), "no look has said so for too long");
    }

    #[test]
    fn another_picture_is_looked_for_everywhere_before_its_time() {
        assert!(only_follow(true, true, false, true), "goes with the hand");
        assert!(only_follow(false, false, true, false), "before its time, much the same picture");
        assert!(!only_follow(false, false, true, true), "another map, or the box over it gone");
        assert!(only_follow(false, true, true, true), "dragged over open water");
        assert!(!only_follow(false, false, false, false), "its time has come");
    }

    #[test]
    fn a_menu_told_once_while_the_map_moves_hides_nothing() {
        let (none, one) = ((2, vec![false, false]), (2, vec![true, false]));
        assert_eq!(calm(&one, &none, &none, true), none, "told once");
        assert_eq!(calm(&one, &one, &none, true), one, "told twice");
        assert_eq!(calm(&none, &one, &one, true), one, "not told once");
        assert_eq!(calm(&one, &none, &none, false), one, "at once on a map that stands");
        assert_eq!(calm(&one, &(0, vec![]), &(0, vec![]), true), one);
    }

    #[test]
    fn a_dragged_or_zoomed_map_is_followed_to_its_new_view() {
        let k = keys(4000, 3000);
        let had = View { by: 1.2, at: (900.0, 700.0) };
        for (by, at) in [(1.2, (900.0, 700.0)), (1.2, (960.0, 655.0)), (1.2 * 1.25, (700.0, 450.0)), (1.2 * 0.8, (1100.0, 900.0))] {
            let truth = View { by, at };
            let pic = Picture::of(&picture(truth, (1920, 1080)));
            let s = follow(&pic, &k, had, false).unwrap_or_else(|| panic!("{truth:?} not followed"));
            // a pixel of the picture at most, all over it
            for q in [(0.0, 0.0), (1920.0, 1080.0)] {
                let (a, b) = (s.view.to_art(q), truth.to_art(q));
                assert!((a.0 - b.0).hypot(a.1 - b.1) <= by * 1.5, "{truth:?}: {:?}", s.view);
            }
            assert!(s.alike > 0.9, "{s:?}");
        }
    }

    /// The zooms the game's map really steps by (Breezy Plains at 4K: 1.656, 2.04, 2.424, 2.808 and 3.2 times the art),
    /// a far jump, and a zoom in between as its glide shows it: each followed to a pixel of the picture a look uses
    /// (two of a 1080p game's), its zoom to a thousandth.
    #[test]
    fn any_zoom_is_followed_and_its_zoom_set_right() {
        let k = keys(4000, 3000);
        let middle = (960.0, 540.0);
        for (from, to) in [(2.04, 1.656), (1.656, 2.04), (2.424, 2.808), (2.808, 3.2), (3.2, 2.808), (2.0, 1.4), (1.4, 2.0), (2.04, 2.19)] {
            // (a 1080p picture shows the art half as large as a 4K one)
            let (had_by, by) = (2.0 / from, 2.0 / to);
            let had = View { by: had_by, at: (1700.0 - had_by * middle.0, 1300.0 - had_by * middle.1) };
            let truth = View { by, at: (1700.0 - by * middle.0 + 7.0, 1300.0 - by * middle.1 - 4.0) };
            let pic = Picture::of(&picture(truth, (1920, 1080)));
            let s = follow(&pic, &k, had, true).unwrap_or_else(|| panic!("{from} to {to} not followed"));
            assert!(s.parted && (s.view.by / by - 1.0).abs() < 0.001, "{from} to {to}: zoom {} for {by}", s.view.by);
            for q in [(0.0, 0.0), (1920.0, 1080.0)] {
                let (a, b) = (s.view.to_screen(truth.to_art(q)), q);
                assert!((a.0 - b.0).hypot(a.1 - b.1) <= 2.0, "{from} to {to}: {a:?} for {b:?}");
            }
        }
    }

    /// A zoom gliding on from the view had (2% of it, as one step of the game's glide) leaves the art "alike" at the
    /// old zoom: the picture's halves lying apart tells, and the zoom is set right, not kept.
    #[test]
    fn a_zoom_a_little_off_is_not_kept() {
        let k = keys(4000, 3000);
        let middle = (960.0, 540.0);
        let had = View { by: 1.0, at: (1700.0 - middle.0, 1300.0 - middle.1) };
        for by in [1.02, 0.98, 1.006] {
            let truth = View { by, at: (1700.0 - by * middle.0, 1300.0 - by * middle.1) };
            let pic = Picture::of(&picture(truth, (1920, 1080)));
            let s = follow(&pic, &k, had, true).unwrap_or_else(|| panic!("{by} not followed"));
            assert!((s.view.by / by - 1.0).abs() < 0.001, "zoom {} for {by}", s.view.by);
        }
        // and the very zoom is kept as it is: nothing to set right
        let pic = Picture::of(&picture(View { by: 1.0, at: (had.at.0 + 30.0, had.at.1 - 12.0) }, (1920, 1080)));
        let s = follow(&pic, &k, had, true).unwrap();
        assert!(!s.parted && s.view.by == 1.0, "{s:?}");
    }

    /// Our own pins in the picture (a copy of the screen has them: Windows 10 keeps no window like ours out of one):
    /// left out where they are told, the art is as alike as with none, and the view holds, dragged under them too.
    /// (That they spoil a real map's picture is in the recording: the same view alike in 0.80 of its squares without
    /// them and 0.63 with them, under what a followed view needs; the made-up art here is too bold for that.)
    #[test]
    fn our_own_pins_in_the_picture_do_not_lose_the_view() {
        let k = keys(4000, 3000);
        let truth = View { by: 1.2, at: (900.0, 700.0) };
        let bare = picture(truth, (1920, 1080));
        // 600 pins of 16 px, light and dark, all over the picture
        let pins: Vec<(f32, f32)> = (0..600).map(|i| (((i * 7919) % 1880 + 20) as f32, ((i * 104_729) % 1040 + 20) as f32)).collect();
        let mut with = bare.clone();
        for (i, &(x, y)) in pins.iter().enumerate() {
            for py in y as usize - 8..y as usize + 8 {
                for px in x as usize - 8..x as usize + 8 {
                    with.data[py * 1920 + px] = if i % 2 == 0 { 250 } else { 20 };
                }
            }
        }
        let clean = check(&Picture::of(&bare), &k, truth).0;
        let told = Picture::of(&with).without(&pins, 13.0);
        let left_out = told.out.iter().filter(|o| **o).count() - Picture::of(&with).out.iter().filter(|o| **o).count();
        assert!(left_out > 600 * 4 * 4 / 2, "the pins' places are left out: {left_out} pixels");
        assert!(pins.iter().all(|p| told.left_out((f64::from(p.0), f64::from(p.1)))));
        assert!(check(&told, &k, truth).0 > clean - 0.05, "left out: {} against {clean}", check(&told, &k, truth).0);
        let s = follow(&told, &k, truth, true).expect("followed with our pins on it");
        assert!((s.view.at.0 - truth.at.0).hypot(s.view.at.1 - truth.at.1) <= 1.2 && s.view.by == truth.by, "{s:?}");
        // dragged under the pins as they were drawn before
        let moved = View { by: 1.2, at: (940.0, 676.0) };
        let mut dragged = picture(moved, (1920, 1080));
        for (i, &(x, y)) in pins.iter().enumerate() {
            for py in y as usize - 8..y as usize + 8 {
                for px in x as usize - 8..x as usize + 8 {
                    dragged.data[py * 1920 + px] = if i % 2 == 0 { 250 } else { 20 };
                }
            }
        }
        let s = follow(&Picture::of(&dragged).without(&pins, 13.0), &k, truth, true).expect("followed under our pins");
        assert!((s.view.at.0 - moved.at.0).hypot(s.view.at.1 - moved.at.1) <= 1.8, "{s:?}");
    }

    /// With no view to follow from and no key points (the made-up art has none): found all over the art, at every
    /// zoom, to a pixel of the picture a look uses; and nothing found on a picture that is not of the art.
    #[test]
    fn a_view_is_found_all_over_the_art_without_key_points() {
        let k = keys(4000, 3000);
        for (by, at) in [(0.625, (2100.0, 1500.0)), (1.0, (900.0, 700.0)), (1.21, (1500.0, 300.0)), (2.0, (60.0, 40.0)), (0.83, (-300.0, 1900.0))] {
            let truth = View { by, at };
            let pic = Picture::of(&picture(truth, (1920, 1080)));
            let s = find(&pic, &k, None).unwrap_or_else(|e| panic!("{truth:?} not found: {e:?}"));
            assert!(s.parted && !s.followed);
            for q in [(0.0, 0.0), (1920.0, 1080.0)] {
                let (a, b) = (s.view.to_screen(truth.to_art(q)), q);
                // (a view half off the art, the last of them, a little more: the made-up ground goes on where the art ends)
                assert!((a.0 - b.0).hypot(a.1 - b.1) <= 2.5, "{truth:?}: {a:?} for {b:?}");
            }
        }
        let other = keys(4000, 3000);
        let elsewhere = Mat { w: 1920, h: 1080, c: 1, data: (0..1920 * 1080).map(|i| (((i % 1920) / 60 + (i / 1920) / 45) % 2 * 120 + 60) as u8).collect() };
        assert!(find(&Picture::of(&elsewhere), &other, None).is_err(), "a chequered picture is no view of the art");
    }

    /// The game's own icons on its map: a pin under one is left to it, a pin on the bare map is ours to draw, an icon
    /// beside a pin the game has no mark for is not on it, and where our own pin lies nothing can be told.
    #[test]
    fn a_pin_the_games_map_shows_itself_is_told_from_the_picture() {
        let k = keys(4000, 3000);
        let view = View { by: 1.2, at: (900.0, 700.0) };
        let mut m = picture(view, (1920, 1080));
        // the game's icons: white, 36 px across, at these places of the picture
        let icon = |m: &mut Mat, (x, y): (usize, usize)| {
            for py in y - 18..y + 18 {
                for px in x - 18..x + 18 {
                    m.data[py * 1920 + px] = 252;
                }
            }
        };
        for at in [(600, 400), (1000, 500), (1300, 300), (700, 800)] {
            icon(&mut m, at);
        }
        let pins = [
            (0, (600.0, 400.0), true, None),    // the game's mark, its icon on it
            (1, (1004.0, 497.0), false, None),  // none of the game's marks, an icon right on it
            (2, (820.0, 620.0), true, None),    // the game's mark, nothing shown (zoomed out, or not found yet)
            (3, (1500.0, 700.0), false, None),  // the bare map
            (4, (1330.0, 300.0), false, None),  // an icon beside it: its edge 12 px away
            (5, (1322.0, 300.0), true, None),   // the game's mark, its icon a little off it
            (6, (700.0, 800.0), true, None),    // under our own pin
        ];
        let pic = Picture::of(&m).without(&[(700.0, 800.0)], 26.0);
        let said: Vec<Option<bool>> = shown_by_game(&pic, &k, view, &pins).into_iter().map(|s| s.1).collect();
        assert_eq!(said, [Some(true), Some(true), Some(false), Some(false), Some(false), Some(true), None]);
    }

    /// The game's own menu over its map (a pale panel down the right of the picture): its squares are told, the open
    /// map's are not, nor a square with one of the game's icons on it; and a place under the panel is under a menu.
    #[test]
    fn the_games_menus_over_its_map_are_told_from_the_picture() {
        let k = keys(4000, 3000);
        let view = View { by: 1.2, at: (900.0, 700.0) };
        let mut m = picture(view, (1920, 1080));
        for y in 100..1000 {
            for x in 1440..1900 {
                m.data[y * 1920 + x] = 232;
            }
        }
        for y in 382..418 {
            for x in 582..618 {
                m.data[y * 1920 + x] = 252;
            }
        }
        let pic = Picture::of(&m);
        let told = menus(&pic, &[(&k, view)]);
        assert_eq!(told.0, 30);
        assert!(under_menu(&told, (1600.0, 500.0), (1920, 1080)) && under_menu(&told, (1800.0, 300.0), (1920, 1080)), "under the panel");
        assert!(!under_menu(&told, (600.0, 400.0), (1920, 1080)) && !under_menu(&told, (900.0, 700.0), (1920, 1080)) && !under_menu(&told, (300.0, 600.0), (1920, 1080)), "the open map, and an icon on it");
        let open = menus(&Picture::of(&picture(view, (1920, 1080))), &[(&k, view)]);
        assert!(open.1.iter().all(|u| !u), "no menu: {} squares told", open.1.iter().filter(|u| **u).count());
    }

    /// A menu over a third of a map that stands: with its squares left out the view holds and the art is as alike as
    /// before; and the menu is still told from the picture as it is, its squares left out of the looks or not.
    #[test]
    fn a_menu_over_the_map_does_not_lose_the_view() {
        let k = keys(4000, 3000);
        let view = View { by: 1.2, at: (900.0, 700.0) };
        let mut m = picture(view, (1920, 1080));
        for y in 60..1040 {
            for x in 1280..1900 {
                m.data[y * 1920 + x] = 232;
            }
        }
        let bare = Picture::of(&m);
        let told = menus(&bare, &[(&k, view)]);
        assert!(under_menu(&told, (1600.0, 500.0), (1920, 1080)));
        let spoiled = check(&bare, &k, view).0;
        let pic = Picture::of(&m).under(&told);
        let (alike, parts) = check(&pic, &k, view);
        assert!(alike > 0.9 && alike > spoiled + 0.15 && parts >= 10, "{alike} of {parts}, {spoiled} with the menu in it");
        assert!(follow(&pic, &k, view, true).is_some_and(|s| (s.view.at.0 - view.at.0).hypot(s.view.at.1 - view.at.1) <= 1.5));
        assert_eq!(menus(&pic, &[(&k, view)]), told, "told the same with its squares left out of the looks");
        // most of the picture "under a menu" is not a menu: nothing is left out
        let all = (told.0, vec![true; told.1.len()]);
        assert!(Picture::of(&m).under(&all).plain.is_empty());
    }

    /// With our pins in no picture, what was told holds from one zoom to the next until two looks say otherwise: no pin
    /// goes off for one look of a map still settling.
    #[test]
    fn a_new_zoom_takes_no_pin_off_for_one_look() {
        let k = keys(4000, 3000);
        let view = View { by: 1.2, at: (900.0, 700.0) };
        let zoomed = View { by: 1.0, at: (view.at.0 + 0.2 * 960.0, view.at.1 + 0.2 * 540.0) };
        let pin = |x: f64, y: f64| crate::world::Pin { x: (view.at.0 + view.by * x) as f32, y: (view.at.1 + view.by * y) as f32, layer: "items".into(), icon: 0, kind: 0, key: "current-poi-10305@a".into(), respawn: None, check: None, height: None, badge: None, rematch: 0, when: vec![] };
        let world = World::of(&crate::world::REGIONS[0], vec![pin(700.0, 500.0), pin(1100.0, 700.0)], vec![]);
        let clear = || Picture::of(&picture(zoomed, (1920, 1080)));
        let icon = || {
            let (x, y) = zoomed.to_screen((f64::from(world.pins[0].x), f64::from(world.pins[0].y)));
            let mut m = picture(zoomed, (1920, 1080));
            for py in y as usize - 18..y as usize + 18 {
                for px in x as usize - 18..x as usize + 18 {
                    m.data[py * 1920 + px] = 252;
                }
            }
            Picture::of(&m)
        };
        let (icons, free) = Icons::default().after("a", &world, &Picture::of(&picture(view, (1920, 1080))), &k, view, &Arc::default(), false, Ours::Never, Instant::now(), None);
        assert_eq!(*free, HashSet::from([0, 1]));
        let (one, free) = icons.clone().after("a", &world, &icon(), &k, zoomed, &free, false, Ours::Never, Instant::now(), None);
        assert_eq!(*free, HashSet::from([0, 1]), "one look at the new zoom takes nothing off");
        let (_, back) = one.clone().after("a", &world, &clear(), &k, zoomed, &free, false, Ours::Never, Instant::now(), None);
        assert_eq!(*back, HashSet::from([0, 1]));
        let (_, two) = one.after("a", &world, &icon(), &k, zoomed, &free, false, Ours::Never, Instant::now(), None);
        assert_eq!(*two, HashSet::from([1]), "the game's own icon there, seen twice");
    }

    /// One of the game's icons told of a kind takes no other pin of the kind off that is drawn already; the pin under
    /// the icon goes once two looks told it.
    #[test]
    fn one_icon_does_not_take_its_whole_kind_off() {
        let k = keys(4000, 3000);
        let view = View { by: 1.2, at: (900.0, 700.0) };
        let moved = View { by: 1.2, at: (view.at.0 + 1.2 * 300.0, view.at.1) };
        let pin = |x: f64, y: f64| crate::world::Pin { x: (view.at.0 + view.by * x) as f32, y: (view.at.1 + view.by * y) as f32, layer: "items".into(), icon: 0, kind: 0, key: "current-poi-10305@a".into(), respawn: None, check: None, height: None, badge: None, rematch: 0, when: vec![] };
        let world = World::of(&crate::world::REGIONS[0], vec![pin(700.0, 500.0), pin(1100.0, 700.0), pin(900.0, 300.0), pin(2000.0, 500.0), pin(2050.0, 1070.0)], vec![]);
        let (icons, free) = Icons::default().after("a", &world, &Picture::of(&picture(view, (1920, 1080))), &k, view, &Arc::default(), false, Ours::Never, Instant::now(), None);
        assert_eq!(*free, HashSet::from([0, 1, 2, 3, 4]), "three told, the rest free by their kind");
        // the map dragged: the last two are in the picture, one under the game's icon, one its icon would not be whole at
        let icon = || {
            let mut m = picture(moved, (1920, 1080));
            for py in 482..518 {
                for px in 1682..1718 {
                    m.data[py * 1920 + px] = 252;
                }
            }
            Picture::of(&m)
        };
        let (icons, free) = icons.after("a", &world, &icon(), &k, moved, &free, false, Ours::Never, Instant::now(), None);
        assert_eq!(*free, HashSet::from([0, 1, 2, 3, 4]), "one look takes nothing off");
        let (_, free) = icons.after("a", &world, &icon(), &k, moved, &free, false, Ours::Never, Instant::now(), None);
        assert!(!free.contains(&3) && [0, 1, 2].iter().all(|i| free.contains(i)), "only the one under the icon: {free:?}");
    }

    /// The game draws its map darker towards the picture's bottom: ground of strong tones there is no icon.
    #[test]
    fn a_darkened_map_is_not_taken_for_icons() {
        let k = keys(4000, 3000);
        let view = View { by: 1.2, at: (900.0, 700.0) };
        let mut m = picture(view, (1920, 1080));
        m.data.iter_mut().for_each(|v| *v = (f64::from(*v) * 0.55) as u8);
        for py in 382..418 {
            for px in 582..618 {
                m.data[py * 1920 + px] = 235;
            }
        }
        let places: Vec<(usize, (f64, f64), bool, Option<bool>)> = std::iter::once((0, (600.0, 400.0), true, None))
            .chain((0..60).map(|i| (i + 1, (250.0 + f64::from(i as u32 % 12) * 120.0, 520.0 + f64::from(i as u32 / 12) * 70.0), true, None))).collect();
        let told = shown_by_game(&Picture::of(&m), &k, view, &places);
        assert_eq!(told[0].1, Some(true), "an icon on the darkened map is one");
        let wrong = told[1..].iter().filter(|t| t.1 == Some(true)).count();
        assert_eq!(wrong, 0, "{wrong} of 60 places of bare ground");
    }

    /// The game's marks are those of its icons that its pictures showed, and its Alphas and Omegas; a world's beside this one lie
    /// where its art does; and what was told of another world's map says nothing of this one's.
    #[test]
    fn the_games_marks_are_those_its_pictures_show() {
        let pin = |x: f32, layer: &str, key: &str, badge| crate::world::Pin { x, y: 40.0, layer: layer.into(), icon: 0, kind: 0, key: key.into(), respawn: None, check: None, height: None, badge, rematch: 0, when: vec![] };
        let here = World::of(&crate::world::REGIONS[0], vec![pin(100.0, "chests", "chest:treasure@a", None), pin(200.0, "chests", "chest:treasure@b", None), pin(300.0, "items", "source:hollow_stump@c", None),
            pin(400.0, "aniimo", "aniimo:1:special:alpha@d", Some(1)), pin(500.0, "chests", "chest:treasure@not told yet", None)], vec![]);
        let beside = World::of(&crate::world::REGIONS[1], vec![pin(50.0, "teleports", "current-poi-10304@e", None)], vec![]);
        let told = |id, shown: &[(usize, bool)], unsure: &[usize]| super::Icons { world: id, shown: shown.iter().copied().collect(), unsure: unsure.iter().map(|i| (*i, super::Doubt { since: Some(Instant::now()), came: true })).collect(), ..Default::default() };
        let (ours, theirs) = (told(here.region.id, &[(0, true), (1, false), (2, true), (3, true)], &[]), told(beside.region.id, &[(0, true)], &[]));
        let mut got = super::stops([(&here, (0.0, 0.0), &ours), (&beside, (1000.0, 500.0), &theirs)].into_iter()).to_vec();
        got.sort_by(|a, b| a.0.total_cmp(&b.0));
        assert_eq!(got, [(-950.0, -460.0), (100.0, 40.0), (400.0, 40.0)]);
        assert!(super::stops(std::iter::once((&here, (0.0, 0.0), &theirs))).is_empty());
        // one not told for sure yet, and one of a kind told not to be shown
        let xs = |shown: &[(usize, bool)], unsure: &[usize]| {
            let mut x: Vec<f64> = super::stops(std::iter::once((&here, (0.0, 0.0), &told(here.region.id, shown, unsure)))).iter().map(|s| s.0).collect();
            x.sort_by(f64::total_cmp);
            x
        };
        assert_eq!(xs(&[(0, false), (1, false), (3, true)], &[1, 4]), [200.0, 400.0, 500.0]);
        assert_eq!(xs(&[(0, false), (1, false), (2, false), (3, false)], &[4]), [] as [f64; 0]);
        // one told to have none at the zoom before is none until the game's icon is seen there
        let mut was = told(here.region.id, &[(0, false), (1, true)], &[0]);
        was.unsure.values_mut().for_each(|d| d.came = false);
        assert_eq!(**super::stops(std::iter::once((&here, (0.0, 0.0), &was))), [(200.0, 40.0)]);
    }

    /// What of a look's picture is under the game's interface: filled in box by box, the same as asked of each of its pixels.
    #[test]
    fn the_interface_filled_in_is_as_asked_pixel_by_pixel() {
        for (size, half) in [((3840usize, 2160usize), (480usize, 270usize)), ((1920, 1080), (480, 270)), ((2560, 1080), (480, 202)), ((3440, 1440), (480, 201)), ((1366, 768), (480, 270)), ((300, 200), (300, 200))] {
            let per = size.0 as f64 / half.0 as f64;
            let one_by_one: Vec<bool> = (0..half.0 * half.1).map(|i| covered((((i % half.0) as f64 + 0.5) * per, ((i / half.0) as f64 + 0.5) * per), size)).collect();
            assert!(one_by_one.iter().any(|v| *v) && one_by_one.iter().any(|v| !*v), "{size:?}");
            assert!(covered_all(half, per, size) == one_by_one, "{size:?}");
        }
    }

    /// Eight chests with the game's icon and nine without: not a kind it nearly always has, neither at the first look, which doubts the
    /// nine, nor as the map is zoomed out, which puts them in doubt again.
    #[test]
    fn those_in_doubt_do_not_make_a_kind_usual() {
        let (k, t0) = (keys(4000, 3000), Instant::now());
        let here = &crate::world::REGIONS[0];
        let (near, far) = (View { by: 0.626, at: (900.0, 700.0) }, View { by: 1.0 / here.wheel_zooms().least, at: (0.0, 0.0) });
        let place = |i: usize| near.to_art((200.0 + 90.0 * i as f64, 400.0 + 200.0 * (i % 2) as f64));
        let pins = (0..40).map(|i| {
            let p = if i < 17 { place(i) } else { (2500.0 + 30.0 * i as f64, 300.0) };
            crate::world::Pin { x: p.0 as f32, y: p.1 as f32, layer: "items".into(), icon: 0, kind: 0, key: format!("chest:treasure@{i}"), respawn: None, check: None, height: None, badge: None, rematch: 0, when: vec![] }
        }).collect();
        let world = World::of(here, pins, vec![crate::world::Kind { id: "chest".into(), name: "chest".into(), layer: "items".into() }]);
        let shot = |v: View| {
            let mut m = picture(v, (1920, 1080));
            for i in 0..8 {
                let q = v.to_screen(place(i));
                let (x, y) = (q.0 as usize, q.1 as usize);
                for py in y - 18..y + 18 {
                    m.data[py * 1920 + x - 18..py * 1920 + x + 18].fill(252);
                }
            }
            m
        };
        let (mut icons, mut free) = (Icons::default(), Arc::default());
        let closer = View { by: near.by * 1.05, at: (900.0 - 0.05 * near.by * 960.0, 700.0 - 0.05 * near.by * 540.0) };
        for (ms, v, m) in [(0, near, shot(near)), (300, near, shot(near)), (600, near, shot(near)), (700, closer, shot(closer)), (800, far, picture(far, (1920, 1080)))] {
            (icons, free) = icons.after(here.id, &world, &Picture::of(&m), &k, v, &free, false, Ours::Never, t0 + Duration::from_millis(ms), None);
            assert!(!icons.usual.iter().any(|u| u.2), "{ms} ms: {:?}", icons.usual);
            assert!(ms != 300 || icons.usual.len() == 1, "told by then");
        }
        assert_eq!(icons.step, Some(4));
        assert!(stops_by_step(std::iter::once((&world, (0.0, 0.0), &icons))).iter().all(|s| s.is_empty()));
    }

    /// Zoomed in, the game's map stands at marks it had none of further out, before a look has told of them: at those of a kind it nearly
    /// always has, here or, where that is not known, in another world; not where it was told to have none, nor at any of another kind.
    #[test]
    fn the_marks_a_zoom_in_brings() {
        let (k, t0) = (keys(4000, 3000), Instant::now());
        let (near, far) = (View { by: 0.626, at: (900.0, 700.0) }, View { by: 1.0 / crate::world::REGIONS[0].wheel_zooms().least, at: (0.0, 0.0) });
        let kinds = || ["chest", "flower"].map(|id| crate::world::Kind { id: id.into(), name: id.into(), layer: "items".into() }).to_vec();
        let (here, there) = (&crate::world::REGIONS[0], &crate::world::REGIONS[1]);
        assert_eq!([near, far].map(|v| here.step(1.0 / v.by, None)), [1, 4]);
        // (nine chests in the picture, one beside it, and one of another kind there)
        let place = |i: usize| (200 + 180 * i, 400 + 200 * (i % 2));
        let pin = |x: f64, y: f64, kind: usize, key: &str| crate::world::Pin { x: x as f32, y: y as f32, layer: "items".into(), icon: 0, kind, key: key.into(), respawn: None, check: None, height: None, badge: None, rematch: 0, when: vec![] };
        let on = |i: usize| near.to_art((place(i).0 as f64, place(i).1 as f64));
        let mut pins: Vec<_> = (0..9).map(|i| pin(on(i).0, on(i).1, 0, &format!("chest:treasure@{i}"))).collect();
        pins.extend([pin(3000.0, 700.0, 0, "chest:treasure@out"), pin(3000.0, 900.0, 1, "current-poi-10505@out")]);
        let world = World::of(here, pins, kinds());
        let beside = World::of(there, vec![pin(500.0, 500.0, 0, "chest:treasure@beside"), pin(700.0, 500.0, 1, "current-poi-10505@beside")], kinds());
        let stops = |icons: &Icons| {
            let other = Icons { world: there.id, step: icons.step, ..Icons::default() };
            stops_by_step([(&world, (0.0, 0.0), icons), (&beside, (0.0, 0.0), &other)].into_iter()).map(|s| { let mut s: Vec<_> = s.iter().map(|p| (p.0.round() as i32, p.1.round() as i32)).collect(); s.sort(); s })
        };
        let whole = |i: usize| { let p = on(i); (p.0.round() as i32, p.1.round() as i32) };
        for (has, usual) in [(8, true), (6, false)] {
            let mut m = picture(near, (1920, 1080));
            for (x, y) in (0..has).map(place) {
                for py in y - 18..y + 18 {
                    m.data[py * 1920 + x - 18..py * 1920 + x + 18].fill(252);
                }
            }
            let mut icons = Icons::default();
            for ms in [0, 300, 600] {
                (icons, _) = icons.after(here.id, &world, &Picture::of(&m), &k, near, &Arc::default(), false, Ours::Never, t0 + Duration::from_millis(ms), None);
            }
            assert_eq!(icons.usual, [(here.id, "chest".to_string(), usual)]);
            assert_eq!(stops(&icons)[0], (0..has).map(whole).collect::<Vec<_>>(), "at that zoom those told, and no more");
            (icons, _) = icons.after(here.id, &world, &Picture::of(&picture(far, (1920, 1080))), &k, far, &Arc::default(), false, Ours::Never, t0 + Duration::from_millis(900), None);
            let mut soon: Vec<_> = if usual { (0..has).map(whole).chain([(3000, 700), (500, 500)]).collect() } else { vec![] };
            soon.sort();
            assert_eq!((icons.step, stops(&icons)), (Some(4), [soon, vec![], vec![], vec![]]), "{has} of nine");
        }
    }

    /// At a zoom the game has no marks of a sort, by its files: ours are on such pins as soon as they come in and stay on them, and none
    /// is one of its marks, whatever a picture says; but under a mark it does have there none is drawn. Its teleports are marks before
    /// they come in, until a place is told to have none.
    #[test]
    fn the_games_files_say_which_marks_it_has_at_a_zoom() {
        let k = keys(4000, 3000);
        // (at 1080p: the third step of four)
        let view = View { by: 1.2, at: (900.0, 700.0) };
        let pin = |x: f64, y: f64, kind: usize, key: &str| crate::world::Pin { x: (view.at.0 + view.by * x) as f32, y: (view.at.1 + view.by * y) as f32, layer: "items".into(), icon: 0, kind, key: key.into(), respawn: None, check: None, height: None, badge: None, rematch: 0, when: vec![] };
        let world = World::of(&crate::world::REGIONS[0], vec![pin(600.0, 400.0, 0, "chest:treasure@icon"), pin(900.0, 600.0, 0, "chest:treasure@bare"), pin(5000.0, 400.0, 0, "chest:treasure@out"),
            pin(1200.0, 700.0, 1, "current-poi-10406@none"), pin(4000.0, 700.0, 1, "current-poi-10406@out"), pin(1500.0, 400.0, 2, "current-poi-10305@bare"), pin(4000.0, 900.0, 2, "current-poi-10305@out"),
            pin(1300.0, 300.0, 1, "current-poi-10406@icon"), pin(1312.0, 304.0, 0, "chest:treasure@under"), pin(1330.0, 300.0, 0, "chest:treasure@beside"), pin(4010.0, 700.0, 0, "chest:treasure@under, out")], vec![]);
        let mut m = picture(view, (1920, 1080));
        for (x, y) in [(600, 400), (1300, 300)] {
            for py in y - 18..y + 18 {
                m.data[py * 1920 + x - 18..py * 1920 + x + 18].fill(252);
            }
        }
        let t0 = Instant::now();
        let (mut icons, mut free, mut got) = (Icons::default(), Arc::<HashSet<usize>>::default(), vec![]);
        for (ms, moving) in [(0, true), (130, false), (260, false), (390, true)] {
            (icons, free) = icons.after(world.region.id, &world, &Picture::of(&m), &k, view, &free, moving, Ours::Never, t0 + Duration::from_millis(ms), None);
            // (the chests: the one a picture has an icon over, a bare one, one that comes in later, and one beside a teleport's icon. Not
            // those under a teleport's, seen or still to come in)
            let chests: Vec<usize> = (0..world.pins.len()).filter(|i| world.pins[*i].kind == 0 && free.contains(i)).collect();
            assert_eq!(chests, [0, 1, 2, 9], "after {ms} ms");
            let stops = super::stops(std::iter::once((&world, (0.0, 0.0), &icons)));
            let mut is: Vec<usize> = (0..world.pins.len()).filter(|i| stops.contains(&(f64::from(world.pins[*i].x), f64::from(world.pins[*i].y)))).collect();
            is.sort();
            assert_eq!(is.len(), stops.len(), "each once");
            got.push(is);
        }
        assert_eq!(icons.step, Some(3));
        assert!(free.contains(&3) && !free.contains(&4) && !free.contains(&6) && !free.contains(&7), "{free:?}");
        assert_eq!(got, [vec![3, 4, 5, 7], vec![3, 4, 5, 7], vec![4, 7], vec![4, 7]], "the teleport and the temple in the picture until they are told to have none");
        // (a first look at a map still on its way out took bare ground for an icon the game does have there; the next one, as near as makes
        // no other zoom, is all the way out, where it has none)
        let ui = 1.0;
        let least = 1.0 / (crate::world::REGIONS[0].wheel_zooms().least * ui);
        let at = |by: f64| View { by, at: (1500.0 - by * 960.0, 1300.0 - by * 540.0) };
        let (soon, there) = (at(least / 1.0045), at(least));
        let p = |x: f32, y: f32, key: &str| crate::world::Pin { x, y, key: key.into(), ..world.pins[0].clone() };
        let world = World::of(&crate::world::REGIONS[0], vec![p(1500.0, 1300.0, "current-poi-10305@a"), p(1200.0, 1000.0, "current-poi-10305@b")], vec![]);
        let shot = |v: View| { let mut m = picture(v, (1920, 1080)); for py in 522..558 { m.data[py * 1920 + 942..py * 1920 + 978].fill(252); } m };
        assert_eq!([soon, there].map(|v| world.region.step(1.0 / v.by, None)), [3, 4]);
        let (icons, _) = Icons::default().after(world.region.id, &world, &Picture::of(&shot(soon)), &k, soon, &Arc::default(), false, Ours::Never, t0, None);
        assert_eq!((icons.step, icons.shown.get(&0)), (Some(3), Some(&true)));
        assert!(super::stops(std::iter::once((&world, (0.0, 0.0), &icons))).contains(&(1500.0, 1300.0)));
        let (icons, free) = icons.after(world.region.id, &world, &Picture::of(&shot(there)), &k, there, &Arc::default(), false, Ours::Never, t0 + Duration::from_millis(100), None);
        assert!(icons.step == Some(4) && free.contains(&0) && free.contains(&1) && super::stops(std::iter::once((&world, (0.0, 0.0), &icons))).is_empty());
        let (icons, _) = icons.after(world.region.id, &world, &Picture::of(&shot(soon)), &k, soon, &free, false, Ours::Never, t0 + Duration::from_millis(200), None);
        assert_eq!(icons.step, Some(3), "and in again a little: it has them again");
    }

    /// Our pins of a sort the game has no mark for at this zoom are free before any is drawn, and are in the next picture then, which
    /// tells nothing of them: they stay, at another zoom too. (They all went off and came back, twice and more as the map opened, for
    /// everybody whose pins are in the pictures.) None is drawn over the player's arrow.
    #[test]
    fn pins_drawn_stay_though_the_next_picture_has_them() {
        let k = keys(4000, 3000);
        let view = View { by: 1.2, at: (900.0, 700.0) };
        let zoomed = View { by: 1.15, at: (view.at.0 + 0.05 * 960.0, view.at.1 + 0.05 * 540.0) };
        let places: Vec<(f64, f64)> = (0..40).map(|i| (300.0 + 170.0 * f64::from(i % 8), 250.0 + 120.0 * f64::from(i / 8))).collect();
        let pin = |(x, y): (f64, f64)| crate::world::Pin { x: (view.at.0 + view.by * x) as f32, y: (view.at.1 + view.by * y) as f32, layer: "chests".into(), icon: 0, kind: 0, key: "chest:treasure@a".into(), respawn: None, check: None, height: None, badge: None, rematch: 0, when: vec![] };
        let world = World::of(&crate::world::REGIONS[0], places.iter().map(|p| pin(*p)).collect(), vec![]);
        let id = world.region.id;
        let shot = |v: View, drawn: bool| {
            let pic = Picture::of(&picture(v, (1920, 1080)));
            let ours: Vec<(f32, f32)> = if drawn { world.pins.iter().map(|p| v.to_screen((f64::from(p.x), f64::from(p.y)))).map(|q| (q.0 as f32, q.1 as f32)).collect() } else { vec![] };
            pic.without(&ours, 26.0)
        };
        let t0 = Instant::now();
        for first in [1u32, 2] {
            for moving in [false, true] {
                let (mut icons, mut free) = (Icons::default(), Arc::<HashSet<usize>>::default());
                for look in 0..10u32 {
                    let (v, drawn) = (if look < 7 { view } else { zoomed }, look >= first);
                    (icons, free) = icons.after(id, &world, &shot(v, drawn), &k, v, &free, moving, if drawn { Ours::Here } else { Ours::NotYet }, t0 + Duration::from_millis(60) * look, None);
                    assert_eq!(free.len(), 40, "look {look}, {first} before the pins were up, moving: {moving}");
                }
            }
        }
        // (the arrow over the tenth of them; and where nothing is known of the player)
        let arrow = Some((f64::from(world.pins[9].x) + 6.0, f64::from(world.pins[9].y) - 5.0));
        for (arrow, all) in [(arrow, 39), (None, 40)] {
            let (_, free) = Icons::default().after(id, &world, &shot(view, false), &k, view, &Arc::default(), false, Ours::Never, t0, arrow);
            assert!(free.len() == all && free.contains(&9) == arrow.is_none(), "{} free", free.len());
        }
    }

    /// But none of ours stays over an icon of the game's: not at a teleport that comes into the picture with it, nor as the map is zoomed out
    /// until it lies under one, nor where the game marks some of a sort after three it does not. (They did: once drawn there, our pin was
    /// left out of every picture, and nothing said otherwise.)
    #[test]
    fn no_pin_stays_over_an_icon_of_the_games() {
        let k = keys(4000, 3000);
        let pin = |v: View, x: f64, y: f64, kind: usize, key: &str| crate::world::Pin { x: (v.at.0 + v.by * x) as f32, y: (v.at.1 + v.by * y) as f32, layer: "items".into(), icon: 0, kind, key: key.into(), respawn: None, check: None, height: None, badge: None, rematch: 0, when: vec![] };
        // the looks one after the other, what was drawn after one being in the next picture: how many looks in a row, at most, one of `near` was
        // free with an icon of the game's (`game`) under it, and how many marks the map is taken to stop at in the end
        let over = |pins: Vec<crate::world::Pin>, views: &[View], game: &[usize], near: &[usize]| {
            let world = World::of(&crate::world::REGIONS[0], pins, vec![]);
            let (mut icons, mut free, mut was) = (Icons::default(), Arc::<HashSet<usize>>::default(), None::<View>);
            let (mut most, mut now, t0) = (0, 0, Instant::now());
            for (n, v) in views.iter().enumerate() {
                let place = |i: usize| v.to_screen((f64::from(world.pins[i].x), f64::from(world.pins[i].y)));
                let inside = |q: &(f64, f64)| q.0 > -14.0 && q.1 > -14.0 && q.0 < 1934.0 && q.1 < 1094.0;
                let mut m = picture(*v, (1920, 1080));
                for (x, y) in game.iter().map(|i| place(*i)).filter(inside) {
                    for row in (y as i64 - 18).max(0)..(y as i64 + 18).min(1080) {
                        let at = |x: i64| (row * 1920 + x.clamp(0, 1920)) as usize;
                        m.data[at(x as i64 - 18)..at(x as i64 + 18)].fill(252);
                    }
                }
                let ours: Vec<(f32, f32)> = free.iter().map(|i| place(*i)).filter(inside).map(|q| (q.0 as f32, q.1 as f32)).collect();
                let moving = was.is_some_and(|w| w.by == v.by && w.at != v.at);
                let which = if ours.is_empty() { Ours::NotYet } else { Ours::Here };
                (icons, free) = icons.after(world.region.id, &world, &Picture::of(&m).without(&ours, 19.8), &k, *v, &free, moving, which, t0 + Duration::from_millis(60 * n as u64), None);
                now = if near.iter().any(|i| free.contains(i) && inside(&place(*i))) { now + 1 } else { 0 };
                (most, was) = (most.max(now), Some(*v));
            }
            (most, super::stops(std::iter::once((&world, (0.0, 0.0), &icons))).len())
        };
        let pushed = |v: View, looks: usize, stands: usize| (0..looks + stands).map(|i| View { by: v.by, at: (v.at.0 + v.by * 60.0 * i.min(looks) as f64, v.at.1) }).collect::<Vec<_>>();
        let a = View { by: 1.2, at: (300.0, 700.0) };
        let there = vec![pin(a, 700.0, 500.0, 0, "chest:treasure@plain"), pin(a, 900.0, 700.0, 3, "source:x@plain"), pin(a, 2300.0, 500.0, 1, "current-poi-10406@t"), pin(a, 2306.0, 503.0, 0, "chest:treasure@at"), pin(a, 2297.0, 497.0, 3, "source:x@at")];
        let teleport = over(there, &pushed(a, 9, 5), &[2], &[3, 4]);
        let (near, least) = (View { by: 1.0, at: (1000.0, 700.0) }, 1.0 / crate::world::REGIONS[0].wheel_zooms().least);
        let far = View { by: least, at: (near.at.0 + 960.0 * (1.0 - least), near.at.1 + 540.0 * (1.0 - least)) };
        let there = vec![pin(near, 700.0, 500.0, 0, "chest:treasure@plain"), pin(near, 960.0, 540.0, 1, "current-poi-10406@t"), pin(near, 978.0, 540.0, 0, "chest:treasure@at")];
        let zoomed = over(there, &[vec![near; 1], vec![far; 6]].concat(), &[1], &[2]);
        // (and beside it there, on both sides, a little further off than what lies over it)
        let there = vec![pin(far, 700.0, 500.0, 0, "chest:treasure@plain"), pin(far, 960.0, 540.0, 1, "current-poi-10406@t"), pin(far, 982.0, 540.0, 0, "chest:treasure@right"), pin(far, 937.0, 540.0, 0, "chest:treasure@left")];
        let beside = over(there, &[vec![near; 2], vec![far; 6]].concat(), &[1], &[]);
        let c = View { by: 0.65, at: (300.0, 700.0) };
        let there = (0..6).map(|i| pin(c, if i < 3 { 600.0 + 200.0 * f64::from(i) } else { 1750.0 + 150.0 * f64::from(i) }, 500.0, 0, "chest:treasure@a")).collect();
        let chests = over(there, &pushed(c, 12, 5), &[3, 4, 5], &[3, 4, 5]);
        println!("looks in a row over the game's icon, and its marks: at a teleport {teleport:?}, zoomed out {zoomed:?}, beside it {beside:?}, chests {chests:?}");
        assert_eq!([teleport, zoomed, beside, chests], [(0, 1), (0, 1), (0, 1), (0, 3)]);
    }

    /// Our own pin drawn over a place hides whether the game's icon comes on there: it stays as it was told, and counts as one of the
    /// game's marks no longer than any other in doubt (it did for good, and the pins stopped at each of them). Nor does another zoom
    /// make marks of the places that had none.
    #[test]
    fn a_doubt_does_not_last() {
        let k = keys(4000, 3000);
        let view = View { by: 1.2, at: (900.0, 700.0) };
        let pin = |x: f64, y: f64| crate::world::Pin { x: (view.at.0 + view.by * x) as f32, y: (view.at.1 + view.by * y) as f32, layer: "items".into(), icon: 0, kind: 0, key: "current-poi-10305@a".into(), respawn: None, check: None, height: None, badge: None, rematch: 0, when: vec![] };
        let world = World::of(&crate::world::REGIONS[0], vec![pin(700.0, 800.0)], vec![]);
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        let stops = |icons: &Icons| super::stops(std::iter::once((&world, (0.0, 0.0), &Icons { world: world.region.id, ..icons.clone() }))).len();
        let bare = |v: View| Picture::of(&picture(v, (1920, 1080)));
        let (icons, free) = Icons::default().after("a", &world, &bare(view), &k, view, &Arc::default(), false, Ours::Here, at(0), None);
        assert!(free.contains(&0) && stops(&icons) == 1 && !icons.due(at(200)) && icons.due(at(250)), "none there, and not for sure yet");
        let ours = || bare(view).without(&[(700.0, 800.0)], 26.0);
        let (icons, free) = icons.after("a", &world, &ours(), &k, view, &free, true, Ours::Here, at(130), None);
        let (icons, free) = icons.after("a", &world, &ours(), &k, view, &free, true, Ours::Here, at(260), None);
        assert!(free.contains(&0) && stops(&icons) == 0 && !icons.due(at(9000)), "under our own pin");
        // (with our pins in no picture)
        let (icons, free) = Icons::default().after("a", &world, &bare(view), &k, view, &Arc::default(), false, Ours::Never, at(0), None);
        let (icons, free) = icons.after("a", &world, &bare(view), &k, view, &free, false, Ours::Never, at(260), None);
        assert!(free.contains(&0) && stops(&icons) == 0 && !icons.due(at(9000)), "none for sure");
        let zoomed = View { by: 1.0, at: (view.at.0 + 0.2 * 960.0, view.at.1 + 0.2 * 540.0) };
        let (icons, free) = icons.after("a", &world, &bare(zoomed), &k, zoomed, &free, false, Ours::Never, at(400), None);
        assert!(free.contains(&0) && stops(&icons) == 0 && icons.due(at(650)), "asked again at another zoom, and no mark meanwhile");
        // (with our pins in the pictures it is asked as if never told, and is no mark either: not after two zooms at once)
        let (icons, free) = Icons::default().after("a", &world, &bare(view), &k, view, &Arc::default(), false, Ours::Here, at(0), None);
        let (icons, free) = icons.after("a", &world, &bare(view), &k, view, &free, false, Ours::Here, at(260), None);
        let between = View { by: 1.1, at: (view.at.0 + 0.1 * 960.0, view.at.1 + 0.1 * 540.0) };
        let hidden = bare(between).without(&[((700.0 - 960.0) * 1.2 / 1.1 + 960.0, (800.0 - 540.0) * 1.2 / 1.1 + 540.0)], 26.0);
        let (icons, free) = icons.after("a", &world, &hidden, &k, between, &free, false, Ours::Here, at(400), None);
        let (icons, free) = icons.after("a", &world, &bare(zoomed), &k, zoomed, &free, false, Ours::Here, at(410), None);
        assert!(free.contains(&0) && icons.unsure.contains_key(&0) && stops(&icons) == 0, "nor with our pins in the pictures");
    }

    /// Zoomed so that a place comes to lie at the picture's very edge, where no look can tell: our pin stays on it. (It went off
    /// until the map was moved.) Asked once it is in the picture whole, and only then in doubt for long.
    #[test]
    fn a_pin_at_the_edge_stays_through_a_zoom() {
        let k = keys(4000, 3000);
        let view = View { by: 1.2, at: (900.0, 700.0) };
        let zoomed = View { by: 1.0, at: (view.at.0 + 0.2 * 960.0, view.at.1 + 0.2 * 540.0) };
        let pin = crate::world::Pin { x: (zoomed.at.0 + 800.0) as f32, y: (zoomed.at.1 + 5.0) as f32, layer: "items".into(), icon: 0, kind: 0, key: "current-poi-10305@a".into(), respawn: None, check: None, height: None, badge: None, rematch: 0, when: vec![] };
        let world = World::of(&crate::world::REGIONS[0], vec![pin], vec![]);
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        let stops = |icons: &Icons| super::stops(std::iter::once((&world, (0.0, 0.0), &Icons { world: world.region.id, ..icons.clone() }))).len();
        let (mut icons, mut free) = (Icons::default(), Arc::<HashSet<usize>>::default());
        // (when, the view, whether the map moves)
        let lower = View { by: 1.0, at: (zoomed.at.0, zoomed.at.1 - 100.0) };
        let mut got = vec![];
        for (ms, v, moving) in [(0, view, false), (260, view, false), (400, zoomed, false), (900, zoomed, false), (1000, lower, true), (1130, lower, true), (1260, lower, true)] {
            (icons, free) = icons.after("a", &world, &Picture::of(&picture(v, (1920, 1080))), &k, v, &free, moving, Ours::Never, at(ms), None);
            got.push((free.contains(&0), stops(&icons), icons.due(at(ms + 300))));
        }
        assert_eq!(got, [(true, 1, true), (true, 0, false), (true, 0, false), (true, 0, false), (true, 1, true), (true, 1, true), (true, 0, false)]);
    }

    /// Asked of a few pins only the part of the picture about them is read: each alone is told as all of them at once.
    #[test]
    fn a_part_of_the_picture_tells_the_same() {
        let k = keys(4000, 3000);
        let view = View { by: 1.2, at: (900.0, 700.0) };
        let mut m = picture(view, (1920, 1080));
        // (something of the game's on every other one: 34 pixels across)
        let places: Vec<(f64, f64)> = (0..60).map(|i| (f64::from(i * 397 % 1960) - 20.0, f64::from(i * 211 % 1100) - 10.0)).chain([(1918.0, 1078.0), (0.0, 0.0), (1919.9, 3.0)]).collect();
        for p in places.iter().step_by(2) {
            for y in (p.1 as i64 - 17).max(0)..(p.1 as i64 + 17).min(1080) {
                for x in (p.0 as i64 - 17).max(0)..(p.0 as i64 + 17).min(1920) {
                    m.data[y as usize * 1920 + x as usize] = 252;
                }
            }
        }
        let pic = Picture::of(&m).without(&[(700.0, 500.0), (60.0, 800.0)], 60.0);
        let pins: Vec<_> = places.iter().enumerate().map(|(i, p)| (i, *p, i % 3 != 0, [None, Some(true), Some(false)][i % 3])).collect();
        let all = shown_by_game(&pic, &k, view, &pins);
        let each: Vec<_> = pins.iter().flat_map(|p| shown_by_game(&pic, &k, view, std::slice::from_ref(p))).collect();
        assert_eq!(all, each);
        let told = |s: Option<bool>| all.iter().filter(|a| a.1 == s).count();
        assert!(told(Some(true)) > 10 && told(Some(false)) > 10 && told(None) > 3, "{} {} {}", told(Some(true)), told(Some(false)), told(None));
    }

    /// A place seen for one look at the picture's edge comes in anew when it is back much later: its icon comes on late then too.
    #[test]
    fn a_place_back_in_the_picture_is_asked_anew() {
        let k = keys(4000, 3000);
        let view = View { by: 1.2, at: (900.0, 700.0) };
        let pin = |x: f64, y: f64| crate::world::Pin { x: (view.at.0 + view.by * x) as f32, y: (view.at.1 + view.by * y) as f32, layer: "items".into(), icon: 0, kind: 0, key: "current-poi-10305@a".into(), respawn: None, check: None, height: None, badge: None, rematch: 0, when: vec![] };
        let world = World::of(&crate::world::REGIONS[0], vec![pin(600.0, 1060.0)], vec![]);
        let (t0, mut icons, mut free, mut got) = (Instant::now(), Icons::default(), Arc::<HashSet<usize>>::default(), vec![]);
        // (when, how far down the map has gone since: the place is out of the picture then, and the icon on it from the fourth look on)
        for (ms, down, icon) in [(0u64, 0usize, false), (130, 100, false), (1000, 0, false), (1130, 0, true), (1260, 0, true)] {
            let v = View { by: view.by, at: (view.at.0, view.at.1 - view.by * down as f64) };
            let mut m = picture(v, (1920, 1080));
            if icon {
                for py in 1042..1078 {
                    for px in 582..618 {
                        m.data[py * 1920 + px] = 252;
                    }
                }
            }
            (icons, free) = icons.after("a", &world, &Picture::of(&m), &k, v, &free, ms > 0, Ours::Never, t0 + Duration::from_millis(ms), None);
            got.push((free.contains(&0), icons.unsure.contains_key(&0)));
        }
        assert_eq!(got, [(true, true), (false, false), (true, true), (true, true), (false, false)], "in doubt again as it is back, and then told");
    }

    /// A part of the picture the app made half or a quarter as large lies where it was asked for, less what does not go into it.
    #[test]
    fn a_smaller_part_lies_where_it_was_asked_for() {
        assert_eq!(super::glanced_part((1152, 648, 1536, 864), (1536, 864)), ((1152.0, 648.0), (1536, 864)));
        assert_eq!(super::glanced_part((576, 324, 768, 432), (384, 216)), ((576.0, 324.0), (768, 432)));
        assert_eq!(super::glanced_part((1151, 647, 1538, 867), (384, 216)), ((1151.0, 647.0), (1536, 864)));
    }

    /// The game's icon comes on a moment after its place has come into the picture of a map that moves: it is told all the
    /// same, and until it is sure that there is none the place counts as one of the game's marks.
    #[test]
    fn an_icon_that_comes_on_late_is_told() {
        let k = keys(4000, 3000);
        let view = View { by: 1.2, at: (900.0, 700.0) };
        let pin = |x: f64, y: f64| crate::world::Pin { x: (view.at.0 + view.by * x) as f32, y: (view.at.1 + view.by * y) as f32, layer: "items".into(), icon: 0, kind: 0, key: "current-poi-10305@a".into(), respawn: None, check: None, height: None, badge: None, rematch: 0, when: vec![] };
        let world = World::of(&crate::world::REGIONS[0], vec![pin(600.0, 1060.0), pin(1100.0, 1060.0)], vec![]);
        let (t0, mut icons, mut free, mut got) = (Instant::now(), Icons::default(), Arc::<HashSet<usize>>::default(), vec![]);
        // the map goes up by 90 px between looks 70 ms apart, and the first icon is on it from the second look on
        for look in 0..6u32 {
            let v = View { by: view.by, at: (view.at.0, view.at.1 + view.by * 90.0 * f64::from(look)) };
            let mut m = picture(v, (1920, 1080));
            if look > 0 {
                let y = 1060 - 90 * look as usize;
                for py in y - 18..(y + 18).min(1080) {
                    for px in 582..618 {
                        m.data[py * 1920 + px] = 252;
                    }
                }
            }
            (icons, free) = icons.after("a", &world, &Picture::of(&m), &k, v, &free, look > 0, Ours::Never, t0 + Duration::from_millis(70) * look, None);
            icons.world = world.region.id;
            let stops = super::stops(std::iter::once((&world, (0.0, 0.0), &icons)));
            icons.world = "a";
            got.push((free.contains(&0), free.contains(&1), [0, 1].map(|i| stops.iter().any(|s| *s == (f64::from(world.pins[i].x), f64::from(world.pins[i].y))))));
        }
        let ours: Vec<_> = got.iter().map(|g| (g.0, g.1)).collect();
        assert_eq!(ours, [(true, true), (true, true), (false, true), (false, true), (false, true), (false, true)], "ours until two looks had the game's there");
        let marks: Vec<_> = got.iter().map(|g| g.2).collect();
        assert_eq!(marks, [[true, true], [true, true], [true, true], [true, true], [true, false], [true, false]], "none there for sure after a quarter of a second");
    }

    /// What was told holds while we draw over it and cannot see; another zoom forgets it all (the game shows other
    /// icons there); a pin no picture could tell is drawn after three.
    #[test]
    fn pins_are_freed_as_the_pictures_tell() {
        let k = keys(4000, 3000);
        let view = View { by: 1.2, at: (900.0, 700.0) };
        let pin = |x: f64, y: f64, key: &str| crate::world::Pin { x: (view.at.0 + view.by * x) as f32, y: (view.at.1 + view.by * y) as f32, layer: "items".into(), icon: 0, kind: 0, key: key.into(), respawn: None, check: None, height: None, badge: None, rematch: 0, when: vec![] };
        let mut world = World::of(&crate::world::REGIONS[0], vec![pin(600.0, 400.0, "current-poi-10305@a"), pin(1500.0, 700.0, "source:hollow_stump@b"), pin(700.0, 800.0, "current-poi-10305@c")], vec![]);
        world.pins.push(pin(5000.0, 400.0, "current-poi-10305@off the picture"));
        let mut m = picture(view, (1920, 1080));
        for py in 382..418 {
            for px in 582..618 {
                m.data[py * 1920 + px] = 252;
            }
        }
        let bare = Picture::of(&m);
        let (icons, free) = Icons::default().after("a", &world, &bare, &k, view, &Arc::default(), false, Ours::Here, Instant::now(), None);
        assert_eq!(*free, HashSet::from([1, 2]), "the chest under the game's icon is left to it");
        // we draw the two: they cannot be told any more, and stay; the icon goes: the chest is ours too
        let ours = [(1500.0, 700.0), (700.0, 800.0)];
        let (icons, once) = icons.after("a", &world, &Picture::of(&picture(view, (1920, 1080))).without(&ours, 26.0), &k, view, &free, false, Ours::Here, Instant::now(), None);
        assert_eq!(*once, HashSet::from([1, 2]), "one picture that says otherwise is not enough");
        let (icons, free) = icons.after("a", &world, &Picture::of(&picture(view, (1920, 1080))).without(&ours, 26.0), &k, view, &once, false, Ours::Here, Instant::now(), None);
        assert_eq!(*free, HashSet::from([0, 1, 2]));
        // another zoom: all asked anew, those under our pins not told until three pictures could not
        let zoomed = View { by: 1.0, at: (view.at.0 + 0.2 * 960.0, view.at.1 + 0.2 * 540.0) };
        let covering: Vec<(f32, f32)> = world.pins.iter().map(|p| zoomed.to_screen((f64::from(p.x), f64::from(p.y)))).map(|q| (q.0 as f32, q.1 as f32)).collect();
        let pic = || Picture::of(&picture(zoomed, (1920, 1080))).without(&covering[1..2], 26.0);
        let (icons, free) = icons.after("a", &world, &pic(), &k, zoomed, &free, false, Ours::Here, Instant::now(), None);
        assert_eq!(*free, HashSet::from([0, 2]), "the one under our pin waits");
        let (icons, _) = icons.after("a", &world, &pic(), &k, zoomed, &free, false, Ours::Here, Instant::now(), None);
        let (_, free) = icons.after("a", &world, &pic(), &k, zoomed, &free, false, Ours::Here, Instant::now(), None);
        assert_eq!(*free, HashSet::from([0, 1, 2]), "drawn after three pictures that could not tell");
        // the map dragged so that the last lies at the picture's very edge: not told from half of it, whatever is seen
        // there; and with our pins in no picture it is drawn all the same, but for a kind the game has marks for
        let q = view.to_screen((f64::from(world.pins[2].x), f64::from(world.pins[2].y)));
        let edge = View { by: view.by, at: (view.at.0 + (q.0 - 3.0) * view.by, view.at.1) };
        let at_edge = Picture::of(&picture(edge, (1920, 1080)));
        let (seen, free) = Icons::default().after("a", &world, &at_edge, &k, edge, &Arc::default(), false, Ours::Here, Instant::now(), None);
        assert!(!seen.shown.contains_key(&2) && !free.contains(&2));
        let (_, free) = Icons::default().after("a", &world, &at_edge, &k, edge, &Arc::default(), false, Ours::Never, Instant::now(), None);
        assert_eq!(free.contains(&2), !world.pins[2].marked());
    }

    /// A picture changed in a few squares is little changed; one changed in a quarter of them or more, or not told
    /// from another at all, is not.
    #[test]
    fn a_picture_is_little_changed_in_fewer_than_a_quarter_of_its_squares() {
        let squares = |n: usize| (0..144).map(|i| i < n).collect::<Vec<bool>>();
        assert!(little(&squares(0)) && little(&squares(10)) && little(&squares(35)));
        assert!(!little(&squares(36)) && !little(&squares(144)) && !little(&[]));
    }

    /// The owner's standard (23 Dec 2026): nothing takes longer than half a second to load, and as near to at once as
    /// can be. A map just come up is found all over its art, with a dark window of another program over a corner of it,
    /// while another art is asked too: 40 to 130 ms on the owner's PC.
    #[test]
    fn a_map_is_found_all_over_the_art_well_within_half_a_second() {
        let k = [keys(4000, 3000).ready_for((1920, 1080)), keys(4000, 3000).ready_for((1920, 1080))];
        for v in [View { by: 0.7, at: (900.0, 700.0) }, View { by: 1.1, at: (1300.0, 500.0) }] {
            let mut m = picture(v, (1920, 1080));
            for y in 40..520 {
                m.data[y * 1920 + 1500..y * 1920 + 1900].fill(30);
            }
            let pic = Picture::sized(&m, (1920, 1080));
            // (the best of a few, spread over some seconds: the other tests run beside it, on every core)
            let mut best = Duration::MAX;
            for n in 0..15 {
            std::thread::sleep(Duration::from_millis(if n == 0 { 0 } else { 300 }));
            let t = Instant::now();
            let got = std::thread::scope(|s| k.each_ref().map(|k| { let pic = &pic; s.spawn(move || by_sweep(pic, k, &AtomicBool::new(false))) }).map(|h| h.join().unwrap()));
            let took = t.elapsed();
            let got = got[0].as_ref().expect("found").view;
            let q = got.to_screen(v.to_art((960.0, 540.0)));
            assert!((q.0 - 960.0).hypot(q.1 - 540.0) < 3.0 && (got.by / v.by - 1.0).abs() < 0.003, "{got:?} for {v:?}");
            best = best.min(took);
            if best < Duration::from_millis(500) {
                break;
            }
            }
            println!("found in {best:.0?}");
            assert!(best < Duration::from_millis(500), "{best:?}");
        }
    }

    #[test]
    fn looks_that_find_nothing_come_less_and_less_often() {
        assert_eq!(wait_after(1), SOON);
        assert_eq!(wait_after(2), SOON * 2);
        assert_eq!(wait_after(4), SOON * 8);
        assert!(wait_after(6) < SELDOM && wait_after(8) == SELDOM && wait_after(10_000) == SELDOM);
    }

    #[test]
    fn a_view_of_another_place_is_not_taken() {
        let k = keys(4000, 3000);
        // the art somewhere else, and a picture of nothing but its own interface
        let pic = Picture::of(&picture(View { by: 1.2, at: (2200.0, 1500.0) }, (1920, 1080)));
        let (alike, parts) = check(&pic, &k, View { by: 1.2, at: (900.0, 700.0) });
        assert!(parts >= 10 && alike < 0.3, "{alike} of {parts}");
        let got = follow(&pic, &k, View { by: 1.2, at: (300.0, 200.0) }, false);
        assert!(got.is_none(), "{:?}; the windows there: {:?}", got.as_ref().map(|s| (s.view, s.alike, s.parts, s.parted, s.clear)),
            got.as_ref().and_then(|s| slope(&pic, &art_raw(&k, s.view, (pic.half.w, pic.half.h), pic.per()))));
        let plain = Picture::of(&Mat { w: 1920, h: 1080, c: 1, data: vec![40; 1920 * 1080] });
        assert_eq!(check(&plain, &k, View { by: 1.2, at: (900.0, 700.0) }).0, 0.0, "nothing on it: no part alike");
    }

    #[test]
    fn the_interface_is_left_out_on_every_screen() {
        for (w, h) in [(1920, 1080), (3840, 2160), (2560, 1080)] {
            let ui = h as f64 / 1080.0;
            assert!(covered((100.0 * ui, 50.0 * ui), (w, h)), "the title");
            assert!(covered((80.0 * ui, 540.0 * ui), (w, h)), "the zoom bar");
            assert!(covered((300.0 * ui, h as f64 - 80.0 * ui), (w, h)), "the place");
            assert!(covered((w as f64 - 100.0 * ui, h as f64 - 80.0 * ui), (w, h)), "the buttons");
            assert!(!covered((w as f64 / 2.0, h as f64 / 2.0), (w, h)), "the middle");
        }
    }

    #[test]
    fn the_arts_key_points_are_kept_and_read_back_only_for_the_same_art() {
        let art = Mat { w: 400, h: 300, c: 3, data: (0..400 * 300).flat_map(|i| { let g = ground((i % 400) as f64 * 3.0, (i / 400) as f64 * 3.0) as u8; [g, g, g] }).collect() };
        let k = Points::of(&art);
        assert!(k.pts.len() > 100, "{}", k.pts.len());
        let b = k.bytes((400, 300), (7, 9));
        let back = Points::read(&b, (7, 9), (400, 300)).unwrap();
        assert_eq!((back.pts, back.desc), (k.pts.clone(), k.desc.clone()));
        assert!(Points::read(&b, (7, 10), (400, 300)).is_none(), "another art.png");
        assert!(Points::read(&b[..b.len() - 1], (7, 9), (400, 300)).is_none(), "cut short");
        // and the small arts beside them, the same read back as made
        let dir = std::env::temp_dir().join(format!("overworld-arts-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("art.png"), b"the art").unwrap();
        assert!(Keys::load_or_make(&dir, None).is_none());
        let made = Keys::load_or_make(&dir, Some(&art)).unwrap();
        let kept = Keys::load_or_make(&dir, None).unwrap();
        assert_eq!((made.size, &made.small.data, &made.fine.data, &made.colours[1].data), (kept.size, &kept.small.data, &kept.fine.data, &kept.colours[1].data));
        let b = std::fs::read(dir.join("arts.bin")).unwrap();
        std::fs::write(dir.join("arts.bin"), &b[..b.len() - 1]).unwrap();
        assert!(Keys::load_or_make(&dir, None).is_none(), "cut short");
        let _ = std::fs::remove_dir_all(dir);
        let all = k.within(None).len();
        let some = k.within(Some((0.0, 0.0, 100.0, 100.0)));
        assert!(!some.is_empty() && some.len() < all && some.iter().all(|&i| f64::from(k.pts[i as usize].0) < 2.0 * CELL && f64::from(k.pts[i as usize].1) < 2.0 * CELL));
    }

    /// The search all over the art goes as far out as the game's maps do, on a 21:9 window too (it shows a third more
    /// of a map than a 16:9 one): to half a step, as near as a step ever is.
    #[test]
    fn the_sweep_goes_as_far_out_as_the_maps_on_a_21_9_window() {
        // (how wide the arts are, px)
        for (r, art) in crate::world::REGIONS.iter().zip([4256.0, 5120.0, 5120.0]) {
            for (w, h) in [(1920.0, 1080.0), (2560.0, 1080.0), (3440.0, 1440.0), (5120.0, 2160.0)] {
                let across = w * 1080.0 / h / r.wheel_zooms().least / art;
                assert!(across < WIDEST * RUNG.sqrt(), "{} on {w} x {h}: {across:.3} of the art's width", r.name);
            }
        }
    }

    #[test]
    fn the_picture_is_asked_for_as_small_as_a_look_uses_it() {
        assert_eq!([3840, 5120, 2560, 3440, 1920, 1600, 1280].map(shrink), [4, 4, 2, 2, 2, 0, 0]);
        // what comes is the whole game, as it is or evenly smaller, or it is not looked at
        assert!(whole((960, 540), (3840, 2160)) && whole((1920, 1080), (3840, 2160)) && whole((3840, 2160), (3840, 2160)));
        assert!(whole((860, 360), (3440, 1440)) && whole((341, 192), (1366, 768)));
        assert!(!whole((960, 540), (2560, 1440)) && !whole((1920, 1080), (2560, 1080)) && !whole((0, 0), (1920, 1080)));
    }

    /// The picture averaged down four times each way before it comes (as the app's card does it) is the picture a look
    /// made of the whole one itself: the same gray, the same view.
    #[test]
    fn a_picture_that_came_a_quarter_its_size_is_looked_at_as_the_whole_one_was() {
        let k = keys(4000, 3000);
        let truth = View { by: 0.6, at: (900.0, 700.0) };
        let big = picture(truth, (3840, 2160));
        let small = Mat { w: 960, h: 540, c: 1, data: (0..960 * 540).map(|i| {
            let (x, y) = (i % 960 * 4, i / 960 * 4);
            let sum: u32 = (0..16).map(|j| u32::from(big.data[(y + j / 4) * 3840 + x + j % 4])).sum();
            ((sum + 8) / 16) as u8
        }).collect() };
        let (a, b) = (Picture::of(&big), Picture::sized(&small, (3840, 2160)));
        assert_eq!((a.size, a.gray.w, a.gray.h, a.half.w), (b.size, b.gray.w, b.gray.h, b.half.w));
        let off = a.gray.data.iter().zip(&b.gray.data).map(|(x, y)| x.abs_diff(*y)).max().unwrap();
        assert!(off <= 1, "gray off by {off}");
        let had = View { by: 0.6, at: (960.0, 655.0) };
        let (sa, sb) = (follow(&a, &k, had, true).unwrap(), follow(&b, &k, had, true).unwrap());
        // half a pixel of the game at most between them (the gray is rounded once more on the way)
        for q in [(0.0, 0.0), (3840.0, 2160.0)] {
            let (va, vb, t) = (sa.view.to_art(q), sb.view.to_art(q), truth.to_art(q));
            assert!((va.0 - vb.0).hypot(va.1 - vb.1) <= 0.6 * 0.5, "{:?} and {:?}", sa.view, sb.view);
            // and from the truth a pixel at most of the picture a look uses (four of the game's at 4K)
            assert!((vb.0 - t.0).hypot(vb.1 - t.1) <= 0.6 * 4.0, "{truth:?}: {:?}", sb.view);
        }
        assert!((sa.alike - sb.alike).abs() < 0.01 && sb.alike > 0.9, "{sa:?} {sb:?}");
    }

    /// A map that stands, one of its icons blinking: looked at until its view came twice more, then only when it is
    /// dragged, and once a second.
    #[test]
    fn a_map_that_stands_is_not_lined_up_again_until_it_moves() {
        let view = View { by: 1.2, at: (900.0, 700.0) };
        let seen = |v: View| Seen { view: v, followed: true, agree: 0, matched: 0, alike: 1.0, parts: 100, parted: false, clear: 1.0 };
        // the picture at a view, with what a map has and the made-up ground has not (roads and shores: sharp lines),
        // and an icon lit or not in its seventh square across, third down
        let pic = |v: View, lit: bool| {
            let mut m = picture(v, (960, 540));
            for i in 0..960 * 540 {
                let a = v.to_art(((i % 960) as f64 + 0.5, (i / 960) as f64 + 0.5));
                if a.0.rem_euclid(97.0) < 3.0 || a.1.rem_euclid(131.0) < 3.0 {
                    m.data[i] = 30;
                }
            }
            if lit {
                (150..170).flat_map(|y| (380..400).map(move |x| y * 960 + x)).for_each(|i| m.data[i] = 250);
            }
            m
        };
        let t = Instant::now();
        let mut st = Steady::after(None, "a", pic(view, false), &[], &seen(view), t);
        // the icon lights: a look, the same view; again, and from then the icon's square is known to change
        for lit in [true, false] {
            let m = pic(view, lit);
            let touched = st.asks("a", &m, t).expect("looked at until the view came twice more");
            assert_eq!(touched.iter().filter(|c| **c).count(), usize::from(lit), "the icon's square alone");
            st = Steady::after(Some(st), "a", m, &touched, &seen(view), t);
        }
        assert!(st.asks("a", &pic(view, true), t).is_none() && st.asks("a", &pic(view, false), t).is_none(), "the view stands");
        // dragged by a pixel of the picture, by half of one, zoomed: a look
        for (by, dx) in [(1.2, 1.2), (1.2, 0.6), (1.25, 0.0)] {
            let moved = View { by, at: (900.0 + dx, 700.0) };
            assert!(st.asks("a", &pic(moved, false), t).is_some(), "{moved:?} not seen to have moved");
        }
        // once a second all the same; another world's picture always
        assert!(st.asks("a", &pic(view, false), t + STEADY).is_some());
        assert!(st.asks("b", &pic(view, false), t).is_some());
        // a look that gave another view starts anew from its picture
        let moved = View { by: 1.2, at: (912.0, 700.0) };
        let st = Steady::after(Some(st), "a", pic(moved, false), &[], &seen(moved), t);
        assert_eq!(st.view, moved);
        assert!(st.asks("a", &pic(moved, false), t).is_some(), "not steady until its view came again");
        // the map comes in from the dark: its light changes everywhere and it does not move. Nothing is learned from
        // that, and once it is all there it stands as any other does
        let lit = |l: f64| { let mut m = pic(view, false); m.data.iter_mut().for_each(|v| *v = (f64::from(*v) * l) as u8); m };
        let mut st = Steady::after(None, "a", lit(0.2), &[], &seen(view), t);
        for l in [0.35, 0.5, 0.65, 0.8, 1.0, 1.0, 1.0, 1.0] {
            let m = lit(l);
            if let Some(touched) = st.asks("a", &m, t) {
                st = Steady::after(Some(st), "a", m, &touched, &seen(view), t);
            }
        }
        assert!(st.asks("a", &lit(1.0), t).is_none(), "it stands once it is all there");
        // pictures not of one size are changed all over
        assert!(changed(&pic(view, false), &picture(view, (480, 270))).iter().all(|c| *c));
    }

    #[test]
    fn a_view_within_half_a_pixel_of_the_last_is_the_last() {
        let had = View { by: 0.6, at: (900.0, 700.0) };
        // at 4K a look's pixel is four of the game's: half of one is 1.2 of the art's at this zoom
        assert!(stands(had, View { by: 0.6, at: (901.0, 700.5) }, (3840, 2160)));
        assert!(!stands(had, View { by: 0.6, at: (901.3, 700.0) }, (3840, 2160)));
        assert!(stands(had, View { by: 0.6, at: (900.5, 700.0) }, (1920, 1080)) && !stands(had, View { by: 0.6, at: (900.7, 700.0) }, (1920, 1080)), "half of that at 1080p");
        assert!(!stands(had, View { by: 0.75, at: (900.0, 700.0) }, (3840, 2160)), "zoomed");
        // its zoom told a hair off about the middle, under a pixel at the corners: it stands; three pixels there: not
        let about = |z: f64| View { by: 0.6 * z, at: (900.0 + 0.6 * 1920.0 * (1.0 - z), 700.0 + 0.6 * 1080.0 * (1.0 - z)) };
        assert!(stands(had, about(1.0004), (3840, 2160)) && stands(had, about(0.9996), (3840, 2160)));
        assert!(!stands(had, about(1.0015), (3840, 2160)));
    }

    /// The pins are astray, at a zoom the map never had (a list of the game's was scrolled with the wheel or the right stick,
    /// and the picture is another there), the map stands: a look has it where it was.
    #[test]
    fn a_map_that_stands_is_found_with_the_pins_astray() {
        let (region, size) = (&crate::world::REGIONS[0], (1920usize, 1080usize));
        let art = Arc::new(keys(3000, 2400));
        let v = View { by: 0.625, at: (900.0, 860.0) };
        // (as small as the watch has it: a panel at the right, and in it a list that was scrolled since)
        let with_list = |off: usize| {
            let mut m = picture(View { by: 2.0 * v.by, at: v.at }, (960, 540));
            for (x, y) in (60..500).flat_map(|y| (720..940).map(move |x| (x, y))) {
                m.data[y * 960 + x] = if (750..920).contains(&x) && (130..460).contains(&y) && (y + off) % 26 < 12 { 70 } else { 228 };
            }
            cv::gray2bgr(&m)
        };
        let world = Arc::new(World::of(region, vec![], vec![]));
        let game = GameWindow { client: (0, 0, 1920, 1080), handle: 1 };
        for astray in [2.4, 1.0 / 2.4] {
            let seen = Seen { view: v, followed: true, agree: 0, matched: 0, alike: 1.0, parts: 99, parted: true, clear: 1.0 };
            let steady = Steady { same: SAME, ..Steady::after(None, region.id, with_list(0), &[], &seen, Instant::now()) };
            let mut watch = Watch { keys: Some((region.id, art.clone())), beside: Some((region.id, vec![])), had: Some(v), settled: (true, 0), sure: true, steady: Some(steady), ..Default::default() };
            let t = Instant::now();
            let shown = Shown { world: world.clone(), view: v, size, taken: t, alive: t, free: Arc::default(), also: vec![], stops: Default::default(), step: None, menus: Arc::default(), arts: Arc::default(), blind: false };
            let full = Arc::new(Mutex::new(Some(shown)));
            let by = v.by * astray;
            let pins = View { by, at: (v.at.0 + (v.by - by) * 960.0, v.at.1 + (v.by - by) * 540.0) };
            *crate::part::PLAYED.lock().unwrap() = Some((with_list(9), Instant::now()));
            // (within a second; far longer on a PC with every core busy, where four were not enough)
            while full.lock().unwrap().as_ref().unwrap().taken == t && t.elapsed() < Duration::from_secs(30) {
                watch.step(&full, &Mutex::default(), (&Mutex::new(Near::from([(pins, Instant::now())])), &Default::default()), false, Path::new(""), &world, &game, true, true, false);
                std::thread::sleep(Duration::from_millis(5));
            }
            let f = full.lock().unwrap().clone().unwrap();
            assert!(f.taken > t && !f.blind && stands(v, f.view, size), "the pins {astray} times as far: {:?}, {} new", f.view, f.taken > t);
        }
        *crate::part::PLAYED.lock().unwrap() = None;
    }

    #[test]
    fn a_view_turns_both_ways() {
        let v = View { by: 1.5, at: (100.0, 50.0) };
        assert_eq!(v.to_art((10.0, 20.0)), (115.0, 80.0));
        assert_eq!(v.to_screen((115.0, 80.0)), (10.0, 20.0));
    }
}

#[cfg(test)]
mod record_by_hand {
    use super::{Keys, Picture, View, find, glance, shrink};
    use crate::world;
    use alogs_sanctum::capture::GameWindow;
    use alogs_sanctum::cv::{self, Interp, Mat};
    use std::path::PathBuf;
    use std::time::{Duration, Instant};

    /// By hand, with the game's full map open on any world's (`OW_DATA`): the watch run for a player in each of the
    /// worlds, nothing drawn: whose map it says is open, and after how long.
    #[test]
    #[ignore]
    fn whichever_map_is_open() {
        use super::{Maps, Shown};
        use std::sync::{Arc, Mutex};
        crate::true_pixels();
        let data = PathBuf::from(std::env::var("OW_DATA").unwrap());
        let mut game = GameWindow::default();
        game.refresh("Aniimo");
        for region in &world::REGIONS {
            let here = Arc::new(world::load(&data, region, &|_| {}).unwrap());
            let (full, mut maps, t) = (Arc::new(Mutex::new(None::<Shown>)), Maps::default(), Instant::now());
            let (mut last, mut first) = (String::new(), None);
            while t.elapsed() < Duration::from_secs(12) {
                // (its words never read, as when it opens on another world's map than the player's)
                maps.step(&full, &Mutex::default(), (&Mutex::default(), &Default::default()), false, &data, &here, &game, true, true, None, None);
                let now = full.lock().unwrap().as_ref().map_or("nothing".to_string(), |f| {
                    first.get_or_insert(t.elapsed());
                    format!("{} x{:.2} at {:.0},{:.0}, {} pins, beside it {:?}", f.world.region.name, 1.0 / f.view.by, f.view.at.0, f.view.at.1, f.free.len(), f.also.iter().map(|a| (a.0.region.name, a.2.len())).collect::<Vec<_>>())
                });
                if now != last {
                    println!("in {}, {:.1} s: {now}", region.name, t.elapsed().as_secs_f64());
                    last = now;
                }
                std::thread::sleep(Duration::from_millis(16));
            }
            println!("in {}: first after {first:?}", region.name);
        }
    }

    /// By hand, with the map of Breezy Plains and Whisperwake Isles open: the player in Astra had Astra's map there a
    /// moment ago, and moves the map with the mouse all the time (`OW_DATA`, nothing drawn). The quick looks as it
    /// moved put the thorough one off for good (23 Dec 2026). First, what a look for each world's art costs.
    #[test]
    #[ignore]
    fn turned_to_another_map_and_dragged() {
        use super::{Maps, Shown, View};
        use std::sync::{Arc, Mutex};
        crate::true_pixels();
        let data = PathBuf::from(std::env::var("OW_DATA").unwrap());
        let mut game = GameWindow::default();
        game.refresh("Aniimo");
        let size = (game.client.2 as usize, game.client.3 as usize);
        let mut whole = crate::part::Part::new(5);
        let m = (0..40).find_map(|_| { std::thread::sleep(Duration::from_millis(100)); whole.whole(game.handle, shrink(size.0)) }).expect("a picture of the game");
        let pic = Picture::sized(&m, size);
        for r in &world::REGIONS {
            let k = Keys::load_or_make(&data.join("maps").join(r.id), Some(&world::load(&data, r, &|_| {}).unwrap().art)).unwrap();
            let t = Instant::now();
            let got = find(&pic, &k, None);
            println!("a look for {}: {:.0} ms, {}", r.name, t.elapsed().as_secs_f64() * 1e3, got.map_or_else(|e| format!("{e:?}"), |s| format!("found, x{:.2}", 1.0 / s.view.by)));
        }
        let here = Arc::new(world::load(&data, &world::REGIONS[2], &|_| {}).unwrap());
        // (the first time the other worlds are loaded meanwhile; after that they are there, as when the map was open a while)
        let mut maps = Maps::default();
        for hand in [true, false] {
            let old = View { by: 1.0 / 4.2, at: (1946.0, 2330.0) };
            let shown = Shown { world: here.clone(), view: old, size, taken: Instant::now(), alive: Instant::now(), free: Arc::default(), also: vec![], stops: Default::default(), step: None, menus: Arc::default(), arts: Arc::default(), blind: false };
            let (full, t) = (Arc::new(Mutex::new(Some(shown))), Instant::now());
            maps.away = None;
            maps.home.start(old);
            let (mut last, near) = (String::new(), Mutex::new(super::Near::new()));
            while t.elapsed() < Duration::from_secs(12) {
                // as the drawing does: where the pins have the map, while there is a view
                let v = full.lock().unwrap().as_ref().filter(|f| f.alive.elapsed() < Duration::from_secs(2)).map(|f| f.view);
                let secs = t.elapsed().as_secs_f64();
                if let Some(v) = v {
                    let astray = if (v.by - old.by).abs() < 1e-9 { secs * 300.0 * v.by } else { 0.0 };
                    *near.lock().unwrap() = super::Near::from([(View { by: v.by, at: (v.at.0 + astray, v.at.1) }, Instant::now())]);
                }
                // strokes of 400 ms, 200 ms apart
                let dragging = hand && secs % 0.6 < 0.4;
                maps.step(&full, &Mutex::default(), (&near, &Default::default()), dragging, &data, &here, &game, true, true, None, None);
                let now = full.lock().unwrap().as_ref().map_or("nothing".to_string(), |f| format!("{}{}", f.world.region.name, if f.blind { ", no pins" } else { "" }));
                if now != last {
                    println!("{}, {secs:.1} s: {now}", if hand { "dragged" } else { "standing" });
                    last = now;
                }
                std::thread::sleep(Duration::from_millis(16));
            }
        }
    }

    /// By hand, with the game's full map open and standing (`OW_DATA`, `OW_WORLD`): the view found from the whole
    /// picture as the watch reads it, then forty glances at its middle as the glancer takes them, each from that view
    /// and from one 60 px beside it. How many gave a view, how far each is from the whole picture's at the picture's
    /// corners, and what one costs.
    #[test]
    #[ignore]
    fn glance_live() {
        crate::true_pixels();
        let var = |k: &str| std::env::var(k).ok();
        let data = PathBuf::from(var("OW_DATA").unwrap());
        let region = world::REGIONS.iter().find(|r| r.id == var("OW_WORLD").unwrap()).unwrap();
        let w = world::load(&data, region, &|_| {}).unwrap();
        let keys = Keys::load_or_make(&data.join("maps").join(region.id), Some(&w.art)).unwrap();
        let beside: Vec<(Keys, (f64, f64))> = world::REGIONS.iter().filter_map(|r| Some((r, region.beside(r)?))).filter(|(r, _)| data.join("maps").join(r.id).join("version.txt").is_file())
            .filter_map(|(r, lies)| { let w = world::load(&data, r, &|_| {}).ok()?; Some((Keys::load_or_make(&data.join("maps").join(r.id), Some(&w.art)).unwrap(), lies)) }).collect();
        let arts: Vec<(&Keys, (f64, f64))> = std::iter::once((&keys, (0.0, 0.0))).chain(beside.iter().map(|b| (&b.0, b.1))).collect();
        let mut game = GameWindow::default();
        game.refresh("Aniimo");
        let (_, _, gw, gh) = game.client;
        let size = (gw as usize, gh as usize);
        let mut whole = crate::part::Part::new(5);
        let m = (0..40).find_map(|_| { std::thread::sleep(Duration::from_millis(100)); whole.whole(game.handle, shrink(size.0)) }).expect("a picture of the game");
        let pic = Picture::sized(&m, size);
        let found = arts.iter().find_map(|(k, lies)| find(&pic, k, None).ok().map(|s| (View { by: s.view.by, at: (s.view.at.0 - lies.0, s.view.at.1 - lies.1) }, s)));
        let Some((view, seen)) = found else { println!("the whole picture shows no view of these arts: is the full map open?"); return };
        println!("the whole picture ({} x {} of {gw} x {gh}): x{:.3} at ({:.1}, {:.1}), alike {:.2} of {}", m.w, m.h, 1.0 / view.by, view.at.0, view.at.1, seen.alike, seen.parts);
        let side = ((f64::from(gh) * super::GLANCED / 4.0).round() as i32 * 4).clamp(16, gw.max(16));
        let sub = ((gw - side) / 2, (gh - side) / 2, side, side);
        let corners = [(0.0, 0.0), (size.0 as f64, 0.0), (0.0, size.1 as f64), (size.0 as f64, size.1 as f64)];
        let off = |got: View| corners.iter().map(|c| { let a = got.to_screen(view.to_art(*c)); (a.0 - c.0).hypot(a.1 - c.1) }).fold(0.0, f64::max);
        let mut reader = crate::part::Part::new(7);
        let (mut gave, mut offs, mut ms) = ([0usize; 2], [vec![], vec![]], vec![]);
        for n in 0..40 {
            std::thread::sleep(Duration::from_millis(40));
            let Some(part) = reader.read(game.handle, (gw, gh), sub) else { continue };
            // from the view itself, and from one 60 px to the right and 25 down of it
            let beside = View { by: view.by, at: (view.at.0 + 60.0 * view.by, view.at.1 + 25.0 * view.by) };
            for (k, near) in [view, beside].into_iter().enumerate() {
                let t = Instant::now();
                let got = glance(&part, (f64::from(sub.0), f64::from(sub.1)), (side as usize, side as usize), &arts, near, false);
                ms.push(t.elapsed().as_secs_f64() * 1000.0);
                if let Some(s) = got {
                    gave[k] += 1;
                    offs[k].push(off(s.view));
                    if n == 0 {
                        println!("  a glance from {}: off {:.1} px at the corners, alike {:.2} of {}, parted {}", if k == 0 { "the view" } else { "60 px beside it" }, off(s.view), s.alike, s.parts, s.parted);
                    }
                }
            }
        }
        let of = |v: &mut Vec<f64>, share: f64| { v.sort_by(f64::total_cmp); if v.is_empty() { f64::NAN } else { v[((v.len() - 1) as f64 * share) as usize] } };
        for (k, name) in ["from the view", "from 60 px beside it"].into_iter().enumerate() {
            println!("{name}: {} of 40 gave a view; off the whole picture's at the corners: median {:.1} px, worst {:.1}", gave[k], of(&mut offs[k], 0.5), of(&mut offs[k], 1.0));
        }
        println!("a glance: median {:.1} ms, 90% {:.1}, worst {:.1}", of(&mut ms, 0.5), of(&mut ms, 0.9), of(&mut ms, 1.0));
    }

    /// By hand, with the game running (whatever it shows): the part of its picture a glance reads, read as often as a
    /// glance is taken for three seconds. How many reads gave a picture, how many of those were new ones, how old
    /// they were and what a read cost; the last one saved small to `OW_OUT` when that is set.
    #[test]
    #[ignore]
    fn glance_reads() {
        crate::true_pixels();
        let mut game = GameWindow::default();
        game.refresh("Aniimo");
        let (_, _, w, h) = game.client;
        let side = ((f64::from(h) * super::GLANCED / 4.0).round() as i32 * 4).clamp(16, w.max(16));
        let sub = ((w - side) / 2, (h - side) / 2, side, side);
        println!("the game's picture {w} x {h}; a glance reads {sub:?}");
        let mut reader = crate::part::Part::new(7);
        let (mut reads, mut got, mut new, mut last, mut ages, mut cost, mut kept) = (0, 0, 0, 0.0f64, vec![], vec![], None);
        let t0 = Instant::now();
        while t0.elapsed() < Duration::from_secs(3) {
            let began = Instant::now();
            let m = reader.read(game.handle, (w, h), sub);
            cost.push(began.elapsed().as_secs_f64() * 1000.0);
            reads += 1;
            if let Some(m) = m {
                got += 1;
                if reader.stamp() != last {
                    (last, new) = (reader.stamp(), new + 1);
                    ages.push(reader.age().as_secs_f64() * 1000.0);
                    kept = Some(m);
                }
            }
            std::thread::sleep(Duration::from_millis(33).saturating_sub(began.elapsed()).max(Duration::from_millis(3)));
        }
        let of = |v: &mut Vec<f64>, share: f64| { v.sort_by(f64::total_cmp); if v.is_empty() { f64::NAN } else { v[((v.len() - 1) as f64 * share) as usize] } };
        println!("{reads} reads in 3 s, {got} gave a picture, {new} new ones; age when read: median {:.0} ms, 90% {:.0}; a read: median {:.1} ms, 90% {:.1}, worst {:.1}",
            of(&mut ages, 0.5), of(&mut ages, 0.9), of(&mut cost, 0.5), of(&mut cost, 0.9), of(&mut cost, 1.0));
        if let (Some(m), Ok(out)) = (kept, std::env::var("OW_OUT")) {
            println!("a picture of the part: {} x {}", m.w, m.h);
            let small = cv::resize(&m, 384, 384, 0.0, 0.0, Interp::Area);
            image::RgbImage::from_fn(384, 384, |x, y| { let i = (y as usize * 384 + x as usize) * 3; image::Rgb([small.data[i + 2], small.data[i + 1], small.data[i]]) }).save(PathBuf::from(out).join("glance-part.png")).unwrap();
        }
    }

    /// By hand, with the game open: the whole game picture at 1920 across into `OW_OUT` for `OW_SECONDS` (600),
    /// through a reader of its own and at half its size from the app where that is enough (part.rs), so that the app
    /// does not copy the whole picture for the minimap's reader meanwhile; only while the full map is open (its title,
    /// top left, as in `OW_TITLE`, a picture of it at 1920 across) and only when it changed. Never commit the pictures.
    #[test]
    #[ignore]
    fn record_full_map() {
        crate::true_pixels();
        let out = PathBuf::from(std::env::var("OW_OUT").unwrap());
        let secs: u64 = std::env::var("OW_SECONDS").ok().and_then(|s| s.parse().ok()).unwrap_or(600);
        let title = image::open(std::env::var("OW_TITLE").unwrap()).unwrap().to_rgb8();
        let mut game = GameWindow::default();
        let mut reader = crate::part::Part::new(4);
        let t0 = Instant::now();
        let (mut n, mut last): (usize, Option<Mat>) = (0, None);
        let differs = |a: &Mat, b: &Mat| a.data.iter().zip(&b.data).map(|(x, y)| x.abs_diff(*y) as u64).sum::<u64>() as f64 / a.data.len() as f64;
        while t0.elapsed() < Duration::from_secs(secs) {
            game.refresh("Aniimo");
            let (_, _, w, _) = game.client;
            if let Some(m) = reader.whole(game.handle, if w >= 3840 { 2 } else { 0 }) {
                let small = cv::resize(&m, 1920, 1080, 0.0, 0.0, Interp::Area);
                // the title's white letters and icon, as in the picture of it: (nearly) all of them white here too
                let (mut white, mut kept) = (0, 0);
                for y in 30..90 {
                    for x in 60..210 {
                        let p = title.get_pixel(x as u32, y as u32);
                        if p.0.iter().all(|v| *v > 225) {
                            white += 1;
                            let i = (y * 1920 + x) * 3;
                            kept += usize::from(small.data[i..i + 3].iter().all(|v| *v > 200));
                        }
                    }
                }
                let open = white > 100 && kept * 10 >= white * 9;
                if open && last.as_ref().is_none_or(|l| differs(l, &small) > 1.5) {
                    let pic = image::RgbImage::from_fn(1920, 1080, |x, y| {
                        let i = (y as usize * 1920 + x as usize) * 3;
                        image::Rgb([small.data[i + 2], small.data[i + 1], small.data[i]])
                    });
                    pic.save(out.join(format!("m{n:04}-{:06}.png", t0.elapsed().as_millis()))).unwrap();
                    n += 1;
                    last = Some(small);
                }
            }
            std::thread::sleep(Duration::from_millis(400));
        }
        println!("{n} pictures");
    }
}

#[cfg(test)]
mod measure_by_hand {
    use super::*;
    use crate::world::{self, World};
    use std::collections::BTreeMap;
    use std::path::PathBuf;
    use std::time::Instant;

    /// By hand, while someone drags the game's full map: the pictures as the watch reads them, each that changed and shows
    /// one of the worlds' maps (`OW_DATA`; nothing else on the screen is kept), into `OW_OUT` until there are `OW_COUNT` (300) or `OW_SECONDS` (600) are over. `OW_ALL`: those it can't line up too (open only the map meanwhile). Never commit the pictures.
    #[test]
    #[ignore]
    fn record_a_drag() {
        crate::true_pixels();
        let var = |k: &str| std::env::var(k).ok();
        let (out, count, secs) = (PathBuf::from(var("OW_OUT").unwrap()), var("OW_COUNT").map_or(300, |v| v.parse().unwrap()), var("OW_SECONDS").map_or(600, |v| v.parse().unwrap()));
        let data = PathBuf::from(var("OW_DATA").unwrap());
        let arts: Vec<Keys> = world::REGIONS.iter().map(|r| other(&data, r, (3840, 2160)).unwrap().1).collect();
        let (mut game, mut reader, t, mut last, mut n) = (GameWindow::default(), crate::part::Part::new(9), Instant::now(), None::<Mat>, 0);
        let (mut had, mut tried): (Option<(usize, View)>, Option<Instant>) = (None, None);
        while n < count && t.elapsed() < Duration::from_secs(secs) {
            std::thread::sleep(Duration::from_millis(80));
            game.refresh("Aniimo");
            if !game.is_foreground() {
                continue;
            }
            let Some(m) = reader.whole(game.handle, shrink(game.client.2.max(0) as usize)) else { continue };
            if last.as_ref().is_some_and(|l| (l.w, l.h) == (m.w, m.h) && changed(l, &m).iter().filter(|c| **c).count() * 4 < changed(l, &m).len()) {
                continue;
            }
            let pic = Picture::sized(&m, (game.client.2 as usize, game.client.3 as usize));
            let followed = had.and_then(|(i, v)| Some((i, follow(&pic, &arts[i], v, false)?.view)));
            had = followed.or_else(|| {
                if tried.is_some_and(|t| t.elapsed() < Duration::from_secs(2)) {
                    return None;
                }
                tried = Some(Instant::now());
                arts.iter().enumerate().find_map(|(i, a)| Some((i, find(&pic, a, None).ok()?.view)))
            });
            if had.is_none() && var("OW_ALL").is_none() {
                continue;
            }
            image::RgbImage::from_fn(m.w as u32, m.h as u32, |x, y| { let i = (y as usize * m.w + x as usize) * 3; image::Rgb([m.data[i + 2], m.data[i + 1], m.data[i]]) }).save(out.join(format!("d{n:04}-{:06}.png", t.elapsed().as_millis()))).unwrap();
            (last, n) = (Some(m), n + 1);
        }
        println!("{n} pictures");
    }

    /// By hand, while someone opens the game's map, turns it to other worlds' and back: every picture of the game as the
    /// watch reads it that is another than the last, with when it was taken (ms), into `OW_OUT` once `OW_SECONDS` (40)
    /// are over, for `how_soon_the_pins_are_there`. Never commit the pictures.
    #[test]
    #[ignore]
    fn record_switches() {
        crate::true_pixels();
        let out = PathBuf::from(std::env::var("OW_OUT").unwrap());
        let secs: u64 = std::env::var("OW_SECONDS").map_or(40, |s| s.parse().unwrap());
        let (mut game, mut reader, t, mut last) = (GameWindow::default(), crate::part::Part::new(9), Instant::now(), 0.0);
        let mut kept: Vec<(u128, Mat)> = vec![];
        while t.elapsed() < Duration::from_secs(secs) && kept.len() < 1200 {
            std::thread::sleep(Duration::from_millis(12));
            game.refresh("Aniimo");
            if !game.is_foreground() {
                continue;
            }
            let Some(m) = reader.whole(game.handle, shrink(game.client.2.max(0) as usize)).filter(|_| reader.stamp() != last) else { continue };
            last = reader.stamp();
            if kept.last().is_none_or(|k| changed(&k.1, &m).iter().any(|c| *c)) {
                kept.push((t.elapsed().saturating_sub(reader.age()).as_millis(), m));
            }
        }
        for (at, m) in &kept {
            image::RgbImage::from_fn(m.w as u32, m.h as u32, |x, y| { let i = (y as usize * m.w + x as usize) * 3; image::Rgb([m.data[i + 2], m.data[i + 1], m.data[i]]) }).save(out.join(format!("s{at:06}.png"))).unwrap();
        }
        println!("{} pictures", kept.len());
    }

    /// By hand: a recording of the game's map standing still (`OW_PICS`, `record_switches`; `OW_DATA`, `OW_WORLD`): what
    /// changes in it from its first picture (squares, and by how much), how often the watch would look, and where each
    /// look has the map against the first.
    #[test]
    #[ignore]
    fn what_changes_on_a_still_map() {
        let data = PathBuf::from(std::env::var("OW_DATA").unwrap());
        let region = &world::REGIONS[std::env::var("OW_WORLD").map_or(0, |w| w.parse().unwrap())];
        let keys = Keys::load_or_make(&data.join("maps").join(region.id), None).unwrap().ready_for((3840, 2160));
        let mut files: Vec<PathBuf> = std::fs::read_dir(std::env::var("OW_PICS").unwrap()).unwrap().flatten().map(|e| e.path()).collect();
        files.sort();
        let (mut steady, mut base, mut looks) = (None::<super::Steady>, None::<(Mat, View)>, 0);
        let t0 = Instant::now();
        for f in &files {
            let at: u64 = f.file_stem().unwrap().to_str().unwrap()[1..].parse().unwrap();
            let (m, now) = (bgr(f), t0 + Duration::from_millis(at));
            let pic = Picture::sized(&m, (3840, 2160));
            let Some((first, v)) = base.as_ref() else {
                if let Some(s) = by_sweep(&pic, &keys, &AtomicBool::new(false)) { base = Some((m, s.view)); }
                continue;
            };
            let asks = steady.as_ref().map_or(Some(vec![]), |s| s.asks(region.id, &m, now));
            let c = changed(first, &m);
            let lively = steady.as_ref().map_or(0, |s| s.lively.iter().filter(|l| **l).count());
            let same = steady.as_ref().map_or(0, |s| s.same);
            let mut off = String::new();
            if let Some(touched) = asks {
                looks += 1;
                let had = steady.as_ref().map_or(*v, |s| s.view);
                if let Some(mut s) = follow(&pic, &keys, had, true).or_else(|| by_sweep(&pic, &keys, &AtomicBool::new(false))) {
                    off = format!("{:.2},{:.2} px, zoom {:+.5}", (s.view.at.0 - v.at.0) / v.by, (s.view.at.1 - v.at.1) / v.by, s.view.by / v.by - 1.0);
                    if super::stands(had, s.view, (3840, 2160)) { s.view = had; }
                    steady = Some(super::Steady::after(steady.take(), region.id, m, &touched, &s, now));
                } else { off = "not followed".into(); }
            }
            println!("{at:6}: {} of {} squares changed, lively {lively}, same {same}, {}", c.iter().filter(|c| **c).count(), c.len(), if off.is_empty() { "no look".into() } else { format!("look: {off}") });
        }
        println!("{looks} looks at {} pictures", files.len());
    }

    /// By hand: a recording of the game's map opened and turned from world to world (`record_switches`; `OW_PICS` its
    /// folder, `OW_DATA`, `OW_WORLD` the player's, `OW_AT` where they are in the game's metres, `OW_ZOOM` the zoom
    /// it was left at, `OW_OPENS` when the minimap went) played to the watch as
    /// it was, in its own time: when each map had its pins, against the first picture that shows it at its place.
    /// (Not to be believed on its own: looking every 60 to 240 ms while the map fades in halved the time here and won
    /// nothing in the game, 474 and 525 ms after the map began to show against 438 and 469, five openings each, 23 Dec 2026.)
    #[test]
    #[ignore]
    fn how_soon_the_pins_are_there() {
        use super::Maps;
        use std::sync::{Arc, Mutex};
        let var = |k: &str| std::env::var(k).ok();
        // (`OW_PERF`: 0 lighter, 1 balanced, 2 faster)
        crate::perf::set(var("OW_PERF").map_or(1, |p| p.parse().unwrap()));
        let data = PathBuf::from(var("OW_DATA").unwrap());
        let region = &world::REGIONS[var("OW_WORLD").map_or(1, |w| w.parse().unwrap())];
        let at = var("OW_AT").and_then(|a| { let (x, z) = a.split_once(',')?; Some(region.to_art((x.parse().ok()?, z.parse().ok()?))) });
        let mut files: Vec<(u64, PathBuf)> = std::fs::read_dir(var("OW_PICS").unwrap()).unwrap().flatten().map(|e| e.path())
            .filter_map(|p| Some((p.file_stem()?.to_str()?.strip_prefix('s')?.parse().ok()?, p))).collect();
        files.sort();
        let pics: Vec<(u64, Mat)> = std::thread::scope(|s| {
            let runs: Vec<_> = files.chunks(files.len().div_ceil(6).max(1)).map(|c| s.spawn(move || c.iter().map(|(t, p)| (*t, bgr(p))).collect::<Vec<_>>())).collect();
            runs.into_iter().flat_map(|h| h.join().unwrap()).collect()
        });
        let game = GameWindow { client: (0, 0, 3840, 2160), handle: 1, ..Default::default() };
        // what each picture shows, by a look at it alone (no hurry): the truth
        let arts: Vec<(&'static str, Keys)> = world::REGIONS.iter().map(|r| (r.name, Keys::load_or_make(&data.join("maps").join(r.id), None).unwrap())).collect();
        let truth: Vec<Option<(&'static str, View)>> = {
            // (the sweep alone knows no map as near as Astra's opens: followed on from the player there too)
            let opened = at.zip(OPENS_AT.iter().find(|o| o.0 == region.id)).map(|(p, o)| { let by = 1.0 / (o.1 * 2.0); View { by, at: (p.0 - by * 1920.0, p.1 - by * 1080.0) } });
            // (or the view it is known to show, `OW_VIEW`: zoom, place)
            let opened = var("OW_VIEW").map(|t| { let n: Vec<f64> = t.split(',').map(|n| n.parse().unwrap()).collect(); View { by: n[0], at: (n[1], n[2]) } }).or(opened);
            let home = world::REGIONS.iter().position(|r| r.id == region.id).unwrap();
            let one = |m: &Mat| {
                let pic = Picture::sized(m, (3840, 2160));
                let there = opened.and_then(|v| Some((arts[home].0, follow(&pic, &arts[home].1, held(region, v, (3840, 2160)), false)?.view)));
                there.or_else(|| arts.iter().find_map(|(n, k)| Some((*n, by_sweep(&pic, k, &AtomicBool::new(false))?.view))))
            };
            let of = |which: &[usize]| -> Vec<Option<(&'static str, View)>> { std::thread::scope(|s| {
                let runs: Vec<_> = which.chunks(which.len().div_ceil(6).max(1)).map(|c| { let (one, pics) = (&one, &pics); s.spawn(move || c.iter().map(|i| one(&pics[*i].1)).collect::<Vec<_>>()) }).collect();
                runs.into_iter().flat_map(|h| h.join().unwrap()).collect()
            }) };
            let coarse: Vec<usize> = (0..pics.len()).step_by(8).collect();
            let told = of(&coarse);
            let mut all: Vec<_> = (0..pics.len()).map(|i| told[i / 8]).collect();
            let name = |t: &Option<(&'static str, View)>| t.map(|t| t.0);
            let fine: Vec<usize> = (0..coarse.len()).filter(|c| name(&told[*c]) != name(told.get(c + 1).unwrap_or(&None))).flat_map(|c| c * 8 + 1..((c + 1) * 8).min(pics.len())).collect();
            for (i, t) in fine.iter().zip(of(&fine)) {
                all[*i] = t;
            }
            all
        };
        let here = Arc::new(world::kept(&data, region).unwrap());
        let (full, mut maps) = (Arc::new(Mutex::new(None::<Shown>)), Maps::default());
        let near = Mutex::new(Near::new());
        // (everything loaded, as it is once the player has been in the world a moment)
        let t = Instant::now();
        while maps.others.is_none() || maps.home.beside.is_none() {
            maps.step(&full, &Mutex::default(), (&near, &Default::default()), false, &data, &here, &game, true, false, None, at);
            std::thread::sleep(Duration::from_millis(5));
        }
        // (the zoom it was left at when it was open before the recording)
        if let Some(by) = var("OW_ZOOM").map(|z| 1.0 / z.parse::<f64>().unwrap()) {
            maps.home.last.lock().unwrap().insert(region.id, View { by, at: (0.0, 0.0) });
        }
        println!("ready {:.0?} after the world", t.elapsed());
        // (when the minimap went, before the first map of the recording)
        let opens: Option<u64> = var("OW_OPENS").map(|t| t.parse().unwrap());
        let (t0, first) = (Instant::now(), pics[0].0);
        let (mut i, mut said, mut want, mut since) = (usize::MAX, String::new(), "", 0);
        while t0.elapsed().as_millis() < u128::from(pics.last().unwrap().0 - first + 800) {
            let now = first + t0.elapsed().as_millis() as u64;
            let k = pics.iter().rposition(|p| p.0 <= now).unwrap_or(0);
            if k != i {
                i = k;
                let mut m = pics[k].1.clone();
                crate::part::to_bgr(&mut m);
                *crate::part::PLAYED.lock().unwrap() = Some((m, Instant::now()));
                let shows = truth[k].map_or("", |t| t.0);
                if shows != want {
                    println!("{now:6} ms: the game shows {}", if shows.is_empty() { "no map (or one on its way)" } else { shows });
                    (want, since) = (shows, now);
                }
            }
            // (the map is open while the recording's pictures show one, or are on their way from one to the next)
            let open = truth[k].is_some() || truth[k.saturating_sub(40)..(k + 40).min(truth.len())].iter().any(Option::is_some) && opens.is_none_or(|t| now >= t)
                // (`OW_ALL`: a recording of the map open all the while, whatever the looks at it alone say)
                || var("OW_ALL").is_some() && opens.is_none_or(|t| now >= t);
            maps.step(&full, &Mutex::default(), (&near, &Default::default()), false, &data, &here, &game, true, open, None, at);
            let has = full.lock().unwrap().as_ref().filter(|f| !f.blind).map(|f| (f.world.region.name, f.view));
            *near.lock().unwrap() = full.lock().unwrap().as_ref().map(|f| (f.view, Instant::now())).into_iter().collect();
            let text = has.map_or("no pins".to_string(), |h| format!("pins of {} x{:.2}", h.0, 1.0 / h.1.by));
            if text != said {
                println!("{now:6} ms: {text}{}", if has.is_some_and(|h| h.0 == want) { format!(", {} ms after the map", now - since) } else { String::new() });
                said = text;
            }
            std::thread::sleep(Duration::from_millis(16));
        }
        // (closed: the views are kept for the next time, in `OW_DATA`)
        while maps.home.looking.is_some() || maps.away.is_some() {
            maps.step(&full, &Mutex::default(), (&near, &Default::default()), false, &data, &here, &game, true, false, None, at);
        }
        *crate::part::PLAYED.lock().unwrap() = None;
    }

    /// By hand: the view by the sweep against the one by key points, which know nothing of each other, in pictures of the
    /// game's map (`OW_PICS` folders, `;` between, every `OW_NTH`; `OW_DATA`), how far apart they lie at the corners,
    /// what only one of them finds, and pictures taken for more than one world's map.
    #[test]
    #[ignore]
    fn both_ways_agree() {
        let var = |k: &str| std::env::var(k).ok();
        let data = PathBuf::from(var("OW_DATA").unwrap());
        let nth: usize = var("OW_NTH").map_or(4, |s| s.parse().unwrap());
        let arts: Vec<(&'static str, Keys)> = world::REGIONS.iter().map(|r| (r.name, Keys::load_or_make(&data.join("maps").join(r.id), None).unwrap())).collect();
        let files: Vec<PathBuf> = var("OW_PICS").unwrap().split(';').flat_map(|d| {
            let mut v: Vec<_> = std::fs::read_dir(d).unwrap().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "png")).collect();
            v.sort();
            v.into_iter().step_by(nth)
        }).collect();
        let next = AtomicUsize::new(0);
        let mut said: Vec<(usize, String, [usize; 5], f64)> = std::thread::scope(|s| {
            let runs: Vec<_> = (0..6).map(|_| s.spawn(|| {
                let mut out = vec![];
                loop {
                    let n = next.fetch_add(1, Ordering::Relaxed);
                    let Some(file) = files.get(n) else { return out };
                    let pic = Picture::sized(&bgr(file), (3840, 2160));
                    let sweeps: Vec<Option<View>> = arts.iter().map(|(_, k)| by_sweep(&pic, k, &AtomicBool::new(false)).map(|s| s.view)).collect();
                    let points: Vec<Option<View>> = arts.iter().map(|(_, k)| by_points(&pic, k, None).ok().map(|s| s.view)).collect();
                    // (Breezy Plains' and Whisperwake Isles' art are of one map: both may be right)
                    let both = sweeps[2].is_some() && (sweeps[0].is_some() || sweeps[1].is_some());
                    let (mut most, mut n5) = (0.0f64, [0usize; 5]);
                    for (a, b) in sweeps.iter().zip(&points) {
                        match (a, b) {
                            (Some(a), Some(b)) => {
                                n5[0] += 1;
                                most = [(0.0, 0.0), (3840.0, 0.0), (0.0, 2160.0), (3840.0, 2160.0)].into_iter().map(|q| { let t = a.to_screen(b.to_art(q)); (t.0 - q.0).hypot(t.1 - q.1) }).fold(most, f64::max);
                            }
                            (Some(_), None) => n5[1] += 1,
                            (None, Some(_)) => n5[2] += 1,
                            _ => {}
                        }
                    }
                    n5[3] = usize::from(both);
                    n5[4] = usize::from(sweeps.iter().chain(&points).all(Option::is_none));
                    out.push((n, format!("{}: {sweeps:?} {points:?}", file.file_name().unwrap().display()), n5, most));
                }
            })).collect();
            runs.into_iter().flat_map(|h| h.join().unwrap()).collect()
        });
        said.sort_by_key(|s| s.0);
        let sum = |i: usize| said.iter().map(|s| s.2[i]).sum::<usize>();
        for s in said.iter().filter(|s| s.3 > 12.0 || s.2[1] > 0 || s.2[2] > 0 || s.2[3] > 0) { println!("  {} ({:.0} px)", s.1, s.3); }
        let mut offs: Vec<f64> = said.iter().filter(|s| s.2[0] > 0).map(|s| s.3).collect();
        offs.sort_by(f64::total_cmp);
        println!("  {} pictures: both found {}, the sweep alone {}, key points alone {}, two worlds {}, neither in any {}; apart at the corners: median {:.1} px, most {:.1}", said.len(), sum(0), sum(1), sum(2), sum(3), sum(4), offs[offs.len() / 2], offs.last().unwrap());
    }

    /// By hand: ways to look for a tiny picture all over the art: where the view by key points comes among what each
    /// puts first (`OW_PICS` folders, `;` between, every `OW_NTH` picture; `OW_DATA`).
    #[test]
    #[ignore]
    fn ways_to_sweep() {
        let var = |k: &str| std::env::var(k).ok();
        let data = PathBuf::from(var("OW_DATA").unwrap());
        let nth: usize = var("OW_NTH").map_or(8, |s| s.parse().unwrap());
        let arts: Vec<(&'static str, Keys)> = world::REGIONS.iter().map(|r| (r.name, Keys::load_or_make(&data.join("maps").join(r.id), None).unwrap())).collect();
        let files: Vec<PathBuf> = var("OW_PICS").unwrap().split(';').flat_map(|d| {
            let mut v: Vec<_> = std::fs::read_dir(d).unwrap().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "png" || e == "jpg")).collect();
            v.sort();
            v.into_iter().step_by(nth)
        }).collect();
        // less what the parts around it have in common: each pixel against the mean and spread of the square about it
        fn local(m: &Mat, kept: &dyn Fn(usize) -> bool, r: usize) -> Mat {
            let mut out = m.clone();
            for y in 0..m.h { for x in 0..m.w {
                let (mut n, mut a, mut b) = (0.0, 0.0, 0.0);
                for yy in y.saturating_sub(r)..=(y + r).min(m.h - 1) { for xx in x.saturating_sub(r)..=(x + r).min(m.w - 1) {
                    let i = yy * m.w + xx;
                    if kept(i) { let v = f64::from(m.data[i]); n += 1.0; a += v; b += v * v; }
                } }
                let mean = a / f64::max(n, 1.0);
                let sd = (b / f64::max(n, 1.0) - mean * mean).max(0.0).sqrt();
                out.data[y * m.w + x] = (128.0 + 45.0 * (f64::from(m.data[y * m.w + x]) - mean) / (sd + 4.0)).clamp(0.0, 255.0) as u8;
            } }
            out
        }
        let ways: [(&str, usize, usize, f64); 7] = [("48 as is", 48, 0, 1.04), ("48 local 2", 48, 2, 1.04), ("40 local 2", 40, 2, 1.04), ("40 local 2 by 1.08", 40, 2, 1.08), ("32 local 2", 32, 2, 1.04), ("32 local 2 by 1.08", 32, 2, 1.08), ("24 local 2", 24, 2, 1.04)];
        let mut made: Vec<Vec<Vec<(f64, Mat)>>> = vec![];
        for (_, tw, r, rung) in &ways {
            let th = (270 * tw).div_ceil(480);
            made.push(arts.iter().map(|(_, k)| {
                let (px, py) = (tw / 3, th / 3);
                let mut out = vec![];
                let mut across = k.size.0 as f64 * super::WIDEST;
                while across >= k.size.0 as f64 * super::NARROWEST {
                    let per = across / *tw as f64;
                    let (aw, ah) = ((k.size.0 as f64 / per).round() as usize, (k.size.1 as f64 / per).round() as usize);
                    let mut a = cv::resize(&k.small, aw, ah, 0.0, 0.0, Interp::Area);
                    if *r > 0 { a = local(&a, &|_| true, *r); }
                    let mean = (a.data.iter().map(|v| u64::from(*v)).sum::<u64>() / a.data.len() as u64) as u8;
                    let mut wide = Mat { w: aw + 2 * px, h: ah + 2 * py, c: 1, data: vec![mean; (aw + 2 * px) * (ah + 2 * py)] };
                    for y in 0..ah { let to = (y + py) * wide.w + px; wide.data[to..to + aw].copy_from_slice(&a.data[y * aw..(y + 1) * aw]); }
                    out.push((across, wide));
                    across /= rung;
                }
                out
            }).collect());
        }
        let next = AtomicUsize::new(0);
        let lines: Vec<(usize, String, Vec<(usize, f64)>)> = std::thread::scope(|s| {
            let runs: Vec<_> = (0..6).map(|_| s.spawn(|| {
                let mut out = vec![];
                loop {
                    let n = next.fetch_add(1, Ordering::Relaxed);
                    let Some(file) = files.get(n) else { return out };
                    let pic = Picture::sized(&bgr(file), (3840, 2160));
                    let Some((w, right)) = (0..arts.len()).find_map(|w| Some((w, find(&pic, &arts[w].1, None).ok()?.view))) else { continue };
                    let mid = |v: &View| (v.at.0 + v.by * 1920.0, v.at.1 + v.by * 1080.0);
                    let near = |a: &View, b: &View| (a.by / b.by).ln().abs() < 0.07 && (mid(a).0 - mid(b).0).hypot(mid(a).1 - mid(b).1) < b.by * 500.0;
                    let ranks = ways.iter().zip(&made).map(|((_, tw, r, _), made)| {
                        let t = Instant::now();
                        let (pw, ph) = (pic.half.w, pic.half.h);
                        let th = (270 * tw).div_ceil(480);
                        let mut tiny = cv::resize(&pic.half, *tw, th, 0.0, 0.0, Interp::Area);
                        let out: Vec<bool> = (0..tw * th).map(|i| pic.out[(((i / tw) * ph + ph / 2) / th).min(ph - 1) * pw + (((i % tw) * pw + pw / 2) / tw).min(pw - 1)]).collect();
                        if *r > 0 { tiny = local(&tiny, &|i| !out[i], *r); }
                        let mask = Mat { w: *tw, h: th, c: 1, data: out.iter().map(|o| if *o { 0 } else { 255 }).collect() };
                        let mut all: Vec<(f32, View)> = vec![];
                        for (across, wide) in &made[w] {
                            let sc = cv2::match_template_masked(wide, &tiny, &mask);
                            let per = across / *tw as f64;
                            let mut order: Vec<usize> = (0..sc.data.len()).filter(|i| sc.data[*i].is_finite()).collect();
                            order.sort_by(|a, b| sc.data[*b].total_cmp(&sc.data[*a]));
                            for i in order.into_iter().take(12) {
                                all.push((sc.data[i], View { by: across / 3840.0, at: (((i % sc.w) as f64 - (tw / 3) as f64) * per, ((i / sc.w) as f64 - (th / 3) as f64) * per) }));
                            }
                        }
                        all.sort_by(|a, b| b.0.total_cmp(&a.0));
                        let mut kept: Vec<View> = vec![];
                        let mut rank = 99;
                        for (_, v) in all {
                            if near(&v, &right) { rank = kept.len() + 1; break; }
                            if !kept.iter().any(|k| near(&v, k)) { kept.push(v); }
                        }
                        (rank, t.elapsed().as_secs_f64() * 1000.0)
                    }).collect();
                    out.push((n, format!("{} {} x{:.2}", file.file_name().unwrap().display(), arts[w].0, 1.0 / right.by), ranks));
                }
            })).collect();
            let mut v: Vec<_> = runs.into_iter().flat_map(|h| h.join().unwrap()).collect();
            v.sort_by_key(|l| l.0);
            v
        });
        for (_, name, r) in &lines {
            if r.iter().any(|r| r.0 > 1) { println!("  {name}: {:?}", r.iter().map(|r| r.0).collect::<Vec<_>>()); }
        }
        for (i, w) in ways.iter().enumerate() {
            let of = |k: usize| lines.iter().filter(|l| l.2[i].0 <= k).count();
            println!("  {}: first {}, in 3 {}, in 6 {}, in 12 {} of {}; {:.0} ms", w.0, of(1), of(3), of(6), of(12), lines.len(), lines.iter().map(|l| l.2[i].1).sum::<f64>() / lines.len() as f64);
        }
    }

    /// By hand: in pictures of the game's map (`OW_PICS`, `;` between; `OW_DATA`), what each view the sweep puts first
    /// comes to, and where the view by key points is among all it tried.
    #[test]
    #[ignore]
    fn what_the_sweep_puts_first() {
        let var = |k: &str| std::env::var(k).ok();
        let data = PathBuf::from(var("OW_DATA").unwrap());
        let arts: Vec<(&'static str, Keys)> = world::REGIONS.iter().map(|r| (r.name, Keys::load_or_make(&data.join("maps").join(r.id), None).unwrap())).collect();
        for file in var("OW_PICS").unwrap().split(';') {
            let pic = Picture::sized(&bgr(Path::new(file)), (3840, 2160));
            println!("{}", Path::new(file).file_name().unwrap().display());
            let ms = |t: Instant| t.elapsed().as_secs_f64() * 1000.0;
            let raw = bgr(Path::new(file));
            let t = Instant::now();
            let _ = Picture::sized(&raw, (3840, 2160));
            println!("  picture {:.0} ms", ms(t));
            for (n, k) in &arts {
                let never = AtomicBool::new(false);
                let _ = sweep(&pic, k, &never);
                let t = Instant::now();
                let vs = sweep(&pic, k, &never);
                let swept = ms(t);
                let t = Instant::now();
                let got = by_sweep(&pic, k, &never);
                let all = ms(t);
                let v = View { by: 1.0 / 3.2, at: (1500.0, 1500.0) };
                let t = Instant::now();
                let f = follow(&pic, k, v, false).is_some();
                println!("  {n}: sweep {swept:.0} ms, {} views; with trying them {all:.0} ms, {:?}; following from a wrong view {:.0} ms {f}", vs.len(), got.map(|g| 1.0 / g.view.by), ms(t));
            }
            for (n, k) in &arts {
                let right = by_points(&pic, k, None).map(|s| s.view);
                let (w, h) = (pic.half.w, pic.half.h);
                let window = cv2::hanning(w, h);
                let seen = pic.seen(&pic.half, &window);
                let vs = sweep(&pic, k, &AtomicBool::new(false));
                let say = |v: View| format!("x{:.2} at {:.0},{:.0}", 1.0 / v.by, v.at.0, v.at.1);
                println!("  {n}: by points {}", right.map_or_else(|e| format!("{e:?}"), say));
                for v in vs {
                    let (r, l) = line_up(k, v, &seen, pic.per(), &window);
                    let t = trim(&pic, k, l).or_else(|| zoomed(&pic, k, l, &seen, &window));
                    println!("    {} -> lined up {r:.2} {} -> {}", say(v), say(l), t.map_or("not trimmed".into(), |t| { let c = check(&pic, k, t); format!("{} alike {:.2} of {}", say(t), c.0, c.1) }));
                }
            }
        }
    }

    /// By hand: what looking for the view costs, by step, in pictures of the game's map (`OW_PICS`: pictures, `;`
    /// between; `OW_DATA`, `OW_GAME` as `replay`), of each world's art.
    #[test]
    #[ignore]
    fn what_a_search_costs() {
        let var = |k: &str| std::env::var(k).ok();
        let data = PathBuf::from(var("OW_DATA").unwrap());
        let size: (usize, usize) = var("OW_GAME").map_or((3840, 2160), |g| { let (a, b) = g.split_once('x').unwrap(); (a.parse().unwrap(), b.parse().unwrap()) });
        let worlds: Vec<(World, Keys)> = world::REGIONS.iter().map(|r| other(&data, r, size).unwrap()).collect();
        for file in var("OW_PICS").unwrap().split(';') {
            let pic = Picture::sized(&bgr(Path::new(file)), size);
            for (w, k) in &worlds {
                let t = Instant::now();
                let places = sweep(&pic, k, &AtomicBool::new(false)).len();
                let swept = t.elapsed();
                let t = Instant::now();
                let by_points = by_points(&pic, k, None).map(|s| 1.0 / s.view.by);
                let pointed = t.elapsed();
                let t = Instant::now();
                let found = find(&pic, k, None).map(|s| 1.0 / s.view.by);
                println!("{}: {} sweep {swept:.0?} ({places} places), points {pointed:.0?} {by_points:.2?}, all {:.0?} {found:.2?}", Path::new(file).file_name().unwrap().display(), w.region.name, t.elapsed());
            }
        }
    }

    /// By hand: a recorded drag (`record_a_drag`; `OW_PICS`, `OW_DATA`, `OW_GAME` as `replay`) looked at as the watch
    /// looks: how often a pin well in the picture came or went from one look to the next, and why.
    #[test]
    #[ignore]
    fn pins_that_come_and_go() {
        let var = |k: &str| std::env::var(k).ok();
        let data = PathBuf::from(var("OW_DATA").unwrap());
        let size: (usize, usize) = var("OW_GAME").map_or((3840, 2160), |g| { let (a, b) = g.split_once('x').unwrap(); (a.parse().unwrap(), b.parse().unwrap()) });
        let worlds: Vec<(World, Keys)> = world::REGIONS.iter().map(|r| other(&data, r, size).unwrap()).collect();
        let mut files: Vec<PathBuf> = std::fs::read_dir(var("OW_PICS").unwrap()).unwrap().flatten().map(|e| e.path()).collect();
        files.sort();
        let mut had: Option<(usize, View)> = None;
        let mut icons: Vec<Icons> = worlds.iter().map(|_| Icons::default()).collect();
        let mut free: Vec<std::sync::Arc<HashSet<usize>>> = worlds.iter().map(|_| Default::default()).collect();
        let (mut menus_had, mut menus_last) = ((0usize, vec![]), (0usize, vec![]));
        let mut was: HashMap<(usize, usize), (bool, bool, bool)> = HashMap::new();
        let (mut why, mut looks, mut missed, mut seen_pins, mut ms) = (BTreeMap::<String, usize>::new(), 0, 0, 0usize, 0.0);
        for file in &files {
            let pic = Picture::sized(&bgr(file), size).under(&menus_had);
            let on = |v: View, lies: (f64, f64)| View { by: v.by, at: (v.at.0 + lies.0, v.at.1 + lies.1) };
            let t = Instant::now();
            let followed = had.and_then(|(w, v)| Some((w, follow(&pic, &worlds[w].1, v, true)?)));
            let moved_on = followed.is_some();
            let got = followed.or_else(|| worlds.iter().enumerate().find_map(|(i, w)| Some((i, find(&pic, &w.1, None).ok()?))));
            let Some((w, s)) = got else { (had, missed) = (None, missed + 1); was.clear(); continue };
            let moving = had.is_some_and(|(o, v)| o == w && (v.by / s.view.by - 1.0).abs() < 1e-6 && !stands(v, s.view, size));
            let had_before = had;
            let zooms = had.is_some_and(|(_, v)| (v.by / s.view.by - 1.0).abs() > 1e-6);
            had = Some((w, s.view));
            let shown: Vec<(usize, View)> = worlds.iter().enumerate().filter_map(|(i, o)| Some((i, on(s.view, if i == w { (0.0, 0.0) } else { worlds[w].0.region.beside(o.0.region)? })))).collect();
            let menus_now = menus(&pic, &shown.iter().map(|(i, v)| (&worlds[*i].1, *v)).collect::<Vec<_>>());
            menus_had = calm(&menus_now, &menus_last, &menus_had, moving);
            if var("OW_SHOW").is_some() {
                // the glances' word on the same picture: from the view itself, and from where the look before had it
                let m = bgr(file);
                let shrunk = size.0 as f64 / m.w as f64;
                let side = ((size.1 as f64 * GLANCED / 4.0).round() * 4.0) as usize;
                let (x0, y0) = ((size.0 - side) / 2, (size.1 - side) / 2);
                let (px, py, n) = ((x0 as f64 / shrunk) as usize, (y0 as f64 / shrunk) as usize, (side as f64 / shrunk) as usize);
                let part = Mat { w: n, h: n, c: 3, data: (0..n).flat_map(|y| m.data[((py + y) * m.w + px) * 3..((py + y) * m.w + px + n) * 3].to_vec()).collect() };
                let arts: Vec<(&Keys, (f64, f64))> = vec![(&worlds[w].1, (0.0, 0.0))];
                let off = |a: View| {
                    let at = |q: (f64, f64)| { let p = a.to_screen(s.view.to_art(q)); (p.0 - q.0).hypot(p.1 - q.1) };
                    format!("{:.1} px middle {:.1} corner", at((size.0 as f64 / 2.0, size.1 as f64 / 2.0)), at((0.0, 0.0)).max(at((size.0 as f64, size.1 as f64))))
                };
                let glanced = |from: View, zooming| glance(&part, (x0 as f64, y0 as f64), (side, side), &arts, from, zooming).map_or("nothing".to_string(), |g| off(g.view));
                let before = had_before.filter(|b: &(usize, View)| b.0 == w).map_or(s.view, |b| b.1);
                println!("{} zoom {:.5} at {:.1},{:.1} {} parted {} | glance here {} | from before {} | zooming {}", file.file_name().unwrap().display(), 1.0 / s.view.by, s.view.at.0, s.view.at.1, if moving { "moving" } else { "standing" }, s.parted,
                    glanced(s.view, false), glanced(before, false), glanced(before, true));
                println!("{} {} x{:.2} {} alike {:.2}: {}", file.file_name().unwrap().display(), worlds[w].0.region.name, 1.0 / s.view.by, if moving { "moving" } else { "standing" }, s.alike,
                    menus_now.1.chunks(menus_now.0.max(1)).map(|row| row.iter().map(|u| if *u { '#' } else { '.' }).collect::<String>()).collect::<Vec<_>>().join(" "));
            }
            menus_last = menus_now;
            let mut now = HashMap::new();
            for (i, v) in shown {
                (icons[i], free[i]) = std::mem::take(&mut icons[i]).after(worlds[i].0.region.id, &worlds[i].0, &pic, &worlds[i].1, v, &free[i], moving, Ours::Never, Instant::now(), None);
                for (k, p) in worlds[i].0.pins.iter().enumerate().filter(|(_, p)| p.layer != "aniimo") {
                    let q = v.to_screen((f64::from(p.x), f64::from(p.y)));
                    if q.0 < 0.0 || q.1 < 0.0 || q.0 >= size.0 as f64 || q.1 >= size.1 as f64 || covered(q, size) {
                        continue;
                    }
                    let told = icons[i].shown.contains_key(&k);
                    let state = (free[i].contains(&k), told, under_menu(&menus_had, q, size));
                    seen_pins += 1;
                    if let Some(old) = was.get(&(i, k)).filter(|_| moved_on)
                        && (old.0 && !old.2) != (state.0 && !state.2)
                    {
                        let comes = if state.0 && !state.2 { "came" } else { "went" };
                        let because = if old.2 != state.2 { "a menu was told there or not any more" } else if !old.1 && told { "told for the first time" } else if old.1 && told { "told otherwise than before" } else { "not told any more" };
                        *why.entry(format!("{comes}: {because} ({}, {})", if p.marked() { "marked" } else { "not marked" }, if moving { "moving" } else if zooms { "zooming" } else { "standing" })).or_default() += 1;
                    }
                    now.insert((i, k), state);
                }
            }
            was = now;
            looks += 1;
            ms += t.elapsed().as_secs_f64() * 1e3;
        }
        println!("{} pictures, {looks} looks with a view, {missed} without; {:.0} pins in one, {:.0} ms a look", files.len(), seen_pins as f64 / looks.max(1) as f64, ms / looks.max(1) as f64);
        for (what, n) in &why {
            println!("{n:6}  {what}");
        }
    }

    pub fn bgr(path: &Path) -> Mat {
        let p = image::open(path).unwrap().to_rgb8();
        let (w, h) = (p.width() as usize, p.height() as usize);
        Mat { w, h, c: 3, data: p.pixels().flat_map(|q| [q.0[2], q.0[1], q.0[0]]).collect() }
    }

    /// The player's arrow on the full map: the most bright yellow within its size (other yellow icons are smaller or
    /// paler), and the middle of the box around it. A rough truth only: the arrow is a yellow angle around a white
    /// middle, and where in it the game holds the place it writes is not known. On Astra's map (21 Dec 2026) the place
    /// written lies 13 px (1080p) from the yellow's own middle and 9 from the box's, inside the arrow either way; the
    /// views were not off by that: our pins lie on the game's own icons there (the Transporter's 4 px from the middle
    /// of its icon, some twenty others within theirs).
    fn arrow(m: &Mat) -> Option<(f64, f64)> {
        let mut pts = vec![];
        for y in 0..m.h {
            for x in 0..m.w {
                let i = (y * m.w + x) * 3;
                let (b, g, r) = (i32::from(m.data[i]), i32::from(m.data[i + 1]), i32::from(m.data[i + 2]));
                if r > 240 && g > 205 && b < 170 && r - b > 80 && !covered((x as f64, y as f64), (m.w, m.h)) {
                    pts.push((x as f64, y as f64));
                }
            }
        }
        let ui = m.h as f64 / 1080.0;
        let near = |c: (f64, f64)| pts.iter().filter(|p| (p.0 - c.0).hypot(p.1 - c.1) < 22.0 * ui).copied().collect::<Vec<_>>();
        let best = pts.iter().step_by(7).map(|&c| near(c)).max_by_key(Vec::len)?;
        if (best.len() as f64) < 150.0 * ui * ui {
            return None;
        }
        let n = best.len() as f64;
        let c = (best.iter().map(|p| p.0).sum::<f64>() / n, best.iter().map(|p| p.1).sum::<f64>() / n);
        let again = near(c);
        let (lo, hi) = again.iter().fold(((f64::MAX, f64::MAX), (f64::MIN, f64::MIN)), |(lo, hi), p| ((lo.0.min(p.0), lo.1.min(p.1)), (hi.0.max(p.0), hi.1.max(p.1))));
        Some(((lo.0 + hi.0) / 2.0, (lo.1 + hi.1) / 2.0))
    }

    /// The art at the view over the picture in squares, one of each in turn: a wrong view shows at their edges.
    fn squares(m: &Mat, keys: &Keys, view: View) -> image::RgbImage {
        image::RgbImage::from_fn(m.w as u32, m.h as u32, |x, y| {
            let i = (y as usize * m.w + x as usize) * 3;
            if (x / 120 + y / 120) % 2 == 0 {
                return image::Rgb([m.data[i + 2], m.data[i + 1], m.data[i]]);
            }
            let (ax, ay) = view.to_art((f64::from(x), f64::from(y)));
            let (sx, sy) = ((ax / SMALL) as i64, (ay / SMALL) as i64);
            let v = if sx >= 0 && sy >= 0 && (sx as usize) < keys.small.w && (sy as usize) < keys.small.h { keys.small.data[sy as usize * keys.small.w + sx as usize] } else { 0 };
            image::Rgb([v, v, v])
        })
    }

    /// By hand (`OW_DATA`, `OW_PICS` a folder of pictures named `<n>=<x>,<z>.jpg` by the place the game's map writes,
    /// `OW_ZOOM` art pixels to a pixel of a 4K screen the other way round): Breezy Plains looked for all over, and
    /// lined up with that place in the picture's middle.
    #[test]
    #[ignore]
    fn from_the_place_written() {
        let var = |k: &str| std::env::var(k).ok();
        let data = PathBuf::from(var("OW_DATA").unwrap());
        let w = world::load(&data, &world::REGIONS[0], &|_| {}).unwrap();
        let keys = Keys::load_or_make(&data.join("maps").join(w.region.id), Some(&w.art)).unwrap();
        let zoom: f64 = var("OW_ZOOM").map_or(2.81, |z| z.parse().unwrap());
        let mut pics: Vec<PathBuf> = std::fs::read_dir(var("OW_PICS").unwrap()).unwrap().flatten().map(|e| e.path()).collect();
        pics.sort();
        for p in pics {
            let name = p.file_stem().unwrap().to_string_lossy().to_string();
            let said: Vec<f64> = name.split('=').nth(1).unwrap().split(',').map(|v| v.parse().unwrap()).collect();
            let m = bgr(&p);
            let pic = Picture::of(&m);
            let (pw, ph, by) = (m.w as f64, m.h as f64, 3840.0 / m.w as f64 / zoom);
            let at = crate::follow::said_at(&w, (said[0], said[1])).unwrap();
            let v = View { by, at: (at.0 - by * pw / 2.0, at.1 - by * ph / 2.0) };
            let t = Instant::now();
            let cold = by_sweep(&pic, &keys, &AtomicBool::new(false));
            let swept = t.elapsed();
            let near = follow_at(&pic, &keys, v, false);
            let took = t.elapsed() - swept;
            let told = |s: Option<Seen>| s.map_or("nothing".into(), |s| { let q = s.view.to_screen(at); format!("x{:.2} place {:.0},{:.0} from the middle, alike {:.2} of {}", 3840.0 / pw / s.view.by, q.0 - pw / 2.0, q.1 - ph / 2.0, s.alike, s.parts) });
            // why, if not: how clearly it lines up there, how alike, and by how much its zoom looks off
            let (half, per) = ((pic.half.w, pic.half.h), pic.per());
            let window = cv2::hanning(half.0, half.1);
            let seen = pic.seen(&pic.half, &window);
            let (response, moved) = line_up(&keys, v, &seen, per, &window);
            let raw = art_raw(&keys, moved, half, per);
            let (clear, on) = line_up_shown(&pic, &raw, moved, &seen, &window);
            println!("  there: lines up {response:.3}, again {clear:.3}, {:?} px on; alike as written {:?}, as lined up {:?}; zoom by its windows {:?}, by its halves {:?}; shows {:?} of {half:?}", { let q = on.to_screen(at); ((q.0 - pw / 2.0).round(), (q.1 - ph / 2.0).round()) },
                check(&pic, &keys, v), check(&pic, &keys, on), slope(&pic, &raw), apart(&pic, &raw), shows(&pic, &raw));
            let own = follow_written(&pic, &keys, by, at, true);
            // and from places it isn't, and at zooms it isn't: whatever is believed must be the view
            let truth = own.or(cold).map(|s| s.view);
            let (mut tried, mut wrong, mut worst) = (0, 0, 0.0f64);
            for n in 0..120 {
                let (a, far) = (f64::from(n) * 2.399, 3.0 * 1.056f64.powi(n));
                let place = (at.0 + a.cos() * far, at.1 + a.sin() * far);
                let zoom = [1.0, 1.004, 1.01, 0.98][n as usize % 4];
                tried += 1;
                if let (Some(s), Some(t)) = (follow_written(&pic, &keys, by * zoom, place, true), truth) {
                    let q = t.to_screen(s.view.to_art((0.0, 0.0)));
                    let r = t.to_screen(s.view.to_art((pw, ph)));
                    let off = q.0.hypot(q.1).max((r.0 - pw).hypot(r.1 - ph)) * 1080.0 / ph;
                    worst = worst.max(off);
                    wrong += usize::from(off > 4.0);
                }
            }
            println!("  as written: {}; {tried} other places and zooms: {wrong} wrong, the furthest off {worst:.1} px at 1080p", own.map_or("nothing".into(), |s| format!("clear {:.2} alike {:.2}", s.clear, s.alike)));
            println!("{name} ({pw} px): all over {} ({} ms); from the place {} ({} ms)", told(cold), swept.as_millis(), told(near), took.as_millis());
        }
    }

    /// By hand: the game's map as it fades in (`OW_PICS`, by name in order; `OW_WORLD`, `OW_DATA`, `OW_AT` the place
    /// written on it, in the game's metres): from which picture on it bears out the view it will have, told by the
    /// place written and the zoom of the last picture, and how far that is from the view of the last picture.
    #[test]
    #[ignore]
    fn as_the_map_fades_in() {
        let var = |k: &str| std::env::var(k).unwrap();
        let data = PathBuf::from(var("OW_DATA"));
        let region = &world::REGIONS[var("OW_WORLD").parse::<usize>().unwrap()];
        let (keys, w) = (Keys::load_or_make(&data.join("maps").join(region.id), None).unwrap().ready_for((3840, 2160)), world::load(&data, region, &|_| {}).unwrap());
        let said = var("OW_AT").split_once(',').and_then(|(x, z)| crate::follow::said_at(&w, (x.parse().unwrap(), z.parse().unwrap()))).unwrap();
        let mut files: Vec<PathBuf> = std::fs::read_dir(var("OW_PICS")).unwrap().flatten().map(|e| e.path()).collect();
        files.sort();
        let size = (3840, 2160);
        let last = Picture::sized(&bgr(files.last().unwrap()), size);
        // (`OW_VIEW`: the view it was last seen in, as views.json has it, for one the game does not open on the player)
        let kept = std::env::var("OW_VIEW").ok().map(|t| { let n: Vec<f64> = t.split(',').map(|n| n.parse().unwrap()).collect(); View { by: n[0], at: (n[1], n[2]) } });
        let truth = kept.and_then(|v| Some(follow_at(&last, &keys, v, false)?.view)).unwrap_or_else(|| by_sweep(&last, &keys, &AtomicBool::new(false)).unwrap().view);
        let by = truth.by;
        let v = kept.unwrap_or_else(|| held(region, View { by, at: (said.0 - by * 1920.0, said.1 - by * 1080.0) }, size));
        let said = v.to_art((1920.0, 1080.0));
        let q = truth.to_screen(v.to_art((0.0, 0.0)));
        println!("x{:.3}; the view foretold is {:.1},{:.1} px off the last picture's", 1.0 / by, q.0, q.1);
        for f in &files {
            let pic = Picture::sized(&bgr(f), size);
            let (half, per) = ((pic.half.w, pic.half.h), pic.per());
            let window = cv2::hanning(half.0, half.1);
            let seen = pic.seen(&pic.half, &window);
            let at = |v: View| {
                let raw = art_raw(&keys, v, half, per);
                let (clear, on) = line_up_shown(&pic, &raw, v, &seen, &window);
                let q = on.to_screen(v.to_art((0.0, 0.0)));
                format!("clear {clear:.2} {:.0},{:.0} px on, alike {:.2} of {}, zoom {:?}", q.0, q.1, check(&pic, &keys, v).0, check(&pic, &keys, v).1, slope(&pic, &raw))
            };
            let t = Instant::now();
            let (near, borne) = (follow_at(&pic, &keys, v, false).is_some(), borne_out(&pic, &keys, v).is_some());
            let took = t.elapsed();
            let off = |s: &Seen| { let (q, r) = (truth.to_screen(s.view.to_art((0.0, 0.0))), truth.to_screen(s.view.to_art((3840.0, 2160.0)))); q.0.hypot(q.1).max((r.0 - 3840.0).hypot(r.1 - 2160.0)) };
            // (and from places and zooms it isn't at: whatever is believed there must be the view)
            let wrong: Vec<f64> = crate::place::side_by_side(120, 6, |n| {
                let (a, far, zoom) = (n as f64 * 2.399, 3.0 * 1.056f64.powi(n as i32), [1.0, 1.004, 1.01, 0.98][n % 4]);
                let (place, by) = ((said.0 + a.cos() * far, said.1 + a.sin() * far), by * zoom);
                foretold(&pic, &keys, View { by, at: (place.0 - by * 1920.0, place.1 - by * 1080.0) }).map(|s| off(&s))
            }).into_iter().flatten().filter(|o| *o > 8.0).collect();
            println!("  foretold {:?} px off at most; of 120 places and zooms it isn't at, believed wrongly {wrong:.0?} px off", foretold(&pic, &keys, v).map(|s| off(&s)));
            println!("{}: followed {near}, borne out {borne} ({} ms); there {}; a quarter nearer {}; 300 px off {}", f.file_name().unwrap().to_string_lossy(), took.as_millis(), at(v),
                at(View { by: by / 1.25, at: (said.0 - by / 1.25 * 1920.0, said.1 - by / 1.25 * 1080.0) }), at(View { by, at: (v.at.0 + 300.0 * by, v.at.1) }));
        }
    }

    /// `OW_DATA`, `OW_PICS` (folders of pictures, `;` between), `OW_OUT` (pictures of what was found, when set):
    /// every picture looked at against each world, first without anything known, then following on from the last.
    #[test]
    #[ignore]
    fn measure() {
        let var = |k: &str| std::env::var(k).ok();
        let data = PathBuf::from(var("OW_DATA").unwrap());
        let out = var("OW_OUT").map(PathBuf::from);
        let worlds: Vec<World> = world::REGIONS.iter().map(|r| world::load(&data, r, &|_| {}).unwrap()).collect();
        let t = Instant::now();
        let keys: Vec<Keys> = worlds.iter().map(|w| Keys::load_or_make(&data.join("maps").join(w.region.id), Some(&w.art)).unwrap()).collect();
        println!("keys of {} worlds: {:?} ({} points)", keys.len(), t.elapsed(), keys.iter().map(|k| k.points().pts.len()).sum::<usize>());
        let ocr = alogs_sanctum::ocr::OcrService::new(Some("en-US"));
        let mut pics: Vec<PathBuf> = var("OW_PICS").unwrap().split(';').flat_map(|d| std::fs::read_dir(d).unwrap().flatten().map(|e| e.path())).filter(|p| p.extension().is_some_and(|e| e == "png" || e == "jpg")).collect();
        pics.sort();
        let mut last: Option<(usize, View)> = None;
        let mut tally: BTreeMap<String, usize> = BTreeMap::new();
        let (mut errs, mut times) = (vec![], vec![]);
        for p in &pics {
            let m = bgr(p);
            let t = Instant::now();
            let pic = Picture::of(&m);
            let made = t.elapsed();
            // following on: the world and view had
            let follow = last.map(|(i, v)| (i, look(&pic, &keys[i], Some(v))));
            let followed = t.elapsed();
            let cold: Vec<Result<Seen, Miss>> = keys.iter().map(|k| look(&pic, k, None)).collect();
            let all = t.elapsed();
            times.push((made.as_secs_f64(), (followed - made).as_secs_f64(), (all - followed).as_secs_f64()));
            let found: Vec<(usize, Seen)> = cold.iter().enumerate().filter_map(|(i, r)| r.as_ref().ok().map(|s| (i, *s))).collect();
            let name = p.file_name().unwrap().to_string_lossy().to_string();
            let what = match (&found[..], &follow) {
                (_, Some((i, Ok(s)))) => {
                    last = Some((*i, s.view));
                    format!("followed {} by {:.3} agree {}/{} alike {:.2}/{}", worlds[*i].region.name, s.view.by, s.agree, s.matched, s.alike, s.parts)
                }
                ([(i, s)], _) => {
                    last = Some((*i, s.view));
                    format!("found {} by {:.3} agree {}/{} alike {:.2}/{}", worlds[*i].region.name, s.view.by, s.agree, s.matched, s.alike, s.parts)
                }
                ([], _) => {
                    let why: Vec<String> = cold.iter().zip(&worlds).map(|(r, w)| format!("{}:{:?}", w.region.id, r.as_ref().err().unwrap())).collect();
                    format!("none ({}){}", why.join(" "), follow.map(|(_, r)| format!(" following: {:?}", r.err().unwrap())).unwrap_or_default())
                }
                (many, _) => format!("MORE THAN ONE: {:?}", many.iter().map(|(i, s)| (worlds[*i].region.id, s.view)).collect::<Vec<_>>()),
            };
            *tally.entry(what.split(' ').next().unwrap().to_string()).or_default() += 1;
            // the truth where it can be had: the arrow, and the place the game writes
            let mut truth = String::new();
            if let (Some((i, v)), Some(a)) = (last.filter(|_| !what.starts_with("none")), arrow(&m)) {
                let ui = m.h as f64 / 1080.0;
                let (x, y, w, h) = crate::mapcoord::part((m.w as i32, m.h as i32), ui);
                let words = m.roi(x as usize, y as usize, w as usize, h as usize);
                if let Some(said) = crate::mapcoord::read(&ocr, &words, ui).and_then(|c| crate::follow::said_at(&worlds[i], c)) {
                    let s = v.to_screen(said);
                    let off = (s.0 - a.0).hypot(s.1 - a.1) / ui;
                    errs.push(off);
                    let c = crate::mapcoord::read(&ocr, &words, ui).unwrap();
                    truth = format!(" | arrow off by {off:.1} px (1080p): the place written {c:?} is {:.1} right and {:.1} below the arrow at ({:.0}, {:.0}) of {}x{}", (s.0 - a.0) / ui, (s.1 - a.1) / ui, a.0, a.1, m.w, m.h);
                } else {
                    truth = format!(" | arrow at {a:?}, no place read");
                }
            }
            println!("{name}: {what}{truth} | {:.0}+{:.0}+{:.0} ms", made.as_secs_f64() * 1000.0, (followed - made).as_secs_f64() * 1000.0, (all - followed).as_secs_f64() * 1000.0);
            if let (Some(o), Some((i, v))) = (&out, last.filter(|_| !what.starts_with("none"))) {
                squares(&m, &keys[i], v).save(o.join(&name)).unwrap();
            }
        }
        println!("{tally:?}");
        errs.sort_by(f64::total_cmp);
        if !errs.is_empty() {
            println!("arrow off (1080p px), {} pictures: median {:.1}, 90% {:.1}, worst {:.1}", errs.len(), errs[errs.len() / 2], errs[errs.len() * 9 / 10], errs[errs.len() - 1]);
        }
        let mean = |f: fn(&(f64, f64, f64)) -> f64| times.iter().map(f).sum::<f64>() / times.len().max(1) as f64 * 1000.0;
        println!("ms: picture {:.0}, following {:.0}, every world {:.0}", mean(|t| t.0), mean(|t| t.1), mean(|t| t.2));
    }

    /// By hand: glances over recorded pictures of the game's full map (`OW_DATA`, `OW_WORLD`, `OW_FRAMES`, `OW_GAME` as
    /// for `replay`): each picture's middle glanced at from the view the picture before it really showed, against the
    /// view it really shows. How many give a view, how far off it is at the game's picture's corners, by how far the
    /// map had moved and whether its zoom had changed, and what a glance costs.
    #[test]
    #[ignore]
    fn glances() {
        let var = |k: &str| std::env::var(k).ok();
        let data = PathBuf::from(var("OW_DATA").unwrap());
        let region = world::REGIONS.iter().find(|r| r.id == var("OW_WORLD").unwrap()).unwrap();
        let w = world::load(&data, region, &|_| {}).unwrap();
        let keys = Keys::load_or_make(&data.join("maps").join(region.id), Some(&w.art)).unwrap();
        let size: (usize, usize) = var("OW_GAME").map_or((3840, 2160), |g| { let (a, b) = g.split_once('x').unwrap(); (a.parse().unwrap(), b.parse().unwrap()) });
        let beside: Vec<(Keys, (f64, f64))> = world::REGIONS.iter().filter_map(|r| Some((r, region.beside(r)?))).filter(|(r, _)| data.join("maps").join(r.id).join("version.txt").is_file())
            .filter_map(|(r, lies)| { let w = world::load(&data, r, &|_| {}).ok()?; Some((Keys::load_or_make(&data.join("maps").join(r.id), Some(&w.art)).unwrap(), lies)) }).collect();
        let arts: Vec<(&Keys, (f64, f64))> = std::iter::once((&keys, (0.0, 0.0))).chain(beside.iter().map(|b| (&b.0, b.1))).collect();
        let list = std::fs::read_to_string(var("OW_FRAMES").unwrap()).unwrap();
        // the part glanced at: the middle, 47% of the picture's height each way
        let side = (size.1 as f64 * 0.474 / 4.0).round() as usize * 4;
        let origin = (((size.0 - side) / 2) as f64, ((size.1 - side) / 2) as f64);
        let corners = [(0.0, 0.0), (size.0 as f64, 0.0), (0.0, size.1 as f64), (size.0 as f64, size.1 as f64)];
        let off = |truth: View, got: View| corners.iter().map(|c| { let (a, b) = (got.to_screen(truth.to_art(*c)), *c); (a.0 - b.0).hypot(a.1 - b.1) }).fold(0.0, f64::max);
        let mut last: Option<View> = None;
        let mut steady = 0usize;
        // by kind: how many, how many gave a view, how far off those were, how far off the view glanced from was
        let mut kinds: BTreeMap<&str, (usize, Vec<f64>, Vec<f64>)> = BTreeMap::new();
        let mut ms = vec![];
        for line in list.lines().filter(|l| !l.trim().is_empty()) {
            let f: Vec<&str> = line.split(';').collect();
            let truth = (f.len() >= 4).then(|| { let s: f64 = f[1].parse().unwrap(); View { by: 1.0 / s, at: (-f[2].parse::<f64>().unwrap() / s, -f[3].parse::<f64>().unwrap() / s) } });
            let (Some(truth), Some(near)) = (truth, last) else { (last, steady) = (truth, 0); continue };
            let zoomed = (near.by / truth.by - 1.0).abs() > 0.002;
            // how far the map's middle went
            let (a, b) = (near.to_art((size.0 as f64 / 2.0, size.1 as f64 / 2.0)), truth.to_art((size.0 as f64 / 2.0, size.1 as f64 / 2.0)));
            let moved = (a.0 - b.0).hypot(a.1 - b.1) / truth.by;
            let kind = if zoomed { "zoomed" } else if moved < 2.0 { "stood" } else if moved < 150.0 { "moved under 150 px" } else if moved < 400.0 { "moved 150 to 400 px" } else { "moved over 400 px" };
            let m = bgr(Path::new(f[0]));
            // the picture's own pixels a game pixel
            let k = m.w as f64 / size.0 as f64;
            let (x0, y0, pw) = ((origin.0 * k).round() as usize, (origin.1 * k).round() as usize, (side as f64 * k).round() as usize);
            let mut part = Mat { w: pw, h: pw, c: 3, data: Vec::with_capacity(pw * pw * 3) };
            for y in y0..y0 + pw {
                part.data.extend_from_slice(&m.data[(y * m.w + x0) * 3..(y * m.w + x0 + pw) * 3]);
            }
            let t = Instant::now();
            let got = glance(&part, origin, (side, side), &arts, near, zoomed);
            ms.push(t.elapsed().as_secs_f64() * 1000.0);
            let e = kinds.entry(kind).or_default();
            e.0 += 1;
            e.2.push(off(truth, near));
            if let Some(s) = got {
                e.1.push(off(truth, s.view));
                if off(truth, s.view) > 8.0 {
                    let mid = (size.0 as f64 / 2.0, size.1 as f64 / 2.0);
                    let (a, b) = (s.view.to_screen(truth.to_art(mid)), mid);
                    println!("  {kind}: off {:.1} at a corner, {:.1} in the middle; zoom {:.4} of the true one; alike {:.2} of {} parts, parted {}, steady {steady}: {}", off(truth, s.view), (a.0 - b.0).hypot(a.1 - b.1),
                        truth.by / s.view.by, s.alike, s.parts, s.parted, f[0].rsplit('/').next().unwrap());
                }
            }
            steady = if zoomed { 0 } else { steady + 1 };
            last = Some(truth);
        }
        let of = |v: &mut Vec<f64>, share: f64| { v.sort_by(f64::total_cmp); if v.is_empty() { f64::NAN } else { v[((v.len() - 1) as f64 * share) as usize] } };
        for (kind, (n, mut errs, mut from)) in kinds {
            println!("{kind}: {n} glances, {} gave a view; off at the picture's corners (game px): median {:.1}, 90% {:.1}, worst {:.1}, over 8 px {}; the view glanced from was off by {:.0} in the middle, {:.0} at the worst",
                errs.len(), of(&mut errs, 0.5), of(&mut errs, 0.9), of(&mut errs, 1.0), errs.iter().filter(|e| **e > 8.0).count(), of(&mut from, 0.5), of(&mut from, 1.0));
        }
        println!("a glance: median {:.1} ms, 90% {:.1}, worst {:.1}", of(&mut ms, 0.5), of(&mut ms, 0.9), of(&mut ms, 1.0));
    }

    /// By hand: pictures of the game's map at its margins and at its farthest zoom (open water or the dark beyond the
    /// map over much of the picture, a panel of the game's over its right), each followed on from near the view it
    /// really shows, as the watch follows on from where the pins have the map: what each step of a look says.
    /// `OW_DATA`, `OW_WORLD`, `OW_FRAMES` (lines `picture;s;tx;ty`, as `replay`), `OW_GAME`. Never commit the pictures.
    #[test]
    #[ignore]
    fn margins() {
        let var = |k: &str| std::env::var(k).ok();
        let data = PathBuf::from(var("OW_DATA").unwrap());
        let region = world::REGIONS.iter().find(|r| r.id == var("OW_WORLD").unwrap()).unwrap();
        let w = world::load(&data, region, &|_| {}).unwrap();
        let keys = Keys::load_or_make(&data.join("maps").join(region.id), Some(&w.art)).unwrap();
        let size: (usize, usize) = var("OW_GAME").map_or((3840, 2160), |g| { let (a, b) = g.split_once('x').unwrap(); (a.parse().unwrap(), b.parse().unwrap()) });
        let list = std::fs::read_to_string(var("OW_FRAMES").unwrap()).unwrap();
        let off = |v: View, t: View| [(0.0, 0.0), (size.0 as f64, 0.0), (0.0, size.1 as f64), (size.0 as f64, size.1 as f64), (size.0 as f64 / 2.0, size.1 as f64 / 2.0)].into_iter()
            .map(|q| { let s = v.to_screen(t.to_art(q)); (s.0 - q.0).hypot(s.1 - q.1) }).fold(0.0, f64::max);
        let told = |s: Option<Seen>, t: View| s.map_or("none".to_string(), |s| format!("{:.1} px off (alike {:.2} of {}, parted {})", off(s.view, t), s.alike, s.parts, s.parted));
        let (mut all, mut followed, mut worst, mut found) = (0usize, [0usize; 4], 0.0f64, 0usize);
        let (mut tried, mut taken, mut wrong, mut astray, mut found_off) = (0usize, 0usize, 0usize, 0.0f64, 0.0f64);
        for line in list.lines().filter(|l| !l.trim().is_empty()) {
            let f: Vec<&str> = line.split(';').collect();
            if f.len() < 4 {
                continue;
            }
            let s: f64 = f[1].parse().unwrap();
            let truth = View { by: 1.0 / s, at: (-f[2].parse::<f64>().unwrap() / s, -f[3].parse::<f64>().unwrap() / s) };
            let m = bgr(Path::new(f[0]));
            let plain = Picture::sized(&m, size);
            let came = menus(&plain, &[(&keys, truth)]);
            let pic = Picture::sized(&m, size).under(&came);
            let (pw, ph, per) = (pic.half.w, pic.half.h, pic.per());
            let window = cv2::hanning(pw, ph);
            let seen = pic.seen(&pic.half, &window);
            let (alike, parts) = check(&pic, &keys, truth);
            let on_art = (0..pw * ph).filter(|i| { let (ax, ay) = truth.to_art((((i % pw) as f64 + 0.5) * per, ((i / pw) as f64 + 0.5) * per)); ax >= 0.0 && ay >= 0.0 && ax < keys.size.0 as f64 && ay < keys.size.1 as f64 }).count();
            println!("{}: x{:.3} at ({:.0}, {:.0}); the art is {:.0}% of the picture; a menu over {} of {} squares; at the view itself the art is alike in {alike:.2} of {parts} squares",
                Path::new(f[0]).file_name().unwrap().to_string_lossy(), s, truth.at.0, truth.at.1, 100.0 * on_art as f64 / (pw * ph) as f64, came.1.iter().filter(|u| **u).count(), came.1.len());
            all += 1;
            for (k, (what, d)) in [("at the view", (0.0, 0.0)), ("12 px off", (10.0, -7.0)), ("40 px off", (-31.0, 25.0)), ("90 px off", (70.0, 56.0))].into_iter().enumerate() {
                let near = View { by: truth.by, at: (truth.at.0 + d.0 * truth.by, truth.at.1 + d.1 * truth.by) };
                let (response, moved) = line_up(&keys, near, &seen, per, &window);
                let raw = art_raw(&keys, moved, (pw, ph), per);
                let (clear, v) = line_up_shown(&pic, &raw, moved, &seen, &window);
                let halves = apart(&pic, &raw);
                let trimmed = trim(&pic, &keys, v);
                let by_windows = zoomed(&pic, &keys, v, &seen, &window);
                let (a2, p2) = check(&pic, &keys, v);
                let t = Instant::now();
                let settled = follow(&pic, &keys, near, true);
                let ms = t.elapsed().as_secs_f64() * 1000.0;
                let unsettled = follow(&pic, &keys, near, false);
                if let Some(s) = &settled {
                    followed[k] += 1;
                    worst = worst.max(off(s.view, truth));
                }
                println!("   {what:11}: lined up {response:.2}, then {clear:.2} and {:.1} px off, alike {a2:.2} of {p2}; halves: zoom {} off; parts say {}, windows {}; followed (zoom known): {} in {ms:.0} ms; (zoom not known): {}",
                    off(v, truth), halves.map_or("-".to_string(), |d| format!("{:.2}% ({:.2} px)", 100.0 * d.0 / d.1, d.0)), trimmed.map_or("nothing".to_string(), |v| format!("{:.1} px off", off(v, truth))),
                    by_windows.map_or("nothing".to_string(), |v| format!("{:.1} px off", off(v, truth))), told(settled, truth), told(unsettled, truth));
            }
            // what the small windows say of a zoom that is right, and of one a little off (lined up first)
            let mid0 = truth.to_art((size.0 as f64 / 2.0, size.1 as f64 / 2.0));
            let says: Vec<String> = [1.0, 1.004, 0.99, 1.02].into_iter().map(|k| {
                let near = View { by: truth.by * k, at: (mid0.0 - truth.by * k * size.0 as f64 / 2.0, mid0.1 - truth.by * k * size.1 as f64 / 2.0) };
                let moved = line_up(&keys, near, &seen, per, &window).1;
                let raw = art_raw(&keys, moved, (pw, ph), per);
                let t = Instant::now();
                let said = slope(&pic, &raw);
                let ms = t.elapsed().as_secs_f64() * 1000.0;
                let halves = apart(&pic, &raw);
                format!("{:+.1}%: windows {} [{ms:.0} ms], halves {}", 100.0 * (k - 1.0), said.map_or("-".to_string(), |s| format!("{:+.2}% ({} of {}, {:.0} px out)", 100.0 * s.0, s.1, s.2, s.3)), halves.map_or("-".to_string(), |d| format!("{:+.2}%", 100.0 * d.0 / d.1)))
            }).collect();
            println!("   the zoom of the art drawn, off by {}", says.join("; "));
            // and of a view that is not the picture's at all: how many of the windows agree there
            let wrongly: Vec<String> = [(37.0, -23.0), (-90.0, 60.0), (500.0, 300.0)].into_iter().map(|d: (f64, f64)| {
                let near = View { by: truth.by, at: (truth.at.0 + d.0 * truth.by, truth.at.1 + d.1 * truth.by) };
                let raw = art_raw(&keys, near, (pw, ph), per);
                let (alike, parts) = check(&pic, &keys, near);
                format!("{:.0} px off: {}, alike {alike:.2} of {parts}", d.0.hypot(d.1), slope(&pic, &raw).map_or("-".to_string(), |s| format!("{} of {} agree", s.1, s.2)))
            }).collect();
            println!("   the windows where the art is not lined up: {}", wrongly.join("; "));
            // from a view that is not the picture's: far off, or at another zoom (about the picture's middle). What is
            // followed to from there must be the picture's view all the same, or nothing.
            let mid = truth.to_art((size.0 as f64 / 2.0, size.1 as f64 / 2.0));
            let zoomed = |k: f64| View { by: truth.by * k, at: (mid.0 - truth.by * k * size.0 as f64 / 2.0, mid.1 - truth.by * k * size.1 as f64 / 2.0) };
            let wrongs = [("250 px off", View { by: truth.by, at: (truth.at.0 + 210.0 * truth.by, truth.at.1 - 140.0 * truth.by) }), ("600 px off", View { by: truth.by, at: (truth.at.0 - 520.0 * truth.by, truth.at.1 + 300.0 * truth.by) }),
                ("1300 px off", View { by: truth.by, at: (truth.at.0 + 1100.0 * truth.by, truth.at.1 + 700.0 * truth.by) }), ("zoom 0.4% off", zoomed(1.004)), ("zoom 1% off", zoomed(0.99)), ("zoom 2% off", zoomed(1.02)), ("zoom 5% off", zoomed(0.95)), ("zoom 9% off", zoomed(1.0887))];
            for (what, near) in wrongs {
                for known in [true, false] {
                    tried += 1;
                    if let Some(s) = follow(&pic, &keys, near, known) {
                        let e = off(s.view, truth);
                        taken += 1;
                        astray = astray.max(e);
                        if e > 6.0 {
                            wrong += 1;
                            println!("   WRONG from {what} (zoom {}): {e:.1} px off, zoom x{:.4} of the true one (alike {:.2} of {}, parted {}, lined up {:.2})", if known { "known" } else { "not known" }, truth.by / s.view.by, s.alike, s.parts, s.parted, s.clear);
                        }
                    }
                }
            }
            let t = Instant::now();
            let got = find(&pic, &keys, Some(truth));
            let ms = t.elapsed().as_secs_f64() * 1000.0;
            found += usize::from(got.is_ok());
            if let Ok(s) = &got {
                found_off = found_off.max(off(s.view, truth));
            }
            println!("   found: {} in {ms:.0} ms", match got { Ok(s) => told(Some(s), truth), Err(why) => format!("{why:?}") });
        }
        println!("{all} pictures; followed from at the view {}, 12 px off {}, 40 px off {}, 90 px off {} (the worst {worst:.1} px off); found {found} (the worst {found_off:.1} px off)", followed[0], followed[1], followed[2], followed[3]);
        println!("from a view not the picture's (far off, or another zoom): {tried} tried, {taken} followed to a view, {wrong} of them over 6 px from the picture's (the worst {astray:.1})");
    }

    /// By hand: recorded pictures of the game's full map, in the order they were taken, looked at as the watch looks
    /// (followed on from the view had, else found), each against the view it really shows. `OW_DATA`, `OW_WORLD`,
    /// `OW_FRAMES`: a file of lines `picture;s;tx;ty` (a game pixel = an art pixel x s + (tx, ty), the game `OW_GAME`
    /// across and down, "3840x2160"; the pictures may be smaller, as the watch's reader brings them); a line with no
    /// numbers is a picture whose view is not known. Never commit the pictures.
    #[test]
    #[ignore]
    fn replay() {
        let var = |k: &str| std::env::var(k).ok();
        let data = PathBuf::from(var("OW_DATA").unwrap());
        let region = world::REGIONS.iter().find(|r| r.id == var("OW_WORLD").unwrap()).unwrap();
        let w = world::load(&data, region, &|_| {}).unwrap();
        let keys = Keys::load_or_make(&data.join("maps").join(region.id), Some(&w.art)).unwrap();
        let size: (usize, usize) = var("OW_GAME").map_or((3840, 2160), |g| { let (a, b) = g.split_once('x').unwrap(); (a.parse().unwrap(), b.parse().unwrap()) });
        let list = std::fs::read_to_string(var("OW_FRAMES").unwrap()).unwrap();
        // the worlds beside it on the game's map, as the watch has them
        let beside: Vec<(World, Keys, (f64, f64))> = world::REGIONS.iter().filter_map(|r| Some((r, region.beside(r)?))).filter(|(r, _)| data.join("maps").join(r.id).join("version.txt").is_file())
            .filter_map(|(r, lies)| { let w = world::load(&data, r, &|_| {}).ok()?; let k = Keys::load_or_make(&data.join("maps").join(r.id), Some(&w.art)).unwrap(); Some((w, k, lies)) }).collect();
        println!("beside {}: {:?}", region.name, beside.iter().map(|b| (b.0.region.name, b.2)).collect::<Vec<_>>());
        let mut by_world = 0usize;
        let mut had: Option<View> = None;
        let mut settled = (false, 0u8);
        let (mut icons, mut free) = (Icons::default(), Arc::new(HashSet::new()));
        let (mut asked_ms, mut shares) = (vec![], BTreeMap::<String, (usize, usize, usize, usize)>::new());
        let out = var("OW_OUT").map(PathBuf::from);
        let mut n = 0usize;
        let (mut errs, mut ms) = (vec![], vec![]);
        let mut tally: BTreeMap<String, usize> = BTreeMap::new();
        let (mut shown_last, mut flips, mut wrong) = (false, 0usize, 0usize);
        for line in list.lines().filter(|l| !l.trim().is_empty()) {
            let f: Vec<&str> = line.split(';').collect();
            let truth = (f.len() >= 4).then(|| { let s: f64 = f[1].parse().unwrap(); View { by: 1.0 / s, at: (-f[2].parse::<f64>().unwrap() / s, -f[3].parse::<f64>().unwrap() / s) } });
            let mut m = bgr(Path::new(f[0]));
            // (OW_SWAP: recorded with red and blue the other way round)
            if var("OW_SWAP").is_some() {
                m.data.chunks_exact_mut(3).for_each(|p| p.swap(0, 2));
            }
            // OW_PINS: our own pins as they would be over the map now (those of the view the last look gave), drawn
            // into the picture as a copy of the screen has them, and told to the look as the watch is told
            let ours: Vec<(f32, f32)> = match (var("OW_PINS"), had) {
                (Some(_), Some(v)) => w.pins.iter().enumerate().filter(|(i, p)| p.layer != "aniimo" && free.contains(i)).map(|(_, p)| v.to_screen((f64::from(p.x), f64::from(p.y))))
                    .filter(|q| q.0 >= 0.0 && q.1 >= 0.0 && q.0 < size.0 as f64 && q.1 < size.1 as f64 && !covered(*q, size)).map(|q| (q.0 as f32, q.1 as f32)).collect(),
                _ => vec![],
            };
            let pin = 16.0 * size.1 as f64 / 1080.0;
            let scale = m.w as f64 / size.0 as f64;
            for (i, &(x, y)) in ours.iter().enumerate() {
                let (x0, y0, x1, y1) = (((f64::from(x) - pin / 2.0) * scale) as i64, ((f64::from(y) - pin / 2.0) * scale) as i64, ((f64::from(x) + pin / 2.0) * scale) as i64, ((f64::from(y) + pin / 2.0) * scale) as i64);
                for py in y0.max(0)..=y1.min(m.h as i64 - 1) {
                    for px in x0.max(0)..=x1.min(m.w as i64 - 1) {
                        let edge = px == x0 || px == x1 || py == y0 || py == y1;
                        let v = if edge { 30 } else if i % 3 == 0 { 250 } else if i % 3 == 1 { 90 } else { 170 };
                        let k = (py as usize * m.w + px as usize) * 3;
                        m.data[k..k + 3].copy_from_slice(&[v, v, if i % 2 == 0 { v } else { 255 - v }]);
                    }
                }
            }
            let t = Instant::now();
            let pic = if var("OW_PINS").as_deref() == Some("told") { Picture::sized(&m, size).without(&ours, (pin * 0.6) as f32) } else { Picture::sized(&m, size) };
            // (as the watch's own thread looks: the art it was lined up by last first, then the others)
            let on = |v: View, lies: (f64, f64)| View { by: v.by, at: (v.at.0 + lies.0, v.at.1 + lies.1) };
            let arts: Vec<(&Keys, (f64, f64))> = std::iter::once((&keys, (0.0, 0.0))).chain(beside.iter().map(|b| (&b.1, b.2))).collect();
            let first = by_world.min(arts.len() - 1);
            let near = had.filter(|_| var("OW_COLD").is_none());
            let mut got = super::watch_look(&pic, arts[first].0, near.map(|v| on(v, arts[first].1)), settled.0, size).map(|s| (first, s));
            if got.is_err() {
                for (i, (art, lies)) in arts.iter().enumerate().filter(|(i, _)| *i != first) {
                    if let Ok(s) = find(&pic, art, near.map(|v| on(v, *lies))) {
                        got = Ok((i, s));
                        break;
                    }
                }
            }
            by_world = got.as_ref().map_or(first, |g| g.0);
            let got = got.map(|(i, s)| Seen { view: on(s.view, (-arts[i].1.0, -arts[i].1.1)), ..s });
            let took = t.elapsed().as_secs_f64() * 1000.0;
            ms.push(took);
            let name = Path::new(f[0]).file_name().unwrap().to_string_lossy().to_string();
            let off = |v: View, t: View| [(0.0, 0.0), (size.0 as f64, 0.0), (0.0, size.1 as f64), (size.0 as f64, size.1 as f64), (size.0 as f64 / 2.0, size.1 as f64 / 2.0)].into_iter()
                .map(|q| { let s = v.to_screen(t.to_art(q)); (s.0 - q.0).hypot(s.1 - q.1) }).fold(0.0, f64::max);
            let (what, shown) = match &got {
                Ok(s) => {
                    settled = match (s.parted, had) {
                        (true, _) => (true, 0),
                        (false, Some(h)) if (h.by / s.view.by - 1.0).abs() < 1e-6 => (settled.0 || settled.1 >= 2, settled.1.saturating_add(1)),
                        _ => (false, 0),
                    };
                    had = Some(s.view);
                    // which pins the game's own map shows itself
                    let t = Instant::now();
                    (icons, free) = icons.clone().after(region.id, &w, &pic, &keys, s.view, &free, false, Ours::Here, Instant::now(), None);
                    asked_ms.push(t.elapsed().as_secs_f64() * 1000.0);
                    let zoom = format!("x{:.2}", 1.0 / s.view.by);
                    if var("OW_MINT").is_some() {
                        // by chance: places a little off every pin of the game's, where no icon is
                        let (mut asked, mut wrong) = (0, 0);
                        for p in w.pins.iter().filter(|p| p.marked()) {
                            let q = s.view.to_screen((f64::from(p.x), f64::from(p.y)));
                            for d in [(37.0, 11.0), (-29.0, 23.0), (17.0, -41.0), (-13.0, -31.0)] {
                                let at = (q.0 * pic.f + d.0, q.1 * pic.f + d.1);
                                if at.0 > 0.0 && at.1 > 0.0 && at.0 < pic.fine.w as f64 && at.1 < pic.fine.h as f64 && !pic.left_out((at.0 / pic.f, at.1 / pic.f)) {
                                    (asked, wrong) = (asked + 1, wrong + usize::from(is_tick(tick_at(&pic.fine, at))));
                                }
                            }
                        }
                        println!("CHANCE {asked} {wrong}");
                        println!("TICKED {} of {} the game shows", ticked(&pic, s.view, &w, &icons).len(), icons.shown.values().filter(|s| **s).count());
                        // each pin the game shows: where the mint near it lies (`fine` pixels), and how much
                        for (i, p) in w.pins.iter().enumerate().filter(|(i, p)| p.marked() && icons.shown.get(i) == Some(&true)) {
                            let q = s.view.to_screen((f64::from(p.x), f64::from(p.y)));
                            if q.0 < 0.0 || q.1 < 0.0 || q.0 >= size.0 as f64 || q.1 >= size.1 as f64 || covered(q, size) || covered((q.0 + TICK / pic.f, q.1 + TICK / pic.f), size) {
                                continue;
                            }
                            let got = tick_at(&pic.fine, (q.0 * pic.f, q.1 * pic.f));
                            println!("MINT {zoom} {} {:.2} {:.2} {:.1} {i} {} {} {:.0},{:.0}", u8::from(is_tick(got)), got.0, got.1, got.2, w.kinds[p.kind].name.replace(' ', "_"), Path::new(f[0]).file_name().unwrap().to_string_lossy(), q.0 * pic.f, q.1 * pic.f);
                        }
                    }
                    let tally = shares.entry(zoom).or_default();
                    for (i, p) in w.pins.iter().enumerate().filter(|(_, p)| p.layer != "aniimo") {
                        let q = s.view.to_screen((f64::from(p.x), f64::from(p.y)));
                        if q.0 < 0.0 || q.1 < 0.0 || q.0 >= size.0 as f64 || q.1 >= size.1 as f64 || covered(q, size) {
                            continue;
                        }
                        match (p.marked(), free.contains(&i)) {
                            (true, true) => tally.0 += 1,
                            (true, false) => tally.1 += 1,
                            (false, true) => tally.2 += 1,
                            (false, false) => tally.3 += 1,
                        }
                    }
                    n += 1;
                    let told = menus(&pic, &[(&keys, s.view)]);
                    if told.1.iter().any(|u| *u) {
                        println!("   menus: {} of {} squares, {} across: {}", told.1.iter().filter(|u| **u).count(), told.1.len(), told.0,
                            told.1.chunks(told.0).map(|row| row.iter().map(|u| if *u { '#' } else { '.' }).collect::<String>()).collect::<Vec<_>>().join(" "));
                    }
                    if let Some(o) = out.as_ref().filter(|_| n % 40 == 1) {
                        // the picture with a ring at each pin: green where we draw, red where the game shows its own
                        let scale = m.w as f64 / size.0 as f64;
                        let mut img = image::RgbImage::from_fn(m.w as u32, m.h as u32, |x, y| { let i = (y as usize * m.w + x as usize) * 3; image::Rgb([m.data[i + 2], m.data[i + 1], m.data[i]]) });
                        for (i, p) in w.pins.iter().enumerate().filter(|(_, p)| p.layer != "aniimo") {
                            let q = s.view.to_screen((f64::from(p.x), f64::from(p.y)));
                            let (cx, cy) = (q.0 * scale, q.1 * scale);
                            for a in 0..40 {
                                let (x, y) = (cx + 5.0 * (f64::from(a) * 0.157).cos(), cy + 5.0 * (f64::from(a) * 0.157).sin());
                                if x >= 0.0 && y >= 0.0 && (x as u32) < img.width() && (y as u32) < img.height() {
                                    img.put_pixel(x as u32, y as u32, if free.contains(&i) { image::Rgb([0, 230, 0]) } else { image::Rgb([255, 0, 0]) });
                                }
                            }
                        }
                        img.save(o.join(Path::new(f[0]).file_name().unwrap())).unwrap();
                    }
                    let e = truth.map(|t| off(s.view, t));
                    if let Some(e) = e {
                        errs.push(e);
                        wrong += usize::from(e > 8.0);
                    }
                    (format!("{} x{:.3} alike {:.2}/{}{}{} agree {}/{}{}", if s.followed { "followed" } else { "found" }, 1.0 / s.view.by, s.alike, s.parts, if s.parted { " parted" } else { "" },
                        if by_world > 0 { format!(" by {}", beside[by_world - 1].0.region.name) } else { String::new() }, s.agree, s.matched, e.map_or(String::new(), |e| format!(" off {e:.1} px{}", if e > 8.0 { " WRONG" } else { "" }))), true)
                }
                Err(why) => {
                    had = None;
                    (format!("miss {why:?}{}", truth.map_or(String::new(), |t| { let (a, p) = check(&pic, &keys, t); format!(" (the true view x{:.3}: alike {a:.2}/{p})", 1.0 / t.by) })), false)
                }
            };
            *tally.entry(what.split(' ').take(if shown { 1 } else { 2 }).collect::<Vec<_>>().join(" ")).or_default() += 1;
            flips += usize::from(shown != shown_last);
            shown_last = shown;
            println!("{name}: {what} | {took:.0} ms");
        }
        errs.sort_by(f64::total_cmp);
        ms.sort_by(f64::total_cmp);
        println!("{tally:?}; shown or hidden changed {flips} times");
        if !errs.is_empty() {
            println!("off (game px, worst of the corners and the middle), {} shown with a known view: median {:.1}, 90% {:.1}, worst {:.1}; over 8 px: {wrong}", errs.len(), errs[errs.len() / 2], errs[errs.len() * 9 / 10], errs[errs.len() - 1]);
        }
        println!("a look: median {:.0} ms, 90% {:.0} ms, worst {:.0} ms", ms[ms.len() / 2], ms[ms.len() * 9 / 10], ms[ms.len() - 1]);
        asked_ms.sort_by(f64::total_cmp);
        if !asked_ms.is_empty() {
            println!("telling the game's own icons: median {:.1} ms, 90% {:.1} ms", asked_ms[asked_ms.len() / 2], asked_ms[asked_ms.len() * 9 / 10]);
        }
        for (zoom, (mf, mt, of, ot)) in shares {
            println!("{zoom}: pins the game has a mark for: {mf} drawn, {mt} left to the game's own icon ({:.0}%); others: {of} drawn, {ot} left ({:.0}%)", 100.0 * mt as f64 / (mf + mt).max(1) as f64, 100.0 * ot as f64 / (of + ot).max(1) as f64);
        }
    }

    /// By hand, with the game open on its full map: the picture the watch's reader brings (averaged down by the card)
    /// beside the whole one made small here, as up to now: how far the gray a look uses is off and where, the view
    /// found in each, and how far each puts the player's arrow from the place the game writes. The two are the app's
    /// copies for two readers and need not be of the same moment (the map's icons move a little): the whole one read
    /// again 40 ms later being the same tells only that the map was not being dragged. `OW_DATA`, `OW_WORLD` (a
    /// world's id), `OW_SECONDS` (20). Astra at 4K, 21 Dec 2026: 17 pairs, a view in both each time, 2.5 game pixels
    /// apart at the corners usually and 5.7 at most; the arrow 26.4 game pixels from the written place by the whole
    /// picture's view and 26.0 by the small one's; the picture made ready in 2.6 ms where the whole one took 101.
    #[test]
    #[ignore]
    fn small_reader() {
        use alogs_sanctum::capture::GameWindow;
        crate::true_pixels();
        let var = |k: &str| std::env::var(k).ok();
        let secs: u64 = var("OW_SECONDS").and_then(|s| s.parse().ok()).unwrap_or(20);
        let data = PathBuf::from(var("OW_DATA").unwrap());
        let region = world::REGIONS.iter().find(|r| r.id == var("OW_WORLD").unwrap()).unwrap();
        let world = world::load(&data, region, &|_| {}).unwrap();
        let keys = Keys::load_or_make(&data.join("maps").join(region.id), Some(&world.art)).unwrap();
        let ocr = alogs_sanctum::ocr::OcrService::new(Some("en-US"));
        let mut game = GameWindow::default();
        game.refresh("Aniimo");
        let (_, _, w, h) = game.client;
        let size = (w as usize, h as usize);
        let ui = size.1 as f64 / 1080.0;
        let (mut big, mut small) = (crate::part::Part::new(5), crate::part::Part::new(6));
        let corners = |a: View, b: View| [(0.0, 0.0), (size.0 as f64, size.1 as f64)].iter().map(|&q| { let p = a.to_screen(b.to_art(q)); (p.0 - q.0).hypot(p.1 - q.1) }).fold(0.0, f64::max);
        let truth = |m: &Mat, v: View| {
            let a = arrow(m)?;
            let (x, y, pw, ph) = crate::mapcoord::part((m.w as i32, m.h as i32), ui);
            let said = crate::mapcoord::read(&ocr, &m.roi(x as usize, y as usize, pw as usize, ph as usize), ui).and_then(|c| crate::follow::said_at(&world, c))?;
            let s = v.to_screen(said);
            Some((s.0 - a.0).hypot(s.1 - a.1))
        };
        let t0 = Instant::now();
        let (mut came, mut pairs, mut same, mut mean, mut over2, mut over8, mut worst) = ((0, 0), 0u32, 0u32, 0.0, 0.0, 0.0, 0u8);
        let (mut apart, mut off_whole, mut off_small, mut moved, mut one_only) = (vec![], vec![], vec![], vec![], 0);
        let mut first = true;
        while t0.elapsed() < Duration::from_secs(secs) {
            std::thread::sleep(Duration::from_millis(120));
            let (Some(a), Some(b)) = (big.whole(game.handle, 0), small.whole(game.handle, shrink(size.0))) else { continue };
            std::thread::sleep(Duration::from_millis(40));
            let Some(a2) = big.whole(game.handle, 0) else { continue };
            let pa = Picture::of(&a);
            let va = find(&pa, &keys, None);
            if a.data != a2.data {
                // not the same moment: what a moment does to the view of the whole picture
                if let (Ok(x), Ok(y)) = (&va, find(&Picture::of(&a2), &keys, None)) {
                    moved.push(corners(x.view, y.view));
                }
                continue;
            }
            came = (b.w, b.h);
            let pb = Picture::sized(&b, size);
            let (ga, gb) = (pa.gray_data(), pb.gray_data());
            pairs += 1;
            same += u32::from(ga == gb);
            let n = ga.len() as f64;
            let d: Vec<u8> = ga.iter().zip(gb).map(|(x, y)| x.abs_diff(*y)).collect();
            mean += d.iter().map(|&v| f64::from(v)).sum::<f64>() / n;
            over2 += d.iter().filter(|&&v| v > 2).count() as f64 / n;
            over8 += d.iter().filter(|&&v| v > 8).count() as f64 / n;
            worst = worst.max(*d.iter().max().unwrap());
            if first {
                first = false;
                let big8: Vec<(usize, usize)> = d.iter().enumerate().filter(|(_, v)| **v > 8).map(|(i, _)| (i % LOOK_W, i / LOOK_W)).collect();
                if !big8.is_empty() {
                    println!("off by more than 8 in {} pixels of the first pair, within x {}..{} y {}..{} of {}x{}", big8.len(), big8.iter().map(|p| p.0).min().unwrap(), big8.iter().map(|p| p.0).max().unwrap(),
                        big8.iter().map(|p| p.1).min().unwrap(), big8.iter().map(|p| p.1).max().unwrap(), LOOK_W, ga.len() / LOOK_W);
                }
            }
            match (va, find(&pb, &keys, None)) {
                (Ok(x), Ok(y)) => {
                    apart.push(corners(x.view, y.view));
                    if let (Some(ta), Some(tb)) = (truth(&a, x.view), truth(&a, y.view)) {
                        off_whole.push(ta);
                        off_small.push(tb);
                    }
                }
                (Err(_), Err(_)) => {}
                (x, y) => {
                    one_only += 1;
                    println!("one only: whole {x:?}, small {y:?}");
                }
            }
        }
        let n = f64::from(pairs.max(1));
        let say = |v: &mut Vec<f64>| { v.sort_by(f64::total_cmp); if v.is_empty() { "none".to_string() } else { format!("{:.1} usually, {:.1} at most ({})", v[v.len() / 2], v[v.len() - 1], v.len()) } };
        println!("{}x{} game, the small picture came {}x{}: {pairs} still pairs", size.0, size.1, came.0, came.1);
        println!("the gray a look uses: the same in {same}; off by {:.3} of 255 on average, by more than 2 in {:.3}% of it, by more than 8 in {:.3}%, {worst} at most", mean / n, over2 / n * 100.0, over8 / n * 100.0);
        println!("the views of the whole and the small picture, game pixels apart at the corners: {}; a view in one only: {one_only}", say(&mut apart));
        println!("the views of two whole pictures a moment apart: {}", say(&mut moved));
        println!("the arrow from the place the game writes, game pixels: by the whole picture's view {}; by the small one's {}", say(&mut off_whole), say(&mut off_small));
    }

    /// By hand, with the game open on its full map, nothing dragged: what the parts of a look cost, how much the
    /// picture changes from read to read on its own (the map's icons move), and how much a drag of 1, 2 and 4 game
    /// pixels changes it (the whole picture moved that much and made small here). `OW_DATA`, `OW_WORLD`.
    #[test]
    #[ignore]
    fn look_parts() {
        use alogs_sanctum::capture::GameWindow;
        crate::true_pixels();
        let var = |k: &str| std::env::var(k).ok();
        let data = PathBuf::from(var("OW_DATA").unwrap());
        let region = world::REGIONS.iter().find(|r| r.id == var("OW_WORLD").unwrap()).unwrap();
        let world = world::load(&data, region, &|_| {}).unwrap();
        let keys = Keys::load_or_make(&data.join("maps").join(region.id), Some(&world.art)).unwrap();
        let mut game = GameWindow::default();
        game.refresh("Aniimo");
        let (_, _, w, h) = game.client;
        let size = (w as usize, h as usize);
        let (mut big, mut small) = (crate::part::Part::new(5), crate::part::Part::new(6));
        let read = |p: &mut crate::part::Part, s: u8| loop {
            if let Some(m) = p.whole(game.handle, s) { break m; }
            std::thread::sleep(Duration::from_millis(30));
        };
        let first = read(&mut small, shrink(size.0));
        let ms = |t: Instant, n: u32| t.elapsed().as_secs_f64() * 1000.0 / f64::from(n);
        const N: u32 = 30;
        let t = Instant::now();
        for _ in 0..N { std::hint::black_box(Picture::sized(&first, size)); }
        let made = ms(t, N);
        let pic = Picture::sized(&first, size);
        let seen0 = find(&pic, &keys, None).expect("no view of the full map");
        let v = seen0.view;
        let (pw, ph) = (pic.half.w, pic.half.h);
        let t = Instant::now();
        for _ in 0..N { std::hint::black_box(cv2::hanning(pw, ph)); }
        let hann = ms(t, N);
        let window = cv2::hanning(pw, ph);
        let seen = {
            let mut m = MatF::new(pw, ph, 1);
            let mean = pic.half.data.iter().map(|&v| f64::from(v)).sum::<f64>() / (pw * ph) as f64;
            for (i, v) in pic.half.data.iter().enumerate() { m.data[i] = ((f64::from(*v) - mean) * f64::from(window.data[i])) as f32; }
            m
        };
        let t = Instant::now();
        for _ in 0..N { std::hint::black_box(art_at(&keys, v, (pw, ph), pic.per(), &window)); }
        let art = ms(t, N);
        let drawn = art_at(&keys, v, (pw, ph), pic.per(), &window);
        let t = Instant::now();
        for _ in 0..N { std::hint::black_box(crate::lineup::moved(&drawn, &seen)); }
        let phase = ms(t, N);
        let t = Instant::now();
        for _ in 0..N { std::hint::black_box(check(&pic, &keys, v)); }
        let checked = ms(t, N);
        let t = Instant::now();
        for _ in 0..N { std::hint::black_box(follow(&pic, &keys, v, true)); }
        let all = ms(t, N);
        println!("a look, {pw}x{ph}: the picture made ready {made:.2} ms, the window {hann:.2}, the art drawn {art:.2}, lined up {phase:.2}, checked {checked:.2}; following in all {all:.2} ms");
        // read to read, nothing dragged: samples (every second pixel each way, green) off by more than 8, 16, 32
        let over = |a: &Mat, b: &Mat| {
            let mut n = [0usize; 3];
            let mut squares = std::collections::BTreeSet::new();
            for y in (0..a.h).step_by(2) {
                for x in (0..a.w).step_by(2) {
                    let i = (y * a.w + x) * 3 + 1;
                    let d = a.data[i].abs_diff(b.data[i]);
                    n[0] += usize::from(d > 8);
                    n[1] += usize::from(d > 16);
                    n[2] += usize::from(d > 32);
                    if d > 16 { squares.insert((x / 60, y / 60)); }
                }
            }
            (n, squares.len())
        };
        let mut still: Vec<([usize; 3], usize)> = vec![];
        let t0 = Instant::now();
        while t0.elapsed() < Duration::from_secs(12) {
            std::thread::sleep(Duration::from_millis(60));
            if let Some(m) = small.whole(game.handle, shrink(size.0)) { still.push(over(&first, &m)); }
        }
        still.sort();
        let at = |q: usize| still[(still.len() - 1) * q / 100];
        println!("read to read, {} pictures against the first, of {} samples: off by more than 8/16/32 in {:?} usually, {:?} for 1 in 10, {:?} at most (squares of 60 touched)", still.len(), first.w * first.h / 4, at(50), at(90), at(100));
        // a drag: the whole picture moved by so many of the game's pixels, made small the same way
        let whole = read(&mut big, 0);
        let f = (whole.w / first.w).max(1);
        let boxed = |dx: usize| {
            let (sw, sh) = (whole.w / f - 2, whole.h / f - 2);
            let mut data = vec![0u8; sw * sh * 3];
            for y in 0..sh {
                for x in 0..sw {
                    for c in 0..3 {
                        let sum: u32 = (0..f * f).map(|j| u32::from(whole.data[((y * f + j / f + dx) * whole.w + x * f + j % f + dx) * 3 + c])).sum();
                        data[(y * sw + x) * 3 + c] = ((sum + (f * f / 2) as u32) / (f * f) as u32) as u8;
                    }
                }
            }
            Mat { w: sw, h: sh, c: 3, data }
        };
        let base = boxed(0);
        for dx in [1usize, 2, 4, 8] {
            println!("dragged {dx} game pixels each way: {:?}", over(&base, &boxed(dx)));
        }
    }

    /// By hand, with the game open: what reading the watch's picture costs this thread, and telling it from the last.
    #[test]
    #[ignore]
    fn read_cost() {
        use alogs_sanctum::capture::GameWindow;
        crate::true_pixels();
        let mut game = GameWindow::default();
        game.refresh("Aniimo");
        let (_, _, w, _) = game.client;
        let mut reader = crate::part::Part::new(5);
        let (mut last, mut reads, mut tells, mut got) = (None::<Mat>, vec![], vec![], 0);
        for _ in 0..150 {
            std::thread::sleep(Duration::from_millis(60));
            let (t, c) = (Instant::now(), crate::cost::thread_time());
            let m = reader.whole(game.handle, shrink(w as usize));
            let (dt, dc) = (t.elapsed(), crate::cost::thread_time() - c);
            let Some(m) = m else { continue };
            got += 1;
            reads.push((dt.as_secs_f64() * 1000.0, dc));
            if let Some(l) = &last {
                let t = Instant::now();
                std::hint::black_box(changed(l, &m));
                tells.push(t.elapsed().as_secs_f64() * 1000.0);
            }
            last = Some(m);
        }
        reads.sort_by(|a, b| a.0.total_cmp(&b.0));
        tells.sort_by(f64::total_cmp);
        println!("{got} of 150 read: {:.2} ms usually, {:.2} for 1 in 10 ({:?} cycles usually); told from the last in {:.3} ms usually, {:.3} for 1 in 10",
            reads[reads.len() / 2].0, reads[reads.len() * 9 / 10].0, reads[reads.len() / 2].1, tells[tells.len() / 2], tells[tells.len() * 9 / 10]);
    }
}
