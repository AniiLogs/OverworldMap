//! The game's list of what was just picked up ("Coral Branch x2"), read from pictures of it. However a thing was taken,
//! its loot is shown there, low at the game's left edge: a row for each item, with a bar in the colour of its quality,
//! its picture, its name and how many (of which one figure alone is read).
//!
//! While nothing stands there only the bars are looked for, in a strip of the picture 17 pixels wide (at 1080p). A name is
//! read as the prompts' names are (words.rs): drawn as the game would write it there, and laid over the picture. It is told
//! when it fits all along and the picture is nearer to it than to every other name of the game that looks like it: a wrong
//! name is worse than none. Of a row whose name nobody can tell, how long that name is can still be seen, by where its
//! number begins.
//!
//! Where things are is counted in the units of the game's interface, 4800 x 2700 of them on a 16:9 picture. The list
//! hangs at the picture's left and lower edges, so a picture of another shape has it there too.

use crate::gives::Gives;
use crate::words::{Font, Piece, Written};
use alogs_sanctum::cv::Mat;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::Path;

/// A part of the game's picture: its corner and size, in pixels.
type Part = (i32, i32, i32, i32);

const UNITS: (f64, f64) = (4800.0, 2700.0);
/// Where the middle of a row can stand, from the picture's top: 0 to 4 the list's own places, 5 to 7 those it has while a
/// card for using a thing at once pushes it down, 8 while two cards do.
pub const PLACES: [f64; 9] = [1544.0, 1680.0, 1816.0, 1952.0, 2088.0, 1864.0, 2000.0, 2136.0, 2074.0];
/// How near its place a row counts as standing there: it creeps the last of the way.
const NEAR: f64 = 9.0;

/// A bar: its middle from the picture's left edge, how wide and how tall it is.
const BAR: (f64, f64, f64) = (142.0, 12.0, 72.0);
/// The part the bars are looked for in: left, top, right, foot. And the one that has the names and numbers, too.
const BARS: (f64, f64, f64, f64) = (118.0, 1480.0, 160.0, 2200.0);
const ROWS: (f64, f64, f64, f64) = (118.0, 1480.0, 1210.0, 2200.0);
/// The bars' colours (red, green, blue): grey, green, blue, purple, gold.
const QUALITY: [[u8; 3]; 5] = [[189, 195, 209], [93, 188, 103], [81, 187, 255], [223, 114, 255], [255, 198, 75]];
/// The sixth quality's bar runs through these from its upper end, one every 6 units.
const RAINBOW: [[u8; 3]; 13] = [
    [174, 239, 255], [174, 239, 255], [174, 239, 255], [174, 239, 255], [191, 232, 252], [220, 220, 246], [248, 207, 241],
    [252, 194, 241], [218, 177, 251], [186, 172, 255], [148, 176, 255], [133, 180, 255], [130, 180, 255],
];
/// As far as a pixel may be from a colour to be of it (red, green and blue together). A row that still comes in or
/// fades is further off, and is none: its colour could be taken for another.
const LIKE: u32 = 36;

/// A name begins here, its letters this large; one too wide for its box gets smaller ones, down to the least, and is
/// cut when even those don't fit.
const BEGINS: f64 = 281.0;
const LARGE: f64 = 56.0;
const LEAST: f64 = 40.0;
const BOX: f64 = 700.0;
/// The number begins so far behind the name's box, always with an x, which is so wide.
const BEHIND: f64 = 32.0;
const X: f64 = 28.3;
/// What a number is written with; and a figure of it is at most so wide.
const NUMBER: &str = "x0123456789";
const FIGURE: f64 = 36.0;
/// The soft edges of a figure's neighbour reach so far into its place.
const EDGE: f64 = 5.0;
/// Between a name and its number nothing is written for at least so long.
const BARE: f64 = 27.0;
/// Where a number is looked for, its x alone may be this far off at first, and once its place is known the x with its first
/// figure this far; and so much further off any other place must be.
const X_ABOUT: f64 = 1.0;
const NUMBER_OFF: f64 = 0.6;
const CLEARLY: f64 = 0.15;
/// So far beside its place across the picture a row counts as standing there when its name's length is measured.
const CREEPS: f64 = 1.5;
/// The words stand a little lower than the interface's files have them (measured on the recorded rows, all alike).
const LOWER: f64 = 0.9;
/// A name is looked at from this far above the row's middle to this far below it.
const BAND: (f64, f64) = (34.0, 28.0);
/// Pictures larger than this many pixels to a unit (1080p) are averaged down to it first. A 720p one has so many.
const MOST: f64 = 0.4;
const SMALL: f64 = 1280.0 / UNITS.0;

/// A name is judged piece by piece, each this long (about two letters): the worst counts, so that one wrong letter in a
/// long name is not lost among the right ones. This much of a piece may be something else than the letters, in parts of
/// what the letters themselves stand out by.
const LONG: f64 = 40.0;
const OFF: f64 = 0.75;
/// The words may stand this many quarters of a pixel beside the place they are looked for at; until that is known so much
/// may be off.
const BESIDE: i8 = 3;
const ABOUT: f64 = 1.3;
/// So much of the x behind a name may be, judged by itself: a name of another length has it elsewhere.
const X_OFF: f64 = 0.8;
/// Names of the game that differ from another by no more than this in any piece look like it (all others by more than
/// OFF). For each of them the picture must be nearer to the name told: this far on the way to the other at most.
const ALIKE: f64 = 0.9;
const WAY: f64 = 0.35;

/// White, in a band's levels.
const WHITE: f64 = 255.0 * 8.0;
/// Letters less bright than this over their ground (of 255) are none, or a row about to go.
const FAINT: f64 = 25.0;
/// So many names are kept as drawn.
const KEPT: usize = 64;

/// A row's bar as a picture has it: which of PLACES it stands at, and the quality its colour stands for (1 grey, 2 green,
/// 3 blue, 4 purple, 5 gold, 6 rainbow).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bar {
    pub place: u8,
    pub quality: u8,
}

/// Pixels to a unit in a picture of this size.
fn scale(size: (i32, i32)) -> f64 {
    (f64::from(size.0) / UNITS.0).min(f64::from(size.1) / UNITS.1).max(1e-3)
}

/// How much lower than on a 16:9 picture the list stands on this one (units): it is as far from the foot of either.
fn lower(size: (i32, i32)) -> f64 {
    f64::from(size.1) / scale(size) - UNITS.1
}

fn part(size: (i32, i32), (left, top, right, foot): (f64, f64, f64, f64)) -> Part {
    let (k, low) = (scale(size), lower(size));
    let (x0, y0) = ((left * k).floor() as i32, ((top + low) * k).floor() as i32);
    let (x1, y1) = (((right * k).ceil() as i32).min(size.0), (((foot + low) * k).ceil() as i32).min(size.1));
    (x0, y0, x1 - x0, y1 - y0)
}

/// The part of the game's picture the bars are looked for in while none stands.
pub fn bars_part(size: (i32, i32)) -> Part {
    part(size, BARS)
}

/// The part with whole rows, for bars and names out of one picture.
pub fn words_part(size: (i32, i32)) -> Part {
    part(size, ROWS)
}

/// Whether a picture is this part of the game's.
fn fits(m: &Mat, part: Part) -> bool {
    m.c >= 3 && (m.w as i32, m.h as i32) == (part.2, part.3) && m.data.len() >= m.w * m.h * m.c
}

/// The quality whose colour a pixel (blue, green, red) has.
fn quality(p: &[u8]) -> Option<u8> {
    let far = |c: &[u8; 3]| u32::from(p[2].abs_diff(c[0])) + u32::from(p[1].abs_diff(c[1])) + u32::from(p[0].abs_diff(c[2]));
    // (each of them has a part of 188 or more: most of a world is told from them by that alone)
    if p[0].max(p[1]).max(p[2]) < 188 - LIKE as u8 {
        return None;
    }
    QUALITY.iter().position(|c| far(c) < LIKE).map(|n| n as u8 + 1).or_else(|| RAINBOW.iter().any(|c| far(c) < LIKE).then_some(6))
}

/// The bars of the rows that stand in a picture of this part of the game's (either of the two), top to bottom. A row on its
/// way up, since one above it has gone, stands at none of the places and is left out.
pub fn bars(m: &Mat, part: Part, size: (i32, i32)) -> Vec<Bar> {
    let (k, low) = (scale(size), lower(size));
    let column = (BAR.0 * k).floor() as i32 - part.0;
    if !fits(m, part) || column < 0 || column >= part.2 {
        return vec![];
    }
    let at = |x: usize, y: usize| &m.data[(y * m.w + x) * m.c..][..3];
    let column = column as usize;
    let mut found: Vec<Bar> = vec![];
    let mut y = 0;
    while y < m.h {
        let Some(q) = quality(at(column, y)) else {
            y += 1;
            continue;
        };
        let first = y;
        while y < m.h && quality(at(column, y)) == Some(q) {
            y += 1;
        }
        // as tall as a bar, and as wide in the middle and near its ends
        let tall = (y - first) as f64;
        if (tall - BAR.2 * k).abs() > 9.0 * k + 1.5 || !(1..=5).all(|n| as_wide(m, column, first + (y - first) * n / 6, q, k, part.0)) {
            continue;
        }
        if q == 6 && !runs(|n| at(column, (first + n * (y - first) / 13).min(y - 1))) {
            continue;
        }
        let middle = (f64::from(part.1) + (first + y) as f64 / 2.0) / k - low;
        let Some(place) = place(middle) else { continue };
        found.push(Bar { place, quality: q });
    }
    found
}

/// Whether what has a quality's colour on a line of the picture is as wide as a bar, and stands where a bar does.
fn as_wide(m: &Mat, column: usize, line: usize, q: u8, k: f64, left: i32) -> bool {
    let of = |x: usize| quality(&m.data[(line * m.w + x) * m.c..][..3]) == Some(q);
    let (mut a, mut b) = (column, column + 1);
    while a > 0 && of(a - 1) {
        a -= 1;
    }
    while b < m.w && of(b) {
        b += 1;
    }
    // (a pixel its edge covers half has another colour: a bar looks up to two narrower than it is)
    let (wide, middle) = ((b - a) as f64, f64::from(left) + (a + b) as f64 / 2.0);
    a > 0 && b < m.w && of(column) && wide > BAR.1 * k - 2.0 && wide < (BAR.1 + 2.5) * k + 0.75 && (middle - BAR.0 * k).abs() < 2.5 * k + 1.0
}

/// How far right of its place a row's bar stands (units), to a part of a pixel: by how much of the pixels at its two edges it
/// covers. None where the ground beside it has its colour.
fn slid(m: &Mat, part: Part, size: (i32, i32), bar: Bar) -> Option<f64> {
    let k = scale(size);
    let (column, middle) = ((BAR.0 * k).floor() - f64::from(part.0), (PLACES[bar.place as usize] + lower(size)) * k - f64::from(part.1));
    let room = ((BAR.1 / 2.0 + 3.0) * k + 2.0).ceil();
    let (first, last) = ((middle - 24.0 * k).ceil(), (middle + 24.0 * k).floor());
    if first < 0.0 || last >= m.h as f64 || column < room || column + room >= m.w as f64 {
        return None;
    }
    let at = |x: usize, y: usize| <[u8; 3]>::try_from(&m.data[(y * m.w + x) * m.c..][..3]).unwrap_or_default().map(f64::from);
    let (column, room) = (column as usize, room as usize);
    // how much of a pixel beside the one in its middle it covers, `bare` being one of the ground beyond
    let covers = |x: &dyn Fn(usize) -> usize, d: usize, bare: usize| {
        let (mut covered, mut all) = (0.0, 0.0);
        for y in first as usize..=last as usize {
            let (p, bare, full) = (at(x(d), y), at(x(bare), y), at(column, y));
            covered += (0..3).map(|n| (p[n] - bare[n]) * (full[n] - bare[n])).sum::<f64>();
            all += (0..3).map(|n| (full[n] - bare[n]).powi(2)).sum::<f64>();
        }
        (all > 900.0 * (last - first + 1.0)).then(|| (covered / all).clamp(0.0, 1.0))
    };
    // how many pixels it has on that side: its edge is in the first it covers less than half of, or in the one before; the next is
    // ground, and as near as it can be
    let half = |x: &dyn Fn(usize) -> usize| {
        let edge = (1..room).find(|&d| covers(x, d, room).is_some_and(|c| c < 0.5))?;
        let before = if edge > 1 { edge as f64 - 2.0 + covers(x, edge - 1, edge + 1)? } else { 0.0 };
        Some(before + covers(x, edge, edge + 1)?)
    };
    let (left, right) = (half(&|d| column - d)?, half(&|d| column + d)?);
    Some((f64::from(part.0) + column as f64 + 0.5 + (right - left) / 2.0) / k - BAR.0)
}

/// Whether thirteen pixels down a bar run through the sixth quality's colours.
fn runs<'a>(pixel: impl Fn(usize) -> &'a [u8]) -> bool {
    (0..13).all(|n| {
        let p = pixel(n);
        // (the one beside it will do: a bar is a pixel longer or shorter than it should be)
        (n.max(1) - 1..=(n + 1).min(12)).any(|i| {
            let c = RAINBOW[i];
            u32::from(p[2].abs_diff(c[0])) + u32::from(p[1].abs_diff(c[1])) + u32::from(p[0].abs_diff(c[2])) < LIKE
        })
    })
}

/// Which place a bar with its middle here (units) stands at.
fn place(middle: f64) -> Option<u8> {
    let far = |n: &usize| (PLACES[*n] - middle).abs();
    (0..PLACES.len()).min_by(|a, b| far(a).total_cmp(&far(b))).filter(|n| far(n) <= NEAR).map(|n| n as u8)
}

/// What a row may say: a name in the player's language, in the colour of its quality.
#[derive(Clone, Debug, PartialEq)]
pub struct Label {
    pub text: String,
    pub quality: u8,
}

/// A name as a row has it: its letters' size, and how wide its box is.
#[derive(Clone, Debug)]
struct Name {
    text: String,
    size: f64,
    wide: f64,
    /// Too long for the list even in the smallest letters, or with a letter the font hasn't. And whether it has all.
    cut: bool,
    whole: bool,
    /// What the list shows of a name it cuts looks like this one: nobody could say which of the two a row has.
    begun: bool,
}

/// The labels of all items in `Gives`, the letters to draw them, and the names of the game's items they could be mistaken
/// for.
pub struct Names {
    labels: Vec<Label>,
    of: HashMap<u32, u16>,
    /// The labels' names (in their order) and their rivals'.
    names: Vec<Name>,
    /// For each label the names that look like its own.
    rivals: Vec<Vec<u32>>,
    font: Font,
    /// The names as drawn at a place and so much beside it, with when each was last asked for; for pictures of this size.
    drawn: HashMap<(u32, u8, Beside), (u64, Drawn)>,
    size: (i32, i32),
    asked: u64,
}

/// Quarters of a pixel to the right and down.
type Beside = (i8, i8);

/// A name as it would look: its letters and their shadow over the piece of the picture it is in, up to the x behind it.
struct Drawn {
    words: Written,
    /// Sums over all columns up to each: the letters, the shadow, the squares of both and their product; then of the letters and
    /// of the shadow times how far right and how far down they are.
    sums: Vec<[i64; 9]>,
}

/// The piece of a picture a row's words stand in, from the name's beginning to the end of its x at the longest, column
/// after column: how much each pixel has of the words' colour (eighths of a level).
struct Band {
    at: Piece,
    middle: f64,
    w: usize,
    h: usize,
    lit: Vec<i16>,
    /// Sums over all columns up to each: the levels and their squares; the levels times how far right and down they are.
    sums: Vec<[i64; 4]>,
    /// The words are white: over white ground they don't show. (Golden ones do: no ground has more of their colour.)
    white: bool,
}

impl Names {
    /// The names in the game's language `code` ("en", "de_DE", ...), from the game whose data tables are at `pm`. (It reads
    /// the game's texts and letters and looks for names that look alike: a second or two, not for a thread that has
    /// anything else to do.)
    pub fn new(code: &str, pm: &Path, gives: &Gives) -> Option<Names> {
        let game = crate::scenes::Bundles::game_data(pm)?;
        let texts = crate::tongue::by_id(code, pm, gives.names.iter().copied().chain(gives.items.values().map(|i| i.name)))?;
        Names::of_texts(gives, &texts, |letters| Font::rows(&game, code, letters))
    }

    fn of_texts(gives: &Gives, texts: &HashMap<u32, String>, font: impl FnOnce(&HashSet<char>) -> Option<Font>) -> Option<Names> {
        let mut items: Vec<_> = gives.items.iter().collect();
        items.sort_by_key(|i| i.0);
        let (mut labels, mut of): (Vec<Label>, HashMap<u32, u16>) = (vec![], HashMap::new());
        for (id, item) in items {
            let Some(text) = texts.get(&item.name) else { continue };
            let label = Label { text: text.clone(), quality: item.quality };
            let n = labels.iter().position(|l| *l == label).unwrap_or_else(|| {
                labels.push(label);
                labels.len() - 1
            });
            of.insert(*id, n as u16);
        }
        let all: BTreeSet<&str> = texts.values().map(String::as_str).collect();
        let mut font = font(&all.iter().flat_map(|t| t.chars()).chain(NUMBER.chars()).collect())?;
        font.long("x")?;
        let mut names: Vec<Name> = labels.iter().map(|l| name(&font, &l.text)).collect();
        let all: Vec<Name> = all.into_iter().map(|t| name(&font, t)).flat_map(|n| if n.cut { n.left(&font) } else { vec![n] }).collect();
        let rivals = alike(&font, &mut names, &all);
        font.keep(&names.iter().flat_map(|n| n.text.chars()).chain(NUMBER.chars()).collect());
        Some(Names { labels, of, names, rivals, font, drawn: HashMap::new(), size: (0, 0), asked: 0 })
    }

    pub fn labels(&self) -> &[Label] {
        &self.labels
    }

    /// The label an item's row has.
    pub fn of(&self, item: u32) -> Option<u16> {
        self.of.get(&item).copied()
    }

    /// Whether a label can be read at all: not one the list cuts, or that looks like what is left of one it cuts, or with a
    /// letter the font hasn't.
    pub fn readable(&self, label: u16) -> bool {
        self.names.get(label as usize).is_some_and(|n| !n.cut && !n.begun)
    }

    /// Which of these labels the row at this bar has. None when it is none of them, or can't be told from another name.
    pub fn tell(&mut self, m: &Mat, part: Part, size: (i32, i32), bar: Bar, among: &[u16]) -> Option<u16> {
        self.told(m, part, size, bar, among, X_OFF)
    }

    /// `x_off`: a name whose x is further off is not looked at.
    fn told(&mut self, m: &Mat, part: Part, size: (i32, i32), bar: Bar, among: &[u16], x_off: f64) -> Option<u16> {
        let may: BTreeSet<u16> = among.iter().copied().filter(|&l| self.readable(l) && self.labels[l as usize].quality == bar.quality).collect();
        if may.is_empty() || bar.place as usize >= PLACES.len() || !fits(m, part) {
            return None;
        }
        if self.size != size {
            self.drawn.clear();
            self.size = size;
        }
        let band = Band::of(m, part, size, bar)?;
        let mut best = (f64::MAX, 0);
        for label in may {
            // (a name of another length is told by the x behind it, before it is drawn)
            if band.x_off(&self.font, &self.names[label as usize]) <= x_off {
                let off = band.off(self.drawn(&band, label, bar.place, (0, 0)));
                if off < best.0 {
                    best = (off, label);
                }
            }
        }
        // the nearest of them, exactly where it stands
        let (mut off, label) = best;
        let mut beside = (0, 0);
        for _ in 0..2 {
            if off > ABOUT {
                return None;
            }
            let (x, y) = band.beside(self.drawn(&band, label, bar.place, beside));
            let to = (beside.0 + x, beside.1 + y);
            if to == beside || to.0.abs() > BESIDE || to.1.abs() > BESIDE {
                break;
            }
            let there = band.off(self.drawn(&band, label, bar.place, to));
            if there >= off {
                break;
            }
            (off, beside) = (there, to);
        }
        if off > OFF {
            return None;
        }
        for rival in self.rivals[label as usize].clone() {
            self.draw(&band, rival, bar.place, beside);
            self.draw(&band, label.into(), bar.place, beside);
            let of = |n: u32| &self.drawn[&(n, bar.place, beside)].1;
            if band.way(of(label.into()), of(rival)) > WAY {
                return None;
            }
        }
        Some(label)
    }

    /// Where the number of the row at this bar begins (units from the picture's left edge), and so how long its name is on
    /// the screen, whatever it says. The same row has the same in every picture of it, give or take 3. None where it can't be
    /// told.
    pub fn wide(&self, m: &Mat, part: Part, size: (i32, i32), bar: Bar) -> Option<u16> {
        if bar.place as usize >= PLACES.len() || !fits(m, part) {
            return None;
        }
        // (a row that still creeps the last of its way has its number elsewhere, too)
        if slid(m, part, size, bar)?.abs() > CREEPS {
            return None;
        }
        let band = Band::from(m, part, size, bar, (BEGINS - 2.0, BEGINS + BOX + BEHIND + X + FIGURE))?;
        band.number(&self.font).map(|x| x.round() as u16)
    }

    /// The number behind the name of the row at this bar, if it is one of a single figure. None: it is a longer one, or
    /// can't be told from another.
    pub fn number(&self, m: &Mat, part: Part, size: (i32, i32), bar: Bar, label: u16) -> Option<u8> {
        let x = self.names.get(usize::from(label)).filter(|n| !n.cut)?.x();
        if bar.place as usize >= PLACES.len() || !fits(m, part) {
            return None;
        }
        // from the x to where a second figure would stand
        let band = Band::from(m, part, size, bar, (x - 2.0, x + X + 2.0 * FIGURE))?;
        let (n, off, beside) = band.figure(&self.font, x, |_| band.w);
        let it = band.numbered(&self.font, n.into(), x, band.w, beside);
        // (neither another figure nor one more behind it: a thin one hardly counts among what is left)
        let n = u32::from(n);
        let mut others = (1..=9).filter(|o| *o != n).chain(n * 10..n * 10 + 10);
        (off <= OFF && others.all(|o| band.way(&it, &band.numbered(&self.font, o, x, band.w, beside)) <= WAY)).then_some(n as u8)
    }

    fn drawn(&mut self, band: &Band, label: u16, place: u8, beside: Beside) -> &Drawn {
        self.draw(band, u32::from(label), place, beside);
        &self.drawn[&(u32::from(label), place, beside)].1
    }

    /// Draws a name, or finds it as it was drawn before; the one not asked for the longest goes for a new one.
    fn draw(&mut self, band: &Band, name: u32, place: u8, beside: Beside) {
        self.asked += 1;
        if let Some((asked, _)) = self.drawn.get_mut(&(name, place, beside)) {
            *asked = self.asked;
            return;
        }
        if self.drawn.len() >= KEPT
            && let Some(oldest) = self.drawn.iter().min_by_key(|d| d.1.0).map(|d| *d.0)
        {
            self.drawn.remove(&oldest);
        }
        let d = Drawn::of(&self.font, &self.names[name as usize], &band.at, band.middle, band.h, beside);
        self.drawn.insert((name, place, beside), (self.asked, d));
    }
}

/// For each of the labels' names all names of the game that look like it (they are added to `names`), on a 720p screen, where
/// they look most alike.
fn alike(font: &Font, names: &mut Vec<Name>, all: &[Name]) -> Vec<Vec<u32>> {
    let (at, h) = (Piece { k: SMALL, x: ((BEGINS - 2.0) * SMALL).floor(), y: -(BAND.0 * SMALL).ceil(), soft: 1.2 }, ((BAND.0 + BAND.1) * SMALL).ceil() as usize);
    let long = (LONG * SMALL).round() as usize;
    let mut rivals = vec![vec![]; names.len()];
    let own: Vec<Drawn> = names.iter().map(|n| Drawn::of(font, n, &at, 0.0, h, (0, 0))).collect();
    // (what is left of a name the list cuts fills the box to its end or nearly so, in the smallest letters: next to one that just
    // fits, in letters hardly larger, half a pixel is all there is between them)
    let beside = |n: &Name| (-BESIDE..=BESIDE).map(|x| Drawn::of(font, n, &at, 0.0, h, (x, 0))).collect();
    let near: Vec<Vec<Drawn>> = names.iter().map(|n| if n.wide >= BOX && !n.cut { beside(n) } else { vec![] }).collect();
    let mut known: HashMap<(String, bool), u32> = names.iter().enumerate().rev().map(|(i, n)| ((n.text.clone(), n.cut), i as u32)).collect();
    for other in all.iter().filter(|n| n.whole) {
        let drawn = Drawn::of(font, other, &at, 0.0, h, (0, 0));
        for (l, own) in own.iter().enumerate() {
            if names[l].cut {
                continue;
            }
            if other.cut && near[l].iter().any(|own| own.looks_like(&drawn, long)) {
                names[l].begun = true;
            } else if (&names[l].text, names[l].cut) != (&other.text, other.cut) && (own.looks_like(&drawn, long) || a_letter_apart(&names[l], other)) {
                let n = *known.entry((other.text.clone(), other.cut)).or_insert_with(|| {
                    names.push(other.clone());
                    names.len() as u32 - 1
                });
                rivals[l].push(n);
            }
        }
    }
    rivals
}

/// Whether two names are as long and differ in one letter ("... (1)" and "... (3)" in Chinese figures): over ground that turns
/// bright under that letter alone it hardly shows, and all the rest of the name fits.
fn a_letter_apart(a: &Name, b: &Name) -> bool {
    (a.wide - b.wide).abs() < 4.0
        && a.text.chars().count() == b.text.chars().count()
        && a.text.chars().zip(b.text.chars()).filter(|(a, b)| a != b).count() == 1
}

/// A name as the game fits it into its row.
fn name(font: &Font, text: &str) -> Name {
    let long = font.long(text);
    // (its sizes go in steps of a twentieth)
    let size = long.map_or(0.0, |l| ((BOX / l * 20.0).floor() / 20.0).min(LARGE));
    Name { text: text.into(), size: size.max(LEAST), wide: (long.unwrap_or(0.0) * LARGE).min(BOX), cut: size < LEAST, whole: long.is_some(), begun: false }
}

impl Name {
    /// What the list may show of a name it cuts: as many letters as there is room for, or as many whole words. (By the row's
    /// interface file its text wraps at words and what is over is left out; such a row was not seen in play yet.)
    fn left(&self, font: &Font) -> Vec<Name> {
        let fits = |t: &&str| font.long(t).is_some_and(|l| l * self.size <= BOX);
        let ends = || self.text.char_indices().skip(1).map(|c| c.0).collect::<Vec<_>>().into_iter().rev();
        let letters = ends().map(|e| self.text[..e].trim_end()).find(fits);
        let words = ends().filter(|e| self.text[*e..].starts_with(' ')).map(|e| self.text[..e].trim_end()).find(fits);
        letters.into_iter().chain(words.filter(|w| Some(*w) != letters)).map(|t| Name { text: t.into(), ..self.clone() }).collect()
    }

    /// Where the x of its number begins.
    fn x(&self) -> f64 {
        BEGINS + self.wide + BEHIND
    }

    /// How many of a band's columns it is long, with the x.
    fn columns(&self, at: &Piece) -> usize {
        ((self.x() + X) * at.k - at.x).floor().max(1.0) as usize
    }
}

impl Drawn {
    /// A name over a piece of a picture `h` pixels high, its row's middle at the height `middle`.
    fn of(font: &Font, name: &Name, at: &Piece, middle: f64, h: usize, beside: Beside) -> Drawn {
        let mut words = Written::new(name.columns(at), h);
        let at = moved(at, beside);
        font.write(&mut words, &at, &name.text, name.size, BEGINS, middle);
        font.write(&mut words, &at, "x", LARGE, name.x(), middle);
        Drawn::done(words)
    }

    /// Whether another name's letters differ little from these in every piece, up to the end of the x behind these.
    fn looks_like(&self, other: &Drawn, long: usize) -> bool {
        let (h, w) = (self.words.h, self.sums.len() - 1);
        let long = long.min(w);
        let most = (ALIKE * self.uneven()).powi(2) * (long * h) as f64;
        let none = vec![0; long * h];
        pieces(w, long).all(|a| {
            let (mut d, mut squares) = ([0i64; 3], 0i64);
            let theirs = other.words.ink.get(a * h..(a + long) * h).unwrap_or(&none);
            for (x, (own, their)) in self.words.ink[a * h..].chunks_exact(h).zip(theirs.chunks_exact(h)).enumerate() {
                let (mut sum, mut lower, mut square) = (0i32, 0i32, 0i32);
                for (y, (a, b)) in own.iter().zip(their).enumerate() {
                    let v = i32::from(a - b);
                    (sum, lower, square) = (sum + v, lower + v * y as i32, square + v * v);
                }
                d = [d[0] + i64::from(sum), d[1] + x as i64 * i64::from(sum), d[2] + i64::from(lower)];
                squares += i64::from(square);
            }
            sloped(d, d, squares, (0, long, h)) <= most
        })
    }

    /// How much the letters of a name stand out, all of it taken together (of 255).
    fn uneven(&self) -> f64 {
        let n = ((self.sums.len() - 1) * self.words.h) as f64;
        let [i, _, ii, ..] = self.sums[self.sums.len() - 1];
        (together(i, i, ii, n) / n).sqrt()
    }

    fn done(mut words: Written) -> Drawn {
        words.done();
        let mut sum = [0i64; 9];
        let mut sums = vec![sum];
        let down = downward(words.h);
        for (x, (i, s)) in words.ink.chunks_exact(words.h).zip(words.shade.chunks_exact(words.h)).enumerate() {
            let [ink, shade]: [i32; 2] = [i, s].map(|c| c.iter().map(|v| i32::from(*v)).sum());
            let of = [ink, shade, times(i, i), times(s, s), times(i, s), x as i32 * ink, x as i32 * shade, times(i, &down), times(s, &down)];
            sum.iter_mut().zip(of).for_each(|(a, b)| *a += i64::from(b));
            sums.push(sum);
        }
        Drawn { words, sums }
    }
}

/// Where the pieces of a name begin, `long` columns each, half of the one before in the next; the last ends with it.
fn pieces(w: usize, long: usize) -> impl Iterator<Item = usize> {
    (0..w.saturating_sub(long / 2).max(1)).step_by((long / 2).max(1)).map(move |a| a.min(w.saturating_sub(long)))
}

/// A piece of a picture as seen from words that stand a little beside their place.
fn moved(at: &Piece, beside: Beside) -> Piece {
    Piece { x: at.x - f64::from(beside.0) / 4.0, y: at.y - f64::from(beside.1) / 4.0, ..*at }
}

/// The sum of the products of two columns.
fn times(a: &[i16], b: &[i16]) -> i32 {
    a.iter().zip(b).map(|(a, b)| i32::from(*a) * i32::from(*b)).sum()
}

/// How far down each pixel of a column is.
fn downward(h: usize) -> Vec<i16> {
    (0..h as i16).collect()
}

/// How much two things vary together in a piece of the columns `a` to `b`, each `h` high, once what of it is even or slopes evenly
/// across and down is taken from both: from their sums (all of it, times the column, times the line) and that of their products.
fn sloped([p, px, py]: [i64; 3], [q, qx, qy]: [i64; 3], pq: i64, (a, b, h): (usize, usize, usize)) -> f64 {
    let (w, h) = ((b - a) as f64, h as f64);
    let (n, x, y) = (w * h, (a + b - 1) as f64 / 2.0, (h - 1.0) / 2.0);
    let [across, down] = [(px, qx, x, w), (py, qy, y, h)].map(|(p1, q1, middle, long)| {
        (p1 as f64 - middle * p as f64) * (q1 as f64 - middle * q as f64) * 12.0 / (n * (long * long - 1.0).max(1.0))
    });
    together(p, q, pq, n) - across - down
}

/// How much two things vary together in a piece, from its sums: of the one, of the other, of their products, and over how
/// many pixels.
fn together(a: i64, b: i64, ab: i64, n: f64) -> f64 {
    ab as f64 - a as f64 * b as f64 / n
}

impl Band {
    /// The words' piece of a row, out of a picture of this part of the game's: of white words the least of the three
    /// colours (white is bright in each, and coloured ground is not), of golden ones how much more red than blue, of the
    /// sixth quality's the blue. None when the part does not hold all of it.
    fn of(m: &Mat, part: Part, size: (i32, i32), bar: Bar) -> Option<Band> {
        Band::from(m, part, size, bar, (BEGINS - 2.0, BEGINS + BOX + BEHIND + X))
    }

    /// The same of a row's piece from one place to another (units from the picture's left edge).
    fn from(m: &Mat, part: Part, size: (i32, i32), bar: Bar, (from, to): (f64, f64)) -> Option<Band> {
        let own = scale(size);
        let by = (MOST / own).min(1.0);
        let k = own * by;
        let middle = PLACES[bar.place as usize] + lower(size);
        let (x, y) = ((from * k).floor(), ((middle - BAND.0) * k).floor());
        let (w, h) = ((to * k - x).floor() as usize, ((BAND.0 + BAND.1) * k).ceil() as usize);
        // the picture's own pixels it is made of
        let (x0, y0) = ((x / by + 1e-6).floor() as i32 - part.0, (y / by + 1e-6).floor() as i32 - part.1);
        let (x1, y1) = (((x + w as f64) / by - 1e-6).ceil() as i32 - part.0, ((y + h as f64) / by - 1e-6).ceil() as i32 - part.1);
        if x0 < 0 || y0 < 0 || x1 > part.2 || y1 > part.3 {
            return None;
        }
        // for each of those which of the band's pixels it begins in, and how much of that one and of the next it fills
        let shares = |from: i32, to: i32, corner: i32, first: f64| -> Vec<(usize, f32, f32)> {
            (from..to).map(|p| {
                let (a, b) = (f64::from(p + corner) * by - first, f64::from(p + corner + 1) * by - first);
                let i = (a + 1e-6).floor();
                if i < 0.0 { (0, b.max(0.0) as f32, 0.0) } else { (i as usize, ((i + 1.0).min(b) - a) as f32, (b - i - 1.0).max(0.0) as f32) }
            }).collect()
        };
        let (across, down) = (shares(x0, x1, part.0, x), shares(y0, y1, part.1, y));
        let level = |p: &[u8]| match bar.quality {
            5 => f32::from(p[2]) - f32::from(p[0]),
            6 => f32::from(p[0]),
            _ => f32::from(p[0].min(p[1]).min(p[2])),
        };
        let mut lit = vec![0i16; w * h];
        if by == 1.0 {
            // (a picture that is small enough has the band's own pixels)
            for y in 0..h {
                let pixels = m.data[((y0 as usize + y) * m.w + x0 as usize) * m.c..].chunks_exact(m.c);
                lit[y..].iter_mut().step_by(h).zip(pixels).for_each(|(v, p)| *v = (level(p) * 8.0) as i16);
            }
            return Some(Band::over(Piece { k, x, y, soft: 1.2 }, middle + LOWER, h, lit, bar.quality != 5));
        }
        let mut all = vec![0f32; (w + 1) * (h + 1)];
        let mut line = vec![0f32; w + 1];
        for (row, &(y, one, two)) in (y0 as usize..).zip(&down) {
            line.fill(0.0);
            let pixels = m.data[(row * m.w + x0 as usize) * m.c..].chunks_exact(m.c);
            for (p, &(x, one, two)) in pixels.zip(&across) {
                let v = level(p);
                line[x] += v * one;
                line[x + 1] += v * two;
            }
            all[y * (w + 1)..][..w].iter_mut().zip(&line).for_each(|(a, v)| *a += v * one);
            all[(y + 1) * (w + 1)..][..w].iter_mut().zip(&line).for_each(|(a, v)| *a += v * two);
        }
        for (x, column) in lit.chunks_exact_mut(h).enumerate() {
            column.iter_mut().enumerate().for_each(|(y, v)| *v = (all[y * (w + 1) + x] * 8.0).round() as i16);
        }
        // (an edge of a letter is as wide as the game's shader makes it, 1.4 pixels at most, and softer once averaged)
        Some(Band::over(Piece { k, x, y, soft: 0.5 + 0.7 * by }, middle + LOWER, h, lit, bar.quality != 5))
    }

    /// The band of these levels, column after column.
    fn over(at: Piece, middle: f64, h: usize, lit: Vec<i16>, white: bool) -> Band {
        let mut sum = [0i64; 4];
        let mut sums = vec![sum];
        let down = downward(h);
        for (x, column) in lit.chunks_exact(h).enumerate() {
            let all = column.iter().map(|v| i64::from(*v)).sum::<i64>();
            let of = [all, i64::from(times(column, column)), x as i64 * all, i64::from(times(column, &down))];
            sum.iter_mut().zip(of).for_each(|(a, b)| *a += b);
            sums.push(sum);
        }
        Band { at, middle, w: lit.len() / h, h, lit, sums, white }
    }

    /// How many columns a piece of a name is long.
    fn piece(&self) -> usize {
        ((LONG * self.at.k).round() as usize).max(8)
    }

    /// How far off a name is in its worst piece: what is left of the picture there once the letters and their shadow are
    /// taken from it, as strong as they fit all pieces best, each over a ground of its own that may slope (the world behind a row
    /// is seldom even: half of the names not told were lost on it). And how strong they are.
    fn fit(&self, d: &Drawn) -> (f64, f64, f64) {
        let (h, w) = (self.h, (d.sums.len() - 1).min(self.w));
        let mut sum = [0i64; 2];
        let mut with = Vec::with_capacity(w + 1);
        with.push(sum);
        for (v, (i, s)) in self.lit.chunks_exact(h).zip(d.words.ink.chunks_exact(h).zip(d.words.shade.chunks_exact(h))).take(w) {
            sum[0] += i64::from(times(v, i));
            sum[1] += i64::from(times(v, s));
            with.push(sum);
        }
        // how the letters (i), the shadow (s) and the picture (v) vary together from column `a` to column `b`: ii, ss, is, iv, sv, vv
        let of = |a: usize, b: usize| {
            let ([i, s, ii, ss, is, ix, sx, iy, sy], [v, vv, vx, vy], [iv, sv]) = (minus(&d.sums, a, b), minus(&self.sums, a, b), minus(&with, a, b));
            let (i, s, v) = ([i, ix, iy], [s, sx, sy], [v, vx, vy]);
            ([(i, i, ii), (s, s, ss), (i, s, is), (i, v, iv), (s, v, sv), (v, v, vv)].map(|(p, q, pq)| sloped(p, q, pq, (a, b, h))), ((b - a) * h) as f64)
        };
        let long = self.piece().min(w);
        let all: Vec<([f64; 6], f64)> = pieces(w, long).map(|a| of(a, a + long)).collect();
        let (ink, shade) = strengths(all.iter().fold([0.0; 6], |sum, one| std::array::from_fn(|n| sum[n] + one.0[n])));
        if ink * 255.0 / 8.0 <= FAINT {
            return (9.0, ink, shade);
        }
        let off = all.into_iter().map(|([ii, ss, is, iv, sv, vv], n)| {
            let left = vv + ink * ink * ii + shade * shade * ss - 2.0 * ink * iv - 2.0 * shade * sv + 2.0 * ink * shade * is;
            (left.max(0.0) / n).sqrt() / (ink * d.uneven())
        }).fold(0.0, f64::max);
        (off, ink, shade)
    }

    fn off(&self, d: &Drawn) -> f64 {
        self.fit(d).0
    }

    /// How much of the x behind a name, judged by itself and however bright it is, is not to be seen in the picture.
    fn x_off(&self, font: &Font, name: &Name) -> f64 {
        let (k, to) = (self.at.k, name.columns(&self.at));
        let from = ((name.x() - 2.0) * k - self.at.x).floor().max(0.0) as usize;
        let (top, foot) = (((self.middle - 13.0) * k - self.at.y).floor().max(0.0) as usize, (((self.middle + 25.0) * k - self.at.y).ceil() as usize).min(self.h));
        if to > self.w || from >= to || top >= foot {
            return 9.0;
        }
        let mut x = Written::new(to - from, foot - top);
        font.write(&mut x, &Piece { x: self.at.x + from as f64, y: self.at.y + top as f64, ..self.at }, "x", LARGE, name.x(), self.middle);
        x.done();
        let (mut i, mut s, mut v, mut all) = (0i64, 0i64, 0i64, [0i64; 6]);
        for (n, (ink, shade)) in x.ink.chunks_exact(x.h).zip(x.shade.chunks_exact(x.h)).enumerate() {
            let lit = &self.lit[(from + n) * self.h + top..][..x.h];
            let sum = |a: &[i16]| a.iter().map(|v| i64::from(*v)).sum::<i64>();
            (i, s, v) = (i + sum(ink), s + sum(shade), v + sum(lit));
            let of = [times(ink, ink), times(shade, shade), times(ink, shade), times(ink, lit), times(shade, lit), times(lit, lit)];
            all.iter_mut().zip(of).for_each(|(a, b)| *a += i64::from(b));
        }
        let n = x.ink.len() as f64;
        let [ii, ss, is, iv, sv, vv] = [(i, i), (s, s), (i, s), (i, v), (s, v), (v, v)].iter().zip(all).map(|(&(a, b), ab)| together(a, b, ab, n)).collect::<Vec<_>>()[..] else { return 9.0 };
        // (what of the letter neither the picture nor its shadow, whatever their strength, can make up for)
        let whole = vv * ss - sv * sv;
        let made = if whole > 1e-9 * vv * ss { (iv * iv * ss - 2.0 * iv * is * sv + is * is * vv) / whole } else { 0.0 };
        if iv <= 0.0 { 9.0 } else { ((ii - made).max(0.0) / ii).sqrt() }
    }

    /// An x with a number behind it, over the band's first `w` columns.
    fn numbered(&self, font: &Font, n: u32, x: f64, w: usize, beside: Beside) -> Drawn {
        let mut words = Written::new(w, self.h);
        font.write(&mut words, &moved(&self.at, beside), &format!("x{n}"), LARGE, x, self.middle);
        Drawn::done(words)
    }

    /// The figure that fits best behind an x at this place, how far off it is, and how far beside the place both stand; judged
    /// over as many of the band's columns as `long` says for each.
    fn figure(&self, font: &Font, x: f64, long: impl Fn(u8) -> usize) -> (u8, f64, Beside) {
        let tried = |which: &[u8], beside: Beside| {
            let mut all: Vec<(u8, f64, Beside)> = which.iter().map(|&n| (n, self.off(&self.numbered(font, n.into(), x, long(n), beside)), beside)).collect();
            all.sort_by(|a, b| a.1.total_cmp(&b.1));
            all
        };
        let first = tried(&[1, 2, 3, 4, 5, 6, 7, 8, 9], (0, 0));
        // (a little beside that it is one of the likeliest three)
        let likely: Vec<u8> = first.iter().take(3).map(|f| f.0).collect();
        let mut found = first[0];
        for _ in 0..2 {
            let (_, off, beside) = found;
            if off > ABOUT {
                break;
            }
            let (x, y) = self.beside(&self.numbered(font, found.0.into(), x, long(found.0), beside));
            let to = (beside.0 + x, beside.1 + y);
            if to == beside || to.0.abs() > BESIDE || to.1.abs() > BESIDE {
                break;
            }
            let there = tried(&likely, to)[0];
            if there.1 >= off {
                break;
            }
            found = there;
        }
        found
    }

    /// These columns of the band alone.
    fn columns(&self, from: usize, to: usize) -> Band {
        let first = self.sums[from];
        let sums = self.sums[from..=to].iter().map(|s| { let s: [i64; 4] = std::array::from_fn(|n| s[n] - first[n]); [s[0], s[1], s[2] - from as i64 * s[0], s[3]] }).collect();
        Band { at: Piece { x: self.at.x + from as f64, ..self.at }, middle: self.middle, w: to - from, h: self.h, lit: self.lit[from * self.h..to * self.h].to_vec(), sums, white: self.white }
    }

    /// Where the row's number begins (units from the picture's left edge): where an x stands behind a bare piece, and a figure
    /// right behind it. None: nowhere, or at more than one place.
    fn number(&self, font: &Font) -> Option<f64> {
        let places = self.numbers(font);
        let best = *places.first()?;
        (best.0 <= NUMBER_OFF && places[1..].iter().all(|p| p.0 >= best.0 + CLEARLY || (p.1 - best.1).abs() < 3.0)).then_some(best.1)
    }

    /// The likeliest places of it, with how far off each is, the best first.
    fn numbers(&self, font: &Font) -> Vec<(f64, f64)> {
        let (h, k) = (self.h, self.at.k);
        // an x behind a bare piece, over all columns in turn
        let bare = (BARE * k).floor() as usize;
        let long = bare + (X * k).ceil() as usize;
        if self.w < long {
            return vec![];
        }
        let mut words = Written::new(long, h);
        font.write(&mut words, &Piece { x: -(bare as f64), ..self.at }, "x", LARGE, 0.0, self.middle);
        let x = Drawn::done(words);
        let from = x.words.ink.chunks_exact(h).position(|c| c.iter().any(|v| *v > 0)).unwrap_or(0);
        let [i, s, ii, ss, is, ix, sx, iy, sy] = x.sums[long];
        let (i, s) = ([i, ix, iy], [s, sx, sy]);
        let all = (0, long, h);
        let (ii, ss, is) = (sloped(i, i, ii, all), sloped(s, s, ss, all), sloped(i, s, is, all));
        let off: Vec<f64> = (0..=self.w - long).map(|a| {
            let [v, vv, vx, vy] = minus(&self.sums, a, a + long);
            let v = [v, vx - a as i64 * v, vy];
            let (mut iv, mut sv) = (0i64, 0i64);
            for c in from..long {
                let lit = &self.lit[(a + c) * h..][..h];
                iv += i64::from(times(lit, &x.words.ink[c * h..][..h]));
                sv += i64::from(times(lit, &x.words.shade[c * h..][..h]));
            }
            let (iv, sv, vv) = (sloped(i, v, iv, all), sloped(s, v, sv, all), sloped(v, v, vv, all));
            let (ink, shade) = strengths([ii, ss, is, iv, sv, vv]);
            if ink * 255.0 / 8.0 <= FAINT {
                return 9.0;
            }
            let left = vv + ink * ink * ii + shade * shade * ss - 2.0 * ink * iv - 2.0 * shade * sv + 2.0 * ink * shade * is;
            (left.max(0.0) / ii).sqrt() / ink
        }).collect();
        let mut may: Vec<usize> = (0..off.len()).filter(|&a| off[a] <= X_ABOUT && (a.saturating_sub(2)..(a + 3).min(off.len())).all(|b| off[b] > off[a] || off[b] == off[a] && b >= a)).collect();
        may.sort_by(|a, b| off[*a].total_cmp(&off[*b]));
        // (up to where the letters' soft edges of one behind it begin)
        let figures: Vec<usize> = (1..=9).map(|n| ((font.long(&n.to_string()).unwrap_or(0.0) * LARGE - EDGE) * k) as usize).collect();
        // the likeliest of them again, exactly where they stand and with a figure
        let mut places: Vec<(f64, f64)> = vec![];
        let mut found = None;
        for a in may.into_iter().take(3) {
            // (once it is found, nothing whose x alone fits far worse is another)
            if found.is_some_and(|x| off[a] > x + 2.0 * CLEARLY) {
                break;
            }
            let band = self.columns(a, (a + long + (FIGURE * k) as usize).min(self.w));
            let x = (self.at.x + (a + bare) as f64) / k;
            let long = |n: u8| (long + figures[usize::from(n) - 1]).min(band.w);
            let (n, left, beside) = band.figure(font, x, long);
            // (to less than a quarter of a pixel, which is a unit at 720p)
            let more = band.nearer(&band.numbered(font, n.into(), x, long(n), beside)).0.clamp(-0.5, 0.5);
            places.push((left, x + (f64::from(beside.0) + more) / 4.0 / k));
            if left <= NUMBER_OFF && found.is_none() {
                found = Some(off[a]);
            }
        }
        places.sort_by(|a, b| a.0.total_cmp(&b.0));
        places
    }

    /// What is left of the picture column by column once a name is taken from it, over a ground of its own every few
    /// columns, beside what `like` makes of each pixel: each time their product, the square of the second, and how bright it is where
    /// that is something.
    fn left(&self, d: &Drawn, (ink, shade): (f64, f64), from: usize, like: impl Fn(usize) -> f32) -> impl Iterator<Item = [f64; 3]> {
        let (h, long, w) = (self.h, self.piece() / 2, (d.sums.len() - 1).min(self.w));
        let (ink, shade) = (ink as f32, shade as f32);
        (from..w).step_by(long).map(move |a| {
            let to = (a + long).min(w);
            let (mut r, mut l, mut rl, mut ll, mut bright, mut all) = (0f32, 0f32, 0f32, 0f32, 0f32, 0f32);
            for p in a * h..to * h {
                let left = f32::from(self.lit[p]) - ink * f32::from(d.words.ink[p]) - shade * f32::from(d.words.shade[p]);
                let like = like(p);
                (r, l, rl, ll) = (r + left, l + like, rl + left * like, ll + like * like);
                (bright, all) = (bright + left * like.abs(), all + like.abs());
            }
            let n = ((to - a) * h) as f32;
            [rl - r * l / n, ll - l * l / n, bright / all.max(1e-3)].map(f64::from)
        })
    }

    /// How many quarters of a pixel further right and down a name stands in the picture than it is drawn; at most three.
    fn beside(&self, d: &Drawn) -> Beside {
        let (x, y) = self.nearer(d);
        (x.round() as i8, y.round() as i8)
    }

    fn nearer(&self, d: &Drawn) -> (f64, f64) {
        let (_, ink, shade) = self.fit(d);
        let (all, h) = (&d.words.ink, self.h);
        // (a line that moves on brightens by what it gets steeper)
        let steep = |step: usize| move |p: usize| if p < step || p + step >= all.len() { 0.0 } else { ink as f32 * f32::from(all[p - step] - all[p + step]) / 2.0 };
        let by = |step: usize| {
            let (product, square) = self.left(d, (ink, shade), 0, steep(step)).fold((0.0, 0.0), |sum, [p, s, _]| (sum.0 + p, sum.1 + s));
            (4.0 * product / square.max(1.0)).clamp(-3.0, 3.0)
        };
        (by(h), by(1))
    }

    /// How far the picture is on the way from one name (0) to another (1), where the two differ: of what the other's letters can
    /// show there. (White ones hardly stand out from bright ground, and were taken for none: an "x61" was told as "x6".)
    fn way(&self, d: &Drawn, other: &Drawn) -> f64 {
        let (_, ink, shade) = self.fit(d);
        let n = d.words.ink.len().min(other.words.ink.len());
        let from = d.words.ink[..n].iter().zip(&other.words.ink).position(|(a, b)| a != b).unwrap_or(0) / self.h;
        let differs = |p: usize| if p < n { ink as f32 * f32::from(other.words.ink[p] - d.words.ink[p]) + shade as f32 * f32::from(other.words.shade[p] - d.words.shade[p]) } else { 0.0 };
        let (mut product, mut square, mut whole) = (0.0, 0.0, 0.0);
        for [p, s, bright] in self.left(d, (ink, shade), from, differs) {
            let shows = if self.white { ((WHITE - bright) / (ink * 255.0)).clamp(0.05, 1.0) } else { 1.0 };
            (product, square, whole) = (product + shows * p, square + shows * shows * s, whole + s);
        }
        // (or hardly anything of them could show: nobody can say)
        if square > whole * 0.02 { product / square } else { 1.0 }
    }
}

/// How strong a name's letters and their shadow are in a picture: as both together fit it best.
fn strengths([ii, ss, is, iv, sv, _]: [f64; 6]) -> (f64, f64) {
    let whole = ii * ss - is * is;
    if whole > 1e-9 * ii * ss { ((iv * ss - sv * is) / whole, (sv * ii - iv * is) / whole) } else { (iv / ii.max(1.0), 0.0) }
}

/// The sums of the columns from `a` up to `b`.
fn minus<const N: usize>(sums: &[[i64; N]], a: usize, b: usize) -> [i64; N] {
    std::array::from_fn(|n| sums[b][n] - sums[a][n])
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::gives::Item;

    /// The strip under a row: its colour, how much of the world it covers (it fades out to its right end), and the light at
    /// the left end of a golden row and of the sixth quality's.
    const STRIP: [f32; 3] = [39.0, 40.0, 58.0];
    const GLOWS: [[f32; 3]; 2] = [[227.0, 146.0, 54.0], [200.0, 140.0, 235.0]];

    /// A row as the tests put it on a picture.
    #[derive(Clone, Debug)]
    pub(crate) struct Row {
        /// Its middle in units from a 16:9 picture's top.
        pub middle: f64,
        pub quality: u8,
        pub text: String,
        /// How strongly it shows, how far left of its place it still is, and how much of it a flash covers.
        pub strong: f32,
        pub slid: f64,
        pub flash: f32,
        pub number: u32,
        /// Which of the ways a name too long for the list is cut: 0 letter by letter, 1 by whole words.
        pub cut: usize,
    }

    pub(crate) fn row(place: usize, quality: u8, text: &str) -> Row {
        Row { middle: PLACES[place], quality, text: text.into(), strong: 1.0, slid: 0.0, flash: 0.0, number: 12, cut: 0 }
    }

    /// Worlds behind the list: an even one, one of light and dark patches in all colours, a nearly white one, and one that is
    /// dark up to so many units from the picture's left edge and white behind them.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub(crate) enum World {
        Calm,
        Busy,
        Bright,
        Turns(f64),
    }

    impl World {
        fn at(self, x: f64, y: f64, seed: u64) -> [f32; 3] {
            let s = seed as f64 * 1.7;
            match self {
                World::Calm => { let w = ((x * 0.7 + y * 1.3) / 90.0 + s).sin() as f32 * 9.0; [92.0 + w, 118.0 + w, 74.0 + w * 0.5] }
                World::Turns(edge) => [if x < edge { 60.0 } else { 252.0 }; 3],
                World::Bright => { let w = ((x + y) / 160.0 + s).sin() as f32 * 4.0; [240.0 + w, 241.0 + w, 236.0 + w] }
                World::Busy => {
                    // (patches from 8 to 60 units across, each colour with its own)
                    let wave = |a: f64, b: f64, c: f64| ((x * a + y * b + s * c).sin() + (x * b * 0.8 - y * a * 1.1 + s).sin()) as f32 / 2.0;
                    let one = |n: f64| 118.0 + 62.0 * wave(0.11 + n * 0.013, 0.05, n) + 48.0 * wave(0.031, 0.043 + n * 0.007, n + 2.0) + 26.0 * wave(0.29, 0.23 + n * 0.02, n + 5.0);
                    [one(0.0), one(1.0), one(2.0)].map(|v| v.clamp(0.0, 255.0))
                }
            }
        }
    }

    /// This part of a picture of the game with these rows on it, drawn at the picture's own size as the game draws it.
    pub(crate) fn picture(font: &Font, size: (i32, i32), part: Part, rows: &[Row], world: World, seed: u64) -> Mat {
        let (k, low) = (scale(size), lower(size));
        let (w, h) = (part.2 as usize, part.3 as usize);
        let mut all: Vec<[f32; 3]> = (0..w * h).map(|i| world.at((f64::from(part.0) + (i % w) as f64 + 0.5) / k, (f64::from(part.1) + (i / w) as f64 + 0.5) / k, seed)).collect();
        for r in rows {
            let middle = r.middle + low + LOWER;
            let n = name(font, &r.text);
            let mut words = Written::new(w, h);
            let at = Piece { k, x: f64::from(part.0), y: f64::from(part.1), soft: 1.3 };
            let text = if n.cut { let left = n.left(font); left[r.cut.min(left.len() - 1)].text.clone() } else { r.text.clone() };
            font.write(&mut words, &at, &text, n.size, BEGINS - r.slid, middle);
            font.write(&mut words, &at, &format!("x{}", r.number), LARGE, n.x() - r.slid, middle);
            words.done();
            let long = (163.0 + n.wide + 32.0 + 60.0 + 111.0).max(934.0);
            for (i, c) in all.iter_mut().enumerate() {
                let (x, y) = (i % w, i / w);
                let (u, v) = ((f64::from(part.0) + x as f64 + 0.5) / k - 118.0 + r.slid, (f64::from(part.1) + y as f64 + 0.5) / k - middle);
                if v.abs() > 62.0 || u < -8.0 {
                    continue;
                }
                let mut over = |colour: [f32; 3], a: f64| (0..3).for_each(|n| c[n] += (colour[n] - c[n]) * a.clamp(0.0, 1.0) as f32 * r.strong);
                let edge = |d: f64| (0.5 - d * k).clamp(0.0, 1.0);
                let body = edge((-u).max(v.abs() - 56.2));
                let strip = 0.42 * ((long - u) / 324.0).clamp(0.0, 1.0);
                over(STRIP, body * strip);
                if r.quality > 4 {
                    over(GLOWS[r.quality as usize - 5], body * 0.6 * (1.0 - u / 250.0).clamp(0.0, 1.0));
                }
                let bar = if r.quality == 6 { let t = ((v + 36.0) / 6.0).clamp(0.0, 11.999); let (a, b, f) = (RAINBOW[t as usize], RAINBOW[t as usize + 1], t.fract() as f32); std::array::from_fn(|n| f32::from(a[n]) + (f32::from(b[n]) - f32::from(a[n])) * f) } else { QUALITY[r.quality as usize - 1].map(f32::from) };
                let (across, down) = (((u - 24.0).abs() - 6.0).max(-6.0), v.abs() - 36.0);
                // (its corners are round)
                over(bar, edge(if across > -6.0 && down > -6.0 { (across + 6.0).max(0.0).hypot((down + 6.0).max(0.0)) - 6.0 } else { across.max(down) }));
                over([200.0, 170.0, 90.0], edge((u - 97.0).hypot(v) - 42.0));
                let (ink, shade) = (f64::from(words.ink[x * h + y]) / 255.0, f64::from(words.shade[x * h + y]) / 255.0);
                over([0.0; 3], shade * 0.4 / (1.0 - ink).max(0.01));
                let down = ((v + 34.0) / 68.0).clamp(0.0, 1.0) as f32;
                over(match r.quality { 5 => [255.0, 198.0, 75.0], 6 => [79.0 + 176.0 * down, 207.0 - 63.0 * down, 255.0 - 20.0 * down], _ => [255.0; 3] }, ink);
                over([255.0; 3], body * f64::from(r.flash));
            }
        }
        Mat { w, h, c: 3, data: all.iter().flat_map(|c| [c[2], c[1], c[0]]).map(|v| (v + 0.5).clamp(0.0, 255.0) as u8).collect() }
    }

    const SIZES: [(i32, i32); 7] = [(1280, 720), (1366, 768), (1920, 1080), (2560, 1440), (3840, 2160), (3440, 1440), (1920, 1200)];

    /// Labels of these names, all of one quality, with other names of the game beside them.
    pub(crate) fn names(labels: &[&str], others: &[&str], quality: u8) -> Names {
        let texts: HashMap<u32, String> = labels.iter().chain(others).enumerate().map(|(i, t)| (i as u32, t.to_string())).collect();
        let items = (0..labels.len() as u32).map(|i| (i + 100, Item { quality, name: i })).collect();
        Names::of_texts(&Gives { sorts: vec![], items, names: texts.keys().copied().collect() }, &texts, |_| Some(crate::words::tests::made())).unwrap()
    }

    fn found(size: (i32, i32), rows: &[Row], world: World) -> Vec<Bar> {
        let part = bars_part(size);
        bars(&picture(&crate::words::tests::made(), size, part, rows, world, 3), part, size)
    }

    #[test]
    fn a_bar_is_found_at_each_place_and_in_each_colour() {
        for size in SIZES {
            for world in [World::Calm, World::Busy, World::Bright] {
                assert_eq!(found(size, &[], world), [], "none where none is: {size:?} {world:?}");
                for quality in 1..=6u8 {
                    for place in 0..PLACES.len() {
                        assert_eq!(found(size, &[row(place, quality, "stone")], world), [Bar { place: place as u8, quality }], "{size:?} {world:?}");
                    }
                }
                // the usual five and the three under a card, each another colour
                for places in [0..5u8, 5..8] {
                    let all: Vec<Bar> = places.zip([5, 4, 3, 2, 1]).map(|(place, quality)| Bar { place, quality }).collect();
                    let rows: Vec<Row> = all.iter().map(|b| row(b.place as usize, b.quality, "coral")).collect();
                    assert_eq!(found(size, &rows, world), all, "{size:?} {world:?}");
                    // and out of the picture with whole rows the same
                    let part = words_part(size);
                    assert_eq!(bars(&picture(&crate::words::tests::made(), size, part, &rows, world, 3), part, size), all, "{size:?} {world:?}");
                }
            }
        }
    }

    #[test]
    fn a_row_on_its_way_is_no_bar_or_the_right_one() {
        for size in SIZES {
            // while it comes in or goes its colour is not its own yet: no bar, and never another colour
            for (strong, slid) in [(0.2, 60.0), (0.5, 30.0), (0.7, 18.0), (0.5, 0.0), (0.8, 0.0)] {
                for quality in 1..=6 {
                    let half = found(size, &[Row { strong, slid, ..row(1, quality, "coral") }], World::Calm);
                    assert!(half.is_empty() || half == [Bar { place: 1, quality }], "{size:?} {strong} {slid} {quality}: {half:?}");
                }
            }
            // a golden row's first second, under the game's flash
            assert_eq!(found(size, &[Row { flash: 0.7, ..row(0, 5, "coral") }, row(1, 4, "stone")], World::Calm), [Bar { place: 1, quality: 4 }]);
            // at its place it may still creep a little
            assert_eq!(found(size, &[Row { slid: 0.6, middle: PLACES[2] + 4.0, ..row(2, 3, "coral") }], World::Busy), [Bar { place: 2, quality: 3 }]);
            // the first has gone and the two under it move up: they stand nowhere
            let up: Vec<Row> = [(1, 4), (2, 3)].iter().map(|&(p, quality)| Row { middle: PLACES[p] - 60.0, ..row(p, quality, "coral") }).collect();
            assert_eq!(found(size, &up, World::Calm), []);
        }
        let size = (1920, 1080);
        assert!(bars(&Mat::new(4, 4, 3), bars_part(size), size).is_empty(), "another picture than the one asked for");
    }

    /// The part of the game's picture with the row at this height, and little more.
    fn around(size: (i32, i32), middle: f64) -> Part {
        part(size, (ROWS.0, middle - 40.0, ROWS.2, middle + 40.0))
    }

    /// What is read of a row, the bar given.
    fn read(names: &mut Names, size: (i32, i32), r: &Row, world: World, seed: u64, among: &[u16]) -> Option<u16> {
        let part = around(size, r.middle);
        let m = picture(&crate::words::tests::made(), size, part, std::slice::from_ref(r), world, seed);
        let place = (0..PLACES.len()).min_by(|a, b| (PLACES[*a] - r.middle).abs().total_cmp(&(PLACES[*b] - r.middle).abs())).unwrap();
        names.tell(&m, part, size, Bar { place: place as u8, quality: r.quality }, among)
    }

    const NAMES: [&str; 6] = ["coral branch", "coral branches", "Voxel coin", "amber", "chamomile Rice", "stone 1"];

    #[test]
    fn a_name_is_told_and_no_other_in_its_stead() {
        for size in SIZES {
            for (i, quality) in [1, 4, 5, 6].into_iter().enumerate() {
                let mut names = names(&NAMES, &["stone 2", "stone 3", "coral trench"], quality);
                let all: Vec<u16> = (0..NAMES.len() as u16).collect();
                for (n, text) in NAMES.iter().enumerate() {
                    let world = [World::Calm, World::Busy, World::Bright][(n + i) % 3];
                    let place = (n * 2 + i) % PLACES.len();
                    let r = row(place, quality, text);
                    let label = names.of(n as u32 + 100).unwrap();
                    assert_eq!(read(&mut names, size, &r, world, n as u64, &all), Some(label), "{text} {size:?} {world:?} {quality}");
                    // without it no other is told, however alike; and none in another colour
                    let others: Vec<u16> = all.iter().copied().filter(|l| *l != label).collect();
                    assert_eq!(read(&mut names, size, &r, world, n as u64, &others), None, "{text} {size:?} {world:?} {quality}");
                    assert_eq!(read(&mut names, size, &Row { quality: 3, ..r }, world, n as u64, &all), None);
                }
                // a name of the game that nothing here gives, one letter from one that something does
                assert_eq!(read(&mut names, size, &row(1, quality, "stone 2"), World::Calm, 1, &all), None, "{size:?} {quality}");
                assert_eq!(read(&mut names, size, &row(1, quality, "coral trench"), World::Calm, 1, &all), None, "{size:?} {quality}");
            }
        }
    }

    #[test]
    fn two_names_a_letter_apart_are_told_apart() {
        let pairs = ["stone 1", "stone 2", "stone 3", "hour", "tour", "brace", "trace", "Rain", "Ruin"];
        for size in SIZES {
            let mut names = names(&pairs, &[], 4);
            let all: Vec<u16> = (0..pairs.len() as u16).collect();
            for (n, text) in pairs.iter().enumerate() {
                assert_eq!(read(&mut names, size, &row(n % 5, 4, text), World::Busy, n as u64, &all), Some(n as u16), "{text} {size:?}");
                assert_eq!(read(&mut names, size, &row(n % 5, 4, text), World::Busy, n as u64, &all.iter().copied().filter(|l| *l != n as u16).collect::<Vec<_>>()), None, "{text} {size:?}");
            }
        }
    }

    #[test]
    fn a_name_too_long_for_the_list_is_never_told() {
        let long = "a chamomile branch on the red coral stone under a silver trace";
        let begun = "a chamomile branch on the red coral amber";
        let mut names = names(&[long, begun, "coral"], &[], 2);
        assert!(!names.readable(0) && names.readable(1) && names.readable(2) && !names.readable(7));
        assert!(names.names[1].size < LARGE && names.names[1].size >= LEAST, "in smaller letters");
        for size in SIZES {
            assert_eq!(read(&mut names, size, &row(1, 2, long), World::Calm, 1, &[0, 1, 2]), None, "{size:?}");
            assert_eq!(read(&mut names, size, &row(1, 2, begun), World::Calm, 1, &[0, 1, 2]), Some(1), "{size:?}");
        }
    }

    /// The list cuts one name so that what is left of it is another, or nearly so: that one can't be read either.
    #[test]
    fn a_name_like_what_is_left_of_a_cut_one_is_never_told() {
        let font = crate::words::tests::made();
        let mut tried = [0; 2];
        for (first, last) in [("a", "13"), ("a red", "12"), ("one", "21"), ("the", "4"), ("in", "2"), ("ice", "3")].into_iter().flat_map(|f| ["trace", "coral trench", "sour stone", "lid"].map(|l| (f.0, format!("{l} {}", f.1)))) {
            let long = format!("{first} chamomile branch on the red coral stone under {last}");
            for (cut, left) in name(&font, &long).left(&font).iter().enumerate() {
                assert!(long.starts_with(&left.text) && font.long(&left.text).unwrap() * LEAST <= BOX);
                // (a name that just fits stands in letters as large; one with more room in the box has larger ones, and is another)
                let like = name(&font, &left.text);
                if like.cut || like.size > LEAST + 0.2 {
                    continue;
                }
                tried[cut] += 1;
                let mut with = names(&[&left.text, "coral"], &[&long], 2);
                let mut without = names(&[&left.text, "coral"], &[], 2);
                assert!(!with.readable(0) && with.readable(1) && without.readable(0), "{left:?}");
                for size in SIZES {
                    assert_eq!(read(&mut with, size, &Row { cut, ..row(1, 2, &long) }, World::Calm, 1, &[0, 1]), None, "{left:?} {size:?}");
                    assert_eq!(read(&mut without, size, &row(1, 2, &left.text), World::Calm, 1, &[0, 1]), Some(0), "{left:?} {size:?}");
                }
            }
        }
        assert!(tried[0] > 1, "{tried:?}");
        // one that fills the box with quite other letters is read
        assert!(names(&["Voxel coin on the red coral stone under a m"], &["a chamomile branch on the red coral stone under a silver trace"], 2).readable(0));
    }

    #[test]
    fn a_row_that_comes_or_goes_is_its_own_name_or_none() {
        for size in SIZES {
            let mut names = names(&NAMES, &["stone 2", "stone 3"], 4);
            let all: Vec<u16> = (0..NAMES.len() as u16).collect();
            let mut told = 0;
            for (n, text) in NAMES.iter().enumerate() {
                for (strong, slid) in [(0.3, 0.0), (0.5, 0.0), (0.5, 0.4), (0.8, 0.0), (0.6, 8.0), (0.3, 40.0)] {
                    let said = read(&mut names, size, &Row { strong, slid, ..row(1, 4, text) }, World::Calm, 2, &all);
                    assert!(said.is_none() || said == Some(n as u16), "{text} {size:?} {strong} {slid}: {said:?}");
                    told += usize::from(said.is_some() && strong == 0.5);
                }
            }
            assert!(told >= 10, "half see-through and at its place: {told} of 12 at {size:?}");
            // a golden row under the game's flash
            let mut gold = super::tests::names(&NAMES, &[], 5);
            assert_eq!(read(&mut gold, size, &Row { flash: 0.95, ..row(1, 5, "amber") }, World::Calm, 2, &all), None);
        }
    }

    /// The x behind a name rules those of another length out before they are drawn: no name that would have been told.
    #[test]
    fn what_the_x_rules_out_would_not_have_been_told() {
        let texts = ["coral", "amber", "stone 1", "stone 12", "Voxel coin", "Voxel coins", "coral branch", "chamomile Rice", "a trace", "Rain", "silver", "a chamomile branch on the red coral stone 12"];
        let mut names = names(&texts, &[], 4);
        let all: Vec<u16> = (0..texts.len() as u16).collect();
        let mut spared = 0;
        for size in [SIZES[0], SIZES[2], SIZES[4]] {
            for (seed, text) in texts.iter().enumerate() {
                for (world, slid, strong) in [(World::Calm, 0.0, 1.0), (World::Busy, 0.7, 1.0), (World::Bright, 0.0, 0.4), (World::Busy, 30.0, 0.6)] {
                    let part = around(size, PLACES[1]);
                    let bar = Bar { place: 1, quality: 4 };
                    let m = picture(&names.font, size, part, &[Row { strong, slid, ..row(1, 4, text) }], world, seed as u64);
                    let told = names.tell(&m, part, size, bar, &all);
                    assert_eq!(told, names.told(&m, part, size, bar, &all, f64::MAX), "{text} {size:?} {world:?} {slid}");
                    let band = Band::of(&m, part, size, bar).unwrap();
                    spared += names.names.iter().filter(|n| band.x_off(&names.font, n) > X_OFF).count();
                }
            }
        }
        assert!(spared > 1200, "{spared} of 1,728 not drawn");
    }

    #[test]
    fn words_a_little_beside_their_place_are_told_there() {
        // (no picture of the game at 720p or 1440p was there to measure them on: half a pixel is what may be wrong)
        let font = crate::words::tests::made();
        for size in SIZES {
            let mut names = names(&["stone 1", "stone 2", "coral branch"], &[], 4);
            let part = around(size, PLACES[2]);
            let pixel = 1.0 / scale(size).min(MOST);
            for (slid, low) in [(0.0, 0.5), (0.0, -0.5), (0.5, 0.25), (-0.4, 0.5)] {
                let r = Row { middle: PLACES[2] + low * pixel, slid: slid * pixel, ..row(2, 4, "stone 2") };
                let m = picture(&font, size, part, &[r], World::Calm, 5);
                let bar = Bar { place: 2, quality: 4 };
                assert_eq!((names.tell(&m, part, size, bar, &[0, 1, 2]), names.tell(&m, part, size, bar, &[0, 2])), (Some(1), None), "{size:?} {slid} {low}");
            }
        }
    }

    #[test]
    fn a_whole_list_is_read_out_of_one_picture() {
        let font = crate::words::tests::made();
        let texts: HashMap<u32, String> = NAMES.iter().enumerate().map(|(i, t)| (i as u32, t.to_string())).collect();
        let items = (0..5).map(|i| (i, Item { quality: 5 - i as u8, name: i })).collect();
        let mut names = Names::of_texts(&Gives { sorts: vec![], items, names: vec![] }, &texts, |_| Some(crate::words::tests::made())).unwrap();
        for size in SIZES {
            let part = words_part(size);
            let rows: Vec<Row> = (0..5).map(|i| row(i, 5 - i as u8, NAMES[i])).collect();
            let m = picture(&font, size, part, &rows, World::Calm, 1);
            let told: Vec<_> = bars(&m, part, size).into_iter().map(|bar| (bar.place, names.tell(&m, part, size, bar, &[0, 1, 2, 3, 4]))).collect();
            assert_eq!(told, (0..5).map(|i| (i, Some(u16::from(i)))).collect::<Vec<_>>(), "{size:?}");
        }
    }

    #[test]
    fn a_large_picture_is_averaged_down() {
        // (a picture of one colour a pixel: what of it lands in the band's pixels)
        let size = (3840, 2160);
        let part = words_part(size);
        let mut m = Mat::new(part.2 as usize, part.3 as usize, 3);
        let bar = Bar { place: 1, quality: 1 };
        let even = Band::of(&m, part, size, bar).unwrap();
        assert_eq!((even.at.k, even.h, even.w), (0.4, 25, 305));
        assert!(even.lit.iter().all(|v| *v == 0));
        // two pixels of the picture's lines and columns make one of the band's
        let (x, y) = ((even.at.x as i32 + 10) * 2 - part.0, (even.at.y as i32 + 5) * 2 - part.1);
        for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            m.data[(((y + dy) * part.2 + x + dx) * 3) as usize..][..3].fill(200);
        }
        let one = Band::of(&m, part, size, bar).unwrap();
        assert_eq!(one.lit.iter().filter(|v| **v != 0).count(), 1);
        assert_eq!(one.lit[10 * one.h + 5], 1600);
        // three quarters of a 1440p picture's: nothing gets lost
        let size = (2560, 1440);
        let part = words_part(size);
        m = Mat { w: part.2 as usize, h: part.3 as usize, c: 3, data: vec![100; (part.2 * part.3 * 3) as usize] };
        assert!(Band::of(&m, part, size, bar).unwrap().lit.iter().all(|v| *v == 800));
        // a part that does not hold the row
        assert!(Band::of(&m, (part.0, part.1, part.2, 40), size, bar).is_none());
    }

    /// The number behind a name: told as it is, or not at all, and never of a longer one.
    #[test]
    fn a_single_figure_is_told_and_a_longer_number_is_not() {
        for size in SIZES {
            let (mut told, mut all) = (0, 0);
            for (i, quality) in [1, 4, 5, 6].into_iter().enumerate() {
                let names = names(&NAMES, &[], quality);
                for number in [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 12, 17, 20, 71, 99, 111, 250, 1000] {
                    let n = (number as usize + i) % NAMES.len();
                    let r = Row { number, ..row((number as usize + i) % PLACES.len(), quality, NAMES[n]) };
                    let world = [World::Calm, World::Busy, World::Bright][(number as usize + i) % 3];
                    let part = words_part(size);
                    let m = picture(&crate::words::tests::made(), size, part, std::slice::from_ref(&r), world, u64::from(number));
                    let place = PLACES.iter().position(|p| *p == r.middle).unwrap() as u8;
                    let it = names.number(&m, part, size, Bar { place, quality }, names.of(n as u32 + 100).unwrap());
                    assert!(it.is_none_or(|it| u32::from(it) == number), "{number} read as {it:?}: {size:?} {world:?} {quality}");
                    (told, all) = (told + usize::from(it.is_some()), all + usize::from(number < 10));
                }
            }
            assert!(told * 10 >= all * 9, "{told} of {all} told: {size:?}");
        }
    }

    /// White figures hardly stand out from white ground: a number whose further figures stand there isn't told by its first one, nor
    /// a name by another whose one other letter stands there.
    #[test]
    fn what_stands_over_white_ground_is_not_taken_for_nothing() {
        let font = crate::words::tests::made();
        let (mut told, mut all) = (0, 0);
        for size in SIZES {
            let part = words_part(size);
            // (the strip is gone there, behind a name this long)
            for text in ["coral branch", "a chamomile branch on the red coral stone 12"] {
                let of = names(&[text], &[], 4);
                let bar = Bar { place: 1, quality: 4 };
                let x = of.names[0].x();
                for number in [1, 4, 6, 7, 9, 10, 11, 14, 17, 41, 61, 71, 77, 91, 141] {
                    for edge in 0..12 {
                        let world = World::Turns(x + X + FIGURE * (0.6 + f64::from(edge) / 10.0));
                        let m = picture(&font, size, part, &[Row { number, ..row(1, 4, text) }], world, 1);
                        let it = of.number(&m, part, size, bar, 0);
                        assert!(it.is_none_or(|it| u32::from(it) == number), "x{number} behind {text:?} read as {it:?}: {size:?} {edge}");
                        (told, all) = (told + usize::from(it.is_some()), all + usize::from(number < 10));
                    }
                }
            }
            let pair = ["a coral c", "a coral 0"];
            let mut two = names(&pair, &[], 4);
            let end = BEGINS + two.names[0].wide;
            for (i, text) in pair.into_iter().enumerate() {
                for edge in 0..20 {
                    let m = picture(&font, size, part, &[row(1, 4, text)], World::Turns(end - 4.0 * f64::from(edge)), 1);
                    let it = two.tell(&m, part, size, Bar { place: 1, quality: 4 }, &[1 - i as u16]);
                    assert_eq!(it, None, "{text:?} told for the other: {size:?} {edge}");
                }
            }
        }
        assert!(told * 5 >= all * 2, "{told} of {all} single figures told");
    }

    /// Where a row's number begins is found without knowing its name: at the same place in every picture, or nowhere.
    #[test]
    fn a_number_is_found_whatever_name_it_stands_behind() {
        let font = crate::words::tests::made();
        // (names with an x of their own in every place, one in small letters, one that is cut)
        let texts = ["x", "coral branch", "Voxel coin", "a box", "a x branch x", "box 2", "stone 12", "a chamomile branch on the red coral stone 12", "a chamomile branch on the red coral stone under a silver trace"];
        let names = names(&["coral"], &[], 4);
        for size in SIZES {
            let (mut told, mut all) = (0, 0);
            for (i, text) in texts.iter().enumerate() {
                let x = name(&font, text).x();
                for (n, number) in [1, 2, 5, 7, 9, 10, 48, 300].into_iter().enumerate() {
                    let quality = [1, 4, 5, 6][(i + n) % 4];
                    let world = [World::Calm, World::Busy, World::Bright][(i * 3 + n) % 5 % 3];
                    let r = Row { number, strong: if world == World::Calm { 0.5 } else { 1.0 }, cut: n % 2, ..row((i + n) % PLACES.len(), quality, text) };
                    let part = words_part(size);
                    let m = picture(&font, size, part, std::slice::from_ref(&r), world, (i * 10 + n) as u64);
                    let place = PLACES.iter().position(|p| *p == r.middle).unwrap() as u8;
                    let wide = names.wide(&m, part, size, Bar { place, quality });
                    assert!(wide.is_none_or(|w| (f64::from(w) - x).abs() <= 2.0), "{text} x{number}: {wide:?} for {x:.1}: {size:?} {world:?} {quality}");
                    (told, all) = (told + usize::from(wide.is_some()), all + 1);
                }
            }
            assert!(told * 10 >= all * 8, "{told} of {all} found: {size:?}");
            // of one that has not come all the way none, or where it will be
            for (n, text) in texts.iter().enumerate() {
                let r = Row { slid: [0.5, 1.0, 1.5, 2.0, 2.5, 3.0, 4.0, 5.0, 8.0][n], ..row(1, [1, 4, 5, 6][n % 4], text) };
                let m = picture(&font, size, words_part(size), std::slice::from_ref(&r), World::Calm, n as u64);
                let bar = Bar { place: 1, quality: r.quality };
                let beside = slid(&m, words_part(size), size, bar);
                assert!(n > 6 || beside.is_some_and(|b| (b + r.slid).abs() < 0.8), "{size:?} {} {beside:?}", r.slid);
                let wide = names.wide(&m, words_part(size), size, bar);
                assert!(wide.is_none_or(|w| (f64::from(w) - name(&font, text).x()).abs() <= 3.0), "{text} {size:?} {}: {wide:?}", r.slid);
            }
            // and none where no row is
            let part = words_part(size);
            let m = picture(&font, size, part, &[], World::Busy, 3);
            assert!((0..5).all(|place| names.wide(&m, part, size, Bar { place, quality: 4 }).is_none()), "{size:?}");
        }
    }

    #[test]
    fn a_label_is_a_name_in_a_colour() {
        let texts: HashMap<u32, String> = [(1, "coral"), (2, "coral"), (3, "stone"), (9, "trace"), (10, "Zzz")].map(|(i, t)| (i, t.to_string())).into();
        let items = [(7, (4, 1)), (8, (4, 2)), (9, (3, 1)), (10, (1, 3)), (11, (1, 99)), (12, (1, 10))].map(|(i, (quality, name))| (i, Item { quality, name })).into();
        let n = Names::of_texts(&Gives { sorts: vec![], items, names: vec![1, 2, 3, 9, 10] }, &texts, |_| Some(crate::words::tests::made())).unwrap();
        assert_eq!(n.labels().iter().map(|l| (l.text.as_str(), l.quality)).collect::<Vec<_>>(), [("coral", 4), ("coral", 3), ("stone", 1), ("Zzz", 1)]);
        assert_eq!((n.of(7), n.of(8), n.of(9), n.of(11)), (Some(0), Some(0), Some(1), None), "one label for two items; none for an item without a name");
        assert!(n.readable(0) && !n.readable(3), "a letter the font hasn't");
        // what looks like it is known by its looks: as long and one letter another; and whatever has its text in another colour is no rival
        let n = names(&["stone 3", "coral"], &["stone 2", "stone 12", "corals", "trace"], 4);
        let rivals = |l: usize| n.rivals[l].iter().map(|r| n.names[*r as usize].text.as_str()).collect::<Vec<_>>();
        assert_eq!((rivals(0), rivals(1)), (vec!["stone 2"], vec![]));
    }

    #[test]
    fn the_list_hangs_at_the_lower_left_corner() {
        assert_eq!((bars_part((1920, 1080)), words_part((1920, 1080))), ((47, 592, 17, 288), (47, 592, 437, 288)));
        // a wider picture has it at the same place, a higher one as far from its foot
        assert_eq!(bars_part((2560, 1080)), bars_part((1920, 1080)));
        assert_eq!(bars_part((1920, 1200)), (47, 712, 17, 288));
        assert_eq!([1546.0, 1541.0, 1610.0, 1864.0, 2140.0, 2078.0, 2083.0, 1500.0].map(place), [Some(0), Some(0), None, Some(5), Some(7), Some(8), Some(4), None]);
    }

    /// The installed game: its data tables, what its things give (kept in the data folder `OW_DATA`), and the languages asked
    /// for (`OW_CODES`, or all 13).
    fn installed() -> (std::path::PathBuf, Gives, Vec<String>) {
        let game = crate::world::live_spots(Path::new(&std::env::var("OW_DATA").unwrap())).expect("the game's data");
        let codes = std::env::var("OW_CODES").unwrap_or_else(|_| alogs_gamedata::gamewords::LANGS.map(|l| l.code).join(","));
        let pm = alogs_gamedata::gamedata::find_game_data(Some(&crate::follow::player_log())).expect("the game");
        (pm, Gives::of(&game["gives"]).unwrap(), codes.split(',').map(str::to_string).collect())
    }

    /// By hand, with the installed game's own letters: a row of every label at each size of screen, over three worlds, read
    /// with all labels asked for whatever their colour, and once more without the right one; the same half see-through, and
    /// in gold and the sixth quality's colours; and a row of every other name the game has.
    #[test]
    #[ignore]
    fn every_name_in_every_language_by_hand() {
        let (pm, gives, codes) = installed();
        let game = crate::scenes::Bundles::game_data(&pm).unwrap();
        let mut all = [0usize; 9];
        for code in codes {
            let texts = crate::tongue::by_id(&code, &pm, gives.names.iter().copied().chain(gives.items.values().map(|i| i.name))).unwrap();
            let everyone: BTreeSet<&str> = texts.values().map(String::as_str).collect();
            let font = Font::rows(&game, &code, &everyone.iter().flat_map(|t| t.chars()).chain(['x', '1', '2']).collect()).unwrap();
            for size in &SIZES[..5] {
                let next = std::sync::atomic::AtomicUsize::new(0);
                let counts = std::sync::Mutex::new([0usize; 9]);
                std::thread::scope(|s| for _ in 0..6 { s.spawn(|| {
                    let mut names = Names::of_texts(&gives, &texts, |l| Font::rows(&game, &code, l)).unwrap();
                    let labels = names.labels.clone();
                    // (each text once, whatever its colours: they are asked for in the row's)
                    let ask: Vec<u16> = (0..labels.len()).filter(|&i| labels[..i].iter().all(|l| l.text != labels[i].text)).map(|i| i as u16).collect();
                    loop {
                        let n = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let Some(text) = everyone.iter().nth(n) else { break };
                        let label = ask.iter().copied().find(|l| labels[*l as usize].text == *text);
                        // (a name no thing gives: one row, each at another place and over another world)
                        let own = name(&font, text);
                        let looks = if label.is_some() { 9 } else if own.cut { 2 } else { 1 };
                        for i in 0..looks {
                            let quality = [label.map_or(4, |l| labels[l as usize].quality), 5, 6][i / 3];
                            // (one that looks like what is left of a cut one is read as little as that)
                            let cut = own.cut || label.is_some_and(|l| !names.readable(l));
                            names.labels.iter_mut().for_each(|l| l.quality = quality);
                            let world = [World::Calm, World::Busy, World::Bright][(n + i) % 3];
                            let mut said = |strong: f32, among: &[u16]| {
                                let r = Row { strong, cut: i % 2, ..row((n + i) % PLACES.len(), quality, text) };
                                let part = around(*size, r.middle);
                                let m = picture(&font, *size, part, std::slice::from_ref(&r), world, n as u64);
                                names.tell(&m, part, *size, Bar { place: ((n + i) % PLACES.len()) as u8, quality }, among)
                            };
                            let told = said(1.0, &ask);
                            let without: Vec<u16> = ask.iter().copied().filter(|l| Some(*l) != label).collect();
                            let mut c = [0; 9];
                            match label {
                                _ if cut => c[3 + usize::from(told.is_some())] += 1,
                                Some(_) => {
                                    c[if told == label { 0 } else { 1 + usize::from(told.is_some()) }] += 1;
                                    c[5] += usize::from(said(1.0, &without).is_some());
                                    let half = said(0.5, &ask);
                                    c[6 + usize::from(half == label)] += 1;
                                    c[2] += usize::from(half.is_some() && half != label);
                                }
                                None => c[5] += usize::from(told.is_some()),
                            }
                            if c[2] + c[4] + c[5] > 0 {
                                println!("   WRONG: {text} at {size:?}, quality {quality}, {world:?}: {:?}", told.map(|l| &labels[l as usize].text));
                            }
                            let mut to = counts.lock().unwrap();
                            to.iter_mut().zip(c).for_each(|(a, b)| *a += b);
                        }
                    }
                }); });
                let c = counts.into_inner().unwrap();
                println!("{code} {}p: right {}, not told {}, wrong {}; cut {} of them told {}; another taken for it {} (of {} names); half see-through right {} of {}", size.1, c[0], c[1], c[2], c[3] + c[4], c[4], c[5], everyone.len(), c[7], c[6] + c[7]);
                all.iter_mut().zip(c).for_each(|(a, b)| *a += b);
            }
        }
        println!("all: right {}, not told {}, wrong {}; cut {} of them told {}; another taken for it {}; half see-through right {} of {}", all[0], all[1], all[2], all[3] + all[4], all[4], all[5], all[7], all[6] + all[7]);
        assert_eq!((all[2], all[4], all[5]), (0, 0, 0));
    }

    /// By hand, with the installed game's own letters: at each size of screen a row of every name the game has, with another number
    /// at each, over three worlds: where the number begins, asked of the picture alone, and the number.
    #[test]
    #[ignore]
    fn every_number_in_every_language_by_hand() {
        let (pm, gives, codes) = installed();
        let game = crate::scenes::Bundles::game_data(&pm).unwrap();
        let mut all = [0usize; 7];
        for code in codes {
            let texts = crate::tongue::by_id(&code, &pm, gives.names.iter().copied().chain(gives.items.values().map(|i| i.name))).unwrap();
            let everyone: BTreeSet<&str> = texts.values().map(String::as_str).collect();
            let font = Font::rows(&game, &code, &everyone.iter().flat_map(|t| t.chars()).chain("x0123456789".chars()).collect()).unwrap();
            let mut names = Names::of_texts(&gives, &texts, |l| Font::rows(&game, &code, l)).unwrap();
            // (whatever name: its number is asked for as that of a label)
            names.names = everyone.iter().map(|t| name(&font, t)).collect();
            for size in &SIZES[..5] {
                let next = std::sync::atomic::AtomicUsize::new(0);
                let counts = std::sync::Mutex::new([0usize; 7]);
                std::thread::scope(|s| for _ in 0..6 { s.spawn(|| loop {
                    let n = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let Some(text) = names.names.get(n).map(|n| n.text.as_str()) else { break };
                    let (quality, place) = ([4, 3, 1, 5, 6, 2][n / 27 % 6], n % PLACES.len());
                    let number = if n % 4 == 3 { [10, 12, 11, 15, 20, 30, 100, 71, 99, 1000][n / 4 % 10] } else { n as u32 % 9 + 1 };
                    let world = [World::Calm, World::Busy, World::Bright][n / 9 % 3];
                    let r = Row { number, cut: n % 2, strong: if n % 5 == 0 && world == World::Calm { 0.5 } else { 1.0 }, ..row(place, quality, text) };
                    let part = around(*size, r.middle);
                    let m = picture(&font, *size, part, std::slice::from_ref(&r), world, n as u64);
                    let bar = Bar { place: place as u8, quality };
                    let (wide, x) = (names.wide(&m, part, *size, bar), names.names[n].x());
                    let read = names.number(&m, part, *size, bar, n as u16);
                    let mut c = [0; 7];
                    c[match wide { None => 1, Some(w) if (f64::from(w) - x).abs() <= 2.0 => 0, _ => 2 }] = 1;
                    if !names.names[n].cut {
                        c[match read { None if number > 9 => 6, None => 4, Some(n) if u32::from(n) == number => 3, _ => 5 }] = 1;
                    }
                    if c[2] + c[5] > 0 {
                        println!("   WRONG: {text} x{number} at {size:?}, quality {quality}, {world:?}: begins at {wide:?} for {x:.1}, read as {read:?}");
                    }
                    counts.lock().unwrap().iter_mut().zip(c).for_each(|(a, b)| *a += b);
                }); });
                let c = counts.into_inner().unwrap();
                println!("{code} {}p: begins right {}, not found {}, wrong {}; number right {}, not told {}, wrong {}, a longer one not told {}", size.1, c[0], c[1], c[2], c[3], c[4], c[5], c[6]);
                all.iter_mut().zip(c).for_each(|(a, b)| *a += b);
            }
        }
        println!("all: begins right {}, not found {}, wrong {}; number right {}, not told {}, wrong {}, a longer one not told {}", all[0], all[1], all[2], all[3], all[4], all[5], all[6]);
        assert_eq!((all[2], all[5]), (0, 0));
    }

    /// By hand: rows in pictures (the folder `OW_ROWS`; its `rows.txt` has a line for each, parted by tabs: the file, the size
    /// of the game's picture, the part of it the file has, the language, and the rows in it as place:quality:name, or
    /// place:quality:name ×number, with a ~ before one that has not come to its place yet or fades). Their bars, their names among
    /// all labels of the colour, where their numbers begin, and the numbers.
    #[test]
    #[ignore]
    fn rows_in_pictures_by_hand() {
        let (pm, mut gives, _) = installed();
        let game = crate::scenes::Bundles::game_data(&pm).unwrap();
        let folder = std::path::PathBuf::from(std::env::var("OW_ROWS").unwrap());
        let list = std::fs::read_to_string(folder.join("rows.txt")).unwrap();
        // what a line says of a row: whether it is still on its way, its bar, its name
        let row_of = |r: &str| {
            let (moves, r) = r.strip_prefix('~').map_or((false, r), |r| (true, r));
            let r: Vec<&str> = r.splitn(3, ':').collect();
            let (text, number) = r[2].rsplit_once(" ×").map_or((r[2], None), |(t, n)| (t, n.parse::<u32>().ok()));
            (moves, Bar { place: r[0].parse().unwrap(), quality: r[1].parse().unwrap() }, text.to_string(), number)
        };
        let (mut names, mut code) = (None, String::new());
        let mut c = std::collections::BTreeMap::<String, usize>::new();
        for line in list.lines() {
            let of: Vec<&str> = line.split('\t').collect();
            let numbers = |s: &str| s.split(' ').map(|v| v.parse::<i32>().unwrap()).collect::<Vec<_>>();
            let (size, has) = (numbers(of[1]), numbers(of[2]));
            let size = (size[0], size[1]);
            if code != of[3] {
                code = of[3].into();
                let texts = crate::tongue::by_id(&code, &pm, gives.names.iter().copied().chain(gives.items.values().map(|i| i.name))).unwrap();
                // (the pictures may have rows of things that nothing on the map gives)
                for (_, bar, text, _) in list.lines().filter(|l| l.split('\t').nth(3) == Some(&code)).flat_map(|l| l.split('\t').skip(4)).map(row_of) {
                    if let Some((id, _)) = texts.iter().find(|t| *t.1 == text) {
                        gives.items.insert(1 << 30 | id << 3 | u32::from(bar.quality), Item { quality: bar.quality, name: *id });
                    }
                }
                names = Names::of_texts(&gives, &texts, |l| Font::rows(&game, &code, l));
            }
            let names = names.as_mut().unwrap();
            let picture = image::open(folder.join(of[0])).unwrap().to_rgb8();
            let part = words_part(size);
            let m = Mat { w: part.2 as usize, h: part.3 as usize, c: 3, data: (0..part.3).flat_map(|y| (0..part.2).map(move |x| (x, y))).flat_map(|(x, y)| {
                let p = picture.get_pixel((x + part.0 - has[0]) as u32, (y + part.1 - has[1]) as u32);
                [p[2], p[1], p[0]]
            }).collect() };
            let mut rows: Vec<(bool, Bar, String, Option<u32>)> = of[4..].iter().map(|r| row_of(r)).collect();
            *c.entry("pictures".into()).or_default() += 1;
            for bar in bars(&m, part, size) {
                let Some(i) = rows.iter().position(|r| r.1 == bar) else {
                    *c.entry("BAR WHERE NONE IS".into()).or_default() += 1;
                    println!("   {}: a bar that is none: {bar:?}", of[0]);
                    continue;
                };
                let (moves, _, text, number) = rows.remove(i);
                let ask: Vec<u16> = (0..names.labels.len() as u16).collect();
                let own = names.labels.iter().position(|l| l.text == text && l.quality == bar.quality).map(|l| l as u16);
                let told = names.tell(&m, part, size, bar, &ask);
                let kind = match (moves, told) {
                    _ if own.is_none_or(|l| !names.readable(l)) => if told.is_some() { "A NAME FOR ONE THAT CAN'T BE READ" } else { "none for one that can't be read" },
                    (false, None) => "not told",
                    (true, None) => "on its way, not told",
                    (false, _) if told == own => "right",
                    (true, _) if told == own => "on its way, right",
                    _ => "WRONG",
                };
                *c.entry(kind.into()).or_default() += 1;
                if kind.contains("NAME") || matches!(kind, "WRONG" | "not told") {
                    println!("   {} {bar:?}: {kind}: {text} {:?}", of[0], told.map(|l| &names.labels[l as usize].text));
                }
                // where its number begins, and the number of one whose name can be read
                let (x, on) = (name(&names.font, &text).x(), if moves { "on its way, " } else { "" });
                let wide = names.wide(&m, part, size, bar);
                let kind = match wide {
                    None => "length not found",
                    Some(w) if (f64::from(w) - x).abs() <= 3.0 => "length right",
                    _ => "LENGTH WRONG",
                };
                *c.entry(format!("{on}{kind}")).or_default() += 1;
                if kind != "length right" {
                    println!("   {} {bar:?}: {on}{kind}: {wide:?} for {x:.1}: {text}", of[0]);
                }
                if let (Some(number), Some(label)) = (number, own.filter(|l| names.readable(*l))) {
                    let read = names.number(&m, part, size, bar, label);
                    let kind = match read {
                        None => if number > 9 { "longer number not told" } else { "number not told" },
                        Some(n) if u32::from(n) == number => "number right",
                        _ => "NUMBER WRONG",
                    };
                    *c.entry(format!("{on}{kind}")).or_default() += 1;
                    if kind.contains("NUMBER") || kind == "number not told" {
                        println!("   {} {bar:?}: {on}{kind}: x{number} {read:?}: {text}", of[0]);
                    }
                }
                let without: Vec<u16> = ask.into_iter().filter(|l| Some(*l) != own).collect();
                *c.entry("ANOTHER TAKEN FOR IT".into()).or_default() += usize::from(names.tell(&m, part, size, bar, &without).is_some());
            }
            for (moves, bar, ..) in rows {
                *c.entry(String::from(if moves { "on its way, no bar" } else { "bar not seen" }).into()).or_default() += 1;
                if !moves {
                    println!("   {}: no bar seen: {bar:?}", of[0]);
                }
            }
        }
        println!("{c:?}");
        assert_eq!(["WRONG", "ANOTHER TAKEN FOR IT", "BAR WHERE NONE IS", "A NAME FOR ONE THAT CAN'T BE READ", "LENGTH WRONG", "NUMBER WRONG"].map(|k| c.get(k).copied().unwrap_or(0)), [0; 6]);
    }

    /// By hand: what a look costs (nothing else running), and the first use.
    #[test]
    #[ignore]
    fn what_a_look_costs_by_hand() {
        let (pm, gives, codes) = installed();
        let game = crate::scenes::Bundles::game_data(&pm).unwrap();
        let since = |t: std::time::Instant| t.elapsed().as_secs_f64() * 1000.0;
        for code in codes {
            let t = std::time::Instant::now();
            let texts = crate::tongue::by_id(&code, &pm, gives.names.iter().copied().chain(gives.items.values().map(|i| i.name))).unwrap();
            let read = since(t);
            let letters = std::cell::Cell::new(0.0);
            let t = std::time::Instant::now();
            let names = Names::of_texts(&gives, &texts, |l| {
                let t = std::time::Instant::now();
                let font = Font::rows(&game, &code, l);
                letters.set(since(t));
                font
            }).unwrap();
            println!("{code}: texts {read:.0} ms, letters {:.0} ms, what looks alike {:.0} ms; {} labels, {} names beside them", letters.get(), since(t) - letters.get(), names.labels.len(), names.names.len() - names.labels.len());
        }
        let mut names = Names::new("en", &pm, &gives).unwrap();
        // (labels of one colour in turn, the row's among them; the usual case is a handful)
        names.labels.iter_mut().for_each(|l| l.quality = 4);
        let readable: Vec<u16> = (0..names.labels.len() as u16).filter(|l| names.readable(*l)).collect();
        for size in [SIZES[2], SIZES[4]] {
            let timed = |what: &str, mut turn: Box<dyn FnMut() + '_>| {
                let mut all: Vec<f64> = (0..200).map(|_| { let t = std::time::Instant::now(); turn(); since(t) }).collect();
                all.sort_by(f64::total_cmp);
                println!("{}p {what}: {:.3} ms (half of them), {:.3} (nine of ten)", size.1, all[100], all[180]);
            };
            let rows: Vec<Row> = (0..5).map(|i| row(i, 4, &names.labels[readable[i * 7] as usize].text)).collect();
            for (part, what) in [(bars_part(size), "the bars' part"), (words_part(size), "the rows' part")] {
                let (none, five) = (picture(&names.font, size, part, &[], World::Busy, 1), picture(&names.font, size, part, &rows, World::Busy, 1));
                assert_eq!((bars(&none, part, size).len(), bars(&five, part, size).len()), (0, 5));
                timed(&format!("bars, {what}, none"), Box::new(|| { std::hint::black_box(bars(&none, part, size)); }));
                timed(&format!("bars, {what}, five"), Box::new(|| { std::hint::black_box(bars(&five, part, size)); }));
            }
            let part = words_part(size);
            let m = picture(&names.font, size, part, &rows, World::Calm, 1);
            let bar = Bar { place: 2, quality: 4 };
            let own = names.labels.iter().position(|l| l.text == rows[2].text).unwrap() as u16;
            assert!(names.wide(&m, part, size, bar).is_some() && names.number(&m, part, size, bar, own).is_none());
            timed("where a row's number begins", Box::new(|| { std::hint::black_box(names.wide(&m, part, size, bar)); }));
            timed("a number", Box::new(|| { std::hint::black_box(names.number(&m, part, size, bar, own)); }));
            for many in [1, 5, 20, 60] {
                let ask: Vec<u16> = readable.iter().copied().filter(|l| l % 7 == 0).chain(readable.iter().copied()).take(many.max(5)).skip(if many == 1 { 2 } else { 0 }).take(many).collect();
                names.drawn.clear();
                let t = std::time::Instant::now();
                let told = names.tell(&m, part, size, bar, &ask);
                println!("{}p a name among {many}, the first look: {:.2} ms, told: {}", size.1, since(t), told.is_some());
                timed(&format!("a name among {many}, later looks"), Box::new(|| { std::hint::black_box(names.tell(&m, part, size, bar, &ask)); }));
            }
        }
    }
}
