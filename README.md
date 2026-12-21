# DiggerRouter

<img src="docs/logo.png" alt="DiggerRouter logo" width="280" align="right">

[![Build](https://github.com/the78mole/DiggerRouter/actions/workflows/build.yml/badge.svg?branch=main)](https://github.com/the78mole/DiggerRouter/actions/workflows/build.yml)
[![Release](https://img.shields.io/github/v/release/the78mole/DiggerRouter?label=release&filter=v*)](https://github.com/the78mole/DiggerRouter/releases/latest)
[![GitHub Pages](https://img.shields.io/github/deployments/the78mole/DiggerRouter/github-pages?label=pages)](https://the78mole.github.io/DiggerRouter/)
[![KiCad PCM](https://img.shields.io/badge/KiCad%20PCM-repository.json-314CB0)](https://the78mole.github.io/KiCAD-Mole-Library/repository.json)
[![KiCad](https://img.shields.io/badge/KiCad-9%20%7C%2010-314CB0)](https://www.kicad.org/)
[![License: MIT](https://img.shields.io/github/license/the78mole/DiggerRouter)](LICENSE)
[![Renovate](https://img.shields.io/badge/renovate-enabled-brightgreen.svg)](https://renovatebot.com)
[![Sourcery](https://img.shields.io/badge/Sourcery-Reviews-FF7A00)](https://sourcery.ai)

**English** | [Deutsch](README_de.md)

A plugin for KiCad that offers PCB routing directly inside KiCad: for the
signal selected in the schematic, for a selection of signals or for all
signals.

The plugin consists of a Python part that talks to the PCB editor through the
IPC API of KiCad (`kicad-python`), and a routing core written in Rust.

The project is at an early stage. The plugin shows the routing state of every
net, routes selected nets and rips them up again. Existing copper of other
nets stays in place, gives way or is rerouted, depending on the chosen
intervention level. Development and testing happen mainly with KiCad 10, the
plugin also runs with [KiCad 9](#kicad-9).

The plugin speaks English and German. Without a choice it follows the
language set in KiCad, and the language of the system where KiCad follows it.
Every other language shows English. The choice at the top of the signal list
window ("Language: automatic", "English", "Deutsch") switches it for all
actions of the plugin. The names of the three buttons in the toolbar of KiCad
are always English. The screenshots below still show the German interface,
this document uses the English names of buttons and settings.

## Installation in KiCad

DiggerRouter is offered together with the other KiCad plugins by the78mole
(KopperDigger) in the shared repository for the plugin manager, maintained in
[KiCAD-Mole-Library](https://github.com/the78mole/KiCAD-Mole-Library):

```text
https://the78mole.github.io/KiCAD-Mole-Library/repository.json
```

If you only want DiggerRouter, you can still add its own repository. It
contains the same packages:

```text
https://the78mole.github.io/DiggerRouter/pcm/repository.json
```

1. Open the **Plugin and Content Manager** in KiCad.
2. Choose **Manage...** and add the address above as a new repository.
3. Select the repository "the78mole KiCad Plugins" (or, for the project's own
   repository, "DiggerRouter KiCad repository") in the drop-down list.
4. Install **DiggerRouter** and apply the changes.

After that the plugin manager reports new versions by itself. The plugin needs
the IPC API: in the preferences of KiCad under **Plugins**, switch on the
option **Enable KiCad API**. On the first start KiCad creates a Python
environment for the plugin and installs `kicad-python`. The button in the
toolbar of the PCB editor only appears after that.

The package contains the routing core for Linux (x86_64, aarch64), Windows
(x86_64) and macOS (Intel and Apple Silicon). The plugin picks the matching
program at start.

## KiCad 9

Tested with KiCad 9.0.9 on the demo board `pic_programmer`: routing, shoving,
ripping up, the signal list and all three buttons work as with KiCad 10.

![Signal list in KiCad 9](docs/kicad9-signalliste.png)

Three things are different:

- KiCad 9 does not show what an action prints. The actions "DiggerRouter" and
  "Route selected net" therefore show their result in a window. This needs
  wxPython.
- Pads count as not connected only through their net (`unconnected-...`). The
  IPC API delivers the mark on the pin of the symbol only from KiCad 10.0.7
  on.
- The IPC API of KiCad 9 rejects the identifier of the plugin when it asks
  for the settings directory. The plugin then determines it by itself.

## Layout

| Directory | Content |
| --- | --- |
| [`plugin`](plugin) | Python plugin for the IPC API, becomes `plugins/` in the package |
| [`core`](core) | Routing core in Rust, the program `digger-core` |
| [`board`](board) | Board model in Rust, the library `digger-board`: data model, geometry, connectivity, routing state. The core builds on it, other tools can use it on their own ([guide](board/README.md)) |
| [`pcm`](pcm) | Metadata and icon for the plugin manager |
| [`docs/logo.png`](docs/logo.png) | Logo, `pcm/resources/icon.png` and `plugin/icons/icon-*.png` are cut out of it |
| [`tools/build_pcm.py`](tools/build_pcm.py) | Builds the package, `packages.json` and `repository.json` |
| [`tools/compare_connectivity.py`](tools/compare_connectivity.py) | Compares the routing state of the core with a running KiCad instance |
| [`tools/compare_cores.py`](tools/compare_cores.py) | Compares two versions of the routing core byte by byte, for restructuring without changed behaviour |
| [`tests`](tests) | Tests for packaging, reading the board, calling the core and the signal list |
| [`req`](req) | Requirements |

## Plugin and routing core

The plugin reads the board through the IPC API
([`plugin/diggerrouter/kicad_board.py`](plugin/diggerrouter/kicad_board.py))
and passes it as JSON to the program `digger-core`. The core does not know
KiCad. It computes in nanometres with exact integer geometry.

```sh
echo '{"schema": 1, "command": "status", "board": {...}}' | digger-core run
echo '{"schema": 1, "command": "route", "board": {...}, "nets": ["GND"]}' | digger-core run
```

| File | Content |
| --- | --- |
| [`board/src/model.rs`](board/src/model.rs) | Data model of the board: layers, nets, components, pads, tracks, vias, copper zones, graphics on copper |
| [`core/src/protocol.rs`](core/src/protocol.rs) | Requests and responses |
| [`board/src/connectivity.rs`](board/src/connectivity.rs) | Which copper of a net is connected, following the rules of the ratsnest of KiCad |
| [`board/src/status.rs`](board/src/status.rs) | Routing state per net |
| [`core/src/route/`](core/src/route/mod.rs) | Gridless path search for new tracks and vias. The structure of the module is described at the top of `mod.rs` |
| [`core/src/zone_islands.rs`](core/src/zone_islands.rs) | Predicts whether new copper cuts pads off from their copper zone |
| [`board/src/geom.rs`](board/src/geom.rs) | Geometry |
| [`board/src/violations.rs`](board/src/violations.rs) | Clearance violations that the board already contains |

The files under `board/` form the library `digger-board`. It describes the
board and answers questions about it, without routing logic and without a
dependency on the core, so that other tools such as the placement core of
DenTiler read boards the same way. [`board/README.md`](board/README.md) shows
how to include and use it.

A run of the command `route` consists of stages in four sections:
preparation, path search, post-processing and checking. Every stage only works
on the shared state of the run (`StageContext`). A new stage, for example meanders for
length matching or the check of a protection circuit, gets its section
(`Phase`) and is added to the list `default_stages`. The other stages stay as
they are. The cost of the path search is made up of terms (`CostTerm`):
factors per layer and direction, factors per via type and areas with a
surcharge. Today these are the use of the layers, the preferred direction and
foreign copper zones.

The command `status` delivers, per net, the number of endpoints, the number
of connected endpoints, the routing state, the length of the minimum spanning
tree and the routed length. With `"detail": true` it names the groups of
connected pads for unfinished nets.

The routing state is checked against KiCad 10.0.8: on eleven demo boards of
KiCad the groups of connected pads match the answer of KiCad, also after
randomly chosen tracks and vias were deleted. In addition there is the largest
demo board (10 layers, 22 000 tracks) in its unchanged state. The comparison
can be repeated with `tools/compare_connectivity.py`.

## Signal list

The button "Signal list" in the PCB editor opens a separate window with all
nets of the board. It stays open while you work in the PCB editor and keeps
querying the board.

![Signal list](docs/signalliste.png)

- Per net: checkbox, name, progress bar with connected endpoints `x/y`,
  minimal length (minimum spanning tree) and routed length.
- Sorting through the column headers by name or completeness, search field
  for the name. Nets with only one endpoint are greyed out.
- When the mouse pointer is over the name of a net, a tooltip names its
  components with the numbers of the pads, for example `U1 (3, 7)`, and for
  more than 20 components the first 20 and the number of the remaining ones.
  Over the routed length it names the layers with tracks of the net and the
  length per layer, from top to bottom. The plugin reads the components from
  the board.

  ![Tooltips of the signal list](docs/signalliste-tooltips.png)
- "rip up" deletes all tracks and vias of a net or of the marked nets. The
  window asks before touching locked items. Every rip-up is one undo step in
  KiCad.
- "route" adds the missing connections of a net or of the marked nets, see
  [Routing](#routing).

The window uses wxPython like KiCad itself. On Windows and macOS, KiCad
installs it with the plugin. For Linux there is no ready-made wxPython on
PyPI, there the plugin uses the wxPython of the distribution (on Debian,
Ubuntu and Mint the package `python3-wxgtk4.0`, it is included in the Flatpak
of KiCad). This requires KiCad to use the Python of the distribution
(Preferences, Plugins). If wxPython cannot be loaded, no window opens. The
action then names the reason and the steps to fix it in the messages at the
bottom right of the status bar of KiCad. The action "DiggerRouter" shows which
Python is running and whether wxPython was found.

| File | Content |
| --- | --- |
| [`plugin/digger_route.py`](plugin/digger_route.py) | Button "Route selected net" |
| [`plugin/digger_signals.py`](plugin/digger_signals.py) | Start of the window, only one window per KiCad |
| [`plugin/diggerrouter/signal_window.py`](plugin/diggerrouter/signal_window.py) | Window and table |
| [`plugin/diggerrouter/window_worker.py`](plugin/diggerrouter/window_worker.py) | Worker thread for queries and actions |
| [`plugin/diggerrouter/window_state.py`](plugin/diggerrouter/window_state.py) | Size and position of the window between two starts |
| [`plugin/diggerrouter/signal_list.py`](plugin/diggerrouter/signal_list.py) | Rows, sorting, filter, checkboxes, texts (without user interface) |
| [`plugin/diggerrouter/wx_check.py`](plugin/diggerrouter/wx_check.py) | Check and hint when wxPython is missing |
| [`plugin/diggerrouter/kicad_backend.py`](plugin/diggerrouter/kicad_backend.py) | Access to the open board |
| [`plugin/diggerrouter/actions.py`](plugin/diggerrouter/actions.py) | Routing and ripping up, one undo step each |
| [`plugin/diggerrouter/route_messages.py`](plugin/diggerrouter/route_messages.py) | Texts about a run: progress, questions, summary, hints |
| [`plugin/diggerrouter/core_process.py`](plugin/diggerrouter/core_process.py) | Starts the routing core and talks to it |
| [`plugin/diggerrouter/project_file.py`](plugin/diggerrouter/project_file.py) | Rules of the board and custom rules from the files of the project |
| [`plugin/diggerrouter/kicad_theme.py`](plugin/diggerrouter/kicad_theme.py) | Colours from the colour theme of KiCad |

## Routing

The button "Route selected net" in the PCB editor routes the nets of the
selection: pads, tracks, vias, copper zones or components. A selection from
the schematic arrives in the PCB editor through the cross-probing of KiCad.
If nothing is selected, the action asks whether it should route all
unfinished nets. In the signal list, "route" routes one net or the marked
nets.

- Level "no intervention": existing tracks and vias stay unchanged and are
  used. The core only adds what is missing.
- Gridless, in 45° steps, on request only in 90° steps or at any angle.
  Clearances, track width and via size come from the net classes and the
  constraints of the board.
- The plugin takes a different track width on individual layers from the
  custom rules of KiCad (Board Setup, Custom Rules, file
  `<project>.kicad_dru`), for example:

  ```
  (rule "Inner layers narrow"
    (layer inner)
    (condition "A.NetClass == 'HS'")
    (constraint track_width (min 0.1mm) (opt 0.15mm) (max 0.2mm)))
  ```

  The recommended width (`opt`) is laid, and without it the width of the net
  class within the limits `min` and `max`. If several rules match, the last
  one in the file applies, as in KiCad. Rules are evaluated that distinguish
  at most by layer (`outer`, `inner`, name or pattern) and net class
  (`A.NetClass == '…'`, `!=`, `A.hasNetclass('…')`, combined with `&&`,
  `||`, `!` and parentheses). As in KiCad, `==` compares case-insensitively
  and knows `*` and `?`. The plugin names other rules on track width after
  routing and does not apply them. It reads the file anew for every routing:
  rules have to be saved in KiCad.
- Every routing is one undo step in KiCad.
- If the core finds no path for a connection, what was laid stays, and the
  action names the open connections with component and pin.
- The core routes several nets in an order of its own: nets with few
  alternatives first. These are the ones with short connections and the ones
  whose terminals are blocked: the core counts per terminal in how many
  directions a track can leave freely, and weights the length with it. The
  order of the selection does not change the result.
- What stays open is tried more thoroughly by a further pass, every
  connection at most three times. The run ends when everything is connected,
  a pass has improved nothing, after four passes or after ten minutes. These
  limits are defaults and can be changed in the [settings](#settings).
- If connections stay open after that, the core routes once more from
  scratch, with a fallback strategy: first with the nets that stayed open at
  the start of the order, then additionally without preferred directions and
  with half the via cost. The run that leaves the least open counts. The time
  limit applies to all runs together.
- If the board already contains places before routing where copper does not
  keep the clearance to another net or to the board edge, the feedback names
  them separately: they are not an error of the routing, and new copper keeps
  the clearance to these places too. The core computes like the DRC of KiCad
  here (own clearance of pad and component, differential pairs, tolerance of
  0.5 µm). It does not check custom rules from `.kicad_dru`, copper zones,
  copper without a net, holes and widths, the DRC of KiCad remains
  responsible for those.
- During routing, the signal list and the dialog of the button show which net
  the core is working on. "Cancel routing" ends the run. After that the
  plugin asks what should stay: everything laid, everything except the net
  that was in progress, or nothing.

The core describes every obstacle by an enclosing octagon, enlarged by the
required clearance. The sides of these octagons and the lines through the
connection points are the lines on which a track can run, their intersections
the nodes of an A* search. A track can thus run along an obstacle exactly at
the smallest clearance.

Tested with KiCad 10.0.8: on the demo board `pic_programmer` the core lays
all 33 nets in a good second. The DRC of KiCad reports no clearance error for
the new tracks. On the four-layer demo board `kit-dev-coldfire-xilinx_5213`,
37 of 209 nets stay open in the first pass, and the ratsnest of KiCad names
exactly these nets after filling.

![pic_programmer, completely laid by the core](docs/pic_programmer-geroutet.png)

Keepout areas and copper zones:

- Keepout areas of the board and of the footprints apply separately to
  tracks and vias, on the layers they name.
- A filled copper zone of the same net is a target: a via or a short track
  into the zone connects a pad. If the direct path to the nearest pad is
  cheaper, the core takes that.
- If a new track would cut pads off from a foreign copper zone after the
  next fill, the core looks for a path that avoids the layer of this zone.
  If there is none, the connection takes precedence. The pads that were cut
  off then count as open again, and the core connects them with a track in
  the next pass, even if their net was not chosen. The action only names
  pads for which it finds no path. The prediction rasterises the zone at
  0.1 mm and takes clearance and minimum width of the zone into account.
  This also applies to pads that the run itself has connected to a zone with
  a via or a track.
- A connection to a zone only counts if the place still hangs on the main
  part of the zone after filling. If other new copper has pinched it off,
  the core looks for a path without this zone.
- Whether a pad hangs on a zone of its net depends on its connection type:
  a pad with the connection type "none" counts as not connected, even if an
  outdated fill still touches it. The setting on the pad takes precedence
  over the one on the zone. With thermal reliefs and solid, the fill decides:
  if no spoke reaches the pad, it is open. KiCad does not deliver the setting
  on the footprint to the plugin, there only the fill counts.

Pads:

- Out of an oblong rectangular SMD pad (aspect ratio from 3:2) the track
  leaves through one of the narrow sides. This also applies to rotated pads:
  if their axis is not on one of the eight directions, the track leaves the
  pad in one of the two neighbouring directions.
- If the track is wider than the pad, it starts at the pad in the width of
  the pad, but not narrower than the smallest permitted track. It becomes
  wide as soon as the full width has room.
- If the surroundings leave only a single exit at a pad, the core occupies
  it before all other tracks. If the net stays open, it removes such stubs
  again.
- A via in an SMD pad of the same net is forbidden. The exception are large
  pads whose short side measures at least three via diameters.
- If a pad extends beyond the board edge, the track ends in the part of the
  pad that is far enough from the edge.

Still open in this milestone:

- The button does not recognise a net that is only highlighted. The IPC API
  of KiCad only names the selection.
- New tracks may run through foreign copper zones. The action points out
  that the zones have to be refilled. The plugin does not fill them itself,
  because KiCad creates a second undo step for that.
- Text on copper layers counts as an obstacle with its bounding rectangle.
- This level never removes anything. A further pass therefore only helps if
  the search ended at its limit before. Connections that an earlier laid net
  blocks are only solved by the level "rip up".
- Keepout areas take effect with their outline. Holes in a keepout area
  count as blocked.
- The cost factor for foreign copper zones and the displacement of existing
  tracks follow in later steps.
- The priority of a net class only determines the order so far. The
  protection against ripping up comes with the level "rip up".
- A layer that is to be avoided costs time: the core first searches the
  whole board without it before it allows it.

### Settings

The button "Settings …" in the signal list opens the settings for routing
the open board. They apply to the signal list and to the button "Route
selected net". The plugin stores them as `<project>.diggerrouter.json` next
to the board so that they travel with the project.

![Settings](docs/einstellungen.png)

- **Layers.** The plugin knows all copper layers of the board, up to the 32
  that KiCad manages. "prefer": tracks on the other layers count twice as
  long. "avoid": the core uses the layer only if it finds no connection
  without it, and then as briefly as possible. "exclude": no track on this
  layer. Vias also cross excluded layers and connect to copper zones of the
  same net there. An SMD pad on an excluded layer stays open, unless a via in
  the pad is allowed.
- **Preferred direction.** Across the preferred direction a track counts
  twice as long, diagonally to it one and a half times.
- **Vias.** Vias can be forbidden altogether. The cost of a via is given as
  the length of a track in millimetres: a via pays off for the core if it
  saves more detour than it costs. The window names the effect and the
  sensible range for every value. The core still tries first to connect pads
  of the same layer without a via.
  If the board allows blind and buried vias or microvias in its setup, the
  core places them too. A blind or buried via only occupies the layers
  between start and end and has the dimensions of the through via. A
  microvia connects two neighbouring layers and has the dimensions from the
  net class. Every type has a cost of its own. Per layer change the cheapest
  type that has room at the place wins, and at equal cost the through via
  before the one across a part of the layers, and that one before the
  microvia. The default makes the other types more expensive than the
  through via: the core then only takes them where a through via does not
  fit.
- **Angles of the tracks.** 45° (default), only 90° or any. With "any" the
  core searches in 45° steps and then straightens the path where nothing is
  in the way. The track still leaves oblong pads through a narrow side, and
  on a layer with a preferred direction it stays at 45°. The choice can be
  overridden per net class in the window and per net in the context menu of
  the signal list (right click on a net or the selection). The net takes
  precedence over the net class.
- **Net classes.** Nets of a class with "route first" are handled before all
  others. The core does not touch nets of a class with "do not route", the
  feedback names them.
  At the level "rip up", copper of nets with "route first" is protected:
  removing a track or a via of them costs as much as the configured length
  of track (default 100 mm, other nets 2 mm). If the core finds a path that
  leaves these nets alone entirely, it takes it as long as the detour is
  shorter.
  With "also across zones" the core connects the nets of a class with tracks
  also where a copper zone already connects their pads. Without the check
  mark the zone is sufficient, and "route" lays nothing for such pads. The
  signal list counts what is connected in both cases.
- **Pull tight.** The core pulls tight what it lays: bends and small offsets
  that the path does not need disappear. For a net class without the check
  mark "pull tight" the tracks stay as the search found them. Straightening
  at any angle belongs to the choice of the angles and is not affected.
- **Post-optimisation.** After routing, the core lays every connection once
  more while everything else stays in place. The new one only stays if it is
  shorter, has fewer vias or bends, no more connections are open and no
  copper zone loses more pads. This pays off for nets with more than two
  pads: an early connection then often joins a branch more briefly that only
  came into being later. One pass takes one to two times as long as the
  routing itself, 0 passes switch it off.
  Post-optimisation skips nets with a copper zone of their own.
- **Intervention level.** It determines what DiggerRouter may do with
  existing tracks and vias of other nets. The default is "shove": if a
  connection finds no path, tracks and vias of other nets may give way. The
  core takes out what is in the way, lays the new connection and reconnects
  the displaced nets immediately, with all clearances. If that does not
  succeed, everything stays as it was. Displaced copper may itself displace
  further copper until the chain reaches the configured depth (default 3).
  Net classes with a check mark at "do not shove" stay in place, as do arcs
  and everything that is excluded from routing. Locked tracks and vias only
  give way after a confirmation. Removing and laying anew are in the same
  undo step. With "no intervention" existing copper stays untouched.
  Constraints on track length and length matching are preserved.
  DiggerRouter reads them from the custom rules of KiCad
  (`<project>.kicad_dru`):

  ```
  (rule "Clock"
    (condition "A.NetName == '/CLK*'")
    (constraint length (min 40mm) (max 45mm)))
  (rule "Bus equal length"
    (condition "A.NetClass == 'DDR'")
    (constraint skew (max 0.5mm)))
  ```

  A net with a constraint `length` only gives way if it is still within its
  limits afterwards, and is not ripped up. Measuring works as in the DRC of
  KiCad along the tracks, plus the height of the vias from the layer
  stackup. A net with a constraint `skew` stays in place, so it stays as
  long as its partners. The same applies to lengths as a delay and to rules
  that only apply on individual layers. Conditions may ask for net class and
  net name (`A.NetName == '…'`). DiggerRouter names rules with other
  conditions after a run that has moved copper of other nets.
  With "rip up", DiggerRouter first routes as with "shove". If something
  stays open, it routes once more and may now also remove tracks and vias of
  other nets without reconnecting them immediately. It reroutes the affected
  nets itself in the following passes, even if they were not chosen.
  Removing a piece costs more from pass to pass, the last pass rips up
  nothing any more, and if two nets repeatedly rip each other up, one may no
  longer rip up the other. The result with ripping up only counts if fewer
  connections stay open with it, otherwise the result with shoving stays. If
  DiggerRouter cannot reconnect a ripped-up net completely, the feedback
  names it. On tight boards this level takes considerably longer.
- **Tidying up.** Finally the core removes track segments that it laid and
  that connect nowhere at one end, and vias to which copper of the net
  connects on only one layer. Copper of the user stays.
- **Tracks through foreign copper zones.** With a cost factor above 1 the
  length of a track in the filled copper zone of a foreign net counts
  correspondingly more. The core then accepts detours and other layers, and
  the zone is more likely to stay whole. "obstacle" blocks the zone for
  foreign tracks and vias. What can only be reached through it stays open.
  The setting exists as a default, for all zones of a net and for the
  individual zone. The zone takes precedence over its net, the net over the
  default. The fill counts as it is at the start of routing: an unfilled
  zone costs nothing.
- **End of routing.** Largest number of passes, passes without progress,
  repetitions with a fallback strategy (0 to 2, default 2) and time limit.
  Every repetition takes about as long as the routing itself.

The picture shows `pic_programmer` with a horizontal preferred direction on
top and a vertical one at the bottom: all 33 nets, 246 track segments, no
via.

![pic_programmer with preferred directions](docs/pic_programmer-vorzugsrichtung.png)

The same board at any angle: all 33 nets, 178 track segments instead of 231,
the DRC of KiCad reports no clearance error.

![pic_programmer at any angle](docs/pic_programmer-beliebige-winkel.png)

And with the cost factor 5 for foreign copper zones: all 33 nets, on the
bottom side with the ground zone there are 379 mm of track instead of
647 mm, and the zone stays in one piece.

![pic_programmer with a cost factor for copper zones](docs/pic_programmer-kupferflaechen.png)

## Versions and releases

Every push to `main` results in a new version. The workflow
[`Build`](.github/workflows/build.yml) computes it with
[`paulhatch/semantic-version`](https://github.com/PaulHatch/semantic-version)
from the commit messages since the last tag:

| Commit message | Effect | Example |
| --- | --- | --- |
| contains `!:` or `BREAKING CHANGE:` | first digit | 1.4.2 becomes 2.0.0 |
| contains `feat:` or `feat(scope):` | middle digit | 1.4.2 becomes 1.5.0 |
| everything else | last digit | 1.4.2 becomes 1.4.3 |

The workflow sets the tag `v<version>`, creates a release and publishes
GitHub Pages anew:

- **Release:** `DiggerRouter-<version>-pcm.zip` (package for the plugin
  manager), `pcm-version.json` (address, size and SHA-256 of the package) and
  `DiggerRouter-Anforderungen-v<version>.html` (the requirements).
- **GitHub Pages:** the [overview page](https://the78mole.github.io/DiggerRouter/)
  in the root directory and the PCM repository under `/pcm/`
  (`repository.json`, `packages.json`, `resources.zip`). `packages.json`
  lists the last 20 versions. The list is built from the `pcm-version.json`
  of the releases.

The library [`digger-board`](board/README.md) has a version of its own. It is
the `version` in `board/Cargo.toml` and is raised by hand when the library
changes; the workflow checks that. On `main` a new version gets the tag
`digger-board/v<version>` and a release of its own, independent of the
releases of the plugin.

For a pull request the workflow builds everything and checks the files
against the schemas of KiCad, but publishes nothing. The package is attached
to the run as the artifact `pcm-paket`, the overview page as the artifact
`seite`.

### Overview page

The start page of GitHub Pages shows key figures on tiles. Every tile leads
to the details:

| Tile | Key figure | Details |
| --- | --- | --- |
| State of implementation | Share of the requirements of the milestone `Base` with status `Implemented` or `Verified` | `/anforderungen/choice_statistics.html` |
| Link to the code | Share of the implemented requirements that code or tests refer to with `@relation` | `/anforderungen/traceability_matrix.html` |
| Tests | passed, failed and skipped tests from Rust and Python | `/tests/` |
| Test coverage Rust | Lines of the routing core, measured with `cargo-llvm-cov` | `/coverage/rust/` |
| Test coverage Python | Lines of plugin and tools, measured with `coverage.py` | `/coverage/python/` |

[`tools/build_site.py`](tools/build_site.py) builds the page from the export
of StrictDoc, the JUnit files of the test runs and the coverage reports. The
key figures are also available in `/metrics.json`. The documentation of the
interface of the library `digger-board` (rustdoc) is under
`/api/digger_board/`. If tests fail on `main`,
there is no release, the page still appears and shows the failures.

The export of StrictDoc used to be in the root directory. Old addresses
redirect to `/anforderungen/`.

## Building locally

```sh
pip install -r requirements-dev.txt
pytest tests
cargo test

# As in the workflow, with coverage
cargo install --locked cargo-llvm-cov cargo-nextest
rustup component add llvm-tools-preview
cargo llvm-cov nextest --profile ci --html
coverage run -m pytest tests && coverage combine && coverage html

# Build the core for your own platform and package it (here Linux x86_64)
cargo build --release
mkdir -p dist/core/linux-x86_64
cp target/release/digger-core dist/core/linux-x86_64/
python tools/build_pcm.py package --version 0.0.0 --core-dir dist/core --allow-missing-platforms
```

The ZIP in `dist` can be installed in the plugin manager with **Install from
File...**. For development without a package, the environment variable
`DIGGERROUTER_CORE` points to a self-built core.

## Requirements

The requirements are StrictDoc documents in [`req/sdoc`](req/sdoc). They are
written in English, and every requirement keeps its German original in a
comment. [`req/README.md`](req/README.md) describes the export and editing in
the browser. The current state of `main` is published at
<https://the78mole.github.io/DiggerRouter/anforderungen/>.

## Contributing

Bug reports, feature requests and pull requests are welcome.
[CONTRIBUTING.md](CONTRIBUTING.md) describes the process, the development
environment and the checklist for pull requests. Please report security
vulnerabilities as described in [SECURITY.md](SECURITY.md).

## Languages

English is the primary language of this project. The documents exist in
German as well: [README_de.md](README_de.md),
[CONTRIBUTING_de.md](CONTRIBUTING_de.md), [SECURITY_de.md](SECURITY_de.md) and
[req/README_de.md](req/README_de.md).

## License

DiggerRouter is licensed under the [MIT License](LICENSE). Freerouting is
licensed under the GPLv3. The requirements for the routing core are derived
from the behaviour of Freerouting, but code of Freerouting must not be taken
over into this repository.
