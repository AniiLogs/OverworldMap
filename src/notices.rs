//! What the game says at its left edge ("Voxel Coin x4": a coloured bar, a little picture, white words on a dark strip
//! that fades to the right) comes up right where our map stands to begin with, and the map lies over it. This shows a
//! copy of it beside the map (settings.rs `notices`), taken from the game's picture: nothing of the game is touched.
//!
//! The picture must show what is behind our map for that. Where aLogs takes the game's window alone (Windows 11) it
//! does; where it copies the screen (Windows 10) the map is drawn in a window that copies leave out (draw.rs `Face`).
//!
//! Seen on 24 Dec 2026 at 4K, in 1080p pixels: the bar from x 54.4 to 59.2, 29 high, the first at y 603; one row every
//! 55 down; the strip from x 47, 44 high; the picture from x 69 to 102, the words from x 112. A row stays 2.8 s, and
//! those under it move up when it goes. Its bar is the thing's own colour, so none is asked for: what tells it is that
//! it is all one colour, stands out to both sides, is as high and wide as it is, and has white words beside it.

use crate::card::{Lies, Picture, Take, Window};
use crate::follow::Shared;
use alogs_sanctum::cv::Mat;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// All of this in 1080p pixels of the game's picture. Where rows are looked for, from top to bottom: room for seven of
/// them, down to the game's own buttons (how many it shows at once at most is not known; two were seen).
const ROWS: (f64, f64) = (585.0, 970.0);
/// The map lies over the rows when it covers some of the first four, down to here.
const OVER: f64 = 795.0;
/// The column of the bars that is looked at all the time, and what is copied once a bar is there: left and right.
const COLUMN: (f64, f64) = (44.0, 72.0);
const WIDE: (f64, f64) = (44.0, 470.0);
/// The bar: its middle, how high it is, and by how much that may be off.
const BAR: (f64, f64, f64) = (56.8, 28.0, 3.5);
/// The middle of the first row, down from the top of the part, and from one row to the next.
const FIRST: f64 = 617.5 - ROWS.0;
const EVERY: f64 = 55.0;
const STRIP: (f64, f64) = (47.0, 44.0);
const PICTURE: (f64, f64) = (64.0, 107.0);
const WORDS: f64 = 109.0;
/// How dark the strip is under the copy.
const DARK: f32 = 0.6;
/// The copy stands this far from the map.
const GAP: f64 = 8.0;

type Box4 = (i32, i32, i32, i32);

/// A part of the game's picture: left, top, width and height in its own pixels.
fn part((left, right): (f64, f64), k: f64) -> Box4 {
    let (x, y) = ((left * k).round() as i32, (ROWS.0 * k).round() as i32);
    (x, y, (right * k).round() as i32 - x, (ROWS.1 * k).round() as i32 - y)
}

fn at(m: &Mat, x: i32, y: i32) -> [i32; 3] {
    let i = (y as usize * m.w + x as usize) * 3;
    [i32::from(m.data[i]), i32::from(m.data[i + 1]), i32::from(m.data[i + 2])]
}

fn off(a: [i32; 3], b: [i32; 3]) -> i32 {
    (0..3).map(|i| (a[i] - b[i]).abs()).sum()
}

/// The bars in a part of the picture that begins at COLUMN's left: the middle of each, down from the part's top, and
/// how far it is from its place. (A row slides in from the left, its last 5 pixels in 0.4 s: looked for at its place
/// alone, it was seen that much later than it was there to read.)
fn bars(m: &Mat, k: f64) -> Vec<(f64, f64)> {
    let mut found: Vec<(f64, f64)> = vec![];
    for step in 0..=16 {
        let by = -0.4 * f64::from(step);
        for mid in bars_at(m, k, by) {
            if found.iter().all(|f| (f.0 - mid).abs() > BAR.1 * k) {
                found.push((mid, by));
            }
        }
    }
    found.sort_by(|a, b| a.0.total_cmp(&b.0));
    found
}

fn bars_at(m: &Mat, k: f64, by: f64) -> Vec<f64> {
    let x = |of: f64| ((of + by - COLUMN.0) * k).round() as i32;
    let (mid, sides, inside) = (x(BAR.0), [x(BAR.0 - 5.8), x(BAR.0 + 6.2)], [x(BAR.0 - 1.0), x(BAR.0 + 0.8)]);
    if m.c != 3 || sides[1] >= m.w as i32 || sides[0] < 0 {
        return vec![];
    }
    let mut found = vec![];
    let mut from: Option<i32> = None;
    for y in 0..=m.h as i32 {
        let on = y < m.h as i32 && {
            let c = at(m, mid, y);
            let same = from.is_none_or(|f| off(c, at(m, mid, f + (y - f) / 2)) < 30);
            same && sides.iter().all(|&s| off(c, at(m, s, y)) > 50) && inside.iter().all(|&s| off(c, at(m, s, y)) < 60)
        };
        match (on, from) {
            (true, None) => from = Some(y),
            (false, Some(f)) => {
                if (f64::from(y - f) - BAR.1 * k).abs() <= BAR.2 * k {
                    found.push(f64::from(y + f) / 2.0);
                }
                from = None;
            }
            _ => {}
        }
    }
    found
}

/// How much of each pixel is the white of the words: over the brightest the ground is there, up to white.
fn white(m: &Mat, x0: i32, y0: i32, w: i32, h: i32) -> Vec<f32> {
    let least: Vec<i32> = (0..w * h).map(|i| at(m, x0 + i % w, y0 + i / w).into_iter().min().unwrap_or(0)).collect();
    let mut sorted = least.clone();
    sorted.sort_unstable();
    // (words are a small part of the strip: four fifths up lies the ground's bright end)
    let ground = sorted.get(sorted.len() * 4 / 5).copied().unwrap_or(0);
    let from = (ground + 20).clamp(90, 215) as f32;
    least.into_iter().map(|v| ((v as f32 - from) / (240.0 - from)).clamp(0.0, 1.0)).collect()
}

/// Where the words end, in columns of their part: at the first gap wider than any between two of them. (Past it only
/// what shines behind the strip is that white.)
fn ends(ink: &[f32], w: i32, k: f64) -> i32 {
    let wide = (24.0 * k) as i32;
    let mut last = 0;
    for x in 0..w {
        if ink.iter().skip(x as usize).step_by(w as usize).any(|a| *a > 0.25) {
            last = x;
        } else if x - last > wide {
            return last + 2;
        }
    }
    w
}

/// A copy of the rows, for a window as large as the part (`WIDE`): premultiplied RGBA, and the boxes that hold them.
struct Copied {
    rgba: Vec<u8>,
    size: (usize, usize),
    boxes: Vec<[usize; 4]>,
}

/// The rows with these bars, copied out of the part. A bar with no words beside it is none.
fn copy(m: &Mat, k: f64, bars: &[(f64, f64)]) -> Copied {
    let (w, h) = (m.w as i32, m.h as i32);
    let mut c = Copied { rgba: vec![0; m.w * m.h * 4], size: (m.w, m.h), boxes: vec![] };
    let x = |of: f64| (((of - WIDE.0) * k).round() as i32).clamp(0, w);
    let high = (STRIP.1 * k).round() as i32;
    for &(mid, by) in bars {
        // (at its place to the pixel: read a pixel off now and then, it would tremble)
        let place = (mid / k - FIRST).max(0.0) / EVERY;
        let mid = if (place - place.round()).abs() * EVERY < 1.5 { (FIRST + place.round() * EVERY) * k } else { mid };
        // (one still sliding in is copied where it will be)
        let by = (by * k).round() as i32;
        let at = |m: &Mat, x: i32, y: i32| at(m, (x + by).max(0), y);
        let top = (mid - STRIP.1 * k / 2.0).round() as i32;
        if top < 0 || top + high > h {
            continue;
        }
        let words = x(WORDS);
        let mut ink = white(m, words + by, top, w - words, high);
        let end = ends(&ink, w - words, k);
        ink.iter_mut().enumerate().filter(|(i, _)| *i as i32 % (w - words) >= end).for_each(|(_, a)| *a = 0.0);
        // (as soon as they begin to show)
        let lit = ink.iter().filter(|a| **a > 0.2).count() as f64;
        if lit < 25.0 * k * k {
            continue;
        }
        // it comes in and goes: as strong as its words are
        let mut strong: Vec<f32> = ink.iter().copied().filter(|a| *a > 0.05).collect();
        strong.sort_by(f32::total_cmp);
        let strong = strong.get(strong.len() * 9 / 10).copied().unwrap_or(0.0);
        let (left, bar) = (x(STRIP.0), (x(BAR.0 - 2.5), x(BAR.0 + 2.6)));
        let pic = (x(PICTURE.0), x(PICTURE.1));
        let round = 6.0 * k as f32;
        for y in 0..high {
            // the ground under the little picture: what is seen left and right of it
            let ground = (at(m, pic.0, top + y), at(m, (pic.1 - 1).max(pic.0), top + y));
            for px in left..w {
                // the strip: round at its left corners, fading out over its right half
                let (dx, dy) = ((round - (px - left) as f32 - 0.5).max(0.0), (round - y.min(high - 1 - y) as f32 - 0.5).max(0.0));
                let corner = (round - dx.hypot(dy) + 0.5).clamp(0.0, 1.0);
                let along = (px - left) as f32 / (w - left) as f32;
                let dark = DARK * strong * corner * (2.0 - 2.0 * along).clamp(0.0, 1.0);
                let (mut rgb, mut a) = ([255.0f32; 3], 0.0f32);
                if px >= words {
                    a = ink[(y * (w - words) + px - words) as usize];
                } else if (pic.0..pic.1).contains(&px) || (bar.0..bar.1).contains(&px) && (f64::from(top + y) + 0.5 - mid).abs() <= BAR.1 * k / 2.0 + 1.0 {
                    let c = at(m, px, top + y);
                    let g = if px < pic.0 { at(m, left, top + y) } else {
                        let t = f64::from(px - pic.0) / f64::from((pic.1 - pic.0).max(1));
                        std::array::from_fn(|i| (f64::from(ground.0[i]) * (1.0 - t) + f64::from(ground.1[i]) * t) as i32)
                    };
                    a = ((off(c, g) as f32 - 18.0) / 50.0).clamp(0.0, 1.0);
                    rgb = [c[2] as f32, c[1] as f32, c[0] as f32];
                }
                let i = (((top + y) * w + px) * 4) as usize;
                for (to, c) in c.rgba[i..i + 3].iter_mut().zip(rgb) {
                    *to = (c * a).round() as u8;
                }
                c.rgba[i + 3] = ((a + dark * (1.0 - a)) * 255.0).round() as u8;
            }
        }
        c.boxes.push([left as usize, top as usize, m.w, (top + high) as usize]);
    }
    c
}

impl Picture for Copied {
    fn bits(self: Box<Self>) -> crate::keyed::Bits {
        crate::keyed::ready_in(&self.rgba, self.size.0, self.size.1, &self.boxes)
    }

    fn hand(self: Box<Self>, to: Take) {
        to(&self.rgba, self.size.0, self.size.1, &self.boxes);
    }
}

/// Whether the map (on the screen) lies over where the rows come up, on the game's picture at `client`.
fn over(map: Box4, client: Box4, k: f64) -> bool {
    let (x, y, w, _) = part((STRIP.0, 300.0), k);
    let h = ((OVER - ROWS.0) * k).round() as i32;
    let (x, y) = (x + client.0, y + client.1);
    map.0 < x + w && x < map.0 + map.2 && map.1 < y + h && y < map.1 + map.3
}

/// Where the copy's left edge goes on the screen: right of the map, or left of it where there is no room; None for none.
fn beside(map: Box4, client: Box4, w: i32, k: f64) -> Option<i32> {
    let gap = (GAP * k).round() as i32;
    let right = map.0 + map.2 + gap - ((STRIP.0 - WIDE.0) * k).round() as i32;
    if right + w <= client.0 + client.2 {
        return Some(right);
    }
    let left = map.0 - gap - w;
    (left >= client.0).then_some(left)
}

/// The thread: looks at the bars' narrow column a few times a second while the map lies over it, and at the whole rows
/// only while there are some.
pub fn run(sh: &Shared, settings: &Arc<Mutex<crate::settings::Settings>>) {
    crate::follow::below_normal();
    let mut reader = crate::part::Part::new(10);
    let mut window: Option<Window> = None;
    let mut tried: Option<Instant> = None;
    let mut unseen = None;
    // when a row was last there; whether the copy is on the screen; the picture read last
    let (mut there, mut shown, mut last): (Option<Instant>, bool, f64) = (None, false, 0.0);
    // how many rows were copied last, and when so many were last seen: one missed in a single picture stays
    let mut full: (usize, Instant) = (0, Instant::now());
    while !sh.quit.load(Ordering::Relaxed) {
        let on = settings.lock().unwrap().notices;
        let (map, client) = (*sh.small.lock().unwrap(), *sh.window.lock().unwrap());
        let k = client.map_or(0.0, |c| alogs_sanctum::vision::ui_scale(c.2.max(1) as usize, c.3.max(1) as usize));
        let (Some(map), Some(client), true) = (map, client, on) else {
            if let Some(w) = window.as_ref().filter(|_| shown) {
                w.park();
            }
            (shown, there) = (false, None);
            std::thread::sleep(Duration::from_millis(if on { 150 } else { 500 }));
            continue;
        };
        let game = sh.game.load(Ordering::Relaxed);
        let mut rows = vec![];
        let mut fresh = false;
        if over(map, client, k) {
            // (the whole rows are asked for from the first bar on; the app has them a moment later)
            let wide = there.is_some_and(|t| t.elapsed() < Duration::from_millis(400));
            if let Some(m) = reader.read(game, (client.2, client.3), part(if wide { WIDE } else { COLUMN }, k)) {
                fresh = reader.stamp() != last || !wide;
                last = reader.stamp();
                if fresh {
                    rows = crate::cost::spent("notices", || bars(&m, k));
                }
                if !rows.is_empty() {
                    there = Some(Instant::now());
                }
                if rows.len() >= full.0 || full.1.elapsed() > Duration::from_millis(100) {
                    full = (rows.len(), Instant::now());
                }
                if wide && !rows.is_empty() && rows.len() == full.0 {
                    let c = crate::cost::spent("notices", || copy(&m, k, &rows));
                    if window.as_ref().is_some_and(Window::gone) {
                        (window, shown) = (None, false);
                    }
                    if window.is_none() && tried.is_none_or(|t| t.elapsed() > Duration::from_secs(30)) {
                        (window, tried, unseen) = (Window::new(), Some(Instant::now()), None);
                    }
                    if let (Some(w), Some(x), false) = (&window, beside(map, client, m.w as i32, k), c.boxes.is_empty()) {
                        // (the map's own: out of copies of the screen where it is)
                        let out = sh.unseen.load(Ordering::Relaxed);
                        if unseen != Some(out) {
                            w.hide_from_capture(out);
                            unseen = Some(out);
                        }
                        if !shown {
                            crate::proof::line(&format!("the game's notices are shown beside the map: {} of them", c.boxes.len()));
                        }
                        let to = (x, client.1 + part(WIDE, k).1, m.w as i32, m.h as i32);
                        w.draw(Box::new(c), to);
                        let since = Instant::now();
                        while !w.turn(to, Lies { by: 1.0, at: (0.0, 0.0) }) && since.elapsed() < Duration::from_millis(60) {
                            std::thread::sleep(Duration::from_millis(1));
                        }
                        shown = true;
                    }
                }
            }
        }
        // gone from the game: gone here at the next picture (one that did not come says nothing for a moment)
        if shown && rows.is_empty() && (fresh && full.0 == 0 || there.is_none_or(|t| t.elapsed() > Duration::from_millis(300))) {
            if let Some(w) = &window {
                w.park();
            }
            shown = false;
        }
        let busy = shown || there.is_some_and(|t| t.elapsed() < Duration::from_millis(400));
        std::thread::sleep(if busy { Duration::from_millis(33) } else { crate::perf::between().clamp(Duration::from_millis(80), Duration::from_millis(160)) });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A part of a picture of the game with rows drawn as the game draws them, at interface scale `k`: over a ground
    /// that is not plain, the bars' colours given.
    fn drawn(k: f64, colours: &[[u8; 3]], ground: u8, strong: f64) -> Mat {
        let (_, _, w, h) = part(WIDE, k);
        let mut m = Mat { w: w as usize, h: h as usize, c: 3, data: vec![0; (w * h * 3) as usize] };
        for y in 0..h {
            for x in 0..w {
                let (fx, fy) = (f64::from(x) / k + WIDE.0, f64::from(y) / k + ROWS.0);
                let mut c = [f64::from(ground) + 14.0 * (fx / 23.0).sin(), f64::from(ground) + 10.0 * (fy / 17.0).cos(), f64::from(ground)];
                for (i, colour) in colours.iter().enumerate() {
                    let mid = 617.5 + 55.0 * i as f64;
                    if (fy - mid).abs() < 22.0 && fx > 47.0 {
                        c = c.map(|v| v * (1.0 - 0.35 * strong));
                        let mut put = |to: [u8; 3]| c = std::array::from_fn(|i| c[i] * (1.0 - strong) + f64::from(to[i]) * strong);
                        if (54.4..59.2).contains(&fx) && (fy - mid).abs() < 14.5 {
                            put(*colour);
                        } else if (fx - 85.0).hypot(fy - mid) < 16.0 {
                            put([40, 160, 230]);
                        } else if (112.0..200.0).contains(&fx) && (fy - mid).abs() < 9.0 && (fx / 6.0) as i32 % 2 == 0 {
                            put([255; 3]);
                        }
                    }
                }
                let i = ((y * w + x) * 3) as usize;
                m.data[i..i + 3].copy_from_slice(&c.map(|v| v.clamp(0.0, 255.0) as u8));
            }
        }
        m
    }

    #[test]
    fn rows_are_found_and_copied_whatever_their_colour() {
        let colours = [[255, 114, 222], [230, 170, 70], [70, 190, 250], [205, 205, 205]];
        for k in [720.0 / 1080.0, 1.0, 4.0 / 3.0, 2.0] {
            for ground in [40, 110, 200] {
                let m = drawn(k, &colours, ground, 1.0);
                let found = bars(&m, k);
                assert_eq!(found.len(), if ground == 200 { found.len().max(3) } else { 4 }, "{k} {ground}: {found:?}");
                let c = copy(&m, k, &found);
                assert_eq!(c.boxes.len(), found.len(), "{k} {ground}");
                let px = |x: f64, y: f64| { let i = ((((y - ROWS.0) * k) as usize) * m.w + ((x - WIDE.0) * k) as usize) * 4; [c.rgba[i], c.rgba[i + 1], c.rgba[i + 2], c.rgba[i + 3]] };
                // white words, the ground between them dark, the picture's own colour, and nothing between two rows
                assert!(px(123.0, 617.5)[3] > 240 && px(123.0, 617.5)[0] > 230, "{k} {ground}: {:?}", px(123.0, 617.5));
                assert!(px(129.0, 617.5)[0] < 40, "{k} {ground}: {:?}", px(129.0, 617.5));
                assert!(px(85.0, 617.5)[0] > 200 && px(85.0, 617.5)[2] < 70);
                assert_eq!(px(123.0, 645.0), [0; 4]);
            }
        }
    }

    /// As many as there is room for, each copied at its own height.
    #[test]
    fn seven_rows_at_once_are_all_copied() {
        let colours = [[255, 114, 222], [230, 170, 70], [70, 190, 250], [205, 205, 205], [90, 220, 120], [170, 110, 250], [250, 90, 70]];
        for k in [720.0 / 1080.0, 1.0, 4.0 / 3.0, 2.0] {
            let m = drawn(k, &colours, 60, 1.0);
            let c = copy(&m, k, &bars(&m, k));
            assert_eq!(c.boxes.len(), 7, "{k}");
            for (i, b) in c.boxes.iter().enumerate() {
                let mid = (b[1] + b[3]) as f64 / 2.0 / k + ROWS.0;
                assert!((mid - 617.5 - 55.0 * i as f64).abs() < 1.5, "{k} {i}: {mid}");
            }
        }
    }

    /// Still sliding in, its bar left of its place: found, and copied where it will stand.
    #[test]
    fn a_row_is_copied_while_it_slides_in() {
        for k in [1.0, 2.0] {
            let there = drawn(k, &[[255, 114, 222]], 60, 1.0);
            for by in [1.0, 2.0, 3.0, 4.0, 5.0] {
                let mut m = there.clone();
                let left = (by * k) as usize * 3;
                for row in m.data.chunks_exact_mut(there.w * 3) {
                    row.copy_within(left.., 0);
                }
                let c = copy(&m, k, &bars(&m, k));
                assert_eq!(c.boxes.len(), 1, "{k} {by}");
                let i = (((617.5 - ROWS.0) * k) as usize * m.w + ((57.0 - WIDE.0) * k) as usize) * 4;
                assert!(c.rgba[i] > 200 && c.rgba[i + 1] < 130, "{k} {by}: {:?}", &c.rgba[i..i + 4]);
            }
        }
    }

    #[test]
    fn no_rows_where_there_are_none() {
        for k in [1.0, 2.0] {
            assert!(bars(&drawn(k, &[], 90, 1.0), k).is_empty());
            // a bar with no words beside it
            let mut m = drawn(k, &[[255, 114, 222]], 60, 1.0);
            let words = ((WORDS - WIDE.0) * k) as usize;
            for row in m.data.chunks_exact_mut(m.w * 3) {
                row[words * 3..].fill(50);
            }
            assert_eq!(bars(&m, k).len(), 1);
            assert!(copy(&m, k, &bars(&m, k)).boxes.is_empty());
        }
    }

    #[test]
    fn the_copy_stands_beside_the_map() {
        let client = (0, 0, 3840, 2160);
        // where the map stands to begin with: over the rows; the copy right of it
        let map = (93, 1015, 640, 640);
        assert!(over(map, client, 2.0));
        assert_eq!(beside(map, client, 852, 2.0), Some(93 + 640 + 16 - 6));
        // top right, or low enough: the rows are free
        assert!(!over((3000, 100, 640, 640), client, 2.0));
        assert!(!over((93, 1700, 400, 400), client, 2.0));
        assert_eq!(beside((3000, 1015, 640, 640), client, 852, 2.0), Some(3000 - 16 - 852));
        assert_eq!(beside((100, 1015, 3700, 640), client, 852, 2.0), None);
    }

    /// By hand: the pictures of `OW_PICS` (parts by `record_part`, half a 4K picture, from `OW_TOP` of its height down)
    /// read for rows: when they come and go; the copies of a few into `OW_OUT`.
    #[test]
    #[ignore]
    fn rows_in_pictures() {
        let top = std::env::var("OW_TOP").ok().and_then(|t| t.parse::<f64>().ok()).unwrap_or(0.35) * 1080.0;
        let mut files: Vec<_> = std::fs::read_dir(std::env::var("OW_PICS").unwrap()).unwrap().map(|f| f.unwrap().path()).filter(|p| p.extension().is_some_and(|e| e == "png")).collect();
        files.sort();
        let (mut was, mut saved, mut spent, mut n) = (vec![], 0, Duration::ZERO, 0);
        for f in &files {
            let im = image::open(f).unwrap().to_rgb8();
            let (_, _, w, h) = part(WIDE, 1.0);
            let y0 = (ROWS.0 - top).round() as u32;
            let mut m = Mat { w: w as usize, h: h as usize, c: 3, data: vec![0; (w * h * 3) as usize] };
            for (i, p) in m.data.chunks_exact_mut(3).enumerate() {
                let (x, y) = (i as u32 % w as u32 + WIDE.0 as u32, i as u32 / w as u32 + y0);
                if x < im.width() && y < im.height() {
                    let c = im.get_pixel(x, y).0;
                    p.copy_from_slice(&[c[2], c[1], c[0]]);
                }
            }
            let t = Instant::now();
            let c = copy(&m, 1.0, &bars(&m, 1.0));
            spent += t.elapsed();
            n += 1;
            let now: Vec<usize> = c.boxes.iter().map(|b| b[1] + ROWS.0 as usize).collect();
            if now != was {
                println!("{} {now:?}", f.file_stem().unwrap().to_string_lossy());
                if let (Ok(out), false) = (std::env::var("OW_OUT"), now.is_empty()) {
                    // over a bright ground and a dark one
                    let pic = image::RgbImage::from_fn(m.w as u32, m.h as u32, |x, y| {
                        let i = (y as usize * m.w + x as usize) * 4;
                        let g = if (x / 40 + y / 40) % 2 == 0 { 150u16 } else { 110 };
                        image::Rgb(std::array::from_fn(|j| (u16::from(c.rgba[i + j]) + g * (255 - u16::from(c.rgba[i + 3])) / 255).min(255) as u8))
                    });
                    pic.save(std::path::Path::new(&out).join(format!("copy{saved:02}.png"))).unwrap();
                    saved += 1;
                }
                was = now;
            }
        }
        println!("{n} pictures, {:.2} ms each", spent.as_secs_f64() * 1000.0 / f64::from(n.max(1)));
    }
}
