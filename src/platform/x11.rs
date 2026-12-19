//! Linux / X11 backend, pure Rust (x11rb): no C libraries needed.
//!
//! - Keys: XInput2 raw key events on the root window while idle; while
//!   vim_mouse holds the keyboard grab, the server sends the grabbing client
//!   core key events instead (and may stop the raw ones), so those are used.
//!   Both carry the hardware keycode, mapped to a key id with the server's keymap.
//! - Keeping keys from other apps: XGrabKeyboard on the same connection.
//! - Pointer and buttons: XTest fake input, so apps see real motion and drags.
//! - Overlays: override-redirect windows with a 32-bit ARGB visual (needs a
//!   compositor for transparency, which every current desktop has) and an empty
//!   input shape, so clicks go through. Each frame is uploaded into a server
//!   pixmap that becomes the window background: the server repaints it itself.
//! - Tray: a StatusNotifierItem over D-Bus (ksni).

use std::cell::Cell;
use std::collections::HashSet;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use x11rb::connection::{Connection, RequestConnection};
use x11rb::protocol::randr::ConnectionExt as _;
use x11rb::protocol::shape::{ConnectionExt as _, SK, SO};
use x11rb::protocol::xinput::{self, ConnectionExt as _};
use x11rb::protocol::xproto::{
    AtomEnum, ChangeWindowAttributesAux, ClipOrdering, ColormapAlloc, ConfigureWindowAux, ConnectionExt as _,
    CreateGCAux, CreateWindowAux, EventMask, GrabMode, GrabStatus, ImageFormat, StackMode, Window,
    WindowClass,
};
use x11rb::protocol::xtest::ConnectionExt as _;
use x11rb::protocol::Event as XEvent;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;
use x11rb::{CURRENT_TIME, NONE};

use super::atspi::{Job, Snapper};
use super::{Button, Elem, Event, Io, Platform, Point, Rect, Surface};
use crate::config::Config;

type Conn = Arc<RustConnection>;

/// Keycode -> keysyms, from the server.
struct Keymap {
    min: u8,
    per: usize,
    syms: Vec<u32>,
}

impl Keymap {
    fn load(conn: &RustConnection) -> Result<Keymap, String> {
        let setup = conn.setup();
        let (min, max) = (setup.min_keycode, setup.max_keycode);
        let r = conn
            .get_keyboard_mapping(min, max - min + 1)
            .map_err(|e| e.to_string())?
            .reply()
            .map_err(|e| e.to_string())?;
        Ok(Keymap { min, per: r.keysyms_per_keycode as usize, syms: r.keysyms })
    }

    /// Keysym for `code`: the shifted one if Shift is held and the key has one.
    fn keysym(&self, code: u8, shift: bool) -> u32 {
        if code < self.min || self.per == 0 {
            return 0;
        }
        let base = (code - self.min) as usize * self.per;
        let plain = self.syms.get(base).copied().unwrap_or(0);
        let shifted = if self.per > 1 { self.syms.get(base + 1).copied().unwrap_or(0) } else { 0 };
        if shift && shifted != 0 {
            shifted
        } else {
            plain
        }
    }
}

/// Keysym -> vim_mouse key id (see keys.rs).
fn keysym_id(sym: u32) -> Option<String> {
    let name = match sym {
        0x20 => "space",
        0xff08 => "backspace",
        0xff09 => "tab",
        0xff0d => "enter",
        0xff13 => "pause",
        0xff14 => "scroll_lock",
        0xff1b => "esc",
        0xff50 => "home",
        0xff51 => "left",
        0xff52 => "up",
        0xff53 => "right",
        0xff54 => "down",
        0xff55 => "page_up",
        0xff56 => "page_down",
        0xff57 => "end",
        0xff61 => "print_screen",
        0xff63 => "insert",
        0xff67 => "menu",
        0xff7f => "num_lock",
        0xffff => "delete",
        0xffe1 => "shift",
        0xffe2 => "shift_r",
        0xffe3 => "ctrl",
        0xffe4 => "ctrl_r",
        0xffe5 => "caps_lock",
        0xffe7 | 0xffeb => "cmd", // Meta_L, Super_L
        0xffe8 | 0xffec => "cmd_r",
        0xffe9 => "alt",
        0xffea => "alt_r",
        0xfe03 => "alt_gr",
        0xffbe..=0xffd5 => return Some(format!("f{}", sym - 0xffbe + 1)),
        0x21..=0x7e | 0xa0..=0xff => {
            return char::from_u32(sym).map(|c| c.to_lowercase().to_string());
        }
        0x0100_0100..=0x0110_ffff => {
            return char::from_u32(sym - 0x0100_0000).map(|c| c.to_lowercase().to_string());
        }
        _ => return None,
    };
    Some(name.to_string())
}

fn is_shift(sym: u32) -> bool {
    sym == 0xffe1 || sym == 0xffe2
}

/// Reads raw key events and turns them into `Event::Key`.
fn input_thread(conn: Conn, keymap: Arc<Mutex<Keymap>>, grabbed: Arc<AtomicBool>, tx: Sender<Event>) {
    let mut shift_down: HashSet<u8> = HashSet::new();
    let debug = std::env::var_os("VIM_MOUSE_DEBUG").is_some();
    loop {
        let ev = match conn.wait_for_event() {
            Ok(ev) => ev,
            Err(e) => {
                eprintln!("vim_mouse: lost the X connection: {e}");
                let _ = tx.send(Event::Quit);
                return;
            }
        };
        // one source at a time, so no key is seen twice
        let grab = grabbed.load(Ordering::SeqCst);
        let (code, pressed) = match ev {
            XEvent::XinputRawKeyPress(e) if !grab => (e.detail as u8, true),
            XEvent::XinputRawKeyRelease(e) if !grab => (e.detail as u8, false),
            XEvent::KeyPress(e) if grab => (e.detail, true),
            XEvent::KeyRelease(e) if grab => (e.detail, false),
            // only an overlay's clickable area takes clicks: the help sheet's close button
            XEvent::ButtonPress(_) => {
                if tx.send(Event::CloseHelp).is_err() {
                    return;
                }
                continue;
            }
            XEvent::MappingNotify(_) => {
                if let Ok(k) = Keymap::load(&conn) {
                    *keymap.lock().unwrap() = k;
                }
                continue;
            }
            other => {
                // grabbed core key events, errors of unchecked requests
                if debug {
                    eprintln!("vim_mouse: X event {other:?}");
                }
                continue;
            }
        };
        let km = keymap.lock().unwrap();
        let base = km.keysym(code, false);
        if is_shift(base) {
            if pressed {
                shift_down.insert(code);
            } else {
                shift_down.remove(&code);
            }
        }
        let sym = km.keysym(code, !shift_down.is_empty());
        drop(km);
        let id = keysym_id(sym).or_else(|| keysym_id(base));
        if debug {
            eprintln!("vim_mouse: key {code} {} -> {id:?}", if pressed { "down" } else { "up" });
        }
        if tx.send(Event::Key { id, phys: Some(code as u32), pressed }).is_err() {
            return;
        }
    }
}

pub struct X11 {
    conn: Conn,
    root: Window,
    screen_size: (u16, u16),
    visual: u32,
    colormap: u32,
    rx: Receiver<Event>,
    /// Shared with the input thread: which key events to read.
    grabbed: Arc<AtomicBool>,
    tray: Option<ksni::blocking::Handle<Tray>>,
    tray_fetched: Arc<AtomicBool>,
    /// AT-SPI lookups for the usual targets.
    snapper: Option<Snapper>,
    /// The process and window `focus` found last, for `snap`.
    last_focus: Cell<Option<(u32, Rect)>>,
}

pub fn open(_cfg: &Config) -> Result<Box<dyn Platform>, String> {
    if std::env::var("XDG_SESSION_TYPE").map(|v| v == "wayland").unwrap_or(false) {
        eprintln!("vim_mouse: Wayland is not supported; log in to an X11 session (trying XWayland anyway).");
    }
    let (conn, screen_num) = x11rb::connect(None).map_err(|e| format!("cannot open the X display: {e}"))?;
    let conn = Arc::new(conn);
    let screen = conn.setup().roots[screen_num].clone();
    let root = screen.root;

    for ext in [xinput::X11_EXTENSION_NAME, "XTEST", "SHAPE"] {
        if conn.extension_information(ext).map_err(|e| e.to_string())?.is_none() {
            return Err(format!("the X server lacks the {ext} extension"));
        }
    }
    let v = conn
        .xinput_xi_query_version(2, 2)
        .map_err(|e| e.to_string())?
        .reply()
        .map_err(|e| e.to_string())?;
    if v.major_version < 2 {
        return Err("the X server lacks XInput 2".into());
    }
    conn.xinput_xi_select_events(
        root,
        &[xinput::EventMask {
            deviceid: xinput::Device::ALL_MASTER.into(),
            mask: vec![xinput::XIEventMask::RAW_KEY_PRESS | xinput::XIEventMask::RAW_KEY_RELEASE],
        }],
    )
    .map_err(|e| e.to_string())?
    .check()
    .map_err(|e| format!("cannot listen to the keyboard: {e:?}"))?;

    // a 32-bit TrueColor visual for see-through overlays
    let visual = screen
        .allowed_depths
        .iter()
        .filter(|d| d.depth == 32)
        .flat_map(|d| d.visuals.iter())
        .find(|v| v.class == x11rb::protocol::xproto::VisualClass::TRUE_COLOR)
        .map(|v| v.visual_id)
        .ok_or("the X server has no 32-bit visual for transparent overlays")?;
    let colormap = conn.generate_id().map_err(|e| e.to_string())?;
    conn.create_colormap(ColormapAlloc::NONE, colormap, root, visual).map_err(|e| e.to_string())?;

    let keymap = Arc::new(Mutex::new(Keymap::load(&conn)?));
    let (tx, rx) = channel();
    let grabbed = Arc::new(AtomicBool::new(false));
    {
        let (conn, keymap, grabbed, tx) = (conn.clone(), keymap.clone(), grabbed.clone(), tx.clone());
        std::thread::Builder::new()
            .name("vim_mouse-keys".into())
            .spawn(move || input_thread(conn, keymap, grabbed, tx))
            .map_err(|e| e.to_string())?;
    }
    conn.flush().map_err(|e| e.to_string())?;

    let tray_fetched = Arc::new(AtomicBool::new(false));
    let snapper = Snapper::spawn(tx.clone());
    let tray = spawn_tray(tx, tray_fetched.clone());
    Ok(Box::new(X11 {
        conn,
        root,
        screen_size: (screen.width_in_pixels, screen.height_in_pixels),
        visual,
        colormap,
        rx,
        grabbed,
        tray,
        tray_fetched,
        snapper,
        last_focus: Cell::new(None),
    }))
}

impl Io for X11 {
    fn cursor(&self) -> Point {
        match self.conn.query_pointer(self.root).ok().and_then(|c| c.reply().ok()) {
            Some(r) => (r.root_x as i32, r.root_y as i32),
            None => (0, 0),
        }
    }

    fn move_to(&mut self, x: i32, y: i32) {
        let _ = self.conn.xtest_fake_input(
            x11rb::protocol::xproto::MOTION_NOTIFY_EVENT,
            0, // absolute
            CURRENT_TIME,
            self.root,
            x.clamp(i16::MIN as i32, i16::MAX as i32) as i16,
            y.clamp(i16::MIN as i32, i16::MAX as i32) as i16,
            0,
        );
        let _ = self.conn.flush();
    }

    fn button(&mut self, b: Button, down: bool) {
        let detail = match b {
            Button::Left => 1,
            Button::Middle => 2,
            Button::Right => 3,
        };
        self.fake_button(detail, down);
        let _ = self.conn.flush();
    }

    fn scroll(&mut self, dx: i32, dy: i32) {
        // X11 wheels are buttons: 4 up, 5 down, 6 left, 7 right
        let (v, h) = (if dy > 0 { 4 } else { 5 }, if dx > 0 { 7 } else { 6 });
        for _ in 0..dy.unsigned_abs() {
            self.fake_button(v, true);
            self.fake_button(v, false);
        }
        for _ in 0..dx.unsigned_abs() {
            self.fake_button(h, true);
            self.fake_button(h, false);
        }
        let _ = self.conn.flush();
    }

    fn monitors(&self) -> Vec<Rect> {
        let mut list: Vec<(bool, Rect)> = self
            .conn
            .randr_get_monitors(self.root, true)
            .ok()
            .and_then(|c| c.reply().ok())
            .map(|r| {
                r.monitors
                    .iter()
                    .map(|m| (m.primary, Rect::new(m.x as i32, m.y as i32, m.width as i32, m.height as i32)))
                    .collect()
            })
            .unwrap_or_default();
        list.sort_by_key(|(primary, r)| (!primary, r.x, r.y));
        let mut rects: Vec<Rect> = list.into_iter().map(|(_, r)| r).filter(|r| r.w > 0 && r.h > 0).collect();
        if rects.is_empty() {
            rects.push(Rect::new(0, 0, self.screen_size.0 as i32, self.screen_size.1 as i32));
        }
        rects
    }

    fn set_grab(&mut self, on: bool) -> bool {
        if on == self.grabbed.load(Ordering::SeqCst) {
            return true;
        }
        if on {
            for _ in 0..20 {
                // another client may hold it for a moment
                let status = self
                    .conn
                    .grab_keyboard(false, self.root, CURRENT_TIME, GrabMode::ASYNC, GrabMode::ASYNC)
                    .ok()
                    .and_then(|c| c.reply().ok())
                    .map(|r| r.status);
                if status == Some(GrabStatus::SUCCESS) {
                    self.grabbed.store(true, Ordering::SeqCst);
                    return true;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            return false;
        }
        let _ = self.conn.ungrab_keyboard(CURRENT_TIME);
        let _ = self.conn.flush();
        self.grabbed.store(false, Ordering::SeqCst);
        true
    }

    /// The focused app window, named by its `WM_CLASS` class, with its rectangle in
    /// root coordinates (without the frame): `_NET_ACTIVE_WINDOW`, which EWMH window
    /// managers set, else the X input focus and the windows above it (GNOME leaves
    /// the active window at 0 at times).
    fn focus(&self) -> Option<(String, Rect)> {
        self.last_focus.set(None);
        let c = &self.conn;
        let active = c
            .intern_atom(true, b"_NET_ACTIVE_WINDOW")
            .ok()
            .and_then(|r| r.reply().ok())
            .map(|r| r.atom)
            .filter(|&a| a != NONE)
            .and_then(|a| c.get_property(false, self.root, a, AtomEnum::WINDOW, 0, 1).ok()?.reply().ok())
            .and_then(|r| r.value32()?.next())
            .filter(|&w| w != NONE);
        let mut win = match active {
            Some(w) => w,
            None => c.get_input_focus().ok()?.reply().ok()?.focus,
        };
        let mut name = None;
        for _ in 0..8 {
            if win == NONE || win == self.root || win == 1 {
                return None; // PointerRoot or the desktop itself: no app
            }
            let r = c.get_property(false, win, AtomEnum::WM_CLASS, AtomEnum::STRING, 0, 256).ok()?.reply().ok()?;
            // "instance\0Class\0": the class names the app across its windows
            let mut parts = r.value.split(|&b| b == 0).filter(|s| !s.is_empty());
            let (instance, class) = (parts.next(), parts.next());
            if let Some(n) = class.or(instance) {
                name = Some(String::from_utf8_lossy(n).to_lowercase());
                break;
            }
            win = c.query_tree(win).ok()?.reply().ok()?.parent;
        }
        let name = name?;
        let g = c.get_geometry(win).ok()?.reply().ok()?;
        let at = c.translate_coordinates(win, self.root, 0, 0).ok()?.reply().ok()?;
        let rect = Rect::new(at.dst_x as i32, at.dst_y as i32, g.width as i32, g.height as i32);
        if rect.w <= 0 || rect.h <= 0 {
            return None;
        }
        let pid = c
            .intern_atom(true, b"_NET_WM_PID")
            .ok()
            .and_then(|r| r.reply().ok())
            .map(|r| r.atom)
            .filter(|&a| a != NONE)
            .and_then(|a| c.get_property(false, win, a, AtomEnum::CARDINAL, 0, 1).ok()?.reply().ok())
            .and_then(|r| r.value32()?.next());
        self.last_focus.set(pid.map(|p| (p, rect)));
        Some((name, rect))
    }

    fn snap(&mut self, id: u64, targets: Vec<(Point, Option<Elem>)>) {
        if let (Some(s), Some((pid, win))) = (&self.snapper, self.last_focus.get()) {
            s.ask(Job::Snap { id, pid, win, targets });
        }
    }

    fn identify(&mut self, id: u64, point: Point) {
        if let (Some(s), Some((pid, win))) = (&self.snapper, self.last_focus.get()) {
            s.ask(Job::Identify { id, pid, win, point });
        }
    }

    fn hints(&mut self, id: u64) -> bool {
        // with no window focused (the desktop) the panel's buttons are still labelled
        let Some(s) = &self.snapper else { return false };
        s.ask(Job::Hints { id, focus: self.last_focus.get() });
        true
    }

    fn panel(&mut self) {
        if let Some(s) = &self.snapper {
            s.ask(Job::Panel);
        }
    }

    fn menu_open(&mut self, id: u64) -> bool {
        let Some(s) = &self.snapper else { return false };
        s.ask(Job::MenuOpen { id });
        true
    }
}

impl X11 {
    fn fake_button(&self, detail: u8, down: bool) {
        let kind = if down {
            x11rb::protocol::xproto::BUTTON_PRESS_EVENT
        } else {
            x11rb::protocol::xproto::BUTTON_RELEASE_EVENT
        };
        let _ = self.conn.xtest_fake_input(kind, detail, CURRENT_TIME, self.root, 0, 0, 0);
    }
}

impl Platform for X11 {
    fn wait(&mut self, timeout: Duration) -> Vec<Event> {
        let mut out = Vec::new();
        if let Ok(ev) = self.rx.recv_timeout(timeout) {
            out.push(ev);
            out.extend(self.rx.try_iter());
        }
        out
    }

    fn new_surface(&mut self) -> Box<dyn Surface> {
        Box::new(XSurface {
            conn: self.conn.clone(),
            root: self.root,
            visual: self.visual,
            colormap: self.colormap,
            win: None,
            gc: None,
            pixmap: None,
            rect: Rect::default(),
            mapped: false,
        })
    }

    fn pixel_ratio(&self, _at: Rect) -> f32 {
        1.0
    }

    fn ui_scale(&self) -> f32 {
        1.0
    }

    fn clickable_overlays(&self) -> bool {
        true
    }

    fn tray_ready(&self) -> bool {
        self.tray_fetched.load(Ordering::SeqCst)
    }

    fn set_tray_frame(&mut self, t: f32) {
        if let Some(h) = &self.tray {
            h.update(|tray: &mut Tray| tray.frame = t);
        }
    }
}

impl Drop for X11 {
    fn drop(&mut self) {
        if self.grabbed.load(Ordering::SeqCst) {
            let _ = self.conn.ungrab_keyboard(CURRENT_TIME);
            let _ = self.conn.flush();
        }
    }
}

// ---- overlay windows ------------------------------------------------------------------
struct XSurface {
    conn: Conn,
    root: Window,
    visual: u32,
    colormap: u32,
    win: Option<Window>,
    gc: Option<u32>,
    pixmap: Option<(u32, u16, u16)>,
    rect: Rect,
    mapped: bool,
}

impl XSurface {
    fn window(&mut self, r: Rect) -> Option<Window> {
        if let Some(w) = self.win {
            return Some(w);
        }
        let c = &self.conn;
        let win = c.generate_id().ok()?;
        let aux = CreateWindowAux::new()
            .background_pixel(0)
            .border_pixel(0)
            .colormap(self.colormap)
            .override_redirect(1)
            .event_mask(EventMask::NO_EVENT);
        c.create_window(
            32,
            win,
            self.root,
            r.x as i16,
            r.y as i16,
            r.w.max(1) as u16,
            r.h.max(1) as u16,
            0,
            WindowClass::INPUT_OUTPUT,
            self.visual,
            &aux,
        )
        .ok()?;
        // empty input shape: clicks and the pointer go straight through
        let _ = c.shape_rectangles(SO::SET, SK::INPUT, ClipOrdering::UNSORTED, win, 0, 0, &[]);
        let _ = c.change_property8(
            x11rb::protocol::xproto::PropMode::REPLACE,
            win,
            x11rb::protocol::xproto::AtomEnum::WM_NAME,
            x11rb::protocol::xproto::AtomEnum::STRING,
            b"vim_mouse",
        );
        self.win = Some(win);
        Some(win)
    }
}

impl Surface for XSurface {
    fn set_clickable(&mut self, area: Option<Rect>) {
        let Some(win) = self.win else { return };
        let c = &self.conn;
        let rects: Vec<x11rb::protocol::xproto::Rectangle> = area
            .map(|r| x11rb::protocol::xproto::Rectangle { x: r.x as i16, y: r.y as i16, width: r.w.max(1) as u16, height: r.h.max(1) as u16 })
            .into_iter()
            .collect();
        // the input shape: only this area takes the pointer, everything else passes through
        let _ = c.shape_rectangles(SO::SET, SK::INPUT, ClipOrdering::UNSORTED, win, 0, 0, &rects);
        let mask = if area.is_some() { EventMask::BUTTON_PRESS } else { EventMask::NO_EVENT };
        let _ = c.change_window_attributes(win, &ChangeWindowAttributesAux::new().event_mask(mask));
        let _ = c.flush();
    }

    fn show(&mut self, rect: Rect, img: &tiny_skia::Pixmap) {
        let Some(win) = self.window(rect) else { return };
        let c = self.conn.clone();
        let (w, h) = (img.width() as u16, img.height() as u16);
        if w == 0 || h == 0 {
            return;
        }
        // a server pixmap holding the frame; it becomes the window background
        let pix = match self.pixmap {
            Some((p, pw, ph)) if (pw, ph) == (w, h) => p,
            old => {
                let Ok(p) = c.generate_id() else { return };
                if c.create_pixmap(32, p, win, w, h).is_err() {
                    return;
                }
                if let Some((o, _, _)) = old {
                    let _ = c.free_pixmap(o);
                }
                self.pixmap = Some((p, w, h));
                p
            }
        };
        let gc = match self.gc {
            Some(g) => g,
            None => {
                let Ok(g) = c.generate_id() else { return };
                let _ = c.create_gc(g, pix, &CreateGCAux::new().graphics_exposures(0));
                self.gc = Some(g);
                g
            }
        };
        // tiny-skia: premultiplied RGBA; X11 ARGB32 (little endian): premultiplied B, G, R, A
        let mut data = img.data().to_vec();
        for px in data.chunks_exact_mut(4) {
            px.swap(0, 2);
        }
        let stride = w as usize * 4;
        let max = c.maximum_request_bytes().saturating_sub(64);
        let rows = (max / stride).clamp(1, u16::MAX as usize);
        let mut y = 0usize;
        while y < h as usize {
            let n = rows.min(h as usize - y);
            let chunk = &data[y * stride..(y + n) * stride];
            let _ = c.put_image(ImageFormat::Z_PIXMAP, pix, gc, w, n as u16, 0, y as i16, 0, 32, chunk);
            y += n;
        }
        let _ = c.change_window_attributes(win, &ChangeWindowAttributesAux::new().background_pixmap(pix));
        let _ = c.configure_window(
            win,
            &ConfigureWindowAux::new()
                .x(rect.x)
                .y(rect.y)
                .width(w as u32)
                .height(h as u32)
                .stack_mode(StackMode::ABOVE),
        );
        let _ = c.clear_area(false, win, 0, 0, 0, 0);
        if !self.mapped {
            let _ = c.map_window(win);
            self.mapped = true;
        }
        self.rect = rect;
        let _ = c.flush();
    }

    fn move_to(&mut self, x: i32, y: i32) {
        if let Some(win) = self.win {
            if (self.rect.x, self.rect.y) != (x, y) {
                let _ = self.conn.configure_window(win, &ConfigureWindowAux::new().x(x).y(y));
                let _ = self.conn.flush();
                self.rect.x = x;
                self.rect.y = y;
            }
        }
    }

    fn hide(&mut self) {
        if let (Some(win), true) = (self.win, self.mapped) {
            let _ = self.conn.unmap_window(win);
            let _ = self.conn.flush();
            self.mapped = false;
        }
    }
}

impl Drop for XSurface {
    fn drop(&mut self) {
        let c = &self.conn;
        if let Some((p, _, _)) = self.pixmap {
            let _ = c.free_pixmap(p);
        }
        if let Some(g) = self.gc {
            let _ = c.free_gc(g);
        }
        if let Some(w) = self.win {
            let _ = c.destroy_window(w);
        }
        let _ = c.flush();
        let _ = NONE;
    }
}

// ---- tray ------------------------------------------------------------------------------
pub struct Tray {
    tx: Sender<Event>,
    enabled: bool,
    /// start-up animation frame, 0 to 1
    frame: f32,
    /// set once the tray host has fetched the icon: it is on screen (or about to be)
    fetched: Arc<AtomicBool>,
}

impl ksni::Tray for Tray {
    fn id(&self) -> String {
        "vim_mouse".into()
    }
    fn title(&self) -> String {
        "vim_mouse".into()
    }
    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        self.fetched.store(true, Ordering::SeqCst);
        // several sizes, so the tray host picks one drawn at its own size
        // (16 px on GNOME) instead of shrinking a big one
        [16u32, 22, 24, 32, 48, 64]
            .into_iter()
            .map(|size| {
                let rgba = super::icon::tray_frame(size, self.frame);
                // ARGB32, network byte order
                let data = rgba.chunks_exact(4).flat_map(|p| [p[3], p[0], p[1], p[2]]).collect();
                ksni::Icon { width: size as i32, height: size as i32, data }
            })
            .collect()
    }
    fn tool_tip(&self) -> ksni::ToolTip {
        ksni::ToolTip { title: "vim_mouse".into(), ..Default::default() }
    }
    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        use ksni::menu::{CheckmarkItem, StandardItem};
        vec![
            CheckmarkItem {
                label: "Enabled".into(),
                checked: self.enabled,
                activate: Box::new(|t: &mut Self| {
                    t.enabled = !t.enabled;
                    let _ = t.tx.send(Event::SetEnabled(t.enabled));
                }),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: "Key help".into(),
                activate: Box::new(|t: &mut Self| {
                    let _ = t.tx.send(Event::ToggleHelp);
                }),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: "Settings…".into(),
                activate: Box::new(|t: &mut Self| {
                    let _ = t.tx.send(Event::OpenSettings);
                }),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: "Demo…".into(),
                activate: Box::new(|t: &mut Self| {
                    let _ = t.tx.send(Event::OpenDemo);
                }),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: "Restart".into(),
                activate: Box::new(|t: &mut Self| {
                    let _ = t.tx.send(Event::Restart);
                }),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: "Quit".into(),
                activate: Box::new(|t: &mut Self| {
                    let _ = t.tx.send(Event::Quit);
                }),
                ..Default::default()
            }
            .into(),
        ]
    }
}

fn spawn_tray(tx: Sender<Event>, fetched: Arc<AtomicBool>) -> Option<ksni::blocking::Handle<Tray>> {
    use ksni::blocking::TrayMethods;
    // register even when no tray host runs yet (GNOME without the AppIndicator
    // extension): the icon appears as soon as one starts
    match (Tray { tx, enabled: true, frame: 0.0, fetched }).assume_sni_available(true).spawn() {
        Ok(h) => Some(h),
        Err(e) => {
            eprintln!("vim_mouse: no tray icon ({e}); quit with Ctrl+C");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keysyms_map_to_key_ids() {
        assert_eq!(keysym_id(0x61).as_deref(), Some("a"));
        assert_eq!(keysym_id(0x41).as_deref(), Some("a")); // Shift+a
        assert_eq!(keysym_id(0x3f).as_deref(), Some("?"));
        assert_eq!(keysym_id(0x20).as_deref(), Some("space"));
        assert_eq!(keysym_id(0xffe1).as_deref(), Some("shift"));
        assert_eq!(keysym_id(0xffe2).as_deref(), Some("shift_r"));
        assert_eq!(keysym_id(0xffe3).as_deref(), Some("ctrl"));
        assert_eq!(keysym_id(0xffe9).as_deref(), Some("alt"));
        assert_eq!(keysym_id(0xff1b).as_deref(), Some("esc"));
        assert_eq!(keysym_id(0xff08).as_deref(), Some("backspace"));
        assert_eq!(keysym_id(0xffbe).as_deref(), Some("f1"));
        assert_eq!(keysym_id(0x2c).as_deref(), Some(","));
        assert_eq!(keysym_id(0), None);
    }

    #[test]
    fn shifted_keysym_is_used_only_with_shift() {
        let km = Keymap { min: 8, per: 2, syms: vec![0x2f, 0x3f, 0x61, 0x41, 0xff1b, 0] };
        assert_eq!(km.keysym(8, false), 0x2f);
        assert_eq!(km.keysym(8, true), 0x3f);
        assert_eq!(km.keysym(10, true), 0xff1b); // no shifted symbol: the plain one
    }
}
