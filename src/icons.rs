//! The controller buttons' icons, for the shortcut under the map: Steam's own (the player's Steam keeps a set of them for
//! every kind of controller), read out of its folder, never copied into this repository or fetched. Without Steam they
//! are drawn here in the same manner: white, with the button's name on them.

use crate::pads;
use alogs_sanctum::overlay::text;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use tiny_skia::{Color, FillRule, Paint, Path, PathBuilder, Pixmap, PixmapPaint, Rect, Stroke, Transform};

/// A make of controller, whose buttons look its own way.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Make {
    Xbox,
    Ps5,
    Ps4,
    Switch,
}

pub const MAKES: [(Make, &str); 4] = [(Make::Xbox, "xbox"), (Make::Ps5, "ps5"), (Make::Ps4, "ps4"), (Make::Switch, "switch")];

/// The one whose icons are shown now (its place in MAKES).
static SHOWN: AtomicU8 = AtomicU8::new(0);

impl Make {
    pub fn word(self) -> &'static str {
        MAKES.iter().find(|m| m.0 == self).map_or("xbox", |m| m.1)
    }

    /// As the settings have it: the player's choice, or (`auto`) the make of the controller that is plugged in.
    pub fn chosen(setting: &str, found: Make) -> Make {
        MAKES.iter().find(|m| m.1 == setting).map_or(found, |m| m.0)
    }

    pub fn show(self) {
        SHOWN.store(MAKES.iter().position(|m| m.0 == self).unwrap_or(0) as u8, Ordering::Relaxed);
    }

    pub fn shown() -> Make {
        MAKES[usize::from(SHOWN.load(Ordering::Relaxed)) % MAKES.len()].0
    }

    /// A button's picture in Steam's set (`<name>_md.png`, 128 x 128, white with dark letters) and what it is called on
    /// this make. The buttons are XInput's, by where they are: its A is the lower one, a Switch controller's B.
    fn button(self, button: u32) -> Option<(&'static str, &'static str)> {
        let at = BUTTONS.iter().position(|b| *b == button)?;
        Some(match self {
            Make::Xbox => XBOX[at],
            Make::Switch => SWITCH[at],
            Make::Ps5 => PS5[at],
            Make::Ps4 => match PS5[at] {
                ("ps5_l1", n) => ("ps4_l1", n),
                ("ps5_r1", n) => ("ps4_r1", n),
                ("ps5_l2", n) => ("ps4_l2", n),
                ("ps5_r2", n) => ("ps4_r2", n),
                ("ps5_button_create", _) => ("ps4_button_share", "Share"),
                ("ps5_button_options", n) => ("ps4_button_options", n),
                same => same,
            },
        })
    }
}

/// What a button is called on the make shown.
pub fn name(button: u32) -> &'static str {
    Make::shown().button(button).map_or("", |b| b.1)
}

const BUTTONS: [u32; 17] = [0x100, 0x200, 0x1_0000, 0x2_0000, 0x40, 0x80, 0x400, 0x20, 0x10, 0x1000, 0x2000, 0x4000, 0x8000, 0x1, 0x2, 0x4, 0x8];
type Set = [(&'static str, &'static str); 17];
const XBOX: Set = [("xbox_lb", "LB"), ("xbox_rb", "RB"), ("xbox_lt", "LT"), ("xbox_rt", "RT"), ("shared_lstick_click", "LS"), ("shared_rstick_click", "RS"),
    ("xbox_button_logo", "Xbox"), ("xbox_button_select", "View"), ("xbox_button_start", "Menu"), ("shared_button_a", "A"), ("shared_button_b", "B"), ("shared_button_x", "X"),
    ("shared_button_y", "Y"), ("shared_dpad_up", "D-pad up"), ("shared_dpad_down", "D-pad down"), ("shared_dpad_left", "D-pad left"), ("shared_dpad_right", "D-pad right")];
const PS5: Set = [("ps5_l1", "L1"), ("ps5_r1", "R1"), ("ps5_l2", "L2"), ("ps5_r2", "R2"), ("shared_lstick_click", "L3"), ("shared_rstick_click", "R3"),
    ("ps4_button_logo", "PS"), ("ps5_button_create", "Create"), ("ps5_button_options", "Options"), ("ps_button_x", "Cross"), ("ps_button_circle", "Circle"), ("ps_button_square", "Square"),
    ("ps_button_triangle", "Triangle"), ("ps_dpad_up", "D-pad up"), ("ps_dpad_down", "D-pad down"), ("ps_dpad_left", "D-pad left"), ("ps_dpad_right", "D-pad right")];
const SWITCH: Set = [("switchpro_l", "L"), ("switchpro_r", "R"), ("switchpro_l2", "ZL"), ("switchpro_r2", "ZR"), ("switchpro_lstick_click", "LS"), ("switchpro_rstick_click", "RS"),
    ("switchpro_button_home", "Home"), ("switchpro_button_minus", "-"), ("switchpro_button_plus", "+"), ("shared_button_b", "B"), ("shared_button_a", "A"), ("shared_button_y", "Y"),
    ("shared_button_x", "X"), ("switchpro_dpad_up", "D-pad up"), ("switchpro_dpad_down", "D-pad down"), ("switchpro_dpad_left", "D-pad left"), ("switchpro_dpad_right", "D-pad right")];

/// Every button's icon for the page, as a mask it fills with its text's colour, and its name: `{bit: [picture, name]}`.
pub fn for_page() -> serde_json::Value {
    BUTTONS.iter().filter_map(|b| {
        let icon = icon(*b, 48, 0);
        let mut mask = Pixmap::new(48, 48)?;
        for (to, from) in mask.pixels_mut().iter_mut().zip(icon.pixels()) {
            // (how white it is there, its letters left open)
            let a = from.red();
            *to = tiny_skia::ColorU8::from_rgba(255, 255, 255, a).premultiply();
        }
        Some((b.to_string(), serde_json::json!([crate::preview::url("png", &mask.encode_png().ok()?), name(*b)])))
    }).collect::<serde_json::Map<_, _>>().into()
}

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
    type Kept = HashMap<(Make, u32, u32, u32), Arc<Pixmap>>;
    static KEPT: OnceLock<Mutex<Kept>> = OnceLock::new();
    let mut kept = KEPT.get_or_init(Mutex::default).lock().unwrap();
    let make = Make::shown();
    kept.entry((make, button, side, rim)).or_insert_with(|| Arc::new(rimmed(&of_steam(make, button, side).unwrap_or_else(|| drawn(make, button, side)), rim))).clone()
}

fn of_steam(make: Make, button: u32, side: u32) -> Option<Pixmap> {
    static HOME: OnceLock<Option<PathBuf>> = OnceLock::new();
    let home = HOME.get_or_init(steam).as_ref()?;
    let name = make.button(button)?.0;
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
fn drawn(make: Make, button: u32, side: u32) -> Pixmap {
    let mut out = Pixmap::new(side.max(1), side.max(1)).unwrap();
    let s = side as f32;
    let (white, dark) = (paint(Color::WHITE), paint(Color::from_rgba8(16, 14, 20, 255)));
    let round = [0x1000, 0x2000, 0x4000, 0x8000, pads::XBOX].contains(&button);
    let body = if round { PathBuilder::from_circle(s / 2.0, s / 2.0, s * 0.46) } else { plate(s) };
    if let Some(body) = body {
        out.fill_path(&body, &white, FillRule::Winding, Transform::identity(), None);
    }
    if button == pads::XBOX && make == Make::Xbox {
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
    let name = make.button(button).map_or("", |b| b.1).trim_start_matches("D-pad ");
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
            assert_eq!(Make::Xbox.button(b).unwrap().1, name);
            for (make, _) in MAKES {
                assert!(!make.button(b).unwrap().1.is_empty());
            }
            let own = drawn(Make::Xbox, b, 24);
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

    #[test]
    fn the_players_choice_or_the_controller_there_is() {
        assert_eq!(Make::chosen("auto", Make::Ps5), Make::Ps5);
        assert_eq!(Make::chosen("switch", Make::Ps5), Make::Switch);
        assert_eq!((Make::Ps4.button(0x20).unwrap().1, Make::Ps5.button(0x20).unwrap().1), ("Share", "Create"));
        assert_eq!(Make::Switch.button(0x1000).unwrap().1, "B", "the lower one");
    }

    /// By hand: Steam here has a picture for every button of every make.
    #[test]
    #[ignore]
    fn steam_has_them_all() {
        for (make, word) in MAKES {
            for b in BUTTONS {
                assert!(of_steam(make, b, 24).is_some(), "{word} {}", make.button(b).unwrap().0);
            }
        }
    }

    /// By hand: every button's icon at a hint's size and larger, Steam's above our own (`OW_OUT`: a file).
    #[test]
    #[ignore]
    fn all_the_icons() {
        let mut sheet = Pixmap::new(17 * 60, 240).unwrap();
        sheet.fill(Color::from_rgba8(120, 150, 110, 255));
        for (i, (b, name)) in pads::NAMES.into_iter().enumerate() {
            for (row, side) in [20u32, 48].into_iter().enumerate() {
                let steams = of_steam(Make::shown(), b, side);
                println!("{name} {side}: {}", if steams.is_some() { "Steam's" } else { "not in Steam" });
                for (half, one) in [steams, Some(drawn(Make::shown(), b, side))].into_iter().enumerate() {
                    if let Some(one) = one {
                        sheet.draw_pixmap(i as i32 * 60 + 4, (row * 60 + half * 120) as i32 + 4, rimmed(&one, 2).as_ref(), &PixmapPaint::default(), Transform::identity(), None);
                    }
                }
            }
        }
        sheet.save_png(std::env::var("OW_OUT").unwrap()).unwrap();
        // and what the page gets, for each make
        for (make, word) in MAKES {
            make.show();
            std::fs::write(format!("{}.{word}.json", std::env::var("OW_OUT").unwrap()), for_page().to_string()).unwrap();
        }
        Make::Xbox.show();
    }
}
