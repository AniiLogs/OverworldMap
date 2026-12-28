//! Where the player is: which world from the game's log, the minimap from aLogs' shared capture, the way they face and
//! the arrow from Sanctum Helper's reader, and their place on the map (place.rs). Thirty pictures a second; the drawing
//! glides between them (draw.rs).

use crate::place::{self, Fit, Found};
use crate::track::{Answer, Track};
use crate::trail::{Step, Trail};
use crate::world::{self, Region, World};
use alogs_gamelog::{LogWatcher, SystemClock, scene_of};
use alogs_sanctum::capture::GameWindow;
use alogs_sanctum::cv::Mat;
use alogs_sanctum::detectors::{self, Anchor, RegionF};
use alogs_sanctum::engine::heading::{AngleFilter, HeadingSmoother};
use alogs_sanctum::shared_capture;
use alogs_sanctum::vision::{self, HeadingDetector, P2};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const LOOK: Duration = Duration::from_millis(33);
/// The minimap on a 1080p screen, as Sanctum Helper has it.
const MINIMAP: RegionF = RegionF { x: 75.0, y: 32.0, w: 210.0, h: 210.0 };

/// What the drawing needs.
#[derive(Clone, Default)]
pub struct Seen {
    pub world: Option<Arc<World>>,
    /// The game's picture on the screen (x, y, w, h), while it is in front.
    pub client: Option<(i32, i32, i32, i32)>,
    pub place: Option<P2>,
    /// Map pixels a second.
    pub speed: P2,
    /// When the picture the place was read from was taken.
    pub at: Option<Instant>,
    /// The way the player faces and the camera looks, degrees clockwise from north.
    pub heading: Option<f64>,
    pub camera: Option<f64>,
    pub screen_copy: bool,
    /// When the game's minimap was last seen on the screen. (The place is kept a little longer: 1.5 s after a menu
    /// opened over a player standing still.)
    pub minimap: Option<Instant>,
}

/// The minimap not seen for one look, or two, is there still. (At the pace of "Lighter", a turn every 50 ms, the arrow
/// missed twice is seen again 250 ms after it was last, and that is told once the turn's work is done.)
const MINIMAP_UP: Duration = Duration::from_millis(300);

impl Seen {
    /// The shortcuts count: the player is followed, and the game's minimap is up now. In a menu, on the full map or in
    /// a talk the same buttons are the game's alone.
    pub fn playing(&self, now: Instant) -> bool {
        self.client.is_some() && self.place.is_some() && self.minimap.is_some_and(|t| now.saturating_duration_since(t) <= MINIMAP_UP)
    }
}

/// The player last followed: where, and the game's minimap there as it was on the screen. Kept while the game is behind
/// another window, such as aLogs with the page that shows it (preview.rs).
#[derive(Clone)]
pub struct Last {
    pub world: Arc<World>,
    pub at: P2,
    pub client: (i32, i32, i32, i32),
    pub minimap: Mat,
    pub when: Instant,
}

/// For the page.
#[derive(Clone, Default)]
pub struct Report {
    pub game: bool,
    pub capture: bool,
    pub region: Option<&'static str>,
    pub state: &'static str,
    pub loading: Option<String>,
    pub error: Option<String>,
    /// How far off the map's art is from the minimap where the player is, in grey levels (place.rs Fit).
    pub off: f64,
    pub places: u32,
    pub looks: u32,
    pub place_ms: f64,
    pub look_ms: f64,
    /// What the game's own map said last.
    pub said: Option<P2>,
    /// Where the player is, in the game's own metres as its map writes them.
    pub at: Option<(i32, i32)>,
}

#[derive(Default)]
pub struct Shared {
    /// Reads the game with another window in front too (`--try`, a look by hand).
    pub behind: AtomicBool,
    pub quit: AtomicBool,
    /// The page has the map unlocked: shown over the game's window even with aLogs in front, to be dragged.
    pub placing: AtomicBool,
    /// The game's picture on the screen, in front or not (the follower keeps it).
    pub window: Mutex<Option<(i32, i32, i32, i32)>>,
    pub seen: Mutex<Seen>,
    pub last: Mutex<Option<Last>>,
    pub report: Mutex<Report>,
    /// The world whose map is loaded (the player found on it or not yet).
    pub world: Mutex<Option<Arc<World>>>,
    /// The world with what the site and the game have brought since it was loaded as it was kept (`start`).
    pub renewed: Mutex<Option<World>>,
    /// Pins the player marked on the map (its right-click menu): the map's id, the pin's key, collected or not.
    pub marking: Mutex<Vec<(&'static str, String, bool)>>,
    /// Seen ticked by the game: the world, its pins, and by what (for the log). And a Bloom Branch the player travelled to.
    pub ticked: Mutex<Vec<(Arc<World>, Vec<usize>, &'static str)>>,
    /// Picked up by the game's prompt (prompt.rs): the map's id, and what.
    pub picked: Mutex<Vec<(&'static str, crate::prompt::Picked)>>,
    /// What the pictures of the prompts showed in the last seconds, for the log (prompt.rs `pictures`).
    pub glimpses: Mutex<Vec<crate::prompt::Glimpse>>,
    /// What the prompts named, for the main loop, which knows what is marked: it says how high the player is (prompt.rs height).
    pub offered: Mutex<Vec<Offered>>,
    /// What the main loop says for the pickups: something that can be marked is about the player, who is on this map and
    /// so high (None: not known).
    pub to_pick_up: AtomicBool,
    /// Something picked up that is back nobody knows when lies about the player: its prompt says that it is.
    pub grey_near: AtomicBool,
    pub height: Mutex<Option<(&'static str, f32)>>,
    /// Pins the game's minimap shows as on another level (ticks.rs): the map's id and the pin's key.
    pub other: Mutex<std::collections::HashSet<(&'static str, String)>>,
    /// The game's ticks on its minimap mark what was collected (the settings' switch).
    pub ticks: AtomicBool,
    /// The game's list of pickups marks what it shows (the settings' switch).
    pub listed: AtomicBool,
    /// The game's window: given the keyboard back after the map's menu.
    pub game: std::sync::atomic::AtomicUsize,
    /// Our pins over the game's own full map (the settings' switch), and what it shows (fullmap.rs).
    pub full_map: AtomicBool,
    pub full: Arc<Mutex<Option<crate::fullmap::Shown>>>,
    /// When the game's map last went from under the pins: no view of a picture from before that is shown.
    pub went: Arc<Mutex<Option<Instant>>>,
    /// Since when the game's map may be open (the minimap went), for as long as it may be.
    pub opens: Arc<Mutex<Option<Instant>>>,
    /// Our pins over the full map are in none of the pictures it is read from (told as they are put there).
    pub kept_out: Arc<AtomicBool>,
    /// The place to teleport to that was clicked last on the game's map: the world's id, the place, and when.
    pub aimed: Mutex<Option<(&'static str, P2, Instant)>>,
    /// The pins drawn over the full map of late (draw.rs `Over`): since when, where on the game's picture, and how
    /// far around each is drawn. The watch leaves those places out of its pictures (fullmap.rs `Picture::without`).
    pub over: Mutex<Vec<(Instant, Arc<Vec<(f32, f32)>>, f32)>>,
    /// The game's map is being dragged with the mouse, and goes with it (tracker.rs), or is followed by glances.
    pub dragging: AtomicBool,
    /// Where the pins have the map now (tracker.rs), and when: a look follows on from there when it is not where the
    /// last look had it (after a stroke the map is half a picture on).
    pub near: Mutex<crate::fullmap::Near>,
    /// The watch saw the map's picture change, before any look at it: it may be moving (glances begin).
    pub stir: AtomicBool,
    /// The game's list of what was just picked up, and what it came from (taken.rs).
    pub taken: crate::taken::Taken,
}

impl Shared {
    /// Something the player did in the game or on the map waits for the main loop.
    pub fn done_something(&self) -> bool {
        !self.picked.lock().unwrap().is_empty() || !self.marking.lock().unwrap().is_empty() || !self.ticked.lock().unwrap().is_empty()
    }
}

pub fn player_log() -> PathBuf {
    PathBuf::from(std::env::var_os("USERPROFILE").unwrap_or_default()).join(r"AppData\LocalLow\Aniimo\Aniimo\Player.log")
}

/// The player's arrow and the camera's cone on the minimap, read and smoothed as Sanctum Helper does. (Its own loop also
/// takes the cone for the arrow, for a player twined with an egg; here only the arrow itself says the minimap shows.)
struct Facing {
    arrows: HeadingDetector,
    smooth: HeadingSmoother,
    cone: AngleFilter,
    heading: Option<(f64, Instant)>,
    camera: Option<(f64, Instant)>,
    /// The way the camera looks in the last picture itself.
    seen: Option<f64>,
    retry: Instant,
    /// When the arrow was last looked for and not seen.
    missed: Option<Instant>,
    /// The minimap's middle (`middle`) in which a look with nothing known last saw no arrow.
    empty: Option<Vec<u8>>,
}

/// The middle of the minimap's picture, where the player's arrow is: all the arrow's reader looks at (24 pixels each
/// way at 1080p) and two more around it.
fn middle(mm: &Mat, ui: f64) -> Vec<u8> {
    let half = (24.0 * ui) as usize + 2;
    let (cx, cy) = (mm.w / 2, mm.h / 2);
    let (x0, x1, y0, y1) = (cx.saturating_sub(half), (cx + half).min(mm.w), cy.saturating_sub(half), (cy + half).min(mm.h));
    (y0..y1).flat_map(|y| mm.data[(y * mm.w + x0) * mm.c..(y * mm.w + x1) * mm.c].iter().copied()).collect()
}

impl Facing {
    fn new(assets: &Path) -> Facing {
        Facing { arrows: HeadingDetector::new(&assets.join("player_arrow.png"), assets), smooth: HeadingSmoother::default(), cone: AngleFilter::default(),
            heading: None, camera: None, seen: None, retry: Instant::now(), missed: None, empty: None }
    }

    fn read(&mut self, mm: &Mat, ui: f64) {
        let now = Instant::now();
        let fresh = self.heading.filter(|h| h.1.elapsed() < Duration::from_millis(500));
        // without a hint it looks at every direction: 2.3 ms at 4K (arrow_cost, 21 Dec 2026), so every other picture.
        // (Twice a second before 0.5.6: the minimap back after a loading screen was noticed up to half a second late.)
        if now >= self.retry {
            // the very same middle as the last one that had no arrow in it has none again: not looked at (a menu, the
            // full map or a loading screen standing still; the look is all of a covered minimap's cost)
            let middle = if fresh.is_none() { Some(middle(mm, ui)) } else { None };
            if middle.is_some() && middle == self.empty {
                crate::cost::count("arrow: same picture, not looked for");
                self.retry = now + Duration::from_millis(60);
                self.missed = Some(now);
            } else {
                match self.arrows.detect(mm, ui, fresh.map(|h| h.0)) {
                    Some(h) => {
                        if fresh.is_none() {
                            self.smooth.reset();
                        }
                        self.heading = Some((self.smooth.next(h, now, 0.06), now));
                        self.empty = None;
                    }
                    None => {
                        self.retry = now + Duration::from_millis(60);
                        self.missed = Some(now);
                        // only a look with nothing known says the same for the same picture
                        self.empty = middle;
                    }
                }
            }
        }
        // the camera's cone is on the minimap with the arrow, and looked for only with it
        self.seen = if self.arrow() { place::camera(mm, self.seen) } else { None };
        if let Some(c) = self.seen {
            let c = if self.camera.is_some_and(|c| c.1.elapsed() < Duration::from_secs(1)) { self.cone.next(c, now) } else { self.cone.reset(c, now) };
            self.camera = Some((c, now));
        }
    }

    /// Seen in the last look itself.
    fn seen_now(&self) -> bool {
        self.heading.is_some_and(|h| self.missed.is_none_or(|m| h.1 > m))
    }

    fn arrow(&self) -> bool {
        self.heading.is_some_and(|h| h.1.elapsed() < Duration::from_millis(400))
    }
}

/// The world being loaded or followed.
enum Map {
    None,
    Loading(&'static Region, JoinHandle<Result<World, String>>),
    /// Failed: tried again later.
    Failed(&'static Region, Instant),
    Ready(Arc<World>),
}

impl Map {
    fn region(&self) -> Option<&'static Region> {
        match self {
            Map::None => None,
            Map::Loading(r, _) | Map::Failed(r, _) => Some(r),
            Map::Ready(w) => Some(w.region),
        }
    }

    fn busy(&self) -> bool {
        matches!(self, Map::Loading(_, h) if !h.is_finished())
    }
}

/// The place the game's own map said on this world's art; None when it is off it. Which of the two worlds on the one map
/// is the world looked at (`checked` tries both).
pub(crate) fn said_at(world: &World, (x, z): P2) -> Option<P2> {
    let said = if world.region.scene == 3003 { (x - SHARED.0, z - SHARED.1) } else { (x, z) };
    let at = world.region.to_art(said);
    (at.0 >= 0.0 && at.1 >= 0.0 && at.0 < world.art.w as f64 && at.1 < world.art.h as f64).then_some(at)
}

const SHARED: P2 = crate::world::SHARED;

/// A place of a world's art in the game's own metres, as its map writes them.
fn metres(world: &World, p: P2) -> (i32, i32) {
    let (x, z) = world.region.to_game(p);
    let (x, z) = if world.region.scene == 3003 { (x + SHARED.0, z + SHARED.1) } else { (x, z) };
    (x.round() as i32, z.round() as i32)
}

/// Numbers for looking into a wrong place afterwards, in the plug-in's own log.txt on this PC: what each search of the
/// whole map said, each jump of the place shown, and the game's own map's coordinates against the place had. Places are in
/// the game's metres; nothing of the player's account, name or pictures.
#[derive(Default)]
pub(crate) struct Trace {
    /// The place shown last, and when.
    last: Option<(P2, Instant)>,
    told: Option<Instant>,
    unsure: Option<Instant>,
    /// The map the place shown last was on.
    map: &'static str,
    /// Since when no place is shown while one was, and why.
    hidden: Option<(Instant, &'static str)>,
    /// How often the game's map said a place, and how often the place had was further off than APART.
    maps: u32,
    apart: u32,
    /// What the game's map said when a line was last written of it (the world, the place, whether one was had), and when.
    said: Option<((i64, (i64, i64), bool), Instant)>,
}


/// The game's map and the place had differ by more than this many metres: counted (the map writes whole metres).
const APART: f64 = 6.0;

impl Trace {
    pub(crate) fn write(line: String) {
        crate::proof::line(&line);
    }

    fn at(world: &World, p: Option<P2>) -> String {
        p.map_or("-".into(), |p| { let (x, z) = metres(world, p); format!("{x},{z}") })
    }

    /// A search of the whole map and what came of it; the unsure ones every other second at most.
    fn searched(&mut self, world: &World, found: Option<(Found, f64)>, answer: Answer, had: Option<P2>, took: Duration, now: Instant) {
        if !matches!(answer, Answer::Found) && self.unsure.replace(now).is_some_and(|t| now.saturating_duration_since(t) < Duration::from_secs(2)) {
            return;
        }
        let said = found.map_or("nothing".into(), |(f, zoom)| format!("at {} off {:.2} next {:.2} held {:.2} sure {} zoom {zoom}", Trace::at(world, Some(f.at)), f.off, f.next, f.held, u8::from(f.sure())));
        Trace::write(format!("place search {} {answer:?} {said} had {} after {} ms", world.region.scene, Trace::at(world, had), took.as_millis()));
    }

    /// The place shown now: a line every ten seconds, and one for each jump further than anyone rides.
    fn shown(&mut self, world: &World, place: Option<P2>, track: &Track, now: Instant) {
        let Some(p) = place else { return };
        // on another map (into a cave, out of one) the place isn't comparable
        if let Some((before, when)) = self.last.filter(|_| self.map == world.region.id) {
            let (gone, dt) = ((p.0 - before.0).hypot(p.1 - before.1), now.saturating_duration_since(when).as_secs_f64());
            if gone > 8.0 + place::FASTEST * dt.min(5.0) {
                Trace::write(format!("place jump {} from {} to {} by {:.0} m after {dt:.2} s", world.region.scene, Trace::at(world, Some(before)), Trace::at(world, Some(p)), gone / world.region.metre));
            }
        }
        (self.last, self.map) = (Some((p, now)), world.region.id);
        if self.told.is_none_or(|t| now.saturating_duration_since(t) >= Duration::from_secs(10)) {
            self.told = Some(now);
            Trace::write(format!("place shown {} at {} off {:.2} held {:.2} speed {:.1} m/s", world.region.scene, Trace::at(world, Some(p)), track.off, track.held(), track.speed.0.hypot(track.speed.1) / world.region.metre));
        }
    }

    /// The place stops being shown, and why; or shows again, after how long.
    /// `mm`: the minimap as it was then, kept as proof while Diagnostic mode is on (proof.rs).
    fn hides(&mut self, world: &World, shown: bool, why: &'static str, track: &Track, now: Instant, mm: Option<&Mat>) {
        match (shown, self.hidden) {
            (true, Some((since, first))) => {
                self.hidden = None;
                Trace::write(format!("place back {} after {} ms (hidden first: {first}; last: {})", world.region.scene, now.saturating_duration_since(since).as_millis(), track.why));
            }
            (false, None) if self.last.is_some_and(|(_, t)| now.saturating_duration_since(t) < Duration::from_secs(2)) => {
                self.hidden = Some((now, why));
                Trace::write(format!("place hidden {}: {why}; off {:.2} held {:.2} speed {:.1} m/s", world.region.scene, track.off, track.held(), track.speed.0.hypot(track.speed.1) / world.region.metre));
                if let Some(m) = mm {
                    crate::proof::keep("minimap-lost", format!("the minimap when the place on {} was hidden: {why}", world.region.name), m);
                }
            }
            _ => {}
        }
    }

    /// The game's own map said where the player is: against the place had, shown `age` ago.
    fn map_said(&mut self, world: &World, said: P2, had: Option<P2>, age: Option<Duration>) {
        self.maps += 1;
        let apart = said_at(world, said).zip(had).map(|(s, h)| (s.0 - h.0).hypot(s.1 - h.1) / world.region.metre);
        self.apart += u32::from(apart.is_some_and(|a| a > APART));
        // the same words again (the map left open says them once a second: 400 KB an hour): every half minute
        let now = (world.region.scene, (said.0.round() as i64, said.1.round() as i64), had.is_some());
        if self.said.is_some_and(|(what, when)| what == now && when.elapsed() < Duration::from_secs(30)) {
            return;
        }
        self.said = Some((now, Instant::now()));
        Trace::write(format!("place map {} says {:.0},{:.0} had {} shown {} s ago apart {} m; so far {} said, {} apart", world.region.scene, said.0, said.1, Trace::at(world, had),
            age.map_or("-".into(), |a| format!("{:.1}", a.as_secs_f64())), apart.map_or("-".into(), |a| format!("{a:.0}")), self.maps, self.apart));
    }

    /// What the minimap made of the place the map said, once it showed again.
    fn map_checked(world: &World, said: P2, what: &str, fit: Option<Fit>) {
        Trace::write(format!("place map {} said {:.0},{:.0}: {what}{}", world.region.scene, said.0, said.1, fit.map_or(String::new(), |f| format!(", the minimap there at {} off {:.2} held {:.2}", Trace::at(world, Some(f.at)), f.off, f.held))));
    }
}

/// The worlds the log's unnumbered spaces (Astra's rooms, shared lines) were found in, kept in `spaces.json`: the same
/// room comes back with the same id, so its world is shown at once. Their ids say nothing of the world: in one evening
/// two `axp…` rooms were Astra and one Breezy Plains, two `ayi…` ones Whisperwake.
struct Spaces {
    file: PathBuf,
    seen: Vec<(String, i64)>,
}

impl Spaces {
    const KEPT: usize = 300;

    fn open(data: &Path) -> Spaces {
        let file = data.join("spaces.json");
        let seen = std::fs::read(&file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        Spaces { file, seen }
    }

    fn world(&self, space: Option<&str>) -> Option<i64> {
        let space = space?;
        self.seen.iter().rev().find(|(id, _)| id == space).map(|(_, scene)| *scene)
    }

    /// The player found in `scene` while in `space` (only unnumbered spaces are kept: a numbered one names its world).
    fn found(&mut self, space: Option<&str>, scene: i64) {
        let Some(space) = space.filter(|s| scene_of(Some(s)).is_none()) else { return };
        if self.seen.last().is_some_and(|(id, s)| id == space && *s == scene) {
            return;
        }
        self.seen.retain(|(id, _)| id != space);
        self.seen.push((space.to_string(), scene));
        let over = self.seen.len().saturating_sub(Self::KEPT);
        self.seen.drain(..over);
        if let Ok(text) = serde_json::to_string(&self.seen) {
            let _ = std::fs::write(&self.file, text);
        }
    }
}

/// Which worlds to look for the player in: the one the log names by number, else the one its bundle of scenes holds
/// (`told`), else (neither said) all of them: the one this space was found in before first (`known`), then the last one
/// found.
fn candidates(space: Option<&str>, instance: bool, found: Option<&'static Region>, known: Option<i64>, told: Option<&'static Region>) -> Vec<&'static Region> {
    let scene = scene_of(space);
    if instance || space.is_none() {
        return vec![];
    }
    if let Some(s) = scene {
        return world::region_of_space(s).into_iter().collect();
    }
    // the game's own bundle of scenes for this space (scenes.rs): that world and no other
    if let Some(r) = told {
        return vec![r];
    }
    let mut all: Vec<&'static Region> = world::REGIONS.iter().collect();
    all.sort_by_key(|r| (known != Some(r.scene), found.is_none_or(|f| f.scene != r.scene)));
    all
}

/// Whether the map shown (its scene) can stay: it is one of the worlds the player may be in; and just after entering
/// another space, the likeliest of them (a room found in Astra before is shown Astra's map at once, not the world just
/// left, whose minimap search would only fail first).
fn map_fits(shown: Option<i64>, wanted: &[&'static Region], new_space: bool) -> bool {
    match (shown, new_space) {
        (Some(s), true) => wanted.first().is_some_and(|r| r.scene == s),
        (Some(s), false) => wanted.iter().any(|r| r.scene == s),
        (None, _) => false,
    }
}

/// A load-in timed for log.txt: from the minimap coming back (after a loading screen, or any menu that covered it for a
/// while) to the place shown again, and what that time went on. One line each, in milliseconds since the minimap's
/// return.
#[derive(Default)]
struct LoadIn {
    /// Since when the player's arrow is not seen.
    gone: Option<Instant>,
    /// Another space was entered meanwhile, and how its world was known.
    entered: Option<Instant>,
    how: &'static str,
    /// The world's map was ready (loaded).
    ready: Option<Instant>,
    /// The arrow seen again after being gone, and the last look that didn't see it (it came back between the two).
    back: Option<(Instant, Option<Instant>)>,
    steps: Vec<(Instant, &'static str)>,
}

impl LoadIn {
    /// Shorter than this without the arrow is no load-in (a menu opened and closed, a hit).
    const GONE: Duration = Duration::from_millis(1500);

    fn entered(&mut self, now: Instant) {
        (self.entered, self.ready, self.back) = (Some(now), None, None);
        self.steps.clear();
    }

    fn minimap(&mut self, arrow: bool, missed: Option<Instant>, now: Instant) {
        if !arrow {
            self.gone.get_or_insert(now);
            if self.back.take().is_some() {
                self.steps.clear();
            }
        } else if self.back.is_none()
            && let Some(gone) = self.gone.take()
            && (now.saturating_duration_since(gone) >= Self::GONE || self.entered.is_some())
        {
            self.back = Some((now, missed.filter(|m| *m >= gone)));
            self.steps.clear();
        }
    }

    fn step(&mut self, now: Instant, what: &'static str) {
        if self.back.is_some() && self.steps.len() < 12 {
            self.steps.push((now, what));
        }
    }

    fn shown(&mut self, world: &World, now: Instant) {
        let Some((back, missed)) = self.back.take() else { return };
        let ms = |t: Instant| t.saturating_duration_since(back).as_millis();
        let before = |t: Instant| back.saturating_duration_since(t).as_millis();
        let steps: Vec<String> = self.steps.drain(..).map(|(t, what)| format!("{what} +{}", ms(t))).collect();
        let entered = self.entered.take().map_or(String::new(), |e| {
            format!("; a new space {} ms before, its world from {}, its map ready {}", before(e), self.how, self.ready.map_or("?".to_string(), |r| if r <= back { format!("{} ms before", before(r)) } else { format!("{} ms after", ms(r)) }))
        });
        Trace::write(format!("load-in {}: shown {} ms after the minimap came back (seen back within {} ms){entered}; {}", world.region.scene, ms(now), missed.map_or("?".to_string(), |m| before(m).to_string()), steps.join(", ")));
    }
}

/// The world the player was in last, its map begun with as the plug-in starts: which world it is now is known 0.15 to
/// 0.2 s later, and is that one nearly always.
static AHEAD: Mutex<Option<(&'static str, JoinHandle<Option<World>>)>> = Mutex::new(None);

/// The file that says which; and on a second line the map and the place on it shown last (`Place`).
fn last_world(data: &Path) -> PathBuf {
    data.join("last-world.txt")
}

/// Where the player was shown last: which map (a world's or a floor's id), and the place on its art. Kept every few
/// seconds, so that the first look after a start asks there first (as after a menu): the whole map looked through said
/// it before, 0.18 to 0.33 s later (23 Dec 2026).
#[derive(Default)]
struct Place {
    file: PathBuf,
    kept: Option<(String, P2, Instant)>,
}

impl Place {
    /// The one kept before this start.
    fn before(data: &Path) -> Option<(String, P2)> {
        let text = std::fs::read_to_string(last_world(data)).ok()?;
        let mut line = text.lines().nth(1)?.split_whitespace();
        let (id, x, y): (_, f64, f64) = (line.next()?, line.next()?.parse().ok()?, line.next()?.parse().ok()?);
        (x.is_finite() && y.is_finite()).then(|| (id.to_string(), (x, y)))
    }

    fn keep(&mut self, top: &World, on: &World, p: P2, now: Instant) {
        let same = self.kept.as_ref().is_some_and(|(id, at, when)| {
            let still = id == on.region.id && (at.0 - p.0).hypot(at.1 - p.1) < 3.0;
            still || id == on.region.id && now.saturating_duration_since(*when) < Duration::from_secs(4)
        });
        if !same {
            let _ = std::fs::write(&self.file, format!("{}\n{} {:.1} {:.1}\n", top.region.id, on.region.id, p.0, p.1));
            self.kept = Some((on.region.id.to_string(), p, now));
        }
    }
}

fn load_ahead(data: &Path) {
    let Some(r) = std::fs::read_to_string(last_world(data)).ok().and_then(|text| world::REGIONS.iter().find(|r| Some(r.id) == text.lines().next().map(str::trim))) else { return };
    let data = data.to_path_buf();
    *AHEAD.lock().unwrap() = Some((r.id, std::thread::spawn(move || world::kept(&data, r))));
}

pub fn run(sh: Arc<Shared>, data: PathBuf, assets: PathBuf) {
    load_ahead(&data);
    // side by side with the map's loading: the arrows to look for take 60 ms to make, the game's folder 30 ms to find
    let mut arrows = Some({
        let assets = assets.clone();
        std::thread::spawn(move || Facing::new(&assets))
    });
    let game_data = std::thread::spawn(|| alogs_gamedata::gamedata::find_game_data(Some(&player_log())).and_then(|pm| crate::scenes::Bundles::game_data(&pm)));
    let (mut before, mut last_place) = (Place::before(&data), Place { file: last_world(&data), kept: None });
    let mut log = LogWatcher::new(player_log(), Box::new(SystemClock));
    let mut egg = alogs_sanctum::game_log::GameLog::new(Some(player_log()));
    let (mut log_at, mut log_pos, mut space) = (None::<Instant>, None, None::<String>);
    // just entered another space: its likeliest world (candidates' first) is shown, not the map of the one left
    let mut new_space = false;
    // the event times (World::turns) seen to already
    let mut event_seen = None::<i64>;
    // the worlds unnumbered spaces were found in; and whether the player was found yet in the space entered last (until
    // then a search that fails moves on to the next world at once)
    let mut spaces = Spaces::open(&data);
    {
        let data = data.clone();
        std::thread::spawn(move || {
            std::thread::sleep(AFTER_FIRST * 2);
            crate::cost::spent("maps made ready", || world::warm(&data))
        });
    }
    let mut found_here = false;
    let mut watch = crate::fullmap::Maps::new(sh.went.clone(), sh.opens.clone(), sh.kept_out.clone());
    // the world of the space entered, as the game's bundles say it (scenes.rs)
    let mut named = crate::scenes::Named::new(player_log());
    let mut bundles = crate::scenes::Bundles::new(game_data.join().ok().flatten()).kept_in(data.join("bundles.txt"));
    let mut told: Option<&'static Region> = None;
    let mut load_in = LoadIn::default();
    // where players turn up after a loading screen: asked since the minimap came back so many times (arrive.rs)
    let mut arrivals = crate::arrive::Arrivals::open(&data);
    let (mut spots, mut spots_asked) = (None::<(Arc<World>, Vec<P2>)>, 0u32);
    // the minimap as it was when the place was last read, and how many looks since saw something else there (sight.rs)
    let (mut sight, mut unlike) = (None::<Vec<[u8; 3]>>, 0u32);
    let mut game = GameWindow::default();
    let mut game_at = None::<Instant>;
    let mut map = Map::None;
    let mut found_in: Option<&'static Region> = None;
    let mut track = Track::default();
    let mut trace = Trace::default();
    // a search of the whole map: of the world followed, and while lost of the floors (or the world) the player may have
    // gone into; which of them was sure first
    #[allow(clippy::type_complexity)]
    let mut search: Option<(i64, Instant, Vec<Arc<World>>, JoinHandle<Option<(usize, (Found, f64))>>)> = None;
    // the cave, interior or floor followed now (World::floors); None on the world's own map
    let mut inside: Option<Arc<World>> = None;
    // what the game's own map said last (mapcoord.rs), being read, and when it was last looked at
    let mut said: Option<(P2, Instant)> = None;
    // the last place shown and on which map; and how many looks have asked whether the player is still there since
    // the minimap came back
    let mut last_shown: Option<(P2, Instant, Arc<World>)> = None;
    // and where they were these last seconds: what tells of a pickup comes late (trail.rs)
    let mut trail = Trail::default();
    let mut still_there = 0u32;
    // the words' reader (one Windows OCR for all of them), whether it is reading, and the last picture read with what it said
    let (words_ask, words_read) = words_reader();
    let mut words_busy = false;
    let mut words_last: Option<(Vec<u8>, Option<P2>)> = None;
    let mut read_at = Instant::now();
    let (mut next_search, mut misses) = (Instant::now(), 0u32);
    let mut facing: Option<Facing> = None;
    let mut pace = Pace::default();
    let mut ticks = crate::ticks::Ticks::default();
    // what the player picks up (prompt.rs): its prompts read on a thread of their own
    let mut looks = crate::prompt::Looks::default();
    let (to_read, prompts) = prompt_reader(data.clone());
    // the parts read seldom, each through a reader of its own: the minimap's stays the minimap alone (part.rs)
    let (mut prompts_part, mut words_part) = (crate::part::Part::new(1), crate::part::Part::new(2));
    // what each turn cost, by what it did, and how long each state lasted (cost.rs)
    let (mut turns, mut did, mut turned) = (crate::cost::Turns::default(), "follower: waiting", Instant::now());
    while !sh.quit.load(Ordering::Relaxed) {
        let t0 = Instant::now();
        turns.turn(did);
        crate::cost::state(did.trim_start_matches("follower: "), t0.saturating_duration_since(turned));
        (did, turned) = ("follower: waiting", t0);
        if log_at.is_none_or(|t| t.elapsed() >= Duration::from_millis(500)) {
            log_at = Some(t0);
            log_pos = log.poll(log_pos);
            log.take_events();
            egg.poll();
            egg.changes.clear();
            egg.scene_bundles.clear();
            named.poll();
            let now_told = if named.space == log.current { bundles.world(&named.bundles) } else { None };
            if log.current != space {
                space.clone_from(&log.current);
                (new_space, found_here) = (true, false);
                load_in.entered(t0);
                // (the player is back there when they return to that world, most often)
                if let Some((p, _, on)) = last_shown.as_ref().filter(|l| l.1.elapsed() < Duration::from_secs(300)) {
                    arrivals.keep(on.region.id, *p);
                }
                // another space: looked for again at once
                track.forget();
                inside = None;
                (misses, next_search) = (0, t0);
                clear(&sh);
            }
            if now_told.map(|r| r.scene) != told.map(|r| r.scene) {
                told = now_told;
                if let (Some(r), Some(b)) = (told, named.bundles.last()) {
                    Trace::write(format!("space {}: {} as the game's bundle {b} says", space.as_deref().unwrap_or("-"), r.name));
                }
            }
        }
        if game_at.is_none_or(|t| t.elapsed() >= Duration::from_millis(250)) || !game.is_valid() {
            game_at = Some(t0);
            game.refresh("Aniimo");
            *sh.window.lock().unwrap() = game.is_valid().then_some(game.client);
        }
        // in Egg Heist (the island or a Sanctum, as Sanctum Helper tells them) there is nothing of these worlds to find,
        // and a room's corner can look like one of theirs
        let instance = log.dungeon == Some(true) || matches!(egg.place, alogs_sanctum::game_log::Place::Island | alogs_sanctum::game_log::Place::Sanctum);
        let wanted = candidates(space.as_deref(), instance, found_in, spaces.world(space.as_deref()), told);
        load_in.how = if scene_of(space.as_deref()).is_some() { "the log's number" } else if told.is_some() { "the game's bundle" } else if spaces.world(space.as_deref()).is_some() { "this room before" } else { "a guess" };
        // not one of these worlds' map: the first that could be (one at a time; a map still loading is waited for)
        let fits = map_fits(map.region().map(|m| m.scene), &wanted, new_space);
        if !map.busy() && search.is_none() {
            if !fits && !(wanted.is_empty() && matches!(map, Map::None)) {
                track.forget();
                inside = None;
                clear(&sh);
                map = wanted.first().map_or(Map::None, |r| start(&sh, &data, r, load_in.how));
            }
            new_space = false;
        }
        map = match map {
            Map::Loading(r, h) if h.is_finished() => match h.join().unwrap_or_else(|_| Err("loading the map stopped".into())) {
                Ok(w) => {
                    note(&sh, |r| (r.loading, r.error) = (None, None));
                    next_search = Instant::now();
                    load_in.ready = Some(next_search);
                    let w = Arc::new(w);
                    // the first map of this start: where the player was shown last, looked at first
                    if let Some((id, p)) = before.take()
                        && let Some(on) = std::iter::once(&w).chain(&w.floors).find(|f| f.region.id == id)
                    {
                        inside = (!Arc::ptr_eq(on, &w)).then(|| on.clone());
                        last_shown = Some((p, next_search, on.clone()));
                    }
                    *sh.world.lock().unwrap() = Some(w.clone());
                    Map::Ready(w)
                }
                Err(why) => {
                    note(&sh, |r| (r.loading, r.error) = (None, Some(why)));
                    Map::Failed(r, Instant::now())
                }
            },
            Map::Failed(r, at) if at.elapsed() > Duration::from_secs(60) => start(&sh, &data, r, "tried again a minute after it could not be loaded"),
            m => m,
        };
        // an event began or ended: its pins come or go, as what is kept says (once for each such time)
        if let Map::Ready(w) = &map && w.turns != event_seen && w.turns.is_some_and(|t| t <= chrono::Utc::now().timestamp()) {
            event_seen = w.turns;
            crate::proof::line(&format!("an event began or ended: the map of {} is read anew", w.region.name));
            look_after(&sh, data.clone(), w.region, String::new(), Duration::ZERO);
        }
        // the installed game's pictures were taken after the map was read (pictures.rs): the pins get them now
        if let Map::Ready(w) = &map && crate::pictures::TAKEN.swap(false, Ordering::Relaxed) {
            look_after(&sh, data.clone(), w.region, String::new(), Duration::ZERO);
        }
        // what the site or the game brought since: taken up while the full map is closed, where the player is stays
        if sh.full.lock().unwrap().is_none() && search.is_none()
            && let Some(new) = sh.renewed.lock().unwrap().take_if(|_| !map.busy())
            && let Map::Ready(old) = &map
            && old.region.id == new.region.id
        {
            let new = Arc::new(new);
            crate::proof::line(&format!("map loaded: {}, with what is new in it: {}", new.region.name, world::summed(&new)));
            if (old.art.w, old.art.h) != (new.art.w, new.art.h) {
                track.forget();
            }
            let on = |w: &Arc<World>| if w.region.id == new.region.id { Some(new.clone()) } else { new.floors.iter().find(|f| f.region.id == w.region.id).cloned() };
            inside = inside.as_ref().and_then(on).filter(|w| !Arc::ptr_eq(w, &new));
            last_shown = last_shown.take().and_then(|(p, t, w)| Some((p, t, on(&w)?)));
            *sh.world.lock().unwrap() = Some(new.clone());
            map = Map::Ready(new);
        }
        // the map's own window in front (right-clicked, its menu open) is the game in front too
        let front = game.is_valid() && (game.is_foreground() || ours_in_front() || sh.behind.load(Ordering::Relaxed));
        sh.game.store(game.handle, Ordering::Relaxed);
        note(&sh, |r| {
            (r.game, r.capture) = (game.is_valid(), shared_capture::app_present());
            r.region = if track.at.is_some() { map.region().map(|m| m.name) } else { None };
        });
        // a search can end while the game is behind: its answer is old then
        let (Map::Ready(world), true) = (&map, front) else {
            if search.as_ref().is_some_and(|s| s.3.is_finished()) {
                search = None;
            }
            hide(&sh);
            if sh.full.lock().unwrap().take().is_some() {
                Trace::write(format!("full map: its view is let go: {}", if !game.is_valid() { "no game" } else if !front { "the game is not in front" } else { "no map of this world ready" }));
            }
            let state = match &map {
                _ if !game.is_valid() => "no_game",
                _ if !front => "behind",
                _ if instance => "instance",
                Map::None => "no_map",
                Map::Failed(..) => "failed",
                _ => "loading",
            };
            note(&sh, |r| r.state = state);
            // (A world loads in a tenth of a second: taken up as soon as it is there, with the game's pictures asked for
            // meanwhile, the first of which takes a while to come. Looked for every 150 ms, that was most of a load.)
            if front && map.busy() {
                let _ = minimap(&game);
                wait(&sh, 10);
            } else {
                wait(&sh, 150);
            }
            continue;
        };
        let top = world.clone();
        let mut world = inside.clone().filter(|f| top.floors.iter().any(|g| Arc::ptr_eq(f, g))).unwrap_or_else(|| top.clone());
        note(&sh, |r| r.region = track.at.map(|_| world.region.name));
        let Some((mm, ui, at)) = minimap(&game) else {
            crate::cost::count("minimaps not there");
            let shown = track.shows(false, Instant::now());
            trace.hides(&world, shown, "no picture of the game", &track, Instant::now(), None);
            if !shown {
                hide(&sh);
                note(&sh, |r| r.state = "no_picture");
            }
            // (The full map's view is not taken away here: the minimap's picture is not there in time about one turn
            // in ten, and each time the pins over the game's map went off for a tenth of a second and came back, 17
            // times in the first 70 s of a map that stood, 22 Dec 2026. The watch reads the map through a reader of
            // its own, and the drawing lets a view go that is not renewed for two seconds.)
            wait(&sh, 5);
            continue;
        };
        crate::cost::count("minimaps");
        let facing = facing.get_or_insert_with(|| arrows.take().and_then(|h| h.join().ok()).unwrap_or_else(|| Facing::new(&assets)));
        facing.read(&mm, ui);
        // the player's arrow is on the minimap and on no menu that covers it
        let arrow = facing.arrow();
        // the game's full map open: what part of the world it shows (its own map's, a cave's or a floor's or not)
        let written = said.filter(|s| s.1.elapsed() < Duration::from_secs(3)).map(|s| said_at(&top, s.0));
        let now_seen = crate::sight::cells(&mm);
        // (where the player was last, on the world's own art: the game opens its map there)
        let at_last = last_shown.as_ref().filter(|l| Arc::ptr_eq(&l.2, &top) || top.floors.iter().any(|f| Arc::ptr_eq(f, &l.2))).map(|l| top.region.to_art(l.2.region.to_game(l.0)));
        watch.step(&sh.full, &sh.over, (&sh.near, &sh.stir), sh.dragging.load(Ordering::Relaxed), &data, &top, &game, sh.full_map.load(Ordering::Relaxed), !arrow, written, at_last);
        // (what the game writes on another world's map is no place of the player's)
        let seen = watch.ticked();
        if sh.ticks.load(Ordering::Relaxed) && !seen.is_empty() {
            sh.ticked.lock().unwrap().extend(seen.into_iter().map(|(w, pins)| (w, pins, "the game's own ticks on its full map")));
        }
        if watch.away() {
            said = None;
        }
        load_in.minimap(arrow, facing.missed, Instant::now());
        // the game's map open: its coordinates, three times a second, read on a thread of their own (the same picture of
        // them is not read again; the pins wait for them after an icon is clicked)
        let mut heard = None;
        if let Ok(at) = words_read.try_recv() {
            words_busy = false;
            if let Some(w) = &mut words_last {
                w.1 = at;
            }
            heard = at;
        }
        if !arrow && !words_busy && read_at.elapsed() > Duration::from_millis(300) {
            read_at = Instant::now();
            let (_, _, w, h) = game.client;
            // through a reader of its own (part.rs); not there yet the first time asked: again in a moment
            match words_part.read(game.handle, (w, h), crate::mapcoord::part((w, h), ui)) {
                None => read_at -= Duration::from_millis(200),
                // the very same picture as the last one read says the same: nothing is read again
                Some(words) if words_last.as_ref().is_some_and(|l| l.0 == words.data) => {
                    crate::cost::count("map words unchanged");
                    heard = words_last.as_ref().and_then(|l| l.1);
                }
                Some(words) => {
                    crate::cost::count("map words read");
                    words_last = Some((words.data.clone(), None));
                    words_busy = words_ask.send((words, ui)).is_ok();
                }
            }
        }
        if let Some(at) = heard.filter(|_| !watch.away()) {
            said = Some((at, Instant::now()));
            note(&sh, |r| r.said = Some(at));
            trace.map_said(&world, at, track.at, track.shown_ago(Instant::now()));
        }
        let t1 = Instant::now();
        let cone = facing.seen;
        if arrow && let Some((at_said, when)) = said {
            if when.elapsed() > Duration::from_secs(90) {
                said = None;
            } else if let Some((fit, zoom)) = said_at(&world, at_said).and_then(|p| track.checked(&mm, ui, cone, &world, p)) {
                let p = fit.at;
                // Travelled to by the game's map: it wrote the very place of a Bloom Branch, and the player, elsewhere
                // before, stands there now. Only one unlocked can be travelled to.
                if sh.ticks.load(Ordering::Relaxed)
                    && let Some((there, from)) = said_at(&top, at_said).zip(at_last)
                    && let Some(i) = crate::world::travelled(&top, there, from, top.region.to_art(world.region.to_game(p)))
                {
                    sh.ticked.lock().unwrap().push((top.clone(), vec![i], "travelling there"));
                }
                Trace::map_checked(&world, at_said, if track.at.is_some_and(|t| (t.0 - p.0).hypot(t.1 - p.1) <= 20.0) { "the place had is right" } else { "the minimap agrees with the map, the place is set there" }, Some(fit));
                // the map was right: from here on, whatever was followed before
                if track.at.is_none_or(|t| (t.0 - p.0).hypot(t.1 - p.1) > 20.0) || !track.going(t1) {
                    track.set(p, at, t1, zoom);
                    load_in.step(t1, "the game's map's place fits");
                    (misses, found_in, search, found_here) = (0, Some(top.region), None, true);
                    spaces.found(space.as_deref(), top.region.scene);
                }
                said = None;
            } else if let Some(p) = said_at(&world, at_said).filter(|p| !track.going(t1) && plain(&mm) && (!Arc::ptr_eq(&world, &top) || !top.floors.iter().any(|f| f.near_outline(*p, 30.0)))) {
                // the minimap can't say yes or no here (bare ground): the map is taken at its word, as the player asked
                // for it. Followed for sure somewhere else meanwhile, it was a spot selected on the map.
                track.set(p, at, t1, place::DRAWN);
                Trace::map_checked(&world, at_said, "the minimap can't tell, taken at its word", None);
                (misses, found_in, search, said, found_here) = (0, Some(top.region), None, None, true);
                spaces.found(space.as_deref(), top.region.scene);
            } else if when.elapsed() > Duration::from_secs(8) {
                Trace::map_checked(&world, at_said, "not what the minimap shows (a spot selected on the map, or the place followed is right)", None);
                said = None;
            }
        }
        // Back from a menu or the game's own map: the player is most often where they were, and the minimap there says
        // so in one look, as it does of a place the game's map wrote (`checked`: only where the ground pins it down).
        // A search of the whole map had to say it before: 0.2 to 0.3 s where it found the place, and 1.25 and 1.3 s
        // on Whisperwake Isles, where the first after the minimap's return gave nothing sure both times (0.6 and 0.8 s
        // of looking, 0.4 s of waiting, then the second: 22 Dec 2026, the player not having moved). Asked for the
        // first second and a half; a player who was taken elsewhere is found by the search as before.
        if !arrow {
            (still_there, spots_asked, spots) = (0, 0, None);
        } else if !track.going(t1) && still_there < 45
            && let Some((p, _, _)) = last_shown.as_ref().filter(|l| Arc::ptr_eq(&l.2, &world) && l.1.elapsed() < Duration::from_secs(900))
        {
            still_there += 1;
            if let Some((fit, zoom)) = track.checked(&mm, ui, cone, &world, *p) {
                Trace::write(format!("place still {}: the minimap is back and shows the place had ({} looks after it)", world.region.scene, still_there));
                track.set(fit.at, at, t1, zoom);
                load_in.step(t1, "the place had fits");
                (misses, found_in, search, found_here) = (0, Some(top.region), None, true);
                spaces.found(space.as_deref(), top.region.scene);
            }
        }
        // Taken elsewhere: to one of the places players turn up at, most often. Each of them asked, a few milliseconds for
        // all, from the minimap's return on until it has come in whole enough to say; the search of the whole world goes on
        // beside it, and is asked once more whether it agrees.
        if arrow && !track.going(t1) && spots_asked < 90 {
            if spots.as_ref().is_none_or(|s| !Arc::ptr_eq(&s.0, &world)) {
                spots = Some((world.clone(), arrivals.spots(&world)));
            }
            spots_asked += 1;
            let aimed = sh.aimed.lock().unwrap().filter(|a| a.0 == world.region.id && a.2.elapsed() < Duration::from_secs(120) && load_in.back.is_some()).map(|a| a.1);
            if let Some((fit, zoom)) = spots.as_ref().and_then(|s| crate::cost::spent("places to arrive at", || track.arrived(&mm, ui, cone, &world, &s.1, aimed))) {
                if aimed.is_some_and(|a| (a.0 - fit.at.0).hypot(a.1 - fit.at.1) < 60.0) {
                    load_in.step(t1, "it was clicked on the game's map");
                }
                Trace::write(format!("place {} at a place to arrive at: {} off {:.2} held {:.2} ({} looks after the minimap's return)", world.region.scene, Trace::at(&world, Some(fit.at)), fit.off, fit.held, spots_asked));
                track.set(fit.at, at, t1, zoom);
                track.ask_soon();
                load_in.step(t1, "a place to arrive at fits");
                (misses, found_in, search, found_here) = (0, Some(top.region), None, true);
                spaces.found(space.as_deref(), top.region.scene);
            }
        }
        let mut place = None;
        if let Some((s, taken, looked, h)) = search.take_if(|s| s.3.is_finished()) {
            let got = h.join().ok().flatten();
            let found = got.map(|g| g.1);
            // sure on another map than the one followed: into a cave, interior or floor, or back out of one
            let moved = got.filter(|(i, f)| *i > 0 && f.0.sure()).and_then(|(i, _)| looked.get(i).cloned());
            if let Some(w) = moved {
                Trace::write(format!("place map changed from {} to {}", world.region.name, w.region.name));
                inside = (!Arc::ptr_eq(&w, &top)).then(|| w.clone());
                track.forget();
                world = w;
            }
            let had = track.at.filter(|_| track.going(t1));
            let answer = if s == world.region.scene || looked.iter().any(|w| Arc::ptr_eq(w, &world)) && found.is_some_and(|f| f.0.sure()) { track.searched(found, taken, t1) } else { Answer::Unsure };
            trace.searched(&world, found, answer, had, t1.saturating_duration_since(taken), t1);
            if matches!(answer, Answer::Unsure | Answer::Elsewhere) {
                // (the minimap now: the one the search had was taken a moment before, of the same view)
                crate::proof::keep("minimap-refused", format!("the minimap {} ms after the one a search of {} gave no sure place for ({answer:?})", t1.saturating_duration_since(taken).as_millis(), world.region.name), &mm);
            }
            load_in.step(t1, match answer { Answer::Found => "found", Answer::GoesOn => "goes on", Answer::Unsure => "not sure", Answer::Elsewhere => "not here" });
            match answer {
                Answer::Found => {
                    (misses, found_in, found_here) = (0, Some(top.region), true);
                    spaces.found(space.as_deref(), top.region.scene);
                }
                Answer::GoesOn => {}
                other => {
                    misses += 1;
                    // seldom after a while: the player is somewhere these maps don't show
                    // (the first two again almost at once: right after a load-in the minimap was still coming in when the
                    // first look was taken, and the wait was most of the 783 and 1032 ms two of 27 load-ins took, the
                    // others at most 174; 23 Dec 2026)
                    next_search = t1 + Duration::from_millis(match misses { 0..=1 => 0, 2 => 60, 3..=8 => 400, 9..=14 => 1500, _ => 5000 });
                    // nothing like it here, twice (or long nothing sure), and the log doesn't say which world: the next one
                    // (not found yet in this space: at once, a world's map now loads in well under a second)
                    if wanted.len() > 1 && misses.is_multiple_of(if !found_here { 1 } else if other == Answer::Elsewhere { 2 } else { 6 }) {
                        let i = wanted.iter().position(|r| r.scene == top.region.scene).unwrap_or(0);
                        map = start(&sh, &data, wanted[(i + 1) % wanted.len()], "the next one that could be: the one before has no place like the minimap");
                        track.forget();
                        inside = None;
                        continue;
                    }
                }
            }
        }
        if arrow {
            let going = track.going(t1);
            if going {
                place = track.step(&mm, ui, cone, &world, at, t1);
                // the game's checkmarks on what was collected (one-time finds)
                if let (true, Some(p)) = (sh.ticks.load(Ordering::Relaxed), place) {
                    let seen: Vec<usize> = ticks.look(&mm, ui, track.zoom(), &world, p).iter().filter_map(|key| world.pins.iter().position(|p| p.key == *key)).collect();
                    if !seen.is_empty() {
                        sh.ticked.lock().unwrap().push((world.clone(), seen, "the game's own ticks on its minimap"));
                    }
                    if ticks.other.len() != sh.other.lock().unwrap().len() {
                        sh.other.lock().unwrap().clone_from(&ticks.other);
                    }
                }
                pace.place(t1.elapsed());
            }
            if search.is_none() && if going { track.followed(at) && track.asks(t1) } else { t1 >= next_search } {
                track.asked(t1);
                load_in.step(t1, "asked");
                // lost: the floors the player may have gone into (near the place had), or the world and its other
                // floors from inside one
                let mut looked = vec![world.clone()];
                if !going {
                    if Arc::ptr_eq(&world, &top) {
                        // every floor: where the player was last says little (a teleport, or a spot taken from the game's map)
                        looked.extend(top.floors.iter().cloned());
                    } else {
                        looked.extend(std::iter::once(top.clone()).chain(top.floors.iter().filter(|f| !Arc::ptr_eq(f, &world)).cloned()));
                    }
                }
                // floors one above the other (the same part of the game's picture): up or down the stairs, the place
                // holds on both; the one that fits better is the floor (right in 147 of 148 such tests, measure.rs floors)
                let stacked = looked.len();
                let above: Vec<Arc<World>> = top.floors.iter().filter(|f| !looked.iter().any(|l| Arc::ptr_eq(l, f)) && f.region.lies == world.region.lies).cloned().collect();
                looked.extend(above);
                let look = track.whole(&mm, ui, cone);
                // The first look at a minimap just back, most often still coming in: its slower half (0.2 to 0.35 s) is
                // left out, and the next look has a better picture.
                let first = !going && misses == 0;
                let look = move |w: &World, better: &dyn Fn(f64) -> bool| look(w, &|off| first || better(off));
                let maps = looked.clone();
                let kind = if going { "search: check while following" } else { "search: lost" };
                search = Some((world.region.scene, at, looked, std::thread::spawn(move || {
                    below_normal();
                    let before = crate::cost::thread_time();
                    let _counted = Counted(kind, before);
                    // lost, with floors to look at: every map at once, six at a time (one after the other the first
                    // place in a cave took 0.8 s, 23 Dec 2026); sure on the map followed, the others are not waited for
                    if !going && maps.len() > 1 {
                        return each_map(look, maps);
                    }
                    let look = |w: &World| look(w, &|_| false);
                    let sure = |i: usize| look(&maps[i]).filter(|f| f.0.sure()).map(|f| (i, f));
                    let best = |a: &(usize, (Found, f64)), b: &(usize, (Found, f64))| a.1.0.off.total_cmp(&b.1.0.off);
                    // the map followed when it is sure there (or a floor above or below it that fits better); else the
                    // surest of the others
                    let mine = look(&maps[0]);
                    if mine.is_some_and(|f| f.0.sure()) {
                        return (stacked..maps.len()).filter_map(sure).chain(std::iter::once((0, mine.unwrap()))).min_by(best);
                    }
                    let other = (1..maps.len()).filter_map(sure).min_by(best);
                    other.or(mine.map(|f| (0, f)))
                })));
            }
        }
        // Something else where the minimap was (a loading screen, a menu, the full map): our map goes too, in two looks
        // (three while the arrow is still seen: the minimap goes blank for one now and then). Covered by nothing, only not
        // read for a moment, it holds as before.
        if place.is_some() {
            (sight, unlike) = (Some(now_seen), 0);
        } else if sight.as_ref().is_some_and(|s| crate::sight::other(s, &now_seen)) {
            unlike += 1;
            if unlike >= if facing.seen_now() { 3 } else { 2 } {
                track.cover();
            }
        } else {
            unlike = 0;
        }
        // the minimap is there and just can't be read for a moment: the map holds still where it was
        let blind = arrow && track.blind();
        // a place is shown only fresh from a picture that pinned it down: never where the player was a while ago
        let shown = track.shows(arrow, t1);
        note(&sh, |r| r.at = track.at.filter(|_| shown).map(|p| metres(&world, p)));
        trace.shown(&world, track.at.filter(|_| shown), &track, t1);
        if shown {
            let arrived = load_in.back.is_some() && load_in.entered.is_some();
            load_in.shown(&world, t1);
            if let Some(p) = track.at {
                if arrived {
                    arrivals.keep(world.region.id, p);
                }
                last_shown = Some((p, t1, world.clone()));
                trail.keep(Step { when: at, map: world.region.id, at: p, height: sh.height.lock().unwrap().filter(|h| h.0 == world.region.id).map(|h| h.1) });
                sh.taken.there(at, &top, world.region.to_game(p), game.handle, (game.client.2, game.client.3));
                last_place.keep(&top, &world, p, t1);
            }
        }
        // a pickup: F (Y on a controller) on a prompt, the prompt gone: the nearest pin of its name. (Without `ticks` nothing is
        // marked by it; read all the same for what the list marks and what is grey here, which have their colours back by their prompt alone)
        let pressed = crate::prompt::changes(t1);
        let marks = sh.ticks.load(Ordering::Relaxed);
        if marks || sh.listed.load(Ordering::Relaxed) || sh.grey_near.load(Ordering::Relaxed) {
            // (what the prompts named, for the player's height)
            let read = prompts.try_iter().inspect(|(names, taken)| {
                if let Some(s) = trail.at(*taken).filter(|_| !names.is_empty() && taken.elapsed() < Duration::from_secs(1)) {
                    sh.offered.lock().unwrap().push((s.map, names.clone(), s.at, *taken));
                }
            });
            let take = |every: Duration| {
                let (_, _, w, h) = game.client;
                let got = prompts_part.paced(game.handle, (w, h), crate::prompt::part((w, h), ui), every);
                crate::cost::count(if got.is_some() { "prompts' pictures" } else { "prompts' pictures not there" });
                got
            };
            let ask = |picture: Mat, taken: Instant, names: Vec<String>| {
                crate::cost::count("prompts read");
                let _ = to_read.send(Prompts { picture, taken, ui, names });
            };
            let turn = crate::prompt::Turn { now: t1, world: &world, trail: &trail, up: facing.seen_now().then_some(at), near: sh.to_pick_up.load(Ordering::Relaxed) };
            let picked = looks.turn(&turn, pressed, read, take, ask);
            let new = looks.glimpses();
            if !new.is_empty() {
                let mut all = sh.glimpses.lock().unwrap();
                all.retain(|g| t1.saturating_duration_since(g.taken) < Duration::from_secs(12));
                all.extend(new);
            }
            // (which pin it was, the nearest not collected yet, is for the main loop, which knows)
            if marks && !picked.is_empty() {
                sh.picked.lock().unwrap().extend(picked.into_iter().map(|p| (world.region.id, p)));
            }
        }
        let why = if !arrow { "the player's arrow is not seen" } else if !track.going(t1) { "lost: the whole map is searched" } else { track.why };
        trace.hides(&world, shown, why, &track, t1, Some(&mm));
        {
            let mut s = sh.seen.lock().unwrap();
            let first = s.place.is_none() && place.is_some();
            (s.client, s.screen_copy) = (Some(game.client), shared_capture::screen_copy());
            // (when the arrow itself was last seen: `arrow` holds for 400 ms more)
            s.minimap = facing.heading.map(|h| h.1);
            s.heading = facing.heading.filter(|h| h.1.elapsed() < Duration::from_secs(3)).map(|h| h.0);
            s.camera = facing.camera.filter(|c| c.1.elapsed() < Duration::from_millis(1500)).map(|c| c.0);
            if place.is_some() {
                (s.world, s.place, s.speed, s.at) = (Some(world.clone()), place, track.speed, Some(at));
            } else if shown && track.followed(at) {
                // (not told by the ground just now: shown on where the way they had takes them)
                (s.world, s.place, s.speed, s.at) = (Some(world.clone()), track.at, track.speed, Some(at));
            } else if !shown {
                s.place = None;
            }
            drop(s);
            // the drawing waits while there is nothing to show: on at once
            if first && let Some(t) = crate::draw::DRAWING.get() {
                t.unpark();
            }
        }
        if let (true, Some(at)) = (arrow && shown, place) {
            let mut last = sh.last.lock().unwrap();
            if last.as_ref().is_none_or(|l| l.when.elapsed() >= Duration::from_secs(1)) {
                *last = Some(Last { world: world.clone(), at, client: game.client, minimap: mm.clone(), when: Instant::now() });
            }
        }
        pace.look(t0.elapsed());
        if let Some((looks, places, look_ms, place_ms)) = pace.second() {
            note(&sh, |r| (r.looks, r.places, r.look_ms, r.place_ms) = (looks, places, look_ms, place_ms));
        }
        note(&sh, |r| (r.state, r.off) = (if shown { "following" } else if blind { "open" } else if arrow { "searching" } else { "covered" }, track.off));
        did = if shown { "follower: following" } else if blind { "follower: open ground" } else if arrow { "follower: lost" } else { "follower: covered" };
        // the minimap gone (a menu, the full map, a loading screen): a look only when the arrow is looked for again,
        // which is what tells of its return (the same 60 ms; every other picture is not even copied)
        // (a world being loaded, or the player looked for with no place to show: taken up as soon as it is there)
        let look = crate::perf::turn();
        let pause = if map.busy() || !shown && search.is_some() { LOOK / 3 } else if arrow || shown || sh.full.lock().unwrap().as_ref().is_some_and(|f| !f.blind) || watch.opening() { look } else { Duration::from_millis(60) };
        std::thread::sleep(pause.saturating_sub(t0.elapsed()).max(Duration::from_millis(1)));
    }
}

/// What need not be there for the map to show waits this long: begun with it, it took a quarter of a second more from
/// the start to the map (0.71 s, 23 Dec 2026).
const AFTER_FIRST: Duration = Duration::from_millis(1000);

/// A world's map loaded on a thread of its own. `why` this world, for the log.
fn start(sh: &Arc<Shared>, data: &Path, r: &'static Region, why: &str) -> Map {
    crate::proof::line(&format!("world: {} ({why}); its map is being loaded", r.name));
    let (sh, data) = (sh.clone(), data.to_path_buf());
    Map::Loading(r, std::thread::spawn(move || {
        below_normal();
        let t = Instant::now();
        // As it was kept, at once; then the site is asked and the game's data read, and what they changed comes after.
        let before = world::state(&data, r);
        // (begun with already as the plug-in started, or not: the one of another world is let go)
        let ahead = AHEAD.lock().unwrap().take().filter(|a| a.0 == r.id).and_then(|a| a.1.join().ok().flatten());
        // (its place is written once it is shown)
        if std::fs::read_to_string(last_world(&data)).ok().is_none_or(|t| t.lines().next() != Some(r.id)) {
            let _ = std::fs::write(last_world(&data), r.id);
        }
        if let Some(w) = ahead.or_else(|| crate::cost::spent("map load", || world::kept(&data, r))) {
            crate::proof::line(&format!("map loaded: {} in {} ms, as kept: {}", r.name, t.elapsed().as_millis(), world::summed(&w)));
            look_after(&sh, data, r, before, AFTER_FIRST);
            return Ok(w);
        }
        // the first visit: its map as soon as it is here, its caves after
        let got = crate::cost::spent("map load", || world::load_first(&data, r, &|said| note(&sh, |r| r.loading = Some(said.clone()))));
        match &got {
            Ok(w) => {
                crate::proof::line(&format!("map loaded: {} in {} ms, for the first time: {}", r.name, t.elapsed().as_millis(), world::summed(w)));
                let before = world::state(&data, r);
                look_after(&sh, data, r, before, Duration::ZERO);
            }
            Err(why) => crate::proof::line(&format!("map not loaded: {}: {why}", r.name)),
        }
        got
    }))
}

/// What the site and the game have of a world since it was as it is shown (`before`, `world::state`), had on a thread
/// of its own; handed over when it is another.
fn look_after(sh: &Arc<Shared>, data: PathBuf, r: &'static Region, before: String, wait: Duration) {
    let sh = sh.clone();
    std::thread::spawn(move || {
        below_normal();
        std::thread::sleep(wait);
        let t = Instant::now();
        let new = crate::cost::spent("map load: anything new", || world::renewed(&data, r) || world::state(&data, r) != before);
        crate::proof::line(&format!("map looked after: {}, {} ({} ms)", r.name, if new { "something new" } else { "nothing new" }, t.elapsed().as_millis()));
        if new && let Some(w) = world::kept(&data, r) {
            *sh.renewed.lock().unwrap() = Some(w);
        }
    });
}

/// How wide a 16:9 window as high as this one is; up to 16:9, this one's own width. On a wider window the game sizes
/// its interface by the height and hangs each part at the window's own left edge (its minimap), right edge (its prompts)
/// or middle: a part is where it is on a 16:9 window put against that edge. (So the game's own layout has it, and so
/// players' pictures at 3440 x 1440 show it. 32:9 is not known: the layout names 2.6 to 1 as its limit.)
pub fn as_16_9((w, h): (i32, i32)) -> f64 {
    f64::from(w).min(f64::from(h) * 16.0 / 9.0)
}

/// Where the game draws its minimap in a picture of this size (left, top, width, height): at the window's left edge.
fn minimap_at(size: (i32, i32)) -> (i32, i32, i32, i32) {
    // (Sanctum Helper's library, as pinned, puts a 16:9 interface in the middle of the window: told of no wider one, it
    // is at the left edge)
    let (x, y, w, h) = detectors::to_client(MINIMAP, Anchor::TopLeft, as_16_9(size).round() as usize, size.1 as usize);
    (x as i32, y as i32, w as i32, h as i32)
}

/// The minimap as the game draws it now: the picture, the interface's scale, and when it was taken.
pub fn minimap(game: &GameWindow) -> Option<(Mat, f64, Instant)> {
    let (_, _, w, h) = game.client;
    let (cw, ch) = (usize::try_from(w).ok()?, usize::try_from(h).ok()?);
    let at = minimap_at((w, h));
    if at.2 < 40 || !shared_capture::app_present() {
        return None;
    }
    shared_capture::keep_pace();
    // no new picture: the game draws nothing new while nothing on screen moves, so the last one (up to 1.5 s old) is
    // still what the screen shows; its own time tells track.rs it is the same picture
    let m = shared_capture::try_grab(game.handle, w, h, at, false, false).or_else(|| shared_capture::try_grab(game.handle, w, h, at, false, true))?;
    let age = shared_capture::LAST_AGE_MS.with(std::cell::Cell::get).clamp(0, 1500) as u64;
    Some((m, vision::ui_scale(cw, ch), Instant::now() - Duration::from_millis(age)))
}

fn note(sh: &Shared, change: impl FnOnce(&mut Report)) {
    change(&mut sh.report.lock().unwrap());
}

fn hide(sh: &Shared) {
    let mut s = sh.seen.lock().unwrap();
    (s.client, s.place) = (None, None);
}

fn clear(sh: &Shared) {
    *sh.seen.lock().unwrap() = Seen::default();
}

use crate::cost::Counted;

fn wait(sh: &Shared, ms: u64) {
    if !sh.quit.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_millis(ms));
    }
}

/// The long work (a whole-map search, unpacking a map) gives way to the game.
#[track_caller]
pub fn below_normal() {
    // (which worker, by where in the source it begins: "other" had two thirds of what the full map cost, 24 Dec 2026)
    let at = std::panic::Location::caller();
    static SEEN: Mutex<Vec<((&'static str, u32), &'static str)>> = Mutex::new(vec![]);
    let mut seen = SEEN.lock().unwrap();
    let what = seen.iter().find(|s| s.0 == (at.file(), at.line())).map(|s| s.1).unwrap_or_else(|| {
        let name: &'static str = Box::leak(format!("worker {}:{}", at.file().trim_start_matches("src\\").trim_start_matches("src/"), at.line()).into_boxed_str());
        seen.push(((at.file(), at.line()), name));
        name
    });
    drop(seen);
    crate::cost::worker(what);
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL};
        SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
    }
}

/// How many looks and places a second, and what one costs, for the page.
struct Pace {
    since: Instant,
    looks: u32,
    places: u32,
    look: Duration,
    place: Duration,
}

impl Default for Pace {
    fn default() -> Pace {
        Pace { since: Instant::now(), looks: 0, places: 0, look: Duration::ZERO, place: Duration::ZERO }
    }
}

impl Pace {
    fn look(&mut self, d: Duration) {
        (self.looks, self.look) = (self.looks + 1, self.look + d);
    }

    fn place(&mut self, d: Duration) {
        (self.places, self.place) = (self.places + 1, self.place + d);
    }

    fn second(&mut self) -> Option<(u32, u32, f64, f64)> {
        let t = self.since.elapsed().as_secs_f64();
        if t < 1.0 {
            return None;
        }
        let each = |d: Duration, n: u32| if n == 0 { 0.0 } else { (d.as_secs_f64() * 10_000.0 / f64::from(n)).round() / 10.0 };
        let out = ((f64::from(self.looks) / t).round() as u32, (f64::from(self.places) / t).round() as u32, each(self.look, self.looks), each(self.place, self.places));
        *self = Pace::default();
        Some(out)
    }
}

#[cfg(all(test, windows))]
mod live {
    use super::*;

    /// By hand: minimap pictures as the player goes about (`OW_OUT`), a few seconds apart, with the time in their names.
    #[test]
    #[ignore]
    fn watch() {
        crate::true_pixels();
        let out = PathBuf::from(std::env::var("OW_OUT").unwrap());
        let mut game = GameWindow::default();
        let mut facing = Facing::new(Path::new("assets"));
        let (t0, mut kept, mut last) = (Instant::now(), 0, None::<P2>);
        let save = |m: &Mat, name: String| image::RgbImage::from_fn(m.w as u32, m.h as u32, |x, y| { let i = (y as usize * m.w + x as usize) * m.c; image::Rgb([m.data[i + 2], m.data[i + 1], m.data[i]]) }).save(out.join(name)).unwrap();
        while t0.elapsed() < Duration::from_secs(1500) && kept < 120 {
            game.refresh("Aniimo");
            let mut arrow = false;
            let mut at = None;
            for _ in 0..6 {
                std::thread::sleep(Duration::from_millis(40));
                let Some((mm, ui, _)) = minimap(&game) else { continue };
                facing.read(&mm, ui);
                at = Some((mm, ui));
                if facing.arrow() {
                    arrow = true;
                    break;
                }
            }
            let t = t0.elapsed().as_secs();
            match at {
                Some((mm, _)) if arrow => {
                    kept += 1;
                    save(&mm, format!("w-{t:04}.png"));
                    println!("{t} s minimap");
                }
                Some((_, ui)) => {
                    let (_, _, w, h) = game.client;
                    if let Some(words) = shared_capture::try_grab(game.handle, w, h, crate::mapcoord::part((w, h), ui), false, true) {
                        let said = crate::mapcoord::read(&alogs_sanctum::ocr::OcrService::new(Some("en-US")), &words, ui);
                        if said.is_some() && said != last {
                            last = said;
                            save(&words, format!("words-{t:04}.png"));
                            println!("{t} s the map says {said:?}");
                        }
                    }
                }
                None => {}
            }
            std::thread::sleep(Duration::from_millis(1500));
        }
    }

    /// By hand: what each thing the follower does before its first look costs, on this PC's own game and its log.
    #[test]
    #[ignore]
    fn what_a_start_costs() {
        let mut t = Instant::now();
        let mut say = |what: &str| { println!("COST {what}: {:.1} ms", t.elapsed().as_secs_f64() * 1000.0); t = Instant::now(); };
        let mut log = LogWatcher::new(player_log(), Box::new(SystemClock));
        say("log watcher made");
        let mut egg = alogs_sanctum::game_log::GameLog::new(Some(player_log()));
        say("egg log made");
        let pm = alogs_gamedata::gamedata::find_game_data(Some(&player_log()));
        say("the game's data found");
        let _b = crate::scenes::Bundles::new(pm.and_then(|pm| crate::scenes::Bundles::game_data(&pm))).kept_in(std::env::temp_dir().join("ow-bundles-cost.txt"));
        say("bundles");
        let _f = Facing::new(Path::new("assets"));
        say("arrows");
        log.poll(None);
        say("log watcher's first read");
        egg.poll();
        say("egg log's first read");
        crate::scenes::Named::new(player_log()).poll();
        say("spaces' first read");
        let mut game = GameWindow::default();
        game.refresh("Aniimo");
        say("the game's window");
    }

    #[test]
    fn the_place_shown_last_is_kept_for_the_next_start() {
        let home = std::env::temp_dir().join(format!("ow-last-{}", std::process::id()));
        std::fs::create_dir_all(&home).unwrap();
        assert_eq!(Place::before(&home), None);
        // (as versions before wrote it: the world alone)
        std::fs::write(last_world(&home), "astra").unwrap();
        assert_eq!(Place::before(&home), None);
        std::fs::write(last_world(&home), "whisperwake-isles\nwhisperwake-isles 5864.5 NaN\n").unwrap();
        assert_eq!(Place::before(&home), None);
        std::fs::write(last_world(&home), "whisperwake-isles\nwhisperwake-isles 5864.5 7239.0\n").unwrap();
        assert_eq!(Place::before(&home), Some(("whisperwake-isles".into(), (5864.5, 7239.0))));
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn a_room_found_before_shows_its_world_at_once() {
        let home = std::env::temp_dir().join(format!("ow-spaces-{}", std::process::id()));
        std::fs::create_dir_all(&home).unwrap();
        let mut spaces = Spaces::open(&home);
        // 21 Dec: from Breezy Plains (found there last) into an Astra room seen before
        spaces.found(Some("axpLq9JlWLF0nbJR"), 501);
        spaces.found(Some("100-302000000001-3000"), 3000);
        let spaces = Spaces::open(&home);
        assert_eq!((spaces.world(Some("axpLq9JlWLF0nbJR")), spaces.world(Some("100-302000000001-3000"))), (Some(501), None));
        let wanted = candidates(Some("axpLq9JlWLF0nbJR"), false, world::region(3000), spaces.world(Some("axpLq9JlWLF0nbJR")), None);
        assert_eq!(wanted.iter().map(|r| r.scene).collect::<Vec<_>>(), [501, 3000, 3003]);
        assert!(!map_fits(Some(3000), &wanted, true));
        assert!(map_fits(Some(501), &wanted, true));
        // once looked at, the others may be tried in turn (a search that fails moves on)
        assert!(map_fits(Some(3000), &wanted, false));
        // a room never seen (an "axp" id can be Breezy Plains): the world found last first
        let new = candidates(Some("axpMffjhxY8MugSR"), false, world::region(3000), None, None);
        assert_eq!(new.iter().map(|r| r.scene).collect::<Vec<_>>(), [3000, 3003, 501]);
        assert!(map_fits(Some(3000), &new, true));
        // a numbered space names its world
        assert!(!map_fits(Some(3000), &candidates(Some("100-302000000001-3003"), false, None, None, None), true));
        assert!(!map_fits(None, &wanted, false));
        let _ = std::fs::remove_dir_all(home);
    }

    #[test]
    fn the_games_bundle_names_a_rooms_world_and_no_other_is_tried() {
        let scenes = |v: Vec<&'static Region>| v.iter().map(|r| r.scene).collect::<Vec<_>>();
        // 21 Dec, 00:35: from Breezy Plains into a Whisperwake room never seen (its id is new each time)
        let room = Some("ayi6ozvP8FnNF_nZ");
        assert_eq!(scenes(candidates(room, false, world::region(3000), None, None)), [3000, 3003, 501], "before: the world just left first");
        let told = candidates(room, false, world::region(3000), None, world::region(3003));
        assert_eq!(scenes(told.clone()), [3003]);
        // the map of the world just left goes at once, and with one world there is none to move on to
        assert!(!map_fits(Some(3000), &told, true) && !map_fits(Some(3000), &told, false) && map_fits(Some(3003), &told, false));
        // what the room was found in before gives way to what the game says
        assert_eq!(scenes(candidates(room, false, None, Some(501), world::region(3003))), [3003]);
        // a numbered space is its number's, and an instance none of ours
        assert_eq!(scenes(candidates(Some("100-302000000001-3000"), false, None, None, world::region(501))), [3000]);
        assert!(candidates(room, true, None, None, world::region(3003)).is_empty());
        assert!(candidates(Some("100-302000000001-550"), false, None, None, None).is_empty());
        // a part of a world played by itself is on that world's map; a race or a duel elsewhere is none of ours
        for (space, world) in [(5010007, 501), (5010001, 501), (3000001, 3000), (3003001, 3003)] {
            assert_eq!(scenes(candidates(Some(&format!("100-302000000001-{space}")), false, None, None, None)), [world]);
        }
        for space in [4000, 30001, 430001] {
            assert!(candidates(Some(&format!("100-302000000001-{space}")), false, None, None, None).is_empty());
        }
    }

    #[test]
    fn the_arrow_is_not_looked_for_again_in_the_very_same_picture() {
        let assets = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets");
        let mut f = Facing::new(&assets);
        // a menu over the minimap: no arrow
        let menu = Mat { w: 210, h: 210, c: 3, data: (0..210 * 210 * 3).map(|i| (i % 251) as u8).collect() };
        let looked = |f: &mut Facing, m: &Mat| {
            f.retry = Instant::now();
            let before = f.empty.clone();
            f.read(m, 1.0);
            (f.arrow(), before.is_some() && before == f.empty)
        };
        assert_eq!(looked(&mut f, &menu), (false, false), "looked for, not seen");
        assert!(f.empty.is_some() && f.seen.is_none());
        assert_eq!(looked(&mut f, &menu), (false, true), "the same picture: the same answer, kept");
        // anything changed in the middle is looked at again; away from the middle it is not what the arrow's reader sees
        let mut edge = menu.clone();
        edge.data[0] = 99;
        assert_eq!(middle(&edge, 1.0), middle(&menu, 1.0));
        let mut mid = menu.clone();
        mid.data[(105 * 210 + 105) * 3] ^= 0x40;
        assert_ne!(middle(&mid, 1.0), middle(&menu, 1.0));
        assert_eq!(looked(&mut f, &mid), (false, false));
        assert_eq!(f.empty, Some(middle(&mid, 1.0)));
        // the whole of what the reader looks at is in the middle compared: 24 px each way and more
        assert_eq!(middle(&menu, 1.0).len(), 52 * 52 * 3);
        assert_eq!(middle(&Mat::new(420, 420, 3), 2.0).len(), 100 * 100 * 3);
    }

    #[test]
    fn a_load_in_is_timed_from_the_minimaps_return() {
        let t = Instant::now();
        let at = |ms: u64| t + Duration::from_millis(ms);
        let mut l = LoadIn::default();
        // followed, then the map opened and a teleport: the arrow gone for 9 s
        l.minimap(true, None, at(0));
        l.minimap(false, Some(at(100)), at(100));
        l.step(at(200), "asked");
        assert!(l.steps.is_empty(), "nothing counts before the minimap is back");
        l.minimap(false, Some(at(9000)), at(9000));
        l.minimap(true, Some(at(9000)), at(9060));
        assert_eq!(l.back, Some((at(9060), Some(at(9000)))));
        l.step(at(9065), "asked");
        l.step(at(9200), "found");
        assert_eq!(l.steps.len(), 2);
        // gone again before it was shown: begun anew at its next return
        l.minimap(false, Some(at(9300)), at(9300));
        assert!(l.back.is_none() && l.steps.is_empty());
        l.minimap(true, Some(at(12000)), at(12060));
        assert!(l.back.is_some());
        // a menu opened and closed in a moment is no load-in
        let mut l = LoadIn::default();
        l.minimap(false, None, at(0));
        l.minimap(true, None, at(400));
        assert!(l.back.is_none());
        // ...unless another space was entered meanwhile
        let mut l = LoadIn::default();
        l.minimap(false, None, at(0));
        l.entered(at(100));
        l.minimap(true, None, at(900));
        assert!(l.back.is_some());
    }

    /// By hand, with the game open in a cave: the minimap looked for on a floor's map (`OW_FLOOR`: the site's whole
    /// picture of it), and where that is in the game (`OW_CROP`: its atlas crop, "left,top").
    #[test]
    #[ignore]
    fn floor_here() {
        crate::true_pixels();
        let file = PathBuf::from(std::env::var("OW_FLOOR").unwrap());
        let crop: Vec<f64> = std::env::var("OW_CROP").unwrap().split(',').map(|v| v.parse().unwrap()).collect();
        let part = image::open(&file).unwrap().to_rgba8();
        let mut art = image::RgbaImage::from_pixel(part.width(), part.height(), image::Rgba([20, 20, 20, 255]));
        image::imageops::overlay(&mut art, &part, 0, 0);
        let home = std::env::temp_dir().join("ow-floor-here");
        std::fs::create_dir_all(&home).unwrap();
        art.save(home.join("art.png")).unwrap();
        let art = world::art_of(&home, 3000, (part.width(), part.height())).unwrap();
        let world = World { region: &world::REGIONS[0], number: 0, sorted: Default::default(), small: place::Small::new(&art), half: None, art, pins: vec![], icons: vec![], kinds: vec![], links: Default::default(), floors: vec![], outline: vec![], within: None, beside: vec![], said: Default::default(), twins: Default::default(), turns: None, things: Default::default() };
        let mut game = GameWindow::default();
        game.refresh("Aniimo");
        for k in 0..6 {
            let until = Instant::now() + Duration::from_secs(5);
            let (mm, ui, _) = loop {
                if let Some(m) = minimap(&game) { break m; }
                assert!(Instant::now() < until, "no picture");
                std::thread::sleep(Duration::from_millis(20));
            };
            let found = crate::track::find(&mm, ui, place::camera(&mm, None), &world, &Default::default());
            let game_at = found.map(|(f, _)| ((f.at.0 + crop[0]) / 1.5 - 2048.0, 2048.0 - (f.at.1 + crop[1]) / 1.5));
            println!("{k}: found {:?} in the game {game_at:?}", found.map(|(f, _)| (f.at, f.off, f.held, f.sure())));
            std::thread::sleep(Duration::from_millis(700));
        }
    }

    /// By hand, with the game open: what the minimap shows and what the map draws there, side by side (`OW_DATA`,
    /// `OW_OUT`: folders, `OW_WORLD`: which of REGIONS).
    #[test]
    #[ignore]
    fn beside_the_game() {
        crate::true_pixels();
        let var = |k: &str| PathBuf::from(std::env::var(k).unwrap());
        let mut game = GameWindow::default();
        game.refresh("Aniimo");
        let world = world::load(&var("OW_DATA"), &world::REGIONS[var("OW_WORLD").to_string_lossy().parse::<usize>().unwrap()], &|_| {}).unwrap();
        let until = Instant::now() + Duration::from_secs(5);
        let mm = loop {
            if let Some(m) = minimap(&game) { break m; }
            assert!(Instant::now() < until, "no picture");
            std::thread::sleep(Duration::from_millis(20));
        };
        let (mm, ui, _) = mm;
        let rgb = |m: &Mat| image::RgbImage::from_fn(m.w as u32, m.h as u32, |x, y| { let i = (y as usize * m.w + x as usize) * m.c; image::Rgb([m.data[i + 2], m.data[i + 1], m.data[i]]) });
        rgb(&mm).save(var("OW_OUT").join("minimap.png")).unwrap();
        let (_, _, w, h) = game.client;
        let whole = loop {
            if let Some(m) = shared_capture::try_grab(game.handle, w, h, (0, 0, w, h), false, false) { break m; }
            assert!(Instant::now() < until, "no whole picture");
            std::thread::sleep(Duration::from_millis(20));
        };
        rgb(&alogs_sanctum::cv::resize(&whole, 1280, 720, 0.0, 0.0, alogs_sanctum::cv::Interp::Area)).save(var("OW_OUT").join("whole.png")).unwrap();
        let (wx, wy, ww, wh) = crate::mapcoord::part((w, h), ui);
        let words = whole.roi(wx as usize, wy as usize, ww as usize, wh as usize);
        println!("the game's map says {:?}", crate::mapcoord::read(&alogs_sanctum::ocr::OcrService::new(Some("en-US")), &words, ui));
        let found = crate::track::find(&mm, ui, place::camera(&mm, None), &world, &Default::default());
        println!("client {:?} ui {ui} found {found:?} in the game {:?}", game.client, found.map(|f| world.region.to_game(f.0.at)));
        if let Some((f, _)) = found {
            // the art there at the minimap's own scale
            let side = (mm.w as f64 / (1.2 * ui)).round() as usize;
            let (x, y) = ((f.at.0 - side as f64 / 2.0).max(0.0) as usize, (f.at.1 - side as f64 / 2.0).max(0.0) as usize);
            let part = world.art.roi(x, y, side.min(world.art.w - x), side.min(world.art.h - y));
            rgb(&alogs_sanctum::cv::resize(&part, mm.w, mm.h, 0.0, 0.0, alogs_sanctum::cv::Interp::Linear)).save(var("OW_OUT").join("art.png")).unwrap();
            let s = crate::settings::Settings { zoom: 1.2, size: 210.0, ..Default::default() };
            crate::draw::picture(&world, &s, game.client, f.at, None, None, &Default::default()).unwrap().save_png(var("OW_OUT").join("drawn.png")).unwrap();
        }
    }

    /// By hand, with the game open: both ways to read the cone on the same live pictures. Keeps no picture.
    #[test]
    #[ignore]
    fn cones_live() {
        crate::true_pixels();
        let mut game = GameWindow::default();
        game.refresh("Aniimo");
        let mut arrows = Facing::new(Path::new("assets"));
        let (t0, mut rows) = (Instant::now(), vec![]);
        let mut near = None;
        while t0.elapsed() < Duration::from_secs(number_of("OW_SECONDS", 90)) {
            std::thread::sleep(Duration::from_millis(25));
            let Some((mm, ui, _)) = minimap(&game) else { continue };
            arrows.read(&mm, ui);
            if !arrows.arrow() { continue; }
            near = place::camera(&mm, near);
            let old = vision::from_view_cone(&mm, ui);
            rows.push((old.0.filter(|_| old.1 >= 0.2), near));
        }
        let way = |a: f64, b: f64| (a - b + 540.0).rem_euclid(360.0) - 180.0;
        println!("{} pictures with the arrow; not read: old {}, new {}", rows.len(), rows.iter().filter(|r| r.0.is_none()).count(), rows.iter().filter(|r| r.1.is_none()).count());
        for (name, v) in [("old", rows.iter().map(|r| r.0).collect::<Vec<_>>()), ("new", rows.iter().map(|r| r.1).collect())] {
            // there and back within three pictures: no hand turns a camera so
            let mut back: Vec<f64> = v.windows(3).filter_map(|w| { let (a, b, c) = (w[0]?, w[1]?, w[2]?); let (p, q) = (way(b, a), way(c, b)); Some(if p * q < 0.0 { p.abs().min(q.abs()) } else { 0.0 }) }).collect();
            back.sort_by(f64::total_cmp);
            if back.is_empty() { continue; }
            let q = |p: f64| back[((back.len() - 1) as f64 * p) as usize];
            println!("{name}: to and fro {:.2} usually, {:.2} for 1 of 20, {:.2} for 1 of 100, {:.2} at most", q(0.5), q(0.95), q(0.99), q(1.0));
        }
        let mut apart: Vec<f64> = rows.iter().filter_map(|r| Some(way(r.0?, r.1?).abs())).collect();
        apart.sort_by(f64::total_cmp);
        if !apart.is_empty() { println!("apart: {:.2} usually, {:.2} for 1 of 20, {:.2} at most", apart[apart.len() / 2], apart[apart.len() * 95 / 100], apart[apart.len() - 1]); }
        let new: Vec<f64> = rows.iter().filter_map(|r| r.1).collect();
        println!("turned about {:.0} degrees in all", new.windows(2).map(|w| way(w[1], w[0]).abs()).sum::<f64>());
    }

    fn number_of(k: &str, usual: u64) -> u64 {
        std::env::var(k).ok().and_then(|v| v.parse().ok()).unwrap_or(usual)
    }
}

/// The player looked for on every one of these maps at once: the first when it is sure there (the others are then left),
/// else the surest of the others, else what the first said. (A cave's own map says so in 10 to 30 ms, the world's
/// after its slower half in 400: that is left out once another map's place fits better by a quarter than any here.)
fn each_map(look: impl Fn(&World, &dyn Fn(f64) -> bool) -> Option<(Found, f64)> + Send + Sync + 'static, maps: Vec<Arc<World>>) -> Option<(usize, (Found, f64))> {
    let (look, maps, next, over) = (Arc::new(look), Arc::new(maps), Arc::new(AtomicUsize::new(1)), Arc::new(AtomicBool::new(false)));
    let (tell, told) = std::sync::mpsc::channel();
    let best = Arc::new(Mutex::new(f64::MAX));
    for _ in 1..maps.len().min(6) {
        let (look, maps, next, over, tell, best) = (look.clone(), maps.clone(), next.clone(), over.clone(), tell.clone(), best.clone());
        std::thread::spawn(move || {
            below_normal();
            let _counted = Counted("search: lost, the other maps", crate::cost::thread_time());
            while !over.load(Ordering::Relaxed) {
                let i = next.fetch_add(1, Ordering::Relaxed);
                let Some(w) = maps.get(i) else { return };
                let better = |off: f64| *best.lock().unwrap() < 0.75 * off;
                if let Some(f) = look(w, &better).filter(|f| f.0.sure()) {
                    let mut b = best.lock().unwrap();
                    *b = b.min(f.0.off);
                    let _ = tell.send((i, f));
                }
            }
        });
    }
    drop(tell);
    let mine = look(&maps[0], &|off| *best.lock().unwrap() < 0.75 * off);
    if mine.is_some_and(|f| f.0.sure()) {
        over.store(true, Ordering::Relaxed);
        return mine.map(|f| (0, f));
    }
    told.iter().min_by(|a: &(usize, (Found, f64)), b| a.1.0.off.total_cmp(&b.1.0.off)).or(mine.map(|f| (0, f)))
}

#[cfg(test)]
mod shortcut_tests {
    use super::*;

    /// A menu over a player standing still: the place is there yet, the shortcuts are not.
    #[test]
    fn the_shortcuts_count_only_with_the_minimap_up() {
        let t = Instant::now();
        let s = Seen { client: Some((0, 0, 1920, 1080)), place: Some((5.0, 5.0)), minimap: Some(t), ..Seen::default() };
        assert!(s.playing(t) && s.playing(t + Duration::from_millis(120)));
        // missed twice at the pace of "Lighter" (a turn every 50 ms, the arrow asked for again 60 ms after a miss), and the
        // work of the turn that sees it again
        assert!(s.playing(t + Duration::from_millis(5 * 50 + 40)), "two looks are no menu");
        assert!(!s.playing(t + Duration::from_millis(400)), "the minimap went");
        assert!(!Seen { minimap: None, ..s.clone() }.playing(t) && !Seen { place: None, ..s.clone() }.playing(t) && !Seen { client: None, ..s }.playing(t));
    }
}

#[cfg(test)]
mod tests {
    /// By hand: how soon the player is found when a world begins with them lost, on each of its maps (`OW_DATA`,
    /// `OW_WORLD`): minimaps made from their arts, at six pins' places each.
    #[test]
    #[ignore]
    fn how_soon_a_cave_is_found() {
        let w = Arc::new(crate::world::kept(std::path::Path::new(&std::env::var("OW_DATA").unwrap()), &crate::world::REGIONS[std::env::var("OW_WORLD").map_or(1, |s| s.parse().unwrap())]).unwrap());
        let maps: Vec<Arc<super::World>> = std::iter::once(w.clone()).chain(w.floors.iter().cloned()).collect();
        for (i, of) in maps.iter().enumerate() {
            for n in 1..7 {
                let Some(p) = of.pins.get(of.pins.len() * n / 7) else { continue };
                let mm = crate::place::tests::minimap(&of.art, (f64::from(p.x), f64::from(p.y)), 2.0, &Default::default(), 30.0);
                let t = std::time::Instant::now();
                let got = super::each_map(crate::track::Track::default().whole(&mm, 2.0, Some(30.0)), maps.clone());
                let took = t.elapsed().as_millis();
                println!("  {}: {took} ms, {}", of.region.name, got.map_or("nothing".into(), |(on, f)| format!("{} on {} off {:.1}{}", if f.0.sure() { "sure" } else { "unsure" }, maps[on].region.name, f.0.off, if on == i && (f.0.at.0 - f64::from(p.x)).hypot(f.0.at.1 - f64::from(p.y)) < 6.0 { ", right" } else { ", OTHER" })));
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
        }
    }

    use super::*;

    /// The log compares the game's own map with the place had in the game's metres: there and back they are the same, in
    /// the second part of Idyll too, whose places the game writes moved.
    #[test]
    fn a_place_is_logged_as_the_games_map_writes_it() {
        for (region, said) in [(&world::REGIONS[0], (-1459.0, 805.0)), (&world::REGIONS[1], (2300.0, -1900.0)), (&world::REGIONS[2], (52.0, 475.0))] {
            let w = World::of(region, vec![], vec![]);
            let moved = if region.scene == 3003 { (said.0 - SHARED.0, said.1 - SHARED.1) } else { said };
            let at = region.to_art(moved);
            assert_eq!(metres(&w, at), (said.0 as i32, said.1 as i32), "{}", region.name);
            assert_eq!(Trace::at(&w, Some(at)), format!("{},{}", said.0 as i32, said.1 as i32));
        }
    }

    /// As far from the window's left edge on a 21:9 window as on a 16:9 one as high (players' pictures at 3440 x 1440
    /// show its middle at 244, 185); up to 16:9 where it was always looked for.
    #[test]
    fn the_minimap_is_at_the_left_edge_of_any_window() {
        for (size, at) in [
            ((1280, 720), (50, 21, 140, 140)), ((1920, 1080), (75, 32, 210, 210)), ((1920, 1200), (75, 32, 210, 210)), ((2560, 1440), (100, 43, 280, 280)), ((3840, 2160), (150, 64, 420, 420)),
            ((2560, 1080), (75, 32, 210, 210)), ((3440, 1440), (100, 43, 280, 280)), ((5120, 2160), (150, 64, 420, 420)),
        ] {
            assert_eq!(minimap_at(size), at, "{size:?}");
        }
    }

    /// A drawn window with the minimap where the game has it, cut out of it as every look does: the player is found.
    #[test]
    fn the_player_is_found_on_a_window_of_any_width() {
        let (art, tone, at) = (crate::place::tests::world(), place::Tone::default(), (412.0, 305.0));
        let small = place::Small::new(&art);
        for size in [(1920, 1080), (2560, 1440), (2560, 1080), (3440, 1440)] {
            let (w, h) = (size.0 as usize, size.1 as usize);
            let ui = vision::ui_scale(w, h);
            let drawn = crate::place::tests::minimap(&art, at, ui, &tone, 130.0);
            let (left, top) = ((75.0 * ui).round() as usize, (32.0 * ui).round() as usize);
            let mut window = Mat::filled(w, h, 3, 90);
            for y in 0..drawn.h {
                let i = ((top + y) * w + left) * 3;
                window.data[i..i + drawn.w * 3].copy_from_slice(drawn.row(y));
            }
            let (x, y, pw, ph) = minimap_at(size);
            let mm = window.roi(x as usize, y as usize, pw as usize, ph as usize);
            let found = place::search(&place::Look::whole(&mm, ui, place::DRAWN, place::camera(&mm, None), &tone), &art, &small);
            assert!(found.is_some_and(|f| f.sure() && (f.at.0 - at.0).hypot(f.at.1 - at.1) < 1.0), "{w} x {h}: {found:?}");
        }
    }
}

#[cfg(test)]
mod checks_by_hand {
    use super::*;

    /// By hand: at which size the minimap in recorded pictures (`OW_PICS`, a folder of `record`'s; `OW_UI`, screen
    /// pixels a 1080p pixel in them) fits the art of a world (`OW_DATA`, `OW_WORLD` its number) around a place
    /// (`OW_AT`, game metres "x,z"): each picture's best of many sizes, whether it is followed into it, and what a search says.
    #[test]
    #[ignore]
    fn sizes_in_pictures() {
        let var = |k: &str| std::env::var(k).unwrap();
        let w = world::load(Path::new(&var("OW_DATA")), &world::REGIONS[var("OW_WORLD").parse::<usize>().unwrap()], &|_| {}).unwrap();
        let at: Vec<f64> = var("OW_AT").split(',').map(|v| v.parse().unwrap()).collect();
        let (near, ui) = (w.region.to_art((at[0], at[1])), var("OW_UI").parse::<f64>().unwrap());
        let mut files: Vec<_> = std::fs::read_dir(var("OW_PICS")).unwrap().flatten().map(|e| e.path()).filter(|p| p.file_name().unwrap().to_string_lossy().starts_with('f')).collect();
        files.sort();
        for f in files {
            let p = image::open(&f).unwrap().to_rgb8();
            let rc = minimap_at((p.width() as i32, p.height() as i32));
            let (x0, y0, pw, ph) = (rc.0 as u32, rc.1 as u32, rc.2 as u32, rc.3 as u32);
            let mm = Mat { w: pw as usize, h: ph as usize, c: 3, data: (0..ph).flat_map(|y| (0..pw).map(move |x| (x, y))).flat_map(|(x, y)| { let q = p.get_pixel(x0 + x, y0 + y).0; [q[2], q[1], q[0]] }).collect() };
            let cone = place::camera(&mm, None);
            let mut all: Vec<(f64, crate::place::Fit)> = (40..=130).step_by(2).map(|z| f64::from(z) / 100.0).map(|z| (z, crate::track::View::new(&mm, ui, z, cone, &Default::default(), &w).around(near, 60))).collect();
            all.sort_by(|a, b| a.1.off.total_cmp(&b.1.off));
            println!("{}: {}", f.file_name().unwrap().to_string_lossy(), all.iter().take(3).map(|(z, f)| { let g = w.region.to_game(f.at); format!("x{z:.2} off {:.2} held {:.2} at {:.0},{:.0}", f.off, f.held, g.0, g.1) }).collect::<Vec<_>>().join(" | "));
            // followed into it, from the usual size and a little beside the place
            let (mut track, t0) = (crate::track::Track::default(), Instant::now());
            track.set((all[0].1.at.0 + 4.0, all[0].1.at.1 - 3.0), t0, t0, place::DRAWN);
            let when = t0 + Duration::from_millis(60);
            let got = track.step(&mm, ui, cone, &w, when, when);
            println!("    followed: {} x{:.2} in {:.1} ms", got.map_or("no".into(), |p| format!("{:.1} px off", (p.0 - all[0].1.at.0).hypot(p.1 - all[0].1.at.1))), track.zoom(), t0.elapsed().as_secs_f64() * 1000.0);
            let t = Instant::now();
            let found = crate::track::find(&mm, ui, cone, &w, &Default::default());
            println!("    searched: {:?} in {} ms", found.map(|(f, z)| { let g = w.region.to_game(f.at); format!("{} x{z:.2} off {:.2} next {:.2} held {:.2} at {:.0},{:.0}", if f.sure() { "sure" } else { "unsure" }, f.off, f.next, f.held, g.0, g.1) }), t.elapsed().as_millis());
        }
    }

    /// By hand, with the game open: the minimap (`OW_OUT/mm.png`, and `mm-pins.png` with a cross where each pin of the
    /// map found lies), for reading the game's checkmarks. `OW_DATA`: the maps.
    #[test]
    #[ignore]
    fn minimap_with_pins() {
        crate::true_pixels();
        let out = PathBuf::from(std::env::var("OW_OUT").unwrap());
        let top = world::load(Path::new(&std::env::var("OW_DATA").unwrap()), &world::REGIONS[0], &|_| {}).unwrap();
        let maps: Vec<Arc<World>> = std::iter::once(Arc::new(world::load(Path::new(&std::env::var("OW_DATA").unwrap()), &world::REGIONS[0], &|_| {}).unwrap())).chain(top.floors.iter().cloned()).collect();
        let mut game = GameWindow::default();
        game.refresh("Aniimo");
        let until = Instant::now() + Duration::from_secs(5);
        let (mm, ui, _) = loop {
            if let Some(m) = minimap(&game) { break m; }
            assert!(Instant::now() < until, "no picture");
            std::thread::sleep(Duration::from_millis(20));
        };
        let rgb = |m: &Mat| image::RgbImage::from_fn(m.w as u32, m.h as u32, |x, y| { let i = (y as usize * m.w + x as usize) * m.c; image::Rgb([m.data[i + 2], m.data[i + 1], m.data[i]]) });
        let mut pic = rgb(&mm);
        pic.save(out.join("mm.png")).unwrap();
        let cone = place::camera(&mm, None);
        let found = maps.iter().filter_map(|w| crate::track::find(&mm, ui, cone, w, &Default::default()).filter(|f| f.0.sure()).map(|f| (w.clone(), f))).min_by(|a, b| a.1.0.off.total_cmp(&b.1.0.off));
        let Some((w, (f, zoom))) = found else { panic!("not found") };
        println!("on {} at {:?} (game {:?}) zoom {zoom} ui {ui}, minimap {}x{}", w.region.name, f.at, w.region.to_game(f.at), mm.w, mm.h);
        let k = zoom * ui;
        let (cx, cy) = (mm.w as f64 / 2.0, mm.h as f64 / 2.0);
        for p in &w.pins {
            let (x, y) = (cx + (f64::from(p.x) - f.at.0) * k, cy + (f64::from(p.y) - f.at.1) * k);
            if (x - cx).hypot(y - cy) > cx {
                continue;
            }
            let (bx, by, r) = (x + 9.0 * ui, y + 9.0 * ui, 5.0 * ui);
            let (mut all, mut green, mut white, mut teal) = (0, 0, 0, 0);
            for yy in (by - r) as i32..=(by + r) as i32 {
                for xx in (bx - r) as i32..=(bx + r) as i32 {
                    if xx < 0 || yy < 0 || xx >= mm.w as i32 || yy >= mm.h as i32 || (f64::from(xx) - bx).hypot(f64::from(yy) - by) > r { continue }
                    let i = (yy as usize * mm.w + xx as usize) * 3;
                    let (b, g, rr) = (i32::from(mm.data[i]), i32::from(mm.data[i + 1]), i32::from(mm.data[i + 2]));
                    all += 1;
                    green += i32::from(g > 140 && g - rr > 25 && g - b > 60);
                    teal += i32::from(b > 170 && g > 140 && rr < 130 && b - rr > 60);
                    white += i32::from(b > 200 && g > 200 && rr > 200);
                }
            }
            if p.check.is_none() { continue }
            println!("  {:>6.1},{:>6.1}  green {:>3}% white {:>3}% teal {:>3}%  {}  {}", x, y, 100 * green / all.max(1), 100 * white / all.max(1), 100 * teal / all.max(1), w.kinds[p.kind].name, p.check.as_deref().unwrap_or("-"));
            for d in -4i32..=4 {
                for (px, py) in [(x as i32 + d, y as i32), (x as i32, y as i32 + d)] {
                    if px >= 0 && py >= 0 && (px as u32) < pic.width() && (py as u32) < pic.height() {
                        pic.put_pixel(px as u32, py as u32, image::Rgb([255, 0, 255]));
                    }
                }
            }
        }
        pic.save(out.join("mm-pins.png")).unwrap();
        let mut t = crate::ticks::Ticks::default();
        let mut got = vec![];
        for _ in 0..3 {
            got = t.look(&mm, ui, zoom, &w, f.at);
        }
        println!("one colour: {}", super::plain(&mm));
        println!("ticked: {:?}", got.iter().map(|k| { let p = w.pins.iter().find(|p| &p.key == k).unwrap(); format!("{} {}", w.kinds[p.kind].name, p.key) }).collect::<Vec<_>>());
    }
}

/// A window of this plug-in (the map, its menu) is the one in front.
fn ours_in_front() -> bool {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
        let mut pid = 0u32;
        GetWindowThreadProcessId(GetForegroundWindow(), &mut pid);
        return pid == std::process::id();
    }
    #[cfg(not(windows))]
    false
}

/// The minimap is about one colour (open sea, plain ground): nothing in it to tell a place by, so nothing either to say
/// that a place the game's map gives is wrong. Its grey levels inside the rim spread less than this.
const PLAIN: f64 = 6.0;

fn plain(mm: &Mat) -> bool {
    let (cx, cy, r) = (mm.w as f64 / 2.0, mm.h as f64 / 2.0, mm.w.min(mm.h) as f64 * 0.4);
    let (mut n, mut sum, mut sq) = (0.0, 0.0, 0.0);
    for y in (0..mm.h).step_by(2) {
        for x in (0..mm.w).step_by(2) {
            if (x as f64 - cx).hypot(y as f64 - cy) > r {
                continue;
            }
            let i = (y * mm.w + x) * mm.c;
            let g = (f64::from(mm.data[i]) + f64::from(mm.data[i + 1]) + f64::from(mm.data[i + 2])) / 3.0;
            (n, sum, sq) = (n + 1.0, sum + g, sq + g * g);
        }
    }
    n > 0.0 && (sq / n - (sum / n).powi(2)).max(0.0).sqrt() < PLAIN
}

#[cfg(test)]
mod plain_tests {
    /// Open sea is one colour; a cave's walls and floors aren't.
    #[test]
    fn one_colour_or_not() {
        let sea = alogs_sanctum::cv::Mat::filled(200, 200, 3, 90);
        assert!(super::plain(&sea));
        let mut cave = sea.clone();
        for (i, v) in cave.data.iter_mut().enumerate() {
            if (i / 3 / 200 / 20 + i / 3 % 200 / 20) % 2 == 0 {
                *v = 40;
            }
        }
        assert!(!super::plain(&cave));
    }
}

#[cfg(test)]
mod record_by_hand {
    use super::*;

    /// By hand, with the game open: what the app's copies of the game's picture cost, by what is asked of it, for
    /// `OW_SECONDS` (12). `OW_CASE`: `none`; `minimap` (30 a second); `box` (the prompts' part too, four times a second
    /// through the same reader, as up to 0.5.6: the app copies the box around both 30 times a second); `split` (the
    /// prompts' part through a reader of its own); `whole` (the whole picture every 400 ms, or `OW_WHOLE_MS`, through
    /// the same reader); `whole4` (the whole picture, a quarter its size, through a reader of its own, as the full
    /// map's watch has it). The game's frames a second are
    /// read off Steam's counter (top right) once a second, through a third reader, the same in every case.
    #[test]
    #[ignore]
    fn capture_cost() {
        use alogs_capture::shared::SharedCapture;
        crate::true_pixels();
        let case = std::env::var("OW_CASE").unwrap_or_else(|_| "minimap".into());
        let secs: u64 = std::env::var("OW_SECONDS").ok().and_then(|s| s.parse().ok()).unwrap_or(12);
        let mut game = GameWindow::default();
        game.refresh("Aniimo");
        let (_, _, w, h) = game.client;
        let ui = vision::ui_scale(w as usize, h as usize);
        let ocr = alogs_sanctum::ocr::OcrService::new(Some("en-US"));
        let (mut own, mut counter) = (SharedCapture::new(1), SharedCapture::new(2));
        let shares = |(x, y, pw, ph): (i32, i32, i32, i32)| (f64::from(x) / f64::from(w), f64::from(y) / f64::from(h), f64::from(x + pw) / f64::from(w), f64::from(y + ph) / f64::from(h));
        let prompts = crate::prompt::part((w, h), ui);
        let whole_every = std::env::var("OW_WHOLE_MS").ok().and_then(|s| s.parse::<u64>().ok()).map_or(12, |ms| (ms / 33).max(1));
        let t0 = Instant::now();
        let (mut looks, mut got, mut extra, mut copy, mut fps, mut said) = (0u32, 0u32, 0u32, vec![], vec![], Instant::now());
        let mut turn = 0u64;
        while t0.elapsed() < Duration::from_secs(secs) {
            let t = Instant::now();
            if case != "none" {
                looks += 1;
                if minimap(&game).is_some() {
                    got += 1;
                    copy.push(shared_capture::copy_ms());
                }
            }
            // every 250 ms the prompts, every 400 ms (`OW_WHOLE_MS`) the whole
            let (fourth, whole) = (turn.is_multiple_of(8), turn.is_multiple_of(whole_every));
            match case.as_str() {
                "box" if fourth => extra += u32::from(shared_capture::try_grab(game.handle, w, h, prompts, false, true).is_some()),
                "split" if fourth => extra += u32::from(own.read_area(game.handle, shares(prompts), 0).is_some()),
                "whole" if whole => extra += u32::from(shared_capture::try_grab(game.handle, w, h, (0, 0, w, h), false, true).is_some()),
                "whole4" if whole => extra += u32::from(own.read_area(game.handle, (0.0, 0.0, 1.0, 1.0), 4).is_some()),
                _ => {}
            }
            if said.elapsed() >= Duration::from_secs(1) {
                said = Instant::now();
                // Steam's counter: "FPS 118" at the top right
                if let Some(im) = counter.read_area(game.handle, (0.82, 0.0, 0.94, 0.03), 0) {
                    let m = Mat { w: im.width, h: im.height, c: 3, data: im.data.chunks_exact(3).flat_map(|p| [p[2], p[1], p[0]]).collect() };
                    let text = ocr.read(&m);
                    if std::env::var("OW_SAY").is_ok() {
                        println!("  {text:?}");
                    }
                    // the first number after "FPS", two or three figures (the arrows after it read as figures too)
                    if let Some(v) = text.split("FPS").nth(1).and_then(|r| r.split_whitespace().next()).filter(|n| (2..=3).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_digit())).and_then(|n| n.parse::<f64>().ok()) {
                        fps.push(v);
                    }
                }
            }
            turn += 1;
            std::thread::sleep(LOOK.saturating_sub(t.elapsed()));
        }
        copy.sort_by(f64::total_cmp);
        let mean = |v: &[f64]| if v.is_empty() { 0.0 } else { v.iter().sum::<f64>() / v.len() as f64 };
        fps.drain(..fps.len().min(2));
        fps.sort_by(f64::total_cmp);
        println!("{case}: {got} of {looks} minimaps, {extra} other pictures; the app's copy {:.2} ms usually, {:.2} ms for 1 in 10; the game {:.0} frames a second usually (mean {:.1}, lowest {:.0}, {} readings)",
            copy.get(copy.len() / 2).copied().unwrap_or(0.0), copy.get(copy.len() * 9 / 10).copied().unwrap_or(0.0), fps.get(fps.len() / 2).copied().unwrap_or(0.0), mean(&fps), fps.first().copied().unwrap_or(0.0), fps.len());
    }

    /// By hand: what the parts of a look cost on real pictures of play (`OW_PICS`: a folder of whole pictures of the
    /// game, 16:9): the arrow looked for with nothing known and with the way it faced a moment ago, the camera's cone,
    /// and the prompts' part read (OCR).
    #[test]
    #[ignore]
    fn look_costs() {
        let assets = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets");
        let mut arrows = HeadingDetector::new(&assets.join("player_arrow.png"), &assets);
        let ocr = alogs_sanctum::ocr::OcrService::new(Some("en-US"));
        let (mut cold, mut warm, mut cone, mut read, mut seen, mut named) = (vec![], vec![], vec![], vec![], 0, 0);
        let mut pics: Vec<PathBuf> = std::fs::read_dir(std::env::var("OW_PICS").unwrap()).unwrap().flatten().map(|e| e.path()).collect();
        pics.sort();
        let n = std::env::var("OW_COUNT").ok().and_then(|s| s.parse().ok()).unwrap_or(40usize);
        let step = (pics.len() / n).max(1);
        for p in pics.iter().step_by(step) {
            let Ok(pic) = image::open(p) else { continue };
            let pic = pic.to_rgb8();
            let (w, h) = (pic.width() as usize, pic.height() as usize);
            let ui = vision::ui_scale(w, h);
            let part = |(x, y, pw, ph): (i32, i32, i32, i32)| {
                let (x, y, pw, ph) = (x as usize, y as usize, (pw as usize).min(w - x as usize), (ph as usize).min(h - y as usize));
                Mat { w: pw, h: ph, c: 3, data: (0..ph).flat_map(|r| (0..pw).map(move |c| (r, c))).flat_map(|(r, c)| { let q = pic.get_pixel((x + c) as u32, (y + r) as u32).0; [q[2], q[1], q[0]] }).collect() }
            };
            let mm = part(minimap_at((w as i32, h as i32)));
            let t = Instant::now();
            let found = arrows.detect(&mm, ui, None);
            cold.push(t.elapsed().as_secs_f64() * 1000.0);
            if let Some(a) = found {
                seen += 1;
                let t = Instant::now();
                let _ = arrows.detect(&mm, ui, Some(a + 5.0));
                warm.push(t.elapsed().as_secs_f64() * 1000.0);
                let t = Instant::now();
                let _ = place::camera(&mm, None);
                cone.push(t.elapsed().as_secs_f64() * 1000.0);
            }
            let prompts = part(crate::prompt::part((w as i32, h as i32), ui));
            let t = Instant::now();
            let names = crate::prompt::names(&ocr.read(&prompts));
            read.push(t.elapsed().as_secs_f64() * 1000.0);
            named += usize::from(!names.is_empty());
        }
        let med = |v: &mut Vec<f64>| { v.sort_by(f64::total_cmp); (v.get(v.len() / 2).copied().unwrap_or(0.0), v.get(v.len() * 9 / 10).copied().unwrap_or(0.0)) };
        let (c, w, k, r) = (med(&mut cold), med(&mut warm), med(&mut cone), med(&mut read));
        println!("{} pictures, the arrow in {seen}: looked for with nothing known {:.2} ms (1 in 10: {:.2}), with its last way {:.2} ms ({:.2}), the cone {:.2} ms ({:.2}); the prompts read {:.1} ms ({:.1}), words in {named}", cold.len(), c.0, c.1, w.0, w.1, k.0, k.1, r.0, r.1);
    }

    /// By hand: what is read of the prompts in pictures of play (`OW_PICS`: a folder of whole pictures of the game,
    /// 16:9, of any size), line by line and as the names F acts on.
    #[test]
    #[ignore]
    fn prompts_in_pictures() {
        let ocr = alogs_sanctum::ocr::OcrService::new(Some("en-US"));
        for p in std::fs::read_dir(std::env::var("OW_PICS").unwrap()).unwrap().flatten().map(|e| e.path()) {
            let Ok(pic) = image::open(&p) else { continue };
            // (at 4K and at 1080p, as the game is played)
            for w in [3840u32, 1920] {
                let pic = image::imageops::resize(&pic.to_rgb8(), w, w * 9 / 16, image::imageops::FilterType::Triangle);
                let (w, h) = (pic.width() as i32, pic.height() as i32);
                let (x, y, pw, ph) = crate::prompt::part((w, h), vision::ui_scale(w as usize, h as usize));
                let m = Mat { w: pw as usize, h: ph as usize, c: 3, data: (0..ph).flat_map(|r| (0..pw).map(move |c| (r, c))).flat_map(|(r, c)| { let q = pic.get_pixel((x + c) as u32, (y + r) as u32).0; [q[2], q[1], q[0]] }).collect() };
                let text = ocr.read(&m);
                println!("{} at {w}: {text:?} -> {:?}", p.file_name().unwrap().to_string_lossy(), crate::prompt::names(&text));
            }
        }
    }

    /// By hand, with the game open: what one look for the player's arrow costs with nothing known (as when the minimap
    /// is covered or gone), on the picture as it is now.
    #[test]
    #[ignore]
    fn arrow_cost() {
        crate::true_pixels();
        let assets = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets");
        let mut game = GameWindow::default();
        game.refresh("Aniimo");
        let until = Instant::now() + Duration::from_secs(5);
        let (mm, ui, _) = loop {
            if let Some(m) = minimap(&game) { break m; }
            assert!(Instant::now() < until, "no picture");
            std::thread::sleep(Duration::from_millis(20));
        };
        let mut arrows = HeadingDetector::new(&assets.join("player_arrow.png"), &assets);
        let t = Instant::now();
        let mut seen = 0;
        for _ in 0..50 {
            seen += usize::from(arrows.detect(&mm, ui, None).is_some());
        }
        println!("{}x{} ui {ui}: {:.2} ms a look with nothing known, the arrow seen in {seen} of 50", mm.w, mm.h, t.elapsed().as_secs_f64() * 20.0);
        let t = Instant::now();
        let mut cones = 0;
        for _ in 0..50 {
            cones += usize::from(place::camera(&mm, None).is_some());
        }
        println!("the camera's cone looked for: {:.2} ms ({cones} of 50)", t.elapsed().as_secs_f64() * 20.0);
        let (t, mut got) = (Instant::now(), 0);
        for _ in 0..50 {
            got += usize::from(minimap(&game).is_some());
            std::thread::sleep(Duration::from_millis(5));
        }
        println!("the minimap's picture taken: {:.2} ms ({got} of 50)", (t.elapsed().as_secs_f64() - 0.25) * 20.0);
    }

    /// By hand, with the game open: a part of its picture (`OW_PART`: left, top, right, bottom as shares of it), half
    /// its size, every `OW_EVERY` ms (500) for `OW_SECONDS` (60), into `OW_OUT`. Never commit the pictures.
    #[test]
    #[ignore]
    fn record_part() {
        crate::true_pixels();
        let out = PathBuf::from(std::env::var("OW_OUT").unwrap());
        let number = |k: &str, usual: u64| std::env::var(k).ok().and_then(|s| s.parse().ok()).unwrap_or(usual);
        let part: Vec<f64> = std::env::var("OW_PART").unwrap().split(',').map(|n| n.parse().unwrap()).collect();
        let mut game = GameWindow::default();
        game.refresh("Aniimo");
        let mut reader = alogs_capture::shared::SharedCapture::new(9);
        let (t0, mut n) = (Instant::now(), 0);
        while t0.elapsed() < Duration::from_secs(number("OW_SECONDS", 60)) {
            if let Some(im) = reader.read_area(game.handle, (part[0], part[1], part[2], part[3]), 2)
                && let Some(pic) = image::RgbImage::from_raw(im.width as u32, im.height as u32, im.data)
            {
                pic.save(out.join(format!("p{:07}.png", t0.elapsed().as_millis()))).unwrap();
                n += 1;
            }
            std::thread::sleep(Duration::from_millis(number("OW_EVERY", 500)));
        }
        println!("{n} pictures");
    }

    /// By hand, with the game open: the whole game picture every `OW_EVERY` ms (500) for `OW_SECONDS` (60), shrunk
    /// `OW_SHRINK` times (3), into `OW_OUT` (for finding where the game tells what was picked up, and the full map's
    /// pictures for fullmap.rs). Never commit the pictures.
    #[test]
    #[ignore]
    fn record() {
        crate::true_pixels();
        let out = PathBuf::from(std::env::var("OW_OUT").unwrap());
        let number = |k: &str, usual: u64| std::env::var(k).ok().and_then(|s| s.parse().ok()).unwrap_or(usual);
        let (secs, every, shrink) = (number("OW_SECONDS", 60), number("OW_EVERY", 500), number("OW_SHRINK", 3) as usize);
        let mut game = GameWindow::default();
        game.refresh("Aniimo");
        let t0 = Instant::now();
        let mut n = 0;
        while t0.elapsed() < Duration::from_secs(secs) {
            let (_, _, w, h) = game.client;
            shared_capture::keep_pace();
            if let Some(m) = shared_capture::try_grab(game.handle, w, h, (0, 0, w, h), false, true) {
                let small = alogs_sanctum::cv::resize(&m, m.w / shrink, m.h / shrink, 0.0, 0.0, alogs_sanctum::cv::Interp::Area);
                let pic = image::RgbImage::from_fn(small.w as u32, small.h as u32, |x, y| { let i = (y as usize * small.w + x as usize) * 3; image::Rgb([small.data[i + 2], small.data[i + 1], small.data[i]]) });
                pic.save(out.join(format!("f{n:03}-{:05}.png", t0.elapsed().as_millis()))).unwrap();
                n += 1;
            }
            std::thread::sleep(Duration::from_millis(every));
        }
        println!("{n} pictures");
    }
}

/// Reads the full map's coordinates (mapcoord.rs) on a thread of its own, one Windows OCR for all of them. (Up to 0.5.6
/// a thread and an OCR were made for every read, once a second while the map was open.)
fn words_reader() -> (std::sync::mpsc::Sender<(Mat, f64)>, std::sync::mpsc::Receiver<Option<P2>>) {
    let (ask, asks) = std::sync::mpsc::channel::<(Mat, f64)>();
    let (tell, told) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        below_normal();
        let ocr = alogs_sanctum::ocr::OcrService::new(Some("en-US"));
        while let Ok((words, ui)) = asks.recv() {
            if tell.send(crate::cost::spent("map words", || crate::mapcoord::read(&ocr, &words, ui))).is_err() {
                break;
            }
        }
    });
    (ask, told)
}

/// What the prompts named: on which map, where the player was, and when the picture was taken.
pub type Offered = (&'static str, Vec<String>, P2, Instant);

/// A picture of the prompts to be read: when it was taken, the interface's scale, and the names that may be on it.
struct Prompts {
    picture: Mat,
    taken: Instant,
    ui: f64,
    names: Vec<String>,
}

/// Reads the prompts' pictures (prompt.rs) on a thread of its own: which of the names that may be there are, drawn with
/// the game's own font in the game's own language (tongue.rs, words.rs); by Windows' OCR where that font can't be had.
#[allow(clippy::type_complexity)]
fn prompt_reader(data: PathBuf) -> (std::sync::mpsc::Sender<Prompts>, std::sync::mpsc::Receiver<(Vec<String>, Instant)>) {
    let (ask, asks) = std::sync::mpsc::channel::<Prompts>();
    let (tell, told) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        below_normal();
        // (not beside the map's own loading: read once that is up, or when there is something to read)
        let first = asks.recv_timeout(AFTER_FIRST / 2).ok();
        let in_the_game = || {
            let t = Instant::now();
            let tongue = crate::tongue::Tongue::new(&crate::tongue::now(), alogs_gamedata::gamedata::find_game_data(Some(&player_log())), &crate::tongue::names(&data));
            crate::proof::line(&if tongue.font.is_none() { format!("the game's font could not be read ({}): prompts are read by Windows", tongue.code) }
                else if tongue.english() { "prompts are told by the game's own font".into() }
                else { let (all, said, written) = tongue.knows(); format!("prompts are told by the game's own font in {}: {said} of {all} names in its words, {written} of them can be written, ready in {:.0} ms", tongue.code, t.elapsed().as_secs_f64() * 1e3) });
            tongue
        };
        let mut tongue = in_the_game();
        let mut asked = Instant::now();
        let mut ocr = None;
        // each picture's names go back with when it was taken
        for p in first.into_iter().chain(asks.iter()) {
            // (the player may set the game to another language as it runs)
            if asked.elapsed() > Duration::from_secs(10) {
                asked = Instant::now();
                if crate::tongue::now() != tongue.code {
                    (tongue, ocr) = (in_the_game(), None);
                }
            }
            tongue.learn(&p.names.iter().cloned().collect());
            // (nothing it could name lies there: not looked at, only passed on in its turn)
            let names = if p.names.is_empty() { vec![] } else { crate::cost::spent("prompts", || crate::prompt::shown(&tongue, &p.picture, p.ui, &p.names).unwrap_or_else(|| {
                let reader = ocr.get_or_insert_with(|| alogs_sanctum::ocr::OcrService::new(Some(alogs_gamedata::gamewords::ocr_language(&tongue.code))));
                crate::prompt::in_english(&tongue, crate::prompt::names(&reader.read(&p.picture)), &p.names)
            })) };
            if tell.send((names, p.taken)).is_err() {
                break;
            }
        }
    });
    (ask, told)
}
