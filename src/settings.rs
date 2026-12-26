//! The plug-in's settings.json, as its settings page saved it (aLogs merges each save into the file). Every value has a
//! default, so a missing or older file is fine.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// The map over the game. Off: the plug-in still follows you for its page, and draws nothing.
    pub show: bool,
    /// "circle" or "square".
    pub shape: String,
    /// The map's side on a 1080p screen; it grows with the game's interface.
    pub size: f64,
    /// Where the player put it (dragged, or resized with the mouse): its corner, in percent of the room it leaves in the
    /// game's picture. Both or neither; neither: it is where it starts (`START`).
    pub x: Option<f64>,
    pub y: Option<f64>,
    /// How close: screen pixels (at 1080p) per map pixel. The game's own minimap is 1.2.
    pub zoom: f64,
    pub opacity: f64,
    /// Turn the map so the way the camera looks is up (off: north is up, like the game's minimap).
    pub turn: bool,
    /// The way the camera looks, as a light cone.
    pub cone: bool,
    /// The map's own frames a second at most: 60, or 30 for a weaker PC.
    pub fps: u32,
    /// How much of the PC the plug-in may use at once (perf.rs CHOICES): "auto" by the PC and how busy it is.
    pub performance: String,
    /// Also in screenshots and recordings: on unless switched off (off up to 0.5.6, which a tester took for a fault:
    /// a player's screenshot should show what their screen does). aLogs' own picture of the game is of the game's
    /// window alone, which never has this map in it; where aLogs copies the screen instead, and while the meter takes a
    /// proof, the map stays out whatever this says (draw.rs).
    pub recordable: bool,
    /// Pin layers shown.
    pub travel: bool,
    pub lumin: bool,
    pub eggs: bool,
    pub explore: bool,
    pub items: bool,
    pub aniimo: bool,
    /// Alpha and Omega Aniimo where they roam, whatever the Aniimo layer says (the game's own map has them too). Each
    /// also has its reward's pin of the Lumin layer at the same place, with the same face: this keeps them on the map
    /// with that layer off.
    pub alphas: bool,
    pub pin_size: f64,
    /// Collecting (route.rs): on, and the kinds chosen (world.rs Kind::id).
    pub collecting: bool,
    pub collect: Vec<String>,
    /// The page's lists of what can be collected that are open, by layer (all closed at first: Breezy Plains has some 200 rows).
    pub lists_open: Vec<String>,
    /// The way through the next few drawn on the map.
    pub way: bool,
    /// The way to the target over the ground, not as the crow flies (ground.rs).
    pub walk: bool,
    /// What is marked here and on the player's checklist on aniilogs.app are one (sync.rs).
    pub sync: bool,
    /// Windows key codes: this one is collected; not this one now. 0: none. Two keys the game itself doesn't use.
    pub key_done: i32,
    pub key_skip: i32,
    /// Each only while this one is held (0: none; Shift 16, Ctrl 17, Alt 18).
    pub key_hold: i32,
    pub key_skip_hold: i32,
    /// The same on a controller (pads.rs' bits): a button to hold (0: nothing) and one to press; pad_press 0: none.
    pub pad_hold: u32,
    pub pad_press: u32,
    /// Not this one now, on a controller: two more; pad_skip 0: none.
    pub pad_skip_hold: u32,
    pub pad_skip: u32,
    /// How each is pressed (pads.rs HOWS): once, held, so many times in a row, tapped and then held.
    pub key_how: String,
    pub key_skip_how: String,
    pub pad_how: String,
    pub pad_skip_how: String,
    /// Which make's buttons the icons are (icons.rs MAKES), or `auto`: the controller's that is plugged in.
    pub pad_icons: String,
    /// Under the map, what marks the thing the player is at.
    pub hint: bool,
    /// The map stays where it is: no dragging, zooming or resizing in the game, and the mouse goes through to the game.
    pub locked: bool,
    /// Right-clicking a pin offers to mark it collected (or completed), or not.
    pub menu: bool,
    /// What the game ticks on its minimap as collected is marked (ticks.rs).
    pub ticks: bool,
    /// What the game's list of pickups names is marked, if it comes back (main.rs, taken.rs).
    pub listed: bool,
    /// Done ones that are found once stay on the map with a tick, by layer (off: they go; what comes back stays, grey, either
    /// way); Aniimo can't be done.
    pub keep_travel: bool,
    pub keep_lumin: bool,
    /// An Alpha's or an Omega's reward, done: a switch of its own, apart from Lumin's (they are on Lumin's layer).
    pub keep_alphas: bool,
    pub keep_eggs: bool,
    pub keep_explore: bool,
    pub keep_items: bool,
    /// Which Pathfinders with a rematch stay on the map and can't be marked: "none", "endless" (the Elites that can be
    /// fought again and again), "all" (also those with one harder rematch).
    pub rematches: String,
    /// Our pins over the game's own full map (M), where it shows them (fullmap.rs).
    pub full_map: bool,
    /// They are there only while the game's own "Other" filter under that map is on (filter.rs).
    pub full_map_other: bool,
}

/// Where the map starts, until the player puts it somewhere: its corner, in percent of the room it leaves in the game's
/// interface, not in the whole picture (draw.rs `corner`). With the default size this is the place the owner chose on
/// their 4K screen (25 Dec 2026: 82 px from the left, 936 from the top, 800 px a side), with Pickup Feed's copies of the
/// game's messages beside it: those go by the game's interface too, and the two keep their places to one another.
pub const START: (f64, f64) = (2.7, 68.8);

/// The smallest and the largest `size` there are: on the page, with the wheel and with a corner of the map pulled.
pub const SIZES: (f64, f64) = (120.0, 640.0);

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            show: true, shape: "square".into(), size: 400.0, x: None, y: None, zoom: 0.5, opacity: 0.95, turn: false, cone: true, fps: 60, performance: "auto".into(),
            recordable: true, travel: true, lumin: true, eggs: true, explore: true, items: false, aniimo: false, alphas: true, pin_size: 16.0,
            collecting: false, collect: vec![], lists_open: vec![], way: true, walk: true, sync: true, key_done: 0xDD, key_skip: 0xDB, key_hold: 0, key_skip_hold: 0, pad_hold: 0, pad_press: crate::pads::UP, pad_skip_hold: 0, pad_skip: crate::pads::DOWN,
            key_how: "press".into(), key_skip_how: "press".into(), pad_how: "double".into(), pad_skip_how: "double".into(), pad_icons: "auto".into(), hint: true, locked: false, menu: true, ticks: true, listed: true, keep_travel: true, keep_lumin: true, keep_alphas: true, keep_eggs: true, keep_explore: true, keep_items: true,
            rematches: "none".into(), full_map: true, full_map_other: false,
        }
    }
}

impl Settings {
    /// Every number inside what the drawing can take, whatever the file says.
    fn checked(mut self) -> Settings {
        let c = |v: f64, lo: f64, hi: f64, d: f64| if v.is_finite() { v.clamp(lo, hi) } else { d };
        self.size = c(self.size, SIZES.0, SIZES.1, 400.0);
        // both or neither: beside one alone the other is as the map starts
        if self.x.is_some() || self.y.is_some() {
            let put = |v: Option<f64>, start: f64| Some(c(v.unwrap_or(start), 0.0, 100.0, start));
            (self.x, self.y) = (put(self.x, START.0), put(self.y, START.1));
        }
        self.zoom = c(self.zoom, 0.3, 4.0, 0.5);
        self.opacity = c(self.opacity, 0.2, 1.0, 0.95);
        self.pin_size = c(self.pin_size, 10.0, 48.0, 16.0);
        self.fps = self.fps.clamp(15, 60);
        if !crate::perf::CHOICES.contains(&&*self.performance) {
            self.performance = "auto".into();
        }
        self.collect.truncate(300);
        self.lists_open.truncate(20);
        // never a mouse button, and not one key for both
        for k in [&mut self.key_done, &mut self.key_skip] {
            if !(8..=254).contains(k) {
                *k = 0;
            }
        }
        for k in [&mut self.key_hold, &mut self.key_skip_hold] {
            if ![0, 16, 17, 18].contains(k) {
                *k = 0;
            }
        }
        if !crate::icons::MAKES.iter().any(|m| m.1 == self.pad_icons) {
            self.pad_icons = "auto".into();
        }
        if !["none", "endless", "all"].contains(&&*self.rematches) {
            self.rematches = "none".into();
        }
        if self.pad_hold | self.pad_press == crate::pads::LB | crate::pads::XBOX {
            // (Steam's own; the test copies before 0.5.10 had it)
            (self.pad_hold, self.pad_press, self.pad_how) = (0, crate::pads::UP, "double".into());
        }
        for h in [&mut self.key_how, &mut self.key_skip_how, &mut self.pad_how, &mut self.pad_skip_how] {
            if !crate::pads::HOWS.iter().any(|w| w.0 == h) {
                *h = "press".into();
            }
        }
        if !crate::pads::pair(self.pad_hold, self.pad_press) {
            self.pad_press = 0;
        }
        if !crate::pads::pair(self.pad_skip_hold, self.pad_skip) || self.pad_skip_hold | self.pad_skip == self.pad_hold | self.pad_press && self.pad_skip_how == self.pad_how {
            self.pad_skip = 0;
        }
        if self.key_skip == self.key_done && self.key_skip_hold == self.key_hold && self.key_skip_how == self.key_how {
            self.key_skip = 0;
        }
        self
    }

    /// What marks a thing, as it is told to the player: on the controller or the keyboard, by what they use, and the other
    /// where that has none. A controller's buttons are the letters that stand for their icons (icons.rs).
    pub fn shortcut(&self, pad: bool) -> Option<String> {
        let on_pad = crate::icons::letter(self.pad_press).map(|press| crate::icons::letter(self.pad_hold).map_or(press.to_string(), |hold| format!("{hold} + {press}")));
        let on_keys = (self.key_done != 0).then(|| {
            let key = crate::pads::key_name(self.key_done);
            if self.key_hold == 0 { key } else { format!("{} + {key}", crate::pads::key_name(self.key_hold)) }
        });
        let on_pad = on_pad.map(|b| crate::pads::How::of(&self.pad_how).told(&b));
        let on_keys = on_keys.map(|k| crate::pads::How::of(&self.key_how).told(&k));
        if pad { on_pad.or(on_keys) } else { on_keys.or(on_pad) }
    }

    /// What is being collected now.
    pub fn kinds(&self) -> &[String] {
        if self.collecting { &self.collect } else { &[] }
    }

    pub fn layer(&self, id: &str) -> bool {
        match id {
            "teleports" => self.travel,
            "ambers" => self.lumin,
            "eggs" => self.eggs,
            "misc" => self.explore,
            "items" => self.items,
            "aniimo" => self.aniimo,
            _ => false,
        }
    }

    /// Pathfinders with this many rematches (world.rs Pin::rematch) or more stay on the map, never done.
    pub fn rematches_from(&self) -> u8 {
        match &*self.rematches { "all" => 1, "endless" => 2, _ => u8::MAX }
    }

    /// Whether this pin can be marked as collected or completed.
    pub fn markable(&self, p: &crate::world::Pin) -> bool {
        (p.check.is_some() || p.respawn.is_some()) && p.rematch < self.rematches_from()
    }

    /// Whether a pin is on the map by its layer's switch (what is being collected shows besides: draw.rs).
    pub fn shows(&self, p: &crate::world::Pin) -> bool {
        self.layer(&p.layer) || self.alphas && p.boss()
    }

    /// This pin, done, stays on the map. What comes back always does, grey until then (draw.rs `Shade`); what is found once,
    /// ticked, by its layer's switch, an Alpha's or an Omega's reward by its own.
    pub fn keeps(&self, p: &crate::world::Pin) -> bool {
        if p.respawns() { true } else if p.field_boss() { self.keep_alphas } else { self.keep(&p.layer) }
    }

    /// Done ones of this layer stay on the map, ticked.
    pub fn keep(&self, id: &str) -> bool {
        match id {
            "teleports" => self.keep_travel,
            "ambers" => self.keep_lumin,
            "eggs" => self.keep_eggs,
            "misc" => self.keep_explore,
            "items" => self.keep_items,
            _ => false,
        }
    }
}

pub struct File {
    path: PathBuf,
    seen: Option<SystemTime>,
    pub now: Settings,
}

impl File {
    pub fn open(data: &Path) -> File {
        migrate(&data.join("settings.json"));
        let mut f = File { path: data.join("settings.json"), seen: None, now: Settings::default() };
        f.reload();
        f
    }

    /// Reads the file again when it was written; whether it was. (Also when it says the same as it did here before: the hand on
    /// the map may have changed something since, `keep_hand`, and the page may have put that back before this came to read it.)
    pub fn reload(&mut self) -> bool {
        let modified = std::fs::metadata(&self.path).and_then(|m| m.modified()).ok();
        if modified == self.seen {
            return false;
        }
        let Some(new) = std::fs::read_to_string(&self.path).ok().and_then(|t| parse(&t)) else { return false };   // half written: next time
        self.seen = modified;
        self.now = new;
        true
    }
}

/// The settings as one line of the log: every value, what is being collected by its number.
pub fn told(s: &Settings) -> String {
    let mut all = serde_json::to_value(s).unwrap_or_default();
    all["collect"] = s.collect.len().into();
    all.to_string()
}

/// What differs between two settings, for the log: `zoom 0.5 -> 0.58, lumin true -> false`.
pub fn changes(was: &Settings, now: &Settings) -> String {
    let (was, now) = (serde_json::to_value(was).unwrap_or_default(), serde_json::to_value(now).unwrap_or_default());
    let mut all: Vec<String> = now.as_object().into_iter().flatten().filter(|(k, v)| was[k.as_str()] != **v).map(|(k, v)| match k.as_str() {
        "collect" => format!("collect {} -> {} kinds", was[k].as_array().map_or(0, Vec::len), v.as_array().map_or(0, Vec::len)),
        _ => format!("{k} {} -> {v}", was[k]),
    }).collect();
    all.sort();
    all.join(", ")
}

/// The settings file's own version (`settings_version` in it), raised when a default changes that files written
/// before must follow: the page saves every key, so a file holds an old default as if the player had chosen it (a
/// tester's, minutes after installing, said `"recordable": false`).
/// 1 (0.5.7): the map shows in screenshots and recordings, on every install once; switched off after, it stays off.
/// 2 (0.5.14): the controller's shortcuts are on the sticks' buttons, where the player had left them on RB and RT with
/// the Xbox button: those two do something of the game's as soon as they are pressed. Any others stay as they are.
/// 3 (0.5.20): the controller marks with up on the D-pad pressed twice and skips with down, each where the player had
/// left it on its stick's button, tapped and then held. Any other stays, and so does one whose new button the player
/// has in the other shortcut. (Not View held, tried first: in a team that is the game's voice chat.)
/// 4 (0.5.20): the map starts larger and in another place (`START`), where the player had left its size and its place as
/// they came: all three go from the file. With one of them changed the map stays as it is, and what the file did not
/// have of the three goes into it, as it came then.
const VERSION: u64 = 4;

/// Brings a settings file written for an older version up to this one, once; a new install's is marked as this one's.
fn migrate(path: &Path) {
    let text = std::fs::read_to_string(path).ok();
    let read = text.as_deref().and_then(|t| serde_json::from_str::<serde_json::Value>(t.trim_start_matches('\u{feff}')).ok()).and_then(|v| v.as_object().cloned());
    // half written (the page is saving right now): at the next start
    let Some(mut all) = read.or_else(|| text.is_none().then(serde_json::Map::new)) else { return };
    let version = all.get("settings_version").and_then(serde_json::Value::as_u64).unwrap_or(0);
    if version >= VERSION {
        return;
    }
    if version < 1 {
        all.insert("recordable".into(), true.into());
    }
    let before: [(&str, u32); 4] = [("pad_hold", crate::pads::RB), ("pad_press", crate::pads::XBOX), ("pad_skip_hold", crate::pads::RT), ("pad_skip", crate::pads::XBOX)];
    let left = before.iter().all(|(k, was)| all.get(*k).is_none_or(|v| v.as_u64() == Some(u64::from(*was))));
    if version < 2 && left {
        before.iter().for_each(|(k, _)| drop(all.remove(*k)));
    } else if version < 2 {
        for (k, was) in before {
            all.entry(k).or_insert(was.into());
        }
        for k in ["pad_how", "pad_skip_how"] {
            all.insert(k.into(), "press".into());
        }
    }
    if version < 3 {
        let had = all.clone();
        let has = |k: &str, button: u32| had.get(k).and_then(serde_json::Value::as_u64) == Some(u64::from(button));
        for (keys, was, now, others) in [
            (["pad_hold", "pad_press", "pad_how"], crate::pads::LS, crate::pads::UP, ["pad_skip_hold", "pad_skip"]),
            (["pad_skip_hold", "pad_skip", "pad_skip_how"], crate::pads::RS, crate::pads::DOWN, ["pad_hold", "pad_press"]),
        ] {
            let was: [serde_json::Value; 3] = [0.into(), was.into(), "double_hold".into()];
            let left = keys.iter().zip(&was).all(|(k, w)| had.get(*k).is_none_or(|v| v == w));
            for (k, w) in keys.into_iter().zip(was) {
                if left && !others.iter().any(|o| has(o, now)) {
                    all.remove(k);
                } else {
                    // (what isn't in the file was the default of then)
                    all.entry(k).or_insert(w);
                }
            }
        }
    }
    if version < 4 {
        let before: [(&str, f64); 3] = [("size", 320.0), ("x", 3.0), ("y", 67.0)];
        // (a tenth beside it: only clicked on, 0.5.19 worked the place out anew from whole pixels, 67.1 at 1280 x 720)
        let left = before.iter().all(|(k, was)| all.get(*k).is_none_or(|v| v.as_f64().is_some_and(|v| (v - was).abs() < 0.11)));
        for (k, was) in before {
            if left {
                all.remove(k);
            } else {
                // (null in it is from the page of now, which knows where the map starts: it stays)
                all.entry(k).or_insert(was.into());
            }
        }
    }
    all.insert("settings_version".into(), VERSION.into());
    let tmp = path.with_extension("version.tmp");
    if let Ok(text) = serde_json::to_string_pretty(&all)
        && std::fs::write(&tmp, text).is_ok()
    {
        let _ = std::fs::rename(&tmp, path);
    }
}

/// What the mouse on the map itself sets, as fine as the file keeps it. That is as fine as it takes for the map to be the same
/// to the pixel when it is read back, which it is a moment later (up to 0.5.19 the place had tenths of a percent: at 4K the
/// map went up to 2 px aside once it was let go).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Own {
    /// None: where the map starts.
    pub place: Option<(f64, f64)>,
    pub zoom: f64,
    pub size: f64,
}

impl Own {
    pub fn of(s: &Settings) -> Own {
        let round = |v: f64, by: f64| (v * by).round() / by;
        Own { place: s.x.zip(s.y).map(|(x, y)| (round(x, 1000.0), round(y, 1000.0))), zoom: round(s.zoom, 100.0), size: round(s.size, 10.0) }
    }
}

/// The same before the mouse changed it (as the file has it) and now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Change {
    pub was: Own,
    pub now: Own,
}

/// What was changed with the mouse on the map itself, put into the file beside everything else there (aLogs does the
/// same with what the page saves). Only what was changed: a size chosen on the page a moment ago stays when the map is
/// zoomed, and a map that was only zoomed is still where it starts, on another screen too.
pub fn keep_hand(data: &Path, Change { was, now }: &Change) -> std::io::Result<()> {
    let path = data.join("settings.json");
    let mut all = std::fs::read_to_string(&path).ok().and_then(|t| serde_json::from_str::<serde_json::Value>(t.trim_start_matches('\u{feff}')).ok())
        .and_then(|v| v.as_object().cloned()).unwrap_or_default();
    let place = now.place.filter(|_| now.place != was.place).map(|(x, y)| [("x", x), ("y", y)]);
    let others = [("zoom", was.zoom, now.zoom), ("size", was.size, now.size)].into_iter().filter(|(_, was, now)| was != now).map(|(key, _, now)| (key, now));
    for (key, value) in place.into_iter().flatten().chain(others) {
        all.insert(key.into(), value.into());
    }
    let tmp = path.with_extension("hand.tmp");
    std::fs::write(&tmp, serde_json::to_string_pretty(&all)?)?;
    std::fs::rename(&tmp, &path)
}

/// One value the page got wrong doesn't lose the others: each is taken on its own.
fn parse(text: &str) -> Option<Settings> {
    let file: serde_json::Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()?;
    let mut all = serde_json::to_value(Settings::default()).ok()?;
    for (key, value) in file.as_object()? {
        let Some(old) = all.get(key).cloned() else { continue };
        all[key] = value.clone();
        if serde_json::from_value::<Settings>(all.clone()).is_err() {
            all[key] = old;
        }
    }
    serde_json::from_value::<Settings>(all).ok().map(Settings::checked)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A done Alpha's or Omega's reward stays or goes by its own switch, not by Lumin's, though it is on Lumin's layer.
    #[test]
    fn an_alphas_reward_done_is_kept_by_its_own_switch() {
        let pin = |key: &str| crate::world::Pin { x: 0.0, y: 0.0, layer: "ambers".into(), icon: 0, kind: 0, key: key.into(), respawn: None, check: None, height: None, badge: None, rematch: 0, when: vec![] };
        let (alpha, amber) = (pin("current-field-boss-lumin-rewards@CURRENT_1_2"), pin("current-poi-10505@CURRENT_3_4"));
        let all = Settings::default();
        assert!(all.keeps(&alpha) && all.keeps(&amber), "all kept as it starts");
        let only_alphas = Settings { keep_lumin: false, ..Settings::default() };
        assert!(only_alphas.keeps(&alpha) && !only_alphas.keeps(&amber));
        let no_alphas = Settings { keep_alphas: false, ..Settings::default() };
        assert!(!no_alphas.keeps(&alpha) && no_alphas.keeps(&amber));
    }

    /// What comes back stays on the map, picked up, whatever the switch says; what is found once goes by it.
    #[test]
    fn what_comes_back_is_never_taken_off() {
        let pin = |respawn: Option<u32>| crate::world::Pin { x: 0.0, y: 0.0, layer: "items".into(), icon: 0, kind: 0, key: "a".into(), respawn, check: None, height: None, badge: None, rematch: 0, when: vec![] };
        let gone = Settings { keep_items: false, ..Settings::default() };
        assert!(gone.keeps(&pin(Some(28_800))) && !gone.keeps(&pin(Some(crate::world::NEVER))) && !gone.keeps(&pin(None)));
        assert!(Settings::default().keeps(&pin(Some(crate::world::NEVER))));
    }

    #[test]
    fn a_wrong_value_keeps_the_others() {
        let s = parse(r#"{"size": "big", "zoom": 99, "turn": true, "unknown": 1}"#).unwrap();
        assert_eq!((s.size, s.zoom, s.turn), (400.0, 4.0, true));
        assert_eq!(parse("{}").unwrap(), Settings::default());
        assert!(parse("{\"size\":").is_none());
        let s = parse(r#"{"key_done": 1, "key_skip": 219, "collect": ["eggs|Alpha Egg"]}"#).unwrap();
        assert_eq!((s.key_done, s.key_skip, s.kinds().len()), (0, 219, 0));
        let s = parse(r#"{"key_hold": 5, "pad_hold": 256, "pad_press": 256}"#).unwrap();
        assert_eq!((s.key_hold, s.pad_press), (0, 0));
        // LB and Xbox is Steam's, either way round; the two shortcuts are never the same pair
        let s = parse(r#"{"pad_hold": 1024, "pad_press": 256, "pad_skip_hold": 256, "pad_skip": 1024}"#).unwrap();
        assert_eq!((s.pad_hold, s.pad_press, s.pad_skip), (0, 1, 0));
        let s = parse(r#"{"pad_hold": 512, "pad_press": 1024, "pad_skip_hold": 1024, "pad_skip": 512}"#).unwrap();
        assert_eq!((s.pad_press, s.pad_skip), (1024, 0));
        // but pressed another way each they are two
        let s = parse(r#"{"pad_press": 32, "pad_skip": 32, "pad_skip_how": "four", "key_skip": 221, "key_skip_how": "hold", "key_how": "often"}"#).unwrap();
        assert_eq!((s.pad_press, s.pad_skip, s.key_done, s.key_skip, &*s.key_how), (32, 32, 221, 221, "press"));
        let s = parse(r#"{"pad_skip_hold": 512, "pad_skip": 32}"#).unwrap();
        assert_eq!((s.pad_skip_hold, s.pad_skip), (512, 32));
        // nothing held is a choice; one key for both only with another held
        let s = parse(r#"{"pad_hold": 0, "pad_press": 32, "key_skip": 221, "key_skip_hold": 17}"#).unwrap();
        assert_eq!((s.pad_hold, s.pad_press, s.key_done, s.key_skip), (0, 32, 221, 221));
        assert_eq!(Settings { pad_how: "press".into(), ..s }.shortcut(true).unwrap().chars().count(), 1);
        assert_eq!(parse(r#"{"key_skip": 221}"#).unwrap().key_skip, 0);
    }

    /// The map's place is the player's with both its numbers. None of them, or null as the page puts it back, is where it
    /// starts; beside one alone the other is as it starts.
    #[test]
    fn the_maps_place_is_both_numbers_or_none() {
        let at = |text: &str| { let s = parse(text).unwrap(); (s.x, s.y) };
        assert_eq!((at("{}"), at(r#"{"x": null, "y": null}"#)), ((None, None), (None, None)));
        assert_eq!(at(r#"{"x": 12.5, "y": 140}"#), (Some(12.5), Some(100.0)));
        assert_eq!((at(r#"{"x": 12.5}"#), at(r#"{"x": null, "y": 40}"#), at(r#"{"x": "left", "y": 40}"#)), ((Some(12.5), Some(68.8)), (Some(2.7), Some(40.0)), (Some(2.7), Some(40.0))));
    }

    /// The hint names what the player uses now, and the other where that has no shortcut.
    #[test]
    fn the_shortcut_as_it_is_told() {
        let s = Settings::default();
        assert_eq!((s.shortcut(true).unwrap(), s.shortcut(false).unwrap()), (format!("{} twice", crate::icons::letter(crate::pads::UP).unwrap()), "]".to_string()));
        let s = Settings { pad_hold: 512, pad_press: 1024, pad_how: "four".into(), key_how: "hold".into(), ..Settings::default() };
        assert_eq!((s.shortcut(true).unwrap(), s.shortcut(false).unwrap()), ("\u{E009} + \u{E00A} 4 times".to_string(), "Hold ]".to_string()));
        let s = Settings { key_hold: 17, key_done: 0x4B, pad_press: 0, ..Settings::default() };
        assert_eq!((s.shortcut(true).unwrap(), s.shortcut(false).unwrap()), ("Ctrl + K".to_string(), "Ctrl + K".to_string()));
        assert!(Settings { key_done: 0, pad_press: 0, ..Settings::default() }.shortcut(false).is_none());
    }

    #[test]
    fn the_hands_changes_leave_the_rest_of_the_file() {
        let data = std::env::temp_dir().join(format!("overworld-hand-{}", std::process::id()));
        std::fs::create_dir_all(&data).unwrap();
        let file = data.join("settings.json");
        std::fs::write(&file, r#"{"collect": ["eggs|Alpha Egg"], "x": 1}"#).unwrap();
        let was = Own::of(&Settings::default());
        keep_hand(&data, &Change { was, now: Own::of(&Settings { x: Some(42.12345), y: Some(7.0), size: 436.5, ..Settings::default() }) }).unwrap();
        let f = File::open(&data);
        assert_eq!((f.now.x, f.now.y, f.now.size, f.now.collect.len()), (Some(42.123), Some(7.0), 436.5, 1));
        // only zoomed: no place of the player's goes into the file, and the map is still where it starts
        std::fs::write(&file, r#"{"settings_version": 4, "lumin": false}"#).unwrap();
        let zoomed = Change { was, now: Own::of(&Settings { zoom: 1.5, ..Settings::default() }) };
        keep_hand(&data, &zoomed).unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(!text.contains("\"x\"") && !text.contains("\"y\""), "{text}");
        assert_eq!(File::open(&data).now, Settings { zoom: 1.5, lumin: false, ..Settings::default() });
        // and what the page saved a moment before, which the program has not read yet, stays
        std::fs::write(&file, r#"{"settings_version": 4, "size": 500, "x": 12.5, "y": 40}"#).unwrap();
        keep_hand(&data, &zoomed).unwrap();
        assert_eq!(File::open(&data).now, Settings { zoom: 1.5, size: 500.0, x: Some(12.5), y: Some(40.0), ..Settings::default() });
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn alphas_and_omegas_show_where_they_roam_with_the_aniimo_layer_off() {
        use crate::world::Pin;
        let pin = |layer: &str, badge: Option<usize>| Pin { x: 0.0, y: 0.0, layer: layer.into(), icon: 0, kind: 0, key: "k".into(), respawn: None, check: None, height: None, badge, rematch: 0, when: vec![] };
        let s = Settings::default();
        assert!(!s.aniimo && s.alphas);
        // the Alpha itself, not every Aniimo; and its reward's pin goes by the Lumin layer as before
        assert!(s.shows(&pin("aniimo", Some(1))) && !s.shows(&pin("aniimo", None)) && s.shows(&pin("ambers", Some(1))));
        let off = Settings { alphas: false, lumin: false, ..Settings::default() };
        assert!(!off.shows(&pin("aniimo", Some(1))) && !off.shows(&pin("ambers", Some(1))));
        assert!(Settings { lumin: false, ..Settings::default() }.shows(&pin("aniimo", Some(1))), "the Lumin layer off: the Alpha stays");
    }

    #[test]
    fn a_change_of_settings_is_told_by_what_changed() {
        let was = Settings::default();
        let now = Settings { zoom: 0.58, lumin: false, collect: vec!["items|Chest".into()], ..Settings::default() };
        assert_eq!(changes(&was, &now), "collect 0 -> 1 kinds, lumin true -> false, zoom 0.5 -> 0.58");
        assert_eq!(changes(&now, &now), "");
        assert!(told(&now).contains("\"collect\":1") && told(&now).contains("\"zoom\":0.58"));
        // (null: where the map starts)
        let put = Settings { x: Some(42.1), y: Some(7.0), ..Settings::default() };
        assert_eq!([changes(&was, &put), changes(&put, &was)], ["x null -> 42.1, y null -> 7.0", "x 42.1 -> null, y 7.0 -> null"]);
        assert!(told(&was).contains("\"x\":null,\"y\":null"), "{}", told(&was));
    }

    #[test]
    fn a_file_from_before_shows_the_map_in_screenshots_once() {
        let data = std::env::temp_dir().join(format!("overworld-version-{}", std::process::id()));
        std::fs::create_dir_all(&data).unwrap();
        let file = data.join("settings.json");
        // written by 0.5.5's page: every key, the old default among them
        std::fs::write(&file, r#"{"recordable": false, "zoom": 0.8, "lumin": false}"#).unwrap();
        let f = File::open(&data);
        assert!(f.now.recordable && f.now.zoom == 0.8 && !f.now.lumin && f.now.alphas, "{:?}", f.now);
        // the player switches it off: it stays off at every later start
        let kept = std::fs::read_to_string(&file).unwrap().replace("\"recordable\": true", "\"recordable\": false");
        assert!(kept.contains("\"settings_version\": 4") && kept.contains("\"recordable\": false"));
        std::fs::write(&file, kept).unwrap();
        assert!(!File::open(&data).now.recordable);
        // no file yet: marked, so that what the page saves first is not taken for an old file's
        std::fs::remove_file(&file).unwrap();
        assert!(File::open(&data).now.recordable);
        assert!(std::fs::read_to_string(&file).unwrap().contains("\"settings_version\": 4"));
        // a file that can't be read (half written) is left as it is
        std::fs::write(&file, "{\"recordable\": fal").unwrap();
        let _ = File::open(&data);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "{\"recordable\": fal");
        let _ = std::fs::remove_dir_all(&data);
    }

    /// The controller's shortcuts as they came before 0.5.14 are the new ones once; the player's own stay, pressed as ever.
    #[test]
    fn the_controllers_old_shortcuts_make_way_for_the_new_ones() {
        let data = std::env::temp_dir().join(format!("overworld-pads-{}", std::process::id()));
        std::fs::create_dir_all(&data).unwrap();
        let read = |text: &str| { std::fs::write(data.join("settings.json"), text).unwrap(); File::open(&data).now };
        let pad = |s: &Settings| (s.pad_hold, s.pad_press, s.pad_how.clone(), s.pad_skip_hold, s.pad_skip, s.pad_skip_how.clone());
        let new = pad(&Settings::default());
        let s = read(r#"{"settings_version": 1, "recordable": false, "pad_hold": 512, "pad_press": 1024, "pad_skip_hold": 131072, "pad_skip": 1024}"#);
        assert!(pad(&s) == new && !s.recordable, "{s:?}");
        assert_eq!(pad(&read(r#"{"settings_version": 1, "zoom": 1}"#)), new);
        let s = read(r#"{"settings_version": 1, "pad_hold": 32, "pad_press": 16}"#);
        assert_eq!(pad(&s), (32, 16, "press".into(), 131072, 1024, "press".into()));
        // chosen again after: kept
        let s = read(r#"{"settings_version": 2, "pad_hold": 512, "pad_press": 1024, "pad_how": "press"}"#);
        assert_eq!((s.pad_hold, s.pad_press, &*s.pad_how), (512, 1024, "press"));
        // the sticks' buttons, as they came from 0.5.14 on, are the D-pad's up and down
        assert_eq!(new, (0, 1, "double".into(), 0, 2, "double".into()));
        assert_eq!(pad(&read(r#"{"settings_version": 2, "zoom": 1}"#)), new);
        assert_eq!(pad(&read(r#"{"settings_version": 2, "pad_hold": 0, "pad_press": 64, "pad_how": "double_hold", "pad_skip": 128}"#)), new);
        // one of them the player's own: that one stays
        let s = read(r#"{"settings_version": 2, "pad_skip": 16, "pad_skip_how": "triple"}"#);
        assert_eq!(pad(&s), (0, 1, "double".into(), 0, 16, "triple".into()));
        let s = read(r#"{"settings_version": 2, "pad_press": 32, "pad_how": "hold"}"#);
        assert_eq!(pad(&s), (0, 32, "hold".into(), 0, 2, "double".into()));
        // changed in any part: the player's own, with what was the default of the rest
        assert_eq!(pad(&read(r#"{"settings_version": 2, "pad_how": "triple"}"#)).1, 64);
        assert_eq!(pad(&read(r#"{"settings_version": 2, "pad_press": 32}"#)).2, "double_hold");
        assert_eq!(pad(&read(r#"{"settings_version": 2, "pad_skip_how": "triple"}"#)).4, 128);
        // the new button is in the player's other shortcut, by itself or with another: the one left alone stays
        let s = read(r#"{"settings_version": 2, "pad_skip": 1, "pad_skip_how": "double"}"#);
        assert_eq!(pad(&s), (0, 64, "double_hold".into(), 0, 1, "double".into()));
        let s = read(r#"{"settings_version": 2, "pad_hold": 2, "pad_press": 256, "pad_how": "press"}"#);
        assert_eq!(pad(&s), (2, 256, "press".into(), 0, 128, "double_hold".into()));
        // chosen on the page before the program brought the file up: it says so itself (page/settings.js), with the version
        // that was about them, so that the steps after it are still taken
        assert!(include_str!("../page/settings.js").contains(&format!("const VERSION = {VERSION}, PADS = 3,")));
        let s = read(r#"{"settings_version": 3, "pad_hold": 0, "pad_press": 64, "pad_how": "double_hold", "pad_skip_hold": 0, "pad_skip": 2, "pad_skip_how": "double", "size": 320, "x": 3, "y": 67}"#);
        assert_eq!((pad(&s), s.size, s.x, s.y), ((0, 64, "double_hold".into(), 0, 2, "double".into()), 400.0, None, None));
        // until then it shows them as these steps will leave them, and takes them itself for that (`steps` there): with the
        // same shortcuts of before, and up to the same version
        let page = include_str!("../page/settings.js");
        let (rb, rt, xbox, ls, rs) = (crate::pads::RB, crate::pads::RT, crate::pads::XBOX, crate::pads::LS, crate::pads::RS);
        for step in [format!("version < 2 && !step({{ pad_hold: {rb}, pad_press: {xbox}, pad_skip_hold: {rt}, pad_skip: {xbox} }})"),
            format!("step({{ pad_hold: 0, pad_press: {ls}, pad_how: \"double_hold\" }}, mark)"), format!("step({{ pad_skip_hold: 0, pad_skip: {rs}, pad_skip_how: \"double_hold\" }}, skip)"),
            "version < PADS && PAD.some((k) => k in changes)".into(), "fill(steps(stored))".into()] {
            assert!(page.contains(&step), "{step}");
        }
        // chosen again on this version: kept
        let s = read(r#"{"settings_version": 3, "pad_press": 64, "pad_how": "double_hold"}"#);
        assert_eq!((s.pad_press, &*s.pad_how), (64, "double_hold"));
        let _ = std::fs::remove_dir_all(&data);
    }

    /// The map's size and place as they came up to 0.5.19 make way, once, for those it starts with now, where the player
    /// had left all three; with one of them changed the map stays as it was.
    #[test]
    fn the_maps_old_size_and_place_make_way_for_the_new_ones() {
        let data = std::env::temp_dir().join(format!("overworld-start-{}", std::process::id()));
        std::fs::create_dir_all(&data).unwrap();
        let file = data.join("settings.json");
        let open = || { let s = File::open(&data).now; assert_eq!(File::open(&data).now, s, "the start after changes nothing more"); s };
        let read = |text: &str| { std::fs::write(&file, text).unwrap(); open() };
        let map = |s: &Settings| (s.size, s.x, s.y);
        let (new, old) = ((400.0, None, None), (320.0, Some(3.0), Some(67.0)));
        assert_eq!((map(&open()), map(&Settings::default())), (new, new), "no file");
        // every key in it as it came: the page's button for the default settings wrote them so
        let mut all = serde_json::to_value(Settings::default()).unwrap();
        for (k, v) in [("size", 320), ("x", 3), ("y", 67), ("settings_version", 3)] {
            all[k] = v.into();
        }
        assert_eq!(read(&all.to_string()), Settings::default());
        // only something else changed: on the page, and with the wheel on the map, which writes all three too
        let s = read(r#"{"settings_version": 3, "lumin": false}"#);
        assert_eq!((map(&s), s.lumin), (new, false));
        let s = read(r#"{"settings_version": 3, "size": 320.0, "x": 3.0, "y": 67.0, "zoom": 0.8}"#);
        assert_eq!((map(&s), s.zoom), (new, 0.8));
        // clicked on and not moved, at 1280 x 720; a pixel and a half further it was
        assert_eq!(map(&read(r#"{"settings_version": 2, "size": 320.0, "x": 3.0, "y": 67.1, "zoom": 0.5}"#)), new);
        assert_eq!(map(&read(r#"{"settings_version": 2, "size": 320.0, "x": 3.0, "y": 67.3, "zoom": 0.5}"#)), (old.0, old.1, Some(67.3)));
        // one of them changed: nothing moves, and what wasn't in the file is as it was then
        assert_eq!(map(&read(r#"{"settings_version": 3, "size": 500}"#)), (500.0, old.1, old.2));
        assert_eq!(map(&read(r#"{"settings_version": 3, "size": 320, "x": 3, "y": 12.5}"#)), (old.0, old.1, Some(12.5)));
        assert_eq!(map(&read(r#"{"settings_version": 3, "x": 50}"#)), (old.0, Some(50.0), old.2));
        assert_eq!(map(&read(r#"{"settings_version": 3, "size": 400.0, "x": 2.7, "y": 68.8}"#)), (400.0, Some(2.7), Some(68.8)), "put there by the player");
        // files of the versions before, which have other steps to take besides
        for version in ["", r#""settings_version": 1, "#, r#""settings_version": 2, "#] {
            assert_eq!(read(&format!(r#"{{{version}"size": 320, "x": 3, "y": 67}}"#)), Settings::default(), "{version}");
            assert_eq!(map(&read(&format!(r#"{{{version}"lumin": false}}"#))), new, "{version}");
            assert_eq!(map(&read(&format!(r#"{{{version}"size": 200}}"#))), (200.0, old.1, old.2), "{version}");
        }
        // what the page saves before the program has brought the file up (page/settings.js `whole`): into a new install's the
        // version, with whatever comes first; into an older one the place as null beside a size chosen there, the old one
        // too. The map is where it starts now, with the player's size
        let page = include_str!("../page/settings.js");
        assert!(page.contains("return { settings_version: VERSION, ...changes }") && page.contains("WAS = { size: 320, x: 3, y: 67 }"));
        let s = read(r#"{"settings_version": 4, "size": 500, "recordable": false}"#);
        assert_eq!((map(&s), s.recordable), ((500.0, None, None), false));
        for version in 1..=3 {
            for size in [320.0, 500.0] {
                assert_eq!(map(&read(&format!(r#"{{"settings_version": {version}, "zoom": 0.8, "size": {size}, "x": null, "y": null}}"#))), (size, None, None), "{version}");
            }
        }
        // the page's button for the default settings, over a file of the version before with a place of the player's (put
        // together as aLogs does): the map is back where it starts
        assert!(page.contains("save({ ...look, settings_version: VERSION })"));
        let defaults = page.split("const DEFAULTS = ").nth(1).and_then(|t| t.split(';').next()).unwrap();
        let of = |text: &str| serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(text).unwrap();
        let mut all = of(r#"{"settings_version": 2, "size": 500, "x": 50, "y": 12.5, "zoom": 2, "pad_press": 64, "recordable": false}"#);
        all.extend(of(defaults));
        all.insert("settings_version".into(), VERSION.into());
        assert_eq!(read(&serde_json::Value::Object(all).to_string()), Settings::default());
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn the_page_has_the_same_defaults() {
        let page = include_str!("../page/settings.js");
        let line = page.split("const DEFAULTS = ").nth(1).and_then(|t| t.split(";").next()).unwrap();
        let theirs: serde_json::Map<String, serde_json::Value> = serde_json::from_str(line).unwrap();
        let ours = serde_json::to_value(Settings::default()).unwrap();
        assert_eq!(theirs.len(), ours.as_object().unwrap().len());
        assert_eq!(parse(line).unwrap(), Settings::default());
        let main = include_str!("../page/index.html");
        // the slider goes as far as a corner of the map pulled, and tells its size to the pixel of 1080p
        assert!(main.contains(&format!(r#"id="size" min="{}" max="{}" step="1""#, SIZES.0, SIZES.1)));
        for key in theirs.keys() {
            // the place is dragged, and the three beside it have a control of their own
            assert!(matches!(key.as_str(), "x" | "y" | "show" | "shape" | "size" | "zoom") || main.contains(&format!("data-key=\"{key}\"")) || main.contains(&format!("keep({{ {key} }})")) || main.contains(&format!("save({{ {key}")), "{key} has no control");
        }
    }
}
