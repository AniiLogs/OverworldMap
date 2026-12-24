//! The player's place on a world's map from the minimap.
//!
//! Inside its ring the minimap is the world's art, north up, drawn the same way at any hour, in any weather and in every
//! world: 0.70 of the art's colour and an even veil (`Tone`; measured on 250 real pictures, 20 Dec 2026: at 4K 97 of 100
//! pixels are within 5 grey levels of it). On top lie the camera's white cone, a sprite of known shape (`Cone`), the
//! player's arrow and icons. So the art's own colours are worked back from the picture (`Look`), the cone taken off,
//! and the place is where the art differs least, **in grey levels**: the right one is off by 2 to 5, others by 10 and
//! more. (Until 0.4 only the likeness of shapes counted, which says nothing on bare ground.)
//!
//! - **Following** compares about a thousand points with the art right around where the player is expected.
//! - **Searching** the whole map goes over a quarter-size copy of it at once (Fourier transforms), then compares the best
//!   spots found there at full size.

use alogs_sanctum::cv::{self, Interp, Mat};
use alogs_sanctum::vision::P2;
use rustfft::num_complex::Complex32;
use rustfft::{Fft, FftPlanner};
use std::sync::Arc;

/// How the minimap is drawn: screen pixels (at 1080p) per art pixel, everywhere but in a close-up area (world.rs).
pub const DRAWN: f64 = 1.2;

/// How the art's colours (BGR) look on the minimap: `gain` of them and a veil over them. A screen or a capture that
/// changes colours changes these a little: learned as the player is followed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tone {
    pub gain: f32,
    pub veil: [f32; 3],
}

impl Default for Tone {
    fn default() -> Tone {
        Tone { gain: 0.70, veil: [54.5, 50.5, 50.5] }
    }
}

/// The ring of the minimap compared, in shares of its radius: off the player's arrow, and off the rim, where it fades.
const IN: f64 = 0.17;
const OUT: f64 = 0.72;

/// The camera's cone: how white it is (percent) by distance (from 0.15, every 0.05 of the radius) and direction off its
/// middle (from -56 degrees, every 8), and half its width in degrees by distance. Measured as Tone.
mod sprite {
    pub const FROM: f64 = 0.15;
    pub const STEP: f64 = 0.05;
    pub const WIDE: [f64; 12] = [58.5, 56.5, 54.0, 52.5, 50.5, 48.8, 47.2, 45.3, 43.0, 41.8, 40.5, 38.0];
    pub const WHITE: [[f32; 15]; 12] = [
        [70.0, 70.0, 70.0, 70.0, 70.0, 70.0, 70.0, 70.0, 69.0, 69.0, 69.0, 69.0, 69.0, 69.0, 69.0],
        [68.5, 68.5, 68.5, 68.5, 68.5, 68.5, 68.5, 68.5, 68.0, 67.5, 67.0, 66.5, 66.0, 66.0, 66.0],
        [65.5, 65.5, 65.0, 65.0, 65.0, 65.0, 65.0, 65.0, 64.5, 64.0, 63.0, 62.5, 62.0, 62.0, 62.0],
        [59.5, 59.5, 60.0, 60.0, 60.0, 60.0, 60.0, 59.5, 59.0, 58.0, 57.0, 56.0, 55.5, 55.0, 55.0],
        [53.0, 53.0, 53.0, 53.0, 52.5, 53.0, 53.0, 52.5, 52.0, 51.0, 49.5, 48.5, 47.5, 47.0, 47.0],
        [44.0, 44.0, 44.0, 44.0, 44.0, 44.0, 44.0, 43.5, 43.0, 42.0, 41.0, 39.5, 38.5, 38.0, 38.0],
        [34.5, 34.5, 34.5, 35.0, 35.5, 35.5, 35.5, 35.0, 34.5, 33.5, 32.0, 31.0, 29.5, 29.0, 29.0],
        [25.5, 25.5, 25.5, 26.0, 26.5, 27.5, 27.5, 27.5, 27.0, 25.5, 24.5, 23.0, 21.5, 21.0, 21.0],
        [17.0, 17.0, 17.0, 17.5, 19.0, 19.5, 20.0, 20.0, 19.5, 18.5, 17.5, 16.0, 14.5, 13.0, 13.0],
        [10.0, 10.0, 10.0, 11.0, 12.5, 13.5, 14.0, 14.5, 14.0, 13.0, 12.0, 10.5, 9.0, 8.0, 8.0],
        [5.5, 5.5, 6.0, 7.0, 8.0, 9.0, 9.5, 9.5, 9.0, 8.5, 8.0, 7.0, 5.0, 3.0, 3.0],
        [2.0, 2.0, 2.5, 3.5, 4.5, 5.0, 6.0, 6.0, 5.5, 5.0, 4.5, 3.5, 2.0, 1.0, 1.0],
    ];

    /// Where a distance lies in the tables: a row and how far to the next.
    fn row(d: f64) -> (usize, f64) {
        let at = ((d - FROM) / STEP).clamp(0.0, 10.999);
        (at as usize, at.fract())
    }

    pub fn wide(d: f64) -> f64 {
        let (r, f) = row(d);
        WIDE[r] * (1.0 - f) + WIDE[r + 1] * f
    }

    /// 0 to 1, for a direction inside the cone.
    pub fn white(d: f64, off: f64) -> f32 {
        let (r, f) = row(d);
        let at = ((off + 56.0) / 8.0).clamp(0.0, 13.999);
        let (c, g) = (at as usize, at.fract() as f32);
        let on = |r: usize| WHITE[r][c] * (1.0 - g) + WHITE[r][c + 1] * g;
        (on(r) * (1.0 - f as f32) + on(r + 1) * f as f32) / 100.0
    }
}

/// Degrees from `to` to `from`, -180 to 180.
fn turned(from: f64, to: f64) -> f64 {
    (from - to + 540.0).rem_euclid(360.0) - 180.0
}

/// The mean colour of a square of the picture `side` wide around (x, y).
fn boxed(m: &Mat, x: f64, y: f64, side: f64) -> Option<[f32; 3]> {
    let edge = |v: f64| v.round() as i64;
    let (x0, y0) = (edge(x - side / 2.0), edge(y - side / 2.0));
    let (x1, y1) = (edge(x + side / 2.0).max(x0 + 1), edge(y + side / 2.0).max(y0 + 1));
    if x0 < 0 || y0 < 0 || x1 > m.w as i64 || y1 > m.h as i64 {
        return None;
    }
    let mut s = [0u32; 3];
    for y in y0..y1 {
        for p in m.data[(y as usize * m.w + x0 as usize) * 3..(y as usize * m.w + x1 as usize) * 3].chunks_exact(3) {
            (0..3).for_each(|c| s[c] += u32::from(p[c]));
        }
    }
    let n = ((x1 - x0) * (y1 - y0)) as f32;
    Some(s.map(|v| v as f32 / n))
}

/// The way the camera looks, from the white cone: both its edges must be there, as bright a step as the cone makes at
/// each distance, whatever the map under it. Degrees clockwise from north, or None when no cone shows. `near`: the way it
/// looked a moment ago, where it is looked for first.
pub fn camera(minimap: &Mat, near: Option<f64>) -> Option<f64> {
    const RINGS: [f64; 9] = [0.21, 0.24, 0.27, 0.30, 0.33, 0.36, 0.40, 0.44, 0.48];
    const OFF: f64 = 4.0;
    const MOST: f32 = 45.0;
    let r = minimap.w.min(minimap.h) as f64 / 2.0;
    let (cx, cy) = (minimap.w as f64 / 2.0, minimap.h as f64 / 2.0);
    let side = (r / 60.0).max(1.0);
    let around: Vec<[f32; 3]> = RINGS.iter().flat_map(|d| (0..360).map(move |a| {
        let (s, c) = f64::from(a).to_radians().sin_cos();
        (cx + s * d * r, cy - c * d * r)
    })).map(|(x, y)| boxed(minimap, x, y, side).unwrap_or([0.0; 3])).collect();
    let ring: Vec<(f64, f32, f32)> = RINGS.iter().map(|&d| (sprite::wide(d), sprite::white(d, -50.0), sprite::white(d, 50.0))).collect();
    let off = |th: f64| -> f32 {
        let mut sum = 0.0;
        for (i, &(wide, left, right)) in ring.iter().enumerate() {
            for (edge, out, white) in [(th - wide, -OFF, left), (th + wide, OFF, right)] {
                let at = |a: f64| &around[i * 360 + (a.round() as i64).rem_euclid(360) as usize];
                let (o, n) = (at(edge + out), at(edge - out));
                let e = (0..3).map(|c| (n[c] - (o[c] * (1.0 - white) + 255.0 * white)).abs()).sum::<f32>() / 3.0;
                // white on white is no edge
                let step = (0..3).map(|c| n[c] - o[c]).sum::<f32>() / 3.0;
                sum += if step < 8.0 { MOST } else { e.min(MOST) };
            }
        }
        sum / (RINGS.len() * 2) as f32
    };
    let least = |ways: &mut dyn Iterator<Item = i64>| ways.map(|a| (a, off(a as f64))).min_by(|a, b| a.1.total_cmp(&b.1)).filter(|b| b.1 <= SEEN);
    const SEEN: f32 = 17.0;
    // every third way first: the dip is wider than that
    let rough = near.and_then(|n| least(&mut (-8..=8).map(|d| n.round() as i64 + d * 3))).or_else(|| {
        (0..120).map(|a| (a * 3, off((a * 3) as f64))).min_by(|a, b| a.1.total_cmp(&b.1)).filter(|b| b.1 <= SEEN + 10.0)
    })?;
    let best = least(&mut (rough.0 - 3..=rough.0 + 3))?;
    // the middle of the dip: it is as wide as the gap at the edges
    let (mut sum, mut by) = (0.0, 0.0);
    for d in -8i64..=8 {
        let w = f64::from((best.1 + 12.0 - off((best.0 + d) as f64)).max(0.0));
        (sum, by) = (sum + w * d as f64, by + w);
    }
    Some((best.0 as f64 + sum / by).rem_euclid(360.0))
}

/// Surely drawn over the map: darker than the veil lets anything be, as white as no art under it, or a colour stronger
/// than any of the art's through it (icons, their frames, the player's arrow). What is missed here is off by more than
/// MOST and counts little.
fn drawn_on(p: &[u8]) -> bool {
    let (most, least) = (p[0].max(p[1]).max(p[2]), p[0].min(p[1]).min(p[2]));
    least < 40 || least >= 248 || (most >= 150 && u32::from(most - least) * 100 >= u32::from(most) * 72)
}

/// A point further off than this many grey levels counts as this: something is drawn there.
const MOST: f32 = 12.0;
/// ...but where only a tint lies over the map (a quest's circle), a point still differs from its neighbour as the art
/// does: it counts as off by that and this much more.
const TINTED: f32 = 6.0;
/// Points are this many art pixels apart, and never more than ROOM of them.
const EVERY: i32 = 3;
const ROOM: usize = 1536;

/// A point of the minimap: where it is from the middle in art pixels, the art's colour worked back from it, and how
/// much of that colour the picture holds (less under the cone).
#[derive(Clone, Copy)]
struct Point {
    x: i32,
    y: i32,
    art: [f32; 3],
    part: f32,
}

/// The minimap's points that show the map, ready to compare.
#[derive(Clone)]
pub struct Look {
    points: Vec<Point>,
    /// For each point one two steps on, or itself.
    beside: Vec<u32>,
    /// The furthest one, in art pixels.
    half: i32,
    /// The same at a quarter of the size, for the whole map.
    quarter: Vec<Point>,
}

impl Look {
    /// From the minimap as captured (BGR), `ui` screen pixels a 1080p pixel, drawn at `zoom`. `cone`: the way the camera
    /// looks (`camera`).
    pub fn new(minimap: &Mat, ui: f64, zoom: f64, cone: Option<f64>, tone: &Tone) -> Look {
        Look::with(minimap, ui, zoom, cone, tone, false)
    }

    /// As `new`, ready for `search` too.
    pub fn whole(minimap: &Mat, ui: f64, zoom: f64, cone: Option<f64>, tone: &Tone) -> Look {
        Look::with(minimap, ui, zoom, cone, tone, true)
    }

    fn with(m: &Mat, ui: f64, zoom: f64, cone: Option<f64>, tone: &Tone, search: bool) -> Look {
        const CELL: usize = 4;
        let by = zoom * ui;
        let (gw, gh) = (m.w.div_ceil(CELL), m.h.div_ceil(CELL));
        let mut marked = vec![false; gw * gh];
        for (y, row) in m.data.chunks_exact(m.w * 3).enumerate() {
            for (x, p) in row.chunks_exact(3).enumerate() {
                if drawn_on(p) {
                    marked[y / CELL * gw + x / CELL] = true;
                }
            }
        }
        // an icon's soft rim goes with it
        let wide = (3.0 * ui / CELL as f64).ceil() as i32;
        let near = |x: f64, y: f64| {
            let (x, y) = (x as i32 / CELL as i32, y as i32 / CELL as i32);
            (y - wide..=y + wide).any(|y| (x - wide..=x + wide).any(|x| x >= 0 && y >= 0 && (x as usize) < gw && (y as usize) < gh && marked[y as usize * gw + x as usize]))
        };
        let (cx, cy) = (m.w as f64 / 2.0, m.h as f64 / 2.0);
        let r = cx.min(cy);
        // points `step` screen pixels apart, each the mean of a square as wide as `side`
        let points = |every: i32, art: f64, gap: f64| -> Vec<Point> {
            let n = (r * OUT / art) as i32 / every;
            let mut out = Vec::with_capacity((4 * n * n) as usize);
            for y in -n..=n {
                for x in -n..=n {
                    let (dx, dy) = (f64::from(x * every) * art, f64::from(y * every) * art);
                    let d = dx.hypot(dy) / r;
                    if !(IN..OUT).contains(&d) {
                        continue;
                    }
                    let mut white = 0.0;
                    if let Some(c) = cone {
                        let off = turned(dx.atan2(-dy).to_degrees(), c);
                        let edge = off.abs() - sprite::wide(d);
                        // the edge itself: as wide as the point and what the direction may be off by
                        if edge.abs() < gap + (art / 2.0 / (d * r)).to_degrees() {
                            continue;
                        }
                        if edge < 0.0 {
                            white = sprite::white(d, off);
                        }
                    }
                    let Some(p) = boxed(m, cx + dx, cy + dy, art) else { continue };
                    if near(cx + dx, cy + dy) {
                        continue;
                    }
                    let part = (1.0 - white) * tone.gain;
                    let art = [0, 1, 2].map(|c| (p[c] - 255.0 * white - (1.0 - white) * tone.veil[c]) / part);
                    // no colour of the art would look like this
                    if art.iter().any(|v| *v < -25.0 || *v > 280.0) {
                        continue;
                    }
                    out.push(Point { x: x * every, y: y * every, art, part });
                }
            }
            out
        };
        let mut fine = points(EVERY, by, 2.0);
        fine.shrink_to_fit();
        let side = 2 * (r * OUT / by) as i32 / EVERY + 5;
        let mut index = vec![u32::MAX; (side * side) as usize];
        let spot = |x: i32, y: i32| ((y / EVERY + side / 2) * side + x / EVERY + side / 2) as usize;
        for (i, p) in fine.iter().enumerate() {
            index[spot(p.x, p.y)] = i as u32;
        }
        let beside = fine.iter().enumerate().map(|(i, p)| {
            // across and down by turns, so lines of every way count
            let ways = if i % 2 == 0 { [(2, 0), (0, 2)] } else { [(0, 2), (2, 0)] };
            ways.iter().map(|(x, y)| index[spot(p.x + x * EVERY, p.y + y * EVERY)]).find(|i| *i != u32::MAX).unwrap_or(i as u32)
        }).collect();
        Look { half: (r * OUT / by) as i32 + 1, quarter: if search { points(1, by * QUARTER as f64, 2.0) } else { vec![] }, points: fine, beside }
    }

    /// Enough of the map shows to compare.
    pub fn useful(&self) -> bool {
        self.points.len() >= 350
    }

    /// The art around a place, close together in memory, for comparing with it many times: `reach` pixels each way.
    fn patch(&self, art: &Mat, (cx, cy): (i32, i32), reach: i32) -> Patch {
        let half = self.half + 1 + reach;
        let side = (2 * half + 1) as usize;
        // off the art it goes on as at its edge (the sea)
        let mut data = vec![0u8; side * side * 3];
        let (x0, y0) = (cx - half, cy - half);
        for (y, row) in data.chunks_exact_mut(side * 3).enumerate() {
            let from = &art.data[(y0 + y as i32).clamp(0, art.h as i32 - 1) as usize * art.w * 3..][..art.w * 3];
            let (a, b) = (x0.clamp(0, art.w as i32), (x0 + side as i32).clamp(0, art.w as i32));
            if a < b {
                row[(a - x0) as usize * 3..(b - x0) as usize * 3].copy_from_slice(&from[a as usize * 3..b as usize * 3]);
            }
            for x in (0..(a - x0).min(side as i32)).chain((b - x0).max(0)..side as i32) {
                let x1 = (x0 + x).clamp(0, art.w as i32 - 1) as usize * 3;
                row[x as usize * 3..x as usize * 3 + 3].copy_from_slice(&from[x1..x1 + 3]);
            }
        }
        let at = self.points.iter().map(|p| ((p.y + half) * side as i32 + p.x + half) * 3).collect();
        Patch { data, side: side as i32, at }
    }

    /// How far off the art is with the minimap's middle at (x, y) of the patch's: the mean square in grey levels of the
    /// minimap, a point at most MOST.
    fn off(&self, p: &Patch, x: i32, y: i32) -> f32 {
        let shift = (y * p.side + x) * 3;
        // each point's difference, then all of them with their neighbours'
        let mut buffer = [[0.0f32; 4]; ROOM];
        let n = self.points.len().min(ROOM);
        for ((out, &i), v) in buffer.iter_mut().zip(&p.at).zip(&self.points) {
            let c = &p.data[(i + shift) as usize..][..3];
            for k in 0..3 {
                out[k] = (f32::from(c[k]) - v.art[k]) * v.part;
            }
        }
        let mut sum = 0.0f32;
        for (d, &j) in buffer[..n].iter().zip(&self.beside) {
            let other = &buffer[(j as usize).min(ROOM - 1)];
            let own = d[0] * d[0] + d[1] * d[1] + d[2] * d[2];
            let (a, b, c) = (d[0] - other[0], d[1] - other[1], d[2] - other[2]);
            let tinted = (a * a + b * b + c * c) * 0.5 + 3.0 * TINTED * TINTED;
            sum += own.min(tinted).min(3.0 * MOST * MOST);
        }
        sum / (3 * n.max(1)) as f32
    }

    /// As `off`, from every third point and by colour alone: enough to choose where to look closely.
    fn roughly_off(&self, p: &Patch, x: i32, y: i32) -> f32 {
        self.roughly(p, x, y, 3)
    }

    /// ...from every `nth` point.
    fn roughly(&self, p: &Patch, x: i32, y: i32, nth: usize) -> f32 {
        let shift = (y * p.side + x) * 3;
        let mut sum = 0.0f32;
        for (&i, v) in p.at.iter().zip(&self.points).step_by(nth) {
            let c = &p.data[(i + shift) as usize..][..3];
            let d = [0, 1, 2].map(|k| f32::from(c[k]) - v.art[k]);
            sum += ((d[0] * d[0] + d[1] * d[1] + d[2] * d[2]) * v.part * v.part).min(3.0 * MOST * MOST);
        }
        sum / self.points.len().max(1) as f32
    }

    /// The best place within `reach` art pixels of `near`, to a fraction of a pixel.
    pub fn around(&self, art: &Mat, near: P2, reach: i32) -> Fit {
        self.near(art, near, reach, 0.0)
    }

    /// As `around`, for a player expected at `near` (HOLD).
    pub fn expected(&self, art: &Mat, near: P2, reach: i32) -> Fit {
        self.near(art, near, reach, HOLD)
    }

    fn near(&self, art: &Mat, near: P2, reach: i32, hold: f32) -> Fit {
        // a place is in the art's pixels from its corner: the middle of the first one is 0.5
        let (cx, cy) = ((near.0 - 0.5).round() as i32, (near.1 - 0.5).round() as i32);
        // the coarse look goes `reach` far, the closer ones at most a few pixels further
        let patch = &self.patch(art, (cx, cy), reach + 14);
        let (ox, oy) = ((near.0 - 0.5 - f64::from(cx)) as f32, (near.1 - 0.5 - f64::from(cy)) as f32);
        let like = |x: i32, y: i32| self.off(patch, x, y) + hold * (x as f32 - ox).hypot(y as f32 - oy);
        let roughly = |x: i32, y: i32| self.roughly_off(patch, x, y) + hold * (x as f32 - ox).hypot(y as f32 - oy);
        let mut best = (0, 0, roughly(0, 0));
        let mut step = if reach >= 12 { 4 } else { 2 };
        let mut y = -reach;
        while y <= reach {
            let mut x = -reach;
            while x <= reach {
                let s = roughly(x, y);
                if s < best.2 {
                    best = (x, y, s);
                }
                x += step;
            }
            y += step;
        }
        // from here on with every point, and never worse than where the player is expected
        let expected = like(0, 0);
        best.2 = like(best.0, best.1);
        if expected <= best.2 {
            best = (0, 0, expected);
        }
        while step > 1 {
            step /= 2;
            let (bx, by, _) = best;
            for (dx, dy) in [(-1, -1), (0, -1), (1, -1), (-1, 0), (1, 0), (-1, 1), (0, 1), (1, 1)] {
                let (x, y) = (bx + dx * step, by + dy * step);
                let s = like(x, y);
                if s < best.2 {
                    best = (x, y, s);
                }
            }
        }
        // downhill to the very bottom, then between the pixels (a parabola through the neighbours)
        for _ in 0..6 {
            let (bx, by, b) = best;
            for (dx, dy) in [(0, -1), (-1, 0), (1, 0), (0, 1)] {
                let s = like(bx + dx, by + dy);
                if s < best.2 {
                    best = (bx + dx, by + dy, s);
                }
            }
            if best.2 >= b {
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
        // how much worse a few pixels off: the least of all ways (along a straight edge it is no worse)
        let off = self.off(patch, x, y);
        let held = [(-6, 0), (6, 0), (0, -6), (0, 6), (-4, -4), (4, -4), (-4, 4), (4, 4), (-6, -2), (6, 2), (-2, -6), (2, 6), (-6, 2), (6, -2), (-2, 6), (2, -6)].map(|(dx, dy)| self.off(patch, x + dx, y + dy).sqrt()).into_iter().fold(f32::MAX, f32::min) - off.sqrt();
        Fit { at: (f64::from(cx + x) + 0.5 + fx, f64::from(cy + y) + 0.5 + fy), off: f64::from(off).sqrt(), held: f64::from(held), shift: [0.0; 3] }
    }

    /// How far off the art is at the best other place close by, 7 to RIVAL pixels from `at`: a whole search takes places
    /// this close for one, yet under fog a stretch of coast or a row of houses can fit as well a few metres on.
    fn rival(&self, art: &Mat, at: P2) -> f64 {
        self.rival_under(art, at, None)
    }

    /// As `rival`, when all that is asked is whether one is off by less than `under`: looked for with fewer points, and
    /// one far above it is not followed downhill. Half the work, for every fourth look while following.
    fn rival_under(&self, art: &Mat, at: P2, under: Option<f32>) -> f64 {
        let (nth, kept) = if under.is_some() { (6, 12) } else { (3, 8) };
        let (cx, cy) = ((at.0 - 0.5).round() as i32, (at.1 - 0.5).round() as i32);
        let patch = &self.patch(art, (cx, cy), RIVAL);
        let mut rough: Vec<(f32, i32, i32)> = (-RIVAL..=RIVAL).step_by(3).flat_map(|y| (-RIVAL..=RIVAL).step_by(3).map(move |x| (x, y)))
            .filter(|(x, y)| (49..=RIVAL * RIVAL).contains(&(x * x + y * y))).map(|(x, y)| (self.roughly(patch, x, y, nth), x, y)).collect();
        rough.sort_by(|a, b| a.0.total_cmp(&b.0));
        // the few best of them closely, each downhill as far as it stays away
        let mut least = f32::MAX;
        for &(_, x, y) in rough.iter().take(kept) {
            let mut best = (self.off(patch, x, y), x, y);
            let far = under.is_some_and(|u| best.0.sqrt() > u * 1.5);
            for _ in 0..if far { 0 } else { 4 } {
                let (b, bx, by) = best;
                for (dx, dy) in [(0, -1), (-1, 0), (1, 0), (0, 1)] {
                    let (x, y) = (bx + dx, by + dy);
                    if x * x + y * y >= 49 && x.abs() <= RIVAL && y.abs() <= RIVAL {
                        let s = self.off(patch, x, y);
                        if s < best.0 {
                            best = (s, x, y);
                        }
                    }
                }
                if best.0 >= b {
                    break;
                }
            }
            least = least.min(best.0);
            if under.is_some_and(|u| least.sqrt() < u) {
                break;
            }
        }
        least.sqrt().into()
    }

    /// No other place close by fits as well as this one (`rival`, FOUND).
    pub fn alone(&self, art: &Mat, fit: &Fit) -> bool {
        let least = fit.off * FOUND.1;
        self.rival_under(art, fit.at, Some(least as f32)) >= least
    }

    /// The same seen on a screen whose colours are off by this much (`shift`).
    fn shifted(&self, by: [f32; 3]) -> Look {
        let points = self.points.iter().map(|p| Point { art: [0, 1, 2].map(|c| p.art[c] - by[c]), ..*p }).collect();
        Look { points, beside: self.beside.clone(), quarter: vec![], ..*self }
    }

    /// The colours' shift at a place, art's grey levels: what the Tone is off by.
    fn shift(&self, art: &Mat, at: P2) -> [f32; 3] {
        let (x, y) = ((at.0 - 0.5).round() as i32, (at.1 - 0.5).round() as i32);
        let mut s = [0.0f32; 3];
        for round in 0..3 {
            let (mut sum, mut n) = ([0.0f32; 3], 0.0f32);
            for p in &self.points {
                let c = &art.data[((y + p.y).clamp(0, art.h as i32 - 1) as usize * art.w + (x + p.x).clamp(0, art.w as i32 - 1) as usize) * 3..][..3];
                let d = [0, 1, 2].map(|k| p.art[k] - f32::from(c[k]));
                if round == 0 || (0..3).all(|k| (d[k] - s[k]).abs() < 30.0 / round as f32) {
                    (0..3).for_each(|k| sum[k] += d[k] * p.part);
                    n += p.part;
                }
            }
            if n < 1.0 {
                return [0.0; 3];
            }
            s = sum.map(|v| v / n);
        }
        s
    }
}

impl Tone {
    /// The colours as found by a search that had to shift them.
    pub fn shifted(&self, by: [f32; 3]) -> Tone {
        Tone { veil: [0, 1, 2].map(|c| self.veil[c] + by[c] * self.gain), ..*self }
    }

    /// A little nearer to how the colours look here, at a place that is sure.
    pub fn learn(&mut self, look: &Look, art: &Mat, at: P2, share: f32) {
        let usual = Tone::default();
        let s = look.shift(art, at);
        for c in 0..3 {
            self.veil[c] = (self.veil[c] + s[c] * self.gain * share).clamp(usual.veil[c] - 35.0, usual.veil[c] + 35.0);
        }
    }
}

/// How far a rival close by is looked for (`rival`), in art pixels: as far as a whole search takes for one place.
const RIVAL: i32 = 30;

/// While following, a place is worth this much less a pixel away from where the player is expected: on bare ground,
/// where everything looks alike, the map then keeps still instead of jumping about.
const HOLD: f32 = 0.03;

struct Patch {
    data: Vec<u8>,
    side: i32,
    /// Where each of the look's points is with the minimap's middle on the patch's.
    at: Vec<i32>,
}

/// A place and how well it fits.
#[derive(Clone, Copy, Debug)]
pub struct Fit {
    pub at: P2,
    /// How far off the art is there, in grey levels of the minimap (0 to MOST): 2 to 5 at the right place.
    pub off: f64,
    /// How much more a few pixels away: near 0 the ground looks alike all around.
    pub held: f64,
    /// What the colours are shifted by for it to fit (art's grey levels): nothing on a usual screen.
    pub shift: [f32; 3],
}

impl Fit {
    /// The ground pins the place down (HOLDS).
    pub fn holds(&self) -> bool {
        self.held >= HOLDS.0 + HOLDS.1 * (self.off - 2.0).max(0.0)
    }

    /// Still the player's place.
    pub fn followed(&self) -> bool {
        self.off <= FOLLOWED
    }
}

/// Followed while the art is no further off than this: half the minimap may be covered (fog over land not yet explored).
pub const FOLLOWED: f64 = 8.5;
/// A place found by a whole search is taken when the art is no further off than this, the next best place further by this
/// many times, and the place holds (HOLDS) by this many times what it must.
const FOUND: (f64, f64, f64) = (8.5, 1.06, 1.0);
/// ...or by this much, when two searches a little way apart agree (Found::again).
const LIKELY: (f64, f64, f64) = (9.0, 1.06, 0.6);
/// A place holds when the art is further off a few pixels away (Fit::held) by this much, and this much more for each
/// level it is off beyond 2. This is what tells a right place from a wrong one: of 8,400 minimaps looked for on the three
/// worlds (2,400 of them another world's; measure.rs `margins`, 20 Dec 2026) every wrong place held by 0.16 at most, by
/// 0.04 where the art was off by less than 5; the right ones hold by 1 to 4, by less only along a single straight edge.
const HOLDS: (f64, f64) = (0.2, 0.03);

/// The small copy for a whole search is this many times smaller.
const QUARTER: usize = 4;

/// A world's art as a whole search goes over it: a quarter of its size, transformed once.
pub struct Small {
    w: usize,
    h: usize,
    grid: Grid,
    /// Blue and green as one complex picture; red, and the colours' squares.
    bg: Vec<Complex32>,
    rs: Vec<Complex32>,
}

/// Two-dimensional Fourier transforms of one size.
struct Grid {
    w: usize,
    h: usize,
    rows: [Arc<dyn Fft<f32>>; 2],
    columns: [Arc<dyn Fft<f32>>; 2],
}

impl Grid {
    /// At least this large: sizes of small factors, which go fast.
    fn new(w: usize, h: usize) -> Grid {
        let fast = |n: usize| (n..).find(|m| [2, 3, 5].iter().fold(*m, |mut m, p| { while m % p == 0 { m /= p; } m }) == 1).unwrap();
        let (w, h) = (fast(w), fast(h));
        let mut p = FftPlanner::new();
        Grid { w, h, rows: [p.plan_fft_forward(w), p.plan_fft_inverse(w)], columns: [p.plan_fft_forward(h), p.plan_fft_inverse(h)] }
    }

    /// Rows and columns changed over, in blocks that stay in the cache.
    fn over(a: &[Complex32], w: usize, h: usize) -> Vec<Complex32> {
        const B: usize = 16;
        let mut out = vec![Complex32::default(); w * h];
        for (y0, x0) in (0..h).step_by(B).flat_map(|y| (0..w).step_by(B).map(move |x| (y, x))) {
            for y in y0..(y0 + B).min(h) {
                for x in x0..(x0 + B).min(w) {
                    out[x * h + y] = a[y * w + x];
                }
            }
        }
        out
    }

    /// (A look is a few rows of the grid: the empty ones stay empty.)
    fn forward(&self, mut a: Vec<Complex32>) -> Vec<Complex32> {
        for row in a.chunks_exact_mut(self.w).filter(|r| r.iter().any(|v| v.re != 0.0 || v.im != 0.0)) {
            self.rows[0].process(row);
        }
        let mut t = Grid::over(&a, self.w, self.h);
        self.columns[0].process(&mut t);
        t
    }

    fn back(&self, mut t: Vec<Complex32>) -> Vec<Complex32> {
        self.columns[1].process(&mut t);
        let mut a = Grid::over(&t, self.h, self.w);
        self.rows[1].process(&mut a);
        a
    }
}

/// Colours in the small copy are kept around 0 and 1: single numbers stay exact enough.
const MIDDLE: f32 = 110.0;
const SCALE: f32 = 64.0;

impl Small {
    pub fn new(art: &Mat) -> Small {
        Small::of(&Small::shrunk(art))
    }

    /// The art as small as a search uses it: the dearer half of `new`, kept with the art (world.rs).
    pub fn shrunk(art: &Mat) -> Mat {
        cv::resize(art, (art.w / QUARTER).max(1), (art.h / QUARTER).max(1), 0.0, 0.0, Interp::Area)
    }

    pub fn of(s: &Mat) -> Small {
        // room around it for half a minimap to hang over the edges, where the sea goes on
        let grid = Grid::new(s.w + 2 * PAD, s.h + 2 * PAD);
        let (mut bg, mut rs) = (vec![Complex32::default(); grid.w * grid.h], vec![Complex32::default(); grid.w * grid.h]);
        for y in 0..grid.h {
            for x in 0..grid.w {
                let within = |v: usize, n: usize| v.saturating_sub(PAD).min(n - 1);
                let p = &s.data[(within(y, s.h) * s.w + within(x, s.w)) * 3..][..3];
                let v = [0, 1, 2].map(|c| (f32::from(p[c]) - MIDDLE) / SCALE);
                bg[y * grid.w + x] = Complex32::new(v[0], v[1]);
                rs[y * grid.w + x] = Complex32::new(v[2], v.iter().map(|v| v * v).sum());
            }
        }
        let (bg, rs) = std::thread::scope(|t| {
            let rs = t.spawn(|| grid.forward(rs));
            (grid.forward(bg), rs.join().unwrap())
        });
        Small { w: s.w, h: s.h, bg, rs, grid }
    }
}

const PAD: usize = 20;

/// What a whole search found: the best place, and how far off the next best one is.
#[derive(Clone, Copy, Debug)]
pub struct Found {
    pub at: P2,
    pub off: f64,
    pub next: f64,
    /// As Fit's.
    pub held: f64,
    /// As Fit's.
    pub shift: [f32; 3],
}

impl Found {
    fn over(&self, (off, times, holds): (f64, f64, f64)) -> bool {
        self.off <= off && self.next >= self.off * times && self.held >= holds * (HOLDS.0 + HOLDS.1 * (self.off - 2.0).max(0.0))
    }

    pub fn sure(&self) -> bool {
        self.over(FOUND)
    }

    /// Not sure by itself, but an earlier search `dt` seconds before said the same, seen from somewhere else: a look-alike
    /// would have to lie the same way from a second look-alike.
    pub fn again(&self, before: &Found, dt: f64) -> bool {
        let gone = (self.at.0 - before.at.0).hypot(self.at.1 - before.at.1);
        self.over(LIKELY) && before.over(LIKELY) && (APART..APART + FASTEST * dt).contains(&gone)
    }
}

/// Two searches that count as two: this many art pixels apart, and no faster than anyone rides.
const APART: f64 = 10.0;
pub const FASTEST: f64 = 60.0;

/// A whole search's sums over the art for some of the look's points, at every place of the small copy.
struct Sums {
    /// Each place's sum of part² (seen - art)², in the small copy's own units.
    plain: Vec<f32>,
    /// The art's colours summed under the points, and the points' own.
    by: Vec<[f32; 3]>,
    sum: [f32; 3],
    n: f32,
    count: usize,
}

impl Sums {
    /// off(place) = sum of part² (seen - art - shift)², the shift of the colours free but dear: what is needed of the art
    /// at every place are sums of it under the look's points, which are correlations.
    fn new(points: &mut dyn Iterator<Item = &Point>, small: &Small, shifts: bool) -> Sums {
        let g = &small.grid;
        let size = g.w * g.h;
        let (mut a, mut b, mut m) = (vec![Complex32::default(); size], vec![Complex32::default(); size], vec![Complex32::default(); size]);
        let (mut n, mut sum, mut power, mut count) = (0.0f32, [0.0f32; 3], 0.0f32, 0);
        for p in points {
            let w = p.part * p.part;
            let v = p.art.map(|v| (v - MIDDLE) / SCALE);
            let i = p.y.rem_euclid(g.h as i32) as usize * g.w + p.x.rem_euclid(g.w as i32) as usize;
            a[i] = Complex32::new(v[0], v[1]) * w;
            // red with red, and the squares with the points alone
            b[i] = Complex32::new(v[2], -0.5) * w;
            m[i] = Complex32::new(w, 0.0);
            n += w;
            count += 1;
            (0..3).for_each(|c| sum[c] += w * v[c]);
            power += w * v.iter().map(|v| v * v).sum::<f32>();
        }
        let k = 1.0 / size as f32;
        let at = |o: usize| (o / small.w + PAD) * g.w + o % small.w + PAD;
        let places = small.w * small.h;
        // (each transform some 25 ms of a large map: as many at once as do not need one another)
        let (plain, by) = std::thread::scope(|s| {
            // the sums for a shift cost as much again: left out where it is not forgiven
            let shifted = shifts.then(|| s.spawn(move || {
                crate::follow::below_normal();
                let m = g.forward(m);
                let of = |x: &[Complex32]| g.back(x.iter().zip(&m).map(|(x, m)| x * m.conj() * k).collect());
                std::thread::scope(|s| {
                    let r = s.spawn(|| { crate::follow::below_normal(); of(&small.rs) });
                    let bg = of(&small.bg);
                    let r = r.join().expect("a part of a search");
                    (0..places).map(|o| { let i = at(o); [bg[i].re, bg[i].im, r[i].re] }).collect()
                })
            }));
            let (a, b) = if shifts {
                let b = s.spawn(move || { crate::follow::below_normal(); g.forward(b) });
                (g.forward(a), b.join().expect("a part of a search"))
            } else {
                (g.forward(a), g.forward(b))
            };
            let cross = g.back(small.bg.iter().zip(&a).zip(small.rs.iter().zip(&b)).map(|((x, a), (y, b))| (x * a.conj() + y * b.conj()) * k).collect());
            let plain = (0..places).map(|o| power - 2.0 * cross[at(o)].re).collect();
            (plain, shifted.map_or(vec![], |h| h.join().expect("a part of a search")))
        });
        Sums { plain, by, sum, n, count }
    }

    /// How far off each place is, a shift of all the colours forgiven by `forgiven` of it.
    fn off(&self, forgiven: f32) -> Vec<f32> {
        self.plain.iter().zip(&self.by).map(|(p, by)| p - (0..3).map(|c| (self.sum[c] - by[c]).powi(2)).sum::<f32>() / self.n.max(1e-6) * forgiven).collect()
    }
}

/// The places of the small copy that fit best: with the minimap as one, or (`sliced`) in PARTS slices like a cake's, a
/// slice off by CAPPED at most. Fog or a quest's circle over some of it then spoils those slices alone; as one, the right
/// place can be worse than a wrong one.
fn spots(look: &Look, small: &Small, sliced: bool) -> Vec<P2> {
    let mut off = if sliced {
        let mut all = vec![0.0f32; small.w * small.h];
        let slices = side_by_side(PARTS, PARTS, |part| Sums::new(&mut look.quarter.iter().filter(|p| {
                let way = f64::from(p.x).atan2(f64::from(p.y)).to_degrees().rem_euclid(360.0);
                (way / (360.0 / PARTS as f64)) as usize % PARTS == part
            }), small, false));
        for s in slices {
            if s.count < 8 {
                continue;
            }
            let most = CAPPED * CAPPED * 3.0 * s.count as f32 / (SCALE * SCALE);
            all.iter_mut().zip(&s.plain).for_each(|(a, o)| *a += o.min(most));
        }
        all
    } else {
        Sums::new(&mut look.quarter.iter(), small, true).off(SHIFTED)
    };
    let mut out = vec![];
    for _ in 0..KEPT {
        let Some((i, _)) = off.iter().enumerate().filter(|v| *v.1 < f32::MAX).min_by(|a, b| a.1.total_cmp(b.1)) else { break };
        let (x, y) = (i % small.w, i / small.w);
        let q = QUARTER as f64;
        out.push(((x as f64 + 0.5) * q, (y as f64 + 0.5) * q));
        // the next one from another part of the map
        for y in y.saturating_sub(5)..(y + 6).min(small.h) {
            off[y * small.w + x.saturating_sub(5)..y * small.w + (x + 6).min(small.w)].fill(f32::MAX);
        }
    }
    out
}

/// `f` of each number up to `n`, in their order, on `threads` threads.
pub fn side_by_side<T: Send>(n: usize, threads: usize, f: impl Fn(usize) -> T + Sync) -> Vec<T> {
    let each = n.div_ceil(threads).max(1);
    std::thread::scope(|s| {
        let runs: Vec<_> = (0..n).step_by(each).map(|from| {
            let f = &f;
            s.spawn(move || {
                crate::follow::below_normal();
                (from..(from + each).min(n)).map(f).collect::<Vec<T>>()
            })
        }).collect();
        runs.into_iter().flat_map(|h| h.join().expect("a part of a search")).collect()
    })
}

/// Over the whole map: the places that fit best, the best first (`look` from Look::whole). `sliced`: see `spots`.
pub fn places(look: &Look, art: &Mat, small: &Small, sliced: bool) -> Vec<Fit> {
    if look.quarter.len() < 60 || !look.useful() {
        return vec![];
    }
    let spots = spots(look, small, sliced);
    let mut out: Vec<Fit> = side_by_side(spots.len(), 4, |i| look.around(art, spots[i], 5));
    // nothing fits: the screen or the capture may change the colours; each place is given the shift it would need
    if out.iter().all(|f| f.off > UNFIT) {
        for f in &mut out {
            let s = look.shift(art, f.at).map(|v| v.clamp(-MOST_SHIFT, MOST_SHIFT));
            let other = look.shifted(s).around(art, f.at, 4);
            if other.off < f.off {
                *f = Fit { shift: s, ..other };
            }
        }
    }
    out.sort_by(|a, b| a.off.total_cmp(&b.off));
    out
}

/// The best place is further off than this: other colours are tried.
const UNFIT: f64 = 6.0;
/// The most the colours of a screen are taken to be off by, in the art's grey levels.
const MOST_SHIFT: f32 = 45.0;

/// Places looked at closely.
const KEPT: usize = 24;
/// How much of a shift of all the colours (Tone off) is forgiven.
const SHIFTED: f32 = 0.5;
/// The slices a whole search takes the minimap in, and how far off a slice counts at most (grey levels).
const PARTS: usize = 6;
const CAPPED: f32 = 8.0;

/// Over the whole map: the best place and how it stands against the others.
#[cfg(test)]
pub fn search(look: &Look, art: &Mat, small: &Small) -> Option<Found> {
    search_unless(look, art, small, &|_| false)
}

/// `search`, but for its slower half (in slices) where `better` says that another map has a clearly better place than
/// the best here, so far off.
pub fn search_unless(look: &Look, art: &Mat, small: &Small, better: &dyn Fn(f64) -> bool) -> Option<Found> {
    let found = |all: &[Fit]| {
        let best = all.first()?;
        let next = all.iter().find(|s| (s.at.0 - best.at.0).hypot(s.at.1 - best.at.1) > 24.0);
        Some(Found { at: best.at, off: best.off, held: best.held, shift: best.shift, next: next.map_or(f64::from(MOST), |n| n.off) })
    };
    // what is sure so far must also be the one place of its kind close by
    let alone = |f: Found| if f.sure() { Found { next: f.next.min(look.shifted(f.shift).rival(art, f.at)), ..f } } else { f };
    let mut all = places(look, art, small, false);
    let first = alone(found(&all)?);
    if first.sure() || better(first.off) {
        return Some(first);
    }
    // not sure: something may lie over part of the minimap, and the right place not be among these at all
    all.extend(places(look, art, small, true));
    all.sort_by(|a, b| a.off.total_cmp(&b.off));
    found(&all).map(alone)
}

/// The cone's shape, for drawing minimaps as the game does (measure.rs): how white it is there.
#[cfg(test)]
pub fn cone_white(d: f64, off: f64) -> f64 {
    let edge = sprite::wide(d) + 1.0 - off.abs();
    if d > 0.74 { 0.0 } else { f64::from(sprite::white(d, off)) * (edge / 2.0).clamp(0.0, 1.0) }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A made-up world: soft hills of colour, no two places alike.
    pub(crate) fn world() -> Mat {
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
            [0.0, 1.0, 2.0].map(|k| (100.0 + 60.0 * f(x, y, k)) as u8)
        }).collect() }
    }

    /// The minimap the game would draw of it at a place, with the camera's cone.
    pub(crate) fn minimap(art: &Mat, at: P2, ui: f64, tone: &Tone, cone: f64) -> Mat {
        let side = (210.0 * ui) as usize;
        let half = side as f64 / 2.0;
        let mut m = Mat::new(side, side, 3);
        for (i, out) in m.data.chunks_exact_mut(3).enumerate() {
            let (dx, dy) = ((i % side) as f64 + 0.5 - half, (i / side) as f64 + 0.5 - half);
            let p = |c: f64, most: usize| (c / (DRAWN * ui)).clamp(0.0, most as f64 - 1.0) as usize;
            let from = (p(at.1 * DRAWN * ui + dy, art.h) * art.w + p(at.0 * DRAWN * ui + dx, art.w)) * 3;
            let white = cone_white(dx.hypot(dy) / half, turned(dx.atan2(-dy).to_degrees(), cone)) as f32;
            for (c, o) in out.iter_mut().enumerate() {
                *o = ((f32::from(art.data[from + c]) * tone.gain + tone.veil[c]) * (1.0 - white) + 255.0 * white).round() as u8;
            }
        }
        m
    }

    fn near(a: P2, b: P2) -> bool {
        (a.0 - b.0).hypot(a.1 - b.1) < 1.0
    }

    #[test]
    fn a_place_is_found_then_followed_at_any_interface_size() {
        let art = world();
        let (small, tone) = (Small::new(&art), Tone::default());
        for (ui, cone) in [(1.0, 10.0), (4.0 / 3.0, 130.0), (2.0, 275.0)] {
            let mm = minimap(&art, (412.0, 305.0), ui, &tone, cone);
            let seen = camera(&mm, None).unwrap();
            assert!(turned(seen, cone).abs() < 3.0, "{ui}: looks {seen}, not {cone}");
            let found = search(&Look::whole(&mm, ui, DRAWN, Some(seen), &tone), &art, &small).unwrap();
            assert!(found.sure() && near(found.at, (412.0, 305.0)), "{ui}: {found:?}");
            let mm = minimap(&art, (421.0, 299.0), ui, &tone, cone + 5.0);
            let fit = Look::new(&mm, ui, DRAWN, camera(&mm, Some(seen)), &tone).around(&art, found.at, 14);
            assert!(fit.followed() && near(fit.at, (421.0, 299.0)) && fit.held > 1.0, "{ui}: {fit:?}");
        }
    }

    /// A screen or capture that changes the colours: found all the same, and learned.
    #[test]
    fn other_colours_are_found_and_learned() {
        let art = world();
        let small = Small::new(&art);
        let odd = Tone { gain: 0.70, veil: Tone::default().veil.map(|v| v - 20.0) };
        let mm = minimap(&art, (412.0, 305.0), 2.0, &odd, 80.0);
        let found = search(&Look::whole(&mm, 2.0, DRAWN, Some(80.0), &Tone::default()), &art, &small).unwrap();
        assert!(near(found.at, (412.0, 305.0)), "{found:?}");
        let learned = Tone::default().shifted(found.shift);
        assert!((0..3).all(|c| (learned.veil[c] - odd.veil[c]).abs() < 5.0), "{learned:?}");
    }

    /// Another world's minimap, a menu, nothing at all: never a place.
    #[test]
    fn what_is_no_map_of_this_world_is_not_found() {
        let art = world();
        let (small, tone) = (Small::new(&art), Tone::default());
        // the same world mirrored is like it in everything but its places
        let mut other = art.clone();
        for row in other.data.chunks_exact_mut(art.w * 3) {
            row.reverse();
        }
        let mm = minimap(&other, (500.0, 400.0), 2.0, &tone, 0.0);
        assert!(!search(&Look::whole(&mm, 2.0, DRAWN, camera(&mm, None), &tone), &art, &small).unwrap().sure());
        for flat in [0, 40, 120, 250] {
            let mm = Mat::filled(420, 420, 3, flat);
            assert_eq!(camera(&mm, None), None);
            assert!(!search(&Look::whole(&mm, 2.0, DRAWN, None, &tone), &art, &small).is_some_and(|f| f.sure()));
        }
    }

    /// Two searches agree only when the player went from one place to the other.
    #[test]
    fn two_unsure_searches_agree_a_little_way_apart() {
        // neither holds enough to be sure by itself
        let f = |x: f64, next: f64| Found { at: (x, 100.0), off: 3.0, next, held: 0.18, shift: [0.0; 3] };
        assert!(!f(100.0, 3.6).sure() && f(125.0, 3.6).again(&f(100.0, 3.6), 0.6));
        // standing still it is the same picture once more; too far, another look-alike; no better than the next, nothing
        assert!(!f(103.0, 3.6).again(&f(100.0, 3.6), 0.6) && !f(300.0, 3.6).again(&f(100.0, 3.6), 0.6) && !f(125.0, 3.1).again(&f(100.0, 3.6), 0.6));
    }

    /// What makes a search sure: the place holds, the more the further off the art is, and no other fits as well.
    #[test]
    fn a_place_is_sure_when_it_holds_and_stands_alone() {
        let f = |off: f64, next: f64, held: f64| Found { at: (0.0, 0.0), off, next, held, shift: [0.0; 3] };
        assert!(f(3.0, 6.0, 1.5).sure() && f(3.0, 3.3, 0.3).sure() && f(7.0, 7.6, 0.4).sure());
        // a wrong place fits as well a few pixels on (measured: it holds by 0.16 at most), whatever the next best one
        assert!(!f(3.0, 6.0, 0.16).sure() && !f(7.0, 9.0, 0.3).sure());
        // another place as good, or nothing like the minimap at all
        assert!(!f(3.0, 3.1, 1.5).sure() && !f(9.0, 12.0, 2.0).sure());
    }

    /// Fog over land not yet explored, a quest's circle: the place under what is left of the minimap is found.
    #[test]
    fn a_place_is_found_with_a_third_of_the_minimap_covered() {
        let art = world();
        let (small, tone) = (Small::new(&art), Tone::default());
        for (ui, cone, at) in [(1.0, 200.0, (412.0, 305.0)), (2.0, 20.0, (233.0, 471.0)), (4.0 / 3.0, 300.0, (640.0, 180.0))] {
            let mut mm = minimap(&art, at, ui, &tone, cone);
            let side = mm.w;
            for (i, p) in mm.data.chunks_exact_mut(3).enumerate() {
                let (x, y) = ((i % side) as f64 / side as f64, (i / side) as f64 / side as f64);
                if x + y > 1.25 {
                    // fog
                    p.copy_from_slice(&[150, 140, 132]);
                } else if (x - 0.3).hypot(y - 0.35) < 0.18 {
                    // a tint
                    p.iter_mut().zip([230.0, 170.0, 60.0]).for_each(|(v, c)| *v = (f32::from(*v) * 0.7 + c * 0.3) as u8);
                }
            }
            let found = search(&Look::whole(&mm, ui, DRAWN, camera(&mm, None), &tone), &art, &small).unwrap();
            assert!(found.sure() && near(found.at, at), "{ui}: {found:?}");
        }
    }

    /// Ground that repeats a few metres on (a row of houses, a fence): fits there as well, so it is not sure.
    #[test]
    fn a_place_with_its_like_close_by_is_not_sure() {
        let mut art = world();
        let w = art.w;
        // stripes every 18 pixels over nearly all of the hills
        for (i, p) in art.data.chunks_exact_mut(3).enumerate() {
            let stripe = 100.0 + 55.0 * ((i % w) as f64 * std::f64::consts::TAU / 18.0).sin();
            p.iter_mut().for_each(|v| *v = (stripe * 0.94 + f64::from(*v) * 0.06) as u8);
        }
        let (small, tone) = (Small::new(&art), Tone::default());
        let mm = minimap(&art, (412.0, 305.0), 2.0, &tone, 80.0);
        let look = Look::whole(&mm, 2.0, DRAWN, Some(80.0), &tone);
        let here = look.around(&art, (412.0, 305.0), 4);
        assert!(look.rival(&art, here.at) < here.off * 1.06, "{here:?} {}", look.rival(&art, here.at));
        assert!(!search(&look, &art, &small).unwrap().sure());
    }

    /// By hand, what it costs: `cargo test --release -- --ignored --nocapture cost`.
    #[test]
    #[ignore]
    fn cost() {
        let art = world();
        let small = Small::new(&art);
        for ui in [1.0, 4.0 / 3.0, 2.0] {
            let tone = Tone::default();
            let mm = minimap(&art, (412.0, 305.0), ui, &tone, 40.0);
            let time = |f: &mut dyn FnMut()| {
                let t = std::time::Instant::now();
                (0..200).for_each(|_| f());
                t.elapsed().as_micros() / 200
            };
            let camera_us = time(&mut || { std::hint::black_box(camera(&mm, Some(38.0))); });
            let look_us = time(&mut || { std::hint::black_box(Look::new(&mm, ui, DRAWN, Some(40.0), &tone)); });
            let look = Look::new(&mm, ui, DRAWN, Some(40.0), &tone);
            let place_us = time(&mut || { std::hint::black_box(look.expected(&art, (413.0, 303.0), 14)); });
            let rival_us = time(&mut || { std::hint::black_box(look.rival(&art, (412.0, 305.0))); });
            let here = look.around(&art, (412.0, 305.0), 4);
            let alone_us = time(&mut || { std::hint::black_box(look.alone(&art, &here)); });
            println!("ui {ui}: a rival {rival_us} us, alone {alone_us} us");
            let t = std::time::Instant::now();
            std::hint::black_box(search(&Look::whole(&mm, ui, DRAWN, Some(40.0), &tone), &art, &small));
            println!("ui {ui}: the camera {camera_us} us, a look {look_us} us, {} points, a place {place_us} us; this small world {} ms", look.points.len(), t.elapsed().as_millis());
        }
    }
}
