//! Where the player was these last seconds. What the game says of a pickup comes late: the button is pressed between two
//! looks at the minimap, a picture of the prompts is some time old when it has been read, and the loot message of a dig
//! or a chest comes 1.25 s after it was taken. By then a runner is metres on, and in a cluster of corals another is the
//! nearest.

use alogs_sanctum::vision::P2;
use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// The player seen at a place: when, on which map (its id), where on its art, and how high, where that is known.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Step {
    pub when: Instant,
    pub map: &'static str,
    pub at: P2,
    pub height: Option<f32>,
}

/// Kept this long.
const KEPT: Duration = Duration::from_secs(6);
/// A place from so long before or after is where they were, when nothing nearer is known: the minimap covered for a
/// moment, or not read.
const HOLDS: Duration = Duration::from_millis(700);

#[derive(Default, Debug)]
pub struct Trail {
    steps: VecDeque<Step>,
}

impl Trail {
    /// The player seen there. (Only what is newer than the last one: the same picture of the minimap comes again and again
    /// while the game shows nothing new.)
    pub fn keep(&mut self, s: Step) {
        if self.steps.back().is_some_and(|l| s.when <= l.when) {
            return;
        }
        while self.steps.front().is_some_and(|f| s.when.saturating_duration_since(f.when) > KEPT) {
            self.steps.pop_front();
        }
        self.steps.push_back(s);
    }

    /// Where they were seen last.
    pub fn last(&self) -> Option<Step> {
        self.steps.back().copied()
    }

    /// Where they were at `when`: on the way between the two places known around it, else at the one next to it.
    pub fn at(&self, when: Instant) -> Option<Step> {
        let i = self.steps.partition_point(|s| s.when <= when);
        let before = i.checked_sub(1).map(|i| self.steps[i]).filter(|s| when.saturating_duration_since(s.when) <= HOLDS);
        let after = self.steps.get(i).copied().filter(|s| s.when.saturating_duration_since(when) <= HOLDS);
        match (before, after) {
            (Some(a), Some(b)) if a.map == b.map => {
                let k = when.saturating_duration_since(a.when).as_secs_f64() / b.when.saturating_duration_since(a.when).as_secs_f64().max(1e-6);
                Some(Step { when, at: (a.at.0 + (b.at.0 - a.at.0) * k, a.at.1 + (b.at.1 - a.at.1) * k), ..a })
            }
            // (into a cave or out of it between them: the nearer one)
            (Some(a), Some(b)) => Some(if when.saturating_duration_since(a.when) <= b.when.saturating_duration_since(when) { a } else { b }),
            (a, b) => a.or(b),
        }
    }

    /// How far from where they were at `until` they have been at most since `from` (in the art's pixels). None where no
    /// place is known around either time, or they were on two maps.
    pub fn strayed(&self, from: Instant, until: Instant) -> Option<f64> {
        let (a, b) = (self.at(from)?, self.at(until)?);
        let far = |s: &Step| (s.at.0 - b.at.0).hypot(s.at.1 - b.at.1);
        let between = self.steps.iter().filter(|s| (from..=until).contains(&s.when));
        std::iter::once(&a).chain(between).map(|s| (s.map == b.map).then(|| far(s))).try_fold(0.0, |most: f64, d| Some(most.max(d?)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(when: Instant, map: &'static str, x: f64) -> Step {
        Step { when, map, at: (x, 0.0), height: Some(12.0) }
    }

    #[test]
    fn where_the_player_was_a_moment_ago() {
        let t0 = Instant::now();
        let ms = |n: u64| t0 + Duration::from_millis(n);
        let mut t = Trail::default();
        assert!(t.at(t0).is_none() && t.strayed(t0, ms(10)).is_none(), "nothing known yet");
        for (n, x) in [(1000, 0.0), (1033, 1.0), (1066, 2.0), (1600, 10.0)] {
            t.keep(step(ms(n), "world", x));
        }
        // between two looks: on the way between them, also over a moment without the minimap
        assert!((t.at(ms(1050)).unwrap().at.0 - 1.515).abs() < 0.01);
        assert!((t.at(ms(1333)).unwrap().at.0 - 6.0).abs() < 0.01);
        assert_eq!(t.at(ms(1066)).unwrap(), step(ms(1066), "world", 2.0));
        // before the first and after the last: there, as long as that can hold
        assert_eq!((t.at(ms(400)).map(|s| s.at.0), t.at(ms(2200)).map(|s| s.at.0)), (Some(0.0), Some(10.0)));
        assert!(t.at(ms(200)).is_none() && t.at(ms(2400)).is_none());
        // how far they strayed from where they are
        assert_eq!((t.strayed(ms(1000), ms(1066)), t.strayed(ms(1600), ms(1700))), (Some(2.0), Some(0.0)));
        // an older look that comes late is left out, and so is the same one again; and what is long past is let go
        t.keep(step(ms(1200), "world", 99.0));
        (0..100).for_each(|_| t.keep(step(ms(1600), "world", 99.0)));
        assert_eq!((t.at(ms(1600)).unwrap().at.0, t.steps.len()), (10.0, 4));
        t.keep(step(ms(8000), "world", 20.0));
        assert!(t.at(ms(1100)).is_none() && t.steps.len() == 1);
    }

    #[test]
    fn out_of_a_cave_there_is_no_way_between() {
        let t0 = Instant::now();
        let ms = |n: u64| t0 + Duration::from_millis(n);
        let mut t = Trail::default();
        t.keep(step(ms(0), "cave", 400.0));
        t.keep(step(ms(300), "world", 5.0));
        assert_eq!((t.at(ms(100)).unwrap().map, t.at(ms(200)).unwrap().map), ("cave", "world"));
        assert_eq!(t.at(ms(200)).unwrap().at.0, 5.0);
        assert!(t.strayed(ms(100), ms(300)).is_none(), "two maps have no distance");
    }
}
