# vim_mouse (Rust)

A Rust port of [vim_mouse](../README.md): the same keys, the same grid with nested
3x3 zoom, free mode, pointer HUD, click ripples, help sheet, tray menu and the same
YAML config file. One self-contained binary per platform, no Python or Qt needed.

## Build and run

```sh
cd rust
cargo build --release
./target/release/vim_mouse
```

Quit from the tray icon (where the desktop shows one) or with Ctrl+C in the terminal.

| Platform | Status |
| --- | --- |
| Linux, X11 session | Supported; tested in a nested X server (Xephyr) |
| Windows 10 / 11 | Written and type-checked; not yet run on a real Windows machine |
| macOS | Written and type-checked; not yet run on a real Mac |
| Linux, Wayland | Not supported (no global key capture or overlay); use an X11 session |

### Linux (X11)

Pure Rust (x11rb): no `-dev` packages are needed to build. The X server needs the
XInput2, XTEST and SHAPE extensions (every desktop X server has them), and see-through
overlays need a compositor (GNOME, KDE and most desktops run one).

The tray icon uses StatusNotifierItem. Stock GNOME shows none without an AppIndicator
extension; vim_mouse still registers, and the icon appears once a tray host runs.

Do not run it next to the Python vim_mouse: both would answer the same Shift taps.
Stop one first (`vim-mouse stop` for the Python one).

### Windows

Build on Windows with `cargo build --release`. The keyboard is read with a low-level
keyboard hook and overlays are layered windows; the process is per-monitor DPI aware,
so sizes follow the display scale.

### macOS

Build on a Mac with `cargo build --release`. vim_mouse needs **Accessibility** (and on
recent macOS **Input Monitoring**) permission: System Settings › Privacy & Security.
The first start asks for it; grant it and start vim_mouse again. Alt is the Option key.

## Configure

The config file is the same YAML as the Python version's, so one file serves both:

| Platform | Path |
| --- | --- |
| Linux | `~/.config/vim_mouse/config.yaml` |
| Windows | `%APPDATA%\vim_mouse\config.yaml` |
| macOS | `~/Library/Application Support/vim_mouse/config.yaml` |

`VIM_MOUSE_CONFIG` overrides the path. Change only what you need; missing entries keep
their defaults.

**Settings window:** tray → *Settings…* (Linux), or `vim_mouse --settings [general|grid|free|look]`.
Every setting has a slider, key field or colour picker; settings that cannot work keep
Save off, and a key used twice in one mode gets a warning. Save rewrites the whole file
(comments in it are not kept).

**Live reload:** a running vim_mouse checks the file twice a second and applies a change
as soon as it is idle (no grid or free mode, no keys held), with a "settings reloaded"
toast. A file that does not parse is ignored with a warning; the running settings stay.

```sh
vim_mouse --settings [TAB]         # the settings window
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
controller (ported from the Python suite, with a fake pointer and a simulated clock)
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
| `src/controller.rs` | Modes and key handling (port of the Python `Controller`) |
| `src/grid.rs` | Grid state and geometry, nested 3x3 zoom |
| `src/render.rs` | Drawing: grid, HUD, ripples, toasts, help sheet (tiny-skia) |
| `src/config.rs`, `src/keys.rs` | Config file and key names |
| `src/reload.rs` | Watches the config file for live reload |
| `src/settings.rs` | Settings window (egui) |
| `src/platform/` | One backend per OS: `x11.rs`, `windows.rs`, `macos.rs` |
| `assets/` | DejaVu Sans Bold for all text, DejaVu Sans ExtraLight for the grid letters (Bitstream Vera licence) |
