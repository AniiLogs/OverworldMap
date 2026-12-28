//! Idyll Helper: a live map of Aniimo's open world over the game, an aLogs plug-in (github.com/AniiLogs/aLogs,
//! docs/plugin-makers.md). It only looks: the minimap from aLogs' shared picture of the game, and the game's own log for
//! which world you are in. aLogs starts it with the game and says when to quit.
//!
//! By hand: `overworld-map --data <folder>`; `--try <seconds>` follows without drawing and prints what it reads.

mod arrive;
mod sight;
mod build;
mod card;
mod cost;
mod draw;
mod filter;
mod follow;
mod gives;
mod ground;
mod journal;
mod keyed;
mod lineup;
mod live;
#[allow(dead_code)] // (some of it only the marks themselves will ask for)
mod loot;
mod height;
mod icons;
mod fullmap;
mod mapcoord;
#[cfg(test)]
mod measure;
mod mouse;
mod news;
mod controls;
mod pads;
mod preview;
mod part;
mod party;
mod perf;
mod pictures;
mod place;
mod prompt;
mod proof;
mod route;
#[allow(dead_code)]
mod rows;
mod say;
mod scenes;
mod settings;
#[cfg(all(test, windows))]
mod shake;
mod stick;
mod surface;
mod taken;
mod sync;
mod ticks;
mod tongue;
mod track;
mod tracker;
mod trail;
#[cfg(test)]
mod walks;
mod words;
mod world;

use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Windows gives this program the screen's true pixels, whatever its display scaling. Without it, at 150% the game's
/// window read as 2560x1440 for 3840x2160: aLogs' shared picture is for the true size, so every request was refused and
/// the map never came up (19 Dec 2026). Before any window or thread.
fn true_pixels() {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext};
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
}

fn main() {
    true_pixels();
    let (parent, data, try_for) = args();
    let hosted = data.join("hosted");
    let _ = std::fs::create_dir_all(&hosted);
    // the shared readers' own lines go to this plug-in's folder, not Sanctum Helper's (before any thread starts)
    unsafe { std::env::set_var("SANCTUM_DIR", &data) };
    let assets = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join("assets"))).filter(|d| d.is_dir())
        .unwrap_or_else(|| PathBuf::from("assets"));

    // (its version is plugin.json's, beside the program)
    let version = std::env::current_exe().ok().and_then(|p| std::fs::read(p.with_file_name("plugin.json")).ok())
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok()).and_then(|v| v["version"].as_str().map(str::to_string)).unwrap_or_else(|| "of no known version".into());
    proof::start(&data, &version);
    let mut diagnostics = proof::Switch::new(&data);
    let mut file = settings::File::open(&data);
    proof::line(&format!("settings: {}", settings::told(&file.now)));
    let settings = Arc::new(Mutex::new(file.now.clone()));
    let shared = Arc::new(follow::Shared::default());
    let mut preview = preview::Preview::default();
    // what the game itself uses, read once on a thread of its own, for the page
    let controls = Arc::new(std::sync::OnceLock::<Value>::new());
    {
        let controls = controls.clone();
        std::thread::spawn(move || {
            follow::below_normal();
            match controls::of_the_game() {
                Some(c) => {
                    let _ = controls.set(c.told());
                }
                None => proof::line("the game's own controls couldn't be read: shortcuts aren't checked against them"),
            }
        });
    }
    // the make of the controller there is, and when the page asked for the icons, with the ones it has
    let (mut make, mut make_at, mut icons_for): (icons::Make, Option<Instant>, Option<(Instant, String)>) = (icons::Make::Xbox, None, None);
    shared.behind.store(try_for.is_some(), Ordering::Relaxed);
    let drawn = Arc::new(Mutex::new(draw::Drawn::default()));
    let way = Arc::new(Mutex::new(route::Shown::default()));
    let follower = {
        let (sh, data) = (shared.clone(), data.clone());
        std::thread::spawn(move || follow::run(sh, data, assets))
    };
    let drawer = try_for.is_none().then(|| {
        let (sh, s, w, d) = (shared.clone(), settings.clone(), way.clone(), drawn.clone());
        let data = data.clone();
        std::thread::spawn(move || draw::run(sh, s, w, d, |s| { let _ = settings::keep_hand(&data, s); }))
    });
    if try_for.is_none() {
        let sh = shared.clone();
        std::thread::spawn(move || party::run(&sh));
    }
    {
        let sh = shared.clone();
        std::thread::spawn(move || taken::run(&sh));
    }
    let pressed = Arc::new(Pressed::default());
    {
        let (sh, s, p) = (shared.clone(), settings.clone(), pressed.clone());
        std::thread::spawn(move || keys(&sh, &s, &p));
    }
    let mut walker = ground::Walker::new();
    let mut heights = height::Heights::new();
    // the pickups told of these last seconds, and what was marked for them (prompt.rs)
    let (mut ledger, mut had) = (prompt::Ledger::default(), prompt::Had::default());
    // why nothing was marked, said under the map (say.rs); and what was picked up that can't be: said once of each kind
    let (mut note, mut unmarked) = (say::Note::default(), std::collections::HashSet::<String>::new());
    // how high the player was by a prompt or a pickup (prompt.rs)
    let mut stood: Option<height::Stood> = None;
    let mut level_said: Option<f32> = None;
    let mut sync = sync::Sync::new(&data);
    // whether the worlds not opened were read for the marks that wait
    let mut fetched = false;
    let mut route = route::Route::new(route::Done::open(data.join("done.json")));

    let begun = Instant::now();
    // what all this costs, written once a minute (cost.rs)
    let mut turns = cost::Turns::default();
    let mut costed = { let p = cost::process(); (Instant::now(), p.0, p.1) };
    let mut governor = perf::Governor::new();
    let mut placing: Option<Instant> = None;
    let mut said = Instant::now() - Duration::from_secs(1);
    // the worlds beside this one on the full map: when their done pins were worked out, those, and `Route::changes` then
    let mut beside: (Option<Instant>, Vec<route::Beside>, u64) = (None, vec![], 0);
    // what the page was told last, and when; the kinds as they were counted for it
    let mut told: Option<(Instant, Value)> = None;
    let mut counted: Option<Counted> = None;
    // which done pins are not drawn, and what that was worked out for
    let mut unkept: Option<(Arc<world::World>, Arc<std::collections::HashSet<usize>>, settings::Settings, Arc<std::collections::HashSet<usize>>)> = None;
    loop {
        if parent.is_some_and(|p| !process_alive(p)) || try_for.is_some_and(|t| begun.elapsed() > t) || follower.is_finished() {
            break;
        }
        turns.turn("marks, route, page");
        let choice = settings.lock().unwrap().performance.clone();
        if let Some(l) = governor.turn(&choice) {
            proof::line(&format!("performance: {l:?} (set to {choice})"));
        }
        if costed.0.elapsed() >= Duration::from_secs(60) {
            let (all, cycles, held) = cost::process();
            let over = costed.0.elapsed();
            let line = cost::line(&cost::take(), over, all.saturating_sub(costed.1), cycles.saturating_sub(costed.2), held);
            let counted = cost::take_counted();
            // nothing to say of a minute the game wasn't there for
            if !counted.starts_with(';') || all.saturating_sub(costed.1) > Duration::from_millis(300) {
                crate::proof::line(&format!("cost, last minute: {line}; {counted}"));
            }
            costed = (Instant::now(), all, cycles);
        }
        let asked = commands(&hosted);
        if asked.iter().any(|c| c["command"] == "quit") {
            break;
        }
        for c in &asked {
            match c["command"].as_str() {
                // unlocked for a while only: the page says so again while it is open
                Some("place") => placing = Some(Instant::now()),
                Some("place-done") => placing = None,
                Some("icons") => icons_for = Some((Instant::now(), c["have"].as_str().unwrap_or("").to_string())),
                Some("build-maps") => build::start(&shared, data.clone()),
                Some("preview") => preview.asked(c["have"].as_u64()),
                _ => {}
            }
        }
        // the whole checklist, with the word the player typed: whatever world they are in, or none
        if asked.iter().any(|c| c["command"] == "reset-checklist" && c["typed"] == "RESET") {
            route.reset_all();
            shared.taken.forgotten();
            proof::line("the whole checklist was reset from the page");
        }
        if make_at.is_none_or(|t| t.elapsed() >= Duration::from_secs(3)) {
            make_at = Some(Instant::now());
            make = pads::make();
        }
        let shown_as = icons::Make::chosen(&file.now.pad_icons, make);
        shown_as.show();
        placing = placing.filter(|t| t.elapsed() < Duration::from_secs(8));
        shared.placing.store(placing.is_some(), Ordering::Relaxed);
        shared.ticks.store(file.now.ticks, Ordering::Relaxed);
        shared.listed.store(file.now.listed, Ordering::Relaxed);
        shared.full_map.store(file.now.full_map, Ordering::Relaxed);
        filter::want(file.now.full_map && file.now.full_map_other);
        let before = file.now.clone();
        {
            // (read with the settings held, as the hand on the map saves them, draw.rs: never an older file over what it just did)
            let mut s = settings.lock().unwrap();
            if file.reload() {
                let changes = settings::changes(&before, &file.now);
                if !changes.is_empty() {
                    proof::line(&format!("settings changed: {changes}"));
                }
                s.clone_from(&file.now);
            }
        }
        diagnostics.look(&data);
        // the map the player is followed on (a cave's or a floor's in one) with the place on it, taken together; the
        // world's own before the first place
        let (followed, found) = { let s = shared.seen.lock().unwrap(); (s.world.clone(), s.place) };
        // the game's full map open with our pins on it: its world's (the world's own map, never a cave's or a floor's)
        let full = shared.full.lock().unwrap().as_ref().map(|f| f.world.clone());
        let found = found.filter(|_| full.as_ref().is_none_or(|f| followed.as_ref().is_some_and(|w| Arc::ptr_eq(f, w))));
        // (another world's map looked at: its pins and its list, but the shortcuts are about where the player is)
        let away = full.as_ref().is_some_and(|f| shared.world.lock().unwrap().as_ref().is_some_and(|w| w.region.id != f.region.id));
        let world = full.or(followed).or_else(|| shared.world.lock().unwrap().clone());
        if let Some(world) = &world {
            for c in &asked {
                match c["command"].as_str() {
                    Some("collected") => {
                        let target = route.target(world);
                        route.collect(world);
                        shared.taken.marked(world, target.as_slice(), Some(loot::By::Hand));
                    }
                    Some("skip") => route.skip(world),
                    Some("undo") => {
                        // (it may have been marked on another map of this world: its own, or a cave's)
                        let top = shared.world.lock().unwrap().clone();
                        if let Some((map, keys)) = route.undo()
                            && let Some(world) = std::iter::once(world).chain(top.iter().flat_map(|t| std::iter::once(t).chain(&t.floors))).find(|w| w.region.id == map)
                        {
                            let pins: Vec<usize> = world.pins.iter().enumerate().filter(|(_, p)| keys.contains(&p.key)).map(|(i, _)| i).collect();
                            proof::line(&format!("undone on the page: {} on {map}", pins.len()));
                            shared.taken.marked(world, &pins, None);
                        }
                    }
                    Some("start-over") => {
                        route.reset(world);
                        shared.taken.forgotten();
                    }
                    Some(c @ ("add-missing" | "drop-missing")) if sync.own() => {
                        proof::line(&format!("{} marked only on this PC: {}", route.done.only_here(world).len(), if c == "add-missing" { "put on the checklist" } else { "let go" }));
                        route.settle(world, c == "add-missing");
                    }
                    _ => {}
                }
            }
            // what the game offers says how high the player is (before a pickup of it is marked: marked things count as
            // less likely)
            let sure = heights.now.me.filter(|_| heights.now.sure && heights.now.map == world.region.id);
            // (`then`: as it was known at the time, for what is told late)
            let known = |stood: &Option<height::Stood>, at: (f64, f64), then: Option<f32>| stood.filter(|s| s.0 == world.region.id && s.3.elapsed() < Duration::from_secs(8) && (s.1.0 - at.0).hypot(s.1.1 - at.1) <= 8.0 * world.region.metre).map(|s| s.2).or(then).or(sure);
            // (taken out first: held through all that follows, the lock would keep the follower waiting)
            let offered = std::mem::take(&mut *shared.offered.lock().unwrap());
            for (map, names, at, taken) in offered {
                if map == world.region.id && let Some(h) = prompt::height(world, &names, at, known(&stood, at, None), |i| route.is_marked(world, i)) {
                    stood = Some((map, at, h, taken));
                }
                // (picked up some time, and there again)
                if map == world.region.id {
                    let back = prompt::seen_again(world, &names, at, |i| route.is_marked(world, i), |i| route.is_away(world, i), |i| had.still(world, i, route.marked_ago(world, i), Instant::now()));
                    there_again(world, &back, &mut route, &shared.taken, "its prompt is seen");
                }
            }
            if let (Some(away), Some(at)) = (prompt::LOADED_ANEW, found) {
                let gone: Vec<usize> = (0..world.pins.len()).filter(|&i| { let p = &world.pins[i]; (f64::from(p.x) - at.0).hypot(f64::from(p.y) - at.1) > away * world.region.metre && p.respawn == Some(world::PLAIN) && route.is_away(world, i) }).collect();
                there_again(world, &gone, &mut route, &shared.taken, "the player went far from it");
            }
            // picked up in the game (prompt.rs)
            let picked = std::mem::take(&mut *shared.picked.lock().unwrap());
            for (map, p) in picked {
                if map != world.region.id {
                    continue;
                }
                let told = ledger.hear_with(world, &p, known(&stood, p.at, p.height), |i| route.is_marked(world, i) || !route.done.can(&world.pins[i]), |i| route.is_away(world, i), Instant::now());
                // (what the prompt said is in the log only when it is a pin's name: it may be a player's else)
                if !told.why.is_empty() {
                    crate::proof::line(&format!("a prompt gone ({:.0} m on), nothing marked for it: {}", p.went, told.why));
                }
                if let Some(i) = told.loose {
                    let (pin, kind) = (&world.pins[i], &world.kinds[world.pins[i].kind]);
                    // (its pin is on the map and stays there: the player wonders)
                    if (file.now.shows(pin) || file.now.kinds().contains(&kind.id)) && unmarked.insert(kind.id.clone()) {
                        note.say(say::Say::Loose, Instant::now());
                    }
                }
                if let Some(i) = told.unmark.first() {
                    route.take_back(world, &told.unmark);
                    had.forget(world, &told.unmark);
                    shared.taken.marked(world, &told.unmark, None);
                    crate::proof::line(&format!("not picked up after all: {}, its prompt came back; its mark is taken back", world.kinds[world.pins[*i].kind].name));
                }
                let taken = told.mark;
                had.told(world, &taken, Instant::now());
                // (they stood by it: as high as it, though its prompt was never read before)
                if let Some(h) = taken.first().and_then(|i| world.pins[*i].height) {
                    stood = Some((map, p.at, h, Instant::now()));
                }
                shared.taken.marked(world, &taken, Some(loot::By::Prompt));
                for i in taken {
                    route.mark(world, i, true);
                    let pin = &world.pins[i];
                    crate::proof::line(&format!("marked on the map: {} picked up ({}), {:.0} m on by the time its prompt was seen gone", world.kinds[pin.kind].name, pin.back(), p.went));
                }
            }
            // marked or unmarked on the map (its right-click menu)
            let marking = std::mem::take(&mut *shared.marking.lock().unwrap());
            for (map, key, on) in marking {
                // (on the full map it may be a pin of the world beside this one)
                let other = if map == world.region.id { None } else { shared.full.lock().unwrap().as_ref().and_then(|f| f.also.iter().map(|a| &a.0).chain([&f.world]).find(|w| w.region.id == map).cloned()) };
                let world = other.as_deref().unwrap_or(world);
                if let (true, Some(i)) = (map == world.region.id, world.pins.iter().position(|p| p.key == key))
                    && (!on || !route.is_marked(world, i))
                {
                    route.mark(world, i, on);
                    had.forget(world, &[i]);
                    shared.taken.marked(world, &[i], on.then_some(loot::By::Hand));
                    if let Some(at) = found.filter(|at| on && prompt::by(world, *at, i)) {
                        ledger.marked(world, &[i], at, Instant::now());
                    }
                    crate::proof::line(&format!("marked on the map: {} {}", world.kinds[world.pins[i].kind].name, if on { "done" } else { "not done" }));
                }
            }
            // what the game itself shows as had, by the green tick on its icon
            let ticked = std::mem::take(&mut *shared.ticked.lock().unwrap());
            for (world, pins, on) in ticked {
                let new: Vec<usize> = pins.into_iter().filter(|&i| route.done.can(&world.pins[i]) && !route.is_marked(&world, i)).collect();
                if !new.is_empty() {
                    route.mark_all(&world, &new, true);
                    shared.taken.marked(&world, &new, Some(loot::By::Tick));
                    // (of something that is beside the player its prompt may tell, too)
                    if let Some(at) = found {
                        for i in new.iter().filter(|&&i| prompt::by(&world, at, i)) {
                            ledger.marked(&world, &[*i], at, Instant::now());
                        }
                    }
                    let mut kinds = std::collections::BTreeMap::<&str, usize>::new();
                    for &i in &new {
                        *kinds.entry(&world.kinds[world.pins[i].kind].name).or_default() += 1;
                    }
                    proof::line(&format!("marked by {on} ({}): {}", world.region.name, kinds.iter().map(|(k, n)| format!("{n} {k}")).collect::<Vec<_>>().join(", ")));
                }
            }
            // What the game's list of pickups says was taken (taken.rs): marked where it can only be the one thing. What is found
            // once goes to the player's checklist on the site and stays, so that is said, and marked only where no prompt told of
            // something else in that time. (A clay pot or an Amber has no prompt: one that tells of something else says nothing against it.)
            let top = shared.world.lock().unwrap().clone();
            let judged = top.as_ref().map_or(vec![], |top| shared.taken.judge(top, &route.done));
            for said in judged {
                proof::line(&said.line());
                // (nothing here to mark by the list, but the shortcut is for that)
                if let (loot::Why::Loose, Some(top), Some(near)) = (&said.why, &top, said.near.iter().find(|n| n.open)) {
                    let (from, when) = (shared.taken.moment(said.window.0), shared.taken.moment(said.at));
                    let one = [world, top].into_iter().filter(|w| Arc::ptr_eq(&w.things.all, &top.things.all)).find_map(|w| Some((w, w.things.pins_of(near.thing).find(|&i| !route.is_marked(w, i))?)));
                    if let Some((on, pin)) = one {
                        ledger.listed_unmarked(on, pin, prompt::down().filter(|d| (from..=when).contains(d)).unwrap_or(from));
                    }
                }
                let Some(top) = top.as_ref().filter(|_| matches!(said.why, loot::Why::One | loot::Why::All)) else { continue };
                // the prompts had not told of it: what their pictures showed
                let all = shared.glimpses.lock().unwrap().clone();
                let ago = Duration::from_secs(1);
                proof::line(&format!("what the prompts' pictures showed then: {}", prompt::pictures(world, &all, shared.taken.moment(said.window.0) - ago, shared.taken.moment(said.at) + ago, Instant::now())));
                // (with it earlier finds may be settled that could have been several: each has its own time)
                for own in said.mark.iter().filter(|_| file.now.listed) {
                    let when = shared.taken.moment(own.at);
                    let from = shared.taken.moment(own.at - (said.at - said.window.0));
                    // (the map the player is on before the world's own; a thing has one number on both, and one mark)
                    let maps = [world, top].into_iter().filter(|w| Arc::ptr_eq(&w.things.all, &top.things.all));
                    let found = maps.map(|w| (w, w.things.pins_of(own.thing).filter(|&i| route.done.can(&w.pins[i]) && !route.is_marked(w, i)).collect::<Vec<usize>>())).find(|f| !f.1.is_empty());
                    let Some((on, pins)) = found else { continue };
                    let pin = &on.pins[pins[0]];
                    let name = &on.kinds[pin.kind].name;
                    if !pin.respawns() {
                        // (to the list's rules it counts as marked: not any more)
                        if prompt::breaks(pin) && own.far > prompt::POT_NEAR {
                            proof::line(&format!("not marked by the game's list of pickups: {name}, {:.1} m off, it may be a team-mate's", own.far));
                            shared.taken.marked(on, &pins, None);
                            continue;
                        }
                        if !prompt::by_itself(pin) && ledger.told_of_another(on, pins[0], from, when) {
                            proof::line(&format!("not marked by the game's list of pickups: {name}, for a prompt told of something else then"));
                            shared.taken.marked(on, &pins, None);
                            continue;
                        }
                        note.marked(name, Instant::now());
                    }
                    proof::line(&format!("marked by the game's list of pickups: {name} ({})", pin.back()));
                    route.mark_all(on, &pins, true);
                    had.told(on, &pins, Instant::now());
                    let pressed = prompt::down().filter(|d| (from..=when).contains(d)).unwrap_or(from);
                    ledger.listed(on, &pins, pressed, when, Instant::now());
                }
            }
            // the shortcuts: only for what the player is at (pressed by accident they did away with things far off; the
            // page's buttons are for those)
            let on_map = |world: &world::World, i: usize| { let p = &world.pins[i]; file.now.shows(p) || file.now.kinds().contains(&world.kinds[p.kind].id) };
            let open = |world: &world::World, route: &route::Route, i: usize| { let p = &world.pins[i]; on_map(world, i) && (file.now.markable(p) || p.loose()) && !route.is_marked(world, i) };
            if let Some(down) = prompt::down() {
                ledger.button(world, found, down);
            }
            if away && pressed.done.swap(0, Ordering::Relaxed) + pressed.skip.swap(0, Ordering::Relaxed) > 0 {
                proof::line("nothing done by the shortcuts: another world's map is open");
            }
            if pressed.done.swap(0, Ordering::Relaxed) > 0 {
                ledger.press(world, found, prompt::down(), Instant::now());
            }
            // (into a cave or out of it since: it is for what is on the map they were on)
            let there = ledger.pressed_on().filter(|m| *m != world.region.id).and_then(|m| top.iter().flat_map(|t| std::iter::once(t).chain(&t.floors)).find(|w| w.region.id == m));
            let on = there.unwrap_or(world);
            let shortcut = ledger.shortcut(on, Instant::now(), route.target(on), |i| on_map(on, i), |i| route.is_marked(on, i), |at| prompt::beside(on, at, route.target(on), &heights_of(&way, on), |i| open(on, &route, i)));
            if let Some(prompt::Shortcut::Had) = shortcut {
                note.say(say::Say::Already, Instant::now());
                proof::line("nothing more marked by the shortcut: what was picked up is marked already");
            } else if let Some(prompt::Shortcut::Loose(i)) = shortcut {
                note.say(say::Say::Loose, Instant::now());
                proof::line(&format!("nothing marked by the shortcut: it is for the {} just picked up, which can't be marked", on.kinds[on.pins[i].kind].name));
            } else if let Some(prompt::Shortcut::Mark(me, at)) = shortcut {
                let said = at.first().map(|&i| on.kinds[on.pins[i].kind].name.clone());
                for &i in &at {
                    route.mark(on, i, true);
                }
                shared.taken.marked(on, &at, Some(loot::By::Shortcut));
                if let Some(me) = me {
                    ledger.marked(on, &at, me, Instant::now());
                }
                proof::line(&match said {
                    Some(name) => {
                        note.hush();
                        format!("marked by the shortcut: {name}")
                    }
                    None => {
                        let why = prompt::why_none(on, me, |i| on_map(on, i), |i| route.is_marked(on, i));
                        note.say(why, Instant::now());
                        format!("nothing marked by the shortcut: {}", why.why())
                    }
                });
            }
            if pressed.skip.swap(0, Ordering::Relaxed) > 0 {
                let name = |i: usize| &world.kinds[world.pins[i].kind].name;
                proof::line(&match route.target(world) {
                    Some(i) if found.is_some_and(|at| prompt::by(world, at, i)) => {
                        route.skip(world);
                        format!("skipped by the shortcut: {}", name(i))
                    }
                    Some(i) => format!("nothing skipped by the shortcut: the player isn't by the {} the route leads to", name(i)),
                    None => "nothing skipped by the shortcut: the route leads to nothing".into(),
                });
            }
            let new = sync.step(file.now.sync, &mut route.done.site);
            // (a mark that waits is of a world not opened since the start: its kept list says whether it may go up)
            if sync.waits && !std::mem::replace(&mut fetched, true) {
                let data = data.clone();
                std::thread::spawn(move || {
                    follow::below_normal();
                    read_for_checklist(&data);
                });
            }
            route.played(sync.who());
            if !new.is_empty() {
                // marked on the site just now: the rules of the game's list are told, or a pickup that waits goes to a neighbour
                let has = |w: &world::World, id: &String| w.pins.iter().any(|p| p.check.as_ref() == Some(id));
                for (n, w) in top.iter().chain([world]).enumerate() {
                    let pins: Vec<usize> = w.pins.iter().enumerate().filter(|(_, p)| p.check.as_ref().is_some_and(|c| new.contains(c) && (n == 0 || !top.as_ref().is_some_and(|t| has(t, c))))).map(|(i, _)| i).collect();
                    if !pins.is_empty() {
                        shared.taken.marked(w, &pins, Some(loot::By::Hand));
                    }
                }
            }
            // (once only: not before what is marked here could be read)
            if file.now.sync && sync.wants(world.region.id) && let Some(here) = route.done.checked(world) {
                sync.raise(world.region.id, here, &mut route.done.site);
            }
            if said.elapsed() >= Duration::from_secs(1) && file.now.sync && sync.own() {
                let n = route.has_id_now(world);
                if n > 0 {
                    proof::line(&format!("{n} marked before the site had an id for them: put on the checklist"));
                }
            }
            // how high the player is (height.rs); a teleport they stand by says so at once
            let near = |p: (f64, f64), q: &world::Pin, m: f64| (f64::from(q.x) - p.0).hypot(f64::from(q.y) - p.1) <= m * world.region.metre;
            let hint = found.and_then(|p| world.pins.iter().filter(|q| q.layer == "teleports" && near(p, q, 6.0)).find_map(|q| q.height))
                // in a cave or a building nothing else known: the level most of its pins near by lie on
                .or_else(|| found.filter(|_| world.within.is_some()).and_then(|p| {
                    let mut hs: Vec<f32> = world.pins.iter().filter(|q| near(p, q, 40.0)).filter_map(|q| q.height).collect();
                    hs.sort_by(f32::total_cmp);
                    hs.get(hs.len() / 2).copied()
                }));
            // what the player can walk to, worked out for this very map (a newer one is on its way otherwise)
            let lv = heights.step(world, found, hint, stood).clone();
            let (me, mut marks, mut version) = if lv.map == world.region.id { (lv.me, lv.marks, lv.version) } else { (None, Arc::default(), 0) };
            // for the pickups (follow.rs): how high the player is, and whether something that can be marked is near them
            if let Some(at) = found {
                *shared.height.lock().unwrap() = me.filter(|_| lv.sure).map(|h| (world.region.id, h));
                shared.to_pick_up.store(prompt::near(world, at, |i| route.is_marked(world, i) || !route.done.can(&world.pins[i])), Ordering::Relaxed);
                shared.grey_near.store(prompt::near(world, at, |i| !route.is_away(world, i)), Ordering::Relaxed);
            }
            // what the game's own minimap shows as on another level is (ticks.rs): up or down by its height
            let other = shared.other.lock().unwrap().clone();
            let said = on_another_level(world, &other, &marks, me);
            if !said.is_empty() {
                let mut m = if marks.len() == world.pins.len() { (*marks).clone() } else { vec![0; world.pins.len()] };
                for (i, v) in &said {
                    m[*i] = *v;
                }
                (marks, version) = (Arc::new(m), version.wrapping_mul(1000).wrapping_add(other.len() as u64));
            }
            if me.map(f32::round) != level_said.map(f32::round) {
                level_said = me;
                let (up, down) = (marks.iter().filter(|m| **m > 0).count(), marks.iter().filter(|m| **m < 0).count());
                crate::proof::line(&format!("height on {}: {}; pins above {up}, below {down}", world.region.name, me.map_or("not known".into(), |h| format!("{h:.1} m{}", if lv.sure { "" } else { " or under what is there" }))));
            }
            route.rematches(file.now.rematches_from());
            let mut now = route.step(world, found, file.now.kinds(), &marks);
            (now.me, now.marks_version) = (me.filter(|_| lv.sure), version);
            // done ones stay, ticked, where the settings keep them; the others go
            // (worked out when the done ones, the settings or the map changed)
            if !unkept.as_ref().is_some_and(|(w, done, s, _)| Arc::ptr_eq(w, world) && Arc::ptr_eq(done, &now.done) && *s == file.now) {
                let hidden = now.done.iter().copied().filter(|i| world.pins.get(*i).is_none_or(|p| !file.now.keeps(p))).collect();
                unkept = Some((world.clone(), now.done.clone(), file.now.clone(), Arc::new(hidden)));
            }
            now.hidden = unkept.as_ref().map(|u| u.3.clone()).unwrap_or_default();
            // the worlds beside it on the full map: worked out every two seconds, and when something was marked
            let also: Vec<Arc<world::World>> = shared.full.lock().unwrap().as_ref().map_or(vec![], |f| f.also.iter().map(|a| a.0.clone()).chain([f.world.clone()]).filter(|w| w.region.id != world.region.id).collect());
            if also.len() != beside.1.len() || beside.0.is_none_or(|t: Instant| t.elapsed() > Duration::from_secs(2)) || beside.2 != route.changes() {
                let all: Vec<route::Beside> = also.iter().map(|w| {
                    let done = route.done_in(w);
                    let hidden = done.iter().copied().filter(|i| !file.now.keeps(&w.pins[*i])).collect();
                    (w.region.id, Arc::new(done), Arc::new(hidden))
                }).collect();
                beside = (Some(Instant::now()), all, route.changes());
            }
            now.beside.clone_from(&beside.1);
            if file.now.walk {
                now.path = walker.step(world.region, found, now.stops.first().copied(), now.height).unwrap_or_default();
                now.below = walker.below;
            }
            // what the shortcut would mark now, said under the map
            let words = file.now.shortcut(pressed.pad.load(Ordering::Relaxed)).filter(|_| file.now.hint);
            now.room = words.is_some() && !now.stops.is_empty();
            // (not of the next thing while the shortcut would still be taken for the last one)
            if let (Some(words), Some(at)) = (words, found.filter(|at| !ledger.just(world.region.id, Instant::now()) && ledger.loose(world, Some(*at), Instant::now(), |i| on_map(world, i), |i| route.is_marked(world, i)).is_none())) {
                let target = route.target(world);
                if let Some(&i) = prompt::beside(world, at, target, &now.marks, |i| open(world, &route, i)).first() {
                    let (p, name) = (&world.pins[i], &world.kinds[world.pins[i].kind].name);
                    now.at = Some(((f64::from(p.x), f64::from(p.y)), name.clone()));
                    // (the name is above it, unless the route leads to something else)
                    now.hint = if target.is_none() || target == Some(i) { format!("{words} to mark as {}", p.done_word()) } else { format!("{words} to mark {name} as {}", p.done_word()) };
                }
            }
            // why nothing was marked, for a moment, in the same place (with the hints switched off too: it answers a press)
            if let Some(said) = note.now(Instant::now()) {
                now.hint = said.into();
            }
            let mut shown = way.lock().unwrap();
            if *shown != now {
                *shown = now;
            }
        }
        if said.elapsed() >= Duration::from_secs(1) {
            said = Instant::now();
            let mut status = status(&shared, &drawn.lock().unwrap(), &file.now);
            status["build"] = build::told(&data);
            status["news"] = news::told(&data.join("maps"));
            if let Some(world) = &world {
                collecting(&mut status, world, &way.lock().unwrap(), &route, &mut counted);
                status["only_here"] = if sync.own() { route.done.only_here(world).len() } else { 0 }.into();
                status["sync"] = if !file.now.sync { "off" } else if sync.state.is_empty() { "none" } else { sync.state.as_str() }.into();
            }
            status["pad"] = json!({"set": shown_as.word(), "found": make.word()});
            status["controls"] = controls.get().cloned().unwrap_or_default();
            if icons_for.as_ref().is_some_and(|(at, have)| at.elapsed() < Duration::from_secs(8) && have != shown_as.word()) {
                status["pad"]["icons"] = icons::for_page();
            }
            preview.tell(&mut status, &file.now, &shared.last, &way.lock().unwrap());
            if try_for.is_some() {
                println!("{status}");
            }
            // written when it says something new, and every three seconds (aLogs takes one older than five for none)
            let time = status["time"].take();
            if told.as_ref().is_none_or(|(at, was)| at.elapsed() >= Duration::from_millis(2900) || *was != status) {
                let was = status.clone();
                status["time"] = time;
                if write_whole(&hosted.join("status.json"), status.to_string().as_bytes()).is_ok() {
                    told = Some((Instant::now(), was));
                }
            }
        }
        // ten times a second; while the map is over the game, what the player does is taken up at once
        let playing = shared.seen.lock().unwrap().client.is_some() || shared.full.lock().unwrap().is_some();
        let rest = Instant::now();
        while rest.elapsed() < Duration::from_millis(100) {
            std::thread::sleep(Duration::from_millis(if playing { 10 } else { 100 }));
            if playing && (pressed.done.load(Ordering::Relaxed) + pressed.skip.load(Ordering::Relaxed) > 0 || shared.done_something()) {
                break;
            }
        }
    }
    // the last marks go to aLogs, which sends them when it can
    sync.step(file.now.sync, &mut route.done.site);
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
        // off by 2 grey levels is as good as it gets, by 12 is nothing alike
        "score": ((12.0 - r.off) * 10.0).round().clamp(0.0, 100.0) / 100.0,
        "looks": r.looks, "places": r.places, "look_ms": r.look_ms, "place_ms": r.place_ms,
        "said": r.said, "at": r.at,
        // the small map lies on the game's list of pickups, and nothing else reads behind it
        "covers": d.covers,
        "shown": d.shown, "fps": d.fps, "frame_ms": d.ms, "on": s.show,
        "performance": format!("{:?}", perf::level()),
    })
}

/// What the page's collecting part shows: the kinds of this world with how many are left, and the route.
fn collecting(status: &mut Value, world: &Arc<world::World>, way: &route::Shown, route: &route::Route, counted: &mut Option<Counted>) {
    let of = counted.take().filter(|c| Arc::ptr_eq(&c.0, world) && Arc::ptr_eq(&c.1, &way.done) && c.2 == route.done.rematches_from);
    let of = of.unwrap_or_else(|| (world.clone(), way.done.clone(), route.done.rematches_from, kinds_left(world, way, route)));
    status["world"] = world.region.name.into();
    status["kinds"] = of.3.clone();
    *counted = Some(of);
    status["route"] = json!({ "target": if way.stops.is_empty() { None } else { Some(&way.name) }, "left": way.left, "all": way.all,
        "away": route.away(world), "undo": route.can_undo(), "error": route.error });
}

/// The kinds as the page has them (`kinds_left`), and what they were counted for: the map, the pins done, and which
/// Pathfinders are never done.
type Counted = (Arc<world::World>, Arc<std::collections::HashSet<usize>>, u8, Value);

/// What is found once in the worlds not opened yet, told to the checklist (sync.rs `once`): from their lists kept on this PC,
/// nothing asked for and nothing drawn. A cave's own finds wait until it is opened.
fn read_for_checklist(data: &std::path::Path) {
    let t = Instant::now();
    let read: Vec<&str> = world::REGIONS.iter().filter(|r| !sync::knows(r.id)).filter_map(|r| world::kept_pins(data, r)).map(|w| w.region.name).collect();
    if !read.is_empty() {
        proof::line(&format!("a mark waits for a world not opened yet: read {} ({:.0} ms)", read.join(", "), t.elapsed().as_secs_f64() * 1000.0));
    }
}

/// These pins, marked and back nobody knew when, are there again.
fn there_again(world: &world::World, back: &[usize], route: &mut route::Route, taken: &taken::Taken, why: &str) {
    if !back.is_empty() {
        route.back(world, back);
        taken.marked(world, back, None);
        let names: Vec<&str> = back.iter().map(|&i| world.kinds[world.pins[i].kind].name.as_str()).collect();
        proof::line(&format!("there again: {} ({why})", names.join(", ")));
    }
}

/// Each kind of this world that can be done: its id, name, layer, how many there are and are left, and whether it is
/// found once and for all.
fn kinds_left(world: &world::World, way: &route::Shown, route: &route::Route) -> Value {
    let mut count = vec![(0u32, 0u32); world.kinds.len()];
    let mut rank: Vec<Option<&str>> = vec![None; world.kinds.len()];      // an Aniimo's kind that is Alphas alone, or Omegas
    let mut once = vec![true; world.kinds.len()];       // collected once and for all: what the page's progress counts
    for (i, p) in world.pins.iter().enumerate().filter(|(_, p)| route.done.can(p)) {
        let is = if p.key.contains(":special:alpha@") { "Alpha" } else if p.key.contains(":special:omega@") { "Omega" } else { "" };
        rank[p.kind] = Some(if count[p.kind].0 == 0 || rank[p.kind] == Some(is) { is } else { "" });
        count[p.kind].0 += 1;
        once[p.kind] &= p.check.is_some() && !p.respawns();
        count[p.kind].1 += u32::from(!way.done.contains(&i));
    }
    world.kinds.iter().zip(&count).enumerate().filter(|(_, (_, count))| count.0 > 0).map(|(n, (k, (all, left)))| {
        // (the site calls it by its bare name, beside "Blazen (Basic Form)")
        let name = match rank[n] { Some(r) if !r.is_empty() && k.layer == "aniimo" && !k.name.contains(r) => format!("{} ({r})", k.name), _ => k.name.clone() };
        json!([k.id, name, k.layer, all, left, once[n]])
    }).collect()
}

/// The pins the game's minimap shows as on another level (ticks.rs `other`) that aren't known to be (`marks`): up or down
/// by their height and the player's.
fn on_another_level(world: &world::World, other: &std::collections::HashSet<(&'static str, String)>, marks: &[i8], me: Option<f32>) -> Vec<(usize, i8)> {
    let keys: std::collections::HashSet<&str> = other.iter().filter(|o| o.0 == world.region.id).map(|o| &*o.1).collect();
    if keys.is_empty() {
        return vec![];
    }
    world.pins.iter().enumerate()
        .filter(|(i, p)| marks.get(*i).is_none_or(|m| *m == 0) && keys.contains(&*p.key))
        .map(|(i, p)| (i, match (p.height, me) { (Some(h), Some(me)) if h < me => -1, _ => 1 }))
        .collect()
}

/// Which pins lie on another level than the player, as last worked out for this map.
fn heights_of(way: &Mutex<route::Shown>, world: &world::World) -> Arc<Vec<i8>> {
    let w = way.lock().unwrap();
    if w.map == world.region.id { w.marks.clone() } else { Arc::default() }
}

/// Presses of the two collecting shortcuts since they were last looked at, and whether a controller was used last.
#[derive(Default)]
struct Pressed {
    done: AtomicU32,
    skip: AtomicU32,
    pad: AtomicBool,
}

/// Watches the two keys and the controller, only while the game's minimap is up and the player is followed on it (so not
/// in a menu, and not in another program); and the game's own pick-up button all the while the game is in front, for the
/// place is not known at every moment one is pressed. They are only looked at: the game gets them as ever.
fn keys(sh: &follow::Shared, settings: &Mutex<settings::Settings>, pressed: &Pressed) {
    use alogs_sanctum::input::key_held;
    let (mut done, mut skip, mut on_pad, mut skip_pad) = (pads::Combo::default(), pads::Combo::default(), pads::Combo::default(), pads::Combo::default());
    let (mut pads, mut using, mut pick_up, mut watching) = (pads::Pads::default(), pads::Using::default(), prompt::Button::default(), false);
    while !sh.quit.load(Ordering::Relaxed) {
        let now = Instant::now();
        let (front, on) = { let s = sh.seen.lock().unwrap(); (s.client.is_some(), s.playing(now)) };
        let pad = if front { pads.look(now) } else { pads::Held::default() };
        if std::mem::replace(&mut watching, front) != front {
            sh.taken.watched(now, front);
        }
        if front && pick_up.look(pad.buttons, now) {
            sh.taken.key(now);
        }
        if !on {
            // a key already down when this starts isn't a press
            for c in [&mut done, &mut skip, &mut on_pad, &mut skip_pad] {
                c.forget();
            }
            std::thread::sleep(Duration::from_millis(if front { 12 } else { 150 }));
            continue;
        }
        let (key, key_skip, mark, not_now, how) = { let s = settings.lock().unwrap(); ((s.key_hold, s.key_done), (s.key_skip_hold, s.key_skip), (s.pad_hold, s.pad_press), (s.pad_skip_hold, s.pad_skip), [&s.key_how, &s.key_skip_how, &s.pad_how, &s.pad_skip_how].map(|h| pads::How::of(h))) };
        // (the two on one button, told apart by how it is pressed)
        let (keys_apart, pad_apart) = (key != key_skip, mark != not_now);
        let down = |key: i32| key != 0 && key_held(key);
        let held = |button: u32| pad.buttons & button != 0;
        if done.step(pads::ready(key, key_skip, down), down(key.1), how[0], keys_apart, now) | on_pad.step(pads::pad_ready(mark, not_now, pad.buttons), held(mark.1), how[2], pad_apart, now) {
            pressed.done.fetch_add(1, Ordering::Relaxed);
        }
        if skip.step(pads::ready(key_skip, key, down), down(key_skip.1), how[1], keys_apart, now) | skip_pad.step(pads::pad_ready(not_now, mark, pad.buttons), held(not_now.1), how[3], pad_apart, now) {
            pressed.skip.fetch_add(1, Ordering::Relaxed);
        }
        pressed.pad.store(using.step(pad.used, pads::keys_now(), Instant::now()), Ordering::Relaxed);
        std::thread::sleep(Duration::from_millis(12));
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn pin(key: &str, height: f32) -> world::Pin {
        world::Pin { x: 1.0, y: 1.0, layer: "items".into(), icon: 0, kind: 0, key: key.into(), respawn: None, check: None, height: Some(height), badge: None, rematch: 0, when: vec![] }
    }

    #[test]
    fn the_page_tells_an_alpha_from_its_kin() {
        let kind = |name: &str| world::Kind { id: format!("aniimo|{name}"), name: name.into(), layer: "aniimo".into() };
        let of = |key: &str, kind: usize| world::Pin { layer: "aniimo".into(), kind, respawn: Some(60), ..pin(key, 1.0) };
        let w = world::World::of(&world::REGIONS[0], vec![of("aniimo:1:special:alpha@A", 0), of("aniimo:1:form@B", 1), of("aniimo:2:special:omega@C", 2), of("aniimo:2:form@D", 2)], vec![kind("Blazen"), kind("Blazen (Basic Form)"), kind("Tuckin")]);
        let route = route::Route::new(route::Done::open(std::env::temp_dir().join("ow-no-such-list.json")));
        let told = kinds_left(&w, &route::Shown::default(), &route);
        assert_eq!(told.as_array().unwrap().iter().map(|k| (k[0].as_str().unwrap(), k[1].as_str().unwrap())).collect::<Vec<_>>(),
            [("aniimo|Blazen", "Blazen (Alpha)"), ("aniimo|Blazen (Basic Form)", "Blazen (Basic Form)"), ("aniimo|Tuckin", "Tuckin")]);
    }

    /// How many are left goes by what is done, not by what is off the map: as the settings come, done ones stay on it,
    /// with a tick.
    #[test]
    fn what_is_done_is_counted_though_it_stays_on_the_map() {
        let kinds = vec![world::Kind { id: "items|A".into(), name: "A".into(), layer: "items".into() }];
        let w = Arc::new(world::World::of(&world::REGIONS[0], ["a", "b", "c"].map(|k| world::Pin { check: Some(k.into()), ..pin(k, 1.0) }).into(), kinds));
        let file = std::env::temp_dir().join(format!("ow-counted-{}.json", std::process::id()));
        let mut route = route::Route::new(route::Done::open(file.clone()));
        let mut counted = None;
        let mut left = |route: &mut route::Route| {
            let mut way = route.step(&w, None, &[], &Default::default());
            // (as the loop above has it)
            way.hidden = Arc::new(way.done.iter().copied().filter(|i| !settings::Settings::default().keeps(&w.pins[*i])).collect());
            assert!(way.hidden.is_empty(), "all of them on the map");
            let mut status = json!({});
            collecting(&mut status, &w, &way, route, &mut counted);
            (status["kinds"][0][3].as_u64().unwrap(), status["kinds"][0][4].as_u64().unwrap())
        };
        assert_eq!(left(&mut route), (3, 3));
        route.mark(&w, 1, true);
        assert_eq!(left(&mut route), (3, 2), "one of three done");
        route.undo();
        assert_eq!(left(&mut route), (3, 3), "and not done after all");
        let _ = std::fs::remove_file(file);
    }

    #[test]
    fn pins_the_game_has_on_another_level_are_up_or_down() {
        let kinds = vec![world::Kind { id: "items|A".into(), name: "A".into(), layer: "items".into() }];
        let w = world::World::of(&world::REGIONS[0], vec![pin("a", 10.0), pin("b", 90.0), pin("c", 10.0), pin("d", 10.0)], kinds);
        let here = w.region.id;
        let other = HashSet::from([(here, "a".to_string()), (here, "b".to_string()), (here, "c".to_string()), ("elsewhere", "d".to_string())]);
        // (what is known already stays as it is; another map's pin is not this one's)
        assert_eq!(on_another_level(&w, &other, &[0, 0, 1, 0], Some(50.0)), [(0, -1), (1, 1)]);
        assert_eq!(on_another_level(&w, &other, &[], None), [(0, 1), (1, 1), (2, 1)]);
        assert!(on_another_level(&w, &HashSet::new(), &[], None).is_empty());
    }

    /// By hand (`OW_DATA`): the main loop's work of one pass on each kept world, half of its pins marked, as it was up to
    /// 0.5.16 and as it is, and what the page is told once a second.
    #[test]
    #[ignore]
    fn what_a_pass_costs() {
        let data = PathBuf::from(std::env::var("OW_DATA").unwrap());
        for r in &world::REGIONS {
            let Some(w) = world::kept(&data, r).map(Arc::new) else { continue };
            let file = std::env::temp_dir().join(format!("ow-pass-{}.json", std::process::id()));
            let mut route = route::Route::new(route::Done::open(file.clone()));
            let half: Vec<usize> = (0..w.pins.len()).step_by(2).collect();
            route.mark_all(&w, &half, true);
            let marks = Arc::new(vec![0i8; w.pins.len()]);
            let (mut other, s) = (HashSet::new(), settings::Settings::default());
            let time = |what: &str, f: &mut dyn FnMut()| {
                f();
                let t = Instant::now();
                (0..100).for_each(|_| f());
                println!("  {what}: {:.3} ms", t.elapsed().as_secs_f64() * 10.0);
            };
            println!("{}, {} pins, {} of them twins, {} on its floors:", r.name, w.pins.len(), w.twins.len(), w.floors.iter().map(|f| f.twins.len()).sum::<usize>());
            let now = route.step(&w, None, &[], &marks);
            let picked: HashSet<String> = HashSet::new();
            time("the kinds picked, before", &mut || { std::hint::black_box((0..w.pins.len()).filter(|i| picked.contains(&w.kinds[w.pins[*i].kind].id)).collect::<Vec<_>>()); });
            time("other levels, before", &mut || { std::hint::black_box(w.pins.iter().filter(|p| other.contains(&(w.region.id, p.key.clone()))).count()); });
            time("not drawn, before", &mut || { std::hint::black_box(now.done.iter().copied().filter(|i| w.pins.get(*i).is_none_or(|p| !s.keeps(p))).collect::<HashSet<usize>>()); });
            time("the route's step, now", &mut || { std::hint::black_box(route.step(&w, None, &[], &marks)); });
            time("other levels, now", &mut || { std::hint::black_box(on_another_level(&w, &other, &marks, None)); });
            other.extend(w.pins.iter().step_by(200).map(|p| (w.region.id, p.key.clone())));
            time("other levels, some, now", &mut || { std::hint::black_box(on_another_level(&w, &other, &marks, None)); });
            time("looked at every two seconds", &mut || { std::hint::black_box(route.done_in(&w)); });
            time("told the page once a second", &mut || { let mut v = json!({}); collecting(&mut v, &w, &now, &route, &mut None); std::hint::black_box((v.to_string(), route.done.only_here(&w).len())); });
            let mut counted = None;
            time("the same with nothing new", &mut || { let mut v = json!({}); collecting(&mut v, &w, &now, &route, &mut counted); std::hint::black_box((v, route.done.only_here(&w).len())); });
            let _ = std::fs::remove_file(file);
        }
        let hosted = data.join("hosted");
        let _ = std::fs::create_dir_all(&hosted);
        let time = |what: &str, f: &mut dyn FnMut()| {
            f();
            let (t, c, all) = (Instant::now(), cost::thread_time(), cost::process());
            (0..100).for_each(|_| f());
            let now = cost::process();
            // (its processor time: a wait for the disk is none)
            let ms = (cost::thread_time() - c) as f64 / (now.1 - all.1).max(1) as f64 * (now.0 - all.0).as_secs_f64() * 10.0;
            println!("  {what}: {:.3} ms, {ms:.3} of the processor", t.elapsed().as_secs_f64() * 10.0);
        };
        println!("whatever the world:");
        time("the page's asks", &mut || { std::hint::black_box(commands(&hosted)); });
        let mut file = settings::File::open(&data);
        time("the settings", &mut || { std::hint::black_box((file.now.clone(), file.reload())); });
        let mut d = proof::Switch::new(&data);
        time("diagnostics", &mut || d.look(&data));
        let (mut sync, mut site) = (sync::Sync::new(&data), sync::Site::default());
        time("the checklist", &mut || { sync.step(true, &mut site); });
        time("which controller, every 3 s", &mut || { std::hint::black_box(pads::make()); });
        time("the status written, every second", &mut || { let _ = write_whole(&hosted.join("status-test.json"), &[b' '; 9000]); });
        time("what is built, every second", &mut || { std::hint::black_box(build::told(&data)); });
        time("aLogs still runs", &mut || { std::hint::black_box(process_alive(std::process::id())); });
        let _ = std::fs::remove_file(hosted.join("status-test.json"));
    }
}
