//! The window our pins over the game's full map are drawn in, drawn by the graphics card (Windows' DirectComposition).
//!
//! The window with one see-through colour (keyed.rs) is painted by Windows from the PC's own memory: one as large as a
//! 4K screen that comes to show a new picture holds up the drawing of the whole screen, the game's with it, for 30 to
//! 66 ms. Here the picture lies on the card, and is put together there from each kind of pin's own small one, sent to it
//! once (`Pieces`). So a new drawing may be shown at any time, while the map moves too, and where the pins are and how
//! large is a number told to Windows, not a picture made anew. Windows keeps this window out of copies of the screen as well.
//!
//! (Until 0.5.24 all pins were drawn by the processor and the boxes around them sent, at every drawing. That cost the screen
//! nothing with 300 pins and nothing else going on, but with 2400 in view, their drawing begun anew as soon as it was done,
//! the game went from 100 pictures a second to 57 to 66 as its map was pushed by the stick: the owner's PC, 28 Dec 2026.)
//!
//! Where it cannot be had (no such graphics card, a remote desktop) the pins are drawn the way they were: `Window`.

use crate::keyed::{Bits, Keyed};
use std::sync::Arc;
use tiny_skia::Pixmap;

/// Takes a drawing: premultiplied RGBA (`w` x `h`), and the boxes (left, top, right, bottom) outside which it is nothing.
pub type Take<'a> = &'a mut dyn FnMut(&[u8], usize, usize, &[[usize; 4]]);

#[cfg(all(test, windows))]
pub use imp::{Unseen, painted, unseen};

/// A small picture (premultiplied RGBA), and where its corner goes on the drawing: over those before it.
pub type Piece = (Arc<Pixmap>, i32, i32);

/// A drawing still to be made, on the thread of the window that shows it.
pub trait Picture: Send {
    /// How large it is and the small pictures it is put together from, if it is.
    fn pieces(&self) -> Option<((usize, usize), Vec<Piece>)> {
        None
    }
    /// As the pixels of a window with one see-through colour.
    fn bits(self: Box<Self>) -> Bits;
    /// As it is drawn.
    fn hand(self: Box<Self>, to: Take);
    /// Its window is put in front of the others again with it (else it keeps its place among them, moved or not).
    fn in_front(&self) -> bool {
        true
    }
    /// Its window goes elsewhere with it, and it lies elsewhere in its window than the one before did.
    fn jumps(&self) -> bool {
        false
    }
}

/// Where a drawing lies on the game's picture: each of its pixels at `by` times its place, and `at` from the corner.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lies {
    pub by: f64,
    pub at: (f64, f64),
}

/// The pins' window: the graphics card's, or the one with a see-through colour.
pub enum Window {
    #[cfg(windows)]
    Card(imp::Card),
    Keyed(Keyed),
}

impl Window {
    pub fn new() -> Option<Window> {
        #[cfg(windows)]
        if let Some(card) = imp::Card::new() {
            return Some(Window::Card(card));
        }
        Window::plain()
    }

    /// The one with a see-through colour.
    pub fn plain() -> Option<Window> {
        Keyed::new().map(Window::Keyed)
    }

    /// A new drawing costs the screen nothing: it may be shown while the map moves, and larger or smaller than drawn.
    pub fn free(&self) -> bool {
        !matches!(self, Window::Keyed(_))
    }

    /// It is the graphics card's.
    pub fn card(&self) -> bool {
        !matches!(self, Window::Keyed(_))
    }

    /// The graphics card has let go of it (its driver was replaced, the card reset): another window is needed.
    pub fn gone(&self) -> bool {
        match self {
            #[cfg(windows)]
            Window::Card(c) => c.gone(),
            Window::Keyed(_) => false,
        }
    }

    /// A drawing asked for, for the game's picture at `client` of the screen: seen once `turn` says so.
    pub fn draw(&self, picture: Box<dyn Picture>, client: (i32, i32, i32, i32)) {
        match self {
            #[cfg(windows)]
            Window::Card(c) => c.draw(picture, client),
            Window::Keyed(k) => k.draw(move || picture.bits(), client.0, client.1),
        }
    }

    /// Each turn of the drawing loop while a drawing is asked for, with where it lies now: true once it is seen.
    pub fn turn(&self, client: (i32, i32, i32, i32), lies: Lies) -> bool {
        match self {
            #[cfg(windows)]
            Window::Card(c) => c.turn(lies),
            Window::Keyed(k) => k.turn(client.0 + lies.at.0.round() as i32, client.1 + lies.at.1.round() as i32),
        }
    }

    /// The drawing that is seen put somewhere else.
    pub fn move_to(&self, client: (i32, i32, i32, i32), lies: Lies) {
        match self {
            #[cfg(windows)]
            Window::Card(c) => c.move_to(lies),
            Window::Keyed(k) => k.move_to(client.0 + lies.at.0.round() as i32, client.1 + lies.at.1.round() as i32),
        }
    }

    /// The drawing that is seen taken off for a while, or put back.
    pub fn show(&self, on: bool) {
        match self {
            #[cfg(windows)]
            Window::Card(c) => c.show(on),
            Window::Keyed(k) => k.show(on),
        }
    }

    /// Not seen, kept for the next time; its pictures let go.
    pub fn park(&self) {
        match self {
            #[cfg(windows)]
            Window::Card(c) => c.park(),
            Window::Keyed(k) => k.park(),
        }
    }

    /// Clicks go to whatever is under the window (on), or the window takes them (off: its menu).
    pub fn click_through(&self, on: bool) {
        match self {
            #[cfg(windows)]
            Window::Card(c) => c.click_through(on),
            Window::Keyed(k) => k.click_through(on),
        }
    }

    /// Out of (or back in) copies of the screen. Whether it is so now.
    pub fn hide_from_capture(&self, on: bool) -> bool {
        match self {
            #[cfg(windows)]
            Window::Card(c) => c.hide_from_capture(on),
            Window::Keyed(k) => k.hide_from_capture(on),
        }
    }

    /// Clicked since this was last asked.
    pub fn clicked(&self) -> bool {
        match self {
            #[cfg(windows)]
            Window::Card(c) => c.clicked(),
            Window::Keyed(k) => k.clicked(),
        }
    }
}

/// Boxes that lie under one another, as wide and at the same place, made one: fewer things to send to the card.
fn stacked(boxes: &[[usize; 4]]) -> Vec<[usize; 4]> {
    let mut done: Vec<[usize; 4]> = vec![];
    // (the last box of each left and right edge)
    let mut last: std::collections::HashMap<(usize, usize), usize> = Default::default();
    for &b in boxes {
        if let Some(&i) = last.get(&(b[0], b[2]))
            && done[i][3] == b[1]
        {
            done[i][3] = b[3];
            continue;
        }
        last.insert((b[0], b[2]), done.len());
        done.push(b);
    }
    done
}

#[cfg(windows)]
pub mod imp {
    use super::{Lies, Picture, Piece, stacked};
    use std::cell::Cell;
    use std::collections::{HashMap, VecDeque};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::{Sender, channel};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};
    use tiny_skia::Pixmap;
    use windows::Win32::Foundation::{COLORREF, E_OUTOFMEMORY, HINSTANCE, HMODULE, HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::Graphics::Direct2D::Common::{D2D_RECT_F, D2D_RECT_U, D2D_SIZE_U, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_PIXEL_FORMAT};
    use windows::Win32::Graphics::Direct2D::*;
    use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
    use windows::Win32::Graphics::Direct3D11::*;
    use windows::Win32::Graphics::DirectComposition::*;
    use windows::Win32::Graphics::Dxgi::Common::*;
    use windows::Win32::Graphics::Dxgi::*;
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::Threading::GetCurrentThreadId;
    use windows::Win32::UI::WindowsAndMessaging::*;
    use windows::core::{Interface, Result, w};
    use windows_numerics::Matrix3x2;

    static CLICKED: AtomicBool = AtomicBool::new(false);

    /// Something of the graphics card's used by one thread at a time: DirectComposition's things may be used from any
    /// thread, and a picture's chain goes from the thread that painted it to the one that shows it and is painted
    /// again only once another is shown.
    struct Handed<T>(T);
    unsafe impl<T> Send for Handed<T> {}

    /// What the drawing loop tells Windows: the window's tree of pictures. Two pictures, one seen (`front`); what is
    /// told is shown all at once, at `Commit`.
    struct Stage {
        dc: IDCompositionDevice,
        _target: IDCompositionTarget,
        root: IDCompositionVisual,
        sides: [IDCompositionVisual; 2],
    }

    enum Job {
        /// Make the drawing into one of the two pictures, for the window at (left, top, across, down) of the screen.
        Draw(Box<dyn Picture>, (i32, i32, i32, i32), usize, u64),
        Through(bool),
        Unseen(bool, Sender<bool>),
        Forget,
        Quit,
    }

    /// A picture painted: its drawing's number, and the picture.
    type Painted = Arc<Mutex<Option<(u64, Handed<IDXGISwapChain1>)>>>;

    pub struct Card {
        hwnd: usize,
        thread: u32,
        jobs: Arc<Mutex<VecDeque<Job>>>,
        painted: Painted,
        lost: Arc<AtomicBool>,
        stage: Handed<Stage>,
        front: Cell<usize>,
        /// A drawing is on the window (`on`: and not taken off for a while).
        shown: Cell<bool>,
        on: Cell<bool>,
        lies: Cell<Option<Lies>>,
        asked: Cell<Option<u64>>,
        count: Cell<u64>,
        run: Option<std::thread::JoinHandle<()>>,
    }

    impl Card {
        pub fn new() -> Option<Card> {
            let jobs: Arc<Mutex<VecDeque<Job>>> = Default::default();
            let painted: Painted = Default::default();
            let lost = Arc::new(AtomicBool::new(false));
            let (tx, rx) = channel();
            let (j, p, l) = (jobs.clone(), painted.clone(), lost.clone());
            let run = std::thread::spawn(move || {
                let mut told = Some(tx);
                if let Err(e) = paints(&j, &p, &l, &mut told) {
                    l.store(true, Ordering::SeqCst);
                    if let Some(tx) = told {
                        let _ = tx.send(Err(e.message()));
                    }
                }
            });
            let (hwnd, thread, stage) = match rx.recv_timeout(Duration::from_secs(5)) {
                Ok(Ok(made)) => made,
                Ok(Err(why)) => {
                    crate::proof::line(&format!("the pins over the full map are drawn without the graphics card: {why}"));
                    return None;
                }
                Err(_) => return None,
            };
            Some(Card { hwnd, thread, jobs, painted, lost, stage, front: Cell::new(0), shown: Cell::new(false), on: Cell::new(false), lies: Cell::new(None), asked: Cell::new(None), count: Cell::new(0), run: Some(run) })
        }

        fn ask(&self, job: Job) {
            self.jobs.lock().unwrap().push_back(job);
            let _ = unsafe { PostThreadMessageW(self.thread, WM_APP, WPARAM(0), LPARAM(0)) };
        }

        /// What Windows was told, or nothing more from this window.
        fn told(&self, what: Result<()>) {
            if what.is_err() {
                self.lost.store(true, Ordering::SeqCst);
            }
        }

        pub fn gone(&self) -> bool {
            self.lost.load(Ordering::SeqCst)
        }

        pub fn draw(&self, picture: Box<dyn Picture>, client: (i32, i32, i32, i32)) {
            let n = self.count.get() + 1;
            self.count.set(n);
            self.asked.set(Some(n));
            let back = if self.shown.get() { 1 - self.front.get() } else { self.front.get() };
            // (one not begun yet is not wanted any more)
            self.jobs.lock().unwrap().retain(|j| !matches!(j, Job::Draw(..)));
            self.ask(Job::Draw(picture, client, back, n));
        }

        pub fn turn(&self, lies: Lies) -> bool {
            let Some(n) = self.asked.get() else { return false };
            let Some((_, picture)) = self.painted.lock().unwrap().take_if(|p| p.0 == n) else { return false };
            let back = if self.shown.get() { 1 - self.front.get() } else { self.front.get() };
            let s = &self.stage.0;
            // the new picture where it belongs and the other gone, in one frame of the screen
            self.told(unsafe {
                s.sides[back].SetContent(&picture.0).and_then(|()| put(&s.sides[back], lies)).and_then(|()| s.root.RemoveAllVisuals())
                    .and_then(|()| s.root.AddVisual(&s.sides[back], true, None)).and_then(|()| s.dc.Commit())
            });
            if !self.shown.get() {
                let _ = unsafe { ShowWindow(self.window(), SW_SHOWNOACTIVATE) };
            }
            (self.front.set(back), self.shown.set(true), self.on.set(true), self.lies.set(Some(lies)), self.asked.set(None));
            true
        }

        pub fn move_to(&self, lies: Lies) {
            if self.shown.get() && self.lies.get() != Some(lies) {
                let s = &self.stage.0;
                self.told(unsafe { put(&s.sides[self.front.get()], lies).and_then(|()| s.dc.Commit()) });
                self.lies.set(Some(lies));
            }
        }

        pub fn show(&self, on: bool) {
            if self.shown.get() && self.on.get() != on {
                let s = &self.stage.0;
                self.told(unsafe {
                    s.root.RemoveAllVisuals().and_then(|()| if on { s.root.AddVisual(&s.sides[self.front.get()], true, None) } else { Ok(()) }).and_then(|()| s.dc.Commit())
                });
                self.on.set(on);
            }
        }

        pub fn park(&self) {
            let s = &self.stage.0;
            self.told(unsafe {
                s.root.RemoveAllVisuals().and_then(|()| s.sides.iter().try_for_each(|v| v.SetContent(None))).and_then(|()| s.dc.Commit())
            });
            // (a see-through window left over the game would still have Windows put the two together at every frame)
            let _ = unsafe { ShowWindow(self.window(), SW_HIDE) };
            (self.shown.set(false), self.on.set(false), self.lies.set(None), self.asked.set(None));
            self.painted.lock().unwrap().take();
            self.jobs.lock().unwrap().retain(|j| !matches!(j, Job::Draw(..)));
            self.ask(Job::Forget);
        }

        pub fn click_through(&self, on: bool) {
            self.ask(Job::Through(on));
        }

        pub fn hide_from_capture(&self, on: bool) -> bool {
            let (tx, rx) = channel();
            self.ask(Job::Unseen(on, tx));
            rx.recv_timeout(Duration::from_secs(2)).unwrap_or(false)
        }

        pub fn clicked(&self) -> bool {
            CLICKED.swap(false, Ordering::Relaxed)
        }

        fn window(&self) -> HWND {
            HWND(self.hwnd as *mut core::ffi::c_void)
        }
    }

    impl Drop for Card {
        fn drop(&mut self) {
            self.ask(Job::Quit);
            if let Some(run) = self.run.take() {
                let _ = run.join();
            }
        }
    }

    unsafe fn put(side: &IDCompositionVisual, lies: Lies) -> Result<()> {
        let k = lies.by as f32;
        unsafe { side.SetTransform2(&Matrix3x2 { M11: k, M12: 0.0, M21: 0.0, M22: k, M31: lies.at.0 as f32, M32: lies.at.1 as f32 }) }
    }

    unsafe extern "system" fn proc_(h: HWND, m: u32, wp: WPARAM, l: LPARAM) -> LRESULT {
        match m {
            WM_LBUTTONDOWN => {
                CLICKED.store(true, Ordering::Relaxed);
                LRESULT(0)
            }
            WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
            _ => unsafe { DefWindowProcW(h, m, wp, l) },
        }
    }

    /// How wide and high the sheet is that the small pictures lie on, and how large it may become.
    const SHEET: (u32, u32) = (2048, 4096);

    /// The small pictures the card has been sent, all on one sheet, and the drawings put together from them there (Direct2D).
    struct Pieces {
        ctx: ID2D1DeviceContext3,
        batch: ID2D1SpriteBatch,
        sheet: Option<(ID2D1Bitmap1, u32)>,
        /// Where on the sheet each lies, by its address: it is held here, or another could come to have that. And where the
        /// next one goes, and how high the row there is.
        lies: HashMap<usize, (Arc<Pixmap>, D2D_RECT_U)>,
        next: (u32, u32, u32),
    }

    fn made_as(options: D2D1_BITMAP_OPTIONS) -> D2D1_BITMAP_PROPERTIES1 {
        let format = D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_R8G8B8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED };
        D2D1_BITMAP_PROPERTIES1 { pixelFormat: format, dpiX: 96.0, dpiY: 96.0, bitmapOptions: options, colorContext: std::mem::ManuallyDrop::new(None) }
    }

    impl Pieces {
        fn new(dx: &IDXGIDevice1) -> Result<Pieces> {
            unsafe {
                let ctx: ID2D1DeviceContext3 = D2D1CreateDevice(dx, None)?.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?.cast()?;
                // (whole pixels on whole pixels; Direct2D draws many small pictures at once in no other way)
                ctx.SetAntialiasMode(D2D1_ANTIALIAS_MODE_ALIASED);
                let batch = ctx.CreateSpriteBatch()?;
                Ok(Pieces { ctx, batch, sheet: None, lies: HashMap::new(), next: (0, 0, 0) })
            }
        }

        fn rub_out(&mut self) {
            self.lies.clear();
            self.next = (0, 0, 0);
        }

        /// Those not on the sheet yet sent there. Whether all had room.
        fn send(&mut self, list: &[Piece], side: u32) -> Result<bool> {
            if self.sheet.as_ref().is_none_or(|s| s.1 != side) {
                self.rub_out();
                let made = unsafe { self.ctx.CreateBitmap(D2D_SIZE_U { width: side, height: side }, None, 0, &made_as(D2D1_BITMAP_OPTIONS_NONE))? };
                self.sheet = Some((made, side));
            }
            let Some((sheet, _)) = &self.sheet else { return Ok(false) };
            for (p, ..) in list {
                let of = Arc::as_ptr(p) as usize;
                if self.lies.contains_key(&of) {
                    continue;
                }
                let (w, h) = (p.width(), p.height());
                if self.next.0 + w > side {
                    self.next = (0, self.next.1 + self.next.2, 0);
                }
                let (x, y, row) = self.next;
                if x + w > side || y + h > side {
                    return Ok(false);
                }
                let at = D2D_RECT_U { left: x, top: y, right: x + w, bottom: y + h };
                unsafe { sheet.CopyFromMemory(Some(&at), p.data().as_ptr().cast(), w * 4)? };
                self.lies.insert(of, (p.clone(), at));
                self.next = (x + w + 1, y, row.max(h + 1));
            }
            Ok(true)
        }

        /// The drawing put together in `to`, and nothing else in it.
        fn draw(&mut self, to: &IDXGISurface, list: &[Piece]) -> Result<()> {
            let side = self.sheet.as_ref().map_or(SHEET.0, |s| s.1);
            // (no room for the new ones: the sheet with those of this drawing alone, then a larger one)
            if !self.send(list, side)? {
                self.rub_out();
                if !self.send(list, side)? && !self.send(list, SHEET.1)? {
                    return Err(E_OUTOFMEMORY.into());
                }
            }
            let Some((sheet, _)) = &self.sheet else { return Err(E_OUTOFMEMORY.into()) };
            let (goes, lies): (Vec<D2D_RECT_F>, Vec<D2D_RECT_U>) = list.iter().filter_map(|(p, x, y)| {
                let (x, y) = (*x as f32, *y as f32);
                Some((D2D_RECT_F { left: x, top: y, right: x + p.width() as f32, bottom: y + p.height() as f32 }, self.lies.get(&(Arc::as_ptr(p) as usize))?.1))
            }).unzip();
            unsafe {
                let target = self.ctx.CreateBitmapFromDxgiSurface(to, Some(&made_as(D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW)))?;
                self.batch.Clear();
                if !goes.is_empty() {
                    self.batch.AddSprites(goes.len() as u32, goes.as_ptr(), Some(lies.as_ptr()), None, None, size_of::<D2D_RECT_F>() as u32, size_of::<D2D_RECT_U>() as u32, 0, 0)?;
                }
                self.ctx.SetTarget(&target);
                self.ctx.BeginDraw();
                self.ctx.Clear(None);
                if !goes.is_empty() {
                    self.ctx.DrawSpriteBatch(&self.batch, 0, goes.len() as u32, sheet, D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR, D2D1_SPRITE_OPTIONS_NONE);
                }
                let did = self.ctx.EndDraw(None, None);
                self.ctx.SetTarget(None::<&ID2D1Image>);
                did
            }
        }
    }

    /// The boxes of the drawing sent to `to`, and nothing else in it.
    fn sent(dev: &ID3D11Device, ctx: &ID3D11DeviceContext, to: &ID3D11Texture2D, rgba: &[u8], w: usize, h: usize, boxes: &[[usize; 4]]) -> Result<()> {
        unsafe {
            let mut view = None;
            dev.CreateRenderTargetView(to, None, Some(&mut view))?;
            if let Some(view) = &view {
                ctx.ClearRenderTargetView(view, &[0.0; 4]);
            }
            for [x0, y0, x1, y1] in stacked(boxes) {
                let (x1, y1) = (x1.min(w), y1.min(h));
                if x0 < x1 && y0 < y1 && rgba.len() >= w * h * 4 {
                    let area = D3D11_BOX { left: x0 as u32, top: y0 as u32, front: 0, right: x1 as u32, bottom: y1 as u32, back: 1 };
                    ctx.UpdateSubresource(to, 0, Some(&area), rgba[(y0 * w + x0) * 4..].as_ptr().cast(), (w * 4) as u32, 0);
                }
            }
        }
        Ok(())
    }

    /// The card's side of the pictures.
    struct Painter {
        dev: ID3D11Device,
        ctx: ID3D11DeviceContext,
        dx: IDXGIDevice1,
        factory: IDXGIFactory2,
        sides: [Option<(IDXGISwapChain1, (usize, usize))>; 2],
        /// Whether what a picture was painted with has reached the screen's side of the card.
        done: ID3D11Query,
        /// The small pictures on the card; none before the first drawing that has such, nor (`no_pieces`) where that cannot be had.
        pieces: Option<Pieces>,
        no_pieces: bool,
        /// How often in a row it could not.
        failed: u8,
    }

    impl Painter {
        fn new() -> Result<Painter> {
            unsafe {
                let (mut dev, mut ctx) = (None, None);
                D3D11CreateDevice(None, D3D_DRIVER_TYPE_HARDWARE, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT, None, D3D11_SDK_VERSION, Some(&mut dev), None, Some(&mut ctx))?;
                let (dev, ctx) = (dev.ok_or_else(windows::core::Error::empty)?, ctx.ok_or_else(windows::core::Error::empty)?);
                let dx: IDXGIDevice1 = dev.cast()?;
                let factory: IDXGIFactory2 = dx.GetAdapter()?.GetParent()?;
                let mut done = None;
                dev.CreateQuery(&D3D11_QUERY_DESC { Query: D3D11_QUERY_EVENT, MiscFlags: 0 }, Some(&mut done))?;
                Ok(Painter { dev, ctx, dx, factory, sides: [None, None], done: done.ok_or_else(windows::core::Error::empty)?, pieces: None, no_pieces: false, failed: 0 })
            }
        }

        /// A picture of this size, nothing in it, `w` x `h`: the one there is, or a new one. One painted and never
        /// shown is not painted again (nothing took what it had: the card would wait for that).
        fn side(&mut self, side: usize, size: (usize, usize)) -> Result<IDXGISwapChain1> {
            if let Some((chain, _)) = self.sides[side].as_ref().filter(|s| s.1 == size) {
                return Ok(chain.clone());
            }
            let desc = DXGI_SWAP_CHAIN_DESC1 { Width: size.0 as u32, Height: size.1 as u32, Format: DXGI_FORMAT_R8G8B8A8_UNORM, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT, BufferCount: 2, Scaling: DXGI_SCALING_STRETCH, SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL, AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED, ..Default::default() };
            let chain = unsafe { self.factory.CreateSwapChainForComposition(&self.dx, &desc, None)? };
            self.sides[side] = Some((chain.clone(), size));
            Ok(chain)
        }

        /// The drawing painted: rubbed out, the boxes sent, and waited for until the card has it.
        fn paint(&self, chain: &IDXGISwapChain1, rgba: &[u8], w: usize, h: usize, boxes: &[[usize; 4]]) -> Result<()> {
            sent(&self.dev, &self.ctx, &unsafe { chain.GetBuffer(0)? }, rgba, w, h, boxes)?;
            self.present(chain)
        }

        /// The drawing put together from small pictures on the card. None: not to be had, or it is not made of such.
        fn placed(&mut self, side: usize, picture: &dyn Picture) -> Option<IDXGISwapChain1> {
            if self.no_pieces {
                return None;
            }
            let (size, list) = picture.pieces()?;
            let did = (|| {
                let chain = self.side(side, size)?;
                let to: IDXGISurface = unsafe { chain.GetBuffer(0)? };
                if self.pieces.is_none() {
                    self.pieces = Some(Pieces::new(&self.dx)?);
                }
                self.pieces.as_mut().map_or(Ok(()), |p| p.draw(&to, &list))?;
                self.present(&chain)?;
                self.failed = 0;
                Ok(chain)
            })();
            did.map_err(|e: windows::core::Error| {
                crate::proof::line(&format!("the pins over the full map are drawn by the processor: {}", e.message()));
                (self.pieces, self.no_pieces, self.failed) = (None, true, self.failed.saturating_add(1));
            }).ok()
        }

        /// What was painted shown to Windows, and waited for until the card has it.
        fn present(&self, chain: &IDXGISwapChain1) -> Result<()> {
            unsafe {
                chain.Present(0, DXGI_PRESENT(0)).ok()?;
                self.ctx.End(&self.done);
                self.ctx.Flush();
                let since = Instant::now();
                while !self.finished() {
                    if since.elapsed() > Duration::from_millis(200) {
                        break;
                    }
                    std::thread::sleep(Duration::from_micros(500));
                }
                self.dev.GetDeviceRemovedReason()
            }
        }

        fn finished(&self) -> bool {
            let mut said = 0i32;
            unsafe { self.ctx.GetData(&self.done, Some((&raw mut said).cast()), 4, 0).is_ok() && said != 0 }
        }
    }

    /// Pictures painted as the window's thread does, one side after the other, and what Windows was given to show of each, without a
    /// window. None: this PC has no graphics card for it.
    #[cfg(test)]
    pub fn painted(pictures: &[&dyn Picture]) -> Option<Vec<Result<Vec<u8>>>> {
        let mut painter = Painter::new().ok()?;
        painter.side(0, (16, 16)).ok()?;
        Some(pictures.iter().enumerate().map(|(n, picture)| unsafe {
            let chain = painter.placed(n % 2, *picture).ok_or_else(windows::core::Error::empty)?;
            // (its other picture is the one shown last)
            let from: ID3D11Texture2D = chain.GetBuffer(1)?;
            let mut desc = D3D11_TEXTURE2D_DESC::default();
            from.GetDesc(&mut desc);
            (desc.Usage, desc.BindFlags, desc.CPUAccessFlags, desc.MiscFlags) = (D3D11_USAGE_STAGING, 0, D3D11_CPU_ACCESS_READ.0 as u32, 0);
            let mut back = None;
            painter.dev.CreateTexture2D(&desc, None, Some(&mut back))?;
            let back: ID3D11Texture2D = back.ok_or_else(windows::core::Error::empty)?;
            painter.ctx.CopyResource(&back, &from);
            let mut m = D3D11_MAPPED_SUBRESOURCE::default();
            painter.ctx.Map(&back, 0, D3D11_MAP_READ, 0, Some(&mut m))?;
            let rgba = (0..desc.Height as usize).flat_map(|y| std::slice::from_raw_parts(m.pData.cast::<u8>().add(y * m.RowPitch as usize), desc.Width as usize * 4).iter().copied()).collect();
            painter.ctx.Unmap(&back, 0);
            Ok(rgba)
        }).collect())
    }

    /// Drawings put together, or sent as boxes, on a picture of the card's that nobody sees: its pixels after each, how long
    /// the card and this thread took, and the card alone (seconds). `own`: with the PC's graphics card, else by Windows' own
    /// stand-in for one.
    #[cfg(test)]
    pub fn unseen(own: bool, size: (usize, usize), drawings: &[&dyn Fn(&mut Unseen) -> Result<()>]) -> Result<Vec<(Vec<u8>, f64, f64)>> {
        use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_WARP;
        unsafe {
            let (mut dev, mut ctx) = (None, None);
            D3D11CreateDevice(None, if own { D3D_DRIVER_TYPE_HARDWARE } else { D3D_DRIVER_TYPE_WARP }, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT, None, D3D11_SDK_VERSION, Some(&mut dev), None, Some(&mut ctx))?;
            let (dev, ctx) = (dev.ok_or_else(windows::core::Error::empty)?, ctx.ok_or_else(windows::core::Error::empty)?);
            let texture = |usage, bind: D3D11_BIND_FLAG, read: D3D11_CPU_ACCESS_FLAG| -> Result<ID3D11Texture2D> {
                let mut made = None;
                dev.CreateTexture2D(&D3D11_TEXTURE2D_DESC { Width: size.0 as u32, Height: size.1 as u32, MipLevels: 1, ArraySize: 1, Format: DXGI_FORMAT_R8G8B8A8_UNORM, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                    Usage: usage, BindFlags: bind.0 as u32, CPUAccessFlags: read.0 as u32, MiscFlags: 0 }, None, Some(&mut made))?;
                made.ok_or_else(windows::core::Error::empty)
            };
            let query = |of| -> Result<ID3D11Query> {
                let mut made = None;
                dev.CreateQuery(&D3D11_QUERY_DESC { Query: of, MiscFlags: 0 }, Some(&mut made))?;
                made.ok_or_else(windows::core::Error::empty)
            };
            let back = texture(D3D11_USAGE_STAGING, D3D11_BIND_FLAG(0), D3D11_CPU_ACCESS_READ)?;
            let (whole, from, until) = (query(D3D11_QUERY_TIMESTAMP_DISJOINT)?, query(D3D11_QUERY_TIMESTAMP)?, query(D3D11_QUERY_TIMESTAMP)?);
            let mut on = Unseen { to: texture(D3D11_USAGE_DEFAULT, D3D11_BIND_RENDER_TARGET, D3D11_CPU_ACCESS_FLAG(0))?, pieces: Pieces::new(&dev.cast()?)?, dev: dev.clone(), ctx: ctx.clone() };
            let said = |q: &ID3D11Query, to: *mut core::ffi::c_void, long: usize| { while ctx.GetData(q, Some(to), long as u32, 0).is_err() || *to.cast::<u64>() == 0 { std::thread::yield_now(); } };
            drawings.iter().map(|draw| {
                let t = Instant::now();
                ctx.Begin(&whole);
                ctx.End(&from);
                draw(&mut on)?;
                ctx.End(&until);
                ctx.End(&whole);
                let (mut per, mut a, mut b) = (D3D11_QUERY_DATA_TIMESTAMP_DISJOINT::default(), 0u64, 0u64);
                said(&whole, (&raw mut per).cast(), size_of::<D3D11_QUERY_DATA_TIMESTAMP_DISJOINT>());
                said(&from, (&raw mut a).cast(), 8);
                said(&until, (&raw mut b).cast(), 8);
                let took = t.elapsed().as_secs_f64();
                ctx.CopyResource(&back, &on.to);
                let mut m = D3D11_MAPPED_SUBRESOURCE::default();
                ctx.Map(&back, 0, D3D11_MAP_READ, 0, Some(&mut m))?;
                let rgba = (0..size.1).flat_map(|y| std::slice::from_raw_parts(m.pData.cast::<u8>().add(y * m.RowPitch as usize), size.0 * 4).iter().copied()).collect();
                ctx.Unmap(&back, 0);
                Ok((rgba, took, b.saturating_sub(a) as f64 / per.Frequency.max(1) as f64))
            }).collect()
        }
    }

    #[cfg(test)]
    pub struct Unseen {
        to: ID3D11Texture2D,
        pieces: Pieces,
        dev: ID3D11Device,
        ctx: ID3D11DeviceContext,
    }

    #[cfg(test)]
    impl Unseen {
        /// Put together (`Painter::placed`).
        pub fn put(&mut self, list: &[Piece]) -> Result<()> {
            self.pieces.draw(&self.to.cast()?, list)
        }

        /// How many small pictures the card has, and how wide the sheet is.
        pub fn sheet(&self) -> (usize, u32) {
            (self.pieces.lies.len(), self.pieces.sheet.as_ref().map_or(0, |s| s.1))
        }

        /// Sent (`Painter::paint`).
        pub fn send(&mut self, rgba: &[u8], (w, h): (usize, usize), boxes: &[[usize; 4]]) -> Result<()> {
            sent(&self.dev, &self.ctx, &self.to, rgba, w, h, boxes)
        }
    }

    type Made = std::result::Result<(usize, u32, Handed<Stage>), String>;

    /// The window's own thread: it makes the window and the pictures, then does what it is asked (`Job`).
    fn paints(jobs: &Mutex<VecDeque<Job>>, painted: &Painted, lost: &AtomicBool, told: &mut Option<Sender<Made>>) -> Result<()> {
        unsafe {
            let mut painter = Painter::new()?;
            let module: HINSTANCE = GetModuleHandleW(None)?.into();
            let class = w!("IdyllHelperOnMap");
            let wc = WNDCLASSW { lpfnWndProc: Some(proc_), hInstance: module, hCursor: LoadCursorW(None, IDC_ARROW)?, lpszClassName: class, ..Default::default() };
            RegisterClassW(&wc); // (already registered: fine)
            let hwnd = CreateWindowExW(WS_EX_NOREDIRECTIONBITMAP | WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT, class, w!("Idyll Helper"), WS_POPUP,
                -32000, -32000, 1, 1, None, None, Some(module), None)?;
            let made = (|| -> Result<Stage> {
                SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA)?;
                let dc: IDCompositionDevice = DCompositionCreateDevice(&painter.dx)?;
                let target = dc.CreateTargetForHwnd(hwnd, true)?;
                let root = dc.CreateVisual()?;
                target.SetRoot(&root)?;
                let sides = [dc.CreateVisual()?, dc.CreateVisual()?];
                // (a drawing shown a little larger or smaller than it was made, while the next is made)
                sides.iter().try_for_each(|s| s.SetBitmapInterpolationMode(DCOMPOSITION_BITMAP_INTERPOLATION_MODE_LINEAR))?;
                dc.Commit()?;
                Ok(Stage { dc, _target: target, root, sides })
            })();
            let stage = match made {
                Ok(s) => s,
                Err(e) => {
                    let _ = DestroyWindow(hwnd);
                    return Err(e);
                }
            };
            // (nobody waits for it any more: it took too long, and another is asked for)
            if told.take().is_some_and(|tx| tx.send(Ok((hwnd.0 as usize, GetCurrentThreadId(), Handed(stage)))).is_err()) {
                let _ = DestroyWindow(hwnd);
                return Ok(());
            }
            // which of the two was painted last and not shown since (its drawing was not wanted any more)
            let mut waiting: Option<usize> = None;
            let mut place = (0, 0, 0, 0);
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
                if !msg.hwnd.is_invalid() || msg.message != WM_APP {
                    DispatchMessageW(&msg);
                    continue;
                }
                loop {
                    let job = jobs.lock().unwrap().pop_front();
                    match job {
                        None => break,
                        Some(Job::Draw(picture, client, side, n)) => {
                            if lost.load(Ordering::SeqCst) {
                                continue;
                            }
                            if painted.lock().unwrap().take().is_some() && waiting == Some(side) {
                                painter.sides[side] = None;
                            }
                            let order = if picture.in_front() { SWP_NOACTIVATE } else { SWP_NOACTIVATE | SWP_NOZORDER };
                            let jumps = picture.jumps();
                            let made = painter.placed(side, &*picture).map_or_else(|| {
                                let mut did = Err(windows::core::Error::empty());
                                picture.hand(&mut |rgba, w, h, boxes| {
                                    did = painter.side(side, (w, h)).and_then(|chain| painter.paint(&chain, rgba, w, h, boxes).map(|()| chain));
                                });
                                did
                            }, Ok);
                            let did = made.and_then(|chain| {
                                // (only now: until the new picture is put in it the window shows the one before)
                                if place != client || order == SWP_NOACTIVATE {
                                    // (right after a frame of the screen: the new picture is in it before the next, or the
                                    // one before would be seen in the wrong place for one)
                                    if jumps {
                                        windows_sys::Win32::Graphics::Dwm::DwmFlush();
                                    }
                                    SetWindowPos(hwnd, Some(HWND_TOPMOST), client.0, client.1, client.2, client.3, order)?;
                                    place = client;
                                }
                                *painted.lock().unwrap() = Some((n, Handed(chain)));
                                Ok(())
                            });
                            if let Err(e) = did {
                                crate::proof::line(&format!("the graphics card let go of the pins over the full map: {}", e.message()));
                                lost.store(true, Ordering::SeqCst);
                            }
                            waiting = Some(side);
                        }
                        Some(Job::Through(on)) => {
                            let style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
                            let style = if on { style | WS_EX_TRANSPARENT.0 } else { style & !WS_EX_TRANSPARENT.0 };
                            SetWindowLongW(hwnd, GWL_EXSTYLE, style as i32);
                        }
                        Some(Job::Unseen(on, said)) => {
                            let _ = SetWindowDisplayAffinity(hwnd, if on { WDA_EXCLUDEFROMCAPTURE } else { WDA_NONE });
                            let mut now = 0u32;
                            let _ = said.send(GetWindowDisplayAffinity(hwnd, &mut now).is_ok() && now == WDA_EXCLUDEFROMCAPTURE.0);
                        }
                        Some(Job::Forget) => {
                            // (where the card could not put a drawing together it is asked again at the next opening: pins so large that
                            // their pictures had no room on it may be smaller by then)
                            (painter.sides, painter.pieces, painter.no_pieces) = ([None, None], None, painter.failed >= 3);
                            // (and one that was still being painted as the pins were put away: nobody takes it)
                            painted.lock().unwrap().take();
                            painter.ctx.ClearState();
                            painter.ctx.Flush();
                            waiting = None;
                        }
                        Some(Job::Quit) => {
                            let _ = DestroyWindow(hwnd);
                            return Ok(());
                        }
                    }
                }
            }
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boxes_under_one_another_become_one() {
        let boxes = [[0, 0, 16, 16], [48, 0, 80, 16], [0, 16, 16, 32], [48, 16, 64, 32], [0, 32, 16, 48], [0, 64, 16, 80]];
        let made = stacked(&boxes);
        assert_eq!(made, [[0, 0, 16, 48], [48, 0, 80, 16], [48, 16, 64, 32], [0, 64, 16, 80]]);
        // (what they cover is the same)
        let cover = |b: &[[usize; 4]]| { let mut c = vec![0u8; 80 * 80]; b.iter().for_each(|b| (b[1]..b[3]).for_each(|y| (b[0]..b[2]).for_each(|x| c[y * 80 + x] += 1))); c };
        assert_eq!(cover(&boxes), cover(&made));
    }

    /// A drawing of one colour in the given boxes.
    #[cfg(windows)]
    struct Plain(usize, usize, Vec<[usize; 4]>, [u8; 4]);
    #[cfg(windows)]
    impl Picture for Plain {
        fn bits(self: Box<Self>) -> Bits {
            unreachable!()
        }
        fn hand(self: Box<Self>, to: Take) {
            let mut c = vec![0u8; self.0 * self.1 * 4];
            for b in &self.2 {
                (b[1]..b[3]).for_each(|y| c[(y * self.0 + b[0]) * 4..(y * self.0 + b[2]) * 4].chunks_exact_mut(4).for_each(|p| p.copy_from_slice(&self.3)));
            }
            to(&c, self.0, self.1, &self.2);
        }
    }

    /// By hand (a screen and a graphics card are needed; 12 s, a few faint squares on the screen): what is drawn is on
    /// the screen where and as large as told, in no copy of it when kept out; drawings asked for and not wanted any
    /// more hold nothing up; and how long the screen waits for its next frame while the pins are drawn anew all the time.
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn on_the_screen_by_hand() {
        use std::time::{Duration, Instant};
        use windows_sys::Win32::Graphics::{Dwm::DwmFlush, Gdi::{GetDC, GetPixel, ReleaseDC}};
        crate::true_pixels();
        let wait = |ms: u64| std::thread::sleep(Duration::from_millis(ms));
        let pixel = |x: i32, y: i32| unsafe { let dc = GetDC(std::ptr::null_mut()); let c = GetPixel(dc, x, y); ReleaseDC(std::ptr::null_mut(), dc); [(c & 255) as u8, (c >> 8 & 255) as u8, (c >> 16 & 255) as u8] };
        let card = Window::Card(imp::Card::new().expect("the graphics card's window"));
        let client = (100, 100, 800, 600);
        let seen = |p: Plain, lies: Lies| { card.draw(Box::new(p), client); let t = Instant::now(); while !card.turn(client, lies) { assert!(t.elapsed() < Duration::from_secs(3), "never painted"); wait(1); } t.elapsed() };
        let square = |c| Plain(800, 600, vec![[200, 200, 232, 232]], c);
        assert!(!card.hide_from_capture(false));
        let still = Lies { by: 1.0, at: (0.0, 0.0) };
        println!("the first drawing seen after {:.1} ms", seen(square([10, 200, 90, 255]), still).as_secs_f64() * 1e3);
        wait(200);
        assert_eq!(pixel(100 + 216, 100 + 216), [10, 200, 90], "its colour, red first");
        card.move_to(client, Lies { by: 1.0, at: (50.0, -20.0) });
        wait(100);
        assert_eq!(pixel(100 + 266, 100 + 196), [10, 200, 90], "moved");
        card.move_to(client, Lies { by: 1.5, at: (0.0, 0.0) });
        wait(100);
        assert_eq!((pixel(100 + 324, 100 + 324), pixel(100 + 345, 100 + 345)), ([10, 200, 90], [10, 200, 90]), "larger");
        card.show(false);
        wait(100);
        assert_ne!(pixel(100 + 324, 100 + 324), [10, 200, 90], "taken off");
        card.show(true);
        wait(100);
        assert_eq!(pixel(100 + 324, 100 + 324), [10, 200, 90], "put back");
        assert!(card.hide_from_capture(true));
        wait(200);
        assert_ne!(pixel(100 + 324, 100 + 324), [10, 200, 90], "in no copy of the screen");
        // thirty asked for one after the other, each before the last was seen
        for i in 0..30u8 {
            card.draw(Box::new(square([10, i, 90, 255])), client);
            wait(4);
        }
        assert!(seen(square([200, 40, 60, 255]), still) < Duration::from_millis(300), "held up by those not wanted");
        card.hide_from_capture(false);
        wait(200);
        assert_eq!(pixel(100 + 216, 100 + 216), [200, 40, 60], "the last one asked for");
        card.hide_from_capture(true);
        card.park();
        wait(100);
        // 4K, 300 pins, drawn anew as fast as they are seen, for 4 s
        let all = (0, 0, 3840, 2160);
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let s2 = stop.clone();
        let frames = std::thread::spawn(move || { let mut v = vec![]; while !s2.load(std::sync::atomic::Ordering::Relaxed) { let t = Instant::now(); unsafe { DwmFlush() }; v.push(t.elapsed().as_secs_f64() * 1e3); } v });
        let (t, mut n, mut slowest) = (Instant::now(), 0usize, Duration::ZERO);
        while t.elapsed() < Duration::from_secs(4) {
            // (as `Drawing` tells them: rows of squares 16 px high)
            let boxes = (0..300).flat_map(|i| { let (x, y) = ((i * 617 + n * 9) % 3760 / 16 * 16, (i * 389 + n * 5) % 2090 / 16 * 16); (0..4).map(move |r| [x, y + r * 16, x + 64, y + r * 16 + 16]) }).collect();
            card.draw(Box::new(Plain(3840, 2160, boxes, [8, 8, 8, 40])), all);
            loop {
                let turn = Instant::now();
                let there = card.turn(all, still);
                slowest = slowest.max(turn.elapsed());
                if there { break; }
                wait(1);
            }
            n += 1;
        }
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        let mut v = frames.join().unwrap();
        v.sort_by(f64::total_cmp);
        println!("{n} drawings of 300 pins in 4 s at 4K; the screen's next frame after {:.1} ms in the middle, {:.1} at one in a hundred, {:.1} at the longest; the slowest turn of the loop {:.2} ms", v[v.len() / 2], v[v.len() * 99 / 100], v[v.len() - 1], slowest.as_secs_f64() * 1e3);
        assert!(!card.gone());
    }
}
