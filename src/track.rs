//! Following the player on one world's map, picture by picture: near where they were and the speed says, with the whole
//! map asked now and then (place.rs does both). No clock of its own, so measure.rs follows made-up rides through the
//! very same code.

use crate::place::{self, Fit, Found, Look, Tone};
use crate::world::World;
use alogs_sanctum::cv::Mat;
use alogs_sanctum::vision::P2;
use std::time::{Duration, Instant};

/// Not read for this long: the whole map is searched (a teleport).
const LOST: Duration = Duration::from_millis(600);
/// Ground that differs by less than this (Fit::held) a few pixels away looks alike all around: the place is followed, but
/// the whole map is asked often. The open sea and the sky around Astra differ by nothing at all...
const ALIKE: f64 = 0.35;
const NOTHING: f64 = 0.1;
/// ...and there the place is only carried on along the player's speed, unseen, for this long: after it nobody could say.
const BLIND: Duration = Duration::from_secs(1);
/// A place is shown for this long after the picture it was read from, carried on along the player's speed for most of it
/// (draw.rs AHEAD): falling at 40 m a second it is then 2 m off at most. Longer only while the minimap itself is covered
/// and the player stood still.
const SHOWN: Duration = Duration::from_millis(200);
const COVERED: Duration = Duration::from_millis(1500);
const STILL: f64 = 1.5;
/// Back from such a stretch, the place near by may be a look-alike: the whole map has this long to agree.
const DOUBT: Duration = Duration::from_millis(1500);
/// Not told for this long is such a stretch.
const UNTOLD: Duration = Duration::from_millis(400);
/// A sure search of the whole map and the place followed agree when they are this close, in art pixels (5 m): further,
/// the search is right and the place is set there.
const HERE: f64 = 8.0;
/// A place read this many art pixels from where the player was expected is taken as it is.
const APART: f64 = 3.0;
/// The whole map is asked again this often while following.
const CHECK_ALIKE: Duration = Duration::from_secs(3);
const CHECK: Duration = Duration::from_secs(20);

#[derive(Default)]
#[cfg_attr(test, derive(Debug))]
pub struct Track {
    /// How the minimap is drawn now (Region::zooms); 0 until found.
    zoom: f64,
    pub at: Option<P2>,
    pub speed: P2,
    /// When the picture of the last place was taken.
    pub last: Option<Instant>,
    /// When it was set anew: a search of the whole map takes a moment, so its picture is old already.
    begun: Option<Instant>,
    /// When the ground last told the place, and the whole map last agreed with it.
    told: Option<Instant>,
    agreed: Option<Instant>,
    /// Since when the place is doubted (DOUBT).
    doubt: Option<Instant>,
    /// When the picture of the last place sure enough to show was taken.
    shown: Option<Instant>,
    /// See `blind`.
    bare: bool,
    /// No other place close by fits as well (place.rs `alone`), and after how many looks that is asked again.
    alone: (bool, u8),
    /// How far off the art was, and how much more it is a few pixels away (place.rs Fit).
    pub off: f64,
    held: f64,
    /// The last search that wasn't sure, and when its picture was taken.
    likely: Option<(Found, Instant)>,
    /// How this screen shows the art's colours.
    tone: Tone,
    /// Why the last look showed no place (for the log).
    pub why: &'static str,
    /// When the game's picture was last seen standing still with the place shown (`near`).
    still: Option<Instant>,
}

/// What a search of the whole map came to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Answer {
    /// Found, or found again elsewhere.
    Found,
    /// The place followed is right, or the search can't say: it goes on.
    GoesOn,
    /// Nothing sure yet, though the map has places like it.
    Unsure,
    /// Nothing on this map is like the minimap.
    Elsewhere,
}

impl Track {
    /// Another world or space: only how the screen looks is kept.
    pub fn forget(&mut self) {
        *self = Track { tone: self.tone, ..Track::default() };
    }

    pub fn set(&mut self, at: P2, when: Instant, now: Instant, zoom: f64) {
        *self = Track { begun: Some(now), zoom, at: Some(at), last: Some(when), told: Some(now), agreed: Some(now), shown: Some(when), tone: self.tone, ..Track::default() };
    }

    /// Followed now: read a moment ago, or only just found.
    pub fn going(&self, now: Instant) -> bool {
        [self.last, self.begun, self.still].into_iter().flatten().any(|t| now.saturating_duration_since(t) < LOST)
    }

    /// The minimap shows ground with nothing to tell the place by (the open sea, the sky, one straight edge): what the last
    /// look or search came to.
    pub fn blind(&self) -> bool {
        self.bare
    }

    /// The minimap read for `search`.
    pub fn whole(&self, mm: &Mat, ui: f64, cone: Option<f64>) -> impl Fn(&World) -> Option<(Found, f64)> + Send + use<> {
        let (mm, tone) = (mm.clone(), self.tone);
        move |world| find(&mm, ui, cone, world, &tone)
    }

    /// Whether the place may be shown now: read a moment ago and sure. `arrow`: the minimap itself shows.
    pub fn shows(&self, arrow: bool, now: Instant) -> bool {
        // or seen standing still since (`near`)
        self.shown.max(self.still).is_some_and(|t| {
            let age = now.saturating_duration_since(t);
            age <= SHOWN || (!arrow && age <= COVERED && self.speed.0.hypot(self.speed.1) < STILL)
        })
    }

    /// How long ago the place was last sure enough to show.
    pub fn shown_ago(&self, now: Instant) -> Option<Duration> {
        self.shown.map(|t| now.saturating_duration_since(t))
    }

    /// How the minimap is drawn now (Region::zooms).
    pub fn zoom(&self) -> f64 {
        self.zoom
    }

    pub fn held(&self) -> f64 {
        self.held
    }

    /// The picture taken at `when` was followed, shown or not.
    pub fn followed(&self, when: Instant) -> bool {
        self.last == Some(when)
    }

    /// The whole map is to be asked while following: at once where the ground says something again, often where it looks
    /// alike, seldom anywhere.
    pub fn asks(&self, now: Instant) -> bool {
        self.agreed.is_none_or(|t| now.saturating_duration_since(t) > if self.held < ALIKE { CHECK_ALIKE } else { CHECK })
    }

    /// Asked now; its answer comes to `searched`.
    pub fn asked(&mut self, now: Instant) {
        self.agreed = Some(now);
    }

    /// What a search said, its picture taken at `taken`.
    pub fn searched(&mut self, found: Option<(Found, f64)>, taken: Instant, now: Instant) -> Answer {
        // found by two looks, the way between them is the player's speed
        let twice = found.zip(self.likely).filter(|((f, _), (b, t))| !f.sure() && f.again(b, taken.saturating_duration_since(*t).as_secs_f64()))
            .map(|((f, _), (b, t))| { let dt = taken.saturating_duration_since(t).as_secs_f64().max(0.05); ((f.at.0 - b.at.0) / dt, (f.at.1 - b.at.1) / dt) });
        let sure = found.filter(|(f, _)| f.sure() || twice.is_some());
        self.likely = found.filter(|_| sure.is_none()).map(|f| (f.0, taken));
        let going = self.going(now);
        if !going {
            // like the art somewhere, yet nowhere for sure
            self.bare = sure.is_none() && found.is_some_and(|(f, _)| f.off <= place::FOLLOWED);
        }
        // where the place followed was when the search's picture was taken
        let since = self.last.map_or(0.0, |t| t.saturating_duration_since(taken).as_secs_f64());
        let then = self.at.map(|t| (t.0 - self.speed.0 * since, t.1 - self.speed.1 * since));
        let here = |f: &Found, within: f64| then.is_some_and(|t| (t.0 - f.at.0).hypot(t.1 - f.at.1) < within);
        if going && sure.is_some_and(|(f, _)| here(&f, HERE)) {
            self.doubt = None;
        }
        match (sure, found) {
            (Some((f, _)), _) if going && here(&f, HERE) => Answer::GoesOn,
            (Some((f, zoom)), _) => {
                self.tone = self.tone.shifted(f.shift);
                self.set(f.at, taken, now, zoom);
                self.speed = twice.unwrap_or_default();
                Answer::Found
            }
            _ if going => Answer::GoesOn,
            (None, Some((f, _))) if f.off < 9.0 => Answer::Unsure,
            _ => Answer::Elsewhere,
        }
    }

    /// The place in the next picture, taken at `when`, when it is sure enough to show: None when nothing near the last one
    /// is like it, where the ground doesn't pin it down (it is carried on unseen for a while: `followed`), and while the
    /// whole map has yet to agree after such a stretch.
    pub fn step(&mut self, mm: &Mat, ui: f64, cone: Option<f64>, world: &World, when: Instant, now: Instant) -> Option<P2> {
        let look = Look::new(mm, ui, self.zoom, cone, &self.tone);
        if !look.useful() {
            self.why = "the minimap shows too little";
            return None;
        }
        let mut place = self.near(&look, world, when, now);
        // into or out of a close-up area: the other way it is drawn
        if place.is_none() && self.last.is_some_and(|t| when.saturating_duration_since(t) > Duration::from_millis(200))
            && let Some(here) = self.at
        {
            let drawn = self.zoom;
            for zoom in world.region.zooms(here).filter(|z| *z != drawn) {
                place = self.near(&Look::new(mm, ui, zoom, cone, &self.tone), world, when, now);
                if place.is_some() {
                    self.zoom = zoom;
                }
            }
        }
        if let Some(p) = place.filter(|_| self.off < 5.0 && self.held > 1.0) {
            self.tone.learn(&look, &world.art, p, 0.02);
        }
        place
    }

    fn near(&mut self, look: &Look, world: &World, when: Instant, now: Instant) -> Option<P2> {
        let (at, last) = (self.at?, self.last?);
        let dt = when.saturating_duration_since(last).as_secs_f64();
        if dt < 0.004 {
            // the same picture again: the game draws nothing new while nothing on screen moves (aLogs' capture log
            // counts these "standing still"; 200 to 500 ms when stopping or starting to move). The player is where the
            // picture showed them: still shown there, not carried on.
            if self.shown == Some(last) {
                (self.speed, self.told, self.still) = ((0.0, 0.0), Some(now), Some(now));
                return self.at;
            }
            return None;
        }
        let expected = (at.0 + self.speed.0 * dt.min(0.4), at.1 + self.speed.1 * dt.min(0.4));
        // walking, riding and flying stay well under 250 map pixels a second
        // (from a search: as far as a rider gets meanwhile)
        let reach = (6.0 + 250.0 * dt).min(if dt > 0.5 { 110.0 } else { 60.0 }) as i32;
        let fit = look.expected(&world.art, expected, reach);
        (self.off, self.held) = (fit.off, fit.held);
        if !fit.followed() {
            self.why = "nothing like the minimap near the place";
            return None;
        }
        // pinned down: worse a few pixels away whichever way, and no stretch of road or coast further on fits as well
        // (the second costs as much as the look itself, and the ground changes slowly: every fourth look, and at once when
        // the place is not where it was expected, which is how a hop to such a stretch shows)
        let apart = (fit.at.0 - expected.0).hypot(fit.at.1 - expected.1);
        if fit.holds() && (self.alone.1 == 0 || apart > APART) {
            self.alone = (look.alone(&world.art, &fit), 3);
        } else {
            self.alone.1 = self.alone.1.saturating_sub(1);
        }
        let holds = fit.holds() && self.alone.0;
        self.bare = !holds;
        if holds {
            // the ground says something again after a while of nothing: near by may be wrong by now
            if self.told.is_some_and(|t| now.saturating_duration_since(t) > UNTOLD) {
                (self.agreed, self.doubt) = (None, Some(now));
            }
            self.told = Some(now);
        } else if self.told.is_none_or(|t| now.saturating_duration_since(t) > BLIND) {
            self.why = "the ground has not pinned the place for a second";
            return None;
        }
        if self.doubt.is_some_and(|t| now.saturating_duration_since(t) > DOUBT) {
            self.why = "the whole map did not agree in time";
            return None;
        }
        // the place is sure to a fraction of a pixel and mostly taken as it is, the less the more the ground looks alike;
        // the speed is eased in, it carries the drawing
        // ...but a place pinned down some way from where it was expected (just found again, a sharp turn at speed) is
        // where the player is: taken whole, and the speed from the way there
        let whole = holds && apart > APART;
        let trust = if whole { 1.0 } else if fit.held < NOTHING { 0.0 } else { (0.3 + fit.held * 0.3).clamp(0.3, 0.6) };
        let now_at = (expected.0 + trust * (fit.at.0 - expected.0), expected.1 + trust * (fit.at.1 - expected.1));
        let ease = if whole && dt > 0.1 { 1.0 } else { (dt / 0.12 * trust / 0.6).min(1.0) };
        for (v, (n, o)) in [(&mut self.speed.0, (now_at.0, at.0)), (&mut self.speed.1, (now_at.1, at.1))] {
            *v += ((n - o) / dt - *v) * ease;
        }
        (self.at, self.last) = (Some(now_at), Some(when));
        if !holds || self.doubt.is_some() {
            self.why = if !holds { if fit.holds() { "a look-alike close by" } else { "the ground does not pin the place" } } else { "waiting for the whole map to agree" };
            return None;
        }
        self.shown = Some(when);
        self.at
    }

    /// The place the game's own map said, checked against the minimap: a little around it, as the player may have moved.
    /// Only where the ground pins it down: about as like the art and no worse a few pixels away is what a wrong place
    /// looks like too. (Before 0.5.6 that was taken: of five places set this way on 20 and 21 Dec 2026, three held by
    /// nothing; one was Astra's place on Breezy Plains' map, two a cave's on the world's.)
    pub fn checked(&self, mm: &Mat, ui: f64, cone: Option<f64>, world: &World, near: P2) -> Option<(Fit, f64)> {
        world.region.zooms(near).filter_map(|zoom| {
            let look = Look::new(mm, ui, zoom, cone, &self.tone);
            look.useful().then(|| (look.around(&world.art, near, 40), zoom)).filter(|f| f.0.followed() && f.0.holds())
        }).min_by(|a, b| a.0.off.total_cmp(&b.0.off))
    }
}

/// The player looked for on a whole world's map: the best place, and how the minimap is drawn there.
pub fn find(mm: &Mat, ui: f64, cone: Option<f64>, world: &World, tone: &Tone) -> Option<(Found, f64)> {
    let look = Look::whole(mm, ui, place::DRAWN, cone, tone);
    let best = place::search(&look, &world.art, &world.small).map(|f| (f, place::DRAWN));
    // the close-up area is small: looked over as it is
    let Some((zoom, [x0, y0, x1, y1])) = world.region.close else { return best };
    let look = Look::new(mm, ui, zoom, cone, tone);
    if !look.useful() || best.is_some_and(|b| b.0.sure()) {
        return best;
    }
    let close = look.around(&world.art, ((x0 + x1) / 2.0, (y0 + y1) / 2.0), 36);
    match best {
        Some((b, _)) if b.off <= close.off => best,
        _ => Some((Found { at: close.at, off: close.off, held: close.held, shift: close.shift, next: best.map_or(99.0, |b| b.0.off) }, zoom)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::place::tests::{minimap, world};
    use crate::world::REGIONS;
    use std::sync::Arc;

    /// Land on the left, then open sea: one flat colour.
    fn coast() -> World {
        let mut art = world();
        let w = art.w;
        for (i, p) in art.data.chunks_exact_mut(3).enumerate() {
            if i % w >= 560 {
                p.copy_from_slice(&[150, 120, 60]);
            }
        }
        let art = Arc::new(art);
        World { region: &REGIONS[0], small: place::Small::new(&art), art, pins: vec![], icons: vec![], kinds: vec![], links: Default::default(), floors: vec![], outline: vec![], within: None, beside: vec![], said: Default::default() }
    }

    /// The place the game's map said is taken where the minimap shows that very ground, and not where it shows ground
    /// that only looks about as much like it everywhere (the open sea here; another world's, a cave's).
    #[test]
    fn a_place_the_map_said_is_taken_only_where_the_ground_pins_it() {
        let world = coast();
        let tone = Tone::default();
        let track = Track::default();
        let on_land = minimap(&world.art, (380.0, 300.0), 2.0, &tone, 30.0);
        let got = track.checked(&on_land, 2.0, place::camera(&on_land, None), &world, (392.0, 310.0)).expect("the land pins it");
        assert!((got.0.at.0 - 380.0).hypot(got.0.at.1 - 300.0) < 2.0, "{:?}", got.0.at);
        // out at sea the map's place fits as well as any other: not taken
        let at_sea = minimap(&world.art, (760.0, 300.0), 2.0, &tone, 30.0);
        assert!(track.checked(&at_sea, 2.0, place::camera(&at_sea, None), &world, (770.0, 310.0)).is_none());
    }

    /// Riding from the land out to sea: shown to the pixel while the land pins the place down, not at all once nothing
    /// does, and never where the player isn't.
    #[test]
    fn shown_on_land_and_hidden_at_sea() {
        let world = coast();
        let tone = Tone::default();
        let t0 = Instant::now();
        let mut track = Track::default();
        let mut at = (380.0, 300.0);
        track.set(at, t0, t0, place::DRAWN);
        let (mut on_land, mut at_sea, mut last_shown) = (0, 0, t0);
        for k in 1..=200u64 {
            let now = t0 + Duration::from_millis(33 * k);
            at.0 += 2.0;
            let mm = minimap(&world.art, at, 2.0, &tone, 30.0);
            let p = track.step(&mm, 2.0, place::camera(&mm, None), &world, now, now);
            if let Some(p) = p {
                assert!((p.0 - at.0).hypot(p.1 - at.1) < 2.0, "{k}: shown {p:?} at {at:?}");
                last_shown = now;
            }
            // what the drawing goes by
            assert_eq!(track.shows(true, now), now.saturating_duration_since(last_shown) <= SHOWN, "{k}");
            if at.0 < 480.0 {
                on_land += usize::from(p.is_some());
            } else if at.0 > 640.0 {
                at_sea += usize::from(p.is_some());
            }
        }
        assert!(on_land >= 45 && at_sea == 0, "{on_land} {at_sea}");
        // covered by a menu, a player who stood still stays shown a little longer; one who rode doesn't
        let now = t0 + Duration::from_millis(600);
        let mut stood = Track::default();
        stood.set(at, t0, t0, place::DRAWN);
        assert!(stood.shows(false, now) && !stood.shows(true, now));
        stood.speed = (30.0, 0.0);
        assert!(!stood.shows(false, now));
    }

    /// Stopping: the game draws no new picture for a while, so the same one comes again. The place stays shown where it
    /// is, not carried on, and is followed on at once when the player moves again.
    #[test]
    fn shown_while_the_picture_stands_still() {
        let world = coast();
        let tone = Tone::default();
        let t0 = Instant::now();
        let mut track = Track::default();
        let mut at = (380.0, 300.0);
        track.set(at, t0, t0, place::DRAWN);
        let mut when = t0;
        for k in 1..=30u64 {
            when = t0 + Duration::from_millis(33 * k);
            at.0 += 2.0;
            let mm = minimap(&world.art, at, 2.0, &tone, 30.0);
            track.step(&mm, 2.0, place::camera(&mm, None), &world, when, when);
        }
        assert!(track.shows(true, when));
        // the same picture for 500 ms
        let mm = minimap(&world.art, at, 2.0, &tone, 30.0);
        for k in 1..=15u64 {
            let now = when + Duration::from_millis(33 * k);
            let p = track.step(&mm, 2.0, place::camera(&mm, None), &world, when, now);
            let p = p.unwrap_or_else(|| panic!("{k}: hidden while the picture stood still"));
            assert!((p.0 - at.0).hypot(p.1 - at.1) < 2.0, "{k}: shown {p:?} at {at:?}");
            assert!(track.shows(true, now) && track.going(now), "{k}");
            assert_eq!(track.speed, (0.0, 0.0));
        }
        // moving again
        let restart = when + Duration::from_millis(33 * 16);
        for k in 1..=10u64 {
            let now = restart + Duration::from_millis(33 * k);
            at.0 += 2.0;
            let mm = minimap(&world.art, at, 2.0, &tone, 30.0);
            let p = track.step(&mm, 2.0, place::camera(&mm, None), &world, now, now).unwrap_or_else(|| panic!("{k}: hidden after starting again"));
            assert!((p.0 - at.0).hypot(p.1 - at.1) < 2.0, "{k}: shown {p:?} at {at:?}");
        }
    }
}
