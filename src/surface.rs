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

        /// The premultiplied RGBA picture (tiny-skia's) as the whole of the window `hwnd` at screen (x, y), at this
        /// strength (255: as it is). A new picture replaces the strength the window had, so it comes along each time.
        pub fn show(&mut self, hwnd: usize, rgba: &[u8], (w, h): (i32, i32), (x, y): (i32, i32), strength: u8) -> bool {
            if w <= 0 || h <= 0 || rgba.len() != (w * h * 4) as usize || !self.sized(w, h) {
                return false;
            }
            unsafe {
                let out = std::slice::from_raw_parts_mut(self.bits, rgba.len());
                super::swapped(rgba, out);
                let blend = BLENDFUNCTION { BlendOp: 0, BlendFlags: 0, SourceConstantAlpha: strength, AlphaFormat: AC_SRC_ALPHA as u8 };
                let (pt, sz, src) = (POINT { x, y }, SIZE { cx: w, cy: h }, POINT { x: 0, y: 0 });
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

        pub fn show(&mut self, _: usize, _: &[u8], _: (i32, i32), _: (i32, i32), _: u8) -> bool {
            false
        }
    }
}

pub use imp::Surface;

/// RGBA into BGRA (or back), four bytes at a time.
#[cfg_attr(not(windows), allow(dead_code))]
fn swapped(from: &[u8], to: &mut [u8]) {
    for (o, p) in to.chunks_exact_mut(4).zip(from.chunks_exact(4)) {
        o.copy_from_slice(&[p[2], p[1], p[0], p[3]]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn red_and_blue_change_places_and_nothing_else() {
        let from = [1, 2, 3, 4, 50, 60, 70, 80];
        let mut to = [0u8; 8];
        swapped(&from, &mut to);
        assert_eq!(to, [3, 2, 1, 4, 70, 60, 50, 80]);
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
            assert!(s.show(win.hwnd, &pic, (w, h), (-32000, -32000), 255), "{w}x{h}");
        }
        assert!(!s.show(win.hwnd, &[0; 16], (64, 48), (0, 0), 255), "a picture of another size than said");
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
                assert!(Surface::new().show(win.hwnd, &pic, (w, h), (200, 200), 255));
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
            assert!(s.show(win.hwnd, &pic, (w, h), (200, 200), strength));
        }
        alogs_capture::layered::pump();
        std::thread::sleep(std::time::Duration::from_millis(300));
        for (&(x, y), b) in spots.iter().zip(&before) {
            assert!(on_screen(x, y).iter().zip(b).all(|(a, b)| a.abs_diff(*b) <= 2), "seen at {x},{y}");
        }
        win.park();
    }
}
