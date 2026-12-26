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
use std::time::{Duration, Instant};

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
        // the world's own map shows the ground's top: on it, or above it flying. Whoever comes in under a rock on foot is under
        // it still: not on top for as long as something lies there within a climb of where they were
        let top = here.first().copied()?;
        return Some(before.filter(|b| top - b > CLIMB).and_then(|b| levels.iter().copied().filter(|l| (l - b).abs() <= CLIMB).min_by(|a, c| (a - b).abs().total_cmp(&(c - b).abs()))).unwrap_or(top));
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

/// Out of doors: every height the player may be at among their spot's `levels` (highest first). The ground's top always
/// (one can fly up there), and what is within a climb of where they may have been `before`: who walks in under an arch
/// may be under it or on it, who walks over a cave is not in it. Nothing known before: any of them.
fn may_be(levels: &[f32], before: Option<&[f32]>) -> Vec<f32> {
    levels.iter().enumerate().filter(|(i, l)| *i == 0 || before.is_none_or(|b| b.iter().any(|m| (m - **l).abs() <= CLIMB))).map(|(_, l)| *l).collect()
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
/// cell is within the ground followed; `top`: the ground's top at the pin, out of doors, where `me` is the lowest the
/// player may be (may_be): only what lies far under that too is below them, not a plant under the arch they stand under.
pub fn mark(me: f32, h: f32, reached: Option<&[f32]>, all: &[f32], near: bool, outdoors: bool, top: Option<f32>) -> i8 {
    let sign = |d: f32| if d > 0.0 { 1 } else { -1 };
    if outdoors {
        // flying, gliding: anything over the ground can be had; far under it, and under the player, is a cave: where the
        // ground has a level for it to lie on (it has not every grotto: then it can't be told where one gets in)
        return match top { Some(t) if t - h > UNDER && me - h > UNDER && all.iter().any(|l| (l - h).abs() <= ON) => -1, _ => 0 };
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

/// Out of doors: whether a pin `h` high and `off` metres away is right above a player who is at most `high` up: a cliff's top
/// or a rock's, that no slope leads to. (The daisy the owner stood under, 26 Dec 2026.)
fn overhead(high: f32, h: f32, off: f64) -> bool {
    h - high > UNDER && f64::from(h - high) > off
}

/// Where the player stands: how high, the lowest and the highest they may be, and whether that is one height.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Stand {
    me: Option<f32>,
    low: Option<f32>,
    high: Option<f32>,
    sure: bool,
}

/// What a prompt said, for a player who is there or a little further.
#[derive(Clone, Copy)]
struct Told {
    high: f32,
    /// Seen just now, and here (SAID).
    now: bool,
    /// The game's ground has no level near it where it was seen.
    odd: bool,
}

/// The player's height followed over one map, from place to place (the game's metres).
#[derive(Default)]
struct Followed {
    last: Option<((f64, f64), f32)>,
    /// Out of doors: that height came from a place with one level only, or from a prompt, and was kept since.
    firm: bool,
    /// Out of doors: the heights they may have been at last, and where.
    maybe: Option<((f64, f64), Vec<f32>)>,
}

impl Followed {
    /// At `at` now, where one can stand at these `levels`; `water`: its surface there; `by`: what a prompt within FAR said.
    fn step(&mut self, at: (f64, f64), levels: &[f32], water: Option<f32>, by: Option<Told>, within: Option<(f32, f32)>, hint: Option<f32>) -> Stand {
        let outdoors = within.is_none();
        let near = |p: (f64, f64)| (p.0 - at.0).hypot(p.1 - at.1) <= FAR;
        let before = self.last.filter(|l| near(l.0)).map(|l| l.1);
        // by a prompt just seen here: that high, on the level there if the ground has one
        let told = by.filter(|b| b.now).map(|b| levels.iter().copied().filter(|l| (l - b.high).abs() <= ON).min_by(|a, c| (a - b.high).abs().total_cmp(&(c - b.high).abs())).unwrap_or(b.high));
        let me = told.or_else(|| choose(levels, within, before, hint, outdoors));
        if let Some(h) = me {
            self.last = Some((at, h));
        }
        self.firm = outdoors && (told.is_some() || levels.len() == 1 || self.firm && before.is_some_and(|b| me.is_none_or(|m| (m - b).abs() <= CLIMB)));
        let me = me.or(before);
        if !outdoors {
            return Stand { me, low: me, high: me, sure: me.is_some() };
        }
        let mut mays = told.map_or_else(|| may_be(levels, self.maybe.as_ref().filter(|m| near(m.0)).map(|m| m.1.as_slice())), |h| vec![h]);
        let most = mays.iter().copied().reduce(f32::max);
        // (a prompt of before: they may be that high where the ground has nothing there, else they have gone on from it)
        let odd = by.filter(|b| told.is_none() && b.odd).map(|b| b.high);
        if told.is_none() {
            mays.extend(by.map(|b| b.high));
        }
        if !mays.is_empty() {
            self.maybe = Some((at, mays.clone()));
        }
        let low = mays.iter().copied().reduce(f32::min).or(me);
        // on the water, not on its bed
        let high = if self.firm { me } else { most.or(me) }.into_iter().chain(odd).chain(water.filter(|_| told.is_none())).reduce(f32::max);
        let top = told.or(levels.first().copied()).or(me);
        Stand { me, low, high, sure: top.zip(low).is_some_and(|(t, l)| t - l <= ON) }
    }
}

/// The player's height by a prompt of the game's (prompt.rs): the map's id, where, how high, and when.
pub type Stood = (&'static str, P2, f32, Instant);

/// A prompt's word stands alone this long and this near (metres) to where it was seen; and as one of the heights the
/// player may be at as far as FAR: the game's ground hasn't every grotto in it (Whisperwake's corals at 96 m under
/// rock at 155 m, with nothing between).
const SAID: (Duration, f64) = (Duration::from_secs(4), 8.0);

/// One ask: the map followed, the place on it, a height known from something there (a teleport the player came by), and
/// one by a prompt.
type Ask = (Arc<World>, P2, Option<f32>, Option<Stood>);

/// What came of one: the height, and for each pin of that map where it lies (mark).
#[derive(Clone, Default)]
pub struct Levels {
    pub map: &'static str,
    pub me: Option<f32>,
    /// That is the only height they may be at (out of doors under an arch it isn't: may_be).
    pub sure: bool,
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
            let mut followed: (&'static str, Followed) = Default::default();
            // what was walked last: from where, at what height, on which map
            let mut walked: Option<(&'static str, Cell, [Option<i32>; 3], bool)> = None;
            let mut out = Levels::default();
            let mut turns = crate::cost::Turns::default();
            turns.turn("heights");
            while let Ok(mut a) = asks.recv() {
                turns.turn("heights");
                // only the newest
                while let Ok(n) = asks.try_recv() {
                    a = n;
                }
                let (world, at, hint, stood) = a;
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
                if followed.0 != region.id {
                    followed = (region.id, Followed::default());
                }
                let here = ground.at(from);
                let levels: Vec<f32> = here.map(|g| g.levels().collect()).unwrap_or_default();
                let water = here.filter(|g| g.water).map(|g| g.height);
                let by = stood.filter(|s| s.0 == region.id).map(|s| ((s.1.0 - at.0).hypot(s.1.1 - at.1) / region.metre, s)).filter(|s| s.0 <= FAR).map(|(off, s)| Told {
                    high: s.2,
                    now: s.3.elapsed() <= SAID.0 && off <= SAID.1,
                    odd: !ground.at(ground::cell_of(region, s.1)).is_some_and(|g| g.levels().any(|l| (l - s.2).abs() <= ON)),
                });
                let Stand { me, low, high, sure } = followed.1.step(game, &levels, water, by, within, hint);
                let key = me.map(|_| (region.id, from, [me, low, high].map(|h| h.map(|h| (h * 2.0).round() as i32)), sure));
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
                            // (out of doors only near by: a far pin's ground isn't read)
                            let all = if outdoors { top.and_then(|_| ground.at(c)).map(|g| g.levels().collect()).unwrap_or_default() } else { ground.at(c).map(|g| standable(&g.levels().collect::<Vec<_>>(), within, false)).unwrap_or_default() };
                            marks[i] = mark(if outdoors { low.unwrap_or(me) } else { me }, h, cells.get(&c).map(Vec::as_slice), &all, near, outdoors, top);
                            if outdoors && overhead(high.unwrap_or(me), h, (pat.0 - at.0).hypot(pat.1 - at.1) / region.metre) {
                                marks[i] = 1;
                            }
                        }
                    }
                    if *marks != *out.marks || out.me != me || out.sure != sure || out.map != region.id {
                        out = Levels { map: region.id, me, sure, marks: Arc::new(marks), version: out.version + 1 };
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
    pub fn step(&mut self, world: &Arc<World>, at: Option<P2>, hint: Option<f32>, stood: Option<Stood>) -> &Levels {
        match self.got.try_recv() {
            Ok(l) => (self.now, self.busy) = (l, false),
            Err(TryRecvError::Disconnected) => self.busy = false,
            Err(TryRecvError::Empty) => {}
        }
        if let Some(at) = at
            && !self.busy
        {
            self.busy = self.ask.send((world.clone(), at, hint, stood)).is_ok();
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
        assert_eq!(mark(70.0, 40.0, None, &[72.0, 40.0], true, true, Some(72.0)), -1);
        assert_eq!(mark(70.0, 95.0, None, &[], true, true, Some(72.0)), 0);
    }

    /// Out of doors along the foot of a cliff, under what hangs over it: the height stays the foot's (26 Dec 2026, near -1479,1288:
    /// 32, 50.8, 32.1, 58, 34.2, 59 m within a minute). On top of it once no ground is left under it, or by a prompt.
    #[test]
    fn the_height_doesnt_jump_onto_the_cliff() {
        let mut before = None;
        let along: Vec<f32> = [&[32.0][..], &[50.8, 32.1], &[32.1], &[58.0, 34.2], &[59.0, 36.0], &[58.5]].iter().map(|l| { before = choose(l, None, before, None, true); before.unwrap() }).collect();
        assert_eq!(along, [32.0, 32.1, 32.1, 34.2, 36.0, 58.5]);
        // over a cave: on the ground; nothing known: the same
        assert_eq!(choose(&[70.0, 10.0], None, Some(69.0), None, true), Some(70.0));
        assert_eq!(choose(&[70.0, 64.5], None, Some(66.0), None, true), Some(70.0));
        assert_eq!(choose(&[50.8, 32.1], None, None, None, true), Some(50.8));
        // what is on the cliff is above them; up a slope, or a step higher, it isn't
        assert!(overhead(32.0, 50.0, 8.0) && !overhead(32.0, 50.0, 25.0) && !overhead(32.0, 37.0, 1.0) && !overhead(50.0, 32.0, 1.0));
    }

    /// Down from a plant whose prompt was seen: the height is sure again, and what is over them there has its arrow.
    #[test]
    fn a_prompt_left_behind_says_no_more_how_high() {
        let mut f = Followed::default();
        let told = |now: bool, odd: bool| Some(Told { high: 50.0, now, odd });
        let up = f.step((0.0, 0.0), &[50.0], None, told(true, false), None, None);
        assert_eq!((up.me, up.sure), (Some(50.0), true));
        let down = f.step((10.0, 0.0), &[45.0], None, told(false, false), None, None);
        assert!(down.sure && down.me == Some(45.0) && overhead(down.high.unwrap(), 60.0, 2.0), "{down:?}");
        // under rock the game's ground knows nothing of, they may be there still
        let mut f = Followed::default();
        f.step((0.0, 0.0), &[155.0, 40.0], None, Some(Told { high: 96.0, now: true, odd: true }), None, None);
        let on = f.step((10.0, 0.0), &[155.0, 40.0], None, Some(Told { high: 96.0, now: false, odd: true }), None, None);
        assert!(!on.sure && on.low.unwrap() <= 96.0 && on.high.unwrap() >= 96.0, "{on:?}");
    }

    /// Swimming: as high as the water, also where the ground has nothing one can stand on under it.
    #[test]
    fn on_the_water_not_on_its_bed() {
        let mut f = Followed::default();
        let bed = f.step((0.0, 0.0), &[88.0], Some(100.0), None, None, None);
        let deep = f.step((2.0, 0.0), &[], Some(100.0), None, None, None);
        for s in [bed, deep] {
            assert!(!overhead(s.high.unwrap(), 100.0, 2.0) && s.low == Some(88.0) && s.me == Some(88.0), "{s:?}");
        }
    }

    /// Along the foot of a cliff, whose top is in the player's own cell here and there: the arrow stays.
    #[test]
    fn the_arrow_stays_along_the_foot_of_a_cliff() {
        let mut f = Followed::default();
        for (i, levels) in [&[32.0][..], &[50.8, 32.1], &[32.0], &[50.8, 31.5]].into_iter().enumerate() {
            let s = f.step((i as f64 * 2.0, 0.0), levels, None, None, None, None);
            assert!(overhead(s.high.unwrap(), 50.8, 4.0), "{i}: {s:?}");
        }
        // come to by a teleport, nothing known: they may be on top
        assert!(!overhead(Followed::default().step((0.0, 0.0), &[50.8, 32.1], None, None, None, None).high.unwrap(), 50.8, 4.0));
    }

    /// Out of doors under a rock (the owner's coral, 22 Dec 2026: "the plug-in thinks I'm 15 m above").
    #[test]
    fn under_an_arch_nothing_beside_the_player_is_below() {
        // in from open ground: on the rock or under it, and what lies under it is not said to be below
        let open = may_be(&[98.0], None);
        let under = may_be(&[113.0, 98.5], Some(&open));
        assert_eq!(under, [113.0, 98.5]);
        assert_eq!(mark(98.5, 98.0, None, &[113.0, 98.5], true, true, Some(113.0)), 0);
        // a grotto the ground hasn't: not told
        assert_eq!(mark(155.0, 96.0, None, &[155.0], true, true, Some(155.0)), 0);
        // over a cave from open ground: not in it, and what is in it is below
        assert_eq!(may_be(&[70.0, 10.0], Some(&[69.0])), [70.0]);
        assert_eq!(mark(70.0, 10.0, None, &[70.0, 10.0], true, true, Some(70.0)), -1);
        // nothing known: any
        assert_eq!(may_be(&[70.0, 10.0], None), [70.0, 10.0]);
    }
}

#[cfg(test)]
mod by_hand {
    use super::*;

    /// By hand (`OW_DATA`): each gatherable of the two worlds that lies under something, come to on foot from the nearest
    /// open ground: is it said to be below a player standing at it? As before (the ground's top counted as theirs), now,
    /// and for a player who flies over the rock instead.
    #[test]
    #[ignore]
    fn what_lies_under_a_rock() {
        for region in &crate::world::REGIONS[..2] {
            let w = crate::world::load(std::path::Path::new(&std::env::var("OW_DATA").unwrap()), region, &|_| {}).unwrap();
            let mut ground = Level::new(ground::folder(region.ground).unwrap());
            let mut by: std::collections::BTreeMap<&str, [usize; 6]> = Default::default();
            for p in w.pins.iter().filter(|p| p.layer == "items") {
                let Some(h) = p.height else { continue };
                let c = ground::cell_of(region, (f64::from(p.x), f64::from(p.y)));
                let levels: Vec<f32> = ground.at(c).map(|g| g.levels().collect()).unwrap_or_default();
                let e = by.entry(w.kinds[p.kind].name.as_str()).or_default();
                e[0] += 1;
                let Some(&top) = levels.first().filter(|t| **t - h > UNDER) else { continue };
                e[1] += 1;
                // (and one who does stand on top of it all)
                e[5] += usize::from(mark(top, h, None, &levels, true, true, Some(top)) != 0);
                // back from the pin over what can be walked, to a cell with one level only
                let start = levels.iter().copied().min_by(|a, b| (a - h).abs().total_cmp(&(b - h).abs())).unwrap();
                let mut from: HashMap<(Cell, i32), Option<(Cell, f32)>> = HashMap::from([((c, start as i32), None)]);
                let mut todo = VecDeque::from([(c, start)]);
                let mut open = None;
                while let Some((q, l)) = todo.pop_front() {
                    let at: Vec<f32> = ground.at(q).map(|g| g.levels().collect()).unwrap_or_default();
                    if at.len() == 1 { open = Some((q, l)); break; }
                    for d in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                        let n = (q.0 + d.0, q.1 + d.1);
                        if (n.0 - c.0).abs() > RADIUS || (n.1 - c.1).abs() > RADIUS { continue; }
                        for m in ground.at(n).map(|g| g.levels().collect::<Vec<_>>()).unwrap_or_default().into_iter().filter(|m| (m - l).abs() <= STEP) {
                            from.entry((n, m as i32)).or_insert_with(|| { todo.push_back((n, m)); Some((q, l)) });
                        }
                    }
                }
                let Some(open) = open else { continue };
                e[2] += 1;
                let (mut maybe, mut at) = (None::<Vec<f32>>, Some(open));
                while let Some((q, l)) = at {
                    let ls: Vec<f32> = ground.at(q).map(|g| g.levels().collect()).unwrap_or_default();
                    maybe = Some(may_be(&ls, maybe.as_deref()));
                    at = from.get(&(q, l as i32)).copied().flatten();
                }
                let low = maybe.unwrap().into_iter().reduce(f32::min).unwrap();
                // (before: always, whoever stood there)
                e[3] += 1;
                e[4] += usize::from(mark(low, h, None, &levels, true, true, Some(top)) != 0);
                if mark(low, h, None, &levels, true, true, Some(top)) != 0 && std::env::var("OW_KIND").is_ok_and(|k| k == w.kinds[p.kind].name) {
                    let round: Vec<Vec<f32>> = [(1, 0), (-1, 0), (0, 1), (0, -1)].iter().map(|d| ground.at((c.0 + d.0, c.1 + d.1)).map(|g| g.levels().collect()).unwrap_or_default()).collect();
                    println!("  {} at {h}: levels {levels:?} water {:?}, beside it {round:?}, lowest they may be {low}", p.key, ground.at(c).map(|g| (g.water, g.height)));
                }
            }
            println!("== {}: kind: pins, under something, come to on foot from open ground; of those called below by 0.5.9, now; said to one on top", region.name);
            for (k, e) in by.iter().filter(|e| e.1[1] > 0) { println!("{k}: {e:?}"); }
            println!("all: {:?}", by.values().fold([0; 6], |a, e| std::array::from_fn::<usize, 6, _>(|i| a[i] + e[i])));
        }
    }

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
