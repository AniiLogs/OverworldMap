//! Where the player is: which world from the game's log, the minimap from aLogs' shared capture, the way they face and
//! the arrow from Sanctum Helper's reader, and their place on the map (place.rs). Thirty pictures a second; the drawing
//! glides between them (draw.rs).

use crate::place::{self, Found, Look};
use crate::world::{self, Region, World};
use alogs_gamelog::{LogWatcher, SystemClock, scene_of};
use alogs_sanctum::capture::GameWindow;
use alogs_sanctum::cv::Mat;
use alogs_sanctum::detectors::{self, Anchor, RegionF};
use alogs_sanctum::engine::heading::{AngleFilter, HeadingSmoother, corner_rect, in_corner};
use alogs_sanctum::shared_capture;
use alogs_sanctum::vision::{self, HeadingDetector, P2};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const LOOK: Duration = Duration::from_millis(33);
/// The minimap on a 1080p screen, as Sanctum Helper has it.
const MINIMAP: RegionF = RegionF { x: 75.0, y: 32.0, w: 210.0, h: 210.0 };
/// No place for this long: the map goes (a menu, a cutscene, a loading screen, or somewhere the map doesn't show).
const GONE: Duration = Duration::from_millis(1500);
/// ...but this long while the minimap shows and only can't be told apart (bare ground).
const HELD: Duration = Duration::from_secs(6);
/// After this the whole map is searched again (a teleport).
/// Lines scoring less than this are followed, but checked (bare ground).
const WEAK: f64 = 0.30;
const LOST: Duration = Duration::from_millis(600);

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
    pub score: f64,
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
    pub report: Mutex<Report>,
    /// The world whose map is loaded (the player found on it or not yet).
    pub world: Mutex<Option<Arc<World>>>,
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
    retry: Instant,
}

impl Facing {
    fn new(assets: &Path) -> Facing {
        Facing { arrows: HeadingDetector::new(&assets.join("player_arrow.png"), assets), smooth: HeadingSmoother::default(), cone: AngleFilter::default(),
            heading: None, camera: None, retry: Instant::now() }
    }

    fn read(&mut self, mm: &Mat, ui: f64) {
        let now = Instant::now();
        let fresh = self.heading.filter(|h| h.1.elapsed() < Duration::from_millis(500));
        // without a hint it looks at every direction, which costs more: twice a second then
        if now >= self.retry {
            match self.arrows.detect(mm, ui, fresh.map(|h| h.0)) {
                Some(h) => {
                    if fresh.is_none() {
                        self.smooth.reset();
                    }
                    self.heading = Some((self.smooth.next(h, now, 0.06), now));
                }
                None => self.retry = now + Duration::from_millis(if fresh.is_some() { 60 } else { 500 }),
            }
        }
        if let (Some(c), sure) = vision::from_view_cone(mm, ui)
            && sure >= 0.2
        {
            let c = if self.camera.is_some_and(|c| c.1.elapsed() < Duration::from_secs(1)) { self.cone.next(c, now) } else { self.cone.reset(c, now) };
            self.camera = Some((c, now));
        }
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

/// Following on one world's map.
#[derive(Default)]
struct Track {
    /// How the minimap is drawn now (Region::zooms); 0 until found.
    zoom: f64,
    at: Option<P2>,
    speed: P2,
    /// When the picture of the last sure place was taken.
    last: Option<Instant>,
    /// When it was set anew: a search of the whole map takes a second or more, so its picture is old already.
    begun: Option<Instant>,
    score: f64,
}

impl Track {
    fn set(&mut self, at: P2, when: Instant, score: f64, zoom: f64) {
        *self = Track { begun: Some(Instant::now()), zoom, at: Some(at), speed: (0.0, 0.0), last: Some(when), score };
    }

    /// Followed now: read a moment ago, or only just found.
    fn going(&self) -> bool {
        [self.last, self.begun].into_iter().flatten().any(|t| t.elapsed() < LOST)
    }

    /// The next place, near where the last one and the speed say; None when nothing there is like the minimap.
    fn step(&mut self, look: &Look, world: &World, when: Instant) -> Option<P2> {
        let (at, last) = (self.at?, self.last?);
        let dt = when.saturating_duration_since(last).as_secs_f64();
        if dt < 0.004 {
            return None; // the same picture again
        }
        let expected = (at.0 + self.speed.0 * dt.min(0.4), at.1 + self.speed.1 * dt.min(0.4));
        // walking, riding and flying stay well under 250 map pixels a second
        // (from a search: as far as a rider gets meanwhile)
        let reach = (6.0 + 250.0 * dt).min(if dt > 0.5 { 110.0 } else { 60.0 }) as i32;
        let (found, score) = look.expected(&world.lines, expected, reach);
        self.score = score;
        if !place::followed(look, &world.art, found, score) {
            return None;
        }
        // the place is sure to a fraction of a pixel: mostly taken as it is; the speed is eased in, it carries the drawing
        let off = (found.0 - expected.0, found.1 - expected.1);
        // ...the clearer the lines, the more
        let trust = (score * 1.3).clamp(0.2, 0.75);
        let now = (expected.0 + trust * off.0, expected.1 + trust * off.1);
        let ease = (dt / 0.12 * trust / 0.75).min(1.0);
        for (v, (n, o)) in [(&mut self.speed.0, (now.0, at.0)), (&mut self.speed.1, (now.1, at.1))] {
            *v += ((n - o) / dt - *v) * ease;
        }
        (self.at, self.last) = (Some(now), Some(when));
        self.at
    }
}

/// The player looked for on a whole world's map, at each way its minimap is drawn: the better of them.
fn find(mm: &Mat, ui: f64, cone: Option<f64>, world: &World) -> Option<(Found, f64)> {
    let mut best: Option<(Found, f64)> = None;
    // both are always looked at: the right place at the wrong zoom scores well too, and lies a few metres off
    std::thread::scope(|s| {
        let all = world.region.zooms.map(|zoom| s.spawn(move || {
            below_normal();
            let look = Look::new(mm, ui, zoom, cone);
            if look.useful() { place::search(&look, &world.lines, &world.art, &world.small).map(|f| (f, zoom)) } else { None }
        }));
        for (f, zoom) in all.into_iter().filter_map(|t| t.join().ok().flatten()) {
            if best.is_none_or(|b| f.score > b.0.score) {
                best = Some((f, zoom));
            }
        }
    });
    // the rough look can miss it at its true zoom and find it at the other: both at the very spot
    if let Some((f, drawn)) = best {
        for zoom in world.region.zooms.into_iter().filter(|z| *z != drawn) {
            let (at, score, lines, colours) = place::again(&Look::new(mm, ui, zoom, cone), &world.lines, &world.art, f.at);
            if score > f.score {
                best = Some((Found { at, score, second: f.second, lines, colours }, zoom));
            }
        }
    }
    best
}

/// The place the game's own map said on this world's art; None when it is off it. Which of the two worlds on the one map
/// is the world looked at (`checked` tries both).
fn said_at(world: &World, (x, z): P2) -> Option<P2> {
    let said = if world.region.scene == 3003 { (x - SHARED.0, z - SHARED.1) } else { (x, z) };
    let at = world.region.to_art(said);
    (at.0 >= 0.0 && at.1 >= 0.0 && at.0 < world.art.w as f64 && at.1 < world.art.h as f64).then_some(at)
}

/// Breezy Plains and Whisperwake Isles are on one map in the game: the second one's places are written moved by this much
/// (scene_data wholemapOffset, MapHelper.GetSceneOffset).
const SHARED: P2 = (2048.0, -2048.0);

/// The place the game's own map said, checked against the minimap: a little around it, as the player may have moved.
fn checked(mm: &Mat, ui: f64, cone: Option<f64>, world: &World, (x, z): P2) -> Option<(P2, f64, f64)> {
    let mut best: Option<(P2, f64, f64)> = None;
    if let Some(near) = said_at(world, (x, z)) {
        for zoom in world.region.zooms {
            let look = Look::new(mm, ui, zoom, cone);
            if look.at_all() {
                let (at, score) = look.around(&world.lines, near, 40);
                if place::followed(&look, &world.art, at, score) && best.is_none_or(|b| score > b.1) {
                    best = Some((at, score, zoom));
                }
            }
        }
    }
    best
}

/// Which worlds to look for the player in: the one the log names, else (the shared world's spaces have no number) all
/// of them, the last one found first.
fn candidates(space: Option<&str>, instance: bool, found: Option<&'static Region>) -> Vec<&'static Region> {
    let scene = scene_of(space);
    if instance || space.is_none() {
        return vec![];
    }
    if let Some(s) = scene {
        return world::region(s).into_iter().collect();
    }
    let mut all: Vec<&'static Region> = world::REGIONS.iter().collect();
    // the shared rooms of Astra have kept ids that begin like this since October, other players' worlds others
    let astra = space.is_some_and(|s| s.starts_with("axp"));
    all.sort_by_key(|r| (if r.scene == 501 { !astra } else { astra }, found.is_none_or(|f| f.scene != r.scene)));
    all
}

pub fn run(sh: Arc<Shared>, data: PathBuf, assets: PathBuf) {
    let mut log = LogWatcher::new(player_log(), Box::new(SystemClock));
    let mut egg = alogs_sanctum::game_log::GameLog::new(Some(player_log()));
    let (mut log_at, mut log_pos, mut space) = (None::<Instant>, None, None::<String>);
    let mut game = GameWindow::default();
    let mut game_at = None::<Instant>;
    let mut map = Map::None;
    let mut found_in: Option<&'static Region> = None;
    let mut track = Track::default();
    let mut search: Option<(i64, Instant, JoinHandle<Option<(Found, f64)>>)> = None;
    // what the game's own map said last (mapcoord.rs), being read, and when it was last looked at
    let mut said: Option<(P2, Instant)> = None;
    let mut reading: Option<JoinHandle<Option<P2>>> = None;
    let mut read_at = Instant::now();
    let mut weak: Option<Instant> = None;
    let (mut next_search, mut misses) = (Instant::now(), 0u32);
    let mut facing = Facing::new(&assets);
    let mut pace = Pace::default();
    while !sh.quit.load(Ordering::Relaxed) {
        let t0 = Instant::now();
        if log_at.is_none_or(|t| t.elapsed() >= Duration::from_millis(500)) {
            log_at = Some(t0);
            log_pos = log.poll(log_pos);
            log.take_events();
            egg.poll();
            egg.changes.clear();
            egg.scene_bundles.clear();
            if log.current != space {
                space.clone_from(&log.current);
                // another space: looked for again at once
                (track, misses, next_search) = (Track::default(), 0, t0);
                clear(&sh);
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
        let wanted = candidates(space.as_deref(), instance, found_in);
        // not one of these worlds' map: the first that could be (one at a time; a map still loading is waited for)
        let fits = map.region().is_some_and(|m| wanted.iter().any(|r| r.scene == m.scene));
        if !fits && !map.busy() && search.is_none() && !(wanted.is_empty() && matches!(map, Map::None)) {
            track = Track::default();
            clear(&sh);
            map = wanted.first().map_or(Map::None, |r| start(&sh, &data, r));
        }
        map = match map {
            Map::Loading(r, h) if h.is_finished() => match h.join().unwrap_or_else(|_| Err("loading the map stopped".into())) {
                Ok(w) => {
                    note(&sh, |r| (r.loading, r.error) = (None, None));
                    next_search = Instant::now();
                    let w = Arc::new(w);
                    *sh.world.lock().unwrap() = Some(w.clone());
                    Map::Ready(w)
                }
                Err(why) => {
                    note(&sh, |r| (r.loading, r.error) = (None, Some(why)));
                    Map::Failed(r, Instant::now())
                }
            },
            Map::Failed(r, at) if at.elapsed() > Duration::from_secs(60) => start(&sh, &data, r),
            m => m,
        };
        let front = game.is_valid() && (game.is_foreground() || sh.behind.load(Ordering::Relaxed));
        note(&sh, |r| {
            (r.game, r.capture) = (game.is_valid(), shared_capture::app_present());
            r.region = if track.at.is_some() { map.region().map(|m| m.name) } else { None };
        });
        // a search can end while the game is behind: its answer is old then
        let (Map::Ready(world), true) = (&map, front) else {
            if search.as_ref().is_some_and(|s| s.2.is_finished()) {
                search = None;
            }
            hide(&sh);
            let state = match &map {
                _ if !game.is_valid() => "no_game",
                _ if !front => "behind",
                _ if instance => "instance",
                Map::None => "no_map",
                Map::Failed(..) => "failed",
                _ => "loading",
            };
            note(&sh, |r| r.state = state);
            wait(&sh, 150);
            continue;
        };
        let world = world.clone();
        let Some((mm, ui, at)) = minimap(&game) else {
            if track.last.is_none_or(|t| t.elapsed() > GONE) {
                hide(&sh);
                note(&sh, |r| r.state = "no_picture");
            }
            wait(&sh, 5);
            continue;
        };
        facing.read(&mm, ui);
        // the player's arrow is on the minimap and on no menu that covers it
        let arrow = facing.arrow();
        // the game's map open: its coordinates, about once a second, on a thread of their own
        if let Some(h) = reading.take_if(|h| h.is_finished())
            && let Ok(Some(at)) = h.join()
        {
            said = Some((at, Instant::now()));
            note(&sh, |r| r.said = Some(at));
        }
        if !arrow && reading.is_none() && read_at.elapsed() > Duration::from_millis(900) {
            read_at = Instant::now();
            let (_, _, w, h) = game.client;
            if let Some(words) = shared_capture::try_grab(game.handle, w, h, crate::mapcoord::part((w, h), ui), false, true) {
                reading = Some(std::thread::spawn(move || {
                    below_normal();
                    let ocr = alogs_sanctum::ocr::OcrService::new(Some("en-US"));
                    crate::mapcoord::read(&ocr, &words, ui)
                }));
            }
        }
        let t1 = Instant::now();
        let cone = vision::from_view_cone(&mm, ui);
        let cone = cone.0.filter(|_| cone.1 >= 0.2);
        if arrow && let Some((at_said, when)) = said {
            if when.elapsed() > Duration::from_secs(90) {
                said = None;
            } else if let Some((p, score, zoom)) = checked(&mm, ui, cone, &world, at_said) {
                // the map was right: from here on, whatever was followed before
                if track.at.is_none_or(|t| (t.0 - p.0).hypot(t.1 - p.1) > 20.0) || !track.going() {
                    track.set(p, at, score, zoom);
                    (misses, found_in, search) = (0, Some(world.region), None);
                }
                said = None;
            } else if let Some(p) = said_at(&world, at_said).filter(|_| !track.going()) {
                // the minimap can't say yes or no here (bare ground): the map is taken at its word, as the player asked
                // for it. Followed for sure somewhere else meanwhile, it was a spot selected on the map.
                track.set(p, at, 0.0, world.region.zooms[0]);
                (misses, found_in, search, said) = (0, Some(world.region), None, None);
            } else if when.elapsed() > Duration::from_secs(8) {
                said = None;
            }
        }
        let zoom = if track.zoom > 0.0 { track.zoom } else { world.region.zooms[0] };
        let look = Look::new(&mm, ui, zoom, cone);
        let mut place = None;
        if let Some((s, taken, h)) = search.take_if(|s| s.2.is_finished()) {
            match h.join().ok().flatten().filter(|f| f.0.sure()) {
                // a check on a place followed only weakly (below): right, and it goes on
                Some((f, _)) if s == world.region.scene && track.at.is_some_and(|t| (t.0 - f.at.0).hypot(t.1 - f.at.1) < 25.0)
                    && track.going() => {
                    weak = None;
                }
                Some((f, zoom)) if s == world.region.scene => {
                    weak = None;
                    track.set(f.at, taken, f.score, zoom);
                    (misses, found_in) = (0, Some(world.region));
                }
                _ if track.going() => {}      // a check that couldn't say
                _ => {
                    misses += 1;
                    // seldom after a while: the player is somewhere these maps don't show
                    next_search = Instant::now() + Duration::from_millis(match misses { 0..=6 => 400, 7..=12 => 1500, _ => 5000 });
                    // twice nothing here, and the log doesn't say which world: the next one
                    if wanted.len() > 1 && misses.is_multiple_of(2) {
                        let i = wanted.iter().position(|r| r.scene == world.region.scene).unwrap_or(0);
                        map = start(&sh, &data, wanted[(i + 1) % wanted.len()]);
                        track = Track::default();
                        continue;
                    }
                }
            }
        }
        if arrow && (look.useful() || track.zoom > 0.0) {
            if track.going() {
                place = track.step(&look, &world, at);
                // into or out of a close-up area: the other way it is drawn
                if place.is_none() && track.last.is_some_and(|t| at.saturating_duration_since(t) > Duration::from_millis(200)) {
                    for other in world.region.zooms.into_iter().filter(|z| *z != zoom) {
                        place = track.step(&Look::new(&mm, ui, other, cone), &world, at);
                        if place.is_some() {
                            track.zoom = other;
                        }
                    }
                }
                pace.place(t1.elapsed());
                // on bare ground it can drift off without a sign: after a second of weak looks the whole map is asked
                if place.is_some() && track.score >= WEAK {
                    weak = None;
                } else if weak.get_or_insert(Instant::now()).elapsed() > Duration::from_secs(1) && search.is_none() && Instant::now() >= next_search {
                    next_search = Instant::now() + Duration::from_secs(4);
                    let (w, mm) = (world.clone(), mm.clone());
                    search = Some((world.region.scene, at, std::thread::spawn(move || {
                        below_normal();
                        find(&mm, ui, cone, &w)
                    })));
                }
            } else if search.is_none() && Instant::now() >= next_search {
                let (w, mm) = (world.clone(), mm.clone());
                search = Some((world.region.scene, at, std::thread::spawn(move || {
                    below_normal();
                    find(&mm, ui, cone, &w)
                })));
            }
        }
        // the minimap is there and just can't be read for a moment: the map holds still where it was
        let shown = track.last.is_some_and(|t| t.elapsed() <= if arrow { HELD } else { GONE });
        note(&sh, |r| r.at = track.at.filter(|_| shown).map(|p| {
            let (x, z) = world.region.to_game(p);
            let (x, z) = if world.region.scene == 3003 { (x + SHARED.0, z + SHARED.1) } else { (x, z) };
            (x.round() as i32, z.round() as i32)
        }));
        {
            let mut s = sh.seen.lock().unwrap();
            (s.client, s.screen_copy) = (Some(game.client), shared_capture::screen_copy());
            s.heading = facing.heading.filter(|h| h.1.elapsed() < Duration::from_secs(3)).map(|h| h.0);
            s.camera = facing.camera.filter(|c| c.1.elapsed() < Duration::from_millis(1500)).map(|c| c.0);
            if place.is_some() {
                (s.world, s.place, s.speed, s.at) = (Some(world.clone()), place, track.speed, Some(at));
            } else if !shown {
                s.place = None;
            }
        }
        pace.look(t0.elapsed());
        if let Some((looks, places, look_ms, place_ms)) = pace.second() {
            note(&sh, |r| (r.looks, r.places, r.look_ms, r.place_ms) = (looks, places, look_ms, place_ms));
        }
        note(&sh, |r| (r.state, r.score) = (if shown { "following" } else if arrow { "searching" } else { "covered" }, track.score));
        std::thread::sleep(LOOK.saturating_sub(t0.elapsed()).max(Duration::from_millis(1)));
    }
}

fn start(sh: &Arc<Shared>, data: &Path, r: &'static Region) -> Map {
    let (sh, data) = (sh.clone(), data.to_path_buf());
    Map::Loading(r, std::thread::spawn(move || {
        below_normal();
        world::load(&data, r, &|said| note(&sh, |r| r.loading = Some(said.clone())))
    }))
}

/// The minimap as the game draws it now: the picture, the interface's scale, and when it was taken.
pub fn minimap(game: &GameWindow) -> Option<(Mat, f64, Instant)> {
    let (_, _, w, h) = game.client;
    let (cw, ch) = (usize::try_from(w).ok()?, usize::try_from(h).ok()?);
    let rc = detectors::to_client(MINIMAP, Anchor::TopLeft, cw, ch);
    if rc.2 < 40 || !shared_capture::app_present() {
        return None;
    }
    // the minimap alone: nothing else of the corner is needed here
    let corner = corner_rect(rc, cw, ch);
    let ic = in_corner(rc, corner);
    let sub = (corner.0 + ic.0 as i32, corner.1 + ic.1 as i32, ic.2 as i32, ic.3 as i32);
    shared_capture::keep_pace();
    let m = shared_capture::try_grab(game.handle, w, h, sub, false, false)?;
    let age = shared_capture::LAST_AGE_MS.with(std::cell::Cell::get).clamp(0, 500) as u64;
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

fn wait(sh: &Shared, ms: u64) {
    if !sh.quit.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_millis(ms));
    }
}

/// The long work (a whole-map search, unpacking a map) gives way to the game.
pub fn below_normal() {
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

#[cfg(test)]
mod tests {
    use super::*;

    /// By hand, on pictures of your own (the top of the game's picture at 1920 wide, as aLogs' bar_lost keeps them):
    /// `OW_DATA=<data folder> OW_PICTURES=<folder> OW_STEP=10 cargo test --release -- --ignored --nocapture saved_pictures`.
    #[test]
    #[ignore]
    fn saved_pictures_are_found_on_the_map() {
        let data = PathBuf::from(std::env::var("OW_DATA").unwrap());
        let step: usize = std::env::var("OW_STEP").ok().and_then(|s| s.parse().ok()).unwrap_or(10);
        let worlds: Vec<World> = world::REGIONS.iter().map(|r| world::load(&data, r, &|s| println!("{s}")).unwrap())
            .collect();
        let mut files: Vec<PathBuf> = std::fs::read_dir(std::env::var("OW_PICTURES").unwrap()).unwrap().flatten().map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == "jpg" || e == "png")).collect();
        files.sort();
        for f in files.iter().step_by(step) {
            let Ok(p) = image::open(f) else { continue };
            let p = p.to_rgb8();
            if p.width() != 1920 {
                continue;
            }
            let cut = image::imageops::crop_imm(&p, 75, 32, 210, 210).to_image();
            let mm = Mat { w: 210, h: 210, c: 3, data: cut.pixels().flat_map(|q| [q[2], q[1], q[0]]).collect() };
            let mut line = format!("{}", f.file_stem().unwrap().to_string_lossy());
            let mut facing = Facing::new(Path::new("assets"));
            let t2 = Instant::now();
            facing.read(&mm, 1.0);
            let (arrow, read) = (facing.arrow(), t2.elapsed().as_micros());
            line += &format!(" arrow {arrow} {read}us");
            let t2 = Instant::now();
            facing.read(&mm, 1.0);
            line += &format!(" then {}us", t2.elapsed().as_micros());
            for w in &worlds {
                let t0 = Instant::now();
                let Some((p, zoom)) = find(&mm, 1.0, vision::from_view_cone(&mm, 1.0).0, w) else { line += " | nothing"; continue };
                line += &format!(" | {} {} ({:.0},{:.0}) {:.2}/{:.2} lines {:.2} colours {:.2} x{zoom} {}ms", w.region.id.split('-').next().unwrap(), if arrow && p.sure() { "FOUND" } else { "-" }, p.at.0, p.at.1, p.score, p.second, p.lines, p.colours, t0.elapsed().as_millis());
            }
            println!("{line} lines {:.1}", Look::new(&mm, 1.0, 1.2, None).detail);
        }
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

    /// A minimap (4K) as the game draws it at a place: see-through, darker and bluer at night, faded at the rim, with the
    /// cone, the arrow, scenery behind it and the game's own icons (`filters`: 0 none, 1 all, 2 half of them).
    #[allow(clippy::too_many_arguments)]
    fn drawn(world: &World, at: P2, zoom: f64, (b, (bx, by)): (&Mat, (usize, usize)), night: f64, thick: f64, cone: f64, filters: usize) -> Mat {
        use alogs_sanctum::cv::{Interp, resize};
        // between the pixels too, as a moving player's map is
        let mut map = Mat::new(420, 420, 3);
        for i in 0..420 * 420 {
            let (x, y) = (at.0 + ((i % 420) as f64 + 0.5 - 210.0) / zoom / 2.0 - 0.5, at.1 + ((i / 420) as f64 + 0.5 - 210.0) / zoom / 2.0 - 0.5);
            let (x0, y0) = (x.floor().clamp(0.0, world.art.w as f64 - 2.0), y.floor().clamp(0.0, world.art.h as f64 - 2.0));
            let (fx, fy) = ((x - x0).clamp(0.0, 1.0), (y - y0).clamp(0.0, 1.0));
            let o = (y0 as usize * world.art.w + x0 as usize) * 3;
            for c in 0..3 {
                let p = |k: usize| f64::from(world.art.data[o + k + c]);
                let row = world.art.w * 3;
                map.data[i * 3 + c] = ((p(0) * (1.0 - fx) + p(3) * fx) * (1.0 - fy) + (p(row) * (1.0 - fx) + p(row + 3) * fx) * fy) as u8;
            }
        }
        let b = resize(&b.roi(bx, by, 210, 210), 420, 420, 0.0, 0.0, Interp::Linear);
        let mut mm = Mat::new(420, 420, 3);
        for i in 0..420 * 420 {
            let (dx, dy) = ((i % 420) as f64 + 0.5 - 210.0, (i / 420) as f64 + 0.5 - 210.0);
            let d = dx.hypot(dy) / 192.0;
            let a = if d > 1.0 { 0.0 } else { thick * ((1.0 - d) / 0.22).clamp(0.0, 1.0) };
            let turned = ((dx.atan2(-dy).to_degrees() - cone + 540.0).rem_euclid(360.0) - 180.0).abs();
            let white = if turned < 45.0 && d < 0.6 { 0.75 * (1.0 - d / 0.7) } else { 0.0 };
            for c in 0..3 {
                let dark = 1.0 - night * [0.35, 0.55, 0.65][c];
                let v = f64::from(map.data[i * 3 + c]) * a + f64::from(b.data[i * 3 + c]) * dark * (1.0 - a);
                let v = v * (1.0 - white) + 235.0 * white;
                mm.data[i * 3 + c] = if d < 0.11 { [60, 220, 250][c] } else { v as u8 };
            }
        }
        // the game's own icons: the map's filters all off, all on, or half of them there (a newer account)
        if filters > 0 {
            for p in &world.pins {
                if !matches!(p.layer.as_str(), "teleports" | "ambers" | "misc" | "eggs") && !p.kind_is_chest(&world) { continue; }
                let (px, py) = (210.0 + (f64::from(p.x) - at.0) * zoom * 2.0, 210.0 + (f64::from(p.y) - at.1) * zoom * 2.0);
                if (px - 210.0).hypot(py - 210.0) > 185.0 || (filters == 2 && p.key.len() % 2 == 0) { continue; }
                let Some(icon) = world.icons.get(p.icon).and_then(Option::as_ref) else { continue };
                let k = 46.0 / f64::from(icon.width().max(icon.height()));
                let got = (p.x as usize + p.y as usize) % 5 != 0;
                for y in -23i32..23 { for x in -23i32..23 {
                    let (ix, iy) = (((f64::from(x) + 23.0) / k) as u32, ((f64::from(y) + 23.0) / k) as u32);
                    let (tx, ty) = (px as i32 + x, py as i32 + y);
                    if ix >= icon.width() || iy >= icon.height() || !(0..420).contains(&tx) || !(0..420).contains(&ty) { continue; }
                    let i = (ty * 420 + tx) as usize * 3;
                    let q = icon.pixel(ix, iy).unwrap();
                    let a = f64::from(q.alpha()) / 255.0 * if got { 0.6 } else { 1.0 };
                    for (c, v) in [q.blue(), q.green(), q.red()].into_iter().enumerate() {
                        // what is collected is drawn pale
                        let v = if got { 225.0 } else { f64::from(v) / (f64::from(q.alpha()) / 255.0).max(0.01) };
                        mm.data[i + c] = (f64::from(mm.data[i + c]) * (1.0 - a) + v.min(255.0) * a) as u8;
                    }
                    // with a green tick at its corner
                    if got && (x - 12).pow(2) + (y - 12).pow(2) < 80 {
                        mm.data[i..i + 3].copy_from_slice(&[60, 220, 150]);
                    }
                } }
            }
        }
        mm
    }

    /// By hand: a ride across a world, 30 pictures a second: how far off the place is, how it shakes and whether it is lost.
    #[test]
    #[ignore]
    fn rides() {
        let var = |k: &str| std::env::var(k).unwrap();
        let world = world::load(Path::new(&var("OW_DATA")), &world::REGIONS[var("OW_WORLD").parse::<usize>().unwrap()], &|_| {}).unwrap();
        let behind: Vec<Mat> = std::fs::read_dir(var("OW_PICTURES")).unwrap().flatten().filter_map(|e| image::open(e.path()).ok()).map(|p| { let p = p.to_rgb8(); Mat { w: p.width() as usize, h: p.height() as usize, c: 3, data: p.pixels().flat_map(|q| [q[2], q[1], q[0]]).collect() } }).filter(|m| m.w > 400 && m.h > 400).collect();
        let count: usize = var("OW_COUNT").parse().unwrap();
        for n in 0..count {
            let mut seed = n as u64 * 0x9E37_79B9_7F4A_7C15 + 777;
            let mut rnd = || { seed ^= seed << 13; seed ^= seed >> 7; seed ^= seed << 17; (seed >> 11) as f64 / (1u64 << 53) as f64 };
            let pin = &world.pins[(rnd() * world.pins.len() as f64) as usize];
            let mut at = (f64::from(pin.x).clamp(200.0, world.art.w as f64 - 200.0), f64::from(pin.y).clamp(200.0, world.art.h as f64 - 200.0));
            let (night, thick, filters, mut way) = (rnd(), 0.70 + 0.2 * rnd(), n % 3, rnd() * 360.0);
            // standing, walking (5 m a second), riding (18)
            let speed = [0.0, 5.0, 18.0][n % 3] * world.region.metre;
            let zoom = world.region.zooms[0];
            let t0 = Instant::now();
            let mut track = Track::default();
            track.set(at, t0, 0.8, zoom);
            let (mut glide_errors, mut shakes, mut lost, mut last) = (vec![], vec![], 0, None::<(P2, P2)>);
            let b = &behind[n % behind.len()];
            let (fx, fy) = ((rnd() * (b.w - 320) as f64) as usize, (rnd() * (b.h - 320) as f64) as usize);
            for k in 1..=300usize {
                let when = t0 + Duration::from_millis(33 * k as u64);
                way += (rnd() - 0.5) * 8.0;
                let (s, c) = way.to_radians().sin_cos();
                at = ((at.0 + s * speed * 0.033).clamp(130.0, world.art.w as f64 - 130.0), (at.1 - c * speed * 0.033).clamp(130.0, world.art.h as f64 - 130.0));
                let mm = drawn(&world, at, zoom, (b, (fx + k % 60, fy + (k / 3) % 60)), night, thick, way.rem_euclid(360.0), filters);
                let look = Look::new(&mm, 2.0, zoom, Some(way.rem_euclid(360.0)));
                match track.step(&look, &world, when) {
                    Some(p) => {
                        let off = (p.0 - at.0, p.1 - at.1);
                        glide_errors.push(off.0.hypot(off.1) / world.region.metre);
                        if let Some((l, _)) = last { let l: P2 = l; shakes.push((off.0 - l.0).hypot(off.1 - l.1) / world.region.metre); }
                        last = Some((off, p));
                    }
                    None => lost += 1,
                }
            }
            glide_errors.sort_by(f64::total_cmp);
            shakes.sort_by(f64::total_cmp);
            let q = |v: &Vec<f64>, p: f64| if v.is_empty() { -1.0 } else { v[((v.len() - 1) as f64 * p) as usize] };
            println!("ride {n} {} filters {filters} night {night:.1}: off by {:.2} m usually, {:.2} m at worst; shakes {:.3} m usually, {:.2} m at worst; not read {lost} of 300", ["standing", "walking", "riding"][n % 3], q(&glide_errors, 0.5), q(&glide_errors, 1.0), q(&shakes, 0.5), q(&shakes, 0.99));
        }
    }

    /// By hand: places all over a world, each drawn as the game draws its minimap (see-through, darker and bluer at night,
    /// faded at the rim, with the cone, the arrow and scenery behind it from `OW_PICTURES`), then looked for. What matters is
    /// that none is found wrong. `OW_WORLD`, `OW_COUNT`.
    #[test]
    #[ignore]
    fn whole_world() {
        use alogs_sanctum::cv::{Interp, resize};
        let var = |k: &str| std::env::var(k).unwrap();
        let world = Arc::new(world::load(Path::new(&var("OW_DATA")), &world::REGIONS[var("OW_WORLD").parse::<usize>().unwrap()], &|_| {}).unwrap());
        let behind: Arc<Vec<Mat>> = Arc::new(std::fs::read_dir(var("OW_PICTURES")).unwrap().flatten().filter_map(|e| image::open(e.path()).ok()).map(|p| { let p = p.to_rgb8(); Mat { w: p.width() as usize, h: p.height() as usize, c: 3, data: p.pixels().flat_map(|q| [q[2], q[1], q[0]]).collect() } }).filter(|m| m.w > 400 && m.h > 400).collect());
        let count: usize = var("OW_COUNT").parse().unwrap();
        let next = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let all = Arc::new(Mutex::new(vec![]));
        let kinds = Arc::new(Mutex::new(vec![]));
        std::thread::scope(|sc| for _ in 0..6 {
            let (world, behind, next, all, kinds) = (world.clone(), behind.clone(), next.clone(), all.clone(), kinds.clone());
            sc.spawn(move || {
                below_normal();
                loop {
                    let n = next.fetch_add(1, Ordering::Relaxed);
                    if n >= count { break; }
                    let mut seed = n as u64 * 0x9E37_79B9_7F4A_7C15 + 12345;
                    let mut rnd = || { seed ^= seed << 13; seed ^= seed >> 7; seed ^= seed << 17; (seed >> 11) as f64 / (1u64 << 53) as f64 };
                    // on land or the shore: a pin near it
                    let pin = &world.pins[(rnd() * world.pins.len() as f64) as usize];
                    let at = (f64::from(pin.x) + rnd() * 120.0 - 60.0, f64::from(pin.y) + rnd() * 120.0 - 60.0);
                    let zoom = world.region.zooms[usize::from(rnd() < 0.15)];
                    let side = (210.0 / zoom).round() as usize;
                    let (x, y) = (at.0 - side as f64 / 2.0, at.1 - side as f64 / 2.0);
                    if x < 2.0 || y < 2.0 || x as usize + side + 2 > world.art.w || y as usize + side + 2 > world.art.h { continue; }
                    let at = (x.floor() + side as f64 / 2.0, y.floor() + side as f64 / 2.0);
                    let b = &behind[(rnd() * behind.len() as f64) as usize];
                    let from = ((rnd() * (b.w - 300) as f64) as usize, (rnd() * (b.h - 300) as f64) as usize);
                    let night = rnd();
                    let thick = 0.70 + 0.2 * rnd();
                    let cone = rnd() * 360.0;
                    let filters = n % 3;
                    let mm = drawn(&world, at, zoom, (b, from), night, thick, cone, filters);
                    let f = find(&mm, 2.0, Some(cone), &world);
                    let off = f.map_or(9999.0, |f| (f.0.at.0 - at.0).hypot(f.0.at.1 - at.1));
                    let mut all = all.lock().unwrap();
                    all.push((at, zoom, f, off));
                    kinds.lock().unwrap().push((filters, night > 0.5));
                }
            });
        });
        let all = all.lock().unwrap();
        let sure = |a: &(P2, f64, Option<(Found, f64)>, f64)| a.2.is_some_and(|f| f.0.sure());
        let right = all.iter().filter(|a| sure(a) && a.3 < 6.0).count();
        let mut wrong: Vec<_> = all.iter().filter(|a| sure(a) && a.3 >= 6.0).collect();
        wrong.sort_by(|a, b| b.2.unwrap().0.score.total_cmp(&a.2.unwrap().0.score));
        let best = all.iter().filter(|a| !sure(a) && a.3 < 6.0).count();
        println!("{}: {} places, {right} right, {} WRONG, {} not sure ({best} of them the right place)", world.region.name, all.len(), wrong.len(), all.len() - right - wrong.len());
        let kinds = kinds.lock().unwrap();
        for (name, of) in [("filters off", 0usize), ("filters on", 1), ("half on", 2), ("day", 3), ("night", 4), ("usual zoom", 5), ("close-up", 6)] {
            let mine: Vec<_> = all.iter().zip(kinds.iter()).filter(|(a, k)| match of { 0..=2 => k.0 == of, 3 => !k.1, 4 => k.1, 5 => a.1 == world.region.zooms[0], _ => a.1 != world.region.zooms[0] }).map(|(a, _)| a).collect();
            println!("  {name}: {} places, {} right, {} WRONG, best is right {}", mine.len(), mine.iter().filter(|a| sure(a) && a.3 < 6.0).count(), mine.iter().filter(|a| sure(a) && a.3 >= 6.0).count(), mine.iter().filter(|a| a.3 < 6.0).count());
        }
        for w in wrong.iter().take(12) { let f = w.2.unwrap().0; println!("  wrong at ({:.0},{:.0}) x{} said ({:.0},{:.0}) x{} score {:.2}/{:.2} lines {:.2} colours {:.2}", w.0.0, w.0.1, w.1, f.at.0, f.at.1, w.2.unwrap().1, f.score, f.second, f.lines, f.colours); }
        if let Ok(to) = std::env::var("OW_CSV") {
            let rows: String = all.iter().filter_map(|a| a.2.map(|f| format!("{:.3},{:.3},{:.3},{:.3},{:.1}\n", f.0.score, f.0.second, f.0.lines, f.0.colours, a.3))).collect();
            std::fs::write(to, rows).unwrap();
        }
    }

    /// By hand: kept minimap pictures (`OW_MM`, split by ;) looked for on `OW_WORLD`.
    #[test]
    #[ignore]
    fn kept() {
        let var = |k: &str| std::env::var(k).unwrap();
        let world = world::load(Path::new(&var("OW_DATA")), &world::REGIONS[var("OW_WORLD").parse::<usize>().unwrap()], &|_| {}).unwrap();
        for file in var("OW_MM").split(';') {
            let mm = vision::imread(Path::new(file)).unwrap();
            let t = Instant::now();
            let f = find(&mm, 2.0, vision::from_view_cone(&mm, 2.0).0, &world);
            println!("{} {:?} {} ms, in the game {:?}", file.rsplit('/').next().unwrap(), f.map(|f| (f.0.at, f.0.score, f.0.second, f.0.lines, f.0.colours, f.1, f.0.sure())), t.elapsed().as_millis(), f.map(|f| world.region.to_game(f.0.at)));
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
        let found = find(&mm, ui, vision::from_view_cone(&mm, ui).0, &world);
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
}
