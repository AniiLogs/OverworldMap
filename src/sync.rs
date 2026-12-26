//! The player's checklist on aniilogs.app, through aLogs (its docs/plugin-makers.md, "The player's checklist"): aLogs
//! writes what is marked there to `checklist\state.json`, this plug-in writes what the player marks to
//! `checklist\change-*.json`, and aLogs sends it with the player's own sign-in. No sign-in or UID is ever seen here.
//!
//! While it is synced the site is what counts for the pins on the checklist, with what isn't there yet on top. What was
//! marked here before the first sync goes up once, to the character then played. What is marked while it isn't synced
//! (signed out, no character known yet, switched off) waits in `checklist\later.json` for the character played last.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::RwLock;
use std::time::SystemTime;

/// The ids finds were on the checklist by before, by those they have now (world.rs `old_ids`), of every map read so far.
static OLDS: RwLock<BTreeMap<String, Vec<String>>> = RwLock::new(BTreeMap::new());

/// A map's: what is marked under an old id is marked, a new mark goes under the id of now, and one taken off is off under
/// all of them.
pub fn were(olds: HashMap<String, Vec<String>>) {
    if !olds.is_empty() {
        let mut all = OLDS.write().unwrap_or_else(|e| e.into_inner());
        for (id, olds) in olds {
            let of = all.entry(id).or_default();
            of.extend(olds.into_iter().filter(|o| !of.contains(o)).collect::<Vec<_>>());
        }
    }
}

/// The ids a mark may go up under: of what is found once, by the map it is on, and how often this changed. What comes back by
/// itself is no matter for the checklist (the owner's rule, 26 Dec 2026), whatever an older version or an older list of the
/// site's took it for.
static ONCE: RwLock<(u64, BTreeMap<String, HashSet<String>>)> = RwLock::new((0, BTreeMap::new()));

pub fn once(map: &str, ids: HashSet<String>) {
    let mut all = ONCE.write().unwrap_or_else(|e| e.into_inner());
    if all.1.get(map) != Some(&ids) {
        all.0 += 1;
        all.1.insert(map.into(), ids);
    }
}

/// Whether this map's were told of yet.
pub fn knows(map: &str) -> bool {
    ONCE.read().unwrap_or_else(|e| e.into_inner()).1.contains_key(map)
}

fn once_changed() -> u64 {
    ONCE.read().unwrap_or_else(|e| e.into_inner()).0
}

/// The id of now of something found once, by that or one of before.
fn id_now(id: &str) -> Option<String> {
    let all = ONCE.read().unwrap_or_else(|e| e.into_inner());
    let is = |id: &str| all.1.values().any(|ids| ids.contains(id));
    if is(id) {
        return Some(id.into());
    }
    OLDS.read().unwrap_or_else(|e| e.into_inner()).iter().find(|(now, olds)| olds.iter().any(|o| o == id) && is(now)).map(|(now, _)| now.clone())
}

fn olds_of<T>(id: &str, with: impl FnOnce(&[String]) -> T) -> T {
    with(OLDS.read().unwrap_or_else(|e| e.into_inner()).get(id).map_or(&[][..], Vec::as_slice))
}

/// What the checklist says, for the route.
#[derive(Default)]
pub struct Site {
    on: bool,
    marked: HashSet<String>,
    /// Marked or unmarked here, and not seen on the site yet.
    waiting: HashMap<String, bool>,
    /// Made here since they were last written for aLogs.
    out: Vec<(Vec<String>, bool)>,
    /// Made here while it isn't synced: they go up once it is. (Until 0.5.12 they never did, and as the site is what
    /// counts then, they looked forgotten: 7 marks of the owner's, 23 Dec 2026.)
    later: Vec<(Vec<String>, bool)>,
    /// The checklist was reset while it isn't synced: what waits is dropped, the site's stays.
    dropped: bool,
}

impl Site {
    /// The whole checklist was reset here (`Route::reset_all`).
    pub fn reset(&mut self) {
        let ids = self.all();
        self.later.clear();
        self.dropped = !self.on;
        if self.on {
            self.change(&ids, false);
        }
    }


    /// Whether the checklist has this pin marked; None while it isn't synced (what is kept here counts then).
    pub fn marked(&self, id: &str) -> Option<bool> {
        let is = |id: &str| self.waiting.get(id).copied().unwrap_or_else(|| self.marked.contains(id));
        self.on.then(|| is(id) || !self.waiting.contains_key(id) && olds_of(id, |olds| olds.iter().any(|o| is(o))))
    }

    /// Every pin the checklist has marked, what isn't on the site yet counted.
    pub fn all(&self) -> Vec<String> {
        let mut all: Vec<String> = self.marked.iter().chain(self.waiting.keys()).filter(|id| self.marked(id) == Some(true)).cloned().collect();
        all.sort();
        all.dedup();
        all
    }

    pub fn change(&mut self, ids: &[String], on: bool) {
        if ids.is_empty() {
            return;
        }
        let mut ids = ids.to_vec();
        if !on {
            let olds: Vec<String> = ids.iter().flat_map(|id| olds_of(id, <[String]>::to_vec)).filter(|o| !ids.contains(o)).collect();
            ids.extend(olds);
        }
        if self.on {
            self.waiting.extend(ids.iter().map(|id| (id.clone(), on)));
            self.out.push((ids, on));
        } else {
            self.later.push((ids, on));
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
    /// The character synced last.
    #[serde(default)]
    last: Option<String>,
}

/// What waits for each character: its pins, marked or not.
type Later = BTreeMap<String, BTreeMap<String, bool>>;

pub struct Sync {
    dir: PathBuf,
    seen: Option<SystemTime>,
    /// aLogs' word: "ok", "signed_out", ...; empty with an aLogs that doesn't sync.
    pub state: String,
    character: Option<String>,
    /// The first character synced and the worlds whose marks from before went up to them (`synced.json`): only once.
    first: First,
    number: u64,
    /// Which of `once` what waits was looked at with.
    looked: u64,
    /// A mark of the synced character's waits for a map that has it to be read.
    pub waits: bool,
}

impl Sync {
    pub fn new(data: &Path) -> Sync {
        let dir = data.join("checklist");
        let _ = std::fs::create_dir_all(&dir);
        let first = std::fs::read_to_string(dir.join("synced.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        Sync { dir, seen: None, state: String::new(), character: None, first, number: 0, looked: 0, waits: false }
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

    fn later(&self) -> Later {
        std::fs::read_to_string(self.dir.join("later.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
    }

    /// What was marked while nothing is synced: kept for the character played last. (Before the first sync of all there
    /// is none, and `raise` takes everything up.)
    fn keep(&mut self, site: &mut Site) {
        if !site.dropped && site.later.is_empty() {
            return;
        }
        let Some(of) = self.first.last.clone().or_else(|| self.first.character.clone()) else {
            (site.dropped, site.later) = (false, vec![]);
            return;
        };
        let mut all = self.later();
        let mine = all.entry(of).or_default();
        if site.dropped {
            mine.clear();
        }
        for (ids, on) in &site.later {
            // a mark that still waits, taken back: as if it had never been. (As a clear it would take off what the player had
            // ticked on the site.) Its ids of before go with it
            let back: Vec<&String> = ids.iter().filter(|id| !on && mine.get(*id) == Some(&true)).collect();
            for id in ids {
                if back.contains(&id) {
                    mine.remove(id);
                } else if !back.iter().any(|b| olds_of(b, |olds| olds.contains(id))) {
                    mine.insert(id.clone(), *on);
                }
            }
        }
        if self.write("later.json", &json!(all)) {
            (site.dropped, site.later) = (false, vec![]);
        }
    }

    /// The character is known again, or another map was read: what waited for it goes up. A mark of a thing that no map read so
    /// far has as found once waits on.
    fn catch_up(&mut self, character: &str, site: &mut Site) {
        if self.first.last.as_deref() != Some(character) {
            self.first.last = Some(character.to_string());
            self.write("synced.json", &json!(self.first));
        }
        let mut all = self.later();
        self.looked = once_changed();
        self.waits = false;
        let Some(waits) = all.remove(character) else { return };
        let (mut mine, mut on_wait) = (BTreeMap::new(), BTreeMap::new());
        for (id, on) in waits {
            match id_now(&id) {
                Some(now) if on => { mine.insert(now, true); }
                None if on => { on_wait.insert(id, true); }
                _ => { mine.entry(id).or_insert(false); }
            }
        }
        self.waits = !on_wait.is_empty();
        if mine.is_empty() {
            return;
        }
        if !on_wait.is_empty() {
            all.insert(character.into(), on_wait);
        }
        let of = |on: bool| mine.iter().filter(|m| *m.1 == on).map(|m| m.0.clone()).collect::<Vec<_>>();
        // (written for aLogs first: only then not kept here any more)
        if self.send(character, &[(of(true), true), (of(false), false)]) {
            self.write("later.json", &json!(all));
            site.waiting.extend(mine);
        }
    }

    /// The character whose checklist marks go to: the one synced, or the last one that was.
    pub fn who(&self) -> Option<&str> {
        self.first.last.as_deref().or(self.first.character.as_deref())
    }

    /// Whether the marks kept on this PC are the synced character's own: those of the first one synced here.
    pub fn own(&self) -> bool {
        self.character.is_some() && self.character == self.first.character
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
    pub fn step(&mut self, on: bool, site: &mut Site) -> Vec<String> {
        if !on {
            let out = std::mem::take(&mut site.out);
            site.later.splice(0..0, out);
            (site.on, self.seen, self.character) = (false, None, None);
            site.waiting.clear();
            self.keep(site);
            return vec![];
        }
        // one change a file: the newest word on a pin is the last file's
        if let Some(c) = self.character.clone() {
            for change in std::mem::take(&mut site.out) {
                self.send(&c, &[change]);
            }
            if self.looked != once_changed() {
                self.catch_up(&c, site);
            }
        }
        self.keep(site);
        let file = self.dir.join("state.json");
        let modified = std::fs::metadata(&file).and_then(|m| m.modified()).ok();
        if modified == self.seen && modified.is_some() {
            return vec![];
        }
        let Some(state) = std::fs::read_to_string(&file).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()) else { return vec![] };
        self.seen = modified;
        self.state = state["state"].as_str().unwrap_or("").to_string();
        let (Some(character), Some(completed)) = (state["character"].as_str(), state["completed"].as_array()) else {
            // not known whose checklist it is: what is kept here counts, and nothing is handed over
            (site.on, self.character) = (false, None);
            return vec![];
        };
        let was = std::mem::replace(&mut site.marked, completed.iter().filter_map(Value::as_str).map(str::to_string).collect());
        if self.character.as_deref() != Some(character) {
            site.waiting = self.unsent(character);
            self.character = Some(character.to_string());
            site.on = true;
            self.catch_up(character, site);
            vec![]
        } else {
            // (what was marked here waits for the site: that is no news)
            let new = site.marked.iter().filter(|id| !was.contains(*id) && site.waiting.get(*id) != Some(&true)).cloned().collect();
            // there now as they were marked here: nothing to wait for any more
            let marked = &site.marked;
            let left = self.unsent(character);
            site.waiting.retain(|id, on| marked.contains(id) != *on && left.contains_key(id));
            new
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
        once("word", ["a", "b"].map(String::from).into());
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
        // on again: what was marked meanwhile goes up
        sync.raise("w", vec![], &mut site);
        sync.step(true, &mut site);
        sync.raise("w", vec![], &mut site);
        assert_eq!(site.marked("b"), Some(true));
    }

    /// What is told as marked on the site is what is new there: not the whole checklist as it is first read, nor what was
    /// marked here and has come back from it.
    #[test]
    fn what_the_site_brings_is_told_once() {
        let (mut sync, mut site, dir) = setup("brings");
        let says = |sync: &mut Sync, site: &mut Site, ids: Value| {
            alogs_says(sync, &dir, json!({"state": "ok", "character": "a", "completed": ids}));
            sync.step(true, site)
        };
        assert!(says(&mut sync, &mut site, json!(["one"])).is_empty());
        site.change(&["mine".to_string()], true);
        assert!(sync.step(true, &mut site).is_empty());
        assert_eq!(says(&mut sync, &mut site, json!(["one", "mine", "theirs"])), ["theirs"]);
        assert!(says(&mut sync, &mut site, json!(["one", "mine", "theirs"])).is_empty());
    }

    #[test]
    fn what_is_marked_while_nobody_is_known_goes_up_later() {
        let (mut sync, mut site, dir) = setup("later");
        let ok = |has: Value, who: &str| json!({ "state": "ok", "character": who, "completed": has });
        alogs_says(&mut sync, &dir, ok(json!(["x"]), "c1"));
        sync.step(true, &mut site);
        sync.raise("w", vec![], &mut site);
        once("later", ["a", "b", "x"].map(String::from).into());
        // signed out (or aLogs' developer mode): marked, one taken back, one that was marked before
        alogs_says(&mut sync, &dir, json!({ "state": "signed_out", "character": null }));
        sync.step(true, &mut site);
        for (id, on) in [("a", true), ("b", true), ("b", false), ("x", false)] {
            site.change(&[id.into()], on);
        }
        sync.step(true, &mut site);
        assert!(changes(&dir).is_empty() && site.marked("a").is_none());
        // started again, and another character first: nothing of it is theirs
        let (mut sync, mut site) = (Sync::new(dir.parent().unwrap()), Site::default());
        alogs_says(&mut sync, &dir, ok(json!([]), "c2"));
        sync.step(true, &mut site);
        assert!(changes(&dir).is_empty() && site.marked("a") == Some(false) && !sync.own());
        // then the one it was marked for: there at once, and handed to aLogs, once
        alogs_says(&mut sync, &dir, ok(json!(["x"]), "c1"));
        sync.step(true, &mut site);
        assert_eq!(["a", "b", "x"].map(|id| site.marked(id)), [Some(true), Some(false), Some(false)]);
        assert!(sync.own());
        assert_eq!(changes(&dir), [json!({ "character": "c1", "set": ["a"], "clear": ["x"] })]);
        let (mut again, mut fresh) = (Sync::new(dir.parent().unwrap()), Site::default());
        again.step(true, &mut fresh);
        assert!(changes(&dir).is_empty());
    }

    /// What waits goes up once a map says that it is found once: never what comes back, by whatever version it was put there,
    /// and by its id of now.
    #[test]
    fn what_waits_goes_up_only_if_it_is_found_once() {
        let (mut sync, mut site, dir) = setup("once");
        sync.first.last = Some("c".into());
        std::fs::write(dir.join("later.json"), json!({ "c": { "once-egg": true, "once-daisy": true, "once-page-before": true, "once-off": false }, "d": { "once-egg": true } }).to_string()).unwrap();
        alogs_says(&mut sync, &dir, json!({ "state": "ok", "character": "c", "completed": [] }));
        sync.step(true, &mut site);
        assert_eq!(changes(&dir), [json!({ "character": "c", "set": [], "clear": ["once-off"] })]);
        // the maps are read
        were([("once-page".to_string(), vec!["once-page-before".to_string()])].into());
        once("once", ["once-egg", "once-page"].map(String::from).into());
        sync.step(true, &mut site);
        assert_eq!(changes(&dir), [json!({ "character": "c", "set": ["once-egg", "once-page"], "clear": [] })]);
        assert_eq!([site.marked("once-egg"), site.marked("once-daisy")], [Some(true), Some(false)]);
        let left: Value = serde_json::from_str(&std::fs::read_to_string(dir.join("later.json")).unwrap()).unwrap();
        assert_eq!(left, json!({ "c": { "once-daisy": true }, "d": { "once-egg": true } }));
        sync.step(true, &mut site);
        assert!(changes(&dir).is_empty());
    }

    /// Marked while signed out and taken back again, at once or after a restart: what the player has on the site stays, by its
    /// ids of before too. One they mark as not done is cleared there.
    #[test]
    fn a_waiting_mark_taken_back_clears_nothing_on_the_site() {
        let (mut sync, mut site, dir) = setup("back");
        once("back", ["back-1", "back-2", "back-3"].map(String::from).into());
        were([("back-2".to_string(), vec!["back-2-old".to_string()])].into());
        sync.first.last = Some("c".into());
        sync.step(true, &mut site);
        for (id, on) in [("back-1", true), ("back-1", false), ("back-2", true), ("back-3", false)] {
            site.change(&[id.into()], on);
        }
        sync.step(true, &mut site);
        let (mut sync, mut site) = (Sync::new(dir.parent().unwrap()), Site::default());
        sync.first.last = Some("c".into());
        site.change(&["back-2".into()], false);
        sync.step(true, &mut site);
        alogs_says(&mut sync, &dir, json!({ "state": "ok", "character": "c", "completed": ["back-1", "back-2-old", "back-3"] }));
        sync.step(true, &mut site);
        assert_eq!(changes(&dir), [json!({ "character": "c", "set": [], "clear": ["back-3"] })]);
        assert_eq!(["back-1", "back-2", "back-3"].map(|id| site.marked(id)), [Some(true), Some(true), Some(false)]);
    }

    /// Marked before the site gave the find another id: marked still. Taken off, it is off under both; marked anew, it goes
    /// up under the one of now only.
    #[test]
    fn a_find_marked_by_an_old_id_is_marked() {
        let (mut sync, mut site, dir) = setup("olds");
        were([("olds-now".to_string(), vec!["olds-before".to_string(), "olds-first".into()])].into());
        alogs_says(&mut sync, &dir, json!({ "state": "ok", "character": "c", "completed": ["olds-first"] }));
        sync.step(true, &mut site);
        assert_eq!([site.marked("olds-now"), site.marked("olds-other")], [Some(true), Some(false)]);
        site.change(&["olds-now".into()], false);
        assert_eq!(site.marked("olds-now"), Some(false));
        sync.step(true, &mut site);
        assert_eq!(changes(&dir), [json!({ "character": "c", "set": [], "clear": ["olds-now", "olds-before", "olds-first"] })]);
        site.change(&["olds-now".into()], true);
        sync.step(true, &mut site);
        assert_eq!(changes(&dir), [json!({ "character": "c", "set": ["olds-now"], "clear": [] })]);
        assert_eq!(site.marked("olds-now"), Some(true));
        // taken off with nobody signed in: off under all of them once they are
        alogs_says(&mut sync, &dir, json!({ "state": "signed_out" }));
        sync.step(true, &mut site);
        site.change(&["olds-now".into()], false);
        sync.step(true, &mut site);
        alogs_says(&mut sync, &dir, json!({ "state": "ok", "character": "c", "completed": ["olds-now", "olds-first"] }));
        sync.step(true, &mut site);
        assert_eq!(site.marked("olds-now"), Some(false));
    }

    #[test]
    fn a_reset_while_signed_out_leaves_nothing_to_go_up() {
        let (mut sync, mut site, dir) = setup("reset");
        let ok = json!({ "state": "ok", "character": "c", "completed": ["x"] });
        alogs_says(&mut sync, &dir, ok.clone());
        sync.step(true, &mut site);
        alogs_says(&mut sync, &dir, json!({ "state": "signed_out" }));
        sync.step(true, &mut site);
        site.change(&["a".into()], true);
        sync.step(true, &mut site);
        site.reset();
        sync.step(true, &mut site);
        alogs_says(&mut sync, &dir, ok);
        sync.step(true, &mut site);
        assert!(changes(&dir).is_empty() && site.marked("a") == Some(false) && site.marked("x") == Some(true));
    }
}
