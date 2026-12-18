# vim_mouse

Control the mouse from the keyboard on Linux (X11) and Windows, in the style of
[Mouseless](https://mouseless.click): a grid overlay for jumping anywhere, and a
free mode for smooth movement, clicks, drags and scrolling.

## Run

```sh
pip install -r requirements.txt
python3 vim_mouse.py
```

Quit from the tray icon, or with Ctrl+C in the terminal. The tray menu also
turns the hotkeys off and on.

A Rust version with the same keys and config file lives in [`rust/`](rust/README.md):
one binary, no Python or Qt, and code for Linux (X11), Windows and macOS.

| Platform | Status |
| --- | --- |
| Linux, X11 session | Supported; tested live |
| Windows 10 / 11 | Supported in code and unit tests; not yet tried on a real Windows machine |
| Linux, Wayland | Not supported (no global key capture or overlay); use an X11 session |
| macOS | Not supported |

On Linux, keys are kept from other apps with an X11 keyboard grab. On Windows,
pynput's low-level keyboard hook blocks them while grid or free mode is on.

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
| Grid | tap Alt | Keep the pointer here and close |
| Grid | tap Shift | Next monitor |
| Grid | Esc | Close and put the pointer back |
| Free | hold h j k l | Move |
| Free | hold s / d / f | Faster (they stack) |
| Free | hold a | Slower |
| Free | Space / r / e | Left / right / middle button (hold to drag) |
| Free | m , . / | Scroll up, down, left, right |
| Free | Esc, or tap Left Ctrl | Back to normal typing |

## What you see

- **Grid**: each cell shows its two keys in bright letters (row, then column).
  After the first key only that row stays lit, with its second letters enlarged. Picking a
  cell opens a rounded 3x3 panel and the pointer moves to each pick. After a digit
  the picked box splits into a finer 3x3 (same 1-9 layout, smaller digits), so a point between
  two digits is a digit or two away. With the default 96 px panel the steps are 32, 11
  and 4 px; at the deepest level a digit replaces the last pick.
- **Pointer glide**: grid jumps ease to the target in about 80 ms so the eye can follow
  (`theme.animate_ms`, 0 = jump). A click always waits for the pointer to arrive.
- **Drags**: a dashed line runs from where the drag started to the drop point.
- **Free mode HUD**: a ring around the pointer with a chip - `FREE`, `FREE · fast`,
  `FREE · slow`, `DRAG` - and the buttons being held (`L`, `R`, `M`). Near a screen edge
  the chip flips to stay visible.
- **Click ripples**: a ring grows and fades where each click lands (yellow left, orange
  right / drop, green free mode).
- **Help sheet**: press `?` in grid or free mode (or "Key help" in the tray menu) for every
  key, including any you remapped. `?` or Esc closes it.
- **Themes**: the `theme` section of the config sets `style` (dark / light), the colours,
  how much the grid dims the screen, label size, and turns the HUD and ripples on or off.

## Known limits

- **Open context menus own the keyboard (X11).** While a right-click menu is open the grid
  cannot start ("Another app is holding the keyboard"). Use the menu's own keys
  (arrows, Enter, the item's shortcut) or Esc it first. Popovers such as Rename work.
- **Drags hover over folders.** A drag glides to the drop point and hovers briefly, as a
  hand would, so pausing over a folder may let the file manager open it.
- **Dragging selected text moves it.** Starting a drag on text that is already selected
  drags that text; click once to clear the selection first.

## Configure

```sh
mkdir -p ~/.config/vim_mouse
cp config.example.yaml ~/.config/vim_mouse/config.yaml
```

On Windows the file is `%APPDATA%\vim_mouse\config.yaml`:

```bat
mkdir "%APPDATA%\vim_mouse"
copy config.example.yaml "%APPDATA%\vim_mouse\config.yaml"
```

Change only what you need; missing entries keep their defaults.
`python3 vim_mouse.py --print-default-config` prints the defaults.
Set `VIM_MOUSE_CONFIG` to use another path.

## Test

```sh
python3 tests/test_vim_mouse.py
```

The tests use stand-ins for `pynput` and `pynput.mouse` (in `tests/stubs`) and an
offscreen Qt, so they need only PyQt5 and PyYAML.

## Layout

| Path | What |
| --- | --- |
| `vim_mouse.py` | The app |
| `rust/` | The Rust version ([its README](rust/README.md)) |
| `config.example.yaml` | Default settings |
| `CHANGELOG.md` | What changed in each version |
| `tests/` | Behaviour tests and library stand-ins |
| `archive/` | Retired prototypes (Tkinter v1-v7, Qt v1-v3, `monitors.py`, `paste.py`), kept for reference only |
