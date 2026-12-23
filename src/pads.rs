//! The controllers' buttons, as XInput tells them (Xbox pads, and others that say they are one). They are only looked
//! at: the game gets every press as ever.

use std::time::{Duration, Instant};

/// XInput's bits; the triggers, pulled past half way, as aLogs numbers them (its gamepad.rs).
pub const RB: u32 = 0x200;
pub const XBOX: u32 = 0x400;
pub const Y: u32 = 0x8000;
const LT: u32 = 0x1_0000;
const RT: u32 = 0x2_0000;

/// The buttons by the names the game shows them under.
pub const NAMES: [(u32, &str); 17] = [(0x100, "LB"), (RB, "RB"), (LT, "LT"), (RT, "RT"), (0x40, "LS"), (0x80, "RS"), (XBOX, "Xbox"), (0x20, "View"), (0x10, "Menu"),
    (0x1000, "A"), (0x2000, "B"), (0x4000, "X"), (Y, "Y"), (0x1, "D-pad up"), (0x2, "D-pad down"), (0x4, "D-pad left"), (0x8, "D-pad right")];

pub fn name(button: u32) -> Option<&'static str> {
    NAMES.iter().find(|n| n.0 == button).map(|n| n.1)
}

/// One look at the controllers: the buttons held on any of them, and whether one is in use (a button or a stick).
#[derive(Clone, Copy, Default)]
pub struct Held {
    pub buttons: u32,
    pub used: bool,
}

/// The controllers there are. Asking for one that isn't takes Windows long: one missing pad a second, so that one
/// plugged in is found within four.
#[derive(Default)]
pub struct Pads {
    pub there: [bool; 4],
    next: usize,
    asked: Option<Instant>,
}

impl Pads {
    pub fn look(&mut self, now: Instant) -> Held {
        let new = self.asked.is_none_or(|t| now.saturating_duration_since(t) >= Duration::from_secs(1)).then(|| {
            self.asked = Some(now);
            self.next = (self.next + 1) % 4;
            self.next
        });
        let mut all = Held::default();
        for (i, there) in self.there.iter_mut().enumerate() {
            if *there || new == Some(i) {
                let pad = pad(i as u32);
                *there = pad.is_some();
                if let Some(p) = pad {
                    all = Held { buttons: all.buttons | p.buttons, used: all.used || p.used };
                }
            }
        }
        all
    }
}

/// What is held on a controller, None where there is none. The Xbox button comes only from XInput's unnamed function
/// (xinput1_4.dll, number 100: XInputGetState, and that button too), as aLogs reads it; without it the rest still works.
#[cfg(windows)]
pub fn pad(i: u32) -> Option<Held> {
    use std::sync::OnceLock;
    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryA};
    use windows_sys::Win32::UI::Input::XboxController::{XINPUT_STATE, XInputGetState};
    type Get = unsafe extern "system" fn(u32, *mut XINPUT_STATE) -> u32;
    static GET: OnceLock<Get> = OnceLock::new();
    let get = GET.get_or_init(|| unsafe {
        let dll = LoadLibraryA(c"xinput1_4.dll".as_ptr().cast());
        let full = if dll.is_null() { None } else { GetProcAddress(dll, 100 as *const u8) };
        full.map_or(XInputGetState as Get, |f| std::mem::transmute::<unsafe extern "system" fn() -> isize, Get>(f))
    });
    // (the unnamed one writes four bytes more than XInputGetState's own)
    #[repr(C)]
    struct Room(XINPUT_STATE, u32);
    let mut s: Room = unsafe { std::mem::zeroed() };
    if unsafe { get(i, &raw mut s.0) } != 0 {
        return None;
    }
    let g = s.0.Gamepad;
    let buttons = u32::from(g.wButtons) | if g.bLeftTrigger > 128 { LT } else { 0 } | if g.bRightTrigger > 128 { RT } else { 0 };
    let stick = [g.sThumbLX, g.sThumbLY, g.sThumbRX, g.sThumbRY].iter().any(|v| v.unsigned_abs() > 12_000);
    Some(Held { buttons, used: buttons != 0 || stick })
}

#[cfg(not(windows))]
pub fn pad(_: u32) -> Option<Held> {
    None
}

/// A press of one button (or key) while another is held: once for each press.
#[derive(Default)]
pub struct Combo {
    /// A button already down when this starts isn't a press.
    let_go: bool,
}

impl Combo {
    pub fn step(&mut self, hold: bool, press: bool) -> bool {
        let new = press && self.let_go;
        self.let_go = !press;
        new && hold
    }

    pub fn forget(&mut self) {
        self.let_go = false;
    }
}

/// Which the player uses now, a controller or the keyboard and mouse: whichever was used last.
#[derive(Default)]
pub struct Using {
    pub pad: bool,
    /// When Windows last had a key or the mouse (its own clock; controllers don't count there).
    keys: Option<u32>,
}

impl Using {
    pub fn step(&mut self, pad: bool, keys: u32) -> bool {
        if pad {
            self.pad = true;
        } else if self.keys.is_some_and(|k| k != keys) {
            self.pad = false;
        }
        self.keys = Some(keys);
        self.pad
    }
}

/// When a key or the mouse was last used, by Windows' clock.
pub fn last_key() -> u32 {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
        let mut i = LASTINPUTINFO { cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
        GetLastInputInfo(&raw mut i);
        return i.dwTime;
    }
    #[cfg(not(windows))]
    0
}

/// A key of the keyboard by its name (Windows' key code), as the settings page names it (page/settings.js).
pub fn key_name(code: i32) -> String {
    match code {
        8 => "Backspace".into(), 9 => "Tab".into(), 13 => "Enter".into(), 16 => "Shift".into(), 17 => "Ctrl".into(), 18 => "Alt".into(), 19 => "Pause".into(), 20 => "Caps Lock".into(),
        32 => "Space".into(), 33 => "Page Up".into(), 34 => "Page Down".into(), 35 => "End".into(), 36 => "Home".into(), 37 => "Left".into(), 38 => "Up".into(), 39 => "Right".into(), 40 => "Down".into(),
        45 => "Insert".into(), 46 => "Delete".into(), 48..=90 => char::from(code as u8).to_string(), 96..=105 => format!("Num {}", code - 96), 106 => "Num *".into(), 107 => "Num +".into(),
        109 => "Num -".into(), 110 => "Num .".into(), 111 => "Num /".into(), 112..=135 => format!("F{}", code - 111), 144 => "Num Lock".into(), 145 => "Scroll Lock".into(),
        186 => ";".into(), 187 => "=".into(), 188 => ",".into(), 189 => "-".into(), 190 => ".".into(), 191 => "/".into(), 192 => "`".into(), 219 => "[".into(), 220 => "\\".into(), 221 => "]".into(),
        222 => "'".into(), 226 => "<".into(),
        _ => format!("Key {code}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_combination_counts_once_and_only_with_the_other_held() {
        let mut c = Combo::default();
        assert!(!c.step(true, true), "down already when it starts");
        assert!(!c.step(true, false) && c.step(true, true) && !c.step(true, true), "once a press");
        assert!(!c.step(false, false) && !c.step(false, true), "alone it is the game's, or aLogs' switch");
        assert!(!c.step(true, true), "the other held only after it: not a press");
        assert!(!c.step(true, false) && c.step(true, true));
    }

    #[test]
    fn what_was_used_last_is_what_is_shown() {
        let mut u = Using::default();
        assert!(!u.step(false, 5) && u.step(true, 5) && u.step(false, 5), "the pad put down: still the pad");
        assert!(!u.step(false, 9), "a key");
        assert!(!u.step(false, 9) && u.step(true, 12));
    }
}
