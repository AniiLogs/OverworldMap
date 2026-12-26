//! Made-up play for the rules of loot.rs, for tests only: things, a player among them, the game's list as the game runs it,
//! and looks at it as the reader takes them. And, by hand, walks another program made over the game's real places.

use crate::gives::{Gives, Item, Sort, Thing, Things};
use crate::loot::{Look, Loot, Marked, Said, Seen, Why};
use crate::rows::{Bar, PLACES};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

pub type P2 = (f64, f64);

/// The sorts of things, as the game takes them (gives.rs); their items are made up. An item's colour is its number's hundreds.
pub const LEAF: u16 = 0;
pub const BERRY: u16 = 1;
pub const EGG: u16 = 2;
pub const STUMP: u16 = 3;
pub const SHELL: u16 = 4;
pub const DIG: u16 = 5;
pub const POT: u16 = 6;
pub const JAR: u16 = 7;
pub const AMBER: u16 = 8;
pub const CHEST: u16 = 9;
/// A stump that gives just what a chest gives.
pub const LIKE_CHEST: u16 = 10;
/// More of them for the walk: plants, then stumps, dig spots, pots and chests.
const PLANTS: std::ops::Range<u16> = 11..23;
const BOXES: std::ops::Range<u16> = 23..33;

fn sorts() -> Vec<Sort> {
    let sort = |id: usize, chest, action, itself, reach, takes, opens, rows: &[u32]| Sort { chest, id: id as i64, action, itself, reach, takes, opens, rows: rows.to_vec(), more: false };
    let mut all: Vec<Sort> = vec![];
    let plant = |id, item| sort(id, false, 1, false, 2.0, 0.0, 0.0, &[item]);
    let stump = |id, rows: &[u32]| sort(id, true, 25, false, 2.0, 0.0, 1.25, rows);
    let dig = |id, rows: &[u32]| sort(id, true, 780, false, 2.5, 1.4, 1.25, rows);
    let pot = |id, rows: &[u32]| sort(id, true, 781, true, 20.0, 0.3, 1.25, rows);
    let chest = |id, rows: &[u32]| sort(id, true, 59, false, 2.0, 1.2, 1.25, rows);
    all.extend([plant(0, 301), plant(1, 302), sort(2, true, 120, false, 2.5, 0.0, 0.0, &[403]), stump(3, &[501, 401, 303, 201]), stump(4, &[404, 304, 202])]);
    all.extend([dig(5, &[502, 405, 305, 203]), pot(6, &[306, 204, 101]), pot(7, &[406, 307, 205, 102]), sort(8, true, 174, true, 1.2, 0.0, 1.0, &[407])]);
    all.extend([chest(9, &[408, 308, 206]), stump(10, &[408, 308, 206])]);
    all.extend((0..12).map(|k| plant(11 + k, [309, 210, 111][k % 3] + 3 * k as u32)));
    let rows = |k: u32| [450 + k, 350 + k, 250 + k, 150 + k];
    for k in 0..10 {
        let (id, rows) = (23 + k, &rows(k as u32)[..3 + k % 2]);
        all.push(match k { 0..5 => stump(id, rows), 5..7 => dig(id, rows), 7..9 => pot(id, rows), _ => chest(id, rows) });
    }
    all
}

/// Random numbers, the same ones for the same seed.
pub struct Dice(pub u64);

impl Dice {
    /// From 0 to 1.
    pub fn roll(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let z = (self.0 ^ (self.0 >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        let z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ (z >> 31)) >> 11) as f64 / (1u64 << 53) as f64
    }

    pub fn from(&mut self, a: f64, b: f64) -> f64 {
        a + (b - a) * self.roll()
    }

    fn of(&mut self, n: usize) -> usize {
        ((self.roll() * n as f64) as usize).min(n - 1)
    }

    fn around(&mut self, p: P2, near: f64, far: f64) -> P2 {
        let (a, d) = (self.from(0.0, std::f64::consts::TAU), self.from(near * near, far * far).sqrt());
        (p.0 + d * a.cos(), p.1 + d * a.sin())
    }
}

/// Where a row's number begins: behind a name of any length, many of them much alike.
fn long(item: u16) -> f64 {
    let mut d = Dice(u64::from(item) * 104_729);
    let name = if d.roll() < 0.75 { d.from(200.0, 400.0) } else { d.from(90.0, 700.0) };
    281.0 + name + 32.0
}

/// What the game's server answers: when, how long the thing takes to open, who gives it, and the items.
pub struct Drop {
    pub at: f64,
    pub opens: f64,
    pub giver: usize,
    pub items: Vec<u16>,
}

/// A row as the game shows it: from when to when, and from when on at which place from the top.
struct Shown {
    item: u16,
    number: u8,
    born: f64,
    till: f64,
    stands: f64,
    places: Vec<(f64, usize)>,
}

/// Seconds a row takes to leave, to slide up, and to come in (a gold one flashes white first).
const LEAVES: f64 = 0.3;
const SLIDES: f64 = 0.12;
const COMES: f64 = 0.15;
const FLASH: f64 = 0.7;

fn gold(item: u16) -> bool {
    item / 100 == 5
}

/// The list as the game runs it (PropObtainItem.lua, ItemBatchComponent.lua). Answers within 0.1 s of the first are put together
/// by who gives them, the same item added up. One such group waits for the one before it. Four rows stand at most, two under a
/// card. A row comes 0.05 s after the one before and stands 3 s, half a second less for each that has to wait, 1.5 at least; it
/// takes 0.3 s to leave, then the others slide up. What hides the list ends its rows; the others wait.
fn shown(mut drops: Vec<Drop>, cards: &dyn Fn(f64) -> usize, hidden: &[(f64, f64)]) -> Vec<Shown> {
    drops.sort_by(|a, b| a.at.total_cmp(&b.at));
    let mut groups: Vec<(f64, f64, Vec<(u16, u8)>)> = vec![];
    let mut i = 0;
    while i < drops.len() {
        let n = drops[i..].iter().take_while(|d| d.at <= drops[i].at + 0.1).count();
        let mut givers: Vec<usize> = vec![];
        for d in &drops[i..i + n] {
            if !givers.contains(&d.giver) {
                givers.push(d.giver);
            }
        }
        for g in givers {
            let of: Vec<&Drop> = drops[i..i + n].iter().filter(|d| d.giver == g).collect();
            let mut items: Vec<(u16, u8)> = vec![];
            for item in of.iter().flat_map(|d| &d.items) {
                match items.iter_mut().find(|i| i.0 == *item) {
                    Some(i) => i.1 += 1,
                    None => items.push((*item, 1)),
                }
            }
            if of.len() > 1 {
                items.sort_by_key(|i| (std::cmp::Reverse(i.0 / 100), i.0));
            }
            groups.push((of[0].at, of[0].at + of.iter().map(|d| d.opens).fold(0.0, f64::max), items));
        }
        i += n;
    }
    let (mut rows, mut run): (Vec<Shown>, Vec<Shown>) = (vec![], vec![]);
    let mut waiting: std::collections::VecDeque<(f64, std::collections::VecDeque<(u16, u8)>)> = Default::default();
    let mut groups = groups.into_iter().peekable();
    let (mut now, mut next) = (groups.peek().map_or(0.0, |g| g.0), 0.0);
    while groups.peek().is_some() || !waiting.is_empty() || !run.is_empty() {
        if let Some(h) = hidden.iter().find(|h| (h.0..h.1).contains(&now)) {
            rows.extend(run.drain(..).map(|mut r| { r.till = r.till.min(now); r }));
            now = h.1;
        }
        while let Some(g) = groups.next_if(|g| g.0 <= now) {
            waiting.push_back((g.1, g.2.into()));
        }
        let room = [4, 2, 1][cards(now)];
        let over = (run.len() + waiting.iter().map(|w| w.1.len()).sum::<usize>()).saturating_sub(room);
        for r in run.iter_mut().filter(|r| r.till == f64::MAX) {
            r.stands = (3.0 - 0.5 * over as f64).max(1.5);
            if now >= r.born + r.stands {
                r.till = now;
            }
        }
        while run.first().is_some_and(|r| now >= r.till + LEAVES) {
            rows.push(run.remove(0));
            run.iter_mut().enumerate().for_each(|(n, r)| r.places.push((now, n)));
        }
        if let Some(w) = waiting.front_mut().filter(|w| now >= w.0 && now >= next && run.len() < room) {
            let (item, number) = w.1.pop_front().unwrap();
            run.push(Shown { item, number, born: now, till: f64::MAX, stands: 3.0, places: vec![(now, run.len())] });
            next = now + 0.05;
            if w.1.is_empty() {
                waiting.pop_front();
            }
        }
        now += 0.02;
    }
    rows.sort_by(|a, b| a.born.total_cmp(&b.born));
    rows
}

type Act = Box<dyn FnOnce(&mut Loot, &mut Vec<Marked>)>;

/// A scene, what happens in it, and how it is looked at.
pub struct Play {
    pub loot: Loot,
    pub things: Things,
    /// What the map says of each thing.
    pub marks: Vec<Marked>,
    /// Where the player truly is, and from when on the place known is off by so much (None: it isn't known).
    pub way: Vec<(f64, P2)>,
    pub off: Vec<(f64, Option<P2>)>,
    pub keys: Vec<f64>,
    pub drops: Vec<Drop>,
    /// From when on how many cards for things to use at once stand over the list; and when something hides it.
    pub cards: Vec<(f64, usize)>,
    pub hidden: Vec<(f64, f64)>,
    /// When it is not looked at, though the list goes on: the player is in another window.
    pub away: Vec<(f64, f64)>,
    /// Seconds from look to look, with nothing there and with rows; and the shares of bars missed and of rows never told.
    pub looks: (f64, f64),
    pub missed: f64,
    pub unread: f64,
    /// How long names are: the share of rows of which it is never known, and of looks in which it isn't found.
    pub blind: (f64, f64),
    /// The share of looks that have a number begin somewhere else than it does.
    pub wild: f64,
    /// Items whose names are never told, and from when on none is.
    pub never: Vec<u16>,
    pub until: Option<f64>,
    /// The share of rows hard to read, and how often such a row's name isn't told in a look; and the share of names told as
    /// another one of the same colour that is around.
    pub dim: (f64, f64),
    pub misread: f64,
    /// The game stands still: from when on (by its own clock) and for how long, and whether new pictures come meanwhile. And
    /// the button pressed then, by the real clock.
    pub still: Vec<(f64, f64)>,
    pub frames: bool,
    pub mash: Vec<f64>,
    /// What else is done, and when.
    pub acts: Vec<(f64, Act)>,
    pub dice: Dice,
    pub trace: Option<(f64, f64)>,
    /// The rows there were, and when each find was said.
    list: Vec<Shown>,
    heard: Vec<f64>,
}

/// The value from the last time on that has come.
fn since<T: Copy>(list: &[(f64, T)], t: f64, before: T) -> T {
    list[..list.partition_point(|x| x.0 <= t)].last().map_or(before, |x| x.1)
}

impl Play {
    /// Things by sort and place, all with a pin and none marked.
    pub fn new(things: &[(u16, f64, f64)]) -> Play {
        let sorts = sorts();
        let items = sorts.iter().flat_map(|s| &s.rows).map(|i| (*i, Item { quality: (i / 100) as u8, name: *i })).collect();
        let marks = things.iter().map(|t| Marked { pin: true, since: None, back: Some(if sorts[usize::from(t.0)].chest { f64::INFINITY } else { 300.0 }) }).collect();
        let all = things.iter().enumerate().map(|(n, t)| Thing { id: n as i64, x: t.1, z: t.2, height: 0.0, sort: t.0 }).collect();
        let things = Things { gives: Some(Arc::new(Gives { sorts, items, names: vec![] })), all: Arc::new(all), pins: vec![] };
        let mut loot = Loot::new();
        loot.scene(3000, &things, &|i| Some(i as u16));
        loot.watched(0.0, true);
        Play { loot, things, marks, way: vec![(0.0, (0.0, 0.0))], off: vec![(0.0, Some((0.0, 0.0)))], keys: vec![], drops: vec![], cards: vec![], hidden: vec![], away: vec![], looks: (0.25, 0.17), missed: 0.0, unread: 0.0, blind: (0.05, 0.1), wild: 0.0, never: vec![], until: None, dim: (0.0, 0.0), misread: 0.0, still: vec![], frames: true, mash: vec![], acts: vec![], dice: Dice(1), trace: None, list: vec![], heard: vec![] }
    }

    fn sort(&self, thing: usize) -> Sort {
        self.things.sort(thing).unwrap().clone()
    }

    /// From the game's clock to the real one; and back, and whether it stands still then.
    fn real(&self, g: f64) -> f64 {
        g + self.still.iter().filter(|s| s.0 < g).map(|s| s.1).sum::<f64>()
    }

    fn game(&self, t: f64) -> (f64, bool) {
        let mut gone = 0.0;
        for s in &self.still {
            if t < s.0 + gone {
                break;
            }
            if t < s.0 + gone + s.1 {
                return (s.0, true);
            }
            gone += s.1;
        }
        (t - gone, false)
    }

    /// The player at a place at a moment.
    pub fn goes(&mut self, at: f64, x: f64, z: f64) {
        self.way.push((at, (x, z)));
    }

    /// The player walks up to a thing and takes it at this moment, by the button if it needs one.
    pub fn takes(&mut self, at: f64, thing: usize) {
        let (t, s) = (&self.things.all[thing], self.sort(thing));
        let p = (t.x + 0.5, t.z);
        self.way.extend([(at, p), (at + s.takes, p)]);
        if !s.itself {
            self.keys.push(at);
        }
        self.gives(at + s.takes + if s.pot() { 0.6 } else { 0.1 }, thing);
    }

    /// The server's answer for a thing, whoever took it.
    pub fn gives(&mut self, at: f64, thing: usize) {
        let s = self.sort(thing);
        self.drops.push(Drop { at, opens: s.opens, giver: usize::from(s.opens > 0.5), items: s.rows.iter().map(|i| *i as u16).collect() });
    }

    /// Other loot.
    pub fn loot(&mut self, at: f64, items: &[u16]) {
        self.drops.push(Drop { at, opens: 0.0, giver: 2 + self.drops.len(), items: items.to_vec() });
    }

    pub fn then(&mut self, at: f64, act: impl FnOnce(&mut Loot, &mut Vec<Marked>) + 'static) {
        self.acts.push((at, Box::new(act)));
    }

    /// Where the player is at a moment, as it is known.
    fn place(&self, t: f64) -> Option<P2> {
        if self.hidden.iter().chain(&self.away).any(|h| (h.0..h.1).contains(&t)) {
            return None;
        }
        let i = self.way.partition_point(|k| k.0 <= t).max(1);
        let (a, p) = self.way[i - 1];
        let (b, q) = *self.way.get(i).unwrap_or(&(a, p));
        let s = if b > a { ((t - a) / (b - a)).clamp(0.0, 1.0) } else { 0.0 };
        since(&self.off, t, Some((0.0, 0.0))).map(|o| (p.0 + (q.0 - p.0) * s + o.0, p.1 + (q.1 - p.1) * s + o.1))
    }

    /// The bars there are to see at a moment, and the rows they are of.
    fn bars<'a>(&self, rows: &'a [Shown], t: f64) -> Vec<(Bar, &'a Shown)> {
        let top = [1544.0, 1864.0, 2074.0][since(&self.cards, t, 0)];
        let near = rows.partition_point(|r| r.born < t - 4.0)..rows.partition_point(|r| r.born <= t);
        rows[near].iter().filter(|r| t >= r.born + COMES + if gold(r.item) { FLASH } else { 0.0 } && t < r.till + 0.04).filter_map(|r| {
            let i = r.places.partition_point(|p| p.0 <= t) - 1;
            let slides = if i > 0 { (1.0 - (t - r.places[i].0) / SLIDES).max(0.0) * (r.places[i - 1].1 - r.places[i].1) as f64 } else { 0.0 };
            let unit = top + 136.0 * (r.places[i].1 as f64 + slides);
            let place = PLACES.iter().position(|p| (p - unit).abs() <= 9.0)?;
            Some((Bar { place: place as u8, quality: (r.item / 100) as u8 }, r))
        }).collect()
    }

    /// All that happens up to a moment, and what the rules said of it.
    pub fn run(&mut self, until: f64) -> Vec<Said> {
        self.way.sort_by(|a, b| a.0.total_cmp(&b.0));
        self.still.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mash = std::mem::take(&mut self.mash);
        self.keys = self.keys.iter().map(|k| self.real(*k)).chain(mash).collect();
        self.keys.sort_by(f64::total_cmp);
        self.acts.sort_by(|a, b| a.0.total_cmp(&b.0));
        let cards = self.cards.clone();
        let rows = shown(std::mem::take(&mut self.drops), &|t| since(&cards, t, 0), &self.hidden);
        // (what is asked of the reader changes with what the rules make of it: its luck is not to change the rest)
        let mut luck = Dice(self.dice.0 ^ 0x5EED);
        let blind: Vec<bool> = rows.iter().map(|_| luck.roll() < self.blind.0).collect();
        let never: Vec<bool> = rows.iter().map(|r| self.dice.roll() < self.unread || self.never.contains(&r.item) || self.until.is_some_and(|t| r.born > t)).collect();
        let dim: Vec<bool> = rows.iter().map(|_| luck.roll() < self.dim.0).collect();
        let (mut acts, mut keys) = (std::mem::take(&mut self.acts).into_iter().peekable(), std::mem::take(&mut self.keys).into_iter().peekable());
        let (mut said, mut placed) = (vec![], 0u32);
        let mut t = self.dice.from(0.0, self.looks.0);
        // (as taken.rs looks: the bars alone while nothing stands, whole rows from the first bar on until a second after)
        let mut stood = f64::MIN;
        while t < until {
            while f64::from(placed) * 0.05 <= t {
                let at = f64::from(placed) * 0.05;
                let (g, frozen) = self.game(at);
                self.loot.place(at, self.place(g).filter(|_| self.frames || !frozen));
                placed += 1;
            }
            while let Some(k) = keys.next_if(|k| *k <= t) {
                self.loot.key(k);
            }
            while let Some(a) = acts.next_if(|a| a.0 <= t) {
                a.1(&mut self.loot, &mut self.marks);
            }
            let words = t - stood < 1.0;
            let mut bars_alone = false;
            // (under a panel nothing is seen, and after five seconds without the player's place it isn't looked at)
            let hidden = self.hidden.iter().any(|h| (h.0..h.1).contains(&t));
            let (g, frozen) = self.game(t);
            if !(frozen && !self.frames) && !self.away.iter().any(|h| (h.0..h.1).contains(&t)) && !self.hidden.iter().any(|h| (h.0 + 5.0..h.1).contains(&t)) {
                let mut bars = if hidden { vec![] } else { self.bars(&rows, g) };
                bars.retain(|_| self.dice.roll() >= self.missed);
                bars.sort_by(|a, b| PLACES[usize::from(a.0.place)].total_cmp(&PLACES[usize::from(b.0.place)]));
                let only: Vec<Bar> = bars.iter().map(|b| b.0).collect();
                let wanted = if words && self.loot.to_read(&only) { self.loot.wanted(t) } else { vec![] };
                let look: Vec<Seen> = bars.iter().map(|(bar, r)| {
                    let row = rows.partition_point(|x| x.born < r.born);
                    let there = g >= r.born + 0.4 + if gold(r.item) { 0.5 } else { 0.0 };
                    let clear = there && !never[row];
                    let clear = clear && !(dim[row] && luck.roll() < self.dim.1);
                    let mut name = Some(r.item).filter(|n| clear && wanted.contains(n));
                    if name.is_some() && self.misread > 0.0 && luck.roll() < self.misread {
                        let like: Vec<u16> = wanted.iter().copied().filter(|n| n / 100 == r.item / 100 && *n != r.item).collect();
                        if !like.is_empty() {
                            name = Some(like[luck.of(like.len())]);
                        }
                    }
                    let wide = Some(long(r.item)).filter(|_| words && there && !blind[row] && luck.roll() >= self.blind.1).map(|w| if self.wild > 0.0 && luck.roll() < self.wild { luck.from(400.0, 1100.0) } else { w + luck.from(-3.0, 3.0) }.round() as u16);
                    Seen { bar: *bar, name, number: name.filter(|n| self.loot.counted(*n)).map(|_| r.number), wide }
                }).collect();
                if self.trace.is_some_and(|s| s.0 <= t && t <= s.1) {
                    let all: Vec<String> = bars.iter().zip(&look).map(|((b, r), s)| format!("{}:{}{}{}", b.place, r.item, if s.name.is_some() { "*" } else { "" }, s.wide.map_or(String::new(), |w| format!("({w})")))).collect();
                    println!("   {t:.3} {}{}", if words { "" } else { "- " }, all.join(" "));
                }
                if !look.is_empty() {
                    stood = t;
                    bars_alone = !words;
                }
                self.loot.look(&Look { at: t, rows: look });
            }
            for s in self.loot.judge(t, &|i| self.marks[i]) {
                for m in &s.mark {
                    self.marks[m.thing].since = Some(m.at);
                }
                said.push(s);
                self.heard.push(t);
            }
            t += self.dice.from(0.95, 1.1) * if bars_alone { 0.05 } else if t - stood < 1.0 { self.looks.1 } else { self.looks.0 };
        }
        self.list = rows;
        said
    }

    /// The things marked by now.
    pub fn marked(&self) -> Vec<usize> {
        (0..self.marks.len()).filter(|i| self.marks[*i].since.is_some()).collect()
    }
}

/// By hand: the walks whose looks are told one by one, and from when to when (`OW_TRACE`: seed,from,to;...).
fn traced() -> &'static [(u64, f64, f64)] {
    static SPANS: std::sync::OnceLock<Vec<(u64, f64, f64)>> = std::sync::OnceLock::new();
    SPANS.get_or_init(|| std::env::var("OW_TRACE").unwrap_or_default().split(';').filter_map(|s| {
        let v: Vec<f64> = s.split(',').filter_map(|v| v.parse().ok()).collect();
        Some((*v.first()? as u64, *v.get(1)?, *v.get(2)?))
    }).collect())
}

/// How things go wrong in a walk, as shares: a place 4 m off and one up to 15, no place for some seconds; a name never told, a
/// bar missed in a look; a panel opened right after, or another window; the button pressed many times over; things marked by
/// mistake before.
#[derive(Clone, Copy, Default)]
struct Flaws {
    off: f64,
    far_off: f64,
    lost: f64,
    unread: f64,
    missed: f64,
    panel: f64,
    away: f64,
    spam: f64,
    mistaken: f64,
    /// (Play::blind, Play::wild)
    blind: (f64, f64),
    wild: f64,
    /// Some of the other loot is just what a plant gives: taken right beside such a plant, nobody can tell the two apart.
    alike: bool,
    /// (Play::dim, misread; `still`: after which share of what is taken, and from how long to how long; frames)
    dim: (f64, f64),
    misread: f64,
    still: (f64, f64, f64),
    frames: bool,
    /// The share of things taken that are rightly marked by somebody else some seconds later. `silent`: nobody tells the rules.
    hand: f64,
    silent: bool,
}

const GOOD: Flaws = Flaws { off: 0.0, far_off: 0.0, lost: 0.0, unread: 0.0035, missed: 0.0, panel: 0.0, away: 0.0, spam: 0.3, mistaken: 0.0, blind: (0.05, 0.1), wild: 0.0, alike: true, dim: (0.0, 0.0), misread: 0.0, still: (0.0, 0.0, 0.0), frames: true, hand: 0.0, silent: false };
const FLAWED: Flaws = Flaws { off: 0.08, far_off: 0.02, lost: 0.03, unread: 0.01, missed: 0.01, panel: 0.03, away: 0.01, spam: 0.5, mistaken: 0.005, blind: (0.1, 0.2), wild: 0.0, alike: true, dim: (0.0, 0.0), misread: 0.0, still: (0.0, 0.0, 0.0), frames: true, hand: 0.0, silent: false };

/// What came of a walk: finds, those counted twice, wrong marks, and what was taken and marked of what is found once and of
/// plants.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Came {
    finds: usize,
    twice: usize,
    wrong: usize,
    once: (usize, usize),
    plants: (usize, usize),
    /// Where the list says it is the one it can be: how often, how often that one wasn't taken, and how often it was a
    /// team-mate who took it. Of pots, of other things found once, of plants; and of the pots near enough to be marked.
    one: [(usize, usize, usize); 4],
    /// The same of what it marks besides: as many finds as things, and earlier finds settled by a later one.
    rest: [(usize, usize, usize); 4],
}

impl std::ops::AddAssign for Came {
    fn add_assign(&mut self, o: Came) {
        self.finds += o.finds;
        self.twice += o.twice;
        self.wrong += o.wrong;
        (self.once.0, self.once.1) = (self.once.0 + o.once.0, self.once.1 + o.once.1);
        (self.plants.0, self.plants.1) = (self.plants.0 + o.plants.0, self.plants.1 + o.plants.1);
        for (a, b) in self.one.iter_mut().zip(o.one).chain(self.rest.iter_mut().zip(o.rest)) {
            *a = (a.0 + b.0, a.1 + b.1, a.2 + b.2);
        }
    }
}

impl Came {
    fn once(&self) -> f64 {
        self.once.1 as f64 / self.once.0 as f64
    }

    /// Wrong marks of what is found once, as far as they reach the player's checklist: of pots only those near enough (main.rs).
    /// By hand 5 beside 124,000 right ones: one stump in five kinds of walk, the player's place read 8 m off just then.
    fn listed_wrongly(&self) -> usize {
        [self.one[1], self.one[3], self.rest[1], self.rest[3]].iter().map(|c| c.1).sum()
    }
}

/// A scene of a few hundred things of all sorts, many of them beside one like it.
fn scene(dice: &mut Dice) -> Vec<(u16, f64, f64)> {
    let mut all = vec![];
    let mut some = |dice: &mut Dice, sort: u16, groups: usize, most: usize, apart: f64| {
        for _ in 0..groups {
            let mut p = (dice.from(0.0, 900.0), dice.from(0.0, 900.0));
            for _ in 0..1 + dice.of(most) {
                all.push((sort, p.0, p.1));
                p = dice.around(p, 0.8, apart);
            }
        }
    };
    for sort in [LEAF, BERRY].into_iter().chain(PLANTS) {
        some(dice, sort, 5, 4, 6.0);
    }
    for sort in [STUMP, SHELL, DIG, CHEST, LIKE_CHEST].into_iter().chain(BOXES) {
        some(dice, sort, 6, 1, 1.0);
        some(dice, sort, 1, 2, 12.0);
    }
    some(dice, EGG, 14, 1, 1.0);
    some(dice, POT, 9, 3, 25.0);
    some(dice, JAR, 9, 2, 25.0);
    some(dice, AMBER, 14, 3, 10.0);
    all
}

/// A walk through such a scene, from each thing to the next one near: this share of it is taken, the rest left standing, now and
/// then with a team-mate about. Other loot comes in between. What was taken is known here, so what is marked wrongly is, too.
fn walk(seed: u64, share: f64, mates: bool, looks: (f64, f64), flaws: Flaws) -> (Came, Vec<String>) {
    let mut dice = Dice(seed * 7919);
    let things = scene(&mut dice);
    let mut p = Play::new(&things);
    (p.looks, p.missed, p.unread, p.blind, p.wild) = (looks, flaws.missed, flaws.unread, flaws.blind, flaws.wild);
    (p.dim, p.misread, p.frames) = (flaws.dim, flaws.misread, flaws.frames);
    let mut more = Dice(seed * 104_729 + 3);
    for i in 0..things.len() {
        let plant = !p.sort(i).chest;
        p.marks[i].pin = dice.roll() > if plant { 0.12 } else { 0.05 };
        if plant {
            p.marks[i].back = [Some(300.0), Some(900.0), None][dice.of(3)];
        }
        if dice.roll() < flaws.mistaken {
            p.marks[i].since = Some(0.0);
        }
    }
    let mistaken: Vec<bool> = p.marks.iter().map(|m| m.since.is_some()).collect();
    let mut when: Vec<Option<f64>> = vec![None; things.len()];
    let (mut left, mut mine) = ((0..things.len()).collect::<Vec<_>>(), vec![false; things.len()]);
    let (mut t, mut at) = (3.0, (0.0, 0.0));
    p.off.clear();
    p.trace = traced().iter().find(|t| t.0 == seed).map(|t| (t.1, t.2));
    let metres = |a: P2, i: usize| (a.0 - things[i].1).hypot(a.1 - things[i].2);
    while let Some(n) = (0..left.len()).min_by(|a, b| metres(at, left[*a]).total_cmp(&metres(at, left[*b]))) {
        let i = left.swap_remove(n);
        if when[i].is_some() || dice.roll() >= share {
            continue;
        }
        let s = p.sort(i);
        let to = (things[i].1, things[i].2);
        let to = if s.pot() { if dice.roll() < 0.3 { dice.around(to, 4.0, 15.0) } else { dice.around(to, 0.8, 4.0) } } else { dice.around(to, 0.3 * s.reach, s.reach) };
        t += (at.0 - to.0).hypot(at.1 - to.1) / 4.7 + 0.05;
        at = to;
        p.goes(t, at.0, at.1);
        // (of several in reach the button takes any one)
        let near: Vec<usize> = (0..things.len()).filter(|j| when[*j].is_none() && !p.sort(*j).itself && metres(at, *j) <= p.sort(*j).reach).collect();
        let i = if s.itself { i } else { near[dice.of(near.len())] };
        let s = p.sort(i);
        (when[i], mine[i]) = (Some(t), true);
        let x = dice.roll();
        let far = if x < flaws.far_off { dice.from(1.5, 15.0) } else if x < flaws.far_off + flaws.off { 4.0 } else { 1.5 * dice.roll().sqrt() };
        p.off.push((t - 0.3, Some(dice.around((0.0, 0.0), far, far))));
        if dice.roll() < flaws.lost {
            let from = t - dice.from(0.4, 1.5);
            p.off.extend([(from, None), (from + dice.from(2.1, 4.0), Some((0.0, 0.0)))]);
        }
        if !s.itself {
            p.keys.push(t);
            if dice.roll() < flaws.spam {
                let from = t - dice.from(0.1, 0.6);
                p.keys.extend((0..5 + dice.of(8)).map(|n| from + n as f64 / 8.0));
            }
        }
        if dice.roll() < flaws.panel {
            let from = t + dice.from(0.4, 2.5);
            p.hidden.push((from, from + dice.from(1.0, 8.0)));
        }
        if flaws.away > 0.0 && dice.roll() < flaws.away {
            let from = t + dice.from(0.0, 2.5);
            p.away.push((from, from + dice.from(0.6, 6.0)));
        }
        if flaws.hand > 0.0 && more.roll() < flaws.hand && p.marks[i].pin {
            let (at, silent) = (t + more.from(0.3, 8.0), flaws.silent);
            p.then(at, move |loot, marks| if marks[i].since.is_none() {
                marks[i].since = Some(at);
                if !silent {
                    loot.marked_by_another(at, i, crate::loot::By::Hand);
                }
            });
        }
        if flaws.still.0 > 0.0 && more.roll() < flaws.still.0 {
            let (from, long) = (t + more.from(0.2, 3.5), more.from(flaws.still.1, flaws.still.2));
            if p.still.last().is_none_or(|s| s.0 + 0.1 < from) {
                if more.roll() < flaws.spam {
                    let real = p.real(from);
                    p.mash.extend((0..(long * 8.0) as usize).map(|n| real + n as f64 / 8.0));
                }
                p.still.push((from, long));
            }
        }
        let trip = dice.from(0.04, 0.2) + if s.pot() { dice.from(0.3, 1.3) } else { 0.0 };
        p.gives(t + s.takes + trip, i);
        t += s.takes + 0.25;
        p.goes(t, at.0, at.1);
        if dice.roll() < 0.33 {
            let other: [&[u16]; 8] = [&[130], &[130], &[430], &[430, 230], &[330, 231], &[430, 407, 230], &[309], &[330, 301]];
            let items = other[if flaws.alike { dice.of(8) } else { dice.of(4) }];
            p.loot(t + dice.from(0.0, 3.0), items);
        }
        if mates && dice.roll() < 0.2 {
            let near: Vec<usize> = (0..things.len()).filter(|j| when[*j].is_none() && left.contains(j) && p.sort(*j).holder() && (8.0..60.0).contains(&metres(at, *j))).collect();
            if !near.is_empty() {
                let j = near[dice.of(near.len())];
                when[j] = Some(t);
                p.gives(t + dice.from(1.5, 3.0), j);
            }
        }
    }
    p.goes(t + 30.0, at.0 + 140.0, at.1);
    p.off.sort_by(|a, b| a.0.total_cmp(&b.0));
    // (panels one after the other)
    let mut end = 0.0;
    p.hidden.retain(|h| h.0 > end + 1.0 && { end = h.1; true });
    let mut end = 0.0;
    p.away.retain(|h| h.0 > end + 1.0 && { end = h.1; true });
    let truth: Vec<(f64, Vec<u16>, usize)> = p.drops.iter().map(|d| (d.at, d.items.clone(), d.giver)).collect();
    let end = p.real(t + 20.0);
    let mut said = p.run(end);
    said.iter_mut().for_each(|s| s.at = p.game(s.at).0);
    let heard: Vec<f64> = p.heard.iter().map(|t| p.game(*t).0).collect();
    let mut came = Came { finds: said.len(), ..Came::default() };
    let mut wrong = vec![];
    for s in &said {
        let own = s.mark.iter().find(|m| s.why == Why::One && s.near.iter().any(|n| n.thing == m.thing)).map(|m| m.thing);
        for m in s.mark.iter().filter(|m| Some(m.thing) != own) {
            let pot = p.sort(m.thing).pot();
            for n in [Some(if pot { 0 } else if p.sort(m.thing).chest { 1 } else { 2 }), (pot && m.far <= crate::prompt::POT_NEAR).then_some(3)].into_iter().flatten() {
                let c = &mut came.rest[n];
                let taken = when[m.thing].is_some_and(|w| w <= s.at);
                *c = (c.0 + 1, c.1 + usize::from(!taken), c.2 + usize::from(taken && !mine[m.thing]));
            }
        }
    }
    for s in said.iter().filter(|s| s.why == Why::One) {
        if let Some(m) = s.mark.iter().find(|m| s.near.iter().any(|n| n.thing == m.thing)) {
            let (pot, taken) = (p.sort(m.thing).pot(), when[m.thing].is_some_and(|w| w <= s.at));
            let near = pot && s.near.iter().any(|n| n.thing == m.thing && n.far <= crate::prompt::POT_NEAR);
            for n in [Some(if pot { 0 } else if p.sort(m.thing).chest { 1 } else { 2 }), near.then_some(3)].into_iter().flatten() {
                let c = &mut came.one[n];
                *c = (c.0 + 1, c.1 + usize::from(!taken), c.2 + usize::from(taken && !mine[m.thing]));
            }
        }
    }
    for (s, heard) in said.iter().zip(heard) {
        // (a find may be said after one that came later: what counts is whether it was taken by the time it was marked)
        for m in s.mark.iter().filter(|m| when[m.thing].is_none_or(|w| w > heard)) {
            came.wrong += 1;
            // (with what came of its sort in the ten minutes before, and what was said of it)
            let rows: Vec<u16> = p.sort(m.thing).rows.iter().map(|i| *i as u16).collect();
            let mut text = format!("seed {seed}, {:.2}: {} (taken {:?}) marked wrongly by {}", s.at, m.thing, when[m.thing], s.line());
            for d in truth.iter().filter(|d| (s.at - 610.0..s.at + 1.0).contains(&d.0) && d.1.iter().any(|i| rows.contains(i))) {
                let of: Vec<String> = (0..things.len()).filter(|j| things[*j].0 == things[m.thing].0 && when[*j].is_some_and(|w| w < d.0 && w > d.0 - 4.0)).map(|j| format!("{j}, {:.1} m from it, taken {:.2}{}", metres((things[m.thing].1, things[m.thing].2), j), when[j].unwrap(), if p.marks[j].pin { "" } else { ", no pin" })).collect();
                text += &format!("\n      came {:.2} {:?} of {}", d.0, d.1, of.join("; "));
            }
            for f in said.iter().filter(|f| f.what == s.what && f.at > s.at - 610.0 && f.at <= s.at) {
                text += &format!("\n      said {:.2} x{} {:?} of {:?}: {:?}", f.at, f.number, f.why, f.near.iter().map(|n| (n.thing, (n.far * 10.0).round() / 10.0, n.open)).collect::<Vec<_>>(), f.mark.iter().map(|m| m.thing).collect::<Vec<_>>());
            }
            // (as many said to have come as came: then it is other loot with a plant's own item, and nothing was counted twice)
            let came_so_often = |from: f64| truth.iter().filter(|d| (from - 10.0..s.at + 1.0).contains(&d.0) && d.1.contains(&rows[0])).count();
            let said_so_often = |from: f64| said.iter().filter(|f| f.what == s.what && f.at >= from && f.at <= s.at).count();
            let twice = said.iter().filter(|f| f.what == s.what && f.at > s.at - 610.0 && f.at <= s.at).any(|f| said_so_often(f.at) > came_so_often(f.at));
            wrong.push(format!("{} {text}", if twice { "TWICE" } else { "OTHER" }));
        }
    }
    // (each find has a first row of its own; two added up are one row)
    let sorts = sorts();
    let mut used = vec![false; p.list.len()];
    for (_, s) in said.iter().enumerate().filter(|(n, s)| s.number == 1 || *n == 0 || said[n - 1].at != s.at || said[n - 1].what != s.what) {
        let first = sorts[s.what.rsplit(' ').next().unwrap().parse::<usize>().unwrap()].rows[0] as u16;
        match (0..used.len()).find(|r| !used[*r] && p.list[*r].item == first && p.list[*r].born <= s.at && s.at <= p.list[*r].till + 0.05) {
            Some(r) => used[r] = true,
            None => came.twice += 1,
        }
    }
    for i in (0..things.len()).filter(|i| mine[*i] && p.marks[*i].pin && !mistaken[*i] && !p.sort(*i).a_chest()) {
        let c = if p.sort(i).chest { &mut came.once } else { &mut came.plants };
        (c.0, c.1) = (c.0 + 1, c.1 + usize::from(p.marks[i].since.is_some()));
    }
    // by hand: why things found once were missed
    if std::env::var("OW_MISSED").is_ok() {
        for i in (0..things.len()).filter(|i| mine[*i] && p.marks[*i].pin && p.marks[*i].since.is_none() && p.sort(*i).chest && !p.sort(*i).a_chest()) {
            let w = when[i].unwrap();
            let f = said.iter().find(|f| f.near.iter().any(|n| n.thing == i) && (w..w + 9.0).contains(&f.at)).or(said.iter().find(|f| f.what.rsplit(' ').next() == Some(&things[i].0.to_string()) && (w..w + 9.0).contains(&f.at)));
            wrong.push(format!("MISSED {} seed {seed} {i} taken {w:.2} sort {}", f.map_or("no find".into(), |f| format!("{:?} pot {}", f.why, p.sort(i).pot())), things[i].0));
        }
    }
    (came, wrong)
}

fn walks(seeds: std::ops::Range<u64>, share: f64, mates: bool, looks: (f64, f64), flaws: Flaws) -> Came {
    let mut sum = Came::default();
    for seed in seeds.filter(|s| traced().is_empty() || traced().iter().any(|t| t.0 == *s)) {
        let (came, wrong) = walk(seed, share, mates, looks, flaws);
        sum += came;
        wrong.iter().for_each(|w| println!("{w}"));
    }
    println!("{sum:?}: once {:.1} %, plants {:.1} %", 100.0 * sum.once(), 100.0 * sum.plants.1 as f64 / sum.plants.0 as f64);
    sum
}

const LOOKS: (f64, f64) = (0.25, 0.17);

// What the rules reach here is told by hand below (40 walks each). Without other loot of just a plant's own item they make no
// wrong mark with good places. With it a few are left: three plants taken, a fourth row like theirs that was other loot,
// and four such plants around: nobody can tell that from all four taken.

/// No other loot that is just what a plant gives.
const TOLD: Flaws = Flaws { alike: false, ..GOOD };

#[test]
fn half_of_all_taken_with_good_places() {
    let came = walks(1..9, 0.5, false, LOOKS, TOLD);
    assert!(came.wrong == 0 && came.listed_wrongly() == 0 && came.once() > 0.78, "{came:?}");
}

#[test]
fn everything_taken_with_good_places() {
    let came = walks(11..15, 1.0, false, LOOKS, TOLD);
    assert!(came.wrong == 0 && came.listed_wrongly() == 0 && came.once() > 0.9, "{came:?}");
}

#[test]
fn half_of_all_taken_with_all_that_goes_wrong() {
    let came = walks(21..29, 0.5, false, LOOKS, FLAWED);
    assert!(came.wrong * 500 <= came.finds && came.listed_wrongly() == 0 && came.once() > 0.75, "{came:?}");
}

/// By hand: how the rules bear fewer looks, bars missed, and a team-mate; 40 walks each (`OW_FROM`: the first of them,
/// `OW_WHICH`: only what has this in its name).
#[test]
#[ignore]
fn what_the_walks_say_by_hand() {
    let from: u64 = std::env::var("OW_FROM").ok().and_then(|s| s.parse().ok()).unwrap_or(100);
    for (what, share, mates, looks, flaws) in [
        ("half, good", 0.5, false, LOOKS, GOOD),
        ("all, good", 1.0, false, LOOKS, GOOD),
        ("half, flaws", 0.5, false, LOOKS, FLAWED),
        ("all, flaws", 1.0, false, LOOKS, FLAWED),
        ("half, a mate, good", 0.5, true, LOOKS, GOOD),
        ("half, a mate, flaws", 0.5, true, LOOKS, FLAWED),
        ("4 looks a second", 0.5, false, (0.25, 0.25), GOOD),
        ("3 looks a second", 0.5, false, (0.33, 0.33), GOOD),
        ("2 looks a second", 0.5, false, (0.48, 0.48), GOOD),
        ("1.8 looks a second", 0.5, false, (0.55, 0.55), GOOD),
        ("1.5 looks a second", 0.5, false, (0.65, 0.65), GOOD),
        ("1 % of bars missed", 0.5, false, LOOKS, Flaws { missed: 0.01, ..GOOD }),
        ("5 % of bars missed", 0.5, false, LOOKS, Flaws { missed: 0.05, ..GOOD }),
        ("panels after 10 %", 0.5, false, LOOKS, Flaws { panel: 0.1, ..GOOD }),
        ("another window after 10 %", 0.5, false, LOOKS, Flaws { away: 0.1, ..GOOD }),
        ("one name in ten never told", 0.5, false, LOOKS, Flaws { unread: 0.1, ..GOOD }),
        ("2 looks a second, flaws", 0.5, false, (0.48, 0.48), FLAWED),
        ("1.5 looks a second, flaws", 0.5, false, (0.65, 0.65), FLAWED),
        ("1.25 looks a second, good", 0.5, false, (0.8, 0.8), GOOD),
        ("half, no loot alike, good", 0.5, false, LOOKS, TOLD),
        ("all, no loot alike, good", 1.0, false, LOOKS, TOLD),
        ("half, no loot alike, flaws", 0.5, false, LOOKS, Flaws { alike: false, ..FLAWED }),
        ("all, no loot alike, flaws", 1.0, false, LOOKS, Flaws { alike: false, ..FLAWED }),
        ("one length in fifty wrong, good", 1.0, false, LOOKS, Flaws { wild: 0.02, ..GOOD }),
        ("no name's length, flaws", 0.5, false, LOOKS, Flaws { blind: (1.0, 0.0), ..FLAWED }),
        ("no name's length", 1.0, false, LOOKS, Flaws { blind: (1.0, 0.0), ..GOOD }),
        ("one in ten marked by hand, half", 0.5, false, LOOKS, Flaws { hand: 0.1, ..TOLD }),
        ("one in ten marked by hand, all", 1.0, false, LOOKS, Flaws { hand: 0.1, ..TOLD }),
        ("three in ten marked by hand, half", 0.5, false, LOOKS, Flaws { hand: 0.3, ..TOLD }),
        ("three in ten marked by hand, all", 1.0, false, LOOKS, Flaws { hand: 0.3, ..TOLD }),
        ("one in ten marked unsaid, half", 0.5, false, LOOKS, Flaws { hand: 0.1, silent: true, ..TOLD }),
        ("one in ten marked unsaid, all", 1.0, false, LOOKS, Flaws { hand: 0.1, silent: true, ..TOLD }),
        ("stands still 0.3 to 1 s, half", 0.5, false, LOOKS, Flaws { still: (0.05, 0.3, 1.0), ..TOLD }),
        ("stands still 0.3 to 1 s, all", 1.0, false, LOOKS, Flaws { still: (0.05, 0.3, 1.0), ..TOLD }),
        ("stands still 1 to 6 s, half", 0.5, false, LOOKS, Flaws { still: (0.05, 1.0, 6.0), ..TOLD }),
        ("no pictures for 0.3 to 1 s, half", 0.5, false, LOOKS, Flaws { still: (0.05, 0.3, 1.0), frames: false, ..TOLD }),
        ("no pictures for 3 to 6 s, half", 0.5, false, LOOKS, Flaws { still: (0.05, 3.0, 6.0), frames: false, ..TOLD }),
        ("no pictures for 3 to 6 s, all", 1.0, false, LOOKS, Flaws { still: (0.05, 3.0, 6.0), frames: false, ..TOLD }),
        ("one name in 1,000 told wrongly, half", 0.5, false, LOOKS, Flaws { misread: 0.001, ..TOLD }),
        ("one name in 1,000 told wrongly, all", 1.0, false, LOOKS, Flaws { misread: 0.001, ..TOLD }),
        ("one name in 100 told wrongly, half", 0.5, false, LOOKS, Flaws { misread: 0.01, ..TOLD }),
        ("names told in half of the looks, half", 0.5, false, LOOKS, Flaws { dim: (1.0, 0.5), ..TOLD }),
        ("names told in half of the looks, all", 1.0, false, LOOKS, Flaws { dim: (1.0, 0.5), ..TOLD }),
    ] {
        if what.contains(&std::env::var("OW_WHICH").unwrap_or_default()) {
            println!("== {what}");
            walks(from..from + 40, share, mates, looks, flaws);
        }
    }
}

/// By hand, with nothing else running: what a turn costs in a scene of some thousand things.
#[test]
#[ignore]
fn what_it_costs_by_hand() {
    let mut dice = Dice(5);
    let all: Vec<(u16, f64, f64)> = (0..12).flat_map(|n| { let x = 900.0 * n as f64; scene(&mut dice).into_iter().map(move |t| (t.0, t.1 + x, t.2)) }).collect();
    let mut p = Play::new(&all);
    let us = |began: std::time::Instant, n: usize| began.elapsed().as_secs_f64() * 1e6 / n as f64;
    let (marks, things) = (p.marks.clone(), p.things.clone());
    let state = |i: usize| marks[i];
    let mut t = 10.0;
    for n in 0..200 {
        p.loot.place(t - 10.0 + 0.05 * f64::from(n), Some((450.0, 450.0)));
    }
    let mut turns = |loot: &mut Loot, what: &str, rows: &dyn Fn(usize) -> Vec<Seen>, n: usize| {
        let looks: Vec<Look> = (0..n).map(|i| Look { at: t + 0.17 * (i + 1) as f64, rows: rows(i) }).collect();
        let mut most = 0.0f64;
        let began = std::time::Instant::now();
        for l in &looks {
            let one = std::time::Instant::now();
            loot.place(l.at, Some((450.0, 450.0)));
            loot.look(l);
            std::hint::black_box(loot.judge(l.at, &state));
            most = most.max(one.elapsed().as_secs_f64() * 1e6);
        }
        println!("{what}: {:.2} us a look and its turn, {most:.0} at most", us(began, n));
        t += 0.17 * n as f64 + 5.0;
    };
    println!("{} things", all.len());
    turns(&mut p.loot, "nothing standing", &|_| vec![], 20_000);
    let bar = |n: usize, quality| Bar { place: PLACES.iter().position(|p| (p - 1544.0 - 136.0 * n as f64).abs() < 9.0).unwrap() as u8, quality };
    // a row more every fourth look, and the uppermost gone: all of other colours, or all alike
    turns(&mut p.loot, "five rows, told", &|i| (0..5).map(|n| { let item = [301, 210, 403, 117, 501][(n + i / 4) % 5]; Seen { bar: bar(n, (item / 100) as u8), name: Some(item).filter(|_| n < 3), number: Some(1).filter(|_| n < 3), wide: Some(long(item) as u16).filter(|_| n < 3) } }).collect(), 5_000);
    turns(&mut p.loot, "five rows alike, none told", &|_| (0..5).map(|n| Seen { bar: bar(n, 3), name: None, number: None, wide: None }).collect(), 5_000);
    for n in 0..100 {
        p.loot.place(t + 0.05 * f64::from(n), Some((450.0 + 0.25 * f64::from(n), 450.0)));
    }
    let began = std::time::Instant::now();
    (0..2000).for_each(|_| { std::hint::black_box(p.loot.wanted(t + 5.0)); });
    println!("wanted: {:.1} us, {} names", us(began, 2000), p.loot.wanted(t + 5.0).len());
    let began = std::time::Instant::now();
    (0..200).for_each(|_| p.loot.scene(3000, &things, &|i| Some(i as u16)));
    println!("scene, the same: {:.0} us", us(began, 200));
    let began = std::time::Instant::now();
    (0..200).for_each(|n| p.loot.scene(3000, &things, &|i| Some(i as u16 + n % 2)));
    println!("scene, other names: {:.0} us", us(began, 200));
}

/// By hand: the walks another program made over the game's real places, with what it says of each find by the same rules and
/// what was truly taken (`OW_WALKS`: their folder, kept off this repository; `OW_WHICH`: only files with this in their name).
#[test]
#[ignore]
fn the_models_walks_by_hand() {
    let dir = std::path::PathBuf::from(std::env::var("OW_WALKS").unwrap());
    let which = std::env::var("OW_WHICH").unwrap_or_default();
    let read = |p: &std::path::Path| -> serde_json::Value { serde_json::from_slice(&std::fs::read(p).unwrap()).unwrap() };
    let mut files: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.path()).filter(|p| { let n = p.file_name().unwrap().to_string_lossy().to_string(); !n.contains("things") && n.contains(&which) }).collect();
    files.sort();
    let mut sums: BTreeMap<String, BTreeMap<String, usize>> = BTreeMap::new();
    for file in files {
        let name = file.file_stem().unwrap().to_string_lossy().to_string();
        let (map, rest) = name.split_once('-').unwrap();
        let t = read(&dir.join(format!("{map}-things.json")));
        let f = |v: &serde_json::Value| v.as_f64().unwrap();
        let own = t["own"].as_u64().unwrap();
        let sorts: Vec<Sort> = t["sorts"].as_array().unwrap().iter().enumerate().map(|(n, s)| Sort { chest: f(&s[0]) > 0.0, id: n as i64, action: s[1].as_i64().unwrap(), itself: f(&s[2]) > 0.0, reach: f(&s[3]), takes: f(&s[4]), opens: f(&s[5]),
            rows: s[6].as_array().unwrap().iter().map(|r| r.as_u64().unwrap() as u32).collect(), more: false }).collect();
        let items: HashMap<u32, Item> = t["qualities"].as_array().unwrap().iter().enumerate().map(|(n, q)| (n as u32, Item { quality: q.as_i64().unwrap().max(0) as u8, name: n as u32 })).collect();
        let all: Vec<Thing> = t["things"].as_array().unwrap().iter().enumerate().map(|(n, x)| Thing { id: n as i64, x: f(&x[0]), z: f(&x[1]), height: 0.0, sort: x[2].as_u64().unwrap() as u16 }).collect();
        let pin: Vec<bool> = t["things"].as_array().unwrap().iter().map(|x| f(&x[3]) > 0.0).collect();
        let back: Vec<f64> = t["things"].as_array().unwrap().iter().map(|x| x[4].as_f64().unwrap_or(f64::INFINITY)).collect();
        let kind: Vec<&str> = t["things"].as_array().unwrap().iter().map(|x| x[5].as_str().unwrap()).collect();
        let things = Things { gives: Some(Arc::new(Gives { sorts, items, names: vec![] })), all: Arc::new(all), pins: vec![] };
        let w = read(&file);
        let list = |k: &str| w[k].as_array().unwrap();
        let way: Vec<(f64, P2)> = list("way").iter().map(|k| (f(&k[0]), (f(&k[1]), f(&k[2])))).collect();
        let offs: Vec<(f64, P2)> = list("off").iter().map(|k| (f(&k[0]), (f(&k[1]), f(&k[2])))).collect();
        let holes: Vec<(f64, f64)> = list("holes").iter().map(|k| (f(&k[0]), f(&k[1]))).collect();
        let step = f(&w["step"]);
        let keys: Vec<f64> = list("keys").iter().map(f).collect();
        let place = |t: f64| {
            let i = way.partition_point(|k| k.0 <= t);
            let p = if i == 0 { way[0].1 } else if i >= way.len() { way[i - 1].1 } else {
                let ((a, p), (b, q)) = (way[i - 1], way[i]);
                let s = if b <= a { 0.0 } else { (t - a) / (b - a) };
                (p.0 + s * (q.0 - p.0), p.1 + s * (q.1 - p.1))
            };
            let o = offs[offs.partition_point(|k| k.0 <= t).saturating_sub(1)].1;
            (p.0 + o.0, p.1 + o.1)
        };
        // as the other program knows names (all of them), or as the plug-in will (what is worth trying, while it isn't told)
        for wired in [false, true] {
            let mut loot = Loot::new();
            loot.scene(3000, &things, &|i| Some(i as u16));
            let mut marked: Vec<Option<f64>> = vec![None; pin.len()];
            list("start").iter().for_each(|i| marked[i.as_u64().unwrap() as usize] = Some(-1e9));
            let (mut n, mut k) = (0i64, 0);
            let mut said: Vec<(f64, Said)> = vec![];
            let mut watch = std::time::Duration::ZERO;
            // (looks at nothing are left out over there, a whole number of them: a panel's time isn't)
            let mut looks: Vec<serde_json::Value> = vec![];
            for l in list("looks") {
                let alone = |l: &serde_json::Value| l.as_array().unwrap().len() == 1;
                if let Some(before) = looks.last().filter(|b| alone(b) && alone(l)).map(|b| f(&b[0])) {
                    let n = (f(&l[0]) - before) / 0.25;
                    if n > 1.5 && (n - n.round()).abs() < 0.002 {
                        looks.extend((1..n.round() as usize).map(|k| serde_json::json!([before + 0.25 * k as f64])));
                    }
                }
                looks.push(l.clone());
            }
            let mut luck = Dice(7);
            for (i, l) in looks.iter().enumerate() {
                let at = f(&l[0]);
                while n as f64 * step <= at {
                    let t = n as f64 * step;
                    let h = holes.partition_point(|h| h.0 <= t);
                    loot.place(t, (h == 0 || holes[h - 1].1 < t).then(|| place(t)));
                    n += 1;
                }
                while keys.get(k).is_some_and(|t| *t <= at) {
                    loot.key(keys[k]);
                    k += 1;
                }
                let bars: Vec<(Bar, &serde_json::Value)> = l.as_array().unwrap()[1..].iter().enumerate().filter(|r| !r.1.is_null()).map(|(p, r)| (Bar { place: p as u8, quality: r[0].as_i64().unwrap().max(0) as u8 }, r)).collect();
                let only: Vec<Bar> = bars.iter().map(|b| b.0).collect();
                let (wanted, to_read) = if wired { (loot.wanted(at), loot.to_read(&only)) } else { (vec![], true) };
                let rows = bars.iter().map(|(bar, r)| {
                    let name = r[1].as_u64().filter(|n| if wired { to_read && *n < own && wanted.contains(&(*n as u16)) } else { true }).map(|n| n as u16);
                    Seen { bar: *bar, name, number: name.and_then(|_| r[2].as_u64()).map(|n| n as u8), wide: r[1].as_u64().filter(|_| wired && luck.roll() < 0.9).map(|n| (long(n as u16) + luck.from(-3.0, 3.0)).round() as u16) }
                }).collect();
                let began = std::time::Instant::now();
                loot.look(&Look { at, rows });
                let to = looks.get(i + 1).map_or(at + 10.0, |l| f(&l[0]));
                let mut now = at;
                while now < to {
                    let new = loot.judge(now, &|t| Marked { pin: pin[t], since: marked[t], back: Some(if marked[t].is_some() { f64::INFINITY } else { back[t] }) });
                    for s in new {
                        s.mark.iter().for_each(|m| marked[m.thing] = Some(m.at));
                        said.push((now, s));
                    }
                    now += 1.0;
                }
                watch += began.elapsed();
            }
            // against the truth
            let when: Vec<Option<f64>> = list("when").iter().map(serde_json::Value::as_f64).collect();
            let mates: Vec<usize> = list("mates").iter().map(|m| m.as_u64().unwrap() as usize).collect();
            let sum = sums.entry(format!("{} {}", rest.split('-').next().unwrap(), if wired { "as wired" } else { "as the model" })).or_default();
            let mut add = |k: &str, n: usize| *sum.entry(k.to_string()).or_default() += n;
            let mut wrong = vec![];
            for (now, s) in &said {
                for m in &s.mark {
                    if when[m.thing].is_none_or(|t| t > *now) {
                        wrong.push(format!("{:.2} {}", now, s.line()));
                    }
                }
            }
            add("finds", said.len());
            add("wrong", wrong.len());
            for i in (0..pin.len()).filter(|i| pin[*i] && when[*i].is_some() && !mates.contains(i) && things.sort(*i).is_some_and(|s| !s.a_chest())) {
                let k = if kind[i] == "plants" { "plants" } else { "once" };
                add(&format!("{k} taken"), 1);
                add(&format!("{k} marked"), usize::from(marked[i].is_some()));
            }
            // against the other program, find by find
            let names = |s: &Said| -> Vec<u64> { things.gives.as_ref().unwrap().sorts[s.what.rsplit(' ').next().unwrap().parse::<usize>().unwrap()].rows.iter().map(|r| u64::from(*r)).collect() };
            let mut mine: BTreeMap<(u64, Vec<u64>), std::collections::VecDeque<&Said>> = BTreeMap::new();
            said.iter().for_each(|s| mine.entry((s.1.at.to_bits(), names(&s.1))).or_default().push_back(&s.1));
            let mut other: BTreeMap<String, Vec<String>> = BTreeMap::new();
            for t in list("said") {
                let key = (f(&t[0]).to_bits(), t[4].as_array().unwrap().iter().map(|n| n.as_u64().unwrap()).collect::<Vec<_>>());
                for v in t[5].as_array().unwrap() {
                    let (why, marks) = (v[0].as_str().unwrap(), { let mut m: Vec<usize> = v[1].as_array().unwrap().iter().map(|x| x.as_u64().unwrap() as usize).filter(|t| pin[*t]).collect(); m.sort(); m });
                    let Some(s) = mine.get_mut(&key).and_then(std::collections::VecDeque::pop_front) else { other.entry(format!("{why} / not found")).or_default().push(format!("{:.4} {:?}", f(&t[0]), key.1)); continue };
                    let mut m: Vec<usize> = s.mark.iter().map(|m| m.thing).collect();
                    m.sort();
                    // (chests are left out over there: here they may be what it was)
                    let chest = s.near.iter().any(|n| things.sort(n.thing).is_some_and(|s| s.a_chest()));
                    if chest && why == "nothing fits" && m.is_empty() && marks.is_empty() {
                        add("chests", 1);
                        continue;
                    }
                    let same = match s.why {
                        Why::One | Why::Loose => why == "marked",
                        Why::All | Why::Waits => why == "held",
                        Why::Had => why.starts_with("all near"),
                        Why::Further => why.starts_with("a marked"),
                        Why::Nothing | Why::NoKey | Why::Chest => why == "nothing fits",
                        Why::Place => why.starts_with("place"),
                        Why::Pause => why == "pause",
                        Why::Strange => why == "strange",
                        Why::Count => why == "count",
                        Why::Before(..) => false,
                    };
                    if !same || m != marks {
                        other.entry(format!("{why}{} / {:?}{}", if same { "" } else { " (other)" }, s.why, if m == marks { "" } else { ", other marks" })).or_default().push(format!("{:.4} model {marks:?} here {}", f(&t[0]), s.line()));
                    } else {
                        add("the same", 1);
                    }
                }
            }
            for (k, v) in mine {
                for s in v {
                    other.entry(format!("not found / {:?}", s.why)).or_default().push(format!("{:.4} {:?} {}", f64::from_bits(k.0), k.1, s.line()));
                }
            }
            println!("{name} {}: {} finds, {} wrong; {:.0} ms for {} looks", if wired { "as wired" } else { "as the model" }, said.len(), wrong.len(), watch.as_secs_f64() * 1000.0, looks.len());
            wrong.iter().for_each(|w| println!("   WRONG {w}"));
            for (k, v) in &other {
                add(k, v.len());
                println!("   {k}: {}", v.len());
                v.iter().for_each(|v| println!("      {v}"));
            }
        }
    }
    for (k, v) in sums {
        println!("== {k}: {}", v.iter().map(|(a, b)| format!("{a} {b}")).collect::<Vec<_>>().join("; "));
        let share = |a: &str, b: &str| 100.0 * v.get(a).copied().unwrap_or(0) as f64 / v.get(b).copied().unwrap_or(1) as f64;
        println!("   once {:.1} %, plants {:.1} %", share("once marked", "once taken"), share("plants marked", "plants taken"));
    }
}
