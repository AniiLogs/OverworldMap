//! A made-up player, to count what the witness of the prompts catches, misses and gets wrong: the game's prompts as they
//! come up and go, frame by frame; aLogs' copies of them, each a little behind the screen; the watch of the keys, the
//! follower's turns and the reader's thread, as main.rs and follow.rs have them. The same plays, with the same chance,
//! by the rules as they were (`before`) and as they are.

use super::*;
use crate::world::{Kind, NEVER, Pin, REGIONS, World};

/// Chance, the same every time for the same seed.
struct Dice(u64);

impl Dice {
    fn of(seed: u64, what: u64) -> Dice {
        let mut d = Dice(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ what.wrapping_mul(0xD1B5_4A32_D192_ED03) | 1);
        (0..4).for_each(|_| { d.roll(); });
        d
    }

    fn roll(&mut self) -> f64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        (self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 11) as f64 / (1u64 << 53) as f64
    }

    fn between(&mut self, a: f64, b: f64) -> f64 {
        a + (b - a) * self.roll()
    }

    fn one_of<T: Copy>(&mut self, of: &[T]) -> T {
        of[(self.roll() * of.len() as f64) as usize % of.len()]
    }

    fn in_100(&mut self, n: f64) -> bool {
        self.roll() * 100.0 < n
    }
}

/// Something to take. Places in metres, times in milliseconds since the play began.
#[derive(Clone, Debug)]
struct Thing {
    name: &'static str,
    at: P2,
    /// Our map has a pin for it (what is none's, a talk, a door, is in no list of names looked for).
    pin: bool,
    /// How long the player is at it, with no prompts on the screen meanwhile: 0 for what is taken at once.
    takes: f64,
    /// Found once, though others of its kind come back.
    once: bool,
}

/// What the player's finger does.
#[derive(Clone, Debug)]
enum Finger {
    Rests,
    /// For each of these things, in turn: so long after its prompt is wholly up, once.
    Calm(Vec<(usize, f64)>),
    /// So many times a second, from then on, until this long after all it is for is taken (or `until`).
    Again { a_second: f64, from: f64, after: f64, until: f64 },
    At(Vec<f64>),
}

#[derive(Clone, Debug)]
struct Play {
    things: Vec<Thing>,
    /// Where the player is when: straight on from one to the next.
    way: Vec<(f64, P2)>,
    finger: Finger,
    /// How long a prompt stays on the screen after the press that takes its thing, from and to.
    stays: (f64, f64),
    /// What is carried out for a while is broken off so many times.
    broken: usize,
    /// The thing whose prompt the player has chosen in the list, once it is there; else the uppermost is.
    choice: usize,
    /// These the player doesn't press for (all others he does).
    passes: Vec<usize>,
    /// The game takes nothing (the bag is full): the prompt stays.
    refused: bool,
    /// The screen covered by a talk or a menu, begun with this thing's prompt: the prompts away for so long, the minimap
    /// from so long after them on.
    talk: Option<(usize, f64, f64)>,
    /// How near the game offers a thing (metres).
    reach: f64,
    /// The place isn't known (the minimap is there).
    blind: Option<(f64, f64)>,
    long: f64,
}

/// What came of a play in the game: what was on the screen when, and what was taken.
#[derive(Default)]
struct Played {
    /// The prompts that can be read, the uppermost first, from each of these times on.
    shown: Vec<(f64, Vec<usize>)>,
    /// The button: down and up.
    keys: Vec<(f64, f64)>,
    taken: Vec<(usize, f64)>,
    covered: Vec<(f64, f64)>,
    /// When each thing's prompt was first in the game's list, and when it left it.
    listed: Vec<(usize, f64, f64)>,
    /// What the game took a press for: the thing, when the press was, when its prompt went, and whether it was had.
    took: Vec<(usize, f64, f64, bool)>,
    /// The player held by what they carry out, from and to: their way goes on after it.
    held: Vec<(f64, f64)>,
}

fn place_at(way: &[(f64, P2)], t: f64) -> P2 {
    let i = way.partition_point(|w| w.0 <= t);
    if i == 0 {
        return way[0].1;
    }
    let (a, b) = (way[i - 1], way.get(i).copied().unwrap_or(way[i - 1]));
    let k = if b.0 > a.0 { ((t - a.0) / (b.0 - a.0)).clamp(0.0, 1.0) } else { 0.0 };
    (a.1.0 + (b.1.0 - a.1.0) * k, a.1.1 + (b.1.1 - a.1.1) * k)
}

/// The game's reach for a prompt, in metres: what the ways of playing are laid out for. A play's own is up to half a
/// metre more or less.
const NEAR: f64 = 2.5;

/// The play in the game, millisecond by millisecond: the finger, and at each frame the button looked at, the list of
/// prompts worked out and drawn.
fn played(p: &Play, dice: &mut Dice) -> Played {
    let mut out = Played::default();
    let frame = 1000.0 / dice.one_of(&[30.0, 60.0, 144.0]);
    let mut next = dice.between(0.0, frame);
    let n = p.things.len();
    // in the list since; when it can be read; wholly up
    let mut up: Vec<Option<(f64, f64, f64)>> = vec![None; n];
    let mut taken = vec![false; n];
    // what the player is at: which thing, when its prompt goes, and when it is had (or broken off)
    let mut at: Option<(usize, f64, f64, bool)> = None;
    let mut order: Vec<usize> = vec![];
    let (mut broken, mut pressed, mut key_up, mut calm, mut next_press) = (0, 0usize, 0.0f64, 0usize, None::<f64>);
    let mut last_taken = f64::MAX;
    let mut last_had = f64::MIN;
    let mut again_from = None::<f64>;
    let mut wait = None::<f64>;
    let mut away = None::<(f64, f64)>;
    let mut t = 0.0;
    while t < p.long {
        // the finger
        let mut press = false;
        if t >= key_up {
            match &p.finger {
                Finger::Rests => {}
                Finger::At(when) => press = when.iter().any(|w| *w <= t && *w > t - 1.0),
                Finger::Calm(these) => {
                    if let Some(&(i, after)) = these.get(calm) {
                        if taken[i] {
                            (calm, next_press, wait) = (calm + 1, None, None);
                        } else if at.is_none() && wait.is_none_or(|w| t >= w) {
                            match (up[i], next_press) {
                                (Some(u), None) => next_press = Some(u.2.max(last_had + 120.0) + after),
                                // (gone from under the finger: pressed all the same)
                                (_, Some(w)) if t >= w => (press, next_press, wait) = (true, None, Some(t + 700.0)),
                                _ => {}
                            }
                        }
                    }
                }
                Finger::Again { a_second, from, after, until } => {
                    let from = *again_from.get_or_insert(*from);
                    let end = if last_taken < f64::MAX { last_taken + after } else { *until };
                    if t >= from && t < end.min(*until) && next_press.is_none_or(|w| t >= w) {
                        press = true;
                        next_press = Some(t + 1000.0 / a_second * dice.between(0.85, 1.15));
                    }
                }
            }
        }
        if press {
            let most = match &p.finger { Finger::Again { a_second, .. } => 1000.0 / a_second * 0.6, _ => 130.0 };
            let up = t + dice.between(most * 0.55, most);
            out.keys.push((t, up));
            key_up = up;
        }
        if t >= next {
            let f = next;
            next += frame * dice.between(0.92, 1.08);
            let me = out.place(&p.way, f);
            // the button, by the list as it was drawn last
            while pressed < out.keys.len() && out.keys[pressed].0 <= f {
                pressed += 1;
                let there: Vec<usize> = order.iter().copied().filter(|&i| up[i].is_some()).collect();
                if at.is_none() && !p.refused && let Some(&i) = there.iter().find(|i| **i == p.choice).or(there.first()) {
                    let goes = f + dice.between(p.stays.0, p.stays.1);
                    let breaks = p.things[i].takes > 0.0 && broken < p.broken;
                    let had = goes + p.things[i].takes * if breaks { dice.between(0.2, 0.9) } else { 1.0 };
                    if let Some(talk) = p.talk.filter(|t| t.0 == i) {
                        out.covered.push((goes + talk.2, goes + talk.1));
                        away = Some((goes, goes + talk.1));
                        out.held.push((f, goes + talk.1));
                    }
                    out.took.push((i, out.keys[pressed - 1].0, goes, !breaks));
                    if p.things[i].takes > 0.0 {
                        out.held.push((f, had));
                    }
                    at = Some((i, goes, had, breaks));
                }
            }
            if let Some((i, _, had, breaks)) = at && f >= had {
                if breaks {
                    broken += 1;
                } else {
                    taken[i] = true;
                    out.taken.push((i, f));
                    last_had = f;
                    if (0..n).all(|j| taken[j] || p.passes.contains(&j)) {
                        last_taken = f;
                    }
                }
                at = None;
            }
            let hidden = at.is_some_and(|a| f >= a.1) || away.is_some_and(|c| (c.0..c.1).contains(&f));
            for i in 0..n {
                let near = (p.things[i].at.0 - me.0).hypot(p.things[i].at.1 - me.1) <= p.reach;
                match (near && !taken[i] && !hidden, up[i]) {
                    (true, None) => {
                        // (comes up over 100 to 200 ms, and can be read somewhere on the way)
                        let whole = dice.between(100.0, 200.0);
                        up[i] = Some((f, f + whole * dice.between(0.3, 0.9), f + whole));
                        if !order.contains(&i) { order.push(i); order.sort_unstable(); }
                    }
                    (false, Some(u)) => {
                        out.listed.push((i, u.0, f));
                        up[i] = None;
                        if !hidden { order.retain(|o| *o != i); }
                    }
                    _ => {}
                }
            }
            let now: Vec<usize> = order.iter().copied().filter(|&i| up[i].is_some_and(|u| f >= u.1)).collect();
            if out.shown.last().is_none_or(|s| s.1 != now) {
                out.shown.push((f, now));
            }
        }
        t += 1.0;
    }
    out
}

impl Played {
    /// Where the player is.
    fn place(&self, way: &[(f64, P2)], t: f64) -> P2 {
        place_at(way, t - self.held.iter().map(|h| (t.min(h.1) - h.0).max(0.0)).sum::<f64>())
    }

    fn on_screen(&self, t: f64) -> &[usize] {
        let i = self.shown.partition_point(|s| s.0 <= t);
        if i == 0 { &[] } else { &self.shown[i - 1].1 }
    }

    /// Down at this time; and pressed since that one.
    fn key(&self, t: f64, since: f64) -> i16 {
        let i = self.keys.partition_point(|k| k.0 <= t);
        let last = i.checked_sub(1).map(|i| self.keys[i]);
        (if last.is_some_and(|k| t < k.1) { i16::MIN } else { 0 }) | i16::from(last.is_some_and(|k| k.0 > since))
    }
}

/// aLogs' side: a copy of the prompts' part as often as its reader asks, each some time behind the screen; and our side
/// of it (part.rs `paced`).
struct App {
    every: f64,
    copied: f64,
    looks: f64,
    copy: Option<(f64, f64)>,
    late: f64,
    /// The app says how old the image was that it copied (it can on Windows 11).
    tells: bool,
    /// The reader's own count of its pace (alogs_capture shared.rs `pace`).
    interval: f64,
    asked: f64,
    dice: Dice,
    pictures: usize,
    /// What the screen showed on each copy handed over.
    copies: Vec<f64>,
}

impl App {
    fn new(late: f64, mut dice: Dice) -> App {
        let tells = dice.in_100(50.0);
        App { every: 264.0, copied: -200.0, looks: -100.0, copy: None, late, tells, interval: 264.0, asked: -130.0, dice, pictures: 0, copies: vec![] }
    }

    /// The newest picture, as `SharedCapture::read_area` gives it: when the game showed it, as far as that is told, and
    /// when it did. `pace`: how often it is wanted from now on (the reader's count set so that the app knows at once).
    fn read(&mut self, t: f64, pace: Option<f64>) -> Option<(f64, f64)> {
        while self.looks <= t {
            if self.looks >= self.copied + self.every {
                self.copy = Some((self.looks.floor(), self.looks - self.late - self.dice.between(0.0, 10.0)));
                self.copied = self.looks;
            }
            self.looks += self.dice.between(2.0, 10.5);
        }
        let since = t - self.asked;
        if let Some(pace) = pace {
            self.interval = (pace - 0.3 * since) / 0.7;
        }
        self.interval = (0.7 * self.interval + 0.3 * since).clamp(16.0, 1000.0);
        (self.asked, self.every) = (t, self.interval.floor());
        let got = self.copy.filter(|c| t - c.0 <= (2.0 * self.interval).max(100.0));
        self.pictures += usize::from(got.is_some());
        self.copies.extend(got.map(|c| c.1));
        got.map(|c| (if self.tells { c.1 + 5.0 } else { c.0 }, c.1))
    }
}

/// The reader's thread: one picture after the other.
struct Reads<'a> {
    names: &'a [&'static str],
    played: &'a Played,
    free: f64,
    back: std::collections::VecDeque<(f64, Vec<String>, Instant)>,
    dice: Dice,
    /// In 100 pictures, this many times a name that is there is not made out.
    blind: f64,
    count: usize,
}

impl Reads<'_> {
    /// Sent at `t`: what the screen showed at `of`, booked as taken at `taken`.
    fn send(&mut self, t: f64, of: f64, taken: Instant, looked_for: Vec<String>) {
        let names = self.played.on_screen(of).iter().map(|&i| self.names[i].to_string()).filter(|n| looked_for.contains(n)).collect::<Vec<_>>();
        let names = names.into_iter().filter(|_| !(self.blind > 0.0 && self.dice.in_100(self.blind))).collect();
        self.free = self.free.max(t) + self.dice.between(10.0, 60.0);
        self.back.push_back((self.free, names, taken));
        self.count += 1;
    }

    fn done(&mut self, t: f64) -> Option<(Vec<String>, Instant)> {
        if self.back.front()?.0 > t { return None; }
        self.back.pop_front().map(|b| (b.1, b.2))
    }
}

/// How our program sees the game: in 100 prompts, this many aren't made out; and how far a picture is behind the game, a
/// play from and to (and up to 10 ms more, picture by picture).
#[derive(Clone, Copy)]
struct Sight {
    blind: f64,
    late: (f64, f64),
}

const SIGHT: Sight = Sight { blind: 0.0, late: (30.0, 70.0) };

/// One player's stage: the world with its pins, and what our program is told of the place.
struct Stage<'a> {
    play: &'a Play,
    played: &'a Played,
    world: World,
    names: Vec<&'static str>,
    /// The place told is off by so much.
    off: P2,
    late: f64,
    seed: u64,
    blind: f64,
}

const METRE: f64 = 1.5;

/// A look at the minimap: when its picture was copied, whether the player's arrow is on it, and the place it tells, on the
/// art.
struct Look {
    taken: f64,
    arrow: bool,
    at: Option<P2>,
}

/// What our program made of a play.
#[derive(Default, Clone, Debug)]
struct Made {
    /// The pins marked in the end.
    marks: Vec<usize>,
    /// Marked for a while and taken back.
    back: usize,
    /// Given back, but not sure enough to be marked.
    unsure: usize,
    readings: usize,
    pictures: usize,
    /// Of what was taken, so many whose prompt was on none of the pictures: no witness of the prompts can know of them.
    unseen: usize,
}

impl<'a> Stage<'a> {
    fn new(play: &'a Play, played: &'a Played, seed: u64, sight: Sight) -> Stage<'a> {
        let mut dice = Dice::of(seed, 77);
        let mut kinds: Vec<Kind> = vec![];
        let mut pins = vec![];
        let mut pin = |name: &'static str, at: P2, once: bool| {
            let kind = kinds.iter().position(|k| k.name == name).unwrap_or_else(|| { kinds.push(Kind { id: format!("items|{name}"), name: name.into(), layer: "items".into() }); kinds.len() - 1 });
            let key = format!("{}", pins.len());
            pins.push(Pin { x: ((at.0 + 500.0) * METRE) as f32, y: ((at.1 + 500.0) * METRE) as f32, layer: "items".into(), icon: 0, kind, key, respawn: Some(if once { NEVER } else { 900 }), check: None, height: None, badge: None, rematch: 0, when: vec![] });
        };
        for t in play.things.iter().filter(|t| t.pin) {
            pin(t.name, t.at, t.once || t.takes >= 1000.0);
        }
        // (far off one of that kind that comes back)
        if let Some(t) = play.things.iter().find(|t| t.once) {
            pin(t.name, (400.0, 400.0), false);
        }
        // and others of their names that the player never comes to, near enough to be marked by mistake
        for t in play.things.iter().filter(|t| t.pin) {
            let others = if t.takes > 0.0 { usize::from(dice.in_100(5.0)) } else { dice.one_of(&[0, 0, 1, 2]) };
            for _ in 0..others {
                let (a, d) = (dice.between(0.0, std::f64::consts::TAU), dice.between(3.5, 8.0));
                let at = (t.at.0 + a.cos() * d, t.at.1 + a.sin() * d);
                if (0..400).all(|k| { let me = place_at(&play.way, play.long * f64::from(k) / 400.0); (at.0 - me.0).hypot(at.1 - me.1) > NEAR + 0.8 }) {
                    pin(t.name, at, t.once || t.takes >= 1000.0);
                }
            }
        }
        let (a, d) = (dice.between(0.0, std::f64::consts::TAU), dice.between(0.0, 1.0).sqrt() * 1.5);
        Stage { play, played, world: World::of(&REGIONS[1], pins, kinds), names: play.things.iter().map(|t| t.name).collect(),
            off: (a.cos() * d, a.sin() * d), late: dice.between(sight.late.0, sight.late.1), seed, blind: sight.blind }
    }

    fn covered(&self, t: f64) -> bool {
        self.played.covered.iter().any(|c| (c.0..c.1).contains(&t))
    }

    /// The minimap as the follower has it at `t`, on a picture copied a little before.
    fn minimap(&self, t: f64, dice: &mut Dice) -> Look {
        let taken = t - dice.between(5.0, 35.0);
        let mut near = || dice.between(-0.1, 0.1);
        let near = (near(), near());
        let arrow = !self.covered(taken - self.late);
        let me = self.played.place(&self.play.way, taken - self.late);
        let at = (arrow && self.play.blind.is_none_or(|b| !(b.0..b.1).contains(&t))).then_some(((me.0 + self.off.0 + near.0 + 500.0) * METRE, (me.1 + self.off.1 + near.1 + 500.0) * METRE));
        Look { taken, arrow, at }
    }

    /// Marks on a pin whose thing wasn't taken. (The things' own pins are the first, in their order.)
    fn elsewhere(&self, marks: &[usize]) -> usize {
        let mut of = self.play.things.iter().enumerate().filter(|t| t.1.pin).map(|t| t.0);
        let taken: Vec<usize> = (0..).zip(of.by_ref()).filter(|(_, t)| self.played.taken.iter().any(|q| q.0 == *t)).map(|(i, _)| i).collect();
        marks.iter().filter(|m| !taken.contains(m)).count()
    }

    /// Caught, missed and wrong, by the names: a mark without a pickup of that name is wrong, and so is a second for one.
    fn count(&self, marks: &[usize]) -> (usize, usize, usize) {
        let mut names: Vec<&str> = self.names.clone();
        names.sort_unstable();
        names.dedup();
        names.iter().fold((0, 0, 0), |(c, m, w), name| {
            let had = self.played.taken.iter().filter(|t| self.names[t.0] == *name && self.play.things[t.0].pin).count();
            let marked = marks.iter().filter(|&&i| self.world.kinds[self.world.pins[i].kind].name == **name).count();
            (c + had.min(marked), m + had.saturating_sub(marked), w + marked.saturating_sub(had))
        })
    }
}

/// The rules and the schedule as they were up to 25 Dec 2026, kept to compare with.
mod before {
    use super::*;

    #[derive(Clone, Debug)]
    struct Pressed { names: Vec<String>, at: P2, when: Instant, seen: Instant }

    #[derive(Clone, Debug)]
    struct Picked { names: Vec<String>, at: P2, went: f64 }

    #[derive(Default)]
    struct Pickups { asked: Vec<Pressed>, pressed: Vec<Pressed>, last: Option<(Picked, Instant)>, down: bool }

    const FRESH: Duration = Duration::from_millis(900);
    const SAME: f64 = 1.0;

    impl Pickups {
        fn read(&mut self, names: &[String], taken: Instant, at: Option<P2>, metre: f64) -> Vec<Picked> {
            for a in self.asked.iter_mut().filter(|a| taken <= a.when && a.when.duration_since(taken) < FRESH && !names.is_empty()) {
                (a.names, a.seen) = (names.to_vec(), taken);
            }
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
                let many = |all: &[String], name: &str| all.iter().filter(|n| alike(n, name) > 0.0 || alike(name, n) > 0.0).count();
                let gone: Vec<String> = p.names.iter().filter(|n| many(names, n) < many(&p.names, n)).cloned().collect();
                if gone.is_empty() {
                    return true;
                }
                let lost = many(&p.names, &gone[0]) - many(names, &gone[0]);
                let same = |q: &Picked| (q.at.0 - p.at.0).hypot(q.at.1 - p.at.1) <= SAME * metre && many(&q.names, &gone[0]) > 0;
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

        fn wants(&self, taken: Instant) -> bool {
            self.asked.iter().any(|a| taken <= a.when) || self.pressed.iter().any(|p| taken > p.when)
        }

        fn about(&self) -> Option<P2> {
            self.pressed.first().or(self.asked.first()).map(|p| p.at)
        }

        fn open(&self) -> bool {
            !self.asked.is_empty() || !self.pressed.is_empty()
        }

        fn step(&mut self, f_down: bool, at: Option<P2>, metre: f64, now: Instant) -> bool {
            let pressed = f_down && !self.down;
            self.down = f_down;
            self.asked.retain(|a| now.saturating_duration_since(a.when) <= FRESH);
            self.pressed.retain(|p| now.saturating_duration_since(p.when) <= WITHIN && at.is_none_or(|a| (a.0 - p.at.0).hypot(a.1 - p.at.1) <= STAYED * metre));
            let again = self.asked.iter().chain(&self.pressed).any(|p| now.saturating_duration_since(p.when) < Duration::from_millis(350));
            let Some(at) = at.filter(|_| pressed && !again) else { return false };
            self.asked.push(Pressed { names: vec![], at, when: now, seen: now });
            true
        }
    }

    /// The pin meant: a name that only stands in another's was that one's too.
    fn picked(world: &World, names: &[String], at: P2, went: f64, marked: impl Fn(usize) -> bool) -> Vec<usize> {
        let off = |i: usize| far((f64::from(world.pins[i].x), f64::from(world.pins[i].y)), at);
        let near: Vec<usize> = (0..world.pins.len()).filter(|&i| off(i) <= REACH * world.region.metre && !marked(i) && (went <= STOOD || world.pins[i].respawn.is_some_and(|s| s < NEVER))).collect();
        names.iter().find_map(|name| {
            let fits = |i: usize| says(world, i).map_or(0.0, |s| alike(name, s));
            let best = near.iter().map(|&i| fits(i)).fold(0.0, f64::max);
            let first = near.iter().copied().filter(|&i| best > 0.0 && fits(i) >= best).min_by(|a, b| off(*a).total_cmp(&off(*b)))?;
            Some(with(world, first, &near))
        }).unwrap_or_default()
    }

    pub fn made(s: &Stage) -> Made {
        let mut out = Made::default();
        let t0 = Instant::now() + Duration::from_secs(10);
        let when = |t: f64| t0 + Duration::from_micros((t.max(0.0) * 1000.0) as u64);
        let mut app = App::new(s.late, Dice::of(s.seed, 1));
        let mut reads = Reads { names: &s.names, played: s.played, free: 0.0, back: Default::default(), dice: Dice::of(s.seed, 2), blind: s.blind, count: 0 };
        let (mut turns, mut place, mut watch) = (Dice::of(s.seed, 3), Dice::of(s.seed, 4), Dice::of(s.seed, 5));
        let (mut pickups, mut tapped, mut asked_key) = (Pickups::default(), false, 0.0);
        let (mut asked, mut looked, mut unread) = (-turns.between(0.0, 250.0), -turns.between(0.0, 1000.0), 0usize);
        let (mut arrow, mut last) = (f64::MIN, None::<(f64, P2)>);
        let mut pic: Option<(f64, Instant)> = None;
        let (mut t, mut w) = (turns.between(0.0, 33.0), watch.between(0.0, 12.0));
        let mut turned = -33.0;
        while t < s.play.long {
            while w <= t {
                if f_said(s.played.key(w, asked_key), Some(Duration::from_millis(13))) {
                    tapped = true;
                }
                asked_key = w;
                w += watch.between(12.2, 15.5);
            }
            if turns.in_100(10.0) {
                t += 5.0;
                continue;
            }
            let now = when(t);
            // (the arrow was held for 0.4 s; the place, track.rs `shows`, for 0.2, 0.6 with the arrow there and no more than
            // 5 m gone, and 1.5 without it for a player who stood)
            let look = s.minimap(t, &mut place);
            if look.arrow { arrow = t; }
            last = look.at.map(|at| (look.taken, at)).or(last);
            let up = t - arrow < 400.0;
            let here = last.filter(|l| {
                let (age, me) = (t - l.0, |t: f64| s.played.place(&s.play.way, t));
                let gone = far(me(l.0), me(t));
                age <= 200.0 || up && age <= 600.0 && gone <= 5.0 || !up && age <= 1500.0 && gone < 0.1
            }).map(|l| l.1);
            let mut told = vec![];
            while let Some((names, taken)) = reads.done(t) {
                unread -= 1;
                told.extend(pickups.read(&names, taken, here, METRE));
            }
            let f_down = std::mem::take(&mut tapped) && t - turned < 250.0 || s.played.key(t, asked_key) < 0;
            (asked_key, turned) = (t, t);
            let f_pressed = pickups.step(f_down, here, METRE, now);
            if f_pressed && let Some((of, taken)) = pic.take() {
                reads.send(t, of, taken, here.map(|at| around(&s.world, at)).unwrap_or_default());
                unread += 1;
            }
            if up && (f_pressed || t - asked >= if pickups.open() { 120.0 } else { 250.0 }) {
                asked = t;
                if let Some((_, of)) = app.read(t, None) {
                    pic = Some((of, now));
                }
            }
            if (f_pressed || unread == 0) && let Some((of, taken)) = pic.take_if(|p| pickups.wants(p.1)) {
                reads.send(t, of, taken, pickups.about().or(here).map(|at| around(&s.world, at)).unwrap_or_default());
                unread += 1;
            } else if unread == 0 && t - looked >= 1000.0 && let (Some(at), Some((of, taken))) = (here, pic) {
                looked = t;
                if !around(&s.world, at).is_empty() {
                    reads.send(t, of, taken, here.map(|at| around(&s.world, at)).unwrap_or_default());
                    unread += 1;
                }
            }
            for p in told {
                for i in picked(&s.world, &p.names, p.at, p.went, |i| out.marks.contains(&i)) {
                    out.marks.push(i);
                }
            }
            t += turns.between(33.0, 38.0);
        }
        (out.readings, out.pictures) = (reads.count, app.pictures);
        out
    }
}

/// A player who presses the shortcut for what they pick up, too: within these milliseconds of the pickup. And whether the
/// ledger is told of it, as it is since 0.5.21.
#[derive(Clone, Copy)]
struct Habit {
    within: (f64, f64),
    told: bool,
}

/// The rules and the schedule as they are: the same `Looks::turn` as the follower calls, and the main loop's ledger.
fn now(s: &Stage, habit: Option<Habit>) -> Made {
    let mut out = Made::default();
    let t0 = Instant::now() + Duration::from_secs(10);
    let when = |t: f64| t0 + Duration::from_micros(((t + 1000.0).max(0.0) * 1000.0) as u64);
    let mut app = App::new(s.late, Dice::of(s.seed, 1));
    let mut reads = Reads { names: &s.names, played: s.played, free: 0.0, back: Default::default(), dice: Dice::of(s.seed, 2), blind: s.blind, count: 0 };
    let (mut turns, mut place, mut watch) = (Dice::of(s.seed, 3), Dice::of(s.seed, 4), Dice::of(s.seed, 5));
    let (mut looks, mut button, mut changes, mut asked_key) = (Looks::<f64>::default(), Button::default(), vec![], 0.0);
    let (mut trail, mut ledger, mut near, mut seen) = (Trail::default(), Ledger::default(), false, 0.0);
    let (mut also, map, mut me) = (Dice::of(s.seed, 6), s.world.region.id, None);
    let mut down = None;
    let mut shortcuts: Vec<f64> = habit.map_or(vec![], |h| s.played.taken.iter().filter(|q| s.play.things[q.0].pin).map(|q| q.1 + also.between(h.within.0, h.within.1)).collect());
    let (mut t, mut w) = (turns.between(0.0, 33.0), watch.between(0.0, 12.0));
    while t < s.play.long {
        while w <= t {
            changes.extend(button.changes(s.played.key(w, asked_key), false, when(w)));
            down = changes.iter().rfind(|c| c.0).map(|c| c.1).or(down);
            asked_key = w;
            w += watch.between(12.2, 15.5);
        }
        if turns.in_100(10.0) {
            t += 5.0;
            continue;
        }
        let look = s.minimap(t, &mut place);
        if let Some(p) = look.at {
            trail.keep(Step { when: when(look.taken), map, at: p, height: None });
            me = Some(p);
            near = super::near(&s.world, p, |i| out.marks.contains(&i));
        }
        // (the arrow is missed for a look now and then, and looked for again 60 ms later)
        if t >= seen && (!look.arrow || turns.in_100(1.0)) {
            seen = t + 60.0;
        }
        let read: Vec<_> = std::iter::from_fn(|| reads.done(t)).collect();
        let turn = Turn { now: when(t), world: &s.world, trail: &trail, up: (t >= seen).then(|| when(look.taken)), near };
        let take = |every: Duration| app.read(t, Some(every.as_secs_f64() * 1e3)).map(|(at, of)| (of, when(at)));
        let picked = looks.turn(&turn, std::mem::take(&mut changes), read.into_iter(), take, |of, taken, names| reads.send(t, of, taken, names));
        for p in picked {
            let told = ledger.hear(&s.world, &p, None, |i| out.marks.contains(&i), when(t));
            out.marks.retain(|m| !told.unmark.contains(m));
            out.back += usize::from(!told.unmark.is_empty());
            out.unsure += usize::from(p.sure == Sure::No);
            out.marks.extend(told.mark);
        }
        // (as the main loop has it)
        let due = shortcuts.iter().filter(|at| **at <= t).count();
        shortcuts.retain(|at| *at > t);
        if habit.is_some_and(|h| h.told) {
            (0..due).for_each(|_| ledger.press(&s.world, me, down, when(t)));
            if let Some(Shortcut::Mark(Some(at), pins)) = ledger.shortcut(&s.world, when(t), None, |_| true, |i| out.marks.contains(&i), |at| beside(&s.world, at, None, &[], |i| !out.marks.contains(&i))) {
                ledger.marked(&s.world, &pins, at, when(t));
                out.marks.extend(pins);
            }
        } else {
            for at in (0..due).filter_map(|_| me) {
                out.marks.extend(beside(&s.world, at, None, &[], |i| !out.marks.contains(&i)));
            }
        }
        t += turns.between(33.0, 38.0);
    }
    (out.readings, out.pictures) = (reads.count, app.pictures);
    out.unseen = s.played.taken.iter().filter(|t| s.play.things[t.0].pin && !app.copies.iter().any(|c| s.played.on_screen(*c).contains(&t.0))).count();
    out
}

/// A way of playing; of what is taken so, how many in a hundred are caught at least, and how many marks are wrong at most
/// (in 300 plays: the test `fast_pickups_count`).
struct Way {
    name: &'static str,
    least: usize,
    wrong: usize,
    make: fn(&mut Dice) -> Play,
}

const PLANTS: [&str; 4] = ["Coral Branch", "Greenleaf Algae", "Threadstar Plant", "Lunar Daisy"];

fn plant(name: &'static str, at: P2) -> Thing {
    Thing { name, at, pin: true, takes: 0.0, once: false }
}

fn play(things: Vec<Thing>, way: Vec<(f64, P2)>, finger: Finger) -> Play {
    let long = way.last().unwrap().0 + 1500.0 + things.iter().map(|t| t.takes).sum::<f64>();
    Play { things, way, finger, stays: (50.0, 400.0), broken: 0, choice: 0, passes: vec![], refused: false, talk: None, reach: NEAR, blind: None, long }
}

/// Straight past the middle at `speed` (metres a second), `aside` of it, there at `t`.
fn past(t: f64, speed: f64, aside: f64) -> Vec<(f64, P2)> {
    let d = speed * t / 1000.0;
    vec![(0.0, (-d, aside)), (2.0 * t + 1500.0, (speed * (t + 1500.0) / 1000.0, aside))]
}

/// Up to the middle at `speed`, `short` of it from `t` on, for `stands` milliseconds; then off the other way.
fn up_to(t: f64, speed: f64, short: f64, aside: f64, stands: f64) -> Vec<(f64, P2)> {
    let d = speed * t / 1000.0;
    vec![(0.0, (-d - short, aside)), (t, (-short, aside)), (t + stands, (-short, aside)), (t + stands + 1500.0, (-short - speed * 1.5, aside))]
}

/// When the first thing's prompt comes into the game's list, nobody pressing.
fn comes(p: &Play) -> (f64, f64) {
    let l = played(&Play { finger: Finger::Rests, ..p.clone() }, &mut Dice::of(1, 1)).listed;
    l.iter().find(|l| l.0 == 0).map_or((1500.0, 2000.0), |l| (l.1, l.2))
}

fn once(d: &mut Dice, run: bool) -> Play {
    let (speed, aside) = (d.between(3.0, 7.0), d.between(-1.5, 1.5));
    let way = if run { past(1800.0, speed, aside) } else { up_to(1500.0, speed, d.between(0.3, 1.5), aside * 0.6, 2500.0) };
    let after = d.between(0.0, 400.0);
    play(vec![plant(d.one_of(&PLANTS), (0.0, 0.0))], way, Finger::Calm(vec![(0, after)]))
}

/// Past a plant at any distance its prompt still comes up at, also for a moment only.
fn grazing(d: &mut Dice) -> Play {
    let (speed, aside) = (d.between(3.0, 7.0), d.between(-2.45, 2.45));
    play(vec![plant(d.one_of(&PLANTS), (0.0, 0.0))], past(1800.0, speed, aside), Finger::Rests)
}

/// Past a plant nobody presses for, and something of no pin's `apart` before it (or after, if below 0) that is pressed
/// for again and again.
fn not_for_it(d: &mut Dice, before: bool) -> Play {
    let (speed, aside, far) = (d.between(3.0, 7.0), d.between(-2.4, 2.4), d.between(3.0, 6.0));
    let bench = Thing { pin: false, ..plant("Bench", (if before { -far } else { far }, 0.0)) };
    let mut p = play(vec![plant(d.one_of(&PLANTS), (0.0, 0.0)), bench], past(2500.0, speed, aside), Finger::Rests);
    p.passes = vec![0];
    let l = played(&p, &mut Dice::of(1, 1)).listed;
    let of = |i: usize| l.iter().find(|l| l.0 == i).map_or((9e9, 9e9), |l| (l.1, l.2));
    let (plant, bench) = (of(0), of(1));
    let a_second = d.between(4.0, 12.0);
    p.finger = if before {
        // had before the plant's prompt comes up, or given up then
        Finger::Again { a_second, from: bench.0 - d.between(-200.0, 600.0), after: d.between(0.0, 500.0), until: plant.0.min(bench.1) }
    } else {
        Finger::Again { a_second, from: plant.1 + d.between(5.0, 300.0), after: d.between(0.0, 500.0), until: bench.1 }
    };
    p
}

fn again(d: &mut Dice, a_second: f64) -> Play {
    let run = d.in_100(50.0);
    let mut p = once(d, run);
    let (up, goes) = comes(&p);
    // begun up to a second before the prompt, or up to 0.4 s after it
    let from = if d.in_100(60.0) { up - d.between(0.0, 1000.0) } else { up + d.between(0.0, 400.0) };
    p.finger = Finger::Again { a_second, from, after: d.between(0.0, 500.0), until: if run { goes + d.between(0.0, 600.0) } else { up + 2500.0 } };
    p
}

/// Two things side by side, both within reach: `other` its name, each `takes` so long.
fn beside_another(d: &mut Dice, name: &'static str, other: &'static str, takes: (f64, f64), pin: bool) -> Vec<Thing> {
    let (a, far) = (d.between(0.0, std::f64::consts::TAU), d.between(0.6, 1.2));
    vec![Thing { takes: takes.0, ..plant(name, (0.0, 0.0)) }, Thing { pin, takes: takes.1, ..plant(other, (a.cos() * far, a.sin() * far)) }]
}

/// Past a coral and `other` beside it, pressing again and again.
fn two_on_the_run(d: &mut Dice, other: &'static str) -> Play {
    let t = beside_another(d, "Coral Branch", other, (0.0, 0.0), true);
    let (v, a) = (d.between(3.0, 7.0), d.between(-1.2, 1.2));
    let mut p = play(t, past(1500.0, v, a), Finger::Rests);
    let (up, goes) = comes(&p);
    p.finger = Finger::Again { a_second: d.between(5.0, 12.0), from: up + d.between(-1000.0, 400.0), after: d.between(0.0, 500.0), until: goes + d.between(0.0, 600.0) };
    p
}

/// Up to the middle, standing there, and off after `stands`.
fn stands(d: &mut Dice, stands: f64) -> Vec<(f64, P2)> {
    let (speed, short, aside) = (d.between(3.0, 7.0), d.between(0.3, 0.9), d.between(-0.6, 0.6));
    up_to(1500.0, speed, short, aside, stands)
}

/// Past a row of things `apart` metres from each other, the first at the middle.
fn row(d: &mut Dice, names: &[&'static str], speed: f64, apart: f64) -> (Vec<Thing>, Vec<(f64, P2)>) {
    let things = names.iter().enumerate().map(|(i, n)| plant(n, (i as f64 * apart, d.between(-1.0, 1.0)))).collect();
    let before = 1200.0;
    let long = before + (names.len() as f64 - 1.0) * apart / speed * 1000.0 + 900.0;
    (things, vec![(0.0, (-speed * before / 1000.0, 0.0)), (long, (speed * (long - before) / 1000.0, 0.0))])
}

const TAKES: [f64; 3] = [300.0, 1200.0, 1400.0];

/// Things lying together, all within reach of a player who stands there for `long`: their names, and how long each takes.
fn together(d: &mut Dice, these: &[(&'static str, f64)], long: f64) -> Play {
    let turn = std::f64::consts::TAU / these.len() as f64;
    let things = these.iter().enumerate().map(|(i, n)| { let (a, r) = (turn * (i as f64 + d.between(0.0, 0.6)), d.between(0.4, 1.0)); Thing { takes: n.1, ..plant(n.0, (a.cos() * r, a.sin() * r)) } }).collect();
    let way = stands(d, long);
    let calm = (0..these.len()).map(|i| (i, d.between(0.0, 400.0))).collect();
    play(things, way, Finger::Calm(calm))
}

/// Up to one thing after the other and on, 1 to 3.5 m apart, each pressed for once.
fn cluster(d: &mut Dice, once: bool) -> Play {
    let n = d.one_of(&PLANTS);
    let speed = d.between(2.0, 6.0);
    let (mut t, mut x, mut things, mut way, mut calm) = (1200.0, 0.0, vec![], vec![(0.0, (-1.2 * speed, 0.0)), (1200.0, (0.0, 0.0))], vec![]);
    for i in 0..4 {
        things.push(Thing { once, ..plant(n, (x + d.between(0.3, 1.0), d.between(-0.6, 0.6))) });
        calm.push((i, d.between(0.0, 400.0)));
        t += d.between(900.0, 1600.0);
        way.push((t, (x, 0.0)));
        let on = d.between(1.0, 3.5);
        (t, x) = (t + on / speed * 1000.0, x + on);
        way.push((t, (x, 0.0)));
    }
    play(things, way, Finger::Calm(calm))
}

/// Through a field of `n` plants of so many kinds, `apart` metres from each other on the way and up to `wide` beside it.
fn field(d: &mut Dice, n: usize, kinds: usize, speed: (f64, f64), apart: (f64, f64), wide: f64, a_second: (f64, f64)) -> Play {
    let first = (d.roll() * 4.0) as usize;
    let mut x = 0.0;
    let things: Vec<Thing> = (0..n).map(|_| { x += d.between(apart.0, apart.1); let k = (d.roll() * kinds as f64) as usize; plant(PLANTS[(first + k) % 4], (x, d.between(-wide, wide))) }).collect();
    let v = d.between(speed.0, speed.1);
    let long = 1200.0 + (x + 4.0) / v * 1000.0;
    play(things, vec![(0.0, (-1.2 * v, 0.0)), (long, (x + 4.0, 0.0))], Finger::Again { a_second: d.between(a_second.0, a_second.1), from: d.between(200.0, 1000.0), after: d.between(0.0, 500.0), until: long })
}

/// Some while's collecting: clusters of one to four plants, 8 to 14 m from each other, up to each plant in turn and there
/// for a moment; pressed again and again beside them, or once for each and now and then once more.
fn collecting(d: &mut Dice, speed: (f64, f64), a_second: Option<(f64, f64)>, stops: (f64, f64)) -> Play {
    let v = d.between(speed.0, speed.1);
    let (mut t, mut x, mut me) = (0.0, 0.0, (-8.0, 0.0));
    let (mut things, mut way, mut at) = (vec![], vec![(0.0, me)], vec![]);
    for _ in 0..6 {
        let (kind, c) = (d.one_of(&PLANTS), (x, d.between(-3.0, 3.0)));
        let mut these: Vec<Thing> = (0..d.one_of(&[1, 1, 2, 2, 3, 4])).map(|_| { let n = if d.in_100(75.0) { kind } else { d.one_of(&PLANTS) }; plant(n, (c.0 + d.between(-1.8, 1.8), c.1 + d.between(-1.8, 1.8))) }).collect();
        while !these.is_empty() {
            // the nearest first, to within a step of it
            these.sort_by(|a, b| far(b.at, me).total_cmp(&far(a.at, me)));
            let one = these.pop().unwrap();
            let to = (one.at.0 + d.between(-0.7, 0.7), one.at.1 + d.between(-0.7, 0.7));
            t += far(me, to) / v * 1000.0;
            me = to;
            way.push((t, me));
            at.push(t - d.between(-100.0, 350.0));
            if d.in_100(25.0) { at.push(at.last().unwrap() + d.between(180.0, 450.0)); }
            t += d.between(stops.0, stops.1);
            way.push((t, me));
            things.push(one);
        }
        x += d.between(8.0, 14.0);
    }
    way.push((t + 1500.0, (me.0 + v * 1.5, me.1)));
    if let Some(a) = a_second {
        let apart = 1000.0 / d.between(a.0, a.1);
        let mut u = 0.0;
        at.clear();
        while u < t + 800.0 {
            if things.iter().any(|q| far(q.at, place_at(&way, u)) < 3.5) { at.push(u); }
            u += apart * d.between(0.85, 1.15);
        }
    }
    at.sort_by(f64::total_cmp);
    play(things, way, Finger::At(at))
}

/// Up to something and there for a moment, past a plant on the way that lies above or below it in the list and that nobody
/// takes.
fn past_one(d: &mut Dice, above: bool, takes: f64) -> Play {
    let (speed, on, aside, short) = (d.between(3.0, 7.0), d.between(3.5, 5.5), d.between(-1.5, 1.5), d.between(0.3, 1.9));
    let mut things = vec![plant("Coral Branch", (0.0, 0.0)), Thing { takes, ..plant(if takes > 0.0 { "Dig" } else { "Lunar Daisy" }, (on, aside)) }];
    let there = (on - short, aside);
    let t = (there.0 + 8.0) / speed * 1000.0;
    let way = vec![(0.0, (-8.0, aside)), (t, there), (t + 3000.0, there), (t + 4500.0, (there.0 + speed * 1.5, aside))];
    if !above { things.swap(0, 1); }
    let mut p = play(things, way, Finger::Calm(vec![(usize::from(above), d.between(0.0, 250.0))]));
    (p.passes, p.choice) = (vec![usize::from(!above)], usize::from(above));
    p
}

/// Beside a plant for a while, pressed once (for something else that is none's, or for nothing: it isn't to be had), then
/// off at a walk.
fn off_at_a_walk(d: &mut Dice, other: bool) -> Play {
    let (v, at) = (d.between(0.7, 2.5), d.between(0.3, 1.9));
    let mut things = vec![plant(d.one_of(&PLANTS), (0.0, 0.0))];
    if other { things.push(Thing { pin: false, ..plant("Bench", (-at - 0.5, 0.3)) }); }
    let go = 1500.0 + d.between(500.0, 2500.0);
    let way = vec![(0.0, (-at - 7.5, 0.0)), (1500.0, (-at, 0.0)), (go, (-at, 0.0)), (go + 6000.0 / v, (-at - 6.0, 0.0))];
    let mut p = play(things, way, Finger::Calm(vec![(usize::from(other), d.between(0.0, 400.0))]));
    (p.choice, p.passes, p.refused) = (usize::from(other), vec![0], !other);
    p
}

/// Something of no pin's beside a plant pressed for, that opens a talk, a shop, a door: the screen is covered for `long`,
/// from a moment after the prompts went on. `stands`: how long the player is there, the talk not counted.
fn a_talk(d: &mut Dice, long: f64, stands_for: f64) -> Play {
    let t = beside_another(d, "Coral Branch", "Talk", (0.0, 0.0), false);
    let w = stands(d, stands_for);
    let mut p = play(t, w, Finger::Calm(vec![(1, d.between(0.0, 400.0))]));
    p.long += 5000.0;
    (p.choice, p.talk) = (1, Some((1, long, d.between(0.0, 300.0))));
    p
}

/// Something to take that has another's name in its own, and that other beside it.
const WITHIN_ANOTHER: [[&str; 2]; 2] = [["Coral Branch", "Abnormal Coral Branch"], ["Abnormal Coral Branch", "Coral Branch"]];

const WAYS: &[Way] = &[
    Way { name: "once, standing", least: 99, wrong: 0, make: |d| once(d, false) },
    Way { name: "once, on the run", least: 96, wrong: 0, make: |d| once(d, true) },
    Way { name: "once, riding past", least: 95, wrong: 0, make: |d| { let v = d.between(9.0, 14.0); let a = d.between(-1.0, 1.0); let x = d.between(0.0, 120.0); play(vec![plant(d.one_of(&PLANTS), (0.0, 0.0))], past(1500.0, v, a), Finger::Calm(vec![(0, x)])) } },
    Way { name: "riding past, 2 to 4 a second", least: 88, wrong: 0, make: |d| {
        let (v, a) = (d.between(9.0, 14.0), d.between(-1.5, 1.5));
        let mut p = play(vec![plant(d.one_of(&PLANTS), (0.0, 0.0))], past(1500.0, v, a), Finger::Rests);
        let (up, goes) = comes(&p);
        p.finger = Finger::Again { a_second: d.between(2.0, 4.0), from: up - d.between(0.0, 600.0), after: d.between(0.0, 500.0), until: goes + d.between(0.0, 400.0) };
        p
    } },
    Way { name: "2 a second", least: 93, wrong: 0, make: |d| again(d, 2.0) },
    Way { name: "5 a second", least: 94, wrong: 0, make: |d| again(d, 5.0) },
    Way { name: "8 a second", least: 95, wrong: 0, make: |d| again(d, 8.0) },
    Way { name: "10 a second", least: 95, wrong: 0, make: |d| again(d, 10.0) },
    Way { name: "12 a second", least: 95, wrong: 0, make: |d| again(d, 12.0) },
    Way { name: "dig or chest, once", least: 99, wrong: 0, make: |d| { let mut p = once(d, false); p.things[0].takes = d.one_of(&TAKES); p } },
    Way { name: "dig or chest, 8 a second", least: 95, wrong: 0, make: |d| {
        let way = stands(d, 3000.0);
        let mut p = play(vec![Thing { takes: d.one_of(&TAKES), ..plant("Dig", (0.0, 0.0)) }], way, Finger::Rests);
        let up = comes(&p).0;
        p.finger = Finger::Again { a_second: d.between(5.0, 12.0), from: up - d.between(-300.0, 800.0), after: d.between(0.0, 600.0), until: up + 3000.0 };
        p
    } },
    Way { name: "broken off, taken after all", least: 99, wrong: 0, make: |d| {
        let way = stands(d, 7000.0);
        let (x, y, z) = (d.between(0.0, 400.0), d.between(0.0, 400.0), d.between(0.0, 400.0));
        let mut p = play(vec![Thing { takes: d.one_of(&TAKES), ..plant("Elite Egg", (0.0, 0.0)) }], way, Finger::Calm(vec![(0, x), (0, y), (0, z)]));
        p.broken = d.one_of(&[1, 2]);
        p
    } },
    Way { name: "broken off, and left", least: 0, wrong: 0, make: |d| {
        let way = stands(d, 3000.0);
        let x = d.between(0.0, 400.0);
        let up = 1500.0;
        let mut p = play(vec![Thing { takes: d.one_of(&[1200.0, 1400.0]), ..plant("Elite Egg", (0.0, 0.0)) }], way, Finger::Rests);
        p.finger = Finger::At(vec![up + x]);
        p.broken = 1;
        p
    } },
    Way { name: "two in a row, 8 a second", least: 94, wrong: 0, make: |d| { let (v, a) = (d.between(3.0, 7.0), d.between(2.5, 5.0)); let n = [d.one_of(&PLANTS), d.one_of(&PLANTS)]; let (t, w) = row(d, &n, v, a); let long = w[1].0; play(t, w, Finger::Again { a_second: 8.0, from: 500.0, after: d.between(0.0, 500.0), until: long }) } },
    Way { name: "three in two seconds, calm", least: 95, wrong: 0, make: |d| { let (v, a) = (d.between(4.5, 7.0), d.between(3.0, 4.5)); let n = [d.one_of(&PLANTS), d.one_of(&PLANTS), d.one_of(&PLANTS)]; let (t, w) = row(d, &n, v, a); let x = [d.between(0.0, 200.0), d.between(0.0, 200.0), d.between(0.0, 200.0)]; play(t, w, Finger::Calm(vec![(0, x[0]), (1, x[1]), (2, x[2])])) } },
    Way { name: "three in two seconds, 5 to 12", least: 93, wrong: 0, make: |d| { let (v, a) = (d.between(4.5, 7.0), d.between(3.0, 4.5)); let n = [d.one_of(&PLANTS), d.one_of(&PLANTS), d.one_of(&PLANTS)]; let (t, w) = row(d, &n, v, a); let long = w[1].0; play(t, w, Finger::Again { a_second: d.between(5.0, 12.0), from: 500.0, after: d.between(0.0, 500.0), until: long }) } },
    Way { name: "a cluster, stopping at each", least: 96, wrong: 0, make: |d| cluster(d, false) },
    Way { name: "a cluster found only once", least: 95, wrong: 0, make: |d| cluster(d, true) },
    Way { name: "three pots together", least: 98, wrong: 0, make: |d| together(d, &[("Simple Clay Pot", 300.0); 3], 6000.0) },
    Way { name: "two plants and a dig together", least: 99, wrong: 0, make: |d| together(d, &[("Coral Branch", 0.0), ("Dig", 1400.0), ("Coral Branch", 0.0)], 6000.0) },
    Way { name: "two plants and a dig together, 5 to 12", least: 95, wrong: 0, make: |d| { let mut p = together(d, &[("Coral Branch", 0.0), ("Dig", 1400.0), ("Coral Branch", 0.0)], 3500.0); p.finger = Finger::Again { a_second: d.between(5.0, 12.0), from: d.between(800.0, 1900.0), after: d.between(0.0, 500.0), until: 7500.0 }; p } },
    Way { name: "a field on the run, 2 to 4", least: 86, wrong: 46, make: |d| field(d, 6, 2, (4.5, 7.0), (1.0, 2.5), 1.0, (2.0, 4.0)) },
    Way { name: "a field on the run, 5 to 12", least: 88, wrong: 9, make: |d| field(d, 6, 2, (4.5, 7.0), (1.0, 2.5), 1.0, (5.0, 12.0)) },
    Way { name: "a field riding, 5 to 12", least: 91, wrong: 62, make: |d| field(d, 6, 2, (9.0, 14.0), (2.0, 5.0), 1.0, (5.0, 12.0)) },
    Way { name: "collecting for a while, once each", least: 92, wrong: 2, make: |d| collecting(d, (4.5, 7.0), None, (100.0, 700.0)) },
    Way { name: "collecting for a while, 3 to 7", least: 90, wrong: 0, make: |d| collecting(d, (4.5, 7.0), Some((3.0, 7.0)), (100.0, 700.0)) },
    Way { name: "two of a kind, one taken", least: 97, wrong: 0, make: |d| { let t = beside_another(d, "Coral Branch", "Coral Branch", (0.0, 0.0), true); let w = stands(d, 2000.0); let x = d.between(0.0, 400.0); play(t, w, Finger::Calm(vec![(0, x)])) } },
    Way { name: "two of a kind, both, 8 a second", least: 94, wrong: 0, make: |d| { let t = beside_another(d, "Coral Branch", "Coral Branch", (0.0, 0.0), true); let w = stands(d, 2500.0); let from = d.between(500.0, 1900.0); play(t, w, Finger::Again { a_second: 8.0, from, after: d.between(0.0, 500.0), until: 4500.0 }) } },
    Way { name: "one beside another", least: 98, wrong: 0, make: |d| { let long = d.one_of(&TAKES); let t = beside_another(d, "Dig", "Coral Branch", (long, 0.0), true); let w = stands(d, 2800.0); let x = d.between(0.0, 400.0); play(t, w, Finger::Calm(vec![(0, x)])) } },
    Way { name: "one beside another, both, 8 a second", least: 97, wrong: 0, make: |d| { let long = d.one_of(&TAKES); let t = beside_another(d, "Dig", "Coral Branch", (long, 0.0), true); let w = stands(d, 2500.0); let from = d.between(500.0, 1900.0); play(t, w, Finger::Again { a_second: 8.0, from, after: d.between(0.0, 500.0), until: 6500.0 }) } },
    Way { name: "one beside another, on the run", least: 93, wrong: 0, make: |d| { let n = d.one_of(&["Lunar Daisy", "Greenleaf Algae"]); let t = beside_another(d, "Coral Branch", n, (0.0, 0.0), true); let (v, a) = (d.between(3.0, 7.0), d.between(-1.2, 1.2)); let x = d.between(0.0, 300.0); play(t, past(1500.0, v, a), Finger::Calm(vec![(0, x)])) } },
    Way { name: "the lower of two chosen", least: 98, wrong: 0, make: |d| { let long = d.one_of(&TAKES); let t = beside_another(d, "Coral Branch", "Dig", (0.0, long), true); let w = stands(d, 2800.0); let x = d.between(0.0, 400.0); let mut p = play(t, w, Finger::Calm(vec![(1, x)])); p.choice = 1; p } },
    Way { name: "the lower chosen, on the run", least: 75, wrong: 17, make: |d| { let n = d.one_of(&["Lunar Daisy", "Greenleaf Algae"]); let t = beside_another(d, "Coral Branch", n, (0.0, 0.0), true); let (v, a) = (d.between(3.0, 7.0), d.between(-1.2, 1.2)); let x = d.between(0.0, 300.0); let mut p = play(t, past(1500.0, v, a), Finger::Calm(vec![(1, x)])); p.choice = 1; p } },
    Way { name: "one beside another, on the run, 5 to 12", least: 95, wrong: 0, make: |d| { let n = d.one_of(&["Lunar Daisy", "Greenleaf Algae"]); two_on_the_run(d, n) } },
    Way { name: "two of a kind, on the run, 5 to 12", least: 91, wrong: 2, make: |d| two_on_the_run(d, "Coral Branch") },
    Way { name: "a name in another's, one taken", least: 98, wrong: 0, make: |d| { let n = d.one_of(&WITHIN_ANOTHER); let t = beside_another(d, n[0], n[1], (0.0, 0.0), true); let w = stands(d, 2000.0); play(t, w, Finger::Calm(vec![(0, d.between(0.0, 400.0))])) } },
    Way { name: "a name in another's, both, 5 to 12", least: 97, wrong: 0, make: |d| { let n = d.one_of(&WITHIN_ANOTHER); let t = beside_another(d, n[0], n[1], (0.0, 0.0), true); let w = stands(d, 2500.0); play(t, w, Finger::Again { a_second: d.between(5.0, 12.0), from: d.between(500.0, 1900.0), after: d.between(0.0, 500.0), until: 4500.0 }) } },
    Way { name: "past the lower one to the upper", least: 93, wrong: 4, make: |d| { let takes = d.one_of(&[0.0, 1400.0]); past_one(d, false, takes) } },
    Way { name: "past the upper one to the lower", least: 90, wrong: 14, make: |d| { let takes = d.one_of(&[0.0, 1400.0]); past_one(d, true, takes) } },
    Way { name: "taken, and a menu opened", least: 89, wrong: 0, make: |d| {
        let (long, after) = (d.between(500.0, 6000.0), d.between(0.0, 800.0));
        let mut p = once(d, false);
        (p.way, p.talk) = (stands(d, 800.0 + after), Some((0, long, after)));
        p.long += long;
        p
    } },
    Way { name: "place unknown at the press", least: 97, wrong: 0, make: |d| { let run = d.in_100(50.0); let mut p = once(d, run); let up = comes(&p).0; let from = up + d.between(-200.0, 300.0); p.blind = Some((from, from + d.between(100.0, 600.0))); p } },
    Way { name: "NONE: past, nothing pressed", least: 0, wrong: 0, make: |d| { let mut p = grazing(d); p.finger = Finger::Rests; p } },
    Way { name: "NONE: pressed just after it left", least: 0, wrong: 0, make: |d| { let mut p = grazing(d); let g = comes(&p).1; p.finger = Finger::At(vec![g + d.between(5.0, 300.0)]); p } },
    Way { name: "NONE: pressed before it came up", least: 0, wrong: 2, make: |d| { let mut p = grazing(d); let u = comes(&p).0; p.finger = Finger::At(vec![u - d.between(0.0, 300.0)]); p } },
    Way { name: "NONE: again and again for the one before", least: 0, wrong: 0, make: |d| not_for_it(d, true) },
    Way { name: "NONE: again and again for the next", least: 0, wrong: 2, make: |d| not_for_it(d, false) },
    Way { name: "NONE: not to be had, once", least: 0, wrong: 9, make: |d| { let s = d.between(100.0, 3000.0); let w = stands(d, s); let x = d.between(0.0, 400.0); let mut p = play(vec![plant("Coral Branch", (0.0, 0.0))], w, Finger::Rests); p.finger = Finger::At(vec![comes(&p).0 + 150.0 + x]); p.refused = true; p } },
    Way { name: "NONE: not to be had, 5 to 12", least: 0, wrong: 4, make: |d| { let s = d.between(100.0, 3000.0); let w = stands(d, s); let mut p = play(vec![plant("Coral Branch", (0.0, 0.0))], w, Finger::Rests); let (u, g) = comes(&p); p.finger = Finger::Again { a_second: d.between(5.0, 12.0), from: u + d.between(-300.0, 300.0), after: 0.0, until: u + (g - u) * d.between(0.3, 1.0) }; p.refused = true; p } },
    Way { name: "NONE: not to be had, off at a walk", least: 0, wrong: 24, make: |d| off_at_a_walk(d, false) },
    Way { name: "NONE: not to be had, past a row, 2 to 8", least: 0, wrong: 886, make: |d| { let mut p = field(d, 4, 2, (4.0, 7.0), (2.0, 5.0), 1.5, (2.0, 8.0)); p.refused = true; p } },
    Way { name: "NONE: one press the game doesn't take", least: 0, wrong: 108, make: |d| { let mut p = grazing(d); let (u, g) = comes(&p); (p.finger, p.refused) = (Finger::At(vec![d.between(u - 200.0, g + 200.0)]), true); p } },
    Way { name: "NONE: broken off by walking on", least: 0, wrong: 13, make: |d| {
        let (v, short) = (d.between(4.0, 7.0), d.between(0.3, 0.9));
        let at = (1650.0 - (NEAR - short) / v * 1000.0 + d.between(0.0, 400.0)).max(1500.0);
        let way = up_to(1500.0, v, short, 0.0, at - 1500.0 + d.between(20.0, 300.0));
        let mut p = play(vec![Thing { takes: d.one_of(&[900.0, 1200.0, 1400.0]), ..plant("Elite Egg", (0.0, 0.0)) }], way, Finger::At(vec![at]));
        p.broken = 1;
        p
    } },
    Way { name: "NONE: another's prompt, off at a walk", least: 0, wrong: 2, make: |d| off_at_a_walk(d, true) },
    Way { name: "NONE: another's prompt, standing", least: 0, wrong: 3, make: |d| { let long = d.one_of(&TAKES); let mut t = beside_another(d, "Coral Branch", "Bench", (0.0, long), false); t[0].takes = d.one_of(&[0.0, 1200.0]); let s = d.between(1200.0, 3000.0); let w = stands(d, s); let x = d.between(0.0, 400.0); let mut p = play(t, w, Finger::Calm(vec![(1, x)])); p.choice = 1; p } },
    Way { name: "NONE: another's prompt, on the run", least: 0, wrong: 86, make: |d| { let t = beside_another(d, "Coral Branch", "Bench", (0.0, 0.0), false); let (v, a) = (d.between(3.0, 7.0), d.between(-1.2, 1.2)); let x = d.between(0.0, 300.0); let mut p = play(t, past(1500.0, v, a), Finger::Calm(vec![(1, x)])); p.choice = 1; p } },
    Way { name: "NONE: a talk covers it", least: 0, wrong: 0, make: |d| { let (long, stands) = (d.between(1500.0, 5000.0), d.between(1000.0, 3000.0)); a_talk(d, long, stands) } },
    Way { name: "NONE: a talk, and off at once", least: 0, wrong: 0, make: |d| { let (long, stands) = (d.between(1500.0, 5000.0), d.between(200.0, 900.0)); a_talk(d, long, stands) } },
    Way { name: "NONE: a door leads elsewhere", least: 0, wrong: 0, make: |d| a_talk(d, 60000.0, 2000.0) },
];

/// What came of so many plays of one way: [caught, missed, wrong] before and now; taken; caught before and not now; wrong
/// now and not before; marks on another pin of the name than the one taken, before and now; readings and pictures before
/// and now; given back unsure, and marks taken back.
#[derive(Default)]
struct Tally { before: [usize; 3], now: [usize; 3], taken: usize, lost: usize, new: usize, other: [usize; 2], cost: [usize; 4], unsure: usize, back: usize, unseen: usize, lost_in: Vec<u64>, missed_in: Vec<u64>, wrong_in: Vec<u64> }

fn tally(k: usize, count: u64, stays: (f64, f64), sight: Sight) -> Tally {
    let mut all = Tally::default();
    for n in 0..count {
        let seed = n * 1000 + k as u64;
        let mut dice = Dice::of(seed, 9);
        let mut p = (WAYS[k].make)(&mut dice);
        (p.stays, p.reach) = (stays, NEAR + dice.between(-0.5, 0.5));
        let g = played(&p, &mut dice);
        let s = Stage::new(&p, &g, seed, sight);
        let (a, b) = (before::made(&s), now(&s, None));
        let (x, y) = (s.count(&a.marks), s.count(&b.marks));
        for (sum, v) in all.before.iter_mut().zip([x.0, x.1, x.2]).chain(all.now.iter_mut().zip([y.0, y.1, y.2])) {
            *sum += v;
        }
        all.taken += x.0 + x.1;
        all.new += y.2.saturating_sub(x.2);
        for (sum, (m, c)) in all.other.iter_mut().zip([(&a, x), (&b, y)]) { *sum += s.elsewhere(&m.marks).saturating_sub(c.2); }
        if x.0 > y.0 { all.lost += x.0 - y.0; all.lost_in.push(seed); }
        if y.2 > 0 { all.wrong_in.push(seed); }
        if y.1 > b.unseen { all.missed_in.push(seed); }
        for (sum, v) in all.cost.iter_mut().zip([a.readings, a.pictures, b.readings, b.pictures]) {
            *sum += v;
        }
        (all.unsure, all.back, all.unseen) = (all.unsure + b.unsure, all.back + b.back, all.unseen + b.unseen);
    }
    all
}

/// All ways at once, on a few threads.
fn tallies(jobs: &[(usize, (f64, f64))], count: u64, sight: Sight) -> Vec<Tally> {
    let next = std::sync::atomic::AtomicUsize::new(0);
    let mut done: Vec<(usize, Tally)> = std::thread::scope(|s| {
        let all: Vec<_> = (0..4).map(|_| s.spawn(|| {
            let mut mine = vec![];
            while let n = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed) && let Some(&(k, stays)) = jobs.get(n) {
                mine.push((n, tally(k, count, stays, sight)));
            }
            mine
        })).collect();
        all.into_iter().flat_map(|t| t.join().unwrap()).collect()
    });
    done.sort_by_key(|d| d.0);
    done.into_iter().map(|d| d.1).collect()
}

/// Some seventeen thousand plays, always the same: each way of playing does as well as it is said above to, and none is
/// caught less often than before; all in all there are far fewer wrong marks. (More than before only for who rides through
/// a whole field and presses all the while: 57 against 25 of 1705 taken, with 1571 caught against 1209.)
#[test]
fn fast_pickups_count() {
    let all: Vec<(usize, (f64, f64))> = (0..WAYS.len()).map(|k| (k, (50.0, 400.0))).collect();
    let all = tallies(&all, 300, SIGHT);
    let not: Vec<String> = WAYS.iter().zip(&all).filter_map(|(way, t)| {
        let well = t.now[0] * 100 >= way.least * t.taken && t.now[2] <= way.wrong && (way.least == 0 || t.now[0] >= t.before[0]);
        (!well).then(|| format!("{}: of {} caught {} and wrong {}; before {} and {}", way.name, t.taken, t.now[0], t.now[2], t.before[0], t.before[2]))
    }).collect();
    assert!(not.is_empty(), "{not:#?}");
    let wrong = |of: fn(&Tally) -> usize| all.iter().map(of).sum::<usize>();
    assert!(wrong(|t| t.now[2]) * 3 < wrong(|t| t.before[2]));
}

/// So many of a way's plays, once for each of these habits: how many things are taken in them, and how many marks are too many
/// and how many missing with each habit.
fn habits<const N: usize>(name: &str, count: u64, habits: [Option<Habit>; N]) -> (usize, [(usize, usize); N]) {
    let (k, way) = WAYS.iter().enumerate().find(|w| w.1.name == name).unwrap();
    let (mut taken, mut out) = (0, [(0, 0); N]);
    for n in 0..count {
        let seed = n * 1000 + k as u64;
        let mut dice = Dice::of(seed, 9);
        let mut p = (way.make)(&mut dice);
        p.reach = NEAR + dice.between(-0.5, 0.5);
        let g = played(&p, &mut dice);
        let s = Stage::new(&p, &g, seed, SIGHT);
        for (habit, (wrong, missed)) in habits.iter().zip(&mut out) {
            let c = s.count(&now(&s, *habit).marks);
            (*wrong, *missed) = (*wrong + c.2, *missed + c.1);
        }
        taken += g.taken.iter().filter(|q| p.things[q.0].pin).count();
    }
    (taken, out)
}

/// Whoever presses the shortcut for what they pick up, too, gets one mark for it and not one more for the next of its name;
/// and fewer of their pickups stay unmarked than of one who never presses it. (Pressed before the pickup, it marks what is
/// nearest then, which now and then is another thing.)
#[test]
fn the_shortcut_pressed_too_marks_no_second_one() {
    let names = ["once, standing", "once, on the run", "dig or chest, once", "a cluster, stopping at each", "three pots together", "collecting for a while, once each"];
    for (within, most) in [((-1500.0, 0.0), 30), ((0.0, 700.0), 3), ((700.0, 2000.0), 12)] {
        let (mut taken, mut all) = (0, [(0, 0); 3]);
        for name in names {
            let (t, some) = habits(name, 60, [None, Some(Habit { within, told: false }), Some(Habit { within, told: true })]);
            taken += t;
            all.iter_mut().zip(some).for_each(|(a, b)| *a = (a.0 + b.0, a.1 + b.1));
        }
        let [never, untold, told] = all;
        let said = format!("the shortcut {:.0} to {:.0} ms after each of {taken} pickups: marks too many and missing {told:?}; never pressed {never:?}; the ledger not told of it {untold:?}", within.0, within.1);
        println!("{said}");
        assert!(told.0 <= most && told.1 < never.1 && untold.0 > 150, "{said}");
    }
}

/// By hand: the table (`OW_COUNT` plays a line, `OW_WAY` for the ways with this in their name only, `OW_STAYS` for the
/// prompt's stay in columns, `OW_BLIND` in 100 prompts not made out, `OW_LATE` how far the pictures are behind, 30 ms and up
/// to 40 more unless given).
#[test]
#[ignore]
fn table() {
    let of = |name: &str, or: f64| std::env::var(name).ok().and_then(|c| c.parse().ok()).unwrap_or(or);
    let count = of("OW_COUNT", 1000.0) as u64;
    let columns = if std::env::var("OW_STAYS").is_ok() { vec![(100.0, 100.0), (150.0, 150.0), (200.0, 200.0), (300.0, 300.0)] } else { vec![(50.0, 400.0)] };
    let only = std::env::var("OW_WAY").unwrap_or_default();
    let jobs: Vec<(usize, (f64, f64))> = (0..WAYS.len()).filter(|k| WAYS[*k].name.contains(&only)).flat_map(|k| columns.iter().map(move |c| (k, *c))).collect();
    let late = of("OW_LATE", SIGHT.late.0);
    let all = tallies(&jobs, count, Sight { blind: of("OW_BLIND", 0.0), late: (late, late + 40.0) });
    println!("{:<41}{:>9} {:>6} | {:>6} {:>5} {:>5} | {:>6} {:>5} {:>5} {:>5} | {:>6} {:>5} {:>6} | readings, pictures a play; new wrong marks, on another pin", "", "stays", "taken", "caught", "miss", "WRONG", "caught", "miss", "WRONG", "lost", "unsure", "back", "unseen");
    for ((k, stays), t) in jobs.iter().zip(&all) {
        let pc = |v: usize| v as f64 * 100.0 / t.taken.max(1) as f64;
        let a = |v: usize| v as f64 / count as f64;
        println!("{:<41}{:>9} {:>6} | {:>6} {:>4.0}% {:>5} | {:>6} {:>4.1}% {:>5} {:>5} | {:>6} {:>5} {:>6} | {:.1} {:.1} -> {:.1} {:.1}{}", WAYS[*k].name, format!("{:.0}-{:.0}", stays.0, stays.1), t.taken, t.before[0], pc(t.before[1]), t.before[2], t.now[0], pc(t.now[1]), t.now[2], t.lost, t.unsure, t.back, t.unseen,
            a(t.cost[0]), a(t.cost[1]), a(t.cost[2]), a(t.cost[3]), format!("; {}, {} -> {}{}", t.new, t.other[0], t.other[1], if std::env::var("OW_SEEDS").is_ok() { format!("  lost in {:?} missed in {:?} wrong in {:?}", &t.lost_in[..t.lost_in.len().min(5)], &t.missed_in[..t.missed_in.len().min(8)], &t.wrong_in[..t.wrong_in.len().min(5)]) } else { String::new() }));
    }
}
