//! What an update of the game brought: its data as it is now beside what it was when last read (world.rs, live_spots),
//! told on the plug-in's page and in the log. Updates often add things nobody announces. More of what the game had
//! already gets its pins by itself (live.rs); a new kind of thing, or a new world, has no picture, name or checklist
//! of ours yet, so someone has to hear of it.

use serde_json::{Value, json};
use std::collections::{BTreeMap, HashSet};
use std::path::Path;
use std::sync::Mutex;

/// The updates told, the latest first (as many as KEPT). None: not looked for yet.
static TOLD: Mutex<Option<Value>> = Mutex::new(None);
const KEPT: usize = 3;

/// A row of the game's things (live.rs, read_scene).
struct Row<'a> {
    src: &'a str,
    id: i64,
    sort: i64,
    name: &'a str,
}

fn rows<'a>(game: &'a Value, scene: &str) -> Vec<Row<'a>> {
    game["scenes"][scene]["things"].as_array().into_iter().flatten()
        .filter_map(|t| Some(Row { src: t[0].as_str()?, id: t[1].as_i64()?, sort: t[2].as_i64()?, name: t[6].as_str().unwrap_or("").trim() })).collect()
}

/// What `new` has that `old` had not, and the other way round. None where there is nothing to tell, or nothing that can
/// be told: a world either of them could not be read in says nothing (else all of it would be new, or gone).
pub fn compare(old: &Value, new: &Value, when: u64) -> Option<Value> {
    let scenes: Vec<&crate::world::Region> = crate::world::REGIONS.iter().collect();
    // the sorts the game had, in any world: one it had on Breezy Plains is not new on Whisperwake
    let had: HashSet<(&str, i64)> = scenes.iter().flat_map(|r| rows(old, &r.scene.to_string())).map(|r| (r.src, r.sort)).collect();
    // by world and name: how many things, and how many map marks (a chest has a mark of its own: one thing)
    type Count<'a> = BTreeMap<(&'a str, String), (usize, usize)>;
    let (mut kinds, mut more, mut gone) = (Count::new(), Count::new(), Count::new());
    let mut creatures: HashSet<i64> = HashSet::new();
    let mut scenery: HashSet<i64> = HashSet::new();
    for r in scenes {
        let scene = r.scene.to_string();
        let (was, now) = (rows(old, &scene), rows(new, &scene));
        let key = |t: &Row| (t.src == "m", t.id);
        let (before, after): (HashSet<_>, HashSet<_>) = (was.iter().map(key).collect(), now.iter().map(key).collect());
        // (half of it gone is a table that can't be read any more, not an update)
        if before.is_empty() || after.is_empty() || before.intersection(&after).count() * 2 < before.len() {
            continue;
        }
        let add = |to: &mut Count<'static>, t: &Row| {
            // (stumps, pots and shells have only their prompt for a name)
            let name = if t.name.eq_ignore_ascii_case("pick up") { "Small “Pick up” finds" } else { t.name };
            let n = to.entry((r.name, name.to_string())).or_default();
            if t.src == "m" { n.1 += 1 } else { n.0 += 1 }
        };
        for t in now.iter().filter(|t| !before.contains(&key(t))) {
            let fresh = !had.contains(&(t.src, t.sort));
            match t.src {
                "Puppet" if fresh => { creatures.insert(t.sort); }
                "EnvObject" if fresh => { scenery.insert(t.sort); }
                // (a thing without a name is the game's own workings)
                "m" | "Chest" | "CollectItem" if !t.name.is_empty() => add(if fresh { &mut kinds } else { &mut more }, t),
                _ => {}
            }
        }
        for t in was.iter().filter(|t| !after.contains(&key(t)) && ["m", "Chest", "CollectItem"].contains(&t.src) && !t.name.is_empty()) {
            add(&mut gone, t);
        }
    }
    let worlds: Vec<i64> = match (old["worlds"].as_array(), new["worlds"].as_array()) {
        (Some(o), Some(n)) if !o.is_empty() => n.iter().filter(|w| !o.contains(w)).filter_map(Value::as_i64).collect(),
        _ => vec![],
    };
    if kinds.is_empty() && more.is_empty() && gone.is_empty() && worlds.is_empty() && creatures.is_empty() {
        return None;
    }
    let list = |c: Count| -> Value {
        let mut l: Vec<_> = c.into_iter().map(|((world, name), (things, marks))| (things.max(marks), name, world)).collect();
        l.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        l.into_iter().map(|(n, name, world)| json!([name, world, n])).collect()
    };
    Some(json!({ "when": when, "from": old["build"], "to": new["build"], "kinds": list(kinds), "more": list(more), "gone": list(gone), "worlds": worlds, "creatures": creatures.len(), "scenery": scenery.len() }))
}

/// The scenes of the game's that are a world to walk about in: those whose map takes many sorts of marks (Breezy Plains
/// 31, Whisperwake Isles 29; caves, matches and rooms 0 to 5). Copies of a world for a party have a longer number.
pub fn worlds(scene_data: &alogs_pyval::Value) -> Vec<i64> {
    let mut all: Vec<i64> = scene_data.as_dict().into_iter().flat_map(|d| d.iter()).filter(|(_, s)| s.get("allowedPoiTypes").as_dict().is_some_and(|d| d.len() >= 10))
        .filter_map(|(k, _)| k.as_i64().or_else(|| k.as_str()?.parse().ok())).filter(|k| *k < 10_000).collect();
    all.sort_unstable();
    all
}

/// The game's data was read anew: what is new in it is kept beside it and told.
pub fn read_anew(maps: &Path, old: &Value, new: &Value) {
    // (the same data read again by a newer version of ours is no update)
    if old["build"] == new["build"] {
        return;
    }
    let when = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let Some(found) = compare(old, new, when) else {
        crate::proof::line("the game was updated: nothing new on its maps");
        return;
    };
    crate::proof::line(&format!("the game was updated: {}", in_words(&found)));
    let mut told = TOLD.lock().unwrap();
    let before = told.take().unwrap_or_else(|| kept(maps));
    let all: Vec<Value> = std::iter::once(found).chain(before.as_array().into_iter().flatten().filter(|n| n["to"] != new["build"]).cloned()).take(KEPT).collect();
    let _ = crate::world::whole(&maps.join("news.json"), json!(all).to_string().as_bytes());
    *told = Some(json!(all));
}

/// Said in the log: all of it.
fn in_words(n: &Value) -> String {
    let list = |k: &str| n[k].as_array().into_iter().flatten().map(|r| format!("{} x{} ({})", r[0].as_str().unwrap_or(""), r[2], r[1].as_str().unwrap_or(""))).collect::<Vec<_>>().join(", ");
    let or_none = |s: String| if s.is_empty() { "none".to_string() } else { s };
    format!("new kinds: {}; more of: {}; gone: {}; new worlds: {}; new sorts of Aniimo and characters {}, of scenery {}",
        or_none(list("kinds")), or_none(list("more")), or_none(list("gone")), n["worlds"], n["creatures"], n["scenery"])
}

fn kept(maps: &Path) -> Value {
    std::fs::read(maps.join("news.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).filter(Value::is_array).unwrap_or_else(|| json!([]))
}

/// What the page shows: the last updates that brought something.
pub fn told(maps: &Path) -> Value {
    TOLD.lock().unwrap().get_or_insert_with(|| kept(maps)).clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn game(build: &str, plains: Vec<Value>, isles: Vec<Value>, worlds: Value) -> Value {
        json!({ "build": build, "worlds": worlds, "scenes": { "3000": { "things": plains }, "3003": { "things": isles } } })
    }

    fn row(src: &str, id: i64, sort: i64, name: &str) -> Value {
        json!([src, id, sort, 0.0, 0.0, 0.0, name, 0])
    }

    #[test]
    fn an_update_is_told() {
        let isles = vec![row("Chest", 1, 11001, "Chest"), row("m", 1, 10506, "Chest"), row("CollectItem", 2, 14010, "Coral Branch"), row("CollectItem", 3, 14010, "Coral Branch")];
        let plains = vec![row("CollectItem", 9, 14001, "Sunny Daisy")];
        let old = game("a", plains.clone(), isles.clone(), json!([3000, 3003]));
        assert!(compare(&old, &old, 0).is_none(), "nothing changed");
        let mut now = isles.clone();
        now.remove(3);
        // a chest and its mark; a plant the plains had already; a new plant, twice; the game's own workings
        now.extend([row("Chest", 4, 11001, "Chest"), row("m", 4, 10506, "Chest"), row("CollectItem", 5, 14001, "Sunny Daisy"), row("CollectItem", 6, 4010139, "Sweetheart Mochi"),
            row("CollectItem", 7, 4010139, "Sweetheart Mochi"), row("m", 8, 77, ""), row("Puppet", 10, 5, ""), row("EnvObject", 11, 6, ""), row("Chest", 12, 11001, "Pick Up"), row("Chest", 13, 11001, "Pick up")]);
        let n = compare(&old, &game("b", plains.clone(), now, json!([3000, 3003, 3010])), 0).unwrap();
        assert_eq!(n["kinds"], json!([["Sweetheart Mochi", "Whisperwake Isles", 2]]));
        assert_eq!(n["more"], json!([["Small “Pick up” finds", "Whisperwake Isles", 2], ["Chest", "Whisperwake Isles", 1], ["Sunny Daisy", "Whisperwake Isles", 1]]));
        assert_eq!(n["gone"], json!([["Coral Branch", "Whisperwake Isles", 1]]));
        assert_eq!((&n["worlds"], &n["creatures"], &n["scenery"]), (&json!([3010]), &json!(1), &json!(1)));
        // a world that can't be read, before or now, says nothing; nor worlds never noted
        assert!(compare(&game("a", vec![], vec![], Value::Null), &old, 0).is_none());
        assert!(compare(&old, &game("b", plains, vec![], json!([])), 0).is_none());
    }

    /// By hand: a real update, from two folders of the game's tables as JSON (`OW_OLD`, `OW_NEW`; `text\en.json` and
    /// `tables\` in each): what would be told of it.
    #[test]
    #[ignore]
    fn a_real_update() {
        let of = |var: &str| {
            let dir = std::path::PathBuf::from(std::env::var(var).unwrap());
            let read = |p: &str| -> Value { std::fs::read(dir.join(p)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default() };
            let text: std::collections::HashMap<String, Value> = serde_json::from_value(read(r"text\en.json")).unwrap_or_default();
            let say = |v: &Value| text.get(&v.to_string()).and_then(Value::as_str).unwrap_or("").to_string();
            let (chests, plants) = (read(r"tables\chest_data.json"), read(r"tables\collect_item_data.json"));
            let mut scenes = serde_json::Map::new();
            for s in ["3000", "3003", "501"] {
                let mut things = vec![];
                for (id, m) in read(&format!(r"tables\Scene.{s}.scene_mark_point_data.json")).as_object().into_iter().flatten() {
                    let name = Some(say(&m["infoTitle"])).filter(|n| !n.is_empty()).unwrap_or_else(|| say(&m["infoTitleNot"]));
                    things.push(row("m", id.parse().unwrap(), m["markConfigId"].as_i64().unwrap_or(0), &name));
                }
                for (id, e) in read(&format!(r"tables\Scene.{s}.scene_entity_data.json")).as_object().into_iter().flatten() {
                    let (sub, sort) = (e["subType"].as_str().unwrap_or(""), e["idInType"].as_i64().unwrap_or(0));
                    let name = match sub { "Chest" => say(&chests[sort.to_string()]["name"]), "CollectItem" => say(&plants[sort.to_string()]["name"]), "Puppet" | "EnvObject" => String::new(), _ => continue };
                    things.push(row(sub, id.parse().unwrap(), sort, &name));
                }
                scenes.insert(s.into(), json!({ "things": things }));
            }
            let worlds: Vec<i64> = read(r"tables\scene_data.json").as_object().into_iter().flatten().filter(|(_, s)| s["allowedPoiTypes"].as_object().is_some_and(|d| d.len() >= 10)).filter_map(|(k, _)| k.parse().ok()).filter(|k| *k < 10_000).collect();
            json!({ "build": dir.file_name().unwrap().to_string_lossy(), "scenes": scenes, "worlds": worlds })
        };
        let (old, new) = (of("OW_OLD"), of("OW_NEW"));
        println!("worlds {} -> {}", old["worlds"], new["worlds"]);
        println!("{}", compare(&old, &new, 0).map_or("nothing".into(), |n| in_words(&n)));
    }
}
