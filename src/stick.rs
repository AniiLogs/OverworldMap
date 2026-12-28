//! The controller's sticks as they go, while our pins are over the game's full map.
//!
//! The game moves its map with the left stick. No single picture of it says how, so the pins went on at the speed the
//! last views had shown: they came after a map pushed off by the stick a tenth to a fifth of a second late, and ran on
//! past it as long when it was let go, which at 4K is 200 to 350 px (25 Dec 2026). The game's own script has it exactly
//! (`MapCtrl`, build 4238634): each of its frames the map goes 2400 of its interface's 4800 units a second for a stick
//! pushed all the way, less for one pushed less, each way on its own, and stops when it is let go. So the sticks are
//! read here as Windows has them (XInput), and the pins go with them as they go with the mouse (tracker.rs).
//!
//! The right one, up or down, zooms it: from its smallest to its largest in half a second, all the way pushed.
//!
//! They are only read: the game gets everything as ever.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How far a stick is pushed: right and up, -1 to 1.
pub type Pushed = (f64, f64);

/// The sticks from a moment on: when, the left one, the right one.
pub type Held = (Instant, Pushed, Pushed);

/// How often they are read. (The game's engine asks for them 60 times a second.)
const EACH: Duration = Duration::from_millis(4);

/// The engine's dead zone, of the stick's length: nothing under the first, all of it from the second on, evenly between
/// (the game's own input settings: 0.125 and 0.925). The way it points stays.
const DEAD: (f64, f64) = (0.125, 0.925);
/// And the map's own: a way under this is none (`MAP_GAMEPAD_MOVE_DEADZONE`).
const NONE: f64 = 0.15;

/// A stick as the game's engine hands it on.
fn handed(at: Pushed) -> Pushed {
    let long = at.0.hypot(at.1);
    let is = ((long - DEAD.0) / (DEAD.1 - DEAD.0)).clamp(0.0, 1.0);
    if long <= DEAD.0 { (0.0, 0.0) } else { (at.0 * is / long, at.1 * is / long) }
}

/// How much of its full speed the map goes at with the left stick so, each way (right and up).
pub fn pushes(at: Pushed) -> Pushed {
    let is = handed(at);
    let of = |v: f64| if v.abs() > NONE { v } else { 0.0 };
    (of(is.0), of(is.1))
}

/// How much of its full speed the map zooms at with the right stick so: in (up) is positive. Nothing under 0.3 of the way
/// (`GAMEPAD_ZOOM_DEADZONE`), evenly from there on.
pub fn zooms(at: Pushed) -> f64 {
    let up = handed(at).1;
    up.signum() * ((up.abs() - 0.3) / 0.7).clamp(0.0, 1.0)
}

/// The stick is at rest, for the game: what is pushed after that is a push of its own.
pub fn rests(at: Pushed) -> bool {
    at.0.hypot(at.1) <= DEAD.0
}

/// Which of the four controllers are asked for from here on, a second after this was last told: those that are there, and one that is
/// not (Windows takes long to say so). With none there all of them, as at first: one asleep as the map was opened, or that could
/// not be read once, was not asked for again for up to four seconds.
fn asked_again(there: &mut [bool; 4], next: &mut usize) {
    if there.contains(&true) {
        *next = (*next + 1) % 4;
        there[*next] = true;
    } else {
        *there = [true; 4];
    }
}

/// The sticks read while this is there.
pub struct Sticks {
    held: Arc<Mutex<Vec<Held>>>,
    /// They were read once.
    read: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    /// When this began: the moment told with what was pushed then already.
    pub since: Instant,
}

impl Sticks {
    pub fn start() -> Sticks {
        let (held, read, stop) = (Arc::new(Mutex::new(vec![])), Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
        let (h, r, s, since) = (held.clone(), read.clone(), stop.clone(), Instant::now());
        std::thread::spawn(move || {
            let mut first = Some(since);
            let mut there = [true; 4];
            let (mut asked, mut next) = (Instant::now(), 0);
            let mut was = [0i16; 4];
            while !s.load(Ordering::Relaxed) {
                let now = first.take().unwrap_or_else(Instant::now);
                if now.duration_since(asked) >= Duration::from_secs(1) {
                    asked = now;
                    asked_again(&mut there, &mut next);
                }
                // the one with a stick pushed furthest
                let mut is = [0i16; 4];
                for (i, there) in there.iter_mut().enumerate().filter(|t| *t.1) {
                    match crate::pads::sticks(i as u32) {
                        Some(p) if far(&p) >= far(&is) => is = p,
                        Some(_) => {}
                        None => *there = false,
                    }
                }
                if is != was {
                    let of = |v: i16| f64::from(v) / if v < 0 { 32768.0 } else { 32767.0 };
                    let mut all = h.lock().unwrap();
                    // (never more than a few seconds' worth, should nobody take them)
                    if all.len() < 5_000 {
                        all.push((now, (of(is[0]), of(is[1])), (of(is[2]), of(is[3]))));
                        was = is;
                    }
                }
                r.store(true, Ordering::Release);
                std::thread::sleep(if there.contains(&true) { EACH } else { Duration::from_millis(100) });
            }
        });
        Sticks { held, read, stop, since }
    }

    /// What is pushed as this began is known: it is told next (`take`), if anything is. (Not waited for longer than Windows usually
    /// takes to say that there is no controller.)
    pub fn known(&self) -> bool {
        self.read.load(Ordering::Acquire) || self.since.elapsed() > Duration::from_millis(40)
    }

    /// How they went since this was last asked, in order: only what changed.
    pub fn take(&self) -> Vec<Held> {
        std::mem::take(&mut *self.held.lock().unwrap())
    }
}

/// How far the one of its sticks pushed further is.
fn far(p: &[i16; 4]) -> u16 {
    p.iter().map(|v| v.unsigned_abs()).max().unwrap_or(0)
}

impl Drop for Sticks {
    /// (Not waited for: it ends within a tenth of a second, and the pins have the next frame to draw.)
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The dead zones: a stick at rest or hardly touched is nothing, one pushed most of the way is all of it, and one
    /// pushed nearly straight goes straight.
    #[test]
    fn a_stick_as_the_game_takes_it() {
        assert_eq!(pushes((0.0, 0.0)), (0.0, 0.0));
        assert_eq!(pushes((0.1, 0.07)), (0.0, 0.0), "under the engine's dead zone");
        assert_eq!(pushes((0.2, 0.0)), (0.0, 0.0), "0.094 of the way: under the map's own");
        let near = |a: Pushed, b: Pushed| (a.0 - b.0).abs() < 1e-9 && (a.1 - b.1).abs() < 1e-9;
        assert!(near(pushes((0.525, 0.0)), (0.5, 0.0)));
        assert!(near(pushes((0.95, 0.0)), (1.0, 0.0)) && near(pushes((0.0, -1.0)), (0.0, -1.0)));
        assert!(near(pushes((0.99, 0.1)), (0.99 / 0.99f64.hypot(0.1), 0.0)), "a little off straight: straight");
        assert_eq!((zooms((0.0, 0.3)), zooms((1.0, 0.1)), zooms((0.0, 1.0)), zooms((0.0, -1.0))), (0.0, 0.0, 1.0, -1.0));
        assert!((zooms((0.0, 0.645)) - 0.5).abs() < 1e-9, "0.65 as the engine hands it on: half way from 0.3 to 1");
        assert!(near(pushes((0.7, 0.7)), (0.5f64.sqrt(), 0.5f64.sqrt())), "aslant, all the way: {:?}", pushes((0.7, 0.7)));
    }

    /// The controllers asked for: with none there each of them every second; else those there, and each other one every four.
    #[test]
    fn a_controller_that_wakes_up() {
        let (mut there, mut next) = ([false; 4], 0);
        asked_again(&mut there, &mut next);
        assert_eq!(there, [true; 4]);
        let mut asked = [0; 4];
        for _ in 0..8 {
            there = [false, true, false, false];
            asked_again(&mut there, &mut next);
            for (n, there) in asked.iter_mut().zip(there) {
                *n += u32::from(there);
            }
        }
        assert_eq!(asked, [2, 8, 2, 2]);
    }

    /// By hand, with a controller: what is read for `OW_SECONDS` (5): each change, and how often it was read as another.
    #[test]
    #[ignore]
    fn sticks_by_hand() {
        let sticks = Sticks::start();
        std::thread::sleep(Duration::from_secs(std::env::var("OW_SECONDS").ok().and_then(|s| s.parse().ok()).unwrap_or(5)));
        let all = sticks.take();
        for w in all.windows(2) {
            println!("{:5.1} ms later: {:.3?} {:.3?}", w[1].0.duration_since(w[0].0).as_secs_f64() * 1000.0, w[1].1, w[1].2);
        }
        println!("{} changes", all.len());
    }
}
