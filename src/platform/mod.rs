//! What vim_mouse needs from the operating system, and one backend per OS.
//!
//! Coordinates are global screen coordinates in the platform's own units:
//! physical pixels on X11 and Windows (the process is DPI aware), points on
//! macOS (Quartz global space, origin top-left of the main display).

use std::time::Duration;

#[cfg(target_os = "linux")]
mod atspi;
#[cfg(target_os = "linux")]
mod x11;
#[cfg(target_os = "linux")]
pub use x11::open;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use self::windows::open;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub use macos::open;

pub mod icon;

pub type Point = (i32, i32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Rect {
        Rect { x, y, w, h }
    }
    pub fn contains(&self, (px, py): Point) -> bool {
        px >= self.x && py >= self.y && px < self.x + self.w && py < self.y + self.h
    }
    pub fn right(&self) -> i32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> i32 {
        self.y + self.h
    }
}

/// Which element of an app a spot is, as its accessibility tree names it: its role
/// (the AT-SPI role number: push button, link, page tab…) and its name ("Send").
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct Elem {
    pub role: u32,
    pub name: String,
}

/// What the accessibility tree says about one usual target.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))] // only Linux has the tree so far
pub enum Found {
    /// No answer (the app exposes nothing there, or the search ran out of time).
    Unknown,
    /// Its element was looked for in the whole window and is not showing.
    Gone,
    /// The clickable element there now (or, for a named spot, where it went).
    At(Rect),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Button {
    Left,
    Right,
    Middle,
}

/// Something the platform wants the app to know.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))] // the accessibility answers: Linux only
pub enum Event {
    /// A key went down or up anywhere on the desktop.
    /// `id`: the key id (see `keys.rs`), already taking Shift into account for
    /// characters ("/" vs "?"); None for keys vim_mouse has no name for.
    /// `phys`: the physical key (X11 keycode, Windows virtual-key code, macOS
    /// virtual keycode), so a release is matched to its press even when Shift
    /// changed the key's name in between.
    /// Auto-repeat may arrive as repeated presses; the app handles that.
    Key { id: Option<String>, phys: Option<u32>, pressed: bool },
    /// Tray menu: "Enabled" toggled.
    SetEnabled(bool),
    /// Tray menu: "Key help".
    ToggleHelp,
    /// Tray menu: "Settings…".
    OpenSettings,
    /// Tray menu: "Demo…".
    OpenDemo,
    /// Tray menu: "Restart": quit, then start again with the same arguments
    /// (picks up a rebuilt binary).
    Restart,
    /// Tray menu: "Quit".
    Quit,
    /// The help sheet's close button was clicked.
    CloseHelp,
    /// The answer to `Io::snap` number `id`, one per target asked about.
    Snapped { id: u64, found: Vec<Found> },
    /// The answer to `Io::identify` number `id`: the clickable element at `point`.
    Identified { id: u64, point: Point, elem: Option<Elem> },
    /// The answer to `Io::hints` number `id`: the clickable elements showing in the
    /// focused window. `complete`: all of its tree was read (else the first part).
    Hints { id: u64, targets: Vec<(Rect, Option<Elem>)>, complete: bool },
    /// The answer to `Io::menu_open` number `id`: a desktop menu (a tray or top bar
    /// menu) is open, which is what holds the keyboard.
    MenuOpen { id: u64, open: bool },
    /// The answer to `Io::panel`: where the desktop panel's buttons are.
    Panel { rects: Vec<Rect> },
}

/// Pointer, monitors and keyboard grab: everything the controller touches.
pub trait Io {
    fn cursor(&self) -> Point;
    /// Put the pointer at (x, y). Apps must see real motion (with any held
    /// button, as a drag), not just a cursor warp.
    fn move_to(&mut self, x: i32, y: i32);
    fn button(&mut self, b: Button, down: bool);
    /// Press and release. Repeated quickly, apps must see a double / triple click.
    fn click(&mut self, b: Button) {
        self.button(b, true);
        self.button(b, false);
    }
    /// Wheel notches: +dy scrolls up, +dx scrolls right.
    fn scroll(&mut self, dx: i32, dy: i32);
    /// Monitor rectangles; the first is the primary one.
    fn monitors(&self) -> Vec<Rect>;
    /// Start (true) or stop keeping keys from other apps. While on, `Event::Key`
    /// still arrives for every key. Returns false if the keyboard could not be taken.
    fn set_grab(&mut self, on: bool) -> bool;
    /// The focused app (a stable name such as its window class) and its window's
    /// rectangle, for the grid's usual targets. None where the platform can't tell.
    fn focus(&self) -> Option<(String, Rect)> {
        None
    }
    /// Ask, in the background, about each usual target of the app `focus` last named:
    /// the clickable element at its point, or, for one with a remembered element,
    /// where that element is now. The answer comes as `Event::Snapped` with this
    /// `id` (or never, where the platform can't tell).
    fn snap(&mut self, _id: u64, _targets: Vec<(Point, Option<Elem>)>) {}
    /// Ask, in the background, which clickable element is at `point` in that app;
    /// the answer comes as `Event::Identified`.
    fn identify(&mut self, _id: u64, _point: Point) {}
    /// Ask, in the background, for every clickable element showing in that app's
    /// focused window, and the desktop panel's buttons (tray icons) where the
    /// platform can find them; the answer comes as `Event::Hints`. False where the platform
    /// can't tell, so nothing will come.
    fn hints(&mut self, _id: u64) -> bool {
        false
    }
    /// Ask, in the background, whether a desktop menu (GNOME Shell's tray and top
    /// bar menus) is open; the answer comes as `Event::MenuOpen`. False where the
    /// platform can't tell, so nothing will come.
    fn menu_open(&mut self, _id: u64) -> bool {
        false
    }
    /// Ask, in the background, where the desktop panel's buttons (tray icons, GNOME's
    /// top bar) are; the answer comes as `Event::Panel`, or never where the platform
    /// can't tell.
    fn panel(&mut self) {}
}

/// An overlay window: borderless, transparent, always on top, never focused,
/// and clicks pass through it.
pub trait Surface {
    /// Show `img` at `rect`. `img` is premultiplied RGBA (tiny-skia), sized
    /// `rect.w * ratio` x `rect.h * ratio` where ratio = `Platform::pixel_ratio(rect)`.
    fn show(&mut self, rect: Rect, img: &tiny_skia::Pixmap);
    /// Move a shown surface without redrawing it (top-left corner).
    fn move_to(&mut self, x: i32, y: i32);
    fn hide(&mut self);
    /// Let clicks land on `area` (surface coordinates) instead of passing through;
    /// a click there arrives as `Event::CloseHelp`. None: all clicks pass again.
    /// Only where `Platform::clickable_overlays` says so.
    fn set_clickable(&mut self, _area: Option<Rect>) {}
}

pub trait Platform: Io {
    /// Wait up to `timeout` for events, keeping the window system serviced.
    /// Returns as soon as there is at least one event (or the time is up).
    fn wait(&mut self, timeout: Duration) -> Vec<Event>;
    fn new_surface(&mut self) -> Box<dyn Surface>;
    /// Image pixels per coordinate unit for a surface at `rect` (2.0 on Retina, else 1.0).
    fn pixel_ratio(&self, at: Rect) -> f32;
    /// Multiplier for fixed-size UI such as text and the pointer HUD (Windows: DPI / 96).
    fn ui_scale(&self) -> f32;
    /// Show frame `t` (0 to 1) of the tray icon's start-up animation (`icon::tray_frame`).
    fn set_tray_frame(&mut self, _t: f32) {}
    /// Whether `Surface::set_clickable` works here, so a close button can be drawn.
    fn clickable_overlays(&self) -> bool {
        false
    }
    /// Whether the tray host shows the icon yet, so the animation is seen.
    fn tray_ready(&self) -> bool {
        true
    }
}
