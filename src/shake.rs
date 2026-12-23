//! By hand, with the game in front on its full map: how the pins go with the map on the screen itself, frame by frame.
//! The map is dragged as a hand does while every frame the screen shows is read (Windows' own copy of the desktop): where
//! the pins' marks are (`Over::marked`: squares of pure green, `MARKS` of the art's pixels apart) and how far the game's
//! map has gone. The one less the other is what a player sees as shaking. No picture is kept, only numbers.

use std::time::{Duration, Instant};
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::*;
use windows::core::Interface;
use windows_sys::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MOVE, KEYEVENTF_KEYUP, keybd_event, mouse_event};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetCursorPos, SetCursorPos};

/// The part of the screen read (4K: clear of the game's own buttons): its corner and size.
const PART: (usize, usize, usize, usize) = (1000, 560, 1600, 440);

/// A frame of the screen: when it was shown (s), each mark's middle, and the map in green.
struct Frame {
    at: f64,
    marks: Vec<(f64, f64)>,
    map: Vec<u8>,
}

/// Where the pointer is `t` seconds after a made-up hand's drag began, and whether it holds the button: strokes there and
/// back, each setting off and stopping as hands do, or round and round.
fn way(t: f64, round: bool) -> ((f64, f64), bool) {
    let ease = |u: f64| { let u = u.clamp(0.0, 1.0); u * u * u * (10.0 - 15.0 * u + 6.0 * u * u) };
    if round {
        let a = std::f64::consts::TAU * 2.0 * ease(t / 3.5);
        return ((420.0 * a.sin(), -260.0 * (1.0 - a.cos())), (-0.05..3.6).contains(&t));
    }
    let (each, took, stroke) = (0.8, 0.45, 900.0);
    let (k, u) = ((t / each).floor(), t.rem_euclid(each));
    let gone = stroke * ease((u - 0.1) / took);
    let x = if k % 2.0 == 0.0 { gone } else { stroke - gone };
    ((x, -0.45 * x), (0.05..0.62).contains(&u))
}

/// The map dragged for eight seconds. The pointer goes back to where it was.
fn drag() {
    unsafe {
        let mut from = std::mem::zeroed();
        GetCursorPos(&mut from);
        for (round, long, at) in [(false, 4.0, (1500, 1350)), (true, 3.7, (1700, 1350))] {
            let (t, mut down) = (Instant::now(), false);
            while t.elapsed().as_secs_f64() < long {
                let (p, held) = way(t.elapsed().as_secs_f64(), round);
                SetCursorPos(at.0 + p.0.round() as i32, at.1 + p.1.round() as i32);
                let what = if held == down { MOUSEEVENTF_MOVE } else if held { MOUSEEVENTF_LEFTDOWN } else { MOUSEEVENTF_LEFTUP };
                mouse_event(what, 0, 0, 0, 0);
                down = held;
                std::thread::sleep(Duration::from_millis(1));
            }
            if down {
                mouse_event(MOUSEEVENTF_LEFTUP, 0, 0, 0, 0);
            }
            std::thread::sleep(Duration::from_millis(300));
        }
        SetCursorPos(from.x, from.y);
    }
}

/// Each frame the screen shows until `over` says so.
fn frames(over: &dyn Fn() -> bool) -> windows::core::Result<Vec<Frame>> {
    unsafe {
        let mut first = 0;
        QueryPerformanceCounter(&mut first);
        let (mut device, mut context) = (None, None);
        D3D11CreateDevice(None, D3D_DRIVER_TYPE_HARDWARE, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT, None, D3D11_SDK_VERSION, Some(&mut device), None, Some(&mut context))?;
        let (device, context) = (device.unwrap(), context.unwrap());
        let output: IDXGIOutput1 = device.cast::<IDXGIDevice>()?.GetAdapter()?.EnumOutputs(0)?.cast()?;
        let copy = output.DuplicateOutput(&device)?;
        let (x, y, w, h) = PART;
        let wanted = D3D11_TEXTURE2D_DESC { Width: w as u32, Height: h as u32, MipLevels: 1, ArraySize: 1, Format: DXGI_FORMAT_B8G8R8A8_UNORM, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_STAGING, BindFlags: 0, CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32, MiscFlags: 0 };
        let mut read = None;
        device.CreateTexture2D(&wanted, None, Some(&mut read))?;
        let read = read.unwrap();
        let mut a_second = 0;
        QueryPerformanceFrequency(&mut a_second);
        let mut out = vec![];
        while !over() {
            let (mut info, mut what) = (DXGI_OUTDUPL_FRAME_INFO::default(), None);
            if copy.AcquireNextFrame(50, &mut info, &mut what).is_err() {
                continue;
            }
            if info.LastPresentTime != 0 && let Some(what) = what {
                let from = D3D11_BOX { left: x as u32, top: y as u32, front: 0, right: (x + w) as u32, bottom: (y + h) as u32, back: 1 };
                context.CopySubresourceRegion(&read, 0, 0, 0, 0, &what.cast::<ID3D11Texture2D>()?, 0, Some(&from));
                let mut m = D3D11_MAPPED_SUBRESOURCE::default();
                context.Map(&read, 0, D3D11_MAP_READ, 0, Some(&mut m))?;
                let (mut map, mut marks): (Vec<u8>, Vec<(f64, f64, f64)>) = (Vec::with_capacity(w * h), vec![]);
                for row in 0..h {
                    let line = std::slice::from_raw_parts(m.pData.cast::<u8>().add(row * m.RowPitch as usize), w * 4);
                    for (col, p) in line.chunks_exact(4).enumerate() {
                        map.push(p[1]);
                        if p[1] > 250 && p[0] < 6 && p[2] < 6 {
                            let (px, py) = (col as f64, row as f64);
                            match marks.iter_mut().find(|m| (m.0 / m.2 - px).abs() < 30.0 && (m.1 / m.2 - py).abs() < 30.0) {
                                Some(m) => (m.0, m.1, m.2) = (m.0 + px, m.1 + py, m.2 + 1.0),
                                None => marks.push((px, py, 1.0)),
                            }
                        }
                    }
                }
                context.Unmap(&read, 0);
                // (whole ones: 16 x 16)
                let marks = marks.into_iter().filter(|m| m.2 == 256.0).map(|m| (m.0 / m.2, m.1 / m.2)).collect();
                out.push(Frame { at: (info.LastPresentTime - first) as f64 / a_second as f64, marks, map });
            }
            copy.ReleaseFrame()?;
        }
        Ok(out)
    }
}

/// A picture a quarter as large each way.
fn small(a: &[u8]) -> Vec<u8> {
    let (w, h) = (PART.2, PART.3);
    (0..h / 4).flat_map(|y| (0..w / 4).map(move |x| ((0..4).flat_map(|j| (0..4).map(move |i| u32::from(a[(y * 4 + j) * w + x * 4 + i]))).sum::<u32>() / 16) as u8)).collect()
}

/// How far the map has gone from picture `a` to `b` (px; each with its small one), looked for around `near`.
fn gone(a: (&[u8], &[u8]), b: (&[u8], &[u8]), near: (i32, i32)) -> (i32, i32) {
    fn off(a: &[u8], b: &[u8], w: i32, h: i32, d: (i32, i32), step: usize) -> f64 {
        let (mut sum, mut n) = (0u64, 0u64);
        for y in (0.max(d.1)..h.min(h + d.1)).step_by(step) {
            for x in (0.max(d.0)..w.min(w + d.0)).step_by(step) {
                let (p, q) = (b[(y * w + x) as usize], a[((y - d.1) * w + x - d.0) as usize]);
                (sum, n) = (sum + u64::from(p.abs_diff(q).min(40)), n + 1);
            }
        }
        if n < 200 { f64::MAX } else { sum as f64 / n as f64 }
    }
    let best = |a: &[u8], b: &[u8], w: i32, h: i32, c: (i32, i32), around: i32, step: usize| {
        // (a row of places on each thread)
        let rows: Vec<i32> = (-around..=around).collect();
        std::thread::scope(|s| {
            let at: Vec<_> = rows.chunks(3).map(|rows| s.spawn(move || rows.iter().flat_map(|j| (-around..=around).map(move |i| (c.0 + i, c.1 + j))).map(|d| (off(a, b, w, h, d, step), d)).min_by(|p, q| p.0.total_cmp(&q.0)).unwrap())).collect();
            at.into_iter().map(|t| t.join().unwrap()).min_by(|p, q| p.0.total_cmp(&q.0)).unwrap().1
        })
    };
    let (w, h) = (PART.2 as i32, PART.3 as i32);
    let c = best(a.1, b.1, w / 4, h / 4, (near.0 / 4, near.1 / 4), 16, 2);
    best(a.0, b.0, w, h, (c.0 * 4, c.1 * 4), 5, 3)
}

/// By hand: how the game's map goes from one zoom to the next, frame by frame of the screen, by the wheel (`OW_WHEEL`:
/// "notches ms-between;..."), the pointer in the middle of the part read: each frame's size against the first, and
/// when, from the wheel's first turn.
#[test]
#[ignore]
fn how_the_game_zooms() {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::MOUSEEVENTF_WHEEL;
    crate::true_pixels();
    let (w, h) = (PART.2 / 4, PART.3 / 4);
    let (mx, my) = (w as f64 / 2.0, h as f64 / 2.0);
    for one in std::env::var("OW_WHEEL").unwrap().split(';') {
        let n: [i32; 2] = one.split_whitespace().map(|v| v.parse().unwrap()).collect::<Vec<i32>>().try_into().unwrap();
        unsafe { SetCursorPos((PART.0 + PART.2 / 2) as i32, (PART.1 + PART.3 / 2) as i32) };
        std::thread::sleep(Duration::from_millis(500));
        let t0 = Instant::now();
        let turned = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(400));
            let mut at = vec![];
            for _ in 0..n[0].abs() {
                at.push(t0.elapsed().as_secs_f64());
                unsafe { mouse_event(MOUSEEVENTF_WHEEL, 0, 0, 120 * n[0].signum(), 0) };
                std::thread::sleep(Duration::from_millis(n[1] as u64));
            }
            at
        });
        let all = frames(&|| t0.elapsed() > Duration::from_millis(1000 + n[0].unsigned_abs() as u64 * n[1] as u64)).unwrap();
        let turned = turned.join().unwrap();
        println!("ZOOM {one}: turned at {:?} ms", turned.iter().map(|t| ((t - turned[0]) * 1000.0).round()).collect::<Vec<_>>());
        let had = all.iter().filter(|f| f.at < turned[0]).next_back().map(|f| small(&f.map)).unwrap();
        // the first picture seen so much larger about the pointer
        let off = |b: &[u8], by: f64| {
            let (mut sum, mut n) = (0.0, 0.0);
            for y in (0..h).step_by(2) {
                for x in (0..w).step_by(2) {
                    let (ax, ay) = ((x as f64 + 0.5 - mx) / by + mx - 0.5, (y as f64 + 0.5 - my) / by + my - 0.5);
                    if ax < 0.0 || ay < 0.0 || ax >= (w - 1) as f64 || ay >= (h - 1) as f64 {
                        continue;
                    }
                    let (i, fx, fy) = (ay as usize * w + ax as usize, ax.fract(), ay.fract());
                    let v = |i: usize| f64::from(had[i]);
                    let a = (v(i) * (1.0 - fx) + v(i + 1) * fx) * (1.0 - fy) + (v(i + w) * (1.0 - fx) + v(i + w + 1) * fx) * fy;
                    (sum, n) = (sum + (a - f64::from(b[y * w + x])).abs().min(30.0), n + 1.0);
                }
            }
            sum / n
        };
        let mut last = 1.0f64;
        for f in all.iter().filter(|f| f.at > turned[0] - 0.02) {
            let b = small(&f.map);
            let near = (-40..=40).map(|k| last * (1.0 + f64::from(k) * 0.004)).min_by(|p, q| off(&b, *p).total_cmp(&off(&b, *q))).unwrap();
            let by = (-8..=8).map(|k| near * (1.0 + f64::from(k) * 0.0005)).min_by(|p, q| off(&b, *p).total_cmp(&off(&b, *q))).unwrap();
            last = by;
            println!("ZOOM   {:.1} {by:.4} {:.2}", (f.at - turned[0]) * 1000.0, off(&b, by));
        }
    }
}

fn shot(what: &str, name: &str) {
    let var = |k: &str| std::path::PathBuf::from(std::env::var(k).unwrap());
    let (dir, out) = (var("OW_IN"), var("OW_OUT"));
    for e in ["rgba", "txt"] {
        let _ = std::fs::remove_file(dir.join(what).with_extension(e));
    }
    let mut game = alogs_sanctum::capture::GameWindow::default();
    game.refresh("Aniimo");
    let (gx, gy, w, h) = game.client;
    std::fs::write(dir.join(what), "").unwrap();
    let t = Instant::now();
    while !dir.join(what).with_extension("txt").is_file() {
        if t.elapsed() > Duration::from_secs(5) {
            println!("SHOT {name}: nothing drawn");
            let _ = std::fs::remove_file(dir.join(what));
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    std::thread::sleep(Duration::from_millis(150));
    let m = (0..200).find_map(|_| {
        std::thread::sleep(Duration::from_millis(15));
        alogs_sanctum::shared_capture::try_grab(game.handle, w, h, (0, 0, w, h), false, false)
    }).expect("a picture of the game");
    let mut p = image::RgbImage::from_fn(m.w as u32, m.h as u32, |x, y| { let i = (y as usize * m.w + x as usize) * m.c; image::Rgb([m.data[i + 2], m.data[i + 1], m.data[i]]) });
    let (data, told) = (std::fs::read(dir.join(what).with_extension("rgba")).unwrap(), std::fs::read_to_string(dir.join(what).with_extension("txt")).unwrap());
    let n: Vec<i32> = told.lines().next().unwrap().split(' ').map(|v| v.parse().unwrap()).collect();
    for (i, c) in data.chunks_exact(4).enumerate().filter(|(_, c)| c[3] > 0) {
        let (x, y) = (i as i32 % n[0] + n[2] - gx, i as i32 / n[0] + n[3] - gy);
        if x >= 0 && y >= 0 && x < w && y < h {
            let to = p.get_pixel_mut(x as u32, y as u32);
            for k in 0..3 {
                to[k] = (u32::from(c[k]) + u32::from(to[k]) * (255 - u32::from(c[3])) / 255).min(255) as u8;
            }
        }
    }
    p.save(out.join(format!("{name}.png"))).unwrap();
    let mut why = std::collections::BTreeMap::new();
    told.lines().skip(1).for_each(|l| *why.entry(l.split('\t').next().unwrap().to_string()).or_insert(0) += 1);
    std::fs::write(out.join(format!("{name}.txt")), &told).unwrap();
    println!("SHOT {name}: {why:?}");
    for e in ["rgba", "txt"] {
        let _ = std::fs::remove_file(dir.join(what).with_extension(e));
    }
}

/// By hand: drags one after the other (`OW_DO`: "name button x y dx dy ms;..." on the screen; button l, r, m or n for
/// none; `map` closes and opens the game's map, `wheel` turns the wheel `dx` notches at x, y), each with when it began and ended,
/// for the pins' trace (`Over::trace`): a drag the game's map does not go with must not move them.
#[test]
#[ignore]
fn drags() {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
    crate::true_pixels();
    let ms = || std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis();
    for one in std::env::var("OW_DO").unwrap().split(';') {
        let w: Vec<&str> = one.split_whitespace().collect();
        let began = ms();
        // `shot name`: the game's picture with our pins (or our small map) laid over it, into `OW_OUT` (what is drawn is
        // asked of the plug-in with a file in its folder, `OW_IN`), and the list of the pins there
        if w[0] == "shot" || w[0] == "small" {
            shot(if w[0] == "shot" { "shot-full-map" } else { "shot-small-map" }, w[1]);
            continue;
        }
        // (`down` and `up`: a key, by its virtual key and scan code; Alt shows the pointer in the game)
        if w[0] == "down" || w[0] == "up" {
            unsafe { keybd_event(w[1].parse().unwrap(), w[2].parse().unwrap(), if w[0] == "up" { KEYEVENTF_KEYUP } else { 0 }, 0) };
            println!("DID {began} {} {one}", ms());
            std::thread::sleep(Duration::from_millis(250));
            continue;
        }
        if w[0] == "wait" {
            std::thread::sleep(Duration::from_millis(w[1].parse().unwrap()));
            continue;
        }
        if w[0] == "map" {
            for wait in [1500, 2000] {
                unsafe { keybd_event(0x4D, 0x32, 0, 0) };
                std::thread::sleep(Duration::from_millis(50));
                unsafe { keybd_event(0x4D, 0x32, KEYEVENTF_KEYUP, 0) };
                std::thread::sleep(Duration::from_millis(wait));
            }
            continue;
        }
        let n: Vec<i32> = w[2..].iter().map(|v| v.parse().unwrap()).collect();
        unsafe { SetCursorPos(n[0], n[1]) };
        std::thread::sleep(Duration::from_millis(120));
        if w[0] == "wheel" {
            for _ in 0..n[2].abs() {
                unsafe { mouse_event(MOUSEEVENTF_WHEEL, 0, 0, 120 * n[2].signum(), 0) };
                std::thread::sleep(Duration::from_millis(60));
            }
            println!("DID {began} {} {one}", ms());
            std::thread::sleep(Duration::from_millis(std::env::var("OW_PAUSE").map_or(900, |p| p.parse().unwrap())));
            continue;
        }
        let (down, up) = match w[1] { "l" => (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP), "r" => (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP), "m" => (MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP), _ => (MOUSEEVENTF_MOVE, MOUSEEVENTF_MOVE) };
        unsafe { mouse_event(down, 0, 0, 0, 0) };
        let (t, long) = (Instant::now(), f64::from(n[4]) / 1000.0);
        while t.elapsed().as_secs_f64() < long + 0.08 {
            let u = ((t.elapsed().as_secs_f64() - 0.04) / long).clamp(0.0, 1.0);
            let u = u * u * (3.0 - 2.0 * u);
            unsafe { (SetCursorPos(n[0] + (f64::from(n[2]) * u) as i32, n[1] + (f64::from(n[3]) * u) as i32), mouse_event(MOUSEEVENTF_MOVE, 0, 0, 0, 0)) };
            std::thread::sleep(Duration::from_millis(2));
        }
        unsafe { mouse_event(up, 0, 0, 0, 0) };
        println!("DID {began} {} {one}", ms());
        std::thread::sleep(Duration::from_millis(std::env::var("OW_PAUSE").map_or(900, |p| p.parse().unwrap())));
    }
}

#[test]
#[ignore]
fn how_the_pins_go_with_the_map() {
    crate::true_pixels();
    // the map closed and opened (M), so that every run begins with the player in the middle
    for wait in [1500, 2200] {
        unsafe {
            keybd_event(0x4D, 0x32, 0, 0);
            std::thread::sleep(Duration::from_millis(50));
            keybd_event(0x4D, 0x32, KEYEVENTF_KEYUP, 0);
        }
        std::thread::sleep(Duration::from_millis(wait));
    }
    let run = std::thread::spawn(|| { std::thread::sleep(Duration::from_millis(400)); drag() });
    let frames = frames(&|| run.is_finished()).unwrap();
    run.join().unwrap();
    // the map's way: against a picture kept until the map has gone far from it
    let smalls: Vec<Vec<u8>> = frames.iter().map(|f| small(&f.map)).collect();
    let (mut key, mut base, mut rel, mut step) = (0usize, (0i32, 0i32), (0i32, 0i32), (0i32, 0i32));
    let spacing = std::env::var("OW_BY").ok().and_then(|b| b.parse::<f64>().ok()).map(|by| crate::draw::MARKS / by);
    let mut out: Vec<(f64, (f64, f64), (f64, f64))> = vec![];
    // (where the marks were, told on from frame to frame: another drawing has them at the same places of the ground)
    let (mut lies, mut missed) = (None::<((f64, f64), (f64, f64))>, 0);
    let spacing = spacing.unwrap_or_else(|| {
        // (told from two marks beside one another)
        frames.iter().find_map(|f| f.marks.iter().flat_map(|a| f.marks.iter().map(move |b| b.0 - a.0)).filter(|d| *d > 100.0).min_by(f64::total_cmp)).expect("no marks on the screen: mark-full-map beside the program?")
    });
    for (i, f) in frames.iter().enumerate() {
        if i > 0 {
            let near = (rel.0 + step.0, rel.1 + step.1);
            let now = gone((&frames[key].map, &smalls[key]), (&f.map, &smalls[i]), near);
            (step, rel) = ((now.0 - rel.0, now.1 - rel.1), now);
            if rel.0.abs() > 300 || rel.1.abs() > 100 {
                (base, rel, key) = ((base.0 + rel.0, base.1 + rel.1), (0, 0), i);
            }
        }
        let map = (f64::from(base.0 + rel.0), f64::from(base.1 + rel.1));
        let Some(m) = f.marks.first() else { missed += 1; continue };
        // the mark less the map's way, within the marks' spacing, on from the last
        let raw = (m.0 - map.0, m.1 - map.1);
        let wrap = |v: f64, last: f64| last + (v - last + spacing / 2.0).rem_euclid(spacing) - spacing / 2.0;
        let (zero, last) = lies.unwrap_or((raw, raw));
        let on = (wrap(raw.0, last.0), wrap(raw.1, last.1));
        lies = Some((zero, on));
        out.push((f.at, map, (on.0 - zero.0, on.1 - zero.1)));
    }
    if let Ok(to) = std::env::var("OW_CSV") {
        std::fs::write(to, out.iter().map(|o| format!("{:.2},{},{},{:.1},{:.1}\n", o.0 * 1000.0, o.1.0, o.1.1, o.2.0, o.2.1)).collect::<String>()).unwrap();
    }
    // while the map moves: how far the pins are off it, and by how much that changes from one frame to the next
    let (mut off, mut shake, mut late) = (vec![], vec![], vec![]);
    for w in out.windows(2) {
        let (dt, went) = (w[1].0 - w[0].0, (w[1].1.0 - w[0].1.0, w[1].1.1 - w[0].1.1));
        let far = went.0.hypot(went.1);
        if far >= 3.0 && dt < 0.03 {
            off.push(w[1].2.0.hypot(w[1].2.1));
            shake.push((w[1].2.0 - w[0].2.0).hypot(w[1].2.1 - w[0].2.1));
            // (how long the pins are ahead of the map: more than nothing, ahead)
            if far > 10.0 {
                late.push((w[1].2.0 * went.0 + w[1].2.1 * went.1) / far / far * dt * 1000.0);
            }
        }
    }
    let at = |v: &mut Vec<f64>, p: f64| { v.sort_by(f64::total_cmp); v.get(((v.len().max(1) - 1) as f64 * p) as usize).copied().unwrap_or(-1.0) };
    println!("SHAKE {} frames, {missed} with no mark, {} moving; marks {spacing:.1} px apart; pins off the map {:.1} px usually, {:.1} for 1 in 10, {:.1} at most; changes from frame to frame {:.1} usually, {:.1} for 1 in 10, {:.1} at most; ahead by {:.1} ms ({:.1} to {:.1})",
        frames.len(), off.len(), at(&mut off, 0.5), at(&mut off, 0.9), at(&mut off, 1.0), at(&mut shake, 0.5), at(&mut shake, 0.9), at(&mut shake, 1.0), at(&mut late, 0.5), at(&mut late, 0.1), at(&mut late, 0.9));
}

/// By hand, and with nothing drawn that a player would not see: the game's map dragged as in `how_the_pins_go_with_the_map`,
/// and where it was at each frame of the screen (into `OW_CSV`: ms by the clock, px gone), to be laid beside the pins'
/// own trace (`Over::trace`), which says where they were put.
#[test]
#[ignore]
fn where_the_map_goes() {
    crate::true_pixels();
    let clock = || std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs_f64() * 1000.0;
    let run = std::thread::spawn(|| { std::thread::sleep(Duration::from_millis(400)); drag() });
    let began = clock();
    let frames = frames(&|| run.is_finished()).unwrap();
    run.join().unwrap();
    let smalls: Vec<Vec<u8>> = frames.iter().map(|f| small(&f.map)).collect();
    let (mut key, mut base, mut rel, mut step) = (0usize, (0i32, 0i32), (0i32, 0i32), (0i32, 0i32));
    let mut out = String::new();
    for (i, f) in frames.iter().enumerate() {
        if i > 0 {
            let now = gone((&frames[key].map, &smalls[key]), (&f.map, &smalls[i]), (rel.0 + step.0, rel.1 + step.1));
            (step, rel) = ((now.0 - rel.0, now.1 - rel.1), now);
            if rel.0.abs() > 300 || rel.1.abs() > 100 {
                (base, rel, key) = ((base.0 + rel.0, base.1 + rel.1), (0, 0), i);
            }
        }
        out += &format!("{:.2},{},{}\n", began + f.at * 1000.0, base.0 + rel.0, base.1 + rel.1);
    }
    std::fs::write(std::env::var("OW_CSV").unwrap(), out).unwrap();
    println!("PATH {} frames", frames.len());
}
