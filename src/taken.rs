//! The game's list of what was just picked up, at work: rows.rs reads it, loot.rs says what on the map it came from, and
//! here both get what they need. A thread of its own looks at the list while the player is out in a world; the follower
//! says where they are (follow.rs), the watch of the keys when they press the button (main.rs `keys`), and the main loop
//! what is marked.
//!
//! What comes back by itself is marked by it (main.rs); what is found once is only written to the log, to be compared with
//! what the prompts, the game's ticks and the player marked in real play.

use crate::follow::Shared;
use crate::gives::{Item, Thing};
use crate::loot::{By, Look, Loot, Marked, Said, Seen, Witness};
use crate::part::Part;
use crate::route::Done;
use crate::rows::{self, Bar, Names};
use crate::world::{NEVER, World};
use alogs_sanctum::cv::Mat;
use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

type P2 = (f64, f64);

/// How often the list is looked at: a narrow strip for the bars alone while nothing stands there, whole rows while
/// something does and for so long after. A row stands 1.5 to 3 s.
const QUIET: Duration = Duration::from_millis(250);
const BUSY: Duration = Duration::from_millis(170);
const AFTER: Duration = Duration::from_millis(1000);
/// A picture not there yet, or still the last one, is asked for again after so long.
const AGAIN: Duration = Duration::from_millis(40);
/// The list is looked at while the player's place was known so lately.
const OUT: Duration = Duration::from_secs(5);
/// So many pictures in a row of another size than they should be are said to be no good (a box of the size before is given
/// for two seconds after the window's has changed).
const OTHER: u32 = 40;
/// What things give comes with the world's pins, which are made anew after an update of the game: said to be missing only
/// after so long.
const WITHOUT: Duration = Duration::from_secs(60);
/// The names are tried again after so long when they could not be read.
const RETRY: Duration = Duration::from_secs(300);
/// The game's language is looked up again after so long: the player may change it as the game runs.
const TONGUE: Duration = Duration::from_secs(10);

/// How many rows were seen, and how well they were told, is in the log once in so many seconds.
const COUNTED: f64 = 60.0;

/// So much told and not asked for yet is seen to by who told it.
const TOLD: usize = 2000;

/// Where the player is out: the world's own map (never a cave's or a floor's), the game's window and the size of its
/// picture, and when that was last so.
#[derive(Clone)]
struct Out {
    top: Arc<World>,
    window: usize,
    size: (i32, i32),
    when: Instant,
}

struct Kept {
    loot: Loot,
    /// The scene it was given last, with its things.
    scene: i64,
    things: Option<Arc<Vec<Thing>>>,
    /// What would have been marked by it, had it been let: by the scene and the game's number of the thing, and when it
    /// was taken. (To its own rules those are marked.)
    would: HashMap<(i64, i64), f64>,
    /// Which witness it said was to be believed when it was last asked.
    witness: Option<Witness>,
    /// When its rows were last counted for the log.
    counted: f64,
}

/// What the follower and the watch of the keys tell. They leave it here and never wait for `Kept`: the list's own thread
/// may be put aside by Windows for a while just as it holds that.
enum Told {
    There { at: Instant, scene: i64, p: P2 },
    Watched(Instant, bool),
    Key(Instant),
}

/// One for the whole run: what the threads tell each other of the list.
pub struct Taken {
    /// Its times are seconds since this.
    began: Instant,
    kept: Mutex<Kept>,
    told: Mutex<Vec<Told>>,
    out: Mutex<Option<Out>>,
    /// A fault in it ends this part for the run, and nothing else.
    off: AtomicBool,
}

impl Default for Taken {
    fn default() -> Taken {
        let kept = Kept { loot: Loot::new(), scene: 0, things: None, would: HashMap::new(), witness: None, counted: 0.0 };
        Taken { began: Instant::now(), kept: Mutex::new(kept), told: Mutex::default(), out: Mutex::default(), off: AtomicBool::new(false) }
    }
}

impl Taken {
    fn time(&self, at: Instant) -> f64 {
        at.saturating_duration_since(self.began).as_secs_f64()
    }

    /// When a time of its own (`Said::at`, `Said::window`) was.
    pub fn moment(&self, at: f64) -> Instant {
        self.began + Duration::from_secs_f64(at.max(0.0))
    }

    /// Something done with what is kept; nothing any more once it had a fault.
    fn with<T: Default>(&self, work: impl FnOnce(&mut Kept) -> T) -> T {
        if self.off.load(Ordering::Relaxed) {
            return T::default();
        }
        let mut kept = self.kept.lock().unwrap_or_else(|e| e.into_inner());
        self.sound(|| {
            let told = std::mem::take(&mut *self.told.lock().unwrap_or_else(|e| e.into_inner()));
            for t in told {
                match t {
                    // (until the list's reader has seen to the scene just entered, the rules still have the last one's things)
                    Told::There { at, scene, p } if scene == kept.scene => kept.loot.place(self.time(at), Some(p)),
                    Told::There { .. } => {}
                    Told::Watched(at, watching) => kept.loot.watched(self.time(at), watching),
                    Told::Key(at) => kept.loot.key(self.time(at)),
                }
            }
            work(&mut kept)
        })
    }

    fn tell(&self, what: Told) {
        if self.off.load(Ordering::Relaxed) {
            return;
        }
        let many = {
            let mut told = self.told.lock().unwrap_or_else(|e| e.into_inner());
            told.push(what);
            told.len() >= TOLD
        };
        // (nobody asks what was taken while the player isn't out: it doesn't pile up)
        if many {
            self.with(|_| ());
        }
    }

    fn sound<T: Default>(&self, work: impl FnOnce() -> T) -> T {
        catch_unwind(AssertUnwindSafe(work)).unwrap_or_else(|_| {
            if !self.off.swap(true, Ordering::Relaxed) {
                crate::proof::line("loot: a fault in telling what was taken: its list isn't looked at any more until the next start");
            }
            T::default()
        })
    }

    /// The follower: in a picture of the minimap of `at` the player was at `p`, in the game's own metres.
    pub fn there(&self, at: Instant, top: &Arc<World>, p: P2, window: usize, size: (i32, i32)) {
        *self.out.lock().unwrap_or_else(|e| e.into_inner()) = Some(Out { top: top.clone(), window, size, when: at });
        self.tell(Told::There { at, scene: top.region.scene, p });
    }

    /// Whether the pick-up button is watched, from now on.
    pub fn watched(&self, at: Instant, watching: bool) {
        self.tell(Told::Watched(at, watching));
    }

    /// The pick-up button went down.
    pub fn key(&self, at: Instant) {
        self.tell(Told::Key(at));
    }

    /// Pins of a map were marked by another witness or the player; `by` None: a mark was taken back.
    pub fn marked(&self, world: &World, pins: &[usize], by: Option<By>) {
        let now = Instant::now();
        let mut things: Vec<usize> = world.things.pins.iter().filter(|p| pins.contains(&(p.1 as usize))).map(|p| p.0 as usize).collect();
        things.dedup();
        let known = self.with(|k| {
            if !k.has(world) {
                return false;
            }
            for &thing in &things {
                if let Some(by) = by {
                    k.loot.marked_by_another(self.time(now), thing, by);
                } else {
                    k.loot.undone(self.time(now), thing);
                    k.would.remove(&(k.scene, world.things.all[thing].id));
                }
            }
            true
        });
        let none = pins.iter().filter(|i| world.pins.get(**i).is_some_and(|p| ["items", "eggs", "ambers"].contains(&p.layer.as_str())) && !world.things.pins.iter().any(|p| p.1 as usize == **i)).count();
        if let Some(by) = by.filter(|_| known && none > 0) {
            crate::proof::line(&format!("loot: {none} marked by {} without a thing of the game's: its list can't tell of that", by.says()));
        }
        // (to compare what the list says with, by the game's own numbers of the things)
        if let Some(by) = by.filter(|_| known && !things.is_empty()) {
            let ids: Vec<String> = things.iter().take(12).map(|t| world.things.all[*t].id.to_string()).collect();
            crate::proof::line(&format!("loot: {} marked by {}: {}{}", things.len(), by.says(), ids.join(" "), if things.len() > ids.len() { " ..." } else { "" }));
        }
    }

    /// Marks were taken away by the player, all or many at once: what the list would have marked goes with them.
    pub fn forgotten(&self) {
        self.with(|k| k.would.clear());
    }

    /// What has been found out since the last turn, for the log. `top`: the world's own map.
    pub fn judge(&self, top: &World, done: &Done) -> Vec<Said> {
        self.judge_at(Instant::now(), top, done)
    }

    fn judge_at(&self, at: Instant, top: &World, done: &Done) -> Vec<Said> {
        let (now, unix) = (self.time(at), crate::route::now());
        self.with(|k| {
            // (its things have numbers of their own in each world, and in each reading of one)
            if !k.has(top) {
                return vec![];
            }
            let Kept { loot, scene, would, witness, counted, .. } = k;
            let state = |thing: usize| marked(top, done, thing, now, unix, would.get(&(*scene, top.things.all[thing].id)).copied());
            let said = loot.judge(now, &state);
            for m in said.iter().flat_map(|s| &s.mark) {
                would.insert((*scene, m.id), m.at);
            }
            let new = loot.witness();
            if witness.replace(new) != Some(new) {
                crate::proof::line(&match new {
                    Witness::List => "loot: the list tells what was taken".to_string(),
                    Witness::Prompt(why) => format!("loot: the list isn't relied on: {why}"),
                });
            }
            if now - *counted >= COUNTED {
                *counted = now;
                let [rows, untold, others] = loot.rows();
                if rows > 0 {
                    crate::proof::line(&format!("loot: {rows} rows since the last count, {untold} not told by name, {others} of nothing on this map"));
                }
            }
            said
        })
    }

    /// The names worth trying for these bars. None: they are the last look's, and told.
    fn wanted(&self, at: Instant, bars: &[Bar]) -> Option<Vec<u16>> {
        self.with(|k| k.loot.to_read(bars).then(|| k.loot.wanted(self.time(at))))
    }

    /// Whether the number behind a name says which thing it came from.
    fn counted(&self, name: u16) -> bool {
        self.with(|k| k.loot.counted(name))
    }

    fn look(&self, at: Instant, rows: Vec<Seen>) {
        self.with(|k| k.loot.look(&Look { at: self.time(at), rows }));
    }

    /// A world's things and what their rows say, for the rules.
    fn scene(&self, top: &World, names: Option<&Names>) {
        let label = |item: u32| names.and_then(|n| n.of(item).filter(|l| n.readable(*l)));
        self.with(|k| {
            k.loot.scene(top.region.scene, &top.things, &label);
            (k.scene, k.things) = (top.region.scene, Some(top.things.all.clone()));
        });
    }

    /// Where the player is out, if that was known lately.
    fn out(&self) -> Option<Out> {
        self.out.lock().unwrap_or_else(|e| e.into_inner()).as_ref().filter(|o| o.when.elapsed() < OUT).cloned()
    }
}

impl Kept {
    /// Whether this map's things are those the rules have.
    fn has(&self, world: &World) -> bool {
        self.things.as_ref().is_some_and(|t| Arc::ptr_eq(t, &world.things.all))
    }
}

/// What the maps of a scene say of a thing: its pins on the world's own map and on those of its caves and floors.
fn marked(top: &World, done: &Done, thing: usize, now: f64, unix: u64, would: Option<f64>) -> Marked {
    let mut m = Marked::default();
    for w in std::iter::once(top).chain(top.floors.iter().map(|f| &**f)) {
        let since = |i: usize| w.pins.get(i).and_then(|p| done.since(w.region.id, p, unix));
        for i in w.things.pins_of(thing).filter(|i| done.can(&w.pins[*i])) {
            m.pin = true;
            // (what is on the checklist is found once)
            let back = match w.pins[i].respawn {
                // (by nobody knows what, or by the server's day or week)
                Some(s) if (crate::world::UNSURE..NEVER).contains(&s) => None,
                Some(s) if s < NEVER => Some(f64::from(s)),
                None if w.pins[i].check.is_none() => None,
                _ => Some(f64::INFINITY),
            };
            m.back = m.back.into_iter().chain(back).reduce(f64::min);
            // (a pin whose twin is marked is shown as marked too)
            if let Some(ago) = since(i).into_iter().chain(w.twins.get(&i).and_then(|t| since(*t))).min() {
                m.since = m.since.into_iter().chain([now - ago as f64]).reduce(f64::max);
            }
        }
    }
    let still = would.filter(|at| m.back.is_none_or(|b| now < at + b));
    m.since = m.since.into_iter().chain(still).reduce(f64::max);
    m
}

/// The thread that looks at the list.
pub fn run(sh: &Shared) {
    crate::follow::below_normal();
    let mut reader = Reader::default();
    while !sh.quit.load(Ordering::Relaxed) && !sh.taken.off.load(Ordering::Relaxed) {
        let began = Instant::now();
        let every = sh.taken.sound(|| reader.turn(&sh.taken));
        std::thread::sleep(every.saturating_sub(began.elapsed()));
    }
}

#[derive(Default)]
struct Reader {
    names: Option<Tongue>,
    /// The two parts of the picture, each through a reader of its own: made anew whenever they are turned to, for one that
    /// wasn't asked for a while is slow at first (aLogs' shared.rs, `pace`).
    quiet: Option<Part>,
    busy: Option<Part>,
    /// When a bar was last seen, and which picture was looked at last.
    stood: Option<Instant>,
    last: f64,
    /// Pictures in a row that weren't of the size they should be.
    other: u32,
    /// Since when what things give isn't known, and whether that was said.
    without: Option<Instant>,
    said: bool,
}

/// The names of the game's items in the language it is played in.
struct Tongue {
    code: String,
    items: HashMap<u32, Item>,
    names: Option<Names>,
    made: Instant,
    asked: Instant,
}

impl Reader {
    /// One look, or none yet; and how long after its beginning the next one is due.
    fn turn(&mut self, taken: &Taken) -> Duration {
        let Some(out) = taken.out().filter(|o| self.ready(taken, &o.top)) else {
            (self.quiet, self.busy, self.stood) = (None, None, None);
            return QUIET;
        };
        let standing = self.stood.is_some_and(|s| s.elapsed() < AFTER);
        let (tag, part, every) = if standing { (11, rows::words_part(out.size), BUSY) } else { (10, rows::bars_part(out.size), QUIET) };
        let (now, other) = if standing { (&mut self.busy, &mut self.quiet) } else { (&mut self.quiet, &mut self.busy) };
        *other = None;
        let reader = now.get_or_insert_with(|| Part::new(tag));
        let Some((m, at)) = reader.paced(out.window, out.size, part, every) else {
            crate::cost::count("loot list's pictures not there");
            return AGAIN;
        };
        let stamp = reader.stamp();
        if std::mem::replace(&mut self.last, stamp) == stamp {
            return AGAIN;
        }
        // (one of another size: the window's has just changed; or for good, and then the list is never read)
        let part = crate::part::given(out.size, part);
        if (m.w as i32, m.h as i32) != (part.2, part.3) {
            self.other += 1;
            if self.other == OTHER {
                crate::proof::line(&format!("loot: aLogs' picture of the list is {} x {} and not {} x {}: its list can't be read", m.w, m.h, part.2, part.3));
            }
            return every;
        }
        self.other = 0;
        crate::cost::count(if standing { "loot list's pictures" } else { "loot list's strips" });
        let bars = crate::cost::spent("loot list", || self.look(taken, &m, part, out.size, at, standing));
        // (a bar in the strip: its words are asked for at once)
        if bars && !standing { Duration::ZERO } else { every }
    }

    /// One picture of the list looked at and handed on. Whether a bar stands in it.
    fn look(&mut self, taken: &Taken, m: &Mat, part: (i32, i32, i32, i32), size: (i32, i32), at: Instant, words: bool) -> bool {
        let bars = rows::bars(m, part, size);
        if !bars.is_empty() {
            self.stood = Some(Instant::now());
        }
        let names = self.names.as_mut().and_then(|t| t.names.as_mut());
        let among = if words && !bars.is_empty() { taken.wanted(at, &bars) } else { None };
        let rows: Vec<Seen> = match (among, names) {
            (Some(among), Some(names)) => bars.iter().map(|b| {
                let name = names.tell(m, part, size, *b, &among);
                // (the number only where it tells one thing from another)
                let number = name.filter(|n| taken.counted(*n)).and_then(|n| names.number(m, part, size, *b, n));
                Seen { bar: *b, name, number, wide: names.wide(m, part, size, *b) }
            }).collect(),
            _ => bars.iter().map(|b| Seen { bar: *b, name: None, number: None, wide: None }).collect(),
        };
        taken.look(at, rows);
        !bars.is_empty()
    }

    /// The names in the game's language and the scene's things, seen to when any of them has changed. False: the list
    /// can't be read here.
    fn ready(&mut self, taken: &Taken, top: &World) -> bool {
        let Some(gives) = &top.things.gives else {
            if self.without.get_or_insert_with(Instant::now).elapsed() > WITHOUT && !std::mem::replace(&mut self.said, true) {
                crate::proof::line("loot: what the things on the map give could not be read from the game's files: its list isn't looked at");
            }
            return false;
        };
        (self.without, self.said) = (None, false);
        let due = self.names.as_ref().is_none_or(|t| t.asked.elapsed() > TONGUE);
        if due {
            let code = crate::tongue::now();
            if let Some(t) = self.names.as_mut().filter(|t| t.code == code && t.items == gives.items && (t.names.is_some() || t.made.elapsed() < RETRY)) {
                t.asked = Instant::now();
            } else {
                let began = Instant::now();
                let game = alogs_gamedata::gamedata::find_game_data(Some(&crate::follow::player_log()));
                let names = crate::cost::spent("loot list's names", || Names::new(&code, game.as_deref()?, gives));
                crate::proof::line(&match &names {
                    Some(n) => {
                        let read = (0..n.labels().len()).filter(|l| n.readable(*l as u16)).count();
                        format!("loot: the names of {} things in the game's list, {read} of them can be read ({code}), ready in {:.1} s", n.labels().len(), began.elapsed().as_secs_f64())
                    }
                    None => format!("loot: the names in the game's list could not be read from its files ({code})"),
                });
                self.names = Some(Tongue { code, items: gives.items.clone(), names, made: Instant::now(), asked: Instant::now() });
                taken.with(|k| k.things = None);
            }
        }
        let names = self.names.as_ref().and_then(|t| t.names.as_ref());
        if !taken.with(|k| k.has(top)) {
            taken.scene(top, names);
        }
        names.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gives::{Gives, Sort, Things};
    use crate::loot::Why;
    use crate::rows::tests::{Row, World as Ground, picture, row};
    use crate::world::{Pin, REGIONS};

    fn pin(key: &str, respawn: Option<u32>) -> Pin {
        // (no "items": one of those with neither an id nor a time is never done, `Pin::stays`)
        Pin { x: 1.0, y: 1.0, layer: "eggs".into(), icon: 0, kind: 0, key: key.into(), respawn, check: None, height: None, badge: None, rematch: 0, when: vec![] }
    }

    fn world(region: usize, pins: Vec<Pin>, of: &[(u32, u32)]) -> World {
        let mut w = World::of(&REGIONS[region], pins, vec![]);
        let thing = |id: i64| Thing { id, x: 0.0, z: 0.0, height: 0.0, sort: 0 };
        (w.things.all, w.things.pins) = (Arc::new((0..6).map(thing).collect()), of.to_vec());
        w
    }

    fn done(marks: &[(&str, &str, u64)]) -> Done {
        static MADE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!("idyll-taken-{}-{}", std::process::id(), MADE.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir_all(&dir).unwrap();
        let mut all = serde_json::Map::new();
        for (w, key, at) in marks {
            all.entry(*w).or_insert_with(|| serde_json::json!({}))[*key] = (*at).into();
        }
        std::fs::write(dir.join("done.json"), serde_json::Value::Object(all).to_string()).unwrap();
        // (marks of any age count)
        std::fs::write(dir.join("done.unsure-from.txt"), "0").unwrap();
        let d = Done::open(dir.join("done.json"));
        std::fs::remove_dir_all(&dir).unwrap();
        d
    }

    /// A thing is marked if a pin of it is on any of the scene's maps, since the last of them, until it is back; what the
    /// list would have marked counts like one marked.
    #[test]
    fn what_the_maps_say_of_a_thing() {
        let mut top = world(0, vec![pin("a", Some(900)), pin("b", Some(NEVER)), pin("c", None), pin("d", Some(900)), Pin { check: Some("e".into()), ..pin("e", None) }], &[(0, 0), (1, 1), (2, 2), (3, 4), (4, 3)]);
        let mut floor = world(1, vec![pin("a2", Some(900))], &[(0, 0)]);
        floor.things.all = top.things.all.clone();
        top.floors = vec![Arc::new(floor)];
        let (here, below) = (REGIONS[0].id, REGIONS[1].id);
        let unix = 1_000_000;
        let d = done(&[(here, "a", unix - 700), (below, "a2", unix - 100), (here, "b", unix - 5000), (here, "c", unix - 40), (here, "d", unix - 2000), (here, "e", unix - 900_000)]);
        let of = |thing: usize, would: Option<f64>| marked(&top, &d, thing, 10.0, unix, would);
        assert_eq!(of(0, None), Marked { pin: true, since: Some(-90.0), back: Some(900.0) });
        assert_eq!(of(1, None), Marked { pin: true, since: Some(-4990.0), back: Some(f64::INFINITY) });
        assert_eq!(of(2, None), Marked { pin: true, since: Some(-30.0), back: None });
        assert_eq!(of(3, None), Marked { pin: true, since: Some(-899_990.0), back: Some(f64::INFINITY) }, "on the checklist: found once");
        assert_eq!(of(5, None), Marked::default(), "a thing without a pin");
        assert_eq!(of(4, None), Marked { pin: true, since: None, back: Some(900.0) }, "back since");
        assert_eq!(of(4, Some(-900.0)).since, None, "and back since by the list's own word");
        assert_eq!(of(0, Some(5.0)).since, Some(5.0));
        assert_eq!(of(4, Some(4.0)).since, Some(4.0));
        // back some time: not one found once, nor one gone for so many seconds
        let top = world(0, vec![pin("f", Some(crate::world::UNSURE))], &[(5, 0)]);
        let d = done(&[(here, "f", unix - 5000)]);
        assert_eq!(marked(&top, &d, 5, 10.0, unix, None), Marked { pin: true, since: Some(-4990.0), back: None });
    }

    /// What the map refused to mark is open again to the rules: broken from near later, it is that one, and not its like.
    #[test]
    fn what_was_refused_is_open_again() {
        let taken = Taken::default();
        let a = world(0, vec![pin("a", Some(NEVER)), pin("b", Some(NEVER))], &[(0, 0), (1, 1)]);
        taken.scene(&a, None);
        let scene = taken.kept.lock().unwrap().scene;
        taken.kept.lock().unwrap().would.extend([((scene, 0), 1.0), ((scene, 1), 1.0)]);
        taken.marked(&a, &[0], None);
        assert_eq!(taken.kept.lock().unwrap().would.keys().copied().collect::<Vec<_>>(), [(scene, 1)]);
    }

    /// The rules are asked only with the numbers of the things they were given.
    #[test]
    fn another_reading_of_the_world_is_not_judged_with_the_old_numbers() {
        let taken = Taken::default();
        let (a, b) = (world(0, vec![pin("a", None)], &[(0, 0)]), world(0, vec![pin("a", None)], &[(0, 0)]));
        assert!(!taken.kept.lock().unwrap().has(&a));
        taken.scene(&a, None);
        assert!(taken.kept.lock().unwrap().has(&a) && !taken.kept.lock().unwrap().has(&b));
        assert!(taken.judge(&b, &Done::default()).is_empty());
        // (a mark on a map of the other reading says nothing either)
        taken.marked(&b, &[0], Some(By::Hand));
        taken.marked(&a, &[0], Some(By::Hand));
    }

    /// One thing after the other taken by a made-up player, its rows drawn as the game does, read and judged at the pace of
    /// the threads. For each what was said of it, and how many looks at the list that took. `shy`: the player stands that
    /// much of a thing's reach away.
    fn takes(top: &Arc<World>, names: Names, font: &crate::words::Font, size: (i32, i32), ground: Ground, these: &[usize], shy: f64) -> Vec<(usize, Vec<Said>, usize)> {
        let gives = top.things.gives.as_ref().unwrap();
        let texts: HashMap<u32, (String, u8)> = gives.items.iter().filter_map(|(i, item)| Some((*i, (names.labels()[usize::from(names.of(*i)?)].text.clone(), item.quality)))).collect();
        let taken = Taken::default();
        taken.scene(top, Some(&names));
        let mut reader = Reader { names: Some(Tongue { code: "en".into(), items: gives.items.clone(), names: Some(names), made: Instant::now(), asked: Instant::now() }), ..Reader::default() };
        let (began, done) = (taken.began, done(&[]));
        let time = |t: f64| began + Duration::from_secs_f64(t);
        taken.watched(time(0.0), true);
        these.iter().enumerate().map(|(n, &thing)| {
            let (t, sort) = (top.things.all[thing], top.things.sort(thing).unwrap());
            // there in three seconds, a second's wait, and on
            let (press, turn) = (10.0 + 12.0 * n as f64, n as f64 * 2.4);
            let away = sort.reach * shy;
            let at = |s: f64| { let far = away + 4.0 * (press - 0.5 - s).max(s - press - 0.5).max(0.0); (t.x + far * turn.cos(), t.z + far * turn.sin()) };
            if !sort.itself {
                taken.key(time(press));
            }
            let first = press + sort.takes + sort.opens + 0.25;
            let rows: Vec<(f64, f64, Row)> = sort.rows.iter().enumerate().map(|(k, i)| {
                let (text, quality) = texts.get(i).cloned().unwrap_or(("?".into(), gives.items[i].quality));
                (first + 0.07 * k as f64, first + 2.9 - 0.3 * k as f64, row(k, quality, &text))
            }).collect();
            let (mut said, mut looks, mut look, mut walked) = (vec![], 0, press - 3.0, press - 3.0);
            reader.stood = None;
            while look < press + 8.0 {
                while walked < look {
                    taken.there(time(walked), top, at(walked), 1, size);
                    walked += 0.05;
                }
                let words = reader.stood.is_some();
                let part = crate::part::given(size, if words { rows::words_part(size) } else { rows::bars_part(size) });
                let stand: Vec<Row> = rows.iter().filter(|r| look >= r.0 && look < r.1).map(|r| Row { strong: ((look - r.0) / 0.2).min(1.0) as f32, ..r.2.clone() }).collect();
                let bars = reader.look(&taken, &picture(font, size, part, &stand, ground, n as u64), part, size, time(look), words);
                if words && !bars && stand.is_empty() {
                    reader.stood = None;
                }
                looks += usize::from(words);
                look += if bars && !words { 0.06 } else if words { 0.17 } else { 0.25 };
                said.extend(taken.judge_at(time(look), top, &done));
            }
            (thing, said, looks)
        }).collect()
    }

    /// The whole way from the picture to what is said: a stump's three rows and a plant's one, each the right thing's.
    #[test]
    fn what_the_list_shows_is_told_of_the_things_it_came_from() {
        let sort = |id: i64, chest: bool, action: i64, itself: bool, reach: f64, rows: &[u32]| Sort { chest, id, action, itself, reach, takes: 0.0, opens: 0.0, rows: rows.to_vec(), more: false };
        let sorts = vec![sort(7, true, 25, false, 2.0, &[100, 101, 102]), sort(8, false, 1, false, 2.0, &[103]), sort(9, true, 781, true, 20.0, &[100, 102])];
        let words = ["coral branch", "Voxel coin", "amber", "chamomile Rice"];
        let items: HashMap<u32, Item> = (0..4).map(|i| (100 + i, Item { quality: 4, name: i })).collect();
        let gives = Arc::new(Gives { sorts, items, names: vec![0, 1, 2, 3] });
        let place = [(0u16, 100.0, 100.0), (1, 140.0, 100.0), (0, 180.0, 100.0), (2, 260.0, 100.0), (1, 300.0, 100.0)];
        let region = &REGIONS[0];
        let pins = place.iter().enumerate().map(|(i, p)| { let (x, y) = region.to_art((p.1, p.2)); Pin { x: x as f32, y: y as f32, ..pin(&i.to_string(), None) } }).collect();
        let mut w = World::of(region, pins, vec![]);
        w.things = Things { gives: Some(gives), all: Arc::new(place.iter().enumerate().map(|(i, p)| Thing { id: 50 + i as i64, x: p.1, z: p.2, height: 0.0, sort: p.0 }).collect()), pins: (0..5).map(|i| (i, i)).collect() };
        let w = Arc::new(w);
        for size in [(1280, 720), (1920, 1080), (3840, 2160)] {
            for (thing, said, _) in takes(&w, crate::rows::tests::names(&words, &[], 4), &crate::words::tests::made(), size, Ground::Calm, &[0, 1, 2, 3, 4], 0.5) {
                let marks: Vec<i64> = said.iter().flat_map(|s| &s.mark).map(|m| m.id).collect();
                assert_eq!(marks, [50 + thing as i64], "{size:?}: {}", said.iter().map(Said::line).collect::<Vec<_>>().join(" | "));
            }
        }
    }

    /// By hand (`OW_DATA`: a copy of the plug-in's data folder; the installed game's own letters and names in `OW_CODE`):
    /// `OW_THINGS` things of each world, every way of being taken among them, at three sizes over three grounds.
    #[test]
    #[ignore]
    fn things_of_the_real_worlds_are_told_by_hand() {
        let data = std::path::PathBuf::from(std::env::var("OW_DATA").unwrap());
        let code = std::env::var("OW_CODE").unwrap_or("en".into());
        let many: usize = std::env::var("OW_THINGS").ok().and_then(|n| n.parse().ok()).unwrap_or(60);
        let pm = alogs_gamedata::gamedata::find_game_data(Some(&crate::follow::player_log())).expect("the game");
        let letters = crate::scenes::Bundles::game_data(&pm).unwrap();
        for (n, r) in REGIONS.iter().enumerate() {
            let Some(top) = crate::world::kept_pins(&data, r).map(Arc::new).filter(|w| w.things.gives.is_some()) else { continue };
            let gives = top.things.gives.clone().unwrap();
            for (size, ground) in [((1280, 720), Ground::Busy), ((1920, 1080), Ground::Busy), ((3840, 2160), Ground::Bright)] {
                let names = Names::new(&code, &pm, &gives).unwrap();
                let all: std::collections::HashSet<char> = names.labels().iter().flat_map(|l| l.text.chars()).chain("x0123456789".chars()).collect();
                let font = crate::words::Font::rows(&letters, &code, &all).unwrap();
                // (each way of being taken in turn: the many plants would crowd out the rest)
                let mut by: std::collections::BTreeMap<(bool, i64), Vec<usize>> = Default::default();
                for t in (0..top.things.all.len()).filter(|t| top.things.pins_of(*t).next().is_some()) {
                    let s = top.things.sort(t).unwrap();
                    by.entry((s.chest, s.action)).or_default().push(t);
                }
                if by.is_empty() {
                    continue;
                }
                let these: Vec<usize> = (0..many * 4).filter_map(|i| { let l = by.values().nth(i % by.len())?; l.get((i / by.len()) * 7919 % l.len()).copied() }).fold(vec![], |mut v, t| { if !v.contains(&t) && v.len() < many { v.push(t) } v });
                let began = Instant::now();
                let out = takes(&top, names, &font, size, ground, &these, 0.6);
                let (mut right, mut waits, mut chests, mut wrong, mut none) = (0, 0, 0, vec![], vec![]);
                for (t, said, _) in &out {
                    let marks: Vec<i64> = said.iter().flat_map(|s| &s.mark).map(|m| m.id).collect();
                    let id = top.things.all[*t].id;
                    let line = || said.iter().map(Said::line).collect::<Vec<_>>().join(" | ");
                    if marks == [id] { right += 1 } else if !marks.is_empty() { wrong.push(format!("{id}: {}", line())) } else if said.iter().any(|s| s.why == Why::Chest) { chests += 1 }
                        else if said.iter().any(|s| s.why == Why::Waits) { waits += 1 } else { none.push(format!("{id} {:?}: {}", top.things.sort(*t).unwrap(), line())) }
                }
                println!("{} {size:?} {ground:?}: of {} things {right} told, {waits} wait, {chests} chests, {} wrong, {} nothing; {:.1} s, {} looks at the words", REGIONS[n].name, out.len(), wrong.len(), none.len(), began.elapsed().as_secs_f64(), out.iter().map(|o| o.2).sum::<usize>());
                wrong.iter().chain(&none).take(12).for_each(|l| println!("    {}", &l[..l.len().min(420)]));
            }
        }
    }

    /// A fault in this part, which only writes a log so far, takes nothing else with it: not the thread it came up in, not
    /// the others that use it.
    #[test]
    fn a_fault_ends_this_part_alone() {
        let taken = Taken::default();
        assert_eq!(taken.with(|k| k.scene), 0);
        assert_eq!(taken.with(|_| -> usize { panic!("a fault made for this test") }), 0);
        assert!(taken.off.load(Ordering::Relaxed));
        let w = Arc::new(world(0, vec![pin("a", None)], &[(0, 0)]));
        taken.there(Instant::now(), &w, (1.0, 1.0), 1, (1920, 1080));
        taken.key(Instant::now());
        taken.marked(&w, &[0], Some(By::Hand));
        assert!(taken.judge(&w, &Done::default()).is_empty() && !taken.with(|k| k.has(&w)));
    }
}
