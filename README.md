# Idyll Helper

A live map of Aniimo's open world over the game, as an [aLogs](https://github.com/AniiLogs/aLogs) plug-in: where you are,
which way you face, and the pins of the [AniiLogs interactive map](https://aniilogs.app/explorer/) around you. Breezy
Plains, Whisperwake Isles and Astra.

> Unofficial fan tool, not affiliated with or endorsed by Pawprint Studio. Map art and icons come from the game and
> belong to their owners.

**Install:** aLogs › General Settings › Plug-ins › Approved plug-ins › Idyll Helper › Install. Its switch is in aLogs' sidebar, its
options on its own page there. The map starts at the lower left of the game, as large as suits your screen. Move the map shows
it over the game to be dragged; in the game it can be dragged any time the cursor shows (Alt). A frame round it shows that
it can: pull one of its corners to resize it, as you would a window, and drag it anywhere else to move it. Scroll on it to
zoom, Shift and scroll to resize it. Restore default settings (More tab) puts it back where it started, with all other
settings as they came; what you picked to collect stays.

**On the game's full map (M)** the same pins show where you look, dragged and zoomed with it, with the same switches and
the right-click menu. They show only once the part of the world on screen is found for sure, never under the game's
own buttons, and only where the game's map shows nothing of its own: a chest, a Lumin or a Transporter the game already
draws there is left to its icon (it draws most of them only when zoomed close in, so the pins step back as you zoom in
and come back as you zoom out). *Show pins on it too* on the plug-in's Map tab turns them off.

## Collection

Choose what to collect on the plug-in's page (chests, ambers, eggs, a plant, an Aniimo: anything with a pin) and it takes you
from one to the next: a ring or an arrow on the map, the way there around cliffs and water with its length, and the next few after it. Press `]` in the game when
you have it and `[` to skip it, each when you are next to it (both can be changed). A one-time find you
marked gets a check mark on the map, or comes off it if you'd rather (*Keep when collected*, Pins tab). Things whose respawn
time is in the game's files turn grey instead, and get their colour back when it has passed; the route leaves them out until then. What comes back with the server's day or week does so at 4:00 there.
A plant or loose thing whose time nobody knows is grey until you stand by it and the game offers it again; anything else like that until you unmark it, or press **Start over** if it's on your route. With **Sync with my checklist on aniilogs.app** on (it is), one-time finds you mark
here are marked on the site for the character you play, and the other way round (aLogs 0.1.42 or newer).

## What it reads, writes and sends

- **Reads:** the minimap, and the game's full map when it is open (its coordinates put the map right; its picture says
  where to draw the pins on it), in the picture of the game aLogs already takes (its shared capture), and the game's own text log,
  to know when you change worlds. Never the game's memory or network traffic, and it never presses anything.
- **Looks at, while it runs:** your keys, mouse and controller: for its shortcuts, for what you pick up, and to move the pins
  with the game's full map. What you press is never kept or sent; its own log only notes what came of it (something marked
  or skipped, the map moved).
- **Reads, when you enter a space:** the bundle of scenes the game's log names for it, in the game's installed files, to know
  which world it is before the loading screen ends. It is only read.
- **Reads, while it follows you:** the ground in the game's installed files (`AssetsExtra\Voxel`), to lead you around cliffs
  and water and to tell what lies above or below you. They are only read.
- **Writes:** its own data folder (`%LOCALAPPDATA%\aLogs\plugin-data\overworld-map`): settings, status, what you
  marked collected (`done.json`), and the maps it got (with their pixels and key points, `art.bgr` and `keys.bin`, made
  ready once).
  aLogs' updates don't touch that folder or the installed plug-in.
- **Gets from the internet:** each world's map and pins from the AniiLogs website, the first time you are there and when the
  site has a newer one. Nothing about you is sent, but for one thing you can switch off: the pins you mark collected go to
  your own checklist on aniilogs.app. aLogs sends them with your sign-in, which this plug-in never sees.

Pins show where things can be, not which of them are there right now: a picture of the minimap can't tell.

Where the pins lie comes from the game installed (its `pmdata.bin`), read again by itself after a game update: chests,
gatherables, dig spots, eggs, Lumin Ambers, Markings and puzzles, travel points, Sanctums, field-boss and other marks,
cave entrances, overworld rewards and Aniimo. The website's lists still say how each is filed (its legend, icon and
checklist id) and keep the kinds the game's rows can't say (seasonal Prismana, field-boss rewards, area pins).

The Journey Journal's Writings, Landscapes and Curio are pinned where the game gives them (Explore: "Journal: ..."):
the chest that holds the page's item, or the place of the quest that gives or unlocks it (a Landscape taken at one
thing of the world: that thing's place). They are on the website's checklist too, like the other pins. Each has the picture the game's own Journal shows for it (a Curio's and a
Writing's item, a Landscape's picture in a frame), read out of your installed game and kept on your PC. They lie under the pins the game's own map has, and a page given at another
pin's very place (an Alpha's quest gives one where the Alpha is) is a small mark on that pin's upper left.

## How it works

| Part | Does | Shares |
| --- | --- | --- |
| `mapcoord.rs` | the coordinates the game's full map shows | Windows' text reader, through Sanctum Helper |
| `fullmap.rs` | which part of the world the game's full map shows: looked for all over the art (the picture made very small, then key points), then followed as it is dragged or zoomed to any zoom, the zoom itself set right by how the picture's parts lie; our own pins left out of the picture (a copy of the screen has them); nothing drawn unless the picture's parts agree on the view and the art there looks like it; and which pins the game's map shows itself (the picture's colour off the art's at the pin), which are not drawn | Sanctum Helper's key points (ORB) and phase correlation |
| `follow.rs` | 30 pictures of the minimap a second, the world, the arrow; each load-in timed in `log.txt` | aLogs' shared capture and log reader; Sanctum Helper's arrow reader |
| `part.rs` | the parts of the game's picture read seldom (the prompts, the full map's coordinates, the full map itself at a quarter of its size at 4K), each through a reader of its own, so that the minimap alone is copied 30 times a second | aLogs' shared capture |
| `surface.rs` | the map's picture handed to its window through one kept bitmap (0.4 to 0.6 ms a frame at 4K where a new bitmap each frame took 1.0 to 1.5) | |
| `cost.rs` | what the plug-in costs: each thread's processor time by kind of work, the pictures asked for, the memory held, one line of `log.txt` a minute | |
| `pictures.rs` | the Journal pages' own pictures out of the installed game's bundles (64 of them in 1.2 s, once a build of the game), kept small in the data folder | aLogs' reader of the game's bundles |
| `proof.rs` | for a problem report: every decision as a line of `log.txt` (turned over to `log.txt.1` at 1.5 MB), and, only while aLogs' Diagnostic mode is on, the minimap as it was when the place was lost or refused and the game's full map when our pins could not be lined up with it, the newest 10 in `report\` | aLogs' Diagnostic mode switch |
| `scenes.rs` | which world a space is, from the bundle of scenes the game's log names for it | aLogs' reader of the game's bundles |
| `track.rs` | following from picture to picture, the whole map asked now and then | |
| `prompt.rs` | what the player picks up: the game's prompt gone after the pick-up button, however fast, marked once, and not at all where the pictures leave it open; `prompt/plays.rs`, a made-up player, counts what that catches, misses and gets wrong (`cargo test --release plays::table -- --ignored --nocapture`) | aLogs' shared capture |
| `trail.rs` | where the player was these last seconds: what tells of a pickup comes late | |
| `place.rs` | the place on the map: about 1 ms when following with the camera's way, 0.1 to 0.2 s for a search of a whole world | Sanctum Helper's picture library |
| `route.rs` | collecting: a short way through the nearest (nearest next, then shortened), what is done | |
| `ground.rs` | the way over the ground to the target: A* on 2 m cells, easy walking first, climbing and swimming at a price | finding the game's folder |
| `sync.rs` | the marks and the player's checklist as one | aLogs' checklist service |
| `draw.rs` | the map over the game, up to 60 frames a second (about 1 ms each at 4K), none while nothing moves; a turn of the wheel, and each step of a corner pulled (about 7 ms at 4K), shown in the same frame | aLogs' overlay window |
| `world.rs` | the maps and pins from the website, kept on the PC | the website's map data |
| `live.rs` | the pins where the installed game puts them: each site pin at its game row's place, gone ones out, new ones in, the checklist ids the site's | the game's data tables, through aLogs' reader |
| `journal.rs` | the Journey Journal's pages where the open world gives them: a chest, a quest's place | the game's data tables, through aLogs' reader |

More frames never mean more pictures of the game: the map glides between the places read, on a critically damped spring, as
[Genshin-helper](https://github.com/tuanminh26596/Genshin-helper)'s radar does (MIT; the idea and its formula, not its code).

### How you are found

The minimap is the map's art at 70% strength with an even veil over it, the same by day and night, in rain and in every
world, and the white view cone on it is always the same picture. So the art's own colours are worked back from the minimap,
the cone taken off, and you are where the art differs least: by about 2 grey levels of 255 at the right place in 4K, by 5 or
more anywhere else.

A place counts only when it **holds**: the art must fit worse a few pixels away, whichever way, and no stretch of road or
coast close by may fit as well. That is what tells a right place from a wrong one (a wrong one fits no worse next door),
and it is asked of every look while you are followed, not only when you are found. Where it fails, over open sea or sky
and along a single straight edge, the game's minimap shows nothing to tell where you are, and the map hides until it
does: a place is drawn for a fifth of a second after the picture it was read from and no longer. Fog, a quest's circle or
a tracked path over part of the minimap: the whole map is then searched slice by slice of the minimap, so what is covered
spoils its own slices only.

The plug-in's `log.txt` (in its data folder, on your PC only) keeps numbers for looking into a wrong place afterwards:
what each search of the whole map said, each jump of the place shown, and the coordinates of the game's own map (M)
against the place it had, with a count of how often they were more than 6 m apart. Places in the game's metres; no
names, nothing of your account, no pictures.

`src/measure.rs` measures it by hand: `OW_DATA=<data folder> OW_WORLD=0 OW_COUNT=1000 cargo test --release whole_world -- --ignored
--nocapture` draws minimaps as the game does at places all over a world and looks for them, `margins` does so with every
third one from another world (which must never be found) and writes what each search said, for choosing the limits,
`rides` follows made-up rides with teleports and counts what would be drawn, `nothing_to_see` says how much of each world
shows nothing, and `pictures` places real ones (`OW_PICTURES`). `OW_SET` picks other places and rides: the limits were
chosen on sets 0 to 2 and checked on set 9. What matters most is that none is found wrong.

## Building

`cargo build --release`, `cargo test --release`. `overworld-map --data data --try 30` follows for 30 seconds and prints what it
reads, with no map over the game. The tests marked "by hand" time a frame.

Raise `version` in `plugin.json`, add its patch notes to `CHANGELOG.md` and merge: the workflow publishes the release, and aLogs offers it to everyone who has the
plug-in.

## License

The code is under the [MIT License](LICENSE). The game's art isn't covered by it.
