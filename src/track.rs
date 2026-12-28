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
/// The same with the arrow still seen: as the game's map opens, the minimap shows next to nothing under its arrow for
/// 0.2 to 0.5 s. Not kept through it, our map went, came back and went again, each time the game's was opened (some 110
/// times in two days of the owner's log, 22 and 23 Dec 2026).
const BLANK: Duration = Duration::from_millis(800);
/// And for a player on the move, or of ground that says too little for a moment: hidden after `SHOWN` the map blinked
/// off for a fifth of a second and up as the player went, and was back at the very place it would have had. Something
/// else in the minimap's place still ends it at once (`cover`), and so does the arrow gone. No longer than it takes them
/// to go 5 m (`HERE`): gliding at 40 m a second over the sea, the place was up to 18 m off (measure.rs `rides`).
const DOUBTED: Duration = Duration::from_millis(600);
/// Back from such a stretch, the place near by may be a look-alike: the whole map has this long to agree.
const DOUBT: Duration = Duration::from_millis(1500);
/// Between two ways the minimap is drawn the game glides for about 0.3 s: while it does, every size between them is tried,
/// each this many times the one before (2% off, a place still holds well), for this long after the ground last told the
/// place, and one is taken when the place holds by this much.
const GLIDE: (f64, Duration, f64) = (1.04, Duration::from_millis(1000), 1.0);
/// Not told for this long is such a stretch.
const UNTOLD: Duration = Duration::from_millis(400);
/// A sure search of the whole map and the place followed agree when they are this close, in art pixels (5 m): further,
/// the search is right and the place is set there.
const HERE: f64 = 8.0;
/// A place read this many art pixels from where the player was expected is taken as it is.
const APART: f64 = 3.0;
/// How far around a place the player may turn up at they are looked for, in art pixels.
const REACH: i32 = 28;
/// Taken there when the art is no further off than this and the place holds by this much: a minimap still coming in over
/// the bare sky around Astra fitted twice in 720 tries by 6.4 and 6.7, held by 0.4 (measure.rs `arrivals`). The next look
/// is 30 ms on.
const CLEAR: (f64, f64) = (6.0, 0.6);
/// Where the player clicked to go: off by no more, held by so much, and the next of the places so many times as far off.
const AIMED: (f64, f64, f64) = (14.0, 0.5, 1.15);
/// The whole map is asked again this often while following.
const CHECK_ALIKE: Duration = Duration::from_secs(3);
const CHECK: Duration = Duration::from_secs(20);

/// The minimap read as drawn at one size, and the art it is compared with: drawn much smaller, the game shrinks the art,
/// and a copy at half its size (World::half) is what it looks like. Places are the whole art's.
pub struct View<'a> {
    look: Look,
    art: &'a Mat,
    by: f64,
}

impl View<'_> {
    pub fn new<'a>(mm: &Mat, ui: f64, zoom: f64, cone: Option<f64>, tone: &Tone, world: &'a World) -> View<'a> {
        let (art, by) = match &world.half {
            Some((half, _)) if zoom < 0.8 => (half, 2.0),
            _ => (&*world.art, 1.0),
        };
        View { look: Look::new(mm, ui, zoom * by, cone, tone), art, by }
    }

    fn fit(&self, f: Fit) -> Fit {
        Fit { at: (f.at.0 * self.by, f.at.1 * self.by), ..f }
    }

    fn own(&self, at: P2) -> P2 {
        (at.0 / self.by, at.1 / self.by)
    }

    pub fn around(&self, near: P2, reach: i32) -> Fit {
        self.fit(self.look.around(self.art, self.own(near), (f64::from(reach) / self.by).ceil() as i32))
    }

    fn expected(&self, near: P2, reach: i32) -> Fit {
        self.fit(self.look.expected(self.art, self.own(near), (f64::from(reach) / self.by).ceil() as i32))
    }

    fn alone(&self, fit: &Fit) -> bool {
        self.look.alone(self.art, &Fit { at: self.own(fit.at), ..*fit })
    }
}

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
    /// The last look found nothing like the minimap where the player was, or next to nothing on it (BLANK).
    blank: bool,
    /// Something else altogether is where the minimap was (sight.rs): shown nowhere until a place is read again.
    covered: bool,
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
    pub fn whole(&self, mm: &Mat, ui: f64, cone: Option<f64>) -> impl Fn(&World, &dyn Fn(f64) -> bool) -> Option<(Found, f64)> + Send + Sync + use<> {
        let (mm, tone) = (mm.clone(), self.tone);
        move |world, better| find_unless(&mm, ui, cone, world, &tone, better)
    }

    /// Whether the place may be shown now: read a moment ago and sure. `arrow`: the minimap itself shows.
    pub fn shows(&self, arrow: bool, now: Instant) -> bool {
        if self.covered {
            return false;
        }
        // or seen standing still since (`near`)
        self.shown.max(self.still).is_some_and(|t| {
            let age = now.saturating_duration_since(t);
            let speed = self.speed.0.hypot(self.speed.1);
            let still = speed < STILL;
            age <= SHOWN || arrow && age <= DOUBTED && speed * age.as_secs_f64() <= HERE || still && (!arrow && age <= COVERED || self.blank && age <= BLANK)
        })
    }

    /// A loading screen, a menu or the full map took the minimap's place.
    pub fn cover(&mut self) {
        self.covered = true;
    }

    /// The whole map is asked at once whether it agrees with the place just set.
    pub fn ask_soon(&mut self) {
        self.agreed = None;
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
        let mut view = View::new(mm, ui, self.zoom, cone, &self.tone, world);
        self.blank = !view.look.useful();
        if self.blank {
            self.why = "the minimap shows too little";
            return None;
        }
        let ahead = self.ahead(when);
        let mut fit = ahead.map(|(at, reach)| view.expected(at, reach));
        // into or out of an area the game draws another way
        if let (Some(ahead), Some(had)) = (ahead, &fit)
            && let Some((zoom, other, found)) = self.redrawn(mm, ui, cone, world, ahead, had, now)
        {
            (self.zoom, view, fit) = (zoom, other, Some(found));
            self.alone.1 = 0;
        }
        let place = self.near(&view, fit, when, now);
        if let Some(p) = place.filter(|_| self.off < 5.0 && self.held > 1.0) {
            self.tone.learn(&view.look, view.art, view.own(p), 0.02);
        }
        place
    }

    /// Where the player is expected in a picture taken at `when`, and how far around they may be; None for the same picture
    /// again.
    fn ahead(&self, when: Instant) -> Option<(P2, i32)> {
        let (at, last) = (self.at?, self.last?);
        let dt = when.saturating_duration_since(last).as_secs_f64();
        // walking, riding and flying stay well under 250 map pixels a second
        // (from a search: as far as a rider gets meanwhile)
        (dt >= 0.004).then(|| ((at.0 + self.speed.0 * dt.min(0.4), at.1 + self.speed.1 * dt.min(0.4)), (6.0 + 250.0 * dt).min(if dt > 0.5 { 110.0 } else { 60.0 }) as i32))
    }

    /// The minimap drawn another way than last (Region::zooms) or on the way there: how, and the place then. Nothing while
    /// it is as it was, or none holds better.
    fn redrawn<'a>(&self, mm: &Mat, ui: f64, cone: Option<f64>, world: &'a World, (expected, reach): (P2, i32), had: &Fit, now: Instant) -> Option<(f64, View<'a>, Fit)> {
        let ways: Vec<f64> = world.region.zooms(expected).collect();
        let between = !ways.contains(&self.zoom);
        if ways.len() < 2 && !between || had.followed() && had.holds() && !between || self.told.is_none_or(|t| now.saturating_duration_since(t) > GLIDE.1) {
            return None;
        }
        let tried = |zoom: f64| {
            let view = View::new(mm, ui, zoom, cone, &self.tone, world);
            let fit = view.look.useful().then(|| view.expected(expected, reach))?;
            (fit.followed() && fit.held > GLIDE.2 && fit.off < had.off).then_some((zoom, view, fit))
        };
        let best = |a: Option<(f64, View<'a>, Fit)>, b: Option<(f64, View<'a>, Fit)>| match (a, b) {
            (Some(a), Some(b)) => Some(if b.2.off < a.2.off { b } else { a }),
            (a, b) => a.or(b),
        };
        let usual = ways.iter().filter(|z| **z != self.zoom).map(|z| tried(*z)).fold(None, best);
        // fits as well as the right size does: held 2% off it, a place still holds by about 2 and by 3 at it
        if usual.as_ref().is_some_and(|u| u.2.held > 1.5) {
            return usual;
        }
        let (least, most) = ways.iter().fold((self.zoom, self.zoom), |(a, b), z| (a.min(*z), b.max(*z)));
        std::iter::successors(Some(least * GLIDE.0), |z| Some(z * GLIDE.0)).take_while(|z| *z < most).map(tried).fold(usual, best)
    }

    fn near(&mut self, view: &View, fit: Option<Fit>, when: Instant, now: Instant) -> Option<P2> {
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
        let ((expected, _), fit) = (self.ahead(when)?, fit?);
        (self.off, self.held) = (fit.off, fit.held);
        if !fit.followed() {
            (self.why, self.blank) = ("nothing like the minimap near the place", true);
            return None;
        }
        // pinned down: worse a few pixels away whichever way, and no stretch of road or coast further on fits as well
        // (the second costs as much as the look itself, and the ground changes slowly: every fourth look, and at once when
        // the place is not where it was expected, which is how a hop to such a stretch shows)
        let apart = (fit.at.0 - expected.0).hypot(fit.at.1 - expected.1);
        if fit.holds() && (self.alone.1 == 0 || apart > APART) {
            self.alone = (view.alone(&fit), 3);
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
        (self.shown, self.covered) = (Some(when), false);
        self.at
    }

    /// The place the game's own map said, checked against the minimap: a little around it, as the player may have moved.
    /// Only where the ground pins it down: about as like the art and no worse a few pixels away is what a wrong place
    /// looks like too. (Before 0.5.6 that was taken: of five places set this way on 20 and 21 Dec 2026, three held by
    /// nothing; one was Astra's place on Breezy Plains' map, two a cave's on the world's.)
    pub fn checked(&self, mm: &Mat, ui: f64, cone: Option<f64>, world: &World, near: P2) -> Option<(Fit, f64)> {
        world.region.zooms(near).filter_map(|zoom| {
            let view = View::new(mm, ui, zoom, cone, &self.tone, world);
            view.look.useful().then(|| (view.around(near, 40), zoom)).filter(|f| f.0.followed() && f.0.holds())
        }).min_by(|a, b| a.0.off.total_cmp(&b.0.off))
    }

    /// Which of these places, if any, the minimap shows, a little around each (arrive.rs): the ground pins it down there,
    /// nothing close by fits as well, and no other of them does. As sure as a place found by a whole search must be.
    /// `aimed`: the one the player clicked on the game's map, taken of a minimap still coming in, if it is the best of
    /// them all.
    pub fn arrived(&self, mm: &Mat, ui: f64, cone: Option<f64>, world: &World, spots: &[P2], aimed: Option<P2>) -> Option<(Fit, f64)> {
        let mut views: Vec<(f64, View)> = vec![];
        for p in spots {
            for zoom in world.region.zooms(*p) {
                if !views.iter().any(|v| v.0 == zoom) {
                    views.push((zoom, View::new(mm, ui, zoom, cone, &self.tone, world)));
                }
            }
        }
        views.retain(|v| v.1.look.useful());
        let asked: Vec<(usize, P2)> = spots.iter().flat_map(|p| {
            let zooms: Vec<f64> = world.region.zooms(*p).collect();
            views.iter().enumerate().filter(move |(_, v)| zooms.contains(&v.0)).map(|(i, _)| (i, *p))
        }).collect();
        let mut fits: Vec<(usize, Fit)> = place::side_by_side(asked.len(), 4, |i| (asked[i].0, views[asked[i].0].1.around(asked[i].1, REACH)));
        fits.sort_by(|a, b| a.1.off.total_cmp(&b.1.off));
        let (v, best) = *fits.first()?;
        let next = fits.iter().find(|f| (f.1.at.0 - best.at.0).hypot(f.1.at.1 - best.at.1) > 24.0).map_or(99.0, |f| f.1.off);
        let found = Found { at: best.at, off: best.off, next, held: best.held, shift: best.shift };
        if aimed.is_some_and(|a| (a.0 - best.at.0).hypot(a.1 - best.at.1) < f64::from(REACH) * 1.5) && best.off <= AIMED.0 && best.held >= AIMED.1 && next >= best.off * AIMED.2 {
            return Some((best, views[v].0));
        }
        (found.sure() && best.off <= CLEAR.0 && best.held >= CLEAR.1 && views[v].1.alone(&best)).then_some((best, views[v].0))
    }
}

/// The player looked for on a whole world's map: the best place, and how the minimap is drawn there.
#[cfg(test)]
pub fn find(mm: &Mat, ui: f64, cone: Option<f64>, world: &World, tone: &Tone) -> Option<(Found, f64)> {
    find_unless(mm, ui, cone, world, tone, &|_| false)
}

/// `find`, given up early where another map has a clearly better place (`place::search_unless`).
fn find_unless(mm: &Mat, ui: f64, cone: Option<f64>, world: &World, tone: &Tone, better: &dyn Fn(f64) -> bool) -> Option<(Found, f64)> {
    let look = Look::whole(mm, ui, place::DRAWN, cone, tone);
    let best = place::search_unless(&look, &world.art, &world.small, better).map(|f| (f, place::DRAWN));
    // from further away: asked too unless this one is as good as the right place is
    if let (Some(zoom), Some((half, small))) = (world.region.far, &world.half)
        && !best.is_some_and(|b| b.0.sure() && b.0.off < 5.0 || !b.0.sure() && better(b.0.off))
    {
        let far = place::search_unless(&Look::whole(mm, ui, zoom * 2.0, cone, tone), half, small, better).map(|f| (Found { at: (f.at.0 * 2.0, f.at.1 * 2.0), ..f }, zoom));
        return [best, far].into_iter().flatten().min_by(|a, b| b.0.sure().cmp(&a.0.sure()).then(a.0.off.total_cmp(&b.0.off)));
    }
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

    /// By hand: what a search costs on each of a world's maps (`OW_DATA`, `OW_WORLD`), of a minimap made from the first
    /// cave's art and of one from the world's own.
    #[test]
    #[ignore]
    fn what_a_search_costs() {
        let data = std::path::PathBuf::from(std::env::var("OW_DATA").unwrap());
        let w = crate::world::kept(&data, &REGIONS[std::env::var("OW_WORLD").map_or(1, |s| s.parse().unwrap())]).unwrap();
        let tone = Tone::default();
        let maps: Vec<&World> = std::iter::once(&w).chain(w.floors.iter().map(|f| &**f)).collect();
        for of in &maps {
            let Some(p) = of.pins.get(of.pins.len() / 2) else { continue };
            let mm = minimap(&of.art, (f64::from(p.x), f64::from(p.y)), 2.0, &tone, 30.0);
            println!("  a minimap of {}:", of.region.name);
            for on in &maps {
                let t = std::time::Instant::now();
                let got = find(&mm, 2.0, Some(30.0), on, &tone);
                println!("    looked for on {}: {} ms, {}", on.region.name, t.elapsed().as_millis(), got.map_or("nothing".into(), |g| format!("{} off {:.1}", if g.0.sure() { "sure" } else { "unsure" }, g.0.off)));
            }
        }
    }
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
        World { region: &REGIONS[0], number: 0, sorted: Default::default(), small: place::Small::new(&art), half: None, art, pins: vec![], icons: vec![], kinds: vec![], links: Default::default(), floors: vec![], outline: vec![], within: None, beside: vec![], said: Default::default(), twins: Default::default(), turns: None, things: Default::default() }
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
            // (carried on along the way it had while the ground doesn't say)
            if track.shows(true, now) && track.followed(now) {
                let p = track.at.unwrap();
                assert!((p.0 - at.0).hypot(p.1 - at.1) < 8.0, "{k}: carried on to {p:?} at {at:?}");
            }
            if at.0 < 480.0 {
                on_land += usize::from(p.is_some());
            } else if at.0 > 640.0 {
                at_sea += usize::from(p.is_some());
            }
        }
        assert!(on_land >= 45 && at_sea == 0, "{on_land} {at_sea}");
        // covered by a menu, a player who stood still stays shown a little longer; one who rode doesn't
        let now = t0 + Duration::from_millis(700);
        let mut stood = Track::default();
        stood.set(at, t0, t0, place::DRAWN);
        assert!(stood.shows(false, now) && !stood.shows(true, now));
        stood.speed = (30.0, 0.0);
        assert!(!stood.shows(false, now));
    }

    /// The game's map opening: nothing on the minimap for half a second, its arrow still there. A player who stood keeps
    /// the map through it, one who walks for a little less, one who glides doesn't; and nobody for longer, or once something else is there.
    #[test]
    fn shown_while_the_minimap_is_blank_for_a_moment() {
        let world = coast();
        let tone = Tone::default();
        let nothing = Mat { data: vec![0; 0], ..minimap(&world.art, (380.0, 300.0), 2.0, &tone, 30.0) };
        let nothing = Mat { data: vec![0; nothing.w * nothing.h * nothing.c], ..nothing };
        for (speed, seen) in [(0.0, 800), (0.3, 600), (2.0, 200)] {
            let t0 = Instant::now();
            let mut track = Track::default();
            let mut at = (380.0, 300.0);
            track.set(at, t0, t0, place::DRAWN);
            let mut when = t0;
            for k in 1..=30u64 {
                when = t0 + Duration::from_millis(33 * k);
                at.0 += speed;
                let mm = minimap(&world.art, at, 2.0, &tone, 30.0);
                track.step(&mm, 2.0, place::camera(&mm, None), &world, when, when);
            }
            let had = track.at.unwrap();
            assert!(track.shows(true, when));
            for k in 1..=40u64 {
                let now = when + Duration::from_millis(33 * k);
                assert_eq!(track.step(&nothing, 2.0, None, &world, now, now), None);
                assert_eq!(track.shows(true, now), 33 * k <= seen, "{speed} {k}");
                assert_eq!(track.shows(false, now), 33 * k <= if speed == 0.0 { 1500 } else { 200 }, "no arrow, {speed} {k}");
                assert_eq!(track.at, Some(had));
            }
            assert!(track.shows(true, when));
            track.cover();
            assert!(!track.shows(true, when));
        }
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

    /// Astra's minimap glides to a view from further away and back: the place stays shown all the way, and a search finds
    /// it seen from there too.
    #[test]
    fn followed_while_the_minimap_zooms_out_and_back() {
        let art = Arc::new(world());
        let region = &REGIONS[2];
        let world = World { region, number: 0, sorted: Default::default(), small: place::Small::new(&art), half: crate::world::half(region, &art), art, pins: vec![], icons: vec![], kinds: vec![], links: Default::default(), floors: vec![], outline: vec![], within: None, beside: vec![], said: Default::default(), twins: Default::default(), turns: None, things: Default::default() };
        let far = region.far.unwrap();
        let tone = Tone::default();
        // drawn at a size: the art resized to it, as the test's own minimap draws one art pixel at DRAWN
        let seen = |at: P2, zoom: f64| {
            let k = zoom / place::DRAWN;
            let (w, h) = ((world.art.w as f64 * k) as usize, (world.art.h as f64 * k) as usize);
            let mut small = Mat::new(w, h, 3);
            for (i, v) in small.data.iter_mut().enumerate() {
                let (x, y, c) = (i / 3 % w, i / 3 / w, i % 3);
                let of = |a: usize, most: usize| ((a as f64 / k) as usize).min(most - 1)..(((a + 1) as f64 / k).ceil() as usize).min(most);
                let (mut sum, mut n) = (0u32, 0u32);
                for y in of(y, world.art.h) {
                    for x in of(x, world.art.w) {
                        (sum, n) = (sum + u32::from(world.art.data[(y * world.art.w + x) * 3 + c]), n + 1);
                    }
                }
                *v = (sum / n.max(1)) as u8;
            }
            minimap(&small, (at.0 * k, at.1 * k), 2.0, &tone, 30.0)
        };
        let t0 = Instant::now();
        let mut track = Track::default();
        let mut at = (420.0, 340.0);
        track.set(at, t0, t0, place::DRAWN);
        let mut hidden = 0;
        for k in 1..=60u64 {
            let now = t0 + Duration::from_millis(33 * k);
            at.0 += 1.0;
            // 10 pictures as usual, 10 on the way out, 15 there, 10 back, 15 as usual
            let out = match k { 0..=10 => 0.0, 11..=20 => (k - 10) as f64 / 10.0, 21..=35 => 1.0, 36..=45 => (45 - k) as f64 / 10.0, _ => 0.0 };
            let zoom = place::DRAWN + (far - place::DRAWN) * out;
            let mm = seen(at, zoom);
            match track.step(&mm, 2.0, place::camera(&mm, None), &world, now, now) {
                Some(p) => assert!((p.0 - at.0).hypot(p.1 - at.1) < 3.0, "{k}: shown {p:?} at {at:?}, drawn {zoom:.2} read {:.2}", track.zoom),
                None => hidden += 1,
            }
            if k == 30 {
                assert_eq!(track.zoom, far);
                let (f, z) = find(&mm, 2.0, place::camera(&mm, None), &world, &tone).unwrap();
                assert!(f.sure() && z == far && (f.at.0 - at.0).hypot(f.at.1 - at.1) < 3.0, "{f:?} {z}");
            }
        }
        assert_eq!(track.zoom, place::DRAWN);
        assert!(hidden <= 2, "hidden in {hidden} pictures");
    }
}
