//! Where the game's full map is now, for the pins over it (draw.rs): from the views read off pictures of it, which
//! are a tenth to a quarter of a second old by the time they are had, and from the mouse, which is not.
//!
//! The game's map goes with the mouse pixel for pixel while a button is held on it (a recording of 150 s of dragging
//! with the mouse's path beside it, 22 Dec 2026), and stops where its own edge would come into the picture (`ends`),
//! until the mouse is back where it was as the map stopped (`Tracker::over`).
//! So the place told last is carried on with the mouse's own way, event by event (mouse.rs), and the views only set
//! right what is left: by how much they can be trusted, which is less the faster the map was going when the picture
//! was taken (a picture's moment is known to a hundredth of a second, and the map goes 20 px and more in that).
//! A map moved by the controller's stick goes as the stick is pushed (`Stick`), and is carried on with it in the same
//! way. One moved by anything else (the keys, a controller Windows does not know) is carried on at the speed its last
//! views showed.
//!
//! Nothing here touches a window or the game: it is all told what happened and asked where the map is, so that it can
//! be tried against a made-up game (the tests).

use crate::fullmap::View;
use std::collections::VecDeque;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How long before a picture was taken the mouse may have been where its map shows it (ms), and which is taken until
/// the views have said: for a look's picture, and for a glance's. They are not the same: the whole picture comes
/// averaged down by the graphics card before it is copied, the middle of it as it is, and a look's showed the map
/// where the mouse had had it 20 ms and more before a glance's taken at the same moment did. Told as one, a look
/// after a glance showed a dragged map standing: "not the map", the pins back 255 px in the middle of a stroke and
/// then off after it at the speed the views seemed to show (the first time the map was dragged by a program with the
/// pins' trace beside it, 22 Dec 2026).
const LAGS: [u64; 16] = [0, 5, 10, 15, 20, 25, 30, 35, 40, 45, 50, 60, 70, 80, 100, 130];
/// (43 and 44 ms on the owner's PC in one run of a program's strokes, 38 and 39 in the next, half of the views
/// within 9 ms of that: each view taken in against the mouse's own path, scratch lags.py, 22 Dec 2026.)
const LAG_AT_FIRST: (u64, u64) = (40, 40);
/// A map moved without the mouse goes on at the speed its last views showed for this long past the last one at most
/// (seconds): let go, it has stopped by the next view.
const GOES_ON: f64 = 0.2;
/// A view that sets the pins right is let in over this long (seconds): six frames of the screen, not one.
const SETTLES: f64 = 0.05;
/// Not so that the pins go back against a stick that is pushed, though: ahead of the map they wait for it, behind it they
/// catch up, this many times as fast as it goes on top of its own way. (The game draws its pointer onto each of its marks
/// that comes near, and the map stands for that long: the pins had gone on by the time a view told, were thrown back to
/// where it stood, and on again once it was seen to go, which it did long before. 26 times in 20 seconds of play, 50 to
/// 200 px each, 27 Dec 2026.)
const CATCHES_UP: f64 = 1.0;
/// With the map seen to stand under a pushed stick they wait this long for it to go on (seconds), and go back to it in so
/// long if it has not. (Nor do they take longer than that to catch up, or to be caught up with, however slowly it goes.)
const WAITS: f64 = 0.3;
const GOES_BACK: f64 = 0.3;
/// Let go, or pushed the other way: in how long at most what is left of any of that is let in (seconds).
const LET_GO_IN: f64 = 0.12;
/// How well a picture's moment is known (seconds): the map's way in that long is how far off its view may be. (A
/// hundredth of a second at first: but the lags of the two kinds of picture as the views told them went up and down
/// by several of those within a run of strokes, and what the views then set right in the middle of a stroke threw the
/// pins about by more than it mended, 20 to 90 px from one frame to the next. At three hundredths a view all but
/// says nothing of a map going as fast as a stroke, and all it can of one that goes slowly or stands.)
const TIMED: f64 = 0.030;
/// How well a view's place is known (px of a 1080p picture): a look's, a glance's.
const PLACED: (f64, f64) = (1.0, 1.5);
/// How much less sure the place gets while the map moves (px² a second, 1080p), at a press (px) and at a release (px,
/// and seconds of the hand's speed): the game takes up a drag a frame after the press, and lets it go a frame before
/// or after the release.
const DRIFTS: f64 = 60.0;
const PRESSED: f64 = 2.0;
const RELEASED: f64 = 2.0;
/// The game takes up a drag once the mouse is this far from where the button went down (px of the screen), at its
/// next frame, and its map goes with the mouse from where the mouse is at that frame: what the mouse went before
/// is not the map's way. 5.00 px at 4K in each of 22 strokes that set off a pixel every 30 ms, whichever way (the
/// screen's middle before and after, lined up by phase correlation); a stroke that set off as a hand does (faster
/// by 20,000 px a second each second) lost 5 to 8 px, and a program's at full speed from its first step, 17 px
/// every 4 ms, lost 17 or 34. (Under it a press let go is a click: the game opens its marker panel.) The pins went
/// with the mouse from the press, and were that far ahead of the map all through a stroke: 10 to 35 px in a
/// program's. 22 Dec 2026.
const TAKEN_UP: f64 = 5.0;
/// A frame of the game, which draws some 120 a second. It takes the mouse's place once a frame: the frame that takes
/// a drag up comes within this long of the mouse crossing `TAKEN_UP`, and the last one before the button is let go
/// was within this long before that. Which moment of it is not known, so the map is taken to begin (and to end)
/// where the mouse was in the middle of all the moments it may have been (`Drag::about`), and to be unsure by as
/// much as those lie apart: next to nothing for a hand that sets off or stops as hands do, 10 px and more for a
/// program's stroke at full speed from its first step to its last.
const FRAME: Duration = Duration::from_micros(8400);
/// How far off a speed told from views may be, as a share of it: a map moved by the stick speeds up and slows down as
/// it likes.
const GUESSED: f64 = 0.3;
/// A view this far from where the map is taken to be (px, 1080p; and seconds of the map's speed on top) is the view:
/// not a matter of timing.
const FAR: (f64, f64) = (100.0, 0.1);
/// The map is at its end when a view has it within this of it (px, 1080p).
const AT_END: f64 = 6.0;
/// A glance at a map that stands moves the pins only when it is this far off (px, 1080p).
const STANDS: f64 = 4.0;
/// A notch of the wheel over the game's map makes it this many times as large (or as small), about the ground under
/// the pointer, in under a tenth of a second: 1.086 to 1.090 in 12 turns of one to three notches, the ground under the
/// pointer within 3 px of where it was while that in the picture's middle went 62 to 156 px (the wheel turned by a
/// program with the pointer off the middle, 22 Dec 2026). The map is never shown smaller or larger than `Zooms` (how
/// many picture pixels an art pixel, at 1080p: 0.888 and 3.2 at 4K in every recording), and fifteen notches take it
/// from the one to the other: 1.08922 each. (Told by key points of the screen itself: 3.1998, fourteen notches out
/// 0.967, one more 0.888 and no further; one notch in from there 0.967 again, four more 1.361. At 1.0887 the wheel's
/// own count was 0.7% off after fourteen, 27 px at a 4K picture's edge.)
pub const IDYLL: Zooms = Zooms { notch: 1.08922, least: 0.444, most: 1.6 };

/// How the wheel zooms one of the game's maps (`Region::wheel_zooms`): Astra's goes further with each notch than Idyll's. With
/// Idyll's taken for it the pins stopped short there, and went the rest of the way, up to 900 px, half a second later.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Zooms {
    pub notch: f64,
    pub least: f64,
    pub most: f64,
}

impl Default for Zooms {
    fn default() -> Zooms {
        IDYLL
    }
}
/// How long the game takes over a notch: a picture of the map before that is of the zoom on its way (at 160 ms it is
/// within six parts in ten thousand of where it goes; at 110, as this was, half a percent off, and the pins set by such a
/// picture went 4 to 7 px a moment later).
const NOTCH_TAKES: Duration = Duration::from_millis(160);
/// How the game's map goes to the zoom the wheel sent it to: what is left of the way grows less by the same share in
/// each time, to 0.757 of it in 8.3 ms, in and out alike, and the next notch goes on from where it is (each frame of
/// the screen read over 14 notches, shake.rs `how_the_game_zooms`, 23 Dec 2026). It is seen to begin 25 ms after the
/// wheel, 4 more than the mouse is behind on a dragged map (draw.rs `PANE_AHEAD` and a frame).
const GLIDES: f64 = 0.030;
const GLIDES_AFTER: f64 = 0.004;
/// Two zooms within this of each other are one zoom told twice (six parts in a thousand: 13 px at a 4K picture's
/// corner). A glance tells the zoom that nearly; the look after it, exactly.
const ONE_ZOOM: f64 = 0.006;

/// The map did not take up a drag: twice in a row (at least `TWICE` apart) a picture shows it where it was as the drag
/// began, though the mouse had gone this far on by then (px, 1080p). The game leaves its map alone when the button
/// went down on something of its own, and not all of that is known here: the strip of what is new at the upper left
/// and the empty one below it, a mark of a quest at the picture's edge that goes with the map. The pins went on with
/// the mouse 330 to 450 px for as long as the button was held (each tried by a program on the owner's game, 23 Dec
/// 2026). Seen to move after all by `MOVES`, the map is with the mouse again.
const LEFT_BEHIND: f64 = 12.0;
const TWICE: Duration = Duration::from_millis(22);
const MOVES: f64 = 10.0;
/// The mouse this much further on than the map (px, 1080p) says it in one picture: more than a stroke goes in the
/// one or two frames the game may miss.
const FAR_BEHIND: f64 = 36.0;

/// The mouse while the game's map is dragged with it. From the moment a button goes down on the map the pins go with
/// the mouse; a button held while the map stands (told from two views) moves nothing more until it is let go.
#[derive(Default)]
pub struct Drag {
    /// When, where the cursor was, and whether the map was being dragged.
    trail: VecDeque<(Instant, Option<(f64, f64)>, bool)>,
    /// A button is down, and went down on the map (not on the game's own buttons, where a look leaves out).
    down: bool,
    on_map: bool,
    /// Held and moved while the map stood: not the map dragged. Until the button is let go.
    not_the_map: bool,
    /// When the button was last let go.
    released: Option<Instant>,
    /// Where the button went down, when the mouse was first `TAKEN_UP` from there, and whether the game's map goes
    /// with it yet (from a frame after that); and how unsure where that began is (px², `FRAME`).
    pressed: Option<(f64, f64)>,
    crossed: Option<Instant>,
    taken_up: bool,
    doubt: f64,
    /// What the looks' views have told of the map against the mouse, and what the glances' have.
    kinds: [Kind; 2],
}

/// The views of one kind (looks, or glances), each against the one before it of that kind.
#[derive(Default)]
struct Kind {
    last: Option<(View, Instant)>,
    /// How far each of `LAGS` has put the mouse's way from the map's, of late, and from how many pairs of views
    /// that could tell them apart: the least is how long before a picture's time the mouse was where its map shows
    /// it (the game draws a frame or two after the hand, and the screen is copied after that).
    off: [f64; LAGS.len()],
    pairs: u32,
    /// Which of `LAGS` is taken now: changed only for one clearly better.
    lag: Option<usize>,
    /// Pairs in a row in which the hand went far and the map all but stood.
    stood: u8,
}

impl Drag {
    pub fn seen(&mut self, now: Instant, at: Option<(i32, i32)>, down: bool, on_interface: bool) {
        // (never before the last: what the mouse did comes from a thread of its own, a moment apart)
        let now = self.trail.back().map_or(now, |l| now.max(l.0));
        let at = at.map(|p| (f64::from(p.0), f64::from(p.1)));
        if down && !self.down {
            (self.on_map, self.not_the_map) = (at.is_some() && !on_interface, false);
            (self.pressed, self.crossed, self.taken_up) = (at, None, false);
            self.kinds.iter_mut().for_each(|k| k.stood = 0);
        }
        if !down && self.down {
            self.released = Some(now);
        }
        self.down = down;
        if self.dragging() && self.crossed.is_none()
            && let (Some(p), Some(q)) = (self.pressed, at)
            && (q.0 - p.0).hypot(q.1 - p.1) >= TAKEN_UP
        {
            self.crossed = Some(now);
        }
        // a frame after the mouse crossed: the map's way with it begins where the mouse was in the middle of that
        // frame's moments
        if self.dragging() && !self.taken_up
            && let Some(crossed) = self.crossed.filter(|c| now >= *c + FRAME)
            && let Some((began, doubt)) = self.about(crossed, crossed + FRAME)
        {
            self.trail.push_back((crossed + FRAME, Some(began), true));
            (self.taken_up, self.doubt) = (true, doubt);
        }
        self.trail.push_back((now, at, self.dragging() && self.taken_up));
        while self.trail.front().is_some_and(|t| now.duration_since(t.0) > Duration::from_secs(3)) {
            self.trail.pop_front();
        }
    }

    /// The map is being dragged with the mouse now (or about to be: a button is down on it).
    pub fn dragging(&self) -> bool {
        self.down && self.on_map && !self.not_the_map
    }

    /// Where the mouse was between two moments, in the middle of all of them (each place for as long as the mouse
    /// was there), and how far apart those places lie (the mean square of their distance from that middle, px²).
    fn about(&self, from: Instant, to: Instant) -> Option<((f64, f64), f64)> {
        let (mut sum, mut squares, mut time) = ((0.0, 0.0), 0.0, 0.0);
        for (i, e) in self.trail.iter().enumerate() {
            let Some(p) = e.1 else { continue };
            // (there until the next thing told; the last, until now)
            let (t0, t1) = (e.0.max(from), self.trail.get(i + 1).map_or(to, |n| n.0.min(to)));
            if t1 > t0 {
                let dt = t1.duration_since(t0).as_secs_f64();
                (sum, squares, time) = ((sum.0 + p.0 * dt, sum.1 + p.1 * dt), squares + (p.0 * p.0 + p.1 * p.1) * dt, time + dt);
            }
        }
        (time > 0.0).then(|| {
            let middle = (sum.0 / time, sum.1 / time);
            (middle, (squares / time - middle.0 * middle.0 - middle.1 * middle.1).max(0.0))
        })
    }

    /// The mouse's steps while it dragged the map, between two moments (px each), in order; and of each whether a
    /// drag begins with it.
    fn steps(&self, from: Instant, to: Instant) -> impl Iterator<Item = ((f64, f64), bool)> + '_ {
        self.trail.iter().zip(self.trail.iter().skip(1)).enumerate().filter_map(move |(i, (a, b))| {
            let (Some(p), Some(q), true, true) = (a.1, b.1, a.2, b.2) else { return None };
            let step = (q.0 - p.0, q.1 - p.1);
            let begins = a.0 >= from && i > 0 && !self.trail[i - 1].2;
            let whole = b.0.duration_since(a.0).as_secs_f64();
            // (two at one moment: all of it, when that moment is within)
            if whole <= 0.0 {
                return (a.0 >= from && b.0 <= to).then_some((step, begins));
            }
            let (t0, t1) = (a.0.max(from), b.0.min(to));
            (t1 > t0).then(|| {
                let share = t1.duration_since(t0).as_secs_f64() / whole;
                ((step.0 * share, step.1 * share), begins)
            })
        })
    }

    /// The mouse's way while it dragged the map, between two moments (px).
    pub fn way(&self, from: Instant, to: Instant) -> (f64, f64) {
        self.steps(from, to).fold((0.0, 0.0), |sum, (s, _)| (sum.0 + s.0, sum.1 + s.1))
    }

    /// How fast the mouse was dragging the map about a moment that is only known to a hundredth of a second or two
    /// (px a second): from 30 ms before it to 10 after.
    fn speed_about(&self, at: Instant) -> f64 {
        let way = self.way(at.checked_sub(Duration::from_millis(30)).unwrap_or(at), at + Duration::from_millis(10));
        way.0.hypot(way.1) / 0.04
    }

    /// How long before a picture's time the mouse was where its map shows it: a look's picture (`exact`), a glance's.
    pub fn lag(&self, exact: bool) -> Duration {
        let kind = &self.kinds[usize::from(!exact)];
        match kind.lag.filter(|_| kind.pairs >= 12) {
            Some(lag) => Duration::from_millis(LAGS[lag]),
            None => Duration::from_millis(if exact { LAG_AT_FIRST.0 } else { LAG_AT_FIRST.1 }),
        }
    }

    /// The mouse's moment a picture taken at `taken` shows the map of.
    pub fn moment(&self, taken: Instant, exact: bool) -> Instant {
        taken.checked_sub(self.lag(exact)).unwrap_or(taken)
    }

    /// A view read from the picture taken at `taken`: against the one before it of its kind, how the map went with
    /// the mouse. The hand's way between the two (px) when, twice in a row, it was long and the map all but stood,
    /// whichever lag: something else may be held (the game's own menu, a window over it), unless the map could not
    /// go (`Tracker::view`). `at_end`: the map was held at its end, and says nothing of how far pictures lag.
    fn view(&mut self, view: View, taken: Instant, exact: bool, at_end: bool) -> Option<(f64, f64)> {
        let k = usize::from(!exact);
        let mut stood = None;
        if let Some((had, when)) = self.kinds[k].last.filter(|l| (l.0.by / view.by - 1.0).abs() < 1e-6 && taken > l.1) {
            let went = ((had.at.0 - view.at.0) / view.by, (had.at.1 - view.at.1) / view.by);
            let back = |t: Instant, ms: u64| t.checked_sub(Duration::from_millis(ms)).unwrap_or(t);
            let hands: Vec<(f64, f64)> = LAGS.iter().map(|ms| self.way(back(when, *ms), back(taken, *ms))).collect();
            let far = hands.iter().map(|h| h.0.hypot(h.1)).fold(0.0, f64::max);
            if far >= 8.0 {
                let kind = &mut self.kinds[k];
                // Only a pair across which the hand sped up or slowed down tells the lags apart (at a steady speed
                // the hand's way is the same whichever lag): the others say nothing of them. Taken in all the same,
                // they wore what the telling ones had said away, and the lag taken went from 0 to 80 ms and back
                // within one run of strokes.
                // (A picture's own lag is 10 ms more or less from one to the next, which at a stroke's speed is 25 px
                // of the map's way: so only pairs the lags make 40 px and more of a difference to, many of them, and
                // another lag taken only when it is a fifth better.)
                let apart = hands.iter().map(|h| (h.0 - hands[0].0).hypot(h.1 - hands[0].1)).fold(0.0, f64::max);
                if apart >= 40.0 && !at_end {
                    for (off, hand) in kind.off.iter_mut().zip(&hands) {
                        *off = 0.97 * *off + (went.0 - hand.0).hypot(went.1 - hand.1);
                    }
                    kind.pairs += 1;
                    let best = (0..LAGS.len()).min_by(|a, b| kind.off[*a].total_cmp(&kind.off[*b])).unwrap_or(0);
                    let at_first = LAGS.iter().position(|l| *l == if exact { LAG_AT_FIRST.0 } else { LAG_AT_FIRST.1 }).unwrap_or(0);
                    if kind.off[best] < 0.8 * kind.off[kind.lag.unwrap_or(at_first)] {
                        kind.lag = Some(best);
                    }
                }
                let stands = far >= 60.0 && went.0.hypot(went.1) < 0.2 * far && hands.iter().all(|h| h.0.hypot(h.1) >= 0.5 * far);
                kind.stood = if stands { kind.stood.saturating_add(1) } else { 0 };
                if kind.stood >= 2 {
                    stood = hands.iter().copied().max_by(|a, b| a.0.hypot(a.1).total_cmp(&b.0.hypot(b.1)));
                }
            }
        }
        self.kinds[k].last = Some((view, taken));
        stood
    }

    /// The button was let go at `when`: the map stays where the game's last frame before that had the mouse, which
    /// was within a frame before `when` less `lost`. Its way ends where the mouse was in the middle of that frame's
    /// moments, and what the mouse went after is not its own. How unsure that end is (px²).
    fn let_go(&mut self, when: Instant, lost: Duration) -> f64 {
        let to = when.checked_sub(lost).unwrap_or(when);
        let from = to.checked_sub(FRAME).unwrap_or(to);
        let Some((ended, doubt)) = self.about(from, to) else { return 0.0 };
        // (only of a drag that was under way by then)
        let after = self.trail.iter().position(|t| t.0 > from).unwrap_or(self.trail.len());
        if after == 0 || !self.trail[after - 1].2 {
            return 0.0;
        }
        self.trail.iter_mut().skip(after).for_each(|t| t.2 = false);
        self.trail.insert(after, (from, Some(ended), true));
        doubt
    }

    /// The mouse's way a second, each way, while it dragged the map over the 30 ms before a moment (px a second).
    fn speed_each_way(&self, at: Instant) -> (f64, f64) {
        let way = self.way(at.checked_sub(Duration::from_millis(30)).unwrap_or(at), at);
        (way.0 / 0.03, way.1 / 0.03)
    }

    /// The game may not have taken up the drag that has just begun: a button is down and the mouse has not gone on for
    /// long. Worth glancing at as fast as glances come.
    fn begins(&self, now: Instant) -> bool {
        self.down && self.on_map && self.crossed.is_none_or(|c| now.saturating_duration_since(c) < Duration::from_millis(250))
    }

    /// What is held is not the map: nothing more goes with the mouse until the button is let go.
    fn not_the_map(&mut self) {
        self.not_the_map = true;
        self.trail.iter_mut().rev().take_while(|t| t.2).for_each(|t| t.2 = false);
    }
}

/// How fast the game's map goes with the left stick pushed all the way (px a second of a 1080p picture): its script has
/// 2400 of its interface's units a second, 4800 of which are the picture's width (`MapCtrl`, build 4238634). At 4K 1920
/// px: pins gone on at the speed the last views had shown came after a map set off 200 to 350 px late, and ran on past
/// one that had stopped by as much, at every push (25 Dec 2026).
const STICK: f64 = 960.0;
/// The game's own pointer goes this fast with it (px a second of the screen, `m_CursorSpeed` of its map's panel), when
/// the map does not: a map at its end stays there and the pointer goes on, to the picture's edge at most, and the
/// other way it comes back to the middle first.
const POINTER: f64 = 1000.0;
/// The game's map is this long on its way in (it grows to its size in half a second): whether it takes a push made meanwhile is not
/// known, so it has to be seen. Taken to go with one it did not, the pins ran off by 250 px and came back; the other way round they are
/// 140 px behind, and catch up.
const COMES_UP: Duration = Duration::from_millis(600);
/// A push begun no longer ago than this as the game's line of buttons is read to say that the stick moves the map again was made on the
/// map: the line is read every 100 to 130 ms, in pictures some 30 ms old.
const JUST_BACK: Duration = Duration::from_millis(200);
/// The pins that come up while a stick is pushed are kept off for no longer than this until two views have said whether the map goes
/// with it.
const ASKS: Duration = Duration::from_millis(250);
/// And views so far apart (seconds) say so.
const ASKED_OVER: f64 = 0.045;
/// Such a stick is taken to have been pushed for this long already.
const HELD_FOR: Duration = Duration::from_millis(300);
/// And one that pushes nothing for so long was let go, though it lies a little off the middle, as a worn one does: on its way from one
/// side to the other a stick is through there in a few hundredths of a second.
const RESTED: Duration = Duration::from_millis(60);

/// The stick is known here this long before the game has it: its engine asks for the controllers 60 times a second.
const STICK_LATE: Duration = Duration::from_millis(8);
/// How unsure that is (seconds): the map's way in it is how far off a push or a stop may be.
const STICK_ASKED: f64 = 0.005;
/// A pair of views tells whether the map goes with the stick from this much of its way on (px, 1080p).
const TELLS: f64 = 8.0;
/// How far off the time between two pictures of a kind may be (seconds: half of the views are within 9 ms of their
/// moment, `LAG_AT_FIRST`), and the way between two views of a map that stands (px, 1080p): a map seen twice at one
/// place stands, unless the second picture is late by all of the time between them.
const BETWEEN: f64 = 0.019;
const UNEVEN: f64 = 0.013;
const ONE_PLACE: f64 = 2.5;
/// Glances can be much more even than that, and are told by themselves (`Even`): the least the time between two of them is
/// ever taken to be off by, how many times as much as they have been, how much of that one glance's own moment is, and how
/// quickly it is learnt. They had the map to a pixel where a recording of the screen beside them had it at their own moment (3,553
/// of them in 29 s of the owner's pushes, 28 Dec 2026), and taken to be as uneven as looks the pins ran on for 110 to 170 ms
/// past a map the glances showed standing.
const EVEN_LEAST: f64 = 0.010;
const EVEN_TIMES: f64 = 1.0;
const TIMED_OF: f64 = 0.4;
const EVEN_LEARNS: f64 = 0.03;
/// The map stands though the stick is pushed when the views have it so this surely (a logarithm: some 400 to 1): two
/// pairs of glances in a row, or one of looks. Each view more is 90 px the pins go on past it at 4K; and a map that
/// went on, taken to stand, has the pins leap back and on again by twice that.
/// (Tried from 3 to 10 with pictures as uneven as in play and more: under 5 the pins stopped now and then on a map that
/// went on.)
const SURE: f64 = 6.0;
/// (And by glances as even as can be: a slow frame of the game's is as long as the time between two, so not by one pair alone.)
const SURE_GLANCES: f64 = 4.0;

/// The game draws its pointer, which is in the picture's middle, onto each of its own marks that comes within this of it (px
/// of a 1080p picture: `MAP_GAMEPAD_SNAP_RADIUS` of its script, 36 of a 4K one's), and its map stands under the pushed stick
/// from that frame on. For so long (seconds) nothing takes it on again; after that the stick's next change does.
/// (A recording of 32 s of the owner's own pushes beside the pins, 27 Dec 2026: 33 of 34 stands, one a second, began as one of
/// the marks the game draws itself came that near, and lasted 157 ms in the middle, 142 to 183 for eight in ten. The views told
/// of one 140 ms after it began: the pins had gone on by 185 px in the middle and up to 290 by then, waited there, and the map
/// went on as they came back: that was all of their jumping.)
const SNAPS: f64 = 18.0;
const SNAPPED: f64 = 0.145;
/// Gone on from a mark, no mark stops it again within this of that one (the same recording: others came within 5, 22, 14 and 23
/// px of the middle when that was 38, 57, 49 and 72 px of the 4K picture from it, and did not; at 81 and 109 they did. A day later
/// one 28 px off did not at 87, and one 9 px off at 80 not either, but a frame later at 99. A little late costs nothing: a stand
/// foreseen where none comes holds the pins back by a tenth of a second.)
const SNAPS_AGAIN: f64 = 46.0;
/// The map's way is walked in steps of this long to find such marks on it, and one stops it at the second step in a row within
/// its reach: the game sees where its map is only once a frame.
const STEP: Duration = Duration::from_millis(4);
/// A view this much further from a mark than it reaches (px, 1080p) is of a map that does not stand at it.
const BESIDE: f64 = 4.0;
/// When such a stand began and ended is foreseen to about this; and the shortest there was.
const HALTS_ABOUT: Duration = Duration::from_millis(30);
const HALTS_LEAST: Duration = Duration::from_millis(100);
/// Still standing when it was to have gone on, it goes so long after the view that says so.
const HALTS_YET: Duration = Duration::from_millis(8);
/// How well the end of a stand is foreseen (seconds).
const HALTS_END: f64 = 0.015;
/// Still where it stood when the stick would have taken it this far on (px, 1080p) since its first change that was to: then
/// it does not go with the stick, a panel of the game's over the map has that. (34 recorded stands went on 86 px of the 4K
/// picture after that at most; without this the pins swung by 190 px three times a second for as long as it was pushed.)
const HELD: f64 = 100.0;

/// The map standing at one of the game's own marks though the stick is pushed (`Tracker::foresee`).
#[derive(Clone)]
struct Halt {
    from: Instant,
    /// From when on the stick's next change takes it on, and when that was.
    may: Instant,
    to: Option<Instant>,
    /// The marks within reach there, or all but (art px), the nearest first; and since when the map was far enough from that one
    /// for another to stop it (`SNAPS_AGAIN`).
    marks: Vec<(f64, f64)>,
    left: Option<Instant>,
    /// Where the views had the picture's middle while it stood (art px), when last; and how much later (or sooner, seconds) it
    /// must have come to there than was foreseen, until that is taken in: once the place is sure to be where it stands, not one
    /// on its last step to there.
    place: Option<((f64, f64), Instant)>,
    late: Option<f64>,
    moved: bool,
    /// Which of `Came::marks` it counts as, until it does.
    counts: Option<usize>,
    /// At no mark known: seen to stand there (`stands_unforeseen`).
    unknown: bool,
}

/// What a view says of the stands at the game's marks: nothing new, that one is another than was foreseen, or that the map
/// does not go with the stick at all.
#[derive(Clone, Copy, PartialEq)]
enum Halts {
    AsForeseen,
    Changed,
    Held,
}

/// The marks within so much of a place, the nearest first.
fn near(marks: &[(f64, f64)], at: (f64, f64), within: f64) -> Vec<(f64, f64)> {
    let far = |m: &(f64, f64)| (m.0 - at.0).hypot(m.1 - at.1);
    let mut near: Vec<_> = marks.iter().copied().filter(|m| far(m) <= within).collect();
    near.sort_by(|a, b| far(a).total_cmp(&far(b)));
    near
}

impl Halt {
    fn new(from: Instant, marks: Vec<(f64, f64)>) -> Halt {
        Halt { from, may: from + Duration::from_secs_f64(SNAPPED), to: None, marks, left: None, place: None, late: None, moved: false, counts: Some(0), unknown: false }
    }

    fn at(&self, when: Instant) -> bool {
        self.from <= when && self.to.is_none_or(|t| when < t)
    }

    /// It is sure to stand where the views have it, and was seen there at a moment: since when, by how much further or less far
    /// that is than was foreseen. Whether that was not taken in yet.
    fn settled(&mut self, seen: Instant) -> bool {
        let Some(late) = self.late.take() else { return false };
        let by = Duration::from_secs_f64(late.abs());
        self.from = if late < 0.0 { self.from.checked_sub(by).unwrap_or(self.from) } else { self.from + by }.min(seen);
        self.may = self.from + Duration::from_secs_f64(SNAPPED);
        true
    }
}

/// What a view set right, while it is let in: how far the pins were from there (art px, across and down), since when they
/// go there, and in how long (seconds).
#[derive(Clone, Copy)]
struct Settle {
    off: [f64; 2],
    from: [Instant; 2],
    over: [f64; 2],
}

impl Settle {
    fn new(off: (f64, f64), now: Instant) -> Settle {
        Settle { off: [off.0, off.1], from: [now; 2], over: [SETTLES; 2] }
    }

    fn left(&self, now: Instant) -> (f64, f64) {
        let of = |way: usize| self.off[way] * (1.0 - now.saturating_duration_since(self.from[way]).as_secs_f64() / self.over[way]).max(0.0);
        (of(0), of(1))
    }

    /// Let go that way, or pushed the other way: nothing is waited for any longer, and what is left goes soon.
    fn let_go(&mut self, way: usize, when: Instant) {
        let done = |t: Instant| t.saturating_duration_since(self.from[way]).as_secs_f64() / self.over[way];
        let left = (1.0 - done(when)).clamp(0.0, 1.0);
        (self.off[way], self.from[way], self.over[way]) = (self.off[way] * left, when, (self.over[way] * left).clamp(0.01, LET_GO_IN));
    }
}

/// The controller's left stick, and how the game's map goes with it: at a speed as it is pushed, each way on its own,
/// from the game's next frame until it is let go. Not always, though: at the map's end the game's own pointer goes on
/// in its place (`Tracker::on_past`); near a mark that pointer is drawn onto it, and the map stands until that is done;
/// with a panel open the stick is the panel's. So the views say whether the map goes with it, each way.
#[derive(Default)]
struct Stick {
    /// When, and how fast the map goes by it from then on (px a second of the picture, each way, as the mouse would
    /// have to go to take it there).
    trail: VecDeque<(Instant, (f64, f64))>,
    /// When it was last pushed from its rest, however long ago.
    began: Option<Instant>,
    /// Since when the map goes with it (true) or stands, across and down: as the views have it. None: it goes.
    goes: [VecDeque<(Instant, bool)>; 2],
    /// Pushed already as the pins came up (`Tracker::held`), and not at rest since: the map may go with nothing of it.
    before: bool,
    /// When the game's map came up, as far as that is known (`COMES_UP`).
    up: Option<Instant>,
    /// The game says itself that it moves something else now (`Tracker::steers`); it has said so since it last said that it moves
    /// the map; and the map went with a push all the same: then that is not believed until it says the map again.
    elsewhere: bool,
    other: bool,
    doubt: bool,
    /// Pushed that way so that the map may not have taken it, for one of these three reasons.
    young: [bool; 2],
    /// The map was seen to go with it since it was last pushed that way; and how surely the last views have it standing
    /// (`SURE`).
    went: [bool; 2],
    /// The same since the map was last taken to stand where no mark is known (`stands_unforeseen`): one that does not go on
    /// from there has another reason to (a panel of the game's has the stick, or it is at an end not told of).
    gone: [bool; 2],
    stood: [f64; 2],
    /// Which way the last view had the map from where the pins had it, if it was further off than pictures are uneven.
    lost: (f64, f64),
    /// Since when the pins wait for a map that stands though it is pushed (`WAITS`), across and down.
    waits: [Option<Instant>; 2],
    /// The map's stands at the game's marks, foreseen and seen (`Tracker::foresee`), the oldest first.
    halts: VecDeque<Halt>,
    /// The marks it is seen to go by just now, though they are within reach.
    by: Vec<(f64, f64)>,
    /// The last view of each kind (looks, glances) while it was pushed, and how far past its end the map was in it
    /// (`Tracker::over`).
    last: [Option<(View, Instant, (f64, f64))>; 2],
    /// Since when the map was last moved by the stick, not by the mouse.
    since: Option<Instant>,
    /// How fast the map goes by it, and how old it is in its pictures, by the views.
    pace: Pace,
    /// How even the moments of the glances are, by the way between them.
    even: Even,
    /// What came of it since the map was opened, for the log.
    came: Came,
}

/// How far off the time between two glances has been (seconds, squared), told from how far the map went between them against
/// the stick's way, while it went with it: as much as two looks' until they have told.
struct Even(f64);

impl Default for Even {
    fn default() -> Even {
        Even(BETWEEN * BETWEEN)
    }
}

impl Even {
    /// Another two: so much further or less far than the stick's way between them, in seconds of it.
    fn told(&mut self, off: f64) {
        self.0 += (off * off - self.0) * EVEN_LEARNS;
    }

    /// How far off the time between two of them may be (`BETWEEN`).
    fn between(&self) -> f64 {
        (self.0.sqrt() * EVEN_TIMES).clamp(EVEN_LEAST, BETWEEN)
    }

    /// The moment of one (`UNEVEN`).
    fn one(&self) -> f64 {
        UNEVEN * self.between() / BETWEEN
    }

    /// How well its moment is known for setting the map right by it (`TIMED`).
    fn timed(&self) -> f64 {
        TIMED_OF * self.one() + (TIMED - TIMED_OF * UNEVEN) * (self.between() - EVEN_LEAST) / (BETWEEN - EVEN_LEAST)
    }

    /// How surely they have to have the map standing (`SURE`).
    fn sure(&self) -> f64 {
        SURE_GLANCES + (SURE - SURE_GLANCES) * (self.between() - EVEN_LEAST) / (BETWEEN - EVEN_LEAST)
    }
}

/// How many times as fast as the game's script says the map goes with the stick, and how much later than thought it is in
/// a look's picture and in a glance's (seconds: `Drag::lag` is told by the mouse alone): both told from how far the map went
/// between views up to six tenths of a second apart, against how the stick was pushed. (The speed was the script's until the views
/// had it an eighth off, and theirs from there on: a map 0.87 times as fast had the pins run ahead and be pulled back at
/// each view, and leap whenever it went over that eighth and back. 27 Dec 2026.)
struct Pace {
    /// The three, and how unsure they are of each other (their covariances).
    is: [f64; 3],
    unsure: [[f64; 3]; 3],
    /// Which way the last view that did not fit was off: the map gone further (1) or less far (-1).
    odd: f64,
    /// The views of the last while the stick was used: where the picture's middle was on the art, how large, the moment
    /// it was thought to be of before any of this, and which kind.
    seen: VecDeque<((f64, f64), f64, Instant, usize)>,
}

/// How far off the script's speed may be (a share of it) and a picture's age (seconds) before a view has told; how much
/// less sure each gets at each view, for a game that slows down; the least and the most the one is ever believed to be, and
/// how far off the other.
const PACE_AT_FIRST: (f64, f64) = (0.12, 0.01);
const PACE_DRIFTS: (f64, f64) = (0.0007, 0.00007);
const PACE_IS: (f64, f64) = (0.3, 1.4);
const PACE_AGE: f64 = 0.035;
/// Views that do not fit the speed, one after the other and off the same way, make it this many times as unsure each (its
/// square), up to so much: one is a picture of another moment or a map that stood at a mark, a few are a map that goes at
/// another speed. (Held on to for good, a speed once told had the pins 15 to 45 px off in the middle when it changed.)
const PACE_ODD: (f64, f64) = (4.0, 0.3);
/// Views this far apart tell it (seconds).
const PACE_OVER: (f64, f64) = (0.12, 0.6);
/// What they tell is taken once it is about this many times as far off as they may be wrong by (`Pace::off`).
const PACE_CLEAR: f64 = 2.0;
/// What the three are taken to be until then: the script's speed, and pictures so much younger than `LAG_AT_FIRST` (seconds: 6 to 22
/// ms in 18 uses of the map by the owner, another each time, 27 to 30 Dec 2026).
const PACE_FIRST: [f64; 3] = [1.0, 0.013, 0.013];
/// So long after the screen's frame it shows the map in is a picture taken (seconds): 3 to 5 ms in the mean of five recordings of the
/// screen, and with 6 the pins were nearest to the map when the owner's pushes were played again (30 Dec 2026).
const SHOWN: f64 = 0.006;

impl Default for Pace {
    fn default() -> Pace {
        let (fast, age) = (PACE_AT_FIRST.0.powi(2), PACE_AT_FIRST.1.powi(2));
        Pace { is: PACE_FIRST, unsure: [[fast, 0.0, 0.0], [0.0, age, 0.0], [0.0, 0.0, age]], odd: 0.0, seen: VecDeque::new() }
    }
}

impl Pace {
    /// The map went `went` px between two views, the later and the earlier of a kind each, when by the script it would have
    /// gone `due`, at `speeds` px a second about each; `placed`: how far off a view's place may be (px). Which way it is off,
    /// if that is too far to fit (as `odd`): not taken in then.
    fn told(&mut self, went: f64, due: f64, speeds: (f64, f64), kinds: (usize, usize), placed: f64) -> Option<f64> {
        let [fast, ..] = self.is;
        let mut by = [due, 0.0, 0.0];
        for (kind, speed) in [(kinds.0, speeds.0), (kinds.1, -speeds.1)] {
            by[0] += speed * self.is[1 + kind];
            by[1 + kind] += speed * fast;
        }
        let off = went - fast * by[0];
        let with: [f64; 3] = std::array::from_fn(|i| (0..3).map(|k| self.unsure[i][k] * by[k]).sum());
        let noise = (UNEVEN * speeds.0).powi(2) + (UNEVEN * speeds.1).powi(2) + 2.0 * placed * placed;
        let all = noise + (0..3).map(|i| by[i] * with[i]).sum::<f64>();
        // (a map that stood for some of the time, at a mark: that is not its speed)
        if off * off > 4.0 * all {
            return Some((off * by[0]).signum());
        }
        for i in 0..3 {
            self.is[i] += with[i] / all * off;
            for k in 0..3 {
                self.unsure[i][k] -= with[i] * with[k] / all;
            }
        }
        self.is[0] = self.is[0].clamp(PACE_IS.0, PACE_IS.1);
        for age in &mut self.is[1..] {
            *age = age.clamp(-PACE_AGE, PACE_AGE);
        }
        for (i, drifts) in [PACE_DRIFTS.0, PACE_DRIFTS.1, PACE_DRIFTS.1].into_iter().enumerate() {
            self.unsure[i][i] += drifts * drifts;
        }
        None
    }

    /// A view did not fit, off this way (`told`). Said again and again it is the map's speed: that seems to be the less the
    /// more frames a second the game draws.
    fn doubted(&mut self, odd: f64) {
        if std::mem::replace(&mut self.odd, odd) == odd {
            self.unsure[0][0] = (PACE_ODD.0 * self.unsure[0][0]).min(PACE_ODD.1.powi(2));
            // (and the views from before it tell nothing more)
            self.seen.clear();
        }
    }

    /// How far off one of the three is taken to be: all of what the views say once that is clearly more than they may be
    /// wrong by, next to nothing of it before, and never from the one to the other at once.
    fn off(&self, i: usize) -> f64 {
        let off = self.is[i] - PACE_FIRST[i];
        let clear = off * off / (off * off + PACE_CLEAR.powi(2) * self.unsure[i][i]);
        (if i == 0 { 0.0 } else { PACE_FIRST[i] }) + if off == 0.0 { 0.0 } else { off * clear }
    }

    /// The moment a view of a kind (looks, glances) shows the map of, by when it was thought to be of.
    fn moment(&self, thought: Instant, kind: usize) -> Instant {
        let off = self.off(1 + kind);
        let by = Duration::from_secs_f64(off.abs());
        if off < 0.0 { thought.checked_sub(by).unwrap_or(thought) } else { thought + by }
    }
}

/// How well the pins went with the stick, for the plug-in's log (numbers only).
#[derive(Default)]
struct Came {
    /// Pushes, and how often the map was seen to stand though pushed, and to go again.
    pushes: u32,
    stood: u32,
    again: u32,
    /// By each view while the map went by it: how far the pins were from the map (px, 1080p), and how much later than
    /// thought its picture had the map (ms), when it went fast enough to tell.
    off: Vec<f64>,
    late: Vec<f64>,
    /// How long it was seen to stand though pushed, until it went again (ms).
    stands: Vec<f64>,
    /// Its stands at the game's marks (`foresee`): those foreseen that a view bore out, those that none did, and those that
    /// were only seen as it stood.
    marks: [u32; 3],
    /// By the first look after each zoom by the right stick: how much larger the map was than thought (parts in a
    /// hundred); and up to which zoom that was told.
    zooms: Vec<f64>,
    told: Option<Instant>,
}

impl Came {
    /// The middle one, and the one that one in twenty is above.
    fn of(all: &mut [f64]) -> (f64, f64) {
        all.sort_by(f64::total_cmp);
        let at = |share: f64| all.get(((all.len() as f64 * share) as usize).min(all.len().saturating_sub(1))).copied().unwrap_or(0.0);
        (at(0.5), at(0.95))
    }
}

impl Stick {
    /// How fast the map goes by it now, each way, if it goes with it.
    fn now(&self) -> (f64, f64) {
        self.trail.back().map_or((0.0, 0.0), |l| l.1)
    }

    fn goes_now(&self, way: usize) -> bool {
        self.goes[way].back().is_none_or(|g| g.1)
    }

    /// Since when it has been pushed that way without a break.
    fn push_began(&self, way: usize) -> Option<Instant> {
        self.trail.iter().rev().take_while(|l| [l.1.0, l.1.1][way] != 0.0).last().map(|l| l.0)
    }

    /// The map goes with it, whatever the game's line of buttons was read to say.
    fn goes_all_the_same(&mut self) {
        if std::mem::take(&mut self.elsewhere) {
            self.doubt = true;
        }
    }

    /// It is pushed otherwise from `when` on.
    fn pushed(&mut self, when: Instant, v: (f64, f64)) {
        let was = self.now();
        let when = self.trail.back().map_or(when, |l| when.max(l.0));
        for (way, (was, is)) in [(was.0, v.0), (was.1, v.1)].into_iter().enumerate() {
            if was == 0.0 && is != 0.0 {
                self.came.pushes += 1;
                (self.went[way], self.gone[way], self.stood[way]) = (false, false, 0.0);
                self.young[way] = self.elsewhere || self.before || self.up.is_some_and(|u| when.saturating_duration_since(u) < COMES_UP);
                if self.young[way] && self.goes_now(way) {
                    self.goes[way].push_back((when, false));
                }
            } else if was != 0.0 && is == 0.0 && (self.went[way] || self.young[way]) && !self.goes_now(way) {
                // (it went with this push and then stood: it goes with the next one, and so it does with the first one made on the
                // map. One it never went with is another's, a panel's of the game: the next is waited for)
                self.goes[way].push_back((when, true));
            }
        }
        if was == (0.0, 0.0) {
            self.began = Some(when);
        }
        self.trail.push_back((when, v));
        while self.trail.len() > 1 && when.saturating_duration_since(self.trail[1].0) > Duration::from_secs(3) {
            self.trail.pop_front();
        }
        for goes in &mut self.goes {
            while goes.len() > 1 && when.saturating_duration_since(goes[1].0) > Duration::from_secs(3) {
                goes.pop_front();
            }
        }
    }

    /// The time between two moments less what of it the map stood at the game's marks (seconds).
    fn between(&self, from: Instant, to: Instant) -> f64 {
        let secs = |a: Instant, b: Instant| b.saturating_duration_since(a).as_secs_f64();
        (secs(from, to) - self.halts.iter().map(|h| secs(h.from.max(from), h.to.map_or(to, |t| t.min(to)))).sum::<f64>()).max(0.0)
    }

    /// How far the stick would have taken the map since the change of it that was to end a stand (px), had it gone with it.
    fn past(&self, h: &Halt, now: Instant) -> f64 {
        let may = h.from + Duration::from_secs_f64(SNAPPED);
        let Some(first) = self.trail.iter().position(|l| l.0 >= may && l.1 != (0.0, 0.0)) else { return 0.0 };
        let way = (first..self.trail.len()).fold((0.0, 0.0), |sum, i| {
            let (from, v) = self.trail[i];
            let long = self.trail.get(i + 1).map_or(now, |n| n.0.min(now)).saturating_duration_since(from).as_secs_f64();
            (sum.0 + v.0 * long, sum.1 + v.1 * long)
        });
        way.0.hypot(way.1) * self.times()
    }

    /// Since when the game has moved the map by it at a moment, without a break: since it was pushed, or since the map went on from
    /// where it last stood at a mark. None: it does not then.
    fn moves_since(&self, at: Instant) -> Option<Instant> {
        let last = self.trail.iter().rposition(|l| l.0 <= at)?;
        let first = (0..=last).rev().take_while(|i| self.trail[*i].1 != (0.0, 0.0)).last()?;
        // (the trail is no longer than three seconds)
        let pushed = self.began.filter(|b| first == 0 && *b < self.trail[0].0).unwrap_or(self.trail[first].0);
        let on = self.halts.iter().filter_map(|h| h.to).filter(|t| *t <= at).max();
        (!self.halts.iter().any(|h| h.at(at))).then(|| on.map_or(pushed, |t| t.max(pushed)))
    }

    /// A stand at a mark is over with its first change from when it may be (`foresee` has it so while the zoom stands).
    fn goes_on(&mut self, until: Instant) {
        if let Some(h) = self.halts.back_mut().filter(|h| h.to.is_none()) {
            h.to = self.trail.iter().find(|l| l.0 >= h.may && l.1 != (0.0, 0.0)).map(|l| l.0).filter(|t| *t <= until);
        }
    }

    /// How it was pushed at a moment.
    fn was(&self, at: Instant) -> (f64, f64) {
        self.trail.iter().rev().find(|l| l.0 <= at).map_or((0.0, 0.0), |l| l.1)
    }

    /// Whether it stood at one at some time between two moments.
    fn halted(&self, from: Instant, to: Instant) -> bool {
        self.halts.iter().any(|h| h.from < to && h.to.is_none_or(|t| t > from))
    }

    /// For how long the map went with it between two moments (seconds), across or down.
    fn long(&self, way: usize, from: Instant, to: Instant) -> f64 {
        let goes = &self.goes[way];
        let secs = |a: Instant, b: Instant| self.between(a, b);
        let Some(first) = goes.front() else { return secs(from, to) };
        let before = if first.1 { 0.0 } else { secs(from, first.0.min(to)) };
        before + goes.iter().enumerate().filter(|g| g.1.1).map(|(i, g)| secs(g.0.max(from), goes.get(i + 1).map_or(to, |n| n.0.min(to)))).sum::<f64>()
    }

    /// How many times as fast the map goes by it as the game's script says, by the views.
    fn times(&self) -> f64 {
        1.0 + self.pace.off(0)
    }

    /// Its way between two moments by the script alone (px), and the map standing for some of it, each way.
    fn by_script(&self, from: Instant, to: Instant) -> [(f64, bool); 2] {
        let (all, went, times, halted) = (self.way(from, to, true), self.way(from, to, false), self.times(), self.halted(from, to));
        [(all.0 / times, halted || all.0 != went.0), (all.1 / times, halted || all.1 != went.1)]
    }

    /// A view of the map while it goes by the stick alone, and not at its end: `thought` is the moment it was taken to be
    /// of before the stick's own views had a say.
    fn paced(&mut self, middle: (f64, f64), by: f64, thought: Instant, kind: usize, ui: f64) {
        let ago = |t: Instant| thought.saturating_duration_since(t).as_secs_f64();
        self.pace.seen.retain(|s| ago(s.2) <= PACE_OVER.1);
        if let Some(&(had, was, when, before)) = self.pace.seen.iter().find(|s| ago(s.2) >= PACE_OVER.0 && (s.1 / by - 1.0).abs() < 1e-6) {
            let went = [(had.0 - middle.0) / was, (had.1 - middle.1) / was];
            let about = Duration::from_millis(8);
            let speed = |at: Instant| self.by_script(at.checked_sub(about).unwrap_or(at), at + about).map(|w| w.0 / (2.0 * about.as_secs_f64()));
            let (due, now, then) = (self.by_script(when, thought), speed(thought), speed(when));
            let mut odd = None;
            for way in 0..2 {
                if !due[way].1 && due[way].0.abs() >= 3.0 * TELLS * ui {
                    odd = self.pace.told(went[way], due[way].0, (now[way], then[way]), (kind, before), PLACED.1 * ui).or(odd);
                }
            }
            // (once a view, however many ways it went)
            if let Some(odd) = odd {
                self.pace.doubted(odd);
            }
        }
        self.pace.seen.push_back((middle, by, thought, kind));
    }

    /// The map's steps by it between two moments (px, as the mouse's), in order; `all`: as if the map went with it always.
    fn steps(&self, from: Instant, to: Instant, all: bool) -> impl Iterator<Item = (f64, f64)> + '_ {
        let times = self.times();
        let first = self.trail.partition_point(|t| t.0 <= from).saturating_sub(1);
        (first..self.trail.len()).filter_map(move |i| {
            let (t, v) = self.trail[i];
            let (t0, t1) = (t.max(from), self.trail.get(i + 1).map_or(to, |n| n.0.min(to)));
            let long = |way: usize| if all { self.between(t0, t1) } else { self.long(way, t0, t1) };
            (v != (0.0, 0.0) && t1 > t0).then(|| (times * v.0 * long(0), times * v.1 * long(1)))
        })
    }

    /// Its way between two moments (px).
    fn way(&self, from: Instant, to: Instant, all: bool) -> (f64, f64) {
        self.steps(from, to, all).fold((0.0, 0.0), |sum, s| (sum.0 + s.0, sum.1 + s.1))
    }

    /// How fast the map goes by it about a moment known to a hundredth of a second (px a second): the most of it.
    fn speed_about(&self, at: Instant) -> f64 {
        let each = Duration::from_millis(6);
        (0..4).map(|n| { let from = (at + n * each).checked_sub(2 * each).unwrap_or(at); let w = self.way(from, from + each, false); w.0.hypot(w.1) / each.as_secs_f64() }).fold(0.0, f64::max)
    }

    /// Pushed at some moment from `since` on, whether the map goes with it or not.
    fn pushed_since(&self, since: Instant) -> bool {
        self.trail.iter().enumerate().rev().take_while(|(i, _)| self.trail.get(i + 1).is_none_or(|n| n.0 > since)).any(|(_, t)| t.1 != (0.0, 0.0))
    }

    /// The map goes with it now.
    fn moves(&self) -> bool {
        let v = self.now();
        v.0 != 0.0 && self.goes_now(0) || v.1 != 0.0 && self.goes_now(1)
    }
}

/// The right stick, pushed all the way, takes the map from its smallest to its largest in this long (seconds,
/// `GAMEPAD_ZOOM_FULL_RANGE_SECONDS`), evenly by its logarithm; the map comes after it as it does after the wheel
/// (`GLIDES`, `ZOOM_FOLLOW_TIME_CONSTANT`), and stops where it is when the stick is let go.
const TURNS: f64 = 0.5;
/// So long after a push every look has the map at another zoom, however uneven the pictures' moments are, and should the
/// game itself stand still for a moment as it begins (at half of this, one that stood for 150 ms had the pins back at the
/// old zoom for a tenth of a second).
const ZOOMS_BY: Duration = Duration::from_millis(200);

/// The controller's right stick, which zooms the game's map about its pointer: the zoom is known at every moment, as with
/// the wheel, not only when the next look has it.
#[derive(Default)]
struct Turn {
    /// When, and how fast it zooms from then on (a share of the most, in positive).
    trail: VecDeque<(Instant, f64)>,
    /// Up to when the map has been taken along with it.
    to: Option<Instant>,
    /// While it is pushed: how large the map is on its way to be, and is (logarithms of picture pixels an art pixel).
    on: Option<(f64, f64)>,
    /// Since when it is pushed and the zoom the map had then, until a look has it at another; and whether one had it at
    /// that still: this push is not the map's (`Tracker::zooms_not`).
    began: Option<(Instant, f64, bool)>,
    /// Where the game's pointer was off the picture's middle as this last zoomed the map (px), and when: it stays there
    /// until the left stick is pushed.
    about: Option<((f64, f64), Instant)>,
    /// When it was last pushed, and whether it was let go since.
    since: Option<Instant>,
    rests: bool,
    /// Where the pins had the map at each moment while it zoomed it, a quarter of a second of it (`Tracker::seen_zoomed`); of when the
    /// last view of the map was that said something of that; and where the views had its middle (art px), since when just there, and as large as when.
    path: VecDeque<(Instant, View)>,
    seen: Option<Instant>,
    stood: Option<((f64, f64), Instant, f64)>,
    /// Where the first of those views had the middle, when, and at which zoom.
    first: Option<((f64, f64), Instant, f64)>,
}

impl Turn {
    /// That zoom is over, or no longer where the map is on its way to: nothing of its way is of use.
    fn done(&mut self) {
        self.path.clear();
        (self.seen, self.stood, self.first) = (None, None, None);
    }
}

/// So much of the way the map went while it was zoomed is kept: a look is told a tenth of a second and more after its picture.
const ZOOMED: Duration = Duration::from_millis(300);
/// While it is zoomed the map stands though the left stick is pushed when two views at least this far apart have its middle at one
/// place, and it should have gone this far between them (px, 1080p); and the zoom went on: else they are of one picture of a game
/// that took longer over the next. (One of the owner's zooms had three glances and a look of one picture; 28 Dec 2026.)
const STANDS_ZOOMED: (Duration, f64) = (Duration::from_millis(15), 14.0);

type Parts = ((i32, i32), [(f64, f64, f64, f64); 2]);

/// Where the map is now (see the top of this file).
#[derive(Default)]
pub struct Tracker {
    drag: Drag,
    /// The controller's left stick, and the right one.
    stick: Stick,
    /// It was pushed as the pins came up then, by this view, and no later one has said yet whether the map goes with it.
    asks: Option<(Instant, View, Instant)>,
    turn: Turn,
    /// Where on the art the game's map shows marks of its own: at each the map stands for a moment (`SNAPS`). And those of
    /// them it was seen to go by all the same, at this zoom.
    marks: Arc<Vec<(f64, f64)>>,
    passed: (f64, Vec<(f64, f64)>),
    /// Where the map was as the drag under way began, and when; and since when pictures have shown it there still
    /// though the mouse has gone on (`LEFT_BEHIND`).
    began: Option<(View, Instant)>,
    /// Where on the screen a button may take hold of something else than the map: the game's picture's corner, and
    /// the parts of it (fullmap.rs `held_fast`). A drag begun there is not the map's until the map is seen to go.
    pub held_fast: Option<Parts>,
    behind: Option<Instant>,
    /// The view told last, and the mouse's moment it is of: the view now is that, gone on with the mouse.
    told: Option<(View, Instant)>,
    /// How far past the map's end the drag had taken the mouse at that moment (px of the picture, each way). The game
    /// has its map where the mouse is from where the drag began, and holds that at the end: turned back, the mouse
    /// goes all it went past the end before the map comes away from it. The pins came away at once, were up to 570 px
    /// from the map, and leapt back at the next look, again and again in each fast drag against an end (the owner's
    /// own drags, 1,298 views of them: 17 px off for one in ten told this way, 224 px told the other; 23 Dec 2026).
    over: (f64, f64),
    /// How unsure that place is (px², of the game's picture).
    unsure: f64,
    /// The views taken in over the last half second, each with the moment it shows the map of (its picture's time
    /// less how far that kind of picture lags); and how fast the map was going by them (art pixels a second) when no
    /// mouse was dragging it: it goes on at that speed until the next view says otherwise.
    seen: VecDeque<(View, Instant)>,
    going: Option<(f64, f64)>,
    /// A speed the last view showed, not gone on at yet: one view apart from the rest is not a map that moves.
    may_go: bool,
    /// What the last view set right (art px), and when: let in over `SETTLES`, not at once.
    settle: Option<Settle>,
    /// When the map was last seen to move, when its zoom was last seen to change, and when the wheel last turned.
    stirred: Option<Instant>,
    zoomed: Option<Instant>,
    /// When the right stick was last seen to zoom it (`Turn`).
    turned: Option<Instant>,
    wheeled: Option<Instant>,
    zooms: Zooms,
    /// On its way to the zoom the wheel sent it to: from which view, since when.
    glide: Option<(View, Instant)>,
    /// The game's picture's size (px), how many times a 1080p picture's it is, where the game's map ends on the art
    /// (left, top, right, bottom; world.rs `map_ends`), and whether a view has shown the picture past those ends
    /// (then they are not what we think, and nothing is held at them).
    size: (f64, f64),
    ui: f64,
    ends: Option<(f64, f64, f64, f64)>,
    past: bool,
    past_once: bool,
    /// How long before the button is let go the game's map takes its last step with the mouse (seconds, less
    /// `LOST_AT_FIRST`: nothing when none has been told yet). The game takes the mouse's place once a frame of its
    /// own, and a button let go while the hand still moves leaves the map where that frame had it: the pins, gone
    /// on with the mouse to the very moment, were 24 px past the map in the middle of a program's strokes and 50 to
    /// 80 px at times, until a view set them right a fifth of a second later (22 Dec 2026). So the mouse's way is
    /// cut that long before the button is let go, and how long is told from what the first view after each stroke
    /// sets right along the way the hand was going.
    lost: f64,
    /// The stroke just let go, until a view of the map standing has told how far past it the pins were: when, and
    /// how fast the hand was going (px a second, each way).
    let_go: Option<(Instant, (f64, f64))>,
    /// The wheel turned and the map is on its way to another zoom until then: a view of it before that says nothing.
    zooms_until: Option<Instant>,
    /// The last looks' views: each with the moment it shows the map of and when it was had (`doubted`).
    looks: VecDeque<(View, Instant, Instant)>,
    /// The moment the zoom had was told of (by a view that told another, or the wheel); and the zoom a look has just
    /// put right, with when: a glance already on its way still has it (`rezoom`).
    zoom_of: Option<Instant>,
    zoom_was: Option<(f64, Instant)>,
}

/// How long before the button is let go the game's last frame may have been at the latest, until the views have
/// told (seconds; and a frame before that at the earliest, `FRAME`): the map stopped 0 to 8.7 ms of the hand's way
/// short, 5 in the middle, in 16 strokes let go at 1500 px a second after setting off so slowly that what the press
/// lost was known (`TAKEN_UP`).
const LOST_AT_FIRST: f64 = 0.001;
/// A picture whose moment is this long after the button was let go is of the map standing: a frame of the game and
/// a little for what a picture's moment may be off by.
const STOPPED: Duration = Duration::from_millis(12);
/// A place told this long ago is brought on with the mouse's way to three quarters of it ago (`Tracker::mouse`).
const KEPT: Duration = Duration::from_millis(2000);

impl Tracker {
    /// Which of the game's maps it is: how the wheel zooms it.
    pub fn zooms(&mut self, zooms: Zooms) {
        self.zooms = zooms;
    }

    /// The game's picture and its map's ends, as they are now.
    pub fn of(&mut self, size: (usize, usize), ui: f64, ends: Option<(f64, f64, f64, f64)>) {
        if self.ends != ends {
            self.past = false;
        }
        (self.size, self.ui, self.ends) = ((size.0 as f64, size.1 as f64), ui.max(0.1), ends);
    }

    /// The pins are off the map: what was told of it is forgotten (the mouse's own way is kept).
    pub fn forget(&mut self) {
        (self.told, self.going, self.settle, self.stirred, self.zoomed, self.may_go, self.let_go, self.zooms_until) = (None, None, None, None, None, false, None, None);
        self.over = (0.0, 0.0);
        self.seen.clear();
        self.looks.clear();
        (self.zoom_of, self.zoom_was, self.began, self.behind) = (None, None, None, None);
        // (with a panel of the game's open over it the map may go on past its end, 50 px of Astra's: for that once)
        (self.past, self.past_once) = (false, false);
        self.unsure = 0.0;
        // (nor what the sticks did, and the map with them: they are read anew when it is up again, and only what is no
        // longer at rest is told then. One pushed as the map was closed would go on for good)
        self.turned = None;
        self.asks = None;
        self.turn = Turn::default();
        self.stick = Stick { pace: Pace { seen: VecDeque::new(), ..std::mem::take(&mut self.stick.pace) }, even: std::mem::take(&mut self.stick.even), came: std::mem::take(&mut self.stick.came), ..Stick::default() };
        self.passed = (0.0, vec![]);
    }

    /// Where on the art the game's map shows marks of its own at this zoom.
    pub fn marks(&mut self, marks: &Arc<Vec<(f64, f64)>>) {
        if !Arc::ptr_eq(&self.marks, marks) {
            self.marks = marks.clone();
        }
    }

    /// The two sticks as they were when the pins came up. A player on the way holds one already as the map is opened, and the map stands all
    /// the same: the pins came up with it 560 px to one side, and were a fifth of a second on the way back; and the next push, the first
    /// one on the map, was not believed either: they set off 0.18 s after the map, up to 270 px behind (28 Dec 2026). One who pushes it
    /// as soon as the map is open has the map going already. Which of the two it is two views say, a few hundredths of a second later:
    /// the pins are kept off until then (`asks`), and are in their places from the first on. And the map does not go with a stick it
    /// did not go with, whichever way it is pushed, until it was at rest, nor is zoomed by the right one until that was let go, or a
    /// look has it at another zoom.
    pub fn held(&mut self, when: Instant, left: (f64, f64), right: (f64, f64)) {
        if crate::stick::zooms(right) != 0.0 {
            self.turn.began = self.told.map(|t| (when, t.0.by, true));
        }
        // (one that does not come quite back to the middle, as a worn one, pushes nothing: the first real push is as good as any other)
        self.stick.before = crate::stick::pushes(left) != (0.0, 0.0);
        if crate::stick::pushes(left) != (0.0, 0.0) {
            self.stick(when.checked_sub(HELD_FOR).unwrap_or(when), left);
            self.asks = self.told.map(|t| (when, t.0, t.1));
        }
    }

    /// The pins came up with a stick pushed, and whether the map goes with it is not seen yet.
    pub fn asks(&self, now: Instant) -> bool {
        self.asks.is_some_and(|a| now.saturating_duration_since(a.0) < ASKS)
    }

    /// Whether it does, by how far the map went from the view the pins came up by to this one: as far as the stick took it until then,
    /// or not. (Two glances a fiftieth of a second apart did not tell: how old a picture is differs by as much. Nor did how the stick
    /// is pushed now: let go or turned a moment ago, the map had still gone with it, and the pins came up 100 to 300 px off.)
    fn answered(&mut self, v: View, moment: Instant, now: Instant) -> Option<bool> {
        let (since, had, when) = self.asks?;
        if now.saturating_duration_since(since) >= ASKS {
            self.asks = None;
            return None;
        }
        // (let go a while before: this view has where the map stands, whether it went or not)
        if self.stick.now() == (0.0, 0.0) && self.stick.trail.back().is_some_and(|l| moment >= l.0 + HALTS_ABOUT) {
            return Some(false);
        }
        let (long, way) = (moment.saturating_duration_since(when).as_secs_f64(), self.stick.way(when, moment, true));
        let due = way.0.hypot(way.1);
        if (had.by / v.by - 1.0).abs() > ONE_ZOOM || long < ASKED_OVER || due < 2.0 * TELLS * self.ui {
            return None;
        }
        let middle = (self.size.0 / 2.0, self.size.1 / 2.0);
        let (a, b) = (had.to_art(middle), v.to_art(middle));
        Some(((a.0 - b.0) * way.0 + (a.1 - b.1) * way.1) / v.by > 0.35 * due * due)
    }

    /// Whether the left stick moves the map, by the line of buttons at its foot (filter.rs `steers`): with a controller one goes
    /// through the game's filters and other rows with the same stick, and the map stands. The first push there took the pins along
    /// until two views had the map standing, a fifth of a second and a hundred pixels later, and the first one back on the map was
    /// waited for (30 Dec 2026: "they move with the movement of the cursor").
    pub fn steers(&mut self, map: Option<bool>, now: Instant) {
        let stick = &mut self.stick;
        stick.doubt &= map != Some(true);
        stick.other |= map == Some(false);
        stick.elsewhere = map == Some(false) && !stick.doubt;
        if map != Some(true) || !std::mem::take(&mut stick.other) {
            return;
        }
        for way in 0..2 {
            // back on the map: at rest it goes with the next push, and with one just made it has gone from that push's start (the line
            // is read every tenth of a second or so). One held for longer may be the panel's still: the views tell.
            let since = stick.push_began(way);
            if stick.goes_now(way) || since.is_some_and(|s| now.saturating_duration_since(s) > JUST_BACK) {
                continue;
            }
            let Some(since) = since.or(stick.trail.back().map(|l| l.0)) else { continue };
            while stick.goes[way].back().is_some_and(|g| !g.1 && g.0 >= since) {
                stick.goes[way].pop_back();
            }
            if !stick.goes_now(way) {
                stick.goes[way].push_back((since, true));
            }
        }
    }

    /// The game's map came up then.
    pub fn opened(&mut self, when: Instant) {
        self.stick.up = Some(when);
    }

    /// The controller's left stick from `when` on: how far it is pushed, right and up (-1 to 1, stick.rs).
    pub fn stick(&mut self, when: Instant, at: (f64, f64)) {
        let ui = self.ui.max(0.1);
        let of = crate::stick::pushes(at);
        // (the picture goes over the map the way it points: the map the other way, as the mouse takes it)
        let v = (-of.0 * STICK * ui, of.1 * STICK * ui);
        let was = self.stick.now();
        let rests = crate::stick::rests(at);
        if v == was {
            self.stick.before &= !rests;
            return;
        }
        let when = when + STICK_LATE;
        // (a worn one never came to rest: each first push after an opening on the way was taken for one the map may not go with, and the
        // pins set off 140 to 390 px behind it)
        self.stick.before &= !(was == (0.0, 0.0) && self.stick.trail.back().is_some_and(|l| when >= l.0 + RESTED));
        if was == (0.0, 0.0) {
            self.stick.since = self.stick.since.or(Some(when));
        }
        self.unsure += (STICK_ASKED * (v.0 - was.0).hypot(v.1 - was.1)).powi(2);
        // (let go, or pushed the other way: the pins do not wait for it any longer)
        for (way, same_way) in [was.0 * v.0 > 0.0, was.1 * v.1 > 0.0].into_iter().enumerate() {
            if !same_way {
                self.stick.waits[way] = None;
                if let Some(settle) = &mut self.settle {
                    settle.let_go(way, when);
                }
            }
        }
        self.stick.pushed(when, v);
        self.stick.before &= !rests;
    }

    /// The controller's right stick from `when` on.
    pub fn turn(&mut self, when: Instant, at: (f64, f64)) {
        let (speed, when) = (crate::stick::zooms(at), when + STICK_LATE);
        if speed != self.turn.trail.back().map_or(0.0, |t| t.1) {
            let when = self.turn.trail.back().map_or(when, |t| when.max(t.0));
            self.turn.trail.push_back((when, speed));
        }
    }

    /// The map gone on with the sticks up to a moment (the one it is asked for at next): zoomed by the right one, and where
    /// the left one takes it, the stands at the game's marks foreseen.
    pub fn turned(&mut self, to: Instant) {
        self.zoomed_by_stick(to);
        self.foresee(to);
    }

    /// How the map will stand at the game's own marks (`SNAPS`), from the view told last up to a moment: it is walked on by
    /// the stick a step at a time. What was foreseen to begin after that view is forgotten, and foreseen anew.
    fn foresee(&mut self, to: Instant) {
        let Some((mut v, mut t)) = self.told else { return };
        let halts = &mut self.stick.halts;
        while halts.back().is_some_and(|h| h.from > t) {
            halts.pop_back();
        }
        while halts.len() > 1 && halts[1].from + Duration::from_secs(3) < t {
            halts.pop_front();
        }
        let by_stick = !(self.marks.is_empty() && halts.is_empty()) && self.stick.since.is_some() && !self.drag.dragging() && self.over == (0.0, 0.0);
        if let Some(h) = halts.back_mut() {
            h.left = h.left.filter(|l| *l <= t);
            h.to = h.to.filter(|e| *e <= t).or((!by_stick).then_some(t));
        }
        if !by_stick || !self.stick.pushed_since(t) {
            return;
        }
        let ui = self.ui.max(0.1);
        let (reach, middle) = (SNAPS * ui * v.by, (self.size.0 / 2.0, self.size.1 / 2.0));
        let far = |a: (f64, f64), b: (f64, f64)| (a.0 - b.0).hypot(a.1 - b.1);
        // (a drag let go since: that way counts too)
        let dragged = self.drag.way(t, to) != (0.0, 0.0);
        let (from, most) = (v.to_art(middle), reach + PACE_IS.1 * STICK * ui * v.by * 1.5 * to.saturating_duration_since(t).as_secs_f64());
        let marks: Vec<(f64, f64)> = self.marks.iter().copied().filter(|m| far(*m, from) <= most && !self.stick.by.contains(m) && !((self.passed.0 / v.by - 1.0).abs() <= ONE_ZOOM && self.passed.1.contains(m))).collect();
        let out = reach + BESIDE * ui * v.by;
        let mut inside = false;
        while t < to {
            if let Some(may) = self.stick.halts.back().filter(|h| h.to.is_none()).map(|h| h.may) {
                let goes = self.stick.trail.iter().find(|l| l.0 >= may && l.1 != (0.0, 0.0)).map(|l| l.0.max(t)).filter(|g| *g < to);
                let Some(goes) = goes else { return };
                self.stick.halts.back_mut().unwrap().to = Some(goes);
                (t, inside) = (goes, false);
                continue;
            }
            let next = (t + STEP).min(to);
            let way = if dragged { self.way(t, next) } else { self.stick.way(t, next, false) };
            v = self.within(View { by: v.by, at: (v.at.0 - v.by * way.0, v.at.1 - v.by * way.1) });
            t = next;
            let is = v.to_art(middle);
            let armed = self.stick.halts.back_mut().is_none_or(|h| {
                if h.left.is_none() && h.marks.first().is_none_or(|m| far(is, *m) > SNAPS_AGAIN * ui * v.by) {
                    h.left = Some(t);
                }
                h.left.is_some()
            });
            let there = armed && way != (0.0, 0.0) && marks.iter().any(|m| far(is, *m) <= reach);
            if std::mem::replace(&mut inside, there) && there {
                self.stick.halts.push_back(Halt::new(t, near(&self.marks, is, out)));
            }
        }
    }

    /// What a view says of the stands at the game's marks: where one foreseen is, and since when; that the map is not there yet,
    /// or goes by, or has gone on; or that it stands at a mark where none was foreseen; or that the stick is not the map's.
    fn halts_seen(&mut self, v: View, moment: Instant) -> Halts {
        let Some((had, when)) = self.told.filter(|t| t.1 <= moment && (t.0.by / v.by - 1.0).abs() < ONE_ZOOM) else { return Halts::AsForeseen };
        if self.stick.since.is_none() || self.drag.dragging() || self.over != (0.0, 0.0) {
            return Halts::AsForeseen;
        }
        let ui = self.ui.max(0.1);
        let (reach, middle) = (SNAPS * ui * v.by, (self.size.0 / 2.0, self.size.1 / 2.0));
        let far = |a: (f64, f64), b: (f64, f64)| (a.0 - b.0).hypot(a.1 - b.1);
        let (is, out, one) = (v.to_art(middle), reach + BESIDE * ui * v.by, ONE_PLACE * ui * v.by);
        if (self.passed.0 / v.by - 1.0).abs() > ONE_ZOOM {
            self.passed = (v.by, vec![]);
        }
        self.stick.by.retain(|m| far(is, *m) <= out);
        // (the way the picture goes over the map by the stick then, art px a second)
        let push = self.stick.trail.iter().rev().find(|l| l.0 <= moment).map_or((0.0, 0.0), |l| l.1);
        if push != (0.0, 0.0) && !(push.0 != 0.0 && self.stick.goes_now(0) || push.1 != 0.0 && self.stick.goes_now(1)) {
            // (it does not go with the stick now)
            return Halts::AsForeseen;
        }
        let (push, times) = ((-push.0 * v.by, -push.1 * v.by), self.stick.times());
        let fast = push.0.hypot(push.1) * times;
        let after = |from: (f64, f64), to: (f64, f64)| if fast > 0.0 { (((to.0 - from.0) * push.0 + (to.1 - from.1) * push.1) * times / (fast * fast)).clamp(-1.0, 1.0) } else { 0.0 };
        let moved = |t: Instant, by: f64| if by < 0.0 { t.checked_sub(Duration::from_secs_f64(-by)).unwrap_or(t) } else { t + Duration::from_secs_f64(by) };
        let foreseen = self.on(had, when, moment).to_art(middle);
        let halts = &mut self.stick.halts;
        if let Some(i) = halts.iter().rposition(|h| h.at(moment)) {
            let h = &mut halts[i];
            let nearest = h.marks.first().map_or(0.0, |m| far(is, *m));
            // (within reach by more than a view may be off: there the game's map stands at once, unless it comes from another mark)
            let well = |at: (f64, f64)| h.marks.first().is_some_and(|m| far(at, *m) < reach - one);
            let Some((was, last)) = h.place else {
                if nearest > out {
                    halts.truncate(i);
                    self.stick.came.marks[1] += 1;
                    return Halts::Changed;
                }
                (h.place, h.late) = (Some((is, moment)), Some(after(foreseen, is).clamp(-0.03, 0.03)));
                if well(is) {
                    h.settled(moment);
                }
                return Halts::Changed;
            };
            if far(was, is) <= 2.0 * one && nearest <= out {
                h.place = Some((was, moment));
                if moment >= h.from + 2 * HALTS_ABOUT
                    && let Some(counts) = h.counts.take()
                {
                    self.stick.came.marks[counts] += 1;
                }
                return if h.settled(last) { Halts::Changed } else { Halts::AsForeseen };
            }
            let on_its_way = h.late.is_some() || !h.moved && last <= h.from + HALTS_ABOUT;
            if on_its_way && nearest <= reach + one {
                // (come to there from where it was seen before)
                h.from = moved(last, after(was, is).max(0.0)).min(moment);
                (h.moved, h.place, h.late, h.may) = (true, Some((is, moment)), None, h.from + Duration::from_secs_f64(SNAPPED));
                return Halts::Changed;
            }
            if moment >= h.from + HALTS_LEAST {
                // it goes again already
                h.to = Some(moved(moment, -after(was, is).max(0.0)).max(h.from));
                return Halts::Changed;
            }
            // it goes by. (Nearer to a mark than half its reach some frame of the game's found it there: that one never stops it)
            let (by, counts) = (h.marks.clone(), h.counts);
            let gone = ((is.0 - was.0), (is.1 - was.1));
            let near = |m: (f64, f64)| {
                let share = (((m.0 - was.0) * gone.0 + (m.1 - was.1) * gone.1) / (gone.0 * gone.0 + gone.1 * gone.1)).clamp(0.0, 1.0);
                far((was.0 + gone.0 * share, was.1 + gone.1 * share), m)
            };
            self.passed.1.extend(by.iter().filter(|m| near(**m) < reach / 2.0));
            self.stick.by.extend(by);
            self.stick.halts.truncate(i);
            if counts == Some(0) {
                self.stick.came.marks[1] += 1;
            }
            return Halts::Changed;
        }
        // (at a mark known, or at the last stand where none was)
        let (known, last) = (self.marks.iter().any(|m| far(is, *m) <= reach), halts.iter().rposition(|h| h.from <= moment));
        if fast == 0.0 || !known && !last.is_some_and(|i| halts[i].unknown) {
            return Halts::AsForeseen;
        }
        // (one no mark is known at is over once the map had left it before the last view: back over the same place later it goes on)
        if let Some(i) = last
            && !(halts[i].unknown && halts[i].left.is_some_and(|l| l <= when))
            && halts[i].marks.first().is_some_and(|m| far(is, *m) <= SNAPS_AGAIN * ui * v.by)
        {
            // gone on from it by what was foreseen: it has not yet, where it is still at the same place
            if halts[i].place.is_none_or(|p| far(p.0, is) > 2.0 * one) {
                return Halts::AsForeseen;
            }
            // (at one not known sooner: nothing but its standing says that it will go on from there)
            let held = self.stick.past(&self.stick.halts[i], moment) > if self.stick.halts[i].unknown { HELD / 2.0 } else { HELD } * ui;
            let h = &mut self.stick.halts[i];
            if held {
                h.to = Some(moment);
                return Halts::Held;
            }
            // (nor has it left it, as was foreseen)
            (h.may, h.to, h.left) = (moment + HALTS_YET, None, None);
            return Halts::Changed;
        }
        let marks = near(&self.marks, is, out);
        if !known || marks.first().is_none_or(|m| self.passed.1.contains(m) || self.stick.by.contains(m)) {
            return Halts::AsForeseen;
        }
        let from = moved(moment, after(foreseen, is)).clamp(when, moment);
        // (foreseen for a moment later is foreseen too)
        let counts = if self.stick.halts.iter().any(|h| h.from >= from && h.marks.iter().any(|m| marks.contains(m))) { 0 } else { 2 };
        while self.stick.halts.back().is_some_and(|h| h.from >= from) {
            self.stick.halts.pop_back();
        }
        self.stick.halts.push_back(Halt { place: Some((is, moment)), counts: Some(counts), ..Halt::new(from, marks) });
        Halts::Changed
    }

    /// The map seen to stand though the stick, which it went with until then, is pushed on, and no mark known is there: it
    /// stands at one that is not known, for as long as at any (`SNAPPED`), and goes on as from one.
    fn stands_unforeseen(&mut self, v: View, moment: Instant, says: &[Option<bool>; 2]) -> bool {
        if self.drag.dragging() || self.over != (0.0, 0.0) {
            return false;
        }
        let push = self.stick.trail.iter().rev().find(|l| l.0 <= moment).map_or((0.0, 0.0), |l| l.1);
        let (ways, fast, ui) = ([push.0, push.1], push.0.hypot(push.1), self.ui.max(0.1));
        // (all of its way: at an end of the map it stands one way only, and goes on along it)
        let stands = |way: usize| says[way] == Some(false) && self.stick.gone[way];
        if fast == 0.0 || !(stands(0) || stands(1)) || (0..2).any(|way| ways[way].abs() > 0.3 * fast && !stands(way)) {
            return false;
        }
        let Some((had, when)) = self.told.filter(|t| t.1 <= moment && (t.0.by / v.by - 1.0).abs() < ONE_ZOOM) else { return false };
        // since when: as long ago as the stick took to where the map was thought to be by now
        let middle = (self.size.0 / 2.0, self.size.1 / 2.0);
        let (is, thought) = (v.to_art(middle), self.on(had, when, moment).to_art(middle));
        let on = -((thought.0 - is.0) * push.0 + (thought.1 - is.1) * push.1) / (fast * v.by) / (fast * self.stick.times());
        let from = moment.checked_sub(Duration::from_secs_f64(on.clamp(0.0, 0.1))).unwrap_or(moment);
        while self.stick.halts.back().is_some_and(|h| h.from >= from) {
            self.stick.halts.pop_back();
        }
        if let Some(h) = self.stick.halts.back_mut().filter(|h| h.to.is_none_or(|t| t > from)) {
            h.to = Some(from);
        }
        let mut marks = near(&self.marks, is, (SNAPS + BESIDE) * ui * v.by);
        if marks.is_empty() {
            marks.push(is);
        }
        self.stick.halts.push_back(Halt { place: Some((is, moment)), counts: Some(2), unknown: true, ..Halt::new(from, marks) });
        (self.stick.stood, self.stick.gone) = ([0.0; 2], [false; 2]);
        true
    }

    /// The map taken along with the right stick up to a moment (the one it is asked for at next): as large as the game has
    /// it by then, the ground under its pointer where it was.
    fn zoomed_by_stick(&mut self, to: Instant) {
        let from = self.turn.to.replace(to).unwrap_or(to);
        if self.turn.trail.is_empty() || to <= from {
            return;
        }
        let Some((told, when)) = self.told else { return };
        let ui = self.ui.max(0.1);
        let (least, most) = ((self.zooms.least * ui).ln(), (self.zooms.most * ui).ln());
        let mut large = None;
        for i in 0..self.turn.trail.len() {
            let (t, speed) = self.turn.trail[i];
            let (t0, t1) = (t.max(from), self.turn.trail.get(i + 1).map_or(to, |n| n.0.min(to)));
            if t1 < t0 || t > to {
                continue;
            }
            if speed != 0.0 && (self.turn.rests || self.turn.since.is_none()) {
                self.turn.since = Some(t);
            }
            self.turn.rests = speed == 0.0;
            if speed == 0.0 {
                self.turn.began = self.turn.began.filter(|b| !b.2);
                // (let go: where it is. All but at its smallest, at its smallest)
                if let Some((_, is)) = self.turn.on.take() {
                    large = Some(if is < least + 0.01 { least } else { is });
                }
                continue;
            }
            if self.turn.began.is_some_and(|b| b.2) {
                continue;
            }
            let (mut goal, is) = self.turn.on.unwrap_or_else(|| { let is = large.unwrap_or(-told.by.ln()); (is, is) });
            if self.turn.on.is_none() || (goal - is) * speed < 0.0 {
                (goal, self.turn.began) = (is, Some((to, (-is).exp(), false)));
            }
            let dt = t1.duration_since(t0).as_secs_f64();
            let next = (goal + speed * (most - least) / TURNS * dt).clamp(least, most);
            if dt > 0.0 {
                let (rate, left) = ((next - goal) / dt, (-dt / GLIDES).exp());
                let is = (next - rate * GLIDES + (is - goal + rate * GLIDES) * left).clamp(least, most);
                (self.turn.on, large) = (Some((next, is)), Some(is));
            }
        }
        while self.turn.trail.len() > 1 && self.turn.trail[1].0 <= to || self.turn.trail.len() == 1 && self.turn.trail[0].1 == 0.0 && self.turn.trail[0].0 <= to {
            self.turn.trail.pop_front();
        }
        let Some(by) = large.map(|l| (-l).exp()).filter(|by| (by / told.by - 1.0).abs() > 1e-6) else { return };
        if self.turn.path.is_empty() {
            self.turn.path.push_back((when.min(to), told));
            (self.turn.seen, self.turn.stood) = (None, None);
        }
        let v = self.zoomed_on(told, when.min(to), to, by);
        self.turn.path.push_back((to, v));
        while self.turn.path.len() > 2 && self.turn.path[1].0 + ZOOMED < to {
            self.turn.path.pop_front();
        }
        // (what is still being let in stays as far on the screen)
        if let Some(settle) = &mut self.settle {
            settle.off = settle.off.map(|off| off * v.by / told.by);
        }
        // (the sticks have the map now, and where the pointer is counts for the next push of the left one)
        self.stick.since.get_or_insert(from);
        (self.told, self.unsure) = (Some((v, to)), (4.0 * ui).powi(2));
        (self.going, self.glide, self.may_go, self.let_go) = (None, None, false, None);
        self.seen.clear();
        self.looks.clear();
        self.stick.last = [None, None];
        (self.zoomed, self.stirred, self.zooms_until, self.turned) = (Some(to), Some(to), Some(to), Some(to));
        (self.zoom_of, self.zoom_was, self.began) = (Some(to), None, None);
    }

    /// The map gone on from one moment to another by the left stick, and as large then as the right one has it (`by`).
    fn zoomed_on(&mut self, told: View, since: Instant, to: Instant, by: f64) -> View {
        self.stick.goes_on(to);
        // (about the game's pointer: the picture's middle, unless the map was pushed on against its end)
        let (v, over) = self.on_past(told, since, to);
        let (off, middle) = (POINTER / (STICK * self.ui.max(0.1)), (self.size.0 / 2.0, self.size.1 / 2.0));
        let about = self.turn.about.filter(|a| !self.stick.pushed_since(a.1)).map_or((over.0 * off, over.1 * off), |a| a.0);
        let (v, about) = match self.slid(v, by, to, over) {
            Some(slid) => (slid, about),
            None => {
                let p = (middle.0 + about.0, middle.1 + about.1);
                let ground = v.to_art(p);
                let v = self.within(View { by, at: (ground.0 - by * p.0, ground.1 - by * p.1) });
                // (held at its end the map is not where that ground would be under the pointer: the game puts the pointer onto
                // the ground, and it has to come back from there before the map comes away from its end)
                let q = v.to_screen(ground);
                (v, ((q.0 - middle.0).clamp(-middle.0, middle.0), (q.1 - middle.1).clamp(-middle.1, middle.1)))
            }
        };
        self.turn.about = Some((about, to));
        self.over = self.at_its_end(v, (about.0 / off, about.1 / off));
        v
    }

    /// The map zoomed while the left stick moves it, where that one was pushed after the right one, or went on after a stand since.
    /// The game does the two once a frame each, in the order they began. It moves the map by how much of the way from the one end to
    /// the other it is, and where that comes after the zoom, it takes that from before it: so that stays, not the ground in the
    /// middle, and the map slides away from its own middle as it is zoomed out, across and down. (`updateMapMoveByGamepad` in
    /// MapCtrl.lua, build 4238634. The owner's map, zoomed from the closest almost to the furthest as they pushed it, 28 Dec 2026: 563 px
    /// of a 4K picture across beside the stick's way in a third of a second, 591 by this; zoomed in with the left stick pushed first,
    /// 16 and not 819.)
    fn slid(&self, v: View, by: f64, at: Instant, over: (f64, f64)) -> Option<View> {
        let push = self.stick.was(at);
        let moves = push.0 != 0.0 && over.0 == 0.0 && self.stick.goes_now(0) || push.1 != 0.0 && over.1 == 0.0 && self.stick.goes_now(1);
        let after = moves && self.turn.since.zip(self.stick.moves_since(at)).is_some_and(|(zooms, moves)| moves > zooms);
        let (left, top, right, bottom) = self.ends.filter(|_| after && !self.past)?;
        let of = |at: f64, from: f64, to: f64, across: f64| {
            let (was, is) = (to - from - v.by * across, to - from - by * across);
            (was > 1.0 && is > 0.0).then(|| from + (at - from) * is / was)
        };
        Some(View { by, at: (of(v.at.0, left, right, self.size.0)?, of(v.at.1, top, bottom, self.size.1)?) })
    }

    /// A view of the map from while the right stick zoomed it. Its zoom is known better than that; but where it was is not: the map
    /// goes its way by the left stick meanwhile, stands at marks (which are others with every zoom), and slides (`slid`). So from where
    /// this view has its middle it is taken on to where it is by now. (Left out, as such views were, the pins were 480 px of a 4K
    /// picture off at the end of the owner's zoom, and 0.14 s on their way back from there; 28 Dec 2026.)
    fn seen_zoomed(&mut self, v: View, moment: Instant, now: Instant) {
        let (ui, middle) = (self.ui.max(0.1), (self.size.0 / 2.0, self.size.1 / 2.0));
        // (at its end, or zoomed about a pointer off the middle: that is known without a view)
        if self.over != (0.0, 0.0) || self.turn.about.is_some_and(|a| a.0.0.hypot(a.0.1) > 1.0) || self.drag.dragging() || self.asks.is_some()
            || self.stick.since.is_none() || self.turn.seen.is_some_and(|t| moment <= t)
        {
            return;
        }
        let Some(i) = self.turn.path.iter().rposition(|p| p.0 <= moment) else { return };
        let (Some(&(t0, a)), Some(&(t1, b))) = (self.turn.path.get(i), self.turn.path.get(i + 1)) else { return };
        // where the pins had it then
        let on = moment.duration_since(t0).as_secs_f64() / t1.duration_since(t0).as_secs_f64().max(1e-6);
        let (a_is, b_is) = (a.to_art(middle), b.to_art(middle));
        let (by, was) = (a.by * (b.by / a.by).powf(on), (a_is.0 + (b_is.0 - a_is.0) * on, a_is.1 + (b_is.1 - a_is.1) * on));
        let is = v.to_art(middle);
        let far = |a: (f64, f64), b: (f64, f64)| (a.0 - b.0).hypot(a.1 - b.1) / by;
        let one = ONE_PLACE * ui;
        // (pushed just as it came up, the map may not go with the stick yet, as far as is known (`COMES_UP`): it does if its middle went,
        // which a zoom alone leaves where it is. Not told so until the zoom was over, the pins trailed by 100 to 280 px for all of it)
        // (as far as both views may be out: what the first was off by is up to four times as many pixels once the map is zoomed in)
        let first = *self.turn.first.get_or_insert((is, moment, by));
        let least = 3.0 * ui * (1.0 + by.max(first.2) / by);
        let due = self.stick.way(first.1, moment, true);
        for (way, (went, due)) in [((is.0 - first.0.0) / by, due.0), ((is.1 - first.0.1) / by, due.1)].into_iter().enumerate() {
            if !self.stick.goes_now(way) && due.abs() >= TELLS * ui && went.abs() >= least {
                self.stick.goes_all_the_same();
                (self.stick.before, self.stick.up, self.stick.went[way], self.stick.stood[way]) = (false, None, true, 0.0);
                self.stick.goes[way].push_back((moment, true));
                self.stick.pace.seen.clear();
            }
        }
        // whether it stands, and stood until now
        let stood = self.turn.stood.zip(self.turn.seen).is_some_and(|(s, last)| last >= s.1 + HALTS_YET);
        let (place, since, large) = self.turn.stood.filter(|s| far(s.0, is) <= one).unwrap_or((is, moment, v.by));
        (self.turn.stood, self.turn.seen) = (Some((place, since, large)), Some(moment));
        let had = self.turn.path.iter().rev().find(|p| p.0 <= since).map_or(a.by, |p| p.1.by);
        let zooms = (v.by / large).ln().abs() >= (by / had).ln().abs() / 2.0;
        let push = self.stick.was(moment);
        let speed = push.0.hypot(push.1) * self.stick.times();
        let due = self.stick.way(since, moment, false);
        let mut sure = false;
        if let Some(i) = self.stick.halts.iter().rposition(|h| h.at(moment)) {
            let h = &mut self.stick.halts[i];
            let had = h.place.map(|p| p.0);
            if had.is_none_or(|had| far(had, is) > 2.0 * one) {
                let there = h.marks.first().is_none_or(|m| far(*m, is) <= (SNAPS + BESIDE) * ui);
                if had.is_some() && stood && speed > 0.0 && moment >= h.from + HALTS_LEAST {
                    // (gone on from there)
                    h.to = Some(moment.checked_sub(Duration::from_secs_f64(far(had.unwrap_or(is), is) / speed)).unwrap_or(moment).max(h.from));
                } else if there && moment < h.from + HALTS_ABOUT {
                    // (it comes to there only now)
                    h.place = Some((is, moment));
                } else {
                    // (none: one foreseen that never came, or two pictures of one moment)
                    self.stick.halts.truncate(i);
                }
                sure = true;
            }
        } else if zooms && moment >= since + STANDS_ZOOMED.0 && due.0.hypot(due.1) >= STANDS_ZOOMED.1 * ui {
            while self.stick.halts.back().is_some_and(|h| h.from >= since) {
                self.stick.halts.pop_back();
            }
            let mut marks = near(&self.marks, place, (SNAPS + BESIDE) * ui * by);
            if marks.is_empty() {
                marks.push(place);
            }
            self.stick.halts.push_back(Halt { place: Some((place, moment)), counts: Some(2), unknown: true, ..Halt::new(since, marks) });
            sure = true;
        }
        // from there on: all of it where it is further off than its picture's moment may be, else some
        let one = if speed > 0.0 { self.stick.even.one() * speed } else { 0.0 } + 2.0 * ui;
        let take = if sure || far(is, was) > 2.5 * one { 1.0 } else { 0.5 };
        let from = (was.0 + take * (is.0 - was.0), was.1 + take * (is.1 - was.1));
        let before = self.at(now);
        let (mut v, mut at) = (View { by, at: (from.0 - by * middle.0, from.1 - by * middle.1) }, moment);
        for i in i + 1..self.turn.path.len() {
            let (to, had) = self.turn.path[i];
            v = self.zoomed_on(v, at, to, had.by);
            (self.turn.path[i].1, at) = (v, to);
        }
        (self.told, self.settle) = (Some((v, at)), None);
        self.foresee(now);
        if let (Some(b), Some(a)) = (before, self.place(now)) {
            let off = (b.at.0 - a.at.0, b.at.1 - a.at.1);
            if (0.5..=5.0 * FAR.0 * ui).contains(&(off.0.hypot(off.1) / a.by)) {
                // (at once, also over a stand: the map does not make up for what a slide was wrong by as it goes on)
                self.settle = Some(Settle::new(off, now));
            }
        }
    }

    /// Whether a look says, for the first time, that the right stick does not zoom the map: as large as it was `ZOOMS_BY`
    /// and more before, when the stick was pushed, and the pins are not. A panel of the game's has the stick then, and the
    /// pins are not taken along with it until it is let go, or a look has the map at another zoom after all. (They went
    /// apart, up to 1600 px at a 4K picture's corners, for as long as it was held.)
    fn zooms_not(&mut self, v: View, moment: Instant) -> bool {
        let Some((since, by, known)) = self.turn.began.filter(|b| moment >= b.0 + ZOOMS_BY) else { return false };
        let same = (v.by / by - 1.0).abs() < 0.004;
        let not = same && !known && self.told.is_some_and(|t| (t.0.by / by - 1.0).abs() > 0.02);
        if known && !same {
            self.turn.to = Some(moment);
        }
        self.turn.began = (same && !self.turn.trail.is_empty()).then_some((since, by, known || not));
        not
    }

    /// How the pins went with the controller's sticks since this was last asked, for the log; none if they were not used.
    pub fn sticks_told(&mut self) -> Option<String> {
        let mut came = std::mem::take(&mut self.stick.came);
        if came.pushes == 0 && came.zooms.is_empty() {
            return None;
        }
        let ((off, most), late, zooms, stands) = (Came::of(&mut came.off), Came::of(&mut came.late).0, Came::of(&mut came.zooms).0, Came::of(&mut came.stands));
        Some(format!(
            "the map by the controller's sticks: {} pushes, the pins off by {off:.0} px in the middle and {most:.0} at one view in twenty (of 1080p, {} views), pictures {late:.0} ms later than thought ({}; looks taken as {:.0} ms younger than at first, glances {:.0}: {:.0} ms after the stick), {:.2} times as fast as the game's script says; seen to stand {} times, to go again {} (after {:.0} ms in the middle, {:.0} one time in twenty); at the game's marks {} times as foreseen, {} times not, {} times unforeseen; {} zooms, {zooms:.1}% off in the middle",
            came.pushes, came.off.len(), came.late.len(), 1000.0 * self.stick.pace.off(1), 1000.0 * self.stick.pace.off(2), 1000.0 * (self.drag.lag(false).as_secs_f64() - self.stick.pace.off(2)), self.stick.times(), came.stood, came.again, stands.0, stands.1, came.marks[0], came.marks[1], came.marks[2], came.zooms.len()
        ))
    }

    /// How far past its end the map was pushed (`over`), each way: where this view has it at its end on that side, and
    /// nothing elsewhere.
    fn at_its_end(&self, v: View, over: (f64, f64)) -> (f64, f64) {
        let Some((left, top, right, bottom)) = self.ends.filter(|_| !self.past) else { return (0.0, 0.0) };
        let near = AT_END * self.ui.max(0.1) * v.by;
        let of = |over: f64, at: f64, long: f64, from: f64, to: f64| if over > 0.0 && at + long >= to - near || over < 0.0 && at <= from + near { over } else { 0.0 };
        (of(over.0, v.at.0, v.by * self.size.0, left, right), of(over.1, v.at.1, v.by * self.size.1, top, bottom))
    }

    /// The right stick is zooming the map now.
    pub fn turning(&self) -> bool {
        self.turn.on.is_some()
    }

    /// What this view, against the last one of its kind, says of the map and the stick, across and down: that it stands
    /// though it was taken to go with it (`Some(false)`), or goes with it though it was taken to stand (`Some(true)`).
    fn stick_says(&mut self, v: View, moment: Instant, exact: bool) -> [Option<bool>; 2] {
        let (ui, k, middle) = (self.ui.max(0.1), usize::from(!exact), (self.size.0 / 2.0, self.size.1 / 2.0));
        let mut says = [None; 2];
        let had = self.stick.last[k].filter(|l| (l.0.by / v.by - 1.0).abs() < ONE_ZOOM);
        let long = had.map_or(0.0, |l| moment.saturating_duration_since(l.1).as_secs_f64());
        // (one out of turn, or too soon after the last to tell anything)
        if had.is_some() && long < 0.018 {
            return says;
        }
        let past = self.told.filter(|t| t.1 <= moment).map_or(self.over, |(told, at)| self.on_past(told, at, moment).1);
        self.stick.last[k] = Some((v, moment, past));
        let Some((had, when, was)) = had.filter(|_| long < 0.4) else { return says };
        // (over a stand at one of the game's marks: how much of that time it stood is known to a frame or two only)
        if self.stick.halted(when.checked_sub(HALTS_ABOUT).unwrap_or(when), moment + HALTS_ABOUT) {
            self.stick.stood = [0.0; 2];
            return says;
        }
        let due = self.stick.way(when, moment, true);
        let (a, b) = (had.to_art(middle), v.to_art(middle));
        let went = [(a.0 - b.0) / v.by, (a.1 - b.1) / v.by];
        // (at its end the map stands whatever the stick does, and so while the game's pointer is on its way back)
        let (was, past) = ([was.0, was.1], [(self.over.0, past.0), (self.over.1, past.1)]);
        let main = due.0.abs().max(due.1.abs());
        for (way, due) in [due.0, due.1].into_iter().enumerate() {
            if due.abs() < TELLS * ui {
                continue;
            }
            let (share, goes) = (went[way] / due, self.stick.goes_now(way));
            // (let go since the first of the two: that the map stood through that push says nothing of the next one)
            if goes && self.stick.goes[way].back().is_some_and(|g| g.0 > when) {
                continue;
            }
            let went = went[way] * due.signum();
            // (6 px is more than a view is off by; and one that has it much further than the stick could is wrong)
            let moved = went >= 6.0 * ui && (0.15..3.0).contains(&share);
            if past[way] != (0.0, 0.0) {
                // (away from its end before the pointer was thought to be back)
                if moved && share > 0.5 && past[way].0 * due < 0.0 {
                    says[way] = Some(true);
                }
                continue;
            }
            // (nor of a pair whose first has that pointer still on its way: the map went for a part of the time only, and
            // was taken to stand, the pins 300 px behind and back within a tenth of a second)
            if was[way] != 0.0 {
                continue;
            }
            if share > 0.6 {
                (self.stick.went[way], self.stick.gone[way]) = (true, true);
            }
            if goes {
                // (how much likelier the way between the two is of a map that stood than of one that went)
                if !exact && share >= 1.0 && due.abs() >= main {
                    self.stick.even.told((share - 1.0) * long);
                }
                let (between, sure) = if exact { (BETWEEN, SURE) } else { (self.stick.even.between(), self.stick.even.sure()) };
                let (one, other) = (ONE_PLACE * ui, (ONE_PLACE * ui).hypot(between * due.abs() / long));
                let more = ((due.abs() - went) / other).powi(2) / 2.0 + (other / one).ln() - (went / one).powi(2) / 2.0;
                // (one pair of glances alone is not enough: the game had a frame of 46 ms and more every five seconds of pushes)
                let more = if exact { more } else { more.min(0.6 * sure) };
                self.stick.stood[way] = (self.stick.stood[way] + more.max(-SURE)).max(0.0);
                if self.stick.stood[way] >= sure {
                    says[way] = Some(false);
                }
            } else if moved {
                says[way] = Some(true);
            }
        }
        says
    }

    /// The map's way between two moments by the mouse and by the stick (px).
    fn way(&self, from: Instant, to: Instant) -> (f64, f64) {
        let (mouse, stick) = (self.drag.way(from, to), self.stick.way(from, to, false));
        (mouse.0 + stick.0, mouse.1 + stick.1)
    }

    /// The mouse at a moment: where, whether a button is down (on the map, not on the game's own buttons).
    pub fn mouse(&mut self, when: Instant, at: Option<(i32, i32)>, down: bool, on_interface: bool) {
        let (was, taken) = (self.drag.dragging(), self.drag.taken_up);
        self.drag.seen(when, at, down, on_interface);
        let is = self.drag.dragging();
        let ui = self.ui.max(0.1);
        if is && !was {
            self.let_go = None;
            (self.began, self.behind) = (None, None);
            let on = |((l, t), parts): Parts, (x, y): (i32, i32)| {
                let (x, y) = (f64::from(x - l), f64::from(y - t));
                parts.iter().any(|p| (p.0..p.2).contains(&x) && (p.1..p.3).contains(&y))
            };
            if self.held_fast.zip(at).is_some_and(|(h, p)| on(h, p)) {
                self.began = self.place(when).map(|v| (v, when));
                self.drag.not_the_map = self.began.is_some();
            }
        }
        // (the drag taken up, at a frame of the game's that is not known)
        if self.drag.taken_up && !taken {
            self.stick.since = None;
            if let Some(crossed) = self.drag.crossed {
                self.stops_zooming(crossed + FRAME / 2);
            }
            (self.began, self.behind) = (self.drag.crossed.and_then(|c| Some((self.place(c)?, c))).filter(|_| self.going.is_none()), None);
            self.unsure += (PRESSED * ui).powi(2) + self.drag.doubt;
        }
        if was && !is {
            // the map stopped where the game's last frame had the mouse: the mouse's way after that is not its own
            let speed = self.drag.speed_each_way(when);
            self.unsure += (RELEASED * ui).powi(2) + self.drag.let_go(when, Duration::from_secs_f64((LOST_AT_FIRST + self.lost).max(0.0)));
            if speed.0.hypot(speed.1) >= 300.0 * ui {
                self.let_go = Some((when, speed));
            }
        }
        // The mouse's way is kept for three seconds (`Drag::seen`), and the place is the one told last gone on with
        // it: told longer ago than that, it lost what the mouse had done before. Nothing tells it anew over open
        // water (fullmap.rs `Shown::blind`): a map dragged against its end there and left was back off the end, by
        // itself, three seconds later, and 1,614 px from where the next view had it (the map dragged against its
        // ends by a program, 22 Dec 2026). So a place told two seconds ago is brought on to one and a half.
        if let Some((told, at)) = self.told
            && when.saturating_duration_since(at) > KEPT
        {
            let to = when - KEPT * 3 / 4;
            let (v, over) = self.on_past(told, at, to);
            (self.told, self.over) = (Some((v, to)), over);
        }
    }

    /// The wheel was turned over the map, `notches` of it (in is positive), with the pointer at `pointer` of the
    /// game's picture. The map goes to where that takes it (`Zooms`) within a tenth of a second, and that is where
    /// it is taken to be from now: the pins can be drawn for it while it is on its way, and be there when it arrives.
    /// (Told from the views alone, the pins were back a third of a second after the map had stopped.) The views
    /// after it say whether it did.
    pub fn wheel(&mut self, when: Instant, notches: f64, pointer: Option<(f64, f64)>) {
        // (not while the map is dragged with the mouse: from the drag's begin to its end the game's map does not take the wheel, by its own
        // script. The pins zoomed all the same: by one notch those in the picture's corners were 257 px off, for a quarter of a second)
        if self.drag.dragging() && self.drag.taken_up {
            return;
        }
        self.wheeled = Some(when);
        // (a view from before it says nothing of the zoom it has the map go to: the pins went back to the last one for a fifth of a second)
        self.turn.done();
        // (from where the map is taken to be, not from where pins that wait for it are)
        let (Some(from), Some(p)) = (self.place(when), pointer) else { return };
        let ui = self.ui.max(0.1);
        // (art pixels a picture pixel: the least when the map is shown largest)
        let by = (from.by / self.zooms.notch.powf(notches)).clamp(1.0 / (self.zooms.most * ui), 1.0 / (self.zooms.least * ui));
        if (by / from.by - 1.0).abs() < 1e-4 {
            return;
        }
        self.glide = self.on_its_way(when).map(|v| (v, when));
        let ground = from.to_art(p);
        let to = self.within(View { by, at: (ground.0 - by * p.0, ground.1 - by * p.1) });
        (self.told, self.over, self.unsure) = (Some((to, when)), (0.0, 0.0), (4.0 * ui).powi(2));
        (self.going, self.settle, self.may_go, self.let_go) = (None, None, false, None);
        self.seen.clear();
        self.looks.clear();
        (self.zoomed, self.stirred, self.zooms_until) = (Some(when), Some(when), Some(when + NOTCH_TAKES));
        (self.zoom_of, self.zoom_was, self.began) = (Some(when + NOTCH_TAKES), None, None);
    }

    /// The map begins to be dragged with the mouse: the game stops a zoom of the wheel's that is still on its way (its script does so as a drag
    /// begins), and the map stays at the zoom it had come to. (The pins went on to where the wheel had sent it, and were off until a look
    /// told, a quarter of a second later.)
    fn stops_zooming(&mut self, when: Instant) {
        let (Some(is), Some(to), Some((_, since))) = (self.on_its_way(when), self.at(when), self.glide) else { return };
        if (is.by / to.by - 1.0).abs() < 1e-4 {
            return;
        }
        (self.told, self.over, self.settle) = (Some((is, when)), (0.0, 0.0), None);
        // (known all along, so the pins stay on; and a glance on its way was given the zoom the map no longer goes to)
        self.glide = Some((is, since));
        (self.zooms_until, self.zoom_of, self.zoom_was) = (Some(when), Some(when), Some((to.by, when)));
    }

    /// The picture of the map was seen to change (before any view of it is had): it may be moving.
    pub fn stir(&mut self, when: Instant) {
        self.stirred = Some(when);
    }

    /// The map is being dragged with the mouse now.
    pub fn dragging(&self) -> bool {
        self.drag.dragging()
    }

    /// The map is moving without the mouse: with the stick, or as its last views showed.
    pub fn going(&self) -> bool {
        self.going.is_some() || self.stick.moves()
    }

    /// The map is moving or may be about to: dragged, going, seen to move a moment ago, or the wheel turned. Worth
    /// glancing at.
    pub fn stirring(&self, now: Instant) -> bool {
        let within = |t: Option<Instant>, ms: u64| t.is_some_and(|t| now.saturating_duration_since(t) < Duration::from_millis(ms));
        self.dragging() || self.drag.down && self.drag.on_map || self.going() || self.stick.pushed_since(now.checked_sub(Duration::from_millis(350)).unwrap_or(now)) || within(self.stirred, 350) || within(self.wheeled, 800) || within(self.drag.released, 250)
    }

    /// A stroke was let go on the move a moment ago: where the map stopped is only known to a frame of the game's,
    /// and the next views say. Worth glancing at as fast as glances come.
    pub fn let_go_lately(&self, now: Instant) -> bool {
        self.let_go.is_some_and(|l| now.saturating_duration_since(l.0) < Duration::from_millis(250))
    }

    /// The controller's left stick is pushed, or was until a quarter of a second ago.
    pub fn pushed_lately(&self, now: Instant) -> bool {
        self.stick.pushed_since(now.checked_sub(Duration::from_millis(250)).unwrap_or(now))
    }

    /// The map goes with a hand that is known at every moment, the mouse's that drags it or the controller's stick's, and its zoom stands:
    /// with the short glances beside it a look need not follow a look (`perf::between`).
    pub fn led(&self, now: Instant) -> bool {
        (self.drag.dragging() && self.drag.taken_up || self.pushed_lately(now)) && !self.zooming(now)
    }

    /// A drag has just begun, and whether the game's map goes with it is not known yet.
    pub fn drag_begins(&self, now: Instant) -> bool {
        self.drag.begins(now)
    }

    /// A view of the map at `moment`, while a button is held that went down on it: whether the map stands where it was
    /// as the drag began though the mouse has gone on, or, taken for one that stands, is seen to move after all.
    fn left_behind(&mut self, v: View, moment: Instant) {
        let ui = self.ui.max(0.1);
        let Some((had, since)) = self.began.filter(|b| self.drag.down && (b.0.by / v.by - 1.0).abs() < 1e-6) else { return };
        let went = (had.at.0 - v.at.0).hypot(had.at.1 - v.at.1) / v.by;
        if self.drag.not_the_map {
            if went >= MOVES * ui {
                // (from where this view has it, with the mouse's way since)
                (self.drag.not_the_map, self.drag.taken_up) = (false, true);
                self.drag.trail.iter_mut().filter(|t| t.0 >= moment).for_each(|t| t.2 = true);
                (self.told, self.going, self.began) = (None, None, None);
                self.seen.clear();
            }
            return;
        }
        // (a picture's moment is known to a hundredth of a second or two: the mouse's way until well before it)
        let hand = self.drag.way(since, moment.checked_sub(Duration::from_millis(15)).unwrap_or(moment));
        // (what of it the map could go: none at its end)
        let could = self.within(View { by: v.by, at: (had.at.0 - v.by * hand.0, had.at.1 - v.by * hand.1) });
        let could = (could.at.0 - had.at.0).hypot(could.at.1 - had.at.1) / v.by;
        if could < LEFT_BEHIND * ui || went > (0.2 * could).min(4.0 * ui) {
            self.behind = None;
        } else if could >= FAR_BEHIND * ui || *self.behind.get_or_insert(moment) + TWICE <= moment {
            self.drag.not_the_map();
        }
    }

    /// This view at another zoom, the ground in the picture's middle the same.
    fn at_zoom(&self, v: View, by: f64) -> View {
        let middle = (self.size.0 / 2.0, self.size.1 / 2.0);
        let c = v.to_art(middle);
        View { by, at: (c.0 - by * middle.0, c.1 - by * middle.1) }
    }

    /// The zoom may be changing: the wheel turned or the zoom was seen to change a moment ago.
    pub fn zooming(&self, now: Instant) -> bool {
        let within = |t: Option<Instant>, ms: u64| t.is_some_and(|t| now.saturating_duration_since(t) < Duration::from_millis(ms));
        within(self.wheeled, 1200) || within(self.zoomed, 600)
    }

    /// The zoom stands: not seen to change, nor set going by the wheel, in the last eighth of a second (three
    /// glances; a notch of the wheel takes the game under a tenth).
    pub fn zoom_stands(&self, now: Instant) -> bool {
        !self.zoomed.is_some_and(|t| now.saturating_duration_since(t) < Duration::from_millis(125))
    }

    /// How long before the screen's frame a turn begins with the pins are put where the stick had the map, once it is used (the next
    /// comes `each` later): that next one shows them, beside the map of its own moment. A picture taken `SHOWN` after a frame has
    /// the map where the stick had it its lag before.
    pub fn ahead(&self, each: Duration) -> Option<Duration> {
        self.stick.since?;
        let pace = &self.stick.pace;
        // (by the kind of pictures that has told its lag more surely)
        let exact = pace.unsure[1][1] < pace.unsure[2][2];
        let lag = self.drag.lag(exact).as_secs_f64() - pace.off(if exact { 1 } else { 2 });
        Some(Duration::from_secs_f64((lag - SHOWN - each.as_secs_f64()).clamp(0.0, 0.05)))
    }

    /// How long before a picture's time the mouse was where its map shows it, as learned, a look's and a glance's
    /// (for the trace).
    pub fn lags(&self) -> (Duration, Duration) {
        (self.drag.lag(true), self.drag.lag(false))
    }

    /// A view kept where the game keeps its map: no edge of the map inside the picture.
    fn within(&self, v: View) -> View {
        let Some((left, top, right, bottom)) = self.ends.filter(|_| !self.past) else { return v };
        let hold = |at: f64, from: f64, to: f64, across: f64| {
            let most = to - v.by * across;
            if most >= from { at.clamp(from, most) } else { at }
        };
        View { by: v.by, at: (hold(v.at.0, left, right, self.size.0), hold(v.at.1, top, bottom, self.size.1)) }
    }

    /// The view told last, gone on with the mouse between two moments (`on_past`).
    fn on(&self, from: View, since: Instant, to: Instant) -> View {
        self.on_past(from, since, to).0
    }

    /// The view told last, gone on with the mouse between two moments and held at the map's ends, and how far past
    /// them the mouse is then (`over`). A drag begins with the map where it stands: what the one before went past the
    /// end is forgotten.
    fn on_past(&self, from: View, since: Instant, to: Instant) -> (View, (f64, f64)) {
        let v = self.within(from);
        if self.ends.is_none() || self.past {
            let way = self.way(since, to);
            return (View { by: v.by, at: (v.at.0 - v.by * way.0, v.at.1 - v.by * way.1) }, (0.0, 0.0));
        }
        let mut free = View { by: v.by, at: (v.at.0 + v.by * self.over.0, v.at.1 + v.by * self.over.1) };
        for (step, begins) in self.drag.steps(since, to) {
            if begins {
                free = self.within(free);
            }
            free.at = (free.at.0 - v.by * step.0, free.at.1 - v.by * step.1);
        }
        // (the stick's way: past the map's end it is the game's own pointer that goes on, slower, to the picture's edge
        // at most, and it comes back all of that before the map comes away from its end. Where the mouse had gone past it
        // does not count)
        let ui = self.ui.max(0.1);
        let most = (self.size.0 / 2.0 / POINTER * STICK * ui * v.by, self.size.1 / 2.0 / POINTER * STICK * ui * v.by);
        // (and two of the game's frames short of the middle it is taken to be there)
        let near = 2.0 * FRAME.as_secs_f64() * STICK * ui * v.by;
        let goes = |free: f64, end: f64, step: f64, most: f64| {
            let past = free - end;
            let left = (past.abs() - near).max(0.0);
            if past * step < 0.0 && step.abs() > left { end + step.signum() * (step.abs() - left) } else { end + (past + step).clamp(-most, most) }
        };
        let mut first = self.stick.since.is_some_and(|t| t >= since);
        for step in self.stick.steps(since, to, false) {
            if std::mem::take(&mut first) {
                free = self.within(free);
            }
            let (is, there) = (self.within(free), View { by: v.by, at: (free.at.0 - v.by * step.0, free.at.1 - v.by * step.1) });
            // (within its ends the map goes; past one it is as said)
            let way = |free: f64, end: f64, there: f64, most: f64| if free == end { there } else { goes(free, end, there - free, most) };
            free.at = (way(free.at.0, is.at.0, there.at.0, most.0), way(free.at.1, is.at.1, there.at.1, most.1));
            let is = self.within(free);
            free.at = (is.at.0 + (free.at.0 - is.at.0).clamp(-most.0, most.0), is.at.1 + (free.at.1 - is.at.1).clamp(-most.1, most.1));
        }
        let v = self.within(free);
        (v, ((free.at.0 - v.at.0) / v.by, (free.at.1 - v.at.1) / v.by))
    }

    /// A view read from a picture taken at `taken` (`exact`: by a look at the whole picture; else by a glance at its
    /// middle), had at `now`.
    pub fn view(&mut self, mut v: View, taken: Instant, now: Instant, exact: bool) {
        let ui = self.ui.max(0.1);
        let same = |a: f64, b: f64| (a / b - 1.0).abs() < 1e-6;
        // One that shows the map no later than the last taken in tells nothing new of a map that moves. Of one that
        // stands (nothing dragged since, not going, and where this one has it within a few pixels) a look older than
        // the last glance is still the better: the pins go where it has the map.
        let (thought, kind) = (self.drag.moment(taken, exact), usize::from(!exact));
        // (moved by the stick: its own views say how old its pictures are)
        let moment = if self.stick.since.is_some() { self.stick.pace.moment(thought, kind) } else { thought };
        if exact && self.zooms_not(v, moment) {
            (self.told, self.over, self.unsure) = (Some((v, moment)), (0.0, 0.0), (PLACED.0 * ui).powi(2));
            (self.turn.on, self.turn.about, self.zooms_until) = (None, None, None);
            return;
        }
        // (the map on its way to the zoom the wheel sent it to)
        if self.zooms_until.is_some_and(|t| moment < t) {
            if !self.turn.path.is_empty() {
                self.seen_zoomed(v, moment, now);
            }
            return;
        }
        self.turn.done();
        if exact {
            self.looks.push_back((v, moment, now));
            while self.looks.len() > 3 {
                self.looks.pop_front();
            }
        } else {
            if let (Some((was, when)), Some((told, _))) = (self.zoom_was, self.told)
                && same(was, v.by) && now.saturating_duration_since(when) < Duration::from_millis(100)
            {
                v = self.at_zoom(v, told.by);
            }
            if self.doubted(v, now) {
                return;
            }
        }
        // A look tells the zoom; a glance has the zoom it was given. While the map moves there is always a glance later
        // than the look: a map zoomed without the wheel (a controller, the map's own buttons) and dragged at once kept
        // the old zoom, the pins hundreds of pixels off at the corners, for as long as the hand moved (23 Dec 2026).
        // So where nothing has told the zoom since, the look's is taken, about the picture's middle, which the
        // glances have right.
        if exact && self.seen.back().is_some_and(|l| moment <= l.1) && self.zoom_of.is_none_or(|t| t < moment)
            && let Some((told, when)) = self.told.filter(|t| !same(t.0.by, v.by))
        {
            self.told = Some((self.at_zoom(told, v.by), when));
            let seen: VecDeque<_> = self.seen.iter().map(|h| (if same(h.0.by, told.by) { self.at_zoom(h.0, v.by) } else { h.0 }, h.1)).collect();
            (self.seen, self.settle, self.zoom_of, self.zoom_was, self.stirred) = (seen, None, Some(moment), Some((told.by, now)), Some(now));
            if (told.by / v.by - 1.0).abs() > ONE_ZOOM {
                self.zoomed = Some(now);
            }
            return;
        }
        // (the pins came up with the stick pushed, and this view says whether the map goes with it: they are put where it has the map,
        // and nobody saw them elsewhere)
        if let Some(goes) = self.answered(v, moment, now) {
            (self.asks, self.settle, self.over) = (None, None, (0.0, 0.0));
            (self.told, self.unsure) = (Some((v, moment)), ((if exact { PLACED.0 } else { PLACED.1 }) * ui).powi(2));
            if goes {
                // (from then on, whichever way it was turned meanwhile)
                (self.stick.before, self.stick.up) = (false, None);
                self.stick.goes_all_the_same();
                for way in 0..2 {
                    (self.stick.went[way], self.stick.gone[way]) = (true, true);
                    // (when it was let go or pushed anew since stays known: of a push that is over the next pair of views says nothing)
                    let goes = &mut self.stick.goes[way];
                    let since = goes.partition_point(|g| g.0 < moment);
                    goes.iter_mut().skip(since).for_each(|g| g.1 = true);
                    goes.insert(since, (moment, true));
                }
            }
        }
        // where the pins are, before what this view says
        self.foresee(now);
        let shown = self.at(now);
        self.left_behind(v, moment);
        let mut halts = self.halts_seen(v, moment);
        let mut says = self.stick_says(v, moment, exact);
        if self.asks.is_some() {
            says = [None, None];
        }
        if halts == Halts::AsForeseen && self.stands_unforeseen(v, moment, &says) {
            (halts, says) = (Halts::Changed, [None, None]);
        }
        if halts == Halts::Held {
            let push = self.stick.now();
            for (way, push) in [push.0, push.1].into_iter().enumerate() {
                says[way] = says[way].or((push != 0.0 && self.stick.goes_now(way)).then_some(false));
            }
        }
        if self.seen.back().is_some_and(|l| moment <= l.1) {
            if exact && !self.going() && self.way(moment.checked_sub(Duration::from_millis(60)).unwrap_or(moment), now) == (0.0, 0.0)
                && let (Some(is), Some((told, when))) = (self.at(now), self.told)
                && same(is.by, v.by)
                && (0.25..=STANDS * ui).contains(&((is.at.0 - v.at.0).hypot(is.at.1 - v.at.1) / v.by))
            {
                self.settle = Some(Settle::new((is.at.0 - v.at.0, is.at.1 - v.at.1), now));
                self.told = Some((View { by: told.by, at: v.at }, when));
                self.unsure = (PLACED.0 * ui).powi(2);
            }
            return;
        }
        // (the map seen to stand though the stick is pushed, or to go with it after all, across or down: that way it is
        // where this view has it, and goes on from there as it was seen to)
        let turned = says != [None, None];
        if turned && let Some((had, when)) = self.told.filter(|t| same(t.0.by, v.by)) {
            let (is, past) = self.on_past(had, when, moment);
            self.told = Some((View { by: v.by, at: (if says[0].is_some() { v.at.0 } else { is.at.0 }, if says[1].is_some() { v.at.1 } else { is.at.1 }) }, moment));
            self.over = (if says[0].is_some() { 0.0 } else { past.0 }, if says[1].is_some() { 0.0 } else { past.1 });
            self.unsure = self.unsure.max((PLACED.1 * ui).powi(2));
            for (way, goes) in says.into_iter().enumerate().filter_map(|(way, says)| Some((way, says?))) {
                self.stick.stood[way] = 0.0;
                if goes {
                    (self.stick.before, self.stick.up) = (false, None);
                    self.stick.goes_all_the_same();
                    self.stick.came.again += 1;
                    if let Some(stood) = self.stick.goes[way].back().filter(|g| !g.1) {
                        self.stick.came.stands.push(1000.0 * moment.saturating_duration_since(stood.0).as_secs_f64());
                    }
                } else {
                    self.stick.came.stood += 1;
                    // (and the marks it was taken to go by there may be what stopped it)
                    let is = v.to_art((self.size.0 / 2.0, self.size.1 / 2.0));
                    self.passed.1.retain(|m| (m.0 - is.0).hypot(m.1 - is.1) > SNAPS * ui * v.by);
                }
                self.stick.pace.seen.clear();
                if self.stick.goes_now(way) != goes {
                    self.stick.goes[way].push_back((moment, goes));
                }
            }
        }
        let is_past = self.told.filter(|t| same(t.0.by, v.by)).map(|(had, when)| self.on_past(had, when, moment));
        let at_end = self.over != (0.0, 0.0) || is_past.is_some_and(|p| p.1 != (0.0, 0.0));
        if let Some(hand) = self.drag.view(v, taken, exact, at_end) {
            // (the map at its end stands too while the mouse goes on, and while it comes back from past it: that is
            // the map all the same)
            let far = |a: View, b: View| (a.at.0 - b.at.0).hypot(a.at.1 - b.at.1) / v.by > 0.5 * hand.0.hypot(hand.1);
            let would = self.within(View { by: v.by, at: (v.at.0 - v.by * hand.0, v.at.1 - v.by * hand.1) });
            let came = is_past.is_none_or(|(is, over)| {
                far(self.within(View { by: v.by, at: (is.at.0 + v.by * (over.0 + hand.0), is.at.1 + v.by * (over.1 + hand.1)) }), is)
            });
            if far(would, v) && came {
                self.drag.not_the_map();
            }
        }
        // (a view with the map's edge inside the picture: the ends are not what we think)
        if let Some((left, top, right, bottom)) = self.ends {
            let past = (left - v.at.0).max(top - v.at.1).max(v.at.0 + v.by * self.size.0 - right).max(v.at.1 + v.by * self.size.1 - bottom);
            // (by two looks one after the other: a single one, of a picture with next to nothing on it, had Astra's map
            // 66 px past an end it was at, and nothing was held there from then on)
            let is = past > 4.0 * v.by * ui && right - left >= v.by * self.size.0 && bottom - top >= v.by * self.size.1;
            if exact {
                self.past |= is && self.past_once;
                self.past_once = is;
            }
        }
        let lately = moment.checked_sub(Duration::from_millis(250)).unwrap_or(moment);
        let by_mouse = self.drag.way(lately, now) != (0.0, 0.0);
        let by_stick = self.stick.way(lately, now, false) != (0.0, 0.0);
        if by_stick && !by_mouse && !at_end && !turned && self.stick.came.off.len() < 20_000 && let Some((is, _)) = is_past {
            let off = ((v.at.0 - is.at.0) / v.by, (v.at.1 - is.at.1) / v.by);
            self.stick.came.off.push(off.0.hypot(off.1) / ui);
            // (the map goes the other way than the picture over it)
            let (hand, each) = (self.stick.way(moment.checked_sub(Duration::from_millis(10)).unwrap_or(moment), moment, false), 0.01);
            let fast = hand.0.hypot(hand.1) / each;
            if fast > 0.6 * STICK * ui {
                self.stick.came.late.push((off.0 * hand.0 + off.1 * hand.1) / each / (fast * fast) * 1000.0);
            }
        }
        // Not dragged by the mouse nor pushed by the stick, and yet moved (the keys, another controller): how fast,
        // against a view a tenth of a second older or more (two a glance apart are a pixel or two off each, which is a
        // speed of its own). Under 40 px a second (1080p) it stands; and it has stopped when the last two show it
        // standing where it would have gone on.
        let was_going = self.going;
        let since = |h: &(View, Instant)| moment.saturating_duration_since(h.1).as_secs_f64();
        let base = self.seen.iter().rev().find(|h| since(h) >= 0.09).filter(|h| !by_mouse && !by_stick && same(h.0.by, v.by) && since(h) < 0.5);
        self.going = base.and_then(|had| {
            let dt = since(had);
            let speed = ((v.at.0 - had.0.at.0) / dt, (v.at.1 - had.0.at.1) / dt);
            let fast = speed.0.hypot(speed.1) / v.by;
            // (of late: against the last view when the map would have gone far enough since to tell, else the oldest
            // of the last tenth of a second)
            let last = self.seen.back().filter(|l| since(l) >= 0.02 && fast * since(l) >= 4.0 * ui);
            let late = last.or(self.seen.iter().find(|l| since(l) <= 0.1)).or(self.seen.back()).filter(|l| same(l.0.by, v.by) && since(l) >= 0.02)?;
            let (step, due) = ((v.at.0 - late.0.at.0).hypot(v.at.1 - late.0.at.1) / v.by, fast * since(late));
            (fast >= 40.0 * ui && fast * dt >= 3.0 * ui && !(due >= 4.0 * ui && step < 0.3 * due)).then_some(match was_going {
                Some(w) => (0.7 * speed.0 + 0.3 * w.0, 0.7 * speed.1 + 0.3 * w.1),
                None => speed,
            })
        });
        // (the first view to show a speed only says the map may be moving: gone on at from the second)
        if self.going.is_some() && was_going.is_none() && !self.may_go {
            (self.going, self.may_go, self.stirred) = (None, true, Some(now));
        } else {
            self.may_go = false;
        }
        // (against the last view, or against where the wheel has sent the map when there is none since)
        if let Some(had) = self.seen.back().map(|h| h.0).or(self.told.map(|t| t.0)) {
            // (after the right stick the zoom is known to where the game asked for it last, a few in a hundred at most:
            // the first look sets that right, and it is the same zoom)
            let one = if self.turned.is_some_and(|t| now.saturating_duration_since(t) < Duration::from_millis(400)) { 0.05 } else { ONE_ZOOM };
            if exact && self.turned.is_some() && self.stick.came.told != self.turned {
                self.stick.came.told = self.turned;
                self.stick.came.zooms.push(100.0 * (had.by / v.by - 1.0));
            }
            if (had.by / v.by - 1.0).abs() > one {
                (self.zoomed, self.stirred) = (Some(now), Some(now));
            } else if same(had.by, v.by) && self.seen.back().is_some() && (v.at.0 - had.at.0).hypot(v.at.1 - had.at.1) / v.by > 1.5 * ui {
                self.stirred = Some(now);
            }
        }
        if exact || self.told.is_some_and(|t| !same(t.0.by, v.by)) {
            self.zoom_of = Some(moment);
        }
        // (the first look after the right stick, which only sets the zoom right: how far past its end the map was pushed,
        // or the pointer put, stays)
        let kept = if self.turned.is_some_and(|t| now.saturating_duration_since(t) < Duration::from_millis(400)) && self.told.is_some_and(|t| !same(t.0.by, v.by) && (t.0.by / v.by - 1.0).abs() <= 0.05) {
            self.at_its_end(v, self.over)
        } else {
            (0.0, 0.0)
        };
        // (a drag found not to be the map's, or to be its after all: from where the pins had gone with the mouse, back to the map)
        let stopped_short = (turned || halts != Halts::AsForeseen || self.drag.not_the_map || self.told.is_none()) && shown.zip(self.at(now)).is_some_and(|(a, b)| same(a.by, b.by) && (a.at.0 - b.at.0).hypot(a.at.1 - b.at.1) / a.by > 0.5);
        let (before, plain_before, ongoing) = if stopped_short { (shown, None, None) } else { (self.at(now), self.place(now), self.settle) };
        // (and how fast the map goes by the stick, once where the pins were is had: what it changes is let in with the rest)
        if self.stick.since.is_some() && !by_mouse && !at_end && !turned {
            self.stick.paced(v.to_art((self.size.0 / 2.0, self.size.1 / 2.0)), v.by, thought, kind, ui);
        } else {
            self.stick.pace.seen.clear();
        }
        let moving = by_mouse || by_stick || was_going.is_some() && self.going.is_some();
        let placed = (if exact { PLACED.0 } else { PLACED.1 } * ui).powi(2);
        let mut over = (0.0, 0.0);
        self.told = Some(match self.told.filter(|t| same(t.0.by, v.by)) {
            Some((had, when)) => {
                // where the map is taken to be at the picture's moment: gone on with the mouse, and at the speed it had
                let (rest, past) = self.on_past(had, when, moment);
                // (the mouse past the end, and the map at it as it should be: how far past stays as it was. The map
                // seen away from the end: the mouse is not past it, or by less)
                let at_end = |past: f64, v: f64, at: f64| past != 0.0 && (v - at).abs() / rest.by <= AT_END * ui;
                let held = (at_end(past.0, v.at.0, rest.at.0), at_end(past.1, v.at.1, rest.at.1));
                if self.drag.dragging() || self.drag.released.is_some_and(|r| moment < r) || self.stick.since.is_some() {
                    over = (if held.0 { past.0 } else { 0.0 }, if held.1 { past.1 } else { 0.0 });
                }
                let mut there = rest;
                if let Some(speed) = was_going {
                    let dt = moment.saturating_duration_since(when).as_secs_f64().min(GOES_ON);
                    there = self.within(View { by: there.by, at: (there.at.0 + speed.0 * dt, there.at.1 + speed.1 * dt) });
                }
                let apart = |held: bool, past: f64, v: f64, at: f64| if held { 0.0 } else { (v - at) / there.by - past };
                let apart = (apart(held.0, past.0, v.at.0, there.at.0), apart(held.1, past.1, v.at.1, there.at.1));
                let far = apart.0.hypot(apart.1);
                if moving {
                    // by how much each can be trusted: the view less the faster the map was going at its moment
                    // (A picture of a moment well after the button was let go is of the map standing, however fast the
                    // hand had been going: the game's map stops with the button. Taken as of a map still moving, for
                    // as long as the mouse's way a moment before reached into the stroke, the first views after a
                    // stroke let go on the move set nothing right, and the pins, 5 to 20 px from where the map had
                    // stopped, were on it a fifth of a second later.)
                    let stopped = !self.drag.dragging() && self.drag.released.is_some_and(|r| moment >= r + STOPPED);
                    let speed = if by_stick && !by_mouse { self.stick.speed_about(moment) } else if stopped { 0.0 } else if by_mouse { self.drag.speed_about(moment) } else { was_going.map_or(0.0, |s| s.0.hypot(s.1) / v.by) };
                    let since = self.seen.back().map_or(0.0, |l| moment.saturating_duration_since(l.1).as_secs_f64().min(0.5));
                    // (the mouse's own way is exact; a speed told from views is a guess at where the map went, and so is
                    // the stick's until they have told it)
                    self.unsure += DRIFTS * ui * ui * since + if by_mouse { 0.0 } else { (if by_stick { self.stick.pace.unsure[0][0].sqrt() } else { GUESSED } * speed * since).powi(2) };
                    let noise = (if by_stick && !by_mouse && !exact { self.stick.even.timed() } else { TIMED } * speed).powi(2) + placed;
                    // (gone on from a mark since the last view: when, is known to a frame of the game's or two)
                    if by_stick && self.stick.halts.iter().any(|h| h.to.is_some_and(|t| t > when && t <= moment)) {
                        self.unsure += (HALTS_END * STICK * ui).powi(2);
                    }
                    // (the first view of the map standing after a stroke let go on the move: how far past the map
                    // the pins were, along the way the hand was going, is how much longer before the button was let
                    // go the map took its last step)
                    if speed == 0.0
                        && let Some((when, was)) = self.let_go.filter(|l| by_mouse && moment > l.0)
                    {
                        self.let_go = None;
                        let fast = was.0.hypot(was.1);
                        let past = (apart.0 * was.0 + apart.1 * was.1) / fast;
                        if far <= FAR.0 * ui && now.saturating_duration_since(when) < Duration::from_millis(600) {
                            self.lost = (self.lost + 0.2 * past / fast).clamp(-LOST_AT_FIRST, 0.02);
                        }
                    }
                    // (by the stick the map loses some of its way at times: with the pointer drawn onto a mark it stands
                    // for a tenth of a second, and most views that say so come once it goes on again. How uneven the
                    // pictures' moments are is known, and one view well past that, or two in a row past most of it, are
                    // the map: in a made-up game with marks on the way the pins were 16 px off in the middle, not 76)
                    if by_stick && !by_mouse {
                        let one = if exact { UNEVEN } else { self.stick.even.one() } * speed + 2.0 * ui;
                        let lost = if far > 2.5 * one { apart } else { (0.0, 0.0) };
                        let gate = far > 4.0 * one || lost.0 * self.stick.lost.0 + lost.1 * self.stick.lost.1 > 0.0;
                        self.stick.lost = lost;
                        if gate {
                            self.unsure = self.unsure.max(4.0 * noise);
                        }
                    }
                    if far > FAR.0 * ui + FAR.1 * speed {
                        self.unsure = noise;
                        (v, moment)
                    } else {
                        let take = self.unsure / (self.unsure + noise);
                        self.unsure *= 1.0 - take;
                        // (still past the end by some, each way)
                        let set = |held: bool, past: f64, apart: f64, at: f64, over: &mut f64, end: fn(View) -> f64| {
                            let free = past + take * apart;
                            if held || past == 0.0 {
                                return at + if held { 0.0 } else { free * there.by };
                            }
                            let to = end(self.within(View { by: there.by, at: (there.at.0 + free * there.by, there.at.1 + free * there.by) }));
                            *over = free - (to - at) / there.by;
                            to
                        };
                        let at = (set(held.0, past.0, apart.0, there.at.0, &mut over.0, |v| v.at.0), set(held.1, past.1, apart.1, there.at.1, &mut over.1, |v| v.at.1));
                        (View { by: there.by, at }, moment)
                    }
                } else if exact || (v.at.0 - rest.at.0).hypot(v.at.1 - rest.at.1) / v.by > STANDS * ui {
                    // a map that stands: where the look has it; a glance only when it is clearly elsewhere
                    self.unsure = placed;
                    (v, moment)
                } else {
                    (rest, moment)
                }
            }
            None => {
                self.unsure = placed;
                over = kept;
                (v, moment)
            }
        });
        self.over = over;
        // what that set right is let in over a few frames: the pins go there, they do not leap (unless it is far,
        // or another zoom). A view that sets nothing right leaves what is being let in to its own time: begun anew
        // at every view, with a glance every 25 ms saying the same again, what the first one set right took a sixth
        // of a second to come in, not `SETTLES`.
        self.settle = None;
        self.foresee(now);
        if let (Some(b), Some(a)) = (before, self.place(now))
            && same(b.by, a.by)
        {
            let unmoved = plain_before.is_some_and(|p| same(p.by, a.by) && (p.at.0 - a.at.0).hypot(p.at.1 - a.at.1) / a.by < 0.5);
            let off = (b.at.0 - a.at.0, b.at.1 - a.at.1);
            // (pushed a moment ago, though the map stands: the pins may be waiting 200 px ahead of it, and go back from there.
            // They leapt, a quarter of a second into a stop, when that way was too far to be let in)
            let waits = self.stick.since.is_some() && self.stick.pushed_since(lately);
            if unmoved {
                self.settle = ongoing;
            } else if (0.5..=FAR.0 * ui * if stopped_short || by_stick || waits { 5.0 } else { 1.0 }).contains(&(off.0.hypot(off.1) / a.by)) {
                self.settle = Some(self.let_in(off, a.by, now));
            }
        }
        self.seen.push_back((v, moment));
        while self.seen.front().is_some_and(|h| moment.saturating_duration_since(h.1) > Duration::from_millis(600)) {
            self.seen.pop_front();
        }
    }

    /// How what a view set right is let in: the pins were `off` from where they are to be (art px, at a zoom).
    fn let_in(&mut self, off: (f64, f64), by: f64, now: Instant) -> Settle {
        let mut settle = Settle::new(off, now);
        if self.stick.since.is_none() || self.drag.dragging() {
            return settle;
        }
        let (speed, times) = (self.stick.now(), self.stick.times());
        for (way, speed) in [speed.0, speed.1].into_iter().enumerate() {
            // (px a second, the way the picture goes over the map: the mouse would have to go the other)
            let (goes, off) = (-speed * times, settle.off[way] / by);
            let stands = !self.stick.goes_now(way);
            if !stands {
                self.stick.waits[way] = None;
            }
            if goes.abs() < 0.1 * STICK * self.ui.max(0.1) {
                continue;
            }
            if off * goes < 0.0 {
                settle.over[way] = (off.abs() / (CATCHES_UP * goes.abs())).clamp(SETTLES, WAITS);
            } else if !stands {
                settle.over[way] = (off.abs() / goes.abs()).clamp(SETTLES, WAITS);
                // (ahead of a map that stands at a mark for a moment they wait for it to go on. Taken back to it at once, and on with
                // it a tenth of a second later, they jumped at every mark not known: 15 times in 26 s of the owner's pushes)
                if let Some(h) = self.stick.halts.iter().rev().find(|h| h.at(now)) {
                    settle.from[way] = now.max(h.to.unwrap_or(h.may));
                }
            } else if self.stick.went[way] {
                let until = *self.stick.waits[way].get_or_insert(now) + Duration::from_secs_f64(WAITS);
                (settle.from[way], settle.over[way]) = (now.max(until), GOES_BACK);
            }
            // (a push the map never went with is a panel's of the game: back to it at once)
        }
        settle
    }

    /// A glance that has the map elsewhere than the looks do, of a map the looks have standing: not believed. A look
    /// reads the whole picture and is right to a pixel; a glance reads a small part of it, and has been wrong by a
    /// fifth and by a half of that part, 205 and 512 px, again and again with the looks saying where the map was in
    /// between (22 Dec 2026: the pins leapt there and back for as long as it lasted). So while the last two looks,
    /// both had in the last half second, have the map at one place and nothing has moved it since (no drag, no
    /// wheel, not going), a glance 24 px (1080p) and more from there, or at another zoom, is left out. A map set
    /// going by the stick is followed a look later for it: the looks show it move, and the glances are believed.
    fn doubted(&self, v: View, now: Instant) -> bool {
        let ui = self.ui.max(0.1);
        let mut last = self.looks.iter().rev();
        let (Some(a), Some(b)) = (last.next(), last.next()) else { return false };
        let ago = |t: Instant| now.saturating_duration_since(t);
        let fresh = ago(a.2) < Duration::from_millis(250) && ago(b.2) < Duration::from_millis(500);
        let stands = (a.0.by / b.0.by - 1.0).abs() < 1e-6 && (a.0.at.0 - b.0.at.0).hypot(a.0.at.1 - b.0.at.1) / a.0.by <= 1.5 * ui;
        let since = b.1.checked_sub(Duration::from_millis(60)).unwrap_or(b.1);
        let untouched = !self.drag.dragging() && self.going.is_none() && self.drag.way(since, now) == (0.0, 0.0) && !self.stick.pushed_since(since)
            && self.wheeled.is_none_or(|w| w < b.1);
        fresh && stands && untouched && ((v.by / a.0.by - 1.0).abs() > ONE_ZOOM || (v.at.0 - a.0.at.0).hypot(v.at.1 - a.0.at.1) / a.0.by > 24.0 * ui)
    }

    /// Where the map is taken to be at `now`: the view told last, gone on with the mouse since (and at the speed a
    /// map moved without it had), held at the map's ends.
    pub fn place(&self, now: Instant) -> Option<View> {
        let (told, when) = self.told?;
        let mut v = self.on(told, when, now);
        if let Some(speed) = self.going {
            let dt = now.saturating_duration_since(when).as_secs_f64().min(GOES_ON);
            v = self.within(View { by: v.by, at: (v.at.0 + speed.0 * dt, v.at.1 + speed.1 * dt) });
        }
        Some(v)
    }

    /// Where the pins are put at `now`: where the map is taken to be (`place`), with what the last view set right
    /// still being let in.
    /// Where the map is on its way to the zoom the wheel sent it to: `at` is where it is going.
    pub fn on_its_way(&self, now: Instant) -> Option<View> {
        let to = self.at(now)?;
        let Some((from, since)) = self.glide else { return Some(to) };
        let left = (-(now.saturating_duration_since(since).as_secs_f64() - GLIDES_AFTER).max(0.0) / GLIDES).exp();
        if left < 0.002 || (from.by / to.by - 1.0).abs() < 1e-6 {
            return Some(to);
        }
        let by = to.by * (from.by / to.by).powf(left);
        // (the ground under one spot of the picture stays under it: the corner goes evenly with the zoom)
        let gone = (from.by - by) / (from.by - to.by);
        Some(View { by, at: (from.at.0 + (to.at.0 - from.at.0) * gone, from.at.1 + (to.at.1 - from.at.1) * gone) })
    }

    /// The zoom is known at every moment: it stands, or the wheel is what changes it (`on_its_way`). Not so when a view
    /// showed another than was thought (a controller's zoom, the map's own buttons).
    pub fn zoom_known(&self, now: Instant) -> bool {
        self.zoom_stands(now) || self.zoomed.is_some() && (self.zoomed == self.turned || self.glide.is_some_and(|g| self.zoomed == Some(g.1)))
    }

    pub fn at(&self, now: Instant) -> Option<View> {
        let mut v = self.place(now)?;
        if let Some(off) = self.settle.map(|s| s.left(now)) {
            v.at = (v.at.0 + off.0, v.at.1 + off.1);
        }
        Some(v)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The pins go with the mouse from when the game takes up the drag (the mouse 5 px from where the button went
    /// down on the map, and half a frame): only its way with the button down from there, not one that went down on
    /// the game's own buttons, and not once two views have shown the map standing under it; and the pictures' lag
    /// behind the hand is told from the views.
    #[test]
    fn pins_over_a_dragged_map_go_with_the_mouse() {
        let t = Instant::now() + Duration::from_secs(5);
        let ms = |n: u64| t + Duration::from_millis(n);
        let near = |a: (f64, f64), b: (f64, f64)| (a.0 - b.0).abs() < 0.01 && (a.1 - b.1).abs() < 0.01;
        // the mouse goes right, 1 px a ms, the button down on the map from 100 ms to 300 ms
        let mut d = Drag::default();
        for n in (0..=400).step_by(10) {
            d.seen(ms(n), Some((1000 + n as i32, 500)), (100..=300).contains(&n), false);
        }
        // (told of every 10 ms: 10 px from the press at the first, which is where the map's way begins)
        assert!(near(d.way(ms(0), ms(400)), (190.0, 0.0)), "only while the button was down, from where the drag was taken up: {:?}", d.way(ms(0), ms(400)));
        assert!(near(d.way(ms(0), ms(113)), (0.0, 0.0)), "nothing before it");
        // a press let go within 5 px of where it went down moves nothing
        let mut c = Drag::default();
        for n in (0..=400).step_by(10) {
            c.seen(ms(n), Some((1000 + (n as i32 / 100).min(4), 500)), (100..=300).contains(&n), false);
        }
        assert_eq!(c.way(ms(0), ms(400)), (0.0, 0.0), "a click");
        assert!(near(d.way(ms(150), ms(175)), (25.0, 0.0)), "a part of it");
        assert!(near(d.way(ms(155), ms(162)), (7.0, 0.0)), "between two asks");
        // a button that went down on the game's own buttons drags nothing
        let mut d = Drag::default();
        for n in (0..=400).step_by(10) {
            d.seen(ms(n), Some((1000 + n as i32, 500)), (100..=300).contains(&n), n < 200);
        }
        assert_eq!(d.way(ms(0), ms(400)), (0.0, 0.0));
        // two things the mouse did at one moment are both counted
        let mut d = Drag::default();
        d.seen(ms(0), Some((-10, 0)), true, false);
        d.seen(ms(1), Some((0, 0)), true, false);
        d.seen(ms(10), Some((0, 0)), true, false);
        d.seen(ms(15), Some((10, 0)), true, false);
        d.seen(ms(15), Some((14, 0)), true, false);
        d.seen(ms(19), Some((20, 0)), true, false);
        assert!(near(d.way(ms(0), ms(19)), (20.0, 0.0)), "{:?}", d.way(ms(0), ms(19)));
        // the map 40 ms behind the hand in the pictures (the hand going faster and faster): the lag is told from the
        // views
        let hand = |n: f64| 0.002 * n * n;
        let mut d = Drag::default();
        for n in (0..=2000).step_by(5) {
            d.seen(ms(n), Some((1000 + hand(n as f64) as i32, 500)), n >= 100, false);
        }
        assert_eq!((d.lag(true), d.lag(false)), (Duration::from_millis(40), Duration::from_millis(40)), "until the views have said");
        for n in (200..=1900).step_by(100) {
            // a look's picture taken at n shows the map where the hand had it 50 ms before, a glance's 10 ms before
            d.view(View { by: 1.0, at: (-hand(n as f64 - 50.0), 0.0) }, ms(n), true, false);
            d.view(View { by: 1.0, at: (-hand(n as f64 + 20.0 - 10.0), 0.0) }, ms(n + 20), false, false);
        }
        assert_eq!((d.lag(true), d.lag(false)), (Duration::from_millis(50), Duration::from_millis(10)), "each kind's own");
        assert_eq!(d.moment(ms(1000), true), ms(950));
        assert!(d.dragging(), "a look after a glance shows the map further back than the glance did: that is not the map standing");
        // a button held and moved while the map stands: not the map
        let mut d = Drag::default();
        for n in (0..=1000).step_by(10) {
            d.seen(ms(n), Some((1000 + n as i32, 500)), n >= 100, false);
        }
        assert_eq!(d.view(View { by: 1.0, at: (0.0, 0.0) }, ms(300), true, false), None);
        assert_eq!(d.view(View { by: 1.0, at: (0.0, 0.0) }, ms(500), true, false), None, "once is not enough");
        assert!(d.view(View { by: 1.0, at: (0.0, 0.0) }, ms(700), true, false).is_some(), "twice in a row the hand went 200 px and the map stood");
        d.not_the_map();
        assert!(!d.dragging());
        assert_eq!(d.way(ms(0), ms(1000)), (0.0, 0.0));
    }

    /// By hand: a recording of the pins over Whisperwake's map (`Over::trace`: `full-map-trace.csv` and
    /// `full-map-views.csv` in `OW_IN`) told to the tracker anew, the mouse and the views as they came, and where it has
    /// the map at each line, into `OW_CSV` as the trace has it.
    #[test]
    #[ignore]
    fn a_recording_told_anew() {
        let dir = std::path::PathBuf::from(std::env::var("OW_IN").expect("OW_IN"));
        let read = |name: &str| -> Vec<Vec<f64>> {
            std::fs::read_to_string(dir.join(name)).unwrap().lines().map(|l| l.split(',').filter_map(|n| n.parse().ok()).collect()).collect()
        };
        let (lines, views) = (read("full-map-trace.csv"), read("full-map-views.csv"));
        let (first, t0) = (lines[0][0], Instant::now() + Duration::from_secs(5));
        let at = |ms: f64| t0 + Duration::from_secs_f64(((ms - first) / 1000.0).max(0.0));
        let region = &crate::world::REGIONS[1];
        let mut tracker = Tracker::default();
        tracker.of((3840, 2160), 2.0, region.map_ends());
        tracker.zooms(region.wheel_zooms());
        let (mut out, mut next, mut was, mut off_map) = (String::new(), 0, first, false);
        let mut held_before = false;
        for l in lines.iter().filter(|l| l.len() >= 26) {
            // (the map closed in between)
            if l[0] - was > 400.0 {
                tracker.forget();
            }
            let (held, p) = (l[9] == 1.0, (l[12] as i32, l[13] as i32));
            if held && !held_before {
                off_map = l[8] == 0.0;
            }
            tracker.mouse(at(l[0]), Some(p), held, off_map);
            if l[14] != 0.0 {
                tracker.wheel(at(l[0]), l[14] / 120.0, Some((l[12], l[13])));
            }
            while let Some(v) = views.get(next).filter(|v| v[0] <= l[0]) {
                tracker.view(View { by: v[3], at: (v[4], v[5]) }, at(v[0] - v[2]), at(l[0]), v[1] == 1.0);
                next += 1;
            }
            if let Some(v) = tracker.at(at(l[0])) {
                let rest = l[4..].iter().map(f64::to_string).collect::<Vec<_>>().join(",");
                let _ = std::fmt::Write::write_fmt(&mut out, format_args!("{},{:.6},{:.2},{:.2},{rest}\n", l[0], v.by, v.at.0, v.at.1));
            }
            (was, held_before) = (l[0], held);
        }
        std::fs::write(std::env::var("OW_CSV").expect("OW_CSV"), out).unwrap();
    }

    /// A made-up game for the tests, a millisecond at a time. Its map goes with the mouse while the button is down
    /// (taking the mouse's place once a frame of 8 ms, and taking up a drag at the first frame that finds the mouse
    /// 5 px from where the button went down, as the game does), or at a speed of its own (the stick), and stops at
    /// its ends, until the mouse is back where it was as the map stopped. A picture of it is taken every `every` ms, shows the map
    /// as it was `behind` ms before (a look's, a glance's; give or take 8), and its view is had `age` ms after it was
    /// taken; `glances`: they are glances (2 px of noise), else looks. The mouse is told of every 2 ms, and the pins
    /// are asked for every 17.
    struct Game {
        cursor: fn(f64) -> (f64, f64),
        down: fn(f64) -> bool,
        speed: fn(f64) -> (f64, f64),
        ends: Option<(f64, f64, f64, f64)>,
        by: f64,
        every: u64,
        age: u64,
        behind: (i64, i64),
        glances: bool,
        /// And looks every 110 ms, 150 old, beside the glances.
        looks_too: bool,
    }

    const SIZE: (usize, usize) = (1920, 1080);

    impl Game {
        /// For `ms` milliseconds: at each of the pins' frames, the moment (ms) and how far the pins' view is from the
        /// game's map then (px; x and y).
        fn run(&self, ms: u64) -> Vec<(u64, f64, f64)> {
            let t0 = Instant::now() + Duration::from_secs(5);
            let at = |n: u64| t0 + Duration::from_millis(n);
            let hold = |v: View| match self.ends {
                Some((l, t, r, b)) => View { by: v.by, at: (v.at.0.clamp(l, r - v.by * SIZE.0 as f64), v.at.1.clamp(t, b - v.by * SIZE.1 as f64)) },
                None => v,
            };
            let mut map = View { by: self.by, at: (2000.0, 2000.0) };
            let mut held: Option<((f64, f64), View)> = None;
            let mut pressed: Option<(f64, f64)> = None;
            let mut was: Vec<View> = vec![];
            let mut tracker = Tracker::default();
            tracker.of(SIZE, 1.0, self.ends);
            // views on their way: (had at, taken at, view, exact)
            let mut coming: Vec<(u64, u64, View, bool)> = vec![];
            let mut seed = 12345u64;
            let mut noise = move |span: f64| {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                ((seed >> 33) as f64 / (1u64 << 31) as f64 - 0.5) * 2.0 * span
            };
            let mut out = vec![];
            for n in 0..ms {
                let t = n as f64;
                // (where the button goes down)
                pressed = if (self.down)(t) { pressed.or(Some((self.cursor)(t))) } else { None };
                // the game's frame
                if n % 8 == 5 {
                    if (self.down)(t) {
                        let c = (self.cursor)(t);
                        if let Some((h, was)) = held {
                            map = hold(View { by: map.by, at: (was.at.0 - map.by * (c.0 - h.0), was.at.1 - map.by * (c.1 - h.1)) });
                        } else if pressed.is_some_and(|p| (c.0 - p.0).hypot(c.1 - p.1) >= 5.0) {
                            held = Some((c, map));
                        }
                    } else {
                        held = None;
                    }
                    let s = (self.speed)(t);
                    map = hold(View { by: map.by, at: (map.at.0 + s.0 * 0.008 * map.by, map.at.1 + s.1 * 0.008 * map.by) });
                }
                was.push(map);
                // the mouse, as it is heard
                if n % 2 == 0 {
                    let c = (self.cursor)(t);
                    tracker.mouse(at(n), Some((c.0.round() as i32, c.1.round() as i32)), (self.down)(t), false);
                }
                // pictures
                let take = |every: u64, age: u64, exact: bool, coming: &mut Vec<(u64, u64, View, bool)>, noise: &mut dyn FnMut(f64) -> f64| {
                    if n % every == 3 {
                        let shown = (n as i64 - if exact { self.behind.0 } else { self.behind.1 } - noise(8.0) as i64).clamp(0, n as i64) as usize;
                        let off = if exact { 0.5 } else { 2.0 };
                        let v = was[shown];
                        coming.push((n + age, n, View { by: v.by, at: (v.at.0 + noise(off) * v.by, v.at.1 + noise(off) * v.by) }, exact));
                    }
                };
                // (the picture is read every 110 ms and told from the last at once, before any look at it)
                if self.glances && n % 110 == 60 {
                    let last = was[was.len().saturating_sub(111)];
                    if (last.at.0 - map.at.0).hypot(last.at.1 - map.at.1) / map.by > 2.0 {
                        tracker.stir(at(n));
                    }
                }
                // (a glance only while the map moves or may be about to, as they are taken)
                if !self.glances || tracker.stirring(at(n)) {
                    take(self.every, self.age, !self.glances, &mut coming, &mut noise);
                }
                if self.glances && self.looks_too {
                    take(110, 150, true, &mut coming, &mut noise);
                }
                for (_, taken, v, exact) in coming.iter().filter(|c| c.0 == n) {
                    tracker.view(*v, at(*taken), at(n), *exact);
                }
                coming.retain(|c| c.0 > n);
                // the pins
                if n % 17 == 9
                    && let Some(v) = tracker.at(at(n))
                {
                    assert!((v.by / map.by - 1.0).abs() < 1e-9);
                    out.push((n, (v.at.0 - map.at.0) / map.by, (v.at.1 - map.at.1) / map.by));
                }
            }
            out
        }
    }

    fn worst(of: &[(u64, f64, f64)], from: u64, to: u64) -> f64 {
        of.iter().filter(|o| (from..to).contains(&o.0)).map(|o| o.1.hypot(o.2)).fold(0.0, f64::max)
    }

    /// The pins' biggest step from one frame to the next against the map's (px): a leap.
    fn leap(of: &[(u64, f64, f64)], from: u64, to: u64) -> f64 {
        of.windows(2).filter(|w| (from..to).contains(&w[1].0)).map(|w| (w[1].1 - w[0].1).hypot(w[1].2 - w[0].2)).fold(0.0, f64::max)
    }

    /// The frames between two moments, for a failing test's words: when, and how far off each way.
    fn show(of: &[(u64, f64, f64)], from: u64, to: u64) -> String {
        of.iter().filter(|o| (from..to).contains(&o.0)).map(|o| format!("{}: {:.1}, {:.1}", o.0, o.1, o.2)).collect::<Vec<_>>().join(" | ")
    }

    const STILL: fn(f64) -> (f64, f64) = |_| (0.0, 0.0);

    /// With no view to tell it anew (open water), the place goes on with the mouse for as long as it takes: all of
    /// the hand's way, not the last three seconds of it; against the map's end it stays there, and comes away with
    /// the next stroke back.
    #[test]
    fn a_place_no_view_tells_anew_keeps_all_of_the_hands_way() {
        let t0 = Instant::now() + Duration::from_secs(5);
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        // twelve seconds of strokes one way, 300 px each in 300 ms, one a second, the button let go once the hand
        // has stopped; a view only before the first
        let hand = |ms: u64| { let (k, u) = (ms / 1000, ms % 1000); 300.0 * k as f64 + (u.clamp(200, 500) - 200) as f64 };
        let down = |ms: u64| (150..=700).contains(&(ms % 1000));
        let mut tracker = Tracker::default();
        tracker.of(SIZE, 1.0, None);
        tracker.view(View { by: 2.0, at: (4000.0, 3000.0) }, at(0), at(0), true);
        for ms in (0..12_000).step_by(4) {
            tracker.mouse(at(ms), Some((100 + hand(ms) as i32, 500)), down(ms), false);
        }
        // (each stroke less what the mouse has gone when the drag is taken up: told of every 4 ms at 1 px a ms, it
        // is 8 px from the press when it has crossed, and 8, 12 and 16 px over the frame after that)
        let stroke = 300.0 - (8.0 * 4.0 + 12.0 * 4.0 + 16.0 * 0.4) / 8.4;
        let v = tracker.at(at(12_000)).unwrap();
        assert!((v.at.0 - (4000.0 - 2.0 * 12.0 * stroke)).abs() < 1.0 && (v.at.1 - 3000.0).abs() < 1e-9, "twelve strokes of 300 px: {v:?}");
        // against the map's end at 3000: four strokes take it there, eight more leave it there; then back
        let mut tracker = Tracker::default();
        tracker.of(SIZE, 1.0, Some((3000.0, 0.0, 20_000.0, 20_000.0)));
        tracker.view(View { by: 2.0, at: (5000.0, 3000.0) }, at(0), at(0), true);
        for ms in (0..12_000).step_by(4) {
            tracker.mouse(at(ms), Some((100 + hand(ms) as i32, 500)), down(ms), false);
            if ms % 1000 == 900 {
                let v = tracker.at(at(ms)).unwrap();
                let due = (5000.0 - 2.0 * stroke * (ms / 1000 + 1) as f64).max(3000.0);
                assert!((v.at.0 - due).abs() < 1.0, "after {} strokes: {v:?}, not {due}", ms / 1000 + 1);
            }
        }
        for ms in (12_000..15_000).step_by(4) {
            tracker.mouse(at(ms), Some((100 + hand(12_000) as i32 - hand(ms - 12_000) as i32, 500)), down(ms), false);
        }
        let v = tracker.at(at(15_000)).unwrap();
        assert!((v.at.0 - (3000.0 + 2.0 * 3.0 * stroke)).abs() < 1.0, "three strokes back from the end: {v:?}");
    }

    /// Strokes as the owner makes them (a third of a second, 1500 px a second on a 1080p picture, let go while the
    /// hand still moves), one after the other, with looks a tenth of a second apart and 150 ms old: the pins are
    /// within what the game's own frames make of that speed while the map moves (this game takes the mouse's place
    /// once a frame of 16 ms, takes up a drag a frame after the press and lets it go a frame before the release: 48 px
    /// at 1500 px a second; the owner's goes at 110 frames a second), and on the map within four tenths of a second of
    /// the button let go, which is as soon as two looks at the map standing can be had; they never leap.
    #[test]
    fn strokes_with_looks() {
        let game = Game {
            // every second: 300 ms of going right and down at 1500 px a second, then back the same way in the next
            cursor: |t| { let (k, u) = ((t / 1000.0).floor(), t % 1000.0); let w = (u.clamp(200.0, 500.0) - 200.0) * 1.5; if k % 2.0 == 0.0 { (500.0 + w, 400.0 + 0.4 * w) } else { (950.0 - w, 580.0 - 0.4 * w) } },
            down: |t| (200.0..=500.0).contains(&(t % 1000.0)),
            speed: STILL,
            ends: None,
            by: 0.8,
            every: 110,
            age: 150,
            behind: (45, 44),
            glances: false,
            looks_too: false,
        };
        let of = game.run(6000);
        for k in 0..6u64 {
            let s = k * 1000;
            assert!(worst(&of, s, s + 200) < 1.5, "at rest before stroke {k}: {:.1}", worst(&of, s, s + 200));
            // 1500 px a second: 24 px a frame of the game, 26 of the pins
            assert!(worst(&of, s + 200, s + 520) < 60.0, "during stroke {k}: {:.1}", worst(&of, s + 200, s + 520));
            // (the first picture taken after the button was let go is had a fifth of a second after it)
            assert!(worst(&of, s + 520, s + 800) < 50.0, "until a look has the map standing, after stroke {k}: {:.1}\n{}", worst(&of, s + 520, s + 800), show(&of, s + 480, s + 820));
            assert!(worst(&of, s + 900, s + 1000) < 1.5, "four tenths of a second after stroke {k}: {:.1}\n{}", worst(&of, s + 900, s + 1000), show(&of, s + 480, s + 1000));
            // (the map itself goes 24 px at one frame of its own, the pins 26 at each of theirs: against each other
            // they step by that; a leap is more)
            assert!(leap(&of, s + 520, s + 1000) < 12.0, "after stroke {k} the pins come onto the map, they do not leap: {:.1}", leap(&of, s + 520, s + 1000));
        }
    }

    /// The same strokes with glances as well (every 40 ms, 45 old): on the map within a fifth of a second of the
    /// button let go.
    #[test]
    fn strokes_with_glances() {
        let game = Game {
            cursor: |t| { let (k, u) = ((t / 1000.0).floor(), t % 1000.0); let w = (u.clamp(200.0, 500.0) - 200.0) * 1.5; if k % 2.0 == 0.0 { (500.0 + w, 400.0 + 0.4 * w) } else { (950.0 - w, 580.0 - 0.4 * w) } },
            down: |t| (200.0..=500.0).contains(&(t % 1000.0)),
            speed: STILL,
            ends: None,
            by: 0.8,
            every: 40,
            age: 45,
            behind: (45, 44),
            glances: true,
            looks_too: true,
        };
        let of = game.run(6000);
        for k in 0..6u64 {
            let s = k * 1000;
            assert!(worst(&of, s, s + 200) < 1.5, "at rest before stroke {k}: {:.1}\n{}", worst(&of, s, s + 200), show(&of, s, s + 200));
            assert!(worst(&of, s + 200, s + 520) < 60.0, "during stroke {k}: {:.1}", worst(&of, s + 200, s + 520));
            assert!(worst(&of, s + 700, s + 1000) < 12.0, "a fifth of a second after stroke {k}: {:.1}\n{}", worst(&of, s + 700, s + 1000), show(&of, s + 480, s + 1000));
            assert!(worst(&of, s + 860, s + 1000) < 1.5, "and where the looks have it after: {:.1}\n{}", worst(&of, s + 900, s + 1000), show(&of, s + 480, s + 1000));
            assert!(leap(&of, s + 520, s + 1000) < 12.0, "no leap after stroke {k}: {:.1}", leap(&of, s + 520, s + 1000));
        }
    }

    /// A drag the game's map does not take up (the button went down on something of the game's that is not known here):
    /// the pins go with the mouse for a tenth of a second or two and are back on the map, which never moved, while the
    /// button is still held; a map that is slow to take it up is gone on with once it is seen to move.
    #[test]
    fn a_map_that_does_not_go_is_left_where_it_is() {
        let t0 = Instant::now() + Duration::from_secs(5);
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        // (the mouse sets off as a hand does, 900 px to the right in 600 ms from 100 ms on, the button down until 1200)
        let hand = |ms: f64| { let u = ((ms - 100.0) / 600.0).clamp(0.0, 1.0); 900.0 * u * u * (3.0 - 2.0 * u) };
        // (and where the game is known to have something of its own at times: the pins never go off a map that stands)
        for (late, known) in [(None, false), (Some(420.0), false), (None, true), (Some(80.0), true)] {
            // the map stands, or stands until 420 ms and goes with the mouse from there
            let map = |ms: f64| 2000.0 - 2.0 * late.map_or(0.0, |l| hand(ms.max(l)) - hand(l));
            let mut tracker = Tracker::default();
            tracker.of(SIZE, 1.0, None);
            tracker.held_fast = known.then_some(((0, 0), [(400.0, 400.0, 600.0, 600.0), (0.0, 0.0, 1.0, 1.0)]));
            let v = |ms: f64| View { by: 2.0, at: (map(ms), 3000.0) };
            tracker.view(v(0.0), at(0), at(0), true);
            let (mut most, mut out) = (0.0f64, vec![]);
            for ms in 1..1200u64 {
                if ms % 2 == 0 {
                    tracker.mouse(at(ms), Some((500 + hand(ms as f64) as i32, 500)), ms >= 80, false);
                }
                // (a glance every 25 ms, had 40 after it was taken, of the map 40 before that)
                if ms > 80 && ms % 25 == 0 {
                    tracker.view(v(ms as f64 - 80.0), at(ms - 40), at(ms), false);
                }
                if ms % 8 == 0 {
                    let off = (tracker.at(at(ms)).unwrap().at.0 - map(ms as f64)).abs() / 2.0;
                    (most, _) = (most.max(off), out.push((ms, off)));
                }
            }
            let shown = out.iter().map(|o| format!("{}: {:.0}", o.0, o.1)).collect::<Vec<_>>().join(" ");
            assert!(most < if known && late.is_none() { 0.5 } else { 260.0 }, "{late:?}: {shown}");
            assert!(out.iter().filter(|o| o.0 >= if late.is_some() { 900 } else { 400 }).all(|o| o.1 < 3.0), "{late:?}: {shown}");
        }
    }

    /// A slow drag (150 px a second, held two seconds): the pins stay within a few pixels of the map all the way.
    #[test]
    fn a_slow_drag() {
        let game = Game {
            cursor: |t| (500.0 + 0.15 * (t.clamp(300.0, 2300.0) - 300.0), 400.0),
            down: |t| (300.0..=2300.0).contains(&t),
            speed: STILL,
            ends: None,
            by: 0.5,
            every: 110,
            age: 150,
            behind: (45, 44),
            glances: false,
            looks_too: false,
        };
        let of = game.run(3000);
        assert!(worst(&of, 0, 3000) < 7.0, "{:.1}", worst(&of, 0, 3000));
        assert!(worst(&of, 2600, 3000) < 1.5, "{:.1}", worst(&of, 2600, 3000));
    }

    /// The map dragged against its end: it stops there and the pins with it, though the mouse goes on; and both
    /// come away from the end when the mouse is back where it was as they stopped, not when it turns back.
    #[test]
    fn a_map_dragged_against_its_end() {
        let game = Game {
            // right 600 px in 400 ms (the map's left end comes after 250 px), then back left 600 px in 600 ms (350 to
            // where the map stopped)
            cursor: |t| if t < 600.0 { (500.0 + 1.5 * (t.clamp(200.0, 600.0) - 200.0), 400.0) } else { (1100.0 - (t.clamp(600.0, 1200.0) - 600.0), 400.0) },
            down: |t| (200.0..=1200.0).contains(&t),
            speed: STILL,
            // (the map starts at (2000, 2000) of the art, 0.8 art px a pixel: its left end 200 art px on)
            ends: Some((1800.0, 0.0, 9000.0, 9000.0)),
            by: 0.8,
            every: 110,
            age: 150,
            behind: (45, 44),
            glances: false,
            looks_too: false,
        };
        let of = game.run(1800);
        assert!(worst(&of, 200, 380) < 60.0, "to the end: {:.1}", worst(&of, 200, 380));
        // at the end: the mouse goes on 350 px, the map and the pins stand
        assert!(worst(&of, 420, 600) < 3.0, "at the end: {:.1}", worst(&of, 420, 600));
        assert!(worst(&of, 600, 920) < 3.0, "the mouse on its way back: {:.1}\n{}", worst(&of, 600, 920), show(&of, 380, 920));
        assert!(worst(&of, 920, 1200) < 45.0, "coming away from it: {:.1}\n{}", worst(&of, 920, 1200), show(&of, 900, 1220));
        assert!(worst(&of, 1550, 1800) < 1.5, "after: {:.1}\n{}", worst(&of, 1550, 1800), show(&of, 1180, 1800));
        // to and fro against it, fast, past it each time (as the owner drags): never far off, whichever pictures
        for (glances, every, age) in [(false, 110, 150), (true, 40, 45)] {
            let game = Game {
                cursor: |t| (900.0 - 400.0 * ((t.clamp(200.0, 3700.0) - 200.0) * std::f64::consts::TAU / 700.0).cos(), 400.0),
                down: |t| (200.0..=3700.0).contains(&t),
                speed: STILL,
                ends: Some((1800.0, 0.0, 9000.0, 9000.0)),
                by: 0.8,
                every,
                age,
                behind: (45, 44),
                glances,
                looks_too: glances,
            };
            let of = game.run(4300);
            assert!(worst(&of, 200, 3700) < 75.0, "to and fro: {:.1}\n{}", worst(&of, 200, 3700), show(&of, 200, 3700));
            assert!(worst(&of, 4100, 4300) < 1.5, "after it: {:.1}", worst(&of, 4100, 4300));
        }
        // a view with the map's edge inside the picture: the ends are not held any more
        let mut t = Tracker::default();
        t.of(SIZE, 1.0, Some((1800.0, 0.0, 9000.0, 9000.0)));
        let now = Instant::now() + Duration::from_secs(5);
        t.view(View { by: 0.8, at: (1700.0, 500.0) }, now, now, true);
        let (now, before) = (now + Duration::from_millis(110), now);
        assert_eq!(t.at(before).map(|v| v.at), Some((1800.0, 500.0)), "one alone is not believed");
        t.view(View { by: 0.8, at: (1700.0, 500.0) }, now, now, true);
        assert_eq!(t.at(now + Duration::from_millis(100)).map(|v| v.at), Some((1700.0, 500.0)));
    }

    /// A map moved without the mouse (the stick: 600 px a second for a second, then let go). With glances the pins
    /// stay within what it goes in a few frames once it is known to move (a fifth of a second), and overrun by what
    /// it goes in a tenth of a second when it stops; with looks alone they are a tenth of a second behind all the way;
    /// either way they are on the map soon after it stops.
    #[test]
    fn a_map_moved_by_the_stick() {
        let stick = |glances: bool| Game {
            cursor: |_| (500.0, 400.0),
            down: |_| false,
            speed: |t| if (500.0..1500.0).contains(&t) { (600.0, -200.0) } else { (0.0, 0.0) },
            ends: None,
            by: 0.8,
            every: if glances { 40 } else { 110 },
            age: if glances { 45 } else { 150 },
            behind: (45, 44),
            glances,
            looks_too: true,
        };
        let glances = stick(true).run(2500);
        assert!(worst(&glances, 900, 1500) < 30.0, "going steadily, with glances: {:.1}\n{}", worst(&glances, 800, 1500), show(&glances, 480, 1800));
        assert!(worst(&glances, 500, 900) < 140.0, "setting off, with glances: {:.1}\n{}", worst(&glances, 500, 800), show(&glances, 480, 1800));
        assert!(worst(&glances, 1500, 1700) < 80.0, "stopping, with glances: {:.1}\n{}", worst(&glances, 1500, 1700), show(&glances, 1480, 1800));
        assert!(worst(&glances, 1750, 2500) < 8.0, "a quarter of a second after it stops, with glances: {:.1}\n{}", worst(&glances, 1750, 2500), show(&glances, 1480, 2000));
        assert!(worst(&glances, 1850, 2500) < 1.5, "after, with glances: {:.1}\n{}", worst(&glances, 1850, 2500), show(&glances, 1480, 2000));
        assert!(worst(&glances, 2000, 2500) < 1.5, "and where the looks have it: {:.1}", worst(&glances, 2000, 2500));
        let looks = stick(false).run(2500);
        assert!(worst(&looks, 900, 1500) < 90.0, "going steadily, with looks: {:.1}\n{}", worst(&looks, 900, 1500), show(&looks, 480, 1700));
        assert!(worst(&looks, 2000, 2500) < 1.5, "after, with looks: {:.1}", worst(&looks, 2000, 2500));
    }

    /// The game's map moved by the controller's stick as its own script moves it (`MapCtrl`, build 4238634), on a 4K
    /// picture, a millisecond at a time: the engine asks for the stick 60 times a second; each of the game's frames the
    /// map goes by how far the stick is pushed, across and down each on its own; at its end the game's pointer goes on
    /// instead, and comes back first; and near a mark (36 units) the pointer is drawn onto it, during which the map
    /// stands, until the stick is next held otherwise. Its pictures come as they do in play: looks and glances so far
    /// apart, so old when they are had, showing the map 27 ms back, all of it uneven; a glance finds nothing when the
    /// pins were further than it can see.
    struct ByStick {
        stick: fn(f64) -> (f64, f64),
        ends: Option<(f64, f64, f64, f64)>,
        /// The pins are not told of those.
        blindly: bool,
        /// The game's frames a second.
        frames: f64,
        /// How far apart looks are, and glances (ms).
        looks: f64,
        glances: f64,
        /// Marks of the game's on the art, how near one draws the pointer (px of the 4K picture), how far from it the next does,
        /// and those the pins are told of.
        marks: Vec<(f64, f64)>,
        reach: f64,
        again: f64,
        /// It is the picture's middle that has to come so near, the pointer being back there at once (as recorded), not the
        /// pointer where the last mark left it.
        middle: bool,
        known: Vec<(f64, f64)>,
        /// Glances come as quickly as they can while the stick is pushed.
        quick: bool,
        /// The stick is another's between these moments (a panel of the game's is open).
        others: (f64, f64),
        /// The game's map comes up as this begins, and the pins are told so and how the stick is then (`Tracker::held`). While they
        /// are kept off, how far they are from it is no number.
        held: bool,
        /// When the pins come up (ms): nothing is told before.
        comes: u64,
        /// How uneven the pictures' moments are (ms, the usual deviation).
        uneven: f64,
        /// How many times as fast as its script says the map goes, and how old it is in its pictures (ms; the pins take it
        /// for 27 until they know better).
        fast: f64,
        old: f64,
        /// How long the map stands while the pointer is drawn onto a mark (ms).
        stands: f64,
        /// From when on (ms) it goes at another speed, and at which (as `fast`).
        then: Option<(f64, f64)>,
        /// The game says at its foot whether the stick is another's, as each look's picture has it (`Tracker::steers`); and from
        /// then on it is read to say so though the stick moves the map.
        says: bool,
        missed: f64,
        seed: u64,
    }

    /// The 4K picture, and how fast the map goes there.
    const BIG: (usize, usize) = (3840, 2160);

    impl ByStick {
        fn of(stick: fn(f64) -> (f64, f64)) -> ByStick {
            ByStick { stick, ends: None, blindly: false, frames: 120.0, looks: 59.0, glances: 45.0, marks: vec![], reach: 29.0, again: 29.0, middle: false, known: vec![], quick: false, held: false, comes: 0, others: (0.0, 0.0), uneven: 9.0, fast: 1.0, old: 27.0, stands: 120.0, then: None, says: false, missed: f64::INFINITY, seed: 1 }
        }

        /// For `ms` milliseconds, the tracker told of the stick (`told`) or not, as it was: at each frame of the screen,
        /// when, how far the pins are from the map (px of the 4K picture, x and y), and whether the map moves.
        fn run(&self, ms: u64, told: bool) -> Vec<(u64, f64, f64, bool)> {
            self.run_on(ms, told).0
        }

        /// The same, and where the map was at each of these frames (px of the 4K picture).
        fn run_on(&self, ms: u64, told: bool) -> (Vec<(u64, f64, f64, bool)>, Vec<(f64, f64)>) {
            let t0 = Instant::now() + Duration::from_secs(5);
            let at = |n: u64| t0 + Duration::from_millis(n);
            let (size, by) = ((BIG.0 as f64, BIG.1 as f64), 0.3125);
            let mut seed = self.seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
            let mut noise = move |span: f64| {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                ((seed >> 33) as f64 / (1u64 << 31) as f64 - 0.5) * 2.0 * span
            };
            let ends = self.ends.unwrap_or((-1e9, -1e9, 1e9, 1e9));
            let mut map = View { by, at: (2000.0, 2000.0) };
            // the engine's stick, the frame's; the game's pointer off the picture's middle (px); drawn onto a mark until
            // when, and what the stick was as the map stopped for it; the mark it was drawn onto last
            let (mut asked, mut next_ask) = ((0.0, 0.0), noise(8.0) + 8.0);
            let (mut next_frame, mut last_frame) = (3.0, 0.0);
            let mut pointer = (0.0f64, 0.0f64);
            let mut drawn: Option<(f64, (f64, f64))> = None;
            let mut on: Option<usize> = None;
            let mut was: Vec<View> = vec![];
            let (mut pins, mut thought): (Vec<View>, Option<View>) = (vec![], None);
            let mut tracker = Tracker::default();
            tracker.of(BIG, 2.0, self.ends.filter(|_| !self.blindly));
            tracker.marks(&Arc::new(self.known.clone()));
            if self.comes == 0 {
                tracker.view(map, at(0), at(0), true);
            }
            let mut coming: Vec<(u64, u64, View, bool)> = vec![];
            let (mut next_look, mut next_glance, mut next_pins, mut read) = (30.0, 40.0, 9.0, (0.0, 0.0));
            let (mut out, mut maps) = (vec![], vec![]);
            for n in 0..ms {
                let t = n as f64;
                if t >= next_ask {
                    (asked, next_ask) = ((self.stick)(t), next_ask + 1000.0 / 60.0);
                }
                if t >= next_frame {
                    let dt = (next_frame - last_frame) / 1000.0;
                    (last_frame, next_frame) = (next_frame, next_frame + 1000.0 / self.frames * (1.0 + noise(0.15)));
                    let s = crate::stick::pushes(asked);
                    if (self.others.0..self.others.1).contains(&t) {
                        // (the panel's)
                    } else if drawn.is_some_and(|d| t < d.0 || asked == d.1) && s != (0.0, 0.0) {
                        // (drawn onto a mark, or the stick held as it was since)
                    } else if s != (0.0, 0.0) {
                        drawn = None;
                        let near = POINTER * 2.0 * dt + 1.0;
                        // (down is on the art what up is on the stick)
                        let of = |s: f64, at: f64, off: f64, from: f64, to: f64, across: f64| {
                            let slack = s > 0.0 && at < to - by * across - 1.0 || s < 0.0 && at > from + 1.0;
                            let place = at + by * (across / 2.0 + off);
                            let inside = place >= from + by * across / 2.0 && place <= to - by * across / 2.0;
                            s != 0.0 && slack && inside && (off.abs() <= near || s * off > 0.0)
                        };
                        let ways = (of(s.0, map.at.0, pointer.0, ends.0, ends.2, size.0), of(-s.1, map.at.1, pointer.1, ends.1, ends.3, size.1));
                        let go = |goes: bool, s: f64, off: f64, half: f64| {
                            if goes && off.abs() <= near { 0.0 } else { (off + if goes { -s } else { s } * POINTER * dt).clamp(-half, half) }
                        };
                        pointer = (go(ways.0, s.0, pointer.0, size.0 / 2.0), go(ways.1, -s.1, pointer.1, size.1 / 2.0));
                        let step = 2.0 * STICK * self.then.filter(|c| t >= c.0).map_or(self.fast, |c| c.1) * dt * by;
                        if ways.0 {
                            map.at.0 = (map.at.0 + s.0 * step).clamp(ends.0, ends.2 - by * size.0);
                        }
                        if ways.1 {
                            map.at.1 = (map.at.1 - s.1 * step).clamp(ends.1, ends.3 - by * size.1);
                        }
                        let there = map.to_art((size.0 / 2.0 + pointer.0, size.1 / 2.0 + pointer.1));
                        let off = |m: &(f64, f64)| (m.0 - there.0).hypot(m.1 - there.1) / by;
                        if on.is_some_and(|m| off(&self.marks[m]) > self.again) {
                            on = None;
                        }
                        if on.is_none() && let Some(m) = self.marks.iter().position(|m| off(m) <= self.reach) {
                            (on, drawn) = (Some(m), Some((t + self.stands, asked)));
                            if !self.middle {
                                let p = map.to_screen(self.marks[m]);
                                pointer = (p.0 - size.0 / 2.0, p.1 - size.1 / 2.0);
                            }
                        }
                    } else {
                        drawn = None;
                    }
                }
                was.push(map);
                // the stick as it is read here, and the mouse, which lies still
                if self.held && n == self.comes.max(1) {
                    if n > 1 {
                        tracker.view(was[(n as f64 - 50.0 - self.old).max(0.0) as usize], at(n.saturating_sub(50)), at(n), true);
                    }
                    tracker.opened(at(n));
                }
                if told && n >= self.comes && n % 4 == 1 && (self.stick)(t) != read {
                    read = (self.stick)(t);
                    if self.held && n < self.comes + 4 {
                        tracker.held(at(n), read, (0.0, 0.0));
                    }
                    tracker.stick(at(n), read);
                }
                if n % 17 == 0 {
                    tracker.mouse(at(n), Some((900, 700)), false, false);
                }
                // pictures
                if n < self.comes {
                    (next_look, next_glance, next_pins) = (t + 30.0, t + 40.0, t + 9.0);
                    pins.push(map);
                    continue;
                }
                if t >= next_look {
                    next_look += self.looks * (1.0 + noise(0.25));
                    if self.says {
                        tracker.steers(Some(!(self.others.0..self.others.1).contains(&(t - self.old)) && t < self.missed), at(n));
                    }
                    let off = self.uneven * (noise(1.0) + noise(1.0) + noise(1.0));
                    let v = was[(t - self.old - off).clamp(0.0, t) as usize];
                    coming.push(((t + 92.0 + noise(18.0)) as u64, n, View { by, at: (v.at.0 + noise(1.0) * by, v.at.1 + noise(1.0) * by) }, true));
                }
                if t >= next_glance {
                    if tracker.stirring(at(n)) {
                        let quick = self.quick && tracker.pushed_lately(at(n));
                        next_glance += if quick { 20.0 } else { self.glances } * (1.0 + noise(0.25));
                        let off = self.uneven * (noise(1.0) + noise(1.0) + noise(1.0));
                        let v = was[(t - self.old - off).clamp(0.0, t) as usize];
                        // (looked for from where the map was thought to be)
                        let p = thought.unwrap_or(v);
                        if ((p.at.0 - v.at.0) / by).abs().max(((p.at.1 - v.at.1) / by).abs()) < 400.0 {
                            coming.push(((t + if quick { 27.0 + noise(7.0) } else { 42.0 + noise(12.0) }) as u64, n, View { by, at: (v.at.0 + noise(3.0) * by, v.at.1 + noise(3.0) * by) }, false));
                        }
                    } else {
                        next_glance += 5.0;
                    }
                }
                if n % 110 == 60 && was.len() > 111 {
                    let last = was[was.len() - 111];
                    if (last.at.0 - map.at.0).hypot(last.at.1 - map.at.1) / by > 4.0 {
                        tracker.stir(at(n));
                    }
                }
                for (_, taken, v, exact) in coming.extract_if(.., |c| c.0 <= n) {
                    tracker.view(v, at(taken), at(n), exact);
                }
                pins.push(tracker.at(at(n)).unwrap());
                thought = tracker.place(at(n));
                if t >= next_pins {
                    next_pins += 1000.0 / 60.0;
                    let (v, before) = (pins[n as usize], was[n.saturating_sub(17) as usize]);
                    let on = if tracker.asks(at(n)) { f64::NAN } else { 1.0 };
                    out.push((n, on * (v.at.0 - map.at.0) / by, on * (v.at.1 - map.at.1) / by, before.at != map.at));
                    maps.push((map.at.0 / by, map.at.1 / by));
                }
            }
            if told && self.seed == 1 {
                println!("{}", tracker.sticks_told().unwrap());
            }
            (out, maps)
        }
    }

    /// How far off the pins are over the frames in which the map moves or did a third of a second before: in the middle,
    /// at one frame in twenty, at the worst (px), and the biggest step they make against the map from one frame to the next.
    fn told_of(of: &[(u64, f64, f64, bool)]) -> [f64; 4] {
        let on: Vec<usize> = (1..of.len()).filter(|i| of[i.saturating_sub(20)..=*i].iter().any(|o| o.3)).collect();
        let mut off: Vec<f64> = on.iter().map(|i| of[*i].1.hypot(of[*i].2)).collect();
        off.sort_by(f64::total_cmp);
        let step = on.iter().map(|i| (of[*i].1 - of[*i - 1].1).hypot(of[*i].2 - of[*i - 1].2)).fold(0.0, f64::max);
        let at = |share: f64| off.get(((off.len() as f64 * share) as usize).min(off.len().saturating_sub(1))).copied().unwrap_or(0.0);
        [at(0.5), at(0.95), at(1.0), step]
    }

    /// A push: out over 90 ms, held until `to`, back over 60.
    fn push(t: f64, from: f64, to: f64) -> f64 {
        ((t - from) / 90.0).clamp(0.0, 1.0).min(((to + 60.0 - t) / 60.0).clamp(0.0, 1.0))
    }

    /// Pushes as people make them: all the way and let go; aslant; there and back; hardly; and round and round.
    const PUSHES: [(&str, fn(f64) -> (f64, f64)); 6] = [
        ("all the way, one a second and a half", |t| { let u = t % 1500.0; (push(u, 200.0, 1000.0) * if t % 3000.0 < 1500.0 { 1.0 } else { -1.0 }, 0.02 * (t / 90.0).sin()) }),
        ("aslant, a little uneven", |t| { let (u, k) = (t % 1500.0, 0.95 + 0.05 * (t / 70.0).sin()); (0.72 * k * push(u, 200.0, 1100.0), 0.69 * push(u, 230.0, 1080.0) * if t % 3000.0 < 1500.0 { 1.0 } else { -1.0 }) }),
        ("there and back at once", |t| { let u = t % 1600.0; (push(u, 200.0, 600.0) - push(u, 680.0, 1080.0), 0.0) }),
        ("half way", |t| { let u = t % 1500.0; (0.55 * push(u, 200.0, 1000.0), -0.2 * push(u, 200.0, 1000.0)) }),
        ("taps", |t| { let u = t % 500.0; (push(u, 100.0, 220.0) * if t % 1000.0 < 500.0 { 1.0 } else { -1.0 }, 0.0) }),
        ("round and round", |t| { let k = push(t, 200.0, 5400.0); (k * (t / 300.0).cos(), k * (t / 300.0).sin()) }),
    ];

    /// The pins over a map moved by the stick, told of the stick, against the way they went before (at the speed the last
    /// views had shown): at 60 and 120 of the game's frames a second, with pictures as often as in play and as when the
    /// PC is busy.
    #[test]
    fn a_map_goes_with_the_stick() {
        for (name, stick) in PUSHES {
            for (frames, looks, glances) in [(120.0, 59.0, 45.0), (60.0, 59.0, 45.0), (120.0, 83.0, 74.0)] {
                let mut all = [vec![], vec![]];
                for seed in 1..=6 {
                    let game = ByStick { frames, looks, glances, seed, ..ByStick::of(stick) };
                    for (told, all) in all.iter_mut().enumerate() {
                        all.push(game.run(6000, told == 1));
                    }
                }
                let [before, now] = all.map(|runs| {
                    let each: Vec<[f64; 4]> = runs.iter().map(|r| told_of(r)).collect();
                    let mean = |k: usize| each.iter().map(|e| e[k]).sum::<f64>() / each.len() as f64;
                    [mean(0), mean(1), each.iter().map(|e| e[2]).fold(0.0, f64::max), each.iter().map(|e| e[3]).fold(0.0, f64::max)]
                });
                println!("{name}, {frames} frames, looks {looks} glances {glances}: before {before:.0?}, now {now:.0?}");
                // (a frame of the game's at 60 a second is 32 px of the map's way, and the engine asks for the stick once in
                // 16.7 ms, which is as much again)
                let (most, step) = if frames > 100.0 { (32.0, 28.0) } else { (48.0, 45.0) };
                assert!(now[0] < 15.0 && now[1] < 30.0 && now[2] < most && now[3] < step, "{name}, {frames} frames: {now:.1?}");
                assert!(before[1] > 4.0 * now[1] && before[3] > 6.0 * now[3], "{name}: before {before:.1?}, now {now:.1?}");
            }
        }
    }

    /// How steadily the pins go with a map moved by the stick between two moments (px, 1080p): how far off they are in
    /// the middle and at one frame in twenty, over the frames in which the map moves; in how many of a hundred of those they
    /// step back against the map's way; and the biggest such step.
    fn steady(of: &(Vec<(u64, f64, f64, bool)>, Vec<(f64, f64)>), from: u64, to: u64) -> [f64; 4] {
        let (mut off, mut back) = (vec![], vec![]);
        for i in (1..of.0.len()).filter(|i| (from..to).contains(&of.0[*i].0) && of.0[*i].3) {
            let (o, was, m, m_was) = (of.0[i], of.0[i - 1], of.1[i], of.1[i - 1]);
            off.push(o.1.hypot(o.2) / 2.0);
            let (map, pins) = ((m.0 - m_was.0, m.1 - m_was.1), (m.0 - m_was.0 + o.1 - was.1, m.1 - m_was.1 + o.2 - was.2));
            let long = map.0.hypot(map.1);
            // (a map that goes: not the frame it sets off or stops in)
            if long > 6.0 {
                back.push((-(map.0 * pins.0 + map.1 * pins.1) / long / 2.0).max(0.0));
            }
        }
        off.sort_by(f64::total_cmp);
        let backs = back.iter().filter(|b| **b > 0.5).count();
        if off.is_empty() {
            return [0.0; 4];
        }
        [off[off.len() / 2], off[off.len() * 19 / 20], 100.0 * backs as f64 / back.len().max(1) as f64, back.iter().copied().fold(0.0, f64::max)]
    }

    /// As it was on the owner's PC (27 Dec 2026: 358 views in 20 s, the map 0.87 times as fast as its script says, its
    /// pictures some 15 ms younger than thought): the pins go with it, and not back and forth, once the first push has told
    /// how fast it goes; and as well as ever where the script is right.
    #[test]
    fn a_map_slower_than_its_script_goes_steadily() {
        for (what, fast, old, uneven) in [("as told", 1.0, 27.0, 3.0), ("slower, younger", 0.87, 12.0, 3.0), ("slower, older", 0.87, 42.0, 3.0), ("uneven, as told", 1.0, 27.0, 9.0), ("uneven, slower, younger", 0.87, 12.0, 9.0)] {
            for (name, stick) in PUSHES {
                let games: Vec<_> = (1..=12).map(|seed| ByStick { looks: 110.0, glances: 110.0, fast, old, uneven, seed, ..ByStick::of(stick) }.run_on(12_000, true)).collect();
                let of = |from: u64, to: u64| {
                    let runs = games.iter().map(|g| steady(g, from, to)).collect::<Vec<_>>();
                    let mean = |k: usize| runs.iter().map(|r| r[k]).sum::<f64>() / runs.len() as f64;
                    [mean(0), mean(1), mean(2), runs.iter().map(|r| r[3]).fold(0.0, f64::max)]
                };
                let (first, now) = (of(200, 1200), of(1200, 12_000));
                println!("STEADY {what}; {name}: at first {first:.1?}, then {now:.1?}");
                // (round and round for five seconds is one push)
                let most = if name == "round and round" || uneven > 5.0 { (5.0, 15.0) } else { (3.5, 13.0) };
                assert!(now[0] < most.0 && now[1] < most.1 && now[2] < 0.5, "{what}; {name}: {now:.1?}");
            }
        }
    }

    /// The map's speed by the stick is another than it was (it seems to go by how many frames a second the game draws): the
    /// pins have it after a few pushes, and as well as before.
    #[test]
    fn the_maps_speed_changes() {
        for (first, second) in [(1.0, 0.855), (0.855, 1.0), (0.855, 0.6), (0.6, 0.855), (1.0, 0.42)] {
            // (round and round for five seconds is over before the change)
            for (name, stick) in PUSHES.into_iter().filter(|p| p.0 != "round and round") {
                for marked in [false, true] {
                    let mut mean = [[0.0f64; 4]; 3];
                    for seed in 1..=8 {
                        let mut game = ByStick { frames: 117.0, looks: 110.0, glances: 110.0, fast: first, then: Some((12_000.0, second)), old: 12.0, uneven: 3.0, seed, ..ByStick::of(stick) };
                        if marked {
                            game.marks = strewn(&game, seed);
                        }
                        let run = game.run_on(30_000, true);
                        for (mean, (from, to)) in mean.iter_mut().zip([(4000, 12_000), (12_000, 18_000), (18_000, 30_000)]) {
                            for (m, o) in mean.iter_mut().zip(steady(&run, from, to)) {
                                *m += o / 8.0;
                            }
                        }
                    }
                    println!("CHANGE {first} to {second}{}; {name}: before {:.1} / {:.1}, just after {:.1} / {:.1}, later {:.1} / {:.1}", if marked { ", marks" } else { "" }, mean[0][0], mean[0][1], mean[1][0], mean[1][1], mean[2][0], mean[2][1]);
                    // (a speed held on to for good had them 15 to 45 px off in the middle from then on)
                    let most = if marked { (22.0, 80.0) } else { (4.0, 11.0) };
                    assert!(mean[2][0] < most.0 && mean[2][1] < most.1, "{first} to {second}, {marked}; {name}: {mean:.1?}");
                }
            }
        }
    }

    /// How the pins go on the screen while the stick is pushed, from a moment on (px, 1080p): how far off the map they are in
    /// the middle and at one frame in twenty; how far they go back against the stick, a second of it pushed; how often a
    /// second they jump (15 px back in one frame, or 30 more than the map's own step); and the biggest step back.
    fn jumpy(game: &ByStick, of: &(Vec<(u64, f64, f64, bool)>, Vec<(f64, f64)>), from: u64) -> [f64; 5] {
        let (mut off, mut back, mut on, mut most) = (vec![], 0.0, 0.0, 0.0f64);
        for i in 1..of.0.len() {
            let (t, o, was) = (of.0[i].0, of.0[i], of.0[i - 1]);
            let s = crate::stick::pushes((game.stick)(t as f64));
            let long = s.0.hypot(s.1);
            // (from a tenth of a second after it is pushed off, or the other way)
            let then = crate::stick::pushes((game.stick)(t.saturating_sub(100) as f64));
            if t < from || long < 0.2 || s.0 * then.0 + s.1 * then.1 < 0.5 * long * long {
                continue;
            }
            off.push(o.1.hypot(o.2) / 2.0);
            let (m, m_was) = (of.1[i], of.1[i - 1]);
            let step = ((m.0 + o.1 - m_was.0 - was.1) * s.0 - (m.1 + o.2 - m_was.1 - was.2) * s.1) / long / 2.0;
            let full = STICK * game.fast * long / 60.0;
            most = most.max(-step);
            if step < -2.0 {
                back += -step;
            }
            if step < -15.0 || step > full + 30.0 {
                on += 1.0;
            }
        }
        off.sort_by(f64::total_cmp);
        let secs = off.len().max(1) as f64 / 60.0;
        if off.is_empty() {
            return [0.0; 5];
        }
        [off[off.len() / 2], off[off.len() * 19 / 20], back / secs, on / secs, most]
    }

    /// Marks of the game's strewn over the ground a push goes over, as thick as the map was seen to stand in play: 26 times
    /// in 20 seconds of it (27 Dec 2026), one in 1260 px of its way that it comes within 29 px of.
    fn strewn(game: &ByStick, seed: u64) -> Vec<(f64, f64)> {
        let (mut at, mut from, mut to) = ((0.0f64, 0.0f64), (0.0f64, 0.0f64), (0.0f64, 0.0f64));
        for n in 0..12_000 {
            let s = crate::stick::pushes((game.stick)(n as f64));
            at = (at.0 + s.0 * 2.0 * STICK * game.fast / 1000.0, at.1 - s.1 * 2.0 * STICK * game.fast / 1000.0);
            (from, to) = ((from.0.min(at.0), from.1.min(at.1)), (to.0.max(at.0), to.1.max(at.1)));
        }
        let mut next = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
        let mut dice = || { next ^= next << 13; next ^= next >> 7; next ^= next << 17; (next >> 11) as f64 / (1u64 << 53) as f64 };
        let (wide, high) = (to.0 - from.0 + 800.0, to.1 - from.1 + 800.0);
        (0..(wide * high / (1260.0 * 58.0)) as usize)
            .map(|_| (from.0 - 400.0 + wide * dice(), from.1 - 400.0 + high * dice()))
            .filter(|p| p.0.hypot(p.1) > 60.0)
            .map(|p| (2000.0 + 0.3125 * (1920.0 + p.0), 2000.0 + 0.3125 * (1080.0 + p.1)))
            .collect()
    }

    /// Looking about on the map: a push of eight tenths of a second in one direction after the other.
    fn about(t: f64) -> (f64, f64) {
        let (n, u) = ((t / 1100.0).floor(), t % 1100.0);
        let (a, k) = (2.4 * n + 0.03 * (t / 60.0).sin(), push(u, 150.0, 950.0));
        (k * a.cos(), k * a.sin())
    }

    /// The game's marks draw its pointer onto them, and the map stands for that long: the pins go on past it until a view
    /// has shown that, and it goes on by then or soon after. (What they did: thrown back to where it stood, and on again.)
    #[test]
    fn the_pins_do_not_jump_at_the_marks() {
        for stands in [80.0, 120.0, 250.0, 500.0] {
            for (name, stick) in PUSHES.into_iter().chain([("looking about", about as fn(f64) -> (f64, f64))]) {
                let mut mean = [0.0f64; 5];
                for seed in 1..=10 {
                    let mut game = ByStick { frames: 117.0, looks: 110.0, glances: 110.0, fast: 0.855, old: 12.0, uneven: 3.0, stands, seed, ..ByStick::of(stick) };
                    game.marks = strewn(&game, seed);
                    let run = game.run_on(12_000, true);
                    let one = jumpy(&game, &run, 2000);
                    for (m, o) in mean.iter_mut().zip(one) {
                        *m += o / 10.0;
                    }
                }
                println!("MARKS {stands} ms; {name}: off {:.1} / {:.1}, px back a second {:.0}, jumps a second {:.2}, most back {:.0}", mean[0], mean[1], mean[2], mean[3], mean[4]);
                // (thrown back and on: 1.5 to 4.5 jumps a second, 45 to 145 px back a second, in all but the taps. Half a second
                // is three times as long as the game's map was ever recorded to stand, and as the pins take it to: they are
                // off again before it is, and back)
                let jumps = if stands > 300.0 { 1.0 } else { 0.5 };
                assert!(mean[3] < jumps && mean[2] < 40.0 && mean[4] < 30.0, "{stands} ms; {name}: {mean:.2?}");
            }
        }
    }

    /// Zoomed while the pins wait for a map that stands at a mark. By the wheel: they are on the map as it is then. (Where
    /// they waited was taken for where the map was, 200 to 320 px off until the next look.) By the right stick: they get no
    /// further from it on the screen than they were. (That grew with the zoom.)
    #[test]
    fn zoomed_while_the_pins_wait() {
        let t0 = Instant::now() + Duration::from_secs(5);
        let at = |n: u64| t0 + Duration::from_millis(n);
        let (by, middle) = (1.0 / (IDYLL.least * 2.4), (1920.0, 1080.0));
        // pushed at a tenth of a second, it stands from one second on
        let map = |n: u64| View { by, at: (2000.0 + by * 1.92 * (n.clamp(100, 1000) - 100) as f64, 2000.0) };
        let waiting = || {
            let mut t = Tracker::default();
            t.of(BIG, 2.0, None);
            t.view(map(0), at(0), at(0), true);
            t.stick(at(92), (1.0, 0.0));
            for n in (160..=1240).step_by(60) {
                t.view(map(n - 40), at(n), at(n + 90), true);
            }
            t
        };
        let apart = |t: &Tracker, n: u64, map: View| { let p = t.at(at(n)).unwrap().to_screen(map.to_art(middle)); (p.0 - middle.0).hypot(p.1 - middle.1) / 2.0 };
        let mut t = waiting();
        let waits = apart(&t, 1335, map(1335));
        assert!((60.0..250.0).contains(&waits), "they wait ahead of it: {waits:.0} px");
        t.wheel(at(1340), 3.0, Some(middle));
        let (zoom, ground) = (by / IDYLL.notch.powi(3), map(1340).to_art(middle));
        let zoomed = View { by: zoom, at: (ground.0 - zoom * middle.0, ground.1 - zoom * middle.1) };
        assert!(apart(&t, 1345, zoomed) < 4.0, "after the wheel: {:.0} px", apart(&t, 1345, zoomed));
        let mut t = waiting();
        t.turn(at(1335), (0.0, 1.0));
        for n in (1335..=1400).step_by(5) {
            t.turned(at(n));
        }
        let is = t.place(at(1400)).unwrap();
        assert!(by / is.by > 1.05, "zoomed: {:.2}", by / is.by);
        assert!(apart(&t, 1400, is) < waits + 8.0, "with the right stick: {:.0} px, before {waits:.0}", apart(&t, 1400, is));
    }

    /// The frames between two moments of a map moved by the stick, for a failing test's words.
    fn shown(of: &[(u64, f64, f64, bool)], from: u64, to: u64) -> String {
        of.iter().filter(|o| (from..to).contains(&o.0)).map(|o| format!("{}{}: {:.0},{:.0}", o.0, if o.3 { "" } else { " stands" }, o.1, o.2)).collect::<Vec<_>>().join(" | ")
    }

    fn worst_of(of: &[(u64, f64, f64, bool)], from: u64, to: u64) -> f64 {
        of.iter().filter(|o| (from..to).contains(&o.0)).map(|o| o.1.hypot(o.2)).fold(0.0, f64::max)
    }

    /// Pushed against the map's end and back: the pins stop with the map, stand with it while the game's own pointer
    /// goes on and comes back, and come away from the end when the map does.
    #[test]
    fn a_map_pushed_against_its_end() {
        for seed in 1..=8 {
            // left for a second: the end is 320 px on, there after a sixth of one; then right, the pointer first
            let game = ByStick {
                ends: Some((1900.0, -1e5, 1e5, 1e5)),
                seed,
                ..ByStick::of(|t| (push(t, 1700.0, 3600.0) - push(t, 500.0, 1500.0), 0.0))
            };
            let (before, now) = (game.run(4200, false), game.run(4200, true));
            println!("against its end: before {:.0?}, now {:.0?}", told_of(&before), told_of(&now));
            assert!(worst_of(&now, 500, 1700) < 45.0, "to its end, and standing there: {}", shown(&now, 500, 1700));
            assert!(worst_of(&now, 900, 1700) < 4.0, "standing at its end: {}", shown(&now, 850, 1700));
            assert!(worst_of(&now, 1700, 2350) < 4.0, "the pointer on its way back: {}", shown(&now, 1700, 2700));
            assert!(worst_of(&now, 2350, 3600) < 130.0, "coming away: {}", shown(&now, 2350, 3000));
            // (when the pointer is back is only known to a frame of the game's and one of its engine's asks)
            assert!(worst_of(&now, 2900, 3900) < 75.0, "and after: {}", shown(&now, 2800, 3900));
            assert!(worst_of(&now, 4000, 4200) < 3.0, "at rest: {}", shown(&now, 3800, 4200));
        }
        // whenever the pointer is back between two views: they never have a map that comes away from its end standing
        let pushes: [fn(f64) -> (f64, f64); 3] = [|t| (push(t, 1200.0, 2600.0) - push(t, 500.0, 1000.0), 0.0), |t| (push(t, 1060.0, 2600.0) - push(t, 500.0, 1000.0), 0.0), |t| (0.6 * push(t, 1200.0, 2600.0) - push(t, 500.0, 1000.0), 0.0)];
        for (seed, stick) in (11..=90).flat_map(|seed| pushes.map(|p| (seed, p))) {
            let now = ByStick { ends: Some((1900.0, -1e5, 1e5, 1e5)), frames: if seed % 2 == 0 { 120.0 } else { 60.0 }, seed, ..ByStick::of(stick) }.run(2700, true);
            assert!(worst_of(&now, 1100, 2600) < 130.0, "coming away, seed {seed}: {}", shown(&now, 1100, 2600));
        }
    }

    /// The game's pointer drawn onto marks on the way, the map standing a tenth of a second each time: no picture says so
    /// The game's map as it was recorded (27 Dec 2026): the stick pushed all the way for `ms`, a mark every quarter of a second
    /// to second beside the way or on it, now and then two close together, each reaching 36 px and holding the map for 145 ms
    /// and until the stick is next held otherwise. How far the pins are off it, in the middle and at one frame in twenty and in a
    /// hundred: told of the marks, of so many it has not beside them, and not of so many of its own (of ten each).
    fn at_marks(frames: f64, quick: bool, false_ones: u64, missed: u64, told: bool) -> (f64, f64, f64) {
        let stick = |t: f64| (0.975 + 0.025 * (t / 37.0).sin(), 0.06 * (t / 210.0).sin());
        let mut all = vec![];
        for seed in 1..=8u64 {
            let mut n = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
            let mut some = move |from: f64, to: f64| {
                n = n.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                from + (to - from) * (n >> 33) as f64 / (1u64 << 31) as f64
            };
            let (by, mut x, mut marks, mut known) = (0.3125, 900.0, vec![], vec![]);
            while x < 40_000.0 {
                let mark = |x: f64, y: f64| (2600.0 + by * x, 2337.5 + by * y);
                let here = mark(x, some(-60.0, 60.0));
                let beside = (some(0.0, 1.0) < 0.2).then(|| (here.0 + by * some(-50.0, 50.0), here.1 + by * some(-50.0, 50.0)));
                marks.extend(std::iter::once(here).chain(beside));
                known.extend(std::iter::once(here).chain(beside).filter(|_| some(0.0, 10.0) >= missed as f64));
                if some(0.0, 10.0) < false_ones as f64 {
                    known.push(mark(x + some(200.0, 300.0), some(-30.0, 30.0)));
                }
                x += some(500.0, 1900.0);
            }
            let game = ByStick { frames, looks: 110.0, glances: 45.0, uneven: 1.5, stands: 145.0, reach: 36.0, again: 72.0, middle: true, marks, known: if told { known } else { vec![] }, quick, seed, ..ByStick::of(stick) };
            all.extend(game.run(12_000, true).iter().filter(|o| o.0 > 1000).map(|o| o.1.hypot(o.2)));
        }
        all.sort_by(f64::total_cmp);
        let at = |share: f64| all[(all.len() as f64 * share) as usize];
        (at(0.5), at(0.95), at(0.99))
    }

    /// Told of the game's own marks the pins stand with the map at each of them and go on with it, at any of the game's speeds;
    /// told of some it has not, or not of some of its own, they are no worse than told of none.
    #[test]
    fn the_pins_stand_with_the_map_at_the_games_marks() {
        let before = at_marks(120.0, false, 0, 0, false);
        assert!(before.1 > 150.0, "not told of them: {before:.0?}");
        for (frames, quick, most, worst) in [(30.0, true, 65.0, 115.0), (60.0, true, 40.0, 90.0), (120.0, true, 32.0, 75.0), (120.0, false, 40.0, 125.0), (240.0, true, 28.0, 60.0)] {
            let now = at_marks(frames, quick, 0, 0, true);
            assert!(now.0 < 25.0 && now.1 < most && now.2 < worst, "{frames} frames, quick glances {quick}: {now:.0?}");
        }
        for (false_ones, missed) in [(5, 0), (0, 5)] {
            let now = at_marks(120.0, true, false_ones, missed, true);
            assert!(now.1 < before.1 - 30.0 && now.2 < before.2, "{false_ones} of ten false, {missed} missed: {now:.0?}, not told {before:.0?}");
        }
    }

    /// The map stands at a mark the pins are not told of (a player's own, a quest's), and the glances are as even as they were on
    /// the owner's PC: seen by two of them. Of all frames of pushes one in ten was 126 px off or more, and one in eight over a
    /// hundred, while glances were taken to be as uneven as looks. And they wait there for the map to go on: taken back to it at
    /// once they were less off, and jumped at each of them.
    #[test]
    fn a_stand_at_a_mark_not_told_of_is_soon_seen() {
        let (mut all, mut goes) = (vec![], [0.0f64; 5]);
        for (_, stick) in [PUSHES[0], PUSHES[1], PUSHES[5]] {
            for seed in 1..=8 {
                let mut game = ByStick { frames: 117.0, looks: 140.0, glances: 17.0, uneven: 1.0, stands: 160.0, reach: 36.0, again: 72.0, middle: true, quick: true, seed, ..ByStick::of(stick) };
                game.marks = strewn(&game, seed);
                let run = game.run_on(12_000, true);
                all.extend(run.0.iter().map(|r| r.1.hypot(r.2)));
                for (sum, one) in goes.iter_mut().zip(jumpy(&game, &run, 2000)) {
                    *sum += one / 24.0;
                }
            }
        }
        all.sort_by(f64::total_cmp);
        let far = all.iter().filter(|o| **o > 100.0).count() as f64 / all.len() as f64;
        assert!(all[all.len() * 9 / 10] < 120.0 && far < 0.115 && goes[2] < 20.0 && goes[3] < 0.5, "one in ten {:.0} px off, {:.1}% over 100 px; {:.0} px back a second, {:.2} jumps a second", all[all.len() * 9 / 10], 100.0 * far, goes[2], goes[3]);
    }

    /// A panel of the game's over the map has the stick while the map stands at one of its marks: the pins stay with the map
    /// (told of the mark they swung up to 190 px off it three times a second, for as long as the stick was pushed).
    #[test]
    fn a_panel_opened_at_a_mark_has_the_stick_to_itself() {
        let at = vec![(2606.0, 2337.5)];
        for seed in 1..=4 {
            let stick = |t: f64| (push(t, 600.0, 3600.0) * (0.95 + 0.03 * (t / 37.0).sin()), 0.0);
            let game = ByStick { others: (400.0, 5000.0), looks: 110.0, uneven: 1.5, stands: 145.0, reach: 36.0, again: 72.0, middle: true, marks: at.clone(), known: at.clone(), quick: true, seed, ..ByStick::of(stick) };
            let off: Vec<_> = game.run(4500, true).into_iter().filter(|o| (1200..3600).contains(&o.0)).collect();
            let wandered: f64 = off.windows(2).map(|w| (w[1].1 - w[0].1).hypot(w[1].2 - w[0].2)).sum();
            let most = off.iter().map(|o| o.1.hypot(o.2)).fold(0.0, f64::max);
            assert!(wandered < 250.0 && most < 80.0, "seed {seed}: {wandered:.0} px in all, {most:.0} px off at most");
        }
    }

    /// The map stands for good though the stick is pushed on, and at no mark: a panel of the game's has the stick, or the map is at
    /// an end the pins are not told of. They run on past it, once more at the most, and come back to it. (Taken anew each time to
    /// stand at a mark not known, for as long as at one, they swung 110 to 190 px off it for as long as the stick was pushed.)
    #[test]
    fn a_map_that_stands_for_good_is_not_run_on_from_for_ever() {
        let stick = |t: f64| (push(t, 600.0, 5600.0) * (0.95 + 0.03 * (t / 37.0).sin()), 0.0);
        for (what, from, others, ends) in [("a panel", 1500, (1500.0, 9000.0), None), ("an end", 3100, (0.0, 0.0), Some((1000.0, 0.0, 4600.0, 9000.0)))] {
            for frames in [60.0, 117.0] {
                for seed in 1..=4 {
                    let game = ByStick { others, ends, blindly: true, frames, looks: 130.0, glances: 17.0, uneven: 1.0, quick: true, seed, ..ByStick::of(stick) };
                    let off: Vec<_> = game.run(5500, true).into_iter().filter(|o| o.0 > from).collect();
                    let wandered: f64 = off.windows(2).map(|w| (w[1].1 - w[0].1).hypot(w[1].2 - w[0].2)).sum();
                    let most = off.iter().filter(|o| o.0 > from + 1500).map(|o| o.1.hypot(o.2)).fold(0.0, f64::max);
                    assert!(wandered < 1400.0 && most < 10.0, "{what}, {frames} frames, seed {seed}: {wandered:.0} px in all, {most:.0} px off at most a second and a half later");
                }
            }
        }
    }

    /// Once taken to stand where no mark is known (a panel open for a moment, a slow frame of the game's), the map goes back over
    /// the same place soon after: the pins go with it. (Taken for the same stand still, they stopped there and were put back,
    /// 100 to 160 px off in 34 of 100 runs.)
    #[test]
    fn back_over_a_place_the_map_once_stood_at() {
        let stick = |t: f64| ((push(t, 600.0, 1700.0) - push(t, 1780.0, 3400.0)) * (0.95 + 0.03 * (t / 37.0).sin()), 0.0);
        for frames in [60.0, 117.0] {
            for seed in 2..=25 {
                let game = ByStick { middle: true, others: (1300.0, 1450.0), frames, looks: 130.0, glances: 17.0, uneven: 1.0, quick: true, seed, ..ByStick::of(stick) };
                let most = game.run(2500, true).iter().filter(|o| o.0 > 1880).map(|o| o.1.hypot(o.2)).fold(0.0, f64::max);
                assert!(most < 60.0, "{frames} frames, seed {seed}: {most:.0} px off on the way back");
            }
        }
    }

    /// The game's marks are for its stick alone: a map dragged with the mouse goes to the pixel as it does with none told.
    #[test]
    fn marks_do_nothing_to_a_map_dragged_with_the_mouse() {
        let t0 = Instant::now() + Duration::from_secs(5);
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        // a stroke of 600 px in 400 ms, once a second, there and back
        let hand = |ms: u64| { let (k, u) = (ms / 1000, (ms % 1000).clamp(200, 600) - 200); let way = u as f64 * 1.5; if k % 2 == 0 { way } else { 600.0 - way } };
        let marks: Arc<Vec<(f64, f64)>> = Arc::new((-40..40).map(|i| (2600.0 + 12.0 * f64::from(i), 2340.0)).collect());
        let mut both = [Tracker::default(), Tracker::default()];
        for (i, tracker) in both.iter_mut().enumerate() {
            tracker.of(BIG, 2.0, None);
            if i == 1 {
                tracker.marks(&marks);
            }
        }
        let map = |ms: u64| View { by: 0.3125, at: (2000.0 - 0.3125 * hand(ms), 2000.0) };
        for ms in 0..6000u64 {
            let places = both.each_mut().map(|tracker| {
                if ms % 4 == 0 {
                    tracker.mouse(at(ms), Some((900 + hand(ms) as i32, 700)), (150..=700).contains(&(ms % 1000)), false);
                }
                if ms % 45 == 0 {
                    tracker.view(map(ms.saturating_sub(70)), at(ms.saturating_sub(40)), at(ms), ms % 90 == 0);
                }
                tracker.turned(at(ms));
                tracker.at(at(ms)).map(|v| (v.by, v.at))
            });
            assert_eq!(places[0], places[1], "at {ms} ms");
        }
        assert!(both[1].stick.halts.is_empty());
    }

    /// (By hand: how far the pins are off, by frames a second and what they are told.)
    #[test]
    #[ignore = "prints, for a person"]
    fn marks_by_frames_and_faults() {
        for frames in [30.0, 60.0, 90.0, 120.0, 240.0] {
            for (quick, false_ones, missed, told) in [(false, 0, 0, false), (true, 0, 0, false), (false, 0, 0, true), (true, 0, 0, true), (true, 5, 0, true), (true, 0, 5, true)] {
                let (middle, most, worst) = at_marks(frames, quick, false_ones, missed, told);
                println!("{frames:>4} frames, {} glances, {}: {middle:.0} px in the middle, {most:.0} at one frame in twenty, {worst:.0} at one in a hundred", if quick { "quick" } else { "usual" }, if !told { "not told of the marks".to_string() } else { format!("told, {false_ones} of ten more false, {missed} of ten missed") });
            }
        }
    }

    /// before it goes on again, so the pins run on past it by as much as it would have gone, and are soon back with it.
    #[test]
    fn a_map_that_stands_at_marks_on_the_way() {
        let mut most = (0.0, 0.0);
        for seed in 1..=8 {
            let game = ByStick {
                marks: [700.0, 1500.0, 2600.0].map(|x| (2000.0 + 0.3125 * (1920.0 + x), 2000.0 + 0.3125 * 1085.0)).to_vec(),
                seed,
                ..ByStick::of(|t| (push(t, 300.0, 2300.0) * (0.97 + 0.03 * (t / 40.0).sin()), 0.05 * (t / 110.0).sin()))
            };
            let (before, now) = (game.run(3000, false), game.run(3000, true));
            println!("marks on the way: before {:.0?}, now {:.0?}", told_of(&before), told_of(&now));
            let (b, n) = (told_of(&before), told_of(&now));
            assert!(n[0] < 45.0 && n[1] < 240.0 && n[2] < 300.0, "before {b:.0?}, now {n:.0?}: {}", shown(&now, 300, 2500));
            assert!(worst_of(&now, 2800, 3000) < 4.0, "at rest: {}", shown(&now, 2300, 3000));
            most = (most.0 + b[1] / 8.0, most.1 + n[1] / 8.0);
        }
        // (over all of them: one that stands for half of the way has the one or the other further off by luck)
        assert!(most.1 < 0.9 * most.0, "one frame in twenty, before and now: {most:.0?}");
    }

    /// The stick is a panel's of the game's for a while: the pins go off a map that stands once, for under a fifth of a
    /// second, and not again; and with the map when it goes with the stick again.
    #[test]
    fn a_stick_that_is_another_panels() {
        for seed in 1..=8 {
            let game = ByStick {
                others: (900.0, 3600.0),
                seed,
                ..ByStick::of(|t| (push(t, 200.0, 700.0) + push(t, 1200.0, 1900.0) - push(t, 2200.0, 2900.0) + push(t, 3700.0, 4700.0), 0.0))
            };
            let (before, now) = (game.run(5200, false), game.run(5200, true));
            println!("another's: before {:.0?}, now {:.0?}", told_of(&before), told_of(&now));
            assert!(worst_of(&now, 1200, 1560) < 330.0, "{}", shown(&now, 1200, 1600));
            assert!(worst_of(&now, 1560, 3700) < 5.0, "standing, though pushed: {}", shown(&now, 1400, 3000));
            assert!(worst_of(&now, 4050, 4900) < 45.0, "with it again: {}", shown(&now, 3700, 4400));
            assert!(worst_of(&now, 5000, 5200) < 3.0, "at rest: {}", shown(&now, 4700, 5200));
        }
        // (and where the game says so itself, not even once; and with the map from the first push on after it)
        for seed in 1..=8 {
            let game = ByStick {
                others: (900.0, 3600.0),
                says: true,
                seed,
                ..ByStick::of(|t| (push(t, 200.0, 700.0) + push(t, 1200.0, 1900.0) - push(t, 2200.0, 2900.0) + push(t, 3800.0, 4700.0), 0.0))
            };
            let now = game.run(5200, true);
            println!("another's, and said so: {:.0?}, on the map again {:.0}", told_of(&now), worst_of(&now, 3700, 4900));
            assert!(worst_of(&now, 1000, 3800) < 5.0, "standing, though pushed: {}", shown(&now, 1100, 3000));
            assert!(worst_of(&now, 3800, 4900) < 60.0, "with it again: {}", shown(&now, 3700, 4400));
        }
        // (pushed as soon as it is back on the map, before that is read: with it once it is, a tenth of a second later)
        let pushes: [(f64, fn(f64) -> (f64, f64)); 4] = [
            (0.0, |t| (push(t, 200.0, 700.0) + push(t, 1200.0, 1500.0) + push(t, 2000.0, 2900.0), 0.0)),
            (50.0, |t| (push(t, 200.0, 700.0) + push(t, 1200.0, 1500.0) + push(t, 2050.0, 2900.0), 0.0)),
            (100.0, |t| (push(t, 200.0, 700.0) + push(t, 2100.0, 2900.0), 0.0)),
            (150.0, |t| (push(t, 200.0, 700.0) + push(t, 2150.0, 2900.0), 0.0)),
        ];
        for (after, stick) in pushes {
            let runs: Vec<_> = (1..=10).map(|seed| ByStick { others: (900.0, 2000.0), says: true, looks: 130.0, glances: 25.0, seed, ..ByStick::of(stick) }.run(3400, true)).collect();
            let late: Vec<f64> = runs.iter().map(|r| r.iter().filter(|p| p.0 >= 2000 && p.0 < 2900 && p.1.hypot(p.2) > 60.0).count() as f64 * 1000.0 / 60.0).collect();
            let mean = late.iter().sum::<f64>() / late.len() as f64;
            println!("pushed {after} ms after it is back: over 60 px off for {mean:.0} ms ({late:.0?})");
            assert!(mean < 110.0 && late.iter().all(|l| *l < 190.0), "{after}: {late:?}");
            assert!(runs.iter().all(|r| worst_of(r, 2350, 2880) < 60.0), "{after}: then with it");
        }
        // (and read to say so though it moves the map: late once, and not believed from then on)
        for seed in 1..=8 {
            let stick = |t| (push(t, 200.0, 700.0) + push(t, 1200.0, 1900.0) - push(t, 2200.0, 2900.0) + push(t, 3200.0, 3900.0) - push(t, 4200.0, 4900.0), 0.0);
            let game = ByStick { says: true, missed: 900.0, looks: 130.0, glances: 25.0, seed, ..ByStick::of(stick) };
            let now = game.run(5200, true);
            println!("the sign missed: first push {:.0}, then {:.0} px at worst", worst_of(&now, 1200, 2100), worst_of(&now, 2200, 5100));
            assert!(worst_of(&now, 2200, 5100) < 75.0, "believed again: {}", shown(&now, 2200, 3000));
        }
    }

    /// The stick pushed already as the pins come up. The map may not go with it: held by a player on the way, whom the map does not take it
    /// from until it is let go, or until the map is all there. Or it goes with it already: pushed as soon as the map was open. The pins
    /// are kept off until that is seen, a tenth of a second or two, and are in their places from then on; nor do they run off with
    /// another push while the map comes up; and they are with it at the first one after that.
    #[test]
    fn a_stick_held_as_the_map_comes_up() {
        fn on(t: f64, from: f64, to: f64) -> f64 { f64::from(u8::from((from..to).contains(&t))) }
        let pushes: [(&str, (f64, f64), fn(f64) -> (f64, f64), u64); 13] = [
            ("held by a player on the way", (0.0, 420.0), |t| (push(t, 1500.0, 2500.0) - f64::from(u8::from(t < 330.0)), 0.0), 0),
            // (a worn stick, which lies a little off the middle when it is let go; and one flicked over it, at rest for no reading)
            ("held, and off the middle since", (0.0, 420.0), |t| (if t < 330.0 { -1.0 } else { push(t, 1500.0, 2500.0).max(0.14) }, 0.0), 0),
            ("held, and further off since", (0.0, 420.0), |t| (if t < 330.0 { -1.0 } else { push(t, 1500.0, 2500.0).max(0.24) }, 0.0), 0),
            ("held, and flicked over", (0.0, 420.0), |t| (push(t, 1500.0, 2500.0) - on(t, 0.0, 180.0) + 0.2 * on(t, 180.0, 200.0) + on(t, 200.0, 400.0), 0.0), 0),
            ("and turned another way", (0.0, 420.0), |t| (push(t, 1500.0, 2500.0) - f64::from(u8::from(t < 200.0)), -f64::from(u8::from((200.0..330.0).contains(&t)))), 0),
            ("let go, and pushed again", (0.0, 420.0), |t| (push(t, 1500.0, 2500.0) - f64::from(u8::from(t < 120.0)), f64::from(u8::from((220.0..400.0).contains(&t)))), 0),
            ("the map with it already", (0.0, 0.0), |t| (push(t, 1500.0, 2500.0) - f64::from(u8::from(t < 1000.0)), 0.0), 300),
            ("and aslant", (0.0, 0.0), |t| { let a = f64::from(u8::from(t < 1000.0)); (push(t, 1500.0, 2500.0) - 0.8 * a, 0.6 * a) }, 300),
            // (and the stick is let go, turned or pushed further before that is seen)
            ("with it already, let go at once", (0.0, 0.0), |t| (push(t, 1500.0, 2500.0) - on(t, 0.0, 340.0), 0.0), 300),
            ("let go a little later", (0.0, 0.0), |t| (push(t, 1500.0, 2500.0) - on(t, 0.0, 370.0), 0.0), 300),
            ("turned a quarter", (0.0, 0.0), |t| (push(t, 1500.0, 2500.0) - on(t, 0.0, 360.0), on(t, 360.0, 1000.0)), 300),
            ("turned back", (0.0, 0.0), |t| (push(t, 1500.0, 2500.0) - on(t, 0.0, 350.0) + on(t, 370.0, 1000.0), 0.0), 300),
            ("pushed further", (0.0, 0.0), |t| (push(t, 1500.0, 2500.0) - 0.35 * on(t, 0.0, 360.0) - on(t, 360.0, 1000.0), 0.0), 300),
        ];
        for (n, (name, others, stick, comes)) in pushes.into_iter().enumerate() {
            for (glances, quick) in [(45.0, true), (1e9, false)] {
                let (mut kept_off, mut opening, mut first, mut usual) = (0, 0f64, 0f64, vec![]);
                for seed in 1..=12 {
                    let now = ByStick { others, held: true, comes, quick, glances, seed, ..ByStick::of(stick) }.run(3000, true);
                    kept_off = kept_off.max(now.iter().filter(|o| o.1.is_nan()).map(|o| o.0 - comes).max().unwrap_or(0));
                    usual.push(worst_of(&now, 0, 990));
                    (opening, first) = (opening.max(worst_of(&now, 0, 990)), first.max(worst_of(&now, 1500, 2700)));
                }
                usual.sort_by(f64::total_cmp);
                println!("{name}, {}: kept off for {kept_off} ms at most; then at worst {:.0} px off in the middle one of twelve and {opening:.0} in the worst, and {first:.0} at the first push after", if quick { "with glances" } else { "looks only" }, usual[6]);
                // (where the map goes with a stick that is let go or turned so soon, how fast it goes is not known yet)
                let most = if n > 7 { 120.0 } else if quick { 45.0 } else { 80.0 };
                assert!(kept_off < if quick { 200 } else { 260 } && opening < most && usual[6] < 60.0 && first < 110.0, "{name}");
            }
        }
        // (held on, or pushed anew, while the map comes up, and the map goes with it only then, or at once: the pins are with it once
        // that is seen)
        let later: [(&str, (f64, f64), fn(f64) -> (f64, f64), u64); 3] = [
            ("held on until the map goes with it", (0.0, 420.0), |t| (-push(t, -200.0, 1400.0), 0.0), 420),
            ("pushed while the map comes up, which takes it", (0.0, 0.0), |t| (-push(t, 300.0, 1400.0), 0.0), 300),
            ("pushed just as the pins come up", (0.0, 0.0), |t| (-push(t, -200.0, 1400.0), 0.0), 0),
        ];
        for (name, others, stick, from) in later {
            let (mut before, mut most, mut after) = (0f64, 0f64, 0f64);
            for seed in 1..=12 {
                let now = ByStick { others, held: true, quick: true, seed, ..ByStick::of(stick) }.run(1700, true);
                (before, most, after) = (before.max(worst_of(&now, 0, from)), most.max(worst_of(&now, from, from + 280)), after.max(worst_of(&now, from + 280, 1350)));
            }
            println!("{name}: {before:.0} px before, at worst {most:.0} as it sets off, {after:.0} from 0.28 s after that on");
            assert!(before < 5.0 && most < 260.0 && after < 60.0, "{name}");
        }
        // (a stick that does not come quite back to the middle, long after the map came up: pushed for the first time, and again)
        for (glances, quick) in [(45.0, true), (1e9, false)] {
            let worn = |t: f64| (if (1500.0..2200.0).contains(&t) || (2800.0..3300.0).contains(&t) { 1.0 } else { 0.14 }, 0.0);
            let worst = (1..=12).map(|seed| ByStick { held: true, quick, glances, seed, ..ByStick::of(worn) }.run(3400, true)).map(|now| (worst_of(&now, 1500, 2100), worst_of(&now, 2800, 3200)))
                .fold((0f64, 0f64), |a, b| (a.0.max(b.0), a.1.max(b.1)));
            println!("a worn stick, {}: at worst {:.0} px off at the first push, {:.0} at the next", if quick { "with glances" } else { "looks only" }, worst.0, worst.1);
            assert!(worst.0 < 60.0 && worst.1 < 60.0);
        }
    }

    /// The map closed with both sticks still pushed, and opened again with them at rest (or the controller asleep), of
    /// which nothing is told: the map stands, as large as it is.
    #[test]
    fn sticks_pushed_as_the_map_is_closed() {
        let t0 = Instant::now() + Duration::from_secs(5);
        let at = |n: u64| t0 + Duration::from_millis(n);
        let mut tracker = Tracker::default();
        tracker.of(BIG, 2.0, None);
        let v = View { by: 0.6, at: (1000.0, 1000.0) };
        tracker.view(v, at(0), at(90), true);
        tracker.stick(at(100), (1.0, 0.0));
        tracker.turn(at(100), (0.0, 1.0));
        for n in (100..300).step_by(16) {
            tracker.turned(at(n));
        }
        assert!(tracker.going() && tracker.turning() && tracker.at(at(300)).unwrap().by < 0.55);
        tracker.forget();
        assert!(!tracker.going() && !tracker.turning() && tracker.at(at(300)).is_none());
        for n in (5000..7000u64).step_by(16) {
            if n % 64 == 8 {
                tracker.view(v, at(n - 90), at(n), true);
            }
            tracker.turned(at(n));
            if n > 5100 {
                assert_eq!(tracker.at(at(n)), Some(v), "{n} ms in");
                assert!(!tracker.going() && !tracker.turning() && tracker.zoom_known(at(n)));
            }
        }
        // and a push then is followed at once
        tracker.stick(at(7000), (1.0, 0.0));
        let gone = (tracker.at(at(7108)).unwrap().at.0 - v.at.0) / v.by;
        assert!((gone - 192.0).abs() < 1.0, "{gone:.1} px in a tenth of a second");
    }

    /// Zoomed by the right stick at its end, out and in, as the game does it: about its pointer, the map held at its end
    /// and the pointer put onto the ground it was over. Pushed away from there, the map stands until the pointer is back
    /// in the middle; pushed to its end first, the zoom is about where the pointer went on to.
    #[test]
    fn a_map_zoomed_at_its_end() {
        let t0 = Instant::now() + Duration::from_secs(5);
        let at = |n: u64| t0 + Duration::from_millis(n);
        let (size, middle) = ((3840.0, 2160.0), (1920.0, 1080.0));
        let ends = (0.0, 0.0, 6000.0, 6000.0);
        let (least, most) = ((IDYLL.least * 2.0).ln(), (IDYLL.most * 2.0).ln());
        let held = |by: f64, at: (f64, f64)| View { by, at: (at.0.clamp(ends.0, ends.2 - by * size.0), at.1.clamp(ends.1, ends.3 - by * size.1)) };
        for (name, first, zoom) in [("out near its end", 0.0, -1.0), ("in, pushed to its end", 1.0, 1.0), ("out, pushed to its end", 1.0, -1.0)] {
            // (90 px short of its right end; pushed right for half a second or not; the zoom for a tenth of one or two;
            // then pushed left)
            let mut map = held(0.6, (ends.2 - 0.6 * (size.0 + 90.0), 1500.0));
            let mut pointer = 0.0f64;
            let (mut goal, mut is, mut on) = (0.0f64, -map.by.ln(), false);
            let mut tracker = Tracker::default();
            tracker.of(BIG, 2.0, Some(ends));
            tracker.view(map, at(0), at(0), true);
            let left = |n: u64| if (300..800).contains(&n) { first } else if (1800..2600).contains(&n) { -1.0 } else { 0.0 };
            let right = |n: u64| if (1200..1330).contains(&n) { zoom } else { 0.0 };
            let (mut was, mut read) = (vec![], (0.0, 0.0));
            let mut worst = [(0.0f64, 0u64); 3];
            for n in 0..3000u64 {
                // (the game: a frame each 8 ms, by the sticks as they were 8 ms before)
                if n % 8 == 3 && n >= 8 {
                    let (push, turn, dt) = (left(n - 8), right(n - 8), 0.008);
                    if push != 0.0 {
                        let room = if push > 0.0 { map.at.0 < ends.2 - map.by * size.0 - 1e-6 } else { map.at.0 > ends.0 };
                        let place = map.at.0 + map.by * (middle.0 + pointer);
                        let inside = place >= map.by * middle.0 - 1e-6 && place <= ends.2 - map.by * middle.0 + 1e-6;
                        if room && inside && (pointer.abs() <= 17.0 || push * pointer > 0.0) {
                            pointer = if pointer.abs() <= 17.0 { 0.0 } else { pointer };
                            map = held(map.by, (map.at.0 + push * 1920.0 * dt * map.by, map.at.1));
                        } else {
                            pointer = (pointer + push * POINTER * dt).clamp(-middle.0, middle.0);
                        }
                    }
                    if turn != 0.0 {
                        if !on {
                            goal = is;
                        }
                        on = true;
                        let next = (goal + turn * (most - least) / 0.5 * dt).clamp(least, most);
                        let (rate, rest) = ((next - goal) / dt, (-dt / 0.03).exp());
                        (is, goal) = ((next - rate * 0.03 + (is - goal + rate * 0.03) * rest).clamp(least, most), next);
                        let p = (middle.0 + pointer, middle.1);
                        let ground = map.to_art(p);
                        let by = (-is).exp();
                        map = held(by, (ground.0 - by * p.0, ground.1 - by * p.1));
                        pointer = (map.to_screen(ground).0 - middle.0).clamp(-middle.0, middle.0);
                    } else {
                        on = false;
                    }
                }
                was.push(map);
                if n % 4 == 1 && (left(n), right(n)) != read {
                    read = (left(n), right(n));
                    tracker.stick(at(n), (read.0, 0.0));
                    tracker.turn(at(n), (0.0, read.1));
                }
                if n % 60 == 0 && n >= 200 {
                    tracker.view(was[n as usize - 130], at(n - 90), at(n), true);
                }
                if n % 17 == 9 {
                    tracker.turned(at(n));
                    let v = tracker.at(at(n)).unwrap();
                    let off = [(0.0, 0.0), size].map(|q| { let p = v.to_screen(map.to_art(q)); (p.0 - q.0).hypot(p.1 - q.1) }).into_iter().fold(0.0, f64::max);
                    let k = if n < 1200 { 0 } else if n < 1800 { 1 } else { 2 };
                    if off > worst[k].0 {
                        worst[k] = (off, n);
                    }
                }
            }
            println!("zoomed at its end, {name}: worst before {:.0} px ({} ms), while {:.0} ({}), pushed away after {:.0} ({}); the pointer came to {pointer:.0}", worst[0].0, worst[0].1, worst[1].0, worst[1].1, worst[2].0, worst[2].1);
            assert!(worst[0].0 < 50.0 && worst[1].0 < 110.0, "{name}: {worst:?}");
            // (zoomed in the map is off its end with the pointer off the middle, which only the views tell)
            assert!(worst[2].0 < if zoom < 0.0 { 60.0 } else { 420.0 }, "{name}: {worst:?}");
        }
    }

    /// The map zoomed by the right stick while the left one pushes it, as the game does it: each once a frame, in the order they were
    /// begun, the ground in the middle staying, or how much of the way from end to end it is where the push came after the zoom. That
    /// is so too once the map has stood for a moment at a mark on the way. Told by glances and looks as they come over the game, the pins stay by
    /// the map: but for the moment until a glance has it standing.
    #[test]
    fn a_map_zoomed_while_it_is_pushed() {
        let t0 = Instant::now() + Duration::from_secs(5);
        let at = |n: i64| t0 + Duration::from_micros((n.max(0) * 1000) as u64);
        let (size, middle) = ((3840.0, 2160.0), (1920.0, 1080.0));
        let ends = (-3584.0, -3584.0, 5632.0, 5632.0);
        let (least, most) = ((IDYLL.least * 2.0).ln(), (IDYLL.most * 2.0).ln());
        // (the zoom begins 600 ms in, for so long; the push so long before it or after; a stand so long after it began)
        let cases: [(&str, f64, i64, i64, Option<i64>, f64); 7] = [
            ("out, pushed before", -1.0, 460, -400, None, 45.0),
            ("out, pushed after", -1.0, 460, 60, None, 45.0),
            ("out, and it stands on the way", -1.0, 560, -400, Some(110), 125.0),
            ("in, pushed before", 1.0, 420, -400, None, 45.0),
            ("in, and it stands on the way", 1.0, 420, -400, Some(130), 130.0),
            // (the map came up a fifth of a second before: whether it goes with the stick yet is not known then)
            ("out, just as it came up", -1.0, 460, 0, None, 130.0),
            ("in, just as it came up", 1.0, 420, 0, None, 130.0),
        ];
        let mut wrong = false;
        for (name, zoom, long, pushed, stands, worst_is) in cases {
            let (mut worst, mut over, mut sum, mut count) = ((0.0f64, 0i64), 0, 0.0, 0);
            for phase in 0..6i64 {
                let begins = 600;
                // (it turns a little all the while, as a thumb does)
                let left = |n: i64| { let a = 3.6 + 0.0011 * n as f64; if (begins + pushed..1700).contains(&n) { (0.95 * a.cos(), 0.95 * a.sin()) } else { (0.0, 0.0) } };
                let right = |n: i64| if (begins..begins + long).contains(&n) { zoom } else { 0.0 };
                let by = if zoom < 0.0 { 0.3126 } else { 1.05 };
                let mut map = View { by, at: (2500.0 - by * middle.0, 1500.0 - by * middle.1) };
                let (mut goal, mut is) = (-by.ln(), -by.ln());
                let (mut pans, mut zooms) = (None::<i64>, None::<i64>);
                let mut tracker = Tracker::default();
                tracker.of(BIG, 2.0, Some(ends));
                tracker.zooms(IDYLL);
                // (how old the map is in a picture: known by then)
                for kind in &mut tracker.drag.kinds {
                    (kind.lag, kind.pairs) = (LAGS.iter().position(|l| *l == 20), 12);
                }
                tracker.view(map, at(0), at(0), true);
                if name.ends_with("came up") {
                    tracker.opened(at(400));
                }
                let mut was = vec![];
                let mut read = ((0.0, 0.0), 0.0);
                for n in 0..2000i64 {
                    if n % 8 == 3 && n >= 8 {
                        let (push, turn, dt) = (crate::stick::pushes(left(n - 8)), right(n - 8), 0.008);
                        let still = stands.is_some_and(|s| (begins + s..begins + s + 145).contains(&n));
                        pans = if push == (0.0, 0.0) || still { None } else { pans.or(Some(n)) };
                        zooms = if turn == 0.0 { None } else { zooms.or(Some(n)) };
                        let had = map;
                        if zooms.is_some() {
                            goal = if zooms == Some(n) { is } else { goal };
                            let next = (goal + turn * (most - least) / 0.5 * dt).clamp(least, most);
                            let (rate, rest) = ((next - goal) / dt, (-dt / 0.03).exp());
                            (is, goal) = ((next - rate * 0.03 + (is - goal + rate * 0.03) * rest).clamp(least, most), next);
                        }
                        let by = (-is).exp();
                        let zoomed = |v: View| { let c = v.to_art(middle); View { by, at: (c.0 - by * middle.0, c.1 - by * middle.1) } };
                        let gone = |v: View| View { by: v.by, at: (v.at.0 + v.by * push.0 * 1920.0 * dt, v.at.1 - v.by * push.1 * 1920.0 * dt) };
                        map = match pans {
                            None => zoomed(map),
                            Some(p) if zooms.is_none_or(|z| p <= z) => zoomed(gone(map)),
                            Some(_) => {
                                let of = |at: f64, from: f64, to: f64, across: f64| from + (at - from) * (to - from - by * across) / (to - from - had.by * across);
                                gone(View { by, at: (of(had.at.0, ends.0, ends.2, size.0), of(had.at.1, ends.1, ends.3, size.1)) })
                            }
                        };
                    }
                    was.push(map);
                    if n % 4 == 1 && (left(n), right(n)) != read {
                        read = (left(n), right(n));
                        tracker.stick(at(n), read.0);
                        tracker.turn(at(n), (0.0, read.1));
                    }
                    // a glance every 17 ms, 14 after its picture, of the map 20 ms before that, or up to 5 more or less; a look every 130, 110 after
                    let uneven = (n * 7 + phase * 5) % 11 - 5;
                    if n % 17 == phase && n > 60 {
                        tracker.view(was[(n - 34 + uneven) as usize], at(n - 14), at(n), false);
                    }
                    if n % 130 == 20 * phase + 7 && n > 160 {
                        tracker.view(was[(n - 130 + uneven) as usize], at(n - 110), at(n), true);
                    }
                    if n % 8 == phase {
                        tracker.turned(at(n));
                        let c = tracker.at(at(n)).unwrap().to_art(middle);
                        let is = map.to_art(middle);
                        let off = (c.0 - is.0).hypot(c.1 - is.1) / map.by;
                        if (begins..begins + long + 400).contains(&n) {
                            (sum, count) = (sum + off, count + 1);
                            over += i64::from(off > 60.0) * 8;
                            if off > worst.0 {
                                worst = (off, n - begins);
                            }
                        }
                    }
                }
            }
            println!("zoomed {name}: {:.0} px off at the worst, {} ms after the zoom began; {:.0} in the middle, over 60 px for {} ms of {}", worst.0, worst.1, sum / f64::from(count), over / 6, long + 400);
            wrong |= worst.0 >= worst_is;
        }
        assert!(!wrong);
    }

    /// The left stick held since before the map came up, which does not go with it: zoomed in from far out, with the glances 5 px off
    /// one way and the other, the pins are not sent off with the stick.
    #[test]
    fn a_map_zoomed_in_with_the_walking_stick_held() {
        let t0 = Instant::now() + Duration::from_secs(5);
        let at = |n: i64| t0 + Duration::from_millis(n as u64);
        let (least, most) = ((IDYLL.least * 2.0).ln(), (IDYLL.most * 2.0).ln());
        for case in 0..96i64 {
            let (angle, phase) = (0.785398 * (case % 8) as f64 + 0.05, case % 17);
            let view = |large: f64| { let by = (-large).exp(); View { by, at: (1000.0 - by * 1920.0, 1000.0 - by * 1080.0) } };
            let mut tracker = Tracker::default();
            tracker.of(BIG, 2.0, None);
            tracker.zooms(IDYLL);
            let (mut goal, mut is) = (-(0.9f64.ln()), -(0.9f64.ln()));
            let mut was = vec![];
            for n in 0..1500i64 {
                if n == 260 {
                    tracker.view(view(is), at(150), at(n), true);
                    tracker.opened(at(60));
                    tracker.held(at(n), (0.95 * angle.cos(), 0.95 * angle.sin()), (0.0, 0.0));
                }
                if n == 600 || n == 1060 {
                    tracker.turn(at(n), (0.0, if n == 600 { 1.0 } else { 0.0 }));
                }
                if n % 8 == 3 && (608..1068).contains(&n) {
                    let next = (goal + (most - least) / 0.5 * 0.008).clamp(least, most);
                    let (rate, rest) = ((next - goal) / 0.008, (-0.008f64 / 0.03).exp());
                    (is, goal) = ((next - rate * 0.03 + (is - goal + rate * 0.03) * rest).clamp(least, most), next);
                }
                was.push(view(is));
                if n <= 260 {
                    continue;
                }
                let off = |k: i64| ((n * 7919 + k * 104729 + case * 31) % 1000) as f64 / 100.0 - 5.0;
                if n % 17 == phase {
                    let v = was[(n - 34) as usize];
                    tracker.view(View { by: v.by, at: (v.at.0 + v.by * off(1), v.at.1 + v.by * off(2)) }, at(n - 14), at(n), false);
                }
                if n % 130 == 7 {
                    tracker.view(was[(n - 130) as usize], at(n - 110), at(n), true);
                }
                if n % 8 == 0 {
                    tracker.turned(at(n));
                    let v = tracker.at(at(n)).unwrap();
                    let (a, b) = (v.to_art((1920.0, 1080.0)), view(is).to_art((1920.0, 1080.0)));
                    let far = (a.0 - b.0).hypot(a.1 - b.1) / view(is).by;
                    assert!(far < 60.0, "case {case}, {} ms after the zoom began: {far:.0} px off", n - 600);
                }
            }
        }
    }

    /// The wheel turned while the map is dragged with the mouse: the game's map does not zoom then, and neither do the pins. With the button
    /// down and the mouse not moved yet it does.
    #[test]
    fn a_wheel_turned_while_the_map_is_dragged_does_nothing() {
        let t0 = Instant::now() + Duration::from_secs(5);
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        for (notches, turned) in [(1.0, 700), (-1.0, 700), (3.0, 900), (-3.0, 620)] {
            let mut tracker = Tracker::default();
            tracker.of(BIG, 2.0, None);
            tracker.zooms(IDYLL);
            // (700 px in 700 ms, from half a second on)
            let hand = |ms: u64| ms.clamp(500, 1200) - 500;
            let map = |ms: u64| View { by: 0.5, at: (2000.0 - 0.5 * hand(ms) as f64, 2000.0) };
            let (mut worst, mut over) = (0.0f64, 0);
            for ms in 0..2000u64 {
                tracker.mouse(at(ms), Some((900 + hand(ms) as i32, 700)), (400..1200).contains(&ms), false);
                if ms == turned {
                    tracker.wheel(at(ms), notches, Some((900.0 + hand(ms) as f64, 700.0)));
                }
                if ms % 40 == 9 && ms > 60 {
                    tracker.view(map(ms - 34), at(ms - 14), at(ms), false);
                }
                if ms % 130 == 0 {
                    tracker.view(map(ms.saturating_sub(110)), at(ms.saturating_sub(90)), at(ms), true);
                }
                if ms % 8 == 0 {
                    tracker.turned(at(ms));
                    let (v, is) = (tracker.at(at(ms)).unwrap(), map(ms));
                    let off = [(0.0, 0.0), (3840.0, 0.0), (0.0, 2160.0), (3840.0, 2160.0)].map(|c| { let q = v.to_screen(is.to_art(c)); (q.0 - c.0).hypot(q.1 - c.1) }).into_iter().fold(0.0, f64::max);
                    (worst, over) = (worst.max(off), over + if off > 60.0 { 8 } else { 0 });
                }
                assert!(ms < turned || !tracker.zooming(at(ms)), "at {ms} ms");
            }
            println!("{notches} notches of the wheel in a drag: a corner's pins {worst:.0} px off at the worst, over 60 px for {over} ms");
            assert!(worst < 45.0, "{notches} notches: {worst:.0} px off, over 60 px for {over} ms");
        }
        let mut tracker = Tracker::default();
        tracker.of(BIG, 2.0, None);
        tracker.zooms(IDYLL);
        tracker.view(View { by: 0.5, at: (2000.0, 2000.0) }, at(0), at(0), true);
        tracker.mouse(at(100), Some((900, 700)), true, false);
        tracker.wheel(at(200), -1.0, Some((900.0, 700.0)));
        assert!((tracker.place(at(200)).unwrap().by / 0.5 - IDYLL.notch).abs() < 1e-6);
    }

    /// The map taken hold of while the wheel's zoom is on its way: the game stops the zoom there, and so do the pins.
    #[test]
    fn a_map_dragged_while_it_zooms_stops_zooming() {
        let t0 = Instant::now() + Duration::from_secs(5);
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        let pointer = (900.0, 700.0);
        for (notches, before) in [(1.0, 20), (-1.0, 20), (-1.0, 40), (-1.0, 60), (-1.0, 90), (3.0, 40), (-3.0, 40), (-3.0, 90)] {
            let (mut worst, mut over, mut hidden) = (0.0f64, 0, 0);
            for phase in 0..8u64 {
                let mut tracker = Tracker::default();
                tracker.of(BIG, 2.0, None);
                tracker.zooms(IDYLL);
                // (the button goes down 30 ms before the mouse has gone 5 px, and the wheel is turned `before` ms before that; a frame of the
                // game's every 8 ms, its zoom a thirtieth of a second behind the wheel, until the frame that sees the drag)
                let (crossed, down) = (1000, 970);
                let x = |ms: u64| if ms < down { 900.0 } else if ms <= crossed { 900.0 + 5.0 * (ms - down) as f64 / 30.0 } else { 905.0 + (ms - crossed) as f64 };
                let (mut is, mut goal, mut had) = (View { by: 0.5, at: (2000.0, 2000.0) }, 0.5, None::<f64>);
                let mut map = vec![is];
                for ms in 1..2200u64 {
                    if ms % 8 == phase {
                        let hand = x(ms).floor();
                        if ms >= crossed + 1 - before && had.is_none() && goal == 0.5 {
                            goal = 0.5 / IDYLL.notch.powf(notches);
                        }
                        if ms < 1700 && hand - 900.0 >= 5.0 && had.is_none() {
                            had = Some(hand);
                        }
                        if let Some(l) = had {
                            is.at.0 -= is.by * (hand - l);
                            had = Some(hand);
                        } else {
                            let ground = is.to_art(pointer);
                            is.by = goal * (is.by / goal).powf((-8.0f64 / 30.0).exp());
                            is.at = (ground.0 - is.by * pointer.0, ground.1 - is.by * pointer.1);
                        }
                    }
                    map.push(is);
                }
                for ms in 0..1700u64 {
                    tracker.mouse(at(ms), Some((x(ms).floor() as i32, 700)), ms >= down, false);
                    if ms == crossed - before {
                        tracker.wheel(at(ms), notches, Some(pointer));
                    }
                    // (a glance has the zoom it was given, and the middle of the picture right)
                    if ms % 40 == 9 && ms > 60 {
                        let (shows, given) = (map[ms as usize - 14], tracker.place(at(ms - 14)).unwrap().by);
                        let middle = shows.to_art((1920.0, 1080.0));
                        tracker.view(View { by: given, at: (middle.0 - given * 1920.0, middle.1 - given * 1080.0) }, at(ms - 14), at(ms), false);
                    }
                    if ms == 0 || ms % 130 == phase * 16 {
                        tracker.view(map[ms.saturating_sub(90) as usize], at(ms.saturating_sub(90)), at(ms), true);
                    }
                    if ms % 8 == 0 {
                        tracker.turned(at(ms));
                        let (v, m) = (tracker.on_its_way(at(ms)).unwrap(), map[ms as usize]);
                        let off = [(0.0, 0.0), (3840.0, 0.0), (0.0, 2160.0), (3840.0, 2160.0)].map(|c| { let q = v.to_screen(m.to_art(c)); (q.0 - c.0).hypot(q.1 - c.1) }).into_iter().fold(0.0, f64::max);
                        if ms > crossed + 20 {
                            let shown = tracker.zoom_known(at(ms));
                            hidden += if shown { 0 } else { 8 };
                            (worst, over) = (if shown { worst.max(off) } else { worst }, over + if shown && off > 60.0 { 8 } else { 0 });
                        }
                    }
                }
            }
            println!("{notches} notches {before} ms before the drag: a corner's pins {worst:.0} px off at the worst, over 60 px for {} ms, and not shown for {} ms", over / 8, hidden / 8);
            assert!(worst < 30.0 + 35.0 * notches.abs(), "{notches} notches {before} ms before the drag: {worst:.0} px off");
        }
    }

    /// A look need not follow a look while the mouse drags the map or the stick pushes it; but for the zoom, and once it is let go.
    #[test]
    fn the_map_is_led_while_it_is_dragged_or_pushed() {
        let t0 = Instant::now() + Duration::from_secs(5);
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        let mut tracker = Tracker::default();
        tracker.of(BIG, 2.0, None);
        tracker.zooms(IDYLL);
        tracker.view(View { by: 0.3125, at: (2000.0, 2000.0) }, at(0), at(0), true);
        let mut led = vec![];
        for ms in 0..5000u64 {
            // (a button down and the mouse not moved, a stroke, let go; the wheel, and a stroke right after; the stick)
            let (down, x) = match ms { 100..=299 => (true, 900), 300..=599 => (true, 900 + (ms - 300) as i32), 2000..=2299 => (true, 900 + (ms - 2000) as i32), _ => (false, 900) };
            tracker.mouse(at(ms), Some((x, 700)), down, false);
            if ms == 1500 {
                tracker.wheel(at(ms), 1.0, Some((900.0, 700.0)));
            }
            if ms == 4000 || ms == 4300 {
                tracker.stick(at(ms), if ms == 4000 { (1.0, 0.0) } else { (0.0, 0.0) });
            }
            let is = tracker.led(at(ms));
            if led.last().map_or(is, |l: &(u64, bool)| l.1 != is) {
                led.push((ms, is));
            }
        }
        println!("{led:?}");
        let [(began, true), (ended, false), (pushed, true), (rested, false)] = led[..] else { panic!("{led:?}") };
        assert!((305..=330).contains(&began) && ended == 600 && (4000..4010).contains(&pushed) && (4500..=4600).contains(&rested), "{led:?}");
    }

    /// The mouse wheel turned as the right stick is let go: the views from before that, told only now, do not take the pins back to the
    /// zoom the stick had the map at.
    #[test]
    fn a_wheel_turned_as_the_stick_is_let_go() {
        let t0 = Instant::now() + Duration::from_secs(5);
        let at = |n: i64| t0 + Duration::from_millis(n as u64);
        for gap in [10i64, 30, 60, 100] {
            let mut tracker = Tracker::default();
            tracker.of(BIG, 2.0, None);
            tracker.zooms(IDYLL);
            let mut map = View { by: 0.6, at: (1000.0, 1000.0) };
            tracker.view(map, at(0), at(0), true);
            let (mut was, mut goes_to) = (vec![], None::<f64>);
            for n in 0..1200i64 {
                if n == 400 || n == 600 {
                    tracker.turn(at(n), (0.0, if n == 400 { 1.0 } else { 0.0 }));
                }
                if n % 8 == 0 {
                    tracker.turned(at(n));
                    let is = tracker.at(at(n)).unwrap();
                    match goes_to {
                        None => map = tracker.place(at(n)).unwrap(),
                        Some(by) => assert!((is.by / by - 1.0).abs() < 0.004, "{gap} ms after it, {} ms later: {} for {by}", n - 608 - gap, is.by),
                    }
                }
                if n == 608 + gap {
                    tracker.wheel(at(n), 1.0, Some((1920.0, 1080.0)));
                    map = tracker.place(at(n)).unwrap();
                    goes_to = Some(map.by);
                }
                was.push(map);
                if n % 17 == 3 && n > 60 {
                    tracker.view(was[(n - 34) as usize], at(n - 14), at(n), false);
                }
                if n % 130 == 7 && n > 160 {
                    tracker.view(was[(n - 130) as usize], at(n - 110), at(n), true);
                }
            }
        }
    }

    /// Since when the game moves the map by the left stick (`slid`): since it was pushed, however long that is, or since the map
    /// went on from its last stand; not while it stands, nor at rest.
    #[test]
    fn since_when_a_push_moves_the_map() {
        let t0 = Instant::now() + Duration::from_secs(5);
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        let ms = |t: Option<Instant>| t.map(|t| t.duration_since(t0).as_millis());
        let mut stick = Stick::default();
        assert_eq!(ms(stick.moves_since(at(0))), None);
        // (it is never quite still)
        for n in 0..=1500 {
            stick.pushed(at(100 + 4 * n), if n == 1500 { (0.0, 0.0) } else { (900.0 + (n % 3) as f64, 0.0) });
        }
        assert_eq!([99, 3500, 4100, 6000, 6100].map(|t| ms(stick.moves_since(at(t)))), [None, Some(100), Some(100), Some(100), None], "as far as is kept");
        stick.pushed(at(6200), (0.0, 500.0));
        assert_eq!([6150, 6300].map(|t| ms(stick.moves_since(at(t)))), [None, Some(6200)]);
        stick.halts.push_back(Halt { to: Some(at(6450)), ..Halt::new(at(6300), vec![(1.0, 1.0)]) });
        assert_eq!([6250, 6400, 6500].map(|t| ms(stick.moves_since(at(t)))), [Some(6200), None, Some(6450)]);
    }

    /// The map zoomed by the right stick as the game's script does it (asked for 60 times a second, 120 frames): in, out
    /// again half way, to its smallest. The pins' zoom is known all the way, and they are on the map to a few pixels
    /// in its middle and to a pin's size at the picture's corners, on a 4K picture; looks set right what is left.
    #[test]
    fn a_map_zoomed_by_the_right_stick() {
        let t0 = Instant::now() + Duration::from_secs(5);
        let at = |n: u64| t0 + Duration::from_millis(n);
        let stick = |t: f64| push(t, 300.0, 500.0) - 0.7 * push(t, 1200.0, 1400.0) - push(t, 2000.0, 2700.0);
        let (least, most) = ((IDYLL.least * 2.0).ln(), (IDYLL.most * 2.0).ln());
        let middle = (1920.0, 1080.0);
        let ground = (2600.0, 2400.0);
        let view = |large: f64| { let by = (-large).exp(); View { by, at: (ground.0 - by * middle.0, ground.1 - by * middle.1) } };
        for phase in [0u64, 5, 11] {
            let (mut goal, mut is, mut asked, mut on) = (0.4f64, 0.4f64, 0.0f64, false);
            let mut tracker = Tracker::default();
            tracker.of(BIG, 2.0, None);
            tracker.view(view(is), at(0), at(0), true);
            let (mut was, mut read) = (vec![], 0.0);
            let (mut worst, mut hidden, mut moved) = ((0.0f64, 0), 0, 0);
            for n in 0..3400u64 {
                if n % 17 == phase {
                    asked = crate::stick::zooms((0.0, stick(n as f64)));
                }
                if n % 8 == 3 {
                    if asked == 0.0 {
                        if on && is < least + 0.01 {
                            is = least;
                        }
                        on = false;
                    } else {
                        if !on || (goal - is) * asked < 0.0 {
                            goal = is;
                        }
                        on = true;
                        let next = (goal + asked * (most - least) / 0.5 * 0.008).clamp(least, most);
                        let (rate, left) = ((next - goal) / 0.008, (-0.008f64 / 0.03).exp());
                        (is, goal) = ((next - rate * 0.03 + (is - goal + rate * 0.03) * left).clamp(least, most), next);
                    }
                }
                was.push(is);
                if n % 4 == 1 && stick(n as f64) != read {
                    read = stick(n as f64);
                    tracker.turn(at(n), (0.0, read));
                }
                // a look every 60 ms, of the map 40 ms before it, had 90 after
                if n % 60 == 0 && n >= 200 {
                    tracker.view(view(was[n as usize - 130]), at(n - 90), at(n), true);
                }
                if n % 17 == 9 {
                    tracker.turned(at(n));
                    let v = tracker.at(at(n)).unwrap();
                    let is = view(is);
                    let off = [(0.0, 0.0), (3840.0, 2160.0)].map(|q| { let p = v.to_screen(is.to_art(q)); (p.0 - q.0).hypot(p.1 - q.1) }).into_iter().fold(0.0, f64::max);
                    if off > worst.0 {
                        worst = (off, n);
                    }
                    if was[n.saturating_sub(17) as usize] != *was.last().unwrap() {
                        moved += 1;
                        hidden += u32::from(!tracker.zoom_known(at(n)));
                    }
                    if [800..1150, 1700..1950, 3000..3400].iter().any(|r| r.contains(&n)) {
                        assert!(off < 3.0, "{off:.1} px off at rest, {n} ms in");
                    }
                }
            }
            println!("zoomed by the stick: {:.0} px off at the corners at the worst, {} ms in; {moved} frames of it, the zoom not known at {hidden}", worst.0, worst.1);
            assert!(worst.0 < 90.0 && hidden == 0 && moved > 40, "{worst:?}, {hidden} of {moved}");
        }
    }

    /// The right stick is a panel's of the game's (a list scrolled with it), and the map stands: the pins go off it until the
    /// first look a fifth of a second after the push says so, whenever looks come, and not again while the stick is held.
    /// Pushed anew with the panel gone, or held on as it goes, they zoom with the map.
    #[test]
    fn a_right_stick_that_is_a_panels() {
        let t0 = Instant::now() + Duration::from_secs(5);
        let at = |n: u64| t0 + Duration::from_millis(n);
        let (least, most) = ((IDYLL.least * 2.0).ln(), (IDYLL.most * 2.0).ln());
        let view = |large: f64| { let by = (-large).exp(); View { by, at: (2600.0 - by * 1920.0, 2400.0 - by * 1080.0) } };
        // (the map as large as it opens; the stick down, the panel there until)
        let cases: [(&str, fn(f64) -> f64, u64); 2] = [("pushed anew", |t| -push(t, 300.0, 2300.0) - push(t, 3000.0, 3200.0), 2700), ("held on", |t| -0.5 * push(t, 300.0, 2600.0), 1500)];
        for (what, stick, until) in cases {
            for phase in (0..60).step_by(4) {
                let (mut goal, mut is, mut on, mut read) = (most, most, false, 0.0);
                let mut tracker = Tracker::default();
                tracker.of(BIG, 2.0, None);
                tracker.view(view(is), at(0), at(0), true);
                let (mut was, mut out) = (vec![], vec![]);
                for n in 0..3600u64 {
                    // (the game, by the stick as it was 8 ms before)
                    if n % 8 == 3 && n >= 8 {
                        let push = if n < until { 0.0 } else { crate::stick::zooms((0.0, stick(n as f64 - 8.0))) };
                        if push != 0.0 {
                            goal = if on { goal } else { is };
                            let next = (goal + push * (most - least) / 0.5 * 0.008).clamp(least, most);
                            let (rate, left) = ((next - goal) / 0.008, (-0.008f64 / 0.03).exp());
                            (is, goal) = ((next - rate * 0.03 + (is - goal + rate * 0.03) * left).clamp(least, most), next);
                        }
                        on = push != 0.0;
                    }
                    was.push(is);
                    if n % 4 == 1 && stick(n as f64) != read {
                        read = stick(n as f64);
                        tracker.turn(at(n), (0.0, read));
                    }
                    // a look every 60 ms, of the map 40 ms before it, had 90 after
                    if n % 60 == phase && n >= 200 {
                        tracker.view(view(was[n as usize - 130]), at(n - 90), at(n), true);
                    }
                    if n % 17 == 9 {
                        tracker.turned(at(n));
                        let (v, is) = (tracker.at(at(n)).unwrap(), view(is));
                        out.push((n, [(0.0, 0.0), (3840.0, 2160.0)].map(|q| { let p = v.to_screen(is.to_art(q)); (p.0 - q.0).hypot(p.1 - q.1) }).into_iter().fold(0.0, f64::max)));
                    }
                }
                let worst = |from: u64, to: u64| out.iter().filter(|o| (from..to).contains(&o.0)).map(|o| o.1).fold(0.0, f64::max);
                assert!(worst(800, until) < 3.0, "{what}: {:.0} px off a map that stands, looks {phase} ms in", worst(800, until));
                // (held on, a look has to say that the map zooms after all)
                let from = if what == "held on" { until + 260 } else { until };
                assert!(worst(from, 3600) < 90.0, "{what}: {:.0} px off, looks {phase} ms in: {out:.0?}", worst(from, 3600));
            }
        }
    }

    /// The camera's stick held as the map comes up does not zoom the pins; let go and pushed again it does.
    #[test]
    fn a_right_stick_held_as_the_map_comes_up() {
        let t0 = Instant::now() + Duration::from_secs(5);
        let at = |n: u64| t0 + Duration::from_millis(n);
        let v = View { by: 0.6, at: (1000.0, 1000.0) };
        for held in [true, false] {
            let mut tracker = Tracker::default();
            tracker.of(BIG, 2.0, None);
            tracker.view(v, at(0), at(0), true);
            if held {
                tracker.held(at(1), (0.0, 0.0), (0.0, 1.0));
            }
            tracker.turn(at(1), (0.0, 1.0));
            let mut by = |n: u64| { tracker.turned(at(n)); tracker.at(at(n)).unwrap().by };
            let least = (5..300).step_by(16).map(&mut by).fold(1.0, f64::min);
            assert_eq!(least == v.by, held, "{least}");
            if held {
                tracker.turn(at(300), (0.0, 0.0));
                tracker.turned(at(350));
                tracker.turn(at(700), (0.0, 1.0));
                (700..900).step_by(16).for_each(|n| tracker.turned(at(n)));
                assert!(tracker.at(at(900)).unwrap().by < 0.55, "the next push is the map's");
            }
        }
    }

    /// Glances at a map that stands do not move the pins (each is a pixel or two off, this way and that); one that is
    /// clearly elsewhere does. A view older than the last taken in is not taken in. Another zoom is taken at once.
    #[test]
    fn views_of_a_map_that_stands_and_views_out_of_turn() {
        let t0 = Instant::now() + Duration::from_secs(5);
        let at = |n: u64| t0 + Duration::from_millis(n);
        let mut t = Tracker::default();
        t.of(SIZE, 1.0, None);
        let v = View { by: 0.5, at: (1000.0, 800.0) };
        t.view(v, at(0), at(100), true);
        assert_eq!(t.at(at(200)), Some(v));
        for (n, off) in [(300u64, 1.2), (340, -0.9), (380, 0.7)] {
            t.view(View { by: 0.5, at: (1000.0 + off, 800.0 - off) }, at(n), at(n + 40), false);
        }
        assert_eq!(t.at(at(600)), Some(v), "a glance a pixel or two off");
        for n in [700u64, 740, 780, 820, 860] {
            t.view(View { by: 0.5, at: (1010.0, 800.0) }, at(n), at(n + 40), false);
        }
        let is = t.at(at(990)).unwrap().at;
        assert!((is.0 - 1010.0).abs() < 1.0 && (is.1 - 800.0).abs() < 1.0, "glances 20 px off: {is:?}");
        // (let in over a few frames, not at once)
        t.view(View { by: 0.5, at: (1014.0, 800.0) }, at(1000), at(1100), true);
        let on_the_way = t.at(at(1120)).unwrap().at.0;
        assert!(on_the_way > 1009.5 && on_the_way < 1013.5, "{on_the_way}");
        assert_eq!(t.at(at(1300)).map(|v| v.at), Some((1014.0, 800.0)));
        // older than the last
        t.view(View { by: 0.5, at: (900.0, 800.0) }, at(950), at(1400), true);
        assert_eq!(t.at(at(1500)).map(|v| v.at), Some((1014.0, 800.0)));
        // another zoom: at once, and the zoom is known to be changing
        assert!(!t.zooming(at(1600)));
        t.view(View { by: 0.45, at: (1100.0, 850.0) }, at(1600), at(1700), false);
        assert_eq!(t.at(at(1701)), Some(View { by: 0.45, at: (1100.0, 850.0) }));
        assert!(t.zooming(at(1800)) && t.stirring(at(1800)) && !t.zooming(at(2400)));
        t.wheel(at(3000), 0.0, None);
        assert!(t.zooming(at(3500)) && t.stirring(at(3500)) && !t.stirring(at(4000)));
        t.forget();
        assert_eq!(t.at(at(4100)), None);
        // glances that have the map elsewhere than the looks do, of a map the looks have standing: not believed,
        // however many; once the looks show it somewhere else too, they are
        let mut t = Tracker::default();
        t.of(SIZE, 1.0, None);
        for n in [0u64, 100, 200, 300, 400, 500] {
            t.view(v, at(n), at(n + 60), true);
            t.view(View { by: 0.5, at: (1100.0, 850.0) }, at(n + 40), at(n + 70), false);
        }
        assert_eq!(t.at(at(600)), Some(v), "glances 200 px from where the looks have a standing map");
        t.view(View { by: 0.5, at: (1040.0, 800.0) }, at(600), at(660), true);
        t.view(View { by: 0.5, at: (1060.0, 800.0) }, at(650), at(680), false);
        let is = t.at(at(900)).unwrap().at;
        assert!(is.0 >= 1059.0, "the looks show it moving: the glance is believed (and the map taken to go on): {is:?}");
    }

    /// The map zoomed without the wheel (a controller, the map's own buttons), then dragged at once: the glances keep the
    /// zoom they are given, and every look is older than the last glance. The look's zoom is taken all the same, and
    /// the pins have the map to a few pixels at the corners while it is dragged and once it stands.
    #[test]
    fn a_zoom_not_by_the_wheel_is_set_right_while_the_map_is_dragged() {
        let t0 = Instant::now() + Duration::from_secs(5);
        let at = |n: u64| t0 + Duration::from_millis(n);
        let middle = (960.0, 540.0);
        let hand = |n: u64| if n < 1400 { 0.0 } else { 0.4 * (n.min(2400) - 1400) as f64 };
        // 2.808 to 2.424 times the art, about the picture's middle, in 200 ms; the map goes with the hand
        let truth = |n: u64| {
            let by = 1.0 / 2.808 + (1.0 / 2.424 - 1.0 / 2.808) * (n.clamp(1000, 1200) - 1000) as f64 / 200.0;
            View { by, at: (1000.0 - by * (middle.0 + hand(n)), 800.0 - by * middle.1) }
        };
        let mut t = Tracker::default();
        t.of(SIZE, 1.0, None);
        t.view(truth(0), at(0), at(60), true);
        let (mut looks, mut glances): (Vec<(u64, u64)>, Vec<(u64, u64, View)>) = (vec![], vec![]);
        let mut worst = (0.0f64, 0);
        for n in (100..3000).step_by(4) {
            t.mouse(at(n), Some((500 + hand(n) as i32, 400)), (1390..2420).contains(&n), false);
            if (1000..1204).contains(&n) {
                t.stir(at(n));
            }
            if n % 120 == 0 {
                looks.push((n + 100, n));
            }
            if n % 40 == 0 && t.stirring(at(n)) {
                // (as `glance` tells it: the middle of the picture where it is, at the zoom given unless it may be changing)
                let (is, near) = (truth(n), t.at(at(n)).unwrap());
                let by = if t.zooming(at(n)) { is.by } else { near.by };
                let mid = is.to_art(middle);
                glances.push((n + 12, n, View { by, at: (mid.0 - by * middle.0, mid.1 - by * middle.1) }));
            }
            for (_, of, v) in glances.extract_if(.., |g| g.0 <= n) {
                t.view(v, at(of), at(n), false);
            }
            for (_, of) in looks.extract_if(.., |l| l.0 <= n) {
                t.view(truth(of), at(of), at(n), true);
            }
            let (is, v) = (truth(n), t.at(at(n)).unwrap());
            let off = [(0.0, 0.0), (1920.0, 1080.0)].map(|q| { let p = v.to_screen(is.to_art(q)); (p.0 - q.0).hypot(p.1 - q.1) }).into_iter().fold(0.0, f64::max);
            if n > 1460 && off > worst.0 {
                worst = (off, n);
            }
        }
        assert!(worst.0 < 40.0, "{:.1} px off at the corners, {} ms in", worst.0, worst.1);
    }

    /// A notch of the wheel: the map is taken to be where it sends it, at once, the ground under the pointer where it
    /// was; pictures of the map on its way say nothing; a glance after it that has the zoom all but so leaves it, a
    /// look that tells it a little better sets it without the zoom being said to change again; a view of another zoom
    /// altogether is the map's (the wheel did something else). At the largest the map is shown, a notch in is nothing.
    #[test]
    fn the_wheel_says_where_the_map_is_going() {
        let t0 = Instant::now() + Duration::from_secs(5);
        let at = |n: u64| t0 + Duration::from_millis(n);
        let mut t = Tracker::default();
        t.of(SIZE, 1.0, None);
        let v = View { by: 1.0, at: (1000.0, 800.0) };
        t.view(v, at(0), at(100), true);
        let p = (600.0, 300.0);
        t.wheel(at(1000), 2.0, Some(p));
        let to = t.at(at(1001)).unwrap();
        assert!((to.by * IDYLL.notch * IDYLL.notch - 1.0).abs() < 1e-9, "{to:?}");
        let (a, b) = (v.to_art(p), to.to_art(p));
        assert!((a.0 - b.0).abs() < 1e-6 && (a.1 - b.1).abs() < 1e-6, "the ground under the pointer: {a:?} then {b:?}");
        assert!(!t.zoom_stands(at(1050)) && t.zoom_stands(at(1130)) && t.zooming(at(1500)));
        // on its way there: as large as the game had it at each frame of the screen, the ground under the pointer the same
        assert_eq!(t.on_its_way(at(1003)), Some(v));
        for (ms, large) in [(4 + 8, 1.0415), (4 + 25, 1.1010), (4 + 58, 1.1580), (4 + 200, 1.1864)] {
            let on = t.on_its_way(at(1000 + ms)).unwrap();
            assert!((1.0 / on.by - large).abs() < 0.004, "{ms}: {}", 1.0 / on.by);
            assert!((on.to_art(p).0 - a.0).abs() < 1e-6 && (on.to_art(p).1 - a.1).abs() < 1e-6);
        }
        assert!(t.zoom_known(at(1050)));
        // (at the largest a notch in changes nothing, and nothing is less known for it)
        let mut far = Tracker::default();
        far.of(SIZE, 1.0, None);
        far.view(View { by: 1.0 / IDYLL.most * IDYLL.notch, at: (1000.0, 800.0) }, at(0), at(100), true);
        far.wheel(at(1000), 1.0, Some(p));
        far.wheel(at(1060), 1.0, Some(p));
        assert!(!far.zoom_stands(at(1070)) && far.zoom_known(at(1070)));
        // a picture taken 60 ms after the wheel: the map on its way
        t.view(View { by: 0.93, at: (1020.0, 810.0) }, at(1100), at(1150), false);
        assert_eq!(t.at(at(1160)), Some(to));
        // a glance after it has arrived, its zoom as the wheel said (as glances are given it): it stays, and stands
        t.view(to, at(1200), at(1250), false);
        assert_eq!(t.at(at(1260)), Some(to));
        assert!(t.zoom_stands(at(1260)));
        // the look tells the zoom two parts in a thousand better: taken, and the zoom is not said to change again
        let better = View { by: to.by * 1.002, at: (to.at.0 - 0.6, to.at.1 - 0.4) };
        t.view(better, at(1300), at(1420), true);
        assert_eq!(t.at(at(1600)).map(|v| v.by), Some(better.by));
        assert!(t.zoom_stands(at(1421)), "no going off again for that");
        // another notch, and the map did not zoom (a view of the old zoom after the notch's time): the map's
        t.wheel(at(2000), 1.0, Some(p));
        assert!(!t.zoom_stands(at(2001)));
        t.view(better, at(2200), at(2320), true);
        assert_eq!(t.at(at(2400)), Some(better));
        // at its largest a notch in is nothing
        let mut t = Tracker::default();
        t.of(SIZE, 1.0, None);
        let largest = View { by: 1.0 / IDYLL.most, at: (1000.0, 800.0) };
        t.view(largest, at(0), at(100), true);
        t.wheel(at(1000), 1.0, Some(p));
        assert_eq!(t.at(at(1001)), Some(largest));
        assert!(t.zoom_stands(at(1001)));
        // Astra's map goes further with each notch, and there is more to come: as its pictures had it, four notches in
        let mut t = Tracker::default();
        t.of(SIZE, 2.0, None);
        t.zooms(crate::world::REGIONS[2].wheel_zooms());
        t.view(View { by: 0.595782, at: (1056.54, 1935.94) }, at(0), at(100), true);
        for n in 0..4 {
            t.wheel(at(1000 + n * 60), 1.0, Some((2000.0, 1000.0)));
        }
        let to = t.at(at(1400)).unwrap();
        assert!((to.by / 0.380108 - 1.0).abs() < 0.001 && (to.at.0 - 1488.39).abs() < 2.0 && (to.at.1 - 2151.19).abs() < 2.0, "{to:?}");
    }
}
