//! What the plug-in leaves for a problem report (aLogs' docs/plugin-makers.md, "Diagnostic mode"): a line of `log.txt`
//! for every decision worth checking later, always; and, only while the player has aLogs' Diagnostic mode on, a few
//! small pictures in `report\` of what it saw when it lost the place or refused one. A report the player sends from
//! aLogs then carries `log.txt`, `log.txt.1`, `settings.json`, `hosted\status.json` and the newest 10 files of
//! `report\`. Nothing of the player's account is written here: places are the game's metres, pictures the minimap
//! alone (no name or UID is on it).
//!
//! The switch: `ALOGS_DIAGNOSTICS` (1 or 0) when the plug-in starts, then `hosted\diagnostics.json` (`{"on": true}`),
//! which aLogs rewrites when the player changes it. Switched off, the pictures kept are deleted.

use alogs_sanctum::cv::Mat;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};

static HOME: OnceLock<PathBuf> = OnceLock::new();
static ON: AtomicBool = AtomicBool::new(false);
/// One writer at a time: lines whole, the log turned over once.
static WRITING: Mutex<()> = Mutex::new(());

/// `log.txt` becomes `log.txt.1` (the one before it goes) once it is this long: 3 MB of lines at most, the newest
/// always there. (Sanctum Helper's readers, which this plug-in shares, write their own lines to the same file and
/// start it over at 2 MB: it never gets that long.)
const FULL: u64 = 1_500_000;
/// The pictures kept in `report\`: the newest, as many as a report carries.
pub const KEPT: usize = 10;
/// One picture of a kind at most this often: a place lost again and again fills nothing.
const APART: Duration = Duration::from_secs(30);

/// Called once, before any thread starts: where to write, and whether Diagnostic mode is on.
pub fn start(data: &Path, version: &str) {
    let _ = HOME.set(data.to_path_buf());
    let on = match std::env::var("ALOGS_DIAGNOSTICS").as_deref() {
        Ok("1") => true,
        Ok(_) => false,
        // an aLogs from before the switch: its file, if it wrote one
        Err(_) => switch(data).unwrap_or(false),
    };
    ON.store(on, Ordering::Relaxed);
    if !on {
        clear(&data.join("report"));
    }
    line(&format!("started: Idyll Helper {version}; Diagnostic mode {}", if on { "on: pictures of what was seen are kept in report\\ for a problem report" } else { "off: no pictures kept" }));
}

pub fn on() -> bool {
    ON.load(Ordering::Relaxed)
}

fn switch(data: &Path) -> Option<bool> {
    let text = std::fs::read(data.join("hosted").join("diagnostics.json")).ok()?;
    serde_json::from_slice::<serde_json::Value>(&text).ok()?["on"].as_bool()
}

/// The switch followed while the plug-in runs: the file read again when aLogs rewrote it.
pub struct Switch {
    seen: Option<SystemTime>,
}

impl Switch {
    pub fn new(data: &Path) -> Switch {
        Switch { seen: Switch::written(data) }
    }

    fn written(data: &Path) -> Option<SystemTime> {
        std::fs::metadata(data.join("hosted").join("diagnostics.json")).and_then(|m| m.modified()).ok()
    }

    pub fn look(&mut self, data: &Path) {
        let written = Switch::written(data);
        if written == self.seen {
            return;
        }
        // half written: read at the next look
        let Some(on) = switch(data) else { return };
        self.seen = written;
        if ON.swap(on, Ordering::Relaxed) != on {
            if !on {
                clear(&data.join("report"));
            }
            line(if on { "Diagnostic mode switched on: pictures of what was seen are kept in report\\" } else { "Diagnostic mode switched off: the pictures kept are deleted" });
        }
    }
}

/// A line of `log.txt`, with the day and the time.
pub fn line(msg: &str) {
    let Some(home) = HOME.get() else { return };
    let _one = WRITING.lock();
    write(home, FULL, &chrono::Local::now().format("%Y-%m-%d %H:%M:%S%.3f").to_string(), msg);
}

fn write(home: &Path, full: u64, stamp: &str, msg: &str) {
    let path = home.join("log.txt");
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > full) {
        let _ = std::fs::rename(&path, home.join("log.txt.1"));
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(f, "{stamp} {msg}");
    }
}

/// While Diagnostic mode is on: a picture (BGR) of what was seen kept in `report\` as `<day>-<time>-<name>.png`, with
/// a line in the log saying which and why. At most one of a `name` every half minute; written on a thread of its own,
/// below the game.
pub fn keep(name: &'static str, why: String, m: &Mat) {
    static LAST: Mutex<Vec<(&'static str, Instant)>> = Mutex::new(Vec::new());
    let Some(home) = HOME.get().filter(|_| on() && m.c == 3 && m.w > 0 && m.h > 0) else { return };
    {
        let mut last = LAST.lock().unwrap();
        let now = Instant::now();
        match last.iter_mut().find(|(n, _)| *n == name) {
            Some((_, t)) if now.duration_since(*t) < APART => return,
            Some((_, t)) => *t = now,
            None => last.push((name, now)),
        }
    }
    let (dir, m) = (home.join("report"), m.clone());
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S%.3f").to_string();
    std::thread::spawn(move || {
        crate::follow::below_normal();
        match save(&dir, &format!("{stamp}-{name}.png"), &m) {
            // switched off meanwhile: not kept after all
            Ok(file) if !on() => {
                let _ = std::fs::remove_file(dir.join(file));
            }
            Ok(file) => line(&format!("proof kept: report\\{file} ({} x {}): {why}", m.w, m.h)),
            Err(e) => line(&format!("proof not kept ({name}): {e}")),
        }
    });
}

fn save(dir: &Path, file: &str, m: &Mat) -> Result<String, String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let rgb: Vec<u8> = m.data.chunks_exact(3).flat_map(|p| [p[2], p[1], p[0]]).collect();
    let picture = image::RgbImage::from_raw(m.w as u32, m.h as u32, rgb).ok_or("not a picture")?;
    picture.save_with_format(dir.join(file), image::ImageFormat::Png).map_err(|e| e.to_string())?;
    prune(dir, KEPT);
    Ok(file.to_string())
}

/// The newest `keep` files of the folder stay (their names begin with the day and the time).
fn prune(dir: &Path, keep: usize) {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_file()).collect();
    files.sort();
    for old in files.iter().rev().skip(keep) {
        let _ = std::fs::remove_file(old);
    }
}

/// Every picture kept goes: Diagnostic mode is off.
fn clear(dir: &Path) {
    prune(dir, 0);
    let _ = std::fs::remove_dir(dir);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("overworld-proof-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("hosted")).unwrap();
        dir
    }

    #[test]
    fn the_log_turns_over_and_keeps_the_one_before() {
        let home = folder("log");
        let read = |name: &str| std::fs::read_to_string(home.join(name)).unwrap_or_default();
        for n in 0..5 {
            write(&home, 40, "2026-12-21 16:00:00.000", &format!("line {n} of them"));
        }
        // 39 bytes a line: the third finds two there (78 > 40) and turns the file over; the fifth again
        assert_eq!(read("log.txt"), "2026-12-21 16:00:00.000 line 4 of them\n");
        assert_eq!(read("log.txt.1"), "2026-12-21 16:00:00.000 line 2 of them\n2026-12-21 16:00:00.000 line 3 of them\n");
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn the_newest_ten_pictures_stay_and_none_with_the_switch_off() {
        let home = folder("report");
        let dir = home.join("report");
        let m = Mat::filled(8, 6, 3, 90);
        for n in 0..13 {
            assert_eq!(save(&dir, &format!("20261221-1600{n:02}.000-minimap-lost.png"), &m).unwrap(), format!("20261221-1600{n:02}.000-minimap-lost.png"));
        }
        let mut names: Vec<String> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.file_name().into_string().unwrap()).collect();
        names.sort();
        assert_eq!(names.len(), KEPT);
        assert_eq!((names[0].as_str(), names[9].as_str()), ("20261221-160003.000-minimap-lost.png", "20261221-160012.000-minimap-lost.png"));
        assert_eq!(image::image_dimensions(dir.join(&names[0])).unwrap(), (8, 6));
        // the player switches Diagnostic mode on, then off: aLogs rewrites its file, and what was kept goes
        let file = home.join("hosted").join("diagnostics.json");
        let mut switch = Switch::new(&home);
        std::fs::write(&file, r#"{"on": true}"#).unwrap();
        switch.look(&home);
        assert!(on() && dir.is_dir());
        std::thread::sleep(Duration::from_millis(30));
        std::fs::write(&file, r#"{"on": false}"#).unwrap();
        // (a file system that keeps times to the second: told apart by setting it)
        let _ = std::fs::File::options().write(true).open(&file).and_then(|f| f.set_modified(SystemTime::now() + Duration::from_secs(2)));
        switch.look(&home);
        assert!(!on() && !dir.exists());
        // off: nothing is kept
        keep("minimap-lost", "a test".into(), &m);
        std::thread::sleep(Duration::from_millis(50));
        assert!(!dir.exists());
        let _ = std::fs::remove_dir_all(&home);
    }
}
