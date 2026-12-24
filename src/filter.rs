//! The game's own "Other" button under its full map, as a switch for our pins there (settings.rs `full_map_other`): off
//! in the game, no pins of ours over its map; on again, they are back. It is read in the picture the full map is watched
//! by, and nothing is pressed.
//!
//! The row of filters stands at the right end of the picture's foot: "Other" is the last of them, and after it comes
//! the button with the funnel. That is so on every map (Idyll's has five filters and the word "Custom" beside the
//! funnel, Astra's has others and the funnel alone, 45 px further right), and the funnel is the same in every language.
//! So the funnel is looked for, and the filter's sign is one place left of it: a blue disc with a tick in it while the
//! filter is on, a shut eye on the bare bar while it is off (the owner's two pictures, 24 Dec 2026).

use alogs_sanctum::cv::Mat;
use std::sync::atomic::{AtomicBool, Ordering};

/// The setting: whether the button is read at all.
static WANTED: AtomicBool = AtomicBool::new(false);
/// As it was last seen. It stays so while it can't be seen: the map closed, coming in, or under a panel of the game's.
static OFF: AtomicBool = AtomicBool::new(false);

pub fn want(on: bool) {
    if WANTED.swap(on, Ordering::Relaxed) != on {
        OFF.store(false, Ordering::Relaxed);
    }
}

/// The game's button keeps our pins off its full map.
pub fn hides() -> bool {
    WANTED.load(Ordering::Relaxed) && OFF.load(Ordering::Relaxed)
}

/// Takes the button's state from a picture of the game with its full map open (red first).
pub fn look(m: &Mat) {
    if !WANTED.load(Ordering::Relaxed) {
        return;
    }
    if let Some(on) = other(m)
        && OFF.swap(!on, Ordering::Relaxed) == on
    {
        crate::proof::line(&format!("full map: the game's \"Other\" filter is {}", if on { "on: our pins are shown" } else { "off: no pins of ours" }));
    }
}

// Everything below in pixels of a picture 540 high, from its right and lower edge.
/// The middle of the row, and where along it the funnel's stem may be.
const ROW: f64 = 40.0;
const FROM: f64 = 30.0;
const TO: f64 = 180.0;
/// From the funnel's stem left to the middle of the sign of "Other".
const SIGN: f64 = 54.5;
/// How like the shut eye the sign must be.
const SHUT: f64 = 0.7;

/// Whether the game's "Other" filter is on, in a picture of its full map; None where the row can't be read.
pub fn other(m: &Mat) -> Option<bool> {
    if m.c < 3 || m.h < 360 {
        return None;
    }
    // (the interface goes by the picture's height, on one narrower than 16:9 by its width)
    let k = (m.h as f64 / 540.0).min(m.w as f64 / 960.0);
    let at = |x: f64, y: f64| -> [f64; 3] {
        let (x, y) = ((x.round().max(0.0) as usize).min(m.w - 1), (y.round().max(0.0) as usize).min(m.h - 1));
        let i = (y * m.w + x) * m.c;
        [0, 1, 2].map(|c| f64::from(m.data[i + c]))
    };
    let row = m.h as f64 - 1.0 - ROW * k;
    // the funnel: white, wide at the top, a stem below; dark beside the stem, and above it all
    let funnel = |x: f64, y: f64| {
        let light = |dx: f64, dy: f64| { let p = at(x + dx * k, y + dy * k); p[0].min(p[1]).min(p[2]) };
        let dark = |dx: f64, dy: f64| { let p = at(x + dx * k, y + dy * k); p[0].max(p[1]).max(p[2]) };
        let white = [(-4.0, -4.5), (-2.0, -4.5), (0.0, -4.5), (2.0, -4.5), (4.0, -4.5), (-2.0, -2.5), (0.0, -2.5), (2.0, -2.5), (0.0, 0.0), (0.0, 1.5), (0.0, 3.0), (0.0, 4.5)];
        let bare = [(-5.0, 1.0), (-4.0, 2.5), (-4.0, 4.0), (-6.0, -1.5), (-4.0, -8.5), (0.0, -8.5), (4.0, -8.5)];
        white.iter().all(|p| light(p.0, p.1) > 165.0) && bare.iter().all(|p| dark(p.0, p.1) < 140.0)
    };
    let steps = ((TO - FROM) * k) as i32;
    let found: Vec<(f64, f64)> = (0..=steps).flat_map(|s| (-3..=3).map(move |d| (s, d)))
        .map(|(s, d)| (m.w as f64 - 1.0 - FROM * k - f64::from(s), row + f64::from(d) * k / 2.0)).filter(|p| funnel(p.0, p.1)).collect();
    if found.is_empty() {
        return None;
    }
    let n = found.len() as f64;
    let stem = found.iter().map(|p| p.0).sum::<f64>() / n;
    // (one funnel, not two things that look like one)
    if found.iter().any(|p| (p.0 - stem).abs() > 3.0 * k) {
        return None;
    }
    // how much of the disc is its blue, but for the tick in its middle
    let (mut blue, mut all) = (0, 0);
    for dy in -6..=6 {
        for dx in -6..=6 {
            let r = f64::from(dx * dx + dy * dy).sqrt();
            if (4.5..=6.2).contains(&r) {
                let p = at(stem + (f64::from(dx) - SIGN) * k, row + f64::from(dy) * k);
                all += 1;
                blue += usize::from(p[2] > 170.0 && p[2] - p[0] > 60.0);
            }
        }
    }
    // Off is told by the eye itself: no blue there is no sign of it. The row stands empty for half a second while its
    // buttons load, and Astra's comes in with its "Other" still missing (sw1 and as1, recordings of 23 Dec 2026).
    let part = blue as f64 / f64::from(all.max(1));
    if part >= 0.6 { Some(true) } else if part <= 0.1 && eye(&at, (stem - SIGN * k, row), k) >= SHUT { Some(false) } else { None }
}

/// How like the shut eye the picture is around `c`, at the best of a few places a pixel about it: 1 the very same, 0
/// nothing alike, however bright either is.
fn eye(at: &impl Fn(f64, f64) -> [f64; 3], c: (f64, f64), k: f64) -> f64 {
    // the lid, and three lashes under it
    const LINES: [((f64, f64), (f64, f64)); 7] = [((-4.6, -1.7), (-3.0, 0.0)), ((-3.0, 0.0), (0.0, 0.6)), ((0.0, 0.6), (3.0, 0.0)), ((3.0, 0.0), (4.6, -1.7)),
        ((-2.9, 0.0), (-3.1, 1.8)), ((0.0, 0.5), (0.0, 2.4)), ((2.9, 0.0), (3.1, 1.8))];
    let drawn = |p: (f64, f64)| LINES.iter().map(|(a, b)| {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let t = (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
        (p.0 - a.0 - t * dx).hypot(p.1 - a.1 - t * dy)
    }).fold(f64::MAX, f64::min);
    let places: Vec<((f64, f64), f64)> = (-4..=4).flat_map(|y| (-6..=6).map(move |x| (f64::from(x), f64::from(y))))
        .map(|p| (p, (1.6 - drawn(p)).clamp(0.0, 1.0))).collect();
    let n = places.len() as f64;
    let mean = places.iter().map(|p| p.1).sum::<f64>() / n;
    (-4..=4).flat_map(|y| (-4..=4).map(move |x| (f64::from(x) / 2.0, f64::from(y) / 2.0))).map(|(sx, sy)| {
        let seen: Vec<f64> = places.iter().map(|(p, _)| at(c.0 + (p.0 + sx) * k, c.1 + (p.1 + sy) * k).iter().sum::<f64>() / 3.0).collect();
        let m = seen.iter().sum::<f64>() / n;
        let (mut both, mut a, mut b) = (0.0, 0.0, 0.0);
        for (s, (_, d)) in seen.iter().zip(&places) {
            (both, a, b) = (both + (s - m) * (d - mean), a + (s - m).powi(2), b + (d - mean).powi(2));
        }
        // (a bare bar has nothing to tell by)
        if a / n < 100.0 { 0.0 } else { both / (a * b).sqrt() }
    }).fold(0.0, f64::max)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A picture `w` by `h` with the row in it, `right` px (of 540 high) of buttons after the funnel's stem.
    fn row(w: usize, h: usize, right: f64, sign: Option<bool>) -> Mat {
        let k = (h as f64 / 540.0).min(w as f64 / 960.0);
        let (stem, y0) = (w as f64 - 1.0 - right * k, h as f64 - 1.0 - ROW * k);
        let data = (0..w * h).flat_map(|i| {
            let (dx, dy) = (((i % w) as f64 - stem) / k, ((i / w) as f64 - y0) / k);
            let cone = (-5.5..=-0.5).contains(&dy) && dx.abs() <= 5.5 - (dy + 5.5) * 0.8;
            let stick = (-1.0..=6.0).contains(&dy) && dx.abs() <= 1.5;
            let r = (dx + SIGN).hypot(dy);
            let (ex, ey) = ((dx + SIGN).abs(), dy);
            // (a lid that hangs, three lashes)
            let shut = ex <= 5.0 && (ey - (0.6 - ex * ex * 0.1)).abs() <= 0.9 || (ex <= 0.8 || (ex - 3.0).abs() <= 0.8) && (0.0..=2.4).contains(&ey);
            if cone || stick { [240, 240, 245] } else if r <= 7.0 && sign == Some(true) { [88, 148, 235] } else if shut && sign == Some(false) { [125, 130, 130] } else if dy.abs() < 11.0 { [40, 60, 55] } else { [70, 140, 90] }
        }).collect();
        Mat { w, h, c: 3, data }
    }

    #[test]
    fn the_games_other_filter_is_read_on_every_map_and_screen() {
        for (w, h) in [(960, 540), (1280, 720), (1290, 540), (960, 600)] {
            for right in [93.0, 47.0] {
                // (None: the row with nothing in it, as it is while it loads)
                for sign in [Some(true), Some(false), None] {
                    assert_eq!(other(&row(w, h, right, sign)), sign, "{w}x{h}, {right} px, {sign:?}");
                }
            }
        }
        // no row there: nothing is said
        assert_eq!(other(&Mat { w: 960, h: 540, c: 3, data: vec![200; 960 * 540 * 3] }), None);
        assert_eq!(other(&Mat { w: 960, h: 540, c: 3, data: vec![20; 960 * 540 * 3] }), None);
    }

    /// How like a shut eye the sign is with the funnel `right` from the edge.
    fn likeness(m: &Mat, k: f64, right: f64) -> f64 {
        let at = |x: f64, y: f64| { let i = (y.round() as usize * m.w + x.round() as usize) * 3; [0, 1, 2].map(|c| f64::from(m.data[i + c])) };
        eye(&at, (m.w as f64 - 1.0 - (right + SIGN) * k, m.h as f64 - 1.0 - ROW * k), k)
    }

    /// By hand: what is read in pictures of the game (`OW_PICS` folders, `;` between).
    #[test]
    #[ignore]
    fn the_filter_in_pictures() {
        for d in std::env::var("OW_PICS").unwrap().split(';') {
            let mut files: Vec<_> = std::fs::read_dir(d).unwrap().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "png")).collect();
            files.sort();
            let (mut n, mut last, t) = ([0; 3], None, std::time::Instant::now());
            let mut took = std::time::Duration::ZERO;
            for f in &files {
                let p = image::open(f).unwrap().to_rgb8();
                let m = Mat { w: p.width() as usize, h: p.height() as usize, c: 3, data: p.into_raw() };
                let t = std::time::Instant::now();
                let o = other(&m);
                took += t.elapsed();
                n[o.map_or(2, usize::from)] += 1;
                if last != Some(o) {
                    let k = (m.h as f64 / 540.0).min(m.w as f64 / 960.0);
                    println!("  {} {o:?}, an eye by {:.2} (Idyll's), {:.2} (Astra's)", f.file_name().unwrap().display(), likeness(&m, k, 93.5), likeness(&m, k, 47.0));
                    last = Some(o);
                }
            }
            println!("{d}: {} pictures, on {}, off {}, not told {}; {:?} each ({:?})", files.len(), n[1], n[0], n[2], took / files.len().max(1) as u32, t.elapsed());
        }
    }
}
