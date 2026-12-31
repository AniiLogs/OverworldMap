# Idyll Helper: patch notes

Each `## x.y.z` section is that version's patch notes: aLogs shows them (General Settings › Plug-ins › Patch notes), and
the build puts them on the GitHub release. Write for players: what is different for them, not how it was done. Newest
first; group under **New**, **Improved** and **Fixed**. The build fails when plugin.json's version has no section.

## 0.5.27

### Fixed
- **The game's "Other" filter with a controller:** switching it off on the full map now hides Idyll Helper's pins there with a controller too. Until now that only worked with mouse and keyboard.
- **Pins that moved a little with your stick:** while you pushed the full map with a controller, the pins trailed behind it or ran a little ahead, and slid back when you let go. How quickly the map follows your stick is different each time you play. Idyll Helper now measures that and puts the pins where the map really is.
- **Pins that slid away while the map stood still:** if you used the stick to go through the filters at the bottom of the map or to choose another area, the pins went along for a moment. Now they stay in their places. Only if you push the stick in the very moment you get there can they still twitch once.

## 0.5.26

### Improved
- **Less work for your PC while you drag the full map with the mouse:** Idyll Helper now usually searches the map at most 8 times a second while you drag it, as it already does with a controller. Before, it started the next search as soon as the last one was done. The pins go with your mouse, so they stay just as exact.

### Fixed
- **Pins that zoomed when the map didn't:** if you turned the mouse wheel while dragging the full map, or grabbed the map while it was still zooming, the pins jumped away from their places for a moment. The game doesn't zoom while you drag, and now the pins don't either.

## 0.5.25

### Improved
- **Less work for your PC while you move the full map:** your graphics card now draws the pins, so there's almost nothing left for the processor to do for them. Finding where the map is takes less than half the work it did. On a 4K screen, Idyll Helper also reads smaller pictures of the map, and with a controller it searches the map about half as often.
- **Windows 11 with a controller:** Idyll Helper now checks where the map is just as often as on Windows 10, so the pins can follow your stick as closely there.

### Fixed
- **Pins that still jumped or trailed when you moved the full map with a controller:** the game puts its own icons on the map a moment after a place comes into view. Idyll Helper looked too early, took many of them for missing, and was then surprised each time the map stopped at one. It now looks again until it's sure. It also knows which icons the game shows at each zoom, which helps most when you are zoomed far out and move from one region to the next, and at the zooms in between that only a controller stops at. And it notices much sooner when the map stops at something it doesn't know, such as a marker of your own; the pins may still jump a little there.
- **Pins far off after zooming with a controller:** when you zoomed and pushed the map at the same time, the pins could end up hundreds of pixels off and take half a second to come back. They now stay much closer to the map while it zooms, and are back in their places sooner.
- **Pins off to one side as the map opens:** if you opened the full map while still walking with the stick, the pins slid away for a moment, and were late on your next push. They now come up in their places, also when you push the map as soon as it's open.
- **Missing pins with the map zoomed all the way out:** some chests and other things had no pin there, because the bare map was taken for one of the game's own icons.
- **Right icons after you change region:** a pin could have the icon of something else until Idyll Helper was started again.

## 0.5.24

### Fixed
- **Pins still jumped when you moved the full map with a controller:** about once a second the game stops its map for a moment, as one of its own icons comes to the middle of the screen. Idyll Helper only noticed after the pins had run on, so they jumped back and forth. It now knows where the map will stop, and the pins stop and go with it. At an icon Idyll Helper doesn't know, they can still jump for a moment.

## 0.5.23

### Fixed
- **Steady pins when you move the full map with a controller:** pushing the map with the left stick made the pins jump back and forth. The game's map stops for a moment near its own icons, and the pins now wait for it there instead of jumping. Idyll Helper also learns how fast the map really moves on your PC, so the pins can still be a little off on the first push after it starts.

## 0.5.22

### New
- **More of what comes back can be marked:** Starines and other loose things can be marked now. Red Caps, Vein Abundance and others that come back no longer count as found once: marked, they turn grey, the route leaves them out, and they aren't on your checklist. Plants you marked before this version have their colours again.
- **When they get their colours back:** plants and loose things without a known time do when you stand by them and the game offers them again. After the map's next data update, Starfrost Gifts and Celebration Giftboxes return at 4:00 server time each day, and Catch Abnormal Aniimo and Gather Abnormal Gatherable, which then no longer count as found once either, at 4:00 on Mondays. For others, such as Omega Aniimo, the game doesn't say when: they stay grey until you unmark them, or press Start over if they're on your route.
- **A word when the small map is in the way:** if it covers the game's list of what you just picked up, Idyll Helper can't read that list to mark your pickups. The Map tab now tells you so, and what to do about it.

### Improved
- **Right times for plants:** nearly 300 plants on Breezy Plains and Whisperwake Isles were listed as back after 60 seconds, which was wrong. Those with a time of their own in the game's files now have it (between 3 and 15 minutes), and the others stay grey until you see them again.
- **Loose things are known by what they give:** bottles, jars to pick up, curios and pages lying about. The game's list of pickups can now mark the ones you find once, and no longer takes a Starine for something else nearby.
- **Your height next to cliffs:** at the foot of a cliff the map often took you to be on top of it. That happens less often now, and fewer arrows are wrong when you stand on a ledge or under an arch. Right under a cliff, the arrow on a pin above you can still be missing.

### Fixed
- **Two of the same plant side by side,** picked up while running past: neither was marked. Now one is.
- **No mark for the wrong thing for a moment:** when you picked up something with another thing's prompt under it, that other one could be marked for a blink.
- **Fewer wrong marks from the game's list of pickups:** a number such as x61 could be read as x6 over bright ground, a moment's freeze of the game could count one pickup twice, and a mark made by you or by a prompt could lead to a second one on the thing next to it.
- **Marks that waited for the website** now go up without you having to open the world they're in. Those in caves still wait until you go there.

## 0.5.21

### New
- **What you picked up turns grey until it's back:** plants, ore and everything else that comes back used to get a green check mark, or disappear if you had switched off *Keep when collected*. Now it stays on both maps, grey and dim, and gets its colours back when it's there again. The route leaves it out until then. What you pick up in a cave or on an upper floor turns grey on the big map too. *Keep when collected* is now only for things you find once.
- **Resize the map by its corners:** pull any corner of the small map, as you would with a window. The opposite corner stays where it is. It works in the game while you hold Alt, and after Move the map on the Map tab. A green frame shows when you can.
- **More loose things on the map, with the Items pins on:** Starine, Large Starine, Charstone, Ferric Charstone, Mutant Truffle and Mint on Breezy Plains, and Zephyr Coins, Pennywisp Caps and dozens of other pick-ups on Whisperwake Isles. The ones your game lets you take only once, such as bottles and Mutant Truffles, can be marked as collected. The others can't.
- **Says why nothing was marked:** if you press the shortcut and nothing can be marked, a few words under the small map tell you why, in the game's language. You also see them the first time you pick up something that can't be marked.

### Improved
- **Fewer missed pickups:** some plants and ore stayed unmarked although you had picked them up. The map now also goes by the game's own list of what you just picked up, at the lower left. It marks something only when it can't have been anything else. You can switch this off on the Collection tab.
- **Clay pots mark themselves:** break one, and the map marks it as soon as the game shows what was in it. Shells, stumps, dig spots and eggs are marked this way too when their prompt was missed. A few words under the small map say what was marked, and *Undo* on the Collection tab takes it back.
- **Long names count too:** the game shrinks a name that is too long for its prompt, or puts it on two lines, and the map didn't recognize it then. That's why Pearl-Strung Blossom, for one, never marked itself.

### Fixed
- **One pickup no longer marks two things:** if you picked something up and also pressed the shortcut to mark it as collected, the next one of its kind nearby could be marked too. Now both count as one, whichever comes first. Pressed right after a pickup, the shortcut takes a second or so to act, because the map first looks whether the pickup marks itself.
- **The small map stays exactly where you put it:** on a 4K screen it could shift by a pixel or two just after you let go of it.
- **Clicking the small map no longer moves it:** at the very bottom of the screen, where the words under it push it up, a click could leave it a little higher.
- **Every turn of the mouse wheel counts:** when you zoomed or resized the small map in short steps, one of them was now and then undone a moment later.
- **No more blink of the small map on Windows 10** when Pickup Feed starts or closes, or when the map comes back after a loading screen.
- **Letting go of the small map always works:** if a loading screen came up while you were dragging it, it could stick to the mouse afterwards. It now stays where you had it, also when you let go of Alt first.
- **Your checklist on the website gets only what the map lists as found once:** plants, ore and everything else listed as coming back are marked on the map alone, and events that run on more than one date can't be ticked any more. A few pins, such as Catch Abnormal Aniimo and Starfrost Gifts, still count as found once until the map's data is updated. Marks that were made while you weren't signed in are checked for this too before they go up.
- **Caves and the checklist:** what you collect in a cave or on an upper floor is now the same find on the website as on the big map. 42 finds in caves had an entry of their own there, so ticking one didn't tick the other. What you've already ticked still counts.
- **Undoing a mark no longer unticks something else on the website:** that could happen with a mark made while you weren't signed in, after switching characters, or when the game's prompt turned out to be for something else.
- **Things marked before the website listed them,** such as coin bottles and Mutant Truffles, are added to your checklist once it does.
- **The route stays on its target when the map changes:** when an event began or ended, or new map data came in, it could lead to something else, and in rare cases the plug-in stopped.
- **Your marks are safe if another program is using their file:** if it couldn't be read as the plug-in started, the map looked empty, and your next mark could overwrite all the earlier ones.
- **The words under the small map are there on 1440p screens too:** what marks the thing you're at was never shown on them.
- **12 Dig Spots on Whisperwake Isles are gone from the map:** there was never anything to dig up at them. The 119 real ones are still there.

## 0.5.20

### Improved
- **The small map starts larger, and in a better place.** If you've never moved or resized it, it moves there once, by itself. One you placed or resized yourself stays as it is.
- **Loot messages have moved to a plug-in of their own, Pickup Feed.** The option for them on the Map tab is gone; get Pickup Feed in aLogs to keep seeing them. It works without Idyll Helper too.
- **Made to work with Pickup Feed on Windows 10:** while Pickup Feed is running, the map is left out of screenshots and recordings, so it can read the messages behind the map. Without Pickup Feed the map shows in them as before.
- **Less marking and skipping by accident:** both shortcuts now work only when you're next to the thing and the game's minimap is showing, so not in menus or on the full map. The buttons on the Collection tab still work from anywhere.
- **New default controller shortcuts:** press up on the D-pad twice to mark as collected, and down twice to skip. The game still switches Aniimo or scrolls its list with those presses. They were on the sticks' buttons, tapped and then held. Any you had chosen yourself stay as they are.

### Fixed
- **Fast pickups count:** if you tapped the pick-up button again and again, took something the moment its prompt came up, or took several things in a row, some pins stayed on the map. Now that happens far less: with plants, dig spots, chests and eggs, on foot or riding, with F or on a controller.
- **Fewer wrong marks from picking up:** walking off just before you pressed the button, breaking off a dig or a chest, or starting a talk beside a plant could mark something you never took. Now it hardly ever does, and if a prompt comes back, its mark goes by itself. Of two different things side by side, the one you took is marked, also when you chose the lower one in the list.
- **Pins jumping on the full map with a controller:** when you moved the map with the stick, our pins came after it late and slid on past it when you let go. They now move with the map as you push the stick, as they already did with the mouse, and stay up while you zoom with the right stick.
- **The small map's Opacity setting** was forgotten as soon as the map moved. It now holds.
- **Ultrawide (21:9) screens:** the map now follows you, and what you pick up with F is marked. Before, it looked for the game's minimap in the wrong place.
- **Your progress** on the Collection tab stayed at 0% while collected pins were kept on the map. It now counts what you've collected.
- **Shortcut keys** such as Page Up or Tab are now called by their names on the Collection tab too, not by a number.

## 0.5.19

### New
- **Loot messages beside the map:** when the map covers what the game says you picked up ("Voxel Coin x4"), a new option on the Map tab shows a copy right next to the map. It is read from the picture on your screen; nothing in the game is changed. On Windows 10 the map is left out of screenshots and recordings while this is on.
- **The café lights up in Astra:** while its Star-Crossed Tea Party is on, its ground is golden on the small map, as on the game's full map.

## 0.5.18

### New
- **Hide our pins from inside the game:** turn on the new option on the Map tab, and the "Other" button at the bottom of the game's full map shows or hides our pins there. Switch off Custom Mark in the game's own filter first, and the button changes nothing else.

## 0.5.17

### New
- **Performance setting:** on the More tab, choose Lighter, Balanced or Faster. Automatic, the default, picks what suits your PC and does less while your PC is busy.

### Improved
- **Pins are there as the full map opens:** they now come up while the map is still fading in. The plug-in remembers the zoom you left the map at, also after a restart.
- **A shorter Aniimo list:** on the Collection tab, an Aniimo's forms are now together under its name. Tick the name to pick them all, or open it to pick one form. Alphas and Omegas are marked as such, where some only had the Aniimo's name before.
- **A Wild Hiding Spot and its Dig Spot count as one:** they're the same spot, so marking one marks the other, on your checklist too. If you had only one of them marked, both now show as collected.
- **Less work for your PC when nothing is going on:** keeping track of your marks, your route and this page takes about two thirds less work while nothing changes, such as when the game is closed or you're in a menu.
- **Marking is quicker:** a shortcut, a pickup or a right-click on a pin now counts right away, instead of up to a tenth of a second later.
- **New icons after a game update show by themselves:** pins get them as soon as they're read from your game, without loading the map again.
- **Teleporting to a Bloom Branch marks it:** you can only teleport to one you've unlocked, so it's marked as completed for you. It follows the setting for reading the game's green check marks.

### Fixed
- **High processor use with the full map open:** the plug-in kept working out where the map is many times a second, even while it stood still, which used more than a whole processor core. It now does that about once a second, and more often only while the map moves.
- **Pins gone for a moment after zooming the full map:** zooming to where the game's icons crowd the map could leave it without pins for two seconds or more.
- **Pins stay when you click an icon on the full map:** the game slides its map to that icon, and over plain ground with many icons on it our pins could disappear for several seconds. They're now back in about half a second.
- **Quicker pins on Astra's map zoomed all the way out:** the first time you opened it that way, the pins could take a second or more longer than on other maps.
- **The small map stays while you move:** where the game's minimap shows too little for a moment, our map could blink off and on as you walked or rode. It now stays, unless a menu or a loading screen comes up.
- **Pins go when you switch to another world's map:** now and then they stayed for up to a second after the old map had faded out.
- **Pins stay with another window over the map:** a chat or meter window covering part of the full map could make our pins blink.
- **Quick taps count:** picking something up with a very short tap of F could go unnoticed, so its pin stayed on the map.
- **Much less reading from your disk after a game update:** to find a few map icons, 0.5.16 read through every file of the game in the background, and started over if you closed it too soon. It now looks only where the game keeps its icons, which takes about a second.

## 0.5.16

### Improved
- **Shorter lists:** on the Collection tab, Lumin, Eggs, Items, Explore, Travel and Aniimo are now lists you open and close. They start closed, show how many you've picked, and stay the way you leave them. A search opens the lists that have a match.
- **It knows better how high up you are:** what the game offers you to pick up now says which level you're on, even when the same thing also lies above or below you. It goes by the nearest match and by what you've already collected.
- **The right one is marked when you pick something up:** with two of a kind above each other, Idyll Helper now takes the one on your level.

### Fixed
- **Icons that didn't match the game:** Wild Hiding Spots looked like chests, Elite Pathfinders wore the rematch icon from the start, and a few plants and activities had old pictures. Map icons now come from your installed game, so they stay right after its updates. The first time, they change once the map is loaded again.

## 0.5.15

### New
- **Pickups are marked in all 13 of the game's languages:** what you pick up is now recognised whichever language Aniimo is set to, not only in English. If you change the game's language while playing, Idyll Helper follows.
- **Limited-time events are on the map:** pins such as Vein Abundance, Resonance Fantasia, Starfrost Gifts and event eggs now show while their event runs, and leave the map by themselves when it ends. They were left out before. A gift box you marked is back the next day, as in the game.

### Fixed
- **The small map in Astra's "Guess That Aniimo" and other set-apart places:** it could stay away in places the game treats as a space of their own, such as the new quiz stage. It now shows the map of the world they're in.

## 0.5.14

### New
- **What you already have marks itself:** open the game's full map and everything it shows with a green check mark (chests, Ambers, Pathfinders, Sanctums and more) is marked for you, on your checklist too. Move the map around to pick up the rest. One *Undo* takes back a whole batch. It's the *Read the game's green check marks* switch on the Collection tab.
- **More ways to press a shortcut:** hold it, press it 2, 3 or 4 times, or tap it and then hold it, on the keyboard and on a controller. Buttons the game uses work too this way. Choose it on the Shortcuts tab.
- **Keep Pathfinders you can rematch on the map:** on the Pins tab, choose the Elites you can fight endlessly, or everyone with a rematch. They stay on the map and can't be marked as completed. What you marked before is kept in case you change your mind.

### Improved
- **The small map comes back faster after a teleport:** it now checks the place you clicked on the game's map first, then every Transporter and where you were last, as soon as the game's minimap is back.
- **The map and its pins go away when the game's do:** on a loading screen, in a menu, or when you close the full map, instead of staying a moment longer.
- **New default controller shortcuts, without LB, RB or the Xbox button:** tap the left stick's button, then press it again and hold to mark. The right stick's button skips. If you had chosen your own buttons, they stay as they are.

### Fixed
- **Breezy Plains and Whisperwake Isles on the full map:** pins of the one you're not in now show what you've completed there, and right-clicking them marks them.
- **The Shortcuts tab in a wide or full-screen window:** boxes no longer spill out of their cards.

## 0.5.13

### New
- **Get lost marks back:** if something is marked on your PC but missing from your checklist, the Collection tab says so. One click adds it.

### Improved
- **Less work for your PC while a menu is open:** Idyll Helper no longer keeps searching a menu for the full map.

### Fixed
- **What you mark while sync is off or you're signed out is no longer forgotten:** it's added to your checklist once sync is back.
- **The small map no longer blinks as you open the full map:** it went off, came back and went off again.

## 0.5.12

### New
- **See how far you are:** the Collection tab shows a bar for each kind of thing you collect only once in the world you're in, such as Lumin and Explore, and one for everything together.
- **Clear your route in one click:** *Clear all* takes everything off it.

### Improved
- **Clearer menus:** the long Settings tab is now four short ones: Map, Pins, Shortcuts and More. What a kind of pin does is in one table, *Show* and *Keep when collected* side by side, and the texts are shorter.
- **The page uses the whole window:** cards sit side by side when there's room, and what the map is doing stays in sight on every tab.
- **Alphas and Omegas look as they do on the game's own map:** the Aniimo in a diamond with horns, red for an Alpha and pale for an Omega, instead of a plain portrait with a badge.
- **Dragging the full map from ground without pins to ground with them no longer makes the pins come in late and jump.**
- **Maps load about 40% faster again,** most of all Breezy Plains with its thousands of pins.

### Fixed
- **Pins no longer snap away and back when you drag the full map fast past its edge:** the game's map waits there until the mouse has come all the way back, and now the pins do too.

## 0.5.11

### New
- **Build every map in one go:** *Build Maps* in the settings downloads and prepares every area's map and caves, usually in well under a minute, so nothing has to load the first time you go there. It uses most of your PC's power until it's done. Afterwards the button says *Rebuild Maps*, for when a map looks wrong. It's optional, and maps still update by themselves.

### Improved
- **Everything loads in under half a second:** opening the full map, switching it to another area and back, teleporting, entering a cave and turning Idyll Helper on. Pins used to take up to 2.5 seconds to show on Astra's map. The very first map to load, and the first one after a game update, can still take a few seconds.
- **Areas you haven't been to yet are downloaded ahead of time,** so their maps are ready when you get there. The first download is also much faster: a few seconds instead of up to a minute for Breezy Plains and its caves.
- **Pins find the full map even when another window covers part of it.**
- **Pins follow the full map more steadily while you drag it.**
- **Pins stay on while you zoom the full map,** and grow and shrink with it, instead of disappearing until it stops. This works on Astra's map too.
- **The map comes up in about a third of a second when you turn Idyll Helper on,** if you're still where it last saw you.

### Fixed
- **Pins stay put when the full map doesn't move:** dragging across the game's buttons and lists, against the edge of an area's map, or with the right or middle mouse button, no longer slides them off their places.
- **Some pins were missing near the bottom of the full map,** mostly chests beside water.

## 0.5.10

### New
- **Mark what you're at with a shortcut,** with or without a route: ] on the keyboard, or hold RB and press the Xbox button on a controller. The keyboard one can have Shift, Ctrl or Alt held too.
- **Shortcuts have their own place in the settings:** set *Mark as collected or completed* and *Skip for now* for the keyboard, a controller or both, each with something to hold or with nothing. Skipping is now RT and the Xbox button on a controller. LB + Xbox can't be chosen, because it opens Steam's menu.
- **The shortcut shows under the map when you're at something you can mark,** for the controller or the keyboard, whichever you used last, with the controller's buttons as icons. You can turn it off.
- **See what a game update added,** even when it wasn't announced: after an update, a *New in the game* list on the Map tab shows new kinds of things, more of what was already there, and what was removed.
- **Pins on every area's map, wherever you are:** open Breezy Plains, Whisperwake Isles or Astra on the full map while you're somewhere else, and its pins show there too. Pins also slide in and out with the map as you drag it, instead of appearing in batches near the edges.

### Improved
- **The *Collecting* tab is now *Collection*, and says what it's for:** add what you're looking for to your route, then follow it on the map to each one. It's optional, and the map works without it. The route and marking options moved there from Settings, and it names your controller shortcuts too.
- **Controller buttons show as icons everywhere in the settings,** for the controller you use: Xbox, PlayStation 5, PlayStation 4 or Nintendo Switch. It's found automatically, or you can choose. Point at a greyed-out button to see why it can't be used.
- **Shortcuts can't clash with the game's own controls:** keys and buttons Aniimo already uses, alone or together, can't be chosen.
- **Start over only brings back what respawns,** such as plants. Things you can only collect once stay collected.
- **Reset your whole checklist** in the Collection tab. You type RESET to confirm.
- **See the pin size while you choose it:** the settings show your pins beside the game's own minimap, both the size they are on your screen, and your pins change as you move the slider.
- **Pins for new ground show while you drag the full map,** instead of only after you let go.
- **Pins on the full map have smooth edges.**
- **Your arrow and view cone turn evenly on the small map.**

### Fixed
- **Shops and vendors in Astra can't be marked as completed any more:** they're always there. Any you had marked are back on the map.
- **Blooms can't be marked as completed any more:** you can use them again and again. Bloom Branches, the travel points, still can, and on Whisperwake Isles they now go by that name too.
- **Astra's shops show the game's own map icons,** such as the vendors' money bag, instead of the same masks for all.
- **The small map no longer loses you in Astra where the game's minimap zooms out:** it follows you there, and while the minimap zooms.
- **Pins for things a game update added no longer disappear** when the map on aniilogs.app is updated before it has them.
- **What you pick up is marked as collected by itself again,** with the game in English and on keyboard or controller: Coral Branch and other gatherables, chests, eggs, Lumin Ambers, dig spots and Journal finds. The route no longer sends you back to one you just took, and what grows back returns to the map when it's due.
- **A plant beside you under a rock or an arch is no longer called "15 m below":** it only says so when it's sure, and a pick-up prompt beside you now tells it how high you are.
- **Pins on the full map stay put.** They could be out of place after zooming with a controller or the map's own buttons, for as long as you kept dragging. They also flickered along the bottom of the screen, where the game darkens its map. And they no longer blink off for a second when you let go of the map. After a question from the game over its map, such as "Teleport?", they're back right away.
- **The game no longer hitches for a moment when pins on the full map are redrawn,** for example after a drag or a zoom.
- **The small map no longer stutters now and then while you move:** its frames now follow your screen's.

## 0.5.9

### New
- **Breezy Plains and Whisperwake Isles pins show together on the game's full map,** which draws both worlds as one, once you've been to both.
- **Collected Alpha and Omega rewards have their own switch** under *Keep showing collected pins*, apart from Lumin's.

### Improved
- **Pins on the game's full map stay with the map as you drag it,** instead of trailing behind or running ahead of it.
- **After you zoom the full map, the pins are back a moment after it stops,** in the right place at every zoom.
- **Pins are larger on the full map,** about the size of the game's own icons there.
- **A pin steps aside where the game's map already shows its own icon** for the same chest, Lumin or Transporter, and comes back when the game hides it.
- **Showing many pins on the full map takes far less of your PC,** most of all when zoomed far out.
- **The settings page is written in plain English.**

### Fixed
- **Pins on the full map no longer flash on and off,** while you drag the map or while it stands still.
- **Pins went missing when zoomed close in, and sat in the wrong place while zooming;** they now show in the right place at every zoom, all the way in and all the way out.
- **Pins no longer show over the game's own menus and panels** on the full map.
- **Dragging the full map to its edge or out over open water no longer throws the pins off:** they stop where the map stops, and are back as soon as land is on screen.
- **The settings page now follows your aLogs theme.**

## 0.5.8

### New
- **Pins on the game's full map:** open the game's map and Idyll Helper's pins show on it, following it as you drag and zoom.
- **Journey Journal pins use the game's own pictures.**
- **Alpha and Omega Aniimo have their own switch,** on unless you turn it off.

### Improved
- **Lighter on your PC:** almost no work is done while the minimap isn't changing.
- **Zooming the map with the mouse wheel answers right away.**
- **The map shows in screenshots and recordings.** This was turned on once for everyone; you can turn it off again in the settings.

### Fixed
- **Journey Journal pins no longer cover Alphas and Lumin Ambers.**
- **A pin's picture that failed to download is tried again** the next time Idyll Helper starts.

## 0.5.7

### Fixed
- **Journey Journal pages are no longer on the map twice.** Marking one now also ticks it in your checklist on the website.

## 0.5.6

### Improved
- **After a teleport, the right world's map shows first:** the game's own files now say which world you've entered.
- **The map comes back sooner** once the minimap is on screen again.

## 0.5.5

### Improved
- **A world's map loads in under a second,** instead of 3 to 5.
- **Places you've been before bring up the right world's map straight away.**

## 0.5.4

### Fixed
- **Astra's map shows straight away in Astra,** instead of the map of the world you just left.

### Improved
- **New Lumin puzzles and their Ambers are linked** as soon as the website's map has them.

## 0.5.3

### New
- **Journey Journal pins:** Writings, Landscapes and Curios, where the game gives them. Those you get from a quest have their own kind of pin.

## 0.5.2

### Improved
- **Breezy Plains' pins come from the game installed on your PC too,** so every world's pins keep up with game updates.
- **Dig spots and field boss rewards** match your checklist on the website.

## 0.5.1

### New
- **Pins come from the game installed on your PC,** and keep up with game updates by themselves.
- **Caves, interiors and upper floors** have their own maps, and the map follows you in and out.
- **Pins above or below you are faint, with an arrow:** brown when they're below you, sky blue when they're above.
- **Dig spots, respawn times and a right-click menu on pins.**

### Improved
- **Your position is only shown when the minimap really confirms it,** and you're found through fog and quest circles far more often.

### Fixed
- **The map no longer shows where you were a moment ago** while you keep moving.

## 0.5.0

### New
- **Overworld Map is now called Idyll Helper.**

### Improved
- **A more accurate position:** you're now found by the map's own colours, by day and night, in every world.
- **The view cone holds still** instead of flickering.
- **Over open water or empty sky the map hides,** because the minimap has nothing to go by there.

## 0.4.0

### New
- **Drag the map to move it and scroll to zoom.**
- **The settings have their own page in aLogs.**

### Improved
- **You're found by rivers, roads and colours, also at night.** Opening the game's full map corrects your position.

## 0.3.1

### Fixed
- **The map shows on PCs with Windows' display scaling above 100%.**

## 0.3.0

### New
- **The way to the next pin** is drawn along the ground.
- **Your checklist stays in step:** what you mark on the map is ticked in your checklist on the website, and the other way round.

## 0.2.0

### New
- **Collecting routes** that guide you from one pin to the next.

## 0.1.0

The first version: a live map of the open world over the game.
