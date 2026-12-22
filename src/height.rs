//! How high the player is, and which pins they can walk to. The minimap tells only where, so the height is followed
//! over the game's ground (ground.rs levels: every height one can stand at in a spot, a cave's floors under the ground
//! included). Walking on, the player stays on the level nearest the one they were on; where a spot has one level only,
//! that is it. Out of doors (the world's own map) it is the ground's top; in a cave or a building (a floor's map) only
//! that floor's heights count, and never the top (the ground over it). From there the ground is followed as far as one
//! walks (stairs and slopes, not cliffs): a pin on ground reached is the player's level, whatever its height; one that
//! isn't lies above or below them.

use crate::ground::{self, Cell, Level};
use crate::world::{Region, World};
use alogs_sanctum::vision::P2;
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};

/// A step further than this (metres) is a jump: what was followed says nothing any more.
const FAR: f64 = 30.0;
/// Up or down more than this between two looks is not one level any more, unless nothing else is there.
const CLIMB: f32 = 6.0;
/// Cells (2 m) each way the ground is followed from the player.
const RADIUS: i32 = 60;
/// Up or down between neighbouring cells that is still a walk (stairs, a slope).
const STEP: f32 = 2.5;
/// A pin this close to a level lies on it.
const ON: f32 = 3.0;
/// Out of doors (one can fly): only what lies this far under the ground's top is elsewhere (in a cave).
const UNDER: f32 = 6.0;

/// The heights one can stand at among a spot's `levels` (highest first): out of doors the ground's top; in a cave or a
/// building under something, so never the top (the ground over a cave, a lakebed, a roof), and within its heights.
fn standable(levels: &[f32], within: Option<(f32, f32)>, outdoors: bool) -> Vec<f32> {
    if outdoors {
        return levels.first().copied().into_iter().collect();
    }
    let covered = if levels.len() > 1 { &levels[1..] } else { levels };
    covered.iter().copied().filter(|h| within.is_none_or(|(lo, hi)| (lo - 2.0..=hi + 2.0).contains(h))).collect()
}

/// The level the player stands on among those of their spot, from what was followed before.
pub fn choose(levels: &[f32], within: Option<(f32, f32)>, before: Option<f32>, hint: Option<f32>, outdoors: bool) -> Option<f32> {
    let here = standable(levels, within, outdoors);
    if outdoors {
        // the world's own map shows the ground's top: on it, or above it flying
        return here.first().copied();
    }
    match (here.as_slice(), before.or(hint)) {
        ([], _) => None,
        ([one], _) => Some(*one),
        (many, Some(b)) => {
            let near = many.iter().copied().min_by(|a, c| (a - b).abs().total_cmp(&(c - b).abs()))?;
            // nothing within a climb: fallen, the highest below
            if (near - b).abs() <= CLIMB { Some(near) } else { many.iter().copied().filter(|h| *h < b).max_by(f32::total_cmp).or(Some(near)) }
        }
        (_, None) => None,
    }
}

/// The ground walked to from `from` at height `me`: for each cell near by, the levels reached.
fn walk(at: &mut dyn FnMut(Cell) -> Vec<f32>, from: Cell, me: f32) -> HashMap<Cell, Vec<f32>> {
    let mut cells: HashMap<Cell, Vec<f32>> = HashMap::from([(from, vec![me])]);
    let mut todo = VecDeque::from([(from, me)]);
    while let Some((c, h)) = todo.pop_front() {
        for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (1, -1), (-1, 1), (-1, -1)] {
            let n = (c.0 + dx, c.1 + dz);
            if (n.0 - from.0).abs() > RADIUS || (n.1 - from.1).abs() > RADIUS {
                continue;
            }
            for l in at(n) {
                if (l - h).abs() > STEP {
                    continue;
                }
                let seen = cells.entry(n).or_default();
                if seen.iter().any(|s| (s - l).abs() < 0.3) {
                    continue;
                }
                seen.push(l);
                todo.push_back((n, l));
            }
        }
    }
    cells
}

/// Where a pin `h` metres high lies for the player at `me`: 0 where they can walk to it (or it can't be told), 1 above,
/// -1 below. `reached`: the levels walked to at the pin's cell; `all`: every level one can stand at there; `near`: that
/// cell is within the ground followed; `top`: the ground's top at the pin, out of doors.
pub fn mark(me: f32, h: f32, reached: Option<&[f32]>, all: &[f32], near: bool, outdoors: bool, top: Option<f32>) -> i8 {
    let sign = |d: f32| if d > 0.0 { 1 } else { -1 };
    if outdoors {
        // flying, gliding: anything over the ground can be had; far under it is a cave
        return match top { Some(t) if t - h > UNDER => -1, _ => 0 };
    }
    // the floor a pin is over: a boss stands a few metres over the floor of its arena, an Amber floats
    let floor = all.iter().copied().filter(|l| *l <= h + 1.0).max_by(f32::total_cmp);
    let on = |l: f32| reached.is_some_and(|ls| ls.iter().any(|r| (r - l).abs() <= 0.5));
    if floor.is_some_and(on) || reached.is_some_and(|ls| ls.iter().any(|l| (l - h).abs() <= ON)) {
        return 0;
    }
    let d = floor.unwrap_or(h) - me;
    // near by and not walked to: another level, unless about as high (behind a wall: can't be told); further than the
    // ground is followed: can't be told either
    if near && d.abs() > ON { sign(d) } else { 0 }
}

/// One ask: the map followed, the place on it, a height known from something there (a teleport the player came by).
type Ask = (Arc<World>, P2, Option<f32>);

/// What came of one: the height, and for each pin of that map where it lies (mark).
#[derive(Clone, Default)]
pub struct Levels {
    pub map: &'static str,
    pub me: Option<f32>,
    pub marks: Arc<Vec<i8>>,
    /// Goes up whenever the marks change.
    pub version: u64,
}

/// Pins further than this (metres) from the player aren't marked out of doors (their ground isn't read).
const MARKED: f64 = 150.0;

/// Follows the player's height on a thread of its own, reading the game's ground there.
pub struct Heights {
    ask: Sender<Ask>,
    got: Receiver<Levels>,
    busy: bool,
    pub now: Levels,
}

impl Heights {
    pub fn new() -> Heights {
        let (ask, asks) = channel::<Ask>();
        let (tell, got) = channel();
        std::thread::spawn(move || {
            crate::follow::below_normal();
            let mut level: Option<(&'static str, Option<Level>)> = None;
            let mut last: Option<(&'static str, (f64, f64), f32)> = None;
            // what was walked last: from where, at what height, on which map
            let mut walked: Option<(&'static str, Cell, i32)> = None;
            let mut out = Levels::default();
            let mut turns = crate::cost::Turns::default();
            turns.turn("heights");
            while let Ok(mut a) = asks.recv() {
                turns.turn("heights");
                // only the newest
                while let Ok(n) = asks.try_recv() {
                    a = n;
                }
                let (world, at, hint) = a;
                let region: &'static Region = world.region;
                let (within, outdoors) = (world.within, world.within.is_none());
                if level.as_ref().is_none_or(|l| l.0 != region.ground) {
                    level = Some((region.ground, ground::folder(region.ground).map(Level::new)));
                }
                let Some(ground) = level.as_mut().and_then(|l| l.1.as_mut()) else {
                    let _ = tell.send(Levels { map: region.id, ..Levels::default() });
                    continue;
                };
                let game = region.to_game(at);
                let from = ground::cell_of(region, at);
                let before = last.filter(|l| l.0 == region.id && (l.1.0 - game.0).hypot(l.1.1 - game.1) <= FAR).map(|l| l.2);
                let levels: Vec<f32> = ground.at(from).map(|g| g.levels().collect()).unwrap_or_default();
                let me = choose(&levels, within, before, hint, outdoors);
                last = me.map(|h| (region.id, game, h)).or(last.filter(|l| l.0 == region.id));
                let me = me.or(before);
                let key = me.map(|h| (region.id, from, (h * 2.0).round() as i32));
                if key != walked || out.map != region.id {
                    walked = key;
                    let mut marks = vec![0i8; world.pins.len()];
                    if let Some(me) = me {
                        let cells = if outdoors { HashMap::new() } else { walk(&mut |c| ground.at(c).map(|g| standable(&g.levels().collect::<Vec<_>>(), within, false)).unwrap_or_default(), from, me) };
                        for (i, p) in world.pins.iter().enumerate() {
                            let (Some(h), pat) = (p.height, (f64::from(p.x), f64::from(p.y))) else { continue };
                            let c = ground::cell_of(region, pat);
                            let near = (c.0 - from.0).abs() <= RADIUS && (c.1 - from.1).abs() <= RADIUS;
                            let top = if outdoors && (pat.0 - at.0).hypot(pat.1 - at.1) <= MARKED * region.metre { ground.at(c).and_then(|g| g.levels().next()) } else { None };
                            let all = if outdoors { vec![] } else { ground.at(c).map(|g| standable(&g.levels().collect::<Vec<_>>(), within, false)).unwrap_or_default() };
                            marks[i] = mark(me, h, cells.get(&c).map(Vec::as_slice), &all, near, outdoors, top);
                        }
                    }
                    if *marks != *out.marks || out.me != me || out.map != region.id {
                        out = Levels { map: region.id, me, marks: Arc::new(marks), version: out.version + 1 };
                    }
                }
                if tell.send(out.clone()).is_err() {
                    break;
                }
            }
        });
        Heights { ask, got, busy: false, now: Levels::default() }
    }

    /// The newest, and the player's place asked about next.
    pub fn step(&mut self, world: &Arc<World>, at: Option<P2>, hint: Option<f32>) -> &Levels {
        match self.got.try_recv() {
            Ok(l) => (self.now, self.busy) = (l, false),
            Err(TryRecvError::Disconnected) => self.busy = false,
            Err(TryRecvError::Empty) => {}
        }
        if let Some(at) = at
            && !self.busy
        {
            self.busy = self.ask.send((world.clone(), at, hint)).is_ok();
        }
        &self.now
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The column under the player in Blazing Rock Cavern (20 Dec 2026): ground's top at 4.75 m, a slab at -58.55, the
    /// cave's floor at -60.55 and a tunnel below at -77.25.
    #[test]
    fn the_level_followed_is_kept() {
        let here = [4.75, -58.55, -60.55, -77.25];
        let cave = Some((-137.96, 11.69));
        // came in on the cave's floor: stays on it, not on the tunnel below
        assert_eq!(choose(&here, cave, Some(-61.0), None, false), Some(-60.55));
        // came along the tunnel: stays in it
        assert_eq!(choose(&here, cave, Some(-78.0), None, false), Some(-77.25));
        // nothing known yet and more than one level: not said
        assert_eq!(choose(&here, cave, None, None, false), None);
        // by the Sanctum's teleport
        assert_eq!(choose(&here, cave, None, Some(-60.34), false), Some(-60.55));
        // out of doors: the ground's top
        assert_eq!(choose(&here, None, None, None, true), Some(4.75));
        // one level only: that one
        assert_eq!(choose(&[-70.0], cave, None, None, false), Some(-70.0));
        // dropped down a hole: the highest below
        assert_eq!(choose(&[-40.0, -77.0], cave, Some(-60.0), None, false), Some(-77.0));
        // by Magmarex (20 Dec 2026): the lakebed over the cave is not it; the pins near by say the chamber's floor
        assert_eq!(choose(&[10.55, -11.15, -79.45], cave, None, Some(-76.0), false), Some(-79.45));
    }

    /// A chamber whose floor rises 6 m over 40 m to a boss's arena, with a tunnel 17 m under one end and a ledge 12 m
    /// over the other that no slope leads to: the arena is the player's level, the tunnel below, the ledge above.
    #[test]
    fn what_is_walked_to_is_level() {
        let floor = |c: Cell| -79.5 + 6.0 * (c.0 as f32 / 20.0).clamp(0.0, 1.0);
        let mut at = |c: Cell| {
            let mut l = vec![floor(c)];
            if c.0 < -5 {
                l.push(-96.0); // the tunnel
            }
            if c.0 > 25 {
                l.insert(0, floor(c) + 12.0); // the ledge
            }
            l
        };
        let cells = walk(&mut at, (0, 0), -79.5);
        let m = |c: Cell, h: f32| mark(-79.5, h, cells.get(&c).map(Vec::as_slice), &at(c), true, false, None);
        assert_eq!(m((20, 0), -73.9), 0, "the arena up the slope");
        assert_eq!(m((-10, 0), -96.0), -1, "the tunnel");
        assert_eq!(m((30, 0), -61.5), 1, "the ledge");
        // out of doors: only what is in the ground
        assert_eq!(mark(70.0, 40.0, None, &[], true, true, Some(72.0)), -1);
        assert_eq!(mark(70.0, 95.0, None, &[], true, true, Some(72.0)), 0);
    }
}

#[cfg(test)]
mod by_hand {
    use super::*;

    /// By hand: the pins near a place in a floor of Breezy Plains (`OW_DATA`, `OW_FLOOR`: part of its id, `OW_AT`: the
    /// game's x,z), and where each lies for a player standing there.
    #[test]
    #[ignore]
    fn marks_here() {
        let top = crate::world::load(std::path::Path::new(&std::env::var("OW_DATA").unwrap()), &crate::world::REGIONS[0], &|_| {}).unwrap();
        let floor = top.floors.iter().find(|f| f.region.id.contains(&std::env::var("OW_FLOOR").unwrap())).unwrap().clone();
        let xz: Vec<f64> = std::env::var("OW_AT").unwrap().split(',').map(|v| v.parse().unwrap()).collect();
        let region = floor.region;
        let at = region.to_art((xz[0], xz[1]));
        let mut ground = Level::new(ground::folder(region.ground).unwrap());
        let from = ground::cell_of(region, at);
        let levels: Vec<f32> = ground.at(from).unwrap().levels().collect();
        let me = choose(&levels, floor.within, None, Some(-76.0), false).unwrap();
        let cells = walk(&mut |c| ground.at(c).map(|g| standable(&g.levels().collect::<Vec<_>>(), floor.within, false)).unwrap_or_default(), from, me);
        println!("levels {levels:?}, the player at {me}, {} cells walked", cells.len());
        let mut near: Vec<_> = floor.pins.iter().filter(|p| (f64::from(p.x) - at.0).hypot(f64::from(p.y) - at.1) < 90.0 * region.metre).collect();
        near.sort_by(|a, b| (f64::from(a.x) - at.0).hypot(f64::from(a.y) - at.1).total_cmp(&(f64::from(b.x) - at.0).hypot(f64::from(b.y) - at.1)));
        for p in near {
            let Some(h) = p.height else { continue };
            let c = ground::cell_of(region, (f64::from(p.x), f64::from(p.y)));
            let all = ground.at(c).map(|g| standable(&g.levels().collect::<Vec<_>>(), floor.within, false)).unwrap_or_default();
            let m = mark(me, h, cells.get(&c).map(Vec::as_slice), &all, true, false, None);
            println!("{:>4.0} m  {h:7.1}  {:>2}  {}  (levels there {:?})", (f64::from(p.x) - at.0).hypot(f64::from(p.y) - at.1) / region.metre, m, floor.kinds[p.kind].name, cells.get(&c));
        }
    }
}
