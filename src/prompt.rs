//! What the player picks up: the game's prompt right of the player ("[F] Threadstar Plant", "[F] Dig") names what they
//! stand at. F pressed on it, and the prompt gone within a few seconds with the player still there, is the pickup:
//! the one pin of that name nearest them is marked, and nothing else. Seen on 20 Dec 2026 at 4K: the prompt's box from
//! x 1178 to 1480 and y 543 to 588 (1080p pixels), the key's glyph left of it; more prompts stack above and below.

use alogs_sanctum::vision::P2;
use std::time::{Duration, Instant};

/// Where the prompts can be, in 1080p pixels of the game's picture: left, top, width, height.
const PART: (f64, f64, f64, f64) = (1160.0, 400.0, 440.0, 320.0);
/// F pressed, the prompt must be gone within this long.
const WITHIN: Duration = Duration::from_secs(5);
/// And the player still within this many metres of where they pressed it.
const STAYED: f64 = 3.0;
/// The pin picked up lies within this many metres of the player.
pub const REACH: f64 = 6.0;

/// The prompts' part of the game's picture (client pixels), its `size` and interface scale given.
pub fn part((w, h): (i32, i32), ui: f64) -> (i32, i32, i32, i32) {
    let _ = h;
    let k = ui;
    let x = (f64::from(w) / 2.0 + (PART.0 - 960.0) * k) as i32;
    (x, (PART.1 * k) as i32, (PART.2 * k) as i32, (PART.3 * k) as i32)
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

/// A pickup under way: F pressed at `at` on what `name` names.
#[derive(Clone, Debug)]
pub struct Pressed {
    pub name: String,
    pub at: P2,
    pub when: Instant,
}

/// The prompts are read only around a press of F: their picture is taken four times a second and kept unread; F
/// pressed, the one from just before is read (what F acted on), and then each new one until the pickup is settled.
/// (Up to 0.5.6 every picture was read, 18 ms of OCR four times a second all the while the minimap showed; what a press
/// comes to is decided by the same pictures.)
#[derive(Default)]
pub struct Pickups {
    /// The names last read, and when their picture was taken.
    pub seen: Option<(Vec<String>, Instant)>,
    /// F pressed (where the player stood, and when), the names it acted on not read yet.
    asked: Option<(P2, Instant)>,
    pressed: Option<Pressed>,
    down: bool,
}

/// The picture F acted on was taken no longer before the press than this.
const FRESH: Duration = Duration::from_millis(900);

impl Pickups {
    /// A picture of the prompts read: its names, and when it was taken.
    pub fn read(&mut self, names: Vec<String>, taken: Instant) {
        if let Some((at, when)) = self.asked
            && taken <= when
        {
            self.asked = None;
            if when.saturating_duration_since(taken) < FRESH
                && let Some(name) = names.first()
            {
                self.pressed = Some(Pressed { name: name.clone(), at, when });
            }
        }
        self.seen = Some((names, taken));
    }

    /// Whether a picture taken at `taken` is to be read: the newest one from before a press of F not yet looked into,
    /// and every one after it while that pickup is open.
    pub fn wants(&self, taken: Instant) -> bool {
        self.asked.is_some_and(|(_, when)| taken <= when) || self.pressed.as_ref().is_some_and(|p| taken > p.when)
    }

    /// One look: whether F is down, where the player is (art pixels) and how many art pixels make a metre. Returns a
    /// pickup once it happened.
    pub fn step(&mut self, f_down: bool, at: Option<P2>, metre: f64, now: Instant) -> Option<Pressed> {
        let pressed = f_down && !self.down;
        self.down = f_down;
        if pressed && self.pressed.is_none() && let Some(at) = at {
            self.asked = Some((at, now));
            return None;
        }
        // no picture from before the press to read: nothing to go by
        if self.asked.is_some_and(|(_, when)| now.saturating_duration_since(when) > FRESH) {
            self.asked = None;
        }
        let p = self.pressed.clone()?;
        if now.saturating_duration_since(p.when) > WITHIN || at.is_some_and(|a| (a.0 - p.at.0).hypot(a.1 - p.at.1) > STAYED * metre) {
            self.pressed = None;
            return None;
        }
        // a picture taken after the press, and the name not in it any more: taken
        let gone = self.seen.as_ref().is_some_and(|(names, t)| *t > p.when && !names.iter().any(|n| n.eq_ignore_ascii_case(&p.name)));
        if gone {
            self.pressed = None;
            return Some(p);
        }
        None
    }
}

/// F is held down now (the game's own key for picking up).
pub fn f_down() -> bool {
    #[cfg(windows)]
    unsafe {
        return windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState(0x46) < 0;
    }
    #[cfg(not(windows))]
    false
}

/// The kind a prompt names: "Dig" is a dig spot; else the kind of that name.
pub fn kind_of(world: &crate::world::World, name: &str) -> Option<usize> {
    let name = if name.eq_ignore_ascii_case("dig") { crate::world::DIG } else { name };
    world.kinds.iter().position(|k| k.name.eq_ignore_ascii_case(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_keyed_prompt_comes_first() {
        assert_eq!(names("Lunar Daisy\nF Threadstar Plant\n"), ["Threadstar Plant", "Lunar Daisy"]);
        assert_eq!(names("F Dig"), ["Dig"]);
        assert_eq!(names("~\n"), Vec::<String>::new());
    }

    /// F on a Threadstar Plant, the prompt gone: picked up. F, and the prompt still there after five seconds: not.
    #[test]
    fn a_pickup_is_f_and_the_prompt_gone() {
        let t0 = Instant::now() + Duration::from_secs(1);
        let ms = |n: u64| t0 + Duration::from_millis(n);
        let before = t0 - Duration::from_millis(120);
        let mut p = Pickups::default();
        // nothing is read while F isn't pressed
        assert!(!p.wants(before));
        assert!(p.step(true, Some((0.0, 0.0)), 1.5, t0).is_none());
        // pressed: the picture from just before it is wanted, read, and names what F acted on
        assert!(p.wants(before) && !p.wants(ms(50)), "not yet one from after the press");
        p.read(vec!["Threadstar Plant".into()], before);
        assert!(p.step(true, Some((0.0, 0.0)), 1.5, ms(100)).is_none(), "held, not pressed again");
        // from then on every picture after the press, until it is settled
        assert!(p.wants(ms(250)) && !p.wants(before));
        p.read(vec!["Threadstar Plant".into()], ms(250));
        assert!(p.step(false, Some((0.0, 0.0)), 1.5, ms(300)).is_none(), "still there");
        p.read(vec![], ms(700));
        let got = p.step(false, Some((1.0, 0.0)), 1.5, ms(720)).expect("picked up");
        assert_eq!(got.name, "Threadstar Plant");
        assert!(!p.wants(ms(950)), "settled: nothing more is read");
        // pressed, but it stays
        let s = |n: u64| t0 + Duration::from_secs(n);
        assert!(p.step(true, Some((0.0, 0.0)), 1.5, s(10)).is_none());
        p.read(vec!["Lunar Daisy".into()], s(10) - Duration::from_millis(200));
        p.read(vec!["Lunar Daisy".into()], s(11));
        assert!(p.step(false, Some((0.0, 0.0)), 1.5, s(11)).is_none());
        assert!(p.step(false, Some((0.0, 0.0)), 1.5, s(16)).is_none(), "too late");
        assert!(!p.wants(s(17)));
        // pressed, then walked off: not a pickup
        assert!(p.step(true, Some((0.0, 0.0)), 1.5, s(20)).is_none());
        p.read(vec!["Lunar Daisy".into()], s(20) - Duration::from_millis(200));
        p.read(vec![], s(21));
        assert!(p.step(false, Some((30.0, 0.0)), 1.5, s(21)).is_none());
        // pressed with no prompt there, or with only an old picture of one: nothing begins
        assert!(p.step(false, Some((0.0, 0.0)), 1.5, s(29)).is_none());
        assert!(p.step(true, Some((0.0, 0.0)), 1.5, s(30)).is_none());
        p.read(vec![], s(30) - Duration::from_millis(100));
        assert!(!p.wants(s(31)));
        assert!(p.step(false, Some((0.0, 0.0)), 1.5, s(39)).is_none());
        assert!(p.step(true, Some((0.0, 0.0)), 1.5, s(40)).is_none());
        p.read(vec!["Lunar Daisy".into()], s(40) - Duration::from_secs(2));
        assert!(!p.wants(s(41)), "the picture was too old to say what F acted on");
        // pressed where the place isn't known: nothing begins, and nothing is read
        assert!(p.step(false, None, 1.5, s(49)).is_none());
        assert!(p.step(true, None, 1.5, s(50)).is_none());
        assert!(!p.wants(s(50) - Duration::from_millis(100)));
    }
}
