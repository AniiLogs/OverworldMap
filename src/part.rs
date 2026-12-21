//! A part of the game's picture that is read seldom (the prompts beside the player, the full map's coordinates), each
//! through a reader of its own in aLogs' shared capture. The app copies for each reader the box around all that reader
//! asked for in the last two seconds, at the pace it reads. Read through the minimap's reader, as up to 0.5.5, these
//! parts made that box span most of the picture, 30 times a second: 2.0 to 3.2 ms a copy at 4K where the minimap alone
//! takes 0.1 (capture_cost, 21 Dec 2026), the app's processor share five times as much, and one minimap picture in ten
//! not there in time. A reader of its own costs its own small part at its own slow pace.

use alogs_capture::shared::SharedCapture;
use alogs_sanctum::cv::Mat;

pub struct Part {
    reader: SharedCapture,
}

impl Part {
    /// `tag`: which of this process's extra readers (1 to 15, each with a slot of its own).
    pub fn new(tag: u32) -> Part {
        Part { reader: SharedCapture::new(tag) }
    }

    /// The part `sub` (x, y, w, h in client pixels) of the game's picture (`size` across and down) as BGR, or None while
    /// the app has no fresh picture of it (the first time asked, for one: asked again a moment later it is there).
    pub fn read(&mut self, hwnd: usize, size: (i32, i32), sub: (i32, i32, i32, i32)) -> Option<Mat> {
        let im = self.reader.read_area(hwnd, shares(size, sub)?, 0)?;
        (im.width > 0 && im.height > 0 && im.data.len() == im.width * im.height * 3).then(|| {
            let mut data = im.data;
            data.chunks_exact_mut(3).for_each(|p| p.swap(0, 2));
            Mat { w: im.width, h: im.height, c: 3, data }
        })
    }
}

/// A part of the picture as shares of it, left, top, right and bottom; None when none of it is on the picture.
fn shares((w, h): (i32, i32), (x, y, pw, ph): (i32, i32, i32, i32)) -> Option<(f64, f64, f64, f64)> {
    let (x0, y0, x1, y1) = (x.max(0), y.max(0), (x + pw).min(w), (y + ph).min(h));
    (w > 0 && h > 0 && x1 > x0 && y1 > y0).then(|| (f64::from(x0) / f64::from(w), f64::from(y0) / f64::from(h), f64::from(x1) / f64::from(w), f64::from(y1) / f64::from(h)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_part_is_asked_for_as_its_share_of_the_picture() {
        assert_eq!(shares((3840, 2160), (1920, 540, 960, 540)), Some((0.5, 0.25, 0.75, 0.5)));
        // what hangs over the edge is cut, and a part off the picture is none
        assert_eq!(shares((1000, 1000), (900, -50, 300, 100)), Some((0.9, 0.0, 1.0, 0.05)));
        assert_eq!(shares((1000, 1000), (1000, 0, 50, 50)), None);
        assert_eq!(shares((0, 0), (0, 0, 10, 10)), None);
    }
}
