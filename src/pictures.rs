//! The game's own pictures for what this plug-in pins itself, the Journey Journal's pages: a Curio's and a Writing's
//! is its item's picture, a Landscape's the picture itself, as the game's Journal shows them. They are read out of the
//! player's installed game with aLogs' bundle reader and kept small in the plug-in's data folder
//! (`maps\journal\<name>.png`): nothing of the game's art is in this repository or fetched from anywhere.
//!
//! The game ships about 14,600 bundles. Item pictures are in those named `ar_xgui_icon_item_i_...`, the Journal's
//! pictures in `ar_xgui_image_itemvi_...`; looked through first, with the patch bundles and what the game downloaded
//! since. Only for a picture not among them is every bundle looked through (a minute at low priority, 21 Dec 2026),
//! once a build of the game.

use alogs_unity::{CLASS_SPRITE, Env};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime};

/// The side of a kept picture: the size the site's pin icons are kept at.
const SIDE: u32 = 64;
const LIKELY: [&str; 4] = ["ar_xgui_icon_item_i_", "ar_xgui_image_itemvi_", "ar_xgui_image_map_", "mres_xgui_"];
/// The nine bundles with the map's own icons.
const MARKS: &str = "mres_xgui_texture_expng_";
const BUNDLES: &str = r"cvs\res\uab\win\DefaultPackage";

/// Where the pictures are kept.
pub fn home(data: &Path) -> PathBuf {
    data.join("maps").join("journal")
}

/// A picture's name as a table writes it (`$UI_Item_913149.png`), as it is kept and looked for: `ui_item_913149`.
pub fn name_of(written: &str) -> Option<String> {
    let name = written.trim().trim_start_matches('$');
    let name = name.rsplit_once('.').map_or(name, |(a, _)| a).to_lowercase();
    (!name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')).then_some(name)
}

/// The icons the game's map has for its shops (live_spots' `shops`).
fn shops(game: &Value) -> HashSet<String> {
    game["scenes"].as_object().into_iter().flat_map(|s| s.values()).flat_map(|s| s["shops"].as_array().into_iter().flatten()).filter_map(|r| r[2].as_str().map(str::to_string)).collect()
}

/// The pictures the Journal's rows name (live_spots' `journal`, each row's tenth value).
pub fn wanted(game: &Value) -> HashSet<String> {
    game["journal"].as_array().into_iter().flatten().filter_map(|r| r[9].as_str().map(str::to_string)).collect()
}

/// Those of the map's marks and gatherables that are in a world (live.rs `icons`: the game has many it uses nowhere there).
fn icons(game: &Value) -> HashSet<String> {
    let there: HashSet<(&str, String)> = game["scenes"].as_object().into_iter().flat_map(|s| s.values()).flat_map(|s| s["things"].as_array().into_iter().flatten())
        .filter_map(|t| Some((match t[0].as_str()? { "m" => "marks", "CollectItem" => "collect", _ => return None }, t[2].as_i64()?.to_string()))).collect();
    there.iter().filter_map(|(of, sort)| game["icons"][*of][sort].as_str().map(str::to_string)).collect()
}

/// The build of the game whose pictures are kept. (Up to 0.5.15 `looked.txt`, for the Journal's alone.)
pub const LOOKED: &str = "looked-2.txt";

/// A kept picture, for a pin.
pub fn kept(home: &Path, name: &str) -> Option<tiny_skia::Pixmap> {
    tiny_skia::Pixmap::load_png(home.join(format!("{name}.png"))).ok()
}

/// Pictures were taken since the map was read: it is read anew for them (follow.rs).
pub static TAKEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Sees to it that the pictures the Journal's rows name are kept: nothing to do when they are, or when this build of
/// the game was looked through already; else they are taken on a thread of its own, below the game, once while the
/// plug-in runs. The pins made before it is done have the plug-in's own drawings, and the pictures from the next
/// time their world is loaded.
pub fn ensure(data: &Path, game: &Value) {
    static BUSY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    let (home, want) = (home(data), wanted(game));
    shop_icons(&home, &shops(game), game["build"].as_str().unwrap_or_default());
    let have: HashSet<String> = std::fs::read_dir(&home).into_iter().flatten().flatten().filter_map(|e| e.file_name().into_string().ok()).collect();
    // (the map's own anew with every build: an update draws one anew under its old name)
    let lacking: HashSet<String> = want.iter().filter(|n| !have.contains(&format!("{n}.png"))).cloned().chain(icons(game)).collect();
    let build = game["build"].as_str().unwrap_or_default().to_string();
    if lacking.is_empty() || build.is_empty() || std::fs::read_to_string(home.join(LOOKED)).is_ok_and(|b| b == build) {
        return;
    }
    let Some(game_data) = alogs_gamedata::gamedata::find_game_data(Some(&crate::follow::player_log())).and_then(|pm| crate::scenes::Bundles::game_data(&pm)) else { return };
    if BUSY.swap(true, std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    std::thread::spawn(move || {
        crate::follow::below_normal();
        let t = Instant::now();
        // (a map icon that isn't among the interface's pictures is not worth reading the whole game for: the site's is kept)
        let (got, all) = take(&game_data, &lacking, &want, &home);
        let mut left: Vec<&String> = lacking.iter().filter(|n| !home.join(format!("{n}.png")).is_file()).collect();
        left.sort();
        crate::proof::line(&format!("Journal pictures and map icons: {} of {} taken from the installed game in {:.1} s{}{}", got, lacking.len(), t.elapsed().as_secs_f64(),
            if all { ", every bundle looked through" } else { "" }, if left.is_empty() { String::new() } else { format!("; not in it: {}", left.iter().map(|n| n.as_str()).collect::<Vec<_>>().join(", ")) }));
        // this build is done with: what it doesn't have is not looked for again
        let _ = std::fs::write(home.join(LOOKED), build);
        TAKEN.store(got > 0, std::sync::atomic::Ordering::Relaxed);
    });
}

/// The shops' icons, taken at once (they are in a few bundles), so that the pins have them from the start; looked for
/// once a build of the game.
fn shop_icons(home: &Path, want: &HashSet<String>, build: &str) {
    let lacking: HashSet<String> = want.iter().filter(|n| !home.join(format!("{n}.png")).is_file()).cloned().collect();
    if lacking.is_empty() || build.is_empty() || std::fs::read_to_string(home.join("looked-shops.txt")).is_ok_and(|b| b == build) || std::fs::create_dir_all(home).is_err() {
        return;
    }
    let Some(game_data) = alogs_gamedata::gamedata::find_game_data(Some(&crate::follow::player_log())).and_then(|pm| crate::scenes::Bundles::game_data(&pm)) else { return };
    let t = Instant::now();
    let (shipped, _) = bundles(&game_data);
    let named = |p: &&PathBuf| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with(MARKS));
    let mut got = HashMap::new();
    look(shipped.iter().filter(named), &lacking, home, &mut got);
    crate::proof::line(&format!("shop icons: {} of {} taken from the installed game in {:.1} s", got.len(), lacking.len(), t.elapsed().as_secs_f64()));
    let _ = std::fs::write(home.join("looked-shops.txt"), build);
}

/// The game's bundles: those it shipped (by name) and those it downloaded since.
fn bundles(game_data: &Path) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let shipped = std::fs::read_dir(game_data.join("StreamingAssets").join(BUNDLES)).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "uab")).collect();
    let mut downloaded = Vec::new();
    for sub in std::fs::read_dir(game_data.join(BUNDLES).join("CacheBundleFiles")).into_iter().flatten().flatten() {
        downloaded.extend(std::fs::read_dir(sub.path()).into_iter().flatten().flatten().map(|e| e.path().join("cdata.uab")).filter(|p| p.is_file()));
    }
    (shipped, downloaded)
}

/// `xpt<n>_mres_expng_...` or `xpt<n>_mexp_expng_...`: a patch's pictures.
fn patch(name: &str) -> bool {
    let Some(rest) = name.strip_prefix("xpt") else { return false };
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    digits > 0 && (rest[digits..].starts_with("_mres_expng_") || rest[digits..].starts_with("_mexp_expng_"))
}

/// Takes the sprites named `want` out of the game's bundles into `home`: how many, and whether every bundle had to be
/// looked through. Where two bundles have one of a name, the newer file's is kept.
/// First where such pictures are, then among all of the interface's; every bundle (14,000 of them, most of a minute from
/// a cold disk) only for one that is in `must`.
pub fn take(game_data: &Path, want: &HashSet<String>, must: &HashSet<String>, home: &Path) -> (usize, bool) {
    if std::fs::create_dir_all(home).is_err() {
        return (0, false);
    }
    let (shipped, downloaded) = bundles(game_data);
    let likely = |p: &PathBuf| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| LIKELY.iter().any(|l| n.starts_with(l)) || patch(n));
    let (first, rest): (Vec<PathBuf>, Vec<PathBuf>) = shipped.into_iter().partition(likely);
    let mut got: HashMap<String, SystemTime> = HashMap::new();
    look(first.iter().chain(&downloaded), want, home, &mut got);
    let (more, rest): (Vec<PathBuf>, Vec<PathBuf>) = rest.into_iter().partition(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.contains("xgui")));
    for f in &more {
        if got.len() >= want.len() {
            break;
        }
        look(std::iter::once(f), want, home, &mut got);
    }
    let all = want.iter().any(|n| must.contains(n) && !got.contains_key(n));
    if all {
        look(rest.iter(), want, home, &mut got);
    }
    (got.len(), all)
}

fn look<'a>(files: impl Iterator<Item = &'a PathBuf>, want: &HashSet<String>, home: &Path, got: &mut HashMap<String, SystemTime>) {
    for f in files {
        let Ok(env) = Env::load(&[f]) else { continue };
        let stamp = std::fs::metadata(f).and_then(|m| m.modified()).unwrap_or(SystemTime::UNIX_EPOCH);
        for o in env.objects().filter(|&o| env.class_id(o) == CLASS_SPRITE).collect::<Vec<_>>() {
            let name = env.peek_name(o).unwrap_or_default().to_lowercase();
            if !want.contains(&name) || got.get(&name).is_some_and(|t| *t >= stamp) {
                continue;
            }
            let Ok(img) = env.read(o).and_then(|s| env.sprite_from(o, &s)) else { continue };
            if let Some(small) = pin_picture(img.width, img.height, &img.data)
                && let half = home.join(format!("{name}.new"))
                && small.save_with_format(&half, image::ImageFormat::Png).is_ok()
                && std::fs::rename(&half, home.join(format!("{name}.png"))).is_ok()
            {
                got.insert(name, stamp);
            }
        }
    }
}

/// A sprite's pixels (3 or 4 bytes each, rows top to bottom) as a pin's picture, `SIDE` across at most. An item's
/// picture is kept whole. A picture far larger than a pin (a Landscape: 1920 x 1440) is its middle square in a pale
/// frame, so that it reads as a picture and not as a thing lying there.
fn pin_picture(w: usize, h: usize, data: &[u8]) -> Option<image::RgbaImage> {
    let bands = if w * h > 0 { data.len() / (w * h) } else { 0 };
    if !(3..=4).contains(&bands) || data.len() != w * h * bands {
        return None;
    }
    let rgba: Vec<u8> = if bands == 4 { data.to_vec() } else { data.chunks_exact(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect() };
    let whole = image::RgbaImage::from_raw(w as u32, h as u32, rgba)?;
    let (w, h) = (w as u32, h as u32);
    if w.min(h) <= 512 {
        let k = f64::from(SIDE) / f64::from(w.max(h));
        return Some(image::imageops::resize(&whole, ((f64::from(w) * k).round() as u32).max(1), ((f64::from(h) * k).round() as u32).max(1), image::imageops::FilterType::Lanczos3));
    }
    let side = w.min(h);
    let middle = image::imageops::crop_imm(&whole, (w - side) / 2, (h - side) / 2, side, side).to_image();
    const FRAME: u32 = 5;
    let inner = image::imageops::resize(&middle, SIDE - 2 * FRAME, SIDE - 2 * FRAME, image::imageops::FilterType::Lanczos3);
    // a dark line around a pale frame, as the plug-in's own drawings are outlined
    let mut out = image::RgbaImage::from_fn(SIDE, SIDE, |x, y| {
        let edge = x.min(y).min(SIDE - 1 - x).min(SIDE - 1 - y);
        image::Rgba(if edge < 2 { [30, 24, 18, 255] } else { [246, 236, 210, 255] })
    });
    image::imageops::overlay(&mut out, &inner, i64::from(FRAME), i64::from(FRAME));
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pictures_name_is_the_tables_without_its_marks() {
        assert_eq!(name_of("$UI_Item_913149.png").as_deref(), Some("ui_item_913149"));
        assert_eq!(name_of("UI_Img_ItemView_Forest_1").as_deref(), Some("ui_img_itemview_forest_1"));
        // nothing that could name a file elsewhere
        assert_eq!((name_of(""), name_of("$.png"), name_of(r"..\x.png"), name_of("a/b.png")), (None, None, None, None));
    }

    #[test]
    fn an_items_picture_is_kept_whole_and_a_landscape_as_its_middle_in_a_frame() {
        // an item's: 100 x 200, red, see-through at the top
        let item: Vec<u8> = (0..100 * 200).flat_map(|i| [255, 0, 0, if i / 100 < 50 { 0 } else { 255 }]).collect();
        let small = pin_picture(100, 200, &item).unwrap();
        assert_eq!(small.dimensions(), (32, 64));
        let near = |got: [u8; 4], want: [u8; 4]| got.iter().zip(want).all(|(g, w)| g.abs_diff(w) <= 2);
        assert!(small.get_pixel(16, 4).0[3] == 0 && near(small.get_pixel(16, 40).0, [255, 0, 0, 255]), "{:?}", small.get_pixel(16, 40));
        // a Landscape: 1920 x 1440 without see-through, green in the middle square's part, blue at its sides
        let land: Vec<u8> = (0..1920 * 1440).flat_map(|i| if (240..1680).contains(&(i % 1920)) { [0, 200, 0] } else { [0, 0, 250] }).collect();
        let framed = pin_picture(1920, 1440, &land).unwrap();
        assert_eq!(framed.dimensions(), (SIDE, SIDE));
        assert_eq!((framed.get_pixel(0, 30).0, framed.get_pixel(3, 30).0), ([30, 24, 18, 255], [246, 236, 210, 255]));
        assert!(near(framed.get_pixel(32, 32).0, [0, 200, 0, 255]) && near(framed.get_pixel(6, 6).0, [0, 200, 0, 255]), "{:?}", framed.get_pixel(6, 6));
        // not a picture
        assert!(pin_picture(10, 10, &[0; 50]).is_none() && pin_picture(0, 0, &[]).is_none());
    }

    #[test]
    fn the_rows_say_which_pictures_are_wanted() {
        let game = serde_json::json!({ "journal": [["Curio", "chest", 3000, 1, 0.0, 0.0, 0.0, [100], 0, "ui_item_913149"], ["Writings", "quest", 3000, 2, 0.0, 0.0, 0.0, [200], 7, null], ["Curio", "chest", 3000, 3, 0.0, 0.0, 0.0, [300], 0, "ui_item_913149"]] });
        assert_eq!(wanted(&game), HashSet::from(["ui_item_913149".to_string()]));
    }

    /// By hand: the pictures the installed game's Journal rows name, taken into `OW_OUT` (`OW_DATA`: the plug-in's
    /// data folder, for the rows), with how long it took.
    #[test]
    #[ignore]
    fn pictures_from_the_game() {
        let data = PathBuf::from(std::env::var("OW_DATA").unwrap());
        let out = PathBuf::from(std::env::var("OW_OUT").unwrap());
        let t = Instant::now();
        let game = crate::world::live_spots(&data).unwrap();
        println!("the game's data in {:.2} s (kept: at once; read anew after a game update: with the items' table)", t.elapsed().as_secs_f64());
        // what the two tables read for the pictures' names add to that, when the game's data is read anew
        let pm = alogs_gamedata::gamedata::find_game_data(Some(&crate::follow::player_log())).unwrap();
        let mut tables = alogs_gamedata::pmdata::PmData::open(&pm).unwrap();
        for name in ["item_data", "knowledge_assets_data"] {
            let t = Instant::now();
            let rows = tables.table(name).ok().and_then(|v| v.as_dict().map(|d| d.len())).unwrap_or(0);
            println!("  {name}: {rows} rows in {:.2} s", t.elapsed().as_secs_f64());
        }
        let want = wanted(&game);
        let rows = game["journal"].as_array().unwrap();
        println!("{} rows, {} without a picture named, {} pictures wanted", rows.len(), rows.iter().filter(|r| r[9].is_null()).count(), want.len());
        let game_data = alogs_gamedata::gamedata::find_game_data(Some(&crate::follow::player_log())).and_then(|pm| crate::scenes::Bundles::game_data(&pm)).unwrap();
        let t = Instant::now();
        let (got, all) = take(&game_data, &want, &want, &out);
        let mut left: Vec<&String> = want.iter().filter(|n| !out.join(format!("{n}.png")).is_file()).collect();
        left.sort();
        println!("{got} of {} taken in {:.1} s, every bundle looked through: {all}; not there: {left:?}", want.len(), t.elapsed().as_secs_f64());
    }

    /// By hand: the names and sizes of the game's sprites that have one of `OW_NAMES` (a|b|c, small letters) in them,
    /// looked for in every bundle by `OW_THREADS` threads (4); with `OW_OUT`, their pictures into it (never to commit).
    #[test]
    #[ignore]
    fn the_sprites_named() {
        let words: Vec<String> = std::env::var("OW_NAMES").unwrap().split('|').map(str::to_string).collect();
        let threads = std::env::var("OW_THREADS").ok().and_then(|n| n.parse().ok()).unwrap_or(4);
        let pm = alogs_gamedata::gamedata::find_game_data(Some(&crate::follow::player_log())).unwrap();
        let (mut files, downloaded) = bundles(&crate::scenes::Bundles::game_data(&pm).unwrap());
        files.extend(downloaded);
        let next = std::sync::atomic::AtomicUsize::new(0);
        std::thread::scope(|s| {
            for _ in 0..threads {
                s.spawn(|| {
                    while let Some(f) = files.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
                        let Ok(env) = Env::load(&[f]) else { continue };
                        for o in env.objects().filter(|&o| env.class_id(o) == CLASS_SPRITE).collect::<Vec<_>>() {
                            let name = env.peek_name(o).unwrap_or_default();
                            if words.iter().any(|w| name.to_lowercase().contains(w)) {
                                println!("{name} in {}", f.file_name().unwrap().to_string_lossy());
                                if let (Ok(out), Ok(img)) = (std::env::var("OW_OUT"), env.read(o).and_then(|s| env.sprite_from(o, &s)))
                                    && let Some(p) = pin_picture(img.width, img.height, &img.data)
                                {
                                    p.save(Path::new(&out).join(format!("{}.png", name.to_lowercase()))).unwrap();
                                }
                            }
                        }
                    }
                });
            }
        });
    }
}

#[cfg(test)]
mod by_hand {
    use super::*;

    /// By hand (`OW_DATA`, `OW_OUT`): the map's icons taken from the installed game as the plug-in does it, how long that and
    /// a load of each world after it take, and a sheet of each kind's picture (not the Aniimo's), a row told for each.
    #[test]
    #[ignore]
    fn icons_as_the_game_has_them() {
        let data = PathBuf::from(std::env::var("OW_DATA").unwrap());
        let game = crate::world::live_spots(&data).unwrap();
        println!("icons wanted: {}", icons(&game).len());
        let t = Instant::now();
        ensure(&data, &game);
        while !std::fs::read_to_string(home(&data).join(LOOKED)).is_ok_and(|b| b == game["build"]) {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        println!("taken in {:.1} s; not there: {:?}", t.elapsed().as_secs_f64(), icons(&game).iter().filter(|n| kept(&home(&data), n).is_none()).collect::<Vec<_>>());
        let mut sheet = tiny_skia::Pixmap::new(1280, 1024).unwrap();
        sheet.fill(tiny_skia::Color::from_rgba8(100, 100, 115, 255));
        let mut n = 0;
        for r in &crate::world::REGIONS {
            let t = Instant::now();
            let w = crate::world::kept(&data, r).unwrap();
            println!("{} loaded in {} ms", r.name, t.elapsed().as_millis());
            for w in std::iter::once(&w).chain(w.floors.iter().map(|f| &**f)) {
                let mut seen = HashSet::new();
                for p in w.pins.iter().filter(|p| p.layer != "aniimo" && p.layer != "eggs" && !p.page() && !p.boss() && !p.field_boss()) {
                    if !w.kinds[p.kind].name.is_empty() && seen.insert((p.kind, p.icon)) && (w.region.id == r.id || p.key.contains("hiding")) {
                        if let Some(i) = w.icons[p.icon].as_ref() {
                            sheet.draw_pixmap(n % 20 * 64, n / 20 * 64, i.as_ref(), &Default::default(), Default::default(), None);
                        }
                        println!("  row {} place {}: {} ({}x{})", n / 20 + 1, n % 20 + 1, w.kinds[p.kind].name, w.icons[p.icon].as_ref().map_or(0, |i| i.width()), w.icons[p.icon].as_ref().map_or(0, |i| i.height()));
                        n += 1;
                    }
                }
            }
        }
        sheet.save_png(Path::new(&std::env::var("OW_OUT").unwrap()).join("map-icons.png")).unwrap();
    }

    /// By hand (`OW_WANT`: names with commas between; `OW_OUT`): every bundle of the installed game that has a picture of
    /// that name, when its file was written, and the picture; and the row of the mark table as it is read.
    #[test]
    #[ignore]
    fn where_a_picture_is() {
        let pm = alogs_gamedata::gamedata::find_game_data(Some(&crate::follow::player_log())).unwrap();
        let game = crate::scenes::Bundles::game_data(&pm).unwrap();
        let mut data = alogs_gamedata::pmdata::PmData::open(&pm).unwrap();
        println!("{:.600}", format!("{:?}", data.table("map_mark_resource_data").map(|t| t.as_dict().and_then(|d| d.iter().next().map(|(k, v)| (k.clone(), v.clone()))))));
        let want: HashSet<String> = std::env::var("OW_WANT").unwrap().split(',').map(str::to_string).collect();
        let out = PathBuf::from(std::env::var("OW_OUT").unwrap());
        let (shipped, downloaded) = bundles(&game);
        let all: Vec<PathBuf> = shipped.into_iter().chain(downloaded).collect();
        let n = std::sync::atomic::AtomicUsize::new(0);
        std::thread::scope(|s| for part in all.chunks(all.len().div_ceil(4)) {
            let (want, out, n, game) = (&want, &out, &n, &game);
            s.spawn(move || for f in part {
                let Ok(env) = Env::load(&[f]) else { continue };
                for o in env.objects().filter(|&o| env.class_id(o) == CLASS_SPRITE).collect::<Vec<_>>() {
                    let name = env.peek_name(o).unwrap_or_default().to_lowercase();
                    if want.contains(&name) && let Ok(img) = env.read(o).and_then(|s| env.sprite_from(o, &s)) {
                        let i = n.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let when = std::fs::metadata(f).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).map_or(0.0, |d| d.as_secs_f64() / 3600.0);
                        println!("{i}: {name} {}x{} in {} written {when:.1} h ago", img.width, img.height, f.strip_prefix(game).unwrap().display());
                        if let Some(p) = pin_picture(img.width, img.height, &img.data) { p.save(out.join(format!("w{i}.png"))).unwrap(); }
                    }
                }
            });
        });
    }

    /// By hand: whether pins' pictures are the installed game's. `OW_LIST`: a line each, tab between: a kept picture's
    /// file, the game's sprite, what it is; `OW_SPRITES`: a folder the sprites are taken into. Told: how unlike the two
    /// are (0 to 255 a colour, both on grey), the most unlike first, and which sprites the game hasn't.
    #[test]
    #[ignore]
    fn pins_pictures_beside_the_games() {
        let home = PathBuf::from(std::env::var("OW_SPRITES").unwrap());
        let list = std::fs::read_to_string(std::env::var("OW_LIST").unwrap()).unwrap();
        let rows: Vec<Vec<&str>> = list.lines().map(|l| l.split('\t').collect()).collect();
        let want: HashSet<String> = rows.iter().filter_map(|r| name_of(r[1])).filter(|n| !home.join(format!("{n}.png")).is_file()).collect();
        let game = alogs_gamedata::gamedata::find_game_data(Some(&crate::follow::player_log())).and_then(|pm| crate::scenes::Bundles::game_data(&pm)).unwrap();
        if !want.is_empty() {
            println!("taken: {:?} of {}", take(&game, &want, &want, &home), want.len());
        }
        let on_grey = |f: &Path| -> Option<Vec<f32>> {
            let p = image::open(f).ok()?.to_rgba8();
            let p = image::imageops::resize(&p, 32, 32, image::imageops::FilterType::Triangle);
            Some(p.pixels().flat_map(|q| { let a = f32::from(q.0[3]) / 255.0; [0, 1, 2].map(|c| f32::from(q.0[c]) * a + 128.0 * (1.0 - a)) }).collect())
        };
        let mut told: Vec<(f32, String)> = rows.iter().map(|r| {
            let sprite = home.join(format!("{}.png", name_of(r[1]).unwrap()));
            let off = on_grey(Path::new(r[0])).zip(on_grey(&sprite)).map(|(a, b)| a.iter().zip(&b).map(|(x, y)| (x - y).abs()).sum::<f32>() / a.len() as f32);
            (off.unwrap_or(999.0), format!("{} [{}]", r[2], r[1]))
        }).collect();
        told.sort_by(|a, b| b.0.total_cmp(&a.0));
        for (off, what) in told {
            println!("{off:6.1}  {what}");
        }
    }
}
