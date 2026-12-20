# Changelog

## v1.5.0 - 2026-12-20

- Free mode: counted moves, as in Vim. Type a count, then h / j / k / l to jump that many
  steps at once (`5 l` = 200 px right with the default 40 px `free.count_step`, also in the
  settings window). The speed keys scale the step like the speed: hold `a` for a quarter
  (`5 l` = 50 px), `a` + `w` for an eighth, s / d / f for longer. The count shows in the
  HUD chip (`FREE · 5×`); Esc or any other key drops it. Holding the key after the jump
  doesn't glide until it is let go.
- Free mode: the arrow keys move the pointer too, like h / j / k / l (held or after a
  count), unless free mode binds them to something else.

## v1.4.0 - 2026-12-19

- Hints: on GNOME the top bar's buttons and tray icons get labels as well as the focused
  window's buttons, and hint mode works with no window focused. Pick a tray icon to open
  its menu; the menu itself belongs to GNOME Shell, which keeps the keyboard and draws it
  over the overlay, so its items are picked with the arrow keys and Enter.
- When the keyboard can't be taken because a GNOME Shell menu is open, the message says
  so (arrow keys and Enter pick its item, Esc closes it) instead of "Another app is
  holding the keyboard; try again".
- A click on a tray icon or top bar button (from the grid, a hint or free mode) lets go of
  the keyboard first, so the menu it opens gets it: arrow keys and Enter work in the menu.
  Before, vim_mouse still held the keyboard for a possible double click, and the menu
  opened without it.

## v1.3.2 - 2026-12-19

- Grid: the letters of a usual target stay on top. Its ring, and the outline and dot of
  the button snapped to, are drawn under them; before, a button in the middle of its
  cell could hide the letters.
- Help sheet: a close button (✕) in its top right corner closes it with a click, also
  when it was opened from the tray. Only the button takes clicks; the rest of the sheet
  lets them through as before. X11 for now (Windows and macOS overlays take no clicks).

## v1.3.1 - 2026-12-19

- Grid: usual targets lose their rank number badge; the yellow ring and yellow label
  mark them. The number did nothing when typed.

## v1.3.0 - 2026-12-19

- Free mode: hold `w` together with `a` to go slower still, at half of `a`'s speed
  (`free.slower`, `free.slower_factor: 0.5`; also in the settings window and help sheet).
  `w` on its own does nothing. The HUD shows `FREE · slower`.
- Grid: action history. The last 5 grid actions are kept (`grid.history_size`, 1 to 9;
  the same action again moves up instead of taking a second slot). Before a pick, `,`
  (`grid.history`) picks the action before the last and marks it `2` on the grid; `.` runs it.
  `,` again shows them all, numbered on the grid (a drag also shows its drop point) and
  listed at the top: a digit runs one, `,` steps further back, Esc closes. A count typed
  first still applies (`3 , .`), and an action run from the history becomes the last one.
  The history survives a settings reload.
- Grid: usual targets. The cells you pick most in the focused app (up to 5, `grid.hot_spots`,
  0 = off; also in the settings window) get a yellow ring, yellow label and rank number
  before you type a key; after the row key, only the ones in that row. Picks are kept per
  app as offsets from the window's nearer edges (X11: `WM_CLASS` of the focused window;
  Windows and macOS count them for the whole desktop for now), merge within 24 px, fade
  with every new pick and are saved in `hotspots.yaml` next to the config.
  A ringed cell's two keys land on the exact point you usually pick in it (the heavier
  spot if it holds two) instead of the cell's centre; digits refine from the usual 3x3.
- Linux: rings snap to real buttons (`grid.snap: true`; also in the settings window). As
  the grid opens, a background thread asks AT-SPI for the clickable element under each
  ring; one up to 3 cells across is outlined and its centre becomes where the ring's keys
  land. Answers come in tens of milliseconds, stale ones are dropped, and every D-Bus call
  has a timeout. Chromium and Electron apps need accessibility turned on to take part.
- Linux: spots remember their element. Each grid pick asks AT-SPI for the element it
  landed on (role and name; unnamed ones are skipped) and the spot keeps it in
  `hotspots.yaml`. When the grid opens and that element is no longer at the spot, a
  bounded walk of the window's tree (400 elements, children read in parallel) finds where
  it went, and the ring moves to that cell; if the walk read the whole tree and it is not
  there, its ring goes to the next usual target (3 spares are asked about). Picks on the
  same element merge however far it moved; another element in the same place is its own spot.
- Linux: hint mode. Before a pick, `;` (`grid.hints`; also in the settings window and help
  sheet) labels every clickable element showing in the focused window, found by an AT-SPI
  walk (up to 3000 elements or 1.5 s; a button and its icon are one target). Usual targets
  get one-key labels in the grid colour, the rest two keys in reading order; labels are
  prefix-free. A label puts the pointer on the element's centre and outlines it; Space,
  Shift + Space and Alt + Space act as usual, a clicked hint teaches its usual target, and a
  drag can drop on a hint. Esc takes back a key, then returns to the cells.

## v1.2.0 - 2026-12-19

- MIT licence (`LICENSE`).
- The 3x3 panel is lighter: it no longer darkens the screen under it, its lines are fainter
  and its digits see-through (the picked digit stays solid). The blank cells around it are
  fully transparent, in a rounded box, and the letters on the ring of cells around that
  breathe from white to bright green, so the eye finds the panel.
- Grid letters get an edge in a contrasting colour (`theme.label_outline`, 3 px; 0 = off,
  also in the settings window), so pairs such as SC / SG or SO / SQ stay readable over
  text, light pages and patterns. Letters in faded rows get a faded edge.
- Grid letters and 3x3 digits use Liberation Serif, a free (SIL OFL) font with the metrics
  of Times New Roman, which cannot be bundled. The HUD, toasts and help sheet stay DejaVu
  Sans.
- Release builds: pushing a `vX.Y.Z` tag runs GitHub Actions, which tests, builds Linux,
  Windows and macOS (universal) binaries, and publishes them in a GitHub release with
  `SHA256SUMS` and that version's CHANGELOG section as the notes.
- Tray menu: *Restart* quits and starts vim_mouse again with the same arguments (it finds a
  rebuilt binary on Linux too; *Settings…* and *Demo…* also do now).
- Tray icon: at start-up a pointer arrow glides in from the corner and rests on the grid
  (once the tray shows the icon and the "ready" toast, which covers the panel, has gone).
  The yellow square now fills the icon edge to edge, and Linux trays get it drawn at 16 to
  64 px, so it is as big and sharp as its neighbours. The README shows the same icon.

- Windows: no console window next to the tray icon (it is built as a windowed app); run
  from a terminal it still prints there. Settings and demo windows open in front on every
  platform.

- Demo: tray → *Demo…* or `vim_mouse --demo`, nine hands-on lessons with targets that
  react only when the move worked, written with the user's own keys. Opens by itself on
  first launch (remembered in `state.yaml` next to the config).
- Settings stay put across upgrades and reinstalls (config folder, not the install folder);
  the settings window keeps the previous file as `config.yaml.bak` on each save.

- Dot repeat: in grid mode, `.` before a pick replays the last grid action (click with its
  click count, right click, drag or move-only) on the grid as it is now, so it hits the same
  cell on whichever monitor the grid is on. A count first (`3 .`) runs it that many times.
  Esc stops a replay. The key is `grid.repeat` in the config and the settings window.

- Python version retired: `vim_mouse.py`, its tests, `requirements.txt` and `archive/` are
  removed (they stay in the git history). The Rust code moved from `rust/` to the repo root.
- Windows and macOS tray menus gain *Settings…* too.

- Rust: settings window (egui), from the tray's *Settings…* or `vim_mouse --settings`.
  Sliders, key fields and colour pickers for every setting, with checks for settings that
  cannot work and warnings for a key used twice in one mode.
- Rust: live config reload. Edits to the config file apply while vim_mouse runs, once it
  is idle; a file that does not parse is ignored with a warning toast.
- Rust: grid letters use DejaVu Sans ExtraLight instead of bold.
- Rust: release builds are stripped of symbols (22 MB → 16.6 MB).

- Rust version in `rust/`: same keys, grid (with nested zoom), free mode, HUD, ripples,
  help sheet, tray menu and config file, as one binary with no Python or Qt. Linux (X11)
  tested in a nested X server; Windows and macOS backends written and type-checked but not
  yet run on those systems.
- `config.example.yaml` listed `grid_toggle` twice; strict YAML parsers reject that.
- Nested grid refinement: after a digit, the picked box splits into a finer 3x3, so points
  between two digits can be reached without leaving the grid (e.g. `5` then `6`). Levels go
  on until the boxes would be under 3 px apart (three levels with the default 96 px panel);
  Backspace steps back one level.
- The 3x3 panel no longer draws yellow borders: its outline, lines and the cell outline
  are faint hairlines so the page under them stays visible. No ring is drawn on the pick:
  the pointer itself shows where it landed.
- Each 3x3 digit now sits centred on its landing point, replacing the dot (the finer
  zoom level shows small digits too).

## v1.1.0 - 2026-12-18

### New look and feedback
- Grid labels: both keys bright; after the first key only that row stays lit, with its
  second letters enlarged.
- See-through 3x3 panel: thin outline, small outlined digits in the corners and a dot at
  each landing point, so you can see exactly what you are aiming at.
- The pointer glides to grid targets (`theme.animate_ms`); clicks wait for it to arrive.
- Free mode HUD at the pointer: `FREE`, `FREE · fast`, `FREE · slow`, `DRAG`, plus held
  buttons; flips near screen edges.
- Click ripples, and a dashed line from a grid drag's start to the drop point.
- `?` in grid or free mode (or tray "Key help") shows every key, remapped ones included.
- Rounded banners; new `theme` config section (dark / light, colours, dimming, label size,
  HUD and ripples on / off).
- `--version`.

### Fixes
- Drops on other widgets (breadcrumbs, other windows) did nothing: grid drags now glide in
  steps and hover before releasing (`drag_glide_ms`, `drop_wait_ms`).
- Text selections that scrolled before moving were dropped by Chrome: drags nudge the pointer
  as they start. Tap Ctrl mid-drag to carry it into free mode and scroll.
- Typing a shifted symbol (`_`, `?`) and letting go of Shift first left a key "held" and
  stopped every Shift / Ctrl tap: releases are now matched by physical key.
- Right-click menus (GTK) closed at once: the grid now lets go of the keyboard before a
  right click.
- `load_config()` handed out the built-in defaults themselves, so changing a loaded config
  changed the defaults.

## v1.0.0

- First version: keyboard grid and free mode for Linux X11 and Windows.
