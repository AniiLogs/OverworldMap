//! Where the player is, as the game's own map says it: opened (M), it writes their place in metres under the world's
//! name ("-1459, 0805"). It is read from aLogs' picture while the minimap is covered, and used as the place to look
//! first once the minimap is back. (With a spot on the map selected the game writes that spot's place instead, so it is
//! always checked against the minimap before it counts.)

use alogs_sanctum::cv::{self, Interp, Mat};
use alogs_sanctum::ocr::OcrService;

/// The words' place at 1080p, from the left and from the bottom of the game's picture: (x, up, w, h).
const WORDS: (f64, f64, f64, f64) = (306.0, 102.0, 150.0, 40.0);

/// The part of the game's picture (px) to read.
pub fn part((w, h): (i32, i32), ui: f64) -> (i32, i32, i32, i32) {
    let x = (WORDS.0 * ui) as i32;
    let y = h - (WORDS.1 * ui) as i32;
    (x, y, ((WORDS.2 * ui) as i32).min(w - x), (WORDS.3 * ui) as i32)
}

/// Metres east and north of the world's own zero.
pub fn read(ocr: &OcrService, words: &Mat, ui: f64) -> Option<(f64, f64)> {
    let big = bigger(words, 3.0 / ui);
    parse(&ocr.read(&big)).or_else(|| apart(ocr, &big))
}

/// The words bigger, white on dark turned to dark on white.
fn bigger(words: &Mat, k: f64) -> Mat {
    let big = cv::resize(words, 0, 0, k, k, Interp::Cubic);
    let data = big.data.chunks_exact(3).flat_map(|p| {
        let v = 255 - p[0].min(p[1]).min(p[2]);
        [v; 3]
    }).collect();
    Mat { data, ..big }
}

/// Two numbers of four figures, a minus before them when there is one: the game pads them ("0805").
fn parse(text: &str) -> Option<(f64, f64)> {
    let mut found: Vec<f64> = vec![];
    let (mut figures, mut minus) = (String::new(), false);
    let mut before = ' ';
    for c in text.chars().chain([' ']) {
        let c = match c {
            '—' | '–' | '−' | '_' | '~' => '-',
            c => figure(c).unwrap_or(c),
        };
        if c.is_ascii_digit() {
            if figures.is_empty() {
                minus = before == '-';
            }
            figures.push(c);
        } else if !figures.is_empty() && !(c == ' ' && figures.len() < 4) {
            if figures.len() != 4 {
                return None;
            }
            found.push(figures.parse::<f64>().ok()? * if minus { -1.0 } else { 1.0 });
            figures.clear();
        }
        if c != ' ' {
            before = c;
        }
    }
    (found.len() == 2).then(|| (found[0], found[1]))
}

/// The two numbers read each on its own (`big`: dark on white, three times 1080p's size), for when the reader makes
/// nothing of them together: "-1111" is no writing to it at all, at any size (Sub-Idyllian Ruins, 24 Dec 2026: the full
/// map's pins waited for that place). The game draws a line under each number: found by it, the figures stand above it
/// with a gap between any two, and four as narrow as a one are 1111. None without the lines: no place is written there.
fn apart(ocr: &OcrService, big: &Mat) -> Option<(f64, f64)> {
    let mut all: Vec<u8> = big.data.iter().step_by(3).copied().collect();
    all.sort_unstable();
    let (dark, light) = (f64::from(all[all.len() / 100]), f64::from(all[all.len() / 2]));
    let mid = (dark + (light - dark) * 0.45) as u8;
    let ink = |x: usize, y: usize| big.data[(y * big.w + x) * 3] < mid;
    // (a line is a pixel thin, and on a small screen far fainter than the figures)
    let faint = (dark + (light - dark) * 0.75) as u8;
    let lined = |x: usize, y: usize| big.data[(y * big.w + x) * 3] < faint;
    // the lines: the first row down with two runs of ink, each longer than any figure is wide
    let runs = |y: usize| {
        let (mut runs, mut from) = (vec![], None);
        for x in 0..=big.w {
            match (x < big.w && lined(x, y), from) {
                (true, None) => from = Some(x),
                (false, Some(f)) => {
                    runs.push((f, x));
                    from = None;
                }
                _ => {}
            }
        }
        runs.retain(|r| r.1 - r.0 >= 70);
        runs
    };
    // (it is where the game's own layout has it, in the lower part)
    let (line, two) = (big.h * 3 / 5..big.h).map(|y| (y, runs(y))).find(|(_, r)| r.len() == 2)?;
    let bottom = line.checked_sub(3)?;
    let mut said = [0.0; 2];
    for (n, &(x0, x1)) in two.iter().enumerate() {
        // (a little wider than its line)
        let (x0, x1) = (x0.saturating_sub(4), (x1 + 4).min(big.w));
        // what stands above the line, by the columns with ink: how wide and how high, and how far down it begins
        let (mut marks, mut from) = (vec![], None);
        for x in x0..=x1 {
            match (x < x1 && (0..bottom).any(|y| ink(x, y)), from) {
                (true, None) => from = Some(x),
                (false, Some(f)) => {
                    let rows: Vec<usize> = (0..bottom).filter(|&y| (f..x).any(|x| ink(x, y))).collect();
                    marks.push((x - f, rows[rows.len() - 1] + 1 - rows[0]));
                    from = None;
                }
                _ => {}
            }
        }
        let high = marks.iter().map(|m| m.1).max()?;
        let figures: Vec<_> = marks.iter().filter(|m| m.1 * 4 >= high * 3).collect();
        let minus = marks.first().is_some_and(|m| m.1 * 3 <= high && m.0 * 5 >= high);
        let value = if figures.len() == 4 && figures.iter().all(|m| m.0 * 2 <= m.1) {
            1111.0
        } else {
            // on white, with room around it, and no line
            let (w, h, room) = (x1 - x0, bottom, 30);
            let mut alone = Mat { w: w + 2 * room, h: h + 2 * room, c: 3, data: vec![255; (w + 2 * room) * (h + 2 * room) * 3] };
            for y in 0..h {
                let to = ((y + room) * alone.w + room) * 3;
                alone.data[to..to + w * 3].copy_from_slice(&big.data[(y * big.w + x0) * 3..(y * big.w + x1) * 3]);
            }
            let text: String = ocr.read(&alone).chars().filter_map(figure).collect();
            if text.len() != 4 {
                return None;
            }
            text.parse::<f64>().ok()?
        };
        said[n] = if minus { -value } else { value };
    }
    Some((said[0], said[1]))
}

/// A figure, or a letter read for one.
fn figure(c: char) -> Option<char> {
    match c {
        '0'..='9' => Some(c),
        'O' | 'o' | 'Q' | 'D' => Some('0'),
        'l' | 'I' | '|' => Some('1'),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// By hand: what is read of the words on pictures of the game's map (`OW_PICS`, a folder), together and each on
    /// its own.
    #[test]
    #[ignore]
    fn read_from_pictures() {
        let ocr = OcrService::new(Some("en-US"));
        let mut pics: Vec<_> = std::fs::read_dir(std::env::var("OW_PICS").unwrap()).unwrap().flatten().map(|e| e.path()).collect();
        pics.sort();
        for p in pics {
            let img = image::open(&p).unwrap().to_rgb8();
            let m = Mat { w: img.width() as usize, h: img.height() as usize, c: 3, data: img.pixels().flat_map(|p| [p[2], p[1], p[0]]).collect() };
            // (a small picture is of the words alone)
            let (ui, words) = if m.w < 700 { (m.h as f64 / WORDS.3, m.clone()) } else {
                let ui = m.h as f64 / 1080.0;
                let (x, y, w, h) = part((m.w as i32, m.h as i32), ui);
                (ui, m.roi(x as usize, y as usize, w as usize, h as usize))
            };
            let big = bigger(&words, 3.0 / ui);
            let t = std::time::Instant::now();
            let got = read(&ocr, &words, ui);
            println!("{}: {got:?} in {} ms | {:?}, each on its own {:?}", p.file_name().unwrap().to_string_lossy(), t.elapsed().as_millis(), ocr.read(&big), apart(&ocr, &big));
        }
    }

    #[test]
    fn the_games_way_of_writing_a_place_is_read() {
        assert_eq!(parse("-1459, 0805"), Some((-1459.0, 805.0)));
        assert_eq!(parse("—1459, O8O5 "), Some((-1459.0, 805.0)));
        assert_eq!(parse("0012, -0340"), Some((12.0, -340.0)));
        assert_eq!(parse("-14 59, 08 05"), Some((-1459.0, 805.0)));
        for other in ["", "Breezy Plains, 100 %", "----, ----", "135/600", "Lv.56~57", "1459", "145, 805", "1459, 0805, 0001"] {
            assert_eq!(parse(other), None, "{other}");
        }
    }
}
