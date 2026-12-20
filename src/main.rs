//! Overworld Map: a live map of Aniimo's open world over the game, an aLogs plug-in (github.com/AniiLogs/aLogs,
//! docs/plugin-makers.md). It only looks: the minimap from aLogs' shared picture of the game, and the game's own log for
//! which world you are in. aLogs starts it with the game and says when to quit.
//!
//! By hand: `overworld-map --data <folder>`; `--try <seconds>` follows without drawing and prints what it reads.

mod draw;
mod follow;
mod place;
mod settings;
mod world;

use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

fn main() {
    let (parent, data, try_for) = args();
    let hosted = data.join("hosted");
    let _ = std::fs::create_dir_all(&hosted);
    // the shared readers' own lines go to this plug-in's folder, not Sanctum Helper's (before any thread starts)
    unsafe { std::env::set_var("SANCTUM_DIR", &data) };
    let assets = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join("assets"))).filter(|d| d.is_dir())
        .unwrap_or_else(|| PathBuf::from("assets"));

    let mut file = settings::File::open(&data);
    let settings = Arc::new(Mutex::new(file.now.clone()));
    let shared = Arc::new(follow::Shared::default());
    let drawn = Arc::new(Mutex::new(draw::Drawn::default()));
    let follower = {
        let (sh, data) = (shared.clone(), data.clone());
        std::thread::spawn(move || follow::run(sh, data, assets))
    };
    let drawer = try_for.is_none().then(|| {
        let (sh, s, d) = (shared.clone(), settings.clone(), drawn.clone());
        std::thread::spawn(move || draw::run(sh, s, d))
    });

    let begun = Instant::now();
    let mut said = Instant::now() - Duration::from_secs(1);
    loop {
        if parent.is_some_and(|p| !process_alive(p)) || try_for.is_some_and(|t| begun.elapsed() > t) || follower.is_finished() {
            break;
        }
        if commands(&hosted).iter().any(|c| c["command"] == "quit") {
            break;
        }
        if file.reload() {
            *settings.lock().unwrap() = file.now.clone();
        }
        if said.elapsed() >= Duration::from_secs(1) {
            said = Instant::now();
            let status = status(&shared, &drawn.lock().unwrap(), &file.now);
            if try_for.is_some() {
                println!("{status}");
            }
            let _ = write_whole(&hosted.join("status.json"), status.to_string().as_bytes());
        }
        std::thread::sleep(Duration::from_millis(150));
    }
    shared.quit.store(true, Ordering::Relaxed);
    if let Some(d) = drawer {
        let _ = d.join();
    }
    let _ = std::fs::remove_file(hosted.join("status.json"));
}

fn status(sh: &follow::Shared, d: &draw::Drawn, s: &settings::Settings) -> Value {
    let r = sh.report.lock().unwrap().clone();
    json!({
        "time": SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64),
        "state": if r.capture || !r.game { r.state } else { "no_capture" },
        "region": r.region,
        "loading": r.loading, "error": r.error,
        "score": (r.score * 100.0).round() / 100.0,
        "looks": r.looks, "places": r.places, "look_ms": r.look_ms, "place_ms": r.place_ms,
        "shown": d.shown, "fps": d.fps, "frame_ms": d.ms, "on": s.show,
    })
}

fn args() -> (Option<u32>, PathBuf, Option<Duration>) {
    let mut parent = None;
    let mut try_for = None;
    let mut data = std::env::var_os("ALOGS_PLUGIN_DATA").map(PathBuf::from);
    let mut it = std::env::args().skip(1);
    while let Some(a) = it.next() {
        match a.as_str() {
            "--parent" => parent = it.next().and_then(|p| p.parse().ok()),
            "--data" => data = it.next().map(PathBuf::from),
            "--try" => try_for = it.next().and_then(|p| p.parse().ok()).map(Duration::from_secs),
            _ => {}
        }
    }
    (parent, data.unwrap_or_else(|| PathBuf::from("data")), try_for)
}

/// Each `cmd-*.json` aLogs left, read and deleted, oldest first.
fn commands(hosted: &Path) -> Vec<Value> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(hosted).into_iter().flatten().flatten().map(|e| e.path())
        .filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("cmd-") && n.ends_with(".json"))).collect();
    files.sort();
    files.iter().filter_map(|p| {
        let c = std::fs::read_to_string(p).ok().and_then(|t| serde_json::from_str(&t).ok());
        let _ = std::fs::remove_file(p);
        c
    }).collect()
}

/// Written whole: to a .tmp, then renamed over it.
fn write_whole(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)
}

#[cfg(windows)]
fn process_alive(pid: u32) -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, WAIT_TIMEOUT};
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject};
    unsafe {
        let h = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
        if h.is_null() {
            return false;
        }
        let alive = WaitForSingleObject(h, 0) == WAIT_TIMEOUT;
        CloseHandle(h);
        alive
    }
}

#[cfg(not(windows))]
fn process_alive(_: u32) -> bool {
    true
}
