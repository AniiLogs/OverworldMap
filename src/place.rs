//! The player's place on a world's map from the minimap. The minimap is the map's art drawn north up, so it is laid over
//! the art and compared in colour, leaving out what the game draws on top (the player's arrow, icons, the rim).
//!
//! - **Following** compares about a thousand points of it with the art right around where the player is expected: a
//!   fraction of a millisecond, so it can run on every picture.
//! - **Searching** the whole map (at first, after a teleport) goes over a small copy of the art first, then compares the
//!   best spots found there at full size.

use alogs_sanctum::cv::{self, Interp, Mat};
use alogs_sanctum::cv2::{self, Masked};
use alogs_sanctum::vision::P2;

/// The art is made so that the game's minimap draws a pixel of it at 1.2 pixels of a 1080p screen.
pub const DRAWN: f64 = 1.2;
/// The small copy's scale for a whole search.
const SMALL: f64 = 0.2;
/// A place found by a whole search is taken from a score on, when it stands this far over the next best place: the surer
/// the score, the less far (300 saved pictures, 19 Dec 2026: every minimap placed right, none in two worlds)...
const FOUND: [(f64, f64); 2] = [(0.74, 0.09), (0.60, 0.15)];
/// ...and followed while it scores this.
const FOLLOWED: f64 = 0.45;

/// The minimap's points that show the map, ready to compare: offsets from its middle in art pixels, and colours made
/// zero in the mean and one in length.
pub struct Look {
    at: Vec<(i32, i32)>,
    value: Vec<[f32; 3]>,
    /// How much the picture differs over itself: a bare or dark picture says nothing.
    pub detail: f32,
    map: Mat,
}

/// What the game draws on the map, not the map: strong colours (icons, the player's arrow) and white (icons' frames).
fn drawn_on(p: &[u8]) -> bool {
    let (most, least) = (p[0].max(p[1]).max(p[2]), p[0].min(p[1]).min(p[2]));
    (most >= 110 && u32::from(most - least) * 5 >= u32::from(most) * 3) || least >= 215
}

/// The picture `by` times smaller (1 and up), each pixel the mean of four spots in what it covers: as good here as a true
/// mean over the area, at a tenth of its cost (30 times a second).
fn shrink(m: &Mat, by: f64) -> Mat {
    let (w, h) = ((m.w as f64 / by).round().max(1.0) as usize, (m.h as f64 / by).round().max(1.0) as usize);
    let spots = |n: usize, most: usize| -> Vec<[usize; 2]> {
        (0..n).map(|i| [0.25, 0.75].map(|f| (((i as f64 + f) * by) as usize).min(most - 1))).collect()
    };
    let (xs, ys) = (spots(w, m.w), spots(h, m.h));
    let mut out = Mat::new(w, h, 3);
    for (row, y) in out.data.chunks_exact_mut(w * 3).zip(&ys) {
        let [a, b] = y.map(|y| &m.data[y * m.w * 3..(y + 1) * m.w * 3]);
        for (p, x) in row.chunks_exact_mut(3).zip(&xs) {
            let [i, j] = x.map(|x| x * 3);
            for c in 0..3 {
                p[c] = ((u16::from(a[i + c]) + u16::from(a[j + c]) + u16::from(b[i + c]) + u16::from(b[j + c]) + 2) / 4) as u8;
            }
        }
    }
    out
}

/// Points are this many art pixels apart.
const EVERY: usize = 3;

impl Look {
    /// From the minimap as captured (BGR), `ui` screen pixels a 1080p pixel.
    pub fn new(minimap: &Mat, ui: f64) -> Look {
        let m = shrink(minimap, DRAWN * ui);
        // by cells of EVERY pixels: a point is left out with its cell or one next to it
        let (gw, gh) = (m.w / EVERY, m.h / EVERY);
        let mut marked = vec![false; gw * gh];
        for y in 0..gh * EVERY {
            let row = &m.data[y * m.w * 3..][..gw * EVERY * 3];
            for (x, p) in row.chunks_exact(3).enumerate() {
                if drawn_on(p) {
                    marked[y / EVERY * gw + x / EVERY] = true;
                }
            }
        }
        let (cx, cy) = (m.w as f64 / 2.0, m.h as f64 / 2.0);
        let r = cx.min(cy);
        let (mut at, mut value) = (vec![], vec![]);
        for gy in 1..gh.saturating_sub(1) {
            for gx in 1..gw.saturating_sub(1) {
                let (x, y) = (gx * EVERY + EVERY / 2, gy * EVERY + EVERY / 2);
                let d = ((x as f64 + 0.5 - cx).powi(2) + (y as f64 + 0.5 - cy).powi(2)).sqrt() / r;
                let g = gy * gw + gx;
                if (0.16..0.84).contains(&d) && !(marked[g] || marked[g - 1] || marked[g + 1] || marked[g - gw] || marked[g + gw]) {
                    at.push((x as i32 - (m.w / 2) as i32, y as i32 - (m.h / 2) as i32));
                    let i = (y * m.w + x) * 3;
                    value.push([f32::from(m.data[i]), f32::from(m.data[i + 1]), f32::from(m.data[i + 2])]);
                }
            }
        }
        let n = (value.len() * 3).max(1) as f32;
        let mean = value.iter().flatten().sum::<f32>() / n;
        let length = value.iter().flatten().map(|v| (v - mean) * (v - mean)).sum::<f32>().sqrt().max(1e-3);
        value.iter_mut().flatten().for_each(|v| *v = (*v - mean) / length);
        Look { detail: length / n.sqrt(), at, value, map: m }
    }

    /// Enough of the map in it to say anything.
    pub fn useful(&self) -> bool {
        self.at.len() >= 250 && self.detail >= 13.0
    }

    /// The art around a place, close together in memory, for comparing with it many times: `reach` pixels each way.
    fn patch(&self, art: &Mat, (cx, cy): (i32, i32), reach: i32) -> Patch {
        let half = (self.map.w.max(self.map.h) / 2) as i32 + 1 + reach;
        let side = (2 * half + 1) as usize;
        let mut data = vec![20u8; side * side * 3];      // off the art is the map's dark ground
        let (x0, y0) = (cx - half, cy - half);
        let (from, to) = (x0.max(0), (x0 + side as i32).min(art.w as i32));
        if from < to {
            for y in y0.max(0)..(y0 + side as i32).min(art.h as i32) {
                let row = &art.data[(y as usize * art.w + from as usize) * 3..(y as usize * art.w + to as usize) * 3];
                let at = ((y - y0) as usize * side + (from - x0) as usize) * 3;
                data[at..at + row.len()].copy_from_slice(row);
            }
        }
        let points = self.at.iter().map(|&(dx, dy)| ((dy + half) * side as i32 + dx + half) * 3).collect();
        Patch { data, side: side as i32, points }
    }

    /// How alike the art is with the minimap's middle at (x, y) of the patch's: 1 the same, 0 nothing alike (zero-mean
    /// correlation over the three colours).
    fn score(&self, p: &Patch, x: i32, y: i32) -> f32 {
        let shift = (y * p.side + x) * 3;
        let (mut cross, mut sum, mut square) = (0.0f32, 0u32, 0u32);
        for (&i, v) in p.points.iter().zip(&self.value) {
            let i = (i + shift) as usize;
            let c = &p.data[i..i + 3];
            let (b, g, r) = (u32::from(c[0]), u32::from(c[1]), u32::from(c[2]));
            cross += b as f32 * v[0] + g as f32 * v[1] + r as f32 * v[2];
            sum += b + g + r;
            square += b * b + g * g + r * r;
        }
        let n = (self.at.len() * 3) as f64;
        let length = (f64::from(square) - f64::from(sum) * f64::from(sum) / n).max(0.0).sqrt() as f32;
        if length < 1.0 { 0.0 } else { cross / length }
    }

    /// The best place within `reach` art pixels of `near`, to a fraction of a pixel, and its score.
    pub fn around(&self, art: &Mat, near: P2, reach: i32) -> (P2, f64) {
        let (cx, cy) = (near.0.round() as i32, near.1.round() as i32);
        // the coarse look goes `reach` far, the closer ones at most a few pixels further
        let art = &self.patch(art, (cx, cy), reach + 14);
        let mut best = (0, 0, self.score(art, 0, 0));
        let mut step = if reach >= 12 { 4 } else { 2 };
        let mut y = -reach;
        while y <= reach {
            let mut x = -reach;
            while x <= reach {
                let s = self.score(art, x, y);
                if s > best.2 {
                    best = (x, y, s);
                }
                x += step;
            }
            y += step;
        }
        while step > 1 {
            step /= 2;
            let (bx, by, _) = best;
            for (dx, dy) in [(-1, -1), (0, -1), (1, -1), (-1, 0), (1, 0), (-1, 1), (0, 1), (1, 1)] {
                let (x, y) = (bx + dx * step, by + dy * step);
                let s = self.score(art, x, y);
                if s > best.2 {
                    best = (x, y, s);
                }
            }
        }
        // uphill to the very top, then between the pixels (a parabola through the neighbours)
        for _ in 0..6 {
            let (bx, by, b) = best;
            for (dx, dy) in [(0, -1), (-1, 0), (1, 0), (0, 1)] {
                let s = self.score(art, bx + dx, by + dy);
                if s > best.2 {
                    best = (bx + dx, by + dy, s);
                }
            }
            if best.2 <= b {
                break;
            }
        }
        let (x, y, s) = best;
        let part = |a: f32, b: f32| {
            let d = a - 2.0 * s + b;
            if d.abs() < 1e-6 { 0.0 } else { f64::from(((a - b) / (2.0 * d)).clamp(-0.5, 0.5)) }
        };
        let fx = part(self.score(art, x - 1, y), self.score(art, x + 1, y));
        let fy = part(self.score(art, x, y - 1), self.score(art, x, y + 1));
        ((f64::from(cx + x) + fx, f64::from(cy + y) + fy), f64::from(s))
    }
}

struct Patch {
    data: Vec<u8>,
    side: i32,
    /// Where each of the look's points is with the minimap's middle on the patch's.
    points: Vec<i32>,
}

/// A world's art as a whole search goes over it.
pub struct Small {
    planes: Vec<Vec<f64>>,
    w: usize,
    h: usize,
    pad: usize,
}

impl Small {
    pub fn new(art: &Mat) -> Small {
        let s = cv::resize(art, 0, 0, SMALL, SMALL, Interp::Area);
        // a border as wide as half the minimap, so the edges of the world can be found too
        let pad = 20;
        let (w, h) = (s.w + 2 * pad, s.h + 2 * pad);
        let planes = (0..3).map(|c| {
            let mut p = vec![20.0 / 255.0; w * h];
            for y in 0..s.h {
                for x in 0..s.w {
                    p[(y + pad) * w + x + pad] = f64::from(s.data[(y * s.w + x) * 3 + c]) / 255.0;
                }
            }
            p
        }).collect();
        Small { planes, w, h, pad }
    }
}

/// What a whole search found: the best place, its score, and the best score anywhere else.
#[derive(Clone, Copy, Debug)]
pub struct Found {
    pub at: P2,
    pub score: f64,
    pub second: f64,
}

impl Found {
    pub fn sure(&self) -> bool {
        FOUND.iter().any(|&(score, clear)| self.score >= score && self.score - self.second >= clear)
    }
}

pub fn followed(score: f64) -> bool {
    score >= FOLLOWED
}

pub fn search(look: &Look, art: &Mat, small: &Small) -> Option<Found> {
    let seen = cv::resize(&look.map, 0, 0, SMALL, SMALL, Interp::Area);
    if small.w <= seen.w || small.h <= seen.h {
        return None;
    }
    let mut mask = Mat::new(seen.w, seen.h, 1);
    let (cx, cy) = ((seen.w / 2) as i64, (seen.h / 2) as i64);
    cv2::circle(&mut mask, cx, cy, (seen.w.min(seen.h) as f64 * 0.42) as i64, 255);
    cv2::circle(&mut mask, cx, cy, (seen.w as f64 * 0.09) as i64, 0);
    let mut res = Masked::from_u8(&seen, &mask).run(&small.planes, small.w, small.h);
    cv2::clean_scores(&mut res);
    let mut spots: Vec<(P2, f64)> = vec![];
    for _ in 0..24 {
        let (_, top, _, at) = res.min_max_loc();
        if top < 0.2 {
            break;
        }
        let full = |v: usize, side: usize| (v as f64 + side as f64 / 2.0 - small.pad as f64) / SMALL;
        spots.push(look.around(art, (full(at.0, seen.w), full(at.1, seen.h)), 8));
        cv2::circle_f(&mut res, at.0 as i64, at.1 as i64, 3, -1.0);
    }
    spots.sort_by(|a, b| b.1.total_cmp(&a.1));
    let &(at, score) = spots.first()?;
    let second = spots.iter().filter(|s| (s.0.0 - at.0).hypot(s.0.1 - at.1) > 24.0).map(|s| s.1).fold(0.0, f64::max);
    Some(Found { at, score, second })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A made-up world: soft hills of colour, no two places alike.
    fn world() -> Mat {
        let (w, h) = (900usize, 700usize);
        // values at the corners of a grid, the same each time, with soft ground between
        let corner = |x: i64, y: i64, k: i64| f64::from((((x * 73_856_093) ^ (y * 19_349_663) ^ (k * 83_492_791)).wrapping_mul(2_654_435_761) >> 13) as u8) / 127.5 - 1.0;
        let f = |x: f64, y: f64, k: f64| {
            let (gx, gy) = (x / 24.0, y / 24.0);
            let (x0, y0, fx, fy) = (gx as i64, gy as i64, gx.fract(), gy.fract());
            let c = |dx: i64, dy: i64| corner(x0 + dx, y0 + dy, k as i64);
            (c(0, 0) * (1.0 - fx) + c(1, 0) * fx) * (1.0 - fy) + (c(0, 1) * (1.0 - fx) + c(1, 1) * fx) * fy
        };
        Mat { w, h, c: 3, data: (0..w * h).flat_map(|i| {
            let (x, y) = ((i % w) as f64, (i / w) as f64);
            [0.0, 1.0, 2.0].map(|k| (80.0 + 60.0 * f(x, y, k)) as u8)
        }).collect() }
    }

    /// The minimap the game would draw of it at a place.
    fn minimap(art: &Mat, at: P2, ui: f64) -> Mat {
        let side = (210.0 * ui) as usize;
        let mut m = Mat::new(side, side, 3);
        for y in 0..side {
            for x in 0..side {
                let p = |v: usize, c: f64, most: usize| ((c + (v as f64 + 0.5 - side as f64 / 2.0) / (DRAWN * ui)) as usize).min(most - 1);
                let i = (p(y, at.1, art.h) * art.w + p(x, at.0, art.w)) * 3;
                let o = (y * side + x) * 3;
                m.data[o..o + 3].copy_from_slice(&art.data[i..i + 3]);
            }
        }
        m
    }

    #[test]
    fn a_place_is_found_then_followed_at_any_interface_size() {
        let art = world();
        let small = Small::new(&art);
        for ui in [1.0, 4.0 / 3.0, 2.0] {
            let look = Look::new(&minimap(&art, (412.0, 305.0), ui), ui);
            assert!(look.useful());
            let found = search(&look, &art, &small).unwrap();
            assert!(found.sure() && (found.at.0 - 412.0).abs() < 1.5 && (found.at.1 - 305.0).abs() < 1.5, "{ui}: {found:?}");
            let (at, score) = Look::new(&minimap(&art, (421.0, 299.0), ui), ui).around(&art, found.at, 14);
            assert!(followed(score) && (at.0 - 421.0).abs() < 1.5 && (at.1 - 299.0).abs() < 1.5, "{ui}: {at:?} {score}");
        }
    }

    #[test]
    fn a_bare_picture_says_nothing() {
        assert!(!Look::new(&Mat::filled(210, 210, 3, 40), 1.0).useful());
    }

    /// By hand, what following costs: `cargo test --release -- --ignored --nocapture cost`.
    #[test]
    #[ignore]
    fn cost() {
        let art = world();
        for ui in [1.0, 2.0] {
            let mm = minimap(&art, (412.0, 305.0), ui);
            let t = std::time::Instant::now();
            for _ in 0..200 {
                std::hint::black_box(Look::new(&mm, ui));
            }
            let look_us = t.elapsed().as_micros() / 200;
            let look = Look::new(&mm, ui);
            let t = std::time::Instant::now();
            for i in 0..200 {
                std::hint::black_box(look.around(&art, (410.0 + f64::from(i % 5), 303.0), 14));
            }
            println!("ui {ui}: a look {look_us} us, {} points; a place {} us", look.at.len(), t.elapsed().as_micros() / 200);
        }
    }
}
