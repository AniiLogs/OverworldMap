//! The open world's maps: the art and pins of the AniiLogs website's interactive map, fetched once and kept in the
//! plug-in's data folder (a newer map on the site is fetched at the next start). Nothing about the player is sent.

use alogs_sanctum::layout_db::{Layout, LayoutDb};
use alogs_sanctum::cv::Mat;
use alogs_sanctum::vision::MapArtCache;
use serde_json::Value;
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

const SITE: &str = "https://aniilogs-api.pages.dev/api/content/releases/3535596/";
/// The game's minimap draws a world map at miniMapImageScale x 0.4 screen pixels (1080p) a map pixel: 3 in both parts of
/// Idyll, 2 in Astra (measured on saved minimaps, 19 Dec 2026). `art`: the size a world's art is kept at, so that every
/// minimap draws a pixel of it at place.rs DRAWN (1.2).
pub struct Region {
    pub scene: i64,
    pub id: &'static str,
    pub name: &'static str,
    pub art: f64,
    /// Pixels of that art a metre.
    pub metre: f64,
}

pub const REGIONS: [Region; 3] = [
    Region { scene: 3000, id: "country-of-time", name: "Breezy Plains", art: 1.0, metre: 1.5 },
    Region { scene: 3003, id: "whisperwake-isles", name: "Whisperwake Isles", art: 1.0, metre: 1.5 },
    Region { scene: 501, id: "astra", name: "Astra", art: 2.0 / 3.0, metre: 4.985 * 2.0 / 3.0 },
];

pub fn region(scene: i64) -> Option<&'static Region> {
    REGIONS.iter().find(|r| r.scene == scene)
}

#[derive(Clone, Debug)]
pub struct Pin {
    /// On the prepared art.
    pub x: f32,
    pub y: f32,
    pub layer: String,
    pub icon: usize,
    /// What it is (World::kinds), and which one of them, the same at every start.
    pub kind: usize,
    pub key: String,
    /// Seconds until it is there again after it was collected, where the game's files say.
    pub respawn: Option<u32>,
}

/// A kind of thing with pins: what a player can choose to collect.
#[derive(Clone, Debug, PartialEq)]
pub struct Kind {
    /// The layer and the name: the same in every world.
    pub id: String,
    pub name: String,
    pub layer: String,
}

/// One region, ready to follow and draw.
pub struct World {
    pub region: &'static Region,
    /// The art in colour, shared by the follower and the drawing: the one copy in memory.
    pub art: Arc<Mat>,
    pub small: crate::place::Small,
    pub pins: Vec<Pin>,
    pub icons: Vec<Option<tiny_skia::Pixmap>>,
    pub kinds: Vec<Kind>,
}

#[cfg(test)]
impl World {
    pub fn of(region: &'static Region, pins: Vec<Pin>, kinds: Vec<Kind>) -> World {
        let art = Arc::new(Mat::filled(64, 64, 3, 90));
        World { region, small: crate::place::Small::new(&art), art, pins, icons: vec![], kinds }
    }
}

fn get(path: &str, most: u64) -> Result<Vec<u8>, String> {
    let url = format!("{SITE}{}", path.trim_start_matches("./"));
    let mut last = String::new();
    for wait in [0, 2, 6] {
        std::thread::sleep(Duration::from_secs(wait));
        match ureq::get(&url).timeout(Duration::from_secs(40)).set("User-Agent", "aLogs-overworld-map").call() {
            Ok(r) => {
                let mut out = Vec::new();
                match r.into_reader().take(most + 1).read_to_end(&mut out) {
                    Ok(_) if out.len() as u64 <= most => return Ok(out),
                    Ok(_) => return Err(format!("{path}: larger than expected")),
                    Err(e) => last = e.to_string(),
                }
            }
            Err(ureq::Error::Status(code, _)) if code < 500 && code != 429 => return Err(format!("{path}: the site answered {code}")),
            Err(e) => last = e.to_string(),
        }
    }
    Err(format!("{path}: {last}"))
}

fn whole(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes).and_then(|()| std::fs::rename(&tmp, path)).map_err(|e| format!("{}: {e}", path.display()))
}

/// A stable name for a path on the site (FNV-1a).
fn key(text: &str) -> String {
    format!("{:016x}", text.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3)))
}

fn picture(bytes: &[u8]) -> Result<image::RgbaImage, String> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().map_err(|e| e.to_string())?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(12_000);
    limits.max_image_height = Some(12_000);
    reader.limits(limits);
    Ok(reader.decode().map_err(|e| e.to_string())?.to_rgba8())
}

/// The region's map from the site, or the copy kept when the site can't be reached. `said` tells the page what goes on.
pub fn load(data: &Path, region: &'static Region, said: &dyn Fn(String)) -> Result<World, String> {
    let home = data.join("maps").join(region.id);
    std::fs::create_dir_all(home.join("icons")).map_err(|e| e.to_string())?;
    if let Err(why) = fetch(&home, region, said) {
        if !home.join("version.txt").is_file() {
            return Err(why);
        }
        said(format!("{}: the kept map is used ({why})", region.name));
    }
    open(&home, region)
}

fn fetch(home: &Path, region: &Region, said: &dyn Fn(String)) -> Result<(), String> {
    let index: Value = serde_json::from_slice(&get("data/map_site_data.json", 20_000_000)?).map_err(|e| e.to_string())?;
    let map = index["maps"].as_array().and_then(|l| l.iter().find(|m| m["id"] == region.id)).ok_or("the site has no such map")?;
    let tiles = map["tiles"].as_array().filter(|t| !t.is_empty() && t.len() <= 200).ok_or("the site's map has no tiles")?;
    let data_url = map["data_url"].as_str().ok_or("the site's map has no pins")?;
    let names: Vec<&str> = tiles.iter().filter_map(|t| t["image"].as_str()).collect();
    let version = key(&format!("2 {} {} {data_url}", region.art, names.join(" ")));
    if std::fs::read_to_string(home.join("version.txt")).is_ok_and(|v| v == version) {
        return Ok(());
    }
    let side = |v: &Value| v.as_u64().filter(|n| *n > 0 && *n <= 12_000).map(|n| n as u32).ok_or("the site's map has no size");
    let (w, h) = (side(&map["width"])?, side(&map["height"])?);
    let mut art = image::RgbaImage::from_pixel(w, h, image::Rgba([20, 20, 20, 255]));
    for (i, t) in tiles.iter().enumerate() {
        said(format!("Getting the map of {} ({} of {})", region.name, i + 1, tiles.len()));
        let part = picture(&get(t["image"].as_str().ok_or("a tile without a picture")?, 20_000_000)?)?;
        let at = |k: &str| t[k].as_i64().unwrap_or(0);
        let part = if i64::from(part.width()) != at("width") || i64::from(part.height()) != at("height") {
            let (tw, th) = (at("width").clamp(1, 4096) as u32, at("height").clamp(1, 4096) as u32);
            image::imageops::resize(&part, tw, th, image::imageops::FilterType::Triangle)
        } else {
            part
        };
        image::imageops::overlay(&mut art, &part, at("left"), at("top"));
    }
    let (aw, ah) = (((f64::from(w) * region.art).round() as u32).max(1), ((f64::from(h) * region.art).round() as u32).max(1));
    if (aw, ah) != (w, h) {
        art = image::imageops::resize(&art, aw, ah, image::imageops::FilterType::Triangle);
    }
    let pins: Value = serde_json::from_slice(&get(data_url, 60_000_000)?).map_err(|e| e.to_string())?;
    let (pins, icons, kinds) = take_pins(&pins, f64::from(aw), f64::from(ah));
    for (i, icon) in icons.iter().enumerate() {
        let file = home.join("icons").join(format!("{}.png", key(icon)));
        if file.is_file() {
            continue;
        }
        if i % 10 == 0 {
            said(format!("Getting the pins of {} ({} of {})", region.name, i + 1, icons.len()));
        }
        // a missing icon costs its own pins only
        if let Ok(p) = get(icon, 4_000_000).and_then(|b| picture(&b)) {
            let k = 64.0 / f64::from(p.width().max(p.height()).max(1));
            let small = image::imageops::resize(&p, ((f64::from(p.width()) * k) as u32).max(1), ((f64::from(p.height()) * k) as u32).max(1), image::imageops::FilterType::Triangle);
            let mut out = std::io::Cursor::new(Vec::new());
            if small.write_to(&mut out, image::ImageFormat::Png).is_ok() {
                whole(&file, out.get_ref())?;
            }
        }
    }
    let mut out = std::io::Cursor::new(Vec::new());
    art.write_to(&mut out, image::ImageFormat::Png).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_file(home.join("version.txt"));
    whole(&home.join("art.png"), out.get_ref())?;
    let kept = serde_json::json!({ "pins": pins.iter().map(|p| serde_json::json!([p.x, p.y, p.layer, p.icon, p.kind, p.key, p.respawn])).collect::<Vec<_>>(), "icons": icons.iter().map(|i| key(i)).collect::<Vec<_>>(),
        "kinds": kinds.iter().map(|k| serde_json::json!([k.id, k.name, k.layer])).collect::<Vec<_>>() });
    whole(&home.join("pins.json"), kept.to_string().as_bytes())?;
    whole(&home.join("version.txt"), version.as_bytes())
}

/// The site's spawns as pins on art of this size, with the icons and kinds they use (once each).
fn take_pins(data: &Value, w: f64, h: f64) -> (Vec<Pin>, Vec<String>, Vec<Kind>) {
    let of_item: HashMap<&str, &Value> = data["items"].as_array().into_iter().flatten().filter_map(|i| Some((i["item_id"].as_str()?, i))).collect();
    let mut icons: Vec<String> = Vec::new();
    let mut at: HashMap<String, usize> = HashMap::new();
    let mut kinds: Vec<Kind> = Vec::new();
    let mut kind_at: HashMap<String, usize> = HashMap::new();
    let mut pins = Vec::new();
    for s in data["spawns"].as_array().into_iter().flatten() {
        let item = s["item_id"].as_str().and_then(|i| of_item.get(i).copied()).unwrap_or(&Value::Null);
        let (Some(x), Some(y)) = (s["normalized"]["x"].as_f64(), s["normalized"]["y"].as_f64()) else { continue };
        let Some(layer) = s["layer_id"].as_str().or_else(|| item["layer_id"].as_str()) else { continue };
        let Some(icon) = s["icon"].as_str().or_else(|| item["icon"].as_str()).filter(|i| !i.is_empty() && !i.contains("://")) else { continue };
        if !(0.0..=1.0).contains(&x) || !(0.0..=1.0).contains(&y) || s["event_ends_at"].is_string() {
            continue;
        }
        let n = *at.entry(icon.to_string()).or_insert_with(|| { icons.push(icon.to_string()); icons.len() - 1 });
        // a Lumin Marking is named after its place: one kind all the same
        let name = match (item["display_name"].as_str().or_else(|| s["display_name"].as_str()), s["display_type_label"].as_str()) {
            (_, Some("Lumin Marking")) => "Lumin Marking",
            (Some(n), _) if !n.trim().is_empty() => n.trim(),
            _ => "Other",
        };
        let id = format!("{layer}|{name}");
        let kind = *kind_at.entry(id.clone()).or_insert_with(|| { kinds.push(Kind { id, name: name.to_string(), layer: layer.to_string() }); kinds.len() - 1 });
        let respawn = s["respawn_seconds"].as_u64().or_else(|| item["respawn_seconds"].as_u64()).filter(|n| *n > 0).and_then(|n| u32::try_from(n).ok());
        let key = format!("{}@{}", s["item_id"].as_str().unwrap_or(""), s["coordinate_key"].as_str().map_or_else(|| format!("{x:.5},{y:.5}"), str::to_string));
        pins.push(Pin { x: (x * w) as f32, y: (y * h) as f32, layer: layer.to_string(), icon: n, kind, key, respawn });
    }
    (pins, icons, kinds)
}

fn pixmap(path: &Path) -> Option<tiny_skia::Pixmap> {
    tiny_skia::Pixmap::load_png(path).ok()
}

fn open(home: &Path, region: &'static Region) -> Result<World, String> {
    let (w, h) = image::image_dimensions(home.join("art.png")).map_err(|e| format!("the kept map can't be read: {e}"))?;
    let kept: Value = serde_json::from_slice(&std::fs::read(home.join("pins.json")).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    let text = |v: &Value| v.as_str().map(str::to_string);
    let kinds: Vec<Kind> = kept["kinds"].as_array().into_iter().flatten().filter_map(|k| Some(Kind { id: text(&k[0])?, name: text(&k[1])?, layer: text(&k[2])? })).collect();
    let pins = kept["pins"].as_array().into_iter().flatten().filter_map(|p| {
        Some(Pin { x: p[0].as_f64()? as f32, y: p[1].as_f64()? as f32, layer: text(&p[2])?, icon: p[3].as_u64()? as usize,
            kind: p[4].as_u64().map(|k| k as usize).filter(|k| *k < kinds.len())?, key: text(&p[5])?, respawn: p[6].as_u64().map(|s| s as u32) })
    }).collect();
    let icons = kept["icons"].as_array().into_iter().flatten().map(|i| pixmap(&home.join("icons").join(format!("{}.png", i.as_str()?)))).collect();
    let layout = Layout { scene: region.scene, number: region.scene, kind: "island".into(), image: "art.png".into(),
        image_size: vec![i64::from(w), i64::from(h)], ..Default::default() };
    let db = LayoutDb { layouts: vec![layout.clone()], root: PathBuf::from(home), ..Default::default() };
    let arts = MapArtCache::new(Arc::new(db));
    let art = arts.get(&layout, 0).ok_or("the kept map can't be read")?.bgr();
    let small = crate::place::Small::new(&art);
    Ok(World { region, art, small, pins, icons, kinds })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pins_land_on_the_art_and_share_icons() {
        let data = serde_json::json!({ "items": [{ "item_id": "1", "icon": "a.png", "layer_id": "items" }], "spawns": [
            { "item_id": "1", "layer_id": "items", "coordinate_key": "C1", "respawn_seconds": 900, "normalized": { "x": 0.5, "y": 0.25 } },
            { "item_id": "2", "layer_id": "eggs", "display_name": "Old Oak", "display_type_label": "Lumin Marking", "icon": "a.png", "normalized": { "x": 1.0, "y": 1.0 } },
            { "item_id": "1", "layer_id": "items", "normalized": { "x": 1.5, "y": 0.2 } },
            { "item_id": "2", "layer_id": "misc", "icon": "b.png", "event_ends_at": "2026-12-20T00:00:00Z", "normalized": { "x": 0.1, "y": 0.2 } }] });
        let (pins, icons, kinds) = take_pins(&data, 200.0, 100.0);
        assert_eq!(kinds.iter().map(|k| k.id.as_str()).collect::<Vec<_>>(), ["items|Other", "eggs|Lumin Marking"]);
        assert_eq!((pins[0].key.as_str(), pins[0].respawn, pins[1].respawn), ("1@C1", Some(900), None));
        assert_eq!(icons, ["a.png"]);
        assert_eq!(pins.iter().map(|p| (p.x, p.y, p.layer.as_str(), p.icon)).collect::<Vec<_>>(), [(100.0, 25.0, "items", 0), (200.0, 100.0, "eggs", 0)]);
    }
}
