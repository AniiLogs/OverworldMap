//! The game's own "Other" button under its full map, as a switch for our pins there (settings.rs `full_map_other`): off
//! in the game, no pins of ours over its map; on again, they are back. It is read in the picture the full map is watched
//! by, and nothing is pressed.
//!
//! The row of filters stands at the right end of the picture's foot: "Other" is the last of them, and after it comes
//! the button with the funnel. That is so on every map (Idyll's has five filters and the word "Custom" beside the
//! funnel, Astra's has others and the funnel alone, 45 px further right), and the funnel is the same in every language.
//! So the funnel is looked for, and the filter's sign is one place left of it: a blue disc with a tick in it while the
//! filter is on, a shut eye on the bare bar while it is off (the owner's two pictures, 24 Dec 2026).
//!
//! While a controller is used the game writes its buttons along the picture's foot and a key's sign after the last filter: the
//! whole row stands 13 px higher then and 12 px further left (30 Dec 2026: looked for in the one row alone, the filter
//! did nothing for whoever plays with a controller).
//!
//! And that line of buttons says what the left stick moves: its sign stands there ("Move Cursor") while it takes the pointer over
//! the map, and is gone while the controller goes through the filters or another row of the game's (`steers`).

use alogs_sanctum::cv::Mat;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

/// The setting: whether the button is read at all.
static WANTED: AtomicBool = AtomicBool::new(false);
/// As it was last seen. It stays so while it can't be seen: the map closed, coming in, or under a panel of the game's.
static OFF: AtomicBool = AtomicBool::new(false);

/// What the left stick moves by the game's line of buttons: not told, the pointer over the map, something else.
static STICK: AtomicU8 = AtomicU8::new(0);
/// Its sign has been seen there. (Another controller's may look otherwise: then nothing is told by the sign being gone.)
static KNOWN: AtomicBool = AtomicBool::new(false);

/// Whether the left stick moves the map, as the game says itself; None while it says nothing (the mouse has no such line).
pub fn steers() -> Option<bool> {
    match STICK.load(Ordering::Relaxed) {
        0 => None,
        n => Some(n == 1),
    }
}

pub fn want(on: bool) {
    if WANTED.swap(on, Ordering::Relaxed) != on {
        OFF.store(false, Ordering::Relaxed);
    }
}

/// The game's button keeps our pins off its full map.
pub fn hides() -> bool {
    WANTED.load(Ordering::Relaxed) && OFF.load(Ordering::Relaxed)
}

/// Takes the button's state from a picture of the game with its full map open (red first), and what the stick moves.
pub fn look(m: &Mat) {
    let stick = stick(m);
    let known = stick == Some(true) || KNOWN.load(Ordering::Relaxed);
    KNOWN.store(known, Ordering::Relaxed);
    STICK.store(match stick { Some(on) if known => if on { 1 } else { 2 }, _ => 0 }, Ordering::Relaxed);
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
/// The middle of the row: with the mouse, and with a controller (40.5 and 53 in the game's pictures).
const ROWS: [f64; 2] = [40.0, 53.0];
/// Where along it the funnel's stem may be.
const FROM: f64 = 30.0;
const TO: f64 = 180.0;
/// From the funnel's stem left to the middle of the sign of "Other".
const SIGN: f64 = 54.5;
/// How like the shut eye the sign must be.
const SHUT: f64 = 0.7;

/// The middle of the line of buttons a controller has at the picture's foot; from where to where along it the stick's sign is looked
/// for (the words after it are longer in some languages); and how far from its middle its four dots are.
const LINE: f64 = 12.2;
const SIGNS: (f64, f64) = (90.0, 460.0);
const DOTS: f64 = 6.8;

/// Whether the left stick's sign (a letter in a ring with four white dots on it) stands in that line; None where there is no such line.
fn stick(m: &Mat) -> Option<bool> {
    if m.c < 3 || m.h < 360 {
        return None;
    }
    let k = (m.h as f64 / 540.0).min(m.w as f64 / 960.0);
    // from the right and the lower edge
    let at = |x: f64, y: f64| -> [f64; 3] {
        let (x, y) = (((m.w as f64 - 1.0 - x * k).round().max(0.0) as usize).min(m.w - 1), ((m.h as f64 - 1.0 - y * k).round().max(0.0) as usize).min(m.h - 1));
        let i = (y * m.w + x) * m.c;
        [0, 1, 2].map(|c| f64::from(m.data[i + c]))
    };
    // the line: one colour all along above and below its words, a grey that is a little blue
    let bare: Vec<[f64; 3]> = (0..10).flat_map(|i| [22.6, 2.4].map(|y| at(60.0 + 40.0 * f64::from(i), y))).collect();
    let is: [f64; 3] = std::array::from_fn(|c| bare.iter().map(|p| p[c]).sum::<f64>() / bare.len() as f64);
    let even = bare.iter().all(|p| (0..3).all(|c| (p[c] - is[c]).abs() <= 7.0));
    if !even || (is[0] - is[1]).abs() > 5.0 || !(1.2..1.5).contains(&(is[2] / is[0].max(1.0))) {
        return None;
    }
    let light = |x: f64, y: f64| { let p = at(x, y); p[0].min(p[1]).min(p[2]) > is[2] + 60.0 };
    let dark = |x: f64, y: f64| { let p = at(x, y); p[0].max(p[1]).max(p[2]) < is[2] + 40.0 };
    let steps = ((SIGNS.1 - SIGNS.0) * k) as i32;
    Some((0..=steps).flat_map(|s| (-1..=1).map(move |d| (SIGNS.0 + f64::from(s) / k, LINE + f64::from(d) / k))).any(|(x, y)| {
        [(-DOTS, 0.0), (DOTS, 0.0), (0.0, -DOTS), (0.0, DOTS)].iter().all(|p| light(x + p.0, y + p.1))
            && [(-DOTS, -DOTS), (DOTS, -DOTS), (-DOTS, DOTS), (DOTS, DOTS)].iter().all(|p| dark(x + p.0, y + p.1))
    }))
}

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
    // the funnel: white, wide at the top, a stem below; dark beside the stem, and above it all
    let funnel = |x: f64, y: f64| {
        let light = |dx: f64, dy: f64| { let p = at(x + dx * k, y + dy * k); p[0].min(p[1]).min(p[2]) };
        let dark = |dx: f64, dy: f64| { let p = at(x + dx * k, y + dy * k); p[0].max(p[1]).max(p[2]) };
        let white = [(-4.0, -4.5), (-2.0, -4.5), (0.0, -4.5), (2.0, -4.5), (4.0, -4.5), (-2.0, -2.5), (0.0, -2.5), (2.0, -2.5), (0.0, 0.0), (0.0, 1.5), (0.0, 3.0), (0.0, 4.5)];
        let bare = [(-5.0, 1.0), (-4.0, 2.5), (-4.0, 4.0), (-6.0, -1.5), (-4.0, -8.5), (0.0, -8.5), (4.0, -8.5)];
        white.iter().all(|p| light(p.0, p.1) > 165.0) && bare.iter().all(|p| dark(p.0, p.1) < 140.0)
    };
    let steps = ((TO - FROM) * k) as i32;
    let found: Vec<(f64, f64)> = ROWS.iter().flat_map(|row| (0..=steps).flat_map(move |s| (-3..=3).map(move |d| (row, s, d))))
        .map(|(row, s, d)| (m.w as f64 - 1.0 - FROM * k - f64::from(s), m.h as f64 - 1.0 - (row - f64::from(d) / 2.0) * k)).filter(|p| funnel(p.0, p.1)).collect();
    if found.is_empty() {
        return None;
    }
    let n = found.len() as f64;
    let stem = found.iter().map(|p| p.0).sum::<f64>() / n;
    // (one funnel, not two things that look like one)
    if found.iter().any(|p| (p.0 - stem).abs() > 3.0 * k || (p.1 - found[0].1).abs() > 4.0 * k) {
        return None;
    }
    let row = found.iter().map(|p| p.1).sum::<f64>() / n;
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

    /// A picture `w` by `h` with the row in it: the funnel's stem `right` px (of 540 high) from the right edge, its middle `up`
    /// px above the lower one.
    fn row(w: usize, h: usize, (right, up): (f64, f64), sign: Option<bool>) -> Mat {
        let k = (h as f64 / 540.0).min(w as f64 / 960.0);
        let (stem, y0) = (w as f64 - 1.0 - right * k, h as f64 - 1.0 - up * k);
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
            // (Idyll's and Astra's, with the mouse and with a controller)
            for place in [(93.0, 40.5), (47.0, 40.5), (105.0, 53.0), (59.0, 53.0)] {
                // (None: the row with nothing in it, as it is while it loads)
                for sign in [Some(true), Some(false), None] {
                    assert_eq!(other(&row(w, h, place, sign)), sign, "{w}x{h}, {place:?} px, {sign:?}");
                }
            }
        }
        // no row there: nothing is said
        assert_eq!(other(&Mat { w: 960, h: 540, c: 3, data: vec![200; 960 * 540 * 3] }), None);
        assert_eq!(other(&Mat { w: 960, h: 540, c: 3, data: vec![20; 960 * 540 * 3] }), None);
    }

    /// The line of buttons with the stick's sign `from` px from the right edge and words after it; a map where there is none.
    fn line(w: usize, h: usize, sign: Option<f64>, bar: bool) -> Mat {
        let k = (h as f64 / 540.0).min(w as f64 / 960.0);
        let data = (0..w * h).flat_map(|i| {
            let (x, y) = ((w as f64 - 1.0 - (i % w) as f64) / k, (h as f64 - 1.0 - (i / w) as f64) / k);
            if !bar || y > 25.5 {
                return [90 + (i % 60) as u8, 120, 80 + (i % 90) as u8];
            }
            let dots = sign.is_some_and(|s| [(-6.8, 0.0), (6.8, 0.0), (0.0, -6.8), (0.0, 6.8)].iter().any(|d| (x - s - d.0).hypot(y - 12.2 - d.1) <= 1.8));
            // (letters as high as the game's, all along the line, and the ring of another button)
            let words = (y - 12.2).abs() <= 3.2 && x > 30.0 && x < sign.map_or(200.0, |s| s - 10.0) && (x / 2.0) as i32 % 3 != 0;
            let ring = ((x - 60.0).hypot(y - 12.2) - 7.0).abs() < 0.7;
            if dots || words && !ring { [250, 250, 250] } else if ring { [150, 150, 160] } else { [63, 64, 84] }
        }).collect();
        Mat { w, h, c: 3, data }
    }

    #[test]
    fn the_game_says_what_the_stick_moves() {
        for (w, h) in [(960, 540), (1280, 720), (1290, 540), (853, 480), (960, 600)] {
            for from in [150.0, 205.7, 312.0, 400.0] {
                assert_eq!(stick(&line(w, h, Some(from), true)), Some(true), "{w}x{h}, the sign {from} px in");
            }
            assert_eq!(stick(&line(w, h, None, true)), Some(false), "{w}x{h}, no sign");
            assert_eq!(stick(&line(w, h, None, false)), None, "{w}x{h}, no such line");
        }
        assert_eq!(stick(&row(960, 540, (93.0, 40.5), Some(true))), None);
    }

    /// How like a shut eye the sign is with the funnel `right` from the edge and `up` above the lower one.
    fn likeness(m: &Mat, k: f64, (right, up): (f64, f64)) -> f64 {
        let at = |x: f64, y: f64| { let i = (y.round() as usize * m.w + x.round() as usize) * 3; [0, 1, 2].map(|c| f64::from(m.data[i + c])) };
        eye(&at, (m.w as f64 - 1.0 - (right + SIGN) * k, m.h as f64 - 1.0 - up * k), k)
    }

    /// By hand: what is read in pictures of the game (`OW_PICS` folders, `;` between).
    #[test]
    #[ignore]
    fn the_filter_in_pictures() {
        for d in std::env::var("OW_PICS").unwrap().split(';') {
            let mut files: Vec<_> = std::fs::read_dir(d).unwrap().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "png")).collect();
            files.sort();
            let (mut n, mut last, t) = ([0; 3], None, std::time::Instant::now());
            let mut sticks = ([0; 3], None);
            let mut took = std::time::Duration::ZERO;
            for f in &files {
                let p = image::open(f).unwrap().to_rgb8();
                let m = Mat { w: p.width() as usize, h: p.height() as usize, c: 3, data: p.into_raw() };
                let t = std::time::Instant::now();
                let o = other(&m);
                took += t.elapsed();
                n[o.map_or(2, usize::from)] += 1;
                let moves = stick(&m);
                sticks.0[moves.map_or(2, usize::from)] += 1;
                if sticks.1.replace(moves) != Some(moves) {
                    println!("  {} the stick moves the map: {moves:?}", f.file_name().unwrap().display());
                }
                if last != Some(o) {
                    let k = (m.h as f64 / 540.0).min(m.w as f64 / 960.0);
                    println!("  {} {o:?}, an eye by {:.2} (Idyll's), {:.2} (Astra's), {:.2} (Idyll's with a controller)", f.file_name().unwrap().display(), likeness(&m, k, (93.5, 40.0)), likeness(&m, k, (47.0, 40.0)), likeness(&m, k, (105.0, 53.0)));
                    last = Some(o);
                }
            }
            println!("{d}: {} pictures, on {}, off {}, not told {}; {:?} each ({:?})", files.len(), n[1], n[0], n[2], took / files.len().max(1) as u32, t.elapsed());
            println!("  the stick moves the map in {}, something else in {}, no line of buttons in {}", sticks.0[1], sticks.0[0], sticks.0[2]);
        }
    }
}
