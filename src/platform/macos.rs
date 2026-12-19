//! macOS backend: a CGEventTap for keys, CGEvents for the mouse, borderless
//! click-through NSWindows for the overlays, tray-icon for the menu bar item.
//!
//! Coordinates are Quartz global points (origin top-left of the main display).
//! vim_mouse needs Accessibility permission (System Settings › Privacy &
//! Security › Accessibility, and Input Monitoring) for the tap and for posting
//! mouse events.

use super::{Button, Event, Io, Platform, Point, Rect, Surface};
use core_foundation::base::TCFType;
use core_foundation::boolean::CFBoolean;
use core_foundation::dictionary::CFDictionary;
use core_foundation::mach_port::{CFMachPort, CFMachPortRef};
use core_foundation::runloop::{kCFRunLoopCommonModes, CFRunLoop, CFRunLoopStop};
use core_foundation::string::{CFString, CFStringRef};
use core_graphics::base::{kCGBitmapByteOrderDefault, kCGImageAlphaPremultipliedLast, kCGRenderingIntentDefault};
use core_graphics::color_space::{kCGColorSpaceSRGB, CGColorSpace};
use core_graphics::data_provider::CGDataProvider;
use core_graphics::display::CGDisplay;
use core_graphics::event::{
    CGEvent, CGEventFlags, CGEventTapLocation, CGEventType, CGMouseButton, EventField, ScrollEventUnit,
};
use core_graphics::event_source::{CGEventSource, CGEventSourceStateID};
use core_graphics::geometry::CGPoint;
use core_graphics::image::CGImage;
use foreign_types::ForeignType;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSBackingStoreType, NSColor, NSEvent, NSEventMask, NSScreen,
    NSScreenSaverWindowLevel, NSWindow, NSWindowCollectionBehavior, NSWindowStyleMask,
};
use objc2_foundation::{NSDate, NSDefaultRunLoopMode, NSPoint, NSRect, NSSize};
use objc2_quartz_core::CATransaction;
use std::collections::HashSet;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicPtr, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuId, MenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

// ---------------------------------------------------------------------------
// raw FFI: the tap itself (core-graphics' wrapper cannot swallow events) and
// the Accessibility check
// ---------------------------------------------------------------------------
type CGEventRef = *mut c_void;
type TapCallback = extern "C" fn(*mut c_void, u32, CGEventRef, *mut c_void) -> CGEventRef;

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn AXIsProcessTrustedWithOptions(options: *const c_void) -> bool;
    static kAXTrustedCheckOptionPrompt: CFStringRef;
    fn CGEventTapCreate(tap: u32, place: u32, options: u32, mask: u64, cb: TapCallback, user: *mut c_void)
        -> CFMachPortRef;
    fn CGEventTapEnable(tap: CFMachPortRef, enable: bool);
    fn CGEventGetIntegerValueField(event: CGEventRef, field: u32) -> i64;
    fn CGEventGetFlags(event: CGEventRef) -> u64;
}

const TAP_SESSION: u32 = 1; // kCGSessionEventTap
const HEAD_INSERT: u32 = 0;
const TAP_DEFAULT: u32 = 0; // active filter: may drop events
const EV_KEY_DOWN: u32 = 10;
const EV_KEY_UP: u32 = 11;
const EV_FLAGS_CHANGED: u32 = 12;
const EV_TAP_DISABLED_TIMEOUT: u32 = 0xFFFF_FFFE;
const EV_TAP_DISABLED_USER: u32 = 0xFFFF_FFFF;
const FIELD_KEYCODE: u32 = 9;
const FLAG_SHIFT: u64 = 0x0002_0000;
const FLAG_CTRL: u64 = 0x0004_0000;
const FLAG_ALT: u64 = 0x0008_0000;
const FLAG_CMD: u64 = 0x0010_0000;

/// State the tap callback reads; lives as long as the platform.
struct TapCtx {
    tx: mpsc::Sender<Event>,
    grab: Arc<AtomicBool>,
    /// Modifier keycodes currently down (only touched on the tap thread).
    mods_down: HashSet<u16>,
    port: AtomicPtr<c_void>,
}

/// Modifier keycode -> (key id, its flag bit).
fn modifier(code: u16) -> Option<(&'static str, u64)> {
    Some(match code {
        56 => ("shift", FLAG_SHIFT),
        60 => ("shift_r", FLAG_SHIFT),
        59 => ("ctrl", FLAG_CTRL),
        62 => ("ctrl_r", FLAG_CTRL),
        58 => ("alt", FLAG_ALT),
        61 => ("alt_r", FLAG_ALT),
        55 => ("cmd", FLAG_CMD),
        54 => ("cmd_r", FLAG_CMD),
        _ => return None,
    })
}

/// Non-modifier keycode -> key id, US-ANSI layout; `shift` picks the shifted character.
fn key_name(code: u16, shift: bool) -> Option<String> {
    let named = match code {
        49 => "space",
        53 => "esc",
        51 => "backspace",
        36 | 76 => "enter",
        48 => "tab",
        117 => "delete",
        114 => "insert",
        115 => "home",
        119 => "end",
        116 => "page_up",
        121 => "page_down",
        123 => "left",
        124 => "right",
        125 => "down",
        126 => "up",
        57 => "caps_lock",
        122 => "f1", 120 => "f2", 99 => "f3", 118 => "f4", 96 => "f5", 97 => "f6",
        98 => "f7", 100 => "f8", 101 => "f9", 109 => "f10", 103 => "f11", 111 => "f12",
        105 => "f13", 107 => "f14", 113 => "f15", 106 => "f16", 64 => "f17", 79 => "f18",
        80 => "f19", 90 => "f20",
        _ => "",
    };
    if !named.is_empty() {
        return Some(named.to_string());
    }
    // (unshifted, shifted); letters stay lowercase like the other platforms' ids
    let (lo, hi) = match code {
        0 => ('a', 'a'), 1 => ('s', 's'), 2 => ('d', 'd'), 3 => ('f', 'f'), 4 => ('h', 'h'),
        5 => ('g', 'g'), 6 => ('z', 'z'), 7 => ('x', 'x'), 8 => ('c', 'c'), 9 => ('v', 'v'),
        11 => ('b', 'b'), 12 => ('q', 'q'), 13 => ('w', 'w'), 14 => ('e', 'e'), 15 => ('r', 'r'),
        16 => ('y', 'y'), 17 => ('t', 't'), 31 => ('o', 'o'), 32 => ('u', 'u'), 34 => ('i', 'i'),
        35 => ('p', 'p'), 37 => ('l', 'l'), 38 => ('j', 'j'), 40 => ('k', 'k'), 45 => ('n', 'n'),
        46 => ('m', 'm'),
        18 => ('1', '!'), 19 => ('2', '@'), 20 => ('3', '#'), 21 => ('4', '$'), 23 => ('5', '%'),
        22 => ('6', '^'), 26 => ('7', '&'), 28 => ('8', '*'), 25 => ('9', '('), 29 => ('0', ')'),
        27 => ('-', '_'), 24 => ('=', '+'), 33 => ('[', '{'), 30 => (']', '}'), 42 => ('\\', '|'),
        41 => (';', ':'), 39 => ('\'', '"'), 43 => (',', '<'), 47 => ('.', '>'), 44 => ('/', '?'),
        50 => ('`', '~'),
        // keypad: same character either way
        65 => ('.', '.'), 67 => ('*', '*'), 69 => ('+', '+'), 75 => ('/', '/'), 78 => ('-', '-'),
        81 => ('=', '='), 82 => ('0', '0'), 83 => ('1', '1'), 84 => ('2', '2'), 85 => ('3', '3'),
        86 => ('4', '4'), 87 => ('5', '5'), 88 => ('6', '6'), 89 => ('7', '7'), 91 => ('8', '8'),
        92 => ('9', '9'),
        _ => return None,
    };
    Some((if shift { hi } else { lo }).to_string())
}

extern "C" fn tap_callback(_proxy: *mut c_void, etype: u32, event: CGEventRef, user: *mut c_void) -> CGEventRef {
    // SAFETY: `user` is the boxed TapCtx owned by MacPlatform, alive while the tap exists,
    // and the callback only ever runs on the tap thread.
    let ctx = unsafe { &mut *(user as *mut TapCtx) };
    if etype == EV_TAP_DISABLED_TIMEOUT || etype == EV_TAP_DISABLED_USER {
        let port = ctx.port.load(Ordering::Acquire);
        if !port.is_null() {
            unsafe { CGEventTapEnable(port as CFMachPortRef, true) };
        }
        return event;
    }
    let code = unsafe { CGEventGetIntegerValueField(event, FIELD_KEYCODE) } as u16;
    let flags = unsafe { CGEventGetFlags(event) };
    let (id, pressed) = match etype {
        EV_KEY_DOWN | EV_KEY_UP => (key_name(code, flags & FLAG_SHIFT != 0), etype == EV_KEY_DOWN),
        EV_FLAGS_CHANGED => match modifier(code) {
            Some((name, bit)) => {
                // the flag bit is shared by both hands: clear = released for sure,
                // set = toggle what we last saw for this key
                let pressed = flags & bit != 0 && !ctx.mods_down.contains(&code);
                if pressed {
                    ctx.mods_down.insert(code);
                } else {
                    ctx.mods_down.remove(&code);
                }
                (Some(name.to_string()), pressed)
            }
            None => return event, // caps lock, fn: not ours
        },
        _ => return event,
    };
    let _ = ctx.tx.send(Event::Key { id, phys: Some(code as u32), pressed });
    if ctx.grab.load(Ordering::Acquire) {
        std::ptr::null_mut() // swallow: other apps do not see it
    } else {
        event
    }
}

// ---------------------------------------------------------------------------
// platform
// ---------------------------------------------------------------------------
struct Tray {
    icon: TrayIcon,
    enabled: CheckMenuItem,
    help: MenuId,
    settings: MenuId,
    demo: MenuId,
    restart: MenuId,
    quit: MenuId,
}

pub struct MacPlatform {
    mtm: MainThreadMarker,
    app: Retained<NSApplication>,
    rx: mpsc::Receiver<Event>,
    grab: Arc<AtomicBool>,
    _ctx: Box<TapCtx>,
    tap_port: Arc<AtomicPtr<c_void>>,
    tap_loop: Arc<AtomicPtr<c_void>>,
    held: HashSet<Button>,
    /// Last button press, for click counts: (button, when, where, count).
    last_click: Option<(Button, Instant, CGPoint, i64)>,
    tray: Option<Tray>,
}

pub fn open(_cfg: &crate::config::Config) -> Result<Box<dyn Platform>, String> {
    let mtm = MainThreadMarker::new().ok_or("vim_mouse must start on the main thread")?;
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory); // no Dock icon
    app.finishLaunching();

    // Accessibility: ask once (the system shows its own prompt) and stop if missing.
    let trusted = unsafe {
        let key = CFString::wrap_under_get_rule(kAXTrustedCheckOptionPrompt);
        let opts = CFDictionary::from_CFType_pairs(&[(key.as_CFType(), CFBoolean::true_value().as_CFType())]);
        AXIsProcessTrustedWithOptions(opts.as_concrete_TypeRef() as *const c_void)
    };
    if !trusted {
        return Err(NO_PERMISSION.into());
    }

    let (tx, rx) = mpsc::channel();
    let grab = Arc::new(AtomicBool::new(false));
    let mut ctx = Box::new(TapCtx { tx, grab: grab.clone(), mods_down: HashSet::new(), port: AtomicPtr::default() });
    let ctx_ptr = &mut *ctx as *mut TapCtx as usize;
    let tap_port = Arc::new(AtomicPtr::<c_void>::default());
    let tap_loop = Arc::new(AtomicPtr::<c_void>::default());

    // The tap and its run loop live on their own thread, so a busy main thread
    // never delays keys (macOS disables taps that answer slowly).
    let (ready_tx, ready_rx) = mpsc::channel::<Result<(), String>>();
    {
        let (tap_port, tap_loop) = (tap_port.clone(), tap_loop.clone());
        std::thread::Builder::new()
            .name("vim_mouse-keys".into())
            .spawn(move || unsafe {
                let mask = (1u64 << EV_KEY_DOWN) | (1u64 << EV_KEY_UP) | (1u64 << EV_FLAGS_CHANGED);
                let port = CGEventTapCreate(TAP_SESSION, HEAD_INSERT, TAP_DEFAULT, mask, tap_callback, ctx_ptr as *mut c_void);
                if port.is_null() {
                    let _ = ready_tx.send(Err(NO_PERMISSION.into()));
                    return;
                }
                (*(ctx_ptr as *mut TapCtx)).port.store(port as *mut c_void, Ordering::Release);
                tap_port.store(port as *mut c_void, Ordering::Release);
                let port = CFMachPort::wrap_under_create_rule(port);
                let Ok(source) = port.create_runloop_source(0) else {
                    let _ = ready_tx.send(Err("vim_mouse: could not attach the key tap".into()));
                    return;
                };
                let rl = CFRunLoop::get_current();
                rl.add_source(&source, kCFRunLoopCommonModes);
                tap_loop.store(rl.as_concrete_TypeRef() as *mut c_void, Ordering::Release);
                CGEventTapEnable(port.as_concrete_TypeRef(), true);
                let _ = ready_tx.send(Ok(()));
                CFRunLoop::run_current();
            })
            .map_err(|e| e.to_string())?;
    }
    ready_rx.recv().map_err(|_| "vim_mouse: key tap thread died".to_string())??;

    let tray = make_tray().map_err(|e| eprintln!("vim_mouse: no menu bar icon: {e}")).ok();
    Ok(Box::new(MacPlatform {
        mtm,
        app,
        rx,
        grab,
        _ctx: ctx,
        tap_port,
        tap_loop,
        held: HashSet::new(),
        last_click: None,
        tray,
    }))
}

const NO_PERMISSION: &str = "vim_mouse needs Accessibility permission (and Input Monitoring): \
open System Settings › Privacy & Security › Accessibility, allow this program (or your terminal), \
then start vim_mouse again";

/// Menu bar icon size in pixels.
const TRAY_SIZE: u32 = 36;

fn make_tray() -> Result<Tray, String> {
    let menu = Menu::new();
    let enabled = CheckMenuItem::new("Enabled", true, true, None);
    let help = MenuItem::new("Key help", true, None);
    let settings = MenuItem::new("Settings…", true, None);
    let demo = MenuItem::new("Demo…", true, None);
    let restart = MenuItem::new("Restart", true, None);
    let quit = MenuItem::new("Quit", true, None);
    menu.append_items(&[&enabled, &help, &settings, &demo, &restart, &quit]).map_err(|e| e.to_string())?;
    let size = TRAY_SIZE;
    let icon = Icon::from_rgba(super::icon::tray_frame(size, 0.0), size, size).map_err(|e| e.to_string())?;
    let tray_icon = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_icon(icon)
        .with_icon_as_template(false)
        .with_tooltip("vim_mouse")
        .build()
        .map_err(|e| e.to_string())?;
    Ok(Tray { icon: tray_icon, help: help.id().clone(), settings: settings.id().clone(), demo: demo.id().clone(), restart: restart.id().clone(), quit: quit.id().clone(), enabled })
}

impl Drop for MacPlatform {
    fn drop(&mut self) {
        self.grab.store(false, Ordering::Release);
        let port = self.tap_port.swap(std::ptr::null_mut(), Ordering::AcqRel);
        if !port.is_null() {
            unsafe { CGEventTapEnable(port as CFMachPortRef, false) };
        }
        let rl = self.tap_loop.swap(std::ptr::null_mut(), Ordering::AcqRel);
        if !rl.is_null() {
            unsafe { CFRunLoopStop(rl as _) };
        }
        for b in std::mem::take(&mut self.held) {
            self.post_button(b, false); // never leave a button stuck down
        }
    }
}

fn source() -> Option<CGEventSource> {
    CGEventSource::new(CGEventSourceStateID::HIDSystemState).ok()
}

fn cg_button(b: Button) -> CGMouseButton {
    match b {
        Button::Left => CGMouseButton::Left,
        Button::Right => CGMouseButton::Right,
        Button::Middle => CGMouseButton::Center,
    }
}

/// Main display height in points: flips Quartz (top-left) to Cocoa (bottom-left) y.
fn main_height() -> f64 {
    CGDisplay::main().bounds().size.height
}

impl MacPlatform {
    fn post_mouse(&self, kind: CGEventType, at: CGPoint, b: Button, clicks: Option<i64>) {
        let Some(src) = source() else { return };
        if let Ok(ev) = CGEvent::new_mouse_event(src, kind, at, cg_button(b)) {
            // the app holds keys like Alt / Shift as its own controls: keep them off the mouse
            ev.set_flags(CGEventFlags::empty());
            if let Some(n) = clicks {
                ev.set_integer_value_field(EventField::MOUSE_EVENT_CLICK_STATE, n);
            }
            ev.post(CGEventTapLocation::HID);
        }
    }

    fn post_button(&mut self, b: Button, down: bool) {
        let at = self.cursor_cg();
        let kind = match (b, down) {
            (Button::Left, true) => CGEventType::LeftMouseDown,
            (Button::Left, false) => CGEventType::LeftMouseUp,
            (Button::Right, true) => CGEventType::RightMouseDown,
            (Button::Right, false) => CGEventType::RightMouseUp,
            (Button::Middle, true) => CGEventType::OtherMouseDown,
            (Button::Middle, false) => CGEventType::OtherMouseUp,
        };
        // Posted events carry no click count of their own: count like the system does.
        let count = if down {
            let interval = Duration::from_secs_f64(NSEvent::doubleClickInterval().max(0.1));
            let n = match self.last_click {
                Some((lb, when, p, n))
                    if lb == b && when.elapsed() <= interval && (p.x - at.x).abs() < 4.0 && (p.y - at.y).abs() < 4.0 =>
                {
                    (n % 3) + 1
                }
                _ => 1,
            };
            self.last_click = Some((b, Instant::now(), at, n));
            n
        } else {
            self.last_click.map(|c| c.3).unwrap_or(1)
        };
        self.post_mouse(kind, at, b, Some(count));
    }

    fn cursor_cg(&self) -> CGPoint {
        source()
            .and_then(|s| CGEvent::new(s).ok())
            .map(|e| e.location())
            .unwrap_or(CGPoint::new(0.0, 0.0))
    }

    fn drain(&mut self, out: &mut Vec<Event>) {
        out.extend(self.rx.try_iter());
        if let Some(tray) = &self.tray {
            while let Ok(ev) = MenuEvent::receiver().try_recv() {
                if ev.id == *tray.enabled.id() {
                    out.push(Event::SetEnabled(tray.enabled.is_checked()));
                } else if ev.id == tray.help {
                    out.push(Event::ToggleHelp);
                } else if ev.id == tray.settings {
                    out.push(Event::OpenSettings);
                } else if ev.id == tray.demo {
                    out.push(Event::OpenDemo);
                } else if ev.id == tray.restart {
                    out.push(Event::Restart);
                } else if ev.id == tray.quit {
                    out.push(Event::Quit);
                }
            }
        }
    }
}

impl Io for MacPlatform {
    fn cursor(&self) -> Point {
        let p = self.cursor_cg();
        (p.x.round() as i32, p.y.round() as i32)
    }

    fn move_to(&mut self, x: i32, y: i32) {
        let at = CGPoint::new(x as f64, y as f64);
        // with a button held, apps only see a drag from *Dragged events
        let (kind, b) = if self.held.contains(&Button::Left) {
            (CGEventType::LeftMouseDragged, Button::Left)
        } else if self.held.contains(&Button::Right) {
            (CGEventType::RightMouseDragged, Button::Right)
        } else if self.held.contains(&Button::Middle) {
            (CGEventType::OtherMouseDragged, Button::Middle)
        } else {
            (CGEventType::MouseMoved, Button::Left)
        };
        self.post_mouse(kind, at, b, None); // posting at the HID tap also moves the cursor
    }

    fn button(&mut self, b: Button, down: bool) {
        if down {
            self.held.insert(b);
        } else {
            self.held.remove(&b);
        }
        self.post_button(b, down);
    }

    fn scroll(&mut self, dx: i32, dy: i32) {
        let Some(src) = source() else { return };
        // wheel1 = vertical (+ up), wheel2 = horizontal (+ left on macOS, so negate)
        if let Ok(ev) = CGEvent::new_scroll_event(src, ScrollEventUnit::LINE, 2, dy, -dx, 0) {
            ev.post(CGEventTapLocation::HID);
        }
    }

    fn monitors(&self) -> Vec<Rect> {
        let main = CGDisplay::main().id;
        let mut ids = CGDisplay::active_displays().unwrap_or_default();
        ids.sort_by_key(|&id| id != main); // primary first
        ids.into_iter()
            .map(|id| {
                let b = CGDisplay::new(id).bounds();
                Rect::new(
                    b.origin.x.round() as i32,
                    b.origin.y.round() as i32,
                    b.size.width.round() as i32,
                    b.size.height.round() as i32,
                )
            })
            .collect()
    }

    fn set_grab(&mut self, on: bool) -> bool {
        self.grab.store(on, Ordering::Release);
        true
    }
}

impl Platform for MacPlatform {
    fn wait(&mut self, timeout: Duration) -> Vec<Event> {
        let deadline = Instant::now() + timeout;
        let mut out = Vec::new();
        loop {
            self.drain(&mut out);
            let now = Instant::now();
            if !out.is_empty() || now >= deadline {
                return out;
            }
            // Pump AppKit in short slices: the key tap runs on another thread and
            // cannot wake this run loop, so check the channel every few ms.
            let slice = (deadline - now).min(Duration::from_millis(8)).as_secs_f64();
            let until = NSDate::dateWithTimeIntervalSinceNow(slice);
            let mode = unsafe { NSDefaultRunLoopMode };
            if let Some(ev) = self.app.nextEventMatchingMask_untilDate_inMode_dequeue(NSEventMask::Any, Some(&until), mode, true) {
                self.app.sendEvent(&ev);
            }
        }
    }

    fn new_surface(&mut self) -> Box<dyn Surface> {
        Box::new(MacSurface::new(self.mtm))
    }

    fn pixel_ratio(&self, at: Rect) -> f32 {
        // the screen holding the rect's centre, in Cocoa coordinates
        let h = main_height();
        let (cx, cy) = (at.x as f64 + at.w as f64 / 2.0, h - (at.y as f64 + at.h as f64 / 2.0));
        let screens = NSScreen::screens(self.mtm);
        let mut ratio = None;
        for s in screens.iter() {
            let f = s.frame();
            if cx >= f.origin.x && cx < f.origin.x + f.size.width && cy >= f.origin.y && cy < f.origin.y + f.size.height {
                ratio = Some(s.backingScaleFactor());
                break;
            }
        }
        ratio.or_else(|| screens.iter().next().map(|s| s.backingScaleFactor())).unwrap_or(1.0) as f32
    }

    fn ui_scale(&self) -> f32 {
        1.0
    }

    fn set_tray_frame(&mut self, t: f32) {
        let Some(tray) = &self.tray else { return };
        if let Ok(icon) = Icon::from_rgba(super::icon::tray_frame(TRAY_SIZE, t), TRAY_SIZE, TRAY_SIZE) {
            let _ = tray.icon.set_icon(Some(icon));
        }
    }
}

// ---------------------------------------------------------------------------
// overlay windows
// ---------------------------------------------------------------------------
struct MacSurface {
    window: Retained<NSWindow>,
    rect: Rect,
}

impl MacSurface {
    fn new(mtm: MainThreadMarker) -> MacSurface {
        let frame = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(1.0, 1.0));
        let window = unsafe {
            NSWindow::initWithContentRect_styleMask_backing_defer(
                NSWindow::alloc(mtm),
                frame,
                NSWindowStyleMask::Borderless,
                NSBackingStoreType::Buffered,
                false,
            )
        };
        unsafe { window.setReleasedWhenClosed(false) };
        window.setOpaque(false);
        window.setBackgroundColor(Some(&NSColor::clearColor()));
        window.setHasShadow(false);
        window.setIgnoresMouseEvents(true); // clicks go to the apps below
        window.setLevel(NSScreenSaverWindowLevel); // above menus, the Dock and full-screen apps
        window.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::Stationary
                | NSWindowCollectionBehavior::FullScreenAuxiliary
                | NSWindowCollectionBehavior::IgnoresCycle,
        );
        if let Some(view) = window.contentView() {
            view.setWantsLayer(true);
        }
        MacSurface { window, rect: Rect::default() }
    }

    fn cocoa_origin(rect: Rect) -> NSPoint {
        NSPoint::new(rect.x as f64, main_height() - rect.y as f64 - rect.h as f64)
    }
}

impl Surface for MacSurface {
    fn show(&mut self, rect: Rect, img: &tiny_skia::Pixmap) {
        let (w, h) = (img.width() as usize, img.height() as usize);
        if w == 0 || h == 0 || rect.w <= 0 || rect.h <= 0 {
            return;
        }
        let Some(space) = (unsafe { CGColorSpace::create_with_name(kCGColorSpaceSRGB) }) else { return };
        let provider = CGDataProvider::from_buffer(Arc::new(img.data().to_vec()));
        // tiny-skia pixels are premultiplied R, G, B, A bytes
        let image = CGImage::new(
            w,
            h,
            8,
            32,
            w * 4,
            &space,
            kCGImageAlphaPremultipliedLast | kCGBitmapByteOrderDefault,
            &provider,
            false,
            kCGRenderingIntentDefault,
        );
        let frame = NSRect::new(Self::cocoa_origin(rect), NSSize::new(rect.w as f64, rect.h as f64));
        CATransaction::begin();
        CATransaction::setDisableActions(true); // no cross-fade between frames
        self.window.setFrame_display(frame, false);
        if let Some(layer) = self.window.contentView().and_then(|v| v.layer()) {
            layer.setContentsScale(w as f64 / rect.w as f64);
            // SAFETY: a CGImageRef is a valid Objective-C object for CALayer.contents
            unsafe { layer.setContents(Some(&*(image.as_ptr() as *const AnyObject))) };
        }
        CATransaction::commit();
        self.window.orderFrontRegardless(); // shows without activating vim_mouse
        self.rect = rect;
    }

    fn move_to(&mut self, x: i32, y: i32) {
        self.rect.x = x;
        self.rect.y = y;
        self.window.setFrameOrigin(Self::cocoa_origin(self.rect));
    }

    fn hide(&mut self) {
        self.window.orderOut(None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shift_changes_characters_but_not_letters() {
        assert_eq!(key_name(44, false).as_deref(), Some("/"));
        assert_eq!(key_name(44, true).as_deref(), Some("?"));
        assert_eq!(key_name(0, true).as_deref(), Some("a"));
        assert_eq!(key_name(49, false).as_deref(), Some("space"));
        assert_eq!(modifier(60).map(|m| m.0), Some("shift_r"));
    }
}
