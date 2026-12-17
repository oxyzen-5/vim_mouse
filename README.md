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
| Anywhere | tap Left Ctrl | Free mode on / off |
| Grid | two letters (row, column) | Jump to that cell |
| Grid | 1-9 | Refine inside the cell (3x3) |
| Grid | Space | Left click; press again quickly for double / triple |
| Grid | Shift + Space | Right click |
| Grid | Alt + Space | Start a drag; pick the drop cell, Space drops |
| Grid, mid-drag | tap Ctrl | Carry the drag into free mode (button stays down) to scroll or fine-tune; Space or Esc drops |
| Grid | Backspace | Undo the last key |
| Grid | tap Alt | Keep the pointer here and close |
| Grid | tap Shift | Next monitor |
| Grid | Esc | Close and put the pointer back |
| Free | hold h j k l | Move |
| Free | hold s / d / f | Faster (they stack) |
| Free | hold a | Slower |
| Free | Space / r / e | Left / right / middle button (hold to drag) |
| Free | m , . / | Scroll up, down, left, right |
| Free | Esc, or tap Left Ctrl | Back to normal typing |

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
| `config.example.yaml` | Default settings |
| `tests/` | Behaviour tests and library stand-ins |
| `archive/` | Retired prototypes (Tkinter v1-v7, Qt v1-v3, `monitors.py`, `paste.py`), kept for reference only |
