//! Whether a picture is still of the same thing, told in a fraction of a millisecond: so that our map and pins go the
//! moment the game's map does (a loading screen, a menu, the map closed), not when a look for the place has failed or a
//! time has run out. (The small map stayed for up to 1.5 s, the full map's pins for a look or two, 23 Dec 2026.)

use alogs_sanctum::cv::Mat;

/// Cells across the minimap, each a spot of 3 by 3 pixels.
const CELLS: usize = 22;
/// A cell is another when one of its colours is off by more than this (of 255).
const OFF: u16 = 26;
/// This share of the cells another is another picture. (The camera's cone turning round changes a third of them.)
const OTHER: f64 = 0.6;

/// The minimap in a few cells: inside its rim only, what lies around it is the world's.
pub fn cells(mm: &Mat) -> Vec<[u8; 3]> {
    let (cx, cy, r) = (mm.w as f64 / 2.0, mm.h as f64 / 2.0, mm.w.min(mm.h) as f64 * 0.42);
    let at = |i: usize| ((i as f64 + 0.5) / CELLS as f64 * 2.0 - 1.0) * r;
    let mut out = vec![];
    for (dx, dy) in (0..CELLS).flat_map(|y| (0..CELLS).map(move |x| (at(x), at(y)))).filter(|d| d.0.hypot(d.1) <= r) {
        let (x, y) = ((cx + dx) as usize, (cy + dy) as usize);
        if x == 0 || y == 0 || x + 1 >= mm.w || y + 1 >= mm.h {
            continue;
        }
        let mut sum = [0u32; 3];
        for (px, py) in (y - 1..=y + 1).flat_map(|py| (x - 1..=x + 1).map(move |px| (px, py))) {
            let i = (py * mm.w + px) * mm.c;
            (0..3).for_each(|c| sum[c] += u32::from(mm.data[i + c]));
        }
        out.push(sum.map(|s| (s / 9) as u8));
    }
    out
}

/// Another picture than that one. (Of another size: another.)
pub fn other(a: &[[u8; 3]], b: &[[u8; 3]]) -> bool {
    share(a, b) > OTHER
}

pub fn share(a: &[[u8; 3]], b: &[[u8; 3]]) -> f64 {
    if a.len() != b.len() || a.is_empty() {
        return 1.0;
    }
    a.iter().zip(b).filter(|(a, b)| (0..3).any(|c| u16::from(a[c].abs_diff(b[c])) > OFF)).count() as f64 / a.len() as f64
}

/// The game's own sign on its full map: the "Map" title at the top left. It stands still however the map is dragged or
/// zoomed, and goes with it. What it looks like is learned from the pictures while the map is surely open: the pixels
/// that are white in every one (so any language's will do). The colours of the whole picture were tried first: a fling
/// left as little as 27% of them the same, and Astra's map closing as much as 52% (three recordings, 23 Dec 2026).
#[derive(Default)]
pub struct Title {
    white: Vec<bool>,
    /// Pictures learned from.
    of: u32,
}

/// Learned well enough from so many pictures, and when so many of its pixels are left.
const LEARNED: u32 = 8;
const ENOUGH: usize = 30;

impl Title {
    /// Where it is in a picture of this size (x, y, w, h).
    pub fn part((_, h): (i32, i32)) -> (i32, i32, i32, i32) {
        (h * 30 / 540, h * 14 / 540, h * 76 / 540, h * 32 / 540)
    }

    /// The part of the picture there, while our pins are over the map: whether the title is still in it; None when that
    /// can't be told (not learned yet).
    pub fn there(&mut self, m: &Mat) -> Option<bool> {
        let white: Vec<bool> = m.data.chunks_exact(m.c).map(|p| p[..3].iter().all(|v| *v > 190)).collect();
        if self.white.len() != white.len() {
            (self.white, self.of) = (white, 1);
            return None;
        }
        let had = self.white.iter().filter(|w| **w).count();
        let still = self.white.iter().zip(&white).filter(|(a, b)| **a && **b).count();
        let known = self.of >= LEARNED && had >= ENOUGH;
        if known && still * 2 < had {
            return Some(false);
        }
        // (a picture that isn't the map's would leave nothing of it: begun with anew)
        if still < ENOUGH {
            (self.white, self.of) = (white, 1);
            return None;
        }
        if !known || still * 10 >= had * 9 {
            self.white.iter_mut().zip(&white).for_each(|(a, b)| *a &= b);
            self.of = self.of.saturating_add(1);
        }
        known.then_some(true)
    }

    pub fn forget(&mut self) {
        *self = Title::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pic(f: impl Fn(usize, usize) -> [u8; 3]) -> Mat {
        Mat { w: 210, h: 210, c: 3, data: (0..210 * 210).flat_map(|i| f(i % 210, i / 210)).collect() }
    }

    #[test]
    fn a_loading_screen_is_another_picture_and_a_cone_turned_is_not() {
        let ground = |x: usize, y: usize| [(x / 3 % 90) as u8 + 60, (y / 2 % 80) as u8 + 90, 70];
        let map = cells(&pic(ground));
        assert!(!other(&map, &cells(&pic(|x, y| if x > 105 && y < 105 { [250; 3] } else { ground(x, y) }))));
        assert!(other(&map, &cells(&pic(|_, _| [8, 8, 12]))) && other(&map, &cells(&pic(|x, _| [230, 200, (x % 50) as u8 + 200]))));
    }

    /// Learned while the ground moves on behind it, and missed as soon as it is gone.
    #[test]
    fn the_maps_title_is_told_from_the_ground_that_moves_behind_it() {
        let title = |x: usize, y: usize| (20..26).contains(&(x % 40)) && (60..120).contains(&y);
        let ground = |x: usize, y: usize, k: usize| if (x + 13 * k) % 50 < 12 { [240; 3] } else { [80, (y % 90) as u8 + 100, 60] };
        let mut t = Title::default();
        for k in 0..40 {
            let said = t.there(&pic(|x, y| if title(x, y) { [250; 3] } else { ground(x, y, k) }));
            assert!(said != Some(false) && (said == Some(true) || k <= 8), "{k}");
        }
        assert_eq!(t.there(&pic(|x, y| ground(x, y, 41))), Some(false));
        assert_eq!(t.there(&pic(|_, _| [5; 3])), Some(false));
        assert_eq!(t.there(&pic(|x, y| if title(x, y) { [250; 3] } else { ground(x, y, 42) })), Some(true));
    }

    /// By hand: a recording of the game's whole picture (`OW_PICTURES`), the map open from `OW_FROM` to `OW_TO` (ms, the
    /// names' numbers): the title learned there, then where in the recording it comes and goes.
    #[test]
    #[ignore]
    fn the_title_in_a_recording() {
        let number = |k: &str| std::env::var(k).ok().and_then(|v| v.parse::<u64>().ok());
        let mut files: Vec<(u64, std::path::PathBuf)> = std::fs::read_dir(std::env::var("OW_PICTURES").unwrap()).unwrap().flatten().map(|e| e.path())
            .filter_map(|p| Some((p.file_stem()?.to_string_lossy().rsplit(['-', 's']).next()?.parse().ok()?, p))).collect();
        files.sort();
        let read = |p: &std::path::PathBuf| {
            let i = image::open(p).unwrap().to_rgb8();
            let (x, y, w, h) = Title::part((i.width() as i32, i.height() as i32));
            let i = image::imageops::crop_imm(&i, x as u32, y as u32, w as u32, h as u32).to_image();
            Mat { w: i.width() as usize, h: i.height() as usize, c: 3, data: i.into_raw() }
        };
        let mut t = Title::default();
        let (from, to) = (number("OW_FROM").unwrap_or(0), number("OW_TO").unwrap_or(u64::MAX));
        files.iter().filter(|f| (from..=to).contains(&f.0)).for_each(|f| { t.there(&read(&f.1)); });
        println!("learned from {}: {} white of {}", t.of, t.white.iter().filter(|w| **w).count(), t.white.len());
        let mut had = None;
        for (at, f) in &files {
            let now = t.there(&read(f));
            if now != had {
                println!("{at} {now:?}");
            }
            had = now;
        }
    }
}
