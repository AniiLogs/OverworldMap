//! How far one picture lies from another, told by the phases of the two (phase correlation): what the full map is followed by.
//! The same numbers as the pinned crate's `cv2::phase_correlate`, in a good deal less time: a look at the map asks it of some two
//! hundred small windows, and what a look costs is taken from the game.
//!
//! What makes the difference: the two pictures, both of real numbers, go through one transform of complex ones, the one as its real
//! part and the other as its imaginary part; the way back is made for half of the spectrum, as the other half mirrors it, two rows at
//! a time; and the columns are transformed as rows of the picture turned on its side, one after the other in memory.

use std::sync::{Arc, LazyLock, Mutex};

use alogs_sanctum::cv::MatF;
use rustfft::num_complex::Complex;
use rustfft::{Fft, FftPlanner};

type C = Complex<f64>;

/// The transforms set up so far: one is set up once and kept.
static PLANS: LazyLock<Mutex<FftPlanner<f64>>> = LazyLock::new(|| Mutex::new(FftPlanner::new()));

/// The memory one of them works in, kept for the next: a look's thread is a new one each time, and the pages of the six megabytes that
/// a whole picture takes, given back and asked for anew, were a good part of the work. As many as were ever at work at once.
#[derive(Default)]
struct Room {
    free: Vec<C>,
    both: Vec<C>,
    side: Vec<C>,
    phase: Vec<C>,
    row: Vec<C>,
    shift: Vec<f64>,
}

static ROOMS: Mutex<Vec<Room>> = Mutex::new(vec![]);

/// The first `n` of it, whatever is in them.
fn first<T: Clone + Default>(of: &mut Vec<T>, n: usize) -> &mut [T] {
    if of.len() < n {
        of.resize(n, T::default());
    }
    &mut of[..n]
}

/// `from`, `w` across, on its side: what was a column is a row.
fn turned(from: &[C], w: usize, h: usize, to: &mut [C]) {
    // (in squares, so that neither side jumps all over the memory)
    const SIDE: usize = 16;
    for y0 in (0..h).step_by(SIDE) {
        for x0 in (0..w).step_by(SIDE) {
            for y in y0..(y0 + SIDE).min(h) {
                for x in x0..(x0 + SIDE).min(w) {
                    to[x * h + y] = from[y * w + x];
                }
            }
        }
    }
}

/// How far `a` has to be moved to lie on `b` (across, down; to a fraction of a pixel), and how clearly: near 1 for one picture moved, near 0
/// for two that have nothing to do with each other. Of two pictures of one size. Not a number, and 0, where one of them is blank.
pub fn moved(a: &MatF, b: &MatF) -> (f64, f64, f64) {
    let (w, h) = (a.w, a.h);
    debug_assert_eq!((w, h), (b.w, b.h));
    // (a blank one has no phases: through one transform with the other it would be given the other's rounding for them)
    let blank = |m: &MatF| m.data.iter().all(|v| *v == 0.0);
    if w == 0 || h == 0 || blank(a) || blank(b) {
        return (f64::NAN, f64::NAN, 0.0);
    }
    let mut room = ROOMS.lock().unwrap_or_else(|e| e.into_inner()).pop().unwrap_or_default();
    let said = moved_in(&mut room, a, b);
    ROOMS.lock().unwrap_or_else(|e| e.into_inner()).push(room);
    said
}

fn moved_in(room: &mut Room, a: &MatF, b: &MatF) -> (f64, f64, f64) {
    let (w, h) = (a.w, a.h);
    let [across, down, across_back, down_back]: [Arc<dyn Fft<f64>>; 4] = {
        let mut p = PLANS.lock().unwrap_or_else(|e| e.into_inner());
        [p.plan_fft_forward(w), p.plan_fft_forward(h), p.plan_fft_inverse(w), p.plan_fft_inverse(h)]
    };
    let free = first(&mut room.free, [&across, &down, &across_back, &down_back].iter().map(|f| f.get_inplace_scratch_len()).max().unwrap_or(0));
    let both = first(&mut room.both, w * h);
    for (to, (a, b)) in both.iter_mut().zip(a.data.iter().zip(&b.data)) {
        *to = C::new(f64::from(*a), f64::from(*b));
    }
    across.process_with_scratch(both, free);
    let side = first(&mut room.side, w * h);
    turned(both, w, h, side);
    down.process_with_scratch(side, free);
    // (on its side from here: a row of `h` for each of the frequencies across, of which the first half is enough)
    let half = w / 2 + 1;
    let phase = first(&mut room.phase, half * h);
    for x in 0..half {
        let (one, other) = (&side[x * h..(x + 1) * h], &side[if x == 0 { 0 } else { w - x } * h..][..h]);
        // the one picture's transform and the other's, each twice as large, told apart by the frequency and its mirror's
        let of = |z: C, m: C| {
            let (fa, fb) = (C::new(z.re + m.re, z.im - m.im), C::new(z.im + m.im, m.re - z.re));
            let p = C::new(fa.re * fb.re + fa.im * fb.im, fa.im * fb.re - fa.re * fb.im);
            let size = p.norm_sqr().sqrt();
            if size > 0.0 { p.unscale(size) } else { C::default() }
        };
        let to = &mut phase[x * h..(x + 1) * h];
        to[0] = of(one[0], other[0]);
        for (to, (z, m)) in to[1..].iter_mut().zip(one[1..].iter().zip(other[1..].iter().rev())) {
            *to = of(*z, *m);
        }
    }
    down_back.process_with_scratch(phase, free);
    // two rows at a time; no shift at all is the middle of the picture
    let (shift, row, whole) = (first(&mut room.shift, w * h), first(&mut room.row, w), 1.0 / (w * h) as f64);
    let cut = w - w / 2;
    for y in (0..h).step_by(2) {
        let two = y + 1 < h;
        for x in 0..half {
            let (g, k) = (phase[x * h + y], if two { phase[x * h + y + 1] } else { C::default() });
            row[x] = C::new(g.re - k.im, g.im + k.re);
            if x > 0 {
                // (the mirrored half; the middle one of an even width is its own mirror)
                row[w - x] = C::new(g.re + k.im, k.re - g.im);
            }
        }
        if w % 2 == 0 && w > 1 {
            let (g, k) = (phase[(half - 1) * h + y], if two { phase[(half - 1) * h + y + 1] } else { C::default() });
            row[half - 1] = C::new(g.re - k.im, g.im + k.re);
        }
        across_back.process_with_scratch(row, free);
        let at = |y: usize| (y + h / 2) % h * w;
        let mut put = |y: usize, of: fn(&C) -> f64| {
            let to = &mut shift[at(y)..][..w];
            let (left, right) = to.split_at_mut(w / 2);
            right.iter_mut().zip(&row[..cut]).for_each(|(to, v)| *to = of(v) * whole);
            left.iter_mut().zip(&row[cut..]).for_each(|(to, v)| *to = of(v) * whole);
        };
        put(y, |v| v.re);
        if two {
            put(y + 1, |v| v.im);
        }
    }
    // the peak, and the middle of the 5 x 5 around it by what they weigh
    let (mut best, mut peak) = (f64::MIN, 0);
    for (y, row) in shift.chunks_exact(w).enumerate() {
        let most = row.iter().copied().fold(f64::MIN, f64::max);
        if most > best {
            (best, peak) = (most, y * w + row.iter().position(|v| *v == most).unwrap_or(0));
        }
    }
    let (px, py) = (peak % w, peak / w);
    let (mut sum, mut sx, mut sy) = (0f64, 0f64, 0f64);
    for y in py.saturating_sub(2)..(py + 3).min(h) {
        for x in px.saturating_sub(2)..(px + 3).min(w) {
            let v = shift[y * w + x];
            (sum, sx, sy) = (sum + v, sx + v * x as f64, sy + v * y as f64);
        }
    }
    ((w / 2) as f64 - sx / sum, (h / 2) as f64 - sy / sum, sum)
}

#[cfg(test)]
mod tests {
    use super::*;
    use alogs_sanctum::cv2;

    /// A picture made up of blobs and noise, a view of it from `at`.
    fn picture(w: usize, h: usize, at: (f64, f64), seed: u64) -> MatF {
        let window = cv2::hanning(w, h);
        let mut m = MatF::new(w, h, 1);
        let mut noise = seed;
        for y in 0..h {
            for x in 0..w {
                let (px, py) = (x as f64 + at.0, y as f64 + at.1);
                noise = noise.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                let v = (px * 0.31).sin() * (py * 0.23).cos() * 60.0 + (px * 0.071 + py * 0.113).sin() * 40.0 + (px * 0.93 - py * 0.71).cos() * 9.0 + ((noise >> 33) % 7) as f64;
                m.data[y * w + x] = (v.round() * f64::from(window.data[y * w + x])) as f32;
            }
        }
        m
    }

    /// The same numbers as the crate's own, whatever the size and however far the two lie apart.
    #[test]
    fn the_same_as_the_crates_phase_correlate() {
        for (w, h) in [(48usize, 48usize), (480, 270), (480, 201), (128, 72), (45, 37), (50, 33), (2, 2), (8, 1)] {
            for (n, by) in [(0.0, 0.0), (1.4, -0.6), (-3.0, 2.0), (0.2, 7.5), (31.0, -17.0)].into_iter().enumerate() {
                let (a, b) = (picture(w, h, (100.0, 40.0), 7), picture(w, h, (100.0 + by.0, 40.0 + by.1), 11 + n as u64));
                let (is, was) = (moved(&a, &b), cv2::phase_correlate(&a, &b, None));
                let alike = |a: f64, b: f64| (a - b).abs() < 1e-6 || a.is_nan() && b.is_nan();
                assert!(alike(is.0, was.0) && alike(is.1, was.1) && alike(is.2, was.2), "{w} x {h}, {by:?}: {is:?}, was {was:?}");
            }
        }
    }

    /// Nothing is told of a blank picture.
    #[test]
    fn a_blank_picture_says_nothing() {
        let (a, blank) = (picture(48, 48, (0.0, 0.0), 3), MatF::new(48, 48, 1));
        for (a, b) in [(&a, &blank), (&blank, &a), (&blank, &blank)] {
            let (is, was) = (moved(a, b), cv2::phase_correlate(a, b, None));
            assert_eq!((is.2, is.0.is_nan(), is.1.is_nan()), (0.0, true, true));
            assert_eq!((was.2, was.0.is_nan(), was.1.is_nan()), (0.0, true, true));
        }
    }

    #[test]
    #[ignore = "by hand: how long it takes beside the crate's own"]
    fn how_long_it_takes() {
        for (w, h) in [(48usize, 48usize), (480, 270), (128, 72)] {
            let (a, b) = (picture(w, h, (100.0, 40.0), 7), picture(w, h, (101.4, 39.4), 11));
            let n = if w < 100 { 4000 } else { 200 };
            let of = |f: &dyn Fn()| {
                let t = std::time::Instant::now();
                for _ in 0..n {
                    f();
                }
                t.elapsed().as_secs_f64() * 1e6 / n as f64
            };
            let (is, was) = (of(&|| { std::hint::black_box(moved(&a, &b)); }), of(&|| { std::hint::black_box(cv2::phase_correlate(&a, &b, None)); }));
            println!("{w} x {h}: {is:.0} us, the crate's own {was:.0} us");
        }
    }
}
