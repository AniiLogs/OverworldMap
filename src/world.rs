//! The open world's maps: the art and pins of the AniiLogs website's interactive map, fetched once and kept in the
//! plug-in's data folder (a newer map on the site is fetched at the next start). Nothing about the player is sent.

use alogs_sanctum::layout_db::{Layout, LayoutDb};
use alogs_sanctum::cv::Mat;
use alogs_sanctum::vision::MapArtCache;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

const SITE: &str = "https://aniilogs-api.pages.dev/api/content/releases/3535596/";
/// The game's minimap draws a world map at scene_data's miniMapImageScale x 0.4 screen pixels (1080p) a map pixel: 3 in
/// both parts of Idyll; in Astra the second one, 2, as its close-up area (map_custom_area_config_data) is all of it, and
/// in some of its spots the first one, 0.8 (seen 22 Dec 2026 around -96, 257: it glides from one to the other).
/// `art`: the size a world's art is kept at, so that every minimap draws a pixel of it at place.rs DRAWN (1.2).
pub struct Region {
    pub scene: i64,
    pub id: &'static str,
    pub name: &'static str,
    pub art: f64,
    /// Pixels of that art a metre.
    pub metre: f64,
    /// The game's folder of this world's ground, and where the game's x and z are on the art: (x of 0, pixels a metre,
    /// y of 0, pixels a metre), from its scene_data.
    pub ground: &'static str,
    pub lies: (f64, f64, f64, f64),
    /// The one close-up area: how the minimap draws the art in it (place.rs DRAWN elsewhere) and where it is, left, top,
    /// right and bottom on the art. The game changes over there within 0.3 s.
    pub close: Option<(f64, [f64; 4])>,
    /// How else the minimap may draw the art anywhere: much smaller, more of the world at once.
    pub far: Option<f64>,
}

/// Breezy Plains and Whisperwake Isles are on one map in the game: the second one's places are written moved by this much
/// (scene_data wholemapOffset, MapHelper.GetSceneOffset).
pub const SHARED: (f64, f64) = (2048.0, -2048.0);

impl Region {
    /// How far this world's places are moved on the map the game shows it on with another; None for a world with a
    /// map of its own (Astra, a cave, a floor).
    pub fn shared(&self) -> Option<(f64, f64)> {
        match (self.scene, self.id) {
            (3000, "country-of-time") => Some((0.0, 0.0)),
            (3003, "whisperwake-isles") => Some(SHARED),
            _ => None,
        }
    }

    /// Where `other`'s art lies on this one's, for two worlds the game shows on one map: a pixel of the other's art is
    /// this much from the pixel of this one's that is the same place (Whisperwake Isles' art begins 3488 px right of
    /// and 3584 px below Breezy Plains' own corner).
    pub fn beside(&self, other: &Region) -> Option<(f64, f64)> {
        let (a, b) = (self.shared()?, other.shared()?);
        if self.id == other.id || (self.lies.1 - other.lies.1).abs() > 1e-9 || (self.lies.3 - other.lies.3).abs() > 1e-9 {
            return None;
        }
        Some((other.lies.0 - self.lies.0 + (a.0 - b.0) * self.lies.1, other.lies.2 - self.lies.2 - (a.1 - b.1) * self.lies.3))
    }

    /// Where the map the game shows this world on with another ends, on this world's art (left, top, right, bottom):
    /// a square 6144 m a side from 2048 m west and north of Breezy Plains' own (0, 0). The game does not let its
    /// picture of the map reach past it: dragged further, the map stands. (A recording of the owner's map, 22 Dec
    /// 2026: at the farthest zoom the picture's edge came to lie at -3584 or 5632 of Whisperwake Isles' art on each
    /// of the four sides, within a pixel, in the eight strokes where the mouse went on and the map did not.) None for
    /// a world with a map of its own.
    pub fn map_ends(&self) -> Option<(f64, f64, f64, f64)> {
        let breezy = &REGIONS[0];
        // (Breezy Plains' art px = this world's + lies)
        let lies = if self.id == breezy.id { (0.0, 0.0) } else { self.beside(breezy)? };
        self.shared()?;
        let (left, top, side) = (breezy.lies.0 - 2048.0 * breezy.lies.1, breezy.lies.2 - 2048.0 * breezy.lies.3, 6144.0 * breezy.lies.1);
        Some((left - lies.0, top - lies.1, left + side - lies.0, top + side - lies.1))
    }

    /// How the wheel zooms the game's map of this world: how many times as large a notch makes it, and how many picture
    /// pixels an art pixel is at its smallest and its largest (at 1080p). Fifteen notches from the one to the other on
    /// both of the game's maps, but not the same ones: Idyll's as tracker.rs has it; Astra's 1.1187 to 1.1192 in seven
    /// turns of one to six notches, 1.2811 and 0.2382 art px a pixel of a 4K picture at its ends (23 Dec 2026).
    pub fn wheel_zooms(&self) -> crate::tracker::Zooms {
        if self.shared().is_some() { crate::tracker::IDYLL } else { crate::tracker::Zooms { notch: 1.1189, least: 0.3903, most: 2.099 } }
    }

    /// Which of its steps the game's map is at, 1 the closest, shown `zoom` pixels an art pixel (at 1080p): which marks it has
    /// goes by that (`Pin::shown_at`). The nearest of its zooms counts, by how many times it is as large, and the furthest only
    /// all the way out; about halfway between two it stays with the one it `came` from (its `mapImageScale` and
    /// `mapLevelBreakdown` in scene_data, `getStage` and ZOOM_STAGE_HYSTERESIS in MapZoomHelper.lua, build 4238634). Where that
    /// is not known it is taken for the closer one, which has all the marks of the other and more.
    ///
    /// The wheel stops at those zooms alone, the controller's stick at any between them. (Not told a hundredth to either side of
    /// halfway, nor of all the way out: two of the three zooms the owner stopped at in a minute fell there, 28 Dec 2026, and the pins
    /// waited at up to 336 places for a stop when the game had 193 marks at the one and 78 at the other.)
    pub fn step(&self, zoom: f64, came: Option<u8>) -> u8 {
        const IDYLL: [(f64, u8); 7] = [(4.0, 1), (3.51, 1), (3.03, 2), (2.55, 2), (2.07, 3), (1.59, 3), (1.11, 4)];
        const ASTRA: [(f64, u8); 6] = [(3.5, 1), (2.6, 1), (1.9, 1), (1.4, 1), (1.0, 2), (0.65, 2)];
        let (steps, out): (&[(f64, u8)], _) = if self.shared().is_some() { (&IDYLL[..6], Some(IDYLL[6])) } else { (&ASTRA, None) };
        let zoom = zoom * steps[0].0 / self.wheel_zooms().most;
        // (a zoom read off a picture is right to a few parts in ten thousand)
        if let Some((all, step)) = out && zoom < all * 1.004 {
            return step;
        }
        let Some(i) = steps.iter().position(|s| s.0 <= zoom) else { return steps[steps.len() - 1].1 };
        let ((near, closer), (far, further)) = (steps[i.saturating_sub(1)], steps[i]);
        // (how much of the way from the closer one to the further it is, and how far either side of the middle it stays)
        let whole = (near / far).ln().max(1e-9);
        let (on, stays) = ((near / zoom).ln() / whole, 0.05 + 0.001 / whole);
        if i == 0 || on < 0.5 - stays {
            closer
        } else if on > 0.5 + stays {
            further
        } else {
            came.map_or(closer, |c| c.clamp(closer, further))
        }
    }

    pub fn to_game(&self, p: (f64, f64)) -> (f64, f64) {
        ((p.0 - self.lies.0) / self.lies.1, (self.lies.2 - p.1) / self.lies.3)
    }

    pub fn to_art(&self, (x, z): (f64, f64)) -> (f64, f64) {
        (self.lies.0 + x * self.lies.1, self.lies.2 - z * self.lies.3)
    }
}

pub const REGIONS: [Region; 3] = [
    Region { scene: 3000, id: "country-of-time", name: "Breezy Plains", art: 1.0, metre: 1.5, ground: "Level_BW_CountryOfTime", lies: (2976.0, 1.5, 3072.0, 1.5),
        close: Some((1.6, [549.0, 1962.0, 604.0, 2022.0])), far: None },
    Region { scene: 3003, id: "whisperwake-isles", name: "Whisperwake Isles", art: 1.0, metre: 1.5, ground: "Level_BW_CountryOfTime_Water", lies: (2560.0, 1.5, 2560.0, 1.5), close: None, far: None },
    Region { scene: 501, id: "astra", name: "Astra", art: 2.0 / 3.0, metre: 4.985 * 2.0 / 3.0, ground: "Level_BW_Ark",
        lies: ((3840.0 - 49.349 * 4.98514) * 2.0 / 3.0, 4.98514 * 2.0 / 3.0, (665.0 + 1075.455 * 4.89812) * 2.0 / 3.0, 4.89812 * 2.0 / 3.0), close: None, far: Some(0.48) },
];

impl Region {
    /// The ways the minimap may be drawn for a player at `at`: the usual one, the one from further away where
    /// the world has it, and the close-up one in its area and a little around it.
    pub fn zooms(&self, at: (f64, f64)) -> impl Iterator<Item = f64> + use<> {
        let close = self.close.filter(|(_, [x0, y0, x1, y1])| (x0 - 30.0..x1 + 30.0).contains(&at.0) && (y0 - 30.0..y1 + 30.0).contains(&at.1));
        [Some(crate::place::DRAWN), close.map(|c| c.0), self.far].into_iter().flatten()
    }
}

pub fn region(scene: i64) -> Option<&'static Region> {
    REGIONS.iter().find(|r| r.scene == scene)
}

/// The world a space of this number is on: itself, or a copy of a part of it, whose number of seven digits begins with
/// the world's (5010007, where "Guess That Aniimo" is played in Astra since 24 Dec 2026; 5010001, the Principal's office;
/// 3000001 and 3003001, camps). Those are on the world's own ground, at the same places (the game's scene_data).
pub fn region_of_space(scene: i64) -> Option<&'static Region> {
    let part = || (1_000_000..10_000_000).contains(&scene).then(|| region(scene / 1000).or_else(|| region(scene / 10_000))).flatten();
    region(scene).or_else(part)
}

#[derive(Clone, Debug)]
pub struct Pin {
    /// On the prepared art.
    pub x: f32,
    pub y: f32,
    pub layer: String,
    pub icon: usize,
    /// What it is (World::kinds), and which one of them, the same at every start.
    pub kind: usize,
    pub key: String,
    /// Seconds until it is there again after it was collected, where the game's files say.
    pub respawn: Option<u32>,
    /// Its id on the player's checklist on the site; none for what comes back or is an Aniimo.
    pub check: Option<String>,
    /// How high it lies in the game, in metres, where the site knows.
    pub height: Option<f32>,
    /// A small badge drawn on its icon (World::icons): an Alpha's or an Omega's, as on the game's map.
    pub badge: Option<usize>,
    /// A Pathfinder who can be fought again once beaten: 1 once more (a harder fight, won once), 2 as often as the
    /// player likes; 0 for everything else (`rematch`).
    pub rematch: u8,
    /// An event's: when it is there (UTC seconds, from and until); empty for what always is.
    pub when: Vec<(i64, i64)>,
}

impl Pin {
    /// Whether it is there again some time after it was picked up.
    pub fn respawns(&self) -> bool {
        self.respawn.is_some_and(|s| s < NEVER)
    }

    /// The same, where the game's files say after how many seconds.
    pub fn seconds(&self) -> Option<u32> {
        self.respawn.filter(|s| *s < UNSURE)
    }

    /// It comes back, and nobody knows when.
    pub fn unsure(&self) -> bool {
        matches!(self.respawn, Some(UNSURE | PLAIN))
    }

    /// When it is there again, for the log.
    pub fn back(&self) -> String {
        match self.respawn {
            Some(UNSURE | PLAIN) => "back some time".into(),
            Some(DAILY) => "back at the server's next day".into(),
            Some(WEEKLY) => "back at the server's next week".into(),
            Some(s) if s < NEVER => format!("back in {} min", s / 60),
            _ => "found once".into(),
        }
    }

    /// How it is said to be done: a Sanctum (the game's own dungeons) or an event is completed, the rest collected.
    pub fn done_word(&self) -> &'static str {
        if self.layer == "teleports" || self.layer == "misc" { "completed" } else { "collected" }
    }

    /// A shop or another service, or a Bloom: always there, so never done. And a thing of which nobody knows whether it
    /// comes back (`repeats`), until its map is ready: from then on it is one that comes back (`UNSURE`).
    pub fn stays(&self) -> bool {
        ["misc", "teleports", "items"].contains(&self.layer.as_str()) && self.check.is_none() && self.respawn.is_none()
    }

    /// One of those things: nobody knows whether it is still there, but the player may well be at it.
    pub fn loose(&self) -> bool {
        self.layer == "items" && self.stays()
    }

    /// What the game's own map has a mark for: its map marks ("current-poi-<mark kind>"), its chests and its field
    /// bosses, by the site's ids for them. It may show its own icon there (fullmap.rs `shown_by_game`).
    pub fn marked(&self) -> bool {
        ["current-poi-", "chest:", "current-field-boss-"].iter().any(|p| self.key.starts_with(p))
    }

    /// Whether the game's map shows its mark for this pin at this step of its zoom (`Region::step`), if there is one to show (an
    /// opened chest has none). None: not known. Its files say it of each mark (`scale1` to `scale4` of
    /// scene_mark_point_data, build 4238634), of all of a sort alike but for Alphas and Omegas, and villages.
    pub fn shown_at(&self, step: u8) -> Option<bool> {
        let sort: u32 = match self.key.strip_prefix("current-poi-") {
            Some(rest) => rest.split('@').next()?.parse().ok()?,
            None if self.key.starts_with("chest:") => 10506,
            None if self.field_boss() || self.boss() => 10404,
            None => return None,
        };
        // (up to which step for sure, and at most)
        let (sure, most) = match sort {
            10400 => (0, 0),
            16 | 10401..=10403 | 10412..=10414 | 10505 | 10506 | 10510..=10512 => (1, 1),
            20 | 1028 | 10202..=10204 | 10410 | 10600 => (2, 2),
            10304 | 10404 => (2, 3),
            30 | 32 | 35 | 1027 | 2000 | 10305 => (3, 3),
            33 => (0, 3),
            29 | 31 | 121 | 10301 | 10406 | 10407 | 10520 => (4, 4),
            _ => return None,
        };
        if step <= sure { Some(true) } else if step > most { Some(false) } else { None }
    }

    /// The game's map has its mark for this pin at every zoom, whatever the player has done: a teleport, a camp, a Leyline Tree.
    pub fn always_shown(&self) -> bool {
        self.key.strip_prefix("current-poi-").and_then(|k| k.split('@').next()).is_some_and(|sort| ["10301", "10406", "10407", "10520"].contains(&sort))
    }

    /// A page of the Journey Journal (journal_pins): pinned by this plug-in, not on the game's own map.
    pub fn page(&self) -> bool {
        self.key.starts_with("journal@")
    }

    /// An Alpha's or an Omega's reward (the site's "current-field-boss-lumin-rewards"): done once it is beaten.
    pub fn field_boss(&self) -> bool {
        self.key.starts_with("current-field-boss-")
    }

    /// An Alpha or an Omega where it roams: an Aniimo's pin with that badge.
    pub fn boss(&self) -> bool {
        self.badge.is_some() && self.layer == "aniimo"
    }
}

#[cfg(test)]
impl Pin {
    pub fn kind_is_chest(&self, world: &World) -> bool {
        world.kinds[self.kind].name.contains("Chest")
    }
}

/// A kind of thing with pins: what a player can choose to collect.
#[derive(Clone, Debug, PartialEq)]
pub struct Kind {
    /// The layer and the name: the same in every world.
    pub id: String,
    pub name: String,
    pub layer: String,
}

/// A number no world had before.
pub fn numbered() -> u64 {
    static LAST: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    LAST.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1
}

/// One region, ready to follow and draw.
pub struct World {
    pub region: &'static Region,
    /// Another one for each world read (`numbered`): what is kept of a world is told by it, not by where in memory it lies, where
    /// the next one may come to lie once it is let go.
    pub number: u64,
    /// The art in colour, shared by the follower and the drawing: the one copy in memory.
    pub art: Arc<Mat>,
    pub small: crate::place::Small,
    /// Where the minimap also shows it from further away (Region::far): the art at half its size, as the game shrinks it
    /// there, and its small copy.
    pub half: Option<(Mat, crate::place::Small)>,
    pub pins: Vec<Pin>,
    pub icons: Vec<Option<tiny_skia::Pixmap>>,
    pub kinds: Vec<Kind>,
    /// Checklist ids that are one find (a Lumin puzzle and its Amber): marking one marks the others.
    pub links: HashMap<String, Vec<String>>,
    /// Its caves, interiors and upper floors: the minimap shows their own map there.
    pub floors: Vec<Arc<World>>,
    /// A floor's: where it lies on its world's art (the game's area for it), corner by corner.
    pub outline: Vec<(f64, f64)>,
    /// A floor's: the heights of the game's area for it (metres, lowest and highest).
    pub within: Option<(f32, f32)>,
    /// The Journey Journal's pages given at another pin's very place (an Alpha's quest gives one where the Alpha is):
    /// the page, and the pins there. Such a page is a small mark on the first of them that shows, not a pin over it
    /// (draw.rs).
    pub beside: Vec<(usize, Vec<usize>)>,
    /// The game's own name of what lies at a pin, where it is another than the pin's kind (`name_things`): what its
    /// prompt says there (prompt.rs).
    pub said: HashMap<usize, String>,
    /// Pins that are one find, each the other's (`pair_digs`): one done, the other is.
    pub twins: HashMap<usize, usize>,
    /// When the next event's pins come or go (UTC seconds): what is kept is read anew then (follow.rs).
    pub turns: Option<i64>,
    /// What gives loot here, and which pins stand for it (gives.rs).
    pub things: crate::gives::Things,
    /// Its pins as the full map's looks ask of them (`sorts`).
    pub sorted: std::sync::OnceLock<Vec<Sort>>,
}

/// What a look at the full map asks of each pin, read off its key once: Breezy Plains has 11,000, their keys lie all over the memory,
/// and each look read them all several times over, 3 ms of work.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sort {
    pub x: f32,
    pub y: f32,
    pub kind: usize,
    /// `Pin::marked`, or that or one of its bosses (`mark`); `Pin::always_shown`.
    pub marked: bool,
    pub mark: bool,
    pub always: bool,
    /// From this step of its zoom on the game has no mark for it, by its files (`Pin::shown_at`).
    pub gone: u8,
}

impl Sort {
    fn of(p: &Pin) -> Sort {
        let gone = (1..=4).find(|s| p.shown_at(*s) == Some(false)).unwrap_or(u8::MAX);
        Sort { x: p.x, y: p.y, kind: p.kind, marked: p.marked(), mark: p.marked() || p.boss(), always: p.always_shown(), gone }
    }
}

impl World {
    /// Its pins, one after the other as in `pins`, by what a look asks of them.
    pub fn sorts(&self) -> &[Sort] {
        self.sorted.get_or_init(|| self.pins.iter().map(Sort::of).collect())
    }

    /// A place on this world's art lies within `margin` pixels of the floor's outline.
    pub fn near_outline(&self, p: (f64, f64), margin: f64) -> bool {
        let o = &self.outline;
        if o.len() < 3 {
            return false;
        }
        let (mut inside, mut nearest) = (false, f64::MAX);
        for i in 0..o.len() {
            let (a, b) = (o[i], o[(i + 1) % o.len()]);
            if (a.1 > p.1) != (b.1 > p.1) && p.0 < a.0 + (p.1 - a.1) * (b.0 - a.0) / (b.1 - a.1) {
                inside = !inside;
            }
            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
            let t = (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / (dx * dx + dy * dy).max(1e-9)).clamp(0.0, 1.0);
            nearest = nearest.min((a.0 + t * dx - p.0).hypot(a.1 + t * dy - p.1));
        }
        inside || nearest <= margin
    }
}

/// World::half, for a world that needs it.
#[cfg(test)]
pub fn half(region: &Region, art: &Mat) -> Option<(Mat, crate::place::Small)> {
    region.far?;
    let half = halved(art);
    let small = crate::place::Small::new(&half);
    Some((half, small))
}

/// A picture at half its size, each pixel the mean of four.
fn halved(a: &Mat) -> Mat {
    let (w, h) = (a.w / 2, a.h / 2);
    let mut out = Mat::new(w, h, 3);
    let band = h.div_ceil(4).max(1);
    std::thread::scope(|s| {
        for (n, part) in out.data.chunks_mut((band * w * 3).max(1)).enumerate() {
            s.spawn(move || for (y, line) in part.chunks_exact_mut(w * 3).enumerate() {
                let y = n * band + y;
                let (above, below) = (&a.data[y * 2 * a.w * 3..][..w * 6], &a.data[(y * 2 + 1) * a.w * 3..][..w * 6]);
                for ((v, above), below) in line.chunks_exact_mut(3).zip(above.chunks_exact(6)).zip(below.chunks_exact(6)) {
                    for i in 0..3 {
                        v[i] = ((u16::from(above[i]) + u16::from(above[i + 3]) + u16::from(below[i]) + u16::from(below[i + 3]) + 2) / 4) as u8;
                    }
                }
            });
        }
    });
    out
}

#[cfg(test)]
impl World {
    pub fn of(region: &'static Region, pins: Vec<Pin>, kinds: Vec<Kind>) -> World {
        let art = Arc::new(Mat::filled(64, 64, 3, 90));
        let mut world = World { region, number: numbered(), sorted: Default::default(), small: crate::place::Small::new(&art), half: half(region, &art), art, pins, icons: vec![], kinds, links: HashMap::new(), floors: vec![], outline: vec![], within: None, beside: vec![], said: HashMap::new(), twins: HashMap::new(), turns: None, things: Default::default() };
        pair_pages(&mut world);
        world
    }
}

/// The connections to the site, kept open from one file to the next: a new one for each took longer than the file.
static SITE_LINE: std::sync::OnceLock<ureq::Agent> = std::sync::OnceLock::new();
/// Files asked of the site at once.
const AT_ONCE: usize = 16;

/// `f` of each of these, `most` at a time, in their order; `done` is told, on this thread, how many are.
pub fn at_once<T: Sync, R: Send>(things: &[T], most: usize, f: impl Fn(&T) -> R + Sync, mut done: impl FnMut(usize)) -> Vec<R> {
    let next = std::sync::atomic::AtomicUsize::new(0);
    let (tell, told) = std::sync::mpsc::channel();
    let mut got: Vec<(usize, R)> = std::thread::scope(|s| {
        for _ in 0..most.min(things.len()) {
            let (tell, next, f) = (tell.clone(), &next, &f);
            s.spawn(move || {
                crate::build::pace();
                while let Some((i, t)) = { let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed); things.get(i).map(|t| (i, t)) } {
                    let _ = tell.send((i, f(t)));
                }
            });
        }
        drop(tell);
        let mut got = vec![];
        for g in &told {
            got.push(g);
            done(got.len());
        }
        got
    });
    got.sort_by_key(|g| g.0);
    got.into_iter().map(|g| g.1).collect()
}

fn get(path: &str, most: u64) -> Result<Vec<u8>, String> {
    let url = if path.starts_with("https://aniilogs.app/") { path.to_string() } else { format!("{SITE}{}", path.trim_start_matches("./")) };
    let mut last = String::new();
    for wait in [0, 2, 6] {
        std::thread::sleep(Duration::from_secs(wait));
        match SITE_LINE.get_or_init(|| ureq::AgentBuilder::new().max_idle_connections_per_host(AT_ONCE).build()).get(&url).timeout(Duration::from_secs(40)).set("User-Agent", "aLogs-overworld-map").call() {
            Ok(r) => {
                let mut out = Vec::new();
                match r.into_reader().take(most + 1).read_to_end(&mut out) {
                    Ok(_) if out.len() as u64 <= most => return Ok(out),
                    Ok(_) => return Err(format!("{path}: larger than expected")),
                    Err(e) => last = e.to_string(),
                }
            }
            Err(ureq::Error::Status(code, _)) if code < 500 && code != 429 => return Err(format!("{path}: the site answered {code}")),
            Err(e) => last = e.to_string(),
        }
    }
    Err(format!("{path}: {last}"))
}

pub(crate) fn whole(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes).and_then(|()| std::fs::rename(&tmp, path)).map_err(|e| format!("{}: {e}", path.display()))
}

/// A stable name for a path on the site (FNV-1a).
fn key(text: &str) -> String {
    format!("{:016x}", text.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3)))
}

fn picture(bytes: &[u8]) -> Result<image::RgbaImage, String> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().map_err(|e| e.to_string())?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(12_000);
    limits.max_image_height = Some(12_000);
    reader.limits(limits);
    Ok(reader.decode().map_err(|e| e.to_string())?.to_rgba8())
}

/// Notes the game's own name of the chest or plant at each pin where the pin's kind is called otherwise (World::said):
/// the nearest within 1.2 m that has a name, and lies as high (the same place on two floors). A Journal's page has the
/// name of the very chest that gives it, and none where a quest does. An activity's pin (a boss's reward, a puzzle) has
/// none either: what grows beside it is not it. Its Amber is, and the abnormal plant an activity is about.
fn name_things(world: &mut World, game: &Value, scene: i64) {
    let cell = |x: f64, z: f64| ((x / 2.0).floor() as i64, (z / 2.0).floor() as i64);
    let mut things: HashMap<(i64, i64), Vec<(f64, f64, f64, &str)>> = HashMap::new();
    for t in game["scenes"][scene.to_string()]["things"].as_array().into_iter().flatten().filter(|t| t[0] == "Chest" || t[0] == "CollectItem") {
        if let (Some(x), Some(z), Some(h), Some(name)) = (t[3].as_f64(), t[4].as_f64(), t[5].as_f64(), t[6].as_str().filter(|n| !n.is_empty())) {
            things.entry(cell(x, z)).or_default().push((x, z, h, name));
        }
    }
    let id_of = |key: &str| key.rsplit_once('_').and_then(|(_, id)| id.parse::<i64>().ok());
    let pages: HashMap<i64, &str> = {
        let given: HashSet<i64> = game["journal"].as_array().into_iter().flatten().filter(|r| r[1] == "chest" && r[2].as_i64() == Some(scene)).filter_map(|r| r[3].as_i64()).collect();
        game["scenes"][scene.to_string()]["things"].as_array().into_iter().flatten().filter(|t| t[0] == "Chest")
            .filter_map(|t| Some((t[1].as_i64().filter(|id| given.contains(id))?, t[6].as_str().filter(|n| !n.is_empty())?))).collect()
    };
    let said = world.pins.iter().enumerate().filter(|(_, p)| p.layer != "aniimo" && p.layer != "teleports").filter_map(|(i, p)| {
        if p.page() {
            return Some((i, pages.get(&id_of(&p.key)?)?.to_string()));
        }
        let (x, z) = world.region.to_game((f64::from(p.x), f64::from(p.y)));
        let (cx, cz) = cell(x, z);
        let (_, name) = (-1..=1).flat_map(|a| (-1..=1).map(move |b| (cx + a, cz + b))).filter_map(|c| things.get(&c)).flatten()
            .filter(|t| p.height.is_none_or(|h| (f64::from(h) - t.2).abs() <= 3.0))
            .map(|t| ((t.0 - x).hypot(t.1 - z), t.3)).filter(|t| t.0 <= 1.2).min_by(|a, b| a.0.total_cmp(&b.0))?;
        let its = match p.layer.as_str() {
            "items" | "eggs" => true,
            "ambers" => name == "Lumin Amber",
            _ => name.starts_with("Abnormal "),
        };
        (its && name != world.kinds[p.kind].name).then(|| (i, name.to_string()))
    }).collect();
    world.said = said;
}

/// The region's map as the site and the installed game have it now, or the copy kept when the site can't be reached.
/// `said` tells the page what goes on. This asks the site, and reads the game's data anew after an update: a tenth of a
/// second to many. What is kept already is had by `kept`, at once.
#[cfg(test)]
pub fn load(data: &Path, region: &'static Region, said: &dyn Fn(String)) -> Result<World, String> {
    let (game, list, _) = renew(data, region, true, false, said)?;
    let world = assemble(data, region, || game, &list, true)?;
    tell(data, &world);
    Ok(world)
}

/// The same for a world the player has not been to: without the caves, interiors and floors not kept yet, which are had
/// by `renewed` after (they were two thirds of the wait).
pub fn load_first(data: &Path, region: &'static Region, said: &dyn Fn(String)) -> Result<World, String> {
    let (game, list, _) = renew(data, region, false, false, said)?;
    let world = assemble(data, region, || game, &list, true)?;
    tell(data, &world);
    Ok(world)
}

/// The region's map as it was kept on this PC, asking nobody: None when there is none (whole) yet. Loading waits for no
/// site and no update of the game (up to 12 s in Astra, 23 Dec 2026, on the first start after an update): what has
/// changed since is had by `load` after, when `state` says so.
pub fn kept(data: &Path, region: &'static Region) -> Option<World> {
    kept_as(data, region, true)
}

/// The same for a world the player isn't in, for its pins alone: without its picture, what finds the player on it, and
/// its caves.
pub fn kept_pins(data: &Path, region: &'static Region) -> Option<World> {
    kept_as(data, region, false)
}

fn kept_as(data: &Path, region: &'static Region, whole: bool) -> Option<World> {
    let home = data.join("maps").join(region.id);
    if !home.join("version.txt").is_file() || !home.join("pins.json").is_file() {
        return None;
    }
    let list = std::fs::read(home.join("floors.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    // (the game's data read while the files are: it took a fifth of the wait by itself)
    let world = std::thread::scope(|s| {
        let game = s.spawn(|| game_kept(data).and_then(|f| std::fs::read(f).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_else(|| serde_json::from_str(SPOTS).unwrap_or_default()));
        assemble(data, region, || game.join().unwrap_or_default(), &list, whole)
    }).ok()?;
    if whole {
        tell(data, &world);
    }
    Some(world)
}

/// The newest copy of the game's data kept, whichever build's.
pub fn game_kept(data: &Path) -> Option<PathBuf> {
    std::fs::read_dir(data.join("maps")).ok()?.flatten().filter(|e| { let n = e.file_name().to_string_lossy().to_string(); n.starts_with("game-") && n.ends_with(".json") })
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path()))).max().map(|m| m.1)
}

/// What a world's map is made from, as it lies on this PC: another once the site or the game brought something.
pub fn state(data: &Path, region: &Region) -> String {
    let home = data.join("maps").join(region.id);
    let stamp = |p: PathBuf| std::fs::metadata(p).ok().map_or(String::new(), |m| format!("{} {}", m.len(), m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis())));
    let many = |p: PathBuf| std::fs::read_dir(p).into_iter().flatten().count();
    let text = |p: PathBuf| std::fs::read_to_string(p).unwrap_or_default();
    let mut out = vec![text(home.join("version.txt")), stamp(home.join("art.png")), stamp(home.join("pins.json")), text(home.join("floors.json")), many(home.join("icons")).to_string(),
        many(crate::pictures::home(data)).to_string(), text(crate::pictures::home(data).join(crate::pictures::LOOKED)), game_kept(data).map_or(String::new(), |p| p.display().to_string())];
    let mut floors: Vec<PathBuf> = std::fs::read_dir(home.join("floors")).into_iter().flatten().flatten().map(|e| e.path()).collect();
    floors.sort();
    for f in floors {
        out.extend([stamp(f.join("art.png")), stamp(f.join("pins.json")), many(f.join("icons")).to_string()]);
    }
    out.join("|")
}

/// Brings what is kept of a world up to the site and the installed game: whether that changed anything.
pub fn renewed(data: &Path, region: &'static Region) -> bool {
    let before = state(data, region);
    renew(data, region, true, false, &|_| {}).is_ok() && state(data, region) != before
}

/// The site's index, asked for once in a minute: three worlds are looked after at a start.
fn index_now() -> Result<Value, String> {
    static LAST: std::sync::Mutex<Option<(std::time::Instant, Value)>> = std::sync::Mutex::new(None);
    let mut last = LAST.lock().unwrap();
    if let Some((_, v)) = last.as_ref().filter(|l| l.0.elapsed() < Duration::from_secs(60)) {
        return Ok(v.clone());
    }
    let v = get("data/map_site_data.json", 20_000_000).and_then(|b| serde_json::from_slice::<Value>(&b).map_err(|e| e.to_string()))?;
    *last = Some((std::time::Instant::now(), v.clone()));
    Ok(v)
}

/// What is kept of a world brought up to the site and the game installed: the game's data, and the list of its floors
/// (`floors`: those too), with what could not be had. `anew`: all of it is fetched and made again, the same as what is
/// kept or not.
fn renew(data: &Path, region: &'static Region, floors: bool, anew: bool, said: &dyn Fn(String)) -> Result<(Value, Value, Vec<String>), String> {
    let mut lacks = vec![];
    // (Each world by one thread at a time; the game's data and the Journal's pictures, which they share, by one of them
    // at a time. One world at a time altogether, the player's would wait for one that is only fetched ahead.)
    static EACH: [std::sync::Mutex<()>; REGIONS.len()] = [const { std::sync::Mutex::new(()) }; REGIONS.len()];
    static SHARED: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let hold = |m: &'static std::sync::Mutex<()>| m.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let _one = hold(&EACH[REGIONS.iter().position(|r| r.id == region.id).unwrap_or(0)]);
    let home = data.join("maps").join(region.id);
    std::fs::create_dir_all(home.join("icons")).map_err(|e| e.to_string())?;
    let index = index_now();
    // the game installed: where its things are now (live.rs), its dig spots and respawn times
    let game = { let _shared = hold(&SHARED); live_spots(data) };
    if let Ok(i) = &index {
        keep_data_links(&home, i);
    }
    if let Err(why) = index.clone().and_then(|i| fetch(&i, &home, region, game.as_ref(), anew, said)) {
        if !home.join("version.txt").is_file() {
            return Err(why);
        }
        lacks.push(format!("{}: {why}", region.name));
        said(format!("{}: the kept map is used ({why})", region.name));
    }
    // the site's pins laid over the game's of this build, once a build (and a site's list)
    if home.join("version.txt").is_file()
        && let Err(why) = make_pins(&home, region, game.as_ref(), index.is_ok(), false, said)
    {
        said(format!("{}: the kept pins are used ({why})", region.name));
    }
    // the dig spots and respawn times: read from the game installed, else as they were at our last look (bundled)
    let game_spots = game.unwrap_or_else(|| serde_json::from_str(SPOTS).unwrap_or_default());
    // the Journey Journal's pages, where the game gives them (read from the game installed only)
    { let _shared = hold(&SHARED); crate::pictures::ensure(data, &game_spots); }
    // its caves, interiors and floors: as the site lists them now, else as it did last time
    let list = match &index {
        Ok(i) => {
            let (w, h) = image::image_dimensions(home.join("art.png")).map_err(|e| format!("the kept map can't be read: {e}"))?;
            let list = floors_of(i, region, f64::from(w), f64::from(h));
            whole(&home.join("floors.json"), list.to_string().as_bytes())?;
            list
        }
        Err(_) => std::fs::read(home.join("floors.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default(),
    };
    let each: Vec<&'static Region> = list.as_array().filter(|_| floors).into_iter().flatten().enumerate().filter_map(|(n, f)| floor_region(region, n, f)).collect();
    let whys = at_once(&each, 3, |r| {
        let r = *r;
        let fhome = home.join("floors").join(r.id);
        if std::fs::create_dir_all(fhome.join("icons")).is_err() {
            return None;
        }
        // one that can't be had costs only itself
        let i = index.as_ref().ok()?;
        keep_data_links(&fhome, i);
        let got = fetch(i, &fhome, r, None, anew, &|_| {});
        // (its pins are as fetch made them; this asks again for an icon that could not be had then, once a start)
        if fhome.join("version.txt").is_file() && !asked(&fhome) {
            let _ = make_pins(&fhome, r, None, true, false, &|_| {});
        }
        got.err().map(|why| format!("{}: {why}", r.name))
    }, |_| {});
    for why in whys.into_iter().flatten() {
        said(why.clone());
        lacks.push(why);
    }
    Ok((game_spots, list, lacks))
}

/// A world made from what is kept of it. `all`: with its picture, what finds the player on it, and its floors; else its
/// pins alone.
/// `game`: the game's own data, asked for once the files are being read.
fn assemble(data: &Path, region: &'static Region, game: impl FnOnce() -> Value, list: &Value, all: bool) -> Result<World, String> {
    let home = data.join("maps").join(region.id);
    let pictures = crate::pictures::home(data);
    // (its own pins, its picture and each floor side by side: one after the other they took two thirds of a second)
    let (own, floors, game) = std::thread::scope(|s| {
        let runs: Vec<_> = list.as_array().filter(|_| all).into_iter().flatten().enumerate().filter_map(|(n, f)| {
            let r = floor_region(region, n, f)?;
            let fhome = home.join("floors").join(r.id);
            fhome.join("version.txt").is_file().then(|| (f, s.spawn(move || open(&fhome, r))))
        }).collect();
        let picture = all.then(|| s.spawn(|| picture_of(&home, region)));
        let own = pins_of(&home, region);
        let game = game();
        let own = own.and_then(|mut world| {
            spots(&mut world, &game, region.scene, &|_, _, _| true);
            journal_pins(&mut world, &game, region.scene, &pictures);
            game_icons(&mut world, &game, &pictures, None);
            shop_pictures(&mut world, &game, region.scene, &pictures);
            boss_icons(&mut world);
            pair_pages(&mut world);
            pair_digs(&mut world);
            taken_once(&mut world, &game, region.scene);
            name_things(&mut world, &game, region.scene);
            for_checklist(&mut world);
            world.things = crate::gives::of_world(&world, &game, region.scene);
            if let Some(h) = picture {
                (world.art, world.small, world.half) = h.join().map_err(|_| "the kept map can't be read")??;
            }
            Ok(world)
        });
        (own, runs.into_iter().filter_map(|(f, h)| Some((f, h.join().ok()?.ok()?))).collect::<Vec<_>>(), game)
    });
    let mut world = own?;
    let (game, pictures) = (&game, &*pictures);
    let made: Vec<Arc<World>> = std::thread::scope(|s| {
        let world = &world;
        let runs: Vec<_> = floors.into_iter().map(|(f, mut w)| s.spawn(move || {
            w.outline = f["outline"].as_array().into_iter().flatten().filter_map(|p| Some((p[0].as_f64()?, p[1].as_f64()?))).collect();
            w.within = f["low"].as_f64().zip(f["high"].as_f64()).map(|(l, h)| (l as f32, h as f32));
            // the floor's own pins get the game's respawn times; its dig spots come from the world's, with the rest
            spots(&mut w, game, region.scene, &|_, _, _| false);
            take_in(world, &mut w);
            one_with(world, &mut w);
            game_icons(&mut w, game, pictures, Some(world));
            pair_pages(&mut w);
            pair_digs(&mut w);
            taken_once(&mut w, game, region.scene);
            name_things(&mut w, game, region.scene);
            for_checklist(&mut w);
            w.things = crate::gives::of_floor(&w, &world.things);
            Arc::new(w)
        })).collect();
        runs.into_iter().filter_map(|h| h.join().ok()).collect()
    });
    world.turns = made.iter().filter_map(|f| f.turns).chain(world.turns).min();
    world.floors = made;
    Ok(world)
}

/// What each kind is drawn with, into the log: the first time this world is loaded since the plug-in started.
fn tell(data: &Path, world: &World) {
    static TOLD: std::sync::Mutex<Vec<&'static str>> = std::sync::Mutex::new(Vec::new());
    let id = world.region.id;
    let first = { let mut told = TOLD.lock().unwrap(); !told.contains(&id) && { told.push(id); true } };
    if first {
        let names: Vec<String> = std::fs::read(data.join("maps").join(id).join("pins.json")).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok())
            .map(|k| k["icons"].as_array().into_iter().flatten().filter_map(|i| i.as_str().map(str::to_string)).collect()).unwrap_or_default();
        for line in told(world, &names) {
            crate::proof::line(&line);
        }
    }
}

/// The site's caves, interiors and floors of a world: each with where it lies on that world's art (`w` x `h`) and how
/// the game's metres lie on its own art (Region::lies), from the game's own numbers for it (its map's two corner points
/// and the part of the game's picture of it the site kept).
fn floors_of(index: &Value, region: &Region, w: f64, h: f64) -> Value {
    let maps = index["maps"].as_array().cloned().unwrap_or_default();
    let sections = maps.iter().find(|m| m["id"] == region.id).and_then(|m| m["map_sections"].as_array().cloned()).unwrap_or_default();
    let mut out = Vec::new();
    for m in maps.iter().filter(|m| m["parent_map_id"] == region.id) {
        let t = &m["transform"];
        let n = |v: &Value| v.as_f64();
        let (Some(id), Some(label)) = (m["id"].as_str(), m["label"].as_str()) else { continue };
        let (Some(left), Some(top)) = (n(&m["atlas_crop"]["left"]), n(&m["atlas_crop"]["top"])) else { continue };
        let (Some(max), Some(may), Some(mbx), Some(mby)) = (n(&t["map_a_position"]["x"]), n(&t["map_a_position"]["y"]), n(&t["map_b_position"]["x"]), n(&t["map_b_position"]["y"])) else { continue };
        let (Some(pax), Some(pay), Some(pbx), Some(pby)) = (n(&t["point_a_position"]["x"]), n(&t["point_a_position"]["y"]), n(&t["point_b_position"]["x"]), n(&t["point_b_position"]["y"])) else { continue };
        if pbx == pax || pby == pay {
            continue;
        }
        let (sx, sy) = ((mbx - max) / (pbx - pax), (mby - may) / (pby - pay));
        let a = region.art;
        let lies = [a * (max - pax * sx - left), a * sx, a * (pay * sy - may - top), a * sy];
        let outline: Vec<Value> = sections.iter().find(|s| s["target_map_id"] == id).and_then(|s| s["polygon"].as_array()).into_iter().flatten()
            .filter_map(|p| Some(serde_json::json!([n(&p["x"])? * w, n(&p["y"])? * h]))).collect();
        let v = &m["scene_volume"];
        out.push(serde_json::json!({ "id": id, "label": label, "lies": lies, "outline": outline, "low": v["minimum_height"], "high": v["maximum_height"] }));
    }
    Value::Array(out)
}

/// A floor's own Region (made once a run: Regions live as long as the plug-in). Its scene is its world's x 1000 and its
/// place in the list, so that nothing takes it for the world itself.
fn floor_region(parent: &'static Region, n: usize, f: &Value) -> Option<&'static Region> {
    static MADE: std::sync::Mutex<Vec<&'static Region>> = std::sync::Mutex::new(Vec::new());
    let (id, label) = (f["id"].as_str()?, f["label"].as_str()?);
    let l: Vec<f64> = f["lies"].as_array()?.iter().filter_map(Value::as_f64).collect();
    if !kx_ok(&l) {
        return None;
    }
    let (x0, kx, y0, ky) = (l[0], l[1], l[2], l[3]);
    let scene = parent.scene * 1000 + n as i64 + 1;
    let mut made = MADE.lock().unwrap();
    if let Some(r) = made.iter().find(|r| r.id == id && r.scene == scene && r.lies == (x0, kx, y0, ky)) {
        return Some(r);
    }
    let r: &'static Region = Box::leak(Box::new(Region { scene, id: Box::leak(id.to_string().into_boxed_str()), name: Box::leak(label.to_string().into_boxed_str()),
        art: parent.art, metre: kx, ground: parent.ground, lies: (x0, kx, y0, ky), close: None, far: None }));
    made.push(r);
    Some(r)
}

fn kx_ok(l: &[f64]) -> bool {
    l.len() == 4 && l.iter().all(|v| v.is_finite()) && l[1] > 0.1 && l[3] > 0.1
}

fn fetch(index: &Value, home: &Path, region: &Region, game: Option<&Value>, anew: bool, said: &dyn Fn(String)) -> Result<(), String> {
    let map = index["maps"].as_array().and_then(|l| l.iter().find(|m| m["id"] == region.id)).ok_or("the site has no such map")?;
    let tiles = map["tiles"].as_array().filter(|t| !t.is_empty() && t.len() <= 200).ok_or("the site's map has no tiles")?;
    let data_url = map["data_url"].as_str().ok_or("the site's map has no pins")?;
    let names: Vec<&str> = tiles.iter().filter_map(|t| t["image"].as_str()).collect();
    let version = key(&format!("6 {} {} {data_url}", region.art, names.join(" ")));
    // the site's list as it was when the pins were made (kept since this plug-in lays the game's over them)
    let have_list = std::fs::read_to_string(home.join("site-url.txt")).is_ok_and(|u| u == data_url) && home.join("site.json").is_file();
    if !anew && std::fs::read_to_string(home.join("version.txt")).is_ok_and(|v| v == version) {
        if have_list {
            return Ok(());
        }
        // a copy kept before the site's list was: only the list is fetched
        said(format!("Getting the pins of {}", region.name));
        keep_list(home, data_url)?;
        return make_pins(home, region, game, true, false, said);
    }
    let side = |v: &Value| v.as_u64().filter(|n| *n > 0 && *n <= 12_000).map(|n| n as u32).ok_or("the site's map has no size");
    let (w, h) = (side(&map["width"])?, side(&map["height"])?);
    let mut art = image::RgbaImage::from_pixel(w, h, image::Rgba([20, 20, 20, 255]));
    // (the list of its pins meanwhile)
    let (parts, list) = std::thread::scope(|s| {
        let list = s.spawn(|| keep_list(home, data_url));
        let parts = at_once(tiles, AT_ONCE, |t| picture(&get(t["image"].as_str().ok_or("a tile without a picture")?, 20_000_000)?), |n| said(format!("Getting the map of {} ({n} of {})", region.name, tiles.len())));
        (parts, list.join().unwrap_or_else(|_| Err("the list of pins could not be kept".into())))
    });
    list?;
    for (t, part) in tiles.iter().zip(parts) {
        let part = part?;
        let at = |k: &str| t[k].as_i64().unwrap_or(0);
        let part = if i64::from(part.width()) != at("width") || i64::from(part.height()) != at("height") {
            let (tw, th) = (at("width").clamp(1, 4096) as u32, at("height").clamp(1, 4096) as u32);
            image::imageops::resize(&part, tw, th, image::imageops::FilterType::Triangle)
        } else {
            part
        };
        image::imageops::overlay(&mut art, &part, at("left"), at("top"));
    }
    let (aw, ah) = (((f64::from(w) * region.art).round() as u32).max(1), ((f64::from(h) * region.art).round() as u32).max(1));
    if (aw, ah) != (w, h) {
        art = resized(&art, aw, ah);
    }
    let mut out = Vec::new();
    // (packed lightly: the usual way took seconds, for a file a little smaller)
    art.write_with_encoder(image::codecs::png::PngEncoder::new_with_quality(&mut out, image::codecs::png::CompressionType::Fast, image::codecs::png::FilterType::Sub)).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_file(home.join("version.txt"));
    whole(&home.join("art.png"), &out)?;
    // its pixels as `art_of` keeps them, which would read the file just written (seconds)
    if let Some(from) = png_stamp(home) {
        let bgr = Mat { w: aw as usize, h: ah as usize, c: 3, data: art.pixels().flat_map(|p| [p.0[2], p.0[1], p.0[0]]).collect() };
        let _ = whole(&home.join("art.bgr"), &bgr_bytes(&bgr, from));
    }
    make_pins(home, region, game, true, anew, said)?;
    whole(&home.join("version.txt"), version.as_bytes())
}

/// As `image::imageops::resize` with its Triangle filter, the rows shared out: by that one Astra's art took 2.1 s, half
/// of the first visit's wait.
fn resized(a: &image::RgbaImage, w: u32, h: u32) -> image::RgbaImage {
    // for each place along the new side, the first of the old ones it is made of and what each counts
    let weights = |from: u32, to: u32| -> Vec<(usize, Vec<f32>)> {
        let ratio = from as f32 / to as f32;
        let reach = ratio.max(1.0);
        (0..to).map(|o| {
            let at = (o as f32 + 0.5) * ratio;
            let left = ((at - reach).floor() as i64).clamp(0, i64::from(from) - 1);
            let right = ((at + reach).ceil() as i64).clamp(left + 1, i64::from(from));
            let mut ws: Vec<f32> = (left..right).map(|i| (1.0 - ((i as f32 - (at - 0.5)) / reach).abs()).max(0.0)).collect();
            let all: f32 = ws.iter().sum();
            ws.iter_mut().for_each(|v| *v /= all);
            (left as usize, ws)
        }).collect()
    };
    let (across, down) = (weights(a.width(), w), weights(a.height(), h));
    let (old, line) = (a.as_raw(), a.width() as usize * 4);
    let mut out = vec![0u8; w as usize * h as usize * 4];
    let threads = crate::build::threads();
    let rows = (h as usize).div_ceil(threads).max(1);
    std::thread::scope(|s| {
        for (part, down) in out.chunks_mut(rows * w as usize * 4).zip(down.chunks(rows)) {
            let across = &across;
            s.spawn(move || {
                crate::build::pace();
                let mut row = vec![0f32; line];
                for (to, (top, ws)) in part.chunks_exact_mut(w as usize * 4).zip(down) {
                    row.fill(0.0);
                    for (i, k) in ws.iter().enumerate() {
                        for (r, v) in row.iter_mut().zip(&old[(top + i) * line..][..line]) {
                            *r += f32::from(*v) * k;
                        }
                    }
                    for (p, (left, ws)) in to.chunks_exact_mut(4).zip(across) {
                        let mut sum = [0f32; 4];
                        for (k, q) in ws.iter().zip(row[left * 4..].chunks_exact(4)) {
                            for c in 0..4 {
                                sum[c] += q[c] * k;
                            }
                        }
                        for c in 0..4 {
                            p[c] = sum[c].round().clamp(0.0, 255.0) as u8;
                        }
                    }
                }
            });
        }
    });
    image::RgbaImage::from_raw(w, h, out).expect("as many bytes as its size says")
}

/// The site's list of pins for a map and its Lumin puzzles, kept as they are.
fn keep_list(home: &Path, data_url: &str) -> Result<(), String> {
    let list = get(data_url, 60_000_000)?;
    serde_json::from_slice::<Value>(&list).map_err(|e| e.to_string())?;
    // without this file the pins are all there, a puzzle and its Amber are just marked one by one
    let lumin = get(LUMIN, 10_000_000).ok().and_then(|b| String::from_utf8(b).ok()).map(|t| Lumin::read(&t)).unwrap_or_default();
    whole(&home.join("lumin.json"), serde_json::json!({ "links": lumin.links, "sanctums": lumin.sanctums }).to_string().as_bytes())?;
    whole(&home.join("site.json"), &list)?;
    whole(&home.join("site-url.txt"), data_url.as_bytes())
}

/// The game's build a list of the site's was made from, as its address says ("...?v=20261222-build4192295-0016").
fn build_of(list: &str) -> Option<&str> {
    let b = list.split_once("-build")?.1;
    Some(&b[..b.find(|c: char| !c.is_ascii_digit()).unwrap_or(b.len())]).filter(|b| !b.is_empty())
}

/// Raised when what is made of the same list and the same game changes: kept files of another are made again.
const RULE: u32 = 15;

/// The kept pins (pins.json) from the site's list, with the kinds in live.rs read from the game's data (`game`, from
/// live_spots) when there is one; remade when the list or the game's data changes. Icons not kept yet are fetched.
/// One that could not be had (the site not answering for it) leaves its pins undrawn: up to 0.5.6 for as long as the
/// list and the game stayed the same, since nothing asked again. Now it is asked for again once each time the plug-in
/// starts, while the site answers (`online`). `anew`: made again all the same, an icon that can't be read fetched again.
fn make_pins(home: &Path, region: &Region, game: Option<&Value>, online: bool, anew: bool, said: &dyn Fn(String)) -> Result<(), String> {
    let url = std::fs::read_to_string(home.join("site-url.txt")).map_err(|e| e.to_string())?;
    let data_links: Value = std::fs::read(home.join("lumin-data.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    let made = key(&format!("{RULE} {url} {} {}", game.map_or("site".to_string(), |g| g["build"].to_string()), if data_links.is_null() { String::new() } else { data_links.to_string() }));
    let kept: Option<Value> = std::fs::read(home.join("pins.json")).ok().and_then(|b| serde_json::from_slice(&b).ok());
    if let Some(k) = kept.filter(|k| !anew && k["made"] == made.as_str()) {
        // (the folder listed once: looking for each of Breezy Plains' 256 icons by itself took 50 to 90 ms beside the game)
        let lacks = || {
            let have: HashSet<String> = std::fs::read_dir(home.join("icons")).into_iter().flatten().flatten().filter_map(|e| e.file_name().into_string().ok()).collect();
            k["icons"].as_array().into_iter().flatten().filter_map(Value::as_str).any(|i| !have.contains(&format!("{i}.png")))
        };
        if !(online && first_time(home) && lacks()) {
            return Ok(());
        }
    }
    let (aw, ah) = image::image_dimensions(home.join("art.png")).map_err(|e| e.to_string())?;
    let mut pins: Value = serde_json::from_slice(&std::fs::read(home.join("site.json")).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    let lumin_kept: Value = std::fs::read(home.join("lumin.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    let mut lumin = Lumin { links: serde_json::from_value(lumin_kept["links"].clone()).unwrap_or_default(), sanctums: serde_json::from_value(lumin_kept["sanctums"].clone()).unwrap_or_default() };
    lumin.add_data_links(&data_links);
    if let Some(things) = game.and_then(|g| g["scenes"][region.scene.to_string()]["things"].as_array()).filter(|t| !t.is_empty()) {
        // the game's rows this list left out when it was first laid over the game: the site's choice, not new (by the rules of
        // today: found by others, they are found again; what we added is looked at again either way)
        let kept: Option<Value> = std::fs::read(home.join("left-out.json")).ok().and_then(|b| serde_json::from_slice(&b).ok());
        let set = |k: &Value| serde_json::from_value::<HashSet<String>>(k.clone()).ok();
        let left_out = kept.as_ref().filter(|k| k["list"] == url.as_str()).filter(|k| k["rule"] == RULE).and_then(|k| set(&k["rows"]));
        // a list written anew from the same game: what we added to the one before is still new to the site
        let ours = kept.as_ref().filter(|k| k["list"].as_str().is_some_and(|l| build_of(l).is_some() && build_of(l) == build_of(&url))).and_then(|k| set(&k["added"])).unwrap_or_default();
        let merged = crate::live::merge(&mut pins, things, region, f64::from(aw), f64::from(ah), left_out.as_ref(), &ours);
        let (added, gone): (usize, usize) = merged.tallies.values().filter(|t| !t.kept_site).fold((0, 0), |(a, g), t| (a + t.added, g + t.missing));
        let kept: Vec<&str> = merged.tallies.iter().filter(|(_, t)| t.kept_site).map(|(k, _)| k.as_str()).collect();
        if !kept.is_empty() {
            said(format!("{}: the game's data doesn't fit the site's for {}; the site's pins are used there", region.name, kept.join(", ")));
        }
        if added + gone > 0 {
            said(format!("{}: {added} new in the game, {gone} gone from it", region.name));
        }
        let rows = left_out.unwrap_or(merged.lacks);
        whole(&home.join("left-out.json"), serde_json::json!({ "list": url, "rule": RULE, "rows": rows, "added": merged.added }).to_string().as_bytes())?;
        for (a, b) in merged.links {
            let to = lumin.links.entry(a).or_default();
            if !to.contains(&b) {
                to.push(b);
            }
        }
    }
    let spawns = pins;
    let (pins, icons, kinds) = take_pins(&spawns, f64::from(aw), f64::from(ah), &lumin.sanctums);
    let lacking: Vec<(&String, PathBuf)> = icons.iter().map(|i| (i, home.join("icons").join(format!("{}.png", key(i))))).filter(|(_, f)| !f.is_file() || anew && pixmap(f).is_none()).collect();
    // (many are another map's too: a cave's nearly all its world's)
    let others = if lacking.is_empty() { vec![] } else { icon_folders(home) };
    at_once(&lacking, AT_ONCE, |(icon, file)| -> Result<(), String> {
        if let Some(b) = file.file_name().and_then(|n| others.iter().find_map(|o| std::fs::read(o.join(n)).ok().filter(|b| picture(b).is_ok()))) {
            return whole(file, &b);
        }
        // a missing icon costs its own pins only
        if let Ok(p) = get(icon, 4_000_000).and_then(|b| picture(&b)) {
            let k = 64.0 / f64::from(p.width().max(p.height()).max(1));
            let small = image::imageops::resize(&p, ((f64::from(p.width()) * k) as u32).max(1), ((f64::from(p.height()) * k) as u32).max(1), image::imageops::FilterType::Triangle);
            let mut out = std::io::Cursor::new(Vec::new());
            if small.write_to(&mut out, image::ImageFormat::Png).is_ok() {
                whole(file, out.get_ref())?;
            }
        }
        Ok(())
    }, |n| if n % 10 == 0 { said(format!("Getting the pins of {} ({n} of {})", region.name, lacking.len())) }).into_iter().collect::<Result<(), String>>()?;
    let kept = serde_json::json!({ "made": made, "pins": pins.iter().map(|p| serde_json::json!([p.x, p.y, p.layer, p.icon, p.kind, p.key, p.respawn, p.check, p.height, p.badge, p.rematch, p.when])).collect::<Vec<_>>(), "icons": icons.iter().map(|i| key(i)).collect::<Vec<_>>(),
        "links": lumin.links.iter().filter(|(id, _)| pins.iter().any(|p| p.check.as_ref() == Some(id))).collect::<HashMap<_, _>>(),
        "olds": old_ids(&spawns, &lumin.sanctums).into_iter().filter(|(id, _)| pins.iter().any(|p| p.check.as_ref() == Some(id))).collect::<HashMap<_, _>>(),
        "kinds": kinds.iter().map(|k| serde_json::json!([k.id, k.name, k.layer])).collect::<Vec<_>>() });
    whole(&home.join("pins.json"), kept.to_string().as_bytes())
}

/// Where the other maps' icons are kept, of the maps kept beside this one.
fn icon_folders(home: &Path) -> Vec<PathBuf> {
    let Some(maps) = home.ancestors().find(|a| a.file_name().is_some_and(|n| n == "maps")) else { return vec![] };
    let within = |p: PathBuf| std::fs::read_dir(p).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect::<Vec<_>>();
    within(maps.to_path_buf()).into_iter().flat_map(|w| std::iter::once(w.clone()).chain(within(w.join("floors")))).filter(|w| w != home).map(|w| w.join("icons")).collect()
}

/// The maps whose icons were looked for since the plug-in started.
static ASKED: std::sync::Mutex<Vec<PathBuf>> = std::sync::Mutex::new(Vec::new());

/// Whether this is the first call for `home` since the plug-in started.
fn first_time(home: &Path) -> bool {
    let mut seen = ASKED.lock().unwrap();
    let new = !seen.iter().any(|h| h == home);
    if new {
        seen.push(home.to_path_buf());
    }
    new
}

fn asked(home: &Path) -> bool {
    ASKED.lock().unwrap().iter().any(|h| h == home)
}

/// The site's index's Lumin links (map_site_data.json `lumin_links`: a puzzle's id -> its Amber's ids, written by the
/// map update with each game build), kept beside a map's pins: make_pins joins them to lumin-routes.js's.
fn keep_data_links(home: &Path, index: &Value) {
    let links = &index["lumin_links"];
    let file = home.join("lumin-data.json");
    if links.is_object() {
        let _ = whole(&file, links.to_string().as_bytes());
    } else {
        let _ = std::fs::remove_file(file);
    }
}

/// The website's list of Lumin puzzles (its map page's own script, written as data).
const LUMIN: &str = "https://aniilogs.app/explorer/lumin-routes.js";

#[derive(Default)]
struct Lumin {
    links: HashMap<String, Vec<String>>,
    /// "scene:coordinate key" of the Sanctums whose first clear gives a Lumin Amber.
    sanctums: HashSet<String>,
}

impl Lumin {
    /// Links the map data carries (map_site_data.json `lumin_links`), both ways, as the site's explorer adds them
    /// (app.js addLuminLinks): a puzzle and its Amber are one find.
    fn add_data_links(&mut self, links: &Value) {
        let Some(links) = links.as_object() else { return };
        for (id, linked) in links {
            for other in linked.as_array().into_iter().flatten().filter_map(Value::as_str).filter(|o| !o.is_empty() && *o != id) {
                for (a, b) in [(id.as_str(), other), (other, id.as_str())] {
                    let to = self.links.entry(a.to_string()).or_default();
                    if !to.iter().any(|t| t == b) {
                        to.push(b.to_string());
                    }
                }
            }
        }
    }

    fn read(script: &str) -> Lumin {
        // `window.NAME = Object.freeze(<data>);`, the data JSON but for lines of comment and a comma after the last entry
        let part = |name: &str, end: &str| -> Option<Value> {
            let from = script.split_once(&format!("window.{name} = Object.freeze("))?.1;
            let data: String = from.split_once(&format!("\n{end});"))?.0.lines().filter(|l| !l.trim_start().starts_with("//")).collect();
            let data = data.trim_end().trim_end_matches(',');
            serde_json::from_str(&format!("{data}{end}")).ok()
        };
        Lumin {
            links: part("ANIILOGS_LUMIN_LINKS", "}").and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default(),
            sanctums: part("ANIILOGS_SANCTUM_LUMIN", "]").and_then(|v| v.as_array().cloned()).unwrap_or_default().iter()
                .filter_map(|e| Some(format!("{}:{}", e["scene_id"].as_str()?, e["coordinate_key"].as_str()?))).collect(),
        }
    }
}

/// The Bloom Branch travelled to: the one at the place the game's map wrote (`there`), when the player was elsewhere
/// (`from`) and stands by it now. (Chosen on the map and not travelled to, the map closed again 29 m from it, one was
/// marked: 24 Dec 2026. The game sets a player down 3 to 4 m from it.)
pub fn travelled(world: &World, there: (f64, f64), from: (f64, f64), now: (f64, f64)) -> Option<usize> {
    let far = |a: (f64, f64)| (a.0 - there.0).hypot(a.1 - there.1) / world.region.metre;
    branch_at(world, there).filter(|_| far(from) > 30.0 && far(now) <= 8.0)
}

/// The Bloom Branch at a place of the world's art, as the game's map writes it when its icon is chosen: that very
/// place, in whole metres (one who only stands beside it is further off).
pub fn branch_at(world: &World, at: (f64, f64)) -> Option<usize> {
    let kind = world.kinds.iter().position(|k| k.name == "Bloom Branches")?;
    let far = |p: &Pin| (f64::from(p.x) - at.0).hypot(f64::from(p.y) - at.1) / world.region.metre;
    (0..world.pins.len()).filter(|&i| world.pins[i].kind == kind && far(&world.pins[i]) <= 1.5).min_by(|&a, &b| far(&world.pins[a]).total_cmp(&far(&world.pins[b])))
}

/// Whether it is a shop or another service, or a Bloom (once a Nurture Point: Aniimo gather there, again and again; a
/// Bloom Branch, 10406, is a place to travel to and another thing). The game's map marks for them are of sort 16, "Personnel" (Astra's 15: shops,
/// the claw machine, the vendors), but for the one shop in the Carnival Park. (Who is challenged once, a Pathfinder,
/// has a mark of another sort.)
fn service(item: &str, name: &str) -> bool {
    item == "current-poi-16" || item == "current-poi-10410" || item == "current-poi-35" && name.ends_with("Shop")
}

/// How often a Pathfinder can be fought again (`Pin::rematch`). The site's list says who has a second fight ("Fights
/// here: 2 (first fight + re-challenge)"). The Elite Pathfinders of Breezy Plains and Astra (marks 10511), nine of them, have a third
/// stage besides, won without end (the game's npc_duel_data: maxClearCount -1, 23 Dec 2026); Whisperwake Isles' (10512) don't.
fn rematch(s: &Value) -> u8 {
    match s["item_id"].as_str() {
        Some("current-poi-10511") => 2,
        Some("current-poi-10510" | "current-poi-10512") => u8::from(s["detail_rows"].as_array().into_iter().flatten()
            .any(|r| r["label"] == "Fights here" && r["value"].as_str().is_some_and(|v| v.contains("re-challenge")))),
        _ => 0,
    }
}

/// The site says of it that it can't tell whether it is found once (Starine and other loose things, 26 Dec 2026): nothing
/// for the checklist. With a time it comes back after, it is marked for so long.
pub(crate) fn repeats(s: &Value) -> bool {
    s["repeats_each_run"] == true
}

/// Comes back, and nothing says when: an event that opens again or that the site can't tell of, and a plant whose time the
/// site took from the game's default of 60 s for its kind of spawner. (A Lunar Daisy of those wasn't back 84 minutes after it
/// was picked, 26 Dec 2026.) Never a shop, which is always there. What lies about loose is seen to later (`taken_once`).
fn comes_again(s: &Value, layer: &str) -> bool {
    let item = s["item_id"].as_str().unwrap_or("");
    s["respawn_config_kind"] == "spawn_type_default"
        || ["misc", "teleports"].contains(&layer) && (repeats(s) || s["event_windows"].as_array().is_some_and(|w| w.len() > 1)) && item != "shop" && !service(item, s["display_name"].as_str().unwrap_or(""))
}

/// A pin's id on the player's checklist, as the website names it (explorer/app.js, spawnCompletionId): one-time finds
/// only, not what respawns and not where an Aniimo lives.
pub(crate) fn check_id(s: &Value, respawn: Option<u32>, sanctums: &HashSet<String>) -> Option<String> {
    let text = |k: &str| s[k].as_str().map(str::trim).unwrap_or("");
    let (marker, map, scene, key, item) = (text("marker_type"), text("map_id"), text("scene_id"), text("coordinate_key"), text("item_id"));
    // an event that opens again (Vein Abundance): not found once
    if s["event_windows"].as_array().is_some_and(|w| w.len() > 1) {
        return None;
    }
    let sanctum = marker == "teleport" && text("teleport_type") == "sanctum" && (scene == "3000" || sanctums.contains(&format!("{scene}:{key}")));
    let lumin = match marker {
        "lumin_amber" => Some("overworld"),
        "lumin_marking" => Some("lumin_marking"),
        "teleport_sanctum" => Some("sanctum"),
        "quest_lumen_seed" => Some("quest"),
        "lumin_event" => Some("event"),
        _ if sanctum => Some("sanctum"),
        _ if item == "current-poi-10402" && scene == "3000" => Some("morphling"),
        _ => None,
    };
    if let Some(kind) = lumin {
        if !text("completion_id").is_empty() {
            return Some(text("completion_id").to_string());
        }
        if !map.is_empty() && !scene.is_empty() && !key.is_empty() {
            return Some(format!("amber:{kind}:{map}:{scene}:{key}:collected"));
        }
    }
    if marker == "aniimo_spawn" || respawn.is_some() || repeats(s) || service(item, text("display_name")) {
        return None;
    }
    // its own id where the site gives one: a floor's copy of a surface pin names the surface pin's, a field boss's
    // reward its quest's
    if !text("completion_id").is_empty() {
        return Some(text("completion_id").to_string());
    }
    (!map.is_empty() && !item.is_empty() && !key.is_empty()).then(|| format!("pin:{map}:{item}:{key}:collected"))
}

/// When an event's pin is there, as the site has it (its app.js, mapEventHasEnded and mapEventIsOutsideWindows): inside
/// its `event_windows`, and until `event_ends_at`. A time that is missing or can't be read hides nothing.
fn when(s: &Value) -> Vec<(i64, i64)> {
    let at = |v: &Value| v.as_str().and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok()).map(|t| t.timestamp());
    let end = at(&s["event_ends_at"]);
    let within: Vec<(i64, i64)> = s["event_windows"].as_array().into_iter().flatten().filter_map(|w| Some((at(&w["starts_at"])?, at(&w["ends_at"])?))).collect();
    match end {
        Some(end) if within.is_empty() => vec![(i64::MIN, end)],
        _ => within.into_iter().map(|(from, to)| (from, end.map_or(to, |e| to.min(e)))).collect(),
    }
}

/// The pins that are there at `now`, and when that next changes.
fn there(pins: &mut Vec<Pin>, now: i64) -> Option<i64> {
    let turns = pins.iter().flat_map(|p| &p.when).flat_map(|w| [w.0, w.1]).filter(|t| *t > now).min();
    pins.retain(|p| p.when.is_empty() || p.when.iter().any(|w| w.0 <= now && now < w.1));
    turns
}

/// The ids a find was on the checklist by before the one it has now (a spawn's `legacy_completion_ids`), by the one of now:
/// what a player marked under one of them is marked still (sync.rs).
fn old_ids(data: &Value, sanctums: &HashSet<String>) -> HashMap<String, Vec<String>> {
    let mut all: HashMap<String, Vec<String>> = HashMap::new();
    for s in data["spawns"].as_array().into_iter().flatten() {
        let Some(olds) = s["legacy_completion_ids"].as_array().filter(|o| !o.is_empty()) else { continue };
        let Some(id) = check_id(s, None, sanctums) else { continue };
        for old in olds.iter().filter_map(Value::as_str).map(str::trim).filter(|o| !o.is_empty() && *o != id) {
            let of = all.entry(id.clone()).or_default();
            if !of.iter().any(|o| o == old) {
                of.push(old.to_string());
            }
        }
    }
    all
}

/// The site's spawns as pins on art of this size, with the icons and kinds they use (once each).
pub(crate) fn take_pins(data: &Value, w: f64, h: f64, sanctums: &HashSet<String>) -> (Vec<Pin>, Vec<String>, Vec<Kind>) {
    let of_item: HashMap<&str, &Value> = data["items"].as_array().into_iter().flatten().filter_map(|i| Some((i["item_id"].as_str()?, i))).collect();
    let mut icons: Vec<String> = Vec::new();
    let mut at: HashMap<String, usize> = HashMap::new();
    let mut kinds: Vec<Kind> = Vec::new();
    let mut kind_at: HashMap<String, usize> = HashMap::new();
    // an Alpha's and an Omega's own picture, as the game's map shows them (the item "aniimo:<id>:special:alpha")
    let boss_face: HashMap<&str, &str> = data["items"].as_array().into_iter().flatten()
        .filter(|i| i["item_id"].as_str().is_some_and(|id| id.contains(":special:alpha") || id.contains(":special:omega")))
        .filter_map(|i| Some((i["display_name"].as_str()?.trim(), i["icon"].as_str()?)))
        .collect();
    let mut pins = Vec::new();
    for s in data["spawns"].as_array().into_iter().flatten() {
        let item = s["item_id"].as_str().and_then(|i| of_item.get(i).copied()).unwrap_or(&Value::Null);
        let (Some(x), Some(y)) = (s["normalized"]["x"].as_f64(), s["normalized"]["y"].as_f64()) else { continue };
        let Some(layer) = s["layer_id"].as_str().or_else(|| item["layer_id"].as_str()) else { continue };
        let Some(icon) = s["icon"].as_str().or_else(|| item["icon"].as_str()).filter(|i| !i.is_empty() && !i.contains("://")) else { continue };
        if !(0.0..=1.0).contains(&x) || !(0.0..=1.0).contains(&y) {
            continue;
        }
        // a field boss ("Alpha Aniimo: Blazen"): the Aniimo itself, not its reward's icon
        let boss = (s["marker_type"] == "field_boss_lumin_reward")
            .then(|| s["display_name"].as_str().and_then(|n| n.split_once(": ")).and_then(|(_, who)| boss_face.get(who.trim()).copied()))
            .flatten();
        let icon = boss.unwrap_or(icon);
        let n = *at.entry(icon.to_string()).or_insert_with(|| { icons.push(icon.to_string()); icons.len() - 1 });
        // its Alpha or Omega badge
        let badge = s["special_badge_icon"].as_str().filter(|b| !b.is_empty() && !b.contains("://"))
            .map(|b| *at.entry(b.to_string()).or_insert_with(|| { icons.push(b.to_string()); icons.len() - 1 }));
        // a Lumin Marking is named after its place: one kind all the same. And a Bloom Branch, marked once, is never the
        // Bloom that can't be: Whisperwake Isles' list has both as "Bloom"
        let name = match (item["display_name"].as_str().or_else(|| s["display_name"].as_str()), s["display_type_label"].as_str()) {
            (_, Some("Lumin Marking")) => "Lumin Marking",
            _ if s["item_id"] == "current-poi-10406" => "Bloom Branches",
            (Some(n), _) if !n.trim().is_empty() => n.trim(),
            _ => "Other",
        };
        let name = &name.replace(crate::live::unseen, "");
        let id = format!("{layer}|{name}");
        let kind = *kind_at.entry(id.clone()).or_insert_with(|| { kinds.push(Kind { id, name: name.to_string(), layer: layer.to_string() }); kinds.len() - 1 });
        let respawn = s["respawn_seconds"].as_u64().or_else(|| item["respawn_seconds"].as_u64()).filter(|n| *n > 0).and_then(|n| u32::try_from(n).ok())
            // an event's chests: new ones each day (the game's event_chest_refresh_data), in some of their places
            .or_else(|| s["item_id"].as_str().is_some_and(|i| i.starts_with("event_chest:")).then_some(24 * 60 * 60));
        let check = check_id(s, respawn, sanctums);
        // (the site's 60 s for a plant are no time of its own: `comes_again`)
        let own = respawn.filter(|_| s["respawn_config_kind"] != "spawn_type_default");
        let respawn = match s["return_rule"].as_str().or_else(|| item["return_rule"].as_str()) {
            Some("daily") => Some(DAILY),
            Some("weekly") => Some(WEEKLY),
            Some("plain_spawn") => own.or(Some(PLAIN)),
            Some("puzzle") => own.or(Some(UNSURE)),
            _ if check.is_none() && comes_again(s, layer) => own.or(Some(UNSURE)),
            _ => respawn,
        };
        let key = format!("{}@{}", s["item_id"].as_str().unwrap_or(""), s["coordinate_key"].as_str().map_or_else(|| format!("{x:.5},{y:.5}"), str::to_string));
        pins.push(Pin { x: (x * w) as f32, y: (y * h) as f32, layer: layer.to_string(), icon: n, kind, key, respawn, check, height: s["height_y"].as_f64().map(|h| h as f32), badge, rematch: rematch(s), when: when(s) });
    }
    (pins, icons, kinds)
}

fn pixmap(path: &Path) -> Option<tiny_skia::Pixmap> {
    tiny_skia::Pixmap::load_png(path).ok()
}

/// A floor from its folder, with its picture and what finds the player on it.
fn open(home: &Path, region: &'static Region) -> Result<World, String> {
    std::thread::scope(|s| {
        let seen = s.spawn(|| picture_of(home, region));
        let mut world = pins_of(home, region)?;
        (world.art, world.small, world.half) = seen.join().map_err(|_| "the kept map can't be read")??;
        Ok(world)
    })
}

type Picture = (Arc<Mat>, crate::place::Small, Option<(Mat, crate::place::Small)>);

/// A map's picture and what finds the player on it.
fn picture_of(home: &Path, region: &Region) -> Result<Picture, String> {
    let size = image::image_dimensions(home.join("art.png")).map_err(|e| format!("the kept map can't be read: {e}"))?;
    // (what was kept shrunk needs nothing of the picture itself: made ready while that is read)
    let kept = |name: &str, (w, h): (u32, u32)| read_bgr(&home.join(name), ((w / 4).max(1), (h / 4).max(1)), png_stamp(home)?).map(|s| crate::place::Small::of(&s));
    std::thread::scope(|s| {
        let near = s.spawn(|| kept("small.bgr", size));
        let far = region.far.map(|_| s.spawn(|| kept("small-far.bgr", (size.0 / 2, size.1 / 2))));
        let art = art_of(home, region.scene, size)?;
        let half = far.is_some().then(|| halved(&art));
        let (near, far) = (near.join().ok().flatten(), far.and_then(|f| f.join().ok().flatten()));
        Ok(match (near, half, far) {
            (Some(near), Some(half), Some(far)) => (art, near, Some((half, far))),
            (Some(near), None, _) => (art, near, None),
            _ => {
                let (small, half) = finders(home, region, &art);
                (art, small, half)
            }
        })
    })
}

/// What a whole-map search uses of a world's art, small (place.rs): the art shrunk for it is kept beside it, for the
/// art.png it was made from. Shrinking it took 200 to 300 ms of every load.
fn finders(home: &Path, region: &Region, art: &Mat) -> (crate::place::Small, Option<(Mat, crate::place::Small)>) {
    use crate::place::Small;
    let from = png_stamp(home);
    let small = |name: &str, art: &Mat| {
        let file = home.join(name);
        let size = ((art.w / 4).max(1) as u32, (art.h / 4).max(1) as u32);
        if let Some(s) = from.and_then(|f| read_bgr(&file, size, f)) {
            return Small::of(&s);
        }
        let s = Small::shrunk(art);
        if let Some(f) = from {
            let _ = whole(&file, &bgr_bytes(&s, f));
        }
        Small::of(&s)
    };
    std::thread::scope(|s| {
        let far = region.far.map(|_| s.spawn(|| { let half = halved(art); let f = small("small-far.bgr", &half); (half, f) }));
        (small("small.bgr", art), far.and_then(|h| h.join().ok()))
    })
}

/// The size and time of a map's art.png: what is made from it and kept is good for that one only.
pub fn png_stamp(home: &Path) -> Option<(u64, u64)> {
    let m = std::fs::metadata(home.join("art.png")).ok()?;
    Some((m.len(), m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis() as u64)))
}

/// A world's pins, kinds and icons, without its picture.
fn pins_of(home: &Path, region: &'static Region) -> Result<World, String> {
    let kept: Value = serde_json::from_slice(&std::fs::read(home.join("pins.json")).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    let text = |v: &Value| v.as_str().map(str::to_string);
    let kinds: Vec<Kind> = kept["kinds"].as_array().into_iter().flatten().filter_map(|k| Some(Kind { id: text(&k[0])?, name: text(&k[1])?, layer: text(&k[2])? })).collect();
    let mut pins: Vec<Pin> = kept["pins"].as_array().into_iter().flatten().filter_map(|p| {
        Some(Pin { x: p[0].as_f64()? as f32, y: p[1].as_f64()? as f32, layer: text(&p[2])?, icon: p[3].as_u64()? as usize,
            kind: p[4].as_u64().map(|k| k as usize).filter(|k| *k < kinds.len())?, key: text(&p[5])?, respawn: p[6].as_u64().map(|s| s as u32), check: text(&p[7]), height: p[8].as_f64().map(|h| h as f32), badge: p[9].as_u64().map(|b| b as usize), rematch: p[10].as_u64().map_or(0, |r| r as u8), when: serde_json::from_value(p[11].clone()).unwrap_or_default() })
    }).collect();
    let turns = there(&mut pins, chrono::Utc::now().timestamp());
    let links = serde_json::from_value(kept["links"].clone()).unwrap_or_default();
    crate::sync::were(serde_json::from_value(kept["olds"].clone()).unwrap_or_default());
    // (eight at a time: Breezy Plains has 256)
    let names: Vec<Option<&str>> = kept["icons"].as_array().into_iter().flatten().map(Value::as_str).collect();
    let icons = std::thread::scope(|s| {
        let runs: Vec<_> = names.chunks(names.len().div_ceil(8).max(1)).map(|part| s.spawn(move || part.iter().map(|i| pixmap(&home.join("icons").join(format!("{}.png", (*i)?)))).collect::<Vec<_>>())).collect();
        runs.into_iter().flat_map(|h| h.join().unwrap_or_default()).collect()
    });
    let art = Arc::new(Mat { w: 0, h: 0, c: 3, data: vec![] });
    Ok(World { region, number: numbered(), sorted: Default::default(), half: None, art, small: crate::place::Small::of(&Mat { w: 4, h: 4, c: 3, data: vec![0; 48] }), pins, icons, kinds, links, floors: vec![], outline: vec![], within: None, beside: vec![], said: HashMap::new(), twins: HashMap::new(), turns, things: Default::default() })
}

/// The `art.png` kept in `home`, `size` big, as place.rs reads art. Decoding the PNG takes seconds (Whisperwake's about
/// 4 s), so its pixels are kept beside it once (`art.bgr`, valid while art.png's size and time are those it was made
/// from): a world's map then loads in a fraction of a second each time the player goes there.
pub fn art_of(home: &Path, scene: i64, (w, h): (u32, u32)) -> Result<Arc<Mat>, String> {
    let made_from = png_stamp(home);
    let cache = home.join("art.bgr");
    if let Some(from) = made_from
        && let Some(art) = read_bgr(&cache, (w, h), from)
    {
        return Ok(Arc::new(art));
    }
    let layout = Layout { scene, number: scene, kind: "island".into(), image: "art.png".into(), image_size: vec![i64::from(w), i64::from(h)], ..Default::default() };
    let db = LayoutDb { layouts: vec![layout.clone()], root: PathBuf::from(home), ..Default::default() };
    let arts = MapArtCache::new(Arc::new(db));
    let art = arts.get(&layout, 0).ok_or("the kept map can't be read")?.bgr();
    if let Some(from) = made_from {
        // a copy that can't be kept costs only the next load's time
        let _ = whole(&cache, &bgr_bytes(&art, from));
    }
    Ok(art)
}

/// Every kept world's and floor's pixels made ready (art.bgr) once, on a thread of its own when the plug-in starts, so
/// that even the first trip to a world after a site update doesn't wait seconds for its map.
pub fn warm(data: &Path) {
    let _one = READYING.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    for (home, r, top) in homes(data) {
        if let Some(art) = art_kept(&home, r) {
            if !home.join("small.bgr").is_file() {
                let _ = finders(&home, r, &art);
            }
            if top {
                let _ = crate::fullmap::Keys::load_or_make(&home, Some(&art));
            }
        }
    }
}

/// What is made from the maps' pictures is written by one at a time.
static READYING: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// The folder of every map kept, a world's own (true) and its floors'.
fn homes(data: &Path) -> Vec<(PathBuf, &'static Region, bool)> {
    REGIONS.iter().flat_map(|r| {
        let home = data.join("maps").join(r.id);
        let floors: Vec<_> = std::fs::read_dir(home.join("floors")).into_iter().flatten().flatten().map(|e| (e.path(), r, false)).collect();
        std::iter::once((home, r, true)).chain(floors)
    }).filter(|h| h.0.join("art.png").is_file()).collect()
}

fn art_kept(home: &Path, r: &Region) -> Option<Arc<Mat>> {
    art_of(home, r.scene, image::image_dimensions(home.join("art.png")).ok()?).ok()
}

/// Every world with its caves fetched from the site and made ready again, whatever is kept of them (a map that can't
/// be had stays as it was): how many maps there are now, and what could not be had. `at_most` maps are made ready side
/// by side.
pub fn build(data: &Path, at_most: usize, said: &(dyn Fn(String) + Sync)) -> (usize, Vec<String>) {
    said("Checking for maps".into());
    let regions: Vec<&'static Region> = REGIONS.iter().collect();
    let mut lacks: Vec<String> = at_once(&regions, regions.len(), |r| match renew(data, r, true, true, &|s| said(s)) {
        Ok((_, _, lacks)) => lacks,
        Err(why) => vec![format!("{}: {why}", r.name)],
    }, |_| {}).into_iter().flatten().collect();
    let _one = READYING.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    // (the worlds first: theirs take the longest)
    let mut homes = homes(data);
    homes.sort_by_key(|h| !h.2);
    said(format!("Preparing the maps (0 of {})", homes.len()));
    let made = at_once(&homes, at_most.max(1), |(home, r, top)| {
        let Some(art) = art_kept(home, r) else { return false };
        // (a floor has no farther look: `far` is its world's)
        let _ = if *top { finders(home, r, &art) } else { finders(home, &Region { far: None, ..**r }, &art) };
        if *top {
            crate::fullmap::ready(home, &art);
        }
        true
    }, |n| said(format!("Preparing the maps ({n} of {})", homes.len())));
    lacks.extend(homes.iter().zip(&made).filter(|(_, ok)| !**ok).map(|((_, r, _), _)| format!("{}: a map can't be read", r.name)));
    (made.iter().filter(|ok| **ok).count(), lacks)
}

/// `art.bgr`: "OWBGR1", width, height, channels (u32 LE), the PNG's size and modified time (ms, u64 LE), the pixels.
const BGR_MAGIC: &[u8; 6] = b"OWBGR1";

fn bgr_bytes(art: &Mat, (len, ms): (u64, u64)) -> Vec<u8> {
    let mut out = Vec::with_capacity(34 + art.data.len());
    out.extend_from_slice(BGR_MAGIC);
    for v in [art.w as u32, art.h as u32, art.c as u32] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(&ms.to_le_bytes());
    out.extend_from_slice(&art.data);
    out
}

fn read_bgr(file: &Path, (w, h): (u32, u32), from: (u64, u64)) -> Option<Mat> {
    use std::io::Read;
    let mut open = std::fs::File::open(file).ok()?;
    let long = open.metadata().ok()?.len();
    let mut bytes = [0u8; 34];
    open.read_exact(&mut bytes).ok()?;
    let u32_at = |i: usize| bytes.get(i..i + 4).map(|b| u32::from_le_bytes(b.try_into().unwrap()));
    let u64_at = |i: usize| bytes.get(i..i + 8).map(|b| u64::from_le_bytes(b.try_into().unwrap()));
    if bytes.get(..6)? != BGR_MAGIC || (u32_at(6)?, u32_at(10)?) != (w, h) || (u64_at(18)?, u64_at(26)?) != from {
        return None;
    }
    let c = u32_at(14)? as usize;
    let much = w as usize * h as usize * c;
    if long != 34 + much as u64 {
        return None;
    }
    let mut data = Vec::with_capacity(much);
    open.read_to_end(&mut data).ok()?;
    (data.len() == much).then_some(Mat { w: w as usize, h: h as usize, c, data })
}

#[cfg(test)]
mod load_times {
    use super::*;
    /// By hand (`OW_DATA`, an empty folder; `OW_WORLD`): how long the first visit to a world takes until its map can
    /// show, and until its caves are there too; its picture as kept is the one its file holds.
    #[test]
    #[ignore]
    fn what_a_first_visit_costs() {
        let data = PathBuf::from(std::env::var("OW_DATA").unwrap());
        let r = &REGIONS[std::env::var("OW_WORLD").map_or(0, |s| s.parse().unwrap())];
        let t = std::time::Instant::now();
        let w = load_first(&data, r, &|s| println!("    {:5} ms {s}", t.elapsed().as_millis())).unwrap();
        println!("  {}: its map in {} ms, {} pins, {} without a picture, {} floors", r.name, t.elapsed().as_millis(), w.pins.len(), w.icons.iter().filter(|i| i.is_none()).count(), w.floors.len());
        let new = renewed(&data, r);
        let w2 = kept(&data, r).unwrap();
        println!("  and its caves in {} ms ({new}): {} floors, {} without a picture", t.elapsed().as_millis(), w2.floors.len(), w2.floors.iter().flat_map(|f| &f.icons).filter(|i| i.is_none()).count());
        let png = image::open(data.join("maps").join(r.id).join("art.png")).unwrap().to_rgb8();
        assert!(png.pixels().zip(w2.art.data.chunks_exact(3)).all(|(p, a)| p.0 == [a[2], a[1], a[0]]), "the pixels kept are the file's");
    }

    /// By hand (`OW_DATA`): how long each step of loading a world takes.
    #[test]
    #[ignore]
    fn what_a_load_costs() {
        let data = PathBuf::from(std::env::var("OW_DATA").unwrap());
        for round in 0..2 {
            for r in &REGIONS {
                let home = data.join("maps").join(r.id);
                let mut t = std::time::Instant::now();
                let mut lap = |what: &str| { print!("{what} {} | ", t.elapsed().as_millis()); t = std::time::Instant::now(); };
                print!("{round} {}: ", r.name);
                let index = get("data/map_site_data.json", 20_000_000).and_then(|b| serde_json::from_slice::<Value>(&b).map_err(|e| e.to_string()));
                lap("index");
                let game = live_spots(&data);
                lap("game");
                let _ = index.clone().and_then(|i| fetch(&i, &home, r, game.as_ref(), false, &|_| {}));
                lap("fetch");
                let _ = make_pins(&home, r, game.as_ref(), true, false, &|_| {});
                lap("make_pins");
                let w = load(&data, r, &|_| {}).unwrap();
                lap("(load in all)");
                let w2 = kept(&data, r).unwrap();
                lap("(kept)");
                assert_eq!((w.pins.len(), w.floors.len(), w.said.len(), w.links.len()), (w2.pins.len(), w2.floors.len(), w2.said.len(), w2.links.len()));
                let w3 = kept_pins(&data, r).unwrap();
                lap("(kept pins)");
                assert_eq!(w.pins.len(), w3.pins.len());
                let (iw, ih) = image::image_dimensions(home.join("art.png")).unwrap();
                let art = art_of(&home, r.scene, (iw, ih)).unwrap();
                lap("art");
                let _ = finders(&home, r, &art);
                lap("finders");
                let _ = pins_of(&home, r).unwrap();
                lap("pins");
                let k = crate::fullmap::Keys::load_or_make(&home, Some(&art));
                let k = k.unwrap();
                lap("keys");
                drop(game);
                println!("{} floors {}", w.floors.len(), k.size.0);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pins_have_the_installed_games_icons() {
        let home = std::env::temp_dir().join(format!("ow-icons-{}", std::process::id()));
        std::fs::create_dir_all(&home).unwrap();
        for (name, size) in [("plant", 11), ("elite", 12)] {
            tiny_skia::Pixmap::new(size, size).unwrap().save_png(home.join(format!("{name}.png"))).unwrap();
        }
        let game = serde_json::json!({"icons": {"marks": {"13": "elite", "20": "not kept"}, "collect": {"77": "plant"}}});
        let world = |keys: &[&str]| {
            let pins = keys.iter().map(|k| Pin { x: 1.0, y: 1.0, layer: "items".into(), icon: 0, kind: 0, key: (*k).into(), respawn: None, check: None, height: None, badge: None, rematch: 0, when: vec![] }).collect();
            let mut w = World::of(&REGIONS[0], pins, vec![Kind { id: "items|A".into(), name: "A".into(), layer: "items".into() }]);
            w.icons = vec![tiny_skia::Pixmap::new(5, 5), tiny_skia::Pixmap::new(7, 7)];
            w
        };
        let sizes = |w: &World| w.pins.iter().map(|p| w.icons[p.icon].as_ref().unwrap().width()).collect::<Vec<_>>();
        let mut w = world(&["current-poi-13@A", "current-poi-20@A", "collect:77@A", "77@B", "78@A", "source:wild_hiding_spot@A", "dig@1.0_1.0"]);
        w.pins[6].icon = 1;
        game_icons(&mut w, &game, &home, None);
        // (one that isn't kept, or that the game names none for, has the site's still)
        assert_eq!(sizes(&w), [12, 5, 11, 11, 5, 7, 7]);
        // a floor without a dig spot of its own: its world's
        let mut floor = world(&["source:wild_hiding_spot@A"]);
        game_icons(&mut floor, &game, &home, Some(&w));
        assert_eq!(sizes(&floor), [7]);
        std::fs::remove_dir_all(&home).unwrap();
    }

    /// Which step the game's map is at: at every one of its own zooms, halfway between two the one it came from, and all the way out only
    /// there.
    #[test]
    fn the_step_of_the_games_zoom() {
        let (idyll, astra) = (&REGIONS[0], &REGIONS[2]);
        let step = |r: &Region, scale: f64, came| r.step(scale * r.wheel_zooms().most / if r.id == "astra" { 3.5 } else { 4.0 }, came);
        for came in [None, Some(1), Some(2), Some(3), Some(4)] {
            assert_eq!([4.0, 3.51, 3.03, 2.55, 2.07, 1.59, 1.11].map(|s| step(idyll, s, came)), [1, 1, 2, 2, 3, 3, 4]);
            assert_eq!([3.5, 2.6, 1.9, 1.4, 1.0, 0.65].map(|s| step(astra, s, came)), [1, 1, 1, 1, 2, 2]);
            // (as read off a 4K picture: art px a pixel of it. The last three are the owner's by the stick: a little past halfway to the
            // next step, and a hundredth short of all the way out)
            assert_eq!([0.3125, 0.356, 0.3704, 0.4135, 0.463, 0.888, 1.1265, 0.3792, 1.1127, 1.1121].map(|by| idyll.step(1.0 / (by * 2.0), came)), [1, 1, 1, 2, 2, 3, 4, 1, 3, 3]);
            assert_eq!([1.115, 1.12, 1.2].map(|s| step(idyll, s, came)), [3; 3], "not all the way out yet");
        }
        // (halfway: from the closer one, from the further, and from one beyond either)
        let halfway = [(3.51f64 * 3.03).sqrt(), (2.55f64 * 2.07).sqrt()];
        assert_eq!([Some(1), Some(2), Some(4), None].map(|came| halfway.map(|s| step(idyll, s, came))), [[1, 2], [2, 2], [2, 3], [1, 2]]);
        assert_eq!([Some(3), Some(4)].map(|came| step(idyll, halfway[1], came)), [3, 3]);
        assert_eq!([None, Some(1), Some(2)].map(|came| step(astra, 1.4f64.sqrt(), came)), [1, 1, 2]);
        // (and it stays for a twentieth of the way between the two either side)
        let on = |share: f64| 3.51 * (3.03f64 / 3.51).powf(0.5 + share);
        assert_eq!([-0.06, -0.045, 0.045, 0.06].map(|s| [step(idyll, on(s), Some(1)), step(idyll, on(s), Some(2))]), [[1, 1], [1, 2], [1, 2], [2, 2]]);
    }

    /// Which of its marks the game's map has at which step.
    #[test]
    fn the_games_marks_by_the_step_of_its_zoom() {
        let of = |key: &str, layer: &str, badge| {
            let p = Pin { x: 0.0, y: 0.0, layer: layer.into(), icon: 0, kind: 0, key: key.into(), respawn: None, check: None, height: None, badge, rematch: 0, when: vec![] };
            // (what the looks go by, read off the key once, says the same)
            let sort = Sort::of(&p);
            assert_eq!([1, 2, 3, 4].map(|s| s >= sort.gone), [1, 2, 3, 4].map(|s| p.shown_at(s) == Some(false)), "{key}");
            assert_eq!((sort.marked, sort.mark, sort.always, sort.kind), (p.marked(), p.marked() || p.boss(), p.always_shown(), p.kind), "{key}");
            ([1, 2, 3, 4].map(|s| p.shown_at(s)), p.always_shown())
        };
        let (yes, no) = (Some(true), Some(false));
        assert_eq!(of("chest:treasure@a", "chests", None), ([yes, no, no, no], false));
        assert_eq!(of("current-poi-10505@a", "items", None), ([yes, no, no, no], false));
        assert_eq!(of("current-poi-10600@a", "items", None), ([yes, yes, no, no], false));
        assert_eq!(of("current-poi-10305@a", "items", None), ([yes, yes, yes, no], false));
        assert_eq!(of("current-poi-10406@a", "teleports", None), ([yes; 4], true));
        assert_eq!(of("current-poi-121@a", "items", None), ([yes; 4], false));
        assert_eq!(of("current-poi-10400@a", "items", None), ([no; 4], false));
        assert_eq!(of("current-field-boss-lumin-rewards@a", "items", None), ([yes, yes, None, no], false));
        assert_eq!(of("aniimo:1:special:alpha@a", "aniimo", Some(1)), ([yes, yes, None, no], false));
        // not known: the pictures alone say
        assert_eq!(of("current-poi-1040@a", "items", None), ([None; 4], false));
        assert_eq!(of("source:hollow_stump@a", "items", None), ([None; 4], false));
    }

    /// A hiding spot and its dig spot: one find, whichever of the two was marked, and by whom.
    #[test]
    fn a_hiding_spot_and_its_dig_spot_are_one_find() {
        let m = REGIONS[0].metre as f32;
        let pin = |x: f32, key: &str| Pin { x, y: 1.0, layer: "items".into(), icon: 0, kind: 0, key: key.into(), respawn: Some(NEVER), check: Some(format!("pin:{key}")), height: None, badge: None, rematch: 0, when: vec![] };
        let mut w = World::of(&REGIONS[0], vec![pin(10.0, "source:wild_hiding_spot@A"), pin(10.0 + 0.4 * m, "dig@A"), pin(90.0, "dig@B"), pin(200.0, "source:wild_hiding_spot@C")],
            vec![Kind { id: "items|A".into(), name: "A".into(), layer: "items".into() }]);
        pair_digs(&mut w);
        assert_eq!(w.twins, HashMap::from([(0, 1), (1, 0)]));
        let file = std::env::temp_dir().join(format!("ow-twins-{}.json", std::process::id()));
        let mut route = crate::route::Route::new(crate::route::Done::open(file.clone()));
        let marked = |r: &crate::route::Route| (0..4).map(|i| r.is_marked(&w, i)).collect::<Vec<_>>();
        route.mark(&w, 0, true);
        assert_eq!(marked(&route), [true, true, false, false]);
        assert_eq!(route.done_in(&w).len(), 2);
        route.mark(&w, 1, false);
        assert_eq!(marked(&route), [false; 4]);
        // the checklist has one of the two only: both are done; a pickup names both, each goes there once
        route.done.site.test_state("me", &["pin:dig@A"]);
        assert_eq!(marked(&route), [true, true, false, false]);
        route.done.site.test_state("me", &[]);
        route.done.site.test_changes();
        route.mark_all(&w, &[1, 0], true);
        assert_eq!(route.done.site.test_changes()[0].0.len(), 2);
        let _ = std::fs::remove_file(file);
    }

    #[test]
    fn a_picture_is_resized_as_the_library_does() {
        let a = image::RgbaImage::from_fn(613, 401, |x, y| image::Rgba([(x * 7 % 256) as u8, (y * 5 % 256) as u8, ((x * y) % 256) as u8, 255]));
        for (w, h) in [(420, 275), (613, 200), (900, 700)] {
            let (ours, theirs) = (resized(&a, w, h), image::imageops::resize(&a, w, h, image::imageops::FilterType::Triangle));
            assert!(ours.as_raw().iter().zip(theirs.as_raw()).all(|(a, b)| a.abs_diff(*b) <= 1), "{w} x {h}");
        }
    }

    #[test]
    fn what_is_done_side_by_side_comes_in_its_order() {
        let mut told = vec![];
        let got = at_once(&(0..100).collect::<Vec<u32>>(), 7, |n| n * 2, |n| told.push(n));
        assert_eq!(got, (0..100).map(|n| n * 2).collect::<Vec<_>>());
        assert_eq!(told, (1..=100).collect::<Vec<_>>());
        assert!(at_once(&[] as &[u32], 7, |n| *n, |_| {}).is_empty());
    }

    /// The map the game shows Breezy Plains and Whisperwake Isles on ends at the same places on each one's art; a world
    /// with a map of its own has no such ends.
    #[test]
    fn the_games_map_ends_on_each_worlds_art() {
        assert_eq!(REGIONS[1].map_ends(), Some((-3584.0, -3584.0, 5632.0, 5632.0)), "as recorded on Whisperwake Isles' art");
        assert_eq!(REGIONS[0].map_ends(), Some((-96.0, 0.0, 9120.0, 9216.0)));
        assert_eq!(REGIONS[2].map_ends(), None);
        // and each map's own zooms: fifteen notches from the smallest to the largest
        assert!(REGIONS[0].wheel_zooms() == crate::tracker::IDYLL && REGIONS[1].wheel_zooms() == crate::tracker::IDYLL && REGIONS[2].wheel_zooms() != crate::tracker::IDYLL);
        for r in &REGIONS {
            let z = r.wheel_zooms();
            assert!((z.notch.powi(15) / (z.most / z.least) - 1.0).abs() < 0.006, "{}", r.id);
        }
    }

    /// Breezy Plains and Whisperwake Isles are one map in the game: the same place is 3488 px further left and 3584 px
    /// further up on Whisperwake's art than on Breezy Plains', and Astra has a map of its own.
    #[test]
    fn the_two_worlds_of_one_map_lie_beside_each_other() {
        let (plains, isles, astra) = (&REGIONS[0], &REGIONS[1], &REGIONS[2]);
        assert_eq!(plains.beside(isles), Some((-3488.0, -3584.0)));
        assert_eq!(isles.beside(plains), Some((3488.0, 3584.0)));
        assert!(plains.beside(astra).is_none() && astra.beside(plains).is_none() && plains.beside(plains).is_none());
        // a place the game writes (its shared metres) is the same pixel either way
        let place = (1011.0, -1588.0);
        let on_isles = isles.to_art((place.0 - SHARED.0, place.1 - SHARED.1));
        let on_plains = plains.to_art(place);
        let lies = plains.beside(isles).unwrap();
        assert!((on_plains.0 + lies.0 - on_isles.0).abs() < 1e-9 && (on_plains.1 + lies.1 - on_isles.1).abs() < 1e-9);
    }

    /// By hand (`OW_DATA`): each world's Journal pins with the site's list as it is now: how many are the site's own
    /// pin, how many were made here beside it, and how many places have more than one.
    #[test]
    #[ignore]
    fn journal_pins_beside_the_sites() {
        let data = PathBuf::from(std::env::var("OW_DATA").unwrap());
        for r in &REGIONS {
            let w = load(&data, r, &|_| {}).unwrap();
            let journal: Vec<&Pin> = w.pins.iter().filter(|p| w.kinds[p.kind].name.starts_with("Journal: ")).collect();
            let of_site = journal.iter().filter(|p| w.icons.get(p.icon).is_some_and(Option::is_some) && p.check.as_ref().is_some_and(|c| c.contains(":journal_")) && p.key.starts_with("journal@")).count();
            let unmatched_site = journal.iter().filter(|p| !p.key.starts_with("journal@")).count();
            let mut places: HashMap<(i32, i32, usize), usize> = HashMap::new();
            for p in &journal {
                *places.entry((p.x.round() as i32, p.y.round() as i32, p.kind)).or_default() += 1;
            }
            println!("{}: {} Journal pins, {of_site} with the site's id, {unmatched_site} of the site's that no row here matched, {} places with more than one of a kind", r.name, journal.len(), places.values().filter(|n| **n > 1).count());
        }
    }

    /// The site's names come from the game's texts, which hold letters nobody sees: one kind with them or without, and
    /// the pin's own key as the site has it.
    #[test]
    fn a_name_is_one_kind_with_or_without_letters_nobody_sees() {
        let spawn = |name: &str, x: f64| serde_json::json!({ "item_id": "branch", "display_name": name, "layer_id": "items", "coordinate_key": format!("K{x}"), "icon": "a.png", "normalized": { "x": x, "y": 0.5 } });
        let data = serde_json::json!({ "items": [], "spawns": [spawn("Coral Branch", 0.1), spawn("Coral\u{2060} Bra\u{200b}nch", 0.2)] });
        let (pins, _, kinds) = take_pins(&data, 100.0, 100.0, &HashSet::new());
        assert_eq!((kinds.len(), &*kinds[0].name, &*kinds[0].id), (1, "Coral Branch", "items|Coral Branch"));
        assert_eq!((pins[0].key.as_str(), pins[1].key.as_str()), ("branch@K0.1", "branch@K0.2"));
    }

    /// A shop is always there, and a Bloom: not on the checklist, and one marked before isn't done; who is challenged
    /// once is, and a Bloom Branch.
    #[test]
    fn a_shop_is_never_done() {
        let spawn = |item: &str, name: &str, x: f64| serde_json::json!({ "item_id": item, "display_name": name, "marker_type": "misc", "layer_id": "misc", "map_id": "astra", "scene_id": "501",
            "coordinate_key": format!("K{x}"), "icon": "a.png", "normalized": { "x": x, "y": 0.5 } });
        let data = serde_json::json!({ "items": [], "spawns": [spawn("current-poi-16", "Super Claw", 0.1), spawn("current-poi-35", "Pawprint Shop", 0.2), spawn("current-poi-35", "Take a selfie!", 0.3), spawn("current-poi-10510", "Sarah", 0.4), spawn("current-poi-10410", "Bloom", 0.5), spawn("current-poi-10406", "Bloom", 0.6)] });
        let (pins, _, kinds) = take_pins(&data, 100.0, 100.0, &HashSet::new());
        assert_eq!(pins.iter().map(Pin::stays).collect::<Vec<_>>(), [true, true, false, false, true, false]);
        assert_eq!((&*kinds[pins[4].kind].name, &*kinds[pins[5].kind].name), ("Bloom", "Bloom Branches"));
        let w = World::of(&REGIONS[2], pins, kinds);
        // (travelled to: the Bloom Branch there, and neither the Bloom nor one a street away)
        let near = |i: usize, m: f64| (f64::from(w.pins[i].x) + m * w.region.metre, f64::from(w.pins[i].y));
        assert_eq!((branch_at(&w, near(5, 0.9)), branch_at(&w, near(5, 2.5)), branch_at(&w, near(1, 0.0))), (Some(5), None, None));
        let went = |from: f64, now: f64| travelled(&w, near(5, 0.0), near(5, from), near(5, now));
        assert_eq!((went(165.0, 3.5), went(165.0, 29.0), went(29.0, 29.0), went(5.0, 5.0)), (Some(5), None, None, None), "travelled there; only chosen on the map, twice; standing by it all along");
        let dir = std::env::temp_dir().join(format!("overworld-shop-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("done.json"), format!(r#"{{"astra":{{"{}":1798007347,"{}":1798007347}}}}"#, w.pins[0].key, w.pins[3].key)).unwrap();
        let mut route = crate::route::Route::new(crate::route::Done::open(dir.join("done.json")));
        assert!(!route.is_marked(&w, 0) && route.is_marked(&w, 3));
        route.mark(&w, 1, true);
        route.mark(&w, 2, true);
        assert!(!route.is_marked(&w, 1) && route.is_marked(&w, 2));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// By hand (`OW_DATA`): every Bloom Branch of the game's own map marks is found where the game's map writes it, in
    /// whole metres.
    #[test]
    #[ignore]
    fn every_bloom_branch_is_where_the_map_writes_it() {
        let data = PathBuf::from(std::env::var("OW_DATA").unwrap());
        let game: Value = std::fs::read_dir(data.join("maps")).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with("game-")).find_map(|e| serde_json::from_slice(&std::fs::read(e.path()).ok()?).ok()).unwrap();
        for r in &REGIONS[..2] {
            let w = load(&data, r, &|_| {}).unwrap();
            let (mut all, mut found) = (0, HashSet::new());
            for t in game["scenes"][r.scene.to_string()]["things"].as_array().unwrap().iter().filter(|t| t[2] == 10406) {
                let (x, z) = (t[3].as_f64().unwrap().round(), t[4].as_f64().unwrap().round());
                all += 1;
                match branch_at(&w, r.to_art((x, z))) {
                    Some(i) => { found.insert(i); }
                    None => println!("  none at {x}, {z}: {}", t[6]),
                }
            }
            println!("{}: {all} Bloom Branches, {} found, {} pins of them", r.name, found.len(), w.pins.iter().filter(|p| w.kinds[p.kind].name == "Bloom Branches").count());
        }
    }

    /// Who can be fought again is told from the site's list; kept on the map by the setting, they can't be marked, and
    /// what was marked before counts again once it lets them.
    #[test]
    fn a_pathfinder_with_a_rematch_can_stay() {
        let spawn = |item: &str, fights: &str, x: f64| serde_json::json!({ "item_id": item, "display_name": "Pathfinder", "marker_type": "misc", "layer_id": "misc", "map_id": "astra", "scene_id": "501",
            "coordinate_key": format!("K{x}"), "icon": "a.png", "normalized": { "x": x, "y": 0.5 }, "detail_rows": [{ "label": "Fights here", "value": fights }] });
        let twice = "2 (first fight + re-challenge)";
        let data = serde_json::json!({ "items": [], "spawns": [spawn("current-poi-10510", "1", 0.1), spawn("current-poi-10510", twice, 0.2), spawn("current-poi-10511", twice, 0.3), spawn("current-poi-10512", twice, 0.4)] });
        let (pins, _, kinds) = take_pins(&data, 100.0, 100.0, &HashSet::new());
        assert_eq!(pins.iter().map(|p| p.rematch).collect::<Vec<_>>(), [0, 1, 2, 1]);
        let w = World::of(&REGIONS[2], pins, kinds);
        let dir = std::env::temp_dir().join(format!("overworld-rematch-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut route = crate::route::Route::new(crate::route::Done::open(dir.join("done.json")));
        let marked = |r: &crate::route::Route| (0..4).map(|i| r.is_marked(&w, i)).collect::<Vec<_>>();
        route.mark(&w, 2, true);
        for (rematches, can) in [("none", [true; 4]), ("endless", [true, true, false, true]), ("all", [true, false, false, false])] {
            let s = crate::settings::Settings { rematches: rematches.into(), ..Default::default() };
            route.rematches(s.rematches_from());
            assert_eq!(w.pins.iter().map(|p| s.markable(p)).collect::<Vec<_>>(), can);
            assert_eq!(marked(&route), [false, false, can[2], false], "{rematches}");
        }
        route.mark_all(&w, &[0, 1], true);
        assert_eq!(marked(&route), [true, false, false, false], "one kept on the map isn't marked");
        route.rematches(u8::MAX);
        assert_eq!(marked(&route), [true, false, true, false]);
        route.mark_all(&w, &[1, 3], true);
        route.undo();
        assert_eq!(marked(&route), [true, false, true, false], "several at once are taken back at once");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// By hand (`OW_DATA`): Astra's shops and which of the game's icons each has.
    #[test]
    #[ignore]
    fn astras_shops() {
        let t = std::time::Instant::now();
        let data = PathBuf::from(std::env::var("OW_DATA").unwrap());
        let w = load(&data, &REGIONS[2], &|_| {}).unwrap();
        println!("loaded in {:.1} s", t.elapsed().as_secs_f64());
        let game = live_spots(&data).unwrap();
        for r in game["scenes"]["501"]["shops"].as_array().unwrap() {
            let (x, y) = w.region.to_art((r[0].as_f64().unwrap(), r[1].as_f64().unwrap()));
            println!("{} -> pin {:?}", r[2], w.pins.iter().find(|p| p.stays() && (f64::from(p.x) - x).hypot(f64::from(p.y) - y) < w.region.metre).map(|p| (p.icon, p.x, p.y)));
        }
        println!("{} that stay", w.pins.iter().filter(|p| p.stays()).count());
    }

    /// By hand (`OW_DATA`, `OW_OUT`: a picture's path): every Alpha's and every Omega's pin, in rows of ten.
    #[test]
    #[ignore]
    fn the_alphas_and_omegas_icons() {
        let data = PathBuf::from(std::env::var("OW_DATA").unwrap());
        let mut sheet = tiny_skia::Pixmap::new(1000, 400).unwrap();
        sheet.fill(tiny_skia::Color::from_rgba8(150, 140, 110, 255));
        let mut n = 0;
        for r in &REGIONS {
            let w = load(&data, r, &|_| {}).unwrap();
            let (alphas, omegas): (Vec<&Pin>, Vec<&Pin>) = w.pins.iter().filter(|p| p.boss() || p.field_boss()).partition(|p| !p.key.contains(":special:omega@") && !w.pins.iter().any(|q| q.key.starts_with("current-poi-10304@") && q.icon == p.icon));
            println!("{}: {} pins of Alphas, {} of Omegas, their rewards too", r.name, alphas.len(), omegas.len());
            for p in alphas.iter().filter(|p| p.boss()).chain(&omegas) {
                sheet.draw_pixmap(n % 10 * 100, n / 10 * 100, w.icons[p.icon].as_ref().unwrap().as_ref(), &Default::default(), Default::default(), None);
                n += 1;
            }
        }
        sheet.save_png(std::env::var("OW_OUT").unwrap()).unwrap();
    }

    #[test]
    fn an_alphas_and_an_omegas_pins_look_as_on_the_games_map() {
        let pin = |layer: &str, icon: usize, key: &str, badge| Pin { x: 1.0, y: 1.0, layer: layer.into(), icon, kind: 0, key: key.into(), respawn: None, check: None, height: None, badge, rematch: 0, when: vec![] };
        let mut w = World::of(&REGIONS[0], vec![pin("aniimo", 0, "aniimo:1:special:alpha@A", Some(1)), pin("ambers", 0, "current-field-boss-lumin-rewards@A", Some(1)),
            pin("aniimo", 0, "aniimo:1:base@B", None), pin("ambers", 0, "current-field-boss-lumin-rewards@C", Some(2)),
            Pin { x: 30.0, y: 1.0, ..pin("misc", 1, "current-poi-10304@D", None) }, Pin { x: 90.0, y: 1.0, ..pin("misc", 1, "current-poi-10304@E", None) }],
            vec![Kind { id: "aniimo|A".into(), name: "A".into(), layer: "aniimo".into() }]);
        w.icons = (0..3).map(|_| tiny_skia::Pixmap::new(64, 64)).collect();
        w.pins[3].x = 30.0;
        boss_icons(&mut w);
        assert_eq!(w.pins.iter().map(|p| p.icon).collect::<Vec<_>>(), [3, 3, 0, 5, 5, 1], "the same Aniimo in the wild, and a mark at no boss's place, keep their own");
        assert!(w.pins[0].boss() && [0, 1, 3].iter().all(|i| w.icons[w.pins[*i].badge.unwrap()].is_none()), "told by a badge that is not drawn");
    }

    #[test]
    fn a_journal_page_the_sites_map_lists_is_that_pin_and_not_a_second_one() {
        let site = Pin { x: 5.0, y: 5.0, layer: "misc".into(), icon: 0, kind: 0, key: "journal_curio@CURRENT_N10_00_20_00".into(), respawn: None,
            check: Some("pin:country-of-time:journal_curio:CURRENT_N10_00_20_00:collected".into()), height: None, badge: None, rematch: 0, when: vec![] };
        let mut w = World::of(&REGIONS[0], vec![site], vec![Kind { id: "misc|Journal: Curio".into(), name: "Journal: Curio".into(), layer: "misc".into() }]);
        // a Curio the site lists, another quest's Curio at the very same place (one pin on the site), and a Writing it doesn't list
        let game = serde_json::json!({ "journal": [["Curio", "chest", 3000, 5, -10.0, 20.0, 3.0, [100], 0, null], ["Curio", "quest", 3000, 6, -10.0, 20.0, 3.0, [101], 9, null],
            ["Writings", "chest", 3000, 7, 30.0, 40.0, 1.0, [200], 0, null], ["Writings", "chest", 3003, 8, 1.0, 2.0, 1.0, [300], 0, null]] });
        journal_pins(&mut w, &game, 3000, Path::new("no such folder"));
        let got: Vec<(&str, Option<&str>, bool)> = w.pins.iter().map(|p| (p.key.as_str(), p.check.as_deref(), p.page())).collect();
        assert_eq!(got, [("journal@100@3000_5", Some("pin:country-of-time:journal_curio:CURRENT_N10_00_20_00:collected"), true),
            ("journal@200@3000_7", Some("pin:country-of-time:journal_writings:CURRENT_30_00_40_00:collected"), true)]);
        // the site's pin stays where the site has it, found once
        assert_eq!((w.pins[0].x, w.pins[0].respawn), (5.0, Some(NEVER)));
        // Whisperwake's places are written in its map's own numbers (x + 2048, z - 2048)
        let mut isles = World::of(&REGIONS[1], vec![], vec![]);
        journal_pins(&mut isles, &game, 3003, Path::new("no such folder"));
        assert_eq!(isles.pins[0].check.as_deref(), Some("pin:whisperwake-isles:journal_writings:CURRENT_2049_00_N2046_00:collected"));
    }

    #[test]
    fn the_log_says_which_kind_is_drawn_with_which_picture() {
        let pin = |layer: &str, icon: usize, kind: usize| Pin { x: 1.0, y: 1.0, layer: layer.into(), icon, kind, key: format!("{kind}@{icon}"), respawn: None, check: None, height: None, badge: None, rematch: 0, when: vec![] };
        let kind = |layer: &str, name: &str| Kind { id: format!("{layer}|{name}"), name: name.into(), layer: layer.into() };
        let mut w = World::of(&REGIONS[0], vec![pin("ambers", 0, 0), pin("ambers", 0, 0), pin("ambers", 1, 1), pin("misc", 2, 2)], vec![kind("ambers", "Lumin Amber"), kind("ambers", "Lumin Marking"), kind("misc", "Journal: Curio")]);
        // the Marking's picture could not be had; the Journal's is drawn here
        w.icons = vec![tiny_skia::Pixmap::new(4, 4), None, tiny_skia::Pixmap::new(4, 4)];
        let names = vec!["5f2c24daf4f6a549".to_string(), "e91f0f38b0065b30".to_string()];
        assert_eq!(told(&w, &names), vec![
            "pins of Breezy Plains, ambers (2 kinds): Lumin Amber x2 [5f2c24da]; Lumin Marking x1 [e91f0f38 NOT THERE]".to_string(),
            "pins of Breezy Plains, misc (1 kinds): Journal: Curio x1 [the game's own or drawn here]".to_string(),
        ]);
        assert_eq!(summed(&w), "4 pins of 3 kinds (1 without a picture: not drawn), 0 floors, 0 Journal pages at another pin's place");
    }

    #[test]
    fn pins_land_on_the_art_and_share_icons() {
        let data = serde_json::json!({ "items": [{ "item_id": "1", "icon": "a.png", "layer_id": "items" }], "spawns": [
            { "item_id": "1", "layer_id": "items", "coordinate_key": "C1", "respawn_seconds": 900, "normalized": { "x": 0.5, "y": 0.25 } },
            { "item_id": "2", "layer_id": "eggs", "display_name": "Old Oak", "display_type_label": "Lumin Marking", "icon": "a.png", "normalized": { "x": 1.0, "y": 1.0 } },
            { "item_id": "1", "layer_id": "items", "normalized": { "x": 1.5, "y": 0.2 } },
            { "item_id": "2", "layer_id": "misc", "icon": "b.png", "event_ends_at": "2026-12-20T00:00:00Z", "normalized": { "x": 0.1, "y": 0.2 } }] });
        let (pins, icons, kinds) = take_pins(&data, 200.0, 100.0, &HashSet::new());
        assert_eq!(kinds.iter().map(|k| k.id.as_str()).collect::<Vec<_>>(), ["items|Other", "eggs|Lumin Marking", "misc|Other"]);
        assert_eq!((pins[0].key.as_str(), pins[0].respawn, pins[1].respawn), ("1@C1", Some(900), None));
        assert_eq!(icons, ["a.png", "b.png"]);
        assert_eq!(pins.iter().map(|p| (p.x, p.y, p.layer.as_str(), p.icon)).collect::<Vec<_>>(), [(100.0, 25.0, "items", 0), (200.0, 100.0, "eggs", 0), (20.0, 20.0, "misc", 1)]);
    }

    #[test]
    fn an_events_pins_come_and_go_on_the_sites_days() {
        let t = |s: &str| chrono::DateTime::parse_from_rfc3339(s).unwrap().timestamp();
        let pin = |key: &str, more: Value| {
            let mut s = serde_json::json!({ "item_id": "current-poi-10510", "layer_id": "misc", "marker_type": "misc", "map_id": "astra", "display_name": "Duel", "icon": "a.png", "coordinate_key": key, "normalized": { "x": 0.5, "y": 0.5 } });
            s.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            s
        };
        let week = |a: &str, b: &str| serde_json::json!({ "starts_at": a, "ends_at": b });
        let (w1, w2) = (week("2026-12-20T20:00:00Z", "2026-12-28T07:59:59Z"), week("2027-01-10T20:00:00Z", "2027-01-18T07:59:59Z"));
        let data = serde_json::json!({ "spawns": [
            pin("always", serde_json::json!({})),
            pin("until", serde_json::json!({ "event_ends_at": "2026-12-28T07:59:59Z" })),
            pin("weeks", serde_json::json!({ "event_ends_at": "2027-01-18T07:59:59Z", "event_windows": [w1, w2] })),
            // times that can't be read hide nothing
            pin("unread", serde_json::json!({ "event_ends_at": "soon", "event_windows": [{ "starts_at": "soon" }, null] })),
            pin("box", serde_json::json!({ "item_id": "event_chest:30041", "event_ends_at": "2027-01-18T07:59:59Z" }))] });
        let (all, ..) = take_pins(&data, 100.0, 100.0, &HashSet::new());
        let at = |now: &str| {
            let mut pins = all.clone();
            let turns = there(&mut pins, t(now));
            (pins.iter().map(|p| p.key.split('@').nth(1).unwrap().to_string()).collect::<Vec<_>>().join(" "), turns)
        };
        assert_eq!(at("2026-12-20T19:59:59Z"), ("always until unread box".into(), Some(t("2026-12-20T20:00:00Z"))));
        assert_eq!(at("2026-12-20T20:00:00Z"), ("always until weeks unread box".into(), Some(t("2026-12-28T07:59:59Z"))));
        assert_eq!(at("2026-12-28T07:59:59Z"), ("always unread box".into(), Some(t("2027-01-10T20:00:00Z"))));
        assert_eq!(at("2027-01-15T00:00:00Z"), ("always weeks unread box".into(), Some(t("2027-01-18T07:59:59Z"))));
        assert_eq!(at("2027-01-18T07:59:59Z"), ("always unread".into(), None));
        // a gift box is there again the next day, and a challenger who comes for more than one week too: nothing for the
        // checklist. One who comes once is
        assert_eq!((all[4].respawn, all[4].check.as_deref()), (Some(86_400), None));
        assert_eq!((all[1].check.as_deref(), all[2].check.as_deref()), (Some("pin:astra:current-poi-10510:until:collected"), None));
    }

    /// A mound with nothing in it is no dig spot (12 of a puzzle's on Whisperwake Isles were), in the copy here neither.
    #[test]
    fn a_mound_with_nothing_in_it_is_no_dig_spot() {
        use alogs_pyval::Value as V;
        let row = |name: &str, model: &str, reward: V| V::Dict([("editorName", V::Str(name.into())), ("model", V::Str(model.into())), ("reward", reward)].into_iter().map(|(k, v)| (V::Str(k.into()), v)).collect());
        let chests = V::Dict([(1, row("挖掘点", "x", V::Int(5))), (2, row("a", "Env_Mound_01", V::Int(6))), (3, row("挖掘点", "Mound", V::Int(0))), (4, row("b", "Mound", V::None)), (5, row("chest", "box", V::Int(7)))]
            .into_iter().map(|(k, v)| (V::Int(k), v)).collect());
        assert_eq!(dug_up(&chests), HashSet::from([1, 2]));
        let bundled: Value = serde_json::from_str(SPOTS).unwrap();
        assert_eq!(["3000", "3003"].map(|s| bundled["scenes"][s]["dig"].as_array().unwrap().len()), [110, 119]);
    }

    /// Taken once by the game's own count: the row that says nothing, and the one that says 1.
    #[test]
    fn the_game_says_what_is_taken_once() {
        use alogs_pyval::Value as V;
        let row = |f: &[(&str, V)]| V::Dict(f.iter().map(|(k, v)| (V::Str((*k).into()), v.clone())).collect());
        let stands = row(&[("spawnType", V::Int(0))]);
        for (chest, once) in [(row(&[]), true), (row(&[("interactCount", V::Int(1))]), true), (row(&[("interactCount", V::Int(-1))]), false), (row(&[("interactCount", V::Int(3))]), false),
            (row(&[("chestType", V::Int(3))]), false), (row(&[("chestType", V::Int(1))]), true)] {
            assert_eq!(only_once(&chest, &stands), once, "{chest:?}");
        }
        for (spawner, once) in [(row(&[("spawnType", V::Int(11))]), true), (row(&[("spawnType", V::Int(3))]), false), (row(&[]), false),
            (row(&[("spawnType", V::Int(0)), ("overrideDiedRefreshInterval", V::Bool(true)), ("diedRefreshInterval", V::Int(900))]), false)] {
            assert_eq!(only_once(&row(&[]), &spawner), once, "{spawner:?}");
        }
    }

    /// A plant's time is its spawner's own, never the default.
    #[test]
    fn a_plants_time_is_its_own() {
        use alogs_pyval::Value as V;
        let row = |kind: i64, own: Option<i64>, goes: bool| {
            let f = [("spawnType", V::Int(kind)), ("overrideDiedRefreshInterval", V::Bool(goes))].into_iter().chain(own.map(|s| ("diedRefreshInterval", V::Int(s))));
            V::Dict(f.map(|(k, v)| (V::Str(k.into()), v)).collect())
        };
        for (spawner, seconds) in [(row(1, Some(900), true), Some(900)), (row(4, Some(200), false), Some(200)), (row(0, None, false), None), (row(2, None, false), None), (row(0, Some(900), false), None),
            (row(3, None, true), None), (row(1, Some(0), true), None)] {
            assert_eq!(own_time(&spawner), seconds, "{spawner:?}");
        }
    }

    /// What comes back at a time nobody knows can be marked, is grey until it is seen again, and is no matter for the checklist;
    /// a shop is always there.
    #[test]
    fn what_comes_back_some_time_can_be_marked() {
        let s = |item: &str, layer: &str, more: Value| {
            let mut v = serde_json::json!({ "marker_type": "misc", "item_id": item, "map_id": "m", "scene_id": "3000", "coordinate_key": item, "layer_id": layer, "icon": "a.png", "display_name": item, "normalized": { "x": 0.5, "y": 0.5 } });
            v.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            v
        };
        let weeks = serde_json::json!([{ "starts_at": "2026-12-13T20:00:00Z", "ends_at": "2026-12-21T07:59:59Z" }, { "starts_at": "2099-12-22T20:00:00Z", "ends_at": "2099-12-28T07:59:59Z" }]);
        let again = serde_json::json!({ "repeats_each_run": true });
        let list = serde_json::json!({ "spawns": [s("current-poi-10203", "misc", again.clone()), s("shop", "misc", again.clone()), s("current-poi-16", "misc", again.clone()), s("current-poi-121", "teleports", serde_json::json!({ "event_windows": weeks })),
            s("current-poi-10511", "misc", serde_json::json!({ "event_windows": weeks })), s("14004", "items", serde_json::json!({ "respawn_seconds": 60, "respawn_config_kind": "spawn_type_default" })), s("item:400010", "items", again)] });
        let (pins, _, kinds) = take_pins(&list, 4256.0, 3264.0, &HashSet::new());
        let mut w = World::of(&REGIONS[0], pins, kinds);
        assert!(w.pins[6].loose());
        for_checklist(&mut w);
        assert_eq!(w.pins.iter().map(|p| (p.respawn, p.check.is_some())).collect::<Vec<_>>(),
            [(Some(UNSURE), false), (None, false), (None, false), (Some(UNSURE), false), (Some(UNSURE), false), (Some(UNSURE), false), (Some(UNSURE), false)]);
        assert!(w.pins[0].respawns() && !w.pins[0].stays() && w.pins[1].stays() && w.pins[0].back() == "back some time");
        // how each comes back, where the list says so; a time the game gives stays
        let rule = |r: &str| serde_json::json!({ "repeats_each_run": true, "return_rule": r });
        let list = serde_json::json!({ "spawns": [s("event_chest:30041", "misc", rule("daily")), s("current-poi-10203", "misc", rule("weekly")), s("14004", "items", rule("plain_spawn")), s("14004", "items", rule("puzzle")),
            s("14004", "items", serde_json::json!({ "respawn_seconds": 200, "return_rule": "plain_spawn" })), s("14004", "items", serde_json::json!({ "respawn_seconds": 60, "respawn_config_kind": "spawn_type_default", "return_rule": "plain_spawn" }))] });
        let (pins, _, kinds) = take_pins(&list, 4256.0, 3264.0, &HashSet::new());
        let mut ruled = World::of(&REGIONS[0], pins, kinds);
        for_checklist(&mut ruled);
        assert_eq!(ruled.pins.iter().map(|p| p.respawn).collect::<Vec<_>>(), [Some(DAILY), Some(WEEKLY), Some(PLAIN), Some(UNSURE), Some(200), Some(PLAIN)]);
        assert!(ruled.pins.iter().all(|p| p.respawns() && p.check.is_none() && !p.loose()));
        // and a plant the game gives no time, whatever the site has
        let (ax, ay) = REGIONS[0].to_art((10.0, 20.0));
        let mut w = World::of(&REGIONS[0], vec![Pin { x: ax as f32, y: ay as f32, key: "14004@A".into(), respawn: None, check: Some("id".into()), ..w.pins[5].clone() }], w.kinds.clone());
        spots(&mut w, &serde_json::json!({ "scenes": { "3000": { "collect": [[10.0, 20.0, 0.0, 14004, null]] } } }), 3000, &|_, _, _| true);
        assert_eq!((w.pins[0].respawn, w.pins[0].check.is_none()), (Some(UNSURE), true));
        w.pins[0].respawn = Some(PLAIN);
        spots(&mut w, &serde_json::json!({ "scenes": { "3000": { "collect": [[10.0, 20.0, 0.0, 14004, null]] } } }), 3000, &|_, _, _| true);
        assert_eq!(w.pins[0].respawn, Some(PLAIN), "a plant that stands there by itself");
    }

    /// A loose pin on a thing the game lets be taken once is done once marked, without an id for the checklist; one on another
    /// thing, beside one, or that the site has an id for stays as it is.
    #[test]
    fn a_loose_pin_the_game_gives_once_can_be_marked() {
        let r = &REGIONS[1];
        let pin = |key: &str, x: f64, h: f32, check: Option<&str>| { let (ax, ay) = r.to_art((x, 0.0)); Pin { x: ax as f32, y: ay as f32, layer: "items".into(), icon: 0, kind: 0, key: key.into(), respawn: None, check: check.map(Into::into), height: Some(h), badge: None, rematch: 0, when: vec![] } };
        let mut w = World::of(r, vec![pin("bottle", 0.1, 5.0, None), pin("starine", 20.0, 5.0, None), pin("near a bottle", 42.0, 5.0, None), pin("chest", 60.0, 5.0, Some("id")), pin("above it", 0.1, 30.0, None)], vec![]);
        let chest = |id: i64, x: f64| serde_json::json!(["Chest", id, 19200, x, 0.0, 5.0, "", 0]);
        let game = serde_json::json!({ "scenes": { (r.scene.to_string()): { "once": [1, 3, 4], "things": [chest(1, 0.0), chest(2, 20.0), chest(3, 40.0), chest(4, 60.0)] } } });
        taken_once(&mut w, &game, r.scene);
        assert_eq!(w.pins.iter().map(|p| p.respawn).collect::<Vec<_>>(), [Some(NEVER), None, None, None, None]);
        assert!(!w.pins[0].loose() && !w.pins[0].respawns() && w.pins[0].check.is_none() && w.pins[1].loose());
        // game data kept without it: nothing changes
        w.pins[0].respawn = None;
        taken_once(&mut w, &serde_json::json!({ "scenes": {} }), r.scene);
        assert!(w.pins[0].loose());
    }

    /// The ids a find had before are read by the one it has now, for what the checklist keeps.
    #[test]
    fn the_ids_before_go_by_the_one_of_now() {
        let spawn = |key: &str, more: Value| {
            let mut s = serde_json::json!({ "map_id": "m", "scene_id": "3000", "coordinate_key": key, "item_id": "chest" });
            s.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            s
        };
        let data = serde_json::json!({ "spawns": [spawn("a", serde_json::json!({ "completion_id": "pin:m:chest:up:collected", "legacy_completion_ids": ["pin:m:chest:a:collected", " ", "pin:m:chest:up:collected"] })),
            spawn("b", serde_json::json!({ "legacy_completion_ids": [] })), spawn("c", serde_json::json!({ "legacy_completion_ids": ["old"] })), spawn("d", serde_json::json!({}))] });
        assert_eq!(old_ids(&data, &HashSet::new()), HashMap::from([("pin:m:chest:up:collected".to_string(), vec!["pin:m:chest:a:collected".to_string()]), ("pin:m:chest:c:collected".to_string(), vec!["old".to_string()])]));
    }

    #[test]
    fn the_maps_pixels_are_kept_and_read_back_only_for_the_same_png() {
        let file = std::env::temp_dir().join(format!("ow-art-{}.bgr", std::process::id()));
        let art = Mat { w: 3, h: 2, c: 3, data: (0..18).collect() };
        std::fs::write(&file, bgr_bytes(&art, (1234, 99))).unwrap();
        let back = read_bgr(&file, (3, 2), (1234, 99)).unwrap();
        assert_eq!((back.w, back.h, back.c, back.data), (3, 2, 3, art.data.clone()));
        // another art.png (size or time), another size asked, or a cut file: decoded again
        assert!(read_bgr(&file, (3, 2), (1235, 99)).is_none());
        assert!(read_bgr(&file, (3, 2), (1234, 100)).is_none());
        assert!(read_bgr(&file, (2, 3), (1234, 99)).is_none());
        let mut cut = bgr_bytes(&art, (1234, 99));
        cut.pop();
        std::fs::write(&file, cut).unwrap();
        assert!(read_bgr(&file, (3, 2), (1234, 99)).is_none());
        let _ = std::fs::remove_file(file);
    }

    #[test]
    fn puzzles_are_read_from_the_websites_script() {
        let l = Lumin::read("window.ANIILOGS_LUMIN_LINKS = Object.freeze({\n  // why\n  \"amber:event:a:collected\": [\"amber:overworld:b:collected\"],\n});\nwindow.ANIILOGS_SANCTUM_LUMIN = Object.freeze([\n  {\"scene_id\":\"3003\",\"coordinate_key\":\"C9\"},\n]);\n");
        assert_eq!(l.links["amber:event:a:collected"], ["amber:overworld:b:collected"]);
        assert!(l.sanctums.contains("3003:C9"));
        assert!(Lumin::read("something else").links.is_empty());
    }

    #[test]
    fn puzzles_linked_in_the_map_data_join_the_scripts_both_ways() {
        let mut l = Lumin::read("window.ANIILOGS_LUMIN_LINKS = Object.freeze({\n  \"amber:event:a:collected\": [\"amber:overworld:b:collected\"],\n});\n");
        l.add_data_links(&serde_json::json!({
            "amber:event:c:collected": ["amber:overworld:d:collected"],
            "amber:event:a:collected": ["amber:overworld:b:collected", 7],
            "bad": "not a list",
        }));
        l.add_data_links(&Value::Null);
        assert_eq!(l.links["amber:event:c:collected"], ["amber:overworld:d:collected"]);
        assert_eq!(l.links["amber:overworld:d:collected"], ["amber:event:c:collected"]);
        assert_eq!(l.links["amber:event:a:collected"], ["amber:overworld:b:collected"]);
        assert_eq!(l.links["amber:overworld:b:collected"], ["amber:event:a:collected"]);
        assert!(!l.links.contains_key("bad"));
        // kept beside a map's pins, and gone again when the index has none
        let home = std::env::temp_dir().join(format!("ow-data-links-{}", std::process::id()));
        std::fs::create_dir_all(&home).unwrap();
        keep_data_links(&home, &serde_json::json!({ "lumin_links": { "amber:event:c:collected": ["amber:overworld:d:collected"] } }));
        assert!(home.join("lumin-data.json").is_file());
        keep_data_links(&home, &serde_json::json!({}));
        assert!(!home.join("lumin-data.json").exists());
        let _ = std::fs::remove_dir_all(home);
    }

    /// By hand (`OW_DATA`: a copy of the data folder with the lists to look at in place of Breezy Plains' `site.json`s and
    /// without `pins.json`s; `OW_PAIRS`: a JSON list of { map, old, new }): pins of a floor that go by their surface pin's
    /// id now. A mark under the old id shows on both, and one taken off at either is off under both ids. Asks the site for
    /// nothing but icons that lack.
    #[test]
    #[ignore]
    fn floor_pins_that_took_their_surface_pins_id() {
        let data = PathBuf::from(std::env::var("OW_DATA").unwrap());
        let pairs: Value = serde_json::from_slice(&std::fs::read(std::env::var("OW_PAIRS").unwrap()).unwrap()).unwrap();
        let (region, home) = (&REGIONS[0], data.join("maps").join(REGIONS[0].id));
        let game = live_spots(&data).unwrap();
        make_pins(&home, region, Some(&game), false, false, &|s| println!("{s}")).unwrap();
        let list: Value = serde_json::from_slice(&std::fs::read(home.join("floors.json")).unwrap()).unwrap();
        for r in list.as_array().unwrap().iter().enumerate().filter_map(|(n, f)| floor_region(region, n, f)) {
            make_pins(&home.join("floors").join(r.id), r, None, false, false, &|s| println!("{s}")).unwrap();
        }
        let top = kept(&data, region).unwrap();
        let dir = std::env::temp_dir().join(format!("overworld-pairs-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut wrong = 0;
        for p in pairs.as_array().unwrap() {
            let (map, old, new) = (p["map"].as_str().unwrap(), p["old"].as_str().unwrap(), p["new"].as_str().unwrap());
            let floor = top.floors.iter().find(|f| f.region.id == map).unwrap();
            let of = |w: &World| (0..w.pins.len()).filter(|i| w.pins[*i].check.as_deref() == Some(new)).collect::<Vec<_>>();
            let (up, down) = (of(&top), of(floor));
            let left: usize = std::iter::once(&top).chain(top.floors.iter().map(|f| &**f)).flat_map(|w| &w.pins).filter(|p| p.check.as_deref() == Some(old)).count();
            let mut faults = vec![];
            if (up.len(), down.len(), left) != (1, 1, 0) {
                faults.push(format!("{} pins above, {} below, {left} still under the old id", up.len(), down.len()));
            }
            let at: Vec<(&World, usize)> = up.iter().map(|i| (&top, *i)).chain(down.iter().map(|i| (&**floor, *i))).collect();
            for (n, &(w, i)) in at.iter().enumerate() {
                let mut route = crate::route::Route::new(crate::route::Done::open(dir.join(format!("{n}.json"))));
                let all = |r: &crate::route::Route| at.iter().map(|(w, i)| r.is_marked(w, *i)).collect::<Vec<_>>();
                route.done.site.test_state("c", &[]);
                if all(&route).contains(&true) {
                    faults.push("marked with nothing marked".into());
                }
                route.done.site.test_state("c", &[old]);
                if all(&route).contains(&false) {
                    faults.push(format!("marked under the old id: {:?}", all(&route)));
                }
                route.mark(w, i, false);
                let mut sent = route.done.site.test_changes();
                sent.iter_mut().for_each(|s| s.0.sort());
                // (a hiding spot's Dig Spot, and a puzzle's Amber, is the same find)
                let mut now: Vec<String> = std::iter::once(new.to_string()).chain(w.links.get(new).into_iter().flatten().cloned()).collect();
                now.sort();
                let mut both: Vec<String> = now.iter().cloned().chain([old.to_string()]).collect();
                both.sort();
                if all(&route).contains(&true) || sent != [(both, false)] {
                    faults.push(format!("taken off at pin {n}: {:?}, sent {sent:?}", all(&route)));
                }
                route.mark(w, i, true);
                let mut sent = route.done.site.test_changes();
                sent.iter_mut().for_each(|s| s.0.sort());
                if all(&route).contains(&false) || sent != [(now, true)] {
                    faults.push(format!("marked at pin {n}: {:?}, sent {sent:?}", all(&route)));
                }
            }
            wrong += usize::from(!faults.is_empty());
            for f in faults {
                println!("{new}: {f}");
            }
        }
        let _ = std::fs::remove_dir_all(dir);
        println!("{} pairs, {wrong} wrong", pairs.as_array().unwrap().len());
        assert_eq!(wrong, 0);
    }

    fn a_pin(key: &str, x: f32, check: Option<&str>) -> Pin {
        Pin { x, y: 0.0, layer: "items".into(), icon: 0, kind: 0, key: key.into(), respawn: None, check: check.map(str::to_string), height: Some(0.0), badge: None, rematch: 0, when: vec![] }
    }

    /// The same find on a cave's map by the site's id for it there: by the world's from now on; marked under the other one
    /// it is marked, and off under both.
    #[test]
    fn a_caves_find_has_the_worlds_id() {
        let kind = || vec![Kind { id: "items|Egg".into(), name: "Egg".into(), layer: "items".into() }];
        let top = World::of(&REGIONS[0], vec![a_pin("egg@1", 0.0, Some("one-now")), a_pin("egg@2", 50.0, Some("two"))], kind());
        let mut cave = World::of(&REGIONS[0], vec![a_pin("egg@1", 0.0, Some("one-cave")), a_pin("egg@2", 50.0, Some("two")), a_pin("egg@3", 90.0, Some("three"))], kind());
        cave.links.insert("one-cave".into(), vec!["other".into()]);
        one_with(&top, &mut cave);
        assert_eq!(cave.pins.iter().map(|p| p.check.as_deref().unwrap()).collect::<Vec<_>>(), ["one-now", "two", "three"]);
        assert_eq!(cave.links["one-now"], ["other"]);
        let mut site = crate::sync::Site::default();
        site.test_state("c", &["one-cave"]);
        assert_eq!([site.marked("one-now"), site.marked("two")], [Some(true), Some(false)]);
        // a dig spot by its key in the site's list for the cave, half a metre off
        let m = REGIONS[0].metre as f32;
        let top = World::of(&REGIONS[0], vec![Pin { respawn: Some(NEVER), ..a_pin("dig@1.0_2.0", 10.0, Some("dig-now")) }], kind());
        let mut cave = World::of(&REGIONS[0], vec![a_pin("dig_spot@CURRENT_1_2", 10.0 + m / 2.0, Some("dig-cave")), a_pin("dig_spot@CURRENT_9_9", 10.0 + 9.0 * m, Some("dig-other"))], kind());
        one_with(&top, &mut cave);
        assert_eq!(cave.pins.iter().map(|p| (p.key.as_str(), p.check.as_deref(), p.respawn)).collect::<Vec<_>>(), [("dig@1.0_2.0", Some("dig-now"), Some(NEVER)), ("dig_spot@CURRENT_9_9", Some("dig-other"), None)]);
        site.change(&["one-now".into()], false);
        assert_eq!(site.test_changes(), [(vec!["one-now".to_string(), "one-cave".into()], false)]);
    }

    /// Every pin of a map marked, kind by kind, by the one way all marks go (`Route::mark_all`): what goes to the checklist.
    fn gone_up(w: &World, file: &Path) -> HashSet<String> {
        let mut route = crate::route::Route::new(crate::route::Done::open(file.into()));
        route.done.site.test_state("c", &[]);
        for k in 0..w.kinds.len() {
            let these: Vec<usize> = (0..w.pins.len()).filter(|i| w.pins[*i].kind == k).collect();
            route.mark_all(w, &these, true);
        }
        route.done.site.test_changes().into_iter().flat_map(|c| c.0).collect()
    }

    /// The checklist gets what is found once, and nothing that comes back: by the site's word, by the game's, or by nobody
    /// knowing; nor what is one find with it.
    #[test]
    fn nothing_that_comes_back_goes_up() {
        let s = |marker: &str, item: &str, key: &str, more: Value| {
            let mut v = serde_json::json!({ "marker_type": marker, "item_id": item, "map_id": "country-of-time", "scene_id": "3000", "coordinate_key": key, "layer_id": "items", "icon": "a.png", "display_name": item, "normalized": { "x": 0.5, "y": 0.5 } });
            v.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            v
        };
        let list = serde_json::json!({ "spawns": [
            s("treasure_chest", "chest:treasure", "chest", serde_json::json!({})),
            s("collect_item", "14004", "plant", serde_json::json!({ "respawn_seconds": 900 })),
            s("collect_item", "item:400010", "starine", serde_json::json!({ "repeats_each_run": true, "chest_type_id": "19001" })),
            s("collect_item", "item:15011", "truffle", serde_json::json!({ "chest_type_id": "19002" })),
            s("aniimo_spawn", "aniimo:1", "aniimo", serde_json::json!({})),
            s("treasure_chest", "event_chest:1", "event", serde_json::json!({})),
            s("lumin_amber", "current-poi-10505", "amber", serde_json::json!({ "layer_id": "ambers" })),
            s("lumin_event", "current-poi-10500", "again", serde_json::json!({ "layer_id": "ambers", "respawn_seconds": 600 })),
            s("collect_item", "14005", "ore", serde_json::json!({})),
            s("teleport", "event:vein", "vein", serde_json::json!({ "layer_id": "teleports", "event_windows": [{ "starts_at": "2026-12-13T20:00:00Z", "ends_at": "2099-12-21T07:59:59Z" }, { "starts_at": "2099-12-22T20:00:00Z", "ends_at": "2099-12-28T07:59:59Z" }] })),
        ] });
        let (pins, _, kinds) = take_pins(&list, 4256.0, 3264.0, &HashSet::new());
        let mut w = World::of(&REGIONS[0], pins, kinds);
        assert!(w.pins[7].check.is_some(), "the site would have it");
        // the game says of the ore that it comes back, whatever the site gave it
        w.pins[8].respawn = Some(1800);
        w.links = [("amber:overworld:country-of-time:3000:amber:collected".to_string(), vec!["amber:event:country-of-time:3000:again:collected".to_string()])].into();
        for_checklist(&mut w);
        let file = std::env::temp_dir().join(format!("overworld-goes-up-{}.json", std::process::id()));
        let mut up: Vec<String> = gone_up(&w, &file).into_iter().collect();
        up.sort();
        assert_eq!(up, ["amber:overworld:country-of-time:3000:amber:collected", "pin:country-of-time:chest:treasure:chest:collected", "pin:country-of-time:item:15011:truffle:collected"]);
        let _ = (std::fs::remove_file(file.with_extension("no-id.json")), std::fs::remove_file(file));
    }

    /// By hand (`OW_DATA`: a copy of the data folder with the site's lists of now): the same over every kind of the worlds and
    /// their caves as the plug-in loads them, held against the site's lists themselves.
    #[test]
    #[ignore]
    fn nothing_that_comes_back_goes_up_on_the_real_lists() {
        let data = PathBuf::from(std::env::var("OW_DATA").unwrap());
        for region in &REGIONS {
            let top = load(&data, region, &|_| {}).unwrap();
            for w in std::iter::once(&top).chain(top.floors.iter().map(|f| &**f)) {
                let above: HashMap<&str, &Pin> = top.pins.iter().map(|p| (p.key.as_str(), p)).collect();
                let other: Vec<&str> = w.pins.iter().filter(|p| above.get(p.key.as_str()).is_none_or(|q| q.check != p.check)).map(|p| p.key.as_str()).collect();
                println!("KEYS {}: {} with another key or id than the world's own: {other:?}", w.region.id, other.len());
                let home = if w.region.id == region.id { data.join("maps").join(region.id) } else { data.join("maps").join(region.id).join("floors").join(w.region.id) };
                let site: Value = serde_json::from_slice(&std::fs::read(home.join("site.json")).unwrap()).unwrap();
                let up = gone_up(w, &home.join("goes-up.json"));
                // what each of the site's pins would be on the checklist by, if it were found once
                let of_key: HashMap<&str, &Pin> = w.pins.iter().map(|p| (p.key.as_str(), p)).collect();
                let (mut back, mut wrong) = (0, vec![]);
                for s in site["spawns"].as_array().unwrap() {
                    let text = |k: &str| s[k].as_str().unwrap_or("");
                    let item = site["items"].as_array().into_iter().flatten().find(|i| i["item_id"] == s["item_id"]);
                    let again = s["respawn_seconds"].as_u64().or_else(|| item.and_then(|i| i["respawn_seconds"].as_u64())).is_some_and(|n| n > 0) || repeats(s)
                        || text("marker_type") == "aniimo_spawn" || s["event_windows"].as_array().is_some_and(|w| w.len() > 1) || text("item_id").starts_with("event_chest:") || of_key.get(format!("{}@{}", text("item_id"), text("coordinate_key")).as_str()).is_some_and(|p| p.respawns());
                    let ids = [text("completion_id").to_string(), format!("pin:{}:{}:{}:collected", text("map_id"), text("item_id"), text("coordinate_key"))];
                    back += usize::from(again);
                    if again && let Some(id) = ids.iter().find(|i| up.contains(*i)) {
                        wrong.push(id.clone());
                    }
                }
                let once = w.pins.iter().filter(|p| p.check.is_some()).count();
                println!("UP {}: {} pins, {once} with an id, {} ids gone up; {back} of the site's come back, {} of them gone up", w.region.id, w.pins.len(), up.len(), wrong.len());
                assert!(wrong.is_empty() && !w.pins.iter().any(|p| p.respawns() && p.check.is_some()), "{wrong:?}");
            }
        }
    }

    /// By hand (`OW_DATA`: a copy of the data folder with the lists to look at as its `site.json`s): the pins made of them,
    /// kind by kind: how many, how many for the checklist, and how many nothing can be marked at. Asks the site for nothing.
    #[test]
    #[ignore]
    fn kinds_of_the_lists() {
        let data = PathBuf::from(std::env::var("OW_DATA").unwrap());
        let game = live_spots(&data).unwrap();
        for region in &REGIONS {
            let home = data.join("maps").join(region.id);
            make_pins(&home, region, Some(&game), false, false, &|s| println!("{s}")).unwrap();
            let left: Value = serde_json::from_slice(&std::fs::read(home.join("left-out.json")).unwrap()).unwrap();
            println!("LEFT {} {} {}", region.id, left["rows"].as_array().unwrap().len(), left["added"]);
            let w = kept(&data, region).unwrap();
            let mut all: std::collections::BTreeMap<String, (usize, usize, usize)> = Default::default();
            for p in &w.pins {
                let e = all.entry(format!("{} {}", w.kinds[p.kind].layer, w.kinds[p.kind].name)).or_default();
                *e = (e.0 + 1, e.1 + usize::from(p.check.is_some()), e.2 + usize::from(p.stays()));
            }
            for (k, n) in all {
                println!("KIND {}|{k}|{n:?}", region.id);
            }
        }
    }

    /// By hand: the ids of every pin of the kept maps (`OW_DATA`), to set beside the website's own.
    #[test]
    #[ignore]
    fn print_check_ids() {
        for r in &REGIONS {
            let w = load(Path::new(&std::env::var("OW_DATA").unwrap()), r, &|_| {}).unwrap();
            println!("links {} {}", r.id, w.links.len());
            for p in &w.pins {
                println!("ID {} {}", p.key, p.check.as_deref().unwrap_or("-"));
            }
        }
    }
}

#[cfg(test)]
mod floor_tests {
    use super::*;

    /// A floor's outline: inside, near the edge, and far.
    #[test]
    fn near_a_floors_outline() {
        let mut w = World::of(&REGIONS[0], vec![], vec![]);
        w.outline = vec![(100.0, 100.0), (200.0, 100.0), (200.0, 200.0), (100.0, 200.0)];
        assert!(w.near_outline((150.0, 150.0), 0.0));
        assert!(w.near_outline((230.0, 150.0), 40.0) && !w.near_outline((230.0, 150.0), 20.0));
        assert!(!w.near_outline((500.0, 500.0), 250.0));
        assert!(!World::of(&REGIONS[0], vec![], vec![]).near_outline((0.0, 0.0), 1e9));
    }

    /// Where a floor's art lies in the game, from the site's numbers for Blazing Rock Cavern: the place found on it in
    /// the game (20 Dec 2026) is the place the game's own map said a few steps before.
    #[test]
    fn a_floor_lies_as_the_game_says() {
        let index = serde_json::json!({ "maps": [
            { "id": "country-of-time", "map_sections": [{ "target_map_id": "cave", "polygon": [{ "x": 0.5, "y": 0.5 }, { "x": 0.6, "y": 0.5 }, { "x": 0.6, "y": 0.6 }] }] },
            { "id": "cave", "label": "Cave", "parent_map_id": "country-of-time", "atlas_crop": { "left": 3072, "top": 0 }, "transform": {
                "map_a_position": { "x": 0, "y": 0 }, "map_b_position": { "x": 9216, "y": -9216 },
                "point_a_position": { "x": -2048, "y": 2048 }, "point_b_position": { "x": 4096, "y": -4096 } } }] });
        let list = floors_of(&index, &REGIONS[0], 4256.0, 3264.0);
        let r = floor_region(&REGIONS[0], 0, &list[0]).unwrap();
        let (x, z) = r.to_game((887.2, 777.8));
        assert!((x - 591.5).abs() < 0.1 && (z - 1529.5).abs() < 0.1, "{x} {z}");
        assert_eq!(list[0]["outline"][0], serde_json::json!([2128.0, 1632.0]));
        // the world itself, by the same numbers
        let (wx, wz) = REGIONS[0].to_game((3817.5, 738.0));
        assert!((wx - 561.0).abs() < 0.5 && (wz - 1556.0).abs() < 0.5, "{wx} {wz}");
    }
}

/// What the site lists on the world's map only, though it lies in a floor (its outline, its heights): put on the floor's
/// map too, as it is. The site's floor lists miss chests (none of Blazing Rock Cavern's 16) and more; the game's minimap
/// shows them there. Each keeps its checklist id, the one the site's checklist has. One the floor has already (the same
/// kind of thing within 2 m) isn't taken again.
fn take_in(top: &World, floor: &mut World) {
    let Some((low, high)) = floor.within else { return };
    // the same thing in both lists: "Pebbling (Basic Form)" there is "Pebbling (Basic)" here
    let plain = |n: &str| n.replace(" Form)", ")");
    let mut icons: HashMap<usize, usize> = HashMap::new();
    for p in &top.pins {
        let Some(h) = p.height else { continue };
        if !(low - 2.0..=high + 2.0).contains(&h) || !floor.near_outline((f64::from(p.x), f64::from(p.y)), 0.0) {
            continue;
        }
        let (x, y) = floor.region.to_art(top.region.to_game((f64::from(p.x), f64::from(p.y))));
        let kind = &top.kinds[p.kind];
        let near = 2.0 * floor.region.metre;
        if floor.pins.iter().any(|q| plain(&floor.kinds[q.kind].name) == plain(&kind.name) && (f64::from(q.x) - x).hypot(f64::from(q.y) - y) <= near) {
            continue;
        }
        let k = floor.kinds.iter().position(|k| k.layer == kind.layer && plain(&k.name) == plain(&kind.name)).unwrap_or_else(|| { floor.kinds.push(kind.clone()); floor.kinds.len() - 1 });
        let icon = *icons.entry(p.icon).or_insert_with(|| { floor.icons.push(top.icons.get(p.icon).cloned().flatten()); floor.icons.len() - 1 });
        floor.pins.push(Pin { x: x as f32, y: y as f32, kind: k, icon, ..p.clone() });
    }
}

/// The checklist is of what is found once: what comes back by itself has no id for it, whoever says otherwise. The ids left
/// are those that may go up (sync.rs `once`), with what is one find with them.
fn for_checklist(world: &mut World) {
    // (what is loose, and the game doesn't say is had once: it may come back)
    for p in world.pins.iter_mut().filter(|p| p.loose()) {
        p.respawn = Some(UNSURE);
    }
    let back: HashSet<String> = world.pins.iter_mut().filter(|p| p.respawns()).filter_map(|p| p.check.take()).collect();
    if !back.is_empty() {
        world.links.retain(|id, _| !back.contains(id));
        world.links.values_mut().for_each(|l| l.retain(|id| !back.contains(id)));
    }
    let ids = world.pins.iter().filter_map(|p| p.check.as_ref()).flat_map(|id| std::iter::once(id).chain(world.links.get(id).into_iter().flatten())).cloned().collect();
    crate::sync::once(world.region.id, ids);
}

/// A cave's map has the world's own finds: by the same key, so with the same id on the checklist, which the site's list for
/// the cave gives 42 of them otherwise (26 Dec 2026). What was marked by that is marked still.
fn one_with(top: &World, floor: &mut World) {
    let of: HashMap<&str, &Pin> = top.pins.iter().map(|p| (p.key.as_str(), p)).collect();
    let mut olds: HashMap<String, Vec<String>> = HashMap::new();
    // a dig spot in the site's list for the cave has a key of its own there: it is the world's right at its place
    let digs: Vec<((f64, f64), &Pin)> = top.pins.iter().filter(|q| q.key.starts_with("dig@")).map(|q| (floor.region.to_art(top.region.to_game((f64::from(q.x), f64::from(q.y)))), q)).collect();
    let mut keys = HashMap::new();
    for p in &mut floor.pins {
        if p.key.starts_with("dig_spot@") {
            let off = |at: (f64, f64)| (f64::from(p.x) - at.0).hypot(f64::from(p.y) - at.1);
            let near = digs.iter().filter(|d| d.1.height.zip(p.height).is_none_or(|(a, b)| (a - b).abs() <= 3.0)).map(|d| (off(d.0), d.1)).min_by(|a, b| a.0.total_cmp(&b.0));
            if let Some((_, q)) = near.filter(|n| n.0 <= 2.0 * floor.region.metre) {
                keys.insert(std::mem::replace(&mut p.key, q.key.clone()), q.key.clone());
                p.respawn = q.respawn;
            }
        }
        let Some(q) = of.get(p.key.as_str()).filter(|q| q.check != p.check) else { continue };
        if let Some((now, was)) = q.check.clone().zip(p.check.take()) {
            if let Some(l) = floor.links.remove(&was) {
                floor.links.entry(now.clone()).or_default().extend(l);
            }
            olds.entry(now).or_default().push(was);
        }
        p.check.clone_from(&q.check);
    }
    crate::sync::were(olds);
    crate::route::renamed(keys);
}

/// The dig spots and every gatherable's respawn time from the game's own data (assets/spots.json, made from a dump of
/// the game's tables by a tool kept off this repository): a spawner's own time, else none (`own_time`). The site's lists have no dig spots, and their respawn times are an older build's.
const SPOTS: &str = include_str!("../assets/spots.json");
/// A dig spot is dug once: marked, it doesn't come back (on the site's checklist as `dig_spot`).
pub const NEVER: u32 = u32::MAX / 2;
/// It comes back, and nobody knows when: marked, it is grey until its prompt is seen again.
pub const UNSURE: u32 = u32::MAX / 4;
/// The same, of a plant that stands in the world by itself, not in a puzzle (the list's `return_rule`): it may be there again
/// once its place is loaded anew (prompt.rs LOADED_ANEW).
pub const PLAIN: u32 = UNSURE + 1;
/// There again with the server's next day, or its next week (route.rs `next_turn`).
pub const DAILY: u32 = UNSURE + 2;
pub const WEEKLY: u32 = UNSURE + 3;
pub const DIG: &str = "Dig Spot";

/// Where each pin is by its id on the site's checklist (the first, where two have the same).
fn by_check(world: &World) -> HashMap<String, usize> {
    world.pins.iter().enumerate().rev().filter_map(|(i, p)| Some((p.check.clone()?, i))).collect()
}

/// What the site leaves open whether it comes back (`Pin::loose`), and the game lets a player take once and for all (`once`,
/// read by `spots_of`): done once it is marked. On this PC only, with no id for the checklist: the site has none for it, and
/// gives it one when it finds the same. A pin is the chest it lies on, the nearest within a metre and on its level.
fn taken_once(world: &mut World, all: &Value, scene: i64) {
    let here = &all["scenes"][scene.to_string()];
    let once: HashSet<i64> = here["once"].as_array().into_iter().flatten().filter_map(Value::as_i64).collect();
    let loose: Vec<usize> = (0..world.pins.len()).filter(|&i| world.pins[i].loose()).collect();
    if once.is_empty() || loose.is_empty() {
        return;
    }
    let chests: Vec<(i64, (f64, f64), f64)> = here["things"].as_array().into_iter().flatten().filter(|t| t[0] == "Chest")
        .filter_map(|t| Some((t[1].as_i64()?, world.region.to_art((t[3].as_f64()?, t[4].as_f64()?)), t[5].as_f64()?))).collect();
    for i in loose {
        let p = &world.pins[i];
        let off = |at: (f64, f64)| (f64::from(p.x) - at.0).hypot(f64::from(p.y) - at.1);
        let nearest = chests.iter().filter(|c| p.height.is_none_or(|h| (f64::from(h) - c.2).abs() <= 3.0)).map(|c| (off(c.1), c.0)).min_by(|a, b| a.0.total_cmp(&b.0));
        if nearest.is_some_and(|(far, id)| far <= world.region.metre && once.contains(&id)) {
            world.pins[i].respawn = Some(NEVER);
        }
    }
}

/// Puts the game's dig spots and respawn times on a world's (or a floor's) pins: `scene` the game's scene, `inside`
/// which places count (a floor: its outline and heights).
fn spots(world: &mut World, all: &Value, scene: i64, inside: &dyn Fn(&World, (f64, f64), f64) -> bool) {
    let here = &all["scenes"][scene.to_string()];
    let metre = world.region.metre;
    // the respawn times: onto the site's pin of that item in that place (within 1.5 m)
    let mut of_item: HashMap<i64, Vec<usize>> = HashMap::new();
    for (i, p) in world.pins.iter().enumerate() {
        if let Some(id) = p.key.split_once('@').and_then(|(id, _)| id.parse().ok()) {
            of_item.entry(id).or_default().push(i);
        }
    }
    for c in here["collect"].as_array().into_iter().flatten() {
        let (Some(x), Some(z), Some(id)) = (c[0].as_f64(), c[1].as_f64(), c[3].as_i64()) else { continue };
        let at = world.region.to_art((x, z));
        let seconds = c[4].as_u64().and_then(|s| u32::try_from(s).ok()).filter(|s| *s > 0);
        let off = |i: usize| (f64::from(world.pins[i].x) - at.0).hypot(f64::from(world.pins[i].y) - at.1);
        if let Some(i) = of_item.get(&id).into_iter().flatten().copied().min_by(|a, b| off(*a).total_cmp(&off(*b)))
            && off(i) <= 1.5 * metre
        {
            // it comes back: not a one-time find, so not on the checklist
            let p = &mut world.pins[i];
            let unsure = p.respawn.filter(|_| p.unsure()).or(Some(UNSURE));
            (p.check, p.respawn) = (None, seconds.or(unsure));
        }
    }
    let digs: Vec<(f64, f64, f64)> = here["dig"].as_array().into_iter().flatten().filter_map(|d| Some((d[0].as_f64()?, d[1].as_f64()?, d[2].as_f64()?))).collect();
    let digs: Vec<_> = digs.into_iter().filter(|&(x, z, h)| inside(world, world.region.to_art((x, z)), h)).collect();
    if digs.is_empty() {
        return;
    }
    let mut own: Option<(usize, usize)> = None;
    let mut listed = by_check(world);
    for (x, z, h) in digs {
        let (ax, ay) = world.region.to_art((x, z));
        // its id on the site's checklist: `pin:<map>:dig_spot:<key>:collected`, the key as the site's chests' (its own
        // numbers, two decimals)
        let (sx, sz) = crate::live::site_frame(scene, (x, z));
        let check = format!("pin:{}:dig_spot:CURRENT_{}_{}:collected", world.region.id, crate::live::current(sx), crate::live::current(sz));
        let key = format!("dig@{x:.1}_{z:.1}");
        // the site lists it (its dig spots, 21 Dec 2026): that pin is it, dug once, under the key marks here were kept by
        if let Some(p) = listed.get(&check).map(|i| &mut world.pins[*i]) {
            p.key = key;
            p.respawn = Some(NEVER);
            continue;
        }
        let (kind, icon) = *own.get_or_insert_with(|| {
            let kind = world.kinds.iter().position(|k| k.name == DIG).unwrap_or_else(|| {
                world.kinds.push(Kind { id: format!("items|{DIG}"), name: DIG.into(), layer: "items".into() });
                world.kinds.len() - 1
            });
            world.icons.push(dig_icon());
            (kind, world.icons.len() - 1)
        });
        listed.insert(check.clone(), world.pins.len());
        world.pins.push(Pin { x: ax as f32, y: ay as f32, layer: "items".into(), icon, kind, key, respawn: Some(NEVER), check: Some(check), height: Some(h as f32), badge: None, rematch: 0, when: vec![] });
    }
}

/// The Journey Journal's pages a world gives (live_spots' `journal`, from journal.rs) as pins of the Explore layer,
/// one kind a part: "Journal: Writings" and "Journal: Curio" where a chest gives the page, "... (quest)" where a quest
/// does (the pin: the quest's first place). Found once; kept here by its key (`journal@<page>@<scene>_<row>`, its
/// first page the journal's own id for it). Its id on the site's checklist is the one the site's map gives such a pin
/// (`pin:<map>:journal_<part>:CURRENT_<x>_<z>:collected`, the place in the site's numbers): where the site's list has
/// that pin (its map update pins the same rows: map_rules.py), that pin is it, drawn once and ticked on both; where it
/// hasn't, the pin made here carries the id all the same, as a dig spot's does.
///
/// Each has the picture the game's own Journal shows for it, taken out of the installed game (pictures.rs: `pictures`
/// the folder they are kept in); until that is there, this plug-in's drawing of its part.
fn journal_pins(world: &mut World, all: &Value, scene: i64, pictures: &Path) {
    let mut icon_of: HashMap<String, usize> = HashMap::new();
    let mut listed = by_check(world);
    for r in all["journal"].as_array().into_iter().flatten() {
        let (Some(part), Some(how), Some(id), Some(x), Some(z), Some(h)) = (r[0].as_str(), r[1].as_str(), r[3].as_i64(), r[4].as_f64(), r[5].as_f64(), r[6].as_f64()) else { continue };
        let Some(page) = r[7].as_array().and_then(|p| p.first()).and_then(Value::as_i64) else { continue };
        if r[2].as_i64() != Some(scene) {
            continue;
        }
        let (sx, sz) = crate::live::site_frame(scene, (x, z));
        let check = format!("pin:{}:journal_{}:CURRENT_{}_{}:collected", world.region.id, part.to_lowercase(), crate::live::current(sx), crate::live::current(sz));
        let key = format!("journal@{page}@{scene}_{id}");
        if let Some(p) = listed.get(&check).map(|i| &mut world.pins[*i]) {
            // the site's pin, or the one made for another row at this very place (the site has one pin for both)
            if !p.page() {
                (p.key, p.respawn) = (key, Some(NEVER));
            }
            continue;
        }
        let name = if how == "chest" { format!("Journal: {part}") } else { format!("Journal: {part} (quest)") };
        let kind = world.kinds.iter().position(|k| k.name == name).unwrap_or_else(|| {
            world.kinds.push(Kind { id: format!("misc|{name}"), name: name.clone(), layer: "misc".into() });
            world.kinds.len() - 1
        });
        let picture = r[9].as_str().and_then(|name| Some((name, crate::pictures::kept(pictures, name)?)));
        let icon = match picture {
            Some((name, p)) => *icon_of.entry(name.to_string()).or_insert_with(|| {
                world.icons.push(Some(p));
                world.icons.len() - 1
            }),
            None => *icon_of.entry(format!("drawn {part}")).or_insert_with(|| {
                world.icons.push(journal_icon(part));
                world.icons.len() - 1
            }),
        };
        let (ax, ay) = world.region.to_art((x, z));
        listed.insert(check.clone(), world.pins.len());
        world.pins.push(Pin { x: ax as f32, y: ay as f32, layer: "misc".into(), icon, kind, key, respawn: Some(NEVER), check: Some(check), height: Some(h as f32), badge: None, rematch: 0, when: vec![] });
    }
}

/// Map marks and gatherables with the picture the installed game has for them (live.rs `icons`, pictures.rs), as an update
/// may draw them anew: the site's of 24 Dec 2026 had the hand for "Gather Abnormal Gatherable", by then a sheet with a
/// glass, and a rematch's mark on every Elite Pathfinder. One that isn't kept (yet) leaves the site's. And a Wild Hiding
/// Spot is a place to dig, each at a dig spot's very place (all 223): it has that one's picture, not a chest's (`above`: a
/// floor's world, which has dig spots where the floor has none).
fn game_icons(world: &mut World, game: &Value, pictures: &Path, above: Option<&World>) {
    let dug = |w: &World| w.pins.iter().find(|p| p.key.starts_with("dig@")).map(|p| p.icon).filter(|i| w.icons.get(*i).is_some_and(Option::is_some));
    let mut icon_of: HashMap<String, Option<usize>> = HashMap::new();
    let mut dig = dug(world);
    for i in 0..world.pins.len() {
        let key = &world.pins[i].key;
        let Some((id, _)) = key.split_once('@') else { continue };
        if id == "source:wild_hiding_spot" {
            let icon = *dig.get_or_insert_with(|| {
                world.icons.push(above.and_then(|a| a.icons[dug(a)?].clone()).or_else(dig_icon));
                world.icons.len() - 1
            });
            world.pins[i].icon = icon;
            continue;
        }
        let name = match id.strip_prefix("current-poi-") {
            Some(sort) => &game["icons"]["marks"][sort],
            // (the site writes Season 2's "collect:4010134")
            None => &game["icons"]["collect"][id.strip_prefix("collect:").unwrap_or(id)],
        };
        let Some(name) = name.as_str() else { continue };
        let icon = match icon_of.get(name) {
            Some(icon) => *icon,
            None => {
                let icon = crate::pictures::kept(pictures, name).map(|p| {
                    world.icons.push(Some(p));
                    world.icons.len() - 1
                });
                icon_of.insert(name.to_string(), icon);
                icon
            }
        };
        if let Some(icon) = icon {
            world.pins[i].icon = icon;
        }
    }
}

/// Each shop with the icon the game's own map has for it (a vendor's money bag, a shirt, a cup of coffee), out of the
/// installed game (pictures.rs); one the game names none for keeps the site's.
fn shop_pictures(world: &mut World, all: &Value, scene: i64, pictures: &Path) {
    let mut icon_of: HashMap<String, Option<usize>> = HashMap::new();
    for r in all["scenes"][scene.to_string()]["shops"].as_array().into_iter().flatten() {
        let (Some(x), Some(z), Some(name)) = (r[0].as_f64(), r[1].as_f64(), r[2].as_str()) else { continue };
        let (ax, ay) = world.region.to_art((x, z));
        let Some(i) = world.pins.iter().position(|p| p.stays() && p.layer != "items" && (f64::from(p.x) - ax).hypot(f64::from(p.y) - ay) < world.region.metre) else { continue };
        let icon = *icon_of.entry(name.to_string()).or_insert_with(|| {
            world.icons.push(Some(crate::pictures::kept(pictures, name)?));
            Some(world.icons.len() - 1)
        });
        if let Some(icon) = icon {
            world.pins[i].icon = icon;
        }
    }
}

/// A loaded world in a few words, for the log.
pub fn summed(w: &World) -> String {
    let bare = w.pins.iter().filter(|p| w.icons.get(p.icon).is_none_or(Option::is_none)).count();
    format!("{} pins of {} kinds ({bare} without a picture: not drawn), {} floors, {} Journal pages at another pin's place", w.pins.len(), w.kinds.len(), w.floors.len(), w.beside.len())
}

/// For the log, once each start: what each kind of a world's pins is drawn with, a line a layer. `names`: the kept
/// icons' file names (pins.json), in World::icons' order; an icon after them is a Journal page's from the installed game
/// (pictures.rs) or one this plug-in draws itself (a dig spot's, a page's whose picture is not there). A tester saw "purple diamonds where Lumins should be": this says which kind has which
/// picture, and which picture is not there.
pub fn told(world: &World, names: &[String]) -> Vec<String> {
    let mut kinds: std::collections::BTreeMap<usize, (usize, std::collections::BTreeSet<usize>)> = Default::default();
    for p in &world.pins {
        let k = kinds.entry(p.kind).or_default();
        k.0 += 1;
        k.1.insert(p.icon);
    }
    let there = |i: usize| world.icons.get(i).is_some_and(Option::is_some);
    let icon = |i: usize| match (names.get(i), there(i)) {
        (Some(n), true) => n.get(..8).unwrap_or(n).to_string(),
        (Some(n), false) => format!("{} NOT THERE", n.get(..8).unwrap_or(n)),
        (None, true) => "the game's own or drawn here".into(),
        (None, false) => "none".into(),
    };
    let mut layers: std::collections::BTreeMap<&str, Vec<String>> = Default::default();
    for (k, (pins, icons)) in &kinds {
        let with = match icons.len() {
            1 | 2 => icons.iter().map(|i| icon(*i)).collect::<Vec<_>>().join(", "),
            n => format!("{n} icons, {} not there", icons.iter().filter(|i| !there(**i)).count()),
        };
        layers.entry(world.kinds[*k].layer.as_str()).or_default().push(format!("{} x{pins} [{with}]", world.kinds[*k].name));
    }
    layers.into_iter().map(|(layer, kinds)| format!("pins of {}, {layer} ({} kinds): {}", world.region.name, kinds.len(), kinds.join("; "))).collect()
}

/// Which of the Journey Journal's pages lie at another pin's very place (World::beside): within a metre and a half, as
/// one thing's two rows do (`spots`). In Breezy Plains on 21 Dec 2026: the pages of the quests of the Alphas Scorchhowl
/// and Glynsera and of an Elite Pathfinder Challenge, and a chest's at the Omega Infergon (0.0 to 0.1 m); the next
/// nearest is 4.2 m off. Drawn as pins of their own they covered those, as a tester reported.
pub fn pair_pages(world: &mut World) {
    let near = 1.5 * world.region.metre;
    world.beside = world.pins.iter().enumerate().filter(|(_, p)| p.page()).filter_map(|(i, p)| {
        let there: Vec<usize> = world.pins.iter().enumerate()
            .filter(|(_, q)| !q.page() && f64::from(q.x - p.x).hypot(f64::from(q.y - p.y)) <= near)
            .map(|(j, _)| j).collect();
        (!there.is_empty()).then_some((i, there))
    }).collect();
}

/// A Wild Hiding Spot is what a dig spot gives: the site lists both, each hiding spot (all 223, 24 Dec 2026) within a metre
/// of a dig spot of its own. They are one find: marking one marks the other, and one done, the other is.
pub fn pair_digs(world: &mut World) {
    let digs: Vec<usize> = (0..world.pins.len()).filter(|i| world.pins[*i].key.starts_with("dig@") || world.pins[*i].key.starts_with("dig_spot@")).collect();
    let mut twins = HashMap::new();
    for i in (0..world.pins.len()).filter(|i| world.pins[*i].key.starts_with("source:wild_hiding_spot@")) {
        let far = |j: usize| f64::from(world.pins[i].x - world.pins[j].x).hypot(f64::from(world.pins[i].y - world.pins[j].y));
        let Some(j) = digs.iter().copied().filter(|j| !twins.contains_key(j)).min_by(|a, b| far(*a).total_cmp(&far(*b))).filter(|j| far(*j) <= world.region.metre) else { continue };
        twins.extend([(i, j), (j, i)]);
        if let (Some(a), Some(b)) = (world.pins[i].check.clone(), world.pins[j].check.clone()) {
            for (a, b) in [(a.clone(), b.clone()), (b, a)] {
                let to = world.links.entry(a).or_default();
                if !to.contains(&b) {
                    to.push(b);
                }
            }
        }
    }
    world.twins = twins;
}

/// An Alpha or an Omega (and its reward) as the game's own map shows it, without a badge: the Aniimo's portrait in a
/// diamond, an Alpha's red-edged with two horns, an Omega's pale with four and the portrait smaller (both seen on
/// Whisperwake Isles' map, 23 Dec 2026; the Omega one beaten already). The badge stays with the pin, which tells an Alpha
/// or an Omega by it, as one without a picture. (There are the two badges, and Whisperwake Isles' list has its Omegas'
/// rewards alone, not the Omegas: a badge that is not the Alphas' is an Omega's.)
fn boss_icons(world: &mut World) {
    let of = |kind: &str| world.pins.iter().find(|p| p.key.contains(kind)).and_then(|p| p.badge);
    let (alpha, omega) = (of(":special:alpha@"), of(":special:omega@"));
    let mut framed: HashMap<(usize, bool), Option<usize>> = HashMap::new();
    let mut bare = None;
    for i in 0..world.pins.len() {
        let p = &world.pins[i];
        if p.badge.is_none() || alpha.or(omega).is_none() || !(p.boss() || p.field_boss()) {
            continue;
        }
        let (face, is_omega) = (p.icon, p.badge == omega || alpha.is_some() && p.badge != alpha);
        let icon = *framed.entry((face, is_omega)).or_insert_with(|| {
            let made = in_diamond(world.icons.get(face)?.as_ref()?, is_omega)?;
            world.icons.push(Some(made));
            Some(world.icons.len() - 1)
        });
        let Some(icon) = icon else { continue };
        let none = *bare.get_or_insert_with(|| { world.icons.push(None); world.icons.len() - 1 });
        (world.pins[i].icon, world.pins[i].badge) = (icon, Some(none));
    }
    // (the site's list has the game's own mark of one as a pin too, at the very place of its reward: the same picture,
    // or it looks out from behind the other's)
    let Some(none) = bare else { return };
    let framed: Vec<(f32, f32, usize)> = world.pins.iter().filter(|p| p.badge == Some(none)).map(|p| (p.x, p.y, p.icon)).collect();
    for p in world.pins.iter_mut().filter(|p| p.key.starts_with("current-poi-10304@") || p.key.starts_with("current-poi-10404@")) {
        if let Some(there) = framed.iter().find(|f| (f.0 - p.x).hypot(f.1 - p.y) < 2.0) {
            p.icon = there.2;
        }
    }
}

/// A portrait cut to a diamond: an Alpha's dark, with a red edge, a red glow and two horns; an Omega's grey, with a pale
/// edge and four horns.
fn in_diamond(face: &tiny_skia::Pixmap, omega: bool) -> Option<tiny_skia::Pixmap> {
    use tiny_skia::{Color, FillRule, FilterQuality, Mask, PathBuilder, Pixmap, PixmapPaint, Stroke, Transform};
    const SIDE: f32 = 96.0;
    let (mid, half, id) = (SIDE / 2.0, 38.0, Transform::identity());
    let shape = |pts: &[(f32, f32)]| {
        let mut b = PathBuilder::new();
        b.move_to(pts[0].0, pts[0].1);
        for &(x, y) in &pts[1..] {
            b.line_to(x, y);
        }
        b.close();
        b.finish()
    };
    let diamond = shape(&[(mid, mid - half), (mid + half, mid), (mid, mid + half), (mid - half, mid)])?;
    let mut p = Pixmap::new(SIDE as u32, SIDE as u32)?;
    for (width, a) in [(15.0, 40), (10.0, 70)] {
        let glow = if omega { Color::from_rgba8(40, 40, 46, a) } else { Color::from_rgba8(235, 70, 80, a) };
        p.stroke_path(&diamond, &paint(glow), &Stroke { width, ..Stroke::default() }, id, None);
    }
    let edge = if omega { Color::from_rgba8(222, 222, 222, 255) } else { Color::from_rgba8(255, 120, 120, 255) };
    for (side, up) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)].into_iter().take(if omega { 4 } else { 2 }) {
        let horn = shape(&[(mid + side * 29.0, mid + up * 31.0), (mid + side * 28.0, mid + up * 12.0), (mid + side * 14.0, mid + up * 26.0)])?;
        p.fill_path(&horn, &paint(edge), FillRule::Winding, id, None);
    }
    let ground = if omega { Color::from_rgba8(112, 112, 114, 255) } else { Color::from_rgba8(52, 46, 58, 255) };
    p.fill_path(&diamond, &paint(ground), FillRule::Winding, id, None);
    let mut mask = Mask::new(SIDE as u32, SIDE as u32)?;
    mask.fill_path(&diamond, FillRule::Winding, true, id);
    let k = SIDE * if omega { 0.62 } else { 0.8 } / face.width().max(face.height()) as f32;
    let at = Transform::from_row(k, 0.0, 0.0, k, mid - face.width() as f32 * k / 2.0, mid - face.height() as f32 * k / 2.0);
    p.draw_pixmap(0, 0, face.as_ref(), &PixmapPaint { quality: FilterQuality::Bicubic, ..PixmapPaint::default() }, at, Some(&mask));
    p.stroke_path(&diamond, &paint(edge), &Stroke { width: 4.5, ..Stroke::default() }, id, None);
    Some(p)
}

/// A journal page's pin while its own picture is not there (pictures.rs): a book (Writings), a framed picture
/// (Landscapes), a gem (Curio), outlined dark.
fn journal_icon(part: &str) -> Option<tiny_skia::Pixmap> {
    use tiny_skia::{Color, FillRule, PathBuilder, Rect, Stroke, Transform};
    let mut p = tiny_skia::Pixmap::new(64, 64)?;
    let dark = paint(Color::from_rgba8(30, 24, 18, 255));
    let line = Stroke { width: 3.5, ..Stroke::default() };
    let id = Transform::identity();
    let shape = |pts: &[(f32, f32)]| {
        let mut b = PathBuilder::new();
        b.move_to(pts[0].0, pts[0].1);
        for &(x, y) in &pts[1..] {
            b.line_to(x, y);
        }
        b.close();
        b.finish()
    };
    match part {
        "Writings" => {
            // an open book: two pages and its spine
            for page in [shape(&[(32.0, 16.0), (6.0, 10.0), (6.0, 50.0), (32.0, 56.0)])?, shape(&[(32.0, 16.0), (58.0, 10.0), (58.0, 50.0), (32.0, 56.0)])?] {
                p.fill_path(&page, &paint(Color::from_rgba8(246, 236, 210, 255)), FillRule::Winding, id, None);
                p.stroke_path(&page, &dark, &line, id, None);
            }
            for (x0, x1) in [(12.0, 27.0), (37.0, 52.0)] {
                for y in [24.0, 32.0, 40.0] {
                    let mut b = PathBuilder::new();
                    b.move_to(x0, y);
                    b.line_to(x1, y);
                    p.stroke_path(&b.finish()?, &paint(Color::from_rgba8(120, 96, 70, 255)), &Stroke { width: 2.0, ..Stroke::default() }, id, None);
                }
            }
        }
        "Landscapes" => {
            // a framed picture: sky, a hill, a sun
            let frame = PathBuilder::from_rect(Rect::from_xywh(5.0, 10.0, 54.0, 44.0)?);
            p.fill_path(&frame, &paint(Color::from_rgba8(150, 200, 240, 255)), FillRule::Winding, id, None);
            let hill = shape(&[(7.0, 52.0), (24.0, 30.0), (36.0, 42.0), (44.0, 34.0), (57.0, 52.0)])?;
            p.fill_path(&hill, &paint(Color::from_rgba8(90, 160, 80, 255)), FillRule::Winding, id, None);
            let sun = PathBuilder::from_circle(46.0, 21.0, 5.0)?;
            p.fill_path(&sun, &paint(Color::from_rgba8(250, 210, 70, 255)), FillRule::Winding, id, None);
            p.stroke_path(&frame, &paint(Color::from_rgba8(130, 90, 50, 255)), &Stroke { width: 5.0, ..Stroke::default() }, id, None);
        }
        _ => {
            // a cut gem
            let gem = shape(&[(18.0, 10.0), (46.0, 10.0), (58.0, 24.0), (32.0, 58.0), (6.0, 24.0)])?;
            p.fill_path(&gem, &paint(Color::from_rgba8(190, 120, 230, 255)), FillRule::Winding, id, None);
            let facets = shape(&[(6.0, 24.0), (58.0, 24.0), (32.0, 58.0)])?;
            p.fill_path(&facets, &paint(Color::from_rgba8(150, 80, 200, 255)), FillRule::Winding, id, None);
            p.stroke_path(&gem, &dark, &line, id, None);
        }
    }
    Some(p)
}

#[cfg(test)]
mod spots_by_hand {
    use super::*;

    /// By hand: a world's dig spots and the respawn times its gatherables got (`OW_DATA`, `OW_WORLD`).
    #[test]
    #[ignore]
    fn spots_loaded() {
        let w = load(Path::new(&std::env::var("OW_DATA").unwrap()), &REGIONS[std::env::var("OW_WORLD").map_or(0, |v| v.parse().unwrap())], &|_| {}).unwrap();
        let mut by: std::collections::BTreeMap<String, std::collections::BTreeMap<String, u32>> = Default::default();
        for p in w.pins.iter().filter(|p| p.layer == "items") {
            *by.entry(w.kinds[p.kind].name.clone()).or_default().entry(p.respawn.map_or("none".into(), |s| if s == NEVER { "once".into() } else { s.to_string() })).or_default() += 1;
        }
        for (k, v) in by {
            println!("{k}: {v:?}");
        }
        for f in &w.floors {
            println!("floor {}: {} dig spots", f.region.name, f.pins.iter().filter(|p| p.check.as_deref().is_some_and(|c| c.contains(":dig_spot:"))).count());
        }
        // beside the site's list of them (`OW_DIGS`, a JSON list with completion_id), when given
        if let Ok(file) = std::env::var("OW_DIGS") {
            let site: Value = serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
            let theirs: HashSet<String> = site.as_array().unwrap().iter().filter(|d| d["map_id"] == w.region.id).filter_map(|d| d["completion_id"].as_str().map(str::to_string)).collect();
            let ours: HashSet<String> = w.pins.iter().filter_map(|p| p.check.clone()).filter(|c| c.contains(":dig_spot:")).collect();
            println!("dig ids: site {}, here {}, same {}, only site {:?}, only here {:?}", theirs.len(), ours.len(), theirs.intersection(&ours).count(), theirs.difference(&ours).take(5).collect::<Vec<_>>(), ours.difference(&theirs).take(5).collect::<Vec<_>>());
        }
        // no two pins of the world with one checklist id
        let mut seen: HashMap<&str, usize> = HashMap::new();
        for p in &w.pins {
            if let Some(c) = &p.check {
                *seen.entry(c.as_str()).or_default() += 1;
            }
        }
        let twice: Vec<_> = seen.iter().filter(|(_, n)| **n > 1).map(|(c, n)| format!("{c} x{n}")).collect();
        println!("checklist ids on two pins or more: {} {:?}", twice.len(), twice.iter().take(5).collect::<Vec<_>>());
    }
}

/// The dig spots and respawn times read from the game installed on this PC (its pmdata.bin), as `spots` takes them:
/// kept in the data folder until the game's data changes (its size and time), so an update of the game is followed by
/// itself. None where the game or a table can't be read (the bundled copy is used then).
pub fn live_spots(data: &Path) -> Option<Value> {
    let pm = alogs_gamedata::gamedata::find_game_data(Some(&crate::follow::player_log()))?;
    spots_of(data, &pm)
}

/// The same of the game whose data tables are at `pm`.
fn spots_of(data: &Path, pm: &Path) -> Option<Value> {
    use alogs_pyval::Value as V;
    let meta = std::fs::metadata(pm).ok()?;
    let stamp = format!("{}-{}", meta.len(), meta.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs());
    let kept = data.join("maps").join(format!("game-{GAME_FORMAT}-{stamp}.json"));
    if let Some(v) = std::fs::read(&kept).ok().and_then(|b| serde_json::from_slice(&b).ok()) {
        return Some(v);
    }
    let mut pm_data = alogs_gamedata::pmdata::PmData::open(pm).ok()?;
    // the game's English text, for what its marks and things are called (without it they keep the site's names)
    let text = alogs_gamedata::gamedata::GameText::open(pm).ok();
    let chests = pm_data.table("chest_data").ok()?;
    let dig = dug_up(&chests);
    let num = |v: &V, i: i64| v.as_dict().and_then(|d| d.get(&V::Int(i))).and_then(V::as_f64);
    let round = |v: f64| (v * 100.0).round() / 100.0;
    let mut scenes = serde_json::Map::new();
    for scene in [3000, 3003, 501] {
        let (Ok(ents), Ok(spawners)) = (pm_data.table(&format!("Scene.{scene}.scene_entity_data")), pm_data.table(&format!("Scene.{scene}.scene_spawner_data"))) else { continue };
        let (mut collect, mut digs, mut once) = (vec![], vec![], vec![]);
        for (k, e) in ents.as_dict().into_iter().flat_map(|d| d.iter()) {
            let p = e.get("position");
            let (Some(x), Some(h), Some(z)) = (num(p, 1), num(p, 2), num(p, 3)) else { continue };
            let id = e.get("idInType").as_i64().unwrap_or(0);
            if e.get("subType").as_str() == Some("Chest")
                && let (Some(thing), Some(chest)) = (k.as_i64().or_else(|| k.as_str()?.parse().ok()), chests.as_dict().and_then(|c| c.get(&V::Int(id))))
                && let Some(spawner) = e.get("spawnerId").as_i64().and_then(|s| spawners.as_dict()?.get(&V::Int(s)))
                && only_once(chest, spawner)
            {
                once.push(thing);
            }
            match e.get("subType").as_str() {
                Some("CollectItem") => {
                    let s = e.get("spawnerId").as_i64().and_then(|sid| spawners.as_dict()?.get(&V::Int(sid)));
                    collect.push(serde_json::json!([round(x), round(z), round(h), id, s.and_then(own_time)]));
                }
                Some("Chest") if dig.contains(&id) => digs.push(serde_json::json!([round(x), round(z), round(h), id])),
                _ => {}
            }
        }
        let things = crate::live::read_scene(&mut pm_data, text.as_ref(), scene);
        scenes.insert(scene.to_string(), serde_json::json!({ "collect": collect, "dig": digs, "once": once, "things": things, "shops": crate::live::shops(&mut pm_data, scene) }));
    }
    // a world read empty where the bundled copy has something (a table this reader can't make sense of any more): the
    // bundled copy's, which is better than none
    let bundled: Value = serde_json::from_str(SPOTS).unwrap_or_default();
    for (scene, s) in &mut scenes {
        let empty = |v: &Value| v["collect"].as_array().is_none_or(Vec::is_empty) && v["dig"].as_array().is_none_or(Vec::is_empty);
        if empty(s) && !empty(&bundled["scenes"][scene.as_str()]) {
            // its things (map marks still read where the entities aren't) stay; live.rs keeps a kind they don't fit
            let things = s["things"].take();
            *s = bundled["scenes"][scene.as_str()].clone();
            s["things"] = things;
        }
    }
    // what all of it gives (gives.rs)
    let placed: std::collections::BTreeSet<(bool, i64)> = scenes.values().flat_map(|s| s["things"].as_array().into_iter().flatten())
        .filter_map(|t| Some((match t[0].as_str()? { "Chest" => true, "CollectItem" => false, _ => return None }, t[2].as_i64()?))).collect();
    let gives = crate::gives::read(&mut pm_data, &placed);
    // the Journey Journal's pages, where the open world gives them (journal.rs)
    let scene_ids: Vec<i64> = REGIONS.iter().map(|r| r.scene).collect();
    let journal = crate::journal::rows_of(&crate::journal::finds(&mut |t| pm_data.table(t).ok(), &scene_ids));
    let v = serde_json::json!({ "build": stamp, "scenes": scenes, "journal": journal, "gives": gives, "icons": crate::live::icons(&mut pm_data), "worlds": pm_data.table("scene_data").map(|t| crate::news::worlds(&t)).unwrap_or_default() });
    // the copies of older game data go, once what the update brought is told (news.rs)
    let (mut last, mut older): (Option<(std::time::SystemTime, PathBuf)>, Vec<PathBuf>) = (None, vec![]);
    for old in std::fs::read_dir(data.join("maps")).into_iter().flatten().flatten() {
        let name = old.file_name().to_string_lossy().to_string();
        if (name.starts_with("spots-") || name.starts_with("game-")) && name.ends_with(".json") {
            if name.starts_with("game-") && let Ok(t) = old.metadata().and_then(|m| m.modified()) && last.as_ref().is_none_or(|l| t > l.0) {
                last = Some((t, old.path()));
            }
            older.push(old.path());
        }
    }
    if let Some(old) = last.and_then(|l| std::fs::read(l.1).ok()).and_then(|b| serde_json::from_slice::<Value>(&b).ok()) {
        crate::news::read_anew(&data.join("maps"), &old, &v);
    }
    for old in older {
        let _ = std::fs::remove_file(old);
    }
    let _ = whole(&kept, v.to_string().as_bytes());
    Some(v)
}

/// The chests that are dig spots (`chest_data`): named for digging or a mound to look at, and with something in them. The
/// ones without are Whisperwake Isles' places for a treasure hunt (types 19087 and 19088, 12 of them: up to 0.5.20 pins, with
/// nothing to find there).
fn dug_up(chests: &alogs_pyval::Value) -> HashSet<i64> {
    chests.as_dict().into_iter().flat_map(|d| d.iter())
        .filter(|(_, v)| v.get("editorName").as_str().is_some_and(|n| n.contains("挖掘")) || v.get("model").as_str().is_some_and(|m| m.contains("Mound")))
        .filter(|(_, v)| v.get("reward").truthy())
        .filter_map(|(k, _)| k.as_i64().or_else(|| k.as_str()?.parse().ok())).collect()
}

/// The seconds after which this spawner brings back what was taken, where it says so itself. Every spawner of a plant that
/// brings it back has a time of its own (sorts 1, 3 and 4), 75 of them without the mark that it goes before the default. Those
/// that only put it there (0 as the place is loaded, 2 by a script) have none, and the default of 60 s isn't theirs.
fn own_time(spawner: &alogs_pyval::Value) -> Option<i64> {
    let its = spawner.get("overrideDiedRefreshInterval").truthy() || matches!(spawner.get("spawnType").as_i64(), Some(1 | 3 | 4));
    spawner.get("diedRefreshInterval").as_i64().filter(|s| its && *s > 0)
}

/// Whether a player can take a thing of this chest_data row, put there by this spawner, once and for all. The game counts what
/// each player took (its Utils.openChestLimit): as often as `interactCount` says, once where the row names none, without end at
/// -1. Not what goes to whoever opens it (chestType 3), nor what its spawner brings back or gives a time of its own.
fn only_once(chest: &alogs_pyval::Value, spawner: &alogs_pyval::Value) -> bool {
    let count = chest.get("interactCount");
    let kind = spawner.get("spawnType").as_i64();
    (if count.is_none() { Some(1) } else { count.as_i64() }) == Some(1) && chest.get("chestType").as_i64() != Some(3) && matches!(kind, Some(0 | 11))
        && !(spawner.get("overrideDiedRefreshInterval").truthy() && spawner.get("diedRefreshInterval").as_i64().is_some_and(|s| s > 0))
}

/// What the kept copy of the game's data holds: a new one is read when this changes.
const GAME_FORMAT: u32 = 12;

#[cfg(test)]
mod live_by_hand {
    use super::*;
    use std::collections::BTreeMap;

    /// By hand, after an update of the game: what the plug-in makes of two of its builds, kind by kind and pin by pin,
    /// each through all of it (the game's tables, the site's list laid over them, the world as shown). `OW_OLD` and
    /// `OW_NEW`: each build's `pmdata.bin`, where the game has it (LuaScripts.xdf four folders up). `OW_OLD_DATA`
    /// and `OW_NEW_DATA`: a copy each of the plug-in's data folder, without its `game-*.json`.
    #[test]
    #[ignore]
    fn two_builds() {
        let path = |k: &str| PathBuf::from(std::env::var(k).unwrap());
        type Told = BTreeMap<String, (String, f32, f32, Option<f32>, Option<u32>)>;
        let read = |which: &str| -> (Value, Vec<(Told, usize)>) {
            let (pm, data) = (path(&format!("OW_{which}")), path(&format!("OW_{which}_DATA")));
            let game = spots_of(&data, &pm).expect("the game's data");
            let worlds = REGIONS.iter().map(|r| {
                make_pins(&data.join("maps").join(r.id), r, Some(&game), false, true, &|s| println!("{which}: {s}")).unwrap();
                let w = kept(&data, r).unwrap();
                let bare = w.pins.iter().filter(|p| w.kinds[p.kind].name.is_empty()).count();
                (w.pins.iter().map(|p| (p.key.clone(), (format!("{}: {}", p.layer, w.kinds[p.kind].name), p.x, p.y, p.height, p.respawn))).collect(), bare)
            }).collect();
            (game, worlds)
        };
        let ((old, was), (new, now)) = (read("OLD"), read("NEW"));
        println!("new worlds and kinds: {}", crate::news::compare(&old, &new, 0).unwrap_or_default());
        println!("journal pages {} -> {}", old["journal"].as_array().map_or(0, Vec::len), new["journal"].as_array().map_or(0, Vec::len));
        for (n, r) in REGIONS.iter().enumerate() {
            let s = |v: &Value, k: &str| v["scenes"][r.scene.to_string()][k].as_array().map_or(0, Vec::len);
            println!("== {}: pins {} -> {}, without a name {} -> {}", r.name, was[n].0.len(), now[n].0.len(), was[n].1, now[n].1);
            for k in ["things", "collect", "dig", "shops"] {
                println!("   {k}: {} -> {}", s(&old, k), s(&new, k));
            }
            let count = |t: &Told| { let mut m = BTreeMap::<String, usize>::new(); t.values().for_each(|p| *m.entry(p.0.clone()).or_default() += 1); m };
            let (a, b) = (count(&was[n].0), count(&now[n].0));
            let layers = |m: &BTreeMap<String, usize>| { let mut l = BTreeMap::<String, usize>::new(); m.iter().for_each(|(k, c)| *l.entry(k.split(':').next().unwrap().to_string()).or_default() += c); l };
            println!("   by layer: {:?}\n          -> {:?}", layers(&a), layers(&b));
            for k in a.keys().chain(b.keys()).collect::<std::collections::BTreeSet<_>>() {
                if a.get(k) != b.get(k) {
                    println!("   {k}: {} -> {}", a.get(k).unwrap_or(&0), b.get(k).unwrap_or(&0));
                }
            }
            for (k, p) in was[n].0.iter().filter(|p| !now[n].0.contains_key(p.0)) { println!("   gone {k} {p:?}"); }
            for (k, p) in now[n].0.iter().filter(|p| !was[n].0.contains_key(p.0)) { println!("   added {k} {p:?}"); }
            for (k, p) in &was[n].0 {
                if let Some(q) = now[n].0.get(k).filter(|q| *q != p) {
                    println!("   changed {k} {}: {:.1} m on the map, height {:?} -> {:?}, back after {:?} -> {:?}{}", p.0, f64::from((p.1 - q.1).hypot(p.2 - q.2)) / r.metre, p.3, q.3, p.4, q.4, if p.0 == q.0 { String::new() } else { format!(", now {}", q.0) });
                }
            }
        }
    }

    /// By hand: every type of chest the installed game names for digging, whether it counts, and how many a world has.
    #[test]
    #[ignore]
    fn what_is_dug_up() {
        use alogs_pyval::Value as V;
        let pm = alogs_gamedata::gamedata::find_game_data(Some(&crate::follow::player_log())).unwrap();
        let mut d = alogs_gamedata::pmdata::PmData::open(&pm).unwrap();
        let chests = d.table("chest_data").unwrap();
        let dig = dug_up(&chests);
        // (gives.rs tells them by the action they are taken by: the two must name the same ones)
        let act: HashSet<i64> = chests.as_dict().unwrap().iter().filter(|(_, v)| v.get("actionPrototypeId").as_i64() == Some(crate::gives::DIG)).filter_map(|(k, _)| k.as_i64()).collect();
        println!("only by name: {:?}, only by action: {:?}", dig.difference(&act).collect::<Vec<_>>(), act.difference(&dig).collect::<Vec<_>>());
        for scene in [3000, 3003, 501] {
            let ents = d.table(&format!("Scene.{scene}.scene_entity_data")).unwrap();
            let mut count: BTreeMap<i64, usize> = BTreeMap::new();
            for (_, e) in ents.as_dict().into_iter().flat_map(|d| d.iter()).filter(|(_, e)| e.get("subType").as_str() == Some("Chest")) {
                *count.entry(e.get("idInType").as_i64().unwrap_or(0)).or_default() += 1;
            }
            println!("scene {scene}: {} dig spots", count.iter().filter(|c| dig.contains(c.0)).map(|c| c.1).sum::<usize>());
            for (id, n) in count {
                let Some(row) = chests.as_dict().and_then(|c| c.get(&V::Int(id))) else { continue };
                let (name, model) = (row.get("editorName").as_str().unwrap_or(""), row.get("model").as_str().unwrap_or(""));
                if name.contains("挖掘") || model.contains("Mound") || dig.contains(&id) {
                    println!("  {id} x{n} {} reward {:?} {name} {model}", if dig.contains(&id) { "yes" } else { "NO " }, row.get("reward"));
                }
            }
        }
    }

    /// By hand: whether the game's scene tables can be read here, and how big they come out.
    #[test]
    #[ignore]
    fn scene_tables() {
        let pm = alogs_gamedata::gamedata::find_game_data(Some(&crate::follow::player_log())).unwrap();
        let mut d = alogs_gamedata::pmdata::PmData::open(&pm).unwrap();
        for t in ["Scene.3000.scene_entity_data", "Scene.3000.scene_spawner_data", "Scene.3003.scene_entity_data"] {
            let t0 = std::time::Instant::now();
            match d.table(t) {
                Ok(v) => println!("{t}: {} rows, {} ms", v.as_dict().map_or(0, |x| x.len()), t0.elapsed().as_millis()),
                Err(e) => println!("{t}: {e}"),
            }
        }
    }
}


/// A dig spot's pin (the game draws none on its maps): a heap of earth with a spade in it, outlined dark so it reads on
/// any ground. The owner's pick of four, 20 Dec 2026.
fn dig_icon() -> Option<tiny_skia::Pixmap> {
    use tiny_skia::{Color, FillRule, PathBuilder, Stroke, Transform};
    let mut p = tiny_skia::Pixmap::new(64, 64)?;
    let mut b = PathBuilder::new();
    b.move_to(4.0, 60.0);
    b.cubic_to(12.0, 34.0, 52.0, 34.0, 60.0, 60.0);
    b.close();
    let mound = b.finish()?;
    p.fill_path(&mound, &paint(Color::from_rgba8(150, 98, 52, 255)), FillRule::Winding, Transform::identity(), None);
    p.stroke_path(&mound, &paint(Color::from_rgba8(60, 38, 20, 255)), &Stroke { width: 3.0, ..Stroke::default() }, Transform::identity(), None);
    spade(&mut p, Transform::from_translate(14.0, 0.0).pre_scale(0.62, 0.62).pre_rotate_at(30.0, 32.0, 32.0))?;
    Some(p)
}

fn paint(c: tiny_skia::Color) -> tiny_skia::Paint<'static> {
    tiny_skia::Paint { shader: tiny_skia::Shader::SolidColor(c), anti_alias: true, ..tiny_skia::Paint::default() }
}

/// A spade with a grip and a blade, drawn in a 64-unit square through `t`.
fn spade(p: &mut tiny_skia::Pixmap, t: tiny_skia::Transform) -> Option<()> {
    use tiny_skia::{Color, FillRule, LineCap, PathBuilder, Stroke};
    let (dark, wood) = (paint(Color::from_rgba8(30, 22, 14, 255)), paint(Color::from_rgba8(150, 100, 55, 255)));
    let line = |w: f32| Stroke { width: w, line_cap: LineCap::Round, ..Stroke::default() };
    for (a, b2, outer, inner) in [((32.0, 6.0), (32.0, 36.0), 9.0, 5.0), ((25.0, 5.0), (39.0, 5.0), 8.0, 4.0)] {
        let mut b = PathBuilder::new();
        b.move_to(a.0, a.1);
        b.line_to(b2.0, b2.1);
        let l = b.finish()?;
        p.stroke_path(&l, &dark, &line(outer), t, None);
        p.stroke_path(&l, &wood, &line(inner), t, None);
    }
    let mut b = PathBuilder::new();
    b.move_to(22.0, 34.0);
    b.line_to(42.0, 34.0);
    b.line_to(42.0, 48.0);
    b.quad_to(42.0, 60.0, 32.0, 62.0);
    b.quad_to(22.0, 60.0, 22.0, 48.0);
    b.close();
    let blade = b.finish()?;
    p.fill_path(&blade, &paint(Color::from_rgba8(190, 198, 206, 255)), FillRule::Winding, t, None);
    p.stroke_path(&blade, &dark, &Stroke { width: 3.0, ..Stroke::default() }, t, None);
    Some(())
}

#[cfg(test)]
mod dig_icon_by_hand {
    /// By hand (`OW_OUT`): the dig spot's pin and the journal's, big and small.
    #[test]
    #[ignore]
    fn dig_icon_picture() {
        let icon = super::dig_icon().unwrap();
        let mut sheet = tiny_skia::Pixmap::new(260, 160).unwrap();
        sheet.fill(tiny_skia::Color::from_rgba8(150, 170, 95, 255));
        sheet.draw_pixmap(0, 0, icon.as_ref(), &tiny_skia::PixmapPaint::default(), tiny_skia::Transform::from_scale(2.2, 2.2), None);
        sheet.draw_pixmap(0, 0, icon.as_ref(), &tiny_skia::PixmapPaint { quality: tiny_skia::FilterQuality::Bilinear, ..Default::default() }, tiny_skia::Transform::from_translate(190.0, 60.0).pre_scale(0.53, 0.53), None);
        sheet.save_png(std::path::Path::new(&std::env::var("OW_OUT").unwrap()).join("dig-icon.png")).unwrap();
        // the journal's pins, big and small
        let mut sheet = tiny_skia::Pixmap::new(420, 160).unwrap();
        sheet.fill(tiny_skia::Color::from_rgba8(150, 170, 95, 255));
        for (n, part) in crate::journal::PARTS.iter().enumerate() {
            let icon = super::journal_icon(part).unwrap();
            let x = n as f32 * 140.0;
            sheet.draw_pixmap(0, 0, icon.as_ref(), &tiny_skia::PixmapPaint::default(), tiny_skia::Transform::from_translate(x, 0.0).pre_scale(1.6, 1.6), None);
            sheet.draw_pixmap(0, 0, icon.as_ref(), &tiny_skia::PixmapPaint { quality: tiny_skia::FilterQuality::Bilinear, ..Default::default() }, tiny_skia::Transform::from_translate(x + 30.0, 115.0).pre_scale(0.53, 0.53), None);
        }
        sheet.save_png(std::path::Path::new(&std::env::var("OW_OUT").unwrap()).join("journal-icons.png")).unwrap();
    }
}

#[cfg(test)]
mod live_compare {
    use super::*;

    /// By hand: kind by kind and world by world, the site's pins beside the game's (`OW_DATA` a data folder, where
    /// the game's data is kept read; `OW_LIST` shows that many of the missing, added and left-out ones a kind).
    #[test]
    #[ignore]
    fn site_beside_game() {
        let data = PathBuf::from(std::env::var("OW_DATA").unwrap());
        std::fs::create_dir_all(data.join("maps")).unwrap();
        let list: usize = std::env::var("OW_LIST").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
        let t0 = std::time::Instant::now();
        let game = live_spots(&data).expect("the game's data");
        println!("game data {} read in {} ms", game["build"], t0.elapsed().as_millis());
        let index: Value = serde_json::from_slice(&get("data/map_site_data.json", 20_000_000).unwrap()).unwrap();
        for r in &REGIONS {
            let map = index["maps"].as_array().unwrap().iter().find(|m| m["id"] == r.id).unwrap();
            let (w, h) = (map["width"].as_f64().unwrap() * r.art, map["height"].as_f64().unwrap() * r.art);
            let things = game["scenes"][r.scene.to_string()]["things"].as_array().cloned().unwrap_or_default();
            let mut site: Value = serde_json::from_slice(&get(map["data_url"].as_str().unwrap(), 60_000_000).unwrap()).unwrap();
            let before = site.clone();
            let tallies = crate::live::merge(&mut site, &things, r, w, h, None, &HashSet::new()).tallies;
            // the checklist ids: the same set, pin for pin
            let ids = |d: &Value| { let (pins, _, _) = take_pins(d, w, h, &HashSet::new()); pins.iter().filter_map(|p| p.check.clone()).collect::<std::collections::BTreeSet<_>>() };
            let (was, now) = (ids(&before), ids(&site));
            println!("checklist ids: site {}, live {}, only site {:?}, only live {:?}", was.len(), now.len(), was.difference(&now).take(5).collect::<Vec<_>>(), now.difference(&was).take(5).collect::<Vec<_>>());
            println!("\n== {} ({} game rows)", r.name, things.len());
            println!("{:<24} {:>6} {:>6} | {:>6} {:>6} {:>6} | {:>6} {:>6} {:>6} | {:>7} {:>6} {:>6} | {}", "kind", "site", "live", "by id", "by key", "near", "moved", "keys=", "names=", "missing", "added", "older", "from");
            for (k, t) in &tallies {
                println!("{k:<24} {:>6} {:>6} | {:>6} {:>6} {:>6} | {:>6} {:>6} {:>6} | {:>7} {:>6} {:>6} | {}", t.site, t.live, t.by_id, t.by_key, t.by_near, t.moved, t.same_key, t.same_name, t.missing, t.added, t.older, if t.kept_site { "site" } else { "game" });
                for m in t.missing_list.iter().take(list) {
                    println!("    missing {m}");
                }
                for m in t.added_list.iter().take(list) {
                    println!("    added   {m}");
                }
                for m in t.older_list.iter().take(list) {
                    println!("    older   {m}");
                }
            }
        }
    }
}

#[cfg(test)]
mod site_update {
    use super::*;
    use std::collections::BTreeMap;

    /// A respawn time as the site labels it: 8h, 15m, 200s.
    fn label(s: u64) -> String {
        if s % 3600 == 0 { format!("{}h", s / 3600) } else if s % 60 == 0 { format!("{}m", s / 60) } else { format!("{s}s") }
    }

    /// The game's rows of one build's dump (its tables folder), as live.rs names them: what the site's list could see.
    fn rows_of(tables: &Path, scene: i64) -> HashSet<String> {
        let mut out = HashSet::new();
        for (file, tag) in [("scene_mark_point_data", "m"), ("scene_entity_data", "e")] {
            let v: Value = serde_json::from_slice(&std::fs::read(tables.join(format!("Scene.{scene}.{file}.json"))).unwrap_or_default()).unwrap_or_default();
            out.extend(v.as_object().into_iter().flatten().map(|(k, _)| format!("{tag}:{k}")));
        }
        out
    }

    /// By hand: the site's map files brought to the game installed (`OW_DATA` as for site_beside_game, `OW_OUT` where
    /// they go, `OW_BUILD` the game's build number, `OW_SEEN` a dump's tables folder of the build the site's lists were
    /// made from or just after, for Breezy Plains and Whisperwake: their rows it lacks are the site's choice; Astra's
    /// list is older than any dump, so only rows newer than all it knows are added there). Writes data/maps/<map>.json
    /// and site-update.md; nothing is sent anywhere. `OW_SKIP`: rows to leave off all the same. `OW_SITE_DIR`: start from
    /// kept copies of the site's files (data/map_site_data.json and the maps) instead of the site's. Also writes
    /// data/map_site_data.json: each map's counts as its file now has them, and its data_url under the tag `OW_TAG`.
    /// The report sets each file beside the one started from, pin by pin.
    #[test]
    #[ignore]
    fn site_files_from_the_game() {
        let env = |k: &str| std::env::var(k).unwrap();
        let (data, out, build, seen) = (PathBuf::from(env("OW_DATA")), PathBuf::from(env("OW_OUT")), env("OW_BUILD"), PathBuf::from(env("OW_SEEN")));
        std::fs::create_dir_all(out.join("data").join("maps")).unwrap();
        let game = live_spots(&data).expect("the game's data");
        // the site's files to start from: the site's now, or kept copies (`OW_SITE_DIR`, the site's folder layout)
        let site_dir = std::env::var("OW_SITE_DIR").ok().map(PathBuf::from);
        let read = |path: &str, most: u64| -> Value {
            let bytes = match &site_dir {
                Some(dir) => std::fs::read(dir.join(path.split('?').next().unwrap())).unwrap(),
                None => get(path, most).unwrap(),
            };
            serde_json::from_slice(&bytes).unwrap()
        };
        let index: Value = read("data/map_site_data.json", 20_000_000);
        let mut new_index = index.clone();
        let mut report = format!("# Site map data from game build {build}\n\nWritten by overworld-map's `world::site_update` (by hand). Not uploaded.\n");
        for r in &REGIONS {
            let map = index["maps"].as_array().unwrap().iter().find(|m| m["id"] == r.id).unwrap();
            let (w, h) = (map["width"].as_f64().unwrap() * r.art, map["height"].as_f64().unwrap() * r.art);
            let here = &game["scenes"][r.scene.to_string()];
            let things = here["things"].as_array().cloned().unwrap_or_default();
            let url = map["data_url"].as_str().unwrap();
            let mut site: Value = read(url, 60_000_000);
            let start = site.clone();
            // and rows to keep off on purpose (`OW_SKIP`, "e:<id>,m:<id>": a placeholder chest, say)
            let skip: HashSet<String> = std::env::var("OW_SKIP").unwrap_or_default().split(',').filter(|s| !s.is_empty()).map(str::to_string).collect();
            let left_out = (r.scene != 501).then(|| rows_of(&seen, r.scene).union(&skip).cloned().collect::<HashSet<_>>());
            let m = crate::live::merge(&mut site, &things, r, w, h, left_out.as_ref(), &HashSet::new());
            report += &format!("\n## {} (`{}`)\n\n| kind | site | now | moved > 2 m | gone | added |\n|---|---|---|---|---|---|\n", r.name, url.split('?').next().unwrap_or(url));
            for (k, t) in &m.tallies {
                report += &format!("| {k} | {} | {} | {} | {} | {} |\n", t.site, t.live, t.moved, t.missing, t.added);
            }
            for (k, t) in &m.tallies {
                for a in &t.added_list {
                    report += &format!("- added {k}: {a}\n");
                }
                for a in &t.missing_list {
                    report += &format!("- gone {k}: {a}\n");
                }
            }
            // the gatherables' respawn times: this build's (the site's are build 3528012's)
            let metre = r.metre;
            let mut changed: BTreeMap<String, usize> = BTreeMap::new();
            let collect: Vec<(f64, f64, i64, Option<u64>)> = here["collect"].as_array().into_iter().flatten().filter_map(|c| Some((c[0].as_f64()?, c[1].as_f64()?, c[3].as_i64()?, c[4].as_u64().filter(|s| *s > 0)))).collect();
            for s in site["spawns"].as_array_mut().unwrap().iter_mut().filter(|s| s["marker_type"] == "collect_item") {
                let (Some(nx), Some(ny), Some(item)) = (s["normalized"]["x"].as_f64(), s["normalized"]["y"].as_f64(), s["item_id"].as_str().and_then(|i| i.parse::<i64>().ok())) else { continue };
                let (px, py) = (nx * w, ny * h);
                let Some(&(_, _, _, secs)) = collect.iter().filter(|c| c.2 == item).min_by(|a, b| { let d = |c: &(f64, f64, i64, Option<u64>)| { let (x, y) = r.to_art((c.0, c.1)); (x - px).hypot(y - py) }; d(a).total_cmp(&d(b)) })
                    .filter(|c| { let (x, y) = r.to_art((c.0, c.1)); (x - px).hypot(y - py) <= 1.5 * metre }) else { continue };
                // none in the game's data where the site has one: the site's stays (none would make it a one-time find)
                if secs.is_some() && s["respawn_seconds"].as_u64() != secs {
                    *changed.entry(format!("{} {} -> {}", s["display_name"].as_str().unwrap_or(""), s["respawn_label"].as_str().unwrap_or("none"), secs.map_or("none".into(), label))).or_default() += 1;
                    match secs {
                        Some(v) => {
                            s["respawn_seconds"] = serde_json::json!(v);
                            s["respawn_label"] = serde_json::json!(label(v));
                        }
                        None => {
                            if let Some(o) = s.as_object_mut() {
                                o.remove("respawn_seconds");
                                o.remove("respawn_label");
                            }
                        }
                    }
                    s["respawn_status"] = serde_json::json!(format!("Verified from build {build} scene spawner configuration"));
                }
            }
            report += &format!("\nRespawn times changed: {}\n", changed.values().sum::<usize>());
            for (k, n) in &changed {
                report += &format!("- {k}: {n}\n");
            }
            site["patch_build"] = serde_json::json!(build.parse::<i64>().unwrap_or(0));
            let file = url.split('?').next().unwrap().trim_start_matches("./");
            std::fs::write(out.join(file), serde_json::to_string(&site).unwrap()).unwrap();
            report += &changes(&start, &site, w, h);
            // the site's index: this map's file under a new tag (`OW_TAG`), and its counts as the file now has them
            if let Some(m) = new_index["maps"].as_array_mut().and_then(|l| l.iter_mut().find(|m| m["id"] == r.id)) {
                if let Ok(tag) = std::env::var("OW_TAG") {
                    m["data_url"] = serde_json::json!(format!("{file}?v={tag}"));
                }
                let layers = |d: &Value| -> BTreeMap<String, i64> {
                    let mut by = BTreeMap::new();
                    for s in d["spawns"].as_array().into_iter().flatten() {
                        *by.entry(s["layer_id"].as_str().unwrap_or("").to_string()).or_insert(0) += 1;
                    }
                    by
                };
                let (was, now) = (layers(&start), layers(&site));
                let counts = &mut m["counts"];
                if counts.is_object() {
                    counts["spawns"] = serde_json::json!(site["spawns"].as_array().map_or(0, Vec::len));
                    for layer in was.keys().chain(now.keys()).collect::<std::collections::BTreeSet<_>>() {
                        let delta = now.get(layer).copied().unwrap_or(0) - was.get(layer).copied().unwrap_or(0);
                        if delta != 0 && let Some(n) = counts[layer.as_str()].as_i64() {
                            counts[layer.as_str()] = serde_json::json!(n + delta);
                        }
                    }
                }
            }
            // Lumin puzzles and Ambers in one sandbox of the game's that the site's list doesn't link (lumin-routes.js)
            let mut by_sandbox: BTreeMap<i64, Vec<(String, String)>> = BTreeMap::new();
            let sandbox: HashMap<String, i64> = things.iter().filter_map(|t| Some((format!("{}", t[1].as_i64()?), t[7].as_i64()?))).collect();
            for s in site["spawns"].as_array().unwrap() {
                let kind = s["marker_type"].as_str().unwrap_or("");
                if !["lumin_amber", "lumin_event", "lumin_marking"].contains(&kind) {
                    continue;
                }
                let sb = s["source_record_id"].as_str().and_then(|i| sandbox.get(i)).copied()
                    .or_else(|| things.iter().find(|t| t[0] == "m" && { let (x, y) = r.to_art((t[3].as_f64().unwrap(), t[4].as_f64().unwrap())); (x / w - s["normalized"]["x"].as_f64().unwrap_or(9.0)).abs() < 1e-6 && (y / h - s["normalized"]["y"].as_f64().unwrap_or(9.0)).abs() < 1e-6 }).and_then(|t| t[7].as_i64()));
                if let (Some(sb), Some(id)) = (sb.filter(|s| *s != 0), check_id(s, None, &HashSet::new())) {
                    by_sandbox.entry(sb).or_default().push((kind.to_string(), id));
                }
            }
            let mut lumin = get(LUMIN, 10_000_000).ok().and_then(|b| String::from_utf8(b).ok()).map(|t| Lumin::read(&t)).unwrap_or_default();
            lumin.add_data_links(&index["lumin_links"]);
            let mut unlinked = Vec::new();
            for (sb, pins) in &by_sandbox {
                for (_, a) in pins.iter().filter(|p| p.0 == "lumin_amber") {
                    for (_, p) in pins.iter().filter(|p| p.0 != "lumin_amber") {
                        if !lumin.links.get(a).is_some_and(|l| l.contains(p)) && !lumin.links.get(p).is_some_and(|l| l.contains(a)) {
                            unlinked.push(format!("- sandbox {sb}: `{p}` and `{a}`"));
                        }
                    }
                }
            }
            report += &format!("\nLumin puzzle and Amber in one sandbox, not linked on the site: {}\n{}\n", unlinked.len(), unlinked.join("\n"));
        }
        // the index's own copy of the first map (its top-level "map") follows that map's entry
        if let Some(first) = new_index["maps"].as_array().and_then(|l| l.iter().find(|m| m["id"] == new_index["map"]["id"])).cloned() {
            for k in ["data_url", "counts"] {
                if !new_index["map"][k].is_null() {
                    new_index["map"][k] = first[k].clone();
                }
            }
        }
        std::fs::write(out.join("data").join("map_site_data.json"), serde_json::to_string(&new_index).unwrap()).unwrap();
        report += &format!("\n## Index (`data/map_site_data.json`)\n\n{}\n", index_changes(&index, &new_index));
        std::fs::write(out.join("site-update.md"), report).unwrap();
    }

    /// What a map file's pins changed from `was` to `now`, pin by pin (by item and key): ids gone or new, names, the
    /// site's x/y, and places (`normalized`, on art `w` x `h`) that moved more than 0.3 m without x/y.
    fn changes(was: &Value, now: &Value, w: f64, h: f64) -> String {
        let by = |d: &Value| -> BTreeMap<(String, String), Value> {
            d["spawns"].as_array().into_iter().flatten().map(|s| ((s["item_id"].as_str().unwrap_or("").to_string(), s["coordinate_key"].as_str().unwrap_or("").to_string()), s.clone())).collect()
        };
        let (a, b) = (by(was), by(now));
        let mut out = String::from("\nPin by pin, against the file started from:\n");
        let gone: Vec<_> = a.keys().filter(|k| !b.contains_key(*k)).collect();
        let new: Vec<_> = b.keys().filter(|k| !a.contains_key(*k)).collect();
        out += &format!("- ids: {} gone, {} new {:?}\n", gone.len(), new.len(), gone.iter().chain(new.iter()).take(20).collect::<Vec<_>>());
        let (mut names, mut xy, mut quiet) = (vec![], vec![], vec![]);
        let metre = 1.5;
        for (k, s) in &a {
            let Some(t) = b.get(k) else { continue };
            if s["display_name"] != t["display_name"] {
                names.push(format!("{} {}: {} -> {}", k.0, k.1, s["display_name"], t["display_name"]));
            }
            let moved_xy = s["x"] != t["x"] || s["y"] != t["y"];
            if moved_xy {
                xy.push(format!("{} {}: ({}, {}) -> ({}, {})", k.0, k.1, s["x"], s["y"], t["x"], t["y"]));
            }
            let at = |v: &Value| (v["normalized"]["x"].as_f64().unwrap_or(0.0) * w, v["normalized"]["y"].as_f64().unwrap_or(0.0) * h);
            let ((x0, y0), (x1, y1)) = (at(s), at(t));
            if !moved_xy && s["x"].is_number() && (x1 - x0).hypot(y1 - y0) > 0.3 * metre {
                quiet.push(format!("{} {}", k.0, k.1));
            }
        }
        out += &format!("- names changed: {} {:?}\n", names.len(), names);
        out += &format!("- x/y moved: {} {:?}\n", xy.len(), xy);
        out += &format!("- places moved more than 0.3 m with x/y unchanged: {} {:?}\n", quiet.len(), quiet);
        out
    }

    /// What changed in the index: each map's data_url and counts.
    fn index_changes(was: &Value, now: &Value) -> String {
        let mut out = String::new();
        for (a, b) in was["maps"].as_array().into_iter().flatten().zip(now["maps"].as_array().into_iter().flatten()) {
            for k in ["data_url", "counts"] {
                if a[k] != b[k] {
                    out += &format!("- {} {k}: {} -> {}\n", a["id"].as_str().unwrap_or(""), a[k], b[k]);
                }
            }
        }
        if was["map"] != now["map"] {
            out += "- the top-level map follows its entry\n";
        }
        if out.is_empty() { "- unchanged\n".into() } else { out }
    }

    /// By hand (`OW_DATA`): what a load of each world costs, twice over, and the site's index and the game's data alone.
    #[test]
    #[ignore]
    fn load_times() {
        let data = PathBuf::from(std::env::var("OW_DATA").unwrap());
        for round in 0..2 {
            let t = std::time::Instant::now();
            let index = get("data/map_site_data.json", 20_000_000).map(|b| b.len());
            let got = t.elapsed();
            let t = std::time::Instant::now();
            let game = live_spots(&data).is_some();
            println!("round {round}: the site's index {:?} in {got:?}; the game's data {game} in {:?}", index, t.elapsed());
            for r in &REGIONS {
                let t = std::time::Instant::now();
                let w = load(&data, r, &|_| {}).unwrap();
                println!("  {}: {:?} ({} floors)", r.name, t.elapsed(), w.floors.len());
                // of that, looking whether a floor's icons are all there (the world's own are looked for in passing)
                let home = data.join("maps").join(r.id);
                let t = std::time::Instant::now();
                let floors: Vec<PathBuf> = std::fs::read_dir(home.join("floors")).into_iter().flatten().flatten().map(|e| e.path()).collect();
                let again = floors.iter().filter(|f| !asked(f)).count();
                let of_floors = t.elapsed();
                let kept: Value = serde_json::from_slice(&std::fs::read(home.join("pins.json")).unwrap()).unwrap();
                let t = std::time::Instant::now();
                let have: HashSet<String> = std::fs::read_dir(home.join("icons")).into_iter().flatten().flatten().filter_map(|e| e.file_name().into_string().ok()).collect();
                let there = kept["icons"].as_array().unwrap().iter().filter(|i| have.contains(&format!("{}.png", i.as_str().unwrap()))).count();
                println!("    its {} floors ({again} not looked at yet) asked about in {of_floors:?}; its own {there} icons looked for in {:?}", floors.len(), t.elapsed());
            }
        }
    }
}

#[cfg(test)]
mod kept_times {
    use super::*;
    /// By hand (`OW_DATA`): how long a map as it is kept takes, and its parts: the best of five rounds.
    #[test]
    #[ignore]
    fn what_a_kept_map_costs() {
        let data = PathBuf::from(std::env::var("OW_DATA").unwrap());
        for r in &REGIONS {
            let home = data.join("maps").join(r.id);
            let Ok(size) = image::image_dimensions(home.join("art.png")) else { continue };
            let best = |f: &dyn Fn()| (0..5).map(|_| { let t = std::time::Instant::now(); f(); t.elapsed().as_secs_f64() * 1000.0 }).fold(f64::MAX, f64::min);
            let art = art_of(&home, r.scene, size).unwrap();
            let w = kept(&data, r).unwrap();
            println!("{}: fingerprint {:016x}", r.name, all_of(&w));
            println!("{}: whole {:.0} ms | art {:.0} | finders {:.0} | halved {:.0} | pins and icons {:.0} | game's json {:.0} | pins only {:.0}", r.name,
                best(&|| drop(kept(&data, r).unwrap())), best(&|| drop(art_of(&home, r.scene, size).unwrap())), best(&|| drop(finders(&home, r, &art))), best(&|| drop(halved(&art))),
                best(&|| drop(pins_of(&home, r).unwrap())), best(&|| drop(serde_json::from_slice::<Value>(&std::fs::read(game_kept(&data).unwrap()).unwrap()).unwrap())), best(&|| drop(kept_pins(&data, r).unwrap())));
        }
    }

    /// Everything a loaded map holds, as one number: the same before and after a change that only makes it faster.
    fn all_of(w: &World) -> u64 {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let mut h = DefaultHasher::new();
        for p in &w.pins {
            (p.x.to_bits(), p.y.to_bits(), &p.layer, p.icon, p.kind, &p.key, p.respawn, &p.check, p.height.map(f32::to_bits), p.badge).hash(&mut h);
        }
        for k in &w.kinds {
            (&k.id, &k.name, &k.layer).hash(&mut h);
        }
        for i in &w.icons {
            i.as_ref().map(|i| i.data()).hash(&mut h);
        }
        let mut said: Vec<_> = w.said.iter().collect();
        said.sort();
        (said, &w.art.data, w.half.as_ref().map(|(m, _)| &m.data), &w.beside).hash(&mut h);
        w.floors.iter().for_each(|f| all_of(f).hash(&mut h));
        h.finish()
    }
}
