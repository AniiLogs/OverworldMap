//! The map's picture handed to its window. aLogs' overlay window (`Layered::show_premultiplied`) makes a bitmap for
//! every picture: a copy of the picture, a new bitmap of Windows' (allocated and cleared), a second copy into it, and
//! the bitmap freed again: 2.3 ms for the map's 640 x 680 at 4K, 60 times a second while the player moves (window_cost,
//! 21 Dec 2026). Here one bitmap is kept for as long as the size stays, and the picture is written into it once, its
//! red and blue swapped on the way. The pixels on the screen are the same.

#[cfg(windows)]
mod imp {
    use windows_sys::Win32::Foundation::{HWND, POINT, SIZE};
    use windows_sys::Win32::Graphics::Gdi::{
        AC_SRC_ALPHA, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, HBITMAP, HDC, HGDIOBJ, ReleaseDC, SelectObject,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{ULW_ALPHA, UpdateLayeredWindow};

    pub struct Surface {
        mem: HDC,
        bmp: HBITMAP,
        old: HGDIOBJ,
        bits: *mut u8,
        size: (i32, i32),
    }

    // the handles are this thread's own for as long as the surface lives, and it is never shared
    unsafe impl Send for Surface {}

    impl Surface {
        pub fn new() -> Surface {
            Surface { mem: std::ptr::null_mut(), bmp: std::ptr::null_mut(), old: std::ptr::null_mut(), bits: std::ptr::null_mut(), size: (0, 0) }
        }

        fn free(&mut self) {
            unsafe {
                if !self.mem.is_null() {
                    SelectObject(self.mem, self.old);
                    DeleteObject(self.bmp as HGDIOBJ);
                    DeleteDC(self.mem);
                }
            }
            (self.mem, self.bmp, self.bits, self.size) = (std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut(), (0, 0));
        }

        /// A bitmap of this size, kept; false when Windows gives none.
        fn sized(&mut self, w: i32, h: i32) -> bool {
            if self.size == (w, h) && !self.bits.is_null() {
                return true;
            }
            self.free();
            unsafe {
                let screen = GetDC(std::ptr::null_mut());
                let mem = CreateCompatibleDC(screen);
                let mut bmi: BITMAPINFO = std::mem::zeroed();
                bmi.bmiHeader = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, biCompression: 0, biSizeImage: 0,
                    biXPelsPerMeter: 0, biYPelsPerMeter: 0, biClrUsed: 0, biClrImportant: 0 };
                let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
                let bmp = CreateDIBSection(screen, &bmi, DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0);
                ReleaseDC(std::ptr::null_mut(), screen);
                if mem.is_null() || bmp.is_null() || bits.is_null() {
                    if !bmp.is_null() {
                        DeleteObject(bmp as HGDIOBJ);
                    }
                    if !mem.is_null() {
                        DeleteDC(mem);
                    }
                    return false;
                }
                self.old = SelectObject(mem, bmp as HGDIOBJ);
                (self.mem, self.bmp, self.bits, self.size) = (mem, bmp, bits.cast(), (w, h));
            }
            true
        }

        /// The premultiplied RGBA picture (tiny-skia's) there on the screen (left, top, width, height), at this strength
        /// (255: as it is). A new picture replaces the strength the window had, so it comes along each time. The window
        /// `hwnd` is `room` then: as large as the picture, or larger, with nothing beside it but this cover (0 to 255: a
        /// window gets the mouse only where it has some).
        pub fn show(&mut self, hwnd: usize, rgba: &[u8], at: (i32, i32, i32, i32), room: (i32, i32, i32, i32), cover: u8, strength: u8) -> bool {
            let (x, y) = (at.0 - room.0, at.1 - room.1);
            let fits = at.2 > 0 && at.3 > 0 && x >= 0 && y >= 0 && x + at.2 <= room.2 && y + at.3 <= room.3;
            if !fits || rgba.len() != (at.2 * at.3 * 4) as usize || !self.sized(room.2, room.3) {
                return false;
            }
            unsafe {
                let out = std::slice::from_raw_parts_mut(self.bits, (room.2 * room.3 * 4) as usize);
                super::placed(rgba, at.2 as usize, out, room.2 as usize, (x as usize, y as usize), cover);
                let blend = BLENDFUNCTION { BlendOp: 0, BlendFlags: 0, SourceConstantAlpha: strength, AlphaFormat: AC_SRC_ALPHA as u8 };
                let (pt, sz, src) = (POINT { x: room.0, y: room.1 }, SIZE { cx: room.2, cy: room.3 }, POINT { x: 0, y: 0 });
                UpdateLayeredWindow(hwnd as HWND, std::ptr::null_mut(), &pt, &sz, self.mem, &src, 0, &blend, ULW_ALPHA) != 0
            }
        }
    }

    impl Drop for Surface {
        fn drop(&mut self) {
            self.free();
        }
    }
}

#[cfg(not(windows))]
mod imp {
    pub struct Surface;

    impl Surface {
        pub fn new() -> Surface {
            Surface
        }

        pub fn show(&mut self, _: usize, _: &[u8], _: (i32, i32, i32, i32), _: (i32, i32, i32, i32), _: u8, _: u8) -> bool {
            false
        }
    }
}

pub use imp::Surface;

/// The picture, `wide` pixels wide, put into one of `all` pixels with its corner at (x, y), red and blue swapped on the
/// way. That one is emptied beside it, and nowhere has less cover than this.
#[cfg_attr(not(windows), allow(dead_code))]
fn placed(from: &[u8], wide: usize, to: &mut [u8], all: usize, (x, y): (usize, usize), cover: u8) {
    let empty = |to: &mut [u8]| to.chunks_exact_mut(4).for_each(|p| p.copy_from_slice(&[0, 0, 0, cover]));
    let (above, rest) = to.split_at_mut(y * all * 4);
    let (there, below) = rest.split_at_mut(from.len() / wide * all);
    empty(above);
    empty(below);
    for (row, from) in there.chunks_exact_mut(all * 4).zip(from.chunks_exact(wide * 4)) {
        let (left, row) = row.split_at_mut(x * 4);
        let (own, right) = row.split_at_mut(wide * 4);
        empty(left);
        swapped(from, own, cover);
        empty(right);
    }
}

/// RGBA into BGRA (or back), four bytes at a time, with no less cover than this.
#[cfg_attr(not(windows), allow(dead_code))]
fn swapped(from: &[u8], to: &mut [u8], cover: u8) {
    for (o, p) in to.chunks_exact_mut(4).zip(from.chunks_exact(4)) {
        o.copy_from_slice(&[p[2], p[1], p[0], p[3].max(cover)]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn red_and_blue_change_places_and_nothing_else() {
        let from = [1, 2, 3, 4, 50, 60, 70, 80];
        let mut to = [0u8; 8];
        swapped(&from, &mut to, 0);
        assert_eq!(to, [3, 2, 1, 4, 70, 60, 50, 80]);
    }

    /// Wherever in a larger window the picture is put, it is there whole and nothing of the one before is left beside it;
    /// and all of the window has the cover asked for.
    #[test]
    fn a_picture_in_a_larger_window_has_nothing_beside_it() {
        let (wide, high, all, down) = (5, 4, 9, 7);
        let from: Vec<u8> = (0..wide * high * 4).map(|i| i as u8 + 1).collect();
        for ((x, y), cover) in [(0, 0), (4, 3), (2, 1), (0, 3), (4, 0)].into_iter().flat_map(|at| [(at, 0), (at, 2), (at, 40), (at, 255)]) {
            let mut to = vec![200u8; all * down * 4];
            placed(&from, wide, &mut to, all, (x, y), cover);
            for (i, p) in to.chunks_exact(4).enumerate() {
                let (px, py) = (i % all, i / all);
                let own = ((x..x + wide).contains(&px) && (y..y + high).contains(&py)).then(|| &from[((py - y) * wide + px - x) * 4..][..4]);
                assert_eq!(p, own.map_or([0, 0, 0, cover], |o| [o[2], o[1], o[0], o[3].max(cover)]), "{px},{py}, put at {x},{y}, cover {cover}");
            }
        }
        let mut to = vec![200u8; wide * high * 4];
        placed(&from, wide, &mut to, wide, (0, 0), 0);
        assert_eq!((&to[..4], to.last()), (&[3, 2, 1, 4][..], from.last()), "as large as the window");
    }

    /// The kept bitmap holds what aLogs' own way hands the window: the picture with red and blue swapped, at every
    /// size in turn (a new bitmap for a new size, the same one for the same).
    #[cfg(windows)]
    #[test]
    fn the_kept_bitmap_follows_the_pictures_size() {
        let Some(win) = alogs_capture::layered::Layered::new() else { return };
        let mut s = Surface::new();
        for (w, h) in [(64, 48), (64, 48), (120, 90), (64, 48)] {
            let pic: Vec<u8> = (0..w * h * 4).map(|i| (i * 7 % 256) as u8).collect();
            let at = (-32000, -32000, w, h);
            assert!(s.show(win.hwnd, &pic, at, at, 0, 255), "{w}x{h}");
            assert!(s.show(win.hwnd, &pic, at, (-32010, -32000, w + 10, h + 1), 2, 255), "{w}x{h} in a larger window");
            assert!(!s.show(win.hwnd, &pic, at, (-32000, -32000, w, h - 1), 0, 255) && !s.show(win.hwnd, &pic, at, (-31999, -32000, w, h), 0, 255), "past the window's edge");
        }
        assert!(!s.show(win.hwnd, &[0; 16], (0, 0, 64, 48), (0, 0, 64, 48), 0, 255), "a picture of another size than said");
        win.park();
    }

    /// By hand (a screen is needed): a picture shown through the kept bitmap is on the screen pixel for pixel, as the
    /// same picture shown aLogs' own way is.
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn shown_on_the_screen() {
        use windows_sys::Win32::Graphics::Gdi::{GetDC, GetPixel, ReleaseDC};
        crate::true_pixels();
        let win = alogs_capture::layered::Layered::new().unwrap();
        alogs_capture::layered::pump();
        let (w, h) = (96i32, 64i32);
        // opaque, every pixel its own colour
        let pic: Vec<u8> = (0..w * h).flat_map(|i| [(i % w * 2) as u8, (i / w * 3) as u8, ((i * 5) % 251) as u8, 255]).collect();
        let on_screen = |x: i32, y: i32| unsafe {
            let dc = GetDC(std::ptr::null_mut());
            let c = GetPixel(dc, 200 + x, 200 + y);
            ReleaseDC(std::ptr::null_mut(), dc);
            [(c & 0xFF) as u8, (c >> 8 & 0xFF) as u8, (c >> 16 & 0xFF) as u8]
        };
        let spots = [(0, 0), (95, 63), (17, 40), (60, 5), (33, 33)];
        let mut seen = vec![];
        for kept in [false, true] {
            if kept {
                assert!(Surface::new().show(win.hwnd, &pic, (200, 200, w, h), (200, 200, w, h), 0, 255));
            } else {
                assert!(win.show_premultiplied(&pic, w, h, 200, 200));
            }
            alogs_capture::layered::pump();
            std::thread::sleep(std::time::Duration::from_millis(300));
            let got: Vec<[u8; 3]> = spots.iter().map(|&(x, y)| on_screen(x, y)).collect();
            for (&(x, y), g) in spots.iter().zip(&got) {
                let i = ((y * w + x) * 4) as usize;
                assert_eq!(g[..], pic[i..i + 3], "kept {kept} at {x},{y}");
            }
            seen.push(got);
            win.park();
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
        assert_eq!(seen[0], seen[1]);
        // a new picture at strength 1 is as good as unseen, also where one at full strength was before
        let before: Vec<[u8; 3]> = spots.iter().map(|&(x, y)| on_screen(x, y)).collect();
        let mut s = Surface::new();
        for strength in [255, 1] {
            assert!(s.show(win.hwnd, &pic, (200, 200, w, h), (200, 200, w, h), 0, strength));
        }
        alogs_capture::layered::pump();
        std::thread::sleep(std::time::Duration::from_millis(300));
        for (&(x, y), b) in spots.iter().zip(&before) {
            assert!(on_screen(x, y).iter().zip(b).all(|(a, b)| a.abs_diff(*b) <= 2), "seen at {x},{y}");
        }
        win.park();
    }
}
