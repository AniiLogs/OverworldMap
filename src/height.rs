//! How high the player is: the minimap tells only where, so the height is followed over the game's ground (ground.rs
//! levels: every height one can stand at in a spot, a cave's floors under the ground included). Walking on, the player
//! stays on the level nearest the one they were on; where a spot has one level only, that is it. Out of doors (the
//! world's own map) it is the ground's top; in a cave or a building (a floor's map) only that floor's heights count.
//! A pin then lies above or below the player, or level with them.

use crate::ground::{self, Level};
use crate::world::Region;
use alogs_sanctum::vision::P2;
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};

/// A step further than this (metres) is a jump: what was followed says nothing any more.
const FAR: f64 = 30.0;
/// Up or down more than this between two looks is not one level any more, unless nothing else is there.
const CLIMB: f32 = 6.0;

/// One ask: the map, the place on it, the heights of the floor's area (a cave, a building) when on a floor's map, and
/// a height known from something there (a teleport the player came by).
type Ask = (&'static Region, P2, Option<(f32, f32)>, Option<f32>);

/// The level the player stands on among those at `cell`, from what was followed before.
pub fn choose(levels: &[f32], within: Option<(f32, f32)>, before: Option<f32>, hint: Option<f32>, outdoors: bool) -> Option<f32> {
    if outdoors {
        // the world's own map shows the ground's top: on it, or above it flying
        return levels.first().copied();
    }
    // in a cave or a building: under something, so never the top (the ground over a cave, a lakebed, a roof)
    let covered = if levels.len() > 1 { &levels[1..] } else { levels };
    let here: Vec<f32> = covered.iter().copied().filter(|h| within.is_none_or(|(lo, hi)| (lo - 2.0..=hi + 2.0).contains(h))).collect();
    match (here.as_slice(), before.or(hint)) {
        ([], _) => None,
        ([one], _) => Some(*one),
        (many, Some(b)) => {
            let near = many.iter().copied().min_by(|a, c| (a - b).abs().total_cmp(&(c - b).abs()))?;
            // nothing within a climb: fallen, the highest below
            if (near - b).abs() <= CLIMB { Some(near) } else { many.iter().copied().filter(|h| *h < b).max_by(f32::total_cmp).or(Some(near)) }
        }
        (_, None) => None,
    }
}

/// Follows the player's height on a thread of its own, reading the game's ground there.
pub struct Heights {
    ask: Sender<Ask>,
    got: Receiver<Option<f32>>,
    busy: bool,
    pub now: Option<f32>,
}

impl Heights {
    pub fn new() -> Heights {
        let (ask, asks) = channel::<Ask>();
        let (tell, got) = channel();
        std::thread::spawn(move || {
            crate::follow::below_normal();
            let mut level: Option<(&'static str, Option<Level>)> = None;
            let mut last: Option<(&'static str, (f64, f64), f32)> = None;
            while let Ok(mut a) = asks.recv() {
                // only the newest
                while let Ok(n) = asks.try_recv() {
                    a = n;
                }
                let (region, at, within, hint) = a;
                if level.as_ref().is_none_or(|l| l.0 != region.ground) {
                    level = Some((region.ground, ground::folder(region.ground).map(Level::new)));
                }
                let game = region.to_game(at);
                let before = last.filter(|l| l.0 == region.id && (l.1.0 - game.0).hypot(l.1.1 - game.1) <= FAR).map(|l| l.2);
                let levels: Vec<f32> = level.as_mut().and_then(|l| l.1.as_mut()).and_then(|l| l.at(ground::cell_of(region, at))).map(|g| g.levels().collect()).unwrap_or_default();
                let h = choose(&levels, within, before, hint, within.is_none());
                last = h.map(|h| (region.id, game, h));
                if tell.send(h).is_err() {
                    break;
                }
            }
        });
        Heights { ask, got, busy: false, now: None }
    }

    /// The newest height, and the player's place asked about next. `within`: on a floor's map, its heights.
    pub fn step(&mut self, region: &'static Region, at: Option<P2>, within: Option<(f32, f32)>, hint: Option<f32>) -> Option<f32> {
        match self.got.try_recv() {
            Ok(h) => (self.now, self.busy) = (h, false),
            Err(TryRecvError::Disconnected) => self.busy = false,
            Err(TryRecvError::Empty) => {}
        }
        match at {
            Some(at) if !self.busy => {
                self.busy = self.ask.send((region, at, within, hint)).is_ok();
            }
            None => self.now = None,
            _ => {}
        }
        self.now
    }
}

/// Where a pin lies against the player: more than this many metres up or down is another level.
pub const APART: f32 = 4.0;

#[cfg(test)]
mod tests {
    use super::*;

    /// The column under the player in Blazing Rock Cavern (20 Dec 2026): ground's top at 4.75 m, a slab at -58.55, the
    /// cave's floor at -60.55 and a tunnel below at -77.25.
    #[test]
    fn the_level_followed_is_kept() {
        let here = [4.75, -58.55, -60.55, -77.25];
        let cave = Some((-137.96, 11.69));
        // came in on the cave's floor: stays on it, not on the tunnel below
        assert_eq!(choose(&here, cave, Some(-61.0), None, false), Some(-60.55));
        // came along the tunnel: stays in it
        assert_eq!(choose(&here, cave, Some(-78.0), None, false), Some(-77.25));
        // nothing known yet and more than one level: not said
        assert_eq!(choose(&here, cave, None, None, false), None);
        // by the Sanctum's teleport
        assert_eq!(choose(&here, cave, None, Some(-60.34), false), Some(-60.55));
        // out of doors: the ground's top
        assert_eq!(choose(&here, None, None, None, true), Some(4.75));
        // one level only: that one
        assert_eq!(choose(&[-70.0], cave, None, None, false), Some(-70.0));
        // dropped down a hole: the highest below
        assert_eq!(choose(&[-40.0, -77.0], cave, Some(-60.0), None, false), Some(-77.0));
        // by Magmarex (20 Dec 2026): the lakebed over the cave is not it; the pins near by say the chamber's floor
        assert_eq!(choose(&[10.55, -11.15, -79.45], cave, None, Some(-76.0), false), Some(-79.45));
    }
}
