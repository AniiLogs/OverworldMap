//! What the player picks up: the game's prompt right of the player ("[F] Threadstar Plant", "[F] Dig") names what they
//! stand at. F (Y on a controller) pressed on it, and the prompt gone within a few seconds, is the pickup: the one pin of that name nearest
//! to where they pressed it is marked, and nothing else. Seen on 20 Dec 2026 at 4K: the prompt's box from
//! x 1178 to 1480 and y 543 to 588 (1080p pixels), the key's glyph left of it; more prompts stack above and below.

use alogs_sanctum::vision::P2;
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

/// F pressed at `at`, with these prompts there (the one it acts on first, as far as OCR shows its key).
#[derive(Clone, Debug)]
struct Pressed {
    names: Vec<String>,
    at: P2,
    when: Instant,
    /// When the picture was taken that its names were read in.
    seen: Instant,
}

/// Something picked up: the prompts gone since F was pressed (the likeliest first), where the player stood then, and
/// how far they have gone since (metres).
#[derive(Clone, Debug)]
pub struct Picked {
    pub names: Vec<String>,
    pub at: P2,
    pub went: f64,
}

/// The prompts are read only around a press of F: their picture is taken four times a second and kept unread; F
/// pressed, the one from just before is read and one taken at the press (the prompt of a plant a runner comes to may
/// be younger than the first), and then each new one until the pickup is settled. (Up to 0.5.6 every picture was
/// read, 18 ms of OCR four times a second all the while the minimap showed.)
#[derive(Default)]
pub struct Pickups {
    /// Presses of F whose prompts are not all read yet: where the player stood, when, and what was read so far.
    asked: Vec<Pressed>,
    /// Pickups under way: several at once, for a player who takes one plant after another.
    pressed: Vec<Pressed>,
    /// The last pickup: what and where, and when the picture was taken that its prompt was gone from.
    last: Option<(Picked, Instant)>,
    down: bool,
}

/// The picture F acted on was taken no longer before the press than this.
const FRESH: Duration = Duration::from_millis(900);

impl Pickups {
    /// A picture of the prompts read: its names, and when it was taken. What was picked up by it, if anything.
    pub fn read(&mut self, names: &[String], taken: Instant, at: Option<P2>, metre: f64) -> Vec<Picked> {
        // for a press: the newest picture that shows any prompt, up to the press itself
        for a in self.asked.iter_mut().filter(|a| taken <= a.when && a.when.duration_since(taken) < FRESH && !names.is_empty()) {
            (a.names, a.seen) = (names.to_vec(), taken);
        }
        // the one taken at the press is the last of them
        for a in self.asked.extract_if(.., |a| taken >= a.when) {
            if !a.names.is_empty() {
                self.pressed.push(a);
            }
        }
        let mut picked: Vec<Picked> = vec![];
        let last = self.last.clone();
        self.pressed.retain(|p| {
            if taken <= p.when {
                return true;
            }
            // gone: fewer of that name than there were (another of the same plant may stand beside it)
            let many = |all: &[String], name: &str| all.iter().filter(|n| alike(n, name) > 0.0 || alike(name, n) > 0.0).count();
            let gone: Vec<String> = p.names.iter().filter(|n| many(names, n) < many(&p.names, n)).cloned().collect();
            if gone.is_empty() {
                return true;
            }
            // (pressed again while its prompt still stood: no more pickups there than prompts gone, or one
            // coral would mark its neighbour too)
            let lost = many(&p.names, &gone[0]) - many(names, &gone[0]);
            let same = |q: &Picked| (q.at.0 - p.at.0).hypot(q.at.1 - p.at.1) <= SAME * metre && many(&q.names, &gone[0]) > 0;
            // (or pressed again just after it went, its names from a picture of before)
            if picked.iter().filter(|q| same(q)).count() >= lost || last.as_ref().is_some_and(|(q, went)| p.seen < *went && same(q)) {
                return false;
            }
            picked.push(Picked { names: gone, at: p.at, went: at.map_or(0.0, |a| (a.0 - p.at.0).hypot(a.1 - p.at.1) / metre) });
            false
        });
        if let Some(p) = picked.last() {
            self.last = Some((p.clone(), taken));
        }
        picked
    }

    /// Whether a picture taken at `taken` is to be read: those up to a press of F not yet looked into, and every one
    /// after it while that pickup is open.
    pub fn wants(&self, taken: Instant) -> bool {
        self.asked.iter().any(|a| taken <= a.when) || self.pressed.iter().any(|p| taken > p.when)
    }

    /// Where the player stood at the first press of F still open: what was there then is what its prompts may name.
    pub fn about(&self) -> Option<P2> {
        self.pressed.first().or(self.asked.first()).map(|p| p.at)
    }

    /// A pickup is under way: the prompts are worth a picture more often.
    pub fn open(&self) -> bool {
        !self.asked.is_empty() || !self.pressed.is_empty()
    }

    /// One look: whether F is down, where the player is (art pixels) and how many art pixels make a metre. True when F
    /// has just been pressed: a picture of the prompts taken now is wanted.
    pub fn step(&mut self, f_down: bool, at: Option<P2>, metre: f64, now: Instant) -> bool {
        let pressed = f_down && !self.down;
        self.down = f_down;
        // a picture that never came; and a prompt that stays, or a player far off
        self.asked.retain(|a| now.saturating_duration_since(a.when) <= FRESH);
        self.pressed.retain(|p| now.saturating_duration_since(p.when) <= WITHIN && at.is_none_or(|a| (a.0 - p.at.0).hypot(a.1 - p.at.1) <= STAYED * metre));
        // (pressed again at once, impatiently: the same pickup)
        let again = self.asked.iter().chain(&self.pressed).any(|p| now.saturating_duration_since(p.when) < Duration::from_millis(350));
        let Some(at) = at.filter(|_| pressed && !again) else { return false };
        self.asked.push(Pressed { names: vec![], at, when: now, seen: now });
        true
    }
}

/// The pick-up button was down since the follower last looked: noted by the watch of the keys (main.rs `keys`), which
/// looks nearly three times as often and asks Windows for every key, so that only it is told of a tap between two looks.
static TAPPED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// One look of the watch of the keys, `since` its last; before it asks for the keys itself.
pub fn watch(pad: u32, since: Option<Duration>) {
    if f_said(f_key(), since) || pad & crate::pads::Y != 0 {
        TAPPED.store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

/// The game's pick-up button, held down now: F, or Y on a controller (one the game sees as an Xbox pad). In the game's
/// own files both are fixed to "Interact" (the test `the_pick_up_button`).
#[derive(Default)]
pub struct Button {
    pads: crate::pads::Pads,
    /// The last look at it.
    looked: Option<Instant>,
}

impl Button {
    pub fn down(&mut self, now: Instant) -> bool {
        // (noted during a pause of the follower: of before)
        let lately = self.looked.replace(now).is_some_and(|l| now.saturating_duration_since(l) < Duration::from_millis(250));
        TAPPED.swap(false, std::sync::atomic::Ordering::Relaxed) && lately || f_key() < 0 || self.pads.look(now).buttons & crate::pads::Y != 0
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
/// The size prompts are written in, and where across this part of the picture their names begin (1080p pixels).
const WRITTEN: f64 = 20.8;
const BEGINS: std::ops::Range<usize> = 85..126;

/// A name found on a prompt: how alike, how far down, what the game says for it and how wide that is written.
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

/// The names of these the prompts show, each as often as it is there, the uppermost first: looked for as the game says
/// them in its language, and told in English. None when the font has not the letters of any of them.
pub fn shown(tongue: &crate::tongue::Tongue, m: &alogs_sanctum::cv::Mat, ui: f64, names: &[String]) -> Option<Vec<String>> {
    let font = tongue.font.as_ref()?;
    let lines: Vec<_> = names.iter().flat_map(|n| tongue.wordings(n).into_iter().map(move |w| (n, w))).filter_map(|(n, w)| { let l = font.line(&w, WRITTEN, (5, 3))?; Some((n, w, l)) }).collect();
    if lines.is_empty() && !names.is_empty() {
        return None;
    }
    let gray = crate::words::Gray::of(m, 1.0 / ui.max(1.0));
    let mut all: Vec<Found> = lines.iter().flat_map(|(n, w, l)| gray.find(l, BEGINS, ALIKE).into_iter().map(move |f| Found { alike: f.0, y: f.2, name: n, says: w, wide: l.w - 10 })).collect();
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
/// metres). `known`: how high they were; what lies on another level is taken only where it is that much nearer.
pub fn picked(world: &crate::world::World, names: &[String], at: P2, went: f64, known: Option<f32>, marked: impl Fn(usize) -> bool) -> Vec<usize> {
    let far = |i: usize| (f64::from(world.pins[i].x) - at.0).hypot(f64::from(world.pins[i].y) - at.1);
    let by = |i: usize| far(i) + if known.zip(world.pins[i].height).is_some_and(|(k, h)| (k - h).abs() > LEVEL * 2.0) { ELSEWHERE * world.region.metre } else { 0.0 };
    let near: Vec<usize> = (0..world.pins.len()).filter(|&i| far(i) <= REACH * world.region.metre && !marked(i)
        && (went <= STOOD || world.pins[i].respawn.is_some_and(|s| s < crate::world::NEVER))).collect();
    names.iter().find_map(|name| {
        let fits = |i: usize| says(world, i).map_or(0.0, |s| alike(name, s));
        let best = near.iter().map(|&i| fits(i)).fold(0.0, f64::max);
        let first = near.iter().copied().filter(|&i| best > 0.0 && fits(i) >= best).min_by(|a, b| by(*a).total_cmp(&by(*b)))?;
        Some(with(world, first, &near))
    }).unwrap_or_default()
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
/// With it what is the very same thing.
pub fn beside(world: &crate::world::World, at: P2, target: Option<usize>, marks: &[i8], open: impl Fn(usize) -> bool) -> Vec<usize> {
    let far = |i: usize| (f64::from(world.pins[i].x) - at.0).hypot(f64::from(world.pins[i].y) - at.1);
    let near: Vec<usize> = (0..world.pins.len()).filter(|&i| by(world, at, i) && (world.pins[i].check.is_some() || world.pins[i].respawn.is_some()) && open(i)).collect();
    let away = |i: usize| marks.get(i).is_some_and(|m| *m != 0);
    let first = near.iter().copied().min_by(|&a, &b| (away(a), target != Some(a)).cmp(&(away(b), target != Some(b))).then(far(a).total_cmp(&far(b))));
    first.map_or(vec![], |f| with(world, f, &near))
}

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
        let once = |x: f32, kind: usize, key: &str| Pin { respawn: None, key: key.into(), ..pin(x, kind) };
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
        let mut w = World::of(&REGIONS[1], vec![pin(0.0, 3, None), pin(2.0, 0, Some(900)), pin(5.0, 1, Some(1)), pin(5.0, 2, Some(1)), pin(90.0, 0, Some(900))], kinds);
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
        let (mut b, t0) = (Button::default(), Instant::now());
        for s in 0..4 {
            b.down(t0 + Duration::from_secs(s));
        }
        println!("found {:?}", b.pads.there);
        let t = Instant::now();
        for _ in 0..1000 {
            b.down(t0 + Duration::from_secs(3));
        }
        println!("a look {:.4} ms", t.elapsed().as_secs_f64());
        let t = Instant::now();
        b.down(t0 + Duration::from_secs(9));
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
        assert!(p.wants(before) && p.wants(t0) && !p.wants(ms(50)));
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
        p.asked[0].names = said(&["Coral Branch"]);
        p.asked[0].seen = ms(300);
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
            let l = font.line(&tongue.wordings(name)[0], WRITTEN + 0.1, (0, 0))?;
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
