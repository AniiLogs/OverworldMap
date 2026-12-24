//! How often the player's place is right, measured by hand (`cargo test --release -- --ignored --nocapture <name>`,
//! `OW_DATA`: the plug-in's data folder with the maps): minimaps drawn as the game draws them (place.rs; checked against
//! real ones, 20 Dec 2026) at places all over a world, and rides across it.

use crate::place::{self, Tone};
use crate::follow;
use crate::track::{self, Track};
use crate::world::{self, World};
use alogs_sanctum::cv::Mat;
use alogs_sanctum::vision::P2;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

fn var(k: &str) -> Option<String> {
    std::env::var(k).ok()
}

fn number(k: &str, usual: usize) -> usize {
    var(k).and_then(|v| v.parse().ok()).unwrap_or(usual)
}

fn load(which: usize) -> World {
    world::load(Path::new(&var("OW_DATA").expect("OW_DATA")), &world::REGIONS[which], &|_| {}).unwrap()
}

/// The same every time for the same number.
struct Rnd(u64);

impl Rnd {
    fn new(n: usize) -> Rnd {
        let mut r = Rnd((n as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0x5555);
        (0..4).for_each(|_| { r.f(); });
        r
    }

    /// 0 to 1.
    fn f(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }

}

/// What one minimap is drawn with.
#[derive(Clone, Debug)]
struct How {
    ui: f64,
    cone: f64,
    /// The game's icons: 0 none, 1 all, 2 half of them (the map's filters, a newer account).
    icons: usize,
    tone: Tone,
    /// How far the art is off by itself: real pictures are off by 2 at 4K and by 4 at 1080p.
    grain: f64,
    /// Coloured circles over parts of it (quests, events).
    circles: usize,
    /// A tracked path.
    path: bool,
    /// The share of it under fog, land not yet explored.
    fog: f64,
    /// The brightness behind the minimap: day or night.
    behind: f64,
    seed: usize,
}

impl How {
    fn new(r: &mut Rnd, n: usize, odd: bool) -> How {
        let off = ((r.f() - 0.5) * if odd { 40.0 } else { 3.0 }) as f32;
        let usual = Tone::default();
        How {
            ui: [1.0, 4.0 / 3.0, 2.0][n % 3],
            cone: r.f() * 360.0,
            icons: (n / 3) % 3,
            tone: Tone { gain: if odd { 0.6 + 0.2 * r.f() as f32 } else { 0.69 + 0.02 * r.f() as f32 }, veil: usual.veil.map(|v| v + off) },
            grain: if n.is_multiple_of(3) { 5.0 } else { 3.5 },
            circles: if r.f() < 0.2 { 1 + (r.f() * 2.0) as usize } else { 0 },
            path: r.f() < 0.2,
            fog: if r.f() < 0.12 { 0.2 + 0.5 * r.f() } else { 0.0 },
            behind: 30.0 + 200.0 * r.f(),
            seed: n,
        }
    }
}

/// The minimap as the game draws it at a place.
fn drawn(world: &World, at: P2, zoom: f64, h: &How) -> Mat {
    let side = (210.0 * h.ui).round() as usize;
    let half = side as f64 / 2.0;
    let mut r = Rnd::new(h.seed);
    // what differs from the art lies still on the ground
    let grain = |x: i64, y: i64, c: usize| {
        let v = (x.wrapping_mul(73_856_093) ^ y.wrapping_mul(19_349_663) ^ (c as i64 + 1).wrapping_mul(83_492_791)) as u64;
        let v = (v ^ (v >> 29)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        let v = (v ^ (v >> 32)).wrapping_mul(0x94D0_49BB_1331_11EB) >> 40;
        ((v & 0xFFF) as f64 + (v >> 12) as f64 - 4095.0) / 1672.0 * h.grain
    };
    let circles: Vec<(P2, f64, [f64; 3])> = (0..h.circles).map(|_| {
        let colours = [[230.0, 170.0, 60.0], [60.0, 190.0, 240.0], [80.0, 80.0, 235.0]];
        (((r.f() - 0.5) * side as f64, (r.f() - 0.5) * side as f64), (0.1 + 0.3 * r.f()) * side as f64, colours[(r.f() * 3.0) as usize])
    }).collect();
    let (fog_way, path_way) = (r.f() * std::f64::consts::TAU, r.f() * std::f64::consts::PI);
    let by = zoom * h.ui;
    let (art, row) = (&world.art, world.art.w * 3);
    let mut mm = Mat::new(side, side, 3);
    for (i, out) in mm.data.chunks_exact_mut(3).enumerate() {
        let (x, y) = (i % side, i / side);
        let (dx, dy) = (x as f64 + 0.5 - half, y as f64 + 0.5 - half);
        let d = dx.hypot(dy) / half;
        // between the art's pixels too
        let (ax, ay) = ((at.0 + dx / by - 0.5).clamp(0.0, art.w as f64 - 1.001), (at.1 + dy / by - 0.5).clamp(0.0, art.h as f64 - 1.001));
        let (fx, fy) = (ax.fract(), ay.fract());
        let o = ay as usize * row + ax as usize * 3;
        let (ground_x, ground_y) = (ax / 1.5, ay / 1.5);
        let (gx, gy, ux, uy) = (ground_x as i64, ground_y as i64, ground_x.fract(), ground_y.fract());
        let edge = if (0.915..0.93).contains(&d) { 0.6 } else { ((0.93 - d) / 0.19).clamp(0.0, 1.0) };
        let white = place::cone_white(d, (dx.atan2(-dy).to_degrees() - h.cone + 540.0).rem_euclid(360.0) - 180.0);
        for (c, out) in out.iter_mut().enumerate() {
            let p = |k: usize| f64::from(art.data[o + k + c]);
            let g = |x: i64, y: i64| grain(x, y, c);
            let mut v = (p(0) * (1.0 - fx) + p(3) * fx) * (1.0 - fy) + (p(row) * (1.0 - fx) + p(row + 3) * fx) * fy;
            for ((cx, cy), wide, colour) in &circles {
                if (dx - cx).hypot(dy - cy) < *wide {
                    v = v * 0.7 + colour[c] * 0.3;
                }
            }
            if h.fog > 0.0 && (dx * fog_way.cos() + dy * fog_way.sin()) / half > 1.0 - 1.4 * h.fog {
                v = v * 0.1 + [150.0, 140.0, 130.0][c] * 0.9;
            }
            if h.path && dy > 0.0 && (dx * path_way.sin() + dy * path_way.cos()).abs() < 2.5 * h.ui {
                v = [90.0, 230.0, 250.0][c];
            }
            v += (g(gx, gy) * (1.0 - ux) + g(gx + 1, gy) * ux) * (1.0 - uy) + (g(gx, gy + 1) * (1.0 - ux) + g(gx + 1, gy + 1) * ux) * uy;
            let map = f64::from(h.tone.gain) * v + f64::from(h.tone.veil[c]);
            let v = (map * edge + h.behind * (1.0 - edge)) * (1.0 - white) + 255.0 * white;
            *out = if d < 0.11 { [60, 220, 250][c] } else { v.round().clamp(0.0, 255.0) as u8 };
        }
    }
    if h.icons > 0 {
        icons(world, at, by, h, &mut mm);
    }
    mm
}

/// The game's own icons over it, the collected ones pale with a green tick.
fn icons(world: &World, at: P2, by: f64, h: &How, mm: &mut Mat) {
    let (side, half, wide) = (mm.w as i32, mm.w as f64 / 2.0, (11.5 * h.ui) as i32);
    for p in &world.pins {
        let shown = matches!(p.layer.as_str(), "teleports" | "ambers" | "misc" | "eggs") || p.kind_is_chest(world);
        let (px, py) = (half + (f64::from(p.x) - at.0) * by, half + (f64::from(p.y) - at.1) * by);
        if !shown || (px - half).hypot(py - half) > 0.88 * half || (h.icons == 2 && p.key.len().is_multiple_of(2)) {
            continue;
        }
        let Some(icon) = world.icons.get(p.icon).and_then(Option::as_ref) else { continue };
        let k = f64::from(wide * 2) / f64::from(icon.width().max(icon.height()));
        let got = !(p.x as usize + p.y as usize).is_multiple_of(5);
        for (y, x) in (-wide..wide).flat_map(|y| (-wide..wide).map(move |x| (y, x))) {
            let (tx, ty) = (px as i32 + x, py as i32 + y);
            let Some(q) = icon.pixel((f64::from(x + wide) / k) as u32, (f64::from(y + wide) / k) as u32) else { continue };
            if !(0..side).contains(&tx) || !(0..side).contains(&ty) {
                continue;
            }
            let out = &mut mm.data[(ty * side + tx) as usize * 3..][..3];
            let a = f64::from(q.alpha()) / 255.0;
            for (o, v) in out.iter_mut().zip([q.blue(), q.green(), q.red()]) {
                let (v, a) = if got { (225.0, a * 0.6) } else { ((f64::from(v) / a.max(0.01)).min(255.0), a) };
                *o = (f64::from(*o) * (1.0 - a) + v * a) as u8;
            }
            if got && (x - wide / 2).pow(2) + (y - wide / 2).pow(2) < (wide * 2 / 5).pow(2) {
                out.copy_from_slice(&[60, 220, 150]);
            }
        }
    }
}

/// A place: seven of ten near something to collect, the rest anywhere, the sea and the edges too.
fn somewhere(world: &World, r: &mut Rnd) -> (P2, bool) {
    let near = r.f() < 0.7;
    let at = if near {
        let p = &world.pins[(r.f() * world.pins.len() as f64) as usize];
        (f64::from(p.x) + r.f() * 120.0 - 60.0, f64::from(p.y) + r.f() * 120.0 - 60.0)
    } else {
        (r.f() * world.art.w as f64, r.f() * world.art.h as f64)
    };
    ((at.0.clamp(1.0, world.art.w as f64 - 1.0), at.1.clamp(1.0, world.art.h as f64 - 1.0)), near)
}

/// How much the land around a place says where it is: how far the art compared is off, in grey levels of the minimap, when
/// it is moved a few pixels, whichever way says least. The open sea and the sky: next to nothing.
fn shows(world: &World, at: P2) -> f64 {
    let art = &world.art;
    let p = |x: i32, y: i32| &art.data[((at.1 as i32 + y).clamp(0, art.h as i32 - 1) as usize * art.w + (at.0 as i32 + x).clamp(0, art.w as i32 - 1) as usize) * 3..][..3];
    let spots: Vec<(i32, i32)> = (-20i32..=20).flat_map(|y| (-20i32..=20).map(move |x| (x * 3, y * 3))).filter(|(x, y)| (15.0..63.0).contains(&f64::from(x * x + y * y).sqrt())).collect();
    (0..16).map(|k| {
        let (s, c) = (f64::from(k) * std::f64::consts::TAU / 16.0).sin_cos();
        let (dx, dy) = ((8.0 * c).round() as i32, (8.0 * s).round() as i32);
        (spots.iter().map(|&(x, y)| (0..3).map(|c| (0.7 * (f64::from(p(x, y)[c]) - f64::from(p(x + dx, y + dy)[c]))).powi(2)).sum::<f64>() / 3.0).sum::<f64>() / spots.len() as f64).sqrt()
    }).fold(f64::MAX, f64::min)
}

/// Less than this is nothing to go by.
const SHOWS: f64 = 1.0;

/// A place further off than this many art pixels (4 m) is wrong.
const WRONG: f64 = 6.0;

fn apart(a: P2, b: P2) -> f64 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

/// Places all over a world looked for: `OW_WORLD`, `OW_COUNT`, `OW_ODD=1` for screens that change the colours,
/// `OW_PLAIN=1` evenly over the whole map with nothing on it, `OW_CSV`.
#[test]
#[ignore]
fn whole_world() {
    let world = load(number("OW_WORLD", 0));
    let (count, odd, plain) = (number("OW_COUNT", 1000), number("OW_ODD", 0) > 0, number("OW_PLAIN", 0) > 0);
    struct One { n: usize, shows: f64, truth: f64, truth2: f64, at: P2, near: bool, how: How, sure: bool, off: f64, again: bool, off2: f64, fit: f64, next: f64 }
    let (next, all) = (AtomicUsize::new(0), Mutex::new(vec![]));
    std::thread::scope(|s| (0..number("OW_THREADS", 8)).for_each(|_| { s.spawn(|| loop {
        let n = next.fetch_add(1, Ordering::Relaxed);
        if n >= count {
            break;
        }
        follow::below_normal();
        let mut r = Rnd::new(n + 100_000 * number("OW_SET", 0));
        let (mut at, near) = somewhere(&world, &mut r);
        let mut how = How::new(&mut r, n, odd);
        if plain {
            // evenly over the whole map with nothing over it but the cone: where is it hard?
            at = (r.f() * world.art.w as f64, r.f() * world.art.h as f64);
            how = How { icons: 0, circles: 0, path: false, fog: 0.0, ..how };
        }
        let look = |at: P2, how: &How| {
            let mm = drawn(&world, at, place::DRAWN, how);
            track::find(&mm, how.ui, place::camera(&mm, None), &world, &Tone::default()).map(|f| f.0)
        };
        let f = look(at, &how);
        let sure = f.is_some_and(|f| f.sure());
        // once more 0.6 s later, a little way on
        let (way, gone) = (r.f() * std::f64::consts::TAU, 10.0 + 25.0 * r.f());
        let at2 = (at.0 + way.cos() * gone, at.1 + way.sin() * gone);
        let g = if sure { None } else { look(at2, &How { cone: how.cone + 40.0, seed: how.seed + 777_777, ..how.clone() }) };
        let again = g.zip(f).is_some_and(|(g, f)| g.sure() || g.again(&f, 0.6));
        let truth = |at: P2, how: &How| { let mm = drawn(&world, at, place::DRAWN, how); place::Look::new(&mm, how.ui, place::DRAWN, place::camera(&mm, None), &Tone::default()).around(&world.art, at, 2).off };
        all.lock().unwrap().push(One { n, shows: shows(&world, at), truth: truth(at, &how), truth2: f.map_or(9999.0, |_| truth(at2, &How { cone: how.cone + 40.0, seed: how.seed + 777_777, ..how.clone() })), at, near, how, sure, off: f.map_or(9999.0, |f| apart(f.at, at)), again, off2: g.map_or(9999.0, |g| apart(g.at, at2)), fit: f.map_or(99.0, |f| f.off), next: f.map_or(99.0, |f| f.next) });
    }); }));
    let all = all.into_inner().unwrap();
    println!("{} {}", world.region.name, if odd { "on screens that change the colours" } else { "" });
    let tell = |name: &str, which: &dyn Fn(&One) -> bool| {
        let v: Vec<&One> = all.iter().filter(|o| which(o)).collect();
        let share = |k: usize| 100.0 * k as f64 / v.len().max(1) as f64;
        let many = |f: &dyn Fn(&&&One) -> bool| v.iter().filter(f).count();
        let (right, wrong) = (many(&|o| o.sure && o.off < WRONG), many(&|o| o.sure && o.off >= WRONG));
        let (right2, wrong2) = (many(&|o| o.again && o.off2 < WRONG), many(&|o| o.again && o.off2 >= WRONG));
        println!("  {name:<16} {:5} places: right {:5.1}%, WRONG {wrong}, not sure {:5.1}%; with a second look right {:5.1}%, WRONG {}", v.len(), share(right), share(v.len() - right - wrong), share(right + right2), wrong + wrong2);
    };
    tell("all", &|_| true);
    tell("shows land", &|o| o.shows >= SHOWS);
    tell("land near pins", &|o| o.near && o.shows >= SHOWS);
    tell("nothing to see", &|o| o.shows < SHOWS);
    tell("near pins", &|o| o.near);
    tell("anywhere", &|o| !o.near);
    tell("plain picture", &|o| o.near && o.how.circles == 0 && !o.how.path && o.how.fog == 0.0);
    tell("icons off", &|o| o.how.icons == 0);
    tell("icons on", &|o| o.how.icons == 1);
    tell("half of them", &|o| o.how.icons == 2);
    tell("circles, paths", &|o| o.how.circles > 0 || o.how.path);
    tell("fog", &|o| o.how.fog > 0.0);
    let mut off: Vec<f64> = all.iter().filter(|o| o.sure && o.off < WRONG).map(|o| o.off / world.region.metre).collect();
    off.sort_by(f64::total_cmp);
    if let Some(last) = off.len().checked_sub(1) {
        println!("  the right ones are off by {:.2} m usually, {:.2} m for 1 of 100", off[last / 2], off[last * 99 / 100]);
    }
    for o in all.iter().filter(|o| o.sure && o.off >= WRONG || o.again && o.off2 >= WRONG) {
        println!("  WRONG at {:?} {:.0} px ({:.0}), {:.2} next {:.2}, {:?}", o.at, o.off, o.off2, o.fit, o.next, o.how);
    }
    if var("OW_TELL").is_some() {
        for o in all.iter().filter(|o| o.shows >= SHOWS && !o.sure && !o.again) {
            println!("  MISS {} shows {:.1} at {:.0?}: found {:.0} px off at {:.2}, next {:.2}, truth {:.2}; second {:.0} px off, truth {:.2}; icons {} circles {} path {} fog {:.2} ui {:.1}", o.n, o.shows, o.at, o.off, o.fit, o.next, o.truth, o.off2, o.truth2, o.how.icons, o.how.circles, o.how.path, o.how.fog, o.how.ui);
        }
    }
    if let Some(to) = var("OW_CSV") {
        let rows: String = all.iter().map(|o| format!("{},{:.2},{:.1},{:.1},{},{:.1},{:.3},{:.3},{},{:.1},{}\n", o.n, o.shows, o.at.0, o.at.1, u8::from(o.sure), o.off, o.fit, o.next, u8::from(o.again), o.off2, o.near)).collect();
        std::fs::write(to, rows).unwrap();
    }
}

/// Rides across a world, 30 pictures a second for 20 s, standing, walking, riding, with a teleport at the end: how far
/// off, how it shakes, whether it is lost and how soon a teleport is noticed. `OW_WORLD`, `OW_COUNT`.
#[test]
#[ignore]
fn rides() {
    let world = load(number("OW_WORLD", 0));
    let count = number("OW_COUNT", 60);
    let (next, all) = (AtomicUsize::new(0), Mutex::new(vec![]));
    std::thread::scope(|s| (0..number("OW_THREADS", 8)).for_each(|_| { s.spawn(|| loop {
        let n = next.fetch_add(1, Ordering::Relaxed);
        if n >= count {
            break;
        }
        // one ride told in full: OW_ONLY
        let told = number("OW_ONLY", usize::MAX) == n;
        if var("OW_ONLY").is_some() && !told {
            continue;
        }
        follow::below_normal();
        let mut r = Rnd::new(n + 500_000 + 10_000 * number("OW_SET", 0));
        let (start, near) = somewhere(&world, &mut r);
        let how = How { circles: 0, path: false, fog: 0.0, ..How::new(&mut r, n, false) };
        let kind = n % 4;
        // standing, walking (5 m a second), riding (18), flying down fast (40)
        let speed = [0.0, 5.0, 18.0, 40.0][kind] * world.region.metre;
        let within = |p: P2| (p.0.clamp(60.0, world.art.w as f64 - 60.0), p.1.clamp(60.0, world.art.h as f64 - 60.0));
        let (mut at, mut way, mut turn) = (within(start), r.f() * 360.0, r.f() * 360.0);
        let t0 = Instant::now();
        let mut track = Track::default();
        track.set(at, t0, t0, place::DRAWN);
        let (mut offs, mut shakes, mut lost, mut last) = (vec![], vec![], 0, None::<P2>);
        // looks where the minimap shows land or coast, and those of them that showed a place
        let mut land = (0usize, 0usize);
        let mut ms = 0.0;
        let mut noticed = None;
        // a search's answer comes 0.2 s after its picture
        let mut search: Option<(usize, Instant, Option<(place::Found, f64)>)> = None;
        let mut cone = None;
        let mut carried: Option<(P2, P2, Instant)> = None;
        for k in 1..=750usize {
            let now = t0 + Duration::from_millis(33 * k as u64);
            way += (r.f() - 0.5) * 8.0;
            turn += (r.f() - 0.5) * 12.0;
            if k == 601 {
                at = within(somewhere(&world, &mut r).0);
                last = None;
            } else if k < 601 {
                let (s, c) = way.to_radians().sin_cos();
                at = within((at.0 + s * speed * 0.033, at.1 - c * speed * 0.033));
            }
            let mm = drawn(&world, at, place::DRAWN, &How { cone: turn.rem_euclid(360.0), ..how.clone() });
            let t = Instant::now();
            if let Some((_, taken, found)) = search.take_if(|s| s.0 == k) {
                let answer = track.searched(found, taken, now);
                if told {
                    println!("  {k}: asked, {answer:?} {found:?}");
                }
            }
            cone = place::camera(&mm, cone);
            let going = track.going(now);
            let p = if going { track.step(&mm, how.ui, cone, &world, now, now) } else { None };
            ms += t.elapsed().as_secs_f64() * 1000.0;
            // what is drawn: the place read, or for a moment the last one carried on (follow.rs, draw.rs)
            if let Some(p) = p {
                carried = Some((p, track.speed, now));
            }
            if !track.shows(true, now) {
                carried = None;
            }
            let p = p.or_else(|| carried.map(|(p, v, t)| {
                let dt = now.saturating_duration_since(t).as_secs_f64().min(0.15);
                (p.0 + v.0 * dt, p.1 + v.1 * dt)
            }));
            if search.is_none() && if going { track.followed(now) && track.asks(now) } else { k % 15 == 0 } {
                track.asked(now);
                search = Some((k + 6, now, track.whole(&mm, how.ui, cone)(&world, &|_| false)));
            }
            if told && k.is_multiple_of(number("OW_EVERY", 10)) {
                println!("  {k}: at {at:.0?} shown {p:.0?} {track:.2?}");
            }
            if k <= 600 && shows(&world, at) >= SHOWS {
                land = (land.0 + 1, land.1 + usize::from(p.is_some()));
            }
            match p {
                _ if k > 600 => if noticed.is_none() && p.is_some_and(|p| apart(p, at) < WRONG) { noticed = Some(k - 600); },
                Some(p) => {
                    let off = (p.0 - at.0, p.1 - at.1);
                    offs.push(off.0.hypot(off.1) / world.region.metre);
                    if let Some(l) = last {
                        shakes.push(apart(off, l) / world.region.metre);
                    }
                    last = Some(off);
                }
                None => { lost += 1; last = None; }
            }
        }
        all.lock().unwrap().push((n, kind, near, offs, shakes, lost, noticed, ms / 750.0, at, land));
    }); }));
    let mut all = all.into_inner().unwrap();
    all.sort_by_key(|a| a.0);
    let at = |v: &mut Vec<f64>, p: f64| { v.sort_by(f64::total_cmp); if v.is_empty() { -1.0 } else { v[((v.len() - 1) as f64 * p) as usize] } };
    println!("{}", world.region.name);
    for (kind, name) in ["standing", "walking", "riding", "40 m a second"].iter().enumerate() {
        for near in [true, false] {
            let mine: Vec<_> = all.iter().filter(|a| a.1 == kind && a.2 == near).collect();
            let (mut offs, mut shakes): (Vec<f64>, Vec<f64>) = (mine.iter().flat_map(|a| a.3.clone()).collect(), mine.iter().flat_map(|a| a.4.clone()).collect());
            let mut worst: Vec<f64> = mine.iter().map(|a| a.3.iter().copied().fold(0.0, f64::max)).collect();
            let looks: usize = mine.len() * 600;
            println!("  {name:<14} {} ({} rides): off by {:.2} m usually, {:.2} m for 1 of 100; worst of a ride {:.2} m usually, {:.1} m at most; shakes {:.3} m usually, {:.3} m for 1 of 100; not shown {:.2}% of looks; more than 4 m off {:.2}%; after a teleport found within 5 s {} of {}", if near { "near pins" } else { "anywhere " }, mine.len(),
                at(&mut offs, 0.5), at(&mut offs, 0.99), at(&mut worst, 0.5), at(&mut worst, 1.0), at(&mut shakes, 0.5), at(&mut shakes, 0.99), 100.0 * mine.iter().map(|a| a.5).sum::<usize>() as f64 / looks.max(1) as f64, 100.0 * offs.iter().filter(|o| **o > 4.0).count() as f64 / looks.max(1) as f64, mine.iter().filter(|a| a.6.is_some()).count(), mine.len());
        }
    }
    let (shown, wrong): (usize, usize) = all.iter().fold((0, 0), |s, a| (s.0 + a.3.len(), s.1 + a.3.iter().filter(|o| **o > 4.0).count()));
    println!("  of {} looks while going {} showed a place, {} of them more than 4 m off; teleports noticed within 5 s: {} of {}", all.len() * 600, shown, wrong, all.iter().filter(|a| a.6.is_some()).count(), all.len());
    let land = all.iter().fold((0, 0), |s, a| (s.0 + a.9.0, s.1 + a.9.1));
    println!("  where the minimap shows land or coast: a place shown in {} of {} looks ({:.1}%)", land.1, land.0, 100.0 * land.1 as f64 / land.0.max(1) as f64);
    println!("  {:.2} ms a look (cone, colours, place)", all.iter().map(|a| a.7).sum::<f64>() / all.len() as f64);
    for a in all.iter().filter(|a| a.3.iter().any(|o| *o > 4.0)) {
        println!("  drifted: ride {} ({}) by {:.1} m, ends at {:?}", a.0, a.1, a.3.iter().copied().fold(0.0, f64::max), a.8);
    }
}

/// Real minimap pictures (`OW_PICTURES`: square ones, or the top of the game at 1920 wide; `OW_STEP`) looked for on every
/// world. Look at where they say; keep none of them.
#[test]
#[ignore]
fn pictures() {
    let worlds: Vec<World> = (0..3).map(load).collect();
    let mut files: Vec<PathBuf> = std::fs::read_dir(var("OW_PICTURES").expect("OW_PICTURES")).unwrap().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "jpg" || e == "png")).collect();
    files.sort();
    for file in files.iter().step_by(number("OW_STEP", 1)) {
        let Ok(p) = image::open(file) else { continue };
        let p = p.to_rgb8();
        let p = match (p.width(), p.height()) {
            (1920, 242..) => image::imageops::crop_imm(&p, 75, 32, 210, 210).to_image(),
            (w, h) if w == h => p,
            _ => continue,
        };
        let mm = Mat { w: p.width() as usize, h: p.height() as usize, c: 3, data: p.pixels().flat_map(|q| [q[2], q[1], q[0]]).collect() };
        let ui = mm.w as f64 / 210.0;
        let cone = place::camera(&mm, None);
        print!("{} looks {}", file.file_stem().unwrap().to_string_lossy(), cone.map_or("-".into(), |c| format!("{c:.0}")));
        for w in &worlds {
            let t = Instant::now();
            match track::find(&mm, ui, cone, w, &Tone::default()) {
                Some((f, zoom)) => print!(" | {} {} ({:.1},{:.1}) x{zoom} off {:.2} next {:.2} {} ms", w.region.name, if f.sure() { "FOUND" } else { "-" }, f.at.0, f.at.1, f.off, f.next, t.elapsed().as_millis()),
                None => print!(" | {} nothing", w.region.name),
            }
        }
        println!();
    }
}

/// The cone held still while the player rides: how much the way read shakes. `OW_WORLD`, `OW_COUNT`.
#[test]
#[ignore]
fn cone_shake() {
    use alogs_sanctum::engine::heading::AngleFilter;
    let world = load(number("OW_WORLD", 0));
    let way = |a: f64, b: f64| (a - b + 540.0).rem_euclid(360.0) - 180.0;
    let mut sums: [Vec<f64>; 4] = Default::default();
    let mut steps: [Vec<f64>; 4] = Default::default();
    let mut none = [0usize; 2];
    let mut jumps = [0usize; 2];
    for n in 0..number("OW_COUNT", 24) {
        let mut r = Rnd::new(n + 900_000);
        let (start, _) = somewhere(&world, &mut r);
        let how = How { circles: 0, path: false, fog: 0.0, cone: 0.0, ..How::new(&mut r, n, false) };
        let speed = 8.0 * world.region.metre;
        let (mut at, mut dir) = (start, r.f() * 360.0);
        let t0 = Instant::now();
        let mut f = [AngleFilter::default(), AngleFilter::default()];
        let mut begun = [false; 2];
        let mut seen = None;
        let mut last = [None::<f64>; 4];
        for k in 1..=240u64 {
            let now = t0 + Duration::from_millis(33 * k);
            dir += (r.f() - 0.5) * 8.0;
            let (s, c) = dir.to_radians().sin_cos();
            at = ((at.0 + s * speed * 0.033).clamp(60.0, world.art.w as f64 - 60.0), (at.1 - c * speed * 0.033).clamp(60.0, world.art.h as f64 - 60.0));
            let mm = drawn(&world, at, place::DRAWN, &how);
            let old = Some(alogs_sanctum::vision::from_view_cone(&mm, how.ui)).filter(|o| o.1 >= 0.2).and_then(|o| o.0);
            seen = place::camera(&mm, seen);
            for (i, raw) in [old, seen].into_iter().enumerate() {
                let Some(raw) = raw else { none[i] += 1; continue };
                jumps[i] += usize::from(way(raw, 0.0).abs() > 10.0);
                let smooth = if begun[i] { f[i].next(raw, now) } else { f[i].reset(raw, now) };
                begun[i] = true;
                for (j, v) in [(i * 2, raw), (i * 2 + 1, smooth)] {
                    sums[j].push(way(v, 0.0).abs());
                    if let Some(l) = last[j] { steps[j].push(way(v, l).abs()); }
                    last[j] = Some(v);
                }
            }
        }
    }
    println!("{}: not read {none:?} (old, new), more than 10 degrees off {jumps:?}", world.region.name);
    for (j, name) in ["old as read", "old smoothed", "new as read", "new smoothed"].iter().enumerate() {
        let q = |v: &mut Vec<f64>, p: f64| { v.sort_by(f64::total_cmp); v[((v.len() - 1) as f64 * p) as usize] };
        println!("  {name:<13} off {:.2} usually, {:.2} for 1 of 20, {:.2} at most; a step of {:.2} usually, {:.2} for 1 of 20", q(&mut sums[j], 0.5), q(&mut sums[j], 0.95), q(&mut sums[j], 1.0), q(&mut steps[j], 0.5), q(&mut steps[j], 0.95));
    }
}
/// How much of each world shows nothing to go by, and how even its sea is: by hand.
#[test]
#[ignore]
fn nothing_to_see() {
    for which in 0..3 {
        let world = load(which);
        let (w, h) = (world.art.w, world.art.h);
        let (mut all, mut none, mut little) = (0, 0, 0);
        let mut flat = vec![];
        for y in (40..h - 40).step_by(24) {
            for x in (40..w - 40).step_by(24) {
                let s = shows(&world, (x as f64, y as f64));
                all += 1;
                none += usize::from(s < 0.3);
                little += usize::from((0.3..SHOWS).contains(&s));
                if s < 0.3 && flat.len() < 4000 {
                    flat.push(s);
                }
            }
        }
        flat.sort_by(f64::total_cmp);
        println!("{}: {w} x {h}; of {all} places {:.1}% show nothing (under 0.3), {:.1}% hardly anything (0.3 to {SHOWS}); the nothing ones: {:.3} usually, {:.3} at most", world.region.name, 100.0 * none as f64 / all as f64, 100.0 * little as f64 / all as f64, flat.get(flat.len() / 2).copied().unwrap_or(0.0), flat.last().copied().unwrap_or(0.0));
    }
}

/// What a whole search says of minimaps of this world (`OW_WORLD`) and, every third one, of another world, which it must
/// never find: a line each to `OW_CSV`, for choosing when a search is sure. `OW_COUNT`, `OW_SET`.
#[test]
#[ignore]
fn margins() {
    let worlds: Vec<World> = (0..3).map(load).collect();
    let which = number("OW_WORLD", 0);
    let (count, set) = (number("OW_COUNT", 1500), number("OW_SET", 0));
    let (next, all) = (AtomicUsize::new(0), Mutex::new(vec![]));
    std::thread::scope(|s| (0..number("OW_THREADS", 6)).for_each(|_| { s.spawn(|| loop {
        let n = next.fetch_add(1, Ordering::Relaxed);
        if n >= count {
            break;
        }
        follow::below_normal();
        let mut r = Rnd::new(n + 100_000 * set + 7_000_000);
        let from = if n % 7 >= 5 && number("OW_HARD", 0) == 0 { (which + 1 + n % 2) % 3 } else { which };
        let source = &worlds[from];
        let (mut at, _) = somewhere(source, &mut r);
        // land, mostly: the sea says nothing either way
        for _ in 0..20 {
            if shows(source, at) >= SHOWS { break; }
            at = somewhere(source, &mut r).0;
        }
        let mut how = How::new(&mut r, n, false);
        if number("OW_HARD", 0) > 0 {
            // always something over it
            how.fog = 0.3 + 0.4 * r.f();
            how.circles = (r.f() * 3.0) as usize;
        }
        let mm = drawn(source, at, place::DRAWN, &how);
        let t = Instant::now();
        let cone = place::camera(&mm, None);
        let f = track::find(&mm, how.ui, cone, &worlds[which], &Tone::default()).map(|f| f.0);
        let ms = t.elapsed().as_millis();
        let truth = place::Look::new(&mm, how.ui, place::DRAWN, cone, &Tone::default()).around(&source.art, at, 2);
        // once more 0.6 s later, a little way on
        let (way, gone) = (r.f() * std::f64::consts::TAU, 10.0 + 25.0 * r.f());
        let at2 = (at.0 + way.cos() * gone, at.1 + way.sin() * gone);
        let mm2 = drawn(source, at2, place::DRAWN, &How { cone: how.cone + 40.0, seed: how.seed + 777_777, ..how.clone() });
        let g = if number("OW_HARD", 0) > 0 { None } else { track::find(&mm2, how.ui, place::camera(&mm2, None), &worlds[which], &Tone::default()).map(|f| f.0) };
        let second = format!("{:.3},{:.3},{:.3},{:.1},{:.1}", g.map_or(99.0, |f| f.off), g.map_or(99.0, |f| f.next), g.map_or(0.0, |f| f.held), g.map_or(9999.0, |f| apart(f.at, at2)), g.zip(f).map_or(9999.0, |(g, f)| apart(g.at, f.at)));
        let line = format!("{n},{},{:.2},{:.3},{:.3},{:.3},{:.1},{:.3},{:.3},{},{},{},{:.2},{:.2},{ms},{second}\n", u8::from(from == which), shows(source, at),
            f.map_or(99.0, |f| f.off), f.map_or(99.0, |f| f.next), f.map_or(0.0, |f| f.held), f.map_or(9999.0, |f| apart(f.at, at)), truth.off, truth.held, how.icons, how.circles, u8::from(how.path), how.fog, how.ui);
        all.lock().unwrap().push(line);
    }); }));
    std::fs::write(var("OW_CSV").expect("OW_CSV"), all.into_inner().unwrap().concat()).unwrap();
}

/// Caves, interiors and floors (World::floors): minimaps drawn on each floor's own map, and on the world's map around each
/// floor's outline, searched on every map the follower may try (the floor, the world, the other floors). Wrong: sure on
/// the right map but more than WRONG off, or sure on any other map at all. `OW_WORLD`, `OW_COUNT` a floor, `OW_SET`.
#[test]
#[ignore]
fn floors() {
    let top = load(number("OW_WORLD", 0));
    let count = number("OW_COUNT", 300);
    let top = std::sync::Arc::new(top);
    let maps: Vec<std::sync::Arc<World>> = std::iter::once(top.clone()).chain(top.floors.iter().cloned()).collect();
    println!("{} and {} floors", top.region.name, top.floors.len());
    // inside the floor's own ground: not its dark surround
    let ground = |w: &World, at: P2| { let i = (at.1 as usize * w.art.w + at.0 as usize) * 3; w.art.data[i..i + 3].iter().map(|v| i32::from(*v)).sum::<i32>() > 3 * 40 };
    for (k, map) in maps.iter().enumerate() {
        // the world itself: only around the floors' outlines, where they could be mixed up
        if k == 0 && top.floors.is_empty() {
            continue;
        }
        let (next, all) = (AtomicUsize::new(0), Mutex::new(vec![]));
        std::thread::scope(|s| (0..number("OW_THREADS", 8)).for_each(|_| { s.spawn(|| loop {
            let n = next.fetch_add(1, Ordering::Relaxed);
            if n >= count {
                break;
            }
            follow::below_normal();
            let mut r = Rnd::new(n + 1000 * k + 100_000 * number("OW_SET", 0));
            let at = loop {
                let p = (r.f() * map.art.w as f64, r.f() * map.art.h as f64);
                let fits = if k == 0 { top.floors.iter().any(|f| f.near_outline(p, 250.0)) } else { ground(map, p) };
                if fits {
                    break p;
                }
            };
            let how = How::new(&mut r, n, false);
            let mm = drawn(map, at, place::DRAWN, &how);
            let cone = place::camera(&mm, None);
            let mut right = 0u8;
            let mut wrong: Vec<String> = vec![];
            // sure on another floor at the very same spot in the game (floors one above the other): not wrong about
            // where, only about which floor; whether the right floor fits better
            let (mut same, mut mine, mut best_other) = (0u8, None::<f64>, f64::MAX);
            let truth = map.region.to_game(at);
            for (j, other) in maps.iter().enumerate() {
                let Some((f, _)) = track::find(&mm, how.ui, cone, other, &Tone::default()) else { continue };
                if !f.sure() {
                    continue;
                }
                let there = other.region.to_game(f.at);
                if j == k && apart(f.at, at) < WRONG {
                    (right, mine) = (1, Some(f.off));
                } else if j != k && apart(there, truth) * map.region.metre < WRONG {
                    same = 1;
                    best_other = best_other.min(f.off);
                } else {
                    wrong.push(format!("{} at {:.0?} off {:.2} next {:.2}", other.region.name, f.at, f.off, f.next));
                }
            }
            let picked = same == 0 || mine.is_some_and(|m| m < best_other);
            all.lock().unwrap().push((shows(map, at), right, wrong, at, same, picked));
        }); }));
        let all = all.into_inner().unwrap();
        let tell = |name: &str, which: &dyn Fn(f64) -> bool| {
            let v: Vec<_> = all.iter().filter(|o| which(o.0)).collect();
            let right = v.iter().filter(|o| o.1 == 1 && o.2.is_empty()).count();
            let wrong = v.iter().filter(|o| !o.2.is_empty()).count();
            let (same, picked) = (v.iter().filter(|o| o.4 == 1).count(), v.iter().filter(|o| o.4 == 1 && o.5).count());
            println!("  {:<42} {name:<12} {:4} places: right {:5.1}%, WRONG {wrong}; another floor fits the same spot {same}, the right one fits better in {picked}", map.region.name, v.len(), 100.0 * right as f64 / v.len().max(1) as f64);
        };
        tell("all", &|_| true);
        tell("shows land", &|s| s >= SHOWS);
        for o in all.iter().filter(|o| !o.2.is_empty()) {
            println!("    WRONG at {:.0?}: {}", o.3, o.2.join("; "));
        }
    }
}

/// What a search of a whole map costs after a load-in, one at a time as the follower does: the right world alone, its
/// caves and floors, and the other worlds (where nothing may be sure). `OW_COUNT` places a world.
#[test]
#[ignore]
fn searches() {
    let worlds: Vec<World> = (0..3).map(load).collect();
    let count = number("OW_COUNT", 40);
    for (wi, w) in worlds.iter().enumerate() {
        let (mut top, mut floors, mut others) = (vec![], vec![], vec![]);
        let (mut found, mut wrong) = (0, 0);
        for n in 0..count {
            let mut r = Rnd::new(n + 900_000);
            let (at, _) = somewhere(w, &mut r);
            let how = How::new(&mut r, n, false);
            let mm = drawn(w, at, place::DRAWN, &how);
            let cone = place::camera(&mm, None);
            let t = Instant::now();
            let f = track::find(&mm, how.ui, cone, w, &Tone::default());
            top.push(t.elapsed().as_secs_f64());
            found += usize::from(f.is_some_and(|f| f.0.sure() && apart(f.0.at, at) < WRONG));
            let t = Instant::now();
            for fl in &w.floors {
                let _ = track::find(&mm, how.ui, cone, fl, &Tone::default());
            }
            floors.push(t.elapsed().as_secs_f64());
            for (vi, v) in worlds.iter().enumerate().filter(|(vi, _)| *vi != wi) {
                let t = Instant::now();
                let g = track::find(&mm, how.ui, cone, v, &Tone::default());
                others.push((vi, t.elapsed().as_secs_f64()));
                wrong += usize::from(g.is_some_and(|g| g.0.sure()));
            }
        }
        let med = |v: &mut Vec<f64>| { v.sort_by(f64::total_cmp); (v[v.len() / 2] * 1000.0, v[v.len() * 9 / 10] * 1000.0) };
        let (t50, t90) = med(&mut top);
        let (f50, f90) = med(&mut floors);
        println!("{}: alone {t50:.0} ms (90%: {t90:.0}), right {found} of {count}; its {} floors {f50:.0} ms (90%: {f90:.0})", w.region.name, w.floors.len());
        for vi in (0..3).filter(|v| *v != wi) {
            let mut o: Vec<f64> = others.iter().filter(|x| x.0 == vi).map(|x| x.1).collect();
            let (o50, o90) = med(&mut o);
            println!("  searched in {}: {o50:.0} ms (90%: {o90:.0})", worlds[vi].region.name);
        }
        println!("  sure on another world: {wrong}");
    }
}

/// Players who just turned up: within 25 art pixels of a place to teleport to, and (the second half) anywhere else. The
/// minimap comes in from the picture behind it: how much of it is there. How often arrive.rs places them right, wrong
/// (every place said for one who is elsewhere is wrong) and what it costs. `OW_COUNT` of each a world.
#[test]
#[ignore]
fn arrivals() {
    let count = number("OW_COUNT", 150);
    for which in (0..3).filter(|w| var("OW_WORLD").is_none_or(|o| o == w.to_string())) {
        let w = load(which);
        let spots = crate::arrive::Arrivals::default().spots(&w);
        for there in [1.0, 0.85, 0.7, 0.5] {
            let (next, all) = (AtomicUsize::new(0), Mutex::new(vec![]));
            std::thread::scope(|s| (0..number("OW_THREADS", 3)).for_each(|_| { s.spawn(|| loop {
                let n = next.fetch_add(1, Ordering::Relaxed);
                if n >= count * 2 {
                    break;
                }
                let mut r = Rnd::new(n + 4_000_000);
                let at_one = n < count;
                let at = if at_one {
                    let (p, way, far) = (spots[(r.f() * spots.len() as f64) as usize], r.f() * std::f64::consts::TAU, 25.0 * r.f());
                    (p.0 + way.cos() * far, p.1 + way.sin() * far)
                } else {
                    loop {
                        let (p, _) = somewhere(&w, &mut r);
                        if spots.iter().all(|q| apart(*q, p) > 60.0) {
                            break p;
                        }
                    }
                };
                let how = How::new(&mut r, n, false);
                let zoom = w.region.zooms(at).nth(if n % 5 == 0 { 1 } else { 0 }).unwrap_or(place::DRAWN);
                let mut mm = drawn(&w, at, zoom, &how);
                let side = mm.w;
                let (a, b, bright) = (r.f() * 0.02, r.f() * 0.02, 60.0 + 120.0 * r.f());
                for (i, v) in mm.data.iter_mut().enumerate() {
                    let (x, y) = ((i / 3 % side) as f64, (i / 3 / side) as f64);
                    let behind = bright + 30.0 * (x * a).sin() + 30.0 * (y * b).cos();
                    *v = (f64::from(*v) * there + behind * (1.0 - there)) as u8;
                }
                let cone = place::camera(&mm, None);
                let t = Instant::now();
                // (`OW_AIMED`: the place they are at was clicked; for one elsewhere, any)
                let aimed = (number("OW_AIMED", 0) > 0).then(|| if at_one { *spots.iter().min_by(|a, b| apart(**a, at).total_cmp(&apart(**b, at))).unwrap() } else { spots[(r.f() * spots.len() as f64) as usize] });
                let got = Track::default().arrived(&mm, how.ui, cone, &w, &spots, aimed);
                let ms = t.elapsed().as_secs_f64() * 1000.0;
                all.lock().unwrap().push((at_one, got.map(|g| apart(g.0.at, at)), ms, got.map(|g| (g.0.off, g.0.held)), shows(&w, at)));
            }); }));
            let all = all.into_inner().unwrap();
            let mut ms: Vec<f64> = all.iter().map(|a| a.2).collect();
            ms.sort_by(f64::total_cmp);
            let of = |one: bool, f: &dyn Fn(f64) -> bool| all.iter().filter(|a| a.0 == one && a.1.is_some_and(f)).count();
            println!("{:<18} {:3} spots, minimap {:3.0}% there: right {:3} of {count}, WRONG {}; elsewhere WRONG {} of {count}; {:.1} ms (90%: {:.1})", w.region.name, spots.len(), there * 100.0,
                of(true, &|d| d < WRONG), of(true, &|d| d >= WRONG), of(false, &|d| d >= WRONG), ms[ms.len() / 2], ms[ms.len() * 9 / 10]);
            for a in all.iter().filter(|a| a.1.is_some_and(|d| d >= WRONG)) {
                println!("   wrong by {:.0} px: off and held {:.2?}, the land shows {:.1}", a.1.unwrap(), a.3.unwrap(), a.4);
            }
        }
    }
}
