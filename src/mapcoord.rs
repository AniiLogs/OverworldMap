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
    // bigger, white on dark turned to dark on white
    let k = 3.0 / ui;
    let big = cv::resize(words, 0, 0, k, k, Interp::Cubic);
    let data = big.data.chunks_exact(3).flat_map(|p| {
        let v = 255 - p[0].min(p[1]).min(p[2]);
        [v; 3]
    }).collect();
    parse(&ocr.read(&Mat { data, ..big }))
}

/// Two numbers of four figures or more, a minus before them when there is one: the game pads them ("0805").
fn parse(text: &str) -> Option<(f64, f64)> {
    let mut found: Vec<f64> = vec![];
    let (mut figures, mut minus) = (String::new(), false);
    let mut before = ' ';
    for c in text.chars().chain([' ']) {
        let c = match c {
            'O' | 'o' | 'Q' | 'D' => '0',
            'l' | 'I' | '|' => '1',
            '—' | '–' | '−' | '_' | '~' => '-',
            c => c,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_games_way_of_writing_a_place_is_read() {
        assert_eq!(parse("-1459, 0805"), Some((-1459.0, 805.0)));
        assert_eq!(parse("—1459, O8O5 "), Some((-1459.0, 805.0)));
        assert_eq!(parse("0012, -0340"), Some((12.0, -340.0)));
        assert_eq!(parse("-14 59, 08 05"), Some((-1459.0, 805.0)));
        for other in ["", "----, ----", "135/600", "Lv.56~57", "1459", "145, 805", "1459, 0805, 0001"] {
            assert_eq!(parse(other), None, "{other}");
        }
    }
}
