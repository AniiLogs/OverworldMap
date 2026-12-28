//! A part of the game's picture that is read seldom (the prompts beside the player, the full map's coordinates, the
//! full map itself), each through a reader of its own in aLogs' shared capture. The app copies for each reader the box around all that reader
//! asked for in the last two seconds, at the pace it reads. Read through the minimap's reader, as up to 0.5.5, these
//! parts made that box span most of the picture, 30 times a second: 2.0 to 3.2 ms a copy at 4K where the minimap alone
//! takes 0.1 (capture_cost, 21 Dec 2026), the app's processor share five times as much, and one minimap picture in ten
//! not there in time. A reader of its own costs its own small part at its own slow pace. The full map's reader wants
//! the whole picture, but a quarter of its size at 4K is all a look at it uses: the app has the graphics card average it
//! down before it is copied (`whole`), a sixteenth of the bytes.

use alogs_capture::shared::SharedCapture;
use alogs_sanctum::cv::Mat;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub struct Part {
    reader: SharedCapture,
    asked: Option<Instant>,
}

impl Part {
    /// `tag`: which of this process's extra readers (1 to 15, each with a slot of its own).
    pub fn new(tag: u32) -> Part {
        Part { reader: SharedCapture::new(tag), asked: None }
    }

    /// The part `sub` (x, y, w, h in client pixels) of the game's picture (`size` across and down) as BGR, or None while
    /// the app has no fresh picture of it (the first time asked, for one: asked again a moment later it is there).
    pub fn read(&mut self, hwnd: usize, size: (i32, i32), sub: (i32, i32, i32, i32)) -> Option<Mat> {
        let im = self.reader.read_area(hwnd, shares(size, sub)?, 0)?;
        bgr(im.width, im.height, im.data)
    }

    /// `read`, averaged down by the graphics card before the app copies it: every 2 or 4 pixels one (1: as it is, and so where
    /// the app can't). A glance's part at 4K read so is a quarter of the bytes, had 8 ms after its picture in the middle, not
    /// 22, and 1.5 ms of work to read, not 6 (28 Dec 2026).
    pub fn small(&mut self, hwnd: usize, size: (i32, i32), sub: (i32, i32, i32, i32), shrink: u8) -> Option<Mat> {
        let im = self.reader.read_area(hwnd, shares(size, sub)?, shrink)?;
        bgr(im.width, im.height, im.data)
    }

    /// The same, wanted `every` so long from now on; with it when the game showed it, which may have been a while ago (the
    /// app copies no more often than it is asked, and gives the last copy again until there is a new one).
    pub fn paced(&mut self, hwnd: usize, size: (i32, i32), sub: (i32, i32, i32, i32), every: Duration) -> Option<(Mat, Instant)> {
        let since = self.asked.replace(Instant::now()).map_or(every, |a| a.elapsed());
        self.reader.interval = pace(every, since);
        let m = self.read(hwnd, size, sub)?;
        // (the app says how old the image was that it copied, a tenth of a second and more with the graphics card busy;
        // where it can't, this is the time of the copy)
        Some((m, Instant::now() - self.since(self.reader.frame_time)))
    }

    /// The whole picture as BGR, averaged down `shrink` times each way (2 or 4; 0 for as it is) by the graphics card
    /// before the app copies it. An app that cannot gives it whole: what comes is to be measured, not assumed.
    #[cfg(test)]
    pub fn whole(&mut self, hwnd: usize, shrink: u8) -> Option<Mat> {
        let mut m = self.whole_rgb(hwnd, shrink)?;
        to_bgr(&mut m);
        Some(m)
    }

    /// The same as the app gives it, red first: for telling one picture from the next, which needs no turning of it
    /// (`to_bgr` when it is to be looked at after all).
    pub fn whole_rgb(&mut self, hwnd: usize, shrink: u8) -> Option<Mat> {
        #[cfg(test)]
        if let Some((m, _)) = PLAYED.lock().unwrap().as_ref() {
            return Some(m.clone());
        }
        let im = self.reader.read_area(hwnd, (0.0, 0.0, 1.0, 1.0), shrink)?;
        (im.width > 0 && im.height > 0 && im.data.len() == im.width * im.height * 3).then(|| Mat { w: im.width, h: im.height, c: 3, data: im.data })
    }

    /// Which picture the last read was: when the app copied it (two reads of one picture give the same).
    pub fn stamp(&self) -> f64 {
        self.reader.picture_time
    }

    /// How old the picture last read is: since the app copied it.
    pub fn age(&self) -> Duration {
        self.since(self.reader.picture_time)
    }

    fn since(&self, time: f64) -> Duration {
        #[cfg(test)]
        if let Some((_, taken)) = PLAYED.lock().unwrap().as_ref() {
            return taken.elapsed();
        }
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64());
        Duration::from_secs_f64((now - time).clamp(0.0, 1.5))
    }
}

/// A test's own picture of the game (as the app gives it, and when it was taken), read instead of the game's.
#[cfg(test)]
pub static PLAYED: std::sync::Mutex<Option<(Mat, std::time::Instant)>> = std::sync::Mutex::new(None);

/// A picture as the app gives it (RGB) made ours (BGR), or back.
pub fn to_bgr(m: &mut Mat) {
    m.data.chunks_exact_mut(3).for_each(|p| p.swap(0, 2));
}

/// The app's picture (RGB) as ours (BGR); None for one that isn't whole.
fn bgr(w: usize, h: usize, mut data: Vec<u8>) -> Option<Mat> {
    (w > 0 && h > 0 && data.len() == w * h * 3).then(|| {
        data.chunks_exact_mut(3).for_each(|p| p.swap(0, 2));
        Mat { w, h, c: 3, data }
    })
}

/// The reader tells the app how often it wants a picture by how often it asks, seven tenths of what it said before and
/// three of the time since the last call: what it is to have said before, so that the app knows a new pace at once.
fn pace(every: Duration, since: Duration) -> f64 {
    (every.as_secs_f64() - 0.3 * since.as_secs_f64()) * 1e3 / 0.7
}

/// A part of the picture as shares of it, left, top, right and bottom; None when none of it is on the picture.
fn shares((w, h): (i32, i32), (x, y, pw, ph): (i32, i32, i32, i32)) -> Option<(f64, f64, f64, f64)> {
    let (x0, y0, x1, y1) = (x.max(0), y.max(0), (x + pw).min(w), (y + ph).min(h));
    (w > 0 && h > 0 && x1 > x0 && y1 > y0).then(|| (f64::from(x0) / f64::from(w), f64::from(y0) / f64::from(h), f64::from(x1) / f64::from(w), f64::from(y1) / f64::from(h)))
}

/// The part aLogs gives for one asked for. Shares go to it in 65535ths, and what it copies for them is rounded outward (its
/// capture.rs, `wanted`): mostly a pixel more at the left and the top.
pub fn given((w, h): (i32, i32), part: (i32, i32, i32, i32)) -> (i32, i32, i32, i32) {
    let Some((x0, y0, x1, y1)) = shares((w, h), part) else { return part };
    let of = |share: f64, all: i32| (share * 65535.0) as i64 * i64::from(all);
    let low = |share: f64, all: i32| (of(share, all) / 65535) as i32;
    let high = |share: f64, all: i32| ((of(share, all) + 65534) / 65535) as i32;
    let (left, top) = (low(x0, w), low(y0, h));
    (left, top, high(x1, w) - left, high(y1, h) - top)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Never less than what was asked for, and never more than a pixel on any side.
    #[test]
    fn a_part_given_holds_the_one_asked_for() {
        // (a part of the picture, as 0.5.21 found out: all that is read by it lies a pixel further right and down in it)
        assert_eq!(given((1920, 1080), (47, 592, 17, 288)), (46, 591, 18, 289));
        assert_eq!(given((3840, 2160), (0, 0, 3840, 2160)), (0, 0, 3840, 2160));
        for (w, h) in [(1280, 720), (1366, 768), (1920, 1080), (2560, 1440), (3440, 1440), (3840, 2160), (5120, 2160)] {
            for i in 0..400 {
                let (x, y) = (i * 7919 % (w - 40), i * 104_729 % (h - 40));
                let (pw, ph) = (1 + i * 31 % (w - x), 1 + i * 17 % (h - y));
                let g = given((w, h), (x, y, pw, ph));
                let (left, top, right, foot) = (x - g.0, y - g.1, g.0 + g.2 - x - pw, g.1 + g.3 - y - ph);
                assert!([left, top, right, foot].iter().all(|n| (0..=1).contains(n)), "{w}x{h}: {:?} given for {:?}", g, (x, y, pw, ph));
            }
        }
    }

    /// Asked for once in a quarter of a second, and now at every turn: the app hears of it with this very call.
    #[test]
    fn a_new_pace_is_told_at_once() {
        let ms = |n: f64| Duration::from_secs_f64(n / 1e3);
        for (every, since) in [(33.0, 250.0), (33.0, 33.0), (100.0, 35.0), (250.0, 100.0), (33.0, 5000.0)] {
            let said = 0.7 * pace(ms(every), ms(since)) + 0.3 * since;
            assert!((said - every).abs() < 1e-6, "{every} after {since}: {said}");
        }
    }

    #[test]
    fn a_part_is_asked_for_as_its_share_of_the_picture() {
        assert_eq!(shares((3840, 2160), (1920, 540, 960, 540)), Some((0.5, 0.25, 0.75, 0.5)));
        // what hangs over the edge is cut, and a part off the picture is none
        assert_eq!(shares((1000, 1000), (900, -50, 300, 100)), Some((0.9, 0.0, 1.0, 0.05)));
        assert_eq!(shares((1000, 1000), (1000, 0, 50, 50)), None);
        assert_eq!(shares((0, 0), (0, 0, 10, 10)), None);
    }
}
