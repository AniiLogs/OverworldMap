//! The Journey Journal's entries (Writings, Landscapes, Curio) where the open world gives them, from the game's own
//! tables, so each can be a pin tied to its entry.
//!
//! The journal (knowledge_total_data: part, category, list, page) names each page in knowledge_index_data: a Curio
//! page is an item (type 1); a Writings or Landscapes page an item viewer (type 2), or a picture (type 4). What
//! unlocks a page, as the game's tables say:
//! - an item: a Curio's own; a Writing's is the item whose use shows its viewer (item_effect_data.eventId, a
//!   showContent event of that viewer). A book's later pages come with its first.
//! - a `knowledgeUnlock` event (sys_event_data, its context the quest that fires it) or custom trigger (on a
//!   QUEST_STATE): a quest done.
//!
//! An item comes from a drop (drop_data) that a chest gives (chest_data.reward: its Chest entities are the places) or a
//! quest rewards (quest_reward), or a quest's `getItem` event. A quest is placed where its first objective is (a
//! spawner, a sandbox, a dialogue's NPC or level item, a chest, the thing of the world whose doing sets the variable
//! the quest waits for: `variables_set`) or its first entity (Quest.quest_entity_data), its
//! sub-quests in turn, else its parent's.
//!
//! Not placed: Landscapes' item-viewer pages (Astra, Idyll, Vein, Aniimo, Twine), which the story unlocks as it goes,
//! and what no table ties to a place (a dialogue's choice, a quest whose objectives have no place).

use alogs_pyval::Value as V;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

/// The journal's parts, by its main type (1, 2, 3); the game's names (KNOWLEDGE_ENTER_BOOK, _PIC, _ITEM).
pub const PARTS: [&str; 3] = ["Writings", "Landscapes", "Curio"];

static NONE: V = V::None;

/// An int however a table writes it (an int, a float, a string of either).
pub(crate) fn int(v: &V) -> Option<i64> {
    match v {
        V::Str(s) => s.trim().parse::<i64>().ok().or_else(|| s.trim().parse::<f64>().ok().filter(|f| f.fract() == 0.0).map(|f| f as i64)),
        V::Float(f) if f.fract() != 0.0 => None,
        _ => alogs_pyval::py_int(v),
    }
}

/// `v[i]`, its key an int or (a table read from JSON) a string.
///
/// aLogs' reader (as of 087a6dd and 683bc16) can read a dict of one numeric key, such as a quest's objectives
/// `{101: ...}`, as `{"<a stray string>": ..., 1: null}` (its key sets found by a byte scan: _private's
/// findings/reader-fixes.md, bug 2). Asked for a key it doesn't have, such a dict gives its one value.
pub(crate) fn at(v: &V, i: i64) -> &V {
    let Some(d) = v.as_dict() else { return &NONE };
    if let Some(x) = d.get(&V::Int(i)).or_else(|| d.get_str(&i.to_string())) {
        return x;
    }
    let e: Vec<(&V, &V)> = d.iter().collect();
    match e[..] {
        [(V::Str(_), x), (V::Int(1), V::None)] => x,
        _ => &NONE,
    }
}

/// A dict's rows with an int key (a table's rows; its other keys, such as "name", left out).
fn rows(v: &V) -> impl Iterator<Item = (i64, &V)> {
    v.as_dict().into_iter().flat_map(|d| d.iter()).filter_map(|(k, v)| Some((int(k)?, v)))
}

/// What a field holds: a dict's or a list's values in order, a single value, or none.
pub(crate) fn vals(v: &V) -> Vec<&V> {
    match v {
        V::Dict(d) => d.values().collect(),
        V::List(l) => l.iter().collect(),
        V::None => vec![],
        v => vec![v],
    }
}

fn ints(v: &V) -> Vec<i64> {
    vals(v).into_iter().filter_map(int).collect()
}

/// A place in the game: `(scene, id, x, z, height)`, id the row that is there (an entity, a spawner, a sandbox...).
type Place = (i64, i64, f64, f64, f64);

fn place_of(scene: i64, id: i64, row: &V) -> Option<Place> {
    let p = row.get("position");
    let n = |i| at(p, i).as_f64();
    Some((scene, id, n(1)?, n(3)?, n(2)?))
}

/// The custom variables a script of a world's scene (a row of `Scene.<world>.scene_graph_data`) sets when something is
/// done with one thing there: each SetCustomVariableNode whose way back along the script's flow meets the listener of
/// exactly one entity (a ListenerEventNode, its eventParams.staticId), with that entity. Three of Breezy Plains'
/// Landscapes are given this way: each by a quest nobody sees that waits for such a variable, set at one thing of a
/// sandbox (three of them there, and a fourth variable once all three are done, which has no one place).
fn variables_set(graph: &V) -> Vec<(i64, i64)> {
    let nodes = graph.get("nodes");
    let mut before: HashMap<i64, Vec<i64>> = HashMap::new();
    for c in vals(graph.get("connections")) {
        if let (false, Some(from), Some(to)) = (c.get("isValuePort").truthy(), int(c.get("sourceNode")), int(c.get("targetNode"))) {
            before.entry(to).or_default().push(from);
        }
    }
    let mut out = Vec::new();
    for (id, n) in rows(nodes) {
        let (Some("SetCustomVariableNode"), Some(variable)) = (n.get("className").as_str(), int(n.get("Variable"))) else { continue };
        let (mut seen, mut now, mut things) = (HashSet::from([id]), vec![id], BTreeSet::new());
        // (as far back as a script goes from a listener to what it sets: 4 or 5 nodes in the three known)
        for _ in 0..16 {
            let mut next = Vec::new();
            for from in now.iter().flat_map(|n| before.get(n).into_iter().flatten()).copied() {
                if !seen.insert(from) {
                    continue;
                }
                let node = at(nodes, from);
                match (node.get("className").as_str(), int(node.get("eventParams").get("staticId"))) {
                    (Some("ListenerEventNode"), Some(thing)) => { things.insert(thing); }
                    _ => next.push(from),
                }
            }
            now = next;
        }
        if things.len() == 1 {
            out.extend(things.into_iter().map(|t| (variable, t)));
        }
    }
    out
}

/// How a page is found: `how` "chest" or "quest", `quest` the quest (0 for a chest).
#[derive(Clone, Debug, PartialEq)]
pub struct Find {
    pub part: usize,
    pub page: i64,
    pub how: &'static str,
    pub quest: i64,
    pub place: Place,
    /// The page's picture as the game's Journal shows it (pictures.rs `name_of`): a Curio's and a Writing's is its
    /// item's (item_data.icon), a Landscape's the picture itself (knowledge_assets_data.resLink).
    pub picture: Option<String>,
}

/// Every journal page the open world gives, with where (one Find a place; a page a chest gives in several places has
/// several). `table` reads one of the game's tables by name (None where it can't); `scenes` the worlds read.
pub fn finds(table: &mut dyn FnMut(&str) -> Option<V>, scenes: &[i64]) -> Vec<Find> {
    let mut get = |name: &str| table(name).unwrap_or(V::None);
    // 1. the pages: (part, list, page)
    let total = get("knowledge_total_data");
    let index = get("knowledge_index_data");
    let mut pages: Vec<(usize, i64, i64)> = Vec::new();
    for (main, cats) in rows(&total) {
        let Some(part) = usize::try_from(main - 1).ok().filter(|p| *p < PARTS.len()) else { continue };
        for (_, lists) in rows(cats) {
            for (list, ps) in rows(lists) {
                for (page, _) in rows(ps) {
                    pages.push((part, list, page));
                }
            }
        }
    }
    let kind_of = |page: i64| { let r = at(&index, page); (int(r.get("type")).unwrap_or(0), int(r.get("id"))) };
    // the journal itself unread (aLogs' reader decodes a row of numeric and named keys as null): its pages from the
    // index, by what each is (an item: Curio; a picture: Landscapes; a viewer: Writings, or the story's own page, told
    // apart below), a book being a page's id but its last two digits
    let whole = !pages.is_empty();
    if !whole {
        for (page, _) in rows(&index) {
            let part = match kind_of(page).0 {
                1 => 2,
                4 => 1,
                2 => 0,
                _ => continue,
            };
            pages.push((part, page / 100, page));
        }
        // a viewer in a Curio's book (113102, "Ripples of Kindness", beside Azureville Horn): not a page of its own
        let curio_books: HashSet<i64> = pages.iter().filter(|p| p.0 == 2).map(|p| p.1).collect();
        pages.retain(|p| p.0 != 0 || !curio_books.contains(&p.1));
    }
    // 2. a viewer's showContent events, and the items whose use fires one
    let events = get("sys_event_data");
    let mut shows: HashMap<i64, Vec<i64>> = HashMap::new();
    let mut unlocks: HashMap<i64, Vec<i64>> = HashMap::new();
    let mut gives: HashMap<i64, Vec<i64>> = HashMap::new();
    for (id, e) in rows(&events) {
        let param = vals(e.get("eventParam"));
        let quest = int(at(e.get("context"), 1));
        match e.get("eventType").as_str() {
            Some("showContent") => {
                if let Some(v) = param.first().and_then(|v| int(v)) {
                    shows.entry(v).or_default().push(id);
                }
            }
            Some("knowledgeUnlock") => {
                for p in param.iter().flat_map(|v| if v.as_dict().is_some() { ints(v) } else { int(v).into_iter().collect() }) {
                    unlocks.entry(p).or_default().extend(quest);
                }
            }
            Some("getItem" | "getReward") => {
                for v in param.iter().flat_map(|v| if v.as_dict().is_some() { ints(v) } else { int(v).into_iter().collect() }) {
                    gives.entry(v).or_default().extend(quest);
                }
            }
            _ => {}
        }
    }
    let mut used_by: HashMap<i64, Vec<i64>> = HashMap::new();
    for (item, e) in rows(&get("item_effect_data")) {
        for ev in ints(e.get("eventId")) {
            used_by.entry(ev).or_default().push(item);
        }
    }
    // custom triggers: on a quest done (QUEST_STATE), pages unlocked
    let mut trigger_quests: HashMap<i64, Vec<i64>> = HashMap::new();
    for (_, t) in rows(&get("custom_trigger_data")) {
        let quests: Vec<i64> = vals(t.get("condition")).into_iter().filter(|c| at(c, 1).as_str() == Some("QUEST_STATE")).filter_map(|c| int(at(c, 2))).collect();
        for ev in vals(t.get("event")).into_iter().filter(|ev| at(ev, 1).as_str() == Some("knowledgeUnlock")) {
            let p = at(ev, 2);
            for page in if p.as_dict().is_some() { ints(p) } else { int(p).into_iter().collect() } {
                trigger_quests.entry(page).or_default().extend(&quests);
            }
        }
    }
    // each page's items: its own (Curio), the one that shows its viewer (Writings); a book's later pages take its first's
    let mut items_of: BTreeMap<i64, Vec<i64>> = BTreeMap::new();
    for &(_, _, page) in &pages {
        let (kind, id) = kind_of(page);
        let items: Vec<i64> = match (kind, id) {
            (1, Some(item)) => vec![item],
            (2, Some(viewer)) => shows.get(&viewer).into_iter().flatten().flat_map(|ev| used_by.get(ev).into_iter().flatten().copied()).collect(),
            _ => vec![],
        };
        items_of.insert(page, items);
    }
    let mut book: HashMap<(usize, i64), Vec<i64>> = HashMap::new();
    for &(part, list, page) in &pages {
        book.entry((part, list)).or_default().extend(items_of[&page].iter().copied());
    }
    let wanted: HashSet<i64> = items_of.values().flatten().copied().chain(book.values().flatten().copied()).collect();
    // each page's picture: its item's (a book's later pages their book's first item's), or the picture it is
    let (item_data, assets) = (get("item_data"), get("knowledge_assets_data"));
    let list_of: HashMap<i64, (usize, i64)> = pages.iter().map(|&(part, list, page)| (page, (part, list))).collect();
    let picture_of = |page: i64| -> Option<String> {
        let written = match kind_of(page).0 {
            4 => at(&assets, page).get("resLink").as_str().map(str::to_string),
            _ => items_of.get(&page).into_iter().flatten().chain(list_of.get(&page).and_then(|l| book.get(l)).into_iter().flatten())
                .find_map(|item| at(&item_data, *item).get("icon").as_str().map(str::to_string)),
        };
        written.as_deref().and_then(crate::pictures::name_of)
    };
    // 3. the drops that give them, the chests and quests that give the drops
    let mut drops_of: HashMap<i64, Vec<i64>> = HashMap::new();
    for (drop, d) in rows(&get("drop_data")) {
        for f in ["fixedDrop", "displayReward", "randomDrop"] {
            for r in vals(d.get(f)) {
                if let Some(item) = int(at(r, 1)).filter(|i| wanted.contains(i)) {
                    let l = drops_of.entry(item).or_default();
                    if !l.contains(&drop) {
                        l.push(drop);
                    }
                }
            }
        }
    }
    let wanted_drops: HashSet<i64> = drops_of.values().flatten().copied().collect();
    let mut chests_of: HashMap<i64, Vec<i64>> = HashMap::new();
    for (chest, c) in rows(&get("chest_data")) {
        for d in ints(c.get("reward")).into_iter().filter(|d| wanted_drops.contains(d)) {
            chests_of.entry(d).or_default().push(chest);
        }
    }
    let mut quests_of: HashMap<i64, Vec<i64>> = HashMap::new();
    for (k, r) in rows(&get("quest_reward")) {
        if let Some(d) = int(r.get("rewardId")).filter(|d| wanted_drops.contains(d)) {
            quests_of.entry(d).or_default().push(int(r.get("questId")).unwrap_or(k));
        }
    }
    let chest_types: HashSet<i64> = chests_of.values().flatten().copied().collect();
    // 4. the worlds: chests of those types, and every place a quest may name
    let mut chest_at: HashMap<i64, Vec<Place>> = HashMap::new();
    let (mut entity, mut spawner, mut sandbox) = (HashMap::new(), HashMap::new(), HashMap::new());
    let mut npc_at: HashMap<i64, Vec<Place>> = HashMap::new();
    let mut graph_at: HashMap<i64, Vec<Place>> = HashMap::new();
    // a custom variable -> the one thing of a world whose doing sets it (variables_set)
    let mut set_at: HashMap<i64, BTreeSet<i64>> = HashMap::new();
    for &scene in scenes {
        for (_, graph) in rows(&get(&format!("Scene.{scene}.scene_graph_data"))) {
            for (variable, thing) in variables_set(graph) {
                set_at.entry(variable).or_default().insert(thing);
            }
        }
        for (id, e) in rows(&get(&format!("Scene.{scene}.scene_entity_data"))) {
            let Some(p) = place_of(scene, id, e) else { continue };
            let sort = int(e.get("idInType")).unwrap_or(0);
            match e.get("subType").as_str() {
                Some("Chest") if chest_types.contains(&sort) => chest_at.entry(sort).or_default().push(p),
                Some("Puppet") => npc_at.entry(sort).or_default().push(p),
                _ => {}
            }
            entity.insert(id, p);
        }
        for (id, s) in rows(&get(&format!("Scene.{scene}.scene_spawner_data"))) {
            if let Some(p) = place_of(scene, id, s) {
                spawner.insert(id, p);
            }
        }
        for (id, s) in rows(&get(&format!("Scene.{scene}.scene_sandbox_data"))) {
            if let Some(p) = place_of(scene, id, s) {
                sandbox.insert(id, p);
            }
            // a dialogue a level item of the sandbox starts, where it stands
            for li in vals(s.get("levelItems")) {
                for c in vals(li.get("componentsInfo")) {
                    if let (Some(g), Some(p)) = (int(c.get("dialogueGraphId")), place_of(scene, int(li.get("id")).unwrap_or(0), li)) {
                        graph_at.entry(g).or_default().push(p);
                    }
                }
            }
        }
    }
    // a dialogue an NPC's menu plays (npc_func_config_data: the NPC's id, its functions' events)
    let mut graph_of_event: HashMap<i64, i64> = HashMap::new();
    for (id, e) in rows(&events) {
        if e.get("eventType").as_str().is_some_and(|t| t.starts_with("playDialogueGraph") || t.starts_with("dialogueGraphTeleport"))
            && let Some(g) = vals(e.get("eventParam")).first().and_then(|v| int(v))
        {
            graph_of_event.insert(id, g);
        }
    }
    for (npc, f) in rows(&get("npc_func_config_data")) {
        for func in vals(f.get("npcFunc")) {
            for ev in ints(at(func, 4)) {
                if let (Some(g), Some(at)) = (graph_of_event.get(&ev), npc_at.get(&npc)) {
                    graph_at.entry(*g).or_default().extend(at.iter().copied());
                }
            }
        }
    }
    let quests = get("Quest.quest_base");
    let quest_ents = get("Quest.quest_entity_data");
    // a quest's places, in order: its objectives', its entities', its sub-quests'
    fn places(q: i64, depth: u32, quests: &V, quest_ents: &V, look: &dyn Fn(&str, i64) -> Vec<Place>, out: &mut Vec<Place>) {
        let v = at(quests, q);
        if v.is_none() || depth > 8 {
            return;
        }
        for oid in ints(v.get("objectivesIDs")) {
            let o = at(v.get("objectives"), oid);
            if let Some(pf) = int(o.get("pathfindingID")) {
                out.extend(look("spawner", pf));
            }
            let pv = o.get("paramVals");
            let Some(arg) = int(at(pv, 2)) else { continue };
            match at(pv, 1).as_str().unwrap_or("") {
                "SPAWNER_DONE" | "SPAWNER_DEATH" => out.extend(look("spawner", arg)),
                "SANDBOX_QUEST_EVENT" | "TRIGGER_SANDBOX_SUCCESS" | "TRIGGER_TARGET_SANDBOX_PHASE" => out.extend(look("sandbox", arg)),
                "OPEN_CHEST_BY_STATICID" => out.extend(look("entity", arg)),
                "UNLOCK_DIALOGUE_GRAPH" => out.extend(look("graph", arg)),
                "CHECK_CUSTOM_VARIABLE" => out.extend(look("variable", arg)),
                _ => {}
            }
        }
        for r in vals(at(quest_ents, q)) {
            if let Some(s) = int(r.get("staticId")) {
                out.extend(look("entity", s));
            }
        }
        for sq in ints(v.get("subQuests").get("all")) {
            places(sq, depth + 1, quests, quest_ents, look, out);
        }
    }
    let look = |what: &str, id: i64| -> Vec<Place> {
        match what {
            "spawner" => spawner.get(&id).copied().into_iter().collect(),
            "sandbox" => sandbox.get(&id).copied().into_iter().collect(),
            "entity" => entity.get(&id).copied().into_iter().collect(),
            // only where one thing sets it: the place it is taken at
            "variable" => set_at.get(&id).filter(|things| things.len() == 1).and_then(|things| entity.get(things.iter().next()?)).copied().into_iter().collect(),
            _ => graph_at.get(&id).cloned().unwrap_or_default(),
        }
    };
    // where a quest is: its first place, else its parent's
    let quest_place = |q: i64| -> Option<Place> {
        let mut out = Vec::new();
        places(q, 0, &quests, &quest_ents, &look, &mut out);
        if out.is_empty()
            && let Some(parent) = int(at(&quests, q).get("parentQuest"))
        {
            places(parent, 0, &quests, &quest_ents, &look, &mut out);
        }
        out.first().copied()
    };
    let is_quest = |q: i64| !at(&quests, q).is_none();
    // 5. each page: the chests that give its items, else the first quest that has a place
    let mut out = Vec::new();
    for &(part, list, page) in &pages {
        let (kind, _) = kind_of(page);
        // the story's encyclopedia pages (Landscapes' viewers): unlocked as the story goes, nowhere in particular
        if part == 1 && kind == 2 {
            continue;
        }
        let own = &items_of[&page];
        let items: Vec<i64> = if own.is_empty() { book.get(&(part, list)).cloned().unwrap_or_default() } else { own.clone() };
        // a viewer no item shows and no quest's event unlocks: a story page (with the journal unread, Landscapes' own
        // are told from Writings so; with it, no Writing is one)
        if kind == 2 && items.is_empty() && !unlocks.contains_key(&page) {
            continue;
        }
        let mut chests: Vec<Place> = Vec::new();
        let mut qs: Vec<i64> = Vec::new();
        for item in &items {
            for d in drops_of.get(item).into_iter().flatten() {
                for c in chests_of.get(d).into_iter().flatten() {
                    for p in chest_at.get(c).into_iter().flatten() {
                        if !chests.contains(p) {
                            chests.push(*p);
                        }
                    }
                }
                qs.extend(quests_of.get(d).into_iter().flatten());
                // a drop of a quest's own id with no other giver: that quest's
                if !chests_of.contains_key(d) && !quests_of.contains_key(d) && is_quest(*d) {
                    qs.push(*d);
                }
            }
            qs.extend(gives.get(item).into_iter().flatten());
        }
        qs.extend(unlocks.get(&page).into_iter().flatten());
        if qs.is_empty() || !unlocks.contains_key(&page) {
            qs.extend(trigger_quests.get(&page).into_iter().flatten());
        }
        if !chests.is_empty() {
            out.extend(chests.into_iter().map(|place| Find { part, page, how: "chest", quest: 0, place, picture: picture_of(page) }));
            continue;
        }
        if let Some((q, place)) = qs.into_iter().filter(|q| is_quest(*q)).find_map(|q| Some((q, quest_place(q)?))) {
            out.push(Find { part, page, how: "quest", quest: q, place, picture: picture_of(page) });
        }
    }
    out
}

/// The finds as kept with the game's data (live_spots): one row a part and place, its pages together,
/// `[part, how, scene, id, x, z, height, [pages], quest, picture]`: the picture its first page's that has one.
pub fn rows_of(finds: &[Find]) -> Vec<Value> {
    /// Part, how, scene, row.
    type At<'a> = (usize, &'a str, i64, i64);
    let round = |v: f64| (v * 100.0).round() / 100.0;
    let mut by: BTreeMap<At, (Place, BTreeSet<i64>, i64)> = BTreeMap::new();
    let mut pictures: HashMap<i64, &str> = HashMap::new();
    for f in finds {
        let e = by.entry((f.part, f.how, f.place.0, f.place.1)).or_insert((f.place, BTreeSet::new(), f.quest));
        e.1.insert(f.page);
        if let Some(p) = &f.picture {
            pictures.insert(f.page, p);
        }
    }
    by.into_iter().map(|((part, how, scene, id), (p, pages, quest))| {
        let picture = pages.iter().find_map(|page| pictures.get(page));
        json!([PARTS[part], how, scene, id, round(p.2), round(p.3), round(p.4), pages, quest, picture])
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(j: Value) -> V {
        V::from_json(&j)
    }

    /// A Writing's item comes in a chest; a Curio is a quest's reward, the quest placed by its objective's spawner; a
    /// Landscape picture by the quest whose event unlocks it; a story page isn't placed.
    #[test]
    fn pages_are_found_where_the_game_gives_them() {
        let tables: HashMap<&str, V> = HashMap::from([
            ("knowledge_total_data", v(json!({ "1": { "5006": { "1001": { "100": { "pageId": 1 }, "101": { "pageId": 2 }, "name": 5 }, "sort": 3 } },
                "2": { "5003": { "1002": { "200": { "pageId": 1 } } }, "5022": { "1003": { "201": { "pageId": 1 } } }, "5023": { "1005": { "202": { "pageId": 1 } } } },
                "3": { "5005": { "1004": { "300": { "pageId": 1 } } } } }))),
            ("knowledge_index_data", v(json!({ "100": { "id": 14, "type": 2 }, "101": { "id": 15, "type": 2 }, "200": { "type": 4 }, "201": { "id": 300, "type": 2 }, "202": { "type": 4 }, "300": { "id": 913120, "type": 1 } }))),
            ("item_viewer_data", v(json!({}))),
            ("item_data", v(json!({ "913064": { "icon": "$UI_Item_913064.png" }, "913120": { "icon": "$ui_item_400001.png" } }))),
            ("knowledge_assets_data", v(json!({ "200": { "resLink": "$UI_Img_ItemView_Mural01.png", "resType": 1 } }))),
            ("sys_event_data", v(json!({ "80118": { "eventParam": { "1": 14 }, "eventType": "showContent" },
                "9": { "context": { "1": 7000 }, "eventParam": { "1": 200 }, "eventType": "knowledgeUnlock" },
                "10": { "context": { "1": 8000 }, "eventParam": { "1": 202 }, "eventType": "knowledgeUnlock" } }))),
            // a Landscape taken at one thing of the world: its quest waits for a variable the scene's script sets there
            ("Scene.3000.scene_graph_data", v(json!({ "500": { "graphId": 500, "isSandbox": true,
                "connections": { "1": { "isValuePort": false, "sourceNode": 0, "targetNode": 1 }, "2": { "isValuePort": false, "sourceNode": 1, "targetNode": 2 },
                    "3": { "isValuePort": false, "sourceNode": 0, "targetNode": 4 }, "4": { "isValuePort": false, "sourceNode": 3, "targetNode": 4 }, "5": { "isValuePort": true, "sourceNode": 3, "targetNode": 2 } },
                "nodes": { "0": { "className": "ListenerEventNode", "eventParams": { "specialState": 111, "staticId": 77 } }, "1": { "className": "ServerFlowSplit" },
                    "2": { "className": "SetCustomVariableNode", "Variable": 1049 }, "3": { "className": "ListenerEventNode", "eventParams": { "specialState": 111, "staticId": 78 } },
                    "4": { "className": "SetCustomVariableNode", "Variable": 1057 } } } }))),
            ("item_effect_data", v(json!({ "913064": { "eventId": 80118, "id": 913064 } }))),
            ("custom_trigger_data", v(json!({ "600001.0": { "condition": { "1": { "1": "QUEST_STATE", "2": 7000, "4": ">=", "5": 2 } }, "event": { "1": { "1": "knowledgeUnlock", "2": { "1": 201 } } } } }))),
            ("drop_data", v(json!({ "14012": { "fixedDrop": { "1": { "1": 913064, "2": 1, "3": 1 } } }, "3502147": { "fixedDrop": { "1": { "1": 913120, "2": 1 } } } }))),
            ("chest_data", v(json!({ "14012": { "reward": 14012 } }))),
            ("quest_reward", v(json!({ "3502147": { "questId": 3502147, "rewardId": 3502147 } }))),
            ("Quest.quest_base", v(json!({ "3502147": { "id": 3502147, "objectives": { "101": { "pathfindingID": 55 } }, "objectivesIDs": { "1": 101 } },
                "7000": { "id": 7000, "subQuests": { "all": { "1": 7001 } } }, "7001": { "id": 7001, "parentQuest": 7000 },
                "8000": { "id": 8000, "objectives": { "101": { "paramVals": { "1": "CHECK_CUSTOM_VARIABLE", "2": 1049, "4": ">=", "5": 1 } } }, "objectivesIDs": { "1": 101 }, "visible": false } }))),
            ("Quest.quest_entity_data", v(json!({ "7001": { "1": { "staticId": 77 } } }))),
            ("Scene.3000.scene_entity_data", v(json!({ "88286088": { "subType": "Chest", "idInType": 14012, "position": { "1": -978.53, "2": 94.5, "3": 1147.14 } },
                "77": { "subType": "Puppet", "idInType": 5, "position": { "1": 1.0, "2": 2.0, "3": 3.0 } } }))),
            ("Scene.3000.scene_spawner_data", v(json!({ "55": { "position": { "1": 10.0, "2": 20.0, "3": 30.0 } } }))),
        ]);
        let f = finds(&mut |t| tables.get(t).cloned(), &[3000]);
        let got: Vec<(i64, &str, i64, i64)> = f.iter().map(|f| (f.page, f.how, f.place.1, f.quest)).collect();
        assert_eq!(got, [(100, "chest", 88286088, 0), (101, "chest", 88286088, 0), (200, "quest", 77, 7000), (202, "quest", 77, 8000), (300, "quest", 55, 3502147)]);
        // the script's variables: 1049 set at thing 77 alone (the value port from 78 is no way of the flow); 1057 once
        // both are done, which is no one place
        assert_eq!(variables_set(at(&tables["Scene.3000.scene_graph_data"], 500)), [(1049, 77)]);
        assert_eq!((f[0].place.2, f[0].place.3, f[0].place.4), (-978.53, 1147.14, 94.5));
        let rows = rows_of(&f);
        // each with its picture: a Writing's and a Curio's their item's (a book's second page its book's), a
        // Landscape's the picture itself
        assert_eq!(f.iter().map(|f| f.picture.as_deref()).collect::<Vec<_>>(), [Some("ui_item_913064"), Some("ui_item_913064"), Some("ui_img_itemview_mural01"), None, Some("ui_item_400001")]);
        assert_eq!(rows[0], json!(["Writings", "chest", 3000, 88286088, -978.53, 1147.14, 94.5, [100, 101], 0, "ui_item_913064"]));
        assert_eq!(rows.len(), 3);
        // the journal's own table unread: the same, from the index
        assert_eq!(finds(&mut |t| (t != "knowledge_total_data").then(|| tables.get(t).cloned()).flatten(), &[3000]), f);
    }

    fn show(f: &[Find]) {
        let mut by: BTreeMap<(&str, &str, i64), BTreeSet<i64>> = BTreeMap::new();
        for x in f {
            by.entry((PARTS[x.part], x.how, x.place.0)).or_default().insert(x.page);
        }
        for (k, v) in &by {
            println!("{k:?}: {} pages", v.len());
        }
        for r in rows_of(f) {
            println!("{r}");
        }
    }

    /// By hand (`OW_DUMP` a folder of the game's tables as JSON, `<name>.json`): how many pages of each part are placed,
    /// and how.
    #[test]
    #[ignore]
    fn journal_from_a_dump() {
        let dir = std::path::PathBuf::from(std::env::var("OW_DUMP").unwrap());
        let mut read = |t: &str| -> Option<V> { std::fs::read(dir.join(format!("{t}.json"))).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()).map(|j| V::from_json(&j)) };
        let t0 = std::time::Instant::now();
        let f = finds(&mut read, &[3000, 3003]);
        println!("{} finds in {} ms", f.len(), t0.elapsed().as_millis());
        show(&f);
    }

    /// By hand (`OW_DUMP`): with the journal's own table unread, as aLogs' reader gives it, the pages placed are the
    /// same, but for pages the journal doesn't list.
    #[test]
    #[ignore]
    fn journal_unread_is_the_same() {
        let dir = std::path::PathBuf::from(std::env::var("OW_DUMP").unwrap());
        let mut read = |t: &str| -> Option<V> { std::fs::read(dir.join(format!("{t}.json"))).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()).map(|j| V::from_json(&j)) };
        let whole = finds(&mut read, &[3000, 3003]);
        let mut read2 = |t: &str| if t == "knowledge_total_data" { None } else { read(t) };
        let fallback = finds(&mut read2, &[3000, 3003]);
        let key = |f: &Find| (f.page, f.how, f.place.1, f.quest);
        let a: BTreeSet<_> = whole.iter().map(key).collect();
        let b: BTreeSet<_> = fallback.iter().map(key).collect();
        println!("whole {}, unread {}; only whole {:?}; only unread {:?}", a.len(), b.len(), a.difference(&b).collect::<Vec<_>>(), b.difference(&a).collect::<Vec<_>>());
        assert_eq!(a, b);
    }

    /// By hand: the same from the game installed here, as live_spots reads it.
    #[test]
    #[ignore]
    fn journal_from_the_game() {
        let pm = alogs_gamedata::gamedata::find_game_data(Some(&crate::follow::player_log())).unwrap();
        let mut d = alogs_gamedata::pmdata::PmData::open(&pm).unwrap();
        let t0 = std::time::Instant::now();
        let f = finds(&mut |t| d.table(t).ok(), &[3000, 3003, 501]);
        println!("{} finds in {} ms", f.len(), t0.elapsed().as_millis());
        show(&f);
    }
}

#[cfg(test)]
mod tables_by_hand {
    /// By hand: the tables journal.rs reads, as the game installed here gives them (rows, or the reader's error).
    #[test]
    #[ignore]
    fn journal_tables() {
        let pm = alogs_gamedata::gamedata::find_game_data(Some(&crate::follow::player_log())).unwrap();
        let mut d = alogs_gamedata::pmdata::PmData::open(&pm).unwrap();
        for t in ["knowledge_total_data", "knowledge_index_data", "sys_event_data", "item_effect_data", "custom_trigger_data", "drop_data", "chest_data", "quest_reward",
            "Quest.quest_base", "Quest.quest_entity_data", "npc_func_config_data", "Scene.3000.scene_entity_data", "Scene.3000.scene_spawner_data", "Scene.3000.scene_sandbox_data",
            "Scene.3003.scene_entity_data", "Scene.3003.scene_spawner_data", "Scene.3003.scene_sandbox_data"] {
            match d.table(t) {
                Ok(v) => println!("{t}: {} rows {}", v.as_dict().map_or(0, |x| x.len()), v.as_dict().and_then(|x| x.iter().next()).map(|(k, v)| format!("{k:?} {}", v.json_dumps().chars().take(160).collect::<String>())).unwrap_or_default()),
                Err(e) => println!("{t}: {e}"),
            }
        }
    }
}

#[cfg(test)]
mod rows_by_hand {
    /// By hand (`OW_ROWS` "table:key,table:key"): rows as the game installed here gives them.
    #[test]
    #[ignore]
    fn journal_rows() {
        let pm = alogs_gamedata::gamedata::find_game_data(Some(&crate::follow::player_log())).unwrap();
        let mut d = alogs_gamedata::pmdata::PmData::open(&pm).unwrap();
        for tk in std::env::var("OW_ROWS").unwrap().split(',') {
            let (t, k) = tk.split_once(':').unwrap();
            let v = d.table(t).unwrap();
            println!("{t}[{k}] = {}", super::at(&v, k.parse().unwrap()).json_dumps());
        }
    }
}
