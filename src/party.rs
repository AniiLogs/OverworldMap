//! The café in Astra while its Star-Crossed Tea Party is on: the game's full map has its ground golden then, and so has
//! ours. When it is on is in the game's social_party_data (area 91145204): from 18:00 to 2:00 by the server's clock.
//! Which server that is stands in the game's log, and what clock each keeps in its open_server_time_data (one opening
//! hour, written for each region): the Americas UTC-4, Europe UTC, Asia UTC+8, summer and winter.

use crate::follow::Shared;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const SCENE: i64 = 501;
/// From and until, in seconds of the server's day.
const HOURS: (i64, i64) = (18 * 3600, 2 * 3600);

/// The golden ground's outline as the game's full map draws it, the game's x and z in metres (a player's picture of it
/// lined up with the world's art, 24 Dec 2026: 567 points of the two on one another, within half a metre).
pub const OUTLINE: [(f64, f64); 32] = [
    (17.4, 425.1), (13.9, 421.5), (13.9, 419.7), (-8.4, 395.7), (-9.5, 394.5), (-9.7, 393.6), (11.2, 373.5), (14.5, 376.6), (15.0, 376.6), (21.7, 370.5), (25.1, 370.3),
    (28.2, 370.8), (30.0, 371.4), (32.5, 373.0), (34.6, 375.4), (35.7, 377.7), (36.2, 380.0), (36.0, 384.1), (35.1, 386.3), (32.9, 388.9), (36.6, 398.0), (37.3, 400.0),
    (37.3, 401.3), (36.6, 402.7), (32.1, 407.0), (32.1, 407.4), (34.9, 410.4), (35.0, 411.0), (34.6, 411.7), (29.0, 416.8), (27.3, 416.5), (19.0, 424.4),
];

static ON: AtomicBool = AtomicBool::new(false);

/// Whether the tea party is on now, as far as is known.
pub fn on() -> bool {
    ON.load(Ordering::Relaxed)
}

#[cfg(test)]
pub fn set(on: bool) {
    ON.store(on, Ordering::Relaxed);
}

/// The hours a server's clock is ahead of UTC, by the region in its name; None for one not known.
fn clock(region: &str) -> Option<i64> {
    match region {
        "US" | "NA" => Some(-4),
        "EU" => Some(0),
        "AP" | "APAC" | "ASIA" | "SG" | "SEA" | "CN" => Some(8),
        _ => None,
    }
}

/// The same of the server the player is on; until the game's log named one, the Americas', whose days begin last.
static AHEAD: AtomicI64 = AtomicI64::new(-4);

pub fn ahead() -> i64 {
    AHEAD.load(Ordering::Relaxed)
}

/// Whether it is on at `now` (UTC seconds) on a server whose clock is so many hours ahead.
fn on_at(now: i64, ahead: i64) -> bool {
    let of_day = (now + ahead * 3600).rem_euclid(86400);
    of_day >= HOURS.0 || of_day < HOURS.1
}

/// The thread: looks at the clock while the player is in Astra, and which server they are on.
pub fn run(sh: &Shared) {
    crate::follow::below_normal();
    let path = crate::follow::player_log();
    let mut log = alogs_gamelog::net::Follower::new(path.clone());
    let mut said = None;
    // (elsewhere only until the server is known: what comes back with its day does so there too, route.rs)
    let (mut known, mut asked) = (false, None::<Instant>);
    while !sh.quit.load(Ordering::Relaxed) {
        let scene = sh.world.lock().unwrap().as_ref().map(|w| w.region.scene);
        let astra = scene == Some(SCENE);
        if astra || scene.is_some() && !known && asked.is_none_or(|t| t.elapsed() >= Duration::from_secs(60)) {
            asked = Some(Instant::now());
            log.refresh(&path);
            let region = log.log.message.as_ref().and_then(|s| s.region());
            if let Some(ahead) = region.as_deref().and_then(clock) {
                AHEAD.store(ahead, Ordering::Relaxed);
                known = true;
            }
        }
        if astra {
            let region = log.log.message.as_ref().and_then(|s| s.region());
            let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
            let on = region.as_deref().and_then(clock).map(|ahead| on_at(now, ahead));
            ON.store(on == Some(true), Ordering::Relaxed);
            if said != Some(on) {
                said = Some(on);
                crate::proof::line(match on {
                    Some(true) => "the café's tea party is on: its ground is golden on the map",
                    Some(false) => "the café's tea party is not on",
                    None => "whether the café's tea party is on isn't known: the game's log names no server whose clock is known",
                });
            }
        }
        std::thread::sleep(Duration::from_secs(2));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tea_party_goes_by_the_servers_clock() {
        // 24 Dec 2026, 00:00 UTC
        let day = 1_798_070_400;
        let on = |hour: f64, region: &str| on_at(day + (hour * 3600.0) as i64, clock(region).unwrap());
        // Europe: 18:00 to 2:00 UTC
        assert!(!on(17.99, "EU") && on(18.0, "EU") && on(23.9, "EU") && on(24.0, "EU") && on(1.99, "EU") && !on(2.0, "EU"));
        // the Americas: 22:00 to 6:00 UTC; Asia: 10:00 to 18:00
        assert!(!on(21.99, "US") && on(22.0, "US") && on(5.99, "US") && !on(6.0, "US"));
        assert!(!on(9.99, "AP") && on(10.0, "AP") && on(17.99, "AP") && !on(18.0, "AP"));
        assert_eq!(clock("XY"), None);
    }
}
