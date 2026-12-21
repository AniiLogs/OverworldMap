//! Our pins over the game's own full map (M): which part of the world it shows, read from the picture. Key points of
//! the picture (ORB, as Sanctum Helper places its island map) are matched to the art's, and the scale and shift that
//! most of them agree on is the view (the game neither turns nor stretches its map). A view is only used once the art
//! drawn at it looks like the picture, part by part (`check`): when it can't be told for sure, nothing is drawn.

use alogs_sanctum::cv::{self, Interp, Mat, MatF};
use alogs_sanctum::cv2;
use crate::follow::Trace;
use crate::world::World;
use alogs_sanctum::capture::GameWindow;
use alogs_sanctum::features::{self, Desc};
use crate::part::Part;
use std::path::Path;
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
    pts: Vec<(f32, f32)>,
    desc: Vec<Desc>,
    cells: Vec<Vec<u32>>,
    across: usize,
    pub size: (usize, usize),
    small: Mat,
}

impl Keys {
    /// From the art (BGR): ORB at full size, half and a quarter (the full map shows the art at about a third of its size
    /// up to twice it), CLAHE first as for the picture.
    pub fn of(art: &Mat) -> Keys {
        let gray = cv::bgr2gray(art);
        let (mut pts, mut desc) = (vec![], vec![]);
        for s in [1.0, 0.5, 0.25] {
            let g = if s == 1.0 { gray.clone() } else { cv::resize(&gray, 0, 0, s, s, Interp::Area) };
            let n = (g.w * g.h / 400).clamp(500, 40_000);
            let (k, d) = features::orb(&cv2::clahe(&g), n);
            pts.extend(k.iter().map(|p| ((f64::from(p.x) / s) as f32, (f64::from(p.y) / s) as f32)));
            desc.extend(d);
        }
        let small = cv::resize(&gray, 0, 0, 1.0 / SMALL, 1.0 / SMALL, Interp::Area);
        Keys::with(pts, desc, (art.w, art.h), small)
    }

    fn with(pts: Vec<(f32, f32)>, desc: Vec<Desc>, size: (usize, usize), small: Mat) -> Keys {
        let across = (size.0 as f64 / CELL).ceil().max(1.0) as usize;
        let down = (size.1 as f64 / CELL).ceil().max(1.0) as usize;
        let mut cells = vec![vec![]; across * down];
        for (i, p) in pts.iter().enumerate() {
            let (cx, cy) = (((f64::from(p.0) / CELL) as usize).min(across - 1), ((f64::from(p.1) / CELL) as usize).min(down - 1));
            cells[cy * across + cx].push(i as u32);
        }
        Keys { pts, desc, cells, across, size, small }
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
    pub fn load_or_make(home: &Path, art: &Mat) -> Keys {
        let png = std::fs::metadata(home.join("art.png")).ok();
        let from = png.as_ref().map(|m| (m.len(), m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis() as u64)));
        let file = home.join("keys.bin");
        if let Some(from) = from
            && let Some(k) = std::fs::read(&file).ok().and_then(|b| Keys::read(&b, from, art))
        {
            return k;
        }
        let k = Keys::of(art);
        if let Some(from) = from {
            let tmp = file.with_extension("tmp");
            let _ = std::fs::write(&tmp, k.bytes(from)).and_then(|()| std::fs::rename(&tmp, &file));
        }
        k
    }

    /// "OWKEY1", the art's width and height (u32 LE), the PNG's size and time (u64 LE), the count (u32 LE), then each
    /// point (x, y: f32 LE) and descriptor (4 x u64 LE).
    fn bytes(&self, (len, ms): (u64, u64)) -> Vec<u8> {
        let mut out = b"OWKEY1".to_vec();
        out.extend((self.size.0 as u32).to_le_bytes());
        out.extend((self.size.1 as u32).to_le_bytes());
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

    fn read(b: &[u8], from: (u64, u64), art: &Mat) -> Option<Keys> {
        let u32_at = |i: usize| b.get(i..i + 4).map(|v| u32::from_le_bytes(v.try_into().unwrap()));
        let u64_at = |i: usize| b.get(i..i + 8).map(|v| u64::from_le_bytes(v.try_into().unwrap()));
        if b.get(..6)? != b"OWKEY1" || (u32_at(6)? as usize, u32_at(10)? as usize) != (art.w, art.h) || (u64_at(14)?, u64_at(22)?) != from {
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
        let small = cv::resize(&cv::bgr2gray(art), 0, 0, 1.0 / SMALL, 1.0 / SMALL, Interp::Area);
        Some(Keys::with(pts, desc, (art.w, art.h), small))
    }
}

/// The game's interface over its full map, in 1080p pixels: left, top, width, height, a negative left or top being
/// from the right or the bottom: the title, the zoom bar, the world and the place, the other world and the buttons, the
/// energy. No pin is drawn there, and `check` leaves them out.
const COVERED: [(f64, f64, f64, f64); 5] = [(0.0, 0.0, 260.0, 110.0), (0.0, 300.0, 150.0, 420.0), (0.0, -170.0, 520.0, 170.0), (-440.0, -210.0, 440.0, 210.0), (-360.0, 0.0, 360.0, 110.0)];

/// Under the game's interface (a point of the picture, px).
pub fn covered((x, y): (f64, f64), (w, h): (usize, usize)) -> bool {
    let ui = h as f64 / 1080.0;
    COVERED.iter().any(|&(l, t, zw, zh)| {
        let (l, t) = (if l < 0.0 { w as f64 + l * ui } else { l * ui }, if t < 0.0 { h as f64 + t * ui } else { t * ui });
        (l..l + zw * ui).contains(&x) && (t..t + zh * ui).contains(&y)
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
}

/// The picture of the game, made ready once: gray at `LOOK_W` wide and at half that, and its key points when asked.
pub struct Picture {
    pub size: (usize, usize),
    f: f64,
    gray: Mat,
    half: Mat,
    keys: std::sync::OnceLock<(Vec<(f64, f64)>, Vec<Desc>)>,
}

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
        let gray = if small.c == 1 { small } else { cv::bgr2gray(&small) };
        let half = cv::resize(&gray, LOOK_W / 2, h / 2, 0.0, 0.0, Interp::Area);
        Picture { size, f, gray, half, keys: std::sync::OnceLock::new() }
    }

    /// Key points, none of the interface's.
    fn points(&self) -> &(Vec<(f64, f64)>, Vec<Desc>) {
        self.keys.get_or_init(|| {
            let (k, desc) = features::orb(&cv2::clahe(&self.gray), 3000);
            k.iter().map(|p| (f64::from(p.x) / self.f, f64::from(p.y) / self.f)).zip(desc).filter(|(p, _)| !covered(*p, self.size)).unzip()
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
    if let Some(s) = near.and_then(|v| follow(pic, keys, v)) {
        return Ok(s);
    }
    find(pic, keys, near)
}

/// The view by key points, near `near` first.
pub fn find(pic: &Picture, keys: &Keys, near: Option<View>) -> Result<Seen, Miss> {
    let (kps, _) = pic.points();
    if kps.len() < 40 {
        return Err(Miss::Bare);
    }
    let around = near.map(|v| {
        let (a, b) = (v.to_art((0.0, 0.0)), v.to_art((pic.size.0 as f64, pic.size.1 as f64)));
        let (mx, my) = ((b.0 - a.0) * 0.75, (b.1 - a.1) * 0.75);
        (a.0 - mx, a.1 - my, b.0 + mx, b.1 + my)
    });
    let mut fit = around.and_then(|r| fit(pic, keys, &keys.within(Some(r))));
    if fit.is_none() {
        fit = self::fit(pic, keys, &keys.within(None));
    }
    let (view, agree, matched) = fit.ok_or(Miss::NoFit)?;
    if !(0.15..=4.0).contains(&view.by) {
        return Err(Miss::Scale);
    }
    let (alike, parts) = check(pic, keys, view);
    let seen = Seen { view, followed: false, agree, matched, alike, parts };
    if sure(&seen) { Ok(seen) } else { Err(Miss::Unlike) }
}

/// Enough for drawing: found by many key points agreeing, or followed (where there are none to say so) closer still;
/// and the art like the picture in most parts that show anything.
fn sure(s: &Seen) -> bool {
    let agreed = s.followed || s.agree >= 20 && s.agree * 4 >= s.matched;
    agreed && s.parts >= 10 && s.alike >= if s.followed { 0.7 } else { 0.6 }
}

/// Zooms a step of the game's may have changed the last view by, the same first.
const STEPS: [f64; 7] = [1.0, 1.25, 0.8, 1.5625, 0.64, 1.953, 0.512];

/// Followed from the view had: at each zoom (about the middle), the art drawn there and lined up with the picture by
/// phase correlation; the best that `check` takes.
pub fn follow(pic: &Picture, keys: &Keys, had: View) -> Option<Seen> {
    let (w, h) = (pic.half.w, pic.half.h);
    let window = cv2::hanning(w, h);
    let seen = {
        let mut m = MatF::new(w, h, 1);
        let mean = pic.half.data.iter().map(|&v| f64::from(v)).sum::<f64>() / (w * h) as f64;
        for (i, v) in pic.half.data.iter().enumerate() {
            m.data[i] = ((f64::from(*v) - mean) * f64::from(window.data[i])) as f32;
        }
        m
    };
    let per = pic.per();
    let middle = (pic.size.0 as f64 / 2.0, pic.size.1 as f64 / 2.0);
    let mut tried = vec![];
    for k in STEPS {
        // zoomed about the middle of the picture
        let c = had.to_art(middle);
        let by = had.by * k;
        let v = View { by, at: (c.0 - by * middle.0, c.1 - by * middle.1) };
        let (response, moved) = line_up(keys, v, &seen, per, &window);
        tried.push((response, moved));
        // the same zoom, clearly lined up: no other needed
        if k == 1.0 && response > 0.25 {
            break;
        }
    }
    tried.sort_by(|a, b| b.0.total_cmp(&a.0));
    for (_, v) in tried.into_iter().take(2) {
        // once more from there: the art drawn where the picture is, the last of the shift
        let v = line_up(keys, v, &seen, per, &window).1;
        let (alike, parts) = check(pic, keys, v);
        let s = Seen { view: v, followed: true, agree: 0, matched: 0, alike, parts };
        if sure(&s) {
            return Some(s);
        }
    }
    None
}

/// The art drawn at `v` lined up with the picture (`seen`, as `art_at` makes it): how clearly, and the view it shows.
fn line_up(keys: &Keys, v: View, seen: &MatF, per: f64, window: &MatF) -> (f64, View) {
    let drawn = art_at(keys, v, (seen.w, seen.h), per, window);
    let (dx, dy, response) = cv2::phase_correlate(&drawn, seen, None);
    // the picture is the art moved by (dx, dy) of its pixels: the art's place there is that much back
    (response, View { by: v.by, at: (v.at.0 - dx * per * v.by, v.at.1 - dy * per * v.by) })
}

/// The art (gray) at a view, `w` x `h` pixels of `per` game pixels each, less its mean, windowed; outside the art, its
/// mean.
fn art_at(keys: &Keys, v: View, (w, h): (usize, usize), per: f64, window: &MatF) -> MatF {
    let art = &keys.small;
    let mut vals = vec![f32::NAN; w * h];
    let (mut sum, mut n) = (0.0, 0usize);
    for y in 0..h {
        for x in 0..w {
            let (ax, ay) = v.to_art(((x as f64 + 0.5) * per, (y as f64 + 0.5) * per));
            if let Some(g) = sample(art, ax / SMALL - 0.5, ay / SMALL - 0.5) {
                vals[y * w + x] = g as f32;
                (sum, n) = (sum + g, n + 1);
            }
        }
    }
    let mean = if n == 0 { 0.0 } else { (sum / n as f64) as f32 };
    let mut m = MatF::new(w, h, 1);
    for (i, v) in vals.iter().enumerate() {
        m.data[i] = (if v.is_nan() { 0.0 } else { v - mean }) * window.data[i];
    }
    m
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
    let train: Vec<Desc> = among.iter().map(|&i| keys.desc[i as usize]).collect();
    let (mut src, mut dst) = (vec![], vec![]);
    for (q, t, d1, d2) in features::knn2(desc, &train) {
        if f64::from(d1) <= 0.8 * f64::from(d2) {
            src.push(kps[q]);
            let p = keys.pts[among[t] as usize];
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
            if covered((cx, cy), pic.size) {
                continue;
            }
            let (mut a, mut b) = (Vec::with_capacity(side * side), Vec::with_capacity(side * side));
            for y in ty * side..(ty + 1) * side {
                for x in tx * side..(tx + 1) * side {
                    if let Some(v) = at(x, y) {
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
            // plain on both (the sea, the dark around the art): says nothing
            if saa / n < 16.0 && sbb / n < 16.0 {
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

/// What the full map shows, for the drawing: the world, the view, and when the picture it was read from was taken.
#[derive(Clone)]
pub struct Shown {
    pub world: Arc<World>,
    pub view: View,
    pub size: (usize, usize),
    pub taken: Instant,
}

/// The full map's side of the follower: the key points of the world's art, and looks at the game's picture on a thread
/// of their own, one at a time.
#[derive(Default)]
pub struct Watch {
    keys: Option<(&'static str, Arc<Keys>)>,
    making: Option<(&'static str, JoinHandle<Keys>)>,
    looking: Option<JoinHandle<Result<Seen, Miss>>>,
    /// The world and view of the last look, for following on from it.
    had: Option<View>,
    next: Option<Instant>,
    misses: usize,
    said: Option<Instant>,
    /// The watch's own reader of the game's picture (part.rs), and the last picture a view was had from.
    reader: Option<Part>,
    last: Option<Vec<u8>>,
}

/// How many times smaller each way the watch asks for the game's picture, `w` across: as small as still gives a look
/// its `LOOK_W` (a quarter at 4K, half at 1080p and 1440p), which is all it uses of it.
pub fn shrink(w: usize) -> u8 {
    [4u8, 2].into_iter().find(|&s| w / usize::from(s) >= LOOK_W).unwrap_or(0)
}

/// Whether a picture `got` across and down is the whole of a game `size` across and down, the same or evenly smaller.
fn whole((gw, gh): (usize, usize), (w, h): (usize, usize)) -> bool {
    [1, 2, 4].iter().any(|s| (gw, gh) == (w / s, h / s))
}

impl Watch {
    /// Each turn of the follower's loop, with the world (its own map, not a cave's or a floor's: the full map shows the
    /// world). `open`: the minimap is gone, so the full map may be open; `map_said`: the game's map wrote the player's
    /// place a moment ago (only it does), so it is open for sure.
    pub fn step(&mut self, full: &Arc<Mutex<Option<Shown>>>, data: &Path, world: &Arc<World>, game: &GameWindow, on: bool, open: bool, map_said: bool) {
        let id = world.region.id;
        if self.keys.as_ref().is_none_or(|k| k.0 != id) && self.making.as_ref().is_none_or(|m| m.0 != id) && on {
            let (home, w) = (data.join("maps").join(id), world.clone());
            self.making = Some((id, std::thread::spawn(move || {
                crate::follow::below_normal();
                Keys::load_or_make(&home, &w.art)
            })));
        }
        if let Some((made, h)) = self.making.take_if(|m| m.1.is_finished())
            && let Ok(k) = h.join()
        {
            self.keys = Some((made, Arc::new(k)));
        }
        if let Some(h) = self.looking.take_if(|h| h.is_finished()) {
            match h.join() {
                Ok(Ok(seen)) => {
                    self.had = Some(seen.view);
                    self.misses = 0;
                    if self.said.is_none_or(|t| t.elapsed() > Duration::from_secs(5)) {
                        self.said = Some(Instant::now());
                        Trace::write(format!("full map: {} at x{:.2}, {}", world.region.name, 1.0 / seen.view.by, if seen.followed { "followed" } else { "found" }));
                    }
                }
                Ok(Err(why)) => {
                    self.had = None;
                    *full.lock().unwrap() = None;
                    self.misses += 1;
                    // on the game's map, soon again; elsewhere (another menu) seldom: a look there costs most of a second
                    self.next = Some(Instant::now() + Duration::from_millis(if map_said { 150 } else { 1500 }));
                    if map_said && self.misses % 20 == 1 {
                        Trace::write(format!("full map: not lined up ({why:?}, {} times)", self.misses));
                    }
                }
                Err(_) => self.had = None,
            }
        }
        if !(on && open) {
            self.had = None;
            if full.lock().unwrap().take().is_some() {
                Trace::write("full map: closed".into());
            }
            return;
        }
        let Some((kid, keys)) = self.keys.clone().filter(|k| k.0 == id) else { return };
        if self.looking.is_some() || self.next.is_some_and(|t| Instant::now() < t && !map_said) {
            return;
        }
        let (_, _, w, h) = game.client;
        let size = (w.max(0) as usize, h.max(0) as usize);
        // through a reader of its own, as small as a look uses it (part.rs): not the whole picture through the
        // minimap's, which had the app copy all of it 30 times a second (its processor share 10% of a core with the
        // map open at 4K, and 1 to 4% so; small_reader and the two builds side by side, 21 Dec 2026)
        let reader = self.reader.get_or_insert_with(|| Part::new(3));
        let Some(m) = reader.whole(game.handle, shrink(size.0)) else { return };
        if !whole((m.w, m.h), size) {
            return;
        }
        crate::cost::count("full map pictures");
        let taken = Instant::now() - reader.age();
        let _ = kid;
        // the very same picture as the one the view was had from shows the same view: nothing is looked for again
        if let (Some(view), true) = (self.had, self.last.as_ref().is_some_and(|l| *l == m.data)) {
            crate::cost::count("full map unchanged");
            *full.lock().unwrap() = Some(Shown { world: world.clone(), view, size, taken });
            return;
        }
        self.last = Some(m.data.clone());
        let (near, full, world) = (self.had, full.clone(), world.clone());
        self.looking = Some(std::thread::spawn(move || {
            crate::follow::below_normal();
            let pic = Picture::sized(&m, size);
            let got = match near.and_then(|v| follow(&pic, &keys, v)) {
                Some(s) => Ok(s),
                None => {
                    // not where it was: nothing is drawn while it is looked for
                    if near.is_some() {
                        *full.lock().unwrap() = None;
                    }
                    find(&pic, &keys, near)
                }
            };
            if let Ok(s) = &got {
                *full.lock().unwrap() = Some(Shown { world, view: s.view, size: pic.size, taken });
            }
            got
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A made-up art: blobs of light and dark at every size, like a map's.
    fn ground(x: f64, y: f64) -> f64 {
        let mut v = 128.0;
        for (k, a) in [(0.013, 40.0), (0.031, 30.0), (0.077, 20.0), (0.19, 10.0)] {
            v += a * ((x * k + 1.3).sin() * (y * k * 1.1 + 0.7).cos() + (x * k * 0.7 - y * k * 0.9 + 2.0).sin());
        }
        v.clamp(0.0, 255.0)
    }

    fn keys(w: usize, h: usize) -> Keys {
        let small = Mat { w: w / 4, h: h / 4, c: 1, data: (0..w / 4 * h / 4).map(|i| ground(((i % (w / 4)) * 4) as f64 + 1.5, ((i / (w / 4)) * 4) as f64 + 1.5) as u8).collect() };
        Keys::with(vec![], vec![], (w, h), small)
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
    fn a_dragged_or_zoomed_map_is_followed_to_its_new_view() {
        let k = keys(4000, 3000);
        let had = View { by: 1.2, at: (900.0, 700.0) };
        for (by, at) in [(1.2, (900.0, 700.0)), (1.2, (960.0, 655.0)), (1.2 * 1.25, (700.0, 450.0)), (1.2 * 0.8, (1100.0, 900.0))] {
            let truth = View { by, at };
            let pic = Picture::of(&picture(truth, (1920, 1080)));
            let s = follow(&pic, &k, had).unwrap_or_else(|| panic!("{truth:?} not followed"));
            // a pixel of the picture at most, all over it
            for q in [(0.0, 0.0), (1920.0, 1080.0)] {
                let (a, b) = (s.view.to_art(q), truth.to_art(q));
                assert!((a.0 - b.0).hypot(a.1 - b.1) <= by * 1.5, "{truth:?}: {:?}", s.view);
            }
            assert!(s.alike > 0.9, "{s:?}");
        }
    }

    #[test]
    fn a_view_of_another_place_is_not_taken() {
        let k = keys(4000, 3000);
        // the art somewhere else, and a picture of nothing but its own interface
        let pic = Picture::of(&picture(View { by: 1.2, at: (2200.0, 1500.0) }, (1920, 1080)));
        let (alike, parts) = check(&pic, &k, View { by: 1.2, at: (900.0, 700.0) });
        assert!(parts >= 10 && alike < 0.3, "{alike} of {parts}");
        assert!(follow(&pic, &k, View { by: 1.2, at: (300.0, 200.0) }).is_none());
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
        let k = Keys::of(&art);
        assert!(k.pts.len() > 100, "{}", k.pts.len());
        let b = k.bytes((7, 9));
        let back = Keys::read(&b, (7, 9), &art).unwrap();
        assert_eq!((back.pts, back.desc), (k.pts.clone(), k.desc.clone()));
        assert!(Keys::read(&b, (7, 10), &art).is_none(), "another art.png");
        assert!(Keys::read(&b[..b.len() - 1], (7, 9), &art).is_none(), "cut short");
        let all = k.within(None).len();
        let some = k.within(Some((0.0, 0.0, 100.0, 100.0)));
        assert!(!some.is_empty() && some.len() < all && some.iter().all(|&i| f64::from(k.pts[i as usize].0) < 2.0 * CELL && f64::from(k.pts[i as usize].1) < 2.0 * CELL));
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
        let (sa, sb) = (follow(&a, &k, had).unwrap(), follow(&b, &k, had).unwrap());
        // half a pixel of the game at most between them (the gray is rounded once more on the way)
        for q in [(0.0, 0.0), (3840.0, 2160.0)] {
            let (va, vb, t) = (sa.view.to_art(q), sb.view.to_art(q), truth.to_art(q));
            assert!((va.0 - vb.0).hypot(va.1 - vb.1) <= 0.6 * 0.5, "{:?} and {:?}", sa.view, sb.view);
            // and from the truth a pixel at most of the picture a look uses (four of the game's at 4K)
            assert!((vb.0 - t.0).hypot(vb.1 - t.1) <= 0.6 * 4.0, "{truth:?}: {:?}", sb.view);
        }
        assert!((sa.alike - sb.alike).abs() < 0.01 && sb.alike > 0.9, "{sa:?} {sb:?}");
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
    use alogs_sanctum::capture::GameWindow;
    use alogs_sanctum::cv::{self, Interp, Mat};
    use std::path::PathBuf;
    use std::time::{Duration, Instant};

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

    pub fn bgr(path: &Path) -> Mat {
        let p = image::open(path).unwrap().to_rgb8();
        let (w, h) = (p.width() as usize, p.height() as usize);
        Mat { w, h, c: 3, data: p.pixels().flat_map(|q| [q.0[2], q.0[1], q.0[0]]).collect() }
    }

    /// The player's arrow on the full map: the middle of the most bright yellow within its size (other yellow icons are
    /// smaller or paler).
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
        let n = again.len() as f64;
        Some((again.iter().map(|p| p.0).sum::<f64>() / n, again.iter().map(|p| p.1).sum::<f64>() / n))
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
        let keys: Vec<Keys> = worlds.iter().map(|w| Keys::load_or_make(&data.join("maps").join(w.region.id), &w.art)).collect();
        println!("keys of {} worlds: {:?} ({} points)", keys.len(), t.elapsed(), keys.iter().map(|k| k.pts.len()).sum::<usize>());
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
                    truth = format!(" | arrow off by {off:.1} px (1080p)");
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
        let keys = Keys::load_or_make(&data.join("maps").join(region.id), &world.art);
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
}
