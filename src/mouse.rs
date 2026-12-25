//! The mouse as it goes, event by event, while our pins are over the game's full map.
//!
//! The pins go with the mouse while it drags the game's map (draw.rs, `Drag`). Asked where it is once every drawn
//! frame, the mouse was known every 17 ms: a button let go between two of those left the pins short of the map by what
//! the hand went on meanwhile, one pressed between two put them ahead: 20 to 55 px either way at the end of a stroke
//! as fast as the owner's (the pins' trace against the views after each stroke, 22 Dec 2026), and a third of a second
//! of sliding back each time.
//!
//! Windows tells any program that asks of every move and button of the mouse as it happens (raw input, to a window
//! that takes no part in anything: nothing is held up for it and nothing is sent anywhere). So a thread of its own
//! listens while the pins are over the map, and notes for each: when, where the pointer was then, which buttons were
//! down, and how far the wheel turned. It only listens: it presses and moves nothing.

use std::sync::{Arc, Mutex};
use std::time::Instant;

/// One thing the mouse did: when, where the pointer was (screen px), the buttons down after it (1 left, 2 right, 4
/// middle), and the wheel's turn (120 a notch, away from the hand positive).
pub type Did = (Instant, (i32, i32), u8, i32);

/// The listening thread. Dropped, it stops.
pub struct Hand {
    did: Arc<Mutex<Vec<Did>>>,
    thread: u32,
    run: Option<std::thread::JoinHandle<()>>,
}

/// The buttons after a raw mouse report's button flags (down and up for left, right and middle, in that order of
/// bits), from those before it.
fn buttons(before: u8, flags: u16) -> u8 {
    let mut b = before;
    for (bit, down, up) in [(1u8, 0x0001u16, 0x0002u16), (2, 0x0004, 0x0008), (4, 0x0010, 0x0020)] {
        if flags & down != 0 {
            b |= bit;
        }
        if flags & up != 0 {
            b &= !bit;
        }
    }
    b
}

/// Whether these buttons drag the game's map: the left one alone does. Any button counted before: with the right or
/// the middle one the game's map stands, and the pins went off with the mouse by 125 to 146 px, then came back (dragged
/// so in the game, 23 Dec 2026). With the buttons swapped in Windows it is not known which of the two the game takes
/// for the left: either counts there, and the views taken say whether the map goes (tracker.rs).
pub fn drags(down: u8, swapped: bool) -> bool {
    down & if swapped { 3 } else { 1 } != 0
}

/// The left and right buttons are swapped in Windows' settings.
pub fn swapped() -> bool {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_SWAPBUTTON};
        return GetSystemMetrics(SM_SWAPBUTTON) != 0;
    }
    #[cfg(not(windows))]
    false
}

impl Hand {
    /// Start listening. None where it can't be done (the pins then go by what is asked every frame, as before).
    pub fn start() -> Option<Hand> {
        let did = Arc::new(Mutex::new(Vec::new()));
        let (tx, rx) = std::sync::mpsc::channel();
        let theirs = did.clone();
        let run = std::thread::spawn(move || imp::listen(&theirs, &tx));
        match rx.recv_timeout(std::time::Duration::from_secs(2)) {
            Ok(Some(thread)) => Some(Hand { did, thread, run: Some(run) }),
            _ => None,
        }
    }

    /// What the mouse did since this was last asked, in order.
    pub fn take(&self) -> Vec<Did> {
        std::mem::take(&mut *self.did.lock().unwrap())
    }
}

impl Drop for Hand {
    fn drop(&mut self) {
        imp::stop(self.thread);
        if let Some(run) = self.run.take() {
            let _ = run.join();
        }
    }
}

#[cfg(windows)]
mod imp {
    use super::{Did, buttons};
    use std::sync::{Arc, Mutex};
    use std::time::Instant;
    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::System::Threading::GetCurrentThreadId;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
    use windows_sys::Win32::UI::Input::{GetRawInputData, HRAWINPUT, RAWINPUTDEVICE, RAWINPUTHEADER, RID_INPUT, RIDEV_INPUTSINK, RIDEV_REMOVE, RegisterRawInputDevices};
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    /// A raw mouse report after its header: flags (2 bytes, 2 unused), button flags (2), button data (2: the wheel's
    /// turn), then what is not read here.
    const BUTTON_FLAGS: usize = 4;
    const BUTTON_DATA: usize = 6;
    const WHEEL: u16 = 0x0400;

    pub fn listen(did: &Arc<Mutex<Vec<Did>>>, started: &std::sync::mpsc::Sender<Option<u32>>) {
        unsafe {
            let class: Vec<u16> = "STATIC".encode_utf16().chain([0]).collect();
            // a window only for messages: never on the screen, never in front, in no list of windows
            let hwnd = CreateWindowExW(0, class.as_ptr(), std::ptr::null(), 0, 0, 0, 0, 0, HWND_MESSAGE, std::ptr::null_mut(), GetModuleHandleW(std::ptr::null()), std::ptr::null());
            let mouse = |flags, target| RAWINPUTDEVICE { usUsagePage: 1, usUsage: 2, dwFlags: flags, hwndTarget: target };
            if hwnd.is_null() || RegisterRawInputDevices(&mouse(RIDEV_INPUTSINK, hwnd), 1, std::mem::size_of::<RAWINPUTDEVICE>() as u32) == 0 {
                if !hwnd.is_null() {
                    DestroyWindow(hwnd);
                }
                let _ = started.send(None);
                return;
            }
            let _ = started.send(Some(GetCurrentThreadId()));
            let held = |key: i32| GetAsyncKeyState(key) < 0;
            let mut down = u8::from(held(0x01)) | u8::from(held(0x02)) << 1 | u8::from(held(0x04)) << 2;
            let header = std::mem::size_of::<RAWINPUTHEADER>();
            let mut msg: MSG = std::mem::zeroed();
            while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                if msg.message == WM_INPUT {
                    let mut raw = [0u64; 12];
                    let mut len = std::mem::size_of_val(&raw) as u32;
                    let got = GetRawInputData(msg.lParam as HRAWINPUT, RID_INPUT, raw.as_mut_ptr().cast(), &mut len, header as u32);
                    let bytes = std::slice::from_raw_parts(raw.as_ptr().cast::<u8>(), std::mem::size_of_val(&raw));
                    // (a mouse's report: the header's first number is 0)
                    if got != u32::MAX && got as usize >= header + 8 && u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) == 0 {
                        let two = |at: usize| u16::from_le_bytes([bytes[header + at], bytes[header + at + 1]]);
                        let flags = two(BUTTON_FLAGS);
                        down = buttons(down, flags);
                        let wheel = if flags & WHEEL != 0 { i32::from(two(BUTTON_DATA) as i16) } else { 0 };
                        let mut p = POINT { x: 0, y: 0 };
                        if GetCursorPos(&mut p) != 0 {
                            let mut all = did.lock().unwrap();
                            // (never more than a few seconds' worth, should nobody take them)
                            if all.len() < 20_000 {
                                all.push((Instant::now(), (p.x, p.y), down, wheel));
                            }
                        }
                    }
                }
                DispatchMessageW(&msg);
            }
            RegisterRawInputDevices(&mouse(RIDEV_REMOVE, std::ptr::null_mut()), 1, std::mem::size_of::<RAWINPUTDEVICE>() as u32);
            DestroyWindow(hwnd);
        }
    }

    pub fn stop(thread: u32) {
        unsafe { PostThreadMessageW(thread, WM_QUIT, 0, 0) };
    }
}

#[cfg(not(windows))]
mod imp {
    use super::Did;
    use std::sync::{Arc, Mutex};
    pub fn listen(_: &Arc<Mutex<Vec<Did>>>, started: &std::sync::mpsc::Sender<Option<u32>>) {
        let _ = started.send(None);
    }
    pub fn stop(_: u32) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The buttons after a report: down and up for each, several in one report, and none for one that only moved.
    #[test]
    fn the_buttons_are_told_from_each_report() {
        assert_eq!(buttons(0, 0x0001), 1, "left down");
        assert_eq!(buttons(1, 0x0002), 0, "left up");
        assert_eq!(buttons(1, 0x0004), 3, "right down with left held");
        assert_eq!(buttons(3, 0x0002 | 0x0010), 6, "left up and middle down in one");
        assert_eq!(buttons(5, 0), 5, "only moved");
        assert_eq!(buttons(0, 0x0001 | 0x0002), 0, "down and up within one report: up");
        assert_eq!(buttons(0, 0x0400), 0, "the wheel is no button");
    }

    #[test]
    fn only_the_left_button_drags_the_map() {
        // left, right, middle, left with right, right with middle
        assert_eq!([1, 2, 4, 3, 6, 0].map(|d| drags(d, false)), [true, false, false, true, false, false]);
        assert_eq!([1, 2, 4, 3, 6, 0].map(|d| drags(d, true)), [true, true, false, true, true, false]);
    }

    /// By hand: listen for three seconds and say how many things the mouse did, how many with a button down, and how
    /// far the wheel turned (move, click and turn it meanwhile).
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn listen_by_hand() {
        crate::true_pixels();
        let hand = Hand::start().expect("listening");
        // (where the pointer is, asked 300 times meanwhile: whether it moved at all)
        let mut asked = std::collections::HashSet::new();
        for _ in 0..300 {
            #[cfg(windows)]
            unsafe {
                let mut p = windows_sys::Win32::Foundation::POINT { x: 0, y: 0 };
                windows_sys::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut p);
                asked.insert((p.x, p.y));
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        println!("the pointer was in {} places when asked", asked.len());
        let did = hand.take();
        println!("{} things in 3 s; {} with a button down; the wheel turned {}; first {:?}, last {:?}", did.len(), did.iter().filter(|d| d.2 != 0).count(),
            did.iter().map(|d| d.3).sum::<i32>(), did.first().map(|d| d.1), did.last().map(|d| d.1));
        drop(hand);
    }
}
