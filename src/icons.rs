//! The controller buttons' icons, for the shortcut under the map: Steam's own (the player's Steam keeps a set of them for
//! every kind of controller), read out of its folder, never copied into this repository or fetched. Without Steam they
//! are drawn here in the same manner: white, with the button's name on them.

use crate::pads;
use alogs_sanctum::overlay::text;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use tiny_skia::{Color, FillRule, Paint, Path, PathBuilder, Pixmap, PixmapPaint, Rect, Stroke, Transform};

/// Each button's picture in Steam's set (`<name>_md.png`, 128 x 128), white with dark letters.
const STEAM: [(u32, &str); 17] = [(0x100, "xbox_lb"), (0x200, "xbox_rb"), (0x1_0000, "xbox_lt"), (0x2_0000, "xbox_rt"), (0x40, "shared_lstick_click"), (0x80, "shared_rstick_click"),
    (0x400, "xbox_button_logo"), (0x20, "xbox_button_select"), (0x10, "xbox_button_start"), (0x1000, "shared_button_a"), (0x2000, "shared_button_b"), (0x4000, "shared_button_x"),
    (0x8000, "shared_button_y"), (0x1, "shared_dpad_up"), (0x2, "shared_dpad_down"), (0x4, "shared_dpad_left"), (0x8, "shared_dpad_right")];

/// The first of the letters that stand for a button in a line of words (of those Unicode leaves to everybody's own use).
const FIRST: u32 = 0xE000;

/// The letter that stands for a button's icon in a line of words.
pub fn letter(button: u32) -> Option<char> {
    pads::name(button)?;
    char::from_u32(FIRST + button.trailing_zeros())
}

/// The button a letter stands for.
pub fn button(letter: char) -> Option<u32> {
    let bit = (letter as u32).checked_sub(FIRST).filter(|b| *b < 32)?;
    Some(1 << bit).filter(|b| pads::name(*b).is_some())
}

/// A button's icon this many pixels across, with a dark rim `rim` wide that comes on top of that all around.
pub fn icon(button: u32, side: u32, rim: u32) -> Arc<Pixmap> {
    type Kept = HashMap<(u32, u32, u32), Arc<Pixmap>>;
    static KEPT: OnceLock<Mutex<Kept>> = OnceLock::new();
    let mut kept = KEPT.get_or_init(Mutex::default).lock().unwrap();
    kept.entry((button, side, rim)).or_insert_with(|| Arc::new(rimmed(&of_steam(button, side).unwrap_or_else(|| drawn(button, side)), rim))).clone()
}

fn of_steam(button: u32, side: u32) -> Option<Pixmap> {
    static HOME: OnceLock<Option<PathBuf>> = OnceLock::new();
    let home = HOME.get_or_init(steam).as_ref()?;
    let name = STEAM.iter().find(|s| s.0 == button)?.1;
    let whole = image::open(home.join(r"controller_base\images\api\light").join(format!("{name}_md.png"))).ok()?.into_rgba8();
    let small = image::imageops::resize(&whole, side, side, image::imageops::FilterType::Lanczos3);
    let mut out = Pixmap::new(side, side)?;
    for (to, from) in out.pixels_mut().iter_mut().zip(small.pixels()) {
        let [r, g, b, a] = from.0;
        *to = tiny_skia::ColorU8::from_rgba(r, g, b, a).premultiply();
    }
    Some(out)
}

/// Where Steam is installed, as it tells Windows.
#[cfg(windows)]
fn steam() -> Option<PathBuf> {
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_SZ, RegGetValueW};
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let mut path = [0u16; 1024];
    let mut bytes = std::mem::size_of_val(&path) as u32;
    let went = unsafe { RegGetValueW(HKEY_CURRENT_USER, wide(r"Software\Valve\Steam").as_ptr(), wide("SteamPath").as_ptr(), RRF_RT_REG_SZ, std::ptr::null_mut(), path.as_mut_ptr().cast(), &mut bytes) };
    let written = path.iter().position(|c| *c == 0).unwrap_or(0);
    (went == 0 && written > 0).then(|| PathBuf::from(String::from_utf16_lossy(&path[..written])))
}

#[cfg(not(windows))]
fn steam() -> Option<PathBuf> {
    None
}

fn paint(c: Color) -> Paint<'static> {
    let mut p = Paint { anti_alias: true, ..Paint::default() };
    p.set_color(c);
    p
}

/// A button's icon without Steam: a circle for the round ones, else a plate, with its name; the Xbox button's X is two
/// curves.
fn drawn(button: u32, side: u32) -> Pixmap {
    let mut out = Pixmap::new(side.max(1), side.max(1)).unwrap();
    let s = side as f32;
    let (white, dark) = (paint(Color::WHITE), paint(Color::from_rgba8(16, 14, 20, 255)));
    let round = [0x1000, 0x2000, 0x4000, 0x8000, pads::XBOX].contains(&button);
    let body = if round { PathBuilder::from_circle(s / 2.0, s / 2.0, s * 0.46) } else { plate(s) };
    if let Some(body) = body {
        out.fill_path(&body, &white, FillRule::Winding, Transform::identity(), None);
    }
    if button == pads::XBOX {
        let mut x = PathBuilder::new();
        for way in [1.0, -1.0] {
            let at = |across: f32| s / 2.0 + way * across * s;
            x.move_to(at(-0.27), s * 0.17);
            x.quad_to(at(0.1), s * 0.36, at(0.3), s * 0.8);
        }
        if let Some(x) = x.finish() {
            out.stroke_path(&x, &dark, &Stroke { width: s * 0.11, ..Stroke::default() }, Transform::identity(), None);
        }
        return out;
    }
    let name = pads::name(button).unwrap_or_default().trim_start_matches("D-pad ");
    let mut size = f64::from(s) * 0.62;
    let (wide, _) = text::measure(name, size);
    size *= (f64::from(s) * 0.8 / wide.max(1.0)).min(1.0);
    if let Some((path, _, high)) = text::label_path(name, size, false) {
        out.fill_path(&path, &dark, FillRule::Winding, Transform::from_translate(s / 2.0, (s - high as f32) / 2.0), None);
    }
    out
}

/// A plate with round corners, as wide as the icon and two thirds as high.
fn plate(s: f32) -> Option<Path> {
    let r = Rect::from_xywh(0.0, s * 0.17, s, s * 0.66)?;
    let c = s * 0.2;
    let mut p = PathBuilder::new();
    p.move_to(r.left() + c, r.top());
    p.line_to(r.right() - c, r.top());
    p.quad_to(r.right(), r.top(), r.right(), r.top() + c);
    p.line_to(r.right(), r.bottom() - c);
    p.quad_to(r.right(), r.bottom(), r.right() - c, r.bottom());
    p.line_to(r.left() + c, r.bottom());
    p.quad_to(r.left(), r.bottom(), r.left(), r.bottom() - c);
    p.line_to(r.left(), r.top() + c);
    p.quad_to(r.left(), r.top(), r.left() + c, r.top());
    p.close();
    p.finish()
}

/// With a dark rim all around, as the words have, so that it reads on any ground.
fn rimmed(icon: &Pixmap, rim: u32) -> Pixmap {
    let (w, h, r) = (icon.width() as i32, icon.height() as i32, rim as i32);
    let mut out = Pixmap::new((w + 2 * r) as u32, (h + 2 * r) as u32).unwrap();
    let wide = out.width() as i32;
    for (i, to) in out.pixels_mut().iter_mut().enumerate() {
        let (x, y) = (i as i32 % wide - r, i as i32 / wide - r);
        let near = (-r..=r).flat_map(|dy| (-r..=r).map(move |dx| (dx, dy))).filter(|(dx, dy)| dx * dx + dy * dy <= r * r);
        let most = near.map(|(dx, dy)| (x + dx, y + dy)).filter(|(x, y)| (0..w).contains(x) && (0..h).contains(y)).map(|(x, y)| icon.pixels()[(y * w + x) as usize].alpha()).max().unwrap_or(0);
        *to = tiny_skia::ColorU8::from_rgba(16, 14, 20, (u32::from(most) * 220 / 255) as u8).premultiply();
    }
    out.draw_pixmap(r, r, icon.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_button_has_a_letter_and_an_icon() {
        for (b, name) in pads::NAMES {
            assert_eq!(letter(b).and_then(button), Some(b), "{name}");
            assert!(STEAM.iter().any(|s| s.0 == b), "{name} in Steam's set");
            let own = drawn(b, 24);
            let lit = own.pixels().iter().filter(|p| p.alpha() > 200 && p.red() > 200).count();
            let dark = own.pixels().iter().filter(|p| p.alpha() > 200 && p.red() < 90).count();
            assert!(lit > 100 && dark > 8, "{name}: {lit} white, {dark} dark");
            let with = rimmed(&own, 2);
            assert_eq!((with.width(), with.height()), (28, 28));
            assert_eq!(with.pixel(27, 0).unwrap().alpha(), 0, "{name}: nothing in the corner");
        }
        assert!(letter(0).is_none() && letter(3).is_none());
        assert!(button('L').is_none() && button('\u{E00B}').is_none() && button('\u{F8FF}').is_none());
    }

    /// By hand: every button's icon at a hint's size and larger, Steam's above our own (`OW_OUT`: a file).
    #[test]
    #[ignore]
    fn all_the_icons() {
        let mut sheet = Pixmap::new(17 * 60, 240).unwrap();
        sheet.fill(Color::from_rgba8(120, 150, 110, 255));
        for (i, (b, name)) in pads::NAMES.into_iter().enumerate() {
            for (row, side) in [20u32, 48].into_iter().enumerate() {
                let steams = of_steam(b, side);
                println!("{name} {side}: {}", if steams.is_some() { "Steam's" } else { "not in Steam" });
                for (half, one) in [steams, Some(drawn(b, side))].into_iter().enumerate() {
                    if let Some(one) = one {
                        sheet.draw_pixmap(i as i32 * 60 + 4, (row * 60 + half * 120) as i32 + 4, rimmed(&one, 2).as_ref(), &PixmapPaint::default(), Transform::identity(), None);
                    }
                }
            }
        }
        sheet.save_png(std::env::var("OW_OUT").unwrap()).unwrap();
    }
}
