//! The player's checklist on aniilogs.app, through aLogs (its docs/plugin-makers.md, "The player's checklist"): aLogs
//! writes what is marked there to `checklist\state.json`, this plug-in writes what the player marks to
//! `checklist\change-*.json`, and aLogs sends it with the player's own sign-in. No sign-in or UID is ever seen here.
//!
//! While it is synced the site is what counts for the pins on the checklist, with what isn't there yet on top. What was
//! marked here before the first sync goes up once, to the character then played.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// What the checklist says, for the route.
#[derive(Default)]
pub struct Site {
    on: bool,
    marked: HashSet<String>,
    /// Marked or unmarked here, and not seen on the site yet.
    waiting: HashMap<String, bool>,
    /// Made here since they were last written for aLogs.
    out: Vec<(Vec<String>, bool)>,
}

impl Site {
    /// Whether the checklist has this pin marked; None while it isn't synced (what is kept here counts then).
    pub fn marked(&self, id: &str) -> Option<bool> {
        self.on.then(|| self.waiting.get(id).copied().unwrap_or_else(|| self.marked.contains(id)))
    }

    /// Every pin the checklist has marked, what isn't on the site yet counted.
    pub fn all(&self) -> Vec<String> {
        let mut all: Vec<String> = self.marked.iter().chain(self.waiting.keys()).filter(|id| self.marked(id) == Some(true)).cloned().collect();
        all.sort();
        all.dedup();
        all
    }

    pub fn change(&mut self, ids: &[String], on: bool) {
        if self.on && !ids.is_empty() {
            self.waiting.extend(ids.iter().map(|id| (id.clone(), on)));
            self.out.push((ids.to_vec(), on));
        }
    }

    #[cfg(test)]
    pub fn test_state(&mut self, _: &str, ids: &[&str]) {
        (self.on, self.marked) = (true, ids.iter().map(|s| s.to_string()).collect());
    }

    #[cfg(test)]
    pub fn test_changes(&mut self) -> Vec<(Vec<String>, bool)> {
        std::mem::take(&mut self.out)
    }
}

#[derive(Default, Serialize, Deserialize)]
struct First {
    character: Option<String>,
    worlds: BTreeSet<String>,
}

pub struct Sync {
    dir: PathBuf,
    seen: Option<SystemTime>,
    /// aLogs' word: "ok", "signed_out", ...; empty with an aLogs that doesn't sync.
    pub state: String,
    character: Option<String>,
    /// The first character synced and the worlds whose marks from before went up to them (`synced.json`): only once.
    first: First,
    number: u64,
}

impl Sync {
    pub fn new(data: &Path) -> Sync {
        let dir = data.join("checklist");
        let _ = std::fs::create_dir_all(&dir);
        let first = std::fs::read_to_string(dir.join("synced.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        Sync { dir, seen: None, state: String::new(), character: None, first, number: 0 }
    }

    fn write(&self, name: &str, value: &Value) -> bool {
        let file = self.dir.join(name);
        let tmp = file.with_extension("tmp");
        std::fs::write(&tmp, value.to_string()).and_then(|()| std::fs::rename(&tmp, &file)).is_ok()
    }

    fn send(&mut self, character: &str, changes: &[(Vec<String>, bool)]) -> bool {
        self.number += 1;
        let of = |on: bool| changes.iter().filter(|c| c.1 == on).flat_map(|c| c.0.iter()).collect::<Vec<_>>();
        let time = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_millis());
        self.write(&format!("change-{time:014}-{:04}.json", self.number % 10_000), &json!({ "character": character, "set": of(true), "clear": of(false) }))
    }

    /// Changes written earlier that aLogs hasn't sent yet (the plug-in was closed in between).
    fn unsent(&self, character: &str) -> HashMap<String, bool> {
        let mut files: Vec<PathBuf> = std::fs::read_dir(&self.dir).into_iter().flatten().flatten().map(|e| e.path())
            .filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("change-") && n.ends_with(".json"))).collect();
        files.sort();
        let mut out = HashMap::new();
        for f in files {
            let Some(v) = std::fs::read_to_string(f).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()).filter(|v| v["character"] == character) else { continue };
            for (key, on) in [("clear", false), ("set", true)] {
                out.extend(v[key].as_array().into_iter().flatten().filter_map(Value::as_str).map(|id| (id.to_string(), on)));
            }
        }
        out
    }

    /// Whether what was marked in this world before it was ever synced is still to go up (`raise`).
    pub fn wants(&self, world: &str) -> bool {
        self.character.is_some() && self.first.character.as_ref().is_none_or(|c| Some(c) == self.character.as_ref()) && !self.first.worlds.contains(world)
    }

    /// What was marked in a world before: up to the checklist, once.
    pub fn raise(&mut self, world: &str, here: Vec<String>, site: &mut Site) {
        let Some(character) = self.character.clone() else { return };
        let up: Vec<String> = here.into_iter().filter(|id| !site.marked.contains(id) && !site.waiting.contains_key(id)).collect();
        site.change(&up, true);
        self.first.character = Some(character);
        self.first.worlds.insert(world.to_string());
        self.write("synced.json", &json!(self.first));
    }

    /// One look: what aLogs wrote is taken in and what was marked here is handed over.
    pub fn step(&mut self, on: bool, site: &mut Site) {
        if !on {
            (site.on, self.seen, self.character) = (false, None, None);
            site.out.clear();
            site.waiting.clear();
            return;
        }
        // one change a file: the newest word on a pin is the last file's
        if let Some(c) = self.character.clone() {
            for change in std::mem::take(&mut site.out) {
                self.send(&c, &[change]);
            }
        }
        let file = self.dir.join("state.json");
        let modified = std::fs::metadata(&file).and_then(|m| m.modified()).ok();
        if modified == self.seen && modified.is_some() {
            return;
        }
        let Some(state) = std::fs::read_to_string(&file).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()) else { return };
        self.seen = modified;
        self.state = state["state"].as_str().unwrap_or("").to_string();
        let (Some(character), Some(completed)) = (state["character"].as_str(), state["completed"].as_array()) else {
            // not known whose checklist it is: what is kept here counts, and nothing is handed over
            (site.on, self.character) = (false, None);
            return;
        };
        site.marked = completed.iter().filter_map(Value::as_str).map(str::to_string).collect();
        if self.character.as_deref() != Some(character) {
            site.waiting = self.unsent(character);
            self.character = Some(character.to_string());
            site.on = true;
        } else {
            // there now as they were marked here: nothing to wait for any more
            let marked = &site.marked;
            let left = self.unsent(character);
            site.waiting.retain(|id, on| marked.contains(id) != *on && left.contains_key(id));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup(name: &str) -> (Sync, Site, PathBuf) {
        let data = std::env::temp_dir().join(format!("overworld-map-sync-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        (Sync::new(&data), Site::default(), data.join("checklist"))
    }

    fn alogs_says(sync: &mut Sync, dir: &Path, state: Value) {
        std::fs::write(dir.join("state.json"), state.to_string()).unwrap();
        sync.seen = None;
    }

    fn changes(dir: &Path) -> Vec<Value> {
        let mut f: Vec<_> = std::fs::read_dir(dir).unwrap().flatten().map(|e| e.path()).filter(|p| p.file_name().unwrap().to_string_lossy().starts_with("change-")).collect();
        f.sort();
        f.iter().map(|p| { let v = serde_json::from_str(&std::fs::read_to_string(p).unwrap()).unwrap(); std::fs::remove_file(p).unwrap(); v }).collect()
    }

    #[test]
    fn what_was_marked_before_goes_up_once_to_the_first_character() {
        let (mut sync, mut site, dir) = setup("first");
        let here = || vec!["a".to_string(), "b".into()];
        sync.step(true, &mut site);
        assert!(!sync.wants("w"));
        assert_eq!(site.marked("a"), None, "no word from aLogs: what is kept here counts");
        alogs_says(&mut sync, &dir, json!({ "state": "ok", "character": "c1", "completed": ["b"] }));
        sync.step(true, &mut site);
        assert!(sync.wants("w"));
        sync.raise("w", here(), &mut site);
        assert!(!sync.wants("w") && sync.wants("another world"));
        sync.step(true, &mut site);
        assert_eq!(changes(&dir), [json!({ "character": "c1", "set": ["a"], "clear": [] })]);
        assert_eq!([site.marked("a"), site.marked("b"), site.marked("x")], [Some(true), Some(true), Some(false)]);
        // another character: theirs alone, and the marks from here don't follow
        alogs_says(&mut sync, &dir, json!({ "state": "ok", "character": "c2", "completed": ["x"] }));
        sync.step(true, &mut site);
        assert!(changes(&dir).is_empty() && !sync.wants("another world"));
        assert_eq!([site.marked("a"), site.marked("x")], [Some(false), Some(true)]);
    }

    #[test]
    fn a_mark_shows_at_once_and_the_site_has_the_last_word() {
        let (mut sync, mut site, dir) = setup("word");
        alogs_says(&mut sync, &dir, json!({ "state": "ok", "character": "c", "completed": [] }));
        sync.step(true, &mut site);
        site.change(&["a".into()], true);
        assert_eq!(site.marked("a"), Some(true));
        sync.step(true, &mut site);
        // an older answer of the site's, the change still unsent: the mark holds
        alogs_says(&mut sync, &dir, json!({ "state": "offline", "character": "c", "completed": [] }));
        sync.step(true, &mut site);
        assert_eq!(site.marked("a"), Some(true));
        // started again in between: still known from the file
        let (mut again, mut fresh) = (Sync::new(dir.parent().unwrap()), Site::default());
        again.step(true, &mut fresh);
        assert_eq!(fresh.marked("a"), Some(true));
        // sent, then unmarked on the website
        assert_eq!(changes(&dir).len(), 1);
        alogs_says(&mut sync, &dir, json!({ "state": "ok", "character": "c", "completed": [] }));
        sync.step(true, &mut site);
        assert_eq!(site.marked("a"), Some(false));
        // switched off: back to what is kept here, and nothing goes
        sync.step(false, &mut site);
        site.change(&["b".into()], true);
        sync.step(false, &mut site);
        assert!(site.marked("a").is_none() && changes(&dir).is_empty());
    }
}
