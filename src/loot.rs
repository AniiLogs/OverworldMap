//! What was taken, by the game's own list of it: from the rows at the lower left (rows.rs) to the things on the map they
//! came from (gives.rs).
//!
//! The list says what was taken, the pick-up button where. A thing is marked only if it is the one thing with that loot
//! that can be meant. If several can, the find waits until as many have come as there are such things. What the game takes
//! by itself (a clay pot broken from afar, a Lumin Amber walked through) goes by the whole way walked in the time it can
//! have been. Others mark things too (the game's green tick, the prompt, the player's hand): one pickup counts once,
//! whoever saw it first. A wrong mark is worse than a missed one.
//!
//! No picture, file or clock is looked at here: looks, places and key-downs are handed in, each with its own time in
//! seconds of one clock, so that all of it can be tried in made-up worlds. How long rows stand and wait is from the game's
//! own code (PropObtainItem.lua, ItemBatchComponent.lua); what else is a number was measured in made-up walks over the
//! game's real places (25 Dec 2026).

use crate::gives::{DIG, Gives, Sort, Things};
use crate::rows::{Bar, PLACES};
use std::collections::{HashMap, VecDeque};

type P2 = (f64, f64);

/// Where the list begins, and how many rows it can show there: at its own place, pushed down by one card for using a thing
/// at once, and by two (units from the top of the picture). And from one row to the next.
const LISTS: [(f64, usize); 3] = [(1544.0, 5), (1864.0, 3), (2074.0, 1)];
const APART: f64 = 136.0;

// Seconds. A row stands 3 at most, and a bar can be it for so long after it was first seen; it is kept in mind a little
// longer, whether a look shows it or not. And so soon it can be gone (it stands 1.5 at least, 0.4 before it is seen).
const STANDS: f64 = 3.1;
const MIND: f64 = 3.4;
const GONE: f64 = 1.3;
/// The game can stand still for a moment, and its clock with it: then a row is there longer. But one that leaves takes 0.3 to
/// fade, and then the others 0.12 to slide up. So a bar at its place, or above, is the same row however old if that was last
/// seen this short ago; and sooner than STILL no row is gone and another at its place.
const SWAPS: f64 = 0.4;
const STILL: f64 = 0.25;
/// A name can be read when its row was first seen so long ago. Two looks at one row have its number begin within so many
/// units, and rows a pause of the game's list apart come within so long.
const READABLE: f64 = 0.4;
const WIDE: u16 = 6;
const NEXT: f64 = 0.1;
/// What speaks against a reading of the looks: a row more; a bar that is rather another's, for its name is told after so many
/// looks that couldn't tell it; a number that begins elsewhere or a name told differently (in one look that can be a mistake,
/// in two it is another row); a bar missing below another that is there; a row gone too soon; a look at nothing while it
/// stood. And a row that stands too long (more than a new one: mostly it is one), or that is gone with a bar at its place in
/// less time than that takes.
const NEW: u32 = 20;
const OTHER: u32 = 24;
const OFF: u32 = 12;
const TRIES: u8 = 3;
const MISSED: u32 = 12;
const SOON: u32 = 10;
const SLIDE: u32 = 8;
const OLD: u32 = 32;
const FAST: u32 = 40;
/// So many readings are followed at a time, over so many looks, and a row gone is known for so long. A row found before by
/// another reading, worse by no more than this (less than a row), isn't counted again.
const READINGS: usize = 12;
const BACK: u32 = 40;
const LONG: f64 = 5.0;
const NEARLY: u32 = 19;
/// No look for so long while rows stood (tried with 0.5 to 0.8: two looks a second need this much): the rows new in the next
/// one are not judged. For so long at most a row can have been there before the first look.
const PAUSE: f64 = 0.7;
const EMPTY: f64 = 3.0;
/// After a look that had the list full a find may have waited in line for so long. The looks of so long are kept.
const CROWDED: f64 = 1.0;
const LOOKS: f64 = 12.0;
/// A picture may be under way for so long before it is handed in.
const LATE: f64 = 1.0;
/// From the taking to its first row: the game gathers the answers of so long, and its server answers within so long (one is
/// asked for a pot's loot once a second). Then the row fades in; a gold one flashes white first.
const GATHERS: f64 = 0.1;
const TRIP: f64 = 1.0;
const FADES: f64 = 0.3;
const FLASHES: f64 = 0.9;
const GOLD: u8 = 5;
/// Places and key-downs are remembered for so long. Between two places so near in time the player went straight; where none
/// is known in between, both count if they are this near to the moment (seconds) and to each other (metres).
const KEPT: f64 = 40.0;
const STRAIGHT: f64 = 0.5;
const AROUND: f64 = 1.0;
const TOGETHER: f64 = 4.0;
/// Metres: a thing is near within its own reach and this much more. One a little beyond its reach isn't meant while a
/// marked one of its kind is within its own and so much more: that mark may be the wrong one.
const ROOM: f64 = 4.0;
const NEARER: f64 = 1.5;
/// Names are worth trying of things this near (metres) to where the player was so lately (seconds).
const ABOUT: f64 = 100.0;
const LATELY: f64 = 5.0;
/// Seconds: a mark by another belongs to a find that comes within so long; the same pickup is seen by both within so long.
const OTHERS: f64 = 120.0;
const SAME: f64 = 20.0;
/// A find that could be several things waits so long, and no longer than this share of the time until one of them is back.
const HOLDS: f64 = 600.0;
const SHARE: f64 = 0.75;
/// Nothing in the game is back sooner (the plants: three minutes to a day by the game's files). So long at least is what nobody
/// knows the time of gone, and what has no pin that can be marked.
const SOONEST: f64 = 60.0;
/// A plant counts as standing again when this share of its time is left, and at least so many seconds.
const EARLY: f64 = 0.1;
const LEAST: f64 = 5.0;
/// Team-mates: two finds of a dig spot, stump, shell or pot that is not near, within so long, say that one is about for so
/// long. Then a pot is near only within so many metres, and one of its kind within so many more makes it doubtful.
const ODD: f64 = 300.0;
const TEAM: f64 = 600.0;
const POT_NEAR: f64 = 6.0;
const POT_ABOUT: f64 = 60.0;
/// So many finds in a row at an open thing without the button: the player has another one.
const KEYLESS: u8 = 3;
/// The shortcut pressed this soon after a mark made here, this near to it (metres), was meant for it.
const HABIT: f64 = 2.0;
const BESIDE: f64 = 6.0;
/// The list isn't read: so many rows running that should have been told and weren't, each there for so long; or so many
/// things in a row at which the button was pressed and no row came.
const UNTOLD: u8 = 8;
const THERE: f64 = 1.0;
const SILENT: usize = 3;

/// A row in one look: its bar, its name once told, its count once read (None: not told, not read, or not sure). `wide`:
/// where its number begins (units from the picture's left edge), so how long its name is, told or not.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Seen {
    pub bar: Bar,
    pub name: Option<u16>,
    pub number: Option<u8>,
    pub wide: Option<u16>,
}

/// One look at the list: when its picture was made, and its rows top to bottom (none: nothing stands there).
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    pub at: f64,
    pub rows: Vec<Seen>,
}

/// What the map says of a thing now.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Marked {
    /// It has a pin on one of the scene's maps. (One without is never marked, but what was found may be its.)
    pub pin: bool,
    /// Since when it is marked, if it is.
    pub since: Option<f64>,
    /// Seconds until it stands again once taken: infinite for what is found once, None where the game's data doesn't say.
    pub back: Option<f64>,
}

/// Who else marks things.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum By {
    Hand,
    Shortcut,
    Tick,
    Prompt,
}

/// Which witness marks what the list can tell (`Loot::tells`): the game's prompt, as at every start (and why), or the list
/// alone.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Witness {
    Prompt(&'static str),
    List,
}

/// What was made of a find.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Why {
    /// The one thing it can be.
    One,
    /// As many finds as things they can be: all of them.
    All,
    /// It can be several: it waits.
    Waits,
    /// The one thing it can be has no pin, or is a chest.
    Loose,
    Chest,
    /// Nothing near gives it, or it wasn't this player's doing.
    Nothing,
    NoKey,
    /// All that is near is marked; what is open lies further off than one marked; another has marked it just before.
    Had,
    Further,
    Before(By, f64),
    /// Not to be judged: where the player was isn't known; no look was taken just before; a row beside it isn't told; how
    /// many it was isn't sure, or more than the button was pressed.
    Place,
    Pause,
    Strange,
    Count,
}

/// A thing near enough to be meant: the game's number of it, how far off it was, and whether it stood.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Near {
    pub thing: usize,
    pub id: i64,
    pub far: f64,
    pub open: bool,
}

/// A find and what was made of it, for the map and for a line of the log.
#[derive(Clone, Debug, PartialEq)]
pub struct Said {
    /// When its first row was first seen.
    pub at: f64,
    /// What gives such rows, how many rows, and how many of it.
    pub what: String,
    pub rows: usize,
    pub number: u8,
    /// When it can have been taken, and how often the button was pressed in that time.
    pub window: (f64, f64),
    pub keys: usize,
    pub near: Vec<Near>,
    pub why: Why,
    /// The things to mark, all in one step. (Those of waiting finds that this one settles are among them.)
    pub mark: Vec<Mark>,
}

/// A thing to mark: the game's number of it, when it was taken, and how far off it was then (metres).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mark {
    pub thing: usize,
    pub id: i64,
    pub at: f64,
    pub far: f64,
}

impl By {
    pub fn says(self) -> &'static str {
        match self {
            By::Hand => "hand",
            By::Shortcut => "the shortcut",
            By::Tick => "the game's tick",
            By::Prompt => "the prompt",
        }
    }
}

impl Said {
    /// The line for the log: numbers of the game's, none of the player's words, and nothing of their keys.
    pub fn line(&self) -> String {
        let number = if self.number > 1 { format!(" x{}", self.number) } else { String::new() };
        let near: Vec<String> = self.near.iter().take(6).map(|n| format!("{} at {:.1} m{}", n.id, n.far, if n.open { "" } else { " (marked)" })).collect();
        let near = if near.is_empty() { "none near".into() } else { format!("near: {}{}", near.join(", "), if self.near.len() > 6 { ", ..." } else { "" }) };
        let ids: Vec<String> = self.mark.iter().map(|m| m.id.to_string()).collect();
        let why = match self.why {
            Why::One => "the one it can be".into(),
            Why::All => "as many finds as things they can be".into(),
            Why::Waits => match self.near.iter().filter(|n| n.open).count() {
                1 => "waits: it can be the open one, one just marked or one further off".into(),
                n => format!("waits: it can be {n}"),
            },
            Why::Loose => "the one it can be is none to mark here".into(),
            Why::Chest => "a chest: the game's tick marks it".into(),
            Why::Nothing => "nothing with these rows near".into(),
            Why::NoKey => "nothing near was taken by this player".into(),
            Why::Had => "all near are marked".into(),
            Why::Further => "a marked one is nearer".into(),
            Why::Before(by, ago) => format!("marked by {} {ago:.1} s before", by.says()),
            Why::Place => "where the player was isn't known".into(),
            Why::Pause => "no look just before".into(),
            Why::Strange => "a row beside it isn't told".into(),
            Why::Count => "how many isn't sure".to_string(),
        };
        format!("loot: {}{number}, {} rows, taken {:.1} to {:.1} s before them; {near}: {}{why}", self.what, self.rows,
            self.at - self.window.0, self.at - self.window.1, if ids.is_empty() { String::new() } else { format!("mark {}, ", ids.join(" and ")) })
    }
}

/// A row as a thing gives it: its colour, and its name where that can be told. (`text`: which one it is where it can't.)
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
struct Word {
    quality: u8,
    name: Option<u16>,
    text: u32,
}

/// The rows of a thing, top to bottom, and all in the scene that gives just these, by sort (Gives::sorts).
struct Set {
    rows: Vec<Word>,
    of: Vec<(u16, Vec<u32>)>,
    /// Whether the game takes any of them by itself, and any by the button.
    itself: bool,
    keyed: bool,
    /// Seconds after which one was found again though marked and not due yet, the shortest first.
    again: Vec<f64>,
}

impl Set {
    /// The time it is gone at most, as found out here. (One such find alone may have been a gift.)
    fn short(&self) -> f64 {
        self.again.get(1).copied().unwrap_or(f64::INFINITY)
    }

    /// Whether the list can tell it from everything else: of three rows and more one name may be missing.
    fn told(&self) -> bool {
        self.rows.iter().filter(|w| w.name.is_none()).count() <= usize::from(self.rows.len() > 2)
    }
}

/// A find that can be several things, until when it waits.
struct Held {
    at: f64,
    things: Vec<usize>,
    until: f64,
    /// How far off each of those near was.
    near: Vec<(usize, f64)>,
}

/// What belongs to one scene.
#[derive(Default)]
struct Here {
    things: Things,
    sets: Vec<Set>,
    /// The set each sort's things give (Gives::sorts).
    set_of: Vec<Option<usize>>,
    held: Vec<Held>,
    /// Marks by others that a find may come for yet: when, which, by whom. And those made here.
    others: Vec<(f64, usize, By)>,
    mine: Vec<(f64, usize)>,
    /// Those of others that their find has come for: when, and which.
    explained: Vec<(f64, usize)>,
}

impl Here {
    fn new(things: &Things, label: &dyn Fn(u32) -> Option<u16>) -> Here {
        let Some(gives) = &things.gives else { return Here::default() };
        let mut sets: Vec<Set> = vec![];
        let mut set_of = vec![None; gives.sorts.len()];
        let mut by: HashMap<Vec<Word>, usize> = HashMap::new();
        for (n, t) in things.all.iter().enumerate() {
            let s = &gives.sorts[usize::from(t.sort)];
            let set = *set_of[usize::from(t.sort)].get_or_insert_with(|| {
                let rows: Vec<Word> = s.rows.iter().filter_map(|i| Some((*i, gives.items.get(i)?))).map(|(i, item)| {
                    let name = label(i);
                    Word { quality: item.quality, name, text: if name.is_some() { 0 } else { item.name } }
                }).collect();
                *by.entry(rows.clone()).or_insert_with(|| {
                    sets.push(Set { rows, of: vec![], itself: false, keyed: false, again: vec![] });
                    sets.len() - 1
                })
            });
            let set = &mut sets[set];
            set.itself |= s.itself;
            set.keyed |= !s.itself;
            match set.of.iter_mut().find(|o| o.0 == t.sort) {
                Some(o) => o.1.push(n as u32),
                None => set.of.push((t.sort, vec![n as u32])),
            }
        }
        Here { things: things.clone(), sets, set_of, ..Here::default() }
    }

    fn sort(&self, thing: usize) -> Option<&Sort> {
        self.things.sort(thing)
    }

    fn place(&self, thing: usize) -> P2 {
        let t = &self.things.all[thing];
        (t.x, t.z)
    }

    /// Whether a thing stands, by what the map says of it: not marked, or about to be back.
    fn open(&self, thing: usize, m: Marked, now: f64) -> bool {
        let Some(at) = m.since else { return true };
        match m.back {
            // (one nobody knows the time of may be back at any moment, but for the first minute)
            None => now >= at + SOONEST,
            Some(b) if b.is_infinite() => false,
            Some(b) => {
                let b = b.min(self.short(thing));
                now + (b * EARLY).max(LEAST) >= at + b
            }
        }
    }

    fn short(&self, thing: usize) -> f64 {
        self.set_of[usize::from(self.things.all[thing].sort)].map_or(f64::INFINITY, |s| self.sets[s].short())
    }
}

/// Where the player was and what they pressed, lately.
#[derive(Default)]
struct Past {
    places: VecDeque<(f64, P2)>,
    keys: VecDeque<f64>,
    /// When the watch of the keys began or ended.
    watch: VecDeque<(f64, bool)>,
    /// The finds taken by the button: from when to when each can have been.
    pressed: Vec<(f64, f64)>,
}

impl Past {
    /// Where the player was at a moment: a place, or the two around it. None: that isn't known.
    fn at(&self, t: f64) -> Option<[P2; 2]> {
        let i = self.places.partition_point(|p| p.0 <= t);
        let a = *self.places.get(i.checked_sub(1)?)?;
        let Some(b) = self.places.get(i) else { return (t - a.0 <= STRAIGHT).then_some([a.1; 2]) };
        if b.0 - a.0 <= STRAIGHT {
            let s = (t - a.0) / (b.0 - a.0);
            return Some([(a.1.0 + (b.1.0 - a.1.0) * s, a.1.1 + (b.1.1 - a.1.1) * s); 2]);
        }
        (t - a.0 <= AROUND && b.0 - t <= AROUND && far(a.1, b.1) <= TOGETHER).then_some([a.1, b.1])
    }

    /// The way walked from one moment to another. None: some of it isn't known.
    fn way(&self, from: f64, to: f64) -> Option<Vec<P2>> {
        let mut way = self.at(from)?.to_vec();
        let mut last = (from, way[1]);
        let i = self.places.partition_point(|p| p.0 <= from);
        let end = self.at(to)?;
        for &(t, p) in self.places.range(i..).take_while(|p| p.0 < to).chain([&(to, end[0])]) {
            if t - last.0 > STRAIGHT && (t - last.0 > AROUND || far(last.1, p) > TOGETHER) {
                return None;
            }
            last = (t, p);
            way.push(p);
        }
        way.push(end[1]);
        Some(way)
    }

    fn keys(&self, from: f64, to: f64) -> impl Iterator<Item = f64> + '_ {
        self.keys.range(self.keys.partition_point(|k| *k < from)..).copied().take_while(move |k| *k <= to)
    }

    /// Whether so many more finds from that time can each have a key-down of their own beside the finds before. If they can,
    /// they are kept with those.
    fn each_pressed(&mut self, from: f64, to: f64, finds: u8) -> bool {
        self.pressed.retain(|p| p.1 >= from - KEPT / 2.0);
        let mut all = self.pressed.clone();
        all.resize(all.len() + usize::from(finds), (from, to));
        // (the one whose time ends first takes its first key-down)
        all.sort_by(|a, b| a.1.total_cmp(&b.1));
        let mut keys: Vec<f64> = self.keys.iter().copied().collect();
        let fit = all.iter().all(|p| keys.iter().position(|k| (p.0..=p.1).contains(k)).map(|k| keys.remove(k)).is_some());
        if fit {
            self.pressed = all;
        }
        fit
    }

    /// Whether the keys were watched all that time.
    fn watched(&self, from: f64, to: f64) -> bool {
        let i = self.watch.partition_point(|w| w.0 <= from);
        i > 0 && self.watch[i - 1].1 && self.watch.range(i..).take_while(|w| w.0 <= to).all(|w| w.1)
    }
}

fn far(a: P2, b: P2) -> f64 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

/// How far a place lies from a way walked.
fn off(way: &[P2], p: P2) -> f64 {
    way.windows(2).map(|w| {
        let (along, to) = ((w[1].0 - w[0].0, w[1].1 - w[0].1), (p.0 - w[0].0, p.1 - w[0].1));
        let long = along.0 * along.0 + along.1 * along.1;
        let s = if long > 0.0 { ((along.0 * to.0 + along.1 * to.1) / long).clamp(0.0, 1.0) } else { 0.0 };
        (to.0 - along.0 * s).hypot(to.1 - along.1 * s)
    }).fold(f64::MAX, f64::min)
}

/// A row of the list, followed from look to look.
#[derive(Clone)]
struct Row {
    /// The look that had it first; the one before that; and the last one before of which it is sure that nothing waited in
    /// line: it can have been there since.
    first: f64,
    before: f64,
    since: f64,
    /// Its bar's colour once seen, and when it was last.
    quality: Option<u8>,
    seen: f64,
    /// Its name and its count as last read, and once two looks agree on them.
    read: Option<u16>,
    name: Option<u16>,
    counted: Option<u8>,
    number: Option<u8>,
    /// The least and the most its number's beginning was seen at (Seen::wide), and in how many looks.
    wide: Option<(u16, u16, u8)>,
    /// So many looks into its words didn't tell its name, and whether one ever did.
    tries: u8,
    told: bool,
    /// The first look that had its bar and the last one, and at which place from the top.
    born: (u32, usize),
    at: (u32, usize),
    /// It was new after a pause between the looks; and it was out of sight for a while, so what is seen since may be another.
    pause: bool,
    lost: bool,
    /// It was looked into; and then: it is of no set, or of a find.
    done: bool,
    strange: bool,
    found: bool,
}

impl Row {
    fn new(first: f64, before: f64, since: f64, pause: bool) -> Row {
        Row {
            first, before, since, quality: None, seen: f64::MIN, read: None, name: None, counted: None, number: None,
            wide: None, tries: 0, told: false, born: (0, 0), at: (0, 0), pause, lost: false, done: false, strange: false, found: false,
        }
    }

    /// Whether this can be its bar, at this place. (One told twice may be told wrongly for once: `see`.)
    fn fits(&self, at: f64, place: usize, s: &Seen) -> bool {
        (at < self.first + STANDS || at < self.seen + SWAPS && place <= self.at.1) && self.quality.is_none_or(|q| q == s.bar.quality)
            && (s.name.is_none() || self.read.is_none() || s.name == self.read || self.name.is_some())
    }

    /// Its bar in one more look. `words`: its name was tried there. What speaks against its being this row.
    fn see(&mut self, at: f64, look: (u32, usize), s: &Seen, words: bool) -> u32 {
        let mut odd = 0;
        if self.quality.is_none() {
            self.born = look;
        } else {
            self.lost |= at - self.seen >= SWAPS;
            if self.lost && at >= self.first + STANDS && self.seen < self.first + STANDS {
                odd += OLD;
            }
        }
        (self.quality, self.seen, self.at) = (Some(s.bar.quality), at, look);
        if s.name.is_some() {
            odd += if self.name.is_some() && s.name != self.name { OFF } else { 0 };
            self.name = self.name.or(s.name.filter(|_| s.name == self.read));
            self.read = s.name;
        }
        if s.number.is_some() {
            self.number = self.number.or(s.number.filter(|_| s.number == self.counted));
            self.counted = s.number;
        }
        // (its name told only after all these looks into it: rather another's)
        if words && at >= self.first + READABLE + if s.bar.quality == GOLD { FLASHES - FADES } else { 0.0 } {
            if s.name.is_none() {
                self.tries = self.tries.saturating_add(1);
            } else if std::mem::replace(&mut self.tries, 0) >= TRIES && !self.told {
                odd += OTHER;
            }
        }
        self.told |= s.name.is_some();
        if let Some(w) = s.wide {
            self.wide = match self.wide {
                Some((a, b, n)) if w > a + WIDE || w + WIDE < b => {
                    odd += OFF;
                    // (known from one look only: that may have been the wrong one)
                    Some(if n == 1 { (w, w, 1) } else { (a, b, n) })
                }
                Some((a, b, n)) => Some((a.min(w), b.max(w), n.saturating_add(1))),
                None => Some((w, w, 1)),
            };
        }
        odd
    }
}

/// One way to read the looks: which rows there were. The list loses rows only at the top and gets them only at the foot, so
/// all that isn't known is how many were gone in each look.
#[derive(Clone, Default)]
struct Reading {
    /// The oldest first: those from `mind` on may still stand.
    rows: Vec<Row>,
    mind: usize,
    /// How much speaks against it.
    odd: u32,
    /// Which row was the uppermost, look by look.
    tops: Vec<(u32, isize)>,
}

impl Reading {
    /// The same with one look more, these bars from this row on. None: that can't be.
    fn with(&self, top: usize, look: u32, at: f64, list: &[Option<Seen>], words: bool, new: &Row) -> Option<Reading> {
        if self.rows[top..].iter().zip(list).enumerate().any(|(n, (r, s))| s.as_ref().is_some_and(|s| !r.fits(at, n, s))) {
            return None;
        }
        let mut w = self.clone();
        // rows gone sooner than they go; and rows below the lowest bar, which can't be gone before it
        w.odd += self.rows[self.mind..top].iter().filter(|r| r.quality.is_some() && at < r.before + GONE).count() as u32 * SOON;
        w.odd += self.rows[self.mind..top].iter().filter(|r| at < r.seen + STILL && list[..list.len().min(r.at.1 + 1)].iter().any(Option::is_some)).count() as u32 * FAST;
        w.odd += self.rows[(top + list.len()).min(self.rows.len())..].iter().filter(|r| r.quality.is_some()).count() as u32 * MISSED;
        w.odd += (top + list.len()).saturating_sub(self.rows.len()) as u32 * NEW;
        w.rows.resize_with(w.rows.len().max(top + list.len()), || new.clone());
        w.mind = top;
        for (n, (r, s)) in w.rows[top..].iter_mut().zip(list).enumerate() {
            if let Some(s) = s {
                w.odd += r.see(at, (look, n), s, words);
            }
        }
        w.tops.push((look, top as isize));
        Some(w)
    }

    /// The same after a look with no bar at all: the rows are gone, or on their way up for a moment.
    fn empty(mut self, gone: bool, at: f64) -> Reading {
        if gone {
            self.odd += self.rows[self.mind..].iter().filter(|r| r.quality.is_some() && at < r.before + GONE).count() as u32 * SOON;
            self.mind = self.rows.len();
        } else {
            self.odd += SLIDE;
        }
        self
    }

    /// The row that stood at a place in a look.
    fn row(&self, (look, place): (u32, usize)) -> Option<usize> {
        let top = self.tops.iter().rev().find(|t| t.0 == look)?.1;
        usize::try_from(top + place as isize).ok().filter(|r| *r < self.rows.len())
    }

    /// The rows it has where another reading had this one first and last.
    fn same(&self, r: &Row) -> impl Iterator<Item = usize> {
        [self.row(r.born), self.row(r.at)].into_iter().flatten()
    }

    /// Whether another reading has the same rows, but for when they came: then one of the two is enough.
    fn like(&self, other: &Reading) -> bool {
        self.mind == other.mind && self.rows.len() == other.rows.len()
            && self.rows.iter().zip(&other.rows).all(|(a, b)| (a.quality, a.read, a.name, a.done, a.found) == (b.quality, b.read, b.name, b.done, b.found))
    }

    /// The other one's times are as good as its own.
    fn join(&mut self, other: &Reading) {
        for (a, b) in self.rows.iter_mut().zip(&other.rows) {
            (a.first, a.before, a.since, a.pause) = (a.first.max(b.first), a.before.min(b.before), a.since.min(b.since), a.pause || b.pause);
        }
    }

    /// Forgets the rows long gone: what else there may have been then has been looked into, or doesn't matter any more.
    fn forget(&mut self, look: u32, at: f64) {
        let old = self.rows[..self.mind].iter().take_while(|r| at > r.first + LONG).count();
        self.rows.drain(..old);
        self.mind -= old;
        self.tops.retain(|t| t.0 + BACK > look);
        self.tops.iter_mut().for_each(|t| t.1 -= old as isize);
    }
}

/// Rows of one set that came together.
struct Find {
    set: usize,
    first: f64,
    /// From when on its first row can have come.
    since: f64,
    number: u8,
    /// All of the time it can have come in was watched.
    just: bool,
    /// Why it can't be judged.
    not: Option<Why>,
}

/// The time it can have been taken in, if this sort of thing gave it: before the row came in, by the trip to the game's
/// server and back, by how long the action takes and by how long the thing takes to open.
fn window(s: &Sort, since: f64, first: f64) -> (f64, f64) {
    let least = GATHERS + s.opens;
    (since - least - s.takes - if s.pot() { 2.0 * TRIP } else { TRIP }, first - least)
}

/// What a sort of thing is called in the log.
fn called(s: &Sort) -> String {
    let what = match s {
        s if s.a_chest() => "chest",
        s if s.pot() => "clay pot",
        s if s.action == DIG => "dig spot",
        s if s.holder() => "stump or shell",
        s if s.itself => "Amber or curio",
        s if s.chest => "thing",
        _ => "plant",
    };
    format!("{what} {}", s.id)
}

/// Which of the LISTS a look shows, and what stands at each of its places down to the lowest bar.
fn laid(rows: &[Seen]) -> (usize, Vec<Option<Seen>>) {
    for (cards, (top, places)) in LISTS.into_iter().enumerate() {
        let mut list = vec![];
        for r in rows {
            let down = PLACES.get(usize::from(r.bar.place)).map_or(-1.0, |p| (p - top) / APART);
            if down.fract() == 0.0 && (0.0..places as f64).contains(&down) {
                list.resize(list.len().max(down as usize + 1), None);
                list[down as usize] = Some(*r);
            }
        }
        if !list.is_empty() {
            return (cards, list);
        }
    }
    (0, vec![])
}

/// What the rows from one on are.
enum Is {
    /// It can't be said yet: a name isn't told, or more of them may come.
    Open,
    Nothing,
    Set(usize),
}

/// One for the whole run.
pub struct Loot {
    scene: i64,
    here: Here,
    /// What belongs to the other scenes.
    away: HashMap<i64, Here>,
    past: Past,
    /// The rows, by all readings of the looks still possible: the best first, never none. And how many looks had any.
    readings: Vec<Reading>,
    number: u32,
    /// The last looks: when, whether something may have waited in line there and whether there was any row. When nobody knows
    /// what was before a look (none for long, or the player's place isn't known). The last one that counted, and the last picture.
    looks: VecDeque<(f64, bool, bool)>,
    dark: Option<f64>,
    last: Option<f64>,
    picture: f64,
    /// Which of the LISTS it was, its bars, and whether all of them are told.
    cards: usize,
    bars: Vec<Bar>,
    list: Vec<Option<Seen>>,
    all_told: bool,
    /// Counts are read at all.
    counts: bool,
    /// Finds of something not near, and until when a team-mate is about.
    odd: Vec<f64>,
    team: f64,
    /// Finds in a row without the button, and whether it was ever pressed for one.
    keyless: u8,
    button: bool,
    witness: Witness,
    /// Rows running that should have been told. And the things at which the button was pressed (from when to when) that no
    /// row has come from yet; until when the presses were looked into; and the things none came from.
    untold: u8,
    tries: Vec<(usize, f64, f64)>,
    asked: f64,
    silent: Vec<usize>,
    /// The rows looked into since this was last asked for: all, those not told by name, and those told that nothing here gives.
    rows: [u32; 3],
}

impl Loot {
    pub fn new() -> Loot {
        Loot { scene: 0, here: Here::default(), away: HashMap::new(), past: Past::default(), readings: vec![Reading::default()], number: 0, looks: VecDeque::new(), dark: None, last: None, picture: f64::MIN,
            cards: 0, bars: vec![], list: vec![], all_told: false, counts: false, odd: vec![], team: f64::MIN, keyless: 0, button: false, witness: Witness::Prompt("nothing found by the list yet"),
            untold: 0, tries: vec![], asked: f64::MIN, silent: vec![], rows: [0; 3] }
    }

    /// The scene the player is in: its things, and which label each item's row has (None: its name can never be told: cut
    /// in the list, or no letters for it). To be called when any of it changes.
    pub fn scene(&mut self, scene: i64, things: &Things, label: &dyn Fn(u32) -> Option<u16>) {
        let new = Here::new(things, label);
        if scene != self.scene {
            let before = std::mem::replace(&mut self.here, self.away.remove(&scene).unwrap_or_default());
            self.away.insert(std::mem::replace(&mut self.scene, scene), before);
            // (where the player was and what they pressed was in the other one)
            self.past = Past { watch: std::mem::take(&mut self.past.watch), ..Past::default() };
        } else if self.known(&new) {
            return;
        }
        // (as it was left: what waits there still does)
        if !self.known(&new) {
            self.here = new;
        }
        self.readings = vec![Reading::default()];
        self.looks.clear();
        self.dark = None;
        self.tries.clear();
        self.silent.clear();
        (self.last, self.cards, self.untold, self.asked) = (None, 0, 0, f64::MIN);
        self.bars.clear();
        self.list.clear();
    }

    /// Whether these are the things and names it has.
    fn known(&self, new: &Here) -> bool {
        self.here.things.all == new.things.all && self.here.sets.len() == new.sets.len() && self.here.sets.iter().zip(&new.sets).all(|(a, b)| a.rows == b.rows)
    }

    /// Every turn: where the player is, in the scene's own metres. None: not known.
    pub fn place(&mut self, at: f64, place: Option<P2>) {
        let Some(place) = place.filter(|_| self.past.places.back().is_none_or(|p| p.0 < at)) else { return };
        self.past.places.push_back((at, place));
        while self.past.places.front().is_some_and(|p| p.0 < at - KEPT) {
            self.past.places.pop_front();
        }
    }

    /// The pick-up button (F, or Y of a controller) went down.
    pub fn key(&mut self, at: f64) {
        self.past.keys.push_back(at);
        while self.past.keys.front().is_some_and(|k| *k < at - KEPT) {
            self.past.keys.pop_front();
        }
    }

    /// Whether the button is watched, from now on.
    pub fn watched(&mut self, at: f64, watching: bool) {
        if self.past.watch.back().is_none_or(|w| w.1 != watching) {
            self.past.watch.push_back((at, watching));
        }
        while self.past.watch.get(1).is_some_and(|w| w.0 < at - KEPT) {
            self.past.watch.pop_front();
        }
    }

    /// The names worth trying now: of all that gives loot around where the player was in the last seconds.
    pub fn wanted(&self, now: f64) -> Vec<u16> {
        // (one place for each 10 m of the way)
        let mut spots: Vec<P2> = vec![];
        for p in self.past.places.iter().rev().take_while(|p| p.0 >= now - LATELY) {
            if spots.last().is_none_or(|s| far(*s, p.1) > 10.0) {
                spots.push(p.1);
            }
        }
        let near = |s: &&Set| s.of.iter().flat_map(|o| &o.1).any(|t| { let t = self.here.place(*t as usize); spots.iter().any(|s| far(*s, t) <= ABOUT) });
        let mut names: Vec<u16> = self.here.sets.iter().filter(near).flat_map(|s| &s.rows).filter_map(|w| w.name).collect();
        names.sort_unstable();
        names.dedup();
        names
    }

    /// Whether the names of a look with these bars are worth reading: not while they are the last look's and all told.
    pub fn to_read(&self, bars: &[Bar]) -> bool {
        !(self.all_told && self.bars == bars)
    }

    /// Whether how many it says behind this name counts: two alike taken at once come as one row "x2".
    pub fn counted(&self, name: u16) -> bool {
        self.here.sets.iter().any(|s| s.keyed && s.rows.len() == 1 && s.rows[0].name == Some(name))
    }

    /// Whether the list can tell this thing. What it can't, and the chests, is left to the prompt and the game's tick.
    pub fn tells(&self, thing: usize) -> bool {
        self.here.sort(thing).is_some_and(|s| !s.a_chest()) && self.here.set_of[usize::from(self.here.things.all[thing].sort)].is_some_and(|s| self.here.sets[s].told())
    }

    pub fn look(&mut self, look: &Look) {
        let at = look.at;
        // (the same picture once more)
        if at <= self.picture {
            return;
        }
        self.picture = at;
        let (cards, list) = laid(&look.rows);
        // a bar on its way up passes the place it would have under a card: that counts only when two looks have it so
        if std::mem::replace(&mut self.cards, cards) != cards && cards > 0 {
            return;
        }
        let before = self.last.replace(at);
        // (however long: the game may have stood still, and the same rows stand there again)
        let pause = before.is_none_or(|b| at - b > PAUSE && self.readings.iter().any(|w| w.mind < w.rows.len()));
        let before = before.unwrap_or(at);
        // (no look for long, or none that says anything: where the player was isn't known either while a panel is open)
        let long = at - before > CROWDED || self.past.places.back().is_none_or(|p| at - p.0 > STRAIGHT);
        if long {
            self.dark = Some(at);
        }
        let since = self.calm().unwrap_or(before).min(before);
        let place = |s: &Option<Seen>| s.map(|s| s.bar);
        let still = at - before < STILL && !list.is_empty() && list.iter().map(place).eq(self.list.iter().map(place));
        self.list.clone_from(&list);
        for w in self.readings.iter_mut().filter(|_| !still) {
            while w.rows.get(w.mind).is_some_and(|r| at >= r.first + MIND && at >= r.seen + SWAPS) {
                w.mind += 1;
            }
        }
        if !list.is_empty() {
            self.number += 1;
            self.counts |= look.rows.iter().any(|s| s.number.is_some());
            let bars: Vec<Bar> = look.rows.iter().map(|r| r.bar).collect();
            let words = self.to_read(&bars) && look.rows.iter().any(|r| r.name.is_some() || r.wide.is_some());
            let new = Row::new(at, before, since, pause);
            // the very bars of the look just before: no row came or went. Else any of them may have
            let mut all: Vec<Reading> = if still { self.readings.iter().filter_map(|w| w.with(w.tops.last()?.1.try_into().ok()?, self.number, at, &list, words, &new)).collect() } else { vec![] };
            if all.is_empty() {
                all = self.readings.iter().flat_map(|w| (w.mind..=w.rows.len()).filter_map(|top| w.with(top, self.number, at, &list, words, &new))).collect();
            }
            self.keep(all, at);
        } else if self.readings.iter().any(|w| w.mind < w.rows.len()) {
            let all = std::mem::take(&mut self.readings).into_iter().flat_map(|w| if w.mind < w.rows.len() { vec![w.clone().empty(true, at), w.empty(false, at)] } else { vec![w] }).collect();
            self.keep(all, at);
        }
        // the list is full from its third place on; from the second with a card over it, and with two at once
        self.looks.push_back((at, long || list.len() > 2 - cards, !list.is_empty()));
        while self.looks.front().is_some_and(|l| l.0 < at - LOOKS) {
            self.looks.pop_front();
        }
        self.bars = look.rows.iter().map(|r| r.bar).collect();
        let best = &self.readings[0];
        self.all_told = best.rows[best.mind..].iter().zip(&list).all(|(r, s)| s.is_none() || r.read == r.name && r.name.is_some_and(|n| r.number.is_some() || !self.counts || !self.counted(n)));
    }

    /// The best of these readings, one of each kind.
    fn keep(&mut self, mut all: Vec<Reading>, at: f64) {
        all.sort_by_key(|w| w.odd);
        self.readings.clear();
        for w in all {
            match self.readings.iter().position(|o| o.like(&w)) {
                Some(o) if self.readings[o].odd == w.odd => self.readings[o].join(&w),
                None if self.readings.len() < READINGS => self.readings.push(w),
                _ => {}
            }
        }
        let least = self.readings[0].odd;
        self.readings.iter_mut().for_each(|w| { w.odd -= least; w.forget(self.number, at) });
    }

    /// The last look of which it is sure that nothing waited in line: the list wasn't full in the second before it.
    fn calm(&self) -> Option<f64> {
        let calm = (0..self.looks.len()).rev().find(|&i| !self.full(self.looks[i].0));
        calm.map(|i| self.looks[i].0).or(self.looks.front().map(|l| l.0 - EMPTY))
    }

    /// Whether any look of the second up to this one had the list full.
    fn full(&self, at: f64) -> bool {
        self.looks.iter().rev().skip_while(|l| l.0 > at).take_while(|l| l.0 > at - CROWDED).any(|l| l.1)
    }

    /// What has come of it by now, in the order it was found. `state`: what the map says of a thing. What is said to be
    /// marked must be marked there before the next turn.
    pub fn judge(&mut self, now: f64, state: &dyn Fn(usize) -> Marked) -> Vec<Said> {
        let (mut said, mut taken) = (vec![], vec![]);
        while let Some(f) = self.find(now, state) {
            // x2: two finds in one
            for nth in 0..f.number {
                let s = self.weigh(&f, nth, now, state, &mut taken);
                let once = f.not.is_some() || s.why == Why::Count;
                said.push(s);
                if once {
                    break;
                }
            }
        }
        if self.witness == Witness::List {
            self.unanswered(now, state);
        }
        said
    }

    /// The next find: from the first row not looked into yet on, the longest set that fits. None: no more for now.
    fn find(&mut self, now: f64, state: &dyn Fn(usize) -> Marked) -> Option<Find> {
        let upto = self.last.map_or(now, |l| l.max(now - LATE));
        loop {
            let i = self.readings[0].rows.iter().position(|r| !r.done)?;
            // a place that stayed empty was no row
            if self.readings[0].rows[i].quality.is_none() && self.over(i, upto) {
                self.readings[0].rows[i].done = true;
                continue;
            }
            let set = match self.is(i, upto) {
                Is::Open => return None,
                Is::Nothing => None,
                Is::Set(s) => Some(s),
            };
            let of = set.map_or(1, |s| self.here.sets[s].rows.len());
            let rows = &self.readings[0].rows;
            let (mut number, mut not) = (1, None);
            if let Some(s) = set.map(|s| &self.here.sets[s]).filter(|_| of == 1) {
                // a row alone may be of something longer: those beside it that came with it must be told too. (What the
                // game takes by itself has no key-down to go by: those of the look before and after as well.)
                let with = |a: &Row, b: &Row| if s.itself { b.before <= a.first + NEXT } else { b.first <= a.first + NEXT };
                let mut strange = i > 0 && rows[i - 1].strange && with(&rows[i - 1], &rows[i]);
                if rows.get(i + 1).is_some_and(|r| !r.done && with(&rows[i], r)) {
                    match self.is(i + 1, upto) {
                        Is::Open => return None,
                        Is::Nothing => strange = true,
                        Is::Set(_) => {}
                    }
                }
                if strange {
                    not = Some(Why::Strange);
                } else if s.keyed && self.counts {
                    match rows[i].number {
                        Some(n) => number = n.max(1),
                        None if !self.over(i, upto) => return None,
                        None => not = Some(Why::Count),
                    }
                }
            }
            // another reading, as good, has these rows as found before
            let twice = |r: &Row| self.readings[1..].iter().any(|w| w.odd <= NEARLY && r.quality.is_some() && w.same(r).any(|o| w.rows[o].found));
            if set.is_some() && rows[i..i + of].iter().any(twice) {
                if !(i..i + of).all(|r| self.over(r, upto)) {
                    return None;
                }
                not = not.or(Some(Why::Strange));
            }
            for r in i..i + of {
                self.told(r, state);
            }
            let rows = &mut self.readings[0].rows;
            if rows[i..i + of].iter().any(|r| r.pause) {
                not = Some(Why::Pause);
            }
            let r = &mut rows[i];
            r.strange = set.is_none();
            self.rows[2] += u32::from(r.strange && r.quality.is_some() && r.name.is_some());
            let since = r.since - if r.quality == Some(GOLD) { FLASHES } else { FADES };
            let find = set.map(|set| Find { set, first: r.first, since, number, just: !r.pause && self.dark.is_none_or(|d| d <= r.since), not });
            rows[i..i + of].iter_mut().for_each(|r| (r.done, r.found) = (true, set.is_some()));
            if find.is_some() {
                // they are found, however the looks are read
                let seen: Vec<Row> = rows[i..i + of].iter().filter(|r| r.quality.is_some()).cloned().collect();
                for w in &mut self.readings[1..] {
                    for r in seen.iter().flat_map(|r| w.same(r)).collect::<Vec<_>>() {
                        (w.rows[r].done, w.rows[r].found) = (true, true);
                    }
                }
                return find;
            }
        }
    }

    /// Whether a row can't be told any more: it is gone.
    fn over(&self, i: usize, upto: f64) -> bool {
        i < self.readings[0].mind || upto >= self.readings[0].rows[i].first + MIND
    }

    /// The longest set the rows from this one on are.
    fn is(&self, i: usize, upto: f64) -> Is {
        let rows = &self.readings[0].rows[i..];
        let rows = &rows[..rows.iter().take_while(|r| !r.done).count()];
        // one after the other: in the same look or the next, or it waited in line
        let run = 1 + rows.windows(2).take_while(|w| w[1].before <= w[0].first + NEXT || w[1].since < w[1].before).count();
        // more of them may come: no look since the last, or it waits in line
        let more = run == rows.len() && self.last.is_none_or(|l| l <= rows[run - 1].first + NEXT || self.full(l));
        let longest = self.here.sets.iter().map(|s| s.rows.len()).max().unwrap_or(0);
        for of in (1..=longest).rev().filter(|n| *n <= run || more) {
            let (mut fits, mut open) = (vec![], false);
            for (n, set) in self.here.sets.iter().enumerate().filter(|s| s.1.rows.len() == of) {
                let (mut lost, mut later) = (0, of > run);
                let fit = set.rows.iter().zip(&rows[..run]).enumerate().all(|(k, (w, r))| match r.name {
                    Some(name) => w.name == Some(name),
                    None => {
                        let over = self.over(i + k, upto);
                        lost += usize::from(over || w.name.is_none());
                        later |= !over;
                        r.quality.is_none_or(|q| q == w.quality)
                    }
                });
                // (one name of three and more may be missing, if no other set is like it)
                if fit && lost <= usize::from(of > 2) {
                    open |= later;
                    fits.push(n);
                }
            }
            if open {
                return Is::Open;
            }
            if let [one] = fits[..] {
                return Is::Set(one);
            }
        }
        // (a place still empty: its bar may show yet)
        if rows[0].quality.is_some() || self.over(i, upto) { Is::Nothing } else { Is::Open }
    }

    /// A find judged. `taken`: what was found in this turn before it, which the map can't say yet.
    fn weigh(&mut self, f: &Find, nth: u8, now: f64, state: &dyn Fn(usize) -> Marked, taken: &mut Vec<usize>) -> Said {
        let gives: std::sync::Arc<Gives> = self.here.things.gives.clone().unwrap_or_else(|| unreachable!("a set without a table"));
        let set = &self.here.sets[f.set];
        let sorts: Vec<(&Sort, &Vec<u32>)> = set.of.iter().map(|o| (&gives.sorts[usize::from(o.0)], &o.1)).collect();
        let mut said = Said { at: f.first, what: called(sorts[0].0), rows: set.rows.len(), number: f.number, window: window(sorts[0].0, f.since, f.first), keys: 0, near: vec![], why: Why::Nothing, mark: vec![] };
        said.keys = self.past.keys(said.window.0, said.window.1).count();
        if sorts.iter().all(|s| s.0.a_chest()) {
            said.why = Why::Chest;
            return said;
        }
        if let Some(why) = f.not {
            said.why = why;
            return said;
        }
        let team = now < self.team;
        let free = self.keyless >= KEYLESS && !self.button && !team;
        let here = &self.here;
        let stands = |t: usize, taken: &[usize]| !taken.contains(&t) && here.open(t, state(t), now);
        // what lies near enough to where it can have been taken, and the pots a mate may have broken
        let (mut doubt, mut unknown, mut pressed, mut along) = (vec![], false, false, false);
        let (mut span, mut alone) = ((f64::MAX, f64::MIN), false);
        for (s, things) in sorts {
            let (from, to) = window(s, f.since, f.first);
            let keys: Vec<f64> = self.past.keys(from, to).collect();
            if !s.itself {
                pressed |= !keys.is_empty();
                span = (span.0.min(from), span.1.max(to));
                said.keys = said.keys.max(keys.len());
            }
            let spots: Option<Vec<P2>> = keys.iter().map(|k| self.past.at(*k)).collect::<Option<Vec<_>>>().map(|s| s.concat());
            let way = if s.itself || keys.is_empty() && !self.button { self.past.way(from, to) } else { None };
            let by_way = s.itself || free && keys.is_empty();
            // (further back than is remembered: nobody knows either)
            unknown |= from < now - KEPT || if by_way { way.is_none() } else { spots.is_none() };
            let reach = if s.pot() && team { POT_NEAR } else { s.reach + ROOM };
            for &t in things {
                let t = t as usize;
                let p = here.place(t);
                let far = if by_way { way.as_ref().map(|w| off(w, p)) } else { spots.as_ref().and_then(|s| s.iter().map(|q| far(*q, p)).reduce(f64::min)) };
                if let Some(far) = far.filter(|d| *d <= reach) {
                    alone |= by_way;
                    said.near.push(Near { thing: t, id: here.things.all[t].id, far, open: stands(t, taken) });
                } else if team && s.pot() && far.is_some_and(|d| d <= POT_ABOUT) && stands(t, taken) {
                    doubt.push(t);
                }
                along |= !by_way && keys.is_empty() && way.as_ref().is_some_and(|w| off(w, p) <= reach) && stands(t, taken);
            }
        }
        if unknown {
            said.why = Why::Place;
            return said;
        }
        if (said.keys as u64) < u64::from(f.number) && f.number > 1 {
            said.why = Why::Count;
            return said;
        }
        self.button |= pressed;
        if along && !pressed && !team && self.past.watched(said.window.0, said.window.1) {
            self.keyless = self.keyless.saturating_add(1);
        }
        said.near.sort_by(|a, b| a.far.total_cmp(&b.far));
        if said.near.is_empty() {
            said.why = if set.keyed && !pressed { Why::NoKey } else { Why::Nothing };
            if f.just && set.of.iter().any(|o| gives.sorts[usize::from(o.0)].holder()) {
                self.odd.retain(|o| now - o <= ODD);
                self.odd.push(now);
                if self.odd.len() > 1 {
                    self.team = now + TEAM;
                }
            }
            return said;
        }
        // each needs the button pressed once for itself: else one of them was somebody else's, or a row was counted twice
        if !alone && nth == 0 && !self.past.each_pressed(span.0, span.1, f.number) {
            said.why = Why::Count;
            return said;
        }
        // told by name, and something near: the list is read well
        (self.witness, self.untold) = (Witness::List, 0);
        self.silent.clear();
        // another has marked one of them just before: that was this pickup. (Unless a find waits that can be that thing, too:
        // which of the two it was nobody knows)
        self.here.others.retain(|o| now - o.0 <= OTHERS);
        self.here.held.retain(|h| now < h.until);
        let open: Vec<Near> = said.near.iter().copied().filter(|n| n.open).collect();
        let waits = |t: usize| !open.is_empty() && self.here.held.iter().any(|h| h.things.contains(&t));
        if let Some(i) = said.near.iter().filter(|n| !waits(n.thing)).find_map(|n| self.here.others.iter().position(|o| o.1 == n.thing)) {
            let (at, thing, by) = self.here.others.remove(i);
            self.here.explained.retain(|e| e.1 != thing && now - e.0 <= OTHERS);
            self.here.explained.push((now, thing));
            said.why = Why::Before(by, now - at);
            return said;
        }
        if open.is_empty() {
            said.why = Why::Had;
            // marked, not due, and there again: it comes back sooner than the data says, or this was a gift
            let newest = said.near.iter().map(|n| state(n.thing)).filter(|m| m.back.is_some_and(f64::is_finite)).filter_map(|m| m.since).fold(f64::MIN, f64::max);
            if newest > f64::MIN && f.number == 1 {
                let again = &mut self.here.sets[f.set].again;
                again.push(((f.first - newest) * (1.0 - EARLY)).max(LEAST));
                again.sort_by(f64::total_cmp);
            }
            return said;
        }
        // what is marked, but only just, and not by the list: it can be this one still (whether anybody said so or not), unless
        // another find was that already
        let mine = |t: usize| taken.contains(&t) || self.here.mine.iter().any(|m| m.1 == t && now - m.0 <= OTHERS);
        let explained = |t: usize| self.here.explained.iter().any(|e| e.1 == t && now - e.0 <= OTHERS);
        let late = |t: usize| self.here.others.iter().any(|o| o.1 == t) || !explained(t) && state(t).since.is_some_and(|s| f.first - s <= SAME);
        doubt.extend(said.near.iter().filter(|n| !n.open && !mine(n.thing) && late(n.thing)).map(|n| n.thing));
        let mut held = std::mem::take(&mut self.here.held);
        let here = &self.here;
        let mut loose = vec![];
        let mut mark = |t: usize, (far, at): (f64, f64), said: &mut Said, taken: &mut Vec<usize>| {
            taken.push(t);
            if !here.open(t, state(t), now) {
                return;
            }
            if state(t).pin && here.sort(t).is_some_and(|s| !s.a_chest()) { said.mark.push(Mark { thing: t, id: here.things.all[t].id, at, far }) } else { loose.push(t) }
        };
        let beyond = |n: &Near| n.far - here.sort(n.thing).map_or(0.0, |s| s.reach);
        if let ([one], true) = (&open[..], doubt.is_empty()) {
            if beyond(one) > 0.0 && said.near.iter().any(|n| !n.open && beyond(n) <= NEARER) {
                said.why = Why::Further;
            } else {
                mark(one.thing, (one.far, f.first), &mut said, taken);
                said.why = if said.mark.is_empty() { Why::Loose } else { Why::One };
            }
        } else {
            let things: Vec<usize> = open.iter().map(|n| n.thing).chain(doubt).collect();
            let back = things.iter().map(|t| { let m = state(*t); m.back.filter(|_| m.pin).unwrap_or(SOONEST).min(here.short(*t)) }).fold(f64::INFINITY, f64::min);
            held.push(Held { at: f.first, things, until: f.first + (back * SHARE).min(HOLDS), near: said.near.iter().map(|n| (n.thing, n.far)).collect() });
            said.why = Why::Waits;
        }
        // as many finds as things they can be: all of those were taken. That may settle others in turn. (What another marks
        // meanwhile stays among them: it may be this find's or that one's. Only what the list itself found is taken off)
        loop {
            for h in &mut held {
                h.things.retain(|t| !taken.contains(t));
            }
            held.retain(|h| !h.things.is_empty());
            let Some((finds, things)) = settled(&held) else { break };
            let at = finds.iter().map(|i| held[*i].at).fold(f64::MAX, f64::min);
            if said.why == Why::Waits && open.iter().any(|n| things.contains(&n.thing)) {
                said.why = Why::All;
            }
            for t in things {
                // (each was taken at the find it was nearest at)
                let own = finds.iter().flat_map(|i| { let h = &held[*i]; h.near.iter().filter(|n| n.0 == t).map(|n| (n.1, h.at)) }).min_by(|a, b| a.0.total_cmp(&b.0));
                mark(t, own.unwrap_or((f64::INFINITY, at)), &mut said, taken);
            }
            let mut i = 0;
            held.retain(|_| { i += 1; !finds.contains(&(i - 1)) });
        }
        self.here.held = held;
        self.here.others.retain(|o| !taken.contains(&o.1));
        // (things without a pin are there again at once, as far as anyone knows)
        taken.retain(|t| !loose.contains(t));
        self.here.mine.retain(|m| now - m.0 <= OTHERS);
        self.here.mine.extend(said.mark.iter().map(|m| (now, m.thing)));
        said
    }

    /// Marked by another: the player's hand or shortcut, the game's tick, the prompt.
    pub fn marked_by_another(&mut self, at: f64, thing: usize, by: By) {
        // (the same pickup, marked here already)
        if self.here.mine.iter().any(|m| m.1 == thing && at - m.0 <= SAME) {
            return;
        }
        // (a find that waits and can be this thing may be it, or the next one that comes: `weigh`)
        self.here.others.retain(|o| o.1 != thing);
        self.here.others.push((at, thing, by));
    }

    /// A mark was taken back, whoever made it.
    pub fn undone(&mut self, _at: f64, thing: usize) {
        self.here.mine.retain(|m| m.1 != thing);
        self.here.others.retain(|o| o.1 != thing);
        self.here.explained.retain(|e| e.1 != thing);
    }

    /// The shortcut was pressed with the player at this place. True: out of habit, for a mark just made here; it is to mark
    /// nothing more.
    pub fn shortcut(&mut self, at: f64, place: P2) -> bool {
        self.here.mine.iter().any(|m| (at - m.0).abs() < HABIT && far(self.here.place(m.1), place) <= BESIDE)
    }

    pub fn witness(&self) -> Witness {
        if self.here.sets.is_empty() { Witness::Prompt("what things give isn't known") } else { self.witness }
    }

    /// How many rows were looked into since the last time, how many of them weren't told by name, and how many that were are
    /// of nothing on this map (what was fought for, a gift).
    pub fn rows(&mut self) -> [u32; 3] {
        std::mem::take(&mut self.rows)
    }

    /// Whether the list is still read, by a row looked into: one that wasn't told though it should have been counts against it.
    fn told(&mut self, i: usize, state: &dyn Fn(usize) -> Marked) {
        let r = &self.readings[0].rows[i];
        if r.quality.is_some() {
            self.rows[0] += 1;
            self.rows[1] += u32::from(r.name.is_none());
        }
        if r.name.is_some() {
            self.untold = 0;
        } else if self.witness == Witness::List && r.seen - r.first >= THERE && self.expected(r, state) {
            self.untold += 1;
            if self.untold >= UNTOLD {
                self.back("the list's names aren't told any more");
            }
        }
    }

    /// Whether a row came just when one of its colour should have: the button was pressed at an open thing that has one.
    fn expected(&self, r: &Row, state: &dyn Fn(usize) -> Marked) -> bool {
        let Some(gives) = &self.here.things.gives else { return false };
        self.here.sets.iter().filter(|s| s.rows.iter().any(|w| w.name.is_some() && Some(w.quality) == r.quality)).flat_map(|s| &s.of).any(|(sort, things)| {
            let s = &gives.sorts[usize::from(*sort)];
            let (from, to) = window(s, r.since - FADES, r.first);
            !s.itself && !s.a_chest() && self.past.keys(from, to).filter_map(|k| self.past.at(k)).flatten()
                .any(|p| things.iter().map(|t| *t as usize).any(|t| far(p, self.here.place(t)) <= s.reach && self.here.open(t, state(t), r.first)))
        })
    }

    /// The button pressed at open things and no row at all: something lies over the list, or its place is not where it was.
    fn unanswered(&mut self, now: f64, state: &dyn Fn(usize) -> Marked) {
        let Some(gives) = self.here.things.gives.clone() else { return };
        let ready = now - LATE;
        let keys: Vec<f64> = self.past.keys(self.asked.next_up(), ready).collect();
        self.asked = self.asked.max(ready);
        for k in keys {
            let Some([p, _]) = self.past.at(k) else { continue };
            let at = (0..self.here.things.all.len()).filter_map(|t| {
                let s = &gives.sorts[usize::from(self.here.things.all[t].sort)];
                let far = far(p, self.here.place(t));
                (far <= s.reach && !s.itself && !s.a_chest() && self.here.open(t, state(t), k)).then_some((far, t))
            }).min_by(|a, b| a.0.total_cmp(&b.0));
            if let Some((_, t)) = at {
                match self.tries.iter_mut().find(|x| x.0 == t) {
                    Some(x) => x.2 = k,
                    None => self.tries.push((t, k, k)),
                }
            }
        }
        for (t, first, last) in std::mem::take(&mut self.tries) {
            let s = &gives.sorts[usize::from(self.here.things.all[t].sort)];
            let (from, to) = (first + GATHERS + s.opens, last + GATHERS + s.opens + s.takes + TRIP + FADES);
            if now < to + LATE {
                self.tries.push((t, first, last));
                continue;
            }
            let looks: Vec<bool> = self.looks.iter().filter(|l| (from..=to).contains(&l.0)).map(|l| l.2).collect();
            if looks.contains(&true) {
                self.silent.clear();
            } else if looks.len() > 2 && !self.silent.contains(&t) {
                self.silent.push(t);
                if self.silent.len() >= SILENT {
                    self.back("no row came from three things taken");
                    return;
                }
            }
        }
    }

    /// Back to the prompt, until the next find told by name.
    fn back(&mut self, why: &'static str) {
        self.witness = Witness::Prompt(why);
        self.untold = 0;
        self.silent.clear();
        self.tries.clear();
    }
}

/// The first finds that share things, directly or through others, and those things, that are as many as the things.
fn settled(held: &[Held]) -> Option<(Vec<usize>, Vec<usize>)> {
    let mut seen = vec![false; held.len()];
    for i in 0..held.len() {
        if seen[i] {
            continue;
        }
        let (mut finds, mut things) = (vec![i], held[i].things.clone());
        seen[i] = true;
        while let Some(j) = (0..held.len()).find(|j| !seen[*j] && held[*j].things.iter().any(|t| things.contains(t))) {
            seen[j] = true;
            finds.push(j);
            for t in &held[j].things {
                if !things.contains(t) {
                    things.push(*t);
                }
            }
        }
        if finds.len() >= things.len() {
            return Some((finds, things));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::walks::{AMBER, BERRY, CHEST, DIG, Dice, EGG, JAR, LEAF, LIKE_CHEST, POT, Play, SHELL, STUMP};

    /// What was said of each find.
    fn whys(said: &[Said]) -> Vec<Why> {
        said.iter().map(|s| s.why).collect()
    }

    // The cases of the design (K), one small world each.

    #[test]
    fn two_things_within_a_second_are_each_marked() {
        let mut p = Play::new(&[(LEAF, 10.0, 0.0), (BERRY, 12.0, 0.0)]);
        p.takes(5.0, 0);
        p.takes(5.6, 1);
        assert_eq!(whys(&p.run(12.0)), [Why::One, Why::One]);
        assert_eq!(p.marked(), [0, 1]);
    }

    #[test]
    fn two_alike_side_by_side_wait_until_both_are_taken() {
        for sort in [LEAF, STUMP, DIG] {
            let mut p = Play::new(&[(sort, 10.0, 0.0), (sort, 13.0, 0.0)]);
            p.takes(5.0, 0);
            p.then(12.0, |_, marks| assert!(marks.iter().all(|m| m.since.is_none()), "one of two"));
            p.takes(13.0, 1);
            let said = p.run(22.0);
            assert_eq!(whys(&said), [Why::Waits, Why::All]);
            // (each with the time of its own find, and how far off it was then)
            let own: Vec<_> = said[1].mark.iter().map(|m| (m.thing, m.at)).collect();
            assert!(own.len() == 2 && own.contains(&(0, said[0].at)) && own.contains(&(1, said[1].at)), "{own:?}");
            assert!(said[1].mark.iter().all(|m| m.far < 3.0));
            assert_eq!(p.marked(), [0, 1]);
        }
    }

    #[test]
    fn a_find_waits_only_so_long() {
        // three quarters of the time until one of the two may be back, ten minutes at most: the next find may be the same again
        for (sort, waits) in [(LEAF, 225.0), (STUMP, 600.0)] {
            for (later, last) in [(waits - 5.0, Why::All), (waits + 5.0, Why::Waits)] {
                let mut p = Play::new(&[(sort, 10.0, 0.0), (sort, 13.0, 0.0)]);
                p.takes(5.0, 0);
                p.takes(5.0 + later, 1);
                assert_eq!(whys(&p.run(15.0 + later)), [Why::Waits, last], "{sort} after {later} s");
            }
        }
    }

    #[test]
    fn a_pot_broken_from_8_m_away() {
        let mut p = Play::new(&[(POT, 10.0, 0.0), (JAR, 14.0, 0.0)]);
        p.goes(5.0, 2.0, 0.0);
        p.gives(5.9, 0);
        assert_eq!(whys(&p.run(12.0)), [Why::One]);
        assert_eq!(p.marked(), [0]);
    }

    #[test]
    fn two_pots_broken_by_one_blow_are_left_alone() {
        // (the game adds them up into one set of rows: it fits both)
        let mut p = Play::new(&[(POT, 10.0, 0.0), (POT, 12.0, 0.0)]);
        p.goes(5.0, 9.0, 0.0);
        p.gives(5.9, 0);
        p.gives(5.95, 1);
        assert_eq!(whys(&p.run(12.0)), [Why::Waits]);
        assert!(p.marked().is_empty());
    }

    #[test]
    fn a_fights_loot_beside_a_plant() {
        // the plant's own item among others: without the button, and with it
        for pressed in [false, true] {
            let mut p = Play::new(&[(LEAF, 10.0, 0.0)]);
            p.goes(5.0, 10.0, 0.0);
            p.loot(5.8, &[430, 301, 230]);
            if pressed {
                p.keys.push(5.5);
            }
            let said = p.run(12.0);
            assert!(p.marked().is_empty(), "{said:?}");
        }
    }

    #[test]
    fn a_row_that_comes_after_running_15_m_on() {
        let mut p = Play::new(&[(LEAF, 10.0, 0.0), (LEAF, 25.0, 0.0)]);
        p.takes(5.0, 0);
        p.goes(6.2, 25.0, 0.0);
        p.drops[0].at = 5.95;
        assert_eq!(whys(&p.run(12.0)), [Why::One]);
        assert_eq!(p.marked(), [0]);
    }

    #[test]
    fn rows_held_back_by_a_panel() {
        // a panel opens right after the pickup and stays longer than any row
        let mut p = Play::new(&[(STUMP, 10.0, 0.0), (LEAF, 11.0, 0.0)]);
        p.takes(5.0, 0);
        p.hidden = vec![(5.4, 11.0)];
        assert_eq!(whys(&p.run(18.0)), [Why::One]);
        assert_eq!(p.marked(), [0]);
        // one that is gone sooner: what is new right after it isn't judged
        let mut p = Play::new(&[(LEAF, 10.0, 0.0), (BERRY, 10.0, 1.0)]);
        p.takes(5.0, 0);
        p.takes(5.6, 1);
        p.hidden = vec![(6.0, 7.0)];
        let said = p.run(14.0);
        assert!(!said.iter().any(|s| s.why == Why::One && p.marks[s.near[0].thing].since.is_none()), "{said:?}");
    }

    /// Rows from when to when, each with its quality, the label it is told as (0: never) and where its number begins (0: not
    /// known): looked at every 0.17 s beside two leaf plants 3 m apart, the button pressed at 5.3 s.
    fn listed(rows: &[(f64, f64, u8, u16, u16)], off: &[i32]) -> Vec<Said> {
        listed_at(0.17, 5.3, rows, off)
    }

    /// The same with another time from look to look and of the button.
    fn listed_at(pace: f64, key: f64, rows: &[(f64, f64, u8, u16, u16)], off: &[i32]) -> Vec<Said> {
        let mut p = Play::new(&[(LEAF, 0.0, 0.0), (LEAF, 3.0, 0.0)]);
        let mut said = vec![];
        for n in 0..(10.2 / pace) as u32 {
            let t = 4.0 + pace * f64::from(n);
            p.loot.place(t, Some((1.0, 0.0)));
            if (key..key + pace).contains(&t) {
                p.loot.key(key);
            }
            let there = rows.iter().filter(|r| r.0 <= t && t < r.1).enumerate().map(|(place, r)| Seen {
                bar: Bar { place: PLACES.iter().position(|p| (p - 1544.0 - 136.0 * place as f64).abs() < 9.0).unwrap() as u8, quality: r.2 },
                name: Some(r.3).filter(|l| *l > 0 && t > r.0 + 0.4),
                number: Some(1).filter(|_| r.3 > 0 && t > r.0 + 0.4),
                wide: Some(r.4).filter(|w| *w > 0).map(|w| (i32::from(w) + off[n as usize % off.len()]) as u16),
            }).collect();
            p.loot.look(&Look { at: t, rows: there });
            said.extend(p.loot.judge(t, &|i| p.marks[i]));
        }
        said
    }

    #[test]
    fn a_row_never_told_and_the_next_one_in_its_place() {
        // other loot stands above the leaf, and both have the same colour
        for (other, leaf) in [(0, 0), (500, 600), (500, 0), (600, 600)] {
            let said = listed(&[(4.6, 7.1, 3, 0, other), (5.5, 8.4, 3, 301, leaf)], &[0]);
            assert!(whys(&said) == [Why::Waits] && (5.5..5.7).contains(&said[0].at), "{other} {leaf}: {said:?}");
        }
    }

    #[test]
    fn a_row_two_readings_have_in_two_places_is_one() {
        // other loot, never told, and the leaf that slides into its place: whichever row the leaf's name is first taken for,
        // one leaf was picked up, and not both of those near
        for rows in [[(4.62, 6.13, 3, 0, 0), (5.46, 7.93, 3, 301, 0)], [(4.64, 6.3, 3, 0, 0), (5.5, 8.5, 3, 301, 0)], [(4.61, 7.19, 3, 0, 0), (6.41, 8.82, 3, 301, 0)]] {
            let said = listed(&rows, &[0]);
            assert!(said.iter().filter(|s| s.why != Why::Strange).count() == 1 && said.iter().all(|s| s.mark.is_empty()), "{rows:?}: {said:?}");
        }
    }

    #[test]
    fn four_alike_are_told_apart_by_how_long_a_row_stands() {
        // one of them never told: the other three, though each stands where the one before it stood
        for rows in [[(4.69, 6.78, 3, 301, 500), (6.12, 8.84, 3, 301, 500), (7.64, 10.09, 3, 0, 500), (9.4, 12.25, 3, 301, 500)],
            [(4.63, 6.95, 3, 301, 500), (5.78, 8.62, 3, 0, 0), (7.51, 9.71, 3, 301, 500), (9.22, 12.25, 3, 301, 500)]] {
            let said = listed(&rows, &[0]);
            assert_eq!(said.iter().filter(|s| s.why != Why::Strange).count(), 3, "{rows:?}: {said:?}");
        }
    }

    #[test]
    fn a_row_too_old_and_those_below_it() {
        // the first one's place is the second one's just when nobody can say it was the first one still
        for wide in [[0, 0, 0], [500, 560, 600], [500, 500, 600]] {
            let said = listed(&[(4.6, 7.55, 3, 0, wide[0]), (5.4, 8.3, 3, 0, wide[1]), (5.6, 8.5, 3, 301, wide[2])], &[0]);
            assert_eq!(whys(&said).iter().filter(|w| **w == Why::Waits).count(), said.len(), "{wide:?}: {said:?}");
            assert!(said.len() <= 1, "{wide:?}: {said:?}");
        }
    }

    #[test]
    fn where_a_number_begins_tells_two_rows_apart() {
        // its name is told only once it has slid into the other one's place, too soon after for the untold looks to say so
        let late = |wide: [u16; 2]| listed(&[(4.6, 5.9, 3, 0, wide[0]), (5.5, 8.4, 3, 301, wide[1])], &[0]);
        assert!((5.5..5.7).contains(&late([500, 600])[0].at));
        // and it is the same row for all that it is read a little off
        let said = listed(&[(5.5, 8.4, 3, 301, 600)], &[0, 3, -3, 2, -2]);
        assert_eq!(whys(&said), [Why::Waits], "{said:?}");
    }

    #[test]
    fn a_row_gone_before_the_next_one_comes() {
        // never seen together. The later one's name after so many looks that couldn't tell any says that it is another row
        let said = listed_at(0.17, 6.2, &[(4.6, 6.2, 3, 0, 0), (6.6, 9.4, 3, 301, 0)], &[0]);
        assert!(whys(&said) == [Why::Waits] && (6.6..6.8).contains(&said[0].at), "{said:?}");
        // and with too few such looks where its number begins does
        let said = listed_at(0.5, 6.0, &[(4.6, 6.1, 3, 0, 500), (6.55, 9.4, 3, 301, 600)], &[0]);
        assert!(whys(&said) == [Why::Waits] && (6.5..7.1).contains(&said[0].at), "{said:?}");
        // both told, and alike: the first one would stand too long
        let said = listed_at(0.17, 7.4, &[(4.6, 7.5, 3, 301, 0), (7.85, 10.7, 3, 301, 0)], &[0]);
        assert!(said.len() == 2 && (7.8..7.95).contains(&said[1].at), "{said:?}");
    }

    #[test]
    fn a_name_told_wrongly_once() {
        // in any one look: another plant's name, of the same colour
        for wrong in 0..16 {
            let mut p = Play::new(&[(LEAF, 0.0, 0.0), (LEAF, 3.0, 0.0), (BERRY, 5.0, 0.0)]);
            let mut said = vec![];
            for n in 0..60u32 {
                let t = 4.0 + 0.17 * f64::from(n);
                p.loot.place(t, Some((1.0, 0.0)));
                p.loot.key(t - 0.05);
                let mut rows = vec![];
                if (18..35).contains(&n) {
                    let name = Some(if n == 18 + wrong { 302 } else { 301 }).filter(|_| n > 20);
                    rows = vec![Seen { bar: Bar { place: 0, quality: 3 }, name, number: name.map(|_| 1), wide: None }];
                }
                let bars: Vec<Bar> = rows.iter().map(|r| r.bar).collect();
                p.loot.look(&Look { at: t, rows });
                // (told already, and now differently: it is read once more, though nothing else in the list changes)
                assert!(n != 18 + wrong || p.loot.to_read(&bars), "{wrong}");
                said.extend(p.loot.judge(t, &|i| p.marks[i]));
            }
            assert!(said.len() == 1 && said[0].what == "plant 0" && said[0].why == Why::Waits, "{wrong}: {said:?}");
        }
    }

    #[test]
    fn a_game_that_stands_still_for_a_moment() {
        // its rows stand longer than any row does. One plant of two was taken, and the button is pressed on and on
        for pictures in [true, false] {
            for long in [0.5, 0.8, 1.5, 2.5, 3.5, 5.0] {
                for n in 0..30 {
                    let from = 5.3 + 0.1 * f64::from(n);
                    let mut p = Play::new(&[(LEAF, 0.0, 0.0), (LEAF, 3.0, 0.0)]);
                    p.dice = Dice(n as u64 + 1);
                    p.takes(5.0, 0);
                    p.goes(9.0, 0.5, 0.0);
                    p.still = vec![(from, long)];
                    p.frames = pictures;
                    p.mash = (0..30).map(|n| 5.0 + 0.125 * f64::from(n)).collect();
                    let said = p.run(20.0);
                    assert!(p.marked().is_empty(), "still from {from:.1} for {long}, pictures {pictures}: {said:?}");
                    assert!(!pictures || said.len() <= 1, "still from {from:.1} for {long}: {said:?}");
                }
            }
        }
    }

    #[test]
    fn three_of_four_and_a_moments_standstill() {
        let mut wrong = vec![];
        for n in 0..400 {
            let mut d = Dice(n);
            let mut p = Play::new(&[(LEAF, 0.0, 0.0), (LEAF, 2.0, 0.0), (LEAF, 0.0, 2.0), (LEAF, 2.0, 2.0)]);
            let mut t = 5.0;
            for thing in 0..3 {
                p.takes(t, thing);
                t += d.from(0.6, 1.4);
            }
            p.still = vec![(d.from(6.0, 9.5), d.from(0.3, 2.0))];
            p.mash = (0..64).map(|n| 5.0 + 0.125 * f64::from(n)).collect();
            p.dice = d;
            let said = p.run(18.0);
            if !p.marked().is_empty() {
                wrong.push(format!("{n}, still from {:?}: {:?}", p.still, said.iter().map(|s| (s.at, s.why)).collect::<Vec<_>>()));
            }
        }
        // (a few are left: it stood still just while the rows slid up, so for all that time there was no row to see)
        assert!(wrong.len() <= 12, "{} of 400: {}", wrong.len(), wrong.join("\n"));
    }

    #[test]
    fn no_looks_for_a_second() {
        // the row there before is as old as rows get when it is looked at again: the same one or the next, nobody knows
        let mut p = Play::new(&[(LEAF, 0.0, 0.0), (LEAF, 3.0, 0.0)]);
        let mut said = vec![];
        for n in 0..60u32 {
            let t = 4.0 + 0.17 * f64::from(n);
            p.loot.place(t, Some((1.0, 0.0)));
            p.loot.key(t - 0.05);
            if (12..19).contains(&n) || n > 25 {
                let rows = vec![Seen { bar: Bar { place: 0, quality: 3 }, name: Some(301).filter(|_| n > 14), number: Some(1).filter(|_| n > 14), wide: None }];
                p.loot.look(&Look { at: t, rows: if n < 32 { rows } else { vec![] } });
            } else if n < 12 {
                p.loot.look(&Look { at: t, rows: vec![] });
            }
            said.extend(p.loot.judge(t, &|i| p.marks[i]));
        }
        assert_eq!(whys(&said), [Why::Waits, Why::Pause], "{said:?}");
    }

    #[test]
    fn stumps_after_panels_are_no_mates() {
        // rows held back by a panel: nobody knows when they came, so they say nothing about a team-mate, and a pot 10 m off
        // still counts
        let mut p = Play::new(&[(STUMP, 60.0, 0.0), (STUMP, 90.0, 0.0), (POT, 10.0, 0.0)]);
        p.gives(5.0, 0);
        p.gives(25.0, 1);
        p.hidden = vec![(4.0, 12.0), (24.0, 33.0)];
        p.gives(60.0, 2);
        let said = p.run(70.0);
        assert_eq!(whys(&said), [Why::NoKey, Why::NoKey, Why::One], "{said:?}");
        // another window for a while, and the row stands when the player is back: what was taken meanwhile isn't known
        let mut p = Play::new(&[(LEAF, 0.0, 0.0), (LEAF, 3.0, 0.0)]);
        p.takes(5.0, 0);
        p.away = vec![(4.0, 6.5)];
        let said = p.run(12.0);
        assert!(p.marked().is_empty(), "{said:?}");
    }

    #[test]
    fn two_rows_at_a_time_under_a_card() {
        let mut p = Play::new(&[(STUMP, 10.0, 0.0), (DIG, 14.0, 0.0), (LEAF, 18.0, 0.0)]);
        p.cards = vec![(1.0, 1)];
        p.takes(5.0, 0);
        p.takes(8.0, 1);
        p.takes(12.0, 2);
        assert_eq!(whys(&p.run(30.0)), [Why::One; 3]);
        assert_eq!(p.marked(), [0, 1, 2]);
    }

    #[test]
    fn a_list_pushed_down_and_back() {
        let mut p = Play::new(&[(STUMP, 10.0, 0.0), (SHELL, 14.0, 0.0)]);
        p.cards = vec![(7.2, 1), (8.6, 0)];
        p.takes(5.0, 0);
        p.takes(12.0, 1);
        let said = p.run(24.0);
        assert_eq!(whys(&said), [Why::One; 2], "{said:?}");
        assert_eq!(p.marked(), [0, 1]);
    }

    #[test]
    fn marked_by_hand_before() {
        let two = [(LEAF, 10.0, 0.0), (LEAF, 12.0, 0.0)];
        // within two minutes: the find is that mark's
        let mut p = Play::new(&two);
        p.then(5.05, |loot, marks| {
            marks[0].since = Some(5.05);
            loot.marked_by_another(5.05, 0, By::Hand);
        });
        p.takes(5.0, 0);
        let said = p.run(12.0);
        assert!(matches!(said[..], [Said { why: Why::Before(By::Hand, _), .. }]), "{said:?}");
        assert_eq!(p.marked(), [0]);
        // long before: that one isn't there, so it was the other
        let mut p = Play::new(&two);
        p.then(5.0, |loot, marks| {
            marks[0].since = Some(5.0);
            loot.marked_by_another(5.0, 0, By::Hand);
        });
        p.takes(140.0, 1);
        assert_eq!(whys(&p.run(150.0)), [Why::One]);
        assert_eq!(p.marked(), [0, 1]);
    }

    /// What the player, the tick or the prompt marks rightly brings no wrong mark beside it.
    #[test]
    fn a_true_mark_among_three_alike() {
        // the middle one and the left one are taken, then the middle one is marked by hand
        let mut p = Play::new(&[(STUMP, -5.0, 0.0), (STUMP, 0.0, 0.0), (STUMP, 5.0, 0.0), (BERRY, 300.0, 0.0)]);
        p.takes(5.0, 0);
        p.goes(12.0, 1.5, 0.0);
        p.goes(12.5, 1.5, 0.0);
        p.keys.push(12.2);
        p.gives(12.3, 1);
        p.then(20.0, |loot, marks| {
            marks[1].since = Some(20.0);
            loot.marked_by_another(20.0, 1, By::Hand);
        });
        p.takes(90.0, 3);
        let said = p.run(100.0);
        assert_eq!(p.marked(), [1, 3], "{said:?}");
        // it is ticked before its rows come
        let mut p = Play::new(&[(STUMP, -5.5, 0.0), (STUMP, 0.0, 0.0), (STUMP, 2.5, 0.0)]);
        p.takes(5.0, 0);
        p.goes(12.0, 1.0, 0.0);
        p.goes(12.5, 1.0, 0.0);
        p.keys.push(12.2);
        p.gives(12.3, 1);
        p.then(12.8, |loot, marks| {
            marks[1].since = Some(12.8);
            loot.marked_by_another(12.8, 1, By::Tick);
        });
        // and the third one, too, some time later: now it is all three
        p.takes(60.0, 2);
        p.then(59.0, |_, marks| assert!(marks[0].since.is_none() && marks[2].since.is_none()));
        let said = p.run(70.0);
        assert_eq!(p.marked(), [0, 1, 2], "{said:?}");
        assert_eq!(said[2].mark.len(), 2, "{said:?}");
        // or the player marks it a while before they take it
        let mut p = Play::new(&[(STUMP, -5.5, 0.0), (STUMP, 0.0, 0.0), (STUMP, 2.5, 0.0)]);
        p.takes(5.0, 0);
        p.then(12.0, |loot, marks| {
            marks[1].since = Some(12.0);
            loot.marked_by_another(12.0, 1, By::Hand);
        });
        p.goes(44.0, 1.0, 0.0);
        p.keys.push(45.0);
        p.gives(45.1, 1);
        let said = p.run(55.0);
        assert_eq!(p.marked(), [1], "{said:?}");
    }

    #[test]
    fn the_second_of_two_alike_whose_prompt_was_missed() {
        // the first one's mark by another belongs to its own row: the next row can only be the second one's, however soon it comes
        for sort in [LEAF, STUMP, POT] {
            for by in [By::Prompt, By::Shortcut] {
                for later in [3.0, 5.0, 10.0, 18.0, 25.0] {
                    let mut p = Play::new(&[(sort, 10.0, 0.0), (sort, 13.0, 0.0)]);
                    p.takes(5.0, 0);
                    p.then(5.5, move |loot, marks| {
                        marks[0].since = Some(5.5);
                        loot.marked_by_another(5.5, 0, by);
                    });
                    p.takes(5.0 + later, 1);
                    let said = p.run(20.0 + later);
                    assert!(matches!(whys(&said)[..], [Why::Before(b, _), Why::One] if b == by), "{sort} {later}: {said:?}");
                    assert_eq!(p.marked(), [0, 1]);
                }
            }
        }
    }

    #[test]
    fn a_mark_taken_back_after_its_row() {
        // marked by another, its row came, and then the player takes the mark back: of the two that stand either can be next
        let mut p = Play::new(&[(LEAF, 10.0, 0.0), (LEAF, 13.0, 0.0)]);
        p.takes(5.0, 0);
        p.then(5.5, |loot, marks| {
            marks[0].since = Some(5.5);
            loot.marked_by_another(5.5, 0, By::Prompt);
        });
        p.then(8.0, |loot, marks| {
            marks[0].since = None;
            loot.undone(8.0, 0);
        });
        // (and marks it on the site again, of which the rules hear nothing)
        p.then(9.0, |_, marks| marks[0].since = Some(9.0));
        p.takes(12.0, 1);
        let said = p.run(25.0);
        assert!(matches!(whys(&said)[..], [Why::Before(..), Why::Waits]), "{said:?}");
        assert_eq!(p.marked(), [0]);
    }

    #[test]
    fn marked_here_and_ticked_later() {
        // the tick is of the same pickup, so the next find is another's: the one beside it
        let mut p = Play::new(&[(LEAF, 10.0, 0.0), (LEAF, 17.0, 0.0)]);
        p.goes(4.0, 9.0, 0.0);
        p.goes(5.5, 9.0, 0.0);
        p.keys.push(5.0);
        p.gives(5.1, 0);
        p.then(9.0, |loot, _| loot.marked_by_another(9.0, 0, By::Tick));
        p.goes(11.0, 15.5, 0.0);
        p.goes(12.5, 15.5, 0.0);
        p.keys.push(12.0);
        p.gives(12.1, 1);
        assert_eq!(whys(&p.run(20.0)), [Why::One; 2]);
        assert_eq!(p.marked(), [0, 1]);
    }

    #[test]
    fn a_mark_nobody_told_of() {
        // one of two is taken and waits. It is marked on the site, with the player here or in another world: the other one stays
        for scene in [false, true] {
            let mut p = Play::new(&[(STUMP, 0.0, 0.0), (STUMP, 4.0, 0.0), (BERRY, 200.0, 0.0)]);
            p.takes(5.0, 0);
            let (one, other) = (p.things.clone(), Play::new(&[(LEAF, 0.0, 0.0)]).things);
            if scene {
                p.then(15.0, move |loot, _| loot.scene(3003, &other, &|i| Some(i as u16)));
                p.then(25.0, move |loot, _| loot.scene(3000, &one, &|i| Some(i as u16)));
            }
            p.then(20.0, |_, marks| marks[0].since = Some(20.0));
            p.takes(90.0, 2);
            let said = p.run(100.0);
            assert_eq!(p.marked(), [0, 2], "{said:?}");
        }
        // marked before its rows are there: they say nothing of the one beside it
        let mut p = Play::new(&[(STUMP, 0.0, 0.0), (STUMP, 4.0, 0.0)]);
        p.takes(5.0, 0);
        p.then(5.5, |_, marks| marks[0].since = Some(5.5));
        let said = p.run(15.0);
        assert_eq!((whys(&said), p.marked()), (vec![Why::Waits], vec![0]), "{said:?}");
        // and once the other one is taken too, that one is marked, and the first not again
        let mut p = Play::new(&[(STUMP, 0.0, 0.0), (STUMP, 4.0, 0.0)]);
        p.takes(5.0, 0);
        p.then(20.0, |_, marks| marks[0].since = Some(20.0));
        p.takes(60.0, 1);
        let said = p.run(70.0);
        assert_eq!(said.last().unwrap().mark.iter().map(|m| m.thing).collect::<Vec<_>>(), [1], "{said:?}");
        // told of, and taken back: it is as if it had never been marked
        let mut p = Play::new(&[(STUMP, 0.0, 0.0), (STUMP, 4.0, 0.0), (BERRY, 200.0, 0.0)]);
        p.then(4.0, |loot, marks| {
            marks[0].since = Some(4.0);
            loot.marked_by_another(4.0, 0, By::Prompt);
        });
        p.then(4.5, |loot, marks| {
            marks[0].since = None;
            loot.undone(4.5, 0);
        });
        p.takes(5.0, 0);
        p.then(20.0, |_, marks| marks[0].since = Some(20.0));
        p.takes(90.0, 2);
        let said = p.run(100.0);
        assert_eq!(p.marked(), [0, 2], "{said:?}");
    }

    #[test]
    fn the_prompt_and_the_loot_of_one_pickup() {
        // the prompt first, or the loot first: one mark, and the neighbour like it stays
        let mut p = Play::new(&[(LEAF, 10.0, 0.0), (LEAF, 12.0, 0.0), (BERRY, 30.0, 0.0), (BERRY, 40.0, 0.0)]);
        p.takes(5.0, 0);
        p.then(5.1, |loot, marks| {
            marks[0].since = Some(5.1);
            loot.marked_by_another(5.1, 0, By::Prompt);
        });
        p.takes(12.0, 2);
        p.then(14.0, |loot, _| loot.marked_by_another(14.0, 2, By::Tick));
        p.takes(18.0, 3);
        let said = p.run(25.0);
        assert!(matches!(whys(&said)[..], [Why::Before(By::Prompt, _), Why::One, Why::One]), "{said:?}");
        assert_eq!(p.marked(), [0, 2, 3]);
    }

    #[test]
    fn another_players_pickup_marks_nothing() {
        let mut p = Play::new(&[(LEAF, 10.0, 0.0), (STUMP, 11.0, 0.0)]);
        p.goes(5.0, 10.0, 0.0);
        p.gives(6.0, 0);
        p.gives(10.0, 1);
        assert_eq!(whys(&p.run(20.0)), [Why::NoKey; 2]);
        assert!(p.marked().is_empty());
    }

    #[test]
    fn a_gift_right_after_a_pickup() {
        // the plant's own item once more, but the button was pressed for one alone
        let mut p = Play::new(&[(LEAF, 10.0, 0.0), (LEAF, 13.0, 0.0)]);
        p.takes(5.0, 0);
        p.loot(5.5, &[301]);
        assert_eq!(whys(&p.run(12.0)), [Why::Waits, Why::Count]);
        assert!(p.marked().is_empty());
        // and pressed long before it says nothing
        let mut p = Play::new(&[(LEAF, 10.0, 0.0)]);
        p.goes(1.0, 10.0, 0.0);
        p.keys.push(3.5);
        p.loot(6.0, &[301]);
        assert_eq!(whys(&p.run(12.0)), [Why::NoKey]);
    }

    #[test]
    fn a_twin_on_the_other_map_at_a_caves_mouth() {
        // (both maps' things are one list: the one inside is as near as the one above it)
        let mut p = Play::new(&[(DIG, 10.0, 0.0), (DIG, 10.5, 0.5)]);
        p.takes(5.0, 1);
        assert_eq!(whys(&p.run(14.0)), [Why::Waits]);
        assert!(p.marked().is_empty());
    }

    #[test]
    fn a_chest_marks_nothing() {
        let mut p = Play::new(&[(CHEST, 10.0, 0.0), (LIKE_CHEST, 12.0, 0.0), (LEAF, 40.0, 0.0)]);
        p.takes(5.0, 0);
        // the stump beside it gives the same: it waits, also when the game's tick says that it was the chest (or that the next
        // one is), until the stump is taken too
        p.then(9.0, |loot, marks| {
            marks[0].since = Some(9.0);
            loot.marked_by_another(9.0, 0, By::Tick);
        });
        p.takes(12.0, 1);
        let said = p.run(20.0);
        assert_eq!(whys(&said), [Why::Waits, Why::All]);
        assert_eq!(said[1].mark.iter().map(|m| m.thing).collect::<Vec<_>>(), [1]);
        assert_eq!(p.marked(), [0, 1]);
        // and alone it is known as one
        let mut p = Play::new(&[(CHEST, 10.0, 0.0)]);
        p.takes(5.0, 0);
        assert_eq!(whys(&p.run(12.0)), [Why::Chest]);
        assert!(p.marked().is_empty());
    }

    #[test]
    fn two_looks_a_second() {
        let mut p = Play::new(&[(LEAF, 10.0, 0.0), (STUMP, 14.0, 0.0), (BERRY, 20.0, 0.0), (BERRY, 22.0, 0.0)]);
        p.looks = (0.47, 0.47);
        p.takes(5.0, 0);
        p.takes(10.0, 1);
        p.takes(16.0, 2);
        p.takes(20.0, 3);
        let said = p.run(30.0);
        assert_eq!(p.marked(), [0, 1, 2, 3], "{said:?}");
    }

    #[test]
    fn one_taken_before_but_not_marked_stands() {
        // the player knows it is gone, the map doesn't: the one beside it stays open rather than a guess
        let mut p = Play::new(&[(LEAF, 10.0, 0.0), (LEAF, 12.0, 0.0)]);
        p.takes(5.0, 1);
        assert_eq!(whys(&p.run(12.0)), [Why::Waits]);
        assert!(p.marked().is_empty());
    }

    // The further ones.

    #[test]
    fn five_finds_in_three_seconds_with_a_full_list() {
        let mut p = Play::new(&[(STUMP, 10.0, 0.0), (LEAF, 11.0, 0.0), (SHELL, 12.0, 0.0), (BERRY, 13.0, 0.0), (EGG, 14.0, 0.0)]);
        for (n, at) in [5.0, 5.7, 6.4, 7.1, 7.8].into_iter().enumerate() {
            p.takes(at, n);
        }
        let said = p.run(30.0);
        assert_eq!(whys(&said), [Why::One; 5], "{said:?}");
        assert_eq!(p.marked(), [0, 1, 2, 3, 4]);
    }

    #[test]
    fn one_bar_not_told_and_two() {
        for (never, marked) in [(&[401][..], true), (&[401, 303][..], false)] {
            let mut p = Play::new(&[(STUMP, 10.0, 0.0)]);
            p.never = never.to_vec();
            p.takes(5.0, 0);
            let said = p.run(14.0);
            assert_eq!(!p.marked().is_empty(), marked, "{said:?}");
        }
    }

    #[test]
    fn the_place_isnt_known() {
        // while the button was pressed: longer than the player's way can be guessed
        let mut p = Play::new(&[(LEAF, 10.0, 0.0)]);
        p.takes(5.0, 0);
        p.off = vec![(0.0, Some((0.0, 0.0))), (3.5, None), (7.0, Some((0.0, 0.0)))];
        assert_eq!(whys(&p.run(12.0)), [Why::Place]);
        // for less than a second on either side, standing about: both places count
        let mut p = Play::new(&[(LEAF, 10.0, 0.0)]);
        p.goes(4.0, 10.0, 1.0);
        p.takes(5.0, 0);
        p.off = vec![(0.0, Some((0.0, 0.0))), (4.3, None), (5.5, Some((0.0, 0.0)))];
        assert_eq!(whys(&p.run(12.0)), [Why::One]);
    }

    #[test]
    fn two_maps_with_a_find_waiting_on_one() {
        let mut p = Play::new(&[(LEAF, 10.0, 0.0), (LEAF, 12.0, 0.0)]);
        // (the other island, by its own metres: the same place there is another)
        let other = Play::new(&[(LEAF, 10.0, 0.0), (STUMP, 10.0, 1.0)]).things;
        let one = p.things.clone();
        p.takes(5.0, 0);
        p.then(9.0, move |loot, _| loot.scene(3003, &other, &|i| Some(i as u16)));
        p.goes(9.5, 10.0, 0.0);
        p.keys.push(10.0);
        p.gives(10.1, 0);
        p.then(14.0, move |loot, _| loot.scene(3000, &one, &|i| Some(i as u16)));
        p.then(14.0, |_, marks| marks[0].since = None);
        p.takes(16.0, 1);
        let said = p.run(24.0);
        assert_eq!(whys(&said), [Why::Waits, Why::One, Why::All], "{said:?}");
    }

    #[test]
    fn another_scene_right_after() {
        // the rows come when the player is on the other island already, where one like it stands at just those metres
        let mut p = Play::new(&[(LEAF, 10.0, 0.0)]);
        let other = Play::new(&[(LEAF, 10.0, 0.0), (STUMP, 90.0, 0.0)]).things;
        p.takes(5.0, 0);
        p.drops[0].at = 5.7;
        p.then(5.15, move |loot, _| loot.scene(3003, &other, &|i| Some(i as u16)));
        assert_eq!(whys(&p.run(12.0)), [Why::NoKey]);
        assert!(p.marked().is_empty());
    }

    #[test]
    fn one_plant_taken_twice_while_the_other_stands() {
        // back after a minute, or nobody knows when: the two finds are no two plants
        for back in [Some(60.0), None] {
            let mut p = Play::new(&[(LEAF, 0.0, 0.0), (LEAF, 4.0, 0.0)]);
            p.marks.iter_mut().for_each(|m| m.back = back);
            p.takes(5.0, 0);
            p.takes(400.0, 0);
            assert_eq!(whys(&p.run(420.0)), [Why::Waits; 2]);
            assert!(p.marked().is_empty());
        }
        // marked a while ago it may stand again, if nobody knows when it does
        let mut p = Play::new(&[(LEAF, 0.0, 0.0), (LEAF, 4.0, 0.0)]);
        p.marks[0] = Marked { since: Some(-200.0), back: None, ..p.marks[0] };
        p.takes(5.0, 0);
        assert_eq!(whys(&p.run(12.0)), [Why::Waits]);
    }

    #[test]
    fn one_that_is_back_nobody_knows_when() {
        // for a minute it is gone, so its neighbour can only be the neighbour
        let two = |later: f64, thing: usize| {
            let mut p = Play::new(&[(LEAF, 10.0, 0.0), (LEAF, 13.0, 0.0)]);
            (p.marks[0].back, p.marks[1].back, p.marks[0].since) = (None, None, Some(5.0));
            p.takes(5.0 + later, thing);
            let said = p.run(12.0 + later);
            (whys(&said), p.marks[1].since.is_some())
        };
        assert_eq!(two(40.0, 1), (vec![Why::One], true));
        // after that either may have been taken: the one marked an hour ago, too
        assert_eq!(two(90.0, 1), (vec![Why::Waits], false));
        assert_eq!(two(3600.0, 0), (vec![Why::Waits], false));
    }

    #[test]
    fn a_plant_back_after_a_minute() {
        let mut p = Play::new(&[(LEAF, 10.0, 0.0)]);
        p.marks[0].back = Some(60.0);
        p.takes(5.0, 0);
        p.takes(65.0, 0);
        let said = p.run(75.0);
        assert_eq!(whys(&said), [Why::One; 2]);
        assert_eq!(p.marks[0].since, Some(said[1].at));
    }

    #[test]
    fn back_sooner_than_the_data_says() {
        // it says five minutes, and it is one. The first time that shows nothing changes (it may have been a gift)
        let mut p = Play::new(&[(LEAF, 10.0, 0.0), (LEAF, 60.0, 0.0)]);
        for (n, at) in [5.0, 70.0, 140.0, 210.0].into_iter().enumerate() {
            p.takes(at, 0);
            p.takes(at + 30.0, 1);
            // (of another sort's mark this says nothing)
            assert!(n < 4);
        }
        let said = p.run(260.0);
        // both are marked, then found twice too soon in all; from then on each counts as back
        assert_eq!(whys(&said), [Why::One, Why::One, Why::Had, Why::Had, Why::One, Why::One, Why::One, Why::One], "{said:?}");
    }

    #[test]
    fn one_stray_find_changes_nothing() {
        let mut p = Play::new(&[(LEAF, 10.0, 0.0)]);
        p.takes(5.0, 0);
        p.takes(35.0, 0);
        p.takes(80.0, 0);
        p.takes(290.0, 0);
        // (a gift 30 s after the mark; 75 s after it, it still counts as gone; after 285 of 300 s as back)
        let said = p.run(300.0);
        assert_eq!(whys(&said), [Why::One, Why::Had, Why::Had, Why::One], "{said:?}");
    }

    #[test]
    fn an_older_mark_that_is_nearer() {
        let mut p = Play::new(&[(STUMP, 10.0, 0.0), (STUMP, 15.0, 0.0)]);
        p.marks[0].since = Some(-1000.0);
        p.takes(5.0, 0);
        assert_eq!(whys(&p.run(14.0)), [Why::Further]);
        assert!(p.marked() == [0]);
    }

    #[test]
    fn another_key_than_f() {
        let far: Vec<(u16, f64, f64)> = (0..8).map(|n| (LEAF, 30.0 * n as f64, 0.0)).collect();
        let play = |keyed: Option<usize>, watched: bool| {
            let mut p = Play::new(&far);
            for n in 0..8 {
                let at = 5.0 + 10.0 * n as f64;
                p.takes(at, n);
                if keyed != Some(n) {
                    p.keys.retain(|k| *k != at);
                }
            }
            if !watched {
                p.loot.watched(0.1, false);
            }
            p.run(90.0);
            p.marked()
        };
        // from the fourth find on the way counts
        assert_eq!(play(None, true), [3, 4, 5, 6, 7]);
        // not once F was seen, and not if nobody watches the keys
        assert_eq!(play(Some(5), true), [3, 4, 5]);
        assert_eq!(play(Some(1), true), [1]);
        assert!(play(None, false).is_empty());
    }

    #[test]
    fn a_team_mate_about() {
        // two dig spots opened by somebody far away, then pots: near ones count, others don't for ten minutes
        let things = [(DIG, 0.0, 50.0), (DIG, 40.0, 50.0), (POT, 10.0, 0.0), (POT, 100.0, 0.0), (JAR, 200.0, 0.0), (POT, 1000.0, 0.0)];
        let mut p = Play::new(&things);
        p.goes(1.0, 0.0, 0.0);
        p.gives(5.0, 0);
        p.gives(12.0, 1);
        let mut pot = |at: f64, thing: usize, away: f64| {
            p.goes(at - 0.5, things[thing].1 - away, 0.0);
            p.goes(at + 2.0, things[thing].1 - away, 0.0);
            p.gives(at + 0.9, thing);
        };
        pot(30.0, 2, 10.0);
        pot(60.0, 2, 4.0);
        pot(90.0, 4, 4.0);
        pot(800.0, 5, 10.0);
        let said = p.run(810.0);
        // 10 m off: nothing near. 4 m off with nothing like it within 60 m: that one. Ten minutes later 10 m will do again
        assert_eq!(whys(&said), [Why::NoKey, Why::NoKey, Why::Nothing, Why::One, Why::One, Why::One], "{said:?}");
        assert_eq!(p.marked(), [2, 4, 5]);
        // and one like it within 60 m makes it doubtful
        let mut p = Play::new(&[(DIG, 0.0, 50.0), (DIG, 40.0, 50.0), (POT, 10.0, 0.0), (POT, 50.0, 0.0)]);
        p.gives(5.0, 0);
        p.gives(12.0, 1);
        p.goes(20.0, 8.0, 0.0);
        p.gives(30.0, 2);
        assert_eq!(whys(&p.run(40.0)), [Why::NoKey, Why::NoKey, Why::Waits]);
    }

    #[test]
    fn no_other_key_with_a_mate_about() {
        let mut p = Play::new(&(0..6).map(|n| (LEAF, 30.0 * n as f64, 0.0)).chain([(DIG, 0.0, 50.0), (DIG, 40.0, 50.0)]).collect::<Vec<_>>());
        p.gives(2.0, 6);
        p.gives(8.0, 7);
        for n in 0..6 {
            p.takes(20.0 + 10.0 * n as f64, n);
        }
        p.keys.clear();
        p.run(90.0);
        assert!(p.marked().is_empty());
    }

    #[test]
    fn undone_it_stands_again() {
        let mut p = Play::new(&[(LEAF, 10.0, 0.0)]);
        p.takes(5.0, 0);
        p.then(12.0, |loot, marks| {
            marks[0].since = None;
            loot.undone(12.0, 0);
        });
        p.then(14.0, |_, marks| assert!(marks[0].since.is_none(), "the find is not judged again"));
        p.takes(20.0, 0);
        assert_eq!(whys(&p.run(28.0)), [Why::One; 2]);
        assert_eq!(p.marked(), [0]);
    }

    #[test]
    fn one_without_a_pin_beside_one_with() {
        let mut p = Play::new(&[(LEAF, 10.0, 0.0), (LEAF, 12.0, 0.0)]);
        p.marks[1].pin = false;
        p.takes(5.0, 1);
        p.then(12.0, |_, marks| assert!(marks[0].since.is_none()));
        p.takes(13.0, 0);
        let said = p.run(20.0);
        assert_eq!(whys(&said), [Why::Waits, Why::All]);
        assert_eq!(said[1].mark.iter().map(|m| m.thing).collect::<Vec<_>>(), [0]);
        // alone it is never marked, however often it is found
        let mut p = Play::new(&[(LEAF, 10.0, 0.0)]);
        p.marks[0].pin = false;
        p.takes(5.0, 0);
        p.takes(12.0, 0);
        assert_eq!(whys(&p.run(20.0)), [Why::Loose; 2]);
        assert!(p.marked().is_empty());
        // found again two minutes later it may be the same one, back since: the one beside it wasn't touched
        for sort in [LEAF, STUMP] {
            let mut p = Play::new(&[(sort, 10.0, 0.0), (sort, 13.0, 0.0)]);
            (p.marks[0].pin, p.marks[0].back) = (false, None);
            p.takes(5.0, 0);
            p.goes(20.0, 60.0, 0.0);
            p.takes(125.0, 0);
            assert_eq!(whys(&p.run(140.0)), [Why::Waits; 2]);
            assert!(p.marked().is_empty());
        }
    }

    /// The rows are counted for the log: all, those without a name, and those of nothing here.
    #[test]
    fn the_rows_are_counted() {
        let mut p = Play::new(&[(LEAF, 10.0, 0.0), (STUMP, 40.0, 0.0)]);
        p.takes(5.0, 0);
        p.takes(15.0, 1);
        assert_eq!(p.run(25.0).len(), 2);
        let sorts = &p.things.gives.as_ref().unwrap().sorts;
        let all = [LEAF, STUMP].iter().map(|s| sorts[usize::from(*s)].rows.len() as u32).sum();
        assert_eq!((p.loot.rows(), p.loot.rows()), ([all, 0, 0], [0; 3]));
    }

    #[test]
    fn two_added_up_with_two_key_downs_and_with_one() {
        for (keys, why) in [(2, vec![Why::Waits, Why::All]), (1, vec![Why::Count])] {
            let mut p = Play::new(&[(LEAF, 10.0, 0.0), (LEAF, 11.0, 0.0)]);
            p.takes(5.0, 0);
            p.takes(5.08, 1);
            p.keys.truncate(keys);
            let said = p.run(12.0);
            assert_eq!(whys(&said), why);
            assert_eq!(p.marked().len(), if keys == 2 { 2 } else { 0 });
            assert_eq!(said[0].number, 2);
        }
    }

    #[test]
    fn an_amber_beside_an_unknown_row_in_the_next_look() {
        // a fight's loot with an amber's name in it, 0.05 s from row to row: it may fall between two looks
        for shift in 0..12 {
            let mut p = Play::new(&[(AMBER, 10.0, 0.0)]);
            p.goes(5.0, 10.0, 0.5);
            p.loot(7.0 + 0.02 * f64::from(shift), &[430, 407, 230]);
            let said = p.run(14.0);
            assert!(p.marked().is_empty(), "{said:?}");
        }
        // by itself it is marked, without a button
        let mut p = Play::new(&[(AMBER, 10.0, 0.0)]);
        p.takes(5.0, 0);
        assert_eq!(whys(&p.run(12.0)), [Why::One]);
        assert_eq!(p.marked(), [0]);
    }

    #[test]
    fn the_shortcut_out_of_habit() {
        let mut p = Play::new(&[(LEAF, 10.0, 0.0)]);
        p.takes(5.0, 0);
        let said = p.run(8.0);
        let marked = said[0].at + 0.4;
        let mark = p.loot.here.mine[0].0;
        assert!((mark - marked).abs() < 0.5);
        assert!(p.loot.shortcut(mark + 1.0, (12.0, 0.0)), "a second after, beside it");
        assert!(!p.loot.shortcut(mark + 3.0, (12.0, 0.0)), "three seconds after");
        assert!(!p.loot.shortcut(mark + 1.0, (20.0, 0.0)), "ten metres on");
    }

    #[test]
    fn who_is_asked_which_things() {
        let mut p = Play::new(&[(LEAF, 10.0, 0.0), (LEAF, 40.0, 0.0), (LEAF, 70.0, 0.0), (LEAF, 100.0, 0.0), (CHEST, 130.0, 0.0), (LEAF, 160.0, 0.0)]);
        assert!(matches!(p.loot.witness(), Witness::Prompt(_)));
        assert!(p.loot.tells(0) && !p.loot.tells(4));
        p.takes(5.0, 0);
        p.then(9.0, |loot, _| assert_eq!(loot.witness(), Witness::List));
        // the button at three things and no row at all
        for (n, at) in [(1, 15.0), (2, 25.0), (3, 35.0)] {
            p.takes(at, n);
        }
        p.drops.truncate(1);
        p.then(34.0, |loot, _| assert_eq!(loot.witness(), Witness::List));
        p.then(39.0, |loot, _| {
            let Witness::Prompt(why) = loot.witness() else { panic!("still the list") };
            // (its words go into the log: nothing there of the player's keys)
            assert!(!["press", "button", "key"].iter().any(|w| why.contains(w)), "{why}");
        });
        p.takes(45.0, 5);
        p.run(55.0);
        assert_eq!(p.loot.witness(), Witness::List);
        assert_eq!(p.marked(), [0, 5]);
    }

    #[test]
    fn eight_rows_not_told() {
        let mut p = Play::new(&(0..12).map(|n| (LEAF, 30.0 * n as f64, 0.0)).collect::<Vec<_>>());
        p.takes(5.0, 0);
        for n in 1..12 {
            p.takes(5.0 + 8.0 * n as f64, n);
        }
        // from the second on nothing is told; other loot's rows say nothing about it
        p.then(9.0, |_, _| {});
        p.loot(30.0, &[430, 230]);
        p.until = Some(9.0);
        p.then(5.0 + 8.0 * 7.0, |loot, _| assert_eq!(loot.witness(), Witness::List));
        p.run(110.0);
        assert!(matches!(p.loot.witness(), Witness::Prompt(_)));
    }

    // Rows counted from looks.

    fn seen(place: f64, quality: u8, name: Option<u16>) -> Seen {
        Seen { bar: Bar { place: PLACES.iter().position(|p| *p == place).unwrap() as u8, quality }, name, number: None, wide: None }
    }

    #[test]
    fn the_recorded_slide() {
        // two rows; the upper one leaves, and in one look the lower one is on its way up, at no place
        let mut loot = Loot::new();
        let (a, b) = (seen(1544.0, 3, None), seen(1680.0, 3, None));
        for (at, rows) in [(110.0, vec![]), (110.356, vec![a, b]), (110.498, vec![b]), (110.639, vec![]), (110.779, vec![a])] {
            loot.look(&Look { at, rows });
        }
        assert_eq!(loot.readings[0].rows.len(), 2);
    }

    #[test]
    fn a_bar_in_mid_slide_at_a_pushed_place() {
        let mut loot = Loot::new();
        loot.look(&Look { at: 1.0, rows: vec![] });
        loot.look(&Look { at: 1.2, rows: vec![seen(1544.0, 3, None), seen(1680.0, 3, None), seen(1816.0, 2, None)] });
        // (all others are between their places, too)
        loot.look(&Look { at: 1.4, rows: vec![seen(1864.0, 2, None)] });
        loot.look(&Look { at: 1.6, rows: vec![seen(1544.0, 3, None), seen(1680.0, 2, None)] });
        assert_eq!(loot.readings[0].rows.len(), 3);
        // twice in a row it is a list pushed down
        loot.look(&Look { at: 5.8, rows: vec![seen(1864.0, 2, None)] });
        loot.look(&Look { at: 6.0, rows: vec![seen(1864.0, 2, None)] });
        assert_eq!(loot.readings[0].rows.len(), 4);
    }

    #[test]
    fn rows_are_counted_once_however_often_it_looks() {
        for (a_second, least) in [(7.0, 39), (4.0, 39), (2.0, 34)] {
            let mut p = Play::new(&[(LEAF, 0.0, 0.0)]);
            p.looks = (1.0 / a_second, 1.0 / a_second);
            // one row each time, the next while the one before still stands, equal ones too
            let mut at = 3.0;
            for _ in 0..40 {
                p.loot(at, &[301]);
                at += p.dice.from(0.4, 3.5);
            }
            let rows = p.run(at + 10.0).len();
            assert!((least..=40).contains(&rows), "{rows} of 40 at {a_second} looks a second");
        }
    }

    #[test]
    fn two_equal_rows_one_after_the_other_at_one_place() {
        // the second comes just as the first has gone
        for wait in 0..20 {
            let mut p = Play::new(&[(LEAF, 0.0, 0.0)]);
            p.loot(3.0, &[301]);
            p.loot(6.3 + 0.03 * f64::from(wait), &[301]);
            let said = p.run(15.0);
            assert_eq!(said.len(), 2, "{said:?}");
        }
    }

    #[test]
    fn the_line_for_the_log() {
        let mut p = Play::new(&[(STUMP, 10.0, 0.0), (STUMP, 13.0, 0.0)]);
        p.marks[1].since = Some(-100.0);
        p.takes(5.0, 0);
        let line = p.run(14.0)[0].line();
        assert!(line.starts_with("loot: stump or shell 3, 4 rows, taken ") && line.ends_with(" near: 0 at 0.5 m, 1 at 2.5 m (marked): mark 0, the one it can be"), "{line}");
    }
}
