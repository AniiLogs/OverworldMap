//! The player's place on a world's map from the minimap. The minimap is the map's art drawn north up, so it is laid over
//! the art and compared, leaving out what the game draws on top (the player's arrow, icons, the rim).
//!
//! What is compared are the **lines** (rivers, roads, edges: each picture minus its blurred self), never the colours:
//! the minimap is see-through, and at night or in rain what is behind it shifts all its colours by more than one field
//! differs from the next. By colour a player in Breezy Plains at night was put 400 px away at 0.65, the true spot not
//! even among the best; by its lines the true spot scored 0.68 and the next best anywhere 0.21 (19 Dec 2026, checked
//! against the coordinates on the game's own map).
//!
//! - **Following** compares about a thousand points of it with the art right around where the player is expected: a
//!   fraction of a millisecond, so it can run on every picture.
//! - **Searching** the whole map (at first, after a teleport) goes over a small copy of the art first, then compares the
//!   best spots found there at full size.

use alogs_sanctum::cv::{self, Interp, Mat, MatF};
use alogs_sanctum::cv2::{self, Masked};
use alogs_sanctum::vision::P2;

/// How the minimap is usually drawn: screen pixels (at 1080p) per art pixel (world.rs Region::zooms has all).
#[cfg(test)]
pub const DRAWN: f64 = 1.2;
/// The small copy's scale for a whole search.
const SMALL: f64 = 0.5;
/// Box blur (applied twice) that the lines are what is left of, in art pixels.
pub const BLUR: usize = 19;
/// A line past this many grey levels is scenery behind the minimap or an icon's edge, not the map.
const CLIP: f32 = 14.0;
/// Lines are kept as bytes: 128 is none, and this much a grey level.
const GAIN: f32 = 8.0;
const NONE: u8 = 128;
/// A place found by a whole search is taken from a score on, when it stands this far over the next best place: the surer
/// the score, the less far...
const FOUND: [(f64, f64); 2] = [(0.62, 0.06), (0.53, 0.155)];
/// ...and followed while its lines score this, or less when the broad colours agree.
const FOLLOWED: f64 = 0.32;
const FOLLOWED_WITH: (f64, f64) = (0.14, 0.60);
/// While following, a place is worth this much less a pixel away from where the player is expected: on bare ground,
/// where everything scores alike, the map then keeps still instead of jumping about.
const HOLD: f32 = 0.006;

/// A picture's lines in bytes.
pub fn lines(m: &Mat, blur: usize) -> Mat {
    let mut out = Mat::new(m.w, m.h, 3);
    for c in 0..3 {
        let g = MatF { w: m.w, h: m.h, c: 1, data: m.data.iter().skip(c).step_by(3).map(|v| f32::from(*v)).collect() };
        let soft = cv2::blur(&cv2::blur(&g, blur), blur);
        for (o, (g, b)) in out.data.iter_mut().skip(c).step_by(3).zip(g.data.iter().zip(&soft.data)) {
            *o = (f32::from(NONE) + (g - b).clamp(-CLIP, CLIP) * GAIN).round() as u8;
        }
    }
    out
}

/// The minimap's points that show the map, ready to compare: offsets from its middle in art pixels, and colours made
/// zero in the mean and one in length.
pub struct Look {
    at: Vec<(i32, i32)>,
    value: Vec<[f32; 3]>,
    /// How strong the lines are, in grey levels: a bare or dark picture says nothing.
    pub detail: f32,
    map: Mat,
    cone: Option<f64>,
    /// The least length (as in `score`) the art's lines must have at the place.
    strength: f32,
}

/// The ring of the minimap compared, in shares of its radius: off the player's arrow, and off the rim, where it fades.
const IN: f64 = 0.16;
const OUT: f64 = 0.80;

fn in_cone(cone: Option<f64>, dx: f64, dy: f64, d: f64) -> bool {
    cone.is_some_and(|c| d < 0.74 && ((dx.atan2(-dy).to_degrees() - c + 540.0).rem_euclid(360.0) - 180.0).abs() < 54.0)
}

/// What the game draws on the map, not the map: strong colours (icons, the player's arrow) and white (icons' frames).
fn drawn_on(p: &[u8]) -> bool {
    let (most, least) = (p[0].max(p[1]).max(p[2]), p[0].min(p[1]).min(p[2]));
    // (a river is strong blue too: up to 0.65 of its brightest, the icons and the arrow from 0.7)
    (most >= 150 && u32::from(most - least) * 10 >= u32::from(most) * 7) || least >= 205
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
    /// From the minimap as captured (BGR), `ui` screen pixels a 1080p pixel, drawn at `zoom`. `cone`: the way
    /// the camera looks: the white cone drawn there hides the map and its edges look like lines, so it is left out.
    pub fn new(minimap: &Mat, ui: f64, zoom: f64, cone: Option<f64>) -> Look {
        let by = zoom * ui;
        let m = if by >= 1.0 { shrink(minimap, by) } else { cv::resize(minimap, 0, 0, 1.0 / by, 1.0 / by, Interp::Linear) };
        let l = lines(&m, BLUR);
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
                if (IN..OUT).contains(&d) && !in_cone(cone, x as f64 + 0.5 - cx, y as f64 + 0.5 - cy, d) && !(marked[g] || marked[g - 1] || marked[g + 1] || marked[g - gw] || marked[g + gw]) {
                    at.push((x as i32 - (m.w / 2) as i32, y as i32 - (m.h / 2) as i32));
                    let i = (y * m.w + x) * 3;
                    value.push([f32::from(l.data[i]), f32::from(l.data[i + 1]), f32::from(l.data[i + 2])]);
                }
            }
        }
        let n = (value.len() * 3).max(1) as f32;
        let mean = value.iter().flatten().sum::<f32>() / n;
        let length = value.iter().flatten().map(|v| (v - mean) * (v - mean)).sum::<f32>().sqrt().max(1e-3);
        value.iter_mut().flatten().for_each(|v| *v = (*v - mean) / length);
        Look { strength: (length * 0.8).max(1.0), detail: length / n.sqrt() / GAIN, at, value, map: m, cone }
    }

    /// Enough of it to compare at all, however bare.
    pub fn at_all(&self) -> bool {
        self.at.len() >= 250 && self.detail >= 0.4
    }

    /// Enough of the map in it to say anything.
    pub fn useful(&self) -> bool {
        self.at.len() >= 250 && self.detail >= 1.2
    }

    /// The art around a place, close together in memory, for comparing with it many times: `reach` pixels each way.
    fn patch(&self, art: &Mat, (cx, cy): (i32, i32), reach: i32) -> Patch {
        let half = (self.map.w.max(self.map.h) / 2) as i32 + 1 + reach;
        let side = (2 * half + 1) as usize;
        let mut data = vec![NONE; side * side * 3];      // off the art there are no lines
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
        // the game draws the map fainter, never stronger: bare ground or sea, whose faint noise can be like anything, is
        // held to the minimap's own strength
        cross / length.max(self.strength)
    }

    /// The best place within `reach` art pixels of `near`, to a fraction of a pixel, and its score.
    pub fn around(&self, art: &Mat, near: P2, reach: i32) -> (P2, f64) {
        self.near(art, near, reach, 0.0)
    }

    /// As `around`, for a player expected at `near` (HOLD).
    pub fn expected(&self, art: &Mat, near: P2, reach: i32) -> (P2, f64) {
        self.near(art, near, reach, HOLD)
    }

    fn near(&self, art: &Mat, near: P2, reach: i32, hold: f32) -> (P2, f64) {
        let (cx, cy) = (near.0.round() as i32, near.1.round() as i32);
        // the coarse look goes `reach` far, the closer ones at most a few pixels further
        let art = &self.patch(art, (cx, cy), reach + 14);
        let (ox, oy) = ((near.0 - f64::from(cx)) as f32, (near.1 - f64::from(cy)) as f32);
        let like = |x: i32, y: i32| self.score(art, x, y) - hold * (x as f32 - ox).hypot(y as f32 - oy);
        let mut best = (0, 0, like(0, 0));
        let mut step = if reach >= 12 { 4 } else { 2 };
        let mut y = -reach;
        while y <= reach {
            let mut x = -reach;
            while x <= reach {
                let s = like(x, y);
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
                let s = like(x, y);
                if s > best.2 {
                    best = (x, y, s);
                }
            }
        }
        // uphill to the very top, then between the pixels (a parabola through the neighbours)
        for _ in 0..6 {
            let (bx, by, b) = best;
            for (dx, dy) in [(0, -1), (-1, 0), (1, 0), (0, 1)] {
                let s = like(bx + dx, by + dy);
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
        let fx = part(like(x - 1, y), like(x + 1, y));
        let fy = part(like(x, y - 1), like(x, y + 1));
        ((f64::from(cx + x) + fx, f64::from(cy + y) + fy), f64::from(self.score(art, x, y)))
    }
}

struct Patch {
    data: Vec<u8>,
    side: i32,
    /// Where each of the look's points is with the minimap's middle on the patch's.
    points: Vec<i32>,
}

/// A world's art as a whole search goes over it: its lines at SMALL size.
pub struct Small {
    lines: Mat,
    /// The broad colours: the same picture blurred.
    soft: Mat,
}

impl Small {
    /// `art`: the art itself, not its lines.
    pub fn new(art: &Mat) -> Small {
        let s = cv::resize(art, 0, 0, SMALL, SMALL, Interp::Area);
        let (l, b) = (lines(&s, small_blur()), soft(&s));
        // a border as wide as half the minimap, so the edges of the world can be found too
        let (w, h) = (s.w + 2 * PAD, s.h + 2 * PAD);
        let wide = |m: &Mat, around: u8| {
            let mut out = Mat::filled(w, h, 3, around);
            for y in 0..s.h {
                out.data[((y + PAD) * w + PAD) * 3..][..s.w * 3].copy_from_slice(&m.data[y * s.w * 3..][..s.w * 3]);
            }
            out
        };
        Small { lines: wide(&l, NONE), soft: wide(&b, 20) }
    }
}

const PAD: usize = 50;

fn soft(m: &Mat) -> Mat {
    let mut out = Mat::new(m.w, m.h, 3);
    for c in 0..3 {
        let g = MatF { w: m.w, h: m.h, c: 1, data: m.data.iter().skip(c).step_by(3).map(|v| f32::from(*v)).collect() };
        for (o, v) in out.data.iter_mut().skip(c).step_by(3).zip(cv2::blur(&cv2::blur(&g, 7), 7).data) {
            *o = v.round() as u8;
        }
    }
    out
}

fn small_blur() -> usize {
    (BLUR as f64 * SMALL) as usize | 1
}

fn together(lines: f64, colours: f64) -> f64 {
    0.6 * lines + 0.4 * colours
}

/// What a whole search found: the best place, its score, and the best score anywhere else.
#[derive(Clone, Copy, Debug)]
pub struct Found {
    pub at: P2,
    pub score: f64,
    pub second: f64,
    /// How alike the lines alone are at it, and the broad colours.
    #[cfg_attr(not(test), allow(dead_code))]
    pub lines: f64,
    #[cfg_attr(not(test), allow(dead_code))]
    pub colours: f64,
}

impl Found {
    pub fn sure(&self) -> bool {
        FOUND.iter().any(|&(score, clear)| self.score >= score && self.score - self.second >= clear)
    }
}

/// Still the player's place: `score` of its lines there (Look::around).
pub fn followed(look: &Look, painted: &Mat, at: P2, score: f64) -> bool {
    score >= FOLLOWED || (score >= FOLLOWED_WITH.0 && colours(look, painted, at) >= FOLLOWED_WITH.1)
}

/// How alike the broad colours are there: each colour on its own, so what shines through (a shift of them all) counts
/// little. Too vague to find a place by, but it tells two spots with much the same lines apart: -1 to 1.
fn colours(look: &Look, art: &Mat, at: P2) -> f64 {
    const STEP: usize = 12;
    let m = &look.map;
    let (cx, cy) = (m.w as f64 / 2.0, m.h as f64 / 2.0);
    let r = cx.min(cy);
    // the mean of a square of it
    let mean = |m: &Mat, x: f64, y: f64| -> Option<[f64; 3]> {
        let (x0, y0) = ((x - STEP as f64 / 2.0).round(), (y - STEP as f64 / 2.0).round());
        if x0 < 0.0 || y0 < 0.0 || x0 as usize + STEP > m.w || y0 as usize + STEP > m.h {
            return None;
        }
        let mut sum = [0u32; 3];
        for y in y0 as usize..y0 as usize + STEP {
            for p in m.data[(y * m.w + x0 as usize) * 3..][..STEP * 3].chunks_exact(3) {
                (0..3).for_each(|c| sum[c] += u32::from(p[c]));
            }
        }
        Some(sum.map(|s| f64::from(s) / (STEP * STEP) as f64))
    };
    let mut pairs = vec![];
    for gy in 0..m.h / STEP {
        for gx in 0..m.w / STEP {
            let (x, y) = ((gx as f64 + 0.5) * STEP as f64, (gy as f64 + 0.5) * STEP as f64);
            let d = (x - cx).hypot(y - cy) / r;
            if (IN..0.7).contains(&d) && !in_cone(look.cone, x - cx, y - cy, d)
                && let (Some(a), Some(b)) = (mean(m, x, y), mean(art, at.0 + x - cx, at.1 + y - cy))
            {
                pairs.push((a, b));
            }
        }
    }
    let n = pairs.len() as f64;
    if n < 12.0 {
        return 0.0;
    }
    let (mut cross, mut aa, mut bb) = (0.0, 0.0, 0.0);
    for c in 0..3 {
        let (ma, mb) = pairs.iter().fold((0.0, 0.0), |s, p| (s.0 + p.0[c] / n, s.1 + p.1[c] / n));
        for p in &pairs {
            let (a, b) = (p.0[c] - ma, p.1[c] - mb);
            (cross, aa, bb) = (cross + a * b, aa + a * a, bb + b * b);
        }
    }
    cross / ((aa * bb).sqrt() + 1e-6)
}

/// The same place looked at again in another way it may be drawn: (place, score together, lines, colours).
pub fn again(look: &Look, art: &Mat, painted: &Mat, near: P2) -> (P2, f64, f64, f64) {
    let (at, like) = look.around(art, near, 20);
    let broad = colours(look, painted, at);
    (at, together(like, broad), like, broad)
}

/// Over the whole map. `art`: its lines; `painted`: itself.
pub fn search(look: &Look, art: &Mat, painted: &Mat, small: &Small) -> Option<Found> {
    let seen = cv::resize(&look.map, 0, 0, SMALL, SMALL, Interp::Area);
    let (w, h) = (small.lines.w, small.lines.h);
    if w <= seen.w || h <= seen.h {
        return None;
    }
    let mut mask = Mat::new(seen.w, seen.h, 1);
    let (cx, cy) = (seen.w as f64 / 2.0, seen.h as f64 / 2.0);
    let r = cx.min(cy);
    let marked: Vec<bool> = seen.data.chunks_exact(3).map(drawn_on).collect();
    for y in 2..seen.h.saturating_sub(2) {
        for x in 2..seen.w.saturating_sub(2) {
            let d = (x as f64 + 0.5 - cx).hypot(y as f64 + 0.5 - cy) / r;
            // an icon's rim goes with it
            let on = (y - 2..=y + 2).any(|y| marked[y * seen.w + x - 2..=y * seen.w + x + 2].contains(&true));
            mask.data[y * seen.w + x] = u8::from((IN..OUT).contains(&d) && !on && !in_cone(look.cone, x as f64 + 0.5 - cx, y as f64 + 0.5 - cy, d)) * 255;
        }
    }
    // lines and broad colours each on their own, then together: neither drowns the other
    let planes = |m: &Mat| -> Vec<Vec<f64>> { (0..3).map(|c| m.data.iter().skip(c).step_by(3).map(|v| f64::from(*v) / 255.0).collect()).collect() };
    let like = |seen_as: &Mat, all: &Mat| Masked::new(&planes(seen_as), seen.w, seen.h, &mask).run(&planes(all), w, h);
    let mut res = like(&lines(&seen, small_blur()), &small.lines);
    let broad = like(&soft(&seen), &small.soft);
    cv2::clean_scores(&mut res);
    let mut broad = broad;
    cv2::clean_scores(&mut broad);
    for (l, b) in res.data.iter_mut().zip(&broad.data) {
        *l = together(f64::from(*l), f64::from(*b)) as f32;
    }
    let mut spots: Vec<(P2, f64, f64, f64)> = vec![];
    for _ in 0..16 {
        let (_, top, _, rough) = res.min_max_loc();
        if top < 0.02 {
            break;
        }
        let full = |v: usize, side: usize| (v as f64 + side as f64 / 2.0 - PAD as f64) / SMALL;
        let (at, like) = look.around(art, (full(rough.0, seen.w), full(rough.1, seen.h)), 8);
        let broad = colours(look, painted, at);
        spots.push((at, together(like, broad), like, broad));
        // the next one from another part of the map: the broad colours make wide hills around each
        cv2::circle_f(&mut res, rough.0 as i64, rough.1 as i64, 14, -1.0);
    }
    spots.sort_by(|a, b| b.1.total_cmp(&a.1));
    let &(at, score, like, broad) = spots.first()?;
    let second = spots.iter().filter(|s| (s.0.0 - at.0).hypot(s.0.1 - at.1) > 24.0).map(|s| s.1).fold(0.0, f64::max);
    Some(Found { at, score, second, lines: like, colours: broad })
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
        let painted = world();
        let (small, art) = (Small::new(&painted), lines(&painted, BLUR));
        for ui in [1.0, 4.0 / 3.0, 2.0] {
            let look = Look::new(&minimap(&painted, (412.0, 305.0), ui), ui, DRAWN, None);
            assert!(look.useful());
            let found = search(&look, &art, &painted, &small).unwrap();
            assert!(found.sure() && (found.at.0 - 412.0).abs() < 1.5 && (found.at.1 - 305.0).abs() < 1.5, "{ui}: {found:?}");
            let (at, score) = Look::new(&minimap(&painted, (421.0, 299.0), ui), ui, DRAWN, None).around(&art, found.at, 14);
            assert!(followed(&Look::new(&minimap(&painted, (421.0, 299.0), ui), ui, DRAWN, None), &painted, at, score) && (at.0 - 421.0).abs() < 1.5 && (at.1 - 299.0).abs() < 1.5, "{ui}: {at:?} {score}");
        }
    }

    /// A see-through minimap at night: everything darker, bluer and flatter. Its lines still say where it is.
    #[test]
    fn what_shines_through_changes_nothing() {
        let painted = world();
        let (small, art) = (Small::new(&painted), lines(&painted, BLUR));
        let mut mm = minimap(&painted, (412.0, 305.0), 2.0);
        for p in mm.data.chunks_exact_mut(3) {
            for (v, behind) in p.iter_mut().zip([150.0, 70.0, 40.0]) {
                *v = (f64::from(*v) * 0.5 + behind * 0.5) as u8;
            }
        }
        let found = search(&Look::new(&mm, 2.0, DRAWN, None), &art, &painted, &small).unwrap();
        assert!(found.sure() && (found.at.0 - 412.0).abs() < 1.5 && (found.at.1 - 305.0).abs() < 1.5, "{found:?}");
    }

    #[test]
    fn a_bare_picture_says_nothing() {
        assert!(!Look::new(&Mat::filled(210, 210, 3, 40), 1.0, DRAWN, None).useful());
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
                std::hint::black_box(Look::new(&mm, ui, DRAWN, None));
            }
            let look_us = t.elapsed().as_micros() / 200;
            let look = Look::new(&mm, ui, DRAWN, None);
            let t = std::time::Instant::now();
            for i in 0..200 {
                std::hint::black_box(look.around(&art, (410.0 + f64::from(i % 5), 303.0), 14));
            }
            println!("ui {ui}: a look {look_us} us, {} points; a place {} us", look.at.len(), t.elapsed().as_micros() / 200);
        }
    }
}
