//! The game's own minimap as it was on the screen, and our map at the same place, side by side on the page, so that a pin
//! size can be chosen beside the game's icons without going back and forth. Of ours: the art, the pins' pictures and
//! where each pin is. The page draws the pins itself (page/preview.js), so they follow the slider at once;
//! all of it is in the game's own pixels, so they are as big there as in the game. Made only while the page asks for it.

use crate::draw::Placed;
use crate::follow::Last;
use crate::route::Shown;
use crate::settings::Settings;
use crate::world::World;
use alogs_sanctum::cv::Mat;
use alogs_sanctum::vision::P2;
use serde_json::{Value, json};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Moved less than this (of the game's pixels) the player's picture stays.
const STAYS: f64 = 24.0;

#[derive(Default)]
pub struct Preview {
    asked: Option<Instant>,
    /// The one the page has.
    have: Option<u64>,
    /// The last one made: its number, what it was made of, itself.
    made: Option<(u64, Of, Value)>,
}

#[derive(Clone, PartialEq)]
struct Of {
    map: &'static str,
    at: P2,
    zoom: f64,
    client: (i32, i32, i32, i32),
    pins: Vec<Placed>,
}

impl Preview {
    /// The page shows it, and has this one. It says so every few seconds.
    pub fn asked(&mut self, have: Option<u64>) {
        (self.asked, self.have) = (Some(Instant::now()), have);
    }

    /// Into the status, while the page asks: its number, and itself unless the page has it.
    pub fn tell(&mut self, status: &mut Value, s: &Settings, last: &Mutex<Option<Last>>, route: &Shown) {
        if self.asked.is_none_or(|t| t.elapsed() >= Duration::from_secs(8)) {
            return;
        }
        let Some(Last { world, at, client, minimap, .. }) = last.lock().unwrap().clone() else { return };
        let (world, none) = (&*world, Shown::default());
        let route = if route.map == world.region.id { route } else { &none };
        // where the last one was made, while the player is about there
        let at = self.made.as_ref().map(|(_, o, _)| o).filter(|o| o.map == world.region.id && o.zoom == s.zoom && (o.at.0 - at.0).hypot(o.at.1 - at.1) * s.zoom < STAYS).map_or(at, |o| o.at);
        let of = Of { map: world.region.id, at, zoom: s.zoom, client, pins: crate::draw::placed(world, s, client, at, route) };
        if self.made.as_ref().is_none_or(|(_, o, _)| *o != of) {
            let Some(v) = picture(world, s, &of, &minimap) else { return };
            // (never a number an earlier run of the program gave: the page may still have that one)
            let id = self.made.as_ref().map_or_else(|| status["time"].as_u64().unwrap_or(1), |(id, ..)| id + 1);
            self.made = Some((id, of, v));
        }
        let Some((id, _, v)) = &self.made else { return };
        status["preview"] = if self.have == Some(*id) { json!({}) } else { v.clone() };
        status["preview"]["id"] = (*id).into();
    }
}

fn picture(world: &World, s: &Settings, of: &Of, minimap: &Mat) -> Option<Value> {
    let (w, h, ui, rgb) = crate::draw::ground(world, s, of.client, of.at);
    let game: Vec<u8> = minimap.data.chunks_exact(minimap.data.len() / (minimap.w * minimap.h)).flat_map(|p| [p[2], p[1], p[0]]).collect();
    let mut used: Vec<usize> = of.pins.iter().flat_map(|p| [Some(p.icon), p.badge]).flatten().collect();
    used.sort_unstable();
    used.dedup();
    let mut icons = serde_json::Map::new();
    for i in used {
        if let Some((png, w, h)) = crate::draw::icon_png(world, i, 48.0 * ui) {
            icons.insert(i.to_string(), json!([url("png", &png), w, h]));
        }
    }
    let pins: Vec<Value> = of.pins.iter().map(|p| json!({"x": p.x, "y": p.y, "icon": p.icon, "badge": p.badge, "level": p.level, "done": p.done, "grey": p.grey, "page": p.on_pin})).collect();
    Some(json!({"w": w, "h": h, "ui": ui, "art": jpeg(&rgb, w, h)?, "game": [jpeg(&game, minimap.w, minimap.h)?, minimap.w, minimap.h], "icons": icons, "pins": pins}))
}

fn jpeg(rgb: &[u8], w: usize, h: usize) -> Option<String> {
    let mut out = vec![];
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 92).encode(rgb, w as u32, h as u32, image::ExtendedColorType::Rgb8).ok()?;
    Some(url("jpeg", &out))
}

pub fn url(kind: &str, bytes: &[u8]) -> String {
    format!("data:image/{kind};base64,{}", base64(bytes))
}

fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for c in bytes.chunks(3) {
        let n = u32::from(c[0]) << 16 | u32::from(*c.get(1).unwrap_or(&0)) << 8 | u32::from(*c.get(2).unwrap_or(&0));
        for i in 0..4 {
            out.push(if i <= c.len() { ALPHABET[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_is_as_everywhere() {
        for (plain, coded) in [("", ""), ("f", "Zg=="), ("fo", "Zm8="), ("foo", "Zm9v"), ("foobar", "Zm9vYmFy")] {
            assert_eq!(base64(plain.as_bytes()), coded);
        }
    }

    /// By hand: what the page gets for a place, written to OW_OUT/preview.json (`OW_DATA`; `OW_AT`: "x,y" on the art of
    /// `OW_REGION`, 0 when not given).
    #[test]
    #[ignore]
    fn preview_of_a_place() {
        let data = std::path::PathBuf::from(std::env::var("OW_DATA").unwrap());
        let region = std::env::var("OW_REGION").ok().and_then(|v| v.parse::<usize>().ok()).unwrap_or(0);
        let world = crate::world::load(&data, &crate::world::REGIONS[region], &|_| {}).unwrap();
        let at = std::env::var("OW_AT").ok().and_then(|v| v.split_once(',').map(|(x, y)| (x.parse().unwrap(), y.parse().unwrap()))).unwrap_or((world.art.w as f64 / 2.0, world.art.h as f64 / 2.0));
        let world = std::sync::Arc::new(world);
        let shot = std::env::var("OW_MINIMAP").ok().map(|f| image::open(f).unwrap().to_rgb8());
        let mut mini = Mat::new(280, 280, 3);
        if let Some(shot) = shot {
            mini = Mat::new(shot.width() as usize, shot.height() as usize, 3);
            for (to, p) in mini.data.chunks_exact_mut(3).zip(shot.pixels()) {
                to.copy_from_slice(&[p[2], p[1], p[0]]);
            }
        }
        let last = |at| Mutex::new(Some(Last { world: world.clone(), at, client: (0, 0, 2560, 1440), minimap: mini.clone(), when: Instant::now() }));
        let s = Settings { items: true, ..Settings::default() };
        let (mut p, mut status) = (Preview::default(), json!({"time": 5}));
        p.tell(&mut status, &s, &last(at), &Shown::default());
        assert!(status.get("preview").is_none(), "nobody asked");
        p.asked(None);
        let t = Instant::now();
        p.tell(&mut status, &s, &last(at), &Shown::default());
        let text = status["preview"].to_string();
        println!("{} pins, {} KB, {:.0} ms", status["preview"]["pins"].as_array().unwrap().len(), text.len() / 1024, t.elapsed().as_secs_f64() * 1000.0);
        std::fs::write(std::path::Path::new(&std::env::var("OW_OUT").unwrap()).join("preview.json"), text).unwrap();
        p.asked(Some(5));
        p.tell(&mut status, &s, &last((at.0 + 5.0, at.1)), &Shown::default());
        assert_eq!(status["preview"], json!({"id": 5}), "the page has it");
    }
}
