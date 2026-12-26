//! What the things on the map give when they are taken, and how they are taken: from the tables of the game installed on
//! this PC, for telling by the game's list of what was just picked up which thing it came from (loot.rs).
//!
//! A chest, a plant, an egg or a clay pot (its loot is a chest of its own, which the game opens once the pot is broken)
//! has a number in `chest_data` or `collect_item_data`. That names its reward (`drop_data`) and the action it is taken by
//! (`interact_data`). The game lists a reward in rows, the best quality first, then the lower item number
//! (PropObtainItem.lua), without what its settings keep out of that list (`item_batch_notify_side_data`).
//!
//! It is read once after each update of the game and kept with its other data (world.rs, `spots_of`), so new things and
//! new items need no update of this plug-in.

use alogs_gamedata::pmdata::PmData;
use alogs_pyval::Value as V;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use crate::journal::{at, int, vals};
use crate::world::{Pin, World};

/// The sources of loot, as the settings of the list name them: chests and all that is one to the game, and what is
/// gathered.
const CHESTS: i64 = 2007;
const GATHERED: i64 = 10022;
/// The actions things of a kind are taken by (interact_data).
const POT: i64 = 781;
pub const DIG: i64 = 780;
const PICK: i64 = 25;
const AMBER: i64 = 174;
const EGG: i64 = 120;
const OPEN: [i64; 2] = [59, 121];
/// A pin and the thing it stands for are this near each other (metres; all of them within 0.6 on 24 Dec 2026), and this
/// near in height: the same place on two floors is two.
const NEAR: f64 = 1.0;
const LEVEL: f64 = 3.0;
/// Seconds an action takes at most, and an opening: more is not a time any more (the tables have none over 5).
const LONG: f64 = 20.0;

/// One sort of thing (a number of chest_data or collect_item_data).
#[derive(Clone, Debug, PartialEq)]
pub struct Sort {
    pub chest: bool,
    pub id: i64,
    pub action: i64,
    /// The game takes it by itself, without the button and without a prompt: the player near enough, or the pot broken.
    pub itself: bool,
    /// From how far, in metres.
    pub reach: f64,
    /// Seconds the action takes, and from its end to the first row.
    pub takes: f64,
    pub opens: f64,
    /// The items of its rows, top to bottom.
    pub rows: Vec<u32>,
    /// One more row, for an item drawn from several.
    pub more: bool,
}

impl Sort {
    pub fn pot(&self) -> bool {
        self.action == POT
    }

    /// A chest: the game's own map ticks it off, and quests give the same rows.
    pub fn a_chest(&self) -> bool {
        self.chest && OPEN.contains(&self.action)
    }

    /// A dig spot, a stump, a shell or a pot: what holds loot and is no chest to look at.
    pub fn holder(&self) -> bool {
        self.chest && [POT, DIG, PICK].contains(&self.action) && self.rows.len() > 1
    }
}

/// An item a row may show: its quality (the colour of the row's bar) and the game's text for its name.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Item {
    pub quality: u8,
    pub name: u32,
}

/// What the game's tables say of all that gives loot.
#[derive(Debug)]
pub struct Gives {
    pub sorts: Vec<Sort>,
    pub items: HashMap<u32, Item>,
    /// The names of all the game's items (its texts): what a name read must not be mistaken for.
    pub names: Vec<u32>,
}

/// One thing in a world, on the map or not.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Thing {
    /// The game's number of it.
    pub id: i64,
    /// Its place in the game's metres.
    pub x: f64,
    pub z: f64,
    pub height: f32,
    /// Gives::sorts.
    pub sort: u16,
}

/// All that gives loot in a world, and which of a map's pins stand for it.
#[derive(Clone, Default)]
pub struct Things {
    pub gives: Option<Arc<Gives>>,
    pub all: Arc<Vec<Thing>>,
    /// (thing, pin of this map), by thing: a dig spot has two, a Wild Hiding Spot beside its own.
    pub pins: Vec<(u32, u32)>,
}

impl Things {
    /// The pins of this map that stand for a thing.
    pub fn pins_of(&self, thing: usize) -> impl Iterator<Item = usize> + '_ {
        let from = self.pins.partition_point(|p| (p.0 as usize) < thing);
        self.pins[from..].iter().take_while(move |p| p.0 as usize == thing).map(|p| p.1 as usize)
    }

    pub fn sort(&self, thing: usize) -> Option<&Sort> {
        self.gives.as_ref()?.sorts.get(self.all.get(thing)?.sort as usize)
    }
}

/// What a setting of the game says of an item from a source: whether it becomes a row of the list.
fn a_row(settings: &V, source: i64, id: i64, item: &V) -> bool {
    let s = at(settings, source);
    // (a currency has a setting of its own; the others have their type's)
    let own = int(item.get("invId")) == Some(0);
    let of_type = format!("type_{}", int(item.get("type")).unwrap_or(-1));
    let said = if own { int(s.get(&format!("item_{id}"))) } else { None }.or_else(|| if own { None } else { int(s.get(&of_type)) }).or_else(|| int(s.get("default")));
    said.is_some_and(|n| n >= 0)
}

/// The items a drop group may give: (item, least), its groups in groups with it.
fn group(groups: &V, id: i64, depth: usize) -> Vec<(i64, i64)> {
    let mut out = vec![];
    for e in vals(at(groups, id)) {
        if let Some(i) = int(e.get("itemId")) {
            out.push((i, int(e.get("dropMinNum")).unwrap_or(0)));
        }
        if let Some(g) = int(e.get("rewardGroupID")).filter(|_| depth < 5) {
            out.extend(group(groups, g, depth + 1));
        }
    }
    out
}

/// What a reward gives: the items that always come, and whether one more is drawn from several. None where the tables
/// on this PC don't say.
fn reward(drops: &V, groups: &V, id: i64) -> Option<(Vec<i64>, bool)> {
    let r = at(drops, id);
    let pairs = |v: &V| -> Vec<(i64, i64)> { vals(v).into_iter().filter_map(|e| Some((int(at(e, 1))?, int(at(e, 2)).unwrap_or(0)))).collect() };
    match int(r.get("dropType"))? {
        // (an item it names with the number 0 does not come: a dig spot's sphere, in one of its ten sorts)
        1 => Some((pairs(r.get("fixedDrop")).into_iter().filter(|p| p.1 > 0).map(|p| p.0).collect(), false)),
        2 => {
            // the game's own preview of it says of most groups that all of it comes
            let shown = pairs(r.get("displayReward"));
            let (mut all, mut more) = (vec![], false);
            for g in vals(r.get("dropParam")).into_iter().filter_map(int) {
                let e = group(groups, g, 0);
                let ids: BTreeSet<i64> = e.iter().map(|x| x.0).collect();
                // (a group of a few different items with Credits is what a plain chest gives, every one of them)
                if e.len() == 1 || ids.len() == 1 || e.iter().all(|x| shown.contains(x)) || (ids.len() == e.len() && ids.contains(&2) && e.len() <= 5) {
                    all.extend(ids);
                } else {
                    more |= !e.is_empty();
                }
            }
            Some((all, more))
        }
        _ => None,
    }
}

/// The table, as it is kept with the game's data: `{ "sorts": [[chest, number, action, by itself, reach, seconds, opening,
/// [items], one more]], "items": [[number, quality, name]], "names": [...] }`, of the sorts that are placed in a world
/// (`placed`: chest or not, number). None where a table can't be read.
pub fn read(pm: &mut PmData, placed: &BTreeSet<(bool, i64)>) -> Option<Value> {
    let chests = pm.table("chest_data").ok()?;
    let gathered = pm.table("collect_item_data").ok()?;
    let drops = pm.table("drop_data").ok()?;
    let groups = pm.table("drop_group_data").ok()?;
    let actions = pm.table("interact_data").ok()?;
    let settings = pm.table("item_batch_notify_side_data").ok()?;
    let items = pm.table("item_data").ok()?;
    let number = |v: &V| v.as_f64().filter(|n| n.is_finite() && *n >= 0.0);
    let quality = |i: i64| int(at(&items, i).get("quality")).unwrap_or(0);
    let (mut sorts, mut used) = (vec![], BTreeMap::new());
    for &(chest, id) in placed {
        let row = at(if chest { &chests } else { &gathered }, id);
        let Some((mut all, more)) = int(row.get("reward")).and_then(|r| reward(&drops, &groups, r)) else { continue };
        let source = if chest { CHESTS } else { GATHERED };
        all.retain(|i| at(&items, *i).as_dict().is_some() && a_row(&settings, source, *i, at(&items, *i)));
        all.sort_by_key(|i| (-quality(*i), *i));
        all.dedup();
        if all.is_empty() {
            continue;
        }
        let action = int(row.get("actionPrototypeId")).unwrap_or(0);
        let a = at(&actions, action);
        let Some(reach) = number(a.get("interactiveDist")) else { continue };
        let itself = int(a.get("actWhenArrive")) == Some(1);
        let seconds = |v: &V| number(v).unwrap_or(0.0).min(LONG);
        for &i in &all {
            used.insert(i, (quality(i), int(at(&items, i).get("itemName")).map_or(0, |t| t & 0xffff_ffff)));
        }
        sorts.push(json!([i64::from(chest), id, action, i64::from(itself), reach, seconds(a.get("actionTime")), seconds(row.get("openingTime")), all, i64::from(more)]));
    }
    let names: BTreeSet<i64> = vals(&items).into_iter().filter_map(|r| int(r.get("itemName"))).map(|t| t & 0xffff_ffff).collect();
    (!sorts.is_empty() && !names.is_empty()).then(|| json!({ "sorts": sorts, "items": used.into_iter().map(|(i, (q, t))| json!([i, q, t])).collect::<Vec<_>>(), "names": names }))
}

impl Gives {
    /// The table as it was kept. None where the game's data was kept without it.
    pub fn of(kept: &Value) -> Option<Gives> {
        let sorts: Vec<Sort> = kept["sorts"].as_array()?.iter().map(|s| {
            Some(Sort {
                chest: s[0].as_i64()? == 1,
                id: s[1].as_i64()?,
                action: s[2].as_i64()?,
                itself: s[3].as_i64()? == 1,
                reach: s[4].as_f64()?,
                takes: s[5].as_f64()?,
                opens: s[6].as_f64()?,
                rows: s[7].as_array()?.iter().filter_map(|i| u32::try_from(i.as_u64()?).ok()).collect(),
                more: s[8].as_i64()? == 1,
            })
        }).collect::<Option<_>>()?;
        let items: HashMap<u32, Item> = kept["items"].as_array()?.iter().filter_map(|i| {
            Some((u32::try_from(i[0].as_u64()?).ok()?, Item { quality: i[1].as_u64()?.min(9) as u8, name: u32::try_from(i[2].as_u64()?).ok()? }))
        }).collect();
        let names = kept["names"].as_array()?.iter().filter_map(|n| u32::try_from(n.as_u64()?).ok()).collect();
        (!sorts.is_empty() && sorts.len() < usize::from(u16::MAX) && sorts.iter().all(|s| s.rows.iter().all(|i| items.contains_key(i)))).then_some(Gives { sorts, items, names })
    }
}

/// All that gives loot in a world's scene, from the game's data as kept (live.rs `read_scene`: what is placed there).
pub fn placed(gives: &Gives, game: &Value, scene: i64) -> Vec<Thing> {
    let sort: HashMap<(bool, i64), u16> = gives.sorts.iter().enumerate().map(|(n, s)| ((s.chest, s.id), n as u16)).collect();
    game["scenes"][scene.to_string()]["things"].as_array().into_iter().flatten().filter_map(|t| {
        let chest = match t[0].as_str()? { "Chest" => true, "CollectItem" => false, _ => return None };
        Some(Thing { id: t[1].as_i64()?, x: t[3].as_f64()?, z: t[4].as_f64()?, height: t[5].as_f64()? as f32, sort: *sort.get(&(chest, t[2].as_i64()?))? })
    }).collect()
}

/// What a pin's thing is, by what the site or this plug-in calls the pin (its key).
#[derive(Debug, PartialEq)]
enum Its {
    /// A plant, an ore, a cap: this number of collect_item_data.
    Sort(i64),
    /// A chest taken by one of these actions.
    Action(&'static [i64]),
    /// This very thing (a page of the Journal).
    Id(i64),
    /// What lies there to be picked up, or in a jar, and gives this item where the pin says which: a chest to the game as well, but
    /// none to open.
    Loose(Option<u32>),
}

fn its(pin: &Pin, kind: &str) -> Option<Its> {
    let (what, _) = pin.key.split_once('@')?;
    let number = |s: &str| s.parse::<i64>().ok();
    if let Some(n) = number(what.strip_prefix("collect:").unwrap_or(what)) {
        return Some(Its::Sort(n));
    }
    if let Some(n) = what.strip_prefix("item:") {
        return Some(Its::Loose(Some(n.parse().ok()?)));
    }
    Some(match what {
        // (the site's pages of the Journal and curios lie there like the rest; its landscapes are nothing to take)
        "source:pick_up" | "journal_writings" | "journal_curio" => Its::Loose(None),
        "journal" => Its::Id(number(pin.key.rsplit_once('_')?.1)?),
        "dig" | "dig_spot" | "source:wild_hiding_spot" => Its::Action(&[DIG]),
        "source:clay_pot" | "source:ornate_clay_pot" => Its::Action(&[POT]),
        "source:hollow_stump" | "source:shell_chest" => Its::Action(&[PICK]),
        w if w.starts_with("chest:") => Its::Action(&OPEN),
        w if w.starts_with("alpha_egg") || w.starts_with("elite_egg") || w.starts_with("event_egg") => Its::Action(&[EGG]),
        // (not the puzzles of that layer: an Amber beside one need not be its own, and those that are go by World::links)
        _ if kind == "Lumin Amber" => Its::Action(&[AMBER]),
        _ => return None,
    })
}

/// Which of a map's pins stand for which thing: each the nearest of its own way of being taken.
pub fn pins(world: &World, things: &[Thing], gives: &Gives) -> Vec<(u32, u32)> {
    let cell = |x: f64, z: f64| ((x / 2.0).floor() as i64, (z / 2.0).floor() as i64);
    let mut there: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    for (n, t) in things.iter().enumerate() {
        there.entry(cell(t.x, t.z)).or_default().push(n);
    }
    let by_id: HashMap<i64, usize> = things.iter().enumerate().map(|(n, t)| (t.id, n)).collect();
    let mut out: Vec<(u32, u32)> = world.pins.iter().enumerate().filter_map(|(i, p)| {
        let its = its(p, world.kinds.get(p.kind).map_or("", |k| &k.name))?;
        let thing = if let Its::Id(id) = its {
            *by_id.get(&id)?
        } else {
            let (x, z) = world.region.to_game((f64::from(p.x), f64::from(p.y)));
            let (cx, cz) = cell(x, z);
            (-1..=1).flat_map(|a| (-1..=1).map(move |b| (cx + a, cz + b))).filter_map(|c| there.get(&c)).flatten().copied().filter(|n| {
                let (t, s) = (&things[*n], &gives.sorts[things[*n].sort as usize]);
                let right = match its {
                    Its::Sort(k) => !s.chest && s.id == k,
                    Its::Action(a) => s.chest && a.contains(&s.action),
                    Its::Loose(item) => s.chest && !OPEN.contains(&s.action) && item.map_or(![DIG, EGG].contains(&s.action), |i| s.rows.contains(&i)),
                    Its::Id(_) => false,
                };
                right && p.height.is_none_or(|h| f64::from((h - t.height).abs()) <= LEVEL)
            }).map(|n| ((things[n].x - x).hypot(things[n].z - z), n)).filter(|t| t.0 <= NEAR).min_by(|a, b| a.0.total_cmp(&b.0))?.1
        };
        Some((thing as u32, i as u32))
    }).collect();
    out.sort_unstable();
    out
}

/// What gives loot in a world, from the game's data as kept, with its map's pins.
pub fn of_world(world: &World, game: &Value, scene: i64) -> Things {
    let Some(gives) = Gives::of(&game["gives"]).map(Arc::new) else { return Things::default() };
    let all = Arc::new(placed(&gives, game, scene));
    let pins = pins(world, &all, &gives);
    Things { gives: Some(gives), all, pins }
}

/// The same for a cave or an upper floor of that world: the same things, with its own map's pins.
pub fn of_floor(floor: &World, top: &Things) -> Things {
    let pins = top.gives.as_ref().map_or(vec![], |g| pins(floor, &top.all, g));
    Things { gives: top.gives.clone(), all: top.all.clone(), pins }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::Kind;

    fn dict(rows: Vec<(V, V)>) -> V {
        V::Dict(rows.into_iter().collect())
    }

    fn fields(f: &[(&str, V)]) -> V {
        dict(f.iter().map(|(k, v)| (V::Str((*k).into()), v.clone())).collect())
    }

    fn row(items: &[(i64, i64)]) -> V {
        dict(items.iter().enumerate().map(|(n, (i, c))| (V::Int(n as i64 + 1), dict(vec![(V::Int(1), V::Int(*i)), (V::Int(2), V::Int(*c)), (V::Int(3), V::Int(1))]))).collect())
    }

    #[test]
    fn a_reward_is_fixed_or_drawn_from_groups() {
        let drops = dict(vec![
            (V::Int(7), fields(&[("dropType", V::Int(1)), ("fixedDrop", row(&[(110001, 2), (150001, 0), (4001065, 8)]))])),
            (V::Int(8), fields(&[("dropType", V::Int(2)), ("dropParam", dict(vec![(V::Int(1), V::Int(1)), (V::Int(2), V::Int(2)), (V::Int(3), V::Int(3))])), ("displayReward", row(&[(2, 2000)]))])),
            (V::Int(9), fields(&[("dropType", V::Int(3))])),
        ]);
        let one = |i: i64, n: i64| fields(&[("itemId", V::Int(i)), ("dropMinNum", V::Int(n)), ("dropMaxNum", V::Int(n))]);
        let list = |l: Vec<V>| dict(l.into_iter().enumerate().map(|(n, v)| (V::Int(n as i64 + 1), v)).collect());
        let groups = dict(vec![
            // Credits and a stone, all of it; one of three swords; a group in a group with one thing in it
            (V::Int(1), list(vec![one(2, 2000), one(540000, 3)])),
            (V::Int(2), list(vec![one(31, 1), one(32, 1), one(33, 1)])),
            (V::Int(3), list(vec![fields(&[("rewardGroupID", V::Int(4))]), fields(&[])])),
            (V::Int(4), list(vec![one(150001, 1), one(150001, 2)])),
        ]);
        assert_eq!(reward(&drops, &groups, 7), Some((vec![110001, 4001065], false)));
        assert_eq!(reward(&drops, &groups, 8), Some((vec![2, 540000, 150001], true)));
        assert_eq!(reward(&drops, &groups, 9), None);
        assert_eq!(reward(&drops, &groups, 10), None);
    }

    #[test]
    fn a_currency_has_a_setting_of_its_own_and_the_rest_their_types() {
        let s = dict(vec![(V::Int(CHESTS), fields(&[("default", V::Int(1)), ("item_1001", V::Int(-1)), ("item_2", V::Int(1)), ("type_18", V::Int(-1))]))]);
        let item = |inv: i64, t: i64| fields(&[("invId", V::Int(inv)), ("type", V::Int(t))]);
        assert!(a_row(&s, CHESTS, 2, &item(0, 99)));
        assert!(!a_row(&s, CHESTS, 1001, &item(0, 99)));
        // (the number of a currency says nothing of a thing in a bag)
        assert!(a_row(&s, CHESTS, 1001, &item(1, 5)));
        assert!(!a_row(&s, CHESTS, 9, &item(3, 18)));
        // a source the settings don't know shows nothing
        assert!(!a_row(&s, GATHERED, 2, &item(0, 99)));
    }

    fn kept() -> Value {
        json!({ "gives": { "sorts": [[1, 11099, 780, 0, 2.5, 1.4, 1.25, [540210, 110001], 0], [1, 11200, 781, 1, 20.0, 0.3, 1.25, [540210, 2, 150001], 0], [0, 14001, 134, 0, 2.0, 0.0, 0.0, [400001], 0], [1, 11042, 174, 1, 1.2, 0.0, 1.0, [540500], 0]],
            "items": [[540210, 4, 1], [110001, 3, 2], [2, 3, 3], [150001, 2, 4], [400001, 1, 5], [540500, 4, 6]], "names": [1, 2, 3, 4, 5, 6] },
            "scenes": { "3000": { "things": [["Chest", 1, 11099, 10.0, 20.0, 5.0, "Dig", 0], ["Chest", 2, 11200, 10.5, 20.0, 5.0, "", 0], ["CollectItem", 3, 14001, 10.2, 20.3, 5.0, "Chamomile", 0],
                ["CollectItem", 4, 14001, 10.2, 20.3, 40.0, "Chamomile", 0], ["Chest", 5, 999, 10.0, 20.0, 5.0, "not in the table", 0], ["Chest", 7, 11042, 50.0, 20.0, 5.0, "Lumin Amber", 0], ["m", 6, 11099, 10.0, 20.0, 5.0, "a mark", 0]] } } })
    }

    #[test]
    fn each_pin_stands_for_the_nearest_thing_of_its_own_way() {
        let r = &crate::world::REGIONS[0];
        let pin = |key: &str, layer: &str, (x, z): (f64, f64), height: Option<f32>| {
            let (ax, ay) = r.to_art((x, z));
            Pin { x: ax as f32, y: ay as f32, layer: layer.into(), icon: 0, kind: 0, key: key.into(), respawn: None, check: None, height, badge: None, rematch: 0, when: vec![] }
        };
        let amber = Kind { id: "ambers|Lumin Amber".into(), name: "Lumin Amber".into(), layer: "ambers".into() };
        let puzzle = Kind { id: "ambers|Lumin Marking".into(), name: "Lumin Marking".into(), layer: "ambers".into() };
        let of = |kind: usize, p: Pin| Pin { kind, ..p };
        let world = World::of(r, vec![pin("source:clay_pot@a", "items", (10.4, 20.0), Some(5.0)), pin("dig@10.0_20.0", "items", (10.3, 20.0), Some(5.0)), pin("source:wild_hiding_spot@b", "items", (10.1, 20.1), None),
            pin("14001@c", "items", (10.2, 20.3), Some(39.0)), pin("14002@d", "items", (10.2, 20.3), None), pin("dig@e", "items", (14.0, 20.0), None), pin("journal@7@3000_2", "misc", (900.0, 900.0), None),
            of(1, pin("current-poi-1@f", "ambers", (50.0, 20.0), None)), of(0, pin("current-poi-2@g", "ambers", (50.3, 20.0), None))], vec![amber, puzzle]);
        let t = of_world(&world, &kept(), 3000);
        assert_eq!(t.all.len(), 5);
        // the pot for its own chest though the dug one is nearer; the dig spot and its hiding spot one thing; the plant of
        // the right floor; nothing for a sort that is not there or a pin 4 m away; a page by the thing's number; the Amber's
        // own pin and not the puzzle's
        assert_eq!(t.pins, vec![(0, 1), (0, 2), (1, 0), (1, 6), (3, 3), (4, 8)]);
        assert_eq!(t.pins_of(0).collect::<Vec<_>>(), vec![1, 2]);
        assert_eq!(t.pins_of(2).count(), 0);
        assert!(t.sort(1).unwrap().pot() && t.sort(0).unwrap().holder() && !t.sort(3).unwrap().holder());
        // what lies there to be picked up: by the item it gives where the pin says which, else the nearest, a jar too; never what is
        // dug up, nor an item that nothing there gives
        let mut loose = kept();
        loose["gives"]["sorts"].as_array_mut().unwrap().extend([json!([1, 19002, 222, 0, 2.0, 0.0, 0.0, [400001], 0]), json!([1, 12124, 25, 0, 2.0, 0.0, 1.25, [540210, 2], 0])]);
        loose["scenes"]["3000"]["things"].as_array_mut().unwrap().extend([json!(["Chest", 8, 19002, 10.3, 20.0, 5.0, "Starine", 0]), json!(["Chest", 9, 12124, 10.6, 20.0, 5.0, "Pick Up", 0])]);
        let world = World::of(r, vec![pin("item:400001@h", "items", (10.6, 20.0), Some(5.0)), pin("source:pick_up@i", "items", (10.6, 20.0), Some(5.0)), pin("item:540500@j", "items", (10.0, 20.0), Some(5.0)),
            pin("journal_writings@k", "misc", (10.3, 20.0), None), pin("journal_landscapes@l", "misc", (10.3, 20.0), None), pin("item:x@m", "items", (10.3, 20.0), None), pin("source:pick_up@n", "items", (10.5, 20.0), None), pin("source:pick_up@o", "items", (9.6, 20.0), None)], vec![]);
        let t = of_world(&world, &loose, 3000);
        assert_eq!(t.pins.iter().map(|(thing, pin)| (t.all[*thing as usize].id, *pin)).collect::<Vec<_>>(), vec![(2, 6), (8, 0), (8, 3), (8, 7), (9, 1)]);
        // data kept without the table: no things, and nothing to go wrong
        assert!(of_world(&world, &json!({}), 3000).all.is_empty());
        let mut broken = kept();
        broken["gives"]["items"][0] = json!([1, 1, 1]);
        assert!(of_world(&world, &broken, 3000).gives.is_none());
    }

    /// By hand: the table of the game installed on this PC beside the one made by another program from a dump of it
    /// (`OW_LOOT`: its folder, kept off this repository; `OW_DATA`: a copy of the plug-in's data folder): every pin's
    /// rows, and the counts.
    #[test]
    #[ignore]
    fn the_installed_games_table_by_hand() {
        let data = std::path::PathBuf::from(std::env::var("OW_DATA").unwrap());
        let began = std::time::Instant::now();
        let game = crate::world::live_spots(&data).expect("the game's data");
        println!("read in {:.0} ms", began.elapsed().as_secs_f64() * 1000.0);
        let size = |v: &Value| v.to_string().len() / 1024;
        println!("kept: {} KB, of it the table {} KB", size(&game), size(&game["gives"]));
        let theirs: Value = serde_json::from_slice(&std::fs::read(std::path::Path::new(&std::env::var("OW_LOOT").unwrap()).join("pins.json")).unwrap()).unwrap();
        for r in &crate::world::REGIONS {
            let Some(world) = crate::world::kept_pins(&data, r) else { continue };
            let t = &world.things;
            let g = t.gives.as_ref().unwrap();
            let mut kinds: BTreeMap<String, [usize; 4]> = BTreeMap::new();
            let mine: HashMap<&str, usize> = t.pins.iter().map(|(n, i)| (world.pins[*i as usize].key.as_str(), *n as usize)).collect();
            for q in theirs[r.name].as_array().into_iter().flatten() {
                let rows: Vec<u32> = q["rows"].as_array().unwrap().iter().map(|x| x[0].as_u64().unwrap() as u32).collect();
                let n = kinds.entry(q["kind"].as_str().unwrap().to_string()).or_default();
                match (rows.is_empty(), mine.get(q["key"].as_str().unwrap())) {
                    (true, None) => {}
                    (true, Some(k)) => { n[3] += 1; println!("   a thing where the other has no rows: {} {:?}", q["key"], t.sort(*k)); }
                    (false, None) => { n[2] += 1; println!("   no thing for {} {} ({} {})", q["kind"], q["key"], q["thing"], q["act"]); }
                    (false, Some(k)) if t.sort(*k).unwrap().rows == rows && q["thing_id"].as_i64().is_none_or(|i| i == t.all[*k].id) => n[0] += 1,
                    (false, Some(k)) => { n[1] += 1; println!("   other rows: {} {} {:?} beside {rows:?}, thing {} beside {}", q["kind"], q["key"], t.sort(*k), t.all[*k].id, q["thing_id"]); }
                }
            }
            println!("{}: {} things of {} sorts, {} items, {} names; {} pins of {} stand for one", r.name, t.all.len(), g.sorts.len(), g.items.len(), g.names.len(), t.pins.len(), world.pins.len());
            for (k, n) in kinds.iter().filter(|k| k.1.iter().sum::<usize>() > 0) {
                println!("   {k}: the same {}, other rows {}, no thing {}, one too many {}", n[0], n[1], n[2], n[3]);
            }
        }
    }
}
