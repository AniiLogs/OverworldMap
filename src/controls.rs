//! What the game itself does with the keyboard and a controller, out of the installed game's own input settings, so that
//! the page doesn't offer a shortcut that is the game's too. (They are the settings the game comes with, all of its
//! layouts taken together: keys the player changed in the game aren't in them.)

use crate::pads::{LB, LT, RB, RT, XBOX, Y};
use alogs_unity::V;
use serde_json::{Value, json};
use std::collections::BTreeSet;

/// One line of the game's settings: its set of controls, what it does, the part it is of a combination, the key or
/// button, and Unity's flags (4: a combination begins, 8: a part of it).
struct Binding {
    map: String,
    action: String,
    name: String,
    path: String,
    flags: i64,
}

#[derive(Debug, Default, PartialEq)]
pub struct Controls {
    /// Windows' numbers of the keys the game uses, alone or with another held.
    keys: BTreeSet<i32>,
    /// A controller's buttons (pads.rs) that do something by themselves.
    alone: BTreeSet<u32>,
    /// Two that do something together, whichever is first.
    pairs: BTreeSet<(u32, u32)>,
}

/// The game's developers' own, the text fields', and those that only pass every key on.
const NOT_PLAYED: [&str; 3] = ["Temp", "UIInputField", "Raw"];

/// From the installed game; None while it can't be read.
pub fn of_the_game() -> Option<Controls> {
    let pm = alogs_gamedata::gamedata::find_game_data(Some(&crate::follow::player_log()))?;
    let dir = crate::scenes::Bundles::game_data(&pm)?.join(r"StreamingAssets\cvs\res\uab\win\DefaultPackage");
    let files: Vec<_> = std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).filter(|p| p.to_string_lossy().contains("exinputactions")).collect();
    let env = alogs_unity::Env::load(&files).ok()?;
    let mut all = vec![];
    for o in env.objects().filter(|&o| env.class_id(o) == alogs_unity::CLASS_MONOBEHAVIOUR) {
        let Ok(v) = env.read(o) else { continue };
        for map in v.get("m_ActionMaps").as_list() {
            let text = |b: &V, k: &str| b.get(k).as_str().unwrap_or("").to_string();
            let of = map.get("m_Name").as_str().unwrap_or("").to_string();
            all.extend(map.get("m_Bindings").as_list().iter().map(|b| Binding { map: of.clone(), action: text(b, "m_Action"), name: text(b, "m_Name"), path: text(b, "m_Path"), flags: b.get("m_Flags").as_i64().unwrap_or(0) }));
        }
    }
    #[cfg(test)]
    if std::env::var("OW_BINDINGS").is_ok() {
        all.iter().filter(|b| b.path.starts_with("<Gamepad>")).for_each(|b| println!("{} | {} | {} | {} | {}", b.path, b.map, b.action, b.name, b.flags));
    }
    (!all.is_empty()).then(|| Controls::of(&all))
}

impl Controls {
    fn of(all: &[Binding]) -> Controls {
        let mut out = Controls::default();
        // held for what the others do meanwhile: skills, and the balls' and the items' menus
        let mut held = BTreeSet::new();
        // the balls' and items' menu, and what uses the one chosen while it is held
        let (mut menus, mut uses) = (vec![], vec![]);
        let mut part: Option<u32> = None;
        for b in all.iter().filter(|b| !NOT_PLAYED.contains(&b.map.as_str())) {
            if let Some(key) = b.path.strip_prefix("<Keyboard>/") {
                // (what is only held in a combination is no key of its own there)
                if !b.name.to_lowercase().contains("modifier") {
                    out.keys.extend(key_of(key));
                }
                continue;
            }
            let button = b.path.strip_prefix("<Gamepad>/").and_then(button_of);
            if b.flags & 8 == 0 {
                part = None;
                let Some(button) = button else { continue };
                out.alone.insert(button);
                match b.action.as_str() {
                    "CombineBallAndItemMenu" => menus.push(button),
                    "CombineBallAndItemUse" => uses.push(button),
                    _ => {}
                }
                if [LB, RB, LT, RT].contains(&button) && (b.action.ends_with("Modifier") || ["GamepadMenu", "CombineBallAndItemMenu"].contains(&b.action.as_str())) {
                    held.insert(button);
                }
            } else if b.name.starts_with("Button_") {
                match (part.take(), button) {
                    (Some(first), Some(second)) => {
                        out.pairs.insert((first.min(second), first.max(second)));
                    }
                    (_, first) => part = first,
                }
            } else if let Some(button) = button {
                out.alone.insert(button);
            }
        }
        out.pairs.extend(menus.iter().flat_map(|m| uses.iter().map(move |u| (*m.min(u), *m.max(u)))));
        for h in held {
            out.pairs.extend([0x1000, 0x2000, 0x4000, Y, 1, 2, 4, 8].map(|b: u32| (h.min(b), h.max(b))));
        }
        out
    }

    pub fn told(&self) -> Value {
        json!({ "keys": self.keys, "alone": self.alone, "pairs": self.pairs })
    }
}

fn button_of(path: &str) -> Option<u32> {
    Some(match path {
        "leftShoulder" => LB,
        "rightShoulder" => RB,
        "leftTrigger" => LT,
        "rightTrigger" => RT,
        "leftStickPress" => 0x40,
        "rightStickPress" => 0x80,
        "select" => 0x20,
        "start" => 0x10,
        "buttonSouth" => 0x1000,
        "buttonEast" => 0x2000,
        "buttonWest" => 0x4000,
        "buttonNorth" => Y,
        "dpad/up" => 1,
        "dpad/down" => 2,
        "dpad/left" => 4,
        "dpad/right" => 8,
        "systemButton" => XBOX,
        _ => return None,
    })
}

/// Windows' number of a key by Unity's name for it. (Shift, Ctrl and Alt are left out: the page never takes them alone.)
fn key_of(name: &str) -> Option<i32> {
    let mut letters = name.chars();
    if let (Some(c), None) = (letters.next(), letters.next())
        && c.is_ascii_alphanumeric()
    {
        return Some(c.to_ascii_uppercase() as i32);
    }
    let number = |of: &str, from: i32, to: i32| name.strip_prefix(of).and_then(|n| n.parse::<i32>().ok()).filter(|n| (from..=to).contains(n));
    if let Some(n) = number("f", 1, 24) {
        return Some(111 + n);
    }
    if let Some(n) = number("numpad", 0, 9) {
        return Some(96 + n);
    }
    Some(match name {
        "backspace" => 8,
        "tab" => 9,
        "enter" | "numpadEnter" => 13,
        "pause" => 19,
        "capsLock" => 20,
        "escape" => 27,
        "space" => 32,
        "pageUp" => 33,
        "pageDown" => 34,
        "end" => 35,
        "home" => 36,
        "leftArrow" => 37,
        "upArrow" => 38,
        "rightArrow" => 39,
        "downArrow" => 40,
        "insert" => 45,
        "delete" => 46,
        "numpadMultiply" => 106,
        "numpadPlus" => 107,
        "numpadMinus" => 109,
        "numpadPeriod" => 110,
        "numpadDivide" => 111,
        "numLock" => 144,
        "scrollLock" => 145,
        "semicolon" => 186,
        "equals" => 187,
        "comma" => 188,
        "minus" => 189,
        "period" => 190,
        "slash" => 191,
        "backquote" => 192,
        "leftBracket" => 219,
        "backslash" => 220,
        "rightBracket" => 221,
        "quote" => 222,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_games_own_and_nothing_of_its_developers() {
        let b = |map: &str, action: &str, name: &str, path: &str, flags: i64| Binding { map: map.into(), action: action.into(), name: name.into(), path: path.into(), flags };
        let c = Controls::of(&[
            b("Hud", "Interact", "", "<Keyboard>/f", 0),
            b("Hud", "Emoticon", "", "CombineButton", 4),
            b("Hud", "Emoticon", "Button_one", "<Gamepad>/rightShoulder", 8),
            b("Hud", "Emoticon", "Button_two", "<Gamepad>/buttonWest", 8),
            b("Hud", "SkillModifier", "", "<Gamepad>/rightTrigger", 0),
            b("Bind", "CombineBallAndItemMenu", "", "<Gamepad>/leftShoulder", 0),
            b("Bind", "CombineBallAndItemUse", "", "<Gamepad>/leftTrigger", 0),
            b("Hud", "FunctionMenu", "", "<Gamepad>/start", 0),
            b("Skill", "SupportSkill1", "Modifier", "<Keyboard>/x", 8),
            b("Skill", "SupportSkill1", "Button", "<Keyboard>/1", 8),
            b("Temp", "Test", "", "<Keyboard>/end", 0),
        ]);
        assert_eq!(c.keys, [0x31, 0x46].into());
        assert_eq!(c.alone, [0x10, LB, LT, RT].into(), "a part of a combination does nothing by itself");
        assert!(c.pairs.contains(&(LB, LT)) && c.pairs.contains(&(RB, 0x4000)) && c.pairs.contains(&(0x1000, RT)) && !c.pairs.contains(&(0x10, RT)));
    }

    /// By hand: what the installed game uses. The shortcuts a new player has aren't among it, but
    /// for View: the owner's choice, held, though the game does something of its own with it.
    #[test]
    #[ignore]
    fn what_the_installed_game_uses() {
        let t = std::time::Instant::now();
        let c = of_the_game().unwrap();
        println!("{:.0} ms", t.elapsed().as_secs_f64() * 1e3);
        println!("keys {}", c.keys.iter().map(|k| crate::pads::key_name(*k)).collect::<Vec<_>>().join(" "));
        let name = |b: &u32| crate::pads::name(*b).unwrap();
        println!("alone {}", c.alone.iter().map(name).collect::<Vec<_>>().join(", "));
        println!("pairs {}", c.pairs.iter().map(|(a, b)| format!("{}+{}", name(a), name(b))).collect::<Vec<_>>().join(", "));
        let s = crate::settings::Settings::default();
        // (the skip is on a button the game has: tapped and then held, which it has nothing for)
        assert!(!c.keys.contains(&s.key_done) && !c.keys.contains(&s.key_skip) && !c.alone.contains(&XBOX) && (s.pad_press, &*s.pad_how, &*s.pad_skip_how) == (crate::pads::VIEW, "hold", "double_hold"));
        std::fs::write(std::env::var("OW_OUT").unwrap(), c.told().to_string()).unwrap();
    }
}
