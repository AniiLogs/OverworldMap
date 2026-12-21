//! The game's own checkmarks: on its minimap a one-time find the player has (a chest opened, an Amber taken) carries a
//! green badge with a tick at its icon's lower right. Seen on a pin of ours a few pictures running, that pin is marked
//! collected, on the checklist too. Measured on the live minimap in Blazing Rock Cavern (20 Dec 2026, 4K): the badge's
//! middle 9 x 1080p-pixels right of and below the icon's, 5 across; collected ones 62-67% strong green there, others 0%,
//! a neighbour's badge reaching over at most 28%.

use crate::world::World;
use alogs_sanctum::cv::Mat;
use alogs_sanctum::vision::P2;
use std::collections::{HashMap, HashSet};

/// The badge's middle from the icon's, and its radius, in 1080p pixels.
const OFFSET: f64 = 9.0;
const RADIUS: f64 = 5.0;
/// This much of the badge's disc strong green is a badge.
const GREEN: f64 = 0.5;
/// Seen in this many pictures running before it counts.
const RUNNING: u8 = 3;

/// How much of the disc where a badge would be is the tick's green, and how much the other-level badge's teal (a
/// stack of layers on a teal disc, on what lies on another level of a cave or building: RGB about 100, 160-220, 160-220,
/// measured 20 Dec 2026), with the icon at (x, y) on the minimap.
pub fn badge(mm: &Mat, ui: f64, (x, y): P2) -> (f64, f64) {
    let (bx, by, r) = (x + OFFSET * ui, y + OFFSET * ui, RADIUS * ui);
    let (mut all, mut green, mut teal) = (0u32, 0u32, 0u32);
    for yy in (by - r).floor() as i32..=(by + r).ceil() as i32 {
        for xx in (bx - r).floor() as i32..=(bx + r).ceil() as i32 {
            if xx < 0 || yy < 0 || xx >= mm.w as i32 || yy >= mm.h as i32 || (f64::from(xx) - bx).hypot(f64::from(yy) - by) > r {
                continue;
            }
            let i = (yy as usize * mm.w + xx as usize) * mm.c;
            let (b, g, rr) = (i32::from(mm.data[i]), i32::from(mm.data[i + 1]), i32::from(mm.data[i + 2]));
            all += 1;
            green += u32::from(g > 140 && g - rr > 25 && g - b > 60);
            teal += u32::from(g > 140 && b > 150 && rr < 140 && g - rr > 40 && b - rr > 40);
        }
    }
    (f64::from(green) / f64::from(all.max(1)), f64::from(teal) / f64::from(all.max(1)))
}

/// This much of the disc teal is the other-level badge.
const TEAL: f64 = 0.35;

#[derive(Default)]
pub struct Ticks {
    /// Pictures running each pin had its badge.
    running: HashMap<String, u8>,
    /// Told already (the map's id and the pin's key): once a run.
    told: HashSet<(&'static str, String)>,
    /// Pictures running each pin had the other-level badge, and those that had it: on another level, the game says.
    higher: HashMap<String, u8>,
    pub other: HashSet<(&'static str, String)>,
}

impl Ticks {
    /// The minimap at the player's place `at` on `world`'s art, drawn at `zoom`: the pins newly seen ticked.
    pub fn look(&mut self, mm: &Mat, ui: f64, zoom: f64, world: &World, at: P2) -> Vec<String> {
        let k = zoom * ui;
        let (cx, cy) = (mm.w as f64 / 2.0, mm.h as f64 / 2.0);
        // the badge must lie inside the round minimap, clear of its rim
        let inside = cx - (OFFSET + RADIUS + 4.0) * ui;
        let mut out = vec![];
        let mut seen = HashSet::new();
        // every pin in view and its badge spot: where two lie close, the badge is the one's whose spot it fills more
        // (a chest's tick reached a Glintstone's spot beside it, which the minimap doesn't even draw)
        let near: Vec<(&crate::world::Pin, P2, (f64, f64))> = world.pins.iter().filter(|p| p.check.is_some()).filter_map(|p| {
            let (x, y) = (cx + (f64::from(p.x) - at.0) * k, cy + (f64::from(p.y) - at.1) * k);
            ((x + OFFSET * ui - cx).hypot(y + OFFSET * ui - cy) <= inside).then(|| (p, (x, y), badge(mm, ui, (x, y))))
        }).collect();
        let beaten = |a: P2, of: f64, which: fn(&(f64, f64)) -> f64| near.iter().any(|(_, b, f)| *b != a && (a.0 - b.0).hypot(a.1 - b.1) < 2.0 * RADIUS * ui && which(f) > of);
        for &(p, xy, (green, teal)) in &near {
            if self.told.contains(&(world.region.id, p.key.clone())) {
                continue;
            }
            let teal = if beaten(xy, teal, |f| f.1) { 0.0 } else { teal };
            let green = if beaten(xy, green, |f| f.0) { 0.0 } else { green };
            if teal >= TEAL {
                seen.insert(format!("other {}", p.key));
                let n = self.higher.entry(p.key.clone()).or_default();
                *n = n.saturating_add(1);
                if *n == RUNNING {
                    self.other.insert((world.region.id, p.key.clone()));
                }
            }
            if green < GREEN {
                continue;
            }
            seen.insert(p.key.clone());
            let n = self.running.entry(p.key.clone()).or_default();
            *n += 1;
            if *n == RUNNING {
                self.told.insert((world.region.id, p.key.clone()));
                out.push(p.key.clone());
            }
        }
        self.running.retain(|k, _| seen.contains(k));
        self.higher.retain(|k, _| seen.contains(&format!("other {k}")));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A minimap with one badge drawn: found where it is, not beside it.
    #[test]
    fn a_badge_is_where_it_is() {
        let mut mm = Mat::filled(200, 200, 3, 60);
        let (ui, icon) = (2.0, (100.0, 100.0));
        let (bx, by) = (icon.0 + OFFSET * ui, icon.1 + OFFSET * ui);
        for y in 0..200 {
            for x in 0..200 {
                if (x as f64 - bx).hypot(y as f64 - by) <= 6.0 * ui {
                    let i = (y * 200 + x) * 3;
                    mm.data[i..i + 3].copy_from_slice(&[70, 205, 140]); // BGR: the badge's green
                }
            }
        }
        assert!(badge(&mm, ui, icon).0 > 0.9 && badge(&mm, ui, icon).1 == 0.0);
        assert!(badge(&mm, ui, (icon.0 + 14.0 * ui, icon.1)).0 < 0.3, "a neighbour 14 px off");
        assert!(badge(&mm, ui, (40.0, 40.0)) == (0.0, 0.0));
    }
}

#[cfg(test)]
mod by_hand {
    /// By hand: the colours of the badge spot of an icon at `OW_XY` ("x,y", 4K minimap pixels) in a saved minimap
    /// (`OW_PNG`): how many pixels are which colour, roughly.
    #[test]
    #[ignore]
    fn badge_colours() {
        let pic = image::open(std::env::var("OW_PNG").unwrap()).unwrap().to_rgb8();
        let xy: Vec<f64> = std::env::var("OW_XY").unwrap().split(',').map(|v| v.parse().unwrap()).collect();
        let (bx, by, r) = (xy[0] + 18.0, xy[1] + 18.0, 10.0);
        let mut seen = std::collections::BTreeMap::new();
        for y in (by - r) as u32..=(by + r) as u32 {
            for x in (bx - r) as u32..=(bx + r) as u32 {
                if (f64::from(x) - bx).hypot(f64::from(y) - by) > r { continue }
                let p = pic.get_pixel(x, y).0;
                *seen.entry([p[0] / 32 * 32, p[1] / 32 * 32, p[2] / 32 * 32]).or_insert(0) += 1;
            }
        }
        let mut v: Vec<_> = seen.into_iter().collect();
        v.sort_by(|a, b| b.1.cmp(&a.1));
        for (c, n) in v.iter().take(8) {
            println!("RGB ~{c:?}: {n}");
        }
    }
}

#[cfg(test)]
mod frames_by_hand {
    /// By hand: in recorded pictures (`OW_DIR`), how much each part of the screen changed from the picture before.
    #[test]
    #[ignore]
    fn what_changed() {
        let dir = std::path::PathBuf::from(std::env::var("OW_DIR").unwrap());
        let mut names: Vec<_> = std::fs::read_dir(&dir).unwrap().filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "png")).collect();
        names.sort();
        // (name, x0, y0, x1, y1) in the 1280 x 720 pictures
        let parts = [("right", 880, 380, 1280, 600), ("left", 260, 300, 640, 560), ("middle", 400, 420, 880, 640), ("top", 400, 60, 880, 260)];
        let mut before: Option<image::RgbImage> = None;
        for p in names {
            let pic = image::open(&p).unwrap().to_rgb8();
            if let Some(b) = &before {
                let line: Vec<String> = parts.iter().map(|(n, x0, y0, x1, y1)| {
                    let mut sum = 0u64;
                    for y in *y0..*y1 { for x in *x0..*x1 { let (a, c) = (pic.get_pixel(x, y).0, b.get_pixel(x, y).0); sum += (0..3).map(|i| u64::from(a[i].abs_diff(c[i]))).sum::<u64>(); } }
                    format!("{n} {:>5.1}", sum as f64 / f64::from((x1 - x0) * (y1 - y0)) / 3.0)
                }).collect();
                println!("{} {}", p.file_name().unwrap().to_string_lossy(), line.join("  "));
            }
            before = Some(pic);
        }
    }
}
