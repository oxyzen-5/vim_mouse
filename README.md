# <img src="assets/icon.png" width="48" height="48" alt="" align="top"> vim_mouse

Control the mouse from the keyboard on Linux (X11), Windows and macOS: a grid overlay
for jumping anywhere, and a free mode for smooth movement, clicks, drags and scrolling.
One self-contained Rust binary per platform.

Inspired by keyboard-driven tools such as keynav, warpd and Mouseless; vim_mouse is
independent and not affiliated with any of them.

## Build and run

```sh
cargo build --release
./target/release/vim_mouse
```

Quit from the tray icon (where the desktop shows one) or with Ctrl+C in the terminal. The
tray's *Restart* quits and starts vim_mouse again with the same arguments, which also picks
up a binary you have just rebuilt.

### Download

Tagged versions are built by GitHub Actions and attached to the
[releases](https://github.com/oxyzen-5/vim_mouse/releases): a Linux x86_64 `.tar.gz`, a
Windows x64 `.zip` and a macOS universal (Apple silicon and Intel) `.tar.gz`, each with
`SHA256SUMS`. The builds are not signed, so Windows SmartScreen and macOS Gatekeeper warn on
first start. To make a release, set `version` in `Cargo.toml`, rename the CHANGELOG's
*Unreleased* heading to `## vX.Y.Z - date`, commit, then push the tag:
`git tag vX.Y.Z && git push origin vX.Y.Z`.

| Platform | Status |
| --- | --- |
| Linux, X11 session | Supported; used daily |
| Windows 10 / 11 | Written and type-checked; not yet run on a real Windows machine |
| macOS | Written and type-checked; not yet run on a real Mac |
| Linux, Wayland | Not supported (no global key capture or overlay); use an X11 session |

### Linux (X11)

Pure Rust (x11rb): no `-dev` packages are needed to build. The X server needs the
XInput2, XTEST and SHAPE extensions (every desktop X server has them), and see-through
overlays need a compositor (GNOME, KDE and most desktops run one).

The tray icon uses StatusNotifierItem. Stock GNOME shows none without an AppIndicator
extension; vim_mouse still registers, and the icon appears once a tray host runs.

### Windows

Build on Windows with `cargo build --release`. The keyboard is read with a low-level
keyboard hook and overlays are layered windows; the process is per-monitor DPI aware,
so sizes follow the display scale. It is a tray app with no console window of its own;
started from a terminal, it prints `--version`, `--help` and errors there.

### macOS

Build on a Mac with `cargo build --release`. vim_mouse needs **Accessibility** (and on
recent macOS **Input Monitoring**) permission: System Settings › Privacy & Security.
The first start asks for it; grant it and start vim_mouse again. Alt is the Option key.

## Keys

All keys pass through to your apps until you tap a hotkey on its own
(press and release within 250 ms, nothing else pressed).

| Where | Key | Does |
| --- | --- | --- |
| Anywhere | tap Left Shift | Grid mode |
| Anywhere | tap Right Shift | Grid on / off (closing keeps the pointer where it is) |
| Anywhere | tap Left Ctrl | Free mode on / off |
| Grid | two letters (row, column) | Jump to that cell |
| Grid | 1-9 | Refine inside the cell (3x3); each further digit zooms into the picked box with a finer 3x3 |
| Grid | Space | Left click; press again quickly for double / triple |
| Grid | Shift + Space | Right click |
| Grid | Alt + Space | Start a drag; pick the drop cell, Space drops |
| Grid, mid-drag | tap Ctrl | Carry the drag into free mode (button stays down) to scroll or fine-tune; Space or Esc drops |
| Grid | Backspace | Undo the last key (steps back one zoom level) |
| Grid, before a pick | `.` | Repeat the last grid action (click, double click, right click, drag or move) on the grid as it is now; Esc stops it |
| Grid, before a pick | digits, then `.` | Repeat it that many times (`3 .`), apart enough not to merge into a double click |
| Grid, before a pick | `,` | Pick the action before the last (marked `2` on the grid); `.` runs it |
| Grid, before a pick | `,` `,` … | Show the last 5 actions, numbered on the grid and listed at the top; a digit runs one, `,` steps further back, `.` runs the highlighted one, Esc closes. Digits first still set a count (`3 , .`). An action you run again becomes the last one |
| Grid, before a pick | `;` | Hints (Linux): label every button, link and tab in the window; type a label to put the pointer on it, then Space / Shift + Space / Alt + Space as usual. Your usual targets get one-key labels. Esc takes back a key, then returns to the cells |
| Grid | tap Alt | Keep the pointer here and close |
| Grid | tap Shift | Next monitor |
| Grid | Esc | Close and put the pointer back |
| Free | hold h j k l, or the arrow keys | Move |
| Free | digits, then h j k l or an arrow | Jump that many steps (`5 l`: 5 × 40 px right, `count_step`). Hold `a` (or `a` + `w`, or s / d / f) for a finer (or longer) step, as with the speed. The count shows in the HUD chip; Esc drops it |
| Free | hold s / d / f | Faster (they stack) |
| Free | hold a | Slower |
| Free | hold a + w | Slower still (half of `a`'s speed) |
| Free | Space / r / e | Left / right / middle button (hold to drag) |
| Free | m , . / | Scroll up, down, left, right |
| Free | Esc, or tap Left Ctrl | Back to normal typing |

## What you see

- **Grid**: each cell shows its two keys in light letters (row, then column).
  After the first key only that row stays lit, with its second letters enlarged. Picking a
  cell opens a rounded 3x3 panel and the pointer moves to each pick. After a digit
  the picked box splits into a finer 3x3 (same 1-9 layout, smaller digits), so a point between
  two digits is a digit or two away. With the default 96 px panel the steps are 32, 11
  and 4 px; at the deepest level a digit replaces the last pick.
- **Usual targets**: the cells you pick most in the focused app (up to 5,
  `grid.hot_spots`, 0 = off) get a yellow ring and a yellow label, before
  you type a key; after the row key only the ones in that row stay ringed. A ringed cell's
  two keys put the pointer on the exact point you usually pick there (the one you pick
  more, if the cell holds two), not the cell's centre; digits still refine from the
  usual 3x3 around the cell, and Backspace from a digit goes back to that point.
  On Linux the rings also snap to real buttons (`grid.snap`): as the grid opens, vim_mouse
  asks the accessibility tree (AT-SPI) what is under each ring, and when it is a button,
  link, tab or other clickable element up to 3 cells across, the ring's keys land on its
  centre and the element is outlined. Bigger elements (a text field, a page) keep your own
  point. Each spot also remembers which element you picked there (its role and name,
  such as "push button Send"; unnamed icon buttons are not remembered), so when the layout
  changes the ring follows that element to the cell it is in now, and while it is not
  showing its ring goes to your next usual target. Picks on the same element count
  together however far it moved. The answer takes tens of milliseconds and never holds up
  the grid; where an app exposes nothing, rings stay where you picked. A spot counts
  after about two picks, and older picks count for less with each new one. Picks are kept
  per app (X11: the focused window's class) as offsets from the window's nearer edges, so a
  button keeps its ring when the window moves or is resized; picks outside the app's
  window, or where the app is unknown (Windows and macOS for now), count for the whole
  desktop. They are saved in `hotspots.yaml` next to the config and never leave the
  machine; delete the file to start over.
- **Hints** (`;`, `grid.hints`; Linux): the cells give way to a label on each clickable
  element in the focused window, found through the accessibility tree in tens of
  milliseconds. Your usual targets get one-key labels in the grid colour; the rest get two
  keys, in reading order, so a window labels the same way each time. Labels are
  prefix-free: the last key of one moves the pointer to the element's centre and outlines
  it. A hint you click teaches its usual target too. Works while dragging, to pick the drop.
  On GNOME the top bar's buttons and tray icons get labels too, also with no window
  focused. Once a tray menu is open, GNOME Shell holds the keyboard and draws the menu
  over every window: pick its item with the arrow keys and Enter (vim_mouse says so
  if you press its keys then).
- **Pointer glide**: grid jumps ease to the target in about 80 ms so the eye can follow
  (`theme.animate_ms`, 0 = jump). A click always waits for the pointer to arrive.
- **Drags**: a dashed line runs from where the drag started to the drop point.
- **Free mode HUD**: a ring around the pointer with a chip - `FREE`, `FREE · fast`,
  `FREE · slow`, `FREE · slower`, `DRAG` - and the buttons being held (`L`, `R`, `M`). Near a screen edge
  the chip flips to stay visible.
- **Click ripples**: a ring grows and fades where each click lands (yellow left, orange
  right / drop, green free mode).
- **Help sheet**: press `?` in grid or free mode (or "Key help" in the tray menu) for every
  key, including any you remapped. `?` or Esc closes it.
- **Themes**: the `theme` section of the config sets `style` (dark / light), the colours,
  how much the grid dims the screen, label size, the dark edge around grid letters
  (`label_outline`, so they read over busy or light pages), and turns the HUD and ripples on or off.

## Known limits

- **Snapping and hints need apps that expose their accessibility tree.** GTK and Qt apps do.
  Chrome, Chromium and Electron apps (VS Code, Slack) show only their window until
  accessibility is on for them: start them with `--force-renderer-accessibility`, or turn
  on the desktop's screen reader setting. Elsewhere rings land on your usual point.

- **Open context menus own the keyboard (X11).** While a right-click menu is open the grid
  cannot start ("Another app is holding the keyboard"). Use the menu's own keys
  (arrows, Enter, the item's shortcut) or Esc it first. Popovers such as Rename work.
- **Drags hover over folders.** A drag glides to the drop point and hovers briefly, as a
  hand would, so pausing over a folder may let the file manager open it.
- **Dragging selected text moves it.** Starting a drag on text that is already selected
  drags that text; click once to clear the selection first.

## Configure

The config file is YAML (`config.example.yaml` holds every default):

| Platform | Path |
| --- | --- |
| Linux | `~/.config/vim_mouse/config.yaml` |
| Windows | `%APPDATA%\vim_mouse\config.yaml` |
| macOS | `~/Library/Application Support/vim_mouse/config.yaml` |

`VIM_MOUSE_CONFIG` overrides the path. Change only what you need; missing entries keep
their defaults.

**Settings window:** tray → *Settings…*, or `vim_mouse --settings [general|grid|free|look]`.
Every setting has a slider, key field or colour picker; settings that cannot work keep
Save off, and a key used twice in one mode gets a warning. Save rewrites the whole file
(comments in it are not kept).

**Demo:** tray → *Demo…*, or `vim_mouse --demo [LESSON]`: nine short hands-on lessons
(jump and click, the 3x3, double and right click, drag, free mode, scrolling, repeat with
a count, the key sheet), each with a target that reacts only when the move worked. The
lessons show your own keys. The demo opens by itself the first time vim_mouse starts.

**Your settings survive upgrades and reinstalls:** the config file and `state.yaml` (demo
shown, last version) live in your config folder, never next to the binary, so replacing
or reinstalling vim_mouse keeps them. Each save from the settings window keeps the
previous file as `config.yaml.bak`.

**Live reload:** a running vim_mouse checks the file twice a second and applies a change
as soon as it is idle (no grid or free mode, no keys held), with a "settings reloaded"
toast. A file that does not parse is ignored with a warning; the running settings stay.

```sh
vim_mouse --settings [TAB]         # the settings window
vim_mouse --demo [LESSON]          # the hands-on demo
vim_mouse --print-default-config   # every setting with its default
vim_mouse --config-path            # where the config is read from
vim_mouse --version
vim_mouse --preview DIR            # write PNGs of every overlay state to DIR (no windows)
```

`VIM_MOUSE_DEBUG=1` prints every key event (Linux).

## Test

```sh
cargo test
```

The tests cover config loading, the grid and zoom geometry, every mode of the
controller (with a fake pointer and a simulated clock)
and rendering of every overlay.

To type-check the other platforms from Linux:

```sh
rustup target add x86_64-pc-windows-msvc x86_64-apple-darwin
CARGO_TARGET_DIR=target-win cargo check --target x86_64-pc-windows-msvc
CARGO_TARGET_DIR=target-mac cargo check --target x86_64-apple-darwin
```

## Layout

| Path | What |
| --- | --- |
| `src/main.rs` | Command line |
| `src/app.rs` | Main loop; puts the controller's state on screen |
| `src/controller.rs` | Modes and key handling |
| `src/grid.rs` | Grid state and geometry, nested 3x3 zoom |
| `src/render.rs` | Drawing: grid, HUD, ripples, toasts, help sheet (tiny-skia) |
| `src/config.rs`, `src/keys.rs` | Config file and key names |
| `src/reload.rs` | Watches the config file for live reload |
| `src/settings.rs` | Settings window (egui) |
| `src/demo.rs` | Demo lessons (egui) |
| `src/state.rs` | `state.yaml`: demo shown, last version |
| `src/hints.rs` | Hint mode's labels: one key for usual targets, prefix-free two keys for the rest |
| `src/hot.rs` | `hotspots.yaml`: where you usually pick, per app, for the grid's rings |
| `src/platform/` | One backend per OS: `x11.rs`, `windows.rs`, `macos.rs`; `atspi.rs`, the Linux accessibility lookups for snapping rings |
| `config.example.yaml` | Every setting with its default |
| `CHANGELOG.md` | What changed in each version |
| `assets/` | DejaVu Sans Bold for the HUD, toasts and help sheet (Bitstream Vera licence); Liberation Serif, a free font with the metrics of Times New Roman, for the grid letters and 3x3 digits (SIL OFL); `icon.png`, the tray icon at 256 px for this README (drawn by `src/platform/icon.rs`) |

## License

MIT, see [LICENSE](LICENSE). The bundled fonts keep their own licences: DejaVu Sans
(Bitstream Vera licence, `assets/DejaVuSans-LICENSE.txt`) and Liberation Serif (SIL Open
Font License 1.1, `assets/LiberationSerif-LICENSE.txt`).
