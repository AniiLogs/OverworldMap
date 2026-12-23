//! Which world a space is, as the game itself says it. Entering a space, the game's log names the bundle of scenes it
//! loads for it (`[ABDIAG] cached scene paths name='xpt25_mres_exunity_0.uab'`), and that bundle in the installed game
//! holds the world's scene (`.../RuntimeLevel_BW_Ark.unity`, the Region's `ground` with "Runtime" before it). So a room
//! the log gives no number is known before its loading screen ends, with nothing guessed: on 20 and 21 Dec 2026 every
//! one of 33 spaces entered named its world this way but two that named no bundle (those are still looked for as before).
//! Only read: the log, and the bundle's own file.

use crate::world::{self, Region};
use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

const ENTERED: &str = "createVoxelScene new>>>id:";
const NAMED: &str = "cached scene paths name='";

/// The game's log read as it grows: the space entered last, and the bundles named since.
pub struct Named {
    log: PathBuf,
    pos: u64,
    partial: Vec<u8>,
    pub space: Option<String>,
    pub bundles: Vec<String>,
}

impl Named {
    pub fn new(log: PathBuf) -> Named {
        Named { log, pos: 0, partial: vec![], space: None, bundles: vec![] }
    }

    /// What the log has got since the last look (all of it the first time, and again when the game started it anew).
    pub fn poll(&mut self) {
        let Ok(mut f) = std::fs::File::open(&self.log) else { return };
        let len = f.metadata().map_or(0, |m| m.len());
        if len < self.pos {
            (self.pos, self.space) = (0, None);
            self.partial.clear();
            self.bundles.clear();
        }
        if len == self.pos || f.seek(SeekFrom::Start(self.pos)).is_err() {
            return;
        }
        let mut new = vec![];
        if f.take(len - self.pos).read_to_end(&mut new).is_err() {
            return;
        }
        self.pos += new.len() as u64;
        self.partial.extend(new);
        let Some(end) = self.partial.iter().rposition(|b| *b == b'\n') else { return };
        let whole: Vec<u8> = self.partial.drain(..=end).collect();
        for line in whole.split(|b| *b == b'\n') {
            self.line(&String::from_utf8_lossy(line));
        }
    }

    fn line(&mut self, line: &str) {
        if let Some(i) = line.find(ENTERED) {
            let id = line[i + ENTERED.len()..].split(|c: char| c.is_whitespace() || c == ']').next().unwrap_or("");
            self.space = (!id.is_empty()).then(|| id.to_string());
            self.bundles.clear();
        } else if let Some(i) = line.find(NAMED)
            && let Some(name) = line[i + NAMED.len()..].split('\'').next().filter(|n| n.ends_with(".uab"))
            && !self.bundles.iter().any(|b| b == name)
        {
            self.bundles.push(name.to_string());
        }
    }
}

/// The worlds of ours whose scene a bundle's data holds.
pub fn worlds_in(data: &[u8]) -> Vec<&'static Region> {
    world::REGIONS.iter().filter(|r| {
        let scene = format!("/Runtime{}.unity", r.ground);
        data.windows(scene.len()).any(|w| w == scene.as_bytes())
    }).collect()
}

/// The game's bundles of scenes, looked into once each: which of our worlds each holds.
pub struct Bundles {
    /// The folders of the game's bundles: what it updated itself first, then what it was installed with.
    dirs: Vec<PathBuf>,
    /// By the name the log gives: the scenes of ours in it; None when its file can't be found or read.
    known: HashMap<String, Option<Vec<i64>>>,
    /// The file they are kept in from one start to the next (`kept_in`), and what the folders were like then.
    kept: Option<(PathBuf, String)>,
}

impl Bundles {
    /// `game_data`: the game's `Aniimo_Data` folder.
    pub fn new(game_data: Option<PathBuf>) -> Bundles {
        let dirs = game_data.into_iter().flat_map(|d| [d.join(r"cvs\res\uab\win\DefaultPackage"), d.join(r"StreamingAssets\cvs\res\uab\win\DefaultPackage")]).collect();
        Bundles { dirs, known: HashMap::new(), kept: None }
    }

    /// What was read before is taken from this file, and kept there: the game's folders of some thousands of files gone
    /// through and a bundle taken apart was 0.1 s and more of each start (23 Dec 2026). Only while the folders are as
    /// they were (when a file last came into them or went): the game brought up to date is read anew.
    pub fn kept_in(mut self, file: PathBuf) -> Bundles {
        let times: Vec<String> = self.dirs.iter().map(|d| {
            let t = std::fs::metadata(d).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok());
            format!("{}|{}", d.display(), t.map_or(0, |t| t.as_nanos()))
        }).collect();
        let of = times.join("|");
        if let Ok(text) = std::fs::read_to_string(&file) {
            let mut lines = text.lines();
            if lines.next() == Some(&of) {
                self.known = lines.filter_map(|l| {
                    let (name, scenes) = l.split_once('\t')?;
                    Some((name.to_string(), Some(scenes.split_whitespace().map(str::parse).collect::<Result<Vec<i64>, _>>().ok()?)))
                }).collect();
            }
        }
        self.kept = Some((file, of));
        self
    }

    fn keep(&self) {
        let Some((file, of)) = &self.kept else { return };
        // (one that could not be read may be there the next time)
        let mut lines: Vec<String> = self.known.iter().filter_map(|(n, s)| Some(format!("{n}\t{}", s.as_ref()?.iter().map(i64::to_string).collect::<Vec<_>>().join(" ")))).collect();
        lines.sort();
        let _ = std::fs::write(file, format!("{of}\n{}\n", lines.join("\n")));
    }

    /// The game's `Aniimo_Data` folder, from where its data tables are (the path may come in small letters).
    pub fn game_data(pmdata: &Path) -> Option<PathBuf> {
        pmdata.ancestors().find(|a| a.file_name().is_some_and(|n| n.eq_ignore_ascii_case("Aniimo_Data"))).map(Path::to_path_buf)
    }

    /// The file of a bundle the log names: `<name without .uab>_<32 hex>.uab`.
    fn file_of(&self, name: &str) -> Option<PathBuf> {
        let stem = format!("{}_", name.strip_suffix(".uab")?);
        self.dirs.iter().find_map(|d| {
            std::fs::read_dir(d).ok()?.flatten().map(|e| e.path()).find(|p| {
                p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.strip_prefix(&stem).and_then(|r| r.strip_suffix(".uab")).is_some_and(|h| h.len() == 32 && h.bytes().all(|b| b.is_ascii_hexdigit())))
            })
        })
    }

    fn read(&self, name: &str) -> Option<Vec<i64>> {
        let bundle = alogs_unity::bundle::Bundle::open(&self.file_of(name)?).ok()?;
        let mut scenes = vec![];
        for node in &bundle.nodes {
            for r in worlds_in(&bundle.node_data(node).ok()?) {
                if !scenes.contains(&r.scene) {
                    scenes.push(r.scene);
                }
            }
        }
        Some(scenes)
    }

    /// The one world of ours the bundles named for a space hold, when they hold exactly one.
    pub fn world(&mut self, names: &[String]) -> Option<&'static Region> {
        let mut scenes: Vec<i64> = vec![];
        let had = self.known.len();
        for name in names {
            if !self.known.contains_key(name) {
                let read = self.read(name);
                self.known.insert(name.clone(), read);
            }
            for s in self.known[name].iter().flatten() {
                if !scenes.contains(s) {
                    scenes.push(*s);
                }
            }
        }
        if self.known.len() != had {
            self.keep();
        }
        match scenes[..] {
            [one] => world::region(one),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(what: &str) -> String {
        format!("[26491.3][Log]|[2026-12-21.00:35:33][info][2026-12-21 00:35:33.2]\t[info]\t[PHONESTCORE_HOOK]\t[{what}]\t[SpaceManagerC.cpp:78]\n")
    }

    #[test]
    fn the_log_says_the_space_and_the_bundles_named_for_it() {
        let dir = std::env::temp_dir().join(format!("ow-scenes-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let log = dir.join("Player.log");
        let mut text = line("createVoxelScene new>>>id:100-302000000001-3000 0x1df9d382e30\tref:1");
        text += "[ABDIAG] cached scene paths name='xpt21_mres_exunity_0.uab' count=1\n[ABDIAG] cached scene paths name='mres_level_runtime_exunity_2.uab' count=29\n";
        text += &line("clearSpace is_destroy:true id:100-302000000001-3000 actor count:0");
        text += &line("createVoxelScene new>>>id:axpLq9JlWLF0nbJR 0x1dee7809340\tref:1");
        text += "[ABDIAG] cached scene paths name='xpt21_mres_exunity_0.uab' count=1\n[ABDIAG] cached scene";
        std::fs::write(&log, &text).unwrap();
        let mut n = Named::new(log.clone());
        n.poll();
        assert_eq!((n.space.as_deref(), &n.bundles[..]), (Some("axpLq9JlWLF0nbJR"), &["xpt21_mres_exunity_0.uab".to_string()][..]));
        // the rest of a line cut short comes with the next look
        text += " paths name='xpt25_mres_exunity_0.uab' count=1\n";
        std::fs::write(&log, &text).unwrap();
        n.poll();
        assert_eq!(n.bundles, ["xpt21_mres_exunity_0.uab", "xpt25_mres_exunity_0.uab"]);
        // the game started anew: its log begins again
        std::fs::write(&log, line("createVoxelScene new>>>id:ayi6ozvP8FnNF_nZ 0x1e0d19ce9b0\tref:1")).unwrap();
        n.poll();
        assert_eq!((n.space.as_deref(), n.bundles.len()), (Some("ayi6ozvP8FnNF_nZ"), 0));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_bundle_names_its_world_and_only_when_it_is_one_of_ours() {
        let dir = std::env::temp_dir().join(format!("ow-bundles-{}", std::process::id()));
        let pack = dir.join(r"Aniimo_Data\StreamingAssets\cvs\res\uab\win\DefaultPackage");
        std::fs::create_dir_all(&pack).unwrap();
        let make = |name: &str, scenes: &[&str]| {
            let inside: String = scenes.iter().map(|s| format!("\0\0Assets/Res/Level/Runtime/ChunkLevel/{s}/{s}.unity\0")).collect();
            let bytes = alogs_unity::build::bundle(&[("CAB-0", inside.into_bytes(), 4)], 3, 0x20000);
            std::fs::write(pack.join(name), bytes).unwrap();
        };
        make("xpt25_mres_exunity_0_db53cdc59ce4fbd9a54037825dfb0360.uab", &["RuntimeLevel_BW_Ark"]);
        make("xpt26_mres_exunity_0_48b9ea8b672c90cc999c6b1aad7e4902.uab", &["RuntimeLevel_BW_CountryOfTime_Water"]);
        make("mres_level_runtime_exunity_2_c2fd8fd37cae94d72abe1f6dfc6d5614.uab", &["RuntimeLevel_BW_CountryOfTime", "Level_FB_Random_Map_20032"]);
        make("xpt21_mres_exunity_0_f287e4620bc834aaf94320c395401cb2.uab", &["Level_SYS_Loading"]);
        // not a bundle's own name: another whose name only begins the same
        make("xpt25_mres_exunity_0_extra_db53cdc59ce4fbd9a54037825dfb0360.uab", &["RuntimeLevel_BW_CountryOfTime"]);
        let data = Bundles::game_data(&dir.join(r"aniimo_data\cvs\res\lua\luascripts\common\data\pmdata.bin")).unwrap();
        let mut b = Bundles::new(Some(data));
        let names = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let scene = |b: &mut Bundles, v: &[&str]| b.world(&names(v)).map(|r| r.scene);
        assert_eq!(scene(&mut b, &["xpt21_mres_exunity_0.uab", "xpt25_mres_exunity_0.uab"]), Some(501));
        assert_eq!(scene(&mut b, &["xpt21_mres_exunity_0.uab", "xpt26_mres_exunity_0.uab"]), Some(3003), "not Breezy Plains, whose scene's name begins the same");
        assert_eq!(scene(&mut b, &["mres_level_runtime_exunity_2.uab"]), Some(3000));
        assert_eq!(scene(&mut b, &["xpt21_mres_exunity_0.uab"]), None, "the loading scene alone");
        assert_eq!(scene(&mut b, &["xpt99_mres_exunity_0.uab"]), None, "no such file");
        assert_eq!(scene(&mut b, &["xpt25_mres_exunity_0.uab", "xpt26_mres_exunity_0.uab"]), None, "two worlds: not told");
        assert_eq!(scene(&mut b, &[]), None);
        // kept from one start to the next: told without the file, until the game's folders change
        let made = || Bundles::new(Bundles::game_data(&dir.join(r"aniimo_data\cvs\res\lua\luascripts\common\data\pmdata.bin"))).kept_in(dir.join("bundles.txt"));
        assert_eq!(scene(&mut made(), &["xpt21_mres_exunity_0.uab", "xpt25_mres_exunity_0.uab"]), Some(501));
        let mut again = made();
        again.dirs.clear();
        assert_eq!(scene(&mut again, &["xpt21_mres_exunity_0.uab", "xpt25_mres_exunity_0.uab"]), Some(501), "as kept");
        assert_eq!(scene(&mut again, &["xpt26_mres_exunity_0.uab"]), None, "not one that was not read");
        std::thread::sleep(std::time::Duration::from_millis(20));
        make("xpt99_mres_exunity_0_c2fd8fd37cae94d72abe1f6dfc6d5614.uab", &["RuntimeLevel_BW_Ark"]);
        assert!(made().known.is_empty(), "the folders changed: read anew");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// By hand: every space the game's logs (`OW_LOGS`, `;` between) entered, and the world its bundles name in the
    /// game installed; and what reading them costs.
    #[test]
    #[ignore]
    fn real_logs() {
        let pm = alogs_gamedata::gamedata::find_game_data(Some(&crate::follow::player_log())).unwrap();
        let mut b = Bundles::new(Bundles::game_data(&pm));
        println!("{} -> {:?}; {:?}", pm.display(), b.dirs, b.file_of("xpt25_mres_exunity_0.uab"));
        for log in std::env::var("OW_LOGS").unwrap().split(';') {
            let text = String::from_utf8_lossy(&std::fs::read(log).unwrap()).into_owned();
            let mut n = Named::new(PathBuf::new());
            let tell = |n: &Named, b: &mut Bundles| {
                if let Some(s) = &n.space {
                    let t = std::time::Instant::now();
                    let w = b.world(&n.bundles);
                    println!("{s:26} {:55} {:18} {:?}", n.bundles.join(" "), w.map_or("-", |r| r.name), t.elapsed());
                }
            };
            for l in text.lines() {
                if l.contains(ENTERED) {
                    tell(&n, &mut b);
                }
                n.line(l);
            }
            tell(&n, &mut b);
        }
    }
}
