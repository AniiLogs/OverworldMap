//! The window our pins over the game's full map are drawn in where the graphics card's (card.rs) cannot be had: one
//! Windows can keep out of copies of the screen.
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

/// The window: two of them (`Pane`), one seen and one not. What is to be shown next is drawn in the one not seen,
/// where it belongs, and then the two change places: a window given another place shows what it had, there, until it is
/// drawn anew, and that was a flash at every new drawing.
///
/// Each has a thread of its own, which makes the drawing and paints it. Painting all of a 4K window takes Windows 40 to
/// 58 ms while the game has the graphics card (the map dragged by a program with the pins' trace beside it, 22 Dec
/// 2026), and painted from the drawing loop that was as long as the pins stood still under a map that moved, at every
/// new drawing: six times in the half second after one stroke. The loop itself only moves the pane that is seen and
/// changes the two over, neither of which waits for anything.
///
/// What no way of painting gets round: when a window as large as the screen comes to show a new picture, Windows
/// draws no frame of the whole screen for some 30 ms, the game's picture with it. A small square of it painted costs
/// nothing; 300 small squares all over it, or the two panes changed over after one was painted, cost those 30 ms
/// each time, in copies of the screen or out of them (scratch stall.py, the screen's own frames timed meanwhile, 22
/// Dec 2026). Moving a pane, or taking it off and putting it back, costs nothing. So a new drawing is asked for only
/// while the game's map stands, where a frame not drawn is not seen (draw.rs).
pub struct Keyed {
    panes: [Pane; 2],
    /// Which pane is seen (when one is: `shown`).
    front: std::cell::Cell<usize>,
    shown: std::cell::Cell<bool>,
    /// The drawing asked of the pane not seen, by its number; whether that pane has since been put where its drawing
    /// belongs (one turn before it is seen); and the number of the last drawing asked.
    asked: std::cell::Cell<Option<u64>>,
    placed: std::cell::Cell<bool>,
    count: std::cell::Cell<u64>,
}

struct Pane {
    hwnd: usize,
    thread: u32,
    jobs: std::sync::Arc<std::sync::Mutex<std::collections::VecDeque<Job>>>,
    /// The number of the last drawing this pane has painted.
    painted: std::sync::Arc<std::sync::atomic::AtomicU64>,
    run: Option<std::thread::JoinHandle<()>>,
}

/// What a pane's thread is asked to do.
enum Job {
    /// Make the drawing, paint it at (x, y) of the screen unseen, and say so by its number.
    Draw(Box<dyn FnOnce() -> Bits + Send>, i32, i32, u64),
    /// Clicks go to whatever is under the window (on), or the window takes them.
    Through(bool),
    /// Out of (or back in) copies of the screen; answered with whether it is so.
    Unseen(bool, std::sync::mpsc::Sender<bool>),
    /// Let the pixels go.
    Forget,
    Quit,
}

impl Pane {
    fn ask(&self, job: Job) {
        self.jobs.lock().unwrap().push_back(job);
        imp::wake(self.thread);
    }
}

/// How see-through a pixel may be and still be drawn, by where it is in a 4 x 4 square: more of them the more solid it
/// is, in a pattern too fine to see as one at a game's size.
const PATTERN: [u8; 16] = [8, 136, 40, 168, 200, 72, 232, 104, 56, 184, 24, 152, 248, 120, 216, 88];
/// The see-through colour (blue, green, red): a pin's own pixel of exactly this is drawn a shade off it.
const KEY: [u8; 3] = [255, 0, 255];

/// One premultiplied RGBA pixel (as tiny-skia draws), at (x, y) of its picture, as the window's (blue, green, red).
fn one(p: &[u8], x: usize, y: usize) -> [u8; 3] {
    let a = p[3];
    if a == 0 || a < PATTERN[(x % 4) + (y % 4) * 4] {
        return KEY;
    }
    let plain = |c: u8| if a == 255 { c } else { ((u32::from(c) * 255 + u32::from(a) / 2) / u32::from(a)).min(255) as u8 };
    let (r, g, b) = (plain(p[0]), plain(p[1]), plain(p[2]));
    [if [b, g, r] == KEY { 254 } else { b }, g, r]
}

/// Premultiplied RGBA into the window's pixels (blue, green, red, nothing).
#[cfg(test)]
fn keyed(rgba: &[u8], w: usize, out: &mut Vec<u8>) {
    out.clear();
    out.resize(rgba.len(), 0);
    for (i, (p, o)) in rgba.chunks_exact(4).zip(out.chunks_exact_mut(4)).enumerate() {
        o[..3].copy_from_slice(&one(p, i % w, i / w));
    }
}

/// A window's pixels (blue, green, red, nothing; `w` x `h`), and the boxes of them (left, top, right, bottom) outside
/// which all are see-through.
pub struct Bits {
    data: Vec<u8>,
    w: usize,
    h: usize,
    lit: Vec<[usize; 4]>,
}

impl Bits {
    #[cfg(test)]
    pub fn data_for_test(&self) -> Vec<u8> {
        self.data.clone()
    }
}

/// Pixels no window shows any more, to be used again: 33 MB for a 4K window, which fresh from Windows cost 5 to 8 ms
/// to touch for the first time, whatever was drawn (full_map_drawing_cost, 22 Dec 2026). Forgotten with the windows
/// off the screen (`Keyed::park`).
static SPARE: std::sync::Mutex<Vec<Bits>> = std::sync::Mutex::new(Vec::new());

#[cfg(test)]
pub fn spare_for_test(bits: Bits) {
    SPARE.lock().unwrap().push(bits);
}

/// A window's pixels from premultiplied RGBA (`w` x `h`) that is nothing outside these boxes (left, top, right,
/// bottom): only they are looked at.
pub fn ready_in(rgba: &[u8], w: usize, h: usize, boxes: &[[usize; 4]]) -> Bits {
    let (w, h) = (w.max(1), h.max(1));
    let spare = { let mut all = SPARE.lock().unwrap(); all.iter().position(|b| (b.w, b.h) == (w, h)).map(|i| all.swap_remove(i)) };
    let see_through = [KEY[0], KEY[1], KEY[2], 0];
    let mut bits = match spare {
        // what was lit in it, see-through again
        Some(mut b) => {
            for [x0, y0, x1, y1] in std::mem::take(&mut b.lit) {
                for y in y0..y1 {
                    b.data[(y * w + x0) * 4..(y * w + x1) * 4].chunks_exact_mut(4).for_each(|p| p.copy_from_slice(&see_through));
                }
            }
            b
        }
        None => {
            let row: Vec<u8> = see_through.iter().copied().cycle().take(w * 4).collect();
            let mut data = vec![0u8; w * h * 4];
            data.chunks_exact_mut(w * 4).for_each(|r| r.copy_from_slice(&row));
            Bits { data, w, h, lit: vec![] }
        }
    };
    for b in boxes {
        let [x0, y0, x1, y1] = [b[0].min(w), b[1].min(h), b[2].min(w), b[3].min(h)];
        if x1 <= x0 || y1 <= y0 {
            continue;
        }
        for y in y0..y1 {
            for x in x0..x1 {
                let i = (y * w + x) * 4;
                bits.data[i..i + 3].copy_from_slice(&one(&rgba[i..i + 4], x, y));
            }
        }
        bits.lit.push([x0, y0, x1, y1]);
    }
    bits
}

/// The window's pixels from premultiplied RGBA (`w` across), all of them looked at.
#[cfg(test)]
pub fn ready(rgba: &[u8], w: usize) -> Vec<u8> {
    let mut out = vec![];
    keyed(rgba, w.max(1), &mut out);
    out
}

impl Keyed {
    pub fn new() -> Option<Keyed> {
        let pane = || -> Option<Pane> {
            let jobs = std::sync::Arc::new(std::sync::Mutex::new(std::collections::VecDeque::new()));
            let painted = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
            let (tx, rx) = std::sync::mpsc::channel();
            let (j, p) = (jobs.clone(), painted.clone());
            let run = std::thread::spawn(move || imp::pane(&j, &p, &tx));
            let (hwnd, thread) = rx.recv_timeout(std::time::Duration::from_secs(2)).ok()??;
            Some(Pane { hwnd, thread, jobs, painted, run: Some(run) })
        };
        Some(Keyed { panes: [pane()?, pane()?], front: Default::default(), shown: Default::default(), asked: Default::default(), placed: Default::default(), count: Default::default() })
    }

    /// Have the pane not seen make a drawing (`make`, on its own thread) and paint it at screen (x, y), unseen. It is
    /// seen once `turn` says so. One drawing at a time: `drawing` says whether one is still being made.
    pub fn draw(&self, make: impl FnOnce() -> Bits + Send + 'static, x: i32, y: i32) {
        let n = self.count.get() + 1;
        self.count.set(n);
        let back = &self.panes[if self.shown.get() { 1 - self.front.get() } else { self.front.get() }];
        back.ask(Job::Draw(Box::new(make), x, y, n));
        (self.asked.set(Some(n)), self.placed.set(false));
    }

    /// A drawing has been asked for and is not seen yet.
    #[cfg(test)]
    pub fn drawing(&self) -> bool {
        self.asked.get().is_some()
    }

    /// Each turn of the drawing loop while a drawing is asked for, with where on the screen that drawing belongs now.
    /// Once it is painted its pane is put there, and at the turn after that it is seen and the other is not: true
    /// then, and from then on `move_to` moves it.
    pub fn turn(&self, x: i32, y: i32) -> bool {
        let Some(n) = self.asked.get() else { return false };
        let back = if self.shown.get() { 1 - self.front.get() } else { self.front.get() };
        if self.panes[back].painted.load(std::sync::atomic::Ordering::SeqCst) != n {
            return false;
        }
        imp::move_to(self.panes[back].hwnd, x, y);
        if !self.placed.replace(true) {
            return false;
        }
        imp::seen(self.panes[back].hwnd, true);
        if self.shown.get() {
            imp::seen(self.panes[1 - back].hwnd, false);
        }
        (self.front.set(back), self.shown.set(true), self.asked.set(None));
        true
    }

    /// The pane that is seen put somewhere else, as it is.
    pub fn move_to(&self, x: i32, y: i32) {
        if self.shown.get() {
            imp::move_to(self.panes[self.front.get()].hwnd, x, y);
        }
    }

    /// The pane that is seen taken off for a while (as it is, where it is), or put back: `turn` puts the next one on
    /// whatever was said here.
    pub fn show(&self, on: bool) {
        if self.shown.get() {
            imp::seen(self.panes[self.front.get()].hwnd, on);
        }
    }

    /// Neither seen, kept for the next time; their pixels let go (66 MB for two 4K windows, and as much spare), and
    /// a drawing still being made never seen.
    pub fn park(&self) {
        for p in &self.panes {
            imp::seen(p.hwnd, false);
            p.ask(Job::Forget);
        }
        (self.shown.set(false), self.asked.set(None));
    }

    /// Clicks go to whatever is under the window (on), or the window takes them (off: its menu).
    pub fn click_through(&self, on: bool) {
        self.panes.iter().for_each(|p| p.ask(Job::Through(on)));
    }

    /// Out of (or back in) copies of the screen. Whether it is so now.
    pub fn hide_from_capture(&self, on: bool) -> bool {
        let asked: Vec<_> = self.panes.iter().map(|p| { let (tx, rx) = std::sync::mpsc::channel(); p.ask(Job::Unseen(on, tx)); rx }).collect();
        asked.into_iter().fold(true, |all, rx| rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap_or(false) && all)
    }

    /// Clicked since this was last asked.
    pub fn clicked(&self) -> bool {
        imp::CLICKED.swap(false, std::sync::atomic::Ordering::Relaxed)
    }
}

impl Drop for Keyed {
    fn drop(&mut self) {
        for p in &mut self.panes {
            p.ask(Job::Quit);
            if let Some(run) = p.run.take() {
                let _ = run.join();
            }
        }
    }
}

#[cfg(windows)]
mod imp {
    use super::{Bits, Job, SPARE};
    use std::collections::VecDeque;
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::sync::{Arc, Mutex};
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::Graphics::Gdi::*;
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::System::Threading::GetCurrentThreadId;
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    pub static CLICKED: AtomicBool = AtomicBool::new(false);
    /// Each window's own picture in memory, while it has one: the window, the picture's drawing surface, across, down.
    /// (For when Windows asks a window to paint itself; what a pane paints on its own it paints from the same.)
    static SHOWN: Mutex<Vec<(usize, usize, i32, i32)>> = Mutex::new(Vec::new());

    /// A pane's picture in memory, as large as its window: what is in the window now. Only what changes from one
    /// drawing to the next is copied from it to the window. All of a 4K window painted anew held up the drawing of
    /// the whole screen, the game's picture with it, for 30 to 65 ms each time (the_cost_by_hand, 22 Dec 2026: the
    /// screen's own frames, 8.3 ms apart, timed meanwhile).
    struct Picture {
        dc: HDC,
        bitmap: HBITMAP,
        old: HGDIOBJ,
        bits: *mut u8,
        size: (usize, usize),
        /// The boxes of it that are not see-through.
        lit: Vec<[usize; 4]>,
    }

    impl Picture {
        unsafe fn new(w: usize, h: usize) -> Option<Picture> {
            unsafe {
                let dc = CreateCompatibleDC(std::ptr::null_mut());
                let mut bmi: BITMAPINFO = std::mem::zeroed();
                bmi.bmiHeader = BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: w as i32, biHeight: -(h as i32), biPlanes: 1, biBitCount: 32,
                    biCompression: 0, biSizeImage: 0, biXPelsPerMeter: 0, biYPelsPerMeter: 0, biClrUsed: 0, biClrImportant: 0 };
                let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
                let bitmap = CreateDIBSection(dc, &bmi, DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0);
                if dc.is_null() || bitmap.is_null() || bits.is_null() {
                    return None;
                }
                let old = SelectObject(dc, bitmap);
                // see-through all over
                let all = std::slice::from_raw_parts_mut(bits.cast::<u8>(), w * h * 4);
                all.chunks_exact_mut(4).for_each(|p| p.copy_from_slice(&[super::KEY[0], super::KEY[1], super::KEY[2], 0]));
                Some(Picture { dc, bitmap, old, bits: bits.cast(), size: (w, h), lit: vec![] })
            }
        }

        /// The new drawing taken in: what was lit and is not any more made see-through, what is lit now copied. The
        /// boxes that changed (left, top, right, bottom).
        unsafe fn take(&mut self, bits: &Bits) -> Vec<[usize; 4]> {
            unsafe {
                let (w, h) = self.size;
                let all = std::slice::from_raw_parts_mut(self.bits, w * h * 4);
                let mut changed = std::mem::take(&mut self.lit);
                for &[x0, y0, x1, y1] in &changed {
                    for y in y0..y1.min(h) {
                        all[(y * w + x0) * 4..(y * w + x1.min(w)) * 4].chunks_exact_mut(4).for_each(|p| p.copy_from_slice(&[super::KEY[0], super::KEY[1], super::KEY[2], 0]));
                    }
                }
                for &[x0, y0, x1, y1] in &bits.lit {
                    let (x1, y1) = (x1.min(w).min(bits.w), y1.min(h).min(bits.h));
                    for y in y0..y1 {
                        all[(y * w + x0) * 4..(y * w + x1) * 4].copy_from_slice(&bits.data[(y * bits.w + x0) * 4..(y * bits.w + x1) * 4]);
                    }
                    self.lit.push([x0, y0, x1, y1]);
                }
                changed.extend(&self.lit);
                changed
            }
        }

        unsafe fn free(self) {
            unsafe {
                SelectObject(self.dc, self.old);
                DeleteObject(self.bitmap);
                DeleteDC(self.dc);
            }
        }
    }
    /// WDA_EXCLUDEFROMCAPTURE: shown on the screen, in no copy of it.
    const OUT_OF_COPIES: u32 = 0x11;
    /// The see-through colour as Windows takes it.
    const KEY: u32 = super::KEY[2] as u32 | (super::KEY[1] as u32) << 8 | (super::KEY[0] as u32) << 16;

    unsafe extern "system" fn proc_(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        match m {
            WM_LBUTTONDOWN => {
                CLICKED.store(true, Ordering::Relaxed);
                0
            }
            WM_MOUSEACTIVATE => MA_NOACTIVATE as LRESULT,
            // (all of it is drawn at once: nothing is rubbed out first)
            WM_ERASEBKGND => 1,
            // drawn when Windows asks (the window made, or given a size), from its picture in memory: what Windows
            // asks for of it
            WM_PAINT => unsafe {
                let mut ps: PAINTSTRUCT = std::mem::zeroed();
                let dc = BeginPaint(h, &mut ps);
                let all = SHOWN.lock().unwrap();
                if let Some(&(_, from, _, _)) = all.iter().find(|a| a.0 == h as usize).filter(|_| !dc.is_null()) {
                    let r = ps.rcPaint;
                    BitBlt(dc, r.left, r.top, r.right - r.left, r.bottom - r.top, from as HDC, r.left, r.top, SRCCOPY);
                }
                EndPaint(h, &ps);
                0
            },
            _ => unsafe { DefWindowProcW(h, m, w, l) },
        }
    }

    /// A pane's thread: its window, made here and not seen, then whatever it is asked (`Job`) and what Windows asks
    /// of the window, until it is told to quit.
    pub fn pane(jobs: &Arc<Mutex<VecDeque<Job>>>, painted: &Arc<AtomicU64>, started: &std::sync::mpsc::Sender<Option<(usize, u32)>>) {
        unsafe {
            let module = GetModuleHandleW(std::ptr::null());
            let class: Vec<u16> = "IdyllHelperOverMap".encode_utf16().chain([0]).collect();
            let wc = WNDCLASSW { style: 0, lpfnWndProc: Some(proc_), cbClsExtra: 0, cbWndExtra: 0, hInstance: module, hIcon: std::ptr::null_mut(),
                hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW), hbrBackground: std::ptr::null_mut(), lpszMenuName: std::ptr::null(), lpszClassName: class.as_ptr() };
            RegisterClassW(&wc); // (already registered: fine)
            let title: Vec<u16> = "Idyll Helper".encode_utf16().chain([0]).collect();
            let hwnd = CreateWindowExW(WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT, class.as_ptr(), title.as_ptr(), WS_POPUP,
                -32000, -32000, 1, 1, std::ptr::null_mut(), std::ptr::null_mut(), module, std::ptr::null());
            if hwnd.is_null() || SetLayeredWindowAttributes(hwnd, KEY, 0, LWA_COLORKEY | LWA_ALPHA) == 0 {
                if !hwnd.is_null() {
                    DestroyWindow(hwnd);
                }
                let _ = started.send(None);
                return;
            }
            ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            let _ = started.send(Some((hwnd as usize, GetCurrentThreadId())));
            let mut picture: Option<Picture> = None;
            let forget = |picture: &mut Option<Picture>| {
                SHOWN.lock().unwrap().retain(|a| a.0 != hwnd as usize);
                if let Some(p) = picture.take() {
                    p.free();
                }
            };
            let mut msg: MSG = std::mem::zeroed();
            while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                if !msg.hwnd.is_null() || msg.message != WM_APP {
                    DispatchMessageW(&msg);
                    continue;
                }
                loop {
                    let job = jobs.lock().unwrap().pop_front();
                    match job {
                        None => break,
                        Some(Job::Draw(make, x, y, n)) => {
                            let bits = make();
                            let (w, h) = (bits.w, bits.h);
                            // not seen while it is painted: where it belongs, so that all of it is on the screen and
                            // painted (a window off the screen paints nothing)
                            SetLayeredWindowAttributes(hwnd, KEY, 0, LWA_COLORKEY | LWA_ALPHA);
                            if picture.as_ref().is_some_and(|p| p.size != (w, h)) {
                                forget(&mut picture);
                            }
                            let fresh = picture.is_none();
                            if fresh {
                                picture = Picture::new(w, h);
                                if let Some(p) = &picture {
                                    SHOWN.lock().unwrap().push((hwnd as usize, p.dc as usize, w as i32, h as i32));
                                }
                            }
                            if let Some(p) = &mut picture {
                                let changed = p.take(&bits);
                                SetWindowPos(hwnd, HWND_TOPMOST, x, y, w as i32, h as i32, SWP_NOACTIVATE);
                                if fresh {
                                    // (all of it, once: Windows asks for it)
                                    InvalidateRect(hwnd, std::ptr::null(), 0);
                                    UpdateWindow(hwnd);
                                } else {
                                    let dc = GetDC(hwnd);
                                    for [x0, y0, x1, y1] in changed {
                                        BitBlt(dc, x0 as i32, y0 as i32, (x1 - x0) as i32, (y1 - y0) as i32, p.dc, x0 as i32, y0 as i32, SRCCOPY);
                                    }
                                    ReleaseDC(hwnd, dc);
                                    // (nothing of it is still to be painted)
                                    ValidateRect(hwnd, std::ptr::null());
                                }
                            }
                            // (its pixels are in the pane's own picture now: spare for the next drawing)
                            {
                                let mut spare = SPARE.lock().unwrap();
                                if spare.len() < 2 {
                                    spare.push(bits);
                                }
                            }
                            painted.store(n, Ordering::SeqCst);
                        }
                        Some(Job::Through(on)) => {
                            let style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
                            let style = if on { style | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE } else { style & !WS_EX_TRANSPARENT };
                            SetWindowLongW(hwnd, GWL_EXSTYLE, style as i32);
                        }
                        Some(Job::Unseen(on, said)) => {
                            SetWindowDisplayAffinity(hwnd, if on { OUT_OF_COPIES } else { 0 });
                            let mut now = u32::MAX;
                            let _ = said.send(GetWindowDisplayAffinity(hwnd, &mut now) != 0 && now == OUT_OF_COPIES);
                        }
                        Some(Job::Forget) => {
                            forget(&mut picture);
                            SPARE.lock().unwrap().clear();
                        }
                        Some(Job::Quit) => {
                            forget(&mut picture);
                            DestroyWindow(hwnd);
                            return;
                        }
                    }
                }
            }
        }
    }

    /// The pane's thread woken to do what it was asked.
    pub fn wake(thread: u32) {
        unsafe { PostThreadMessageW(thread, WM_APP, 0, 0) };
    }

    /// A pane put somewhere else, as it is: asked of its own thread, not waited for.
    pub fn move_to(hwnd: usize, x: i32, y: i32) {
        unsafe { SetWindowPos(hwnd as HWND, std::ptr::null_mut(), x, y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS) };
    }

    /// A pane seen, or not (as it is, where it is).
    pub fn seen(hwnd: usize, on: bool) {
        unsafe { SetLayeredWindowAttributes(hwnd as HWND, KEY, if on { 255 } else { 0 }, LWA_COLORKEY | LWA_ALPHA) };
    }
}

#[cfg(not(windows))]
mod imp {
    use super::Job;
    use std::collections::VecDeque;
    use std::sync::atomic::{AtomicBool, AtomicU64};
    use std::sync::{Arc, Mutex};
    pub static CLICKED: AtomicBool = AtomicBool::new(false);
    pub fn pane(_: &Arc<Mutex<VecDeque<Job>>>, _: &Arc<AtomicU64>, started: &std::sync::mpsc::Sender<Option<(usize, u32)>>) {
        let _ = started.send(None);
    }
    pub fn wake(_: u32) {}
    pub fn move_to(_: usize, _: i32, _: i32) {}
    pub fn seen(_: usize, _: bool) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Premultiplied RGBA (`w` x `h`) as a window's pixels, all of it looked at.
    fn bits_of(rgba: &[u8], w: usize, h: usize) -> Bits {
        Bits { data: ready(rgba, w), w, h, lit: vec![[0, 0, w, h]] }
    }

    /// A square of four colours with a see-through middle and a half-seen right half.
    fn square(w: usize, h: usize) -> Vec<u8> {
        let mut rgba = vec![0u8; w * h * 4];
        for y in 0..h {
            for x in 0..w {
                let middle = (w * 3 / 8..w * 5 / 8).contains(&x) && (h * 3 / 8..h * 5 / 8).contains(&y);
                let a: u32 = if middle { 0 } else if x >= w * 3 / 4 { 128 } else { 255 };
                let (r, g, b): (u32, u32, u32) = if y < h / 2 { (250, 220, 40) } else { (40, 120, 250) };
                rgba[(y * w + x) * 4..(y * w + x) * 4 + 4].copy_from_slice(&[(r * a / 255) as u8, (g * a / 255) as u8, (b * a / 255) as u8, a as u8]);
            }
        }
        rgba
    }

    /// By hand: the window for a second and a half at (4, 300) of the screen, a square of four colours with a
    /// see-through middle and a half-seen right half; kept out of copies of the screen with `OW_HIDE` set. Then a
    /// second drawing (the colours the other way up) takes its place 200 px to the right for a second. A copy of
    /// the screen taken meanwhile shows whether it is drawn, and whether it is in the copy.
    #[test]
    #[ignore]
    fn the_window_by_hand() {
        let (w, h) = (64usize, 64usize);
        crate::true_pixels();
        let win = Keyed::new().expect("the window");
        let unseen = win.hide_from_capture(std::env::var("OW_HIDE").is_ok());
        let wait = |ms: u64, x: i32, y: i32| -> bool {
            let until = std::time::Instant::now() + std::time::Duration::from_millis(ms);
            let mut changed = false;
            while std::time::Instant::now() < until {
                changed |= win.turn(x, y);
                win.move_to(x, y);
                alogs_capture::layered::pump();
                std::thread::sleep(std::time::Duration::from_millis(8));
            }
            changed
        };
        let first = square(w, h);
        win.draw(move || bits_of(&first, w, h), 4, 300);
        assert!(win.drawing());
        assert!(wait(1500, 4, 300), "the first drawing was seen");
        println!("shown; out of copies of the screen: {unseen}");
        let mut second = square(w, h);
        second.chunks_exact_mut(w * 4).rev().zip(square(w, h).chunks_exact(w * 4)).for_each(|(a, b)| a.copy_from_slice(b));
        win.draw(move || bits_of(&second, w, h), 204, 300);
        assert!(wait(1000, 204, 300), "the second took its place");
        win.park();
        wait(100, 0, 0);
    }

    /// By hand: how long a whole 4K window takes from being asked for to being seen, with the loop that asks turning
    /// every 8 ms meanwhile, and how long the longest of those turns was (nearly all of it see-through, a few dots).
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
        // meanwhile, on a thread of its own: how long the screen takes from one frame it draws to the next
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let frames = {
            let stop = stop.clone();
            std::thread::spawn(move || {
                let mut took = vec![];
                while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                    let t = std::time::Instant::now();
                    #[cfg(windows)]
                    unsafe {
                        windows_sys::Win32::Graphics::Dwm::DwmFlush();
                    }
                    took.push(t.elapsed().as_secs_f64() * 1e3);
                }
                took
            })
        };
        std::thread::sleep(std::time::Duration::from_millis(300));
        // `OW_ALL`: every drawing is new all over; else in 300 boxes 64 px a side, as pins are
        let all_over = std::env::var("OW_ALL").is_ok();
        for round in 0..6 {
            let from = rgba.clone();
            let asked = std::time::Instant::now();
            win.draw(move || if all_over { bits_of(&from, w, h) } else {
                let mut bits = bits_of(&from, w, h);
                bits.lit = (0..300).map(|i| { let (x, y) = ((i * 617 + round * 31) % (w - 64), (i * 389 + round * 17) % (h - 64)); [x, y, x + 64, y + 64] }).collect();
                bits
            }, 0, 0);
            let mut longest = std::time::Duration::ZERO;
            loop {
                let t = std::time::Instant::now();
                let seen = win.turn(0, 0);
                win.move_to(0, 0);
                alogs_capture::layered::pump();
                longest = longest.max(t.elapsed());
                if seen || asked.elapsed() > std::time::Duration::from_secs(3) {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(8));
            }
            println!("round {round}: seen {:.1} ms after it was asked for; the longest turn of the loop meanwhile {:.2} ms", asked.elapsed().as_secs_f64() * 1e3, longest.as_secs_f64() * 1e3);
            std::thread::sleep(std::time::Duration::from_millis(150));
        }
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        let mut took = frames.join().unwrap();
        let n = took.len();
        took.sort_by(f64::total_cmp);
        println!("the screen's own frames meanwhile: {n}, one every {:.1} ms in the middle; the five longest waits for the next {:?} ms", took[n / 2], took[n.saturating_sub(5)..].iter().map(|t| (t * 10.0).round() / 10.0).collect::<Vec<_>>());
        win.park();
    }

    /// Made ready only in the boxes told: the same there as all of it made ready, see-through outside them; and pixels
    /// used again are see-through wherever the last drawing was lit and this one is not.
    #[test]
    fn only_the_boxes_told_are_made_ready() {
        let (w, h) = (150usize, 130usize);
        let rgba: Vec<u8> = (0..w * h).flat_map(|i| { let a = (i * 7 % 256) as u32; [(200 * a / 255) as u8, (90 * a / 255) as u8, (30 * a / 255) as u8, a as u8] }).collect();
        let all = ready(&rgba, w);
        let whole = ready_in(&rgba, w, h, &[[0, 0, w, h]]);
        assert_eq!(whole.data.iter().zip(&all).enumerate().filter(|(i, (a, b))| i % 4 != 3 && a != b).count(), 0, "one box over all of it: all of it");
        let boxes = [[10, 5, 40, 30], [100, 90, 400, 400]];
        let inside = |x: usize, y: usize| (10..40).contains(&x) && (5..30).contains(&y) || x >= 100 && y >= 90;
        let check = |bits: &Bits| {
            for y in 0..h {
                for x in 0..w {
                    let i = (y * w + x) * 4;
                    assert_eq!(bits.data[i..i + 3], if inside(x, y) { [all[i], all[i + 1], all[i + 2]] } else { KEY }, "at {x}, {y}");
                }
            }
        };
        check(&ready_in(&rgba, w, h, &boxes));
        // the whole one given back, and used again for the two boxes
        SPARE.lock().unwrap().push(whole);
        let again = ready_in(&rgba, w, h, &boxes);
        check(&again);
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
