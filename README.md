# Overworld Map

A live map of Aniimo's open world over the game, as an [aLogs](https://github.com/AniiLogs/aLogs) plug-in: where you are,
which way you face, and the pins of the [AniiLogs interactive map](https://aniilogs.app/explorer/) around you. Breezy
Plains, Whisperwake Isles and Astra.

> Unofficial fan tool, not affiliated with or endorsed by Pawprint Studio. Map art and icons come from the game and
> belong to their owners.

**Install:** aLogs › General Settings › Plug-ins › Overworld Map › Install. Its switch is in aLogs' sidebar, its options on its own
page there, under Settings. Move the map shows it over the game to be dragged; in the game it can be dragged any time the
cursor shows (Alt). Scroll on it to zoom, Shift and scroll to resize it.

## Collecting

Choose what to collect on the plug-in's page (chests, ambers, eggs, a plant, an Aniimo: anything with a pin) and it takes you
from one to the next: a ring or an arrow on the map, the way there around cliffs and water with its length, and the next few after it. Press `]` in the game when
you have it and `[` to skip it (both can be changed). What you marked stays off the map; things whose respawn time is in the
game's files come back by themselves when it has passed. With **Sync with my checklist on aniilogs.app** on (it is), one-time finds you mark
here are marked on the site for the character you play, and the other way round (aLogs 0.1.42 or newer).

## What it reads, writes and sends

- **Reads:** the minimap, and the coordinates on the game's full map when it is open (the map is put right by them), in the picture of the game aLogs already takes (its shared capture), and the game's own text log,
  to know when you change worlds. Never the game's memory or network traffic, and it never presses anything. While you are
  collecting, it watches its two keys (only with the map following you in the game).
- **Reads, while you collect:** the ground in the game's installed files (`AssetsExtra\Voxel`), to lead you around cliffs and
  water. They are only read.
- **Writes:** its own data folder (`%LOCALAPPDATA%\aLogs\plugin-data\overworld-map`): settings, status, what you
  marked collected (`done.json`), and the maps it got.
  aLogs' updates don't touch that folder or the installed plug-in.
- **Gets from the internet:** each world's map and pins from the AniiLogs website, the first time you are there and when the
  site has a newer one. Nothing about you is sent, but for one thing you can switch off: the pins you mark collected go to
  your own checklist on aniilogs.app. aLogs sends them with your sign-in, which this plug-in never sees.

Pins show where things can be, not which of them are there right now: a picture of the minimap can't tell.

## How it works

| Part | Does | Shares |
| --- | --- | --- |
| `mapcoord.rs` | the coordinates the game's full map shows | Windows' text reader, through Sanctum Helper |
| `follow.rs` | 30 pictures of the minimap a second, the world, the arrow | aLogs' shared capture and log reader; Sanctum Helper's arrow reader |
| `track.rs` | following from picture to picture, the whole map asked now and then | |
| `place.rs` | the place on the map: about 1 ms when following with the camera's way, 0.1 to 0.2 s for a search of a whole world | Sanctum Helper's picture library |
| `route.rs` | collecting: a short way through the nearest (nearest next, then shortened), what is done | |
| `ground.rs` | the way over the ground to the target: A* on 2 m cells, easy walking first, climbing and swimming at a price | finding the game's folder |
| `sync.rs` | the marks and the player's checklist as one | aLogs' checklist service |
| `draw.rs` | the map over the game, up to 60 frames a second (about 1 ms each at 4K), none while nothing moves | aLogs' overlay window |
| `world.rs` | the maps and pins from the website, kept on the PC | the website's map data |

More frames never mean more pictures of the game: the map glides between the places read, on a critically damped spring, as
[Genshin-helper](https://github.com/tuanminh26596/Genshin-helper)'s radar does (MIT; the idea and its formula, not its code).

### How you are found

The minimap is the map's art at 70% strength with an even veil over it, the same by day and night, in rain and in every
world, and the white view cone on it is always the same picture. So the art's own colours are worked back from the minimap,
the cone taken off, and you are where the art differs least: by about 2 grey levels of 255 at the right place in 4K, by 5 or
more anywhere else. Over open sea or sky the game's minimap shows nothing to go by; the map hides there until it does.

`src/measure.rs` measures it by hand: `OW_DATA=<data folder> OW_WORLD=0 OW_COUNT=1000 cargo test --release whole_world -- --ignored
--nocapture` draws minimaps as the game does at places all over a world and looks for them, `rides` follows made-up rides with
teleports, and `pictures` places real ones (`OW_PICTURES`). What matters most is that none is found wrong.

## Building

`cargo build --release`, `cargo test --release`. `overworld-map --data data --try 30` follows for 30 seconds and prints what it
reads, with no map over the game. The tests marked "by hand" time a frame.

Raise `version` in `plugin.json` and merge: the workflow publishes the release, and aLogs offers it to everyone who has the
plug-in.

## License

The code is under the [MIT License](LICENSE). The game's art isn't covered by it.
