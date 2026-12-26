//! The world's pins as the game installed on this PC places them, laid over the website's lists.
//!
//! The game's own rows say where each thing is, whether it is still there and, for its map marks, what it is called;
//! the website's lists say how the site files it: its legend item, its icon and the ids on the player's checklist on
//! aniilogs.app. Every site pin is tied to the game row it was made from (by that row's id, by the coordinate key the
//! site made from its place, else the nearest one of the same sort within 2 m), each sort of row goes to the site kind
//! most of its rows went to, and then:
//! - a site pin whose row is there: kept as it is (its ids too), at the row's place;
//! - a row of such a sort the site doesn't have (new in the game): a pin like its sort's others, its key made the way
//!   the site makes it;
//! - a site pin of a kind read live whose row is gone: left out.
//!
//! Kinds the game's rows can't say (seasonal Prismana, field-boss rewards, the site's area pins) stay as the site has
//! them.

use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};

use crate::world::Region;

/// The site's kinds read from the game's rows.
pub const LIVE: [&str; 12] = ["treasure_chest", "lumin_amber", "lumin_marking", "lumin_event", "teleport", "misc", "underground_entrance", "elite_egg", "alpha_egg",
    "collect_item", "physical_reward_source", "aniimo_spawn"];
/// Of those, the ones named on the map by the game's mark (its title).
const MARKS: [&str; 5] = ["lumin_marking", "lumin_event", "teleport", "misc", "underground_entrance"];
/// A site pin's fields that hold for every thing of its sort (a sort: a map mark's config, an entity's type), the ones a
/// new thing's pin takes from another of its sort.
const SORT_WIDE: [&str; 25] = ["item_id", "display_name", "display_type_label", "marker_type", "layer_id", "map_id", "scene_id", "icon", "source_policy", "evidence_status",
    "teleport_type", "chest_tier", "chest_style", "chest_type_id", "reward_kind", "aniimo_id", "form_id", "form_key", "form_name", "form_label", "species_name", "source_kind",
    "source_map_id", "special_type", "special_badge_icon"];
/// Metres: a site pin and a game row this near are the same thing.
const NEAR: f64 = 2.0;

/// A thing of the game's: `[source, id, sort, x, z, height, name, sandbox]`, source "m" a map mark (sort its markConfigId) or
/// the entity's subType (sort its idInType); x and z the game's metres.
pub fn read_scene(pm: &mut alogs_gamedata::pmdata::PmData, text: Option<&alogs_gamedata::gamedata::GameText>, scene: i64) -> Vec<Value> {
    use alogs_pyval::Value as V;
    let int = |v: &V| v.as_i64().or_else(|| v.as_str()?.trim().parse().ok());
    let num = |v: &V, i: i64| v.as_dict().and_then(|d| d.get(&V::Int(i))).and_then(V::as_f64);
    let say = |v: &V| -> String {
        let (Some(t), Some(id)) = (text, int(v)) else { return String::new() };
        let s = t.en(&V::Int(id)).unwrap_or_default();
        plain(&s)
    };
    let round = |v: f64| (v * 100.0).round() / 100.0;
    let mut out = Vec::new();
    // what an entity of a sort is called: its chest's or gatherable's name
    let names = |table: &str, pm: &mut alogs_gamedata::pmdata::PmData| -> HashMap<i64, i64> {
        pm.table(table).ok().and_then(|t| t.as_dict().map(|d| d.iter().filter_map(|(k, v)| Some((int(k)?, int(v.get("name"))?))).collect())).unwrap_or_default()
    };
    let chest_names = names("chest_data", pm);
    let collect_names = names("collect_item_data", pm);
    if let Ok(marks) = pm.table(&format!("Scene.{scene}.scene_mark_point_data")) {
        for (k, m) in marks.as_dict().into_iter().flat_map(|d| d.iter()) {
            let p = m.get("markPosition");
            let (Some(id), Some(x), Some(h), Some(z)) = (int(k), num(p, 1), num(p, 2), num(p, 3)) else { continue };
            let mut name = say(m.get("infoTitle"));
            if name.is_empty() {
                name = say(m.get("infoTitleNot"));
            }
            out.push(json!(["m", id, int(m.get("markConfigId")).unwrap_or(0), round(x), round(z), round(h), name, int(m.get("sandboxId")).unwrap_or(0)]));
        }
    }
    if let Ok(ents) = pm.table(&format!("Scene.{scene}.scene_entity_data")) {
        for (k, e) in ents.as_dict().into_iter().flat_map(|d| d.iter()) {
            let Some(sub) = e.get("subType").as_str().filter(|s| ["Chest", "CollectItem", "Puppet", "EnvObject"].contains(s)) else { continue };
            let p = e.get("position");
            let (Some(id), Some(x), Some(h), Some(z)) = (int(k), num(p, 1), num(p, 2), num(p, 3)) else { continue };
            let sort = int(e.get("idInType")).unwrap_or(0);
            let name = match sub {
                "Chest" => chest_names.get(&sort).map(|n| say(&V::Int(*n))).unwrap_or_default(),
                "CollectItem" => collect_names.get(&sort).map(|n| say(&V::Int(*n))).unwrap_or_default(),
                _ => String::new(),
            };
            out.push(json!([sub, id, sort, round(x), round(z), round(h), name, int(e.get("sandboxId")).unwrap_or(0)]));
        }
    }
    out
}

/// The icon the game's map has for each of its shops (marks of sort 16 and 35, world.rs `service`): `[x, z, picture]` (the
/// picture's name as pictures.rs keeps it).
pub fn shops(pm: &mut alogs_gamedata::pmdata::PmData, scene: i64) -> Vec<Value> {
    use alogs_pyval::Value as V;
    let num = |v: &V, i: i64| v.as_dict().and_then(|d| d.get(&V::Int(i))).and_then(V::as_f64);
    let Ok(marks) = pm.table(&format!("Scene.{scene}.scene_mark_point_data")) else { return vec![] };
    marks.as_dict().into_iter().flat_map(|d| d.iter()).filter(|(_, m)| [16, 35].contains(&m.get("markConfigId").as_i64().unwrap_or(0))).filter_map(|(_, m)| {
        let p = m.get("markPosition");
        Some(json!([num(p, 1)?, num(p, 3)?, crate::pictures::name_of(m.get("POIIcon").as_str()?)?]))
    }).collect()
}

/// The picture the game has for each sort of thing on the map: `{ "marks": { sort: picture }, "collect": { sort: picture } }`
/// (pictures.rs names). A mark has two, before the player had it and after; a pin wears the second, as on the map of who
/// has been everywhere, but for a Bloom and a Pathfinder: theirs is the first, for one not faced yet (the second is a
/// rematch's, the coloured one).
pub fn icons(pm: &mut alogs_gamedata::pmdata::PmData) -> Value {
    use alogs_pyval::Value as V;
    const FIRST: [i64; 4] = [10410, 10510, 10511, 10512];
    // (a boss's is a frame its face goes in, world.rs boss_icons; a shop's is its own, `shops`)
    const NOT: [i64; 3] = [10304, 16, 35];
    let int = |v: &V| v.as_i64().or_else(|| v.as_str()?.trim().parse().ok());
    let name = |v: &V| crate::pictures::name_of(v.as_str()?);
    let rows = |pm: &mut alogs_gamedata::pmdata::PmData, table: &str, of: &dyn Fn(i64, &V) -> Option<String>| -> Value {
        let t = pm.table(table).ok();
        t.as_ref().and_then(|t| t.as_dict()).into_iter().flat_map(|d| d.iter()).filter_map(|(k, v)| { let k = int(k)?; Some((k.to_string(), Value::from(of(k, v)?))) }).collect::<serde_json::Map<_, _>>().into()
    };
    let marks = rows(pm, "map_mark_resource_data", &|sort, r| {
        // (its first look: some have more, for a time of the year)
        let r = r.as_dict()?.iter().map(|(_, r)| r).find(|r| r.as_dict().is_some())?;
        (!NOT.contains(&sort)).then(|| name(r.get(if FIRST.contains(&sort) { "iconUnknow" } else { "icon" })))?
    });
    json!({ "marks": marks, "collect": rows(pm, "collect_item_data", &|_, r| name(r.get("icon"))) })
}

/// Letters that take no room and show nothing: where a word may or may not break, how letters join. The game puts them
/// into its texts (2,700 English ones since 24 Dec 2026, "CP" + U+2060 + ":"), and a name with one in it is not the name
/// a prompt is read as.
pub fn unseen(c: char) -> bool {
    matches!(c, '\u{200b}' | '\u{200c}' | '\u{200d}' | '\u{2060}' | '\u{feff}' | '\u{ad}')
}

/// The game's text without its style tags and the letters nobody sees. (Korean writes titles in the same brackets,
/// "<별밤의 싹크랩>": what is in them is no tag when it doesn't begin as one.)
pub fn plain(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(c) = rest.chars().next() {
        let after = &rest[c.len_utf8()..];
        if c == '<' && after.starts_with(|c: char| c.is_ascii_alphabetic() || c == '/' || c == '#') && let Some(end) = after.find('>') {
            rest = &after[end + 1..];
            continue;
        }
        if !unseen(c) {
            out.push(c);
        }
        rest = after;
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[derive(Clone, Debug)]
struct Thing {
    src: String,
    id: i64,
    sort: i64,
    x: f64,
    z: f64,
    h: f64,
    name: String,
    /// The game's sandbox it belongs to: a Lumin puzzle and the Amber it gives share one.
    sandbox: i64,
}

impl Thing {
    fn of(v: &Value) -> Option<Thing> {
        Some(Thing { src: v[0].as_str()?.to_string(), id: v[1].as_i64()?, sort: v[2].as_i64()?, x: v[3].as_f64()?, z: v[4].as_f64()?, h: v[5].as_f64()?, name: v[6].as_str().unwrap_or("").to_string(), sandbox: v[7].as_i64().unwrap_or(0) })
    }

    fn mark(&self) -> bool {
        self.src == "m"
    }
}

/// How the site writes a place in a coordinate key (its builder's `CURRENT_` keys): "N" for below zero, two decimals.
pub(crate) fn current(v: f64) -> String {
    let s = format!("{:.2}", v.abs()).replace('.', "_");
    if v < 0.0 { format!("N{s}") } else { s }
}

/// The padded one (its overworld rewards): N or P, four digits, two decimals.
fn padded(v: f64) -> String {
    let a = format!("{:07.2}", v.abs()).replace('.', "_");
    format!("{}{a}", if v < 0.0 { 'N' } else { 'P' })
}

/// Its `MAPCOORDINATE_` keys: whole metres, half away from zero, four digits.
fn whole(v: f64) -> String {
    let r = if v >= 0.0 { (v + 0.5).floor() } else { (v - 0.5).ceil() } as i64;
    if r < 0 { format!("-{:04}", -r) } else { format!("{r:04}") }
}

/// A key for a thing at (x, z), written as `like` is (the site's key of another of its sort): `off` is added to the
/// game's metres first (Whisperwake's map frame, which some of the site's keys use).
fn key_like(like: &str, scene: &str, t: &Thing, off: (f64, f64)) -> String {
    let (x, z) = (t.x + off.0, t.z + off.1);
    if like.starts_with("MAPCOORDINATE_") {
        format!("MAPCOORDINATE_{}_{}", whole(x), whole(z))
    } else if like.starts_with("ENTITY_") {
        format!("ENTITY_{scene}_{}", t.id)
    } else if like.starts_with("CURRENT_") && (like.contains("_P") || like.starts_with("CURRENT_N0") || like.starts_with("CURRENT_P")) {
        format!("CURRENT_{}_{}", padded(x), padded(z))
    } else {
        format!("CURRENT_{}_{}", current(x), current(z))
    }
}

/// The frames the site writes a scene's places in: the game's metres, and for Whisperwake also its map's (game x +
/// 2048, game z - 2048; the site's lumin-routes.js says so).
fn frames(scene: &str) -> &'static [(f64, f64)] {
    if scene == "3003" { &[(0.0, 0.0), (2048.0, -2048.0)] } else { &[(0.0, 0.0)] }
}

/// Where a scene's places are in the site's own numbers (Whisperwake: its map frame), from the game's metres.
pub(crate) fn site_frame(scene: i64, (x, z): (f64, f64)) -> (f64, f64) {
    if scene == 3003 { (x + 2048.0, z - 2048.0) } else { (x, z) }
}

/// How a site pin's key would be written from a thing, in each of the site's ways.
fn keys_of(scene: &str, t: &Thing) -> Vec<String> {
    let mut out = Vec::new();
    for &off in frames(scene) {
        for like in ["CURRENT_1", "CURRENT_P", "MAPCOORDINATE_", "ENTITY_"] {
            out.push(key_like(like, scene, t, off));
        }
    }
    out
}

/// Where a kind's things come from: the game's map marks ("m"), or its entities of a subType.
fn sources(kind: &str) -> &'static [&'static str] {
    match kind {
        "treasure_chest" | "elite_egg" | "alpha_egg" => &["Chest"],
        // an Amber's chest, or a map mark of its own where the chest isn't
        "lumin_amber" => &["Chest", "m"],
        "collect_item" => &["CollectItem"],
        "physical_reward_source" => &["EnvObject"],
        "aniimo_spawn" => &["Puppet"],
        _ => &["m"],
    }
}

/// Per site kind: what was found, for the by-hand comparison.
#[derive(Default, Debug, Clone)]
pub struct Tally {
    pub site: usize,
    pub live: usize,
    /// Site pins tied to a game row: by its id, by its key, by the nearest within 2 m.
    pub by_id: usize,
    pub by_key: usize,
    pub by_near: usize,
    /// Of those tied, how many lie more than 2 m from where the site has them (moved in the game).
    pub moved: usize,
    /// Tied, and the key the site gave is the one its row's place makes now.
    pub same_key: usize,
    /// Tied, and its name is the game's.
    pub same_name: usize,
    /// Site pins with no row (gone from the game): left out.
    pub missing: usize,
    /// Rows of the kind the site lacks: newer than the site's list (added), or older (the site's choice: not added).
    pub added: usize,
    pub older: usize,
    /// More than a fifth of the site's pins of the kind have no row: the game's data isn't read right (a reader that
    /// can't make sense of a table, a changed format), so the kind is left as the site has it.
    pub kept_site: bool,
    pub missing_list: Vec<String>,
    pub added_list: Vec<String>,
    pub older_list: Vec<String>,
}

/// The site's pins for `region` with the kinds in LIVE read from the game's `things` (that scene's), on art `w` x `h`.
/// The site's data is changed in place; the tally says, kind by kind, how the two compared.
///
/// The site leaves some of the game's rows out on purpose, by rules of its own (an NPC's Aniimo, a quest's chest, the
/// same mark three times...). `left_out`: the rows it lacked when this list was first laid over the game (`row_id`);
/// a row the site lacks that isn't one of them came with a later game update, and is added. None: this is that first
/// time, and only rows newer than every one the list knows are added (the game hands out its ids in blocks that grow,
/// so one above them all came after the list; one in an older block can't be told from the site's choice), and those we
/// had added ourselves to an earlier list made from the same game (`ours`): that the site wrote its list anew says nothing
/// of them.
///
/// Returned: the tally; the rows this list lacks now; and the Lumin puzzles and Ambers that are one find (`amber:`
/// completion ids, both ways): a puzzle and the Amber it gives are in one sandbox of the game's. That is the game's own
/// tie; on Breezy Plains it gives exactly the site's 54 links (lumin-routes.js) that weren't hand-made, and no others.
pub fn merge(data: &mut Value, things: &[Value], region: &Region, w: f64, h: f64, left_out: Option<&HashSet<String>>, ours: &HashSet<String>) -> Merged {
    let things: Vec<Thing> = things.iter().filter_map(Thing::of).collect();
    let scene = region.scene.to_string();
    let metre = region.metre;
    let at = |t: &Thing| { let (x, y) = region.to_art((t.x, t.z)); (x / w, y / h) };
    let spawns: Vec<Value> = data["spawns"].as_array().cloned().unwrap_or_default();
    let place = |s: &Value| -> Option<(f64, f64)> { Some((s["normalized"]["x"].as_f64()? * w, s["normalized"]["y"].as_f64()? * h)) };
    // the things by id and by key, and on a grid of 8 m for the nearest
    let mut by_id: HashMap<i64, Vec<usize>> = HashMap::new();
    let mut by_key: HashMap<String, Vec<usize>> = HashMap::new();
    let cell = 8.0;
    let mut grid: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    for (i, t) in things.iter().enumerate() {
        by_id.entry(t.id).or_default().push(i);
        for k in keys_of(&scene, t) {
            by_key.entry(k).or_default().push(i);
        }
        grid.entry(((t.x / cell).floor() as i64, (t.z / cell).floor() as i64)).or_default().push(i);
    }
    let live_kind = |s: &Value| -> Option<String> {
        let t = s["marker_type"].as_str()?;
        if !LIVE.contains(&t) || s["scene_id"].as_str().is_some_and(|sc| sc != scene) {
            return None;
        }
        // the site's own reading of what lies about loose (`world::repeats`): rows of chests and of other sorts than the
        // kind's, which aren't read here; taken for gone, all but 4 of 262 were left out (26 Dec 2026)
        if crate::world::repeats(s) {
            return None;
        }
        // the same without that mark, since the site knows of 136 that they are taken once (26 Dec 2026): a chest's row,
        // shown as what is in it
        if ["collect_item", "physical_reward_source"].contains(&t) && s["chest_type_id"].is_string() {
            return None;
        }
        // an event's chests are put there by the server: no thing of the game's data is one
        if s["item_id"].as_str().is_some_and(|i| i.starts_with("event_chest:")) {
            return None;
        }
        // Aniimo: those the site places by their entity only (its seasonal and boss ones are its own)
        if t == "aniimo_spawn" && !s["coordinate_key"].as_str().is_some_and(|k| k.starts_with("ENTITY_")) {
            return None;
        }
        Some(t.to_string())
    };
    // 1. each site pin of a live kind tied to its thing: by id, by key, by the nearest; of its kind's sources only
    let mut tie: Vec<Option<(usize, u8)>> = vec![None; spawns.len()];
    let mut used: HashSet<usize> = HashSet::new();
    for pass in 0..3u8 {
        for (n, s) in spawns.iter().enumerate() {
            let Some(kind) = live_kind(s) else { continue };
            if tie[n].is_some() {
                continue;
            }
            let from = sources(&kind);
            let fits = |i: &usize| !used.contains(i) && from.contains(&things[*i].src.as_str());
            // a row of another thing than the pin's: another sort than its item (a gatherable's item is its sort), so
            // two gatherables side by side don't take each other's (names say less: the site files some under its own)
            let item = s["item_id"].as_str().and_then(|i| i.parse::<i64>().ok());
            let other = |t: &Thing| u8::from(item.is_some_and(|i| i != t.sort));
            let rank = |t: &Thing| (other(t), from.iter().position(|s| *s == t.src).unwrap_or(9));
            // the pin's own thing first, then the kind's first source
            let first = |l: &[usize]| -> Option<usize> { l.iter().copied().filter(fits).min_by_key(|&i| rank(&things[i])) };
            let found = match pass {
                0 => {
                    let rid = s["source_record_id"].as_str().map(str::to_string).or_else(|| s["source_record_id"].as_i64().map(|i| i.to_string()))
                        .or_else(|| s["coordinate_key"].as_str().and_then(|k| k.strip_prefix(&format!("ENTITY_{scene}_"))).map(str::to_string));
                    rid.and_then(|r| r.parse::<i64>().ok()).and_then(|id| by_id.get(&id)).and_then(|l| first(l))
                }
                // a key in whole metres (MAPCOORDINATE_) doesn't tie: two things may share it, and one made from an
                // older place may be another's now; the pin's own place says
                1 => s["coordinate_key"].as_str().filter(|k| !k.starts_with("MAPCOORDINATE_")).and_then(|k| by_key.get(k)).and_then(|l| first(l)),
                _ => {
                    let Some((px, py)) = place(s) else { continue };
                    let (gx, gz) = region.to_game((px, py));
                    let (cx, cz) = ((gx / cell).floor() as i64, (gz / cell).floor() as i64);
                    let mut best: Option<((u8, usize), f64, usize)> = None;
                    for dx in -1..=1 {
                        for dz in -1..=1 {
                            for &i in grid.get(&(cx + dx, cz + dz)).into_iter().flatten().filter(|i| fits(i)) {
                                let t = &things[i];
                                let d = (t.x - gx).hypot(t.z - gz);
                                let r = rank(t);
                                if d <= NEAR && best.is_none_or(|(br, bd, _)| (r, d) < (br, bd)) {
                                    best = Some((r, d, i));
                                }
                            }
                        }
                    }
                    best.map(|b| b.2)
                }
            };
            if let Some(i) = found {
                used.insert(i);
                tie[n] = Some((i, pass));
            }
        }
    }
    // 2. each sort of thing goes to the kind most of its tied pins are
    let sort_of = |t: &Thing| (t.src.clone(), t.sort);
    let mut votes: HashMap<(String, i64), BTreeMap<String, usize>> = HashMap::new();
    for (n, s) in spawns.iter().enumerate() {
        if let (Some((i, _)), Some(kind)) = (tie[n], live_kind(s)) {
            *votes.entry(sort_of(&things[i])).or_default().entry(kind).or_default() += 1;
        }
    }
    let owner: HashMap<(String, i64), String> = votes.iter().map(|(k, v)| (k.clone(), v.iter().max_by_key(|(_, c)| **c).map(|(k, _)| k.clone()).unwrap())).collect();
    // a pin each sort's new things are made like: the sort's commonest legend item, its first pin
    let mut like: HashMap<(String, i64), usize> = HashMap::new();
    {
        let mut items: HashMap<(String, i64), BTreeMap<String, (usize, usize)>> = HashMap::new();
        for (n, s) in spawns.iter().enumerate() {
            let (Some((i, _)), Some(kind)) = (tie[n], live_kind(s)) else { continue };
            let sort = sort_of(&things[i]);
            if owner.get(&sort) != Some(&kind) {
                continue;
            }
            let e = items.entry(sort).or_default().entry(s["item_id"].as_str().unwrap_or("").to_string()).or_insert((0, n));
            e.0 += 1;
        }
        for (sort, v) in items {
            if let Some((_, (_, n))) = v.into_iter().max_by_key(|(_, (c, _))| *c) {
                like.insert(sort, n);
            }
        }
    }
    let mut tallies: BTreeMap<String, Tally> = BTreeMap::new();
    for (n, s) in spawns.iter().enumerate() {
        let Some(kind) = live_kind(s) else { continue };
        let t = tallies.entry(kind).or_default();
        t.site += 1;
        let Some((i, pass)) = tie[n] else {
            t.missing += 1;
            t.missing_list.push(format!("{} {} {}", s["item_id"].as_str().unwrap_or(""), s["coordinate_key"].as_str().unwrap_or(""), s["display_name"].as_str().unwrap_or("")));
            continue;
        };
        let th = &things[i];
        match pass {
            0 => t.by_id += 1,
            1 => t.by_key += 1,
            _ => t.by_near += 1,
        }
        if let Some((px, py)) = place(s) {
            let (ax, ay) = region.to_art((th.x, th.z));
            if (ax - px).hypot(ay - py) > NEAR * metre {
                t.moved += 1;
            }
        }
        let key = s["coordinate_key"].as_str().unwrap_or("");
        if frames(&scene).iter().any(|&off| key == key_like(key, &scene, th, off)) {
            t.same_key += 1;
        }
        if !th.name.is_empty() && s["display_name"].as_str().is_some_and(|d| d.trim() == th.name) {
            t.same_name += 1;
        }
    }
    for t in tallies.values_mut() {
        t.kept_site = t.missing * 5 > t.site;
    }
    let untrusted: HashSet<String> = tallies.iter().filter(|(_, t)| t.kept_site).map(|(k, _)| k.clone()).collect();
    let trusted = |kind: &str| !untrusted.contains(kind);
    // names: the site's stay (it files some under its own: "Runaway Amber: Mountain Chase" for the game's "Mountain
    // Chase"); a new mark takes the game's, other new things their sort's
    let rename = |kind: &str, s: &mut Value, th: &Thing| {
        if !th.name.is_empty() && s["display_type_label"] != "Lumin Marking" && MARKS.contains(&kind) {
            s["display_name"] = json!(th.name);
        }
    };
    // the site's own numbers for a place (x, y), where a pin has them: moved with it, in the frame they were in
    let site_xy = |s: &mut Value, th: &Thing| {
        let (Some(sx), Some(sy)) = (s["x"].as_f64(), s["y"].as_f64()) else { return };
        let Some(off) = frames(&scene).iter().copied().min_by(|a, b| (sx - th.x - a.0).hypot(sy - th.z - a.1).total_cmp(&(sx - th.x - b.0).hypot(sy - th.z - b.1))) else { return };
        let (nx, ny) = (((th.x + off.0) * 100.0).round() / 100.0, ((th.z + off.1) * 100.0).round() / 100.0);
        if (nx - sx).abs() > 0.005 || (ny - sy).abs() > 0.005 {
            s["x"] = json!(nx);
            s["y"] = json!(ny);
        }
    };
    let mut lacks: HashSet<String> = HashSet::new();
    let mut added: HashSet<String> = HashSet::new();
    // the newest row the site's list knows
    let newest = used.iter().map(|&i| things[i].id).max().unwrap_or(i64::MAX);
    // the Lumin pins by the game's sandbox: (the pin, an Amber)
    let mut lumin: HashMap<i64, Vec<(usize, bool)>> = HashMap::new();
    let mut note_lumin = |kind: &str, n: usize, th: &Thing| {
        if th.sandbox != 0 && ["lumin_amber", "lumin_event", "lumin_marking"].contains(&kind) {
            lumin.entry(th.sandbox).or_default().push((n, kind == "lumin_amber"));
        }
    };
    // 3. the new list: the site's pins of a live kind at their thing's place, without the gone ones; then the new things
    let mut out: Vec<Value> = Vec::with_capacity(spawns.len());
    for (n, s) in spawns.iter().enumerate() {
        let Some(kind) = live_kind(s).filter(|k| trusted(k)) else {
            out.push(s.clone());
            continue;
        };
        let Some((i, _)) = tie[n] else { continue };
        let th = &things[i];
        let mut s = s.clone();
        let (nx, ny) = at(th);
        s["normalized"] = json!({ "x": nx, "y": ny });
        s["height_y"] = json!(th.h);
        site_xy(&mut s, th);
        note_lumin(&kind, out.len(), th);
        out.push(s);
    }
    for (i, th) in things.iter().enumerate() {
        if used.contains(&i) {
            continue;
        }
        let sort = sort_of(th);
        let (Some(kind), Some(&n)) = (owner.get(&sort), like.get(&sort)) else { continue };
        if !trusted(kind) {
            continue;
        }
        // a map mark that is a chest's or an Amber's own mark, where that entity is: the entity's pin is it
        if th.mark() && !MARKS.contains(&kind.as_str()) && things.iter().any(|o| !o.mark() && owner.get(&sort_of(o)) == Some(kind) && (o.x - th.x).hypot(o.z - th.z) <= NEAR) {
            continue;
        }
        let t = tallies.entry(kind.clone()).or_default();
        let line = format!("{} {} {} ({:.1}, {:.1}) {}", th.src, th.id, th.sort, th.x, th.z, th.name);
        let new = match left_out {
            Some(l) => !l.contains(&row_id(th)),
            None => th.id > newest || ours.contains(&row_id(th)),
        };
        if !new {
            lacks.insert(row_id(th));
            t.older += 1;
            t.older_list.push(line);
            continue;
        }
        t.added += 1;
        added.insert(row_id(th));
        t.added_list.push(line);
        let mut s = spawns[n].clone();
        // its key as its sort's others are written, in their frame
        let like_key = s["coordinate_key"].as_str().unwrap_or("").to_string();
        let off = tie[n].and_then(|(ti, _)| frames(&scene).iter().copied().find(|&off| key_like(&like_key, &scene, &things[ti], off) == like_key)).unwrap_or((0.0, 0.0));
        let (nx, ny) = at(th);
        // its place in the site's own numbers, in the frame its sort's other pins use
        let xy = tie[n].and_then(|(ti, _)| {
            let (sx, sy) = (s["x"].as_f64()?, s["y"].as_f64()?);
            let o = &things[ti];
            frames(&scene).iter().copied().min_by(|a, b| ((sx - o.x - a.0).hypot(sy - o.z - a.1)).total_cmp(&(sx - o.x - b.0).hypot(sy - o.z - b.1)))
        });
        // only what holds for the whole sort (the other pin's ids, times, text, area and details are its own)
        if let Some(o) = s.as_object_mut() {
            o.retain(|k, _| SORT_WIDE.contains(&k.as_str()));
        }
        if let Some(off) = xy {
            s["x"] = json!(((th.x + off.0) * 100.0).round() / 100.0);
            s["y"] = json!(((th.z + off.1) * 100.0).round() / 100.0);
        }
        s["coordinate_key"] = json!(key_like(&like_key, &scene, th, off));
        s["normalized"] = json!({ "x": nx, "y": ny });
        s["height_y"] = json!(th.h);
        s["source_record_id"] = json!(th.id.to_string());
        rename(kind, &mut s, th);
        note_lumin(kind, out.len(), th);
        out.push(s);
    }
    for t in tallies.values_mut() {
        t.live = if t.kept_site { t.site } else { t.site - t.missing + t.added };
    }
    let mut links: Vec<(String, String)> = Vec::new();
    for pins in lumin.values() {
        for &(a, _) in pins.iter().filter(|p| p.1) {
            for &(p, _) in pins.iter().filter(|p| !p.1) {
                let (Some(x), Some(y)) = (crate::world::check_id(&out[a], None, &HashSet::new()), crate::world::check_id(&out[p], None, &HashSet::new())) else { continue };
                links.push((x.clone(), y.clone()));
                links.push((y, x));
            }
        }
    }
    data["spawns"] = Value::Array(out);
    Merged { tallies, lacks, added, links }
}

/// What merge found: see there.
pub struct Merged {
    pub tallies: BTreeMap<String, Tally>,
    pub lacks: HashSet<String>,
    /// The rows given a pin of ours, the site's list having none.
    pub added: HashSet<String>,
    pub links: Vec<(String, String)>,
}

/// A row's own name across map marks and entities (a chest and its mark share an id).
fn row_id(t: &Thing) -> String {
    format!("{}:{}", if t.mark() { "m" } else { "e" }, t.id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_nobody_sees_are_no_part_of_a_name() {
        for c in ['\u{200b}', '\u{200c}', '\u{200d}', '\u{2060}', '\u{feff}', '\u{ad}'] {
            assert_eq!(plain(&format!("{c}<b>Coral{c}</b> Br{c}anch{c}")), "Coral Branch", "U+{:04X}", c as u32);
        }
        assert_eq!(plain("<별밤의 싹크랩> <color=#fff>전시</color>하기 < 3"), "<별밤의 싹크랩> 전시하기 < 3");
        assert_eq!(plain("Pathfinder's Caf\u{e9} - 2"), "Pathfinder's Caf\u{e9} - 2");
    }

    /// Two gatherables at one rounded place each keep their own row (not the other's place), and a site name stays.
    #[test]
    fn two_things_at_one_key_keep_their_own() {
        let r = &crate::world::REGIONS[0];
        let (w, h) = (4256.0, 3264.0);
        let norm = |x: f64, z: f64| { let (a, b) = r.to_art((x, z)); json!({ "x": a / w, "y": b / h }) };
        let pin = |item: &str, name: &str, x: f64, z: f64| json!({ "item_id": item, "display_name": name, "marker_type": "collect_item", "scene_id": "3000", "coordinate_key": "MAPCOORDINATE_0010_0010", "x": x, "y": z, "normalized": norm(x, z) });
        let daisy = |key: &str, x: f64| json!({ "item_id": "14001", "display_name": "Sunny Daisy", "marker_type": "collect_item", "scene_id": "3000", "coordinate_key": key, "x": x, "y": 100.0, "normalized": norm(x, 100.0) });
        let mut data = json!({ "spawns": [pin("14004", "Red Cap", 10.2, 10.2), pin("14005", "Orange Cap", 10.4, 9.8),
            { "item_id": "current-poi-10413", "display_name": "Runaway Amber: Mountain Chase", "marker_type": "lumin_event", "scene_id": "3000", "coordinate_key": "CURRENT_50_00_50_00", "normalized": norm(50.0, 50.0) }] });
        // the game's rows in the other order, a little moved
        let things = vec![json!(["CollectItem", 2, 14005, 10.45, 9.8, 0.0, "Orange Cap", 0]), json!(["CollectItem", 1, 14004, 10.25, 10.2, 0.0, "Red Cap", 0]),
            json!(["m", 3, 10413, 50.0, 50.0, 0.0, "Mountain Chase", 0]),
            // two daisies whose site keys (made from older places) are each the other's now
            json!(["CollectItem", 4, 14001, 16.5, 100.0, 0.0, "Sunny Daisy", 0]), json!(["CollectItem", 5, 14001, 18.09, 100.0, 0.0, "Sunny Daisy", 0])];
        data["spawns"].as_array_mut().unwrap().extend([daisy("MAPCOORDINATE_0016_0100", 16.5), daisy("MAPCOORDINATE_0017_0100", 18.09)]);
        merge(&mut data, &things, r, w, h, None, &HashSet::new());
        let s = data["spawns"].as_array().unwrap();
        assert_eq!((s[3]["x"].as_f64(), s[4]["x"].as_f64()), (Some(16.5), Some(18.09)));
        assert_eq!((s[0]["display_name"].as_str(), s[0]["x"].as_f64(), s[0]["normalized"].clone()), (Some("Red Cap"), Some(10.25), norm(10.25, 10.2)));
        assert_eq!((s[1]["display_name"].as_str(), s[1]["x"].as_f64(), s[1]["normalized"].clone()), (Some("Orange Cap"), Some(10.45), norm(10.45, 9.8)));
        assert_eq!(s[2]["display_name"], "Runaway Amber: Mountain Chase");
    }

    /// What the site says lies about loose is not looked for among the game's rows: it stays where the site has it, though
    /// no row is its, and takes no other pin's.
    #[test]
    fn a_loose_thing_of_the_sites_stays() {
        let r = &crate::world::REGIONS[0];
        let (w, h) = (4256.0, 3264.0);
        let norm = |x: f64| { let (a, b) = r.to_art((x, 0.0)); json!({ "x": a / w, "y": b / h }) };
        let pin = |item: &str, key: &str, x: f64, loose: bool| json!({ "item_id": item, "marker_type": "collect_item", "layer_id": "items", "scene_id": "3000", "map_id": "country-of-time", "coordinate_key": key, "normalized": norm(x), "icon": "a.png", "repeats_each_run": loose });
        let mut data = json!({ "spawns": [pin("item:400010", "S", 10.5, true), pin("14004", "R", 10.0, false), pin("14004", "gone", 90.0, false)] });
        for x in 0..12 { data["spawns"].as_array_mut().unwrap().push(pin("14004", &format!("m{x}"), 200.0 + 10.0 * f64::from(x), false)); }
        let mut things = vec![json!(["CollectItem", 1, 14004, 10.6, 0.0, 0.0, "Red Cap", 0])];
        things.extend((0..12).map(|x| json!(["CollectItem", 2 + x, 14004, 200.0 + 10.0 * f64::from(x), 0.0, 0.0, "Red Cap", 0])));
        merge(&mut data, &things, r, w, h, None, &HashSet::new());
        let s = data["spawns"].as_array().unwrap();
        assert_eq!((s.len(), s[0]["normalized"].clone(), s[1]["normalized"].clone()), (14, norm(10.5), norm(10.6)));
        let (world, _, _) = crate::world::take_pins(&data, w, h, &HashSet::new());
        let loose = &world[0];
        assert!(loose.check.is_none() && loose.stays() && world[1].check.is_some() && !world[1].stays(), "nothing to mark at it");
        data["spawns"][0]["respawn_seconds"] = json!(900);
        let back = crate::world::take_pins(&data, w, h, &HashSet::new()).0.swap_remove(0);
        assert!(back.check.is_none() && !back.stays() && back.respawns(), "marked until it is back");
        // taken once, as the site knows by now: no such mark on it, only the chest it is of
        let mut once = pin("15011", "T", 10.5, false);
        once["chest_type_id"] = json!("19017");
        let mut data = json!({ "spawns": [once, pin("14004", "R", 10.0, false)] });
        for x in 0..12 { data["spawns"].as_array_mut().unwrap().push(pin("14004", &format!("m{x}"), 200.0 + 10.0 * f64::from(x), false)); }
        let merged = merge(&mut data, &things, r, w, h, None, &HashSet::new());
        let s = data["spawns"].as_array().unwrap();
        assert_eq!((s.len(), s[0]["normalized"].clone(), s[1]["normalized"].clone(), merged.added.len()), (14, norm(10.5), norm(10.6), 0), "its place, and the Red Cap's row for the Red Cap");
        let (world, _, _) = crate::world::take_pins(&data, w, h, &HashSet::new());
        assert!(world[0].check.is_some() && !world[0].stays() && !world[0].respawns(), "found once");
    }

    /// A Lumin Marking and the Amber in its sandbox are one find; an Amber of another sandbox isn't.
    #[test]
    fn a_puzzle_and_its_amber_are_one_find() {
        let r = &crate::world::REGIONS[0];
        let (w, h) = (4256.0, 3264.0);
        let norm = |x: f64, z: f64| { let (a, b) = r.to_art((x, z)); json!({ "x": a / w, "y": b / h }) };
        let pin = |kind: &str, item: &str, key: &str, x: f64| json!({ "item_id": item, "marker_type": kind, "scene_id": "3000", "map_id": "country-of-time", "coordinate_key": key, "normalized": norm(x, 0.0) });
        let mut data = json!({ "spawns": [pin("lumin_marking", "current-poi-10401", "M", 0.0), pin("lumin_amber", "current-poi-10505", "A", 20.0), pin("lumin_amber", "current-poi-10505", "B", 40.0)] });
        let things = vec![json!(["m", 1, 10401, 0.0, 0.0, 0.0, "", 7]), json!(["Chest", 2, 11042, 20.0, 0.0, 0.0, "", 7]), json!(["Chest", 3, 11042, 40.0, 0.0, 0.0, "", 8])];
        let links = merge(&mut data, &things, r, w, h, None, &HashSet::new()).links;
        assert_eq!(links, [("amber:overworld:country-of-time:3000:A:collected".to_string(), "amber:lumin_marking:country-of-time:3000:M:collected".to_string()),
            ("amber:lumin_marking:country-of-time:3000:M:collected".to_string(), "amber:overworld:country-of-time:3000:A:collected".to_string())]);
    }

    #[test]
    fn keys_are_written_as_the_site_writes_them() {
        let t = Thing { src: "Chest".into(), id: 7, sort: 1, x: -18.87, z: 775.25, h: 0.0, name: String::new(), sandbox: 0 };
        assert_eq!(key_like("CURRENT_N0018_87_P0775_25", "3000", &t, (0.0, 0.0)), "CURRENT_N0018_87_P0775_25");
        assert_eq!(key_like("CURRENT_N2_70_599_47", "3000", &t, (0.0, 0.0)), "CURRENT_N18_87_775_25");
        assert_eq!(key_like("MAPCOORDINATE_-0058_1751", "3000", &Thing { x: -58.07, z: 1751.41, ..t.clone() }, (0.0, 0.0)), "MAPCOORDINATE_-0058_1751");
        assert_eq!(key_like("ENTITY_3000_1", "3000", &t, (0.0, 0.0)), "ENTITY_3000_7");
        assert_eq!(whole(-0.5), "-0001");
        // Whisperwake's chests are keyed in its map's frame
        assert_eq!(key_like("CURRENT_1873_60_N1219_65", "3003", &Thing { x: -174.4, z: 828.35, ..t.clone() }, frames("3003")[1]), "CURRENT_1873_60_N1219_65");
        assert_eq!(plain("<color=#fff>Lumin</color>  Marking"), "Lumin Marking");
    }

    /// A site pin is moved to its thing's place; one gone is dropped; a new one of a known sort is added like the
    /// others, one the site left out isn't; the first time, none is added.
    #[test]
    fn site_pins_follow_the_game() {
        let r = &crate::world::REGIONS[0];
        let (w, h) = (4256.0, 3264.0);
        let norm = |x: f64, z: f64| { let (a, b) = r.to_art((x, z)); json!({ "x": a / w, "y": b / h }) };
        let mut data = json!({ "spawns": [
            { "item_id": "chest:treasure", "marker_type": "treasure_chest", "scene_id": "3000", "coordinate_key": "CURRENT_10_00_10_00", "source_record_id": "1", "normalized": norm(10.0, 10.0), "display_name": "Chest" },
            { "item_id": "chest:treasure", "marker_type": "treasure_chest", "scene_id": "3000", "coordinate_key": "CURRENT_50_00_50_00", "source_record_id": "2", "normalized": norm(50.0, 50.0), "display_name": "Chest" },
            { "item_id": "x", "marker_type": "item_pickup", "scene_id": "3000", "coordinate_key": "COVERAGE_1", "normalized": norm(0.0, 0.0) }] });
        // three more that stay where they are (with one of five gone, the game's data is still believed)
        for i in 4..7 {
            data["spawns"].as_array_mut().unwrap().push(json!({ "item_id": "chest:treasure", "marker_type": "treasure_chest", "scene_id": "3000", "coordinate_key": format!("K{i}"), "source_record_id": i.to_string(), "normalized": norm(f64::from(i) * 100.0, 0.0) }));
        }
        let things = vec![json!(["Chest", 1, 11001, 11.0, 10.0, 5.0, "Chest"]), json!(["Chest", 10, 11001, 90.0, -20.0, 6.0, "Chest"]), json!(["Chest", 0, 11001, 300.0, 300.0, 6.0, "Chest"]),
            json!(["Chest", 4, 11001, 400.0, 0.0, 0.0, "Chest"]), json!(["Chest", 5, 11001, 500.0, 0.0, 0.0, "Chest"]), json!(["Chest", 6, 11001, 600.0, 0.0, 0.0, "Chest"])];
        // the first time: 10 is newer than all the site knows (1, 4, 5, 6), so added; 0 is older, the site's choice
        // unless it was ours before the site wrote its list anew
        let again = merge(&mut data.clone(), &things, r, w, h, None, &HashSet::from(["e:0".to_string()]));
        assert_eq!((again.lacks.len(), again.added), (0, HashSet::from(["e:0".to_string(), "e:10".to_string()])));
        let first = merge(&mut data.clone(), &things, r, w, h, None, &HashSet::new());
        assert_eq!((first.lacks, first.tallies["treasure_chest"].added), (HashSet::from(["e:0".to_string()]), 1));
        let t = merge(&mut data, &things, r, w, h, Some(&HashSet::from(["e:0".to_string()])), &HashSet::new()).tallies;
        let s = data["spawns"].as_array().unwrap();
        assert_eq!(s.len(), 6);
        assert_eq!(s[0]["coordinate_key"], "CURRENT_10_00_10_00");
        assert_eq!(s[0]["height_y"], 5.0);
        assert_eq!(s[1]["marker_type"], "item_pickup");
        assert_eq!((s[5]["coordinate_key"].as_str(), s[5]["source_record_id"].as_str()), (Some("CURRENT_90_00_N20_00"), Some("10")));
        let c = &t["treasure_chest"];
        assert_eq!((c.site, c.by_id, c.missing, c.added, c.older, c.live, c.kept_site), (5, 4, 1, 1, 1, 5, false));
        // half of them gone: the game's data isn't read right, the site's pins stay
        let mut data2 = json!({ "spawns": (0..4).map(|i| json!({ "item_id": "chest:treasure", "marker_type": "treasure_chest", "scene_id": "3000", "coordinate_key": format!("K{i}"), "source_record_id": i.to_string(), "normalized": norm(f64::from(i) * 40.0, 0.0) })).collect::<Vec<_>>() });
        let m = merge(&mut data2, &[json!(["Chest", 0, 11001, 0.0, 0.0, 0.0, ""]), json!(["Chest", 1, 11001, 40.0, 0.0, 0.0, ""])], r, w, h, None, &HashSet::new());
        assert!(m.tallies["treasure_chest"].kept_site);
        assert_eq!(data2["spawns"].as_array().unwrap().len(), 4);
    }
}
