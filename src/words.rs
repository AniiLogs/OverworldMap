//! Words on the game's screen, told by their looks: a name the game may be showing is drawn as the game draws it, with
//! the game's own font, and looked for in the picture. (The owner's idea, 22 Dec 2026, when Windows' text reader made
//! "a Coral Branch" of a prompt's little picture and its name, and "Coral Br" of it on a smaller screen.) A reader has
//! to say which of all words it sees; here only the few names of what lies around the player are asked for, so one is
//! there or it is not.
//!
//! The font is read out of the player's installed game with aLogs' bundle reader (nothing of it is in this repository):
//! TextMeshPro's, a picture of every letter that holds how far each point is from the letter's edge, and a table of
//! where each letter is in it and how far apart letters stand.
//!
//! The names in the game's loot list are told by the same means (rows.rs). They stand at places known to a part of a
//! pixel, so those are drawn exactly as the game's shader does it (`Font::rows`, `Font::write`).

use alogs_sanctum::cv::Mat;
use alogs_unity::{CLASS_MONOBEHAVIOUR, CLASS_TEXTURE2D, Env};
use std::collections::{HashMap, HashSet};
use std::path::Path;

/// The letters of the game's European languages, where its other fonts haven't them.
const LATIN: &str = "UI_Font_Europe";

/// The fonts the game writes its prompts with, a letter from the first that has it: those of its loot list (the prompt's
/// interface file names the same one, and the game's table of fonts changes it for Japanese alone; its Latin letters fit
/// four pictures at 0.95 to 0.96, `LATIN`'s at 0.92: 26 Dec 2026), then the language's own for the letters these lack.
fn fonts(code: &str) -> Vec<&'static str> {
    let own: &[&str] = match code {
        "zh_TW" => &["UI_Font_Traditional_Chinese", LATIN],
        "ko_KR" => &["UI_Font_Korea", LATIN],
        "th_TH" => &["UI_Font_Thai", LATIN],
        "ru_RU" => &["UI_Font_Russian", LATIN],
        "vi_VN" => &["UI_Font_Vietnamese", LATIN],
        "de_DE" => &["UI_Font_German", LATIN],
        "fr_FR" => &["UI_Font_French", LATIN],
        "es_ES" => &["UI_Font_Spanish", LATIN],
        "pt_PT" => &["UI_Font_Portugal", LATIN],
        "id_ID" => &["UI_Font_Indonesian", LATIN],
        _ => &[LATIN],
    };
    row_fonts(code).iter().chain(own).copied().collect()
}
/// The fonts it writes its loot list with, by the row's own interface file: one for Japanese, one for all the others. The
/// second of each has the letters the first hasn't, all the Latin ones among them.
fn row_fonts(code: &str) -> &'static [&'static str] {
    match code {
        "ja_JP" => &["UI_Font_Japan", "UI_Font_Japan_Other"],
        _ => &["UI_Font_Chinese", "UI_Font_Chinese_Other"],
    }
}
const BUNDLES: &str = r"StreamingAssets\cvs\res\uab\win\DefaultPackage";
/// A row's shadow: the same letters again, so far right and down (pixels of the font's picture; the text's material: 0.2
/// and 0.6 of what its shader makes of 3).
const SHADOW: (f64, f64) = (0.4, 1.2);

struct Glyph {
    /// How far from an edge each point of its picture lies: 128 on it, 0 and 255 `pad` pixels out and in. The first row
    /// is the lowest; the letter itself begins `at` (left, bottom).
    near: Vec<u8>,
    w: usize,
    h: usize,
    at: (f64, f64),
    pad: f64,
    /// The size its numbers are for.
    point: f64,
    /// How it stands on the line: from the pen to its left edge, from the line up to its top, its size, and on to the
    /// next letter.
    left: f64,
    top: f64,
    size: (f64, f64),
    on: f64,
    /// Its place in the font's picture in whole pixels, a little more than its size: the game draws this over that.
    whole: (f64, f64),
    /// How high the font's capitals are, and how much nearer than `on` the next letter stands (a share of the size).
    cap: f64,
    closer: f64,
    /// How far a line with it reaches up and down (shares of the size): what the game counts for a line's height.
    high: (f64, f64),
}

pub struct Font {
    glyphs: HashMap<char, Glyph>,
    /// What it leaves between two lines beside their own heights (a share of the size; less than nothing in some fonts).
    gap: f64,
}

/// A line of text as light on nothing (0 to 1).
pub struct Line {
    pub w: usize,
    pub h: usize,
    pub lit: Vec<f32>,
}

/// A font's picture: its size and how far from an edge each point is, one byte a pixel. (Read as it is stored: 17 MB.
/// Made a picture in colour, it would be 67.)
fn distances(env: &Env, picture: &alogs_unity::value::V) -> Option<(usize, usize, Vec<u8>)> {
    let (w, h) = (picture.get("m_Width").as_i64()? as usize, picture.get("m_Height").as_i64()? as usize);
    let stored = picture.get("m_StreamData");
    if picture.get("m_TextureFormat").as_i64() == Some(alogs_unity::texture::ALPHA8)
        && let (Some(path), Some(at)) = (stored.get("path").as_str().filter(|p| !p.is_empty()), stored.get("offset").as_i64())
    {
        return Some((w, h, env.resource(path, at as u64, w * h).ok()?));
    }
    let img = env.texture_raw(picture).ok()?;
    (img.data.len() == img.width * img.height * 4).then(|| (img.width, img.height, img.data.chunks_exact(4).map(|p| p[3]).collect()))
}

/// Words written over a piece of a picture: how much of each pixel their letters cover, and their shadow what the letters
/// leave of it (0 to 255), column after column.
#[derive(Clone, Debug, Default)]
pub struct Written {
    pub h: usize,
    pub ink: Vec<i16>,
    pub shade: Vec<i16>,
}

/// How wide a line of these letters is at this size (px): each stands a little `closer` to the one before it.
fn across(line: &[&Glyph], px: f64) -> f64 {
    (line.iter().map(|g| g.on / g.point - g.closer).sum::<f64>() + line.last().map_or(0.0, |g| g.closer)) * px
}

/// How far a line of these letters reaches up and down (shares of its size).
fn reach(line: &[&Glyph]) -> (f64, f64) {
    line.iter().fold((0.0, 0.0), |r, g| (r.0.max(g.high.0), r.1.max(g.high.1)))
}

/// Where such a piece is: pixels to one of the game's interface units, its left and upper edge in pixels, and how many
/// pixels a letter takes from bare to covered at its edge.
#[derive(Clone, Copy, Debug)]
pub struct Piece {
    pub k: f64,
    pub x: f64,
    pub y: f64,
    pub soft: f64,
}

/// The letters of one of the game's fonts, each with its own piece of the font's picture, and what the font leaves
/// between two lines.
fn face(env: &Env, o: alogs_unity::Obj, f: &alogs_unity::value::V, only: Option<&HashSet<char>>) -> Option<(HashMap<char, Glyph>, f64)> {
    let n = |v: &alogs_unity::value::V, k: &str| v.get(k).as_f64();
    let picture = env.deref(o, f.get("m_AtlasTextures").as_list().first()?, CLASS_TEXTURE2D)?;
    let (wide, high, near) = distances(env, &env.read(picture).ok()?)?;
    let (pad, point) = (n(f, "m_AtlasPadding")?, n(f.get("m_FaceInfo"), "m_PointSize").filter(|p| *p > 0.0)?);
    let (cap, closer) = (n(f.get("m_FaceInfo"), "m_CapLine")?, -n(f, "normalSpacingOffset").unwrap_or(0.0) / 100.0);
    let info = |k: &str| n(f.get("m_FaceInfo"), k).unwrap_or(0.0) / point;
    let reach = (info("m_AscentLine"), -info("m_DescentLine"));
    let gap = info("m_LineHeight") - reach.0 - reach.1;
    let shapes: HashMap<i64, &alogs_unity::value::V> = f.get("m_GlyphTable").as_list().iter().filter_map(|g| Some((g.get("m_Index").as_i64()?, g))).collect();
    let letters = f.get("m_CharacterTable").as_list().iter().filter_map(|c| {
        let letter = char::from_u32(c.get("m_Unicode").as_i64()? as u32).filter(|c| only.is_none_or(|o| o.contains(c) || " '・".contains(*c)))?;
        let g = shapes.get(&c.get("m_GlyphIndex").as_i64()?)?;
        let (m, r) = (g.get("m_Metrics"), g.get("m_GlyphRect"));
        let (at, size) = ((n(r, "m_X")?, n(r, "m_Y")?), (n(m, "m_Width")?, n(m, "m_Height")?));
        let whole = (n(r, "m_Width")?, n(r, "m_Height")?);
        // its piece, with all around it that a line's soft edges reach
        let room = pad + 2.0;
        let (x0, y0) = ((at.0 - room).max(0.0) as usize, (at.1 - room).max(0.0) as usize);
        let (x1, y1) = (((at.0 + size.0.max(whole.0) + room).ceil() as usize).min(wide), ((at.1 + size.1.max(whole.1) + room).ceil() as usize).min(high));
        if x1 < x0 + 2 || y1 < y0 + 2 {
            return None;
        }
        let near = (y0..y1).flat_map(|y| &near[y * wide + x0..y * wide + x1]).copied().collect();
        let (left, top, on) = (n(m, "m_HorizontalBearingX")?, n(m, "m_HorizontalBearingY")?, n(m, "m_HorizontalAdvance")?);
        Some((letter, Glyph { near, w: x1 - x0, h: y1 - y0, at: (at.0 - x0 as f64, at.1 - y0 as f64), pad, point, left, top, size, on, whole, cap, closer, high: reach }))
    }).collect();
    Some((letters, gap))
}

impl Glyph {
    /// How far a point of its picture is inside the letter (-1 to 1), between its pixels.
    fn inside(&self, x: f64, y: f64) -> f64 {
        let (x, y) = ((x - 0.5).clamp(0.0, self.w as f64 - 1.001), (y - 0.5).clamp(0.0, self.h as f64 - 1.001));
        let (x0, y0) = (x as usize, y as usize);
        let (fx, fy) = (x - x0 as f64, y - y0 as f64);
        let p = |x: usize, y: usize| f64::from(self.near[y * self.w + x]);
        let v = (p(x0, y0) * (1.0 - fx) + p(x0 + 1, y0) * fx) * (1.0 - fy) + (p(x0, y0 + 1) * (1.0 - fx) + p(x0 + 1, y0 + 1) * fx) * fy;
        v / 127.5 - 1.0
    }
}

impl Font {
    /// The letters the game writes a language with (its code), from the installed game (its `Aniimo_Data`): all of them,
    /// or those of `only` (Chinese has 13,000). None where they can't be read.
    pub fn load(game_data: &Path, code: &str, only: Option<&HashSet<char>>) -> Option<Font> {
        Font::of(game_data, &fonts(code), only)
    }

    /// The letters it writes its loot list with.
    pub fn rows(game_data: &Path, code: &str, only: &HashSet<char>) -> Option<Font> {
        Font::of(game_data, row_fonts(code), Some(only))
    }

    /// These fonts' letters, a letter from the first that has it.
    fn of(game_data: &Path, chain: &[&str], only: Option<&HashSet<char>>) -> Option<Font> {
        let dir = std::fs::read_dir(game_data.join(BUNDLES)).ok()?;
        // (the pictures of all but the Latin letters are in bundles of their own, 60 MB of them unpacked)
        let of_fonts = |n: &str| n.ends_with(".uab") && n.contains("xgui") && !n.contains("exmat") && (n.contains("font") || chain.len() > 1 && n.contains("atlase"));
        let files: Vec<_> = dir.flatten().map(|e| e.path()).filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(of_fonts)).collect();
        let env = Env::load(&files).ok()?;
        let mut faces: Vec<Option<(HashMap<char, Glyph>, f64)>> = chain.iter().map(|_| None).collect();
        for o in env.objects().filter(|&o| env.class_id(o) == CLASS_MONOBEHAVIOUR) {
            let Ok(f) = env.read(o) else { continue };
            let Some(i) = f.get("m_Name").as_str().and_then(|n| chain.iter().position(|c| *c == n)).filter(|&i| faces[i].is_none()) else { continue };
            faces[i] = face(&env, o, &f, only);
            if faces.iter().all(Option::is_some) {
                break;
            }
        }
        // (a name with a letter that none of those read has can't be written, any other can)
        let gap = faces.iter().flatten().next()?.1;
        let mut glyphs = HashMap::new();
        for (face, _) in faces.into_iter().flatten() {
            for (c, g) in face {
                glyphs.entry(c).or_insert(g);
            }
        }
        (glyphs.len() > if only.is_some() { 0 } else { 50 }).then_some(Font { glyphs, gap })
    }

    /// A line of text at this size (px), with as much room around it (px) as a prompt has free. None when the font has
    /// not all of its letters.
    pub fn line(&self, text: &str, px: f64, room: (usize, usize)) -> Option<Line> {
        self.lines(&[text], px, room)
    }

    /// The same of a text the game breaks into these lines, one under the other as it writes them.
    pub fn lines(&self, texts: &[&str], px: f64, room: (usize, usize)) -> Option<Line> {
        let of: Vec<Vec<&Glyph>> = texts.iter().map(|t| self.letters(t)).collect::<Option<_>>()?;
        let across = of.iter().map(|l| across(l, px)).fold(0.0, f64::max);
        // (as high as Latin letters stand, or higher: a Thai vowel's tone over it, a Vietnamese capital's accents)
        let up = of.first()?.iter().map(|g| g.top * px / g.point).fold(0.80 * px, f64::max).ceil() as usize;
        let down = of.last()?.iter().map(|g| (g.size.1 - g.top) * px / g.point).fold(0.26 * px, f64::max).ceil() as usize;
        // how far each line stands under the first
        let under: Vec<f64> = std::iter::once(0.0).chain(of.windows(2).scan(0.0, |y, two| {
            *y += (reach(&two[0]).1 + reach(&two[1]).0 + self.gap) * px;
            Some(*y)
        })).collect();
        let (w, h) = (across.ceil() as usize + 2 * room.0, up + under.last()?.ceil() as usize + down + 2 * room.1);
        let mut lit = vec![0f32; w * h];
        for (y, g, pen) in of.iter().zip(&under).flat_map(|(l, y)| l.iter().scan(room.0 as f64, move |pen, g| {
            let at = *pen;
            *pen += (g.on / g.point - g.closer) * px;
            Some((*y, *g, at))
        })) {
            let k = px / g.point;
            let (x0, y0) = (pen + g.left * k, (room.1 + up) as f64 + y - g.top * k);
            let (gw, gh) = (g.size.0 * k, g.size.1 * k);
            for y in (y0 - 1.0).floor().max(0.0) as usize..((y0 + gh + 1.0).ceil() as usize).min(h) {
                for x in (x0 - 1.0).floor().max(0.0) as usize..((x0 + gw + 1.0).ceil() as usize).min(w) {
                    let (u, v) = ((x as f64 + 0.5 - x0) / k, (y as f64 + 0.5 - y0) / k);
                    if u < -g.pad || v < -g.pad || u > g.size.0 + g.pad || v > g.size.1 + g.pad {
                        continue;
                    }
                    // (an edge is as soft as one pixel of the screen)
                    let on = (0.5 + g.inside(g.at.0 + u, g.at.1 + g.size.1 - v) * g.pad * k).clamp(0.0, 1.0) as f32;
                    let o = &mut lit[y * w + x];
                    *o = o.max(on);
                }
            }
        }
        Some(Line { w, h, lit })
    }

    /// A text's letters. None when the font has not all of them.
    fn letters(&self, text: &str) -> Option<Vec<&Glyph>> {
        text.chars().map(|c| self.glyphs.get(&c).or_else(|| self.glyphs.get(&match c { '’' => '\'', '·' => '・', '\u{a0}' => ' ', c => c }))).collect()
    }

    /// How wide a line of text is at this size (px). None when the font has not all of its letters.
    pub fn wide(&self, text: &str, px: f64) -> Option<f64> {
        Some(across(&self.letters(text)?, px))
    }

    /// How the game writes a text into a box this wide and high (px) when it may make it smaller, from `px` down to
    /// `least`: its size and its lines. The largest at which it fits: on one line, or broken after a space or a hyphen
    /// (between any two signs in Chinese and Japanese) where two lines are low enough. What doesn't fit at the least
    /// either, the game ends with dots: then its first line. None when the font has not all of its letters.
    pub fn fitted(&self, text: &str, (px, least): (f64, f64), (w, h): (f64, f64)) -> Option<(f64, Vec<String>)> {
        if self.wide(text, px)? <= w {
            return Some((px, vec![text.to_string()]));
        }
        // (the game tries sizes 0.05 of its units apart, 0.02 of a 1080p pixel)
        let sizes = (0i32..).map(|i| px - 0.02 * f64::from(i)).take_while(|s| *s >= least);
        for size in sizes {
            let Some(lines) = self.broken(text, size, w) else { continue };
            let of: Vec<(f64, f64)> = lines.iter().filter_map(|l| self.letters(l)).map(|l| reach(&l)).collect();
            let high: f64 = of.iter().map(|r| r.0 + r.1).sum::<f64>() + self.gap * (of.len() as f64 - 1.0);
            if high * size <= h {
                return Some((size, lines));
            }
        }
        let first = self.broken(text, least, w).and_then(|l| l.into_iter().next()).unwrap_or_else(|| {
            let mut end = 0.0;
            text.chars().take_while(|c| { end += self.wide(&c.to_string(), least).unwrap_or(0.0); end <= w }).collect()
        });
        Some((least, vec![first]))
    }

    /// A text's lines at this size in a box this wide. None when one of its words alone is wider.
    fn broken(&self, text: &str, px: f64, w: f64) -> Option<Vec<String>> {
        let each: Vec<(char, f64, f64)> = text.chars().zip(self.letters(text)?).map(|(c, g)| (c, g.on * px / g.point, g.closer * px)).collect();
        let (mut lines, mut from, mut can, mut pen, mut i) = (vec![], 0, None, 0.0, 0);
        while i < each.len() {
            let (c, on, closer) = each[i];
            if c != ' ' && pen + on > w {
                let at = can.take()?;
                lines.push(each[from..at].iter().map(|e| e.0).collect::<String>().trim_end().to_string());
                (from, i, pen) = (at, at, 0.0);
                continue;
            }
            (pen, i) = (pen + on - closer, i + 1);
            if matches!(c, ' ' | '-') || ('\u{2e80}'..='\u{9fff}').contains(&c) {
                can = Some(i);
            }
        }
        lines.push(each[from..].iter().map(|e| e.0).collect());
        Some(lines)
    }

    /// Forgets all letters but these.
    pub fn keep(&mut self, letters: &HashSet<char>) {
        self.glyphs.retain(|c, _| letters.contains(c));
        self.glyphs.shrink_to_fit();
    }

    /// How long a line of the loot list is, in parts of its letters' size. None when the font has not all of its letters.
    pub fn long(&self, text: &str) -> Option<f64> {
        let of: Vec<&Glyph> = text.chars().map(|c| self.glyphs.get(&c)).collect::<Option<_>>()?;
        let last = of.last()?.closer;
        Some(of.iter().map(|g| g.on / g.point - g.closer).sum::<f64>() + last)
    }

    /// Writes a line of the loot list as the game does, its letters `size` units large, from `pen` on (units from the
    /// picture's left), the middle of its capitals at the height `mid`: each letter's piece of the font's picture laid over
    /// the letter's own box, and beside it again for the shadow. (Measured on the recorded rows, 25 Dec 2026: with the
    /// letters where their boxes are and not their pieces, a row fits its own name three times as well.)
    pub fn write(&self, to: &mut Written, at: &Piece, text: &str, size: f64, mut pen: f64, mid: f64) {
        let of: Vec<&Glyph> = text.chars().filter_map(|c| self.glyphs.get(&c)).collect();
        let line = mid + of.iter().map(|g| g.cap / g.point).fold(0.0, f64::max) / 2.0 * size;
        let (h, w) = (to.h, to.ink.len() / to.h.max(1));
        for g in of {
            let e = size / g.point * at.k;
            let on = (g.on / g.point - g.closer) * size;
            if g.whole.0 <= 0.0 {
                pen += on;
                continue;
            }
            // the letter's box in pixels, with the margin the font's picture has around each letter; and how far on in that
            // picture a pixel is
            let (left, top) = (pen * at.k + (g.left - g.pad) * e - at.x, line * at.k - (g.top + g.pad) * e - at.y);
            let (wide, high) = ((g.size.0 + 2.0 * g.pad) * e, (g.size.1 + 2.0 * g.pad) * e);
            let step = ((g.whole.0 + 2.0 * g.pad) / wide, (g.whole.1 + 2.0 * g.pad) / high);
            let within = |from: f64, long: f64, most: usize| (from - 0.5).ceil().max(0.0) as usize..((from + long - 0.5).ceil().max(0.0) as usize).min(most);
            // (between which two pixels of the letter's piece a point is, and how far from the first)
            let tap = |p: f64, most: usize| {
                let p = (p - 0.5).clamp(0.0, most as f64 - 1.001);
                (p as usize, p.fract() as f32)
            };
            let down: Vec<[(usize, f32); 2]> = within(top, high, h).map(|y| g.at.1 + g.whole.1 + g.pad - (y as f64 + 0.5 - top) * step.1).map(|v| [tap(v, g.h), tap(v + SHADOW.1, g.h)]).collect();
            let first = within(top, high, h).start;
            let gain = (2.0 * (g.pad + 1.0) * e / at.soft) as f32;
            for x in within(left, wide, w) {
                let u = g.at.0 - g.pad + (x as f64 + 0.5 - left) * step.0;
                for (n, (i, f), out) in [(0, tap(u, g.w), &mut to.ink), (1, tap(u - SHADOW.0, g.w), &mut to.shade)] {
                    for (o, v) in out[x * h + first..(x + 1) * h].iter_mut().zip(&down) {
                        let (j, t) = v[n];
                        let (low, high) = (&g.near[j * g.w + i..][..2], &g.near[(j + 1) * g.w + i..][..2]);
                        let across = |p: &[u8]| f32::from(p[0]) * (1.0 - f) + f32::from(p[1]) * f;
                        let near = across(low) * (1.0 - t) + across(high) * t;
                        *o = (*o).max((127.5 + (near - 127.5) * gain).clamp(0.0, 255.0) as i16);
                    }
                }
            }
            pen += on;
        }
    }
}

impl Written {
    pub fn new(w: usize, h: usize) -> Written {
        Written { h, ink: vec![0; w * h], shade: vec![0; w * h] }
    }

    /// Once all is written: the letters lie over the shadow.
    pub fn done(&mut self) {
        self.shade.iter_mut().zip(&self.ink).for_each(|(s, i)| *s = (i32::from(*s) * (255 - i32::from(*i)) / 255) as i16);
    }
}

/// A picture in gray, with what is needed to ask quickly how bright and how varied any box of it is.
pub struct Gray {
    pub w: usize,
    pub h: usize,
    pub lit: Vec<f32>,
    sum: Vec<f64>,
    squares: Vec<f64>,
}

impl Gray {
    /// A picture (BGR), made `by` times its size (at most 1: averaged down).
    pub fn of(m: &Mat, by: f64) -> Gray {
        let (w, h) = (((m.w as f64 * by).round() as usize).max(1), ((m.h as f64 * by).round() as usize).max(1));
        // how much of each pixel of the picture lies in each of the smaller
        let parts = |from: usize, to: usize| -> Vec<Vec<(usize, f32)>> {
            let k = from as f64 / to as f64;
            (0..to).map(|i| {
                let (a, b) = (i as f64 * k, (i + 1) as f64 * k);
                (a as usize..(b.ceil() as usize).min(from)).map(|j| (j, (((j + 1) as f64).min(b) - (j as f64).max(a)) as f32 / k as f32)).filter(|p| p.1 > 0.0).collect()
            }).collect()
        };
        let (xs, ys) = (parts(m.w, w), parts(m.h, h));
        // (the darkest of the three colours: white letters are bright in each, and coloured ground is not)
        let least = |i: usize| f32::from(m.data[i * m.c].min(m.data[i * m.c + 1]).min(m.data[i * m.c + 2]));
        let mut lit = vec![0f32; w * h];
        let mut row = vec![0f32; w];
        for (y, py) in ys.iter().enumerate() {
            for &(j, sy) in py {
                for (r, px) in row.iter_mut().zip(&xs) {
                    *r = px.iter().map(|&(i, sx)| least(j * m.w + i) * sx).sum();
                }
                lit[y * w..(y + 1) * w].iter_mut().zip(&row).for_each(|(o, r)| *o += r * sy);
            }
        }
        Gray::new(w, h, lit)
    }

    pub fn new(w: usize, h: usize, lit: Vec<f32>) -> Gray {
        let (mut sum, mut squares) = (vec![0f64; (w + 1) * (h + 1)], vec![0f64; (w + 1) * (h + 1)]);
        for y in 0..h {
            let (mut s, mut q) = (0.0, 0.0);
            for x in 0..w {
                let v = f64::from(lit[y * w + x]);
                (s, q) = (s + v, q + v * v);
                sum[(y + 1) * (w + 1) + x + 1] = sum[y * (w + 1) + x + 1] + s;
                squares[(y + 1) * (w + 1) + x + 1] = squares[y * (w + 1) + x + 1] + q;
            }
        }
        Gray { w, h, lit, sum, squares }
    }

    fn boxed(&self, of: &[f64], x: usize, y: usize, w: usize, h: usize) -> f64 {
        let s = self.w + 1;
        of[(y + h) * s + x + w] - of[y * s + x + w] - of[(y + h) * s + x] + of[y * s + x]
    }

    /// Everywhere a line stands in the picture with its left edge in `across`: how alike (up to 1) and where (its
    /// corner), the best first, none within half its height of a better one.
    ///
    /// Of a line longer than the picture has room for, its beginning is looked for.
    pub fn find(&self, line: &Line, across: std::ops::Range<usize>, least: f64) -> Vec<(f64, usize, usize)> {
        let room = self.w.saturating_sub(across.end);
        if line.w > room && room >= 100 {
            let begun = Line { w: room, h: line.h, lit: line.lit.chunks_exact(line.w).flat_map(|r| &r[..room]).copied().collect() };
            return self.find(&begun, across, least);
        }
        if line.w > self.w || line.h > self.h {
            return vec![];
        }
        let n = (line.w * line.h) as f64;
        let mean = line.lit.iter().sum::<f32>() / n as f32;
        let level: Vec<f32> = line.lit.iter().map(|v| v - mean).collect();
        let own = level.iter().map(|v| f64::from(v * v)).sum::<f64>().sqrt();
        let mut all = vec![];
        for y in 0..=self.h - line.h {
            for x in across.start..across.end.min(self.w - line.w + 1) {
                let (s, q) = (self.boxed(&self.sum, x, y, line.w, line.h), self.boxed(&self.squares, x, y, line.w, line.h));
                let varied = (q - s * s / n).max(0.0).sqrt();
                // (a prompt's white on dark: far more varied than ground)
                if varied < 18.0 * n.sqrt() {
                    continue;
                }
                let mut dot = 0f32;
                for r in 0..line.h {
                    let (a, b) = (&self.lit[(y + r) * self.w + x..][..line.w], &level[r * line.w..][..line.w]);
                    dot += a.chunks_exact(8).zip(b.chunks_exact(8)).fold([0f32; 8], |mut t, (a, b)| { (0..8).for_each(|i| t[i] += a[i] * b[i]); t }).iter().sum::<f32>()
                        + a.chunks_exact(8).remainder().iter().zip(b.chunks_exact(8).remainder()).map(|(a, b)| a * b).sum::<f32>();
                }
                let alike = f64::from(dot) / (varied * own);
                if alike >= least {
                    all.push((alike, x, y));
                }
            }
        }
        all.sort_by(|a, b| b.0.total_cmp(&a.0));
        let mut kept: Vec<(f64, usize, usize)> = vec![];
        for a in all {
            if kept.iter().all(|k| k.2.abs_diff(a.2) * 2 > line.h) {
                kept.push(a);
            }
        }
        kept
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A font made up for the tests (nothing of the game's): letters of straight strokes, kept as the game keeps its own,
    /// for the lines of the loot list.
    pub fn made() -> Font {
        const STROKES: &str = "a 3,2 20,2 20,27 3,27/20,15 3,15 3,2;b 3,0 3,41/3,27 20,27 20,2 3,2;c 20,27 3,27 3,2 20,2;d 20,0 20,41/20,27 3,27 3,2 20,2;\
            e 20,2 3,2 3,27 20,27 20,15 3,15;h 3,0 3,41/3,27 20,27 20,0;i 3,0 3,27/3,37 3,39;l 3,0 3,41;m 3,0 3,27 33,27 33,0/18,27 18,0;n 3,0 3,27 20,27 20,0;\
            o 3,2 3,27 20,27 20,2 3,2;r 3,0 3,27 15,27;s 20,27 3,27 3,15 20,15 20,2 3,2;t 8,0 8,38/1,27 16,27;u 3,27 3,2 20,2/20,27 20,0;v 2,27 11,2 20,27;\
            x 2,1 23,28/2,28 23,1;C 27,38 3,38 3,3 27,3;V 2,40 16,2 30,40;R 3,0 3,38 25,38 25,20 3,20/12,20 26,1;0 3,2 3,38 22,38 22,2 3,2;1 3,33 11,39 11,0;\
            2 3,38 22,38 22,20 3,20 3,2 22,2;3 3,38 22,38 22,2 3,2/6,20 22,20;4 18,0 18,39 2,12 25,12;\
            5 22,38 3,38 3,20 22,20 22,2 3,2;6 22,38 3,38 3,2 22,2 22,20 3,20;7 3,38 22,38 10,0;8 3,2 3,38 22,38 22,2 3,2/3,20 22,20;9 22,20 3,20 3,38 22,38 22,2 3,2;- 3,15 14,15";
        let (pad, point, room) = (2.0, 59.0, 4.0);
        let mut glyphs: HashMap<char, Glyph> = STROKES.split(';').map(|l| {
            let (letter, strokes) = l.trim().split_once(' ').unwrap();
            let lines: Vec<Vec<(f64, f64)>> = strokes.split('/').map(|s| s.split(' ').map(|p| p.split_once(',').map(|(x, y)| (x.parse().unwrap(), y.parse().unwrap())).unwrap()).collect()).collect();
            let most = |of: fn(&(f64, f64)) -> f64| lines.iter().flatten().map(of).fold(0.0, f64::max) + 3.0;
            // (a letter begins 3 before its strokes' middle line, and its box is a part of a pixel less than its whole ones)
            let (size, whole) = ((most(|p| p.0) + 0.6, most(|p| p.1) + 2.6), (most(|p| p.0) + 1.0, most(|p| p.1) + 3.0));
            let (w, h) = ((whole.0 + 2.0 * room) as usize, (whole.1 + 2.0 * room) as usize);
            let far = |x: f64, y: f64, a: (f64, f64), b: (f64, f64)| {
                let (dx, dy) = (b.0 - a.0, b.1 - a.1);
                let t = (((x - a.0) * dx + (y - a.1) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
                (x - a.0 - t * dx).hypot(y - a.1 - t * dy)
            };
            let near = (0..h).flat_map(|y| (0..w).map(move |x| (x as f64 + 0.5 - room, y as f64 + 0.5 - room - 3.0))).map(|(x, y)| {
                let d = lines.iter().flat_map(|l| l.windows(2)).map(|s| far(x, y, s[0], s[1])).fold(f64::MAX, f64::min);
                (127.5 + (3.0 - d) / (pad + 1.0) * 127.5).clamp(0.0, 255.0) as u8
            }).collect();
            let on = most(|p| p.0) + 3.0;
            (letter.chars().next().unwrap(), Glyph { near, w, h, at: (room, room), pad, point, left: 1.0, top: size.1 - 3.0, size, on, whole, cap: 41.0, closer: 0.024, high: (1.0, 0.428) })
        }).collect();
        glyphs.insert(' ', Glyph { near: vec![0; 4], w: 2, h: 2, at: (0.0, 0.0), pad, point: 43.0, left: 0.0, top: 0.0, size: (0.0, 0.0), on: 19.0, whole: (0.0, 0.0), cap: 30.0, closer: 0.024, high: (1.0, 0.428) });
        Font { glyphs, gap: 0.0 }
    }

    #[test]
    fn a_line_of_the_loot_list_is_written_where_the_game_has_it() {
        let font = made();
        assert!(font.long("Qxx").is_none(), "a letter the font hasn't");
        // the gap after a line's last letter is not counted
        let (one, two) = (font.long("x").unwrap(), font.long("xx").unwrap());
        assert!((two - 2.0 * one + 0.024).abs() < 1e-9 && (one - 29.0 / 59.0).abs() < 1e-9, "{one} {two}");
        // an l 60 units large, one pixel a unit: 5 to 6 wide, as high as its capitals and in their middle; its shadow under it
        let (w, h) = (40, 80);
        let mut to = Written::new(w, h);
        font.write(&mut to, &Piece { k: 1.0, x: 100.0, y: 200.0, soft: 1.0 }, "l", 60.0, 110.0, 240.0);
        let sum = |of: &[i16]| {
            let (mut all, mut x, mut y) = (0.0, 0.0, 0.0);
            for (i, v) in of.iter().enumerate() {
                let v = f64::from(*v) / 255.0;
                (all, x, y) = (all + v, x + v * ((i / h) as f64 + 0.5), y + v * ((i % h) as f64 + 0.5));
            }
            (all, x / all, y / all)
        };
        let (ink, shade) = (sum(&to.ink), sum(&to.shade));
        assert!((ink.0 - 6.1 * 45.0).abs() < 25.0 && (ink.1 - 13.9).abs() < 0.2 && (ink.2 - 40.1).abs() < 0.4, "{ink:?}");
        assert!((shade.1 - ink.1 - 0.4).abs() < 0.1 && (shade.2 - ink.2 - 1.2).abs() < 0.1, "{shade:?}");
        to.done();
        assert!(to.ink.iter().zip(&to.shade).all(|(i, s)| i32::from(*i) + i32::from(*s) <= 256) && to.shade.iter().any(|s| *s > 60));
    }

    /// A name too wide for its box is written smaller, or on two lines where these fit larger (the game's "Pearl-Strung
    /// Blossom", 215 px in a box of 198, was never found: 26 Dec 2026). Looked for in its full size it isn't there.
    #[test]
    fn a_name_too_wide_for_its_box_is_written_as_the_game_fits_it() {
        let font = made();
        let name = "dream bloom";
        let whole = font.wide(name, 20.8).unwrap();
        let fit = |text: &str, share: f64| font.fitted(text, (20.8, 16.0), (whole * share, 48.0)).unwrap();
        assert_eq!(fit(name, 1.001), (20.8, vec![name.to_string()]));
        let (size, lines) = fit(name, 0.9);
        assert!((size - 18.72).abs() < 0.03 && lines == [name], "{size} {lines:?}");
        // two lines fit the box from 16.8 px on
        let (size, lines) = fit(name, 0.7);
        assert!((size - 16.8).abs() < 0.03 && lines == ["dream", "bloom"], "{size} {lines:?}");
        assert_eq!(fit("dream-bloom", 0.7).1, ["dream-", "bloom"]);
        // one long word is made smaller only, and ends in dots where that isn't enough
        assert!((fit("dreambloom", 0.8).0 - 18.28).abs() < 0.05 && fit("dreambloom", 0.8).1 == ["dreambloom"]);
        let cut = fit("dreambloom", 0.4);
        assert!(cut.0 == 16.0 && cut.1.len() == 1 && "dreambloom".starts_with(&cut.1[0]) && cut.1[0].len() >= 4, "{cut:?}");
        assert!(font.fitted("Qxx", (20.8, 16.0), (100.0, 48.0)).is_none(), "a letter the font hasn't");

        let draw = |(size, lines): &(f64, Vec<String>), room| font.lines(&lines.iter().map(String::as_str).collect::<Vec<_>>(), *size, room).unwrap();
        for share in [0.9, 0.7] {
            let l = draw(&fit(name, share), (45, 20));
            let shown = Gray::new(l.w, l.h, l.lit.iter().map(|v| 20.0 + v * 220.0).collect());
            let best = |l: &Line| shown.find(l, 0..80, 0.0).first().map_or(0.0, |f| f.0);
            assert!(best(&draw(&fit(name, share), (5, 3))) > 0.95, "{share}");
            assert!(best(&font.line(name, 20.8, (5, 3)).unwrap()) < 0.8, "{share}");
        }
    }

    /// By hand: a picture of play (`OW_PIC`, 16:9) with a prompt naming `OW_NAME`: how alike it is to the game's font at
    /// each size, and to every other name the game's chests and gatherables have (`OW_NAMES`, one a line).
    #[test]
    #[ignore]
    fn a_prompt_against_every_name() {
        let pm = alogs_gamedata::gamedata::find_game_data(Some(&crate::follow::player_log())).unwrap();
        let t = std::time::Instant::now();
        let font = Font::load(&crate::scenes::Bundles::game_data(&pm).unwrap(), "en", None).expect("the font");
        println!("the font: {} letters in {:.0} ms", font.glyphs.len(), t.elapsed().as_secs_f64() * 1e3);
        let (name, names) = (std::env::var("OW_NAME").unwrap(), std::fs::read_to_string(std::env::var("OW_NAMES").unwrap()).unwrap());
        let whole = image::open(std::env::var("OW_PIC").unwrap()).unwrap().to_rgb8();
        for w in [3840u32, 2560, 1920] {
            let pic = image::imageops::resize(&whole, w, w * 9 / 16, image::imageops::FilterType::CatmullRom);
            let (x, y, pw, ph) = crate::prompt::part((w as i32, (w * 9 / 16) as i32), f64::from(w) / 1920.0);
            let m = Mat { w: pw as usize, h: ph as usize, c: 3, data: (0..ph).flat_map(|r| (0..pw).map(move |c| (r, c))).flat_map(|(r, c)| { let q = pic.get_pixel((x + c) as u32, (y + r) as u32).0; [q[2], q[1], q[0]] }).collect() };
            let gray = Gray::of(&m, 1920.0 / f64::from(w));
            let best = |text: &str, px: f64| font.line(text, px, (5, 3)).map(|l| gray.find(&l, 0..gray.w, 0.0).first().copied().unwrap_or((0.0, 0, 0)));
            let sizes: Vec<(f64, (f64, usize, usize))> = (0..29).map(|i| 17.0 + f64::from(i) * 0.25).filter_map(|px| Some((px, best(&name, px)?))).collect();
            let top = sizes.iter().max_by(|a, b| a.1.0.total_cmp(&b.1.0)).unwrap();
            println!("at {w}: {name} at its best {:.3} at size {} at ({}, {}) of {} x {}; {}", top.1.0, top.0, top.1.1, top.1.2, gray.w, gray.h, sizes.iter().map(|s| format!("{}:{:.2}", s.0, s.1.0)).collect::<Vec<_>>().join(" "));
            let t = std::time::Instant::now();
            let mut others: Vec<(f64, &str)> = names.lines().filter(|n| *n != name && !n.is_empty()).filter_map(|n| Some((best(n, top.0)?.0, n))).collect();
            let took = t.elapsed().as_secs_f64() * 1e3 / others.len().max(1) as f64;
            others.sort_by(|a, b| b.0.total_cmp(&a.0));
            println!("   the likest of {} other names: {}; {took:.1} ms a name", others.len(), others.iter().take(6).map(|o| format!("{} {:.2}", o.1, o.0)).collect::<Vec<_>>().join(", "));
        }
    }
}
