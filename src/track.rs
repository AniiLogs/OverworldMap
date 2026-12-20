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
const NOTHING: f64 = 0.2;
/// ...and there a player is only shown where they were heading for this long: after it nobody could say.
const BLIND: Duration = Duration::from_secs(1);
/// Back from such a stretch, the place near by may be a look-alike: the whole map has this long to agree.
const DOUBT: Duration = Duration::from_millis(1500);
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
    /// How far off the art was, and how much more it is a few pixels away (place.rs Fit).
    pub off: f64,
    held: f64,
    /// The last search that wasn't sure, and when its picture was taken.
    likely: Option<(Found, Instant)>,
    /// How this screen shows the art's colours.
    tone: Tone,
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
        *self = Track { begun: Some(now), zoom, at: Some(at), last: Some(when), told: Some(now), agreed: Some(now), tone: self.tone, ..Track::default() };
    }

    /// Followed now: read a moment ago, or only just found.
    pub fn going(&self, now: Instant) -> bool {
        [self.last, self.begun].into_iter().flatten().any(|t| now.saturating_duration_since(t) < LOST)
    }

    /// The minimap shows ground with nothing to go by (the open sea): the player may be anywhere by now.
    pub fn blind(&self, now: Instant) -> bool {
        self.at.is_some() && self.told.is_some_and(|t| now.saturating_duration_since(t) > BLIND) && self.off <= place::FOLLOWED
    }

    /// The minimap read for `search`.
    pub fn whole(&self, mm: &Mat, ui: f64, cone: Option<f64>) -> impl FnOnce(&World) -> Option<(Found, f64)> + Send + use<> {
        let (mm, tone) = (mm.clone(), self.tone);
        move |world| find(&mm, ui, cone, world, &tone)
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
        let sure = found.filter(|(f, _)| f.sure() || self.likely.is_some_and(|(b, t)| f.again(&b, taken.saturating_duration_since(t).as_secs_f64())));
        self.likely = found.filter(|_| sure.is_none()).map(|f| (f.0, taken));
        let going = self.going(now);
        let here = |f: &Found| self.at.is_some_and(|t| (t.0 - f.at.0).hypot(t.1 - f.at.1) < 25.0 + place::FASTEST * now.saturating_duration_since(taken).as_secs_f64());
        if going && found.is_some_and(|(f, _)| here(&f)) {
            self.doubt = None;
        }
        match (sure, found) {
            (Some((f, _)), _) if going && here(&f) => Answer::GoesOn,
            (Some((f, zoom)), _) => {
                self.tone = self.tone.shifted(f.shift);
                self.set(f.at, taken, now, zoom);
                Answer::Found
            }
            _ if going => Answer::GoesOn,
            (None, Some((f, _))) if f.off < 9.0 => Answer::Unsure,
            _ => Answer::Elsewhere,
        }
    }

    /// The place in the next picture, taken at `when`; None when nothing near the last one is like it, or nobody could
    /// say any more.
    pub fn step(&mut self, mm: &Mat, ui: f64, cone: Option<f64>, world: &World, when: Instant, now: Instant) -> Option<P2> {
        let look = Look::new(mm, ui, self.zoom, cone, &self.tone);
        if !look.useful() {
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
            return None; // the same picture again
        }
        let expected = (at.0 + self.speed.0 * dt.min(0.4), at.1 + self.speed.1 * dt.min(0.4));
        // walking, riding and flying stay well under 250 map pixels a second
        // (from a search: as far as a rider gets meanwhile)
        let reach = (6.0 + 250.0 * dt).min(if dt > 0.5 { 110.0 } else { 60.0 }) as i32;
        let fit = look.expected(&world.art, expected, reach);
        (self.off, self.held) = (fit.off, fit.held);
        if !fit.followed() {
            return None;
        }
        if fit.held >= NOTHING {
            // the ground says something again after a while of nothing: near by may be wrong by now
            if self.told.is_some_and(|t| now.saturating_duration_since(t) > Duration::from_secs(1)) {
                (self.agreed, self.doubt) = (None, Some(now));
            }
            self.told = Some(now);
        } else if self.told.is_none_or(|t| now.saturating_duration_since(t) > BLIND) {
            return None;
        }
        if self.doubt.is_some_and(|t| now.saturating_duration_since(t) > DOUBT) {
            return None;
        }
        // the place is sure to a fraction of a pixel and mostly taken as it is, the less the more the ground looks alike;
        // the speed is eased in, it carries the drawing
        let trust = if fit.held < NOTHING { 0.0 } else { (0.3 + fit.held * 0.3).clamp(0.3, 0.6) };
        let now_at = (expected.0 + trust * (fit.at.0 - expected.0), expected.1 + trust * (fit.at.1 - expected.1));
        let ease = (dt / 0.12 * trust / 0.6).min(1.0);
        for (v, (n, o)) in [(&mut self.speed.0, (now_at.0, at.0)), (&mut self.speed.1, (now_at.1, at.1))] {
            *v += ((n - o) / dt - *v) * ease;
        }
        (self.at, self.last) = (Some(now_at), Some(when));
        self.at
    }

    /// The place the game's own map said, checked against the minimap: a little around it, as the player may have moved.
    pub fn checked(&self, mm: &Mat, ui: f64, cone: Option<f64>, world: &World, near: P2) -> Option<(Fit, f64)> {
        world.region.zooms(near).filter_map(|zoom| {
            let look = Look::new(mm, ui, zoom, cone, &self.tone);
            look.useful().then(|| (look.around(&world.art, near, 40), zoom)).filter(|f| f.0.followed())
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
        _ => Some((Found { at: close.at, off: close.off, shift: close.shift, next: best.map_or(99.0, |b| b.0.off) }, zoom)),
    }
}
