//! The game in any of its 13 languages. The names of what lies on the map are kept in English (they are what the pins,
//! the page and the marks go by); the game's prompts show them in its own language. So a name is looked for on the
//! screen in the words the game has for it there: every text of the game's whose English is that name, by its id, in
//! the language the game is set to, drawn with that language's letters (words.rs). What is found goes on in English.

use crate::live::plain;
use crate::words::Font;
use alogs_gamedata::gamewords::{self, GameText};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// One English name has a few wordings at most ("Dig" four in Korean); each costs some 10 ms to look for.
const WORDINGS: usize = 4;
/// The letters are tried again after so long when they could not be read.
const RETRY: Duration = Duration::from_secs(300);

pub struct Tongue {
    /// The game's code of it ("en", "de_DE", "ja_JP"...).
    pub code: String,
    /// The game's data tables: the texts are beside them, the letters in the same game.
    pm: Option<PathBuf>,
    pub font: Option<Font>,
    /// When it could not be read last: not tried again for each picture.
    failed: Option<Instant>,
    /// English name -> what the game shows for it. Nothing for one the game has no text of.
    wordings: HashMap<String, Vec<String>>,
}

/// The language the game is set to; English where that can't be told.
pub fn now() -> String {
    gamewords::game_language().unwrap_or_else(|| "en".into())
}

impl Tongue {
    /// The game's language `code`, ready to look for these names.
    pub fn new(code: &str, pm: Option<PathBuf>, names: &BTreeSet<String>) -> Tongue {
        let mut t = Tongue { code: code.into(), pm, font: None, failed: None, wordings: HashMap::new() };
        t.learn(names);
        t
    }

    pub fn english(&self) -> bool {
        self.code == "en"
    }

    /// Learns the names it has not met yet (a world opened since brought them), and the letters to write them.
    pub fn learn(&mut self, names: &BTreeSet<String>) {
        if self.english() {
            if self.font.is_none() && self.failed.is_none_or(|t| t.elapsed() > RETRY) {
                // (of its 13,000 letters the Latin ones, with their accents, and the marks between them)
                let latin: HashSet<char> = ('\u{20}'..'\u{250}').chain('\u{2010}'..'\u{2060}').chain(['・']).collect();
                self.font = self.game().and_then(|g| Font::load(&g, "en", Some(&latin)));
                self.failed = self.font.is_none().then(Instant::now);
            }
            return;
        }
        if names.iter().all(|n| self.wordings.contains_key(n)) {
            return;
        }
        let all: BTreeSet<String> = names.iter().cloned().chain(self.wordings.keys().cloned()).collect();
        let one = alone();
        let texts = self.pm.as_deref().and_then(|pm| texts(pm, &self.code));
        self.wordings = texts.map(|(en, own)| wordings(&en, &own, &all)).unwrap_or_default();
        drop(one);
        for n in all {
            self.wordings.entry(n).or_default();
        }
        let letters: HashSet<char> = self.wordings.iter().flat_map(|(n, w)| w.iter().chain([n])).flat_map(|t| t.chars()).collect();
        self.font = self.game().and_then(|g| Font::load(&g, &self.code, Some(&letters)));
    }

    fn game(&self) -> Option<PathBuf> {
        crate::scenes::Bundles::game_data(self.pm.as_deref()?)
    }

    /// What the game may show for a name. (One it has no text of in this language, it shows in English.)
    pub fn wordings(&self, name: &str) -> Vec<String> {
        self.wordings.get(name).filter(|w| !w.is_empty()).cloned().unwrap_or_else(|| vec![name.to_string()])
    }

    /// The names it met that the game has no words for.
    #[cfg(test)]
    pub fn lacks(&self) -> Vec<&String> {
        self.wordings.iter().filter(|w| w.1.is_empty()).map(|w| w.0).collect()
    }

    /// How many of the names it met it has the game's own words for, and how many of those it can write.
    pub fn knows(&self) -> (usize, usize, usize) {
        let writes = |w: &&Vec<String>| self.font.as_ref().is_some_and(|f| w.iter().any(|t| f.line(t, 20.0, (0, 0)).is_some()));
        (self.wordings.len(), self.wordings.values().filter(|w| !w.is_empty()).count(), self.wordings.values().filter(|w| !w.is_empty()).filter(writes).count())
    }
}

/// All of the game's texts, in English and in another of its languages.
fn texts(pm: &Path, code: &str) -> Option<(GameText, GameText)> {
    let x = gamewords::xdf_of(pm)?;
    std::thread::scope(|s| {
        let en = s.spawn(|| GameText::from_xdf(&x, "en").ok());
        let own = GameText::from_xdf(&x, code).ok();
        Some((en.join().ok()??, own?))
    })
}

/// What the game calls these things in its language `code`, by the ids of its texts: the item names of its loot list
/// (rows.rs). None where its texts can't be read.
pub fn by_id(code: &str, pm: &Path, ids: impl Iterator<Item = u32>) -> Option<HashMap<u32, String>> {
    let _alone = alone();
    let x = gamewords::xdf_of(pm)?;
    called(code, ids, |code| GameText::from_xdf(&x, code).ok())
}

/// One language after the other, each let go of before the next is read: all of a language's texts are about 90 MB. (One the
/// game has no text of in this language, it shows in English: only for those is the English read, too.)
fn called(code: &str, ids: impl Iterator<Item = u32>, read: impl Fn(&str) -> Option<GameText>) -> Option<HashMap<u32, String>> {
    let mut lacking: Vec<u32> = ids.collect();
    let mut all = HashMap::new();
    for code in std::iter::once(code).chain((code != "en").then_some("en")) {
        if lacking.is_empty() {
            break;
        }
        let texts = read(code)?;
        lacking.retain(|id| texts.get(*id).map(plain).filter(|n| !n.is_empty()).is_none_or(|n| {
            all.insert(*id, n);
            false
        }));
    }
    Some(all)
}

/// Held while the game's texts are read: whoever else needs them waits, so that they are not in memory twice.
fn alone() -> std::sync::MutexGuard<'static, ()> {
    static READING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    READING.lock().unwrap_or_else(|e| e.into_inner())
}

/// These English names in another language: the texts of the ids whose English they are, each wording once, the one most
/// ids have first.
fn wordings(en: &GameText, own: &GameText, names: &BTreeSet<String>) -> HashMap<String, Vec<String>> {
    // ("Pick up" and "Pick Up" are two of them)
    let mut lower: HashMap<String, Vec<&String>> = HashMap::new();
    for n in names {
        lower.entry(n.to_lowercase()).or_default().push(n);
    }
    let longest = lower.keys().map(String::len).max().unwrap_or(0);
    let mut found: HashMap<&String, HashMap<String, usize>> = HashMap::new();
    // (a text with its tags may be longer than the name in it, though not by much: few are looked at closely)
    for (id, text) in en.iter().filter(|(_, t)| t.len() <= longest + 80) {
        let Some(same) = lower.get(&plain(text).to_lowercase()) else { continue };
        let Some(word) = own.get(id).map(plain).filter(|w| !w.is_empty()) else { continue };
        for name in same {
            *found.entry(name).or_default().entry(word.clone()).or_default() += 1;
        }
    }
    found.into_iter().map(|(name, words)| {
        let mut words: Vec<(String, usize)> = words.into_iter().collect();
        words.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        words.truncate(WORDINGS);
        (name.clone(), words.into_iter().map(|w| w.0).collect())
    }).collect()
}

/// Every name a prompt may show in the worlds kept on this PC: the kinds of the pins, and what the game calls the
/// chests and plants at them.
pub fn names(data: &Path) -> BTreeSet<String> {
    let mut all = BTreeSet::from(["Dig".to_string()]);
    let json = |p: PathBuf| std::fs::read(p).ok().and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok());
    for r in &crate::world::REGIONS {
        let Some(pins) = json(data.join("maps").join(r.id).join("pins.json")) else { continue };
        all.extend(pins["kinds"].as_array().into_iter().flatten().filter(|k| ["items", "eggs", "ambers"].contains(&k[2].as_str().unwrap_or(""))).filter_map(|k| k[1].as_str()).map(str::to_string));
    }
    if let Some(game) = crate::world::game_kept(data).and_then(json) {
        all.extend(game["scenes"].as_object().into_iter().flatten().flat_map(|(_, s)| s["things"].as_array().into_iter().flatten())
            .filter(|t| t[0] == "Chest" || t[0] == "CollectItem").filter_map(|t| t[6].as_str().filter(|n| !n.is_empty())).map(str::to_string));
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(name: &str, rows: serde_json::Value) -> GameText {
        let file = std::env::temp_dir().join(format!("ow-tongue-{}-{name}.json", std::process::id()));
        std::fs::write(&file, rows.to_string()).unwrap();
        let t = GameText::from_dump(&file).unwrap();
        let _ = std::fs::remove_file(file);
        t
    }

    #[test]
    fn a_name_is_what_the_game_says_in_its_language() {
        let en = text("en", serde_json::json!({ "1": "Dig", "2": "Dig", "3": "<color=#fff>DIG</color>", "4": "Dig here", "5": "Coral\u{2060} Branch", "6": "Chest" }));
        let ko = text("ko", serde_json::json!({ "1": "파기", "2": "파내기", "3": "<b>파\u{200b}기</b>", "4": "여기를 파세요", "5": "<산호> 가지", "6": "" }));
        let names: BTreeSet<String> = ["Dig", "DIG", "Coral Branch", "Chest", "Dig Spot"].map(String::from).into();
        let found = wordings(&en, &ko, &names);
        // every wording, the usual one first; the brackets Korean writes are no tag; none for an empty text or no text
        assert_eq!((&found["Dig"], &found["DIG"]), (&vec!["파기".to_string(), "파내기".into()], &found["Dig"]), "however it is written in English");
        assert_eq!(found["Coral Branch"], ["<산호> 가지"]);
        assert!(!found.contains_key("Chest") && !found.contains_key("Dig Spot"));
        let t = Tongue { code: "ko_KR".into(), pm: None, font: None, failed: None, wordings: found };
        assert_eq!((t.wordings("Dig").len(), t.wordings("Chest")), (2, vec!["Chest".to_string()]), "shown in English where it has none");
        // read by Windows, spaces between the letters: back in English
        let near = ["Chest", "Dig", "Coral Branch"].map(String::from);
        assert_eq!(crate::prompt::in_english(&t, vec!["파 기".into(), "산호 가지".into(), "모름".into()], &near), ["Dig", "Coral Branch", "모름"]);
    }

    #[test]
    fn an_item_is_called_by_its_text() {
        let asked = std::cell::RefCell::new(vec![]);
        let read = |code: &str| {
            asked.borrow_mut().push(code.to_string());
            Some(if code == "en" {
                text("en-id", serde_json::json!({ "1": "Voxel Coin", "2": "<b>Coral\u{2060} Branch</b>", "3": "", "4": "Egg" }))
            } else {
                text("de-id", serde_json::json!({ "1": "Voxelm\u{fc}nze", "2": "", "3": "", "9": "Ei" }))
            })
        };
        let own = called("de_DE", [1, 2, 3, 4, 5].into_iter(), read).unwrap();
        let found = |id: u32| own.get(&id).map(String::as_str);
        assert_eq!((found(1), found(2), found(3), found(4), found(5)), (Some("Voxelm\u{fc}nze"), Some("Coral Branch"), None, Some("Egg"), None), "its own, or the English");
        assert_eq!(asked.take(), ["de_DE", "en"]);
        assert_eq!(called("en", [1, 5].into_iter(), read).unwrap()[&1], "Voxel Coin");
        assert_eq!(called("de_DE", [1, 9].into_iter(), read).unwrap()[&9], "Ei");
        assert_eq!(asked.take(), ["en", "de_DE"], "the English only for what it lacks");
        assert!(called("de_DE", [1].into_iter(), |_| None).is_none());
    }

    #[test]
    fn english_is_looked_for_as_it_is() {
        let mut t = Tongue::new("en", None, &BTreeSet::from(["Dig".to_string()]));
        t.learn(&BTreeSet::from(["Coral Branch".to_string()]));
        assert!(t.english() && t.font.is_none());
        assert_eq!(t.wordings("Coral Branch"), ["Coral Branch"]);
    }
}
