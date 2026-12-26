//! What the player picks up: the game's prompt right of the player ("[F] Threadstar Plant", "[F] Dig") names what they
//! stand at. F (Y on a controller) pressed on it, and the prompt gone within a few seconds, is the pickup: the one pin of that name nearest
//! to where they pressed it is marked, and nothing else. Seen on 20 Dec 2026 at 4K: the prompt's box from
//! x 1178 to 1480 and y 543 to 588 (1080p pixels), the key's glyph left of it; more prompts stack above and below.
//!
//! However fast the player is (26 Dec 2026): the last pictures of the prompts are kept unread, more of them beside
//! something to pick up (`Looks`), and read once the button was pressed; every press has its own time. What a picture
//! shows counts once the game's minimap was seen 0.4 s after it: a talk, a door or a menu takes both off the screen, the
//! prompts first. A prompt that was on one picture and is gone from a later one was taken by the press that fits
//! (`Pickups`): one gone is one pickup, however often it was pressed, two gone and pressed twice are two, and back again
//! within two seconds it was none. What the pictures leave open is told of too, as not sure, and marked only when another
//! witness says so (`Ledger`). How much of all that is caught, missed and wrong a made-up player counts
//! (prompt/plays.rs): the few wrong marks left are mostly of a player with a full bag who runs past things, pressing.

use crate::trail::{Step, Trail};
use alogs_sanctum::vision::P2;
use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// Where the prompts can be, in the pixels of a 1920 x 1080 picture of the game: left, top, width, height.
const PART: (f64, f64, f64, f64) = (1160.0, 400.0, 440.0, 320.0);
/// F pressed, the prompt must be gone within this long.
const WITHIN: Duration = Duration::from_secs(5);
/// And the player still within this many metres of where they pressed it: one who runs on takes a plant all the same,
/// but further off nothing says any more what a prompt gone was.
const STAYED: f64 = 20.0;
/// What is found once (a chest: it stays collected, and goes to the checklist) counts only for a player who stayed
/// this near (metres); a plant comes back by itself.
pub const STOOD: f64 = 3.0;
/// Two presses this near to each other (metres) with one prompt gone since are one pickup, pressed twice.
const SAME: f64 = 1.0;
/// The pin picked up lies within this many metres of the player.
pub const REACH: f64 = 6.0;

/// The prompts' part of the game's picture (client pixels), its `size` and interface scale given. The game hangs them
/// at the window's right edge, however wide it is: counted from the middle of a 16:9 window put against that edge.
pub fn part(size: (i32, i32), ui: f64) -> (i32, i32, i32, i32) {
    let middle = f64::from(size.0) - crate::follow::as_16_9(size) / 2.0;
    ((middle + (PART.0 - 960.0) * ui) as i32, (PART.1 * ui) as i32, (PART.2 * ui) as i32, (PART.3 * ui) as i32)
}

/// The names read in the prompts' part, the one F acts on first: its line starts with the key ("F"), as OCR reads it.
pub fn names(text: &str) -> Vec<String> {
    let mut lines: Vec<(bool, String)> = text.lines().filter_map(|l| {
        let l = l.trim();
        let (keyed, rest) = match l.split_once(' ') {
            Some((k, rest)) if k.len() <= 2 && k.chars().all(|c| c.is_ascii_uppercase() || c == '[' || c == ']') => (true, rest.trim()),
            _ => (false, l),
        };
        let name: String = rest.chars().filter(|c| c.is_alphanumeric() || *c == ' ' || *c == '-' || *c == '\'').collect::<String>().trim().to_string();
        (name.len() >= 3).then_some((keyed, name))
    }).collect();
    lines.sort_by_key(|(keyed, _)| !keyed);
    lines.into_iter().map(|(_, n)| n).collect()
}

/// Two readings of one prompt, or a reading and a name of the game's: how alike they are (1 the same). OCR takes the
/// little picture on a prompt for a letter now and then ("a Coral Branch"), gets a letter wrong, or loses the end of
/// a name over a bright ground ("Coral Br").
fn alike(read: &str, name: &str) -> f64 {
    let plain = |s: &str| s.to_lowercase().chars().map(|c| if c.is_alphanumeric() { c } else { ' ' }).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ");
    let (read, name) = (plain(read), plain(name));
    if name.is_empty() || read.is_empty() {
        return 0.0;
    }
    if read == name || format!(" {read} ").contains(&format!(" {name} ")) {
        return 1.0;
    }
    // (a short name is itself or it is not)
    if name.len() < 5 {
        return 0.0;
    }
    // without a letter or two in front that is no word of the name's
    let words: Vec<&str> = read.split(' ').collect();
    let strays = words.iter().take_while(|w| w.len() <= 2).count().min(words.len() - 1);
    (0..=strays).map(|n| {
        let r = words[n..].join(" ");
        if r.len() >= 5 && r.len() * 2 >= name.len() && name.starts_with(&r) {
            return 0.8;
        }
        let same = 1.0 - apart(&r, &name) as f64 / r.chars().count().max(name.chars().count()) as f64;
        if same >= 0.8 { same } else { 0.0 }
    }).fold(0.0, f64::max)
}

/// Names read by Windows' text reader in the game's language, back in English: each the likest of `names` as the game
/// says them. (The reader puts spaces between Chinese letters: none count.)
pub fn in_english(tongue: &crate::tongue::Tongue, read: Vec<String>, names: &[String]) -> Vec<String> {
    let bare = |s: &str| s.chars().filter(|c| !c.is_whitespace()).collect::<String>();
    read.into_iter().map(|r| {
        let likest = names.iter().map(|n| (tongue.wordings(n).iter().map(|w| alike(&bare(&r), &bare(w))).fold(0.0, f64::max), n)).filter(|a| a.0 > 0.0).max_by(|a, b| a.0.total_cmp(&b.0));
        likest.map_or(r, |a| a.1.clone())
    }).collect()
}

/// How many letters to put in, leave out or change to make one text the other.
fn apart(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.chars().enumerate() {
        let mut before = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let here = (before + usize::from(x != *y)).min(row[j] + 1).min(row[j + 1] + 1);
            before = std::mem::replace(&mut row[j + 1], here);
        }
    }
    row[b.len()]
}

/// The button pressed: when, and where the player stood; whether it was told of for one prompt already that it need not
/// have been for; and when it says nothing any more.
#[derive(Clone, Copy, Debug)]
struct Press {
    when: Instant,
    at: P2,
    told: bool,
    until: Instant,
}

/// A prompt on the pictures: its name as it was read last before the button was pressed, the last picture without it
/// before it came (none: it was on the first), the first with it and the last.
#[derive(Clone, Debug)]
struct Prompt {
    name: String,
    before: Option<Instant>,
    first: Instant,
    last: Instant,
}

/// Who says that something was picked up: the prompt that went after a press of the button (this file), the game's loot
/// message at the lower left (loot.rs: only what comes back), or a mark that something else put on it: the player (the
/// shortcut, the map's menu) or the game's green tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum By {
    Prompt,
    Loot,
    Marked,
}

/// How sure that is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sure {
    /// It is the first of its names that has a pin here.
    Yes,
    /// It is one of its names, not known yet which: marked where only one of them has a pin here.
    One,
    /// Not marked by itself: for another witness to say yes to.
    No,
    /// It was none: its prompt is back, and the player still there.
    Not,
}

/// Something picked up: the prompts that went (the uppermost first), where the player stood when they pressed the button
/// for it, how far they had gone when it was seen to go (metres), when they pressed and how high they were then, who says
/// so and how sure it is. Told again with the same `when` it is the same pickup, of which more is known. (`Sure::Not`:
/// where the player is now, and how far they have moved since it went.)
#[derive(Clone, Debug)]
pub struct Picked {
    pub names: Vec<String>,
    pub at: P2,
    pub went: f64,
    pub when: Instant,
    pub height: Option<f32>,
    pub by: By,
    pub sure: Sure,
}

/// Prompts that went at once after the button was pressed.
#[derive(Clone, Debug)]
struct Gone {
    /// The press that did it, then others that may have taken one more; each with what was told of it last: how many
    /// were gone then, and how sure.
    presses: Vec<(Press, Option<(usize, Sure)>)>,
    /// The first of them can only have been for these: not just before they came, nor after they had left.
    hit: bool,
    /// But not known yet, for this one above them in the list was there still.
    upper: Option<String>,
    /// The names of all that went, and the prompts of those that aren't back.
    lost: Vec<String>,
    prompts: Vec<Prompt>,
    /// The first picture without them, and where the player was then.
    none: Instant,
    here: P2,
    /// The first picture on which one of them is back.
    back: Option<Instant>,
}

#[derive(Default)]
pub struct Pickups {
    /// Pressed, and nothing gone for it yet.
    presses: Vec<Press>,
    /// On the last picture read; and when that was taken.
    there: Vec<Prompt>,
    read: Option<Instant>,
    gone: Vec<Gone>,
    /// Gone without a press that can have done it (left behind, or missed by the reader), each with the first picture
    /// without it.
    lapsed: Vec<(Prompt, Instant)>,
    /// The minimap was away last (a talk, a menu) from then to then.
    away: Option<(Instant, Instant)>,
    way: Trail,
    down: bool,
}

/// How long after `b` is `a`, in milliseconds (below 0: before it).
fn after(a: Instant, b: Instant) -> f64 {
    a.saturating_duration_since(b).as_secs_f64() * 1e3 - b.saturating_duration_since(a).as_secs_f64() * 1e3
}

fn far(a: P2, b: P2) -> f64 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

/// Two readings of one prompt. ("Abnormal Coral Branch" is none of "Coral Branch", though the one holds the other: what is
/// more is a word, and no stray letter of the reader's.)
fn like(a: &str, b: &str) -> bool {
    let (long, short) = if a.len() < b.len() { (b, a) } else { (a, b) };
    let words = |s: &str| s.split(|c: char| !c.is_alphanumeric()).filter(|w| w.len() > 2).count();
    alike(short, long) > 0.0 || alike(long, short) > 0.0 && words(long) <= words(short)
}

// The times below (milliseconds) are between a press and the pictures. A picture shows the game as it was up to 80 ms
// before; a prompt can be read 30 to 180 ms after it can be pressed at; and it goes 50 to 400 ms after the press that took
// what it stands for. Where exactly to draw the lines was found with the made-up player (prompt/plays.rs).

/// Pressed up to so long before the first picture with a prompt, it was there already.
const UP: f64 = 90.0;
/// It may have been, up to so long before the last picture without it.
const MAY: f64 = 180.0;
/// Pressed so long before the last picture with it, it was there still. (Less: it may have left by itself before.)
const ON: f64 = 40.0;
/// No press makes a prompt go sooner than this, by the pictures.
const LEAST: f64 = 60.0;
/// And none later than this: from a player who moves, what goes later was left behind.
const SOON: f64 = 440.0;
/// Two presses this near to each other leave no time for a prompt to come and go between them.
const TWICE: f64 = 250.0;
/// A prompt gone so soon after a press from just before it was seen: nobody walks past a thing that fast.
const EARLY: f64 = 250.0;
/// Pressed at so often without its prompt going, a thing isn't to be had (the bag is full).
const WITHSTOOD: usize = 2;
/// A prompt is back within this long when what it stood for wasn't taken after all: the game hides all of them while
/// something is carried out (1.4 s for a dig spot) and brings them back when that was broken off, or was for another.
const BACK: f64 = 2200.0;
/// All prompts of a list go for a moment while one of them is taken, and the others come back: of several names none counts as
/// taken before this long without any of them. (26 Dec 2026: a bloom under a Starine was marked twice for a tenth of a second.)
const WHOLE: f64 = 600.0;
/// The prompts of one list come back within this long of each other.
const LIST: f64 = 150.0;
/// So long after a talk or a menu the prompts are up again.
const SETTLES: f64 = 400.0;
/// The minimap missed for no longer than this was there all the time (it goes blank for one look now and then).
const BLANK: f64 = 200.0;
/// The prompts go no longer than this before the minimap when a talk, a door or a menu takes both off the screen.
const HOLDS: f64 = 400.0;
/// A press wants the pictures of so long after it read, whatever was there.
const NEXT: f64 = 350.0;
/// A player who moved no further than this between two pictures (metres) didn't walk off between them.
const STILL: f64 = 0.3;

impl Prompt {
    /// Whether the button pressed then can have been pressed at it.
    fn may(&self, p: &Press) -> bool {
        self.before.is_none_or(|b| after(p.when, b) >= -MAY)
    }

    /// Whether it was surely there then.
    fn on(&self, p: &Press) -> bool {
        after(p.when, self.first) >= -UP && after(self.last, p.when) >= ON
    }
}

impl Pickups {
    /// A picture of the prompts read: its names, when it was taken, and where the player was then. What was picked up by
    /// it, if anything, and what is known better by now of what was told before.
    pub fn read(&mut self, names: &[String], taken: Instant, at: Option<P2>, metre: f64) -> Vec<Picked> {
        if self.read.is_some_and(|r| taken < r) {
            return vec![];
        }
        let before = self.read.replace(taken);
        self.keep(taken, at);
        let Some(here) = self.way.at(taken).map(|s| s.at) else { return vec![] };
        let pressed = self.presses.iter().any(|p| p.when < taken);
        // which prompts are still there, which are new or back, and which are gone
        let had = std::mem::take(&mut self.there);
        let mut gone: Vec<usize> = (0..had.len()).collect();
        for n in names {
            // (of two of one name the one that came last stays: a runner leaves the other behind)
            let same = gone.iter().copied().filter(|&i| like(n, &had[i].name)).max_by_key(|&i| had[i].first);
            gone.retain(|i| Some(*i) != same);
            let p = match same {
                Some(i) if pressed => had[i].clone(),
                Some(i) => Prompt { name: n.clone(), ..had[i].clone() },
                None => self.back(n, taken, here, metre).unwrap_or_else(|| Prompt { name: n.clone(), before, first: taken, last: taken }),
            };
            self.there.push(Prompt { last: taken, ..p });
        }
        // (the screen is covered, or was just now: that they aren't on it says nothing yet)
        if self.away.is_some_and(|a| taken >= a.0 && after(taken, a.1) <= SETTLES) {
            self.there.extend(gone.iter().map(|&i| had[i].clone()));
        } else {
            self.went(&had, &gone, taken, here, metre);
        }
        self.judged(taken, here, metre)
    }

    /// The prompt `n` is new on this picture: one that went a moment ago? Given back as it was where the reader only
    /// missed it on a picture: the press may take it yet. (Of two of its name it is the one that went last.)
    fn back(&mut self, n: &str, taken: Instant, here: P2, metre: f64) -> Option<Prompt> {
        // (one that no press can have taken: that it is back says nothing of what was picked up)
        self.lapsed.retain(|l| after(taken, l.1) <= BACK);
        if let Some(i) = self.lapsed.iter().rposition(|l| like(n, &l.0.name)) {
            let (p, none) = self.lapsed.remove(i);
            return (after(taken, none) <= TWICE).then_some(p);
        }
        let late = |g: &&mut Gone| after(taken, g.none) <= BACK && far(here, g.here) <= STOOD * metre;
        let (g, i) = self.gone.iter_mut().rev().filter(late).find_map(|g| { let i = g.prompts.iter().position(|p| like(n, &p.name))?; Some((g, i)) })?;
        g.back.get_or_insert(taken);
        let p = g.prompts.remove(i);
        (after(taken, g.none) <= TWICE && g.lost.len() == 1 && far(here, g.here) <= STILL * metre).then(|| {
            self.presses.splice(0..0, g.presses.iter().map(|p| p.0));
            p
        })
    }

    /// Of the prompts of the last picture (`list`, the uppermost first) these are `gone` from the one taken at `none`: by a
    /// press, or left behind.
    fn went(&mut self, list: &[Prompt], gone: &[usize], none: Instant, here: P2, metre: f64) {
        let Some(seen) = gone.iter().map(|&i| list[i].last).min() else { return };
        // (covered since they were seen they may have gone any time: only for who is there still)
        let covered = self.away.is_some_and(|a| a.1 > seen);
        // (who stops for a thing ran a moment before, and who runs on once they have it does so a moment later; who walks
        // away from it does both)
        let ms = |n: f64| Duration::from_millis(n as u64);
        let still = |from: Instant, until: Instant| self.way.strayed(from, until).is_some_and(|d| d <= STILL * metre);
        let later = none + ms(HOLDS);
        let stood = if covered { self.presses.iter().any(|p| far(p.at, here) <= SAME * metre) } else { still(seen - ms(400.0), none) || self.way.last().is_some_and(|l| l.when >= later) && still(seen, later) };
        // (two or more of one name gone at once, and nothing left: taking one does that. Left behind they go one by one)
        let whole = gone.len() > 1 && gone.len() == list.len() && after(none, seen) <= LIST && gone.iter().all(|&i| like(&list[i].name, &list[gone[0]].name));
        let mut taken: Vec<(Prompt, Press, bool)> = vec![];
        let mut upper = None;
        for &i in gone {
            let g = &list[i];
            let soon = |p: &Press| after(g.last, p.when) <= SOON;
            let can: Vec<Press> = self.presses.iter().copied().filter(|p| after(none, p.when) >= LEAST && g.may(p) && (stood || soon(p))).collect();
            let Some(&last) = can.last() else { self.lapsed.push((g.clone(), none)); continue };
            let new: Vec<Press> = can.iter().copied().filter(|p| !p.told).collect();
            let on = new.iter().copied().find(|p| g.on(p) && soon(p));
            // two presses near each other, and the prompt there at one of them, or between; or one just before it was
            // seen, and it went at once
            let two = self.presses.windows(2).any(|w| after(w[1].when, w[0].when) <= TWICE && w[0].when <= g.last && new.iter().any(|p| p.when == w[1].when));
            let early = new.last().is_some_and(|p| after(p.when, g.first) < -UP && after(g.last, p.when) <= EARLY);
            let withstood = self.presses.iter().filter(|p| after(p.when, g.first) >= 0.0 && after(g.last, p.when) >= ON && !soon(p)).count() >= WITHSTOOD;
            // the button is for the uppermost, and that is there still: this one was left behind, unless they chose it
            let other = (0..i).filter(|j| !gone.contains(j)).map(|j| &list[j]).find(|u| !stood && !like(&u.name, &g.name) && can.iter().all(|p| after(p.when, u.first) >= -UP));
            upper = upper.or(other.map(|u| u.name.clone()));
            taken.push((g.clone(), on.unwrap_or(last), stood || !covered && !withstood && other.is_none() && (on.is_some() || two || early || whole && soon(&last))));
        }
        let hit = taken.iter().any(|t| t.2);
        let Some(first) = taken.iter().filter(|t| t.2 == hit).map(|t| t.1).min_by_key(|p| p.when) else { return };
        let prompts: Vec<Prompt> = taken.iter().map(|t| t.0.clone()).collect();
        let mut presses = vec![first];
        if !hit && upper.is_some() {
            // (it is the upper one's still)
            self.presses.iter_mut().filter(|p| p.when == first.when).for_each(|p| p.told = true);
        } else {
            upper = None;
            // two gone and pressed again: perhaps both
            presses.extend(self.presses.iter().filter(|p| p.when != first.when && after(none, p.when) >= LEAST && taken.iter().any(|t| t.0.may(p))).take(taken.len() - 1));
            // One gone, pressed at long before as well, and elsewhere: another of its name may have come up in its place,
            // unseen.
            if let [(g, ..)] = &taken[..] && let Some(late) = self.presses.iter().rfind(|p| after(none, p.when) >= LEAST) {
                presses.extend(self.presses.iter().find(|p| g.on(p) && after(late.when, p.when) >= SOON && far(late.at, p.at) > SAME * metre && p.when != first.when));
            }
            // (what was pressed until they went did nothing more)
            let last = prompts.iter().map(|p| p.last).max().unwrap_or(none);
            self.presses.retain(|p| after(last, p.when) < ON && !presses.iter().any(|q| q.when == p.when));
        }
        self.gone.push(Gone { presses: presses.into_iter().map(|p| (p, None)).collect(), hit, upper, lost: prompts.iter().map(|p| p.name.clone()).collect(), prompts, none, here, back: None });
    }

    /// What is known by now of what went, told where it is something new.
    fn judged(&mut self, taken: Instant, here: P2, metre: f64) -> Vec<Picked> {
        let mut out = vec![];
        let of: Vec<Instant> = self.gone.iter().flat_map(|g| g.presses.iter().map(|p| p.0.when)).collect();
        for g in &mut self.gone {
            // the upper one has outlasted the press by now: it wasn't for that
            let press = g.presses[0].0.when;
            if after(taken, press) > SOON && g.upper.as_ref().is_some_and(|u| self.there.iter().any(|p| like(u, &p.name))) {
                (g.hit, g.upper) = (true, None);
                self.presses.retain(|p| p.when != press);
            }
            let (left, all, off) = (g.prompts.len(), g.lost.len(), far(here, g.here));
            // all that comes back is back; long after, and nothing is, though the player is there still
            let settled = g.back.is_some_and(|b| after(taken, b) >= LIST);
            let over = after(taken, g.none) >= BACK && off <= SAME * metre;
            // (one press that another prompt went for since, too: it was for that)
            let alone = of.iter().filter(|w| **w == press).count() < 2;
            let twice = g.presses.len() > 1;
            let one_name = g.lost.iter().all(|n| like(n, &g.lost[0]));
            for (i, (p, told)) in g.presses.iter_mut().enumerate() {
                let sure = if i >= all {
                    Sure::No
                } else if left <= i {
                    Sure::Not
                } else if *told == Some((left, Sure::Yes)) {
                    Sure::Yes
                } else if !g.hit && !(over && all == 1 && alone) || i > 0 && !over {
                    Sure::No
                // (more than one, and the player went on: the uppermost, which is the one the button is for unless
                // they chose another)
                } else if all == 1 || left == 1 && settled || off > STOOD * metre || over && twice {
                    Sure::Yes
                } else if g.back.is_some() {
                    Sure::No
                // (told of all the same: the shortcut waits for it, `Ledger::shortcut`)
                } else if !one_name && after(taken, g.none) < WHOLE {
                    Sure::No
                } else {
                    Sure::One
                };
                if *told == Some((left, sure)) || sure == Sure::Not && told.is_none() {
                    continue;
                }
                *told = Some((left, sure));
                let (names, at, went) = if sure == Sure::Not {
                    // (from a little before, which is when they may have begun to walk)
                    (g.lost.clone(), here, self.way.strayed(g.none - Duration::from_millis(300), taken).unwrap_or(off))
                } else {
                    (g.prompts.iter().skip(i.min(all - 1)).map(|p| p.name.clone()).collect(), p.at, far(g.here, p.at))
                };
                out.push(Picked { names, at, went: went / metre, when: p.when, height: None, by: By::Prompt, sure });
            }
        }
        self.gone.retain(|g| after(taken, g.none) <= BACK + 1000.0 && !g.prompts.is_empty());
        out
    }

    /// The minimap isn't on the screen now (a talk, a menu), nor was it since `from`, and nor are the prompts: that they
    /// are gone says nothing, and the time doesn't count.
    fn covered(&mut self, from: Instant, now: Instant) {
        let until = self.away.filter(|a| a.0 == from).map_or(from, |a| a.1);
        let long = now.saturating_duration_since(until);
        for g in &mut self.gone {
            g.none += long;
            g.back = g.back.map(|b| b + long);
        }
        self.presses.iter_mut().for_each(|p| p.until += long);
        self.away = Some((from, now));
    }

    /// Something pressed at is on the screen still.
    pub fn open(&self) -> bool {
        self.presses.iter().any(|q| self.there.iter().any(|g| g.may(q)))
    }

    /// It isn't known yet which of several prompts was the one: the list says so when it is back.
    fn waits(&self, now: Instant) -> bool {
        self.gone.iter().any(|g| g.lost.len() > 1 && after(now, g.none) <= BACK && g.back.is_none_or(|b| after(now, b) <= 2.0 * LIST))
    }

    /// Whether a picture taken at `taken`, after a press, is to be read for it.
    fn follows(&self, taken: Instant) -> bool {
        let open = self.open();
        self.waits(taken) || self.presses.iter().any(|p| p.when < taken && (after(taken, p.when) <= NEXT || open && taken <= p.until))
    }

    /// Whether a picture taken at `taken` is to be read: it, or for a press after it.
    pub fn wants(&self, taken: Instant) -> bool {
        self.read.is_none_or(|r| taken > r) && (self.follows(taken) || self.presses.iter().any(|p| (0.0..=900.0).contains(&after(p.when, taken))))
    }

    fn keep(&mut self, when: Instant, at: Option<P2>) {
        if let Some(at) = at {
            self.way.keep(Step { when, map: "", at, height: None });
        }
    }

    /// Time passes: a press long past or far off says nothing any more. `seen`: when the player's place was read last,
    /// and where they were.
    fn pass(&mut self, seen: Option<(Instant, P2)>, metre: f64, now: Instant) {
        if let Some((when, at)) = seen {
            self.keep(when, Some(at));
        }
        self.presses.retain(|p| now <= p.until && seen.is_none_or(|s| far(s.1, p.at) <= STAYED * metre));
    }

    /// One look: whether the button is down, where the player is (art pixels) and how many art pixels make a metre. True
    /// when it has just been pressed, and not once more at the same thing. (Once more, or with nothing there, it is a
    /// press like any other: which of them did it the pictures say.)
    pub fn step(&mut self, f_down: bool, at: Option<P2>, metre: f64, now: Instant) -> bool {
        let pressed = f_down && !self.down;
        self.down = f_down;
        self.pass(at.map(|a| (now, a)), metre, now);
        let Some(at) = at.filter(|_| pressed) else { return false };
        let again = self.open() && self.presses.iter().any(|p| after(now, p.when) < NEXT);
        self.presses.push(Press { when: now, at, told: false, until: now + WITHIN });
        !again
    }
}

/// The prompts' last pictures, not read until something wants them, and when the next is wanted. (`P`: a picture.)
pub struct Looks<P> {
    map: &'static str,
    pickups: Pickups,
    kept: VecDeque<(P, Instant)>,
    /// When a picture was wanted last, when the last one sent to the reader was taken, how many are with it, and when one
    /// was sent there last that no press wanted.
    asked: Option<Instant>,
    sent: Option<Instant>,
    waiting: usize,
    looked: Option<Instant>,
    /// What was read, not counted yet; and when the minimap was seen last.
    read: VecDeque<(Vec<String>, Instant)>,
    seen: Option<Instant>,
    /// What the pictures counted since the last turn showed (`seen_since`).
    glimpses: Vec<Glimpse>,
}

/// What one picture of the prompts showed, for the log: kept for a while, and looked at when something was picked up that the
/// prompts didn't tell of.
#[derive(Clone, Debug, PartialEq)]
pub struct Glimpse {
    pub taken: Instant,
    pub names: Vec<String>,
    /// Where the player was then isn't known: it wasn't counted.
    pub nowhere: bool,
    /// These had gone by then, and it was taken for the player walking on.
    pub left: Vec<String>,
}

/// The pictures of the prompts between two times, for the log: which names stood there from when to when (seconds before
/// `now`). Never a word of when anything was pressed: the player's keys are nobody's business. A name that is none of this
/// map's pins isn't told either: it may be a player's.
pub fn pictures(world: &crate::world::World, all: &[Glimpse], from: Instant, until: Instant, now: Instant) -> String {
    let told = |names: &[String]| {
        let names: Vec<&str> = names.iter().map(|n| if (0..world.pins.len()).any(|i| says(world, i) == Some(n)) { n.as_str() } else { "something else" }).collect();
        if names.is_empty() { "nothing".to_string() } else { names.join(" and ") }
    };
    // (alike ones after each other are one)
    let mut runs: Vec<(String, f64, f64)> = vec![];
    for g in all.iter().filter(|g| (from..=until).contains(&g.taken)) {
        let ago = after(now, g.taken) / 1e3;
        let what = format!("{}{}{}", told(&g.names), if g.nowhere { " (place not known)" } else { "" }, if g.left.is_empty() { String::new() } else { format!(" ({} taken for left behind)", told(&g.left)) });
        match runs.last_mut().filter(|r| r.0 == what) {
            Some(r) => r.2 = ago,
            None => runs.push((what, ago, ago)),
        }
    }
    if runs.is_empty() {
        return "none was read".into();
    }
    runs.iter().map(|(what, a, b)| format!("{what} {a:.1} to {b:.1} s ago")).collect::<Vec<_>>().join(", ")
}

impl<P> Default for Looks<P> {
    fn default() -> Self {
        Looks { map: "", pickups: Pickups::default(), kept: VecDeque::new(), asked: None, sent: None, waiting: 0, looked: None, read: VecDeque::new(), seen: None, glimpses: vec![] }
    }
}

/// What the follower knows at one of its turns: the map the player is on, where they were these last seconds, when the
/// picture was taken that shows the game's minimap on the screen (none: it isn't there now, and nor are the prompts), and
/// whether something that can be marked is near.
pub struct Turn<'a> {
    pub now: Instant,
    pub world: &'a crate::world::World,
    pub trail: &'a Trail,
    pub up: Option<Instant>,
    pub near: bool,
}

impl<P> Looks<P> {
    /// One turn: the button's `changes` and the pictures `read` since the last one; a new picture had (`take`, which is
    /// told how often one is wanted now, and says when it was taken) when it is time for one; and those that are to be
    /// read sent off (`ask`), with the names that may be on them. What was picked up.
    pub fn turn(&mut self, t: &Turn, changes: Vec<(bool, Instant)>, read: impl Iterator<Item = (Vec<String>, Instant)>, take: impl FnOnce(Duration) -> Option<(P, Instant)>, mut ask: impl FnMut(P, Instant, Vec<String>)) -> Vec<Picked> {
        if self.map != t.world.region.id {
            *self = Looks { map: t.world.region.id, waiting: self.waiting, ..Looks::default() };
        }
        let metre = t.world.region.metre;
        let place = |when: Instant| t.trail.at(when).filter(|s| s.map == t.world.region.id);
        for (down, when) in changes {
            // (never counted for the log: the player's keys are nobody's business)
            self.pickups.step(down, place(when).map(|s| s.at), metre, when);
        }
        self.pickups.pass(t.trail.last().filter(|s| s.map == t.world.region.id).map(|s| (s.when, s.at)), metre, t.now);
        for r in read {
            self.waiting = self.waiting.saturating_sub(1);
            self.read.push_back(r);
        }
        // (a talk or a door takes the prompts off the screen, and the minimap a moment later: what a picture shows counts
        // once the minimap was seen for a while after it)
        let seen = *self.seen.get_or_insert(t.now);
        self.seen = t.up.or(self.seen);
        let blank = after(t.now, seen) <= BLANK;
        let covered = t.up.is_none() && !blank;
        if covered {
            self.pickups.covered(seen - Duration::from_millis(HOLDS as u64), t.now);
        }
        let mut picked = vec![];
        while let Some((names, taken)) = self.read.pop_front_if(|r| covered || t.up.is_some_and(|up| after(up, r.1) >= HOLDS)) {
            picked.extend(self.pickups.read(&names, taken, place(taken).map(|s| s.at), metre));
            let left = self.pickups.lapsed.iter().filter(|l| l.1 == taken).map(|l| l.0.name.clone()).collect();
            self.glimpses.push(Glimpse { taken, names, nowhere: self.pickups.way.at(taken).is_none(), left });
        }
        for p in &mut picked {
            p.height = place(p.when).and_then(|s| s.height);
        }
        // (missed for a look the minimap is there all the same: a prompt on such a picture was there, and one that isn't
        // on it isn't gone for that)
        if (t.up.is_some() || blank) && let Some(every) = self.due(t.now, t.near) && let Some((picture, taken)) = take(every) {
            self.keep(picture, taken);
        }
        let around = |taken: Instant| place(taken).map(|s| around(t.world, s.at)).unwrap_or_default();
        while let Some((picture, taken)) = self.next() {
            // (what was there is looked for wherever the player is by now)
            let mut names = around(taken);
            let there = self.pickups.there.iter().chain(self.pickups.gone.iter().flat_map(|g| &g.prompts)).map(|p| &p.name);
            for n in there {
                if !names.contains(n) { names.push(n.clone()); }
            }
            ask(picture, taken, names);
        }
        // Beside something the game may offer the newest is read once a second whatever happens, as it says how high the
        // player is; and more often when something went lately: it may be back.
        let every = if self.pickups.gone.is_empty() { 1000.0 } else { 300.0 };
        if self.waiting == 0 && !self.kept.is_empty() && self.looked.is_none_or(|l| after(t.now, l) >= every) {
            self.looked = Some(t.now);
            let names = self.kept.back().map(|k| around(k.1)).unwrap_or_default();
            if !names.is_empty() {
                self.kept.drain(..self.kept.len() - 1);
                if let Some((picture, taken)) = self.send() {
                    ask(picture, taken, names);
                }
            }
        }
        picked
    }

    /// What the pictures counted since this was last asked showed.
    pub fn glimpses(&mut self) -> Vec<Glimpse> {
        std::mem::take(&mut self.glimpses)
    }

    /// Whether it is time for a picture, and how often one is wanted now: at every turn just after the button was
    /// pressed, seldom where there is nothing to pick up.
    fn due(&mut self, now: Instant, near: bool) -> Option<Duration> {
        let open = self.pickups.open() || self.pickups.waits(now);
        let every = match self.pickups.presses.last().map(|p| after(now, p.when)) {
            _ if !near && !open => 250.0,
            Some(ago) if ago <= 150.0 => 33.0,
            Some(ago) if ago <= 500.0 => 66.0,
            _ => 100.0,
        };
        // (a turn comes a little sooner or later)
        if self.asked.is_some_and(|a| after(now, a) < every - 6.0) {
            return None;
        }
        self.asked = Some(now);
        Some(Duration::from_secs_f64(every / 1e3))
    }

    /// A picture taken then is kept, unless it is one had before.
    fn keep(&mut self, picture: P, taken: Instant) {
        if self.kept.back().map(|k| k.1).or(self.sent).is_some_and(|last| taken <= last) {
            return;
        }
        if self.kept.len() >= 5 {
            self.kept.pop_front();
        }
        self.kept.push_back((picture, taken));
    }

    /// The next one a press wants read: from before the press the newest only, then each one.
    fn next(&mut self) -> Option<(P, Instant)> {
        // (no more than two at once with the reader: the others can wait here)
        if self.waiting >= 2 {
            return None;
        }
        while let (Some(a), Some(b)) = (self.kept.front(), self.kept.get(1)) && !self.pickups.follows(a.1) && self.pickups.presses.iter().any(|p| b.1 <= p.when) {
            self.kept.pop_front();
        }
        if self.kept.front().is_some_and(|k| self.pickups.wants(k.1)) { self.send() } else { None }
    }

    fn send(&mut self) -> Option<(P, Instant)> {
        let k = self.kept.pop_front()?;
        self.sent = Some(k.1);
        self.waiting += 1;
        Some(k)
    }
}

/// The game's pick-up button: F, or Y on a controller (one the game sees as an Xbox pad). In the game's own files both
/// are fixed to "Interact" (the test `the_pick_up_button`).
#[derive(Default)]
pub struct Button {
    down: bool,
    looked: Option<Instant>,
}

/// Its changes, down or up, each with its own time: noted by the watch of the keys (main.rs `keys`), which looks nearly
/// three times as often as the follower turns, and taken up by the follower at its next turn. (Added up over a turn, up to
/// 0.5.19, a button pressed ten times a second looked like one held down.)
static CHANGES: std::sync::Mutex<Vec<(bool, Instant)>> = std::sync::Mutex::new(vec![]);
/// When it went down last.
static DOWN: std::sync::Mutex<Option<Instant>> = std::sync::Mutex::new(None);

impl Button {
    /// One look of the watch of the keys, the controller's buttons given. Whether it went down since the last one.
    pub fn look(&mut self, pad: u32, now: Instant) -> bool {
        let new = self.changes(f_key(), pad & crate::pads::Y != 0, now);
        let down = new.iter().any(|c| c.0);
        if !new.is_empty() {
            if new.iter().any(|c| c.0) {
                *DOWN.lock().unwrap() = Some(now);
            }
            let mut all = CHANGES.lock().unwrap();
            // (nobody takes them up while the game's ticks are switched off)
            all.retain(|c| now.saturating_duration_since(c.1) < Duration::from_secs(1));
            all.extend(new);
        }
        down
    }

    /// What changed since the last look, by what Windows says of F and whether Y is down.
    fn changes(&mut self, state: i16, y: bool, now: Instant) -> Vec<(bool, Instant)> {
        let since = self.looked.replace(now).map(|l| now.saturating_duration_since(l));
        let down = state < 0 || y;
        match (std::mem::replace(&mut self.down, down), down) {
            (false, true) => vec![(true, now)],
            (true, false) => vec![(false, now)],
            // (only from up to up: a key held down is pressed again and again, as Windows has it)
            (false, false) if f_said(state, since) => vec![(true, now), (false, now)],
            _ => vec![],
        }
    }
}

/// The button's changes since this was last asked, none older than a second.
pub fn changes(now: Instant) -> Vec<(bool, Instant)> {
    let mut all = std::mem::take(&mut *CHANGES.lock().unwrap());
    all.retain(|c| now.saturating_duration_since(c.1) < Duration::from_secs(1));
    all
}

/// When the button went down last.
pub fn down() -> Option<Instant> {
    *DOWN.lock().unwrap()
}

/// The pickups told of in these last seconds, and the pins marked for each: one told of twice, or by two witnesses, is one.
#[derive(Default)]
pub struct Ledger {
    heard: Vec<Heard>,
    /// The first one first.
    asked: Vec<Asked>,
    /// What was picked up last, if nothing was marked for it.
    loose: Option<Loose>,
    /// When the pick-up button went down last, and where the player was.
    button: Option<Pushed>,
}

type Pushed = (Instant, &'static crate::world::Region, P2);

/// Something picked up that nothing was marked for: it can't be marked (`Pin::loose`), or the player had gone on, or it isn't
/// sure which it was. On which map, its pin's key, and when.
struct Loose {
    map: &'static str,
    key: String,
    when: Instant,
}

/// The shortcut pressed, and what it comes to not known yet: on which map, with the player where, and until when it waits.
struct Asked {
    map: &'static str,
    at: Option<P2>,
    when: Instant,
    until: Instant,
    /// When the pick-up button had gone down last, and where.
    down: Option<Pushed>,
}

/// What a press of the shortcut comes to.
pub enum Shortcut {
    /// It was for something picked up that this program has marked by itself.
    Had,
    /// It was for this pin, picked up a moment ago: one that can't be marked. Nothing is marked for it, no neighbour either.
    Loose(usize),
    /// These pins are to be marked, pressed with the player there (None: that isn't known).
    Mark(Option<P2>, Vec<usize>),
}

struct Heard {
    map: &'static str,
    /// The same map: its places are on it (`Ledger::bring`).
    on: &'static crate::world::Region,
    /// Who told of it, with the time they gave.
    told: Vec<(By, Instant)>,
    /// When it was picked up: a press of the shortcut since can be meant for it. (The game's list tells of it later.)
    from: Instant,
    names: Vec<String>,
    at: P2,
    /// The pins marked for it, by their keys: their numbers are others once the map is read anew.
    marked: Vec<String>,
    /// When they were, if nobody but this program did.
    itself: Option<Instant>,
    /// None is, for it isn't sure yet what it was.
    open: bool,
}

/// What is to be done about a pickup told of: pins to mark, pins marked for what was none after all; and for the log why
/// there is neither (nothing to say: it was seen to before).
#[derive(Debug, Default, PartialEq)]
pub struct Do {
    pub mark: Vec<usize>,
    pub unmark: Vec<usize>,
    /// What it was, if that can't be marked.
    pub loose: Option<usize>,
    pub why: &'static str,
}

/// Two witnesses tell of one pickup with times no further apart than this (milliseconds): a dig is seen when it begins,
/// and its loot 1.4 s later.
const APART: f64 = 3000.0;
/// The game offers what is this near (metres), the place told being off by some.
const OFFERED: f64 = 4.0;
/// Of a pin the player marked themself and another of its name, the other was picked up only if it is nearer by more
/// than this (metres).
const NEARER: f64 = 1.0;
/// The shortcut pressed so soon after something picked up was marked by itself (milliseconds) was meant for that; once,
/// and again only pressed twice at once.
const HABIT: f64 = 2000.0;
/// So long after something picked up that can't be marked (milliseconds) the shortcut pressed beside it is for that: the player
/// sees its pin still there. (26 Dec 2026: 23 s after the coins of a bottle it marked the challenger next to it.)
const WONDERS: f64 = 30_000.0;
const TWICE_AT_ONCE: f64 = 400.0;
/// The pick-up button down so long after a pickup (milliseconds), nearer to another thing, was for that.
const AGAIN: f64 = 1000.0;
/// So long after a pickup (milliseconds) the player may be as far on as they can run; and the shortcut is for it though its
/// pin isn't shown.
const RUNS_ON: f64 = 3000.0;
const UNSEEN: f64 = 5000.0;
/// But so long after the pick-up button (milliseconds), with the player nearer to a clay pot, it is for that: they went on to
/// it and broke it.
const ONWARD: f64 = 1000.0;
/// What was picked up is told of so long after the button was pressed, nearly always, and of two things side by side which
/// it was so many milliseconds after: the shortcut pressed in between waits for it.
const TOLD: Duration = Duration::from_millis(1200);
const SETTLED: f64 = 2700.0;

impl Heard {
    /// Whether the shortcut pressed `then` was meant for this: picked up before, and marked by itself just before or since.
    fn meant(&self, map: &str, then: Instant) -> bool {
        same_world(self.map, map) && self.from <= then && self.itself.is_some_and(|t| after(then, t) <= HABIT)
            && self.told.iter().all(|t| t.0 != By::Marked || after(then, t.1).abs() <= TWICE_AT_ONCE)
    }

    /// Whether the shortcut was pressed for a clay pot or an Amber since: for `pin`, which it would mark, nearer to where the player was by
    /// then.
    fn left(&self, world: &crate::world::World, asked: &Asked, pin: usize) -> bool {
        let far = |i: usize| asked.at.map_or(f64::MAX, |at| far((f64::from(world.pins[i].x), f64::from(world.pins[i].y)), at));
        by_itself(&world.pins[pin]) && after(asked.when, self.told[0].1) >= ONWARD
            && self.marked.iter().filter_map(|k| world.pins.iter().position(|q| q.key == *k)).all(|own| far(pin) < far(own))
    }
}

/// The game's list marks a clay pot only this near to the player (metres): a team-mate's further off shows its loot here too.
/// (Made-up walks with a team-mate about, walks.rs: of the pots it was sure of 8 in 548 still stood.)
pub const POT_NEAR: f64 = 6.0;

/// A clay pot is broken and never picked up: it has no prompt, and nothing but the shortcut and the game's list of pickups
/// marks it.
pub fn breaks(pin: &crate::world::Pin) -> bool {
    pin.key.split_once('@').is_some_and(|(id, _)| ["source:clay_pot", "source:ornate_clay_pot"].contains(&id))
}

/// What the player doesn't take by the button: a clay pot, or a Lumin Amber, walked through.
pub fn by_itself(pin: &crate::world::Pin) -> bool {
    breaks(pin) || pin.layer == "ambers"
}

/// A cave's map and that of the world it is in: a thing on both has one key and one mark (route.rs).
fn same_world(a: &str, b: &str) -> bool {
    a == b || crate::route::world_of(a) == crate::route::world_of(b)
}

impl Ledger {
    /// The player has come to this map: what was heard of on another of the same world is on this one from now on.
    fn bring(&mut self, world: &crate::world::World) {
        let map = world.region.id;
        for h in self.heard.iter_mut().filter(|h| h.map != map && same_world(h.map, map)) {
            h.at = world.region.to_art(h.on.to_game(h.at));
            (h.map, h.on) = (map, world.region);
        }
        if let Some(l) = self.loose.as_mut().filter(|l| same_world(l.map, map)) {
            l.map = map;
        }
    }

    /// The pick-up button went down `when`, with the player at `at`.
    pub fn button(&mut self, world: &crate::world::World, at: Option<P2>, when: Instant) {
        if self.button.is_none_or(|b| b.0 != when) {
            self.button = at.map(|at| (when, world.region, at));
        }
    }

    #[cfg(test)]
    pub fn hear(&mut self, world: &crate::world::World, p: &Picked, known: Option<f32>, marked: impl Fn(usize) -> bool, now: Instant) -> Do {
        self.hear_with(world, p, known, marked, |_| false, now)
    }

    /// `known`: how high the player was. `marked`: whether a pin is marked, or can't be; `away`: one that may be there again
    /// (Route::is_away). `now`: when what is to be marked is marked.
    pub fn hear_with(&mut self, world: &crate::world::World, p: &Picked, known: Option<f32>, marked: impl Fn(usize) -> bool, away: impl Fn(usize) -> bool, now: Instant) -> Do {
        self.bring(world);
        let nothing = |why| Do { why, ..Do::default() };
        // (what can't be marked may still be what was picked up: then nothing is marked for it)
        let marked = |i: usize| !world.pins[i].loose() && marked(i);
        // (all that it can have been is back, and was told of as that)
        if p.names.is_empty() {
            return Do::default();
        }
        self.heard.retain(|h| after(p.when, h.told[0].1) < 10_000.0);
        let (map, me) = (world.region.id, (p.by, p.when));
        // (its prompt is back: it wasn't picked up)
        if p.sure == Sure::Not && self.loose.as_ref().is_some_and(|l| l.map == map && l.when == p.when) {
            self.loose = None;
        }
        let apart = |h: &Heard| after(p.when, h.told[0].1).abs();
        let i = self.heard.iter().position(|h| h.map == map && h.told.contains(&me)).unwrap_or_else(|| {
            // the nearest in time that only the other witness told of, or a new one (what the game's list told of is marked: whether
            // this is the same one goes by its place, `theirs`. Of two daisies side by side, taken one after the other, the
            // second was had for the first)
            let other = (0..self.heard.len()).filter(|&i| { let h = &self.heard[i]; h.map == map && h.told[0].0 != By::Marked && !(h.told[0].0 == By::Loot && !h.marked.is_empty()) && h.told.iter().all(|t| t.0 != p.by) && apart(h) <= APART && h.names.iter().any(|n| p.names.iter().any(|m| like(n, m))) })
                .min_by(|&a, &b| apart(&self.heard[a]).total_cmp(&apart(&self.heard[b])));
            if let Some(i) = other { self.heard[i].told.push(me) } else { self.heard.push(Heard { map, on: world.region, told: vec![me], from: p.when, names: vec![], at: p.at, marked: vec![], itself: None, open: false }) }
            other.unwrap_or(self.heard.len() - 1)
        });
        // (what somebody else marked around then is the very thing)
        let i = if p.sure == Sure::Not || !self.heard[i].marked.is_empty() { i } else { self.theirs(i, world, p, known, &marked) };
        let h = &mut self.heard[i];
        h.names.clone_from(&p.names);
        let had: Vec<usize> = h.marked.iter().filter_map(|k| world.pins.iter().position(|q| q.key == *k)).collect();
        // the pins each of its names can mean here
        let can = |at: P2, went: f64, marked: &dyn Fn(usize) -> bool| {
            let mut can: Vec<Vec<usize>> = vec![];
            for n in &p.names {
                let mut pins = picked(world, std::slice::from_ref(n), at, went, known, marked);
                // (one of the name that is back, where no unmarked one can have been offered: its mark is made anew, and none is
                // made for one further off. Beside an unmarked one it is likelier gone still.)
                let again = picked(world, std::slice::from_ref(n), at, went, known, |i| !away(i) || says(world, i) != Some(n));
                if again.first().is_some_and(|&b| pins.first().is_none_or(|&i| reached(world, i, at, known) > OFFERED && reached(world, b, at, known) + NEARER < reached(world, i, at, known))) {
                    pins = again;
                }
                if !pins.is_empty() && !can.contains(&pins) {
                    can.push(pins);
                }
            }
            can
        };
        if p.sure == Sure::Not {
            h.open = false;
            let Some(&one) = had.first() else { return Do::default() };
            if h.told.iter().any(|t| t.0 != p.by && t.0 != By::Marked) {
                return nothing("its prompt is back, but the other witness saw it taken");
            }
            // (the player went on, and has come to another of the name: it is that one's prompt)
            let off = |i: usize, at: P2| far((f64::from(world.pins[i].x), f64::from(world.pins[i].y)), at) / world.region.metre;
            let next = |i: usize| !marked(i) && off(i, p.at) <= OFFERED && off(i, p.at) < off(i, h.at);
            // (a chest or an egg: of a plant found only once here others grow back)
            let once = !world.pins.iter().any(|q| q.kind == world.pins[one].kind && q.respawn.is_some_and(|s| s < crate::world::NEVER));
            if p.went > STILL && !once && !can(p.at, 0.0, &|i| !next(i)).is_empty() {
                return nothing("another of its name is there");
            }
            // (somebody else marked it too: it stays so, and the next press may be the one that takes it)
            if let Some(t) = h.told.iter().position(|t| t.0 == By::Marked) {
                let theirs = Heard { map, on: world.region, told: vec![h.told.remove(t)], from: h.from, names: h.names.clone(), at: h.at, marked: std::mem::take(&mut h.marked), itself: None, open: false };
                self.heard.push(theirs);
                return Do::default();
            }
            h.marked.clear();
            h.itself = None;
            return Do { unmark: had, ..Do::default() };
        }
        if had.first().is_some_and(|&i| says(world, i).is_some_and(|s| p.names.iter().any(|n| alike(n, s) > 0.0))) {
            return Do::default();
        }
        let mut can = can(h.at, p.went, &marked);
        let mut mark = if p.sure == Sure::Yes || p.sure == Sure::One && can.len() == 1 { can.drain(..).next().unwrap_or_default() } else { vec![] };
        let first = mark.first().copied();
        mark.retain(|&i| !world.pins[i].loose());
        let loose = first.filter(|_| mark.is_empty());
        h.marked = mark.iter().map(|&i| world.pins[i].key.clone()).collect();
        (h.itself, h.open) = ((!mark.is_empty()).then_some(now), mark.is_empty() && p.sure != Sure::Yes);
        // (marked by the player's hand or by the game's own tick too: that stays, whatever the prompt says it was)
        let theirs = h.told.iter().position(|t| t.0 == By::Marked).filter(|_| !had.is_empty()).map(|t| Heard { map, on: world.region, told: if h.told.len() > 1 { vec![h.told.remove(t)] } else { vec![h.told[t]] },
            from: h.from, names: h.names.clone(), at: h.at, marked: had.iter().map(|&i| world.pins[i].key.clone()).collect(), itself: None, open: false });
        let unmark = if theirs.is_some() { vec![] } else { had };
        // (one that stands there still for the player: they had gone on, or it can have been several. The nearest is as good
        // as any: a press is for it, and for no neighbour of another name)
        let left = || p.names.iter().find_map(|n| picked(world, std::slice::from_ref(n), h.at, 0.0, known, &marked).first().copied());
        if let Some(i) = loose.or_else(|| if mark.is_empty() { left() } else { None }) {
            self.loose = Some(Loose { map, key: world.pins[i].key.clone(), when: p.when });
        } else if (!mark.is_empty() || !can.is_empty()) && self.loose.as_ref().is_some_and(|l| after(p.when, l.when) >= 0.0) {
            // (something else was picked up since: a press is for that)
            self.loose = None;
        }
        self.heard.extend(theirs);
        let why = if !mark.is_empty() || !unmark.is_empty() { "" } else if loose.is_some() { "the nearest of its name is none that can be marked" } else if p.sure == Sure::Yes || can.is_empty() { "no pin beside the player to mark" } else { "not sure enough to mark one" };
        Do { mark, unmark, loose, why }
    }

    /// Whether a prompt told of a pickup in this time that wasn't this pin's: another name, or marked as another pin.
    pub fn told_of_another(&mut self, world: &crate::world::World, pin: usize, from: Instant, to: Instant) -> bool {
        self.bring(world);
        let name = says(world, pin);
        self.heard.iter().filter(|h| h.map == world.region.id && h.told.iter().any(|t| t.0 == By::Prompt && (from..=to).contains(&t.1)))
            .any(|h| if h.marked.is_empty() { !h.names.iter().any(|n| name.is_some_and(|s| like(n, s))) } else { !h.marked.contains(&world.pins[pin].key) })
    }

    /// Something else marked these pins, with the player at `at`: by the shortcut, on the map, or the game's green tick. A
    /// pickup told of around then is of the very same thing, and marks no second one.
    pub fn marked(&mut self, world: &crate::world::World, pins: &[usize], at: P2, now: Instant) {
        self.heard.retain(|h| after(now, h.told[0].1) < 10_000.0);
        let Some(name) = pins.first().and_then(|&i| says(world, i)) else { return };
        let marked = pins.iter().map(|&i| world.pins[i].key.clone()).collect();
        self.heard.push(Heard { map: world.region.id, on: world.region, told: vec![(By::Marked, now)], from: now, names: vec![name.into()], at, marked, itself: None, open: false });
    }

    /// The game's list of pickups told that something was picked up at `pressed` that it marks nothing for, this pin's: a press
    /// of the shortcut just after is for that, and for no neighbour, though its prompt was missed.
    pub fn listed_unmarked(&mut self, world: &crate::world::World, pin: usize, pressed: Instant) {
        self.bring(world);
        // (unless something was picked up after it)
        let since = self.heard.iter().any(|h| !h.marked.is_empty() && after(h.from, pressed) > 0.0) || self.loose.as_ref().is_some_and(|l| after(l.when, pressed) > 0.0);
        if let Some(p) = world.pins.get(pin).filter(|_| !since) {
            self.loose = Some(Loose { map: world.region.id, key: p.key.clone(), when: pressed });
        }
    }

    /// The game's list of pickups told that these pins of one thing were picked up at `pressed`, seen there first `when`, and
    /// they are marked for it `now`: the prompt telling of it marks no second one, before or after, and a press of the shortcut just after is
    /// meant for it.
    pub fn listed(&mut self, world: &crate::world::World, pins: &[usize], pressed: Instant, when: Instant, now: Instant) {
        self.bring(world);
        self.heard.retain(|h| after(now, h.told[0].1) < 10_000.0);
        let Some((&i, name)) = pins.first().and_then(|i| Some((i, says(world, *i)?))) else { return };
        let marked: Vec<String> = pins.iter().map(|&i| world.pins[i].key.clone()).collect();
        let map = world.region.id;
        // (something else was picked up since: a press is for that)
        if self.loose.as_ref().is_some_and(|l| after(pressed, l.when) > 0.0 || l.map == map && marked.contains(&l.key)) {
            self.loose = None;
        }
        // The prompt told of it, and nothing was marked for that: of several the one pressed nearest to it, and none pressed
        // clearly nearer to another of its name.
        let off = |i: usize, at: P2| far((f64::from(world.pins[i].x), f64::from(world.pins[i].y)), at) / world.region.metre;
        let first = |at: P2| (0..world.pins.len()).filter(|&j| says(world, j) == Some(name)).map(|j| off(j, at)).fold(f64::MAX, f64::min);
        let told = self.heard.iter_mut().filter(|h| h.map == map && h.marked.is_empty() && h.told.iter().all(|t| t.0 == By::Prompt) && after(when, h.told[0].1).abs() <= APART
            && h.names.iter().any(|n| like(n, name)) && off(i, h.at) <= first(h.at) + NEARER);
        if let Some(h) = told.min_by(|a, b| off(i, a.at).total_cmp(&off(i, b.at)).then(after(when, a.told[0].1).abs().total_cmp(&after(when, b.told[0].1).abs()))) {
            h.told.push((By::Loot, when));
            (h.marked, h.itself, h.open) = (marked, Some(now), false);
            return;
        }
        let at = (f64::from(world.pins[i].x), f64::from(world.pins[i].y));
        self.heard.push(Heard { map, on: world.region, told: vec![(By::Loot, when)], from: pressed, names: vec![name.into()], at, marked, itself: Some(now), open: false });
    }

    /// A pickup nothing is marked for (`i`): what somebody else, or the game's list, marked around that time, if that was it, is taken as its
    /// mark. Where another pin of its name lies clearly nearer to where the button was pressed, it was that one. Says
    /// where the pickup is by then.
    fn theirs(&mut self, i: usize, world: &crate::world::World, p: &Picked, known: Option<f32>, marked: impl Fn(usize) -> bool) -> usize {
        let off = |i: usize| far((f64::from(world.pins[i].x), f64::from(world.pins[i].y)), p.at) / world.region.metre;
        let found = (0..self.heard.len()).filter(|&t| {
            let h = &self.heard[t];
            let names: Vec<String> = p.names.iter().filter(|m| h.names.iter().any(|n| like(n, m))).cloned().collect();
            if h.map != world.region.id || !matches!(h.told[0].0, By::Marked | By::Loot) || after(p.when, h.told[0].1).abs() > APART || names.is_empty() {
                return false;
            }
            let pins: Vec<usize> = h.marked.iter().filter_map(|k| world.pins.iter().position(|q| q.key == *k)).collect();
            let first = picked(world, &names, p.at, p.went, known, |i| marked(i) && !pins.contains(&i)).first().copied();
            pins.first().zip(first).is_some_and(|(&own, first)| pins.contains(&first) || off(own) <= off(first) + NEARER)
        }).min_by(|&a, &b| after(p.when, self.heard[a].told[0].1).abs().total_cmp(&after(p.when, self.heard[b].told[0].1).abs()));
        let Some(t) = found else { return i };
        let theirs = self.heard.remove(t);
        let i = i - usize::from(t < i);
        self.heard[i].told.extend(theirs.told);
        (self.heard[i].marked, self.heard[i].itself) = (theirs.marked, theirs.itself);
        i
    }

    /// Whether something picked up on this map was marked by itself a moment ago: the shortcut pressed now is meant for that.
    pub fn just(&self, map: &str, now: Instant) -> bool {
        self.heard.iter().any(|h| h.meant(map, now))
    }

    /// What was picked up a moment ago with nothing marked for it, the player at `at` still beside it: the shortcut pressed
    /// `then` is for that, and for no neighbour. `shown`: whether a pin is on the map (just after the pickup it needn't be);
    /// `marked`: whether it is marked.
    pub fn loose(&self, world: &crate::world::World, at: Option<P2>, then: Instant, shown: impl Fn(usize) -> bool, marked: impl Fn(usize) -> bool) -> Option<usize> {
        let l = self.loose.as_ref().filter(|l| same_world(l.map, world.region.id) && (0.0..=WONDERS).contains(&after(then, l.when)))?;
        let i = world.pins.iter().position(|p| p.key == l.key)?;
        let since = after(then, l.when);
        // (still running on just after)
        let reach = if since <= RUNS_ON { STAYED } else { REACH };
        (!marked(i) && (shown(i) || since <= UNSEEN) && far((f64::from(world.pins[i].x), f64::from(world.pins[i].y)), at?) <= reach * world.region.metre).then_some(i)
    }

    /// The shortcut pressed with the player at `at`. When the pick-up button went `down` just before, it waits for what
    /// comes of that. (Pressed again while it waits, it is for the same, unless the player has gone on: to the next one.)
    pub fn press(&mut self, world: &crate::world::World, at: Option<P2>, down: Option<Instant>, now: Instant) {
        let map = world.region.id;
        if self.asked.iter().all(|a| a.map != map || a.at.zip(at).is_some_and(|(a, b)| far(a, b) > OFFERED * world.region.metre)) {
            self.asked.push(Asked { map, at, when: now, until: down.map_or(now, |d| d + TOLD), down: self.button.filter(|b| b.0 <= now) });
        }
    }

    /// The map the shortcut was pressed on, while that waits: the player may have gone on into a cave since.
    pub fn pressed_on(&self) -> Option<&'static str> {
        self.asked.first().map(|a| a.map)
    }

    /// What the shortcut's press (the first that waits) comes to, told once. What it was for stays marked then, though its
    /// prompt may come back. `world`: the one it was pressed on (`pressed_on`; with any other it comes to nothing).
    /// `beside`: the pins it marks with the player at a place; `target`: the route's; `shown`: whether a pin is on the
    /// map; `marked`: whether it is marked.
    pub fn shortcut(&mut self, world: &crate::world::World, now: Instant, target: Option<usize>, shown: impl Fn(usize) -> bool, marked: impl Fn(usize) -> bool, beside: impl Fn(P2) -> Vec<usize>) -> Option<Shortcut> {
        self.bring(world);
        let map = world.region.id;
        // (told of, but not which of two things side by side it was: that is known once one of them is offered again)
        let open = |a: &Asked| self.heard.iter().any(|h| h.map == map && h.open && h.told[0].1 <= a.when && after(now, h.told[0].1) <= SETTLED);
        self.asked.first().filter(|a| a.map != map || now >= a.until && !open(a) || self.heard.iter().any(|h| h.meant(map, a.when)))?;
        let asked = self.asked.remove(0);
        if asked.map != map {
            return Some(Shortcut::Mark(None, vec![]));
        }
        let pins = asked.at.map_or(vec![], beside);
        // (not for what was picked up when the route leads to another thing beside them; nor when they are clearly nearer to
        // one, and it is one the game takes without the button, or that went down again since, nearer to it too)
        let off = |i: usize| asked.at.map_or(f64::MAX, |at| far((f64::from(world.pins[i].x), f64::from(world.pins[i].y)), at));
        // (where the button went down for the second time, as this map has it)
        let again = self.loose.as_ref().zip(asked.down).filter(|(l, d)| after(d.0, l.when) >= AGAIN && same_world(d.1.id, map)).map(|(_, d)| world.region.to_art(d.1.to_game(d.2)));
        let from = |i: usize, at: P2| far((f64::from(world.pins[i].x), f64::from(world.pins[i].y)), at);
        let loose = self.loose(world, asked.at, asked.when, &shown, &marked).filter(|&l| pins.first().is_none_or(|&i|
            target != Some(i) && (off(i) >= off(l) || !by_itself(&world.pins[i])
                && (again.is_none_or(|at| from(i, at) >= from(l, at)) || off(i) + NEARER * world.region.metre >= off(l)))));
        let had = self.heard.iter_mut().filter(|h| h.meant(map, asked.when)).max_by_key(|h| h.itself);
        let Some(h) = had.filter(|h| pins.first().is_none_or(|&i| !h.left(world, &asked, i))) else {
            return Some(match loose {
                None => Shortcut::Mark(asked.at, pins),
                Some(l) if world.pins[l].loose() => Shortcut::Loose(l),
                Some(l) => {
                    let near: Vec<usize> = (0..world.pins.len()).filter(|&i| !marked(i) && !world.pins[i].loose()).collect();
                    Shortcut::Mark(asked.at, with(world, l, &near))
                }
            });
        };
        if h.told.iter().all(|t| t.0 != By::Marked) {
            h.told.push((By::Marked, asked.when));
        }
        Some(Shortcut::Had)
    }
}

/// What Windows says of F (the game's own key for picking up): held down now, or tapped between this look and the last
/// one, `since` ago (the lowest bit: pressed since it was last asked for). After a pause that tap may be of long ago,
/// a letter written elsewhere: not counted.
fn f_said(state: i16, since: Option<Duration>) -> bool {
    state < 0 || state & 1 != 0 && since.is_some_and(|s| s < Duration::from_millis(250))
}

fn f_key() -> i16 {
    #[cfg(windows)]
    unsafe {
        return windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState(0x46);
    }
    #[cfg(not(windows))]
    0
}

/// What the game's prompt says at a pin: the game's own name of what lies there ("Elite Egg" at an Incredible Egg,
/// "Helmut’s Gift of Thanks" at a chest: World::said), else its kind's. Nothing at an Aniimo or a teleport.
pub fn says(world: &crate::world::World, i: usize) -> Option<&str> {
    let p = world.pins.get(i)?;
    let kind = world.kinds[p.kind].name.as_str();
    world.said.get(&i).map(String::as_str).or_else(|| ["items", "eggs", "ambers"].contains(&p.layer.as_str()).then_some(if kind == crate::world::DIG { "Dig" } else { kind }))
}

/// Things this near in height (metres) can be offered together: they are on one level.
const LEVEL: f32 = 3.0;
/// Counted as so many metres further off: a pin marked already (the game offers nothing twice, but a mark may be wrong),
/// and one on another level than the player was last known on (they may have dropped to it).
const MARKED: f64 = 4.0;
const ELSEWHERE: f64 = 3.0;

/// How high the player is by what the prompts name (the owner's idea, 22 Dec 2026): the game offers only what is beside
/// them, so they are as high as it. Where things of these names lie at different heights within reach, it is the
/// nearest match (the owner's word, 24 Dec 2026): the level on which all that is offered lies nearest to the player, what
/// is `marked` already and what is not as high as they were (`known`) counted as further off. None where nothing within
/// reach has any of the names.
pub fn height(world: &crate::world::World, names: &[String], at: P2, known: Option<f32>, marked: impl Fn(usize) -> bool) -> Option<f32> {
    let reach = REACH + 3.0;
    let near: Vec<(&str, f32, f64)> = world.pins.iter().enumerate()
        .map(|(i, p)| (i, p, (f64::from(p.x) - at.0).hypot(f64::from(p.y) - at.1) / world.region.metre)).filter(|n| n.2 <= reach)
        .filter_map(|(i, p, far)| Some((says(world, i)?, p.height?, far + if marked(i) { MARKED } else { 0.0 }))).collect();
    // each name's: those it is likest to
    let of: Vec<Vec<(f32, f64)>> = names.iter().map(|name| {
        let best = near.iter().map(|n| alike(name, n.0)).fold(0.0, f64::max);
        near.iter().filter(|n| best > 0.0 && alike(name, n.0) >= best).map(|n| (n.1, n.2)).collect()
    }).filter(|c: &Vec<_>| !c.is_empty()).collect();
    of.iter().flatten().map(|&(h, _)| {
        let far: f64 = of.iter().map(|c| c.iter().filter(|o| (o.0 - h).abs() <= LEVEL).map(|o| o.1).fold(reach + MARKED, f64::min)).sum();
        // (of those on one level the nearest one's own height)
        let own = of.iter().flatten().filter(|o| o.0 == h).map(|o| o.1).fold(f64::MAX, f64::min);
        (far + if known.is_some_and(|k| (k - h).abs() > LEVEL * 2.0) { ELSEWHERE } else { 0.0 }, own, h)
    }).min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1))).map(|b| b.2)
}

/// What is there again by what the prompts name to a player at `at`: of the pins that are `away` (marked, and nobody knows when
/// they come back) the nearest of a name, where more prompts say it than others here can. All of them near enough to be
/// offered; the others are the unmarked ones, and those marked whose own prompt may be up `still` (Had::still).
pub fn seen_again(world: &crate::world::World, names: &[String], at: P2, marked: impl Fn(usize) -> bool, away: impl Fn(usize) -> bool, still: impl Fn(usize) -> bool) -> Vec<usize> {
    let mut back = vec![];
    for (n, name) in names.iter().enumerate().filter(|(n, name)| !names[..*n].contains(name)) {
        let prompts = names[n..].iter().filter(|m| *m == name).count();
        let off = |i: usize| far((f64::from(world.pins[i].x), f64::from(world.pins[i].y)), at);
        let near: Vec<usize> = (0..world.pins.len()).filter(|&i| off(i) <= OFFERED * world.region.metre && says(world, i) == Some(name)).collect();
        let others = near.iter().filter(|&&i| !marked(i) || !away(i) && still(i)).count();
        let mut gone: Vec<usize> = near.into_iter().filter(|&i| marked(i) && away(i)).collect();
        gone.sort_by(|&a, &b| off(a).total_cmp(&off(b)));
        back.extend(gone.into_iter().take(prompts.saturating_sub(others)));
    }
    back
}

/// What a prompt or the game's list told as picked up in the last minute (the pins' keys, and when): it has no prompt any more.
#[derive(Default)]
pub struct Had(Vec<(String, Instant)>);

impl Had {
    pub fn told(&mut self, world: &crate::world::World, pins: &[usize], now: Instant) {
        self.0.retain(|h| after(now, h.1) < 60_000.0);
        self.0.extend(pins.iter().map(|&i| (world.pins[i].key.clone(), now)));
    }

    /// Not picked up after all, or marked or unmarked by the player since.
    pub fn forget(&mut self, world: &crate::world::World, pins: &[usize]) {
        self.0.retain(|h| pins.iter().all(|&i| world.pins[i].key != h.0));
    }

    /// Whether the prompt of a pin marked `ago` seconds ago may be up still. (Told as picked up it counts for 3 s more: that
    /// its prompt came back is known up to 2.2 s later.)
    pub fn still(&self, world: &crate::world::World, i: usize, ago: Option<u64>, now: Instant) -> bool {
        ago.is_some_and(|s| s < 60) && !self.0.iter().any(|h| h.0 == world.pins[i].key && after(now, h.1) > 3000.0)
    }
}

/// How far a player goes from a thing (metres) for its place to be loaded anew as they come back, and the thing with it: what
/// stands in the world by itself (world.rs PLAIN), never what a puzzle sets out. None: not known to bring anything back
/// (asked of the owner, 26 Dec 2026: a Lunar Daisy, from well over 256 m off, where they were for 20 s and more).
pub const LOADED_ANEW: Option<f64> = None;

/// Whether something the game's prompts name that isn't `marked` yet lies about the player at `at`, as far as `around`
/// looks: the prompts are worth a closer watch there.
pub fn near(world: &crate::world::World, at: P2, marked: impl Fn(usize) -> bool) -> bool {
    world.pins.iter().enumerate().any(|(i, p)| far((f64::from(p.x), f64::from(p.y)), at) <= (REACH + 3.0) * world.region.metre && !marked(i) && says(world, i).is_some())
}

/// The names the game's prompts may show a player at `at`: of what lies within reach, and a little further (the place
/// is told to a metre or two, and a runner is on their way), each once.
pub fn around(world: &crate::world::World, at: P2) -> Vec<String> {
    let reach = (REACH + 3.0) * world.region.metre;
    let mut near: Vec<(f64, usize)> = world.pins.iter().enumerate().map(|(i, p)| ((f64::from(p.x) - at.0).hypot(f64::from(p.y) - at.1), i)).filter(|n| n.0 <= reach).collect();
    near.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut names: Vec<String> = vec![];
    for name in near.into_iter().filter_map(|(_, i)| says(world, i)) {
        if !names.iter().any(|n| n == name) {
            names.push(name.into());
        }
    }
    // (each costs some 10 ms to look for)
    names.truncate(8);
    names
}

/// How alike a prompt's name and the same name drawn with the game's font are at least (words.rs): the right one was
/// 0.93 to 0.94 on a prompt of the owner's at three sizes, the likest of the game's 129 others 0.70 (22 Dec 2026).
const ALIKE: f64 = 0.82;
/// A longer name is meant when it is as alike as the shorter it begins with, but for this much.
const BESIDE: f64 = 0.06;
/// The size prompts are written in, and where across this part of the picture their names begin (1080p pixels). By four
/// pictures of play (26 Dec 2026); the game's interface file has it a twentieth smaller.
const WRITTEN: f64 = 21.84;
const BEGINS: std::ops::Range<usize> = 85..126;
/// A name wider than its room is written smaller, down to this, or on two lines where these fit larger. The room: its
/// width by the same pictures ("Pearl-Strung Blossom" is written 20.2 large, "Message in a Bottle", 198.8 wide, isn't
/// shrunk), its height by the file, with that twentieth: nobody has seen a prompt of two lines yet.
const SMALLEST: f64 = 16.8;
const ROOMS: [(f64, f64); 1] = [(199.5, 50.4)];

/// A name found on a prompt: how alike, how far down, what the game says for it and how wide that is in its full size.
struct Found<'a> {
    alike: f64,
    y: usize,
    name: &'a String,
    says: &'a str,
    wide: usize,
}

impl Found<'_> {
    /// Both fit one prompt, and this one is what it says. A name another begins with is there whenever that one is
    /// ("Champi orange" in "Champi orange anormal"): the longer is meant. And one half as long again, whatever it begins
    /// with: with a third of it not on the screen it would be alike by sqrt(2/3) at most, less than `ALIKE`.
    fn instead_of(&self, other: &Found) -> bool {
        self.y.abs_diff(other.y) <= 14 && (self.wide * 2 >= other.wide * 3 || self.wide > other.wide && self.says.starts_with(other.says) && self.alike > other.alike - BESIDE)
    }
}

/// A name as a prompt may show it: in its full size, or as it is fitted to the room there is.
fn written(font: &crate::words::Font, name: &str) -> Option<Vec<crate::words::Line>> {
    let mut ways: Vec<(f64, Vec<String>)> = vec![];
    for room in ROOMS {
        let way = font.fitted(name, (WRITTEN, SMALLEST), room)?;
        if !ways.iter().any(|w| w.1 == way.1 && (w.0 - way.0).abs() < 0.1) {
            ways.push(way);
        }
    }
    ways.iter().map(|(size, lines)| font.lines(&lines.iter().map(String::as_str).collect::<Vec<_>>(), *size, (5, 3))).collect()
}

/// The names of these the prompts show, each as often as it is there, the uppermost first: looked for as the game says
/// them in its language, and told in English. None when the font has not the letters of any of them.
pub fn shown(tongue: &crate::tongue::Tongue, m: &alogs_sanctum::cv::Mat, ui: f64, names: &[String]) -> Option<Vec<String>> {
    let font = tongue.font.as_ref()?;
    let lines: Vec<_> = names.iter().flat_map(|n| tongue.wordings(n).into_iter().map(move |w| (n, w))).filter_map(|(n, w)| { let (l, wide) = (written(font, &w)?, font.wide(&w, WRITTEN)?); Some((n, w, l, wide.ceil() as usize)) }).collect();
    if lines.is_empty() && !names.is_empty() {
        return None;
    }
    let gray = crate::words::Gray::of(m, 1.0 / ui.max(1.0));
    let mut all: Vec<Found> = lines.iter().flat_map(|(n, w, ways, wide)| ways.iter().flat_map(|l| gray.find(l, BEGINS, ALIKE)).map(move |f| Found { alike: f.0, y: f.2, name: n, says: w, wide: *wide })).collect();
    let meant: Vec<bool> = all.iter().map(|a| !all.iter().any(|b| b.instead_of(a))).collect();
    let mut at = meant.iter();
    all.retain(|_| *at.next().unwrap());
    // (one name a prompt: the likest; of two the game has one word for, the nearer, which comes first)
    all.sort_by(|a, b| b.alike.total_cmp(&a.alike));
    let mut kept: Vec<(usize, &String)> = vec![];
    for Found { y, name: n, .. } in all {
        if kept.iter().all(|k| k.0.abs_diff(y) > 14) {
            kept.push((y, n));
        }
    }
    kept.sort_by_key(|k| k.0);
    Some(kept.into_iter().map(|k| k.1.clone()).collect())
}

/// Which pins were picked up, of those not `marked` yet: of the first of these names that any pin within reach has, the
/// nearest to where F was pressed; and with it a pin of another kind for the very same thing (a Journal's page and the
/// chest that gives it, a hiding spot and its dig spot). What is found once only for a player who stayed by it (`went`,
/// metres). `known`: how high they were; what lies on another level is taken only where it is that much nearer. (One that
/// can't be marked, `Pin::loose`, is among them as long as `marked` doesn't say no to it.)
pub fn picked(world: &crate::world::World, names: &[String], at: P2, went: f64, known: Option<f32>, marked: impl Fn(usize) -> bool) -> Vec<usize> {
    let far = |i: usize| (f64::from(world.pins[i].x) - at.0).hypot(f64::from(world.pins[i].y) - at.1);
    let by = |i: usize| reached(world, i, at, known);
    let near: Vec<usize> = (0..world.pins.len()).filter(|&i| far(i) <= REACH * world.region.metre && !marked(i)
        && (went <= STOOD || world.pins[i].loose() || world.pins[i].respawn.is_some_and(|s| s < crate::world::NEVER))).collect();
    names.iter().find_map(|name| {
        // (its own name before one that only stands in it: "Coral Branch" in "Abnormal Coral Branch")
        let fits = |i: usize| says(world, i).map_or(0.0, |s| if s == name { 2.0 } else { alike(name, s) });
        let best = near.iter().map(|&i| fits(i)).fold(0.0, f64::max);
        let first = near.iter().copied().filter(|&i| best > 0.0 && fits(i) >= best).min_by(|a, b| by(*a).total_cmp(&by(*b)))?;
        Some(with(world, first, &near))
    }).unwrap_or_default()
}

/// How far a pin is from a player at `at` (metres), one on another level than theirs that much further.
fn reached(world: &crate::world::World, i: usize, at: P2, known: Option<f32>) -> f64 {
    let p = &world.pins[i];
    far((f64::from(p.x), f64::from(p.y)), at) / world.region.metre + if known.zip(p.height).is_some_and(|(k, h)| (k - h).abs() > LEVEL * 2.0) { ELSEWHERE } else { 0.0 }
}

/// A pin, and of these others the ones that are the very same thing (a Journal's page and the chest that gives it).
fn with(world: &crate::world::World, first: usize, near: &[usize]) -> Vec<usize> {
    let p = &world.pins[first];
    let same = near.iter().copied().filter(|&i| i != first && world.pins[i].kind != p.kind && says(world, first).is_some() && says(world, i) == says(world, first)
        && f64::from(world.pins[i].x - p.x).hypot(f64::from(world.pins[i].y - p.y)) <= world.region.metre);
    std::iter::once(first).chain(same).collect()
}

/// Whether the player at `at` is by this pin: as near as the shortcuts ask, to mark it or to skip it.
pub fn by(world: &crate::world::World, at: P2, i: usize) -> bool {
    world.pins.get(i).is_some_and(|p| (f64::from(p.x) - at.0).hypot(f64::from(p.y) - at.1) <= REACH * world.region.metre)
}

/// What the player at `at` is at, to mark by the shortcut: the pins `open` to it (on the map, not marked yet) within
/// reach, the route's `target` before the others, what is on another level (`marks`, height.rs) last, else the nearest.
/// With it what is the very same thing. None where they are at one that can't be marked (`Pin::loose`): it isn't for the
/// next one then.
pub fn beside(world: &crate::world::World, at: P2, target: Option<usize>, marks: &[i8], open: impl Fn(usize) -> bool) -> Vec<usize> {
    let far = |i: usize| (f64::from(world.pins[i].x) - at.0).hypot(f64::from(world.pins[i].y) - at.1);
    let near: Vec<usize> = (0..world.pins.len()).filter(|&i| by(world, at, i) && (world.pins[i].check.is_some() || world.pins[i].respawn.is_some()) && open(i)).collect();
    let away = |i: usize| marks.get(i).is_some_and(|m| *m != 0);
    let first = near.iter().copied().min_by(|&a, &b| (away(a), target != Some(a)).cmp(&(away(b), target != Some(b))).then(far(a).total_cmp(&far(b))));
    let loose = (0..world.pins.len()).filter(|&i| world.pins[i].loose() && !away(i) && by(world, at, i) && open(i)).map(far).fold(f64::MAX, f64::min);
    first.filter(|&f| target == Some(f) || far(f) <= loose + NEARER * world.region.metre).map_or(vec![], |f| with(world, f, &near))
}

/// Why the shortcut found nothing to mark with the player at `at`: by the nearest pin `shown` on the map that they are beside.
/// `marked`: whether one is marked.
pub fn why_none(world: &crate::world::World, at: Option<P2>, shown: impl Fn(usize) -> bool, marked: impl Fn(usize) -> bool) -> crate::say::Say {
    use crate::say::Say;
    let Some(at) = at else { return Say::Place };
    let far = |i: usize| far((f64::from(world.pins[i].x), f64::from(world.pins[i].y)), at);
    (0..world.pins.len()).filter(|&i| by(world, at, i) && shown(i)).filter_map(|i| Some((far(i), if world.pins[i].loose() { Say::Loose } else if marked(i) { Say::Already } else { return None })))
        .min_by(|a, b| a.0.total_cmp(&b.0)).map_or(Say::Nothing, |s| s.1)
}

#[cfg(test)]
mod plays;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_longer_of_two_names_that_fit_is_meant() {
        let name = String::new();
        let found = |says: &'static str, alike: f64, y: usize, wide: usize| Found { alike, y, name: &name, says, wide };
        let (short, long) = (found("Champi orange", 0.96, 153, 130), found("Champi orange anormal", 0.93, 153, 205));
        assert!(long.instead_of(&short) && !short.instead_of(&long));
        // a little longer: as alike, or it is the shorter one's prompt
        assert!(found("Coffres", 0.95, 153, 70).instead_of(&found("Coffre", 0.97, 153, 62)));
        assert!(!found("Coffres", 0.86, 153, 70).instead_of(&found("Coffre", 0.97, 153, 62)));
        // another name about as long, or another prompt: the likest is
        assert!(!found("Nid", 0.90, 153, 70).instead_of(&found("Pot", 0.97, 153, 60)));
        assert!(!found("Champi orange anormal", 0.93, 108, 205).instead_of(&short));
    }

    #[test]
    fn the_keyed_prompt_comes_first() {
        assert_eq!(names("Lunar Daisy\nF Threadstar Plant\n"), ["Threadstar Plant", "Lunar Daisy"]);
        assert_eq!(names("F Dig"), ["Dig"]);
        assert_eq!(names("~\n"), Vec::<String>::new());
    }

    /// As far from the window's right edge on a 21:9 window as on a 16:9 one as high; up to 16:9 where they were always
    /// looked for.
    #[test]
    fn the_prompts_are_at_the_right_edge_of_any_window() {
        for (size, at) in [
            ((1280, 720), (773, 266, 293, 213)), ((1920, 1080), (1160, 400, 440, 320)), ((1920, 1200), (1160, 400, 440, 320)), ((2560, 1440), (1546, 533, 586, 426)), ((3840, 2160), (2320, 800, 880, 640)),
            ((2560, 1080), (1800, 400, 440, 320)), ((3440, 1440), (2426, 533, 586, 426)), ((5120, 2160), (3600, 800, 880, 640)),
        ] {
            assert_eq!(part(size, alogs_sanctum::vision::ui_scale(size.0 as usize, size.1 as usize)), at, "{size:?}");
        }
    }

    /// What OCR makes of a prompt is taken for the name it is nearest to, and for no other.
    #[test]
    fn a_name_read_a_little_wrong_is_still_that_name() {
        for (read, name) in [("Coral Branch", "Coral Branch"), ("a Coral Branch", "Coral Branch"), ("Coral Br", "Coral Branch"), ("4 Greenleaf AIgae", "Greenleaf Algae"), ("coral branch", "Coral Branch"), ("Dig", "Dig"), ("A Chest", "Chest")] {
            assert!(alike(read, name) >= 0.8, "{read} is {name}: {}", alike(read, name));
        }
        for (read, name) in [("Talk", "Chest"), ("Digest", "Dig"), ("Shell", "Shelly"), ("Simple Clay Pot", "Ornate Clay Pot"), ("Coral", "Coral Branch"), ("Glassleaf", "Greenleaf Algae"), ("", "Dig")] {
            assert!(alike(read, name) < 0.8 || read == "Shell", "{read} is not {name}: {}", alike(read, name));
        }
        assert_eq!(apart("kitten", "sitting"), 3);
    }

    /// What was picked up is a pin within reach of the player with that name, by the game's own words for it.
    #[test]
    fn the_pin_is_one_beside_the_player() {
        use crate::world::{Kind, Pin, REGIONS, World};
        let kind = |n: &str| Kind { id: format!("items|{n}"), name: n.into(), layer: "items".into() };
        let pin = |x: f32, kind: usize| Pin { x, y: 0.0, layer: "items".into(), icon: 0, kind, key: format!("{x}"), respawn: Some(900), check: None, height: None, badge: None, rematch: 0, when: vec![] };
        let once = |x: f32, kind: usize, key: &str| Pin { respawn: None, check: Some(key.into()), key: key.into(), ..pin(x, kind) };
        let kinds = ["Shell", "Coral Branch", "Greenleaf Algae", "Incredible Egg", "Chest", "Journal: Curio"].map(kind).to_vec();
        let mut w = World::of(&REGIONS[1], vec![pin(0.0, 0), pin(3.0, 1), pin(5.0, 1), pin(400.0, 2), once(6.0, 3, "egg"), once(7.0, 4, "chest"), once(7.0, 5, "journal@1")], kinds);
        w.said = [(4, "Elite Egg"), (5, "Helmut’s Gift of Thanks"), (6, "Helmut’s Gift of Thanks")].map(|(i, n)| (i, n.to_string())).into();
        let take = |names: &[&str], went: f64, marked: &[usize]| picked(&w, &said(names), (2.0, 0.0), went, None, |i| marked.contains(&i));
        assert_eq!(take(&["a Coral Branch"], 0.0, &[]), [1], "the nearest");
        assert_eq!(take(&["Coral Branch"], 0.0, &[1]), [2], "not collected yet");
        assert_eq!(take(&["Shell"], 12.0, &[]), [0], "a plant, on the run");
        assert!(take(&["Greenleaf Algae"], 0.0, &[]).is_empty(), "none of them is near");
        assert!(take(&["Talk to Captain"], 0.0, &[]).is_empty());
        assert_eq!(take(&["Talk to Captain", "Elite Egg"], 0.0, &[]), [4], "by the game's word for it");
        assert_eq!(take(&["Helmut’s Gift of Thanks"], 1.0, &[]), [5, 6], "and the page that chest gives");
        assert!(take(&["Helmut’s Gift of Thanks"], 12.0, &[]).is_empty(), "found once: not by one who ran on");
        assert_eq!(around(&w, (2.0, 0.0)), ["Coral Branch", "Shell", "Elite Egg", "Helmut’s Gift of Thanks"]);
        // and how high the player is by it: as the nearest coral
        for (i, h) in [(0, 113.0), (1, 98.0), (2, 98.5)] {
            w.pins[i].height = Some(h);
        }
        let high = |w: &World, names: &[&str], known, marked: &[usize]| height(w, &said(names), (2.0, 0.0), known, |i| marked.contains(&i));
        assert_eq!(high(&w, &["Coral Branch"], None, &[]), Some(98.0));
        assert_eq!(high(&w, &["Shell"], None, &[]), Some(113.0));
        w.pins[2].height = Some(110.5);
        assert_eq!(high(&w, &["Coral Branch"], None, &[]), Some(98.0), "the nearest of two at different heights");
        assert_eq!(high(&w, &["Coral Branch"], None, &[1]), Some(110.5), "that one collected: the other");
        assert_eq!(high(&w, &["Coral Branch"], Some(111.0), &[]), Some(110.5), "as high as they were");
        assert_eq!(high(&w, &["Shell", "Coral Branch"], None, &[]), Some(113.0), "the level that has both");
        assert_eq!(high(&w, &[], None, &[]), None);
        assert_eq!(high(&w, &["Greenleaf Algae"], None, &[]), None, "none is near");
        // the pickup too: the coral as high as the player, though the other is a little nearer
        assert_eq!(picked(&w, &said(&["Coral Branch"]), (2.0, 0.0), 0.0, Some(111.0), |_| false), [2]);
    }

    /// The shortcut marks what the player is at: the route's target first, then the nearest, never what is out of reach,
    /// marked already or can't be marked.
    #[test]
    fn the_shortcut_marks_what_the_player_is_at() {
        use crate::world::{Kind, Pin, REGIONS, World};
        let kinds = ["Coral Branch", "Chest", "Journal: Curio", "Aniimo"].map(|n| Kind { id: n.into(), name: n.into(), layer: "items".into() }).to_vec();
        let pin = |x: f32, kind: usize, respawn: Option<u32>| Pin { x, y: 0.0, layer: "items".into(), icon: 0, kind, key: format!("{x}/{kind}"), respawn, check: None, height: None, badge: None, rematch: 0, when: vec![] };
        let mut w = World::of(&REGIONS[1], vec![Pin { layer: "aniimo".into(), ..pin(0.0, 3, None) }, pin(2.0, 0, Some(900)), pin(5.0, 1, Some(1)), pin(5.0, 2, Some(1)), pin(90.0, 0, Some(900))], kinds);
        w.said = [(2, "Gift"), (3, "Gift")].map(|(i, n)| (i, n.to_string())).into();
        let at = (0.0, 0.0);
        assert_eq!(beside(&w, at, None, &[], |_| true), [1], "the nearest that can be marked");
        assert_eq!(beside(&w, at, Some(2), &[], |_| true), [2, 3], "the route's, and the page that chest gives");
        assert_eq!(beside(&w, at, Some(4), &[], |_| true), [1], "the route's is far off");
        assert_eq!(beside(&w, at, None, &[0, 1, 0, 0, 0], |_| true), [2, 3], "what is above comes last");
        assert_eq!(beside(&w, at, None, &[0, 1, 0, 0, 0], |i| i == 1), [1]);
        assert!(beside(&w, (40.0, 0.0), None, &[], |_| true).is_empty());
        // the route's is skipped only by it, as it is marked only there
        assert!(by(&w, at, 2) && !by(&w, at, 4) && !by(&w, (40.0, 0.0), 2) && !by(&w, at, 99));
        // at one that can't be marked it is not for the next thing, unless that is about as near, the route's, or the
        // other one isn't on the map
        w.pins[0].layer = "items".into();
        assert!(w.pins[0].loose() && beside(&w, at, None, &[], |_| true).is_empty());
        assert_eq!(beside(&w, (0.8, 0.0), None, &[], |_| true), [1]);
        assert_eq!(beside(&w, at, Some(1), &[], |_| true), [1]);
        assert_eq!(beside(&w, at, None, &[], |i| i != 0), [1]);
        assert_eq!(beside(&w, at, None, &[1], |_| true), [1], "it is above");
    }

    /// Picked up what can't be marked: nothing is marked for it, not the next one of its name either.
    #[test]
    fn what_cannot_be_marked_is_no_mark_for_another() {
        let mut w = row_of(&[("Starine", 0.0, 900), ("Starine", 4.0, 300), ("Chest", 0.5, 900)]);
        w.pins[0].respawn = None;
        let t = Instant::now() + Duration::from_secs(1);
        let hear = |names: &[&str], sure: Sure, x: f64, went: f64| {
            let p = Picked { names: said(names), at: (x * w.region.metre, 0.0), went, when: t, height: None, by: By::Prompt, sure };
            Ledger::default().hear(&w, &p, None, |i| w.pins[i].stays(), t)
        };
        assert_eq!(hear(&["Starine"], Sure::Yes, 0.0, 0.0), Do { loose: Some(0), why: "the nearest of its name is none that can be marked", ..Do::default() });
        assert!(hear(&["Starine"], Sure::Yes, 0.5, 9.0).mark.is_empty(), "nor for one who went on");
        assert_eq!(hear(&["Starine"], Sure::Yes, 3.5, 0.0).mark, [1]);
        // one of two it can have been: not the other because it is the only one to mark
        assert!(hear(&["Starine", "Chest"], Sure::One, 0.0, 0.0).mark.is_empty());
        assert_eq!(hear(&["Talk", "Chest"], Sure::One, 0.0, 0.0).mark, [2]);
    }

    /// The owner's bottle, 26 Dec 2026: 23 s after its coins, a press 5 m from it and 2 m from a challenger is for the bottle
    /// and marks nothing; so is any while they stay by it. Further off, later, or after another pickup it is for what is there.
    #[test]
    fn a_press_after_what_cannot_be_marked_is_for_that() {
        let mut w = row_of(&[("Zephyr Coin", 0.0, 900), ("Pathfinder Challenge", 7.0, 900), ("source:clay_pot", 3.0, 900), ("Coral Branch", 4.5, 900)]);
        w.pins[0].respawn = None;
        let (t, m) = (Instant::now() + Duration::from_secs(1), w.region.metre);
        let s = |n: f64| t + Duration::from_secs_f64(n);
        let take = |l: &mut Ledger, name: &str, sure: Sure, x: f64, when: f64| {
            let p = Picked { names: said(&[name]), at: (x * m, 0.0), went: 0.0, when: s(when), height: None, by: By::Prompt, sure };
            l.hear(&w, &p, None, |i| w.pins[i].stays(), s(when + 0.5))
        };
        // what a press at `x` comes to; `open`: the pins that aren't marked yet
        let press = |l: &mut Ledger, x: f64, when: f64, open: &[usize]| {
            l.press(&w, Some((x * m, 0.0)), None, s(when));
            match l.shortcut(&w, s(when + 0.1), None, |_| true, |i| !w.pins[i].loose() && !open.contains(&i), |at| beside(&w, at, None, &[], |i| open.contains(&i))) {
                Some(super::Shortcut::Loose(i)) => Err(i),
                Some(super::Shortcut::Mark(_, pins)) => Ok(pins),
                _ => panic!("had, or nothing"),
            }
        };
        let mut l = Ledger::default();
        assert_eq!(take(&mut l, "Zephyr Coin", Sure::Yes, 0.0, 0.0).loose, Some(0));
        assert_eq!(press(&mut l, 5.0, 23.0, &[0, 1]), Err(0));
        assert_eq!(press(&mut l, 5.0, 25.0, &[0, 1]), Err(0), "pressed again: still no neighbour");
        assert_eq!(press(&mut l, 6.5, 26.0, &[0, 1]), Ok(vec![1]), "gone on to him");
        assert_eq!(press(&mut l, 5.0, 31.0, &[0, 1]), Ok(vec![1]), "long after");
        // a pot broken beside it is marked, one further off than it isn't
        assert_eq!(press(&mut l, 2.5, 5.0, &[0, 2]), Ok(vec![2]));
        assert_eq!(press(&mut l, 1.0, 6.0, &[0, 2]), Err(0));
        // its prompt came back: it wasn't picked up
        take(&mut l, "Zephyr Coin", Sure::Not, 0.0, 0.0);
        assert_eq!(press(&mut l, 5.0, 7.0, &[0, 1]), Ok(vec![1]));
        // another thing was picked up since
        let mut l = Ledger::default();
        take(&mut l, "Zephyr Coin", Sure::Yes, 0.0, 0.0);
        assert_eq!(take(&mut l, "Coral Branch", Sure::Yes, 4.5, 10.0).mark, [3]);
        assert_eq!(press(&mut l, 5.0, 20.0, &[0, 1]), Ok(vec![1]));
    }

    /// The game's list told of a flower the prompts were silent about, and it was marked: the prompt told late marks no other
    /// of its name, nor does the shortcut pressed just after; and what the prompt wasn't sure of is settled by it.
    #[test]
    fn what_the_list_told_is_one_pickup() {
        let w = row_of(&[("Pearl-Strung Blossom", 0.0, 900), ("Pearl-Strung Blossom", 3.0, 900)]);
        let (t, m) = (Instant::now() + Duration::from_secs(1), w.region.metre);
        let s = |n: f64| t + Duration::from_secs_f64(n);
        let told = |sure: Sure| Picked { names: said(&["Pearl-Strung Blossom"]), at: (0.2 * m, 0.0), went: 0.0, when: t, height: None, by: By::Prompt, sure };
        let mut l = Ledger::default();
        l.listed(&w, &[0], s(1.0), s(1.0), s(1.4));
        assert_eq!(l.hear(&w, &told(Sure::Yes), None, |i| i == 0, s(1.5)), Do::default());
        l.press(&w, Some((0.2 * m, 0.0)), None, s(1.9));
        assert!(matches!(l.shortcut(&w, s(2.0), None, |_| true, |i| i == 0, |at| beside(&w, at, None, &[], |i| i != 0)), Some(super::Shortcut::Had)));
        let mut l = Ledger::default();
        assert!(l.hear(&w, &told(Sure::No), None, |_| false, s(0.8)).mark.is_empty());
        l.listed(&w, &[0], s(1.0), s(1.0), s(1.4));
        assert_eq!(l.heard.len(), 1);
        assert_eq!(l.hear(&w, &told(Sure::Yes), None, |i| i == 0, s(1.6)), Do::default());
    }

    /// The list's row comes a moment after the pickup: the shortcut pressed in between is for that pickup all the same, though
    /// it is marked by the time the press is seen to.
    #[test]
    fn a_press_before_the_lists_row_is_for_that_pickup() {
        let w = row_of(&[("Pearl-Strung Blossom", 0.0, 900), ("Hollow Stump", 3.0, crate::world::NEVER)]);
        let (t, m) = (Instant::now() + Duration::from_secs(1), w.region.metre);
        let s = |n: f64| t + Duration::from_secs_f64(n);
        let mut l = Ledger::default();
        l.press(&w, Some((0.5 * m, 0.0)), Some(s(0.0)), s(0.3));
        l.listed(&w, &[0], s(0.0), s(0.45), s(1.0));
        assert!(matches!(l.shortcut(&w, s(1.2), None, |_| true, |i| i == 0, |at| beside(&w, at, None, &[], |i| i != 0)), Some(super::Shortcut::Had)));
        // pressed before the pickup it is for something else
        let mut l = Ledger::default();
        l.press(&w, Some((0.5 * m, 0.0)), None, s(0.0));
        l.listed(&w, &[0], s(0.1), s(0.45), s(1.0));
        assert!(matches!(l.shortcut(&w, s(1.2), None, |_| true, |i| i == 0, |at| beside(&w, at, None, &[], |i| i != 0)), Some(super::Shortcut::Mark(_, p)) if p == [1]));
    }

    /// A bottle taken in passing, found once: nothing is marked for it by itself, and the press after it marks it and not the
    /// challenger beside it. What the player is at since, or the route leads to, isn't kept from them by it.
    #[test]
    fn a_press_after_what_was_taken_in_passing_is_for_that() {
        let never = crate::world::NEVER;
        let w = row_of(&[("Zephyr Coin", 0.0, never), ("Pathfinder", 6.0, never), ("Starine", 20.0, 900), ("Incredible Egg", 24.0, never)]);
        let mut w = w;
        w.pins[2].respawn = None;
        let (t, m) = (Instant::now() + Duration::from_secs(1), w.region.metre);
        let s = |n: f64| t + Duration::from_secs_f64(n);
        // (`down`: when the pick-up button went down last, and where)
        let press = |l: &mut Ledger, x: f64, down: (f64, f64), when: f64, target: Option<usize>, shown: &dyn Fn(usize) -> bool, marked: &dyn Fn(usize) -> bool| {
            l.button(&w, Some((down.1 * m, 0.0)), s(down.0));
            l.press(&w, Some((x * m, 0.0)), Some(s(down.0)), s(when));
            match l.shortcut(&w, s(when + 2.0), target, shown, marked, |at| beside(&w, at, target, &[], |i| shown(i) && !marked(i))) {
                Some(super::Shortcut::Loose(i)) => Err(i),
                Some(super::Shortcut::Mark(_, pins)) => Ok(pins),
                _ => panic!("had, or nothing"),
            }
        };
        let (all, none) = (|_: usize| true, |_: usize| false);
        let take = |l: &mut Ledger, name: &str, x: f64, went: f64, sure: Sure| {
            let p = Picked { names: said(&[name]), at: (x * m, 0.0), went, when: s(0.0), height: None, by: By::Prompt, sure };
            l.hear(&w, &p, None, |_| false, s(0.5)).mark
        };
        for sure in [Sure::Yes, Sure::No] {
            let mut l = Ledger::default();
            assert!(take(&mut l, "Zephyr Coin", 0.5, 4.5, sure).is_empty());
            assert_eq!(press(&mut l, 9.0, (0.0, 0.5), 1.5, None, &all, &none), Ok(vec![0]), "{sure:?}: running on");
            assert_eq!(press(&mut l, 5.0, (0.25, 1.0), 3.5, None, &all, &none), Ok(vec![0]), "{sure:?}: the button tapped twice");
            assert_eq!(press(&mut l, 5.0, (1.5, 2.0), 3.5, None, &all, &none), Ok(vec![0]), "{sure:?}: and once more, still nearer to the bottle");
            assert_eq!(press(&mut l, 5.0, (0.0, 0.5), 4.0, None, &|i| i != 0, &none), Ok(vec![0]), "{sure:?}: bottles aren't shown");
            assert_eq!(press(&mut l, 9.0, (0.0, 0.5), 4.0, None, &all, &none), Ok(vec![1]), "{sure:?}: gone on to the next");
            assert_eq!(press(&mut l, 5.0, (0.0, 0.5), 6.0, None, &all, &|i| i == 0), Ok(vec![1]), "{sure:?}: that is marked, this is for the next");
        }
        // a Starine that can't be marked, then an egg whose prompt was missed
        let mut l = Ledger::default();
        take(&mut l, "Starine", 20.0, 0.0, Sure::Yes);
        assert_eq!(press(&mut l, 23.5, (0.0, 20.0), 1.0, None, &|i| i != 2, &none), Err(2), "just taken, though it isn't on the map");
        assert_eq!(press(&mut l, 23.5, (0.0, 20.0), 3.0, None, &all, &none), Err(2), "not picked up since");
        assert_eq!(press(&mut l, 23.5, (5.0, 23.8), 6.0, None, &all, &none), Ok(vec![3]), "on the egg, the button pressed again");
        assert_eq!(press(&mut l, 21.0, (5.0, 23.8), 9.0, None, &all, &none), Err(2), "nearer to the Starine");
        assert_eq!(press(&mut l, 21.0, (0.0, 20.0), 12.0, Some(3), &all, &none), Ok(vec![3]), "the route leads to the egg");
        assert_eq!(press(&mut l, 21.0, (0.0, 20.0), 15.0, None, &|i| i != 2, &none), Ok(vec![3]), "the Starine isn't on the map");
        // the same with its prompt missed: the list told of it. Something marked since is what a press is for
        let mut l = Ledger::default();
        l.listed_unmarked(&w, 2, s(0.0));
        assert_eq!(press(&mut l, 23.5, (0.0, 20.0), 1.0, None, &all, &none), Err(2));
        l.listed(&w, &[3], s(4.0), s(4.5), s(4.5));
        l.listed_unmarked(&w, 2, s(3.0));
        assert!(l.loose(&w, Some((23.5 * m, 0.0)), s(5.0), all, none).is_none());
        // an Amber is walked through, without the button
        let mut w2 = row_of(&[("Starine", 0.0, 900), ("Lumin Amber", 4.0, never)]);
        w2.pins[0].respawn = None;
        w2.pins[1].layer = "ambers".into();
        let mut l = Ledger::default();
        l.hear(&w2, &Picked { names: said(&["Starine"]), at: (0.0, 0.0), went: 0.0, when: s(0.0), height: None, by: By::Prompt, sure: Sure::Yes }, None, |_| false, s(0.5));
        for (x, is) in [(3.5, true), (1.0, false)] {
            l.press(&w2, Some((x * m, 0.0)), None, s(6.0));
            assert_eq!(matches!(l.shortcut(&w2, s(6.1), None, all, none, |at| beside(&w2, at, None, &[], all)), Some(super::Shortcut::Mark(_, p)) if p == [1]), is, "{x}");
        }
    }

    /// Picked up at a cave's mouth on the cave's map, the map changed to the world's before the shortcut was pressed; and the
    /// other way round, and with something nothing was marked for.
    #[test]
    fn a_pickup_goes_with_the_player_out_of_a_cave() {
        use crate::world::{REGIONS, Region};
        let cave: &'static Region = Box::leak(Box::new(Region { scene: 3_000_001, id: "map-3000-layer-2-level--1-variant-0", name: "Cave", metre: 6.0, lies: (100.0, 6.0, 50.0, 6.0), ..REGIONS[0] }));
        let mut top = row_of(&[("Lunar Daisy", 0.0, 900), ("Hollow Stump", 3.0, crate::world::NEVER), ("Zephyr Coin", 5.0, crate::world::NEVER)]);
        top.region = &REGIONS[0];
        let mut below = crate::world::World::of(cave, top.pins.clone(), top.kinds.clone());
        for p in &mut below.pins {
            let (x, y) = cave.to_art(top.region.to_game((f64::from(p.x), f64::from(p.y))));
            (p.x, p.y) = (x as f32, y as f32);
        }
        let t = Instant::now() + Duration::from_secs(1);
        let s = |n: f64| t + Duration::from_secs_f64(n);
        let place = |w: &crate::world::World, i: usize| (f64::from(w.pins[i].x) + 0.2 * w.region.metre, f64::from(w.pins[i].y));
        for (from, to) in [(&below, &top), (&top, &below)] {
            let told = |i: usize, name: &str, went: f64| Picked { names: said(&[name]), at: place(from, i), went, when: t, height: None, by: By::Prompt, sure: Sure::Yes };
            let press = |l: &mut Ledger, on: usize, marked: usize| {
                l.press(to, Some(place(to, on)), None, s(1.5));
                l.shortcut(to, s(1.6), None, |_| true, |i| i == marked, |at| beside(to, at, None, &[], |i| i != marked))
            };
            let mut l = Ledger::default();
            assert_eq!(l.hear(from, &told(0, "Lunar Daisy", 0.0), None, |_| false, s(0.7)).mark, [0]);
            assert!(l.just(to.region.id, s(1.2)));
            assert!(matches!(press(&mut l, 0, 0), Some(super::Shortcut::Had)));
            // the list tells of it once more, on the other map: one pickup
            l.listed(to, &[0], s(0.0), s(0.5), s(1.7));
            assert!(!l.told_of_another(to, 0, s(0.0), s(1.0)) && l.told_of_another(to, 1, s(0.0), s(1.0)));
            let mut l = Ledger::default();
            assert!(l.hear(from, &told(2, "Zephyr Coin", 5.0), None, |_| false, s(0.7)).mark.is_empty());
            assert!(matches!(press(&mut l, 1, 9), Some(super::Shortcut::Mark(_, p)) if p == [2]));
        }
    }

    /// What is found once is marked by the game's list only where the prompts told of nothing else then.
    #[test]
    fn a_prompt_speaks_against_the_list() {
        let w = row_of(&[("Broken Shell", 0.0, crate::world::NEVER), ("Broken Shell", 3.0, crate::world::NEVER), ("Lunar Daisy", 1.0, 900)]);
        let (t, m) = (Instant::now() + Duration::from_secs(1), w.region.metre);
        let s = |n: f64| t + Duration::from_secs_f64(n);
        let told = |name: &str, x: f64, sure: Sure| Picked { names: said(&[name]), at: (x * m, 0.0), went: 0.0, when: s(1.0), height: None, by: By::Prompt, sure };
        let after = |p: Option<Picked>, pin: usize, from: f64| {
            let mut l = Ledger::default();
            p.iter().for_each(|p| { l.hear(&w, p, None, |_| false, s(1.3)); });
            l.told_of_another(&w, pin, s(from), s(3.0))
        };
        assert!(!after(None, 0, 0.0));
        assert!(after(Some(told("Lunar Daisy", 1.0, Sure::Yes)), 0, 0.0) && !after(Some(told("Lunar Daisy", 1.0, Sure::Yes)), 0, 1.5));
        assert!(after(Some(told("Broken Shell", 3.0, Sure::Yes)), 0, 0.0), "marked as the other one");
        assert!(!after(Some(told("Broken Shell", 0.0, Sure::No)), 0, 0.0), "it wasn't sure of it");
    }

    /// Two alike side by side, taken one after the other: each is its own pickup, whoever told of the first.
    #[test]
    fn two_alike_taken_fast_are_two() {
        let w = row_of(&[("Lunar Daisy", 0.0, 900), ("Lunar Daisy", 3.0, 900)]);
        let (t, m) = (Instant::now() + Duration::from_secs(1), w.region.metre);
        let s = |n: f64| t + Duration::from_secs_f64(n);
        let told = |x: f64, when: f64, sure: Sure| Picked { names: said(&["Lunar Daisy"]), at: (x * m, 0.0), went: 0.0, when: s(when), height: None, by: By::Prompt, sure };
        // the prompt of the first was missed, the list told of it
        let mut l = Ledger::default();
        l.listed(&w, &[0], s(1.0), s(1.0), s(1.2));
        assert_eq!(l.hear(&w, &told(3.0, 1.5, Sure::Yes), None, |i| i == 0, s(1.9)).mark, [1]);
        // the prompts weren't sure of either: the list's word is for the one that was pressed there
        let mut l = Ledger::default();
        assert!(l.hear(&w, &told(3.0, 1.0, Sure::No), None, |_| false, s(1.3)).mark.is_empty());
        assert!(l.hear(&w, &told(0.0, 0.2, Sure::No), None, |_| false, s(1.3)).mark.is_empty());
        l.listed(&w, &[0], s(1.2), s(1.2), s(1.5));
        assert_eq!(l.hear(&w, &told(3.0, 1.0, Sure::Yes), None, |i| i == 0, s(1.9)).mark, [1]);
        // only the second one's prompt was there: it isn't taken for the first's
        let mut l = Ledger::default();
        assert!(l.hear(&w, &told(3.0, 1.0, Sure::No), None, |_| false, s(1.3)).mark.is_empty());
        l.listed(&w, &[0], s(1.2), s(1.2), s(1.5));
        assert_eq!(l.hear(&w, &told(3.0, 1.0, Sure::Yes), None, |i| i == 0, s(1.9)).mark, [1]);
        // taken for the list's by its place, it keeps the shortcut's habit
        let mut l = Ledger::default();
        l.listed(&w, &[0], s(1.0), s(1.0), s(1.2));
        assert_eq!(l.hear(&w, &told(0.0, 0.4, Sure::Yes), None, |i| i == 0, s(1.5)), Do::default());
        assert!(l.heard.len() == 1 && l.just(w.region.id, s(1.6)));
    }

    /// The log's words on the pictures: runs of the same, no stranger's name, and nothing of the keys.
    #[test]
    fn the_pictures_are_told_for_the_log() {
        let w = row_of(&[("Pearl-Strung Blossom", 0.0, 900)]);
        let t = Instant::now() + Duration::from_secs(1);
        let s = |n: f64| t + Duration::from_secs_f64(n);
        let of = |at: f64, names: &[&str]| Glimpse { taken: s(at), names: said(names), nowhere: false, left: vec![] };
        let gone = Glimpse { left: said(&["Pearl-Strung Blossom"]), ..of(2.0, &[]) };
        let all = [of(0.0, &["too old"]), of(1.0, &["Pearl-Strung Blossom"]), of(1.5, &["Pearl-Strung Blossom"]), gone, Glimpse { nowhere: true, ..of(2.5, &["A Player"]) }];
        assert_eq!(pictures(&w, &all, s(0.5), s(3.0), s(3.0)), "Pearl-Strung Blossom 2.0 to 1.5 s ago, nothing (Pearl-Strung Blossom taken for left behind) 1.0 to 1.0 s ago, something else (place not known) 0.5 to 0.5 s ago");
        assert_eq!(pictures(&w, &[], s(0.5), s(3.0), s(3.0)), "none was read");
    }

    /// Why a press marks nothing, by the nearest that is on the map.
    #[test]
    fn a_press_for_nothing_says_why() {
        use crate::say::Say;
        let mut w = row_of(&[("Starine", 0.0, 900), ("Chest", 3.0, 900), ("Egg", 40.0, 900)]);
        w.pins[0].respawn = None;
        let m = w.region.metre;
        let why = |x: f64, shown: &[usize], marked: &[usize]| why_none(&w, Some((x * m, 0.0)), |i| shown.contains(&i), |i| marked.contains(&i));
        assert_eq!(why(0.5, &[0, 1, 2], &[1]), Say::Loose);
        assert_eq!(why(2.5, &[0, 1, 2], &[1]), Say::Already);
        assert_eq!(why(0.5, &[1, 2], &[1]), Say::Already, "what isn't on the map isn't spoken of");
        assert_eq!(why(20.0, &[0, 1, 2], &[1, 2]), Say::Nothing);
        assert_eq!(why_none(&w, None, |_| true, |_| true), Say::Place);
    }

    /// No press of the shortcut is lost: not one that still waits as the player goes into a cave, nor the next one from
    /// further on; twice at the same place is once.
    #[test]
    fn every_press_of_the_shortcut_counts() {
        let w = row_of(&[("source:clay_pot", 0.0, 900), ("source:clay_pot", 20.0, 900)]);
        let cave = crate::world::World::of(&crate::world::REGIONS[0], vec![], vec![]);
        let (t, m) = (Instant::now() + Duration::from_secs(1), w.region.metre);
        let ms = |n: u64| t + Duration::from_millis(n);
        let play = |presses: &[(u64, f64)]| {
            let (mut l, mut marks) = (Ledger::default(), vec![]);
            for n in (100..5000).step_by(100) {
                for p in presses.iter().filter(|p| p.0 == n) {
                    l.press(&w, Some((p.1 * m, 0.0)), Some(t), ms(n));
                }
                // (on in the cave from then on, as the main loop asks)
                let on = if n < 500 || l.pressed_on() == Some(w.region.id) { &w } else { &cave };
                if let Some(super::Shortcut::Mark(_, pins)) = l.shortcut(on, ms(n), None, |_| true, |i| marks.contains(&i), |at| beside(&w, at, None, &[], |i| !marks.contains(&i))) {
                    marks.extend(pins);
                }
            }
            assert!(l.pressed_on().is_none());
            marks
        };
        assert_eq!(play(&[(300, 0.0)]), [0]);
        assert_eq!(play(&[(100, 0.0), (1100, 20.0)]), [0, 1]);
        assert_eq!(play(&[(100, 0.0), (400, 0.5)]), [0]);
        // of a map that is gone altogether it comes to nothing, and is no longer waited for
        let mut l = Ledger::default();
        l.press(&w, Some((0.0, 0.0)), None, ms(0));
        assert!(matches!(l.shortcut(&cave, ms(1), None, |_| true, |_| false, |_| vec![0]), Some(super::Shortcut::Mark(None, p)) if p.is_empty()) && l.pressed_on().is_none());
    }

    const M: f64 = 1.5;

    fn said(names: &[&str]) -> Vec<String> {
        names.iter().map(|n| n.to_string()).collect()
    }

    /// By hand: what the installed game's own input settings bind to picking up, and what else is on that button
    /// (`OW_ALL`: everything on a controller).
    #[test]
    #[ignore]
    fn the_pick_up_button() {
        let pm = alogs_gamedata::gamedata::find_game_data(Some(&crate::follow::player_log())).unwrap();
        let dir = crate::scenes::Bundles::game_data(&pm).unwrap().join(r"StreamingAssets\cvs\res\uab\win\DefaultPackage");
        let files: Vec<_> = std::fs::read_dir(dir).unwrap().flatten().map(|e| e.path()).filter(|p| p.to_string_lossy().contains("mres_prefab_input_exinputactions")).collect();
        let env = alogs_unity::Env::load(&files).unwrap();
        for o in env.objects().filter(|&o| env.class_id(o) == alogs_unity::CLASS_MONOBEHAVIOUR) {
            let Ok(v) = env.read(o) else { continue };
            for map in v.get("m_ActionMaps").as_list() {
                for b in map.get("m_Bindings").as_list() {
                    let (path, action) = (b.get("m_Path").as_str().unwrap_or(""), b.get("m_Action").as_str().unwrap_or(""));
                    if action.contains("Interact") || path.ends_with("buttonNorth") || std::env::var("OW_ALL").is_ok() && path.contains("Gamepad") {
                        println!("{:?} / {:?}: {action} = {path} ({})", env.peek_name(o), map.get("m_Name").as_str(), b.get("m_Interactions").as_str().unwrap_or(""));
                    }
                }
            }
        }
    }

    /// By hand: the controllers there are, their buttons now, and what a look at them takes.
    #[test]
    #[ignore]
    fn the_controllers() {
        println!("{:?}", (0..4).map(|i| crate::pads::pad(i).map(|p| p.buttons)).collect::<Vec<_>>());
        let (mut pads, mut b, t0) = (crate::pads::Pads::default(), Button::default(), Instant::now());
        let mut look = |s: u64| { let at = t0 + Duration::from_secs(s); b.look(pads.look(at).buttons, at); pads.there };
        println!("found {:?}", (0..4).map(&mut look).last());
        let t = Instant::now();
        for _ in 0..1000 {
            look(3);
        }
        println!("a look {:.4} ms", t.elapsed().as_secs_f64());
        let t = Instant::now();
        look(9);
        println!("a look that asks for a missing one {:.3} ms", t.elapsed().as_secs_f64() * 1e3);
    }

    /// Seen live on 24 Dec 2026: a tap shorter than the third of a tenth of a second between two looks went unseen.
    #[test]
    fn a_quick_tap_counts_though_no_look_saw_it_down() {
        let ms = |n| Some(Duration::from_millis(n));
        assert!(f_said(i16::MIN, None) && f_said(i16::MIN | 1, ms(33)), "held down");
        assert!(f_said(1, ms(33)), "tapped between two looks");
        assert!(!f_said(0, ms(33)), "not pressed");
        assert!(!f_said(1, ms(5000)) && !f_said(1, None), "pressed some time during a pause");
    }

    /// F on a Threadstar Plant, the prompt gone: picked up. F, and the prompt still there after five seconds: not.
    #[test]
    fn a_pickup_is_f_and_the_prompt_gone() {
        let t0 = Instant::now() + Duration::from_secs(1);
        let ms = |n: u64| t0 + Duration::from_millis(n);
        let (here, before) = (Some((0.0, 0.0)), t0 - Duration::from_millis(120));
        let mut p = Pickups::default();
        assert!(!p.wants(before) && !p.open(), "nothing is read while F isn't pressed");
        assert!(p.step(true, here, M, t0), "a picture is wanted now");
        // (up to 25 Dec 2026 not the one after it: but a prompt may have come up so shortly before that no other has it)
        assert!(p.wants(before) && p.wants(t0) && p.wants(ms(50)));
        assert!(p.read(&said(&["Threadstar Plant"]), before, here, M).is_empty());
        assert!(p.read(&said(&["a Threadstar Plant"]), t0, here, M).is_empty());
        assert!(!p.step(true, here, M, ms(100)), "held, not pressed again");
        assert!(p.wants(ms(250)) && !p.wants(before));
        assert!(p.read(&said(&["Threadstar Plant"]), ms(250), here, M).is_empty(), "still there, read a little otherwise");
        assert!(!p.step(false, here, M, ms(300)));
        let got = p.read(&[], ms(700), Some((1.5, 0.0)), M);
        assert_eq!((got.len(), got[0].names[0].as_str(), got[0].went), (1, "a Threadstar Plant", 1.0));
        assert!(!p.wants(ms(950)) && !p.open(), "settled: nothing more is read");
        // pressed, but it stays
        let s = |n: u64| t0 + Duration::from_secs(n);
        assert!(p.step(true, here, M, s(10)));
        p.read(&said(&["Lunar Daisy"]), s(10), here, M);
        assert!(p.read(&said(&["Lunar Daisy"]), s(11), here, M).is_empty());
        p.step(false, here, M, s(16));
        assert!(!p.wants(s(17)), "too late");
        // pressed with no prompt there: nothing begins
        assert!(p.step(true, here, M, s(30)));
        assert!(p.read(&[], s(30), here, M).is_empty());
        p.step(false, here, M, s(30));
        assert!(!p.open());
        // pressed where the place isn't known: nothing begins, and nothing is read
        assert!(!p.step(true, None, M, s(50)) && !p.wants(s(50)));
    }

    /// A runner: the prompt came after the last picture and is in the one taken at the press; they are metres on
    /// when it is seen gone, and that is told. Far off, it says nothing any more.
    #[test]
    fn a_plant_is_taken_on_the_run() {
        let t0 = Instant::now() + Duration::from_secs(1);
        let ms = |n: u64| t0 + Duration::from_millis(n);
        let mut p = Pickups::default();
        assert!(p.step(true, Some((0.0, 0.0)), M, t0));
        assert!(p.read(&[], t0 - Duration::from_millis(200), Some((0.0, 0.0)), M).is_empty());
        assert!(p.read(&said(&["Greenleaf Algae"]), t0, Some((0.0, 0.0)), M).is_empty());
        p.step(false, Some((7.5, 0.0)), M, ms(900));
        let got = p.read(&[], ms(900), Some((7.5, 0.0)), M);
        assert_eq!((got.len(), got[0].at, got[0].went), (1, (0.0, 0.0), 5.0));
        assert!(p.step(true, Some((0.0, 0.0)), M, ms(5000)));
        p.read(&said(&["Greenleaf Algae"]), ms(5000), Some((0.0, 0.0)), M);
        p.step(false, Some((40.0, 0.0)), M, ms(8000));
        assert!(p.read(&[], ms(8000), Some((40.0, 0.0)), M).is_empty());
    }

    /// Pressed twice before the prompt goes: one thing picked up. Two prompts gone by two presses: two.
    #[test]
    fn a_button_pressed_twice_is_one_pickup() {
        let t0 = Instant::now() + Duration::from_secs(1);
        let ms = |n: u64| t0 + Duration::from_millis(n);
        let here = Some((0.0, 0.0));
        for (there, picks) in [(vec!["Coral Branch"], 1), (vec!["Coral Branch", "Coral Branch"], 2)] {
            let mut p = Pickups::default();
            for (n, at) in [(0, here), (500, Some((0.4, 0.0)))] {
                assert!(p.step(true, at, M, ms(n)));
                assert!(p.read(&said(&there), ms(n), at, M).is_empty());
                p.step(false, at, M, ms(n + 80));
            }
            assert_eq!(p.read(&[], ms(700), here, M).len(), picks);
            assert!(!p.open(), "both presses are settled");
        }
        // and pressed again just after it went, a picture of before still fresh; then another coral there
        let mut p = Pickups::default();
        p.step(true, here, M, t0);
        p.read(&said(&["Coral Branch"]), t0, here, M);
        p.step(false, here, M, ms(80));
        assert!(p.read(&said(&["Coral Branch"]), ms(300), here, M).is_empty());
        assert!(p.step(true, here, M, ms(450)));
        assert_eq!(p.read(&[], ms(420), here, M).len(), 1);
        // (a press has no names of its own any more, so none of an older picture need be given to it here)
        assert!(p.read(&[], ms(450), here, M).is_empty() && p.read(&[], ms(570), here, M).is_empty());
        p.step(false, here, M, ms(600));
        assert!(!p.open() && p.step(true, here, M, ms(2000)));
        p.read(&said(&["Coral Branch"]), ms(2000), here, M);
        assert_eq!(p.read(&[], ms(2300), here, M).len(), 1, "another is another");
    }

    /// Two corals side by side, taken one after the other, the second before the first is seen gone; and one of the two
    /// taken while the other's prompt stays.
    #[test]
    fn one_after_another_and_side_by_side() {
        let t0 = Instant::now() + Duration::from_secs(1);
        let ms = |n: u64| t0 + Duration::from_millis(n);
        let here = Some((0.0, 0.0));
        let mut p = Pickups::default();
        assert!(p.step(true, here, M, t0));
        p.read(&said(&["Coral Branch", "Coral Branch"]), t0, here, M);
        assert!(p.read(&said(&["a Coral Branch", "Coral Branch"]), ms(200), here, M).is_empty(), "both there");
        assert_eq!(p.read(&said(&["Coral Branch"]), ms(400), here, M).len(), 1, "one of the two is gone");
        p.step(false, here, M, ms(410));
        assert!(p.step(true, here, M, ms(1000)));
        p.read(&said(&["Coral Branch"]), ms(1000), here, M);
        p.step(false, here, M, ms(1100));
        assert!(!p.step(true, here, M, ms(1200)), "F again at once: the same pickup");
        p.step(false, here, M, ms(1300));
        assert!(p.step(true, Some((2.0, 0.0)), M, ms(1600)), "another, the first not settled yet");
        p.read(&said(&["Chest", "Coral Branch"]), ms(1600), here, M);
        // the coral is gone, the chest is not
        let got = p.read(&said(&["Chest"]), ms(1800), here, M);
        assert!(got.iter().all(|g| g.names == said(&["Coral Branch"])) && got.len() == 2);
    }

    /// A play told in short: presses at `down` (milliseconds; the player `speed` metres a second to the right all the
    /// while), and a picture every 50 with the names `shown` has for it. What was told, with how sure it was.
    fn told(speed: f64, down: &[u64], shown: impl Fn(u64) -> Vec<&'static str>) -> Vec<(u64, Vec<String>, Sure)> {
        told_on(|n| speed * n as f64 / 1000.0, down, shown)
    }

    /// The same, the player so many metres to the right by then.
    fn told_on(way: impl Fn(u64) -> f64, down: &[u64], shown: impl Fn(u64) -> Vec<&'static str>) -> Vec<(u64, Vec<String>, Sure)> {
        let t0 = Instant::now() + Duration::from_secs(1);
        let at = |n: u64| Some((way(n) * M, 0.0));
        let (mut p, mut out) = (Pickups::default(), vec![]);
        for n in (0..6000).step_by(10) {
            let t = t0 + Duration::from_millis(n);
            p.step(down.iter().any(|d| (*d..d + 60).contains(&n)), at(n), M, t);
            if n % 50 == 0 && p.wants(t) || n % 300 == 0 {
                out.extend(p.read(&said(&shown(n)), t, at(n), M).into_iter().map(|g| ((g.when - t0).as_millis() as u64, g.names, g.sure)));
            }
        }
        out
    }

    /// What it came to in the end, press by press.
    fn in_the_end(told: &[(u64, Vec<String>, Sure)]) -> Vec<(u64, Vec<String>, Sure)> {
        let mut last: Vec<(u64, Vec<String>, Sure)> = vec![];
        for g in told {
            last.retain(|l| l.0 != g.0);
            last.push(g.clone());
        }
        last.sort_by_key(|l| l.0);
        last
    }

    fn from_to(name: &'static str, from: u64, to: u64) -> impl Fn(u64) -> Vec<&'static str> {
        move |n| if (from..to).contains(&n) { vec![name] } else { vec![] }
    }

    /// The owner's own words, 24 Dec 2026: "if i pick up things too fast, it wont count them". Pressed ten times a second
    /// from before the prompt came up; or once, the prompt up for a tenth of a second only.
    #[test]
    fn what_is_taken_fast_counts_once() {
        let ten: Vec<u64> = (0..20).map(|n| 1000 + n * 100).collect();
        for speed in [0.0, 5.0] {
            let got = told(speed, &ten, from_to("Dig", 1500, 1750));
            assert_eq!(got.iter().map(|g| g.2).collect::<Vec<_>>(), [Sure::Yes], "{got:?}");
            let got = told(speed, &[1500], from_to("Dig", 1500, 1650));
            assert_eq!(got, [(1500, said(&["Dig"]), Sure::Yes)]);
        }
        // four times a second, and no press on a picture with it: it came and went between two of them
        assert_eq!(told(5.0, &[760, 1000, 1240], from_to("Dig", 1100, 1300)), [(1240, said(&["Dig"]), Sure::Yes)]);
        // once, a tenth of a second before it was seen, and it went at once
        assert_eq!(told(5.0, &[850], from_to("Dig", 950, 1060)), [(850, said(&["Dig"]), Sure::Yes)]);
        // three one after the other, pressed all the while: three
        let got = told(5.0, &ten, |n| match n { 1300..1500 => vec!["Coral Branch"], 1900..2100 => vec!["Lunar Daisy"], 2500..2700 => vec!["Threadstar Plant"], _ => vec![] });
        assert_eq!(got.iter().map(|g| (g.1[0].as_str(), g.2)).collect::<Vec<_>>(), [("Coral Branch", Sure::Yes), ("Lunar Daisy", Sure::Yes), ("Threadstar Plant", Sure::Yes)]);
    }

    /// A press takes only what is there: not what has just left by itself, nor what comes up after it and is walked
    /// past, nor what would not be taken however often it was pressed for (the bag is full).
    #[test]
    fn what_a_press_cannot_have_taken_is_not_sure() {
        let sure = |got: Vec<(u64, Vec<String>, Sure)>| got.iter().any(|g| g.2 != Sure::No);
        assert!(!sure(told(5.0, &[1760], from_to("Coral Branch", 1200, 1750))), "it had gone");
        assert!(!sure(told(5.0, &[1000], from_to("Coral Branch", 1150, 1650))), "not there yet");
        // (pressed at once it was taken by the last of these; not when it had stayed for two before that)
        assert!(sure(told(5.0, &[1700], from_to("Coral Branch", 900, 2100))));
        assert!(!sure(told(5.0, &[1000, 1300, 1700], from_to("Coral Branch", 900, 2100))), "it had not helped");
        // (off at a walk, long after it was pressed for something else: slow, but no standing still)
        assert!(!sure(told_on(|n| 1.0 * n.saturating_sub(1500) as f64 / 1000.0, &[1000], from_to("Coral Branch", 900, 2500))), "left behind at a walk");
        // still there after all this time; and gone from a player who stands there: that is no walking off
        assert!(told(0.0, &[1000], from_to("Coral Branch", 900, 6000)).is_empty());
        assert!(sure(told(0.0, &[1000], from_to("Coral Branch", 900, 2500))));
    }

    /// The game hides its prompts while a chest is opened, and brings them back when that was broken off.
    #[test]
    fn a_prompt_that_is_back_was_no_pickup() {
        let chest = |n: u64| if (900..1300).contains(&n) || (2000..3000).contains(&n) { vec!["Chest"] } else { vec![] };
        let got = told(0.0, &[1100, 2800], chest);
        assert_eq!(got, [(1100, said(&["Chest"]), Sure::Yes), (1100, said(&["Chest"]), Sure::Not), (2800, said(&["Chest"]), Sure::Yes)]);
        // (missed by the reader on one picture it isn't gone: the same press may take it yet)
        let got = told(0.0, &[1300], |n| if n == 1450 { vec![] } else { from_to("Chest", 900, 1650)(n) });
        assert_eq!(got.iter().map(|g| (g.0, g.2)).collect::<Vec<_>>(), [(1300, Sure::Yes), (1300, Sure::Not), (1300, Sure::Yes)]);
    }

    /// Three pots beside each other, one after the other: all three prompts are hidden while one is taken, and the others
    /// that are back then are none of those had before. Nor is one that the reader missed on a picture.
    #[test]
    fn what_comes_back_is_not_what_was_taken_before() {
        let pots = |n: u64| match n { 900..1200 => vec!["Simple Clay Pot"; 3], 1500..2000 => vec!["Simple Clay Pot"; 2], 2300..2800 => vec!["Simple Clay Pot"], _ => vec![] };
        let got = in_the_end(&told(0.0, &[1100, 1900, 2700], pots));
        assert_eq!(got.iter().map(|g| (g.0, g.2)).collect::<Vec<_>>(), [(1100, Sure::Yes), (1900, Sure::Yes), (2700, Sure::Yes)]);
        let corals = |n: u64| match n { 900..1200 => vec!["Coral Branch"; 2], 1800 => vec![], _ => vec!["Coral Branch"] };
        assert_eq!(told(0.0, &[1100], corals).iter().map(|g| (g.0, g.2)).collect::<Vec<_>>(), [(1100, Sure::Yes)]);
    }

    /// One prompt may stand in another's name: an Abnormal Coral Branch is no Coral Branch, though the reader may put a
    /// letter before a name or lose its end.
    #[test]
    fn a_name_that_holds_another_is_another() {
        assert!(!like("Coral Branch", "Abnormal Coral Branch") && !like("Abnormal Coral Branch", "Coral Branch"));
        assert!(like("a Coral Branch", "Coral Branch") && like("Coral Branch", "a Coral Branch") && like("Coral Br", "Coral Branch"));
        let both = |n: u64| match n { 900..1200 => vec!["Abnormal Coral Branch", "Coral Branch"], _ => vec!["Coral Branch"] };
        assert_eq!(told(0.0, &[1100], both), [(1100, said(&["Abnormal Coral Branch"]), Sure::Yes)]);
        // and it is that one's pin that is marked, though the other is nearer
        let world = row_of(&[("Coral Branch", 0.5, 900), ("Abnormal Coral Branch", 1.5, 900)]);
        assert_eq!(picked(&world, &said(&["Abnormal Coral Branch"]), (0.0, 0.0), 0.0, None, |_| false), [1]);
        assert_eq!(picked(&world, &said(&["Coral Branch"]), (0.0, 0.0), 0.0, None, |_| false), [0]);
    }

    /// A small world: each thing's name, how many metres to the right it lies, and after how many seconds it is back.
    fn row_of(things: &[(&str, f64, u32)]) -> crate::world::World {
        use crate::world::{Kind, Pin, REGIONS, World};
        let mut kinds: Vec<Kind> = vec![];
        let pins = things.iter().map(|&(name, x, respawn)| {
            let kind = kinds.iter().position(|k| k.name == name).unwrap_or_else(|| { kinds.push(Kind { id: format!("items|{name}"), name: name.into(), layer: "items".into() }); kinds.len() - 1 });
            Pin { x: (x * REGIONS[1].metre) as f32, y: 0.0, layer: "items".into(), icon: 0, kind, key: format!("{name}@{x}"), respawn: Some(respawn), check: None, height: None, badge: None, rematch: 0, when: vec![] }
        }).collect();
        World::of(&REGIONS[1], pins, kinds)
    }

    /// The prompt of a daisy that was picked is seen: it is back. Not while another beside it can be the one, and of two the nearer.
    #[test]
    fn a_prompt_seen_brings_its_pin_back() {
        let w = row_of(&[("Lunar Daisy", 0.0, crate::world::UNSURE), ("Lunar Daisy", 3.0, crate::world::UNSURE), ("Red Cap", 1.0, 900), ("Lunar Daisy", 90.0, crate::world::UNSURE)]);
        let names = |n: &[&str]| n.iter().map(|s| s.to_string()).collect::<Vec<String>>();
        let see = |n: &[&str], marked: &[usize], settled: &[usize]| seen_again(&w, &names(n), (0.5 * w.region.metre, 0.0), |i| marked.contains(&i), |i| settled.contains(&i), |_| true);
        assert_eq!(see(&["Lunar Daisy"], &[0, 1, 2, 3], &[0, 1, 3]), [0]);
        assert_eq!(see(&["Lunar Daisy", "Red Cap", "Lunar Daisy"], &[0, 1, 2, 3], &[0, 1, 3]), [0, 1]);
        assert!(see(&["Lunar Daisy"], &[0], &[0]).is_empty(), "the other one's");
        assert!(see(&["Lunar Daisy"], &[0, 1], &[]).is_empty(), "just marked");
        assert!(see(&["Red Cap"], &[0, 1, 2], &[0, 1]).is_empty());
        // one marked by hand, its prompt still up: that is its own, not that of the one long gone beside it
        assert!(see(&["Lunar Daisy"], &[0, 1], &[1]).is_empty(), "the one just marked");
        // an unmarked one further off than the game offers anything
        let w = row_of(&[("Red Cap", 0.0, crate::world::UNSURE), ("Red Cap", 5.0, crate::world::UNSURE)]);
        assert_eq!(seen_again(&w, &names(&["Red Cap"]), (0.3 * w.region.metre, 0.0), |i| i == 0, |i| i == 0, |_| true), [0]);
        // (and a marked one that far off has no prompt here)
        assert!(seen_again(&w, &names(&["Red Cap"]), (0.3 * w.region.metre, 0.0), |i| i == 1, |i| i == 1, |_| true).is_empty());
    }

    /// The first of a patch was just picked up, and the prompt of the next, long marked, is seen: that one is back. Not while the
    /// first one's prompt may come back, and not where the player marked it by hand.
    #[test]
    fn the_next_of_a_patch_is_back() {
        let w = row_of(&[("Lunar Daisy", 0.0, crate::world::UNSURE), ("Lunar Daisy", 2.0, crate::world::UNSURE)]);
        let (t, s) = (Instant::now(), |s: u64| Duration::from_secs(s));
        let mut had = Had::default();
        let see = |had: &Had, ago: u64| seen_again(&w, &said(&["Lunar Daisy"]), (w.region.metre, 0.0), |_| true, |i| i == 1, |i| had.still(&w, i, (i == 0).then_some(ago), t + s(ago)));
        assert!(see(&had, 5).is_empty(), "marked by hand");
        assert_eq!(see(&had, 60), [1], "a minute after");
        had.told(&w, &[0], t);
        assert!(see(&had, 2).is_empty(), "its prompt may be back");
        assert_eq!(see(&had, 5), [1]);
        had.forget(&w, &[0]);
        assert!(see(&had, 5).is_empty());
    }

    /// A plant that is back beside one of its name that was never picked: picked again, its own mark is made anew. The one long
    /// gone is not meant where the other is as near.
    #[test]
    fn a_plant_picked_again_marks_no_neighbour() {
        let w = row_of(&[("Red Cap", 0.0, crate::world::UNSURE), ("Red Cap", 4.6, crate::world::UNSURE)]);
        let picked = |x: f64, away: bool| {
            let t = Instant::now();
            let p = Picked { names: said(&["Red Cap"]), at: (x * w.region.metre, 0.0), went: 0.0, when: t, height: None, by: By::Prompt, sure: Sure::Yes };
            Ledger::default().hear_with(&w, &p, None, |i| i == 0, |i| away && i == 0, t).mark
        };
        assert_eq!((picked(0.3, true), picked(3.0, true), picked(1.6, true)), (vec![0], vec![1], vec![1]));
        assert_eq!(picked(0.3, false), [1], "only just marked");
        // (an unmarked one near enough to have been offered is the likelier one)
        let w = row_of(&[("Red Cap", 0.0, crate::world::UNSURE), ("Red Cap", 3.5, crate::world::UNSURE)]);
        let t = Instant::now();
        let p = Picked { names: said(&["Red Cap"]), at: (0.3 * w.region.metre, 0.0), went: 0.0, when: t, height: None, by: By::Prompt, sure: Sure::Yes };
        assert_eq!(Ledger::default().hear_with(&w, &p, None, |i| i == 0, |i| i == 0, t).mark, [1]);
    }

    /// The upper of two prompts is taken, the list goes for a while, and the shortcut is pressed out of habit: it waits for what
    /// the prompt says, and never marks the chest that still stands there. As the plug-in runs: a picture each 100 ms, told 400
    /// ms later.
    #[test]
    fn the_shortcut_waits_while_the_list_is_gone() {
        let w = row_of(&[("Red Cap", 1.5, 900), ("Chest", 0.5, crate::world::NEVER)]);
        let m = w.region.metre;
        let play = |goes: u64, back: Option<u64>, short: u64, walk: f64| {
            let t0 = Instant::now() + Duration::from_secs(1);
            let ms = |n: u64| t0 + Duration::from_millis(n);
            let gone = 1000 + goes;
            let x = |n: u64| n.saturating_sub(gone) as f64 / 1000.0 * walk;
            let (mut p, mut l, mut marks) = (Pickups::default(), Ledger::default(), Vec::<usize>::new());
            for n in (0..6000u64).step_by(10) {
                let at = (x(n) * m, 0.0);
                p.step((1000..1060).contains(&n), Some(at), m, ms(n));
                if let Some(t) = n.checked_sub(400).filter(|t| t % 100 == 0) {
                    let names: &[&str] = if t < gone { &["Red Cap", "Chest"] } else if back.is_some_and(|b| t >= gone + b) && x(t) < 2.5 { &["Chest"] } else { &[] };
                    for g in p.read(&said(names), ms(t), Some((x(t) * m, 0.0)), m) {
                        let d = l.hear(&w, &g, None, |i| marks.contains(&i), ms(n));
                        marks.retain(|k| !d.unmark.contains(k));
                        marks.extend(d.mark);
                    }
                }
                if n >= 1000 { l.button(&w, Some((0.0, 0.0)), ms(1000)); }
                if n == 1000 + short { l.press(&w, Some(at), Some(ms(1000)), ms(n)); }
                if let Some(Shortcut::Mark(at, pins)) = l.shortcut(&w, ms(n), None, |_| true, |i| marks.contains(&i), |at| beside(&w, at, None, &[], |i| !marks.contains(&i))) {
                    marks.extend(&pins);
                    if let Some(at) = at { l.marked(&w, &pins, at, ms(n)); }
                }
            }
            marks
        };
        for walk in [0.0, 5.0] { for back in [Some(200), Some(400), Some(600), Some(1400), None] { for goes in [60, 150, 250, 400] { for short in [300, 600, 900, 1100, 1300, 1600] {
            assert!(!play(goes, back, short, walk).contains(&1), "gone after {goes} ms, back {back:?}, pressed after {short}, at {walk} m/s");
        } } } }
    }

    /// Something is taken and the whole list goes for a moment, then the other prompt is back: nothing is said of either before.
    /// Where neither comes back it was one of them.
    #[test]
    fn a_list_gone_for_a_moment_says_nothing_yet() {
        let run = |back: bool| {
            let (mut p, t) = (Pickups::default(), Instant::now());
            let ms = |n: u64| t + Duration::from_millis(n);
            let mut got = vec![];
            for n in (0..=2700).step_by(100) {
                let names: &[&str] = match n { 0..=500 => &["Starine", "Dreamtide Bloom"], 1000.. if back => &["Dreamtide Bloom"], _ => &[] };
                got.extend(p.read(&said(names), ms(n), Some((0.0, 0.0)), 1.0).into_iter().map(|g| (n, g)));
                if n == 300 { p.step(true, Some((0.0, 0.0)), 1.0, ms(330)); p.step(false, Some((0.0, 0.0)), 1.0, ms(380)); }
            }
            got
        };
        let (back, gone) = (run(true), run(false));
        assert!(back.iter().all(|(_, g)| g.sure != Sure::One) && back.iter().any(|(_, g)| g.sure == Sure::Yes && g.names == said(&["Starine"])), "{back:?}");
        assert!(gone.iter().any(|(n, g)| g.sure == Sure::One && (1200..=1300).contains(n)), "{gone:?}");
    }

    /// Two daisies side by side, passed on the run and pressed at once: both prompts go together, so one was taken. They go one
    /// after the other where the player only passed.
    #[test]
    fn two_alike_gone_at_once_are_one_taken() {
        let daisies = |n: usize| vec!["Lunar Daisy".to_string(); n];
        let run = |second: usize| {
            let (mut p, t) = (Pickups::default(), Instant::now());
            let ms = |n: u64| t + Duration::from_millis(n);
            let at = |n: u64| Some((n as f64 * 0.006, 0.0));
            let mut got = vec![];
            for (n, names) in [(0, 0), (100, 1), (200, 2), (290, second), (330, 0), (430, 0), (1000, 0), (2700, 0)] {
                got.extend(p.read(&daisies(names), ms(n), at(n), 1.0));
                if n == 200 { p.step(true, at(265), 1.0, ms(265)); p.step(false, at(275), 1.0, ms(275)); }
            }
            got.iter().filter(|g| matches!(g.sure, Sure::One | Sure::Yes)).count()
        };
        assert!(run(2) > 0 && run(1) == 0, "{} {}", run(2), run(1));
    }

    /// A prompt that could be of either; one of the two is ticked by the game, or marked by hand: when it turns out to have been
    /// of the other one, that is marked and the tick stays. A mark of the prompt's own goes.
    #[test]
    fn a_tick_of_the_games_is_never_taken_back() {
        let w = row_of(&[("Lunar Daisy", 0.0, crate::world::NEVER), ("Hollow Stump", 1.0, crate::world::NEVER)]);
        let (t, m) = (Instant::now(), w.region.metre);
        let s = |n: f64| t + Duration::from_secs_f64(n);
        let told = |names: &[&str], sure: Sure| Picked { names: said(names), at: (0.4 * m, 0.0), went: 0.0, when: s(0.0), height: None, by: By::Prompt, sure };
        let mut l = Ledger::default();
        assert!(l.hear(&w, &told(&["Lunar Daisy", "Hollow Stump"], Sure::No), None, |_| false, s(0.2)).mark.is_empty());
        l.marked(&w, &[0], (0.4 * m, 0.0), s(0.3));
        let now = l.hear(&w, &told(&["Hollow Stump"], Sure::Yes), None, |i| i == 0, s(0.6));
        assert_eq!((now.mark, now.unmark), (vec![1], vec![]));
        // and told so again, nothing changes
        let again = l.hear(&w, &told(&["Hollow Stump"], Sure::Yes), None, |_| true, s(0.7));
        assert_eq!((again.mark, again.unmark), (vec![], vec![]));
        let mut l = Ledger::default();
        assert_eq!(l.hear(&w, &told(&["Lunar Daisy"], Sure::Yes), None, |_| false, s(0.2)).mark, [0]);
        let now = l.hear(&w, &told(&["Hollow Stump"], Sure::Yes), None, |i| i == 0, s(0.6));
        assert_eq!((now.mark, now.unmark), (vec![1], vec![0]));
    }

    /// Of a dig spot and a coral beside it, both hidden while one is taken, it is the one that isn't back; the uppermost
    /// for a player who went on.
    #[test]
    fn of_two_gone_at_once_the_list_says_which() {
        let list = |back: &'static [&'static str]| move |n: u64| match n { 900..1200 => vec!["Coral Branch", "Dig"], 2600.. => back.to_vec(), _ => vec![] };
        let last = |got: &[(u64, Vec<String>, Sure)]| got.last().map(|g| (g.1.clone(), g.2)).unwrap();
        let got = told(0.0, &[1000], list(&["Coral Branch"]));
        assert!(got[0].2 == Sure::No && got.iter().any(|g| g.2 == Sure::One), "told of at once, one of them once the list stays away: {got:?}");
        assert_eq!(last(&got), (said(&["Dig"]), Sure::Yes));
        assert_eq!(last(&told(0.0, &[1000], list(&["Dig"]))), (said(&["Coral Branch"]), Sure::Yes));
        assert_eq!(last(&told(0.0, &[1000], list(&["Coral Branch", "Dig"]))).1, Sure::Not);
        assert_eq!(last(&told(5.0, &[1000], list(&[]))), (said(&["Coral Branch", "Dig"]), Sure::Yes));
        // (one is seen to be back a moment before the other: that one isn't taken for it)
        let got = told(0.0, &[1000], |n| match n { 2600..2700 => vec!["Coral Branch"], n => list(&["Coral Branch", "Dig"])(n) });
        assert!(got.iter().all(|g| g.2 != Sure::Yes) && last(&got).1 == Sure::Not, "{got:?}");
    }

    /// On the run past a coral and a daisy, pressed once: that is for the uppermost, and the daisy's prompt goes because the
    /// player runs on. It was the daisy only if the coral's is there long after, for then the player had chosen the other.
    #[test]
    fn on_the_run_the_button_is_for_the_uppermost() {
        let both = |coral: u64| move |n: u64| match n { 900..1300 => vec!["Coral Branch", "Lunar Daisy"], n if (1300..coral).contains(&n) => vec!["Coral Branch"], _ => vec![] };
        let marked = |speed: f64, coral: u64| told(speed, &[1100], both(coral)).into_iter().filter(|g| g.2 != Sure::No).map(|g| (g.1, g.2)).collect::<Vec<_>>();
        assert_eq!(marked(5.0, 1450), []);
        assert_eq!(marked(5.0, 1900), [(said(&["Lunar Daisy"]), Sure::Yes)]);
        // who stands there runs from nothing; and the uppermost gone first is what it was pressed for
        assert_eq!(marked(0.0, 3000), [(said(&["Lunar Daisy"]), Sure::Yes)]);
        let got = told(5.0, &[1100], |n| match n { 900..1300 => vec!["Coral Branch", "Lunar Daisy"], 1300..1450 => vec!["Lunar Daisy"], _ => vec![] });
        assert_eq!(got, [(1100, said(&["Coral Branch"]), Sure::Yes)]);
        // (nor is it the daisy for one who stops there, though its prompt stays away: that one press was for either)
        let got = told_on(|n| n.min(1500) as f64 / 1000.0 * 5.0, &[1100], both(1450));
        assert!(got.iter().all(|g| g.2 == Sure::No), "{got:?}");
        // pressed again and again, the coral is had all the same
        let got = told(5.0, &[1000, 1120, 1240, 1360], both(1450));
        assert_eq!(got.iter().filter(|g| g.2 != Sure::No).map(|g| (g.1.clone(), g.2)).collect::<Vec<_>>(), [(said(&["Coral Branch"]), Sure::Yes)]);
    }

    /// The follower's turns told in short, one every 30 ms, beside one coral: pressed once at 1100; the minimap on the
    /// screen where `up` says so, the player so many metres to the right by then, a picture at every turn, read by the next,
    /// with the coral's prompt on it where `shown` says so. What was told, and at which turn.
    fn turns(up: impl Fn(u64) -> bool, way: impl Fn(u64) -> f64, shown: impl Fn(u64) -> bool) -> Vec<(u64, Sure, u64)> {
        let world = row_of(&[("Coral Branch", 0.0, 900)]);
        let t0 = Instant::now() + Duration::from_secs(1);
        let ms = |n: u64| t0 + Duration::from_millis(n);
        let (mut trail, mut looks, mut with, mut out) = (Trail::default(), Looks::<u64>::default(), vec![], vec![]);
        for n in (0..12_000).step_by(30) {
            if up(n) {
                trail.keep(Step { when: ms(n), map: world.region.id, at: (way(n) * world.region.metre, 0.0), height: None });
            }
            let turn = Turn { now: ms(n), world: &world, trail: &trail, up: up(n).then(|| ms(n)), near: true };
            let changes = if n == 1110 { vec![(true, ms(1100)), (false, ms(1105))] } else { vec![] };
            let read: Vec<_> = with.drain(..).map(|of| (said(if shown(of) { &["Coral Branch"] } else { &[] }), ms(of))).collect();
            let told = looks.turn(&turn, changes, read.into_iter(), |_| Some((n, ms(n))), |of, _, _| with.push(of));
            out.extend(told.into_iter().map(|g| ((g.when - t0).as_millis() as u64, g.sure, n)));
        }
        out
    }

    /// A talk begun, or a door opened, beside a coral takes its prompt off the screen, and the minimap a moment later: that
    /// says nothing of the coral, however long it takes.
    #[test]
    fn prompts_gone_with_the_minimap_say_nothing() {
        let sure = |got: &[(u64, Sure, u64)]| got.iter().map(|g| g.1).collect::<Vec<_>>();
        let (stands, always) = (|_: u64| 0.0, |_: u64| true);
        let gone = |n: u64| n < 1290;
        // the minimap there all the while: it was taken, and is told of when that is known
        let got = turns(always, stands, gone);
        assert_eq!(sure(&got), [Sure::Yes]);
        assert!((1290 + 400..1290 + 500).contains(&got[0].2), "{got:?}");
        // missed for a look or two only it was there all the time
        assert_eq!(sure(&turns(|n| !(1320..1440).contains(&n), stands, gone)), [Sure::Yes]);
        for (from, until) in [(1290, 5000), (1410, 5000), (1590, 9000)] {
            let talk = |n: u64| !(from..until).contains(&n);
            // back on the screen, the prompt a little later; or the door led elsewhere
            assert_eq!(turns(talk, stands, |n| n < 1290 || n > until + 250), []);
            assert_eq!(turns(|n| n < from, stands, gone), []);
            // the player off at once, or it is not back though they stand there: only then it was a pickup, and a menu
            // opened after it
            let off = turns(talk, |n| n.saturating_sub(until) as f64 / 1000.0 * 5.0, gone);
            assert!(sure(&off).iter().all(|s| *s == Sure::No), "{off:?}");
            assert_eq!(sure(&turns(talk, stands, gone)), [Sure::Yes]);
        }
        // a while after it went the screen is covered, and nothing that is back after that was taken: the time under the
        // cover doesn't count
        let got = turns(|n| !(2400..7000).contains(&n), stands, |n| n < 1290 || n > 7250);
        assert_eq!(sure(&got), [Sure::Yes, Sure::Not]);
    }

    /// Pressed ten times a second, up and down between two of the follower's turns: each press with its own time.
    #[test]
    fn every_press_has_its_own_time() {
        let t0 = Instant::now();
        let ms = |n: u64| t0 + Duration::from_millis(n);
        let mut b = Button::default();
        // (what Windows says: down now; the lowest bit: pressed since it was last asked)
        let looks = [(0, 0, false), (12, i16::MIN | 1, false), (24, i16::MIN, false), (36, 0, false), (48, i16::MIN | 1, false), (60, 0, false), (72, 1, false), (84, 0, true), (96, 0, false), (900, 1, false)];
        let got: Vec<_> = looks.iter().flat_map(|&(n, f, y)| b.changes(f, y, ms(n))).map(|c| (c.0, (c.1 - t0).as_millis())).collect();
        assert_eq!(got, [(true, 12), (false, 36), (true, 48), (false, 60), (true, 72), (false, 72), (true, 84), (false, 96)], "and none from a pause");
    }

    /// The pictures: had more often where it matters, none kept twice, and read only when a press wants them: the last
    /// one from before it, then each one after.
    #[test]
    fn pictures_are_read_when_a_press_wants_them() {
        use crate::world::{Kind, Pin, REGIONS, World};
        let pin = Pin { x: 0.0, y: 0.0, layer: "items".into(), icon: 0, kind: 0, key: "coral".into(), respawn: Some(900), check: None, height: None, badge: None, rematch: 0, when: vec![] };
        let world = World::of(&REGIONS[1], vec![pin], vec![Kind { id: "items|Coral Branch".into(), name: "Coral Branch".into(), layer: "items".into() }]);
        let t0 = Instant::now() + Duration::from_secs(1);
        let ms = |n: u64| t0 + Duration::from_millis(n);
        let mut trail = Trail::default();
        trail.keep(Step { when: t0, map: world.region.id, at: (3.0, 0.0), height: Some(12.0) });
        let mut looks = Looks::<u64>::default();
        // a turn every 30 ms, and at each a picture the app took at most a tenth of a second before, or not at all
        let mut run = |from: u64, to: u64, near: bool, presses: &[u64], names: &[&str]| {
            let (mut paces, mut read, mut told, mut with) = (vec![], vec![], vec![], vec![]);
            for n in (from..to).step_by(30) {
                trail.keep(Step { when: ms(n), map: world.region.id, at: (3.0, 0.0), height: Some(12.0) });
                let turn = Turn { now: ms(n), world: &world, trail: &trail, up: Some(ms(n)), near };
                let changes = presses.iter().filter(|p| (n..n + 30).contains(p)).flat_map(|&p| [(true, ms(p)), (false, ms(p + 5))]).collect();
                let back: Vec<_> = with.drain(..).map(|taken| (said(names), taken)).collect();
                told.extend(looks.turn(&turn, changes, back.into_iter(), |every| { paces.push(every.as_millis()); Some((n, ms(n / 100 * 100))) }, |of, taken, for_| { assert_eq!(for_, ["Coral Branch"]); read.push(of / 100 * 100); with.push(taken); }));
            }
            (paces, read, told)
        };
        let (paces, read, _) = run(0, 1500, false, &[], &[]);
        assert!(paces.iter().all(|p| *p == 250) && paces.len() == 6, "nothing to pick up: {paces:?}");
        assert_eq!(read.len(), 2, "once a second, for the player's height: {read:?}");
        let (paces, read, _) = run(1500, 1950, true, &[], &["Coral Branch"]);
        assert!(paces.iter().all(|p| *p == 100) && paces.len() == 4, "beside a pin not marked yet: {paces:?}");
        assert!(read.is_empty(), "{read:?}");
        // pressed: at every turn, and the newest from before it is read, then each one after, none of them twice
        let (paces, read, told) = run(1950, 2310, true, &[1960], &["Coral Branch"]);
        assert_eq!(paces[..5], [33; 5]);
        assert_eq!(read, [1900, 2000, 2100, 2200]);
        assert!(told.is_empty(), "it is there still");
        // (told of once the minimap has been there for a while after it went)
        let (_, _, told) = run(2310, 2700, true, &[], &[]);
        assert!(told.is_empty());
        let (_, _, told) = run(2700, 2900, true, &[], &[]);
        assert_eq!(told.iter().map(|g| (g.when, g.height, g.sure)).collect::<Vec<_>>(), [(ms(1960), Some(12.0), Sure::Yes)]);
    }

    /// One pickup marks one pin: told again, by the loot message too, or by that first. And its mark is taken back when it
    /// was none.
    #[test]
    fn a_pickup_is_marked_once_whoever_tells_of_it() {
        use crate::world::{Kind, NEVER, Pin, REGIONS, World};
        let kinds = ["Coral Branch", "Chest"].map(|n| Kind { id: n.into(), name: n.into(), layer: "items".into() }).to_vec();
        let pin = |x: f64, kind: usize, respawn: u32| Pin { x: (x * REGIONS[1].metre) as f32, y: 0.0, layer: "items".into(), icon: 0, kind, key: format!("{x}/{kind}"), respawn: Some(respawn), check: None, height: None, badge: None, rematch: 0, when: vec![] };
        let world = World::of(&REGIONS[1], vec![pin(1.0, 0, 900), pin(2.0, 0, 900), pin(3.0, 0, 900), pin(1.5, 1, NEVER), pin(4.5, 1, NEVER)], kinds);
        let t0 = Instant::now() + Duration::from_secs(1);
        // (each told: by whom, what, how sure, where, how far on, when)
        let play = |told: &[(By, &[&str], Sure, f64, f64, u64)]| {
            let (mut ledger, mut marks, mut all) = (Ledger::default(), vec![], vec![]);
            for &(by, names, sure, x, went, when) in told {
                let p = Picked { names: said(names), at: (x * world.region.metre, 0.0), went, when: t0 + Duration::from_millis(when), height: None, by, sure };
                let told = ledger.hear(&world, &p, None, |i| marks.contains(&i), p.when);
                marks.retain(|m| !told.unmark.contains(m));
                marks.extend(told.mark);
                all.push(marks.clone());
            }
            all
        };
        let (coral, chest): (&[&str], &[&str]) = (&["Coral Branch"], &["Chest"]);
        use By::{Loot, Prompt};
        use Sure::{No, Not, One, Yes};
        // the prompt first, or the loot; and three corals in two seconds are three
        assert_eq!(play(&[(Prompt, coral, Yes, 0.0, 0.0, 0), (Prompt, coral, Yes, 0.0, 0.0, 0), (Loot, coral, Yes, 0.0, 0.0, 300)]), [[0], [0], [0]]);
        assert_eq!(play(&[(Loot, coral, Yes, 0.0, 0.0, 300), (Prompt, coral, Yes, 0.0, 0.0, 0)]), [[0], [0]]);
        let three = play(&[(Prompt, coral, Yes, 1.0, 0.0, 0), (Prompt, coral, Yes, 2.0, 0.0, 700), (Loot, coral, Yes, 1.0, 0.0, 200), (Loot, coral, Yes, 2.0, 0.0, 900), (Loot, coral, Yes, 3.0, 0.0, 1500), (Prompt, coral, Yes, 3.0, 0.0, 1400)]);
        assert_eq!(three, [vec![0], vec![0, 1], vec![0, 1], vec![0, 1], vec![0, 1, 2], vec![0, 1, 2]]);
        // not sure: only when the loot says so, and where the prompt was pressed at
        assert_eq!(play(&[(Prompt, coral, No, 2.1, 0.0, 0), (Loot, coral, Yes, 0.0, 0.0, 400)]), [vec![], vec![1]]);
        // one of two: marked when only one has a pin, else once it is known which
        assert_eq!(play(&[(Prompt, &["Talk", "Chest"], One, 1.0, 0.0, 0)]), [[3]]);
        assert_eq!(play(&[(Prompt, &["Coral Branch", "Chest"], One, 1.0, 0.0, 0), (Prompt, chest, Yes, 1.0, 0.0, 0)]), [vec![], vec![3]]);
        assert_eq!(play(&[(Prompt, &["Coral Branch", "Chest"], Yes, 1.0, 0.0, 0), (Prompt, chest, Yes, 1.0, 0.0, 0)]), [[0], [3]], "it was the other after all");
        // it was none; but not where the loot has been seen, nor where they have come to the next one, which can't be with a
        // chest (nobody opens two within two seconds)
        assert_eq!(play(&[(Prompt, chest, Yes, 1.0, 0.0, 0), (Prompt, chest, Not, 4.0, 3.0, 0)]), [vec![3], vec![]]);
        assert_eq!(play(&[(Prompt, chest, Yes, 1.0, 0.0, 0), (Loot, chest, Yes, 1.0, 0.0, 1400), (Prompt, chest, Not, 1.0, 0.1, 0)]), [[3], [3], [3]]);
        assert_eq!(play(&[(Prompt, coral, Yes, 0.0, 0.0, 0), (Prompt, coral, Not, 0.1, 0.1, 0)]), [vec![0], vec![]]);
        assert_eq!(play(&[(Prompt, coral, Yes, 0.0, 0.0, 0), (Prompt, coral, Not, 1.8, 1.8, 0)]), [[0], [0]]);
        // told of with nothing left that it can have been: that takes no mark back
        assert_eq!(play(&[(Prompt, coral, Yes, 0.0, 0.0, 0), (Prompt, &[], No, 0.0, 0.0, 0)]), [[0], [0]]);
    }

    /// What the player marks by the shortcut and picks up with the button is one thing, whichever comes first; the next one
    /// of its name is another.
    #[test]
    fn a_pickup_and_the_shortcut_are_one() {
        #[derive(Clone, Copy, PartialEq)]
        enum Told { Prompt(Sure, f64), Loot(f64), Shortcut(f64), Tick(usize) }
        use Told::{Loot, Prompt, Shortcut, Tick};
        let world = row_of(&[("Coral Branch", 0.0, 900), ("Coral Branch", 3.0, 900), ("Coral Branch", 5.0, 900), ("source:clay_pot", 5.5, crate::world::NEVER)]);
        let (t0, metre) = (Instant::now() + Duration::from_secs(1), world.region.metre);
        let ms = |n: u64| t0 + Duration::from_millis(n);
        // (each: what, and when: for the prompt and the loot when the button was pressed, and when it is told. The main loop
        // turns every 20 ms)
        let play = |all: &[(Told, u64, u64)]| {
            let (mut ledger, mut marks) = (Ledger::default(), vec![]);
            for now in (0..9000).step_by(20) {
                for (what, when, _) in all.iter().filter(|a| a.2 == now) {
                    match what {
                        Prompt(_, x) | Loot(x) => {
                            let (by, sure) = if let Prompt(sure, _) = what { (By::Prompt, *sure) } else { (By::Loot, Sure::Yes) };
                            let p = Picked { names: said(&["Coral Branch"]), at: (x * metre, 0.0), went: 0.0, when: ms(*when), height: None, by, sure };
                            let told = ledger.hear(&world, &p, None, |i| marks.contains(&i), ms(now));
                            marks.retain(|m| !told.unmark.contains(m));
                            marks.extend(told.mark);
                        }
                        Shortcut(x) => {
                            let down = all.iter().filter(|a| matches!(a.0, Prompt(..) | Loot(_)) && a.1 <= now).map(|a| a.1).max();
                            ledger.press(&world, Some((x * metre, 0.0)), down.map(ms), ms(now));
                        }
                        Tick(i) => {
                            ledger.marked(&world, &[*i], (0.0, 0.0), ms(now));
                            marks.push(*i);
                        }
                    }
                }
                if let Some(super::Shortcut::Mark(Some(at), pins)) = ledger.shortcut(&world, ms(now), None, |_| true, |i| marks.contains(&i), |at| beside(&world, at, None, &[], |i| !marks.contains(&i))) {
                    ledger.marked(&world, &pins, at, ms(now));
                    marks.extend(pins);
                }
            }
            marks
        };
        use Sure::{No, Not, Yes};
        // picked up, marked by itself, and the shortcut pressed out of habit; the other way round; and before it is told,
        // the player on the way to the next one by then
        assert_eq!(play(&[(Prompt(Yes, 0.5), 0, 600), (Shortcut(0.5), 900, 900)]), [0]);
        assert_eq!(play(&[(Shortcut(0.5), 0, 0), (Prompt(Yes, 0.5), 1500, 2100)]), [0]);
        assert_eq!(play(&[(Shortcut(2.4), 300, 300), (Prompt(Yes, 0.5), 0, 700)]), [0]);
        // three in a row, the shortcut after each
        assert_eq!(play(&[(Prompt(Yes, 0.5), 0, 600), (Shortcut(1.0), 300, 300), (Prompt(Yes, 2.6), 1000, 1700), (Shortcut(4.0), 1600, 1600), (Prompt(Yes, 5.0), 2000, 2700), (Shortcut(5.0), 3000, 3000)]), [0, 1, 2]);
        // pressed twice at once it is for the same, and later for the next
        assert_eq!(play(&[(Prompt(Yes, 0.5), 0, 600), (Shortcut(0.5), 900, 900), (Shortcut(0.5), 1100, 1100)]), [0]);
        assert_eq!(play(&[(Prompt(Yes, 0.5), 0, 600), (Shortcut(0.5), 900, 900), (Shortcut(1.8), 1900, 1900)]), [0, 1]);
        // on to a pot since, and right beside it: it is for that; but not so soon after the button, nor nearer to what was
        // picked up
        assert_eq!(play(&[(Prompt(Yes, 5.0), 0, 600), (Shortcut(5.6), 1900, 1900)]), [2, 3]);
        assert_eq!(play(&[(Prompt(Yes, 5.0), 0, 600), (Shortcut(5.6), 700, 700)]), [2]);
        assert_eq!(play(&[(Prompt(Yes, 5.0), 0, 600), (Shortcut(5.1), 1900, 1900)]), [2]);
        // the button pressed for nothing: the shortcut does its work a moment later, for where it was pressed
        assert_eq!(play(&[(Prompt(No, 2.6), 0, 600), (Shortcut(2.6), 500, 500)]), [1]);
        // all three witnesses, in any order
        assert_eq!(play(&[(Prompt(Yes, 0.5), 0, 600), (Shortcut(0.5), 900, 900), (Loot(0.5), 100, 2500)]), [0]);
        assert_eq!(play(&[(Shortcut(0.5), 200, 200), (Loot(0.5), 100, 1300), (Prompt(Yes, 0.5), 0, 1900)]), [0]);
        assert_eq!(play(&[(Shortcut(0.5), 200, 200), (Loot(0.5), 100, 1800), (Prompt(Yes, 0.5), 0, 2000)]), [0]);
        assert_eq!(play(&[(Tick(0), 500, 500), (Prompt(Yes, 0.5), 0, 900), (Shortcut(0.5), 2600, 2600)]), [0, 1], "the last one is meant for the next");
        // the next one of the name is another: picked up nearer to it
        assert_eq!(play(&[(Shortcut(0.5), 0, 0), (Prompt(Yes, 2.6), 1500, 2100)]), [0, 1]);
        assert_eq!(play(&[(Shortcut(0.5), 0, 0), (Prompt(Yes, 0.5), 600, 1200), (Prompt(Yes, 2.6), 1500, 2100)]), [0, 1]);
        assert_eq!(play(&[(Prompt(Yes, 0.5), 0, 600), (Shortcut(1.8), 2700, 2700)]), [0, 1]);
        // told of twice, more sure the second time: what the player marked in between was it
        assert_eq!(play(&[(Prompt(No, 0.5), 0, 600), (Shortcut(0.5), 900, 900), (Prompt(Yes, 0.5), 0, 1300)]), [0]);
        assert_eq!(play(&[(Prompt(No, 0.5), 0, 600), (Shortcut(0.5), 900, 900), (Prompt(Yes, 0.5), 0, 1900)]), [0]);
        // it was not picked up at first (a full bag): what the player marked stays, and the next press takes that very thing
        assert_eq!(play(&[(Shortcut(0.5), 0, 0), (Prompt(Yes, 0.5), 300, 900), (Prompt(Not, 0.5), 300, 1600), (Prompt(Yes, 0.5), 2000, 2600)]), [0]);
        assert_eq!(play(&[(Prompt(Yes, 0.5), 0, 600), (Shortcut(0.5), 900, 900), (Prompt(Not, 0.5), 0, 1600), (Prompt(Yes, 0.5), 2000, 2600)]), [0]);
        assert_eq!(play(&[(Prompt(Yes, 0.5), 0, 600), (Prompt(Not, 0.5), 0, 1600)]), Vec::<usize>::new(), "nobody else marked it");
        // long after, it is another
        assert_eq!(play(&[(Shortcut(0.5), 0, 0), (Prompt(Yes, 0.5), 5000, 5600)]), [0, 1]);
    }

    /// A plant that is found once in one place and grows back in others is still a plant: the next one of a row has come up
    /// when its prompt is there again. And a mark is taken back from the pin it was put on, whatever number that has by then.
    #[test]
    fn a_mark_is_taken_back_from_its_own_pin_only() {
        let t0 = Instant::now() + Duration::from_secs(1);
        let world = row_of(&[("Coral Branch", 0.0, crate::world::NEVER), ("Coral Branch", 2.0, crate::world::NEVER), ("Coral Branch", 90.0, 900)]);
        let of = |sure: Sure, x: f64, went: f64| Picked { names: said(&["Coral Branch"]), at: (x * world.region.metre, 0.0), went, when: t0, height: None, by: By::Prompt, sure };
        let mut ledger = Ledger::default();
        assert_eq!(ledger.hear(&world, &of(Sure::Yes, 0.0, 0.0), None, |_| false, t0).mark, [0]);
        assert_eq!(ledger.hear(&world, &of(Sure::Not, 1.8, 1.8), None, |i| i == 0, t0).unmark, Vec::<usize>::new(), "they are at the next");
        // the map read anew meanwhile, with one more pin before it
        let anew = row_of(&[("Chest", 5.0, 900), ("Coral Branch", 0.0, crate::world::NEVER), ("Coral Branch", 90.0, 900)]);
        assert_eq!(ledger.hear(&anew, &of(Sure::Not, 0.1, 0.1), None, |i| i == 1, t0).unmark, [1]);
    }

    /// By hand (`OW_DATA`, a data folder with the worlds; `OW_PROMPTS`, a folder with pictures of `part` at 4K, each called by
    /// the name on it, "coral-branch-1.png"; never in this repository): each is read, asked for with every name there is.
    #[test]
    #[ignore]
    fn the_prompts_of_play_by_hand() {
        let data = std::path::PathBuf::from(std::env::var("OW_DATA").unwrap());
        let pm = alogs_gamedata::gamedata::find_game_data(Some(&crate::follow::player_log())).unwrap();
        let names = crate::tongue::names(&data);
        let tongue = crate::tongue::Tongue::new("en", Some(pm), &names);
        let all: Vec<String> = names.into_iter().collect();
        let simple = |s: &str| s.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join("-");
        for file in std::fs::read_dir(std::env::var("OW_PROMPTS").unwrap()).unwrap().flatten().map(|e| e.path()) {
            let whole = image::open(&file).unwrap().to_rgb8();
            for ui in [2.0, 4.0 / 3.0, 1.0] {
                let (w, h) = ((f64::from(PART.2 as i32) * ui) as u32, (f64::from(PART.3 as i32) * ui) as u32);
                let pic = image::imageops::resize(&whole, w, h, image::imageops::FilterType::CatmullRom);
                let m = alogs_sanctum::cv::Mat { w: w as usize, h: h as usize, c: 3, data: pic.pixels().flat_map(|q| [q.0[2], q.0[1], q.0[0]]).collect() };
                let t = Instant::now();
                let got = shown(&tongue, &m, ui, &all).unwrap();
                let name = file.file_stem().unwrap().to_string_lossy().to_string();
                println!("{name} at {:.0}: {got:?} of {} names in {:.0} ms", 1080.0 * ui, all.len(), t.elapsed().as_secs_f64() * 1e3);
                assert!(got.len() == 1 && simple(&got[0]) == name.rsplit_once('-').unwrap().0, "{name}: {got:?}");
            }
        }
    }

    /// By hand (`OW_DATA`, a data folder with the worlds; `OW_PIC`, a picture of play with a prompt, 16:9): every pin a
    /// prompt can name, in every world: its prompt drawn with the game's font on the ground of that picture, looked at
    /// as the plug-in does with the names of what lies around, and the pin that is then marked. Says, a kind a line,
    /// how many come out right, what the prompt says, and when they are back.
    #[test]
    #[ignore]
    fn every_pickup() {
        use std::collections::{BTreeMap, HashMap};
        let data = std::path::PathBuf::from(std::env::var("OW_DATA").unwrap());
        let pm = alogs_gamedata::gamedata::find_game_data(Some(&crate::follow::player_log())).unwrap();
        // (`OW_LANG`: the game in another language than English, by its code)
        let t = Instant::now();
        let tongue = crate::tongue::Tongue::new(&std::env::var("OW_LANG").unwrap_or("en".into()), Some(pm), &crate::tongue::names(&data));
        println!("LANG {}: (names, with a wording, that can be written) {:?}, none for {:?}, ready in {:.0} ms", tongue.code, tongue.knows(), tongue.lacks(), t.elapsed().as_secs_f64() * 1e3);
        let font = tongue.font.as_ref().unwrap();
        let pic = image::imageops::resize(&image::open(std::env::var("OW_PIC").unwrap()).unwrap().to_rgb8(), 1920, 1080, image::imageops::FilterType::CatmullRom);
        let real = |dy: i32| { let (x, y, w, h) = part((1920, 1080), 1.0); alogs_sanctum::cv::Mat { w: w as usize, h: h as usize, c: 3, data: (0..h).flat_map(|r| (0..w).map(move |c| (r, c))).flat_map(|(r, c)| { let q = pic.get_pixel((x + c) as u32, (y + r + dy) as u32).0; [q[2], q[1], q[0]] }).collect() } };
        // the ground without a prompt: lower in the picture; the names drawn where the game writes them
        let ground = real(260);
        let prompt = |name: &str, faint: f32| {
            let mut m = alogs_sanctum::cv::Mat { w: ground.w, h: ground.h, c: 3, data: ground.data.clone() };
            // (as the game fits it to a room of its file's width)
            let l = written(font, &tongue.wordings(name)[0])?.pop()?;
            for y in 0..44 { for x in 18..320 { let i = ((143 + y) * m.w + x) * 3; m.data[i..i + 3].iter_mut().zip([56u8, 40, 40]).for_each(|(o, c)| *o = (f32::from(*o) * 0.2 + f32::from(c) * 0.8) as u8); } }
            for y in 0..l.h { for x in 0..l.w.min(m.w - 110) { let i = ((156 + y) * m.w + 110 + x) * 3; let a = l.lit[y * l.w + x] * faint; m.data[i..i + 3].iter_mut().for_each(|o| *o = (f32::from(*o) * (1.0 - a) + 245.0 * a) as u8); } }
            Some(m)
        };
        println!("the picture's own prompt, asked for with every name of the first world: {:?}", {
            let w = crate::world::load(&data, &crate::world::REGIONS[1], &|_| {}).unwrap();
            let all: std::collections::BTreeSet<String> = (0..w.pins.len()).filter_map(|i| says(&w, i)).map(str::to_string).collect();
            let t = Instant::now();
            let got = shown(&tongue, &real(0), 1.0, &all.iter().cloned().collect::<Vec<_>>());
            (got, all.len(), format!("{:.0} ms", t.elapsed().as_secs_f64() * 1e3))
        });
        let mut drawn: HashMap<(String, Vec<String>), Option<Vec<String>>> = HashMap::new();
        for region in &crate::world::REGIONS {
            let w = crate::world::load(&data, region, &|_| {}).unwrap();
            let mut by: BTreeMap<(String, String), (usize, usize, BTreeMap<String, usize>, Vec<String>)> = BTreeMap::new();
            for i in 0..w.pins.len() {
                let Some(name) = says(&w, i).map(str::to_string) else { continue };
                let (p, at) = (&w.pins[i], (f64::from(w.pins[i].x) + 1.0, f64::from(w.pins[i].y)));
                let names = around(&w, at);
                let read = drawn.entry((name.clone(), names.clone())).or_insert_with(|| prompt(&name, 0.95).and_then(|m| shown(&tongue, &m, 1.0, &names))).clone();
                let mut k = Pickups::default();
                let t0 = Instant::now();
                k.step(true, Some(at), region.metre, t0);
                k.read(&read.clone().unwrap_or_default(), t0, Some(at), region.metre);
                let got = k.read(&[], t0 + Duration::from_millis(400), Some(at), region.metre);
                let marked = got.first().map(|g| picked(&w, &g.names, g.at, g.went, None, |_| false)).unwrap_or_default();
                // (right: this pin, or another the game's prompt says the same of that is no further off)
                let right = marked.first().is_some_and(|&m| m == i || says(&w, m) == says(&w, i) && (w.pins[m].x - p.x).hypot(w.pins[m].y - p.y) <= 6.0 * region.metre as f32);
                let e = by.entry((w.kinds[p.kind].name.clone(), name.clone())).or_default();
                (e.0, e.1) = (e.0 + 1, e.1 + usize::from(right));
                *e.2.entry(p.respawn.map_or("once".into(), |s| if s >= crate::world::NEVER { "once".into() } else if s < 60 * 60 { format!("{:.0} min", f64::from(s) / 60.0) } else { format!("{} h", s / 3600) })).or_default() += 1;
                if !right && e.3.len() < 2 {
                    e.3.push(format!("read {read:?} of {names:?}, marked {:?}", marked.iter().map(|m| &w.kinds[w.pins[*m].kind].name).collect::<Vec<_>>()));
                }
            }
            println!("== {}", region.name);
            for ((kind, name), (n, right, back, wrong)) in by {
                println!("{} {kind}{}: {right} of {n}; back {back:?} {}", if right == n { "ok   " } else { "WRONG" }, if name == kind { String::new() } else { format!(" (its prompt: {name})") }, wrong.join(" | "));
            }
        }
    }
}

#[cfg(test)]
mod by_hand {
    use super::*;

    /// By hand (`OW_DATA`): a player at every thing of the two worlds that a prompt names, off it by up to 2 m and their
    /// place told wrong by up to 1.5 m, offered all that is within 2.5 m of them on their level: is the height the prompt
    /// gives theirs, and is what they pick up marked? By the rules up to 0.5.15 and now, with nothing known and with the
    /// height they came at; told for all, and for those with another of the name at another height within reach.
    #[test]
    #[ignore]
    fn heights_and_pickups_at_every_pin() {
        let old_height = |w: &crate::world::World, names: &[String], at: P2| {
            let near: Vec<(&str, f32)> = w.pins.iter().enumerate().filter(|(_, p)| (f64::from(p.x) - at.0).hypot(f64::from(p.y) - at.1) <= (REACH + 3.0) * w.region.metre).filter_map(|(i, p)| Some((says(w, i)?, p.height?))).collect();
            let (mut low, mut high) = (f32::MAX, f32::MIN);
            for name in names {
                let (l, h) = near.iter().filter(|n| alike(name, n.0) > 0.0).fold((f32::MAX, f32::MIN), |(l, h), v| (l.min(v.1), h.max(v.1)));
                if l <= h && h - l <= 3.0 { (low, high) = (low.min(l), high.max(h)); }
            }
            (low <= high && high - low <= 4.0).then(|| (low + high) / 2.0)
        };
        let mut seed = 7u64;
        let mut chance = || { seed ^= seed << 13; seed ^= seed >> 7; seed ^= seed << 17; (seed % 10_000) as f64 / 10_000.0 };
        for region in &crate::world::REGIONS[..2] {
            let top = crate::world::kept(std::path::Path::new(&std::env::var("OW_DATA").unwrap()), region).unwrap();
            let mut worlds = vec![&top];
            worlds.extend(top.floors.iter().map(|f| &**f));
            // [right, wrong, nothing] of: height before, now, now with the height known; [right, wrong] pickups before, now
            let mut told = [[[0usize; 3]; 5]; 2];
            for w in worlds {
                let m = w.region.metre;
                for i in 0..w.pins.len() {
                    let (Some(_), Some(h)) = (says(w, i), w.pins[i].height) else { continue };
                    let mut off = |most: f64| { let (a, d) = (chance() * std::f64::consts::TAU, chance().sqrt() * most * m); (a.cos() * d, a.sin() * d) };
                    let (a, b) = (off(2.0), off(1.5));
                    let stands = (f64::from(w.pins[i].x) + a.0, f64::from(w.pins[i].y) + a.1);
                    let at = (stands.0 + b.0, stands.1 + b.1);
                    let far = |j: usize, p: P2| (f64::from(w.pins[j].x) - p.0).hypot(f64::from(w.pins[j].y) - p.1);
                    let within: Vec<usize> = (0..w.pins.len()).filter(|&j| says(w, j).is_some() && far(j, stands) <= 9.0 * m + 2.0 * m).collect();
                    let mut offered: Vec<usize> = within.iter().copied().filter(|&j| far(j, stands) <= 2.5 * m && w.pins[j].height.is_some_and(|o| (o - h).abs() <= 2.0)).collect();
                    offered.sort_by(|a, b| (*b == i).cmp(&(*a == i)));
                    let names: Vec<String> = offered.iter().filter_map(|&j| says(w, j).map(str::to_string)).collect();
                    let two = within.iter().any(|&j| says(w, j) == says(w, i) && far(j, at) <= 9.0 * m && w.pins[j].height.is_some_and(|o| (o - h).abs() > 3.0));
                    let high = |g: Option<f32>| match g { Some(g) if (g - h).abs() <= 3.0 => 0, Some(_) => 1, None => 2 };
                    let had = |v: Vec<usize>| match v.first() { Some(&j) if j == i || far(j, (f64::from(w.pins[i].x), f64::from(w.pins[i].y))) <= m && (w.pins[j].height.unwrap_or(h) - h).abs() <= 3.0 => 0, Some(_) => 1, None => 2 };
                    let now = height(w, &names, at, None, |_| false);
                    let is = [high(old_height(w, &names, at)), high(now), high(height(w, &names, at, Some(h + 1.0), |_| false)), had(picked(w, &names, at, 0.0, None, |_| false)), had(picked(w, &names, at, 0.0, Some(h + 1.0), |_| false))];
                    for (k, r) in is.into_iter().enumerate() {
                        told[0][k][r] += 1;
                        if two { told[1][k][r] += 1; }
                    }
                }
            }
            for (of, t) in ["all", "with its like at another height"].iter().zip(told) {
                println!("{} {of}: [right, wrong, nothing] height before {:?}, now {:?}, now and known before {:?}; picked before {:?}, now {:?}", region.name, t[0], t[1], t[2], t[3], t[4]);
            }
        }
    }
}
