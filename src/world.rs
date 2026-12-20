//! The open world's maps: the art and pins of the AniiLogs website's interactive map, fetched once and kept in the
//! plug-in's data folder (a newer map on the site is fetched at the next start). Nothing about the player is sent.

use alogs_sanctum::layout_db::{Layout, LayoutDb};
use alogs_sanctum::cv::Mat;
use alogs_sanctum::vision::MapArtCache;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

const SITE: &str = "https://aniilogs-api.pages.dev/api/content/releases/3535596/";
/// The game's minimap draws a world map at scene_data's miniMapImageScale x 0.4 screen pixels (1080p) a map pixel: 3 in
/// both parts of Idyll; in Astra the second one, 2, as its close-up area (map_custom_area_config_data) is all of it.
/// `art`: the size a world's art is kept at, so that every minimap draws a pixel of it at place.rs DRAWN (1.2).
pub struct Region {
    pub scene: i64,
    pub id: &'static str,
    pub name: &'static str,
    pub art: f64,
    /// Pixels of that art a metre.
    pub metre: f64,
    /// The game's folder of this world's ground, and where the game's x and z are on the art: (x of 0, pixels a metre,
    /// y of 0, pixels a metre), from its scene_data.
    pub ground: &'static str,
    pub lies: (f64, f64, f64, f64),
    /// The one close-up area: how the minimap draws the art in it (place.rs DRAWN elsewhere) and where it is, left, top,
    /// right and bottom on the art. The game changes over there within 0.3 s.
    pub close: Option<(f64, [f64; 4])>,
}

impl Region {
    pub fn to_game(&self, p: (f64, f64)) -> (f64, f64) {
        ((p.0 - self.lies.0) / self.lies.1, (self.lies.2 - p.1) / self.lies.3)
    }

    pub fn to_art(&self, (x, z): (f64, f64)) -> (f64, f64) {
        (self.lies.0 + x * self.lies.1, self.lies.2 - z * self.lies.3)
    }
}

pub const REGIONS: [Region; 3] = [
    Region { scene: 3000, id: "country-of-time", name: "Breezy Plains", art: 1.0, metre: 1.5, ground: "Level_BW_CountryOfTime", lies: (2976.0, 1.5, 3072.0, 1.5),
        close: Some((1.6, [549.0, 1962.0, 604.0, 2022.0])) },
    Region { scene: 3003, id: "whisperwake-isles", name: "Whisperwake Isles", art: 1.0, metre: 1.5, ground: "Level_BW_CountryOfTime_Water", lies: (2560.0, 1.5, 2560.0, 1.5), close: None },
    Region { scene: 501, id: "astra", name: "Astra", art: 2.0 / 3.0, metre: 4.985 * 2.0 / 3.0, ground: "Level_BW_Ark",
        lies: ((3840.0 - 49.349 * 4.98514) * 2.0 / 3.0, 4.98514 * 2.0 / 3.0, (665.0 + 1075.455 * 4.89812) * 2.0 / 3.0, 4.89812 * 2.0 / 3.0), close: None },
];

impl Region {
    /// The ways the minimap may be drawn for a player at `at`: the usual one, and the close-up one in its area and a
    /// little around it.
    pub fn zooms(&self, at: (f64, f64)) -> impl Iterator<Item = f64> + use<> {
        let close = self.close.filter(|(_, [x0, y0, x1, y1])| (x0 - 30.0..x1 + 30.0).contains(&at.0) && (y0 - 30.0..y1 + 30.0).contains(&at.1));
        [Some(crate::place::DRAWN), close.map(|c| c.0)].into_iter().flatten()
    }
}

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
    /// Its id on the player's checklist on the site; none for what comes back or is an Aniimo.
    pub check: Option<String>,
    /// How high it lies in the game, in metres, where the site knows.
    pub height: Option<f32>,
}

#[cfg(test)]
impl Pin {
    pub fn kind_is_chest(&self, world: &World) -> bool {
        world.kinds[self.kind].name.contains("Chest")
    }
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
    /// Checklist ids that are one find (a Lumin puzzle and its Amber): marking one marks the others.
    pub links: HashMap<String, Vec<String>>,
}

#[cfg(test)]
impl World {
    pub fn of(region: &'static Region, pins: Vec<Pin>, kinds: Vec<Kind>) -> World {
        let art = Arc::new(Mat::filled(64, 64, 3, 90));
        World { region, small: crate::place::Small::new(&art), art, pins, icons: vec![], kinds, links: HashMap::new() }
    }
}

fn get(path: &str, most: u64) -> Result<Vec<u8>, String> {
    let url = if path.starts_with("https://aniilogs.app/") { path.to_string() } else { format!("{SITE}{}", path.trim_start_matches("./")) };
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
    let version = key(&format!("5 {} {} {data_url}", region.art, names.join(" ")));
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
    // without this file the pins are all there, a puzzle and its Amber are just marked one by one
    let lumin = get(LUMIN, 10_000_000).ok().and_then(|b| String::from_utf8(b).ok()).map(|t| Lumin::read(&t)).unwrap_or_default();
    let pins: Value = serde_json::from_slice(&get(data_url, 60_000_000)?).map_err(|e| e.to_string())?;
    let (pins, icons, kinds) = take_pins(&pins, f64::from(aw), f64::from(ah), &lumin.sanctums);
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
    let kept = serde_json::json!({ "pins": pins.iter().map(|p| serde_json::json!([p.x, p.y, p.layer, p.icon, p.kind, p.key, p.respawn, p.check, p.height])).collect::<Vec<_>>(), "icons": icons.iter().map(|i| key(i)).collect::<Vec<_>>(),
        "links": lumin.links.iter().filter(|(id, _)| pins.iter().any(|p| p.check.as_ref() == Some(id))).collect::<HashMap<_, _>>(),
        "kinds": kinds.iter().map(|k| serde_json::json!([k.id, k.name, k.layer])).collect::<Vec<_>>() });
    whole(&home.join("pins.json"), kept.to_string().as_bytes())?;
    whole(&home.join("version.txt"), version.as_bytes())
}

/// The website's list of Lumin puzzles (its map page's own script, written as data).
const LUMIN: &str = "https://aniilogs.app/explorer/lumin-routes.js";

#[derive(Default)]
struct Lumin {
    links: HashMap<String, Vec<String>>,
    /// "scene:coordinate key" of the Sanctums whose first clear gives a Lumin Amber.
    sanctums: HashSet<String>,
}

impl Lumin {
    fn read(script: &str) -> Lumin {
        // `window.NAME = Object.freeze(<data>);`, the data JSON but for lines of comment and a comma after the last entry
        let part = |name: &str, end: &str| -> Option<Value> {
            let from = script.split_once(&format!("window.{name} = Object.freeze("))?.1;
            let data: String = from.split_once(&format!("\n{end});"))?.0.lines().filter(|l| !l.trim_start().starts_with("//")).collect();
            let data = data.trim_end().trim_end_matches(',');
            serde_json::from_str(&format!("{data}{end}")).ok()
        };
        Lumin {
            links: part("ANIILOGS_LUMIN_LINKS", "}").and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default(),
            sanctums: part("ANIILOGS_SANCTUM_LUMIN", "]").and_then(|v| v.as_array().cloned()).unwrap_or_default().iter()
                .filter_map(|e| Some(format!("{}:{}", e["scene_id"].as_str()?, e["coordinate_key"].as_str()?))).collect(),
        }
    }
}

/// A pin's id on the player's checklist, as the website names it (explorer/app.js, spawnCompletionId): one-time finds
/// only, not what respawns and not where an Aniimo lives.
fn check_id(s: &Value, respawn: Option<u32>, sanctums: &HashSet<String>) -> Option<String> {
    let text = |k: &str| s[k].as_str().map(str::trim).unwrap_or("");
    let (marker, map, scene, key, item) = (text("marker_type"), text("map_id"), text("scene_id"), text("coordinate_key"), text("item_id"));
    let sanctum = marker == "teleport" && text("teleport_type") == "sanctum" && (scene == "3000" || sanctums.contains(&format!("{scene}:{key}")));
    let lumin = match marker {
        "lumin_amber" => Some("overworld"),
        "lumin_marking" => Some("lumin_marking"),
        "teleport_sanctum" => Some("sanctum"),
        "quest_lumen_seed" => Some("quest"),
        "lumin_event" => Some("event"),
        _ if sanctum => Some("sanctum"),
        _ if item == "current-poi-10402" && scene == "3000" => Some("morphling"),
        _ => None,
    };
    if let Some(kind) = lumin {
        if !text("completion_id").is_empty() {
            return Some(text("completion_id").to_string());
        }
        if !map.is_empty() && !scene.is_empty() && !key.is_empty() {
            return Some(format!("amber:{kind}:{map}:{scene}:{key}:collected"));
        }
    }
    (marker != "aniimo_spawn" && respawn.is_none() && !map.is_empty() && !item.is_empty() && !key.is_empty()).then(|| format!("pin:{map}:{item}:{key}:collected"))
}

/// The site's spawns as pins on art of this size, with the icons and kinds they use (once each).
fn take_pins(data: &Value, w: f64, h: f64, sanctums: &HashSet<String>) -> (Vec<Pin>, Vec<String>, Vec<Kind>) {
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
        pins.push(Pin { x: (x * w) as f32, y: (y * h) as f32, layer: layer.to_string(), icon: n, kind, key, respawn, check: check_id(s, respawn, sanctums), height: s["height_y"].as_f64().map(|h| h as f32) });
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
            kind: p[4].as_u64().map(|k| k as usize).filter(|k| *k < kinds.len())?, key: text(&p[5])?, respawn: p[6].as_u64().map(|s| s as u32), check: text(&p[7]), height: p[8].as_f64().map(|h| h as f32) })
    }).collect();
    let links = serde_json::from_value(kept["links"].clone()).unwrap_or_default();
    let icons = kept["icons"].as_array().into_iter().flatten().map(|i| pixmap(&home.join("icons").join(format!("{}.png", i.as_str()?)))).collect();
    let layout = Layout { scene: region.scene, number: region.scene, kind: "island".into(), image: "art.png".into(),
        image_size: vec![i64::from(w), i64::from(h)], ..Default::default() };
    let db = LayoutDb { layouts: vec![layout.clone()], root: PathBuf::from(home), ..Default::default() };
    let arts = MapArtCache::new(Arc::new(db));
    let art = arts.get(&layout, 0).ok_or("the kept map can't be read")?.bgr();
    let small = crate::place::Small::new(&art);
    Ok(World { region, art, small, pins, icons, kinds, links })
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
        let (pins, icons, kinds) = take_pins(&data, 200.0, 100.0, &HashSet::new());
        assert_eq!(kinds.iter().map(|k| k.id.as_str()).collect::<Vec<_>>(), ["items|Other", "eggs|Lumin Marking"]);
        assert_eq!((pins[0].key.as_str(), pins[0].respawn, pins[1].respawn), ("1@C1", Some(900), None));
        assert_eq!(icons, ["a.png"]);
        assert_eq!(pins.iter().map(|p| (p.x, p.y, p.layer.as_str(), p.icon)).collect::<Vec<_>>(), [(100.0, 25.0, "items", 0), (200.0, 100.0, "eggs", 0)]);
    }

    #[test]
    fn puzzles_are_read_from_the_websites_script() {
        let l = Lumin::read("window.ANIILOGS_LUMIN_LINKS = Object.freeze({\n  // why\n  \"amber:event:a:collected\": [\"amber:overworld:b:collected\"],\n});\nwindow.ANIILOGS_SANCTUM_LUMIN = Object.freeze([\n  {\"scene_id\":\"3003\",\"coordinate_key\":\"C9\"},\n]);\n");
        assert_eq!(l.links["amber:event:a:collected"], ["amber:overworld:b:collected"]);
        assert!(l.sanctums.contains("3003:C9"));
        assert!(Lumin::read("something else").links.is_empty());
    }

    /// By hand: the ids of every pin of the kept maps (`OW_DATA`), to set beside the website's own.
    #[test]
    #[ignore]
    fn print_check_ids() {
        for r in &REGIONS {
            let w = load(Path::new(&std::env::var("OW_DATA").unwrap()), r, &|_| {}).unwrap();
            println!("links {} {}", r.id, w.links.len());
            for p in &w.pins {
                println!("ID {} {}", p.key, p.check.as_deref().unwrap_or("-"));
            }
        }
    }
}
