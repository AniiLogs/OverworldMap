//! A way over the ground to the target, around cliffs and water: worked out here from the ground the game installed on
//! this PC (`AssetsExtra\Voxel\<level>\region_*.pmap.zstd`: every half metre, what is there and how high). Those files
//! are only read. The game's own tracking asks its server for a way, which is not for a plug-in to do.

use crate::world::Region;
use alogs_sanctum::vision::P2;
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};

/// A region file's columns a side, half a metre each.
const COLUMNS: usize = 128;
/// Columns a side of one of our cells (2 m).
const PER: usize = 4;
const CELLS: i32 = (COLUMNS / PER) as i32;
pub const CELL: f64 = 2.0;
/// Further than this (metres, straight) no way is looked for: the line stays straight.
const FAR: f64 = 1600.0;
/// Cells looked at before giving up.
const MOST: usize = 600_000;

// what a column is made of (the game's VoxelMaterialDef)
const AIR_WALL: u32 = 1 << 1;
const OCEAN: u32 = 1 << 3;
const WATER: u32 = 1 << 8;
const OCEANS: u32 = OCEAN | 1 << 20 | 1 << 21;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ground {
    /// Metres.
    pub height: f32,
    pub water: bool,
    pub wall: bool,
    /// Every height one can stand at here (solid ground with room above it: a cave floor under the ground, the
    /// ground, a ledge), highest first, metres; NaN past the last.
    pub levels: [f32; LEVELS],
}

/// Levels kept a cell.
pub const LEVELS: usize = 6;
/// Room above ground one stands on (metres).
const ROOM: f32 = 1.5;

impl Ground {
    pub fn levels(&self) -> impl Iterator<Item = f32> + '_ {
        self.levels.iter().copied().take_while(|h| !h.is_nan())
    }
}

type Part = Box<[Ground]>;

/// A level's ground, read a region at a time as it is needed.
pub struct Level {
    dir: PathBuf,
    parts: HashMap<(i32, i32), Option<Part>>,
}

/// The folder of the level's ground in the game's install.
pub fn folder(level: &str) -> Option<PathBuf> {
    let data = alogs_gamedata::gamedata::find_game_data(Some(&crate::follow::player_log()))?;
    let game = data.ancestors().find(|p| p.file_name().is_some_and(|n| n.eq_ignore_ascii_case("Aniimo_Data")))?.parent()?.to_path_buf();
    Some(game.join("AssetsExtra").join("Voxel").join(level)).filter(|d| d.is_dir())
}

fn read_part(file: &Path) -> Option<Part> {
    let packed = std::fs::read(file).ok()?;
    let size = u32::from_le_bytes(packed.get(..4)?.try_into().ok()?) as usize;
    if size > 64 << 20 {
        return None;
    }
    let mut raw = Vec::with_capacity(size);
    ruzstd::decoding::StreamingDecoder::new(&packed[4..]).ok()?.take(size as u64 + 1).read_to_end(&mut raw).ok()?;
    if raw.len() != size {
        return None;
    }
    parse_part(&raw)
}

/// A region: for each column the spans of solid or water in it, bottom up, as the game's files have them.
fn parse_part(raw: &[u8]) -> Option<Part> {
    let u32_at = |i: usize| raw.get(i..i + 4).map(|b| u32::from_le_bytes(b.try_into().unwrap()));
    let u16_at = |i: usize| raw.get(i..i + 2).map(|b| u16::from_le_bytes(b.try_into().unwrap()));
    let (version, spans) = (u32_at(4)?, u32_at(12)? as usize);
    // 2 (Season 2's regions) is laid out as 1
    if !(1..=2).contains(&version) {
        return None;
    }
    let n = COLUMNS * COLUMNS;
    let more_at = 16 + n * 2;
    let more = u32_at(more_at)? as usize;
    let base = more_at + 4 + more.checked_mul(4)?;
    if raw.len() != base.checked_add(spans.checked_mul(8)?)? {
        return None;
    }
    // where each column's spans start; the starts past 16 bits are in a list of their own, counted from the end
    let starts: Vec<usize> = (0..n).map(|i| {
        let p = u16_at(16 + i * 2)? as usize;
        if p >= 0x10000 - more.min(0x10000) { u32_at(more_at + 4 + (0xFFFF - p) * 4).map(|v| v as usize) } else { Some(p) }
    }).collect::<Option<_>>()?;
    let mut sorted = starts.clone();
    sorted.sort_unstable();
    sorted.dedup();
    sorted.push(spans);
    let column = |i: usize| -> Ground {
        let start = starts[i];
        let end = sorted[sorted.partition_point(|s| *s <= start).min(sorted.len() - 1)].min(spans);
        let (mut ground, mut water, mut wall) = (None::<f32>, None::<f32>, false);
        let mut levels = [f32::NAN; LEVELS];
        // solid spans, bottom up: each top with ROOM above it (to the next solid one) is a level
        let solid: Vec<(f32, f32)> = (start..end).filter(|k| u32_at(base + k * 8 + 4).unwrap_or(0) & (WATER | OCEANS | AIR_WALL) == 0)
            .map(|k| (f32::from(u16_at(base + k * 8).unwrap_or(0)) * 0.05 - 500.0, f32::from(u16_at(base + k * 8 + 2).unwrap_or(0)) * 0.05 - 500.0)).collect();
        let stand: Vec<f32> = solid.iter().enumerate().filter(|(j, s)| solid.get(j + 1).is_none_or(|n| n.0 - s.1 >= ROOM)).map(|(_, s)| s.1).rev().collect();
        for (l, h) in levels.iter_mut().zip(stand) {
            *l = h;
        }
        for k in start..end {
            let (top, kind) = (u16_at(base + k * 8 + 2).unwrap_or(0), u32_at(base + k * 8 + 4).unwrap_or(0));
            let top = f32::from(top) * 0.05 - 500.0;
            if kind & (WATER | OCEANS) != 0 {
                water = Some(water.map_or(top, |w| w.max(top)));
            } else if kind & AIR_WALL != 0 {
                wall = true;
            } else {
                ground = Some(ground.map_or(top, |g| g.max(top)));
            }
        }
        match (ground, water) {
            (Some(g), Some(w)) if w > g + 0.9 => Ground { height: w, water: true, wall, levels },
            (Some(g), _) => Ground { height: g, water: false, wall, levels },
            (None, Some(w)) => Ground { height: w, water: true, wall, levels },
            (None, None) => Ground { height: 0.0, water: true, wall, levels },
        }
    };
    let columns: Vec<Ground> = (0..n).map(column).collect();
    let mut out = Vec::with_capacity((CELLS * CELLS) as usize);
    for z in 0..CELLS as usize {
        for x in 0..CELLS as usize {
            let of = |f: &dyn Fn(&Ground) -> bool| (0..PER * PER).filter(|i| f(&columns[(z * PER + i / PER) * COLUMNS + x * PER + i % PER])).count();
            let water = of(&|g| g.water) * 2 > PER * PER;
            let mut heights: Vec<f32> = (0..PER * PER).map(|i| &columns[(z * PER + i / PER) * COLUMNS + x * PER + i % PER]).filter(|g| g.water == water).map(|g| g.height).collect();
            heights.sort_by(f32::total_cmp);
            out.push(Ground { height: heights.get(heights.len() / 2).copied().unwrap_or(0.0), water, wall: of(&|g| g.wall) * 2 > PER * PER, levels: columns[(z * PER + PER / 2) * COLUMNS + x * PER + PER / 2].levels });
        }
    }
    Some(out.into())
}

/// A cell, in steps of CELL metres east and north of the level's middle.
pub type Cell = (i32, i32);

impl Level {
    pub fn new(dir: PathBuf) -> Level {
        Level { dir, parts: HashMap::new() }
    }

    pub fn at(&mut self, (x, z): Cell) -> Option<Ground> {
        let part = (x.div_euclid(CELLS), z.div_euclid(CELLS));
        let dir = &self.dir;
        let of = self.parts.entry(part).or_insert_with(|| {
            let key = (u32::from(part.0 as u16) << 16) | u32::from(part.1 as u16);
            read_part(&dir.join(format!("region_{key}.pmap.zstd")))
        });
        of.as_ref().map(|p| p[(z.rem_euclid(CELLS) * CELLS + x.rem_euclid(CELLS)) as usize])
    }

    /// What a step between neighbouring cells costs, in metres of easy walking: going uphill, climbing and swimming cost
    /// more, going down (dropping, gliding) little. None: no way there.
    fn step(&mut self, from: Cell, to: Cell) -> Option<f32> {
        let (a, b) = (self.at(from)?, self.at(to)?);
        if b.wall {
            return None;
        }
        let far = CELL as f32 * if from.0 != to.0 && from.1 != to.1 { std::f32::consts::SQRT_2 } else { 1.0 };
        if a.water && b.water {
            return Some(far * 2.5);
        }
        let rise = b.height - a.height;
        Some(match rise / far {
            s if s <= -1.2 => far * 1.2 + 4.0,
            s if s <= 0.0 => far * (1.0 - s * 0.15),
            s if s <= 0.7 => far * (1.0 + s),
            s if s <= 1.2 => far * 3.0,
            _ => far + rise * 8.0,
        } + if b.water { 4.0 } else { 0.0 })
    }

    /// The cheapest way from one cell to another: the cells it turns at, both ends with them.
    pub fn way(&mut self, from: Cell, to: Cell) -> Option<Vec<Cell>> {
        if from == to {
            return Some(vec![from]);
        }
        let left = |c: Cell| { let (x, z) = ((c.0 - to.0).abs() as f32, (c.1 - to.1).abs() as f32); CELL as f32 * (x.max(z) + (std::f32::consts::SQRT_2 - 1.0) * x.min(z)) };
        let mut seen: HashMap<Cell, (f32, Cell)> = HashMap::from([(from, (0.0, from))]);
        let mut next = BinaryHeap::from([Reverse(((left(from) * 16.0) as u32, from))]);
        let mut done = std::collections::HashSet::new();
        while let Some(Reverse((_, c))) = next.pop() {
            if c == to {
                break;
            }
            if !done.insert(c) {
                continue;
            }
            if done.len() > MOST {
                return None;
            }
            let so_far = seen[&c].0;
            for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (1, -1), (-1, 1), (-1, -1)] {
                let n = (c.0 + dx, c.1 + dz);
                if done.contains(&n) {
                    continue;
                }
                let Some(cost) = self.step(c, n) else { continue };
                let all = so_far + cost;
                if seen.get(&n).is_none_or(|s| all < s.0) {
                    seen.insert(n, (all, c));
                    next.push(Reverse((((all + left(n)) * 16.0) as u32, n)));
                }
            }
        }
        seen.get(&to)?;
        let mut way = vec![to];
        while *way.last().unwrap() != from {
            way.push(seen[way.last().unwrap()].1);
        }
        way.reverse();
        let cost: Vec<f32> = way.iter().map(|c| seen[c].0).collect();
        Some(self.straighten(&way, &cost))
    }

    /// Straight where going straight costs no more than the way does.
    fn straighten(&mut self, way: &[Cell], cost: &[f32]) -> Vec<Cell> {
        let mut out = vec![way[0]];
        let mut i = 0;
        while i + 1 < way.len() {
            // the furthest that can be reached straight, found by halving the jump
            let mut jump = (way.len() - 1 - i).min(60);
            while jump > 1 && !self.line(way[i], way[i + jump]).is_some_and(|c| c <= (cost[i + jump] - cost[i]) * 1.04 + 1.0) {
                jump = if jump > 4 { jump * 3 / 4 } else { jump - 1 };
            }
            i += jump;
            out.push(way[i]);
        }
        out
    }

    fn line(&mut self, a: Cell, b: Cell) -> Option<f32> {
        let n = (b.0 - a.0).abs().max((b.1 - a.1).abs());
        let mut at = a;
        let mut cost = 0.0;
        for k in 1..=n {
            let p = |a: i32, b: i32| (f64::from(a) + f64::from(b - a) * f64::from(k) / f64::from(n)).round() as i32;
            let c = (p(a.0, b.0), p(a.1, b.1));
            cost += self.step(at, c)?;
            at = c;
        }
        // the cells' zigzag is longer than the line it stands for
        let (dx, dz) = (f64::from(b.0 - a.0), f64::from(b.1 - a.1));
        let (long, short) = (dx.abs().max(dz.abs()), dx.abs().min(dz.abs()));
        Some(cost * (dx.hypot(dz) / (long + (std::f64::consts::SQRT_2 - 1.0) * short)) as f32)
    }
}

pub fn cell_of(region: &Region, p: P2) -> Cell {
    let (x, z) = region.to_game(p);
    ((x / CELL).floor() as i32, (z / CELL).floor() as i32)
}

pub fn place_of(region: &Region, c: Cell) -> P2 {
    region.to_art(((f64::from(c.0) + 0.5) * CELL, (f64::from(c.1) + 0.5) * CELL))
}

/// The world, from where, to where, and how high the target lies.
type Ask = (&'static Region, P2, P2, Option<f32>);
/// ... the way, and whether the target lies below the ground there.
type Found = (&'static Region, P2, Option<Arc<Vec<P2>>>, bool);
/// So much (metres) under the ground's top is below it: a cave, or under a building.
const BELOW: f32 = 6.0;

/// Looks for ways on a thread of its own, below the game.
pub struct Walker {
    ask: Sender<Ask>,
    found: Receiver<Found>,
    /// What it is looking for, or found last.
    asked: Option<(i64, P2)>,
    busy: bool,
    at: Option<std::time::Instant>,
    way: Option<Arc<Vec<P2>>>,
    pub below: bool,
}

impl Walker {
    pub fn new() -> Walker {
        let (ask, asks) = channel::<Ask>();
        let (tell, found) = channel();
        std::thread::spawn(move || {
            crate::follow::below_normal();
            let mut level: Option<(&'static str, Option<Level>)> = None;
            let mut turns = crate::cost::Turns::default();
            turns.turn("way over the ground");
            while let Ok((region, from, to, height)) = asks.recv() {
                turns.turn("way over the ground");
                if level.as_ref().is_none_or(|l| l.0 != region.ground) {
                    level = Some((region.ground, folder(region.ground).map(Level::new)));
                }
                let metres = (from.0 - to.0).hypot(from.1 - to.1) / region.metre;
                let way = level.as_mut().and_then(|l| l.1.as_mut()).filter(|_| metres <= FAR).and_then(|l| l.way(cell_of(region, from), cell_of(region, to))).map(|w| {
                    let mut way: Vec<P2> = w.into_iter().map(|c| place_of(region, c)).collect();
                    (way[0], *way.last_mut().unwrap()) = (from, to);
                    Arc::new(way)
                });
                let top = level.as_mut().and_then(|l| l.1.as_mut()).and_then(|l| l.at(cell_of(region, to)));
                let below = matches!((top, height), (Some(g), Some(h)) if !g.water && g.height - h > BELOW);
                if tell.send((region, to, way, below)).is_err() {
                    break;
                }
            }
        });
        Walker { ask, found, asked: None, busy: false, at: None, way: None, below: false }
    }

    /// The rest of the way from where the player is, the target last (None: none known, the line is straight). Looked
    /// for again for another target, and when the player leaves it.
    pub fn step(&mut self, region: &'static Region, at: Option<P2>, target: Option<P2>, height: Option<f32>) -> Option<Vec<P2>> {
        match self.found.try_recv() {
            Ok((r, to, way, below)) => {
                self.busy = false;
                if self.asked == Some((r.scene, to)) {
                    (self.way, self.below) = (way, below);
                }
            }
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => return None,
        }
        let (Some(at), Some(target)) = (at, target) else { return None };
        let new = self.asked != Some((region.scene, target));
        if new {
            (self.way, self.below) = (None, false);
        }
        let rest = self.way.as_ref().and_then(|w| rest(w, at));
        let off = self.way.is_some() && rest.as_ref().is_none_or(|r| r.1 > 14.0 * region.metre);
        // a way that wasn't found isn't asked for again before ten seconds: the ground doesn't change
        let wait = if off { 1.0 } else { 10.0 };
        if !self.busy && (new || (off || self.way.is_none()) && self.at.is_none_or(|t| t.elapsed().as_secs_f64() > wait)) {
            (self.asked, self.busy, self.at) = (Some((region.scene, target)), true, Some(std::time::Instant::now()));
            let _ = self.ask.send((region, at, target, height));
        }
        rest.map(|r| r.0)
    }
}

/// What is left of a way from the place on it nearest to the player, and how far the player is from it.
fn rest(way: &[P2], at: P2) -> Option<(Vec<P2>, f64)> {
    let near = |a: P2, b: P2| {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let l = dx * dx + dy * dy;
        let t = if l == 0.0 { 0.0 } else { (((at.0 - a.0) * dx + (at.1 - a.1) * dy) / l).clamp(0.0, 1.0) };
        (a.0 + dx * t - at.0).hypot(a.1 + dy * t - at.1)
    };
    // of places as near as each other, the one further on
    let (i, far) = way.windows(2).enumerate().map(|(i, w)| (i, near(w[0], w[1]))).fold(None, |best: Option<(usize, f64)>, n| if best.is_none_or(|b| n.1 <= b.1 + 1.0) { Some(n) } else { best })?;
    Some((way[i + 1..].to_vec(), far))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A level made by hand: `height` of each cell, NaN for water.
    fn level(side: i32, height: impl Fn(i32, i32) -> f32) -> Level {
        let mut l = Level::new(PathBuf::from("none"));
        for pz in 0..side {
            for px in 0..side {
                let part: Vec<Ground> = (0..CELLS * CELLS).map(|i| {
                    let h = height(px * CELLS + i % CELLS, pz * CELLS + i / CELLS);
                    Ground { height: if h.is_nan() { 0.0 } else { h }, water: h.is_nan(), wall: false, levels: [if h.is_nan() { f32::NAN } else { h }, f32::NAN, f32::NAN, f32::NAN, f32::NAN, f32::NAN] }
                }).collect();
                l.parts.insert((px, pz), Some(part.into()));
            }
        }
        for i in -1..=side {
            for k in [(i, -1), (i, side), (-1, i), (side, i)] {
                l.parts.insert(k, None);
            }
        }
        l
    }

    #[test]
    fn around_a_cliff_and_straight_on_open_ground() {
        let mut open = level(2, |_, _| 0.0);
        assert_eq!(open.way((2, 2), (50, 30)).unwrap(), [(2, 2), (50, 30)]);
        // a 30 m cliff across the way, open at the far end
        let mut cliff = level(2, |x, z| if (20..24).contains(&x) && z < 40 { 30.0 } else { 0.0 });
        let way = cliff.way((5, 10), (40, 10)).unwrap();
        assert!(way.iter().any(|c| c.1 >= 39), "{way:?}");
        // a lake: around it when that is short, through it when it is everywhere
        let mut lake = level(2, |x, z| if (20..30).contains(&x) && (5..40).contains(&z) { f32::NAN } else { 0.0 });
        assert!(lake.way((5, 10), (45, 10)).unwrap().iter().any(|c| c.1 <= 5));
        let mut sea = level(2, |x, _| if (20..30).contains(&x) { f32::NAN } else { 0.0 });
        assert_eq!(sea.way((5, 10), (45, 10)).unwrap().last(), Some(&(45, 10)));
        assert!(sea.way((5, 10), (500, 10)).is_none(), "off the map");
    }

    #[test]
    fn the_way_left_follows_the_player() {
        let way = [(0.0, 0.0), (10.0, 0.0), (10.0, 10.0)];
        assert_eq!(rest(&way, (4.0, 1.0)).unwrap(), (vec![(10.0, 0.0), (10.0, 10.0)], 1.0));
        assert_eq!(rest(&way, (11.0, 6.0)).unwrap(), (vec![(10.0, 10.0)], 1.0));
        assert!(rest(&way, (60.0, 6.0)).unwrap().1 > 40.0);
        assert!(rest(&way[..1], (0.0, 0.0)).is_none());
    }

    #[test]
    fn a_broken_file_is_no_ground() {
        assert!(parse_part(&[]).is_none());
        assert!(parse_part(&[1; 100]).is_none());
        assert!(read_part(Path::new("nowhere")).is_none());
    }

    /// By hand, on the game's own files: the ground under the pins beside the heights the website has for them
    /// (`OW_DATA`), and ways between pins with the time they take.
    #[test]
    #[ignore]
    fn the_games_ground() {
        for r in &crate::world::REGIONS {
            let mut l = Level::new(folder(r.ground).expect("the game is installed"));
            let w = crate::world::load(Path::new(&std::env::var("OW_DATA").unwrap()), r, &|_| {}).unwrap();
            let (mut near, mut above, mut below, mut none) = (0, 0, 0, 0);
            for p in w.pins.iter().filter(|p| p.height.is_some() && p.layer != "aniimo") {
                match l.at(cell_of(r, (f64::from(p.x), f64::from(p.y)))) {
                    None => none += 1,
                    Some(g) if (g.height - p.height.unwrap()).abs() <= 2.5 => near += 1,
                    Some(g) if g.height > p.height.unwrap() => above += 1,
                    _ => below += 1,
                }
            }
            println!("{}: ground within 2.5 m of the pin {near}, higher (a roof, a tree, a cave) {above}, lower {below}, no ground {none}", r.name);
            let pins: Vec<P2> = w.pins.iter().filter(|p| p.layer == "items").map(|p| (f64::from(p.x), f64::from(p.y))).collect();
            let (mut times, mut lost, mut longer) = (vec![], 0, vec![]);
            for i in (0..pins.len()).step_by((pins.len() / 60).max(1)) {
                let mut near: Vec<P2> = pins.clone();
                near.sort_by(|a, b| (a.0 - pins[i].0).hypot(a.1 - pins[i].1).total_cmp(&(b.0 - pins[i].0).hypot(b.1 - pins[i].1)));
                let Some(&to) = near.get(12) else { continue };
                let t = std::time::Instant::now();
                match l.way(cell_of(r, pins[i]), cell_of(r, to)) {
                    None => {
                        lost += 1;
                        println!("  none from {:?} to {:?}", l.at(cell_of(r, pins[i])), l.at(cell_of(r, to)));
                    }
                    Some(way) => {
                        times.push(t.elapsed().as_millis());
                        let long: f64 = way.windows(2).map(|w| f64::from(w[0].0 - w[1].0).hypot(f64::from(w[0].1 - w[1].1))).sum();
                        let (a, b) = (way[0], *way.last().unwrap());
                        longer.push(long / f64::from(a.0 - b.0).hypot(f64::from(a.1 - b.1)).max(1.0));
                    }
                }
            }
            times.sort_unstable();
            longer.sort_by(f64::total_cmp);
            if !times.is_empty() {
                println!("  {} ways, {lost} none; {} ms in the middle, {} ms at most; {:.2} times the straight line in the middle, {:.2} at most", times.len(), times[times.len() / 2], times[times.len() - 1], longer[longer.len() / 2], longer[longer.len() - 1]);
            }
        }
    }
}

#[cfg(test)]
mod spans_by_hand {
    use super::*;

    /// By hand: the raw spans of the half-metre columns at a place in the game (`OW_AT`: "x,z" metres), as the game's
    /// files have them, bottom up: what each of the 8 bytes holds.
    #[test]
    #[ignore]
    fn spans_here() {
        let at: Vec<f64> = std::env::var("OW_AT").unwrap().split(',').map(|v| v.parse().unwrap()).collect();
        let dir = folder("Level_BW_CountryOfTime").unwrap();
        let (cx, cz) = ((at[0] / 0.5).floor() as i32, (at[1] / 0.5).floor() as i32);
        let cols = COLUMNS as i32;
        let part = (cx.div_euclid(cols), cz.div_euclid(cols));
        let key = (u32::from(part.0 as u16) << 16) | u32::from(part.1 as u16);
        let packed = std::fs::read(dir.join(format!("region_{key}.pmap.zstd"))).unwrap();
        let size = u32::from_le_bytes(packed[..4].try_into().unwrap()) as usize;
        let mut raw = Vec::new();
        ruzstd::decoding::StreamingDecoder::new(&packed[4..]).unwrap().read_to_end(&mut raw).unwrap();
        assert_eq!(raw.len(), size);
        let u32_at = |i: usize| u32::from_le_bytes(raw[i..i + 4].try_into().unwrap());
        let u16_at = |i: usize| u16::from_le_bytes(raw[i..i + 2].try_into().unwrap());
        let (spans, n) = (u32_at(12) as usize, COLUMNS * COLUMNS);
        let more_at = 16 + n * 2;
        let more = u32_at(more_at) as usize;
        let base = more_at + 4 + more * 4;
        let start = |i: usize| { let p = u16_at(16 + i * 2) as usize; if p >= 0x10000 - more.min(0x10000) { u32_at(more_at + 4 + (0xFFFF - p) * 4) as usize } else { p } };
        let mut all: Vec<usize> = (0..n).map(start).collect();
        all.sort_unstable();
        all.dedup();
        all.push(spans);
        for dz in [-4, 0, 4] {
            for dx in [-4, 0, 4] {
                let i = ((cz + dz).rem_euclid(cols) * cols + (cx + dx).rem_euclid(cols)) as usize;
                let s = start(i);
                let e = all[all.partition_point(|v| *v <= s).min(all.len() - 1)].min(spans);
                let list: Vec<String> = (s..e).map(|k| format!("[{:.2} {:.2} {:#x}]", f32::from(u16_at(base + k * 8)) * 0.05 - 500.0, f32::from(u16_at(base + k * 8 + 2)) * 0.05 - 500.0, u32_at(base + k * 8 + 4))).collect();
                println!("{dx:+} {dz:+}: {}", list.join(" "));
            }
        }
    }
}
