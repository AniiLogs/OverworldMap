//! Collecting: the layer picks kinds of things, and is taken from one to the next. What is marked done is kept in
//! `done.json` in the plug-in's data folder, by world; a thing whose respawn time the game's files tell comes back on the
//! route by itself when that has passed.

use crate::world::{DAILY, PLAIN, Pin, UNSURE, WEEKLY, World};
use alogs_sanctum::vision::P2;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// How many of the nearest are put in a good order at a time: the way through them is worked out again at every stop.
const AHEAD: usize = 60;
/// How many stops after the target are drawn as the way.
pub const SHOWN: usize = 6;
/// A skipped one isn't offered again for this long.
const SKIPPED: Duration = Duration::from_secs(600);
/// So long after its mark (seconds) the prompt of a thing says that it is back: just after, it may be going still.
const SETTLED: u64 = 60;

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// The world a map belongs to, by the maps' ids: itself, or the one a cave or floor is in ("map-3000-layer-2-...").
pub fn world_of(map: &str) -> &str {
    let scene = map.strip_prefix("map-").and_then(|m| m.split('-').next()).and_then(|s| s.parse().ok());
    scene.and_then(crate::world::region).map_or(map, |r| r.id)
}

/// The keys some pins were kept by before, and those they have now (world.rs `one_with`), of every map read so far.
static KEYS: std::sync::RwLock<BTreeMap<String, String>> = std::sync::RwLock::new(BTreeMap::new());

pub fn renamed(keys: HashMap<String, String>) {
    if !keys.is_empty() {
        KEYS.write().unwrap_or_else(|e| e.into_inner()).extend(keys);
    }
}

/// What was collected when (unix seconds), by map and pin. A cave's map has the world's own pins, by the very same keys
/// (all 616 of the site's twelve, 26 Dec 2026: a key says what it is and where in the world): one marked on either is
/// marked on both, whichever it is written under.
#[derive(Default)]
pub struct Done {
    file: PathBuf,
    worlds: BTreeMap<String, BTreeMap<String, u64>>,
    /// With the checklist synced, it is what counts for the pins that are on it (sync.rs).
    pub site: crate::sync::Site,
    /// Pathfinders with this many rematches or more are never done (Settings::rematches_from). What was marked of them
    /// is kept, on the checklist too, and counts again once this lets it.
    pub rematches_from: u8,
    /// The file is there and couldn't be read: nothing is written over it until it could (`read_again`).
    unread: bool,
    /// Marked while the site had no id for it, by world: goes to the checklist once it has (`Route::has_id_now`). None: not read yet.
    bare: Option<BTreeMap<String, BTreeSet<String>>>,
    /// Since when a mark on what comes back nobody knows when counts (unix seconds): the first start of a version that keeps
    /// it so (0.5.22). Before, it was back after a minute, and a mark made then says nothing.
    from: u64,
}

/// See `Done::from`: kept beside the marks, written once.
fn first_start(done: &Path) -> u64 {
    let file = done.with_extension("unsure-from.txt");
    let anew = || { let at = now(); let _ = std::fs::write(&file, at.to_string()); at };
    match std::fs::read_to_string(&file) {
        // (one in the future: the PC's clock was ahead then)
        Ok(t) => t.trim().parse::<u64>().ok().map_or(0, |at| if at > now() { anew() } else { at }),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => anew(),
        Err(_) => 0,
    }
}

/// When the server's next day, or week, begins after `at` (unix seconds): at 04:00 by its clock (`ahead` hours of UTC), a week
/// on a Monday. (The game's getDayRefreshTime and getWeekRefreshDayOfWeek, 26 Dec 2026.)
fn next_turn(at: u64, week: bool, ahead: i64) -> u64 {
    let off = (ahead - 4) * 3600;
    let day = (at as i64 + off).div_euclid(86_400);
    // (day 0, 1 Jan 1970, was a Thursday)
    let next = if week { day + 7 - (day + 3).rem_euclid(7) } else { day + 1 };
    (next * 86_400 - off).max(0) as u64
}

impl Done {
    pub fn open(file: PathBuf) -> Done {
        let from = first_start(&file);
        let mut done = Done { from, file, worlds: BTreeMap::new(), site: crate::sync::Site::default(), rematches_from: u8::MAX, unread: true, bare: None };
        // (a virus scanner or a backup may have it for a moment)
        for _ in 0..10 {
            if done.read_again() {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        done
    }

    /// Reads the file if that couldn't be done yet; what was marked since is on top of it. Whether it is read. Without a file
    /// nothing was ever marked; one that can't be read, for whatever reason, is no such thing.
    pub fn read_again(&mut self) -> bool {
        if !self.unread {
            return true;
        }
        let was: BTreeMap<String, BTreeMap<String, u64>> = match std::fs::read_to_string(&self.file) {
            Ok(t) => match serde_json::from_str(&t) {
                Ok(w) => w,
                // no such list: kept aside, never written over
                Err(_) if std::fs::rename(&self.file, self.file.with_extension("unreadable.json")).is_ok() => BTreeMap::new(),
                Err(_) => return false,
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => BTreeMap::new(),
            Err(_) => return false,
        };
        for (map, keys) in std::mem::replace(&mut self.worlds, was) {
            self.worlds.entry(map).or_default().extend(keys);
        }
        self.unread = false;
        true
    }

    /// See `bare`. The first time: the marks of loose things (the site's "item:" and "source:pick_up" pins), which had no id until 26 Dec
    /// 2026. (Pots, stumps and shell chests always had one: not on the checklist, they were taken off there.)
    fn bare(&mut self) -> &mut BTreeMap<String, BTreeSet<String>> {
        let file = self.file.with_extension("no-id.json");
        let worlds = &self.worlds;
        self.bare.get_or_insert_with(|| std::fs::read_to_string(file).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_else(|| {
            let mut all: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
            for (map, keys) in worlds {
                let loose = keys.keys().filter(|k| k.starts_with("item:") || k.starts_with("source:pick_up@"));
                all.entry(world_of(map).into()).or_default().extend(loose.cloned());
            }
            all
        }))
    }

    fn keep_bare(&mut self) {
        let text = serde_json::to_string(self.bare()).unwrap_or_default();
        let (file, tmp) = (self.file.with_extension("no-id.json"), self.file.with_extension("no-id.tmp"));
        let _ = std::fs::write(&tmp, text).and_then(|()| std::fs::rename(&tmp, &file));
    }

    /// Marks under a key of before go under the one of now. Whether there were any.
    fn rename(&mut self) -> bool {
        let keys = KEYS.read().unwrap_or_else(|e| e.into_inner());
        let mut any = false;
        for of in self.worlds.values_mut() {
            for (was, now) in keys.iter() {
                if let Some(at) = of.remove(was) {
                    let e = of.entry(now.clone()).or_insert(at);
                    *e = at.max(*e);
                    any = true;
                }
            }
        }
        any
    }

    /// What was marked on any map of this one's world.
    fn kin(&self, map: &str) -> Vec<&BTreeMap<String, u64>> {
        self.worlds.iter().filter(|w| world_of(w.0) == world_of(map)).map(|w| w.1).collect()
    }

    /// Not marked any more, on whichever map of this one's world it was: which of them, and when it had been.
    fn unmark(&mut self, map: &str, key: &str) -> Vec<Was> {
        self.worlds.iter_mut().filter(|w| world_of(w.0) == world_of(map)).filter_map(|(id, w)| Some((id.clone(), key.to_string(), Some(w.remove(key)?)))).collect()
    }

    fn save(&mut self) -> Result<(), String> {
        if !self.read_again() {
            return Err("what you collected can't be read just now, so it isn't saved either: another program may be using done.json".into());
        }
        let tmp = self.file.with_extension("tmp");
        let text = serde_json::to_string(&self.worlds).map_err(|e| e.to_string())?;
        std::fs::write(&tmp, text).and_then(|()| std::fs::rename(&tmp, &self.file)).map_err(|e| format!("what you collected couldn't be saved: {e}"))
    }

    /// What is marked here, on any map of this one's world, of the pins that are on the checklist, by their ids there. None
    /// while that couldn't be read.
    pub fn checked(&self, world: &World) -> Option<Vec<String>> {
        let kin = self.kin(world.region.id);
        let ids = world.pins.iter().filter(|p| kin.iter().any(|w| w.contains_key(&p.key))).filter_map(|p| p.check.clone()).collect::<Vec<_>>();
        (!self.unread).then_some(ids)
    }

    /// The pins marked on this PC, for good, that the synced checklist doesn't have: their keys here and ids there.
    pub fn only_here(&self, world: &World) -> Vec<(String, String)> {
        // (the checklist first: it is the cheaper to ask, once a second for every pin; none while it isn't synced)
        if self.site.marked("").is_none() {
            return vec![];
        }
        let kin = self.kin(world.region.id);
        world.pins.iter().filter_map(|p| Some((p, p.check.as_ref()?))).filter(|(p, id)| self.site.marked(id) == Some(false) && !p.stays() && !p.respawns() && kin.iter().any(|w| w.contains_key(&p.key)))
            .map(|(p, id)| (p.key.clone(), id.clone())).collect()
    }

    /// Whether this pin can be done at all.
    pub fn can(&self, pin: &Pin) -> bool {
        !pin.stays() && pin.rematch < self.rematches_from
    }

    /// The pins of a world that are collected and not back yet, or whose twin is (World::twins).
    pub fn all_in(&self, world: &World, now: u64) -> HashSet<usize> {
        let mut all: HashSet<usize> = {
            let kin = self.kin(world.region.id);
            (0..world.pins.len()).filter(|&i| self.is_by(&kin, &world.pins[i], now)).collect()
        };
        let too: Vec<usize> = world.twins.iter().filter(|(a, _)| all.contains(a)).map(|(_, b)| *b).collect();
        all.extend(too);
        all
    }

    /// How many seconds ago a pin was marked, while it is; as long as can be where only the checklist says so.
    pub fn since(&self, world: &str, pin: &Pin, now: u64) -> Option<u64> {
        self.is(world, pin, now).then(|| self.kin(world).iter().filter_map(|w| w.get(&pin.key)).max().map_or(now, |at| now.saturating_sub(*at)))
    }

    /// Whether this pin is collected and not back yet.
    pub fn is(&self, world: &str, pin: &Pin, now: u64) -> bool {
        self.is_by(&self.kin(world), pin, now)
    }

    fn is_by(&self, kin: &[&BTreeMap<String, u64>], pin: &Pin, now: u64) -> bool {
        // (one marked before 0.5.10 isn't any more)
        if !self.can(pin) {
            return false;
        }
        if let Some(marked) = pin.check.as_deref().and_then(|id| self.site.marked(id)) {
            return marked;
        }
        kin.iter().filter_map(|w| w.get(&pin.key)).max().is_some_and(|&at| match pin.respawn {
            None => true,
            Some(s @ (DAILY | WEEKLY)) => now < next_turn(at, s == WEEKLY, crate::party::ahead()),
            Some(UNSURE | PLAIN) if pin.when.is_empty() => at >= self.from,
            // (an event that opens again: there anew with each of its times)
            Some(UNSURE | PLAIN) => !pin.when.iter().any(|w| u64::try_from(w.0).is_ok_and(|from| at < from && from <= now)),
            Some(s) => now < at + u64::from(s),
        })
    }
}

/// What the drawing and the page show of the route.
#[derive(Clone, Default, PartialEq)]
pub struct Shown {
    /// The map these are for (its id): the pins' numbers below are its pins'.
    pub map: &'static str,
    /// The way over the ground to the target, the target last (ground.rs); empty: a straight line.
    pub path: Vec<P2>,
    /// The target first, then the stops after it: places on the art.
    pub stops: Vec<P2>,
    pub name: String,
    /// Without a route: what the player is at, for its name under the map.
    pub at: Option<(P2, String)>,
    /// The line under that: what marks it (Settings::hint). `room`: kept for it, so that the map stays put as it comes.
    pub hint: String,
    pub room: bool,
    /// How high the target lies, and whether that is below the ground there (ground.rs).
    pub height: Option<f32>,
    pub below: bool,
    /// How high the player is (height.rs), when that is known.
    pub me: Option<f32>,
    /// Where the target lies for the player (height.rs mark): 0 can be walked to, 1 above, -1 below.
    pub level: i8,
    /// The same for every pin, and its version (it goes up whenever they change).
    pub marks: std::sync::Arc<Vec<i8>>,
    pub marks_version: u64,
    /// Pins collected (or done) and not back yet: those not hidden get a tick.
    pub done: std::sync::Arc<HashSet<usize>>,
    pub left: usize,
    pub all: usize,
    /// Goes up whenever the pins to draw change.
    pub version: u64,
    /// Pins not to draw: collected ones.
    pub hidden: std::sync::Arc<HashSet<usize>>,
    /// The same of the worlds beside this one on the game's full map: the map's id, its done pins, and those hidden.
    pub beside: Vec<Beside>,
}

/// A world's id, its done pins, and those of them not to draw.
pub type Beside = (&'static str, std::sync::Arc<HashSet<usize>>, std::sync::Arc<HashSet<usize>>);

/// A pin's mark as it was before: on which map (a cave's, or its world's), the pin's key, and when it had been marked.
type Was = (String, String, Option<u64>);

/// What was marked at one go: the map's id, what the pins' marks were before, their checklist ids, and whether as
/// collected or as not.
type Mark = (&'static str, Vec<Was>, Vec<String>, bool);

pub struct Route {
    pub done: Done,
    pub error: Option<String>,
    world: &'static str,
    kinds: HashSet<String>,
    target: Option<usize>,
    /// The target's key, and which reading of the map the numbers here are of: read anew (an event's pins come or go, the site
    /// brings new lists) its pins have other numbers.
    aim: String,
    read: (usize, usize),
    stops: Vec<usize>,
    skipped: HashMap<String, Instant>,
    /// The last ones marked, to take back.
    marked: Vec<Mark>,
    /// The character those were made for.
    of: Option<String>,
    hidden: std::sync::Arc<HashSet<usize>>,
    version: u64,
    looked: Option<Instant>,
    /// Goes up with every mark made or taken back, in whichever world.
    changes: u64,
}

impl Route {
    pub fn new(done: Done) -> Route {
        Route { done, error: None, world: "", kinds: HashSet::new(), target: None, aim: String::new(), read: (0, 0), stops: vec![], skipped: HashMap::new(), marked: vec![], of: None,
            hidden: std::sync::Arc::default(), version: 0, looked: None, changes: 0 }
    }

    /// Which Pathfinders are never done (Settings::rematches_from): looked at anew when that changed.
    pub fn rematches(&mut self, from: u8) {
        if self.done.rematches_from != from {
            self.done.rematches_from = from;
            self.again();
        }
    }

    pub fn changes(&self) -> u64 {
        self.changes
    }

    fn again(&mut self) {
        self.changes += 1;
        (self.target, self.looked) = (None, None);
        self.stops.clear();
    }

    /// The route as it stands with the player at `at`; `kinds`: what is collected (none: no route).
    pub fn step(&mut self, world: &World, at: Option<P2>, kinds: &[String], marks: &std::sync::Arc<Vec<i8>>) -> Shown {
        if self.world != world.region.id || self.kinds.len() != kinds.len() || !kinds.iter().all(|k| self.kinds.contains(k)) {
            (self.world, self.kinds) = (world.region.id, kinds.iter().cloned().collect());
            self.again();
        }
        let read = (world.pins.as_ptr() as usize, world.pins.len());
        if self.read != read || self.target.is_some_and(|t| world.pins.get(t).is_none_or(|p| p.key != self.aim)) {
            self.read = read;
            self.looked = None;
            // (the same thing by its new number, where it is still there; the way on from it is worked out at the next stop)
            self.stops.clear();
            self.target = self.target.and_then(|_| world.pins.iter().position(|p| p.key == self.aim));
            self.stops.extend(self.target);
            self.version += 1;
        }
        // things come back with time: looked at every two seconds
        if self.looked.is_none_or(|t| t.elapsed() > Duration::from_secs(2)) {
            self.looked = Some(Instant::now());
            if self.done.unread && self.done.read_again() {
                self.error = self.done.save().err();
                self.changes += 1;
            }
            if self.done.rename() {
                self.error = self.done.save().err();
                self.changes += 1;
            }
            let now = now();
            let hidden = self.done.all_in(world, now);
            if hidden != *self.hidden {
                self.hidden = std::sync::Arc::new(hidden);
                self.version += 1;
            }
            self.skipped.retain(|_, t| t.elapsed() < SKIPPED);
            if self.target.is_some_and(|t| self.hidden.contains(&t)) {
                self.target = None;
            }
        }
        // (asked of the kinds, not of each of ten thousand pins: this runs ten times a second)
        let wanted: Vec<bool> = world.kinds.iter().map(|k| self.kinds.contains(&k.id)).collect();
        let any = wanted.contains(&true);
        let all: Vec<usize> = (0..if any { world.pins.len() } else { 0 }).filter(|i| wanted[world.pins[*i].kind]).filter(|i| self.done.can(&world.pins[*i])).collect();
        let left: Vec<usize> = all.iter().copied().filter(|i| !self.hidden.contains(i)).collect();
        if self.target.is_none()
            && let Some(at) = at
        {
            let mut open: Vec<usize> = left.iter().copied().filter(|&i| !self.skipped.contains_key(&world.pins[i].key)).collect();
            if open.is_empty() && !left.is_empty() {
                self.skipped.clear(); // only skipped ones are left: they are offered again
                open.clone_from(&left);
            }
            // where the player can walk to first (height.rs): a pin right above or below is a long way round
            {
                let level: Vec<usize> = open.iter().copied().filter(|&i| marks.get(i).is_none_or(|m| *m == 0)).collect();
                if !level.is_empty() {
                    open = level;
                }
            }
            self.stops = order(at, &open.iter().map(|&i| (i, place(&world.pins[i]))).collect::<Vec<_>>());
            self.target = self.stops.first().copied();
            self.aim = self.target.map_or(String::new(), |t| world.pins[t].key.clone());
            self.version += 1;
        }
        Shown {
            map: world.region.id,
            path: vec![],
            at: None,
            hint: String::new(),
            room: false,
            height: self.target.and_then(|t| world.pins[t].height),
            below: false,
            me: None,
            done: self.hidden.clone(),
            level: self.target.and_then(|t| marks.get(t).copied()).unwrap_or(0),
            marks: marks.clone(),
            marks_version: 0,
            stops: if self.target.is_some() { self.stops.iter().take(SHOWN).map(|&i| place(&world.pins[i])).collect() } else { vec![] },
            name: self.target.map_or(String::new(), |t| world.kinds[world.pins[t].kind].name.clone()),
            left: left.len(), all: all.len(), version: self.version, hidden: self.hidden.clone(), beside: vec![],
        }
    }

    /// The target is collected: kept, and on to the next.
    pub fn collect(&mut self, world: &World) {
        let Some(t) = self.target(world) else { return };
        self.mark(world, t, true);
    }

    pub fn target(&self, world: &World) -> Option<usize> {
        self.target.filter(|t| self.world == world.region.id && world.pins.get(*t).is_some_and(|p| p.key == self.aim))
    }

    /// The pins done in any world.
    pub fn done_in(&self, world: &World) -> HashSet<usize> {
        self.done.all_in(world, now())
    }

    /// Whether a pin is marked collected (or done) and not back yet.
    pub fn is_marked(&self, world: &World, i: usize) -> bool {
        let is = |i: &usize| world.pins.get(*i).is_some_and(|p| self.done.is(world.region.id, p, now()));
        is(&i) || world.twins.get(&i).is_some_and(is)
    }

    /// A pin marked collected (or done), or not any more, by the player's own word (the map's right-click menu, a
    /// checkmark the game shows): kept, on the checklist too, and undone by Undo like the rest.
    pub fn mark(&mut self, world: &World, t: usize, on: bool) {
        self.mark_all(world, &[t], on);
    }

    /// The same for several at once: one save, and one Undo.
    pub fn mark_all(&mut self, world: &World, these: &[usize], on: bool) {
        let these: Vec<usize> = these.iter().copied().filter(|t| world.pins.get(*t).is_some_and(|p| self.done.can(p))).collect();
        if these.is_empty() {
            return;
        }
        let here = world.region.id;
        // a Lumin puzzle and its Amber are one find
        let mut ids: Vec<String> = these.iter().filter_map(|t| world.pins[*t].check.as_ref()).flat_map(|id| std::iter::once(id).chain(world.links.get(id).into_iter().flatten())).cloned().collect();
        let mut had = HashSet::new();
        ids.retain(|id| had.insert(id.clone()));
        let keys: Vec<String> = world.pins.iter().enumerate().filter(|(i, p)| these.contains(i) || p.check.as_ref().is_some_and(|c| ids.contains(c))).map(|(_, p)| p.key.clone()).collect();
        let before = keys.into_iter().flat_map(|k| {
            if !on {
                return self.done.unmark(here, &k);
            }
            let was = self.done.worlds.entry(here.into()).or_default().insert(k.clone(), now());
            vec![(here.to_string(), k, was)]
        }).collect();
        let bare: Vec<String> = these.iter().map(|t| &world.pins[*t]).filter(|p| on && p.layer == "items" && p.check.is_none() && !p.respawns()).map(|p| p.key.clone()).collect();
        if !bare.is_empty() && !self.done.unread {
            self.done.bare().entry(world_of(here).into()).or_default().extend(bare);
            self.done.keep_bare();
        }
        self.done.site.change(&ids, on);
        self.marked.push((here, before, ids, on));
        if self.marked.len() > 50 {
            self.marked.remove(0);
        }
        self.error = self.done.save().err();
        self.again();
    }

    /// Not this one now: the next, and this one again in ten minutes.
    pub fn skip(&mut self, world: &World) {
        if let Some(t) = self.target(world) {
            self.skipped.insert(world.pins[t].key.clone(), Instant::now());
            self.again();
        }
    }

    /// The last one marked wasn't: it is the target again (the nearest then, where the player stands). Which it was: the
    /// map's id, and the pins' keys.
    pub fn undo(&mut self) -> Option<(&'static str, Vec<String>)> {
        let last = self.marked.pop()?;
        let which = (last.0, last.1.iter().map(|b| b.1.clone()).collect());
        self.restore(last);
        Some(which)
    }

    /// Pins marked for a pickup that was none, as if they had never been: whatever was marked since stays, and Undo knows
    /// nothing of it. (Marked as not collected, they would be marked again by the player's next Undo.)
    pub fn take_back(&mut self, world: &World, these: &[usize]) {
        for key in these.iter().filter_map(|i| world.pins.get(*i)).map(|p| &p.key) {
            if let Some(n) = self.marked.iter().rposition(|m| world_of(m.0) == world_of(world.region.id) && m.3 && m.1.iter().any(|b| b.1 == *key)) {
                // only it, with what is one find with it: the rest of what was marked at one go stays, and so does its Undo
                let (map, before, ids, on) = self.marked.remove(n);
                let own = world.pins.iter().find(|p| p.key == *key).and_then(|p| p.check.as_ref());
                let one: Vec<&String> = own.into_iter().chain(own.and_then(|id| world.links.get(id)).into_iter().flatten()).collect();
                let of = |k: &str| k == key || world.pins.iter().any(|p| p.key == k && p.check.as_ref().is_some_and(|id| one.contains(&id)));
                let (mine, rest): (Vec<Was>, Vec<Was>) = before.into_iter().partition(|b| of(&b.1));
                let (my_ids, other_ids): (Vec<String>, Vec<String>) = ids.into_iter().partition(|id| one.contains(&id));
                if !rest.is_empty() {
                    self.marked.insert(n, (map, rest, other_ids, on));
                }
                self.restore((map, mine, my_ids, on));
            }
        }
    }

    fn restore(&mut self, (_, before, ids, on): Mark) {
        for (map, key, was) in before {
            let of = self.done.worlds.entry(map).or_default();
            match was {
                Some(t) => of.insert(key, t),
                None => of.remove(&key),
            };
        }
        self.done.site.change(&ids, !on);
        self.error = self.done.save().err();
        self.again();
    }

    /// Whether a pin was marked, a while ago, that comes back nobody knows when, or with the server's day or week.
    pub fn is_away(&self, world: &World, i: usize) -> bool {
        let p = &world.pins[i];
        (p.respawns() && p.seconds().is_none()) && self.done.since(world.region.id, p, now()).is_some_and(|s| s >= SETTLED)
    }

    /// How many seconds ago a pin was marked, while it is.
    pub fn marked_ago(&self, world: &World, i: usize) -> Option<u64> {
        self.done.since(world.region.id, &world.pins[i], now())
    }

    /// These are there again: seen by the player. (Nothing of it for Undo.)
    pub fn back(&mut self, world: &World, these: &[usize]) {
        for i in these {
            self.done.unmark(world.region.id, &world.pins[*i].key);
        }
        if !these.is_empty() {
            self.error = self.done.save().err();
            self.again();
        }
    }

    /// Pins on the route that were picked up and will be there again: what `reset` brings back now.
    pub fn away(&self, world: &World) -> usize {
        let (kin, now) = (self.done.kin(world.region.id), now());
        world.pins.iter().filter(|p| p.respawns() && self.kinds.contains(&world.kinds[p.kind].id) && self.done.is_by(&kin, p, now)).count()
    }

    /// Starts over with what respawns of what is on the route in this world: none of it counts as collected any more.
    /// What is found once stays done.
    pub fn reset(&mut self, world: &World) {
        let mut ids = vec![];
        for p in world.pins.iter().filter(|p| p.respawns() && self.kinds.contains(&world.kinds[p.kind].id)) {
            self.done.unmark(world.region.id, &p.key);
            ids.extend(p.check.iter().filter(|id| self.done.site.marked(id) == Some(true)).cloned());
        }
        self.done.site.change(&ids, false);
        self.marked.clear();
        self.error = self.done.save().err();
        self.skipped.clear();
        self.again();
    }

    /// The whole checklist cleared, in every world, and on the site for the character played while it is synced. What
    /// it was is kept beside it (`.before-reset.json`), should it have been a mistake; without that nothing is cleared.
    pub fn reset_all(&mut self) {
        if !self.done.read_again() {
            self.error = Some("the checklist couldn't be reset: done.json can't be read just now".into());
            return;
        }
        let ids = self.done.site.all();
        let was = serde_json::json!({ "worlds": self.done.worlds, "site": ids }).to_string();
        if let Err(e) = std::fs::write(self.done.file.with_extension("before-reset.json"), was) {
            self.error = Some(format!("the checklist couldn't be reset: {e}"));
            return;
        }
        self.done.worlds.clear();
        self.done.bare().clear();
        self.done.keep_bare();
        self.done.site.reset();
        self.marked.clear();
        self.error = self.done.save().err();
        self.skipped.clear();
        self.again();
    }

    /// What only this PC has marked in this world (`Done::only_here`): put on the checklist too, or let go here.
    pub fn settle(&mut self, world: &World, add: bool) {
        let (keys, ids): (Vec<String>, Vec<String>) = self.done.only_here(world).into_iter().unzip();
        if add {
            self.done.site.change(&ids, true);
        } else {
            keys.iter().for_each(|k| { self.done.unmark(world.region.id, k); });
            self.error = self.done.save().err();
        }
        self.marked.clear();
        self.again();
    }

    /// What was marked while the site had no id for it, and has one now: put on the checklist, once. (Only for the character the
    /// marks here are of, `Sync::own`.) How many.
    pub fn has_id_now(&mut self, world: &World) -> usize {
        if self.done.unread || self.done.site.marked("").is_none() {
            return 0;
        }
        let of = world_of(world.region.id);
        let first = self.done.bare.is_none();
        let bare = self.done.bare().get(of).cloned().unwrap_or_default();
        let with: Vec<&Pin> = if bare.is_empty() { vec![] } else { world.pins.iter().filter(|p| p.check.is_some() && bare.contains(&p.key)).collect() };
        let ids: Vec<String> = {
            let kin = self.done.kin(world.region.id);
            with.iter().filter(|p| kin.iter().any(|w| w.contains_key(&p.key))).filter_map(|p| p.check.clone()).filter(|id| self.done.site.marked(id) == Some(false)).collect()
        };
        if first || !with.is_empty() {
            if let Some(left) = self.done.bare().get_mut(of) {
                with.iter().for_each(|p| { left.remove(&p.key); });
            }
            self.done.keep_bare();
        }
        if !ids.is_empty() {
            self.done.site.change(&ids, true);
            self.again();
        }
        ids.len()
    }

    /// The character marks go to now: nothing marked for another is undone on this one's checklist.
    pub fn played(&mut self, who: Option<&str>) {
        if self.of.as_deref() != who {
            if self.of.is_some() {
                self.marked.clear();
            }
            self.of = who.map(str::to_string);
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.marked.is_empty()
    }
}

fn place(p: &Pin) -> P2 {
    (f64::from(p.x), f64::from(p.y))
}

fn far(a: P2, b: P2) -> f64 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

/// A short way through the nearest of these from where the player stands: each time the nearest next, then every stretch
/// that is shorter walked the other way round is turned (2-opt) and every stop moved where it costs least, so nothing close by is left behind for later.
fn order(from: P2, all: &[(usize, P2)]) -> Vec<usize> {
    let mut near: Vec<(usize, P2)> = all.to_vec();
    near.sort_by(|a, b| far(from, a.1).total_cmp(&far(from, b.1)).then(a.0.cmp(&b.0)));
    near.truncate(AHEAD);
    let mut way: Vec<(usize, P2)> = Vec::with_capacity(near.len());
    let mut at = from;
    while !near.is_empty() {
        let i = (0..near.len()).min_by(|&a, &b| far(at, near[a].1).total_cmp(&far(at, near[b].1))).unwrap();
        at = near[i].1;
        way.push(near.remove(i));
    }
    let spot = |way: &[(usize, P2)], i: usize| if i == 0 { from } else { way[i - 1].1 };
    for _ in 0..20 {
        let mut better = false;
        for i in 0..way.len() {
            for j in i + 1..way.len() {
                let (a, b, c) = (spot(&way, i), way[i].1, way[j].1);
                let d = way.get(j + 1).map(|d| d.1);
                let now = far(a, b) + d.map_or(0.0, |d| far(c, d));
                let turned = far(a, c) + d.map_or(0.0, |d| far(b, d));
                if turned + 1e-6 < now {
                    way[i..=j].reverse();
                    better = true;
                }
            }
        }
        // and every stop put where it makes the way shortest
        for i in 0..way.len() {
            let stop = way.remove(i);
            let cost = |way: &[(usize, P2)], k: usize| {
                let (a, d) = (spot(way, k), way.get(k).map(|d| d.1));
                far(a, stop.1) + d.map_or(0.0, |d| far(stop.1, d) - far(a, d))
            };
            let here = cost(&way, i);
            let (k, best) = (0..=way.len()).map(|k| (k, cost(&way, k))).min_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
            let k = if best + 1e-6 < here { k } else { i };
            better |= k != i;
            way.insert(k, stop);
        }
        if !better {
            break;
        }
    }
    way.into_iter().map(|w| w.0).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::{Kind, REGIONS};

    fn world() -> World {
        let kind = |id: &str| Kind { id: id.into(), name: id.to_uppercase(), layer: "items".into() };
        let pin = |x: f32, kind: usize, respawn: Option<u32>| Pin { x, y: 0.0, layer: "items".into(), icon: 0, kind, key: format!("k{x}"), respawn, check: respawn.is_none().then(|| format!("pin:w:{x}:collected")), height: None, badge: None, rematch: 0, when: vec![] };
        World::of(&REGIONS[0], vec![pin(10.0, 0, None), pin(20.0, 0, Some(900)), pin(-15.0, 0, None), pin(5.0, 1, None)], vec![kind("egg"), kind("daisy")])
    }

    /// A plant taken in a cave is marked on the world's own map too, and the other way round, with a file as it was kept
    /// before; back in time, taken back, undone, unmarked and reset on both. What only looks alike isn't.
    #[test]
    fn a_cave_and_its_world_are_marked_together() {
        let cave: &'static crate::world::Region = Box::leak(Box::new(crate::world::Region { scene: 3_000_001, id: "map-3000-layer-2-level--1-variant-0", name: "Cave", ground: "", ..REGIONS[0] }));
        let kinds = vec!["egg".to_string(), "daisy".to_string()];
        let (top, mut below) = (world(), world());
        below.region = cave;
        below.pins.truncate(3);
        // (right below the daisy, and another thing: its key says so)
        below.pins.push(Pin { key: "k20.1".into(), ..top.pins[1].clone() });
        let (mut r, file) = route("cave");
        std::fs::write(&file, format!(r#"{{"map-3000-layer-2-level--1-variant-0":{{"k20":{}}},"whisperwake-isles":{{"k10":5,"k-15":5}}}}"#, now() - 100)).unwrap();
        r.done = Done::open(file.clone());
        let is = |r: &Route, on: &World| { let mut d: Vec<usize> = r.done_in(on).into_iter().collect(); d.sort_unstable(); d };
        assert_eq!((is(&r, &top), is(&r, &below)), (vec![1], vec![1]), "as the file was before; another world's marks are its own");
        assert_eq!((r.done.since(top.region.id, &top.pins[1], now()).map(|s| s / 50), r.is_marked(&top, 1)), (Some(2), true));
        let s = r.step(&top, Some((0.0, 0.0)), &kinds, &Default::default());
        assert_eq!((s.all, s.left, s.stops.len()), (4, 3, 3), "counted once, and no stop of the route");
        // it comes back on both
        assert!(!r.done.is(top.region.id, &top.pins[1], now() + 900) && !r.done.is(cave.id, &below.pins[1], now() + 900));
        // unmarked on the world's map, though it was marked in the cave; Undo brings that back as it was
        r.mark(&top, 1, false);
        assert_eq!((is(&r, &top), is(&r, &below)), (vec![], vec![]));
        assert_eq!(r.undo(), Some((top.region.id, vec!["k20".to_string()])));
        assert_eq!((is(&r, &top), is(&r, &below)), (vec![1], vec![1]));
        r.mark(&below, 1, false);
        // marked in the cave, its prompt back when the player is outside: taken back on both
        r.mark(&below, 1, true);
        r.take_back(&top, &[1]);
        assert_eq!((is(&r, &top), is(&r, &below)), (vec![], vec![]));
        // an egg marked outside, undone
        r.mark(&top, 0, true);
        assert_eq!((is(&r, &top), is(&r, &below)), (vec![0], vec![0]));
        r.undo();
        assert_eq!((is(&r, &top), is(&r, &below)), (vec![], vec![]));
        // marked on each at another time, and reset on one
        r.mark(&top, 1, true);
        r.done.worlds.entry(cave.id.into()).or_default().insert("k20".into(), now() - 50);
        r.step(&below, None, &kinds, &Default::default());
        assert_eq!(r.away(&below), 1);
        r.reset(&below);
        assert_eq!((is(&r, &top), is(&r, &below)), (vec![], vec![]));
        assert_eq!(is(&{ let mut o = route("cave2").0; o.done = Done::open(file); o }, &top), Vec::<usize>::new(), "kept so");
    }

    /// An egg marked in a cave with nobody signed in goes up with the world's map too, and where it didn't, the page says so.
    #[test]
    fn what_a_cave_has_marked_goes_to_the_checklist() {
        let (w, (mut r, file)) = (world(), route("caveup"));
        r.done.worlds.entry("map-3000-layer-2-level--1-variant-0".into()).or_default().extend([("k10".to_string(), 5), ("k20".into(), 5)]);
        r.done.worlds.entry("astra".into()).or_default().insert("k5".into(), 5);
        assert_eq!(r.done.checked(&w).unwrap(), ["pin:w:10:collected"]);
        assert!(r.done.only_here(&w).is_empty());
        r.done.site.test_state("c", &[]);
        assert_eq!(r.done.only_here(&w), [("k10".to_string(), "pin:w:10:collected".to_string())]);
        r.settle(&w, false);
        assert!(r.done.only_here(&w).is_empty());
        let _ = std::fs::remove_file(file);
    }

    /// Another character is played: what was marked for the first isn't undone on their checklist.
    #[test]
    fn undo_is_for_the_character_it_was_marked_for() {
        let (w, (mut r, file)) = (world(), route("who"));
        r.played(None);
        r.mark(&w, 0, true);
        r.played(Some("a"));
        assert!(r.can_undo(), "the first one known");
        r.played(Some("a"));
        assert!(r.can_undo());
        r.played(Some("b"));
        assert!(!r.can_undo() && r.undo().is_none() && r.is_marked(&w, 0));
        let _ = std::fs::remove_file(file);
    }

    /// Marked in a cave under the key its map had: marked under the one of now, on both maps.
    #[test]
    fn a_mark_goes_along_with_its_key() {
        let (w, (mut r, file)) = (world(), route("renamed"));
        renamed([("old-k10".to_string(), "k10".to_string())].into());
        r.done.worlds.entry("map-3000-layer-2-level--1-variant-0".into()).or_default().insert("old-k10".into(), now() - 9);
        assert!(!r.is_marked(&w, 0));
        r.step(&w, None, &[], &Default::default());
        assert!(r.is_marked(&w, 0));
        assert!(Done::open(file.clone()).is(w.region.id, &w.pins[0], now()));
        let _ = std::fs::remove_file(file);
    }

    /// A bottle marked before the site had an id for it: on the checklist once it has, and only then; not again after it was
    /// taken off there. Those marked before this was kept (0.5.21's test versions) the same.
    #[test]
    fn a_mark_from_before_its_id_goes_up_once() {
        let (mut w, (mut r, file)) = (world(), route("bare"));
        let _ = std::fs::remove_file(file.with_extension("no-id.json"));
        w.pins[0] = Pin { key: "item:400026@A".into(), respawn: Some(crate::world::NEVER), check: None, ..w.pins[0].clone() };
        w.pins[3] = Pin { key: "source:shell_chest@C".into(), respawn: Some(crate::world::NEVER), check: Some("shell".into()), ..w.pins[3].clone() };
        w.pins[2] = Pin { key: "source:pick_up@B".into(), respawn: Some(crate::world::NEVER), check: None, ..w.pins[2].clone() };
        r.done.worlds.entry(w.region.id.into()).or_default().extend([("source:pick_up@B".to_string(), 5), ("source:shell_chest@C".into(), 5)]);
        r.mark(&w, 0, true);
        r.done.site.test_state("c", &[]);
        assert_eq!((r.has_id_now(&w), r.done.site.test_changes().len()), (0, 0));
        // started again, and the site's new lists are there
        let mut r = Route::new(Done::open(file.clone()));
        assert_eq!(r.has_id_now(&w), 0, "not synced: it waits");
        r.done.worlds.entry(w.region.id.into()).or_default().extend([("source:pick_up@B".to_string(), 5), ("k5".into(), 5)]);
        r.done.site.test_state("c", &[]);
        (w.pins[0].check, w.pins[2].check) = (Some("bottle".into()), Some("page".into()));
        assert_eq!(r.has_id_now(&w), 2);
        assert_eq!(r.done.site.test_changes(), [(vec!["bottle".to_string(), "page".into()], true)], "the shell chest is off on the site, and stays off");
        r.done.site.test_state("c", &[]);
        assert_eq!(r.has_id_now(&w), 0);
        let _ = (std::fs::remove_file(file.with_extension("no-id.json")), std::fs::remove_file(file));
    }

    /// Marked on the map (right-click): gone at once, on the checklist, and Undo puts it back; marked as not done, back.
    #[test]
    fn marked_from_the_map() {
        let (w, kinds) = (world(), vec!["egg".to_string()]);
        let (mut r, file) = route("marked");
        r.done.site.test_state("c", &[]);
        r.step(&w, Some((0.0, 0.0)), &kinds, &Default::default());
        r.mark(&w, 0, true);
        let s = r.step(&w, Some((0.0, 0.0)), &kinds, &Default::default());
        assert!(s.hidden.contains(&0) && s.left == 2);
        assert_eq!(r.done.site.test_changes(), [(vec!["pin:w:10:collected".to_string()], true)]);
        r.mark(&w, 0, false);
        assert!(!r.step(&w, Some((0.0, 0.0)), &kinds, &Default::default()).hidden.contains(&0));
        assert_eq!(r.done.site.test_changes(), [(vec!["pin:w:10:collected".to_string()], false)]);
        r.undo();
        assert!(r.step(&w, Some((0.0, 0.0)), &kinds, &Default::default()).hidden.contains(&0), "undoing the unmark marks it again");
        assert_eq!(r.done.site.test_changes(), [(vec!["pin:w:10:collected".to_string()], true)]);
        let _ = std::fs::remove_file(file);
    }

    /// Marked for a pickup that was none: as it was before, on the checklist too, while what was marked since stays; and
    /// Undo is for the player's own marks as if it had never been.
    #[test]
    fn a_mark_taken_back_leaves_undo_alone() {
        let w = world();
        let (mut r, file) = route("taken-back");
        r.done.site.test_state("c", &[]);
        r.mark(&w, 0, true);
        r.mark(&w, 1, true);
        r.mark(&w, 2, true);
        r.done.site.test_changes();
        r.take_back(&w, &[1, 2]);
        assert_eq!([0, 1, 2].map(|i| r.is_marked(&w, i)), [true, false, false]);
        assert_eq!(r.done.site.test_changes(), [(vec!["pin:w:-15:collected".to_string()], false)]);
        // (told once more, or undone by the player before: nothing left to take back)
        r.take_back(&w, &[1, 2]);
        r.undo();
        assert_eq!([0, 1, 2].map(|i| r.is_marked(&w, i)), [false; 3]);
        assert!(!r.can_undo());
        r.take_back(&w, &[0]);
        // of several ticked at one go only the one, and what is one find with it
        let mut w = w;
        w.links.insert("pin:w:10:collected".into(), vec!["pin:w:5:collected".into()]);
        r.done.site.test_changes();
        r.mark_all(&w, &[0, 1, 2], true);
        r.done.site.test_changes();
        r.take_back(&w, &[0]);
        assert_eq!([0, 1, 2, 3].map(|i| r.is_marked(&w, i)), [false, true, true, false]);
        assert_eq!(r.done.site.test_changes(), [(vec!["pin:w:10:collected".to_string(), "pin:w:5:collected".into()], false)]);
        r.undo();
        assert_eq!([1, 2].map(|i| r.is_marked(&w, i)), [false; 2]);
        assert_eq!(r.done.site.test_changes(), [(vec!["pin:w:-15:collected".to_string()], false)]);
        assert!(!r.is_marked(&w, 0) && !Done::open(file.clone()).is(w.region.id, &w.pins[0], now()));
        let _ = std::fs::remove_file(file);
    }

    fn route(name: &str) -> (Route, PathBuf) {
        let file = std::env::temp_dir().join(format!("overworld-map-{name}-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&file);
        (Route::new(Done::open(file.clone())), file)
    }

    #[test]
    fn from_one_to_the_next_until_all_are_done() {
        let (w, kinds) = (world(), vec!["egg".to_string()]);
        let (mut r, file) = route("next");
        let s = r.step(&w, Some((0.0, 0.0)), &kinds, &Default::default());
        assert_eq!((s.left, s.all, s.name.as_str(), s.stops.len()), (3, 3, "EGG", 3));
        assert_eq!(s.stops[0], (-15.0, 0.0), "15 back first, then both ahead: shorter than leaving it for last");
        // the target stays while the player walks past others
        assert_eq!(r.step(&w, Some((12.0, 0.0)), &kinds, &Default::default()).stops[0], (-15.0, 0.0));
        r.collect(&w);
        let s = r.step(&w, Some((-15.0, 0.0)), &kinds, &Default::default());
        assert_eq!((s.left, s.stops[0]), (2, (10.0, 0.0)));
        assert!(s.hidden.contains(&2));
        r.undo();
        assert_eq!(r.step(&w, Some((-15.0, 0.0)), &kinds, &Default::default()).stops[0], (-15.0, 0.0));
        for _ in 0..3 {
            r.collect(&w);
            r.step(&w, Some((0.0, 0.0)), &kinds, &Default::default());
        }
        let s = r.step(&w, Some((0.0, 0.0)), &kinds, &Default::default());
        assert_eq!((s.left, s.stops.len()), (0, 0));
        // kept for the next start
        let again = Done::open(file.clone());
        assert!(again.is(w.region.id, &w.pins[0], now()));
        // only what respawns starts over
        assert_eq!(r.away(&w), 1);
        r.reset(&w);
        let s = r.step(&w, Some((0.0, 0.0)), &kinds, &Default::default());
        assert_eq!((s.left, s.stops[0], r.away(&w)), (1, (20.0, 0.0), 0));
        // everything, with what it was kept beside it
        r.reset_all();
        assert_eq!(r.step(&w, Some((0.0, 0.0)), &kinds, &Default::default()).left, 3);
        let kept = file.with_extension("before-reset.json");
        assert!(std::fs::read_to_string(&kept).unwrap().contains("k10") && !Done::open(file.clone()).is(w.region.id, &w.pins[0], now()));
        let _ = std::fs::remove_file(kept);
        let _ = std::fs::remove_file(file);
    }

    /// What can't be marked (a thing nobody knows the time of, `Pin::loose`) is no stop: the way would lead there for good.
    #[test]
    fn it_leads_to_nothing_that_cannot_be_marked() {
        let (mut w, kinds) = (world(), vec!["egg".to_string()]);
        for p in &mut w.pins {
            p.layer = "items".into();
        }
        (w.pins[0].check, w.pins[0].respawn) = (None, None);
        assert!(w.pins[0].loose() && !w.pins[1].loose());
        let (mut r, file) = route("loose");
        let s = r.step(&w, Some((9.0, 0.0)), &kinds, &Default::default());
        assert!((s.left, s.all) == (2, 2) && r.target(&w).is_some_and(|t| t != 0) && r.stops.iter().all(|i| *i != 0));
        let _ = std::fs::remove_file(file);
    }

    #[test]
    fn what_respawns_comes_back_and_the_rest_stays_done() {
        let (w, kinds) = (world(), vec!["egg".to_string()]);
        let (mut r, file) = route("back");
        r.step(&w, Some((20.0, 0.0)), &kinds, &Default::default());
        for t in [1, 0] {
            (r.target, r.aim) = (Some(t), w.pins[t].key.clone());
            r.collect(&w);
        }
        let t = now();
        assert!(r.done.is(w.region.id, &w.pins[1], t + 800) && !r.done.is(w.region.id, &w.pins[1], t + 901));
        assert!(r.done.is(w.region.id, &w.pins[0], t + 1_000_000));
        let _ = std::fs::remove_file(file);
    }

    /// Nobody knows when it is back: grey, off the route, until it is seen again; an event is with its next time.
    #[test]
    fn what_comes_back_some_time_is_grey_until_it_is_seen() {
        let (mut w, kinds) = (world(), vec!["egg".to_string()]);
        for p in &mut w.pins[..2] {
            (p.check, p.respawn) = (None, Some(UNSURE));
        }
        let (mut r, file) = route("unsure");
        r.mark_all(&w, &[0, 1], true);
        let s = r.step(&w, Some((9.0, 0.0)), &kinds, &Default::default());
        assert!(s.done.contains(&0) && s.done.contains(&1) && r.stops.iter().all(|i| *i > 1) && r.away(&w) == 2);
        let t = now();
        assert!(r.done.is(w.region.id, &w.pins[0], t + 1_000_000) && !r.is_away(&w, 0), "just marked");
        r.done.worlds.get_mut(w.region.id).unwrap().insert(w.pins[0].key.clone(), t - 2 * SETTLED);
        // (a mark from before this version began says nothing of it)
        assert!(!r.is_marked(&w, 0));
        r.done.from = t - 3 * SETTLED;
        assert!(r.is_away(&w, 0));
        r.back(&w, &[0]);
        assert!(!r.is_marked(&w, 0) && r.is_marked(&w, 1));
        w.pins[1].when = vec![(t as i64 - 500, t as i64 + 100), (t as i64 + 600, t as i64 + 900)];
        assert!(r.done.is(w.region.id, &w.pins[1], t + 50) && !r.done.is(w.region.id, &w.pins[1], t + 700));
        let _ = std::fs::remove_file(file);
    }

    /// Since when a mark counts is written once, at the first start, and stays so.
    #[test]
    fn the_first_start_is_kept() {
        let (r, file) = route("first-start");
        let beside = file.with_extension("unsure-from.txt");
        assert!(r.done.from > 0 && std::fs::read_to_string(&beside).unwrap() == r.done.from.to_string());
        std::fs::write(&beside, "1234").unwrap();
        assert_eq!(Done::open(file.clone()).from, 1234);
        std::fs::write(&beside, (now() + 86400).to_string()).unwrap();
        assert!(Done::open(file.clone()).from <= now(), "the PC's clock was ahead then");
        let _ = std::fs::remove_file(beside);
        let _ = std::fs::remove_file(file);
    }

    /// The server's day begins at 04:00 by its own clock, its week on a Monday.
    #[test]
    fn the_servers_day_and_week() {
        let t = |s: &str| chrono::DateTime::parse_from_rfc3339(s).unwrap().timestamp() as u64;
        let day = |at: &str, ahead: i64| next_turn(t(at), false, ahead);
        // the Americas: 08:00 UTC. Europe: 04:00. Asia: 20:00
        assert_eq!((day("2026-12-26T07:59:59Z", -4), day("2026-12-26T08:00:00Z", -4)), (t("2026-12-26T08:00:00Z"), t("2026-12-27T08:00:00Z")));
        assert_eq!((day("2026-12-26T12:00:00Z", 0), day("2026-12-26T19:00:00Z", 8)), (t("2026-12-27T04:00:00Z"), t("2026-12-26T20:00:00Z")));
        let week = |at: &str, ahead: i64| next_turn(t(at), true, ahead);
        // (26 Dec 2026 is a Saturday)
        assert_eq!((week("2026-12-26T12:00:00Z", -4), week("2026-12-28T07:59:59Z", -4), week("2026-12-28T08:00:00Z", -4)), (t("2026-12-28T08:00:00Z"), t("2026-12-28T08:00:00Z"), t("2027-01-04T08:00:00Z")));
        assert_eq!((week("2026-12-26T12:00:00Z", 0), week("2026-12-27T21:00:00Z", 8)), (t("2026-12-28T04:00:00Z"), t("2027-01-03T20:00:00Z")));
        // and a mark on such a pin lasts until then
        let (mut w, at) = (world(), t("2026-12-26T12:00:00Z"));
        let (mut r, file) = route("day");
        for (p, back) in w.pins.iter_mut().zip([DAILY, WEEKLY]) {
            (p.check, p.respawn) = (None, Some(back));
            r.done.worlds.entry(w.region.id.into()).or_default().insert(p.key.clone(), at);
        }
        let is = |i: usize, s: &str| r.done.is(w.region.id, &w.pins[i], t(s));
        assert!(is(0, "2026-12-26T19:00:00Z") && !is(0, "2026-12-27T08:00:00Z") && is(1, "2026-12-27T08:00:00Z") && !is(1, "2026-12-28T08:00:00Z"));
        let _ = std::fs::remove_file(file);
    }

    #[test]
    fn a_skipped_one_waits_unless_nothing_else_is_left() {
        let (w, kinds) = (world(), vec!["daisy".to_string()]);
        let (mut r, _) = route("skip");
        assert_eq!(r.step(&w, Some((0.0, 0.0)), &kinds, &Default::default()).stops, [(5.0, 0.0)]);
        r.skip(&w);
        assert_eq!(r.step(&w, Some((0.0, 0.0)), &kinds, &Default::default()).stops, [(5.0, 0.0)], "the only one");
        let kinds = vec!["egg".to_string()];
        let first = r.step(&w, Some((0.0, 0.0)), &kinds, &Default::default()).stops[0];
        r.skip(&w);
        assert_ne!(r.step(&w, Some((0.0, 0.0)), &kinds, &Default::default()).stops[0], first);
        assert_eq!(r.step(&w, Some((0.0, 0.0)), &[], &Default::default()).stops.len(), 0);
    }

    /// The map read anew with other pins while the route leads somewhere: it leads to the same thing by its new number, and to
    /// the next where that is gone; what is asked of it in between is of no other pin.
    #[test]
    fn the_route_holds_when_the_map_is_read_anew() {
        let (w, kinds) = (world(), vec!["egg".to_string(), "daisy".to_string()]);
        let (mut r, file) = route("anew");
        let at = Some((21.0, 0.0));
        r.step(&w, at, &kinds, &Default::default());
        assert_eq!(r.target(&w), Some(1));
        // two gone before it
        let mut less = world();
        less.pins.remove(0);
        assert_eq!(r.target(&less), None, "not the pin that has its number now");
        r.collect(&less);
        r.skip(&less);
        assert!(r.done_in(&less).is_empty());
        let s = r.step(&less, at, &kinds, &Default::default());
        assert_eq!((r.target(&less), s.stops.clone(), s.name), (Some(0), vec![(20.0, 0.0)], "EGG".to_string()));
        r.collect(&less);
        assert!(r.is_marked(&less, 0));
        // the target was the last pin of all, and is gone
        let (mut r, last) = (route("anew2").0, Some((5.0, 0.0)));
        r.step(&w, last, &kinds, &Default::default());
        assert_eq!(r.target(&w), Some(3));
        let mut short = world();
        short.pins.truncate(2);
        assert_eq!(r.step(&short, last, &kinds, &Default::default()).stops[0], (10.0, 0.0));
        // marked by another number: hidden by the right one at once
        r.mark(&short, 1, true);
        r.step(&short, None, &kinds, &Default::default());
        assert_eq!(*r.step(&less, None, &kinds, &Default::default()).hidden, [0].into());
        let _ = std::fs::remove_file(file);
    }

    /// Not to be read for a while at the start (here: a folder by its name): it isn't written over, by a mark or a reset, and
    /// once it can be read its marks are there, and those made meanwhile.
    #[test]
    fn a_list_that_cannot_be_read_yet_is_never_written_over() {
        let (w, kinds) = (world(), vec!["egg".to_string()]);
        let (_, file) = route("locked");
        std::fs::create_dir_all(&file).unwrap();
        let mut r = Route::new(Done::open(file.clone()));
        r.mark(&w, 0, true);
        assert!(r.error.is_some() && file.is_dir() && r.is_marked(&w, 0));
        r.reset_all();
        assert!(r.is_marked(&w, 0) && file.is_dir() && r.done.checked(&w).is_none());
        std::fs::remove_dir(&file).unwrap();
        std::fs::write(&file, r#"{"country-of-time":{"k-15":5},"astra":{"x":1}}"#).unwrap();
        r.looked = None;
        assert_eq!(*r.step(&w, None, &kinds, &Default::default()).hidden, [0, 2].into());
        assert!(r.error.is_none());
        let kept = Done::open(file.clone());
        assert_eq!((kept.worlds.len(), kept.worlds["country-of-time"].len()), (2, 2));
        let _ = std::fs::remove_file(file);
    }

    #[test]
    fn an_unreadable_list_is_kept_aside() {
        let (_, file) = route("bad");
        std::fs::write(&file, "{half").unwrap();
        assert!(Done::open(file.clone()).worlds.is_empty());
        let aside = file.with_extension("unreadable.json");
        assert_eq!(std::fs::read_to_string(&aside).unwrap(), "{half");
        let _ = std::fs::remove_file(aside);
    }

    #[test]
    fn with_the_checklist_synced_it_is_what_counts() {
        let (mut w, kinds) = (world(), vec!["egg".to_string()]);
        // the first egg and the daisy are one find
        w.links.insert("pin:w:10:collected".into(), vec!["pin:w:5:collected".into()]);
        let (mut r, file) = route("site");
        r.done.site.test_state("me", &["pin:w:-15:collected"]);
        let s = r.step(&w, Some((0.0, 0.0)), &kinds, &Default::default());
        assert_eq!((s.left, s.stops[0]), (2, (10.0, 0.0)), "marked on the site: off the route");
        r.collect(&w);
        assert_eq!(r.done.site.test_changes(), [(vec!["pin:w:10:collected".to_string(), "pin:w:5:collected".into()], true)]);
        r.looked = None;
        assert!(r.step(&w, Some((0.0, 0.0)), &kinds, &Default::default()).hidden.contains(&3), "its other half too");
        r.undo();
        assert_eq!(r.done.site.test_changes().len(), 1);
        assert_eq!(r.step(&w, Some((0.0, 0.0)), &kinds, &Default::default()).left, 2);
        // starting over leaves the checklist alone; a full reset clears it
        r.reset(&w);
        assert!(r.done.site.test_changes().is_empty());
        r.reset_all();
        assert_eq!(r.done.site.test_changes(), [(vec!["pin:w:-15:collected".to_string()], false)]);
        let _ = std::fs::remove_file(file.with_extension("before-reset.json"));
        let _ = std::fs::remove_file(file);
    }
}
