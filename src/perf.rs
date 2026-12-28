//! How much of the PC the plug-in may use at once: the player's choice (settings.rs `performance`), or by the PC it runs
//! on and how busy that is. It says how many threads a search is split over and how often the plug-in looks; what is
//! found is the same at every level, only sooner or later.

use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Lighter,
    Balanced,
    Faster,
}

/// The settings' words for them; the first is no level of its own.
pub const CHOICES: [&str; 4] = ["auto", "lighter", "balanced", "faster"];

static NOW: AtomicU8 = AtomicU8::new(1);

pub fn level() -> Level {
    match NOW.load(Ordering::Relaxed) { 0 => Level::Lighter, 1 => Level::Balanced, _ => Level::Faster }
}

#[cfg(test)]
pub fn set(l: u8) {
    NOW.store(l, Ordering::Relaxed);
}

fn of<T>(lighter: T, balanced: T, faster: T) -> T {
    match level() { Level::Lighter => lighter, Level::Balanced => balanced, Level::Faster => faster }
}

/// The threads the small windows and the parts of a picture are split over.
pub fn parts() -> usize {
    of(1, 3, 3)
}

/// The threads a search all over one world's art is split over.
pub fn sweep() -> usize {
    of(1, 2, 4)
}

/// The threads the zooms around the last are tried on.
pub fn ladder() -> usize {
    of(2, 4, 6)
}

/// How long a turn of the follower's takes: how often the minimap is looked at.
pub fn turn() -> Duration {
    Duration::from_millis(of(50, 33, 33))
}

/// The full map is followed by its short glances just now (the controller's stick pushes it or the mouse drags it, draw.rs).
static GLANCED: AtomicBool = AtomicBool::new(false);

pub fn followed_by_glances(is: bool) {
    GLANCED.store(is, Ordering::Relaxed);
}

/// From one look at the full map to the next at the least, once it is open and followed. A look is 40 ms of work for all
/// threads together, and one was begun as the last was done, 14 a second, while the game needs the PC most: with sixty
/// glances a second saying where the map is (25 with the mouse, whose own way the pins go), half as many tell its pins and its zoom as
/// well. (By the stick alone at first. A look takes half as long since, so with the mouse there were only more of them.)
pub fn between() -> Duration {
    Duration::from_millis(of(150, 0, 0).max(if GLANCED.load(Ordering::Relaxed) { 130 } else { 0 }))
}

/// How many times as long the short glances at a dragged map wait.
pub fn glances() -> u32 {
    of(2, 1, 1)
}

/// The frames a second of the small map, of those the player chose.
pub fn frames(chosen: u32) -> u32 {
    of(chosen.min(30), chosen, chosen)
}

/// The level that fits a PC of so many processor threads.
pub fn fits(threads: usize) -> Level {
    match threads { 0..=4 => Level::Lighter, 5..=11 => Level::Balanced, _ => Level::Faster }
}

/// The whole PC is at its limit from here (percent), and has room again under this.
const FULL: f64 = 85.0;
const ROOM: f64 = 65.0;
/// So long at its limit before a level is given up, and with room before it is taken back.
const FULL_FOR: Duration = Duration::from_secs(4);
const ROOM_FOR: Duration = Duration::from_secs(20);

/// Follows the setting and, on `auto`, how busy the whole PC is.
pub struct Governor {
    fits: Level,
    /// Levels given up for now, and since when the PC has been at its limit or has had room.
    down: u8,
    since: Option<(bool, Instant)>,
    last: Option<(u64, u64)>,
    asked: Option<Instant>,
}

impl Governor {
    pub fn new() -> Governor {
        Governor { fits: fits(std::thread::available_parallelism().map_or(4, |n| n.get())), down: 0, since: None, last: None, asked: None }
    }

    /// The level for this setting, `busy` percent of the whole PC used just now (None: not known).
    fn says(&mut self, setting: &str, busy: Option<f64>, now: Instant) -> Level {
        let fixed = match setting { "lighter" => Some(Level::Lighter), "balanced" => Some(Level::Balanced), "faster" => Some(Level::Faster), _ => None };
        if let Some(l) = fixed {
            (self.down, self.since) = (0, None);
            return l;
        }
        let full = busy.and_then(|b| if b >= FULL { Some(true) } else if b < ROOM { Some(false) } else { None });
        match full {
            None => self.since = None,
            Some(full) => {
                let since = self.since.filter(|s| s.0 == full).map_or(now, |s| s.1);
                self.since = Some((full, since));
                if full && now.duration_since(since) >= FULL_FOR && self.down < self.fits as u8 {
                    (self.down, self.since) = (self.down + 1, None);
                } else if !full && now.duration_since(since) >= ROOM_FOR && self.down > 0 {
                    (self.down, self.since) = (self.down - 1, None);
                }
            }
        }
        match (self.fits as u8).saturating_sub(self.down) { 0 => Level::Lighter, 1 => Level::Balanced, _ => Level::Faster }
    }

    /// Each turn of the main loop: once a second the level is set anew. The level, where it is another than before.
    pub fn turn(&mut self, setting: &str) -> Option<Level> {
        if self.asked.is_some_and(|t| t.elapsed() < Duration::from_secs(1)) {
            return None;
        }
        self.asked = Some(Instant::now());
        let (idle, all) = pc();
        let busy = self.last.filter(|l| all > l.1).map(|l| 100.0 * (1.0 - idle.saturating_sub(l.0) as f64 / (all - l.1) as f64));
        self.last = Some((idle, all));
        let l = self.says(setting, busy, Instant::now());
        (NOW.swap(l as u8, Ordering::Relaxed) != l as u8).then_some(l)
    }
}

/// The whole PC's processor time so far: idle, and all of it.
fn pc() -> (u64, u64) {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::Foundation::FILETIME;
        let zero = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
        let (mut idle, mut kernel, mut user) = (zero, zero, zero);
        let n = |t: &FILETIME| (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);
        if windows_sys::Win32::System::Threading::GetSystemTimes(&mut idle, &mut kernel, &mut user) != 0 {
            // (Windows counts the idle time as the kernel's too)
            return (n(&idle), n(&kernel) + n(&user));
        }
    }
    (0, 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn automatic_fits_the_pc_and_gives_way_while_it_is_full() {
        assert_eq!([2, 4, 6, 8, 12, 16].map(fits), [Level::Lighter, Level::Lighter, Level::Balanced, Level::Balanced, Level::Faster, Level::Faster]);
        let t = Instant::now();
        let at = |s: u64| t + Duration::from_secs(s);
        let mut g = Governor { fits: Level::Faster, down: 0, since: None, last: None, asked: None };
        assert_eq!(g.says("auto", None, at(0)), Level::Faster);
        // a short peak changes nothing, a long one gives up a level at a time, never under the lightest
        assert_eq!([(1, 99.0), (3, 99.0), (4, 40.0), (5, 99.0), (8, 99.0)].map(|(s, b)| g.says("auto", Some(b), at(s))), [Level::Faster; 5]);
        assert_eq!(g.says("auto", Some(99.0), at(9)), Level::Balanced);
        (10..40).for_each(|s| { g.says("auto", Some(99.0), at(s)); });
        assert_eq!(g.says("auto", Some(99.0), at(40)), Level::Lighter);
        // with room again, back one at a time, and not at once
        assert_eq!(g.says("auto", Some(30.0), at(41)), Level::Lighter);
        assert_eq!(g.says("auto", Some(30.0), at(60)), Level::Lighter);
        assert_eq!(g.says("auto", Some(30.0), at(61)), Level::Balanced);
        // the player's own choice stands whatever the PC does
        assert_eq!(g.says("faster", Some(99.0), at(62)), Level::Faster);
        assert_eq!(g.says("lighter", Some(1.0), at(63)), Level::Lighter);
        assert_eq!(g.says("auto", Some(30.0), at(64)), Level::Faster);
    }
}
