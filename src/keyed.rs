//! The window our pins over the game's full map are drawn in: one Windows can keep out of copies of the screen.
//!
//! aLogs' own overlay window (`alogs_capture::layered`) is drawn with a see-through value for every pixel, and Windows
//! 10 keeps no such window out of a copy of the screen: `SetWindowDisplayAffinity` fails on it with error 8 (tried on
//! Windows 10 19045, 22 Dec 2026). Where aLogs reads the game from a copy of the screen, our pins were then in the
//! pictures the full map is read from. Left out of them where they lay, they still covered most of a map zoomed far
//! out, and too little of it was left to line the art up with: the view was lost, the pins went, it was found, and
//! they came back, every second or so.
//!
//! A window with one see-through colour is kept out (the same call succeeds, and a copy of the screen then shows what
//! is behind it: tried the same day). So this one is such a window: every pixel is either a pin's colour or the
//! see-through one. Soft edges and half-seen pins are drawn as a fine pattern of the two.

/// The window: two of them, one on the screen and one waiting off it. What is to be shown next is drawn in the one
/// waiting, which is then put on the screen as the other is taken off: a window given another size and place shows what
/// it had, there, until it is drawn anew, and that was a flash at every new drawing.
pub struct Keyed {
    windows: [usize; 2],
    front: std::cell::Cell<usize>,
}

/// How see-through a pixel may be and still be drawn, by where it is in a 4 x 4 square: more of them the more solid it
/// is, in a pattern too fine to see as one at a game's size.
const PATTERN: [u8; 16] = [8, 136, 40, 168, 200, 72, 232, 104, 56, 184, 24, 152, 248, 120, 216, 88];
/// The see-through colour (blue, green, red): a pin's own pixel of exactly this is drawn a shade off it.
const KEY: [u8; 3] = [255, 0, 255];

/// Premultiplied RGBA (as tiny-skia draws) into the window's pixels (blue, green, red, nothing).
fn keyed(rgba: &[u8], w: usize, out: &mut Vec<u8>) {
    out.clear();
    out.resize(rgba.len(), 0);
    for (i, (p, o)) in rgba.chunks_exact(4).zip(out.chunks_exact_mut(4)).enumerate() {
        let a = p[3];
        if a == 0 || a < PATTERN[(i % w % 4) + (i / w % 4) * 4] {
            o[..3].copy_from_slice(&KEY);
            continue;
        }
        let plain = |c: u8| if a == 255 { c } else { ((u32::from(c) * 255 + u32::from(a) / 2) / u32::from(a)).min(255) as u8 };
        let (r, g, b) = (plain(p[0]), plain(p[1]), plain(p[2]));
        o[..3].copy_from_slice(&[if [b, g, r] == KEY { 254 } else { b }, g, r]);
    }
}

/// The window's pixels from premultiplied RGBA (`w` across), for `show_ready`.
pub fn ready(rgba: &[u8], w: usize) -> Vec<u8> {
    let mut out = vec![];
    keyed(rgba, w.max(1), &mut out);
    out
}

impl Keyed {
    pub fn new() -> Option<Keyed> {
        Some(Keyed { windows: [imp::create()?, imp::create()?], front: std::cell::Cell::new(0) })
    }

    /// Show premultiplied RGBA pixels (`w` x `h`) as the whole window, at screen (x, y).
    #[cfg(test)]
    pub fn show_premultiplied(&self, rgba: &[u8], w: i32, h: i32, x: i32, y: i32) -> bool {
        if w <= 0 || h <= 0 || rgba.len() < (w * h * 4) as usize {
            return false;
        }
        self.show_ready(ready(&rgba[..(w * h * 4) as usize], w as usize), w, h, x, y)
    }

    /// Show pixels made `ready` (`w` x `h`) as the whole window, at screen (x, y). Making them ready is most of the
    /// work (11 to 28 ms for a 4K window, the_cost_by_hand, 22 Dec 2026) and can be done on any thread; this is 1 to
    /// 3 ms while the window keeps its size, and some 19 the first time it has a size.
    pub fn show_ready(&self, bits: Vec<u8>, w: i32, h: i32, x: i32, y: i32) -> bool {
        if w <= 0 || h <= 0 || bits.len() < (w * h * 4) as usize {
            return false;
        }
        let (next, last) = (self.windows[1 - self.front.get()], self.windows[self.front.get()]);
        {
            // (kept for the window to draw itself from whenever Windows asks it to)
            let mut all = imp::SHOWN.lock().unwrap();
            if !all.iter().any(|a| a.0 == next) {
                all.push((next, vec![], 0, 0));
            }
            let shown = all.iter_mut().find(|a| a.0 == next).unwrap();
            (shown.1, shown.2, shown.3) = (bits, w, h);
        }
        let ok = imp::show(next, w, h, x, y);
        imp::park(last);
        self.front.set(1 - self.front.get());
        ok
    }

    /// The one on the screen put somewhere else, as it is.
    pub fn move_to(&self, x: i32, y: i32) {
        imp::move_to(self.windows[self.front.get()], x, y);
    }

    /// Off the screen, kept for the next time.
    pub fn park(&self) -> bool {
        self.windows.iter().fold(true, |ok, w| imp::park(*w) && ok)
    }

    /// Clicks go to whatever is under the window (on), or the window takes them (off: its menu).
    pub fn click_through(&self, on: bool) {
        self.windows.iter().for_each(|w| imp::click_through(*w, on));
    }

    /// Out of (or back in) copies of the screen. Whether it is so now.
    pub fn hide_from_capture(&self, on: bool) -> bool {
        self.windows.iter().fold(true, |ok, w| imp::hide_from_capture(*w, on) && ok)
    }

    /// Clicked since this was last asked.
    pub fn clicked(&self) -> bool {
        imp::CLICKED.swap(false, std::sync::atomic::Ordering::Relaxed)
    }
}

impl Drop for Keyed {
    fn drop(&mut self) {
        self.windows.iter().for_each(|w| imp::destroy(*w));
    }
}

#[cfg(windows)]
mod imp {
    use std::sync::atomic::{AtomicBool, Ordering};
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::Graphics::Gdi::*;
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    pub static CLICKED: AtomicBool = AtomicBool::new(false);
    /// Each window's pixels (blue, green, red, nothing), and how many across and down.
    pub static SHOWN: std::sync::Mutex<Vec<(usize, Vec<u8>, i32, i32)>> = std::sync::Mutex::new(Vec::new());
    /// WDA_EXCLUDEFROMCAPTURE: shown on the screen, in no copy of it.
    const OUT_OF_COPIES: u32 = 0x11;

    unsafe extern "system" fn proc_(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        match m {
            WM_LBUTTONDOWN => {
                CLICKED.store(true, Ordering::Relaxed);
                0
            }
            WM_MOUSEACTIVATE => MA_NOACTIVATE as LRESULT,
            // (all of it is drawn at once: nothing is rubbed out first)
            WM_ERASEBKGND => 1,
            // drawn when Windows asks: what is drawn straight after the window is given another size is lost
            WM_PAINT => unsafe {
                let mut ps: PAINTSTRUCT = std::mem::zeroed();
                let dc = BeginPaint(h, &mut ps);
                let all = SHOWN.lock().unwrap();
                if let Some((_, bits, w, h)) = all.iter().find(|a| a.0 == h as usize).filter(|a| !dc.is_null() && a.2 > 0 && a.3 > 0 && a.1.len() >= (a.2 * a.3 * 4) as usize) {
                    let mut bmi: BITMAPINFO = std::mem::zeroed();
                    bmi.bmiHeader = BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: *w, biHeight: -*h, biPlanes: 1, biBitCount: 32,
                        biCompression: 0, biSizeImage: 0, biXPelsPerMeter: 0, biYPelsPerMeter: 0, biClrUsed: 0, biClrImportant: 0 };
                    SetDIBitsToDevice(dc, 0, 0, *w as u32, *h as u32, 0, 0, 0, *h as u32, bits.as_ptr().cast(), &bmi, DIB_RGB_COLORS);
                }
                EndPaint(h, &ps);
                0
            },
            _ => unsafe { DefWindowProcW(h, m, w, l) },
        }
    }

    pub fn create() -> Option<usize> {
        unsafe {
            let module = GetModuleHandleW(std::ptr::null());
            let class: Vec<u16> = "IdyllHelperOverMap".encode_utf16().chain([0]).collect();
            let wc = WNDCLASSW { style: 0, lpfnWndProc: Some(proc_), cbClsExtra: 0, cbWndExtra: 0, hInstance: module, hIcon: std::ptr::null_mut(),
                hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW), hbrBackground: std::ptr::null_mut(), lpszMenuName: std::ptr::null(), lpszClassName: class.as_ptr() };
            RegisterClassW(&wc); // (already registered: fine)
            let title: Vec<u16> = "Idyll Helper".encode_utf16().chain([0]).collect();
            let h = CreateWindowExW(WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT, class.as_ptr(), title.as_ptr(), WS_POPUP,
                -32000, -32000, 1, 1, std::ptr::null_mut(), std::ptr::null_mut(), module, std::ptr::null());
            if h.is_null() {
                return None;
            }
            let key = u32::from(super::KEY[2]) | u32::from(super::KEY[1]) << 8 | u32::from(super::KEY[0]) << 16;
            if SetLayeredWindowAttributes(h, key, 0, LWA_COLORKEY) == 0 {
                DestroyWindow(h);
                return None;
            }
            ShowWindow(h, SW_SHOWNOACTIVATE);
            Some(h as usize)
        }
    }

    pub fn show(hwnd: usize, w: i32, h: i32, x: i32, y: i32) -> bool {
        unsafe {
            let hwnd = hwnd as HWND;
            // its size off the screen, drawn there (proc_'s WM_PAINT, now), then where it is wanted
            SetWindowPos(hwnd, HWND_TOPMOST, -32000, -32000, w, h, SWP_NOACTIVATE);
            InvalidateRect(hwnd, std::ptr::null(), 0);
            UpdateWindow(hwnd);
            SetWindowPos(hwnd, HWND_TOPMOST, x, y, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE) != 0
        }
    }

    pub fn move_to(hwnd: usize, x: i32, y: i32) {
        unsafe { SetWindowPos(hwnd as HWND, std::ptr::null_mut(), x, y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE) };
    }

    pub fn park(hwnd: usize) -> bool {
        unsafe { SetWindowPos(hwnd as HWND, std::ptr::null_mut(), -32000, -32000, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE) != 0 }
    }

    pub fn click_through(hwnd: usize, on: bool) {
        unsafe {
            let style = GetWindowLongW(hwnd as HWND, GWL_EXSTYLE) as u32;
            let style = if on { style | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE } else { style & !WS_EX_TRANSPARENT };
            SetWindowLongW(hwnd as HWND, GWL_EXSTYLE, style as i32);
        }
    }

    pub fn hide_from_capture(hwnd: usize, on: bool) -> bool {
        unsafe {
            let want = if on { OUT_OF_COPIES } else { 0 };
            SetWindowDisplayAffinity(hwnd as HWND, want);
            let mut now = u32::MAX;
            GetWindowDisplayAffinity(hwnd as HWND, &mut now) != 0 && now == OUT_OF_COPIES
        }
    }

    pub fn destroy(hwnd: usize) {
        unsafe { DestroyWindow(hwnd as HWND) };
    }
}

#[cfg(not(windows))]
mod imp {
    use std::sync::atomic::AtomicBool;
    pub static CLICKED: AtomicBool = AtomicBool::new(false);
    pub fn create() -> Option<usize> {
        None
    }
    pub static SHOWN: std::sync::Mutex<Vec<(usize, Vec<u8>, i32, i32)>> = std::sync::Mutex::new(Vec::new());
    pub fn show(_: usize, _: i32, _: i32, _: i32, _: i32) -> bool {
        false
    }
    pub fn move_to(_: usize, _: i32, _: i32) {}
    pub fn park(_: usize) -> bool {
        false
    }
    pub fn click_through(_: usize, _: bool) {}
    pub fn hide_from_capture(_: usize, _: bool) -> bool {
        false
    }
    pub fn destroy(_: usize) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    /// By hand: the window for a second and a half at (4, 300) of the screen, a square of four colours with a
    /// see-through middle and a half-seen right half; kept out of copies of the screen with `OW_HIDE` set. A copy of
    /// the screen taken meanwhile shows whether it is drawn, and whether it is in the copy.
    #[test]
    #[ignore]
    fn the_window_by_hand() {
        let (w, h) = (64usize, 64usize);
        let mut rgba = vec![0u8; w * h * 4];
        for y in 0..h {
            for x in 0..w {
                let middle = (24..40).contains(&x) && (24..40).contains(&y);
                let a: u32 = if middle { 0 } else if x >= 48 { 128 } else { 255 };
                let (r, g, b): (u32, u32, u32) = if y < 32 { (250, 220, 40) } else { (40, 120, 250) };
                rgba[(y * w + x) * 4..(y * w + x) * 4 + 4].copy_from_slice(&[(r * a / 255) as u8, (g * a / 255) as u8, (b * a / 255) as u8, a as u8]);
            }
        }
        crate::true_pixels();
        let win = Keyed::new().expect("the window");
        let unseen = win.hide_from_capture(std::env::var("OW_HIDE").is_ok());
        assert!(win.show_premultiplied(&rgba, w as i32, h as i32, 4, 300));
        println!("shown; out of copies of the screen: {unseen}");
        let until = std::time::Instant::now() + std::time::Duration::from_millis(1500);
        while std::time::Instant::now() < until {
            alogs_capture::layered::pump();
            std::thread::sleep(std::time::Duration::from_millis(15));
        }
        win.park();
    }

    /// By hand: how long a whole 4K window takes to be made ready and to be put on the screen (nearly all of it
    /// see-through, a few dots; on the screen for a third of a second).
    #[test]
    #[ignore]
    fn the_cost_by_hand() {
        let (w, h) = (3840usize, 2160usize);
        let mut rgba = vec![0u8; w * h * 4];
        for i in (0..w * h).step_by(40_007) {
            rgba[i * 4..i * 4 + 4].copy_from_slice(&[250, 220, 40, 255]);
        }
        crate::true_pixels();
        let win = Keyed::new().expect("the window");
        win.hide_from_capture(true);
        for round in 0..6 {
            let t = std::time::Instant::now();
            let mut out = vec![];
            keyed(&rgba, w, &mut out);
            let made = t.elapsed();
            let t = std::time::Instant::now();
            assert!(win.show_premultiplied(&rgba, w as i32, h as i32, 0, 0));
            let all = t.elapsed();
            println!("round {round}: pixels made ready {:.1} ms; made ready and shown {:.1} ms (shown alone {:.1})", made.as_secs_f64() * 1e3, all.as_secs_f64() * 1e3, (all.saturating_sub(made)).as_secs_f64() * 1e3);
            let until = std::time::Instant::now() + std::time::Duration::from_millis(50);
            while std::time::Instant::now() < until {
                alogs_capture::layered::pump();
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        }
        win.park();
    }

    /// Solid pixels keep their colour, see-through ones are the see-through colour, half-seen ones are one or the
    /// other in a fine pattern (about as many as they are solid), and a pin's own pixel is never the see-through one.
    #[test]
    fn every_pixel_is_a_pins_colour_or_the_see_through_one() {
        let (w, h) = (16usize, 16usize);
        let px = |r: u8, g: u8, b: u8, a: u8| [((u32::from(r) * u32::from(a) + 127) / 255) as u8, ((u32::from(g) * u32::from(a) + 127) / 255) as u8, ((u32::from(b) * u32::from(a) + 127) / 255) as u8, a];
        let mut out = vec![];
        let all = |p: [u8; 4]| p.iter().copied().cycle().take(w * h * 4).collect::<Vec<u8>>();
        keyed(&all(px(10, 200, 30, 255)), w, &mut out);
        assert!(out.chunks_exact(4).all(|o| o[..3] == [30, 200, 10]), "solid: its own colour, blue first");
        keyed(&all([0, 0, 0, 0]), w, &mut out);
        assert!(out.chunks_exact(4).all(|o| o[..3] == KEY), "nothing there: see-through");
        keyed(&all(px(10, 200, 30, 128)), w, &mut out);
        let drawn = out.chunks_exact(4).filter(|o| o[..3] != KEY).count();
        assert_eq!(drawn, w * h / 2, "half solid: half of the pixels");
        assert!(out.chunks_exact(4).filter(|o| o[..3] != KEY).all(|o| o[0].abs_diff(30) <= 1 && o[1].abs_diff(200) <= 1 && o[2].abs_diff(10) <= 1), "in its own colour, not a darker one");
        keyed(&all(px(255, 0, 255, 255)), w, &mut out);
        assert!(out.chunks_exact(4).all(|o| o[..3] == [254, 0, 255]), "a pin's own magenta is a shade off the see-through one");
    }
}
