//! Words on the game's screen, told by their looks: a name the game may be showing is drawn as the game draws it, with
//! the game's own font, and looked for in the picture. (The owner's idea, 22 Dec 2026, when Windows' text reader made
//! "a Coral Branch" of a prompt's little picture and its name, and "Coral Br" of it on a smaller screen.) A reader has
//! to say which of all words it sees; here only the few names of what lies around the player are asked for, so one is
//! there or it is not.
//!
//! The font is read out of the player's installed game with aLogs' bundle reader (nothing of it is in this repository):
//! TextMeshPro's, a picture of every letter that holds how far each point is from the letter's edge, and a table of
//! where each letter is in it and how far apart letters stand.

use alogs_sanctum::cv::Mat;
use alogs_unity::{CLASS_MONOBEHAVIOUR, CLASS_TEXTURE2D, Env};
use std::collections::{HashMap, HashSet};
use std::path::Path;

/// The font the game writes its prompts with in English (Latin letters; 0.9 MB and 0.2 MB of bundles).
const LATIN: &str = "UI_Font_Europe";

/// The fonts the game writes a language with, a letter from the first that has it. Its own font for a European language
/// holds the letters with accents alone, the others are the Latin ones.
fn fonts(code: &str) -> &'static [&'static str] {
    match code {
        "zh_CN" => &["UI_Font_Chinese", "UI_Font_Chinese_Other", LATIN],
        "zh_TW" => &["UI_Font_Traditional_Chinese", "UI_Font_Chinese", "UI_Font_Chinese_Other", LATIN],
        "ja_JP" => &["UI_Font_Japan", "UI_Font_Japan_Other", LATIN],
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
    }
}
const BUNDLES: &str = r"StreamingAssets\cvs\res\uab\win\DefaultPackage";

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
}

pub struct Font {
    glyphs: HashMap<char, Glyph>,
}

/// A line of text as light on nothing (0 to 1).
pub struct Line {
    pub w: usize,
    pub h: usize,
    pub lit: Vec<f32>,
}

/// The letters of one of the game's fonts, each with its own piece of the font's picture.
fn face(env: &Env, o: alogs_unity::Obj, f: &alogs_unity::value::V, only: Option<&HashSet<char>>) -> Option<HashMap<char, Glyph>> {
    let n = |v: &alogs_unity::value::V, k: &str| v.get(k).as_f64();
    let picture = env.deref(o, f.get("m_AtlasTextures").as_list().first()?, CLASS_TEXTURE2D)?;
    let img = env.texture_raw(&env.read(picture).ok()?).ok()?;
    if img.data.len() != img.width * img.height * 4 {
        return None;
    }
    let (pad, point) = (n(f, "m_AtlasPadding")?, n(f.get("m_FaceInfo"), "m_PointSize").filter(|p| *p > 0.0)?);
    let shapes: HashMap<i64, &alogs_unity::value::V> = f.get("m_GlyphTable").as_list().iter().filter_map(|g| Some((g.get("m_Index").as_i64()?, g))).collect();
    Some(f.get("m_CharacterTable").as_list().iter().filter_map(|c| {
        let letter = char::from_u32(c.get("m_Unicode").as_i64()? as u32).filter(|c| only.is_none_or(|o| o.contains(c) || " '・".contains(*c)))?;
        let g = shapes.get(&c.get("m_GlyphIndex").as_i64()?)?;
        let (m, r) = (g.get("m_Metrics"), g.get("m_GlyphRect"));
        let (at, size) = ((n(r, "m_X")?, n(r, "m_Y")?), (n(m, "m_Width")?, n(m, "m_Height")?));
        // its piece, with all around it that a line's soft edges reach
        let room = pad + 2.0;
        let (x0, y0) = ((at.0 - room).max(0.0) as usize, (at.1 - room).max(0.0) as usize);
        let (x1, y1) = (((at.0 + size.0 + room).ceil() as usize).min(img.width), ((at.1 + size.1 + room).ceil() as usize).min(img.height));
        if x1 < x0 + 2 || y1 < y0 + 2 {
            return None;
        }
        let near = (y0..y1).flat_map(|y| (x0..x1).map(move |x| (y * img.width + x) * 4 + 3)).map(|i| img.data[i]).collect();
        Some((letter, Glyph { near, w: x1 - x0, h: y1 - y0, at: (at.0 - x0 as f64, at.1 - y0 as f64), pad, point, left: n(m, "m_HorizontalBearingX")?, top: n(m, "m_HorizontalBearingY")?, size, on: n(m, "m_HorizontalAdvance")? }))
    }).collect())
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
        let chain = fonts(code);
        let dir = std::fs::read_dir(game_data.join(BUNDLES)).ok()?;
        // (the pictures of all but the Latin letters are in bundles of their own, 60 MB of them unpacked)
        let of_fonts = |n: &str| n.ends_with(".uab") && n.contains("xgui") && !n.contains("exmat") && (n.contains("font") || chain.len() > 1 && n.contains("atlase"));
        let files: Vec<_> = dir.flatten().map(|e| e.path()).filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(of_fonts)).collect();
        let env = Env::load(&files).ok()?;
        let mut faces: Vec<Option<HashMap<char, Glyph>>> = chain.iter().map(|_| None).collect();
        for o in env.objects().filter(|&o| env.class_id(o) == CLASS_MONOBEHAVIOUR) {
            let Ok(f) = env.read(o) else { continue };
            let Some(i) = f.get("m_Name").as_str().and_then(|n| chain.iter().position(|c| *c == n)).filter(|&i| faces[i].is_none()) else { continue };
            faces[i] = face(&env, o, &f, only);
        }
        // (without the language's own letters there is nothing to write its names with)
        faces[0].as_ref()?;
        let mut glyphs = HashMap::new();
        for face in faces.into_iter().flatten() {
            for (c, g) in face {
                glyphs.entry(c).or_insert(g);
            }
        }
        (glyphs.len() > if only.is_some() { 0 } else { 50 }).then_some(Font { glyphs })
    }

    /// A line of text at this size (px), with as much room around it (px) as a prompt has free. None when the font has
    /// not all of its letters.
    pub fn line(&self, text: &str, px: f64, room: (usize, usize)) -> Option<Line> {
        let text: Vec<char> = text.chars().map(|c| if self.glyphs.contains_key(&c) { c } else { match c { '’' => '\'', '·' => '・', '\u{a0}' => ' ', c => c } }).collect();
        let of: Vec<&Glyph> = text.iter().map(|c| self.glyphs.get(c)).collect::<Option<_>>()?;
        let across: f64 = of.iter().map(|g| g.on * px / g.point).sum();
        // (as high as Latin letters stand, or higher: a Thai vowel's tone over it, a Vietnamese capital's accents)
        let up = of.iter().map(|g| g.top * px / g.point).fold(0.80 * px, f64::max).ceil() as usize;
        let down = of.iter().map(|g| (g.size.1 - g.top) * px / g.point).fold(0.26 * px, f64::max).ceil() as usize;
        let (w, h) = (across.ceil() as usize + 2 * room.0, up + down + 2 * room.1);
        let mut lit = vec![0f32; w * h];
        let mut pen = room.0 as f64;
        for g in of {
            let k = px / g.point;
            let (x0, y0) = (pen + g.left * k, (room.1 + up) as f64 - g.top * k);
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
            pen += g.on * k;
        }
        Some(Line { w, h, lit })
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
mod tests {
    use super::*;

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
