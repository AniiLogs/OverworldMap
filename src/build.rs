//! "Build maps" in the settings: every world's map fetched from the site and made ready at once, when the player says so,
//! with all of the PC that can safely be had, above everything else on it, and then done with. One of the processor's
//! threads stays free, so that the PC still answers, and no more maps are made ready side by side than half the free
//! memory holds.
use crate::follow::Shared;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// Built since the full map's watch last looked (fullmap.rs `Maps`): it loads the maps again.
pub static BUILT: AtomicBool = AtomicBool::new(false);

/// A build is under way: what it shares with the quiet work in the background is done at its pace (`pace`).
static UNDER_WAY: AtomicBool = AtomicBool::new(false);

/// This thread's place among the PC's: above the others while the maps are built, else below the game.
pub fn pace() {
    if !UNDER_WAY.load(Ordering::Relaxed) {
        return crate::follow::below_normal();
    }
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_ABOVE_NORMAL};
        SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_ABOVE_NORMAL);
    }
}

/// How many threads one piece of work is shared out to: all but one while the maps are built.
pub fn threads() -> usize {
    let all = std::thread::available_parallelism().map_or(2, |n| n.get());
    if UNDER_WAY.load(Ordering::Relaxed) { all.saturating_sub(1).max(1) } else { all.saturating_sub(2).clamp(1, 8) }
}

/// Every world's map is here with all that is made from it: the button builds them anew then.
pub fn built(data: &Path) -> bool {
    crate::world::REGIONS.iter().all(|r| ["version.txt", "pins.json", "art.bgr", "arts.bin", "keys.bin"].iter().all(|f| data.join("maps").join(r.id).join(f).is_file()))
}

struct Told {
    running: bool,
    text: String,
    failed: bool,
}

/// Whether they were all built when the one under way began.
static AGAIN: AtomicBool = AtomicBool::new(false);
static TOLD: Mutex<Option<Told>> = Mutex::new(None);

fn tell(running: bool, failed: bool, text: String) {
    *TOLD.lock().unwrap() = Some(Told { running, failed, text });
}

/// For the page: whether the maps are built already, how far it is, and how it went.
pub fn told(data: &Path) -> Value {
    let told = TOLD.lock().unwrap();
    let (running, failed, text) = told.as_ref().map_or((false, false, ""), |t| (t.running, t.failed, t.text.as_str()));
    json!({ "built": if running { AGAIN.load(Ordering::Relaxed) } else { built(data) }, "running": running, "failed": failed, "text": text })
}

/// What one map takes at most while it is made ready, in MB (Breezy Plains' art, its grey and enhanced copies; all
/// fifteen together were seen to take 850 with eight at a time, 23 Dec 2026).
const EACH_MB: u64 = 300;

/// How many maps are made ready side by side, with so many processor threads and so much memory free.
fn side_by_side(threads: usize, free_mb: u64) -> usize {
    threads.saturating_sub(1).min((free_mb / 2 / EACH_MB) as usize).max(1)
}

fn free_mb() -> u64 {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
        let mut m: MEMORYSTATUSEX = std::mem::zeroed();
        m.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
        if GlobalMemoryStatusEx(&mut m) != 0 {
            return m.ullAvailPhys >> 20;
        }
    }
    0
}

/// Begins, unless it is under way.
pub fn start(sh: &Arc<Shared>, data: PathBuf) {
    if TOLD.lock().unwrap().as_ref().is_some_and(|t| t.running) {
        return;
    }
    AGAIN.store(built(&data), Ordering::Relaxed);
    tell(true, false, "Starting".into());
    let sh = sh.clone();
    std::thread::spawn(move || {
        UNDER_WAY.store(true, Ordering::Relaxed);
        pace();
        let t = Instant::now();
        let (threads, free) = (std::thread::available_parallelism().map_or(2, |n| n.get()), free_mb());
        let most = side_by_side(threads, free);
        crate::proof::line(&format!("maps built anew from the settings: {most} side by side ({threads} threads, {free} MB free)"));
        let got = std::panic::catch_unwind(|| crate::world::build(&data, most, &|s| tell(true, false, s)));
        UNDER_WAY.store(false, Ordering::Relaxed);
        let Ok((maps, lacks)) = got else {
            crate::proof::line("the maps could not be built: it stopped");
            return tell(false, true, "Something went wrong. Your maps still work, and you can try again.".into());
        };
        crate::proof::line(&format!("maps built: {maps} in {:.1} s{}", t.elapsed().as_secs_f64(), if lacks.is_empty() { String::new() } else { format!("; not had: {}", lacks.join("; ")) }));
        // the one the player is on now, and the full map's
        let here = sh.world.lock().unwrap().as_ref().map(|w| w.region.id);
        if let Some(w) = crate::world::REGIONS.iter().find(|r| Some(r.id) == here).and_then(|r| crate::world::kept(&data, r)) {
            *sh.renewed.lock().unwrap() = Some(w);
        }
        BUILT.store(true, Ordering::Relaxed);
        if lacks.is_empty() {
            tell(false, false, format!("Done: {maps} maps are up to date and ready ({:.0} seconds).", t.elapsed().as_secs_f64().max(1.0)));
        } else {
            tell(false, true, format!("Some maps couldn't be downloaded: {}. Any you already had still work. Check your internet connection and try again.", lacks.iter().filter_map(|l| l.split(':').next()).collect::<Vec<_>>().join(", ")));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pc_keeps_room() {
        assert_eq!(side_by_side(16, 32_000), 15);
        assert_eq!(side_by_side(8, 16_000), 7, "one thread is left free");
        assert_eq!(side_by_side(16, 3_000), 5, "half the free memory at most");
        assert_eq!(side_by_side(2, 500), 1);
        assert_eq!(side_by_side(16, 0), 1, "not known: one at a time");
    }

    /// By hand (`OW_DATA`, a folder that may be empty): every map built, how long it takes and the memory it holds.
    #[test]
    #[ignore]
    fn what_building_costs() {
        let data = PathBuf::from(std::env::var("OW_DATA").unwrap());
        let (t, before) = (Instant::now(), crate::cost::process());
        let most = side_by_side(std::thread::available_parallelism().unwrap().get(), free_mb());
        UNDER_WAY.store(true, Ordering::Relaxed);
        assert!(!built(&data) || std::env::var("OW_AGAIN").is_ok());
        let least = Arc::new(Mutex::new(free_mb()));
        let watch = least.clone();
        std::thread::spawn(move || loop {
            let now = free_mb();
            let mut l = watch.lock().unwrap();
            *l = now.min(*l);
            drop(l);
            std::thread::sleep(std::time::Duration::from_millis(100));
        });
        let free = free_mb();
        let (maps, lacks) = crate::world::build(&data, most, &|_| {});
        println!("BUILT {maps} maps in {:.1} s, {most} side by side, {:?} of the processor; lacking {lacks:?}", t.elapsed().as_secs_f64(), crate::cost::process().0 - before.0);
        println!("  free memory {free} MB, {} MB at the least", least.lock().unwrap());
        assert!(built(&data) && lacks.is_empty());
        for r in &crate::world::REGIONS {
            let t = Instant::now();
            let w = crate::world::kept(&data, r).unwrap();
            println!("  {}: {} pins, {} floors, loaded in {} ms", r.name, w.pins.len(), w.floors.len(), t.elapsed().as_millis());
        }
    }
}
