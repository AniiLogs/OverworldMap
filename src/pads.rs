//! The controllers' buttons, as XInput tells them (Xbox pads, and others that say they are one). They are only looked
//! at: the game gets every press as ever.

use std::time::{Duration, Instant};

/// XInput's bits; the triggers, pulled past half way, as aLogs numbers them (its gamepad.rs).
pub const LB: u32 = 0x100;
pub const RB: u32 = 0x200;
pub const XBOX: u32 = 0x400;
pub const LS: u32 = 0x40;
/// Up and down on the D-pad.
pub const UP: u32 = 0x1;
pub const DOWN: u32 = 0x2;
pub const RS: u32 = 0x80;
pub const Y: u32 = 0x8000;
pub const LT: u32 = 0x1_0000;
pub const RT: u32 = 0x2_0000;

/// The buttons by the names the game shows them under.
pub const NAMES: [(u32, &str); 17] = [(LB, "LB"), (RB, "RB"), (LT, "LT"), (RT, "RT"), (0x40, "LS"), (0x80, "RS"), (XBOX, "Xbox"), (0x20, "View"), (0x10, "Menu"),
    (0x1000, "A"), (0x2000, "B"), (0x4000, "X"), (Y, "Y"), (0x1, "D-pad up"), (0x2, "D-pad down"), (0x4, "D-pad left"), (0x8, "D-pad right")];

pub fn name(button: u32) -> Option<&'static str> {
    NAMES.iter().find(|n| n.0 == button).map(|n| n.1)
}

/// Whether these two can be a shortcut, one held (0: nothing) and one pressed: two different buttons, and not LB and Xbox, which opens
/// Steam's menu (seen 23 Dec 2026; Steam leaves RB and Xbox alone).
pub fn pair(hold: u32, press: u32) -> bool {
    (hold == 0 || name(hold).is_some()) && name(press).is_some() && hold != press && hold | press != LB | XBOX
}

/// The make of the controller plugged in, as Windows lists its devices. One that Steam or another program passes on as an
/// Xbox pad is there as itself too, and is what the player holds; an Xbox pad where there is none of the others.
#[cfg(windows)]
pub fn make() -> crate::icons::Make {
    use crate::icons::Make;
    use windows_sys::Win32::UI::Input::{GetRawInputDeviceInfoW, GetRawInputDeviceList, RAWINPUTDEVICELIST, RID_DEVICE_INFO, RIDI_DEVICEINFO, RIM_TYPEHID};
    let one = std::mem::size_of::<RAWINPUTDEVICELIST>() as u32;
    let mut n = 0u32;
    let mut list: Vec<RAWINPUTDEVICELIST> = vec![];
    unsafe {
        GetRawInputDeviceList(std::ptr::null_mut(), &mut n, one);
        list.resize_with(n as usize + 8, || std::mem::zeroed());
        n = list.len() as u32;
        let got = GetRawInputDeviceList(list.as_mut_ptr(), &mut n, one);
        list.truncate(if got == u32::MAX { 0 } else { got as usize });
    }
    list.iter().filter(|d| d.dwType == RIM_TYPEHID).filter_map(|d| unsafe {
        let mut info: RID_DEVICE_INFO = std::mem::zeroed();
        let mut size = std::mem::size_of::<RID_DEVICE_INFO>() as u32;
        info.cbSize = size;
        let got = GetRawInputDeviceInfoW(d.hDevice, RIDI_DEVICEINFO, (&raw mut info).cast(), &mut size);
        (got != u32::MAX && got > 0).then(|| { let h = info.Anonymous.hid; (h.dwVendorId, h.dwProductId, h.usUsagePage, h.usUsage) })
    }).find_map(|(vendor, product, page, usage)| made_by(vendor, product, page, usage)).unwrap_or(Make::Xbox)
}

#[cfg(not(windows))]
pub fn make() -> crate::icons::Make {
    crate::icons::Make::Xbox
}

/// Sony's and Nintendo's own numbers, of joysticks (4) and game pads (5) only: they make other things as well.
fn made_by(vendor: u32, product: u32, page: u16, usage: u16) -> Option<crate::icons::Make> {
    use crate::icons::Make;
    match (vendor, product) {
        _ if page != 1 || !(4..=5).contains(&usage) => None,
        (0x054C, 0x05C4 | 0x09CC | 0x0BA0) => Some(Make::Ps4),
        (0x054C, _) => Some(Make::Ps5),
        (0x057E, _) => Some(Make::Switch),
        _ => None,
    }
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

/// A controller as it is held, None where there is none. The Xbox button comes only from XInput's unnamed function
/// (xinput1_4.dll, number 100: XInputGetState, and that button too), as aLogs reads it; without it the rest still works.
#[cfg(windows)]
fn state(i: u32) -> Option<windows_sys::Win32::UI::Input::XboxController::XINPUT_GAMEPAD> {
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
    (unsafe { get(i, &raw mut s.0) } == 0).then_some(s.0.Gamepad)
}

/// What is held on a controller, None where there is none.
#[cfg(windows)]
pub fn pad(i: u32) -> Option<Held> {
    let g = state(i)?;
    let buttons = u32::from(g.wButtons) | if g.bLeftTrigger > 128 { LT } else { 0 } | if g.bRightTrigger > 128 { RT } else { 0 };
    let stick = [g.sThumbLX, g.sThumbLY, g.sThumbRX, g.sThumbRY].iter().any(|v| v.unsigned_abs() > 12_000);
    Some(Held { buttons, used: buttons != 0 || stick })
}

/// Where its sticks are, as Windows has them: the left one's way right and up, then the right one's (stick.rs).
#[cfg(windows)]
pub fn sticks(i: u32) -> Option<[i16; 4]> {
    state(i).map(|g| [g.sThumbLX, g.sThumbLY, g.sThumbRX, g.sThumbRY])
}

#[cfg(not(windows))]
pub fn sticks(_: u32) -> Option<[i16; 4]> {
    None
}

#[cfg(not(windows))]
pub fn pad(_: u32) -> Option<Held> {
    None
}

/// Whether what `mine` (to hold, to press) wants held is: the one it names; or, where it names none, not the one that
/// makes the same press the `other` shortcut's.
pub fn ready<T: Copy + Default + PartialEq>(mine: (T, T), other: (T, T), down: impl Fn(T) -> bool) -> bool {
    let none = T::default();
    if mine.0 != none { down(mine.0) } else { !(other.1 == mine.1 && other.0 != none && down(other.0)) }
}

/// The same for a controller's buttons `held`: a button alone isn't one pressed with a shoulder button or a trigger held
/// (LB and Xbox is Steam's, and aLogs' own hotkey is told apart the same way).
pub fn pad_ready(mine: (u32, u32), other: (u32, u32), held: u32) -> bool {
    ready(mine, other, |b| held & b != 0) && (mine.0 != 0 || held & (LB | RB | LT | RT) & !mine.1 == 0)
}

/// How a shortcut's button is pressed, by its name in the settings (page/index.html has the same). The game hears every
/// press too: held, or pressed so often in a row, a button it uses can be a shortcut all the same.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum How {
    /// This often in a row.
    Taps(u8),
    /// Held, after it was tapped this often.
    Hold(u8),
}

pub const HOWS: [(&str, How); 6] = [("press", How::Taps(1)), ("hold", How::Hold(0)), ("double", How::Taps(2)), ("triple", How::Taps(3)), ("four", How::Taps(4)), ("double_hold", How::Hold(1))];

impl How {
    pub fn of(name: &str) -> How {
        HOWS.iter().find(|h| h.0 == name).map_or(How::Taps(1), |h| h.1)
    }

    /// As it is told to the player, with the button's name or icon.
    pub fn told(self, button: &str) -> String {
        match self {
            How::Taps(1) => button.into(),
            How::Taps(2) => format!("{button} twice"),
            How::Taps(n) => format!("{button} {n} times"),
            How::Hold(0) => format!("Hold {button}"),
            How::Hold(_) => format!("Tap {button}, then hold it"),
        }
    }
}

/// Held this long is held; let go sooner it was a tap, and the next one belongs to it when it comes soon after.
const HELD: Duration = Duration::from_millis(450);
const GAP: Duration = Duration::from_millis(350);

/// The presses of one button (or key), while another is held: once for each time it is pressed as it should be.
#[derive(Default)]
pub struct Combo {
    /// A button already down when this starts isn't a press.
    let_go: bool,
    /// Presses in a row up to now, the one held now among them; when that began, and when the last ended.
    count: u8,
    down: Option<Instant>,
    up: Option<Instant>,
}

impl Combo {
    /// `hold`: what has to be held with it is. `alone`: no other shortcut is on this button; else so many presses count
    /// only once no more of them come.
    pub fn step(&mut self, hold: bool, press: bool, how: How, alone: bool, now: Instant) -> bool {
        let new = press && self.let_go;
        self.let_go = !press;
        if new {
            let soon = self.up.is_some_and(|t| now.saturating_duration_since(t) <= GAP);
            self.count = if !hold { 0 } else if soon { self.count.saturating_add(1) } else { 1 };
            self.down = Some(now);
        } else if !press && let Some(t) = self.down.take() {
            if now.saturating_duration_since(t) >= HELD {
                self.count = 0;
            }
            self.up = Some(now);
        }
        let done = match how {
            How::Taps(n) if alone => new && self.count == n,
            How::Taps(n) => self.count == n && self.down.is_none() && self.up.is_some_and(|t| now.saturating_duration_since(t) > GAP),
            How::Hold(n) => hold && self.count == n + 1 && self.down.is_some_and(|t| now.saturating_duration_since(t) >= HELD),
        };
        if done {
            self.count = 0;
        }
        done
    }

    pub fn forget(&mut self) {
        *self = Combo::default();
    }
}

/// Which the player uses now, a controller or the keyboard and mouse: whichever was used last. As aLogs tells it for the
/// label of its button (overlay_button.rs InputWatch): Windows' time of the last input can't say, it moves for a
/// controller too, and a stick may move the pointer and a button click, so the mouse counts only once the controller has
/// been left alone for `PAD_MOUSE`.
#[derive(Default)]
pub struct Using {
    pub pad: bool,
    keys: Option<Keys>,
    pad_at: Option<Instant>,
}

const PAD_MOUSE: Duration = Duration::from_millis(500);

/// The keys and mouse buttons held (a bit for each of Windows' key codes) and where the pointer is.
#[derive(Clone, Copy, Default, PartialEq)]
pub struct Keys {
    pub held: [u64; 4],
    pub pointer: (i32, i32),
}

impl Keys {
    /// Used since `before`: a key newly down, or (`mouse`) a mouse button or the pointer moved more than 2 px.
    fn since(&self, before: &Keys, mouse: bool) -> bool {
        // the mouse's buttons: codes 1, 2, 4, 5 and 6
        let not = if mouse { 0 } else { 0b111_0110 };
        (0..4).any(|i| self.held[i] & !before.held[i] & !(if i == 0 { not } else { 0 }) != 0)
            || mouse && ((self.pointer.0 - before.pointer.0).abs() > 2 || (self.pointer.1 - before.pointer.1).abs() > 2)
    }
}

impl Using {
    pub fn step(&mut self, pad: bool, keys: Keys, now: Instant) -> bool {
        if pad {
            self.pad_at = Some(now);
        }
        let mouse = self.pad_at.is_none_or(|t| now.saturating_duration_since(t) > PAD_MOUSE);
        if pad {
            self.pad = true;
        } else if self.keys.is_some_and(|before| keys.since(&before, mouse)) {
            self.pad = false;
        }
        self.keys = Some(keys);
        self.pad
    }
}

/// The keys held and the pointer now. (Not the codes some drivers give a controller's buttons, 0xC3 to 0xDA.)
pub fn keys_now() -> Keys {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::Foundation::POINT;
        use windows_sys::Win32::UI::WindowsAndMessaging::GetCursorPos;
        let mut k = Keys::default();
        for code in (1..=0xFEi32).filter(|c| !(0xC3..=0xDA).contains(c)) {
            if alogs_sanctum::input::key_held(code) {
                k.held[code as usize / 64] |= 1 << (code % 64);
            }
        }
        let mut p = POINT { x: 0, y: 0 };
        if GetCursorPos(&raw mut p) != 0 {
            k.pointer = (p.x, p.y);
        }
        return k;
    }
    #[cfg(not(windows))]
    Keys::default()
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

    /// A key has one name: the program's is the page's, and the page has one list of them for all its tabs.
    #[test]
    fn a_key_is_called_the_same_everywhere() {
        let list = include_str!("../page/settings.js").split("const NAMES = { 0: \"None\", ").nth(1).and_then(|t| t.split("\" };").next()).unwrap();
        let names: Vec<(i32, String)> = list.split("\", ").map(|e| e.split_once(": \"").map(|(code, name)| (code.parse().unwrap(), name.replace("\\\\", "\\"))).unwrap()).collect();
        assert!(names.len() > 30 && names.iter().all(|(code, name)| key_name(*code) == *name), "{names:?}");
        assert!(!include_str!("../page/index.html").contains("\"Insert\""), "the Collection tab with names of its own: Page Up was \"key 33\" there");
    }

    #[test]
    fn a_combination_counts_once_and_only_with_the_other_held() {
        let (mut c, now) = (Combo::default(), Instant::now());
        let mut step = |hold: bool, press: bool| c.step(hold, press, How::Taps(1), true, now);
        assert!(!step(true, true), "down already when it starts");
        assert!(!step(true, false) && step(true, true) && !step(true, true), "once a press");
        assert!(!step(false, false) && !step(false, true), "alone it is the game's, or aLogs' switch");
        assert!(!step(true, true), "the other held only after it: not a press");
        assert!(!step(true, false) && step(true, true));
    }

    /// Every way to press, played as it is polled: (ms down, ms up after it) for each press.
    #[test]
    fn each_way_to_press_is_told_from_the_others() {
        let t = Instant::now();
        let play = |how: How, alone: bool, presses: &[(u64, u64)]| -> Vec<u64> {
            let (mut c, mut at, mut got) = (Combo::default(), 0u64, vec![]);
            let mut run = |press: bool, ms: u64| for _ in 0..ms / 12 {
                at += 12;
                if c.step(true, press, how, alone, t + Duration::from_millis(at)) {
                    got.push(at);
                }
            };
            run(false, 120);
            for (down, up) in presses {
                run(true, *down);
                run(false, *up);
            }
            got
        };
        let (tap, held, rest) = ((96, 144), (960, 600), (96, 600));
        let ways: [(&str, &[(u64, u64)]); 6] = [("press", &[rest]), ("hold", &[held]), ("double", &[tap, rest]), ("triple", &[tap, tap, rest]), ("four", &[tap, tap, tap, rest]), ("double_hold", &[tap, held])];
        for (name, how) in HOWS {
            for (made, presses) in ways {
                // with another shortcut on the button only the very one; (a press held long is no press then)
                assert_eq!(play(how, false, presses).len(), usize::from(name == made), "{name}: {made}");
            }
            assert_eq!(play(how, true, ways.iter().find(|w| w.0 == name).unwrap().1).len(), 1, "{name} alone");
        }
        // told while it is still held, not once let go; and two slow presses are no double
        assert!(play(How::Hold(1), true, &[tap, held])[0] < 120 + 240 + 480);
        assert!(play(How::Taps(2), true, &[(96, 480), rest]).is_empty() && play(How::Hold(0), true, &[tap, tap, tap]).is_empty());
        // running with a stick pressed for long, now and then: nothing of the sticks' own shortcut
        assert!(play(How::Hold(1), true, &[held, held, rest, held]).is_empty());
        assert_eq!(How::of("double_hold").told("LS"), "Tap LS, then hold it");
    }

    #[test]
    fn what_was_used_last_is_what_is_shown() {
        let t = Instant::now();
        let at = |ms: u64| t + Duration::from_millis(ms);
        let keys = |code: usize, x: i32| { let mut k = Keys { pointer: (x, 0), ..Keys::default() }; if code > 0 { k.held[code / 64] |= 1 << (code % 64); } k };
        let mut u = Using::default();
        assert!(!u.step(false, keys(0, 0), at(0)) && u.step(true, keys(0, 0), at(10)) && u.step(false, keys(0, 0), at(900)), "the pad put down: still the pad");
        assert!(!u.step(false, keys(0, 9), at(950)), "the mouse");
        // the controller's stick moves the pointer, its button clicks: still the controller, and after it is let go
        assert!(u.step(true, keys(0, 50), at(1000)) && u.step(false, keys(1, 90), at(1100)) && u.step(false, keys(0, 130), at(1400)));
        assert!(u.step(false, keys(0, 130), at(1600)) && u.step(false, keys(0, 131), at(2000)), "a pointer at rest");
        assert!(!u.step(false, keys(0x57, 131), at(2100)), "W");
        assert!(u.step(true, keys(0x57, 131), at(2200)) && u.step(false, keys(0x57, 131), at(2210)), "a key held on isn't new");
        assert!(!u.step(false, keys(0x44, 131), at(2220)), "a key counts at once");
    }

    #[test]
    fn steams_own_pair_is_no_shortcut() {
        assert!(pair(RB, XBOX) && pair(LB, Y) && pair(XBOX, RB));
        assert!(!pair(LB, XBOX) && !pair(XBOX, LB) && !pair(RB, RB) && !pair(RB, 0) && !pair(3, XBOX) && !pair(0, 0));
        assert!(pair(0, XBOX) && pair(0, LB), "nothing held");
    }

    #[test]
    fn the_make_of_a_controller() {
        use crate::icons::Make;
        assert_eq!(made_by(0x054C, 0x0CE6, 1, 5), Some(Make::Ps5));
        assert_eq!(made_by(0x054C, 0x09CC, 1, 5), Some(Make::Ps4));
        assert_eq!(made_by(0x057E, 0x2009, 1, 5), Some(Make::Switch));
        assert_eq!((made_by(0x045E, 0x028E, 1, 5), made_by(0x054C, 0x0CE6, 12, 1)), (None, None));
        println!("here: {:?}", make());
    }

    #[test]
    fn a_press_is_one_shortcuts_only() {
        // Xbox alone, and Xbox with View held
        let (alone, with) = ((0, XBOX), (0x20, XBOX));
        assert!(pad_ready(alone, with, XBOX) && !pad_ready(with, alone, XBOX));
        assert!(!pad_ready(alone, with, XBOX | 0x20) && pad_ready(with, alone, XBOX | 0x20));
        assert!(!pad_ready(alone, with, XBOX | LB) && !pad_ready(alone, with, XBOX | RT), "with a shoulder button held it is another's");
        assert!(pad_ready((0, LB), with, LB), "but its own");
        // ] alone, and with Ctrl held; Shift held (running) doesn't matter
        let down = |keys: &'static [i32]| move |k: i32| keys.contains(&k);
        assert!(ready((0, 221), (17, 221), down(&[221, 16])) && !ready((0, 221), (17, 221), down(&[221, 17])) && ready((17, 221), (0, 221), down(&[221, 17])));
        assert!(ready((0, 221), (17, 219), down(&[221, 17])), "another key's");
    }
}
