//! Where a player turns up after a loading screen: at a Transporter, a Branch or another place to teleport to, where they
//! stood when they left that world, or where they turned up before. Asked on every look from the minimap's return on, a
//! few milliseconds each, while a search of the whole world takes 0.1 to 0.5 s and wants the minimap to have come in
//! whole (23 Dec 2026: 506 and 685 ms after a teleport, most of it a search of a minimap still coming in).

use crate::world::World;
use alogs_sanctum::vision::P2;
use std::path::{Path, PathBuf};

/// The places kept of one map, the newest first.
const KEPT: usize = 24;
/// Closer than this (art pixels) is the same place: each is looked around further than that.
const SAME: f64 = 18.0;

#[derive(Default)]
pub struct Arrivals {
    file: PathBuf,
    /// The map (a world's or a floor's id) and the place on its art.
    seen: Vec<(String, f64, f64)>,
}

fn near(a: P2, b: P2) -> bool {
    (a.0 - b.0).hypot(a.1 - b.1) < SAME
}

impl Arrivals {
    pub fn open(data: &Path) -> Arrivals {
        let file = data.join("arrivals.json");
        let mut seen: Vec<(String, f64, f64)> = std::fs::read(&file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        seen.retain(|s| s.1.is_finite() && s.2.is_finite());
        Arrivals { file, seen }
    }

    /// The player turned up here, or left the world from here: the first place asked next time.
    pub fn keep(&mut self, map: &str, p: P2) {
        if self.seen.first().is_some_and(|s| s.0 == map && near((s.1, s.2), p)) {
            return;
        }
        self.seen.retain(|s| s.0 != map || !near((s.1, s.2), p));
        self.seen.insert(0, (map.to_string(), (p.0 * 10.0).round() / 10.0, (p.1 * 10.0).round() / 10.0));
        let mut of_map = 0;
        self.seen.retain(|s| { of_map += usize::from(s.0 == map); s.0 != map || of_map <= KEPT });
        if let Ok(text) = serde_json::to_string(&self.seen) {
            let _ = std::fs::write(&self.file, text);
        }
    }

    /// The places to ask on this map: those kept, then every place to teleport to.
    pub fn spots(&self, world: &World) -> Vec<P2> {
        let kept = self.seen.iter().filter(|s| s.0 == world.region.id).map(|s| (s.1, s.2));
        let mut out: Vec<P2> = vec![];
        for p in kept.chain(teleports(world)) {
            if !out.iter().any(|q| near(*q, p)) {
                out.push(p);
            }
        }
        out
    }
}

pub fn teleports(world: &World) -> impl Iterator<Item = P2> + '_ {
    world.pins.iter().filter(|p| p.layer == "teleports").map(|p| (f64::from(p.x), f64::from(p.y)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_places_kept_are_the_newest_of_each_map_and_none_twice() {
        let dir = std::env::temp_dir().join(format!("ow-arrive-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut a = Arrivals::open(&dir);
        a.keep("astra", (5.0, 5.0));
        for i in 0..KEPT + 6 {
            a.keep("isles", (i as f64 * 100.0, 0.0));
        }
        a.keep("isles", (1003.0, 4.0));
        let b = Arrivals::open(&dir);
        assert_eq!(b.seen, a.seen, "kept for the next start");
        assert_eq!(b.seen[0], ("isles".to_string(), 1003.0, 4.0), "the same place again comes first");
        assert_eq!(b.seen.iter().filter(|s| s.0 == "isles").count(), KEPT);
        assert!(b.seen.iter().any(|s| s.0 == "astra") && !b.seen.iter().any(|s| s.0 == "isles" && s.1 == 1000.0));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
