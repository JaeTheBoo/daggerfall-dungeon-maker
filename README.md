# Daggerfall Dungeon Maker

A CAD-style 3D viewer and editor for the dungeons and dungeon cells (RDB
blocks) of *The Elder Scrolls II: Daggerfall*, written in Rust. This is a project being continuisly 
implemented and prooved upon and has the following capabilities so far.

1. Import and view all Daggerfall dungeons and cells.
2. Create your own project and save it
3. Create your own Dungeons
4. Create your own cells
5. Replace existing dungeons in Daggerfall
6. Add new dungeons in Daggerfall
7. Export as a dfmod (requires Unity to be installed) or loose files to be used in DFU.
8. Use the ingame music system or provide your own MP3 or OGG to play when entering the dungeon (only as a dfmod)
9. Make random dungeons out of Daggerfall's cells and your own

What I plan to add to this in the near future

1. Custom models and textures (most likely only for dfmod)
2. Texture replacement on models
3. City, town, village editor with cell editor similar to dungeons
4. Interior editor for houses
5. Custom or replace cities/towns/villages

## Game data

No game data is included in or generated into this repository. On first launch
the program asks for your Daggerfall `ARENA2` folder (for example
`.../steamapps/common/The Elder Scrolls Daggerfall/DF/DAGGER/ARENA2`) and reads
`ARCH3D.BSA`, `BLOCKS.BSA`, `MAPS.BSA` (optional, for dungeons and the world
map), `POLITIC.PAK` (optional, for the regions on the world map), `ART_PAL.COL`
and the `TEXTURE.###` files from it at run time. `DAGGER.SND`, `TEXT.RSC`,
`SPELLS.STD` and `FACTION.TXT` are optional too: they name (and play) the
sounds, messages, spells and factions that objects refer to by number, and
`FLATS.CFG` tells what each image of a person shows and the gender of people
outdoors. File
names may be upper or lower case. Common Steam and GOG install locations are
detected automatically.

The names of the shops, taverns and banks of settlements are made from word
lists that Daggerfall Unity keeps in its own folder
(`DaggerfallUnity_Data/StreamingAssets/Text/Master Localization CSV Files`:
`Internal_Strings.csv` and `NameGen.txt`). They are read from your Daggerfall
Unity install, which is found where it is usually unzipped (`Daggerfall Unity`
on any drive, in your home folder, Games, Desktop or Downloads, or above the
export's Mods folder); **File > Set Daggerfall Unity folder…** chooses it
otherwise. Without it, those buildings show their type only.

Only the folder path is remembered between runs, in the app's settings
(`%APPDATA%\Daggerfall Dungeon Maker` on Windows,
`~/.local/share/daggerfalldungeonmaker` on Linux); change it with
**File > Set ARENA2 folder…**.

## Building

The program runs on Windows and Linux.

### Windows

```powershell
./build.ps1
```

This runs `cargo build --release` and produces
`target\release\daggerfall-dungeon-maker.exe`. With the GNU Rust toolchain, MinGW-w64
must be installed (`scoop install mingw`); see `build.ps1` for details.

### Linux

Install Rust from <https://rustup.rs> and the system libraries used for the
window, file dialogs and graphics. On Debian or Ubuntu:

```sh
sudo apt install build-essential pkg-config libgtk-3-dev libxkbcommon-dev   libwayland-dev libx11-dev mesa-vulkan-drivers
```

Then build:

```sh
./build.sh
```

This produces `target/release/daggerfall-dungeon-maker`. A Vulkan or OpenGL
capable graphics driver is needed to run it. Both X11 and Wayland desktops work.

### Command line

Optional command line arguments:

```text
daggerfall-dungeon-maker [project.ddm] [--arena2 <folder>] [--cell <name.RDB or name.RMB>]
                         [--dungeon <name>] [--settlement <name>] [--interior <name.RMB>:<building>]
```

`--cell` opens a dungeon cell (`.RDB`) or an outdoor cell (`.RMB`);
`--settlement` opens the largest location of that name; `--interior` opens the
inside of a building of an outdoor cell, counting the cell's buildings from 1
(for example `TVRNAL01.RMB:2`).

## Using the viewer

* The **project panel** (left) lists everything that can be opened. At its top,
  the **Daggerfall's own** switch shows or hides the game's own dungeons,
  settlements and cells, for both halves of the panel; below it, a toggle
  chooses **Dungeons** or **Settlements** (see [Settlements](#settlements)
  below). For dungeons, it lists one kind at a time: **Dungeons** or **Cells**,
  chosen below the toggle. With the switch on, the game's own are listed first
  (dungeons grouped by region); below them are the project's own, in their
  folders. Opening something of the other kind switches to its section. Click a
  dungeon or settlement, or double-click a cell, to open it; the search box
  filters the list shown. The section and switch are remembered between runs.
* What you choose in the **View** menu is remembered too: it stays as you set it
  for everything you open next, in every open window, and the next time the
  program runs. Dungeons and dungeon cells share one set of choices (the grid,
  markers, lights, game lighting and so on), settlements and outdoor cells
  another, and the insides of buildings a third, so a grid switched on in a
  dungeon does not appear in towns.
* The **+** beside the search box creates an empty dungeon (in Dungeons), an
  empty cell (in Cells), a settlement of one empty square (in Settlements) or
  an outdoor cell of plain ground (in Settlements > Cells)
  named with what is typed, and opens it; Enter in the
  search box does the same. It is greyed out until a name is typed, and while
  the name is taken by anything in the project or by one of Daggerfall's own
  dungeons or cells of that kind (hover it to see why). A new dungeon has no
  cells or location yet; a new cell has no objects.
* **Random…** beside **Dungeons** and **Cells** (shown with the dungeons), or
  **File > New random dungeon…**, makes a dungeon of random cells that fit
  together (see [Random dungeons](#random-dungeons) below).
* **File > Open cell…** (Ctrl+O) lists all 187 RDB blocks, filterable by type:
  `N` interior, `W` interior with water, `M` interior variant, `S` special
  (quest) and `B` border caps.
* Eight of Daggerfall's cells are shown as Daggerfall Unity corrects them when
  it reads them (`N0000022`, `N0000023`, `N0000035`, `N0000052`, `N0000071`,
  `W0000009`, `W0000018` and `W0000020`): dead ends joined to the rest, a bad
  door removed, a door and a lever put in place, an exit moved. The cell's
  properties say what was corrected (**Corrected**). A copy keeps the
  corrections, which matters because Daggerfall Unity does not correct a cell
  that a mod replaces.
* **File > Open dungeon…** (Ctrl+Shift+O) lists every pre-built dungeon in
  `MAPS.BSA`, searchable and filterable by region. The dungeon is shown with
  all of its cells in place. Hovering a cell highlights the whole cell and its
  block outline; double-clicking it opens that cell in a separate window with
  the full cell editor (closing the previously opened cell window). The window
  starts with the dungeon selected under **Used in**, so the dungeon's other
  cells show faded around the cell. Changes
  made in that window appear in the dungeon view. As in the game, the exit door
  (model 70300) is only kept in the starting cell, labelled **Start**; opening
  a cell on its own with **Open cell…** still shows all of its doors.
* Clicking a cell selects it; Shift+click adds cells to the selection (or takes
  one out), and Shift+dragging a box selects every cell whose middle is inside
  it. Shift+click works in the cell list too; Escape or clicking empty space
  clears the selection. With two or more cells selected, their right-click menu
  has **Merge N selected cells**: it makes one new cell of your own from them,
  named after the dungeon, and puts it in the dungeon in their place. Every
  object keeps its place in the dungeon: the new cell takes the start cell's
  grid spot (or, without the start, the one with the lowest grid column, then row), and the
  other cells' objects reach out past its square. A merged cell has one start
  marker (and so one water level, the status bar says if they differed), and
  only the start cell's exit doors stay, as in the game. The cells merged are
  not changed, and your own cells among them stay in the project. Cell windows
  that were open close. A cell can use at most 750 different models, so a merge
  that would need more is refused.
* With a skybox chosen (see **Skybox** below), the dungeon view draws it behind
  the dungeon, mapped as Daggerfall Unity maps it, so it faces the same way as
  in the game. **View > Skybox** turns it off and on. An image that cannot be
  read is named, with the reason, in the top left of the view.
* **Dungeon textures**: Daggerfall Unity gives every dungeon its own wall and
  floor textures, swapping Daggerfall's standard dungeon archives (119, 120,
  122, 123, 124 and 168) for a table of six picked from the dungeon's location
  id or map id and the climate of its map pixel; building doors (archive 74)
  take their climate's variant. The dungeon view, and a cell view with a
  dungeon selected under **Used in**, draw the dungeon's models with the
  textures the game gives it, as the game draws them (with the standard
  textures' texture coordinates; the exit door and tapestries without an action
  keep the standard textures). How the game picks the table is its
  `RandomDungeonTextures` setting, which the editor reads from Daggerfall
  Unity's `settings.ini`: classic (0, the default), by climate (1 and 2) or
  random (3 and 4; main story dungeons keep their classic tables in 0, 1 and
  3). **View > Dungeon textures** chooses **As in Daggerfall Unity** (your
  setting), **Standard** (Daggerfall's standard textures everywhere) or any
  one setting. The random settings use Unity's random numbers, which the
  editor imitates but has not checked against the game. A project dungeon's
  textures are those it will have once exported, so it shows the standard ones
  until it is placed on the world map; the properties panel's **Textures** row
  lists the table.
* **Doors the game switches off**: after laying a dungeon out, Daggerfall Unity
  switches off every action door within 1.4 m of another door, keeping the
  first in the dungeon's order (cell by cell, and in each cell by object
  list), and of the start cell's exit door. Two cells with a door each on the
  edge they share end up with one, as many of Daggerfall's own dungeons do.
  The dungeon view and the cell view tint those doors red
  (**View > Switched-off doors** turns it off), the dungeon's properties say
  how many there are, a switched-off door's properties say so, and the export
  window lists them. (The game places the exit door's point as if the start
  cell were at the dungeon's corner, ignoring where it is; the editor does the
  same so it finds the game's doors.)
* The dungeon view's properties panel (right) shows the dungeon's name, type,
  location (including its region) and cells. Hovering a cell in its list highlights it, and
  double-clicking opens it. The name and type of a project dungeon can be
  changed there; the type decides which enemies its random enemy markers become,
  and what its **treasure** holds: Daggerfall Unity fills the loot piles at
  treasure markers and fixed treasure from one of 21 loot tables, picked by the
  type (`LootTables.GenerateLoot`). The properties show the table: its gold
  (times the player's level) and the chance of each kind of item (an item is
  added on a roll of its chance in 100, then rolled again at half the chance
  until a roll fails), with the maps, potions and potion recipes of tables J to
  O. A selected treasure marker or fixed treasure pile in a cell shows the same.
* Under **Location** is where the dungeon is in the world. For Daggerfall's
  dungeons it shows their map position and location type; **Show map** shows
  them on the world map and **View…** their entrance. A project dungeon is meant to be added to the
  game as a new location, so there you choose:
  * **Map position**: its spot on the world map, in map pixels (x 0–999 from
    west to east, y 0–499 from north to south). **Map…** opens the world map in
    a window of its own: each region in its own colour, the sea in blue, every
    location as a dark dot and every dungeon as a red one. Scroll to zoom, drag
    to pan, and click a spot to choose it: an orange marker shows the choice,
    and the bar along the bottom gives its position and region. Nothing changes
    until **Select Location** (bottom right) is pressed, which places the
    dungeon there and closes the map; closing the map instead keeps the old
    spot. Pointing at a spot shows its region and what is already there. Every project dungeon with a
    spot is marked with a diamond and its name: the one being placed in yellow,
    the others in cyan. The x and y fields nudge it afterwards, and **Remove**
    takes it off the map again. The search field above the map finds a
    location by name, suggesting Daggerfall's locations and your dungeons as you
    type; choosing one, or **Find** (or Enter) for the best match, zooms in on it
    and rings it in white. A spot that already has a location (Daggerfall's or
    another of your dungeons) cannot be taken: clicking it says what is there,
    and the x and y fields will not move the dungeon onto it. The exception is
    one of Daggerfall's dungeons: clicking it chooses to **replace** it (the
    bar says "Chosen: replace …", the marker "(replaces …)"), and **Select
    Location** puts the dungeon in its place. A dungeon can
    only be placed once it has an
    entrance (to get in) and an exit (an exit door in its start cell, to get
    out); until then the map can be looked at but not clicked, and it says
    what is missing.
  * **Replaces**: shown when the dungeon replaces one of Daggerfall's, naming
    it, for example "Privateer's Hold (Daggerfall)". In the game the dungeon
    takes that dungeon's place: its spot, and its name, which quests and the
    travel map know it by (the x and y fields cannot move it). **Stop
    replacing** (or **Remove**) takes it off the map so it can be placed on a
    free spot instead.
  * **Region**: the region of its spot, set by the map position (or that of
    the dungeon it replaces).
  * **Map id**, **location id** (with its dungeon's) and **index** in its
    region's list: what quests and Daggerfall Unity's location files know the
    location by. A Daggerfall dungeon shows its own, a replacement those of the
    dungeon it replaces, a new dungeon the ids its export gives it; Daggerfall
    Unity puts a new location at the next free place in its region's list when
    it loads it.
  * **Location type**: its icon on the travel map (large, medium or small
    dungeon, or graveyard).
  * **Discovered**: whether the travel map shows it from the start of the game.
  * **Entrance**: what stands above ground around the way down (ruins, a
    castle, a graveyard…), named by its kind and block, for example
    "Ruins · RUINAA08". The button opens a window of its own listing every
    entrance Daggerfall's dungeons have: their 4,232 dungeons share 136
    entrances, each a grid of RMB blocks. The list can be searched by kind,
    block or dungeon name. The selected entrance is drawn in 3D on a patch of
    ground, with the model holding its dungeon door highlighted and a red box
    round the door (right-drag to turn, scroll to zoom); the dungeons that have it are listed above, and **Use this
    entrance** gives it to the dungeon. An entrance without a dungeon door
    model is flagged, since the player may not be able to go in.
  * **Music**: the song played inside. **Chosen by the game** leaves it to the
    game (for a dungeon that replaces one of Daggerfall's, that dungeon's song,
    shown in the list); otherwise one of Daggerfall Unity's 15 dungeon songs,
    "Dungeon 1 (DUNGEON)" to "Dungeon 15 (28)". Daggerfall Unity picks a
    dungeon's song from a value in its location data and the region, so the
    export writes a value that picks the song chosen. With FM music the game
    plays the FM version of the same song; music mods may play something else.
    For Daggerfall's own dungeons the row shows the song they play. **▶ Play**
    plays the song (read from `MIDI.BSA`) to preview it and turns into **■ Stop**
    while it plays; choosing another song stops it. On Windows and macOS it plays through the system's MIDI
    synthesizer; on Linux it needs TiMidity, or FluidSynth with a General MIDI
    sound font, installed.
  * **Custom music**: ticking **Play my own music file** gives the dungeon a
    music file of your own instead (OGG or MP3), chosen in the **Music file**
    box below it (**Browse…** opens a file dialog). The game songs above are
    greyed out then. Only a `.dfmod` can play it: the export copies the file
    into the mod's `Music` folder and adds a C# script
    (`<mod>DungeonMusic.cs.txt`), which Daggerfall Unity compiles when it loads
    the mod. Inside the dungeon (recognised by its region and name) the script
    stops the game choosing songs, fades the song playing out over half a second
    and stops it for good, then plays the file on a loop at the game's music
    volume; leaving the dungeon gives the game's music back. Dynamic Music, which
    plays music with a player of its own, is faded out and paused the same way
    (other music mods that do so may still play over it). With the exported
    files used loose there is no script, so the dungeon plays the song chosen
    under **Music** instead. A file that is missing or not OGG/MP3 is listed as a
    problem and stops the export.
  * **Skybox**: ticking **Show a sky** shows a sky of your own behind the
    dungeon instead of Daggerfall's black, seen through any openings to the
    outside (a broken ceiling, a chasm, an open courtyard). Choose the image in
    the **Sky image** box below it: a PNG or JPG panorama of the whole sky, twice
    as wide as it is high (for example 4096 × 2048). Only a `.dfmod` can show it:
    the export copies the image into the mod's `Sky` folder and adds a C# script
    (`<mod>DungeonSky.cs.txt`), and the Unity build turns each image into a
    panoramic skybox material. Inside the dungeon the script makes the camera
    draw that skybox, and keeps the game's black dungeon fog (which would
    otherwise cover the sky completely) off it; leaving gives the game's own
    settings back. With the
    exported files used loose the dungeon stays black. An image that is missing
    or not PNG/JPG is listed as a problem and stops the export.

  Warnings below list what is still missing: a spot, a spot that is not in the
  sea or already taken (by a Daggerfall location or another project dungeon,
  since two locations cannot share a map pixel), an entrance and an exit. A copy of a
  Daggerfall dungeon starts with the original's location type and entrance but
  no spot, since the original's is taken; a duplicated dungeon loses its spot
  for the same reason.
* Right-clicking a cell in the dungeon view or in the Cells list offers
  **Make Start**, which makes it the dungeon's start cell (where the player
  enters) and stops the previous one from being it. Only the start cell keeps
  its exit doors, so Daggerfall cells gain or lose them to match. A cell
  without an exit door (model 70300), from which the player could not leave,
  or without a start marker, where the player arrives, cannot be the start:
  the option is disabled and the menu says "No exit exists for this cell"
  and/or "No start marker exists for this cell". In a dungeon from Daggerfall
  it offers to make a copy first.
* Dragging a cell with the left mouse button moves it around the dungeon: it
  follows the pointer from grid square to grid square, highlighted, with "Move …
  to x, z" beside it. Let go on a free square and it stays there; on a square
  another cell already has ("A cell is already here") it goes back. In a dungeon
  from Daggerfall it goes back and offers to make a copy first.
* Pressing **Delete** while hovering a cell (in the dungeon view, or its row in
  the Cells list), or choosing **Delete** in its right-click menu (in either
  place), takes it out of the dungeon. A project cell it used stays in
  the project; a cell window open on it closes. Taking out the start cell leaves
  the dungeon without one until another is made the start. In a dungeon from
  Daggerfall it offers to make a copy first.
* Dragging a cell from the project panel's **Cells** list (yours, or
  Daggerfall's with the **Daggerfall** switch on) into the dungeon view adds it
  to the dungeon. While dragging, a faded copy of the cell shows on the grid
  square under the pointer, outlined, with "Drop to add … here"; dropping it
  there adds it. A square that already has a cell shows "A cell is already here"
  and takes nothing. A project cell dropped in is used as it is (not copied), so
  changing it changes it in every dungeon that uses it. In a dungeon from
  Daggerfall it offers to make a copy first.
* The outliner (left) lists every object: first the **object lists** you made
  (🗀 folders, see below), then the rest by the **quarter** of the cell they
  are in. Daggerfall lists a cell's objects that way, in squares of 25.6 m
  (south-west, south-east, north-west, north-east, and past the north or east
  edge for objects standing on or beyond it), and the game goes through them
  in that order; every one of Daggerfall's 187 cells keeps to it (five number
  their lists on a grid twice as wide, which the editor reads the same way).
  Objects join the quarter they are placed, pasted or moved into.
* **Object lists** are folders of your own in the outliner, to keep a cell
  organised; the game never sees them. Right-click an object, type a name if
  you like and choose **Create Object List**: every object whose middle is
  inside the object's box (as **Select All Within** finds them, below), the
  object included, goes into the new list; an object already in a list moves
  to the new one. Right-clicking a list in the outliner renames it, selects
  its objects (**Select All**) or removes it (**Delete List**, which leaves
  the objects in the cell). An object's menu can also take it out of its
  list. Lists are saved in the project with the cell; copies stay in their
  list, and copies pasted into another cell join its list of the same name.
  The properties panel (right) edits name, visibility, position and rotation,
  and under **Game settings** lists every setting Daggerfall stores with the
  object, set or not: for models the trigger, starting lock, sound, action
  (type, axis, duration, magnitude) and the object the action triggers next
  (with **Go to**, which selects and frames it); for flats their flags, action,
  magnitude, sound, faction and link; for lights two values of unknown meaning.
  All of them can be changed in project cells. The numbers are named from the
  game data:
  * **Sound** is a sound of `DAGGER.SND`, by number, named as Daggerfall Unity
    names it and chosen from a list; **▶** plays it. (On Linux this needs
    `pw-play`, `paplay` or `aplay`.)
  * Some actions also read the sound number as something else, as Daggerfall
    Unity does, shown below the action: **Spell** for "Cast spell" (a spell of
    `SPELLS.STD`), **Message** for "Show text" (text record 8600 + the number),
    **Question** for "Show text and ask" (record 5400 + the number, with the
    answer the game accepts), **Door message** for door text (record 7700 + the
    number, warning when the door's axis makes opening it trespassing) and
    **Damage** for "Hurt (random)". Each is chosen from a list of what the game
    data has, with the text shown.
  * **Faction**, for flats, is the magnitude and sound read together: a
    faction of `FACTION.TXT`, chosen from a list. One of the individual kind
    (Gortwog, Prince Lhotun…) makes the flat that person, whom quests use. Action links are kept by object id, so they survive edits and
  are saved in project files. In the viewport each link is a red line, drawn
  over walls, from the object to the one it triggers, with an arrowhead at the
  target (**View > Action links** turns them off). Links stay within one cell.
* **Scale**: ticking **Scale** in a model's or flat's properties lets you
  change its size: X, Y and Z for a model (along its own axes), width and
  height for a flat, from 0.05× to 20×, or every axis at once with **All**.
  **Reset** sets it back to 1× and unticking **Scale** gives the object back its
  usual size. Daggerfall's cells cannot store a size, so only a `.dfmod` shows
  it in the game: there the export leaves scaled objects out of their cells and
  a script in the mod puts them back, at their size, when the dungeon is laid
  out. Loose files keep them at their usual size, and the export window warns
  about it. Objects the game gives behaviour of their own cannot be scaled:
  lights, markers, treasure, people (the game makes them NPCs that quests can
  use), doors, the exit door, objects with an action and objects linked to
  another's action (the checkbox says why). Scaled tapestries and banners have
  no collision, as in the game. A scaled torch or animal is silent (the game
  only gives its own copies their sound), and models that other mods replace
  are shown as Daggerfall's own when scaled. The other objects in the cell keep
  their positions, so saved games still find them. Checking for openings to
  empty space uses scaled models' usual size.
* **Preview action**, under Game settings, appears for objects whose action
  moves something: it plays the action in the viewport as Daggerfall Unity
  does, with every object down the chain moving at the same time (moves,
  slides, rotations, and doors that an action opens swinging open), holds the
  end for half a second and puts everything back. The cell is not changed.
  Like Daggerfall Unity, it spins wheels (such as model 61032) a full turn
  around their axle and turns coffin lids 90°, whatever axis their action
  stores, and reads a few single traps' unusual axis values as the game does.
* Several objects can be selected with Ctrl+click (in the viewport or the
  outliner; Ctrl+click a selected object to take it out; in the viewport
  Shift+click does the same). In the outliner, Shift+click selects every row
  from the one clicked last to the one clicked, as the outliner shows them
  (rows under a closed heading are skipped), and Ctrl+Shift+click adds them to
  the selection. Objects can also be selected by dragging a box
  over empty space in the viewport: the objects inside it light up, and
  releasing selects them (Shift adds them to the selection). The gizmo of
  several selected objects sits at their middle and moves them all together,
  as one undo step. With grid lock on, the last selected object lands on the
  grid and the others keep their places relative to it. Several objects can't
  be turned at once, unless they are prefabs.
* **Prefabs** are groups of objects saved to place again together. Select
  several objects (models, flats, markers, lights), right-click one of them (or
  empty space) and choose **Create Prefab**, after typing a name if you like.
  The prefab is added to the **▣ Prefabs** tab of the asset palette, and the
  objects become a placed copy of it. Clicking a prefab in the palette arms all
  of its objects: the ghost follows the mouse with the prefab's base (the
  middle of the bottom of the box around its objects) on the surface, Q, E or
  R turn it, and a click places it. Prefabs are saved with your settings, like
  favorites, so every project can use them; right-clicking one in the palette
  renames it or deletes it from the list (**Delete prefab**), which leaves the
  copies already placed as they are.
* A placed prefab stays together: hovering any of its objects lights them all
  up inside a green box, and clicking one selects the whole prefab, which then
  moves (the arrows), turns (R, Q, E, around its middle), copies, duplicates and
  deletes as one. Its objects are marked ▣ in the outliner, and its own
  properties can't be changed one by one: the properties panel shows the
  prefab instead. Right-click it and choose **Break Prefab** (or use the button
  in the properties panel) to turn it back into separate objects. Placed
  prefabs are saved in the project with the cell; the game sees their objects
  as any others. Copies, pasted copies and the cells of a merge each keep
  their prefabs apart.
* **Combine Objects**, in the right-click menu of a placed prefab or of several
  selected objects, makes their models one new model. It is added to the
  **Custom Models** tab of the asset palette, called as typed in the menu (a
  prefab's model is called after it unless you change that), and takes the
  place of the models in the cell, looking as they did; Ctrl+Z brings the
  separate objects back, and the new model stays in the palette.
  * Flats, markers and lights are not models, so they stay separate objects.
    So do doors, the dungeon's exit door, and models with an action or that
    another object's action triggers, which would stop working. What stays of
    a prefab is still a prefab, with the new model in it.
  * The new model keeps the textures its models are drawn with at that moment:
    unlike Daggerfall's models, it does not take the textures of each dungeon
    its cell is used in. With a dungeon selected under **Used in**, those are
    that dungeon's.
  * Inside a building of your own outdoor cell it works the same way, with a
    few more things kept separate (see
    [Your own buildings and their insides](#your-own-buildings-and-their-insides)).
  * Like any custom model, only a `.dfmod` export takes it into the game.
  * In one of Daggerfall's own cells the model is only added to the palette.
* **Copy and paste**: Ctrl+C (or **Edit > Copy**) copies the selected objects,
  one or many, and Ctrl+V (**Edit > Paste**) pastes them, selected, as one undo
  step. Pasted into the same cell they land 1 m along from the originals; into
  another cell (in the main window or a cell window), where they were. Each
  further paste lands another 1 m along. The copies get new ids; action links
  between copied objects follow the copies, and links to other objects are only
  kept in the cell they were copied from. Ctrl+D duplicates the selected
  objects and Delete deletes them, however many are selected.
* A single selected object's gizmo also has three **rotation rings** (red,
  green and blue, around X, Y and Z). Dragging a ring turns the object around
  that axis by the angle the pointer sweeps round the gizmo, in 15° steps with
  grid lock on (Ctrl switches it for that drag); the status bar shows the angle.
* A selected object whose action moves it shows its **trajectory**: a purple
  line along the path its middle takes, from a ring where it is to a dot where
  the action leaves it (a straight line for moves and slides, an arc for
  turns). Every object its action sets moving shows its trajectory too, down
  the chain to its end. It is worked out every frame, so it follows any change to the
  action's type, axis or magnitude, or to the object's position.
* Right-clicking an object (in the viewport or the outliner) opens its menu;
  right-clicking one of several selected objects opens it for all of them.
  **Rename** edits the object's name (or a prefab's) as you type, as one undo
  step; clearing a model's name lists it by its model's name again.
  **Duplicate** and **Delete** work as Ctrl+D and Del. **Select All Within**
  selects every object whose middle is inside the object's box (the one drawn
  around it when selected, turned with it), the object included; for a prefab
  or several selected objects it uses the box around them all. It counts only
  the objects the view shows, and prefabs it reaches into come whole.
  **Create Object List** puts those objects in a new object list (see above).
  **Tie action to…** draws a red line from the object to the pointer; the
  object under the pointer is highlighted, and clicking it makes the action
  trigger it (Escape, right-click or clicking empty space cancels). A model
  without an action gets an empty one, to be given a type under Game
  settings. On an object that other objects' actions trigger, **Remove
  actions** removes those actions, as one undo step.
* With nothing selected, the properties panel shows the **cell**: name,
  category, source, size, how many objects and object lists it has, and its water level
  and castle flag (which live on the cell's start marker). A project cell's
  category is a drop-down list (`N` interior, `W` interior with water, `M`
  interior variant, `S` special, `B` border cap); a copy starts with the
  category of the cell it was copied from, a new cell as an interior, and a
  merged cell with that of the cell whose place it takes. A cell with water
  shows its water surface as a see-through blue plane across its square, in
  the cell editor and the dungeon view.
* Every cell covers a 51.2 × 51.2 m square of the dungeon grid. Objects that
  reach outside it (by their model's box, or their position) can overlap the
  next cell in a dungeon, so they are marked ⚠ in the outliner, warned about
  in their properties and in the status bar after moving them, and counted in
  the cell's properties, with **Select them** to select them all. (Daggerfall's
  own cells have 210 such objects in 68 cells, mostly by under half a metre.)
* Selecting a marker adds a **Marker** section naming its kind and what the game
  reads from it: water level and castle flag on start markers, slot and spawn
  distance on random enemy markers, spawn distance (as well as the enemy) on
  fixed enemy markers. Enter, quest, quest item, treasure and teleport markers
  carry no data; the game uses only their position. A teleport marker is where
  the player lands when an object whose action is Teleport, tied to the marker,
  is triggered.
* Resting the pointer on any property or button for half a second explains
  what it does.
* **Used in**, at the bottom of the properties panel, lists every dungeon that
  uses the cell (for a cell copy, the project dungeons using that copy).
  Clicking one shows that dungeon's other cells, faded and outlined, around
  the cell being edited (click it again to hide them); double-clicking opens it
  in the dungeon view. Hovering a faded cell outlines it and names it;
  double-clicking it opens that cell instead, with the same dungeon still
  selected and shown around it (in a cell window of the open dungeon, the cell
  opens in a cell window as if double-clicked in the dungeon view).
* **View > Game lighting** draws with the lights as Daggerfall Unity places
  them, in place of the editor's even light: a dungeon dark (its ambient light)
  but for its light objects, each reaching three times its stored radius; a
  building's inside dim but for its lamps (the flats of archive 210), each with
  the reach, brightness and colour Daggerfall Unity gives its image; a
  settlement or outdoor cell at night, lit by its street lamps, with its gates
  shut. The lights nearest what the camera looks at are used (up to 128), and
  their fall-off approximates Unity's.
* **View** toggles back-face hiding (to look into cells from outside), the grid,
  the block outline, the asset palette, models, flats, editor markers, lights,
  action links and the red tint of doors the game switches off, and chooses
  the dungeon textures (see **Dungeon textures** above).

### Settlements

With **Settlements** chosen at the top of the project panel, it lists the
world above ground: Daggerfall's own (with **Daggerfall's own** on), which open
read-only, and the settlements of your project (see
[Your own settlements](#your-own-settlements) below) and outdoor cells (see
[Your own outdoor cells](#your-own-outdoor-cells) below).

* **Settlements** lists every location of the world (all 15 251: cities,
  hamlets, villages, taverns, temples, homes, farms, covens and the dungeons'
  entrances), by region and then by type. The search box finds them by name,
  region or type. Click one to open it.
* **Cells** lists the outdoor cells (RMB blocks) locations are built from, by
  kind (taverns, residences, city walls, guild halls and so on). They can be
  given names of your own, as dungeon cells can. Double-click one to open it.
  Below them are your own outdoor cells.
* **Interiors** lists the insides of the outdoor cells' buildings (6 832 of
  them), by building type and then by cell kind: each by its cell and its place
  there, for example "TVRNAL01.RMB, building 2". The search box finds them by
  cell, building type or cell kind. Double-click one to open it (see
  [Buildings and their insides](#buildings-and-their-insides) below).

A settlement is shown with all of its cells on their grid: their buildings,
scenery, flats and trees, standing on their ground, drawn as Daggerfall Unity
(1.1.1) draws them in the location's climate:

* The buildings' and other models' textures are swapped for the climate's
  variants (`ClimateSwaps.ApplyClimate`): a desert town's walls and roofs are
  the desert's, a swamp's the swamp's.
* The ground is drawn tile by tile with the climate's ground textures, each tile
  turned as the cell says (a quarter turn anticlockwise, a half turn, or both,
  as the game's terrain shader turns them).
* The trees, rocks and plants are the climate's.
* In winter (the **Season** list), the ground, the trees and the buildings take
  their snowy textures where they have them; deserts have no winter.

Tiles marked past the end of the ground textures are the "blend space" Daggerfall
Unity leaves around walled cities (and a few other cells), where the world's own
terrain shows: grass, with patches of dirt and stone that depend on the spot.
They are drawn as the climate's plain ground. Hovering a cell highlights it and
its outline; double-clicking it opens that cell in a window of its own, in the
settlement's climate and season, as a dungeon's cells open from the dungeon
view (Daggerfall's cells read-only, see [Projects](#projects)). Right-clicking
a cell gives your own name for it, and **Open on its own** opens it alone in
the main window. **View > Frame settlement** (Home) shows it all again.

Its properties (right) show its name, region, the region's **ruler** (the
title of its province's ruler in `FACTION.TXT`, such as "King of Daggerfall")
and **court** (the province's named people), type, place on the world map,
its **map id**, **location id** and **index** in its region's list (what
Daggerfall Unity's location files and quests know it by), whether the travel
map shows it from the start, its climate, its size in cells,
whether it is a **port** (its bank sells ships), its **arrival points** (the
start markers among its cells' loose flats: fast travel puts the player at the
one nearest to where they come in), the dungeon under it (click to open the
dungeon), its **town map** (the map the player sees in town, drawn from its
cells' own maps in the colours the game gives temples and guild halls, shops,
taverns and houses; hover it to see what stands where), its buildings by type,
its **named buildings** by name (click one to select it and point the camera at
it, double-click to look inside), and its cells (hover to highlight one,
double-click to open it in a window of its own). The **Climate** list
draws it in another climate, to see how it would look there, and the **Season**
list in summer or winter; these change the view only.

An outdoor cell opened on its own shows its kind, its objects and buildings,
its town map, your name for it, and **Used in**: every location built with it (click one to
open it). It is drawn in the woodlands climate, in summer, unless others are
chosen. It opens in the same editor as your own outdoor cells (see
[Your own outdoor cells](#your-own-outdoor-cells)), read-only, as Daggerfall's
dungeon cells open in the cell editor: its parts can be selected and its tools
are there, but using them offers to make a copy.

The entrance window of a dungeon draws each entrance the same way, in the
climate of the dungeon's spot on the world map.

#### Buildings and their insides

Clicking an object in a settlement or outdoor cell selects it, and the
properties then tell what it is: a person outdoors shows who they are (see
[People](#people) below), a start marker that it is an arrival point. A model
that is part of a building shows the building, as the game sees it in that
settlement:

* its **name**, as Daggerfall Unity names it: a location's own list gives each
  shop, tavern, bank, temple, guild hall and palace of its cells (in order, each
  to the next of its type) a name seed, a faction and a quality, and the name
  comes from them (`RMBLayout.GetLocationBuildingData` and
  `FormulaHelper.GenerateBuildingName`): "The Bank of Daggerfall", "Castle
  Daggerfall", "The Mages Guild", "Daggerfall Mail";
* its type, its **quality** (1 to 20), its **faction** and the faction's
  **groups** (see [People](#people));
* its cell and place there, and its **building key**: how quests and saved
  games refer to it (`BuildingDirectory.MakeBuildingKey`: its cell's column and
  row on the settlement's grid, and its place in the cell);
* when it is **open**, as Daggerfall Unity decides it
  (`PlayerActivate.BuildingIsUnlocked`): shops, banks, libraries and palaces by
  the hour (shops never on Sun's Rest), taverns and temples at all hours, guild
  halls by the hour and at any time to members ranked high enough, Thieves Guild
  and Dark Brotherhood houses to members only, houses 2 to 4 from 6:00 to 18:00,
  and never House 1, House 5 or House 6 (the lock must be picked); and whether
  its **people** are away while it is closed, as they are from closed shops;
* for a shop, what it **sells**, as Daggerfall Unity stocks its shelves
  (`DaggerfallLoot.StockShopShelf`): an armorer's armor and weapons, an
  alchemist's gems and ingredients (and now and then a potion recipe), a general
  store's weapons, clothing, books and odds and ends (and a horse and a small
  cart), and so on, each item no rarer than the shop's quality; a furniture
  store sells nothing, having no stock in Daggerfall Unity;
* what is inside.

A settlement's gate (model 446) says so when selected: Daggerfall Unity opens it
from 6:00 to 18:00 and shuts it at night, drawing model 447 instead
(`DaggerfallCityGate`); with **View > Game lighting** it is drawn shut.

Buildings that can be entered show a green box round each entrance (the faces
of their models drawn with door textures), brighter for the one under the
pointer or selected; **View > Building entrances** hides them. Double-clicking
such a building, or **Look inside** in its properties, opens its inside in a
window of its own. Opened from the Interiors list, an inside shows in the main
window instead.

The doors into a dungeon (faces drawn with dungeon door textures, which
Daggerfall Unity makes the way into the location's dungeon) show a red box,
brighter for the model or building under the pointer or selected; **View >
Dungeon entrances** hides them. Only the cells of locations with a dungeon have
them: castles, ruins, crypts, graveyards and the like. A selected model with
one says so under **Dungeon entrance**, with the dungeon it leads into: the
settlement's, or for a cell opened on its own, those of the locations built
with it (click one to open it). Double-clicking such a model in a settlement
opens its dungeon.

A few doors drawn as dungeon doors stand exactly where an exit of their own
building's inside is, so the data means them as doors into the building: the
tops of Castle Daggerfall's two big towers and the doors of its three small
ones. They show a green box like other entrances, and a selected tower says
so under **Doors into its rooms**: Daggerfall Unity goes by the texture alone
and takes the player into the castle's dungeon through them instead.

An inside is laid out as Daggerfall Unity lays it out (`DaggerfallInterior`):
its rooms and furniture (props standing on their stored bottom), its doors,
lights and clutter, its people (shopkeepers, guild members, quest givers) and
its markers, in the climate of the settlement it stands in (always as in
summer), leaving out the stair-blocking model 31000 the game leaves out of 60
buildings in 27 cells. Seven insides (Castle Daggerfall's five towers, and one
building each of BOOKAS00.RMB and LIBRAM00.RMB) store their rooms and doors by
their floor rather than their middle: laid out as stored, as Daggerfall Unity
lays them out, they sit half a storey (1.6 m) too low, under floating
furniture and under the doors outside. They are told by their exits standing
half a storey under the doors outside, shown raised to fit, and marked
**Corrected** in their properties. Clicking an object shows what it is: a person's faction, a marker's
use. The properties tell the building's name, type, quality and faction in the
settlement it was opened from (click the settlement or the cell to open it),
let you see it in another climate, and count what it holds: models, flats,
people, inside doors (the doors between rooms, which open and close; none of
them leads out), exits, enter markers (where the player appears on walking in),
quest markers and quest item markers (where quests put the people and items
they place there), treasure markers and spawn points. **Furniture** lists what
the player can use (`DaggerfallInterior.AddFurnitureAction`): a shop's shelves
hold its wares, a library's, guild hall's or temple's shelves are bookshelves,
chests, wardrobes and drawers are containers to search in any building, and
ladders can be climbed; a selected piece says what it is for. **People** and
**Markers** list them to select. **Used in** lists every settlement built with
the building's cell, with what the building is called there (click one to open
it).

#### People

A person (a flat with a faction, inside or outdoors) shows who Daggerfall Unity
makes of them (`StaticNPC`): their faction; their **gender**, from their flags
inside (bit 32 makes a woman) and from their image's record in `FLATS.CFG`
outdoors; what their image shows (`FLATS.CFG`, for example "beautiful maiden");
whether they are a **child** (a child's image, or the children's faction);
their **race** (their faction's, or else the region's people's); their
faction's **social group** (commoners, merchants, scholars, nobility,
underworld…: how they talk and react to the player) and **guild group** (Mages
Guild, Fighters Guild, Dark Brotherhood…: which guild's services and quests
they give); and their **name**. A person of an individual faction is that named person, whom
quests use, and has the faction's name. Anyone else gets a name made up from
the name bank of the region (with Daggerfall Unity's word lists), seeded by
where their record is in the cell, the building's key and the settlement's
index in its region, so a person has a name only in a settlement, inside a
building opened from one. Daggerfall Unity's own code calls this seed its best
guess at the original game's, so the names are Daggerfall Unity's.

People stand in dungeons too: Daggerfall Unity makes a person of every flat of
the people archives there (the courts of the great castles among them: King
Gothryd, King Eadwyre, Gortwog…). Selected in a cell, such a flat shows the same
details under its faction. Its name is made from where its record is in the
cell and the dungeon's index in its region, so it shows for Daggerfall's own
cells seen in a Daggerfall dungeon (or one a project dungeon replaces) selected
under **Used in**.

The **exits**, the ways back outdoors, are not objects of their own: like the
entrances outside, they are faces of the building's own walls drawn with door
textures. An orange box shows round each (**View > Exits**, or **Show exit
boxes** in the properties, hides them), brighter for the one under the pointer
or selected. Click one, or pick it from the **Exits** list, to select it and
point the camera at it; a selected wall lists the exits it holds. Using an exit
takes the player out of the building's door nearest to them. Walking in by a
door, Daggerfall Unity lands the player in front of the exit nearest to the
enter (or rest) marker nearest to that door (`PlayerEnterExit.TransitionInterior`):
that exit is marked **arrival** in the list, and its properties say by which of
the building's doors.

Dungeons are drawn with the wall and floor textures Daggerfall Unity gives them
where they are (see **View > Dungeon textures**): picked from the dungeon's ids
and the climate of its spot, with the climate's building doors.

#### Your own settlements

A settlement of your own is made in two ways: typed into the search box in
**Settlements** and created with **+** (one empty square), or copied from one of
Daggerfall's: **Make an editable copy** in its properties, **Create a copy** in
its right-click menu in the panel, or dragging it into your project. A copy
keeps the original's cells, its list of buildings (so its shops, taverns and
temples keep their names) and the dungeon under it; it is not placed yet, as the
original's spot is taken.

It opens like Daggerfall's, drawn as the game would draw it, with
**Your settlement** at the top of its properties:

* **Name**, **Type** (city, village, tavern, temple…, which decides its icon on
  the travel map), **Size** (cells from west to east and from south to north,
  up to 8 each: cells keep their place, new squares are empty), **Port** (its
  bank sells ships) and **Travel map** (shown from the start).
* **Map position**: **Map…** opens the world map to choose a free spot, or one
  of Daggerfall's locations to take the place of; **Remove** takes it off the
  map. It belongs to the region of its spot.
* **Dungeon**: the Daggerfall dungeon under it, which its cells' dungeon doors
  lead into (✖ takes it away). Taking the place of a location with a dungeon
  keeps that dungeon.

Its cells are Daggerfall's outdoor cells or your own, laid out in the view as
a dungeon's cells are in the dungeon view:

* Drag a cell from **Settlements > Cells** onto a square of the view to put it
  there.
* Drag a cell of the settlement onto another square to move it there; if that
  square has a cell, the two swap places.
* **Delete** empties the square under the pointer (or the one hovered in the
  cell list). Right-clicking a square also offers **Empty this square**, with
  **Edit this cell…** and **Open on its own**.
* Double-click a cell (or one in the cell list) to edit it in a window of its
  own, with every tool of [Your own outdoor cells](#your-own-outdoor-cells).
  The settlement shows each change as soon as it is finished.
* One of Daggerfall's cells opens there read-only. Changing it offers to copy
  it for this settlement (*You cannot edit outdoor cells from Daggerfall*): the
  copy takes its place in that square, and the window goes on editing the
  copy.

When a cell brings shops, taverns or other named buildings, the settlement's
list of buildings gains an entry for each, with a name of its own, as
Daggerfall Unity hands names out by the list.

#### Shaping the land

The land under a settlement of your own and round it can be raised and
lowered into hills, banks, hollows and ditches, and so can the land under an
outdoor cell of your own (its **Land** tool, see
[Your own outdoor cells](#your-own-outdoor-cells)), which goes with the cell
into every settlement that uses it. **Land**, under **Your settlement** in a
settlement's properties, has:

* **⛰ Shape the land**: while it is on, holding the left button in the view
  shapes the land under the brush, drawn as a ring on the land with the
  height under its middle by the pointer, instead of moving cells. The right
  button still turns the view.
* The brush's tool:
  * **Raise** and **Lower** raise or lower the land under the brush, most in
    its middle; holding Shift does the other.
  * **Smooth** evens out bumps and dips.
  * **Flatten** brings the land to the height where the stroke began, for
    flat ground on a slope.
  * **Set height** brings it to the **Height** chosen, in metres above the
    town's floor (below it when less than 0).
  * **Roughen** makes it bumpy.
* **Size**, how far the brush reaches (3 to 150 metres; `[` and `]` change
  it too), and **Strength**, how fast it works.
* **Undo** and **Redo** (Ctrl+Z, and Ctrl+Y or Ctrl+Shift+Z, in the view),
  one step a stroke.
* **Level the town** puts the land under the town's cells back at its floor;
  **Flatten everything** takes every change away (when its cells have land of
  their own, **Take away the town's shaping** takes away the changes made in
  the settlement, and the cells' land stays).

A settlement stands on its cells' land, shown in its view, with its own shape
laid on top: where two cells with land of their own meet, the land is the
average of theirs, and shaping the settlement changes only its own shape (a
cell's hill levelled in one town is still there in another). A cell's land
changed in a cell window shows in the settlement when the stroke ends.

The view shows the land of the town's whole map pixel (the square of land
Daggerfall Unity makes at once, 819.2 metres a side). Its very edge stays as
the game makes it, to meet the land of the pixels next to it. Buildings, trees
and the other objects of the cells keep their heights: land raised under a
building buries it, land lowered leaves it in the air, so shape the land
round them, or leave it at the town's floor where they stand. The cells'
ground tiles (roads, grass, dirt) follow the land.

In the game, Daggerfall Unity makes the land under a town flat and blends it
into its hills round it; the shape is laid on top of that, so round the town
the game's own hills lie under it. The settlement stands where it would on
flat land. Only a mod built as a `.dfmod` shapes the land (a script in it
does), and tests do too (see [Testing in Daggerfall Unity](#testing-in-daggerfall-unity)).
The shape is saved in the project, as rows of heights in centimetres over the
part of the land that was changed.

#### Your own outdoor cells

An outdoor cell of your own is made in two ways: typed into the search box in
**Settlements > Cells** and created with **+** (plain ground, nothing on it),
or copied from one of Daggerfall's: **Make an editable copy** in its
properties, **Create a copy** in its right-click menu in the panel, or dragging
it into your project. A copy keeps everything the game reads of the cell: its
buildings with their insides, people and doors, its loose models and flats,
its ground, trees and town map. Each cell of your own goes by a block name made
from it, such as `DDM00017.RMB`, which settlements, exports and tests know it by
(its properties show it).

It opens like Daggerfall's, drawn as the game would draw it, in a climate and
season of your choice, with four tools in its properties:

* **Select and place**: click a building, model or flat to select it (Shift
  adds to the selection or takes out), drag to move what is selected over the
  ground, **Q** and **E** (or **R**) turn it a quarter round, **Delete** removes
  it and **Ctrl+D** copies it. A building moves and turns as one, its inside
  with it; its flats stay where the turn takes them. The properties of one
  selected part give its place, height and turn in figures, and a building's
  type and quality. **Snap moves to** makes moves go in steps (up to a ground
  tile). The asset palette along the bottom places models, flats and prefabs
  with a click, as in a dungeon cell (outdoors there are no lights: a lamp is a
  flat of archive 210, which Daggerfall Unity lights at night). Drag a building
  from **Settlements > Interiors** in the project panel onto the cell to add
  it there, with its inside.
* **Ground**: click or drag to paint the ground's tiles with the tile chosen
  from the climate's (turned or flipped as ticked); **Land around** leaves a
  tile to the land around the settlement, as Daggerfall does round walled
  cities. Right-click a tile to take its look.
* **Trees**: click or drag to plant the climate's tree, rock or bush chosen,
  one to a ground tile, or take them away (**No tree**). Right-click a tile to
  take its tree.
* **Land**: hold the left button to raise, lower, smooth, flatten or roughen
  the land under the cell with a brush, as a settlement's land is shaped (see
  [Shaping the land](#shaping-the-land)), to its very edges; **Flatten
  everything** takes it all away. The cell's land goes with it into the
  settlements that use it (where it meets another cell with land of its own,
  the land is the average of theirs). Its buildings, models and trees keep
  their heights, but what is placed from the asset palette is put on the land,
  and the ground and trees are painted where the pointer meets it. The land has
  undo steps of its own (**Ctrl+Z** while the Land tool is chosen).

Every change is one step of **Ctrl+Z** (undo) and **Ctrl+Y** (redo). Changes to
buildings, models and trees draw the town map again: each building in the
colour of its type, as the game shows it, and loose models and trees marked as
Daggerfall's maps mark them, so wandering people keep off them. Daggerfall's
own maps were drawn by its tools and are not matched exactly (most of a
building's pixels agree). The game counts a cell's loose models and loose
flats in a byte, and has room for 32 buildings; the properties show how many
it holds of each.

Drag the cell from the project panel onto a square of one of your settlements
to use it there; its properties list the settlements using it. **▶ Test**
tests it on its own. Deleting it empties the squares that used it.

##### Your own buildings and their insides

Select loose models (and any flats with them) in your outdoor cell and click
**Make a building**: they become one building, standing where they stood, a
house (House 2) until you choose its type. With a building also selected,
**Add to the building** joins them to it instead. The player walks in through
the faces of a building's models drawn with a building door texture, so give
it one of Daggerfall's models with a door (the doors show as green boxes);
models you imported have none.

Double-click a building of your cell, or click **Edit inside…** in its
properties, to edit its inside in a window of its own. An inside is edited as
a dungeon cell is. Click to select (Shift adds), drag to move across, use
**Q** and **E** (or **R**) to turn, **Z** and **X** to raise and lower,
**Delete** to remove and **Ctrl+D** to copy. **Z** and **X** go by the
**Snap moves to** step (0.1 m when it is off), or with Shift by 3.2 m, about a
storey; while placing they raise and lower what is being placed. A part's
place, height and turn are in the properties, with a marker's use and a
person's gender and faction. The asset palette along the bottom places models
(its **Interior Models** tab lists the room pieces, furniture, clutter and
inside doors Daggerfall's insides use), flats, markers and people. Changes are
steps of the cell's own **Ctrl+Z** and **Ctrl+Y**, in either window.

The outliner on the left lists everything in the inside: the object lists you
made first, then rooms and walls, props, inside doors, flats, markers and
people. Click a row to select it, Ctrl+click to add or take away, Shift+click
for every row in between. Right-clicking something, there or in the view, opens
the same menu a dungeon cell's objects have: **Rename**, **Duplicate**,
**Delete**, **Select All Within**, **Create Object List**, **Create Prefab**,
**Break Prefab** and **Combine Objects**. They work as they do in a dungeon
cell, with these differences:

* Nothing inside a building has an action, so the action entries are left out.
* Prefabs are shared with dungeon cells. A prefab placed inside stays together
  in its green box until you break it up, and its people keep their gender and
  faction; lights are left out, as insides have none of their own (place a lamp).
* **Combine Objects** keeps separate what the game would no longer recognise:
  rooms with an exit, inside doors, shelves, containers and ladders, as well as
  flats, markers and people. The new model keeps the textures of the climate
  the cell is shown in, and no longer changes with the climate.
* Names, prefabs and object lists are saved in the project with the inside, and
  stay out of what is exported: the game has no place for them.

Pieces snap together as in the dungeon editor, when placed and when one is
dragged: a room, wall or stairs onto the open edge of a piece next to it, an
inside door into a doorway (learned from Daggerfall's insides when the game
data loads). What it snaps to is outlined in green. A model with an exit (a
face drawn with a door texture) brought within 3 m of a door into the building
snaps to stand its exit just inside that door, facing it, as Daggerfall's own
insides have them: 0.15 m in (the wall's thickness), floors level. A door an
exit already stands at is taken. Furniture does not snap. Hold Alt to place or
move without snapping.

An inside can reach past its building's outside walls: the game lays it out on
its own, out of sight of the outdoors, and many of Daggerfall's own insides are
bigger than their buildings.
**Start from another inside** copies the inside of another building in place of
this one: any of Daggerfall's, or one you made or changed in an outdoor cell of
your project. It fits that building's outside model, so use the same model, or
move the inside to fit.

The window draws the ways in and out as Daggerfall Unity uses them. The inside
is laid out in the space of the outside model the player walks in by, so each
door into the building (green, labelled **Entrance 1**, **2**…) shows where it
stands inside, and **Show the outside** draws the building's models faded
round the inside to line the two up. Walking in, the game finds the enter (or
rest) marker nearest to the door and lands the player in front of the exit
nearest to that marker; a dashed line from each entrance shows the way. The
exits are the faces of the inside's models drawn with door textures (orange);
leaving by one puts the player outside the building's door nearest to it. Under
**Ways in and out** the properties list them and say what stops the building
from being entered or left: no door outside, no models inside, no enter
marker, no exit.

### Projects

Cells, dungeons, settlements and outdoor cells from Daggerfall open read-only.
Trying to change one (moving, placing, deleting or editing an object, painting
an outdoor cell's ground or trees, or filling, moving or emptying a
settlement's squares) shows *You cannot edit cells from Daggerfall* (or
*dungeons*, *settlements*, *outdoor cells*) with **Create a copy** and
**Cancel**. A copy is named after the original with `-Copy` added, for example
`N0000004-Copy` or `Privateer's Hold-Copy`, and opens in place, looking as the
original did, so the change can be made again. Right-clicking a Daggerfall
entry also offers **Create a copy**.

The cells in a dungeon are Daggerfall's own cells too, so they stay read-only
even in a copied dungeon. Changing a cell in a Daggerfall dungeon copies both
the dungeon and that cell (*You cannot edit dungeons from Daggerfall*);
changing a Daggerfall cell in a copied dungeon copies just the cell for that
dungeon. The cell copy is an ordinary project cell the dungeon now uses, and
each such cell belongs to one dungeon: duplicating the dungeon duplicates its
cells too, and deleting the cell puts the Daggerfall cell back.

Settlements work the same way. Changing a cell in the cell window of a
Daggerfall settlement copies both the settlement and that cell (*You cannot
edit settlements from Daggerfall*); changing a Daggerfall cell of your own
settlement copies just the cell, which takes its place in that square.
**Make an editable copy for …** in the cell window's properties does the same.

Copies belong to the project and are listed loose at the top level of the
project panel. Right-click them to open, rename, duplicate, move or delete them,
and use **New folder** (or right-click a folder) to organise them into folders,
which can be nested and renamed.

Entries can also be dragged: onto a folder to move them into it, onto another
entry to place them just before it, or onto the empty space below the list to
move them to the top level. Dragging a Daggerfall cell or dungeon into the
project adds a copy where it is dropped. Cells can also be dragged into an open dungeon (see
above).

**File > Save project** (Ctrl+S) and **Save project as…** (Ctrl+Shift+S) write
a `.ddm` project file; **Open project…** and **New project** switch projects,
asking first if there are unsaved changes, as closing the program does. The last
project is reopened on the next run, and a `.ddm` file can be passed on the
command line. Project files are JSON. A dungeon refers to the project cells it
uses by id; its other cells are read from the game data when it is opened. A
dungeon's location (map position, location type, discovered and entrance) is
saved with it.

To pass on only part of a project, with the custom models it uses, export it:
see [Exporting and importing project files](#exporting-and-importing-project-files).

### How dungeon cells join

Daggerfall can put its dungeon cells side by side in any order because they all
have the same eight doorways on their edge, two on each side:

| Doorway | Along the side | Height of its floor |
| --- | --- | --- |
| Upper | 16.0 m (640 units) | 32.0 m (1280 units) |
| Lower | 35.2 m (1408 units) | 12.8 m (512 units) |

Along the north and south sides that is measured from the west corner, along
the east and west sides from the south corner, so a doorway always meets the
one of the cell beside it. Each is 1.2 m wide and 2.2 m high.

* Every interior (`N`), water (`W`) and border (`B`) cell has all eight.
* No side of a border cell leads to another of its sides, so one on every side
  that is left free closes a dungeon. Daggerfall closes its own this way; only
  Lysandus' Tomb leaves a side open.
* Special cells (`S`) are hand-made, often for one dungeon; 13 of the 40 have all
  eight. Cells of the interior variant (`M`) have none and stand alone, as in
  cemeteries.

**View > Expected Doorways** in the cell editor shows where a cell of its
category should have them, with a box the size of the doorway on the cell's
edge: **green** where the cell has the doorway, **blue** and labelled
**Expected doorway** where it does not yet (nothing is open there, or something
stands in it). Until you change it, it is on for your own cells and off for
Daggerfall's; after that your choice holds for both. It is greyed out for `M`
cells, which need none. It follows the category chosen in the cell's
properties.

### Random dungeons

**Random…** in the project panel, or **File > New random dungeon…**, opens a
window that lays out a dungeon by those rules, as Daggerfall's own are: interior
cells in a random shape, each used once, with a border cell on every side left
free. The player starts in one of the interior cells. The window has:

* its **name**, and its **type**, which decides its enemies and treasure
  (**Random** picks any but a cemetery, which Daggerfall builds from other cells);
* how many **interior cells** it has, 1 to 16 (Daggerfall's random dungeons have
  two to four, those of the main story up to nine); the border cells come on top;
* **With water**: uses cells with water for one interior cell in three, as
  Daggerfall does;
* **My own cells first**: uses each of the project's interior, water and border
  cells that fits, then Daggerfall's. A cell fits with all eight doorways, and a
  border cell only if none of its sides leads to another; pointing at the box
  says which do not fit and why. They are used as they are, not copied, so
  changing one later changes every dungeon it is in. The dungeon starts in a cell with an exit door
  and a start marker, so if none of yours has both, one of Daggerfall's is used;
* a map of the dungeon, north up: point at a cell for its name.

**Shuffle** lays out another one. **Create dungeon** adds the dungeon on the map
to the project and opens it. From there it is an ordinary dungeon: cells can be
moved, added, deleted and changed. It has no place in the world until you choose
one under **Location**.

### Exporting and importing project files

**File > Export Project Files…** puts the parts of your project you choose in
one compressed `.ddm` file, to use in another project or give to someone. Its
window lists, each with a tick box:

* **Dungeons** and **settlements**, with their place on the world map;
* **Dungeon cells** and **outdoor cells** of your own;
* **Interiors**: each building in your outdoor cells with an inside you made or
  changed;
* **Custom models**, imported or combined, with their textures.

What is open when you choose it starts ticked. What the ticked items need goes
along and is marked *(needed)*: the cells a dungeon or settlement is built with,
and the custom models cells use. If they show images that came with a Daggerfall
Unity mod, a box under the lists includes those too; without them, they show
only for someone who imported that mod. A dungeon's own music file and sky image
stay out, and so do the folders your models came from.

**Import > Import Project Files…** lists what such a file holds, all of it
ticked, and brings what you leave ticked into your project, in a folder named
after the file:

* Nothing you have is replaced or changed. A custom model just like one you
  have is not added again.
* A dungeon or settlement whose spot on the world map is taken by another of
  your project comes in without one; choose it under **Location**.
* An interior comes in as an outdoor cell with that building alone. To use it in
  a building of yours, open that building's inside and choose it under
  **Start from another inside**.
* What needs a look afterwards is listed at the end, such as an entrance your
  Daggerfall does not have.

An exported file has the same extension as a saved project but is not one:
**Open project…** opens the import window for it instead, and exporting does not
write over a saved project.

Files from others are checked before anything in them is used, and one that
fails a check is refused whole:

* It must be a complete, undamaged gzip file with nothing after its end, of at
  most 256 MB. Unpacking stops at 1 GB, or at 200 times the file's size once
  past 16 MB, so a small file cannot fill the memory.
* Every number in it (ids, places, sizes, counts) must be in the range the
  editor and the game can handle, block names must be in Daggerfall's own form,
  and a dungeon or settlement must come with the cells of its own it uses.
* Images must be PNG, at most 8192 pixels a side, and are saved again rather
  than copied. Names lose control and invisible characters.
* It cannot hold programs or scripts, and nothing in it can name a file to open
  or write on your computer.

### Importing Daggerfall Unity mods

**Import > Import Daggerfall Unity mod…** brings what a Daggerfall Unity mod
(a `.dfmod` file) holds into your project, to look at, change and build on.
The window opens in Daggerfall Unity's own mods folder when its folder is
known. The mod itself is not changed. A window lists what the mod has that a
project can use, each with a tick box:

* **Locations**: dungeons and settlements the mod adds
  (`locationnew-….json`) or puts in the place of Daggerfall's
  (`location-<region>-<index>.json`). A location with a dungeon becomes a
  project dungeon, laid out with its cells; any other becomes a settlement,
  with its cells and list of buildings. Each is placed where the mod puts it,
  taking the place of Daggerfall's location for a replacement. A dungeon's
  way in is the Daggerfall dungeon built with the same outdoor cells; when the
  mod gives it outdoor cells of its own, choose an entrance in its properties
  (the import says which).
* **Dungeon cells** (`<NAME>.RDB.json`) and **outdoor cells**
  (`<NAME>.RMB.json`): each becomes a cell or outdoor cell of your project.
* **Replaced buildings** (`<NAME>.RMB-<index>-building<n>.json`): each
  outdoor cell of Daggerfall's the mod changes comes in as an outdoor cell of
  your project with its buildings replaced, as Daggerfall Unity reads it.
* **Models**: the mod's prefabs named after a model id become imported models
  (under **Custom Models** in the asset palette), each part with its
  material's image, or the image the mod gives it at run time (a Daggerfall
  image, or one of the mod's own named after an archive).
* **Images**: the mod's images for texture archives Daggerfall does not have
  (`<archive>_<record>-0`), such as new flats: they show in the editor and
  are listed under **All Flats** in the asset palette. The game shows them
  only while the mod is installed; an export does not carry them.
* **Models of other mods**: models the mod's cells use that neither it nor
  Daggerfall has, which it counts on another mod for. "Dungeons of
  Daggerfall", for one, builds its ruins on the hills and cliffs of "RMB
  Resource Pack" (90 metres across and up to 44 high) without carrying them:
  brought in without them, its towers stand in the air. They come only from
  mods you imported before (models of yours imported with the mod itself).
  While the window is open, the editor looks for them in those mods (a few
  seconds; **Import** waits for it), and lists each with the mod it was
  found in. They come in as imported models, as the mod's own do, and the
  cells use them; one brought in before from the same mod is used again.
  Models found only in mods beside it that you have not imported stay out:
  the window names the mod that has them, in orange, so you can import them
  from it first and then this mod. Any found in no mod are named too: they
  will be missing. In the game they show only while that other mod is
  installed too.

The lists scroll, and the window can be made any size by dragging its edges or
corners. A search lists only what it finds, and **Tick all** and **Tick none**
then change only that.

Locations, cells and replaced buildings are ticked to start with, models and
images are not; what the ticked items need of the mod
comes in too (the cells a location is built with, the models and images its
cells use, and the models of other mods they use). Everything goes into a folder named after the mod. The cells
brought in use the imported models' new ids. The mod's files that cannot be
read are listed (some mods carry empty files, or a model without a mesh), and
so are dungeons whose entrance needs choosing.

The editor reads mods built as Daggerfall Unity's mod builder builds them:
Unity 2019 asset bundles compressed with LZ4, with their objects' type
trees. Textures in RGB, RGBA, DXT1 and DXT5 are read; other formats leave a
model's part in its material's colour.

### Exporting to Daggerfall Unity

**File > Export to Daggerfall Unity…** turns the project into a
[Daggerfall Unity](https://www.dfworkshop.net/) mod that adds the project
dungeons and settlements you choose to the game, as new locations or in the
place of Daggerfall's. The window has:

* **Mod**: the mod's title, version, author, contact and description, shown in
  Daggerfall Unity's mod list. They are saved with the project.
* **Dungeons**: every project dungeon with a tick box; the ticked ones go into
  the mod. Only dungeons placed on the world map can be ticked (placed ones start
  ticked). A ticked dungeon also needs an entrance, a dungeon type, one start cell
  with an exit door, a free spot in a region, and a name no other location of its
  region has. The start cell also needs a start marker or an enter marker, or
  Daggerfall Unity has nowhere to put the player and does not load the dungeon.
  Anything missing is listed under it, and the export waits until it
  is fixed or the dungeon is unticked. **Check again** re-checks after changes.
  Notes in yellow under a dungeon say what the game does differently from the
  editor without stopping the export: the doors it switches off, (for a
  dungeon replacing Castle Daggerfall) whether its foyer doors fix still works,
  and a dungeon with no quest marker or quest item marker, which quests never
  choose.
* **Settlements** (when the project has any): every project settlement with a
  tick box, as for dungeons. A ticked settlement needs every square filled, a
  free spot in a region (or a location of Daggerfall's to take the place of),
  and a name no other location of its region has: Daggerfall Unity cannot load
  a region where two locations share a name. Each becomes a location file in
  `WorldData`: `locationnew-<name>-<region>.json` for a new location, or
  `location-<region>-<index>.json` in the place of one of Daggerfall's, which
  keeps that location's ids, map id, type and travel map setting, as the game's
  own map table still knows it by them (the yellow notes say so). Its list of
  buildings lists every building of its cells in order, each named one with
  the name, faction and quality the game hands it. A location is replaced only
  once: a settlement and a dungeon of the project cannot both replace it. Your
  own outdoor cells in it are written beside it as block files
  (`WorldData/DDM00017.RMB.json`, named after the cell: see
  [Your own outdoor cells](#your-own-outdoor-cells)), with the imported models
  they hold when a `.dfmod` is built. A settlement whose land is shaped (see
  [Shaping the land](#shaping-the-land)) puts a script in the mod,
  `<mod>Land.cs.txt`, which shapes the land of its map pixel when the game
  makes it.
* **Output**: the folder to export into. A folder named after the mod is made
  there, holding:
  * `WorldData/location-<region>-<index>.json` for each dungeon that replaces
    one of Daggerfall's: the file Daggerfall Unity reads instead of that
    location. It keeps the location's index, map id, location ids, position,
    climate and name, so quests and saved games still find it, with the
    project dungeon's cells, entrance, type and settings;
  * `WorldData/locationnew-<dungeon>-<region>.json` for each other dungeon: its
    location, entrance (the above-ground blocks of the Daggerfall dungeon chosen
    as entrance), climate and grid of cells;
  * `WorldData/<BLOCK>.RDB.json` for each project cell the dungeons use, under a
    new block name: the letter of the cell's category and a number from
    9000000 up, for example `N9000004.RDB`. Daggerfall's own cells are used by
    their own names and are not exported;
  * `Models/<id>_model.json` and `Models/<id>_texture_<n>.png` for each of your
    imported models the cells use (in an export for a `.dfmod` only);
  * `<mod>.dfmod.json`, the mod's manifest, and a `README.txt` listing what is in it.

  The `WorldData` files work as they are when copied into Daggerfall Unity's
  `DaggerfallUnity_Data/StreamingAssets/WorldData` folder, without a mod.
* **Files only** or **Build a .dfmod with Unity**: whether to also pack the
  files into a `.dfmod` (a Unity asset bundle). With **Files only**, if a ticked
  dungeon has custom music, the window warns that custom music is not supported
  in loose files and those dungeons fall back to the game's own music; if one has
  a skybox, it warns that skyboxes do not work in loose files and those dungeons
  stay black; if one has scaled objects, it warns that scaled objects do not
  export in loose files, only in a `.dfmod`, and they keep their usual size; if
  one uses custom models, it warns that loose files cannot carry them and they
  will be missing in the game; if a ticked settlement's land is shaped, it
  warns that shaped land does not work in loose files and the settlement
  stands on the land as the game makes it. The export still goes ahead. An export for a `.dfmod` leaves scaled objects out of
  the `WorldData` cells (the mod's script adds them), so for loose files export
  with **Files only**. Tick the platforms to build for;
  each gets its own `.dfmod` in a `Windows`, `Linux` or `macOS` folder next to the
  files, and **Copy to Mods folder** also puts this computer's build into
  Daggerfall Unity's `Mods` folder.
* **With Unity**, the `.dfmod` is built by running the Unity editor in the
  background, as Daggerfall Unity's Mod Builder does. It needs Unity 2019.4 (Daggerfall Unity uses 2019.4.40f1),
  installed with Unity Hub and signed in to a licence. **Find** looks for
  editors installed by Unity Hub. Each platform needs its build support installed
  in the editor. The first build makes a small Unity project to build in (in the
  local application data folder) and takes a few minutes; later builds take about
  a minute. The build makes each custom model the cells use a prefab named after
  its id (its mesh, a material for each of its images, and a collider), which
  Daggerfall Unity puts wherever a cell uses that model, as it does for any
  mod's models; the cells also tag the model `COL`, which gives it a collider.

The output folder, Unity editor and platforms are remembered between runs.
Block names, location ids and the mod's GUID stay the same from one export to
the next, so saved games keep working with an updated mod. A new dungeon's
location id is picked from its map pixel, in the project's order, the same
whichever dungeons are exported with it (the dungeon textures depend on it).

Castle Daggerfall has a fix in Daggerfall Unity: a player who teleports into
the castle can open the two magically held doors in its foyer (model 55004 in
its start cell, `S0000160.RDB`), so they are not locked in the throne room.
The game finds the doors by their ids, which are the cell's position in
`BLOCKS.BSA` plus the doors' offsets in it. A project dungeon replacing Castle
Daggerfall that uses its own copy of that cell, with the doors where they
were, exports the cell with the original cell's position and the doors'
original offsets, so the fix still works. If the doors were moved or removed,
or the copy has more objects than fit under the original cell's ids, the
export window says the fix will not work.

### Testing in Daggerfall Unity

**▶ Test**, at the right of the bar along the bottom of the window, plays
the cell, dungeon or settlement that is open in Daggerfall Unity, starting at
its entrance with no-clip on (the console's `tcl` turns it off). It needs
Daggerfall Unity's folder (**File > Set Daggerfall Unity folder…**).

With no-clip you fly where you look with the mouse, three times as fast as
the game's own levitating. The mouse wheel makes flying faster or slower, and
holding Run (Shift) flies three times as fast again. Jump and Crouch (or Page
Up and Page Down) go straight up and down.

* A **dungeon cell** becomes a dungeon of that one cell, of the kind of the
  first of Daggerfall's dungeons that uses it, and you start inside it. A cell
  with no start or enter marker gets a start marker for the test.
* An **outdoor cell** stands on its own on flat, bare land, and you start at
  the clear spot nearest its middle.
* A **dungeon** asks first. *On its own* puts it on an empty spot of the map
  with flat, bare land around, and you start inside at its entrance. *Where
  it is* starts outside at its entrance where it is on the world map, to walk
  in; a project dungeon is exported for this as an export of loose files
  would be, so it must be placed and ready to export.
* A **settlement** asks too. *On its own* sets it down on flat, bare land and
  starts you at the clear spot nearest its middle; *where it is* starts you
  where travelling there arrives. A settlement of your project is tested where
  it is as it would be exported, so it must be placed and ready to export; on
  its own, every square needs a cell. Either way, its land is shaped as in
  the editor. (A location set down on its own whose name
  its region already has gets " (test)" after its name, as Daggerfall Unity
  cannot load a region where two locations share a name.)

Outdoor tests start in the season the view is drawn in, with clear weather.

Your own Daggerfall Unity is not changed. Tests run in a copy of it kept in
your local application data (`DaggerfallDungeonMaker/TestGame`), made the
first time and again when Daggerfall Unity is updated. The copy runs in
Daggerfall Unity's portable mode, so its settings, saved games and log stay
in its own folder; it starts from your settings and key bindings, without
your mods. A small mod of the program's own starts the test; it is built
with Unity 2019.4 the first time, as for exporting a `.dfmod`, and again when
a new version of the program changes it.

A test shows everything a `.dfmod` export would: imported models, a
dungeon's own music and sky, its chosen song, and scaled objects at their
size. When cells or a dungeon have any of those, the test also builds a small
mod of them with Unity, as an export does (a minute or two). The last few of
these builds are kept (in `DaggerfallDungeonMaker/TestContent`), so testing
again without changing them starts straight away. Moving objects needs no new
build, but changing scaled objects, imported models, music or the sky does.
A dungeon tested on its own stands somewhere else on the map, so the game may
give it other wall and floor textures than where it is placed.

### Enemy markers

Random enemy markers (`TEXTURE.199` record 15) do not name an enemy: the game
picks one from a table for the dungeon's type (crypt, orc stronghold, vampire
haunt, …) and the player's level. Markers below the cell's water level use a
separate underwater table (mostly slaughterfish and dreugh) in every dungeon;
the water level comes from the cell's start marker, as in the game. Every
dungeon's type is read from `MAPS.BSA` and shown in its title and tooltip.
Selecting a random enemy marker lists the enemies it can become, with their
chances for a player level you choose (type it, drag it or scroll over it);
hovering one shows the likeliest three. Above water this needs the cell to be
opened from a dungeon. The chances follow the original game's dungeon pick,
which Daggerfall Unity uses by default and which gives the same enemies each
visit for a given dungeon and player level. The tables are built into the
original executable rather than the data files, so they are taken from
Daggerfall Unity (`src/encounters.rs`).

Fixed enemy markers (record 16) store their enemy in the cell itself. Selecting
one shows what it spawns, whether it is hostile or passive (attacks only when
provoked) and, for human classes, its gender; hovering one shows the enemy too.
The same enemy appears in every dungeon that uses the cell. In a project cell
all three can be changed under **Spawns**, and **Nothing** switches the marker
off without deleting it. Fixed enemy markers placed from the asset palette start
as a rat (enemy 0).

### Customising a cell

The **asset palette** along the bottom lists everything that can be placed:

| Tab | Contents |
| --- | --- |
| ★ Favorites | The assets you marked as favorites, of every kind, in the order marked |
| ▣ Prefabs | Your prefabs: groups of objects to place together (see above) |
| Dungeon Models | Every model used in Daggerfall's dungeon cells, most widely used first |
| Exterior Models | Every model Daggerfall uses outdoors (buildings seen from outside, walls, scenery, dungeon entrances), from its RMB blocks, most widely used first |
| All Models | Every model in `ARCH3D.BSA` |
| Flats | Sprites used in cells: torches, furniture, people, treasure |
| All Flats | Every image of Daggerfall's flat archives, including the ones no cell uses (more people, furniture, plants, statues, crops, trees); search by archive name, such as "Plants" |
| Markers | Editor markers: start/enter points, enemy spawns, quest and treasure markers |
| Lights | A point light |
| Custom Models | The models you imported with **Import > Import Model…** (see below), and those made with **Combine Objects** (see above) |

**Import > Import Model…** imports a 3D model of your own, as Blender and most
3D programs export it:

* a **Wavefront OBJ** file, with its MTL materials and their textures (PNG, JPG,
  BMP or TGA). An OBJ file holds no image itself: it names its MTL file, which
  names each material's texture. Both are looked for where the files say, then
  by their names (whatever their case) beside the model, in the folder the name
  gives, or in a `textures` (or `tex`, `images`, `maps`, `materials`) folder
  beside it; options written before a texture's name in the MTL file are
  skipped;
* a **glTF** file: a `.gltf` with its `.bin` buffers and images next to it, or
  a single `.glb`. The meshes are placed as the file's scene places them (each
  node's position, turn and scale); each material is drawn with its base colour
  texture (tinted by its base colour, and moved by `KHR_texture_transform`) or
  in its colour. Files that need Draco mesh compression or other extensions
  the editor cannot read are refused with their names: export them again
  without those;
* a **Blender** file (`.blend`). Only Blender reads its own files reliably, so,
  as Unity does, the editor runs Blender without a window to export the file
  as glTF, then imports that. The status bar shows the conversion going on; the
  editor stays usable meanwhile. The export takes what the file's view layer
  shows (hidden objects are left out), with modifiers applied, without
  cameras, lights or animation, and does not run scripts saved in the file.
  Blender (free from [blender.org](https://www.blender.org)) must be
  installed: the editor finds it where Blender's installer, the system's
  packages or Steam put it, or on the `PATH`; **Import > Locate Blender…**
  chooses another one (its tooltip says which is in use).

If a model names a material file or texture that cannot be found or read, it
is still imported, its parts drawn in their colour. If its MTL file was not
found, a message asks whether to find it: the file chosen (whatever its name or
folder) gives the model its materials, the OBJ file being read again with it
(textures are then looked for beside the MTL file first, then beside the
model), keeping the model's id and name. Otherwise, a message says which
textures are missing and offers to choose the texture image at once.

A model's texture can also be chosen (or replaced) at any time: right-click it
under **Custom Models** and choose **Change texture…** (for a model of several
parts, one part, or every part without a texture). It takes an image, laid on
the model as its texture coordinates say, or an MTL file, used as above (if the
OBJ file the model came from is gone, the MTL file's materials go to the parts
of the same names, or its one material to every part). Either is saved with the
model and taken into the game by a `.dfmod` export.

**Delete model…** in the same menu deletes an imported model, after asking:
its saved files are removed from the application's data folder (the file it was
imported from is not touched) and it leaves **Custom Models**. If the project's
cells or your prefabs use it, the question lists where, and those copies are
removed too (save the project to keep that). Its id is never given to another
model, so a project file that still places it never shows a different model.

One unit is a metre, with Y up. Like Unity's own OBJ and glTF importers, the
editor mirrors the model into the game's left-handed space, so it looks in the
game as it did in the program it was made with. A material without a texture
is drawn in its colour. The model gets an id of its own, from 8000000 up, is
named after its file (right-click its tile to rename it) and is listed under
**Custom Models**, to place, snap, turn and scale like Daggerfall's models.
Imported models are converted once and kept in the application's data folder
(`custom_models`), so every project can use them; a project using one needs it
imported on the computer that exports it. Only an export for a `.dfmod` takes
them into the game (see above).

The list is built from your own game data when the ARENA2 folder is loaded.
Any tile can be marked as a **favorite**: hover it and click the ☆ in its
top-right corner (or right-click it and choose **Add to favorites**). Favorites
keep a gold ★ on every tab and are listed together on the **★ Favorites** tab;
clicking the ★ again (or **Remove from favorites**) unmarks one. Favorites are
saved with your settings, like your names for cells and models.
Click a tile to arm it; a green ghost follows the mouse over the cell surfaces.
Left click places it (Shift+click to keep placing), Q and E (or R) turn it
90° anticlockwise and clockwise, Esc cancels.

A model being placed **snaps** to the models already in the cell where their
open faces meet, and the face it snaps to is outlined in green. Open faces are
worked out from each model: the parts of its upright sides that its own
polygons leave uncovered, such as a corridor's ends or a doorway in a room's
wall. Two openings facing each other join flush, with their floors level; a
narrower opening can slide along a wider one. Thin models such as doors fit
into an opening, standing on its floor, and into the doorways inside pieces
where Daggerfall's own cells put doors (learned from every cell when the game
data loads), turned the way those doors are. The closest match in size wins,
then the nearest. An opening another piece is joined to is taken and not
snapped to again; so is one a door stands in, for another door (a door still
goes between two pieces, and a piece still joins one with a door in it). Hold
Alt to place without snapping. **Grid lock** on the menu bar (or G) snaps objects to the grid while they are
moved or placed: the position along the dragged axis lands on a grid line,
which is drawn faintly at the chosen step (0.4, 0.8, 1.6 or 3.2 m, that is 16,
32, 64 or 128 game units). Placed objects appear in the outliner under the quarter of the cell they
are placed in, and can be moved, rotated, duplicated, deleted and undone like any other object.

An opening of a hall or room piece that joins nothing and leads out into
empty space gets a **yellow pane** over it, in the cell editor and in the
dungeon view, and the dungeon's properties warn **Not all rooms are closed**,
naming the cells. It is only a warning: saving and exporting work as before.

In a dungeon, each of the standard doorways on a cell's edge (see
[How dungeon cells join](#how-dungeon-cells-join)) is checked too. It gets a pane
if the player can reach it and no cell is beyond it, or one without a doorway
there. To close it, put another cell on that side, or a border cell to end the
dungeon there. The outer doorways of a border cell count only if the cell leads
to them from inside the dungeon, which Daggerfall's never do.

An opening of a piece counts as closed when another piece's opening is joined
to it, or when most looks out through it (from its middle and four points
around it) meet a wall of the piece's own just inside it or any other model within 60 m. A door
standing in an opening does not close it, since at the dungeon's edge it would
open onto nothing. Only pieces at least 3 m tall and wide are checked, and only
openings a person could walk through. Some pieces have openings that look open by
this test but that Daggerfall's own dungeons leave so too (the space under a
ramp, the sides of cave chunks); these are learned from every Daggerfall dungeon
the first time the game data is loaded (it takes about half a minute in the
background, during which the properties say "Checking that every room is
closed…") and saved with the settings, and are not warned about. Nor are
openings inside Daggerfall's own cells while they are unchanged, such as a
corridor that a lever turns into place. A cell edited
on its own does not warn about openings on its edges, where it meets its
neighbours; opened from a dungeon, the cells around it are taken into account.

| Input | Action |
| --- | --- |
| Click an asset tile | Arm it for placement |
| Left click while placing | Place it (Shift to keep placing) |
| Q / E or R while placing | Turn 90° anticlockwise / clockwise |
| Alt while placing | Place without snapping to open faces |
| Esc while placing | Cancel |
| Left click | Select object |
| Shift + left click | Add to or take out of the selection |
| Left drag on empty space | Select the objects inside a box (Shift adds them) |
| Left drag on gizmo arrow | Move along that axis (Ctrl switches grid lock for that drag) |
| Left drag on gizmo ring | Turn the selected object around that axis (15° steps with grid lock; Ctrl switches) |
| G | Turn grid lock on or off |
| Right drag | Orbit |
| Middle drag / Shift + right drag | Pan |
| Mouse wheel | Zoom |
| W A S D | Move forward / left / back / right along the ground, with the pointer over the view (Shift for faster) |
| Space / Ctrl | Raise / lower the camera, with the pointer over the view (right mouse + E / Q too). Ctrl lowers only when held on its own |
| F / Home | Frame selection / frame cell |
| E or R / Q or Shift + R | Turn the selected object 90° clockwise / anticlockwise (not a group) |
| Ctrl + D / Delete | Duplicate / delete selection |
| Ctrl + Z / Ctrl + Y | Undo / redo |

Edits are kept in memory only; saving changes back to a file is not
implemented yet.

## Code layout

| Path | Purpose |
| --- | --- |
| `src/arena2/` | Readers for BSA archives, ARCH3D models, RDB and RMB blocks (an RMB block whole, as stored, and laid out as the game places it), textures, palettes, the world map, and the sounds, text records, spells and factions objects refer to |
| `src/sound_player.rs` | Playing Daggerfall's sound effects with the system's own player |
| `src/buildings.rs` | Settlements' buildings: which of a location's own each is, their names, entrances and insides |
| `src/unity_install.rs` | Finding Daggerfall Unity's install and reading the word lists building and people's names are made from |
| `src/people.rs` | Who the people are: gender, children, names and the keys of the buildings they are in |
| `src/arena2/flats_cfg.rs` | Reading `FLATS.CFG`: what each image of a person shows, and their gender outdoors |
| `src/app/interior_view.rs` | The read-only view of a building's inside, and its properties |
| `src/scene.rs` | Editable object list built from an RDB block |
| `src/project.rs` | Project files (`.ddm`): the user's cells, dungeons, settlements, outdoor cells and folders (`project/outdoor_file.rs` keeps an outdoor cell a line per record) |
| `src/project_files/` | Exported project files: choosing and writing parts of a project, unpacking a file within limits (`stream.rs`), checking what it holds (`check.rs`), and bringing it into a project |
| `src/settlement.rs` | What the game makes of a project settlement: its location, the dungeon under it, its list of buildings |
| `src/land.rs` | The shaped land under a project settlement or outdoor cell: its heights, the map pixel (or cell) they cover, a town's cells' land together, and the brushes that shape it |
| `src/encounters.rs` | Dungeon types and the enemies random enemy markers can become |
| `src/loot.rs` | What a dungeon's treasure holds: the loot table of its type |
| `src/lighting.rs` | The game's lights: dungeons' lights, insides' lamps and street lamps at night |
| `src/music.rs`, `src/arena2/hmi.rs` | Dungeon music: how the game picks a song, reading Daggerfall's HMI songs, and playing them |
| `src/export/` | Exporting the project as a Daggerfall Unity mod: world data JSON (dungeons, and settlements in `settlements.rs`), manifest, music, skybox, scaled-object and land scripts (`land_script.rs` shapes the land under settlements), and the .dfmod built with Unity |
| `src/playtest/` | Testing in Daggerfall Unity: the test's world data and where it starts, empty map spots and clear spots, the copy of Daggerfall Unity tests run in, and the mod that starts them |
| `src/catalog.rs` | Placeable assets, gathered from the game data at run time |
| `src/prefabs.rs` | The user's prefabs: saving them, and placing their objects |
| `src/custom_models.rs` | Importing the user's own OBJ and glTF models, and keeping them |
| `src/combine.rs` | Combining models placed in a cell, or inside a building, into one custom model |
| `src/blender.rs` | Finding Blender, and having it convert `.blend` files to glTF for import |
| `src/connectors.rs` | Open faces and doorways of models, for snapping pieces together |
| `src/doorways.rs` | The standard doorways dungeon cells join by: which a cell has, which lead to each other in a border cell, and those that lead nowhere |
| `src/random_dungeon.rs` | Laying out random dungeons: which cells can be used, and where they go |
| `src/dungeon_textures.rs` | The wall and floor textures Daggerfall Unity gives each dungeon |
| `src/doors.rs` | The doors Daggerfall Unity switches off because they overlap another door |
| `src/camera.rs`, `src/picking.rs` | Orbit camera and ray picking |
| `src/render/` | wgpu renderer (models, billboards, helper lines) drawing into an egui texture |
| `src/app/` | egui application: main window, menus, dialogs and cell editor windows |
| `src/app/project_panel.rs` | The project panel: dungeons or cells, Daggerfall's and the project's; settlements and outdoor cells |
| `src/app/exterior_view.rs` | The view of a settlement or outdoor cell, and its properties: Daggerfall's read-only, the project's settlements editable |
| `src/app/exterior_view/cell_editor.rs` | Editing a project outdoor cell in that view: selecting, moving, turning and placing, painting ground and trees, shaping its land, undo |
| `src/app/exterior_view/cell_editor/inside_editor.rs` | The window editing the inside of one of its buildings; its outliner and right-click menu are in `inside_editor/objects.rs` |
| `src/outdoor_cell.rs` | Changing a project outdoor cell as the game stores it: parts moved, turned, added and removed, its town map drawn again |
| `src/dfmod/` | Reading Daggerfall Unity mods (`.dfmod`): Unity asset bundles and their objects, textures, meshes and prefabs, world data JSON, and bringing them into a project, with the models they use from other mods imported before (`borrowed.rs`) |
| `src/imported_images.rs` | Images imported from mods for texture archives Daggerfall does not have |
| `src/app/mod_import_window.rs` | The window choosing what of a mod to bring in |
| `src/app/project_files_window.rs` | The windows choosing what of the project to export, and what of an exported file to bring in |
| `src/app/tick_list.rs` | The scrolling lists with tick boxes those windows are made of |
| `src/exterior.rs` | Outdoor cells as scenes: their objects, and their ground in a climate's tiles |
| `src/app/view_options.rs` | How the views draw (the View menus' choices), shared by every view and saved between runs |
| `src/app/room_editor/` | The cell editor: outliner, properties, asset palette, viewport, undo history |
| `src/app/dungeon_view.rs` | Whole-dungeon view with cell highlighting, and the dungeon's properties |
| `src/app/random_dungeon_window.rs` | The Random dungeon window: its options and the map of the dungeon |
| `src/app/world_map.rs` | The world map window for choosing a dungeon's or settlement's spot |
| `src/app/entrance_picker.rs` | The entrance window: every dungeon entrance, with a 3D preview |
| `src/app/export_window.rs` | The Export to Daggerfall Unity window |
| `src/app/playtest_ui.rs` | The Test button: asking how to test, readying the test in the background |
| `tests/real_data.rs` | Tests against a real install; set `DAGGERFALL_ARENA2` to run them |

The file formats follow [Daggerfall Unity](https://github.com/Interkarma/daggerfall-unity)
(MIT), which was used as the reference implementation.
